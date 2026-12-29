//! La fenêtre graphique (sous-module de ui.rs) : les conversations à gauche, la discussion au centre,
//! les informations à droite. Toute la logique vient de `App` ; ce fichier ne fait que dessiner et écouter.

use super::{App, Bloc, Cmd, EtatMoteur, EtatOutil, COMMANDES, VERSION};
use crate::agent::seuil_compactage;
use crate::config::{Mode, EFFORTS};
use crate::permissions::Decision;
use crate::session;
use crate::tools::{self, LigneDiff, Tache, Vue};
use eframe::egui::{self, Color32, RichText};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[path = "studio.rs"]
mod studio;

const FOND: Color32 = Color32::from_rgb(31, 31, 30);
const FOND_COTE: Color32 = Color32::from_rgb(24, 24, 23);
const CARTE: Color32 = Color32::from_rgb(42, 42, 40);
const BORD: Color32 = Color32::from_rgb(60, 60, 57);
const TEXTE: Color32 = Color32::from_rgb(233, 231, 225);
const GRIS: Color32 = Color32::from_rgb(156, 154, 146);
const SOMBRE: Color32 = Color32::from_rgb(110, 108, 102);
const ACCENT: Color32 = Color32::from_rgb(110, 196, 170);
const VERT: Color32 = Color32::from_rgb(120, 200, 120);
const ROUGE: Color32 = Color32::from_rgb(236, 112, 112);
const JAUNE: Color32 = Color32::from_rgb(230, 190, 110);
const BLEU: Color32 = Color32::from_rgb(130, 180, 240);
const VIOLET: Color32 = Color32::from_rgb(190, 155, 235);

const LARGEUR_DISCUSSION: f32 = 780.0;
/// Nombre de dessins avant de prendre l'image de contrôle.
const DESSINS_AVANT_IMAGE: u32 = 120;

/// Ce que la personne a fait dans la fenêtre pendant un dessin ; appliqué une fois le dessin fini.
enum Action {
    Envoyer,
    /// Pendant le travail : le message part tout de suite, la réponse en cours est coupée (Ctrl+Entrée).
    EnvoyerMaintenant,
    Commande(String),
    Reprendre(PathBuf),
    /// Mettre cette conversation à la corbeille d'Atelier.
    Supprimer(PathBuf),
    Accord(Decision),
    Interrompre,
    Effort(String),
    Mode(Mode),
    ChoisirDossier,
    JoindreImage,
    Montrer(String),
    /// Lire ce film dans le volet du navigateur, ou avec le lecteur de Windows.
    LireVideo(PathBuf),
    /// Ouvrir la page « Vidéo » avec cette image.
    Animer(PathBuf),
    /// Ouvrir la page « Vidéo », ou revenir à la conversation.
    Video,
    /// Choisir l'image de départ de la prochaine vidéo.
    ImageDeDepart,
    CreerVideo,
    ArreterVideo,
    /// Où ranger les vidéos de cette page.
    DossierVideos,
    /// Installer ce qui manque pour faire des vidéos : ComfyUI et un modèle.
    InstallerVideo,
    ArreterInstallationVideo,
    /// Où installer ComfyUI.
    DossierComfyui,
    /// Montrer le ComfyUI que la personne a déjà.
    TrouverComfyui,
    OuvrirDossier(PathBuf),
    Completer(String),
    Exemple(String),
    /// Le bouton micro (ou F2) : commencer ou finir une dictée.
    Dictee,
    /// Le bouton de mise à jour : chercher la dernière version, puis l'installer.
    MiseAJour,
    /// Ouvrir la fenêtre des modèles à télécharger, et en lire la liste.
    Catalogue,
    /// Montrer où est Strata, quand Atelier ne l'a pas trouvé.
    TrouverStrata,
    /// Télécharger et installer ce modèle de la liste.
    InstallerModele(String),
    ArreterInstallation,
    MettreStrataAJour,
    /// Lancer le moteur, ou non, à l'ouverture d'Atelier.
    MoteurAuto(bool),
    /// Où ranger les modèles téléchargés : vrai pour choisir, faux pour revenir au dossier de Strata.
    DossierModeles(bool),
    /// Ouvrir ou fermer le volet du navigateur.
    Navigateur,
}

pub struct Fenetre {
    app: App,
    texte: String,
    image: Option<PathBuf>,
    dessins: u32,
    image_demandee: bool,
    erreur_image: Arc<Mutex<Option<String>>>,
    conversations: Vec<session::Resume>,
    dossiers: Vec<PathBuf>,
    listes_lues: Option<Instant>,
    choix_menu: usize,
    focus_voulu: bool,
    dictee: crate::voix::Dictee,
    /// Le texte qui était déjà dans la zone de saisie quand la dictée a commencé.
    avant_dictee: String,
    /// La hauteur de chaque bloc de la discussion au dernier dessin, avec ce qui peut la changer : un bloc hors de
    /// la vue est remplacé par un vide de même hauteur, pour qu'une longue conversation reste fluide.
    hauteurs: std::cell::RefCell<Vec<(u64, f32)>>,
    /// Où en est la mise à jour demandée par le bouton.
    maj: Arc<Mutex<crate::maj::Etat>>,
    /// La recherche d'une version plus récente, faite une fois à l'ouverture.
    maj_cherchee: bool,
    /// Le volet du navigateur, à la place des informations de droite quand il est ouvert.
    navigateur: crate::navigateur::Volet,
    /// La page « Vidéo », à la place de la conversation quand elle est ouverte.
    studio: studio::Studio,
    film_avant: bool,
    /// Les modèles à télécharger, et l'installation en cours.
    catalogue: Arc<Mutex<crate::catalogue::Suivi>>,
    fenetre_modeles: bool,
    /// Ce qu'on cherche dans la liste des modèles, et si l'on ne veut que ceux qui conviennent à ce PC.
    cherche_modele: String,
    seulement_adaptes: bool,
    /// Les listes de gauche, relues sur le disque par un fil à part (avec le dossier qu'elles concernent).
    listes_recues: Arc<Mutex<Option<Listes>>>,
    lecture_en_cours: Arc<std::sync::atomic::AtomicBool>,
    /// Le nombre de blocs au dernier dessin : quand il baisse, les aperçus d'images gardés sont libérés.
    nb_blocs: usize,
    /// Le dernier texte reçu de la dictée (pour garder ce que la personne tape pendant qu'elle parle).
    dicte: String,
    /// Le message de l'historique rappelé par la flèche du haut.
    rappel: Option<usize>,
    /// La recherche dans la conversation (Ctrl+F) : le texte cherché, les blocs trouvés, celui où l'on est.
    recherche: Option<String>,
    trouves: Vec<usize>,
    trouve: usize,
    recherche_faite: (String, usize),
    focus_recherche: bool,
    /// Le bloc à amener à l'écran au prochain dessin.
    aller_a: std::cell::Cell<Option<usize>>,
    /// La fermeture pendant un travail : 0 rien, 1 la question est posée, 2 la personne a confirmé.
    fermeture: u8,
    occupe_avant: bool,
    accord_avant: bool,
    /// La taille de la fenêtre, retenue pour la prochaine ouverture.
    taille: Option<[f32; 2]>,
}

/// Le dossier de travail, ses conversations et les autres dossiers connus.
type Listes = (PathBuf, Vec<session::Resume>, Vec<PathBuf>);

/// Le fichier où la taille de la fenêtre est retenue.
fn fichier_taille() -> PathBuf {
    crate::config::dossier_appli().join("fenetre.json")
}

/// La taille retenue à la dernière fermeture, si elle est raisonnable.
fn taille_retenue() -> Option<[f32; 2]> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(fichier_taille()).ok()?).ok()?;
    let (l, h) = (v.get("largeur")?.as_f64()? as f32, v.get("hauteur")?.as_f64()? as f32);
    ((760.0..=6000.0).contains(&l) && (480.0..=4000.0).contains(&h)).then_some([l, h])
}

/// Le texte d'un bloc, pour la recherche.
fn texte_du_bloc(bloc: &Bloc) -> String {
    match bloc {
        Bloc::Personne(t) | Bloc::Texte(t) | Bloc::Info(t) | Bloc::Erreur(t) => t.clone(),
        Bloc::Reflexion { texte, .. } => texte.clone(),
        Bloc::Outil { resume, apercu, .. } => format!("{resume}\n{apercu}"),
    }
}

/// Ce qui change la hauteur d'un bloc : la largeur et le contenu.
fn empreinte(bloc: &Bloc, largeur: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (largeur as i32).hash(&mut h);
    std::mem::discriminant(bloc).hash(&mut h);
    match bloc {
        Bloc::Personne(t) | Bloc::Texte(t) | Bloc::Info(t) | Bloc::Erreur(t) => t.hash(&mut h),
        Bloc::Reflexion { texte, .. } => texte.len().hash(&mut h),
        Bloc::Outil { resume, apercu, vue, .. } => {
            (resume, apercu.is_empty()).hash(&mut h);
            match vue {
                Vue::Rien => 0usize.hash(&mut h),
                Vue::Diff { lignes, .. } => (1usize, lignes.len()).hash(&mut h),
                Vue::Taches(t) => (2usize, t.len()).hash(&mut h),
                Vue::Image(c) => (3usize, c).hash(&mut h),
                Vue::Video { fichier, .. } => (4usize, fichier).hash(&mut h),
            }
        }
    }
    h.finish()
}

fn milliers(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1} M", n as f64 / 1_000_000.0).replace('.', ",")
    } else if n >= 1_000 {
        format!("{:.1} k", n as f64 / 1_000.0).replace('.', ",")
    } else {
        n.to_string()
    }
}

/// Le bouton de la dictée : un micro dessiné (gris au repos, sur un rond rouge pendant l'écoute, jaune pendant la reconnaissance).
fn bouton_micro(ui: &mut egui::Ui, etat: &crate::voix::Etat) -> egui::Response {
    let (rect, rep) = ui.allocate_exact_size(egui::vec2(26.0, 28.0), egui::Sense::click());
    let p = ui.painter();
    let c = rect.center();
    let couleur = match etat {
        crate::voix::Etat::Enregistre(_) => {
            p.circle_filled(c, 13.0, ROUGE);
            Color32::WHITE
        }
        crate::voix::Etat::Reconnait(_) => JAUNE,
        crate::voix::Etat::Pret => {
            if rep.hovered() {
                TEXTE
            } else {
                GRIS
            }
        }
    };
    let trait_ = egui::Stroke::new(1.6, couleur);
    // la tête du micro
    p.rect_filled(egui::Rect::from_center_size(c + egui::vec2(0.0, -3.5), egui::vec2(7.0, 12.0)), egui::CornerRadius::same(4), couleur);
    // l'arceau
    let centre = c + egui::vec2(0.0, -1.5);
    let arc: Vec<egui::Pos2> = (0..=12)
        .map(|i| {
            let a = std::f32::consts::PI * i as f32 / 12.0;
            centre + egui::vec2(6.5 * a.cos(), 6.5 * a.sin())
        })
        .collect();
    p.add(egui::Shape::line(arc, trait_));
    // le pied
    p.line_segment([c + egui::vec2(0.0, 5.0), c + egui::vec2(0.0, 8.5)], trait_);
    p.line_segment([c + egui::vec2(-4.0, 8.5), c + egui::vec2(4.0, 8.5)], trait_);
    rep
}

fn duree(depuis: &Instant) -> String {
    let s = depuis.elapsed().as_secs();
    if s >= 60 {
        t!("{m} min {s} s", m = s / 60, s = format!("{:02}", s % 60))
    } else {
        t!("{s} s", s = s)
    }
}

fn nom_court(p: &std::path::Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string())
}

fn carte() -> egui::Frame {
    egui::Frame::new().fill(CARTE).stroke(egui::Stroke::new(1.0, BORD)).corner_radius(8).inner_margin(egui::Margin::same(10))
}

fn petit(texte: impl Into<String>, couleur: Color32) -> RichText {
    RichText::new(texte).size(12.5).color(couleur)
}

/// Une rangée cliquable sur toute la largeur, texte à gauche, coupé s'il est trop long.
fn rangee(ui: &mut egui::Ui, actif: bool, texte: impl Into<egui::WidgetText>) -> egui::Response {
    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        ui.add(egui::SelectableLabel::new(actif, texte))
    })
    .inner
}

fn titre_section(ui: &mut egui::Ui, texte: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(texte).size(12.5).color(GRIS).strong());
    ui.add_space(2.0);
}

/// Une petite icône pour la fenêtre : un losange clair sur fond sombre.
fn icone() -> egui::IconData {
    let n = 48usize;
    let mut rgba = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let dx = (x as f32 - 23.5).abs();
            let dy = (y as f32 - 23.5).abs();
            let c = if dx + dy < 15.0 { ACCENT } else { FOND_COTE };
            rgba.extend_from_slice(&[c.r(), c.g(), c.b(), 255]);
        }
    }
    egui::IconData { rgba, width: n as u32, height: n as u32 }
}

fn polices(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    let dossier = std::env::var("WINDIR").map(|w| format!("{w}\\Fonts")).unwrap_or_else(|_| "C:\\Windows\\Fonts".to_string());
    let gras = egui::FontFamily::Name("gras".into());
    // La famille « gras » doit toujours exister : sans la police grasse de Windows, elle reprend la police courante.
    let courantes = f.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    f.families.insert(gras.clone(), courantes);
    for (nom, fichier, famille) in [
        ("segoe", "segoeui.ttf", egui::FontFamily::Proportional),
        ("segoe-gras", "seguisb.ttf", gras),
        ("consolas", "consola.ttf", egui::FontFamily::Monospace),
    ] {
        if let Ok(octets) = std::fs::read(format!("{dossier}\\{fichier}")) {
            f.font_data.insert(nom.to_string(), Arc::new(egui::FontData::from_owned(octets)));
            f.families.entry(famille).or_default().insert(0, nom.to_string());
        }
    }
    // Les petits symboles (losanges, cases à cocher, flèches) manquent aux polices de texte : une police de
    // symboles de Windows les fournit, en dernier recours, dans les trois familles.
    if let Ok(octets) = std::fs::read(format!("{dossier}\\seguisym.ttf")) {
        f.font_data.insert("symboles".to_string(), Arc::new(egui::FontData::from_owned(octets)));
        for famille in [egui::FontFamily::Proportional, egui::FontFamily::Monospace, egui::FontFamily::Name("gras".into())] {
            f.families.entry(famille).or_default().push("symboles".to_string());
        }
    }
    // Les écritures d'Asie manquent aux polices ci-dessus : la police de Windows qui les porte est ajoutée en
    // secours quand l'interface est dans une de ces langues.
    let secours: &[&str] = match crate::langue::code().as_str() {
        "zh" => &["msyh.ttc", "simsun.ttc"],
        "ja" => &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"],
        "ko" => &["malgun.ttf"],
        _ => &[],
    };
    if let Some(octets) = secours.iter().find_map(|fichier| std::fs::read(format!("{dossier}\\{fichier}")).ok()) {
        f.font_data.insert("asie".to_string(), Arc::new(egui::FontData::from_owned(octets)));
        for famille in [egui::FontFamily::Proportional, egui::FontFamily::Monospace, egui::FontFamily::Name("gras".into())] {
            f.families.entry(famille).or_default().push("asie".to_string());
        }
    }
    ctx.set_fonts(f);
}

fn style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = FOND;
    v.window_fill = CARTE;
    v.extreme_bg_color = Color32::from_rgb(20, 20, 19);
    v.faint_bg_color = CARTE;
    v.override_text_color = Some(TEXTE);
    v.selection.bg_fill = Color32::from_rgb(52, 86, 76);
    v.selection.stroke = egui::Stroke::new(1.0, TEXTE);
    v.hyperlink_color = BLEU;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORD);
    v.widgets.inactive.weak_bg_fill = CARTE;
    v.widgets.inactive.bg_fill = CARTE;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(54, 54, 51);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(62, 62, 58);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        // la barre de défilement se voit toujours, pas seulement quand la souris passe dessus
        s.spacing.scroll.dormant_handle_opacity = 0.5;
        s.spacing.scroll.floating_width = 5.0;
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        for (genre, taille) in [
            (egui::TextStyle::Body, 14.5),
            (egui::TextStyle::Button, 14.0),
            (egui::TextStyle::Small, 12.0),
            (egui::TextStyle::Monospace, 13.0),
            (egui::TextStyle::Heading, 19.0),
        ] {
            if let Some(f) = s.text_styles.get_mut(&genre) {
                f.size = taille;
            }
        }
    });
}

// ------------------------------------------------------------------------------------------ texte mis en forme

