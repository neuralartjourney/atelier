//! Les outils que le modèle peut appeler : lire, écrire, modifier, lister, chercher, lancer une commande...

use crate::config::Config;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

// Les limites chiffrées (les mêmes que dans le mode d'emploi).
pub const LECTURE_LIGNES_DEFAUT: usize = 2000;
pub const LECTURE_LARGEUR_MAX: usize = 2000;
/// Un fichier plus gros que cela ne se lit pas d'un bloc : il faut offset et limit.
pub const LECTURE_OCTETS_MAX: u64 = 262_144;
/// Une lecture ne renvoie pas plus de 25000 jetons ; on compte quatre caractères par jeton.
pub const LECTURE_JETONS_MAX: usize = 25_000;
pub const CARACTERES_PAR_JETON: usize = 4;
pub const LECTURE_CARACTERES_MAX: usize = LECTURE_JETONS_MAX * CARACTERES_PAR_JETON;
/// Sortie d'une commande renvoyée au modèle : 30000 caractères par défaut, réglable entre 4000 et 128000 ;
/// le surplus est gardé dans un fichier.
pub const SORTIE_MAX: usize = 30_000;
pub const SORTIE_MIN_REGLABLE: usize = 4_000;
pub const SORTIE_MAX_REGLABLE: usize = 128_000;
pub const DELAI_COMMANDE_DEFAUT_MS: u64 = 120_000;
pub const DELAI_COMMANDE_MAX_MS: u64 = 600_000;
pub const LISTE_MAX: usize = 100;
pub const RECHERCHE_MAX: usize = 250;
/// Une ligne de résultat de recherche est coupée à 500 colonnes.
pub const RECHERCHE_LARGEUR_MAX: usize = 500;
/// Les dossiers des outils de suivi de versions ne sont jamais fouillés.
pub const DOSSIERS_EXCLUS: [&str; 6] = [".git", ".svn", ".hg", ".bzr", ".jj", ".sl"];
pub const PAGE_WEB_OCTETS_MAX: u64 = 2_000_000;
/// Au-delà, un fichier n'est plus chargé en entier : Read le lit au fil de l'eau, Grep le saute en le disant.
pub const FICHIER_EN_MEMOIRE_MAX: u64 = 64_000_000;
/// Dans un dossier, Grep ne fouille pas les fichiers plus gros que cela (un fichier nommé par « path » l'est toujours).
pub const RECHERCHE_OCTETS_MAX: u64 = 5_000_000;
/// Ce qu'une commande peut écrire avant que le milieu de sa sortie soit jeté (le début et la fin sont gardés).
const TUBE_OCTETS_MAX: usize = 4_000_000;
/// Code de sortie rendu quand la dernière instruction PowerShell a échoué sans programme extérieur (une cmdlet).
const CODE_CMDLET: i32 = 90_001;
/// Les copies de sécurité des fichiers modifiés sont gardées trente jours.
#[cfg_attr(test, allow(dead_code))]
const COPIES_JOURS: u64 = 30;

#[derive(Clone, Debug)]
pub struct LigneDiff {
    pub signe: char,
    pub numero: usize,
    pub texte: String,
}

#[derive(Clone, Debug)]
pub struct Tache {
    pub texte: String,
    pub etat: String,
}

#[derive(Clone, Debug, Default)]
pub enum Vue {
    #[default]
    Rien,
    Diff { ajouts: usize, retraits: usize, lignes: Vec<LigneDiff> },
    Taches(Vec<Tache>),
    /// Une image créée, à montrer dans la conversation.
    Image(PathBuf),
    /// Une vidéo créée, montrée par sa première image.
    Video { fichier: PathBuf, affiche: Option<PathBuf> },
}

#[derive(Clone, Debug, Default)]
pub struct Sortie {
    pub texte: String,
    pub erreur: bool,
    pub apercu: String,
    pub vue: Vue,
}

impl Sortie {
    fn ok(texte: String, apercu: impl Into<String>) -> Sortie {
        Sortie { texte, erreur: false, apercu: apercu.into(), vue: Vue::Rien }
    }
    pub fn echec(texte: impl Into<String>) -> Sortie {
        let t: String = texte.into();
        let apercu = t.lines().next().unwrap_or("").chars().take(160).collect();
        Sortie { texte: t, erreur: true, apercu, vue: Vue::Rien }
    }
}

pub struct Sauvegarde {
    pub chemin: PathBuf,
    pub ancien: Option<Vec<u8>>,
    /// Ce qui a été écrit : si le fichier a encore changé depuis, sa version du moment est mise de côté avant d'annuler.
    pub ecrit: Vec<u8>,
}

#[derive(Default)]
pub struct EtatOutils {
    /// Fichiers lus pendant la session, avec leur date de modification au moment de la lecture.
    pub lus: HashMap<String, Option<SystemTime>>,
    pub sauvegardes: Vec<Sauvegarde>,
    pub taches: Vec<Tache>,
    /// La dernière capture d'écran (PNG), à montrer au modèle après les résultats des outils.
    pub image_en_attente: Option<Vec<u8>>,
    /// Les commandes lancées en fond (un serveur, une longue construction). Elles s'arrêtent avec la conversation.
    pub fonds: Vec<Fond>,
    pub fonds_lances: u32,
}

pub struct Fond {
    pub numero: u32,
    pub commande: String,
    pub journal: PathBuf,
    pub programme: crate::moteur::Moteur,
}

pub fn cle(chemin: &Path) -> String {
    chemin.to_string_lossy().replace('/', "\\").to_lowercase()
}

pub fn resoudre(cfg: &Config, chemin: &str) -> PathBuf {
    let c = chemin.trim().trim_matches('"');
    let p = PathBuf::from(c);
    let abs = if p.is_absolute() { p } else { cfg.cwd.join(p) };
    // Retire les « . » et « .. » sans toucher au disque.
    let mut propre = PathBuf::new();
    for partie in abs.components() {
        match partie {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                propre.pop();
            }
            autre => propre.push(autre.as_os_str()),
        }
    }
    propre
}

/// Le chemin tel qu'on le montre : relatif au dossier de travail quand c'est possible.
pub fn chemin_court(cfg: &Config, chemin: &Path) -> String {
    match chemin.strip_prefix(&cfg.cwd) {
        Ok(r) if !r.as_os_str().is_empty() => r.to_string_lossy().replace('\\', "/"),
        _ => chemin.to_string_lossy().to_string(),
    }
}

/// Vrai si ce chemin est dans l'un des dossiers permis, pour de vrai : une jonction posée dans le projet ne mène pas ailleurs.
pub fn dans_les_dossiers(cfg: &Config, chemin: &Path) -> bool {
    let dedans = |c: &str, base: &Path| {
        let base = cle(base);
        c == base || c.starts_with(&format!("{}\\", base.trim_end_matches('\\')))
    };
    let dossiers = || std::iter::once(&cfg.cwd).chain(cfg.extra_dirs.iter());
    let c = cle(chemin);
    // d'abord le texte : un partage réseau n'est pas ouvert pour une simple question
    if !dossiers().any(|d| dedans(&c, d)) {
        return false;
    }
    let reel = cle(&chemin_reel(chemin));
    dossiers().any(|d| dedans(&reel, &chemin_reel(d)))
}

/// Retire le « \\\\?\\ » que Windows ajoute aux chemins complets (« \\\\?\\UNC\\serveur » pour un partage réseau).
pub fn sans_prefixe_long(chemin: &Path) -> PathBuf {
    let c = chemin.to_string_lossy();
    match c.strip_prefix("\\\\?\\UNC\\") {
        Some(r) => PathBuf::from(format!("\\\\{r}")),
        None => PathBuf::from(c.strip_prefix("\\\\?\\").unwrap_or(&c)),
    }
}

/// Le chemin une fois suivis les liens et les jonctions. Ce qui n'existe pas encore est ajouté tel quel ; vide si un lien
/// ne mène nulle part.
pub fn chemin_reel(chemin: &Path) -> PathBuf {
    for a in chemin.ancestors() {
        if let Ok(r) = std::fs::canonicalize(a) {
            let r = sans_prefixe_long(&r);
            return match chemin.strip_prefix(a) {
                Ok(reste) if !reste.as_os_str().is_empty() => r.join(reste),
                _ => r,
            };
        }
        if std::fs::symlink_metadata(a).is_ok() {
            return PathBuf::new();
        }
    }
    chemin.to_path_buf()
}

fn chaine<'a>(args: &'a Value, nom: &str) -> Option<&'a str> {
    args.get(nom).and_then(Value::as_str)
}

fn entier(args: &Value, nom: &str) -> Option<u64> {
    match args.get(nom) {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_f64().map(|f| f.max(0.0) as u64)),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

fn booleen(args: &Value, nom: &str) -> bool {
    match args.get(nom) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => matches!(s.trim().to_lowercase().as_str(), "true" | "1" | "oui" | "yes"),
        _ => false,
    }
}

fn couper(texte: &str, max: usize) -> String {
    if texte.chars().count() <= max {
        return texte.to_string();
    }
    let t: String = texte.chars().take(max.saturating_sub(1)).collect();
    format!("{t}…")
}

/// Garde le début et la fin d'une longue sortie.
pub fn tronquer_milieu(texte: &str, max: usize) -> String {
    let n = texte.chars().count();
    if n <= max {
        return texte.to_string();
    }
    let moitie = max / 2;
    let debut: String = texte.chars().take(moitie).collect();
    let fin: String = texte.chars().skip(n - moitie).collect();
    format!("{debut}\n\n{}\n\n{fin}", tm!("[... {n} caractères retirés au milieu ...]", n = n - 2 * moitie))
}

// ------------------------------------------------------------------------------------------ définitions

