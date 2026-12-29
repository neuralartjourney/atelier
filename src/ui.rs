//! L'écran de discussion : la conversation, la zone de saisie, les demandes d'accord et la barre d'état.
//! (Le dessin lui-même est dans dessin.rs.)

use crate::agent::{Agent, Demande, Ev, Facade};
use crate::api::{self, Sante, Usage};
use crate::config::{normaliser_effort, Config, Mode, DELAI_MOTEUR_S, EFFORTS};
use crate::moteur::{self, Depart, Moteur};
use crate::permissions::{Decision, Permissions};
use crate::render::tronquer;
use crate::session;
use crate::tools::{self, Vue};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind};
use ratatui::text::Line;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[path = "dessin.rs"]
mod dessin;
#[path = "gui.rs"]
mod gui;
pub use gui::ouvrir as ouvrir_fenetre;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Les commandes « / », avec leur explication.
pub const COMMANDES: [(&str, &str); 23] = [
    ("/aide", tn!("les commandes et les touches")),
    ("/nouveau", tn!("repartir d'une conversation vide")),
    ("/reprendre", tn!("rouvrir une conversation passée")),
    ("/rembobiner", tn!("revenir avant un de vos messages et repartir de là")),
    ("/supprimer", tn!("mettre la conversation en cours à la corbeille d'Atelier")),
    ("/compacter", tn!("résumer la conversation pour libérer de la mémoire")),
    ("/effort", tn!("régler la réflexion : off, low, high ou xhigh")),
    ("/mode", tn!("changer ce que l'assistant peut faire sans demander")),
    ("/contexte", tn!("voir la mémoire utilisée")),
    ("/annuler", tn!("défaire la dernière modification de fichier")),
    ("/memoire", tn!("voir les fichiers de consignes lus au démarrage")),
    ("/init", tn!("faire écrire un fichier de consignes pour ce projet")),
    ("/copier", tn!("copier la dernière réponse")),
    ("/etat", tn!("voir si le modèle est prêt")),
    ("/demarrer", tn!("lancer le moteur du modèle")),
    ("/arreter", tn!("arrêter le moteur pour libérer la carte graphique")),
    ("/modele", tn!("changer de modèle en gardant la conversation")),
    ("/externe", tn!("utiliser un modèle de LM Studio ou d'Ollama")),
    ("/dossier", tn!("changer de dossier de travail")),
    ("/permissions", tn!("voir les règles d'accord en cours")),
    ("/reflexion", tn!("montrer ou cacher la réflexion du modèle")),
    ("/langue", tn!("changer la langue de l'interface")),
    ("/quitter", tn!("fermer l'appli")),
];

#[derive(Clone, Copy, PartialEq)]
enum EtatOutil {
    EnCours,
    Ok,
    Echec,
}

enum Bloc {
    Personne(String),
    Texte(String),
    Reflexion { texte: String, debut: Instant, secondes: Option<u64> },
    Outil { id: String, resume: String, etat: EtatOutil, apercu: String, vue: Vue },
    Info(String),
    Erreur(String),
}

struct Entree {
    bloc: Bloc,
    cache: Option<(usize, bool, Vec<Line<'static>>)>,
}

pub enum Msg {
    Ev(Ev),
    Demande(Demande, Sender<Decision>),
    Sante(Option<Sante>),
    Depart(Depart),
    LigneMoteur(String),
    /// L'ancien moteur est arrêté et son port libéré : le nouveau modèle peut être lancé.
    MoteurArrete,
    /// Un outil a besoin de la carte graphique (création d'une image) : arrêter le moteur lancé ici, et répondre
    /// vrai une fois que c'est fait (faux s'il n'y en avait pas).
    PauseMoteur(Sender<bool>),
    /// L'outil a fini : relancer le moteur.
    RepriseMoteur,
    /// Le film de la page « Vidéo » est fini, ou n'a pas pu se faire : vrai si le modèle de texte avait été arrêté pour lui.
    CarteRendue(bool),
    /// ComfyUI est installé, ou retrouvé : la commande qui le lance et son dossier.
    Comfyui(Vec<String>, PathBuf),
    /// La réponse du moteur à « /etat ».
    Etat(Option<Sante>),
    /// Les modèles trouvés dans LM Studio et Ollama, et ce que la personne avait choisi (« /externe 2 »).
    Externes(Vec<(String, String, String)>, String),
}

/// Où en est le moteur du modèle, vu de l'écran.
enum EtatMoteur {
    Rien,
    Preparation,
    /// L'appli l'a lancé et le modèle se charge.
    Demarrage { depuis: Instant, ligne: String },
    /// Un moteur lancé ailleurs est en train de se charger.
    Attente { depuis: Instant },
    Bloque(String),
    Impossible(String),
}

pub enum Cmd {
    Tour(String),
    Shell(String),
    Compacter,
    Effacer,
    Reprendre(PathBuf),
    Effort(String),
    Sante(Sante),
    /// Un autre dossier de travail, avec ses réglages relus.
    Dossier(Box<Config>),
    /// Un autre modèle : l'assistant garde sa conversation et parle désormais à celui-ci.
    Modele(Box<Config>),
    /// ComfyUI vient d'être réglé : la commande qui le lance et son dossier. L'assistant peut créer des images et des vidéos.
    Comfyui(Vec<String>, PathBuf),
    /// Revenir juste avant le `rang`-ième message de la personne (dont voici le texte).
    Rembobiner { rang: usize, texte: String },
    /// Mettre une conversation enregistrée à la corbeille (None : celle en cours).
    Supprimer(Option<PathBuf>),
    Annuler,
    Quitter,
}

struct FacadeCanal {
    tx: Sender<Msg>,
}

impl Facade for FacadeCanal {
    fn emettre(&mut self, ev: Ev) {
        let _ = self.tx.send(Msg::Ev(ev));
    }
    fn demander(&mut self, d: Demande) -> Decision {
        let (rtx, rrx) = mpsc::channel();
        if self.tx.send(Msg::Demande(d, rtx)).is_err() {
            return Decision::Non;
        }
        rrx.recv().unwrap_or(Decision::Non)
    }
    fn liberer_carte(&mut self) -> bool {
        let (rtx, rrx) = mpsc::channel();
        self.tx.send(Msg::PauseMoteur(rtx)).is_ok() && rrx.recv().unwrap_or(false)
    }
    fn reprendre_carte(&mut self) {
        let _ = self.tx.send(Msg::RepriseMoteur);
    }
}

/// Le fil qui possède l'assistant et exécute les ordres de l'écran.
/// Une panne dans un ordre ne l'arrête pas : la conversation est relue sur le disque et la fenêtre reprend la main.
fn fil_agent(mut agent: Agent, rx: Receiver<Cmd>, tx: Sender<Msg>, ouverte: Arc<Mutex<PathBuf>>) {
    let mut f = FacadeCanal { tx };
    while let Ok(cmd) = rx.recv() {
        let panne = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| executer_ordre(&mut agent, cmd, &mut f)));
        *ouverte.lock().unwrap() = agent.session.fichier.clone();
        match panne {
            Ok(true) => {}
            Ok(false) => break,
            Err(_) => {
                agent.genere.store(false, Ordering::Relaxed);
                if agent.messages.is_empty() {
                    agent.messages = session::charger(&agent.session.fichier).unwrap_or_default();
                }
                f.emettre(Ev::Erreur(t!("Atelier a rencontré une panne interne pendant cette action. La conversation est gardée : vous pouvez continuer.").to_string()));
                f.emettre(Ev::FinTour);
            }
        }
    }
}

/// « # une consigne » tient sur une ligne ; un texte plus long qui commence par « # » est une demande mise en forme.
fn consigne_a_noter(texte: &str) -> Option<&str> {
    texte.strip_prefix('#').filter(|r| !texte.contains('\n') && !r.starts_with('#')).map(str::trim)
}

