//! Profile data shared by the Windows client and the launcher.
mod animation;
mod chat;
mod features;
mod feedback;
mod graphics;
mod habits;
mod hud;
mod interface;
mod modules;
mod movement;
mod pacing;
pub mod palette;
mod profile_store;
mod settings;
pub mod shader;
mod sound;
mod theme;
mod utility;
mod verification;
use serde_json::Value;
use std::ffi::{CStr, CString, c_char};
use std::sync::LazyLock;

pub const PROFILES: [&str; 4] = ["Global", "PvP", "Performance", "Survival"];
pub static STARTERS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("../starters.json")).unwrap());

/// Parse the RGB, RGBA, RRGGBB and RRGGBBAA formats accepted by Bedrock profiles.
pub fn rgba(input: &str) -> Option<[u8; 4]> {
    let hex = input.strip_prefix('#').unwrap_or(input);
    if !matches!(hex.len(), 3 | 4 | 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let width = if hex.len() <= 4 { 1 } else { 2 };
    let mut result = [255; 4];
    for (out, digits) in result.iter_mut().zip(hex.as_bytes().chunks_exact(width)) {
        let n = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
        *out = if width == 1 { n * 17 } else { n };
    }
    Some(result)
}

/// Use the actual registered modules as the schema, including constructor overrides
/// for individual HUD elements. A partial profile never inherits the previous one.
pub fn resolve(defaults: &Value, profile: &Value) -> Option<Value> {
    let saved = profile.as_object()?;
    let mut resolved = defaults.as_object()?.clone();
    for (id, module) in &mut resolved {
        if !module.is_object() {
            return None;
        }
        module["enabled"] = Value::Bool(false);
        if let Some(value) = saved.get(id) {
            overlay(module, value);
        }
        // Transient binds cannot be down at startup or after a profile switch.
        if matches!(module["keybind"]["mode"].as_i64(), Some(1 | 2)) {
            module["enabled"] = Value::Bool(false);
        }
    }
    Some(Value::Object(resolved))
}

fn overlay(target: &mut Value, input: &Value) {
    match (target, input) {
        (Value::Object(fields), Value::Object(data)) => {
            let bind = fields.contains_key("key") && fields.contains_key("mode");
            for (key, value) in fields {
                let Some(new) = data.get(key) else { continue };
                if bind
                    && ((key == "key" && !matches!(new.as_u64(), Some(0..=255)))
                        || (key == "mode" && !matches!(new.as_u64(), Some(0..=2))))
                {
                    continue;
                }
                overlay(value, new);
            }
        }
        (Value::Number(n), Value::Number(v)) => {
            if n.is_f64() && v.as_f64().is_some_and(|x| (x as f32).is_finite())
                || !n.is_f64() && v.as_i64().is_some_and(|x| i32::try_from(x).is_ok())
            {
                *n = v.clone();
            }
        }
        (Value::Bool(b), Value::Bool(v)) => *b = *v,
        (Value::String(s), Value::String(v)) => {
            if s.starts_with('#') && rgba(s).is_some() && rgba(v).is_none() {
                return;
            }
            s.clone_from(v);
        }
        _ => {}
    }
}

// Only UTF-8 JSON crosses the C boundary. Every allocation is released by
// the runtime that created it, even in a statically linked MSVC build.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_starters() -> *const c_char {
    concat!(include_str!("../starters.json"), "\0")
        .as_ptr()
        .cast()
}

/// # Safety
/// Both arguments must remain valid, NUL-terminated strings for this call.
/// Free the result with velyx_free_profile. Null denotes an invalid document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_resolve_profile(
    defaults: *const c_char,
    saved: *const c_char,
) -> *mut c_char {
    let parse = |s: *const c_char| {
        if s.is_null() {
            return None;
        }
        serde_json::from_slice(unsafe { CStr::from_ptr(s) }.to_bytes()).ok()
    };
    std::panic::catch_unwind(|| {
        let v = resolve(&parse(defaults)?, &parse(saved)?)?;
        Some(CString::new(v.to_string()).ok()?.into_raw())
    })
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// The pointer must be null or an unreleased result of velyx_resolve_profile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_free_profile(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sparse_profile_restores_original_defaults() {
        let d = json!({"clock":{"enabled":true, "settings":{"position":{"x":0.4,"y":0.1}}},
                       "fps":{"enabled":true,"settings":{"size":12}}});
        let r = resolve(
            &d,
            &json!({"clock":{"enabled":true, "settings":{"position":{"x":0.2}}}}),
        )
        .unwrap();
        assert_eq!(r["clock"]["settings"]["position"], json!({"x":0.2,"y":0.1}));
        assert_eq!(r["fps"]["enabled"], false);
        assert_eq!(r["fps"]["settings"]["size"], 12);
    }

    #[test]
    fn malformed_fields_and_pressed_keys_do_not_survive_import() {
        let d = json!({"zoom":{"keybind":{"mode":1,"key":67},"settings":{"amount":2.5}}});
        let p = json!({"zoom":{"enabled":true,"keybind":{"key":99999999999_i64},"settings":{"amount":"oops"}}});
        let r = resolve(&d, &p).unwrap();
        assert_eq!(r["zoom"]["enabled"], false);
        assert_eq!(r["zoom"]["keybind"]["key"], 67);
        assert_eq!(r["zoom"]["settings"]["amount"], 2.5);
        assert!(resolve(&d, &json!([])).is_none());
    }

    #[test]
    fn colors_and_invalid_shortcuts_are_consistent_with_the_editor() {
        assert_eq!(rgba("#abc"), Some([170, 187, 204, 255]));
        assert_eq!(rgba("4567"), Some([68, 85, 102, 119]));
        assert_eq!(rgba("#112233"), Some([17, 34, 51, 255]));
        assert_eq!(rgba("10203040"), Some([16, 32, 48, 64]));
        assert_eq!(rgba("#x100"), None);
        let defaults =
            json!({"a":{"keybind":{"mode":0,"key":32},"settings":{"color":"#ABCDEF00"}}});
        let data = json!({"a":{"keybind":{"mode":-1,"key":256},"settings":{"color":"invalid"}}});
        let out = resolve(&defaults, &data).unwrap();
        assert_eq!(out["a"]["keybind"], defaults["a"]["keybind"]);
        assert_eq!(out["a"]["settings"], defaults["a"]["settings"]);
    }

    #[test]
    fn original_starter_layouts_and_ffi() {
        let profiles: Value =
            unsafe { serde_json::from_slice(CStr::from_ptr(velyx_starters()).to_bytes()).unwrap() };
        assert_eq!(profiles, *STARTERS);
        for (name, count) in PROFILES.into_iter().zip([5, 16, 5, 9]) {
            assert_eq!(profiles[name]["modules"].as_object().unwrap().len(), count);
        }
        unsafe {
            let out = velyx_resolve_profile(c"{}".as_ptr(), c"{}".as_ptr());
            assert_eq!(CStr::from_ptr(out).to_bytes(), b"{}");
            velyx_free_profile(out);
            assert!(velyx_resolve_profile(std::ptr::null(), c"{}".as_ptr()).is_null());
        }
    }
}
