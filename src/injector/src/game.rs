//! Finding the game and putting the client inside it.
use crate::i18n::t;
use std::path::Path;

#[cfg(bundled)]
const GAME: &str = "Minecraft.Windows.exe";

/// Mirrors `InjectResult` in src/core/Process.hpp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
#[cfg_attr(not(bundled), allow(dead_code))]
pub enum Outcome {
    Done = 0,
    MissingLibrary = 1,
    ProcessGone = 2,
    AccessDenied = 3,
    Refused = 4,
    StillLoading = 5,
    Failed = 6,
    AlreadyLoaded = 7,
}

impl Outcome {
    #[cfg(any(bundled, test))]
    pub fn from_code(code: i32) -> Self {
        use Outcome::*;
        [
            Done,
            MissingLibrary,
            ProcessGone,
            AccessDenied,
            Refused,
            StillLoading,
            Failed,
            AlreadyLoaded,
        ]
        .into_iter()
        .find(|o| *o as i32 == code)
        .unwrap_or(Failed)
    }

    pub fn success(self) -> bool {
        matches!(self, Self::Done | Self::AlreadyLoaded)
    }

    /// What to tell the player, and what they can do about it.
    pub fn message(self) -> &'static str {
        match self {
            Self::Done => t(
                "Velyx is in the game. Press Insert to open its menu.",
                "Velyx est dans le jeu. Appuie sur Inser pour ouvrir le menu.",
            ),
            Self::AlreadyLoaded => t(
                "Velyx is already in this game. Press Insert to open its menu.",
                "Velyx est déjà dans ce jeu. Appuie sur Inser pour ouvrir le menu.",
            ),
            Self::MissingLibrary => t(
                "The DLL is gone. Choose it again.",
                "La DLL est introuvable. Choisis-la à nouveau.",
            ),
            Self::ProcessGone => t(
                "Minecraft closed in the meantime. Open it again.",
                "Minecraft s’est fermé entre-temps. Rouvre-le.",
            ),
            Self::AccessDenied => t(
                "Windows denied access to the game. Run the injector as administrator, or check your antivirus.",
                "Windows a refusé l’accès au jeu. Lance l’injecteur en administrateur, ou vérifie ton antivirus.",
            ),
            Self::Refused => t(
                "The game refused the DLL. Your antivirus may be blocking it, or the file is incomplete: download it again.",
                "Le jeu a refusé la DLL. Ton antivirus la bloque peut-être, ou le fichier est incomplet : télécharge-le à nouveau.",
            ),
            Self::StillLoading => t(
                "The game is slow to answer. Velyx may still appear in a few seconds.",
                "Le jeu met du temps à répondre. Velyx peut encore apparaître dans quelques secondes.",
            ),
            Self::Failed => t("Injection failed.", "L’injection a échoué."),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Game {
    pub pid: u32,
    pub loaded: bool,
}

#[cfg(bundled)]
mod native {
    use super::*;
    use std::{ffi::CStr, os::windows::ffi::OsStrExt};

    unsafe extern "C" {
        fn velyx_inject(pid: u32, dll: *const u16, detail: *mut i8, size: usize) -> i32;
        fn velyx_loaded(pid: u32, dll: *const u16) -> bool;
        fn velyx_find(executable: *const i8, pids: *mut u32, capacity: usize) -> usize;
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    pub fn find(dll: &Path) -> Vec<Game> {
        let name = std::ffi::CString::new(GAME).unwrap();
        let mut pids = [0u32; 32];
        let count = unsafe { velyx_find(name.as_ptr(), pids.as_mut_ptr(), pids.len()) };
        let dll = wide(dll);
        pids[..count.min(pids.len())]
            .iter()
            .map(|&pid| Game {
                pid,
                loaded: unsafe { velyx_loaded(pid, dll.as_ptr()) },
            })
            .collect()
    }

    pub fn inject(pid: u32, dll: &Path) -> (Outcome, String) {
        let mut detail = [0i8; 512];
        let code =
            unsafe { velyx_inject(pid, wide(dll).as_ptr(), detail.as_mut_ptr(), detail.len()) };
        let detail = unsafe { CStr::from_ptr(detail.as_ptr()) };
        (
            Outcome::from_code(code),
            detail.to_string_lossy().into_owned(),
        )
    }
}
#[cfg(bundled)]
pub use native::*;

/// A build made by cargo alone sees the games listed in VELYX_FAKE_GAMES, so that
/// the window can be worked on without Windows.
#[cfg(not(bundled))]
mod standalone {
    use super::*;

    pub fn find(_: &Path) -> Vec<Game> {
        std::env::var("VELYX_FAKE_GAMES")
            .unwrap_or_default()
            .split(',')
            .filter_map(|pid| pid.trim().parse().ok())
            .map(|pid| Game { pid, loaded: false })
            .collect()
    }

    pub fn inject(_: u32, dll: &Path) -> (Outcome, String) {
        if dll.is_file() {
            (Outcome::Done, String::new())
        } else {
            (Outcome::MissingLibrary, String::new())
        }
    }
}
#[cfg(not(bundled))]
pub use standalone::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_from_the_native_side_keep_their_meaning() {
        for code in 0..8 {
            assert_eq!(Outcome::from_code(code) as i32, code);
        }
        assert_eq!(Outcome::from_code(42), Outcome::Failed);
        assert!(Outcome::Done.success() && Outcome::AlreadyLoaded.success());
        assert!(!Outcome::StillLoading.success());
    }

    #[test]
    fn a_failure_always_says_something_in_both_languages() {
        for code in 0..8 {
            let outcome = Outcome::from_code(code);
            crate::i18n::set_english(true);
            let english = outcome.message();
            crate::i18n::set_english(false);
            assert!(!english.is_empty() && english != outcome.message());
        }
    }
}
