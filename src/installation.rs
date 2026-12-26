//! Ce qu'il faut pour faire des vidéos, installé d'un clic (sous-module de videos.rs) : ComfyUI, dans la version officielle
//! essayée avec Atelier, et un modèle Wan 2.2. Tout vient de chez ses auteurs, reprend après une coupure, et n'est gardé que
//! si son empreinte est la bonne. Rien n'est téléchargé tant que la personne n'a pas cliqué.

use super::*;
use crate::catalogue::{self, Fichier};
use crate::machine::{self, Carte};
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;

/// Les modèles, dans l'état du dépôt où ils ont été essayés.
const SOURCE_MODELES: &str = "https://huggingface.co/Comfy-Org/Wan-2.2/resolve/5df3a4a3ed0628002308022198249dbbbd045d09/split_files";
const SOURCE_COMFYUI: &str = "https://github.com/Comfy-Org/ComfyUI/releases/download/v0.38.0";
/// Le dossier que contiennent les archives de ComfyUI.
const DOSSIER_COMFYUI: &str = "ComfyUI_windows_portable";
/// Là où une archive s'ouvre avant d'être mise en place : ce dossier n'est qu'à Atelier.
const DOSSIER_OUVERTURE: &str = "_atelier";
const GIO: u64 = 1 << 30;
/// La place que prend ComfyUI une fois ouvert, et celle qui reste libre en plus.
const PLACE_COMFYUI: u64 = 8 * GIO;
const MARGE: u64 = 2 * GIO;
/// Windows limite un chemin à 260 caractères et ceux de ComfyUI en prennent 216 : le dossier choisi doit être court.
const CHEMIN_MAX: usize = 38;

/// Un fichier d'un modèle vidéo.
struct Piece {
    /// Son dossier dans « models ».
    genre: &'static str,
    nom: &'static str,
    octets: u64,
    sha256: &'static str,
    /// Les modèles qui s'en servent.
    pour: &'static [&'static str],
    /// Les morceaux de nom qui font reconnaître un fichier équivalent, déjà là.
    signes: &'static [&'static str],
}

/// Les petits d'abord : les plus gros finissent l'installation.
#[rustfmt::skip]
const PIECES: [Piece; 8] = [
    Piece { genre: "vae", nom: "wan_2.1_vae.safetensors", octets: 253_815_318, pour: &[WAN14], signes: &["wan21"],
            sha256: "2fc39d31359a4b0a64f55876d8ff7fa8d780956ae2cb13463b0223e15148976b" },
    Piece { genre: "vae", nom: "wan2.2_vae.safetensors", octets: 1_409_400_960, pour: &[WAN5], signes: &["wan22"],
            sha256: "e40321bd36b9709991dae2530eb4ac303dd168276980d3e9bc4b6e2b75fed156" },
    Piece { genre: "loras", nom: "wan2.2_i2v_lightx2v_4steps_lora_v1_high_noise.safetensors", octets: 1_226_977_424, pour: &[WAN14], signes: &["high"],
            sha256: "d176c808d6fc461999b68e321efcb7501b20b8c3797523ed0df14f7d1deff11e" },
    Piece { genre: "loras", nom: "wan2.2_i2v_lightx2v_4steps_lora_v1_low_noise.safetensors", octets: 1_226_977_424, pour: &[WAN14], signes: &["low"],
            sha256: "024f21de095bc8fad9809ded3e9e49a2e170dcf27075da8145ba7d60d8aab7f9" },
    Piece { genre: "text_encoders", nom: "umt5_xxl_fp8_e4m3fn_scaled.safetensors", octets: 6_735_906_897, pour: &[WAN14, WAN5], signes: &["umt5"],
            sha256: "c3355d30191f1f066b26d93fba017ae9809dce6c627dda5f6a66eaa651204f68" },
    Piece { genre: "diffusion_models", nom: "wan2.2_ti2v_5B_fp16.safetensors", octets: 9_999_658_848, pour: &[WAN5], signes: &["wan22", "5b"],
            sha256: "456f901338bd9eadbded3828b819109a9b68e8a525ca5cf8d0049a69fcfeca1e" },
    Piece { genre: "diffusion_models", nom: "wan2.2_i2v_high_noise_14B_fp8_scaled.safetensors", octets: 14_294_742_832, pour: &[WAN14], signes: &["wan22", "i2v", "high"],
            sha256: "6122e79d55e0f235698d11d657f3b196c5273c830da00b2b013c5a048d5e6a42" },
    Piece { genre: "diffusion_models", nom: "wan2.2_i2v_low_noise_14B_fp8_scaled.safetensors", octets: 14_294_742_832, pour: &[WAN14], signes: &["wan22", "i2v", "low"],
            sha256: "5471a457b6ac404202a5fbe6c11595a3d5641fc766b00f38763f72303fffc21e" },
];

