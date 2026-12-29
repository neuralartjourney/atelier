//! Essais de la mémoire et de l'enregistrement : rien de ce que la personne a demandé ou reçu ne se perd en silence.

use super::*;
use std::io::{BufRead, BufReader, Read, Write};

/// Un faux serveur. Réponse : un delta ordinaire, ou {"coupe": delta} qui ferme la connexion sans fin.
fn serveur(reponse: impl Fn(usize, &Value) -> Value + Send + 'static) -> (String, Arc<Mutex<Vec<Value>>>) {
    let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let adresse = format!("http://{}", ecoute.local_addr().unwrap());
    let recues: Arc<Mutex<Vec<Value>>> = Default::default();
    let r = recues.clone();
    std::thread::spawn(move || {
        for mut flux in ecoute.incoming().flatten() {
            let mut lecteur = BufReader::new(flux.try_clone().unwrap());
            let mut longueur = 0usize;
            loop {
                let mut l = String::new();
                if lecteur.read_line(&mut l).unwrap_or(0) == 0 || l.trim().is_empty() {
                    break;
                }
                if let Some(v) = l.to_lowercase().strip_prefix("content-length:") {
                    longueur = v.trim().parse().unwrap_or(0);
                }
            }
            let mut corps = vec![0u8; longueur];
            let _ = lecteur.read_exact(&mut corps);
            let demande: Value = serde_json::from_slice(&corps).unwrap_or(Value::Null);
            let n = {
                let mut r = r.lock().unwrap();
                r.push(demande.clone());
                r.len()
            };
            let delta = reponse(n, &demande);
            let tete = "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            if let Some(d) = delta.get("coupe") {
                let d = json!({"choices": [{"index": 0, "delta": d, "finish_reason": null}]});
                let _ = write!(flux, "{tete}data: {d}\n\n");
                continue;
            }
            let d = json!({"choices": [{"index": 0, "delta": delta, "finish_reason": "stop"}], "usage": {"prompt_tokens": corps.len() as u64 * 2 / 7, "completion_tokens": 20}});
            let _ = write!(flux, "{tete}data: {d}\n\ndata: [DONE]\n\n");
        }
    });
    (adresse, recues)
}

/// Ce que l'écran aurait reçu.
#[derive(Default)]
struct Ecran(Vec<String>);
impl Facade for Ecran {
    fn emettre(&mut self, ev: Ev) {
        match ev {
            Ev::Info(t) => self.0.push(format!("info: {t}")),
            Ev::Erreur(t) => self.0.push(format!("erreur: {t}")),
            Ev::RendreSaisie(t) => self.0.push(format!("rendu: {t}")),
            _ => {}
        }
    }
    fn demander(&mut self, _d: Demande) -> Decision {
        Decision::Oui
    }
}

