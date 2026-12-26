//! La création d'images. Atelier ne dessine rien lui-même : il pilote un serveur ComfyUI installé sur cet ordinateur,
//! comme il pilote le moteur du modèle. Il le lance s'il ne tourne pas, lui envoie un graphe, attend l'image, la
//! récupère, puis l'arrête pour rendre la carte graphique au modèle de texte.

use crate::config::Config;
use crate::moteur::{self, Moteur};
use crate::tools;
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Temps laissé au serveur d'images pour démarrer, puis pour rendre une image (secondes).
pub const DEMARRAGE_MAX_S: u64 = 240;
pub const CREATION_MAX_S: u64 = 1800;
pub const VIDEO_MAX_S: u64 = 7200;
const IMAGE_OCTETS_MAX: u64 = 64_000_000;
/// Questions d'affilée sans réponse du serveur d'images avant de le tenir pour arrêté.
const SANS_REPONSE_MAX: u32 = 8;
const COTE_DEFAUT: u32 = 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Demande {
    pub description: String,
    pub largeur: u32,
    pub hauteur: u32,
    pub graine: u64,
}

/// Ce que le moteur est en train de faire : les mots dits ne sont pas les mêmes pour une image et pour une vidéo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Travail {
    Image,
    Video,
}

impl Travail {
    /// Temps laissé au moteur pour finir (secondes).
    fn limite(self) -> u64 {
        match self {
            Travail::Image => CREATION_MAX_S,
            Travail::Video => VIDEO_MAX_S,
        }
    }

    /// Où en est le travail : le temps passé et, quand le moteur le dit, l'étape en cours.
    fn avance(self, secondes: u64, etapes: Option<(u32, u32)>) -> String {
        let duree = tools::duree(secondes);
        match (self, etapes) {
            // la durée vient toujours après le dernier point : la page « Vidéo », qui a déjà la sienne, l'enlève
            (Travail::Image, _) => t!("création de l'image · {duree}", duree = duree),
            (Travail::Video, None) => t!("création de la vidéo · {duree}", duree = duree),
            // la barre avance dès que l'étape est confiée à la carte, pas quand elle est finie : la dernière l'est donc encore
            (Travail::Video, Some((fait, total))) if fait >= total => t!("dernière étape, puis assemblage du film · {duree}", duree = duree),
            (Travail::Video, Some((fait, total))) => t!("création de la vidéo · étape {n} sur {total} · {duree}", n = fait.max(1), total = total, duree = duree),
        }
    }

    fn interrompu(self) -> String {
        match self {
            Travail::Image => tm!("Création de l'image interrompue par la personne.").to_string(),
            Travail::Video => tm!("Création de la vidéo interrompue par la personne.").to_string(),
        }
    }

    fn trop_long(self) -> String {
        let minutes = self.limite() / 60;
        match self {
            Travail::Image => tm!("L'image n'est pas prête après {minutes} minutes : création abandonnée.", minutes = minutes),
            Travail::Video => tm!("La vidéo n'est pas prête après {minutes} minutes : création abandonnée.", minutes = minutes),
        }
    }

    fn moteur_muet(self) -> String {
        match self {
            Travail::Image => tm!("Le moteur d'images ne répond plus : il s'est sans doute arrêté (manque de mémoire ?). Aucune image n'a été créée.").to_string(),
            Travail::Video => tm!("Le moteur d'images ne répond plus : il s'est sans doute arrêté (manque de mémoire ?). Aucune vidéo n'a été créée.").to_string(),
        }
    }

    fn perdu(self, e: impl std::fmt::Display) -> String {
        match self {
            Travail::Image => tm!("L'image est faite mais n'a pas pu être récupérée : {e}", e = e),
            Travail::Video => tm!("La vidéo est faite mais n'a pas pu être récupérée : {e}", e = e),
        }
    }
}

/// Un fichier rendu par le moteur : son nom, son sous-dossier et son genre (« output » ou « temp »).
pub type Rendu = (String, String, String);

pub struct Image {
    pub png: Vec<u8>,
    /// Le modèle d'images utilisé (vide avec un graphe à soi).
    pub modele: String,
    pub duree: Duration,
}

/// Un côté d'image que les modèles acceptent : entre 256 et 2048, multiple de 16.
pub fn cote(demande: Option<u64>) -> u32 {
    let n = demande.unwrap_or(COTE_DEFAUT as u64).clamp(256, 2048) as u32;
    ((n + 8) / 16 * 16).clamp(256, 2048)
}

/// Un nom de fichier tiré de la description : lettres et chiffres simples, quarante caractères au plus.
pub fn nom_de(description: &str) -> String {
    let mut nom = String::new();
    for c in description.chars() {
        if nom.len() >= 40 {
            break;
        }
        // une lettre accentuée garde sa lettre : « été » donne « ete »
        let c = match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' | 'À' | 'Â' => 'a',
            'ç' | 'Ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' => 'e',
            'î' | 'ï' | 'í' | 'ì' | 'Î' => 'i',
            'ñ' => 'n',
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' | 'Ô' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            _ => c,
        };
        if c.is_ascii_alphanumeric() {
            nom.push(c.to_ascii_lowercase());
        } else if !nom.is_empty() && !nom.ends_with('-') {
            nom.push('-');
        }
    }
    let nom = nom.trim_matches('-').to_string();
    if nom.is_empty() { "image".to_string() } else { nom }
}

pub fn graine_au_hasard() -> u64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    ((t ^ (t >> 29)) as u64) % (1 << 48)
}

/// Écrit l'image (ou la vidéo) sans jamais écraser un fichier : si le nom a été pris pendant la création, le suivant est essayé.
/// Renvoie le chemin réellement écrit.
pub fn enregistrer(voulu: &Path, octets: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    if let Some(parent) = voulu.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut chemin = voulu.to_path_buf();
    for _ in 0..50 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&chemin) {
            Ok(mut f) => return f.write_all(octets).map(|_| chemin),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => chemin = chemin_libre(voulu),
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "aucun nom libre"))
}

