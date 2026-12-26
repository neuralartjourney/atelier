//! Ce que l'ordinateur offre : sa carte graphique, sa mémoire vive, ses disques. Tout est demandé à Windows, sans lancer
//! de programme.

use std::path::{Path, PathBuf};

pub const NVIDIA: u32 = 0x10DE;
pub const AMD: u32 = 0x1002;
pub const INTEL: u32 = 0x8086;

/// Une carte graphique présente dans l'ordinateur.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carte {
    pub nom: String,
    pub fabricant: u32,
    /// Sa mémoire à elle (octets).
    pub memoire: u64,
}

/// La carte graphique qui a le plus de mémoire, parmi celles qui sont vraiment là : le registre de Windows, lui, garde aussi
/// les anciennes.
#[cfg(windows)]
pub fn carte_graphique() -> Option<Carte> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    // des questions posées à Windows : rien n'est écrit, chaque objet se libère seul
    unsafe {
        let liste: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        (0..)
            .map_while(|i| liste.EnumAdapters1(i).ok())
            .filter_map(|a| a.GetDesc1().ok())
            .map(|d| {
                let long = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
                Carte { nom: String::from_utf16_lossy(&d.Description[..long]).trim().to_string(), fabricant: d.VendorId, memoire: d.DedicatedVideoMemory as u64 }
            })
            .max_by_key(|c| c.memoire)
    }
}

#[cfg(not(windows))]
pub fn carte_graphique() -> Option<Carte> {
    None
}

/// La mémoire vive (octets ; 0 : inconnue).
pub fn memoire_vive() -> u64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
            return m.ullTotalPhys;
        }
    }
    0
}

#[cfg(windows)]
fn large(chemin: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    chemin.as_os_str().encode_wide().chain([0]).collect()
}

/// La place libre sur le disque de ce dossier, même s'il n'existe pas encore (octets ; 0 : inconnue).
pub fn place_libre(dossier: &Path) -> u64 {
    let Some(d) = dossier.ancestors().find(|a| a.is_dir()) else { return 0 };
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let mut libre = 0u64;
        if unsafe { GetDiskFreeSpaceExW(large(d).as_ptr(), &mut libre, std::ptr::null_mut(), std::ptr::null_mut()) } != 0 {
            return libre;
        }
    }
    let _ = d;
    0
}

/// Les disques de l'ordinateur (ni clé USB, ni lecteur, ni partage réseau).
pub fn disques() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
        const FIXE: u32 = 3;
        let presents = unsafe { GetLogicalDrives() };
        let lettres = (0..26u8).filter(|i| presents >> i & 1 == 1).map(|i| PathBuf::from(format!("{}:\\", (b'A' + i) as char)));
        return lettres.filter(|d| unsafe { GetDriveTypeW(large(d).as_ptr()) } == FIXE).collect();
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// La lettre du disque d'un chemin entier.
pub fn lettre(chemin: &Path) -> Option<char> {
    let t = chemin.to_string_lossy();
    let mut c = t.trim_start_matches("\\\\?\\").chars();
    let l = c.next().filter(char::is_ascii_alphabetic)?;
    (c.next() == Some(':')).then(|| l.to_ascii_uppercase())
}

/// Vrai pour un disque dur à plateaux, où lire un gros fichier prend des minutes. Dans le doute, faux.
pub fn disque_lent(chemin: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::System::Ioctl::{PropertyStandardQuery, StorageDeviceSeekPenaltyProperty, DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY};
        use windows_sys::Win32::System::IO::DeviceIoControl;
        let Some(l) = lettre(chemin) else { return false };
        // ouvert sans droit de lecture ni d'écriture : assez pour l'interroger, et permis à tout le monde
        let Ok(disque) = std::fs::OpenOptions::new().access_mode(0).share_mode(3).open(format!("\\\\.\\{l}:")) else { return false };
        let question = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
        let (mut reponse, mut lus) = (DEVICE_SEEK_PENALTY_DESCRIPTOR::default(), 0u32);
        let bon = unsafe {
            DeviceIoControl(
                disque.as_raw_handle(),
                IOCTL_STORAGE_QUERY_PROPERTY,
                &question as *const _ as *const _,
                std::mem::size_of_val(&question) as u32,
                &mut reponse as *mut _ as *mut _,
                std::mem::size_of_val(&reponse) as u32,
                &mut lus,
                std::ptr::null_mut(),
            )
        };
        return bon != 0 && reponse.IncursSeekPenalty;
    }
    #[cfg(not(windows))]
    {
        let _ = chemin;
        false
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn la_lettre_d_un_disque_se_lit() {
        assert_eq!(["d:\\a", "\\\\?\\E:\\x", "\\\\serveur\\p", "a/b", "C:"].map(|c| lettre(Path::new(c))), [Some('D'), Some('E'), None, None, Some('C')]);
    }

    /// Sur ce poste : `cargo test ce_poste -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn ce_poste() {
        println!("{:?}\nmémoire vive : {:.1} Gio", carte_graphique(), memoire_vive() as f64 / 1_073_741_824.0);
        for d in disques() {
            println!("{} : {:.0} Gio libres, lent : {}", d.display(), place_libre(&d.join("pas/encore/là")) as f64 / 1_073_741_824.0, disque_lent(&d));
        }
        assert!(memoire_vive() > 1 << 30 && !disques().is_empty());
    }
}