fn agent(nom: &str, adresse: &str, contexte: u64) -> Agent {
    let dossier = std::env::temp_dir().join(format!("atelier-essai-memoire-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dossier);
    std::fs::create_dir_all(&dossier).unwrap();
    std::env::set_var("ATELIER_HOME", &dossier);
    crate::config::DOSSIER_D_ESSAI.with(|d| *d.borrow_mut() = Some(dossier.clone()));
    let mut cfg = Config::defaut(dossier);
    cfg.base_url = adresse.to_string();
    cfg.max_context = contexte;
    Agent::nouveau(cfg)
}

/// Une conversation assez longue pour être résumée.
fn long(debut: &str) -> Vec<Value> {
    let mut m = vec![json!({"role": "user", "content": debut})];
    for i in 0..20 {
        m.push(json!({"role": "assistant", "content": "", "tool_calls": [{"id": format!("a{i}"), "type": "function", "function": {"name": "Read", "arguments": "{}"}}]}));
        m.push(json!({"role": "tool", "tool_call_id": format!("a{i}"), "name": "Read", "content": format!("RESULTAT-{i} {}", "x".repeat(4000))}));
    }
    m
}

fn appel(outil: &str, args: Value) -> Value {
    json!({"tool_calls": [{"index": 0, "id": "z", "function": {"name": outil, "arguments": args.to_string()}}]})
}

#[test]
fn un_faux_resume_n_efface_pas_la_conversation() {
    // le modèle commente puis appelle un outil au lieu de résumer : la demande repart, sans outils
    let (adresse, recues) = serveur(|n, _| match n {
        1 => {
            let mut d = appel("Read", json!({"file_path": "a.txt"}));
            d["content"] = json!("Je lis le fichier suivant.");
            d
        }
        2 => json!({"content": "VRAI RESUME"}),
        _ => json!({"content": "Fini."}),
    });
    let mut a = agent("faux-resume", &adresse, 32_768);
    a.messages = long("Vieille demande");
    a.tour("continue", &mut Ecran::default()).unwrap();
    let envoye = recues.lock().unwrap().last().unwrap()["messages"].to_string();
    assert!(envoye.contains("VRAI RESUME") && !envoye.contains("Je lis le fichier suivant."));
}

#[test]
fn sans_copie_complete_la_conversation_n_est_pas_resumee() {
    let (adresse, _) = serveur(|_, _| json!({"content": "NOTE"}));
    let mut a = agent("archive", &adresse, 32_768);
    a.messages = long("Vieille demande");
    std::fs::write(dossier_appli().join("archives"), "un fichier à la place du dossier").unwrap();
    let mut e = Ecran::default();
    let _ = a.tour("continue", &mut e);
    assert!(std::fs::read_to_string(&a.session.fichier).unwrap().contains("RESULTAT-3 "), "{:?}", e.0);
}

#[test]
fn continue_ne_remplace_pas_la_demande() {
    let resume = |d: &Value| d["messages"].as_array().unwrap().last().unwrap().to_string().contains("RÉSUMÉ DEMANDÉ");
    let (adresse, recues) = serveur(move |_, d| if resume(d) { json!({"content": "NOTE"}) } else { json!({"content": "Fini."}) });
    let mut a = agent("continue", &adresse, 32_768);
    a.messages = long("Vieille demande");
    a.tour("Refais le menu en bleu 1234", &mut Ecran::default()).unwrap();
    a.messages.extend(long("x").into_iter().skip(1));
    a.tour("continue", &mut Ecran::default()).unwrap();
    assert!(recues.lock().unwrap().last().unwrap()["messages"].to_string().contains("bleu 1234"));
    // rouverte plus tard, la conversation sait encore ce qui était demandé
    assert_eq!(demande_precedente(&a.messages).as_deref(), Some("Refais le menu en bleu 1234"));
    assert!(est_une_relance("Continue.") && est_une_relance("vas-y !") && !est_une_relance("continue avec le menu"));
}

#[test]
fn deux_fenetres_sur_la_meme_conversation_ne_s_ecrasent_pas() {
    let (adresse, _) = serveur(|_, _| json!({"content": "Réponse."}));
    let mut un = agent("deux", &adresse, 32_768);
    un.tour("Bonjour", &mut Ecran::default()).unwrap();
    let premier = un.session.fichier.clone();
    let mut deux = Agent::nouveau(un.cfg.clone());
    assert!(deux.reprendre(&premier));
    deux.tour("TRAVAIL DE LA DEUXIEME", &mut Ecran::default()).unwrap();
    let mut e = Ecran::default();
    un.tour("suite de la première", &mut e).unwrap();
    assert!(std::fs::read_to_string(&premier).unwrap().contains("TRAVAIL DE LA DEUXIEME"));
    assert_ne!(un.session.fichier, premier);
    assert!(std::fs::read_to_string(&un.session.fichier).unwrap().contains("suite de la première"));
    assert_eq!(e.0.iter().filter(|t| t.starts_with("info:")).count(), 1, "dit une fois : {:?}", e.0);
}

#[test]
fn un_message_est_garde_avant_la_reponse_et_rendu_sans_reponse() {
    let vu: Arc<Mutex<Option<bool>>> = Default::default();
    let fichier: Arc<Mutex<std::path::PathBuf>> = Default::default();
    let (v, f) = (vu.clone(), fichier.clone());
    let (adresse, _) = serveur(move |_, _| {
        *v.lock().unwrap() = Some(std::fs::read_to_string(&*f.lock().unwrap()).unwrap_or_default().contains("LONGUE DEMANDE"));
        json!({"content": "Réponse."})
    });
    let mut a = agent("garde", &adresse, 32_768);
    *fichier.lock().unwrap() = a.session.fichier.clone();
    a.tour("LONGUE DEMANDE", &mut Ecran::default()).unwrap();
    assert_eq!(*vu.lock().unwrap(), Some(true));
    // aucun serveur : le message revient dans la zone de saisie, sans laisser de conversation vide derrière lui
    let mut a = agent("rendu", "http://127.0.0.1:9", 32_768);
    let mut e = Ecran::default();
    a.annule.store(true, Ordering::Relaxed);
    let _ = a.tour("Bonjour", &mut e);
    if e.0.iter().any(|t| t == "rendu: Bonjour") {
        assert!(!a.session.fichier.exists());
    }
}

#[test]
fn un_appel_illisible_est_redemande() {
    let (adresse, recues) = serveur(|n, _| {
        if n == 1 {
            json!({"content": "Je corrige.\n<tool_call>\n{\"name\": \"Edit\", \"arguments\": {\"file_path\": \"C:\\projet\\a.rs\"}}\n</tool_call>"})
        } else {
            json!({"content": "Fini."})
        }
    });
    let mut a = agent("illisible", &adresse, 32_768);
    assert_eq!(a.tour("Corrige", &mut Ecran::default()).unwrap(), "Fini.");
    assert_eq!(recues.lock().unwrap().len(), 2);
}

#[test]
fn revenir_a_un_message_resume_ne_coupe_rien() {
    let mut a = agent("revenir", "http://127.0.0.1:9", 32_768);
    let p = |t: &str| json!({"role": "user", "content": t});
    let r = |t: &str| json!({"role": "assistant", "content": t});
    a.messages = vec![p(&format!("{}\n\nrésumé", entete_resume())), p("demande 4"), r("réponse 4"), p("demande 5"), r("réponse 5")];
    assert_eq!(a.rembobiner(1, "demande 1"), None);
    assert_eq!(a.messages.len(), 5);
    assert_eq!(a.rembobiner(5, "demande 5").as_deref(), Some("demande 5"));
    assert_eq!(a.messages.len(), 3);
}

#[test]
fn une_petite_memoire_est_dite_et_ne_resume_pas_sans_fin() {
    let (adresse, recues) = serveur(|n, d| {
        if d["messages"].as_array().unwrap().last().unwrap().to_string().contains("RÉSUMÉ DEMANDÉ") {
            return json!({"content": "Note courte."});
        }
        if n > 40 { json!({"content": "Fini."}) } else { appel("Glob", json!({"pattern": format!("*.z{n}")})) }
    });
    let mut a = agent("petite", &adresse, 8_192);
    let mut e = Ecran::default();
    let _ = a.tour("Cherche", &mut e);
    let r = recues.lock().unwrap();
    let resumes = r.iter().filter(|d| d["messages"].as_array().unwrap().last().unwrap().to_string().contains("RÉSUMÉ DEMANDÉ")).count();
    assert!(resumes * 4 <= r.len(), "{resumes} résumés pour {} demandes", r.len());
    assert!(e.0.iter().any(|t| t.contains("8192")), "{:?}", e.0);
}

#[test]
fn un_reglage_illisible_est_dit() {
    let a = agent("reglages", "http://127.0.0.1:9", 32_768);
    std::fs::write(dossier_appli().join("settings.json"), "{\"mode\": \"plan\",\n \"model\": \"x\",}").unwrap();
    let avis = Config::charger(a.cfg.cwd.clone(), None).avis_reglages_ignores().unwrap_or_default();
    assert!(avis.contains("settings.json") && avis.contains('2'), "{avis}");
    std::fs::write(dossier_appli().join("settings.json"), "{\"mode\": \"plan\"}").unwrap();
    assert_eq!(Config::charger(a.cfg.cwd.clone(), None).avis_reglages_ignores(), None);
}

#[test]
fn un_dossier_reseau_garde_son_adresse() {
    let net = |c: &str| crate::tools::sans_prefixe_long(std::path::Path::new(c)).display().to_string();
    assert_eq!(net("\\\\?\\UNC\\serveur\\partage\\projet"), "\\\\serveur\\partage\\projet");
    assert_eq!(net("\\\\?\\C:\\projet"), "C:\\projet");
    assert_eq!(net("C:\\projet"), "C:\\projet");
}
