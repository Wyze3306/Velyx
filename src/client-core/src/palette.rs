//! The colours and the landscape shared by the launcher and the in-game menu.
//! Both read them from here, so one cannot drift away from the other.

/// Colours are 0xRRGGBB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg: u32,
    pub panel: u32,
    pub line: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub warn: u32,
    pub selected: u32,
    pub on_accent: u32,
}

pub const DARK: Palette = Palette {
    bg: 0x19182e,
    panel: 0x24213d,
    line: 0x393654,
    text: 0xf6f3ff,
    muted: 0xbcb8d6,
    accent: 0xbca6ff,
    warn: 0xffc28a,
    selected: 0x423565,
    on_accent: 0x241948,
};

pub const LIGHT: Palette = Palette {
    bg: 0xf6f5fe,
    panel: 0xffffff,
    line: 0xe4e1f3,
    text: 0x252144,
    muted: 0x67637f,
    accent: 0x6242da,
    warn: 0x9c4613,
    selected: 0xede8ff,
    on_accent: 0xffffff,
};

pub const SCENE_WIDTH: usize = 240;
pub const SCENE_HEIGHT: usize = 44;

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0., 1.);
    let channel = |shift: u32| {
        let a = (a >> shift & 255) as f32;
        let b = (b >> shift & 255) as f32;
        ((a + (b - a) * t) as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// A small pixel-art panorama, one opaque 0xRRGGBB value per pixel.
pub fn scene(dark: bool) -> Vec<u32> {
    const W: usize = SCENE_WIDTH;
    const H: usize = SCENE_HEIGHT;
    let mut scene = vec![0; W * H];
    let shade = |day, night| if dark { night } else { day };
    let top = shade(0x9d9afa, 0x231e5b);
    let horizon = shade(0xffc7ba, 0xb06ba7);
    let sun = shade(0xfff7ce, 0xffeff2);
    for y in 0..H {
        for x in 0..W {
            let d = ((x as f32 - 176.).powi(2) + (y as f32 - 16.).powi(2)).sqrt();
            let sky = mix(top, horizon, y as f32 / 26.);
            scene[x + y * W] = if d < 7. {
                sun
            } else {
                mix(
                    sky,
                    shade(0xffdfae, 0xf3cbff),
                    (1. - d / 31.).max(0.).powi(2),
                )
            };
        }
    }
    for i in 0..23 {
        let x = 97 + (i * 37 + 3) % 140;
        let y = 2 + (i * i + 3 * i) % 17;
        let c = mix(scene[x + y * W], 0xffffff, 0.8);
        scene[x + y * W] = c;
        if i % 5 == 1 {
            for (dx, dy) in [(0, 1), (1, 0), (2, 1), (1, 2)] {
                scene[(x + dx - 1) + (y + dy - 1) * W] = c;
            }
        }
    }
    for (x, y) in [(112, 11), (153, 6), (189, 14), (215, 4), (136, 15)] {
        for (start, width, height) in [(0, 24, 1), (3, 17, 2), (6, 6, 3), (10, 6, 4)] {
            for j in 0..height {
                for k in 0..width {
                    let p = x + start + k + (y - j) * W;
                    scene[p] = mix(
                        scene[p],
                        shade(0xffefe3, 0xceacfa),
                        if dark { 0.17 } else { 0.45 },
                    );
                }
            }
        }
    }
    // Terraces, pine silhouettes and a band of reflected sky in the valley.
    for x in 0..W {
        let t = (x / 2 * 2) as f32;
        let ridge =
            25. + (t * 0.18).sin() * 3. + (t * 0.39).cos() * 1.7 - ((t - 145.) * 0.1).cos() * 3.;
        let hills = 31. + (t * 0.084).sin() * 5. + (t * 0.22).sin() * 2.2;
        for y in ridge as usize..H {
            scene[x + y * W] = if y >= 32 {
                if (x + 3 * y) % 19 < 8 && x.abs_diff(176) < y - 21 {
                    shade(0xffdebf, 0xe7a1dd)
                } else {
                    shade(0xc0adf5, 0x7458a3)
                }
            } else if y >= hills as usize {
                shade(0x8e78cf, 0x493782)
            } else {
                shade(0xd295c6, 0x805595)
            };
        }
    }
    for (i, color) in [shade(0x7962bf, 0x3e3376), shade(0x514599, 0x272450)]
        .into_iter()
        .enumerate()
    {
        for x in 99..W {
            let t = (x / 3 * 3) as f32;
            let y = (36. + (t * 0.125).cos() * 4. + ((t - 176.) * 0.07).cos() * 6. + i as f32 * 4.)
                as usize;
            for k in y..H {
                scene[x + k * W] = if k < y + 2 && i == 1 {
                    shade(0x9576dd, 0x5c4ba2)
                } else {
                    color
                };
            }
            if ((x * 37 + 11 * i) % 17 < 3) && y < 39 && x < 237 {
                let height = 5 + (x * 7 + 4 * i) % 10;
                for k in 0..height {
                    let w = (k / 3).min(3);
                    for sx in x - w..=x + w {
                        if k + 2 < height || sx == x {
                            scene[sx + (y - height + k + 2) * W] = color;
                        }
                    }
                }
            }
        }
    }
    let base = shade(0xece6ff, 0x322c5c);
    for y in 0..H {
        for x in 0..151 {
            let t = ((x as f32 - 65.) / 86.).clamp(0., 1.);
            let p = x + y * W;
            scene[p] = mix(base, scene[p], t * t * (3. - 2. * t));
        }
    }
    scene
}

/// Fill 240 x 44 premultiplied BGRA pixels, the format Direct2D uploads.
/// The logo as coverage only, `side` pixels square, cropped to its drawing.
///
/// The source is a large picture shown at the size of an icon. Averaging every source
/// pixel keeps its edges smooth, and its faces keep the opacity that tells them apart.
pub fn logo_mask(pixels: &[u8], width: usize, height: usize, side: usize) -> Option<Vec<u8>> {
    if side == 0 || width == 0 || height == 0 || pixels.len() != width * height * 4 {
        return None;
    }
    let alpha = |x: usize, y: usize| pixels[(y * width + x) * 4 + 3];
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for y in 0..height {
        for x in 0..width {
            if alpha(x, y) > 16 {
                left = left.min(x);
                right = right.max(x + 1);
                top = top.min(y);
                bottom = bottom.max(y + 1);
            }
        }
    }
    if left >= right || top >= bottom {
        return None;
    }
    let span = (right - left).max(bottom - top) as f32 * 1.04;
    let origin_x = (left + right) as f32 / 2. - span / 2.;
    let origin_y = (top + bottom) as f32 / 2. - span / 2.;
    let step = span / side as f32;
    // Length shared by the output cell and one source pixel.
    let overlap = |start: f32, index: i32| {
        ((start + step).min(index as f32 + 1.) - start.max(index as f32)).max(0.)
    };
    let mut mask = Vec::with_capacity(side * side);
    for row in 0..side {
        let y0 = origin_y + row as f32 * step;
        for column in 0..side {
            let x0 = origin_x + column as f32 * step;
            let mut sum = 0.;
            for y in y0.floor().max(0.) as i32..((y0 + step).ceil() as i32).min(height as i32) {
                for x in x0.floor().max(0.) as i32..((x0 + step).ceil() as i32).min(width as i32) {
                    sum += alpha(x as usize, y as usize) as f32 * overlap(x0, x) * overlap(y0, y);
                }
            }
            mask.push((sum / (step * step)).round().min(255.) as u8);
        }
    }
    Some(mask)
}

/// # Safety
/// `pixels` holds `width * height` four-byte pixels with their coverage last, and
/// `out` has room for `side * side` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_logo_mask(
    pixels: *const u8,
    width: u32,
    height: u32,
    side: u32,
    out: *mut u8,
) -> bool {
    if pixels.is_null() || out.is_null() {
        return false;
    }
    let (width, height, side) = (width as usize, height as usize, side as usize);
    let pixels = unsafe { std::slice::from_raw_parts(pixels, width * height * 4) };
    let Some(mask) = logo_mask(pixels, width, height, side) else {
        return false;
    };
    unsafe { std::slice::from_raw_parts_mut(out, side * side) }.copy_from_slice(&mask);
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_menu_scene(dark: bool, out: &mut [u32; SCENE_WIDTH * SCENE_HEIGHT]) {
    for (pixel, rgb) in out.iter_mut().zip(scene(dark)) {
        *pixel = 0xff00_0000 | rgb;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_native_scene_is_opaque_and_differs_between_modes() {
        let mut day = [0; SCENE_WIDTH * SCENE_HEIGHT];
        let mut night = day;
        velyx_menu_scene(false, &mut day);
        velyx_menu_scene(true, &mut night);
        assert!(day.iter().chain(&night).all(|p| p >> 24 == 255));
        // The left side stays flat, since the title is written on it.
        assert_eq!((day[0], night[0]), (0xffece6ff, 0xff322c5c));
        assert_ne!(day[200], night[200]);
    }

    #[test]
    fn the_logo_is_cropped_and_keeps_its_shades() {
        // Two faces side by side in the middle of a much larger picture.
        let mut pixels = vec![0; 64 * 64 * 4];
        for y in 16..48 {
            for x in 16..48 {
                pixels[(y * 64 + x) * 4 + 3] = if x < 32 { 255 } else { 140 };
            }
        }
        let mask = logo_mask(&pixels, 64, 64, 8).unwrap();
        for row in 1..7 {
            assert_eq!(
                mask[row * 8 + 1..row * 8 + 7],
                [255, 255, 255, 140, 140, 140]
            );
        }
        assert!(mask[0] > 150, "cropped to its drawing");
        assert!(logo_mask(&[0; 64], 4, 4, 8).is_none());
        assert!(logo_mask(&[0; 3], 4, 4, 8).is_none());
    }
}