impl Piece {
    /// Vrai si ComfyUI a déjà ce fichier, ou un autre qui fait le même travail.
    fn est_la(&self, connus: &Connus) -> bool {
        match self.genre {
            "loras" => accelerateur(&connus.loras, self.signes[0]).is_some(),
            "vae" => trouver(&connus.vaes, self.signes).is_some(),
            "text_encoders" => du_texte(&connus.textes).is_some(),
            _ => trouver(&connus.modeles, self.signes).is_some(),
        }
    }

    fn fichier(&self) -> Fichier {
        Fichier { nom: self.nom.to_string(), url: format!("{SOURCE_MODELES}/{}/{}", self.genre, self.nom), octets: self.octets, sha256: self.sha256.to_string() }
    }
}

/// ComfyUI à poser : son archive, et ce que sa commande a de particulier pour cette carte.
#[derive(Clone, Debug, PartialEq)]
struct Paquet {
    archive: Fichier,
    options: Vec<String>,
}

/// L'archive officielle qui convient à cette carte graphique, ou ce qui empêche de s'en servir.
fn paquet_pour(carte: Option<&Carte>) -> Result<Paquet, String> {
    let Some(carte) = carte.filter(|c| [machine::NVIDIA, machine::AMD, machine::INTEL].contains(&c.fabricant)) else {
        return Err(t!("Il faut une carte graphique NVIDIA, AMD ou Intel pour faire des vidéos : aucune n'a été trouvée.").to_string());
    };
    let nom = carte.nom.to_uppercase();
    let contient = |morceaux: &[&str]| morceaux.iter().any(|m| nom.contains(m));
    let (sorte, octets, sha256) = match carte.fabricant {
        // les séries d'avant les RTX demandent une version à part
        machine::NVIDIA if contient(&["GTX 7", "GTX 9", "GTX 10", "GT 7", "GT 10", "TITAN X", "TITAN V", "QUADRO K", "QUADRO M", "QUADRO P", "QUADRO G", "TESLA"]) => {
            ("nvidia_cu126", 1_886_111_296, "bd3bd7e3ce0068d8bc58fe46c912c360dd510f9bcfd0c5029d4906e6e6fbc677")
        }
        machine::NVIDIA => ("nvidia", 1_994_326_521, "8f137eac345707fd7e42bcf8e29377415243011ca15522a86aed6c77331fbd56"),
        machine::INTEL => ("intel", 1_427_214_780, "4df593042aced1fb0b8dfdf033918c9e5d093f01c6fbb9c79fe2504350107de0"),
        // elle ne contient les calculs que des Radeon RX 7000 et suivantes
        _ if contient(&["RX 4", "RX 5", "RX 6", "VEGA", "RADEON VII", "PRO W5", "PRO W6", "PRO WX", "R9 ", "R7 "]) => {
            return Err(t!("ComfyUI ne sait pas se servir de cette carte sous Windows ({carte}) : il lui faut une Radeon RX 7000 ou plus récente.", carte = carte.nom));
        }
        _ => ("amd", 1_612_070_856, "f346e5c187b4e1647f0ea01d9978f53de1f259878656128c3296f61a5948fd1f"),
    };
    let nom = format!("{DOSSIER_COMFYUI}_{sorte}.7z");
    // sur une carte AMD, c'est ainsi que les modèles plus gros que sa mémoire passent
    let options = if carte.fabricant == machine::AMD { vec!["--enable-dynamic-vram".to_string()] } else { Vec::new() };
    Ok(Paquet { archive: Fichier { url: format!("{SOURCE_COMFYUI}/{nom}"), nom, octets, sha256: sha256.to_string() }, options })
}

