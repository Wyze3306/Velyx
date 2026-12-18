use crate::{
    files::{self, GAME},
    model::{Instance, Kind},
};
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug)]
pub struct Process {
    pub pid: u32,
    pub path: PathBuf,
    pub family: String,
}

fn equivalent(a: &Path, b: &Path) -> bool {
    let normalize = |path: &Path| {
        path.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', r"\")
            .to_lowercase()
    };
    normalize(a) == normalize(b)
}

pub fn pid(root: &Path, instance: &Instance, processes: &[Process]) -> Option<u32> {
    let game = instance.dir(root).join(GAME);
    let mut matched = processes.iter().filter(|p| {
        equivalent(&p.path, &game)
            && (instance.kind == Kind::Gdk
                || p.family.is_empty()
                || p.family
                    .to_ascii_lowercase()
                    .starts_with(&format!("velyx.{}_", instance.id.to_ascii_lowercase())))
    });
    matched.next().map(|p| p.pid)
}

pub fn local_sources(root: &Path) -> Vec<files::Source> {
    let mut list = Vec::new();
    if let Ok(entries) = root.join("versions").read_dir() {
        for entry in entries.flatten() {
            if let Ok(source) = files::inspect(&entry.path()) {
                list.push(source);
            }
        }
    }
    list
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        env,
        ffi::{OsStr, OsString},
        fs,
        os::windows::{
            ffi::{OsStrExt, OsStringExt},
            process::CommandExt,
        },
        ptr::null_mut,
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        Storage::Packaging::Appx::GetPackageFamilyName,
        System::{
            Diagnostics::ToolHelp::*,
            Threading::{
                CREATE_NEW_CONSOLE, CREATE_NO_WINDOW, OpenProcess,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
    };

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub fn file_version(path: &Path) -> Option<String> {
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
        };
        let path = wide(path.as_os_str());
        // The root query returns a pointer into this buffer, valid until it is dropped.
        unsafe {
            let size = GetFileVersionInfoSizeW(path.as_ptr(), null_mut());
            if size == 0 {
                return None;
            }
            let mut data = vec![0_u8; size as usize];
            if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
                return None;
            }
            let mut value = null_mut();
            let mut len = 0;
            if VerQueryValueW(
                data.as_ptr().cast(),
                [92_u16, 0].as_ptr(),
                &mut value,
                &mut len,
            ) == 0
                || value.is_null()
                || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
            {
                return None;
            }
            let info = value.cast::<VS_FIXEDFILEINFO>().read_unaligned();
            let (a, b) = (info.dwFileVersionMS, info.dwFileVersionLS);
            Some(format!(
                "{}.{}.{}.{}",
                a >> 16,
                a & 65535,
                b >> 16,
                b & 65535
            ))
        }
    }

    pub fn processes() -> Result<Vec<Process>> {
        let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        ensure!(
            handle != INVALID_HANDLE_VALUE,
            "Lecture des processus impossible"
        );
        let snapshot = Handle(handle);
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut list = Vec::new();
        let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        ensure!(more != 0, "Liste de processus Windows indisponible");
        while more != 0 {
            let end = entry
                .szExeFile
                .iter()
                .position(|&w| w == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(GAME) {
                let pid = entry.th32ProcessID;
                let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
                if !raw.is_null() {
                    let handle = Handle(raw);
                    let mut path = vec![0u16; 32768];
                    let mut len = path.len() as u32;
                    if unsafe {
                        QueryFullProcessImageNameW(handle.0, 0, path.as_mut_ptr(), &mut len)
                    } != 0
                    {
                        let path = PathBuf::from(OsString::from_wide(&path[..len as usize]));
                        let mut family = [0u16; 256];
                        let mut size = family.len() as u32;
                        let family = if unsafe {
                            GetPackageFamilyName(handle.0, &mut size, family.as_mut_ptr())
                        } == 0
                        {
                            String::from_utf16_lossy(&family[..size.saturating_sub(1) as usize])
                        } else {
                            String::new()
                        };
                        list.push(Process { pid, path, family });
                    }
                }
            }
            more = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
        Ok(list)
    }

    fn system32() -> Result<PathBuf> {
        Ok(
            PathBuf::from(env::var_os("SystemRoot").context("SystemRoot manquant")?)
                .join("System32"),
        )
    }

    // Only fixed script text goes through PowerShell. All paths and identifiers
    // are Unicode environment variables, including paths containing apostrophes.
    fn appx(script: &str, name: &str, dir: &Path) -> Result<String> {
        let cmd = format!(
            "$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); {script}"
        );
        let result = Command::new(system32()?.join(r"WindowsPowerShell\v1.0\powershell.exe"))
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &cmd])
            .env("VELYX_PACKAGE", name)
            .env("VELYX_DIR", dir)
            .output()?;
        ensure!(
            result.status.success(),
            "AppX — {}",
            String::from_utf8_lossy(&result.stderr).trim()
        );
        Ok(String::from_utf8(result.stdout)?.trim().to_owned())
    }

    pub fn sources(root: &Path) -> Vec<files::Source> {
        let mut list = local_sources(root);
        let mut try_add = |path: PathBuf| {
            if !list.iter().any(|s| equivalent(&s.path, &path))
                && let Ok(source) = files::inspect(&path)
            {
                list.push(source);
            }
        };
        for drive in 'C'..='Z' {
            let dir = PathBuf::from(format!(r"{drive}:\XboxGames"));
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    try_add(entry.path().join("Content"));
                }
            }
        }
        if let Ok(locations) = appx(
            "Get-AppxPackage -Name Microsoft.Minecraft* | ForEach-Object { $_.InstallLocation }",
            "",
            root,
        ) {
            for path in locations.lines().filter(|s| !s.is_empty()) {
                try_add(path.into());
            }
        }
        list.sort_by_key(|s| s.path.to_string_lossy().to_lowercase().contains("preview"));
        list
    }

    pub fn register(root: &Path, i: &mut Instance, force: bool) -> Result<()> {
        if i.kind == Kind::Gdk {
            return Ok(());
        }
        let dir = i.dir(root);
        files::validate_package(&dir, &i.id)?;
        let name = format!("Velyx.{}", i.id);
        let query = r#"
            $p = @(Get-AppxPackage -Name $env:VELYX_PACKAGE)[0]
            if ($p -and ($p.InstallLocation.TrimEnd('\') -eq $env:VELYX_DIR.TrimEnd('\'))) {
                $m = Get-AppxPackageManifest -Package $p.PackageFullName
                $a = @($m.Package.Applications.Application | Where-Object { $_.Executable -ieq 'Minecraft.Windows.exe' })[0]
                if (!$a) { throw 'Application Minecraft.Windows.exe introuvable' }
                $p.PackageFamilyName + '!' + $a.Id
            }"#;
        let mut actual = if force {
            String::new()
        } else {
            appx(query, &name, &dir)?
        };
        if actual.is_empty() {
            grant(&dir)?;
            appx(
                r#"
                $key='HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock'
                if ((Get-ItemProperty -Path $key -ErrorAction SilentlyContinue).AllowDevelopmentWithoutDevLicense -ne 1) {
                    throw 'Active le mode developpeur de Windows pour les instances UWP.'
                }
                Add-AppxPackage -Register -Path (Join-Path $env:VELYX_DIR 'AppxManifest.xml') -ErrorAction Stop"#,
                &name,
                &dir,
            )?;
            actual = appx(query, &name, &dir)?;
        }
        let (family, app) = actual
            .split_once('!')
            .context("Identité UWP introuvable après enregistrement")?;
        ensure!(
            family
                .to_lowercase()
                .starts_with(&format!("{}_", name.to_lowercase()))
                && !app.is_empty(),
            "Identité UWP incorrecte"
        );
        i.package_family_name = family.into();
        i.application_id = app.into();
        Ok(())
    }

    pub fn other_user(user: &str) -> Result<()> {
        let user = user.trim();
        ensure!(
            !user.is_empty() && !user.contains(['"', '/', '\r', '\n']),
            "Nom Windows incorrect"
        );
        let program = env::current_exe()?;
        Command::new(system32()?.join("runas.exe"))
            .creation_flags(CREATE_NEW_CONSOLE)
            .arg("/profile")
            .arg(format!("/user:{user}"))
            .arg(format!(r#""{}""#, program.display()))
            .spawn()?;
        Ok(())
    }

    pub fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain([0]).collect()
    }

    pub fn warn(error: &str) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(error.as_ref()).as_ptr(),
                wide("Velyx".as_ref()).as_ptr(),
                MB_ICONERROR,
            );
        }
    }
}
#[cfg(windows)]
pub use win::*;

