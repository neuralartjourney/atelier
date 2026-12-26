//! Les vidéos : une image de départ, une phrase qui dit ce qui bouge, et quelques secondes de film. Le travail est fait
//! par le même serveur ComfyUI que les images (`images.rs`) ; Atelier choisit la recette d'après les modèles vidéo
//! qu'il y trouve, et y dépose l'image de départ.

use crate::config::Config;
use crate::images::{self, Rendu, Travail};
use crate::moteur::Moteur;
use crate::tools;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Les images de départ acceptées.
pub const GENRES: [&str; 6] = ["png", "jpg", "jpeg", "webp", "bmp", "gif"];

const VIDEO_OCTETS_MAX: u64 = 1_000_000_000;
const DEPART_OCTETS_MAX: u64 = 50_000_000;
const SECONDES_DEFAUT: f64 = 3.0;
const SECONDES_MAX: f64 = 5.0;
/// Ce que Wan doit éviter, dans les mots que ses auteurs recommandent (image figée, membres en trop, texte incrusté…).
const A_EVITER: &str = "色调艳丽，过曝，静态，细节模糊不清，字幕，风格，作品，画作，画面，静止，整体发灰，最差质量，低质量，JPEG压缩残留，丑陋的，残缺的，多余的手指，画得不好的手部，画得不好的脸部，畸形的，毁容的，形态畸形的肢体，手指融合，静止不动的画面，杂乱的背景，三条腿，背景人很多，倒着走";

#[derive(Clone, Debug, PartialEq)]
pub struct Demande {
    pub image: PathBuf,
    pub description: String,
    pub secondes: f64,
    pub graine: u64,
}

pub struct Video {
    pub octets: Vec<u8>,
    /// L'extension du fichier rendu (mp4 avec les recettes d'Atelier).
    pub genre: String,
    /// La première image du film, en PNG, pour le montrer dans la conversation.
    pub affiche: Option<Vec<u8>>,
    /// Le modèle vidéo utilisé (vide avec un graphe à soi).
    pub modele: String,
    pub largeur: u32,
    pub hauteur: u32,
    pub duree: Duration,
    /// Ce que ComfyUI en garde dans ses propres dossiers : effacé une fois le film rangé.
    pub copies: Vec<PathBuf>,
}

impl Video {
    fn effacer_les_copies(&self) {
        self.copies.iter().for_each(|c| drop(std::fs::remove_file(c)));
    }
}

// ------------------------------------------------------------------------------------------ la demande

/// Lit ce que le modèle demande : l'image de départ, le mouvement, la durée, la graine et l'endroit où ranger le film.
pub fn lire_demande(cfg: &Config, args: &Value) -> Result<(Demande, PathBuf), String> {
    let texte = |nom: &str| args.get(nom).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let nombre = |nom: &str| match args.get(nom) {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().replace(',', ".").parse().ok(),
        _ => None,
    };
    let Some(image) = texte("image") else { return Err(tm!("Il manque image (le chemin de l'image de départ).").to_string()) };
    let Some(description) = texte("prompt") else { return Err(tm!("Il manque prompt (ce qui bouge dans la vidéo).").to_string()) };
    let image = tools::resoudre(cfg, image);
    if !image.is_file() {
        return Err(tm!("Image de départ introuvable : {chemin}", chemin = image.display()));
    }
    let demande = Demande {
        image,
        description: description.to_string(),
        secondes: nombre("seconds").filter(|s| s.is_finite()).unwrap_or(SECONDES_DEFAUT).clamp(1.0, SECONDES_MAX),
        graine: nombre("seed").map(|g| g.max(0.0) as u64 % (1 << 48)).unwrap_or_else(images::graine_au_hasard),
    };
    let voulu = match texte("file_path") {
        Some(c) => tools::resoudre(cfg, c).with_extension("mp4"),
        None => cfg.cwd.join("videos").join(format!("{}-{}.mp4", images::nom_de(description), chrono::Local::now().format("%H%M%S"))),
    };
    if !tools::dans_les_dossiers(cfg, &voulu) {
        return Err(tm!("La vidéo doit être rangée dans le dossier de travail : {chemin} est en dehors.", chemin = voulu.display()));
    }
    Ok((demande, images::chemin_libre(&voulu)))
}

/// Ce que la personne lit avant de donner son accord.
pub fn detail(cfg: &Config, args: &Value) -> String {
    match lire_demande(cfg, args) {
        Ok((d, _)) => t!("{description}\n\nImage de départ : {image}. Durée : {secondes} s. La carte graphique sera occupée plusieurs minutes.", description = d.description, image = d.image.display(), secondes = d.secondes),
        Err(_) => args.to_string(),
    }
}

// ------------------------------------------------------------------------------------------ l'image de départ

struct Depart {
    octets: Vec<u8>,
    genre: &'static str,
    largeur: u32,
    hauteur: u32,
}

