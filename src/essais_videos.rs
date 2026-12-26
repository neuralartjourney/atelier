use super::*;
use crate::images::essais::{faux_serveur, petit_png};
use std::sync::Mutex;

/// Un PNG d'une taille donnée, réduit à son en-tête : assez pour en lire la taille.
fn entete_png(l: u32, h: u32) -> Vec<u8> {
    let mut o = petit_png();
    o[16..20].copy_from_slice(&l.to_be_bytes());
    o[20..24].copy_from_slice(&h.to_be_bytes());
    o
}

/// Un JPEG réduit à ses segments de tête. `sens` : la marque d'orientation de l'appareil photo.
fn entete_jpeg(l: u16, h: u16, sens: Option<u16>) -> Vec<u8> {
    let mut o = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0];
    if let Some(n) = sens {
        let mut exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x02".to_vec();
        exif.extend([0x01, 0x00, 0, 3, 0, 0, 0, 1, 0, 9, 0, 0]); // une autre marque d'abord
        exif.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, n as u8, 0, 0]);
        o.extend([0xFF, 0xE1]);
        o.extend((exif.len() as u16 + 2).to_be_bytes());
        o.extend(exif);
    }
    o.extend([0xFF, 0xC4, 0, 4, 0, 0, 0xFF, 0xC0, 0, 11, 8]);
    o.extend(h.to_be_bytes());
    o.extend(l.to_be_bytes());
    o.extend([1, 1, 0x11, 0]);
    o
}

