use crate::{
    game::{self, Game, Outcome},
    i18n::{self, t},
    platform,
    settings::Settings,
    style,
};
use eframe::egui::{self, *};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

pub const SIZE: [f32; 2] = [460., 616.];

/// The game needs a moment between its process appearing and its window drawing.
const SETTLE: Duration = Duration::from_secs(2);

enum Notice {
    Good(String),
    Bad(String, String),
}

pub struct Window {
    root: PathBuf,
    settings: Settings,
    dark: bool,
    logo: TextureHandle,
    scene: TextureHandle,

    /// The DLL the watcher looks for inside each game. Shared with its thread.
    watched: Arc<Mutex<Option<PathBuf>>>,
    seen: mpsc::Receiver<Vec<Game>>,
    games: Vec<Game>,
    /// When each game was first seen, for the automatic mode.
    since: Vec<(u32, Instant)>,
    chosen: Option<u32>,
    /// Games the automatic mode has already dealt with, whatever came of it.
    handled: Vec<u32>,

    working: Option<mpsc::Receiver<(Outcome, String)>>,
    notice: Option<Notice>,
}

impl Window {
    pub fn new(ctx: &Context, root: PathBuf, settings: Settings) -> Self {
        let dark = settings
            .dark
            .unwrap_or_else(|| ctx.system_theme() != Some(Theme::Light));
        style::configure(ctx, dark);
        let watched = Arc::new(Mutex::new(None));
        let (tx, seen) = mpsc::channel();
        {
            let (watched, ctx) = (watched.clone(), ctx.clone());
            std::thread::spawn(move || {
                let mut last = None;
                loop {
                    let dll: Option<PathBuf> = watched.lock().unwrap().clone();
                    let games = game::find(&dll.unwrap_or_else(|| "Velyx.dll".into()));
                    if last.as_ref() != Some(&games) {
                        last = Some(games.clone());
                        if tx.send(games).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                    std::thread::sleep(Duration::from_millis(600));
                }
            });
        }
        let window = Self {
            logo: style::texture(ctx),
            scene: style::panorama(ctx, dark),
            root,
            settings,
            dark,
            watched,
            seen,
            games: Vec::new(),
            since: Vec::new(),
            chosen: None,
            handled: Vec::new(),
            working: None,
            notice: None,
        };
        window.watch();
        window
    }

    fn dll(&self) -> Option<PathBuf> {
        self.settings.dll.clone().or_else(platform::beside)
    }

    fn watch(&self) {
        *self.watched.lock().unwrap() = self.dll();
    }

    fn save(&mut self) {
        if let Err(error) = self.settings.save(&self.root) {
            self.notice = Some(Notice::Bad(
                t(
                    "This choice could not be saved.",
                    "Ce choix n’a pas pu être enregistré.",
                )
                .into(),
                error.to_string(),
            ));
        }
    }

    fn choose(&mut self, dll: PathBuf) {
        // The one beside the injector stays implicit: both can then move together.
        self.settings.dll = (platform::beside().as_ref() != Some(&dll)).then_some(dll);
        self.notice = None;
        self.handled.clear();
        self.watch();
        self.save();
    }

    fn target(&self) -> Option<Game> {
        self.chosen
            .and_then(|pid| self.games.iter().find(|g| g.pid == pid))
            .or_else(|| self.games.iter().find(|g| !g.loaded))
            .or(self.games.first())
            .copied()
    }

    fn inject(&mut self, ctx: &Context, pid: u32) {
        let Some(dll) = self.dll() else { return };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.working = Some(rx);
        self.notice = None;
        self.handled.push(pid);
        std::thread::spawn(move || {
            let _ = tx.send(game::inject(pid, &dll));
            ctx.request_repaint();
        });
    }

    fn receive(&mut self, ctx: &Context) {
        while let Ok(games) = self.seen.try_recv() {
            let now = Instant::now();
            self.since
                .retain(|(pid, _)| games.iter().any(|g| g.pid == *pid));
            self.handled
                .retain(|pid| games.iter().any(|g| g.pid == *pid));
            for game in &games {
                if !self.since.iter().any(|(pid, _)| *pid == game.pid) {
                    self.since.push((game.pid, now));
                }
            }
            if self.games.len() > games.len() {
                self.notice = None;
            }
            self.games = games;
        }
        if let Some((outcome, detail)) = self.working.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.working = None;
            self.notice = Some(if outcome.success() {
                Notice::Good(outcome.message().into())
            } else {
                Notice::Bad(outcome.message().into(), detail)
            });
        }
        if self.settings.auto && self.working.is_none() && self.dll().is_some() {
            let next = self.since.iter().find(|(pid, _)| {
                !self.handled.contains(pid) && self.games.iter().any(|g| g.pid == *pid && !g.loaded)
            });
            if let Some(&(pid, since)) = next {
                match SETTLE.checked_sub(since.elapsed()) {
                    Some(left) if !left.is_zero() => ctx.request_repaint_after(left),
                    _ => self.inject(ctx, pid),
                }
            }
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 118.), Sense::hover());
        // The same landscape as the launcher, cropped to this narrower strip.
        let visible = rect.width() / rect.height() / (240. / 44.);
        Image::from_texture(&self.scene)
            .uv(Rect::from_min_max(pos2(1. - visible, 0.), pos2(1., 1.)))
            .corner_radius(16)
            .paint_at(ui, rect);
        let c = style::colors(ui);
        let plate = Rect::from_min_size(rect.min + vec2(16., 30.), vec2(192., 58.));
        ui.painter()
            .rect_filled(plate, 14, c.panel.gamma_multiply(0.94));
        ui.painter().image(
            self.logo.id(),
            Rect::from_center_size(plate.left_center() + vec2(32., 0.), vec2(36., 36.)),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            c.accent,
        );
        ui.painter().text(
            plate.min + vec2(60., 9.),
            Align2::LEFT_TOP,
            "Velyx",
            FontId::proportional(20.),
            c.text,
        );
        ui.painter().text(
            plate.min + vec2(60., 34.),
            Align2::LEFT_TOP,
            t("Injector", "Injecteur"),
            FontId::proportional(13.),
            c.muted,
        );
    }

    fn game_card(&mut self, ui: &mut Ui) {
        let c = style::colors(ui);
        style::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let many = self.games.len() > 1;
            ui.horizontal(|ui| {
                style::status_dot(
                    ui,
                    if self.games.is_empty() {
                        c.muted
                    } else {
                        c.accent
                    },
                );
                ui.label(
                    RichText::new(match self.games.len() {
                        0 => t("Minecraft is not open", "Minecraft n’est pas ouvert").to_owned(),
                        1 => t("Minecraft is open", "Minecraft est ouvert").to_owned(),
                        n => crate::trf!("{n} games are open", "{n} jeux sont ouverts"),
                    })
                    .size(16.),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.games.is_empty()
                        && ui.button(t("Open Minecraft", "Ouvrir Minecraft")).clicked()
                        && !platform::open_game()
                    {
                        self.notice = Some(Notice::Bad(
                            t(
                                "Windows could not open Minecraft. Start it as usual.",
                                "Windows n’a pas pu ouvrir Minecraft. Lance-le comme d’habitude.",
                            )
                            .into(),
                            String::new(),
                        ));
                    }
                });
            });
            if many {
                let target = self.target().map(|g| g.pid);
                ScrollArea::vertical().max_height(68.).show(ui, |ui| {
                    for (index, game) in self.games.iter().enumerate() {
                        let mut label =
                            crate::trf!("Game {} ({})", "Jeu {} ({})", index + 1, game.pid);
                        if game.loaded {
                            label += t(" · Velyx is in", " · Velyx y est");
                        }
                        if ui
                            .selectable_label(target == Some(game.pid), label)
                            .clicked()
                        {
                            self.chosen = Some(game.pid);
                        }
                    }
                });
            } else {
                ui.label(style::dim(
                    ui,
                    match self.games.first() {
                        None => t(
                            "It will show up here as soon as it starts.",
                            "Il apparaîtra ici dès qu’il démarre.",
                        ),
                        Some(game) if game.loaded => t(
                            "Velyx is inside. Press Insert to open its menu.",
                            "Velyx est dedans. Appuie sur Inser pour ouvrir le menu.",
                        ),
                        Some(_) => t("Ready to receive Velyx.", "Prêt à recevoir Velyx."),
                    },
                ));
            }
        });
    }

    fn dll_card(&mut self, ui: &mut Ui) {
        let dll = self.dll();
        let c = style::colors(ui);
        style::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                style::status_dot(ui, if dll.is_some() { c.accent } else { c.warn });
                let name = dll.as_ref().and_then(|p| p.file_name()).map_or_else(
                    || t("Velyx.dll not found", "Velyx.dll introuvable").to_owned(),
                    |name| name.to_string_lossy().into_owned(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if dll.is_some() {
                        t("Change…", "Changer…")
                    } else {
                        t("Choose…", "Choisir…")
                    };
                    if ui.button(label).clicked() {
                        match platform::choose_dll() {
                            Ok(Some(path)) => self.choose(path),
                            Ok(None) => {}
                            Err(error) => {
                                self.notice = Some(Notice::Bad(error.to_string(), String::new()));
                            }
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(Label::new(RichText::new(name).size(16.)).truncate());
                    });
                });
            });
            let place = match &dll {
                Some(path) if self.settings.dll.is_some() => path.display().to_string(),
                Some(_) => t(
                    "Found beside the injector.",
                    "Trouvée à côté de l’injecteur.",
                )
                .into(),
                None => t(
                    "Put it beside the injector, or drop it here.",
                    "Mets-la à côté de l’injecteur, ou dépose-la ici.",
                )
                .to_owned(),
            };
            ui.add(Label::new(style::dim(ui, place)).truncate());
        });
    }

    fn footer(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let mut dark = self.dark;
            if style::toggle(ui, &mut dark, t("Dark mode", "Mode sombre")).clicked() {
                self.dark = dark;
                self.settings.dark = Some(dark);
                style::set_theme(ui.ctx(), dark);
                self.scene = style::panorama(ui.ctx(), dark);
                self.save();
            }
            ui.label(style::dim(ui, t("Dark mode", "Mode sombre")));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut english = i18n::english();
                for (value, label) in [(true, "English"), (false, "Français")] {
                    if ui.selectable_value(&mut english, value, label).changed() {
                        i18n::set_english(english);
                        self.settings.english = Some(english);
                        self.notice = None;
                        self.save();
                    }
                }
            });
        });
    }

    fn action(&mut self, ui: &mut Ui) {
        let c = style::colors(ui);
        let target = self.target();
        let working = self.working.is_some();
        let ready = target.is_some_and(|game| !game.loaded) && self.dll().is_some() && !working;
        let label = if working {
            t("Injecting…", "Injection…")
        } else if target.is_some_and(|game| game.loaded) {
            t("Velyx is in the game", "Velyx est dans le jeu")
        } else {
            t("Inject", "Injecter")
        };
        let button = Button::new(RichText::new(label).size(17.).color(if ready {
            c.on_accent
        } else {
            c.muted
        }))
        .corner_radius(12)
        .stroke(Stroke::NONE)
        .fill(if ready { c.accent } else { c.line });
        let response = ui.add_enabled_ui(ready, |ui| {
            ui.add_sized(vec2(ui.available_width(), 48.), button)
                .on_hover_cursor(CursorIcon::PointingHand)
        });
        if response.inner.clicked()
            && let Some(game) = target
        {
            self.inject(ui.ctx(), game.pid);
        }

        ui.add_space(2.);
        match &self.notice {
            Some(Notice::Good(text)) => {
                ui.label(RichText::new(text).color(c.accent));
            }
            Some(Notice::Bad(text, detail)) => {
                let label = ui.label(RichText::new(text).color(c.warn));
                if !detail.is_empty() {
                    label.on_hover_text(detail);
                }
            }
            None => {}
        }
    }
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.receive(ctx);
        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .find(|path| {
                    path.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
                })
        });
        if let Some(path) = dropped {
            self.choose(path);
        }

        let frame = Frame::new()
            .fill(style::palette(self.dark).bg)
            .inner_margin(20);
        TopBottomPanel::bottom("footer")
            .frame(frame.inner_margin(Margin::symmetric(20, 14)))
            .show_separator_line(true)
            .show(ctx, |ui| self.footer(ui));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 12.;
            self.header(ui);
            self.game_card(ui);
            self.dll_card(ui);
            ui.horizontal(|ui| {
                let mut auto = self.settings.auto;
                let label = t(
                    "Inject as soon as Minecraft opens",
                    "Injecter dès que Minecraft s’ouvre",
                );
                if style::toggle(ui, &mut auto, label).clicked() {
                    self.settings.auto = auto;
                    self.save();
                }
                ui.label(label);
            });
            self.action(ui);
        });
    }
}
