#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod catalog;
mod downloads;
mod editor;
mod engine;
mod fetch;
mod files;
mod gdk;
mod glsl;
mod i18n;
#[cfg(windows)]
mod identity;
mod java;
mod model;
mod options;
mod patcher;
mod ping;
mod platform;
mod quick;
mod servers;
mod sessions;
mod shaders;
mod stats;
mod store;
mod style;
mod tuning;
mod welcome;
mod when;
mod worlds;

#[cfg(not(windows))]
use anyhow::Context;
use anyhow::Result;
use eframe::egui;
#[cfg(not(windows))]
use std::path::PathBuf;

fn launch() -> Result<()> {
    #[cfg(windows)]
    let root = identity::roaming()?.join("Velyx");
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--velyx-session")) {
        let args = std::env::args_os()
            .skip(2)
            .map(|s| s.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        return sessions::receive(&root, &args);
    }
    #[cfg(not(windows))]
    let root = PathBuf::from(
        std::env::var_os("VELYX_HOME").context("Set VELYX_HOME to a test directory on Linux.")?,
    );
    let _guard = model::lock(&root)?;
    let mut lib = model::Library::open(&root)?;
    i18n::set_english(lib.launcher_language == "en");
    for i in &mut lib.instances {
        if let Ok(source) = files::inspect(&i.dir(&root)) {
            i.kind = source.kind;
            i.game_version = source.version;
        }
    }

    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon_window.png"))?;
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
