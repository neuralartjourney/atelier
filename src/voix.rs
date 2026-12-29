//! La dictée : on parle, le texte s'écrit dans la zone de saisie pendant qu'on parle.
//!
//! Le micro est lu en continu par Windows lui-même (`waveIn` de winmm), en 16 kHz mono 16 bits. Pendant qu'on
//! parle, un fil relit régulièrement tout ce qui a été dit et envoie le texte reconnu jusque-là ; à la fin, une
//! dernière lecture donne le texte définitif. La reconnaissance se fait sur l'ordinateur, avec whisper.cpp
//! (https://github.com/ggml-org/whisper.cpp) : `parakeet-cli.exe` et un modèle Parakeet (très rapide sur le
//! processeur, conseillé), ou `whisper-cli.exe` et un modèle Whisper. Rien ne sort de l'ordinateur.
//!
//! Réglages (`settings.json`) : `voice_exe` (parakeet-cli.exe ou whisper-cli.exe), `voice_model` (le modèle .bin
//! qui va avec), `voice_language` (pour Whisper seulement : fr, en... ou auto ; Parakeet reconnaît la langue seul).
//! Sans réglage, Atelier les cherche dans `%USERPROFILE%\.atelier\voix\`.

use crate::config::Config;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Échantillons par seconde : le format que Whisper et Parakeet lisent sans conversion.
const FREQUENCE: u32 = 16_000;

/// Où en est la dictée.
pub enum Etat {
    Pret,
    /// Le micro écoute depuis cet instant.
    Enregistre(Instant),
    /// Le micro est coupé ; la dernière lecture est en cours depuis cet instant.
    Reconnait(Instant),
}

/// Ce que la dictée renvoie à la fenêtre.
pub enum Evenement {
    /// Le texte reconnu jusqu'ici (il peut encore changer).
    Partiel(String),
    /// Le texte définitif, ou ce qui n'a pas marché.
    Final(Result<String, String>),
}

pub struct Dictee {
    pub etat: Etat,
    pub recu: Option<Receiver<Evenement>>,
    arret: Arc<AtomicBool>,
    abandon: Arc<AtomicBool>,
}

/// Le programme de reconnaissance et son modèle, d'après les réglages ou le dossier `voix` d'Atelier.
pub fn trouver(cfg: &Config) -> Result<(PathBuf, PathBuf), String> {
    let dossier = crate::config::dossier_appli().join("voix");
    let exe = cfg.voix_exe.clone().or_else(|| {
        ["parakeet-cli.exe", "whisper-cli.exe"]
            .iter()
            .flat_map(|n| [dossier.join(n), dossier.join("whisper").join("Release").join(n)])
            .find(|p| p.is_file())
    });
    let Some(exe) = exe.filter(|p| p.is_file()) else {
        return Err(t!("Dictée : parakeet-cli.exe ou whisper-cli.exe introuvable (réglage « voice_exe », ou dans {d}).", d = dossier.display()));
    };
    let modele = cfg.voix_modele.clone().or_else(|| {
        let mut bins: Vec<PathBuf> = std::fs::read_dir(&dossier).ok()?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("bin"))).collect();
        bins.sort();
        // un modèle Parakeet pour parakeet-cli, un modèle Whisper pour whisper-cli
        let parakeet = est_parakeet(&exe);
        bins.iter().find(|b| b.to_string_lossy().to_lowercase().contains("parakeet") == parakeet).cloned().or_else(|| bins.into_iter().next())
    });
    let Some(modele) = modele.filter(|p| p.is_file()) else {
        return Err(t!("Dictée : modèle de voix introuvable (réglage « voice_model », un fichier .bin, ou dans {d}).", d = dossier.display()));
    };
    Ok((exe, modele))
}

fn est_parakeet(exe: &Path) -> bool {
    exe.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("parakeet"))
}

impl Dictee {
    pub fn nouvelle() -> Dictee {
        Dictee { etat: Etat::Pret, recu: None, arret: Arc::new(AtomicBool::new(false)), abandon: Arc::new(AtomicBool::new(false)) }
    }

    pub fn active(&self) -> bool {
        !matches!(self.etat, Etat::Pret)
    }

