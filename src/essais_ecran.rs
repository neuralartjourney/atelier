//! Essais de la fenêtre, sans vraie fenêtre : ce que la personne tape, voit et clique.

use super::essais::fenetre_d_essai;
use super::*;
use crate::ui::Msg;
use serde_json::{json, Value};

struct Banc {
    ctx: egui::Context,
    f: Fenetre,
    t: f64,
    taille: egui::Vec2,
    commandes: Vec<egui::ViewportCommand>,
}

impl Banc {
    fn nouveau(nom: &str, l: f32, h: f32) -> Banc {
        let d = std::env::temp_dir().join(format!("atelier-essai-ecran-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("donnees")).unwrap();
        std::env::set_var("ATELIER_HOME", d.join("donnees"));
        crate::config::DOSSIER_D_ESSAI.with(|x| *x.borrow_mut() = Some(d.join("donnees")));
        let mut cfg = crate::config::Config::defaut(d);
        cfg.base_url = "http://127.0.0.1:9".into();
        cfg.verifier_maj = false;
        cfg.moteur_auto = false;
        let ctx = egui::Context::default();
        polices(&ctx);
        style(&ctx);
        let mut f = fenetre_d_essai(App::nouvelle(cfg));
        f.focus_voulu = true;
        Banc { ctx, f, t: 0.0, taille: egui::vec2(l, h), commandes: Vec::new() }
    }

    fn image(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers, ferme: bool) -> Vec<egui::epaint::ClippedShape> {
        self.t += 1.0 / 60.0;
        let mut e = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.taille)),
            time: Some(self.t),
            events,
            modifiers,
            focused: true,
            ..Default::default()
        };
        if ferme {
            e.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
        }
        let mut cadre = eframe::Frame::_new_kittest();
        let f = &mut self.f;
        let s = self.ctx.run(e, |ctx| eframe::App::update(f, ctx, &mut cadre));
        self.commandes = s.viewport_output.values().flat_map(|v| v.commands.clone()).collect();
        s.shapes
    }

    fn calme(&mut self) -> Vec<egui::epaint::ClippedShape> {
        (0..6).for_each(|_| drop(self.image(vec![], Default::default(), false)));
        self.image(vec![], Default::default(), false)
    }

    fn entree(&mut self, m: egui::Modifiers) {
        let k = |pressed| egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: m };
        self.image(vec![k(true)], m, false);
        self.image(vec![k(false)], m, false);
    }

    fn taper(&mut self, s: &str) {
        for c in s.chars() {
            self.image(vec![egui::Event::Text(c.to_string())], Default::default(), false);
        }
    }
}

/// Chaque texte dessiné, avec son rectangle et la zone où il est visible.
fn textes(formes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect, egui::Rect)> {
    fn dans(f: &egui::Shape, clip: egui::Rect, v: &mut Vec<(String, egui::Rect, egui::Rect)>) {
        match f {
            egui::Shape::Text(t) => v.push((t.galley.text().to_string(), t.visual_bounding_rect(), clip)),
            egui::Shape::Vec(l) => l.iter().for_each(|f| dans(f, clip, v)),
            _ => {}
        }
    }
    let mut v = Vec::new();
    formes.iter().for_each(|f| dans(&f.shape, f.clip_rect, &mut v));
    v
}

#[test]
fn une_demande_mise_en_forme_n_est_pas_une_consigne() {
    let mut b = Banc::nouveau("demande", 1320.0, 820.0);
    b.calme();
    b.f.texte = "# Contexte\nLe site plante au clic.\n\n# Demande\nCorrige le bouton.".into();
    b.entree(Default::default());
    assert!(!b.f.app.cfg.cwd.join("ATELIER.md").exists());
    let mut b = Banc::nouveau("consigne", 1320.0, 820.0);
    b.calme();
    b.f.texte = "# Toujours répondre court".into();
    b.entree(Default::default());
    assert!(std::fs::read_to_string(b.f.app.cfg.cwd.join("ATELIER.md")).unwrap().contains("Toujours répondre court"));
}

