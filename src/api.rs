//! Dialogue avec le serveur du modèle (format « chat/completions », réponse au fil de l'eau).

use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

/// La clé d'accès envoyée au serveur (« Authorization: Bearer ») sur chaque demande /v1, s'il en faut une.
static CLE: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// Retient la clé à envoyer (appelé quand les réglages sont lus ou que le modèle change).
pub fn regler_cle(cle: Option<String>) {
    if let Ok(mut c) = CLE.write() {
        *c = cle;
    }
}

pub fn cle() -> Option<String> {
    CLE.read().ok().and_then(|c| c.clone())
}

#[derive(Clone, Debug, Default)]
pub struct AppelOutil {
    pub id: String,
    pub nom: String,
    pub arguments: String,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Usage {
    pub prompt: u64,
    pub reponse: u64,
    pub en_cache: u64,
    pub reflexion: u64,
}

#[derive(Debug, Default)]
pub struct Reponse {
    pub texte: String,
    pub reflexion: String,
    pub appels: Vec<AppelOutil>,
    pub fin: String,
    pub usage: Option<Usage>,
    pub vitesse: Option<f64>,
}

/// Ce qui arrive pendant que le modèle écrit.
pub enum Flux {
    Reflexion(String),
    Texte(String),
    OutilDebut(String),
    Lecture { fait: u64, total: u64 },
}

#[derive(Debug)]
pub enum ErreurApi {
    Injoignable(String),
    Contexte(String),
    Serveur(u16, String),
    Flux(String),
    Annule,
}

impl ErreurApi {
    pub fn message(&self) -> String {
        match self {
            ErreurApi::Injoignable(m) => t!(
                "Le serveur du modèle ne répond pas ({m}). Lancez Strata, ou tapez /demarrer.",
                m = m
            ),
            ErreurApi::Contexte(m) => t!("La conversation ne tient plus dans la mémoire du modèle : {m}", m = m),
            ErreurApi::Serveur(code, m) => t!("Le serveur a répondu une erreur {code} : {m}", code = code, m = m),
            ErreurApi::Flux(m) => t!("La réponse s'est interrompue : {m}", m = m),
            ErreurApi::Annule => t!("Interrompu.").to_string(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Sante {
    pub modele: String,
    pub max_context: u64,
    pub charge: bool,
    pub images: bool,
}

pub fn agent_http(lecture: Duration) -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(lecture)
        .user_agent(concat!("atelier/", env!("CARGO_PKG_VERSION")));
    if let Ok(tls) = native_tls::TlsConnector::new() {
        b = b.tls_connector(Arc::new(tls));
    }
    b.build()
}

/// Pour les petites questions : un délai court en tout. Le chiffrement n'est préparé que pour une adresse « https ».
fn agent_court(base_url: &str, delai: Duration) -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new().timeout(delai);
    if base_url.starts_with("https://") {
        if let Ok(tls) = native_tls::TlsConnector::new() {
            b = b.tls_connector(Arc::new(tls));
        }
    }
    b.build()
}

/// Ce que « /health » dit des images : « vision » pour la plupart des modèles, « images » pour d'autres (Muse-Glimmer).
fn lit_les_images(v: &Value) -> bool {
    match v.get("vision").filter(|o| !o.is_null()).or_else(|| v.get("images")) {
        Some(Value::Bool(b)) => *b,
        Some(o) => o.get("enabled").and_then(Value::as_bool).unwrap_or(false),
        None => false,
    }
}

/// Demande au serveur s'il est prêt. Ne fait pas travailler le modèle.
/// LM Studio et Ollama n'ont pas la page « /health » de Strata (LM Studio y répond par une erreur) : s'ils donnent
/// leur liste de modèles, ils sont prêts.
pub fn sante(base_url: &str, delai: Duration) -> Option<Sante> {
    let agent = agent_court(base_url, delai);
    let lue = match agent.get(&format!("{base_url}/health")).call() {
        Ok(rep) => serde_json::from_reader::<_, Value>(rep.into_reader()).ok(),
        // llama.cpp (llama-server) répond « 503 » tant qu'il charge le modèle : il est là, pas encore prêt
        Err(ureq::Error::Status(503, _)) => return Some(Sante { charge: false, ..Sante::default() }),
        Err(_) => None,
    };
    let Some(v) = lue.filter(|v| v.is_object() && v.get("error").is_none()) else {
        return lister_modeles(base_url, cle(), delai).map(|_| Sante { charge: true, ..Sante::default() });
    };
    let images = lit_les_images(&v);
    Some(Sante {
        modele: v.get("model").and_then(Value::as_str).unwrap_or("").to_string(),
        max_context: v.get("max_context").and_then(Value::as_u64).unwrap_or(0),
        charge: v.get("loaded").and_then(Value::as_bool).unwrap_or(true),
        images,
    })
}

/// Ce qu'un autre programme dit du modèle chargé : la taille réelle de sa mémoire (0 si elle n'est pas dite) et s'il
/// lit les images (None si ce n'est pas dit). LM Studio le dit sur « /api/v0/models », Ollama sur « /api/ps ».
/// Sans cela, la taille serait supposée, et un serveur réglé plus petit couperait la conversation sans prévenir.
pub fn details_externes(base_url: &str, modele: &str, delai: Duration) -> (u64, Option<bool>) {
    let agent = agent_court(base_url, delai);
    let lire = |chemin: &str| -> Option<Value> {
        let mut demande = agent.get(&format!("{base_url}{chemin}"));
        if let Some(c) = cle() {
            demande = demande.set("Authorization", &format!("Bearer {c}"));
        }
        serde_json::from_reader(demande.call().ok()?.into_reader()).ok()
    };
    details_depuis(lire("/api/v0/models").as_ref(), None, modele).or_else(|| details_depuis(None, lire("/api/ps").as_ref(), modele)).unwrap_or((0, None))
}

/// Lit la réponse de LM Studio (`lm`) ou d'Ollama (`ollama`) pour ce modèle. None si le modèle n'y est pas.
fn details_depuis(lm: Option<&Value>, ollama: Option<&Value>, modele: &str) -> Option<(u64, Option<bool>)> {
    let pareil = |nom: Option<&str>| nom.is_some_and(|n| n.eq_ignore_ascii_case(modele) || n.eq_ignore_ascii_case(&format!("{modele}:latest")));
    if let Some(liste) = lm.and_then(|v| v.get("data")).and_then(Value::as_array) {
        let m = liste.iter().find(|m| pareil(m.get("id").and_then(Value::as_str)))?;
        // la taille n'est sûre que pour un modèle chargé : « max_context_length » n'est que le plus grand réglage possible
        let taille = m.get("loaded_context_length").and_then(Value::as_u64).unwrap_or(0);
        let vision = m.get("type").and_then(Value::as_str).map(|t| t == "vlm");
        return Some((taille, vision));
    }
    let liste = ollama.and_then(|v| v.get("models")).and_then(Value::as_array)?;
    let m = liste.iter().find(|m| pareil(m.get("name").and_then(Value::as_str)) || pareil(m.get("model").and_then(Value::as_str)))?;
    Some((m.get("context_length").and_then(Value::as_u64).unwrap_or(0), None))
}

/// Les modèles que propose un serveur « comme OpenAI » (LM Studio, Ollama, llama.cpp...) : sa page « /v1/models ».
/// Les modèles qui ne savent pas discuter (« embed... ») sont écartés. Rien si le serveur ne répond pas.
pub fn lister_modeles(base_url: &str, cle: Option<String>, delai: Duration) -> Option<Vec<String>> {
    let mut demande = agent_court(base_url, delai).get(&format!("{base_url}/v1/models"));
    if let Some(c) = cle {
        demande = demande.set("Authorization", &format!("Bearer {c}"));
    }
    let rep = demande.call().ok()?;
    let v: Value = serde_json::from_reader(rep.into_reader()).ok()?;
    let liste = v.get("data")?.as_array()?;
    Some(
        liste
            .iter()
            .filter_map(|m| m.get("id").and_then(Value::as_str))
            .filter(|id| !id.to_lowercase().contains("embed"))
            .map(str::to_string)
            .collect(),
    )
}

fn message_erreur(corps: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(corps) {
        if let Some(m) = v.pointer("/error/message").and_then(Value::as_str) {
            return m.to_string();
        }
        if let Some(m) = v.get("error").and_then(Value::as_str) {
            return m.to_string();
        }
    }
    corps.chars().take(400).collect()
}

fn parle_du_contexte(message: &str) -> bool {
    let m = message.to_lowercase();
    m.contains("context") && (m.contains("fit") || m.contains("exceed") || m.contains("too long") || m.contains("tokens"))
}

/// Envoie la demande et attend le début de la réponse.
fn envoyer(demande: ureq::Request, texte: &str) -> Result<ureq::Response, ErreurApi> {
    match demande.send_string(texte) {
        Ok(r) => Ok(r),
        // /health répond sans clé : le serveur semble prêt, mais il en demande une pour travailler
        Err(ureq::Error::Status(401, _)) => Err(ErreurApi::Serveur(
            401,
            t!("Le serveur de Strata demande une clé d'accès. Indiquez-la dans les réglages d'Atelier (« api_key »), ou arrêtez le Strata lancé à part (strata launch --stop) pour qu'Atelier lance le sien.").to_string(),
        )),
        Err(ureq::Error::Status(code, r)) => {
            let m = message_erreur(&r.into_string().unwrap_or_default());
            Err(if (code == 400 || code == 413) && parle_du_contexte(&m) { ErreurApi::Contexte(m) } else { ErreurApi::Serveur(code, m) })
        }
        Err(e) => Err(ErreurApi::Injoignable(e.to_string())),
    }
}

enum Ligne {
    Echec(ErreurApi),
    Donnee(String),
    Fin,
    Erreur(String),
}

/// Envoie la conversation et lit la réponse morceau par morceau.
pub fn discuter(
    agent: &ureq::Agent,
    base_url: &str,
    corps: &Value,
    annule: &Arc<AtomicBool>,
    sur: &mut dyn FnMut(Flux),
) -> Result<Reponse, ErreurApi> {
    let url = format!("{base_url}/v1/chat/completions");
    let texte = corps.to_string();
    let mut demande = agent.post(&url).set("Content-Type", "application/json");
    if let Some(cle) = cle() {
        demande = demande.set("Authorization", &format!("Bearer {cle}"));
    }
    // L'envoi et la lecture se font dans un fil à part : l'interruption est immédiate pour la personne, même quand
    // le serveur n'a pas encore commencé à répondre (LM Studio se tait tant qu'il lit la conversation),
    // et le fil ferme la connexion (ce qui arrête le modèle) dès la ligne suivante.
    let (tx, rx) = mpsc::channel::<Ligne>();
    let drapeau = annule.clone();
    std::thread::spawn(move || {
        let rep = match envoyer(demande, &texte) {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(Ligne::Echec(e));
                return;
            }
        };
        if drapeau.load(Ordering::Relaxed) {
            return;
        }
        let mut lecteur = BufReader::new(rep.into_reader());
        let mut tampon: Vec<u8> = Vec::new();
        loop {
            tampon.clear();
            match lecteur.read_until(b'\n', &mut tampon) {
                Ok(0) => {
                    let _ = tx.send(Ligne::Fin);
                    return;
                }
                Ok(_) => {
                    if drapeau.load(Ordering::Relaxed) {
                        return;
                    }
                    let l = String::from_utf8_lossy(&tampon);
                    let l = l.trim_end_matches(['\r', '\n']);
                    if let Some(d) = l.strip_prefix("data:") {
                        if tx.send(Ligne::Donnee(d.trim_start().to_string())).is_err() {
                            return;
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send(Ligne::Erreur(e.to_string()));
                    return;
                }
            }
        }
    });

    let mut r = Reponse::default();
    let (mut fini, mut marque) = (false, false);
    loop {
        if annule.load(Ordering::Relaxed) {
            return Err(ErreurApi::Annule);
        }
        let ligne = match rx.recv_timeout(Duration::from_millis(80)) {
            Ok(l) => l,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let donnee = match ligne {
            Ligne::Donnee(d) => d,
            Ligne::Echec(e) => return Err(e),
            Ligne::Fin => break,
            Ligne::Erreur(e) => {
                if fini {
                    break;
                }
                return Err(ErreurApi::Flux(e));
            }
        };
        if donnee == "[DONE]" {
            marque = true;
            break;
        }
        let Ok(v) = serde_json::from_str::<Value>(&donnee) else { continue };
        if let Some(e) = v.get("error") {
            let m = e.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| e.to_string());
            if parle_du_contexte(&m) {
                return Err(ErreurApi::Contexte(m));
            }
            return Err(ErreurApi::Flux(m));
        }
        if let Some(pp) = v.get("prompt_progress") {
            let total = pp.get("total").and_then(Value::as_u64).unwrap_or(0);
            let fait = pp.get("processed").and_then(Value::as_u64).unwrap_or(0);
            if total > 0 {
                sur(Flux::Lecture { fait, total });
            }
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            r.usage = Some(Usage {
                prompt: u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0),
                reponse: u.get("completion_tokens").and_then(Value::as_u64).unwrap_or(0),
                en_cache: u.pointer("/prompt_tokens_details/cached_tokens").and_then(Value::as_u64).unwrap_or(0),
                reflexion: u.pointer("/completion_tokens_details/reasoning_tokens").and_then(Value::as_u64).unwrap_or(0),
            });
        }
        if let Some(t) = v.pointer("/timings/predicted_per_second").and_then(Value::as_f64) {
            r.vitesse = Some(t);
        }
        let Some(choix) = v.pointer("/choices/0") else { continue };
        if let Some(delta) = choix.get("delta") {
            let pense = delta
                .get("reasoning_content")
                .or_else(|| delta.get("reasoning"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if !pense.is_empty() {
                r.reflexion.push_str(pense);
                sur(Flux::Reflexion(pense.to_string()));
            }
            if let Some(t) = delta.get("content").and_then(Value::as_str) {
                if !t.is_empty() {
                    r.texte.push_str(t);
                    sur(Flux::Texte(t.to_string()));
                }
            }
            if let Some(liste) = delta.get("tool_calls").and_then(Value::as_array) {
                for a in liste {
                    // sans numéro d'ordre (certains serveurs) : un nouvel identifiant ouvre un appel, le reste suit le dernier
                    let i = match a.get("index").and_then(Value::as_u64) {
                        Some(i) => i as usize,
                        None => match a.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) {
                            Some(id) => r.appels.iter().position(|x| x.id == id).unwrap_or(r.appels.len()),
                            None => r.appels.len().saturating_sub(1),
                        },
                    };
                    while r.appels.len() <= i {
                        r.appels.push(AppelOutil::default());
                    }
                    if let Some(id) = a.get("id").and_then(Value::as_str) {
                        r.appels[i].id = id.to_string();
                    }
                    if let Some(n) = a.pointer("/function/name").and_then(Value::as_str) {
                        if r.appels[i].nom.is_empty() && !n.is_empty() {
                            sur(Flux::OutilDebut(n.to_string()));
                        }
                        r.appels[i].nom.push_str(n);
                    }
                    if let Some(args) = a.pointer("/function/arguments").and_then(Value::as_str) {
                        r.appels[i].arguments.push_str(args);
                    }
                }
            }
        }
        if let Some(f) = choix.get("finish_reason").and_then(Value::as_str) {
            r.fin = f.to_string();
            fini = true;
        }
    }
    if annule.load(Ordering::Relaxed) {
        return Err(ErreurApi::Annule);
    }
    if !fini && r.texte.is_empty() && r.reflexion.is_empty() && r.appels.is_empty() {
        return Err(ErreurApi::Flux(t!("le serveur a fermé la connexion sans rien répondre").to_string()));
    }
    if !fini && !marque {
        return Err(ErreurApi::Flux(t!("la réponse s'est arrêtée en route").to_string()));
    }
    r.appels.retain(|a| !a.nom.is_empty());
    for (i, a) in r.appels.iter_mut().enumerate() {
        if a.id.is_empty() {
            a.id = format!("appel_{i}");
        }
    }
    Ok(r)
}

/// Une question simple, sans affichage : sert aux résumés. `outils` : la même liste d'outils que le travail en
/// cours (le modèle ne doit pas s'en servir) ; ainsi le serveur reconnaît le début de la conversation qu'il a déjà lu.
#[allow(clippy::too_many_arguments)]
pub fn demander_simple(
    agent: &ureq::Agent,
    base_url: &str,
    modele: &str,
    messages: Vec<Value>,
    outils: Option<&Value>,
    effort: &str,
    annule: &Arc<AtomicBool>,
    sur: &mut dyn FnMut(Flux),
) -> Result<Reponse, ErreurApi> {
    let mut corps = json!({ "messages": messages, "stream": true, "return_progress": true, "stream_options": {"include_usage": true} });
    if let Some(o) = outils {
        corps["tools"] = o.clone();
    }
    // sans effort (moteur autre que Strata), rien n'est demandé : Ollama refuse la réflexion aux modèles qui n'en ont pas
    if !effort.is_empty() {
        corps["reasoning_effort"] = json!(effort);
    }
    if !modele.is_empty() {
        corps["model"] = json!(modele);
    }
    discuter(agent, base_url, &corps, annule, sur)
}

#[cfg(test)]
mod essais_moteur_externe {
    use super::*;
    use std::io::{Read, Write};

    /// Un faux LM Studio : pas de page « /health », une liste de modèles sur « /v1/models ».
    fn faux_lm_studio() -> String {
        let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let adresse = format!("http://{}", ecoute.local_addr().unwrap());
        std::thread::spawn(move || {
            for flux in ecoute.incoming().flatten().take(8) {
                let mut flux = flux;
                let mut tampon = [0u8; 2048];
                let n = flux.read(&mut tampon).unwrap_or(0);
                let demande = String::from_utf8_lossy(&tampon[..n]).to_string();
                let (etat, corps) = if demande.starts_with("GET /v1/models") {
                    ("200 OK", r#"{"object":"list","data":[{"id":"qwen3-8b"},{"id":"text-embedding-nomic-embed-text-v1.5"},{"id":"gemma-3-12b"}]}"#)
                } else {
                    // comme LM Studio : « 200 » avec une erreur dans le corps
                    ("200 OK", r#"{"error":"Unexpected endpoint or method. (GET /health)"}"#)
                };
                let _ = write!(flux, "HTTP/1.1 {etat}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{corps}", corps.len());
            }
        });
        adresse
    }

    #[test]
    fn lm_studio_ou_ollama_sont_reconnus_par_leur_liste_de_modeles() {
        let adresse = faux_lm_studio();
        let liste = lister_modeles(&adresse, None, Duration::from_secs(2)).unwrap();
        assert_eq!(liste, vec!["qwen3-8b".to_string(), "gemma-3-12b".to_string()]);
        let s = sante(&adresse, Duration::from_secs(2)).expect("le serveur doit être vu comme prêt");
        assert!(s.charge);
        assert!(s.modele.is_empty(), "le modèle choisi par la personne ne doit pas être remplacé");
        assert!(sante("http://127.0.0.1:9", Duration::from_millis(300)).is_none());
    }

    #[test]
    fn la_taille_de_memoire_d_un_autre_programme_est_lue() {
        let lm = json!({"data": [
            {"id": "qwen3-8b", "type": "llm", "state": "loaded", "max_context_length": 131072, "loaded_context_length": 8192},
            {"id": "gemma-3-12b", "type": "vlm", "state": "not-loaded", "max_context_length": 131072}]});
        assert_eq!(details_depuis(Some(&lm), None, "qwen3-8b"), Some((8192, Some(false))));
        // pas chargé : la taille n'est pas connue, mais on sait qu'il lit les images
        assert_eq!(details_depuis(Some(&lm), None, "gemma-3-12b"), Some((0, Some(true))));
        assert_eq!(details_depuis(Some(&lm), None, "inconnu"), None);
        let ollama = json!({"models": [{"name": "gemma4:latest", "model": "gemma4:latest", "context_length": 4096}]});
        assert_eq!(details_depuis(None, Some(&ollama), "gemma4"), Some((4096, None)));
        assert_eq!(details_depuis(None, Some(&ollama), "autre"), None);
    }
}

#[cfg(test)]
mod essais_sante {
    use serde_json::json;

    #[test]
    fn la_lecture_des_images_est_reconnue_sous_ses_deux_noms() {
        let lit = |v| super::lit_les_images(&v);
        assert!(lit(json!({"vision": {"enabled": true}})) && lit(json!({"vision": true})));
        assert!(lit(json!({"family": "muse", "images": true})));
        assert!(!lit(json!({"vision": {"enabled": false}, "images": true})) && !lit(json!({"images": false})) && !lit(json!({})));
    }
}
