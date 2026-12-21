#![cfg_attr(windows, windows_subsystem = "windows")]
//! Puts Velyx.dll into a running Minecraft Bedrock, and nothing else.
mod command;
mod game;
#[path = "../../launcher/src/i18n.rs"]
#[allow(dead_code)]
mod i18n;
mod platform;
mod settings;
#[path = "../../launcher/src/style.rs"]
#[allow(dead_code)]
mod style;
mod window;

use eframe::egui;

fn main() {
    let root = platform::root().unwrap_or_else(|| ".".into());
    let settings = settings::Settings::load(&root);
    i18n::set_english(settings.english.unwrap_or_else(|| !platform::french()));

    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if !arguments.is_empty() {
        std::process::exit(command::run(&arguments, &settings));
    }

    let icon = eframe::icon_data::from_png_bytes(include_bytes!(
        "../../../assets/icon_with_background.png"
    ));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(window::SIZE)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_drag_and_drop(true)
            .with_icon(icon.unwrap_or_default()),
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        "Velyx Injector",
        options,
        Box::new(move |cc| Ok(Box::new(window::Window::new(&cc.egui_ctx, root, settings)))),
    );
    if let Err(error) = result {
        platform::warn(&error.to_string());
    }
}
