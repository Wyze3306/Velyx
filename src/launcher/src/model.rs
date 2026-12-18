use crate::i18n::t;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .with_context(|| {
                    crate::trf!(
                        "Invalid JSON in {}",
                        "JSON invalide dans {}",
                        path.display()
                    )
                })?,
        )),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .context(t("Missing folder", "Dossier manquant"))?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).with_context(|| {
        crate::trf!(
            "Could not write to {}",
            "Écriture impossible dans {}",
            path.display()
        )
    })?;
    Ok(())
}

pub fn lock(root: &Path) -> Result<File> {
    fs::create_dir_all(root)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("launcher.lock"))?;
    file.try_lock().context(t(
        "Velyx is already open for this Windows user.",
        "Velyx est déjà ouvert pour cet utilisateur Windows.",
    ))?;
    Ok(file)
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Uwp,
    Gdk,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Uwp => "UWP",
            Self::Gdk => "GDK",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub label: String,
    pub gamertag: String,
    pub color: String,
    pub instance_id: String,
    pub note: String,
    pub last_used_ms: u64,
    pub total_play_seconds: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub game_version: String,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub package_family_name: String,
    #[serde(default)]
    pub application_id: String,
    #[serde(default = "enabled")]
    pub inject_velyx: bool,
    #[serde(default = "global")]
    pub profile: String,
    #[serde(default)]
    pub guided: bool,
    #[serde(default)]
    pub last_played_ms: u64,
    #[serde(default)]
    pub total_play_seconds: u64,
    #[serde(default)]
    pub archived: bool,
    #[serde(default, skip_serializing)]
    account_id: String,
}

fn enabled() -> bool {
    true
}
fn global() -> String {
    "Global".into()
}

impl Instance {
    pub fn new(id: String, name: String, version: String, kind: Kind) -> Self {
        Self {
            id,
            name,
            kind,
            game_version: version,
            package_family_name: String::new(),
            application_id: String::new(),
            inject_velyx: true,
            profile: global(),
            guided: false,
            last_played_ms: 0,
            total_play_seconds: 0,
            archived: false,
            account_id: String::new(),
        }
    }
    // Never use a path from instances.json for copying, launching, or removal.
    pub fn dir(&self, root: &Path) -> PathBuf {
        root.join("instances").join(&self.id)
    }
    pub fn payload(&self, root: &Path) -> PathBuf {
        root.join("clients").join(&self.id)
    }

    pub fn package_state(&self, local: &Path) -> Option<PathBuf> {
        let family = &self.package_family_name;
        let (package, publisher) = family.split_once('_')?;
        if self.kind != Kind::Uwp
            || !valid_id(&self.id)
            || !package.eq_ignore_ascii_case(&format!("Velyx.{}", self.id))
            || publisher.is_empty()
            || !publisher.bytes().all(|c| c.is_ascii_alphanumeric())
        {
            return None;
        }
        Some(local.join("Packages").join(family).join("LocalState"))
    }

