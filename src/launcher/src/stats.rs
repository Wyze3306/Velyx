//! Play time that was really measured, by two clocks.
//!
//! The client writes seconds per day in `stats/playtime.json` of its instance,
//! whether or not the launcher is open. The launcher counts the games it sees
//! running, with or without the client, and keeps its own days from now on.
//! Both can watch the same session, so the longer one wins and nothing is
//! ever added twice.
use crate::i18n::t;
use crate::model::Library;
use crate::store::Document;
use crate::style::*;
use crate::when::{self, Day};
use eframe::egui::{self, *};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

type Days = BTreeMap<Day, u64>;

const DAY_SECONDS: u64 = 86_400;
const HISTORY: usize = 400;
/// Opening the game by mistake does not make a day of play.
const PLAYED: u64 = 60;

/// Seconds per `YYYY-MM-DD` for each instance, as seen by the launcher.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Ledger {
    instances: BTreeMap<String, BTreeMap<String, u64>>,
}

impl Ledger {
    fn add(&mut self, id: &str, day: Day, seconds: u64) {
        let days = self.instances.entry(id.into()).or_default();
        let count = days.entry(day.key()).or_default();
        *count = count.saturating_add(seconds).min(DAY_SECONDS);
        while days.len() > HISTORY {
            days.pop_first();
        }
    }

    fn days(&self, id: &str) -> Days {
        self.instances
            .get(id)
            .into_iter()
            .flatten()
            .filter_map(|(key, &n)| Some((Day::parse(key)?, n.min(DAY_SECONDS))))
            .collect()
    }
}

/// The client's history. Unknown keys and impossible values are ignored.
fn client_days(path: &Path) -> Days {
    let mut text = Vec::new();
    let read = File::open(path).and_then(|f| f.take(1 << 20).read_to_end(&mut text));
    if read.is_err() {
        return Days::new();
    }
    let bytes = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text);
    let Ok(Value::Object(doc)) = serde_json::from_slice(bytes) else {
        return Days::new();
    };
    doc.iter()
        .filter_map(|(key, n)| Some((Day::parse(key)?, n.as_u64()?.min(DAY_SECONDS))))
        .collect()
}

#[derive(Debug, PartialEq, Default)]
struct Row {
    name: String,
    total: u64,
    week: u64,
}

#[derive(Debug, PartialEq, Default)]
struct Report {
    today: u64,
    week: u64,
    total: u64,
    /// Longest and current runs of consecutive days.
    streak: (u32, u32),
    days: Days,
    rows: Vec<Row>,
}

fn merge(a: Days, b: Days) -> Days {
    let mut days = a;
    for (day, seconds) in b {
        let known = days.entry(day).or_default();
        *known = (*known).max(seconds);
    }
    days
}

fn week(days: &Days, today: Day) -> u64 {
    days.range(Day(today.0 - 6)..=today).map(|(_, n)| n).sum()
}

/// Each instance with the launcher's running total and its days.
fn report(today: Day, instances: Vec<(String, u64, Days)>) -> Report {
    let mut r = Report::default();
    for (name, counted, days) in instances {
        // Before the first recorded day, only the running total exists.
        let total = counted.max(days.values().sum());
        if total == 0 {
            continue;
        }
        r.total = r.total.saturating_add(total);
        r.rows.push(Row {
            name,
            total,
            week: week(&days, today),
        });
        for (day, seconds) in days {
            // Two instances can run at once. A day still has 24 hours.
            let n = r.days.entry(day).or_default();
            *n = (*n + seconds).min(DAY_SECONDS);
        }
    }
    r.rows
        .sort_by(|a, b| b.total.cmp(&a.total).then(a.name.cmp(&b.name)));
    r.today = r.days.get(&today).copied().unwrap_or(0);
    r.week = week(&r.days, today);
    r.streak = streaks(&r.days, today);
    r
}

fn streaks(days: &Days, today: Day) -> (u32, u32) {
    let (mut best, mut run, mut last) = (0, 0, None);
    for day in days
        .iter()
        .filter(|(d, n)| **n >= PLAYED && **d <= today)
        .map(|(d, _)| *d)
    {
        run = if last == Some(Day(day.0 - 1)) {
            run + 1
        } else {
            1
        };
        best = best.max(run);
        last = Some(day);
    }
    // Today is not over: a streak that reached yesterday is still alive.
    let alive = last.is_some_and(|d| d.0 >= today.0 - 1);
    (best, if alive { run } else { 0 })
}

/// Round scale above the busiest day, in seconds.
fn scale(peak: u64) -> u64 {
    [10, 20, 30, 60, 120, 240, 360, 480, 720, 960, 1440]
        .iter()
        .map(|minutes| minutes * 60)
        .find(|&s| s >= peak)
        .unwrap_or(DAY_SECONDS)
}

