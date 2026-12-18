//! Presentation only. The client supplies elapsed time, input and preferences.
//! Coordinate units are pixels relative to the centre of the HUD element.
use crate::modules::velyx_transition;
use std::f32::consts::PI;

fn finite(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

/// Zero theme speed means the user requested no motion, even on a paused frame.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_ui_step(current: f32, target: f32, dt: f32, rate: f32, speed: f32) -> f32 {
    let target = finite(target, 0.);
    if speed <= 0.001 || !speed.is_finite() || current == target {
        return target;
    }
    velyx_transition(finite(current, target), target, dt, rate * speed)
}

// Same order as the native Easing enum. Preserve custom themes in classic mode.
pub(crate) fn ease(curve: u32, t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let r = 1. - t;
    match curve {
        1 => 1. - r * r,
        2 => 1. - r.powi(3),
        3 => 1. - r.powi(4),
        4 if t < 1. => 1. - (-10. * t).exp2(),
        5 if t < 0.5 => 2. * t * t,
        5 => 1. - 2. * r * r,
        6 if t < 0.5 => 4. * t.powi(3),
        6 => 1. - 4. * r.powi(3),
        7 => 1. - 2.70158 * r.powi(3) + 1.70158 * r * r,
        8 if t > 0. && t < 1. => (-10. * t).exp2() * ((10. * t - 0.75) * (2. * PI / 3.)).sin() + 1.,
        _ => t,
    }
}

#[repr(C)]
#[derive(Default)]
pub struct MenuPose {
    progress: f32,
    opacity: f32,
    scale: f32,
    rise: f32,
}

