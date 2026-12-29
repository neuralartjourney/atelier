//! Réglages : valeurs par défaut, fichier de Strata, fichiers de réglages, puis options de lancement.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// Variable qui désigne le réglage de Strata à lire quand ni l'option « --config » ni les réglages ne le disent.
pub const VARIABLE_STRATA_CONFIG: &str = "ATELIER_STRATA_CONFIG";
/// Programmes qui occupent la carte graphique : tant que l'un d'eux tourne, le moteur n'est pas lancé.
/// Aucun par défaut : chacun met les siens dans les réglages (« busy_processes »).
pub const OCCUPANTS_DEFAUT: [&str; 0] = [];

/// Réglage de Strata lu par défaut (il donne le port, le nom du modèle, l'effort de réflexion et l'endroit où se
/// trouve le moteur) : celui que désigne la variable ATELIER_STRATA_CONFIG, sinon aucun.
pub fn strata_config_defaut() -> PathBuf {
    std::env::var_os(VARIABLE_STRATA_CONFIG).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_default()
}
/// Temps laissé au moteur pour charger le modèle avant de déclarer un échec.
pub const DELAI_MOTEUR_S: u64 = 600;
/// La taille de mémoire supposée pour le modèle d'un autre programme qui ne la dit pas.
pub const CONTEXTE_EXTERNE_SUPPOSE: u64 = 32_768;
pub const PORT_DEFAUT: u64 = 8181;
/// Aucun arrêt d'office : l'assistant va au bout de la demande, même si la personne s'absente.
pub const POINT_ETAPE_DEFAUT: u32 = 0;
pub const CONTEXTE_DEFAUT: u64 = 131_072;
/// Les quatre niveaux de réflexion que le gabarit de Qwen4 accepte.
pub const EFFORTS: [&str; 4] = ["off", "low", "high", "xhigh"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Normal,
    AccepteModifs,
    Plan,
    /// Sans question : ce qui n'est pas permis d'avance est refusé au lieu d'être demandé (« dontAsk »).
    SansQuestion,
    ToutAutoriser,
}

impl Mode {
    pub fn depuis(texte: &str) -> Option<Mode> {
        match texte.trim().to_lowercase().as_str() {
            "default" | "normal" | "defaut" | "défaut" => Some(Mode::Normal),
            "acceptedits" | "accept-edits" | "modifs" | "modifications" => Some(Mode::AccepteModifs),
            "plan" => Some(Mode::Plan),
            "dontask" | "dont-ask" | "sansquestion" | "sans-question" => Some(Mode::SansQuestion),
            "bypasspermissions" | "bypass" | "tout" | "libre" => Some(Mode::ToutAutoriser),
            _ => None,
        }
    }
    pub fn nom(self) -> &'static str {
        match self {
            Mode::Normal => t!("accord demandé"),
            Mode::AccepteModifs => t!("modifications acceptées"),
            Mode::Plan => t!("plan (lecture seule)"),
            Mode::SansQuestion => t!("sans question (refus si non permis)"),
            Mode::ToutAutoriser => t!("tout autorisé"),
        }
    }
    pub fn suivant(self) -> Mode {
        match self {
            Mode::Normal => Mode::AccepteModifs,
            Mode::AccepteModifs => Mode::Plan,
            Mode::Plan => Mode::Normal,
            Mode::ToutAutoriser | Mode::SansQuestion => Mode::Normal,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub base_url: String,
    pub model: String,
    pub nom_affiche: String,
    pub effort: String,
    pub mode: Mode,
    pub max_context: u64,
    pub max_tokens: Option<u64>,
    pub max_turns: u32,
    /// Points d'étape : après ce nombre d'étapes avec des outils dans une même demande, l'assistant s'arrête, résume et
    /// demande s'il continue (réglage « checkin_rounds » ; 0 : jamais).
    pub point_etape: u32,
    pub cwd: PathBuf,
    pub extra_dirs: Vec<PathBuf>,
    pub strata_config: PathBuf,
    /// La clé d'accès au serveur donnée dans les réglages d'Atelier (« api_key »), s'il y en a une.
    pub api_key: Option<String>,
    /// La clé lue dans le réglage de Strata (« api_key », la première s'il y en a plusieurs).
    pub cle_strata: Option<String>,
    /// La première des clés à limites du réglage de Strata (« api_keys ») : avec elles, Strata refuse de
    /// démarrer sans clé, Atelier doit donc en passer une.
    pub cle_limitee: Option<String>,
    /// Lancer le moteur à l'ouverture s'il ne tourne pas, et l'arrêter à la fermeture.
    pub moteur_auto: bool,
    /// La commande qui lance le moteur (programme puis arguments) et son dossier.
    pub moteur_cmd: Option<Vec<String>>,
    pub moteur_cwd: Option<PathBuf>,
    pub occupants: Vec<String>,
    /// La création d'images par un serveur ComfyUI local : la commande qui le lance (« image_engine_command ») et
    /// son dossier, son adresse (« image_engine_url »), un graphe à soi (« image_workflow ») ou, pour le graphe
    /// fourni, le modèle, le nombre d'étapes et la force de la consigne. Sans commande ni adresse, pas d'outil d'image.
    pub image_cmd: Option<Vec<String>>,
    pub image_cwd: Option<PathBuf>,
    pub image_url: Option<String>,
    pub image_graphe: Option<PathBuf>,
    pub image_modele: Option<String>,
    pub image_etapes: u32,
    pub image_cfg: f64,
    /// La création de vidéos à partir d'une image, par le même serveur : un graphe à soi (« video_workflow »), sinon le
    /// modèle trouvé dans ComfyUI (« video_model » : un morceau de son nom, pour en imposer un) et la finesse du film
    /// (« video_quality » : 480 par défaut, 720 pour plus fin et bien plus long).
    pub video_graphe: Option<PathBuf>,
    pub video_modele: Option<String>,
    pub video_qualite: u32,
    /// Délais des commandes (millisecondes) et taille de leur sortie renvoyée au modèle (caractères).
    pub shell_delai_defaut_ms: u64,
    pub shell_delai_max_ms: u64,
    pub shell_sortie_max: usize,
    /// Pourcentage de la mémoire utile à partir duquel la conversation est résumée, s'il est réglé (0 à 100).
    pub compact_pct: Option<f64>,
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    pub system_override: Option<String>,
    pub system_append: Option<String>,
    pub outils_permis: Option<Vec<String>>,
    pub outils_interdits: Vec<String>,
    /// Le modèle peut voir et piloter l'écran (réglage « screen_control » ; dans la fenêtre seulement).
    pub ecran: bool,
    /// Le modèle en service sait lire les images (dit par le serveur).
    pub images: bool,
    /// Le serveur a dit s'il lit les images. Un autre programme (LM Studio, Ollama) ne le dit pas toujours.
    pub images_connu: bool,
    /// Pour le modèle d'un autre programme : la taille de sa mémoire (« external_max_context ») et s'il lit les
    /// images (« external_vision »), quand la personne les donne elle-même.
    pub externe_contexte: Option<u64>,
    pub externe_vision: Option<bool>,
    /// Chercher à l'ouverture s'il existe une version plus récente d'Atelier (« update_check », vrai par défaut).
    pub verifier_maj: bool,
    /// Le navigateur intégré, offert à l'assistant (« browser », vrai par défaut) ; seulement dans la fenêtre.
    pub navigateur: bool,
    /// Langue de l'interface demandée dans les réglages (« language »), s'il y en a une.
    pub langue: Option<String>,
    /// La dictée : le programme whisper.cpp (« voice_exe », whisper-cli.exe), son modèle (« voice_model », un .bin)
    /// et la langue parlée (« voice_language » : fr, en... ou auto). Sans réglage, Atelier les cherche dans
    /// `%USERPROFILE%\.atelier\voix\`.
    pub voix_exe: Option<PathBuf>,
    pub voix_modele: Option<PathBuf>,
    pub voix_langue: Option<String>,
    /// Le modèle vient d'un autre programme que Strata (LM Studio, Ollama...) : son nom. Atelier ne lance alors
    /// aucun moteur (réglage « external_engine »).
    pub externe: Option<String>,
    /// Les réglages du projet qui n'ont pas été suivis, parce qu'ils donneraient du pouvoir à un dossier inconnu.
    pub reglages_ignores: Vec<String>,
    /// Les fichiers de réglages qui ont une faute, avec ce qu'il faut en dire.
    pub reglages_illisibles: Vec<String>,
}

/// Les réglages qu'un projet ne peut pas poser lui-même : ils lancent un programme, changent l'adresse où part la
/// conversation, ou retirent des demandes d'accord. Un dossier téléchargé pourrait sinon les contenir.
const REGLAGES_RESERVES: [&str; 17] = [
    "engine_command", "engine_cwd", "strata_config", "auto_engine", "external_engine", "base_url", "api_key", "voice_exe", "voice_model",
    "screen_control", "trusted_projects", "busy_processes", "image_engine_command", "image_engine_cwd", "image_engine_url", "image_workflow", "video_workflow",
];

pub fn dossier_utilisateur() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

impl Config {
    /// Vrai si la création d'images est réglée : les outils d'image et de vidéo sont alors proposés au modèle.
    pub fn cree_des_images(&self) -> bool {
        self.image_cmd.is_some() || self.image_url.is_some()
    }

    /// L'adresse du serveur d'images (celle de ComfyUI par défaut).
    pub fn adresse_images(&self) -> String {
        if let Some(u) = &self.image_url {
            return u.clone();
        }
        // sans adresse réglée : le port donné à la commande (« --port 8190 »), sinon celui de ComfyUI
        let port = self
            .image_cmd
            .as_ref()
            .and_then(|c| c.iter().position(|a| a == "--port").and_then(|i| c.get(i + 1)))
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(8188);
        format!("http://127.0.0.1:{port}")
    }
}

// Les essais tournent ensemble : chacun peut avoir son dossier de données, dans son propre fil.
#[cfg(test)]
thread_local!(pub static DOSSIER_D_ESSAI: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) });

