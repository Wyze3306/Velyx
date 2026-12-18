//! Optional, shared Patcher preferences. Velyx only edits the JSON file.
use crate::{
    files, model, platform,
    style::{card, dim, primary},
};
use anyhow::{Context, Result, ensure};
use eframe::egui::{self, Ui};
use serde_json::{Value, json};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const BACKUP: &str = "patcherconf.before-velyx.json";
const GROUPS: [(&str, [(&str, &str); 5]); 2] = [
    (
        "Image et interface",
        [
            ("Fullbright", "Éclaircir les zones sombres"),
            ("DarkMode", "Barre de titre sombre"),
            ("ThirdPersonNametag", "Pseudo à la troisième personne"),
            ("CustomBlockShape", "Formes de blocs personnalisées"),
            ("GuiScale", "Taille de l’interface"),
        ],
    ),
    (
        "Caméra et actions",
        [
            ("MinimalViewBobbing", "Réduire le balancement"),
            ("NoHurtCam", "Caméra stable en cas de dégâts"),
            ("TeleportRotation", "Téléportation sans rotation lente"),
            ("ItemUseDelay", "Objet utilisable dès la fin du coup"),
            ("JumpDelay", "Délai entre les sauts"),
        ],
    ),
];

fn keys() -> impl Iterator<Item = &'static str> {
    GROUPS
        .iter()
        .flat_map(|(_, items)| items.iter().map(|(key, _)| *key))
}

// Patcher accepts absent fields and supplies defaults. Never coerce malformed
// values silently or replace the rest of a module when repairing a field.
fn problem(doc: &Value, key: &str) -> Option<(&'static str, Value)> {
    let row = doc.get(key)?;
    if !row.is_object() {
        return Some(("", json!({"enabled": false})));
    }
    if row.get("enabled").is_some_and(|v| !v.is_boolean()) {
        return Some(("enabled", json!(false)));
    }
    let v = row.get("value")?;
    match key {
        "GuiScale" if !v.as_f64().is_some_and(|n| (0.1..=4.).contains(&n)) => {
            Some(("value", json!(2.)))
        }
        "JumpDelay" if !v.as_u64().is_some_and(|n| n <= 10) => Some(("value", json!(0))),
        _ => None,
    }
}

fn repair(doc: &mut Value, key: &str, field: &str, default: Value) {
    if field.is_empty() {
        doc[key] = default;
    } else {
        doc[key][field] = default;
    }
}

fn bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    files::managed(path.parent().context("Dossier Patcher absent")?)?;
    match files::regular(path) {
        Ok(meta) => {
            ensure!(meta.is_file(), "Fichier attendu dans {}", path.display());
            ensure!(
                meta.len() <= 1_048_576,
                "Fichier Patcher trop volumineux (1 Mio maximum)."
            );
        }
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == ErrorKind::NotFound) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    }
    Ok(Some(fs::read(path)?))
}

fn decode(data: &[u8]) -> Result<Value> {
    let doc: Value = serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data))?;
    ensure!(doc.is_object(), "Un objet JSON est attendu à la racine.");
    Ok(doc)
}

pub struct Patcher {
    path: PathBuf,
    original: Option<Vec<u8>>,
    baseline: Value,
    doc: Value,
    has_backup: bool,
    preview: Option<Vec<u8>>,
}

impl Patcher {
    pub fn open(root: &Path) -> Result<Self> {
        Self::load(
            root.parent()
                .context("Dossier Velyx invalide")?
                .join("Minecraft Bedrock/mods/patcherconf.json"),
        )
    }

    fn load(path: PathBuf) -> Result<Self> {
        let original = bytes(&path)?;
        let doc = if let Some(data) = &original {
            decode(data)
                .with_context(|| format!("Fichier Patcher illisible ({})", path.display()))?
        } else {
            keys()
                .map(|k| (k.to_owned(), json!({"enabled": false})))
                .collect()
        };
        let has_backup = path.with_file_name(BACKUP).try_exists()?;
        Ok(Self {
            path,
            original,
            baseline: doc.clone(),
            doc,
            has_backup,
            preview: None,
        })
    }

    fn backup(&self) -> PathBuf {
        self.path.with_file_name(BACKUP)
    }

    pub fn dirty(&self) -> bool {
        self.doc != self.baseline
    }

    pub fn exists(&self) -> bool {
        self.original.is_some()
    }

    pub fn fullbright(&self) -> Result<bool> {
        self.doc["Fullbright"]["enabled"]
            .as_bool()
            .context("Fullbright absent ou invalide dans Patcher.")
    }

    pub fn minimal_bobbing(&self) -> bool {
        self.doc["MinimalViewBobbing"]["enabled"] == true
    }

    pub fn no_hurt_cam(&self) -> bool {
        self.doc["NoHurtCam"]["enabled"] == true
    }

    fn preview_backup(&mut self) -> Result<String> {
        let backup = bytes(&self.backup())?.context("Aucune sauvegarde disponible.")?;
        self.doc = decode(&backup).context("Sauvegarde Patcher illisible")?;
        self.preview = Some(backup);
        Ok("Sauvegarde chargée. Clique sur Enregistrer pour la restaurer.".into())
    }