/// Le premier chemin libre : « nom.png », puis « nom-2.png », « nom-3.png »… Une image existante n'est jamais écrasée.
pub fn chemin_libre(voulu: &Path) -> PathBuf {
    if !voulu.exists() {
        return voulu.to_path_buf();
    }
    let base = voulu.file_stem().and_then(|s| s.to_str()).unwrap_or("image").to_string();
    let genre = voulu.extension().and_then(|s| s.to_str()).unwrap_or("png").to_string();
    let dossier = voulu.parent().map(Path::to_path_buf).unwrap_or_default();
    (2..10_000).map(|n| dossier.join(format!("{base}-{n}.{genre}"))).find(|p| !p.exists()).unwrap_or_else(|| voulu.to_path_buf())
}

/// Lit ce que le modèle demande : la description, la taille, la graine et l'endroit où ranger l'image.
pub fn lire_demande(cfg: &Config, args: &Value) -> Result<(Demande, PathBuf), String> {
    let description = args.get("prompt").and_then(Value::as_str).map(str::trim).filter(|d| !d.is_empty());
    let Some(description) = description else { return Err(tm!("Il manque prompt (la description de l'image).").to_string()) };
    let entier = |nom: &str| match args.get(nom) {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_f64().map(|f| f.max(0.0) as u64)),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    let demande = Demande {
        description: description.to_string(),
        largeur: cote(entier("width")),
        hauteur: cote(entier("height")),
        graine: entier("seed").map(|g| g % (1 << 48)).unwrap_or_else(graine_au_hasard),
    };
    let voulu = match args.get("file_path").and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => tools::resoudre(cfg, c).with_extension("png"),
        None => cfg.cwd.join("images").join(format!("{}-{}.png", nom_de(description), chrono::Local::now().format("%H%M%S"))),
    };
    if !tools::dans_les_dossiers(cfg, &voulu) {
        return Err(tm!("L'image doit être rangée dans le dossier de travail : {chemin} est en dehors.", chemin = voulu.display()));
    }
    Ok((demande, chemin_libre(&voulu)))
}

/// Le graphe fourni : un modèle complet (« checkpoint »), la description, une image vide, le tirage, puis l'enregistrement.
/// Il convient aux modèles rangés dans un seul fichier (SDXL, Flux en un fichier…).
pub fn graphe_fourni(modele: &str, d: &Demande, etapes: u32, force: f64) -> Value {
    json!({
        "1": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": modele}},
        "2": {"class_type": "CLIPTextEncode", "inputs": {"text": d.description, "clip": ["1", 1]}},
        "3": {"class_type": "CLIPTextEncode", "inputs": {"text": "", "clip": ["1", 1]}},
        "4": {"class_type": "EmptyLatentImage", "inputs": {"width": d.largeur, "height": d.hauteur, "batch_size": 1}},
        "5": {"class_type": "KSampler", "inputs": {"model": ["1", 0], "positive": ["2", 0], "negative": ["3", 0], "latent_image": ["4", 0],
            "seed": d.graine, "steps": etapes, "cfg": force, "sampler_name": "euler", "scheduler": "simple", "denoise": 1.0}},
        "6": {"class_type": "VAEDecode", "inputs": {"samples": ["5", 0], "vae": ["1", 2]}},
        "7": {"class_type": "SaveImage", "inputs": {"images": ["6", 0], "filename_prefix": "atelier/img"}}
    })
}

