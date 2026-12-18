//! Windows account boundaries. Never open Xbox profiles or inspect sign-in data.
use crate::i18n::t;
use crate::platform;
use anyhow::{Context, Result, ensure};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{
        GetLengthSid, GetTokenInformation, IsValidSid, LookupAccountNameW, PSID, SidTypeUser,
        TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    System::{
        Com::CoTaskMemFree,
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
    UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath},
};

pub fn roaming() -> Result<PathBuf> {
    let mut raw = null_mut();
    let result = unsafe { SHGetKnownFolderPath(&FOLDERID_RoamingAppData, 0, null_mut(), &mut raw) };
    ensure!(
        result >= 0 && !raw.is_null(),
        t("Windows profile unavailable", "Profil Windows indisponible")
    );
    // SHGetKnownFolderPath returns a null-terminated string owned by the caller.
    let path = unsafe {
        let mut len = 0;
        while *raw.add(len) != 0 {
            len += 1;
        }
        let path = OsString::from_wide(std::slice::from_raw_parts(raw, len));
        CoTaskMemFree(raw.cast());
        PathBuf::from(path)
    };
    ensure!(
        path.is_absolute(),
        t("Windows profile not loaded", "Profil Windows non chargé")
    );
    Ok(path)
}

// Both callers hold a live, aligned Windows buffer until the copy completes.
unsafe fn sid_string(sid: PSID) -> Result<String> {
    ensure!(
        !sid.is_null() && unsafe { IsValidSid(sid) } != 0,
        t("Invalid Windows identity", "Identité Windows invalide")
    );
    let bytes = unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize) };
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn resolve(user: &str) -> Result<String> {
    let mut sid = [0usize; 32];
    let mut size = size_of_val(&sid) as u32;
    let mut domain = [0u16; 512];
    let mut len = domain.len() as u32;
    let mut kind = 0;
    let name = platform::wide(user.as_ref());
    let ok = unsafe {
        LookupAccountNameW(
            null(),
            name.as_ptr(),
            sid.as_mut_ptr().cast(),
            &mut size,
            domain.as_mut_ptr(),
            &mut len,
            &mut kind,
        )
    };
    ensure!(
        ok != 0 && kind == SidTypeUser,
        crate::trf!(
            "Windows user not found ({user}). Use PC\\username.",
            "Utilisateur Windows introuvable ({user}). Utilise PC\\nom."
        )
    );
    unsafe { sid_string(sid.as_mut_ptr().cast()) }
}

pub fn current() -> Result<String> {
    process(unsafe { GetCurrentProcess() })
}

pub fn process(handle: HANDLE) -> Result<String> {
    let mut token = null_mut();
    ensure!(
        unsafe { OpenProcessToken(handle, TOKEN_QUERY, &mut token) } != 0,
        t(
            "Could not identify the process owner",
            "Utilisateur du processus inaccessible"
        )
    );
    // TOKEN_USER contains a SID pointer into this buffer. Only TokenUser is requested.
    let mut data = [0usize; 64];
    let mut len = 0;
    let ok = unsafe {
        let result = GetTokenInformation(
            token,
            TokenUser,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut len,
        );
        CloseHandle(token);
        result
    };
    ensure!(
        ok != 0,
        t(
            "Could not read the process identity",
            "Identité du processus inaccessible"
        )
    );
    unsafe { sid_string((*data.as_ptr().cast::<TOKEN_USER>()).User.Sid) }
}

pub fn check_roaming(root: &std::path::Path) -> Result<()> {
    let env = PathBuf::from(
        std::env::var_os("APPDATA")
            .context(t("Incomplete Windows profile", "Profil Windows incomplet"))?,
    );
    ensure!(
        env.join("Velyx") == root,
        t(
            "The current profile does not match APPDATA. Sign in to Windows as this user.",
            "Le profil actif et APPDATA diffèrent. Ouvre une session Windows avec cet utilisateur."
        )
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn current_user_is_stable() {
        let sid = super::current().unwrap();
        assert_eq!(sid, super::current().unwrap());
        assert!(!sid.is_empty() && sid.bytes().all(|c| c.is_ascii_hexdigit()));
        super::check_roaming(&super::roaming().unwrap().join("Velyx")).unwrap();
    }
}