    fn save(&mut self, running: bool) -> Result<String> {
        ensure!(
            !running,
            "Ferme Minecraft avant d’enregistrer les réglages de Patcher."
        );
        for key in keys() {
            ensure!(
                problem(&self.doc, key).is_none(),
                "Répare le champ invalide dans {key} avant d’enregistrer."
            );
        }
        // A straight restore preserves the original formatting and UTF-8 BOM.
        // A user can also edit the preview before deciding to save it.
        let output = if let Some(preview) = &self.preview {
            ensure!(
                bytes(&self.backup())?.as_ref() == Some(preview),
                "La sauvegarde a changé. Annule tes modifications puis restaure la nouvelle copie."
            );
            if decode(preview)? == self.doc {
                preview.clone()
            } else {
                serde_json::to_vec_pretty(&self.doc)?
            }
        } else {
            serde_json::to_vec_pretty(&self.doc)?
        };
        ensure!(
            output.len() <= 1_048_576,
            "Le fichier dépasserait 1 Mio. Allège la configuration avant de continuer."
        );
        ensure!(
            bytes(&self.path)? == self.original,
            "Patcher a changé sur le disque. Annule tes modifications puis clique sur Recharger."
        );
        if let Some(data) = &self.original {
            if !self.dirty() {
                return Ok("Aucune modification à enregistrer.".into());
            }
            let backup = self.backup();
            if backup.try_exists()? {
                ensure!(
                    files::regular(&backup)?.is_file(),
                    "Sauvegarde Patcher invalide."
                );
            }
            model::write(&backup, data)?;
            self.has_backup = true;
        }
        self.preview = None;
        model::write(&self.path, &output)?;
        self.original = Some(output);
        self.baseline.clone_from(&self.doc);
        Ok("Réglages Patcher enregistrés pour le prochain lancement.".into())
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Result<String>> {
        let mut result = None;
        ui.horizontal_wrapped(|ui| {
            ui.heading("Patcher");
            if self.dirty() {
                if ui.button("Annuler les changements").clicked() {
                    self.doc.clone_from(&self.baseline);
                    self.preview = None;
                    result = Some(Ok("Changements annulés.".into()));
                }
            } else {
                if ui.button("Recharger").clicked() {
                    result = Some(Self::load(self.path.clone()).map(|fresh| {
                        *self = fresh;
                        "Réglages rechargés.".into()
                    }));
                }
                if self.has_backup
                    && ui
                        .button("Restaurer")
                        .on_hover_text("Voir la copie précédente avant de confirmer")
                        .clicked()
                {
                    result = Some(self.preview_backup());
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let action = if self.exists() {
                    "Enregistrer"
                } else {
                    "Créer le fichier"
                };
                if primary(ui, action).clicked() {
                    result =
                        Some(platform::processes().and_then(|games| self.save(!games.is_empty())));
                }
            });
        });
        egui::ScrollArea::vertical().id_salt("patcher").show(ui, |ui| {
            ui.label(dim(ui, "Ces réglages sont communs aux instances de cet utilisateur Windows. Ils nécessitent une version compatible de Patcher, à installer séparément."));
            ui.add_space(6.);
            ui.columns(2, |cols| {
                for (col, (title, items)) in cols.iter_mut().zip(GROUPS) {
                    card(col).show(col, |ui| {
                        ui.set_width(ui.available_width());
                        ui.heading(title);
                        ui.separator();
                        for (key, label) in items {
                            ui.push_id(key, |ui| self.setting(ui, key, label));
                        }
                    });
                }
            });
            ui.add_space(6.);
            ui.label(dim(ui, if self.exists() {
                "Velyx garde une copie de la version précédente à chaque modification."
            } else {
                "Aucun fichier détecté. « Créer le fichier » enregistrera tes choix."
            }));
            ui.label(dim(ui, self.path.display().to_string()).monospace().small());
        });
        result
    }

    fn setting(&mut self, ui: &mut Ui, key: &str, label: &str) {
        if let Some((field, default)) = problem(&self.doc, key) {
            ui.strong(label);
            ui.horizontal_wrapped(|ui| {
                let name = if field.is_empty() { key } else { field };
                ui.label(format!("{name} invalide"));
                if ui
                    .button("Réparer")
                    .on_hover_text(format!("Réinitialiser à {default}"))
                    .clicked()
                {
                    repair(&mut self.doc, key, field, default);
                }
            });
            return;
        }
        let mut enabled = self.doc[key]["enabled"] == true;
        if ui
            .checkbox(&mut enabled, label)
            .on_hover_text(key)
            .changed()
        {
            self.doc[key]["enabled"] = json!(enabled);
        }
        match key {
            "GuiScale" => {
                let mut value = self.doc[key]["value"].as_f64().unwrap_or(2.);
                if ui
                    .add_enabled(enabled, egui::Slider::new(&mut value, 0.1..=4.).suffix("×"))
                    .changed()
                {
                    self.doc[key]["value"] = json!(value);
                }
            }
            "JumpDelay" => {
                let mut value = self.doc[key]["value"].as_u64().unwrap_or(0);
                if ui
                    .add_enabled(enabled, egui::Slider::new(&mut value, 0..=10))
                    .changed()
                {
                    self.doc[key]["value"] = json!(value);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_waits_for_explicit_save_and_checks_running_games() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("Velyx");
        let mut editor = Patcher::open(&root).unwrap();
        assert_eq!(
            editor.path,
            home.path().join("Minecraft Bedrock/mods/patcherconf.json")
        );
        assert!(!editor.path.exists());
        assert!(!editor.exists());
        assert!(!editor.dirty());
        assert_eq!(editor.doc.as_object().unwrap().len(), 10);
        assert!(keys().all(|key| editor.doc[key]["enabled"] == false));
        editor.doc["Fullbright"]["enabled"] = json!(true);
        editor.doc["NoHurtCam"]["enabled"] = json!(true);
        assert!(editor.save(true).is_err());
        assert!(!editor.path.exists());
        assert!(editor.dirty());
        editor.save(false).unwrap();
        assert!(!editor.dirty());
        assert!(!editor.backup().exists());
        let fresh = Patcher::open(&root).unwrap();
        assert!(fresh.exists());
        assert!(fresh.fullbright().unwrap());
        assert!(fresh.no_hurt_cam());
        assert!(!fresh.minimal_bobbing());
    }

    #[test]
    fn preserves_extensions_and_blocks_concurrent_edits_and_broken_documents() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("patcherconf.json");
        let raw = "\u{feff}{ \"Other\": 7, \"GuiScale\": {\"enabled\":true,\"value\":1.25,\"meta\":[1,2]} }";
        fs::write(&path, raw).unwrap();
        let mut editor = Patcher::load(path.clone()).unwrap();
        editor.doc["GuiScale"]["value"] = json!(4.);
        editor.save(false).unwrap();
        assert_eq!(fs::read_to_string(editor.backup()).unwrap(), raw);
        let saved = fs::read(&path).unwrap();
        let saved_doc = decode(&saved).unwrap();
        assert_eq!(saved_doc["Other"], 7);
        assert_eq!(saved_doc["GuiScale"]["meta"], json!([1, 2]));
        editor.preview_backup().unwrap();
        assert_eq!(fs::read(&path).unwrap(), saved);
        assert!(editor.dirty());
        editor.save(false).unwrap();
        assert_eq!(fs::read(editor.backup()).unwrap(), saved);
        assert_eq!(fs::read_to_string(&path).unwrap(), raw);
        for malformed in ["[]", "{"] {
            fs::write(&path, malformed).unwrap();
            editor.doc["DarkMode"]["enabled"] = json!(true);
            assert!(editor.save(false).is_err());
            assert!(Patcher::load(path.clone()).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), malformed);
            assert_eq!(fs::read(editor.backup()).unwrap(), saved);
        }
    }

    #[test]
    fn restore_never_overwrites_a_newer_backup() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("patcherconf.json");
        fs::write(&path, "{}").unwrap();
        let mut editor = Patcher::load(path.clone()).unwrap();
        fs::write(editor.backup(), r#"{"Fullbright":{"enabled":true}}"#).unwrap();
        editor.preview_backup().unwrap();
        let next = r#"{"DarkMode":{"enabled":true}}"#;
        fs::write(editor.backup(), next).unwrap();
        assert!(editor.save(false).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
        assert_eq!(fs::read_to_string(editor.backup()).unwrap(), next);
    }

    #[test]
    fn rejects_bad_fields_until_repaired_without_resetting_siblings() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("patcherconf.json");
        let raw = r#"{"GuiScale":{"enabled":"yes","value":4.1,"custom":true},"JumpDelay":{"value":0.5},"DarkMode":null}"#;
        fs::write(&path, raw).unwrap();
        let mut editor = Patcher::load(path.clone()).unwrap();
        for (key, expected) in [
            ("GuiScale", "enabled"),
            ("GuiScale", "value"),
            ("JumpDelay", "value"),
            ("DarkMode", ""),
        ] {
            assert!(editor.save(false).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), raw);
            let (field, default) = problem(&editor.doc, key).unwrap();
            assert_eq!(field, expected);
            repair(&mut editor.doc, key, field, default);
        }
        editor.save(false).unwrap();
        assert_eq!(
            editor.doc["GuiScale"],
            json!({"enabled":false,"value":2.,"custom":true})
        );
        assert_eq!(editor.doc["DarkMode"]["enabled"], false);
        assert_eq!(editor.doc["JumpDelay"]["value"], 0);
        assert_eq!(fs::read_to_string(editor.backup()).unwrap(), raw);
        for n in [json!(-1), json!(11), json!("4"), json!(null)] {
            editor.doc["JumpDelay"]["value"] = n;
            assert!(editor.save(false).is_err());
        }
        for n in [0.1, 4.] {
            editor.doc["GuiScale"]["value"] = json!(n);
            editor.doc["JumpDelay"]["value"] = json!(10);
            editor.save(false).unwrap();
        }
    }
}