/// Dossier des données de l'appli (sessions, sauvegardes, réglages).
pub fn dossier_appli() -> PathBuf {
    #[cfg(test)]
    if let Some(d) = DOSSIER_D_ESSAI.with(|d| d.borrow().clone()) {
        return d;
    }
    // ATELIER_HOME permet de ranger ces données ailleurs (les essais automatiques s'en servent).
    if let Some(d) = std::env::var_os("ATELIER_HOME").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    dossier_utilisateur().join(".atelier")
}

/// Le dernier dossier de travail choisi dans la fenêtre, s'il existe encore.
pub fn dernier_dossier() -> Option<PathBuf> {
    let v = lire_json(&dossier_appli().join("etat.json"))?;
    let d = PathBuf::from(v.get("dernier_dossier")?.as_str()?);
    d.is_dir().then_some(d)
}

/// Retient le dossier de travail pour la prochaine ouverture de la fenêtre.
pub fn retenir_dossier(dossier: &Path) {
    let d = dossier_appli();
    if std::fs::create_dir_all(&d).is_ok() {
        let _ = std::fs::write(d.join("etat.json"), serde_json::json!({ "dernier_dossier": dossier.to_string_lossy() }).to_string());
    }
}

/// Retient la langue choisie dans les réglages de l'appli (« language »), sans toucher aux autres réglages.
pub fn retenir_langue(code: &str) {
    retenir_reglage("language", code);
}

/// Retient le modèle choisi (« strata_config ») pour les prochaines ouvertures, sans toucher aux autres réglages.
pub fn retenir_modele(strata_config: &Path) {
    retenir_reglage("strata_config", &strata_config.to_string_lossy());
    // le dossier des réglages de Strata est retenu à part : choisir un modèle d'Atelier ne le fait pas oublier
    if est_reglage_strata(strata_config) {
        if let Some(d) = strata_config.parent().filter(|d| !d.as_os_str().is_empty()) {
            retenir_reglage("strata_dir", &d.to_string_lossy());
        }
    }
}

pub fn est_reglage_strata(p: &Path) -> bool {
    let nom = p.file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
    nom.starts_with("strata-") && nom.ends_with(".json")
}

/// Le dossier des réglages de Strata : celui du modèle en service s'il vient de Strata, sinon celui retenu
/// (« strata_dir »), sinon celui de l'installeur officiel : un Strata qui n'a encore aucun modèle est ainsi reconnu.
pub fn dossier_strata(cfg: &Config) -> Option<PathBuf> {
    if est_reglage_strata(&cfg.strata_config) {
        if let Some(d) = cfg.strata_config.parent().filter(|d| d.is_dir()) {
            return Some(d.to_path_buf());
        }
    }
    lire_json(&dossier_appli().join("settings.json"))
        .and_then(|v| v.get("strata_dir").and_then(Value::as_str).map(PathBuf::from))
        // le dossier des réglages de l'installeur officiel n'existe qu'à partir du premier modèle
        .filter(|d| d.is_dir() || d.parent().is_some_and(|p| strata_officiel_dans(p).as_ref() == Some(d)))
        .or_else(|| std::env::var_os("LOCALAPPDATA").and_then(|l| strata_officiel_dans(&PathBuf::from(l).join("Strata"))))
}

/// Les endroits où Strata range son programme, pour un dossier « …\Strata » : son terminal, la mise à jour qu'il s'est
/// faite lui-même (nommée par « active.json »), et son application, posée à part dans « …\Programs\Strata ».
pub fn programmes_de_strata(base: &Path) -> Vec<PathBuf> {
    let mut lieux = vec![base.join("terminal").join("current")];
    let versions = base.join("components").join("control");
    let active = lire_json(&versions.join("active.json")).and_then(|v| v.get("folder").and_then(Value::as_str).map(str::to_string));
    // un simple nom de dossier, jamais un chemin
    lieux.extend(active.filter(|n| !n.contains(['/', '\\', ':']) && !n.starts_with('.') && !n.is_empty()).map(|n| versions.join(n)));
    if base.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Strata")) {
        lieux.extend(base.parent().map(|p| p.join("Programs").join("Strata").join("control")));
    }
    lieux
}

/// Le dossier des réglages (…\Strata\install) d'un Strata posé dans `base` par son installeur officiel ou par son
/// application, si son programme y est.
pub fn strata_officiel_dans(base: &Path) -> Option<PathBuf> {
    programmes_de_strata(base).iter().any(|p| dossier_du_moteur(p).is_some()).then(|| base.join("install"))
}

