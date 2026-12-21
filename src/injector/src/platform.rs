//! The few things asked of the system besides the injection itself.
use anyhow::Result;
use std::path::PathBuf;

/// Where the injector keeps its settings, next to the launcher's.
pub fn root() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("VELYX_HOME") {
        return Some(home.into());
    }
    std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("Velyx"))
}

/// The DLL shipped beside the injector, if it is there.
pub fn beside() -> Option<PathBuf> {
    let file = std::env::current_exe().ok()?.with_file_name("Velyx.dll");
    file.is_file().then_some(file)
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr::null_mut};
    use windows_sys::Win32::{
        Globalization::GetUserDefaultUILanguage,
        System::Console::{ATTACH_PARENT_PROCESS, AttachConsole},
        UI::{
            Controls::Dialogs::*,
            Shell::ShellExecuteW,
            WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL},
        },
    };

    pub fn french() -> bool {
        // The primary language is the low ten bits; 0x0C is French.
        unsafe { GetUserDefaultUILanguage() & 0x3ff == 0x0c }
    }

    /// Nothing to do for a windowed program started from Explorer, which has no
    /// parent console; from a terminal it makes `println!` visible.
    pub fn attach_console() {
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }

    pub fn choose_dll() -> Result<Option<PathBuf>> {
        let mut buffer = vec![0u16; 32768];
        let mut dialog = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            lpstrFile: buffer.as_mut_ptr(),
            nMaxFile: buffer.len() as u32,
            lpstrFilter: windows_sys::w!("DLL (*.dll)\0*.dll\0"),
            lpstrTitle: if crate::i18n::english() {
                windows_sys::w!("Choose the DLL to inject")
            } else {
                windows_sys::w!("Choisir la DLL à injecter")
            },
            Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST,
            ..Default::default()
        };
        if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
            let code = unsafe { CommDlgExtendedError() };
            anyhow::ensure!(
                code == 0,
                crate::trf!(
                    "Could not open the Windows file picker ({code}).",
                    "Impossible d’ouvrir le sélecteur Windows ({code})."
                )
            );
            return Ok(None);
        }
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        Ok(Some(OsString::from_wide(&buffer[..end]).into()))
    }

    pub fn open_game() -> bool {
        // ShellExecute reports success with a value above 32.
        unsafe {
            ShellExecuteW(
                null_mut(),
                windows_sys::w!("open"),
                windows_sys::w!("minecraft:"),
                null_mut(),
                null_mut(),
                SW_SHOWNORMAL,
            ) as usize
                > 32
        }
    }

    pub fn warn(text: &str) {
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        unsafe {
            MessageBoxW(
                null_mut(),
                text.as_ptr(),
                windows_sys::w!("Velyx Injector"),
                MB_ICONERROR,
            );
        }
    }
}
#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
mod other {
    use super::*;
    pub fn french() -> bool {
        std::env::var("LANG").is_ok_and(|lang| lang.starts_with("fr"))
    }
    pub fn attach_console() {}
    pub fn choose_dll() -> Result<Option<PathBuf>> {
        Ok(None)
    }
    pub fn open_game() -> bool {
        false
    }
    pub fn warn(text: &str) {
        eprintln!("{text}");
    }
}
#[cfg(not(windows))]
pub use other::*;
