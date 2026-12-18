//! Only validated coefficients or a fixed-size RGB cube enter the renderer.
//! No shader source, file paths or commands are stored in the user's profile.
use serde::{Deserialize, Serialize};
use std::ffi::c_char;

pub const IDENTITY: [f32; 20] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0.,
];
pub const EDGE: usize = 17;
pub const POINTS: usize = EDGE * EDGE * EDGE;
pub const MAX_PASSES: u8 = 8;
const MAX_PROFILE: usize = 32 * 1024;
const fn one() -> u8 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct JavaShader {
    pub name: String,
    pub matrix: [f32; 20],
    pub intensity: u8,
    #[serde(default = "one")]
    pub passes: u8,
    // ASCII makes the schema independent of JSON number formatting and keeps a
    // cube below 30 KiB. It is decoded on profile change, never during rendering.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lut: String,
}

/// Profiles vary red fastest. The renderer transposes the axes at Direct2D upload.
pub fn grid(i: usize) -> [f32; 3] {
    [i % EDGE, i / EDGE % EDGE, i / (EDGE * EDGE)].map(|x| x as f32 / (EDGE - 1) as f32)
}

fn byte(x: f32) -> u8 {
    (x * 255.).round().clamp(0., 255.) as u8
}

impl JavaShader {
    pub fn from_json(data: &str) -> Option<Self> {
        if data.len() > MAX_PROFILE {
            return None;
        }
        let shader: Self = serde_json::from_str(data).ok()?;
        if shader.name.trim().is_empty()
            || shader.name.len() > 128
            || shader.name.chars().any(char::is_control)
            || shader.intensity > 100
            || !(1..=MAX_PASSES).contains(&shader.passes)
            || shader
                .matrix
                .iter()
                .any(|a| !a.is_finite() || a.abs() > 16.)
            || [3, 7, 11, 12, 13, 14, 15, 19]
                .iter()
                .any(|&i| shader.matrix[i] != IDENTITY[i])
            || (!shader.lut.is_empty()
                && (shader.matrix != IDENTITY
                    || shader.lut.len() != POINTS * 6
                    || !shader.lut.as_bytes().iter().all(u8::is_ascii_hexdigit)))
        {
            return None;
        }
        Some(shader)
    }

    pub fn applied(&self) -> [f32; 20] {
        let t = f32::from(self.intensity) / 100.;
        std::array::from_fn(|i| IDENTITY[i] * (1. - t) + self.matrix[i] * t)
    }

    fn sample(&self, i: usize) -> [u8; 3] {
        let rgb = grid(i);
        let t = f32::from(self.intensity) / 100.;
        std::array::from_fn(|k| {
            let at = i * 6 + k * 2;
            let v = self
                .lut
                .get(at..at + 2)
                .and_then(|s| u8::from_str_radix(s, 16).ok());
            let Some(v) = v else { return byte(rgb[k]) };
            byte(rgb[k] * (1. - t) + f32::from(v) / 255. * t)
        })
    }

    /// Trilinear sampling mirrors the 8-bit Direct2D table for the preview.
    pub fn preview(&self, rgb: [u8; 3]) -> [u8; 3] {
        if self.intensity == 0 {
            return rgb;
        }
        if self.lut.is_empty() {
            let m = self.applied();
            return std::array::from_fn(|i| {
                let v = (0..3).fold(m[16 + i], |acc, j| {
                    acc + f32::from(rgb[j]) / 255. * m[j * 4 + i]
                });
                byte(v)
            });
        }
        Self::interpolate(rgb, |i| self.sample(i))
    }

    /// Decode the colour grid once per image instead of parsing eight
    /// hexadecimal samples for every pixel while dragging the slider.
    pub fn preview_sampler(&self) -> impl Fn([u8; 3]) -> [u8; 3] + '_ {
        let table = if self.lut.is_empty() || self.intensity == 0 {
            Vec::new()
        } else {
            (0..POINTS).map(|i| self.sample(i)).collect()
        };
        move |rgb| {
            if table.is_empty() {
                self.preview(rgb)
            } else {
                Self::interpolate(rgb, |i| table[i])
            }
        }
    }

    fn interpolate(rgb: [u8; 3], sample: impl Fn(usize) -> [u8; 3]) -> [u8; 3] {
        let p = rgb.map(|x| f32::from(x) * (EDGE - 1) as f32 / 255.);
        let mut result = [0.; 3];
        for corner in 0..8 {
            let mut weight = 1.;
            let mut index = 0;
            for (j, stride) in [1, EDGE, EDGE * EDGE].into_iter().enumerate() {
                let high = (corner >> j) & 1;
                weight *= if high == 1 {
                    p[j].fract()
                } else {
                    1. - p[j].fract()
                };
                index += ((p[j] as usize + high).min(EDGE - 1)) * stride;
            }
            for (v, c) in result.iter_mut().zip(sample(index)) {
                *v += weight * f32::from(c);
            }
        }
        result.map(|v| v.round() as u8)
    }
}