/// Exécute un ordre de l'écran. Faux quand il faut s'arrêter.
fn executer_ordre(agent: &mut Agent, cmd: Cmd, f: &mut FacadeCanal) -> bool {
    {
        match cmd {
            Cmd::Tour(texte) => {
                let _ = agent.tour(&texte, f);
            }
            Cmd::Shell(commande) => {
                agent.annule.store(false, Ordering::Relaxed);
                let id = format!("direct-{}", agent.messages.len());
                f.emettre(Ev::OutilDebut { id: id.clone(), resume: t!("Commande({commande})", commande = tronquer(&commande, 90)) });
                let s = tools::lancer_commande(&agent.cfg, &commande, None, &agent.annule);
                f.emettre(Ev::OutilFin { id, ok: !s.erreur, apercu: s.apercu.clone(), vue: Vue::Rien });
                f.emettre(Ev::Info(tools::tronquer_milieu(&s.texte, 4000)));
                agent.messages.push(serde_json::json!({"role": "user", "content":
                    format!("{}{}", t!("[La personne a lancé elle-même cette commande : {commande}]\n[Sortie]\n", commande = commande), s.texte)}));
                agent.enregistrer_tout(f);
                f.emettre(Ev::FinTour);
            }
            Cmd::Compacter => agent.compacter_a_la_demande(f),
            Cmd::Effacer => {
                agent.effacer();
                f.emettre(Ev::Efface);
            }
            Cmd::Reprendre(fichier) => {
                if agent.reprendre(&fichier) {
                    f.emettre(Ev::Charge(agent.messages.clone()));
                    f.emettre(Ev::Info(t!("Conversation reprise. Vous pouvez continuer.").to_string()));
                } else {
                    f.emettre(Ev::Erreur(t!("Cette conversation n'a pas pu être relue.").to_string()));
                }
            }
            Cmd::Effort(e) => agent.cfg.effort = e,
            Cmd::Sante(s) => {
                if !s.modele.is_empty() {
                    agent.cfg.model = s.modele;
                }
                if s.max_context > 0 {
                    agent.cfg.max_context = s.max_context;
                }
                // le modèle d'un autre programme : ce qu'il lit se sait autrement (voir `lire_le_moteur_externe`)
                if agent.cfg.externe.is_none() {
                    agent.cfg.images = s.images;
                    agent.cfg.images_connu = true;
                }
            }
            Cmd::Dossier(c) => {
                // Un autre dossier, c'est un autre projet : ses réglages sont relus, et les accords donnés pour
                // l'ancien (« ne plus demander », modifications acceptées) ne le suivent pas.
                let c = *c;
                let mode = c.mode;
                {
                    let mut p = agent.perms.lock().unwrap();
                    *p = crate::permissions::Permissions::nouvelles(&c);
                    p.mode = mode;
                }
                agent.cfg.cwd = c.cwd;
                agent.cfg.allow = c.allow;
                agent.cfg.deny = c.deny;
                agent.cfg.mode = mode;
                agent.cfg.reglages_ignores = c.reglages_ignores;
                agent.cfg.reglages_illisibles = c.reglages_illisibles;
                agent.effacer();
                f.emettre(Ev::Efface);
                if let Some(avis) = agent.cfg.avis_reglages_ignores() {
                    f.emettre(Ev::Info(avis));
                }
            }
            Cmd::Modele(c) => {
                // Seul ce qui concerne le modèle change : la conversation (agent.messages) reste telle quelle.
                let c = *c;
                agent.cfg.base_url = c.base_url;
                agent.cfg.model = c.model;
                agent.cfg.nom_affiche = c.nom_affiche;
                agent.cfg.max_context = c.max_context;
                agent.cfg.effort = c.effort;
                agent.cfg.strata_config = c.strata_config;
                agent.cfg.moteur_cmd = c.moteur_cmd;
                agent.cfg.moteur_cwd = c.moteur_cwd;
                agent.cfg.moteur_auto = c.moteur_auto;
                agent.cfg.externe = c.externe;
            }
            Cmd::Comfyui(commande, dossier) => (agent.cfg.image_cmd, agent.cfg.image_cwd) = (Some(commande), Some(dossier)),
            Cmd::Rembobiner { rang, texte } => match agent.rembobiner(rang, &texte) {
                Some(retire) => {
                    f.emettre(Ev::Charge(agent.messages.clone()));
                    f.emettre(Ev::Rembobine(retire));
                }
                None => f.emettre(Ev::Erreur(t!("Ce message n'a pas été retrouvé dans la conversation : rien n'a changé.").to_string())),
            },
            Cmd::Supprimer(fichier) => {
                let fichier = fichier.unwrap_or_else(|| agent.session.fichier.clone());
                let en_cours = fichier == agent.session.fichier;
                if en_cours {
                    // la conversation affichée part à la corbeille : on repart d'une conversation vide
                    agent.effacer();
                    f.emettre(Ev::Efface);
                }
                if !fichier.is_file() {
                    f.emettre(Ev::Info(t!("Cette conversation n'était pas encore enregistrée : il n'y a rien à mettre à la corbeille.").to_string()));
                } else {
                    match session::mettre_a_la_corbeille(&fichier) {
                        Ok(c) => f.emettre(Ev::Info(t!("Conversation mise à la corbeille d'Atelier : {chemin}. Pour la récupérer, remettez ce fichier dans le dossier « sessions ».", chemin = c.display()))),
                        Err(e) => f.emettre(Ev::Erreur(t!("La conversation n'a pas pu être mise à la corbeille : {e}", e = e))),
                    }
                }
            }
            Cmd::Annuler => match tools::annuler_derniere(&mut agent.etat) {
                Ok((chemin, copie)) => {
                    f.emettre(Ev::Info(t!("Modification défaite : {chemin} est revenu à son état d'avant.", chemin = chemin.display())));
                    if let Some(c) = copie {
                        f.emettre(Ev::Info(t!("Ce fichier avait encore changé depuis : cette version est gardée dans {copie}.", copie = c.display())));
                    }
                }
                Err(e) => f.emettre(Ev::Erreur(e)),
            },
            Cmd::Quitter => return false,
        }
    }
    true
}

struct Accord {
    demande: Demande,
    reponse: Sender<Decision>,
    choix: usize,
}

#[derive(Default)]
struct Saisie {
    car: Vec<char>,
    curseur: usize,
}

impl Saisie {
    fn texte(&self) -> String {
        self.car.iter().collect()
    }
    fn mettre(&mut self, t: &str) {
        self.car = t.chars().collect();
        self.curseur = self.car.len();
    }
    fn inserer(&mut self, c: char) {
        self.car.insert(self.curseur, c);
        self.curseur += 1;
    }
    fn vider(&mut self) {
        self.car.clear();
        self.curseur = 0;
    }
    fn debut_ligne(&self) -> usize {
        self.car[..self.curseur].iter().rposition(|&c| c == '\n').map(|i| i + 1).unwrap_or(0)
    }
    fn fin_ligne(&self) -> usize {
        self.car[self.curseur..].iter().position(|&c| c == '\n').map(|i| self.curseur + i).unwrap_or(self.car.len())
    }
    fn plusieurs_lignes(&self) -> bool {
        self.car.contains(&'\n')
    }
    fn monter(&mut self) {
        let d = self.debut_ligne();
        if d == 0 {
            return;
        }
        let col = self.curseur - d;
        let fin_prec = d - 1;
        let debut_prec = self.car[..fin_prec].iter().rposition(|&c| c == '\n').map(|i| i + 1).unwrap_or(0);
        self.curseur = (debut_prec + col).min(fin_prec);
    }
    fn descendre(&mut self) {
        let f = self.fin_ligne();
        if f == self.car.len() {
            return;
        }
        let col = self.curseur - self.debut_ligne();
        let debut_suiv = f + 1;
        let fin_suiv = self.car[debut_suiv..].iter().position(|&c| c == '\n').map(|i| debut_suiv + i).unwrap_or(self.car.len());
        self.curseur = (debut_suiv + col).min(fin_suiv);
    }
    fn mot_gauche(&mut self) {
        while self.curseur > 0 && self.car[self.curseur - 1].is_whitespace() {
            self.curseur -= 1;
        }
        while self.curseur > 0 && !self.car[self.curseur - 1].is_whitespace() {
            self.curseur -= 1;
        }
    }
    fn mot_droite(&mut self) {
        while self.curseur < self.car.len() && self.car[self.curseur].is_whitespace() {
            self.curseur += 1;
        }
        while self.curseur < self.car.len() && !self.car[self.curseur].is_whitespace() {
            self.curseur += 1;
        }
    }
}

pub struct App {
    cfg: Config,
    /// Vrai dans la fenêtre, faux dans un terminal : les touches n'y sont pas les mêmes.
    en_fenetre: bool,
    blocs: Vec<Entree>,
    saisie: Saisie,
    historique: Vec<String>,
    pos_historique: Option<usize>,
    file: VecDeque<String>,
    /// Les messages écrits pendant le travail, que le modèle lit entre deux étapes (partagée avec lui).
    suite: Arc<Mutex<VecDeque<String>>>,
    defilement: usize,
    occupe: bool,
    debut_tour: Instant,
    activite: String,
    usage: Option<Usage>,
    vitesse: Option<f64>,
    sante: Option<Sante>,
    sante_connue: bool,
    moteur: Option<Moteur>,
    etat_moteur: EtatMoteur,
    /// La page « Vidéo » occupe la carte graphique : aucun moteur ne part en attendant. Si quelqu'un en a demandé un entre
    /// temps, il part à la fin.
    carte_prise: bool,
    relance_voulue: bool,
    accord: Option<Accord>,
    choix_menu: usize,
    reprise: Option<Vec<session::Resume>>,
    montrer_reflexion: bool,
    dernier_ctrl_c: Option<Instant>,
    note: Option<(String, Instant)>,
    image: u64,
    quitter: bool,
    perms: Arc<Mutex<Permissions>>,
    annule: Arc<AtomicBool>,
    /// « Envoyer maintenant » : couper la réponse en cours (partagé avec l'assistant), et savoir s'il écrit.
    coupe: Arc<AtomicBool>,
    genere: Arc<AtomicBool>,
    /// Le fichier de la conversation ouverte : c'est lui qui la désigne dans la liste, pas son nom.
    pub ouverte: Arc<Mutex<PathBuf>>,
    tx_cmd: Sender<Cmd>,
    rx_msg: Receiver<Msg>,
    tx_msg: Sender<Msg>,
    /// L'adresse que la surveillance du serveur interroge (elle change si l'on passe à LM Studio ou Ollama).
    adresse: Arc<Mutex<String>>,
    /// Les modèles trouvés dans LM Studio et Ollama à la dernière recherche : (programme, adresse, modèle).
    externes: Vec<(String, String, String)>,
}

impl App {
    pub fn nouvelle(cfg: Config) -> App {
        let agent = Agent::nouveau(cfg.clone());
        let perms = agent.perms.clone();
        let annule = agent.annule.clone();
        let coupe = agent.coupe.clone();
        let genere = agent.genere.clone();
        let suite = agent.suite.clone();
        let (tx_cmd, rx_cmd) = mpsc::channel();
        let (tx_msg, rx_msg) = mpsc::channel();
        let tx = tx_msg.clone();
        let ouverte = Arc::new(Mutex::new(agent.session.fichier.clone()));
        let o = ouverte.clone();
        std::thread::spawn(move || fil_agent(agent, rx_cmd, tx, o));
        let adresse = Arc::new(Mutex::new(cfg.base_url.clone()));
        let avis = cfg.avis_reglages_ignores();
        App {
            cfg,
            blocs: avis.into_iter().map(|t| Entree { bloc: Bloc::Info(t), cache: None }).collect(),
            saisie: Saisie::default(),
            historique: Vec::new(),
            pos_historique: None,
            file: VecDeque::new(),
            suite,
            defilement: 0,
            occupe: false,
            debut_tour: Instant::now(),
            activite: String::new(),
            usage: None,
            vitesse: None,
            sante: None,
            en_fenetre: false,
            sante_connue: false,
            moteur: None,
            etat_moteur: EtatMoteur::Rien,
            carte_prise: false,
            relance_voulue: false,
            accord: None,
            choix_menu: 0,
            reprise: None,
            montrer_reflexion: false,
            dernier_ctrl_c: None,
            note: None,
            image: 0,
            quitter: false,
            perms,
            annule,
            coupe,
            genere,
            ouverte,
            tx_cmd,
            rx_msg,
            tx_msg,
            adresse,
            externes: Vec::new(),
        }
    }

    fn mode(&self) -> Mode {
        self.perms.lock().unwrap().mode
    }

    fn ajouter(&mut self, bloc: Bloc) {
        self.blocs.push(Entree { bloc, cache: None });
    }

    fn info(&mut self, texte: impl Into<String>) {
        self.ajouter(Bloc::Info(texte.into()));
    }

    pub fn appliquer_sante(&mut self, s: Option<Sante>) {
        self.sante_connue = true;
        if let Some(s) = &s {
            if s.max_context > 0 {
                self.cfg.max_context = s.max_context;
            }
            if !s.modele.is_empty() {
                self.cfg.model = s.modele.clone();
            }
            let change = self.sante.as_ref().is_none_or(|a| a.modele != s.modele || a.max_context != s.max_context);
            if change {
                let _ = self.tx_cmd.send(Cmd::Sante(s.clone()));
            }
        }
        self.sante = s;
        if self.pret() {
            // Le modèle est prêt : ce qui attendait part.
            if self.en_demarrage() {
                self.etat_moteur = EtatMoteur::Rien;
            }
            if !self.occupe {
                if let Some(suivant) = self.file.pop_front() {
                    self.envoyer(suivant);
                }
            }
        } else if self.sante.is_none() && !self.en_demarrage() && !self.carte_prise && !self.occupe {
            self.rendre_la_file();
        }
    }