fn lire_depart(chemin: &Path) -> Result<Depart, String> {
    if std::fs::metadata(chemin).is_ok_and(|m| m.len() > DEPART_OCTETS_MAX) {
        return Err(tm!("Image trop lourde : {mo} Mo au plus.", mo = DEPART_OCTETS_MAX / 1_000_000));
    }
    let octets = std::fs::read(chemin).map_err(|e| tm!("Image de départ illisible ({chemin}) : {e}", chemin = chemin.display(), e = e))?;
    let Some((largeur, hauteur)) = taille_image(&octets) else {
        return Err(tm!("L'image de départ doit être un PNG, un JPEG, un WebP, un BMP ou un GIF : {chemin} n'en est pas un.", chemin = chemin.display()));
    };
    // le genre vient du contenu : une photo peut porter un mauvais nom
    let genre = match octets[0] {
        0x89 => "png",
        0xFF => "jpg",
        b'G' => "gif",
        b'B' => "bmp",
        _ => "webp",
    };
    Ok(Depart { octets, genre, largeur, hauteur })
}

fn petit(o: &[u8], i: usize) -> Option<u32> {
    Some(u16::from_le_bytes([*o.get(i)?, *o.get(i + 1)?]) as u32)
}

fn gros(o: &[u8], i: usize) -> Option<u32> {
    Some(u16::from_be_bytes([*o.get(i)?, *o.get(i + 1)?]) as u32)
}

/// La taille d'une image, lue dans son en-tête, telle qu'on la voit à l'écran.
pub fn taille_image(o: &[u8]) -> Option<(u32, u32)> {
    let (l, h) = match o {
        [0x89, b'P', b'N', b'G', ..] => images::taille_png(o)?,
        [0xFF, 0xD8, ..] => taille_jpeg(o)?,
        [b'G', b'I', b'F', ..] => (petit(o, 6)?, petit(o, 8)?),
        [b'B', b'M', ..] => {
            let n = |i: usize| Some(i32::from_le_bytes(o.get(i..i + 4)?.try_into().ok()?).unsigned_abs());
            (n(18)?, n(22)?)
        }
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => match o.get(12..16)? {
            b"VP8X" => (petit(o, 24)? + ((*o.get(26)? as u32) << 16) + 1, petit(o, 27)? + ((*o.get(29)? as u32) << 16) + 1),
            b"VP8L" => {
                let b = u32::from_le_bytes(o.get(21..25)?.try_into().ok()?);
                ((b & 0x3FFF) + 1, ((b >> 14) & 0x3FFF) + 1)
            }
            _ => (petit(o, 26)? & 0x3FFF, petit(o, 28)? & 0x3FFF),
        },
        _ => return None,
    };
    (l > 0 && h > 0).then_some((l, h))
}

/// Une photo de téléphone est souvent rangée couchée, avec une marque qui dit de la redresser. ComfyUI la redresse :
/// la taille doit suivre, sinon le film serait recadré dans le mauvais sens.
fn taille_jpeg(o: &[u8]) -> Option<(u32, u32)> {
    let (l, h, sens) = lire_jpeg(o)?;
    Some(if sens >= 5 { (h, l) } else { (l, h) })
}

/// Le sens dans lequel cette photo est rangée (1 : droite), pour en montrer un aperçu comme elle sera dans le film.
pub fn sens_de_la_photo(o: &[u8]) -> u32 {
    if o.starts_with(&[0xFF, 0xD8]) { lire_jpeg(o).map_or(1, |j| j.2) } else { 1 }
}

/// La largeur et la hauteur d'un JPEG, telles que rangées, et son sens.
fn lire_jpeg(o: &[u8]) -> Option<(u32, u32, u32)> {
    let (mut i, mut sens) = (2, 1);
    loop {
        if *o.get(i)? != 0xFF {
            return None;
        }
        let marque = *o.get(i + 1)?;
        if marque == 0xFF {
            i += 1;
            continue;
        }
        let long = gros(o, i + 2)? as usize;
        match marque {
            0xE1 => sens = orientation(o.get(i + 4..i + 2 + long)?).filter(|n| (1..=8).contains(n)).unwrap_or(sens),
            0xC4 | 0xC8 | 0xCC => {}
            0xC0..=0xCF => {
                return Some((gros(o, i + 7)?, gros(o, i + 5)?, sens));
            }
            0xDA | 0xD9 => return None,
            _ => {}
        }
        i += 2 + long;
    }
}

/// Le sens de la photo noté par l'appareil (1 : droite ; 5 à 8 : couchée).
fn orientation(exif: &[u8]) -> Option<u32> {
    let t = exif.strip_prefix(b"Exif\0\0")?;
    let petits = t.starts_with(b"II");
    let n16 = |i: usize| if petits { petit(t, i) } else { gros(t, i) };
    let debut = if petits { n16(4)? + (n16(6)? << 16) } else { (n16(4)? << 16) + n16(6)? } as usize;
    (0..n16(debut)? as usize).map(|k| debut + 2 + 12 * k).find(|&e| n16(e) == Some(0x0112)).and_then(|e| n16(e + 8))
}