pub fn definitions(avec_assistant: bool, ecran: bool, images: bool, navigateur: bool) -> Vec<Value> {
    let mut d = vec![
        outil("Read", tm!("Lit un fichier texte, ou montre une image (png, jpg, gif, bmp, webp). Pour un texte, renvoie les lignes numérotées. Par défaut les 2000 premières lignes ; pour un grand fichier, utiliser offset et limit. À faire avant toute modification d'un fichier."),
            json!({"file_path": {"type": "string", "description": tm!("Chemin du fichier (absolu, ou relatif au dossier de travail).")},
                   "offset": {"type": "integer", "description": tm!("Numéro de la première ligne à lire (à partir de 1).")},
                   "limit": {"type": "integer", "description": tm!("Nombre de lignes à lire.")}}),
            &["file_path"]),
        outil("Write", tm!("Crée un fichier ou remplace tout son contenu. Un fichier existant doit avoir été lu avant. Pour un petit changement, préférer Edit."),
            json!({"file_path": {"type": "string", "description": tm!("Chemin du fichier.")},
                   "content": {"type": "string", "description": tm!("Le contenu complet du fichier.")}}),
            &["file_path", "content"]),
        outil("Edit", tm!("Remplace un passage exact dans un fichier déjà lu. old_string doit être copié tel quel (indentation comprise, sans les numéros de ligne) et n'apparaître qu'une fois, sauf avec replace_all."),
            json!({"file_path": {"type": "string", "description": tm!("Chemin du fichier.")},
                   "old_string": {"type": "string", "description": tm!("Le texte exact à remplacer.")},
                   "new_string": {"type": "string", "description": tm!("Le texte qui le remplace.")},
                   "replace_all": {"type": "boolean", "description": tm!("Remplacer toutes les occurrences (faux par défaut).")}}),
            &["file_path", "old_string", "new_string"]),
        outil("Glob", tm!("Trouve des fichiers par motif de nom, par exemple **/*.rs ou src/**/*.json. Résultats du plus récent au plus ancien, 100 au plus."),
            json!({"pattern": {"type": "string", "description": tm!("Le motif.")},
                   "path": {"type": "string", "description": tm!("Dossier où chercher (par défaut le dossier de travail).")}}),
            &["pattern"]),
        outil("Grep", tm!("Cherche une expression régulière dans le contenu des fichiers. output_mode : files_with_matches (défaut, les fichiers), content (les lignes avec leur numéro) ou count."),
            json!({"pattern": {"type": "string", "description": tm!("Expression régulière.")},
                   "path": {"type": "string", "description": tm!("Fichier ou dossier (par défaut le dossier de travail).")},
                   "glob": {"type": "string", "description": tm!("Ne garder que les fichiers de ce motif, par exemple *.py.")},
                   "output_mode": {"type": "string", "enum": ["files_with_matches", "content", "count"]},
                   "case_insensitive": {"type": "boolean", "description": tm!("Ignorer la casse.")},
                   "context": {"type": "integer", "description": tm!("Lignes de contexte autour de chaque résultat (mode content).")},
                   "multiline": {"type": "boolean", "description": tm!("Le motif peut couvrir plusieurs lignes et le point y vaut aussi un saut de ligne (faux par défaut).")},
                   "head_limit": {"type": "integer", "description": tm!("Nombre maximal de résultats (250 par défaut ; 0 pour tout avoir).")},
                   "offset": {"type": "integer", "description": tm!("Nombre de résultats à sauter avant de commencer (0 par défaut).")}}),
            &["pattern"]),
        outil("Shell", tm!("Lance une commande PowerShell dans le dossier de travail et renvoie sa sortie. Délai de 2 minutes par défaut, 10 minutes au plus. Ne pas lancer de programme qui attend une saisie ou ne s'arrête jamais. Pour lire, chercher ou modifier des fichiers, utiliser les outils dédiés."),
            json!({"command": {"type": "string", "description": tm!("La commande.")},
                   "description": {"type": "string", "description": tm!("Ce que fait la commande, en quelques mots simples.")},
                   "timeout_ms": {"type": "integer", "description": tm!("Délai en millisecondes (120000 par défaut, 600000 au plus).")},
                   "run_in_background": {"type": "boolean", "description": tm!("Lancer la commande en fond et rendre la main tout de suite : pour un serveur ou une longue construction. Sa sortie s'écrit dans un fichier ; suivez-la avec Background.")}}),
            &["command"]),
        outil("Background", tm!("Suit ou arrête les commandes lancées en fond par Shell (run_in_background). action list : leur état et leurs dernières lignes. action stop : arrête celle dont on donne l'id."),
            json!({"action": {"type": "string", "enum": ["list", "stop"]},
                   "id": {"type": "integer", "description": tm!("Le numéro de la commande à arrêter (pour stop).")}}),
            &["action"]),
        outil("TodoWrite", tm!("Tient la liste des étapes du travail en cours, visible par la personne. Envoyer la liste complète à chaque fois. Utile dès qu'un travail a trois étapes ou plus."),
            json!({"todos": {"type": "array", "items": {"type": "object", "properties": {
                        "content": {"type": "string", "description": tm!("L'étape, en mots simples.")},
                        "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]}},
                        "required": ["content", "status"]}}}),
            &["todos"]),
        outil("WebFetch", tm!("Télécharge une page web (http ou https) et renvoie son texte."),
            json!({"url": {"type": "string", "description": tm!("L'adresse de la page.")}}),
            &["url"]),
    ];
    if avec_assistant {
        d.push(outil("Agent", tm!("Confie une recherche ou une tâche à un assistant secondaire qui a les mêmes outils mais une mémoire neuve, et renvoie son compte rendu. Utile pour explorer beaucoup de fichiers sans remplir la conversation. Il ne sait que ce que dit prompt."),
            json!({"description": {"type": "string", "description": tm!("La tâche en trois à cinq mots.")},
                   "prompt": {"type": "string", "description": tm!("La consigne complète, avec tout le contexte utile.")}}),
            &["description", "prompt"]));
    }
    if images {
        d.push(outil("GenerateImage", tm!("Crée une image à partir d'une description, avec le moteur d'images de cet ordinateur, puis l'enregistre en PNG dans le dossier de travail et la montre à la personne. Écrivez prompt en anglais, précis et concret : le sujet, le décor, la lumière, le style. Une image prend de trente secondes à quelques minutes ; pendant ce temps le modèle de texte peut être mis en pause, puis il revient. Une image par appel. La personne doit donner son accord."),
            json!({"prompt": {"type": "string", "description": tm!("La description de l'image, en anglais.")},
                   "width": {"type": "integer", "description": tm!("Largeur en points (1024 par défaut, de 256 à 2048).")},
                   "height": {"type": "integer", "description": tm!("Hauteur en points (1024 par défaut, de 256 à 2048).")},
                   "seed": {"type": "integer", "description": tm!("Graine du hasard : la même graine redonne la même image (au hasard par défaut).")},
                   "file_path": {"type": "string", "description": tm!("Où enregistrer l'image, dans le dossier de travail (par défaut : images/ avec un nom tiré de la description).")}}),
            &["prompt"]));
        d.push(outil("GenerateVideo", tm!("Anime une image : fait une courte vidéo MP4 (de 1 à 5 secondes, sans son) à partir d'une image de départ et de la description du mouvement, avec le moteur d'images de cet ordinateur, puis l'enregistre dans le dossier de travail et la montre à la personne. L'image de départ est un fichier : celui que la personne a joint, une image faite par GenerateImage, ou un autre. Écrivez prompt en anglais, en une à trois phrases : qui ou quoi bouge, comment, et ce que fait la caméra ; inutile de redécrire toute l'image. Sans consigne de la personne, choisissez un mouvement naturel. Une vidéo prend de quelques minutes à un quart d'heure ; pendant ce temps le modèle de texte peut être mis en pause, puis il revient. Une vidéo par appel. La personne doit donner son accord."),
            json!({"image": {"type": "string", "description": tm!("Le chemin de l'image de départ (PNG, JPEG, WebP, BMP ou GIF).")},
                   "prompt": {"type": "string", "description": tm!("Ce qui bouge et comment, en anglais.")},
                   "seconds": {"type": "number", "description": tm!("La durée en secondes (3 par défaut, de 1 à 5). Plus long, plus lent à faire.")},
                   "seed": {"type": "integer", "description": tm!("Graine du hasard : changez-la pour une autre version (au hasard par défaut).")},
                   "file_path": {"type": "string", "description": tm!("Où enregistrer la vidéo, dans le dossier de travail (par défaut : videos/ avec un nom tiré de la description).")}}),
            &["image", "prompt"]));
    }
    if navigateur {
        d.push(outil("Browser", tm!("Utilise le navigateur intégré, que la personne voit à côté de la conversation. open : ouvre url et lit la page. read : relit la page (texte et éléments numérotés). click : clique sur element. type : remplit element avec text (enter pour valider). scroll : descend (text = up pour monter). back : page précédente. screenshot : montre la page en image. Pour une page construite par du JavaScript, essayer un site ou vérifier une page qu'on vient d'écrire ; pour lire un simple texte, WebFetch suffit."),
            json!({"action": {"type": "string", "enum": ["open", "read", "click", "type", "scroll", "back", "screenshot"]},
                   "url": {"type": "string", "description": tm!("Pour open : une adresse web, ou un fichier du dossier de travail (index.html).")},
                   "element": {"type": "integer", "description": tm!("Pour click et type : le numéro de l'élément dans la dernière lecture de la page.")},
                   "text": {"type": "string", "description": tm!("Pour type : le texte à écrire, ou le choix d'une liste.")},
                   "enter": {"type": "boolean", "description": tm!("Pour type : appuyer sur Entrée après le texte (faux par défaut).")}}),
            &["action"]));
    }
    if ecran {
        d.push(outil("Screenshot", tm!("Photographie l'écran de l'ordinateur et vous montre l'image, avec la liste des fenêtres visibles et leur rectangle. À faire avant tout Click, et après chaque geste pour voir le résultat. Sans window, tout l'écran principal ; avec window, cette fenêtre seulement (image plus nette). La personne doit donner son accord."),
            json!({"window": {"type": "string", "description": tm!("Une partie du titre de la fenêtre à photographier, ou le nom de son programme (facultatif).")}}),
            &[]));
        d.push(outil("Click", tm!("Clique à un point de la dernière image reçue de Screenshot. La fenêtre cliquée passe devant et recevra ce que Type tapera ensuite. Vous ne pouvez pas cliquer dans la fenêtre d'Atelier. La personne doit donner son accord."),
            json!({"x": {"type": "integer", "description": tm!("Abscisse du point dans la dernière image, 0 à gauche.")},
                   "y": {"type": "integer", "description": tm!("Ordonnée du point dans la dernière image, 0 en haut.")},
                   "button": {"type": "string", "enum": ["left", "right"], "description": tm!("Bouton de la souris (left par défaut).")},
                   "double": {"type": "boolean", "description": tm!("Double clic (faux par défaut).")}}),
            &["x", "y"]));
        d.push(outil("Type", tm!("Tape au clavier dans la fenêtre du dernier Click. text : le texte à écrire. keys : des touches ou des combinaisons séparées par des espaces, par exemple enter, tab, esc, ctrl+s, alt+f4. Donnez text, keys, ou les deux (le texte est tapé d'abord). La personne doit donner son accord."),
            json!({"text": {"type": "string", "description": tm!("Le texte à taper.")},
                   "keys": {"type": "string", "description": tm!("Les touches à presser ensuite, séparées par des espaces.")}}),
            &[]));
    }
    d
}

fn outil(nom: &str, description: &str, proprietes: Value, requis: &[&str]) -> Value {
    json!({"type": "function", "function": {"name": nom, "description": description,
        "parameters": {"type": "object", "properties": proprietes, "required": requis}}})
}

/// Une durée en clair : « 45 s », « 4 min 20 s ».
pub fn duree(secondes: u64) -> String {
    match (secondes / 60, secondes % 60) {
        (0, s) => t!("{s} s", s = s),
        (m, s) => t!("{m} min {s} s", m = m, s = s),
    }
}

/// La ligne courte montrée à l'écran pour un appel.
pub fn resume(cfg: &Config, nom: &str, args: &Value) -> String {
    let fichier = || chaine(args, "file_path").map(|c| chemin_court(cfg, &resoudre(cfg, c))).unwrap_or_default();
    match nom {
        "Read" => t!("Lire({fichier})", fichier = fichier()),
        "Write" => t!("Écrire({fichier})", fichier = fichier()),
        "Edit" => t!("Modifier({fichier})", fichier = fichier()),
        "Glob" => t!("Lister({motif})", motif = chaine(args, "pattern").unwrap_or("")),
        "Grep" => t!("Chercher(\"{motif}\")", motif = couper(chaine(args, "pattern").unwrap_or(""), 60)),
        "Shell" => t!("Commande({commande})", commande = couper(&chaine(args, "command").unwrap_or("").replace('\n', " ⏎ "), 90)),
        "TodoWrite" => t!("Étapes du travail").to_string(),
        "Background" => t!("Commandes en fond").to_string(),
        "WebFetch" => t!("Page web({adresse})", adresse = couper(chaine(args, "url").unwrap_or(""), 80)),
        "Browser" => {
            let quoi = chaine(args, "url").or(chaine(args, "text")).map(str::to_string).or_else(|| args.get("element").map(|e| format!("[{e}]"))).unwrap_or_default();
            t!("Navigateur({action} {cible})", action = crate::navigateur::action(args), cible = couper(&quoi.replace('\n', " "), 70)).replace(" )", ")")
        }
        "Agent" => t!("Assistant secondaire({tache})", tache = couper(chaine(args, "description").unwrap_or(""), 60)),
        "GenerateImage" => t!("Image({description})", description = couper(&chaine(args, "prompt").unwrap_or("").replace('\n', " "), 70)),
        "GenerateVideo" => t!("Vidéo({description})", description = couper(&chaine(args, "prompt").unwrap_or("").replace('\n', " "), 70)),
        "Screenshot" => match chaine(args, "window") {
            Some(f) => t!("Capture d'écran({fenetre})", fenetre = couper(f, 40)),
            None => t!("Capture d'écran").to_string(),
        },
        "Click" => t!("Clic({x}, {y})", x = args.get("x").map(|v| v.to_string()).unwrap_or_default(), y = args.get("y").map(|v| v.to_string()).unwrap_or_default()),
        "Type" => t!("Frappe({texte})", texte = couper(&[chaine(args, "text").unwrap_or(""), chaine(args, "keys").unwrap_or("")].join(" ").trim().replace('\n', " ⏎ "), 60)),
        autre => format!("{autre}(…)"),
    }
}

// ------------------------------------------------------------------------------------------ fichiers

fn est_archive(chemin: &Path) -> bool {
    matches!(
        chemin.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref(),
        Some("zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst")
    )
}

fn est_image(chemin: &Path) -> bool {
    matches!(
        chemin.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp")
    )
}

/// Comment les lettres d'un fichier sont rangées. Un fichier modifié est réécrit comme il était : sinon les accents
/// d'un fichier ancien (Windows-1252) seraient perdus, et un script PowerShell sans sa marque les lirait de travers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Encodage {
    Utf8,
    Utf8Marque,
    Utf16Petit,
    Utf16Gros,
    Windows1252,
    /// De l'UTF-8 abîmé par endroits : lisible, mais le réécrire détruirait les passages illisibles.
    Abime,
}