    fn pret(&self) -> bool {
        self.sante.as_ref().is_some_and(|s| s.charge)
    }

    fn en_demarrage(&self) -> bool {
        matches!(self.etat_moteur, EtatMoteur::Preparation | EtatMoteur::Demarrage { .. } | EtatMoteur::Attente { .. })
    }

    /// Ce qui attendait le modèle revient dans la zone de saisie quand il ne viendra pas.
    fn rendre_la_file(&mut self) {
        if self.file.is_empty() {
            return;
        }
        let texte = self.file.drain(..).collect::<Vec<_>>().join("\n");
        if self.saisie.car.is_empty() {
            self.saisie.mettre(&texte);
        }
    }

    /// Regarde si un moteur tourne ; sinon le lance. Le travail se fait dans un fil : l'écran reste vif.
    pub fn lancer_moteur(&mut self) {
        if self.carte_prise {
            self.relance_voulue = true;
            return;
        }
        if self.en_demarrage() || self.pret() {
            return;
        }
        self.etat_moteur = EtatMoteur::Preparation;
        let cfg = self.cfg.clone();
        let tx = self.tx_msg.clone();
        let tx_lignes = self.tx_msg.clone();
        std::thread::spawn(move || {
            let sur: moteur::SurLigne = std::sync::Arc::new(move |l| {
                let _ = tx_lignes.send(Msg::LigneMoteur(l));
            });
            let _ = tx.send(Msg::Depart(moteur::preparer(&cfg, sur)));
        });
    }

    /// Arrête le moteur si c'est l'appli qui l'a lancé. Renvoie vrai s'il y en avait un.
    pub fn arreter_moteur(&mut self) -> bool {
        match self.moteur.take() {
            Some(mut m) => {
                m.arreter();
                true
            }
            None => false,
        }
    }

    pub fn moteur_lance_ici(&self) -> bool {
        self.moteur.is_some()
    }

    /// Vérifie de temps en temps que le moteur lancé par l'appli vit toujours.
    fn surveiller_moteur(&mut self) {
        let Some(m) = &mut self.moteur else {
            if let EtatMoteur::Attente { depuis } = &self.etat_moteur {
                if depuis.elapsed() > Duration::from_secs(DELAI_MOTEUR_S) {
                    self.etat_moteur = EtatMoteur::Impossible(t!("Le moteur lancé ailleurs n'est pas prêt après dix minutes.").to_string());
                    self.rendre_la_file();
                }
            }
            return;
        };
        if let Some(code) = m.termine() {
            let fin = m.fin_du_journal(6);
            self.moteur = None;
            self.etat_moteur = EtatMoteur::Impossible(t!("Le moteur s'est arrêté (code {code}). /demarrer pour le relancer.", code = code));
            self.ajouter(Bloc::Erreur(t!("Le moteur du modèle s'est arrêté (code {code}).\n{fin}", code = code, fin = fin)));
            self.rendre_la_file();
        } else if matches!(&self.etat_moteur, EtatMoteur::Demarrage { depuis, .. } if depuis.elapsed() > Duration::from_secs(DELAI_MOTEUR_S)) {
            self.etat_moteur = EtatMoteur::Impossible(t!("Le moteur n'est pas prêt après dix minutes. /arreter puis /demarrer pour réessayer.").to_string());
            self.rendre_la_file();
        }
    }

