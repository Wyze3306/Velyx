//! Two local choices create an ordinary editable profile, never a global override.
use crate::{
    editor, files,
    i18n::t,
    model::{Instance, Library, write},
    style::*,
};
use anyhow::{Result, ensure};
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use velyx_client_core::STARTERS;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Play {
    #[default]
    Explore,
    Duel,
    Minimal,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Priority {
    #[default]
    Balanced,
    Several,
    Laptop,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Preferences {
    play: Play,
    priority: Priority,
}

impl Preferences {
    pub fn suggest(lib: &Library) -> Self {
        if let Some(p) = lib.preferences {
            return p;
        }
        let mut p = Self::default();
        if lib.group.len() >= 2 || !lib.session_users.is_empty() {
            p.priority = Priority::Several;
        }
        #[cfg(windows)]
        if p.priority == Priority::Balanced {
            use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
            let mut status = SYSTEM_POWER_STATUS::default();
            if unsafe { GetSystemPowerStatus(&mut status) } != 0
                && status.ACLineStatus == 0
                && status.BatteryFlag & 128 == 0
            {
                p.priority = Priority::Laptop;
            }
        }
        p
    }
    fn setup(self) -> usize {
        match self.priority {
            Priority::Balanced => 0,
            Priority::Several => 1,
            Priority::Laptop => 2,
        }
    }
    pub fn label(self) -> String {
        let mode = match self.play {
            Play::Explore => t("Adventure", "Aventure"),
            Play::Duel => "Duel",
            Play::Minimal => "Minimal",
        };
        let priority = match self.priority {
            Priority::Balanced => t("Smooth", "Fluidité"),
            Priority::Several => "Multi",
            Priority::Laptop => t("Eco", "Éco"),
        };
        format!("{mode} - {priority}")
    }
    fn document(self, name: &str) -> Result<Value> {
        let mut doc = json!({"formatVersion":1,"profile":{"name":name,"description":self.label(),"isDefault":false,"autoSwitch":false,"serverMatches":[]},"modules":{}});
        // Only borrow safe HUD layouts. Selecting Duel should never enable entity
        // overlays, network probes or automatic controls on a multiplayer server.
        let (source, modules): (&str, &[&str]) = match self.play {
            Play::Explore => (
                "Survival",
                &[
                    "notifications",
                    "fps",
                    "coordinates",
                    "direction",
                    "clock",
                    "waypoints",
                ],
            ),
            Play::Duel => (
                "PvP",
                &["notifications", "fps", "cps", "keystrokes", "crosshair"],
            ),
            Play::Minimal => ("Global", &["notifications", "fps"]),
        };
        for key in modules {
            let item = &STARTERS[source]["modules"][*key];
            ensure!(
                item.is_object(),
                crate::trf!(
                    "The preset is missing the {key} module.",
                    "Préréglage incomplet ({key})."
                )
            );
            doc["modules"][*key] = item.clone();
        }
        editor::apply_setup(&mut doc, self.setup())?;
        Ok(doc)
    }

    /// Existing profiles are user data. Reuse an exact match or create a sibling.
    pub fn install(self, root: &Path, i: &Instance) -> Result<String> {
        files::seed_client(root, i)?;
        let base = i.client(root).join("profiles");
        files::managed(&base)?;
        std::fs::create_dir_all(&base)?;
        let title = self.label();
        for n in 1..=999 {
            let name = if n == 1 {
                title.clone()
            } else {
                format!("{title} ({n})")
            };
            let target = base.join(&name);
            files::managed(&target)?;
            let doc = self.document(&name)?;
            if target.try_exists()? {
                if crate::model::read::<Value>(&target.join("profile.json"))
                    .ok()
                    .flatten()
                    .as_ref()
                    == Some(&doc)
                {
                    return Ok(name);
                }
                continue;
            }
            let stage = tempfile::tempdir_in(&base)?;
            write(
                &stage.path().join("profile.json"),
                &serde_json::to_vec_pretty(&doc)?,
            )?;
            std::fs::rename(stage.path(), target)?;
            return Ok(name);
        }
        anyhow::bail!(t(
            "Too many copies of this profile",
            "Trop de copies de ce profil"
        ))
    }
}

pub enum Action {
    Save,
    Skip,
}

pub fn show(
    ui: &mut Ui,
    scene: &TextureHandle,
    answers: &mut Preferences,
    first: bool,
) -> Option<Action> {
    let mut result = None;
    let c = colors(ui);
    let room = (ui.available_height() - 544.).max(0.);
    let gap = (9. + room * 0.07).min(19.);
    let card_height = (88. + room * 0.14).min(108.);
    ScrollArea::vertical().id_salt("welcome").show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(14., gap);
        if first {
            setup_progress(ui, 1);
        }
        horizon(
            ui,
            scene,
            if first {
                t("Welcome to Velyx", "Bienvenue sur Velyx")
            } else {
                t("Your game profile", "Ton profil de jeu")
            },
            t(
                "Pick a play style and a priority.",
                "Deux choix pour préparer ta partie.",
            ),
        );
        ui.add_space(1.);
        ui.heading(t(
            "How do you usually play?",
            "Comment joues-tu le plus souvent ?",
        ));
        let modes = [
            (
                Play::Explore,
                t("Adventure", "Aventure"),
                t(
                    "Coordinates, compass and waypoints",
                    "Coordonnées, boussole et repères",
                ),
            ),
            (
                Play::Duel,
                "Duel",
                t(
                    "Crosshair, clicks and keystrokes",
                    "Viseur, clics et touches",
                ),
            ),
            (
                Play::Minimal,
                "Minimal",
                t("Just the FPS counter", "Les FPS et rien de plus à l’écran"),
            ),
        ];
        choices(ui, &mut answers.play, modes, 0, card_height);
        ui.add_space(1.);
        ui.heading(t("What matters most to you?", "Quelle est ta priorité ?"));
        let priorities = [
            (
                Priority::Balanced,
                t("Smooth", "Fluidité"),
                t(
                    "120 FPS in game, 30 in the background",
                    "120 FPS en jeu, 30 en arrière-plan",
                ),
            ),
            (
                Priority::Several,
                t("Multi-window", "Plusieurs fenêtres"),
                t(
                    "90 FPS in game, 10 in the background",
                    "90 FPS en jeu, 10 en arrière-plan",
                ),
            ),
            (
                Priority::Laptop,
                t("Battery saver", "Autonomie"),
                t(
                    "60 FPS plugged in, 40 on battery",
                    "60 FPS en jeu, 40 sur batterie",
                ),
            ),
        ];
        choices(ui, &mut answers.priority, priorities, 3, card_height);
        ui.add_space(2.);
        ui.separator();
        let (note, confirm, dismiss) = if first {
            (
                t(
                    "You can change your profile and FPS limits later.",
                    "Les limites de FPS et le profil restent modifiables.",
                ),
                t("Continue", "Continuer"),
                t("Skip", "Passer"),
            )
        } else {
            (
                t(
                    "Applies to new instances. Your existing profiles stay the same.",
                    "Pour les prochaines instances. Tes profils actuels sont conservés.",
                ),
                t("Save", "Enregistrer"),
                t("Cancel", "Annuler"),
            )
        };
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 285.);
                ui.spacing_mut().item_spacing.y = 4.;
                ui.label(
                    RichText::new(answers.label())
                        .color(c.accent)
                        .size(18.)
                        .strong(),
                );
                ui.label(dim(ui, note).small());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().interact_size.y = 44.;
                ui.spacing_mut().button_padding.x = 24.;
                if primary(ui, confirm).clicked() {
                    result = Some(Action::Save);
                }
                let secondary = Button::new(dim(ui, dismiss))
                    .frame(false)
                    .min_size(vec2(84., 44.));
                let skip = ui.add(secondary).on_hover_cursor(CursorIcon::PointingHand);
                if skip.has_focus() {
                    focus_ring(ui, skip.rect, 9);
                }
                if skip.clicked() {
                    result = Some(Action::Skip);
                }
            });
        });
    });
    result
}

