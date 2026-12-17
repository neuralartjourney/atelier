//! Essais de la boucle de travail : le seuil du résumé automatique suit la règle décrite dans le mode d'emploi.

use super::*;

#[test]
fn seuil_du_resume_automatique() {
    let mut cfg = Config::defaut(std::path::PathBuf::from("."));
    cfg.max_context = 131_072;
    // mémoire - place de la réponse (20000 au plus) - 13000
    assert_eq!(seuil_compactage(&cfg), 98_072);
    cfg.max_tokens = Some(8_000);
    assert_eq!(seuil_compactage(&cfg), 110_072);
    cfg.max_tokens = Some(64_000);
    assert_eq!(seuil_compactage(&cfg), 98_072);
    // un pourcentage réglé ne peut que l'abaisser
    cfg.compact_pct = Some(50.0);
    assert_eq!(seuil_compactage(&cfg), 55_536);
    cfg.compact_pct = Some(99.0);
    assert_eq!(seuil_compactage(&cfg), 98_072);
    // petit modèle : jamais sous la moitié
    cfg.compact_pct = None;
    cfg.max_context = 32_768;
    assert_eq!(seuil_compactage(&cfg), 16_384);
}

#[test]
fn un_message_ecrit_pendant_le_travail_entre_dans_la_conversation() {
    // Les données de l'essai vont dans le dossier des essais, pas dans celui de la personne.
    let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("suite");
    std::env::set_var("ATELIER_HOME", &dossier);
    let mut agent = Agent::nouveau(Config::defaut(std::path::PathBuf::from(".")));
    let mut messages = vec![json!({"role": "user", "content": "Première demande"})];
    // Rien n'attend : rien ne change.
    assert!(!agent.glisser(&mut messages));
    assert_eq!(messages.len(), 1);
    // La personne écrit deux fois pendant le travail : les deux messages entrent dans l'ordre, et la file se vide.
    agent.suite.lock().unwrap().push_back("Attends, prends plutôt le fichier B".to_string());
    agent.suite.lock().unwrap().push_back("Et réponds en anglais".to_string());
    assert!(agent.glisser(&mut messages));
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[1]["content"], "Attends, prends plutôt le fichier B");
    assert_eq!(messages[2]["content"], "Et réponds en anglais");
    assert!(agent.suite.lock().unwrap().is_empty());
}

/// Une façade d'essai : tout est permis, rien n'est affiché.
struct FacadeMuette;
impl Facade for FacadeMuette {
    fn emettre(&mut self, _ev: Ev) {}
    fn demander(&mut self, _d: Demande) -> Decision {
        Decision::Oui
    }
}