/// La taille du film : les proportions de l'image, la finesse demandée (480 ou 720 lignes pour une image large), et des
/// côtés que le modèle accepte. Une image très allongée est recadrée au centre.
pub fn taille_video(largeur: u32, hauteur: u32, qualite: u32, multiple: u32) -> (u32, u32) {
    let rapport = (largeur as f64 / hauteur.max(1) as f64).clamp(0.4, 2.5);
    let l = (qualite as f64 * qualite as f64 * 16.0 / 9.0 * rapport).sqrt();
    let rond = |x: f64| (x / multiple as f64).round().max(1.0) as u32 * multiple;
    (rond(l), rond(l / rapport))
}

/// Le nombre d'images du film : les modèles Wan veulent un multiple de 4, plus une.
fn nombre_d_images(secondes: f64, par_seconde: u32, max: u32) -> u32 {
    ((secondes * par_seconde as f64 / 4.0).round() as u32 * 4 + 1).clamp(5, max)
}

// ------------------------------------------------------------------------------------------ les recettes

/// Une recette, avec les fichiers trouvés dans ComfyUI.
#[derive(Clone, Debug, PartialEq)]
enum Recette {
    /// Wan 2.2 14B : deux modèles qui se relaient ; avec leurs deux accélérateurs, 4 étapes suffisent au lieu de 20.
    Wan14 { haut: String, bas: String, vite: Option<(String, String)>, vae: String, texte: String },
    /// Wan 2.2 5B : un seul modèle, plus léger, moins fin.
    Wan5 { modele: String, vae: String, texte: String },
}

pub const WAN14: &str = "Wan 2.2 14B";
pub const WAN5: &str = "Wan 2.2 5B";

impl Recette {
    fn nom(&self) -> &'static str {
        match self {
            Recette::Wan14 { .. } => WAN14,
            Recette::Wan5 { .. } => WAN5,
        }
    }

    /// Images par seconde, nombre d'images au plus, et de quoi les côtés doivent être multiples.
    fn limites(&self) -> (u32, u32, u32) {
        match self {
            Recette::Wan14 { .. } => (16, 81, 16),
            Recette::Wan5 { .. } => (24, 121, 32),
        }
    }
}

/// Les fichiers que ComfyUI propose, par genre.
#[derive(Default)]
struct Connus {
    modeles: Vec<String>,
    loras: Vec<String>,
    vaes: Vec<String>,
    textes: Vec<String>,
}

impl Connus {
    fn lire(url: &str) -> Result<Connus, String> {
        Ok(Connus {
            modeles: images::fichiers_connus(url, "UNETLoader", "unet_name")?,
            loras: images::fichiers_connus(url, "LoraLoaderModelOnly", "lora_name")?,
            vaes: images::fichiers_connus(url, "VAELoader", "vae_name")?,
            textes: images::fichiers_connus(url, "CLIPLoader", "clip_name")?,
        })
    }

    /// Les mêmes, lus sur le disque sans lancer ComfyUI, et si l'on est certain de n'en oublier aucun. None quand on ne sait
    /// pas où il les cherche.
    fn du_disque(cfg: &Config) -> Option<(Connus, bool)> {
        let ranges = |genre: &str| images::modeles_ranges(cfg, dossiers_du_genre(genre));
        let (modeles, certain) = ranges("diffusion_models")?;
        Some((Connus { modeles, loras: ranges("loras")?.0, vaes: ranges("vae")?.0, textes: ranges("text_encoders")?.0 }, certain))
    }
}

/// Les dossiers de « models » où ComfyUI cherche un genre de fichiers : deux d'entre eux ont gardé leur ancien nom.
fn dossiers_du_genre(genre: &str) -> &'static [&'static str] {
    match genre {
        "diffusion_models" => &["diffusion_models", "unet"],
        "text_encoders" => &["text_encoders", "clip"],
        "loras" => &["loras"],
        _ => &["vae"],
    }
}

/// Un nom de fichier réduit à ses lettres et ses chiffres : « Wan2_2-I2V-A14B-HIGH » et « wan2.2_i2v_high_noise » se
/// reconnaissent aux mêmes morceaux.
fn net(nom: &str) -> String {
    nom.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()
}

fn trouver(noms: &[String], morceaux: &[&str]) -> Option<String> {
    noms.iter().find(|n| morceaux.iter().all(|m| net(n).contains(m))).cloned()
}

/// Le fichier qui comprend le texte. « umt5-xxl-enc… » a presque le même nom et le même travail, mais il est rangé autrement :
/// ComfyUI ne le lit qu'avec une extension (WanVideoWrapper).
fn du_texte(textes: &[String]) -> Option<String> {
    textes.iter().find(|n| net(n).contains("umt5") && !net(n).contains("xxlenc")).cloned()
}

