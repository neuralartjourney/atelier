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