/// Un modèle proposé, et ce qui lui manque ici.
#[derive(Clone, Debug, PartialEq)]
pub struct Choix {
    pub modele: &'static str,
    /// Ses fichiers absents, chacun avec son dossier dans « models ».
    manque: Vec<(&'static str, Fichier)>,
    /// Ce qu'il reste à télécharger, ComfyUI compris, et la place qu'il faut (octets).
    pub reste: u64,
    pub place: u64,
    /// Vrai si une partie est déjà reçue.
    pub commence: bool,
    /// Celui qui va le mieux à cet ordinateur.
    pub conseille: bool,
}

/// Ce qu'Atelier peut installer ici.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposition {
    /// Où tout ira : le dossier « models » du ComfyUI déjà là, sinon celui où le poser.
    pub dossier: PathBuf,
    paquet: Option<Paquet>,
    /// Du plus grand au plus petit.
    pub choix: Vec<Choix>,
    /// Pourquoi cet ordinateur ne convient pas.
    pub refus: Option<String>,
    /// Pourquoi ce dossier ne convient pas.
    pub mauvais_dossier: Option<String>,
    /// Le modèle d'une installation commencée et pas finie.
    pub commencee: Option<String>,
    pub libre: u64,
    /// Un disque dur à plateaux : chaque vidéo y attendrait la lecture du modèle plusieurs minutes.
    pub lent: bool,
}

impl Proposition {
    /// Vrai s'il faut aussi installer ComfyUI.
    pub fn sans_comfyui(&self) -> bool {
        self.paquet.is_some()
    }

    fn portable(&self) -> PathBuf {
        self.dossier.join(DOSSIER_COMFYUI)
    }

    fn models(&self) -> PathBuf {
        if self.sans_comfyui() { self.portable().join("ComfyUI").join("models") } else { self.dossier.clone() }
    }

    /// Ce qui empêche d'installer ce modèle ici ; None si tout va.
    pub fn empechement(&self, choix: &Choix) -> Option<String> {
        self.refus.clone().or_else(|| self.mauvais_dossier.clone()).or_else(|| {
            let trop_peu = self.libre > 0 && self.libre < choix.place;
            trop_peu.then(|| t!("Il faut {besoin} Go libres sur ce disque ; il en reste {ici}.", besoin = catalogue::en_go(choix.place), ici = catalogue::en_go(self.libre)))
        })
    }

    /// Celui que la personne a choisi, maintenant ou à la dernière installation, sinon celui qui va le mieux ici.
    pub fn retenu(&self, voulu: Option<&str>) -> Option<&Choix> {
        let voulu = voulu.or(self.commencee.as_deref());
        self.choix.iter().find(|c| Some(c.modele) == voulu).or_else(|| self.choix.iter().find(|c| c.conseille)).or(self.choix.first())
    }
}

/// Vrai si ComfyUI est entier dans ce dossier.
fn pose(portable: &Path) -> bool {
    portable.join("python_embeded").join("python.exe").is_file() && portable.join("ComfyUI").join("main.py").is_file()
}

fn bon_chemin(d: &Path) -> bool {
    let t = d.to_string_lossy();
    machine::lettre(d).is_some() && t.is_ascii() && t.len() <= CHEMIN_MAX
}

/// Où poser ComfyUI si la personne n'a rien choisi : un disque rapide, celui qui a le plus de place.
fn dossier_par_defaut() -> PathBuf {
    let profil = crate::config::dossier_appli();
    let commun = || PathBuf::from(std::env::var_os("PUBLIC").unwrap_or_else(|| "C:\\Users\\Public".into())).join("Atelier");
    let profil = if bon_chemin(&profil) { profil } else { commun() };
    let meilleur = machine::disques().into_iter().max_by_key(|d| {
        let libre = machine::place_libre(d);
        (libre >= 60 * GIO && !machine::disque_lent(d), libre)
    });
    match meilleur {
        Some(d) if machine::lettre(&d) != machine::lettre(&profil) => d.join("Atelier"),
        _ => profil,
    }
}