/// Les 32 caractères de Windows-1252 entre 0x80 et 0x9F (les cinq places vides gardent leur propre numéro).
const HAUT_1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}',
    '\u{201C}', '\u{201D}', '•', '–', '\u{2014}', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

/// Le texte d'un fichier et la façon dont il est rangé. None pour un fichier binaire.
pub fn decoder_avec(octets: &[u8]) -> Option<(String, Encodage)> {
    if octets.len() >= 2 && (octets[..2] == [0xFF, 0xFE] || octets[..2] == [0xFE, 0xFF]) {
        let petit = octets[0] == 0xFF;
        let unites: Vec<u16> = octets[2..]
            .chunks_exact(2)
            .map(|p| if petit { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) })
            .collect();
        return Some(match String::from_utf16(&unites) {
            Ok(s) if octets.len() % 2 == 0 => (s, if petit { Encodage::Utf16Petit } else { Encodage::Utf16Gros }),
            _ => (String::from_utf16_lossy(&unites), Encodage::Abime),
        });
    }
    if octets.iter().take(8000).any(|&b| b == 0) {
        return None;
    }
    let (corps, marque) = match octets.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(c) => (c, true),
        None => (octets, false),
    };
    if let Ok(s) = std::str::from_utf8(corps) {
        return Some((s.to_string(), if marque { Encodage::Utf8Marque } else { Encodage::Utf8 }));
    }
    let (mut justes, mut faux) = (0usize, 0usize);
    for m in corps.utf8_chunks() {
        justes += m.valid().chars().filter(|c| !c.is_ascii()).count();
        faux += usize::from(!m.invalid().is_empty());
    }
    if marque || justes > faux {
        return Some((String::from_utf8_lossy(corps).to_string(), Encodage::Abime));
    }
    let texte = corps.iter().map(|&o| if (0x80..0xA0).contains(&o) { HAUT_1252[o as usize - 0x80] } else { o as char }).collect();
    Some((texte, Encodage::Windows1252))
}

/// Le texte d'un fichier. None pour un fichier binaire.
pub fn decoder(octets: &[u8]) -> Option<String> {
    decoder_avec(octets).map(|(t, _)| t)
}

/// Le texte rangé comme l'était le fichier. Un caractère que Windows-1252 ne connaît pas fait passer tout le
/// fichier en UTF-8 (rien n'est perdu) ; le second résultat le signale.
fn encoder(texte: &str, encodage: Encodage) -> (Vec<u8>, bool) {
    match encodage {
        Encodage::Utf8 | Encodage::Abime => (texte.as_bytes().to_vec(), false),
        Encodage::Utf8Marque => ([&[0xEF, 0xBB, 0xBF], texte.as_bytes()].concat(), false),
        Encodage::Utf16Petit => ([0xFF, 0xFE].into_iter().chain(texte.encode_utf16().flat_map(u16::to_le_bytes)).collect(), false),
        Encodage::Utf16Gros => ([0xFE, 0xFF].into_iter().chain(texte.encode_utf16().flat_map(u16::to_be_bytes)).collect(), false),
        Encodage::Windows1252 => {
            let un = |c: char| match c as u32 {
                n @ (0..=0x7F | 0xA0..=0xFF) => Some(n as u8),
                _ => HAUT_1252.iter().position(|&h| h == c).map(|i| 0x80 + i as u8),
            };
            match texte.chars().map(un).collect::<Option<Vec<u8>>>() {
                Some(octets) => (octets, false),
                None => (texte.as_bytes().to_vec(), true),
            }
        }
    }
}

fn date_modif(chemin: &Path) -> Option<SystemTime> {
    std::fs::metadata(chemin).ok().and_then(|m| m.modified().ok())
}

/// Une image demandée par Read : elle est montrée au modèle après les résultats, comme une capture d'écran.
fn montrer_image(cfg: &Config, etat: &mut EtatOutils, chemin: &Path) -> Sortie {
    if !cfg.lit_les_images() {
        return Sortie::echec(tm!("C'est une image, et le modèle en service ne sait pas lire les images. Dites-le à la personne."));
    }
    if etat.image_en_attente.is_some() {
        return Sortie::echec(tm!("Une seule image à la fois : lisez celle-ci à l'étape suivante."));
    }
    if std::fs::metadata(chemin).is_ok_and(|m| m.len() > crate::agent::IMAGE_OCTETS_MAX) {
        return Sortie::echec(tm!("Image trop lourde : {mo} Mo au plus.", mo = crate::agent::IMAGE_OCTETS_MAX / 1_000_000));
    }
    match std::fs::read(chemin) {
        Ok(octets) => {
            etat.image_en_attente = Some(octets);
            Sortie::ok(tm!("L'image est jointe au message suivant : vous la verrez directement.").to_string(), t!("image montrée au modèle"))
        }
        Err(e) => Sortie::echec(e.to_string()),
    }
}

