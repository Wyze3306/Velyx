//! Small launcher documents that must never keep Velyx from opening. A file
//! that cannot be read is set aside under a new name, never overwritten.
use crate::i18n::t;
use crate::model;
use anyhow::{Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The format written by this version. A later one is left untouched.
pub const VERSION: u32 = 1;

pub struct Document<T> {
    path: PathBuf,
    pub data: T,
    /// False when the file on disk could not be read or set aside.
    writable: bool,
    /// Explains once why the document starts empty.
    pub notice: Option<String>,
}

impl<T: Default + Serialize + DeserializeOwned> Document<T> {
    pub fn open(path: PathBuf) -> Self {
        let mut doc = Self {
            path,
            data: T::default(),
            writable: true,
            notice: None,
        };
        let bytes = match fs::read(&doc.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return doc,
            Err(e) => {
                doc.writable = false;
                doc.notice = Some(crate::trf!(
                    "Could not read {} ({e}).",
                    "Lecture impossible de {} ({e}).",
                    doc.path.display()
                ));
                return doc;
            }
        };
        let raw = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        let value = serde_json::from_slice::<Value>(raw).ok();
        if value
            .as_ref()
            .and_then(|v| v["version"].as_u64())
            .is_some_and(|v| v > VERSION.into())
        {
            doc.writable = false;
            doc.notice = Some(crate::trf!(
                "{} was written by a newer version of Velyx. Update Velyx to use it.",
                "{} vient d’une version plus récente de Velyx. Mets Velyx à jour pour l’utiliser.",
                file_name(&doc.path)
            ));
            return doc;
        }
        match value.and_then(|v| serde_json::from_value(v).ok()) {
            Some(data) => doc.data = data,
            None => match set_aside(&doc.path) {
                Some(copy) => {
                    doc.notice = Some(crate::trf!(
                        "{} was damaged. Velyx kept it as {} and started a new one.",
                        "{} était endommagé. Velyx l’a conservé sous le nom {} et repart à zéro.",
                        file_name(&doc.path),
                        file_name(&copy)
                    ));
                }
                None => {
                    doc.writable = false;
                    doc.notice = Some(crate::trf!(
                        "{} is damaged and could not be set aside. Move this file, then restart Velyx.",
                        "{} est endommagé et n’a pas pu être mis de côté. Déplace ce fichier, puis relance Velyx.",
                        doc.path.display()
                    ));
                }
            },
        }
        doc
    }

    /// Apply an edit only once it has reached the disk.
    pub fn commit(&mut self, edit: impl FnOnce(&mut T) -> Result<()>) -> Result<()>
    where
        T: Clone,
    {
        let mut next = self.data.clone();
        edit(&mut next)?;
        self.write(&next)?;
        self.data = next;
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.write(&self.data)
    }

    fn write(&self, data: &T) -> Result<()> {
        ensure!(
            self.writable,
            crate::trf!(
                "{} cannot be changed. Check this file, then restart Velyx.",
                "{} ne peut pas être modifié. Vérifie ce fichier, puis relance Velyx.",
                file_name(&self.path)
            )
        );
        let mut value = serde_json::to_value(data)?;
        value["version"] = VERSION.into();
        model::write(&self.path, &serde_json::to_vec_pretty(&value)?)
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| t("This file", "Ce fichier").into())
}

fn set_aside(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    (1..=99)
        .map(|n| path.with_file_name(format!("{stem}.damaged-{n}.json")))
        .find(|copy| !copy.exists())
        .filter(|copy| fs::rename(path, copy).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Default, Clone, Serialize, Deserialize, PartialEq, Debug)]
    #[serde(default)]
    struct Sample {
        items: Vec<String>,
    }

    #[test]
    fn damaged_files_are_kept_and_the_document_stays_usable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.json");
        for (n, bytes) in [&b"{"[..], b"[]\0", br#"{"items":3}"#].iter().enumerate() {
            fs::write(&path, bytes).unwrap();
            let mut doc = Document::<Sample>::open(path.clone());
            assert_eq!(doc.data, Sample::default());
            assert!(doc.notice.is_some());
            let copy = dir.path().join(format!("servers.damaged-{}.json", n + 1));
            assert_eq!(&fs::read(copy).unwrap(), bytes);
            doc.commit(|d| {
                d.items.push("a".into());
                Ok(())
            })
            .unwrap();
            let doc = Document::<Sample>::open(path.clone());
            assert!(doc.notice.is_none());
            assert_eq!(doc.data.items, ["a"]);
        }
    }

    #[test]
    fn newer_or_unreadable_files_are_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.json");
        let bytes = br#"{"version":2,"items":["a"]}"#;
        fs::write(&path, bytes).unwrap();
        let mut doc = Document::<Sample>::open(path.clone());
        assert!(doc.notice.is_some() && doc.data.items.is_empty());
        assert!(doc.commit(|_| Ok(())).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        // A folder in place of the file cannot be read either.
        let doc = Document::<Sample>::open(dir.path().to_path_buf());
        assert!(doc.save().is_err());
    }

    #[test]
    fn a_refused_edit_leaves_the_document_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::<Sample>::open(dir.path().join("a.json"));
        assert!(
            doc.commit(|d| {
                d.items.push("lost".into());
                anyhow::bail!("no")
            })
            .is_err()
        );
        assert!(doc.data.items.is_empty());
        assert!(!dir.path().join("a.json").exists());
    }
}