#[test]
fn envoyer_maintenant_coupe_la_reflexion_et_reprend_avec_le_message() {
    use std::io::{BufRead, BufReader, Read, Write};
    let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("maintenant");
    std::env::set_var("ATELIER_HOME", &dossier);
    // Faux serveur : la 1re demande réfléchit pendant 20 s (sauf si on raccroche), la 2e répond aussitôt.
    let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let adresse = format!("http://{}", ecoute.local_addr().unwrap());
    let recues: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let r = recues.clone();
    std::thread::spawn(move || {
        for flux in ecoute.incoming().flatten() {
            let r = r.clone();
            std::thread::spawn(move || {
                let mut flux = flux;
                let mut lecteur = BufReader::new(flux.try_clone().unwrap());
                let mut ligne = String::new();
                let mut longueur = 0usize;
                let _ = lecteur.read_line(&mut ligne);
                loop {
                    let mut l = String::new();
                    if lecteur.read_line(&mut l).unwrap_or(0) == 0 || l.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = l.to_lowercase().strip_prefix("content-length:") {
                        longueur = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut corps = vec![0u8; longueur];
                let _ = lecteur.read_exact(&mut corps);
                let numero = {
                    let mut r = r.lock().unwrap();
                    r.push(serde_json::from_slice::<Value>(&corps).unwrap_or(Value::Null));
                    r.len()
                };
                let _ = write!(flux, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
                let morceau = |d: Value, fin: Option<&str>| json!({"choices": [{"index": 0, "delta": d, "finish_reason": fin}]});
                if numero == 1 {
                    for _ in 0..200 {
                        if write!(flux, "data: {}\n\n", morceau(json!({"reasoning_content": "je réfléchis "}), None)).is_err() || flux.flush().is_err() {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
                let _ = write!(flux, "data: {}\n\n", morceau(json!({"content": "Compris, je prends le fichier B."}), None));
                let _ = write!(flux, "data: {}\n\ndata: [DONE]\n\n", morceau(json!({}), Some("stop")));
            });
        }
    });
    let mut cfg = Config::defaut(std::path::PathBuf::from("."));
    cfg.base_url = adresse;
    let mut agent = Agent::nouveau(cfg);
    // pendant la réflexion, la personne écrit et clique « Maintenant »
    let (suite, coupe, genere) = (agent.suite.clone(), agent.coupe.clone(), agent.genere.clone());
    std::thread::spawn(move || {
        while !genere.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
        suite.lock().unwrap().push_back("Prends plutôt le fichier B".to_string());
        coupe.store(true, Ordering::Relaxed);
    });
    let debut = std::time::Instant::now();
    let reponse = agent.tour("Corrige le fichier A", &mut FacadeMuette).unwrap();
    assert_eq!(reponse, "Compris, je prends le fichier B.");
    assert!(debut.elapsed() < std::time::Duration::from_secs(8), "la réflexion a été coupée, pas attendue jusqu'au bout");
    let recues = recues.lock().unwrap();
    assert_eq!(recues.len(), 2);
    let messages = recues[1]["messages"].as_array().unwrap();
    let personne: Vec<&str> = messages.iter().filter(|m| m["role"] == "user").filter_map(|m| m["content"].as_str()).collect();
    assert!(personne.iter().any(|t| t.contains("Corrige le fichier A")));
    assert_eq!(personne.last(), Some(&"Prends plutôt le fichier B"), "le message entre avant la reprise");
    assert!(!agent.coupe.load(Ordering::Relaxed));
}

#[test]
fn une_conversation_supprimee_part_a_la_corbeille_sans_rien_detruire() {
    let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("corbeille");
    let _ = std::fs::remove_dir_all(&dossier);
    std::env::set_var("ATELIER_HOME", &dossier);
    let s = Session::nouvelle(std::path::Path::new("C:/projet-essai"));
    s.sauver(&[json!({"role": "user", "content": "Bonjour"})]);
    assert!(s.fichier.is_file());
    let c1 = session::mettre_a_la_corbeille(&s.fichier).unwrap();
    assert!(!s.fichier.exists(), "la conversation n'est plus dans la liste");
    assert_eq!(session::charger(&c1).map(|m| m.len()), Some(1), "elle est intacte dans la corbeille");
    // (les essais tournent ensemble et changent ATELIER_HOME chacun : on vérifie le dossier « corbeille », pas sa racine)
    assert!(c1.components().any(|c| c.as_os_str() == "corbeille"));
    // une deuxième du même nom ne remplace pas la première
    s.sauver(&[json!({"role": "user", "content": "Encore"})]);
    let c2 = session::mettre_a_la_corbeille(&s.fichier).unwrap();
    assert_ne!(c1, c2);
    assert!(c1.is_file() && c2.is_file());
}

#[test]
fn rembobiner_coupe_avant_le_message_et_garde_une_copie_complete() {
    let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("rembobiner");
    let _ = std::fs::remove_dir_all(&dossier);
    std::env::set_var("ATELIER_HOME", &dossier);
    let mut agent = Agent::nouveau(Config::defaut(std::path::PathBuf::from(".")));
    agent.messages = vec![
        json!({"role": "user", "content": "Première demande"}),
        json!({"role": "assistant", "content": "Première réponse"}),
        json!({"role": "user", "content": format!("{} rien", entete_rappel())}),   // ajouté par l'appli : pas un point de retour
        json!({"role": "user", "content": "Deuxième demande"}),
        json!({"role": "assistant", "content": "je vérifie je vérifie je vérifie"}),
        json!({"role": "user", "content": "Tu tournes en rond"}),
        json!({"role": "assistant", "content": "je vérifie"}),
    ];
    agent.session.sauver(&agent.messages);
    // revenir avant le 2e message de la personne : il revient, et tout ce qui suit disparaît
    assert_eq!(agent.rembobiner(2, "Deuxième demande").as_deref(), Some("Deuxième demande"));
    assert_eq!(agent.messages.len(), 3);
    assert_eq!(agent.messages[1]["content"], "Première réponse");
    assert_eq!(session::charger(&agent.session.fichier).map(|m| m.len()), Some(3), "la conversation enregistrée est coupée aussi");
    // la version complète est gardée à côté
    let copies: Vec<_> = std::fs::read_dir(agent.session.fichier.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains("-avant-rembobinage-"))
        .collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(session::charger(&copies[0].path()).map(|m| m.len()), Some(7));
    // un numéro hors liste ne change rien
    assert!(agent.rembobiner(9, "").is_none());
    assert_eq!(agent.messages.len(), 3);
    // revenir avant le tout premier message : conversation neuve
    assert_eq!(agent.rembobiner(1, "Première demande").as_deref(), Some("Première demande"));
    assert!(agent.messages.is_empty());
}

#[test]
fn interrompre_marche_meme_si_le_serveur_se_tait() {
    // Un serveur qui accepte la demande et ne répond rien (LM Studio tant qu'il lit la conversation).
    let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let adresse = format!("http://{}", ecoute.local_addr().unwrap());
    std::thread::spawn(move || {
        let _gardes: Vec<_> = ecoute.incoming().flatten().collect();
    });
    let annule = Arc::new(AtomicBool::new(false));
    let a = annule.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        a.store(true, Ordering::Relaxed);
    });
    let debut = std::time::Instant::now();
    let r = api::discuter(&api::agent_http(Duration::from_secs(60)), &adresse, &json!({"messages": []}), &annule, &mut |_| {});
    assert!(matches!(r, Err(ErreurApi::Annule)));
    assert!(debut.elapsed() < Duration::from_secs(3));
}

#[test]
fn une_image_trop_lourde_est_signalee_et_le_texte_rendu_est_propre() {
    let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("images");
    std::fs::create_dir_all(&dossier).unwrap();
    std::env::set_var("ATELIER_HOME", &dossier);
    std::fs::write(dossier.join("petite.png"), [1u8; 10]).unwrap();
    std::fs::File::create(dossier.join("lourde.png")).unwrap().set_len(IMAGE_OCTETS_MAX + 1).unwrap();
    let mut agent = Agent::nouveau(Config::defaut(dossier));
    let (contenu, ecartees) = joindre_images(&agent.cfg, "regarde petite.png et lourde.png");
    assert!(contenu.is_array());
    assert_eq!(ecartees, ["lourde.png"]);
    agent.messages = vec![json!({"role": "user", "content": contenu})];
    assert_eq!(agent.rembobiner(1, "").as_deref(), Some("regarde petite.png et lourde.png"));
}
