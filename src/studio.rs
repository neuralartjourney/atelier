//! La page « Vidéo » (sous-module de gui.rs) : une image, une phrase, un bouton, et les films déjà faits. Elle est à part des
//! conversations : aucun modèle de texte n'est nécessaire. S'il y en a un en marche, il rend la carte graphique le temps du
//! film, puis revient.

use super::*;
use crate::agent::Facade;
use crate::catalogue;
use crate::config::Config;
use crate::images;
use crate::ui::{FacadeCanal, Msg};
use crate::videos::installation::{self, Avance, Proposition};
use crate::videos::{self, Film};
use std::sync::atomic::{AtomicBool, Ordering};

const SOMBRE_SUR_ACCENT: Color32 = Color32::from_rgb(16, 30, 26);
/// Le mouvement demandé quand la personne ne dit rien.
const SANS_CONSIGNE: &str = "Gentle, natural motion brings the scene to life, slow cinematic camera push in.";
/// Le plus grand côté de l'aperçu de l'image de départ (points).
const APERCU_DEPART: u32 = 900;
const FILMS_MONTRES: usize = 12;

/// Ce que la page partage avec le fil qui fait le film.
#[derive(Default)]
struct Suivi {
    /// Le film en cours : depuis quand, ce que fait le moteur, et le temps prévu en tout (secondes).
    debut: Option<Instant>,
    ligne: String,
    prevu: Option<u64>,
    erreur: Option<String>,
    /// Un film vient d'être fini : la page le montre en grand.
    nouveau: bool,
    /// Le travail vient de finir : la page descend une fois jusqu'au film, ou jusqu'à ce qui l'a empêché.
    descendre: bool,
    films: Vec<Film>,
    /// Ce qu'il y a sur cet ordinateur pour faire une vidéo ; None tant qu'on n'a pas regardé.
    outils: Option<videos::Outils>,
    installation: Installation,
    /// L'aperçu de l'image de départ : son chemin, et ses points s'ils ont pu être lus.
    apercu: Option<(PathBuf, Option<crate::vignette::Vignette>)>,
}

/// L'installation de ComfyUI et d'un modèle vidéo depuis cette page.
#[derive(Default)]
struct Installation {
    /// Ce qu'Atelier peut installer ici, quand il manque quelque chose.
    proposition: Option<Proposition>,
    /// Depuis quand elle travaille, et où elle en est.
    debut: Option<Instant>,
    avance: Avance,
    erreur: Option<String>,
    /// Elle vient de finir : tout est là.
    finie: bool,
}

#[derive(Default)]
pub struct Studio {
    pub ouvert: bool,
    image: Option<PathBuf>,
    /// L'aperçu prêt à dessiner, avec l'image dont il vient. None : ce genre d'image ne se montre pas.
    dessin: Option<(PathBuf, Option<egui::TextureHandle>)>,
    texte: String,
    secondes: u32,
    fine: bool,
    /// Le modèle choisi ; None : celui qu'Atelier prend de lui-même.
    modele: Option<&'static str>,
    /// Le modèle à installer ; None : celui qu'Atelier conseille ici.
    a_installer: Option<&'static str>,
    /// Le dossier que la personne vient de montrer ne contient pas un ComfyUI connu.
    dossier_inconnu: bool,
    dossier: PathBuf,
    suivi: Arc<Mutex<Suivi>>,
    annule: Arc<AtomicBool>,
    arret_installation: Arc<AtomicBool>,
}

impl Studio {
    fn suivi(&self) -> std::sync::MutexGuard<'_, Suivi> {
        self.suivi.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Le film en cours, s'il y en a un : depuis quand.
    pub fn en_cours(&self) -> Option<Instant> {
        self.suivi().debut
    }

    /// Le travail a fini et la page ne l'a pas encore montré : vrai si le film est là, faux s'il n'a pas pu se faire.
    pub fn a_voir(&self) -> Option<bool> {
        let s = self.suivi();
        (s.descendre && s.debut.is_none() && (s.nouveau || s.erreur.is_some())).then_some(s.nouveau)
    }

    /// Vrai si un film se fait ou si une installation est en cours : fermer Atelier les couperait.
    pub fn occupe(&self) -> bool {
        let s = self.suivi();
        s.debut.is_some() || s.installation.debut.is_some()
    }

    /// Ce que dit le bouton de cette page, dans la colonne de gauche.
    pub fn titre(&self) -> (String, Color32) {
        let vue = self.a_voir();
        let s = self.suivi();
        let i = &s.installation;
        match (&s.debut, vue) {
            (Some(debut), _) => (t!("▶  Vidéo en cours · {duree}", duree = duree(debut)), JAUNE),
            _ if i.debut.is_some() => (t!("⬇  Installation vidéo · {part} %", part = i.avance.fait * 100 / i.avance.total.max(1)), JAUNE),
            (_, Some(true)) => (t!("▶  Votre vidéo est prête").to_string(), ACCENT),
            (_, Some(false)) => (t!("▶  La vidéo n'a pas pu se faire").to_string(), ROUGE),
            _ if i.erreur.is_some() => (t!("▶  L'installation s'est arrêtée").to_string(), ROUGE),
            _ => (t!("▶  Créer une vidéo").to_string(), if i.finie && !self.ouvert { ACCENT } else { TEXTE }),
        }
    }