fn dossier(nom: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join(nom);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn noms(liste: &[&str]) -> Vec<String> {
    liste.iter().map(|s| s.to_string()).collect()
}

fn tout_connu() -> Connus {
    Connus {
        modeles: noms(&["wan2.2_ti2v_5B_fp16.safetensors", "wan2.2_i2v_high_noise_14B_fp8_scaled.safetensors", "wan2.2_i2v_low_noise_14B_fp8_scaled.safetensors"]),
        loras: noms(&["wan2.2_i2v_lightx2v_4steps_lora_v1_high_noise.safetensors", "wan2.2_i2v_lightx2v_4steps_lora_v1_low_noise.safetensors"]),
        vaes: noms(&["wan2.2_vae.safetensors", "wan_2.1_vae.safetensors"]),
        textes: noms(&["clip_l.safetensors", "umt5_xxl_fp8_e4m3fn_scaled.safetensors"]),
    }
}

fn demande(image: PathBuf) -> Demande {
    Demande { image, description: "The boat drifts \"slowly\"".to_string(), secondes: 4.0, graine: 7 }
}

#[test]
fn la_taille_d_une_image_se_lit_dans_son_en_tete() {
    assert_eq!(taille_image(&entete_png(1024, 768)), Some((1024, 768)));
    assert_eq!(taille_image(&entete_jpeg(4000, 3000, None)), Some((4000, 3000)));
    // une photo de téléphone tenue debout : rangée couchée, vue debout
    assert_eq!(taille_image(&entete_jpeg(4000, 3000, Some(6))), Some((3000, 4000)));
    assert_eq!([None, Some(1), Some(3), Some(6), Some(9)].map(|s| sens_de_la_photo(&entete_jpeg(4000, 3000, s))), [1, 1, 3, 6, 1]);
    assert_eq!(sens_de_la_photo(&entete_png(10, 10)), 1);
    assert_eq!(taille_image(&entete_jpeg(4000, 3000, Some(3))), Some((4000, 3000)));
    assert_eq!(taille_image(b"GIF89a\x40\x01\xF0\x00"), Some((320, 240)));
    let mut bmp = b"BM".to_vec();
    bmp.resize(18, 0);
    bmp.extend(640i32.to_le_bytes());
    bmp.extend((-480i32).to_le_bytes());
    assert_eq!(taille_image(&bmp), Some((640, 480)));
    let webp = |genre: &[u8], suite: &[u8]| [b"RIFF\0\0\0\0WEBP", genre, &[0, 0, 0, 0], suite].concat();
    assert_eq!(taille_image(&webp(b"VP8X", &[0, 0, 0, 0, 0x7F, 0x07, 0, 0x37, 0x04, 0])), Some((1920, 1080)));
    assert_eq!(taille_image(&webp(b"VP8 ", &[0, 0, 0, 0x9D, 0x01, 0x2A, 0x20, 0x03, 0x58, 0x02])), Some((800, 600)));
    let bits: u32 = 799 | (599 << 14);
    assert_eq!(taille_image(&webp(b"VP8L", &[&[0x2F][..], &bits.to_le_bytes()].concat())), Some((800, 600)));
    for mauvais in [&b"<html>"[..], b"", &[0xFF, 0xD8], &[0x89, b'P', b'N', b'G']] {
        assert_eq!(taille_image(mauvais), None);
    }
}

#[test]
fn le_film_garde_les_proportions_de_l_image() {
    assert_eq!(taille_video(1024, 1024, 480, 16), (640, 640));
    assert_eq!(taille_video(1920, 1080, 480, 16), (848, 480));
    assert_eq!(taille_video(1080, 1920, 480, 16), (480, 848));
    assert_eq!(taille_video(1920, 1080, 720, 16), (1280, 720));
    assert_eq!(taille_video(1920, 1080, 480, 32), (864, 480));
    // une bande très large est ramenée à une forme que le modèle sait faire
    let (l, h) = taille_video(5120, 1440, 480, 16);
    assert!(l % 16 == 0 && h % 16 == 0 && l as f64 / h as f64 <= 2.6, "{l} x {h}");
}

#[test]
fn le_nombre_d_images_suit_la_duree() {
    assert_eq!(nombre_d_images(3.0, 16, 81), 49);
    assert_eq!(nombre_d_images(5.0, 16, 81), 81);
    assert_eq!(nombre_d_images(5.0, 24, 121), 121);
    assert_eq!(nombre_d_images(2.5, 16, 81), 41);
    assert_eq!(nombre_d_images(60.0, 16, 81), 81);
}

#[test]
fn la_demande_est_lue_et_le_film_reste_dans_le_dossier_de_travail() {
    let d = dossier("videos-demande");
    std::fs::write(d.join("chat.png"), entete_png(640, 480)).unwrap();
    let cfg = Config::defaut(d.clone());
    assert!(lire_demande(&cfg, &json!({"prompt": "run"})).unwrap_err().contains("image"));
    assert!(lire_demande(&cfg, &json!({"image": "chat.png"})).unwrap_err().contains("prompt"));
    assert!(lire_demande(&cfg, &json!({"image": "absent.png", "prompt": "run"})).unwrap_err().contains("absent.png"));
    let (lue, chemin) = lire_demande(&cfg, &json!({"image": "chat.png", "prompt": " the cat runs ", "seconds": "4,5", "seed": 9})).unwrap();
    assert_eq!(lue, Demande { image: d.join("chat.png"), description: "the cat runs".to_string(), secondes: 4.5, graine: 9 });
    assert!(chemin.starts_with(d.join("videos")) && chemin.extension().unwrap() == "mp4");
    assert_eq!(lire_demande(&cfg, &json!({"image": "chat.png", "prompt": "run", "seconds": 90})).unwrap().0.secondes, 5.0);
    assert_eq!(lire_demande(&cfg, &json!({"image": "chat.png", "prompt": "run"})).unwrap().0.secondes, 3.0);
    assert!(lire_demande(&cfg, &json!({"image": "chat.png", "prompt": "run", "file_path": "../ailleurs.mp4"})).is_err());
    // un film déjà là n'est pas écrasé
    std::fs::write(d.join("film.mp4"), b"x").unwrap();
    assert_eq!(lire_demande(&cfg, &json!({"image": "chat.png", "prompt": "run", "file_path": "film.avi"})).unwrap().1, d.join("film-2.mp4"));
    // l'accord montre l'image et la durée, pas du code
    let t = detail(&cfg, &json!({"image": "chat.png", "prompt": "the cat runs"}));
    assert!(t.starts_with("the cat runs\n\n") && t.contains("chat.png") && t.contains("3 s"), "{t}");
}

#[test]
fn la_recette_depend_des_modeles_presents() {
    let tout = tout_connu();
    let Ok(Recette::Wan14 { haut, bas, vite: Some((h, b)), vae, .. }) = choisir(&tout, None) else { panic!("le 14B d'abord") };
    assert!(haut.contains("high") && bas.contains("low") && h.contains("high") && b.contains("low") && vae == "wan_2.1_vae.safetensors");
    assert!(matches!(choisir(&tout, Some("5b")), Ok(Recette::Wan5 { .. })), "le réglage impose le petit");
    assert!(matches!(choisir(&tout, Some("14B")), Ok(Recette::Wan14 { .. })));
    // les noms d'un autre dépôt
    let autre = Connus { modeles: noms(&["Wan2_2-I2V-A14B-HIGH_fp8.safetensors", "Wan2_2-I2V-A14B-LOW_fp8.safetensors"]), loras: Vec::new(), ..tout_connu() };
    assert!(matches!(choisir(&autre, None), Ok(Recette::Wan14 { vite: None, .. })), "sans accélérateur : la recette longue");
    // un seul des deux modèles du 14B : le petit prend sa place
    let moitie = Connus { modeles: noms(&["wan2.2_i2v_high_noise_14B.safetensors", "wan2.2_ti2v_5B_fp16.safetensors"]), ..tout_connu() };
    assert!(matches!(choisir(&moitie, None), Ok(Recette::Wan5 { .. })));
    // ce qui manque est nommé ; le fichier de texte fait pour d'autres nœuds ne compte pas
    for textes in [Vec::new(), noms(&["umt5-xxl-enc-bf16.safetensors"])] {
        assert!(choisir(&Connus { textes, ..tout_connu() }, None).unwrap_err().contains("umt5_xxl"));
    }
    assert!(choisir(&Connus::default(), None).unwrap_err().contains("Wan 2.2"));
}

/// Chaque nœud branché existe, dans les deux recettes et la recette sans accélérateur.
#[test]
fn les_graphes_se_tiennent() {
    let tout = tout_connu();
    let lente = Connus { loras: Vec::new(), ..tout_connu() };
    let d = demande(PathBuf::from("bateau.png"));
    for (r, etapes) in [(choisir(&tout, None).unwrap(), 4), (choisir(&lente, None).unwrap(), 20), (choisir(&tout, Some("5B")).unwrap(), 20)] {
        let g = graphe(&r, &d, "atelier/depart-7.png", (848, 480), 65);
        let noeuds = g.as_object().unwrap();
        for (nom, n) in noeuds {
            for (entree, v) in n["inputs"].as_object().unwrap() {
                if let Some([source, _]) = v.as_array().map(Vec::as_slice) {
                    assert!(noeuds.contains_key(source.as_str().unwrap()), "{nom}.{entree} vient d'un nœud absent : {source}");
                }
            }
        }
        assert_eq!(g["voulu"]["inputs"]["text"], "The boat drifts \"slowly\"");
        assert_eq!(g["depart"]["inputs"]["image"], "atelier/depart-7.png");
        assert_eq!((&g["scene"]["inputs"]["width"], &g["scene"]["inputs"]["length"]), (&json!(848), &json!(65)));
        assert_eq!(g["tirage"]["inputs"]["steps"], etapes);
        assert!(g.to_string().contains("\"SaveVideo\""));
    }
}

#[test]
fn le_film_rendu_est_retrouve_quel_que_soit_le_noeud() {
    let film = |v: Value| rendus(&json!({"outputs": v})).0.map(|f| f.0);
    assert_eq!(film(json!({"9": {"images": [{"filename": "a.png", "type": "output"}]}, "3": {"images": [{"filename": "b.mp4", "subfolder": "atelier", "type": "output"}], "animated": [true]}})), Some("b.mp4".to_string()));
    assert_eq!(film(json!({"3": {"gifs": [{"filename": "essai.webm", "type": "temp"}, {"filename": "bon.webm", "type": "output"}]}})), Some("bon.webm".to_string()));
    assert_eq!(film(json!({"3": {"images": [{"filename": "a.png", "type": "output"}]}})), None);
}

/// Les réponses d'un ComfyUI qui a les modèles vidéo ; `rendu` : ce qu'il a noté à la fin.
pub(crate) fn reponses(rendu: &'static str) -> impl Fn(&str, usize) -> (&'static str, Vec<u8>) + Send + 'static {
    move |chemin, fois| {
        let c = tout_connu();
        let liste = |noeud: &str, champ: &str, noms: &[String]| json!({noeud: {"input": {"required": {champ: ["COMBO", {"options": noms}]}}}}).to_string().into_bytes();
        let corps = match chemin.split('?').next().unwrap() {
            "/object_info/UNETLoader" => liste("UNETLoader", "unet_name", &c.modeles),
            "/object_info/LoraLoaderModelOnly" => liste("LoraLoaderModelOnly", "lora_name", &c.loras),
            "/object_info/VAELoader" => liste("VAELoader", "vae_name", &c.vaes),
            "/object_info/CLIPLoader" => liste("CLIPLoader", "clip_name", &c.textes),
            "/upload/image" => json!({"name": "depart-7 (1).png", "subfolder": "atelier", "type": "input"}).to_string().into_bytes(),
            "/prompt" => json!({"prompt_id": "abc"}).to_string().into_bytes(),
            "/history/abc" if fois > 1 => format!("{{\"abc\": {{\"status\": {{\"status_str\": \"success\"}}, \"outputs\": {rendu}}}}}").into_bytes(),
            "/view" if chemin.contains(".mp4") => [&b"\0\0\0\x18ftypisom"[..], &[1; 200]].concat(),
            "/view" => entete_png(848, 480),
            _ => b"{}".to_vec(),
        };
        ("application/json", corps)
    }
}