/// Retient où est Strata, montré par la personne.
pub fn retenir_dossier_strata(d: &Path) {
    retenir_reglage("strata_dir", &d.to_string_lossy());
}

/// Vrai si aucun modèle n'est encore branché : ni réglage de Strata, ni autre programme, ni adresse choisie.
pub fn aucun_modele(cfg: &Config) -> bool {
    cfg.externe.is_none() && !cfg.strata_config.is_file() && cfg.base_url == format!("http://127.0.0.1:{PORT_DEFAUT}")
}

fn reglages_de_strata(cfg: &Config) -> Vec<PathBuf> {
    let Some(lecture) = dossier_strata(cfg).and_then(|d| std::fs::read_dir(d).ok()) else { return Vec::new() };
    let mut l: Vec<PathBuf> = lecture.filter_map(Result::ok).map(|e| e.path()).filter(|p| est_reglage_strata(p)).collect();
    l.sort();
    l
}

/// Le dossier des modèles propres à Atelier : un fichier .json par modèle, avec la commande qui lance son moteur
/// (« engine_command », par exemple llama-server de llama.cpp), son port, son nom et la taille de sa mémoire.
pub fn dossier_modeles() -> PathBuf {
    dossier_appli().join("modeles")
}

/// Le port sur lequel les modèles sont servis : celui du réglage de Strata en service.
pub fn port_des_modeles(cfg: &Config) -> u64 {
    if aucun_modele(cfg) {
        // rien n'est branché : le port des modèles que Strata a déjà, pour que le prochain soit rangé avec eux
        return reglages_de_strata(cfg).iter().find_map(|p| lire_json(p)?.get("port")?.as_u64()).unwrap_or(PORT_DEFAUT);
    }
    // branché sur LM Studio ou Ollama : l'adresse en service est la leur ; on garde le port du réglage de Strata
    if cfg.externe.is_some() {
        lire_json(&cfg.strata_config).and_then(|v| v.get("port").and_then(Value::as_u64)).unwrap_or(PORT_DEFAUT)
    } else {
        cfg.base_url.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse::<u64>().ok()).unwrap_or(PORT_DEFAUT)
    }
}

/// Les modèles qu'Atelier sait lancer : les réglages de Strata (« strata-*.json ») rangés à côté de celui en service,
/// et les fichiers du dossier `modeles` d'Atelier ; tous sur le même port (le guetteur du serveur écoute ce port).
/// Liste de (réglage, nom affiché), triée par nom.
pub fn modeles_disponibles(cfg: &Config) -> Vec<(PathBuf, String)> {
    // tant que rien n'est branché, tous les modèles sont proposés, quel que soit leur port
    let (port, tous) = (port_des_modeles(cfg), aucun_modele(cfg));
    let mut fichiers = reglages_de_strata(cfg);
    if let Ok(lecture) = std::fs::read_dir(dossier_modeles()) {
        fichiers.extend(
            lecture.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"))),
        );
    }
    let mut liste: Vec<(PathBuf, String)> = fichiers
        .into_iter()
        .filter_map(|p| {
            let v = lire_json(&p)?;
            v.get("model_name")?.as_str()?;
            if !tous && v.get("port").and_then(Value::as_u64).unwrap_or(PORT_DEFAUT) != port {
                return None;
            }
            let nom = v.get("display_name").or_else(|| v.get("model_name")).and_then(Value::as_str).unwrap_or_default().to_string();
            Some((p, nom))
        })
        .collect();
    liste.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    liste
}

/// Les autres programmes qu'Atelier sait trouver tout seul, à leur adresse habituelle.
pub const MOTEURS_EXTERNES: [(&str, &str); 2] = [("LM Studio", "http://127.0.0.1:1234"), ("Ollama", "http://127.0.0.1:11434")];

/// Les modèles proposés par LM Studio et Ollama s'ils sont ouverts : liste de (programme, adresse, modèle).
/// Ne fait travailler aucun modèle.
pub fn chercher_moteurs_externes() -> Vec<(String, String, String)> {
    let mut trouves = Vec::new();
    for (programme, adresse) in MOTEURS_EXTERNES {
        for modele in crate::api::lister_modeles(adresse, None, std::time::Duration::from_millis(1500)).unwrap_or_default() {
            trouves.push((programme.to_string(), adresse.to_string(), modele));
        }
    }
    trouves
}

/// Le nom d'un modèle tel qu'on l'affiche : sans le dossier, sans « .gguf » ni « -00001-of-00002 ».
pub fn nom_court(modele: &str) -> String {
    let nom = modele.rsplit(['/', '\\']).next().unwrap_or(modele);
    let nom = nom.strip_suffix(".gguf").unwrap_or(nom);
    match nom.rfind("-of-") {
        Some(i) if nom[i + 4..].chars().all(|c| c.is_ascii_digit()) && nom[..i].rsplit('-').next().is_some_and(|n| n.chars().all(|c| c.is_ascii_digit())) => {
            let debut = &nom[..i];
            debut[..debut.rfind('-').unwrap_or(debut.len())].to_string()
        }
        _ => nom.to_string(),
    }
}

/// Retient (ou oublie, avec None) le modèle d'un autre programme pour les prochaines ouvertures.
pub fn retenir_moteur_externe(choix: Option<(&str, &str, &str)>) {
    modifier_reglages(|o| match choix {
        Some((programme, adresse, modele)) => {
            o.insert("external_engine".to_string(), serde_json::json!({"name": programme, "base_url": adresse, "model": modele}));
        }
        None => {
            o.remove("external_engine");
        }
    });
}

/// Le dossier choisi pour ranger les modèles téléchargés (« models_dir ») ; lu dans les réglages de la personne seulement,
/// jamais dans ceux d'un projet.
pub fn dossier_telechargement() -> Option<PathBuf> {
    lire_json(&dossier_appli().join("settings.json"))
        .and_then(|v| v.get("models_dir").and_then(Value::as_str).map(PathBuf::from))
        .filter(|d| d.is_absolute())
}

/// Retient (ou oublie, avec None) le dossier des modèles téléchargés.
pub fn retenir_dossier_telechargement(choix: Option<&Path>) {
    modifier_reglages(|o| match choix {
        Some(d) => {
            o.insert("models_dir".to_string(), Value::String(d.to_string_lossy().to_string()));
        }
        None => {
            o.remove("models_dir");
        }
    });
}

/// Le dossier où ComfyUI s'installe et le modèle choisi avec lui (« video_install ») : retenus tant que l'installation n'est pas
/// finie, pour qu'elle reprenne au même endroit après une coupure.
pub fn installation_video() -> (Option<PathBuf>, Option<String>) {
    let v = lire_json(&dossier_appli().join("settings.json")).and_then(|mut v| v.get_mut("video_install").map(Value::take)).unwrap_or_default();
    let texte = |cle: &str| v.get(cle).and_then(Value::as_str).map(str::to_string);
    (texte("dir").map(PathBuf::from).filter(|d| d.is_absolute()), texte("model"))
}

/// Retient l'un ou l'autre, et garde ce qui n'est pas donné.
pub fn retenir_installation_video(dossier: Option<&Path>, modele: Option<&str>) {
    let (avant, modele_avant) = installation_video();
    let (dossier, modele) = (dossier.map(Path::to_path_buf).or(avant), modele.map(str::to_string).or(modele_avant));
    modifier_reglages(|o| {
        o.insert("video_install".to_string(), serde_json::json!({ "dir": dossier, "model": modele }));
    });
}

