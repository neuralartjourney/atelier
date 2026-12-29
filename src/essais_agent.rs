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
    // les deux messages de la personne se suivent : ils partent réunis, le nouveau en dernier
    assert!(personne.last().is_some_and(|t| t.ends_with("Prends plutôt le fichier B")), "le message entre avant la reprise");
    assert!(!agent.coupe.load(Ordering::Relaxed));
}

#[test]
fn une_conversation_supprimee_part_a_la_corbeille_sans_rien_detruire() {
    let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("corbeille");
    let _ = std::fs::remove_dir_all(&dossier);
    std::env::set_var("ATELIER_HOME", &dossier);
    let mut s = Session::nouvelle(std::path::Path::new("C:/projet-essai"));
    s.sauver(&[json!({"role": "user", "content": "Bonjour"})]).unwrap();
    assert!(s.fichier.is_file());
    let c1 = session::mettre_a_la_corbeille(&s.fichier).unwrap();
    assert!(!s.fichier.exists(), "la conversation n'est plus dans la liste");
    assert_eq!(session::charger(&c1).map(|m| m.len()), Some(1), "elle est intacte dans la corbeille");
    // (les essais tournent ensemble et changent ATELIER_HOME chacun : on vérifie le dossier « corbeille », pas sa racine)
    assert!(c1.components().any(|c| c.as_os_str() == "corbeille"));
    // une deuxième du même nom ne remplace pas la première
    s.sauver(&[json!({"role": "user", "content": "Encore"})]).unwrap();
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
    // son propre dossier : les essais tournent ensemble et changent ATELIER_HOME chacun
    agent.session = Session::reprise(&dossier.join("conversation.jsonl"), std::path::Path::new("."));
    agent.messages = vec![
        json!({"role": "user", "content": "Première demande"}),
        json!({"role": "assistant", "content": "Première réponse"}),
        json!({"role": "user", "content": format!("{} rien", entete_rappel())}),   // ajouté par l'appli : pas un point de retour
        json!({"role": "user", "content": "Deuxième demande"}),
        json!({"role": "assistant", "content": "je vérifie je vérifie je vérifie"}),
        json!({"role": "user", "content": "Tu tournes en rond"}),
        json!({"role": "assistant", "content": "je vérifie"}),
    ];
    agent.session.sauver(&agent.messages).unwrap();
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
    // un modèle qui ne lit pas les images ne les reçoit pas : le texte part seul
    assert!(joindre_images(&agent.cfg, "regarde petite.png").0.is_string());
    agent.cfg.images = true;
    let (contenu, ecartees) = joindre_images(&agent.cfg, "regarde petite.png et lourde.png");
    assert!(contenu.is_array());
    assert_eq!(ecartees, ["lourde.png"]);
    agent.messages = vec![json!({"role": "user", "content": contenu})];
    assert_eq!(agent.rembobiner(1, "").as_deref(), Some("regarde petite.png et lourde.png"));
}

#[test]
fn une_image_collee_contre_un_mot_est_jointe_et_annoncee() {
    let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("images-collees");
    std::fs::create_dir_all(&dossier).unwrap();
    let image = dossier.join("a b.png");
    std::fs::write(&image, [1u8; 10]).unwrap();
    let mut cfg = Config::defaut(dossier);
    cfg.images = true;
    let texte = format!("IL ATTAQUE\"{0}\" \"{0}\"", image.display());
    let m = json!({"role": "user", "content": joindre_images(&cfg, &texte).0});
    assert_eq!(m["content"].as_array().unwrap().len(), 3);
    let envoye = etiqueter_images(&m);
    let parties = envoye["content"].as_array().unwrap();
    assert_eq!(parties.len(), 5);
    assert!(parties[1]["text"].as_str().unwrap().contains('1') && parties[3]["text"].as_str().unwrap().contains('2'));
    assert!(parties[2].get("image_url").is_some() && parties[4].get("image_url").is_some());
    let simple = json!({"role": "user", "content": "bonjour"});
    assert_eq!(etiqueter_images(&simple), simple);
}