    /// Montre la page, et regarde à part ce qu'il y a sur le disque : les films déjà faits, ComfyUI et ses modèles.
    pub fn ouvrir(&mut self, cfg: &Config, ctx: &egui::Context) {
        self.ouvert = true;
        self.dossier_inconnu = false;
        self.secondes = if self.secondes == 0 { 3 } else { self.secondes };
        self.dossier = crate::config::dossier_des_films();
        let (suivi, cfg, ctx) = (self.suivi.clone(), cfg.clone(), ctx.clone());
        std::thread::spawn(move || {
            let (films, (outils, proposition)) = (videos::films(), regarder(&cfg));
            let mut s = suivi.lock().unwrap_or_else(|e| e.into_inner());
            (s.films, s.outils) = (films, Some(outils));
            if s.installation.debut.is_none() {
                if proposition.is_none() {
                    // tout est là désormais : ce qui avait arrêté l'installation ne compte plus
                    s.installation.erreur = None;
                }
                s.installation.proposition = proposition;
            }
            ctx.request_repaint();
        });
    }

    /// Installe ce qui manque, dans un fil à part : la conversation reste utilisable pendant ce temps.
    pub fn installer(&mut self, app: &App, ctx: &egui::Context) {
        let (p, choix) = {
            let mut s = self.suivi();
            let i = &mut s.installation;
            let Some(p) = i.proposition.clone().filter(|_| i.debut.is_none()) else { return };
            let Some(choix) = p.retenu(self.a_installer).filter(|c| p.empechement(c).is_none()).cloned() else { return };
            let avance = Avance { quoi: t!("préparation…").to_string(), ..Default::default() };
            *i = Installation { proposition: Some(p.clone()), debut: Some(Instant::now()), avance, ..Default::default() };
            (p, choix)
        };
        self.dossier_inconnu = false;
        // une coupure, même brutale, et l'installation reprendra là
        crate::config::retenir_installation_video(p.sans_comfyui().then_some(p.dossier.as_path()), Some(choix.modele));
        self.arret_installation.store(false, Ordering::Relaxed);
        let (tx, suivi, arret, ctx, mut cfg) = (app.tx_msg.clone(), self.suivi.clone(), self.arret_installation.clone(), ctx.clone(), app.cfg.clone());
        std::thread::spawn(move || {
            // des dizaines de Go : l'ordinateur ne doit pas s'endormir en route
            let _eveille = images::Eveille::nouveau();
            let resultat = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut regler = |commande: Vec<String>, dossier: PathBuf| {
                    // écrit d'ici : une fenêtre réduite ne lit ses messages qu'à son retour
                    crate::config::retenir_comfyui(&commande, &dossier);
                    (cfg.image_cmd, cfg.image_cwd) = (Some(commande.clone()), Some(dossier.clone()));
                    let _ = tx.send(Msg::Comfyui(commande, dossier));
                };
                installation::installer(&p, &choix, &arret, &|d| installation::essayer_la_carte(d, &arret), &mut regler, &mut |a| {
                    suivi.lock().unwrap_or_else(|e| e.into_inner()).installation.avance = a;
                    ctx.request_repaint();
                })
            }));
            let resultat = resultat.unwrap_or_else(|_| Err(t!("Atelier a rencontré une panne interne : l'installation s'est arrêtée.").to_string()));
            if resultat.is_ok() {
                crate::config::oublier_installation_video();
            }
            let (outils, proposition) = regarder(&cfg);
            let mut s = suivi.lock().unwrap_or_else(|e| e.into_inner());
            let i = &mut s.installation;
            (i.debut, i.proposition, i.finie) = (None, proposition, resultat.is_ok());
            // un arrêt demandé n'est pas une erreur : ce qui est déjà reçu attend la reprise
            i.erreur = resultat.err().filter(|_| !arret.load(Ordering::Relaxed));
            s.outils = Some(outils);
            ctx.request_repaint();
        });
    }

    pub fn arreter_installation(&self) {
        self.arret_installation.store(true, Ordering::Relaxed);
        self.suivi().installation.avance.quoi = t!("arrêt…").to_string();
    }

    /// Où ComfyUI irait.
    pub fn dossier_comfyui(&self) -> Option<PathBuf> {
        self.suivi().installation.proposition.as_ref().map(|p| p.dossier.clone())
    }

    pub fn comfyui_inconnu(&mut self) {
        self.dossier_inconnu = true;
    }

    /// Choisit l'image de départ : la première image de la liste (fichiers déposés, collés ou choisis).
    pub fn poser(&mut self, fichiers: &[PathBuf], ctx: &egui::Context) {
        let est_image = |f: &&PathBuf| f.extension().is_some_and(|e| videos::GENRES.contains(&e.to_string_lossy().to_lowercase().as_str()));
        let Some(image) = fichiers.iter().find(est_image).cloned() else {
            self.suivi().erreur = Some(t!("Ce fichier n'est pas une image : il faut un PNG, un JPEG, un WebP, un BMP ou un GIF.").to_string());
            return;
        };
        self.image = Some(image.clone());
        let mut s = self.suivi();
        (s.erreur, s.apercu) = (None, None);
        let (suivi, ctx) = (self.suivi.clone(), ctx.clone());
        std::thread::spawn(move || {
            let vue = crate::vignette::lire(&image, APERCU_DEPART);
            suivi.lock().unwrap_or_else(|e| e.into_inner()).apercu = Some((image, vue));
            ctx.request_repaint();
        });
    }

    pub fn changer_de_dossier(&mut self, dossier: PathBuf) {
        crate::config::retenir_dossier_des_films(&dossier);
        self.dossier = dossier;
    }

    pub fn dossier(&self) -> &Path {
        &self.dossier
    }

    pub fn arreter(&self) {
        self.annule.store(true, Ordering::Relaxed);
        self.suivi().ligne = t!("arrêt…").to_string();
    }

    /// Ce qui empêche de lancer un film maintenant.
    fn empechement(&self, app: &App) -> Option<String> {
        let s = self.suivi();
        if s.outils.as_ref().is_some_and(videos::Outils::incomplets) {
            Some(t!("Il manque de quoi faire une vidéo : voyez en haut de la page.").to_string())
        } else if self.image.is_none() {
            Some(t!("Choisissez d'abord une image.").to_string())
        } else if app.occupe {
            Some(t!("L'assistant travaille dans la conversation : la vidéo a besoin de toute la carte graphique, attendez qu'il ait fini.").to_string())
        } else {
            None
        }
    }

    /// Le modèle qui servira : celui choisi sur la page, sinon celui du réglage « video_model », sinon le plus grand.
    fn modele(&self, app: &App) -> Option<&'static str> {
        let s = self.suivi();
        let modeles = &s.outils.as_ref()?.modeles;
        let voulu = app.cfg.video_modele.as_deref();
        self.modele.or_else(|| modeles.iter().copied().find(|m| voulu.is_some_and(|r| videos::designe(r, m)))).or(modeles.first().copied())
    }

    fn qualite(&self, app: &App) -> u32 {
        if self.fine { app.cfg.video_qualite.max(720) } else { app.cfg.video_qualite }
    }

    /// Le temps à compter pour ces réglages (secondes), si un film a déjà été fait avec ce modèle.
    fn prevision(&self, app: &App) -> Option<u64> {
        let modele = self.modele(app)?;
        videos::prevision(&self.suivi().films, modele, self.qualite(app), self.secondes as f64)
    }

    /// Lance le film dans un fil à part. Le modèle de texte lancé par Atelier est arrêté avant, puis relancé.
    pub fn lancer(&mut self, app: &mut App, ctx: &egui::Context) {
        if self.en_cours().is_some() || self.empechement(app).is_some() {
            return;
        }
        let Some(image) = self.image.clone() else { return };
        let consigne = self.texte.trim();
        let demande = videos::Demande {
            image,
            description: if consigne.is_empty() { SANS_CONSIGNE.to_string() } else { consigne.to_string() },
            secondes: self.secondes as f64,
            graine: images::graine_au_hasard(),
        };
        let mut cfg = app.cfg.clone();
        cfg.video_qualite = self.qualite(app);
        if let Some(m) = self.modele {
            cfg.video_modele = Some(m.to_string());
        }
        self.annule.store(false, Ordering::Relaxed);
        let prevu = self.prevision(app);
        {
            let mut s = self.suivi();
            (s.debut, s.erreur, s.nouveau, s.prevu) = (Some(Instant::now()), None, false, prevu);
            s.ligne = t!("préparation…").to_string();
        }
        app.carte_prise = true;
        let un_modele = app.moteur.is_some() || app.en_demarrage();
        let (tx, suivi, annule, dossier, ctx) = (app.tx_msg.clone(), self.suivi.clone(), self.annule.clone(), self.dossier.clone(), ctx.clone());
        std::thread::spawn(move || {
            let dire = |ligne: String| {
                suivi.lock().unwrap_or_else(|e| e.into_inner()).ligne = ligne;
                ctx.request_repaint();
            };
            let mut en_pause = false;
            // même en cas de panne, la carte doit être rendue au modèle de texte
            let resultat = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut ceder = || {
                    if un_modele {
                        dire(t!("le modèle de texte rend la carte graphique…").to_string());
                    }
                    en_pause = FacadeCanal { tx: tx.clone() }.liberer_carte();
                };
                fabriquer(&cfg, &demande, &dossier, &annule, &mut ceder, &mut |l| dire(l))
            }));
            let resultat = resultat.unwrap_or_else(|_| Err(t!("Atelier a rencontré une panne interne : aucune vidéo n'a été créée.").to_string()));
            {
                let mut s = suivi.lock().unwrap_or_else(|e| e.into_inner());
                (s.debut, s.descendre) = (None, true);
                match resultat {
                    Ok(film) => {
                        s.films.insert(0, film);
                        s.nouveau = true;
                    }
                    // un arrêt demandé n'est pas une erreur
                    Err(_) if annule.load(Ordering::Relaxed) => {}
                    Err(e) => s.erreur = Some(e),
                }
            }
            let _ = tx.send(Msg::CarteRendue(en_pause));
            ctx.request_repaint();
        });
    }

    // -------------------------------------------------------------------------------------- le dessin

    pub fn dessiner(&mut self, ui: &mut egui::Ui, app: &App, actions: &mut Vec<Action>) {
        egui::ScrollArea::vertical().id_salt("page-video").auto_shrink([false, false]).show(ui, |ui| {
            let total = ui.available_width();
            let large = (total - 36.0).clamp(240.0, 960.0);
            ui.horizontal(|ui| {
                ui.add_space(((total - large) / 2.0).max(8.0));
                ui.vertical(|ui| {
                    ui.set_width(large);
                    // sur ce fond, un bouton sans bord ne se verrait pas
                    ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORD);
                    self.contenu(ui, large, app, actions);
                    ui.add_space(24.0);
                });
            });
        });
    }

    fn contenu(&mut self, ui: &mut egui::Ui, large: f32, app: &App, actions: &mut Vec<Action>) {
        ui.add_space(14.0);
        ui.allocate_ui_with_layout(egui::vec2(large, 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(t!("Revenir à la conversation")).clicked() {
                actions.push(Action::Video);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(en_ligne(t!("Créer une vidéo"), 21.0, TEXTE, true)).truncate());
            });
        });
        ui.add(egui::Label::new(petit(t!("Une image, ce qui doit bouger, et Atelier en fait quelques secondes de film. Aucun modèle de texte n'est nécessaire."), GRIS)).wrap());
        if app.accord.is_some() {
            ui.add(egui::Label::new(RichText::new(t!("L'assistant attend votre accord dans la conversation.")).color(JAUNE)).wrap());
        }
        ui.add_space(8.0);
        self.ce_qui_manque(ui, actions);
        // deux colonnes ; une seule quand le navigateur prend la place
        if large >= 640.0 {
            let gauche = (large - 18.0) * 0.56;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(gauche);
                    self.depart(ui, gauche, actions);
                });
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    let reste = ui.available_width();
                    ui.set_width(reste);
                    self.reglages(ui, reste, app, actions);
                });
            });
        } else {
            self.depart(ui, large, actions);
            ui.add_space(6.0);
            self.reglages(ui, large, app, actions);
        }
        self.films(ui, large, actions);
    }

    /// Ce qu'il manque pour faire une vidéo, et le bouton qui l'installe.
    fn ce_qui_manque(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let suivi = self.suivi.clone();
        let s = suivi.lock().unwrap_or_else(|e| e.into_inner());
        let i = &s.installation;
        let Some(outils) = &s.outils else { return };
        if i.debut.is_none() && i.proposition.is_none() && !outils.incomplets() {
            if i.finie && self.image.is_none() {
                ui.add(egui::Label::new(RichText::new(t!("Tout est installé : choisissez une image.")).color(ACCENT)).wrap());
                ui.add_space(8.0);
            }
            return;
        }
        carte().show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(debut) = &i.debut {
                avancement(ui, debut, &i.avance, actions);
                return;
            }
            let texte = match (outils.moteur, &i.proposition) {
                (false, Some(_)) => t!("Pour faire des vidéos, il faut ComfyUI, le logiciel gratuit qui les fabrique, et un modèle vidéo, Wan 2.2. Atelier peut installer les deux, une fois pour toutes."),
                (true, Some(_)) => t!("ComfyUI est là, mais Atelier n'y trouve pas de modèle vidéo entier. Il peut en installer un."),
                (false, None) => t!("Il manque ComfyUI, le logiciel gratuit qui fabrique les vidéos. Il en faut aussi un modèle (Wan 2.2). Le guide montre comment les installer."),
                (true, None) => t!("ComfyUI est là, mais il n'a aucun modèle vidéo. Le guide montre lequel télécharger (Wan 2.2) et où le ranger."),
            };
            ui.add(egui::Label::new(RichText::new(texte).color(TEXTE)).wrap());
            if let Some(p) = &i.proposition {
                self.a_installer = proposition(ui, p, self.a_installer, actions);
            }
            let inconnu = self.dossier_inconnu.then(|| t!("ComfyUI n'a pas été reconnu dans ce dossier : montrez celui qui contient « main.py » et « models », ou suivez le guide."));
            for e in i.erreur.as_deref().into_iter().chain(inconnu) {
                ui.add(egui::Label::new(RichText::new(format!("✗  {e}")).color(ROUGE)).wrap());
            }
            ui.horizontal(|ui| {
                if !outils.moteur && ui.small_button(t!("J'ai déjà ComfyUI…")).on_hover_text(t!("Montrez son dossier : Atelier s'en servira.")).clicked() {
                    actions.push(Action::TrouverComfyui);
                }
                let guide = if crate::langue::code() == "fr" { "README.fr.md#cr%C3%A9er-des-vid%C3%A9os-%C3%A0-partir-dune-image-facultatif" } else { "README.md#creating-videos-from-an-image-optional" };
                ui.hyperlink_to(t!("Ouvrir le guide"), format!("https://github.com/neuralartjourney/atelier/blob/main/{guide}"));
            });
        });
        ui.add_space(8.0);
    }

    /// La grande case de l'image de départ : on y clique pour choisir un fichier.
    fn depart(&mut self, ui: &mut egui::Ui, large: f32, actions: &mut Vec<Action>) {
        // l'aperçu est arrivé : il devient une image de la carte graphique, une seule fois
        let recu = self.suivi().apercu.take();
        if let Some((chemin, vue)) = recu {
            let image = vue.map(|(l, h, points)| egui::ColorImage::from_rgba_unmultiplied([l, h], &points));
            self.dessin = Some((chemin, image.map(|i| ui.ctx().load_texture("image-de-depart", i, egui::TextureOptions::LINEAR))));
        }
        let (case, rep) = ui.allocate_exact_size(egui::vec2(large, (large * 0.62).clamp(180.0, 360.0)), egui::Sense::click());
        let p = ui.painter_at(case);
        p.rect(case, 12, CARTE, egui::Stroke::new(1.0, if rep.hovered() { ACCENT } else { BORD }), egui::StrokeKind::Inside);
        let ecrire = |haut: f32, texte: &str, taille: f32, couleur: Color32| {
            let g = p.layout(texte.to_string(), egui::FontId::proportional(taille), couleur, case.width() - 30.0);
            p.galley(case.center() + egui::vec2(-g.size().x / 2.0, haut - g.size().y / 2.0), g, couleur);
        };
        match (&self.image, &self.dessin) {
            (None, _) => {
                ecrire(-14.0, t!("Cliquez pour choisir une image"), 16.0, TEXTE);
                ecrire(14.0, t!("ou déposez-la ici, ou collez-la avec Ctrl+V"), 13.0, GRIS);
            }
            (Some(image), Some((de, Some(dessin)))) if de == image => {
                let place = case.shrink(8.0);
                let taille = dessin.size_vec2();
                let taille = taille * (place.width() / taille.x.max(1.0)).min(place.height() / taille.y.max(1.0));
                let tout = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                p.image(dessin.id(), egui::Rect::from_center_size(place.center(), taille), tout, Color32::WHITE);
            }
            (Some(image), Some((de, None))) if de == image => ecrire(0.0, t!("Pas d'aperçu pour cette image, mais elle peut servir."), 13.0, GRIS),
            _ => ecrire(0.0, t!("Lecture de l'image…"), 13.0, GRIS),
        }
        if rep.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            actions.push(Action::ImageDeDepart);
        }
        if let Some(image) = &self.image {
            ui.add(egui::Label::new(petit(t!("{nom} · cliquez sur l'image pour en changer", nom = nom_court(image)), SOMBRE)).truncate()).on_hover_text(image.display().to_string());
        }
    }

    /// À droite : ce qui bouge, la durée, la finesse, le modèle, et le bouton.
    fn reglages(&mut self, ui: &mut egui::Ui, large: f32, app: &App, actions: &mut Vec<Action>) {
        ui.label(en_ligne(t!("Ce qui doit bouger"), 14.0, TEXTE, true));
        egui::Frame::new().fill(CARTE).stroke(egui::Stroke::new(1.0, BORD)).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            let invite = t!("Exemple : le bateau avance lentement, la brume glisse sur l'eau, la caméra se rapproche. Laissé vide : un mouvement léger.");
            egui::ScrollArea::vertical().id_salt("consigne-video").min_scrolled_height(84.0).max_height(130.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut self.texte).hint_text(RichText::new(invite).color(SOMBRE)).desired_rows(4).desired_width(f32::INFINITY).frame(false));
            });
        });
        ui.add_space(4.0);
        reglage(ui, t!("Durée"), |ui| {
            for s in [2, 3, 4, 5] {
                ui.selectable_value(&mut self.secondes, s, t!("{s} s", s = s));
            }
        });
        reglage(ui, t!("Finesse"), |ui| {
            ui.selectable_value(&mut self.fine, false, t!("Normale"));
            ui.selectable_value(&mut self.fine, true, t!("Fine")).on_hover_text(t!("Une image plus nette, et une attente bien plus longue."));
        });
        let outils = self.suivi().outils.clone().unwrap_or_default();
        let retenu = self.modele(app);
        match (outils.graphe, outils.modeles.as_slice()) {
            (true, _) => reglage(ui, t!("Modèle"), |ui| drop(ui.label(petit(t!("celui de votre graphe ComfyUI"), SOMBRE)))),
            (_, []) => {}
            (_, [seul]) => reglage(ui, t!("Modèle"), |ui| drop(ui.label(petit(*seul, SOMBRE)))),
            (_, plusieurs) => reglage(ui, t!("Modèle"), |ui| {
                for (i, m) in plusieurs.iter().enumerate() {
                    let nom = if i == 0 { t!("Grand") } else { t!("Petit") };
                    if ui.selectable_label(retenu == Some(*m), nom).on_hover_text(*m).clicked() {
                        self.modele = Some(*m);
                    }
                }
                ui.label(petit(retenu.unwrap_or(""), SOMBRE));
            }),
        }
        ui.add_space(8.0);
        let en_cours = self.en_cours();
        if let Some(debut) = en_cours {
            carte().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0).color(ACCENT));
                    ui.label(en_ligne(&t!("Vidéo en cours · {duree}", duree = duree(&debut)), 14.0, TEXTE, true));
                });
                let (ligne, prevu) = {
                    let s = self.suivi();
                    (s.ligne.clone(), s.prevu)
                };
                if let Some(prevu) = prevu.filter(|p| *p > 0) {
                    let passe = debut.elapsed().as_secs();
                    ui.add(egui::ProgressBar::new((passe as f32 / prevu as f32).min(0.97)).desired_height(6.0).fill(ACCENT));
                    let reste = if passe < prevu { t!("encore {duree} environ", duree = environ(prevu - passe)) } else { t!("un peu plus long que prévu, mais le travail continue").to_string() };
                    ui.add(egui::Label::new(RichText::new(reste).color(TEXTE)).wrap());
                }
                ui.add(egui::Label::new(petit(ligne.rsplit_once(" · ").map_or(ligne.as_str(), |(quoi, _)| quoi), GRIS)).wrap());
                if ui.button(t!("Arrêter")).clicked() {
                    actions.push(Action::ArreterVideo);
                }
            });
        } else {
            let empechement = self.empechement(app);
            let titre = RichText::new(t!("Créer la vidéo")).size(16.0).color(SOMBRE_SUR_ACCENT);
            ui.add_enabled_ui(empechement.is_none(), |ui| {
                if ui.add_sized([large, 40.0], egui::Button::new(titre).fill(ACCENT)).clicked() {
                    actions.push(Action::CreerVideo);
                }
            });
            let dessous = empechement.unwrap_or_else(|| match self.prevision(app) {
                Some(s) => t!("Compter environ {duree}. La carte graphique tourne à fond : pas de jeu pendant ce temps.", duree = environ(s)),
                None => t!("Compter plusieurs minutes. La carte graphique tourne à fond : pas de jeu pendant ce temps.").to_string(),
            });
            ui.add(egui::Label::new(petit(dessous, GRIS)).wrap());
        }
        // un modèle de texte lancé par un autre programme : Atelier ne peut pas lui demander de céder la place
        if en_cours.is_none() && app.pret() && app.moteur.is_none() {
            ui.add(egui::Label::new(petit(t!("Un modèle de texte lancé par un autre programme occupe la carte graphique : arrêtez-le d'abord, sinon la vidéo sera très lente ou échouera."), JAUNE)).wrap());
        }
        let mut s = self.suivi();
        if let Some(e) = s.erreur.clone() {
            ui.add_space(4.0);
            let cadre = egui::Frame::new().fill(Color32::from_rgb(52, 30, 30)).corner_radius(8).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(format!("✗  {e}")).color(ROUGE)).wrap());
            });
            if std::mem::take(&mut s.descendre) {
                cadre.response.scroll_to_me(None);
            }
        }
    }

    /// Le dernier film en grand s'il vient d'être fait, puis les autres.
    fn films(&self, ui: &mut egui::Ui, large: f32, actions: &mut Vec<Action>) {
        let (films, nouveau) = {
            let s = self.suivi();
            (s.films.iter().take(FILMS_MONTRES).cloned().collect::<Vec<_>>(), s.nouveau)
        };
        ui.add_space(12.0);
        ui.allocate_ui_with_layout(egui::vec2(large, 26.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(t!("Changer de dossier…")).on_hover_text(t!("Où ranger les prochaines vidéos. Celles qui sont déjà faites ne bougent pas.")).clicked() {
                actions.push(Action::DossierVideos);
            }
            if self.dossier.is_dir() && ui.small_button(t!("Ouvrir le dossier")).clicked() {
                actions.push(Action::OuvrirDossier(self.dossier.clone()));
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(en_ligne(t!("Vos vidéos"), 15.0, TEXTE, true));
                ui.add(egui::Label::new(petit(t!("rangées dans {dossier}", dossier = self.dossier.display()), SOMBRE)).truncate());
            });
        });
        ui.add_space(4.0);
        let mut films = films.as_slice();
        if films.is_empty() {
            ui.label(petit(t!("Aucune pour l'instant : la première apparaîtra ici."), SOMBRE));
            return;
        }
        if let (true, [dernier, reste @ ..]) = (nouveau, films) {
            let titre = ui.label(RichText::new(t!("Votre vidéo est prête : cliquez dessus pour la lire.")).color(ACCENT));
            film(ui, dernier, egui::vec2(large.min(640.0), 400.0), actions);
            if std::mem::take(&mut self.suivi().descendre) {
                ui.scroll_to_rect(titre.rect.union(ui.min_rect().intersect(egui::Rect::everything_below(titre.rect.top()))), None);
            }
            ui.add_space(8.0);
            films = reste;
        }
        // autant de vignettes par rangée que la largeur en accepte
        let colonnes = ((large + 14.0) / 224.0).floor().max(1.0);
        let vignette = (large + 14.0) / colonnes - 14.0;
        for rangee in films.chunks(colonnes as usize) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for f in rangee {
                    ui.vertical(|ui| {
                        ui.set_width(vignette);
                        film(ui, f, egui::vec2(vignette, vignette), actions);
                    });
                }
            });
            ui.add_space(8.0);
        }
    }

    /// Essai (photo de contrôle) : la page avec une image de départ et des films déjà faits.
    #[cfg(debug_assertions)]
    pub fn essai(&mut self, image: PathBuf, films: Vec<Film>, etat: &str, ctx: &egui::Context) {
        self.poser(&[image], ctx);
        // la lecture du disque passe avant : elle remplacerait ces films par les vrais
        while self.suivi().outils.is_none() || self.suivi().apercu.is_none() {
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut s = self.suivi();
        if etat == "installation" {
            s.installation.debut = Instant::now().checked_sub(Duration::from_secs(1312));
            s.installation.avance = Avance { quoi: t!("téléchargement du modèle · fichier {n} sur {total}", n = 5, total = 6), fait: 15_900_000_000, total: 39_645_233_583, debit: 11_600_000.0 };
        }
        s.films = films;
        (s.nouveau, s.descendre) = (etat == "fini", true);
        if etat == "cours" {
            (s.debut, s.prevu) = (Instant::now().checked_sub(Duration::from_secs(132)), Some(550));
            s.ligne = t!("création de la vidéo · étape {n} sur {total} · {duree}", n = 2, total = 4, duree = tools::duree(121));
        } else if etat == "erreur" {
            s.erreur = Some(t!("« {nom} » est ouvert et utilise la carte graphique : fermez-le, puis recommencez.", nom = "bf6"));
        }
    }
}