fn lire(cfg: &Config, etat: &mut EtatOutils, args: &Value) -> Sortie {
    let Some(c) = chaine(args, "file_path") else { return Sortie::echec(tm!("Il manque file_path.")) };
    let chemin = resoudre(cfg, c);
    if chemin.is_dir() {
        return Sortie::echec(tm!("{chemin} est un dossier. Utilisez Glob pour voir son contenu.", chemin = chemin.display()));
    }
    if !chemin.exists() {
        return Sortie::echec(tm!("Fichier introuvable : {chemin}", chemin = chemin.display()));
    }
    if est_image(&chemin) {
        return montrer_image(cfg, etat, &chemin);
    }
    if est_archive(&chemin) {
        return Sortie::echec(tm!(
            "C'est une archive : cet outil ne lit que du texte. Regardez son contenu avec Shell : tar -tf \"{chemin}\". Pour l'extraire, créez un sous-dossier puis : tar -xf \"{chemin}\" -C le-sous-dossier (ou Expand-Archive pour un .zip). Si tar ne sait pas lire cette archive, dites à la personne qu'il faut un programme comme 7-Zip.",
            chemin = chemin.display()
        ));
    }
    let par_morceaux = args.get("offset").is_some_and(|v| !v.is_null()) || args.get("limit").is_some_and(|v| !v.is_null());
    let taille = std::fs::metadata(&chemin).map(|m| m.len()).unwrap_or(0);
    if taille > LECTURE_OCTETS_MAX && !par_morceaux {
        return Sortie::echec(tm!(
            "Ce fichier fait {taille} octets, plus que la limite de {LECTURE_OCTETS_MAX} pour une lecture d'un bloc. Lisez-le par morceaux avec offset et limit, ou cherchez dedans avec Grep.",
            taille = taille,
            LECTURE_OCTETS_MAX = LECTURE_OCTETS_MAX
        ));
    }
    if taille > FICHIER_EN_MEMOIRE_MAX {
        // trop gros pour être chargé d'un coup (un journal de plusieurs gigaoctets) : lu ligne à ligne
        return lire_au_fil(&chemin, args);
    }
    let octets = match std::fs::read(&chemin) {
        Ok(o) => o,
        Err(e) => return Sortie::echec(tm!("Lecture impossible : {e}", e = e)),
    };
    let Some(texte) = decoder(&octets) else {
        return Sortie::echec(tm!("Ce fichier n'est pas du texte (fichier binaire)."));
    };
    etat.lus.insert(cle(&chemin), date_modif(&chemin));
    if texte.is_empty() {
        return Sortie::ok(tm!("(fichier vide)").to_string(), tm!("fichier vide"));
    }
    let lignes: Vec<&str> = texte.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let total = if texte.ends_with('\n') { lignes.len() - 1 } else { lignes.len() };
    let debut = entier(args, "offset").unwrap_or(1).max(1) as usize;
    let limite = entier(args, "limit").map(|n| n as usize).filter(|&n| n > 0).unwrap_or(LECTURE_LIGNES_DEFAUT);
    if debut > total {
        return Sortie::echec(tm!("Le fichier n'a que {total} lignes.", total = total));
    }
    let mut sortie = String::new();
    let mut derniere = debut - 1;
    for (i, l) in lignes.iter().enumerate().take(total).skip(debut - 1).take(limite) {
        let ligne = if l.chars().count() > LECTURE_LARGEUR_MAX {
            tm!("{ligne}… [ligne coupée]", ligne = l.chars().take(LECTURE_LARGEUR_MAX).collect::<String>())
        } else {
            (*l).to_string()
        };
        if sortie.len() + ligne.len() > LECTURE_CARACTERES_MAX {
            break;
        }
        sortie.push_str(&format!("{:>6}\t{}\n", i + 1, ligne));
        derniere = i + 1;
    }
    if derniere < total {
        sortie.push_str(&tm!(
            "\n[lignes {debut} à {derniere} sur {total} ; pour la suite, relire avec offset={suite}]",
            debut = debut,
            derniere = derniere,
            total = total,
            suite = derniere + 1
        ));
    }
    let n = derniere + 1 - debut;
    Sortie::ok(sortie, if n > 1 { tm!("{n} lignes", n = n) } else { tm!("{n} ligne", n = n) })
}

/// Lit un morceau d'un très gros fichier sans le charger : les lignes sont comptées au passage.
fn lire_au_fil(chemin: &Path, args: &Value) -> Sortie {
    use std::io::BufRead;
    let fichier = match std::fs::File::open(chemin) {
        Ok(f) => f,
        Err(e) => return Sortie::echec(tm!("Lecture impossible : {e}", e = e)),
    };
    let debut = entier(args, "offset").unwrap_or(1).max(1) as usize;
    let limite = entier(args, "limit").map(|n| n as usize).filter(|&n| n > 0).unwrap_or(LECTURE_LIGNES_DEFAUT);
    let mut lecteur = std::io::BufReader::with_capacity(1 << 20, fichier);
    let (mut sortie, mut numero, mut lues, mut tampon) = (String::new(), 0usize, 0usize, Vec::new());
    let mut reste = false;
    loop {
        tampon.clear();
        // une « ligne » sans fin (fichier binaire) ne remplit pas la mémoire : elle est lue par tranches
        match lecteur.by_ref().take(1 << 20).read_until(b'\n', &mut tampon) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => return Sortie::echec(tm!("Lecture impossible : {e}", e = e)),
        }
        numero += 1;
        if numero < debut {
            continue;
        }
        if numero == debut && tampon.contains(&0) {
            return Sortie::echec(tm!("Ce fichier n'est pas du texte (fichier binaire)."));
        }
        let ligne = String::from_utf8_lossy(&tampon);
        let ligne = ligne.trim_end_matches(['\r', '\n']);
        let ligne = if ligne.chars().count() > LECTURE_LARGEUR_MAX {
            tm!("{ligne}… [ligne coupée]", ligne = ligne.chars().take(LECTURE_LARGEUR_MAX).collect::<String>())
        } else {
            ligne.to_string()
        };
        if lues >= limite || sortie.len() + ligne.len() > LECTURE_CARACTERES_MAX {
            reste = true;
            break;
        }
        sortie.push_str(&format!("{numero:>6}\t{ligne}\n"));
        lues += 1;
    }
    if lues == 0 {
        return Sortie::echec(tm!("Le fichier n'a que {total} lignes.", total = numero));
    }
    if reste {
        sortie.push_str(&tm!("\n[lignes {debut} à {derniere} ; le fichier continue : pour la suite, relire avec offset={suite}]", debut = debut, derniere = debut + lues - 1, suite = debut + lues));
    }
    Sortie::ok(sortie, if lues > 1 { tm!("{n} lignes", n = lues) } else { tm!("{n} ligne", n = lues) })
}

pub fn faire_diff(ancien: &str, nouveau: &str) -> Vue {
    let diff = similar::TextDiff::from_lines(ancien, nouveau);
    let mut lignes = Vec::new();
    let (mut ajouts, mut retraits) = (0usize, 0usize);
    for (n, groupe) in diff.grouped_ops(2).iter().enumerate() {
        if n > 0 {
            lignes.push(LigneDiff { signe: '~', numero: 0, texte: String::new() });
        }
        for op in groupe {
            for ch in diff.iter_changes(op) {
                let texte = ch.value().trim_end_matches(['\r', '\n']).to_string();
                match ch.tag() {
                    similar::ChangeTag::Delete => {
                        retraits += 1;
                        lignes.push(LigneDiff { signe: '-', numero: ch.old_index().unwrap_or(0) + 1, texte });
                    }
                    similar::ChangeTag::Insert => {
                        ajouts += 1;
                        lignes.push(LigneDiff { signe: '+', numero: ch.new_index().unwrap_or(0) + 1, texte });
                    }
                    similar::ChangeTag::Equal => {
                        lignes.push(LigneDiff { signe: ' ', numero: ch.new_index().unwrap_or(0) + 1, texte });
                    }
                }
            }
        }
    }
    Vue::Diff { ajouts, retraits, lignes }
}

fn resume_diff(vue: &Vue) -> String {
    match vue {
        Vue::Diff { ajouts, retraits, .. } => t!("+{ajouts} −{retraits} lignes", ajouts = ajouts, retraits = retraits),
        _ => String::new(),
    }
}

/// Vérifie qu'un fichier existant a été lu et n'a pas changé depuis.
fn verifier_lu(etat: &EtatOutils, chemin: &Path) -> Result<(), String> {
    match etat.lus.get(&cle(chemin)) {
        None => Err(tm!(
            "Le fichier {chemin} existe mais n'a pas été lu dans cette session. Lisez-le d'abord avec Read.",
            chemin = chemin.display()
        )),
        Some(vu) => {
            if *vu != date_modif(chemin) {
                Err(tm!("Le fichier a changé depuis sa lecture. Relisez-le avec Read avant de le modifier.").to_string())
            } else {
                Ok(())
            }
        }
    }
}

/// Garde sur le disque le contenu d'un fichier avant qu'il soit modifié : /annuler ne vaut que pendant la
/// conversation, cette copie reste trente jours dans le dossier d'Atelier (« copies »).
fn copie_de_securite(chemin: &Path, ancien: &[u8]) {
    let dossier = crate::config::dossier_appli().join("copies");
    if std::fs::create_dir_all(&dossier).is_err() {
        return;
    }
    let nom = chemin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut cible = dossier.join(format!("{}-{nom}", crate::session::horodatage()));
    let mut n = 1;
    while cible.exists() {
        n += 1;
        cible = dossier.join(format!("{}-{n}-{nom}", crate::session::horodatage()));
    }
    let _ = std::fs::write(cible, ancien);
}