/// # Safety
/// Caller supplies a readable byte span and live, disjoint outputs. Result
/// 0 ignores both outputs, 1 selects the matrix and 2 selects the RGBA cube.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_shader_load(
    data: *const c_char,
    len: usize,
    out: &mut [f32; 20],
    cube: &mut [u8; POINTS * 4],
) -> u8 {
    *out = IDENTITY;
    if data.is_null() || len == 0 || len > MAX_PROFILE {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) };
    let Some(shader) = std::str::from_utf8(bytes)
        .ok()
        .and_then(JavaShader::from_json)
    else {
        return 0;
    };
    if shader.intensity == 0 {
        return 0;
    }
    if shader.lut.is_empty() {
        *out = shader.applied();
        return u8::from(*out != IDENTITY);
    }
    let mut changed = false;
    for (i, pixel) in cube.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let rgb = shader.sample(i);
        pixel[..3].copy_from_slice(&rgb);
        pixel[3] = 255;
        changed |= rgb != grid(i).map(byte);
    }
    if changed { 2 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn blue() -> JavaShader {
        let mut shader = JavaShader {
            name: "Blue".into(),
            matrix: IDENTITY,
            intensity: 50,
            lut: String::new(),
            passes: 1,
        };
        shader.matrix[10] = 0.5;
        shader
    }
    fn load(s: &JavaShader, out: &mut [f32; 20], cube: &mut [u8; POINTS * 4]) -> u8 {
        let doc = serde_json::to_string(s).unwrap();
        unsafe { velyx_shader_load(doc.as_ptr().cast(), doc.len(), out, cube) }
    }
    #[test]
    fn image_sampler_matches_individual_pixels() {
        let mut shader = blue();
        for nonlinear in [false, true] {
            if nonlinear {
                shader.matrix = IDENTITY;
                shader.lut = "ff00800070af".repeat(POINTS / 2) + "f0f0f0";
            }
            for intensity in [0, 25, 100] {
                shader.intensity = intensity;
                let sample = shader.preview_sampler();
                for a in 0..=255 {
                    let rgb = [a, 255 - a, 213];
                    assert_eq!(sample(rgb), shader.preview(rgb));
                }
            }
        }
    }

    #[test]
    fn disabled_and_broken_effects_never_reuse_the_previous_profile() {
        let mut shader = blue();
        let mut out = [0.; 20];
        let mut cube = [0; POINTS * 4];
        assert_eq!(load(&shader, &mut out, &mut cube), 1);
        assert_eq!(out[10], 0.75);
        assert_eq!(shader.preview([20, 40, 200]), [20, 40, 150]);
        shader.intensity = 0;
        assert_eq!(load(&shader, &mut out, &mut cube), 0);
        assert_eq!(out, IDENTITY);
        shader.intensity = 100;
        shader.matrix[15] = 0.;
        assert_eq!(load(&shader, &mut out, &mut cube), 0);
        shader.matrix[15] = 1.;
        shader.matrix[1] = 100.;
        assert_eq!(load(&shader, &mut out, &mut cube), 0);
        assert_eq!(out, IDENTITY);
    }
    #[test]
    fn legacy_matrix_and_sampled_cube_are_unambiguous() {
        let old = serde_json::json!({"matrix":blue().matrix, "name":"Blue","intensity":50});
        assert_eq!(JavaShader::from_json(&old.to_string()).unwrap(), blue());
        let mut out = [0.; 20];
        let mut cube = [0; POINTS * 4];
        let mut s = blue();
        s.lut = "ff0080".repeat(POINTS);
        assert_eq!(load(&s, &mut out, &mut cube), 0);
        s.matrix = IDENTITY;
        assert_eq!(load(&s, &mut out, &mut cube), 2);
        assert_eq!(&cube[..4], &[128, 0, 64, 255]);
        assert_eq!(&cube[16 * 4..17 * 4], &[255, 0, 64, 255]);
        assert_eq!(
            &cube[16 * EDGE * 4..16 * EDGE * 4 + 4],
            &[128, 128, 64, 255]
        );
        assert_eq!(s.preview([0, 255, 255]), [128, 128, 192]);
        s.intensity = 0;
        assert_eq!(load(&s, &mut out, &mut cube), 0);
        s.intensity = 100;
        s.lut.replace_range(..1, "z");
        assert_eq!(load(&s, &mut out, &mut cube), 0);
        s.lut.pop();
        assert_eq!(load(&s, &mut out, &mut cube), 0);
    }
}
