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
    /// La date et la taille du fichier quand cette fenêtre l'a lu ou écrit : s'il a changé, une autre fenêtre y travaille.
    vu: Option<(SystemTime, u64)>,
}

fn etat_du_fichier(fichier: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(fichier).ok()?;
    Some((m.modified().ok()?, m.len()))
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
        // le numéro du programme distingue deux fenêtres ouvertes dans la même seconde
        let id = format!("{}-{}", horodatage(), std::process::id());
        Session {
            fichier: dossier_sessions(dossier_travail).join(format!("{id}.jsonl")),
            id,
            dossier_travail: dossier_travail.to_path_buf(),
            vu: None,
        }
    }

    pub fn reprise(fichier: &Path, dossier_travail: &Path) -> Session {
        Session {
            id: fichier.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(horodatage),
            fichier: fichier.to_path_buf(),
            dossier_travail: dossier_travail.to_path_buf(),
            vu: etat_du_fichier(fichier),
        }
    }

    /// Réécrit le fichier entier : une ligne d'en-tête, puis un message par ligne. Vrai si une autre fenêtre avait écrit
    /// dans ce fichier entre-temps : il est alors laissé tel quel, et cette conversation continue dans un fichier à part.
    pub fn sauver(&mut self, messages: &[Value]) -> std::io::Result<bool> {
        if messages.is_empty() {
            return Ok(false);
        }
        let Some(parent) = self.fichier.parent().map(Path::to_path_buf) else { return Ok(false) };
        std::fs::create_dir_all(&parent)?;
        let mut nom_d_avant = None;
        let a_part = self.vu.is_some() && etat_du_fichier(&self.fichier).is_some_and(|e| Some(e) != self.vu);
        if a_part {
            nom_d_avant = titre_note(&self.fichier);
            let base = format!("{}-{}", horodatage(), std::process::id());
            self.id = (0..).map(|n| if n == 0 { base.clone() } else { format!("{base}-{n}") }).find(|id| !parent.join(format!("{id}.jsonl")).exists()).unwrap_or(base);
            self.fichier = parent.join(format!("{}.jsonl", self.id));
        }
        // Le nom est choisi une fois pour toutes : un résumé, qui remplace les premiers messages, ne le change plus.
        let anciens = if titre_note(&self.fichier).is_none() { charger(&self.fichier) } else { None };
        let titre = nom_d_avant.unwrap_or_else(|| titre_de(&self.fichier, anciens.as_deref().unwrap_or(messages), &dossier_appli().join("archives")));
        let mut texte = json!({"type": "session", "id": self.id, "dossier": self.dossier_travail.to_string_lossy(), "titre": titre}).to_string();
        texte.push('\n');
        for m in messages {
            texte.push_str(&m.to_string());
            texte.push('\n');
        }
        let provisoire = self.fichier.with_extension("jsonl.tmp");
        std::fs::write(&provisoire, texte).and_then(|_| std::fs::rename(&provisoire, &self.fichier)).inspect_err(|_| {
            let _ = std::fs::remove_file(&provisoire);
        })?;
        self.vu = etat_du_fichier(&self.fichier);
        Ok(a_part)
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
    let titre = titre_de(fichier, &messages, &dossier_appli().join("archives"));
    // une copie gardée par « revenir ici » porte le même nom que l'originale : on la distingue
    let copie = fichier.file_stem().is_some_and(|n| n.to_string_lossy().contains(MARQUE_COPIE));
    Some((if copie { t!("Copie : {titre}", titre = titre) } else { titre }, messages.len()))
}

const MARQUE_COPIE: &str = "-avant-rembobinage-";

/// La première ligne d'un fichier de conversation (son en-tête), sans lire le reste.
fn entete(fichier: &Path) -> Option<Value> {
    let premiere = BufReader::new(std::fs::File::open(fichier).ok()?).lines().next()?.ok()?;
    serde_json::from_str(&premiere).ok()
}

/// Le nom écrit dans le fichier, s'il y en a un.
fn titre_note(fichier: &Path) -> Option<String> {
    entete(fichier)?.get("titre").and_then(Value::as_str).filter(|t| !t.is_empty()).map(str::to_string)
}