// Each group is one Tab stop. Arrow keys move the selection within it.
fn choices<T: Copy + Eq>(
    ui: &mut Ui,
    selected: &mut T,
    options: [(T, &str, &str); 3],
    icon_offset: usize,
    height: f32,
) {
    let gap = ui.spacing().item_spacing.x;
    let (row, group) = ui.allocate_exact_size(
        vec2(ui.available_width(), height),
        Sense::focusable_noninteractive(),
    );
    let width = (row.width() - 2. * gap) / 3.;
    let cards = [0, 1, 2].map(|i| {
        let start = row.min + vec2((width + gap) * i as f32, 0.);
        let rect = Rect::from_min_size(start, vec2(width, height));
        ui.interact(
            rect,
            group.id.with(i),
            Sense::click() - Sense::focusable_noninteractive(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
    });
    if let Some(i) = cards.iter().position(Response::clicked) {
        *selected = options[i].0;
        group.request_focus();
    }
    if group.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                group.id,
                EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            )
        });
        let delta = ui.input_mut(|input| {
            if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                1
            } else if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                2
            } else {
                0
            }
        });
        if delta != 0 {
            let i = options
                .iter()
                .position(|o| o.0 == *selected)
                .unwrap_or_default();
            *selected = options[(i + delta) % 3].0;
        }
    }
    for (i, (value, label, hint)) in options.into_iter().enumerate() {
        let active = value == *selected;
        let card = &cards[i];
        choice(ui, card, icon_offset + i, label, hint, active);
        if active && group.has_focus() && !card.hovered() {
            focus_ring(ui, card.rect, 15);
        }
    }
}

