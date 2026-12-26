//! Atelier : un assistant de code local, en terminal, branché sur un modèle servi par Strata.

#[macro_use]
mod langue;
mod images;
mod machine;
mod maj;
mod catalogue;

mod agent;
mod api;
mod config;
mod ecran;
mod console;
mod moteur;
mod navigateur;
mod permissions;
mod presse_papiers;
mod render;
mod session;
mod shot;
mod tools;
mod ui;
mod videos;
mod vignette;
mod voix;

use agent::{Agent, Demande, Ev, Facade};
use clap::Parser;
use config::{normaliser_effort, Config, Mode};
use permissions::Decision;
use serde_json::json;
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::time::Instant;

const MODELE_AIDE: &str = "{name} {version}\n{about}\n\nUtilisation : {usage}\n\nArguments :\n{positionals}\n\nOptions :\n{options}\n";

#[derive(Parser, Debug)]
#[command(name = "atelier", version, about = "Assistant de code local, branché sur votre modèle (Strata, port 8181).", help_template = MODELE_AIDE, disable_help_flag = true, disable_version_flag = true)]
struct Options {
    /// Votre demande. Sans elle, l'appli s'ouvre et attend que vous écriviez.
    demande: Vec<String>,

    /// Répondre puis quitter, sans ouvrir l'écran de discussion
    #[arg(short = 'p', long = "print")]
    imprimer: bool,

    /// Forme de la réponse avec --print : text (par défaut), json ou stream-json
    #[arg(long = "output-format", default_value = "text", hide_default_value = true, value_name = "FORME")]
    forme: String,

    /// Reprendre la dernière conversation de ce dossier
    #[arg(short = 'c', long = "continue")]
    continuer: bool,

    /// Reprendre une conversation (sans nom : choisir dans la liste)
    #[arg(short = 'r', long = "resume", num_args = 0..=1, default_missing_value = "", value_name = "NOM")]
    reprendre: Option<String>,

    /// Nom du modèle à demander au serveur
    #[arg(long = "model", value_name = "NOM")]
    modele: Option<String>,

    /// Niveau de réflexion : off, low, high ou xhigh
    #[arg(long = "effort", value_name = "NIVEAU")]
    effort: Option<String>,

    /// Mode d'accord : default, acceptEdits, plan, dontAsk ou bypassPermissions
    #[arg(long = "permission-mode", value_name = "MODE")]
    mode: Option<String>,

    /// Tout autoriser sans jamais demander (à vos risques)
    #[arg(long = "dangerously-skip-permissions")]
    sans_accord: bool,

    /// Nombre maximal d'allers-retours avec le modèle par demande
    #[arg(long = "max-turns", value_name = "N")]
    tours: Option<u32>,

    /// Actions permises sans demander, par exemple "Shell(git status*)" Edit
    #[arg(long = "allowed-tools", alias = "allowedTools", value_delimiter = ',', value_name = "REGLES")]
    permis: Vec<String>,

    /// Outils retirés au modèle, par exemple Shell,WebFetch
    #[arg(long = "disallowed-tools", alias = "disallowedTools", value_delimiter = ',', value_name = "OUTILS")]
    interdits: Vec<String>,

    /// Remplacer les consignes de départ données au modèle
    #[arg(long = "system-prompt", value_name = "TEXTE")]
    consignes: Option<String>,

    /// Ajouter un texte aux consignes de départ
    #[arg(long = "append-system-prompt", value_name = "TEXTE")]
    consignes_en_plus: Option<String>,

    /// Autoriser un dossier de plus pour les modifications
    #[arg(long = "add-dir", value_name = "DOSSIER")]
    dossiers: Vec<PathBuf>,

    /// Dossier de travail (par défaut : celui d'où l'appli est lancée)
    #[arg(long = "cwd", value_name = "DOSSIER")]
    dossier: Option<PathBuf>,

    /// Adresse du serveur du modèle, par exemple http://127.0.0.1:8181
    #[arg(long = "base-url", value_name = "ADRESSE")]
    adresse: Option<String>,

    /// Fichier de réglage de Strata à lire (port, modèle, réflexion)
    #[arg(long = "config", value_name = "FICHIER")]
    reglage: Option<PathBuf>,

    /// Longueur maximale d'une réponse, en jetons
    #[arg(long = "max-tokens", value_name = "N")]
    jetons: Option<u64>,

