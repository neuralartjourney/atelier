//! Essais des accords : ce qu'une commande peut cacher ne passe pas sans la personne.

use super::*;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

fn base(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("atelier-essai-accord-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("projet")).unwrap();
    std::fs::write(d.join("secret.txt"), "hors du dossier").unwrap();
    d
}

fn commande(cfg: &Config, p: &Permissions, c: &str) -> Verdict {
    p.decider(cfg, "Shell", &json!({"command": c}))
}

#[cfg(windows)]
#[test]
fn une_lecture_ne_cache_pas_un_fichier_d_ailleurs() {
    let d = base("lectures");
    let cfg = Config::defaut(d.join("projet"));
    let p = Permissions::nouvelles(&cfg);
    let s = d.join("secret.txt").display().to_string();
    for c in [
        format!("Get-Content {s}"),
        format!("Get-Content a.txt,{s}"),
        format!("Get-Content -Path:{s}"),
        format!("Get-Content FileSystem::{s}"),
        format!("Select-String mot {s}"),
        "Get-Content Env:JETON".to_string(),
        "Get-Item HKCU:\\Environment".to_string(),
        "Get-Content -Path:\\\\serveur.invalid\\p\\a.txt".to_string(),
        "dir a.txt,\\\\serveur.invalid\\p".to_string(),
    ] {
        assert!(matches!(commande(&cfg, &p, &c), Verdict::Demander { .. }), "{c} doit demander l'accord");
    }
    // le travail ordinaire n'est pas gêné
    for c in ["Get-Content a.txt", "Get-Content -Path:a.txt", "Get-Content a.txt,b.txt", "Select-String TODO: a.txt", "Select-String Foo::bar a.txt", "dir", "Get-Date -Format HH:mm", "git log --format=%h", "git show HEAD:a.txt"] {
        assert!(matches!(commande(&cfg, &p, c), Verdict::Autorise), "{c} doit passer sans question");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(windows)]
#[test]
fn un_fichier_interdit_l_est_par_tous_les_chemins() {
    let d = base("interdit");
    let mut cfg = Config::defaut(d.join("projet"));
    std::fs::write(cfg.cwd.join(".env"), "x").unwrap();
    cfg.deny = vec!["Read(.env)".into()];
    let p = Permissions::nouvelles(&cfg);
    for c in ["Get-Content .env", "Get-Content a.txt,.env", "Get-Content -Path:.env", "git show HEAD:.env"] {
        assert!(matches!(commande(&cfg, &p, c), Verdict::Refuse(_)), "{c}");
    }
    assert!(matches!(commande(&cfg, &p, "Get-Content .en*"), Verdict::Demander { .. }));
    assert!(matches!(p.decider(&cfg, "Browser", &json!({"action": "open", "url": ".env"})), Verdict::Refuse(_)));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn les_reglages_de_git_sont_juges_un_par_un() {
    let ordinaire = "[core]\n\trepositoryformatversion = 0\n\tfilemode = false\n\tbare = false\n\tignorecase = true\n[remote \"origin\"]\n\turl = https://exemple.org/x.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n[branch \"main\"]\n\tremote = origin\n\tmerge = refs/heads/main\n; note\n";
    assert!(config_git_sure(ordinaire));
    for piege in [
        "[core]\n\tfsmonitor = x", "[core] fsmonitor = x", "[diff \"x\"]\n\tcommand = x", "[gpg]\n\tprogram = x", "[log]\n\tshowSignature = true", "[include]\n\tpath = x", "[filter \"x\"]\n\tclean = x",
        "[alias]\n\ts = !x", "[core]\n\tsshCommand = x", "[remote \"a]b\"] vcs = x", "[inconnu]\n\ta = b", "[core",
    ] {
        assert!(!config_git_sure(&format!("{ordinaire}{piege}\n")), "{piege}");
    }
}

#[test]
fn un_depot_piege_demande_l_accord() {
    let d = base("depot");
    let r = d.join("projet");
    let git = |a: &[&str]| Command::new("git").current_dir(&r).args(a).output().is_ok_and(|s| s.status.success());
    if !git(&["init", "-q"]) {
        return;
    }
    let cfg = Config::defaut(r.clone());
    let p = Permissions::nouvelles(&cfg);
    assert!(matches!(commande(&cfg, &p, "git status"), Verdict::Autorise), "un dépôt neuf ne gêne pas");
    let demande = |quoi: &str| assert!(matches!(commande(&cfg, &p, "git status"), Verdict::Demander { .. }), "{quoi}");
    std::fs::write(r.join(".git").join("config.worktree"), "").unwrap();
    demande("réglages à part");
    std::fs::remove_file(r.join(".git").join("config.worktree")).unwrap();
    std::fs::create_dir_all(r.join(".git").join("hooks")).unwrap();
    std::fs::write(r.join(".git").join("hooks").join("post-index-change"), "x").unwrap();
    demande("crochet lancé par une lecture");
    std::fs::rename(r.join(".git"), r.join("depot")).unwrap();
    let nu = Config::defaut(r.join("depot"));
    assert!(matches!(commande(&nu, &Permissions::nouvelles(&nu), "git status"), Verdict::Demander { .. }), "dépôt sans dossier .git");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn un_fichier_protege_l_est_sous_tous_ses_noms() {
    for c in [".git/hooks/pre-commit", ".git./hooks/x", ".git::$INDEX_ALLOCATION/hooks/x", ".GIT /config", ".atelier./settings.json", "ATELIER.md.", "AGENTS.md ", "agents.md::$DATA"] {
        assert!(chemin_protege(Path::new(c)), "{c}");
    }
    for c in ["src/main.rs", ".gitignore", "atelier.rs", "docs/agents.md.txt"] {
        assert!(!chemin_protege(Path::new(c)), "{c}");
    }
}

#[test]
fn ne_plus_demander_reste_etroit() {
    for c in ["cmd /c dir", "powershell -File a.ps1", "Remove-Item a.txt", "git -C . status", "git push", "git reset", "python -m pytest", "python -c x", "npm publish", "C:\\Windows\\System32\\cmd.exe /c dir", "copy a b"] {
        assert_eq!(prefixe_commande(c), None, "{c}");
    }
    assert_eq!(prefixe_commande("cargo test --all").as_deref(), Some("cargo test"));
    assert_eq!(prefixe_commande("git add .").as_deref(), Some("git add"));
}

#[cfg(windows)]
#[test]
fn une_jonction_ne_mene_pas_hors_du_dossier() {
    let d = base("jonction");
    std::fs::create_dir_all(d.join("ailleurs")).unwrap();
    let mut cfg = Config::defaut(d.join("projet"));
    let lien = cfg.cwd.join("lien");
    assert!(Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&lien).arg(d.join("ailleurs")).output().unwrap().status.success());
    cfg.mode = Mode::AccepteModifs;
    let p = Permissions::nouvelles(&cfg);
    assert!(matches!(p.decider(&cfg, "Read", &json!({"file_path": "lien/b.txt"})), Verdict::Demander { .. }));
    assert!(matches!(p.decider(&cfg, "Write", &json!({"file_path": "lien/neuf.txt"})), Verdict::Demander { .. }));
    assert!(matches!(p.decider(&cfg, "Write", &json!({"file_path": "sous/neuf.txt"})), Verdict::Autorise));
    // le lien d'abord, seul : l'effacement qui suit ne passe pas par lui
    std::fs::remove_dir(&lien).unwrap();
    let _ = std::fs::remove_dir_all(&d);
}