/// Le dossier « models » d'un ComfyUI déjà en marche sur cet ordinateur, d'après lui.
fn models_du_serveur(url: &str) -> Option<PathBuf> {
    if !["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|d| url.starts_with(d)) {
        return None;
    }
    let genres = images::json_de(images::http(Duration::from_secs(10)).get(&format!("{url}/experiment/models")).call().ok()?)?;
    let vae = genres.as_array()?.iter().find(|g| g["name"] == "vae")?["folders"].as_array()?;
    vae.iter().filter_map(Value::as_str).find_map(|d| {
        let models = Path::new(d).parent()?;
        ["diffusion_models", "loras", "text_encoders"].iter().all(|g| models.join(g).is_dir()).then(|| models.to_path_buf())
    })
}

/// Ce qu'Atelier peut installer ici. None quand il ne sait pas où ranger un modèle (ComfyUI est réglé, mais pas en marche,
/// ou lancé d'une façon qu'il ne connaît pas) : le guide prend le relais.
pub fn proposer(cfg: &Config) -> Option<Proposition> {
    if !cfg!(windows) {
        return None;
    }
    let url = cfg.adresse_images();
    let (choisi, commencee) = crate::config::installation_video();
    let (dossier, connus, absent) = if let Some(models) = images::dossier_des_modeles(cfg).filter(|_| images::installe(cfg)) {
        (models, Connus::du_disque(cfg)?.0, false)
    } else if images::repond(&url) {
        (models_du_serveur(&url)?, Connus::lire(&url).ok()?, false)
    } else if images::installe(cfg) || cfg.image_url.is_some() {
        return None;
    } else {
        // à côté des modèles de texte si la personne leur a choisi une place, et si ComfyUI y tient
        let des_modeles = || crate::config::dossier_telechargement().filter(|d| bon_chemin(d));
        let dossier = choisi.or_else(des_modeles).unwrap_or_else(dossier_par_defaut);
        let models = dossier.join(DOSSIER_COMFYUI).join("ComfyUI").join("models");
        let ranges = |genre: &str| images::modeles_dans(dossiers_du_genre(genre).iter().map(|g| models.join(g)).collect());
        let connus = Connus { modeles: ranges("diffusion_models"), loras: ranges("loras"), vaes: ranges("vae"), textes: ranges("text_encoders") };
        (dossier, connus, true)
    };
    let p = composer(dossier, &connus, absent, machine::carte_graphique().as_ref(), machine::memoire_vive());
    Some(Proposition { commencee, ..p })
}