/// Une durée prévue, sans fausse précision : à la minute près, ou à dix secondes près sous une minute et demie.
fn environ(secondes: u64) -> String {
    match (secondes + 30) / 60 {
        _ if secondes < 90 => t!("{s} s", s = secondes.div_ceil(10).max(1) * 10),
        n if n < 90 => t!("{n} min", n = n),
        n => t!("{h} h {m} min", h = n / 60, m = n % 60),
    }
}

/// Ce qu'il y a pour faire une vidéo, et ce qu'Atelier peut installer s'il manque quelque chose.
fn regarder(cfg: &Config) -> (videos::Outils, Option<Proposition>) {
    let outils = videos::outils(cfg);
    let proposition = if outils.prets() { None } else { installation::proposer(cfg) };
    (outils, proposition)
}

/// Le modèle à installer, où, et le bouton. Rend le modèle choisi par la personne.
fn proposition(ui: &mut egui::Ui, p: &Proposition, voulu: Option<&'static str>, actions: &mut Vec<Action>) -> Option<&'static str> {
    let mut voulu = voulu;
    let Some(choix) = p.retenu(voulu) else { return voulu };
    ui.add_space(4.0);
    reglage(ui, t!("Modèle"), |ui| {
        for c in &p.choix {
            let nom = if c.modele == videos::WAN14 { t!("Grand") } else { t!("Petit") };
            let nom = if c.conseille { t!("{nom} · conseillé ici", nom = nom) } else { nom.to_string() };
            if ui.selectable_label(c.modele == choix.modele, nom).on_hover_text(c.modele).clicked() {
                voulu = Some(c.modele);
            }
        }
    });
    let note = if choix.modele == videos::WAN14 {
        t!("Wan 2.2 14B : les plus belles vidéos. Essayé avec une carte de 24 Go et 64 Go de mémoire vive.")
    } else {
        t!("Wan 2.2 5B : plus léger, prévu pour une carte de 8 Go ou plus. Les vidéos sont moins belles.")
    };
    ui.add(egui::Label::new(petit(note, GRIS)).wrap());
    reglage(ui, t!("Dossier"), |ui| {
        if p.sans_comfyui() && ui.small_button(t!("Changer de dossier…")).clicked() {
            actions.push(Action::DossierComfyui);
        }
        let lieu = t!("{dossier} · {libre} Go libres", dossier = p.dossier.display(), libre = catalogue::en_go(p.libre));
        ui.add(egui::Label::new(petit(&lieu, GRIS)).truncate()).on_hover_text(lieu);
    });
    if p.lent {
        ui.add(egui::Label::new(petit(t!("Ce disque est lent : avant chaque vidéo, le modèle mettra plusieurs minutes à se charger. Un SSD va bien plus vite."), JAUNE)).wrap());
    }
    ui.add_space(4.0);
    let empechement = p.empechement(choix);
    let taille = catalogue::en_go(choix.reste);
    let titre = if choix.commence { t!("⬇  Reprendre l'installation · encore {taille} Go", taille = taille) } else { t!("⬇  Télécharger et installer · {taille} Go", taille = taille) };
    let bouton = egui::Button::new(RichText::new(titre).color(SOMBRE_SUR_ACCENT)).fill(ACCENT);
    if ui.add_enabled(empechement.is_none(), bouton).clicked() {
        actions.push(Action::InstallerVideo);
    }
    match empechement {
        Some(raison) => ui.add(egui::Label::new(RichText::new(raison).color(JAUNE)).wrap()),
        None => ui.add(egui::Label::new(petit(t!("Tout vient des pages officielles de ComfyUI, sur GitHub et Hugging Face. Vous pouvez arrêter et reprendre quand vous voulez."), SOMBRE)).wrap()),
    };
    voulu
}

/// Où en est l'installation, et le bouton qui l'arrête.
fn avancement(ui: &mut egui::Ui, debut: &Instant, a: &Avance, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(16.0).color(ACCENT));
        ui.label(en_ligne(&t!("Installation en cours · {duree}", duree = duree(debut)), 14.0, TEXTE, true));
    });
    if a.total > 0 {
        ui.add(egui::ProgressBar::new(a.fait as f32 / a.total as f32).desired_height(6.0).fill(ACCENT));
        let mut ligne = t!("{fait} Go sur {total}", fait = catalogue::en_go(a.fait), total = catalogue::en_go(a.total));
        if a.debit > 0.0 {
            let reste = environ((a.total.saturating_sub(a.fait) as f64 / a.debit) as u64);
            ligne = format!("{ligne} · {}", t!("{debit} Mo/s · encore {duree} environ", debit = catalogue::court(a.debit / 1_000_000.0), duree = reste));
        }
        ui.add(egui::Label::new(RichText::new(ligne).color(TEXTE)).wrap());
    }
    ui.add(egui::Label::new(petit(&a.quoi, GRIS)).wrap());
    ui.horizontal(|ui| {
        if ui.button(t!("Arrêter")).on_hover_text(t!("Ce qui est déjà reçu est gardé : l'installation reprendra là.")).clicked() {
            actions.push(Action::ArreterInstallationVideo);
        }
        ui.add(egui::Label::new(petit(t!("Laissez Atelier ouvert ; vous pouvez continuer à vous en servir."), SOMBRE)).wrap());
    });
}