/// Une ligne avec du **gras**, de l'*italique* et du `code`.
fn en_ligne(texte: &str, taille: f32, couleur: Color32, tout_gras: bool) -> egui::text::LayoutJob {
    let penche = std::cell::Cell::new(false);
    let normal = |gras: bool| egui::TextFormat {
        font_id: if gras { egui::FontId::new(taille, egui::FontFamily::Name("gras".into())) } else { egui::FontId::proportional(taille) },
        color: couleur,
        italics: penche.get(),
        ..Default::default()
    };
    let code = egui::TextFormat { font_id: egui::FontId::monospace(taille - 1.0), color: BLEU, ..Default::default() };
    let mut job = egui::text::LayoutJob::default();
    let car: Vec<char> = texte.chars().collect();
    let mut cour = String::new();
    let mut gras = tout_gras;
    let mut i = 0;
    while i < car.len() {
        if car[i] == '`' {
            if let Some(fin) = car[i + 1..].iter().position(|&c| c == '`') {
                if !cour.is_empty() {
                    job.append(&std::mem::take(&mut cour), 0.0, normal(gras));
                }
                let c: String = car[i + 1..i + 1 + fin].iter().collect();
                job.append(&c, 0.0, code.clone());
                i += fin + 2;
                continue;
            }
        }
        if !tout_gras && car[i] == '*' && car.get(i + 1) == Some(&'*') {
            let ouvre = !gras && car[i + 2..].windows(2).any(|p| p == ['*', '*']);
            if gras || ouvre {
                if !cour.is_empty() {
                    job.append(&std::mem::take(&mut cour), 0.0, normal(gras));
                }
                gras = !gras;
                i += 2;
                continue;
            }
        }
        // *italique* : une étoile seule, collée au mot qu'elle ouvre et à celui qu'elle ferme (« 2 * 3 » n'en est pas)
        let seule = |j: usize| car[j] == '*' && car.get(j + 1) != Some(&'*') && (j == 0 || car[j - 1] != '*');
        if !tout_gras && seule(i) {
            let ferme = penche.get() && i > 0 && !car[i - 1].is_whitespace();
            let ouvre = !penche.get() && car.get(i + 1).is_some_and(|c| !c.is_whitespace()) && (i + 2..car.len()).any(|j| seule(j) && !car[j - 1].is_whitespace());
            if ferme || ouvre {
                if !cour.is_empty() {
                    job.append(&std::mem::take(&mut cour), 0.0, normal(gras));
                }
                penche.set(ouvre);
                i += 1;
                continue;
            }
        }
        cour.push(car[i]);
        i += 1;
    }
    if !cour.is_empty() {
        job.append(&cour, 0.0, normal(gras));
    }
    job
}

/// Une ligne de tableau (« | a | b | ») découpée en cases ; None si ce n'en est pas une.
fn cases(ligne: &str) -> Option<Vec<&str>> {
    let l = ligne.trim().strip_prefix('|')?;
    let l = l.strip_suffix('|').unwrap_or(l);
    Some(l.split('|').map(str::trim).collect())
}

/// Vrai pour la ligne « |---|:--:| » qui suit l'en-tête d'un tableau.
fn est_separation(cases: &[&str]) -> bool {
    !cases.is_empty() && cases.iter().all(|c| c.contains('-') && c.chars().all(|x| matches!(x, '-' | ':' | ' ')))
}

fn tableau(ui: &mut egui::Ui, numero: usize, tete: &[&str], rangs: &[Vec<&str>]) {
    let colonne = (ui.available_width() / tete.len().max(1) as f32).clamp(120.0, 360.0);
    egui::ScrollArea::horizontal().id_salt(("tableau", numero)).show(ui, |ui| {
        egui::Grid::new(("grille", numero)).striped(true).spacing([18.0, 6.0]).max_col_width(colonne).show(ui, |ui| {
            for c in tete {
                ui.add(egui::Label::new(en_ligne(c, 14.0, TEXTE, true)).wrap());
            }
            ui.end_row();
            for rang in rangs {
                for c in rang {
                    ui.add(egui::Label::new(en_ligne(c, 14.0, TEXTE, false)).wrap());
                }
                ui.end_row();
            }
        });
    });
    ui.add_space(4.0);
}

/// Le plus grand côté d'un aperçu d'image gardé en mémoire (points).
const APERCU_COTE_MAX: usize = 1024;

/// Lit une image PNG et la réduit pour l'aperçu. None si le fichier manque ou n'est pas lisible.
fn lire_apercu(chemin: &std::path::Path) -> Option<egui::ColorImage> {
    let mut decodeur = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(chemin).ok()?));
    decodeur.set_transformations(png::Transformations::normalize_to_color8());
    let mut lecteur = decodeur.read_info().ok()?;
    let mut tampon = vec![0u8; lecteur.output_buffer_size()];
    let info = lecteur.next_frame(&mut tampon).ok()?;
    let (largeur, hauteur) = (info.width as usize, info.height as usize);
    let canaux = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => return None,
    };
    if largeur == 0 || hauteur == 0 || tampon.len() < largeur * hauteur * canaux {
        return None;
    }
    // un point sur « pas » : l'aperçu n'a pas besoin de toute l'image
    let pas = largeur.max(hauteur).div_ceil(APERCU_COTE_MAX).max(1);
    let (l, h) = (largeur.div_ceil(pas), hauteur.div_ceil(pas));
    let mut rgba = Vec::with_capacity(l * h * 4);
    for y in (0..hauteur).step_by(pas) {
        for x in (0..largeur).step_by(pas) {
            let p = &tampon[(y * largeur + x) * canaux..][..canaux];
            rgba.extend_from_slice(&match canaux {
                4 => [p[0], p[1], p[2], p[3]],
                3 => [p[0], p[1], p[2], 255],
                2 => [p[0], p[0], p[0], p[1]],
                _ => [p[0], p[0], p[0], 255],
            });
        }
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([l, h], &rgba))
}

/// L'aperçu d'une image créée, prêt à dessiner. Le fichier n'est lu qu'une fois par ouverture de la fenêtre.
fn texture_image(ctx: &egui::Context, chemin: &std::path::Path) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("image-creee", chemin));
    if let Some(deja) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return deja;
    }
    let lue = lire_apercu(chemin).map(|image| ctx.load_texture(chemin.to_string_lossy(), image, egui::TextureOptions::LINEAR));
    ctx.data_mut(|d| d.insert_temp(id, lue.clone()));
    lue
}

/// L'affiche d'un film, au plus grande comme `place`, avec le triangle de lecture au milieu.
fn affiche_de_film(ui: &mut egui::Ui, affiche: &egui::TextureHandle, place: egui::Vec2) -> egui::Response {
    let taille = affiche.size_vec2();
    let echelle = (place.x / taille.x.max(1.0)).min(place.y / taille.y.max(1.0)).min(1.0);
    let image = egui::Image::from_texture(egui::load::SizedTexture::from_handle(affiche)).fit_to_exact_size(taille * echelle).sense(egui::Sense::click());
    let rep = ui.add(image).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t!("Lire la vidéo"));
    let c = rep.rect.center();
    let r = (rep.rect.width().min(rep.rect.height()) * 0.2).clamp(14.0, 27.0);
    ui.painter().circle_filled(c, r, Color32::from_black_alpha(if rep.hovered() { 200 } else { 140 }));
    let coins = [egui::vec2(-0.3, -0.48), egui::vec2(-0.3, 0.48), egui::vec2(0.52, 0.0)].map(|v| c + v * r).to_vec();
    ui.painter().add(egui::Shape::convex_polygon(coins, Color32::WHITE, egui::Stroke::NONE));
    rep
}

fn bloc_code(ui: &mut egui::Ui, code: &str) {
    let cadre = egui::Frame::new()
        .fill(Color32::from_rgb(22, 22, 21))
        .stroke(egui::Stroke::new(1.0, BORD))
        .corner_radius(6)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(code.trim_end()).monospace().color(Color32::from_rgb(200, 215, 235))).wrap());
        })
        .response
        .rect;
    // « copier », dans le coin du bloc
    let coin = egui::Rect::from_min_size(egui::pos2(cadre.right() - 58.0, cadre.top() + 3.0), egui::vec2(54.0, 18.0));
    if ui.put(coin, egui::Button::new(petit(t!("copier"), SOMBRE)).frame(false)).on_hover_text(t!("Copier ce bloc")).clicked() {
        ui.ctx().copy_text(code.trim_end().to_string());
    }
}

/// Markdown simple : titres, listes, citations, tableaux, traits, blocs de code.
fn markdown(ui: &mut egui::Ui, texte: &str) {
    let mut en_code = false;
    let mut code = String::new();
    let lignes: Vec<&str> = texte.lines().collect();
    let mut n = 0;
    while n < lignes.len() {
        let ligne = lignes[n];
        n += 1;
        let rognee = ligne.trim_start();
        if rognee.starts_with("```") {
            if en_code {
                bloc_code(ui, &code);
                code.clear();
            }
            en_code = !en_code;
            continue;
        }
        if en_code {
            code.push_str(&ligne.replace('\t', "    "));
            code.push('\n');
            continue;
        }
        if rognee.is_empty() {
            ui.add_space(4.0);
            continue;
        }
        let retrait = ((ligne.len() - rognee.len()) as f32 * 4.0).min(60.0);
        // un titre : des « # » suivis d'une espace (« #include » ou « #1 » n'en sont pas)
        let niveau = rognee.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&niveau) && rognee[niveau..].starts_with(' ') {
            let taille = match niveau {
                1 => 20.0,
                2 => 17.5,
                _ => 15.5,
            };
            ui.add_space(4.0);
            ui.add(egui::Label::new(en_ligne(rognee[niveau..].trim(), taille, TEXTE, true)).wrap());
            continue;
        }
        // un trait de séparation : « --- »
        let fin = rognee.trim_end();
        if fin.len() >= 3 && ['-', '*', '_'].iter().any(|m| fin.chars().all(|c| c == *m)) {
            ui.add_space(2.0);
            ui.separator();
            ui.add_space(2.0);
            continue;
        }
        // un tableau : une ligne d'en-tête, une ligne de tirets, puis les rangs
        if let (Some(tete), Some(suite)) = (cases(ligne), lignes.get(n).and_then(|l| cases(l))) {
            if est_separation(&suite) {
                n += 1;
                let mut rangs = Vec::new();
                while let Some(rang) = lignes.get(n).and_then(|l| cases(l)) {
                    rangs.push(rang);
                    n += 1;
                }
                tableau(ui, n, &tete, &rangs);
                continue;
            }
        }
        if let Some(c) = rognee.strip_prefix("> ") {
            ui.horizontal_top(|ui| {
                ui.add_space(retrait + 6.0);
                // dans une rangée, un texte ne passe à la ligne que si on le demande
                ui.add(egui::Label::new(en_ligne(c, 14.5, GRIS, false)).wrap());
            });
            continue;
        }
        let puce = rognee.strip_prefix("- ").or_else(|| rognee.strip_prefix("* ")).or_else(|| rognee.strip_prefix("+ "));
        let chiffres = rognee.chars().take_while(|c| c.is_ascii_digit()).count();
        let numero = (chiffres > 0 && chiffres <= 3 && rognee[chiffres..].starts_with(". ")).then(|| (&rognee[..chiffres + 1], &rognee[chiffres + 2..]));
        if puce.is_some() || numero.is_some() {
            let (marque, contenu) = match (puce, numero) {
                (Some(c), _) => ("•", c),
                (_, Some((n, c))) => (n, c),
                _ => unreachable!(),
            };
            ui.horizontal_top(|ui| {
                ui.add_space(retrait + 6.0);
                ui.label(RichText::new(marque).color(ACCENT));
                ui.add(egui::Label::new(en_ligne(contenu, 14.5, TEXTE, false)).wrap());
            });
            continue;
        }
        ui.add(egui::Label::new(en_ligne(ligne.trim_end(), 14.5, TEXTE, false)).wrap());
    }
    if en_code && !code.is_empty() {
        bloc_code(ui, &code);
    }
}

/// `entier` : les longues lignes passent à la ligne au lieu d'être coupées (demande d'accord : on doit tout voir).
fn diff(ui: &mut egui::Ui, lignes: &[LigneDiff], max: usize, entier: bool) {
    egui::Frame::new()
        .fill(Color32::from_rgb(22, 22, 21))
        .stroke(egui::Stroke::new(1.0, BORD))
        .corner_radius(6)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 1.0;
            for l in lignes.iter().take(max) {
                if l.signe == '~' {
                    ui.label(RichText::new("      ⋯").monospace().color(SOMBRE));
                    continue;
                }
                let (c, fond) = match l.signe {
                    '+' => (VERT, Some(Color32::from_rgb(28, 46, 32))),
                    '-' => (ROUGE, Some(Color32::from_rgb(54, 30, 30))),
                    _ => (GRIS, None),
                };
                let texte = format!("{:>4} {} {}", l.numero, l.signe, l.texte.replace('\t', "    "));
                let mut r = RichText::new(texte).monospace().color(c);
                if let Some(f) = fond {
                    r = r.background_color(f);
                }
                let ligne = egui::Label::new(r);
                ui.add(if entier { ligne.wrap() } else { ligne.truncate() });
            }
            if lignes.len() > max {
                ui.label(RichText::new(t!("      … {n} lignes de plus", n = lignes.len() - max)).monospace().color(SOMBRE));
            }
        });
}

fn etapes(ui: &mut egui::Ui, liste: &[Tache]) {
    for t in liste {
        let (case, c) = match t.etat.as_str() {
            "completed" => ("☑", GRIS),
            "in_progress" => ("◐", ACCENT),
            _ => ("☐", TEXTE),
        };
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(case).color(c));
            ui.add(egui::Label::new(RichText::new(&t.texte).color(c)).wrap());
        });
    }
}

// ------------------------------------------------------------------------------------------ la fenêtre

impl Fenetre {
    fn nouvelle(cc: &eframe::CreationContext<'_>, app: App, image: Option<PathBuf>, erreur_image: Arc<Mutex<Option<String>>>) -> Fenetre {
        polices(&cc.egui_ctx);
        style(&cc.egui_ctx);
        let mut f = Fenetre::vide(app, image, erreur_image);
        if f.app.cfg.navigateur {
            f.navigateur.brancher(&cc.egui_ctx);
            #[cfg(debug_assertions)]
            crate::navigateur::essai_reel(f.app.cfg.clone(), cc.egui_ctx.clone());
        }
        f
    }

    fn vide(mut app: App, image: Option<PathBuf>, erreur_image: Arc<Mutex<Option<String>>>) -> Fenetre {
        app.en_fenetre = true;
        Fenetre {
            app,
            texte: String::new(),
            image,
            dessins: 0,
            image_demandee: false,
            erreur_image,
            conversations: Vec::new(),
            dossiers: Vec::new(),
            listes_lues: None,
            choix_menu: 0,
            focus_voulu: true,
            dictee: crate::voix::Dictee::nouvelle(),
            avant_dictee: String::new(),
            hauteurs: Default::default(),
            maj: Default::default(),
            maj_cherchee: false,
            navigateur: Default::default(),
            studio: Default::default(),
            film_avant: false,
            catalogue: Default::default(),
            fenetre_modeles: false,
            cherche_modele: String::new(),
            seulement_adaptes: false,
            listes_recues: Default::default(),
            lecture_en_cours: Default::default(),
            nb_blocs: 0,
            dicte: String::new(),
            rappel: None,
            recherche: None,
            trouves: Vec::new(),
            trouve: 0,
            recherche_faite: (String::new(), 0),
            focus_recherche: false,
            aller_a: Default::default(),
            fermeture: 0,
            occupe_avant: false,
            accord_avant: false,
            taille: None,
        }
    }

