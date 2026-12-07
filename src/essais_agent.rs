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