impl Demande {
    /// Ce qu'Atelier met à la place des marques d'un graphe à soi.
    fn marques(&self) -> [(&'static str, Value); 4] {
        [("prompt", json!(self.description)), ("width", json!(self.largeur)), ("height", json!(self.hauteur)), ("seed", json!(self.graine))]
    }
}

/// Remplit un graphe à soi (exporté de ComfyUI au format « API ») : partout où il contient {{prompt}}, {{width}},
/// {{height}}, {{seed}}…, Atelier met la valeur demandée.
pub fn remplir(graphe: &mut Value, marques: &[(&str, Value)]) {
    let ecrite = |nom: &str| ["{{", nom, "}}"].concat();
    match graphe {
        Value::String(s) if s.contains("{{") => {
            // une marque seule devient la valeur elle-même : un nombre reste un nombre
            if let Some((_, valeur)) = marques.iter().find(|(nom, _)| s.trim() == ecrite(nom)) {
                *graphe = valeur.clone();
                return;
            }
            // une marque au milieu d'un texte plus long est remplacée sur place
            for (nom, valeur) in marques {
                *s = s.replace(&ecrite(nom), &valeur.as_str().map(str::to_string).unwrap_or_else(|| valeur.to_string()));
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| remplir(v, marques)),
        Value::Object(o) => o.values_mut().for_each(|v| remplir(v, marques)),
        _ => {}
    }
}

/// Le graphe de la personne (réglage « image_workflow »), relu et contrôlé : None si elle n'en a pas donné.
fn lire_graphe(cfg: &Config) -> Result<Option<Value>, String> {
    let Some(fichier) = &cfg.image_graphe else { return Ok(None) };
    let texte = std::fs::read_to_string(fichier).map_err(|e| tm!("Le graphe d'images est illisible ({fichier}) : {e}", fichier = fichier.display(), e = e))?;
    let g: Value = serde_json::from_str(texte.trim_start_matches('\u{feff}'))
        .map_err(|e| tm!("Le graphe d'images n'est pas du JSON valable ({fichier}) : {e}", fichier = fichier.display(), e = e))?;
    if g.get("nodes").is_some() {
        return Err(tm!("Le graphe d'images est au format de l'écran de ComfyUI : la personne doit l'exporter au format « API » (menu Export (API)).").to_string());
    }
    if !texte.contains("{{prompt}}") {
        return Err(tm!(
            "Le graphe d'images ({fichier}) ne contient pas la marque {{prompt}} : la description n'irait nulle part. La personne doit l'écrire à la place du texte de la consigne.",
            fichier = fichier.display()
        ));
    }
    Ok(Some(g))
}

/// Ce qui peut se voir avant de toucher à la carte graphique : un graphe lisible, et un serveur présent ou une
/// commande pour le lancer.
pub fn verifier(cfg: &Config) -> Result<(), String> {
    lire_graphe(cfg)?;
    present(cfg)?;
    // aucun modèle d'images à coup sûr : on le dit sans déranger la carte graphique
    if cfg.image_graphe.is_none() && cfg.image_modele.is_none() && modeles_ranges(cfg, &["checkpoints"]).is_some_and(|(noms, certain)| certain && noms.is_empty()) {
        return Err(aucun_modele());
    }
    Ok(())
}

fn aucun_modele() -> String {
    tm!("Le moteur d'images n'a aucun modèle : la personne doit en ranger un dans le dossier models/checkpoints de ComfyUI, ou indiquer son propre graphe (réglage « image_workflow »).").to_string()
}

/// Le dossier de ComfyUI, d'après la commande qui le lance (celui de son « main.py »).
pub fn dossier_comfyui(cfg: &Config) -> Option<PathBuf> {
    let programme = Path::new(cfg.image_cmd.as_ref()?.iter().find(|a| a.to_lowercase().ends_with("main.py"))?);
    let programme = if programme.is_absolute() { programme.to_path_buf() } else { cfg.image_cwd.as_ref()?.join(programme) };
    programme.parent().map(Path::to_path_buf)
}

/// Vrai si une commande lance ComfyUI et que son programme est toujours là : il a pu être effacé, ou son disque débranché.
pub fn installe(cfg: &Config) -> bool {
    cfg.image_cmd.as_ref().and_then(|c| c.first()).map(Path::new).is_some_and(|p| !p.is_absolute() || p.exists())
}

/// Les fichiers que ComfyUI propose dans ses listes : le reste (un téléchargement en cours, une note) n'est pas un modèle.
const FICHIERS_DE_MODELES: [&str; 8] = ["safetensors", "sft", "ckpt", "pt", "pt2", "pth", "bin", "pkl"];

/// Le dossier « models » du ComfyUI qu'Atelier lance. None quand il range ses modèles ailleurs (dossiers donnés dans sa
/// commande), ou quand on ne sait pas où il est.
pub fn dossier_des_modeles(cfg: &Config) -> Option<PathBuf> {
    let ailleurs = cfg.image_cmd.iter().flatten().any(|a| a.starts_with("--extra-model-paths-config") || a.starts_with("--base-directory"));
    dossier_comfyui(cfg).map(|d| d.join("models")).filter(|d| !ailleurs && d.is_dir())
}

/// Les modèles rangés là où ComfyUI cherche ces genres de fichiers (« vae », « loras »…), et si l'on est certain de n'en
/// oublier aucun. None quand on ne sait pas où il cherche.
pub fn modeles_ranges(cfg: &Config, genres: &[&str]) -> Option<(Vec<String>, bool)> {
    let models = dossier_des_modeles(cfg)?;
    let comfy = models.parent()?;
    let autres = std::fs::read_to_string(comfy.join("extra_model_paths.yaml")).ok();
    let mut dossiers: Vec<PathBuf> = genres.iter().map(|g| models.join(g)).collect();
    dossiers.extend(autres.iter().flat_map(|t| dossiers_du_yaml(t, comfy, genres)));
    Some((modeles_dans(dossiers), autres.is_none()))
}

/// Les modèles de ces dossiers et de leurs sous-dossiers.
pub fn modeles_dans(mut dossiers: Vec<PathBuf>) -> Vec<String> {
    let mut noms = Vec::new();
    while let Some(d) = dossiers.pop() {
        for p in std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()) {
            if p.is_dir() {
                dossiers.push(p);
            } else if p.extension().is_some_and(|e| FICHIERS_DE_MODELES.contains(&e.to_string_lossy().to_lowercase().as_str())) {
                noms.extend(p.file_name().map(|n| n.to_string_lossy().to_string()));
            }
        }
    }
    noms
}

/// Les dossiers que donne « extra_model_paths.yaml » pour ces genres de fichiers : un « base_path » par partie, puis un
/// dossier par genre, sur la même ligne ou sur les suivantes.
pub fn dossiers_du_yaml(texte: &str, comfy: &Path, genres: &[&str]) -> Vec<PathBuf> {
    let (mut base, mut genre, mut dossiers) = (comfy.to_path_buf(), "", Vec::new());
    for ligne in texte.lines().filter(|l| !l.trim_start().starts_with('#')) {
        // une lettre de disque (« D:/… ») porte aussi un deux-points, mais sans espace ensuite
        let (cle, valeur) = match ligne.trim().split_once(':') {
            Some((c, v)) if (v.is_empty() || v.starts_with(char::is_whitespace)) && c.chars().all(|x| x.is_alphanumeric() || x == '_' || x == '-') => (Some(c), v),
            _ => (None, ligne.trim()),
        };
        if let Some(c) = cle {
            genre = c;
            if !ligne.starts_with(char::is_whitespace) {
                base = comfy.to_path_buf();
            }
        }
        let valeur = valeur.split(" #").next().unwrap_or("").trim().trim_matches(['"', '\'', '|', '>']);
        match genre {
            _ if valeur.is_empty() => {}
            "base_path" => base = comfy.join(valeur),
            g if genres.contains(&g) => dossiers.push(base.join(valeur)),
            _ => {}
        }
    }
    dossiers
}

/// Les serveurs en train de travailler pour Atelier : une seule création à la fois sur chacun. Une conversation et la page
/// « Vidéo » pourraient sinon se couper l'herbe sous le pied, l'une arrêtant le moteur de l'autre.
static AU_TRAVAIL: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

struct Tour(String);

impl Tour {
    fn prendre(url: &str) -> Result<Tour, String> {
        let mut pris = AU_TRAVAIL.lock().unwrap();
        if pris.iter().any(|u| u == url) {
            return Err(deja_au_travail());
        }
        pris.push(url.to_string());
        Ok(Tour(url.to_string()))
    }
}

impl Drop for Tour {
    fn drop(&mut self) {
        AU_TRAVAIL.lock().unwrap_or_else(|e| e.into_inner()).retain(|u| *u != self.0);
    }
}

fn deja_au_travail() -> String {
    tm!("Une autre image ou une autre vidéo est en cours de création : il faut attendre qu'elle soit finie.").to_string()
}

/// Le serveur est libre, et il répond déjà ou une commande permet de le lancer.
pub fn present(cfg: &Config) -> Result<(), String> {
    let url = cfg.adresse_images();
    if AU_TRAVAIL.lock().unwrap().contains(&url) {
        return Err(deja_au_travail());
    }
    if cfg.image_cmd.is_none() && !repond(&url) {
        return Err(tm!("Le moteur d'images ne répond pas à {url}. La personne doit lancer ComfyUI, ou indiquer la commande qui le lance (réglage « image_engine_command »).", url = url));
    }
    Ok(())
}

pub fn http(delai: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(delai).build()
}

pub fn json_de(rep: ureq::Response) -> Option<Value> {
    serde_json::from_reader(rep.into_reader().take(IMAGE_OCTETS_MAX)).ok()
}

/// Vrai si le serveur d'images répond à cette adresse.
pub fn repond(url: &str) -> bool {
    // sur cet ordinateur, la connexion est immédiate ou refusée ; Windows, lui, insisterait deux secondes
    let local = url.contains("127.0.0.1") || url.contains("localhost");
    let connexion = Duration::from_millis(if local { 300 } else { 2000 });
    ureq::AgentBuilder::new().timeout_connect(connexion).timeout_read(Duration::from_secs(2)).build().get(&format!("{url}/system_stats")).call().is_ok()
}

/// Les fichiers que le serveur propose pour ce champ de ce nœud (un dossier de modèles).
pub fn fichiers_connus(url: &str, noeud: &str, champ: &str) -> Result<Vec<String>, String> {
    let rep = http(Duration::from_secs(20))
        .get(&format!("{url}/object_info/{noeud}"))
        .call()
        .map_err(|e| tm!("Le moteur d'images n'a pas donné la liste de ses modèles : {e}", e = e))?;
    let v = json_de(rep).unwrap_or(Value::Null);
    let champ = &v[noeud]["input"]["required"][champ];
    // selon la version de ComfyUI : [[noms…]] ou ["COMBO", {"options": [noms…]}]
    let noms = champ.get(0).and_then(Value::as_array).or_else(|| champ.get(1).and_then(|o| o.get("options")).and_then(Value::as_array));
    Ok(noms.into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect())
}

/// Le premier modèle complet que le serveur connaît (son dossier « checkpoints »).
fn premier_modele(url: &str) -> Result<String, String> {
    fichiers_connus(url, "CheckpointLoaderSimple", "ckpt_name")?
        .into_iter()
        .next()
        .ok_or_else(aucun_modele)
}

/// Ce que ComfyUI répond quand il refuse un graphe ou qu'un nœud échoue, en une ou deux lignes.
pub fn raison(v: &Value) -> String {
    let mut lignes: Vec<String> = Vec::new();
    if let Some(m) = v["error"]["message"].as_str().or_else(|| v["error"].as_str()) {
        lignes.push(m.to_string());
    }
    if let Some(noeuds) = v["node_errors"].as_object() {
        for (numero, n) in noeuds.iter().take(3) {
            for e in n["errors"].as_array().into_iter().flatten().take(2) {
                lignes.push(format!("{} {} : {} {}", n["class_type"].as_str().unwrap_or(""), numero, e["message"].as_str().unwrap_or(""), e["details"].as_str().unwrap_or("")));
            }
        }
    }
    for m in v["status"]["messages"].as_array().into_iter().flatten() {
        if m[0].as_str() == Some("execution_error") {
            lignes.push(format!("{} : {}", m[1]["node_type"].as_str().unwrap_or(""), m[1]["exception_message"].as_str().unwrap_or("").trim()));
        }
    }
    let texte = lignes.join("\n");
    if texte.trim().is_empty() { tools::tronquer_milieu(&v.to_string(), 600) } else { tools::tronquer_milieu(&texte, 1200) }
}

/// L'image que la génération a rendue : (nom, sous-dossier, genre). Une image enregistrée (« output ») passe avant
/// un simple aperçu (« temp »).
fn image_rendue(entree: &Value) -> Option<Rendu> {
    let toutes: Vec<Rendu> = entree["outputs"]
        .as_object()?
        .values()
        .filter_map(|sortie| {
            let i = sortie["images"].as_array()?.first()?;
            Some((i["filename"].as_str()?.to_string(), i["subfolder"].as_str().unwrap_or("").to_string(), i["type"].as_str().unwrap_or("output").to_string()))
        })
        .collect();
    toutes.iter().find(|i| i.2 == "output").or(toutes.first()).cloned()
}

fn poster(url: &str, chemin: &str, corps: &Value, delai: Duration) -> Result<ureq::Response, ureq::Error> {
    http(delai).post(&format!("{url}{chemin}")).set("Content-Type", "application/json").send_string(&corps.to_string())
}

/// Où en est un graphe, d'après les barres que ComfyUI écrit : une par tirage, l'une après l'autre.
struct Etapes {
    /// Le nombre d'étapes de chaque tirage du graphe.
    tirages: Vec<u32>,
    /// Les étapes des tirages finis, et la barre vue en dernier.
    finies: u32,
    vue: Option<(u32, u32)>,
}

impl Etapes {
    fn de(graphe: &Value) -> Etapes {
        let entier = |v: &Value| v.as_u64().unwrap_or(0) as u32;
        let tirages = graphe
            .as_object()
            .into_iter()
            .flat_map(|o| o.values())
            .filter_map(|n| {
                let e = &n["inputs"];
                match n["class_type"].as_str()? {
                    "KSampler" => Some(entier(&e["steps"])),
                    "KSamplerAdvanced" => Some(entier(&e["end_at_step"]).min(entier(&e["steps"])).saturating_sub(entier(&e["start_at_step"]))),
                    _ => None,
                }
            })
            .filter(|n| *n > 0)
            .collect();
        Etapes { tirages, finies: 0, vue: None }
    }

