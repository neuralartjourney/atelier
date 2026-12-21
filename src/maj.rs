//! La mise à jour d'Atelier, sur demande : un clic cherche la dernière version publiée, un second la télécharge,
//! vérifie son empreinte SHA-256 et la met à la place du programme. L'ancien programme est gardé à côté
//! (« atelier.exe.ancien »). Rien n'est demandé au réseau tant que la personne n'a pas cliqué.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Le dépôt des versions publiées : celui du projet.
const DEPOT: &str = env!("CARGO_PKG_REPOSITORY");
/// Un programme plus gros que cela n'est pas le nôtre.
const TAILLE_MAX: u64 = 200 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Etat {
    #[default]
    Repos,
    Recherche,
    AJour,
    /// Une version plus récente existe : son numéro, sans le « v ».
    Disponible(String),
    Telechargement(String),
    /// La nouvelle version est en place : elle servira à la prochaine ouverture.
    Installee(String),
    Erreur(String),
}

/// Les nombres d'un numéro de version : « v0.3.2 » donne [0, 3, 2].
fn nombres(version: &str) -> Vec<u64> {
    version.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map_while(|m| m.parse().ok()).collect()
}

/// Vrai si `autre` est une version plus récente que `actuelle`.
pub fn plus_recente(autre: &str, actuelle: &str) -> bool {
    let (a, b) = (nombres(autre), nombres(actuelle));
    !a.is_empty() && a > b
}

/// L'adresse de l'interface de GitHub pour ce dépôt.
fn adresse_api() -> Option<String> {
    let chemin = DEPOT.trim_end_matches('/').strip_prefix("https://github.com/")?;
    Some(format!("https://api.github.com/repos/{chemin}/releases/latest"))
}

/// Cherche la dernière version publiée. Rend son numéro si elle est plus récente que celle-ci.
pub fn chercher() -> Result<Option<String>, String> {
    let adresse = adresse_api().ok_or_else(|| t!("L'adresse du dépôt est inconnue.").to_string())?;
    let agent = crate::api::agent_http(Duration::from_secs(20));
    let texte = agent
        .get(&adresse)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| t!("GitHub ne répond pas : {e}", e = e).to_string())?
        .into_string()
        .map_err(|e| t!("Réponse de GitHub illisible : {e}", e = e).to_string())?;
    let v: serde_json::Value = serde_json::from_str(&texte).map_err(|e| t!("Réponse de GitHub illisible : {e}", e = e).to_string())?;
    let nom = v.get("tag_name").and_then(|t| t.as_str()).ok_or_else(|| t!("Aucune version publiée n'a été trouvée.").to_string())?;
    let propre = nom.trim().trim_start_matches(['v', 'V']);
    if propre.is_empty() || !propre.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err(t!("Numéro de version inattendu : {nom}", nom = nom).to_string());
    }
    Ok(plus_recente(propre, env!("CARGO_PKG_VERSION")).then(|| propre.to_string()))
}

fn telecharger(agent: &ureq::Agent, adresse: &str, max: u64) -> Result<Vec<u8>, String> {
    let rep = agent.get(adresse).call().map_err(|e| t!("Téléchargement impossible : {e}", e = e).to_string())?;
    let mut octets = Vec::new();
    rep.into_reader().take(max + 1).read_to_end(&mut octets).map_err(|e| t!("Téléchargement interrompu : {e}", e = e).to_string())?;
    if octets.len() as u64 > max {
        return Err(t!("Le fichier téléchargé est trop gros : rien n'est installé.").to_string());
    }
    Ok(octets)
}

/// Télécharge le programme de la version donnée et vérifie son empreinte publiée.
fn obtenir(version: &str) -> Result<Vec<u8>, String> {
    let agent = crate::api::agent_http(Duration::from_secs(120));
    let base = format!("{}/releases/download/v{version}", DEPOT.trim_end_matches('/'));
    let attendu = String::from_utf8_lossy(&telecharger(&agent, &format!("{base}/atelier.exe.sha256"), 4096)?).to_lowercase();
    let attendu = attendu.split_whitespace().next().unwrap_or("").to_string();
    if attendu.len() != 64 || !attendu.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(t!("L'empreinte publiée est illisible : rien n'est installé.").to_string());
    }
    let programme = telecharger(&agent, &format!("{base}/atelier.exe"), TAILLE_MAX)?;
    if sha256(&programme) != attendu || !programme.starts_with(b"MZ") {
        return Err(t!("Le programme téléchargé ne correspond pas à son empreinte : rien n'est installé.").to_string());
    }
    Ok(programme)
}

/// Télécharge la version donnée, vérifie son empreinte et la met à la place du programme en cours.
pub fn installer(version: &str) -> Result<(), String> {
    let programme = obtenir(version)?;
    let ici = std::env::current_exe().map_err(|e| t!("Emplacement du programme introuvable : {e}", e = e).to_string())?;
    remplacer(&ici, &programme)
}

fn a_cote(programme: &Path, suffixe: &str) -> PathBuf {
    let mut nom = programme.file_name().unwrap_or_default().to_os_string();
    nom.push(suffixe);
    programme.with_file_name(nom)
}