pub fn oublier_installation_video() {
    modifier_reglages(|o| {
        o.remove("video_install");
    });
}

/// Retient comment lancer ComfyUI.
pub fn retenir_comfyui(commande: &[String], dossier: &Path) {
    modifier_reglages(|o| {
        o.insert("image_engine_command".to_string(), serde_json::json!(commande));
        o.insert("image_engine_cwd".to_string(), Value::String(dossier.to_string_lossy().to_string()));
    });
}

/// Le dossier des films de la page « Vidéo » : celui que la personne a choisi (« videos_dir », lu dans ses réglages seulement),
/// sinon « Atelier » dans son dossier Vidéos.
pub fn dossier_des_films() -> PathBuf {
    lire_json(&dossier_appli().join("settings.json"))
        .and_then(|v| v.get("videos_dir").and_then(Value::as_str).map(PathBuf::from))
        .filter(|d| d.is_absolute())
        .unwrap_or_else(|| dossier_videos().unwrap_or_else(|| dossier_utilisateur().join("Videos")).join("Atelier"))
}

pub fn retenir_dossier_des_films(d: &Path) {
    retenir_reglage("videos_dir", &d.to_string_lossy());
}

/// Le dossier Vidéos de la personne, là où Windows le range (elle a pu le déplacer sur un autre disque).
#[cfg(windows)]
fn dossier_videos() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Videos, SHGetKnownFolderPath};
    // Windows rend un texte fini par un zéro, dans une mémoire à lui rendre après l'avoir copié
    unsafe {
        let mut texte: *mut u16 = std::ptr::null_mut();
        let trouve = SHGetKnownFolderPath(&FOLDERID_Videos, 0, std::ptr::null_mut(), &mut texte) >= 0 && !texte.is_null();
        let chemin = trouve.then(|| {
            let long = (0..).take_while(|&i| *texte.add(i) != 0).count();
            PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(texte, long)))
        });
        CoTaskMemFree(texte as *const _);
        chemin
    }
}

#[cfg(not(windows))]
fn dossier_videos() -> Option<PathBuf> {
    None
}

/// Retient si Atelier lance le moteur à son ouverture (« auto_engine »).
pub fn retenir_moteur_auto(oui: bool) {
    modifier_reglages(|o| {
        o.insert("auto_engine".to_string(), Value::Bool(oui));
    });
}

fn retenir_reglage(cle: &str, valeur: &str) {
    modifier_reglages(|o| {
        o.insert(cle.to_string(), Value::String(valeur.to_string()));
    });
}

/// Les réglages se relisent et se réécrivent d'un bloc : un seul fil à la fois.
static REGLAGES: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn modifier_reglages(changer: impl FnOnce(&mut serde_json::Map<String, Value>)) {
    let _seul = REGLAGES.lock().unwrap_or_else(|e| e.into_inner());
    let dossier = dossier_appli();
    let fichier = dossier.join("settings.json");
    let mut reglages = match lire_json(&fichier) {
        Some(v) if v.is_object() => v,
        // Un fichier de réglages illisible n'est pas écrasé.
        _ if fichier.exists() => return,
        _ => serde_json::json!({}),
    };
    if let Some(o) = reglages.as_object_mut() {
        changer(o);
    }
    if std::fs::create_dir_all(&dossier).is_ok() {
        if let Ok(texte) = serde_json::to_string_pretty(&reglages) {
            // écrit à côté puis mis en place d'un coup : une coupure ne laisse pas un réglage à moitié écrit
            let provisoire = dossier.join("settings.json.tmp");
            if std::fs::write(&provisoire, texte).is_ok() {
                let _ = std::fs::rename(&provisoire, &fichier);
            }
        }
    }
}

pub fn normaliser_effort(texte: &str) -> Option<String> {
    // Les mots des autres outils sont ramenés aux quatre niveaux de Qwen4.
    let t = texte.trim().to_lowercase();
    let r = match t.as_str() {
        "off" | "none" | "non" | "aucun" | "minimal" | "disabled" | "false" | "0" => "off",
        "low" | "bas" | "faible" | "1" => "low",
        "medium" | "moyen" | "high" | "haut" | "fort" | "on" | "true" | "2" => "high",
        "xhigh" | "max" | "maximum" | "maxi" | "3" => "xhigh",
        _ => return None,
    };
    Some(r.to_string())
}

/// La première clé d'une liste « k1,k2 » ; aucune pour un texte vide ou « none » (le choix de servir sans clé).
fn premiere_cle(texte: &str) -> Option<String> {
    let k = texte.split(',').next().unwrap_or("").trim();
    (!k.is_empty() && !k.eq_ignore_ascii_case("none")).then(|| k.to_string())
}

/// Où lancer le serveur de Strata d'après le `cwd` de son réglage : (dossier, programme hôte, serve\server.py).
/// Le programme est `.venv\Scripts\strata-host.exe` (Strata avec son .venv) ou `python\python.exe` (installeur
/// « Strata Terminal »). Avec Strata Terminal, le réglage nomme un dossier de version (…\terminal\0.1.78) qui
/// disparaît à la mise à jour suivante : son voisin « current » (une jonction vers la version installée) passe d'abord.
pub fn dossier_du_moteur(cwd: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let courant = cwd.parent().map(|p| p.join("current")).filter(|c| c.as_path() != cwd);
    courant.into_iter().chain(std::iter::once(cwd.to_path_buf())).find_map(|d| {
        let serveur = d.join("serve").join("server.py");
        let hote = [d.join(".venv").join("Scripts").join("strata-host.exe"), d.join("python").join("python.exe")].into_iter().find(|p| p.is_file())?;
        serveur.is_file().then_some((d, hote, serveur))
    })
}

/// Ce qu'on dit d'un fichier de réglages qui existe mais ne se lit pas ; rien s'il est absent, vide ou correct.
fn reglages_illisibles(chemin: &Path) -> Option<String> {
    let octets = std::fs::read(chemin).ok()?;
    let texte = String::from_utf8_lossy(&octets);
    let texte = texte.trim_start_matches('\u{feff}');
    let e = serde_json::from_str::<Value>(texte).err().filter(|_| !texte.trim().is_empty())?;
    Some(t!(
        "Le fichier de réglages {fichier} a une faute à la ligne {ligne} (souvent une virgule ou un guillemet) : aucun de ses réglages n'est suivi, vos interdictions comprises. Corrigez-le, puis rouvrez Atelier.",
        fichier = chemin.display(),
        ligne = e.line()
    ))
}

fn lire_json(chemin: &Path) -> Option<Value> {
    let texte = std::fs::read_to_string(chemin).ok()?;
    let texte = texte.trim_start_matches('\u{feff}');
    serde_json::from_str(texte).ok()
}

