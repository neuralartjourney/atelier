//! Voir et piloter l'écran : le photographier, cliquer, taper au clavier.
//!
//! Ces trois gestes n'existent que si la personne les a permis dans les réglages (« screen_control ») et seulement
//! dans la fenêtre d'Atelier. Chaque geste passe par une demande d'accord, et aucun ne peut viser Atelier lui-même :
//! le modèle ne peut donc pas répondre « Oui » à sa propre demande.
//!
//! Le modèle travaille dans le repère de la dernière image qu'il a reçue ; ce module garde de quoi ramener un
//! point de cette image à un point de l'écran.

use serde_json::Value;

/// Une photographie de l'écran : l'image (PNG) et ce qu'on en dit au modèle.
pub struct Capture {
    pub png: Vec<u8>,
    pub texte: String,
}

/// Le plus grand côté de l'image envoyée au modèle, en points : au-delà, l'image est réduite.
pub const COTE_MAX: i32 = 1568;
/// Nombre de fenêtres décrites au modèle avec une capture.
const FENETRES_MAX: usize = 15;
/// Longueur maximale d'un texte tapé en une fois.
pub const TEXTE_MAX: usize = 2000;

fn entier(args: &Value, nom: &str) -> Option<i64> {
    args.get(nom).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
}

fn chaine<'a>(args: &'a Value, nom: &str) -> Option<&'a str> {
    args.get(nom).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// Le plus petit diviseur entier qui ramène le plus grand côté sous la limite.
pub fn reduction(largeur: i32, hauteur: i32) -> i32 {
    let cote = largeur.max(hauteur).max(1);
    ((cote + COTE_MAX - 1) / COTE_MAX).max(1)
}

/// Réduit une image RVB par la moyenne de blocs de k × k points.
pub fn reduire(rvb: &[u8], largeur: usize, hauteur: usize, k: usize) -> (Vec<u8>, usize, usize) {
    if k <= 1 {
        return (rvb.to_vec(), largeur, hauteur);
    }
    let (l, h) = ((largeur / k).max(1), (hauteur / k).max(1));
    let mut sortie = Vec::with_capacity(l * h * 3);
    for y in 0..h {
        for x in 0..l {
            let mut somme = [0u32; 3];
            let mut n = 0u32;
            for dy in 0..k {
                for dx in 0..k {
                    let (sx, sy) = (x * k + dx, y * k + dy);
                    if sx < largeur && sy < hauteur {
                        let i = (sy * largeur + sx) * 3;
                        somme[0] += rvb[i] as u32;
                        somme[1] += rvb[i + 1] as u32;
                        somme[2] += rvb[i + 2] as u32;
                        n += 1;
                    }
                }
            }
            let n = n.max(1);
            sortie.extend_from_slice(&[(somme[0] / n) as u8, (somme[1] / n) as u8, (somme[2] / n) as u8]);
        }
    }
    (sortie, l, h)
}

fn en_png(rvb: &[u8], largeur: usize, hauteur: usize) -> Result<Vec<u8>, String> {
    let mut octets = Vec::new();
    {
        let mut codeur = png::Encoder::new(&mut octets, largeur as u32, hauteur as u32);
        codeur.set_color(png::ColorType::Rgb);
        codeur.set_depth(png::BitDepth::Eight);
        let mut ecrivain = codeur.write_header().map_err(|e| e.to_string())?;
        ecrivain.write_image_data(rvb).map_err(|e| e.to_string())?;
    }
    Ok(octets)
}

/// Une touche ou une combinaison écrite en clair (« ctrl+s », « enter ») : les touches à tenir, puis la touche.
pub fn lire_combinaison(texte: &str) -> Option<(Vec<&'static str>, String)> {
    let mut tenues = Vec::new();
    let mut touche = None;
    for morceau in texte.split('+').map(|m| m.trim().to_lowercase()) {
        match morceau.as_str() {
            "ctrl" | "control" => tenues.push("ctrl"),
            "shift" | "maj" => tenues.push("shift"),
            "alt" => tenues.push("alt"),
            "win" | "windows" | "cmd" | "meta" => tenues.push("win"),
            "" => return None,
            autre if touche.is_none() => touche = Some(autre.to_string()),
            _ => return None,
        }
    }
    touche.map(|t| (tenues, t))
}

