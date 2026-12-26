//! Essais de l'installation : un petit serveur tient lieu de GitHub et de Hugging Face, et une archive de quelques octets, de
//! ComfyUI.

use super::*;
use std::io::{BufRead, Write};
use std::sync::atomic::AtomicUsize;

fn dossier(nom: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join(nom);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn carte(nom: &str, fabricant: u32, go: u64) -> Carte {
    Carte { nom: nom.to_string(), fabricant, memoire: go * GIO }
}

fn sha256(octets: &[u8]) -> String {
    let mut s = crate::maj::Sha256::nouveau();
    s.ajouter(octets);
    s.finir()
}

/// Un serveur de fichiers qui sait reprendre au milieu. La première connexion est coupée après `coupure` octets.
fn serveur(fichiers: Vec<(&'static str, Vec<u8>)>, coupure: Option<usize>) -> (String, Arc<Mutex<Vec<String>>>) {
    let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", ecoute.local_addr().unwrap());
    let demandes = Arc::new(Mutex::new(Vec::new()));
    let (vues, coupe) = (demandes.clone(), AtomicUsize::new(coupure.unwrap_or(usize::MAX)));
    std::thread::spawn(move || {
        for mut flux in ecoute.incoming().flatten() {
            let mut lignes = std::io::BufReader::new(flux.try_clone().unwrap()).lines().map_while(Result::ok);
            let chemin = lignes.next().unwrap_or_default().split_whitespace().nth(1).unwrap_or("").to_string();
            let debut = lignes.take_while(|l| !l.is_empty()).find_map(|l| l.to_lowercase().strip_prefix("range: bytes=").and_then(|r| r.trim_end_matches('-').parse::<usize>().ok()));
            vues.lock().unwrap().push(format!("{chemin} {}", debut.unwrap_or(0)));
            let Some((_, octets)) = fichiers.iter().find(|(nom, _)| chemin.trim_start_matches('/') == *nom) else {
                let _ = flux.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            };
            let suite = &octets[debut.unwrap_or(0)..];
            let etat = if debut.is_some() { "206 Partial Content" } else { "200 OK" };
            let _ = write!(flux, "HTTP/1.1 {etat}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", suite.len());
            let _ = flux.write_all(&suite[..suite.len().min(coupe.swap(usize::MAX, Ordering::Relaxed))]);
        }
    });
    (url, demandes)
}

fn fichier(url: &str, nom: &str, octets: &[u8]) -> Fichier {
    Fichier { nom: nom.to_string(), url: format!("{url}/{nom}"), octets: octets.len() as u64, sha256: sha256(octets) }
}

/// Une archive comme celle de ComfyUI, mais vide de tout calcul.
fn archive(d: &Path) -> Vec<u8> {
    let faux = d.join("faux").join(DOSSIER_COMFYUI);
    for (chemin, texte) in [("python_embeded/python.exe", "x"), ("ComfyUI/main.py", "print()"), ("ComfyUI/models/vae/put_vae_here", ""), ("ComfyUI/é\u{ff0b}.txt", "nom spécial")] {
        std::fs::create_dir_all(faux.join(chemin).parent().unwrap()).unwrap();
        std::fs::write(faux.join(chemin), texte).unwrap();
    }
    let (tar, _) = ouvreur().expect("le tar de Windows");
    assert!(Command::new(tar).args(["--format=7zip", "-cf"]).arg(d.join("faux.7z")).arg("-C").arg(d.join("faux")).arg(DOSSIER_COMFYUI).status().unwrap().success());
    std::fs::read(d.join("faux.7z")).unwrap()
}

fn proposition(dossier: PathBuf, paquet: Option<Paquet>) -> Proposition {
    Proposition { dossier, paquet, choix: Vec::new(), refus: None, mauvais_dossier: None, commencee: None, libre: 0, lent: false }
}

/// Ce qui manque au ComfyUI de ces réglages, à prendre sur un serveur d'essai : quelques octets par fichier.
pub(crate) fn petite(cfg: &Config) -> Proposition {
    let mut p = proposer(cfg).expect("ce ComfyUI est connu");
    let url = serveur(PIECES.iter().map(|x| (x.nom, b"petit".to_vec())).collect(), None).0;
    for c in &mut p.choix {
        c.manque.iter_mut().for_each(|(_, f)| *f = fichier(&url, &f.nom, b"petit"));
        (c.reste, c.place) = (5 * c.manque.len() as u64, 0);
    }
    Proposition { refus: None, ..p }
}

fn choix(manque: Vec<(&'static str, Fichier)>) -> Choix {
    Choix { modele: WAN14, manque, reste: 0, place: 0, commence: false, conseille: true }
}

#[test]
fn chaque_carte_a_son_comfyui() {
    let sorte = |c: Carte| paquet_pour(Some(&c)).map(|p| (p.archive.nom.trim_start_matches("ComfyUI_windows_portable_").trim_end_matches(".7z").to_string(), p.options.len()));
    for (nom, fabricant, attendu) in [
        ("NVIDIA GeForce RTX 4070 Ti", machine::NVIDIA, "nvidia"),
        ("NVIDIA GeForce GTX 1660 SUPER", machine::NVIDIA, "nvidia"),
        ("NVIDIA GeForce GTX 1080 Ti", machine::NVIDIA, "nvidia_cu126"),
        ("Intel(R) Arc(TM) A770 Graphics", machine::INTEL, "intel"),
    ] {
        assert_eq!(sorte(carte(nom, fabricant, 12)), Ok((attendu.to_string(), 0)), "{nom}");
    }
    assert_eq!(sorte(carte("AMD Radeon RX 7900 XTX", machine::AMD, 24)), Ok(("amd".to_string(), 1)));
    assert_eq!(sorte(carte("AMD Radeon RX 9070 XT", machine::AMD, 16)), Ok(("amd".to_string(), 1)));
    // celles que l'archive officielle ne sait pas faire travailler sont dites tout de suite
    assert!(sorte(carte("AMD Radeon RX 6800 XT", machine::AMD, 16)).unwrap_err().contains("RX 6800 XT"));
    assert!(sorte(carte("AMD Radeon RX 5700 XT", machine::AMD, 8)).is_err());
    assert!(paquet_pour(None).is_err() && sorte(carte("Microsoft Basic Render Driver", 0x1414, 0)).is_err());
}

#[test]
fn la_proposition_suit_l_ordinateur() {
    let court = PathBuf::from("C:\\Atelier-qui-n-existe-pas");
    let fort = carte("AMD Radeon RX 7900 XTX", machine::AMD, 24);
    let composer = |dossier: &Path, connus: &Connus, absent: bool, carte: &Carte, ram: u64| composer(dossier.to_path_buf(), connus, absent, Some(carte), ram * GIO);
    let p = composer(&court, &Connus::default(), true, &fort, 62);
    assert_eq!((p.refus.as_deref(), p.mauvais_dossier.as_deref(), p.sans_comfyui()), (None, None, true));
    assert_eq!(p.models(), court.join("ComfyUI_windows_portable\\ComfyUI\\models"));
    // tout compte dans ce qu'il reste à prendre, et ComfyUI ouvert dans la place qu'il faut
    let sommes: Vec<_> = p.choix.iter().map(|c| (c.modele, c.manque.len(), c.reste, c.place - c.reste, c.commence, c.conseille)).collect();
    assert_eq!(sommes, [(WAN14, 6, 1_612_070_856 + 38_033_162_727, 10 * GIO, false, true), (WAN5, 3, 1_612_070_856 + 18_144_966_705, 10 * GIO, false, false)]);
    assert_eq!((p.retenu(None).unwrap().modele, p.retenu(Some(WAN5)).unwrap().modele), (WAN14, WAN5));
    // une installation commencée garde son modèle, sauf si la personne en montre un autre
    let commencee = Proposition { commencee: Some(WAN5.to_string()), ..p.clone() };
    assert_eq!((commencee.retenu(None).unwrap().modele, commencee.retenu(Some(WAN14)).unwrap().modele), (WAN5, WAN14));
    // une carte ou une mémoire plus petite : le petit est conseillé, le grand reste au choix
    for (memoire, ram) in [(12, 62), (24, 32)] {
        let p = composer(&court, &Connus::default(), true, &carte("NVIDIA GeForce RTX 4090", machine::NVIDIA, memoire), ram);
        assert_eq!((p.retenu(None).unwrap().modele, p.choix.len()), (WAN5, 2), "{memoire} et {ram}");
    }
    assert!(composer(&court, &Connus::default(), true, &carte("NVIDIA GeForce RTX 2060", machine::NVIDIA, 6), 32).refus.unwrap().contains('8'));
    // un dossier que ComfyUI ne supporterait pas
    for mauvais in ["C:\\Users\\Jérémie\\Atelier", "C:\\un dossier dont le nom est beaucoup trop long"] {
        assert!(composer(Path::new(mauvais), &Connus::default(), true, &fort, 62).mauvais_dossier.is_some(), "{mauvais}");
    }
    assert!(!bon_chemin(Path::new("\\\\serveur\\partage")) && bon_chemin(Path::new("D:\\")));
    // ComfyUI est déjà là, avec une partie du modèle : le reste seulement, rangé dans son dossier, quel que soit son nom
    let noms = |l: &[&str]| l.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let connus = Connus { modeles: noms(&["Wan2_2-I2V-A14B-HIGH_fp8.safetensors"]), loras: Vec::new(), vaes: noms(&["wan_2.1_vae.safetensors"]), textes: noms(&["umt5_xxl_fp16.safetensors"]) };
    let p = composer(Path::new("C:\\Users\\Jérémie\\ComfyUI\\models"), &connus, false, &fort, 62);
    assert_eq!((p.refus.as_deref(), p.mauvais_dossier.as_deref(), p.sans_comfyui()), (None, None, false));
    assert_eq!(p.models(), p.dossier);
    let manque: Vec<_> = p.choix[0].manque.iter().map(|(genre, f)| (*genre, f.nom.as_str())).collect();
    assert_eq!(manque, [("loras", PIECES[2].nom), ("loras", PIECES[3].nom), ("diffusion_models", PIECES[7].nom)]);
    // pas assez de place : dit avant de commencer
    let p = Proposition { libre: 20 * GIO, ..p };
    assert!(p.empechement(&p.choix[0]).is_none());
    let p = Proposition { libre: 5 * GIO, ..p };
    assert!(p.empechement(&p.choix[0]).unwrap().contains("5.0"));
}

#[test]
fn comfyui_et_son_modele_s_installent_meme_apres_une_coupure() {
    let d = dossier("installation-complete");
    let zip = archive(&d);
    let gros: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    let (url, demandes) = serveur(vec![("comfy.7z", zip.clone()), ("petit.safetensors", b"petit".to_vec()), ("gros.safetensors", gros.clone())], Some(zip.len() / 2));
    let p = proposition(d.join("ici"), Some(Paquet { archive: fichier(&url, "comfy.7z", &zip), options: vec!["--enable-dynamic-vram".into()] }));
    let choix = choix(vec![("vae", fichier(&url, "petit.safetensors", b"petit")), ("diffusion_models", fichier(&url, "gros.safetensors", &gros))]);
    let (mut regle, mut dit, essaye) = (None, Vec::new(), std::cell::Cell::new(false));
    let essayer = |portable: &Path| {
        // la carte est essayée avant de prendre le modèle
        assert!(pose(portable) && !portable.join("ComfyUI/models/diffusion_models").exists());
        essaye.set(true);
        Ok(())
    };
    installer(&p, &choix, &AtomicBool::new(false), &essayer, &mut |c, d| regle = Some((c, d)), &mut |a| dit.push(a)).expect("tout doit s'installer");
    let portable = d.join("ici").join(DOSSIER_COMFYUI);
    assert!(essaye.get() && std::fs::read_to_string(portable.join("ComfyUI/é\u{ff0b}.txt")).unwrap() == "nom spécial");
    assert_eq!(std::fs::read(portable.join("ComfyUI/models/diffusion_models/gros.safetensors")).unwrap(), gros);
    // rien ne traîne : ni archive, ni dossier d'ouverture, ni marque
    let restes = |d: PathBuf| std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect::<Vec<_>>();
    assert_eq!(restes(d.join("ici")), [DOSSIER_COMFYUI]);
    assert_eq!(restes(portable.join("ComfyUI/models/diffusion_models")), ["gros.safetensors"]);
    // la coupure n'a coûté que ce qui manquait
    assert_eq!(demandes.lock().unwrap()[..2], ["/comfy.7z 0".to_string(), format!("/comfy.7z {}", zip.len() / 2)]);
    let (commande, lieu) = regle.expect("la commande de ComfyUI");
    assert_eq!((lieu.as_path(), commande[0].as_str()), (portable.as_path(), portable.join("python_embeded\\python.exe").to_str().unwrap()));
    assert!(commande.contains(&"--enable-dynamic-vram".to_string()) && commande.ends_with(&["--port".to_string(), "8188".to_string()]));
    // la commande écrite est de celles qu'Atelier sait relire
    let mut cfg = Config::defaut(d.clone());
    (cfg.image_cmd, cfg.image_cwd) = (Some(commande), Some(lieu));
    assert_eq!(images::dossier_des_modeles(&cfg), Some(portable.join("ComfyUI").join("models")));
    let fin = dit.last().unwrap();
    assert_eq!((fin.fait, fin.total), ((zip.len() + 5 + gros.len()) as u64, (zip.len() + 5 + gros.len()) as u64));
    assert!(dit.windows(2).all(|p| p[0].fait <= p[1].fait), "l'avancement ne recule pas");
    assert!(dit.iter().any(|a| a.quoi == t!("la connexion est tombée, nouvel essai…") && a.fait == zip.len() as u64 / 2));
}

#[test]
fn une_installation_s_arrete_et_reprend() {
    let d = dossier("installation-reprise");
    let zip = archive(&d);
    let (url, demandes) = serveur(vec![("comfy.7z", zip.clone()), ("a.safetensors", b"aaaa".to_vec())], None);
    let p = proposition(d.join("ici"), Some(Paquet { archive: fichier(&url, "comfy.7z", &zip), options: Vec::new() }));
    let choix = choix(vec![("vae", fichier(&url, "a.safetensors", b"aaaa"))]);
    // la carte ne convient pas : ComfyUI reste là, rien d'autre n'est pris et la commande n'est pas retenue
    let mut regle = 0;
    let refuse = |_: &Path| Err("carte".to_string());
    assert_eq!(installer(&p, &choix, &AtomicBool::new(false), &refuse, &mut |_, _| regle += 1, &mut |_| {}), Err("carte".to_string()));
    assert!(regle == 0 && pose(&p.portable()) && demandes.lock().unwrap().len() == 1);
    // arrêtée pendant l'essai de la carte, puis reprise : ComfyUI n'est pas repris
    let arret = AtomicBool::new(false);
    let coupe = |_: &Path| {
        arret.store(true, Ordering::Relaxed);
        Ok(())
    };
    assert_eq!(installer(&p, &choix, &arret, &coupe, &mut |_, _| regle += 1, &mut |_| {}), Err(catalogue::arrete()));
    assert!(!p.models().join("vae/a.safetensors").exists());
    // à la reprise, l'avancement part du morceau déjà reçu
    std::fs::create_dir_all(p.models().join("vae")).unwrap();
    std::fs::write(p.models().join("vae/a.safetensors.partiel"), b"aa").unwrap();
    let mut dit = Vec::new();
    installer(&p, &choix, &AtomicBool::new(false), &|_| Ok(()), &mut |_, _| regle += 1, &mut |a| dit.push(a.fait)).unwrap();
    assert!(regle == 2 && p.models().join("vae/a.safetensors").exists());
    assert_eq!(*demandes.lock().unwrap(), ["/comfy.7z 0", "/a.safetensors 2"]);
    assert!(dit[0] == 2 && dit.last() == Some(&4), "{dit:?}");
}

#[test]
fn une_archive_abimee_n_installe_rien() {
    let d = dossier("installation-abimee");
    let (url, _) = serveur(vec![("comfy.7z", b"ceci n'est pas une archive".to_vec())], None);
    let mut p = proposition(d.join("ici"), Some(Paquet { archive: fichier(&url, "comfy.7z", b"ceci n'est pas une archive"), options: Vec::new() }));
    let essai = |p: &Proposition| installer(p, &choix(Vec::new()), &AtomicBool::new(false), &|_| Ok(()), &mut |_, _| panic!("rien à régler"), &mut |_| {});
    assert!(essai(&p).is_err());
    assert!(!p.portable().exists() && !d.join("ici").join(DOSSIER_OUVERTURE).exists());
    // un dossier du même nom que celui d'Atelier, avec autre chose dedans, n'est pas touché
    let autre = d.join("ici").join(DOSSIER_OUVERTURE).join("à moi.txt");
    std::fs::create_dir_all(autre.parent().unwrap()).unwrap();
    std::fs::write(&autre, "x").unwrap();
    assert!(essai(&p).is_err() && autre.is_file());
    // une empreinte fausse : l'archive est jetée avant d'être ouverte
    p.paquet.as_mut().unwrap().archive.sha256 = "0".repeat(64);
    std::fs::remove_dir_all(d.join("ici")).unwrap();
    assert!(essai(&p).unwrap_err().contains("comfy.7z") && std::fs::read_dir(d.join("ici")).unwrap().next().is_none());
}

#[test]
fn un_comfyui_deja_la_est_reconnu() {
    let d = dossier("installation-reconnaitre");
    let portable = d.join("Jeux").join(DOSSIER_COMFYUI);
    for f in ["python_embeded/python.exe", "ComfyUI/main.py", "ComfyUI/models/vae/x", "run_amd_gpu_enable_dynamic_vram.bat"] {
        std::fs::create_dir_all(portable.join(f).parent().unwrap()).unwrap();
        std::fs::write(portable.join(f), "").unwrap();
    }
    // montré de trois façons, il est le même
    for lieu in [d.join("Jeux"), portable.clone(), portable.join("ComfyUI")] {
        let (commande, dossier) = reconnaitre(&lieu).unwrap_or_else(|| panic!("{}", lieu.display()));
        assert!(dossier == portable && commande[2] == "ComfyUI\\main.py" && commande.contains(&"--enable-dynamic-vram".to_string()));
    }
    // installé à la main, avec son environnement Python ; sans lui, Atelier ne devine pas
    let main = d.join("ComfyUI");
    std::fs::create_dir_all(main.join("models")).unwrap();
    std::fs::write(main.join("main.py"), "").unwrap();
    assert_eq!(reconnaitre(&main), None);
    std::fs::create_dir_all(main.join("venv/Scripts")).unwrap();
    std::fs::write(main.join("venv/Scripts/python.exe"), "").unwrap();
    let (commande, dossier) = reconnaitre(&main).unwrap();
    assert!(dossier == main && commande[0].ends_with("venv\\Scripts\\python.exe") && commande[1] == "main.py");
    assert_eq!(reconnaitre(&d.join("rien")), None);
}

#[test]
fn le_debit_suit_les_derniers_instants() {
    let ici = Instant::now();
    let il_y_a = |s: u64| ici.checked_sub(Duration::from_secs(s)).unwrap();
    let mut c = Compteur([(il_y_a(60), 0), (il_y_a(10), 1000)].into());
    assert!((c.debit(2000) - 100.0).abs() < 5.0);
    // le premier regard ne dit rien : ce qui était déjà là n'a pas été reçu maintenant
    assert_eq!(Compteur::default().debit(5_000_000), 0.0);
}

/// La même proposition, à prendre sur un autre serveur, qui a les mêmes fichiers.
pub(crate) fn depuis(mut p: Proposition, source: &str) -> Proposition {
    let archive = p.paquet.iter_mut().map(|q| &mut q.archive);
    archive.chain(p.choix.iter_mut().flat_map(|c| c.manque.iter_mut().map(|(_, f)| f))).for_each(|f| f.url = format!("{source}/{}", f.nom));
    p
}

/// Essai réel : les vraies adresses donnent des fichiers de la taille attendue, et savent reprendre au milieu. Seuls leurs
/// premiers octets sont demandés. `cargo test les_vraies_adresses -- --ignored --nocapture`
#[test]
#[ignore]
fn les_vraies_adresses_repondent() {
    let agent = crate::api::agent_http(Duration::from_secs(20));
    let archives = [("RTX 4090", machine::NVIDIA), ("GTX 1080", machine::NVIDIA), ("RX 7900 XTX", machine::AMD), ("Arc A770", machine::INTEL)].map(|(n, f)| paquet_pour(Some(&carte(n, f, 24))).unwrap().archive);
    for f in archives.into_iter().chain(PIECES.iter().map(Piece::fichier)) {
        let rep = agent.get(&f.url).set("Range", "bytes=1000-1063").call().unwrap_or_else(|e| panic!("{} : {e}", f.nom));
        let (etat, place) = (rep.status(), rep.header("Content-Range").unwrap_or_default().to_string());
        let mut octets = Vec::new();
        rep.into_reader().read_to_end(&mut octets).unwrap();
        println!("{} : {etat}, {place}", f.nom);
        assert_eq!((etat, place, octets.len()), (206, format!("bytes 1000-1063/{}", f.octets), 64), "{}", f.nom);
    }
}
