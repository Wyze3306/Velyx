//! The versions of Minecraft that can be downloaded.
//!
//! The list comes from the community archive GdkLinks. It only names packages
//! on Microsoft's Xbox servers, and any other address in it is ignored.
use crate::i18n::t;
use crate::{fetch, files, model, when};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::cmp::Reverse;
use std::fs;
use std::path::{Path, PathBuf};

const SOURCE: &str =
    "https://raw.githubusercontent.com/MinecraftBedrockArchiver/GdkLinks/master/urls.json";
const HOST: &str = ".xboxlive.com";
const LIST_LIMIT: usize = 4 << 20;
/// Unpacking needs the package and the game side by side, then an instance
/// takes its own copy of the programs.
const MARGIN: u64 = 1 << 30;

/// The builds whose memory layout ships with this version of Velyx.
pub fn supported(version: &str) -> bool {
    matches!(
        version,
        "1.26.44.3" | "1.26.45.1" | "1.26.50.27" | "1.26.51.1"
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub number: String,
    pub preview: bool,
    mirrors: Vec<String>,
}

/// What is already on this computer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Absent,
    /// Bytes waiting for the rest of the package.
    Started(u64),
    Ready,
}

impl Version {
    pub fn name(&self) -> String {
        if self.preview {
            format!("{} Preview", self.number)
        } else {
            self.number.clone()
        }
    }

    // The number is checked when the list is read, so it is safe in a path.
    pub fn folder(&self, root: &Path) -> PathBuf {
        let suffix = if self.preview { "-preview" } else { "" };
        root.join("versions")
            .join(format!("{}{suffix}", self.number))
    }

    pub fn package(&self, root: &Path) -> PathBuf {
        let suffix = if self.preview { "-preview" } else { "" };
        packages(root).join(format!("{}{suffix}.msixvc", self.number))
    }

    pub fn state(&self, root: &Path) -> State {
        if files::inspect(&self.folder(root)).is_ok() {
            return State::Ready;
        }
        let package = self.package(root);
        package
            .metadata()
            .or_else(|_| fetch::partial(&package).metadata())
            .map_or(State::Absent, |m| State::Started(m.len()))
    }
}

fn packages(root: &Path) -> PathBuf {
    root.join("cache").join("packages")
}

fn list(root: &Path) -> PathBuf {
    root.join("cache").join("versions.json")
}

fn valid(number: &str) -> bool {
    number.len() <= 24
        && number.split('.').count() >= 3
        && number
            .split('.')
            .all(|part| part.parse::<u32>().is_ok_and(|n| n.to_string() == part))
}

fn order(v: &Version) -> (Reverse<Vec<u32>>, bool) {
    let parts = v.number.split('.').filter_map(|p| p.parse().ok()).collect();
    (Reverse(parts), v.preview)
}

fn parse(bytes: &[u8]) -> Result<Vec<Version>> {
    let data: Value = serde_json::from_slice(bytes).context(t(
        "The version list is unreadable.",
        "La liste des versions est illisible.",
    ))?;
    let mut versions = Vec::new();
    for (key, preview) in [("release", false), ("preview", true)] {
        for (number, mirrors) in data[key].as_object().into_iter().flatten() {
            let mirrors: Vec<_> = mirrors
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|url| fetch::host(url).is_some_and(|h| h.ends_with(HOST)))
                .map(str::to_owned)
                .collect();
            if valid(number) && !mirrors.is_empty() {
                versions.push(Version {
                    number: number.clone(),
                    preview,
                    mirrors,
                });
            }
        }
    }
    ensure!(
        !versions.is_empty(),
        t(
            "The version list is empty.",
            "La liste des versions est vide."
        )
    );
    versions.sort_by_cached_key(order);
    Ok(versions)
}

/// The list as it was last read, available without a connection.
pub fn cached(root: &Path) -> Vec<Version> {
    fs::read(list(root))
        .ok()
        .and_then(|bytes| parse(&bytes).ok())
        .unwrap_or_default()
}

pub fn refresh(root: &Path) -> Result<Vec<Version>> {
    let bytes = fetch::get(SOURCE, LIST_LIMIT)?;
    let versions = parse(&bytes)?;
    // An unwritable cache only costs another request next time.
    let _ = model::write(&list(root), &bytes);
    Ok(versions)
}