/// Vrai si ce réglage (« 14B », « wan2.2_ti2v_5B »…) désigne ce modèle.
pub fn designe(reglage: &str, modele: &str) -> bool {
    let (reglage, court) = (net(reglage), net(modele.rsplit(' ').next().unwrap_or(modele)));
    net(modele).contains(&reglage) || reglage.contains(&court)
}

fn aucun_modele() -> String {
    tm!("Aucun modèle vidéo dans ComfyUI. La personne peut en installer un (Wan 2.2) d'un clic : bouton « Créer une vidéo », à gauche de la fenêtre d'Atelier. Elle peut aussi indiquer son propre graphe (réglage « video_workflow »).").to_string()
}

/// L'accélérateur d'un des deux modèles du 14B (« high », « low »).
fn accelerateur(loras: &[String], bruit: &str) -> Option<String> {
    ["lightx2v", "lightning", "4step"].iter().find_map(|m| trouver(loras, &["i2v", bruit, m]))
}

/// La meilleure recette possible avec ces fichiers. `voulu` : un morceau de nom qui en impose une (« 14B », « 5B »).
fn choisir(connus: &Connus, voulu: Option<&str>) -> Result<Recette, String> {
    let texte = du_texte(&connus.textes);
    let voulu = voulu.map(net).unwrap_or_default();
    let permis = |nom: &str| voulu.is_empty() || net(nom).contains(&voulu);
    let mut manque: Option<String> = None;
    let mut exiger = |fichier: Option<String>, nom: &str| {
        if fichier.is_none() && manque.is_none() {
            manque = Some(nom.to_string());
        }
        fichier
    };
    let (haut, bas) = (trouver(&connus.modeles, &["wan22", "i2v", "high"]), trouver(&connus.modeles, &["wan22", "i2v", "low"]));
    if let (Some(haut), Some(bas)) = (haut, bas) {
        if permis(WAN14) || permis(&haut) {
            let vae = exiger(trouver(&connus.vaes, &["wan21"]), "vae/wan_2.1_vae.safetensors");
            let texte = exiger(texte.clone(), "text_encoders/umt5_xxl_fp8_e4m3fn_scaled.safetensors");
            if let (Some(vae), Some(texte)) = (vae, texte) {
                let vite = accelerateur(&connus.loras, "high").zip(accelerateur(&connus.loras, "low"));
                return Ok(Recette::Wan14 { haut, bas, vite, vae, texte });
            }
        }
    }
    if let Some(modele) = trouver(&connus.modeles, &["wan22", "5b"]).filter(|m| permis(WAN5) || permis(m)) {
        let vae = exiger(trouver(&connus.vaes, &["wan22"]), "vae/wan2.2_vae.safetensors");
        let texte = exiger(texte, "text_encoders/umt5_xxl_fp8_e4m3fn_scaled.safetensors");
        if let (Some(vae), Some(texte)) = (vae, texte) {
            return Ok(Recette::Wan5 { modele, vae, texte });
        }
    }
    Err(match manque {
        Some(f) => tm!("Le modèle vidéo de ComfyUI est incomplet : il manque {fichier} dans son dossier models. La page « Créer une vidéo » d'Atelier peut le compléter d'un clic.", fichier = f),
        None => aucun_modele(),
    })
}