pub(crate) const RENDU: &str = r#"{"sortie": {"images": [{"filename": "video_00001_.mp4", "subfolder": "atelier", "type": "output"}], "animated": [true]}, "affiche": {"images": [{"filename": "affiche_00001_.png", "subfolder": "atelier", "type": "output"}]}}"#;

#[test]
fn un_film_est_fait_de_bout_en_bout_avec_un_serveur_deja_lance() {
    let d = dossier("videos-bout-en-bout");
    std::fs::write(d.join("bateau.png"), entete_png(1920, 1080)).unwrap();
    let recues = Arc::new(Mutex::new(Vec::new()));
    let mut cfg = Config::defaut(d.clone());
    cfg.image_url = Some(faux_serveur(recues.clone(), reponses(RENDU)));
    // ce que ComfyUI a dans ses dossiers : la photo déposée, le film, son affiche, et des fichiers qui ne sont pas de ce film
    (cfg.image_cmd, cfg.image_cwd) = (Some(noms(&["python.exe", "ComfyUI\\main.py"])), Some(d.clone()));
    let garde = |f: &str| d.join("ComfyUI").join(f);
    for (f, taille) in [("input/atelier/depart-7 (1).png", entete_png(1, 1).len()), ("output/atelier/video_00001_.mp4", 212), ("output/atelier/affiche_00001_.png", entete_png(1, 1).len()), ("output/atelier/video_00002_.mp4", 212), ("output/a moi.mp4", 212)] {
        std::fs::create_dir_all(garde(f).parent().unwrap()).unwrap();
        std::fs::write(garde(f), vec![1; taille]).unwrap();
    }
    moteur_pret(&cfg).expect("le serveur répond");
    let mut dit = Vec::new();
    let v = creer(&cfg, &demande(d.join("bateau.png")), &Arc::new(AtomicBool::new(false)), &mut |t| dit.push(t)).expect("le film doit arriver");
    // la photo n'y est plus ; le film y reste tant qu'il n'est pas rangé chez la personne
    assert!(!garde("input/atelier/depart-7 (1).png").exists());
    assert_eq!(v.copies, [garde("output/atelier/video_00001_.mp4"), garde("output/atelier/affiche_00001_.png")]);
    assert!(v.copies.iter().all(|c| c.is_file()));
    let rendu = |nom: &str, sous_dossier: &str| (nom.to_string(), sous_dossier.to_string(), "output".to_string());
    assert_eq!(images::copie_de(&cfg, &rendu("video_00002_.mp4", "atelier"), 212), Some(garde("output/atelier/video_00002_.mp4")));
    for (nom, sous_dossier, taille) in [("video_00002_.mp4", "atelier", 99), ("a moi.mp4", "", 212), ("..\\a moi.mp4", "atelier", 212), ("../a moi.mp4", "atelier", 212)] {
        assert_eq!(images::copie_de(&cfg, &rendu(nom, sous_dossier), taille), None, "{nom}");
    }
    v.effacer_les_copies();
    assert!(v.copies.iter().all(|c| !c.exists()) && garde("output/atelier/video_00002_.mp4").is_file());
    assert!(v.octets.starts_with(b"\0\0\0\x18ftyp") && v.genre == "mp4");
    assert_eq!((v.largeur, v.hauteur, v.modele.as_str(), v.affiche.is_some()), (848, 480, "Wan 2.2 14B", true));
    assert!(dit.iter().all(|t| t.contains("vidéo")), "{dit:?}");
    let recues = recues.lock().unwrap();
    let depot = recues.iter().find(|r| r.starts_with("/upload/image ")).expect("l'image de départ est déposée");
    assert!(depot.contains("name=\"image\"; filename=\"depart-7.png\"") && depot.contains("name=\"subfolder\"\r\n\r\natelier\r\n"), "{depot}");
    let envoi: Value = serde_json::from_str(recues.iter().find_map(|r| r.strip_prefix("/prompt ")).expect("le graphe est envoyé")).unwrap();
    // le nom est celui que le serveur a rendu, pas celui qu'on lui a proposé
    assert_eq!(envoi["prompt"]["depart"]["inputs"]["image"], "atelier/depart-7 (1).png");
    assert_eq!(envoi["prompt"]["scene"]["inputs"], json!({"positive": ["voulu", 0], "negative": ["evite", 0], "vae": ["vae", 0], "start_image": ["depart", 0], "width": 848, "height": 480, "length": 65, "batch_size": 1}));
    assert!(recues.last().unwrap().starts_with("/free "), "la carte est rendue : {:?}", recues.last());
}