/// Vrai si ces touches font sortir du programme visé : la touche Windows (menu Démarrer, « win+r »), le passage à
/// une autre fenêtre (« alt+tab », « alt+esc », « ctrl+esc »). L'accord « ne plus demander pour ce programme » ne
/// les couvre pas : elles sont toujours montrées à la personne.
pub fn sort_du_programme(args: &Value) -> bool {
    chaine(args, "keys").unwrap_or("").split_whitespace().any(|ecrite| match lire_combinaison(ecrite) {
        Some((tenues, touche)) => {
            tenues.contains(&"win")
                || matches!(touche.as_str(), "win" | "windows" | "cmd" | "meta" | "lwin" | "rwin")
                || (tenues.contains(&"alt") && matches!(touche.as_str(), "tab" | "esc" | "escape"))
                || (tenues.contains(&"ctrl") && matches!(touche.as_str(), "esc" | "escape"))
        }
        None => ecrite.to_lowercase().contains("win"),
    })
}

/// Ce que la demande d'accord dit du geste, en clair.
pub fn detail(outil: &str, args: &Value) -> String {
    match outil {
        "Screenshot" => match chaine(args, "window") {
            Some(f) => t!("Photographier la fenêtre « {fenetre} » et montrer l'image au modèle", fenetre = f),
            None => t!("Photographier tout l'écran et montrer l'image au modèle").to_string(),
        },
        "Click" => {
            let (x, y) = (entier(args, "x").unwrap_or(-1), entier(args, "y").unwrap_or(-1));
            let ou = fenetre_visee(outil, args).map(|(titre, programme)| format!("« {titre} » ({programme})")).unwrap_or_else(|| "?".to_string());
            let bouton = if chaine(args, "button") == Some("right") { t!("droit") } else { t!("gauche") };
            if args.get("double").and_then(Value::as_bool).unwrap_or(false) {
                t!("Double clic {bouton} au point ({x}, {y}) de l'image, dans la fenêtre {ou}", bouton = bouton, x = x, y = y, ou = ou)
            } else {
                t!("Clic {bouton} au point ({x}, {y}) de l'image, dans la fenêtre {ou}", bouton = bouton, x = x, y = y, ou = ou)
            }
        }
        "Type" => {
            let ou = fenetre_visee(outil, args).map(|(titre, programme)| format!("« {titre} » ({programme})")).unwrap_or_else(|| "?".to_string());
            let mut lignes = vec![t!("Taper au clavier dans la fenêtre {ou}", ou = ou)];
            if let Some(texte) = chaine(args, "text") {
                lignes.push(t!("Texte : {texte}", texte = texte));
            }
            if let Some(touches) = chaine(args, "keys") {
                lignes.push(t!("Touches : {touches}", touches = touches));
            }
            lignes.join("\n")
        }
        _ => args.to_string(),
    }
}

/// Le programme de la fenêtre que le geste vise (« notepad.exe »), pour les règles d'accord ; vide s'il est inconnu.
pub fn programme_vise(outil: &str, args: &Value) -> String {
    fenetre_visee(outil, args).map(|(_, programme)| programme).unwrap_or_default()
}

#[cfg(not(windows))]
mod systeme {
    use super::*;
    pub fn fenetre_visee(_: &str, _: &Value) -> Option<(String, String)> {
        None
    }
    pub fn photographier(_: Option<&str>) -> Result<Capture, String> {
        Err(tm!("Le pilotage de l'écran n'existe que sous Windows.").to_string())
    }
    pub fn cliquer(_: &Value) -> Result<String, String> {
        Err(tm!("Le pilotage de l'écran n'existe que sous Windows.").to_string())
    }
    pub fn taper(_: &Value) -> Result<String, String> {
        Err(tm!("Le pilotage de l'écran n'existe que sous Windows.").to_string())
    }
}