/// Retire les copies de sécurité et les captures collées de plus de trente jours (appelé à l'ouverture).
#[cfg_attr(test, allow(dead_code))]
pub fn purger_les_copies(cwd: &Path) {
    let limite = Duration::from_secs(COPIES_JOURS * 86_400);
    for dossier in [crate::config::dossier_appli().join("copies"), crate::config::dossier_appli().join("collages"), cwd.join(".atelier").join("collages")] {
        for e in std::fs::read_dir(dossier).into_iter().flatten().flatten() {
            let vieux = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|d| d.elapsed().ok()).is_some_and(|age| age > limite);
            if vieux && e.file_type().is_ok_and(|t| t.is_file()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Écrit le fichier d'un seul coup : le contenu va d'abord dans un fichier voisin, qui prend ensuite la place de
/// l'ancien. Un disque plein ou une coupure ne laisse donc jamais un fichier à moitié écrit.
fn ecrire_d_un_coup(chemin: &Path, contenu: &[u8]) -> std::io::Result<()> {
    let nom = chemin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let voisin = chemin.with_file_name(format!(".{nom}.atelier-{}", std::process::id()));
    if let Err(e) = std::fs::write(&voisin, contenu) {
        let _ = std::fs::remove_file(&voisin);
        return Err(e);
    }
    if std::fs::rename(&voisin, chemin).is_ok() {
        return Ok(());
    }
    // le fichier est tenu par un autre programme, ou c'est un lien : écriture directe (le contenu tient sur le disque)
    let direct = std::fs::write(chemin, contenu);
    let _ = std::fs::remove_file(&voisin);
    direct
}

fn enregistrer(etat: &mut EtatOutils, chemin: &Path, ancien: Option<Vec<u8>>, contenu: Vec<u8>) -> Result<(), String> {
    if let Some(parent) = chemin.parent() {
        std::fs::create_dir_all(parent).map_err(|e| tm!("Création du dossier impossible : {e}", e = e))?;
    }
    if let Some(a) = &ancien {
        copie_de_securite(chemin, a);
    }
    ecrire_d_un_coup(chemin, &contenu).map_err(|e| tm!("Écriture impossible : {e}", e = e))?;
    etat.sauvegardes.push(Sauvegarde { chemin: chemin.to_path_buf(), ancien, ecrit: contenu });
    etat.lus.insert(cle(chemin), date_modif(chemin));
    Ok(())
}

/// Ce que donnerait une écriture ou une modification, sans rien changer : (ancien, nouveau).
pub fn simuler(cfg: &Config, etat: &EtatOutils, nom: &str, args: &Value) -> Result<(PathBuf, Option<String>, String), String> {
    let c = chaine(args, "file_path").ok_or(tm!("Il manque file_path."))?;
    let chemin = resoudre(cfg, c);
    if chemin.is_dir() {
        return Err(tm!("{chemin} est un dossier.", chemin = chemin.display()));
    }
    let existant = if chemin.exists() {
        let octets = std::fs::read(&chemin).map_err(|e| tm!("Lecture impossible : {e}", e = e))?;
        let (texte, encodage) = decoder_avec(&octets).ok_or(tm!("Ce fichier n'est pas du texte (fichier binaire)."))?;
        if encodage == Encodage::Abime && nom == "Edit" {
            return Err(tm!("Ce fichier contient des caractères illisibles : le modifier ainsi les détruirait. Dites-le à la personne, ou remplacez tout le fichier avec Write si elle est d'accord.").to_string());
        }
        Some(texte)
    } else {
        None
    };
    if nom == "Write" {
        let contenu = chaine(args, "content").ok_or(tm!("Il manque content."))?;
        if existant.is_some() {
            verifier_lu(etat, &chemin)?;
        }
        let mut nouveau = contenu.to_string();
        if existant.as_deref().is_some_and(|a| a.contains("\r\n")) && !nouveau.contains("\r\n") {
            nouveau = nouveau.replace('\n', "\r\n");
        }
        return Ok((chemin, existant, nouveau));
    }
    // Edit
    let vieux = chaine(args, "old_string").ok_or(tm!("Il manque old_string."))?;
    let neuf = chaine(args, "new_string").ok_or(tm!("Il manque new_string."))?;
    let Some(ancien) = existant else {
        if vieux.is_empty() {
            return Ok((chemin, None, neuf.to_string()));
        }
        return Err(tm!("Fichier introuvable : {chemin}. Pour le créer, utilisez Write.", chemin = chemin.display()));
    };
    verifier_lu(etat, &chemin)?;
    if vieux == neuf {
        return Err(tm!("old_string et new_string sont identiques : il n'y a rien à changer.").to_string());
    }
    if vieux.is_empty() {
        return Err(tm!("old_string est vide. Pour remplacer tout le fichier, utilisez Write.").to_string());
    }
    // Fins de ligne mélangées : le fichier est pris tel quel, pour ne pas toucher aux lignes qu'on ne modifie pas.
    let crlf = ancien.contains("\r\n") && ancien.matches('\n').count() == ancien.matches("\r\n").count();
    let melange = !crlf && ancien.contains("\r\n");
    let base = if crlf { ancien.replace("\r\n", "\n") } else { ancien.clone() };
    let mut cherche = vieux.replace("\r\n", "\n");
    let mut remplace = neuf.replace("\r\n", "\n");
    let mut nombre = base.matches(&cherche).count();
    if nombre == 0 && melange && base.contains(&cherche.replace('\n', "\r\n")) {
        cherche = cherche.replace('\n', "\r\n");
        remplace = remplace.replace('\n', "\r\n");
        nombre = base.matches(&cherche).count();
    }
    if nombre == 0 {
        // Le modèle recopie parfois les numéros de ligne de Read : on les retire et on réessaie.
        let re = regex::Regex::new(r"(?m)^ *\d+\t").unwrap();
        if cherche.lines().all(|l| re.is_match(l)) {
            let sans = re.replace_all(&cherche, "").to_string();
            let n = base.matches(&sans).count();
            if n > 0 {
                cherche = sans;
                nombre = n;
            }
        }
    }
    if nombre == 0 {
        return Err(tm!("old_string est introuvable dans le fichier. Il doit être copié exactement (espaces et indentation compris). Relisez le passage avec Read.").to_string());
    }
    let partout = booleen(args, "replace_all");
    if nombre > 1 && !partout {
        return Err(tm!(
            "old_string apparaît {nombre} fois. Ajoutez des lignes autour pour qu'il soit unique, ou mettez replace_all à true.",
            nombre = nombre
        ));
    }
    let resultat = if partout { base.replace(&cherche, &remplace) } else { base.replacen(&cherche, &remplace, 1) };
    let nouveau = if crlf { resultat.replace('\n', "\r\n") } else { resultat };
    Ok((chemin, Some(ancien), nouveau))
}

fn ecrire_ou_modifier(cfg: &Config, etat: &mut EtatOutils, nom: &str, args: &Value) -> Sortie {
    let (chemin, ancien, nouveau) = match simuler(cfg, etat, nom, args) {
        Ok(r) => r,
        Err(e) => return Sortie::echec(e),
    };
    let vue = faire_diff(ancien.as_deref().unwrap_or(""), &nouveau);
    let brut = if ancien.is_some() { std::fs::read(&chemin).ok() } else { None };
    let encodage = brut.as_deref().and_then(decoder_avec).map_or(Encodage::Utf8, |(_, e)| e);
    let (octets, converti) = encoder(&nouveau, encodage);
    if let Err(e) = enregistrer(etat, &chemin, brut, octets) {
        return Sortie::echec(e);
    }
    // Le chemin est remplacé en dernier : il peut contenir n'importe quels caractères.
    let diff = resume_diff(&vue);
    let (mut texte, apercu) = if ancien.is_none() {
        (tm!("Fichier créé : {chemin} ({diff})", diff = diff, chemin = chemin.display()), tm!("créé, {diff}", diff = diff))
    } else if nom == "Write" {
        (tm!("Fichier remplacé : {chemin} ({diff})", diff = diff, chemin = chemin.display()), tm!("remplacé, {diff}", diff = diff))
    } else {
        (tm!("Fichier modifié : {chemin} ({diff})", diff = diff, chemin = chemin.display()), tm!("modifié, {diff}", diff = diff))
    };
    if converti {
        texte.push_str(tm!("\n[Le fichier était en Windows-1252 ; un caractère nouveau n'y existe pas, il est maintenant en UTF-8.]"));
    }
    Sortie { texte, erreur: false, apercu, vue }
}

/// Défait la dernière écriture de la session. Renvoie le chemin remis en état et, si le fichier avait encore changé
/// depuis (par la personne ou une commande), la copie où cette version a été mise de côté.
pub fn annuler_derniere(etat: &mut EtatOutils) -> Result<(PathBuf, Option<PathBuf>), String> {
    let s = etat.sauvegardes.pop().ok_or(tm!("Aucune modification à annuler dans cette session."))?;
    let resultat = remettre(&s);
    match resultat {
        Ok(copie) => {
            // le modèle ne connaît plus le contenu du fichier : il devra le relire avant d'y toucher
            etat.lus.remove(&cle(&s.chemin));
            Ok((s.chemin, copie))
        }
        Err(e) => {
            etat.sauvegardes.push(s);
            Err(e)
        }
    }
}

fn remettre(s: &Sauvegarde) -> Result<Option<PathBuf>, String> {
    let echec = |e: std::io::Error| tm!("Remise en état impossible : {e}", e = e);
    let actuel = match std::fs::read(&s.chemin) {
        Ok(o) => Some(o),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(echec(e)),
    };
    let mut copie = None;
    if let Some(o) = actuel.as_ref().filter(|o| **o != s.ecrit) {
        let dossier = crate::config::dossier_appli().join("corbeille").join("annulations");
        std::fs::create_dir_all(&dossier).map_err(echec)?;
        let nom = s.chemin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut cible = dossier.join(format!("{}-{nom}", crate::session::horodatage()));
        let mut n = 1;
        while cible.exists() {
            n += 1;
            cible = dossier.join(format!("{}-{n}-{nom}", crate::session::horodatage()));
        }
        std::fs::write(&cible, o).map_err(echec)?;
        copie = Some(cible);
    }
    match &s.ancien {
        Some(octets) => std::fs::write(&s.chemin, octets).map_err(echec)?,
        None if actuel.is_some() => std::fs::remove_file(&s.chemin).map_err(|e| tm!("Suppression impossible : {e}", e = e))?,
        None => {}
    }
    Ok(copie)
}

// ------------------------------------------------------------------------------------------ recherche

fn motif(texte: &str) -> Result<globset::GlobMatcher, String> {
    let t = texte.trim().replace('\\', "/");
    let t = if t.contains('/') { t } else { format!("**/{t}") };
    globset::GlobBuilder::new(&t)
        .literal_separator(true)
        .case_insensitive(true)
        .build()
        .map(|g| g.compile_matcher())
        .map_err(|e| tm!("Motif invalide : {e}", e = e))
}

fn parcourir(base: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(base)
        .hidden(false)
        .filter_entry(|e| !DOSSIERS_EXCLUS.iter().any(|d| e.file_name() == *d))
        .build()
}

/// Le dossier où Glob cherche et le motif à y appliquer. Un motif qui commence par un chemin complet
/// (« C:/projet/src/**/*.rs ») donne sa partie fixe comme dossier.
pub fn base_et_motif(cfg: &Config, args: &Value) -> (PathBuf, String) {
    let p = chaine(args, "pattern").unwrap_or("");
    let base = chaine(args, "path").filter(|s| !s.trim().is_empty()).map(|s| resoudre(cfg, s)).unwrap_or_else(|| cfg.cwd.clone());
    let propre = p.trim().replace('\\', "/");
    let morceaux: Vec<&str> = propre.split('/').collect();
    let coupe = morceaux.iter().position(|m| m.contains(['*', '?', '[', '{'])).unwrap_or(morceaux.len().saturating_sub(1));
    let (fixe, reste) = (morceaux[..coupe].join("/"), morceaux[coupe..].join("/"));
    if Path::new(&propre).is_absolute() && !fixe.is_empty() && !reste.is_empty() {
        return (resoudre(cfg, &format!("{fixe}/")), reste);
    }
    (base, p.to_string())
}

fn lister(cfg: &Config, args: &Value, annule: &Arc<AtomicBool>) -> Sortie {
    if chaine(args, "pattern").is_none() {
        return Sortie::echec(tm!("Il manque pattern."));
    }
    let (base, p) = base_et_motif(cfg, args);
    let p = p.as_str();
    if !base.is_dir() {
        return Sortie::echec(tm!("Dossier introuvable : {dossier}", dossier = base.display()));
    }
    let m = match motif(p) {
        Ok(m) => m,
        Err(e) => return Sortie::echec(e),
    };
    let mut trouves: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entree in parcourir(&base).flatten() {
        if annule.load(Ordering::Relaxed) {
            return Sortie::echec(tm!("Interrompu."));
        }
        if !entree.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let rel = entree.path().strip_prefix(&base).unwrap_or(entree.path());
        if m.is_match(rel.to_string_lossy().replace('\\', "/")) {
            let date = entree.metadata().ok().and_then(|x| x.modified().ok()).unwrap_or(SystemTime::UNIX_EPOCH);
            trouves.push((date, entree.path().to_path_buf()));
        }
    }
    if trouves.is_empty() {
        return Sortie::ok(tm!("Aucun fichier ne correspond. (Les fichiers écartés par .gitignore ne sont pas listés.)").to_string(), tm!("aucun fichier"));
    }
    trouves.sort_by(|a, b| b.0.cmp(&a.0));
    let total = trouves.len();
    let mut texte: String = trouves.iter().take(LISTE_MAX).map(|(_, p)| format!("{}\n", p.display())).collect();
    if total > LISTE_MAX {
        texte.push_str(&tm!("[{LISTE_MAX} premiers sur {total} ; précisez le motif ou le dossier]", LISTE_MAX = LISTE_MAX, total = total));
    }
    Sortie::ok(texte, if total > 1 { tm!("{total} fichiers", total = total) } else { tm!("{total} fichier", total = total) })
}

fn chercher(cfg: &Config, args: &Value, annule: &Arc<AtomicBool>) -> Sortie {
    let Some(p) = chaine(args, "pattern") else { return Sortie::echec(tm!("Il manque pattern.")) };
    let plusieurs = booleen(args, "multiline");
    let re = match regex::RegexBuilder::new(p)
        .case_insensitive(booleen(args, "case_insensitive"))
        .multi_line(plusieurs)
        .dot_matches_new_line(plusieurs)
        .build()
    {
        Ok(r) => r,
        Err(e) => return Sortie::echec(tm!("Expression régulière invalide : {e}", e = e)),
    };
    let base = chaine(args, "path").filter(|s| !s.trim().is_empty()).map(|s| resoudre(cfg, s)).unwrap_or_else(|| cfg.cwd.clone());
    if !base.exists() {
        return Sortie::echec(tm!("Chemin introuvable : {chemin}", chemin = base.display()));
    }
    let filtre = match chaine(args, "glob").filter(|s| !s.trim().is_empty()).map(motif) {
        Some(Ok(m)) => Some(m),
        Some(Err(e)) => return Sortie::echec(e),
        None => None,
    };
    let mode = chaine(args, "output_mode").unwrap_or("files_with_matches");
    let contexte = entier(args, "context").unwrap_or(0).min(20) as usize;
    // 250 résultats par défaut, 0 veut dire « tous », et offset saute les premiers.
    let limite = match entier(args, "head_limit") {
        Some(0) => usize::MAX,
        Some(n) => n as usize,
        None => RECHERCHE_MAX,
    };
    let saut = entier(args, "offset").unwrap_or(0) as usize;
    let plafond = saut.saturating_add(limite);
    let mut resultats: Vec<String> = Vec::new();
    let mut nb_fichiers = 0usize;
    let mut coupe = false;
    let interdites = crate::permissions::lectures_interdites(cfg);
    let seul = base.is_file();
    let mut sautes: Vec<String> = Vec::new();
    'fichiers: for entree in parcourir(&base).flatten() {
        if annule.load(Ordering::Relaxed) {
            return Sortie::echec(tm!("Interrompu."));
        }
        if !entree.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let chemin = entree.path();
        if let Some(f) = &filtre {
            // quand « path » est un fichier, c'est son nom que le motif juge
            let rel = chemin.strip_prefix(&base).ok().filter(|r| !r.as_os_str().is_empty()).or_else(|| chemin.file_name().map(Path::new)).unwrap_or(chemin);
            if !f.is_match(rel.to_string_lossy().replace('\\', "/")) {
                continue;
            }
        }
        if crate::permissions::lecture_interdite(&interdites, chemin) {
            continue;
        }
        // un fichier nommé par « path » est toujours fouillé ; dans un dossier, les très gros sont sautés et comptés
        let plafond_octets = if seul { FICHIER_EN_MEMOIRE_MAX } else { RECHERCHE_OCTETS_MAX };
        if entree.metadata().map(|m| m.len() > plafond_octets).unwrap_or(true) {
            sautes.push(chemin.display().to_string());
            continue;
        }
        let Ok(octets) = std::fs::read(chemin) else { continue };
        let Some(texte) = decoder(&octets) else { continue };
        let lignes: Vec<&str> = texte.lines().collect();
        let touches: Vec<usize> = if plusieurs {
            // Le motif est cherché dans le fichier entier ; on retient toutes les lignes qu'il couvre.
            let mut debuts: Vec<usize> = vec![0];
            debuts.extend(texte.match_indices('\n').map(|(i, _)| i + 1));
            let ligne_de = |octet: usize| debuts.partition_point(|&d| d <= octet).saturating_sub(1);
            let mut t: Vec<usize> = Vec::new();
            for m in re.find_iter(&texte) {
                let fin = if m.end() > m.start() { m.end() - 1 } else { m.start() };
                for l in ligne_de(m.start())..=ligne_de(fin) {
                    if l < lignes.len() && t.last() != Some(&l) {
                        t.push(l);
                    }
                }
            }
            t.sort_unstable();
            t.dedup();
            t
        } else {
            lignes.iter().enumerate().filter(|(_, l)| re.is_match(l)).map(|(i, _)| i).collect()
        };
        if touches.is_empty() {
            continue;
        }
        nb_fichiers += 1;
        match mode {
            "content" => {
                let mut montre = vec![false; lignes.len()];
                for &i in &touches {
                    for m in montre.iter_mut().take((i + contexte + 1).min(lignes.len())).skip(i.saturating_sub(contexte)) {
                        *m = true;
                    }
                }
                for (i, l) in lignes.iter().enumerate() {
                    if !montre[i] {
                        continue;
                    }
                    if resultats.len() >= plafond {
                        coupe = true;
                        break 'fichiers;
                    }
                    let sep = if touches.binary_search(&i).is_ok() { ':' } else { '-' };
                    resultats.push(format!("{}{sep}{}{sep}{}", chemin.display(), i + 1, couper(l, RECHERCHE_LARGEUR_MAX)));
                }
            }
            "count" => resultats.push(format!("{}:{}", chemin.display(), touches.len())),
            _ => resultats.push(chemin.display().to_string()),
        }
        if resultats.len() >= plafond {
            coupe = true;
            break;
        }
    }
    let resultats: Vec<String> = resultats.into_iter().skip(saut).collect();
    let note_sautes = if sautes.is_empty() {
        String::new()
    } else {
        tm!(
            "\n[{n} fichier(s) trop gros n'ont pas été fouillés : {liste}. Pour y chercher, donnez le fichier lui-même dans path, ou lisez-le par morceaux avec Read.]",
            n = sautes.len(),
            liste = sautes.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
        )
    };
    if resultats.is_empty() {
        return Sortie::ok(format!("{}{note_sautes}", tm!("Aucun résultat.")), tm!("aucun résultat"));
    }
    let mut texte = resultats.join("\n");
    if coupe {
        texte.push_str(&tm!(
            "\n[liste coupée à {limite} résultats ; pour la suite, relancer avec offset={plafond}, ou préciser la recherche]",
            limite = limite,
            plafond = plafond
        ));
    }
    let apercu = match mode {
        "content" if resultats.len() > 1 => tm!("{n} lignes", n = resultats.len()),
        "content" => tm!("{n} ligne", n = resultats.len()),
        _ if nb_fichiers > 1 => tm!("{nb_fichiers} fichiers", nb_fichiers = nb_fichiers),
        _ => tm!("{nb_fichiers} fichier", nb_fichiers = nb_fichiers),
    };
    Sortie::ok(format!("{}{note_sautes}", tronquer_milieu(&texte, SORTIE_MAX)), apercu)
}

// ------------------------------------------------------------------------------------------ commandes

fn programme_shell() -> (&'static str, Vec<&'static str>) {
    if cfg!(windows) {
        let pwsh = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).any(|d| d.join("pwsh.exe").is_file()))
            .unwrap_or(false);
        (if pwsh { "pwsh" } else { "powershell" }, vec!["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
    } else {
        ("sh", vec!["-c"])
    }
}

fn tuer(pid: u32, enfant: &mut std::process::Child) {
    if cfg!(windows) {
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/T", "/F"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        crate::moteur::sans_fenetre(&mut c);
        let _ = c.status();
    }
    let _ = enfant.kill();
    let _ = enfant.wait();
}

/// Ce qu'une commande écrit, lu dans un fil à part.
struct Tube {
    recu: Arc<Mutex<Recu>>,
    fil: std::thread::JoinHandle<()>,
}

/// Ce qu'une commande a écrit : le début, et la fin quand il y en a trop (c'est souvent là qu'est l'erreur).
#[derive(Default)]
struct Recu {
    debut: Vec<u8>,
    fin: std::collections::VecDeque<u8>,
    perdus: usize,
}

impl Recu {
    fn ajouter(&mut self, bloc: &[u8]) {
        let moitie = TUBE_OCTETS_MAX / 2;
        let place = moitie.saturating_sub(self.debut.len()).min(bloc.len());
        self.debut.extend_from_slice(&bloc[..place]);
        self.fin.extend(&bloc[place..]);
        if self.fin.len() > moitie {
            let trop = self.fin.len() - moitie;
            self.fin.drain(..trop);
            self.perdus += trop;
        }
    }

    fn texte(&self) -> String {
        let fin: Vec<u8> = self.fin.iter().copied().collect();
        let mut t = String::from_utf8_lossy(&self.debut).to_string();
        if self.perdus > 0 {
            t.push_str(&format!("\n{}\n", tm!("[... {n} octets retirés au milieu de la sortie, trop longue ...]", n = self.perdus)));
        }
        t.push_str(&String::from_utf8_lossy(&fin));
        t
    }
}

fn lire_tube<R: Read + Send + 'static>(mut tube: R) -> Tube {
    let recu = Arc::new(Mutex::new(Recu::default()));
    let r = recu.clone();
    let fil = std::thread::spawn(move || {
        let mut bloc = [0u8; 8192];
        while let Ok(n) = tube.read(&mut bloc) {
            if n == 0 {
                break;
            }
            r.lock().unwrap().ajouter(&bloc[..n]);
        }
    });
    Tube { recu, fil }
}

impl Tube {
    /// Ce qui a été écrit. Un programme laissé en arrière-plan par la commande (un serveur...) garde le tube ouvert
    /// tant qu'il vit : on ne l'attend que jusqu'à `limite`. Le second résultat dit si le tube s'est fermé.
    fn prendre(self, limite: Instant) -> (String, bool) {
        while !self.fil.is_finished() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(5));
        }
        let fini = self.fil.is_finished();
        let texte = self.recu.lock().unwrap().texte();
        (texte, fini)
    }
}

