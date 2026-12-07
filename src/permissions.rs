//! Qui décide : ce que le modèle peut faire seul, ce qui demande l'accord de la personne, ce qui est refusé.

use crate::config::{Config, Mode};
use crate::tools;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Regle {
    pub outil: String,
    pub motif: Option<String>,
}

impl Regle {
    /// « Shell(git status*) », « WebFetch(domaine:exemple.fr) », « Edit ».
    pub fn lire(texte: &str) -> Option<Regle> {
        let t = texte.trim();
        if t.is_empty() {
            return None;
        }
        match t.find('(') {
            Some(i) if t.ends_with(')') => Some(Regle {
                outil: tools::nom_canonique(&t[..i]),
                motif: Some(t[i + 1..t.len() - 1].trim().to_string()),
            }),
            _ => Some(Regle { outil: tools::nom_canonique(t), motif: None }),
        }
    }

    pub fn texte(&self) -> String {
        match &self.motif {
            Some(m) => format!("{}({m})", self.outil),
            None => self.outil.clone(),
        }
    }

    fn couvre(&self, outil: &str, cible: &str) -> bool {
        if self.outil != outil {
            return false;
        }
        let Some(m) = &self.motif else { return true };
        let m = m.strip_prefix("domaine:").or_else(|| m.strip_prefix("domain:")).unwrap_or(m);
        let (m, c) = (m.to_lowercase(), cible.trim().to_lowercase());
        match m.strip_suffix('*') {
            Some(prefixe) => {
                let p = prefixe.trim_end();
                p.is_empty() || c == p || c.starts_with(&format!("{p} "))
            }
            None => c == m,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Toujours {
    /// Ajoute une règle pour la session.
    Regle(Regle),
    /// Passe en « modifications acceptées » pour la session.
    AccepterModifs,
}

#[derive(Clone, Debug)]
pub enum Verdict {
    Autorise,
    Demander { toujours: Option<(String, Toujours)> },
    Refuse(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    Oui,
    OuiToujours,
    Non,
}

pub struct Permissions {
    pub mode: Mode,
    pub allow: Vec<Regle>,
    pub deny: Vec<Regle>,
    pub session: Vec<Regle>,
}

/// Une commande sans enchaînement ni redirection : on peut juger sur ses premiers mots.
pub fn commande_simple(commande: &str) -> bool {
    !commande.contains([';', '|', '&', '`', '>', '<', '\n', '\r', '{', '}']) && !commande.contains("$(") && !commande.contains("@(")
}

const LECTURES: [&str; 22] = [
    "ls", "dir", "pwd", "cat", "type", "get-childitem", "gci", "get-content", "gc", "get-location", "get-date",
    "select-string", "test-path", "whoami", "hostname", "where.exe", "get-item", "resolve-path", "tree", "get-filehash",
    "get-command", "findstr",
];
const GIT_LECTURES: [&str; 8] = ["status", "diff", "log", "show", "rev-parse", "ls-files", "blame", "describe"];
const A_DEUX_MOTS: [&str; 16] = [
    "git", "cargo", "npm", "pnpm", "yarn", "dotnet", "python", "py", "pip", "uv", "docker", "go", "gh", "winget", "node", "rustup",
];

/// Une commande connue pour ne faire que lire.
pub fn commande_de_lecture(commande: &str) -> bool {
    if !commande_simple(commande) {
        return false;
    }
    let mots: Vec<String> = commande.split_whitespace().map(str::to_lowercase).collect();
    match mots.first().map(String::as_str) {
        Some("git") => mots.get(1).is_some_and(|m| GIT_LECTURES.contains(&m.as_str())),
        Some(m) => LECTURES.contains(&m),
        None => false,
    }
}

/// Les premiers mots d'une commande, pour proposer « ne plus demander pour… ».
pub fn prefixe_commande(commande: &str) -> Option<String> {
    if !commande_simple(commande) {
        return None;
    }
    let mots: Vec<&str> = commande.split_whitespace().collect();
    let premier = *mots.first()?;
    if A_DEUX_MOTS.contains(&premier.to_lowercase().as_str()) {
        if let Some(second) = mots.get(1).filter(|m| !m.starts_with('-')) {
            return Some(format!("{premier} {second}"));
        }
    }
    Some(premier.to_string())
}

impl Permissions {
    pub fn nouvelles(cfg: &Config) -> Permissions {
        Permissions {
            mode: cfg.mode,
            allow: cfg.allow.iter().filter_map(|r| Regle::lire(r)).collect(),
            deny: cfg.deny.iter().filter_map(|r| Regle::lire(r)).collect(),
            session: Vec::new(),
        }
    }

    fn cible(cfg: &Config, outil: &str, args: &Value) -> String {
        let s = |n: &str| args.get(n).and_then(Value::as_str).unwrap_or("").to_string();
        match outil {
            "Shell" => s("command"),
            "WebFetch" => tools::domaine(&s("url")),
            "Read" | "Write" | "Edit" => tools::resoudre(cfg, &s("file_path")).to_string_lossy().to_string(),
            // Un clic ou une frappe vise un programme : c'est lui que les règles nomment.
            "Click" | "Type" => crate::ecran::programme_vise(outil, args),
            _ => String::new(),
        }
    }

    fn permis_par_regle(&self, outil: &str, cible: &str) -> bool {
        // Une règle sur une commande ne vaut que pour une commande sans enchaînement.
        if outil == "Shell" && !commande_simple(cible) {
            return self.allow.iter().chain(&self.session).any(|r| r.outil == outil && r.motif.is_none());
        }
        self.allow.iter().chain(&self.session).any(|r| r.couvre(outil, cible))
    }

    pub fn decider(&self, cfg: &Config, outil: &str, args: &Value) -> Verdict {
        match self.decider_normalement(cfg, outil, args) {
            // Mode sans question : ce qui demanderait un accord est refusé d'office.
            Verdict::Demander { .. } if self.mode == Mode::SansQuestion => Verdict::Refuse(
                t!("Mode sans question : cette action n'est pas permise d'avance, elle est donc refusée. Continuez sans elle ou dites à la personne ce qu'il faudrait autoriser.")
                    .to_string(),
            ),
            autre => autre,
        }
    }

    fn decider_normalement(&self, cfg: &Config, outil: &str, args: &Value) -> Verdict {
        let cible = Self::cible(cfg, outil, args);
        if let Some(r) = self.deny.iter().find(|r| r.couvre(outil, &cible)) {
            return Verdict::Refuse(t!("Refusé par la règle « {regle} » des réglages.", regle = r.texte()));
        }
        match outil {
            "Read" | "Glob" | "Grep" | "TodoWrite" | "Agent" => return Verdict::Autorise,
            _ => {}
        }
        let lecture = outil == "Shell" && commande_de_lecture(&cible);
        if self.mode == Mode::Plan && !lecture && outil != "WebFetch" && outil != "Screenshot" {
            return Verdict::Refuse(
                t!("Mode plan : seules les lectures sont permises. Présentez votre plan à la personne, elle changera de mode pour l'exécuter.")
                    .to_string(),
            );
        }
        if self.mode == Mode::ToutAutoriser || lecture {
            return Verdict::Autorise;
        }
        match outil {
            "Write" | "Edit" => {
                let chemin = tools::resoudre(cfg, args.get("file_path").and_then(Value::as_str).unwrap_or(""));
                if !tools::dans_les_dossiers(cfg, &chemin) {
                    // Hors du dossier de travail : toujours demander, sans raccourci.
                    return Verdict::Demander { toujours: None };
                }
                if self.mode == Mode::AccepteModifs || self.permis_par_regle(outil, &cible) {
                    return Verdict::Autorise;
                }
                Verdict::Demander {
                    toujours: Some((
                        t!("Oui, et accepter les modifications de fichiers jusqu'à la fin de la session").to_string(),
                        Toujours::AccepterModifs,
                    )),
                }
            }
            "Shell" => {
                if self.permis_par_regle(outil, &cible) {
                    return Verdict::Autorise;
                }
                let toujours = prefixe_commande(&cible).map(|p| {
                    (
                        t!("Oui, et ne plus demander pour les commandes « {p} … » pendant la session", p = p),
                        Toujours::Regle(Regle { outil: "Shell".to_string(), motif: Some(format!("{p}*")) }),
                    )
                });
                Verdict::Demander { toujours }
            }
            "WebFetch" => {
                if self.permis_par_regle(outil, &cible) {
                    return Verdict::Autorise;
                }
                Verdict::Demander {
                    toujours: Some((
                        t!("Oui, et ne plus demander pour le site {cible} pendant la session", cible = cible),
                        Toujours::Regle(Regle { outil: "WebFetch".to_string(), motif: Some(format!("domaine:{cible}")) }),
                    )),
                }
            }
            "Screenshot" => {
                if self.permis_par_regle(outil, &cible) {
                    return Verdict::Autorise;
                }
                Verdict::Demander {
                    toujours: Some((
                        t!("Oui, et ne plus demander pour les captures d'écran pendant la session").to_string(),
                        Toujours::Regle(Regle { outil: "Screenshot".to_string(), motif: None }),
                    )),
                }
            }
            "Click" | "Type" => {
                // Les deux gestes partagent une même règle, « Screen(programme) » : autoriser une fenêtre, c'est
                // autoriser d'y cliquer et d'y taper.
                if !cible.is_empty() && self.permis_par_regle("Screen", &cible) {
                    return Verdict::Autorise;
                }
                let toujours = (!cible.is_empty()).then(|| {
                    (
                        t!("Oui, et ne plus demander pour le programme {programme} pendant la session", programme = cible),
                        Toujours::Regle(Regle { outil: "Screen".to_string(), motif: Some(cible.clone()) }),
                    )
                });
                Verdict::Demander { toujours }
            }
            _ => Verdict::Demander { toujours: None },
        }
    }

    pub fn retenir(&mut self, t: &Toujours) {
        match t {
            Toujours::Regle(r) => {
                if !self.session.contains(r) {
                    self.session.push(r.clone());
                }
            }
            Toujours::AccepterModifs => {
                if self.mode == Mode::Normal {
                    self.mode = Mode::AccepteModifs;
                }
            }
        }
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn lectures_et_prefixes() {
        assert!(commande_de_lecture("git status"));
        assert!(commande_de_lecture("Get-ChildItem src"));
        assert!(!commande_de_lecture("git status; del x"));
        assert!(!commande_de_lecture("git push"));
        assert_eq!(prefixe_commande("cargo build --release").as_deref(), Some("cargo build"));
        assert_eq!(prefixe_commande("dir | sort"), None);
    }

    #[test]
    fn gestes_a_l_ecran() {
        let mut cfg = Config::defaut(std::path::PathBuf::from("C:\\projet"));
        let clic = serde_json::json!({"x": 10, "y": 10});
        // En mode normal, photographier, cliquer et taper demandent l'accord.
        let p = Permissions::nouvelles(&cfg);
        assert!(matches!(p.decider(&cfg, "Screenshot", &serde_json::json!({})), Verdict::Demander { toujours: Some(_) }));
        assert!(matches!(p.decider(&cfg, "Click", &clic), Verdict::Demander { .. }));
        assert!(matches!(p.decider(&cfg, "Type", &serde_json::json!({"text": "a"})), Verdict::Demander { .. }));
        // En mode plan, on peut demander à voir l'écran, mais aucun geste n'est permis.
        cfg.mode = Mode::Plan;
        let p = Permissions::nouvelles(&cfg);
        assert!(matches!(p.decider(&cfg, "Screenshot", &serde_json::json!({})), Verdict::Demander { .. }));
        assert!(matches!(p.decider(&cfg, "Click", &clic), Verdict::Refuse(_)));
        assert!(matches!(p.decider(&cfg, "Type", &serde_json::json!({"text": "a"})), Verdict::Refuse(_)));
        // Une règle « Screen(programme) » s'écrit et se relit.
        let regle = Regle::lire("Screen(notepad.exe)").unwrap();
        assert_eq!(regle.texte(), "Screen(notepad.exe)");
        assert!(regle.couvre("Screen", "Notepad.exe"));
        assert!(!regle.couvre("Screen", "cmd.exe"));
    }

    #[test]
    fn mode_sans_question() {
        // Le mode « dontAsk » refuse au lieu de demander.
        let mut cfg = Config::defaut(std::path::PathBuf::from("C:\\projet"));
        cfg.mode = Mode::depuis("dontAsk").unwrap();
        cfg.allow = vec!["Shell(cargo build*)".to_string()];
        let p = Permissions::nouvelles(&cfg);
        let cmd = |c: &str| serde_json::json!({"command": c});
        assert!(matches!(p.decider(&cfg, "Shell", &cmd("cargo build")), Verdict::Autorise));
        assert!(matches!(p.decider(&cfg, "Shell", &cmd("git status")), Verdict::Autorise));
        assert!(matches!(p.decider(&cfg, "Shell", &cmd("cargo publish")), Verdict::Refuse(_)));
        assert!(matches!(p.decider(&cfg, "Write", &serde_json::json!({"file_path": "a.txt"})), Verdict::Refuse(_)));
        assert!(matches!(p.decider(&cfg, "Read", &serde_json::json!({"file_path": "a.txt"})), Verdict::Autorise));
        assert!(Mode::depuis("auto").is_none());
    }

    #[test]
    fn regles() {
        let r = Regle::lire("Shell(cargo build*)").unwrap();
        assert!(r.couvre("Shell", "cargo build --release"));
        assert!(!r.couvre("Shell", "cargo buildx"));
        assert!(!r.couvre("Shell", "cargo test"));
        let w = Regle::lire("WebFetch(domaine:exemple.fr)").unwrap();
        assert!(w.couvre("WebFetch", "exemple.fr"));
    }
}