    /// Les étapes confiées à la carte et leur nombre en tout ; None pour un graphe dont on ne connaît pas les tirages.
    fn lire(&mut self, barre: Option<(u32, u32)>) -> Option<(u32, u32)> {
        if let Some((fait, total)) = barre.filter(|b| self.tirages.contains(&b.1)) {
            // une barre qui revient en arrière : c'est celle du tirage suivant
            if let Some((_, avant)) = self.vue.filter(|v| fait < v.0) {
                self.finies += avant;
            }
            self.vue = Some((fait, total));
        }
        let total: u32 = self.tirages.iter().sum();
        (total > 0).then(|| ((self.finies + self.vue.map_or(0, |v| v.0)).min(total), total))
    }
}

/// Envoie un graphe et attend que le moteur ait fini. Rend ce que le moteur a noté de ce travail (ses sorties). Le
/// serveur doit déjà répondre. `lance` : le serveur, si c'est Atelier qui l'a lancé, pour voir tout de suite s'il
/// s'arrête en chemin.
pub fn executer(url: &str, graphe: &Value, travail: Travail, annule: &Arc<AtomicBool>, mut lance: Option<&mut Moteur>, dire: &mut dyn FnMut(String)) -> Result<Value, String> {
    let envoi = json!({"prompt": graphe, "client_id": format!("atelier-{}", graine_au_hasard())});
    let id = match poster(url, "/prompt", &envoi, Duration::from_secs(60)) {
        Ok(rep) => json_de(rep).and_then(|v| v["prompt_id"].as_str().map(str::to_string)),
        Err(ureq::Error::Status(_, rep)) => {
            let v = json_de(rep).unwrap_or(Value::Null);
            return Err(tm!("Le moteur d'images a refusé la demande :\n{raison}", raison = raison(&v)));
        }
        Err(e) => return Err(tm!("Le moteur d'images ne répond plus : {e}", e = e)),
    };
    let Some(id) = id else { return Err(tm!("Le moteur d'images n'a pas donné de numéro de travail.").to_string()) };
    let debut = Instant::now();
    let lecteur = http(Duration::from_secs(20));
    let mut sans_reponse = 0u32;
    let mut etapes = Etapes::de(graphe);
    // sans le retrait de la file, un travail encore en attente partirait plus tard et reprendrait la carte graphique
    let abandonner = || {
        let _ = poster(url, "/interrupt", &json!({"prompt_id": id}), Duration::from_secs(5));
        let _ = poster(url, "/queue", &json!({"delete": [id]}), Duration::from_secs(5));
    };
    loop {
        if annule.load(Ordering::Relaxed) {
            abandonner();
            return Err(travail.interrompu());
        }
        if debut.elapsed() > Duration::from_secs(travail.limite()) {
            abandonner();
            return Err(travail.trop_long());
        }
        if let Some(m) = lance.as_deref_mut() {
            if let Some(code) = m.termine() {
                return Err(tm!("Le moteur d'images s'est arrêté pendant la création (code {code}).\n{fin}", code = code, fin = m.fin_du_journal(8)));
            }
        }
        let reponse = lecteur.get(&format!("{url}/history/{id}")).call();
        sans_reponse = if reponse.is_ok() { 0 } else { sans_reponse + 1 };
        if sans_reponse >= SANS_REPONSE_MAX {
            return Err(travail.moteur_muet());
        }
        if let Some(entree) = reponse.ok().and_then(json_de).and_then(|v| v.get(&id).cloned()) {
            if entree["status"]["status_str"].as_str() == Some("error") {
                return Err(tm!("Le moteur d'images a échoué :\n{raison}", raison = raison(&entree)));
            }
            return Ok(entree);
        }
        // les barres ne se lisent que chez un serveur lancé par Atelier
        let ou = lance.as_deref().and_then(|m| etapes.lire(m.avancement()));
        dire(travail.avance(debut.elapsed().as_secs(), ou));
        std::thread::sleep(Duration::from_millis(1000));
    }
}

/// Où ComfyUI garde un fichier qu'Atelier y a mis ou fait faire (« atelier/… »), s'il a bien cette taille. None quand on ne sait
/// pas où il range les siens.
pub fn copie_de(cfg: &Config, (nom, sous_dossier, genre): &Rendu, octets: usize) -> Option<PathBuf> {
    let ailleurs = |a: &String| ["--base-directory", "--output-directory", "--input-directory"].iter().any(|o| a.starts_with(o));
    let comfy = dossier_comfyui(cfg).filter(|_| !cfg.image_cmd.iter().flatten().any(ailleurs))?;
    let a_nous = sous_dossier == "atelier" && ["input", "output"].contains(&genre.as_str()) && Path::new(nom).file_name().is_some_and(|f| f == nom.as_str());
    let copie = comfy.join(genre).join(sous_dossier).join(nom);
    (a_nous && std::fs::metadata(&copie).is_ok_and(|m| m.is_file() && m.len() == octets as u64)).then_some(copie)
}

/// Va chercher sur le serveur un fichier qu'il vient de rendre.
pub fn rapporter(url: &str, (nom, sous_dossier, genre): &Rendu, travail: Travail, octets_max: u64) -> Result<Vec<u8>, String> {
    let rep = http(Duration::from_secs(120))
        .get(&format!("{url}/view"))
        .query("filename", nom)
        .query("subfolder", sous_dossier)
        .query("type", genre)
        .call()
        .map_err(|e| travail.perdu(e))?;
    let mut octets = Vec::new();
    rep.into_reader().take(octets_max).read_to_end(&mut octets).map_err(|e| travail.perdu(e))?;
    Ok(octets)
}

/// Fait l'image demandée et la rapporte. Le serveur doit déjà répondre.
fn produire(cfg: &Config, url: &str, d: &Demande, annule: &Arc<AtomicBool>, lance: Option<&mut Moteur>, dire: &mut dyn FnMut(String)) -> Result<(Vec<u8>, String), String> {
    let (graphe, modele) = match lire_graphe(cfg)? {
        Some(mut g) => {
            remplir(&mut g, &d.marques());
            (g, String::new())
        }
        None => {
            let modele = match &cfg.image_modele {
                Some(m) => m.clone(),
                None => premier_modele(url)?,
            };
            (graphe_fourni(&modele, d, cfg.image_etapes, cfg.image_cfg), modele)
        }
    };
    let entree = executer(url, &graphe, Travail::Image, annule, lance, dire)?;
    let Some(rendue) = image_rendue(&entree) else {
        return Err(tm!("Le moteur d'images a fini sans rendre d'image : le graphe doit se terminer par un nœud SaveImage.").to_string());
    };
    let octets = rapporter(url, &rendue, Travail::Image, IMAGE_OCTETS_MAX)?;
    if !octets.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Err(tm!("Le moteur d'images n'a pas rendu une image PNG : le graphe doit se terminer par un nœud SaveImage.").to_string());
    }
    Ok((octets, modele))
}

