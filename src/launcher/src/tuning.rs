//! Windows settings owned by the launcher. Preserve unrelated per-app GPU flags.
use anyhow::{Result, bail};
#[cfg(any(windows, test))]
fn gpu_value(old: &str, enabled: bool) -> String {
    let mut fields: Vec<_> = old
        .split(';')
        .filter(|s| !s.is_empty() && !s.starts_with("GpuPreference="))
        .collect();
    if enabled {
        fields.push("GpuPreference=2");
    }
    if fields.is_empty() {
        String::new()
    } else {
        format!("{};", fields.join(";"))
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::platform::wide;
    use std::{ptr::null_mut, sync::Mutex};
    use windows_sys::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, LocalFree},
            System::{
                Power::{PowerGetActiveScheme, PowerSetActiveScheme},
                Registry::*,
            },
        },
        core::GUID,
    };
    const GPU: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
    const DVR: [(&str, &str); 2] = [
        (r"System\GameConfigStore", "GameDVR_Enabled"),
        (
            r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
            "AppCaptureEnabled",
        ),
    ];

    fn check(code: u32) -> Result<()> {
        if code != 0 {
            bail!("{}", std::io::Error::from_raw_os_error(code as i32))
        }
        Ok(())
    }
    fn get(path: &str, name: &str, flags: u32) -> Result<Option<Vec<u16>>> {
        let path = wide(path.as_ref());
        let name = wide(name.as_ref());
        let mut bytes = 0;
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                name.as_ptr(),
                flags,
                null_mut(),
                null_mut(),
                &mut bytes,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(code)?;
        let mut data = vec![0u16; (bytes as usize).div_ceil(2)];
        check(unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                name.as_ptr(),
                flags,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut bytes,
            )
        })?;
        data.truncate(bytes as usize / 2);
        Ok(Some(data))
    }
    fn set(path: &str, name: &str, kind: u32, data: Option<&[u16]>) -> Result<()> {
        let path = wide(path.as_ref());
        let name = wide(name.as_ref());
        if let Some(data) = data {
            check(unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    path.as_ptr(),
                    name.as_ptr(),
                    kind,
                    data.as_ptr().cast(),
                    std::mem::size_of_val(data) as u32,
                )
            })
        } else {
            let code =
                unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, path.as_ptr(), name.as_ptr()) };
            if code == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            check(code)
        }
    }

    pub fn tuning(id: &str, state: Option<bool>) -> Result<bool> {
        if !id.is_empty() {
            let old = get(GPU, id, RRF_RT_REG_SZ)?.unwrap_or_default();
            let text = String::from_utf16(&old)?;
            let previous = text.trim_end_matches('\0');
            let on = previous.split(';').any(|s| s == "GpuPreference=2");
            if let Some(enabled) = state
                && enabled != on
            {
                let updated = gpu_value(previous, enabled);
                let value = wide(updated.as_ref());
                set(
                    GPU,
                    id,
                    REG_SZ,
                    (!updated.is_empty()).then_some(value.as_slice()),
                )?;
                return Ok(enabled);
            }
            return Ok(on);
        }
        let [(first, a), (second, b)] = DVR;
        let old = get(first, a, RRF_RT_REG_DWORD)?;
        let other = get(second, b, RRF_RT_REG_DWORD)?;
        if let Some(enabled) = state {
            let value = [u16::from(enabled), 0];
            set(first, a, REG_DWORD, Some(&value))?;
            if let Err(e) = set(second, b, REG_DWORD, Some(&value)) {
                set(first, a, REG_DWORD, old.as_deref())?;
                return Err(e);
            }
            return Ok(enabled);
        }
        if old.is_none() && other.is_none() {
            bail!(crate::i18n::t(
                "Game DVR is unavailable",
                "Game DVR indisponible"
            ))
        }
        Ok([old, other]
            .iter()
            .flatten()
            .all(|v| v.iter().any(|&x| x != 0)))
    }

    const HIGH: GUID = GUID::from_u128(0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c);
    static PREVIOUS: Mutex<Option<GUID>> = Mutex::new(None);
    pub fn power(hold: bool) -> bool {
        let Ok(mut previous) = PREVIOUS.lock() else {
            return false;
        };
        if hold == previous.is_some() {
            return true;
        }
        let mut ptr = null_mut();
        if unsafe { PowerGetActiveScheme(null_mut(), &mut ptr) } != 0 || ptr.is_null() {
            return false;
        }
        let current = unsafe { *ptr };
        unsafe {
            LocalFree(ptr.cast());
        }
        // Respect manual changes made while playing.
        if !hold
            && (current.data1, current.data2, current.data3, current.data4)
                != (HIGH.data1, HIGH.data2, HIGH.data3, HIGH.data4)
        {
            *previous = None;
            return true;
        }
        let target = previous.as_ref().unwrap_or(&HIGH);
        if unsafe { PowerSetActiveScheme(null_mut(), target) } != 0 {
            return false;
        }
        *previous = hold.then_some(current);
        true
    }
}
#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
pub fn tuning(_: &str, _: Option<bool>) -> Result<bool> {
    bail!(crate::i18n::t("Windows required", "Windows requis"))
}
#[cfg(not(windows))]
pub fn power(on: bool) -> bool {
    !on
}

#[test]
fn gpu_edits_do_not_erase_other_settings() {
    assert_eq!(
        gpu_value("AutoHDR=1;GpuPreference=1;", true),
        "AutoHDR=1;GpuPreference=2;"
    );
    assert_eq!(gpu_value("GpuPreference=2;AutoHDR=1;", false), "AutoHDR=1;");
    assert_eq!(gpu_value("GpuPreference=2;", false), "");
}
