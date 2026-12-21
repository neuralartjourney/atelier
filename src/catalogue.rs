//! Les modèles à télécharger : une liste publiée dans le dépôt du projet, lue sur demande. Choisir un modèle de
//! cette liste le télécharge chez son auteur (reprise après coupure, empreinte SHA-256 vérifiée), puis le fait
//! préparer par Strata, qui écrit son réglage : il apparaît alors parmi les modèles installés.
//! Rien n'est demandé au réseau tant que la personne n'a pas cliqué.

use serde_json::Value;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// La liste, dans le dépôt du projet (branche principale).
const DEPOT: &str = env!("CARGO_PKG_REPOSITORY");
/// Les fichiers des modèles ne viennent que de là.
const SOURCE_PERMISE: &str = "https://huggingface.co/";
/// La place gardée libre sur le disque en plus du modèle.
const MARGE: u64 = 2 << 30;
const GO: f64 = 1_073_741_824.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Fichier {
    pub nom: String,
    pub url: String,
    pub octets: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Modele {
    pub id: String,
    pub nom: String,
    pub note: String,
    /// La mémoire de carte graphique et la mémoire vive qu'il faut, en Go (0 : inconnu).
    pub vram_go: u64,
    pub ram_go: u64,
    /// La version de Strata qu'il faut (pour le message), et un fichier de Strata qui prouve qu'elle est là.
    pub strata_min: String,
    pub exige: String,
    pub dossier: String,
    pub fichiers: Vec<Fichier>,
    /// Les options données à l'installation de Strata ; « {dossier} » y est remplacé par le dossier du modèle.
    pub installation: Vec<String>,
    /// Le réglage que Strata écrit, et le nom à y mettre.
    pub reglage: String,
    pub nom_affiche: String,
}

impl Modele {
    pub fn octets(&self) -> u64 {
        self.fichiers.iter().map(|f| f.octets).sum()
    }
}

/// Ce que la machine offre : mémoire de la carte graphique, mémoire vive, place libre (en octets ; 0 : inconnu).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Machine {
    pub vram: u64,
    pub ram: u64,
    pub libre: u64,
}

/// Où en est la liste, vue de la fenêtre.
#[derive(Default)]
pub struct Suivi {
    pub lecture: bool,
    pub lue: bool,
    pub modeles: Vec<Modele>,
    pub machine: Machine,
    /// Le modèle en cours d'installation (son nom).
    pub travail: Option<String>,
    /// L'avancement, ou le dernier message.
    pub ligne: String,
    pub erreur: bool,
    pub arret: Arc<AtomicBool>,
}

fn nom_simple(s: &str) -> bool {
    !s.is_empty() && s.len() <= 120 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) && !s.starts_with('.')
}

/// Un nom de fichier du modèle : un nom simple, ou « dossier/nom ».
fn nom_de_fichier(s: &str) -> bool {
    let parts: Vec<&str> = s.split('/').collect();
    parts.len() <= 2 && parts.iter().all(|p| nom_simple(p))
}