    /// Laisser le modèle voir et piloter l'écran, avec votre accord à chaque geste (dans la fenêtre seulement)
    #[arg(long = "screen", alias = "ecran")]
    ecran: bool,

    /// Langue de l'interface : fr, en… (par défaut celle de Windows)
    #[arg(long = "lang", alias = "langue", value_name = "CODE")]
    langue: Option<String>,

    /// Ne pas lancer le moteur du modèle : se brancher seulement sur un moteur déjà lancé
    #[arg(long = "no-engine")]
    sans_moteur: bool,

    /// Avec --print : montrer les actions au fur et à mesure (sur la sortie d'erreur)
    #[arg(long = "verbose")]
    bavard: bool,

    /// Ouvrir l'écran de discussion dans le terminal au lieu de la fenêtre graphique
    #[arg(long = "terminal", alias = "tui")]
    terminal: bool,

    /// Remplir l'écran d'une conversation d'exemple, sans rien envoyer au modèle (pour voir l'interface)
    #[arg(long = "demo", hide = true)]
    demo: bool,

    /// Enregistrer une image de l'écran dans ce fichier PNG, puis quitter
    #[arg(long = "screenshot", value_name = "FICHIER.png")]
    image: Option<PathBuf>,

    /// Afficher cette aide
    #[arg(short = 'h', long = "help", action = clap::ArgAction::Help)]
    aide: Option<bool>,

    /// Afficher la version
    #[arg(short = 'v', long = "version", action = clap::ArgAction::Version)]
    version: Option<bool>,
}