/// Garde la sortie complète d'une commande dans un fichier et renvoie son chemin.
fn garder_sortie(texte: &str) -> Option<PathBuf> {
    let dossier = crate::config::dossier_appli().join("sorties");
    std::fs::create_dir_all(&dossier).ok()?;
    let nom = format!("{}-{}.txt", crate::session::horodatage(), std::process::id());
    let mut chemin = dossier.join(nom);
    let mut n = 1;
    while chemin.exists() {
        n += 1;
        chemin = dossier.join(format!("{}-{}-{n}.txt", crate::session::horodatage(), std::process::id()));
    }
    std::fs::write(&chemin, texte).ok()?;
    Some(chemin)
}

pub fn lancer_commande(cfg: &Config, commande: &str, delai_demande: Option<u64>, annule: &Arc<AtomicBool>) -> Sortie {
    let dossier: &Path = &cfg.cwd;
    // Le délai maximal ne peut pas être plus court que le délai par défaut.
    let delai_max = cfg.shell_delai_max_ms.max(cfg.shell_delai_defaut_ms);
    let delai_ms = delai_demande.filter(|&d| d > 0).unwrap_or(cfg.shell_delai_defaut_ms).min(delai_max);
    let (exe, mut options) = programme_shell();
    let complete = if cfg!(windows) {
        format!(
            "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'\n{commande}\n$atelierOk = $?\nif ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}\nif (-not $atelierOk) {{ exit {CODE_CMDLET} }}"
        )
    } else {
        commande.to_string()
    };
    options.push(&complete);
    let mut cmd = Command::new(exe);
    cmd.args(&options).current_dir(dossier).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // sans fenêtre : la commande n'écrit pas par-dessus l'écran de l'appli
    }
    let mut enfant = match cmd.spawn() {
        Ok(e) => e,
        Err(e) => return Sortie::echec(tm!("Impossible de lancer la commande : {e}", e = e)),
    };
    let pid = enfant.id();
    let sortie = lire_tube(enfant.stdout.take().unwrap());
    let erreurs = lire_tube(enfant.stderr.take().unwrap());
    let debut = Instant::now();
    let delai = Duration::from_millis(delai_ms.max(1000));
    let mut note = String::new();
    let code = loop {
        match enfant.try_wait() {
            Ok(Some(etat)) => break etat.code(),
            Ok(None) => {}
            Err(_) => break None,
        }
        if annule.load(Ordering::Relaxed) {
            tuer(pid, &mut enfant);
            note = tm!("\n[commande interrompue par la personne]").to_string();
            break None;
        }
        if debut.elapsed() > delai {
            tuer(pid, &mut enfant);
            note = tm!("\n[commande arrêtée : délai de {delai} s dépassé]", delai = delai.as_secs());
            break None;
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let duree = debut.elapsed();
    let limite = Instant::now() + Duration::from_millis(1500);
    let ((so, fini_s), (se, fini_e)) = (sortie.prendre(limite), erreurs.prendre(limite));
    let mut texte = so.trim_end().to_string();
    if !se.trim().is_empty() {
        if !texte.is_empty() {
            texte.push('\n');
        }
        texte.push_str(se.trim_end());
    }
    let total = texte.chars().count();
    let mut texte = if total > cfg.shell_sortie_max {
        // Le modèle reçoit un aperçu ; la sortie entière reste dans un fichier qu'il peut lire ou fouiller.
        let apercu = tronquer_milieu(&texte, cfg.shell_sortie_max);
        match garder_sortie(&texte) {
            // L'aperçu est du contenu libre : seul le repère entre crochets se traduit.
            Some(f) => format!(
                "{apercu}\n{}",
                tm!(
                    "[sortie de {total} caractères, trop longue : seul cet aperçu est montré. La sortie entière est dans {fichier} ; la lire avec Read (offset et limit) ou y chercher avec Grep]",
                    total = total,
                    fichier = f.display()
                )
            ),
            None => apercu,
        }
    } else {
        texte
    };
    if texte.is_empty() && note.is_empty() {
        texte = tm!("(aucune sortie)").to_string();
    }
    texte.push_str(&note);
    if note.is_empty() && !(fini_s && fini_e) {
        texte.push_str(tm!("\n[la commande est finie, mais un programme qu'elle a lancé tourne encore en arrière-plan]"));
    }
    // une cmdlet qui a échoué en silence (« -ErrorAction SilentlyContinue ») n'est pas un échec : il faut un message d'erreur
    let code = match code {
        Some(CODE_CMDLET) => Some(if se.trim().is_empty() { 0 } else { 1 }),
        autre => autre,
    };
    let echec = !note.is_empty() || code.is_some_and(|c| c != 0);
    if let Some(c) = code.filter(|&c| c != 0) {
        texte.push_str(&tm!("\n[code de sortie : {c}]", c = c));
    }
    let nb = texte.lines().count();
    let apercu = if !note.is_empty() {
        note.trim().trim_matches(['[', ']']).to_string()
    } else if let Some(c) = code.filter(|&c| c != 0) {
        if nb > 1 {
            tm!("échec (code {c}), {nb} lignes", c = c, nb = nb)
        } else {
            tm!("échec (code {c}), {nb} ligne", c = c, nb = nb)
        }
    } else {
        let duree = format!("{:.1}", duree.as_secs_f32());
        if nb > 1 {
            tm!("{nb} lignes en {duree} s", nb = nb, duree = duree)
        } else {
            tm!("{nb} ligne en {duree} s", nb = nb, duree = duree)
        }
    };
    Sortie { texte, erreur: echec, apercu, vue: Vue::Rien }
}

/// Lance une commande en fond : elle tourne à côté, sa sortie s'écrit dans un fichier, et la main revient tout de suite.
fn lancer_en_fond(cfg: &Config, etat: &mut EtatOutils, commande: &str) -> Sortie {
    // les commandes finies depuis longtemps sortent de la liste
    let lances = etat.fonds_lances;
    etat.fonds.retain_mut(|f| f.programme.termine().is_none() || f.numero + 8 > lances);
    let mut en_cours = 0;
    for f in etat.fonds.iter_mut() {
        en_cours += usize::from(f.programme.termine().is_none());
    }
    if en_cours >= 4 {
        return Sortie::echec(tm!("Quatre commandes tournent déjà en fond : arrêtez-en une avec Background (action stop) avant d'en lancer une autre."));
    }
    let (exe, options) = programme_shell();
    let mut cmd: Vec<String> = std::iter::once(exe).chain(options).map(str::to_string).collect();
    cmd.push(if cfg!(windows) { format!("[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'\n{commande}") } else { commande.to_string() });
    etat.fonds_lances += 1;
    let numero = etat.fonds_lances;
    let nom = format!("sorties/fond-{}-{}-{numero}.log", crate::session::horodatage(), std::process::id());
    let journal = crate::config::dossier_appli().join(&nom);
    let _ = std::fs::create_dir_all(crate::config::dossier_appli().join("sorties"));
    let muet: crate::moteur::SurLigne = Arc::new(|_| {});
    match crate::moteur::lancer_programme(&cmd, Some(&cfg.cwd), &nom, false, &muet) {
        Ok(programme) => {
            etat.fonds.push(Fond { numero, commande: commande.to_string(), journal: journal.clone(), programme });
            Sortie::ok(
                tm!(
                    "Commande lancée en fond, numéro {numero}. Sa sortie s'écrit dans {fichier}. Pour voir où elle en est : Background (action list). Pour l'arrêter : Background (action stop, id {numero}). Elle s'arrête d'elle-même à la fin de la conversation.",
                    numero = numero,
                    fichier = journal.display()
                ),
                tm!("lancée en fond, n° {numero}", numero = numero),
            )
        }
        Err(e) => Sortie::echec(tm!("Impossible de lancer la commande : {e}", e = e)),
    }
}

fn commandes_en_fond(etat: &mut EtatOutils, args: &Value) -> Sortie {
    match chaine(args, "action").unwrap_or("list") {
        "stop" => {
            let Some(id) = entier(args, "id") else { return Sortie::echec(tm!("Il manque id (le numéro de la commande à arrêter).")) };
            let Some(f) = etat.fonds.iter_mut().find(|f| u64::from(f.numero) == id) else {
                return Sortie::echec(tm!("Aucune commande en fond ne porte le numéro {id}.", id = id));
            };
            if let Some(code) = f.programme.termine() {
                return Sortie::ok(tm!("La commande {id} était déjà finie (code {code}).", id = id, code = code), tm!("déjà finie"));
            }
            f.programme.arreter();
            Sortie::ok(tm!("Commande {id} arrêtée.", id = id), tm!("arrêtée"))
        }
        _ => {
            if etat.fonds.is_empty() {
                return Sortie::ok(tm!("Aucune commande en fond.").to_string(), tm!("aucune"));
            }
            let mut texte = String::new();
            let mut en_cours = 0;
            for f in etat.fonds.iter_mut() {
                let etat_f = match f.programme.termine() {
                    Some(code) => tm!("finie (code {code})", code = code),
                    None => {
                        en_cours += 1;
                        tm!("en cours depuis {n} s", n = f.programme.debut.elapsed().as_secs())
                    }
                };
                texte.push_str(&format!("[{}] {} : {}\n{}\n{}\n\n", f.numero, etat_f, couper(&f.commande.replace('\n', " ⏎ "), 200), f.journal.display(), f.programme.fin_du_journal(12)));
            }
            Sortie::ok(tronquer_milieu(texte.trim_end(), SORTIE_MAX), tm!("{n} en cours", n = en_cours))
        }
    }
}

// ------------------------------------------------------------------------------------------ web

/// Retire les balises d'une page pour n'en garder que le texte.
pub fn html_en_texte(html: &str) -> String {
    let sans_blocs = regex::Regex::new(r"(?is)<(script|style|noscript|svg|head)\b.*?</(script|style|noscript|svg|head)>").unwrap();
    let t = sans_blocs.replace_all(html, " ");
    let sauts = regex::Regex::new(r"(?i)<(br|/p|/div|/li|/tr|/h[1-6])\b[^>]*>").unwrap();
    let t = sauts.replace_all(&t, "\n");
    let balises = regex::Regex::new(r"(?s)<[^>]*>").unwrap();
    let t = balises.replace_all(&t, "");
    let t = t
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'");
    // les caractères donnés par leur numéro (« &#233; », « &#xE9; »), puis « & » en dernier pour ne rien décoder deux fois
    let numeros = regex::Regex::new(r"&#(?:[xX]([0-9a-fA-F]{1,6})|([0-9]{1,7}));").unwrap();
    let t = numeros.replace_all(&t, |c: &regex::Captures| {
        let n = c.get(1).map(|h| u32::from_str_radix(h.as_str(), 16)).or_else(|| c.get(2).map(|d| d.as_str().parse()));
        n.and_then(Result::ok).and_then(char::from_u32).map(String::from).unwrap_or_else(|| c[0].to_string())
    });
    let t = t.replace("&amp;", "&");
    let mut lignes: Vec<String> = Vec::new();
    for l in t.lines() {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() && lignes.last().is_none_or(|d| d.is_empty()) {
            continue;
        }
        lignes.push(l);
    }
    lignes.join("\n").trim().to_string()
}

pub fn domaine(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or("").to_lowercase()
}

fn page_web(http: &ureq::Agent, args: &Value) -> Sortie {
    let Some(url) = chaine(args, "url").map(str::trim) else { return Sortie::echec(tm!("Il manque url.")) };
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Sortie::echec(tm!("L'adresse doit commencer par http:// ou https://"));
    }
    // L'accord de la personne vaut pour ce site : une redirection n'est suivie que si elle y reste. Vers un autre
    // site (ou une adresse du réseau local), le modèle doit redemander, et la personne revoit l'adresse.
    let sans_suite = {
        let mut b = ureq::AgentBuilder::new().redirects(0).timeout_connect(Duration::from_secs(4)).user_agent(concat!("atelier/", env!("CARGO_PKG_VERSION")));
        if let Ok(tls) = native_tls::TlsConnector::new() {
            b = b.tls_connector(Arc::new(tls));
        }
        b.build()
    };
    let _ = http;
    let mut adresse = url.to_string();
    let mut sauts = 0;
    let rep = loop {
        let rep = match sans_suite.get(&adresse).timeout(Duration::from_secs(25)).call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => return Sortie::echec(tm!("Le site a répondu une erreur {code}.", code = code)),
            Err(e) => return Sortie::echec(tm!("Téléchargement impossible : {e}", e = e)),
        };
        if !(300..400).contains(&rep.status()) {
            break rep;
        }
        let Some(cible) = rep.header("location").map(str::to_string) else { break rep };
        let cible = if cible.starts_with("http://") || cible.starts_with("https://") {
            cible
        } else if let Some(chemin) = cible.strip_prefix('/') {
            let racine: String = adresse.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
            format!("{racine}/{chemin}")
        } else {
            return Sortie::echec(tm!("La page renvoie vers une adresse que cet outil ne sait pas suivre : {cible}", cible = cible));
        };
        sauts += 1;
        if domaine(&cible) != domaine(url) || sauts > 5 {
            return Sortie::echec(tm!("La page renvoie vers une autre adresse : {cible}. Si elle est utile, demandez-la avec WebFetch.", cible = cible));
        }
        adresse = cible;
    };
    let genre = rep.content_type().to_string();
    let mut octets = Vec::new();
    if let Err(e) = rep.into_reader().take(PAGE_WEB_OCTETS_MAX).read_to_end(&mut octets) {
        return Sortie::echec(tm!("Téléchargement interrompu : {e}", e = e));
    }
    let brut = decoder(&octets).unwrap_or_else(|| String::from_utf8_lossy(&octets).to_string());
    let texte = if genre.contains("html") || brut.trim_start().starts_with('<') { html_en_texte(&brut) } else { brut };
    let n = texte.chars().count();
    Sortie::ok(tronquer_milieu(&texte, SORTIE_MAX), tm!("{n} caractères", n = n))
}

