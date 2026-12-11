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
        .user_agent("atelier/0.1");
    if let Ok(tls) = native_tls::TlsConnector::new() {
        b = b.tls_connector(Arc::new(tls));
    }
    b.build()
}

/// Demande au serveur s'il est prêt. Ne fait pas travailler le modèle.
pub fn sante(base_url: &str, delai: Duration) -> Option<Sante> {
    let agent = ureq::AgentBuilder::new().timeout(delai).build();
    let rep = agent.get(&format!("{base_url}/health")).call().ok()?;
    let v: Value = serde_json::from_reader(rep.into_reader()).ok()?;
    let images = match v.get("vision") {
        Some(Value::Bool(b)) => *b,
        Some(o) => o.get("enabled").and_then(Value::as_bool).unwrap_or(false),
        None => false,
    };
    Some(Sante {
        modele: v.get("model").and_then(Value::as_str).unwrap_or("").to_string(),
        max_context: v.get("max_context").and_then(Value::as_u64).unwrap_or(0),
        charge: v.get("loaded").and_then(Value::as_bool).unwrap_or(true),
        images,
    })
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

enum Ligne {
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
    let rep = match demande.send_string(&texte) {
        Ok(r) => r,
        Err(ureq::Error::Status(401, _)) => {
            // /health répond sans clé : le serveur semble prêt, mais il en demande une pour travailler
            return Err(ErreurApi::Serveur(
                401,
                t!("Le serveur de Strata demande une clé d'accès. Indiquez-la dans les réglages d'Atelier (« api_key »), ou arrêtez le Strata lancé à part (strata launch --stop) pour qu'Atelier lance le sien.").to_string(),
            ));
        }
        Err(ureq::Error::Status(code, r)) => {
            let corps = r.into_string().unwrap_or_default();
            let m = message_erreur(&corps);
            if (code == 400 || code == 413) && parle_du_contexte(&m) {
                return Err(ErreurApi::Contexte(m));
            }
            return Err(ErreurApi::Serveur(code, m));
        }
        Err(e) => return Err(ErreurApi::Injoignable(e.to_string())),
    };

    // La lecture se fait dans un fil à part : l'interruption est immédiate pour la personne,
    // et le fil ferme la connexion (ce qui arrête le modèle) dès la ligne suivante.
    let (tx, rx) = mpsc::channel::<Ligne>();
    let drapeau = annule.clone();
    std::thread::spawn(move || {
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
    let mut fini = false;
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
            Ligne::Fin => break,
            Ligne::Erreur(e) => {
                if fini {
                    break;
                }
                return Err(ErreurApi::Flux(e));
            }
        };
        if donnee == "[DONE]" {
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
                    let i = a.get("index").and_then(Value::as_u64).unwrap_or(r.appels.len() as u64) as usize;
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
    r.appels.retain(|a| !a.nom.is_empty());
    for (i, a) in r.appels.iter_mut().enumerate() {
        if a.id.is_empty() {
            a.id = format!("appel_{i}");
        }
    }
    Ok(r)
}

/// Une question simple, sans outils ni affichage : sert aux résumés.
pub fn demander_simple(
    agent: &ureq::Agent,
    base_url: &str,
    modele: &str,
    messages: Vec<Value>,
    effort: &str,
    annule: &Arc<AtomicBool>,
    sur: &mut dyn FnMut(Flux),
) -> Result<Reponse, ErreurApi> {
    let mut corps = json!({ "messages": messages, "stream": true, "reasoning_effort": effort, "return_progress": true });
    if !modele.is_empty() {
        corps["model"] = json!(modele);
    }
    discuter(agent, base_url, &corps, annule, sur)
}
