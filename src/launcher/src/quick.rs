//! Ctrl + K: type a few letters, press Enter.
use crate::i18n::t;
use crate::style::*;
use eframe::egui::*;

pub struct Item<T> {
    pub label: String,
    /// What the row is, shown on the right.
    pub kind: &'static str,
    pub value: T,
}

#[derive(Default)]
pub struct Palette {
    open: bool,
    query: String,
    selected: usize,
}

/// Lowercase without the accents used in French, so "param" and "parametres"
/// both find "Paramètres".
fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            '’' => '\'',
            c => c,
        })
        .collect()
}

/// Every typed word must appear. Labels that start with the query come first.
fn matches<T>(items: &[Item<T>], query: &str) -> Vec<usize> {
    let query = fold(query.trim());
    let words: Vec<_> = query.split_whitespace().collect();
    let mut found: Vec<_> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let label = fold(&item.label);
            let text = format!("{label} {}", fold(item.kind));
            words
                .iter()
                .all(|w| text.contains(w))
                .then_some((!label.starts_with(&query), i))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, i)| i).collect()
}

impl Palette {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self) {
        *self = Self {
            open: !self.open,
            ..Default::default()
        };
    }

    /// Draw above the page. Returns the chosen row once.
    pub fn show<T>(&mut self, ctx: &Context, items: Vec<Item<T>>) -> Option<T> {
        const ROW: f32 = 40.;
        // Half a row shows that the list goes on.
        const LIST: f32 = ROW * 7.5;
        let rows = matches(&items, &self.query);
        let mut chosen = None;
        // Read these before the text field, which also understands arrows.
        let (down, up, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let last = rows.len().saturating_sub(1);
        self.selected = self.selected.min(last);
        if down {
            self.selected = if self.selected == last {
                0
            } else {
                self.selected + 1
            };
        }
        if up {
            self.selected = self.selected.checked_sub(1).unwrap_or(last);
        }
        if enter {
            chosen = rows.get(self.selected).copied();
        }
        let c = palette(ctx.style().visuals.dark_mode);
        let modal = Modal::new(Id::new("quick"))
            .frame(
                Frame::new()
                    .fill(c.panel)
                    .corner_radius(15)
                    .stroke(Stroke::new(1_f32, c.line))
                    .inner_margin(14),
            )
            .show(ctx, |ui| {
                ui.set_width(460.);
                let hint = t(
                    "Open a page, play, join a server…",
                    "Ouvrir une page, jouer, rejoindre un serveur…",
                );
                let field = field(ui, &mut self.query, 80, hint);
                field.request_focus();
                if field.changed() {
                    self.selected = 0;
                }
                ui.add_space(2.);
                // A steady height keeps the window from jumping while typing.
                ui.set_min_height(LIST);
                if rows.is_empty() {
                    ui.add_space(10.);
                    ui.vertical_centered(|ui| {
                        ui.label(dim(ui, t("No results", "Aucun résultat")));
                    });
                }
                ScrollArea::vertical()
                    .max_height(LIST)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        for (n, &i) in rows.iter().enumerate() {
                            let item = &items[i];
                            let (r, response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), ROW),
                                Sense::click(),
                            );
                            response.widget_info(|| {
                                WidgetInfo::labeled(
                                    WidgetType::Button,
                                    true,
                                    format!("{}, {}", item.label, item.kind),
                                )
                            });
                            let moved = ui.input(|i| i.pointer.delta() != Vec2::ZERO);
                            if response.hovered() && moved {
                                self.selected = n;
                            }
                            let active = self.selected == n;
                            if active {
                                ui.painter().rect_filled(r, 9, c.selected);
                                if up || down {
                                    ui.scroll_to_rect(r, None);
                                }
                            }
                            let kind = elided(ui, item.kind, 12.5, c.muted, 140.);
                            let color = if active { c.accent } else { c.text };
                            let label = elided(
                                ui,
                                &item.label,
                                15.,
                                color,
                                r.width() - kind.size().x - 36.,
                            );
                            let y = |g: &Galley| r.center().y - g.size().y / 2.;
                            ui.painter().galley(
                                pos2(r.left() + 12., y(&label)),
                                label.clone(),
                                color,
                            );
                            ui.painter().galley(
                                pos2(r.right() - 12. - kind.size().x, y(&kind)),
                                kind.clone(),
                                c.muted,
                            );
                            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                chosen = Some(i);
                            }
                        }
                    });
            });
        if escape || modal.backdrop_response.clicked() {
            self.open = false;
        }
        chosen.map(|i| {
            self.open = false;
            let mut items = items;
            items.swap_remove(i).value
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_letters_find_pages_instances_and_servers() {
        let items: Vec<_> = [
            ("Mon jeu", "Lancer"),
            ("Paramètres", "Page"),
            ("Serveurs", "Page"),
            ("Le jeu de Zoé", "Lancer"),
            ("Mode sombre", "Réglage"),
        ]
        .into_iter()
        .enumerate()
        .map(|(value, (label, kind))| Item {
            label: label.into(),
            kind,
            value,
        })
        .collect();
        assert_eq!(matches(&items, ""), [0, 1, 2, 3, 4]);
        assert_eq!(matches(&items, "PARAME"), [1]);
        assert_eq!(matches(&items, "  zoe lancer "), [3]);
        assert_eq!(matches(&items, "mo"), [0, 4]);
        assert_eq!(matches(&items, "le"), [3]);
        assert_eq!(matches(&items, "reglage"), [4]);
        assert!(matches(&items, "xyz").is_empty());
    }

    #[test]
    fn arrows_and_enter_choose_without_the_mouse() {
        let ctx = Context::default();
        let mut palette = Palette::default();
        palette.toggle();
        let mut frame = |keys: &[Key]| {
            let events = keys
                .iter()
                .map(|&key| Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .collect();
            let mut chosen = None;
            let input = RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let items = ["a", "b", "c"].map(|s| Item {
                    label: s.into(),
                    kind: "",
                    value: s,
                });
                if palette.is_open() {
                    chosen = palette.show(ctx, items.into()).or(chosen);
                }
            });
            (chosen, palette.is_open())
        };
        assert_eq!(frame(&[]), (None, true));
        assert_eq!(frame(&[Key::ArrowUp]), (None, true));
        assert_eq!(frame(&[Key::Enter]), (Some("c"), false));
    }
}
