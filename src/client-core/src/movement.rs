//! Camera and movement logic. The adapter owns one state per module. All
//! states cross the ABI by value, never borrowing the renderer or the game.
use crate::modules::{velyx_transition, velyx_zoom};

fn bounded(value: f32, low: f32, high: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.clamp(low, high)
    } else {
        default
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Turn {
    yaw: f32,
    pitch: f32,
}

impl Turn {
    fn scaled(self, k: f32) -> Self {
        Self {
            yaw: self.yaw * k,
            pitch: self.pitch * k,
        }
    }

    fn subtract(self, other: Self) -> Self {
        Self {
            yaw: self.yaw - other.yaw,
            pitch: self.pitch - other.pitch,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_sensitivity(input: Turn, horizontal: f32, vertical: f32) -> Turn {
    Turn {
        yaw: input.yaw * bounded(horizontal, 0.05, 5., 1.),
        pitch: input.pitch * bounded(vertical, 0.05, 5., 1.),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_smooth_turn(previous: Turn, input: Turn, retention: f32) -> Turn {
    let keep = bounded(retention, 0., 0.98, 0.);
    input.subtract(input.subtract(previous).scaled(keep))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Zoom {
    progress: f32,
    scale: f32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_zoom_frame(
    progress: f32,
    active: bool,
    dt: f32,
    smoothing: f32,
    amount: f32,
) -> Zoom {
    let mut progress = velyx_transition(
        progress,
        if active { 1. } else { 0. },
        dt,
        bounded(smoothing, 1., 40., 14.),
    );
    if !active && progress <= 0.001 {
        progress = 0.;
    }
    // Use this same visual scale for sensitivity throughout the transition.
    Zoom {
        progress,
        scale: velyx_zoom(1., bounded(amount, 1.2, 12., 3.), progress),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SprintFov {
    factor: f32,
    start: f32,
    target: f32,
    ticks: f32,
    running: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SprintSettings {
    boost: f32,
    speed: f32,
    threshold: f32,
    java_timing: u32,
}

/// Java closes half the remaining distance each 50 ms tick, then interpolates
/// between the two adjacent tick values. Evaluate that curve at render time
/// so low FPS can skip ticks without changing the duration of the animation.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_sprint_fov(
    mut state: SprintFov,
    settings: SprintSettings,
    dt: f32,
    valid: bool,
    sprinting: bool,
    speed: f32,
) -> SprintFov {
    if state.factor == 0. {
        state.factor = 1.;
    }
    // The fallback speed is estimated from successive position samples. A
    // lower exit threshold prevents the camera pulsing at a steady sprint.
    let threshold = bounded(settings.threshold, 4., 8., 5.);
    let threshold = if state.running != 0 {
        threshold - 0.35
    } else {
        threshold
    };
    let running = valid && (sprinting || (speed.is_finite() && speed > threshold));
    let target = if running {
        bounded(settings.boost, 1., 1.5, 1.15)
    } else {
        1.
    };
    state.running = u32::from(running);
    if target != state.target {
        state.start = state.factor;
        state.target = target;
        state.ticks = 0.;
    }
    if !dt.is_finite() || dt <= 0. || state.factor == target {
        return state;
    }
    let rate = bounded(settings.speed, 1., 30., 8.);
    if settings.java_timing != 0 {
        state.ticks = (state.ticks + dt * 20. * rate / 8.).min(24.);
        let remaining = 2_f32.powi(-(state.ticks as i32)) * (1. - state.ticks.fract() * 0.5);
        state.factor = target + (state.start - target) * remaining;
    } else {
        state.factor = velyx_transition(state.factor, target, dt, rate);
        // Switching curves mid-sprint starts at the displayed value.
        state.start = state.factor;
        state.ticks = 0.;
    }
    if (state.factor - target).abs() < 0.00001 {
        state.factor = target;
    }
    state
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Motion {
    remaining: Turn,
    seconds: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CameraFrame {
    motion: Motion,
    delta: Turn,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_freelook(mut motion: Motion, input: Turn, yaw_limit: f32) -> CameraFrame {
    let limit = bounded(yaw_limit, 45., 180., 180.);
    // The return vector doubles as the negative offset while held. Releasing
    // and grabbing again midway never discards the outstanding displacement.
    let before = motion.remaining;
    motion.remaining = Turn {
        yaw: (before.yaw - input.yaw).clamp(-limit, limit),
        pitch: (before.pitch - input.pitch).clamp(-178., 178.),
    };
    CameraFrame {
        motion,
        delta: before.subtract(motion.remaining),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_camera_step(mut motion: Motion, dt: f32) -> CameraFrame {
    if motion.seconds <= 0. || dt >= motion.seconds {
        return CameraFrame {
            motion: Motion::default(),
            delta: motion.remaining,
        };
    }
    if !dt.is_finite() || dt <= 0. {
        return CameraFrame {
            motion,
            delta: Turn::default(),
        };
    }
    // Cubic ease-out. Using the fraction of time *left* makes this invariant
    // to frame subdivision. The last frame no longer jumps to the endpoint.
    let before = motion.remaining;
    let left = motion.seconds - dt;
    motion.remaining = before.scaled((left / motion.seconds).powi(3));
    motion.seconds = left;
    CameraFrame {
        motion,
        delta: before.subtract(motion.remaining),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Snap {
    motion: Motion,
    reverse: f32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_snap_press(
    mut state: Snap,
    angle: f32,
    duration: f32,
    calibration: f32,
    reset: bool,
) -> Snap {
    if reset && state.reverse != 0. {
        // A second press may arrive before the first turn has finished.
        state.motion.remaining.yaw += state.reverse;
        state.reverse = 0.;
    } else {
        let turn = bounded(angle, 45., 180., 180.) * bounded(calibration, 0.1, 5., 1.);
        // A third press during the return starts from the actual viewpoint.
        state.motion.remaining.yaw = if reset {
            turn + state.motion.remaining.yaw.min(0.)
        } else {
            turn
        };
        state.reverse = if reset { -turn } else { 0. };
    }
    state.motion.seconds = bounded(duration, 0., 0.6, 0.12);
    state
}

/// Zero means release an outstanding key. The adapter records a new key
/// only after Windows has acknowledged the previous release and new press.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_held_key(
    key: i32,
    focused: bool,
    in_menu: bool,
    pause: bool,
    always: bool,
    sneak: bool,
    valid: bool,
) -> u16 {
    if focused && !(pause && in_menu) && (always || sneak || valid) && (1..=255).contains(&key) {
        key as u16
    } else {
        0
    }
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Keys {
    first: u16,
    second: u16,
}

/// Existing QWERTY and AZERTY alternatives. The adapter only releases
/// directions held by the focused game window.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_opposing_keys(key: i32, horizontal: bool, vertical: bool) -> Keys {
    let (a, b) = match u8::try_from(key) {
        Ok(b'A' | b'Q') if horizontal => (b'D', 0),
        Ok(b'D') if horizontal => (b'Q', b'A'),
        Ok(b'W' | b'Z') if vertical => (b'S', 0),
        Ok(b'S') if vertical => (b'Z', b'W'),
        _ => (0, 0),
    };
    Keys {
        first: a.into(),
        second: b.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const JAVA: SprintSettings = SprintSettings {
        boost: 1.15,
        speed: 8.,
        threshold: 5.,
        java_timing: 1,
    };

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 0.0001, "{a} vs {b}");
    }

    #[test]
    fn movement_abi_sizes_match_adapter() {
        use std::mem::size_of;
        assert_eq!(size_of::<Turn>(), 8);
        assert_eq!(size_of::<Zoom>(), 8);
        assert_eq!(size_of::<SprintSettings>(), 16);
        assert_eq!(size_of::<SprintFov>(), 20);
        assert_eq!(size_of::<Motion>(), 12);
        assert_eq!(size_of::<CameraFrame>(), 20);
        assert_eq!(size_of::<Snap>(), 16);
        assert_eq!(size_of::<Keys>(), 4);
    }

    #[test]
    fn direction_pairs_respect_axis_switches_and_layouts() {
        let both = |key| velyx_opposing_keys(i32::from(key), true, true);
        assert_eq!(both(b'Q'), both(b'A'));
        assert_eq!(both(b'W'), both(b'Z'));
        assert_eq!(both(b'D').first, u16::from(b'Q'));
        assert_eq!(both(b'S').second, u16::from(b'W'));
        assert_eq!(
            velyx_opposing_keys(i32::from(b'Q'), false, true),
            Keys::default()
        );
        assert_eq!(
            velyx_opposing_keys(i32::from(b'Z'), true, false),
            Keys::default()
        );
        assert_eq!(velyx_opposing_keys(321, true, true), Keys::default());
    }

    #[test]
    fn java_ticks_interpolate_and_reverse_from_current_view() {
        let run = |state, dt| velyx_sprint_fov(state, JAVA, dt, true, true, 0.);
        let first = run(SprintFov::default(), 0.025);
        close(first.factor, 1.0375);
        let tick = run(first, 0.025);
        close(tick.factor, 1.075);
        let second = run(tick, 0.05);
        close(second.factor, 1.1125);
        let slow = run(SprintFov::default(), 0.1);
        close(slow.factor, second.factor);
        for hz in [30, 60, 120, 240] {
            let at_tenth = (0..hz / 10).fold(SprintFov::default(), |s, _| run(s, 1. / hz as f32));
            close(at_tenth.factor, second.factor);
        }
        let release = velyx_sprint_fov(second, JAVA, 0.05, false, true, 16.);
        close(release.factor, 1.05625);
        assert_eq!(
            velyx_sprint_fov(release, JAVA, 2., false, false, 0.).factor,
            1.
        );
    }

    #[test]
    fn threshold_avoids_pulsing_and_legacy_timing_remains_available() {
        let mut state = SprintFov::default();
        for (speed, running) in [(4.8, 0), (5.1, 1), (4.8, 1), (4.5, 0)] {
            state = velyx_sprint_fov(state, JAVA, 0.016, true, false, speed);
            assert_eq!(state.running, running);
        }
        let classic = SprintSettings {
            java_timing: 0,
            ..JAVA
        };
        state = velyx_sprint_fov(SprintFov::default(), classic, 0.1, true, true, 0.);
        close(state.factor, velyx_transition(1., 1.15, 0.1, 8.));
        close(
            velyx_sprint_fov(state, JAVA, f32::NAN, true, true, 0.).factor,
            state.factor,
        );
    }

    #[test]
    fn freelook_stays_within_limits_and_returns_without_a_final_jump() {
        let start = velyx_freelook(
            Motion::default(),
            Turn {
                yaw: 280.,
                pitch: -210.,
            },
            90.,
        );
        assert_eq!(
            start.delta,
            Turn {
                yaw: 90.,
                pitch: -178.
            }
        );
        let mut motion = start.motion;
        motion.seconds = 0.2;
        let half = velyx_camera_step(motion, 0.1);
        let quarter = velyx_camera_step(motion, 0.05);
        let other_quarter = velyx_camera_step(quarter.motion, 0.05);
        close(half.delta.yaw, quarter.delta.yaw + other_quarter.delta.yaw);
        let finish = velyx_camera_step(half.motion, 1.);
        assert!(finish.delta.yaw.abs() < half.delta.yaw.abs());
        close(half.delta.yaw + finish.delta.yaw, -90.);
        close(half.delta.pitch + finish.delta.pitch, 178.);
        assert_eq!(finish.motion.remaining, Turn::default());
    }

    #[test]
    fn snap_reverses_only_distance_travelled_even_if_settings_changed() {
        let mut snap = velyx_snap_press(Snap::default(), 90., 0.2, 1.5, true);
        let outward = velyx_camera_step(snap.motion, 0.035);
        snap.motion = outward.motion;
        snap = velyx_snap_press(snap, 180., 0., 1., true);
        let back = velyx_camera_step(snap.motion, 0.);
        close(outward.delta.yaw + back.delta.yaw, 0.);
        assert_eq!(snap.reverse, 0.);
    }

    #[test]
    fn zoom_release_restores_sensitivity_and_camera_axes() {
        let start = velyx_zoom_frame(0., true, 0.1, 14., 3.);
        let end = velyx_zoom_frame(start.progress, false, 1., 14., 3.);
        assert!(start.scale < 1.);
        assert_eq!(end.scale, 1.);
        assert_eq!(end.progress, 0.);
        let turn = velyx_sensitivity(
            Turn {
                yaw: 10.,
                pitch: 8.,
            },
            1.5,
            0.5,
        );
        assert_eq!(
            turn,
            Turn {
                yaw: 15.,
                pitch: 4.
            }
        );
        let damped = velyx_smooth_turn(Turn::default(), turn, 0.75);
        assert_eq!(
            damped,
            Turn {
                yaw: 3.75,
                pitch: 1.
            }
        );
    }

    #[test]
    fn hold_modes_respect_focus_menus_and_key_range() {
        assert_eq!(
            velyx_held_key(17, true, false, true, false, false, true),
            17
        );
        assert_eq!(
            velyx_held_key(17, true, false, true, false, false, false),
            0
        );
        assert_eq!(
            velyx_held_key(17, true, false, true, true, false, false),
            17
        );
        assert_eq!(velyx_held_key(17, false, false, true, true, false, true), 0);
        assert_eq!(velyx_held_key(16, true, true, true, false, true, true), 0);
        assert_eq!(velyx_held_key(16, true, true, false, false, true, true), 16);
        assert_eq!(velyx_held_key(256, true, false, true, false, true, true), 0);
    }
}