/// Java-inspired opening uses a short rise and fade. The host lays out both
/// drawing and hit testing with the returned offset.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_menu_step(
    pose: &mut MenuPose,
    dt: f32,
    speed: f32,
    curve: u32,
    java: bool,
) {
    let t = finite(pose.progress, 0.).clamp(0., 1.);
    let speed = finite(speed, 0.);
    if speed <= 0.001 || t >= 1. {
        *pose = MenuPose {
            progress: 1.,
            opacity: 1.,
            scale: 1.,
            rise: 0.,
        };
    } else if java {
        pose.progress = (t + finite(dt, 0.).max(0.) * speed / 0.16).min(1.);
        pose.opacity = ease(1, pose.progress);
        pose.rise = 12. * (1. - ease(2, pose.progress));
        pose.scale = 1.;
    } else {
        pose.progress = velyx_ui_step(t, 1., dt, 14., speed);
        let eased = ease(curve, pose.progress);
        pose.opacity = eased.clamp(0., 1.);
        pose.scale = 0.96 + 0.04 * eased;
        pose.rise = 0.;
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Bar {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

#[repr(C)]
#[derive(Default)]
pub struct CrosshairInput {
    style: u32,
    scale: f32,
    length: f32,
    gap: f32,
    thickness: f32,
    dot_size: f32,
    movement: f32,
    spread: f32,
    dt: f32,
    motion: f32,
    click_age: f32,
    attack_duration: f32,
    swing: f32,
    hit_age: f32,
    hit_duration: f32,
}

#[repr(C)]
#[derive(Default)]
pub struct CrosshairFrame {
    bars: [Bar; 8],
    count: u32,
    ring: f32,
    dot: f32,
    thickness: f32,
    width: f32,
    height: f32,
    spread: f32,
    flash: f32,
    track: Bar,
    fill: f32,
}

impl CrosshairFrame {
    fn bar(&mut self, left: f32, top: f32, right: f32, bottom: f32) {
        if let Some(dest) = self.bars.get_mut(self.count as usize) {
            *dest = Bar {
                left,
                top,
                right,
                bottom,
            };
            self.count += 1;
        }
    }

    fn shape(&mut self, style: u32, gap: f32, length: f32, dot: f32) {
        // Cross, Cross + dot, Dot, Circle, Inverted T, Brackets.
        if style == 1 || style == 2 {
            self.dot = dot;
        }
        if style == 2 {
            return;
        }
        if style == 3 {
            self.ring = gap + length * 0.5;
            return;
        }

        let outer = gap + length;
        let half = self.thickness * 0.5;
        self.bar(-outer, -half, -gap, half);
        self.bar(gap, -half, outer, half);
        if style != 4 {
            self.bar(-half, -outer, half, -gap);
        }
        self.bar(-half, gap, half, outer);
        if style == 5 {
            let tip = length * 0.5;
            let edge = self.thickness.min(outer);
            self.bar(-outer, -outer, -outer + tip, -outer + edge);
            self.bar(outer - tip, -outer, outer, -outer + edge);
            self.bar(-outer, -outer, -outer + edge, -outer + tip);
            self.bar(outer - edge, -outer, outer, -outer + tip);
        }
    }
}

/// One layout per frame. Only spread is carried between frames. Click and
/// hit ages come from the same monotonic clock, even after a rendering stall.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_crosshair(input: &CrosshairInput, out: &mut CrosshairFrame) {
    let motion = finite(input.motion, 0.);
    let scale = finite(input.scale, 1.).clamp(0.4, 3.);
    let length = finite(input.length, 7.).clamp(1., 30.) * scale;
    let spread = finite(input.spread, 0.).clamp(0., 24.);
    let speed = finite(input.movement, 0.).max(0.);
    let previous = finite(out.spread, 0.).clamp(0., 1.);
    *out = CrosshairFrame::default();
    out.thickness = finite(input.thickness, 2.).clamp(1., 8.) * scale;
    if motion > 0.001 {
        if spread > 0. {
            out.spread = velyx_ui_step(previous, (speed / 6.).min(1.), input.dt, 10., motion);
        }
        if (0. ..input.hit_duration).contains(&input.hit_age) {
            out.flash = (-8. * input.hit_age / input.hit_duration).exp();
        }
    }

    // This is a local rhythm guide. It can't know the equipped item, server
    // rules or whether the click hit anything.
    let enabled = input.attack_duration.is_finite() && input.attack_duration > 0.;
    let mut pulse = 0.;
    if enabled && (0. ..input.attack_duration).contains(&input.click_age) {
        let t = input.click_age / input.attack_duration;
        if motion > 0.001 {
            out.fill = t;
            pulse = (PI * t.sqrt()).sin().powi(2) * finite(input.swing, 0.).clamp(0., 1.);
        } else {
            // Fixed mark until the interval expires, with no animated fill.
            out.fill = 1.;
        }
    }
    let base = (finite(input.gap, 4.).clamp(0., 24.) + out.spread * spread) * scale;
    let dot = finite(input.dot_size, 2.).clamp(0.5, 10.) * scale;
    out.shape(
        input.style,
        base + 2. * scale * pulse,
        length,
        dot + scale * pulse,
    );

    // Keep the centre fixed at the aiming point. The cooldown slot and space
    // for the widest swing are reserved even when the guide isn't visible.
    let margin = if enabled && input.swing > 0. && motion > 0.001 {
        2. * scale
    } else {
        0.
    };
    let extent = (base + length).max(dot) + out.thickness * 0.5 + margin;
    out.width = 2. * extent;
    out.height = out.width;
    if enabled {
        let half = 9. * scale;
        let top = extent + 3. * scale;
        out.width = out.width.max(2. * half);
        out.height = 2. * (top + 2. * scale);
        if (0. ..input.attack_duration).contains(&input.click_age) {
            out.track = Bar {
                left: -half,
                top,
                right: half,
                bottom: top + 2. * scale,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    fn input() -> CrosshairInput {
        CrosshairInput {
            scale: 1.,
            length: 7.,
            gap: 4.,
            thickness: 2.,
            dot_size: 2.,
            motion: 1.,
            click_age: -1.,
            hit_age: -1.,
            hit_duration: 0.25,
            ..Default::default()
        }
    }

    #[test]
    fn native_layout_and_all_six_shapes() {
        assert_eq!(size_of::<MenuPose>(), 16);
        assert_eq!(size_of::<CrosshairInput>(), 60);
        assert_eq!(size_of::<CrosshairFrame>(), 180);
        let mut frame = CrosshairFrame::default();
        for (style, count) in [4, 4, 0, 0, 3, 8].into_iter().enumerate() {
            let model = CrosshairInput {
                style: style as u32,
                ..input()
            };
            velyx_crosshair(&model, &mut frame);
            assert_eq!(frame.count, count);
            assert_eq!(frame.dot > 0., style == 1 || style == 2);
            assert_eq!(frame.ring > 0., style == 3);
            for b in &frame.bars[..count as usize] {
                assert!(b.right > b.left && b.bottom > b.top);
                assert!(b.left >= -frame.width / 2. && b.right <= frame.width / 2.);
                assert!(b.top >= -frame.height / 2. && b.bottom <= frame.height / 2.);
            }
            assert_eq!(frame.track.right, 0.);
        }
    }

    #[test]
    fn local_timer_is_independent_of_hit_and_restarts_at_last_click() {
        let mut model = CrosshairInput {
            attack_duration: 0.625,
            swing: 1.,
            hit_age: 0.,
            ..input()
        };
        let mut frame = CrosshairFrame::default();
        velyx_crosshair(&model, &mut frame);
        assert_eq!(frame.flash, 1.);
        assert_eq!(frame.track.right, 0.);
        let height = frame.height;
        let idle = frame.bars[1].left;
        for t in [0., 0.25, 0.5, 0., 1.] {
            model.click_age = model.attack_duration * t;
            model.hit_age = -1.;
            velyx_crosshair(&model, &mut frame);
            assert_eq!(frame.height, height);
            assert_eq!(frame.track.right > 0., t < 1.);
            assert_eq!(frame.fill, if t < 1. { t } else { 0. });
            assert_eq!(frame.bars[1].left > idle, t > 0. && t < 1.);
            assert_eq!(frame.flash, 0.);
        }
    }

    #[test]
    fn reduced_motion_snaps_the_menu_and_preserves_a_static_click_cue() {
        let mut menu = MenuPose::default();
        velyx_menu_step(&mut menu, 0., 0., 8, true);
        assert_eq!((menu.opacity, menu.scale, menu.rise), (1., 1., 0.));
        assert_eq!(velyx_ui_step(0., 3., 0., 12., 0.), 3.);
        let mut frame = CrosshairFrame::default();
        let model = CrosshairInput {
            motion: 0.,
            attack_duration: 1.,
            click_age: 0.25,
            swing: 1.,
            hit_age: 0.,
            movement: 6.,
            spread: 5.,
            ..input()
        };
        velyx_crosshair(&model, &mut frame);
        assert_eq!((frame.flash, frame.fill, frame.spread), (0., 1., 0.));
        assert_eq!(frame.bars[1].left, 4.);
    }

    #[test]
    fn frame_rate_independent_menu_and_movement() {
        for frames in [1, 4, 16] {
            let mut menu = MenuPose::default();
            let mut frame = CrosshairFrame::default();
            let dt = 0.08 / frames as f32;
            let model = CrosshairInput {
                dt,
                movement: 6.,
                spread: 5.,
                ..input()
            };
            for _ in 0..frames {
                velyx_menu_step(&mut menu, dt, 1., 0, true);
                velyx_crosshair(&model, &mut frame);
            }
            assert!((menu.rise - 1.5).abs() < 1e-4);
            assert!((menu.opacity - 0.75).abs() < 1e-4);
            assert!((frame.spread - (1. - (-0.8f32).exp())).abs() < 1e-5);
            velyx_menu_step(&mut menu, 1., 1., 0, true);
            assert_eq!(menu.rise, 0.);
            assert_eq!(menu.opacity, 1.);
        }
        for curve in 0..=8 {
            assert!(ease(curve, 0.).abs() < 1e-5);
            assert!((ease(curve, 1.) - 1.).abs() < 1e-5);
        }
    }
}