// ------------------------------------------------------------------------------------------ étapes

/// La liste d'étapes d'un appel de TodoWrite.
pub fn lire_taches(args: &Value) -> Result<Vec<Tache>, &'static str> {
    // Certains modèles envoient la liste sous forme de texte JSON : on accepte les deux.
    let liste = match args.get("todos") {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::String(s)) => serde_json::from_str::<Vec<Value>>(s)
            .map_err(|_| tm!("todos n'est pas une liste lisible : la liste des étapes n'a pas changé. Envoyez un tableau d'objets {content, status}."))?,
        _ => return Err(tm!("Il manque todos (une liste d'étapes).")),
    };
    Ok(liste
        .iter()
        .filter_map(|t| {
            let texte = t.get("content").and_then(Value::as_str)?.trim().to_string();
            let etat = t.get("status").and_then(Value::as_str).unwrap_or("pending").to_string();
            (!texte.is_empty()).then_some(Tache { texte, etat })
        })
        .collect())
}

fn taches(etat: &mut EtatOutils, args: &Value) -> Sortie {
    let nouvelles = match lire_taches(args) {
        Ok(l) => l,
        Err(e) => return Sortie::echec(e),
    };
    let faites = nouvelles.iter().filter(|t| t.etat == "completed").count();
    etat.taches = nouvelles.clone();
    Sortie {
        texte: tm!("Liste des étapes mise à jour. Continuez, et tenez-la à jour.").to_string(),
        erreur: false,
        apercu: if faites > 1 {
            tm!("{faites} sur {total} faites", faites = faites, total = nouvelles.len())
        } else {
            tm!("{faites} sur {total} faite", faites = faites, total = nouvelles.len())
        },
        vue: Vue::Taches(nouvelles),
    }
}