fn reglages(o: &Options) -> Result<Config, String> {
    let cwd = match &o.dossier {
        Some(d) => std::fs::canonicalize(d).map_err(|e| t!("Dossier de travail introuvable ({dossier}) : {e}", e = e, dossier = d.display()))?,
        None => {
            // Lancée par un bouton (pas depuis un terminal), l'appli se trouve dans son propre dossier, qui
            // n'intéresse personne : elle reprend alors le dernier dossier de travail choisi dans la fenêtre.
            let par_bouton = !o.imprimer && !o.terminal && o.image.is_none() && !std::io::stdin().is_terminal() && !std::io::stdout().is_terminal();
            let documents = config::dossier_utilisateur().join("Documents");
            match config::dernier_dossier().filter(|_| par_bouton) {
                Some(d) => d,
                None if par_bouton && documents.is_dir() => documents,
                None => std::env::current_dir().map_err(|e| t!("Dossier courant illisible : {e}", e = e))?,
            }
        }
    };
    // Windows ajoute « \\?\ » aux chemins complets : on le retire pour l'affichage et les comparaisons.
    let cwd = PathBuf::from(cwd.to_string_lossy().trim_start_matches("\\\\?\\").to_string());
    let mut c = Config::charger(cwd, o.reglage.clone());
    if let Some(a) = &o.adresse {
        c.base_url = a.trim().trim_end_matches('/').to_string();
    }
    if let Some(m) = &o.modele {
        c.model = m.clone();
        c.nom_affiche = m.clone();
    }
    if let Some(e) = &o.effort {
        c.effort = normaliser_effort(e).ok_or_else(|| t!("Niveau de réflexion inconnu : « {e} ». Choix : off, low, high, xhigh.", e = e))?;
    }
    if let Some(m) = &o.mode {
        c.mode = Mode::depuis(m).ok_or_else(|| t!("Mode inconnu : « {m} ». Choix : default, acceptEdits, plan, dontAsk, bypassPermissions.", m = m))?;
    }
    if o.sans_accord {
        c.mode = Mode::ToutAutoriser;
    }
    if o.sans_moteur || o.demo {
        c.moteur_auto = false;
    }
    if o.demo {
        c.verifier_maj = false;
    }
    // L'écran ne se pilote que depuis la fenêtre : c'est là qu'Atelier sait reconnaître et protéger sa propre fenêtre.
    let sans_fenetre = o.imprimer || o.terminal || o.image.is_some() || (!std::io::stdout().is_terminal() && !o.demande.join(" ").trim().is_empty());
    c.ecran = (c.ecran || o.ecran) && !sans_fenetre;
    c.navigateur &= !sans_fenetre;
    if let Some(n) = o.tours {
        c.max_turns = n.max(1);
    }
    if let Some(n) = o.jetons {
        c.max_tokens = Some(n);
    }
    c.allow.extend(o.permis.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
    c.outils_interdits = o.interdits.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    c.system_override = o.consignes.clone();
    c.system_append = o.consignes_en_plus.clone();
    for d in &o.dossiers {
        c.extra_dirs.push(tools::resoudre(&c, &d.to_string_lossy()));
    }
    Ok(c)
}

/// Sortie pour le mode « répondre puis quitter ».
struct Impression {
    forme: String,
    bavard: bool,
    usage: Option<api::Usage>,
    allers_retours: u32,
    /// Le moteur du modèle, si c'est Atelier qui l'a lancé, et les réglages pour le relancer.
    moteur: Option<moteur::Moteur>,
    cfg: Config,
}

impl Impression {
    fn ligne(&self, v: serde_json::Value) {
        println!("{v}");
        let _ = std::io::stdout().flush();
    }
}

impl Facade for Impression {
    fn emettre(&mut self, ev: Ev) {
        let flux = self.forme == "stream-json";
        match ev {
            Ev::Attente => self.allers_retours += 1,
            Ev::Usage { usage, .. } => self.usage = Some(usage),
            Ev::Texte(t) if flux => self.ligne(json!({"type": "assistant", "delta": {"text": t}})),
            Ev::Reflexion(t) if flux => self.ligne(json!({"type": "assistant", "delta": {"thinking": t}})),
            Ev::OutilDebut { id, resume } => {
                if flux {
                    self.ligne(json!({"type": "tool_use", "id": id, "summary": resume}));
                } else if self.bavard {
                    eprintln!("◆ {resume}");
                }
            }
            Ev::OutilFin { id, ok, apercu, .. } => {
                if flux {
                    self.ligne(json!({"type": "tool_result", "id": id, "is_error": !ok, "summary": apercu}));
                } else if self.bavard {
                    eprintln!("  └ {apercu}");
                }
            }
            Ev::Info(t) => {
                if flux {
                    self.ligne(json!({"type": "system", "message": t}));
                } else if self.bavard {
                    eprintln!("{t}");
                }
            }
            _ => {}
        }
    }

    fn liberer_carte(&mut self) -> bool {
        match self.moteur.take() {
            Some(mut m) => {
                m.arreter();
                true
            }
            None => false,
        }
    }

    fn reprendre_carte(&mut self) {
        let muet: moteur::SurLigne = std::sync::Arc::new(|_| {});
        self.moteur = moteur::assurer(&self.cfg, muet).0;
    }

    fn demander(&mut self, d: Demande) -> Decision {
        eprintln!(
            "{}",
            t!(
                "Action refusée faute d'accord : {resume}. Pour l'autoriser, relancez avec --permission-mode acceptEdits, --allowed-tools ou --dangerously-skip-permissions.",
                resume = d.resume
            )
        );
        Decision::Non
    }
}

fn repondre_et_quitter(cfg: Config, o: &Options, mut demande: String) -> i32 {
    // L'entrée standard n'est lue qu'avec --print : un programme qui lance l'appli sans cette option peut
    // laisser son entrée ouverte sans jamais rien y écrire, et l'appli attendrait pour toujours.
    if o.imprimer && !std::io::stdin().is_terminal() {
        let mut entree = String::new();
        if std::io::stdin().read_to_string(&mut entree).is_ok() && !entree.trim().is_empty() {
            demande = if demande.is_empty() { entree } else { format!("{demande}\n\n{entree}") };
        }
    }
    if demande.trim().is_empty() {
        eprintln!("{}", t!("Erreur : avec --print il faut une demande, en argument ou sur l'entrée standard."));
        return 1;
    }
    if !["text", "json", "stream-json"].contains(&o.forme.as_str()) {
        eprintln!("{}", t!("Erreur : forme de sortie inconnue « {forme} ». Choix : text, json, stream-json.", forme = o.forme));
        return 1;
    }
    if let Some(avis) = cfg.avis_reglages_ignores() {
        eprintln!("{avis}");
    }
    let debut = Instant::now();
    // Le moteur est lancé s'il ne tourne pas ; s'il tourne déjà, on s'y branche sans y toucher.
    let mut moteur_lance = None;
    if cfg.moteur_auto {
        let bavard = o.bavard;
        let sur: moteur::SurLigne = std::sync::Arc::new(move |ligne| {
            if bavard {
                eprintln!("{ligne}");
            }
        });
        let (m, souci) = moteur::assurer(&cfg, sur);
        if m.is_some() {
            eprintln!("{}", t!("Moteur du modèle lancé par Atelier ; il sera arrêté à la fin."));
        }
        if let Some(t) = souci {
            eprintln!("{t}");
        }
        moteur_lance = m;
    }
    let mut agent = Agent::nouveau(cfg);
    if let Some(s) = api::sante(&agent.cfg.base_url, std::time::Duration::from_millis(1500)) {
        if !s.modele.is_empty() && o.modele.is_none() {
            agent.cfg.model = s.modele;
        }
        if agent.cfg.externe.is_none() {
            agent.cfg.images = s.images;
            agent.cfg.images_connu = true;
        }
        if s.max_context > 0 {
            agent.cfg.max_context = s.max_context;
        }
    }
    // un serveur qui ne dit pas son modèle (LM Studio, Ollama) : le premier de sa liste
    if agent.cfg.model.is_empty() {
        if let Some(m) = api::lister_modeles(&agent.cfg.base_url, api::cle(), std::time::Duration::from_millis(1500)).and_then(|l| l.into_iter().next()) {
            agent.cfg.model = m;
        }
    }
    if o.continuer {
        if let Some(r) = session::lister(&agent.cfg.cwd).first() {
            agent.reprendre(&r.fichier);
        }
    } else if let Some(nom) = o.reprendre.as_deref().filter(|n| !n.is_empty()) {
        let fichier = session::dossier_sessions(&agent.cfg.cwd).join(format!("{}.jsonl", nom.trim_end_matches(".jsonl")));
        if !agent.reprendre(&fichier) {
            eprintln!("{}", t!("Erreur : conversation introuvable : {nom}", nom = nom));
            if let Some(mut m) = moteur_lance {
                m.arreter();
            }
            return 1;
        }
    }
    let mut sortie = Impression { forme: o.forme.clone(), bavard: o.bavard, usage: None, allers_retours: 0, moteur: moteur_lance, cfg: agent.cfg.clone() };
    let resultat = agent.tour(&demande, &mut sortie);
    let usage = sortie.usage.unwrap_or_default();
    let (texte, erreur) = match &resultat {
        Ok(t) => (t.clone(), false),
        Err(e) => (e.clone(), true),
    };
    match o.forme.as_str() {
        "text" => {
            if erreur {
                eprintln!("{}", t!("Erreur : {e}", e = texte));
            } else {
                println!("{}", texte.trim_end());
            }
        }
        _ => sortie.ligne(json!({
            "type": "result",
            "subtype": if erreur { "error" } else { "success" },
            "is_error": erreur,
            "result": texte,
            "num_turns": sortie.allers_retours,
            "duration_ms": debut.elapsed().as_millis() as u64,
            "session_id": agent.session.id,
            "usage": {"input_tokens": usage.prompt, "cached_input_tokens": usage.en_cache, "output_tokens": usage.reponse, "reasoning_tokens": usage.reflexion},
        })),
    }
    if let Some(mut m) = sortie.moteur.take() {
        m.arreter();
    }
    if erreur { 1 } else { 0 }
}

fn image_de_controle(cfg: Config, chemin: &std::path::Path, demo: bool) -> i32 {
    let mut app = ui::App::nouvelle(cfg);
    app.preparer_image();
    if demo {
        app.remplir_demo();
    }
    let mut terminal = match ratatui::Terminal::new(ratatui::backend::TestBackend::new(112, 34)) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{}", t!("Erreur : écran de contrôle impossible à préparer : {e}", e = e));
            return 1;
        }
    };
    for _ in 0..120 {
        if let Err(e) = terminal.draw(|f| app.dessiner(f)) {
            eprintln!("{}", t!("Erreur : dessin impossible : {e}", e = e));
            return 1;
        }
    }
    let curseur = terminal.get_cursor_position().ok().map(|p| (p.x, p.y));
    match shot::enregistrer(terminal.backend().buffer(), chemin, curseur) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}", t!("Erreur : {e}", e = e));
            1
        }
    }
}

