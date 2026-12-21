//! Installs a version of the game with the player's Microsoft account.
//!
//! The packages on the Xbox servers are encrypted. Microsoft gives the key to
//! an account that owns Minecraft, and to no other. `velyx-gdk.exe` signs in,
//! asks for that key and unpacks the game. It is a program of its own (see
//! `src/gdk/NOTICE.md`) that prints one JSON object per line. The password only
//! ever goes into Microsoft's window.
use crate::catalog::{self, Version};
use crate::files::{self, Source};
use crate::i18n::t;
use crate::{platform, when};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::cell::Cell;
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

/// Where a player sees and frees the devices tied to their purchases.
pub const DEVICES: &str = "https://account.microsoft.com/devices/content";
/// The Store market every licence question is asked in, sign-in included.
const MARKET: &str = "US";
const CANCELED: &str = "ERR_CANCELED";
/// How long the helper may take to close Microsoft's window and tidy up.
const GRACE: Duration = Duration::from_secs(3);

/// A sentence for the player, and how far along the work is when it is known.
pub type Report<'a> = &'a dyn Fn(String, Option<f32>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum License {
    Owned,
    Trial,
    Refused,
    /// The question got no answer. That says nothing about the account.
    Unknown,
}

impl License {
    fn read(text: Option<&str>) -> Self {
        match text {
            Some("authorized") => Self::Owned,
            Some("trial") => Self::Trial,
            Some("not_entitled") => Self::Refused,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub gamertag: String,
    pub release: License,
    pub preview: License,
}

impl Account {
    fn read(event: &Value) -> Self {
        let text = |key: &str| event[key].as_str();
        Self {
            gamertag: text("gamertag")
                .filter(|s| !s.is_empty())
                .unwrap_or("Xbox")
                .into(),
            release: License::read(text("release")),
            preview: License::read(text("preview")),
        }
    }

    pub fn license(&self, preview: bool) -> License {
        if preview { self.preview } else { self.release }
    }

    /// Say no before two gigabytes are downloaded for nothing.
    fn allows(&self, preview: bool) -> Result<()> {
        let edition = edition(preview);
        match self.license(preview) {
            License::Owned | License::Unknown => Ok(()),
            License::Trial => bail!(crate::trf!(
                "{} only has the trial of {edition}. The full game is needed.",
                "{} n’a que la version d’essai de {edition}. Il faut le jeu complet.",
                self.gamertag
            )),
            License::Refused => bail!(crate::trf!(
                "Microsoft gives {} no licence for {edition}. Sign in with the account that bought the game. If it is this one, it may have reached its limit of 10 devices.",
                "Microsoft ne donne pas de licence {edition} à {}. Connecte le compte qui a acheté le jeu. Si c’est bien celui-ci, il a peut-être atteint sa limite de 10 appareils.",
                self.gamertag
            )),
        }
    }
}

pub fn edition(preview: bool) -> &'static str {
    if preview {
        "Minecraft Preview"
    } else {
        "Minecraft for Windows"
    }
}

#[derive(Debug)]
struct Failure {
    code: String,
    detail: String,
}

impl Failure {
    fn new(code: &str, detail: impl ToString) -> Self {
        Self {
            code: code.into(),
            detail: detail.to_string(),
        }
    }

    /// Nobody signed in yet, or the account that did is gone from Windows.
    fn needs_account(&self) -> bool {
        matches!(
            self.code.as_str(),
            "ERR_AUTH_INTERACTION_REQUIRED"
                | "ERR_AUTH_ACCOUNT_SELECTION"
                | "ERR_AUTH_ACCOUNT_CHANGED"
        )
    }

    /// Unpacking the same file again would fail the same way.
    fn damaged(&self) -> bool {
        self.code == "ERR_MSIXVC_UNSUPPORTED_FORMAT"
            || self.code == "ERR_NATIVE_MSIXVC"
                && ["mismatch", "truncated"]
                    .iter()
                    .any(|word| self.detail.contains(word))
    }

    fn message(&self) -> String {
        let code = &self.code;
        if self.needs_account() {
            return t(
                "Sign in with the Microsoft account that owns Minecraft.",
                "Connecte le compte Microsoft qui possède Minecraft.",
            )
            .into();
        }
        if self.damaged() {
            return t(
                "The package was damaged on the way, so Velyx deleted it. Try the download again.",
                "Le paquet a été abîmé pendant le transfert, Velyx l’a supprimé. Relance le téléchargement.",
            )
            .into();
        }
        match code.as_str() {
            CANCELED => t("Sign-in cancelled.", "Connexion annulée.").into(),
            "ERR_HELPER" => crate::trf!(
                "The Velyx installer did not start. An antivirus may be blocking velyx-gdk.exe. ({})",
                "L’installateur de Velyx n’a pas démarré. Un antivirus bloque peut-être velyx-gdk.exe. ({})",
                self.detail
            ),
            "ERR_AUTH_TIMEOUT" => t(
                "The Microsoft sign-in took too long. Try again.",
                "La connexion Microsoft a pris trop de temps. Réessaie.",
            )
            .into(),
            "ERR_AUTH_DEVICE_BUSY" => t(
                "Another Velyx installation is running. Wait for it to finish.",
                "Une autre installation Velyx est en cours. Attends qu’elle se termine.",
            )
            .into(),
            "ERR_LICENSE_NOT_ENTITLED" => t(
                "Microsoft gave no key for this version to your account. Check that it bought Minecraft.",
                "Microsoft n’a pas donné la clé de cette version à ton compte. Vérifie qu’il a acheté Minecraft.",
            )
            .into(),
            "ERR_LICENSE_FULL_REQUIRED" => t(
                "This account only has the trial of Minecraft. The full game is needed.",
                "Ce compte n’a que la version d’essai de Minecraft. Il faut le jeu complet.",
            )
            .into(),
            "ERR_LICENSE_CATALOG" | "ERR_LICENSE_HTTP" => t(
                "The Microsoft Store did not answer. Check your connection and try again.",
                "Le Microsoft Store n’a pas répondu. Vérifie ta connexion et réessaie.",
            )
            .into(),
            _ if code.starts_with("ERR_AUTH") || code.starts_with("ERR_XBL") => {
                // Windows' own words are the only clue worth passing on. The
                // lines after the first name a source file and a thread.
                let reason = self
                    .detail
                    .find("WAM provider")
                    .and_then(|at| self.detail[at..].lines().next())
                    .unwrap_or(code);
                crate::trf!(
                    "The Microsoft sign-in failed. Check your connection and try again. ({reason})",
                    "La connexion Microsoft a échoué. Vérifie ta connexion et réessaie. ({reason})"
                )
            }
            _ if code.starts_with("ERR_LICENSE") => crate::trf!(
                "Microsoft refused the licence for the game files. ({code})",
                "Microsoft a refusé la licence des fichiers du jeu. ({code})"
            ),
            _ => crate::trf!(
                "The game could not be unpacked. ({})",
                "Déballage du jeu impossible. ({})",
                if self.detail.is_empty() {
                    code
                } else {
                    &self.detail
                }
            ),
        }
    }
}

/// The chosen account and the device key its licence is tied to. The helper
/// encrypts both for this Windows user.
fn cache(root: &Path) -> PathBuf {
    root.join("microsoft-account")
}

/// Whether an account was chosen before. Without one, nothing is asked online.
pub fn remembered(root: &Path) -> bool {
    cache(root).join("wam-account.dpapi").is_file()
}

/// Run the helper and hand over each event. Raising `cancel` ends it early.
fn run(
    program: &Path,
    args: &[&OsStr],
    cancel: &AtomicBool,
    mut event: impl FnMut(&Value),
) -> Result<(), Failure> {
    // They share the account and the device key, so one works at a time.
    static ONE: Mutex<()> = Mutex::new(());
    let stopped = || cancel.load(Ordering::Relaxed);
    let _turn = loop {
        match ONE.try_lock() {
            Ok(turn) => break turn,
            Err(TryLockError::Poisoned(turn)) => break turn.into_inner(),
            Err(TryLockError::WouldBlock) if stopped() => return Err(Failure::new(CANCELED, "")),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(50)),
        }
    };
    let mut command = Command::new(program);
    command
        .args(args)
        // Closing it asks the helper to stop. It also ends with the launcher.
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        command.creation_flags(CREATE_NO_WINDOW);
        // Windows only lets Microsoft's window come up in front of the
        // launcher when the launcher agrees.
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY);
        }
    }
    let mut child = command.spawn().map_err(|e| Failure::new("ERR_HELPER", e))?;
    let output = BufReader::new(child.stdout.take().expect("piped"));
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in output.split(b'\n').map_while(|line| line.ok()) {
            if let Ok(value) = serde_json::from_slice::<Value>(&line)
                && tx.send(value).is_err()
            {
                break;
            }
        }
    });
    let mut failure = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(value) if value["event"] == "error" => {
                let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
                failure = Some(Failure::new(&text("code"), text("detail")));
            }
            Ok(value) => event(&value),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if stopped() {
            drop(child.stdin.take());
            let asked = Instant::now();
            while asked.elapsed() < GRACE && matches!(child.try_wait(), Ok(None)) {
                thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
            return Err(Failure::new(CANCELED, ""));
        }
    }
    let status = child.wait().map_err(|e| Failure::new("ERR_HELPER", e))?;
    match failure {
        Some(failure) => Err(failure),
        None if status.success() => Ok(()),
        None => Err(Failure::new("ERR_HELPER", status)),
    }
}