/// Lance le serveur d'images et attend qu'il réponde.
fn demarrer(cfg: &Config, url: &str, travail: Travail, annule: &Arc<AtomicBool>, dire: &mut dyn FnMut(String)) -> Result<Moteur, String> {
    let Some(cmd) = cfg.image_cmd.as_ref() else {
        return Err(tm!("Le moteur d'images ne répond pas à {url}. La personne doit lancer ComfyUI, ou indiquer la commande qui le lance (réglage « image_engine_command »).", url = url));
    };
    let muet: moteur::SurLigne = Arc::new(|_| {});
    let mut m = moteur::lancer_programme(cmd, cfg.image_cwd.as_deref(), "images.log", false, &muet)
        .map_err(|e| tm!("Le moteur d'images n'a pas pu être lancé ({commande}) : {e}", commande = cmd[0], e = e))?;
    let debut = Instant::now();
    loop {
        if repond(url) {
            return Ok(m);
        }
        if let Some(code) = m.termine() {
            return Err(tm!("Le moteur d'images s'est arrêté au démarrage (code {code}).\n{fin}", code = code, fin = m.fin_du_journal(8)));
        }
        if annule.load(Ordering::Relaxed) {
            m.arreter();
            return Err(travail.interrompu());
        }
        if debut.elapsed() > Duration::from_secs(DEMARRAGE_MAX_S) {
            let fin = m.fin_du_journal(8);
            m.arreter();
            return Err(tm!("Le moteur d'images ne répond pas après {minutes} minutes.\n{fin}", minutes = DEMARRAGE_MAX_S / 60, fin = fin));
        }
        dire(t!("démarrage du moteur d'images… {secondes} s", secondes = debut.elapsed().as_secs()));
        std::thread::sleep(Duration::from_millis(700));
    }
}