/// La proposition, d'après ce que l'ordinateur a déjà et ce qu'il peut.
fn composer(dossier: PathBuf, connus: &Connus, comfyui_absent: bool, carte: Option<&Carte>, memoire_vive: u64) -> Proposition {
    let (mut paquet, mut refus) = (None, None);
    if comfyui_absent {
        match paquet_pour(carte) {
            Ok(p) => paquet = Some(p),
            Err(e) => refus = Some(e),
        }
    }
    // une carte de 8 Go en annonce un peu moins
    if let Some(c) = carte.filter(|c| refus.is_none() && c.memoire < 7 * GIO + GIO / 2) {
        refus = Some(t!("Il faut une carte graphique de {besoin} Go ; celle-ci en a {ici}.", besoin = 8, ici = catalogue::en_go(c.memoire)));
    }
    let portable = dossier.join(DOSSIER_COMFYUI);
    let deja_pose = pose(&portable);
    if comfyui_absent && refus.is_none() && !deja_pose && ouvreur().is_none() {
        refus = Some(t!("Ce Windows ne sait pas ouvrir l'archive de ComfyUI : installez d'abord 7-Zip (gratuit, 7-zip.org), puis revenez ici.").to_string());
    }
    let mauvais_dossier = if comfyui_absent && !bon_chemin(&dossier) {
        Some(t!("ComfyUI veut un dossier au nom court et sans accent, sur un disque de cet ordinateur : choisissez-en un autre, par exemple D:\\Atelier.").to_string())
    } else if comfyui_absent && !deja_pose && portable.exists() {
        Some(t!("Il y a déjà un dossier « {nom} » incomplet à cet endroit : renommez-le, ou choisissez un autre dossier.", nom = DOSSIER_COMFYUI))
    } else {
        None
    };
    let mut p = Proposition { libre: machine::place_libre(&dossier), lent: machine::disque_lent(&dossier), dossier, paquet, choix: Vec::new(), refus, mauvais_dossier, commencee: None };
    let models = p.models();
    let restant = |f: &Fichier, lieu: &Path| f.octets - catalogue::deja_pris(f, lieu);
    let (archive, ouverture) = match &p.paquet {
        Some(q) if !deja_pose => (restant(&q.archive, &p.dossier), PLACE_COMFYUI),
        _ => (0, 0),
    };
    // le grand a été essayé avec 24 Go de carte et 64 Go de mémoire vive : on ne le conseille pas bien en dessous
    let puissant = carte.is_none_or(|c| c.memoire >= 15 * GIO + GIO / 2) && memoire_vive >= 44 * GIO;
    p.choix = [WAN14, WAN5]
        .into_iter()
        .map(|modele| {
            let manque: Vec<_> = PIECES.iter().filter(|x| x.pour.contains(&modele) && !x.est_la(connus)).map(|x| (x.genre, x.fichier())).collect();
            let reste = archive + manque.iter().map(|(genre, f)| restant(f, &models.join(genre))).sum::<u64>();
            let commence = manque.iter().any(|(genre, f)| catalogue::deja_pris(f, &models.join(genre)) > 0) || p.paquet.as_ref().is_some_and(|q| deja_pose || catalogue::deja_pris(&q.archive, &p.dossier) > 0);
            Choix { modele, manque, reste, place: reste + ouverture + MARGE, commence, conseille: (modele == WAN14) == puissant }
        })
        .collect();
    p
}

/// Où en est l'installation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Avance {
    /// Ce qui se passe, en quelques mots.
    pub quoi: String,
    /// Les octets reçus, sur tous ceux à recevoir.
    pub fait: u64,
    pub total: u64,
    /// Octets par seconde ces derniers temps ; 0 : ce n'est pas un téléchargement.
    pub debit: f64,
}

/// Le débit des vingt dernières secondes : compté depuis le début, le temps restant suivrait mal une connexion qui change.
#[derive(Default)]
struct Compteur(VecDeque<(Instant, u64)>);

impl Compteur {
    fn debit(&mut self, fait: u64) -> f64 {
        let ici = Instant::now();
        self.0.push_back((ici, fait));
        while self.0.len() > 2 && ici - self.0[0].0 > Duration::from_secs(20) {
            self.0.pop_front();
        }
        let (debut, alors) = self.0[0];
        let ecoule = (ici - debut).as_secs_f64();
        if ecoule < 1.0 { 0.0 } else { fait.saturating_sub(alors) as f64 / ecoule }
    }
}