    /// Un appui sur le bouton (ou F2) : ouvre le micro, ou le coupe et lance la dernière lecture.
    pub fn basculer(&mut self, cfg: &Config) -> Result<(), String> {
        match self.etat {
            Etat::Pret => {
                let (exe, modele) = trouver(cfg)?;
                let langue = cfg.voix_langue.clone().unwrap_or_else(crate::langue::code);
                let echantillons = Arc::new(Mutex::new(Vec::<i16>::new()));
                self.arret = Arc::new(AtomicBool::new(false));
                self.abandon = Arc::new(AtomicBool::new(false));
                let (pret_tx, pret_rx) = channel();
                let ecoute = micro::ecouter(echantillons.clone(), self.arret.clone(), pret_tx);
                // le micro dit s'il a pu s'ouvrir avant qu'on annonce l'écoute
                match pret_rx.recv_timeout(Duration::from_secs(3)) {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => return Err(e),
                    Err(_) => {
                        self.arret.store(true, Ordering::SeqCst);
                        return Err(t!("Dictée : le micro ne répond pas.").to_string());
                    }
                }
                let (tx, rx) = channel();
                let (arret, abandon) = (self.arret.clone(), self.abandon.clone());
                std::thread::spawn(move || rediger(exe, modele, langue, echantillons, ecoute, arret, abandon, tx));
                self.recu = Some(rx);
                self.etat = Etat::Enregistre(Instant::now());
                Ok(())
            }
            Etat::Enregistre(_) => {
                self.arret.store(true, Ordering::SeqCst);
                self.etat = Etat::Reconnait(Instant::now());
                Ok(())
            }
            // pendant la dernière lecture, un appui ne fait rien
            Etat::Reconnait(_) => Ok(()),
        }
    }

    /// Abandonne la dictée (Échap) : le micro se coupe et rien n'est écrit.
    pub fn annuler(&mut self) {
        self.abandon.store(true, Ordering::SeqCst);
        self.arret.store(true, Ordering::SeqCst);
        self.recu = None;
        self.etat = Etat::Pret;
    }

    /// Ce qui est arrivé depuis le dernier dessin : le texte partiel le plus récent, ou le texte final.
    pub fn relever(&mut self) -> Option<Evenement> {
        let rx = self.recu.as_ref()?;
        let mut dernier = None;
        while let Ok(ev) = rx.try_recv() {
            let fini = matches!(ev, Evenement::Final(_));
            dernier = Some(ev);
            if fini {
                break;
            }
        }
        if matches!(dernier, Some(Evenement::Final(_))) {
            self.recu = None;
            self.etat = Etat::Pret;
        }
        dernier
    }
}

impl Drop for Dictee {
    fn drop(&mut self) {
        self.abandon.store(true, Ordering::SeqCst);
        self.arret.store(true, Ordering::SeqCst);
    }
}

/// Le fil qui écrit pendant qu'on parle : relit tout l'enregistrement dès qu'il y a du nouveau, puis une dernière fois.
#[allow(clippy::too_many_arguments)]
fn rediger(exe: PathBuf, modele: PathBuf, langue: String, echantillons: Arc<Mutex<Vec<i16>>>, ecoute: std::thread::JoinHandle<()>, arret: Arc<AtomicBool>, abandon: Arc<AtomicBool>, tx: Sender<Evenement>) {
    let wav = std::env::temp_dir().join(format!("atelier-dictee-{}.wav", std::process::id()));
    let mut lu = 0usize;
    let mut dernier_texte = String::new();
    while !arret.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(120));
        let copie = echantillons.lock().map(|e| e.clone()).unwrap_or_default();
        // une nouvelle lecture quand il y a au moins 0,6 s de plus, et au moins 0,8 s en tout
        if copie.len() < (FREQUENCE as usize * 8 / 10) || copie.len() < lu + (FREQUENCE as usize * 6 / 10) {
            continue;
        }
        lu = copie.len();
        if ecrire_wav(&wav, &copie).is_err() {
            continue;
        }
        if let Ok(t) = reconnaitre(&exe, &modele, &langue, &wav) {
            if !t.is_empty() && t != dernier_texte && !arret.load(Ordering::SeqCst) {
                dernier_texte = t.clone();
                let _ = tx.send(Evenement::Partiel(t));
            }
        }
    }
    let _ = ecoute.join();
    if abandon.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(&wav);
        return;
    }
    let tout = echantillons.lock().map(|e| e.clone()).unwrap_or_default();
    let resultat = if tout.len() < (FREQUENCE as usize * 4 / 10) {
        Err(t!("Dictée : enregistrement trop court.").to_string())
    } else {
        ecrire_wav(&wav, &tout)
            .map_err(|e| t!("Dictée : fichier son impossible à écrire ({e}).", e = e))
            .and_then(|_| reconnaitre(&exe, &modele, &langue, &wav))
            .and_then(|t| if t.is_empty() { Err(t!("Dictée : aucune parole reconnue.").to_string()) } else { Ok(t) })
    };
    let _ = std::fs::remove_file(&wav);
    let _ = tx.send(Evenement::Final(resultat));
}