/// Tant qu'il existe, l'ordinateur ne se met pas en veille de lui-même (l'écran, lui, peut s'éteindre). À garder dans le
/// fil qui l'a créé.
pub struct Eveille;

impl Eveille {
    pub fn nouveau() -> Eveille {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        Eveille
    }
}

impl Drop for Eveille {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS};
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

/// Fait travailler le moteur d'images. Si Atelier a dû le lancer, il l'arrête ensuite ; s'il tournait déjà, il lui
/// demande seulement de vider la carte graphique. Dans les deux cas la carte est rendue au modèle de texte.
pub fn avec_le_moteur<T>(
    cfg: &Config,
    travail: Travail,
    annule: &Arc<AtomicBool>,
    dire: &mut dyn FnMut(String),
    faire: impl FnOnce(&str, Option<&mut Moteur>, &mut dyn FnMut(String)) -> Result<T, String>,
) -> Result<T, String> {
    let url = cfg.adresse_images();
    let _tour = Tour::prendre(&url)?;
    let _eveille = Eveille::nouveau();
    let mut lance = if repond(&url) { None } else { Some(demarrer(cfg, &url, travail, annule, dire)?) };
    let resultat = faire(&url, lance.as_mut(), dire);
    match lance {
        Some(mut m) => m.arreter(),
        None => {
            let _ = poster(&url, "/free", &json!({"unload_models": true, "free_memory": true}), Duration::from_secs(10));
        }
    }
    resultat
}

/// Crée une image.
pub fn creer(cfg: &Config, d: &Demande, annule: &Arc<AtomicBool>, dire: &mut dyn FnMut(String)) -> Result<Image, String> {
    let debut = Instant::now();
    avec_le_moteur(cfg, Travail::Image, annule, dire, |url, lance, dire| produire(cfg, url, d, annule, lance, dire)).map(|(png, modele)| Image { png, modele, duree: debut.elapsed() })
}

/// La taille d'une image PNG, lue dans son en-tête.
pub fn taille_png(octets: &[u8]) -> Option<(u32, u32)> {
    if octets.len() < 24 || !octets.starts_with(&[0x89, b'P', b'N', b'G']) {
        return None;
    }
    let n = |i: usize| u32::from_be_bytes([octets[i], octets[i + 1], octets[i + 2], octets[i + 3]]);
    Some((n(16), n(20)))
}

#[cfg(test)]
pub(crate) mod essais {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    fn demande() -> Demande {
        Demande { description: "a red \"boat\" on a lake".to_string(), largeur: 768, hauteur: 1344, graine: 42 }
    }

    #[test]
    fn la_taille_demandee_est_ramenee_a_ce_que_les_modeles_acceptent() {
        assert_eq!(cote(None), 1024);
        assert_eq!(cote(Some(10)), 256);
        assert_eq!(cote(Some(9000)), 2048);
        assert_eq!(cote(Some(1000)), 1008);
        assert_eq!(cote(Some(770)), 768);
    }

    #[test]
    fn le_nom_du_fichier_vient_de_la_description() {
        assert_eq!(nom_de("A red boat, on a LAKE !"), "a-red-boat-on-a-lake");
        assert_eq!(nom_de("L'été, à l'Île"), "l-ete-a-l-ile");
        assert_eq!(nom_de("  ...  "), "image");
        assert!(nom_de(&"mot ".repeat(40)).len() <= 40);
    }