    /// Les listes de gauche. Le disque est lu par un fil à part : relire des dizaines de conversations pendant un
    /// dessin faisait saccader la fenêtre toutes les trois secondes.
    fn relire_listes(&mut self) {
        use std::sync::atomic::Ordering;
        if let Some((dossier, conversations, dossiers)) = self.listes_recues.lock().unwrap().take() {
            if dossier == self.app.cfg.cwd {
                self.conversations = conversations;
                self.dossiers = dossiers;
            } else {
                self.listes_lues = None;
            }
        }
        if self.listes_lues.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) || self.lecture_en_cours.swap(true, Ordering::Relaxed) {
            return;
        }
        self.listes_lues = Some(Instant::now());
        let (cwd, recues, en_cours) = (self.app.cfg.cwd.clone(), self.listes_recues.clone(), self.lecture_en_cours.clone());
        let lire = move || {
            let conversations: Vec<session::Resume> = session::lister(&cwd).into_iter().take(40).collect();
            let ici = tools::cle(&cwd);
            let dossiers: Vec<PathBuf> = session::dossiers_connus().into_iter().filter(|d| tools::cle(d) != ici).take(12).collect();
            *recues.lock().unwrap() = Some((cwd, conversations, dossiers));
            en_cours.store(false, Ordering::Relaxed);
        };
        std::thread::spawn(lire);
    }

    /// Les blocs où se trouve le texte cherché (recalculés seulement quand la recherche ou la conversation change).
    fn chercher(&mut self) {
        let Some(voulu) = self.recherche.clone() else { return };
        let etat = (voulu.to_lowercase(), self.app.blocs.len());
        if etat == self.recherche_faite {
            return;
        }
        self.trouves = if etat.0.trim().is_empty() {
            Vec::new()
        } else {
            self.app.blocs.iter().enumerate().filter(|(_, e)| texte_du_bloc(&e.bloc).to_lowercase().contains(&etat.0)).map(|(i, _)| i).collect()
        };
        let nouvelle = etat.0 != self.recherche_faite.0;
        self.recherche_faite = etat;
        if nouvelle {
            // on part de la fin : ce qu'on cherche est le plus souvent récent
            self.trouve = self.trouves.len().saturating_sub(1);
            self.aller_a.set(self.trouves.last().copied());
        }
        self.trouve = self.trouve.min(self.trouves.len().saturating_sub(1));
    }

    /// Passe au résultat suivant (ou précédent) de la recherche.
    fn resultat_suivant(&mut self, pas: isize) {
        let n = self.trouves.len() as isize;
        if n > 0 {
            self.trouve = ((self.trouve as isize + pas).rem_euclid(n)) as usize;
            self.aller_a.set(self.trouves.get(self.trouve).copied());
        }
    }

    /// Retient la taille de la fenêtre pour la prochaine ouverture.
    fn retenir_taille(&self) {
        if let (Some([l, h]), None) = (self.taille, &self.image) {
            let _ = std::fs::write(fichier_taille(), serde_json::json!({"largeur": l, "hauteur": h}).to_string());
        }
    }

    fn menu(&self) -> Vec<(&'static str, &'static str)> {
        let t = self.texte.trim_start();
        if !t.starts_with('/') || t.contains(char::is_whitespace) {
            return Vec::new();
        }
        let t = t.to_lowercase();
        COMMANDES.iter().filter(|(c, _)| c.starts_with(&t)).copied().collect()
    }

    fn etat_moteur(&self) -> (String, Color32, Option<String>) {
        let app = &self.app;
        if app.carte_prise && !app.pret() {
            return (t!("en pause pendant la vidéo").to_string(), JAUNE, None);
        }
        if app.pret() {
            return (if app.moteur.is_some() { t!("prêt · lancé par Atelier").to_string() } else { t!("prêt").to_string() }, VERT, None);
        }
        match &app.etat_moteur {
            EtatMoteur::Preparation => (t!("recherche du moteur…").to_string(), JAUNE, None),
            EtatMoteur::Demarrage { depuis, ligne } => {
                let l = ligne.trim().trim_start_matches("[strata]").trim();
                let l = if l.is_empty() { t!("Le chargement prend une à trois minutes ; l'ordinateur peut ralentir.") } else { l };
                (t!("le modèle se charge… {duree}", duree = duree(depuis)), JAUNE, Some(l.to_string()))
            }
            EtatMoteur::Attente { depuis } => (t!("un moteur déjà lancé se charge… {duree}", duree = duree(depuis)), JAUNE, None),
            EtatMoteur::Bloque(t) => (t!("non lancé : carte graphique prise").to_string(), ROUGE, Some(t.clone())),
            EtatMoteur::Impossible(t) => (t!("le moteur n'a pas démarré").to_string(), ROUGE, Some(t.clone())),
            EtatMoteur::Rien => match (&app.sante, app.sante_connue) {
                (Some(_), _) => (t!("le modèle se charge…").to_string(), JAUNE, None),
                (None, true) => (t!("arrêté").to_string(), ROUGE, None),
                (None, false) => (t!("vérification…").to_string(), GRIS, None),
            },
        }
    }

    // -------------------------------------------------------------------------------------- à gauche

    fn panneau_gauche(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("◆").color(ACCENT).size(16.0));
            ui.label(en_ligne("Atelier", 16.0, TEXTE, true));
            ui.label(petit(VERSION, SOMBRE));
        });
        {
            use crate::maj::Etat;
            let etat = self.maj.lock().unwrap().clone();
            let (texte, couleur, actif) = match &etat {
                Etat::Repos => (t!("⟳  Mise à jour").to_string(), GRIS, true),
                Etat::Recherche => (t!("Recherche d'une mise à jour…").to_string(), GRIS, false),
                Etat::AJour => (t!("✓  Atelier est à jour").to_string(), GRIS, true),
                Etat::Disponible(v) => {
                    // une version plus récente attend : le bouton clignote
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                    let allume = (ui.input(|i| i.time) * 1.6) as i64 % 2 == 0;
                    (t!("⬇  Installer la version {v}", v = v), if allume { ACCENT } else { SOMBRE }, true)
                }
                Etat::Telechargement(v) => (t!("Téléchargement de la {v}…", v = v), GRIS, false),
                Etat::Installee(v) => (t!("✓  Version {v} installée", v = v), ACCENT, false),
                Etat::Erreur(_) => (t!("✗  Mise à jour : réessayer").to_string(), ROUGE, true),
            };
            let aide = match &etat {
                Etat::Installee(_) => t!("Fermez puis rouvrez Atelier pour l'utiliser. L'ancienne version est gardée à côté du programme (atelier.exe.ancien).").to_string(),
                Etat::Erreur(e) => e.clone(),
                Etat::Disponible(_) => t!("Télécharge la nouvelle version depuis GitHub, vérifie son empreinte et remplace le programme. L'ancienne version est gardée à côté.").to_string(),
                _ => t!("Cherche sur GitHub s'il existe une version plus récente d'Atelier. Rien n'est installé sans un second clic.").to_string(),
            };
            let rep = ui.add_enabled(actif, egui::Button::new(petit(texte, couleur)).frame(false)).on_hover_text(&aide).on_disabled_hover_text(&aide);
            if rep.clicked() {
                actions.push(Action::MiseAJour);
            }
            if let Etat::Installee(_) = &etat {
                ui.add(egui::Label::new(petit(t!("Fermez puis rouvrez Atelier pour l'utiliser."), GRIS)).wrap());
            }
        }
        {
            // l'installation d'un modèle : son avancement, ou son dernier message
            let (ligne, arretable, erreur) = {
                let s = self.catalogue.lock().unwrap();
                (s.ligne.clone(), s.travail.is_some() && !s.maj_strata, s.erreur)
            };
            if !ligne.is_empty() {
                ui.add(egui::Label::new(petit(&ligne, if erreur { ROUGE } else { GRIS })).wrap());
                if arretable && ui.add(egui::Button::new(petit(t!("✕  Arrêter le téléchargement"), GRIS)).frame(false)).clicked() {
                    actions.push(Action::ArreterInstallation);
                }
            }
        }
        ui.add_space(6.0);
        if ui.add_sized([ui.available_width(), 30.0], egui::Button::new(t!("+  Nouvelle conversation"))).clicked() {
            actions.push(Action::Commande("/nouveau".to_string()));
        }
        {
            // la page « Vidéo », à part des conversations ; le bouton dit aussi où en est le film, ou l'installation
            let (texte, couleur) = self.studio.titre();
            let bouton = egui::Button::new(RichText::new(texte).color(couleur)).selected(self.studio.ouvert).stroke(egui::Stroke::NONE);
            if ui.add_sized([ui.available_width(), 30.0], bouton).on_hover_text(t!("Fait un petit film à partir d'une image, sans modèle de texte.")).clicked() {
                actions.push(Action::Video);
            }
        }
        let ouverte = self.app.ouverte.lock().unwrap().clone();
        // un programme extérieur (LM Studio...) n'est pas lancé par Atelier : pas de coche
        let coche = self.app.cfg.externe.is_none();
        let bas = if coche { 122.0 } else { 96.0 };
        egui::ScrollArea::vertical().id_salt("conversations").auto_shrink([false, false]).max_height((ui.available_height() - bas).max(80.0)).show(ui, |ui| {
            titre_section(ui, &nom_court(&self.app.cfg.cwd));
            if self.conversations.is_empty() {
                ui.label(petit(t!("Aucune conversation enregistrée dans ce dossier."), SOMBRE));
            }
            for r in &self.conversations {
                let actif = r.fichier == ouverte;
                let titre = if r.titre.is_empty() { t!("(sans titre)") } else { r.titre.as_str() };
                let rep = rangee(ui, actif, RichText::new(titre).size(13.5)).on_hover_text(t!(
                    "{age} · {n} messages · clic droit pour la supprimer",
                    age = session::age(r.quand),
                    n = r.messages
                ));
                if rep.clicked() && !actif {
                    actions.push(Action::Reprendre(r.fichier.clone()));
                }
                rep.context_menu(|ui| {
                    if ui.button(t!("Mettre à la corbeille")).clicked() {
                        actions.push(Action::Supprimer(r.fichier.clone()));
                        ui.close_menu();
                    }
                });
            }
            if !self.dossiers.is_empty() {
                titre_section(ui, t!("Autres dossiers"));
                for d in &self.dossiers {
                    let rep = rangee(ui, false, RichText::new(format!("📁  {}", nom_court(d))).size(13.5).color(GRIS))
                        .on_hover_text(d.display().to_string());
                    if rep.clicked() {
                        actions.push(Action::Commande(format!("/dossier {}", d.display())));
                    }
                }
            }
        });
        // tout en bas : le moteur
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(8.0);
            if coche {
                let mut auto = self.app.cfg.moteur_auto;
                // sans bord, la case vide ne se verrait pas sur ce fond
                ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, SOMBRE);
                let rep = ui.checkbox(&mut auto, petit(t!("Lancer le moteur à l'ouverture"), GRIS));
                ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
                if rep.on_hover_text(t!("Coché : le modèle se charge dès qu'Atelier s'ouvre. Décoché : rien ne se charge tant que vous ne cliquez pas sur « Lancer le moteur ».")).changed() {
                    actions.push(Action::MoteurAuto(auto));
                }
            }
            let (etat, couleur, _) = self.etat_moteur();
            ui.horizontal(|ui| {
                if self.app.pret() || self.app.en_demarrage() {
                    if self.app.moteur.is_some() && ui.small_button(t!("Arrêter le moteur")).clicked() {
                        actions.push(Action::Commande("/arreter".to_string()));
                    }
                } else if !self.app.carte_prise && ui.small_button(t!("Lancer le moteur")).clicked() {
                    actions.push(Action::Commande("/demarrer".to_string()));
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("●").color(couleur).size(11.0));
                ui.add(egui::Label::new(petit(etat, GRIS)).truncate());
            });
            ui.label(petit(t!("{modele} · moteur", modele = self.app.cfg.nom_affiche), TEXTE));
            ui.separator();
        });
    }

    // -------------------------------------------------------------------------------------- à droite

    fn panneau_droit(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let app = &self.app;
        egui::ScrollArea::vertical().id_salt("infos").auto_shrink([false, false]).show(ui, |ui| {
            titre_section(ui, t!("Environnement"));
            ui.label(RichText::new(t!("💻  Cet ordinateur")).size(13.5));
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new(format!("📁  {}", nom_court(&app.cfg.cwd))).size(13.5)).truncate()).on_hover_text(app.cfg.cwd.display().to_string());
            });
            ui.label(petit(app.cfg.cwd.display().to_string(), SOMBRE));
            if ui.small_button(t!("Changer de dossier…")).clicked() {
                actions.push(Action::ChoisirDossier);
            }
            let memoire = crate::agent::fichiers_memoire(&app.cfg);
            if !memoire.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(t!("📄  Consignes lues au début")).size(13.5));
                for f in &memoire {
                    ui.add(egui::Label::new(petit(format!("    {}", nom_court(f)), GRIS)).truncate()).on_hover_text(f.display().to_string());
                }
            }

            titre_section(ui, t!("Moteur"));
            let (etat, couleur, detail) = self.etat_moteur();
            ui.horizontal(|ui| {
                ui.label(RichText::new("●").color(couleur).size(11.0));
                ui.add(egui::Label::new(RichText::new(etat).size(13.5)).wrap());
            });
            if let Some(d) = detail {
                ui.add(egui::Label::new(petit(d, GRIS)).wrap());
            }
            ui.label(petit(app.cfg.base_url.trim_start_matches("http://"), SOMBRE));

            titre_section(ui, t!("Mémoire du modèle"));
            let max = app.cfg.max_context.max(1);
            let seuil = seuil_compactage(&app.cfg);
            let utilise = app.usage.map(|u| u.prompt + u.reponse).unwrap_or(0);
            ui.horizontal(|ui| {
                ui.label(en_ligne(&t!("{n} % utilisé", n = utilise * 100 / max), 13.5, TEXTE, true));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(petit(format!("{} / {}", milliers(utilise), milliers(max)), GRIS));
                });
            });
            let (zone, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.0), egui::Sense::hover());
            ui.painter().rect_filled(zone, 2, BORD);
            let mut pleine = zone;
            pleine.set_width(zone.width() * (utilise as f32 / max as f32).clamp(0.0, 1.0));
            ui.painter().rect_filled(pleine, 2, if utilise >= seuil { JAUNE } else { ACCENT });
            // le trait du résumé automatique
            let x = zone.left() + zone.width() * (seuil as f32 / max as f32).clamp(0.0, 1.0);
            ui.painter().vline(x, zone.top() - 2.0..=zone.bottom() + 2.0, egui::Stroke::new(1.0, GRIS));
            ui.add_space(2.0);
            let ligne = |ui: &mut egui::Ui, nom: &str, valeur: String| {
                ui.horizontal(|ui| {
                    ui.label(petit(nom, GRIS));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(petit(valeur, TEXTE));
                    });
                });
            };
            ligne(ui, t!("Résumé automatique à"), format!("{} ({} %)", milliers(seuil), seuil * 100 / max));
            if let Some(u) = app.usage {
                ligne(ui, t!("Lu au dernier envoi"), milliers(u.prompt));
                ligne(ui, t!("  dont déjà en mémoire"), milliers(u.en_cache));
                ligne(ui, t!("Écrit"), milliers(u.reponse));
                ligne(ui, t!("  dont réflexion"), milliers(u.reflexion));
            }
            if let Some(v) = app.vitesse {
                ligne(ui, t!("Vitesse"), t!("{v} jetons/s", v = format!("{v:.0}")));
            }
            if utilise > 0 && !app.occupe && ui.small_button(t!("Résumer maintenant")).clicked() {
                actions.push(Action::Commande("/compacter".to_string()));
            }

            // les étapes du travail en cours (la dernière liste tenue par le modèle)
            let derniere = app.blocs.iter().rev().find_map(|e| match &e.bloc {
                Bloc::Outil { vue: Vue::Taches(t), .. } if !t.is_empty() => Some(t),
                _ => None,
            });
            if let Some(t) = derniere {
                titre_section(ui, t!("Étapes"));
                etapes(ui, t);
            }

            // les fichiers écrits pendant la conversation
            let mut fichiers: Vec<(String, usize, usize)> = Vec::new();
            for e in &app.blocs {
                if let Bloc::Outil { resume, vue: Vue::Diff { ajouts, retraits, .. }, .. } = &e.bloc {
                    let chemin = resume.split_once('(').map(|(_, r)| r.trim_end_matches(')').to_string()).unwrap_or_else(|| resume.clone());
                    match fichiers.iter_mut().find(|f| f.0 == chemin) {
                        Some(f) => {
                            f.1 += ajouts;
                            f.2 += retraits;
                        }
                        None => fichiers.push((chemin, *ajouts, *retraits)),
                    }
                }
            }
            if !fichiers.is_empty() {
                titre_section(ui, t!("Fichiers modifiés"));
                for (chemin, plus, moins) in &fichiers {
                    ui.horizontal(|ui| {
                        let nom = chemin.rsplit(['/', '\\']).next().unwrap_or(chemin);
                        if ui.add(egui::Label::new(RichText::new(format!("📄  {nom}")).size(13.5)).truncate().sense(egui::Sense::click())).on_hover_text(t!("{chemin}\nCliquer pour le montrer dans l'explorateur", chemin = chemin)).clicked() {
                            actions.push(Action::Montrer(chemin.clone()));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(petit(format!("−{moins}"), ROUGE));
                            ui.label(petit(format!("+{plus}"), VERT));
                        });
                    });
                }
            }
            ui.add_space(12.0);
        });
    }

    // -------------------------------------------------------------------------------------- au centre

    fn accueil(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.add_space((ui.available_height() * 0.18).max(20.0));
        if self.app.sante.is_none() && crate::config::aucun_modele(&self.app.cfg) {
            // rien ne peut répondre : le premier geste utile est de choisir un modèle, pas d'écrire
            ui.label(en_ligne(t!("Il manque un modèle"), 24.0, TEXTE, true));
            ui.add_space(2.0);
            ui.label(RichText::new(t!("Atelier fait travailler un modèle d'IA sur votre ordinateur, et aucun n'est encore branché. Choisissez-en un dans la liste : Atelier dit lesquels conviennent à votre PC, puis le télécharge et le prépare.")).color(GRIS));
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add(egui::Button::new(RichText::new(t!("Choisir un modèle à télécharger")).color(Color32::from_rgb(16, 30, 26)).size(15.0)).fill(ACCENT).corner_radius(8).min_size(egui::vec2(0.0, 34.0))).clicked() {
                    actions.push(Action::Catalogue);
                }
                if ui.add(egui::Button::new(t!("J'utilise LM Studio ou Ollama")).corner_radius(8).min_size(egui::vec2(0.0, 34.0))).clicked() {
                    actions.push(Action::Commande("/externe".to_string()));
                }
            });
            return;
        }
        ui.label(en_ligne(t!("Que voulez-vous faire ?"), 24.0, TEXTE, true));
        ui.add_space(2.0);
        ui.label(RichText::new(t!("Écrivez votre demande en français, en bas. L'assistant lit, modifie et fait tourner les fichiers du dossier, et vous demande votre accord avant de changer quoi que ce soit.")).color(GRIS));
        ui.add_space(12.0);
        for ex in [
            t!("Explique-moi ce que fait ce projet"),
            t!("Trouve pourquoi le programme plante au démarrage et corrige-le"),
            t!("Ajoute un bouton « Exporter » et vérifie que tout se construit"),
        ] {
            if ui.add(egui::Button::new(RichText::new(format!("›  {ex}")).color(TEXTE)).fill(CARTE).corner_radius(8).min_size(egui::vec2(0.0, 30.0))).clicked() {
                actions.push(Action::Exemple(ex.to_string()));
            }
        }
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(petit(t!("Dossier de travail : {dossier}", dossier = self.app.cfg.cwd.display()), GRIS));
            if ui.small_button(t!("Choisir un autre dossier…")).clicked() {
                actions.push(Action::ChoisirDossier);
            }
        });
    }

    /// `rang` : le numéro du message de la personne (pour « revenir ici »).
    fn bloc(&self, ui: &mut egui::Ui, numero: usize, bloc: &Bloc, rang: usize, actions: &mut Vec<Action>) {
        match bloc {
            Bloc::Personne(t) => {
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    egui::Frame::new().fill(CARTE).corner_radius(12).inner_margin(egui::Margin::symmetric(14, 9)).show(ui, |ui| {
                        ui.set_max_width(ui.available_width() * 0.8);
                        ui.add(egui::Label::new(RichText::new(t).color(TEXTE)).wrap());
                    });
                });
                // rembobiner : la conversation revient juste avant ce message, qui retourne dans la zone de saisie
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    let bouton = egui::Button::new(petit(t!("↶ revenir ici"), SOMBRE)).frame(false);
                    let rep = ui
                        .add_enabled(!self.app.occupe, bouton)
                        .on_hover_text(t!("Efface ce message et tout ce qui suit, et le remet dans la zone de saisie pour le modifier ou le renvoyer. La version complète reste dans la liste des conversations."));
                    if rep.clicked() {
                        actions.push(Action::Commande(format!("/rembobiner {rang}")));
                    }
                });
                ui.add_space(4.0);
            }
            Bloc::Texte(t) => {
                markdown(ui, t.trim_end());
                // une vraie réponse (pas une phrase entre deux actions) se copie d'un clic
                if t.len() > 200 && ui.add(egui::Button::new(petit(t!("copier"), SOMBRE)).frame(false)).on_hover_text(t!("Copier cette réponse")).clicked() {
                    ui.ctx().copy_text(t.trim_end().to_string());
                }
            }
            Bloc::Reflexion { texte, debut, secondes } => {
                let titre = match secondes {
                    Some(s) => t!("A réfléchi {s} s", s = s),
                    None => t!("Réfléchit… {s} s", s = debut.elapsed().as_secs()),
                };
                egui::CollapsingHeader::new(RichText::new(titre).color(VIOLET).size(13.5).italics())
                    // (« /reflexion » change l'identifiant : les blocs déjà affichés s'ouvrent ou se referment aussi)
                    .id_salt(("reflexion", numero, self.app.montrer_reflexion))
                    .default_open(self.app.montrer_reflexion)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(texte.trim()).color(GRIS).size(13.5).italics()).wrap());
                    });
            }
            Bloc::Outil { resume, etat, apercu, vue, .. } => {
                let (puce, c) = match etat {
                    EtatOutil::EnCours => ("◇", JAUNE),
                    EtatOutil::Ok => ("◆", ACCENT),
                    EtatOutil::Echec => ("◆", ROUGE),
                };
                let ligne = |ui: &mut egui::Ui| {
                    ui.label(RichText::new(puce).color(c).size(12.0));
                    // la ligne est coupée à la largeur : le texte entier se lit en posant la souris dessus
                    ui.add(egui::Label::new(RichText::new(resume).color(GRIS).size(13.5)).truncate()).on_hover_text(resume.as_str());
                };
                match vue {
                    Vue::Diff { lignes, ajouts, retraits } => {
                        let titre = format!("{puce}  {resume}    +{ajouts} −{retraits}");
                        egui::CollapsingHeader::new(RichText::new(titre).color(GRIS).size(13.5)).id_salt(("diff", numero)).default_open(lignes.len() <= 14).show(ui, |ui| diff(ui, lignes, 60, false));
                    }
                    Vue::Taches(t) => {
                        ui.horizontal(ligne);
                        ui.indent(("etapes", numero), |ui| etapes(ui, t));
                    }
                    Vue::Image(chemin) => {
                        ui.horizontal(ligne);
                        if let Some(texture) = texture_image(ui.ctx(), chemin) {
                            let taille = texture.size_vec2();
                            let largeur = taille.x.min((ui.available_width() - 18.0).clamp(80.0, 460.0));
                            ui.horizontal(|ui| {
                                ui.add_space(18.0);
                                ui.add(egui::Image::from_texture(egui::load::SizedTexture::from_handle(&texture)).fit_to_exact_size(egui::vec2(largeur, largeur * taille.y / taille.x.max(1.0))));
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            if self.app.cfg.cree_des_images() && ui.small_button(t!("En faire une vidéo")).on_hover_text(t!("Ouvre la page « Vidéo » avec cette image.")).clicked() {
                                actions.push(Action::Animer(chemin.clone()));
                            }
                            if !apercu.is_empty() {
                                ui.add(egui::Label::new(petit(apercu, SOMBRE)).truncate());
                            }
                        });
                    }
                    Vue::Video { fichier, affiche } => {
                        ui.horizontal(ligne);
                        if let Some(texture) = affiche.as_ref().and_then(|a| texture_image(ui.ctx(), a)) {
                            ui.horizontal(|ui| {
                                ui.add_space(18.0);
                                let place = egui::vec2(ui.available_width().clamp(80.0, 460.0), 420.0);
                                if affiche_de_film(ui, &texture, place).clicked() {
                                    actions.push(Action::LireVideo(fichier.clone()));
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            if ui.small_button(t!("Lire la vidéo")).clicked() {
                                actions.push(Action::LireVideo(fichier.clone()));
                            }
                            if ui.small_button(t!("Ouvrir le dossier")).clicked() {
                                actions.push(Action::Montrer(fichier.display().to_string()));
                            }
                            ui.add(egui::Label::new(petit(apercu, SOMBRE)).truncate());
                        });
                    }
                    Vue::Rien => {
                        ui.horizontal(|ui| {
                            ligne(ui);
                        });
                        if !apercu.is_empty() {
                            ui.horizontal(|ui| {
                                ui.add_space(18.0);
                                // une erreur se lit en entier ; un résultat normal tient sur une ligne
                                let echec = *etat == EtatOutil::Echec;
                                let texte = egui::Label::new(petit(apercu, if echec { ROUGE } else { SOMBRE }));
                                ui.add(if echec { texte.wrap() } else { texte.truncate() }).on_hover_text(apercu.as_str());
                            });
                        }
                    }
                }
            }
            Bloc::Info(t) => {
                ui.add(egui::Label::new(RichText::new(t).color(GRIS).size(13.5)).wrap());
            }
            Bloc::Erreur(t) => {
                egui::Frame::new().fill(Color32::from_rgb(52, 30, 30)).corner_radius(8).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::Label::new(RichText::new(format!("✗  {t}")).color(ROUGE)).wrap());
                });
            }
        }
    }

    /// Dessine la conversation ; renvoie sa hauteur totale et l'endroit où l'on en est.
    fn discussion(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) -> (f32, f32) {
        let dispo = ui.available_width();
        let largeur = dispo.min(LARGEUR_DISCUSSION) - 32.0;
        let marge = ((dispo - largeur) / 2.0).max(8.0);
        let zone = egui::ScrollArea::vertical().id_salt("discussion").auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.add_space(marge);
                ui.vertical(|ui| {
                    ui.set_width(largeur);
                    if self.app.blocs.is_empty() {
                        self.accueil(ui, actions);
                    } else {
                        ui.add_space(10.0);
                        let mut rang = 0;
                        let cible = self.aller_a.take();
                        let surligne = self.recherche.as_ref().and_then(|_| self.trouves.get(self.trouve)).copied();
                        for (i, e) in self.app.blocs.iter().enumerate() {
                            if matches!(e.bloc, Bloc::Personne(_)) {
                                rang += 1;
                            }
                            let cle = empreinte(&e.bloc, largeur);
                            let connue = self.hauteurs.borrow().get(i).filter(|(c, _)| *c == cle).map(|(_, h)| *h);
                            if let Some(h) = connue {
                                let haut = ui.cursor().top();
                                let vue = ui.clip_rect().expand(400.0);
                                if cible != Some(i) && (haut + h < vue.top() || haut > vue.bottom()) {
                                    ui.allocate_space(egui::vec2(largeur, h));
                                    continue;
                                }
                            }
                            let place = ui.push_id(i, |ui| self.bloc(ui, i, &e.bloc, rang, actions)).response.rect;
                            if cible == Some(i) {
                                ui.scroll_to_rect(place, Some(egui::Align::Center));
                            }
                            if surligne == Some(i) {
                                ui.painter().rect_stroke(place.expand(4.0), 6, egui::Stroke::new(1.0, JAUNE), egui::StrokeKind::Outside);
                            }
                            let h = place.height();
                            let mut hauteurs = self.hauteurs.borrow_mut();
                            let n = hauteurs.len().max(i + 1);
                            hauteurs.resize(n, (0, 0.0));
                            hauteurs[i] = (cle, h);
                        }
                        ui.add_space(16.0);
                    }
                });
            });
        });
        (zone.content_size.y, zone.state.offset.y)
    }

    fn accord(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(a) = &self.app.accord else { return };
        egui::Frame::new().fill(CARTE).stroke(egui::Stroke::new(1.0, JAUNE)).corner_radius(10).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(petit(t!("Votre accord est demandé"), JAUNE));
            ui.label(en_ligne(&a.demande.resume, 14.5, TEXTE, true));
            match &a.demande.vue {
                Vue::Diff { lignes, ajouts, retraits } => {
                    ui.label(petit(format!("{}    +{ajouts} −{retraits}", a.demande.detail), GRIS));
                    let haut = haut_accord(ui, 0.45, 220.0);
                    egui::ScrollArea::vertical().id_salt("accord-diff").max_height(haut).show(ui, |ui| diff(ui, lignes, 5000, true));
                }
                _ => {
                    let (commande, explication) = (a.demande.detail.as_str(), a.demande.explication.as_str());
                    let lignes = commande.lines().count();
                    if lignes > 5 {
                        ui.label(petit(t!("{n} lignes : faites défiler pour tout lire", n = lignes), JAUNE));
                    }
                    let haut = haut_accord(ui, 0.4, 160.0);
                    egui::ScrollArea::vertical().id_salt("accord-detail").max_height(haut).show(ui, |ui| bloc_code(ui, commande));
                    if !explication.is_empty() {
                        ui.add(egui::Label::new(petit(explication, GRIS)).wrap());
                    }
                }
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add(egui::Button::new(RichText::new(t!("Oui")).color(Color32::from_rgb(16, 30, 26))).fill(ACCENT)).clicked() {
                    actions.push(Action::Accord(Decision::Oui));
                }
                if let Some(t) = &a.demande.toujours {
                    if ui.button(t).clicked() {
                        actions.push(Action::Accord(Decision::OuiToujours));
                    }
                }
                if ui.button(t!("Non, et dire quoi faire à la place")).clicked() {
                    actions.push(Action::Accord(Decision::Non));
                }
            });
        });
        ui.add_space(6.0);
    }

    fn bas(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let dispo = ui.available_width();
        let largeur = dispo.min(LARGEUR_DISCUSSION) - 32.0;
        let marge = ((dispo - largeur) / 2.0).max(8.0);
        let menu = self.menu();
        ui.horizontal_top(|ui| {
            ui.add_space(marge);
            ui.vertical(|ui| {
                ui.set_width(largeur);
                ui.add_space(4.0);
                // ce que fait l'assistant en ce moment
                if self.app.occupe {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0).color(ACCENT));
                        ui.add(egui::Label::new(RichText::new(&self.app.activite).size(13.5)).truncate());
                        ui.label(petit(t!("{s} s", s = self.app.debut_tour.elapsed().as_secs()), GRIS));
                        if let Some(v) = self.app.vitesse {
                            ui.label(petit(format!("· {}", t!("{v} jetons/s", v = format!("{v:.0}"))), GRIS));
                        }
                    });
                }
                for t in self.app.file.iter().take(3) {
                    ui.add(egui::Label::new(petit(t!("↳ à suivre : {texte}", texte = t.replace('\n', " ")), SOMBRE)).truncate());
                }
                self.accord(ui, actions);

                // les commandes « / » qui correspondent à ce qui est tapé
                if !menu.is_empty() && self.app.accord.is_none() {
                    let choisi = self.choix_menu.min(menu.len() - 1);
                    carte().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (i, (c, d)) in menu.iter().enumerate().take(9) {
                            let d = crate::langue::tr(*d);
                            let rep = rangee(ui, i == choisi, en_ligne(&format!("`{c}`   {d}"), 13.5, if i == choisi { TEXTE } else { GRIS }, false));
                            if rep.clicked() {
                                actions.push(Action::Completer((*c).to_string()));
                            }
                        }
                    });
                }

                // la dictée en cours
                match self.dictee.etat {
                    crate::voix::Etat::Enregistre(debut) => {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                            let battement = (debut.elapsed().as_millis() / 500) % 2 == 0;
                            ui.painter().circle_filled(r.center(), if battement { 5.5 } else { 4.0 }, ROUGE);
                            ui.label(RichText::new(t!("Je vous écoute… {s} s", s = debut.elapsed().as_secs())).size(13.5).color(TEXTE));
                            ui.label(petit(t!("micro ou F2 pour finir · Échap pour annuler"), GRIS));
                        });
                    }
                    crate::voix::Etat::Reconnait(debut) => {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0).color(JAUNE));
                            ui.label(RichText::new(t!("Reconnaissance de la voix… {s} s", s = debut.elapsed().as_secs())).size(13.5).color(TEXTE));
                        });
                    }
                    crate::voix::Etat::Pret => {}
                }

                // la zone de saisie
                egui::Frame::new().fill(CARTE).stroke(egui::Stroke::new(1.0, BORD)).corner_radius(12).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new("+").size(18.0).color(GRIS)).frame(false)).on_hover_text(t!("Joindre des fichiers (on peut aussi les déposer dans la fenêtre)")).clicked() {
                            actions.push(Action::JoindreImage);
                        }
                        let bulle = match self.dictee.etat {
                            crate::voix::Etat::Pret => t!("Dicter (F2) : parlez, puis cliquez à nouveau"),
                            crate::voix::Etat::Enregistre(_) => t!("Finir la dictée (F2) · Échap pour l'annuler"),
                            crate::voix::Etat::Reconnait(_) => t!("Reconnaissance de la voix…"),
                        };
                        if bouton_micro(ui, &self.dictee.etat).on_hover_text(bulle).clicked() {
                            actions.push(Action::Dictee);
                        }
                        let invite = if self.app.accord.is_some() {
                            t!("Répondez d'abord à la demande d'accord ci-dessus")
                        } else if self.app.occupe {
                            t!("Écrivez au modèle : il lira votre message à la prochaine étape")
                        } else if self.app.reprise.is_some() {
                            t!("Tapez le numéro de la conversation à reprendre")
                        } else {
                            t!("Tapez / pour les commandes.")
                        };
                        // un nom fixe : sans lui, le curseur s'en va dès qu'une ligne apparaît ou disparaît au-dessus
                        let champ = egui::TextEdit::multiline(&mut self.texte)
                            .id(egui::Id::new("saisie-du-message"))
                            .hint_text(RichText::new(invite).color(SOMBRE))
                            .desired_rows(1)
                            .desired_width((ui.available_width() - 44.0).max(80.0))
                            .frame(false)
                            .return_key(Some(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter)));
                        // un long texte défile dans sa zone : il ne doit jamais recouvrir la conversation ni les boutons
                        let haut_max = (ui.ctx().screen_rect().height() * 0.35).max(60.0);
                        let rep = ui
                            .vertical(|ui| egui::ScrollArea::vertical().id_salt("saisie").max_height(haut_max).min_scrolled_height(haut_max).show(ui, |ui| ui.add(champ)).inner)
                            .inner;
                        if self.focus_voulu {
                            rep.request_focus();
                            self.focus_voulu = false;
                        }
                        if rep.has_focus() {
                            let (entree, haut, bas, tab) = ui.input(|i| {
                                (
                                    i.key_pressed(egui::Key::Enter) && !i.modifiers.shift && !i.modifiers.alt,
                                    i.key_pressed(egui::Key::ArrowUp),
                                    i.key_pressed(egui::Key::ArrowDown),
                                    i.key_pressed(egui::Key::Tab),
                                )
                            });
                            if !menu.is_empty() {
                                let n = menu.len().min(9);
                                let choisi = self.choix_menu.min(n - 1);
                                if haut {
                                    self.choix_menu = if choisi == 0 { n - 1 } else { choisi - 1 };
                                }
                                if bas {
                                    self.choix_menu = (choisi + 1) % n;
                                }
                                if tab {
                                    actions.push(Action::Completer(menu[choisi].0.to_string()));
                                }
                                if entree {
                                    self.texte = menu[choisi].0.to_string();
                                }
                            } else if haut || bas {
                                // zone vide (ou message tout juste rappelé) : les flèches parcourent les messages déjà envoyés
                                let passes = &self.app.historique;
                                let en_cours = self.rappel.filter(|n| passes.get(*n).is_some_and(|t| *t == self.texte));
                                if !passes.is_empty() && (self.texte.is_empty() || en_cours.is_some()) {
                                    let n = match (en_cours, haut) {
                                        (None, true) => Some(passes.len() - 1),
                                        (None, false) => None,
                                        (Some(n), true) => Some(n.saturating_sub(1)),
                                        (Some(n), false) => (n + 1 < passes.len()).then_some(n + 1),
                                    };
                                    self.texte = n.and_then(|n| passes.get(n)).cloned().unwrap_or_default();
                                    self.rappel = n;
                                }
                            }
                            if entree {
                                // Ctrl+Entrée pendant le travail : envoyer maintenant
                                let ctrl = ui.input(|i| i.modifiers.command);
                                actions.push(if ctrl && self.app.occupe { Action::EnvoyerMaintenant } else { Action::Envoyer });
                            }
                        }
                        if rep.changed() {
                            self.choix_menu = 0;
                        }
                        // pendant le travail, un message écrit (ou en attente) peut partir tout de suite
                        if self.app.occupe && (!self.texte.trim().is_empty() || self.app.messages_en_attente()) {
                            if ui
                                .add(egui::Button::new(petit(t!("⚡ Maintenant"), TEXTE)).corner_radius(14).min_size(egui::vec2(28.0, 28.0)))
                                .on_hover_text(t!("Envoyer maintenant (Ctrl+Entrée) : le modèle s'arrête dans sa réflexion, lit votre message et reprend aussitôt, sans perdre le travail fait"))
                                .clicked()
                            {
                                actions.push(Action::EnvoyerMaintenant);
                            }
                        }
                        if self.app.occupe && self.texte.trim().is_empty() {
                            if ui.add(egui::Button::new(RichText::new("■").color(TEXTE)).corner_radius(14).min_size(egui::vec2(28.0, 28.0))).on_hover_text(t!("Interrompre (Échap)")).clicked() {
                                actions.push(Action::Interrompre);
                            }
                        } else if ui
                            .add(egui::Button::new(RichText::new("↑").color(Color32::from_rgb(16, 30, 26)).size(16.0)).fill(ACCENT).corner_radius(14).min_size(egui::vec2(28.0, 28.0)))
                            .on_hover_text(t!("Envoyer (Entrée) · Maj+Entrée pour aller à la ligne"))
                            .clicked()
                        {
                            actions.push(Action::Envoyer);
                        }
                    });
                });

                // sous la saisie : le modèle, la réflexion, le mode d'accord
                ui.horizontal(|ui| {
                    match &self.app.note {
                        Some((t, quand)) if quand.elapsed() < Duration::from_secs(3) => {
                            ui.add(egui::Label::new(petit(t, JAUNE)).truncate());
                        }
                        _ => {}
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mode = self.app.mode();
                        let c_mode = match mode {
                            Mode::Normal => GRIS,
                            Mode::AccepteModifs => VIOLET,
                            Mode::Plan => BLEU,
                            Mode::SansQuestion => JAUNE,
                            Mode::ToutAutoriser => ROUGE,
                        };
                        egui::ComboBox::from_id_salt("mode").selected_text(petit(mode.nom(), c_mode)).show_ui(ui, |ui| {
                            for m in [Mode::Normal, Mode::AccepteModifs, Mode::Plan, Mode::SansQuestion, Mode::ToutAutoriser] {
                                if ui.selectable_label(m == mode, m.nom()).clicked() && m != mode {
                                    actions.push(Action::Mode(m));
                                }
                            }
                        });
                        egui::ComboBox::from_id_salt("effort").selected_text(petit(t!("réflexion {effort}", effort = self.app.cfg.effort), GRIS)).show_ui(ui, |ui| {
                            for e in EFFORTS {
                                let nom = match e {
                                    "off" => t!("off · sans réflexion"),
                                    "low" => t!("low · courte"),
                                    "high" => t!("high · poussée"),
                                    _ => t!("xhigh · maximale"),
                                };
                                if ui.selectable_label(self.app.cfg.effort == e, nom).clicked() {
                                    actions.push(Action::Effort(e.to_string()));
                                }
                            }
                        });
                        // le modèle : changer en gardant la conversation (la liste n'est lue que quand on l'ouvre)
                        egui::ComboBox::from_id_salt("modele").height(420.0).selected_text(petit(&self.app.cfg.nom_affiche, TEXTE)).show_ui(ui, |ui| {
                            let liste = crate::config::modeles_disponibles(&self.app.cfg);
                            if liste.is_empty() {
                                ui.label(petit(t!("aucun autre modèle trouvé"), SOMBRE));
                            }
                            let externe = self.app.cfg.externe.is_some();
                            for (chemin, nom) in liste {
                                let actuel = chemin == self.app.cfg.strata_config && !externe;
                                if ui.selectable_label(actuel, nom).clicked() && !actuel {
                                    actions.push(Action::Commande(format!("/modele {}", chemin.display())));
                                }
                            }
                            // un clic referme ce menu : la liste des modèles à télécharger a donc sa propre fenêtre
                            if ui.button(t!("⬇  Télécharger un modèle…")).clicked() {
                                actions.push(Action::Catalogue);
                            }
                            // les modèles de LM Studio et d'Ollama : cherchés seulement quand on clique
                            ui.separator();
                            ui.label(petit(t!("LM Studio et Ollama"), SOMBRE));
                            for (i, (programme, adresse, modele)) in self.app.externes.iter().enumerate() {
                                let actuel = externe && self.app.cfg.base_url == *adresse && self.app.cfg.model == *modele;
                                if ui.selectable_label(actuel, format!("{} · {programme}", crate::config::nom_court(modele))).clicked() && !actuel {
                                    actions.push(Action::Commande(format!("/externe {}", i + 1)));
                                }
                            }
                            if ui.button(t!("Chercher les modèles de LM Studio et d'Ollama")).clicked() {
                                actions.push(Action::Commande("/externe".to_string()));
                            }
                        });
                    });
                });
                ui.add_space(6.0);
            });
        });
    }

    /// La fenêtre des modèles à télécharger : tout y reste visible (lecture, erreur, raison d'un refus, avancement).
    fn fenetre_des_modeles(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.fenetre_modeles {
            return;
        }
        let strata = crate::config::dossier_strata(&self.app.cfg);
        let trouve = crate::catalogue::strata_utilisable(strata.as_deref());
        let (mut cherche, mut adaptes) = (std::mem::take(&mut self.cherche_modele), self.seulement_adaptes);
        let s = self.catalogue.lock().unwrap();
        let mut ouverte = true;
        let ecran = ctx.screen_rect();
        let large = (ecran.width() - 80.0).clamp(300.0, 680.0);
        egui::Window::new(t!("Modèles à télécharger")).open(&mut ouverte).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(large);
            // sur ce fond, un bouton ou une case sans bord ne se verrait pas
            ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, SOMBRE);
            // un Atelier ancien ne connaît ni les derniers modèles ni la mise à jour de Strata : cela passe avant le reste
            match &*self.maj.lock().unwrap() {
                crate::maj::Etat::Disponible(v) => {
                    ui.add(egui::Label::new(RichText::new(t!("Mettez d'abord Atelier à jour : cette liste et ses boutons datent de votre version actuelle.")).color(JAUNE)).wrap());
                    if ui.add(egui::Button::new(RichText::new(t!("⬇  Installer la version {v}", v = v)).color(Color32::from_rgb(16, 30, 26))).fill(ACCENT)).clicked() {
                        actions.push(Action::MiseAJour);
                    }
                    ui.separator();
                }
                crate::maj::Etat::Telechargement(v) => {
                    ui.label(RichText::new(t!("Téléchargement de la {v}…", v = v)).color(JAUNE));
                    ui.separator();
                }
                crate::maj::Etat::Installee(v) => {
                    ui.add(egui::Label::new(RichText::new(t!("La version {v} est installée : fermez puis rouvrez Atelier avant de continuer.", v = v)).color(JAUNE)).wrap());
                    ui.separator();
                }
                _ => {}
            }
            if !trouve {
                ui.add(egui::Label::new(RichText::new(t!("Strata n'a pas été trouvé. C'est le moteur qui fait tourner les modèles : installez-le, ou montrez où il est.")).color(JAUNE)).wrap());
                ui.horizontal(|ui| {
                    if ui.button(t!("Montrer le dossier de Strata…")).clicked() {
                        actions.push(Action::TrouverStrata);
                    }
                    ui.hyperlink_to(t!("Page de Strata"), "https://github.com/Niko1221/Strata");
                });
                ui.separator();
            } else if let Some(d) = strata.as_deref().map(crate::catalogue::dossier_des_modeles) {
                ui.add(egui::Label::new(petit(t!("Rangés dans {dossier}", dossier = d.display()), GRIS)).wrap());
                ui.horizontal(|ui| {
                    let aide = t!("Où ranger les prochains modèles téléchargés. Ceux qui sont déjà installés ne bougent pas.");
                    if ui.add_enabled(s.travail.is_none(), egui::Button::new(t!("Changer de dossier…"))).on_hover_text(aide).clicked() {
                        actions.push(Action::DossierModeles(true));
                    }
                    if crate::config::dossier_telechargement().is_some()
                        && ui.add_enabled(s.travail.is_none(), egui::Button::new(t!("Dossier de Strata"))).on_hover_text(t!("Revenir au dossier où Strata garde ses modèles.")).clicked()
                    {
                        actions.push(Action::DossierModeles(false));
                    }
                });
                ui.separator();
            }
            if s.lecture {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t!("Lecture de la liste…"));
                });
            }
            if !s.ligne.is_empty() {
                ui.add(egui::Label::new(RichText::new(&s.ligne).color(if s.erreur { ROUGE } else { TEXTE })).wrap());
                if s.travail.is_some() && !s.maj_strata && ui.button(t!("✕  Arrêter le téléchargement")).clicked() {
                    actions.push(Action::ArreterInstallation);
                }
            }
            if !s.lue && !s.lecture && ui.button(t!("Réessayer")).clicked() {
                actions.push(Action::Catalogue);
            }
            if s.lue && s.modeles.is_empty() {
                ui.label(t!("Aucun modèle n'est proposé pour le moment."));
            }
            if !s.officiels.is_empty() {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut cherche).hint_text(t!("Chercher un modèle")).desired_width(240.0));
                    ui.checkbox(&mut adaptes, t!("Seulement ceux qui conviennent à ce PC"));
                });
            }
            let mots = cherche.to_lowercase();
            let montre = |texte: String| mots.split_whitespace().all(|m| texte.to_lowercase().contains(m));
            egui::ScrollArea::vertical().auto_shrink([false, true]).min_scrolled_height((ecran.height() - 240.0).max(160.0)).max_height((ecran.height() - 240.0).max(160.0)).show(ui, |ui| {
                let conseilles: Vec<_> = s
                    .modeles
                    .iter()
                    .filter(|m| montre(format!("{} {}", m.nom, m.note)) && (!adaptes || crate::catalogue::empechement(m, strata.as_deref(), &s.machine).is_none()))
                    .collect();
                if !conseilles.is_empty() {
                    titre_section(ui, t!("Essayés avec Atelier"));
                }
                for m in conseilles {
                    egui::Frame::new().fill(CARTE).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(&m.nom).size(15.0).color(TEXTE).strong());
                        if !m.note.is_empty() {
                            ui.add(egui::Label::new(petit(&m.note, GRIS)).wrap());
                        }
                        ui.add_space(4.0);
                        if let Some(reglage) = strata.as_deref().filter(|_| crate::catalogue::deja_installe(m, strata.as_deref())).map(|d| d.join(&m.reglage)) {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(t!("Installé")).color(ACCENT));
                                if reglage != self.app.cfg.strata_config && ui.button(t!("Utiliser ce modèle")).clicked() {
                                    actions.push(Action::Commande(format!("/modele {}", reglage.display())));
                                }
                            });
                        } else if let Some(raison) = crate::catalogue::empechement(m, strata.as_deref(), &s.machine) {
                            ui.add(egui::Label::new(RichText::new(raison).color(JAUNE)).wrap());
                            if crate::catalogue::strata_trop_ancien(m, strata.as_deref()) {
                                self.bouton_maj_strata(ui, &s, strata.as_deref(), actions);
                            }
                        } else {
                            let titre = t!("⬇  Télécharger et installer · {taille} Go", taille = (m.octets() as f64 / 1_073_741_824.0).round());
                            // pendant une lecture, la mesure de la machine n'est pas encore là
                            let libre = s.travail.is_none() && !s.lecture;
                            let rep = ui.add_enabled(libre, egui::Button::new(RichText::new(titre).color(Color32::from_rgb(16, 30, 26))).fill(ACCENT)).on_hover_text(t!("Télécharge ce modèle, vérifie son empreinte et le fait préparer par Strata."));
                            if rep.on_disabled_hover_text(t!("Une installation est déjà en cours.")).clicked() {
                                actions.push(Action::InstallerModele(m.id.clone()));
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
                if s.officiels_lecture {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(t!("Strata prépare la liste de tous ses modèles (une dizaine de secondes)…"));
                    });
                }
                if !s.officiels_erreur.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&s.officiels_erreur).color(ROUGE)).wrap());
                    self.bouton_maj_strata(ui, &s, strata.as_deref(), actions);
                }
                let choix: Vec<_> = s.officiels.iter().filter(|o| o.repond_a(&cherche) && (!adaptes || o.avis == crate::catalogue::Avis::Convient)).collect();
                if s.lue && !s.officiels.is_empty() && choix.is_empty() {
                    ui.label(petit(t!("Aucun modèle de Strata ne correspond."), GRIS));
                }
                for famille in choix.chunk_by(|a, b| a.titre == b.titre) {
                    egui::Frame::new().fill(CARTE).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&famille[0].titre).size(15.0).color(TEXTE).strong());
                            if famille.iter().any(|o| o.images) {
                                ui.label(petit(t!("lit les images"), GRIS));
                            }
                        });
                        for o in famille {
                            self.ligne_officiel(ui, o, &s, strata.as_deref(), actions);
                        }
                    });
                    ui.add_space(6.0);
                }
            });
        });
        drop(s);
        (self.cherche_modele, self.seulement_adaptes) = (cherche, adaptes);
        self.fenetre_modeles = ouverte;
    }

    /// Le bouton qui met Strata à jour ; pour un Strata rangé autrement que par son installeur, sa page.
    fn bouton_maj_strata(&self, ui: &mut egui::Ui, s: &crate::catalogue::Suivi, strata: Option<&Path>, actions: &mut Vec<Action>) {
        if crate::catalogue::strata_a_mettre_a_jour(strata).is_none() {
            ui.add(egui::Label::new(petit(t!("Ce Strata n'a pas été posé par son installeur : Atelier ne peut pas le mettre à jour lui-même. Prenez la dernière version sur sa page."), GRIS)).wrap());
            ui.hyperlink_to(t!("Page de Strata"), "https://github.com/Niko1221/Strata");
            return;
        }
        let moteur = self.app.moteur.is_some();
        let libre = s.travail.is_none() && !s.lecture && !s.officiels_lecture && !moteur;
        let titre = RichText::new(t!("Mettre Strata à jour")).color(Color32::from_rgb(16, 30, 26));
        let rep = ui.add_enabled(libre, egui::Button::new(titre).fill(ACCENT));
        let rep = rep.on_disabled_hover_text(if moteur { t!("Arrêtez d'abord le moteur.") } else { t!("Un travail est en cours : patientez un instant.") });
        if rep.on_hover_text(t!("Télécharge la dernière version de Strata et la met à la place de l'ancienne. Vos modèles et vos réglages restent.")).clicked() {
            actions.push(Action::MettreStrataAJour);
        }
    }

    /// Une taille d'un modèle proposé par Strata : son bouton à droite, son nom et ce qu'il faut en savoir à gauche.
    fn ligne_officiel(&self, ui: &mut egui::Ui, o: &crate::catalogue::Officiel, s: &crate::catalogue::Suivi, strata: Option<&Path>, actions: &mut Vec<Action>) {
        use crate::catalogue::Avis;
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let reglage = strata.map(|d| d.join(o.reglage())).filter(|r| r.is_file());
            if let Some(r) = reglage {
                if r == self.app.cfg.strata_config {
                    ui.label(RichText::new(t!("Installé")).color(ACCENT));
                } else if ui.button(t!("Utiliser ce modèle")).clicked() {
                    actions.push(Action::Commande(format!("/modele {}", r.display())));
                }
            } else {
                let place = !matches!(o.avis, Avis::Disque(..));
                let titre = RichText::new(t!("⬇  Télécharger")).color(Color32::from_rgb(16, 30, 26));
                let rep = ui.add_enabled(place && s.travail.is_none(), egui::Button::new(titre).fill(ACCENT));
                let rep = rep.on_disabled_hover_text(if place { t!("Une installation est déjà en cours.") } else { t!("Il n'y a pas assez de place sur le disque.") });
                if rep.on_hover_text(t!("Strata télécharge ce modèle, le vérifie et le prépare.")).clicked() {
                    actions.push(Action::InstallerModele(o.id.clone()));
                }
            }
            ui.label(petit(t!("{taille} Go", taille = o.go.round()), GRIS));
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let (avis, couleur) = match o.avis {
                    Avis::Convient if o.conseille => (t!("conseillé pour ce PC").to_string(), ACCENT),
                    Avis::Convient => (t!("convient").to_string(), ACCENT),
                    Avis::Lent => (t!("risque d'être lent").to_string(), JAUNE),
                    Avis::Disque(besoin, reste) => (t!("il faut {besoin} Go libres, il en reste {reste}", besoin = besoin.round(), reste = reste.floor()), JAUNE),
                    Avis::Inconnu => (String::new(), GRIS),
                };
                ui.label(RichText::new(&o.taille).color(TEXTE)).on_hover_text(&o.note);
                if o.non_censure() {
                    ui.label(petit(t!("non censuré"), VIOLET));
                }
                ui.add(egui::Label::new(petit(avis, couleur)).truncate());
            });
        });
    }

    // -------------------------------------------------------------------------------------- actions

    fn appliquer(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Envoyer => {
                // envoyer finit la dictée : sinon la suite de la phrase reviendrait s'écrire dans la zone vidée
                if self.dictee.active() {
                    self.dictee.annuler();
                    self.dicte.clear();
                }
                let texte = std::mem::take(&mut self.texte);
                if texte.trim().is_empty() {
                    return;
                }
                self.app.saisie.mettre(texte.trim());
                self.app.valider();
                // si l'appli a rendu le texte (rien n'a pu partir), il revient dans la zone de saisie
                if !self.app.saisie.car.is_empty() {
                    self.texte = self.app.saisie.texte();
                    self.app.saisie.vider();
                }
                self.listes_lues = None;
                self.focus_voulu = true;
            }
            Action::EnvoyerMaintenant => {
                if self.dictee.active() {
                    self.dictee.annuler();
                    self.dicte.clear();
                }
                let texte = std::mem::take(&mut self.texte);
                self.app.saisie.mettre(texte.trim());
                self.app.envoyer_maintenant();
                if !self.app.saisie.car.is_empty() {
                    self.texte = self.app.saisie.texte();
                    self.app.saisie.vider();
                }
                self.focus_voulu = true;
            }
            Action::Commande(c) => {
                if c.starts_with("/dossier ") {
                    self.listes_lues = None;
                }
                if c.starts_with("/dossier ") || c == "/nouveau" {
                    self.studio.ouvert = false;
                }
                self.app.commande(&c);
                if c.starts_with("/dossier ") {
                    crate::config::retenir_dossier(&self.app.cfg.cwd);
                }
                self.listes_lues = None;
            }
            Action::Reprendre(fichier) => {
                self.studio.ouvert = false;
                if self.app.libre() {
                    let _ = self.app.tx_cmd.send(Cmd::Reprendre(fichier));
                }
            }
            Action::Supprimer(fichier) => {
                if self.app.libre() {
                    let _ = self.app.tx_cmd.send(Cmd::Supprimer(Some(fichier)));
                    self.listes_lues = None;   // la liste se relit tout de suite
                }
            }
            Action::Accord(d) => {
                let non = d == Decision::Non;
                self.app.repondre_accord(d);
                if non {
                    self.focus_voulu = true;
                }
            }
            Action::Interrompre => self.app.interrompre(),
            Action::Effort(e) => {
                self.app.cfg.effort = e.clone();
                let _ = self.app.tx_cmd.send(Cmd::Effort(e));
            }
            Action::Mode(m) => self.app.perms.lock().unwrap().mode = m,
            Action::ChoisirDossier => {
                if let Some(d) = rfd::FileDialog::new().set_title(t!("Dossier de travail")).set_directory(&self.app.cfg.cwd).pick_folder() {
                    self.appliquer(ctx, Action::Commande(format!("/dossier {}", d.display())));
                }
            }
            Action::Dictee => {
                let commence = !self.dictee.active();
                match self.dictee.basculer(&self.app.cfg) {
                    Ok(()) => {
                        if commence && self.dictee.active() {
                            self.dicte.clear();
                            self.avant_dictee = self.texte.clone();
                            if !self.avant_dictee.is_empty() && !self.avant_dictee.ends_with(char::is_whitespace) {
                                self.avant_dictee.push(' ');
                            }
                        }
                    }
                    // trop long pour la petite ligne du bas, qui s'efface : l'erreur reste dans la conversation
                    Err(e) => {
                        self.studio.ouvert = false;
                        self.app.ajouter(Bloc::Erreur(e));
                    }
                }
            }
            Action::MiseAJour => {
                use crate::maj::Etat;
                let (etat, ctx) = (self.maj.clone(), ctx.clone());
                let avant = etat.lock().unwrap().clone();
                let poser = move |e: Etat| {
                    *etat.lock().unwrap() = e;
                    ctx.request_repaint();
                };
                match avant {
                    Etat::Recherche | Etat::Telechargement(_) | Etat::Installee(_) => {}
                    Etat::Disponible(v) => {
                        poser(Etat::Telechargement(v.clone()));
                        std::thread::spawn(move || match crate::maj::installer(&v) {
                            Ok(()) => poser(Etat::Installee(v)),
                            Err(e) => poser(Etat::Erreur(e)),
                        });
                    }
                    Etat::Repos | Etat::AJour | Etat::Erreur(_) => {
                        poser(Etat::Recherche);
                        std::thread::spawn(move || match crate::maj::chercher() {
                            Ok(Some(v)) => poser(Etat::Disponible(v)),
                            Ok(None) => poser(Etat::AJour),
                            Err(e) => poser(Etat::Erreur(e)),
                        });
                    }
                }
            }
            Action::TrouverStrata => {
                let Some(d) = rfd::FileDialog::new().set_title(t!("Dossier de Strata")).pick_folder() else { return };
                match crate::catalogue::reconnaitre(&d) {
                    Some(strata) => {
                        crate::config::retenir_dossier_strata(&strata);
                        self.appliquer(ctx, Action::Catalogue);
                    }
                    None => {
                        let mut s = self.catalogue.lock().unwrap();
                        s.erreur = true;
                        s.ligne = t!("Ce dossier ne contient pas Strata : choisissez celui où il est installé.").to_string();
                    }
                }
            }
            Action::Catalogue => {
                self.fenetre_modeles = true;
                let ctx = ctx.clone();
                crate::catalogue::ouvrir(self.catalogue.clone(), crate::config::dossier_strata(&self.app.cfg), move || ctx.request_repaint());
            }
            Action::InstallerModele(id) => {
                if let Some(strata) = crate::config::dossier_strata(&self.app.cfg) {
                    let ctx = ctx.clone();
                    let port = crate::config::port_des_modeles(&self.app.cfg);
                    crate::catalogue::lancer(self.catalogue.clone(), &id, strata, port, move || ctx.request_repaint());
                }
            }
            Action::MoteurAuto(oui) => {
                // vaut pour la prochaine ouverture : le moteur en marche n'est ni arrêté ni lancé
                self.app.cfg.moteur_auto = oui;
                crate::config::retenir_moteur_auto(oui);
            }
            Action::MettreStrataAJour => {
                if let Some(strata) = crate::config::dossier_strata(&self.app.cfg) {
                    let ctx = ctx.clone();
                    crate::catalogue::mettre_strata_a_jour(self.catalogue.clone(), strata, move || ctx.request_repaint());
                }
            }
            Action::DossierModeles(choisir) => {
                let Some(strata) = crate::config::dossier_strata(&self.app.cfg) else { return };
                if choisir {
                    let actuel = crate::catalogue::dossier_des_modeles(&strata);
                    let depart = actuel.ancestors().find(|d| d.is_dir()).unwrap_or(&strata).to_path_buf();
                    let Some(d) = rfd::FileDialog::new().set_title(t!("Dossier des modèles")).set_directory(depart).pick_folder() else { return };
                    if !crate::catalogue::dossier_convient(&d, &strata) {
                        let mut s = self.catalogue.lock().unwrap();
                        s.erreur = true;
                        s.ligne = t!("Ce dossier est celui des réglages de Strata, qui en déplace les modèles : choisissez-en un autre.").to_string();
                        return;
                    }
                    crate::config::retenir_dossier_telechargement(Some(&d));
                } else {
                    crate::config::retenir_dossier_telechargement(None);
                }
                // la place libre se mesure sur le nouveau disque
                if self.catalogue.lock().unwrap().lue {
                    self.appliquer(ctx, Action::Catalogue);
                }
            }
            Action::Navigateur => self.navigateur.basculer(),
            Action::ArreterInstallation => {
                self.catalogue.lock().unwrap().arret.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            Action::JoindreImage => {
                if let Some(fichiers) = rfd::FileDialog::new().set_title(t!("Fichiers à joindre")).set_directory(&self.app.cfg.cwd).pick_files() {
                    self.joindre(fichiers);
                }
            }
            Action::Montrer(chemin) => {
                let p = tools::resoudre(&self.app.cfg, &chemin);
                let mut explorateur = std::process::Command::new("explorer");
                // le chemin entre guillemets, écrit tel quel : sinon un nom avec une espace ou une virgule ouvre le mauvais dossier
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    explorateur.raw_arg(format!("/select,\"{}\"", p.display()));
                }
                #[cfg(not(windows))]
                explorateur.arg(&p);
                let _ = explorateur.spawn();
            }
            Action::LireVideo(film) => {
                if !(self.app.cfg.navigateur && crate::navigateur::lire_video(&film)) {
                    // l'explorateur ouvre un fichier avec le programme que la personne a choisi pour ce genre
                    let _ = std::process::Command::new("explorer").arg(&film).spawn();
                }
            }
            Action::Animer(image) => {
                self.studio.ouvrir(&self.app.cfg, ctx);
                self.studio.poser(&[image], ctx);
            }
            Action::Video if self.studio.ouvert => self.studio.ouvert = false,
            Action::Video => self.studio.ouvrir(&self.app.cfg, ctx),
            Action::ImageDeDepart => {
                if let Some(f) = rfd::FileDialog::new().set_title(t!("Image de départ")).add_filter(t!("Images"), &crate::videos::GENRES).pick_file() {
                    self.studio.poser(&[f], ctx);
                }
            }
            Action::CreerVideo => self.studio.lancer(&mut self.app, ctx),
            Action::ArreterVideo => self.studio.arreter(),
            Action::DossierVideos => {
                let actuel = self.studio.dossier();
                let depart = actuel.ancestors().find(|d| d.is_dir()).unwrap_or(actuel).to_path_buf();
                if let Some(d) = rfd::FileDialog::new().set_title(t!("Dossier des vidéos")).set_directory(depart).pick_folder() {
                    self.studio.changer_de_dossier(d);
                }
            }
            Action::InstallerVideo => self.studio.installer(&self.app, ctx),
            Action::ArreterInstallationVideo => self.studio.arreter_installation(),
            Action::DossierComfyui => {
                let depart = self.studio.dossier_comfyui().and_then(|d| d.ancestors().find(|a| a.is_dir()).map(Path::to_path_buf)).unwrap_or_default();
                if let Some(d) = rfd::FileDialog::new().set_title(t!("Dossier où installer ComfyUI")).set_directory(depart).pick_folder() {
                    crate::config::retenir_installation_video(Some(&d), None);
                    self.studio.ouvrir(&self.app.cfg, ctx);
                }
            }
            Action::TrouverComfyui => {
                let Some(d) = rfd::FileDialog::new().set_title(t!("Dossier de ComfyUI")).pick_folder() else { return };
                match crate::videos::installation::reconnaitre(&d) {
                    Some((commande, dossier)) => {
                        crate::config::retenir_comfyui(&commande, &dossier);
                        self.app.regler_comfyui(commande, dossier);
                        self.studio.ouvrir(&self.app.cfg, ctx);
                    }
                    None => self.studio.comfyui_inconnu(),
                }
            }
            Action::OuvrirDossier(d) => {
                let _ = std::process::Command::new("explorer").arg(d).spawn();
            }
            Action::Completer(c) => {
                self.texte = format!("{c} ");
                self.choix_menu = 0;
                self.focus_voulu = true;
            }
            Action::Exemple(t) => {
                self.texte = t;
                self.focus_voulu = true;
            }
        }
    }

    /// L'image de contrôle : après un nombre de dessins, la fenêtre se photographie, enregistre le PNG et se ferme.
    fn image_de_controle(&mut self, ctx: &egui::Context) {
        let Some(chemin) = self.image.clone() else { return };
        self.dessins += 1;
        ctx.request_repaint();
        // essai : la fenêtre des modèles, photographiée une fois ses listes arrivées (la valeur est le texte cherché)
        if let (true, Ok(cherche)) = (cfg!(debug_assertions), std::env::var("ATELIER_ESSAI_MODELES")) {
            if self.dessins == 1 {
                self.cherche_modele = cherche;
                self.appliquer(ctx, Action::Catalogue);
            }
            let s = self.catalogue.lock().unwrap();
            if s.lecture || s.officiels_lecture {
                self.dessins = 2;
            }
        }
        // essai : un film déjà fait (« film.mp4;affiche.png ») dans la conversation
        if let (true, 1, Ok(film)) = (cfg!(debug_assertions), self.dessins, std::env::var("ATELIER_ESSAI_FILM")) {
            let (fichier, affiche) = film.split_once(';').map_or((film.as_str(), None), |(f, a)| (f, Some(PathBuf::from(a))));
            let etat = EtatOutil::Ok;
            self.app.ajouter(Bloc::Personne("Essai".to_string()));
            self.app.ajouter(Bloc::Outil { id: "1".into(), resume: "Essai".into(), etat, apercu: "essai".into(), vue: affiche.clone().map_or(Vue::Rien, Vue::Image) });
            self.app.ajouter(Bloc::Outil { id: "2".into(), resume: "Essai".into(), etat, apercu: "essai".into(), vue: Vue::Video { fichier: fichier.into(), affiche } });
        }
        // essai : la page « Vidéo » avec une image de départ et des films déjà faits (« depart.jpg;film.mp4;affiche.png;film.mp4;affiche.png… »)
        #[cfg(debug_assertions)]
        if let (1, Ok(essai)) = (self.dessins, std::env::var("ATELIER_ESSAI_PAGE_VIDEO")) {
            let morceaux: Vec<&str> = essai.split(';').collect();
            let films = morceaux[1..].chunks(2).map(|p| crate::videos::Film {
                fichier: p[0].into(), affiche: p.get(1).map(PathBuf::from), description: "Le bateau avance lentement, la brume glisse sur l'eau".into(),
                secondes: 3.0, largeur: 864, hauteur: 480, modele: "Wan 2.2 14B".into(), faite_en: 312,
            });
            self.studio.ouvrir(&self.app.cfg, ctx);
            self.studio.essai(morceaux[0].into(), films.collect(), &std::env::var("ATELIER_ESSAI_ETAT").unwrap_or_default(), ctx);
        }
        let recue = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = recue {
            let resultat = (|| -> Result<(), String> {
                if let Some(parent) = chemin.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent).map_err(|e| t!("Dossier de l'image impossible à créer : {e}", e = e))?;
                }
                let fichier = std::fs::File::create(&chemin).map_err(|e| t!("Fichier image impossible à créer : {e}", e = e))?;
                let mut enc = png::Encoder::new(std::io::BufWriter::new(fichier), image.width() as u32, image.height() as u32);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                let mut w = enc.write_header().map_err(|e| t!("Écriture de l'image impossible : {e}", e = e))?;
                w.write_image_data(image.as_raw()).map_err(|e| t!("Écriture de l'image impossible : {e}", e = e))
            })();
            *self.erreur_image.lock().unwrap() = resultat.err();
            self.image = None;
            self.fermeture = 2;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.dessins >= DESSINS_AVANT_IMAGE && !self.image_demandee {
            self.image_demandee = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        if self.dessins > DESSINS_AVANT_IMAGE + 600 {
            *self.erreur_image.lock().unwrap() = Some(t!("La fenêtre n'a pas pu se photographier.").to_string());
            self.image = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl Fenetre {
    /// Joint des fichiers au message en cours : leur chemin est écrit entre guillemets dans la zone de saisie.
    /// Une image est alors montrée au modèle ; pour les autres fichiers, le modèle sait où ils sont.
    fn joindre(&mut self, fichiers: Vec<std::path::PathBuf>) {
        for f in fichiers {
            if !self.texte.is_empty() && !self.texte.ends_with(char::is_whitespace) {
                self.texte.push(' ');
            }
            let chemin = f.to_string_lossy();
            self.texte.push_str(&format!("\"{}\" ", chemin.trim_start_matches("\\\\?\\")));
        }
        self.focus_voulu = true;
    }

    /// Des fichiers déposés ou collés : l'image de la prochaine vidéo sur la page « Vidéo », sinon des pièces jointes.
    fn recevoir_fichiers(&mut self, fichiers: Vec<std::path::PathBuf>, ctx: &egui::Context) {
        if self.studio.ouvert {
            self.studio.poser(&fichiers, ctx);
        } else {
            self.joindre(fichiers);
        }
    }

    /// La conversation : la zone de saisie en bas, le titre et la recherche en haut, la discussion au centre.
    fn conversation(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let centre = egui::Frame::new().fill(FOND);
        egui::TopBottomPanel::bottom("bas").frame(centre).show_separator_line(false).show(ctx, |ui| self.bas(ui, actions));
        egui::TopBottomPanel::top("haut").frame(centre.inner_margin(egui::Margin::symmetric(16, 8))).show(ctx, |ui| {
            // le même nom que dans la liste ; une conversation pas encore enregistrée montre son premier message
            let ouverte = self.app.ouverte.lock().unwrap().clone();
            let dans_la_liste = self.conversations.iter().find(|r| r.fichier == ouverte && !r.titre.is_empty()).map(|r| r.titre.clone());
            let titre = dans_la_liste.or_else(|| {
                self.app.blocs.iter().find_map(|e| match &e.bloc {
                    Bloc::Personne(t) => Some(t.split_whitespace().collect::<Vec<_>>().join(" ")),
                    _ => None,
                })
            });
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.app.cfg.navigateur && ui.selectable_label(self.navigateur.ouvert, t!("🌐 Navigateur")).on_hover_text(t!("Ouvrir ou fermer le navigateur intégré (Ctrl+B)")).clicked() {
                        actions.push(Action::Navigateur);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(en_ligne(titre.as_deref().unwrap_or(t!("Nouvelle conversation")), 14.5, TEXTE, true)).truncate());
                    });
                });
            });
            // la recherche dans la conversation (Ctrl+F)
            let mut pas = 0isize;
            let mut fermer = false;
            if let Some(voulu) = self.recherche.as_mut() {
                ui.horizontal(|ui| {
                    let champ = ui.add(egui::TextEdit::singleline(voulu).hint_text(t!("Chercher dans la conversation")).desired_width(260.0));
                    if self.focus_recherche {
                        champ.request_focus();
                        self.focus_recherche = false;
                    }
                    if champ.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        pas = if ui.input(|i| i.modifiers.shift) { -1 } else { 1 };
                        champ.request_focus();
                    }
                    let compte = if self.trouves.is_empty() {
                        if voulu.trim().is_empty() {
                            String::new()
                        } else {
                            t!("rien trouvé").to_string()
                        }
                    } else {
                        format!("{} / {}", self.trouve + 1, self.trouves.len())
                    };
                    ui.label(petit(compte, GRIS));
                    if ui.small_button("↑").on_hover_text(t!("Résultat précédent (Maj+Entrée)")).clicked() {
                        pas = -1;
                    }
                    if ui.small_button("↓").on_hover_text(t!("Résultat suivant (Entrée)")).clicked() {
                        pas = 1;
                    }
                    if ui.small_button("✕").on_hover_text(t!("Fermer la recherche (Échap)")).clicked() {
                        fermer = true;
                    }
                });
            }
            if pas != 0 {
                self.resultat_suivant(pas);
            }
            if fermer {
                self.recherche = None;
                self.focus_voulu = true;
            }
        });
        egui::CentralPanel::default().frame(centre).show(ctx, |ui| {
            self.discussion(ui, actions);
        });
    }
}