/// Bring the package of a version here. False when the player stopped it.
pub fn download(
    root: &Path,
    version: &Version,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<bool> {
    let target = version.package(root);
    files::managed(&root.join("cache"))?;
    files::managed(&packages(root))?;
    if target.is_file() {
        return Ok(true);
    }
    let mut problem = None;
    // The same file sits on two servers. One being down says nothing about
    // the other.
    for url in &version.mirrors {
        let mut missing = None;
        let mut first = true;
        let result = fetch::download(url, &target, |have, total| {
            if std::mem::take(&mut first) {
                missing = room(root, have, total);
            }
            missing.is_none() && progress(have, total)
        });
        if let Some(missing) = missing {
            bail!(crate::trf!(
                "Not enough disk space. Free {} and try again.",
                "Espace disque insuffisant. Libère {} et réessaie.",
                when::size(missing)
            ));
        }
        match result {
            Ok(complete) => return Ok(complete),
            Err(e) => problem = Some(e),
        }
    }
    Err(problem
        .unwrap_or_else(|| anyhow::anyhow!("GdkLinks"))
        .context(crate::trf!(
            "Minecraft {} could not be downloaded",
            "Téléchargement de Minecraft {} impossible",
            version.name()
        )))
}

/// The bytes missing on the disk for the rest of the download and the game.
fn room(root: &Path, have: u64, total: u64) -> Option<u64> {
    let needed = total.saturating_sub(have) + total + MARGIN;
    let free = crate::platform::free_space(root)?;
    needed.checked_sub(free).filter(|n| *n > 0)
}

/// Remove a downloaded version. Instances have their own files and stay.
pub fn remove(root: &Path, version: &Version) -> Result<()> {
    let folder = version.folder(root);
    files::managed(&folder)?;
    let package = version.package(root);
    for file in [fetch::partial(&package), package] {
        if file.is_file() {
            fs::remove_file(file)?;
        }
    }
    if folder.is_dir() {
        // Out of the list first: a folder removed halfway must not look usable.
        let doomed = root.join("cache").join("removed");
        files::managed(&doomed)?;
        if doomed.is_dir() {
            fs::remove_dir_all(&doomed)?;
        }
        fs::create_dir_all(root.join("cache"))?;
        fs::rename(&folder, &doomed)?;
        fs::remove_dir_all(doomed)?;
    }
    Ok(())
}

#[cfg(test)]
pub fn sample(number: &str, preview: bool) -> Version {
    Version {
        number: number.into(),
        preview,
        mirrors: vec!["http://assets1.xboxlive.com/game.msixvc".into()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_versions_come_first_and_numbers_are_compared_as_numbers() {
        let text = br#"{"release":{
            "1.21.120.4":["http://assets1.xboxlive.com/a","http://assets2.xboxlive.com/a"],
            "1.26.9.1":["http://assets1.xboxlive.com/b"],
            "1.26.44.3":["http://assets1.xboxlive.com/c"]},
            "preview":{"1.26.44.3":["http://assets1.xboxlive.com/d"]}}"#;
        let list = parse(text).unwrap();
        let names: Vec<_> = list.iter().map(Version::name).collect();
        assert_eq!(
            names,
            ["1.26.44.3", "1.26.44.3 Preview", "1.26.9.1", "1.21.120.4"]
        );
        assert_eq!(list[3].mirrors.len(), 2);
    }

    #[test]
    fn a_list_cannot_choose_the_server_or_the_folder() {
        for (number, url) in [
            ("1.26.51.1", "http://example.com/a"),
            ("1.26.51.1", "http://xboxlive.com.example.com/a"),
            ("1.26.51.1", "http://assets1.xboxlive.com@example.com/a"),
            ("1.26.51.1", "file:///c:/a"),
            ("../../1.26.51", "http://assets1.xboxlive.com/a"),
            ("1.26.+51", "http://assets1.xboxlive.com/a"),
            ("1.26", "http://assets1.xboxlive.com/a"),
            ("", "http://assets1.xboxlive.com/a"),
        ] {
            let text = serde_json::json!({ "release": { number: [url] } }).to_string();
            assert!(parse(text.as_bytes()).is_err(), "{number} {url}");
        }
        assert!(parse(b"<html>").is_err());
        assert!(parse(b"[]").is_err());
    }

    #[test]
    fn states_follow_the_files_and_removal_leaves_other_versions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (a, b) = (sample("1.26.51.1", false), sample("1.26.51.1", true));
        assert_eq!(a.state(root), State::Absent);
        fs::create_dir_all(packages(root)).unwrap();
        fs::write(fetch::partial(&a.package(root)), "1234").unwrap();
        assert_eq!(a.state(root), State::Started(4));
        for v in [&a, &b] {
            fs::create_dir_all(v.folder(root)).unwrap();
            fs::write(v.folder(root).join(files::GAME), "MZ").unwrap();
            fs::write(
                v.folder(root).join("MicrosoftGame.Config"),
                r#"<Game><Identity Version="1"/></Game>"#,
            )
            .unwrap();
        }
        assert_eq!(a.state(root), State::Ready);
        remove(root, &a).unwrap();
        assert_eq!(a.state(root), State::Absent);
        assert_eq!(b.state(root), State::Ready);
        assert_eq!(fs::read_dir(root.join("versions")).unwrap().count(), 1);
        remove(root, &a).unwrap();
    }

    /// Set `VELYX_TEST_ONLINE` to read the real list, then the first megabyte
    /// of a package in two goes.
    #[test]
    #[cfg(windows)]
    #[ignore = "requires VELYX_TEST_ONLINE"]
    fn the_real_servers_answer_and_continue() {
        if std::env::var_os("VELYX_TEST_ONLINE").is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let list = refresh(dir.path()).unwrap();
        assert_eq!(cached(dir.path()), list);
        assert!(
            ["1.26.44.3", "1.26.51.1"]
                .iter()
                .all(|n| { list.iter().any(|v| v.number == *n && supported(&v.number)) })
        );
        let newest = &list[0];
        for goal in [500_000, 1_000_000] {
            let mut first = None;
            let done = download(dir.path(), newest, &mut |have, total| {
                first.get_or_insert(have);
                assert!(total > 1 << 30);
                have < goal
            });
            assert!(!done.unwrap());
            assert_eq!(first.unwrap() > 0, goal > 500_000);
            let State::Started(size) = newest.state(dir.path()) else {
                panic!("nothing was kept");
            };
            assert!(size >= goal);
        }
    }

    #[test]
    fn a_damaged_cache_is_the_same_as_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(cached(dir.path()).is_empty());
        model::write(&list(dir.path()), b"{").unwrap();
        assert!(cached(dir.path()).is_empty());
        model::write(
            &list(dir.path()),
            br#"{"release":{"1.26.51.1":["http://assets1.xboxlive.com/a"]}}"#,
        )
        .unwrap();
        assert_eq!(cached(dir.path()).len(), 1);
    }
}