/// Un nom court tiré d'un message : sans les chemins d'images, qui ne disent rien du sujet.
fn en_titre(texte: &str) -> String {
    let images = regex::Regex::new(r#"(?i)"?[a-z]:[\\/][^"<>|\n]*?\.(?:png|jpe?g|webp|gif|bmp)"?"#).unwrap();
    let court = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(70).collect::<String>().trim_end().to_string();
    let sans = court(&images.replace_all(texte, " ").replace(t!("[image]"), " "));
    if sans.is_empty() {
        court(texte)
    } else {
        sans
    }
}

/// Le nom d'une conversation : celui noté dans le fichier, sinon celui de l'originale pour une copie, sinon le premier
/// message de la personne. Si un résumé l'a remplacé, il est cherché dans l'historique complet gardé à ce moment-là.
fn titre_de(fichier: &Path, messages: &[Value], archives: &Path) -> String {
    if let Some(t) = titre_note(fichier) {
        return t;
    }
    let nom = fichier.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let origine = nom.split(MARQUE_COPIE).next().unwrap_or(&nom);
    if origine != nom {
        if let Some(t) = titre_note(&fichier.with_file_name(format!("{origine}.jsonl"))) {
            return t;
        }
    }
    let premier = messages.iter().find(|m| m.get("role").and_then(Value::as_str) == Some("user"));
    if let Some(m) = premier.filter(|m| crate::agent::est_message_personne(m)) {
        return en_titre(&texte_de(&m["content"]));
    }
    let mut gardees: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(archives)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().strip_prefix(origine).is_some_and(|r| r.starts_with('-') && r.ends_with(".md")))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    gardees.sort();
    let des_archives = gardees.iter().find_map(|(_, f)| premier_message_archive(&std::fs::read_to_string(f).ok()?));
    let reste = || messages.iter().find(|m| crate::agent::est_message_personne(m)).map(|m| texte_de(&m["content"]));
    des_archives.or_else(reste).map(|t| en_titre(&t)).unwrap_or_default()
}

/// Le premier message de la personne dans un historique complet (« ## user » ouvre chacun de ses messages).
fn premier_message_archive(texte: &str) -> Option<String> {
    texte.split("\n## user\n").skip(1).find_map(|m| {
        let fin = ["\n## assistant\n", "\n## tool\n"].iter().filter_map(|b| m.find(b)).min().unwrap_or(m.len());
        let t = m[..fin].trim();
        (!t.is_empty() && crate::agent::est_message_personne(&json!({"role": "user", "content": t}))).then(|| t.to_string())
    })
}

/// Où garder l'historique complet avant un résumé : toujours un nouveau fichier, même après une reprise.
pub fn archive_neuve(dossier: &Path, id: &str) -> PathBuf {
    (1..).map(|n| dossier.join(format!("{id}-{n}.md"))).find(|f| !f.exists()).unwrap_or_default()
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
        let Some(entete) = entete(&fichier) else { continue };
        let Some(dossier) = entete.get("dossier").and_then(Value::as_str).map(PathBuf::from) else { continue };
        if dossier.is_dir() {
            liste.push((quand, dossier));
        }
    }
    liste.sort_by(|a, b| b.0.cmp(&a.0));
    liste.into_iter().map(|(_, d)| d).collect()
}

#[cfg(test)]
mod essais {
    use super::*;

    fn moi(t: &str) -> Value {
        json!({"role": "user", "content": t})
    }

    #[test]
    fn une_conversation_garde_son_nom_apres_un_resume_et_une_reprise() {
        let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("noms");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("20260101-120000.jsonl");
        let resume = moi(&format!("{}\n\nNote", crate::agent::entete_resume()));
        let mut s = Session::reprise(&f, &d);
        s.sauver(&[moi("\"C:\\images\\a b.png\" Répare le moteur")]).unwrap();
        assert_eq!(titre_note(&f).as_deref(), Some("Répare le moteur"), "sans le chemin de l'image");
        // résumé, puis reprise avec un nouveau message : le nom ne bouge pas
        s.sauver(std::slice::from_ref(&resume)).unwrap();
        Session::reprise(&f, &d).sauver(&[resume.clone(), moi("Autre chose")]).unwrap();
        assert_eq!(titre_et_nombre(&f), Some(("Répare le moteur".to_string(), 2)));
        // la copie d'un retour en arrière porte ce nom, avec une marque
        let copie = d.join("20260101-120000-avant-rembobinage-20260102-120000.jsonl");
        Session::reprise(&copie, &d).sauver(std::slice::from_ref(&resume)).unwrap();
        assert_eq!(titre_et_nombre(&copie).unwrap().0, "Copie : Répare le moteur");
        // un ancien fichier déjà résumé, sans nom : il est retrouvé dans l'historique complet
        let vieux = d.join("20250101-120000.jsonl");
        std::fs::write(d.join("20250101-120000-1.md"), "# Historique\n\n## user\nLa vraie demande\n\n## assistant\nOui\n").unwrap();
        assert_eq!(titre_de(&vieux, &[resume, moi("La suite")], &d), "La vraie demande");
        // un nouveau résumé n'écrase jamais l'historique déjà gardé
        assert_eq!(archive_neuve(&d, "20250101-120000"), d.join("20250101-120000-2.md"));
    }
}
