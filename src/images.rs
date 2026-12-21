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
        if c.is_ascii_alphanumeric() {
            nom.push(c.to_ascii_lowercase());
        } else if !nom.is_empty() && !nom.ends_with('-') {
            nom.push('-');
        }
    }
    let nom = nom.trim_matches('-').to_string();
    if nom.is_empty() { "image".to_string() } else { nom }
}

fn graine_au_hasard() -> u64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    ((t ^ (t >> 29)) as u64) % (1 << 48)
}

/// Écrit l'image sans jamais écraser un fichier : si le nom a été pris pendant la création, le suivant est essayé.
/// Renvoie le chemin réellement écrit.
pub fn enregistrer(voulu: &Path, png: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    if let Some(parent) = voulu.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut chemin = voulu.to_path_buf();
    for _ in 0..50 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&chemin) {
            Ok(mut f) => return f.write_all(png).map(|_| chemin),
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
    let dossier = voulu.parent().map(Path::to_path_buf).unwrap_or_default();
    (2..10_000).map(|n| dossier.join(format!("{base}-{n}.png"))).find(|p| !p.exists()).unwrap_or_else(|| voulu.to_path_buf())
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

/// Remplit un graphe à soi (exporté de ComfyUI au format « API ») : partout où il contient {{prompt}}, {{width}},
/// {{height}} ou {{seed}}, Atelier met la description, la taille et la graine.
pub fn remplir(graphe: &mut Value, d: &Demande) {
    match graphe {
        Value::String(s) => match s.trim() {
            "{{width}}" => *graphe = json!(d.largeur),
            "{{height}}" => *graphe = json!(d.hauteur),
            "{{seed}}" => *graphe = json!(d.graine),
            // une marque au milieu d'un texte plus long est remplacée sur place
            _ if s.contains("{{") => {
                *s = s
                    .replace("{{prompt}}", &d.description)
                    .replace("{{width}}", &d.largeur.to_string())
                    .replace("{{height}}", &d.hauteur.to_string())
                    .replace("{{seed}}", &d.graine.to_string())
            }
            _ => {}
        },
        Value::Array(a) => a.iter_mut().for_each(|v| remplir(v, d)),
        Value::Object(o) => o.values_mut().for_each(|v| remplir(v, d)),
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
    let url = cfg.adresse_images();
    if cfg.image_cmd.is_none() && !repond(&url) {
        return Err(tm!("Le moteur d'images ne répond pas à {url}. La personne doit lancer ComfyUI, ou indiquer la commande qui le lance (réglage « image_engine_command »).", url = url));
    }
    Ok(())
}

fn http(delai: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(delai).build()
}

fn json_de(rep: ureq::Response) -> Option<Value> {
    serde_json::from_reader(rep.into_reader().take(IMAGE_OCTETS_MAX)).ok()
}

/// Vrai si le serveur d'images répond à cette adresse.
pub fn repond(url: &str) -> bool {
    http(Duration::from_secs(2)).get(&format!("{url}/system_stats")).call().is_ok()
}

/// Le premier modèle complet que le serveur connaît (son dossier « checkpoints »).
fn premier_modele(url: &str) -> Result<String, String> {
    let rep = http(Duration::from_secs(20))
        .get(&format!("{url}/object_info/CheckpointLoaderSimple"))
        .call()
        .map_err(|e| tm!("Le moteur d'images n'a pas donné la liste de ses modèles : {e}", e = e))?;
    let v = json_de(rep).unwrap_or(Value::Null);
    let champ = &v["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"];
    // selon la version de ComfyUI : [[noms…]] ou ["COMBO", {"options": [noms…]}]
    let noms = champ.get(0).and_then(Value::as_array).or_else(|| champ.get(1).and_then(|o| o.get("options")).and_then(Value::as_array));
    noms.and_then(|n| n.iter().filter_map(Value::as_str).next())
        .map(str::to_string)
        .ok_or_else(|| tm!("Le moteur d'images n'a aucun modèle : la personne doit en ranger un dans le dossier models/checkpoints de ComfyUI, ou indiquer son propre graphe (réglage « image_workflow »).").to_string())
}

/// Ce que ComfyUI répond quand il refuse un graphe ou qu'un nœud échoue, en une ou deux lignes.
fn raison(v: &Value) -> String {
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
fn image_rendue(entree: &Value) -> Option<(String, String, String)> {
    let toutes: Vec<(String, String, String)> = entree["outputs"]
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

/// Envoie le graphe, attend l'image et la rapporte. Le serveur doit déjà répondre. `lance` : le serveur, si c'est
/// Atelier qui l'a lancé, pour voir tout de suite s'il s'arrête en chemin.
fn produire(cfg: &Config, url: &str, d: &Demande, annule: &Arc<AtomicBool>, mut lance: Option<&mut Moteur>, dire: &mut dyn FnMut(String)) -> Result<(Vec<u8>, String), String> {
    let (graphe, modele) = match lire_graphe(cfg)? {
        Some(mut g) => {
            remplir(&mut g, d);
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
    let envoi = json!({"prompt": graphe, "client_id": format!("atelier-{}", d.graine)});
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
    let rendue = loop {
        if annule.load(Ordering::Relaxed) {
            let _ = poster(url, "/interrupt", &json!({"prompt_id": id}), Duration::from_secs(5));
            let _ = poster(url, "/queue", &json!({"delete": [id]}), Duration::from_secs(5));
            return Err(tm!("Création de l'image interrompue par la personne.").to_string());
        }
        if debut.elapsed() > Duration::from_secs(CREATION_MAX_S) {
            let _ = poster(url, "/interrupt", &json!({"prompt_id": id}), Duration::from_secs(5));
            // sans cela, un travail encore en file partirait plus tard et reprendrait la carte graphique
            let _ = poster(url, "/queue", &json!({"delete": [id]}), Duration::from_secs(5));
            return Err(tm!("L'image n'est pas prête après {minutes} minutes : création abandonnée.", minutes = CREATION_MAX_S / 60));
        }
        if let Some(m) = lance.as_deref_mut() {
            if let Some(code) = m.termine() {
                return Err(tm!("Le moteur d'images s'est arrêté pendant la création (code {code}).\n{fin}", code = code, fin = m.fin_du_journal(8)));
            }
        }
        let reponse = lecteur.get(&format!("{url}/history/{id}")).call();
        sans_reponse = if reponse.is_ok() { 0 } else { sans_reponse + 1 };
        if sans_reponse >= SANS_REPONSE_MAX {
            return Err(tm!("Le moteur d'images ne répond plus : il s'est sans doute arrêté (manque de mémoire ?). Aucune image n'a été créée.").to_string());
        }
        if let Some(entree) = reponse.ok().and_then(json_de).and_then(|v| v.get(&id).cloned()) {
            if entree["status"]["status_str"].as_str() == Some("error") {
                return Err(tm!("Le moteur d'images a échoué :\n{raison}", raison = raison(&entree)));
            }
            match image_rendue(&entree) {
                Some(i) => break i,
                None => return Err(tm!("Le moteur d'images a fini sans rendre d'image : le graphe doit se terminer par un nœud SaveImage.").to_string()),
            }
        }
        dire(t!("création de l'image… {secondes} s", secondes = debut.elapsed().as_secs()));
        std::thread::sleep(Duration::from_millis(1000));
    };
    let (nom, sous_dossier, genre) = rendue;
    let rep = http(Duration::from_secs(120))
        .get(&format!("{url}/view"))
        .query("filename", &nom)
        .query("subfolder", &sous_dossier)
        .query("type", &genre)
        .call()
        .map_err(|e| tm!("L'image est faite mais n'a pas pu être récupérée : {e}", e = e))?;
    let mut octets = Vec::new();
    rep.into_reader().take(IMAGE_OCTETS_MAX).read_to_end(&mut octets).map_err(|e| tm!("L'image est faite mais n'a pas pu être récupérée : {e}", e = e))?;
    if !octets.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Err(tm!("Le moteur d'images n'a pas rendu une image PNG : le graphe doit se terminer par un nœud SaveImage.").to_string());
    }
    Ok((octets, modele))
}

/// Lance le serveur d'images et attend qu'il réponde.
fn demarrer(cfg: &Config, url: &str, annule: &Arc<AtomicBool>, dire: &mut dyn FnMut(String)) -> Result<Moteur, String> {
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
            return Err(tm!("Création de l'image interrompue par la personne.").to_string());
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

/// Crée une image. Si Atelier a dû lancer le serveur d'images, il l'arrête ensuite ; s'il tournait déjà, il lui
/// demande seulement de vider la carte graphique. Dans les deux cas la carte est rendue au modèle de texte.
pub fn creer(cfg: &Config, d: &Demande, annule: &Arc<AtomicBool>, dire: &mut dyn FnMut(String)) -> Result<Image, String> {
    let url = cfg.adresse_images();
    let debut = Instant::now();
    let mut lance = if repond(&url) { None } else { Some(demarrer(cfg, &url, annule, dire)?) };
    let resultat = produire(cfg, &url, d, annule, lance.as_mut(), dire);
    match lance {
        Some(mut m) => m.arreter(),
        None => {
            let _ = poster(&url, "/free", &json!({"unload_models": true, "free_memory": true}), Duration::from_secs(10));
        }
    }
    resultat.map(|(png, modele)| Image { png, modele, duree: debut.elapsed() })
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
mod essais {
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
        assert_eq!(nom_de("été"), "t");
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
        remplir(&mut g, &demande());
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
    fn petit_png() -> Vec<u8> {
        let mut octets = Vec::new();
        {
            let mut e = png::Encoder::new(&mut octets, 1, 1);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&[255, 0, 0, 255]).unwrap();
        }
        octets
    }

    /// Un faux ComfyUI : il note les demandes reçues et répond comme le vrai, sans carte graphique.
    fn faux_serveur(recues: Arc<std::sync::Mutex<Vec<String>>>) -> String {
        let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", ecoute.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut vus = 0;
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
                let (genre, reponse): (&str, Vec<u8>) = if chemin.starts_with("/object_info/") {
                    ("application/json", json!({"CheckpointLoaderSimple": {"input": {"required": {"ckpt_name": [["premier.safetensors", "second.safetensors"]]}}}}).to_string().into_bytes())
                } else if chemin == "/prompt" {
                    ("application/json", json!({"prompt_id": "abc"}).to_string().into_bytes())
                } else if chemin == "/history/abc" {
                    vus += 1;
                    // le premier regard arrive trop tôt : rien encore
                    let v = if vus < 2 { json!({}) } else { json!({"abc": {"status": {"status_str": "success"}, "outputs": {"7": {"images": [{"filename": "img 1.png", "subfolder": "atelier", "type": "output"}]}}}}) };
                    ("application/json", v.to_string().into_bytes())
                } else if chemin.starts_with("/view?") {
                    ("image/png", petit_png())
                } else {
                    ("application/json", b"{}".to_vec())
                };
                let _ = write!(flux, "HTTP/1.1 200 OK\r\nContent-Type: {genre}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", reponse.len());
                let _ = flux.write_all(&reponse);
            }
        });
        url
    }

    #[test]
    fn une_image_est_creee_de_bout_en_bout_avec_un_serveur_deja_lance() {
        let recues = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut cfg = Config::defaut(std::path::PathBuf::from("."));
        cfg.image_url = Some(faux_serveur(recues.clone()));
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
        let mut m = demarrer(&cfg, &url, &Arc::new(AtomicBool::new(false)), &mut |_| {}).expect("ComfyUI doit démarrer");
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