pub struct Stats {
    ledger: Document<Ledger>,
    report: Option<Report>,
    task: Option<Receiver<Report>>,
    loaded: Option<Instant>,
    month: bool,
}

impl Stats {
    pub fn new(root: &Path) -> Self {
        Self {
            ledger: Document::open(root.join("playtime.json")),
            report: None,
            task: None,
            loaded: None,
            month: false,
        }
    }

    pub fn record(&mut self, seconds: &[(String, u64)]) {
        if seconds.is_empty() {
            return;
        }
        let today = Day::today();
        for (id, n) in seconds {
            self.ledger.data.add(id, today, *n);
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        if self.ledger.data.instances.is_empty() {
            return Ok(());
        }
        self.ledger.save()
    }

    /// Read again when the page opens.
    pub fn stale(&mut self) {
        self.loaded = None;
    }

    pub fn tick(&mut self, ctx: &Context, root: &Path, lib: &Library, playing: bool) {
        if let Some(rx) = &self.task {
            match rx.try_recv() {
                Ok(report) => {
                    self.report = Some(report);
                    self.task = None;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.task = None,
            }
        }
        // The client saves once per minute.
        let fresh = |at: Instant| !playing || at.elapsed() < Duration::from_secs(60);
        if self.loaded.is_some_and(fresh) {
            return;
        }
        self.loaded = Some(Instant::now());
        let sources: Vec<(String, u64, Days, PathBuf)> = lib
            .instances
            .iter()
            .map(|i| {
                (
                    i.name.clone(),
                    i.total_play_seconds,
                    self.ledger.data.days(&i.id),
                    i.client(root).join("stats/playtime.json"),
                )
            })
            .collect();
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let rows = sources
                .into_iter()
                .map(|(name, total, days, path)| (name, total, merge(days, client_days(&path))))
                .collect();
            let _ = tx.send(report(Day::today(), rows));
            ctx.request_repaint();
        });
    }

    /// Returns a problem to show in the status bar.
    pub fn show(&mut self, ui: &mut Ui) -> Option<anyhow::Error> {
        let notice = self.ledger.notice.take().map(|n| anyhow::anyhow!(n));
        ui.heading(t("Play time", "Temps de jeu"));
        let Some(r) = &self.report else {
            ui.spinner();
            return notice;
        };
        ui.label(dim(
            ui,
            t(
                "Measured in game by Velyx, and by the launcher while it is open.",
                "Mesuré en jeu par Velyx, et par le lanceur tant qu’il est ouvert.",
            ),
        ));
        ui.add_space(2.);
        ScrollArea::vertical().id_salt("stats").show(ui, |ui| {
            if r.total == 0 {
                empty(ui);
                return;
            }
            tiles(ui, r);
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.strong(t("Per day", "Par jour"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        for (month, label) in [
                            (true, t("30 days", "30 jours")),
                            (false, t("14 days", "14 jours")),
                        ] {
                            ui.selectable_value(&mut self.month, month, label);
                        }
                    });
                });
                chart(ui, &r.days, Day::today(), if self.month { 30 } else { 14 });
            });
            if r.rows.len() > 1 {
                card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong(t("Per instance", "Par instance"));
                    let most = r.rows[0].total;
                    for row in &r.rows {
                        instance(ui, row, most);
                    }
                });
            }
            ui.add_space(8.);
        });
        notice
    }
}

fn empty(ui: &mut Ui) {
    blank(
        ui,
        Glyph::Stats,
        t("Nothing to show yet", "Rien à afficher pour l’instant"),
        t(
            "Start a game from Velyx. Your time appears here from the first minute.",
            "Lance une partie depuis Velyx. Ton temps apparaît ici dès la première minute.",
        ),
    );
}