/// Un fichier WAV 16 kHz mono 16 bits.
fn ecrire_wav(chemin: &Path, ech: &[i16]) -> std::io::Result<()> {
    let donnees = (ech.len() * 2) as u32;
    let mut o: Vec<u8> = Vec::with_capacity(44 + donnees as usize);
    o.extend_from_slice(b"RIFF");
    o.extend_from_slice(&(36 + donnees).to_le_bytes());
    o.extend_from_slice(b"WAVEfmt ");
    o.extend_from_slice(&16u32.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes()); // PCM
    o.extend_from_slice(&1u16.to_le_bytes()); // mono
    o.extend_from_slice(&FREQUENCE.to_le_bytes());
    o.extend_from_slice(&(FREQUENCE * 2).to_le_bytes());
    o.extend_from_slice(&2u16.to_le_bytes());
    o.extend_from_slice(&16u16.to_le_bytes());
    o.extend_from_slice(b"data");
    o.extend_from_slice(&donnees.to_le_bytes());
    for e in ech {
        o.extend_from_slice(&e.to_le_bytes());
    }
    std::fs::write(chemin, o)
}

fn reconnaitre(exe: &Path, modele: &Path, langue: &str, wav: &Path) -> Result<String, String> {
    // la moitié des processeurs logiques (les cœurs « physiques »), entre 4 et 16
    let fils = (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8) / 2).clamp(4, 16);
    let mut c = Command::new(exe);
    c.arg("-m").arg(modele).arg("-f").arg(wav).args(["-np", "-t", &fils.to_string()]);
    if !est_parakeet(exe) {
        c.arg("-l").arg(langue).arg("-nt");
        // Whisper lit toujours une fenêtre de 30 s ; pour une phrase courte, on ne lui fait lire que la durée parlée
        // (plus une marge) : la reconnaissance va deux à trois fois plus vite, pour le même texte.
        if let Some(ac) = contexte_audio(wav) {
            c.args(["-ac", &ac.to_string()]);
        }
    }
    if let Some(d) = exe.parent() {
        c.current_dir(d);
    }
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // sans fenêtre
    }
    let sortie = c.output().map_err(|e| t!("Dictée : la reconnaissance n'a pas pu démarrer ({e}).", e = e))?;
    if !sortie.status.success() {
        let err = String::from_utf8_lossy(&sortie.stderr);
        let fin: String = err.lines().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" ");
        return Err(t!("Dictée : la reconnaissance a échoué ({e}).", e = fin.trim()));
    }
    Ok(nettoyer(&String::from_utf8_lossy(&sortie.stdout)))
}

/// La taille de la fenêtre audio de Whisper (50 pas par seconde, 1500 pour 30 s) qui couvre l'enregistrement avec
/// 2,5 s de marge ; rien (la fenêtre entière) pour un enregistrement de plus de 25 s.
fn contexte_audio(wav: &Path) -> Option<u32> {
    let octets = std::fs::metadata(wav).ok()?.len();
    let secondes = octets as f64 / (FREQUENCE as f64 * 2.0);
    if secondes > 25.0 {
        return None;
    }
    Some(((secondes * 50.0).ceil() as u32 + 128).clamp(256, 1500))
}

/// Une ligne par morceau reconnu : on les met bout à bout, sans les marques de silence ([BLANK_AUDIO], (musique)...).
pub fn nettoyer(brut: &str) -> String {
    let mut morceaux: Vec<String> = Vec::new();
    for ligne in brut.lines() {
        let l = ligne.trim();
        if l.is_empty() {
            continue;
        }
        let entre = |a: char, b: char| l.starts_with(a) && l.ends_with(b);
        if entre('[', ']') || entre('(', ')') || entre('*', '*') {
            continue;
        }
        morceaux.push(l.to_string());
    }
    morceaux.join(" ")
}

#[cfg(windows)]
mod micro {
    use super::FREQUENCE;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use windows_sys::Win32::Media::Audio::{
        waveInAddBuffer, waveInClose, waveInOpen, waveInPrepareHeader, waveInReset, waveInStart, waveInUnprepareHeader, HWAVEIN, WAVEFORMATEX, WAVEHDR,
    };

