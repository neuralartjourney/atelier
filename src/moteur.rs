//! Le moteur du modèle : l'appli le lance elle-même à l'ouverture s'il ne tourne pas, et l'arrête à la fermeture.
//! S'il tourne déjà, elle s'y branche et n'y touche pas.

use crate::api;
use crate::config::Config;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Temps laissé au moteur pour s'arrêter de lui-même avant de le forcer.
pub const ARRET_DOUX_S: u64 = 12;
const LIGNES_GARDEES: usize = 30;

pub type SurLigne = Arc<dyn Fn(String) + Send + Sync>;

#[cfg(windows)]
pub(crate) mod job {
    //! Un « job » Windows : quand l'appli se ferme, même brutalement, Windows arrête tout ce qu'il contient.
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    pub struct Job(HANDLE);
    unsafe impl Send for Job {}

    impl Job {
        pub fn pour(enfant: &std::process::Child) -> Option<Job> {
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let taille = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
                let ok = SetInformationJobObject(h, JobObjectExtendedLimitInformation, &info as *const _ as *const _, taille) != 0
                    && AssignProcessToJobObject(h, enfant.as_raw_handle() as HANDLE) != 0;
                if !ok {
                    CloseHandle(h);
                    return None;
                }
                Some(Job(h))
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(not(windows))]
pub(crate) mod job {
    pub struct Job;
    impl Job {
        pub fn pour(_: &std::process::Child) -> Option<Job> {
            None
        }
    }
}

pub struct Moteur {
    enfant: Child,
    /// Tant que ce tube est ouvert, le moteur sait que l'appli est là ; le fermer lui demande de s'arrêter proprement.
    tube: Option<ChildStdin>,
    job: Option<job::Job>,
    pub debut: Instant,
    pub dernieres: Arc<Mutex<VecDeque<String>>>,
    /// La ligne que le programme est en train d'écrire : une barre d'avancement s'y réécrit sur place.
    barre: Arc<Mutex<String>>,
}

pub enum Depart {
    /// Un moteur tourne déjà et il est prêt : on s'y branche.
    DejaPret,
    /// Un moteur est déjà en train de démarrer : on l'attend.
    DejaEnCours,
    /// L'appli vient de lancer le moteur.
    Lance(Moteur),
    /// La carte graphique est prise par un jeu ou un autre programme.
    Bloque(String),
    Impossible(String),
}

/// Lance une petite commande de Windows et rend ce qu'elle écrit. None si elle ne finit pas à temps : elle est alors
/// arrêtée, pour qu'un Windows lent ne fige pas Atelier.
fn sortie_bornee(mut c: Command, delai: Duration) -> Option<String> {
    let mut enfant = c.stdout(Stdio::piped()).spawn().ok()?;
    let mut tube = enfant.stdout.take()?;
    let lecture = std::thread::spawn(move || {
        let mut t = Vec::new();
        let _ = tube.read_to_end(&mut t);
        t
    });
    let debut = Instant::now();
    loop {
        match enfant.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if debut.elapsed() < delai => std::thread::sleep(Duration::from_millis(40)),
            _ => {
                let _ = enfant.kill();
                let _ = enfant.wait();
                return None;
            }
        }
    }
    lecture.join().ok().map(|t| String::from_utf8_lossy(&t).into_owned())
}

/// Le premier programme de la liste « occupants » qui tourne en ce moment.
pub fn occupant(cfg: &Config) -> Option<String> {
    if cfg.occupants.is_empty() || !cfg!(windows) {
        return None;
    }
    let mut c = Command::new("tasklist");
    c.args(["/FO", "CSV", "/NH"]).stdin(Stdio::null()).stderr(Stdio::null());
    sans_fenetre(&mut c);
    let texte = sortie_bornee(c, Duration::from_secs(10))?.to_lowercase();
    for ligne in texte.lines() {
        let nom = ligne.trim_start_matches('"').split('"').next().unwrap_or("");
        let nom = nom.trim_end_matches(".exe");
        if let Some(o) = cfg.occupants.iter().find(|o| !o.is_empty() && nom.starts_with(&o.to_lowercase())) {
            let _ = o;
            return Some(nom.to_string());
        }
    }
    None
}

/// Vrai si le serveur de Strata est déjà en train de démarrer sur ce port (lancé par Strata ou par une autre fenêtre).
fn serveur_en_demarrage(port: &str) -> bool {
    if !cfg!(windows) || port.is_empty() {
        return false;
    }
    let mut c = Command::new("powershell");
    // quel que soit le nom du programme (strata-host.exe, python.exe de Strata Terminal...) : c'est « server.py » qui compte
    c.args(["-NoProfile", "-Command", "(Get-CimInstance Win32_Process -Filter \"CommandLine like '%server.py%'\").CommandLine"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    sans_fenetre(&mut c);
    let Some(sortie) = sortie_bornee(c, Duration::from_secs(15)) else { return false };
    sortie
        .lines()
        .any(|l| l.contains("server.py") && l.contains(&format!("--port {port}")))
}

pub fn sans_fenetre(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = c;
}

/// Suit ce qu'un programme écrit, ligne par ligne. Une barre d'avancement revient au début de sa ligne pour se réécrire :
/// `barre` garde son état du moment, et seul le dernier va au journal.
fn suivre<R: Read + Send + 'static>(tube: R, dernieres: Arc<Mutex<VecDeque<String>>>, barre: Arc<Mutex<String>>, journal: Option<Arc<Mutex<std::fs::File>>>, sur: SurLigne) {
    let finir = move |ligne: &[u8]| {
        let ligne = String::from_utf8_lossy(ligne).trim_end().to_string();
        if ligne.trim().is_empty() {
            return;
        }
        if let Some(j) = &journal {
            let _ = writeln!(j.lock().unwrap(), "{ligne}");
        }
        {
            let mut d = dernieres.lock().unwrap();
            if d.len() >= LIGNES_GARDEES {
                d.pop_front();
            }
            d.push_back(ligne.clone());
        }
        sur(ligne);
    };
    std::thread::spawn(move || {
        let mut lecteur = BufReader::new(tube);
        let (mut tampon, mut retour) = (Vec::new(), false);
        loop {
            let lu = match lecteur.fill_buf() {
                Ok(o) if !o.is_empty() => o.to_vec(),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                _ => break,
            };
            lecteur.consume(lu.len());
            for o in lu {
                // « \r\n » finit une ligne ; « \r » suivi d'autre chose la recommence
                if retour && o != b'\n' {
                    tampon.clear();
                }
                retour = o == b'\r';
                match o {
                    b'\n' => {
                        finir(&tampon);
                        tampon.clear();
                    }
                    b'\r' => {}
                    _ => tampon.push(o),
                }
            }
            *barre.lock().unwrap() = String::from_utf8_lossy(&tampon).trim().to_string();
        }
        finir(&tampon);
    });
}

/// Nom de la variable par laquelle le serveur de Strata reçoit la clé de celui qui le lance (serve/server.py).
const VARIABLE_CLE: &str = "STRATA_OWNER_ATTEST_KEY";

/// Une clé neuve : 32 octets tirés au hasard, écrits en 64 chiffres hexadécimaux.
/// Le serveur de Strata la réclame dès qu'il est lancé avec « --owner-fd » (sinon il s'arrête avec
/// « owned server needs a private launch attestation key »). C'est celui qui lance le serveur qui la choisit :
/// elle ne vaut que pour ce lancement et n'est écrite nulle part.
fn cle_de_lancement() -> Option<String> {
    let mut octets = [0u8; 32];
    hasard(&mut octets).then(|| octets.iter().map(|o| format!("{o:02x}")).collect())
}

#[cfg(windows)]
fn hasard(tampon: &mut [u8]) -> bool {
    // Le générateur de hasard de Windows (« RtlGenRandom », rangé dans advapi32 sous le nom SystemFunction036).
    #[link(name = "advapi32")]
    extern "system" {
        #[link_name = "SystemFunction036"]
        fn rtl_gen_random(tampon: *mut u8, taille: u32) -> u8;
    }
    unsafe { rtl_gen_random(tampon.as_mut_ptr(), tampon.len() as u32) != 0 }
}

#[cfg(not(windows))]
fn hasard(tampon: &mut [u8]) -> bool {
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(tampon)).is_ok()
}

fn lancer(cfg: &Config, cmd: &[String], avec_garde: bool, sur: &SurLigne) -> std::io::Result<Moteur> {
    lancer_programme(cmd, cfg.moteur_cwd.as_deref(), "moteur.log", avec_garde, sur)
}

/// Lance un serveur local sans fenêtre, dans un « job » Windows (il s'arrête avec Atelier), et garde ses dernières
/// lignes. Sert au moteur du modèle et au moteur d'images.
pub fn lancer_programme(cmd: &[String], dossier_de_travail: Option<&std::path::Path>, nom_du_journal: &str, avec_garde: bool, sur: &SurLigne) -> std::io::Result<Moteur> {
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..]);
    // Sans clé (le hasard de l'ordinateur a refusé), le moteur est lancé sans surveillance par tube.
    if let Some(cle) = avec_garde.then(cle_de_lancement).flatten() {
        // Le serveur de Strata surveille ce tube : s'il se ferme (appli fermée ou plantée), il s'arrête proprement.
        // Dans ce mode il réclame la clé de lancement.
        c.args(["--owner-fd", "0"]).stdin(Stdio::piped()).env(VARIABLE_CLE, cle);
    } else {
        c.stdin(Stdio::null());
    }
    c.stdout(Stdio::piped()).stderr(Stdio::piped()).env("PYTHONUNBUFFERED", "1").env("PYTHONIOENCODING", "utf-8");
    if let Some(d) = dossier_de_travail.filter(|d| d.is_dir()) {
        c.current_dir(d);
    }
    sans_fenetre(&mut c);
    let mut enfant = c.spawn()?;
    let job = job::Job::pour(&enfant);
    let dernieres = Arc::new(Mutex::new(VecDeque::new()));
    let barre = Arc::new(Mutex::new(String::new()));
    let dossier = crate::config::dossier_appli();
    let journal = std::fs::create_dir_all(&dossier)
        .and_then(|_| std::fs::File::create(dossier.join(nom_du_journal)))
        .ok()
        .map(|f| Arc::new(Mutex::new(f)));
    if let Some(s) = enfant.stdout.take() {
        // les barres d'avancement s'écrivent sur la sortie d'erreur : celle-ci n'a pas à les effacer
        suivre(s, dernieres.clone(), Default::default(), journal.clone(), sur.clone());
    }
    if let Some(s) = enfant.stderr.take() {
        suivre(s, dernieres.clone(), barre.clone(), journal, sur.clone());
    }
    let tube = enfant.stdin.take();
    Ok(Moteur { enfant, tube, job, debut: Instant::now(), dernieres, barre })
}

