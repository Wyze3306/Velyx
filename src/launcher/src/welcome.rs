//! Two local choices create an ordinary editable profile, never a global override.
use crate::{
    editor, files,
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
            Play::Explore => "Aventure",
            Play::Duel => "Duel",
            Play::Minimal => "Minimal",
        };
        let priority = match self.priority {
            Priority::Balanced => "Fluidité",
            Priority::Several => "Multi",
            Priority::Laptop => "Éco",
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
            ensure!(item.is_object(), "Préréglage incomplet ({key}).");
            doc["modules"][*key] = item.clone();
        }
        editor::apply_setup(&mut doc, self.setup())?;
        if self.priority == Priority::Several {
            doc["modules"]["frame_limiter"]["settings"]["precise"] = json!(false);
        }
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
        anyhow::bail!("Trop de copies de ce profil")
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
    let gap = (12. + (ui.available_height() - 555.) * 0.05).clamp(10., 19.);
    ScrollArea::vertical().id_salt("welcome").show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(14., gap);
        horizon(
            ui,
            scene,
            if first {
                "Bienvenue sur Velyx"
            } else {
                "Ton profil de jeu"
            },
            "Deux choix pour préparer ta partie.",
        );
        ui.add_space(1.);
        ui.heading("Comment joues-tu le plus souvent ?");
        let modes = [
            (
                Play::Explore,
                "Aventure",
                "Coordonnées, boussole et repères",
            ),
            (Play::Duel, "Duel", "Viseur, clics et touches"),
            (
                Play::Minimal,
                "Minimal",
                "Les FPS et rien de plus à l’écran",
            ),
        ];
        ui.columns(3, |columns| {
            for (i, (value, label, desc)) in modes.into_iter().enumerate() {
                if choice(&mut columns[i], i, label, desc, answers.play == value) {
                    answers.play = value;
                }
            }
        });
        ui.add_space(1.);
        ui.heading("Quelle est ta priorité ?");
        let priorities = [
            (
                Priority::Balanced,
                "Fluidité",
                "120 FPS en jeu, 30 en arrière-plan",
            ),
            (
                Priority::Several,
                "Plusieurs fenêtres",
                "90 FPS en jeu, 10 en arrière-plan",
            ),
            (
                Priority::Laptop,
                "Autonomie",
                "60 FPS en jeu, 40 sur batterie",
            ),
        ];
        ui.columns(3, |columns| {
            for (i, (value, label, desc)) in priorities.into_iter().enumerate() {
                if choice(
                    &mut columns[i],
                    i + 3,
                    label,
                    desc,
                    answers.priority == value,
                ) {
                    answers.priority = value;
                }
            }
        });
        ui.add_space(2.);
        ui.separator();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 365.);
                ui.label(
                    RichText::new(answers.label())
                        .color(c.accent)
                        .size(18.)
                        .strong(),
                );
                ui.label(
                    dim(
                        ui,
                        if first {
                            "Modifiable à tout moment. Les FPS indiqués sont des plafonds."
                        } else {
                            "Pour les prochaines instances. Tes profils actuels sont conservés."
                        },
                    )
                    .small(),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(
                    ui,
                    if first {
                        "Créer ma première instance"
                    } else {
                        "Enregistrer"
                    },
                )
                .clicked()
                {
                    result = Some(Action::Save);
                }
                if ui
                    .button(if first { "Passer" } else { "Annuler" })
                    .clicked()
                {
                    result = Some(Action::Skip);
                }
            });
        });
    });
    result
}

fn choice(ui: &mut Ui, index: usize, label: &str, hint: &str, selected: bool) -> bool {
    let c = colors(ui);
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 104.), Sense::click());
    let p = ui.painter();
    let hover = response.hovered() || response.has_focus();
    p.rect_filled(r, 15, if selected { c.selected } else { c.panel });
    p.rect_stroke(
        r,
        15,
        Stroke::new(
            if selected { 1.8_f32 } else { 1_f32 },
            if selected || hover { c.accent } else { c.line },
        ),
        StrokeKind::Inside,
    );
    let o = r.min + vec2(29., 31.);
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
    let dot = r.right_top() + vec2(-21., 21.);
    p.circle_stroke(
        dot,
        7.,
        Stroke::new(1.6_f32, if selected { c.accent } else { c.line }),
    );
    if selected {
        p.circle_filled(dot, 4., c.accent);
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
    p.galley(r.min + vec2(17., 56.), note, c.muted);
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), selected, label)
    });
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;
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
        files::setup_client(root, &instance, "fr", true)?;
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
