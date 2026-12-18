//! Only validated coefficients enter the in-game renderer. The launcher
//! translates GLSL once, before the user saves their profile.
use serde::{Deserialize, Serialize};
use std::ffi::c_char;

pub const IDENTITY: [f32; 20] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0.,
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct JavaShader {
    pub name: String,
    pub matrix: [f32; 20],
    pub intensity: u8,
}

impl JavaShader {
    pub fn from_json(data: &str) -> Option<Self> {
        if data.len() > 1024 {
            return None;
        }
        let shader: Self = serde_json::from_str(data).ok()?;
        if shader.name.is_empty()
            || shader.name.len() > 128
            || shader.name.chars().any(char::is_control)
            || shader.intensity > 100
            || shader
                .matrix
                .iter()
                .any(|a| !a.is_finite() || a.abs() > 16.)
            || [3, 7, 11, 12, 13, 14, 15, 19]
                .iter()
                .any(|&i| shader.matrix[i] != IDENTITY[i])
        {
            return None;
        }
        Some(shader)
    }
    pub fn applied(&self) -> [f32; 20] {
        let t = f32::from(self.intensity) / 100.;
        std::array::from_fn(|i| IDENTITY[i] * (1. - t) + self.matrix[i] * t)
    }
}

/// # Safety
/// The caller supplies a readable byte span and a live output matrix.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_shader_load(
    data: *const c_char,
    len: usize,
    out: &mut [f32; 20],
) -> bool {
    *out = IDENTITY;
    if data.is_null() || len == 0 || len > 1024 {
        return false;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) };
    let Some(shader) = std::str::from_utf8(bytes)
        .ok()
        .and_then(JavaShader::from_json)
    else {
        return false;
    };
    *out = shader.applied();
    *out != IDENTITY
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_and_broken_effects_never_reuse_the_previous_profile() {
        let mut shader = JavaShader {
            name: "Blue".into(),
            matrix: IDENTITY,
            intensity: 50,
        };
        shader.matrix[10] = 0.5;
        let mut out = [0.; 20];
        let load = |s: &JavaShader, out: &mut [f32; 20]| {
            let doc = serde_json::to_string(s).unwrap();
            unsafe { velyx_shader_load(doc.as_ptr().cast(), doc.len(), out) }
        };
        assert!(load(&shader, &mut out));
        assert_eq!(out[10], 0.75);
        shader.intensity = 0;
        assert!(!load(&shader, &mut out));
        assert_eq!(out, IDENTITY);
        shader.intensity = 100;
        shader.matrix[15] = 0.;
        assert!(!load(&shader, &mut out));
        shader.matrix[15] = 1.;
        shader.matrix[1] = 100.;
        assert!(!load(&shader, &mut out));
        assert_eq!(out, IDENTITY);
    }
}