#[test]
fn un_moteur_sans_film_est_dit_en_clair() {
    let d = dossier("videos-sans-film");
    std::fs::write(d.join("a.png"), entete_png(640, 640)).unwrap();
    let mut cfg = Config::defaut(d.clone());
    cfg.image_url = Some(faux_serveur(Arc::new(Mutex::new(Vec::new())), reponses(r#"{"9": {"images": [{"filename": "a.png", "type": "output"}]}}"#)));
    let e = creer(&cfg, &demande(d.join("a.png")), &Arc::new(AtomicBool::new(false)), &mut |_| {}).err().unwrap();
    assert!(e.contains("SaveVideo"), "{e}");
    // un fichier qui n'est pas une image est refusé avant de déranger le modèle de texte et le moteur
    std::fs::write(d.join("faux.png"), b"<html>").unwrap();
    assert!(verifier(&cfg, &demande(d.join("faux.png"))).unwrap_err().contains("faux.png"));
    verifier(&cfg, &demande(d.join("a.png"))).expect("une vraie image passe");
    assert!(creer(&cfg, &demande(d.join("faux.png")), &Arc::new(AtomicBool::new(false)), &mut |_| {}).err().unwrap().contains("faux.png"));
}

#[test]
fn un_graphe_a_soi_recoit_l_image_et_la_duree() {
    let d = dossier("videos-graphe");
    std::fs::write(d.join("a.png"), entete_png(640, 640)).unwrap();
    std::fs::write(d.join("g.json"), r#"{"1": {"class_type": "LoadImage", "inputs": {"image": "{{image}}"}}, "2": {"class_type": "X", "inputs": {"text": "film: {{prompt}}", "n": "{{frames}}", "w": "{{width}}", "seed": "{{seed}}"}}}"#).unwrap();
    let recues = Arc::new(Mutex::new(Vec::new()));
    let mut cfg = Config::defaut(d.clone());
    cfg.video_graphe = Some(d.join("g.json"));
    cfg.image_url = Some(faux_serveur(recues.clone(), reponses(RENDU)));
    creer(&cfg, &demande(d.join("a.png")), &Arc::new(AtomicBool::new(false)), &mut |_| {}).expect("le film doit arriver");
    let recues = recues.lock().unwrap();
    let envoi: Value = serde_json::from_str(recues.iter().find_map(|r| r.strip_prefix("/prompt ")).unwrap()).unwrap();
    assert_eq!(envoi["prompt"]["1"]["inputs"]["image"], "atelier/depart-7 (1).png");
    assert_eq!(envoi["prompt"]["2"]["inputs"], json!({"text": "film: The boat drifts \"slowly\"", "n": 65, "w": 640, "seed": 7}));
    drop(recues); // le faux serveur en a besoin pour répondre encore
    std::fs::write(d.join("g.json"), r#"{"1": {"inputs": {"text": "{{prompt}}"}}}"#).unwrap();
    assert!(moteur_pret(&cfg).unwrap_err().contains("{{image}}"));
}

#[test]
fn sans_modele_video_la_carte_n_est_pas_derangee() {
    let d = dossier("videos-comfyui");
    let modeles = d.join("ComfyUI").join("models").join("diffusion_models");
    std::fs::create_dir_all(&modeles).unwrap();
    let mut cfg = Config::defaut(d.clone());
    cfg.image_cmd = Some(vec!["python.exe".into(), "-s".into(), "ComfyUI\\main.py".into(), "--port".into(), "1".into()]);
    cfg.image_cwd = Some(d.clone());
    assert_eq!(images::dossier_comfyui(&cfg), Some(d.join("ComfyUI")));
    assert!(moteur_pret(&cfg).unwrap_err().contains("Wan 2.2"));
    // un modèle ne compte qu'entier : ce qui lui manque est nommé, et un fichier en cours de téléchargement n'en est pas un
    std::fs::write(modeles.join("wan2.2_ti2v_5B_fp16.safetensors"), b"x").unwrap();
    let ranger = |genre: &str, nom: &str| {
        std::fs::create_dir_all(d.join("ComfyUI/models").join(genre)).unwrap();
        std::fs::write(d.join("ComfyUI/models").join(genre).join(nom), b"x").unwrap();
    };
    ranger("vae", "wan2.2_vae.safetensors");
    ranger("text_encoders", "umt5_xxl_fp8_e4m3fn_scaled.safetensors.partiel");
    assert!(moteur_pret(&cfg).unwrap_err().contains("umt5_xxl"));
    assert!(outils(&cfg).incomplets() && outils(&cfg).modeles.is_empty());
    ranger("clip", "umt5_xxl_fp8_e4m3fn_scaled.safetensors");
    ranger("vae", "wan_2.1_vae.safetensors");
    assert!(moteur_pret(&cfg).is_ok());
    assert_eq!(outils(&cfg), Outils { moteur: true, graphe: false, modeles: vec!["Wan 2.2 5B"], sans_modele: false });
    assert!(outils(&cfg).prets());
    // des modèles rangés ailleurs, peut-être : c'est ComfyUI qui dira ce qu'il a
    std::fs::remove_file(modeles.join("wan2.2_ti2v_5B_fp16.safetensors")).unwrap();
    assert!(outils(&cfg).sans_modele);
    let yaml = d.join("ComfyUI").join("extra_model_paths.yaml");
    std::fs::write(&yaml, b"a:").unwrap();
    assert!(moteur_pret(&cfg).is_ok() && !outils(&cfg).sans_modele && outils(&cfg).modeles.is_empty());
    // et quand le fichier dit où : ils sont vus, le grand d'abord, s'il est complet
    let autre = d.join("disque à part").join("diffusion_models").join("wan");
    std::fs::create_dir_all(&autre).unwrap();
    std::fs::write(&yaml, format!("# à moi\natelier:\n    base_path: {}\n    diffusion_models: diffusion_models/\n", d.join("disque à part").display())).unwrap();
    for (fichier, vus) in [("wan2.2_ti2v_5B_fp16", vec![WAN5]), ("Wan2_2-I2V-A14B-HIGH_fp8", vec![WAN5]), ("Wan2_2-I2V-A14B-LOW_fp8", vec![WAN14, WAN5])] {
        std::fs::write(autre.join(format!("{fichier}.safetensors")), b"x").unwrap();
        assert_eq!(outils(&cfg).modeles, vus, "après {fichier}");
    }
    // ComfyUI a été effacé depuis : la page le dit, et propose de l'installer à nouveau
    cfg.image_cmd.as_mut().unwrap()[0] = d.join("parti").join("python.exe").to_string_lossy().to_string();
    assert!(outils(&cfg).incomplets() && !outils(&cfg).prets());
    assert!(!cfg!(windows) || installation::proposer(&cfg).is_some_and(|p| p.sans_comfyui() || p.refus.is_some()));
}

#[test]
fn les_dossiers_de_comfyui_se_lisent_dans_toutes_les_formes() {
    let comfy = Path::new("C:/ComfyUI");
    let lus = |t: &str| images::dossiers_du_yaml(t, comfy, dossiers_du_genre("diffusion_models")).iter().map(|d| d.to_string_lossy().replace('\\', "/")).collect::<Vec<_>>();
    assert_eq!(lus("comfyui:\n    base_path: D:/IA/\n    is_default: true\n    checkpoints: models/checkpoints/\n    diffusion_models: |\n         models/diffusion_models\n         models/unet\n    vae: models/vae/\n"), ["D:/IA/models/diffusion_models", "D:/IA/models/unet"]);
    // un chemin entier, entre guillemets ou suivi d'une remarque ; une autre partie sans base_path part de ComfyUI
    assert_eq!(lus("a:\n  base_path: E:/x\n  unet: \"F:/modeles vidéo\" # les gros\nb:\n  diffusion_models: ici\n"), ["F:/modeles vidéo", "C:/ComfyUI/ici"]);
    assert!(lus("#a:\n#  diffusion_models: x\n").is_empty());
}

#[test]
fn un_reglage_designe_un_modele() {
    for (reglage, modele) in [("14B", WAN14), ("5b", WAN5), ("Wan 2.2 14B", WAN14), ("wan2.2_ti2v_5B", WAN5)] {
        for m in [WAN14, WAN5] {
            assert_eq!(designe(reglage, m), m == modele, "{reglage} et {m}");
        }
    }
}

#[test]
fn le_temps_se_prevoit_d_apres_les_films_deja_faits() {
    let film = |modele: &str, (largeur, hauteur): (u32, u32), secondes: f64, faite_en: u64| Film { fichier: "a.mp4".into(), affiche: None, description: String::new(), secondes, largeur, hauteur, modele: modele.into(), faite_en };
    assert_eq!(prevision(&[], WAN14, 480, 3.0), None);
    let un = [film(WAN5, (864, 480), 2.0, 167), film(WAN14, (560, 736), 5.0, 550)];
    let minutes = |films: &[Film], qualite, secondes| prevision(films, WAN14, qualite, secondes).unwrap() as f64 / 60.0;
    // le même : le même temps ; plus court : moins ; plus fin : bien plus du double
    assert!((minutes(&un, 480, 5.0) - 9.1).abs() < 0.3, "{}", minutes(&un, 480, 5.0));
    assert!((3.0..6.5).contains(&minutes(&un, 480, 3.0)) && (20.0..32.0).contains(&minutes(&un, 720, 5.0)));
    assert!(prevision(&un, WAN5, 480, 2.0).unwrap().abs_diff(167) < 8);
    // un film plus ressemblant, puis un plus récent, passent devant
    let trois = [film(WAN14, (832, 480), 3.0, 200), film(WAN14, (848, 480), 3.0, 900), un[1].clone()];
    assert!(prevision(&trois, WAN14, 480, 3.0).unwrap().abs_diff(200) < 12);
    assert!((minutes(&trois, 480, 5.0) - 9.1).abs() < 0.3);
}

#[test]
fn les_films_faits_sont_retenus_du_plus_recent_au_plus_ancien() {
    let d = dossier("videos-liste");
    let liste = d.join("films.json");
    let film = |n: u32| Film { fichier: d.join(format!("{n}.mp4")), affiche: (n > 1).then(|| d.join("a.png")), description: format!("été n° {n}"), secondes: 2.5, largeur: 864, hauteur: 480, modele: WAN14.into(), faite_en: 300 };
    assert!(lire_films(&liste).is_empty());
    (1..=3).for_each(|n| noter(&liste, film(n)));
    noter(&liste, film(2)); // refait : il n'est pas en double
    assert_eq!(lire_films(&liste), [film(2), film(3), film(1)]);
    (10..300).for_each(|n| noter(&liste, film(n)));
    assert_eq!((lire_films(&liste).len(), &lire_films(&liste)[0]), (FILMS_GARDES, &film(299)));
    std::fs::write(&liste, "{abîmé").unwrap();
    assert!(lire_films(&liste).is_empty());
}

/// Hors de la série ordinaire : écrit les graphes dans le dossier ATELIER_GRAPHES, pour les faire contrôler par un vrai
/// ComfyUI. `cargo test ecrire_les_graphes -- --ignored`
#[test]
#[ignore]
fn ecrire_les_graphes() {
    let sortie = PathBuf::from(std::env::var("ATELIER_GRAPHES").expect("ATELIER_GRAPHES : le dossier où écrire"));
    let lente = Connus { loras: Vec::new(), ..tout_connu() };
    for (nom, connus, voulu) in [("wan14", tout_connu(), None), ("wan14-lent", lente, None), ("wan5", tout_connu(), Some("5B"))] {
        let g = graphe(&choisir(&connus, voulu).unwrap(), &demande(PathBuf::from("a.png")), "example.png", (864, 480), 65);
        std::fs::write(sortie.join(format!("rust-{nom}.json")), g.to_string()).unwrap();
    }
}

/// Essai réel, hors de la série ordinaire : fait un vrai film avec le ComfyUI des réglages de ce poste, puis l'arrête.
/// ATELIER_FILM_IMAGE : l'image de départ ; ATELIER_FILM_SORTIE : le dossier où ranger le film ; ATELIER_FILM_TEXTE,
/// ATELIER_FILM_SECONDES, ATELIER_FILM_MODELE et ATELIER_FILM_QUALITE sont facultatifs.
/// `cargo test film_reel -- --ignored --nocapture`
#[test]
#[ignore]
fn film_reel() {
    let var = |nom: &str| std::env::var(nom).ok().filter(|v| !v.is_empty());
    let mut cfg = Config::charger(PathBuf::from("."), None);
    cfg.video_modele = var("ATELIER_FILM_MODELE");
    cfg.video_qualite = var("ATELIER_FILM_QUALITE").and_then(|q| q.parse().ok()).unwrap_or(cfg.video_qualite);
    let sortie = PathBuf::from(var("ATELIER_FILM_SORTIE").expect("ATELIER_FILM_SORTIE"));
    let d = Demande {
        image: PathBuf::from(var("ATELIER_FILM_IMAGE").expect("ATELIER_FILM_IMAGE")),
        description: var("ATELIER_FILM_TEXTE").unwrap_or_else(|| "Gentle natural movement, slow camera push in.".to_string()),
        secondes: var("ATELIER_FILM_SECONDES").and_then(|s| s.parse().ok()).unwrap_or(2.0),
        graine: 7,
    };
    verifier(&cfg, &d).expect("le moteur doit être réglé et avoir un modèle vidéo");
    let mut dernier = String::new();
    let v = creer(&cfg, &d, &Arc::new(AtomicBool::new(false)), &mut |t| {
        // la même étape une seconde plus tard n'est pas une nouvelle : tout se compare sans la durée, qui vient en dernier
        let quoi = |t: &str| t.rsplit_once(['·', '…']).map(|(avant, _)| avant.to_string());
        if quoi(&t) != quoi(&dernier) {
            println!("{t}");
        }
        dernier = t;
    });
    println!("dernier avancement : {dernier}");
    let v = v.expect("le film doit arriver");
    let film = images::enregistrer(&images::chemin_libre(&sortie.join(format!("film.{}", v.genre))), &v.octets).unwrap();
    if let Some(a) = &v.affiche {
        images::enregistrer(&images::chemin_libre(&sortie.join("affiche.png")), a).unwrap();
    }
    println!("{} : {} x {}, {} Ko, {}, en {} s", film.display(), v.largeur, v.hauteur, v.octets.len() / 1000, v.modele, v.duree.as_secs());
    assert!(!images::repond(&cfg.adresse_images()), "ComfyUI doit être arrêté");
}