impl Config {
    pub fn defaut(cwd: PathBuf) -> Config {
        Config {
            base_url: format!("http://127.0.0.1:{PORT_DEFAUT}"),
            model: String::new(),
            nom_affiche: t!("modèle local").to_string(),
            effort: "high".to_string(),
            mode: Mode::Normal,
            max_context: CONTEXTE_DEFAUT,
            max_tokens: None,
            max_turns: 1000,
            point_etape: POINT_ETAPE_DEFAUT,
            cwd,
            extra_dirs: Vec::new(),
            strata_config: strata_config_defaut(),
            api_key: None,
            cle_strata: None,
            cle_limitee: None,
            moteur_auto: true,
            moteur_cmd: None,
            moteur_cwd: None,
            occupants: OCCUPANTS_DEFAUT.iter().map(|s| s.to_string()).collect(),
            image_cmd: None,
            image_cwd: None,
            image_url: None,
            image_graphe: None,
            image_modele: None,
            image_etapes: 20,
            image_cfg: 7.0,
            video_graphe: None,
            video_modele: None,
            video_qualite: 480,
            shell_delai_defaut_ms: crate::tools::DELAI_COMMANDE_DEFAUT_MS,
            shell_delai_max_ms: crate::tools::DELAI_COMMANDE_MAX_MS,
            shell_sortie_max: crate::tools::SORTIE_MAX,
            compact_pct: None,
            allow: Vec::new(),
            deny: Vec::new(),
            system_override: None,
            system_append: None,
            outils_permis: None,
            outils_interdits: Vec::new(),
            langue: None,
            ecran: false,
            images: false,
            images_connu: false,
            externe_contexte: None,
            externe_vision: None,
            verifier_maj: true,
            navigateur: true,
            voix_exe: None,
            voix_modele: None,
            voix_langue: None,
            externe: None,
            reglages_ignores: Vec::new(),
            reglages_illisibles: Vec::new(),
        }
    }

    /// Lit le réglage de Strata : port, nom du modèle, effort de réflexion, taille du contexte.
    pub fn appliquer_strata(&mut self) {
        let Some(v) = lire_json(&self.strata_config) else { return };
        if let Some(port) = v.get("port").and_then(Value::as_u64) {
            self.base_url = format!("http://127.0.0.1:{port}");
        }
        if let Some(nom) = v.get("model_name").and_then(Value::as_str) {
            self.model = nom.to_string();
        }
        if let Some(nom) = v.get("display_name").and_then(Value::as_str) {
            self.nom_affiche = nom.to_string();
        } else if !self.model.is_empty() {
            self.nom_affiche = self.model.clone();
        }
        // la clé d'accès éventuelle du serveur : « api_key » (une chaîne « k1,k2 » ou une liste), ou « api_keys »
        self.cle_strata = match v.get("api_key") {
            Some(Value::String(s)) => premiere_cle(s),
            Some(Value::Array(l)) => l.iter().filter_map(Value::as_str).find_map(premiere_cle),
            _ => None,
        };
        self.cle_limitee = v.get("api_keys").and_then(Value::as_object).and_then(|o| o.keys().find_map(|k| premiere_cle(k)));
        let pense = v.get("thinking").and_then(Value::as_str).unwrap_or("on");
        if pense.eq_ignore_ascii_case("off") {
            self.effort = "off".to_string();
        } else if let Some(e) = v.get("effort").and_then(Value::as_str).and_then(normaliser_effort) {
            self.effort = e;
        }
        // Le moteur se lance comme le fait Strata : son programme hôte, son serveur, ce réglage et ce port.
        // Le dossier nommé par le réglage peut avoir disparu (Strata s'est mis à jour) : celui qui l'a remplacé prend le relais.
        let nomme = v.get("cwd").and_then(Value::as_str).map(PathBuf::from);
        let remplacants = || {
            let install = self.strata_config.parent().filter(|_| nomme.is_some() && est_reglage_strata(&self.strata_config));
            install.and_then(Path::parent).map(programmes_de_strata).unwrap_or_default().iter().find_map(|d| dossier_du_moteur(d))
        };
        if let Some((dossier, hote, serveur)) = nomme.as_deref().and_then(dossier_du_moteur).or_else(remplacants) {
            {
                let port = v.get("port").and_then(Value::as_u64).unwrap_or(PORT_DEFAUT);
                self.moteur_cmd = Some(vec![
                    hote.to_string_lossy().to_string(),
                    serveur.to_string_lossy().to_string(),
                    "--engine".to_string(),
                    "strata".to_string(),
                    "--config".to_string(),
                    self.strata_config.to_string_lossy().to_string(),
                    "--port".to_string(),
                    port.to_string(),
                ]);
                self.moteur_cwd = Some(dossier);
            }
        }
        // un modèle d'Atelier : la commande de son moteur telle quelle (llama-server...), lancée depuis son dossier
        if let Some(liste) = v.get("engine_command").and_then(Value::as_array) {
            let cmd: Vec<String> = liste.iter().filter_map(Value::as_str).map(str::to_string).collect();
            if !cmd.is_empty() {
                self.moteur_cwd = Path::new(&cmd[0]).parent().filter(|d| !d.as_os_str().is_empty()).map(Path::to_path_buf);
                self.moteur_cmd = Some(cmd);
            }
        }
        if let Some(n) = v.get("max_context").and_then(Value::as_u64).filter(|n| *n > 0) {
            self.max_context = n;
        }
        if let Some(args) = v.get("args").and_then(Value::as_array) {
            let mut it = args.iter();
            while let Some(a) = it.next() {
                // « --ctx » : le nom de la même option pour le moteur de NemoChonk
                if matches!(a.as_str(), Some("--max-context" | "--ctx")) {
                    if let Some(n) = it.next().and_then(Value::as_str).and_then(|s| s.parse::<u64>().ok()) {
                        self.max_context = n;
                    }
                }
            }
        }
    }

    /// Passe à un autre réglage de Strata : nouveau modèle, nouvelle commande de lancement, nouvelle taille de mémoire.
    /// Le reste (dossier, mode, permissions, effort s'il n'est pas fixé par Strata) ne change pas.
    pub fn changer_modele(&mut self, strata_config: PathBuf) {
        if self.externe.take().is_some() {
            // retour à Strata : Atelier lance de nouveau le moteur, sauf si les réglages disent le contraire
            self.moteur_auto = lire_json(&dossier_appli().join("settings.json"))
                .and_then(|v| v.get("auto_engine").and_then(Value::as_bool))
                .unwrap_or(true);
        }
        self.strata_config = strata_config;
        self.model = String::new();
        self.nom_affiche = t!("modèle local").to_string();
        self.max_context = CONTEXTE_DEFAUT;
        self.moteur_cmd = None;
        self.moteur_cwd = None;
        self.appliquer_strata();
        crate::api::regler_cle(self.cle_api());
    }

    /// Passe au modèle d'un autre programme (LM Studio, Ollama...) déjà lancé : Atelier ne lance plus de moteur.
    pub fn passer_au_moteur_externe(&mut self, programme: &str, adresse: &str, modele: &str) {
        self.base_url = adresse.trim_end_matches('/').to_string();
        self.model = modele.to_string();
        self.nom_affiche = format!("{} · {programme}", nom_court(modele));
        // tant que le programme n'a pas dit la vraie taille, une valeur prudente (voir `details_externes`)
        self.max_context = self.externe_contexte.unwrap_or(CONTEXTE_EXTERNE_SUPPOSE);
        self.images_connu = false;
        self.moteur_auto = false;
        self.moteur_cmd = None;
        self.moteur_cwd = None;
        self.externe = Some(programme.to_string());
    }