fn remettre_terminal() {
    let _ = crossterm::terminal::disable_raw_mode();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture, crossterm::terminal::LeaveAlternateScreen, crossterm::cursor::Show);
}

fn ecran_de_discussion(cfg: Config, o: &Options, demande: String) -> i32 {
    let mut app = ui::App::nouvelle(cfg);
    if o.continuer {
        app.reprendre_derniere();
    } else if let Some(nom) = &o.reprendre {
        if nom.is_empty() {
            app.ouvrir_reprise();
        } else {
            app.reprendre_nom(nom);
        }
    }
    if !demande.trim().is_empty() {
        app.premier_message(demande);
    }
    if let Err(e) = crossterm::terminal::enable_raw_mode() {
        eprintln!("{}", t!("Erreur : ce terminal ne permet pas l'écran de discussion ({e}). Essayez --print.", e = e));
        return 1;
    }
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::terminal::EnterAlternateScreen,
        crossterm::event::EnableMouseCapture,
        crossterm::terminal::SetTitle("Atelier")
    );
    let ancien = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        remettre_terminal();
        ancien(info);
    }));
    let resultat = match ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(std::io::stdout())) {
        Ok(mut terminal) => app.tourner(&mut terminal),
        Err(e) => Err(e),
    };
    remettre_terminal();
    if app.moteur_lance_ici() {
        println!("{}", t!("Arrêt du moteur du modèle…"));
        app.arreter_moteur();
        println!("{}", t!("Moteur arrêté : la carte graphique est libre."));
    }
    match resultat {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}", t!("Erreur : {e}", e = e));
            1
        }
    }
}

