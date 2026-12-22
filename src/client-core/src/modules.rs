//! Game-independent decisions for the native event adapters.
use std::net::{IpAddr, SocketAddr};

/// Seconds the framerate has to stay low before the effects go.
const SLOW: f32 = 3.;
/// Seconds it has to stay high before they come back, the first time.
const STEADY: f32 = 10.;

#[repr(C)]
#[derive(Default)]
pub struct Performance {
    waited: f32,
    drops: u32,
    engaged: bool,
}

/// `cap` is the framerate Velyx holds the game to, or zero. An `fps` of zero cannot
/// be judged and changes nothing.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_performance_step(
    state: &mut Performance,
    always: bool,
    fps: f32,
    cap: i32,
    dt: f32,
    start: i32,
    stop: i32,
) -> bool {
    if always {
        *state = Performance {
            engaged: true,
            ..Default::default()
        };
        return true;
    }
    if !fps.is_finite() || fps <= 0. || !dt.is_finite() {
        return state.engaged;
    }
    // A game that reaches its cap is at full speed, however low the cap is. Crossed
    // slider values must not toggle the effects either.
    let within = |limit: i32, share: f32| match cap {
        1.. => (limit as f32).min(cap as f32 * share),
        _ => limit as f32,
    };
    let crossed = if state.engaged {
        fps > within(stop.max(start.saturating_add(1)), 0.95)
    } else {
        fps < within(start, 0.9)
    };
    // One slow frame moves the framerate for half a second, so only a lasting change
    // counts.
    let dt = dt.clamp(0., 1.);
    state.waited = (state.waited + if crossed { dt } else { -dt }).max(0.);
    // When the effects themselves slow the game, bringing them back starts it all
    // again. Wait twice as long each time, up to about five minutes.
    let needed = match state.engaged {
        true => STEADY * (1 << state.drops.saturating_sub(1).min(5)) as f32,
        false => SLOW,
    };
    if state.waited >= needed {
        state.waited = 0.;
        state.engaged = !state.engaged;
        state.drops = state.drops.saturating_add(state.engaged.into());
    }
    state.engaged
}

/// One step per frame. The game can request FOV more than once in a frame.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_transition(current: f32, target: f32, dt: f32, speed: f32) -> f32 {
    if !dt.is_finite() || dt <= 0. {
        return current;
    }
    target + (current - target) * (-speed * dt).exp()
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_zoom(fov: f32, amount: f32, progress: f32) -> f32 {
    if progress <= 0.001 {
        return fov;
    }
    fov * (1. + (amount.max(1.).recip() - 1.) * progress.clamp(0., 1.))
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_custom_fov(fov: f32, target: f32, absolute: bool) -> f32 {
    if absolute {
        target
    } else {
        target * (fov / 70.)
    }
}

#[repr(u8)]
#[derive(Debug, PartialEq)]
pub enum ChatAction {
    Show,
    MaskAddress,
    Hide,
}

fn filter_chat(text: &str, words: &str, addresses: bool) -> ChatAction {
    let mut plain = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            plain.extend(c.to_lowercase());
        }
    }
    if words
        .split(',')
        .map(str::trim)
        .any(|word| !word.is_empty() && plain.contains(&word.to_lowercase()))
    {
        return ChatAction::Hide;
    }
    if addresses {
        let link = ["http://", "https://", "discord.gg", "discord.com/invite/"]
            .iter()
            .any(|s| plain.contains(s));
        let ip = plain.split_whitespace().any(|s| {
            let token = s.trim_matches(['(', ')', '<', '>', ',', '!', '.', '"']);
            token.parse::<IpAddr>().is_ok()
                || token.parse::<SocketAddr>().is_ok()
                || token.trim_matches(['[', ']']).parse::<IpAddr>().is_ok()
        });
        let embedded_ipv4 = plain
            .split(|c: char| !c.is_ascii_digit() && c != '.')
            .any(|token| {
                token
                    .trim_matches('.')
                    .parse::<std::net::Ipv4Addr>()
                    .is_ok()
            });
        if link || ip || embedded_ipv4 {
            return ChatAction::MaskAddress;
        }
    }
    ChatAction::Show
}