/// Installe ComfyUI s'il n'est pas là, puis le modèle. `essayer` : un petit calcul sur la carte, avant de prendre le plus gros.
/// `regler` reçoit la commande de ComfyUI et son dossier dès qu'il est prêt à servir. Ce qui est déjà reçu est gardé d'une fois
/// sur l'autre.
pub fn installer(
    p: &Proposition,
    choix: &Choix,
    arret: &AtomicBool,
    essayer: &dyn Fn(&Path) -> Result<(), String>,
    regler: &mut dyn FnMut(Vec<String>, PathBuf),
    dire: &mut dyn FnMut(Avance),
) -> Result<(), String> {
    // le disque a pu se remplir depuis que la page est ouverte
    let ici = Proposition { libre: machine::place_libre(&p.dossier), ..p.clone() };
    if let Some(raison) = ici.empechement(choix) {
        return Err(raison);
    }
    let agent = crate::api::agent_http(Duration::from_secs(60));
    let portable = p.portable();
    let archive = p.paquet.as_ref().filter(|_| !pose(&portable)).map(|q| &q.archive);
    let total = archive.map_or(0, |a| a.octets) + choix.manque.iter().map(|(_, f)| f.octets).sum::<u64>();
    let mut recu = 0;
    let mut prendre = |f: &Fichier, lieu: &Path, quoi: &str, dire: &mut dyn FnMut(Avance)| {
        let (mut compteur, mut dernier, mut avant) = (Compteur::default(), None::<Instant>, None);
        catalogue::telecharger(&agent, f, lieu, arret, &mut |ici, verification| {
            if verification {
                dire(Avance { quoi: t!("vérification de ce qui est reçu…").to_string(), fait: recu + ici, total, debit: 0.0 });
            } else if avant.replace(ici) == Some(ici) {
                compteur = Compteur::default();
                dire(Avance { quoi: t!("la connexion est tombée, nouvel essai…").to_string(), fait: recu + ici, total, debit: 0.0 });
            } else if dernier.is_none_or(|d| d.elapsed() > Duration::from_millis(400)) {
                dernier = Some(Instant::now());
                dire(Avance { quoi: quoi.to_string(), fait: recu + ici, total, debit: compteur.debit(recu + ici) });
            }
        })?;
        recu += f.octets;
        Ok::<u64, String>(recu)
    };
    // à la reprise, l'avancement part de ce qui est déjà là
    let mut fait = match (archive, choix.manque.first()) {
        (None, Some((genre, f))) => catalogue::deja_pris(f, &p.models().join(genre)),
        _ => 0,
    };
    if let Some(q) = &p.paquet {
        if let Some(a) = archive {
            fait = prendre(a, &p.dossier, t!("téléchargement de ComfyUI"), dire)?;
            ouvrir(&p.dossier.join(&a.nom), &p.dossier, arret, &mut |quoi| dire(Avance { quoi, fait, total, debit: 0.0 }))?;
            // elle a servi : la garder prendrait la place d'un modèle
            let _ = std::fs::remove_file(p.dossier.join(&a.nom));
            catalogue::sans_marque(&p.dossier.join(&a.nom));
        }
        dire(Avance { quoi: t!("essai de la carte graphique…").to_string(), fait, total, debit: 0.0 });
        essayer(&portable)?;
        let (commande, dossier) = commande(&portable, &q.options);
        regler(commande, dossier);
    }
    for (i, (genre, f)) in choix.manque.iter().enumerate() {
        if arret.load(Ordering::Relaxed) {
            return Err(catalogue::arrete());
        }
        let quoi = t!("téléchargement du modèle · fichier {n} sur {total}", n = i + 1, total = choix.manque.len());
        fait = prendre(f, &p.models().join(genre), &quoi, dire)?;
        // il est en place, donc vérifié : la marque n'a pas à encombrer les dossiers de ComfyUI
        catalogue::sans_marque(&p.models().join(genre).join(&f.nom));
    }
    dire(Avance { quoi: String::new(), fait, total, debit: 0.0 });
    Ok(())
}

fn sans_fenetre(programme: &Path) -> Command {
    let mut c = Command::new(programme);
    crate::moteur::sans_fenetre(&mut c);
    c.stdin(Stdio::null());
    c
}