/// Who the chosen account is and what it owns. Nothing is shown. The keys
/// Microsoft answers with are kept for the unpacking that follows.
fn check(root: &Path, helper: &Path, cancel: &AtomicBool) -> Result<Account, Failure> {
    let mut account = None;
    let cache = cache(root);
    let args = ["status".as_ref(), "--cache".as_ref(), cache.as_os_str()];
    run(helper, &args, cancel, |event| {
        if event["event"] == "account" {
            account = Some(Account::read(event));
        }
    })?;
    account.ok_or_else(|| Failure::new("ERR_HELPER", "status"))
}

/// None when nobody is signed in.
pub fn account(root: &Path) -> Result<Option<Account>> {
    if !remembered(root) {
        return Ok(None);
    }
    match check(root, &platform::helper(root)?, &AtomicBool::new(false)) {
        Ok(account) => Ok(Some(account)),
        Err(e) if e.needs_account() => Ok(None),
        Err(e) => bail!(e.message()),
    }
}

/// Show Microsoft's window. Closing it keeps the account chosen before.
pub fn sign_in(root: &Path, cancel: &AtomicBool, report: Report) -> Result<Account> {
    let helper = platform::helper(root)?;
    files::managed(&cache(root))?;
    report(
        t(
            "Sign in to Microsoft in the window that opens…",
            "Connecte-toi à Microsoft dans la fenêtre qui s’ouvre…",
        )
        .into(),
        None,
    );
    let cache = cache(root);
    let args = ["signin".as_ref(), "--cache".as_ref(), cache.as_os_str()];
    run(&helper, &args, cancel, |_| {})
        .and_then(|()| {
            report(checking(), None);
            check(root, &helper, cancel)
        })
        .map_err(|e| anyhow::anyhow!(e.message()))
}