/// Une rangée de réglages : son nom, à la même place d'une rangée à l'autre, puis ses choix.
fn reglage(ui: &mut egui::Ui, nom: &str, choix: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let haut = ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
        ui.set_min_height(haut);
        ui.allocate_ui_with_layout(egui::vec2(58.0, haut), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(58.0);
            ui.label(petit(nom, GRIS));
        });
        choix(ui);
    });
}

/// Un film : son affiche, qui le lit d'un clic, et ce qu'on en sait.
fn film(ui: &mut egui::Ui, f: &Film, place: egui::Vec2, actions: &mut Vec<Action>) {
    let rep = match f.affiche.as_ref().and_then(|a| texture_image(ui.ctx(), a)) {
        Some(affiche) => affiche_de_film(ui, &affiche, place),
        None => ui.button(t!("Lire la vidéo")),
    };
    if rep.clicked() {
        actions.push(Action::LireVideo(f.fichier.clone()));
    }
    rep.context_menu(|ui| {
        if ui.button(t!("Lire la vidéo")).clicked() {
            actions.push(Action::LireVideo(f.fichier.clone()));
            ui.close_menu();
        }
        if ui.button(t!("Ouvrir le dossier")).clicked() {
            actions.push(Action::Montrer(f.fichier.display().to_string()));
            ui.close_menu();
        }
    });
    let titre = if f.description == SANS_CONSIGNE { nom_court(&f.fichier) } else { f.description.clone() };
    ui.add(egui::Label::new(petit(titre.replace('\n', " "), GRIS)).truncate()).on_hover_text(titre);
    let mut detail = t!("{s} s", s = f.secondes);
    for morceau in [format!("{} × {}", f.largeur, f.hauteur), f.modele.clone(), t!("faite en {duree}", duree = tools::duree(f.faite_en))] {
        if !morceau.is_empty() {
            detail = format!("{detail} · {morceau}");
        }
    }
    ui.add(egui::Label::new(petit(&detail, SOMBRE)).truncate()).on_hover_text(&detail);
}

/// Fait un film de bout en bout et le range. `ceder` : demander la carte graphique au modèle de texte, une fois certain que
/// le travail peut commencer.
fn fabriquer(cfg: &Config, demande: &videos::Demande, dossier: &Path, annule: &Arc<AtomicBool>, ceder: &mut dyn FnMut(), dire: &mut dyn FnMut(String)) -> Result<Film, String> {
    if let Some(nom) = crate::moteur::occupant(cfg) {
        return Err(t!("« {nom} » est ouvert et utilise la carte graphique : fermez-le, puis recommencez.", nom = nom));
    }
    videos::verifier(cfg, demande)?;
    ceder();
    let video = videos::creer(cfg, demande, annule, dire)?;
    let nom = if demande.description == SANS_CONSIGNE { demande.image.file_stem().unwrap_or_default().to_string_lossy().to_string() } else { demande.description.clone() };
    let nom = format!("{}-{}.mp4", images::nom_de(&nom), chrono::Local::now().format("%Y-%m-%d-%H%M%S"));
    videos::ranger(demande, &video, &dossier.join(nom))
}

#[cfg(test)]
#[path = "essais_studio.rs"]
mod essais;
