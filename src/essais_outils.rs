//! Essais des outils : ils vérifient les limites décrites dans le mode d'emploi.

use super::*;

/// Un dossier d'essai neuf, rangé dans le dossier de construction de l'appli.
fn dossier(nom: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join(format!("{nom}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn pas_annule() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

#[test]
fn un_gros_fichier_se_lit_par_morceaux() {
    let d = dossier("gros");
    let cfg = Config::defaut(d.clone());
    let ligne = "0123456789".repeat(9);
    let contenu: String = (0..3200).map(|i| format!("{i} {ligne}\n")).collect();
    assert!(contenu.len() as u64 > LECTURE_OCTETS_MAX);
    std::fs::write(d.join("gros.txt"), &contenu).unwrap();
    let mut etat = EtatOutils::default();
    // D'un bloc : refusé, avec la limite de 262144 octets.
    let s = lire(&cfg, &mut etat, &json!({"file_path": "gros.txt"}));
    assert!(s.erreur && s.texte.contains("262144"), "{}", s.texte);
    // Par morceaux : accepté.
    let s = lire(&cfg, &mut etat, &json!({"file_path": "gros.txt", "offset": 3000, "limit": 5}));
    assert!(!s.erreur, "{}", s.texte);
    assert!(s.texte.contains("  3000\t2999 "));
    assert_eq!(s.texte.lines().filter(|l| l.contains('\t')).count(), 5);
}

#[test]
fn la_recherche_suit_les_regles_de_l_original() {
    let d = dossier("recherche");
    let cfg = Config::defaut(d.clone());
    std::fs::create_dir_all(d.join(".svn")).unwrap();
    std::fs::create_dir_all(d.join(".cache")).unwrap();
    std::fs::write(d.join(".svn").join("a.txt"), "aiguille\n").unwrap();
    std::fs::write(d.join(".cache").join("b.txt"), "aiguille\n").unwrap();
    let beaucoup: String = (0..300).map(|i| format!("aiguille {i}\n")).collect();
    std::fs::write(d.join("c.txt"), &beaucoup).unwrap();
    std::fs::write(d.join("d.txt"), "debut {\n  milieu\n}\nautre\n").unwrap();
    let a = pas_annule();

    // Les dossiers de suivi de versions sont exclus, les autres dossiers cachés sont fouillés.
    let s = chercher(&cfg, &json!({"pattern": "aiguille"}), &a);
    assert!(!s.texte.contains(".svn"), "{}", s.texte);
    assert!(s.texte.contains(".cache"), "{}", s.texte);

    // 250 lignes par défaut ; 0 pour tout ; offset pour la suite.
    let compte = |args: Value| chercher(&cfg, &args, &a).texte.lines().filter(|l| l.contains("c.txt:")).count();
    assert_eq!(compte(json!({"pattern": "aiguille", "path": "c.txt", "output_mode": "content"})), 250);
    // (avec 0 la liste n'est plus coupée à 250 ; seul le plafond de 30000 caractères peut encore la raccourcir)
    let tout = chercher(&cfg, &json!({"pattern": "aiguille", "path": "c.txt", "output_mode": "content", "head_limit": 0}), &a);
    assert!(!tout.texte.contains("liste coupée"), "{}", tout.apercu);
    assert_eq!(tout.apercu, "300 lignes");
    assert_eq!(compte(json!({"pattern": "aiguille", "path": "c.txt", "output_mode": "content", "offset": 250})), 50);
    assert_eq!(compte(json!({"pattern": "aiguille", "path": "c.txt", "output_mode": "content", "head_limit": 10, "offset": 5})), 10);

    // Sur plusieurs lignes : le point traverse les sauts de ligne.
    let s = chercher(&cfg, &json!({"pattern": r"\{.*\}", "path": "d.txt", "output_mode": "content"}), &a);
    assert!(s.texte.contains("Aucun résultat"), "{}", s.texte);
    let s = chercher(&cfg, &json!({"pattern": r"\{.*\}", "path": "d.txt", "output_mode": "content", "multiline": true}), &a);
    assert_eq!(s.texte.lines().count(), 3, "{}", s.texte);
}

#[test]
fn la_liste_de_fichiers_est_limitee_a_cent() {
    let d = dossier("liste");
    let cfg = Config::defaut(d.clone());
    for i in 0..130 {
        std::fs::write(d.join(format!("f{i}.txt")), "x").unwrap();
    }
    let s = lister(&cfg, &json!({"pattern": "*.txt"}), &pas_annule());
    assert_eq!(s.texte.lines().filter(|l| l.ends_with(".txt")).count(), LISTE_MAX);
    assert!(s.texte.contains("100 premiers sur 130"), "{}", s.texte);
}

#[test]
fn le_delai_d_une_commande_est_borne() {
    let d = dossier("delai");
    let mut cfg = Config::defaut(d.clone());
    assert_eq!(cfg.shell_delai_defaut_ms, 120_000);
    assert_eq!(cfg.shell_delai_max_ms, 600_000);
    assert_eq!(cfg.shell_sortie_max, 30_000);
    // Le délai demandé ne dépasse jamais le délai maximal : la commande est arrêtée.
    cfg.shell_delai_defaut_ms = 1_500;
    cfg.shell_delai_max_ms = 1_500;
    let debut = Instant::now();
    let s = lancer_commande(&cfg, "Start-Sleep -Seconds 20", Some(600_000), &pas_annule());
    assert!(s.erreur && s.texte.contains("délai"), "{}", s.texte);
    assert!(debut.elapsed() < Duration::from_secs(12));
}
