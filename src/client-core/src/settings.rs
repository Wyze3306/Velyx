//! Settings, shortcuts and HUD layout shared by the native module adapters.
//! No callbacks across the ABI. Evaluate a key once on the input thread, then
//! apply its command against the latest state on the render thread.
use std::ffi::c_char;

const TOGGLE: i32 = 0;
const HOLD: i32 = 1;
const ONCE: i32 = 2;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
#[repr(C)]
pub struct Binding {
    key: i32,
    ctrl: bool,
    shift: bool,
    alt: bool,
    mode: i32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Stroke {
    key: i32,
    ctrl: bool,
    shift: bool,
    alt: bool,
    down: bool,
    repeat: bool,
    typing: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum Command {
    Pass,
    Consume,
    Toggle,
    Once,
    Enable,
    Disable,
}

/// Validate before narrowing. A very large JSON number must never wrap to a
/// different virtual key or an invalid native enum value.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_setting_bind(
    key: f64,
    mode: f64,
    ctrl: bool,
    shift: bool,
    alt: bool,
    fallback: Binding,
) -> Binding {
    if key.fract() != 0.0
        || !(0.0..=255.0).contains(&key)
        || mode.fract() != 0.0
        || !(0.0..=2.0).contains(&mode)
    {
        return fallback;
    }
    Binding {
        key: key as i32,
        mode: mode as i32,
        ctrl,
        shift,
        alt,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_setting_number(
    value: f64,
    fallback: f64,
    min: f64,
    max: f64,
    integral: bool,
) -> f64 {
    let (lo, hi) = if integral {
        (
            min.max(i32::MIN as f64).ceil(),
            max.min(i32::MAX as f64).floor(),
        )
    } else {
        (min.max(f32::MIN as f64), max.min(f32::MAX as f64))
    };
    if lo > hi || !min.is_finite() || !max.is_finite() {
        return fallback;
    }
    let valid = value.is_finite() && (!integral || value.fract() == 0.0);
    (if valid { value } else { fallback }).clamp(lo, hi)
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Label {
    bytes: *const u8,
    len: usize,
}

impl Label {
    // All label buffers are borrowed for a single call, never stored.
    unsafe fn text(&self) -> Option<&str> {
        if self.len == 0 {
            return Some("");
        }
        if self.bytes.is_null() || self.len > isize::MAX as usize {
            return None;
        }
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(self.bytes, self.len) }).ok()
    }
}

/// # Safety
/// Non-empty labels must reference readable bytes for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_setting_colour(label: Label, out: &mut [u8; 4]) -> bool {
    if let Some(rgba) = unsafe { label.text() }.and_then(crate::rgba) {
        *out = rgba;
        true
    } else {
        false
    }
}

fn character_key(key: i32) -> bool {
    // Space, digits, letters, numeric keypad and Win32 OEM punctuation keys.
    matches!(key, 0x20 | 0x30..=0x39 | 0x41..=0x5a | 0x60..=0x6f |
        0xba..=0xc0 | 0xdb..=0xdf | 0xe2)
}

fn matches_modifiers(bind: Binding, key: Stroke) -> bool {
    // A modifier used as the main key is necessarily down at press time.
    (matches!(key.key, 0x11 | 0xa2 | 0xa3) || key.ctrl == bind.ctrl)
        && (matches!(key.key, 0x10 | 0xa0 | 0xa1) || key.shift == bind.shift)
        && (matches!(key.key, 0x12 | 0xa4 | 0xa5) || key.alt == bind.alt)
}

/// Fallback for builds that cannot identify the current screen.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_chat_state(open: bool, chat: Binding, event: Stroke) -> bool {
    if !event.down || event.repeat {
        return open;
    }
    match event.key {
        0x0d | 0x1b => false,
        key if key != 0 && key == chat.key && matches_modifiers(chat, event) => true,
        _ => open,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_key_command(bind: Binding, event: Stroke, shortcut: bool) -> Command {
    if bind.key == 0 || bind.key != event.key {
        return Command::Pass;
    }
    if !shortcut && !event.down && bind.mode == HOLD {
        // Releasing Ctrl or opening chat first cannot leave a key held.
        return Command::Disable;
    }
    if !matches_modifiers(bind, event)
        || (event.typing && !bind.ctrl && !bind.alt && character_key(bind.key))
    {
        return Command::Pass;
    }
    if shortcut {
        return if event.down && !event.repeat {
            Command::Once
        } else {
            Command::Pass
        };
    }
    match bind.mode {
        HOLD => Command::Enable,
        TOGGLE | ONCE if !event.down || event.repeat => Command::Consume,
        TOGGLE => Command::Toggle,
        ONCE => Command::Once,
        _ => Command::Pass,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_toggle_target(command: Command, current: bool) -> bool {
    match command {
        Command::Toggle => !current,
        Command::Enable | Command::Once => true,
        Command::Disable => false,
        Command::Consume | Command::Pass => current,
    }
}

/// Interface state never belongs to the profile. A temporary shortcut cannot
/// begin a session pressed, even when an older profile has enabled=true.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_profile_enabled(interface: bool, mode: i32, enabled: bool) -> i32 {
    if interface {
        -1
    } else {
        i32::from(enabled && mode == TOGGLE)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_module_scope(interface: bool, scope: i32) -> bool {
    match scope {
        0 => !interface,
        1 => interface,
        2 => true,
        _ => false,
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Availability {
    safe_mode: bool,
    essential: bool,
    waiting: bool,
    needs_game: bool,
    reachable: bool,
    active: bool,
    player: bool,
    needs_entities: bool,
    actors: bool,
    entities_active: bool,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_allow_module(safe_mode: bool, essential: bool) -> bool {
    !safe_mode || essential
}

/// Null means ready. These strings are translation keys with static lifetime.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_module_reason(s: Availability) -> *const c_char {
    if !velyx_allow_module(s.safe_mode, s.essential) {
        c"Safe mode, after the client crashed twice".as_ptr()
    } else if s.waiting {
        c"Waiting for ".as_ptr()
    } else if s.needs_game && !s.reachable {
        c"Needs a signature pack for this build of the game".as_ptr()
    } else if s.needs_game && !s.active {
        c"Waiting for the game".as_ptr()
    } else if s.needs_game && !s.player {
        c"The pack finds the game but not the player: no localPlayer offset yet".as_ptr()
    } else if s.needs_entities && !s.actors {
        c"The pack finds the game but nothing in it: no entity offsets yet".as_ptr()
    } else if s.needs_entities && !s.entities_active {
        c"Waiting for the game".as_ptr()
    } else {
        std::ptr::null()
    }
}

// Search without constructing lowercase copies of 900+ names for each key.
fn folded(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'À' | 'Â' | 'Ä' => 'a',
        'ç' | 'Ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'î' | 'ï' | 'Î' | 'Ï' => 'i',
        'ô' | 'ö' | 'Ô' | 'Ö' => 'o',
        'ù' | 'û' | 'ü' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ÿ' | 'Ÿ' => 'y',
        _ => c.to_ascii_lowercase(),
    }
}

fn score(query: &str, target: &str) -> Option<i32> {
    let mut desired = query.chars().map(folded);
    let Some(mut next) = desired.next() else {
        return Some(0);
    };
    let mut total = 0_i32;
    let mut previous = ' ';
    let mut contiguous = false;
    let mut chars = target.chars();
    for (index, c) in chars.by_ref().enumerate() {
        let boundary = matches!(previous, ' ' | '_' | '-' | '.')
            || previous.is_ascii_lowercase() && c.is_ascii_uppercase();
        previous = c;
        if folded(c) != next {
            total = total.saturating_sub(1);
            contiguous = false;
            continue;
        }
        total = total.saturating_add(
            10 + 25 * i32::from(index == 0) + 15 * i32::from(boundary) + 12 * i32::from(contiguous),
        );
        contiguous = true;
        match desired.next() {
            Some(wanted) => next = wanted,
            None => return Some(total.saturating_sub(i32::try_from(chars.count()).ok()?)),
        }
    }
    None
}

/// # Safety
/// Both labels must reference readable bytes for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_match_score(query: Label, target: Label, weight: i32) -> i32 {
    let (Some(query), Some(target)) = (unsafe { query.text() }, unsafe { target.text() }) else {
        return -1;
    };
    score(query, target).map_or(-1, |s| s.saturating_add(weight).max(-1))
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
#[repr(C)]
pub struct Point {
    x: f32,
    y: f32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Placement {
    position: Point,
    corner: Point,
    anchor: i32,
}

impl Point {
    fn valid(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    fn clamped(self) -> Self {
        Self {
            x: self.x.clamp(0.0, 1.0),
            y: self.y.clamp(0.0, 1.0),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_setting_position(value: Point, fallback: Point) -> Point {
    if value.valid() {
        value.clamped()
    } else {
        fallback
    }
}

fn pivot(anchor: i32) -> Point {
    let index = if (0..9).contains(&anchor) { anchor } else { 0 };
    Point {
        x: (index % 3) as f32 * 0.5,
        y: (index / 3) as f32 * 0.5,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_corner(
    position: Point,
    size: Point,
    screen: Point,
    anchor: i32,
) -> Point {
    let origin = pivot(anchor);
    Point {
        x: position.x * screen.x - size.x * origin.x,
        y: position.y * screen.y - size.y * origin.y,
    }
}

fn nearest(fraction: f32) -> i32 {
    if fraction < 0.33 {
        0
    } else if fraction < 0.67 {
        1
    } else {
        2
    }
}

/// The editor drags the top-left corner, while profiles store a fraction at
/// the chosen pivot. A negative anchor recomputes the nearest row and column.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_place(
    corner: Point,
    size: Point,
    screen: Point,
    anchor: i32,
) -> Placement {
    if !corner.valid() || !size.valid() || !screen.valid() || screen.x <= 0.0 || screen.y <= 0.0 {
        return Placement {
            position: Point::default(),
            corner,
            anchor: -1,
        };
    }
    let anchor = if anchor < 0 {
        nearest((corner.x + size.x * 0.5) / screen.x)
            + 3 * nearest((corner.y + size.y * 0.5) / screen.y)
    } else {
        anchor
    };
    let origin = pivot(anchor);
    let position = Point {
        x: (corner.x + size.x * origin.x) / screen.x,
        y: (corner.y + size.y * origin.y) / screen.y,
    }
    .clamped();
    Placement {
        position,
        corner: velyx_hud_corner(position, size, screen, anchor),
        anchor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: i32) -> Stroke {
        Stroke {
            key,
            down: true,
            ..Stroke::default()
        }
    }

    fn bind(key: i32, mode: i32) -> Binding {
        Binding {
            key,
            mode,
            ..Binding::default()
        }
    }

    #[test]
    fn typed_settings_reject_wrapping_and_invalid_coordinates() {
        let old = bind(67, HOLD);
        for bad in [-1., 256., 4_294_967_361., 15.5, f64::NAN] {
            assert_eq!(velyx_setting_bind(bad, 0., true, true, true, old), old);
        }
        assert_eq!(velyx_setting_bind(1., 3., true, false, false, old), old);
        assert_eq!(
            velyx_setting_bind(75., 2., true, false, false, old),
            Binding {
                ctrl: true,
                ..bind(75, ONCE)
            }
        );
        assert_eq!(velyx_setting_number(f64::NAN, 3., 0., 5., false), 3.);
        assert_eq!(velyx_setting_number(4.5, 3., 0., 5., true), 3.);
        assert_eq!(velyx_setting_number(1e97, 3., 0., 5., true), 5.);
        assert_eq!(velyx_setting_number(-2., 1., 0.4, 3., false), 0.4);
        let old = Point { x: 0.3, y: 0.8 };
        assert_eq!(
            velyx_setting_position(
                Point {
                    x: 0.1,
                    y: f32::INFINITY
                },
                old
            ),
            old
        );
        assert_eq!(
            velyx_setting_position(Point { x: 5., y: -1. }, old),
            Point { x: 1., y: 0. }
        );
    }

    #[test]
    fn chat_preserves_text_but_permits_explicit_shortcuts() {
        let letter = key(84);
        let chat = bind(84, TOGGLE);
        assert!(velyx_chat_state(false, chat, letter));
        assert!(!velyx_chat_state(true, chat, key(0x1b)));
        assert!(!velyx_chat_state(true, chat, key(0x0d)));
        let typing = Stroke {
            typing: true,
            ..letter
        };
        assert_eq!(velyx_key_command(chat, typing, false), Command::Pass);
        assert_eq!(velyx_key_command(chat, typing, true), Command::Pass);
        let shortcut = Binding { ctrl: true, ..chat };
        let chord = Stroke {
            ctrl: true,
            ..typing
        };
        assert_eq!(velyx_key_command(shortcut, chord, true), Command::Once);
        assert_eq!(
            velyx_key_command(
                shortcut,
                Stroke {
                    repeat: true,
                    ..chord
                },
                true
            ),
            Command::Pass
        );
    }

    #[test]
    fn releases_never_stick_and_two_taps_cancel_before_a_frame() {
        let alt = bind(0x12, HOLD);
        assert_eq!(
            velyx_key_command(
                alt,
                Stroke {
                    alt: true,
                    ..key(0x12)
                },
                false
            ),
            Command::Enable
        );
        let hold = Binding {
            ctrl: true,
            ..bind(67, HOLD)
        };
        assert_eq!(velyx_key_command(hold, key(67), false), Command::Pass);
        let released = Stroke {
            down: false,
            typing: true,
            ..key(67)
        };
        assert_eq!(velyx_key_command(hold, released, false), Command::Disable);
        for mode in [TOGGLE, ONCE] {
            let press = key(67);
            assert_eq!(
                velyx_key_command(
                    bind(67, mode),
                    Stroke {
                        repeat: true,
                        ..press
                    },
                    false
                ),
                Command::Consume
            );
        }
        let tap = velyx_key_command(bind(67, TOGGLE), key(67), false);
        assert!(!velyx_toggle_target(tap, velyx_toggle_target(tap, false)));
    }

    #[test]
    fn scope_skips_interface_state_and_temporary_bindings() {
        assert_eq!(velyx_profile_enabled(true, TOGGLE, true), -1);
        assert_eq!(velyx_profile_enabled(false, TOGGLE, true), 1);
        for mode in [ONCE, HOLD] {
            assert_eq!(velyx_profile_enabled(false, mode, true), 0);
        }
        for interface in [true, false] {
            assert_eq!(velyx_module_scope(interface, 0), !interface);
            assert_eq!(velyx_module_scope(interface, 1), interface);
            assert!(velyx_module_scope(interface, 2));
        }
    }

    #[test]
    fn safe_mode_and_dependencies_keep_their_priority() {
        let mut state = Availability {
            safe_mode: true,
            waiting: true,
            needs_game: true,
            ..Default::default()
        };
        let reason = |s| unsafe { std::ffi::CStr::from_ptr(velyx_module_reason(s)) };
        assert_eq!(reason(state), c"Safe mode, after the client crashed twice");
        state.essential = true;
        assert_eq!(reason(state), c"Waiting for ");
        state.waiting = false;
        assert_eq!(
            reason(state),
            c"Needs a signature pack for this build of the game"
        );
        state.reachable = true;
        assert_eq!(reason(state), c"Waiting for the game");
        state.active = true;
        state.player = true;
        assert!(velyx_module_reason(state).is_null());
        state.needs_entities = true;
        assert!(!velyx_module_reason(state).is_null());
    }

    #[test]
    fn search_honours_word_boundaries_and_french_accents() {
        assert_eq!(score("fps", "FPS"), Some(94));
        assert_eq!(score("Écr", "écran"), score("ecr", "ecran"));
        assert_eq!(score("viseur", "FOV"), None);
        assert!(score("vi", "Viseur") > score("vi", "Avis"));
    }

    #[test]
    fn corner_does_not_jump_when_anchor_changes() {
        let screen = Point { x: 800., y: 600. };
        let size = Point { x: 80., y: 60. };
        let corner = Point { x: 610., y: 470. };
        for anchor in 0..9 {
            let dropped = velyx_hud_place(corner, size, screen, anchor);
            let restored = velyx_hud_place(dropped.corner, size, screen, -1);
            assert_eq!(restored.anchor, 8);
            assert!((restored.corner.x - corner.x).abs() < 0.001);
            assert!((restored.corner.y - corner.y).abs() < 0.001);
        }
        assert_eq!(
            velyx_hud_place(corner, size, Point::default(), 0).anchor,
            -1
        );
    }
}
