//! What the injector remembers, and what it borrows from the launcher.
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, path::PathBuf};

const FILE: &str = "injector.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Only a DLL chosen by hand. The one beside the injector is found again each
    /// time, so moving both files elsewhere keeps working.
    pub dll: Option<PathBuf>,
    pub auto: bool,
    pub dark: Option<bool>,
    pub english: Option<bool>,
}

fn json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

impl Settings {
    pub fn load(root: &Path) -> Self {
        let mut settings: Self = json(&root.join(FILE))
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default();
        // The launcher's look, unless another one was chosen here.
        if let Some(launcher) = json(&root.join("launcher.json")) {
            settings.dark = settings.dark.or(launcher["dark"].as_bool());
            settings.english = settings.english.or(launcher["launcherLanguage"]
                .as_str()
                .map(|code| code == "en"));
        }
        settings.dll = settings.dll.filter(|dll| dll.is_file());
        settings
    }

    pub fn save(&self, root: &Path) -> std::io::Result<()> {
        fs::create_dir_all(root)?;
        fs::write(root.join(FILE), serde_json::to_vec_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("velyx-injector-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn follows_the_launcher_until_a_choice_is_made_here() {
        let dir = folder("look");
        fs::write(
            dir.join("launcher.json"),
            r#"{"dark":true,"launcherLanguage":"fr"}"#,
        )
        .unwrap();
        let mut settings = Settings::load(&dir);
        assert_eq!((settings.dark, settings.english), (Some(true), Some(false)));
        settings.dark = Some(false);
        settings.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir).dark, Some(false));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn forgets_a_dll_that_moved_and_survives_a_broken_file() {
        let dir = folder("dll");
        let settings = Settings {
            dll: Some(dir.join("gone.dll")),
            auto: true,
            ..Settings::default()
        };
        settings.save(&dir).unwrap();
        let loaded = Settings::load(&dir);
        assert!(loaded.auto && loaded.dll.is_none());
        fs::write(dir.join(FILE), b"{ not json").unwrap();
        assert_eq!(Settings::load(&dir), Settings::default());
        fs::remove_dir_all(dir).unwrap();
    }
}