/// Le serveur de Strata qu'Atelier lance lui-même n'écoute que sur cet ordinateur (« --host 127.0.0.1 », même si le
/// réglage de Strata dit 0.0.0.0) et reçoit la clé qu'Atelier enverra. Sans clé connue : « --api-key none », qui
/// coupe aussi celle du réglage et de STRATA_API_KEY (sans risque, le serveur n'étant joignable que d'ici). Ce que la
/// commande donne déjà (réglage « engine_command ») est laissé tel quel.
pub fn arguments_du_serveur(cfg: &Config, cmd: &[String]) -> Vec<String> {
    let mut c = cmd.to_vec();
    let a = |nom: &str| cmd.iter().any(|x| x == nom || x.starts_with(&format!("{nom}=")));
    if !a("--host") {
        c.extend(["--host".to_string(), "127.0.0.1".to_string()]);
    }
    if !a("--api-key") && !a("--no-api-key") {
        match cfg.cle_api() {
            Some(cle) => c.extend(["--api-key".to_string(), cle]),
            // avec des clés à limites (« api_keys »), Strata refuse « none » : cle_api() en a alors pris une
            None => c.extend(["--api-key".to_string(), "none".to_string()]),
        }
    }
    c
}

/// Regarde si un moteur tourne ; sinon le lance. Ne bloque que quelques secondes : le chargement du modèle se suit ensuite.
pub fn preparer(cfg: &Config, sur: SurLigne) -> Depart {
    if let Some(s) = api::sante(&cfg.base_url, Duration::from_millis(1500)) {
        return if s.charge { Depart::DejaPret } else { Depart::DejaEnCours };
    }
    let Some(cmd) = cfg.moteur_cmd.as_ref().filter(|c| !c.is_empty()) else {
        if cfg.strata_config.as_os_str().is_empty() {
            return Depart::Impossible(
                t!("Aucun moteur n'est réglé. Indiquez « strata_config » (le réglage de Strata) ou « engine_command » dans les réglages, ou lancez votre serveur vous-même.").to_string(),
            );
        }
        return Depart::Impossible(t!(
            "Le moteur n'a pas été trouvé (réglage de Strata lu : {reglage}). Lancez Strata vous-même, ou indiquez « engine_command » dans les réglages.",
            reglage = cfg.strata_config.display()
        ));
    };
    if let Some(nom) = occupant(cfg) {
        return Depart::Bloque(t!(
            "« {nom} » est ouvert et utilise la carte graphique : le moteur n'a pas été lancé. Fermez-le, puis tapez /demarrer.",
            nom = nom
        ));
    }
    let port = cfg.base_url.rsplit(':').next().unwrap_or("").trim_end_matches('/').to_string();
    if serveur_en_demarrage(&port) {
        return Depart::DejaEnCours;
    }
    let de_strata = cmd.iter().any(|a| a.ends_with("server.py"));
    let complete = if de_strata { arguments_du_serveur(cfg, cmd) } else { cmd.clone() };
    let cmd = &complete;
    let mut moteur = match lancer(cfg, cmd, de_strata, &sur) {
        Ok(m) => m,
        Err(e) => return Depart::Impossible(t!("Le moteur n'a pas pu être lancé ({commande}) : {e}", e = e, commande = cmd[0])),
    };
    if de_strata {
        // Si cette version de Strata ne connaît pas la surveillance par tube, elle refuse de démarrer
        // dans les premières secondes : on relance alors sans elle (Windows arrêtera quand même le moteur à la fermeture).
        let limite = Instant::now() + Duration::from_secs(6);
        while Instant::now() < limite {
            if moteur.termine().is_some() {
                let refus = moteur.dernieres.lock().unwrap().iter().any(|l| l.contains("owner-fd") || l.contains("unrecognized arguments") || l.contains("attestation"));
                if refus {
                    return match lancer(cfg, cmd, false, &sur) {
                        Ok(m) => Depart::Lance(m),
                        Err(e) => Depart::Impossible(t!("Le moteur n'a pas pu être lancé : {e}", e = e)),
                    };
                }
                break;
            }
            if api::sante(&cfg.base_url, Duration::from_millis(400)).is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Depart::Lance(moteur)
}

impl Moteur {
    /// Le code de sortie si le moteur s'est arrêté.
    pub fn termine(&mut self) -> Option<i32> {
        match self.enfant.try_wait() {
            Ok(Some(etat)) => Some(etat.code().unwrap_or(-1)),
            _ => None,
        }
    }

    pub fn fin_du_journal(&self, n: usize) -> String {
        let d = self.dernieres.lock().unwrap();
        d.iter().skip(d.len().saturating_sub(n)).cloned().collect::<Vec<_>>().join("\n")
    }

    /// La dernière barre d'avancement écrite (« 25%|██▌ | 1/4 [00:50<02:30, 50.1s/it] ») : étapes faites, étapes en tout.
    pub fn avancement(&self) -> Option<(u32, u32)> {
        let lire = |ligne: &str| {
            let (avant, _) = ligne.split_once(" [")?;
            let (fait, total) = avant.rsplit(['|', ' ']).next()?.split_once('/')?;
            Some((fait.parse().ok()?, total.parse().ok()?))
        };
        let en_cours = lire(&self.barre.lock().unwrap());
        en_cours.or_else(|| self.dernieres.lock().unwrap().iter().rev().find_map(|l| lire(l)))
    }

    /// Arrête le moteur : d'abord en le lui demandant, puis de force s'il traîne.
    pub fn arreter(&mut self) {
        if self.tube.take().is_some() {
            let limite = Instant::now() + Duration::from_secs(ARRET_DOUX_S);
            while Instant::now() < limite && self.termine().is_none() {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        self.job.take();
        let _ = self.enfant.kill();
        let _ = self.enfant.wait();
    }
}

impl Drop for Moteur {
    fn drop(&mut self) {
        if self.termine().is_none() {
            self.arreter();
        }
    }
}

/// Pour le mode sans écran : lance le moteur si besoin et attend qu'il soit prêt.
pub fn assurer(cfg: &Config, sur: SurLigne) -> (Option<Moteur>, Option<String>) {
    let mut moteur = match preparer(cfg, sur) {
        Depart::DejaPret => return (None, None),
        Depart::DejaEnCours => None,
        Depart::Lance(m) => Some(m),
        Depart::Bloque(t) | Depart::Impossible(t) => return (None, Some(t)),
    };
    let limite = Instant::now() + Duration::from_secs(crate::config::DELAI_MOTEUR_S);
    loop {
        if api::sante(&cfg.base_url, Duration::from_millis(1500)).is_some_and(|s| s.charge) {
            return (moteur, None);
        }
        if let Some(m) = &mut moteur {
            if let Some(code) = m.termine() {
                let fin = m.fin_du_journal(8);
                return (None, Some(t!("Le moteur s'est arrêté pendant le chargement (code {code}).\n{fin}", code = code, fin = fin)));
            }
        }
        if Instant::now() > limite {
            return (moteur, Some(t!("Le moteur n'est pas prêt après dix minutes.").to_string()));
        }
        std::thread::sleep(Duration::from_millis(700));
    }
}

#[cfg(test)]
mod essais {
    use super::cle_de_lancement;

    #[test]
    fn la_cle_de_lancement_a_la_forme_que_strata_attend() {
        // Strata exige exactement 64 chiffres hexadécimaux en minuscules (serve/server.py).
        let cle = cle_de_lancement().expect("le hasard de l'ordinateur doit répondre");
        assert_eq!(cle.len(), 64);
        assert!(cle.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)), "clé : {cle}");
        assert_ne!(cle, cle_de_lancement().unwrap(), "chaque lancement doit avoir sa propre clé");
    }

    /// Les barres que ComfyUI réécrit sur la même ligne, jouées par un petit programme.
    #[test]
    #[cfg(windows)]
    fn une_barre_reecrite_sur_place_donne_l_avancement() {
        use super::{lancer_programme, Arc, Duration, Instant, SurLigne};
        let muet: SurLigne = Arc::new(|_| {});
        let barre = |fait: u32| format!("$e.Write([char]13 + ' {}%|##   | {fait}/4 [00:50<02:30, 50.1s/it]');", fait * 25);
        let jouer = |fin: String| {
            let joue = format!("$e = [Console]::Error; $e.WriteLine('Loading 1/9'); {} {} {fin} Start-Sleep 30", barre(0), barre(1));
            let commande = ["powershell", "-NoProfile", "-Command", &joue].map(String::from);
            lancer_programme(&commande, None, "faux-moteur.log", false, &muet).unwrap()
        };
        for (fin, attendu) in [(String::new(), (1, 4)), (format!("{} $e.WriteLine(); $e.WriteLine('Prompt executed');", barre(4)), (4, 4))] {
            let mut m = jouer(fin);
            let limite = Instant::now() + Duration::from_secs(20);
            while m.avancement() != Some(attendu) {
                assert!(Instant::now() < limite, "lu : {:?}, voulu : {attendu:?}", m.avancement());
                std::thread::sleep(Duration::from_millis(20));
            }
            m.arreter();
        }
    }

    #[test]
    fn le_serveur_lance_par_atelier_reste_local_et_recoit_sa_cle() {
        use super::arguments_du_serveur;
        use crate::config::Config;
        let base: Vec<String> = ["python.exe", "serve\\server.py", "--port", "8181"].iter().map(|s| s.to_string()).collect();
        let mut cfg = Config::defaut(std::path::PathBuf::from("."));
        cfg.api_key = Some("none".to_string());
        let sans = arguments_du_serveur(&cfg, &base);
        assert_eq!(&sans[4..], ["--host", "127.0.0.1", "--api-key", "none"]);
        cfg.api_key = Some("ma-cle".to_string());
        assert_eq!(&arguments_du_serveur(&cfg, &base)[6..], ["--api-key", "ma-cle"]);
        // ce que la commande donne déjà (réglage « engine_command ») n'est pas doublé
        let deja: Vec<String> = base.iter().cloned().chain(["--host", "0.0.0.0", "--api-key", "x"].iter().map(|s| s.to_string())).collect();
        assert_eq!(arguments_du_serveur(&cfg, &deja), deja);
    }
}
