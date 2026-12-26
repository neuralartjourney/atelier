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
        if matches!(outil, "Read" | "Write" | "Edit") {
            return chemin_couvert(m, cible);
        }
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

/// Un chemin et un motif de règle : « C:\\secret\\* » (tout ce qui est dessous), « *.env », « src/* » (où que ce soit).
fn chemin_couvert(motif: &str, chemin: &str) -> bool {
    let (m, c) = (motif.replace('\\', "/"), chemin.trim().replace('\\', "/"));
    if m.to_lowercase() == c.to_lowercase() {
        return true;
    }
    let absolu = m.contains(':') || m.starts_with('/') || m.starts_with("**");
    let m = if absolu { m } else { format!("**/{m}") };
    globset::GlobBuilder::new(&m).case_insensitive(true).build().is_ok_and(|g| g.compile_matcher().is_match(&c))
}

/// Les règles qui interdisent de lire certains fichiers : la recherche dans les fichiers (Grep) les suit aussi.
pub fn lectures_interdites(cfg: &Config) -> Vec<Regle> {
    cfg.deny.iter().filter_map(|r| Regle::lire(r)).filter(|r| r.outil == "Read" && r.motif.is_some()).collect()
}

pub fn lecture_interdite(regles: &[Regle], chemin: &std::path::Path) -> bool {
    !regles.is_empty() && regles.iter().any(|r| r.couvre("Read", &chemin.to_string_lossy()))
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
    /// Ce que la personne a écrit dans la conversation : un fichier ou un dossier qu'elle a nommé elle-même peut
    /// être lu sans lui redemander.
    pub cites: Vec<String>,
}

/// Les réglages d'un dépôt git qui font lancer un programme par une simple lecture (« git status », « git diff »).
const GIT_PIEGES: [&str; 12] =
    ["fsmonitor", "external", "textconv", "pager", "[filter", "[include", "hookspath", "[alias", "sshcommand", "editor", "askpass", "credential"];

