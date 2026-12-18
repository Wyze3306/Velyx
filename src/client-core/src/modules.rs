//! Game-independent decisions for the native event adapters.
use std::net::{IpAddr, SocketAddr};

#[unsafe(no_mangle)]
pub extern "C" fn velyx_performance_active(
    engaged: bool,
    always: bool,
    fps: f32,
    start: i32,
    stop: i32,
) -> bool {
    if always {
        return true;
    }
    if !fps.is_finite() || fps <= 0. {
        return engaged;
    }
    // Even crossed slider values must not toggle the effects every frame.
    if engaged {
        fps <= stop.max(start.saturating_add(1)) as f32
    } else {
        fps < start as f32
    }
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

    #[test]
    fn performance_hysteresis_survives_crossed_thresholds() {
        let mut active = false;
        for (fps, expected) in [(0., false), (54., true), (65., true), (76., false)] {
            active = velyx_performance_active(active, false, fps, 55, 75);
            assert_eq!(active, expected);
        }
        for _ in 0..6 {
            active = velyx_performance_active(active, false, 60., 80, 40);
            assert!(active);
        }
        assert!(velyx_performance_active(false, true, 240., 55, 75));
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