#[cfg(bundled)]
mod native {
    use super::*;
    use std::ffi::CStr;
    include!(concat!(env!("OUT_DIR"), "/assets.rs"));

    unsafe extern "C" {
        fn velyx_activate(id: *const u16) -> i32;
        fn velyx_grant(dir: *const u16) -> bool;
        fn velyx_client(pid: u32, bin: *const u16, error: *mut i8, size: usize) -> bool;
    }
    pub fn grant(dir: &Path) -> Result<()> {
        ensure!(
            unsafe { velyx_grant(wide(dir.as_os_str()).as_ptr()) },
            "Accès AppContainer refusé ({})",
            dir.display()
        );
        Ok(())
    }
    pub fn activate(i: &Instance) -> Result<()> {
        let id = format!("{}!{}", i.package_family_name, i.application_id);
        let hr = unsafe { velyx_activate(wide(id.as_ref()).as_ptr()) };
        ensure!(
            hr >= 0,
            "Échec d’activation Windows (0x{hr:08X}). Lance Velyx sans droits administrateur."
        );
        Ok(())
    }
    fn unpack(path: &Path, data: &[u8]) -> Result<()> {
        if std::fs::read(path).is_ok_and(|bytes| bytes == data) {
            return Ok(());
        }
        crate::model::write(path, data)
    }
    pub fn prepare(root: &Path, i: &Instance) -> Result<()> {
        let assets = root.join("assets");
        // A group of launches may all be unpacking the same fonts on first use.
        static INSTALL: std::sync::Mutex<()> = std::sync::Mutex::new(());
        {
            let _guard = INSTALL.lock().unwrap_or_else(|e| e.into_inner());
            files::managed(&assets)?;
            for (name, data) in ASSETS {
                if let Some(parent) = assets.join(name).parent() {
                    files::managed(parent)?;
                }
                unpack(&assets.join(name), data)?;
            }
            if i.kind == Kind::Uwp {
                grant(&assets)?;
            }
        }
        let bin = i.payload(root).join("bin");
        files::managed(&bin)?;
        unpack(&bin.join("Velyx.dll"), include_bytes!(env!("VELYX_DLL")))?;
        if i.kind == Kind::Uwp {
            grant(&bin)?;
        }
        Ok(())
    }
    pub fn client(root: &Path, i: &Instance, game: u32) -> Result<()> {
        ensure!(
            pid(root, i, &processes()?) == Some(game),
            "L’instance a changé pendant le démarrage"
        );
        let path = wide(i.payload(root).join("bin").as_os_str());
        let mut error = [0i8; 1024];
        ensure!(
            unsafe { velyx_client(game, path.as_ptr(), error.as_mut_ptr(), error.len()) },
            "{}",
            unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy()
        );
        Ok(())
    }
}
#[cfg(bundled)]
pub use native::*;