fn checking() -> String {
    t(
        "Checking your Microsoft account…",
        "Vérification de ton compte Microsoft…",
    )
    .into()
}

/// The folder the helper writes into, emptied before and after.
struct Workshop(PathBuf);

impl Workshop {
    fn open(root: &Path) -> Result<Self> {
        let dir = root.join("cache").join("unpack");
        files::managed(&dir)?;
        if dir.is_dir() {
            fs::remove_dir_all(&dir)?;
        }
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Bring a version to `versions/`, ready to be copied into an instance. None
/// when the player stopped it. A stopped download continues the next time.
pub fn obtain(
    root: &Path,
    version: &Version,
    cancel: &AtomicBool,
    report: Report,
) -> Result<Option<Source>> {
    let dest = version.folder(root);
    if let Ok(source) = files::inspect(&dest) {
        return Ok(Some(source));
    }
    vacant(&dest)?;
    let helper = platform::helper(root)?;
    let stopped = || cancel.load(Ordering::Relaxed);

    // The account first. A refusal must not cost two gigabytes.
    report(checking(), None);
    let account = if remembered(root) {
        check(root, &helper, cancel)
    } else {
        Err(Failure::new("ERR_AUTH_INTERACTION_REQUIRED", ""))
    };
    let account = match account {
        Ok(account) => Ok(account),
        Err(e) if e.needs_account() => sign_in(root, cancel, report),
        Err(e) => Err(anyhow::anyhow!(e.message())),
    };
    if stopped() {
        return Ok(None);
    }
    account?.allows(version.preview)?;

    let mut pace = Pace::default();
    let complete = catalog::download(root, version, &mut |have, total| {
        if let Some(left) = pace.tick(have, total) {
            let amount = if total == 0 {
                when::size(have)
            } else {
                crate::trf!("{} of {}", "{} sur {}", when::size(have), when::size(total))
            };
            report(
                crate::trf!(
                    "Downloading Minecraft {}   ·   {amount}{left}",
                    "Téléchargement de Minecraft {}   ·   {amount}{left}",
                    version.name()
                ),
                share(have, total),
            );
        }
        !stopped()
    })?;
    if !complete {
        return Ok(None);
    }

    let package = version.package(root);
    let workshop = Workshop::open(root)?;
    let out = workshop.0.join(&version.number);
    let name = version.name();
    let unpacking = |part: Option<f32>| {
        let percent = part.map_or_else(String::new, |p| format!("   ·   {:.0} %", p * 100.));
        report(
            crate::trf!(
                "Unpacking Minecraft {name}{percent}",
                "Déballage de Minecraft {name}{percent}"
            ),
            part,
        );
    };
    unpacking(None);
    let cache = cache(root);
    let args = [
        "install".as_ref(),
        "--cache".as_ref(),
        cache.as_os_str(),
        "--market".as_ref(),
        MARKET.as_ref(),
        package.as_os_str(),
        out.as_os_str(),
    ];
    let result = run(&helper, &args, cancel, |event| {
        if event["event"] == "progress" {
            let number = |key: &str| event[key].as_u64().unwrap_or_default();
            unpacking(share(number("current"), number("total")));
        }
    });
    if let Err(e) = result {
        if stopped() {
            return Ok(None);
        }
        if e.damaged() {
            fs::remove_file(&package)?;
        }
        bail!(e.message());
    }

    report(
        t(
            "Checking the game’s signature…",
            "Vérification de la signature du jeu…",
        )
        .into(),
        None,
    );
    if !platform::signed_by_microsoft(&out.join(files::GAME))? {
        fs::remove_file(&package)?;
        bail!(t(
            "This game file is not signed by Microsoft, so Velyx deleted it. Try the download again on another network.",
            "Ce fichier du jeu n’est pas signé par Microsoft, Velyx l’a donc supprimé. Réessaie depuis un autre réseau.",
        ));
    }
    files::inspect(&out)?;
    settle(&out, &dest)?;
    // Two gigabytes nobody needs any more. The list still has the address.
    let _ = fs::remove_file(package);
    files::inspect(&dest).map(Some)
}

/// Whatever sits there is not a game Velyx knows, so it is left alone.
fn vacant(dest: &Path) -> Result<()> {
    ensure!(
        !dest.try_exists()?,
        crate::trf!(
            "Velyx does not recognise the game in {}. Move this folder and try again.",
            "Velyx ne reconnaît pas le jeu dans {}. Déplace ce dossier et réessaie.",
            dest.display()
        )
    );
    Ok(())
}

fn settle(out: &Path, dest: &Path) -> Result<()> {
    let versions = dest
        .parent()
        .context(t("Missing folder", "Dossier manquant"))?;
    files::managed(versions)?;
    fs::create_dir_all(versions)?;
    vacant(dest)?;
    // An antivirus can still be reading what was just written.
    let mut tries = 0;
    loop {
        match fs::rename(out, dest) {
            Ok(()) => return Ok(()),
            Err(e) if tries == 20 => return Err(e.into()),
            Err(_) => {
                tries += 1;
                thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

fn share(done: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| (done as f64 / total as f64).clamp(0., 1.) as f32)
}

/// Turns thousands of small reads into a few lines a second, with the time
/// left once the speed is known.
#[derive(Default)]
struct Pace {
    start: Option<(Instant, u64)>,
    last: Cell<Option<Instant>>,
}

impl Pace {
    fn tick(&mut self, have: u64, total: u64) -> Option<String> {
        let now = Instant::now();
        let (since, first) = *self.start.get_or_insert((now, have));
        let recent = self
            .last
            .get()
            .is_some_and(|last| now - last < Duration::from_millis(150));
        if recent && have != total {
            return None;
        }
        self.last.set(Some(now));
        Some(remaining(
            now - since,
            have - first,
            total.saturating_sub(have),
        ))
    }
}

fn remaining(elapsed: Duration, received: u64, left: u64) -> String {
    if elapsed < Duration::from_secs(3) || received == 0 || left == 0 {
        return String::new();
    }
    let seconds = left as f64 / (received as f64 / elapsed.as_secs_f64());
    if seconds < 60. {
        return t("   ·   less than a minute", "   ·   moins d’une minute").into();
    }
    let minutes = (seconds / 60.).ceil() as u64;
    crate::trf!("   ·   {minutes} min left", "   ·   encore {minutes} min")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not a test: the helper the tests below start. It is this same program,
    /// so its own output is mixed in, as noise the reader must ignore.
    #[test]
    #[ignore = "started by the other tests"]
    fn helper() {
        match std::env::args().next_back().as_deref() {
            Some("--good") => {
                println!("not json");
                println!(r#"{{"event":"progress","current":1,"total":4}}"#);
                println!(
                    r#"{{"event":"account","gamertag":"Alex","release":"authorized","preview":"not_entitled"}}"#
                );
            }
            Some("--refused") => {
                println!(
                    r#"{{"event":"error","code":"ERR_LICENSE_NOT_ENTITLED","detail":"no key"}}"#
                );
                std::process::exit(1);
            }
            Some("--crash") => std::process::exit(3),
            Some("--polite") => {
                let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            }
            Some("--stuck") => thread::sleep(Duration::from_secs(30)),
            _ => {}
        }
    }

    fn start(mode: &str, cancel: &AtomicBool) -> (Result<(), Failure>, Vec<Value>) {
        let mut events = vec![];
        // The mode sits where the test runner expects a name to skip.
        let args = [
            "gdk::tests::helper",
            "--exact",
            "--ignored",
            "--nocapture",
            "--skip",
            mode,
        ];
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        let result = run(&std::env::current_exe().unwrap(), &args, cancel, |e| {
            events.push(e.clone());
        });
        (result, events)
    }

    #[test]
    fn events_are_read_and_noise_is_ignored() {
        let (result, events) = start("--good", &AtomicBool::new(false));
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(events.len(), 2);
        assert_eq!(share(1, 4), Some(0.25));
        let account = Account::read(&events[1]);
        assert_eq!(account.gamertag, "Alex");
        assert!(account.allows(false).is_ok());
        let refusal = account.allows(true).unwrap_err().to_string();
        assert!(refusal.contains("Alex") && refusal.contains("Minecraft Preview"));
    }

    #[test]
    fn failures_keep_their_reason() {
        let quiet = AtomicBool::new(false);
        let failure = start("--refused", &quiet).0.unwrap_err();
        assert_eq!(failure.code, "ERR_LICENSE_NOT_ENTITLED");
        assert_eq!(failure.detail, "no key");
        let failure = start("--crash", &quiet).0.unwrap_err();
        assert_eq!(failure.code, "ERR_HELPER");
        let failure = run(Path::new("missing-helper"), &[], &quiet, |_| {}).unwrap_err();
        assert_eq!(failure.code, "ERR_HELPER");
    }

    #[test]
    fn stopping_does_not_wait_for_the_helper() {
        for (mode, waits) in [("--polite", false), ("--stuck", true)] {
            let cancel = AtomicBool::new(false);
            let mut asked = Instant::now();
            let failure = thread::scope(|scope| {
                let timer = scope.spawn(|| {
                    thread::sleep(Duration::from_millis(400));
                    cancel.store(true, Ordering::Relaxed);
                    Instant::now()
                });
                let failure = start(mode, &cancel).0.unwrap_err();
                asked = timer.join().unwrap();
                failure
            });
            assert_eq!(failure.code, CANCELED);
            assert_eq!(asked.elapsed() >= GRACE, waits, "{mode}");
            assert!(asked.elapsed() < Duration::from_secs(20), "{mode}");
        }
    }

    #[test]
    fn every_failure_has_a_sentence_in_both_languages() {
        for english in [true, false] {
            crate::i18n::set_english(english);
            for code in [
                CANCELED,
                "ERR_HELPER",
                "ERR_AUTH_TIMEOUT",
                "ERR_AUTH_DEVICE_BUSY",
                "ERR_AUTH_FAILED",
                "ERR_AUTH_INTERACTION_REQUIRED",
                "ERR_XBL_XSTS_EMPTY",
                "ERR_LICENSE_CATALOG",
                "ERR_LICENSE_MISSING_KEY",
                "ERR_LICENSE_NOT_ENTITLED",
                "ERR_MSIXVC_UNSUPPORTED_FORMAT",
                "ERR_NATIVE_MSIXVC",
                "",
            ] {
                let text = Failure::new(code, "").message();
                assert!(text.len() > 15, "{code}: {text}");
            }
        }
        let text = Failure::new(
            "ERR_AUTH_FAILED",
            "sign-in: WAM provider error 0x1: no network\r\nfile.cpp(3) tid(4)",
        )
        .message();
        assert!(text.contains("no network") && !text.contains("file.cpp"));
    }

    #[test]
    fn only_a_damaged_package_is_thrown_away() {
        let damaged = |code, detail: &str| Failure::new(code, detail).damaged();
        assert!(damaged("ERR_MSIXVC_UNSUPPORTED_FORMAT", ""));
        assert!(damaged(
            "ERR_NATIVE_MSIXVC",
            "data page digest mismatch at 4096"
        ));
        assert!(damaged("ERR_NATIVE_MSIXVC", "truncated package"));
        assert!(!damaged(
            "ERR_NATIVE_MSIXVC",
            "native installation operation failed"
        ));
        assert!(!damaged("ERR_LICENSE_NOT_ENTITLED", "mismatch"));
    }

    #[test]
    fn a_ready_version_needs_no_account_and_no_connection() {
        let dir = tempfile::tempdir().unwrap();
        let version = catalog::sample("1.26.51.1", false);
        let folder = version.folder(dir.path());
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(files::GAME), "MZ").unwrap();
        fs::write(
            folder.join("MicrosoftGame.Config"),
            r#"<Game><Identity Version="1"/></Game>"#,
        )
        .unwrap();
        let source = obtain(dir.path(), &version, &AtomicBool::new(false), &|_, _| {
            panic!("nothing to wait for")
        })
        .unwrap()
        .unwrap();
        assert_eq!(source.path, folder);
        assert!(!remembered(dir.path()));
        assert_eq!(account(dir.path()).unwrap(), None);
    }

    #[test]
    fn the_workshop_is_empty_before_and_after() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("cache/unpack/old");
        fs::create_dir_all(&old).unwrap();
        let shop = Workshop::open(dir.path()).unwrap();
        assert!(!old.exists() && shop.0.is_dir());
        fs::write(shop.0.join("game"), "x").unwrap();
        let place = shop.0.clone();
        drop(shop);
        assert!(!place.exists());
        // A folder that is not a game is never replaced.
        let out = dir.path().join("out");
        let dest = dir.path().join("versions/1");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir_all(&dest).unwrap();
        assert!(settle(&out, &dest).is_err());
        fs::remove_dir(&dest).unwrap();
        settle(&out, &dest).unwrap();
        assert!(dest.is_dir() && !out.exists());
    }

    #[test]
    fn the_time_left_waits_for_a_real_speed() {
        crate::i18n::set_english(true);
        let second = Duration::from_secs(1);
        assert_eq!(remaining(second, 100, 100), "");
        assert_eq!(remaining(10 * second, 0, 100), "");
        assert!(remaining(10 * second, 100, 100).contains("less than a minute"));
        assert!(remaining(10 * second, 100, 1000).contains("2 min"));
        let mut pace = Pace::default();
        assert!(pace.tick(0, 10).is_some());
        assert!(pace.tick(1, 10).is_none());
        assert!(pace.tick(10, 10).is_some());
    }
}
