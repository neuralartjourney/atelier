//! Coller (Ctrl+V) une capture d'écran ou des fichiers copiés : ce que le presse-papiers de Windows contient en plus
//! du texte. Une image est enregistrée en PNG dans `.atelier\collages\` ; des fichiers copiés dans l'Explorateur
//! sont pris tels quels. La fenêtre les joint ensuite au message, comme un fichier déposé.

use std::path::{Path, PathBuf};

/// Les fichiers à joindre d'après le presse-papiers : des fichiers copiés, ou une image enregistrée dans `dossier`.
/// Vide s'il n'y a que du texte (ou rien) ; une erreur si une image est là mais n'a pas pu être lue.
pub fn a_joindre(dossier: &Path) -> Result<Vec<PathBuf>, String> {
    systeme::lire(dossier)
}

/// Vrai si Ctrl+V a été pressé dans la fenêtre depuis l'appel précédent. La fenêtre (egui-winit) avale Ctrl+V
/// quand le presse-papiers ne contient pas de texte, ce qui est le cas d'une capture d'écran : on demande donc
/// l'état des touches à Windows directement.
pub fn ctrl_v_presse() -> bool {
    systeme::ctrl_v_presse()
}

/// Une image brute du presse-papiers (format DIB de Windows : en-tête puis pixels) en PNG.
/// Gère les images de 24 et 32 bits, de haut en bas ou de bas en haut.
pub fn dib_en_png(dib: &[u8], chemin: &Path) -> Result<(), String> {
    let lire_u32 = |i: usize| dib.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let lire_i32 = |i: usize| lire_u32(i).map(|v| v as i32);
    let lire_u16 = |i: usize| dib.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let taille_entete = lire_u32(0).ok_or("image vide")? as usize;
    let largeur = lire_i32(4).ok_or("en-tête court")?;
    let hauteur = lire_i32(8).ok_or("en-tête court")?;
    let bits = lire_u16(14).ok_or("en-tête court")?;
    let compression = lire_u32(16).ok_or("en-tête court")?;
    if largeur <= 0 || hauteur == 0 || !(bits == 24 || bits == 32) || !(compression == 0 || compression == 3) {
        return Err(format!("format d'image non pris en charge ({bits} bits, compression {compression})"));
    }
    let (l, h) = (largeur as usize, hauteur.unsigned_abs() as usize);
    // avec BI_BITFIELDS et un en-tête de 40 octets, trois masques de couleur suivent l'en-tête
    let debut = taille_entete + if compression == 3 && taille_entete == 40 { 12 } else { 0 };
    let octets = bits as usize / 8;
    let pas = (l * octets).div_ceil(4) * 4;
    if dib.len() < debut + pas * h {
        return Err("image tronquée".to_string());
    }
    let alpha_utile = bits == 32 && (0..h).any(|y| (0..l).any(|x| dib[debut + y * pas + x * 4 + 3] != 0));
    let mut rgba = Vec::with_capacity(l * h * 4);
    for y in 0..h {
        // hauteur positive : la première ligne stockée est celle du bas
        let ligne = if hauteur > 0 { h - 1 - y } else { y };
        let base = debut + ligne * pas;
        for x in 0..l {
            let p = base + x * octets;
            let a = if alpha_utile { dib[p + 3] } else { 255 };
            rgba.extend_from_slice(&[dib[p + 2], dib[p + 1], dib[p], a]);
        }
    }
    let fichier = std::fs::File::create(chemin).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(fichier), l as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&rgba).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(windows)]