#[test]
fn read_montre_une_image_si_le_modele_sait_les_lire() {
    let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("images-lues");
    std::fs::create_dir_all(&dossier).unwrap();
    std::fs::write(dossier.join("a.png"), [1u8; 10]).unwrap();
    let mut agent = Agent::nouveau(Config::defaut(dossier));
    let lire = |agent: &mut Agent| tools::executer(&agent.cfg, &mut agent.etat, &agent.http, &agent.annule, "Read", &json!({"file_path": "a.png"}));
    assert!(lire(&mut agent).erreur && agent.etat.image_en_attente.is_none());
    agent.cfg.images = true;
    assert!(!lire(&mut agent).erreur && agent.etat.image_en_attente.is_some());
    // une seule à la fois : la seconde ne remplace pas la première en silence
    assert!(lire(&mut agent).erreur);
}

/// Un faux serveur : `reponses[n]` répond à la n-ième demande (la dernière sert ensuite toujours). « PLEIN » répond
/// que la mémoire du modèle déborde. Renvoie l'adresse et les demandes reçues.
fn serveur_d_essai(reponses: Vec<Value>) -> (String, Arc<Mutex<Vec<Value>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let adresse = format!("http://{}", ecoute.local_addr().unwrap());
    let recues: Arc<Mutex<Vec<Value>>> = Default::default();
    let r = recues.clone();
    std::thread::spawn(move || {
        for mut flux in ecoute.incoming().flatten() {
            let mut lecteur = BufReader::new(flux.try_clone().unwrap());
            let mut longueur = 0usize;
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
            let n = {
                let mut r = r.lock().unwrap();
                r.push(serde_json::from_slice(&corps).unwrap());
                r.len()
            };
            let delta = &reponses[(n - 1).min(reponses.len() - 1)];
            if delta == "PANNE" {
                let _ = write!(flux, "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
                continue;
            }
            if delta == "PLEIN" {
                let m = r#"{"error":{"message":"the request exceeds the available context size"}}"#;
                let _ = write!(flux, "HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{m}", m.len());
                continue;
            }
            let d = json!({"choices": [{"index": 0, "delta": delta, "finish_reason": "stop"}]});
            let _ = write!(flux, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {d}\n\ndata: [DONE]\n\n");
        }
    });
    (adresse, recues)
}

fn agent_d_essai(nom: &str, adresse: String) -> Agent {
    let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join(nom);
    let _ = std::fs::remove_dir_all(&dossier);
    std::fs::create_dir_all(&dossier).unwrap();
    std::env::set_var("ATELIER_HOME", &dossier);
    let mut cfg = Config::defaut(dossier);
    cfg.base_url = adresse;
    cfg.max_context = 32_768;
    Agent::nouveau(cfg)
}

/// Un long travail déjà fait, puis un appel d'outil dont le résultat vient d'arriver.
fn long_travail() -> Vec<Value> {
    let mut m = vec![json!({"role": "user", "content": "Vieille demande"})];
    for i in 0..20 {
        m.push(json!({"role": "assistant", "content": "", "tool_calls": [{"id": format!("a{i}"), "type": "function", "function": {"name": "Read", "arguments": "{}"}}]}));
        m.push(json!({"role": "tool", "tool_call_id": format!("a{i}"), "name": "Read", "content": format!("RESULTAT-{i} {}", "x".repeat(4000))}));
    }
    m
}

#[test]
fn un_resume_garde_l_action_en_cours_et_la_demande_mot_pour_mot() {
    let (adresse, recues) = serveur_d_essai(vec![json!({"content": "NOTE"}), json!({"content": "Fini."})]);
    let mut agent = agent_d_essai("resume-action", adresse);
    agent.demandes = vec!["Ma demande exacte".to_string()];
    agent.etat.taches = vec![tools::Tache { texte: "Lire la touche".into(), etat: "in_progress".into() }];
    let mut messages = long_travail();
    agent.boucle(&mut messages, &mut FacadeMuette, 0).unwrap();
    let recues = recues.lock().unwrap();
    assert_eq!(recues.len(), 2, "un résumé, puis la suite du travail");
    let suite = recues[1]["messages"].as_array().unwrap();
    let resume = suite[1]["content"].as_str().unwrap();
    for attendu in ["NOTE", "Ma demande exacte", "Lire la touche"] {
        assert!(resume.contains(attendu), "{attendu} manque : {resume}");
    }
    assert!(!suite.iter().any(|m| m.to_string().contains("RESULTAT-2 ")), "l'ancien est bien retiré");
    assert!(suite.last().unwrap()["content"].as_str().unwrap().starts_with("RESULTAT-19 "), "le dernier résultat est toujours là");
    // chaque résultat gardé suit l'appel qui l'a demandé
    assert_eq!(suite[2]["role"], "assistant");
    let place: usize = suite[2..].iter().map(taille).sum();
    assert!(place <= 32_768 / 5 * 7 / 2 + 100, "{place}");
}

#[test]
fn un_message_qui_declenche_un_resume_reste_entier() {
    let (adresse, recues) = serveur_d_essai(vec![json!({"content": "NOTE"}), json!({"content": "Fini."})]);
    let mut agent = agent_d_essai("resume-message", adresse);
    agent.messages = long_travail();
    agent.tour("Nouvelle demande précise", &mut FacadeMuette).unwrap();
    let recues = recues.lock().unwrap();
    let suite = recues[1]["messages"].as_array().unwrap();
    assert_eq!(suite.last().unwrap()["content"], "Nouvelle demande précise");
    assert_eq!(suite.iter().filter(|m| m.to_string().contains("Nouvelle demande précise")).count(), 1, "sans doublon");
}

#[test]
fn un_resume_impossible_n_arrete_pas_le_travail() {
    // le résumé revient vide : le travail continue quand même
    // (demandé d'abord avec la liste des outils, puis sans : deux réponses vides)
    let (adresse, recues) = serveur_d_essai(vec![json!({"content": ""}), json!({"content": ""}), json!({"content": "Fini."})]);
    let mut agent = agent_d_essai("resume-rate", adresse);
    let mut messages = long_travail();
    let avant = messages.len();
    assert_eq!(agent.boucle(&mut messages, &mut FacadeMuette, 0).unwrap(), "Fini.");
    assert_eq!((recues.lock().unwrap().len(), messages.len()), (3, avant + 1), "rien n'est perdu");
    {
        let recues = recues.lock().unwrap();
        assert!(recues[0].get("tools").is_some() && recues[1].get("tools").is_none(), "le résumé part d'abord avec les outils du travail");
    }
    // un assistant secondaire dont la mémoire déborde raccourcit ses résultats et finit
    let (adresse, _) = serveur_d_essai(vec![json!("PLEIN"), json!({"content": "Trouvé."})]);
    let mut agent = agent_d_essai("secondaire", adresse);
    assert_eq!(agent.boucle(&mut long_travail(), &mut FacadeMuette, 1).unwrap(), "Trouvé.");
}

#[test]
fn un_resultat_enorme_est_garde_raccourci() {
    let mut m = vec![json!({"role": "user", "content": "a"}), json!({"role": "assistant", "content": "", "tool_calls": []}), json!({"role": "tool", "content": "z".repeat(200_000)})];
    assert_eq!(debut_des_derniers(&m, 10_000), 1);
    faire_tenir(&mut m[1..], 10_000);
    assert!(taille(&m[2]) < 10_200);
}

#[test]
fn seule_une_demande_de_feu_vert_relance_le_travail() {
    for oui in ["Fini pour le radar.\n\nEst-ce que je continue comme ça ?", "C'est fait. **Je continue ?**", "Done. Should I proceed?", "Voulez-vous que je poursuive ?"] {
        assert!(demande_feu_vert(oui), "{oui}");
    }
    for non in ["Tout est fini.", "Quel fichier voulez-vous garder ?", "Je continue demain.", "Je supprime le dossier ?", "Est-ce que je continue ? Non : tout est fini.", ""] {
        assert!(!demande_feu_vert(non), "{non}");
    }
    assert_eq!(Config::defaut(std::path::PathBuf::from(".")).point_etape, 0);
}

#[test]
fn les_consignes_d_un_autre_assistant_ne_sont_pas_lues() {
    let d = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("consignes");
    std::fs::create_dir_all(&d).unwrap();
    for nom in ["CLAUDE.md", "AGENTS.md", "ATELIER.md"] {
        std::fs::write(d.join(nom), "essai").unwrap();
    }
    let lus = fichiers_memoire(&Config::defaut(d.clone()));
    assert!(lus.contains(&d.join("ATELIER.md")) && lus.contains(&d.join("AGENTS.md")));
    assert!(lus.iter().all(|p| !p.ends_with("CLAUDE.md")), "{lus:?}");
}

#[test]
fn un_modele_qui_tourne_en_rond_est_rappele_puis_arrete() {
    let appel = json!({"tool_calls": [{"index": 0, "id": "x", "function": {"name": "Glob", "arguments": "{\"pattern\":\"*.zzz\"}"}}]});
    let (adresse, recues) = serveur_d_essai(vec![appel]);
    let mut agent = agent_d_essai("en-rond", adresse);
    let mut messages = vec![json!({"role": "user", "content": "Cherche"})];
    let fin = agent.boucle(&mut messages, &mut FacadeMuette, 0);
    assert!(fin.is_err(), "le travail s'arrête au lieu de tourner mille fois");
    let recues = recues.lock().unwrap();
    assert_eq!(recues.len(), REPETITIONS_ARRET as usize);
    let rappels = |n: usize| recues[n]["messages"].as_array().unwrap().iter().filter(|m| m.to_string().contains("même appel")).count();
    assert_eq!((rappels(2), rappels(3)), (0, 1), "un rappel après la troisième fois");
}

#[test]
fn un_appel_ecrit_dans_le_texte_est_execute() {
    let ecrit = "Je cherche.\n<tool_call>\n{\"name\": \"Glob\", \"arguments\": {\"pattern\": \"*.zzz\"}}\n</tool_call>";
    let (adresse, _) = serveur_d_essai(vec![json!({"content": ecrit}), json!({"content": "Fini."})]);
    let mut agent = agent_d_essai("appel-en-texte", adresse);
    let mut messages = vec![json!({"role": "user", "content": "Cherche"})];
    assert_eq!(agent.boucle(&mut messages, &mut FacadeMuette, 0).unwrap(), "Fini.");
    assert_eq!(messages[1]["content"], "Je cherche.");
    assert_eq!(messages[2]["role"], "tool", "l'outil a tourné : {messages:?}");
    // un exemple de JSON dans une réponse, ou un outil inconnu, n'est pas un appel
    let connus = vec!["Glob".to_string()];
    assert!(appels_dans_le_texte("Voici : {\"name\": \"Glob\"} par exemple", &connus).is_none());
    assert!(appels_dans_le_texte("<tool_call>{\"name\": \"Inconnu\", \"arguments\": {}}</tool_call>", &connus).is_none());
    // tout le message est l'appel, dans un bloc de code, avec des arguments écrits entre guillemets
    let seul = appels_dans_le_texte("```json\n{\"name\": \"glob\", \"arguments\": \"{\\\"pattern\\\": \\\"a\\\"}\"}\n```", &connus).unwrap();
    assert_eq!(seul.1, vec![("Glob".to_string(), json!({"pattern": "a"}))]);
}

#[test]
fn une_coupure_passagere_du_moteur_est_reessayee() {
    let (adresse, recues) = serveur_d_essai(vec![json!("PANNE"), json!({"content": "Fini."})]);
    let mut agent = agent_d_essai("coupure", adresse);
    let mut messages = vec![json!({"role": "user", "content": "Bonjour"})];
    assert_eq!(agent.boucle(&mut messages, &mut FacadeMuette, 0).unwrap(), "Fini.");
    assert_eq!(recues.lock().unwrap().len(), 2);
}

#[test]
fn deux_messages_de_la_personne_partent_reunis_et_les_gros_arguments_sont_raccourcis() {
    let reunis = reunir_les_suites(vec![
        json!({"role": "user", "content": "un"}),
        json!({"role": "user", "content": [{"type": "text", "text": "deux"}]}),
        json!({"role": "assistant", "content": "ok"}),
        json!({"role": "user", "content": "trois"}),
    ]);
    assert_eq!(reunis.len(), 3);
    assert_eq!(reunis[0]["content"].as_array().unwrap().len(), 2);
    assert_eq!(reunis[2]["content"], "trois");
    let gros = json!({"file_path": "a.txt", "content": "z".repeat(50_000)}).to_string();
    let mut m = json!({"role": "assistant", "content": "", "tool_calls": [{"id": "a", "type": "function", "function": {"name": "Write", "arguments": gros}}]});
    raccourcir_arguments(&mut m, 3000);
    let court = m["tool_calls"][0]["function"]["arguments"].as_str().unwrap();
    assert!(court.len() < 2000 && court.contains("a.txt"), "{}", court.len());
    assert!(serde_json::from_str::<Value>(court).is_ok(), "les arguments restent lisibles");
}