fn tiles(ui: &mut Ui, r: &Report) {
    let (best, current) = r.streak;
    let days = |n: u32| match n {
        1 => t("1 day", "1 jour").to_owned(),
        n => crate::trf!("{n} days", "{n} jours"),
    };
    let values = [
        (t("Today", "Aujourd’hui"), when::duration(r.today), None),
        (
            t("Last 7 days", "7 derniers jours"),
            when::duration(r.week),
            None,
        ),
        (t("Total", "Total"), when::duration(r.total), None),
        (
            t("Longest streak", "Plus longue série"),
            days(best),
            (current > 0 && current < best)
                .then(|| crate::trf!("now {}", "en cours : {}", days(current))),
        ),
    ];
    let gap = ui.spacing().item_spacing.x;
    let width = (ui.available_width() - gap * 3.) / 4.;
    ui.horizontal(|ui| {
        for (label, value, hint) in values {
            let (rect, response) = ui.allocate_exact_size(vec2(width, 84.), Sense::hover());
            let c = colors(ui);
            let p = ui.painter();
            p.rect(
                rect,
                15,
                c.panel,
                Stroke::new(1_f32, c.line),
                StrokeKind::Inside,
            );
            let room = width - 32.;
            let at = rect.min + vec2(16., 0.);
            let title = elided(ui, label, 12.5, c.muted, room);
            let number = elided(ui, &value, 22., c.text, room);
            // The current streak shares the line when both fit.
            let space = room - number.size().x - 8.;
            p.galley(at + vec2(0., 14.), title, c.muted);
            p.galley(at + vec2(0., 40.), number.clone(), c.text);
            response.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Label, true, format!("{label}, {value}"))
            });
            if let Some(hint) = hint {
                let text = elided(ui, &hint, 12.5, c.accent, f32::INFINITY);
                if text.size().x <= space {
                    p.galley(at + vec2(number.size().x + 8., 48.), text, c.accent);
                }
                response.on_hover_text(hint);
            }
        }
    });
}

fn chart(ui: &mut Ui, days: &Days, today: Day, count: i64) {
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), 176.), Sense::hover());
    let c = colors(ui);
    let p = ui.painter();
    let first = today.0 - count + 1;
    let peak = days
        .range(Day(first)..=today)
        .map(|(_, n)| *n)
        .max()
        .unwrap_or(0);
    let top = scale(peak);
    let plot = Rect::from_min_max(area.min + vec2(46., 12.), area.max - vec2(0., 26.));
    for part in [0, 1, 2] {
        let y = plot.bottom() - plot.height() * part as f32 / 2.;
        p.hline(plot.x_range(), y, Stroke::new(1_f32, c.line));
        if part > 0 {
            p.text(
                pos2(area.left(), y),
                Align2::LEFT_CENTER,
                when::duration(top * part / 2),
                FontId::proportional(12.),
                c.muted,
            );
        }
    }
    let slot = plot.width() / count as f32;
    let hovered = response
        .hover_pos()
        .filter(|pos| plot.x_range().contains(pos.x))
        .map(|pos| (((pos.x - plot.left()) / slot) as i64).clamp(0, count - 1));
    let width = (slot - 6.).clamp(4., 26.);
    let step = if count > 14 { 5 } else { 2 };
    for i in 0..count {
        let day = Day(first + i);
        let x = plot.left() + slot * (i as f32 + 0.5);
        if hovered == Some(i) {
            p.rect_filled(
                Rect::from_center_size(pos2(x, plot.center().y), vec2(slot, plot.height() + 8.)),
                6,
                c.selected,
            );
        }
        let seconds = days.get(&day).copied().unwrap_or(0);
        if seconds > 0 {
            let height = (plot.height() * seconds as f32 / top as f32).max(3.);
            p.rect_filled(
                Rect::from_min_max(
                    pos2(x - width / 2., plot.bottom() - height),
                    pos2(x + width / 2., plot.bottom()),
                ),
                CornerRadius {
                    nw: 4,
                    ne: 4,
                    sw: 0,
                    se: 0,
                },
                c.accent,
            );
        }
        if (count - 1 - i) % step == 0 {
            let label = elided(ui, &day.short(), 12., c.muted, f32::INFINITY);
            let left = (x - label.size().x / 2.).min(plot.right() - label.size().x);
            p.galley(pos2(left, plot.bottom() + 8.), label, c.muted);
        }
    }
    let line = |day: Day| {
        let seconds = days.get(&day).copied().unwrap_or(0);
        crate::trf!(
            "{}, {}: {}",
            "{} {} : {}",
            weekday(day),
            day.short(),
            when::duration(seconds)
        )
    };
    response.widget_info(|| {
        let text = (first..=today.0)
            .map(Day)
            .filter(|d| days.contains_key(d))
            .map(line)
            .collect::<Vec<_>>()
            .join("\n");
        WidgetInfo::labeled(WidgetType::Image, true, text)
    });
    if let Some(i) = hovered {
        response.on_hover_text_at_pointer(line(Day(first + i)));
    }
}

fn weekday(day: Day) -> &'static str {
    let (en, fr) = [
        ("Monday", "Lundi"),
        ("Tuesday", "Mardi"),
        ("Wednesday", "Mercredi"),
        ("Thursday", "Jeudi"),
        ("Friday", "Vendredi"),
        ("Saturday", "Samedi"),
        ("Sunday", "Dimanche"),
    ][day.weekday()];
    t(en, fr)
}

