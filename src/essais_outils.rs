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

#[test]
fn un_fichier_modifie_garde_ses_accents_et_son_encodage() {
    let d = dossier("encodage");
    let cfg = Config::defaut(d.clone());
    let mut etat = EtatOutils::default();
    let mut modifier = |nom: &str, avant: &[u8], vieux: &str, neuf: &str| {
        std::fs::write(d.join(nom), avant).unwrap();
        assert!(!lire(&cfg, &mut etat, &json!({"file_path": nom})).erreur);
        let s = ecrire_ou_modifier(&cfg, &mut etat, "Edit", &json!({"file_path": nom, "old_string": vieux, "new_string": neuf}));
        (s, std::fs::read(d.join(nom)).unwrap())
    };
    // Windows-1252 : « été » reste en un octet par lettre, et une lettre nouvelle s'y range aussi
    let (_, o) = modifier("a.txt", b"\xE9t\xE9 chaud\r\nfin\r\n", "chaud", "très chaud €");
    assert_eq!(o, b"\xE9t\xE9 tr\xE8s chaud \x80\r\nfin\r\n");
    // un caractère inconnu de Windows-1252 : tout passe en UTF-8, sans perte
    let (s, o) = modifier("b.txt", b"\xE9t\xE9", "t", "→");
    assert_eq!(String::from_utf8(o).unwrap(), "é→é");
    assert!(s.texte.contains("UTF-8"), "{}", s.texte);
    // la marque UTF-8 et l'UTF-16 sont gardés
    let (_, o) = modifier("c.ps1", "\u{feff}# été".as_bytes(), "été", "hiver");
    assert_eq!(o, "\u{feff}# hiver".as_bytes());
    let (_, o) = modifier("d.txt", &[0xFF, 0xFE, b'a', 0, 0xE9, 0], "a", "b");
    assert_eq!(o, [0xFF, 0xFE, b'b', 0, 0xE9, 0]);
    // de l'UTF-8 abîmé n'est pas détruit
    let abime = b"\xC3\xA9t\xC3\xA9 \xFF fin";
    let (s, o) = modifier("e.txt", abime, "fin", "suite");
    assert!(s.erreur && o == abime);
    // fins de ligne mélangées : les autres lignes ne bougent pas
    let (_, o) = modifier("f.txt", b"un\r\ndeux\ntrois\r\nquatre\r\n", "trois\nquatre", "3\n4");
    assert_eq!(o, b"un\r\ndeux\n3\r\n4\r\n");
}

#[test]
fn annuler_met_de_cote_ce_qui_a_change_depuis() {
    let d = dossier("annuler");
    std::env::set_var("ATELIER_HOME", d.join("donnees"));
    let cfg = Config::defaut(d.clone());
    let mut etat = EtatOutils::default();
    std::fs::write(d.join("a.txt"), "avant").unwrap();
    lire(&cfg, &mut etat, &json!({"file_path": "a.txt"}));
    assert!(!ecrire_ou_modifier(&cfg, &mut etat, "Write", &json!({"file_path": "a.txt", "content": "modèle"})).erreur);
    std::fs::write(d.join("a.txt"), "la personne").unwrap();
    let (chemin, copie) = annuler_derniere(&mut etat).unwrap();
    assert_eq!(std::fs::read_to_string(chemin).unwrap(), "avant");
    assert_eq!(std::fs::read_to_string(copie.unwrap()).unwrap(), "la personne");
    assert!(annuler_derniere(&mut etat).is_err());
}

#[cfg(windows)]
#[test]
fn un_programme_laisse_en_arriere_plan_ne_bloque_pas() {
    let d = dossier("fond");
    let cfg = Config::defaut(d.clone());
    let debut = Instant::now();
    let s = lancer_commande(&cfg, "Write-Output bonjour; Start-Process -NoNewWindow ping -ArgumentList '-n','25','127.0.0.1'", None, &pas_annule());
    assert!(s.texte.contains("bonjour") && s.texte.contains("arrière-plan"), "{}", s.texte);
    assert!(debut.elapsed() < Duration::from_secs(15), "{:?}", debut.elapsed());
}

#[test]
fn la_recherche_respecte_les_refus_et_le_motif_sur_un_seul_fichier() {
    let d = dossier("refus");
    let mut cfg = Config::defaut(d.clone());
    std::fs::write(d.join("cle.env"), "aiguille\n").unwrap();
    std::fs::write(d.join("a.txt"), "aiguille\n").unwrap();
    cfg.deny = vec!["Read(*.env)".to_string()];
    let s = chercher(&cfg, &json!({"pattern": "aiguille"}), &pas_annule());
    assert!(s.texte.contains("a.txt") && !s.texte.contains("cle.env"), "{}", s.texte);
    let s = chercher(&cfg, &json!({"pattern": "aiguille", "path": "a.txt", "glob": "*.txt"}), &pas_annule());
    assert!(s.texte.contains("a.txt"), "{}", s.texte);
}

#[test]
fn les_caracteres_d_une_page_sont_decodes_une_seule_fois() {
    assert_eq!(html_en_texte("<p>l&#8217;&#xE9;t&#233; &amp;lt; &lt;b&gt;</p>"), "l\u{2019}été &lt; <b>");
}