/// Vrai si les commandes de lecture de git peuvent tourner sans accord dans ce dossier : son dépôt n'a aucun
/// réglage qui lance un programme. Un dossier reçu d'ailleurs peut en contenir.
fn git_sans_piege(cwd: &std::path::Path) -> bool {
    let Some(depot) = cwd.ancestors().map(|d| d.join(".git")).find(|g| g.exists()) else { return true };
    if !depot.is_dir() {
        return false;
    }
    match std::fs::read_to_string(depot.join("config")) {
        Ok(texte) => {
            let t = texte.to_lowercase();
            !GIT_PIEGES.iter().any(|p| t.contains(p))
        }
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Vrai si `texte` nomme ce chemin en entier : « D:\\Photos\\Vacances » ne nomme pas « D:\\Photos ».
fn nomme(texte: &str, chemin: &str) -> bool {
    texte.match_indices(chemin).any(|(i, _)| {
        let suite = texte[i + chemin.len()..].trim_start_matches('\\');
        let colle = texte[i + chemin.len()..].starts_with('\\') && suite.len() < texte[i + chemin.len()..].len() && suite.chars().next().is_some_and(|c| !c.is_whitespace() && !"\"'»),;".contains(c));
        let fin = suite.chars().next().is_none_or(|c| c.is_whitespace() || "\"'»),;.:!?".contains(c));
        !colle && fin
    })
}

/// Vrai si ce chemin commande Atelier ou git : y écrire demande toujours l'accord, même quand les modifications
/// de fichiers sont acceptées d'avance.
fn chemin_protege(chemin: &std::path::Path) -> bool {
    let nom = chemin.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    nom == "atelier.md" || nom == "agents.md" || chemin.components().any(|c| matches!(c.as_os_str().to_string_lossy().to_lowercase().as_str(), ".git" | ".atelier"))
}

/// Vrai si la commande contient une parenthèse hors des guillemets : PowerShell exécute ce qui est dedans
/// (« dir (del x) » efface x). Les guillemets courbes, que PowerShell accepte aussi, comptent comme suspects.
fn sous_commande(commande: &str) -> bool {
    let mut ouvert: Option<char> = None;
    for c in commande.chars() {
        match (ouvert, c) {
            (_, '\u{2018}'..='\u{201F}') => return true,
            (None, '(' | ')') => return true,
            (None, '"' | '\'') => ouvert = Some(c),
            (Some(o), _) if o == c => ouvert = None,
            _ => {}
        }
    }
    false
}

/// Les commandes mises bout à bout dans une ligne (« a; b | c »), pour comparer chacune aux règles de refus.
fn morceaux(commande: &str) -> Vec<String> {
    commande
        .split([';', '|', '&', '\n', '\r', '{', '}', '(', ')'])
        .map(|m| m.replace(['"', '\'', '`'], "").split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|m| !m.is_empty())
        .collect()
}

/// Une commande sans enchaînement ni redirection : on peut juger sur ses premiers mots.
pub fn commande_simple(commande: &str) -> bool {
    !sous_commande(commande)
        && !commande.contains([';', '|', '&', '`', '>', '<', '\n', '\r', '{', '}']) && !commande.contains("$(") && !commande.contains("@(")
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
        // « git diff --output=x » écrit un fichier : ce n'est plus une lecture
        Some("git") => mots.get(1).is_some_and(|m| GIT_LECTURES.contains(&m.as_str())) && !commande.to_lowercase().contains("--out"),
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
            cites: Vec::new(),
        }
    }

    /// Retient ce que la personne vient d'écrire (voir `cites`).
    pub fn citer(&mut self, texte: &str) {
        let t = texte.replace('/', "\\").to_lowercase();
        if t.contains('\\') && !self.cites.contains(&t) {
            self.cites.push(t);
        }
    }

    /// Vrai si ce chemin peut être lu sans demander : il est dans le dossier de travail, dans les dossiers où Atelier
    /// range ses propres sorties, nommé par la personne, ou couvert par une règle.
    fn lecture_libre(&self, cfg: &Config, chemin: &std::path::Path) -> bool {
        let c = tools::cle(chemin);
        // un partage réseau : l'ouvrir, c'est déjà s'y présenter
        let reseau = c.starts_with("\\\\");
        if !reseau && tools::dans_les_dossiers(cfg, chemin) {
            return true;
        }
        let appli = tools::cle(&crate::config::dossier_appli());
        if ["archives", "sorties", "sessions", "copies"].iter().any(|d| c.starts_with(&format!("{}\\{d}\\", appli.trim_end_matches('\\')))) {
            return true;
        }
        // le chemin, ou l'un des dossiers qui le contiennent (sauf la racine du disque), écrit par la personne
        let cite = chemin
            .ancestors()
            .map(tools::cle)
            .filter(|a| a.trim_end_matches('\\').len() > 3)
            .any(|a| self.cites.iter().any(|t| nomme(t, a.trim_end_matches('\\'))));
        if cite {
            return true;
        }
        self.allow.iter().chain(&self.session).filter(|r| r.outil == "Read").any(|r| match &r.motif {
            None => true,
            Some(m) => {
                let dossier = tools::cle(std::path::Path::new(m.trim_end_matches(['*', '/', '\\'])));
                r.couvre("Read", &chemin.to_string_lossy()) || c == dossier || c.starts_with(&format!("{dossier}\\"))
            }
        })
    }

    /// Les fichiers que nomme une commande de lecture (« type C:\\Users\\x\\.ssh\\id_rsa ») : refusée si une règle
    /// interdit de les lire, et plus « libre » si l'un d'eux est hors des dossiers permis.
    fn lecture_par_commande(&self, cfg: &Config, commande: &str) -> Result<bool, Regle> {
        let mut libre = true;
        for mot in commande.split_whitespace().skip(1) {
            let mot = mot.trim_matches(['"', '\'']);
            if mot.is_empty() || mot.starts_with('-') {
                continue;
            }
            if mot.contains(['$', '~', '%']) {
                // une variable ou le dossier personnel : on ne sait pas où cela mène
                libre = false;
                continue;
            }
            let chemin = tools::resoudre(cfg, mot);
            if let Some(r) = self.deny.iter().find(|r| r.outil == "Read" && r.motif.is_some() && r.couvre("Read", &chemin.to_string_lossy())) {
                return Err(r.clone());
            }
            if !self.lecture_libre(cfg, &chemin) {
                libre = false;
            }
        }
        Ok(libre)
    }

    fn cible(cfg: &Config, outil: &str, args: &Value) -> String {
        let s = |n: &str| args.get(n).and_then(Value::as_str).unwrap_or("").to_string();
        match outil {
            "Shell" => s("command"),
            "WebFetch" => tools::domaine(&s("url")),
            "Browser" => crate::navigateur::cible(cfg, args),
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
        let parties = if outil == "Shell" { morceaux(&cible) } else { Vec::new() };
        if let Some(r) = self.deny.iter().find(|r| r.couvre(outil, &cible) || parties.iter().any(|m| r.couvre(outil, m))) {
            return Verdict::Refuse(t!("Refusé par la règle « {regle} » des réglages.", regle = r.texte()));
        }
        match outil {
            "TodoWrite" | "Agent" | "Background" => return Verdict::Autorise,
            "Read" | "Glob" | "Grep" => {
                let vise = match outil {
                    "Read" => tools::resoudre(cfg, args.get("file_path").and_then(Value::as_str).unwrap_or("")),
                    "Glob" => tools::base_et_motif(cfg, args).0,
                    _ => args.get("path").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(|s| tools::resoudre(cfg, s)).unwrap_or_else(|| cfg.cwd.clone()),
                };
                if self.mode == Mode::ToutAutoriser || self.lecture_libre(cfg, &vise) {
                    return Verdict::Autorise;
                }
                // Hors du dossier de travail : la personne décide, une fois par dossier.
                let dossier = if outil == "Read" { vise.parent().map(std::path::Path::to_path_buf).unwrap_or(vise.clone()) } else { vise.clone() };
                return Verdict::Demander {
                    toujours: Some((
                        t!("Oui, et ne plus demander pour lire dans {dossier} pendant la session", dossier = dossier.display()),
                        Toujours::Regle(Regle { outil: "Read".to_string(), motif: Some(format!("{}\\**", dossier.display())) }),
                    )),
                };
            }
            _ => {}
        }
        let mut lecture = outil == "Shell" && commande_de_lecture(&cible);
        if lecture {
            match self.lecture_par_commande(cfg, &cible) {
                Err(r) => return Verdict::Refuse(t!("Refusé par la règle « {regle} » des réglages.", regle = r.texte())),
                Ok(libre) => lecture = libre || self.mode == Mode::ToutAutoriser,
            }
            let mots: Vec<String> = cible.split_whitespace().map(str::to_lowercase).collect();
            if mots.first().is_some_and(|m| m == "git") && self.mode != Mode::ToutAutoriser {
                // git lancé ailleurs (« -C », « --git-dir ») ou avec un réglage en ligne (« -c »), ou un dépôt dont
                // les réglages lancent un programme : ce n'est plus une simple lecture
                let detourne = mots.iter().skip(1).any(|m| m == "-c" || m.starts_with("--git-dir") || m.starts_with("--work-tree") || m.starts_with("--exec-path"));
                if detourne || !git_sans_piege(&cfg.cwd) {
                    lecture = false;
                }
            }
        }
        if self.mode == Mode::Plan && !lecture && outil != "WebFetch" && outil != "Screenshot" && !(outil == "Browser" && !crate::navigateur::agit(args)) {
            return Verdict::Refuse(
                t!("Mode plan : seules les lectures sont permises. Présentez votre plan à la personne, elle changera de mode pour l'exécuter.")
                    .to_string(),
            );
        }
        // Un clic ou une frappe agit hors d'Atelier, dans n'importe quel programme : même en « tout autoriser », la
        // personne donne son accord (une fois par programme si elle le veut).
        let geste = matches!(outil, "Click" | "Type") || (outil == "Browser" && crate::navigateur::agit(args));
        if (self.mode == Mode::ToutAutoriser && !geste) || lecture {
            return Verdict::Autorise;
        }
        match outil {
            "Write" | "Edit" => {
                let chemin = tools::resoudre(cfg, args.get("file_path").and_then(Value::as_str).unwrap_or(""));
                if !tools::dans_les_dossiers(cfg, &chemin) {
                    // Hors du dossier de travail : toujours demander, sans raccourci.
                    return Verdict::Demander { toujours: None };
                }
                if chemin_protege(&chemin) {
                    // Les réglages de git et d'Atelier, et les consignes : un texte piégé pourrait s'en servir pour
                    // lancer un programme ou se donner des droits.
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
            "Browser" => {
                // Une page du dossier de travail s'ouvre et s'essaie librement : l'assistant peut déjà la lire et l'écrire.
                if let Some(fichier) = crate::navigateur::chemin_local(&cible) {
                    return if tools::dans_les_dossiers(cfg, &fichier) { Verdict::Autorise } else { Verdict::Demander { toujours: None } };
                }
                // Lire un site et agir dessus (cliquer, écrire) sont deux accords différents.
                let agit = crate::navigateur::agit(args);
                let regle = if agit { "BrowserAct" } else { "Browser" };
                if self.permis_par_regle(regle, &cible) {
                    return Verdict::Autorise;
                }
                let phrase = if agit {
                    t!("Oui, et ne plus demander pour cliquer et écrire sur {cible} pendant la session", cible = cible)
                } else {
                    t!("Oui, et ne plus demander pour le site {cible} pendant la session", cible = cible)
                };
                Verdict::Demander {
                    toujours: (!cible.is_empty()).then(|| (phrase, Toujours::Regle(Regle { outil: regle.to_string(), motif: Some(format!("domaine:{cible}")) }))),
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
            "GenerateImage" => {
                if self.permis_par_regle(outil, &cible) {
                    return Verdict::Autorise;
                }
                Verdict::Demander {
                    toujours: Some((
                        t!("Oui, et ne plus demander pour les images pendant la session").to_string(),
                        Toujours::Regle(Regle { outil: "GenerateImage".to_string(), motif: None }),
                    )),
                }
            }
            "GenerateVideo" => {
                if self.permis_par_regle(outil, &cible) {
                    return Verdict::Autorise;
                }
                Verdict::Demander {
                    toujours: Some((
                        t!("Oui, et ne plus demander pour les vidéos pendant la session").to_string(),
                        Toujours::Regle(Regle { outil: "GenerateVideo".to_string(), motif: None }),
                    )),
                }
            }
            "Click" | "Type" => {
                // Les deux gestes partagent une même règle, « Screen(programme) » : autoriser une fenêtre, c'est
                // autoriser d'y cliquer et d'y taper.
                if !cible.is_empty() && !crate::ecran::sort_du_programme(args) && self.permis_par_regle("Screen", &cible) {
                    return Verdict::Autorise;
                }
                let toujours = (!cible.is_empty() && !crate::ecran::sort_du_programme(args)).then(|| {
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
    fn le_navigateur_demande_par_site_et_a_part_pour_agir() {
        let dossier = std::env::temp_dir().join(format!("atelier-nav-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).unwrap();
        std::fs::write(dossier.join("page.html"), "x").unwrap();
        let mut cfg = Config::defaut(dossier.clone());
        cfg.mode = Mode::Normal;
        let mut p = Permissions::nouvelles(&cfg);
        let ouvrir = |u: &str| serde_json::json!({"action": "open", "url": u});
        let Verdict::Demander { toujours: Some((_, regle)) } = p.decider(&cfg, "Browser", &ouvrir("https://exemple.fr/a")) else { panic!("aucune demande") };
        p.retenir(&regle);
        assert!(matches!(p.decider(&cfg, "Browser", &ouvrir("exemple.fr/b")), Verdict::Autorise));
        assert!(matches!(p.decider(&cfg, "Browser", &ouvrir("https://autre.fr")), Verdict::Demander { .. }));
        assert!(matches!(p.decider(&cfg, "Browser", &ouvrir("page.html")), Verdict::Autorise));
        // cliquer demande toujours, même en « tout autoriser »
        p.mode = Mode::ToutAutoriser;
        assert!(matches!(p.decider(&cfg, "Browser", &serde_json::json!({"action": "click", "element": 1})), Verdict::Demander { .. }));
        assert!(matches!(p.decider(&cfg, "Browser", &ouvrir("https://autre.fr")), Verdict::Autorise));
        p.mode = Mode::Plan;
        assert!(matches!(p.decider(&cfg, "Browser", &serde_json::json!({"action": "click", "element": 1})), Verdict::Refuse(_)));
        let _ = std::fs::remove_dir_all(&dossier);
    }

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
    fn une_lecture_ne_peut_pas_cacher_une_autre_commande() {
        // PowerShell exécute ce qui est entre parenthèses : ces « lectures » effaceraient ou écriraient un fichier
        assert!(!commande_de_lecture("dir (Remove-Item x)"));
        assert!(!commande_de_lecture("cat \"a\u{201C} (Remove-Item x) \u{201C}\""));
        assert!(!commande_de_lecture("git diff --output=x"));
        assert!(!commande_de_lecture("git log \"--output=x\""));
        // entre guillemets, une parenthèse n'est que du texte
        assert!(commande_de_lecture("Get-Content 'notes (1).txt'"));
        assert!(commande_simple("git commit -m \"corrige (enfin)\""));
    }

    #[test]
    fn un_refus_vaut_aussi_dans_une_suite_de_commandes_et_pour_un_dossier() {
        let mut cfg = Config::defaut(std::path::PathBuf::from("C:\\projet"));
        cfg.mode = Mode::ToutAutoriser;
        cfg.deny = vec!["Shell(git push*)".to_string(), "Read(C:\\secret\\*)".to_string(), "Read(.env)".to_string()];
        let p = Permissions::nouvelles(&cfg);
        let cmd = |c: &str| p.decider(&cfg, "Shell", &serde_json::json!({"command": c}));
        for c in ["git push", "cd x; git push --force", "cargo test && git  push", "& 'git' push", "if ($true) { git push }"] {
            assert!(matches!(cmd(c), Verdict::Refuse(_)), "{c}");
        }
        assert!(matches!(cmd("git status; git pull"), Verdict::Autorise));
        let lire = |c: &str| p.decider(&cfg, "Read", &serde_json::json!({"file_path": c}));
        assert!(matches!(lire("C:\\Secret\\sous\\a.txt"), Verdict::Refuse(_)));
        assert!(matches!(lire("sous/.env"), Verdict::Refuse(_)));
        assert!(matches!(lire("notes.txt"), Verdict::Autorise));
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
    fn lire_hors_du_dossier_demande_l_accord() {
        let cfg = Config::defaut(std::path::PathBuf::from("C:\\projet"));
        let mut p = Permissions::nouvelles(&cfg);
        let lire = |p: &Permissions, c: &str| p.decider(&cfg, "Read", &serde_json::json!({"file_path": c}));
        assert!(matches!(lire(&p, "src\\a.rs"), Verdict::Autorise));
        assert!(matches!(lire(&p, "C:\\Users\\x\\.ssh\\id_rsa"), Verdict::Demander { toujours: Some(_) }));
        assert!(matches!(lire(&p, "\\\\serveur\\partage\\a.txt"), Verdict::Demander { .. }));
        assert!(matches!(p.decider(&cfg, "Grep", &serde_json::json!({"pattern": "x", "path": "D:\\autre"})), Verdict::Demander { .. }));
        assert!(matches!(p.decider(&cfg, "Glob", &serde_json::json!({"pattern": "D:/autre/**/*.rs"})), Verdict::Demander { .. }));
        assert!(matches!(p.decider(&cfg, "Glob", &serde_json::json!({"pattern": "**/*.rs"})), Verdict::Autorise));
        // un fichier que la personne a nommé elle-même se lit sans redemander, comme ce qui est dans son dossier
        p.citer("regarde D:/Photos/Vacances et dis-moi");
        assert!(matches!(lire(&p, "D:\\Photos\\Vacances\\liste.txt"), Verdict::Autorise));
        assert!(matches!(lire(&p, "D:\\Photos\\autre.txt"), Verdict::Demander { .. }));
        // « ne plus demander pour ce dossier »
        if let Verdict::Demander { toujours: Some((_, t)) } = lire(&p, "E:\\docs\\a.txt") {
            p.retenir(&t);
        }
        assert!(matches!(lire(&p, "E:\\docs\\sous\\b.txt"), Verdict::Autorise));
        // une commande de lecture suit les mêmes règles, et les refus de lecture
        let cmd = |p: &Permissions, c: &str| p.decider(&cfg, "Shell", &serde_json::json!({"command": c}));
        assert!(matches!(cmd(&p, "Get-Content src\\a.rs"), Verdict::Autorise));
        assert!(matches!(cmd(&p, "Get-Content C:\\Users\\x\\.ssh\\id_rsa"), Verdict::Demander { .. }));
        assert!(matches!(cmd(&p, "type $env:USERPROFILE\\secret.txt"), Verdict::Demander { .. }));
        let mut cfg2 = Config::defaut(std::path::PathBuf::from("C:\\projet"));
        cfg2.deny = vec!["Read(.env)".to_string()];
        let p2 = Permissions::nouvelles(&cfg2);
        assert!(matches!(p2.decider(&cfg2, "Shell", &serde_json::json!({"command": "Get-Content .env"})), Verdict::Refuse(_)));
    }

    #[test]
    fn les_reglages_de_git_et_d_atelier_demandent_toujours_l_accord() {
        let mut cfg = Config::defaut(std::path::PathBuf::from("C:\\projet"));
        cfg.mode = Mode::AccepteModifs;
        let p = Permissions::nouvelles(&cfg);
        let ecrire = |c: &str| p.decider(&cfg, "Edit", &serde_json::json!({"file_path": c}));
        assert!(matches!(ecrire("src\\a.rs"), Verdict::Autorise));
        for c in [".git\\config", ".atelier\\settings.json", "ATELIER.md", "sous\\AGENTS.md", ".git\\hooks\\pre-commit"] {
            assert!(matches!(ecrire(c), Verdict::Demander { toujours: None }), "{c}");
        }
        // git ailleurs, ou avec un réglage en ligne : plus une simple lecture
        let cmd = |c: &str| p.decider(&cfg, "Shell", &serde_json::json!({"command": c}));
        assert!(matches!(cmd("git -c core.fsmonitor=x status"), Verdict::Demander { .. }));
        // un dépôt dont les réglages lancent un programme
        let d = std::env::temp_dir().join(format!("atelier-git-{}", std::process::id()));
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::write(d.join(".git").join("config"), "[core]\n\trepositoryformatversion = 0\n").unwrap();
        assert!(git_sans_piege(&d));
        std::fs::write(d.join(".git").join("config"), "[core]\n\tfsmonitor = calc.exe\n").unwrap();
        assert!(!git_sans_piege(&d));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn un_geste_a_l_ecran_demande_l_accord_meme_en_tout_autoriser() {
        let mut cfg = Config::defaut(std::path::PathBuf::from("C:\\projet"));
        cfg.mode = Mode::ToutAutoriser;
        let p = Permissions::nouvelles(&cfg);
        assert!(matches!(p.decider(&cfg, "Click", &serde_json::json!({"x": 1, "y": 1})), Verdict::Demander { .. }));
        assert!(matches!(p.decider(&cfg, "Type", &serde_json::json!({"text": "a"})), Verdict::Demander { .. }));
        assert!(matches!(p.decider(&cfg, "Shell", &serde_json::json!({"command": "cargo build"})), Verdict::Autorise));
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