/// La hauteur laissée à ce qu'on montre dans une demande d'accord : en petite fenêtre, les boutons « Oui » et « Non » et la
/// zone de saisie restent visibles.
fn haut_accord(ui: &egui::Ui, part: f32, au_moins: f32) -> f32 {
    let h = ui.ctx().screen_rect().height();
    (h * part).max(au_moins).min((h - 370.0).max(70.0))
}

impl eframe::App for Fenetre {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.navigateur.fermer();
    }

    fn update(&mut self, ctx: &egui::Context, cadre: &mut eframe::Frame) {
        while let Ok(m) = self.app.rx_msg.try_recv() {
            self.app.recevoir(m);
            self.listes_lues = self.listes_lues.filter(|_| self.app.occupe);
        }
        self.app.surveiller_moteur();
        // à l'ouverture, une fois : existe-t-il une version plus récente ? Sans bruit si GitHub ne répond pas.
        if !self.maj_cherchee {
            self.maj_cherchee = true;
            if self.app.cfg.verifier_maj {
                let (etat, ctx) = (self.maj.clone(), ctx.clone());
                std::thread::spawn(move || {
                    if let Ok(Some(v)) = crate::maj::chercher() {
                        let mut e = etat.lock().unwrap();
                        if *e == crate::maj::Etat::Repos {
                            *e = crate::maj::Etat::Disponible(v);
                            drop(e);
                            ctx.request_repaint();
                        }
                    }
                });
            }
        }
        // un texte que l'appli rend à la personne (« revenir ici », ou un message qui n'a pas pu partir)
        if !self.app.saisie.car.is_empty() {
            let rendu = self.app.saisie.texte();
            self.app.saisie.vider();
            self.texte = if self.texte.trim().is_empty() { rendu } else { format!("{rendu}\n{}", self.texte) };
            self.focus_voulu = true;
        }
        if self.app.note.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(3)) {
            self.app.note = None;
        }
        if self.app.quitter {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // la taille de la fenêtre, retenue pour la prochaine fois
        let (place, hors_norme, ferme) = ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect, v.maximized == Some(true) || v.minimized == Some(true) || v.fullscreen == Some(true), v.close_requested())
        });
        if let (Some(r), false) = (place, hors_norme) {
            self.taille = Some([r.width(), r.height()]);
        }
        // fermer pendant un travail : la personne confirme d'abord
        let film = self.studio.occupe();
        let telecharge = self.catalogue.lock().unwrap().travail.is_some();
        if ferme {
            if (self.app.occupe || film || telecharge) && self.fermeture != 2 && self.image.is_none() && !self.app.quitter {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.fermeture = 1;
            } else {
                self.retenir_taille();
            }
        }
        if self.fermeture == 1 && !self.app.occupe && !film && !telecharge {
            self.fermeture = 0;
        }
        if self.fermeture == 1 {
            let mut choix = None;
            egui::Window::new(t!("Un travail est en cours")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.label(t!("Si vous fermez Atelier maintenant, le travail en cours s'arrête là."));
                if telecharge && !self.app.occupe && !film {
                    ui.label(petit(t!("C'est le téléchargement d'un modèle : ce qui est déjà pris est gardé."), GRIS));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(t!("Continuer le travail")).clicked() {
                        choix = Some(0);
                    }
                    if ui.button(t!("Fermer quand même")).clicked() {
                        choix = Some(2);
                    }
                });
            });
            if let Some(c) = choix {
                self.fermeture = c;
                if c == 2 {
                    self.retenir_taille();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        // la barre des tâches clignote quand Atelier attend la personne (accord demandé, travail fini) et qu'elle regarde ailleurs
        let demande = self.app.accord.is_some();
        if self.image.is_none() && !ctx.input(|i| i.focused) && ((demande && !self.accord_avant) || (self.occupe_avant && !self.app.occupe) || (self.film_avant && !film)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        self.accord_avant = demande;
        self.occupe_avant = self.app.occupe;
        self.film_avant = film;
        // une conversation effacée, reprise ou ramenée en arrière : les aperçus d'images gardés en mémoire sont libérés
        if self.app.blocs.len() < self.nb_blocs {
            ctx.data_mut(|d| d.remove_by_type::<Option<egui::TextureHandle>>());
            self.recherche_faite = (String::new(), 0);
        }
        self.nb_blocs = self.app.blocs.len();
        // une dictée oubliée s'arrête d'elle-même
        if matches!(&self.dictee.etat, crate::voix::Etat::Enregistre(debut) if debut.elapsed() > Duration::from_secs(300)) {
            let _ = self.dictee.basculer(&self.app.cfg);
        }
        self.chercher();
        self.relire_listes();
        // Des fichiers déposés dans la fenêtre sont joints au message en cours d'écriture, ou donnent l'image de la vidéo.
        let deposes: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !deposes.is_empty() {
            self.recevoir_fichiers(deposes, ctx);
        }
        // Ctrl+V : une capture d'écran ou des fichiers copiés sont joints comme des fichiers déposés
        // (du simple texte, lui, est collé par la zone de saisie elle-même). Sans texte dans le presse-papiers,
        // la fenêtre ne signale pas Ctrl+V : on le demande aussi à Windows (appelé à chaque image, pour suivre la touche).
        let ctrl_v_windows = crate::presse_papiers::ctrl_v_presse();
        let coller = ctrl_v_windows
            || ctx.input(|i| {
                i.events.iter().any(|e| match e {
                    egui::Event::Paste(_) => true,
                    egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. } => modifiers.command,
                    _ => false,
                })
            });
        if coller {
            match crate::presse_papiers::a_joindre(&crate::config::dossier_appli().join("collages")) {
                Ok(colles) if !colles.is_empty() => self.recevoir_fichiers(colles, ctx),
                Ok(_) => {}
                Err(e) => self.app.note = Some((e, Instant::now())),
            }
        }
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            egui::Area::new(egui::Id::new("depot-de-fichiers")).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                egui::Frame::new().fill(CARTE).stroke(egui::Stroke::new(1.5, ACCENT)).corner_radius(12).inner_margin(egui::Margin::symmetric(22, 16)).show(ui, |ui| {
                    let invite = if self.studio.ouvert { t!("Déposez l'image à animer") } else { t!("Déposez les fichiers pour les joindre à votre message") };
                    ui.label(RichText::new(invite).size(17.0).color(TEXTE));
                });
            });
        }
        // le texte dicté s'écrit pendant qu'on parle, au bout de ce qui était déjà écrit
        if let Some(ev) = self.dictee.relever() {
            match ev {
                crate::voix::Evenement::Partiel(t) | crate::voix::Evenement::Final(Ok(t)) => {
                    // ce que la personne a tapé ou corrigé pendant qu'elle parlait est gardé : le texte dicté se
                    // remplace lui-même, pas le reste
                    if self.texte != format!("{}{}", self.avant_dictee, self.dicte) {
                        self.avant_dictee = match self.texte.strip_suffix(self.dicte.as_str()) {
                            Some(debut) if !self.dicte.is_empty() => debut.to_string(),
                            _ if self.texte.is_empty() || self.texte.ends_with(char::is_whitespace) => self.texte.clone(),
                            _ => format!("{} ", self.texte),
                        };
                    }
                    self.texte = format!("{}{}", self.avant_dictee, t);
                    self.dicte = t;
                    if !self.dictee.active() {
                        self.dicte.clear();
                        self.focus_voulu = true;
                    }
                }
                crate::voix::Evenement::Final(Err(e)) => {
                    if self.texte == format!("{}{}", self.avant_dictee, self.dicte) {
                        self.texte = self.avant_dictee.trim_end().to_string();
                    }
                    self.dicte.clear();
                    self.app.note = Some((e, Instant::now()));
                }
            }
        }
        let mut actions: Vec<Action> = Vec::new();
        if !self.studio.ouvert && ctx.input(|i| i.key_pressed(egui::Key::F2)) {
            actions.push(Action::Dictee);
        }
        if self.app.cfg.navigateur && ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::B)) {
            actions.push(Action::Navigateur);
        }
        if !self.studio.ouvert && ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
            // Ctrl+F : chercher dans la conversation
            self.recherche.get_or_insert_with(String::new);
            self.focus_recherche = true;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            // Échap ferme d'abord ce qui est ouvert ; il n'interrompt le travail que s'il n'y a rien d'autre à fermer
            let liste_ouverte = ctx.memory(|m| m.any_popup_open());
            if self.dictee.active() {
                self.dictee.annuler();
                if self.texte == format!("{}{}", self.avant_dictee, self.dicte) {
                    self.texte = self.avant_dictee.trim_end().to_string();
                }
                self.dicte.clear();
            } else if self.fermeture == 1 {
                self.fermeture = 0;
            } else if liste_ouverte {
                // la liste déroulante se ferme d'elle-même
            } else if self.fenetre_modeles {
                self.fenetre_modeles = false;
            } else if self.studio.ouvert {
                // un film en cours continue : seul son bouton l'arrête
                self.studio.ouvert = false;
            } else if self.recherche.is_some() {
                self.recherche = None;
                self.focus_voulu = true;
            } else if self.app.accord.is_some() {
                actions.push(Action::Accord(Decision::Non));
            } else if !self.menu().is_empty() {
                self.texte.clear();
            } else if self.app.occupe {
                actions.push(Action::Interrompre);
            }
        }

        let cote = egui::Frame::new().fill(FOND_COTE).inner_margin(egui::Margin::symmetric(10, 0));
        egui::SidePanel::left("gauche").frame(cote).resizable(true).default_width(270.0).width_range(200.0..=420.0).show(ctx, |ui| self.panneau_gauche(ui, &mut actions));
        self.navigateur.servir(ctx, cadre);
        if self.navigateur.ouvert {
            // la page est une fenêtre de Windows posée par-dessus : elle s'efface devant une liste ou une question
            let cachee = ctx.memory(|m| m.any_popup_open()) || self.fermeture == 1 || self.fenetre_modeles || ctx.input(|i| !i.raw.hovered_files.is_empty());
            let max = (ctx.screen_rect().width() - 640.0).max(320.0);
            egui::SidePanel::right("navigateur").frame(egui::Frame::new().fill(FOND_COTE).inner_margin(egui::Margin::symmetric(6, 0))).resizable(true).default_width(max.min(620.0)).width_range(300.0..=max).show(ctx, |ui| self.navigateur.dessiner(ui, cadre, cachee));
        } else if !self.studio.ouvert && ctx.screen_rect().width() >= 900.0 {
            // en dessous, ce volet ne laisserait plus de place à la conversation
            egui::SidePanel::right("droite").frame(cote).resizable(true).default_width(290.0).width_range(220.0..=440.0).show(ctx, |ui| self.panneau_droit(ui, &mut actions));
        }
        if self.studio.ouvert {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(FOND)).show(ctx, |ui| self.studio.dessiner(ui, &self.app, &mut actions));
        } else {
            self.conversation(ctx, &mut actions);
        }
        self.fenetre_des_modeles(ctx, &mut actions);

        for a in actions {
            self.appliquer(ctx, a);
        }
        self.image_de_controle(ctx);
        let attente = if self.app.occupe || film || self.app.en_demarrage() || self.dictee.active() { 80 } else { 300 };
        ctx.request_repaint_after(Duration::from_millis(attente));
    }
}