/// Le travail demandé à ComfyUI, pour cette recette. `image` : l'image de départ, déjà déposée sur le serveur.
fn graphe(r: &Recette, d: &Demande, image: &str, (largeur, hauteur): (u32, u32), nombre: u32) -> Value {
    let noeud = |genre: &str, entrees: Value| json!({"class_type": genre, "inputs": entrees});
    let modele = |fichier: &str| noeud("UNETLoader", json!({"unet_name": fichier, "weight_dtype": "default"}));
    let (vae, texte) = match r {
        Recette::Wan14 { vae, texte, .. } | Recette::Wan5 { vae, texte, .. } => (vae, texte),
    };
    let mut g = json!({
        "texte": noeud("CLIPLoader", json!({"clip_name": texte, "type": "wan", "device": "default"})),
        "voulu": noeud("CLIPTextEncode", json!({"text": d.description, "clip": ["texte", 0]})),
        "evite": noeud("CLIPTextEncode", json!({"text": A_EVITER, "clip": ["texte", 0]})),
        "vae": noeud("VAELoader", json!({"vae_name": vae})),
        "depart": noeud("LoadImage", json!({"image": image})),
        // par morceaux : le décodage d'un bloc demande plus de mémoire que tout le reste
        "images": noeud("VAEDecodeTiled", json!({"samples": ["tirage", 0], "vae": ["vae", 0], "tile_size": 512, "overlap": 64, "temporal_size": 64, "temporal_overlap": 8})),
        "film": noeud("CreateVideo", json!({"images": ["images", 0], "fps": r.limites().0 as f64})),
        "sortie": noeud("SaveVideo", json!({"video": ["film", 0], "filename_prefix": "atelier/video", "format": "auto", "codec": "auto"})),
        "premiere": noeud("ImageFromBatch", json!({"image": ["images", 0], "batch_index": 0, "length": 1})),
        "affiche": noeud("SaveImage", json!({"images": ["premiere", 0], "filename_prefix": "atelier/affiche"}))
    });
    match r {
        Recette::Wan14 { haut, bas, vite, .. } => {
            let (etapes, relais, force) = if vite.is_some() { (4, 2, 1.0) } else { (20, 10, 3.5) };
            g["haut"] = modele(haut);
            g["bas"] = modele(bas);
            let (mut source_haut, mut source_bas) = ("haut", "bas");
            if let Some((h, b)) = vite {
                g["vite_haut"] = noeud("LoraLoaderModelOnly", json!({"model": ["haut", 0], "lora_name": h, "strength_model": 1.0}));
                g["vite_bas"] = noeud("LoraLoaderModelOnly", json!({"model": ["bas", 0], "lora_name": b, "strength_model": 1.0}));
                (source_haut, source_bas) = ("vite_haut", "vite_bas");
            }
            g["regle_haut"] = noeud("ModelSamplingSD3", json!({"model": [source_haut, 0], "shift": 5.0}));
            g["regle_bas"] = noeud("ModelSamplingSD3", json!({"model": [source_bas, 0], "shift": 5.0}));
            g["scene"] = noeud("WanImageToVideo", json!({"positive": ["voulu", 0], "negative": ["evite", 0], "vae": ["vae", 0], "start_image": ["depart", 0], "width": largeur, "height": hauteur, "length": nombre, "batch_size": 1}));
            let tirage = |modele: &str, premier: bool, latent: Value| {
                noeud("KSamplerAdvanced", json!({
                    "model": [modele, 0], "positive": ["scene", 0], "negative": ["scene", 1], "latent_image": latent,
                    "add_noise": if premier { "enable" } else { "disable" }, "return_with_leftover_noise": if premier { "enable" } else { "disable" },
                    "start_at_step": if premier { 0 } else { relais }, "end_at_step": if premier { relais } else { etapes },
                    "noise_seed": d.graine, "steps": etapes, "cfg": force, "sampler_name": "euler", "scheduler": "simple"}))
            };
            g["debut"] = tirage("regle_haut", true, json!(["scene", 2]));
            g["tirage"] = tirage("regle_bas", false, json!(["debut", 0]));
        }
        Recette::Wan5 { modele: fichier, .. } => {
            g["modele"] = modele(fichier);
            g["regle"] = noeud("ModelSamplingSD3", json!({"model": ["modele", 0], "shift": 8.0}));
            g["scene"] = noeud("Wan22ImageToVideoLatent", json!({"vae": ["vae", 0], "start_image": ["depart", 0], "width": largeur, "height": hauteur, "length": nombre, "batch_size": 1}));
            g["tirage"] = noeud("KSampler", json!({
                "model": ["regle", 0], "positive": ["voulu", 0], "negative": ["evite", 0], "latent_image": ["scene", 0],
                "seed": d.graine, "steps": 20, "cfg": 5.0, "sampler_name": "uni_pc", "scheduler": "simple", "denoise": 1.0}));
        }
    }
    g
}

/// Le graphe de la personne (réglage « video_workflow »), relu et contrôlé : None si elle n'en a pas donné.
fn lire_graphe(cfg: &Config) -> Result<Option<Value>, String> {
    let Some(fichier) = &cfg.video_graphe else { return Ok(None) };
    let illisible = |e: String| tm!("Le graphe vidéo est illisible ({fichier}) : {e}", fichier = fichier.display(), e = e);
    let texte = std::fs::read_to_string(fichier).map_err(|e| illisible(e.to_string()))?;
    let g: Value = serde_json::from_str(texte.trim_start_matches('\u{feff}')).map_err(|e| illisible(e.to_string()))?;
    if g.get("nodes").is_some() {
        return Err(tm!("Le graphe vidéo est au format de l'écran de ComfyUI : la personne doit l'exporter au format « API » (menu Export (API)).").to_string());
    }
    match ["{{prompt}}", "{{image}}"].iter().find(|m| !texte.contains(*m)) {
        Some(m) => Err(tm!("Le graphe vidéo ({fichier}) ne contient pas la marque {marque} : la personne doit l'y écrire.", fichier = fichier.display(), marque = m)),
        None => Ok(Some(g)),
    }
}

// ------------------------------------------------------------------------------------------ la création

/// Ce qui peut se voir avant de toucher à la carte graphique : une vraie image de départ, et un moteur prêt à servir.
pub fn verifier(cfg: &Config, d: &Demande) -> Result<(), String> {
    moteur_pret(cfg)?;
    lire_depart(&d.image).map(|_| ())
}