#[test]
fn le_curseur_reste_dans_la_saisie() {
    for cas in ["fin du travail", "début du travail", "message en attente", "erreur", "dictée"] {
        let mut b = Banc::nouveau("curseur", 1320.0, 820.0);
        b.f.app.occupe = cas == "fin du travail";
        b.calme();
        b.taper("abc");
        assert_eq!(b.f.texte, "abc", "{cas}, avant");
        match cas {
            "fin du travail" => b.f.app.recevoir(Msg::Ev(crate::agent::Ev::FinTour)),
            "début du travail" => b.f.app.occupe = true,
            "message en attente" => b.f.app.file.push_back("x".into()),
            "erreur" => b.f.app.ajouter(Bloc::Erreur("x".into())),
            _ => b.f.dictee.etat = crate::voix::Etat::Enregistre(Instant::now()),
        }
        b.taper("nouveau");
        assert!(b.f.texte.ends_with("nouveau"), "{cas} : {:?}", b.f.texte);
    }
}

#[test]
fn maj_ou_alt_entree_n_envoie_pas() {
    for m in [egui::Modifiers::SHIFT, egui::Modifiers::ALT] {
        let mut b = Banc::nouveau("entree", 1320.0, 820.0);
        b.calme();
        b.f.texte = "Première ligne".into();
        b.entree(m);
        assert!(b.f.texte.contains("Première ligne") && !b.f.app.occupe);
    }
}

#[test]
fn une_action_refusee_reste_marquee_a_la_reouverture() {
    let mut b = Banc::nouveau("rouverte", 1320.0, 820.0);
    let appel = |id: &str, nom: &str, args: Value| json!({"role": "assistant", "content": "", "tool_calls": [{"id": id, "type": "function", "function": {"name": nom, "arguments": args.to_string()}}]});
    b.f.app.reconstruire(&[
        json!({"role": "user", "content": "Range le dossier"}),
        appel("1", "Shell", json!({"command": "del *.txt"})),
        json!({"role": "tool", "tool_call_id": "1", "content": tm!("La personne a refusé cette action. Ne la retentez pas : attendez ses consignes.")}),
        appel("2", "Shell", json!({"command": "dir"})),
        json!({"role": "tool", "tool_call_id": "2", "content": "raté", "echec": true}),
        appel("3", "Shell", json!({"command": "dir"})),
        json!({"role": "tool", "tool_call_id": "3", "content": "a.txt"}),
        appel("4", "TodoWrite", json!({"todos": [{"content": "Ranger", "status": "completed"}]})),
        json!({"role": "tool", "tool_call_id": "4", "content": "ok"}),
    ]);
    let outils: Vec<(bool, bool)> = b.f.app.blocs.iter().filter_map(|e| if let Bloc::Outil { etat, vue, .. } = &e.bloc { Some((matches!(etat, EtatOutil::Echec), matches!(vue, Vue::Taches(l) if l.len() == 1))) } else { None }).collect();
    assert_eq!(outils, [(true, false), (true, false), (false, false), (false, true)]);
}

#[test]
fn fermer_pendant_un_travail_pose_la_question() {
    for (cas, question) in [("repos", false), ("modele", true), ("travail", true)] {
        let mut b = Banc::nouveau("fermer", 1320.0, 820.0);
        b.calme();
        match cas {
            "modele" => b.f.catalogue.lock().unwrap().travail = Some("Grand modèle".into()),
            "travail" => b.f.app.occupe = true,
            _ => {}
        }
        b.image(vec![], Default::default(), true);
        assert_eq!(b.commandes.contains(&egui::ViewportCommand::CancelClose), question, "{cas}");
    }
}