/// Ouvre la fenêtre et rend la main quand elle est fermée. Avec `image`, la fenêtre s'ouvre sans prendre la main
/// à la personne (et sous les autres fenêtres), se photographie dans ce fichier puis se ferme.
pub fn ouvrir(mut app: App, image: Option<PathBuf>) -> i32 {
    let controle = image.is_some();
    if !controle {
        if app.cfg.moteur_auto {
            app.lancer_moteur();
        }
        app.surveiller_serveur();
    } else if !app.file.is_empty() {
        // image de contrôle avec une demande : elle part dès que le moteur répond, pour photographier la réponse
        app.surveiller_serveur();
    }
    // la taille de la dernière fois (l'image de contrôle garde toujours la même)
    let mut taille = if controle { None } else { taille_retenue() }.unwrap_or([1320.0, 820.0]);
    // essai : la photo d'une fenêtre étroite
    if let (true, Ok(l)) = (cfg!(debug_assertions) && controle, std::env::var("ATELIER_ESSAI_LARGEUR")) {
        taille[0] = l.parse().unwrap_or(taille[0]);
    }
    let mut fenetre = egui::ViewportBuilder::default()
        .with_title("Atelier")
        .with_inner_size(taille)
        .with_min_inner_size([760.0, 480.0])
        .with_drag_and_drop(true)
        .with_icon(icone());
    let essai = cfg!(debug_assertions) && std::env::var_os("ATELIER_ESSAI_NAVIGATEUR").is_some();
    if controle || essai {
        fenetre = fenetre.with_active(false);
        if cfg!(windows) {
            fenetre = fenetre.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let options = eframe::NativeOptions { viewport: fenetre, ..Default::default() };
    let erreur_image = Arc::new(Mutex::new(None));
    let erreur = erreur_image.clone();
    let resultat = eframe::run_native("Atelier", options, Box::new(move |cc| Ok(Box::new(Fenetre::nouvelle(cc, app, image, erreur)))));
    if let Err(e) = resultat {
        eprintln!("{}", t!("Erreur : la fenêtre n'a pas pu s'ouvrir ({e}). Essayez « atelier --terminal ».", e = e));
        return 1;
    }
    if let Some(e) = erreur_image.lock().unwrap().take() {
        eprintln!("{}", t!("Erreur : {e}", e = e));
        return 1;
    }
    0
}

#[cfg(test)]
#[path = "essais_ecran.rs"]
mod essais_ecran;

#[cfg(test)]
mod essais {
    use super::*;

    pub(super) fn fenetre_d_essai(app: App) -> Fenetre {
        let mut f = Fenetre::vide(app, None, Default::default());
        f.focus_voulu = false;
        f
    }

    /// Une image de 1000 sur 800, la souris au milieu de la conversation, avec ou sans un cran de molette.
    fn image(t: &mut f64, molette: f32) -> egui::RawInput {
        *t += 1.0 / 60.0;
        let mut events = vec![egui::Event::PointerMoved(egui::pos2(500.0, 200.0))];
        if molette != 0.0 {
            events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, molette), modifiers: Default::default() });
        }
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0))), time: Some(*t), events, ..Default::default() }
    }

    /// Où ce texte est écrit dans l'image dessinée.
    pub(super) fn ou_est(formes: &[egui::epaint::ClippedShape], cherche: &str) -> Option<egui::Pos2> {
        fn dans(forme: &egui::Shape, cherche: &str) -> Option<egui::Pos2> {
            match forme {
                egui::Shape::Text(t) if t.galley.text() == cherche => Some(t.pos + t.galley.rect.center().to_vec2()),
                egui::Shape::Vec(v) => v.iter().find_map(|f| dans(f, cherche)),
                _ => None,
            }
        }
        formes.iter().find_map(|f| dans(&f.shape, cherche))
    }

    #[test]
    fn un_film_se_lit_et_une_image_s_anime_d_un_clic() {
        let ctx = egui::Context::default();
        super::polices(&ctx);
        polices(&ctx);
        style(&ctx);
        let mut app = App::nouvelle(crate::config::Config::defaut(PathBuf::from(".")));
        app.cfg.image_url = Some("http://127.0.0.1:9".to_string());
        let (image, film) = (PathBuf::from("bateau.png"), PathBuf::from("bateau.mp4"));
        for (id, vue) in [("1", Vue::Image(image.clone())), ("2", Vue::Video { fichier: film.clone(), affiche: None })] {
            app.ajouter(Bloc::Outil { id: id.into(), resume: "Essai".into(), etat: EtatOutil::Ok, apercu: "bateau · 12 s".into(), vue });
        }
        let mut fenetre = fenetre_d_essai(app);
        let mut t = 0.0;
        let mut dessiner = |events: Vec<egui::Event>| {
            t += 1.0 / 60.0;
            let mut actions = Vec::new();
            let entree = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0))), time: Some(t), events, ..Default::default() };
            let sortie = ctx.run(entree, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| fenetre.discussion(ui, &mut actions));
            });
            (sortie.shapes, actions)
        };
        let mut cliquer = |texte: &str| {
            (0..5).for_each(|_| drop(dessiner(Vec::new())));
            let ici = ou_est(&dessiner(Vec::new()).0, texte).unwrap_or_else(|| panic!("« {texte} » n'est pas à l'écran"));
            let bouton = |pressed| egui::Event::PointerButton { pos: ici, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            dessiner(vec![egui::Event::PointerMoved(ici)]);
            dessiner(vec![bouton(true)]);
            dessiner(vec![bouton(false)]).1
        };
        assert!(matches!(cliquer(t!("Lire la vidéo")).as_slice(), [Action::LireVideo(f)] if *f == film));
        assert!(matches!(cliquer(t!("Ouvrir le dossier")).as_slice(), [Action::Montrer(f)] if f == "bateau.mp4"));
        assert!(matches!(cliquer(t!("En faire une vidéo")).as_slice(), [Action::Animer(f)] if *f == image));
        // la page « Vidéo » s'ouvre avec cette image ; la conversation et ce qu'on y écrivait ne bougent pas
        fenetre.texte = "un message commencé".to_string();
        fenetre.appliquer(&ctx, Action::Animer(image));
        assert!(fenetre.studio.ouvert && fenetre.texte == "un message commencé");
    }

    #[test]
    fn la_molette_parcourt_toute_la_conversation() {
        let long = "Une ligne de texte assez longue pour passer à la suivante. ".repeat(40);
        let un_bloc = vec![Bloc::Texte(format!("{long}\n\n").repeat(30))];
        let un_code = vec![Bloc::Texte(format!("```\n{}```", "let x = 1;\n".repeat(400)))];
        let melange: Vec<Bloc> = (0..60)
            .flat_map(|i| {
                [
                    Bloc::Personne(format!("Demande {i}")),
                    Bloc::Reflexion { texte: long.clone(), debut: Instant::now(), secondes: Some(2) },
                    Bloc::Outil { id: i.to_string(), resume: "Lire(a.txt)".into(), etat: EtatOutil::Ok, apercu: long.clone(), vue: Vue::Rien },
                    Bloc::Texte(format!("## Titre\n\n{long}\n\n```\nlet x = {i};\n```")),
                ]
            })
            .collect();
        for (nom, blocs) in [("un bloc", un_bloc), ("code", un_code), ("mélange", melange)] {
            let ctx = egui::Context::default();
            super::polices(&ctx);
            polices(&ctx);
            style(&ctx);
            let mut app = App::nouvelle(crate::config::Config::defaut(PathBuf::from(".")));
            blocs.into_iter().for_each(|b| app.ajouter(b));
            let mut fenetre = fenetre_d_essai(app);
            let mut t = 0.0;
            let mut dessiner = |molette: f32| {
                let mut zone = (0.0, 0.0);
                let _ = ctx.run(image(&mut t, molette), |ctx| {
                    egui::TopBottomPanel::bottom("bas").show(ctx, |ui| fenetre.bas(ui, &mut Vec::new()));
                    egui::CentralPanel::default().show(ctx, |ui| zone = fenetre.discussion(ui, &mut Vec::new()));
                });
                zone
            };
            let depart = (0..10).map(|_| dessiner(0.0)).fold((0.0, 0.0), |_, z| z);
            assert!(depart.1 > 1000.0, "{nom} : on part du bas ({depart:?})");
            let (mut avant, mut images) = (depart.1, 0);
            while avant > 0.0 && images < 5000 {
                let z = dessiner(3.0);
                assert!(z.1 <= avant + 0.5, "{nom} : la vue redescend ({avant} puis {})", z.1);
                (avant, images) = (z.1, images + 1);
            }
            assert_eq!(avant, 0.0, "{nom} : le haut est atteint");
            for _ in 0..images + 200 {
                avant = dessiner(-3.0).1;
            }
            assert!((avant - depart.1).abs() < 3.0, "{nom} : le bas est retrouvé ({avant} au lieu de {})", depart.1);
        }
    }

    /// Le centre du premier texte dessiné qui contient `voulu`.
    fn ou(formes: &[egui::epaint::ClippedShape], voulu: &str) -> Option<egui::Pos2> {
        fn dans(f: &egui::Shape, voulu: &str) -> Option<egui::Pos2> {
            match f {
                egui::Shape::Text(t) if t.galley.text().contains(voulu) => Some(t.visual_bounding_rect().center()),
                egui::Shape::Vec(l) => l.iter().find_map(|f| dans(f, voulu)),
                _ => None,
            }
        }
        formes.iter().find_map(|f| dans(&f.shape, voulu).filter(|p| f.clip_rect.contains(*p)))
    }

    /// Ce qu'ont vécu des testeurs : cliquer refermait le menu, et plus rien ne se voyait.
    /// La coche du bas à gauche : un clic la décoche, et le choix est relu à l'ouverture suivante.
    /// À lancer seul, avec un ATELIER_HOME d'essai : les autres essais changent ce dossier.
    #[test]
    #[ignore]
    fn la_coche_du_moteur_est_retenue() {
        let ctx = egui::Context::default();
        polices(&ctx);
        style(&ctx);
        let charger = || crate::config::Config::charger(PathBuf::from("."), None);
        assert!(charger().moteur_auto, "coché tant que rien n'est choisi");
        let mut fenetre = fenetre_d_essai(App::nouvelle(charger()));
        let mut t = 0.0;
        for attendu in [false, true] {
            let mut place = None;
            for appui in [None, None, Some(true), Some(false), None] {
                let mut entree = image(&mut t, 0.0);
                if let (Some(p), Some(pressed)) = (place, appui) {
                    entree.events = vec![egui::Event::PointerMoved(p), egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }];
                }
                let mut recues = Vec::new();
                let sortie = ctx.run(entree, |ctx| {
                    egui::SidePanel::left("gauche").exact_width(270.0).show(ctx, |ui| fenetre.panneau_gauche(ui, &mut recues));
                });
                place = ou(&sortie.shapes, t!("Lancer le moteur à l'ouverture"));
                assert!(place.is_some());
                for a in recues {
                    fenetre.appliquer(&ctx, a);
                }
            }
            assert_eq!(fenetre.app.cfg.moteur_auto, attendu);
            assert_eq!(charger().moteur_auto, attendu, "relu à l'ouverture suivante");
        }
    }

    #[test]
    fn le_clic_sur_telecharger_un_modele_ouvre_une_fenetre_qui_reste() {
        let ctx = egui::Context::default();
        polices(&ctx);
        style(&ctx);
        let mut app = App::nouvelle(crate::config::Config::defaut(PathBuf::from(".")));
        app.cfg.nom_affiche = "modele-en-service".into();
        let mut fenetre = fenetre_d_essai(app);
        let mut t = 0.0;
        let mut dessiner = |fenetre: &mut Fenetre, clic: Option<egui::Pos2>| {
            let mut formes = Vec::new();
            let mut recues = Vec::new();
            for appui in [Some(true), Some(false), None, None, None] {
                let mut entree = image(&mut t, 0.0);
                if let Some(p) = clic {
                    entree.events = vec![egui::Event::PointerMoved(p)];
                    if let Some(pressed) = appui {
                        entree.events.push(egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
                    }
                }
                let sortie = ctx.run(entree, |ctx| {
                    egui::TopBottomPanel::bottom("bas").show(ctx, |ui| fenetre.bas(ui, &mut recues));
                    fenetre.fenetre_des_modeles(ctx, &mut recues);
                });
                formes = sortie.shapes;
            }
            (formes, recues)
        };
        let (f, _) = dessiner(&mut fenetre, None);
        let (f, _) = dessiner(&mut fenetre, ou(&f, "modele-en-service"));
        let bouton = ou(&f, t!("⬇  Télécharger un modèle…")).expect("le bouton est visible sans faire défiler le menu");
        let (_, recues) = dessiner(&mut fenetre, Some(bouton));
        assert!(recues.iter().any(|a| matches!(a, Action::Catalogue)), "le clic est reçu");
        // la même suite que l'action, sans le réseau
        fenetre.fenetre_modeles = true;
        fenetre.catalogue.lock().unwrap().lecture = true;
        let (f, _) = dessiner(&mut fenetre, None);
        assert!(ou(&f, t!("Lecture de la liste…")).is_some(), "la lecture se voit");
        {
            let mut s = fenetre.catalogue.lock().unwrap();
            s.lecture = false;
            s.lue = true;
            s.modeles = crate::catalogue::lire_liste(include_str!("../catalogue.json"));
        }
        let (f, _) = dessiner(&mut fenetre, None);
        let nom = fenetre.catalogue.lock().unwrap().modeles[0].nom.clone();
        assert!(ou(&f, &nom).is_some(), "le modèle est affiché");
        // la liste de Strata : chaque taille a son bouton, et il est reçu
        {
            let mut s = fenetre.catalogue.lock().unwrap();
            s.modeles.clear();
            s.officiels = (0..40)
                .map(|i| crate::catalogue::Officiel { famille: "f".into(), titre: format!("Famille {}", i / 8), taille: format!("Q{i}"), id: format!("f-q{i}"), go: 12.0, avis: crate::catalogue::Avis::Convient, ..Default::default() })
                .collect();
        }
        let (f, _) = dessiner(&mut fenetre, None);
        assert!(ou(&f, "Famille 0").is_some() && ou(&f, "Q1").is_some());
        let (_, recues) = dessiner(&mut fenetre, ou(&f, t!("⬇  Télécharger")));
        assert!(recues.iter().any(|a| matches!(a, Action::InstallerModele(id) if id == "f-q0")));
        fenetre.cherche_modele = "q33".into();
        let (f, _) = dessiner(&mut fenetre, None);
        assert!(ou(&f, "Famille 4").is_some() && ou(&f, "Famille 0").is_none(), "la recherche ne garde que ce qui répond");
        fenetre.cherche_modele.clear();
        {
            let mut s = fenetre.catalogue.lock().unwrap();
            s.officiels.clear();
            s.modeles = crate::catalogue::lire_liste(include_str!("../catalogue.json"));
        }
        let (f, _) = dessiner(&mut fenetre, None);
        // un clic dans la fenêtre ne la referme pas
        let (f, _) = dessiner(&mut fenetre, ou(&f, &nom));
        assert!(fenetre.fenetre_modeles && ou(&f, &nom).is_some());
        // une panne se voit, avec de quoi recommencer
        {
            let mut s = fenetre.catalogue.lock().unwrap();
            (s.lue, s.erreur, s.ligne) = (false, true, "GitHub en panne".into());
        }
        let (f, _) = dessiner(&mut fenetre, None);
        assert!(ou(&f, "GitHub en panne").is_some());
        let (_, recues) = dessiner(&mut fenetre, ou(&f, t!("Réessayer")));
        assert!(recues.iter().any(|a| matches!(a, Action::Catalogue)));
    }

    #[test]
    fn un_long_texte_saisi_ne_recouvre_pas_la_conversation() {
        let ctx = egui::Context::default();
        polices(&ctx);
        style(&ctx);
        let mut fenetre = fenetre_d_essai(App::nouvelle(crate::config::Config::defaut(PathBuf::from("."))));
        let (mut t, mut hauteur) = (0.0, 0.0);
        let mut mesurer = |texte: String| {
            fenetre.texte = texte;
            for _ in 0..5 {
                let _ = ctx.run(image(&mut t, 0.0), |ctx| {
                    hauteur = egui::TopBottomPanel::bottom("bas").show(ctx, |ui| fenetre.bas(ui, &mut Vec::new())).response.rect.height();
                });
            }
            hauteur
        };
        let vide = mesurer(String::new());
        let long = mesurer("une ligne collée\n".repeat(300));
        println!("saisie vide {vide}, longue {long}");
        assert!(vide < 130.0, "{vide}");
        assert!(long > 200.0 && long < 420.0, "{long}");
        assert_eq!(mesurer(String::new()), vide, "la zone redevient petite une fois vidée");
    }

    /// Une longue conversation, dessinée sans fenêtre : les blocs hors de la vue sont remplacés par un vide de même
    /// hauteur, la conversation ne doit donc pas changer de taille, et le dessin doit devenir plus rapide.
    #[test]
    fn une_longue_conversation_garde_sa_hauteur_et_se_dessine_plus_vite() {
        let ctx = egui::Context::default();
        polices(&ctx);
        style(&ctx);
        let mut app = App::nouvelle(crate::config::Config::defaut(PathBuf::from(".")));
        for i in 0..300 {
            app.ajouter(Bloc::Personne(format!("Demande {i}")));
            app.ajouter(Bloc::Texte(format!("## Titre {i}\n\nUn **long** texte avec du `code`. {}\n\n- un\n- deux\n\n```\nlet x = {i};\n```", "mot ".repeat(80))));
            app.ajouter(Bloc::Outil { id: i.to_string(), resume: "Lire(a.txt)".into(), etat: EtatOutil::Ok, apercu: "3 lignes".into(), vue: Vue::Rien });
        }
        let fenetre = fenetre_d_essai(app);
        let dessiner = || {
            let entree = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0))), ..Default::default() };
            let (mut hauteur, debut) = (0.0, Instant::now());
            let _ = ctx.run(entree, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| hauteur = fenetre.discussion(ui, &mut Vec::new()).0);
            });
            (hauteur, debut.elapsed())
        };
        dessiner(); // les polices se mettent en place
        fenetre.hauteurs.borrow_mut().clear();
        dessiner();
        fenetre.hauteurs.borrow_mut().clear();
        let (entiere, lent) = dessiner();
        dessiner();
        let (reduite, rapide) = dessiner();
        println!("hauteur {entiere} puis {reduite} ; {lent:?} puis {rapide:?}");
        assert!(entiere > 10_000.0);
        assert!((entiere - reduite).abs() < 2.0, "{entiere} puis {reduite}");
        assert!(rapide < lent, "{lent:?} puis {rapide:?}");
    }
}