#[cfg(windows)]
mod systeme {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
        BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, DIB_RGB_COLORS, SRCCOPY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetAncestor, GetForegroundWindow, GetSystemMetrics, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindow, IsWindowVisible, SetCursorPos, SetForegroundWindow, WindowFromPoint, GA_ROOT, SM_CXSCREEN, SM_CYSCREEN,
    };

    /// De quoi ramener un point de la dernière image à un point de l'écran, et la fenêtre du dernier clic.
    struct Repere {
        pret: bool,
        gauche: i32,
        haut: i32,
        reduction: i32,
        largeur: i32,
        hauteur: i32,
        /// La fenêtre du dernier clic : c'est elle qui reçoit ce qui est tapé ensuite.
        cible: isize,
    }

    static REPERE: Mutex<Repere> = Mutex::new(Repere { pret: false, gauche: 0, haut: 0, reduction: 1, largeur: 0, hauteur: 0, cible: 0 });

    struct Fenetre {
        poignee: HWND,
        titre: String,
        rect: RECT,
    }

    fn titre(fenetre: HWND) -> String {
        let mut tampon = [0u16; 256];
        let n = unsafe { GetWindowTextW(fenetre, tampon.as_mut_ptr(), tampon.len() as i32) };
        String::from_utf16_lossy(&tampon[..n.max(0) as usize])
    }

    fn processus(fenetre: HWND) -> u32 {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(fenetre, &mut pid) };
        pid
    }

    /// Le nom du programme d'une fenêtre, en minuscules (« notepad.exe »).
    fn programme(fenetre: HWND) -> String {
        unsafe {
            let acces = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, processus(fenetre));
            if acces.is_null() {
                return String::new();
            }
            let mut tampon = [0u16; 520];
            let mut taille = tampon.len() as u32;
            let ok = QueryFullProcessImageNameW(acces, 0, tampon.as_mut_ptr(), &mut taille) != 0;
            CloseHandle(acces);
            if !ok {
                return String::new();
            }
            let chemin = String::from_utf16_lossy(&tampon[..taille as usize]);
            chemin.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase()
        }
    }

    fn est_atelier(fenetre: HWND) -> bool {
        !fenetre.is_null() && processus(fenetre) == unsafe { GetCurrentProcessId() }
    }

    unsafe extern "system" fn noter_fenetre(fenetre: HWND, param: LPARAM) -> i32 {
        let liste = &mut *(param as *mut Vec<Fenetre>);
        if IsWindowVisible(fenetre) == 0 || IsIconic(fenetre) != 0 {
            return 1;
        }
        let t = titre(fenetre);
        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if t.trim().is_empty() || GetWindowRect(fenetre, &mut rect) == 0 || rect.right - rect.left < 40 || rect.bottom - rect.top < 40 {
            return 1;
        }
        liste.push(Fenetre { poignee: fenetre, titre: t, rect });
        1
    }

    /// Les fenêtres visibles, de celle du dessus à celle du dessous.
    fn fenetres() -> Vec<Fenetre> {
        let mut liste: Vec<Fenetre> = Vec::new();
        unsafe { EnumWindows(Some(noter_fenetre), &mut liste as *mut Vec<Fenetre> as LPARAM) };
        liste
    }

    fn racine_au_point(x: i32, y: i32) -> HWND {
        unsafe {
            let dessous = WindowFromPoint(POINT { x, y });
            if dessous.is_null() {
                return dessous;
            }
            let racine = GetAncestor(dessous, GA_ROOT);
            if racine.is_null() { dessous } else { racine }
        }
    }

    /// Le point de l'écran qui correspond à un point de la dernière image.
    fn point_ecran(args: &Value) -> Result<(i32, i32), String> {
        let (Some(x), Some(y)) = (entier(args, "x"), entier(args, "y")) else {
            return Err(tm!("Il manque x ou y.").to_string());
        };
        let r = REPERE.lock().unwrap();
        if !r.pret {
            return Err(tm!("Faites d'abord une capture avec Screenshot : les coordonnées se lisent sur son image.").to_string());
        }
        if x < 0 || y < 0 || x >= r.largeur as i64 || y >= r.hauteur as i64 {
            return Err(tm!("Le point ({x}, {y}) est hors de la dernière image, qui fait {largeur} × {hauteur} points.", x = x, y = y, largeur = r.largeur, hauteur = r.hauteur));
        }
        Ok((r.gauche + x as i32 * r.reduction + r.reduction / 2, r.haut + y as i32 * r.reduction + r.reduction / 2))
    }

    pub fn fenetre_visee(outil: &str, args: &Value) -> Option<(String, String)> {
        let fenetre = match outil {
            "Click" => {
                let (x, y) = point_ecran(args).ok()?;
                racine_au_point(x, y)
            }
            "Type" => REPERE.lock().unwrap().cible as HWND,
            _ => return None,
        };
        if fenetre.is_null() || unsafe { IsWindow(fenetre) } == 0 {
            return None;
        }
        Some((titre(fenetre), programme(fenetre)))
    }

    pub fn photographier(voulue: Option<&str>) -> Result<Capture, String> {
        let toutes = fenetres();
        let (ecran_l, ecran_h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let (mut gauche, mut haut, mut droite, mut bas) = (0, 0, ecran_l, ecran_h);
        let mut quoi = tm!("tout l'écran").to_string();
        if let Some(texte) = voulue {
            let cherche = texte.to_lowercase();
            let Some(f) = toutes.iter().find(|f| f.titre.to_lowercase().contains(&cherche) || programme(f.poignee).contains(&cherche)) else {
                let titres = toutes.iter().take(FENETRES_MAX).map(|f| format!("« {} »", f.titre)).collect::<Vec<_>>().join(", ");
                return Err(tm!("Aucune fenêtre visible ne s'appelle « {fenetre} ». Fenêtres visibles : {titres}.", fenetre = texte, titres = titres));
            };
            // La fenêtre est photographiée telle qu'elle est à l'écran, bornée à l'écran principal.
            gauche = f.rect.left.max(0);
            haut = f.rect.top.max(0);
            droite = f.rect.right.min(ecran_l);
            bas = f.rect.bottom.min(ecran_h);
            quoi = tm!("la fenêtre « {titre} »", titre = f.titre);
        }
        let (largeur, hauteur) = (droite - gauche, bas - haut);
        if largeur < 8 || hauteur < 8 {
            return Err(tm!("Cette fenêtre n'est pas sur l'écran principal.").to_string());
        }
        let mut points = vec![0u8; largeur as usize * hauteur as usize * 4];
        let copie = unsafe {
            let ecran = GetDC(std::ptr::null_mut());
            let memoire = CreateCompatibleDC(ecran);
            let image = CreateCompatibleBitmap(ecran, largeur, hauteur);
            let ancien = SelectObject(memoire, image);
            let ok = BitBlt(memoire, 0, 0, largeur, hauteur, ecran, gauche, haut, SRCCOPY | CAPTUREBLT) != 0;
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = largeur;
            // Une hauteur négative donne les lignes de haut en bas.
            info.bmiHeader.biHeight = -hauteur;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            SelectObject(memoire, ancien);
            let lues = GetDIBits(ecran, image, 0, hauteur as u32, points.as_mut_ptr() as *mut _, &mut info, DIB_RGB_COLORS);
            DeleteObject(image);
            DeleteDC(memoire);
            ReleaseDC(std::ptr::null_mut(), ecran);
            ok && lues == hauteur
        };
        if !copie {
            return Err(tm!("L'écran n'a pas pu être photographié.").to_string());
        }
        // Windows rend bleu, vert, rouge : on remet dans l'ordre rouge, vert, bleu.
        let rvb: Vec<u8> = points.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        let k = reduction(largeur, hauteur);
        let (petite, l, h) = reduire(&rvb, largeur as usize, hauteur as usize, k as usize);
        let png = en_png(&petite, l, h)?;
        {
            let mut r = REPERE.lock().unwrap();
            r.pret = true;
            r.gauche = gauche;
            r.haut = haut;
            r.reduction = k;
            r.largeur = l as i32;
            r.hauteur = h as i32;
        }
        let mut texte = tm!(
            "Capture de {quoi} : l'image jointe au message suivant fait {largeur} × {hauteur} points. Les coordonnées de Click se donnent dans cette image, (0, 0) en haut à gauche. Après chaque geste, refaites une capture pour voir le résultat.",
            quoi = quoi,
            largeur = l,
            hauteur = h
        );
        let mut lignes = Vec::new();
        for f in toutes.iter() {
            let (x1, y1) = ((f.rect.left.max(gauche) - gauche) / k, (f.rect.top.max(haut) - haut) / k);
            let (x2, y2) = ((f.rect.right.min(droite) - gauche) / k, (f.rect.bottom.min(bas) - haut) / k);
            if x2 - x1 < 4 || y2 - y1 < 4 {
                continue;
            }
            lignes.push(format!("- « {} » ({}) : ({x1}, {y1}) - ({x2}, {y2})", f.titre, programme(f.poignee)));
            if lignes.len() >= FENETRES_MAX {
                break;
            }
        }
        if !lignes.is_empty() {
            texte.push_str("\n\n");
            texte.push_str(tm!("Fenêtres visibles dans l'image, de celle du dessus à celle du dessous, avec leur rectangle :"));
            texte.push('\n');
            texte.push_str(&lignes.join("\n"));
        }
        Ok(Capture { png, texte })
    }

    fn envoyer(entrees: &[INPUT]) -> bool {
        unsafe { SendInput(entrees.len() as u32, entrees.as_ptr(), std::mem::size_of::<INPUT>() as i32) == entrees.len() as u32 }
    }

    fn souris(drapeaux: u32) -> INPUT {
        INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: drapeaux, time: 0, dwExtraInfo: 0 } } }
    }

    fn clavier(touche: u16, code: u16, drapeaux: u32) -> INPUT {
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: touche, wScan: code, dwFlags: drapeaux, time: 0, dwExtraInfo: 0 } } }
    }

    pub fn cliquer(args: &Value) -> Result<String, String> {
        let (x, y) = point_ecran(args)?;
        let fenetre = racine_au_point(x, y);
        if est_atelier(fenetre) {
            return Err(tm!("Ce point est dans la fenêtre d'Atelier : vous ne pouvez pas agir sur Atelier lui-même.").to_string());
        }
        let (appui, relache) = if chaine(args, "button") == Some("right") { (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP) } else { (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP) };
        let fois = if args.get("double").and_then(Value::as_bool).unwrap_or(false) { 2 } else { 1 };
        if unsafe { SetCursorPos(x, y) } == 0 {
            return Err(tm!("Le pointeur n'a pas pu être déplacé.").to_string());
        }
        std::thread::sleep(Duration::from_millis(60));
        for _ in 0..fois {
            if !envoyer(&[souris(appui), souris(relache)]) {
                return Err(tm!("Windows a refusé le clic (une fenêtre protégée est peut-être devant).").to_string());
            }
            std::thread::sleep(Duration::from_millis(70));
        }
        REPERE.lock().unwrap().cible = fenetre as isize;
        std::thread::sleep(Duration::from_millis(250));
        Ok(tm!(
            "Clic fait dans la fenêtre « {titre} » ({programme}). Refaites une capture pour voir le résultat.",
            titre = titre(fenetre),
            programme = programme(fenetre)
        ))
    }

    fn code_de_touche(nom: &str) -> Option<u16> {
        let code = match nom {
            "enter" | "return" | "entree" | "entrée" => 0x0D,
            "tab" => 0x09,
            "esc" | "escape" | "echap" | "échap" => 0x1B,
            "backspace" | "retour" => 0x08,
            "delete" | "del" | "suppr" => 0x2E,
            "space" | "espace" => 0x20,
            "home" | "debut" | "début" => 0x24,
            "end" | "fin" => 0x23,
            "pageup" | "pgup" => 0x21,
            "pagedown" | "pgdn" => 0x22,
            "left" | "gauche" => 0x25,
            "up" | "haut" => 0x26,
            "right" | "droite" => 0x27,
            "down" | "bas" => 0x28,
            "ctrl" => 0x11,
            "shift" => 0x10,
            "alt" => 0x12,
            "win" => 0x5B,
            _ => {
                if let Some(n) = nom.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=12).contains(n)) {
                    0x70 + n - 1
                } else if nom.len() == 1 && nom.as_bytes()[0].is_ascii_alphanumeric() {
                    nom.as_bytes()[0].to_ascii_uppercase() as u16
                } else {
                    return None;
                }
            }
        };
        Some(code)
    }

    pub fn taper(args: &Value) -> Result<String, String> {
        let texte = chaine(args, "text");
        let touches = chaine(args, "keys");
        if texte.is_none() && touches.is_none() {
            return Err(tm!("Il manque text ou keys.").to_string());
        }
        if texte.is_some_and(|t| t.chars().count() > TEXTE_MAX) {
            return Err(tm!("Le texte est trop long : {max} caractères au plus par appel.", max = TEXTE_MAX));
        }
        // Les combinaisons sont lues avant tout geste : une faute d'écriture ne laisse rien à moitié tapé.
        let mut combinaisons = Vec::new();
        for ecrite in touches.unwrap_or("").split_whitespace() {
            let lue = lire_combinaison(ecrite).and_then(|(tenues, touche)| {
                let codes: Option<Vec<u16>> = tenues.iter().map(|t| code_de_touche(t)).collect();
                Some((codes?, code_de_touche(&touche)?))
            });
            let Some(c) = lue else {
                return Err(tm!("La touche « {touche} » n'est pas connue. Exemples : enter, tab, esc, ctrl+s, alt+f4, f5.", touche = ecrite));
            };
            combinaisons.push(c);
        }
        let cible = REPERE.lock().unwrap().cible as HWND;
        if cible.is_null() || unsafe { IsWindow(cible) } == 0 {
            return Err(tm!("Cliquez d'abord dans la fenêtre où taper (Click) : c'est elle qui recevra le texte.").to_string());
        }
        if est_atelier(cible) {
            return Err(tm!("Vous ne pouvez pas taper dans Atelier lui-même.").to_string());
        }
        // La personne vient de répondre dans Atelier : la fenêtre visée est remise devant avant de taper.
        unsafe { SetForegroundWindow(cible) };
        std::thread::sleep(Duration::from_millis(250));
        let devant = unsafe { GetForegroundWindow() };
        if devant != cible && unsafe { GetAncestor(devant, GA_ROOT) } != cible {
            return Err(tm!("La fenêtre « {titre} » n'a pas pu passer devant : rien n'a été tapé. Cliquez dedans, puis réessayez.", titre = titre(cible)));
        }
        // Si une autre fenêtre passe devant en cours de route, la frappe s'arrête : la suite irait ailleurs.
        let toujours_devant = || {
            let devant = unsafe { GetForegroundWindow() };
            devant == cible || unsafe { GetAncestor(devant, GA_ROOT) } == cible
        };
        let detournee = || tm!("Une autre fenêtre est passée devant pendant la frappe : la suite n'a pas été tapée. Refaites une capture pour voir où en est l'écran.").to_string();
        if let Some(texte) = texte {
            for (rang, caractere) in texte.chars().enumerate() {
                if rang % 20 == 19 && !toujours_devant() {
                    return Err(detournee());
                }
                let ok = if caractere == '\n' {
                    envoyer(&[clavier(0x0D, 0, 0), clavier(0x0D, 0, KEYEVENTF_KEYUP)])
                } else if caractere == '\r' {
                    true
                } else {
                    let mut unites = [0u16; 2];
                    caractere.encode_utf16(&mut unites).iter().all(|u| envoyer(&[clavier(0, *u, KEYEVENTF_UNICODE), clavier(0, *u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]))
                };
                if !ok {
                    return Err(tm!("Windows a refusé la frappe (une fenêtre protégée est peut-être devant).").to_string());
                }
                std::thread::sleep(Duration::from_millis(4));
            }
        }
        for (tenues, touche) in combinaisons {
            if !toujours_devant() {
                return Err(detournee());
            }
            let mut suite: Vec<INPUT> = tenues.iter().map(|t| clavier(*t, 0, 0)).collect();
            suite.push(clavier(touche, 0, 0));
            suite.push(clavier(touche, 0, KEYEVENTF_KEYUP));
            suite.extend(tenues.iter().rev().map(|t| clavier(*t, 0, KEYEVENTF_KEYUP)));
            if !envoyer(&suite) {
                return Err(tm!("Windows a refusé la frappe (une fenêtre protégée est peut-être devant).").to_string());
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        std::thread::sleep(Duration::from_millis(200));
        Ok(tm!("Frappe faite dans la fenêtre « {titre} ». Refaites une capture pour voir le résultat.", titre = titre(cible)))
    }
}

pub use systeme::{cliquer, fenetre_visee, photographier, taper};

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn la_reduction_ramene_le_grand_cote_sous_la_limite() {
        assert_eq!(reduction(1320, 820), 1);
        assert_eq!(reduction(1920, 1080), 2);
        assert_eq!(reduction(5120, 1440), 4);
        assert!(5120 / reduction(5120, 1440) <= COTE_MAX);
    }

    #[test]
    fn reduire_fait_la_moyenne_des_blocs() {
        // Quatre points : deux noirs en haut, deux blancs en bas ; réduits de moitié, il reste un point gris.
        let rvb = [0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255];
        let (petite, l, h) = reduire(&rvb, 2, 2, 2);
        assert_eq!((l, h), (1, 1));
        assert_eq!(petite, vec![127, 127, 127]);
    }

    #[test]
    fn les_combinaisons_de_touches_se_lisent() {
        assert_eq!(lire_combinaison("ctrl+s"), Some((vec!["ctrl"], "s".to_string())));
        assert_eq!(lire_combinaison("Ctrl+Shift+Esc"), Some((vec!["ctrl", "shift"], "esc".to_string())));
        assert_eq!(lire_combinaison("enter"), Some((vec![], "enter".to_string())));
        assert_eq!(lire_combinaison("ctrl+"), None);
        assert_eq!(lire_combinaison("a+b"), None);
    }

    /// Photographie l'écran pour de vrai : à lancer à la main (`cargo test photographie_pour_de_vrai -- --ignored`).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn photographie_pour_de_vrai() {
        let capture = photographier(None).expect("l'écran doit pouvoir être photographié");
        let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais");
        std::fs::create_dir_all(&dossier).unwrap();
        std::fs::write(dossier.join("capture.png"), &capture.png).unwrap();
        std::fs::write(dossier.join("capture.txt"), &capture.texte).unwrap();
        assert!(capture.png.len() > 1000);
        // Après une capture, un point hors de l'image est refusé sans que rien ne bouge.
        let erreur = cliquer(&serde_json::json!({"x": 999999, "y": 5})).unwrap_err();
        assert!(erreur.contains("hors de la dernière image"), "{erreur}");
    }

    #[test]
    fn un_clic_sans_capture_est_refuse() {
        // Sans capture, on ne sait pas où est le point : rien ne doit bouger.
        let erreur = cliquer(&serde_json::json!({"x": 10, "y": 10})).unwrap_err();
        assert!(erreur.contains("Screenshot"), "{erreur}");
    }
}