// Cargo alone provides a portable editor and test runner, without the native game client.
#[cfg(not(bundled))]
mod standalone {
    use super::*;
    use anyhow::bail;
    #[cfg(windows)]
    pub fn grant(_: &Path) -> Result<()> {
        bail!("Build CMake requis")
    }
    pub fn activate(_: &Instance) -> Result<()> {
        bail!("Build CMake requis")
    }
    pub fn prepare(_: &Path, _: &Instance) -> Result<()> {
        bail!("Build CMake requis")
    }
    pub fn client(_: &Path, _: &Instance, _: u32) -> Result<()> {
        bail!("Build CMake requis")
    }
    #[cfg(not(windows))]
    pub fn processes() -> Result<Vec<Process>> {
        Ok(vec![])
    }
    #[cfg(not(windows))]
    pub fn sources(root: &Path) -> Vec<files::Source> {
        local_sources(root)
    }
    #[cfg(not(windows))]
    pub fn other_user(_: &str) -> Result<()> {
        bail!("Windows requis")
    }
    #[cfg(not(windows))]
    pub fn register(_: &Path, _: &mut Instance, _: bool) -> Result<()> {
        bail!("Windows requis")
    }
    #[cfg(not(windows))]
    pub fn warn(error: &str) {
        eprintln!("{error}");
    }
}
#[cfg(not(bundled))]
pub use standalone::*;

pub fn start(root: &Path, i: &Instance) -> Result<Option<std::process::Child>> {
    ensure!(
        cfg!(windows),
        "Lancement de Bedrock disponible sous Windows x64."
    );
    match i.kind {
        Kind::Uwp => {
            activate(i)?;
            Ok(None)
        }
        Kind::Gdk => {
            let folder = i.dir(root);
            let child=Command::new(folder.join(GAME)).current_dir(&folder).spawn()
                .context("Démarrage direct de Minecraft impossible. Vérifie la licence et Gaming Services.")?;
            Ok(Some(child))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_starts_and_reused_pids_cannot_select_another_game() {
        let root = Path::new("root");
        let a = Instance::new("one".into(), "One".into(), String::new(), Kind::Uwp);
        let b = Instance::new("two".into(), "Two".into(), String::new(), Kind::Gdk);
        let mut list = vec![
            Process {
                pid: 42,
                path: PathBuf::from("other").join(GAME),
                family: String::new(),
            },
            Process {
                pid: 123,
                path: b.dir(root).join(GAME),
                family: String::new(),
            },
            Process {
                pid: 456,
                path: a.dir(root).join(GAME),
                family: "Velyx.one_abc".into(),
            },
        ];
        assert_eq!(pid(root, &a, &list), Some(456));
        assert_eq!(pid(root, &b, &list), Some(123));
        list[2].family = "Velyx.two_abc".into();
        assert_eq!(pid(root, &a, &list), None);
        list[2].path = PathBuf::from("unrelated");
        list[2].family.clear();
        assert_eq!(pid(root, &a, &list), None);
    }
}