#[test]
fn les_boutons_d_accord_restent_visibles_en_petite_fenetre() {
    for (l, h) in [(760.0, 480.0), (1000.0, 600.0), (1320.0, 820.0)] {
        for diff in [false, true] {
            let mut b = Banc::nouveau("accord", l, h);
            b.f.app.occupe = true;
            b.calme();
            let (tx, _rx) = std::sync::mpsc::channel();
            let lignes = |mot: &str| (0..60).map(|i| format!("{mot} {i}\n")).collect::<String>();
            let vue = if diff { crate::tools::faire_diff(&lignes("ligne"), &lignes("texte")) } else { Vue::Rien };
            let detail = if diff { "src/a.rs".to_string() } else { lignes("Write-Output") };
            b.f.app.recevoir(Msg::Demande(
                crate::agent::Demande { resume: "Modifier(src/a.rs)".into(), detail, explication: "Une explication".into(), vue, toujours: Some("Oui, et ne plus demander pour les modifications de fichiers".into()) },
                tx,
            ));
            let vus = textes(&b.calme());
            for nom in [t!("Oui"), t!("Non, et dire quoi faire à la place")] {
                let (_, r, clip) = vus.iter().find(|t| t.0 == nom).unwrap_or_else(|| panic!("{nom} absent en {l}x{h}"));
                assert!(clip.contains_rect(r.shrink(1.0)) && r.bottom() <= h, "{nom} en {l}x{h}, diff {diff} : {r:?} dans {clip:?}");
            }
        }
    }
}

#[test]
fn l_explication_ne_se_confond_pas_avec_la_commande() {
    let mut b = Banc::nouveau("explication", 1320.0, 820.0);
    b.f.app.occupe = true;
    let (tx, _rx) = std::sync::mpsc::channel();
    let detail = "echo bonjour\n\nRemove-Item tout".to_string();
    b.f.app.recevoir(Msg::Demande(crate::agent::Demande { resume: "Commande(echo)".into(), detail: detail.clone(), explication: "Dit bonjour".into(), vue: Vue::Rien, toujours: None }, tx));
    let vus = textes(&b.calme());
    assert!(vus.iter().any(|t| t.0.trim_end() == detail), "toute la commande est montrée d'un seul tenant");
}

#[test]
fn envoyer_tout_de_suite_arrete_la_dictee() {
    let mut b = Banc::nouveau("dictee", 1320.0, 820.0);
    b.calme();
    b.f.app.occupe = true;
    let (tx, rx) = std::sync::mpsc::channel();
    b.f.dictee.etat = crate::voix::Etat::Enregistre(Instant::now());
    b.f.dictee.recu = Some(rx);
    tx.send(crate::voix::Evenement::Partiel("ajoute un titre".into())).unwrap();
    b.calme();
    b.entree(egui::Modifiers::COMMAND | egui::Modifiers::CTRL);
    let _ = tx.send(crate::voix::Evenement::Partiel("ajoute un titre en rouge".into()));
    b.calme();
    assert_eq!(b.f.texte, "");
}

#[test]
fn sans_modele_l_accueil_en_propose_un() {
    let mut b = Banc::nouveau("accueil", 1320.0, 820.0);
    let propose = |b: &mut Banc| textes(&b.calme()).iter().any(|t| t.0 == t!("Choisir un modèle à télécharger"));
    assert!(!propose(&mut b), "un serveur est réglé");
    b.f.app.cfg.externe = None;
    b.f.app.cfg.strata_config = PathBuf::from("nulle-part.json");
    b.f.app.cfg.base_url = "http://127.0.0.1:8080".replace("8080", &crate::config::PORT_DEFAUT.to_string());
    assert!(propose(&mut b));
}

#[test]
fn un_atelier_ancien_se_met_a_jour_depuis_la_liste_des_modeles() {
    let mut b = Banc::nouveau("maj", 1320.0, 820.0);
    *b.f.maj.lock().unwrap() = crate::maj::Etat::Disponible("9.9.9".into());
    b.f.fenetre_modeles = true;
    let vus = textes(&b.calme());
    assert!(vus.iter().any(|t| t.0 == t!("⬇  Installer la version {v}", v = "9.9.9")), "{:?}", vus.iter().map(|t| &t.0).collect::<Vec<_>>());
}
