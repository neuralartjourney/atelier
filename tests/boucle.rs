//! Essais de bout en bout avec un faux serveur qui parle comme Strata : rien ne passe par la carte graphique.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

type Scenario = Arc<dyn Fn(usize, &Value) -> Vec<Value> + Send + Sync>;

fn morceau(delta: Value, fin: Option<&str>) -> Value {
    json!({"id": "essai", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": delta, "finish_reason": fin}]})
}

fn fin(raison: &str) -> Value {
    let mut m = morceau(json!({}), Some(raison));
    m["usage"] = json!({"prompt_tokens": 120, "completion_tokens": 30, "total_tokens": 150,
        "prompt_tokens_details": {"cached_tokens": 100}, "completion_tokens_details": {"reasoning_tokens": 10}});
    m["timings"] = json!({"predicted_per_second": 98.5});
    m
}

fn appel(nom: &str, arguments: Value) -> Vec<Value> {
    // Comme Strata : le nom d'abord, puis les arguments en deux morceaux.
    let texte = arguments.to_string();
    let (a, b) = texte.split_at(texte.len() / 2);
    vec![
        morceau(json!({"role": "assistant", "content": ""}), None),
        morceau(json!({"reasoning_content": "Je dois utiliser un outil."}), None),
        morceau(json!({"tool_calls": [{"index": 0, "id": "appel_1", "type": "function", "function": {"name": nom, "arguments": ""}}]}), None),
        morceau(json!({"tool_calls": [{"index": 0, "function": {"arguments": a}}]}), None),
        morceau(json!({"tool_calls": [{"index": 0, "function": {"arguments": b}}]}), None),
        fin("tool_calls"),
    ]
}

fn reponse(texte: &str) -> Vec<Value> {
    vec![
        morceau(json!({"role": "assistant", "content": ""}), None),
        morceau(json!({"reasoning_content": "Je peux répondre."}), None),
        morceau(json!({"content": texte}), None),
        fin("stop"),
    ]
}

fn servir(mut flux: TcpStream, scenario: &Scenario, recues: &Arc<Mutex<Vec<Value>>>) {
    let mut lecteur = BufReader::new(flux.try_clone().unwrap());
    let mut premiere = String::new();
    if lecteur.read_line(&mut premiere).is_err() {
        return;
    }
    let mut longueur = 0usize;
    loop {
        let mut ligne = String::new();
        if lecteur.read_line(&mut ligne).unwrap_or(0) == 0 || ligne.trim().is_empty() {
            break;
        }
        if let Some(v) = ligne.to_lowercase().strip_prefix("content-length:") {
            longueur = v.trim().parse().unwrap_or(0);
        }
    }
    let mut corps = vec![0u8; longueur];
    let _ = lecteur.read_exact(&mut corps);
    if premiere.starts_with("GET /health") {
        let c = json!({"status": "ok", "max_context": 131072, "model": "faux-modele", "loaded": true, "service": "strata"}).to_string();
        let _ = write!(flux, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{c}", c.len());
        return;
    }
    let demande: Value = serde_json::from_slice(&corps).unwrap_or(Value::Null);
    let numero = {
        let mut r = recues.lock().unwrap();
        r.push(demande.clone());
        r.len()
    };
    let _ = write!(flux, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n");
    let _ = write!(flux, ": keep-alive\n\n");
    for m in scenario(numero, &demande) {
        let _ = write!(flux, "data: {m}\n\n");
        let _ = flux.flush();
    }
    let _ = write!(flux, "data: [DONE]\n\n");
}

/// Lance le faux serveur et renvoie son adresse et la liste des demandes qu'il reçoit.
fn faux_serveur(scenario: Scenario) -> (String, Arc<Mutex<Vec<Value>>>) {
    let ecoute = TcpListener::bind("127.0.0.1:0").unwrap();
    let adresse = format!("http://{}", ecoute.local_addr().unwrap());
    let recues = Arc::new(Mutex::new(Vec::new()));
    let r = recues.clone();
    std::thread::spawn(move || {
        for flux in ecoute.incoming().flatten() {
            servir(flux, &scenario, &r);
        }
    });
    (adresse, recues)
}

fn dossier_essai(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("atelier-essai-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn lancer(adresse: &str, dossier: &PathBuf, options: &[&str], demande: &str) -> (i32, String, String) {
    let sortie = Command::new(env!("CARGO_BIN_EXE_atelier")).env("ATELIER_LANG", "fr")
        .args(["--print", "--base-url", adresse, "--cwd"])
        .arg(dossier)
        .args(["--config", "fichier-absent.json", "--no-engine"])
        .args(options)
        .arg(demande)
        .env("ATELIER_HOME", dossier.join(".donnees-atelier"))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        sortie.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&sortie.stdout).to_string(),
        String::from_utf8_lossy(&sortie.stderr).to_string(),
    )
}

fn dernier_role(demande: &Value, role: &str) -> Option<Value> {
    demande["messages"].as_array()?.iter().rev().find(|m| m["role"] == role).cloned()
}

#[test]
fn lit_un_fichier_puis_repond() {
    let dossier = dossier_essai("lecture");
    std::fs::write(dossier.join("notes.txt"), "le mot secret est topinambour\n").unwrap();
    let (adresse, recues) = faux_serveur(Arc::new(|numero, _| {
        if numero == 1 { appel("Read", json!({"file_path": "notes.txt"})) } else { reponse("Le mot est topinambour.") }
    }));
    let (code, sortie, erreurs) = lancer(&adresse, &dossier, &[], "Quel est le mot secret ?");
    assert_eq!(code, 0, "erreurs : {erreurs}");
    assert_eq!(sortie.trim(), "Le mot est topinambour.");

    let recues = recues.lock().unwrap();
    assert_eq!(recues.len(), 2);
    // La première demande : consignes, outils, réflexion réglée, avancement demandé.
    assert_eq!(recues[0]["messages"][0]["role"], "system");
    assert_eq!(recues[0]["reasoning_effort"], "high");
    assert_eq!(recues[0]["return_progress"], true);
    assert_eq!(recues[0]["stream"], true);
    assert_eq!(recues[0]["model"], "faux-modele");
    assert!(recues[0]["tools"].as_array().unwrap().iter().any(|t| t["function"]["name"] == "Read"));
    // La seconde : la réflexion et l'appel du modèle sont renvoyés tels quels, suivis du contenu du fichier.
    let assistant = dernier_role(&recues[1], "assistant").unwrap();
    assert_eq!(assistant["reasoning_content"], "Je dois utiliser un outil.");
    assert_eq!(assistant["tool_calls"][0]["function"]["name"], "Read");
    let outil = dernier_role(&recues[1], "tool").unwrap();
    assert_eq!(outil["tool_call_id"], "appel_1");
    assert!(outil["content"].as_str().unwrap().contains("topinambour"));
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn point_d_etape_rend_la_main_apres_quelques_etapes() {
    // Un modèle qui n'arrête jamais d'appeler des outils : au bout de 3 étapes (réglage checkin_rounds), Atelier lui
    // demande de faire le point, sans outils, et rend la main à la personne.
    let dossier = dossier_essai("point-etape");
    std::fs::write(dossier.join("notes.txt"), "rien\n").unwrap();
    let donnees = dossier.join(".donnees-atelier");
    std::fs::create_dir_all(&donnees).unwrap();
    std::fs::write(donnees.join("settings.json"), r#"{"checkin_rounds": 3}"#).unwrap();
    let (adresse, recues) = faux_serveur(Arc::new(|_, demande| {
        if demande.get("tools").is_some() {
            appel("Read", json!({"file_path": "notes.txt"}))
        } else {
            reponse("Point : le fichier est lu, il reste à corriger. Je continue ?")
        }
    }));
    let (code, sortie, erreurs) = lancer(&adresse, &dossier, &[], "Corrige tout le projet");
    assert_eq!(code, 0, "erreurs : {erreurs}");
    assert!(sortie.contains("Je continue ?"), "sortie : {sortie}");
    let recues = recues.lock().unwrap();
    assert_eq!(recues.len(), 4, "trois étapes avec outils, puis le point");
    assert!(recues[..3].iter().all(|r| r.get("tools").is_some()));
    assert!(recues[3].get("tools").is_none(), "le point d'étape se demande sans outils");
    let consigne = dernier_role(&recues[3], "user").unwrap();
    assert!(consigne["content"].as_str().unwrap().contains("Point d'étape"));
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn ecriture_refusee_sans_accord_puis_permise() {
    let dossier = dossier_essai("ecriture");
    let scenario: Scenario = Arc::new(|numero, _| {
        if numero == 1 { appel("Write", json!({"file_path": "bonjour.txt", "content": "salut\n"})) } else { reponse("Fichier écrit.") }
    });
    // Sans accord : l'écriture est refusée et rien n'est créé.
    let (adresse, recues) = faux_serveur(scenario.clone());
    let (code, _, erreurs) = lancer(&adresse, &dossier, &[], "Écris bonjour.txt");
    assert_eq!(code, 0);
    assert!(erreurs.contains("Action refusée"), "erreurs : {erreurs}");
    assert!(!dossier.join("bonjour.txt").exists());
    assert_eq!(recues.lock().unwrap().len(), 1, "après un refus, le modèle n'est pas relancé");

    // Avec les modifications acceptées : le fichier est créé et le modèle conclut.
    let (adresse, recues) = faux_serveur(scenario);
    let (code, sortie, erreurs) = lancer(&adresse, &dossier, &["--permission-mode", "acceptEdits"], "Écris bonjour.txt");
    assert_eq!(code, 0, "erreurs : {erreurs}");
    assert_eq!(sortie.trim(), "Fichier écrit.");
    assert_eq!(std::fs::read_to_string(dossier.join("bonjour.txt")).unwrap(), "salut\n");
    let outil = dernier_role(&recues.lock().unwrap()[1], "tool").unwrap();
    assert!(outil["content"].as_str().unwrap().contains("créé"));
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn modifie_un_fichier_apres_lecture_seulement() {
    let dossier = dossier_essai("modif");
    std::fs::write(dossier.join("a.txt"), "un\r\ndeux\r\ntrois\r\n").unwrap();
    // Le modèle tente de modifier sans lire, se fait corriger, lit, puis modifie.
    let (adresse, recues) = faux_serveur(Arc::new(|numero, _| match numero {
        1 => appel("Edit", json!({"file_path": "a.txt", "old_string": "deux", "new_string": "DEUX"})),
        2 => appel("Read", json!({"file_path": "a.txt"})),
        3 => appel("Edit", json!({"file_path": "a.txt", "old_string": "     2\tdeux", "new_string": "DEUX"})),
        _ => reponse("C'est fait."),
    }));
    let (code, sortie, erreurs) = lancer(&adresse, &dossier, &["--dangerously-skip-permissions"], "Mets deux en majuscules");
    assert_eq!(code, 0, "erreurs : {erreurs}");
    assert_eq!(sortie.trim(), "C'est fait.");
    // Les fins de ligne Windows du fichier sont gardées, et le numéro de ligne recopié par erreur est ignoré.
    assert_eq!(std::fs::read_to_string(dossier.join("a.txt")).unwrap(), "un\r\nDEUX\r\ntrois\r\n");
    let recues = recues.lock().unwrap();
    let premier_refus = dernier_role(&recues[1], "tool").unwrap();
    assert!(premier_refus["content"].as_str().unwrap().contains("Lisez-le d'abord"));
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn commande_et_sortie_json() {
    let dossier = dossier_essai("commande");
    let (adresse, recues) = faux_serveur(Arc::new(|numero, _| {
        if numero == 1 { appel("Shell", json!({"command": "Write-Output 'été 42'"})) } else { reponse("La commande a répondu.") }
    }));
    let (code, sortie, erreurs) = lancer(&adresse, &dossier, &["--allowed-tools", "Shell(Write-Output*)", "--output-format", "json"], "Lance la commande");
    assert_eq!(code, 0, "erreurs : {erreurs}");
    let v: Value = serde_json::from_str(sortie.trim()).expect("la sortie doit être un objet JSON");
    assert_eq!(v["type"], "result");
    assert_eq!(v["is_error"], false);
    assert_eq!(v["result"], "La commande a répondu.");
    assert_eq!(v["num_turns"], 2);
    assert_eq!(v["usage"]["input_tokens"], 120);
    let outil = dernier_role(&recues.lock().unwrap()[1], "tool").unwrap();
    assert!(outil["content"].as_str().unwrap().contains("été 42"), "sortie de la commande : {}", outil["content"]);
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn serveur_absent_donne_une_erreur_claire() {
    let dossier = dossier_essai("absent");
    // Un port où personne n'écoute.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (code, sortie, erreurs) = lancer(&format!("http://127.0.0.1:{port}"), &dossier, &[], "Bonjour");
    assert_eq!(code, 1);
    assert!(sortie.trim().is_empty());
    assert!(erreurs.contains("ne répond pas"), "erreurs : {erreurs}");
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn image_de_controle() {
    let dossier = dossier_essai("image");
    let image = dossier.join("ecran.png");
    let etat = Command::new(env!("CARGO_BIN_EXE_atelier")).env("ATELIER_LANG", "fr")
        .args(["--base-url", "http://127.0.0.1:9", "--cwd"])
        .arg(&dossier)
        .arg("--screenshot")
        .arg(&image)
        .env("ATELIER_HOME", dossier.join(".donnees-atelier"))
        .status()
        .unwrap();
    assert!(etat.success());
    let octets = std::fs::read(&image).unwrap();
    assert_eq!(&octets[1..4], b"PNG");
    assert!(octets.len() > 5000, "l'image ne doit pas être vide ({} octets)", octets.len());
    let _ = std::fs::remove_dir_all(&dossier);
}

// ------------------------------------------------------------------------------------------ le moteur

fn port_libre() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn port_ouvert(port: u16) -> bool {
    TcpStream::connect_timeout(&format!("127.0.0.1:{port}").parse().unwrap(), std::time::Duration::from_millis(300)).is_ok()
}

fn attendre(mut condition: impl FnMut() -> bool, secondes: u64) -> bool {
    let limite = std::time::Instant::now() + std::time::Duration::from_secs(secondes);
    while std::time::Instant::now() < limite {
        if condition() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    false
}

/// Prépare un dossier dont les réglages disent comment lancer le faux moteur.
fn reglages_faux_moteur(nom: &str, port: u16, lenteur: u32, occupants: &[&str]) -> (PathBuf, PathBuf, PathBuf) {
    let dossier = dossier_essai(nom);
    let donnees = dossier.join(".donnees-atelier");
    std::fs::create_dir_all(&donnees).unwrap();
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("faux_moteur.ps1");
    let temoin = dossier.join("moteur-lance.txt");
    let reglages = json!({
        "engine_command": ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script,
            "-Port", port.to_string(), "-Temoin", temoin, "-Lenteur", lenteur.to_string()],
        "busy_processes": occupants,
    });
    std::fs::write(donnees.join("settings.json"), reglages.to_string()).unwrap();
    (dossier, donnees, temoin)
}

fn commande_autonome(port: u16, dossier: &PathBuf, donnees: &PathBuf) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_atelier"));
    c.env("ATELIER_LANG", "fr");
    c.args(["--print", "--base-url", &format!("http://127.0.0.1:{port}"), "--cwd"])
        .arg(dossier)
        .args(["--config", "fichier-absent.json", "Bonjour"])
        .env("ATELIER_HOME", donnees)
        .stdin(std::process::Stdio::null());
    c
}

#[test]
fn lance_le_moteur_absent_puis_l_arrete() {
    let port = port_libre();
    let (dossier, donnees, temoin) = reglages_faux_moteur("moteur", port, 0, &[]);
    let sortie = commande_autonome(port, &dossier, &donnees).output().unwrap();
    let erreurs = String::from_utf8_lossy(&sortie.stderr).to_string();
    assert_eq!(sortie.status.code(), Some(0), "erreurs : {erreurs}");
    assert_eq!(String::from_utf8_lossy(&sortie.stdout).trim(), "Réponse du faux moteur.");
    assert!(erreurs.contains("lancé par Atelier"), "erreurs : {erreurs}");
    assert!(temoin.exists(), "le moteur aurait dû être lancé");
    assert!(attendre(|| !port_ouvert(port), 6), "le moteur doit être arrêté quand l'appli se ferme");
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn se_branche_sur_un_moteur_deja_lance_sans_en_lancer_un_second() {
    let (adresse, _) = faux_serveur(Arc::new(|_, _| reponse("Déjà là.")));
    let port: u16 = adresse.rsplit(':').next().unwrap().parse().unwrap();
    let (dossier, donnees, temoin) = reglages_faux_moteur("deja", port, 0, &[]);
    let sortie = commande_autonome(port, &dossier, &donnees).output().unwrap();
    let erreurs = String::from_utf8_lossy(&sortie.stderr).to_string();
    assert_eq!(sortie.status.code(), Some(0), "erreurs : {erreurs}");
    assert_eq!(String::from_utf8_lossy(&sortie.stdout).trim(), "Déjà là.");
    assert!(!temoin.exists(), "aucun second moteur ne doit être lancé");
    assert!(!erreurs.contains("lancé par Atelier"));
    // Le moteur qui était déjà là n'est pas arrêté par l'appli.
    assert!(port_ouvert(port));
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn ne_lance_pas_le_moteur_quand_un_jeu_est_ouvert() {
    let port = port_libre();
    // « cargo » tourne pendant les essais : il joue ici le rôle du jeu qui occupe la carte graphique.
    let (dossier, donnees, temoin) = reglages_faux_moteur("jeu", port, 0, &["cargo"]);
    let sortie = commande_autonome(port, &dossier, &donnees).output().unwrap();
    let erreurs = String::from_utf8_lossy(&sortie.stderr).to_string();
    assert_eq!(sortie.status.code(), Some(1));
    assert!(erreurs.contains("est ouvert"), "erreurs : {erreurs}");
    assert!(!temoin.exists(), "le moteur ne doit pas être lancé pendant un jeu");
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn le_moteur_s_arrete_meme_si_l_appli_est_tuee() {
    let port = port_libre();
    // Le faux moteur met 30 s à répondre : l'appli est tuée pendant qu'elle attend.
    let (dossier, donnees, _) = reglages_faux_moteur("tuee", port, 30, &[]);
    let mut appli = commande_autonome(port, &dossier, &donnees)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    assert!(attendre(|| port_ouvert(port), 20), "le moteur doit démarrer");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    appli.kill().unwrap();
    let _ = appli.wait();
    assert!(attendre(|| !port_ouvert(port), 8), "Windows doit arrêter le moteur quand l'appli disparaît");
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn la_fenetre_envoie_la_demande_et_se_photographie() {
    // La fenêtre graphique s'ouvre sans prendre la main, envoie la demande au faux moteur, se photographie et se ferme.
    let dossier = dossier_essai("fenetre");
    let (adresse, recues) = faux_serveur(Arc::new(|_, _| reponse("Bonjour, je suis **prêt**.\n\n- un\n- deux")));
    let image = dossier.join("fenetre.png");
    let etat = Command::new(env!("CARGO_BIN_EXE_atelier")).env("ATELIER_LANG", "fr")
        .args(["--no-engine", "--base-url", &adresse, "--cwd"])
        .arg(&dossier)
        .args(["--config", "fichier-absent.json", "--screenshot"])
        .arg(&image)
        .arg("Dis bonjour")
        .env("ATELIER_HOME", dossier.join(".donnees-atelier"))
        .stdin(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(etat.success());
    let octets = std::fs::read(&image).unwrap();
    assert_eq!(&octets[1..4], b"PNG");
    assert!(octets.len() > 20_000, "l'image de la fenêtre ne doit pas être vide ({} octets)", octets.len());
    let recues = recues.lock().unwrap();
    assert_eq!(recues.len(), 1, "la fenêtre doit avoir envoyé la demande");
    assert_eq!(dernier_role(&recues[0], "user").unwrap()["content"], "Dis bonjour");
    // l'image est gardée à côté des autres pour pouvoir la regarder
    let _ = std::fs::copy(&image, PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("shots").join("fenetre-reponse.png"));
    let _ = std::fs::remove_dir_all(&dossier);
}

#[test]
fn une_sortie_trop_longue_est_gardee_dans_un_fichier() {
    // La règle : 30000 caractères au plus sont renvoyés, le reste va dans un fichier.
    let dossier = dossier_essai("sortie");
    let (adresse, recues) = faux_serveur(Arc::new(|numero, _| {
        if numero == 1 { appel("Shell", json!({"command": "Write-Output ('x' * 40000)"})) } else { reponse("Vu.") }
    }));
    let (code, sortie, erreurs) = lancer(&adresse, &dossier, &["--allowed-tools", "Shell"], "Lance la commande");
    assert_eq!(code, 0, "erreurs : {erreurs}");
    assert_eq!(sortie.trim(), "Vu.");
    let outil = dernier_role(&recues.lock().unwrap()[1], "tool").unwrap();
    let contenu = outil["content"].as_str().unwrap();
    assert!(contenu.contains("40000 caractères"), "{}", &contenu[contenu.len().saturating_sub(300)..]);
    assert!(contenu.chars().count() < 31_000, "le modèle ne reçoit qu'un aperçu ({} caractères)", contenu.chars().count());
    let gardes = std::fs::read_dir(dossier.join(".donnees-atelier").join("sorties")).unwrap().flatten().collect::<Vec<_>>();
    assert_eq!(gardes.len(), 1);
    assert!(std::fs::metadata(gardes[0].path()).unwrap().len() >= 40_000);
    let _ = std::fs::remove_dir_all(&dossier);
}

/// Un faux ComfyUI : il rend une image d'un point, sans carte graphique.
fn faux_comfyui() -> String {
    let ecoute = TcpListener::bind("127.0.0.1:0").unwrap();
    let adresse = format!("http://{}", ecoute.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut flux in ecoute.incoming().flatten() {
            let mut lecteur = BufReader::new(flux.try_clone().unwrap());
            let mut premiere = String::new();
            let _ = lecteur.read_line(&mut premiere);
            let mut longueur = 0usize;
            loop {
                let mut ligne = String::new();
                if lecteur.read_line(&mut ligne).unwrap_or(0) == 0 || ligne.trim().is_empty() {
                    break;
                }
                if let Some(v) = ligne.to_lowercase().strip_prefix("content-length:") {
                    longueur = v.trim().parse().unwrap_or(0);
                }
            }
            let mut corps = vec![0u8; longueur];
            let _ = lecteur.read_exact(&mut corps);
            let chemin = premiere.split_whitespace().nth(1).unwrap_or("");
            let (genre, reponse): (&str, Vec<u8>) = if chemin == "/prompt" {
                ("application/json", json!({"prompt_id": "essai"}).to_string().into_bytes())
            } else if chemin == "/history/essai" {
                ("application/json", json!({"essai": {"status": {"status_str": "success"}, "outputs": {"7": {"images": [{"filename": "img.png", "subfolder": "atelier", "type": "output"}]}}}}).to_string().into_bytes())
            } else if chemin.starts_with("/view?") {
                let mut octets = Vec::new();
                {
                    let mut e = png::Encoder::new(&mut octets, 1, 1);
                    e.set_color(png::ColorType::Rgba);
                    e.set_depth(png::BitDepth::Eight);
                    e.write_header().unwrap().write_image_data(&[0, 0, 255, 255]).unwrap();
                }
                ("image/png", octets)
            } else {
                ("application/json", b"{}".to_vec())
            };
            let _ = write!(flux, "HTTP/1.1 200 OK\r\nContent-Type: {genre}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", reponse.len());
            let _ = flux.write_all(&reponse);
        }
    });
    adresse
}

#[test]
fn une_image_est_creee_avec_l_accord_et_rangee_dans_le_projet() {
    let dossier = dossier_essai("image");
    let scenario: Scenario = Arc::new(|numero, _| {
        if numero == 1 { appel("GenerateImage", json!({"prompt": "a blue boat", "width": 512, "height": 512, "file_path": "dessins/bateau.png"})) } else { reponse("Image faite.") }
    });
    let outils = |demande: &Value| demande["tools"].as_array().map(|l| l.iter().filter_map(|o| o["function"]["name"].as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default();

    // Sans réglage d'images, l'outil n'est pas proposé au modèle.
    let (adresse, recues) = faux_serveur(Arc::new(|_, _| reponse("Bonjour.")));
    let (code, _, erreurs) = lancer(&adresse, &dossier, &[], "Bonjour");
    assert_eq!(code, 0, "erreurs : {erreurs}");
    assert!(!outils(&recues.lock().unwrap()[0]).contains(&"GenerateImage".to_string()));

    let donnees = dossier.join(".donnees-atelier");
    std::fs::create_dir_all(&donnees).unwrap();
    std::fs::write(donnees.join("settings.json"), json!({"image_engine_url": faux_comfyui(), "image_checkpoint": "essai.safetensors"}).to_string()).unwrap();

    // Sans accord : rien n'est créé.
    let (adresse, recues) = faux_serveur(scenario.clone());
    let (code, _, erreurs) = lancer(&adresse, &dossier, &[], "Dessine un bateau bleu");
    assert_eq!(code, 0);
    assert!(outils(&recues.lock().unwrap()[0]).contains(&"GenerateImage".to_string()), "l'outil doit être proposé");
    assert!(erreurs.contains("Action refusée"), "erreurs : {erreurs}");
    assert!(!dossier.join("dessins").exists());

    // Avec l'accord : l'image est rangée dans le projet et le modèle l'apprend.
    let (adresse, recues) = faux_serveur(scenario);
    let (code, sortie, erreurs) = lancer(&adresse, &dossier, &["--allowed-tools", "GenerateImage"], "Dessine un bateau bleu");
    assert_eq!(code, 0, "erreurs : {erreurs}");
    assert_eq!(sortie.trim(), "Image faite.");
    let image = std::fs::read(dossier.join("dessins").join("bateau.png")).expect("l'image doit être enregistrée");
    assert!(image.starts_with(&[0x89, b'P', b'N', b'G']));
    let outil = dernier_role(&recues.lock().unwrap()[1], "tool").unwrap();
    let texte = outil["content"].as_str().unwrap();
    assert!(texte.contains("Image créée") && texte.contains("bateau.png") && texte.contains("essai.safetensors"), "{texte}");
    let _ = std::fs::remove_dir_all(&dossier);
}
