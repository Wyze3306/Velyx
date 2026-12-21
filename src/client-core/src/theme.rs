//! Velyx theme definitions and rendering policy. Visual limits apply only to
//! the resolved appearance and never modify the saved theme.
use serde_json::Value;
use std::ffi::{CStr, CString, c_char};

// Sparse version-1 theme documents in the order used by onboarding.
const BUILTINS: &CStr = cr##"[
    {
        "name": "Velyx",
        "colors": {
            "background": "#19182E", "backgroundDeep": "#110F22", "surface": "#24213D",
            "surfaceHover": "#2F2B4C", "border": "#393654", "accent": "#BCA6FF",
            "accentDeep": "#9279E9", "accentGlow": "#E1C3FF", "selected": "#423565",
            "text": "#F6F3FF", "textMuted": "#BCB8D6", "textDim": "#A9A3C9",
            "success": "#6FDDB0", "warning": "#FFC28A", "danger": "#FF8A92"
        },
        "description": "Lavender on midnight blue.",
        "shape": {"radius": 10.0, "panelRadius": 18.0}
    },
    {
        "name": "Velyx Light",
        "colors": {
            "background": "#F6F5FE", "backgroundDeep": "#E4E1F3", "surface": "#FFFFFF",
            "surfaceHover": "#F3F0FF", "border": "#E4E1F3", "accent": "#6242DA",
            "accentDeep": "#5134C0", "accentGlow": "#A68FFE", "selected": "#EDE8FF",
            "text": "#252144", "textMuted": "#67637F", "textDim": "#746F8E",
            "success": "#177554", "warning": "#9C4613", "danger": "#B82D45",
            "shadow": "#231D4226"
        },
        "description": "Violet on soft white.",
        "effects": {"panelOpacity": 0.98},
        "shape": {"radius": 10.0, "panelRadius": 18.0}
    },
    {
        "name": "Night",
        "colors": {
            "background": "#0A0B0D", "backgroundDeep": "#000000", "surface": "#121417",
            "surfaceHover": "#1E2126", "border": "#262A30", "accent": "#00F084",
            "accentDeep": "#00B464"
        },
        "description": "Darker and tighter, for PvP.",
        "shape": {"radius": 6.0, "panelRadius": 10.0},
        "effects": {"blur": false, "shadowSpread": 10.0}
    },
    {
        "name": "Contrast",
        "colors": {
            "background": "#000000", "backgroundDeep": "#000000", "surface": "#141414",
            "surfaceHover": "#2C2C2C", "border": "#FFFFFF", "accent": "#00FF8C",
            "accentDeep": "#00C86E", "text": "#FFFFFF", "textMuted": "#E0E0E0",
            "textDim": "#BEBEBE"
        },
        "description": "No animation, no blur, maximum contrast.",
        "shape": {"borderWidth": 2.0},
        "typography": {"scale": 1.15},
        "effects": {"blur": false, "shadows": false},
        "motion": {"speed": 0.0}
    }
]"##;

#[unsafe(no_mangle)]
pub extern "C" fn velyx_builtin_themes() -> *const c_char {
    BUILTINS.as_ptr()
}

// A theme file can be sparse. Use the same typed overlay as profiles, with
// the application's serialized defaults as its schema. In particular a
// mistyped property must not make every other installed theme fail to load.
fn resolve_theme(defaults: &[u8], bytes: &[u8]) -> Option<Value> {
    let mut result: Value = serde_json::from_slice(defaults).ok()?;
    let input: Value =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).ok()?;
    let object = input.as_object()?;
    if !result.is_object()
        || ["colors", "shape", "typography", "effects", "motion"]
            .iter()
            .any(|k| object.get(*k).is_some_and(|field| !field.is_object()))
        || object
            .get("name")
            .is_some_and(|s| s.as_str().is_none_or(|v| v.contains('\0')))
    {
        return None;
    }
    crate::overlay(&mut result, &input);
    result["formatVersion"] = Value::from(1);
    Some(result)
}