    pub fn client(&self, root: &Path) -> PathBuf {
        if let Some(local) = std::env::var_os("LOCALAPPDATA")
            && let Some(state) = self.package_state(Path::new(&local))
        {
            return state.join("Velyx");
        }
        self.payload(root)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    version: u32,
    pub instances: Vec<Instance>,
    pub accounts: Vec<Account>,
    pub copy_files: bool,
    pub launch_timeout: u32,
    pub language: String,
    #[serde(default)]
    pub launcher_language: String,
    pub high_power: bool,
    #[serde(default)]
    pub advanced: bool,
    #[serde(default)]
    pub dark: bool,
    #[serde(default)]
    pub group: Vec<String>,
    #[serde(default)]
    pub session_instance: String,
    #[serde(default)]
    pub session_users: String,
    #[serde(default)]
    pub preferences: Option<crate::welcome::Preferences>,
    #[serde(default)]
    pub welcome_done: bool,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: 1,
            instances: vec![],
            accounts: vec![],
            copy_files: false,
            launch_timeout: 35,
            language: "en".into(),
            launcher_language: "en".into(),
            high_power: false,
            advanced: false,
            dark: false,
            group: Vec::new(),
            session_instance: String::new(),
            session_users: String::new(),
            preferences: None,
            welcome_done: false,
        }
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 44
        && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && !matches!(
            id.to_ascii_uppercase().as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

impl Library {
    pub fn open(root: &Path) -> Result<Self> {
        let path = root.join("launcher.json");
        let mut lib = if let Some(data) = read::<Self>(&path)? {
            ensure!(
                data.version == 1,
                t(
                    "Update Velyx to read this library format.",
                    "Format de bibliothèque inconnu. Mise à jour nécessaire."
                )
            );
            data
        } else {
            // Migration only reads the old stores. The first successful save is a
            // single atomic commit for both sides of the relationship.
            let mut data = Self {
                instances: read(&root.join("instances/instances.json"))?.unwrap_or_default(),
                accounts: read(&root.join("accounts/accounts.json"))?.unwrap_or_default(),
                ..Self::default()
            };
            for i in &data.instances {
                if !i.account_id.is_empty()
                    && data.account(&i.id).is_none()
                    && let Some(account) = data
                        .accounts
                        .iter_mut()
                        .find(|a| a.id == i.account_id && a.instance_id.is_empty())
                {
                    account.instance_id.clone_from(&i.id);
                }
            }
            data
        };
        // Libraries from before the language switch keep the player's existing
        // preference. Changing the launcher later never mutates their profiles.
        if !matches!(lib.launcher_language.as_str(), "en" | "fr") {
            lib.launcher_language = if lib.language == "fr" { "fr" } else { "en" }.into();
        }
        let mut ids = HashSet::new();
        for i in &lib.instances {
            ensure!(
                valid_id(&i.id) && ids.insert(i.id.to_ascii_lowercase()),
                crate::trf!(
                    "Invalid or duplicate instance ID in the library ({})",
                    "Identifiant d’instance incorrect ou en double dans la bibliothèque ({})",
                    i.id
                )
            );
        }
        let mut bound = HashSet::new();
        let mut accounts = HashSet::new();
        for a in &mut lib.accounts {
            ensure!(
                !a.id.is_empty() && accounts.insert(a.id.clone()),
                t(
                    "Missing or duplicate account ID.",
                    "Identifiant de compte vide ou en double."
                )
            );
            if !lib.instances.iter().any(|i| i.id == a.instance_id)
                || !bound.insert(a.instance_id.clone())
            {
                a.instance_id.clear();
            }
        }
        lib.launch_timeout = lib.launch_timeout.clamp(10, 120);
        Ok(lib)
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        write(
            &root.join("launcher.json"),
            &serde_json::to_vec_pretty(self)?,
        )
    }

    pub fn suggested_name(&self, account: &str) -> String {
        let taken: HashSet<_> = self
            .instances
            .iter()
            .map(|i| i.name.to_lowercase())
            .collect();
        if let Some(a) = self
            .accounts
            .iter()
            .find(|a| a.id == account && !account.is_empty())
        {
            let name = a.label.trim();
            if !name.is_empty() && !taken.contains(&name.to_lowercase()) {
                return name.into();
            }
        }
        let mut n = 1;
        loop {
            let name = if n == 1 {
                t("My game", "Ma partie").to_string()
            } else {
                crate::trf!("My game {n}", "Ma partie {n}")
            };
            if !taken.contains(&name.to_lowercase()) {
                return name;
            }
            n += 1;
        }
    }

    pub fn next_id(&self, root: &Path, name: &str) -> String {
        let mut slug = String::new();
        for c in name.chars() {
            if c.is_ascii_alphanumeric() {
                slug.push(c.to_ascii_lowercase());
            } else if !slug.is_empty() && !slug.ends_with('-') {
                slug.push('-');
            }
            if slug.len() >= 32 {
                break;
            }
        }
        let base = slug.trim_end_matches('-');
        let base = if valid_id(base) { base } else { "instance" };
        let mut id = base.to_owned();
        let mut n = 1;
        while self
            .instances
            .iter()
            .any(|i| i.id.eq_ignore_ascii_case(&id))
            || root.join("instances").join(&id).exists()
            || root.join("clients").join(&id).exists()
        {
            n += 1;
            id = format!("{base}-{n}");
        }
        id
    }

    /// Keep a shortcut by ID, even if an instance is renamed. Never start a
    /// missing, archived, already running or duplicated member.
    pub fn group_targets(&self, ready: &[String]) -> Vec<String> {
        let saved: HashSet<_> = self.group.iter().collect();
        ready
            .iter()
            .filter(|id| saved.contains(id))
            .cloned()
            .collect()
    }

    pub fn account(&self, instance: &str) -> Option<&Account> {
        self.accounts
            .iter()
            .find(|a| a.instance_id == instance && !instance.is_empty())
    }

    pub fn bind(&mut self, instance: &str, account: &str) -> Result<()> {
        ensure!(
            self.instances.iter().any(|i| i.id == instance),
            t("Unknown instance", "Instance inconnue")
        );
        if !account.is_empty() && !self.accounts.iter().any(|a| a.id == account) {
            bail!(t("Unknown account", "Compte inconnu"))
        }
        for a in &mut self.accounts {
            if a.id == account {
                a.instance_id = instance.to_owned();
            } else if a.instance_id == instance {
                a.instance_id.clear();
            }
        }
        Ok(())
    }

    pub fn add_account(&mut self, label: &str) -> Result<String> {
        let label = label.trim();
        ensure!(
            !label.is_empty(),
            t("Enter an account name.", "Saisis un nom de compte.")
        );
        ensure!(
            !self
                .accounts
                .iter()
                .any(|a| a.label.to_lowercase() == label.to_lowercase()),
            t(
                "That account name is already in use.",
                "Nom de compte déjà utilisé."
            )
        );
        let time = now();
        let mut n = 0;
        while self
            .accounts
            .iter()
            .any(|a| a.id == format!("{time:x}-{n}"))
        {
            n += 1;
        }
        let id = format!("{time:x}-{n}");
        self.accounts.push(Account {
            id: id.clone(),
            label: label.into(),
            color: "#57E7AE".into(),
            ..Default::default()
        });
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggested_names_use_the_account_and_avoid_archived_names() {
        let mut lib = Library::default();
        let id = lib.add_account("Créatif").unwrap();
        assert_eq!(lib.suggested_name(&id), "Créatif");
        assert_eq!(lib.suggested_name(""), "Ma partie");
        for name in ["créatif", "MA PARTIE", "ma partie 2"] {
            let mut i = Instance::new(name.into(), name.into(), String::new(), Kind::Gdk);
            i.archived = true;
            lib.instances.push(i);
        }
        assert_eq!(lib.suggested_name(&id), "Ma partie 3");
    }

    #[test]
    fn language_migration_preserves_profiles_and_independent_choices() -> Result<()> {
        let root = tempfile::tempdir()?;
        let fresh = Library::open(root.path())?;
        assert_eq!(fresh.launcher_language, "en");
        let mut old = serde_json::to_value(fresh)?;
        old.as_object_mut().unwrap().remove("launcherLanguage");
        old["language"] = "fr".into();
        write(
            &root.path().join("launcher.json"),
            &serde_json::to_vec(&old)?,
        )?;
        let mut migrated = Library::open(root.path())?;
        assert_eq!(migrated.launcher_language, "fr");
        migrated.launcher_language = "en".into();
        migrated.save(root.path())?;
        let saved = Library::open(root.path())?;
        assert_eq!(saved.launcher_language, "en");
        assert_eq!(saved.language, "fr");
        Ok(())
    }

    #[test]
    fn old_libraries_start_simple_and_shortcuts_only_launch_ready_instances() {
        let dir = tempfile::tempdir().unwrap();
        let mut old = serde_json::to_value(Library::default()).unwrap();
        for field in ["advanced", "dark", "group"] {
            old.as_object_mut().unwrap().remove(field);
        }
        write(
            &dir.path().join("launcher.json"),
            &serde_json::to_vec(&old).unwrap(),
        )
        .unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        assert!(!lib.advanced && !lib.dark && lib.group.is_empty());
        lib.group = ["running", "ready", "ready", "archived"]
            .map(String::from)
            .to_vec();
        lib.advanced = true;
        lib.dark = true;
        lib.save(dir.path()).unwrap();
        let lib = Library::open(dir.path()).unwrap();
        assert!(lib.dark && lib.advanced);
        assert_eq!(
            lib.group_targets(&["ready".into(), "unrelated".into()]),
            ["ready"]
        );
    }

    #[test]
    fn legacy_store_migrates_without_overwriting_or_trusting_paths() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let old = root.join("instances/instances.json");
        let bytes=br#"[{"id":"a","name":"A","root":"/etc","accountId":"1","injectVelyx":false},{"id":"b","name":"B"}]"#;
        write(&old, bytes).unwrap();
        write(
            &root.join("accounts/accounts.json"),
            br#"[{"id":"1","label":"A"},{"id":"2","instanceId":"missing"}]"#,
        )
        .unwrap();
        let mut lib = Library::open(root).unwrap();
        assert_eq!(lib.instances[0].dir(root), root.join("instances/a"));
        assert!(!lib.instances[0].inject_velyx);
        assert_eq!(lib.account("a").unwrap().label, "A");
        lib.bind("b", "1").unwrap();
        lib.bind("b", "2").unwrap();
        assert!(lib.bind("b", "3").is_err());
        assert!(lib.account("a").is_none());
        lib.save(root).unwrap();
        assert_eq!(Library::open(root).unwrap().account("b").unwrap().id, "2");
        assert_eq!(fs::read(old).unwrap(), bytes);
        lib.bind("b", "").unwrap();
        assert!(lib.account("b").is_none());
    }
    #[test]
    fn rejects_damaged_stores_and_duplicate_launchers() {
        let dir = tempfile::tempdir().unwrap();
        let guard = lock(dir.path()).unwrap();
        assert!(lock(dir.path()).is_err());
        drop(guard);
        let path = dir.path().join("instances/instances.json");
        for doc in [
            r#"[{"id":"../x","name":"y"}]"#,
            r#"[{"id":"a","name":"A"},{"id":"A","name":"A2"}]"#,
            "[",
        ] {
            write(&path, doc.as_bytes()).unwrap();
            assert!(Library::open(dir.path()).is_err());
            assert!(!dir.path().join("launcher.json").exists());
        }
    }

    #[test]
    fn only_a_matching_uwp_identity_can_use_package_data() {
        let local = Path::new("local");
        let mut i = Instance::new("one".into(), "One".into(), "1".into(), Kind::Uwp);
        for family in [
            "Velyx.two_vendor",
            "Velyx.one_../other",
            "Velyx.one_",
            "Other.one_a",
        ] {
            i.package_family_name = family.into();
            assert!(i.package_state(local).is_none());
        }
        i.package_family_name = "Velyx.one_vendor".into();
        assert_eq!(
            i.package_state(local).unwrap(),
            local.join("Packages/Velyx.one_vendor/LocalState")
        );
        i.kind = Kind::Gdk;
        assert!(i.package_state(local).is_none());
    }

    #[test]
    fn slugs_keep_package_and_path_constraints() {
        let lib = Library::default();
        let dir = tempfile::tempdir().unwrap();
        for s in [
            "…",
            "..",
            "../../etc",
            "COM1",
            "a/b",
            "nul",
            &"hello".repeat(90),
        ] {
            assert!(valid_id(&lib.next_id(dir.path(), s)));
        }
        fs::create_dir_all(dir.path().join("instances/test")).unwrap();
        assert_eq!(lib.next_id(dir.path(), "Test"), "test-2");
    }
}