fn main() {
    let o = match Options::try_parse() {
        Ok(o) => o,
        Err(e) => {
            if !e.use_stderr() {
                // l'aide ou la version
                let _ = e.print();
                std::process::exit(0);
            }
            let fautif = e.get(clap::error::ContextKind::InvalidArg).map(|v| v.to_string()).unwrap_or_default();
            let message = if fautif.is_empty() {
                t!("Erreur : option inconnue ou incomplète. Tapez « atelier --help » pour la liste des options.").to_string()
            } else {
                t!("Erreur : option inconnue ou incomplète : {fautif}. Tapez « atelier --help » pour la liste des options.", fautif = fautif)
            };
            eprintln!("{message}");
            std::process::exit(1);
        }
    };
    // La langue est choisie avant tout message ; le réglage « language » la précise une fois les réglages lus.
    langue::choisir_au_demarrage(o.langue.as_deref(), None);
    let cfg = match reglages(&o) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{}", t!("Erreur : {e}", e = e));
            std::process::exit(1);
        }
    };
    langue::choisir_au_demarrage(o.langue.as_deref(), cfg.langue.as_deref());
    let demande = o.demande.join(" ");
    let sortie_terminal = std::io::stdout().is_terminal();
    let code = if let Some(chemin) = &o.image {
        if o.terminal {
            image_de_controle(cfg, chemin, o.demo)
        } else {
            // l'image de la fenêtre graphique : elle s'ouvre sans prendre la main, se photographie et se ferme
            let mut app = ui::App::nouvelle(cfg);
            app.preparer_image();
            if o.demo {
                app.remplir_demo();
            } else if !demande.trim().is_empty() {
                app.premier_message(demande);
            }
            ui::ouvrir_fenetre(app, Some(chemin.clone()))
        }
    } else if o.imprimer || (!sortie_terminal && !o.terminal && !demande.trim().is_empty()) {
        // --print, ou une demande donnée alors que la sortie est capturée : répondre puis quitter
        repondre_et_quitter(cfg, &o, demande)
    } else if o.terminal {
        // l'écran de discussion en mode texte, dans le terminal (ou dans une fenêtre de terminal ouverte pour lui)
        if sortie_terminal || (console::brancher_sur_une_console(!std::io::stdin().is_terminal()) && std::io::stdout().is_terminal()) {
            ecran_de_discussion(cfg, &o, demande)
        } else {
            eprintln!("{}", t!("Erreur : impossible d'ouvrir une fenêtre de terminal. Lancez l'appli depuis un terminal, ou sans --terminal."));
            1
        }
    } else {
        // par défaut : la fenêtre graphique
        console::fermer_la_console_inutile();
        if o.dossier.is_some() || std::io::stdin().is_terminal() {
            config::retenir_dossier(&cfg.cwd);
        }
        let mut app = ui::App::nouvelle(cfg);
        if o.demo {
            app.remplir_demo();
        } else if o.continuer {
            app.reprendre_derniere();
        } else if let Some(nom) = &o.reprendre {
            if nom.is_empty() {
                app.ouvrir_reprise();
            } else {
                app.reprendre_nom(nom);
            }
        }
        if !demande.trim().is_empty() {
            app.premier_message(demande);
        }
        ui::ouvrir_fenetre(app, None)
    };
    std::process::exit(code);
}