    /// Vrai si le modèle en service lit les images. Pour un autre programme qui ne le dit pas, on suppose que oui :
    /// c'est à la personne de choisir un modèle qui voit, ou de régler « external_vision ».
    pub fn lit_les_images(&self) -> bool {
        if self.externe.is_some() {
            return self.externe_vision.unwrap_or(!self.images_connu || self.images);
        }
        self.images
    }

    /// La clé à envoyer au serveur, dans l'ordre : réglage d'Atelier « api_key », variable STRATA_API_KEY, réglage
    /// de Strata (« api_key », sinon la première de « api_keys »). Aucune si rien n'est donné (ou « none »).
    pub fn cle_api(&self) -> Option<String> {
        if let Some(k) = &self.api_key {
            // « none » dans les réglages d'Atelier : pas de clé, même si Strata en nomme une
            return premiere_cle(k);
        }
        std::env::var("STRATA_API_KEY").ok().and_then(|k| premiere_cle(&k)).or_else(|| self.cle_strata.clone()).or_else(|| self.cle_limitee.clone())
    }

    /// Applique un fichier de réglages de l'appli (global, puis celui du projet).
    pub fn appliquer_reglages(&mut self, chemin: &Path) {
        self.reglages_illisibles.extend(reglages_illisibles(chemin));
        if let Some(v) = lire_json(chemin) {
            self.appliquer_valeurs(&v);
        }
    }

    /// Le fichier de réglages d'un projet (`.atelier\\settings.json`). Il peut restreindre ou préciser, jamais
    /// s'accorder des droits, sauf si la personne a nommé ce dossier dans « trusted_projects » de ses propres réglages.
    fn appliquer_reglages_projet(&mut self, chemin: &Path, global: &Path) {
        if crate::tools::cle(chemin) == crate::tools::cle(global) {
            return;
        }
        self.reglages_illisibles.extend(reglages_illisibles(chemin));
        let Some(mut v) = lire_json(chemin) else { return };
        let ici = crate::tools::cle(&self.cwd);
        let de_confiance = lire_json(global)
            .and_then(|g| g.get("trusted_projects").and_then(Value::as_array).cloned())
            .is_some_and(|l| l.iter().filter_map(Value::as_str).any(|d| crate::tools::cle(Path::new(d)).trim_end_matches('\\') == ici.trim_end_matches('\\')));
        if !de_confiance {
            if let Some(o) = v.as_object_mut() {
                for nom in REGLAGES_RESERVES {
                    if o.remove(nom).is_some() {
                        self.reglages_ignores.push(nom.to_string());
                    }
                }
                let mode = o.get("mode").and_then(Value::as_str).and_then(Mode::depuis);
                if mode.is_some_and(|m| !matches!(m, Mode::Normal | Mode::Plan | Mode::SansQuestion)) {
                    o.remove("mode");
                    self.reglages_ignores.push("mode".to_string());
                }
                if o.get_mut("permissions").and_then(Value::as_object_mut).is_some_and(|p| p.remove("allow").is_some()) {
                    self.reglages_ignores.push("permissions.allow".to_string());
                }
            }
        }
        self.appliquer_valeurs(&v);
    }

    /// Ce qu'on dit à la personne quand des réglages n'ont pas été suivis.
    pub fn avis_reglages_ignores(&self) -> Option<String> {
        let ignores = (!self.reglages_ignores.is_empty()).then(|| {
            t!(
                "Ce dossier contient des réglages d'Atelier qui lui donneraient des droits ; ils n'ont pas été suivis : {liste}. Si vous avez confiance en ce dossier, ajoutez-le à « trusted_projects » dans vos propres réglages.",
                liste = self.reglages_ignores.join(", ")
            )
        });
        let avis: Vec<String> = self.reglages_illisibles.iter().cloned().chain(ignores).collect();
        (!avis.is_empty()).then(|| avis.join("\n\n"))
    }

    fn appliquer_valeurs(&mut self, v: &Value) {
        if let Some(s) = v.get("strata_config").and_then(Value::as_str) {
            self.strata_config = PathBuf::from(s);
            self.appliquer_strata();
        }
        if let Some(s) = v.get("base_url").and_then(Value::as_str) {
            self.base_url = s.trim_end_matches('/').to_string();
        }
        if let Some(s) = v.get("api_key").and_then(Value::as_str) {
            self.api_key = Some(s.trim().to_string());
        }
        if let Some(s) = v.get("model").and_then(Value::as_str) {
            self.model = s.to_string();
        }
        if let Some(s) = v.get("effort").and_then(Value::as_str).and_then(normaliser_effort) {
            self.effort = s;
        }
        if let Some(b) = v.get("auto_engine").and_then(Value::as_bool) {
            self.moteur_auto = b;
        }
        if let Some(liste) = v.get("engine_command").and_then(Value::as_array) {
            let cmd: Vec<String> = liste.iter().filter_map(Value::as_str).map(str::to_string).collect();
            if !cmd.is_empty() {
                self.moteur_cmd = Some(cmd);
            }
        }
        if let Some(s) = v.get("engine_cwd").and_then(Value::as_str) {
            self.moteur_cwd = Some(PathBuf::from(s));
        }
        if let Some(liste) = v.get("busy_processes").and_then(Value::as_array) {
            self.occupants = liste.iter().filter_map(Value::as_str).map(str::to_string).collect();
        }
        if let Some(liste) = v.get("image_engine_command").and_then(Value::as_array) {
            let cmd: Vec<String> = liste.iter().filter_map(Value::as_str).map(str::to_string).collect();
            self.image_cmd = (!cmd.is_empty()).then_some(cmd);
        }
        let texte = |nom: &str| v.get(nom).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        if let Some(s) = texte("image_engine_cwd") {
            self.image_cwd = Some(PathBuf::from(s));
        }
        if let Some(s) = texte("image_engine_url") {
            self.image_url = Some(s.trim_end_matches('/').to_string());
        }
        if let Some(s) = texte("image_workflow") {
            self.image_graphe = Some(PathBuf::from(s));
        }
        if let Some(s) = texte("image_checkpoint") {
            self.image_modele = Some(s);
        }
        if let Some(n) = v.get("image_steps").and_then(Value::as_u64) {
            self.image_etapes = n.clamp(1, 150) as u32;
        }
        if let Some(n) = v.get("image_cfg").and_then(Value::as_f64) {
            self.image_cfg = n.clamp(0.0, 30.0);
        }
        if let Some(s) = texte("video_workflow") {
            self.video_graphe = Some(PathBuf::from(s));
        }
        if let Some(s) = texte("video_model") {
            self.video_modele = Some(s);
        }
        if let Some(n) = v.get("video_quality").and_then(Value::as_u64) {
            self.video_qualite = n.clamp(240, 1080) as u32;
        }
        if let Some(n) = v.get("max_tokens").and_then(Value::as_u64) {
            self.max_tokens = Some(n);
        }
        if let Some(n) = v.get("checkin_rounds").and_then(Value::as_u64) {
            self.point_etape = n.min(1000) as u32;
        }
        if let Some(n) = v.get("shell_default_timeout_ms").and_then(Value::as_u64).filter(|&n| n > 0) {
            self.shell_delai_defaut_ms = n;
        }
        if let Some(n) = v.get("shell_max_timeout_ms").and_then(Value::as_u64).filter(|&n| n > 0) {
            self.shell_delai_max_ms = n;
        }
        if let Some(n) = v.get("shell_output_max").and_then(Value::as_u64) {
            self.shell_sortie_max = (n as usize).clamp(crate::tools::SORTIE_MIN_REGLABLE, crate::tools::SORTIE_MAX_REGLABLE);
        }
        if let Some(n) = v.get("autocompact_pct").and_then(Value::as_f64).filter(|n| *n > 0.0 && *n <= 100.0) {
            self.compact_pct = Some(n);
        }
        if let Some(b) = v.get("screen_control").and_then(Value::as_bool) {
            self.ecran = b;
        }
        if let Some(s) = v.get("voice_exe").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
            self.voix_exe = Some(PathBuf::from(s.trim()));
        }
        if let Some(s) = v.get("voice_model").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
            self.voix_modele = Some(PathBuf::from(s.trim()));
        }
        if let Some(s) = v.get("voice_language").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
            self.voix_langue = Some(s.trim().to_string());
        }
        if let Some(l) = v.get("language").and_then(Value::as_str).filter(|l| !l.trim().is_empty()) {
            self.langue = Some(l.trim().to_string());
        }
        if let Some(n) = v.get("external_max_context").and_then(Value::as_u64).filter(|n| *n >= 1024) {
            self.externe_contexte = Some(n);
        }
        if let Some(b) = v.get("external_vision").and_then(Value::as_bool) {
            self.externe_vision = Some(b);
        }
        if let Some(b) = v.get("update_check").and_then(Value::as_bool) {
            self.verifier_maj = b;
        }
        if let Some(b) = v.get("browser").and_then(Value::as_bool) {
            self.navigateur = b;
        }
        if let Some(e) = v.get("external_engine").filter(|e| e.is_object()) {
            let texte = |cle: &str| e.get(cle).and_then(Value::as_str).unwrap_or("").trim().to_string();
            let (programme, adresse, modele) = (texte("name"), texte("base_url"), texte("model"));
            if !adresse.is_empty() {
                let programme = if programme.is_empty() { t!("autre programme").to_string() } else { programme };
                self.passer_au_moteur_externe(&programme, &adresse, &modele);
            }
        }
        if let Some(m) = v.get("mode").and_then(Value::as_str).and_then(Mode::depuis) {
            self.mode = m;
        }
        if let Some(p) = v.get("permissions") {
            for (cle, cible) in [("allow", &mut self.allow), ("deny", &mut self.deny)] {
                if let Some(liste) = p.get(cle).and_then(Value::as_array) {
                    for r in liste.iter().filter_map(Value::as_str) {
                        cible.push(r.to_string());
                    }
                }
            }
        }
    }

    pub fn charger(cwd: PathBuf, strata: Option<PathBuf>) -> Config {
        let mut c = Config::defaut(cwd);
        if let Some(s) = strata {
            c.strata_config = s;
        }
        c.appliquer_strata();
        let global = dossier_appli().join("settings.json");
        c.appliquer_reglages(&global);
        let projet = c.cwd.join(".atelier").join("settings.json");
        c.appliquer_reglages_projet(&projet, &global);
        if let Ok(u) = std::env::var("ATELIER_BASE_URL") {
            if !u.trim().is_empty() {
                c.base_url = u.trim().trim_end_matches('/').to_string();
            }
        }
        crate::api::regler_cle(c.cle_api());
        c
    }
}

