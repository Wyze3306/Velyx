//! Read-only HUD feedback. Everything here runs on scalar event snapshots.
//! No target identities or game objects cross the C boundary.
use crate::{
    hud::{Text, text},
    modules::velyx_transition,
};
use std::f32::consts::TAU;

fn elapsed(dt: f32) -> f32 {
    if dt.is_finite() {
        dt.clamp(0., 86400.)
    } else {
        0.
    }
}

fn setting(value: f32, low: f32, high: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(low, high)
    } else {
        fallback
    }
}

/// The longest HUD expiry is 30 seconds. Saturate long-running timers to
/// avoid accumulating large imprecise floating point values.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_feedback_age(age: f32, dt: f32) -> f32 {
    (age + elapsed(dt)).min(60.)
}

#[repr(C)]
#[derive(Default)]
pub struct Alert {
    phase: f32,
    level: f32,
    warned: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AlertSettings {
    threshold: f32,
    fraction: f32,
    pulse_hz: f32,
    intensity: f32,
    fractional: u32,
    scale: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct AlertFrame {
    alpha: f32,
    warning_hp: u32,
}

impl AlertSettings {
    fn danger(self, hp: f32, max: f32) -> f32 {
        let (limit, span) = if self.fractional != 0 {
            let limit = setting(self.fraction, 0.05, 0.9, 0.35) * max.max(1.);
            (limit, limit * 0.75)
        } else {
            let limit = setting(self.threshold, 1., 20., 7.);
            // A one-HP threshold must still work for fractional health.
            (limit, (limit - 1.).max(1.))
        };
        ((limit - hp) / span).clamp(0., 1.)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_health_alert(
    alert: &mut Alert,
    options: AlertSettings,
    hp: f32,
    max: f32,
    dt: f32,
    valid: bool,
    motion: bool,
) -> AlertFrame {
    if !valid
        || !hp.is_finite()
        || hp <= 0.
        || (options.fractional != 0 && (!max.is_finite() || max <= 0.))
    {
        *alert = Alert::default();
        return AlertFrame::default();
    }
    let danger = options.danger(hp, max);
    let mut frame = AlertFrame::default();
    if danger > 0.05 && alert.warned == 0 {
        alert.warned = 1;
        frame.warning_hp = hp.ceil() as u32;
    } else if danger <= 0.01 {
        alert.warned = 0;
    }

    let target = if options.scale == 0 && danger > 0. {
        1.
    } else {
        danger
    };
    let dt = elapsed(dt);
    alert.level = if motion {
        velyx_transition(alert.level, target, dt, 6.)
    } else {
        target
    };
    if alert.level <= 0.01 {
        if target == 0. {
            alert.level = 0.;
            alert.phase = 0.;
        }
        return frame;
    }
    // Reduced motion keeps a steady visible warning with no pulsing or fade.
    let pulse = if motion {
        alert.phase = (alert.phase + dt * setting(options.pulse_hz, 0.4, 6., 2.2)).fract();
        0.55 + 0.45 * (alert.phase * TAU).sin()
    } else {
        1.
    };
    frame.alpha = (alert.level * setting(options.intensity, 0.1, 1., 0.75) * pulse).clamp(0., 1.);
    frame
}

#[repr(C)]
#[derive(Default)]
pub struct Hits {
    age: f32,
    count: u32,
    kill: u32,
}

const MAX_COMBO_WINDOW: f32 = 10.;

#[unsafe(no_mangle)]
pub extern "C" fn velyx_marker_tick(hits: &mut Hits, dt: f32) {
    hits.age = velyx_feedback_age(hits.age, dt);
    if hits.age > MAX_COMBO_WINDOW {
        *hits = Hits::default();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_marker_hit(hits: &mut Hits, kill: bool, window: f32) {
    hits.count = if hits.age > setting(window, 0.5, MAX_COMBO_WINDOW, 2.5) {
        1
    } else {
        hits.count.saturating_add(1)
    };
    hits.age = 0.;
    hits.kill = u32::from(kill);
}

#[repr(C)]
#[derive(Default)]
pub struct Marker {
    alpha: f32,
    size: f32,
    inner: f32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_marker_frame(
    hits: &Hits,
    duration: f32,
    radius: f32,
    expand: bool,
    motion: bool,
) -> Marker {
    let duration = setting(duration, 0.08, 1.5, 0.35);
    if hits.count == 0 || hits.age >= duration {
        return Marker::default();
    }
    // Absolute age keeps the fade independent of the number of draw calls.
    let alpha = if motion {
        (-4. * hits.age / duration).exp()
    } else {
        1.
    };
    let grow = if expand { 1. + (1. - alpha) * 0.6 } else { 1. };
    let size = setting(radius, 3., 30., 9.) * grow;
    Marker {
        alpha,
        size,
        inner: size * 0.35,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_marker_combo(count: u32) -> Text {
    text(format_args!("x{count}"))
}

/// Hits landed in a row. The adapter compares the targets, so only whether this
/// hit landed on somebody else crosses the boundary.
#[repr(C)]
#[derive(Default)]
pub struct Combo {
    age: f32,
    count: u32,
    best: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ComboRules {
    window: f32,
    gap: f32,
    single_target: u32,
}

impl ComboRules {
    fn window(self) -> f32 {
        setting(self.window, 0.5, MAX_COMBO_WINDOW, 3.)
    }
}

/// Every click on a protected target still registers as an attack. One closer
/// than the gap neither counts nor keeps the combo alive.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_combo_hit(combo: &mut Combo, other: bool, rules: ComboRules) -> bool {
    let running = combo.count != 0 && combo.age <= rules.window();
    if running && !other && combo.age < setting(rules.gap, 0., 1., 0.45) {
        return false;
    }
    combo.count = if running && !(other && rules.single_target != 0) {
        combo.count.saturating_add(1)
    } else {
        1
    };
    combo.best = combo.best.max(combo.count);
    combo.age = 0.;
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_combo_tick(combo: &mut Combo, dt: f32, rules: ComboRules) {
    combo.age = velyx_feedback_age(combo.age, dt);
    if combo.age > rules.window() {
        combo.count = 0;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_health_trail(
    previous: f32,
    fraction: f32,
    dt: f32,
    speed: f32,
    motion: bool,
) -> f32 {
    let current = setting(fraction, 0., 1., 0.);
    if !motion || previous <= current || !previous.is_finite() {
        return current;
    }
    let value = velyx_transition(
        previous.min(1.),
        current,
        elapsed(dt),
        setting(speed, 0.5, 12., 2.5),
    );
    if value - current < 0.0001 {
        current
    } else {
        value
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_health_label(hp: f32, max: f32) -> Text {
    if !hp.is_finite() || !max.is_finite() || max <= 0. {
        return text(format_args!("--"));
    }
    text(format_args!("{} / {}", hp.ceil() as u32, max.ceil() as u32))
}

#[repr(C)]
#[derive(Default)]
pub struct Distances {
    average: f64,
    count: u64,
    last: f32,
    best: f32,
    age: f32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_distance_sample(stats: &mut Distances, distance: f32) {
    if !distance.is_finite() || distance < 0. {
        return;
    }
    stats.count = stats.count.saturating_add(1);
    stats.average += (f64::from(distance) - stats.average) / stats.count as f64;
    stats.last = distance;
    stats.best = stats.best.max(distance);
    stats.age = 0.;
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_distance_visible(stats: &Distances, hold: f32) -> bool {
    stats.count != 0 && (hold <= 0. || stats.age <= hold)
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_distance_label(distance: f64, precise: bool) -> Text {
    if !distance.is_finite() || distance < 0. {
        return text(format_args!("--"));
    }
    if precise {
        text(format_args!("{distance:.2} m"))
    } else {
        text(format_args!("{distance:.1} m"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const OPTIONS: AlertSettings = AlertSettings {
        threshold: 7.,
        fraction: 0.35,
        pulse_hz: 2.,
        intensity: 0.75,
        fractional: 0,
        scale: 1,
    };

    #[test]
    fn feedback_layout_matches_the_renderer() {
        use std::mem::size_of;
        assert_eq!(size_of::<Alert>(), 12);
        assert_eq!(size_of::<AlertSettings>(), 24);
        assert_eq!(size_of::<AlertFrame>(), 8);
        assert_eq!(size_of::<Hits>(), 12);
        assert_eq!(size_of::<Marker>(), 12);
        assert_eq!(size_of::<Distances>(), 32);
        assert_eq!(size_of::<Combo>(), 12);
        assert_eq!(size_of::<ComboRules>(), 12);
        assert_eq!(size_of::<Text>(), 32);
    }

    #[test]
    fn notify_once_per_low_health_episode_and_clear_after_losing_the_player() {
        let mut state = Alert::default();
        for (hp, warn) in [(7., 0), (6.2, 7), (6.8, 0), (6., 0), (8., 0), (2., 2)] {
            let frame = velyx_health_alert(&mut state, OPTIONS, hp, 20., 0.1, true, true);
            assert_eq!(frame.warning_hp, warn);
            assert!((0. ..=1.).contains(&frame.alpha));
        }
        let gone = velyx_health_alert(&mut state, OPTIONS, 2., 20., 0.01, false, true);
        assert_eq!(gone.alpha, 0.);
        assert_eq!(state.warned, 0);
        let dead = velyx_health_alert(&mut state, OPTIONS, 0., 20., 0.5, true, true);
        assert_eq!(dead.alpha, 0.);
    }

    #[test]
    fn low_health_fraction_and_single_hp_threshold_are_well_defined() {
        let fraction = AlertSettings {
            fractional: 1,
            ..OPTIONS
        };
        assert_eq!(fraction.danger(9., 20.), 0.);
        assert!(fraction.danger(9., 40.) > 0.);
        let single = AlertSettings {
            threshold: 1.,
            ..OPTIONS
        };
        assert_eq!(single.danger(1., 20.), 0.);
        assert_eq!(single.danger(0.5, 20.), 0.5);
        let invalid = velyx_health_alert(
            &mut Alert::default(),
            fraction,
            2.,
            f32::NAN,
            1.,
            true,
            true,
        );
        assert_eq!(invalid.warning_hp, 0);
    }

    #[test]
    fn reduced_motion_keeps_feedback_visible_without_pulses_or_expansion() {
        let mut state = Alert::default();
        for dt in [0., 0.1, 0.3, 5.] {
            let frame = velyx_health_alert(&mut state, OPTIONS, 4., 20., dt, true, false);
            assert_eq!(frame.alpha, 0.375);
        }
        let recovered = velyx_health_alert(&mut state, OPTIONS, 20., 20., 0., true, false);
        assert_eq!(recovered.alpha, 0.);
        let hits = Hits {
            age: 0.2,
            count: 2,
            kill: 0,
        };
        let mark = velyx_marker_frame(&hits, 0.35, 9., true, false);
        assert_eq!(mark.alpha, 1.);
        assert_eq!(mark.size, 9.);
        assert_eq!(velyx_health_trail(1., 0.5, 0.02, 5., false), 0.5);
    }

    #[test]
    fn pulses_follow_hertz_and_trail_follows_elapsed_time() {
        let mut state = Alert::default();
        let mut tick = |dt| velyx_health_alert(&mut state, OPTIONS, 1., 20., dt, true, true).alpha;
        tick(5.);
        let high = tick(0.125);
        let low = tick(0.25);
        let high_again = tick(0.25);
        assert!(low < high && (high_again - high).abs() < 0.00001);
        let step = |hz: i32| {
            (0..hz).fold(1., |level, _| {
                velyx_health_trail(level, 0.4, 1. / hz as f32, 2.5, true)
            })
        };
        assert!((step(30) - step(144)).abs() < 0.00001);
        assert_eq!(velyx_health_trail(0.1, 0.7, 0.016, 4., true), 0.7);
    }

    #[test]
    fn hit_markers_expire_even_without_drawing_and_use_a_separate_combo_window() {
        let mut hits = Hits::default();
        assert_eq!(velyx_marker_frame(&hits, 0.35, 9., true, true).alpha, 0.);
        velyx_marker_tick(&mut hits, 0.25);
        velyx_marker_hit(&mut hits, false, 2.5);
        assert_eq!(velyx_marker_frame(&hits, 0.08, 9., true, true).alpha, 1.);
        velyx_marker_tick(&mut hits, 0.04);
        let fading = velyx_marker_frame(&hits, 0.08, 9., true, true);
        assert!(fading.alpha < 1. && fading.size > 9.);
        velyx_marker_tick(&mut hits, 1.);
        assert_eq!(velyx_marker_frame(&hits, 0.08, 9., true, true).alpha, 0.);
        velyx_marker_hit(&mut hits, true, 2.5);
        assert_eq!((hits.count, hits.kill), (2, 1));
        velyx_marker_tick(&mut hits, 3.);
        velyx_marker_hit(&mut hits, false, 2.5);
        assert_eq!((hits.count, hits.kill), (1, 0));
        velyx_marker_tick(&mut hits, 11.);
        assert_eq!(hits.count, 0);
    }

    #[test]
    fn combos_ignore_spam_clicks_and_end_on_time_or_on_another_target() {
        let rules = ComboRules {
            window: 3.,
            gap: 0.45,
            single_target: 1,
        };
        let mut combo = Combo::default();
        // Ten clicks a second for a second on a target that protects itself.
        let mut counted = 0;
        for _ in 0..10 {
            counted += u32::from(velyx_combo_hit(&mut combo, false, rules));
            velyx_combo_tick(&mut combo, 0.1, rules);
        }
        assert_eq!((counted, combo.count, combo.best), (2, 2, 2));
        velyx_combo_tick(&mut combo, 1., rules);
        assert!(velyx_combo_hit(&mut combo, false, rules));
        assert_eq!(combo.count, 3);
        assert!(velyx_combo_hit(&mut combo, true, rules));
        assert_eq!((combo.count, combo.best), (1, 3));
        velyx_combo_tick(&mut combo, 3.1, rules);
        assert_eq!((combo.count, combo.best), (0, 3));

        let any = ComboRules {
            single_target: 0,
            ..rules
        };
        assert!(velyx_combo_hit(&mut combo, false, any));
        assert!(velyx_combo_hit(&mut combo, true, any));
        assert_eq!(combo.count, 2);
    }

    #[test]
    fn distance_stats_skip_invalid_samples_and_expire_on_time() {
        let mut stats = Distances::default();
        assert!(!velyx_distance_visible(&stats, 0.));
        for n in [2., 4., 3., -1., f32::NAN, f32::INFINITY] {
            velyx_distance_sample(&mut stats, n);
        }
        assert_eq!(
            (stats.count, stats.last, stats.best, stats.average),
            (3, 3., 4., 3.)
        );
        stats.age = velyx_feedback_age(stats.age, 4.);
        assert!(velyx_distance_visible(&stats, 4.));
        stats.age = velyx_feedback_age(stats.age, 0.01);
        assert!(!velyx_distance_visible(&stats, 4.));
        assert!(velyx_distance_visible(&stats, 0.));
        assert_eq!(velyx_feedback_age(2., f32::NAN), 2.);
    }
}