fn texte(v: &Value, cle: &str) -> String {
    v.get(cle).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

/// Lit une liste de modèles. Une entrée mal formée est écartée : elle ne doit rien pouvoir faire télécharger
/// d'ailleurs que de la source permise, ni écrire hors du dossier du modèle.
pub fn lire_liste(source: &str) -> Vec<Modele> {
    let Ok(v) = serde_json::from_str::<Value>(source) else { return Vec::new() };
    let Some(liste) = v.get("modeles").and_then(Value::as_array) else { return Vec::new() };
    liste
        .iter()
        .filter_map(|m| {
            let fichiers: Vec<Fichier> = m
                .get("fichiers")?
                .as_array()?
                .iter()
                .map(|f| {
                    let fichier = Fichier { nom: texte(f, "nom"), url: texte(f, "url"), octets: f.get("octets")?.as_u64()?, sha256: texte(f, "sha256").to_lowercase() };
                    let bon = nom_de_fichier(&fichier.nom)
                        && fichier.url.starts_with(SOURCE_PERMISE)
                        && !fichier.url.contains(['"', ' ', '\\'])
                        && fichier.octets > 0
                        && fichier.sha256.len() == 64
                        && fichier.sha256.chars().all(|c| c.is_ascii_hexdigit());
                    bon.then_some(fichier)
                })
                .collect::<Option<Vec<_>>>()?;
            let installation: Vec<String> = m.get("installation")?.as_array()?.iter().map(|a| a.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?;
            let modele = Modele {
                id: texte(m, "id"),
                nom: texte(m, "nom"),
                note: texte(m, "note"),
                vram_go: m.get("vram_go").and_then(Value::as_u64).unwrap_or(0),
                ram_go: m.get("ram_go").and_then(Value::as_u64).unwrap_or(0),
                strata_min: texte(m, "strata_min"),
                exige: texte(m, "exige"),
                dossier: texte(m, "dossier"),
                fichiers,
                installation,
                reglage: texte(m, "reglage"),
                nom_affiche: texte(m, "nom_affiche"),
            };
            let bon = nom_simple(&modele.id)
                && !modele.nom.is_empty()
                && nom_simple(&modele.dossier)
                && nom_simple(&modele.reglage)
                && modele.reglage.starts_with("strata-")
                && modele.reglage.ends_with(".json")
                && !modele.fichiers.is_empty()
                && !modele.installation.is_empty()
                && (modele.exige.is_empty() || modele.exige.split('/').all(nom_simple));
            bon.then_some(modele)
        })
        .collect()
}

fn adresse_liste() -> Option<String> {
    let chemin = DEPOT.trim_end_matches('/').strip_prefix("https://github.com/")?;
    Some(format!("https://raw.githubusercontent.com/{chemin}/main/catalogue.json"))
}

fn chercher_liste() -> Result<Vec<Modele>, String> {
    let adresse = adresse_liste().ok_or_else(|| t!("L'adresse du dépôt est inconnue.").to_string())?;
    let agent = crate::api::agent_http(Duration::from_secs(20));
    let rep = agent.get(&adresse).call().map_err(|e| t!("GitHub ne répond pas : {e}", e = e).to_string())?;
    let mut source = String::new();
    rep.into_reader().take(1 << 20).read_to_string(&mut source).map_err(|e| t!("Réponse de GitHub illisible : {e}", e = e).to_string())?;
    Ok(lire_liste(&source))
}

fn sans_fenetre(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = c;
}

/// Mesure la machine : la plus grosse carte graphique, la mémoire vive, la place libre du disque de `dossier`.
pub fn mesurer(dossier: Option<&Path>) -> Machine {
    let lieu = dossier.map(|d| d.to_string_lossy().replace('\'', "''")).unwrap_or_default();
    let script = format!(
        "$v=(Get-ItemProperty 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Class\\{{4d36e968-e325-11ce-bfc1-08002be10318}}\\0*' -Name 'HardwareInformation.qwMemorySize' -ErrorAction SilentlyContinue | ForEach-Object {{ $_.'HardwareInformation.qwMemorySize' }} | Measure-Object -Maximum).Maximum; \
         $r=(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory; \
         $l=0; if ('{lieu}') {{ $l=(Get-Item -LiteralPath '{lieu}').PSDrive.Free }}; \"$v;$r;$l\""
    );
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-Command", &script]).stdin(Stdio::null()).stderr(Stdio::null());
    sans_fenetre(&mut c);
    let sortie = c.output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let mut n = sortie.trim().split(';').map(|x| x.trim().parse::<u64>().unwrap_or(0));
    Machine { vram: n.next().unwrap_or(0), ram: n.next().unwrap_or(0), libre: n.next().unwrap_or(0) }
}

/// Le dossier de Strata où se lance son installation, et son programme Python.
fn installation_strata(strata: &Path) -> Option<(PathBuf, PathBuf)> {
    let (dossier, hote, _) = crate::config::dossier_du_moteur(strata)?;
    dossier.join("setup.py").is_file().then_some((dossier, hote))
}

/// Vrai si le réglage de ce modèle est déjà parmi ceux de Strata.
pub fn deja_installe(m: &Modele, strata: Option<&Path>) -> bool {
    strata.is_some_and(|s| s.join(&m.reglage).is_file())
}

fn en_go(octets: u64) -> String {
    let g = octets as f64 / GO;
    if g >= 10.0 { format!("{g:.0}") } else { format!("{g:.1}") }
}

/// Ce qui empêche d'installer ce modèle ici ; rien si tout va.
pub fn empechement(m: &Modele, strata: Option<&Path>, machine: &Machine) -> Option<String> {
    let Some(strata) = strata else {
        return Some(t!("Strata n'a pas été trouvé sur cet ordinateur : installez-le d'abord.").to_string());
    };
    let Some((dossier, _)) = installation_strata(strata) else {
        return Some(t!("Cette installation de Strata ne permet pas d'ajouter un modèle depuis Atelier : ajoutez-le depuis Strata.").to_string());
    };
    if !m.exige.is_empty() && !dossier.join(&m.exige).exists() {
        return Some(t!("Il faut Strata {version} ou plus récent : mettez Strata à jour.", version = m.strata_min));
    }
    // une carte de 8 Go en annonce un peu moins : on tolère un demi-Go
    if machine.vram > 0 && m.vram_go > 0 && (machine.vram as f64) < m.vram_go as f64 * GO - GO / 2.0 {
        return Some(t!("Il faut une carte graphique de {besoin} Go ; celle-ci en a {ici}.", besoin = m.vram_go, ici = en_go(machine.vram)));
    }
    if machine.ram > 0 && m.ram_go > 0 && (machine.ram as f64) < m.ram_go as f64 * GO - 2.0 * GO {
        return Some(t!("Il faut {besoin} Go de mémoire vive ; cet ordinateur en a {ici}.", besoin = m.ram_go, ici = en_go(machine.ram)));
    }
    let reste = reste_a_prendre(m, &strata.join("models").join(&m.dossier));
    if machine.libre > 0 && machine.libre < reste + MARGE {
        return Some(t!("Il faut {besoin} Go libres sur le disque de Strata ; il en reste {ici}.", besoin = en_go(reste + MARGE), ici = en_go(machine.libre)));
    }
    None
}

fn marque(fichier: &Path) -> PathBuf {
    let mut nom = fichier.as_os_str().to_os_string();
    nom.push(".ok");
    PathBuf::from(nom)
}

fn partiel(fichier: &Path) -> PathBuf {
    let mut nom = fichier.as_os_str().to_os_string();
    nom.push(".partiel");
    PathBuf::from(nom)
}

fn taille(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

/// Vrai si ce fichier est là, entier et déjà vérifié.
fn fini(f: &Fichier, lieu: &Path) -> bool {
    let fichier = lieu.join(&f.nom);
    taille(&fichier) == f.octets && std::fs::read_to_string(marque(&fichier)).is_ok_and(|s| s.trim() == f.sha256)
}

/// Les octets déjà sur le disque pour ce fichier (entier ou en cours).
fn deja_pris(f: &Fichier, lieu: &Path) -> u64 {
    let fichier = lieu.join(&f.nom);
    if taille(&fichier) == f.octets { f.octets } else { taille(&partiel(&fichier)).min(f.octets) }
}

fn reste_a_prendre(m: &Modele, lieu: &Path) -> u64 {
    m.fichiers.iter().map(|f| f.octets - deja_pris(f, lieu)).sum()
}

fn arrete() -> String {
    t!("Téléchargement arrêté. Ce qui est déjà reçu est gardé : il reprendra là.").to_string()
}

fn empreinte(fichier: &Path, arret: &AtomicBool) -> Result<String, String> {
    let mut f = std::fs::File::open(fichier).map_err(|e| e.to_string())?;
    let mut s = crate::maj::Sha256::nouveau();
    let mut tampon = vec![0u8; 4 << 20];
    loop {
        if arret.load(Ordering::Relaxed) {
            return Err(arrete());
        }
        let n = f.read(&mut tampon).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(s.finir());
        }
        s.ajouter(&tampon[..n]);
    }
}

/// Télécharge un fichier dans `lieu`, en reprenant ce qui est déjà là, puis vérifie son empreinte.
/// `avance` reçoit le nombre d'octets de ce fichier présents sur le disque.
fn telecharger(agent: &ureq::Agent, f: &Fichier, lieu: &Path, arret: &AtomicBool, avance: &mut dyn FnMut(u64, bool)) -> Result<(), String> {
    let fichier = lieu.join(&f.nom);
    if fini(f, lieu) {
        avance(f.octets, false);
        return Ok(());
    }
    if let Some(parent) = fichier.parent() {
        std::fs::create_dir_all(parent).map_err(|e| t!("Dossier du modèle impossible à créer : {e}", e = e).to_string())?;
    }
    let en_cours = partiel(&fichier);
    // un fichier entier mais jamais vérifié (une installation coupée) repasse par la vérification
    if taille(&fichier) == f.octets && !en_cours.exists() {
        std::fs::rename(&fichier, &en_cours).map_err(|e| e.to_string())?;
    }
    let mut echecs = 0;
    while taille(&en_cours) < f.octets {
        if arret.load(Ordering::Relaxed) {
            return Err(arrete());
        }
        let avant = taille(&en_cours);
        if let Err(e) = prendre(agent, f, &en_cours, arret, avance) {
            if arret.load(Ordering::Relaxed) {
                return Err(arrete());
            }
            echecs = if taille(&en_cours) > avant { 0 } else { echecs + 1 };
            if echecs >= 8 {
                return Err(t!("Téléchargement interrompu : {e}", e = e).to_string());
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    }
    if taille(&en_cours) != f.octets {
        let _ = std::fs::remove_file(&en_cours);
        return Err(t!("Le fichier {nom} n'a pas la taille annoncée : il sera repris au prochain essai.", nom = f.nom));
    }
    avance(f.octets, true);
    if empreinte(&en_cours, arret)? != f.sha256 {
        let _ = std::fs::remove_file(&en_cours);
        return Err(t!("Le fichier {nom} ne correspond pas à son empreinte : il est supprimé, rien n'est installé.", nom = f.nom));
    }
    std::fs::rename(&en_cours, &fichier).map_err(|e| e.to_string())?;
    let _ = std::fs::write(marque(&fichier), &f.sha256);
    Ok(())
}

/// Une connexion : demande la suite du fichier et l'écrit au bout de ce qui est déjà là.
fn prendre(agent: &ureq::Agent, f: &Fichier, en_cours: &Path, arret: &AtomicBool, avance: &mut dyn FnMut(u64, bool)) -> Result<(), String> {
    let mut fait = taille(en_cours);
    let mut demande = agent.get(&f.url);
    if fait > 0 {
        demande = demande.set("Range", &format!("bytes={fait}-"));
    }
    let rep = demande.call().map_err(|e| e.to_string())?;
    let mut sortie = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(en_cours).map_err(|e| e.to_string())?;
    // le serveur a renvoyé le fichier depuis le début : on repart de zéro
    if rep.status() != 206 {
        fait = 0;
        sortie.set_len(0).map_err(|e| e.to_string())?;
    }
    sortie.seek(SeekFrom::Start(fait)).map_err(|e| e.to_string())?;
    let mut lecteur = rep.into_reader();
    let mut tampon = vec![0u8; 1 << 20];
    loop {
        if arret.load(Ordering::Relaxed) {
            return Ok(());
        }
        let n = lecteur.read(&mut tampon).map_err(|e| e.to_string())?;
        if n == 0 {
            return if fait >= f.octets { Ok(()) } else { Err(t!("la connexion s'est fermée avant la fin").to_string()) };
        }
        // jamais plus que la taille annoncée
        let garde = n.min((f.octets.saturating_sub(fait)) as usize);
        sortie.write_all(&tampon[..garde]).map_err(|e| e.to_string())?;
        fait += garde as u64;
        avance(fait, false);
        if garde < n || fait >= f.octets {
            return Ok(());
        }
    }
}

/// Fait préparer le modèle par Strata. `dire` reçoit la dernière ligne écrite par son installation.
fn preparer(m: &Modele, strata: &Path, lieu: &Path, arret: &AtomicBool, dire: &mut dyn FnMut(String)) -> Result<(), String> {
    let (dossier, hote) = installation_strata(strata).ok_or_else(|| t!("Strata n'a pas été trouvé sur cet ordinateur : installez-le d'abord.").to_string())?;
    let ici = lieu.to_string_lossy().to_string();
    let mut c = Command::new(&hote);
    c.arg(dossier.join("setup.py"))
        .args(m.installation.iter().map(|a| a.replace("{dossier}", &ici)))
        .current_dir(&dossier)
        .env("PYTHONUTF8", "1")
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    sans_fenetre(&mut c);
    let mut enfant = c.spawn().map_err(|e| t!("L'installation de Strata n'a pas pu être lancée : {e}", e = e).to_string())?;
    let tube = enfant.stdout.take().ok_or_else(|| "stdout".to_string())?;
    let lignes: Arc<Mutex<Vec<String>>> = Arc::default();
    let pour_lecture = lignes.clone();
    let lecture = std::thread::spawn(move || {
        use std::io::BufRead;
        for ligne in std::io::BufReader::new(tube).split(b'\n').map_while(Result::ok) {
            let ligne = String::from_utf8_lossy(&ligne).trim().to_string();
            if !ligne.is_empty() {
                pour_lecture.lock().unwrap().push(ligne);
            }
        }
    });
    let mut vues = 0;
    let code = loop {
        if arret.load(Ordering::Relaxed) {
            let _ = enfant.kill();
            let _ = enfant.wait();
            return Err(t!("Installation arrêtée. Les fichiers du modèle sont gardés.").to_string());
        }
        if let Some(code) = enfant.try_wait().map_err(|e| e.to_string())? {
            break code;
        }
        let l = lignes.lock().unwrap();
        if l.len() > vues {
            vues = l.len();
            dire(l[vues - 1].clone());
        }
        drop(l);
        std::thread::sleep(Duration::from_millis(300));
    };
    let _ = lecture.join();
    let reglage = dossier.join(&m.reglage);
    if !code.success() || !reglage.is_file() {
        let l = lignes.lock().unwrap();
        let fin: Vec<&str> = l.iter().rev().take(4).rev().map(String::as_str).collect();
        return Err(t!("Strata n'a pas pu préparer le modèle : {fin}", fin = fin.join(" · ")));
    }
    // le nom lisible, et le réglage rangé avec les autres
    let mut v: Value = std::fs::read_to_string(&reglage).ok().and_then(|s| serde_json::from_str(&s).ok()).ok_or_else(|| t!("Le réglage écrit par Strata est illisible.").to_string())?;
    if !m.nom_affiche.is_empty() {
        v["display_name"] = Value::String(m.nom_affiche.clone());
    }
    let texte = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    std::fs::write(strata.join(&m.reglage), texte).map_err(|e| t!("Le réglage du modèle n'a pas pu être écrit : {e}", e = e).to_string())
}

/// Télécharge puis prépare un modèle. `dire` reçoit l'avancement, en une ligne.
pub fn installer(m: &Modele, strata: &Path, arret: &AtomicBool, dire: &mut dyn FnMut(String)) -> Result<(), String> {
    let lieu = strata.join("models").join(&m.dossier);
    std::fs::create_dir_all(&lieu).map_err(|e| t!("Dossier du modèle impossible à créer : {e}", e = e).to_string())?;
    let agent = crate::api::agent_http(Duration::from_secs(60));
    let total = m.octets();
    let mut avant: u64 = 0;
    let (depart, pris_au_depart) = (Instant::now(), m.fichiers.iter().map(|f| deja_pris(f, &lieu)).sum::<u64>());
    let mut dernier = Instant::now() - Duration::from_secs(1);
    for f in &m.fichiers {
        let mut avance = |fait: u64, verification: bool| {
            if dernier.elapsed() < Duration::from_millis(500) && !verification {
                return;
            }
            dernier = Instant::now();
            let ici = avant + fait;
            if verification {
                dire(t!("{nom} : vérification de {fichier}…", nom = m.nom, fichier = f.nom));
                return;
            }
            let debit = (ici.saturating_sub(pris_au_depart)) as f64 / depart.elapsed().as_secs_f64().max(1.0) / 1_048_576.0;
            dire(t!(
                "{nom} : {fait} sur {total} Go ({pc} %), {debit} Mo/s",
                nom = m.nom,
                fait = en_go(ici),
                total = en_go(total),
                pc = ici * 100 / total.max(1),
                debit = format!("{debit:.0}")
            ));
        };
        telecharger(&agent, f, &lieu, arret, &mut avance)?;
        avant += f.octets;
    }
    dire(t!("{nom} : préparation par Strata (quelques minutes)…", nom = m.nom));
    let nom = m.nom.clone();
    preparer(m, strata, &lieu, arret, &mut |ligne| dire(t!("{nom} : {ligne}", nom = nom, ligne = ligne.chars().take(110).collect::<String>())))
}

/// Lit la liste et mesure la machine, dans un fil à part.
pub fn ouvrir(suivi: Arc<Mutex<Suivi>>, strata: Option<PathBuf>, redessiner: impl Fn() + Send + 'static) {
    {
        let mut s = suivi.lock().unwrap();
        if s.lecture || s.travail.is_some() {
            return;
        }
        s.lecture = true;
        s.erreur = false;
        s.ligne.clear();
    }
    std::thread::spawn(move || {
        let liste = chercher_liste();
        let machine = mesurer(strata.as_deref());
        let mut s = suivi.lock().unwrap();
        s.lecture = false;
        s.machine = machine;
        match liste {
            Ok(l) => {
                s.modeles = l;
                s.lue = true;
            }
            Err(e) => {
                s.erreur = true;
                s.ligne = e;
            }
        }
        drop(s);
        redessiner();
    });
}

/// Installe le modèle `id` de la liste, dans un fil à part. Un seul à la fois.
pub fn lancer(suivi: Arc<Mutex<Suivi>>, id: &str, strata: PathBuf, redessiner: impl Fn() + Send + 'static) {
    let (modele, arret) = {
        let mut s = suivi.lock().unwrap();
        if s.travail.is_some() {
            return;
        }
        let Some(m) = s.modeles.iter().find(|m| m.id == id).cloned() else { return };
        s.travail = Some(m.nom.clone());
        s.erreur = false;
        s.ligne = t!("{nom} : début du téléchargement…", nom = m.nom);
        s.arret = Arc::new(AtomicBool::new(false));
        (m, s.arret.clone())
    };
    std::thread::spawn(move || {
        let resultat = installer(&modele, &strata, &arret, &mut |ligne| {
            suivi.lock().unwrap().ligne = ligne;
            redessiner();
        });
        let mut s = suivi.lock().unwrap();
        s.travail = None;
        match resultat {
            Ok(()) => s.ligne = t!("{nom} est installé : choisissez-le dans la liste des modèles.", nom = modele.nom),
            Err(e) => {
                s.erreur = !arret.load(Ordering::Relaxed);
                s.ligne = e;
            }
        }
        drop(s);
        redessiner();
    });
}

#[cfg(test)]
mod essais {
    use super::*;

    const LISTE: &str = r#"{"modeles":[
      {"id":"bon","nom":"Bon modèle","vram_go":8,"ram_go":32,"strata_min":"0.2.36.1","exige":"strata_control/x.py","dossier":"bon",
       "fichiers":[{"nom":"a.strata","url":"https://huggingface.co/x/y/resolve/main/a.strata","octets":3,
                    "sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"},
                   {"nom":"tokenizer/t.json","url":"https://huggingface.co/x/y/resolve/main/tokenizer/t.json","octets":5,
                    "sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}],
       "installation":["--model","{dossier}\\a.strata"],"reglage":"strata-bon.json","nom_affiche":"Bon"},
      {"id":"ailleurs","nom":"Vient d'ailleurs","dossier":"m",
       "fichiers":[{"nom":"a","url":"https://exemple.org/a","octets":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}],
       "installation":["x"],"reglage":"strata-m.json"},
      {"id":"sort","nom":"Sort du dossier","dossier":"m",
       "fichiers":[{"nom":"../a","url":"https://huggingface.co/a","octets":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}],
       "installation":["x"],"reglage":"strata-m.json"},
      {"id":"reglage","nom":"Réglage ailleurs","dossier":"m",
       "fichiers":[{"nom":"a","url":"https://huggingface.co/a","octets":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}],
       "installation":["x"],"reglage":"..\\settings.json"}
    ]}"#;

    #[test]
    fn la_liste_ecarte_les_entrees_douteuses() {
        let l = lire_liste(LISTE);
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].id.as_str(), l[0].octets(), l[0].fichiers.len()), ("bon", 8, 2));
        assert!(lire_liste("pas du json").is_empty());
    }

    #[test]
    fn un_fichier_deja_la_est_verifie_puis_marque() {
        let lieu = std::env::temp_dir().join(format!("atelier-catalogue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&lieu);
        std::fs::create_dir_all(&lieu).unwrap();
        let f = &lire_liste(LISTE)[0].fichiers[0];
        let arret = AtomicBool::new(false);
        let agent = crate::api::agent_http(Duration::from_secs(1));
        // « abc » a bien l'empreinte annoncée : aucun réseau n'est demandé
        std::fs::write(partiel(&lieu.join("a.strata")), b"abc").unwrap();
        assert_eq!(deja_pris(f, &lieu), 3);
        telecharger(&agent, f, &lieu, &arret, &mut |_, _| {}).unwrap();
        assert!(fini(f, &lieu));
        // un contenu qui ne correspond pas est supprimé
        let _ = std::fs::remove_file(marque(&lieu.join("a.strata")));
        std::fs::write(lieu.join("a.strata"), b"abd").unwrap();
        assert!(telecharger(&agent, f, &lieu, &arret, &mut |_, _| {}).is_err());
        assert!(!lieu.join("a.strata").exists() && !partiel(&lieu.join("a.strata")).exists());
        let _ = std::fs::remove_dir_all(&lieu);
    }

    #[test]
    fn la_liste_publiee_est_bonne() {
        let source = include_str!("../catalogue.json");
        let brut: Value = serde_json::from_str(source).unwrap();
        let l = lire_liste(source);
        assert_eq!(l.len(), brut["modeles"].as_array().unwrap().len(), "une entrée de catalogue.json est écartée");
        assert!(l.iter().all(|m| m.octets() > 1 << 30 && !m.nom_affiche.is_empty()));
    }

    /// Avec le réseau : un fichier de 22 Mo, coupé en route puis repris. `cargo test reel -- --ignored`
    #[test]
    #[ignore]
    fn telechargement_reel_coupe_puis_repris() {
        let m = &lire_liste(include_str!("../catalogue.json"))[0];
        let f = m.fichiers.iter().find(|f| f.nom == "tokenizer/tokenizer.json").unwrap();
        let lieu = std::env::temp_dir().join(format!("atelier-catalogue-reel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&lieu);
        let agent = crate::api::agent_http(Duration::from_secs(60));
        let arret = AtomicBool::new(false);
        let coupe = telecharger(&agent, f, &lieu, &arret, &mut |fait, _| {
            if fait > 3 << 20 {
                arret.store(true, Ordering::Relaxed);
            }
        });
        assert!(coupe.is_err());
        let garde = deja_pris(f, &lieu);
        assert!(garde > 3 << 20 && garde < f.octets, "gardé : {garde}");
        arret.store(false, Ordering::Relaxed);
        let mut premier = 0;
        telecharger(&agent, f, &lieu, &arret, &mut |fait, _| {
            if premier == 0 {
                premier = fait;
            }
        })
        .unwrap();
        assert!(premier > garde, "la reprise est repartie de {premier}, il y avait {garde}");
        assert!(fini(f, &lieu));
        let _ = std::fs::remove_dir_all(&lieu);
    }

    /// Sur une vraie installation de Strata (ATELIER_ESSAI_STRATA) : `cargo test installation_reelle -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn installation_reelle() {
        let strata = PathBuf::from(std::env::var("ATELIER_ESSAI_STRATA").unwrap());
        let m = &lire_liste(include_str!("../catalogue.json"))[0];
        println!("machine : {:?}", mesurer(Some(&strata)));
        println!("empêchement : {:?}", empechement(m, Some(&strata), &mesurer(Some(&strata))));
        let arret = AtomicBool::new(false);
        let mut derniere = String::new();
        let r = installer(m, &strata, &arret, &mut |l| {
            if l != derniere {
                println!("{l}");
                derniere = l;
            }
        });
        println!("résultat : {r:?}");
        assert!(r.is_ok() && deja_installe(m, Some(&strata)));
    }

    #[test]
    fn ce_qui_empeche_est_dit() {
        let m = &lire_liste(LISTE)[0];
        assert!(empechement(m, None, &Machine::default()).is_some());
        let strata = std::env::temp_dir().join(format!("atelier-catalogue-strata-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&strata);
        std::fs::create_dir_all(strata.join("serve")).unwrap();
        std::fs::create_dir_all(strata.join(".venv").join("Scripts")).unwrap();
        for f in ["serve/server.py", "setup.py", ".venv/Scripts/strata-host.exe"] {
            std::fs::write(strata.join(f), b"").unwrap();
        }
        // Strata trop ancien : le fichier exigé manque
        assert!(empechement(m, Some(&strata), &Machine::default()).unwrap().contains("0.2.36.1"));
        std::fs::create_dir_all(strata.join("strata_control")).unwrap();
        std::fs::write(strata.join("strata_control/x.py"), b"").unwrap();
        assert_eq!(empechement(m, Some(&strata), &Machine::default()), None);
        let petite = Machine { vram: 6 << 30, ram: 64 << 30, libre: 100 << 30 };
        assert!(empechement(m, Some(&strata), &petite).is_some());
        let bonne = Machine { vram: 8_500_000_000, ram: 34_000_000_000, libre: 100 << 30 };
        assert_eq!(empechement(m, Some(&strata), &bonne), None);
        assert!(empechement(m, Some(&strata), &Machine { libre: 1 << 30, ..bonne }).is_some());
        assert!(!deja_installe(m, Some(&strata)));
        std::fs::write(strata.join("strata-bon.json"), b"{}").unwrap();
        assert!(deja_installe(m, Some(&strata)));
        let _ = std::fs::remove_dir_all(&strata);
    }
}