mod systeme {
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};

    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
    use std::sync::atomic::{AtomicI16, Ordering};

    const CF_DIB: u32 = 8;
    const CF_HDROP: u32 = 15;
    const VK_V: i32 = 0x56;

    /// Dernier état « bascule » de la touche V : Windows inverse ce bit à chaque appui.
    static BASCULE_V: AtomicI16 = AtomicI16::new(-1);

    pub fn ctrl_v_presse() -> bool {
        // GetKeyState suit les messages clavier reçus par cette fenêtre : rien n'est vu quand elle n'a pas la main
        let (v, ctrl) = unsafe { (GetKeyState(VK_V), GetKeyState(VK_CONTROL as i32)) };
        let bascule = v & 1;
        let avant = BASCULE_V.swap(bascule, Ordering::Relaxed);
        let appui_neuf = avant != -1 && avant != bascule;
        appui_neuf && (ctrl as u16 & 0x8000) != 0
    }

    pub fn lire(dossier: &Path) -> Result<Vec<PathBuf>, String> {
        unsafe {
            // juste après une capture, l'outil de capture ou l'historique du presse-papiers le tient encore un instant
            let mut ouvert = false;
            for _ in 0..20 {
                if OpenClipboard(std::ptr::null_mut()) != 0 {
                    ouvert = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            if !ouvert {
                return Err(t!("Le presse-papiers est occupé : refaites Ctrl+V.").to_string());
            }
            let resultat = if IsClipboardFormatAvailable(CF_HDROP) != 0 {
                Ok(fichiers())
            } else if IsClipboardFormatAvailable(CF_DIB) != 0 && IsClipboardFormatAvailable(13) == 0 {
                // (13 : du texte. Des cases copiées d'un tableur viennent avec leur image : seul le texte est collé.)
                image(dossier).map(|c| vec![c])
            } else {
                Ok(Vec::new())
            };
            CloseClipboard();
            resultat
        }
    }

    unsafe fn fichiers() -> Vec<PathBuf> {
        let h = GetClipboardData(CF_HDROP) as HDROP;
        if h.is_null() {
            return Vec::new();
        }
        let n = DragQueryFileW(h, u32::MAX, std::ptr::null_mut(), 0);
        (0..n)
            .filter_map(|i| {
                let longueur = DragQueryFileW(h, i, std::ptr::null_mut(), 0) as usize;
                let mut tampon = vec![0u16; longueur + 1];
                let lu = DragQueryFileW(h, i, tampon.as_mut_ptr(), tampon.len() as u32) as usize;
                (lu > 0).then(|| PathBuf::from(String::from_utf16_lossy(&tampon[..lu])))
            })
            .collect()
    }

    unsafe fn image(dossier: &Path) -> Result<PathBuf, String> {
        let echec = |pourquoi: &str| t!("Image du presse-papiers non lue : {raison}.", raison = pourquoi);
        let h = GetClipboardData(CF_DIB);
        if h.is_null() {
            return Err(echec(t!("Windows ne l'a pas donnée")));
        }
        let p = GlobalLock(h) as *const u8;
        if p.is_null() {
            return Err(echec(t!("Windows ne l'a pas donnée")));
        }
        let dib = std::slice::from_raw_parts(p, GlobalSize(h)).to_vec();
        GlobalUnlock(h);
        std::fs::create_dir_all(dossier).map_err(|e| echec(&e.to_string()))?;
        let chemin = dossier.join(format!("colle-{}.png", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")));
        super::dib_en_png(&dib, &chemin).map_err(|e| echec(&e))?;
        Ok(chemin)
    }
}

#[cfg(not(windows))]
mod systeme {
    use std::path::{Path, PathBuf};

    pub fn lire(_dossier: &Path) -> Result<Vec<PathBuf>, String> {
        Ok(Vec::new())
    }

    pub fn ctrl_v_presse() -> bool {
        false
    }
}

#[cfg(test)]
mod essais {
    use super::dib_en_png;

    /// Une image de 2 x 2 en 24 bits, stockée de bas en haut : la ligne du haut doit sortir en premier.
    #[test]
    fn une_image_du_presse_papiers_devient_un_png_dans_le_bon_sens() {
        let mut dib = vec![0u8; 40];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&2i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        // ligne du bas (stockée d'abord) : bleu, vert ; ligne du haut : rouge, blanc ; chaque ligne complétée à 8 octets
        dib.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0]);
        dib.extend_from_slice(&[0, 0, 255, 255, 255, 255, 0, 0]);
        let chemin = std::env::temp_dir().join(format!("atelier-essai-colle-{}.png", std::process::id()));
        dib_en_png(&dib, &chemin).unwrap();
        let lecteur = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&chemin).unwrap()));
        let mut image = lecteur.read_info().unwrap();
        let mut pixels = vec![0u8; image.output_buffer_size()];
        image.next_frame(&mut pixels).unwrap();
        assert_eq!(&pixels[0..4], &[255, 0, 0, 255], "en haut à gauche : rouge");
        assert_eq!(&pixels[4..8], &[255, 255, 255, 255], "en haut à droite : blanc");
        assert_eq!(&pixels[8..12], &[0, 0, 255, 255], "en bas à gauche : bleu");
        assert_eq!(&pixels[12..16], &[0, 255, 0, 255], "en bas à droite : vert");
        let _ = std::fs::remove_file(&chemin);
        assert!(dib_en_png(&dib[..30], &chemin).is_err(), "un en-tête tronqué est refusé");
    }
}
