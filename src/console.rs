//! La fenêtre de terminal de l'appli quand elle est lancée sans terminal (un bouton, un autre programme) :
//! elle s'en ouvre une elle-même et y branche son entrée et ses sorties, comme si on l'avait lancée dedans.

/// Branche l'entrée et les sorties du programme sur une console. Avec `nouvelle`, une fenêtre de terminal est
/// d'abord ouverte pour lui ; sinon c'est la console où il se trouve déjà. Renvoie faux si ce n'est pas possible.
#[cfg(windows)]
pub fn brancher_sur_une_console(nouvelle: bool) -> bool {
    use std::os::windows::io::IntoRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Console::{
        AllocConsole, FreeConsole, SetConsoleTitleW, SetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    if nouvelle {
        unsafe {
            // Un programme lancé « sans fenêtre » garde une console invisible : on la quitte avant d'en ouvrir une vraie.
            FreeConsole();
            if AllocConsole() == 0 {
                return false;
            }
            let titre: Vec<u16> = "Atelier\0".encode_utf16().collect();
            SetConsoleTitleW(titre.as_ptr());
        }
    }
    // Les trois accès restent ouverts jusqu'à la fin du programme : ils deviennent son entrée et ses sorties.
    let ouvrir = |nom: &str| std::fs::OpenOptions::new().read(true).write(true).open(nom).ok().map(|f| f.into_raw_handle() as HANDLE);
    let (Some(sortie), Some(erreurs), Some(entree)) = (ouvrir("CONOUT$"), ouvrir("CONOUT$"), ouvrir("CONIN$")) else {
        return false;
    };
    unsafe {
        SetStdHandle(STD_OUTPUT_HANDLE, sortie) != 0 && SetStdHandle(STD_ERROR_HANDLE, erreurs) != 0 && SetStdHandle(STD_INPUT_HANDLE, entree) != 0
    }
}

#[cfg(not(windows))]
pub fn brancher_sur_une_console(_nouvelle: bool) -> bool {
    false
}

/// Quand l'appli s'ouvre en fenêtre graphique par un double-clic, Windows lui ouvre aussi une console noire
/// qui ne sert à rien : on la referme. Si la console est celle d'un terminal où l'appli a été lancée, on n'y touche pas.
#[cfg(windows)]
pub fn fermer_la_console_inutile() {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    let mut programmes = [0u32; 2];
    unsafe {
        // un seul programme branché sur la console : c'est nous, elle a donc été ouverte pour nous seuls
        if GetConsoleProcessList(programmes.as_mut_ptr(), 2) == 1 {
            FreeConsole();
        }
    }
}

#[cfg(not(windows))]
pub fn fermer_la_console_inutile() {}
