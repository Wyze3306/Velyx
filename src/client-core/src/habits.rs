//! What the player keeps an eye on over an evening: time since the last break and
//! goals of their own. All times are monotonic milliseconds.
use crate::features::{read, save, text};
use serde_json::{Value, json};
use std::ffi::c_char;
use std::io;
use std::path::Path;

/// Zero-initialised by the adapter.
#[repr(C)]
#[derive(Default)]
pub struct Rest {
    last: i64,
    played: i64,
    snoozed: i64,
    shown: i64,
    visible: u32,
    running: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RestRules {
    interval: i64,
    /// Away from the controls for this long is a break.
    pause: i64,
    snooze: i64,
    show: i64,
}

#[repr(C)]
#[derive(Debug, PartialEq, Eq)]
pub struct RestView {
    played: i64,
    remaining: i64,
    visible: bool,
    /// The reminder went up on this step.
    fired: bool,
}

/// Busy holds a reminder back, for a fight. It is late, never lost.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_rest_step(
    rest: &mut Rest,
    now: i64,
    idle: i64,
    busy: bool,
    rules: RestRules,
) -> RestView {
    let elapsed = now.saturating_sub(rest.last).max(0);
    let first = rest.running == 0;
    let pause = rules.pause.max(1);
    let mut fired = false;
    if first || idle >= pause || elapsed >= pause {
        *rest = Rest {
            last: now,
            running: 1,
            ..Rest::default()
        };
    } else {
        rest.last = now;
        rest.played += elapsed;
        if rest.visible != 0 {
            rest.shown += elapsed;
            if rest.shown >= rules.show {
                velyx_rest_snooze(rest, rules);
            }
        } else if !busy && rest.played >= rules.interval.max(rest.snoozed) {
            rest.visible = 1;
            rest.shown = 0;
            fired = true;
        }
    }
    RestView {
        played: rest.played,
        remaining: (rules.interval.max(rest.snoozed) - rest.played).max(0),
        visible: rest.visible != 0,
        fired,
    }
}

/// Also what happens to a reminder nobody answers.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_rest_snooze(rest: &mut Rest, rules: RestRules) {
    rest.visible = 0;
    rest.snoozed = rest.played.saturating_add(rules.snooze.max(1000));
}

const TALLY_LIMIT: i64 = 1_000_000;

fn tally(path: &Path, name: &str, change: i64, reset: bool) -> io::Result<i64> {
    let mut counts = read(path, json!({}))?;
    let before = counts[name].as_i64().unwrap_or(0).clamp(0, TALLY_LIMIT);
    let after = if reset { 0 } else { before + change }.clamp(0, TALLY_LIMIT);
    if after != before {
        counts[name] = Value::from(after);
        save(path, &counts)?;
    }
    Ok(after)
}

/// # Safety
/// Both strings are NUL-terminated. The file is read again for every change, so
/// two instances counting towards the same goal add up. Returns -1 on an error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_tally(
    path: *const c_char,
    name: *const c_char,
    change: i32,
    reset: bool,
) -> i64 {
    let (path, name) = (Path::new(unsafe { text(path) }), unsafe { text(name) });
    tally(path, name.trim(), i64::from(change), reset).unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;
    const NONE: [i64; 0] = [];
    const RULES: RestRules = RestRules {
        interval: 60 * MINUTE,
        pause: 5 * MINUTE,
        snooze: 10 * MINUTE,
        show: 20_000,
    };

    // Plays from one time to another, a step a second, and reports the reminders.
    fn play(rest: &mut Rest, from: i64, to: i64, busy: bool) -> Vec<i64> {
        (from / 1000 + 1..=to / 1000)
            .filter(|s| velyx_rest_step(rest, s * 1000, 0, busy, RULES).fired)
            .map(|s| s * 1000)
            .collect()
    }

    #[test]
    fn a_reminder_returns_after_the_snooze_until_a_break_is_taken() {
        let mut rest = Rest::default();
        velyx_rest_step(&mut rest, 0, 0, false, RULES);
        assert_eq!(play(&mut rest, 0, 59 * MINUTE, false), NONE);
        let due = play(&mut rest, 59 * MINUTE, 75 * MINUTE, false);
        assert_eq!(due, [60 * MINUTE, 70 * MINUTE + 20_000]);

        // Five minutes away, with the game still drawing, start the count again.
        let away = velyx_rest_step(&mut rest, 76 * MINUTE, 5 * MINUTE, false, RULES);
        assert_eq!((away.played, away.remaining), (0, 60 * MINUTE));
        assert_eq!(play(&mut rest, 76 * MINUTE, 135 * MINUTE, false), NONE);
        assert_eq!(play(&mut rest, 135 * MINUTE, 137 * MINUTE, false).len(), 1);
    }

    #[test]
    fn a_fight_delays_the_reminder_and_a_sleeping_computer_is_a_break() {
        let mut rest = Rest::default();
        velyx_rest_step(&mut rest, 0, 0, false, RULES);
        assert_eq!(play(&mut rest, 0, 62 * MINUTE, true), NONE);
        let after = velyx_rest_step(&mut rest, 62 * MINUTE + 50, 0, false, RULES);
        assert!(after.fired && after.visible);
        velyx_rest_snooze(&mut rest, RULES);
        let quiet = velyx_rest_step(&mut rest, 62 * MINUTE + 100, 0, false, RULES);
        assert!(!quiet.visible && quiet.remaining > 9 * MINUTE);

        let woke = velyx_rest_step(&mut rest, 600 * MINUTE, 0, false, RULES);
        assert_eq!(
            (woke.played, woke.visible, woke.remaining),
            (0, false, 60 * MINUTE)
        );
        // A clock going backwards is no time at all.
        let back = velyx_rest_step(&mut rest, 599 * MINUTE, 0, false, RULES);
        assert_eq!(back.played, 0);
    }

    #[test]
    fn goals_keep_their_own_count_between_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("goals.json");
        assert_eq!(tally(&path, "Wins", 0, false).unwrap(), 0);
        assert!(!path.exists());
        assert_eq!(tally(&path, "Wins", 1, false).unwrap(), 1);
        assert_eq!(tally(&path, "Wins", 1, false).unwrap(), 2);
        assert_eq!(tally(&path, "Trésors", 1, false).unwrap(), 1);
        assert_eq!(tally(&path, "Trésors", -5, false).unwrap(), 0);
        assert_eq!(tally(&path, "Wins", 0, false).unwrap(), 2);
        assert_eq!(tally(&path, "Wins", 0, true).unwrap(), 0);
        std::fs::write(&path, "[1]").unwrap();
        assert!(tally(&path, "Wins", 1, false).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[1]");
    }

    #[test]
    fn layout_matches_the_adapter() {
        assert_eq!(size_of::<Rest>(), 40);
        assert_eq!(size_of::<RestRules>(), 32);
        assert_eq!(size_of::<RestView>(), 24);
    }
}
