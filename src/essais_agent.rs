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
