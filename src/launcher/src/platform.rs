use crate::{
    files::{self, GAME},
    model::{Instance, Kind},
};
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug)]
pub struct Process {
    pub pid: u32,
    pub path: PathBuf,
    pub family: String,
}

#[cfg(any(windows, test))]
fn normalized(path: &Path) -> String {
    let path = path.to_string_lossy();
    let path = path.trim_start_matches(r"\\?\");
    if path.contains('/') {
        path.replace('/', r"\").to_lowercase()
    } else {
        path.to_lowercase()
    }
}

fn matches_family(instance: &Instance, family: &str) -> bool {
    if instance.kind == Kind::Gdk || family.is_empty() {
        return true;
    }
    // A package must match the complete ID, including its terminating underscore.
    family.split_once('_').is_some_and(|(package, _)| {
        package.split_once('.').is_some_and(|(owner, id)| {
            owner.eq_ignore_ascii_case("Velyx") && id.eq_ignore_ascii_case(&instance.id)
        })
    })
}

fn instances_dir(root: &Path) -> String {
    root.join("instances")
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', r"\")
}

// Extract a borrowed instance ID only from a complete, verified executable
// path. Keep Unicode case folding for non-ASCII Windows user profile names.
fn instance_id<'a>(dir: &str, path: &'a str) -> Option<&'a str> {
    let path = path.trim_start_matches(r"\\?\");
    let (parent, exe) = path.rsplit_once(['\\', '/'])?;
    if !exe.eq_ignore_ascii_case(GAME) {
        return None;
    }
    let (base, id) = parent.rsplit_once(['\\', '/'])?;
    if base != dir && !base.eq_ignore_ascii_case(dir) {
        // A different ASCII directory cannot match after Unicode folding.
        if base.is_ascii() && dir.is_ascii() && !base.contains('/') {
            return None;
        }
        let base = base.replace('/', r"\");
        if !base.eq_ignore_ascii_case(dir) && base.to_lowercase() != dir.to_lowercase() {
            return None;
        }
    }
    Some(id)
}

pub fn pid(root: &Path, instance: &Instance, processes: &[Process]) -> Option<u32> {
    if processes.is_empty() {
        return None;
    }
    let dir = instances_dir(root);
    processes.iter().find_map(|p| {
        let path = p.path.to_string_lossy();
        let id = instance_id(&dir, &path)?;
        (id.eq_ignore_ascii_case(&instance.id) && matches_family(instance, &p.family))
            .then_some(p.pid)
    })
}

// Validated library IDs are ASCII and usually already lowercase.
fn key(id: &str) -> std::borrow::Cow<'_, str> {
    if id.bytes().any(|b| b.is_ascii_uppercase()) {
        std::borrow::Cow::Owned(id.to_ascii_lowercase())
    } else {
        std::borrow::Cow::Borrowed(id)
    }
}

/// Index IDs, not repeated copies of the entire Windows profile path. Small
/// snapshots can use a direct lookup without allocating a temporary table.
pub fn active(root: &Path, instances: &[Instance], processes: &[Process]) -> BTreeMap<String, u32> {
    let mut active = BTreeMap::new();
    if processes.is_empty() || instances.is_empty() {
        return active;
    }
    let dir = instances_dir(root);
    let index = (processes.len() > 4 && instances.len() > 8).then(|| {
        instances
            .iter()
            .map(|i| (key(&i.id), i))
            .collect::<HashMap<_, _>>()
    });
    for process in processes {
        let path = process.path.to_string_lossy();
        let Some(id) = instance_id(&dir, &path) else {
            continue;
        };
        let row = match &index {
            Some(map) => map.get(key(id).as_ref()).copied(),
            None => instances.iter().find(|i| i.id.eq_ignore_ascii_case(id)),
        };
        if let Some(i) = row
            && matches_family(i, &process.family)
        {
            active.entry(i.id.clone()).or_insert(process.pid);
            if active.len() == instances.len() {
                break;
            }
        }
    }
    active
}

#[cfg(any(windows, test))]
fn game_executable(name: &[u16]) -> bool {
    // The target name is ASCII. Compare directly against the null-terminated
    // Toolhelp buffer so unrelated processes need no allocation or decoding.
    let mut words = name.iter().copied();
    GAME.bytes().all(|b| {
        words.next().is_some_and(|w| {
            w == u16::from(b.to_ascii_lowercase()) || w == u16::from(b.to_ascii_uppercase())
        })
    }) && words.next() == Some(0)
}

#[cfg(windows)]
pub fn choose_file(shader: bool) -> Result<Option<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buf = vec![0u16; 32768];
    let (filters, title) = if shader {
        (
            if crate::i18n::english() {
                windows_sys::w!("Java shader (*.fsh, *.glsl, *.zip)\0*.fsh;*.glsl;*.zip\0")
            } else {
                windows_sys::w!("Shader Java (*.fsh, *.glsl, *.zip)\0*.fsh;*.glsl;*.zip\0")
            },
            if crate::i18n::english() {
                windows_sys::w!("Choose a Java shader")
            } else {
                windows_sys::w!("Choisir un shader Java")
            },
        )
    } else {
        (
            windows_sys::w!("Minecraft Bedrock\0Minecraft.Windows.exe\0"),
            if crate::i18n::english() {
                windows_sys::w!("Select Minecraft.Windows.exe in your Bedrock installation")
            } else {
                windows_sys::w!("Sélectionner Minecraft.Windows.exe dans l’installation Bedrock")
            },
        )
    };
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        lpstrFilter: filters,
        lpstrTitle: title,
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        let code = unsafe { CommDlgExtendedError() };
        ensure!(
            code == 0,
            crate::trf!(
                "Could not open the Windows file picker ({code}).",
                "Impossible d’ouvrir le sélecteur Windows ({code})."
            )
        );
        return Ok(None);
    }
    let size = buf
        .iter()
        .position(|&x| x == 0)
        .context(crate::i18n::t("Path too long", "Chemin trop long"))?;
    Ok(Some(OsString::from_wide(&buf[..size]).into()))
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
        Foundation::{
            CloseHandle, ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        },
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

    /// Resident bytes, including shared pages. A process may have exited or
    /// become inaccessible since the snapshot. Never treat that as zero RAM.
    pub fn working_set(pid: u32) -> Option<u64> {
        use windows_sys::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            return None;
        }
        let handle = Handle(raw);
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: size,
            ..Default::default()
        };
        let ok = unsafe { K32GetProcessMemoryInfo(handle.0, &mut counters, size) };
        (ok != 0).then_some(counters.WorkingSetSize as u64)
    }

    /// Keep a secondary logon profile loaded while its game is still running.
    /// This handle grants no control over the game.
    pub struct GameLifetime(Handle);

    impl GameLifetime {
        pub fn open(pid: u32) -> Result<Self> {
            use windows_sys::Win32::System::Threading::PROCESS_SYNCHRONIZE;
            let raw = unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    0,
                    pid,
                )
            };
            ensure!(
                !raw.is_null(),
                crate::i18n::t(
                    "The Minecraft window closed.",
                    "La fenêtre Minecraft s’est fermée."
                )
            );
            let handle = Handle(raw);
            ensure!(
                crate::identity::process(handle.0)? == crate::identity::current()?,
                crate::i18n::t(
                    "The game switched to another Windows user.",
                    "Le jeu a changé d’utilisateur Windows."
                )
            );
            Ok(Self(handle))
        }

        pub fn wait(self) {
            use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
            unsafe {
                WaitForSingleObject(self.0.0, INFINITE);
            }
        }
    }

    fn game_ids() -> Result<Vec<u32>> {
        let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        ensure!(
            handle != INVALID_HANDLE_VALUE,
            crate::i18n::t(
                "Cannot read the process list",
                "Lecture des processus impossible"
            )
        );
        let snapshot = Handle(handle);
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut list = Vec::new();
        let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        ensure!(
            more != 0,
            crate::i18n::t(
                "Windows process list unavailable",
                "Liste de processus Windows indisponible"
            )
        );
        while more != 0 {
            if game_executable(&entry.szExeFile) {
                list.push(entry.th32ProcessID);
            }
            more = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
        Ok(list)
    }

    // Only check the continued presence of the PIDs confirmed by each launcher.
    // Processes belonging to another user need no open handle or elevated access.
    pub fn simultaneous(expected: &[u32]) -> Result<()> {
        let running = game_ids()?;
        ensure!(
            expected
                .iter()
                .enumerate()
                .all(|(index, id)| running.contains(id) && !expected[..index].contains(id)),
            crate::i18n::t(
                "Some windows closed. Check the licence and Gaming Services in each Windows session.",
                "Toutes les fenêtres ne sont pas restées ouvertes. Vérifie la licence et Gaming Services dans chaque session Windows."
            )
        );
        Ok(())
    }

    pub fn processes() -> Result<Vec<Process>> {
        let ids = game_ids()?;
        let mut list = Vec::with_capacity(ids.len());
        if ids.is_empty() {
            return Ok(list);
        }
        // Avoid zero-filling 64 KiB on every poll for ordinary installation
        // paths. A single fallback buffer handles every longer path in this scan.
        let mut short = [0u16; 512];
        let mut long = Vec::new();
        // Each runas session has a separate launcher process. Cache only the
        // launcher's own SID. A game's owner must be checked on every scan.
        static OWNER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        if OWNER.get().is_none() {
            let _ = OWNER.set(crate::identity::current()?);
        }
        let owner = OWNER.get().context(crate::i18n::t(
            "Windows identity unavailable",
            "Identité Windows indisponible",
        ))?;
        for pid in ids {
            let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if !raw.is_null() {
                let handle = Handle(raw);
                let mut path = if long.is_empty() {
                    short.as_mut_slice()
                } else {
                    long.as_mut_slice()
                };
                let mut len = path.len() as u32;
                if unsafe { QueryFullProcessImageNameW(handle.0, 0, path.as_mut_ptr(), &mut len) }
                    == 0
                {
                    if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER || !long.is_empty() {
                        continue;
                    }
                    long.resize(32768, 0u16);
                    path = long.as_mut_slice();
                    len = path.len() as u32;
                    if unsafe {
                        QueryFullProcessImageNameW(handle.0, 0, path.as_mut_ptr(), &mut len)
                    } == 0
                    {
                        continue;
                    }
                }
                if crate::identity::process(handle.0)
                    .as_ref()
                    .is_ok_and(|sid| sid == owner)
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
        Ok(list)
    }

    fn system32() -> Result<PathBuf> {
        Ok(PathBuf::from(
            env::var_os("SystemRoot")
                .context(crate::i18n::t("Missing SystemRoot", "SystemRoot manquant"))?,
        )
        .join("System32"))
    }

    // Only fixed script text goes through PowerShell. All paths and identifiers
    // are Unicode environment variables, including paths containing apostrophes.
    fn appx(script: &str, name: &str, dir: &Path) -> Result<String> {
        powershell(script, name, dir).context("AppX")
    }

    fn powershell(script: &str, name: &str, path: &Path) -> Result<String> {
        let cmd = format!(
            "$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); {script}"
        );
        let result = Command::new(system32()?.join(r"WindowsPowerShell\v1.0\powershell.exe"))
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &cmd])
            .env("VELYX_PACKAGE", name)
            .env("VELYX_DIR", path)
            // Set by a newer PowerShell, it hides the modules of this one.
            .env_remove("PSModulePath")
            .output()?;
        ensure!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr).trim()
        );
        Ok(String::from_utf8(result.stdout)?.trim().to_owned())
    }

    /// The signature Windows itself finds valid, and who made it.
    pub fn signed_by_microsoft(file: &Path) -> Result<bool> {
        let signer = powershell(
            "$s = Get-AuthenticodeSignature -LiteralPath $env:VELYX_DIR; if ($s.Status -eq 'Valid') { $s.SignerCertificate.GetNameInfo('SimpleName', $false) }",
            "",
            file,
        )
        .context(crate::i18n::t(
            "Windows could not check the game’s signature",
            "Windows n’a pas pu vérifier la signature du jeu",
        ))?;
        Ok(signer == "Microsoft Corporation")
    }

    /// Bytes this user can still write on the disk that holds `path`.
    pub fn free_space(path: &Path) -> Option<u64> {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let mut free = 0;
        let done = unsafe {
            GetDiskFreeSpaceExW(
                wide(path.as_os_str()).as_ptr(),
                &mut free,
                null_mut(),
                null_mut(),
            )
        };
        (done != 0).then_some(free)
    }

    pub fn sources(root: &Path) -> Vec<files::Source> {
        let mut list = local_sources(root);
        let mut try_add = |path: PathBuf| {
            let key = normalized(&path);
            if !list.iter().any(|s| normalized(&s.path) == key)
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
        let (family, app) = actual.split_once('!').context(crate::i18n::t(
            "UWP identity missing after registration",
            "Identité UWP introuvable après enregistrement",
        ))?;
        ensure!(
            family
                .to_lowercase()
                .starts_with(&format!("{}_", name.to_lowercase()))
                && !app.is_empty(),
            crate::i18n::t("Invalid UWP identity", "Identité UWP incorrecte")
        );
        i.package_family_name = family.into();
        i.application_id = app.into();
        Ok(())
    }

    pub fn other_user(user: &str, args: &str) -> Result<std::process::Child> {
        let user = user.trim();
        ensure!(
            !user.is_empty() && !user.contains(['"', '/', '\r', '\n']),
            crate::i18n::t("Invalid Windows user name", "Nom Windows incorrect")
        );
        let program = env::current_exe()?;
        Ok(Command::new(system32()?.join("runas.exe"))
            .current_dir(system32()?)
            .creation_flags(CREATE_NEW_CONSOLE)
            .arg("/profile")
            .arg(format!("/user:{user}"))
            .arg(format!(r#""{}"{args}"#, program.display()))
            .spawn()?)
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
        fn velyx_inject(pid: u32, dll: *const u16, detail: *mut i8, size: usize) -> i32;
    }
    pub fn grant(dir: &Path) -> Result<()> {
        ensure!(
            unsafe { velyx_grant(wide(dir.as_os_str()).as_ptr()) },
            crate::trf!(
                "AppContainer access denied ({})",
                "Accès AppContainer refusé ({})",
                dir.display()
            )
        );
        Ok(())
    }
    pub fn activate(i: &Instance) -> Result<()> {
        let id = format!("{}!{}", i.package_family_name, i.application_id);
        let hr = unsafe { velyx_activate(wide(id.as_ref()).as_ptr()) };
        ensure!(
            hr >= 0,
            crate::trf!(
                "Windows activation failed (0x{hr:08X}). Run Velyx without administrator privileges.",
                "Échec d’activation Windows (0x{hr:08X}). Lance Velyx sans droits administrateur."
            )
        );
        Ok(())
    }
    fn unpack(path: &Path, data: &[u8]) -> Result<()> {
        if files::same_contents(path, data).unwrap_or(false) {
            return Ok(());
        }
        crate::model::write(path, data)
    }
    /// The program that signs in to Microsoft and unpacks the game.
    pub fn helper(root: &Path) -> Result<PathBuf> {
        static UNPACK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = UNPACK.lock().unwrap_or_else(|e| e.into_inner());
        let bin = root.join("bin");
        files::managed(&bin)?;
        let program = bin.join("velyx-gdk.exe");
        unpack(&program, include_bytes!(env!("VELYX_GDK")))?;
        Ok(program)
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
            crate::i18n::t(
                "The instance changed during launch",
                "L’instance a changé pendant le démarrage"
            )
        );
        let dll = wide(i.payload(root).join("bin/Velyx.dll").as_os_str());
        let mut detail = [0i8; 512];
        let code = unsafe { velyx_inject(game, dll.as_ptr(), detail.as_mut_ptr(), detail.len()) };
        let detail = unsafe { CStr::from_ptr(detail.as_ptr()) }.to_string_lossy();
        // The codes are those of InjectResult in src/core/Process.hpp.
        let problem = match code {
            0 | 7 => return Ok(()),
            1 => crate::i18n::t(
                "Velyx.dll disappeared before loading. An antivirus may have quarantined it.",
                "Velyx.dll a disparu avant le chargement. Un antivirus l’a peut-être mise en quarantaine.",
            ),
            2 => crate::i18n::t(
                "Minecraft closed before Velyx could load.",
                "Minecraft s’est fermé avant le chargement de Velyx.",
            ),
            3 => crate::i18n::t(
                "Windows denied access to the game. Check your antivirus.",
                "Windows a refusé l’accès au jeu. Vérifie ton antivirus.",
            ),
            4 => crate::i18n::t(
                "The game refused Velyx.dll. An antivirus may be blocking it.",
                "Le jeu a refusé Velyx.dll. Un antivirus la bloque peut-être.",
            ),
            5 => crate::i18n::t(
                "The game is slow to answer. Velyx may still appear in a few seconds.",
                "Le jeu met du temps à répondre. Velyx peut encore apparaître dans quelques secondes.",
            ),
            _ => crate::i18n::t(
                "Velyx could not load in the game.",
                "Velyx n’a pas pu se charger dans le jeu.",
            ),
        };
        if detail.is_empty() {
            anyhow::bail!("{problem}")
        }
        anyhow::bail!("{problem} ({detail})")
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
        bail!(crate::i18n::t("CMake build required", "Build CMake requis"))
    }
    pub fn activate(_: &Instance) -> Result<()> {
        bail!(crate::i18n::t("CMake build required", "Build CMake requis"))
    }
    pub fn helper(_: &Path) -> Result<PathBuf> {
        bail!(crate::i18n::t("CMake build required", "Build CMake requis"))
    }
    pub fn prepare(_: &Path, _: &Instance) -> Result<()> {
        bail!(crate::i18n::t("CMake build required", "Build CMake requis"))
    }
    pub fn client(_: &Path, _: &Instance, _: u32) -> Result<()> {
        bail!(crate::i18n::t("CMake build required", "Build CMake requis"))
    }
    #[cfg(not(windows))]
    pub fn processes() -> Result<Vec<Process>> {
        Ok(vec![])
    }
    #[cfg(not(windows))]
    pub fn working_set(_: u32) -> Option<u64> {
        None
    }
    #[cfg(not(windows))]
    pub fn sources(root: &Path) -> Vec<files::Source> {
        local_sources(root)
    }
    #[cfg(not(windows))]
    pub fn signed_by_microsoft(_: &Path) -> Result<bool> {
        bail!(crate::i18n::t("Windows required", "Windows requis"))
    }
    #[cfg(not(windows))]
    pub fn free_space(_: &Path) -> Option<u64> {
        None
    }
    #[cfg(not(windows))]
    pub fn other_user(_: &str, _: &str) -> Result<std::process::Child> {
        bail!(crate::i18n::t("Windows required", "Windows requis"))
    }
    #[cfg(not(windows))]
    pub fn register(_: &Path, _: &mut Instance, _: bool) -> Result<()> {
        bail!(crate::i18n::t("Windows required", "Windows requis"))
    }
    #[cfg(not(windows))]
    pub fn warn(error: &str) {
        eprintln!("{error}");
    }
}
#[cfg(not(bundled))]
pub use standalone::*;

/// A GDK game reads a `minecraft://` link from its command line, the way Windows
/// passes one to the registered copy. It only does so while starting.
pub fn start(root: &Path, i: &Instance, link: Option<&str>) -> Result<Option<std::process::Child>> {
    ensure!(
        cfg!(windows),
        crate::i18n::t(
            "Launching Bedrock requires Windows x64.",
            "Lancement de Bedrock disponible sous Windows x64."
        )
    );
    match i.kind {
        Kind::Uwp => {
            ensure!(link.is_none(), "UWP");
            activate(i)?;
            Ok(None)
        }
        Kind::Gdk => {
            let folder = i.dir(root);
            let child=Command::new(folder.join(GAME)).args(link).current_dir(&folder).spawn()
                .context(crate::i18n::t("Could not launch Minecraft directly. Check your licence and Gaming Services.", "Démarrage direct de Minecraft impossible. Vérifie la licence et Gaming Services."))?;
            Ok(Some(child))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn only_microsoft_passes_the_signature_check() {
        // This program carries no signature at all.
        let own = std::env::current_exe().unwrap();
        assert!(!signed_by_microsoft(&own).unwrap());
        assert!(!signed_by_microsoft(&own.with_file_name("it's missing.exe")).unwrap_or(false));
        assert!(free_space(&std::env::temp_dir()).is_some_and(|n| n > 0));
    }

    /// Point `VELYX_TEST_SIGNED` at an installed copy of the game.
    #[test]
    #[cfg(windows)]
    #[ignore = "requires VELYX_TEST_SIGNED"]
    fn the_real_game_passes_and_a_changed_copy_does_not() {
        let Some(game) = std::env::var_os("VELYX_TEST_SIGNED") else {
            return;
        };
        assert!(signed_by_microsoft(Path::new(&game)).unwrap());
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join(GAME);
        let mut bytes = std::fs::read(&game).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        std::fs::write(&copy, bytes).unwrap();
        assert!(!signed_by_microsoft(&copy).unwrap());
    }

    #[test]
    fn missing_process_has_no_memory_reading() {
        assert_eq!(working_set(0), None);
    }

    #[test]
    fn executable_filter_is_exact_and_case_insensitive() {
        let matches = |s: &str| game_executable(&s.encode_utf16().collect::<Vec<_>>());
        assert!(matches("minecraft.WINDOWS.EXE\0trailing bytes"));
        assert!(!matches("Minecraft.Windows.exe.old\0"));
        assert!(!matches("Minecraft.Windows.exe"));
        assert!(!matches("Minecraft.exe\0"));
        assert!(!matches("ōinecraft.Windows.exe\0"));
    }

    #[test]
    fn batch_keeps_first_valid_family_and_handles_path_variants() {
        let root = Path::new(r"C:\Users\Éloïse\AppData\Roaming\Velyx");
        let instances = [
            Instance::new("one".into(), "One".into(), String::new(), Kind::Uwp),
            Instance::new("two".into(), "Two".into(), String::new(), Kind::Gdk),
            Instance::new("three".into(), "Three".into(), String::new(), Kind::Uwp),
        ];
        let process = |pid, id, family: &str| Process {
            pid,
            path: format!(
                r"\\?\c:/users/éloïse/appdata/roaming/velyx/instances/{id}/minecraft.windows.exe"
            )
            .into(),
            family: family.into(),
        };
        let list = [
            process(11, "ONE", "Velyx.one-more_abc"),
            process(12, "one", "Velyx.other_xyz"),
            process(13, "one", "VELYX.ONE_abc"),
            process(14, "one", ""),
            process(15, "two", "other.family_xyz"),
            process(16, "three", ""),
            process(17, "three", "Velyx.three_xyz"),
        ];
        let result = active(root, &instances, &list);
        assert_eq!(
            result,
            BTreeMap::from([("one".into(), 13), ("two".into(), 15), ("three".into(), 16)])
        );
        for i in &instances {
            assert_eq!(result.get(&i.id).copied(), pid(root, i, &list));
        }
        assert!(active(root, &instances, &list[..2]).is_empty());
        assert!(active(root, &instances, &[]).is_empty());
    }

    #[test]
    fn sparse_and_indexed_paths_require_the_entire_directory_and_family() {
        let root = Path::new(r"\\?\C:\Users\Éloïse\AppData\Roaming\Velyx");
        let instances: Vec<_> = (0..24)
            .map(|k| Instance::new(format!("Slot-{k}"), String::new(), String::new(), Kind::Uwp))
            .collect();
        let process = |pid, path: &str, family: &str| Process {
            pid,
            path: path.into(),
            family: family.into(),
        };
        let dir = r"C:\Users\Éloïse\AppData\Roaming\Velyx\instances";
        let good = format!(r"{dir}\Slot-2\{GAME}");
        let mut list = vec![
            process(1, &format!(r"X{good}"), "Velyx.Slot-2_a"),
            process(2, &format!(r"{dir}\other\Slot-2\{GAME}"), "Velyx.Slot-2_a"),
            process(3, &format!("{good}.old"), "Velyx.Slot-2_a"),
            process(4, &format!(r"{dir}\Slot-2\{GAME}\"), "Velyx.Slot-2_a"),
            process(5, &good, "Velyx.Slot-23_a"),
            process(6, &good, "Velyx.Slot-2"),
            process(7, &good, "Velyx.Slot-2_a"),
            process(8, &good, ""),
            process(9, &format!(r"{dir}\SLOT-23\{GAME}"), "velyx.slot-23_a"),
        ];
        for snapshot in [&list[..4], &list[5..], &list[..]] {
            let got = active(root, &instances, snapshot);
            assert_eq!(got, v030_active(root, &instances, snapshot));
            for i in &instances {
                assert_eq!(got.get(&i.id).copied(), pid(root, i, snapshot));
            }
        }
        let got = active(root, &instances, &list);
        assert_eq!(
            got,
            BTreeMap::from([("Slot-2".into(), 7), ("Slot-23".into(), 9)])
        );
        // A later snapshot can reuse the same PID under a different owner.
        list[6].path = instances[1].dir(root).join(GAME);
        list[6].family = "Velyx.Slot-1_xyz".into();
        let got = active(root, &instances, &list);
        assert_eq!(got["Slot-1"], 7);
        assert_eq!(got["Slot-2"], 8);
    }

    #[test]
    fn unusually_long_profile_paths_match_without_truncating_the_instance() {
        let root = PathBuf::from(format!(r"C:\Users\{}\Velyx", "a\\".repeat(300)));
        let instance = Instance::new("one".into(), "One".into(), String::new(), Kind::Gdk);
        let list = [Process {
            pid: 8,
            path: instance.dir(&root).join(GAME),
            family: String::new(),
        }];
        assert_eq!(pid(&root, &instance, &list), Some(8));
        assert_eq!(active(&root, &[instance], &list)["one"], 8);
    }

    // The full-path index shipped in v0.3.0, used by equivalence tests and benchmarks.
    fn v030_family(instance: &Instance, family: &str) -> bool {
        if instance.kind == Kind::Gdk || family.is_empty() {
            return true;
        }
        let expected = format!("Velyx.{}_", instance.id);
        family
            .get(..expected.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(&expected))
    }

    fn v030_active(
        root: &Path,
        instances: &[Instance],
        processes: &[Process],
    ) -> BTreeMap<String, u32> {
        let mut active = BTreeMap::new();
        if processes.is_empty() {
            return active;
        }
        let mut waiting: HashMap<_, _> = instances
            .iter()
            .map(|i| (normalized(&i.dir(root).join(GAME)), i))
            .collect();
        for process in processes {
            if waiting.is_empty() {
                break;
            }
            if let std::collections::hash_map::Entry::Occupied(entry) =
                waiting.entry(normalized(&process.path))
                && v030_family(entry.get(), &process.family)
            {
                active.insert(entry.remove().id.clone(), process.pid);
            }
        }
        active
    }

    fn scan_reference(
        root: &Path,
        instances: &[Instance],
        processes: &[Process],
    ) -> BTreeMap<String, u32> {
        let normalize = |path: &Path| {
            path.to_string_lossy()
                .trim_start_matches(r"\\?\")
                .replace('/', r"\")
                .to_lowercase()
        };
        let mut result = BTreeMap::new();
        for i in instances {
            let game = i.dir(root).join(GAME);
            if let Some(p) = processes.iter().find(|p| {
                normalize(&p.path) == normalize(&game)
                    && (i.kind == Kind::Gdk
                        || p.family.is_empty()
                        || p.family
                            .to_ascii_lowercase()
                            .starts_with(&format!("velyx.{}_", i.id.to_ascii_lowercase())))
            }) {
                result.insert(i.id.clone(), p.pid);
            }
        }
        result
    }

    /// cargo test --release -p velyx-launcher benchmark_process_matching -- --ignored --nocapture
    #[test]
    #[ignore = "microbenchmark of path matching only, excluding Windows process enumeration"]
    fn benchmark_process_matching() {
        use std::{hint::black_box, time::Instant};
        let root = Path::new(r"C:\Users\Player\AppData\Roaming\Velyx");
        for (n, live) in [(4, 4), (16, 16), (64, 64), (256, 4), (256, 256)] {
            let instances: Vec<_> = (0..n)
                .map(|k| {
                    let kind = if k % 2 == 0 { Kind::Uwp } else { Kind::Gdk };
                    Instance::new(
                        format!("survie-{k}"),
                        format!("Survie {k}"),
                        "1.26.52".into(),
                        kind,
                    )
                })
                .collect();
            let list: Vec<_> = instances
                .iter()
                .enumerate()
                .rev()
                .take(live)
                .map(|(k, i)| Process {
                    pid: 10_000 + k as u32,
                    path: format!(r"{}\instances\{}\{}", root.display(), i.id, GAME).into(),
                    family: if i.kind == Kind::Uwp {
                        format!("Velyx.{}_abc", i.id)
                    } else {
                        String::new()
                    },
                })
                .collect();
            let old = || v030_active(black_box(root), black_box(&instances), black_box(&list));
            let new = || active(black_box(root), black_box(&instances), black_box(&list));
            assert_eq!(old(), new());
            assert_eq!(scan_reference(root, &instances, &list), new());
            assert_eq!(new().len(), live);
            let time = |lookup: &dyn Fn() -> BTreeMap<String, u32>| {
                let loops = 8192 / n;
                let mut samples = [0.; 5];
                for micros in &mut samples {
                    let start = Instant::now();
                    for _ in 0..loops {
                        black_box(lookup());
                    }
                    *micros = start.elapsed().as_secs_f64() * 1e6 / loops as f64;
                }
                samples.sort_by(f64::total_cmp);
                samples[samples.len() / 2]
            };
            println!(
                "{n} instances, {live} game paths, v0.3.0 {:.2} µs, now {:.2} µs per snapshot (median of 5 batches)",
                time(&old),
                time(&new)
            );
        }
    }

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