/// Met `contenu` à la place de `programme`, qui peut être en train de tourner : Windows permet de le renommer.
/// L'ancien reste à côté sous le nom « … .ancien ». Si la mise en place échoue, l'ancien reprend sa place.
pub fn remplacer(programme: &Path, contenu: &[u8]) -> Result<(), String> {
    let (neuf, ancien) = (a_cote(programme, ".neuf"), a_cote(programme, ".ancien"));
    let echec = |e: std::io::Error| t!("Le programme n'a pas pu être remplacé : {e}", e = e).to_string();
    std::fs::write(&neuf, contenu).map_err(echec)?;
    // un « .ancien » d'une mise à jour précédente peut encore tourner : il est alors écarté sous un autre nom
    if ancien.exists() && std::fs::remove_file(&ancien).is_err() {
        let _ = std::fs::rename(&ancien, a_cote(programme, &format!(".ancien-{}", chrono::Local::now().format("%Y%m%d-%H%M%S"))));
    }
    if let Err(e) = std::fs::rename(programme, &ancien) {
        let _ = std::fs::remove_file(&neuf);
        return Err(echec(e));
    }
    if let Err(e) = std::fs::rename(&neuf, programme) {
        let _ = std::fs::rename(&ancien, programme);
        let _ = std::fs::remove_file(&neuf);
        return Err(echec(e));
    }
    Ok(())
}

/// L'empreinte SHA-256, calculée par morceaux : `ajouter` autant de fois qu'il faut, puis `finir`.
pub struct Sha256 {
    h: [u32; 8],
    reste: Vec<u8>,
    longueur: u64,
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be,
    0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa,
    0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85,
    0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
    0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f,
    0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn tasser(h: &mut [u32; 8], bloc: &[u8]) {
    let mut w = [0u32; 64];
    for (i, mot) in bloc.chunks_exact(4).enumerate() {
        w[i] = u32::from_be_bytes([mot[0], mot[1], mot[2], mot[3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }
    let mut v = *h;
    for i in 0..64 {
        let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
        let choix = (v[4] & v[5]) ^ (!v[4] & v[6]);
        let t1 = v[7].wrapping_add(s1).wrapping_add(choix).wrapping_add(K[i]).wrapping_add(w[i]);
        let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
        let majorite = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
        let t2 = s0.wrapping_add(majorite);
        v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
    }
    for (a, b) in h.iter_mut().zip(v) {
        *a = a.wrapping_add(b);
    }
}

impl Sha256 {
    pub fn nouveau() -> Self {
        Sha256 {
            h: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19],
            reste: Vec::new(),
            longueur: 0,
        }
    }

    pub fn ajouter(&mut self, donnees: &[u8]) {
        self.longueur += donnees.len() as u64;
        self.reste.extend_from_slice(donnees);
        let entier = self.reste.len() / 64 * 64;
        for bloc in self.reste[..entier].chunks_exact(64) {
            tasser(&mut self.h, bloc);
        }
        self.reste.drain(..entier);
    }

    /// L'empreinte, en lettres hexadécimales minuscules.
    pub fn finir(mut self) -> String {
        let bits = self.longueur * 8;
        let mut fin = std::mem::take(&mut self.reste);
        fin.push(0x80);
        while fin.len() % 64 != 56 {
            fin.push(0);
        }
        fin.extend_from_slice(&bits.to_be_bytes());
        for bloc in fin.chunks_exact(64) {
            tasser(&mut self.h, bloc);
        }
        self.h.iter().map(|x| format!("{x:08x}")).collect()
    }
}

/// L'empreinte SHA-256 d'une suite d'octets, en lettres hexadécimales minuscules.
pub fn sha256(donnees: &[u8]) -> String {
    let mut s = Sha256::nouveau();
    s.ajouter(donnees);
    s.finir()
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn empreintes_connues() {
        assert_eq!(sha256(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // plus d'un bloc, et une longueur qui tombe sur la limite du remplissage (55, 56 et 64 octets)
        assert_eq!(
            sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(sha256(&[b'a'; 55]), "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318");
        assert_eq!(sha256(&[b'a'; 64]), "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb");
    }

    #[test]
    fn comparaison_des_versions() {
        assert!(plus_recente("v0.3.3", "0.3.2"));
        assert!(plus_recente("0.10.0", "0.9.9"));
        assert!(plus_recente("1.0", "0.9.9"));
        assert!(!plus_recente("0.3.2", "0.3.2"));
        assert!(!plus_recente("0.3.1", "0.3.2"));
        assert!(!plus_recente("n'importe quoi", "0.3.2"));
    }

    /// Par le réseau, donc à lancer exprès : cargo test reseau -- --ignored
    #[test]
    #[ignore]
    fn reseau_la_version_publiee_se_telecharge_et_se_verifie() {
        let derniere = chercher().expect("GitHub joignable");
        println!("plus récente que celle-ci : {derniere:?}");
        let programme = obtenir("0.3.1").expect("téléchargement vérifié");
        assert_eq!(sha256(&programme), "9cb9bb7c0e9814ef4db9276ccf4f33fc66f135fd976d7f3303adcbce36ff0a07");
        assert!(obtenir("0.0.0").is_err());
    }

    #[test]
    fn le_programme_est_remplace_et_l_ancien_garde() {
        let d = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("essais").join("maj");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("atelier.exe");
        std::fs::write(&p, b"ancien").unwrap();
        remplacer(&p, b"neuf").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"neuf");
        assert_eq!(std::fs::read(d.join("atelier.exe.ancien")).unwrap(), b"ancien");
        assert!(!d.join("atelier.exe.neuf").exists());
        // une seconde mise à jour : l'ancien d'avant laisse sa place
        remplacer(&p, b"plus neuf").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"plus neuf");
        assert_eq!(std::fs::read(d.join("atelier.exe.ancien")).unwrap(), b"neuf");
    }
}
