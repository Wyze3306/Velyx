//! Native adapters own the zero-initialized PODs in HudCore.hpp. All times are
//! monotonic milliseconds except the local clock supplied by Windows.
use std::fmt;

const CAP: usize = 512;

#[repr(C)]
pub struct Frames {
    // Mirroring each sample makes the last N frames contiguous even on wrap.
    samples: [f32; CAP * 2],
    cursor: u32,
    count: u32,
    average: f32,
    low: f32,
    tenth: f32,
    worst: f32,
    freezes: i32,
    since: f32,
    p95: f32,
}

impl Frames {
    fn history(&self) -> &[f32] {
        let end = CAP + self.cursor as usize % CAP;
        &self.samples[end - CAP.min(self.count as usize)..end]
    }

    fn update(&mut self) {
        let n = self.history().len();
        if n == 0 {
            return;
        }
        // Select the slowest 5% once, then order just those (<= 26 items).
        let mut scratch = [0f32; CAP];
        let sorted = &mut scratch[..n];
        sorted.copy_from_slice(self.history());
        let total: f64 = sorted.iter().map(|&v| f64::from(v)).sum();
        self.average = (1000. * n as f64 / total) as f32;
        let cut = n - n / 20 - 1;
        sorted.select_nth_unstable_by(cut, f32::total_cmp);
        let tail = &mut sorted[cut..];
        tail.sort_unstable_by(f32::total_cmp);
        self.p95 = tail[0];
        let slowest = |divisor: usize| {
            let count = (n / divisor).max(1);
            let sum: f32 = tail[tail.len() - count..].iter().sum();
            1000. * count as f32 / sum
        };
        self.low = slowest(100);
        self.tenth = slowest(1000);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_frame(state: &mut Frames, delta: f32) {
    let ms = delta * 1000.;
    if !ms.is_finite() || ms <= 0. {
        return;
    }
    let i = state.cursor as usize % CAP;
    state.samples[i] = ms;
    state.samples[i + CAP] = ms;
    state.cursor = ((i + 1) % CAP) as u32;
    state.count = (state.count + 1).min(CAP as u32);
    if ms > 100. {
        state.freezes = state.freezes.saturating_add(1);
    }
    state.worst = state.worst.max(ms);
    state.since += delta;
    if state.since >= 0.25 {
        state.since = 0.;
        state.update();
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Stability {
    percent: i32,
    spikes: i32,
}

/// Fraction of real frames within budget, with 5% pacing tolerance.
/// Spikes take longer than two full target intervals. A short warm-up avoids
/// claiming perfect stability after a single frame.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_stability(state: &Frames, fps: i32) -> Stability {
    let samples = state.history();
    if samples.len() < 30 || fps < 1 {
        return Stability {
            percent: -1,
            spikes: 0,
        };
    }
    let budget = 1000. / fps as f32;
    let (mut on_time, mut spikes) = (0, 0);
    for &ms in samples {
        on_time += i32::from(ms <= budget * 1.05);
        spikes += i32::from(ms > budget * 2.);
    }
    let n = samples.len() as i32;
    Stability {
        percent: (100 * on_time + n / 2) / n,
        spikes,
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Session {
    joined_ms: i64,
    blocks: f64,
    x: f32,
    z: f32,
    kills: i32,
    deaths: i32,
    tracking: u32,
    joined: u32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_join(state: &mut Session, now: i64) {
    *state = Session {
        joined_ms: now,
        joined: 1,
        ..Session::default()
    };
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_step(state: &mut Session, valid: bool, x: f32, z: f32) {
    if !valid || !x.is_finite() || !z.is_finite() {
        state.tracking = 0;
        return;
    }
    if state.tracking != 0 {
        let dx = x - state.x;
        let dz = z - state.z;
        let d2 = dx * dx + dz * dz;
        // A spawn, missing position or teleport must never count as walking.
        if d2 > 0. && d2 < 64. {
            state.blocks += f64::from(d2).sqrt();
        }
    }
    state.x = x;
    state.z = z;
    state.tracking = 1;
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_seconds(start: i64, now: i64) -> i64 {
    now.saturating_sub(start).max(0) / 1000
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_leave(state: &mut Session, now: i64) -> i64 {
    let previous = std::mem::take(state);
    if previous.joined == 0 {
        return 0;
    }
    let seconds = velyx_hud_seconds(previous.joined_ms, now);
    if seconds >= 15 { seconds } else { 0 }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Stopwatch {
    accumulated: i64,
    started: i64,
    running: u32,
}

impl Stopwatch {
    fn elapsed(self, now: i64) -> i64 {
        if self.running == 0 {
            self.accumulated
        } else {
            self.accumulated
                .saturating_add(now.saturating_sub(self.started).max(0))
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_timer_key(state: &mut Stopwatch, now: i64, reset: bool) {
    if reset {
        *state = Stopwatch::default();
    } else {
        state.accumulated = state.elapsed(now);
        state.started = now;
        state.running = u32::from(state.running == 0);
    }
}

// Fixed-size NUL-terminated ASCII avoids heap ownership across the DLL ABI.
#[repr(C)]
#[derive(Default)]
pub struct Text {
    bytes: [u8; 32],
}

pub(crate) fn text(args: fmt::Arguments<'_>) -> Text {
    use std::io::Write;
    let mut result = Text::default();
    if result.bytes[..31].as_mut().write_fmt(args).is_err() {
        result.bytes = [0; 32];
        result.bytes[..2].copy_from_slice(b"--");
    }
    result
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_timer(state: &Stopwatch, now: i64, precise: bool) -> Text {
    let ms = state.elapsed(now);
    let minutes = ms / 60000;
    let seconds = ms / 1000 % 60;
    if precise {
        text(format_args!("{minutes:02}:{seconds:02}.{:03}", ms % 1000))
    } else {
        text(format_args!("{minutes:02}:{seconds:02}"))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_duration(seconds: i64) -> Text {
    let seconds = seconds.max(0);
    let minutes = seconds / 60;
    if minutes >= 60 {
        text(format_args!("{}h {:02}m", minutes / 60, minutes % 60))
    } else if minutes > 0 {
        text(format_args!("{minutes}m {:02}s", seconds % 60))
    } else {
        text(format_args!("{seconds}s"))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_clock(
    hour: u16,
    minute: u16,
    second: u16,
    short: bool,
    seconds: bool,
) -> Text {
    if short {
        let h = (u32::from(hour) + 11) % 12 + 1;
        let suffix = if hour < 12 { "AM" } else { "PM" };
        text(format_args!("{h}:{minute:02} {suffix}"))
    } else if seconds {
        text(format_args!("{hour:02}:{minute:02}:{second:02}"))
    } else {
        text(format_args!("{hour:02}:{minute:02}"))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_date(day: u16, month: u16, year: u16) -> Text {
    text(format_args!("{day:02}/{month:02}/{year:04}"))
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_memory(bytes: u64, gib: bool) -> Text {
    let mib = bytes as f64 / 1048576.;
    if gib {
        text(format_args!("{:.2} GiB", mib / 1024.))
    } else {
        text(format_args!("{mib:.0} MiB"))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_speed(speed: f32, decimals: i32, kmh: bool, ticks: bool) -> Text {
    if !speed.is_finite() || speed < 0. {
        return text(format_args!("--"));
    }
    let d = decimals.clamp(0, 3) as usize;
    let (value, unit) = if kmh {
        (speed * 3.6, "km/h")
    } else if ticks {
        (speed / 20., "b/tick")
    } else {
        (speed, "b/s")
    };
    text(format_args!("{value:.d$} {unit}"))
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_chunk(x: f32, z: f32) -> Text {
    if !x.is_finite() || !z.is_finite() {
        return text(format_args!("--"));
    }
    let block = |c: f32| (c.floor() as i64).rem_euclid(16);
    text(format_args!("{} {}", block(x), block(z)))
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_block(x: f32, y: f32, z: f32) -> Text {
    if ![x, y, z].iter().all(|c| c.is_finite()) {
        return text(format_args!("--"));
    }
    text(format_args!("{} {} {}", x.floor(), y.floor(), z.floor()))
}

/// The chunk the position is in, then the place inside that chunk.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_chunk_at(x: f32, z: f32) -> Text {
    if !x.is_finite() || !z.is_finite() {
        return text(format_args!("--"));
    }
    let [(cx, bx), (cz, bz)] = [x, z].map(|c| {
        let block = c.floor() as i64;
        (block.div_euclid(16), block.rem_euclid(16))
    });
    text(format_args!("{cx} {cz}  [{bx} {bz}]"))
}

/// Yaw grows clockwise from south: 0 south, 1 west, 2 north, 3 east.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_facing(yaw: f32) -> u8 {
    if !yaw.is_finite() {
        return u8::MAX;
    }
    (yaw.rem_euclid(360.) / 90.).round() as u8 % 4
}

/// Where the dot of the mouse pad sits, inside a disc of radius one.
#[repr(C)]
#[derive(Default)]
pub struct Pad {
    x: f32,
    y: f32,
}

/// The turn made during this frame, in degrees. The dot follows the speed of the
/// hand rather than its position, so it comes back to the centre when it stops.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_pad(pad: &mut Pad, yaw: f32, pitch: f32, dt: f32, gain: f32) {
    if !dt.is_finite() || dt <= 0. {
        return;
    }
    let speed = |turn: f32| {
        if turn.is_finite() {
            turn / dt / 180. * gain
        } else {
            0.
        }
    };
    let (vx, vy) = (speed(yaw), speed(pitch));
    let reach = 1. + vx.hypot(vy);
    pad.x = crate::modules::velyx_transition(pad.x, vx / reach, dt, 18.);
    pad.y = crate::modules::velyx_transition(pad.y, vy / reach, dt, 18.);
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_verdict(
    connected: bool,
    ping: f32,
    loss: f32,
    stalls: i32,
    jitter: f32,
) -> u8 {
    if !connected && ping < 0. {
        0
    } else if loss > 0.05 {
        1
    } else if stalls >= 3 {
        2
    } else if jitter > 30. {
        3
    } else if stalls > 0 {
        4
    } else if ping > 200. {
        5
    } else if ping >= 0. || loss >= 0. {
        6
    } else {
        0
    }
}

const _: () = {
    assert!(size_of::<Frames>() == 4132);
    assert!(size_of::<Session>() == 40);
    assert!(size_of::<Stopwatch>() == 24);
};

#[cfg(test)]
mod tests {
    use super::*;
    fn as_str(txt: &Text) -> &str {
        std::ffi::CStr::from_bytes_until_nul(&txt.bytes)
            .unwrap()
            .to_str()
            .unwrap()
    }
    fn frames() -> Frames {
        // The FFI contract is zero initialization of a C POD of numbers.
        unsafe { std::mem::zeroed() }
    }
    #[test]
    fn frame_window_matches_sorted_reference_at_wraparound() {
        let mut f = frames();
        for bad in [0., -1., f32::INFINITY, f32::NAN] {
            velyx_hud_frame(&mut f, bad);
        }
        assert!(f.history().is_empty());
        let mut all = vec![];
        for i in 0..1100 {
            let dt = ((i * 43) % 137 + 1) as f32 / 1000.;
            velyx_hud_frame(&mut f, dt);
            all.push(dt * 1000.);
            let window = &all[all.len().saturating_sub(CAP)..];
            assert_eq!(f.history(), window);
            if [1, 2, 19, 20, 99, 100, 202, 511, 512, 513, 1100].contains(&all.len()) {
                f.update();
                let mut sorted = window.to_vec();
                sorted.sort_unstable_by(f32::total_cmp);
                let n = sorted.len();
                let fps =
                    |count: usize| 1000. * count as f32 / sorted[n - count..].iter().sum::<f32>();
                assert!((f.average - fps(n)).abs() < 0.001);
                assert_eq!(f.low, fps((n / 100).max(1)));
                assert_eq!(f.tenth, fps(1));
                assert_eq!(f.p95, sorted[(n * 95).div_ceil(100) - 1]);
            }
        }
        assert_eq!(
            f.freezes,
            all.iter().filter(|&&ms| ms > 100.).count() as i32
        );
    }

    #[test]
    fn stability_measures_real_frames_and_waits_for_warmup() {
        let mut f = frames();
        for _ in 0..29 {
            velyx_hud_frame(&mut f, 0.010);
        }
        assert_eq!(velyx_hud_stability(&f, 100).percent, -1);
        for _ in 29..95 {
            velyx_hud_frame(&mut f, 0.010);
        }
        for _ in 0..4 {
            velyx_hud_frame(&mut f, 0.013);
        }
        velyx_hud_frame(&mut f, 0.022);
        let s = velyx_hud_stability(&f, 100);
        assert_eq!((s.percent, s.spikes), (95, 1));
        assert_eq!(velyx_hud_stability(&f, 30).percent, 100);
        assert_eq!(velyx_hud_stability(&f, 0).percent, -1);
    }

    #[test]
    fn walking_excludes_spawns_teleports_and_lost_tracking() {
        let mut s = Session::default();
        velyx_hud_join(&mut s, 1000);
        velyx_hud_step(&mut s, true, 2., 2.);
        velyx_hud_step(&mut s, true, 5., 6.);
        velyx_hud_step(&mut s, true, 13., 6.);
        velyx_hud_step(&mut s, false, 0., 0.);
        velyx_hud_step(&mut s, true, 14., 6.);
        velyx_hud_step(&mut s, true, f32::NAN, 6.);
        velyx_hud_step(&mut s, true, 16., 6.);
        assert_eq!(s.blocks, 5.);
        s.kills = 1;
        s.deaths = 2;
        assert_eq!(velyx_hud_leave(&mut s, 15999), 0);
        assert_eq!((s.kills, s.deaths, s.blocks), (0, 0, 0.));
        velyx_hud_join(&mut s, 23000);
        assert_eq!(velyx_hud_leave(&mut s, 38000), 15);
        assert_eq!(velyx_hud_leave(&mut s, 39000), 0);
        assert_eq!(velyx_hud_seconds(30, 10), 0);
    }

    #[test]
    fn stopwatch_pause_resume_and_reset() {
        let mut s = Stopwatch::default();
        velyx_hud_timer_key(&mut s, 100, false);
        assert_eq!(as_str(&velyx_hud_timer(&s, 61223, true)), "01:01.123");
        velyx_hud_timer_key(&mut s, 61223, false);
        assert_eq!(as_str(&velyx_hud_timer(&s, 90000, false)), "01:01");
        velyx_hud_timer_key(&mut s, 90000, false);
        assert_eq!(as_str(&velyx_hud_timer(&s, 91000, true)), "01:02.123");
        velyx_hud_timer_key(&mut s, 93000, true);
        assert_eq!(as_str(&velyx_hud_timer(&s, 99000, false)), "00:00");
    }

    #[test]
    fn clock_units_and_coordinates() {
        assert_eq!(as_str(&velyx_hud_clock(0, 5, 0, true, false)), "12:05 AM");
        assert_eq!(as_str(&velyx_hud_clock(12, 5, 0, true, false)), "12:05 PM");
        assert_eq!(as_str(&velyx_hud_clock(18, 5, 4, false, true)), "18:05:04");
        assert_eq!(as_str(&velyx_hud_date(1, 2, 2026)), "01/02/2026");
        assert_eq!(as_str(&velyx_hud_duration(3660)), "1h 01m");
        assert_eq!(
            as_str(&velyx_hud_memory(1024 * 1024 * 1536, true)),
            "1.50 GiB"
        );
        assert_eq!(as_str(&velyx_hud_speed(2., 2, true, false)), "7.20 km/h");
        assert_eq!(as_str(&velyx_hud_speed(2., 2, false, true)), "0.10 b/tick");
        assert_eq!(as_str(&velyx_hud_chunk(-0.2, -16.1)), "15 15");
    }

    #[test]
    fn blocks_chunks_and_facing_follow_the_world_grid() {
        assert_eq!(as_str(&velyx_hud_block(-0.2, 64.9, 31.)), "-1 64 31");
        assert_eq!(as_str(&velyx_hud_chunk_at(-0.2, 31.)), "-1 1  [15 15]");
        assert_eq!(
            as_str(&velyx_hud_chunk_at(-3e7, -3e7)),
            "-1875000 -1875000  [0 0]"
        );
        assert_eq!(as_str(&velyx_hud_block(f32::NAN, 0., 0.)), "--");
        for (yaw, quarter) in [
            (0., 0),
            (44., 0),
            (46., 1),
            (90., 1),
            (-180., 2),
            (180., 2),
            (-90., 3),
            (316., 0),
            (f32::NAN, 255),
        ] {
            assert_eq!(velyx_hud_facing(yaw), quarter, "{yaw}");
        }
    }

    #[test]
    fn mouse_pad_follows_speed_at_any_frame_rate_and_returns_to_the_centre() {
        // The same hand, seen at two frame rates, for half a second.
        let sweep = |hz: i32| {
            let mut pad = Pad::default();
            for _ in 0..hz / 2 {
                velyx_hud_pad(&mut pad, 180. / hz as f32, 0., 1. / hz as f32, 1.);
            }
            pad
        };
        let (slow, fast) = (sweep(30), sweep(240));
        assert!((slow.x - fast.x).abs() < 0.001);
        assert!((fast.x - 0.5).abs() < 0.001 && fast.y == 0.);
        let mut pad = Pad::default();
        for _ in 0..100 {
            velyx_hud_pad(&mut pad, 900., -900., 0.01, 4.);
            assert!(pad.x.hypot(pad.y) <= 1.);
        }
        for turn in [0., f32::NAN] {
            for _ in 0..100 {
                velyx_hud_pad(&mut pad, turn, turn, 0.01, 1.);
            }
            assert!(pad.x.hypot(pad.y) < 0.001);
        }
        velyx_hud_pad(&mut pad, 90., 0., 0., 1.);
        assert!(pad.x < 0.001);
    }

    #[test]
    fn lack_of_a_ping_response_cannot_imply_a_good_connection() {
        assert_eq!(velyx_hud_verdict(true, -1., -1., 0, -1.), 0);
        assert_eq!(velyx_hud_verdict(true, 27., 0., 0, 5.), 6);
        assert_eq!(velyx_hud_verdict(true, 250., 0.1, 4, 50.), 1);
    }
}
