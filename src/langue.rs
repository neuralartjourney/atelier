//! Les langues de l'interface.
//!
//! Le français est écrit directement dans le code : `t!("Nouvelle conversation")`. Les autres langues sont des
//! dictionnaires « texte français → traduction », un fichier JSON par langue dans le dossier `langues/`, embarqués
//! dans le programme. Un fichier `langues/xx.json` posé dans le dossier des données de l'appli ajoute ou corrige
//! une langue sans reconstruire le programme. Un texte sans traduction retombe sur l'anglais, puis sur le français.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::RwLock;

/// Variable qui impose la langue (les essais automatiques s'en servent pour rester en français).
pub const VARIABLE_LANGUE: &str = "ATELIER_LANG";

/// Les langues livrées avec le programme : code, nom dans la langue elle-même, dictionnaire.
const LIVREES: &[(&str, &str, &str)] = &[
    ("fr", "Français", "{}"),
    ("en", "English", include_str!("../langues/en.json")),
    ("es", "Español", include_str!("../langues/es.json")),
    ("pt", "Português", include_str!("../langues/pt.json")),
    ("it", "Italiano", include_str!("../langues/it.json")),
    ("de", "Deutsch", include_str!("../langues/de.json")),
    ("nl", "Nederlands", include_str!("../langues/nl.json")),
    ("pl", "Polski", include_str!("../langues/pl.json")),
    ("ru", "Русский", include_str!("../langues/ru.json")),
    ("uk", "Українська", include_str!("../langues/uk.json")),
    ("tr", "Türkçe", include_str!("../langues/tr.json")),
    ("zh", "Chinese / 中文", include_str!("../langues/zh.json")),
    ("ja", "Japanese / 日本語", include_str!("../langues/ja.json")),
    ("ko", "Korean / 한국어", include_str!("../langues/ko.json")),
];

struct Etat {
    code: String,
    dico: HashMap<String, &'static str>,
}

static ETAT: RwLock<Option<Etat>> = RwLock::new(None);