/// Fait travailler un programme et rend ce qu'il a écrit, avec vrai s'il a réussi. Il est arrêté quand la personne le demande,
/// quand Atelier se ferme, ou au bout de `limite`.
fn executer(mut c: Command, arret: &AtomicBool, limite: Duration, dire: &mut dyn FnMut(Duration)) -> Result<(bool, String), String> {
    let mut enfant = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let _groupe = crate::moteur::job::Job::pour(&enfant);
    let tubes: [Option<Box<dyn Read + Send>>; 2] = [enfant.stdout.take().map(|t| Box::new(t) as _), enfant.stderr.take().map(|t| Box::new(t) as _)];
    let lectures = tubes.map(|tube| {
        std::thread::spawn(move || {
            let mut ecrit = Vec::new();
            let _ = tube.map(|mut t| t.read_to_end(&mut ecrit));
            String::from_utf8_lossy(&ecrit).to_string()
        })
    });
    let debut = Instant::now();
    let reussi = loop {
        if let Some(code) = enfant.try_wait().map_err(|e| e.to_string())? {
            break code.success();
        }
        let demande = arret.load(Ordering::Relaxed);
        if demande || debut.elapsed() > limite {
            let _ = enfant.kill();
            let _ = enfant.wait();
            return Err(if demande { catalogue::arrete() } else { t!("rien ne vient").to_string() });
        }
        dire(debut.elapsed());
        std::thread::sleep(Duration::from_millis(250));
    };
    Ok((reussi, lectures.map(|l| l.join().unwrap_or_default()).join("\n")))
}

fn derniere_ligne(texte: &str) -> String {
    texte.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("?").chars().take(200).collect()
}

/// Ce qui sait ouvrir une archive 7z ici : le « tar » de Windows 11 (vrai), sinon 7-Zip s'il est installé (faux).
fn ouvreur() -> Option<(PathBuf, bool)> {
    let tar = PathBuf::from(std::env::var_os("SystemRoot")?).join("System32").join("tar.exe");
    let version = sans_fenetre(&tar).arg("--version").output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    if version.contains("liblzma") {
        return Some((tar, true));
    }
    let programmes = ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os);
    programmes.map(|d| PathBuf::from(d).join("7-Zip").join("7z.exe")).find(|p| p.is_file()).map(|p| (p, false))
}

/// Ouvre l'archive de ComfyUI dans `dossier`. Elle s'ouvre à côté, puis se met en place d'un coup : une coupure ne laisse pas un
/// ComfyUI à moitié là.
fn ouvrir(archive: &Path, dossier: &Path, arret: &AtomicBool, dire: &mut dyn FnMut(String)) -> Result<(), String> {
    let rate = |e: String| t!("ComfyUI n'a pas pu être installé : {e}", e = e);
    let cote = dossier.join(DOSSIER_OUVERTURE);
    // seul ce qu'une ouverture coupée a laissé s'efface : un dossier où il y aurait autre chose reste en place
    let nettoyer = || {
        let _ = std::fs::remove_dir_all(cote.join(DOSSIER_COMFYUI));
        let _ = std::fs::remove_dir(&cote);
    };
    nettoyer();
    std::fs::create_dir_all(&cote).map_err(|e| rate(e.to_string()))?;
    let (outil, tar) = ouvreur().ok_or_else(|| rate("7-Zip".to_string()))?;
    let mut c = sans_fenetre(&outil);
    if tar {
        c.arg("-xf").arg(archive).arg("-C").arg(&cote);
    } else {
        c.args(["x", "-y", "-bd"]).arg(format!("-o{}", cote.display())).arg(archive);
    }
    let fini = executer(c, arret, Duration::from_secs(3600), &mut |depuis| dire(t!("installation de ComfyUI, une à cinq minutes · {duree}", duree = crate::tools::duree(depuis.as_secs()))));
    let erreur = match fini {
        Ok((true, _)) if pose(&cote.join(DOSSIER_COMFYUI)) => None,
        Ok((_, ecrit)) => Some(rate(derniere_ligne(&ecrit))),
        Err(e) => Some(if arret.load(Ordering::Relaxed) { e } else { rate(e) }),
    };
    if let Some(e) = erreur {
        nettoyer();
        return Err(e);
    }
    // l'antivirus regarde parfois encore les fichiers qui viennent d'être écrits : Windows refuse alors de déplacer leur dossier
    let limite = Instant::now() + Duration::from_secs(60);
    loop {
        match std::fs::rename(cote.join(DOSSIER_COMFYUI), dossier.join(DOSSIER_COMFYUI)) {
            Ok(()) => break,
            Err(e) if Instant::now() > limite => return Err(rate(e.to_string())),
            Err(_) => std::thread::sleep(Duration::from_millis(500)),
        }
    }
    nettoyer();
    Ok(())
}