fn choice(ui: &Ui, response: &Response, index: usize, label: &str, hint: &str, selected: bool) {
    let c = colors(ui);
    let r = response.rect;
    let p = ui.painter();
    let hover = response.hovered();
    p.rect_filled(r, 15, if selected { c.selected } else { c.panel });
    p.rect_stroke(
        r,
        15,
        Stroke::new(
            if selected { 2_f32 } else { 1_f32 },
            if selected || hover { c.accent } else { c.line },
        ),
        StrokeKind::Inside,
    );
    let o = r.min + vec2(29., r.height() * 0.32);
    let at = |x, y| o + vec2(x, y);
    let stroke = Stroke::new(1.85_f32, c.accent);
    let line = |x, y, u, v| p.line_segment([at(x, y), at(u, v)], stroke);
    let rect = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(at(x, y), vec2(w, h)),
            3,
            stroke,
            StrokeKind::Inside,
        )
    };
    match index {
        0 => {
            p.circle_stroke(o, 11., stroke);
            p.add(Shape::convex_polygon(
                vec![at(6., -6.), at(1., 2.), at(-6., 6.), at(-2., -1.)],
                c.accent,
                Stroke::NONE,
            ));
        }
        1 => {
            p.circle_stroke(o, 8., stroke);
            for d in [-1., 1.] {
                line(12. * d, 0., 5. * d, 0.);
                line(0., 12. * d, 0., 5. * d);
            }
            p.circle_filled(o, 1.8, c.accent);
        }
        2 => {
            line(-9., -6., 9., -6.);
            line(-6., 0., 6., 0.);
            line(-3., 6., 3., 6.);
        }
        3 => {
            for i in 0..4 {
                let x = -9. + i as f32 * 6.;
                line(x, 8., x, 3. - i as f32 * 5.);
            }
        }
        4 => {
            rect(-11., -4., 16., 14.);
            rect(-5., -10., 16., 14.);
        }
        _ => {
            rect(-12., -7., 22., 14.);
            line(12., -2., 12., 2.);
            p.rect_filled(
                Rect::from_min_size(at(-8., -3.), vec2(11., 6.)),
                1,
                c.accent,
            );
        }
    }
    let dot = pos2(r.right() - 26., o.y);
    if selected {
        p.circle_filled(dot, 10., c.accent);
        let check = Stroke::new(2_f32, c.on_accent);
        let joint = dot + vec2(-1., 3.);
        p.line_segment([dot + vec2(-5., -1.), joint], check);
        p.line_segment([joint, dot + vec2(5., -4.)], check);
    } else {
        p.circle_stroke(
            dot,
            8.,
            Stroke::new(1.5_f32, if hover { c.accent } else { c.muted }),
        );
    }
    p.text(
        at(23., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(17.),
        c.text,
    );
    let note = p.layout(
        hint.to_owned(),
        FontId::proportional(13.5),
        c.muted,
        r.width() - 32.,
    );
    p.galley(at(-12., 23.), note, c.muted);
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), selected, label)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    #[test]
    fn wizard_accepts_keyboard_selection_at_minimum_size() {
        let ctx = Context::default();
        configure(&ctx, false);
        let scene = panorama(&ctx, false);
        let mut answers = Preferences::default();
        let mut result = None;
        for key in [
            None,
            Some(Key::Tab), // Français
            Some(Key::Tab), // English
            Some(Key::Space),
            Some(Key::Tab),
            Some(Key::ArrowRight),
            Some(Key::Tab),
            Some(Key::ArrowLeft),
            Some(Key::Tab),
            Some(Key::Enter),
        ] {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(920., 600.))),
                events: key
                    .into_iter()
                    .map(|key| Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    })
                    .collect(),
                ..Default::default()
            };
            let frame = ctx.run(input, |ctx| {
                CentralPanel::default()
                    .frame(Frame::new().inner_margin(28))
                    .show(ctx, |ui| {
                        result = show(ui, &scene, &mut answers, true);
                    });
            });
            for shape in frame.shapes {
                if let Shape::Text(text) = shape.shape {
                    assert!(
                        shape.clip_rect.contains_rect(text.visual_bounding_rect()),
                        "Clipped text: {}",
                        text.galley.text()
                    );
                }
            }
        }
        assert!(crate::i18n::english());
        assert_eq!(answers.label(), "Duel - Eco");
        assert_eq!(answers.play, Play::Duel);
        assert_eq!(answers.priority, Priority::Laptop);
        assert!(matches!(result, Some(Action::Save)));
    }

    #[test]
    fn nine_profiles_have_valid_limits_and_do_not_automate_gameplay() {
        let mut names = std::collections::BTreeSet::new();
        for play in [Play::Explore, Play::Minimal, Play::Duel] {
            for priority in [Priority::Balanced, Priority::Laptop, Priority::Several] {
                let p = Preferences { play, priority };
                let doc = p.document(&p.label()).unwrap();
                assert!(names.insert(p.label()));
                let mods = doc["modules"].as_object().unwrap();
                assert!(mods["fps"]["enabled"] == true);
                assert!(
                    ![
                        "hitboxes",
                        "tracers",
                        "null_movement",
                        "process_tuner",
                        "chat_macros",
                        "ping"
                    ]
                    .iter()
                    .any(|id| mods.contains_key(*id))
                );
                assert_eq!(
                    mods["battery_mode"]["enabled"],
                    priority == Priority::Laptop
                );
                let limits = &mods["frame_limiter"]["settings"];
                assert_eq!(limits["unfocusedLimit"], [30, 10, 15][p.setup()]);
                assert_eq!(limits["limit"], [120, 90, 60][p.setup()]);
                assert_eq!(limits["precise"], priority == Priority::Balanced);
            }
        }
    }
    #[test]
    fn custom_profiles_survive_reapplying_the_wizard() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut instance =
            Instance::new("one".into(), "Example".into(), "1.26.52".into(), Kind::Gdk);
        let answers = Preferences::default();
        instance.profile = answers.install(root, &instance)?;
        assert_eq!(answers.install(root, &instance)?, instance.profile);
        instance.guided = true;
        files::setup_client(root, &instance, "fr", true, false)?;
        let active =
            crate::model::read::<Value>(&instance.client(root).join("config/client.json"))?
                .unwrap();
        assert_eq!(active["activeProfile"], instance.profile);
        assert_eq!(active["onboardingCompleted"], true);
        let dir = instance
            .client(root)
            .join("profiles")
            .join(&instance.profile);
        write(&dir.join("profile.json"), b"{}")?;
        assert_ne!(answers.install(root, &instance)?, instance.profile);
        assert_eq!(std::fs::read(dir.join("profile.json"))?, b"{}");
        Ok(())
    }
}