#[cfg(test)]
mod essais_affichage {
    use eframe::egui;
    /// Une citation, une puce ou une ligne très longue reste dans la largeur de la fenêtre : elle passe à la ligne.
    #[test]
    fn un_long_texte_passe_a_la_ligne() {
        let long = "mot ".repeat(400);
        for debut in ["> ", "- ", "1. ", "", "# "] {
            let ctx = egui::Context::default();
            super::polices(&ctx);
            let mut largeur = 0.0;
            let entree = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 800.0))), ..Default::default() };
            let _ = ctx.run(entree, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        super::markdown(ui, &format!("{debut}{long}"));
                        largeur = ui.min_rect().width();
                    });
                });
            });
            assert!(largeur <= 600.0, "« {debut} » : {largeur}");
        }
    }

    /// Une image créée est lue, réduite pour l'aperçu et gardée ; un fichier absent ne casse rien.
    #[test]
    fn une_image_creee_donne_un_apercu() {
        let d = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("apercu");
        std::fs::create_dir_all(&d).unwrap();
        let chemin = d.join("grande.png");
        let (largeur, hauteur) = (3000usize, 10usize);
        let mut octets = Vec::new();
        {
            let mut e = png::Encoder::new(&mut octets, largeur as u32, hauteur as u32);
            e.set_color(png::ColorType::Rgb);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&[200u8, 10, 10].repeat(largeur * hauteur)).unwrap();
        }
        std::fs::write(&chemin, octets).unwrap();
        let image = super::lire_apercu(&chemin).expect("le PNG doit être lu");
        assert_eq!(image.size, [1000, 4], "un point sur trois");
        assert_eq!(image.pixels[0], egui::Color32::from_rgb(200, 10, 10));
        let ctx = egui::Context::default();
        let texture = super::texture_image(&ctx, &chemin).expect("l'aperçu doit être prêt");
        assert_eq!(texture.size(), [1000, 4]);
        assert!(super::texture_image(&ctx, &chemin).is_some(), "le second appel reprend l'aperçu gardé");
        assert!(super::texture_image(&ctx, &d.join("absente.png")).is_none());
    }
}