// ------------------------------------------------------------------------------------------ aiguillage

pub fn executer(
    cfg: &Config,
    etat: &mut EtatOutils,
    http: &ureq::Agent,
    annule: &Arc<AtomicBool>,
    nom: &str,
    args: &Value,
) -> Sortie {
    match nom {
        "Read" => lire(cfg, etat, args),
        "Write" | "Edit" => ecrire_ou_modifier(cfg, etat, nom, args),
        "Glob" => lister(cfg, args, annule),
        "Grep" => chercher(cfg, args, annule),
        "Shell" => {
            let Some(c) = chaine(args, "command").filter(|c| !c.trim().is_empty()) else {
                return Sortie::echec(tm!("Il manque command."));
            };
            if booleen(args, "run_in_background") {
                return lancer_en_fond(cfg, etat, c);
            }
            lancer_commande(cfg, c, entier(args, "timeout_ms"), annule)
        }
        "Background" => commandes_en_fond(etat, args),
        "TodoWrite" => taches(etat, args),
        "WebFetch" => page_web(http, args),
        "Browser" if !cfg.navigateur => Sortie::echec(tm!("Le navigateur n'est disponible que dans la fenêtre d'Atelier.")),
        "Browser" => match crate::navigateur::executer(cfg, args, &crate::navigateur::cible(cfg, args), annule) {
            Ok((texte, image)) => {
                let montree = image.is_some();
                if montree {
                    etat.image_en_attente = image;
                }
                let n = texte.chars().count();
                Sortie::ok(texte, if montree { t!("image montrée au modèle").to_string() } else { tm!("{n} caractères", n = n) })
            }
            Err(e) => Sortie::echec(e),
        },
        "GenerateImage" => Sortie::echec(tm!("La création d'images n'est pas disponible ici.")),
        "GenerateVideo" => Sortie::echec(tm!("La création de vidéos n'est pas disponible ici.")),
        "Screenshot" | "Click" | "Type" if !cfg.ecran => Sortie::echec(tm!("Le pilotage de l'écran n'est pas activé. La personne peut l'activer avec le réglage « screen_control » ou l'option --screen, dans la fenêtre d'Atelier.")),
        "Screenshot" if !cfg.lit_les_images() => Sortie::echec(tm!("Le modèle en service ne sait pas lire les images : une capture d'écran ne lui servirait à rien. Dites-le à la personne.")),
        "Screenshot" => match crate::ecran::photographier(chaine(args, "window")) {
            Ok(capture) => {
                etat.image_en_attente = Some(capture.png);
                Sortie::ok(capture.texte, t!("image montrée au modèle"))
            }
            Err(e) => Sortie::echec(e),
        },
        "Click" => match crate::ecran::cliquer(args) {
            Ok(texte) => Sortie::ok(texte, t!("clic fait")),
            Err(e) => Sortie::echec(e),
        },
        "Type" => match crate::ecran::taper(args) {
            Ok(texte) => Sortie::ok(texte, t!("frappe faite")),
            Err(e) => Sortie::echec(e),
        },
        autre => Sortie::echec(tm!(
            "L'outil « {autre} » n'existe pas. Outils disponibles : Read, Write, Edit, Glob, Grep, Shell, Background, TodoWrite, WebFetch, Agent.",
            autre = autre
        )),
    }
}

/// Ramène les noms proches (ceux d'autres outils connus des modèles) vers les nôtres.
pub fn nom_canonique(nom: &str) -> String {
    let n = nom.trim().to_lowercase().replace(['-', ' '], "_");
    let n = n.rsplit(['.', ':']).next().unwrap_or(&n).to_string();
    match n.as_str() {
        "read" | "read_file" | "view" | "cat" | "lire" => "Read",
        "write" | "write_file" | "create_file" | "ecrire" => "Write",
        "edit" | "edit_file" | "str_replace" | "str_replace_editor" | "replace" | "modifier" => "Edit",
        "glob" | "list_files" | "find_files" | "ls" | "lister" => "Glob",
        "grep" | "search" | "search_files" | "chercher" => "Grep",
        "shell" | "bash" | "powershell" | "run_command" | "execute_command" | "terminal" | "commande" => "Shell",
        "todowrite" | "todo_write" | "todo" | "update_todos" => "TodoWrite",
        "webfetch" | "web_fetch" | "fetch" | "fetch_url" => "WebFetch",
        "browser" | "navigate" | "browser_navigate" | "open_url" | "navigateur" => "Browser",
        "agent" | "task" | "subagent" => "Agent",
        "background" | "bash_output" | "shell_output" | "kill_shell" | "background_tasks" => "Background",
        "generateimage" | "generate_image" | "create_image" | "image_generation" | "text_to_image" | "generer_image" => "GenerateImage",
        "generatevideo" | "generate_video" | "create_video" | "video_generation" | "image_to_video" | "animate_image" | "generer_video" => "GenerateVideo",
        "screenshot" | "capture" | "take_screenshot" => "Screenshot",
        "click" | "mouse_click" | "left_click" | "clic" => "Click",
        "type" | "type_text" | "keyboard" | "key" | "frappe" => "Type",
        "screen" | "ecran" => "Screen",
        _ => return nom.to_string(),
    }
    .to_string()
}

#[cfg(test)]
#[path = "essais_outils.rs"]
mod essais;

#[cfg(test)]
mod essais_archives {
    #[test]
    fn une_archive_est_reconnue_a_son_extension() {
        assert!(super::est_archive(std::path::Path::new("C:/dossier/Jeu.ZIP")));
        assert!(super::est_archive(std::path::Path::new("sauvegarde.rar")));
        assert!(!super::est_archive(std::path::Path::new("notes.txt")));
    }
}
