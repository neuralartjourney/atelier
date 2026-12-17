//! Les conversations sont gardées sur le disque, une par fichier, pour pouvoir les reprendre.

use crate::config::dossier_appli;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

pub struct Session {
    pub id: String,
    pub fichier: PathBuf,
    pub dossier_travail: PathBuf,
}

pub struct Resume {
    pub fichier: PathBuf,
    pub quand: SystemTime,
    pub titre: String,
    pub messages: usize,
}

fn nom_sur(chemin: &Path) -> String {
    let t: String = chemin
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    t.trim_matches('-').to_string()
}

pub fn dossier_sessions(dossier_travail: &Path) -> PathBuf {
    dossier_appli().join("sessions").join(nom_sur(dossier_travail))
}

pub fn horodatage() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

/// Le texte d'un contenu de message (une chaîne, ou une liste de parties).
pub fn texte_de(contenu: &Value) -> String {
    match contenu {
        Value::String(s) => s.clone(),
        Value::Array(parties) => parties
            .iter()
            .filter_map(|p| match p.get("type").and_then(Value::as_str) {
                Some("text") => p.get("text").and_then(Value::as_str).map(str::to_string),
                Some("image_url") => Some(t!("[image]").to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

impl Session {
    pub fn nouvelle(dossier_travail: &Path) -> Session {
        let id = horodatage();
        Session {
            fichier: dossier_sessions(dossier_travail).join(format!("{id}.jsonl")),
            id,
            dossier_travail: dossier_travail.to_path_buf(),
        }
    }

    pub fn reprise(fichier: &Path, dossier_travail: &Path) -> Session {
        Session {
            id: fichier.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(horodatage),
            fichier: fichier.to_path_buf(),
            dossier_travail: dossier_travail.to_path_buf(),
        }
    }

    /// Réécrit le fichier entier : une ligne d'en-tête, puis un message par ligne.
    pub fn sauver(&self, messages: &[Value]) {
        if messages.is_empty() {
            return;
        }
        let Some(parent) = self.fichier.parent() else { return };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let mut texte = json!({"type": "session", "id": self.id, "dossier": self.dossier_travail.to_string_lossy()}).to_string();
        texte.push('\n');
        for m in messages {
            texte.push_str(&m.to_string());
            texte.push('\n');
        }
        let provisoire = self.fichier.with_extension("jsonl.tmp");
        if std::fs::write(&provisoire, texte).is_ok() {
            let _ = std::fs::rename(&provisoire, &self.fichier);
        }
    }
}

pub fn charger(fichier: &Path) -> Option<Vec<Value>> {
    let texte = std::fs::read_to_string(fichier).ok()?;
    let messages: Vec<Value> = texte
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v.get("role").is_some())
        .collect();
    (!messages.is_empty()).then_some(messages)
}

/// Ce qu'on sait déjà d'un fichier de conversation : sa date et sa taille quand il a été lu, son titre et son nombre
/// de messages (None : illisible). La fenêtre relit la liste toutes les trois secondes : seuls les fichiers qui ont
/// changé sont ouverts.
type Connu = (SystemTime, u64, Option<(String, usize)>);
static CONNUS: Mutex<Option<HashMap<PathBuf, Connu>>> = Mutex::new(None);

fn titre_et_nombre(fichier: &Path) -> Option<(String, usize)> {
    let messages = charger(fichier)?;
    let titre = messages
        .iter()
        .find(|m| m.get("role").and_then(Value::as_str) == Some("user"))
        .map(|m| texte_de(&m["content"]))
        .unwrap_or_default();
    Some((titre.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(70).collect(), messages.len()))
}

/// Les conversations du dossier, de la plus récente à la plus ancienne.
pub fn lister(dossier_travail: &Path) -> Vec<Resume> {
    let mut liste: Vec<Resume> = Vec::new();
    let Ok(entrees) = std::fs::read_dir(dossier_sessions(dossier_travail)) else { return liste };
    let mut garde = CONNUS.lock().unwrap_or_else(|e| e.into_inner());
    let connus = garde.get_or_insert_with(HashMap::new);
    for e in entrees.flatten() {
        let fichier = e.path();
        if fichier.extension().and_then(|x| x.to_str()) != Some("jsonl") {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&fichier) else { continue };
        let (quand, taille) = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
        let lu = match connus.get(&fichier) {
            Some((q, t, lu)) if *q == quand && *t == taille => lu.clone(),
            _ => {
                let lu = titre_et_nombre(&fichier);
                connus.insert(fichier.clone(), (quand, taille, lu.clone()));
                lu
            }
        };
        if let Some((titre, messages)) = lu {
            liste.push(Resume { fichier, quand, titre, messages });
        }
    }
    liste.sort_by(|a, b| b.quand.cmp(&a.quand));
    liste
}

/// Met une conversation à la corbeille d'Atelier (`.atelier\corbeille\<dossier>\`) : rien n'est détruit, on peut la
/// remettre dans `sessions` à la main. Renvoie son nouvel emplacement.
pub fn mettre_a_la_corbeille(fichier: &Path) -> std::io::Result<PathBuf> {
    let dossier = fichier.parent().and_then(|p| p.file_name()).map(|n| n.to_os_string()).unwrap_or_default();
    let corbeille = dossier_appli().join("corbeille").join(dossier);
    std::fs::create_dir_all(&corbeille)?;
    let nom = fichier.file_name().ok_or_else(|| std::io::Error::other("chemin sans nom de fichier"))?;
    let mut cible = corbeille.join(nom);
    if cible.exists() {
        let stem = fichier.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        cible = corbeille.join(format!("{stem}-{}.jsonl", horodatage()));
    }
    std::fs::rename(fichier, &cible)?;
    Ok(cible)
}

pub fn age(quand: SystemTime) -> String {
    let s = SystemTime::now().duration_since(quand).map(|d| d.as_secs()).unwrap_or(0);
    match s {
        0..=89 => t!("à l'instant").to_string(),
        90..=5399 => t!("il y a {n} min", n = s / 60),
        5400..=129_599 => t!("il y a {n} h", n = s / 3600),
        _ => t!("il y a {n} j", n = s / 86_400),
    }
}

/// Les dossiers de travail qui ont des conversations enregistrées, du plus récemment utilisé au plus ancien.
pub fn dossiers_connus() -> Vec<PathBuf> {
    let mut liste: Vec<(SystemTime, PathBuf)> = Vec::new();
    let Ok(entrees) = std::fs::read_dir(dossier_appli().join("sessions")) else { return Vec::new() };
    for e in entrees.flatten() {
        let Ok(fichiers) = std::fs::read_dir(e.path()) else { continue };
        // la conversation la plus récente du dossier dit de quel dossier de travail il s'agit
        let recent = fichiers
            .flatten()
            .filter(|f| f.path().extension().and_then(|x| x.to_str()) == Some("jsonl"))
            .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
            .max_by_key(|(quand, _)| *quand);
        let Some((quand, fichier)) = recent else { continue };
        // seule la première ligne compte : le reste (des images, parfois) n'est pas lu
        let Some(premiere) = std::fs::File::open(&fichier).ok().and_then(|f| BufReader::new(f).lines().next()?.ok()) else { continue };
        let Ok(entete) = serde_json::from_str::<Value>(&premiere) else { continue };
        let Some(dossier) = entete.get("dossier").and_then(Value::as_str).map(PathBuf::from) else { continue };
        if dossier.is_dir() {
            liste.push((quand, dossier));
        }
    }
    liste.sort_by(|a, b| b.0.cmp(&a.0));
    liste.into_iter().map(|(_, d)| d).collect()
}