/// Le texte dans la langue choisie ; le texte français lui-même s'il n'a pas de traduction.
pub fn tr(fr: &'static str) -> &'static str {
    match ETAT.read() {
        Ok(etat) => etat.as_ref().and_then(|e| e.dico.get(fr).copied()).unwrap_or(fr),
        Err(_) => fr,
    }
}

/// Traduit un texte écrit en dur. Avec des valeurs, chaque « {nom} » du texte est remplacé :
/// `t!("Bonjour {nom}", nom = prenom)`. Sans valeur le résultat est un `&'static str`, sinon une `String`.
#[macro_export]
macro_rules! t {
    ($fr:literal) => {
        $crate::langue::tr($fr)
    };
    ($fr:literal, $($cle:ident = $val:expr),+ $(,)?) => {{
        let mut texte = $crate::langue::tr($fr).to_string();
        $( texte = texte.replace(concat!("{", stringify!($cle), "}"), &($val).to_string()); )+
        texte
    }};
}

/// Comme `t!`, pour un texte destiné au modèle (consigne, description d'outil, résultat d'outil) et non à la
/// personne. Les dictionnaires autres que l'anglais peuvent ne pas les traduire : ils retombent alors sur l'anglais.
#[macro_export]
macro_rules! tm {
    ($($tout:tt)*) => {
        $crate::t!($($tout)*)
    };
}

/// Note un texte à traduire là où `t!` ne peut pas servir (une constante, un tableau de constantes) : le texte
/// reste tel quel, et c'est à l'endroit où il est affiché qu'on le traduit, avec `crate::langue::tr(texte)`.
/// Cette marque sert aussi à retrouver tous les textes pour préparer les dictionnaires.
#[macro_export]
macro_rules! tn {
    ($fr:literal) => {
        $fr
    };
}

/// Le code de la langue en cours (« fr », « en »…).
pub fn code() -> String {
    ETAT.read().ok().and_then(|e| e.as_ref().map(|e| e.code.clone())).unwrap_or_else(|| "fr".to_string())
}

/// Ramène « en-US », « EN » ou « en_GB » à « en ».
pub fn normaliser(code: &str) -> String {
    code.trim().split(['-', '_', '.']).next().unwrap_or("").to_lowercase()
}

fn dossier_externe() -> PathBuf {
    crate::config::dossier_appli().join("langues")
}

fn lire_dico(texte: &str) -> HashMap<String, String> {
    let texte = texte.trim_start_matches('\u{feff}');
    let Ok(serde_json::Value::Object(objet)) = serde_json::from_str::<serde_json::Value>(texte) else {
        return HashMap::new();
    };
    objet
        .into_iter()
        .filter_map(|(cle, valeur)| valeur.as_str().filter(|v| !v.is_empty()).map(|v| (cle, v.to_string())))
        .collect()
}

/// Les langues disponibles : celles livrées, puis celles posées dans le dossier des données de l'appli.
pub fn disponibles() -> Vec<(String, String)> {
    let mut liste: Vec<(String, String)> = LIVREES.iter().map(|(c, n, _)| (c.to_string(), n.to_string())).collect();
    if let Ok(dossier) = std::fs::read_dir(dossier_externe()) {
        for fichier in dossier.flatten() {
            let chemin = fichier.path();
            if chemin.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(code) = chemin.file_stem().and_then(|s| s.to_str()).map(normaliser) else { continue };
            if !code.is_empty() && !liste.iter().any(|(c, _)| *c == code) {
                liste.push((code.clone(), code));
            }
        }
    }
    liste
}

/// Vrai si cette langue a un dictionnaire (livré ou posé dans le dossier des données).
pub fn connue(code: &str) -> bool {
    let code = normaliser(code);
    disponibles().iter().any(|(c, _)| *c == code)
}

/// Choisit la langue de l'interface. Une langue inconnue donne l'anglais.
pub fn choisir(code: &str) {
    let mut code = normaliser(code);
    if !connue(&code) {
        code = "en".to_string();
    }
    let mut textes: HashMap<String, String> = HashMap::new();
    if code != "fr" {
        // L'anglais d'abord, comme filet ; la langue demandée par-dessus ; puis le fichier de la personne.
        for cherche in ["en", code.as_str()] {
            if let Some((_, _, contenu)) = LIVREES.iter().find(|(c, _, _)| *c == cherche) {
                textes.extend(lire_dico(contenu));
            }
        }
    }
    if let Ok(contenu) = std::fs::read_to_string(dossier_externe().join(format!("{code}.json"))) {
        textes.extend(lire_dico(&contenu));
    }
    // Les textes vivent autant que le programme : on les confie à la mémoire une fois pour toutes.
    let dico = textes.into_iter().map(|(cle, v)| (cle, &*Box::leak(v.into_boxed_str()))).collect();
    if let Ok(mut etat) = ETAT.write() {
        *etat = Some(Etat { code, dico });
    }
}

/// La langue demandée : l'option de lancement, puis la variable ATELIER_LANG, puis le réglage, puis celle de Windows.
pub fn choisir_au_demarrage(option: Option<&str>, reglage: Option<&str>) {
    let variable = std::env::var(VARIABLE_LANGUE).ok().filter(|v| !v.trim().is_empty());
    let code = option
        .map(str::to_string)
        .or(variable)
        .or_else(|| reglage.map(str::to_string))
        .unwrap_or_else(langue_du_systeme);
    choisir(&code);
}

/// La langue d'affichage de Windows, ramenée à un code de deux lettres ; l'anglais si elle n'est pas reconnue.
#[cfg(windows)]
pub fn langue_du_systeme() -> String {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // Les dix bits de poids faible désignent la langue, sans le pays.
    let langue = unsafe { GetUserDefaultUILanguage() } & 0x03ff;
    let code = match langue {
        0x0c => "fr",
        0x09 => "en",
        0x0a => "es",
        0x07 => "de",
        0x10 => "it",
        0x16 => "pt",
        0x13 => "nl",
        0x15 => "pl",
        0x19 => "ru",
        0x22 => "uk",
        0x1f => "tr",
        0x05 => "cs",
        0x18 => "ro",
        0x1d => "sv",
        0x06 => "da",
        0x14 => "no",
        0x0b => "fi",
        0x0e => "hu",
        0x08 => "el",
        0x04 => "zh",
        0x11 => "ja",
        0x12 => "ko",
        0x2a => "vi",
        0x21 => "id",
        _ => "en",
    };
    code.to_string()
}

#[cfg(not(windows))]
pub fn langue_du_systeme() -> String {
    let brut = std::env::var("LC_ALL").or_else(|_| std::env::var("LANG")).unwrap_or_default();
    let code = normaliser(&brut);
    if code.len() == 2 { code } else { "en".to_string() }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn un_code_de_langue_est_ramene_a_deux_lettres() {
        assert_eq!(normaliser("en-US"), "en");
        assert_eq!(normaliser(" FR_fr.UTF-8 "), "fr");
    }

    #[test]
    fn sans_langue_choisie_le_texte_reste_en_francais() {
        assert_eq!(tr("Un texte que personne n'a traduit"), "Un texte que personne n'a traduit");
        assert_eq!(t!("Bonjour {nom}", nom = "Ada"), "Bonjour Ada");
    }

    #[test]
    fn les_dictionnaires_livres_sont_lisibles() {
        for (code, _, contenu) in LIVREES {
            assert!(serde_json::from_str::<serde_json::Value>(contenu).is_ok_and(|v| v.is_object()), "langues/{code}.json est illisible");
        }
    }
}
