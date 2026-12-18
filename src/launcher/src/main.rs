#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod editor;
mod engine;
mod files;
mod model;
mod options;
mod patcher;
mod platform;
mod style;
mod tuning;

use anyhow::{Context, Result};
use eframe::egui;
use std::path::PathBuf;

fn launch() -> Result<()> {
    #[cfg(windows)]
    let root =
        PathBuf::from(std::env::var_os("APPDATA").context("APPDATA introuvable")?).join("Velyx");
    #[cfg(not(windows))]
    let root = PathBuf::from(
        std::env::var_os("VELYX_HOME")
            .context("Sous Linux, indique un dossier de test avec VELYX_HOME.")?,
    );
    let _guard = model::lock(&root)?;
    let mut lib = model::Library::open(&root)?;
    for i in &mut lib.instances {
        if let Ok(source) = files::inspect(&i.dir(&root)) {
            i.kind = source.kind;
            i.game_version = source.version;
        }
    }

    let icon = eframe::icon_data::from_png_bytes(include_bytes!(
        "../../../assets/icon_with_background.png"
    ))?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1130., 735.])
            .with_min_inner_size([920., 600.])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "Velyx",
        options,
        Box::new(move |cc| Ok(Box::new(app::Launcher::new(&cc.egui_ctx, root, lib)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

fn main() {
    if let Err(e) = launch() {
        platform::warn(&format!("{e:#}"));
    }
}
