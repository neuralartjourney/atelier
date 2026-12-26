use super::*;
use super::super::essais::{fenetre_d_essai, ou_est};
use crate::images::essais::{faux_serveur, petit_png};
use crate::videos::essais::{reponses, RENDU};

fn dossier(nom: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join(nom);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // jamais dans les données de la personne qui lance les essais
    std::env::set_var("ATELIER_HOME", d.join("donnees"));
    std::fs::create_dir_all(d.join("donnees")).unwrap();
    d
}

/// Une fenêtre sans écran, que l'on dessine et que l'on touche.
struct Banc {
    ctx: egui::Context,
    f: Fenetre,
    t: f64,
}

impl Banc {
    fn nouveau(cfg: Config) -> Banc {
        let ctx = egui::Context::default();
        polices(&ctx);
        style(&ctx);
        Banc { f: fenetre_d_essai(App::nouvelle(cfg)), ctx, t: 0.0 }
    }

    fn dessiner(&mut self, events: Vec<egui::Event>) -> (Vec<egui::epaint::ClippedShape>, Vec<Action>) {
        self.t += 1.0 / 60.0;
        let mut actions = Vec::new();
        let entree = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0))), time: Some(self.t), events, ..Default::default() };
        let Fenetre { studio, app, .. } = &mut self.f;
        let sortie = self.ctx.run(entree, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| studio.dessiner(ui, app, &mut actions));
        });
        (sortie.shapes, actions)
    }

    fn voit(&mut self, texte: &str) -> Option<egui::Pos2> {
        (0..4).for_each(|_| drop(self.dessiner(Vec::new())));
        ou_est(&self.dessiner(Vec::new()).0, texte)
    }

    fn cliquer(&mut self, texte: &str) -> Vec<Action> {
        let ici = self.voit(texte).unwrap_or_else(|| panic!("« {texte} » n'est pas à l'écran"));
        let bouton = |pressed| egui::Event::PointerButton { pos: ici, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.dessiner(vec![egui::Event::PointerMoved(ici)]);
        self.dessiner(vec![bouton(true)]);
        self.dessiner(vec![bouton(false)]).1
    }

    /// Laisse la fenêtre répondre au fil qui fait le film, jusqu'à ce que `pret` soit vrai.
    fn jusqu_a(&mut self, pret: impl Fn(&Fenetre) -> bool) {
        let limite = Instant::now() + Duration::from_secs(20);
        while !pret(&self.f) {
            assert!(Instant::now() < limite, "rien ne vient : {}", self.f.studio.suivi().ligne);
            while let Ok(m) = self.f.app.rx_msg.try_recv() {
                self.f.app.recevoir(m);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Jusqu'à la fin du film.
    fn attendre(&mut self) {
        self.jusqu_a(|f| !f.app.carte_prise);
    }
}

#[test]
fn la_page_conduit_de_l_image_au_bouton() {
    let d = dossier("page-video-boutons");
    let mut cfg = Config::defaut(d.clone());
    cfg.image_url = Some(faux_serveur(Default::default(), reponses(RENDU)));
    let mut b = Banc::nouveau(cfg);
    b.f.appliquer(&b.ctx.clone(), Action::Video);
    b.jusqu_a(|f| f.studio.suivi().outils.is_some());
    // sans image, le bouton attend et dit pourquoi
    assert!(b.voit(t!("Choisissez d'abord une image.")).is_some());
    assert!(b.cliquer(t!("Créer la vidéo")).is_empty());
    assert!(matches!(b.cliquer(t!("Cliquez pour choisir une image")).as_slice(), [Action::ImageDeDepart]));
    // un fichier qui n'est pas une image est refusé avec ses mots, une image est montrée
    std::fs::write(d.join("notes.txt"), "a").unwrap();
    std::fs::write(d.join("Bateau.PNG"), petit_png()).unwrap();
    b.f.recevoir_fichiers(vec![d.join("notes.txt")], &b.ctx.clone());
    assert!(b.f.studio.image.is_none() && b.f.studio.suivi().erreur.is_some());
    b.f.recevoir_fichiers(vec![d.join("notes.txt"), d.join("Bateau.PNG")], &b.ctx.clone());
    assert!(b.f.studio.image == Some(d.join("Bateau.PNG")) && b.f.studio.suivi().erreur.is_none());
    b.jusqu_a(|f| f.studio.suivi().apercu.is_some());
    assert!(b.voit(&t!("{nom} · cliquez sur l'image pour en changer", nom = "Bateau.PNG")).is_some());
    assert_eq!(cfg!(windows), matches!(&b.f.studio.dessin, Some((_, Some(_)))), "l'aperçu");
    // les deux modèles sont là : le grand est pris d'office, l'autre se choisit
    assert!(b.voit("Wan 2.2 14B").is_some());
    b.cliquer(t!("Petit"));
    assert_eq!(b.f.studio.modele, Some("Wan 2.2 5B"));
    b.cliquer(&t!("{s} s", s = 5));
    assert_eq!(b.f.studio.secondes, 5);
    assert!(matches!(b.cliquer(t!("Créer la vidéo")).as_slice(), [Action::CreerVideo]));
    // un film déjà fait avec ce modèle : la page dit combien de temps compter, à la minute près
    assert!(b.voit(t!("Compter plusieurs minutes. La carte graphique tourne à fond : pas de jeu pendant ce temps.")).is_some());
    b.f.studio.suivi().films = vec![Film { fichier: d.join("a.mp4"), affiche: None, description: "a".into(), secondes: 5.0, largeur: 864, hauteur: 480, modele: "Wan 2.2 5B".into(), faite_en: 610 }];
    assert!(b.voit(&t!("Compter environ {duree}. La carte graphique tourne à fond : pas de jeu pendant ce temps.", duree = t!("{n} min", n = 10))).is_some());
    assert_eq!([4, 65, 89, 90, 149, 151].map(environ), ["10 s", "70 s", "90 s", "2 min", "2 min", "3 min"]);
    // l'assistant travaille : la vidéo attend son tour
    b.f.app.occupe = true;
    assert!(b.cliquer(t!("Créer la vidéo")).is_empty());
    assert!(matches!(b.cliquer(t!("Revenir à la conversation")).as_slice(), [Action::Video]));
}

#[test]
fn un_film_se_fait_depuis_la_page_et_le_modele_de_texte_revient() {
    let d = dossier("page-video-film");
    std::fs::write(d.join("depart.png"), petit_png()).unwrap();
    let recues = Arc::new(Mutex::new(Vec::new()));
    let mut cfg = Config::defaut(d.clone());
    cfg.image_url = Some(faux_serveur(recues.clone(), reponses(RENDU)));
    let mut b = Banc::nouveau(cfg);
    let ctx = b.ctx.clone();
    b.f.studio.ouvrir(&b.f.app.cfg, &ctx);
    b.f.studio.dossier = d.join("films");
    b.f.studio.poser(&[d.join("depart.png")], &ctx);
    (b.f.studio.texte, b.f.studio.secondes, b.f.studio.fine) = ("L'été, le bateau avance".to_string(), 2, true);
    // un petit programme joue le modèle de texte lancé par Atelier
    if cfg!(windows) {
        let muet: crate::moteur::SurLigne = Arc::new(|_| {});
        let commande = ["ping", "-n", "60", "127.0.0.1"].map(String::from);
        b.f.app.moteur = Some(crate::moteur::lancer_programme(&commande, None, "faux.log", false, &muet).unwrap());
    }
    b.f.appliquer(&ctx, Action::CreerVideo);
    assert!(b.f.studio.en_cours().is_some() && b.f.app.carte_prise);
    // pendant ce temps : pas de second film, aucun moteur lancé, et un message attend son tour
    b.f.appliquer(&ctx, Action::CreerVideo);
    b.f.app.lancer_moteur();
    assert!(!b.f.app.en_demarrage());
    b.f.app.saisie.mettre("Bonjour");
    b.f.app.valider();
    b.f.app.appliquer_sante(None);
    assert!(b.f.app.file.iter().eq(["Bonjour"]) && !b.f.app.occupe);
    assert!(b.voit(t!("Arrêter")).is_some());
    b.attendre();
    assert!(b.f.app.moteur.is_none() && b.f.app.en_demarrage(), "le modèle de texte repart après le film");
    let s = b.f.studio.suivi();
    assert!(s.debut.is_none() && s.erreur.is_none() && s.nouveau, "{:?}", s.erreur);
    let film = s.films[0].clone();
    drop(s);
    let nom = film.fichier.file_name().unwrap().to_string_lossy().to_string();
    assert!(film.fichier.starts_with(d.join("films")) && nom.starts_with("l-ete-le-bateau-avance-20") && nom.ends_with(".mp4") && film.fichier.is_file(), "{nom}");
    assert_eq!((film.secondes, film.largeur, film.hauteur, film.modele.as_str()), (2.0, 848, 480, "Wan 2.2 14B"));
    assert!(film.affiche.as_ref().is_some_and(|a| a.is_file()));
    // la consigne, la durée et la finesse de la page sont celles que ComfyUI a reçues, une seule fois
    let envois: Vec<serde_json::Value> = recues.lock().unwrap().iter().filter_map(|r| r.strip_prefix("/prompt ")).map(|r| serde_json::from_str(r).unwrap()).collect();
    assert_eq!(envois.len(), 1);
    assert_eq!(envois[0]["prompt"]["voulu"]["inputs"]["text"], "L'été, le bateau avance");
    let scene = &envois[0]["prompt"]["scene"]["inputs"];
    assert_eq!((scene["length"].as_u64(), scene["width"].as_u64()), (Some(33), Some(960)));
    // le bouton de gauche l'annonce jusqu'à ce que la page l'ait montré, puis ne le répète plus
    assert_eq!(b.f.studio.a_voir(), Some(true));
    // le film se voit sur la page, et un clic le lit
    assert!(b.voit(t!("Votre vidéo est prête : cliquez dessus pour la lire.")).is_some());
    assert!(b.voit("L'été, le bateau avance").is_some());
    assert_eq!(b.f.studio.a_voir(), None);
}

#[test]
fn un_film_impossible_est_dit_et_un_arret_n_est_pas_une_erreur() {
    let d = dossier("page-video-erreurs");
    std::fs::write(d.join("faux.png"), "pas une image").unwrap();
    std::fs::write(d.join("vraie.png"), petit_png()).unwrap();
    let mut cfg = Config::defaut(d.clone());
    // un serveur qui ne finit jamais son travail
    cfg.image_url = Some(faux_serveur(Default::default(), |chemin, fois| if chemin.starts_with("/history") { ("application/json", b"{}".to_vec()) } else { reponses(RENDU)(chemin, fois) }));
    let mut b = Banc::nouveau(cfg);
    let ctx = b.ctx.clone();
    b.f.studio.ouvrir(&b.f.app.cfg, &ctx);
    b.f.studio.dossier = d.join("films");
    b.f.studio.poser(&[d.join("faux.png")], &ctx);
    b.f.appliquer(&ctx, Action::CreerVideo);
    b.attendre();
    assert!(b.f.studio.suivi().erreur.as_ref().is_some_and(|e| e.contains("faux.png")));
    assert!(!b.f.app.en_demarrage(), "aucun modèle de texte n'était lancé : aucun ne part");
    assert_eq!(b.f.studio.a_voir(), Some(false));
    b.f.studio.poser(&[d.join("vraie.png")], &ctx);
    b.f.appliquer(&ctx, Action::CreerVideo);
    b.jusqu_a(|f| f.studio.suivi().ligne.starts_with("création"));
    b.f.appliquer(&ctx, Action::ArreterVideo);
    b.attendre();
    let s = b.f.studio.suivi();
    assert!(s.erreur.is_none() && s.films.is_empty() && !s.nouveau, "{:?}", s.erreur);
    drop(s);
    assert_eq!(b.f.studio.a_voir(), None);
    assert!(!d.join("films").exists());
}

#[test]
fn ce_qui_manque_est_dit_des_l_ouverture() {
    let d = dossier("page-video-manque");
    let mut b = Banc::nouveau(Config::defaut(d.clone()));
    b.f.studio.suivi().outils = Some(videos::Outils::default());
    b.f.studio.image = Some(d.join("a.png"));
    assert!(b.voit(t!("Ouvrir le guide")).is_some());
    assert!(b.cliquer(t!("Créer la vidéo")).is_empty());
    b.f.studio.suivi().outils = Some(videos::Outils { moteur: true, sans_modele: true, ..Default::default() });
    assert!(b.voit(t!("Ouvrir le guide")).is_some());
    b.f.studio.suivi().outils = Some(videos::Outils { moteur: true, ..Default::default() });
    assert!(b.voit(t!("Ouvrir le guide")).is_none());
}

#[test]
fn ce_qui_manque_s_installe_depuis_la_page() {
    let d = dossier("page-video-installation");
    // un ComfyUI à qui il ne manque qu'une pièce du petit modèle
    for f in ["main.py", "models/diffusion_models/wan2.2_ti2v_5B_fp16.safetensors", "models/text_encoders/umt5_xxl_fp8_e4m3fn_scaled.safetensors"] {
        let f = d.join("ComfyUI").join(f);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, "x").unwrap();
    }
    let mut cfg = Config::defaut(d.clone());
    (cfg.image_cmd, cfg.image_cwd) = (Some(["python.exe", "main.py", "--port", "1"].map(String::from).into()), Some(d.join("ComfyUI")));
    let mut b = Banc::nouveau(cfg.clone());
    b.f.appliquer(&b.ctx.clone(), Action::Video);
    b.jusqu_a(|f| f.studio.suivi().installation.proposition.is_some());
    assert!(b.voit(t!("ComfyUI est là, mais Atelier n'y trouve pas de modèle vidéo entier. Il peut en installer un.")).is_some());
    // ce ComfyUI est à la personne : pas de second, et rien à déplacer
    assert!(b.voit(t!("J'ai déjà ComfyUI…")).is_none());
    // un mauvais dossier montré se dit sur la page, sans passer pour une installation arrêtée
    let inconnu = format!("✗  {}", t!("ComfyUI n'a pas été reconnu dans ce dossier : montrez celui qui contient « main.py » et « models », ou suivez le guide."));
    b.f.studio.comfyui_inconnu();
    assert!(b.voit(&inconnu).is_some() && b.f.studio.titre().0 == t!("▶  Créer une vidéo"));
    // la page se rouvre : le message s'en va (et l'essai attend que le disque soit relu)
    b.f.studio.suivi().installation.proposition = None;
    b.f.studio.ouvrir(&cfg, &b.ctx.clone());
    b.jusqu_a(|f| f.studio.suivi().installation.proposition.is_some());
    assert!(b.voit(&inconnu).is_none());
    b.f.studio.suivi().installation.proposition = Some(installation::essais::petite(&cfg));
    // selon l'ordinateur où passent ces essais, c'est l'un ou l'autre qui est conseillé
    for c in &mut b.f.studio.suivi().installation.proposition.as_mut().unwrap().choix {
        c.conseille = c.modele == videos::WAN14;
    }
    assert!(b.voit(&t!("{nom} · conseillé ici", nom = t!("Grand"))).is_some());
    b.cliquer(t!("Petit"));
    assert_eq!(b.f.studio.a_installer, Some(videos::WAN5));
    assert!(matches!(b.cliquer(&t!("⬇  Télécharger et installer · {taille} Go", taille = "0.0")).as_slice(), [Action::InstallerVideo]));
    // l'avancement, puis l'arrêt
    {
        let mut s = b.f.studio.suivi();
        s.installation.debut = Some(Instant::now());
        s.installation.avance = Avance { quoi: "gros fichier".into(), fait: 10 << 30, total: 40 << 30, debit: 10_000_000.0 };
    }
    assert!(b.f.studio.occupe() && b.f.studio.titre().0 == t!("⬇  Installation vidéo · {part} %", part = 25));
    let ligne = format!("{} · {}", t!("{fait} Go sur {total}", fait = "10", total = "40"), t!("{debit} Mo/s · encore {duree} environ", debit = "10", duree = environ(3221)));
    assert!(b.voit(&ligne).is_some() && b.voit("gros fichier").is_some());
    assert!(matches!(b.cliquer(t!("Arrêter")).as_slice(), [Action::ArreterInstallationVideo]));
    b.f.studio.suivi().installation.debut = None;
    // pour de bon : la pièce arrive, la page passe d'elle-même au film
    b.f.appliquer(&b.ctx.clone(), Action::InstallerVideo);
    b.jusqu_a(|f| !f.studio.occupe());
    assert_eq!(b.f.studio.suivi().installation.erreur, None);
    assert_eq!(std::fs::read(d.join("ComfyUI/models/vae/wan2.2_vae.safetensors")).unwrap(), b"petit");
    assert!(b.voit(t!("Tout est installé : choisissez une image.")).is_some());
    assert_eq!(b.f.studio.modele(&b.f.app), Some(videos::WAN5));
    // une erreur d'avant ne reste pas quand tout est là
    b.f.studio.suivi().installation.erreur = Some("panne".into());
    assert!(b.f.studio.titre().0 == t!("▶  L'installation s'est arrêtée"));
    b.f.studio.ouvrir(&cfg, &b.ctx.clone());
    b.jusqu_a(|f| f.studio.suivi().installation.erreur.is_none());
    b.f.studio.image = Some(d.join("a.png"));
    assert!(matches!(b.cliquer(t!("Créer la vidéo")).as_slice(), [Action::CreerVideo]));
    assert!(b.voit(t!("Tout est installé : choisissez une image.")).is_none());
}

/// Essai réel, hors de la série ordinaire : tout installer comme chez quelqu'un qui n'a rien, puis faire un film, depuis la page.
/// ATELIER_ESSAI_SOURCE : un serveur qui a les fichiers de GitHub et de Hugging Face ; ATELIER_ESSAI_OU : un dossier vide où
/// installer ; ATELIER_ESSAI_IMAGE : l'image de départ (absente : pas de film) ; ATELIER_ESSAI_ARRET : s'arrêter une fois
/// après tant d'octets ; ATELIER_ESSAI_PETIT : prendre le petit modèle, quel que soit le conseil.
/// `cargo test tout_installer -- --ignored --nocapture`
#[test]
#[ignore]
fn tout_installer_puis_faire_un_film() {
    let essai = |nom: &str| std::env::var(nom).unwrap_or_else(|_| panic!("{nom} manque"));
    let d = dossier("page-video-reelle");
    crate::config::retenir_installation_video(Some(Path::new(&essai("ATELIER_ESSAI_OU"))), None);
    let mut b = Banc::nouveau(Config::defaut(d.clone()));
    b.f.studio.a_installer = std::env::var("ATELIER_ESSAI_PETIT").is_ok().then_some(videos::WAN5);
    let depart = Instant::now();
    let heure = |quoi: &str| println!("[{:>4} s] {quoi}", depart.elapsed().as_secs());
    b.f.appliquer(&b.ctx.clone(), Action::Video);
    b.jusqu_a(|f| f.studio.suivi().installation.proposition.is_some());
    let arret: u64 = std::env::var("ATELIER_ESSAI_ARRET").map_or(u64::MAX, |v| v.parse().unwrap());
    let mut arrets = 0;
    loop {
        let p = b.f.studio.suivi().installation.proposition.take().expect("il manque encore quelque chose");
        heure(&format!("{} ; {:?}", p.dossier.display(), p.choix.iter().map(|c| (c.modele, c.reste, c.commence, c.conseille)).collect::<Vec<_>>()));
        b.f.studio.suivi().installation.proposition = Some(installation::essais::depuis(p, &essai("ATELIER_ESSAI_SOURCE")));
        b.f.appliquer(&b.ctx.clone(), Action::InstallerVideo);
        assert!(b.f.studio.occupe(), "l'installation ne part pas : {:?}", b.f.studio.suivi().installation.proposition);
        let mut avant = String::new();
        while b.f.studio.occupe() {
            while let Ok(m) = b.f.app.rx_msg.try_recv() {
                b.f.app.recevoir(m);
            }
            let a = b.f.studio.suivi().installation.avance.clone();
            let quoi = a.quoi.split(" · ").next().unwrap_or("").to_string() + a.quoi.split(" · ").nth(1).filter(|_| a.debit > 0.0).unwrap_or("");
            if quoi != avant {
                heure(&format!("{:.1} Go : {}", a.fait as f64 / 1e9, a.quoi));
                avant = quoi;
            }
            if arrets == 0 && a.fait > arret {
                arrets += 1;
                b.f.appliquer(&b.ctx.clone(), Action::ArreterInstallationVideo);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let (erreur, finie) = {
            let s = b.f.studio.suivi();
            (s.installation.erreur.clone(), s.installation.finie)
        };
        heure(&format!("finie : {finie}, erreur : {erreur:?}"));
        assert_eq!(erreur, None);
        if finie {
            break;
        }
    }
    while let Ok(m) = b.f.app.rx_msg.try_recv() {
        b.f.app.recevoir(m);
    }
    assert!(b.voit(t!("Tout est installé : choisissez une image.")).is_some());
    println!("{}", std::fs::read_to_string(crate::config::dossier_appli().join("settings.json")).unwrap());
    // la page conduit au film, avec les réglages que l'installation vient d'écrire
    let Ok(image) = std::env::var("ATELIER_ESSAI_IMAGE") else { return };
    b.f.studio.poser(&[image.into()], &b.ctx.clone());
    (b.f.studio.secondes, b.f.studio.dossier) = (2, d.join("films"));
    b.f.appliquer(&b.ctx.clone(), Action::CreerVideo);
    assert!(b.f.studio.en_cours().is_some(), "le film ne part pas");
    let mut avant = String::new();
    while b.f.studio.en_cours().is_some() {
        while let Ok(m) = b.f.app.rx_msg.try_recv() {
            b.f.app.recevoir(m);
        }
        let ligne = b.f.studio.suivi().ligne.clone();
        let quoi = ligne.rsplit_once(" · ").map_or(ligne.clone(), |(q, _)| q.to_string());
        if quoi != avant {
            heure(&ligne);
            avant = quoi;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let s = b.f.studio.suivi();
    assert_eq!(s.erreur, None);
    heure(&format!("{:?}", s.films.first()));
    assert!(s.films[0].fichier.is_file());
}

#[test]
fn les_durees_longues_se_disent_en_heures() {
    assert_eq!([5369, 5371, 18_000].map(environ), [t!("{n} min", n = 89), t!("{h} h {m} min", h = 1, m = 30), t!("{h} h {m} min", h = 5, m = 0)]);
}