    #[test]
    fn la_demande_est_lue_et_l_image_reste_dans_le_dossier_de_travail() {
        let d = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("images-demande");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let cfg = Config::defaut(d.clone());
        assert!(lire_demande(&cfg, &json!({})).is_err());
        let (lue, chemin) = lire_demande(&cfg, &json!({"prompt": " a cat ", "width": "512", "height": 600, "seed": 7, "file_path": "dessins/chat.jpg"})).unwrap();
        assert_eq!(lue, Demande { description: "a cat".to_string(), largeur: 512, hauteur: 608, graine: 7 });
        assert_eq!(chemin, d.join("dessins").join("chat.png"));
        // une image déjà là n'est pas écrasée
        std::fs::create_dir_all(d.join("dessins")).unwrap();
        std::fs::write(d.join("dessins").join("chat.png"), b"x").unwrap();
        assert_eq!(lire_demande(&cfg, &json!({"prompt": "a cat", "file_path": "dessins/chat.png"})).unwrap().1, d.join("dessins").join("chat-2.png"));
        // sans chemin : dans images/, avec un nom tiré de la description
        let (_, defaut) = lire_demande(&cfg, &json!({"prompt": "a cat"})).unwrap();
        assert!(defaut.starts_with(d.join("images")) && defaut.file_name().unwrap().to_string_lossy().starts_with("a-cat-"));
        // hors du dossier de travail : refusé
        assert!(lire_demande(&cfg, &json!({"prompt": "a cat", "file_path": "../ailleurs.png"})).is_err());
    }

    #[test]
    fn le_graphe_fourni_porte_la_description_la_taille_et_la_graine() {
        let g = graphe_fourni("modele.safetensors", &demande(), 4, 1.0);
        assert_eq!(g["1"]["inputs"]["ckpt_name"], "modele.safetensors");
        assert_eq!(g["2"]["inputs"]["text"], "a red \"boat\" on a lake");
        assert_eq!((g["4"]["inputs"]["width"].as_u64(), g["4"]["inputs"]["height"].as_u64()), (Some(768), Some(1344)));
        assert_eq!((g["5"]["inputs"]["seed"].as_u64(), g["5"]["inputs"]["steps"].as_u64()), (Some(42), Some(4)));
    }

    #[test]
    fn un_graphe_a_soi_est_rempli_aux_marques() {
        let mut g = json!({"3": {"inputs": {"text": "photo, {{prompt}}, sharp", "clip": ["1", 1]}},
                           "4": {"inputs": {"width": "{{width}}", "height": "{{height}}"}}, "5": {"inputs": {"seed": "{{seed}}", "steps": 8}}});
        remplir(&mut g, &demande().marques());
        assert_eq!(g["3"]["inputs"]["text"], "photo, a red \"boat\" on a lake, sharp");
        assert_eq!(g["4"]["inputs"], json!({"width": 768, "height": 1344}));
        assert_eq!(g["5"]["inputs"], json!({"seed": 42, "steps": 8}));
    }

    #[test]
    fn un_refus_de_comfyui_est_dit_en_clair() {
        let v = json!({"error": {"message": "Prompt outputs failed validation"},
                       "node_errors": {"1": {"class_type": "CheckpointLoaderSimple", "errors": [{"message": "Value not in list", "details": "ckpt_name: 'x'"}]}}});
        let r = raison(&v);
        assert!(r.contains("failed validation") && r.contains("CheckpointLoaderSimple 1 : Value not in list ckpt_name: 'x'"), "{r}");
        let echec = json!({"status": {"status_str": "error", "messages": [["execution_error", {"node_type": "KSampler", "exception_message": "out of memory\n"}]]}});
        assert_eq!(raison(&echec), "KSampler : out of memory");
    }