/// # Safety
/// The schema must be a NUL-terminated UTF-8 string and input must reference
/// len readable bytes. Free successful results using velyx_free_theme.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_resolve_theme(
    schema: *const c_char,
    input: *const u8,
    len: usize,
) -> *mut c_char {
    if schema.is_null() || input.is_null() || len > isize::MAX as usize {
        return std::ptr::null_mut();
    }
    std::panic::catch_unwind(|| {
        let defaults = unsafe { CStr::from_ptr(schema) }.to_bytes();
        let data = unsafe { std::slice::from_raw_parts(input, len) };
        let theme = resolve_theme(defaults, data)?;
        Some(CString::new(theme.to_string()).ok()?.into_raw())
    })
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// Pass null or one unreleased pointer from velyx_resolve_theme.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_free_theme(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}

// Matches ThemeLimits, in ThemeLayer order. Accessibility wins numeric
// conflicts, while an effect suppressed by any layer stays suppressed.
#[repr(C)]
#[derive(Default, Debug, PartialEq)]
pub struct Limits {
    no_blur: bool,
    no_shadows: bool,
    no_motion: bool,
    contrast: bool,
    thick_borders: bool,
    text_scale: f32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_theme_limits(layers: &[Limits; 3], out: &mut Limits) {
    *out = Limits {
        contrast: layers[2].contrast,
        ..Default::default()
    };
    for layer in layers {
        out.no_blur |= layer.no_blur;
        out.no_shadows |= layer.no_shadows;
        out.no_motion |= layer.no_motion;
        out.thick_borders |= layer.thick_borders;
        if layer.text_scale.is_finite() && layer.text_scale > 0. {
            out.text_scale = layer.text_scale;
        }
    }
}

/// Cycle the hue at the client's existing 36 degrees per second, keeping
/// saturation and brightness. The darker accent shares the same phase.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_theme_accent(rgba: &mut [f32; 4], ms: u64, speed: f32, deep: bool) {
    let [r, g, b, _] = *rgba;
    let peak = r.max(g).max(b);
    let saturation = if peak > 0. {
        (peak - r.min(g).min(b)) / peak
    } else {
        0.
    };
    let value = if deep { (peak - 0.18).max(0.) } else { peak };
    let hue = (ms as f32 * 0.036 * speed).rem_euclid(360.) / 60.;
    let c = value * saturation;
    let x = c * (1. - (hue % 2. - 1.).abs());
    let m = value - c;
    let [rr, gg, bb] = match hue as u32 {
        0 => [c, x, 0.],
        1 => [x, c, 0.],
        2 => [0., c, x],
        3 => [0., x, c],
        4 => [x, 0., c],
        _ => [c, 0., x],
    };
    *rgba = [rr + m, gg + m, bb + m, 1.];
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn luminance(color: &Value) -> f32 {
        let [r, g, b, _] = crate::rgba(color.as_str().unwrap()).unwrap();
        let linear = |channel: u8| {
            let v = f32::from(channel) / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    #[test]
    fn onboarding_palette_order_and_contrast() {
        let docs: Vec<Value> = serde_json::from_slice(BUILTINS.to_bytes()).unwrap();
        let names: Vec<_> = docs.iter().map(|d| d["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Velyx", "Velyx Light", "Night", "Contrast"]);
        for doc in &docs {
            let colors = &doc["colors"];
            for color in colors.as_object().unwrap().values() {
                assert!(crate::rgba(color.as_str().unwrap()).is_some());
            }
            let surface = luminance(&colors["surface"]);
            if colors["text"].is_string() {
                let text = luminance(&colors["text"]);
                assert!((text.max(surface) + 0.05) / (text.min(surface) + 0.05) >= 4.5);
            }
        }
        use crate::palette::{DARK, LIGHT};
        for (doc, look) in docs.iter().zip([DARK, LIGHT]) {
            for (field, color) in [
                ("background", look.bg),
                ("surface", look.panel),
                ("border", look.line),
                ("text", look.text),
                ("textMuted", look.muted),
                ("accent", look.accent),
                ("warning", look.warn),
                ("selected", look.selected),
            ] {
                assert_eq!(doc["colors"][field], format!("#{color:06X}"), "{field}");
            }
        }
        assert_eq!(docs[1]["colors"]["shadow"], "#231D4226");
        assert_eq!(docs[2]["effects"]["blur"], false);
        assert_eq!(docs[3]["motion"]["speed"], 0.);
    }

    #[test]
    fn import_keeps_valid_values_and_recovers_individual_bad_fields() {
        let schema = json!({
            "name":"Velyx","formatVersion":1,"motion":{"speed":1.0},
            "colors":{"accent":"#BCA6FFFF","shadow":"#00000096"},
            "effects":{"blur":true}
        })
        .to_string();
        let source = "\u{feff}".to_owned() + &json!({
            "name":"Crépuscule","formatVersion":78,"colors":{"accent":"#f0ab","shadow":"invalid"},
            "effects":{"blur":false},"motion":{"speed":1e140},"other":false
        })
        .to_string();
        let merged = resolve_theme(schema.as_bytes(), source.as_bytes()).unwrap();
        assert_eq!(merged["name"], "Crépuscule");
        assert_eq!(merged["formatVersion"], 1);
        assert_eq!(merged["colors"]["accent"], "#f0ab");
        assert_eq!(merged["colors"]["shadow"], "#00000096");
        assert_eq!(merged["effects"]["blur"], false);
        assert_eq!(merged["motion"]["speed"], 1.);
        assert!(merged.get("other").is_none());
        for malformed in [
            "",
            "[]",
            "null",
            r#"{"name":5}"#,
            r#"{"shape":[]}"#,
            r#"{"colors":true}"#,
        ] {
            assert!(resolve_theme(schema.as_bytes(), malformed.as_bytes()).is_none());
        }
    }

    #[test]
    fn multiple_temporary_limits_restore_independently() {
        assert_eq!(std::mem::size_of::<Limits>(), 12);
        assert_eq!(std::mem::offset_of!(Limits, text_scale), 8);
        let mut sources = [
            Limits {
                no_blur: true,
                no_motion: true,
                ..Default::default()
            },
            Limits {
                no_blur: true,
                no_shadows: true,
                ..Default::default()
            },
            Limits {
                contrast: true,
                thick_borders: true,
                text_scale: 1.3,
                ..Default::default()
            },
        ];
        let mut result = Limits::default();
        velyx_theme_limits(&sources, &mut result);
        assert!(result.no_blur && result.no_motion && result.no_shadows);
        assert!(result.contrast && result.thick_borders);
        assert_eq!(result.text_scale, 1.3);
        sources[0] = Limits::default();
        velyx_theme_limits(&sources, &mut result);
        assert!(result.no_blur && !result.no_motion && result.no_shadows);
        sources[2] = Limits::default();
        velyx_theme_limits(&sources, &mut result);
        assert_eq!(result, sources[1]);
        sources[1] = Limits::default();
        velyx_theme_limits(&sources, &mut result);
        assert_eq!(result, Limits::default());
    }

    #[test]
    fn animated_accents_preserve_saturation_and_have_the_same_phase() {
        let mut base = [0.5, 0.5, 1., 0.25];
        let mut deep = base;
        velyx_theme_accent(&mut base, 5000, 1., false);
        velyx_theme_accent(&mut deep, 5000, 1., true);
        let close =
            |a: [f32; 4], b: [f32; 4]| a.into_iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(close(base, [0.5, 1., 1., 1.]));
        assert!(close(deep, [0.41, 0.82, 0.82, 1.]));
        velyx_theme_accent(&mut base, 10_000, 1., false);
        assert!(close(base, [1., 0.5, 0.5, 1.]));
    }
}