fn instance(ui: &mut Ui, row: &Row, most: u64) {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 38.), Sense::hover());
    let c = colors(ui);
    let value = when::duration(row.total);
    let p = ui.painter();
    let text = elided(ui, &value, 14.5, c.text, 160.);
    let room = r.width() - text.size().x - 16.;
    let name = elided(ui, &row.name, 14.5, c.text, room);
    p.galley(r.min + vec2(0., 4.), name, c.text);
    p.galley(pos2(r.right() - text.size().x, r.top() + 4.), text, c.text);
    let track = Rect::from_min_size(r.min + vec2(0., 28.), vec2(r.width(), 6.));
    p.rect_filled(track, 3, c.line);
    let share = (row.total as f32 / most.max(1) as f32).clamp(0., 1.);
    let mut bar = track;
    bar.set_width((track.width() * share).max(6.));
    p.rect_filled(bar, 3, c.accent);
    let hint = crate::trf!(
        "{} in the last 7 days",
        "{} sur les 7 derniers jours",
        when::duration(row.week)
    );
    response.widget_info(|| {
        WidgetInfo::labeled(
            egui::WidgetType::Label,
            true,
            format!("{}, {value}, {hint}", row.name),
        )
    });
    response.on_hover_text(hint);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days(list: &[(i64, u64)]) -> Days {
        list.iter().map(|&(d, n)| (Day(d), n)).collect()
    }

    #[test]
    fn two_clocks_on_one_session_are_not_added() {
        let merged = merge(days(&[(1, 100), (2, 50)]), days(&[(2, 80), (3, 10)]));
        assert_eq!(merged, days(&[(1, 100), (2, 80), (3, 10)]));
        let r = report(
            Day(10),
            vec![
                // The launcher's older total is larger than the known days.
                ("A".into(), 5000, days(&[(10, 600), (4, 60), (3, 1000)])),
                ("B".into(), 0, days(&[(10, 300)])),
                ("Never played".into(), 0, Days::new()),
            ],
        );
        assert_eq!((r.today, r.week, r.total), (900, 960, 5300));
        let names: Vec<_> = r.rows.iter().map(|r| (&*r.name, r.week)).collect();
        assert_eq!(names, [("A", 660), ("B", 300)]);
    }

    #[test]
    fn streaks_survive_until_the_end_of_the_day() {
        let list = days(&[
            (1, 60),
            (2, 90),
            (3, 60),
            (5, 60),
            (6, 600),
            (7, 30),
            (99, 60),
        ]);
        assert_eq!(streaks(&list, Day(6)), (3, 2));
        assert_eq!(streaks(&list, Day(7)), (3, 2));
        assert_eq!(streaks(&list, Day(8)), (3, 0));
        assert_eq!(streaks(&Days::new(), Day(8)), (0, 0));
    }

    #[test]
    fn damaged_client_history_never_invents_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playtime.json");
        assert_eq!(client_days(&path), Days::new());
        for text in ["", "{", "null", "[1]", "\0"] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(client_days(&path), Days::new());
        }
        std::fs::write(
            &path,
            "\u{feff}{\"2026-12-20\":40,\"2026-12-19\":-3,\"2026-12-18\":\"9\",\"2026-13-01\":5,\"extension\":7,\"2026-12-17\":9223372036854775807}",
        )
        .unwrap();
        assert_eq!(
            client_days(&path),
            Days::from([
                (Day::new(2026, 12, 20), 40),
                (Day::new(2026, 12, 17), DAY_SECONDS)
            ])
        );
    }

    #[test]
    fn the_launcher_remembers_days_from_now_on() {
        let dir = tempfile::tempdir().unwrap();
        let mut stats = Stats::new(dir.path());
        stats.save().unwrap();
        assert!(!dir.path().join("playtime.json").exists());
        stats.record(&[("one".into(), 40)]);
        stats.record(&[("one".into(), 25), ("two".into(), 1)]);
        stats.save().unwrap();
        let stats = Stats::new(dir.path());
        let total: u64 = stats.ledger.data.days("one").values().sum();
        assert_eq!(total, 65);
        let mut ledger = Ledger::default();
        for n in 0..500 {
            ledger.add("one", Day(20_000 + n), 1);
        }
        assert_eq!(ledger.instances["one"].len(), HISTORY);
        assert!(ledger.days("one").contains_key(&Day(20_499)));
    }

    #[test]
    fn the_scale_always_holds_the_busiest_day() {
        for peak in [0, 1, 599, 601, 7200, 50_000, DAY_SECONDS] {
            assert!(scale(peak) >= peak);
        }
        assert_eq!(scale(61 * 60), 7200);
    }
}