/// Un graphe lisible, un serveur présent ou une commande pour le lancer, et un modèle vidéo entier quand on sait où ils
/// sont rangés. Dans le doute, c'est à ComfyUI de le dire.
fn moteur_pret(cfg: &Config) -> Result<(), String> {
    images::present(cfg)?;
    if lire_graphe(cfg)?.is_none() {
        if let Some((connus, true)) = Connus::du_disque(cfg) {
            choisir(&connus, None)?;
        }
    }
    Ok(())
}

/// Ce qu'il y a sur cet ordinateur pour faire une vidéo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outils {
    /// Un serveur ComfyUI répond, ou une commande permet de le lancer.
    pub moteur: bool,
    /// Le graphe de la personne (réglage « video_workflow ») remplace le choix d'un modèle.
    pub graphe: bool,
    /// Les modèles vidéo entiers, du plus grand au plus petit.
    pub modeles: Vec<&'static str>,
    /// Vrai s'il est certain qu'il n'y en a aucun.
    pub sans_modele: bool,
}

impl Outils {
    /// Vrai s'il est certain qu'aucune vidéo ne peut se faire : il manque ComfyUI, ou un modèle.
    pub fn incomplets(&self) -> bool {
        !self.moteur || (self.sans_modele && !self.graphe)
    }

    /// Vrai si tout ce qu'il faut a été vu. Entre les deux, on ne sait pas : ComfyUI range peut-être ses modèles ailleurs.
    pub fn prets(&self) -> bool {
        self.moteur && (self.graphe || !self.modeles.is_empty())
    }
}

pub fn outils(cfg: &Config) -> Outils {
    let url = cfg.adresse_images();
    let installe = images::installe(cfg);
    let du_disque = Connus::du_disque(cfg);
    // un serveur éteint met deux secondes à ne pas répondre : on ne le demande que si le disque ne dit pas tout
    let repond = (!installe || du_disque.is_none()) && images::repond(&url);
    let (connus, certain) = match du_disque {
        Some(c) => c,
        None if repond => Connus::lire(&url).map_or((Connus::default(), false), |c| (c, true)),
        None => (Connus::default(), false),
    };
    let modeles: Vec<&'static str> = [WAN14, WAN5].into_iter().filter(|m| choisir(&connus, Some(m)).is_ok()).collect();
    Outils { moteur: installe || repond, graphe: cfg.video_graphe.is_some(), sans_modele: certain && modeles.is_empty(), modeles }
}

#[path = "installation.rs"]
pub mod installation;