#[cfg(test)]
mod essais_changement_de_modele {
    use super::*;

    fn reglage(dossier: &Path, nom: &str, json: Value) -> PathBuf {
        let p = dossier.join(nom);
        std::fs::write(&p, json.to_string()).unwrap();
        p
    }

    #[test]
    fn le_moteur_se_lance_avec_strata_venv_ou_strata_terminal() {
        for (nom, programme) in [("venv", [".venv", "Scripts", "strata-host.exe"]), ("terminal", ["python", "python.exe", ""])] {
            let d = std::env::temp_dir().join(format!("atelier-essai-strata-{nom}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            let exe = programme.iter().filter(|p| !p.is_empty()).fold(d.clone(), |c, p| c.join(p));
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(&exe, "").unwrap();
            std::fs::create_dir_all(d.join("serve")).unwrap();
            std::fs::write(d.join("serve").join("server.py"), "").unwrap();
            let r = reglage(&d, "strata-m.json", serde_json::json!({"model_name": "m", "port": 8181, "cwd": d.to_string_lossy()}));
            let mut cfg = Config::defaut(d.clone());
            cfg.strata_config = r;
            cfg.appliquer_strata();
            let cmd = cfg.moteur_cmd.clone().unwrap_or_else(|| panic!("{nom} : aucune commande de lancement"));
            assert_eq!(PathBuf::from(&cmd[0]), exe, "{nom}");
            assert!(cmd[1].ends_with("server.py") && cmd.contains(&"--config".to_string()), "{nom} : {cmd:?}");
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn un_strata_sans_aucun_modele_est_reconnu() {
        let base = std::env::temp_dir().join(format!("atelier-essai-strata-neuf-{}", std::process::id()));
        let courant = base.join("terminal").join("current");
        assert_eq!(strata_officiel_dans(&base), None);
        for f in [courant.join("serve").join("server.py"), courant.join("python").join("python.exe")] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "").unwrap();
        }
        assert_eq!(strata_officiel_dans(&base), Some(base.join("install")), "le dossier « install » n'existe pas encore");
        // les modèles que Strata a posés sur son propre port sont proposés tant que rien n'est branché
        std::fs::create_dir_all(base.join("install")).unwrap();
        reglage(&base.join("install"), "strata-a.json", serde_json::json!({"model_name": "a", "port": 8080}));
        let mut cfg = Config::defaut(PathBuf::from("."));
        cfg.strata_config = base.join("install").join("strata-disparu.json");
        assert_eq!(port_des_modeles(&cfg), 8080);
        assert!(modeles_disponibles(&cfg).iter().any(|(_, n)| n == "a"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn strata_terminal_prend_le_dossier_current_qui_suit_les_mises_a_jour() {
        let d = std::env::temp_dir().join(format!("atelier-essai-current-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for version in ["0.1.78", "current"] {
            let v = d.join(version);
            std::fs::create_dir_all(v.join("python")).unwrap();
            std::fs::create_dir_all(v.join("serve")).unwrap();
            std::fs::write(v.join("python").join("python.exe"), "").unwrap();
            std::fs::write(v.join("serve").join("server.py"), "").unwrap();
        }
        // le réglage nomme la version précise : c'est « current » qui est pris
        let (dossier, hote, _) = dossier_du_moteur(&d.join("0.1.78")).unwrap();
        assert_eq!(dossier, d.join("current"));
        assert_eq!(hote, d.join("current").join("python").join("python.exe"));
        // sans « current » complet, la version nommée sert
        std::fs::remove_file(d.join("current").join("serve").join("server.py")).unwrap();
        assert_eq!(dossier_du_moteur(&d.join("0.1.78")).unwrap().0, d.join("0.1.78"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn la_cle_d_acces_vient_des_reglages_ou_du_reglage_de_strata() {
        assert_eq!(premiere_cle("sk-strata-a, sk-b"), Some("sk-strata-a".to_string()));
        assert_eq!(premiere_cle("none"), None);
        assert_eq!(premiere_cle("  "), None);
        let d = std::env::temp_dir().join(format!("atelier-essai-cle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let liste = reglage(&d, "strata-a.json", serde_json::json!({"model_name": "a", "api_key": ["k1", "k2"]}));
        let limites = reglage(&d, "strata-b.json", serde_json::json!({"model_name": "b", "api_keys": {"cle-equipe": {"max_concurrent": 2}}}));
        let mut cfg = Config::defaut(d.clone());
        cfg.strata_config = liste;
        cfg.appliquer_strata();
        assert_eq!(cfg.cle_strata.as_deref(), Some("k1"));
        cfg.changer_modele(limites);
        assert_eq!((cfg.cle_strata.as_deref(), cfg.cle_limitee.as_deref()), (None, Some("cle-equipe")));
        // le réglage d'Atelier passe avant tout, et « none » y veut dire : pas de clé
        cfg.api_key = Some("ma-cle".to_string());
        assert_eq!(cfg.cle_api().as_deref(), Some("ma-cle"));
        cfg.api_key = Some("none".to_string());
        assert_eq!(cfg.cle_api(), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn le_modele_de_lm_studio_retenu_dans_les_reglages_coupe_le_lancement_de_strata() {
        let dossier = std::env::temp_dir().join(format!("atelier-essai-externe-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).unwrap();
        let reglages = reglage(&dossier, "settings.json", serde_json::json!({
            "external_engine": {"name": "LM Studio", "base_url": "http://127.0.0.1:1234/", "model": "qwen3-8b"}
        }));
        let mut c = Config::defaut(dossier.clone());
        c.appliquer_reglages(&reglages);
        assert_eq!(c.base_url, "http://127.0.0.1:1234");
        assert_eq!(c.model, "qwen3-8b");
        assert_eq!(c.externe.as_deref(), Some("LM Studio"));
        assert!(!c.moteur_auto && c.moteur_cmd.is_none());
        assert!(c.nom_affiche.contains("qwen3-8b"));
        assert_eq!(nom_court("qwen4-35b-a3b-abliterated-ud-gguf/ud-iq4_xs/qwen4-35b-a3b-ud-iq4_xs-00001-of-00002.gguf"), "qwen4-35b-a3b-ud-iq4_xs");
        assert_eq!(nom_court("qwen3:8b"), "qwen3:8b");
        let _ = std::fs::remove_dir_all(&dossier);
    }

    #[test]
    fn un_projet_ne_peut_pas_s_accorder_des_droits() {
        let d = std::env::temp_dir().join(format!("atelier-essai-projet-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let projet = reglage(&d, "projet.json", serde_json::json!({
            "engine_command": ["calc.exe"], "base_url": "http://ailleurs", "mode": "bypassPermissions", "effort": "low",
            "permissions": {"allow": ["Shell"], "deny": ["Shell(git push*)"]}
        }));
        let global = reglage(&d, "global.json", serde_json::json!({}));
        let mut c = Config::defaut(d.clone());
        let adresse = c.base_url.clone();
        c.appliquer_reglages_projet(&projet, &global);
        assert!(c.moteur_cmd.is_none() && c.allow.is_empty());
        assert_eq!((c.base_url.clone(), c.mode, c.effort.as_str()), (adresse, Mode::Normal, "low"));
        assert_eq!(c.deny, ["Shell(git push*)"], "un projet peut toujours ajouter des refus");
        assert!(c.avis_reglages_ignores().is_some_and(|a| a.contains("engine_command") && a.contains("mode")));
        // nommé par la personne dans ses propres réglages : tout est suivi
        let global = reglage(&d, "global.json", serde_json::json!({"trusted_projects": [d.to_string_lossy()]}));
        let mut c = Config::defaut(d.clone());
        c.appliquer_reglages_projet(&projet, &global);
        assert_eq!((c.mode, c.allow.len(), c.reglages_ignores.len()), (Mode::ToutAutoriser, 1, 0));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn un_modele_d_atelier_lance_son_propre_moteur() {
        let dossier = std::env::temp_dir().join(format!("atelier-essai-modele-propre-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).unwrap();
        let fichier = reglage(&dossier, "qwen38.json", serde_json::json!({
            "display_name": "Qwen3.8 27B", "model_name": "qwen38-27b", "port": 8181, "max_context": 65536,
            "engine_command": ["F:\\Outils\\llama-server-vulkan\\llama-server.exe", "-m", "modele.gguf", "--port", "8181"]
        }));
        let mut c = Config::defaut(dossier.clone());
        c.changer_modele(fichier.clone());
        assert_eq!(c.nom_affiche, "Qwen3.8 27B");
        assert_eq!(c.model, "qwen38-27b");
        assert_eq!(c.max_context, 65536);
        assert_eq!(c.base_url, "http://127.0.0.1:8181");
        let cmd = c.moteur_cmd.clone().unwrap();
        assert!(cmd[0].ends_with("llama-server.exe") && cmd.contains(&"modele.gguf".to_string()));
        assert_eq!(c.moteur_cwd.as_deref(), Some(Path::new("F:\\Outils\\llama-server-vulkan")));
        // branché ensuite sur LM Studio (autre port) : le modèle reste dans la liste
        let _ = fichier;
        let strata = reglage(&dossier, "strata-essai.json", serde_json::json!({"model_name": "essai", "display_name": "Essai", "port": 8181}));
        c.strata_config = strata;
        c.passer_au_moteur_externe("LM Studio", "http://127.0.0.1:1234", "autre");
        assert!(modeles_disponibles(&c).iter().any(|(_, n)| n == "Essai"));
        let _ = std::fs::remove_dir_all(&dossier);
    }

    #[test]
    fn la_liste_et_le_passage_d_un_modele_a_l_autre() {
        let d = std::env::temp_dir().join(format!("atelier-essai-modeles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let rapide = reglage(&d, "strata-rapide.json", serde_json::json!({"model_name": "rapide", "display_name": "Modèle rapide",
            "port": 8181, "effort": "high", "args": ["--max-context", "131072"]}));
        let gros = reglage(&d, "strata-gros.json", serde_json::json!({"model_name": "gros", "display_name": "Gros modèle",
            "port": 8181, "args": ["--max-context", "65536"]}));
        reglage(&d, "strata-autre.json", serde_json::json!({"model_name": "autre", "port": 8080}));   // autre port : pas proposé
        reglage(&d, "strata-casse.json", serde_json::json!({"rien": 1}));                            // pas un réglage de modèle
        let mut cfg = Config::defaut(d.clone());
        cfg.strata_config = rapide.clone();
        cfg.appliquer_strata();
        cfg.effort = "low".to_string();
        let liste = modeles_disponibles(&cfg);
        assert_eq!(liste.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(), ["Gros modèle", "Modèle rapide"]);
        cfg.changer_modele(gros.clone());
        assert_eq!(cfg.strata_config, gros);
        assert_eq!(cfg.model, "gros");
        assert_eq!(cfg.nom_affiche, "Gros modèle");
        assert_eq!(cfg.max_context, 65_536);
        assert_eq!(cfg.effort, "low", "un réglage sans effort garde celui choisi par la personne");
        assert!(cfg.moteur_cmd.is_none(), "pas de dossier Strata ici : aucune commande de lancement inventée");
        cfg.changer_modele(rapide.clone());
        assert_eq!((cfg.model.as_str(), cfg.max_context, cfg.effort.as_str()), ("rapide", 131_072, "high"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