/// # Safety
/// Both pointers must reference readable bytes of the given length for the call.
/// Rust never retains either buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_filter_chat(
    text: *const u8,
    len: usize,
    words: *const u8,
    size: usize,
    addresses: bool,
) -> ChatAction {
    if text.is_null() || words.is_null() {
        return ChatAction::Hide;
    }
    std::panic::catch_unwind(|| {
        let text = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(text, len) });
        let words = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(words, size) });
        filter_chat(&text, &words, addresses)
    })
    .unwrap_or(ChatAction::Hide)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds of a steady framerate until the effects change, or None within `limit`.
    fn switches_after(
        state: &mut Performance,
        fps: f32,
        cap: i32,
        (start, stop): (i32, i32),
        limit: f32,
    ) -> Option<f32> {
        let before = state.engaged;
        let dt = 0.05;
        (1..=(limit / dt) as i32)
            .find(|_| velyx_performance_step(state, false, fps, cap, dt, start, stop) != before)
            .map(|n| n as f32 * dt)
    }

    #[test]
    fn performance_mode_ignores_short_drops_and_reacts_to_lasting_ones() {
        let sliders = (45, 55);
        let mut state = Performance::default();
        // A stutter every two seconds in a game that otherwise runs well.
        for _ in 0..200 {
            assert_eq!(switches_after(&mut state, 8., 0, sliders, 0.5), None);
            assert_eq!(switches_after(&mut state, 110., 0, sliders, 1.5), None);
        }
        let slow = switches_after(&mut state, 40., 0, sliders, 60.).unwrap();
        assert!((3. ..3.2).contains(&slow), "{slow}");
        // Between the two sliders nothing moves.
        assert_eq!(switches_after(&mut state, 50., 0, sliders, 600.), None);
        let steady = switches_after(&mut state, 90., 0, sliders, 60.).unwrap();
        assert!((10. ..10.2).contains(&steady), "{steady}");
        // No reading: the window is not in front, or the first frame.
        assert_eq!(switches_after(&mut state, 0., 0, sliders, 60.), None);
        assert_eq!(switches_after(&mut state, f32::NAN, 0, sliders, 60.), None);
    }

    #[test]
    fn performance_mode_takes_a_cap_for_full_speed() {
        for cap in [10, 20, 30, 60, 75, 120] {
            let fps = cap as f32;
            let mut state = Performance::default();
            assert_eq!(switches_after(&mut state, fps, cap, (55, 75), 600.), None);
            // It can come back even when the slider is above the cap.
            state.engaged = true;
            assert!(switches_after(&mut state, fps, cap, (55, 75), 60.).is_some());
            let slow = fps.min(55.) * 0.8;
            assert!(switches_after(&mut state, slow, cap, (55, 75), 60.).is_some());
        }
    }

    #[test]
    fn performance_mode_settles_when_its_own_effects_slow_the_game() {
        // 40 FPS with the effects, 70 without: it can never be right for long.
        let mut state = Performance::default();
        let mut switches = 0;
        for _ in 0..20 * 60 * 60 {
            let fps = if state.engaged { 70. } else { 40. };
            let before = state.engaged;
            switches += u32::from(
                velyx_performance_step(&mut state, false, fps, 0, 0.05, 45, 55) != before,
            );
        }
        assert!((2..40).contains(&switches), "{switches} in an hour");
    }

    #[test]
    fn performance_mode_survives_crossed_sliders_and_can_be_forced() {
        let mut state = Performance::default();
        assert!(switches_after(&mut state, 60., 0, (80, 40), 60.).is_some());
        assert_eq!(switches_after(&mut state, 60., 0, (80, 40), 600.), None);
        let mut state = Performance::default();
        assert!(velyx_performance_step(
            &mut state, true, 240., 0, 0.05, 55, 75
        ));
        // Back to automatic, a fast game gets its effects back.
        assert!(switches_after(&mut state, 240., 0, (55, 75), 60.).is_some());
    }

    #[test]
    fn zoom_does_not_depend_on_frame_rate_or_number_of_fov_requests() {
        let step = |hz: i32| (0..hz).fold(0., |x, _| velyx_transition(x, 1., 1. / hz as f32, 4.));
        assert!((step(30) - step(144)).abs() < 0.00001);
        assert!((velyx_zoom(90., 3., 1.) - 30.).abs() < 0.001);
        assert_eq!(velyx_zoom(90., 3., 0.), 90.);
        assert_eq!(velyx_custom_fov(35., 100., false), 50.);
        assert_eq!(velyx_custom_fov(35., 100., true), 100.);
    }

    #[test]
    fn stream_filter_handles_formatting_and_ipv6() {
        use ChatAction::*;
        assert_eq!(filter_chat("§aÉ§bté", "one, été ,two", true), Hide);
        assert_eq!(
            filter_chat("hello [2001:db8::1]:19132", "", true),
            MaskAddress
        );
        assert_eq!(filter_chat("127.0.0.1:19132", "", true), MaskAddress);
        assert_eq!(filter_chat("IP=127.0.0.1:19132", "", true), MaskAddress);
        assert_eq!(filter_chat("discord.gg/example", "", false), Show);
        assert_eq!(filter_chat("score 1234 ...", "", true), Show);
    }
}