    /// Lance la surveillance du serveur : une question légère toutes les quelques secondes.
    pub fn surveiller_serveur(&self) {
        let tx = self.tx_msg.clone();
        let adresse = self.adresse.clone();
        std::thread::spawn(move || loop {
            let url = adresse.lock().unwrap().clone();
            let s = api::sante(&url, Duration::from_millis(1500));
            if tx.send(Msg::Sante(s)).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs(2));
        });
    }

    fn finir_reflexion(&mut self) {
        if let Some(Entree { bloc: Bloc::Reflexion { debut, secondes, .. }, cache }) = self.blocs.last_mut() {
            if secondes.is_none() {
                *secondes = Some(debut.elapsed().as_secs());
                *cache = None;
            }
        }
    }

    fn recevoir(&mut self, msg: Msg) {
        match msg {
            Msg::Sante(s) => self.appliquer_sante(s),
            Msg::LigneMoteur(l) => {
                if let EtatMoteur::Demarrage { ligne, .. } = &mut self.etat_moteur {
                    *ligne = l;
                }
            }
            Msg::MoteurArrete => {
                self.etat_moteur = EtatMoteur::Rien;
                self.sante = None;
                self.lancer_moteur();
            }
            Msg::Depart(depart) => match depart {
                Depart::DejaPret => self.etat_moteur = EtatMoteur::Rien,
                Depart::DejaEnCours => self.etat_moteur = EtatMoteur::Attente { depuis: Instant::now() },
                Depart::Lance(mut m) if self.carte_prise => {
                    // il démarrait quand une vidéo a pris la carte graphique : il repartira après elle
                    self.etat_moteur = EtatMoteur::Rien;
                    self.relance_voulue = true;
                    std::thread::spawn(move || m.arreter());
                }
                Depart::Lance(m) => {
                    self.etat_moteur = EtatMoteur::Demarrage { depuis: m.debut, ligne: String::new() };
                    self.moteur = Some(m);
                }
                Depart::Bloque(t) => {
                    self.etat_moteur = EtatMoteur::Bloque(t);
                    self.rendre_la_file();
                }
                Depart::Impossible(t) => {
                    self.etat_moteur = EtatMoteur::Impossible(t);
                    self.rendre_la_file();
                }
            },
            Msg::Demande(demande, reponse) => {
                self.finir_reflexion();
                self.accord = Some(Accord { demande, reponse, choix: 0 });
            }
            Msg::PauseMoteur(reponse) => match self.moteur.take() {
                Some(mut m) => {
                    self.etat_moteur = EtatMoteur::Rien;
                    self.sante = None;
                    // L'arrêt peut prendre quelques secondes : il se fait à part pour ne pas figer l'écran.
                    std::thread::spawn(move || {
                        m.arreter();
                        let _ = reponse.send(true);
                    });
                }
                None => {
                    let _ = reponse.send(false);
                }
            },
            Msg::Etat(s) => {
                self.appliquer_sante(s);
                self.dire_etat();
            }
            Msg::Externes(liste, choix) => {
                self.externes = liste;
                self.externe_choisi(&choix);
            }
            Msg::RepriseMoteur => {
                // la sonde a pu revoir l'ancien moteur pendant son arrêt : cet état périmé empêcherait la relance
                self.sante = None;
                if matches!(self.etat_moteur, EtatMoteur::Bloque(_) | EtatMoteur::Impossible(_)) {
                    self.etat_moteur = EtatMoteur::Rien;
                }
                self.lancer_moteur();
            }
            Msg::CarteRendue(relancer) => {
                self.carte_prise = false;
                if std::mem::take(&mut self.relance_voulue) || relancer {
                    self.recevoir(Msg::RepriseMoteur);
                }
            }
            Msg::Comfyui(commande, dossier) => self.regler_comfyui(commande, dossier),
            Msg::Ev(ev) => self.evenement(ev),
        }
    }

    /// ComfyUI est prêt à servir, et c'est écrit dans les réglages : la fenêtre et l'assistant l'apprennent.
    pub fn regler_comfyui(&mut self, commande: Vec<String>, dossier: PathBuf) {
        (self.cfg.image_cmd, self.cfg.image_cwd) = (Some(commande.clone()), Some(dossier.clone()));
        let _ = self.tx_cmd.send(Cmd::Comfyui(commande, dossier));
    }

    fn evenement(&mut self, ev: Ev) {
        match ev {
            Ev::Attente => self.activite = t!("En attente du modèle").to_string(),
            Ev::Memoire(n) => {
                if n > 0 {
                    self.cfg.max_context = n;
                }
            }
            Ev::Lecture { fait, total } => {
                self.activite = t!("Lecture de la conversation {n} %", n = (fait * 100 / total.max(1)).min(100));
            }
            Ev::Reflexion(t) => {
                self.activite = t!("Réflexion").to_string();
                match self.blocs.last_mut() {
                    Some(Entree { bloc: Bloc::Reflexion { texte, secondes: None, .. }, cache }) => {
                        texte.push_str(&t);
                        *cache = None;
                    }
                    _ => self.ajouter(Bloc::Reflexion { texte: t, debut: Instant::now(), secondes: None }),
                }
            }
            Ev::Texte(t) => {
                self.activite = t!("Rédaction").to_string();
                self.finir_reflexion();
                match self.blocs.last_mut() {
                    Some(Entree { bloc: Bloc::Texte(texte), cache }) => {
                        texte.push_str(&t);
                        *cache = None;
                    }
                    _ => self.ajouter(Bloc::Texte(t)),
                }
            }
            Ev::OutilPrepare(nom) => {
                self.finir_reflexion();
                self.activite = t!("Prépare une action ({nom})", nom = nom);
            }
            Ev::OutilDebut { id, resume } => {
                self.finir_reflexion();
                self.activite = resume.clone();
                self.ajouter(Bloc::Outil { id, resume, etat: EtatOutil::EnCours, apercu: String::new(), vue: Vue::Rien });
            }
            Ev::OutilFin { id, ok, apercu, vue } => {
                for e in self.blocs.iter_mut().rev() {
                    if let Bloc::Outil { id: i, etat, apercu: a, vue: v, .. } = &mut e.bloc {
                        if *i == id {
                            *etat = if ok { EtatOutil::Ok } else { EtatOutil::Echec };
                            *a = apercu;
                            *v = vue;
                            e.cache = None;
                            break;
                        }
                    }
                }
            }
            Ev::Activite(t) => self.activite = t!("Assistant secondaire : {t}", t = t),
            Ev::Avancement(t) => self.activite = t,
            Ev::Usage { usage, vitesse } => {
                self.usage = Some(usage);
                if vitesse.is_some() {
                    self.vitesse = vitesse;
                }
            }
            Ev::Info(t) => self.info(t),
            Ev::Erreur(t) => self.ajouter(Bloc::Erreur(t)),
            Ev::RendreSaisie(t) => {
                // Le message n'est pas parti : on le retire de l'écran et on le rend à la personne.
                if let Some(i) = self.blocs.iter().rposition(|e| matches!(&e.bloc, Bloc::Personne(p) if *p == t)) {
                    self.blocs.truncate(i);
                }
                if self.saisie.car.is_empty() {
                    self.saisie.mettre(&t);
                }
                self.file.clear();
            }
            Ev::Efface => {
                self.blocs.clear();
                self.usage = None;
                self.defilement = 0;
            }
            Ev::Charge(messages) => {
                self.blocs.clear();
                self.usage = None;
                self.defilement = 0;
                self.reconstruire(&messages);
            }
            Ev::Rembobine(texte) => {
                self.saisie.mettre(&texte);
                self.info(t!(
                    "Conversation ramenée juste avant ce message : il est revenu dans la zone de saisie, à modifier ou à renvoyer. La version complète est gardée dans la liste des conversations. Les fichiers modifiés entre-temps ne sont pas défaits (/annuler pour ça)."
                ));
            }
            Ev::FinTour => {
                self.finir_reflexion();
                self.occupe = false;
                self.activite.clear();
                // Ce que la personne a écrit pendant le travail et que le modèle n'a pas eu le temps de lire part
                // maintenant (ces messages sont déjà affichés).
                let restes: Vec<String> = self.suite.lock().unwrap().drain(..).collect();
                if !restes.is_empty() {
                    self.occupe = true;
                    self.debut_tour = Instant::now();
                    self.activite = t!("En attente du modèle").to_string();
                    self.annule.store(false, Ordering::Relaxed);
                    let _ = self.tx_cmd.send(Cmd::Tour(restes.join("\n\n")));
                } else if let Some(suivant) = self.file.pop_front() {
                    self.envoyer(suivant);
                }
            }
        }
    }

    /// Refait l'affichage d'une conversation relue sur le disque.
    fn reconstruire(&mut self, messages: &[Value]) {
        for m in messages {
            match m.get("role").and_then(Value::as_str) {
                Some("user") => {
                    let t = session::texte_de(&m["content"]);
                    if t.starts_with("[Résumé automatique") || t.starts_with(crate::agent::entete_resume()) {
                        self.info(t!("Début de conversation résumé (les échanges d'origine sont archivés)."));
                    } else if !t.starts_with("[Rappel automatique]") && !t.starts_with(crate::agent::entete_rappel()) && !crate::agent::est_une_capture(&t) {
                        self.ajouter(Bloc::Personne(t));
                    }
                }
                Some("assistant") => {
                    let t = session::texte_de(&m["content"]);
                    if !t.trim().is_empty() {
                        self.ajouter(Bloc::Texte(t));
                    }
                    for a in m.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
                        let nom = a.pointer("/function/name").and_then(Value::as_str).unwrap_or("");
                        let args: Value = a
                            .pointer("/function/arguments")
                            .and_then(Value::as_str)
                            .and_then(|s| serde_json::from_str(s).ok())
                            .unwrap_or(Value::Null);
                        self.ajouter(Bloc::Outil {
                            id: a.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                            resume: tools::resume(&self.cfg, nom, &args),
                            etat: EtatOutil::Ok,
                            apercu: String::new(),
                            vue: if nom == "TodoWrite" { Vue::Taches(tools::lire_taches(&args).unwrap_or_default()) } else { Vue::Rien },
                        });
                    }
                }
                Some("tool") => {
                    // ce que l'outil a répondu : sa première ligne, sous l'action
                    let id = m.get("tool_call_id").and_then(Value::as_str).unwrap_or("");
                    let reponse = session::texte_de(&m["content"]);
                    let ligne: String = reponse.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(200).collect();
                    let echec = m.get("echec").and_then(Value::as_bool).unwrap_or(false) || reponse == tm!("La personne a refusé cette action. Ne la retentez pas : attendez ses consignes.");
                    if let Some(Bloc::Outil { apercu, etat, .. }) = self.blocs.iter_mut().rev().map(|e| &mut e.bloc).find(|b| matches!(b, Bloc::Outil { id: i, .. } if i == id && !id.is_empty())) {
                        *apercu = ligne;
                        if echec {
                            *etat = EtatOutil::Echec;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn envoyer(&mut self, texte: String) {
        self.ajouter(Bloc::Personne(texte.clone()));
        self.occupe = true;
        self.debut_tour = Instant::now();
        self.activite = t!("En attente du modèle").to_string();
        self.defilement = 0;
        self.annule.store(false, Ordering::Relaxed);
        let _ = self.tx_cmd.send(Cmd::Tour(texte));
    }

    fn occuper(&mut self, activite: &str) {
        self.occupe = true;
        self.debut_tour = Instant::now();
        self.activite = activite.to_string();
    }

    /// Vrai si des messages écrits pendant le travail attendent que le modèle les lise.
    pub fn messages_en_attente(&self) -> bool {
        !self.suite.lock().unwrap().is_empty()
    }

    /// « Envoyer maintenant » : le texte saisi (s'il y en a) rejoint les messages en attente, et la réponse que le
    /// modèle écrit en ce moment est coupée pour qu'il les lise tout de suite. Si un outil travaille, rien n'est
    /// coupé : le message est lu dès la fin de l'outil.
    pub fn envoyer_maintenant(&mut self) {
        if !self.saisie.texte().trim().is_empty() {
            self.valider();
        }
        if !self.occupe || !self.messages_en_attente() {
            return;
        }
        if self.genere.load(Ordering::Relaxed) {
            self.coupe.store(true, Ordering::Relaxed);
            self.note = Some((t!("Envoyé maintenant : le modèle s'arrête et lit votre message").to_string(), Instant::now()));
        } else {
            self.note = Some((t!("Une action est en cours : votre message sera lu dès qu'elle finit").to_string(), Instant::now()));
        }
    }

    fn valider(&mut self) {
        let texte = self.saisie.texte().trim().to_string();
        if texte.is_empty() {
            return;
        }
        self.saisie.vider();
        self.pos_historique = None;
        if self.historique.last() != Some(&texte) {
            self.historique.push(texte.clone());
        }
        if let Some(liste) = self.reprise.take() {
            if let Ok(n) = texte.parse::<usize>() {
                match liste.get(n.wrapping_sub(1)) {
                    Some(r) => {
                        let _ = self.tx_cmd.send(Cmd::Reprendre(r.fichier.clone()));
                    }
                    None => self.info(t!("Ce numéro n'est pas dans la liste.")),
                }
                return;
            }
        }
        if texte.starts_with('/') {
            self.commande(&texte);
            return;
        }
        if self.occupe {
            if let Some(note) = consigne_a_noter(&texte) {
                self.noter_memoire(note);
            } else if texte.starts_with('!') {
                // Une commande à lancer soi-même attend la fin du travail en cours.
                self.file.push_back(texte);
            } else {
                // Le modèle lira ce message entre deux étapes de son travail, sans attendre la fin.
                self.ajouter(Bloc::Personne(texte.clone()));
                self.suite.lock().unwrap().push_back(texte);
                self.note = Some((t!("Le modèle lira votre message à la prochaine étape").to_string(), Instant::now()));
            }
            return;
        }
        if (self.en_demarrage() || self.carte_prise) && !self.pret() && !texte.starts_with('!') && consigne_a_noter(&texte).is_none() {
            // Le modèle se charge encore, ou une vidéo occupe la carte : la demande partira toute seule dès qu'il sera prêt.
            self.file.push_back(texte);
            let note = if self.carte_prise { t!("Une vidéo est en cours : votre demande partira ensuite") } else { t!("Votre demande partira dès que le modèle sera prêt") };
            self.note = Some((note.to_string(), Instant::now()));
            return;
        }
        if let Some(c) = texte.strip_prefix('!') {
            let c = c.trim().to_string();
            if !c.is_empty() {
                self.ajouter(Bloc::Personne(format!("!{c}")));
                self.occuper(t!("Commande en cours"));
                self.annule.store(false, Ordering::Relaxed);
                let _ = self.tx_cmd.send(Cmd::Shell(c));
            }
            return;
        }
        if let Some(note) = consigne_a_noter(&texte) {
            self.noter_memoire(note);
            return;
        }
        self.envoyer(texte);
    }

    /// « # … » ajoute une ligne au fichier de consignes du projet.
    fn noter_memoire(&mut self, note: &str) {
        if note.is_empty() {
            return;
        }
        let fichier = self.cfg.cwd.join("ATELIER.md");
        let ancien = std::fs::read_to_string(&fichier).unwrap_or_default();
        let nouveau = if ancien.trim().is_empty() {
            t!("# Consignes du projet\n\n- {note}\n", note = note)
        } else {
            format!("{}\n- {note}\n", ancien.trim_end())
        };
        match std::fs::write(&fichier, nouveau) {
            Ok(()) => self.info(t!("Noté dans {fichier} (lu au début de chaque nouvelle conversation).", fichier = fichier.display())),
            Err(e) => self.ajouter(Bloc::Erreur(t!("Impossible d'écrire {fichier} : {e}", e = e, fichier = fichier.display()))),
        }
    }

    fn libre(&mut self) -> bool {
        if self.occupe {
            self.info(t!("Attendez la fin du travail en cours (ou Échap pour l'interrompre)."));
        }
        !self.occupe
    }

    fn commande(&mut self, texte: &str) {
        let (nom, reste) = texte.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((texte, ""));
        let nom = nom.to_lowercase();
        match nom.as_str() {
            "/aide" | "/help" | "/?" => self.aide(),
            "/nouveau" | "/effacer" | "/clear" | "/new" => {
                if self.libre() {
                    let _ = self.tx_cmd.send(Cmd::Effacer);
                }
            }
            "/compacter" | "/compact" => {
                if self.libre() {
                    self.occuper(t!("Résumé de la conversation"));
                    self.annule.store(false, Ordering::Relaxed);
                    let _ = self.tx_cmd.send(Cmd::Compacter);
                }
            }
            "/langue" | "/lang" | "/language" => {
                let demande = crate::langue::normaliser(reste);
                let liste = crate::langue::disponibles().iter().map(|(c, n)| format!("{c} ({n})")).collect::<Vec<_>>().join(", ");
                if demande.is_empty() {
                    self.info(t!("Langue actuelle : {code}. Langues disponibles : {liste} (exemple : /langue en).", code = crate::langue::code(), liste = liste));
                } else if crate::langue::connue(&demande) {
                    crate::langue::choisir(&demande);
                    crate::config::retenir_langue(&demande);
                    self.info(t!("Langue de l'interface : {code}. Les consignes données au modèle et les polices suivront au prochain lancement d'Atelier.", code = demande));
                } else {
                    self.info(t!("La langue « {code} » n'est pas disponible. Langues disponibles : {liste}.", code = demande, liste = liste));
                }
            }
            "/effort" | "/reflechir" => match normaliser_effort(reste) {
                Some(e) => {
                    self.cfg.effort = e.clone();
                    let _ = self.tx_cmd.send(Cmd::Effort(e.clone()));
                    self.info(t!("Réflexion réglée sur « {e} ».", e = e));
                }
                None => self.info(t!(
                    "Réflexion actuelle : « {effort} ». Choix possibles : {choix} (exemple : /effort xhigh).",
                    effort = self.cfg.effort,
                    choix = EFFORTS.join(", ")
                )),
            },
            "/mode" => {
                let nouveau = if reste.is_empty() { Some(self.mode().suivant()) } else { Mode::depuis(reste) };
                match nouveau {
                    Some(m) => {
                        self.perms.lock().unwrap().mode = m;
                        self.info(t!("Mode : {mode}.", mode = m.nom()));
                    }
                    None if reste.trim().eq_ignore_ascii_case("auto") => self.info(t!(
                        "Le mode « auto » n'existe pas dans Atelier. Modes possibles : normal, modifs, plan, sansquestion, tout."
                    )),
                    None => self.info(t!("Modes possibles : normal, modifs, plan, sansquestion, tout.")),
                }
            }
            "/contexte" | "/context" | "/cout" | "/cost" => {
                let max = self.cfg.max_context;
                let seuil = crate::agent::seuil_compactage(&self.cfg);
                match self.usage {
                    Some(u) => {
                        let total = u.prompt + u.reponse;
                        let v = self.vitesse.map(|v| t!(" Vitesse : {v} jetons par seconde.", v = format!("{v:.0}"))).unwrap_or_default();
                        self.info(t!(
                            "Mémoire utilisée : {total} jetons sur {max} ({part} %). Dernier envoi : {lus} jetons lus, dont {en_cache} déjà en mémoire ; {ecrits} écrits, dont {reflexion} de réflexion.{v}\nRésumé automatique à {seuil} jetons ({part_seuil} %).",
                            total = total,
                            max = max,
                            part = total * 100 / max.max(1),
                            lus = u.prompt,
                            en_cache = u.en_cache,
                            ecrits = u.reponse,
                            reflexion = u.reflexion,
                            v = v,
                            seuil = seuil,
                            part_seuil = seuil * 100 / max.max(1)
                        ));
                    }
                    None => self.info(t!(
                        "Rien d'envoyé pour l'instant. Mémoire du modèle : {max} jetons ; résumé automatique à {seuil} jetons.",
                        max = max,
                        seuil = seuil
                    )),
                }
            }
            "/annuler" | "/undo" => {
                if self.libre() {
                    let _ = self.tx_cmd.send(Cmd::Annuler);
                }
            }
            "/memoire" | "/memory" => {
                let liste = crate::agent::fichiers_memoire(&self.cfg);
                if liste.is_empty() {
                    self.info(t!("Aucun fichier de consignes. Écrivez « # votre consigne » pour en créer un dans ce dossier, ou /init."));
                } else {
                    let t: Vec<String> = liste.iter().map(|p| format!("- {}", p.display())).collect();
                    self.info(t!("Consignes lues au début de chaque conversation :\n{liste}", liste = t.join("\n")));
                }
            }
            "/init" => {
                if self.libre() {
                    self.envoyer(t!("Explorez ce projet (fichiers principaux, façon de le construire et de le tester, conventions), puis écrivez un fichier ATELIER.md à la racine : court, factuel, avec les commandes utiles et les règles à suivre pour y travailler. S'il existe déjà, améliorez-le sans rien perdre.").to_string());
                }
            }
            "/copier" | "/copy" => self.copier(),
            "/etat" | "/status" => {
                // la question au moteur part à côté : l'écran ne se fige pas si le moteur tarde à répondre
                let (tx, url) = (self.tx_msg.clone(), self.cfg.base_url.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Etat(api::sante(&url, Duration::from_millis(1500))));
                });
            }
            "/demarrer" | "/start" => {
                if self.pret() {
                    self.info(t!("Le modèle est déjà prêt."));
                } else if self.carte_prise {
                    self.relance_voulue = true;
                    self.info(t!("Une vidéo est en cours : le modèle de texte sera lancé juste après."));
                } else if self.en_demarrage() {
                    self.info(t!("Le moteur est déjà en train de démarrer."));
                } else {
                    self.info(t!("Lancement du moteur. Le chargement du modèle prend une à trois minutes et l'ordinateur peut ralentir pendant ce temps."));
                    self.lancer_moteur();
                }
            }
            "/arreter" | "/stop" => {
                if self.occupe {
                    self.info(t!("Attendez la fin du travail en cours (ou Échap pour l'interrompre)."));
                } else if let Some(mut m) = self.moteur.take() {
                    // L'arrêt peut prendre quelques secondes : il se fait à part pour ne pas figer l'écran.
                    std::thread::spawn(move || m.arreter());
                    self.etat_moteur = EtatMoteur::Rien;
                    self.sante = None;
                    self.rendre_la_file();
                    self.info(t!("Arrêt du moteur : la carte graphique se libère. /demarrer pour le relancer."));
                } else if self.sante.is_some() {
                    self.info(t!("Ce moteur n'a pas été lancé par Atelier (il vient de Strata) : Atelier ne l'arrête pas. Fermez la fenêtre de Strata pour l'arrêter."));
                } else {
                    self.info(t!("Aucun moteur ne tourne."));
                }
            }
            "/dossier" | "/cd" => {
                if reste.is_empty() {
                    self.info(t!("Dossier de travail : {dossier}", dossier = self.cfg.cwd.display()));
                } else if self.libre() {
                    let d = tools::resoudre(&self.cfg, reste);
                    if d.is_dir() {
                        // les réglages de ce dossier sont relus ; ceux qui touchent au moteur ne changent pas en route
                        let relu = Config::charger(d.clone(), Some(self.cfg.strata_config.clone()));
                        crate::api::regler_cle(self.cfg.cle_api());
                        self.cfg.cwd = d.clone();
                        self.cfg.allow = relu.allow.clone();
                        self.cfg.deny = relu.deny.clone();
                        self.cfg.mode = relu.mode;
                        let _ = self.tx_cmd.send(Cmd::Dossier(Box::new(relu)));
                        self.note = Some((t!("Dossier de travail : {dossier}", dossier = d.display()), Instant::now()));
                    } else {
                        self.info(t!("Dossier introuvable : {dossier}", dossier = d.display()));
                    }
                }
            }
            "/permissions" => {
                let t = {
                    let p = self.perms.lock().unwrap();
                    let liste = |l: &Vec<crate::permissions::Regle>| {
                        if l.is_empty() {
                            t!("aucune").to_string()
                        } else {
                            l.iter().map(|r| r.texte()).collect::<Vec<_>>().join(", ")
                        }
                    };
                    t!(
                        "Mode : {mode}.\nToujours permis (réglages) : {permis}\nPermis pour cette session : {session}\nInterdit : {interdit}",
                        mode = p.mode.nom(),
                        permis = liste(&p.allow),
                        session = liste(&p.session),
                        interdit = liste(&p.deny)
                    )
                };
                self.info(t);
            }
            "/reflexion" | "/thinking" => self.basculer_reflexion(),
            "/reprendre" | "/resume" => {
                if self.libre() {
                    let liste: Vec<session::Resume> = session::lister(&self.cfg.cwd).into_iter().take(12).collect();
                    if liste.is_empty() {
                        self.info(t!("Aucune conversation enregistrée pour ce dossier."));
                    } else {
                        let lignes: Vec<String> = liste
                            .iter()
                            .enumerate()
                            .map(|(i, r)| {
                                t!(
                                    "{numero}. {age} — {titre} ({messages} messages)",
                                    numero = format!("{:>2}", i + 1),
                                    age = session::age(r.quand),
                                    messages = r.messages,
                                    titre = r.titre
                                )
                            })
                            .collect();
                        self.info(t!("Conversations de ce dossier. Tapez un numéro puis Entrée :\n{liste}", liste = lignes.join("\n")));
                        self.reprise = Some(liste);
                    }
                }
            }
            "/modele" | "/model" => self.choisir_modele(reste),
            "/externe" | "/external" => self.choisir_externe(reste),
            "/rembobiner" | "/rewind" | "/revenir" => self.rembobiner(reste),
            "/supprimer" | "/delete" => {
                if self.libre() {
                    let _ = self.tx_cmd.send(Cmd::Supprimer(None));
                }
            }
            "/quitter" | "/exit" | "/quit" | "/q" => self.quitter = true,
            _ => self.info(t!("Commande inconnue : {nom}. Tapez /aide pour la liste.", nom = nom)),
        }
    }

    /// Les messages de la personne affichés, dans l'ordre (ce sont les points où l'on peut revenir).
    fn messages_personne(&self) -> Vec<String> {
        self.blocs
            .iter()
            .filter_map(|e| match &e.bloc {
                Bloc::Personne(t) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }

    /// « /rembobiner » : sans rien, la liste de vos messages ; avec un numéro, le retour juste avant ce message.
    pub fn rembobiner(&mut self, choix: &str) {
        let points = self.messages_personne();
        if points.is_empty() {
            self.info(t!("Rien à rembobiner : la conversation est vide."));
            return;
        }
        if choix.trim().is_empty() {
            let lignes: Vec<String> = points
                .iter()
                .enumerate()
                .map(|(i, t)| format!("{:>2}. {}", i + 1, tronquer(&t.split_whitespace().collect::<Vec<_>>().join(" "), 80)))
                .collect();
            self.info(t!(
                "Vos messages. Tapez /rembobiner suivi du numéro : la conversation revient juste avant ce message, qui retourne dans la zone de saisie.\n{liste}",
                liste = lignes.join("\n")
            ));
            return;
        }
        let Some(rang) = choix.trim().parse::<usize>().ok().filter(|n| (1..=points.len()).contains(n)) else {
            self.info(t!("Numéro inconnu : « {choix} ». Tapez /rembobiner pour la liste.", choix = choix.trim()));
            return;
        };
        if self.occupe {
            self.info(t!("Attendez la fin du travail en cours (ou Échap pour l'interrompre)."));
            return;
        }
        let texte = points[rang - 1].clone();
        let _ = self.tx_cmd.send(Cmd::Rembobiner { rang, texte });
    }

    /// « /modele » : sans rien, la liste des modèles ; avec un numéro, un nom ou un chemin, le passage à ce modèle.
    /// L'ancien moteur (s'il a été lancé ici) est arrêté, le nouveau lancé ; la conversation continue telle quelle.
    pub fn choisir_modele(&mut self, choix: &str) {
        let liste = crate::config::modeles_disponibles(&self.cfg);
        if choix.trim().is_empty() {
            if liste.is_empty() {
                self.info(t!("Aucun modèle trouvé à côté du réglage de Strata ({chemin}).", chemin = self.cfg.strata_config.display()));
                return;
            }
            let lignes: Vec<String> = liste
                .iter()
                .enumerate()
                .map(|(i, (p, n))| {
                    let actuel = if *p == self.cfg.strata_config { t!(" (en service)").to_string() } else { String::new() };
                    format!("{:>2}. {n}{actuel}", i + 1)
                })
                .collect();
            self.info(t!(
                "Modèles disponibles. Tapez /modele suivi du numéro ; la conversation continue avec le nouveau modèle :\n{liste}",
                liste = lignes.join("\n")
            ));
            return;
        }
        let c = choix.trim().to_lowercase();
        let trouve = c
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| liste.get(i).cloned())
            .or_else(|| liste.iter().find(|(p, _)| p.to_string_lossy().to_lowercase() == c).cloned())
            .or_else(|| {
                liste
                    .iter()
                    .find(|(p, n)| {
                        n.to_lowercase().contains(&c) || p.file_name().is_some_and(|f| f.to_string_lossy().to_lowercase().contains(&c))
                    })
                    .cloned()
            });
        let Some((chemin, nom)) = trouve else {
            self.info(t!("Modèle introuvable : « {choix} ». Tapez /modele pour la liste.", choix = choix.trim()));
            return;
        };
        let depuis_externe = self.cfg.externe.is_some();
        if chemin == self.cfg.strata_config && !depuis_externe {
            self.info(t!("{nom} est déjà en service.", nom = nom));
            return;
        }
        if self.occupe {
            self.info(t!("Attendez la fin du travail en cours (ou Échap pour l'interrompre)."));
            return;
        }
        if self.moteur.is_none() && self.sante.is_some() && !depuis_externe {
            self.info(t!("Le moteur en service n'a pas été lancé par Atelier (il vient de Strata) : fermez la fenêtre de Strata, puis refaites /modele."));
            return;
        }
        let mut cfg = self.cfg.clone();
        cfg.changer_modele(chemin.clone());
        self.cfg = cfg.clone();
        *self.adresse.lock().unwrap() = cfg.base_url.clone();
        let _ = self.tx_cmd.send(Cmd::Modele(Box::new(cfg)));
        crate::config::retenir_modele(&chemin);
        if depuis_externe {
            crate::config::retenir_moteur_externe(None);
        }
        self.sante = None;
        match self.moteur.take() {
            Some(mut m) => {
                self.etat_moteur = EtatMoteur::Preparation;
                self.info(t!(
                    "Passage à {nom} : arrêt de l'ancien modèle, puis chargement du nouveau. La conversation continue telle quelle.",
                    nom = nom
                ));
                let tx = self.tx_msg.clone();
                let url = self.cfg.base_url.clone();
                std::thread::spawn(move || {
                    m.arreter();
                    // Le nouveau moteur prend le même port : on attend que l'ancien l'ait rendu.
                    let fin = Instant::now() + Duration::from_secs(30);
                    while Instant::now() < fin && api::sante(&url, Duration::from_millis(500)).is_some() {
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    let _ = tx.send(Msg::MoteurArrete);
                });
            }
            None => {
                self.etat_moteur = EtatMoteur::Rien;
                self.info(t!("Modèle choisi : {nom}. La conversation continue telle quelle.", nom = nom));
                if self.cfg.moteur_auto {
                    self.lancer_moteur();
                }
            }
        }
    }

    /// « /externe » : sans rien, cherche les modèles de LM Studio et d'Ollama (s'ils sont ouverts) et les montre ;
    /// avec un numéro ou un nom, passe à ce modèle. Le moteur de Strata lancé par Atelier est arrêté pour libérer la
    /// carte graphique ; la conversation continue telle quelle.
    pub fn choisir_externe(&mut self, choix: &str) {
        let choix = choix.trim().to_lowercase();
        if choix.is_empty() || self.externes.is_empty() {
            // la recherche interroge LM Studio et Ollama : elle se fait à côté, sans figer l'écran
            let tx = self.tx_msg.clone();
            self.note = Some((t!("Recherche des modèles de LM Studio et d'Ollama…").to_string(), Instant::now()));
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Externes(crate::config::chercher_moteurs_externes(), choix));
            });
            return;
        }
        self.externe_choisi(&choix);
    }

    /// La suite de « /externe », une fois la liste des modèles connue.
    fn externe_choisi(&mut self, choix: &str) {
        if self.externes.is_empty() {
            self.info(t!("Ni LM Studio ni Ollama ne répondent. Ouvrez l'un des deux et chargez un modèle (dans LM Studio : onglet « Developer », puis « Start server »), puis recommencez."));
            return;
        }
        if choix.is_empty() {
            let lignes: Vec<String> = self
                .externes
                .iter()
                .enumerate()
                .map(|(i, (programme, adresse, modele))| {
                    let actuel = if self.cfg.externe.is_some() && self.cfg.base_url == *adresse && self.cfg.model == *modele {
                        t!(" (en service)").to_string()
                    } else {
                        String::new()
                    };
                    format!("{:>2}. {} · {programme}{actuel}", i + 1, crate::config::nom_court(modele))
                })
                .collect();
            self.info(t!(
                "Modèles trouvés dans LM Studio et Ollama. Tapez /externe suivi du numéro ; la conversation continue avec le nouveau modèle :\n{liste}",
                liste = lignes.join("\n")
            ));
            return;
        }
        let trouve = choix
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| self.externes.get(i).cloned())
            .or_else(|| self.externes.iter().find(|(_, _, m)| m.to_lowercase() == choix).cloned())
            .or_else(|| self.externes.iter().find(|(_, _, m)| m.to_lowercase().contains(&choix)).cloned());
        let Some((programme, adresse, modele)) = trouve else {
            self.info(t!("Modèle introuvable : « {choix} ». Tapez /externe pour la liste.", choix = choix));
            return;
        };
        if self.occupe {
            self.info(t!("Attendez la fin du travail en cours (ou Échap pour l'interrompre)."));
            return;
        }
        // le moteur de Strata lancé ici rend la carte graphique (deux modèles à la fois ne tiendraient pas)
        if let Some(mut m) = self.moteur.take() {
            std::thread::spawn(move || m.arreter());
        }
        let mut cfg = self.cfg.clone();
        cfg.passer_au_moteur_externe(&programme, &adresse, &modele);
        self.cfg = cfg.clone();
        *self.adresse.lock().unwrap() = adresse.clone();
        let _ = self.tx_cmd.send(Cmd::Modele(Box::new(cfg)));
        crate::config::retenir_moteur_externe(Some((&programme, &adresse, &modele)));
        self.sante = None;
        self.etat_moteur = EtatMoteur::Rien;
        let mut texte = t!(
            "Atelier utilise maintenant {modele} dans {programme}. La conversation continue telle quelle. Pour revenir à Strata, choisissez un de ses modèles dans /modele.",
            modele = crate::config::nom_court(&modele),
            programme = programme
        );
        if programme == "Ollama" {
            texte.push_str(&t!("\nDans Ollama, réglez la longueur du contexte à 32k au moins (dans ses réglages) : sinon il oublie le début de la conversation."));
        }
        self.info(texte);
    }

    fn basculer_reflexion(&mut self) {
        self.montrer_reflexion = !self.montrer_reflexion;
        for e in &mut self.blocs {
            e.cache = None;
        }
    }

    fn aide(&mut self) {
        let mut t = String::from(t!("Commandes\n"));
        for (c, d) in COMMANDES {
            let d = crate::langue::tr(d);
            t.push_str(&format!("  {c:<13} {d}\n"));
        }
        if self.en_fenetre {
            t.push_str(t!(
                "\nTouches\n  Entrée        envoyer\n  Maj+Entrée    aller à la ligne\n  Ctrl+Entrée   envoyer tout de suite pendant un travail\n  Échap         interrompre le travail en cours, ou refuser une demande d'accord\n  F2            dicter\n  Ctrl+F        chercher dans la conversation\n  Ctrl+B        ouvrir ou fermer le navigateur\n\nRaccourcis de saisie\n  !commande     lancer vous-même une commande\n  # consigne    la noter pour les prochaines conversations (une seule ligne)\n  un chemin d'image dans le message la montre au modèle"
            ));
            self.info(t);
            return;
        }
        t.push_str(t!(
            "\nTouches\n  Entrée        envoyer\n  Alt+Entrée    aller à la ligne (ou Ctrl+J)\n  Échap         interrompre le travail en cours\n  Maj+Tab       changer de mode d'accord\n  Ctrl+O        montrer ou cacher la réflexion\n  Page préc./suiv., molette   remonter dans la conversation\n  Ctrl+C deux fois            quitter\n\nRaccourcis de saisie\n  !commande     lancer vous-même une commande\n  # consigne    la noter pour les prochaines conversations\n  un chemin d'image dans le message la montre au modèle\n  Maj + glisser pour sélectionner du texte à la souris"
        ));
        self.info(t);
    }

    /// Dit où en est le moteur (« /etat »), d'après sa dernière réponse.
    fn dire_etat(&mut self) {
        let t = match &self.sante {
            Some(s) if s.charge => t!(
                "Le modèle est prêt : {modele} ({jetons} jetons de mémoire, images {images}).",
                jetons = s.max_context,
                images = if s.images { t!("oui") } else { t!("non") },
                modele = s.modele
            ),
            Some(_) => t!("Le serveur répond mais le modèle n'est pas encore chargé.").to_string(),
            None => t!("Le moteur ne répond pas à {url}. Tapez /demarrer pour le lancer.", url = self.cfg.base_url),
        };
        let lancement = match &self.cfg.moteur_cmd {
            _ if self.cfg.externe.is_some() => t!(
                "\nLe modèle tourne dans {programme} : Atelier ne lance ni n'arrête ce programme.",
                programme = self.cfg.externe.clone().unwrap_or_default()
            ),
            Some(c) if self.moteur.is_some() => t!("\nCe moteur a été lancé par Atelier et sera arrêté à sa fermeture ({commande}).", commande = c[0]),
            Some(c) => t!("\nPour le lancer, Atelier utilise : {commande}", commande = c.join(" ")),
            None => t!("\nAtelier ne sait pas lancer le moteur ici (réglage de Strata introuvable).").to_string(),
        };
        self.info(format!("{t}{lancement}"));
    }

    fn copier(&mut self) {
        let dernier = self.blocs.iter().rev().find_map(|e| match &e.bloc {
            Bloc::Texte(t) => Some(t.clone()),
            _ => None,
        });
        let Some(texte) = dernier else {
            self.info(t!("Aucune réponse à copier."));
            return;
        };
        let fichier = std::env::temp_dir().join(format!("atelier-copie-{}.txt", std::process::id()));
        let mut c = std::process::Command::new("powershell");
        c.args(["-NoProfile", "-Command", &format!("Get-Content -Raw -Encoding UTF8 -LiteralPath '{}' | Set-Clipboard", fichier.display().to_string().replace('\'', "''"))])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        moteur::sans_fenetre(&mut c);
        // PowerShell met une à deux secondes à s'ouvrir : la copie se fait à côté, sans figer l'écran
        let tx = self.tx_msg.clone();
        std::thread::spawn(move || {
            let ok = std::fs::write(&fichier, &texte).is_ok() && c.status().map(|s| s.success()).unwrap_or(false);
            let _ = std::fs::remove_file(&fichier);
            let _ = tx.send(Msg::Ev(Ev::Info(if ok { t!("Dernière réponse copiée.") } else { t!("La copie n'a pas marché.") }.to_string())));
        });
    }

    fn repondre_accord(&mut self, d: Decision) {
        if let Some(a) = self.accord.take() {
            let _ = a.reponse.send(d);
        }
    }

    fn interrompre(&mut self) {
        self.annule.store(true, Ordering::Relaxed);
        self.file.clear();
        self.repondre_accord(Decision::Non);
        self.activite = t!("Interruption").to_string();
    }

    fn menu(&self) -> Vec<(&'static str, &'static str)> {
        let t = self.saisie.texte();
        if !t.starts_with('/') || t.contains(char::is_whitespace) {
            return Vec::new();
        }
        let t = t.to_lowercase();
        COMMANDES.iter().filter(|(c, _)| c.starts_with(&t)).map(|(c, d)| (*c, crate::langue::tr(*d))).collect()
    }

    fn touche_accord(&mut self, k: KeyEvent) {
        let Some(a) = &mut self.accord else { return };
        let nb = if a.demande.toujours.is_some() { 3 } else { 2 };
        let decision = match k.code {
            KeyCode::Up => {
                a.choix = (a.choix + nb - 1) % nb;
                None
            }
            KeyCode::Down | KeyCode::Tab => {
                a.choix = (a.choix + 1) % nb;
                None
            }
            KeyCode::Char('1') | KeyCode::Char('o') | KeyCode::Char('O') | KeyCode::Char('y') | KeyCode::Char('Y') => Some(Decision::Oui),
            KeyCode::Char('2') if nb == 3 => Some(Decision::OuiToujours),
            KeyCode::Char('2') | KeyCode::Char('3') | KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => Some(Decision::Non),
            KeyCode::Enter => Some(if a.choix == 0 {
                Decision::Oui
            } else if a.choix == nb - 1 {
                Decision::Non
            } else {
                Decision::OuiToujours
            }),
            _ => None,
        };
        if let Some(d) = decision {
            self.repondre_accord(d);
        }
    }

    fn touche(&mut self, k: KeyEvent) {
        if k.kind == KeyEventKind::Release {
            return;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let maj = k.modifiers.contains(KeyModifiers::SHIFT);

        if ctrl && !alt && matches!(k.code, KeyCode::Char('c') | KeyCode::Char('C')) {
            if !self.saisie.car.is_empty() {
                self.saisie.vider();
                return;
            }
            if self.dernier_ctrl_c.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                self.interrompre();
                self.quitter = true;
            } else {
                self.dernier_ctrl_c = Some(Instant::now());
                self.note = Some((t!("Ctrl+C encore une fois pour quitter").to_string(), Instant::now()));
            }
            return;
        }
        if self.accord.is_some() {
            self.touche_accord(k);
            return;
        }

        let menu = self.menu();
        let choisi = menu.get(self.choix_menu.min(menu.len().saturating_sub(1))).map(|(c, _)| *c);
        match k.code {
            KeyCode::Esc => {
                if self.occupe {
                    self.interrompre();
                } else if self.reprise.take().is_some() {
                    self.info(t!("Reprise abandonnée."));
                }
            }
            KeyCode::BackTab => {
                let m = self.mode().suivant();
                self.perms.lock().unwrap().mode = m;
            }
            KeyCode::Tab => {
                if let Some(c) = choisi {
                    self.saisie.mettre(&format!("{c} "));
                }
            }
            KeyCode::Enter => {
                let fin_antislash = self.saisie.curseur > 0 && self.saisie.car[self.saisie.curseur - 1] == '\\';
                if alt || maj {
                    self.saisie.inserer('\n');
                } else if fin_antislash {
                    self.saisie.car[self.saisie.curseur - 1] = '\n';
                } else {
                    if let Some(c) = choisi {
                        self.saisie.mettre(c);
                    }
                    self.choix_menu = 0;
                    self.valider();
                }
            }
            KeyCode::Char('j') if ctrl && !alt => self.saisie.inserer('\n'),
            KeyCode::Char('o') if ctrl && !alt => self.basculer_reflexion(),
            KeyCode::Char('u') if ctrl && !alt => self.saisie.vider(),
            KeyCode::Char('a') if ctrl && !alt => self.saisie.curseur = self.saisie.debut_ligne(),
            KeyCode::Char('e') if ctrl && !alt => self.saisie.curseur = self.saisie.fin_ligne(),
            KeyCode::Char('d') if ctrl && !alt => {
                if self.saisie.car.is_empty() {
                    self.quitter = true;
                }
            }
            KeyCode::Char('w') if ctrl && !alt => {
                let fin = self.saisie.curseur;
                self.saisie.mot_gauche();
                let debut = self.saisie.curseur;
                self.saisie.car.drain(debut..fin);
            }
            KeyCode::Char(c) if !ctrl || alt => {
                // (Ctrl+Alt est la touche AltGr des claviers français : elle écrit des caractères.)
                self.saisie.inserer(c);
                self.choix_menu = 0;
                self.pos_historique = None;
            }
            KeyCode::Backspace => {
                if self.saisie.curseur > 0 {
                    self.saisie.curseur -= 1;
                    self.saisie.car.remove(self.saisie.curseur);
                }
                self.choix_menu = 0;
            }
            KeyCode::Delete => {
                if self.saisie.curseur < self.saisie.car.len() {
                    self.saisie.car.remove(self.saisie.curseur);
                }
            }
            KeyCode::Left if ctrl => self.saisie.mot_gauche(),
            KeyCode::Right if ctrl => self.saisie.mot_droite(),
            KeyCode::Left => self.saisie.curseur = self.saisie.curseur.saturating_sub(1),
            KeyCode::Right => self.saisie.curseur = (self.saisie.curseur + 1).min(self.saisie.car.len()),
            KeyCode::Home if ctrl => self.defilement = usize::MAX / 2,
            KeyCode::End if ctrl => self.defilement = 0,
            KeyCode::Home => self.saisie.curseur = self.saisie.debut_ligne(),
            KeyCode::End => self.saisie.curseur = self.saisie.fin_ligne(),
            KeyCode::Up => {
                if !menu.is_empty() {
                    let i = self.choix_menu.min(menu.len() - 1);
                    self.choix_menu = if i == 0 { menu.len() - 1 } else { i - 1 };
                } else if self.saisie.plusieurs_lignes() && self.saisie.debut_ligne() > 0 {
                    self.saisie.monter();
                } else if !self.historique.is_empty() {
                    let i = self.pos_historique.map(|i| i.saturating_sub(1)).unwrap_or(self.historique.len() - 1);
                    self.pos_historique = Some(i);
                    let t = self.historique[i].clone();
                    self.saisie.mettre(&t);
                }
            }
            KeyCode::Down => {
                if !menu.is_empty() {
                    self.choix_menu = (self.choix_menu + 1) % menu.len();
                } else if self.saisie.plusieurs_lignes() && self.saisie.fin_ligne() < self.saisie.car.len() {
                    self.saisie.descendre();
                } else if let Some(i) = self.pos_historique {
                    if i + 1 < self.historique.len() {
                        self.pos_historique = Some(i + 1);
                        let t = self.historique[i + 1].clone();
                        self.saisie.mettre(&t);
                    } else {
                        self.pos_historique = None;
                        self.saisie.vider();
                    }
                }
            }
            KeyCode::PageUp => self.defilement = self.defilement.saturating_add(10),
            KeyCode::PageDown => self.defilement = self.defilement.saturating_sub(10),
            _ => {}
        }
    }

    /// Remplit l'écran d'une conversation d'exemple (option --demo et essais) : rien n'est envoyé au modèle.
    pub fn remplir_demo(&mut self) {
        let app = self;
        app.appliquer_sante(Some(Sante { modele: t!("essai").into(), max_context: 131_072, charge: true, images: true }));
        app.ajouter(Bloc::Personne(t!("Corrige le calcul du total dans panier.rs").into()));
        app.occupe = true;
        app.evenement(Ev::Reflexion(t!("Je dois d'abord lire le fichier pour voir comment le total est calculé.").into()));
        app.evenement(Ev::Texte(t!("Je regarde le fichier.").into()));
        app.evenement(Ev::OutilDebut { id: "a".into(), resume: t!("Lire(src/panier.rs)").into() });
        app.evenement(Ev::OutilFin { id: "a".into(), ok: true, apercu: t!("48 lignes").into(), vue: Vue::Rien });
        app.evenement(Ev::OutilDebut { id: "b".into(), resume: t!("Modifier(src/panier.rs)").into() });
        let vue = tools::faire_diff("fn total(p: &[f64]) -> f64 {\n    p.iter().sum::<f64>() * 1.2\n}\n", "fn total(p: &[f64]) -> f64 {\n    let brut: f64 = p.iter().sum();\n    brut * TVA\n}\n");
        app.evenement(Ev::OutilFin { id: "b".into(), ok: true, apercu: t!("modifié, +2 −1 lignes").into(), vue });
        app.evenement(Ev::OutilDebut { id: "c".into(), resume: t!("Étapes du travail").into() });
        app.evenement(Ev::OutilFin {
            id: "c".into(),
            ok: true,
            apercu: t!("1 sur 3 faite").into(),
            vue: Vue::Taches(vec![
                tools::Tache { texte: t!("Lire le calcul").into(), etat: "completed".into() },
                tools::Tache { texte: t!("Corriger la TVA").into(), etat: "in_progress".into() },
                tools::Tache { texte: t!("Lancer les tests").into(), etat: "pending".into() },
            ]),
        });
        app.evenement(Ev::Texte(t!("## Résultat\n\nLe total utilisait un **taux écrit en dur**. Il passe par `TVA` :\n\n- lecture de `src/panier.rs:12`\n- correction du calcul\n\n```rust\nbrut * TVA\n```\n").into()));
        app.evenement(Ev::Usage { usage: Usage { prompt: 24_000, reponse: 900, en_cache: 23_000, reflexion: 300 }, vitesse: Some(98.0) });
        app.activite = t!("Commande(cargo test)").into();
        let (tx, _rx) = mpsc::channel();
        app.recevoir(Msg::Demande(
            Demande {
                resume: t!("Commande(cargo test)").into(),
                detail: "cargo test --all".into(),
                explication: t!("Lance les tests du projet").into(),
                vue: Vue::Rien,
                toujours: Some(t!("Oui, et ne plus demander pour les commandes « cargo test … » pendant la session").into()),
            },
            tx,
        ));
    }


    /// Prépare l'écran pour une image de contrôle : l'état du serveur est demandé une fois, sans attendre.
    pub fn preparer_image(&mut self) {
        let s = api::sante(&self.cfg.base_url, Duration::from_millis(600));
        self.appliquer_sante(s);
    }

    /// La demande donnée au lancement : elle part dès que le modèle est prêt.
    pub fn premier_message(&mut self, texte: String) {
        self.file.push_back(texte);
    }

    pub fn reprendre_derniere(&mut self) {
        match session::lister(&self.cfg.cwd).first() {
            Some(r) => {
                let _ = self.tx_cmd.send(Cmd::Reprendre(r.fichier.clone()));
            }
            None => self.info(t!("Aucune conversation à reprendre dans ce dossier : c'en est une nouvelle.")),
        }
    }

    /// Reprend la conversation qui porte ce nom (le nom de son fichier, sans l'extension).
    pub fn reprendre_nom(&mut self, nom: &str) {
        let fichier = session::dossier_sessions(&self.cfg.cwd).join(format!("{}.jsonl", nom.trim_end_matches(".jsonl")));
        if fichier.is_file() {
            let _ = self.tx_cmd.send(Cmd::Reprendre(fichier));
        } else {
            self.info(t!("Conversation introuvable : {nom}. Tapez /reprendre pour voir la liste.", nom = nom));
        }
    }

    pub fn ouvrir_reprise(&mut self) {
        self.commande("/reprendre");
    }

    /// La boucle de l'écran : lire les messages de l'assistant, dessiner, lire le clavier.
    pub fn tourner<B: ratatui::backend::Backend>(&mut self, terminal: &mut ratatui::Terminal<B>) -> std::io::Result<()> {
        if self.cfg.moteur_auto {
            self.lancer_moteur();
        }
        self.surveiller_serveur();
        let mut a_dessiner = true;
        let mut dernier = Instant::now();
        let mut controle_moteur = Instant::now();
        while !self.quitter {
            while let Ok(m) = self.rx_msg.try_recv() {
                self.recevoir(m);
                a_dessiner = true;
            }
            if controle_moteur.elapsed() > Duration::from_millis(900) {
                controle_moteur = Instant::now();
                self.surveiller_moteur();
                // pendant le chargement, le compteur de temps avance à l'écran
                a_dessiner |= self.en_demarrage();
            }
            if self.note.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(2)) {
                self.note = None;
                a_dessiner = true;
            }
            if a_dessiner || (self.occupe && dernier.elapsed() > Duration::from_millis(90)) {
                terminal.draw(|f| self.dessiner(f))?;
                a_dessiner = false;
                dernier = Instant::now();
            }
            if event::poll(Duration::from_millis(40))? {
                // Tout ce qui est déjà arrivé est traité d'un coup. Un texte collé arrive touche par touche :
                // une Entrée suivie aussitôt d'une autre touche est donc un saut de ligne collé, pas un envoi.
                let mut entree: Option<KeyEvent> = None;
                loop {
                    match event::read()? {
                        Event::Key(k) if k.kind == KeyEventKind::Release => {}
                        Event::Key(k) => {
                            if entree.take().is_some() {
                                self.saisie.inserer('\n');
                            }
                            if k.code == KeyCode::Enter && k.modifiers.is_empty() && self.accord.is_none() {
                                entree = Some(k);
                            } else {
                                self.touche(k);
                            }
                        }
                        Event::Mouse(m) => match m.kind {
                            MouseEventKind::ScrollUp => self.defilement = self.defilement.saturating_add(3),
                            MouseEventKind::ScrollDown => self.defilement = self.defilement.saturating_sub(3),
                            _ => {}
                        },
                        Event::Paste(t) => {
                            for c in t.chars().filter(|&c| c != '\r') {
                                self.saisie.inserer(c);
                            }
                        }
                        _ => {}
                    }
                    a_dessiner = true;
                    let attente = if entree.is_some() { 3 } else { 0 };
                    if self.quitter || !event::poll(Duration::from_millis(attente))? {
                        break;
                    }
                }
                if let Some(k) = entree {
                    self.touche(k);
                }
            }
        }
        let _ = self.tx_cmd.send(Cmd::Quitter);
        Ok(())
    }
}