    /// Un PNG d'un point, pour le faux serveur.
    pub(crate) fn petit_png() -> Vec<u8> {
        let mut octets = Vec::new();
        {
            let mut e = png::Encoder::new(&mut octets, 1, 1);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&[255, 0, 0, 255]).unwrap();
        }
        octets
    }

    /// Un faux ComfyUI, sans carte graphique : il note les demandes reçues et répond ce que `repondre` lui dicte, d'après
    /// l'adresse demandée et le nombre de fois qu'elle l'a été.
    pub(crate) fn faux_serveur(recues: Arc<std::sync::Mutex<Vec<String>>>, repondre: impl Fn(&str, usize) -> (&'static str, Vec<u8>) + Send + 'static) -> String {
        let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", ecoute.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut vus = std::collections::HashMap::<String, usize>::new();
            for flux in ecoute.incoming() {
                let Ok(mut flux) = flux else { continue };
                let mut lecteur = BufReader::new(flux.try_clone().unwrap());
                let mut premiere = String::new();
                if lecteur.read_line(&mut premiere).is_err() {
                    continue;
                }
                let mut taille = 0usize;
                loop {
                    let mut ligne = String::new();
                    if lecteur.read_line(&mut ligne).unwrap_or(0) == 0 || ligne.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = ligne.to_lowercase().strip_prefix("content-length:") {
                        taille = n.trim().parse().unwrap_or(0);
                    }
                }
                let mut corps = vec![0u8; taille];
                let _ = lecteur.read_exact(&mut corps);
                let chemin = premiere.split_whitespace().nth(1).unwrap_or("").to_string();
                recues.lock().unwrap().push(format!("{} {}", chemin, String::from_utf8_lossy(&corps)));
                let fois = vus.entry(chemin.clone()).or_default();
                *fois += 1;
                let (genre, reponse) = repondre(&chemin, *fois);
                let _ = write!(flux, "HTTP/1.1 200 OK\r\nContent-Type: {genre}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", reponse.len());
                let _ = flux.write_all(&reponse);
            }
        });
        url
    }

    /// Les réponses d'un ComfyUI à qui l'on demande une image.
    fn reponses_image(chemin: &str, fois: usize) -> (&'static str, Vec<u8>) {
        let v = match chemin {
            c if c.starts_with("/view?") => return ("image/png", petit_png()),
            c if c.starts_with("/object_info/") => json!({"CheckpointLoaderSimple": {"input": {"required": {"ckpt_name": [["premier.safetensors", "second.safetensors"]]}}}}),
            "/prompt" => json!({"prompt_id": "abc"}),
            // le premier regard arrive trop tôt : rien encore
            "/history/abc" if fois > 1 => json!({"abc": {"status": {"status_str": "success"}, "outputs": {"7": {"images": [{"filename": "img 1.png", "subfolder": "atelier", "type": "output"}]}}}}),
            _ => json!({}),
        };
        ("application/json", v.to_string().into_bytes())
    }

    #[test]
    fn les_etapes_se_comptent_d_un_tirage_a_l_autre() {
        let tirage = |de: u32, a: u32| json!({"class_type": "KSamplerAdvanced", "inputs": {"steps": 4, "start_at_step": de, "end_at_step": a}});
        let mut e = Etapes::de(&json!({"debut": tirage(0, 2), "fin": tirage(2, 4), "vae": {"class_type": "VAELoader", "inputs": {}}}));
        assert_eq!(e.lire(None), Some((0, 4)));
        // une barre d'un autre travail (le chargement d'un fichier) ne compte pas
        assert_eq!(e.lire(Some((7, 30))), Some((0, 4)));
        let vues = [(0, 2), (1, 2), (2, 2), (0, 2), (1, 2), (2, 2)].map(|b| e.lire(Some(b)).unwrap().0);
        assert_eq!(vues, [0, 1, 2, 2, 3, 4]);
        // la fin du premier tirage passée inaperçue entre deux regards
        let mut e = Etapes::de(&json!({"debut": tirage(0, 2), "fin": tirage(2, 4)}));
        assert_eq!([(1, 2), (0, 2), (1, 2)].map(|b| e.lire(Some(b)).unwrap().0), [1, 2, 3]);
        assert_eq!(Etapes::de(&json!({"1": {"class_type": "AutreTirage", "inputs": {"steps": 8}}})).lire(Some((1, 8))), None);
        assert_eq!(Etapes::de(&graphe_fourni("m", &demande(), 4, 1.0)).lire(Some((3, 4))), Some((3, 4)));
    }

    #[test]
    fn une_seule_creation_a_la_fois_sur_un_serveur() {
        let recues = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut cfg = Config::defaut(std::path::PathBuf::from("."));
        cfg.image_url = Some(faux_serveur(recues.clone(), reponses_image));
        let tour = Tour::prendre(&cfg.adresse_images()).unwrap();
        // refusée avant de toucher à quoi que ce soit, et le tour revient quand le premier travail finit
        assert_eq!(present(&cfg), Err(deja_au_travail()));
        assert_eq!(creer(&cfg, &demande(), &Arc::new(AtomicBool::new(false)), &mut |_| {}).err(), Some(deja_au_travail()));
        assert!(recues.lock().unwrap().is_empty());
        drop(tour);
        assert!(present(&cfg).is_ok());
    }

    #[test]
    fn une_image_est_creee_de_bout_en_bout_avec_un_serveur_deja_lance() {
        let recues = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut cfg = Config::defaut(std::path::PathBuf::from("."));
        cfg.image_url = Some(faux_serveur(recues.clone(), reponses_image));
        cfg.image_etapes = 4;
        let mut dit = Vec::new();
        let image = creer(&cfg, &demande(), &Arc::new(AtomicBool::new(false)), &mut |t| dit.push(t)).expect("l'image doit arriver");
        assert_eq!(taille_png(&image.png), Some((1, 1)));
        assert_eq!(image.modele, "premier.safetensors");
        assert_eq!(dit.len(), 1, "un seul regard trop tôt : {dit:?}");
        let recues = recues.lock().unwrap();
        let envoi = recues.iter().find(|r| r.starts_with("/prompt ")).expect("le graphe doit être envoyé");
        assert!(envoi.contains("premier.safetensors") && envoi.contains("a red \\\"boat\\\" on a lake") && envoi.contains("\"steps\":4"), "{envoi}");
        // l'espace du nom part codé (« + » ou « %20 », ComfyUI lit les deux)
        assert!(recues.iter().any(|r| r.starts_with("/view?filename=img+1.png&subfolder=atelier&type=output") || r.starts_with("/view?filename=img%201.png&subfolder=atelier&type=output")), "{:?}", recues.iter().filter(|r| r.starts_with("/view")).collect::<Vec<_>>());
        // le serveur tournait déjà : Atelier ne l'arrête pas, il lui fait vider la carte graphique
        assert!(recues.last().unwrap().starts_with("/free "), "{recues:?}");
    }

    /// Essai réel, hors de la série ordinaire : lance le ComfyUI des réglages de ce poste, lit ses modèles, l'arrête.
    /// Aucune image n'est créée. `cargo test comfyui_reel -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn comfyui_reel_demarre_donne_ses_modeles_et_s_arrete() {
        let cfg = Config::charger(std::path::PathBuf::from("."), None);
        assert!(cfg.cree_des_images(), "aucun réglage d'images sur ce poste");
        let url = cfg.adresse_images();
        assert!(!repond(&url), "un ComfyUI tourne déjà : l'essai ne doit pas y toucher");
        let debut = Instant::now();
        let mut m = demarrer(&cfg, &url, Travail::Image, &Arc::new(AtomicBool::new(false)), &mut |_| {}).expect("ComfyUI doit démarrer");
        println!("prêt en {} s ; premier modèle : {:?}", debut.elapsed().as_secs(), premier_modele(&url));
        m.arreter();
        std::thread::sleep(Duration::from_secs(2));
        assert!(!repond(&url), "ComfyUI doit être arrêté");
    }

    #[test]
    fn sans_serveur_ni_commande_l_erreur_dit_quoi_regler() {
        let mut cfg = Config::defaut(std::path::PathBuf::from("."));
        // un port où personne n'écoute
        let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        cfg.image_url = Some(format!("http://{}", ecoute.local_addr().unwrap()));
        drop(ecoute);
        let e = creer(&cfg, &demande(), &Arc::new(AtomicBool::new(false)), &mut |_| {}).err().expect("pas de serveur");
        assert!(e.contains("image_engine_command"), "{e}");
    }
}