/// Un petit calcul sur la carte graphique, avec le ComfyUI qui vient d'être posé : mieux vaut savoir qu'elle ne convient pas
/// avant de télécharger le modèle. Seule une erreur compte : une carte qu'un autre programme occupe (un jeu, un modèle de
/// texte) peut manquer de mémoire ou se tromper un instant, et convenir très bien.
pub fn essayer_la_carte(portable: &Path, arret: &AtomicBool) -> Result<(), String> {
    const CALCUL: &str = "import torch
d = 'cuda' if torch.cuda.is_available() else 'xpu' if hasattr(torch, 'xpu') and torch.xpu.is_available() else None
try:
    a = torch.ones(64, 64, device=d)
    float((a @ a).sum())
    print('carte', 'bonne' if d else 'absente')
except Exception as e:
    print('carte', 'bonne' if 'out of memory' in str(e).lower() else e)";
    let mut c = sans_fenetre(&portable.join("python_embeded").join("python.exe"));
    c.args(["-s", "-c", CALCUL]);
    let ecrit = match executer(c, arret, Duration::from_secs(300), &mut |_| {}) {
        Ok((_, ecrit)) => match ecrit.lines().find_map(|l| l.strip_prefix("carte ")) {
            Some("bonne") => return Ok(()),
            Some("absente") => t!("il ne la voit pas").to_string(),
            Some(e) => derniere_ligne(e),
            None => derniere_ligne(&ecrit),
        },
        Err(e) if arret.load(Ordering::Relaxed) => return Err(e),
        Err(e) => e,
    };
    Err(t!("ComfyUI est installé, mais il n'arrive pas à se servir de la carte graphique ({e}). Mettez à jour son pilote, redémarrez l'ordinateur, puis recommencez : ce qui est déjà reçu est gardé.", e = ecrit.trim()))
}

/// La commande qui lance un ComfyUI portable, et le dossier d'où elle part.
fn commande(portable: &Path, options: &[String]) -> (Vec<String>, PathBuf) {
    let python = portable.join("python_embeded").join("python.exe").to_string_lossy().to_string();
    let mut c: Vec<String> = [python.as_str(), "-s", "ComfyUI\\main.py", "--windows-standalone-build", "--disable-auto-launch"].map(String::from).into();
    c.extend(options.iter().cloned());
    c.extend(["--listen", "127.0.0.1", "--port", "8188"].map(String::from));
    (c, portable.to_path_buf())
}

/// Un ComfyUI que la personne a déjà : la commande qui le lance et son dossier, si sa forme est connue (version portable, ou
/// installation à la main avec son environnement Python). Elle peut montrer son dossier, ou celui qui le contient.
pub fn reconnaitre(choix: &Path) -> Option<(Vec<String>, PathBuf)> {
    let lieux = [choix.to_path_buf(), choix.join("ComfyUI"), choix.join(DOSSIER_COMFYUI).join("ComfyUI")];
    let comfy = lieux.into_iter().find(|d| d.join("main.py").is_file() && d.join("models").is_dir())?;
    let racine = comfy.parent()?.to_path_buf();
    if pose(&racine) && comfy.file_name().is_some_and(|n| n == "ComfyUI") {
        let options = racine.join("run_amd_gpu_enable_dynamic_vram.bat").is_file().then(|| "--enable-dynamic-vram".to_string());
        return Some(commande(&racine, options.as_slice()));
    }
    let python = [&comfy, &racine].into_iter().flat_map(|d| [d.join("venv"), d.join(".venv")]).map(|d| d.join("Scripts").join("python.exe")).find(|p| p.is_file())?;
    let c = [python.to_string_lossy().as_ref(), "main.py", "--disable-auto-launch", "--listen", "127.0.0.1", "--port", "8188"].map(String::from);
    Some((c.into(), comfy))
}

#[cfg(test)]
#[path = "essais_installation.rs"]
pub(crate) mod essais;