/// Dépose l'image de départ dans le dossier d'entrée de ComfyUI. Rend le nom à donner au graphe.
fn deposer(url: &str, depart: &Depart, graine: u64) -> Result<String, String> {
    let borne = format!("atelier{:016x}", images::graine_au_hasard());
    let mut corps = Vec::with_capacity(depart.octets.len() + 800);
    for (champ, valeur) in [("type", "input"), ("subfolder", "atelier"), ("overwrite", "true")] {
        corps.extend_from_slice(format!("--{borne}\r\nContent-Disposition: form-data; name=\"{champ}\"\r\n\r\n{valeur}\r\n").as_bytes());
    }
    let nom = format!("depart-{graine}.{}", depart.genre);
    corps.extend_from_slice(format!("--{borne}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"{nom}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    corps.extend_from_slice(&depart.octets);
    corps.extend_from_slice(format!("\r\n--{borne}--\r\n").as_bytes());
    let rep = images::http(Duration::from_secs(120))
        .post(&format!("{url}/upload/image"))
        .set("Content-Type", &format!("multipart/form-data; boundary={borne}"))
        .send_bytes(&corps)
        .map_err(|e| tm!("Le moteur d'images n'a pas accepté l'image de départ : {e}", e = e))?;
    let v = images::json_de(rep).unwrap_or(Value::Null);
    let recu = v["name"].as_str().unwrap_or(&nom);
    Ok(match v["subfolder"].as_str().unwrap_or("atelier") {
        "" => recu.to_string(),
        s => format!("{s}/{recu}"),
    })
}

fn extension(nom: &str) -> String {
    Path::new(nom).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase()
}

/// Ce que le moteur a rendu : le film, et l'image PNG qui lui sert d'affiche. Selon le nœud, un film est rangé sous
/// « images », « gifs » ou « video ». Un fichier enregistré (« output ») passe avant un aperçu (« temp »).
fn rendus(entree: &Value) -> (Option<Rendu>, Option<Rendu>) {
    let mut tous: Vec<Rendu> = Vec::new();
    for sortie in entree["outputs"].as_object().into_iter().flat_map(|o| o.values()) {
        for liste in sortie.as_object().into_iter().flat_map(|o| o.values()) {
            for f in liste.as_array().into_iter().flatten() {
                if let Some(nom) = f["filename"].as_str() {
                    tous.push((nom.to_string(), f["subfolder"].as_str().unwrap_or("").to_string(), f["type"].as_str().unwrap_or("output").to_string()));
                }
            }
        }
    }
    let premier = |genres: &[&str]| {
        let bons = || tous.iter().filter(|f| genres.contains(&extension(&f.0).as_str()));
        bons().find(|f| f.2 == "output").or_else(|| bons().next()).cloned()
    };
    (premier(&["mp4", "webm", "mkv", "mov"]).or_else(|| premier(&["webp", "gif"])), premier(&["png"]))
}

/// Fait le film demandé et le rapporte. Le serveur doit déjà répondre.
fn produire(cfg: &Config, url: &str, d: &Demande, depart: &Depart, annule: &Arc<AtomicBool>, lance: Option<&mut Moteur>, dire: &mut dyn FnMut(String)) -> Result<Video, String> {
    let a_soi = lire_graphe(cfg)?;
    let recette = match a_soi {
        Some(_) => None,
        None => Some(choisir(&Connus::lire(url)?, cfg.video_modele.as_deref())?),
    };
    let (par_seconde, max, multiple) = recette.as_ref().map_or((16, 241, 16), Recette::limites);
    let taille = taille_video(depart.largeur, depart.hauteur, cfg.video_qualite, multiple);
    let nombre = nombre_d_images(d.secondes, par_seconde, max);
    let image = deposer(url, depart, d.graine)?;
    let travail = match (a_soi, &recette) {
        (Some(mut g), _) => {
            images::remplir(&mut g, &[
                ("prompt", json!(d.description)), ("image", json!(image)), ("width", json!(taille.0)), ("height", json!(taille.1)),
                ("frames", json!(nombre)), ("seconds", json!(d.secondes)), ("seed", json!(d.graine)),
            ]);
            g
        }
        (None, Some(r)) => graphe(r, d, &image, taille, nombre),
        (None, None) => return Err(aucun_modele()),
    };
    let entree = images::executer(url, &travail, Travail::Video, annule, lance, dire);
    // la photo de départ n'a pas à rester dans ComfyUI, que le film soit fait ou non
    if let Some((sous_dossier, nom)) = image.rsplit_once('/') {
        images::copie_de(cfg, &(nom.to_string(), sous_dossier.to_string(), "input".to_string()), depart.octets.len()).map(std::fs::remove_file);
    }
    let (film, affiche) = rendus(&entree?);
    let Some(film) = film else {
        return Err(tm!("Le moteur d'images a fini sans rendre de vidéo : le graphe doit se terminer par un nœud SaveVideo.").to_string());
    };
    let octets = images::rapporter(url, &film, Travail::Video, VIDEO_OCTETS_MAX)?;
    if octets.len() < 64 {
        return Err(tm!("Le moteur d'images a rendu une vidéo vide.").to_string());
    }
    // l'affiche est un plus : sans elle, la vidéo se lit quand même
    let image = affiche.as_ref().and_then(|a| images::rapporter(url, a, Travail::Video, DEPART_OCTETS_MAX).ok()).filter(|o| images::taille_png(o).is_some());
    let (largeur, hauteur) = image.as_deref().and_then(images::taille_png).unwrap_or(taille);
    // un graphe à soi range peut-être ses films exprès : on n'y touche pas
    let rendus = [Some((&film, octets.len())), affiche.as_ref().zip(image.as_ref().map(Vec::len))];
    let copies = rendus.into_iter().flatten().filter(|_| recette.is_some()).filter_map(|(r, taille)| images::copie_de(cfg, r, taille)).collect();
    Ok(Video { octets, genre: extension(&film.0), affiche: image, modele: recette.map(|r| r.nom().to_string()).unwrap_or_default(), largeur, hauteur, duree: Duration::ZERO, copies })
}

/// Crée une vidéo à partir d'une image.
pub fn creer(cfg: &Config, d: &Demande, annule: &Arc<AtomicBool>, dire: &mut dyn FnMut(String)) -> Result<Video, String> {
    let depart = lire_depart(&d.image)?;
    let debut = Instant::now();
    images::avec_le_moteur(cfg, Travail::Video, annule, dire, |url, lance, dire| produire(cfg, url, d, &depart, annule, lance, dire)).map(|v| Video { duree: debut.elapsed(), ..v })
}

// ------------------------------------------------------------------------------------------ les films déjà faits

/// Un film déjà fait, tel qu'Atelier s'en souvient (« films.json », dans ses données).
#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    pub fichier: PathBuf,
    /// Sa première image, rangée dans les données d'Atelier.
    pub affiche: Option<PathBuf>,
    pub description: String,
    pub secondes: f64,
    pub largeur: u32,
    pub hauteur: u32,
    pub modele: String,
    /// Le temps qu'il a fallu pour le faire (secondes).
    pub faite_en: u64,
}

/// Ce qui ne dépend pas du film : démarrer ComfyUI et lire le modèle sur le disque (secondes).
const MISE_EN_ROUTE: f64 = 45.0;

/// Le temps qu'un film devrait demander (secondes), d'après celui déjà fait avec ce modèle qui lui ressemble le plus ; None
/// s'il n'y en a aucun.
pub fn prevision(films: &[Film], modele: &str, qualite: u32, secondes: f64) -> Option<u64> {
    let voulu = qualite as f64 * qualite as f64 * 16.0 / 9.0 * secondes;
    let rapport = |f: &Film| voulu / (f.largeur as f64 * f.hauteur as f64 * f.secondes).max(1.0);
    // à ressemblance égale, le plus récent : c'est le premier de la liste
    let f = films.iter().filter(|f| f.modele == modele && f.faite_en > 0).min_by_key(|f| (rapport(f).ln().abs() * 10.0).round() as i64)?;
    // un film deux fois plus gros demande plus de deux fois plus de temps
    Some((MISE_EN_ROUTE + (f.faite_en as f64 - MISE_EN_ROUTE).max(0.0) * rapport(f).powf(1.3)).round() as u64)
}

const FILMS_GARDES: usize = 200;
/// La liste se relit et se réécrit d'un bloc : un seul fil à la fois.
static LISTE: Mutex<()> = Mutex::new(());

fn fichier_des_films() -> PathBuf {
    crate::config::dossier_appli().join("films.json")
}

fn lire_films(liste: &Path) -> Vec<Film> {
    let v: Value = std::fs::read_to_string(liste).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let film = |f: &Value| {
        let entier = |nom: &str| f[nom].as_u64().unwrap_or(0);
        Some(Film {
            fichier: PathBuf::from(f["file"].as_str()?),
            affiche: f["poster"].as_str().map(PathBuf::from),
            description: f["prompt"].as_str().unwrap_or("").to_string(),
            secondes: f["seconds"].as_f64().unwrap_or(0.0),
            largeur: entier("width") as u32,
            hauteur: entier("height") as u32,
            modele: f["model"].as_str().unwrap_or("").to_string(),
            faite_en: entier("made_in"),
        })
    };
    v.as_array().into_iter().flatten().filter_map(film).collect()
}

/// Ajoute un film en tête de la liste.
fn noter(liste: &Path, film: Film) {
    let _seul = LISTE.lock().unwrap_or_else(|e| e.into_inner());
    let mut films = lire_films(liste);
    films.retain(|f| f.fichier != film.fichier);
    films.insert(0, film);
    films.truncate(FILMS_GARDES);
    let v: Vec<Value> = films
        .iter()
        .map(|f| json!({"file": f.fichier, "poster": f.affiche, "prompt": f.description, "seconds": f.secondes, "width": f.largeur, "height": f.hauteur, "model": f.modele, "made_in": f.faite_en}))
        .collect();
    // écrite à côté puis mise en place : une coupure de courant ne laisse pas une moitié de liste
    let neuve = liste.with_extension("json.neuf");
    if std::fs::write(&neuve, Value::Array(v).to_string()).is_ok() {
        let _ = std::fs::rename(&neuve, liste);
    }
}

/// Les films dont le fichier existe encore, du plus récent au plus ancien.
pub fn films() -> Vec<Film> {
    lire_films(&fichier_des_films()).into_iter().filter(|f| f.fichier.is_file()).collect()
}

/// Range un film fini : le fichier là où il est voulu, son affiche dans les données d'Atelier, et une ligne dans la liste.
pub fn ranger(d: &Demande, video: &Video, voulu: &Path) -> Result<Film, String> {
    // l'extension est celle du film rendu (un graphe à soi peut faire autre chose que du MP4)
    let voulu = images::chemin_libre(&voulu.with_extension(&video.genre));
    let fichier = images::enregistrer(&voulu, &video.octets)
        .map_err(|e| tm!("La vidéo est faite mais n'a pas pu être enregistrée ({chemin}) : {e}", chemin = voulu.display(), e = e))?;
    let nom = format!("{}-{}.png", fichier.file_stem().unwrap_or_default().to_string_lossy(), chrono::Local::now().format("%Y%m%d%H%M%S"));
    let film = Film {
        affiche: video.affiche.as_deref().and_then(|png| images::enregistrer(&crate::config::dossier_appli().join("apercus").join(nom), png).ok()),
        fichier,
        description: d.description.clone(),
        secondes: d.secondes,
        largeur: video.largeur,
        hauteur: video.hauteur,
        modele: video.modele.clone(),
        faite_en: video.duree.as_secs(),
    };
    noter(&fichier_des_films(), film.clone());
    video.effacer_les_copies();
    Ok(film)
}

#[cfg(test)]
#[path = "essais_videos.rs"]
pub(crate) mod essais;
