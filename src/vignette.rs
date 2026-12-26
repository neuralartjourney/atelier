//! L'aperçu d'une image choisie par la personne, quel que soit son genre : Windows sait lire les PNG, les JPEG, les WebP,
//! les BMP et les GIF. Une photo de téléphone est redressée, comme elle le sera dans le film.

use std::path::Path;

/// Une image prête à dessiner : sa largeur, sa hauteur et ses points (rouge, vert, bleu, transparence).
pub type Vignette = (usize, usize, Vec<u8>);

/// Lit une image, réduite pour que son plus grand côté ne dépasse pas `cote_max`. À appeler hors du fil de la fenêtre : une
/// grande photo demande un instant.
pub fn lire(chemin: &Path, cote_max: u32) -> Option<Vignette> {
    let sens = std::fs::read(chemin).map_or(1, |o| crate::videos::sens_de_la_photo(&o));
    systeme::lire(chemin, cote_max).map(|v| redresser(v, sens))
}

/// Remet droite une photo rangée tournée ou en miroir, d'après la marque de l'appareil (1 : déjà droite).
fn redresser((l, h, points): Vignette, sens: u32) -> Vignette {
    if !(2..=8).contains(&sens) {
        return (l, h, points);
    }
    let (nl, nh) = if sens >= 5 { (h, l) } else { (l, h) };
    let mut droite = Vec::with_capacity(points.len());
    for y in 0..nh {
        for x in 0..nl {
            let (sx, sy) = match sens {
                2 => (l - 1 - x, y),
                3 => (l - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (l - 1 - y, h - 1 - x),
                _ => (l - 1 - y, x),
            };
            droite.extend_from_slice(&points[(sy * l + sx) * 4..][..4]);
        }
    }
    (nl, nh, droite)
}

#[cfg(windows)]
mod systeme {
    use super::Vignette;
    use std::path::Path;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
        WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

    /// Le lecteur d'images de Windows (WIC).
    pub fn lire(chemin: &Path, cote_max: u32) -> Option<Vignette> {
        // chaque objet rendu par Windows est vérifié avant de servir, et le tampon a exactement la taille annoncée
        unsafe {
            // un fil déjà préparé autrement convient aussi : la réponse n'importe pas
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let usine: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let image = usine.CreateDecoderFromFilename(&HSTRING::from(chemin.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
            let (mut l, mut h) = (0u32, 0u32);
            image.GetSize(&mut l, &mut h).ok()?;
            let reduction = (cote_max as f64 / l.max(h).max(1) as f64).min(1.0);
            let (l, h) = (((l as f64 * reduction).round() as u32).max(1), ((h as f64 * reduction).round() as u32).max(1));
            let reduite = usine.CreateBitmapScaler().ok()?;
            reduite.Initialize(&image, l, h, WICBitmapInterpolationModeFant).ok()?;
            let couleurs = usine.CreateFormatConverter().ok()?;
            couleurs.Initialize(&reduite, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom).ok()?;
            let mut points = vec![0u8; l as usize * h as usize * 4];
            couleurs.CopyPixels(std::ptr::null(), l * 4, &mut points).ok()?;
            Some((l as usize, h as usize, points))
        }
    }
}

#[cfg(not(windows))]
mod systeme {
    pub fn lire(_: &std::path::Path, _: u32) -> Option<super::Vignette> {
        None
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    /// Une image de 2 sur 3 dont chaque point porte son numéro.
    fn numeros() -> Vignette {
        (2, 3, (0..6u8).flat_map(|n| [n, n, n, 255]).collect())
    }

    fn lus((l, h, p): Vignette) -> (usize, usize, Vec<u8>) {
        (l, h, p.chunks(4).map(|c| c[0]).collect())
    }

    #[test]
    fn une_photo_couchee_est_redressee() {
        // rangée : 0 1 / 2 3 / 4 5
        assert_eq!(lus(redresser(numeros(), 1)), (2, 3, vec![0, 1, 2, 3, 4, 5]));
        assert_eq!(lus(redresser(numeros(), 3)), (2, 3, vec![5, 4, 3, 2, 1, 0]));
        // un quart de tour vers la droite : le bas à gauche passe en haut à gauche
        assert_eq!(lus(redresser(numeros(), 6)), (3, 2, vec![4, 2, 0, 5, 3, 1]));
        assert_eq!(lus(redresser(numeros(), 8)), (3, 2, vec![1, 3, 5, 0, 2, 4]));
        for sens in [2, 4, 5, 7] {
            let deux_fois = redresser(redresser(numeros(), sens), sens);
            assert_eq!(lus(deux_fois), lus(numeros()), "un miroir défait par lui-même : {sens}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn une_image_est_lue_reduite_et_un_faux_fichier_refuse() {
        let d = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("vignette");
        std::fs::create_dir_all(&d).unwrap();
        // un BMP de 4 sur 2, 24 bits, rangé de bas en haut : la ligne du haut est rouge, celle du bas est bleue
        let mut bmp = b"BM".to_vec();
        for n in [54u32 + 24, 0, 54, 40, 4, 2] {
            bmp.extend(n.to_le_bytes());
        }
        bmp.extend([1, 0, 24, 0]);
        bmp.extend([0; 24]);
        bmp.extend([255, 0, 0].repeat(4));
        bmp.extend([0, 0, 255].repeat(4));
        let (image, faux) = (d.join("été à deux.bmp"), d.join("faux.png"));
        std::fs::write(&image, &bmp).unwrap();
        std::fs::write(&faux, b"pas une image").unwrap();
        let (l, h, p) = lire(&image, 900).expect("Windows doit lire un BMP");
        assert_eq!((l, h, &p[..4], &p[p.len() - 4..]), (4, 2, &[255, 0, 0, 255][..], &[0, 0, 255, 255][..]));
        assert_eq!(lire(&image, 2).map(|v| (v.0, v.1)), Some((2, 1)));
        assert!(lire(&faux, 900).is_none() && lire(&d.join("absente.png"), 900).is_none());
    }
}