#[cfg(test)]
mod essais {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn appli() -> App {
        let mut cfg = Config::defaut(std::env::temp_dir());
        cfg.base_url = "http://127.0.0.1:9".to_string();
        cfg.nom_affiche = "modèle d'essai".to_string();
        App::nouvelle(cfg)
    }

    fn touche(app: &mut App, code: KeyCode) {
        app.touche(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn taper(app: &mut App, texte: &str) {
        for c in texte.chars() {
            touche(app, KeyCode::Char(c));
        }
    }

    #[test]
    fn dessine_a_toutes_les_tailles_sans_erreur() {
        let mut app = appli();
        app.remplir_demo();
        let (tx, _rx) = mpsc::channel();
        app.recevoir(Msg::Demande(
            Demande {
                resume: "Commande(cargo test)".into(),
                detail: "cargo test --all".into(),
                explication: "Lance les tests du projet".into(),
                vue: Vue::Rien,
                toujours: Some("Oui, et ne plus demander pour les commandes « cargo test … » pendant la session".into()),
            },
            tx,
        ));
        for (l, h) in [(34u16, 10u16), (40, 12), (60, 20), (112, 34), (200, 60), (20, 5)] {
            let mut t = Terminal::new(TestBackend::new(l, h)).unwrap();
            t.draw(|f| app.dessiner(f)).unwrap();
        }
        app.repondre_accord(Decision::Non);
        app.montrer_reflexion = true;
        taper(&mut app, "une saisie assez longue pour passer à la ligne plusieurs fois de suite dans une fenêtre étroite");
        for (l, h) in [(34u16, 10u16), (50, 14), (112, 34)] {
            let mut t = Terminal::new(TestBackend::new(l, h)).unwrap();
            t.draw(|f| app.dessiner(f)).unwrap();
        }
    }

    #[test]
    fn image_de_demonstration() {
        let mut app = appli();
        app.remplir_demo();
        let (tx, _rx) = mpsc::channel();
        app.recevoir(Msg::Demande(
            Demande {
                resume: "Commande(cargo test)".into(),
                detail: "cargo test --all".into(),
                explication: "Lance les tests du projet".into(),
                vue: Vue::Rien,
                toujours: Some("Oui, et ne plus demander pour les commandes « cargo test … » pendant la session".into()),
            },
            tx,
        ));
        let mut t = Terminal::new(TestBackend::new(112, 44)).unwrap();
        t.draw(|f| app.dessiner(f)).unwrap();
        let fichier = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shots").join("demo.png");
        crate::shot::enregistrer(t.backend().buffer(), &fichier, None).unwrap();
        assert!(std::fs::metadata(&fichier).unwrap().len() > 5000);
    }

    #[test]
    fn saisie_menu_et_commandes() {
        let mut app = appli();
        taper(&mut app, "/eff");
        assert_eq!(app.menu().len(), 1);
        touche(&mut app, KeyCode::Tab);
        assert_eq!(app.saisie.texte(), "/effort ");
        taper(&mut app, "max");
        touche(&mut app, KeyCode::Enter);
        assert_eq!(app.cfg.effort, "xhigh");
        assert!(app.saisie.car.is_empty());

        // Maj+Tab fait tourner les modes d'accord.
        assert_eq!(app.mode(), Mode::Normal);
        touche(&mut app, KeyCode::BackTab);
        assert_eq!(app.mode(), Mode::AccepteModifs);
        touche(&mut app, KeyCode::BackTab);
        assert_eq!(app.mode(), Mode::Plan);

        // Saisie sur plusieurs lignes et déplacements.
        taper(&mut app, "abc");
        app.touche(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        taper(&mut app, "de");
        assert_eq!(app.saisie.texte(), "abc\nde");
        touche(&mut app, KeyCode::Up);
        assert_eq!(app.saisie.curseur, 2);
        touche(&mut app, KeyCode::Down);
        assert_eq!(app.saisie.curseur, 6);
        app.touche(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert!(app.saisie.car.is_empty());

        // AltGr (Ctrl+Alt) écrit bien ses caractères : @, #, {, [ sur un clavier français.
        app.touche(KeyEvent::new(KeyCode::Char('@'), KeyModifiers::CONTROL | KeyModifiers::ALT));
        assert_eq!(app.saisie.texte(), "@");

        // L'historique revient avec la flèche du haut.
        app.saisie.vider();
        touche(&mut app, KeyCode::Up);
        assert_eq!(app.saisie.texte(), "/effort max");
    }

    #[test]
    fn un_message_pendant_le_travail_va_au_modele_sans_attendre_la_fin() {
        let mut app = appli();
        app.occupe = true;
        taper(&mut app, "ensuite fais les tests");
        touche(&mut app, KeyCode::Enter);
        // Le message est affiché tout de suite et attend dans la file que le modèle lit entre deux étapes.
        assert_eq!(app.suite.lock().unwrap().len(), 1);
        assert!(app.file.is_empty());
        assert!(matches!(app.blocs.last().map(|e| &e.bloc), Some(Bloc::Personne(t)) if t == "ensuite fais les tests"));
        // Une commande à lancer soi-même attend, elle, la fin du travail ; Échap interrompt et la retire.
        taper(&mut app, "!dir");
        touche(&mut app, KeyCode::Enter);
        assert_eq!(app.file.len(), 1);
        touche(&mut app, KeyCode::Esc);
        assert!(app.file.is_empty());
        assert!(app.annule.load(Ordering::Relaxed));
        // Le message écrit au modèle n'est pas perdu par l'interruption : il partira à la fin du tour.
        assert_eq!(app.suite.lock().unwrap().len(), 1);
    }
}