    const WAVE_MAPPER: u32 = u32::MAX;
    const CALLBACK_NULL: u32 = 0;
    const WHDR_DONE: u32 = 1;
    /// 4 tampons de 100 ms chacun.
    const TAMPONS: usize = 4;
    const OCTETS: usize = (FREQUENCE as usize / 10) * 2;

    /// Ouvre le micro dans un fil à part et range les échantillons au fur et à mesure, jusqu'à `arret`.
    /// `pret` reçoit tout de suite si le micro a pu s'ouvrir.
    pub fn ecouter(sortie: Arc<Mutex<Vec<i16>>>, arret: Arc<AtomicBool>, pret: Sender<Result<(), String>>) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || unsafe {
            let format = WAVEFORMATEX {
                wFormatTag: 1, // PCM
                nChannels: 1,
                nSamplesPerSec: FREQUENCE,
                nAvgBytesPerSec: FREQUENCE * 2,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let mut h: HWAVEIN = std::mem::zeroed();
            let code = waveInOpen(&mut h, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL);
            if code != 0 {
                let _ = pret.send(Err(t!("Dictée : le micro ne s'ouvre pas (code {c}). Vérifiez qu'un micro est branché et que Windows autorise son accès.", c = code)));
                return;
            }
            let mut memoire: Vec<Vec<u8>> = (0..TAMPONS).map(|_| vec![0u8; OCTETS]).collect();
            let mut entetes: Vec<Box<WAVEHDR>> = Vec::with_capacity(TAMPONS);
            for m in memoire.iter_mut() {
                let mut e: Box<WAVEHDR> = Box::new(std::mem::zeroed());
                e.lpData = m.as_mut_ptr() as _;
                e.dwBufferLength = OCTETS as u32;
                waveInPrepareHeader(h, &mut *e, std::mem::size_of::<WAVEHDR>() as u32);
                waveInAddBuffer(h, &mut *e, std::mem::size_of::<WAVEHDR>() as u32);
                entetes.push(e);
            }
            if waveInStart(h) != 0 {
                let _ = pret.send(Err(t!("Dictée : le micro ne démarre pas.").to_string()));
                waveInReset(h);
                waveInClose(h);
                return;
            }
            let _ = pret.send(Ok(()));
            let recueillir = |e: &mut WAVEHDR| {
                let n = e.dwBytesRecorded as usize / 2;
                if n > 0 {
                    let octets = std::slice::from_raw_parts(e.lpData as *const u8, n * 2);
                    if let Ok(mut s) = sortie.lock() {
                        s.extend(octets.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])));
                    }
                }
                e.dwBytesRecorded = 0;
            };
            while !arret.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(15));
                for e in entetes.iter_mut() {
                    if e.dwFlags & WHDR_DONE != 0 {
                        recueillir(e);
                        e.dwFlags &= !WHDR_DONE;
                        waveInAddBuffer(h, &mut **e, std::mem::size_of::<WAVEHDR>() as u32);
                    }
                }
            }
            // les tampons en cours reviennent marqués « faits » : on garde ce qu'ils contiennent
            waveInReset(h);
            for e in entetes.iter_mut() {
                if e.dwFlags & WHDR_DONE != 0 {
                    recueillir(e);
                }
                waveInUnprepareHeader(h, &mut **e, std::mem::size_of::<WAVEHDR>() as u32);
            }
            waveInClose(h);
            drop(memoire);
        })
    }
}

#[cfg(not(windows))]
mod micro {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};

    pub fn ecouter(_sortie: Arc<Mutex<Vec<i16>>>, _arret: Arc<AtomicBool>, pret: Sender<Result<(), String>>) -> std::thread::JoinHandle<()> {
        let _ = pret.send(Err(t!("Dictée : seulement sous Windows pour l'instant.").to_string()));
        std::thread::spawn(|| {})
    }
}

#[cfg(test)]
mod essais {
    use super::nettoyer;

    #[test]
    fn nettoyer_enleve_les_marques_et_joint_les_morceaux() {
        let brut = " Bonjour, je voudrais\n [BLANK_AUDIO]\n\n un script qui range mes photos.\n (musique)\n";
        assert_eq!(nettoyer(brut), "Bonjour, je voudrais un script qui range mes photos.");
        assert_eq!(nettoyer("[BLANK_AUDIO]\n"), "");
    }
}
