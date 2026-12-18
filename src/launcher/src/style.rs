use eframe::egui::*;

pub const BG: Color32 = Color32::from_rgb(14, 18, 24);
pub const PANEL: Color32 = Color32::from_rgb(21, 27, 35);
pub const LINE: Color32 = Color32::from_rgb(40, 50, 61);
pub const TEXT: Color32 = Color32::from_rgb(233, 242, 245);
pub const MUTED: Color32 = Color32::from_rgb(157, 171, 184);
pub const MINT: Color32 = Color32::from_rgb(96, 235, 177);
pub const AMBER: Color32 = Color32::from_rgb(255, 198, 120);
pub const SELECT: Color32 = Color32::from_rgb(25, 57, 51);

pub fn dim(s: impl Into<String>) -> RichText {
    RichText::new(s).color(MUTED)
}
pub fn card() -> Frame {
    Frame::new()
        .fill(PANEL)
        .corner_radius(12)
        .stroke(Stroke::new(1_f32, LINE))
        .inner_margin(16)
}
pub fn primary(ui: &mut Ui, label: &str) -> Response {
    ui.add(
        Button::new(RichText::new(label).strong().color(BG))
            .min_size(vec2(0., 36.))
            .corner_radius(8)
            .fill(MINT),
    )
}
pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(10., 14.), Sense::hover());
    ui.painter().circle_filled(r.center(), 4., color);
}

pub fn configure(ctx: &Context) {
    ctx.set_theme(Theme::Dark);
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "Space".into(),
        FontData::from_static(include_bytes!(
            "../../../assets/fonts/SpaceGrotesk-Medium.ttf"
        ))
        .into(),
    );
    fonts.font_data.insert(
        "Jet".into(),
        FontData::from_static(include_bytes!(
            "../../../assets/fonts/JetBrainsMono-Regular.ttf"
        ))
        .into(),
    );
    for (family, name) in [
        (FontFamily::Proportional, "Space"),
        (FontFamily::Monospace, "Jet"),
    ] {
        fonts
            .families
            .get_mut(&family)
            .unwrap()
            .insert(0, name.into());
    }
    ctx.set_fonts(fonts);
    let mut style = (*ctx.style()).clone();
    style.visuals = Visuals::dark();
    let v = &mut style.visuals;
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = Color32::from_rgb(10, 14, 18);
    v.faint_bg_color = LINE;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = SELECT;
    v.selection.stroke = Stroke::new(1.7_f32, MINT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, LINE);
    v.widgets.inactive.weak_bg_fill = LINE;
    v.widgets.inactive.bg_fill = LINE;
    v.widgets.inactive.bg_stroke = Stroke::new(1_f32, Color32::from_rgb(65, 80, 89));
    v.widgets.inactive.fg_stroke = Stroke::new(2_f32, MINT);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(50, 72, 78);
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, MINT);
    v.widgets.active.bg_fill = SELECT;
    for widget in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
    ] {
        widget.corner_radius = 7.into();
    }
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.5));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(14.5));
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(21.));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(12.));
    style.spacing.item_spacing = vec2(10., 9.);
    style.spacing.interact_size.y = 30.;
    style.spacing.button_padding = vec2(12., 6.);
    style.spacing.slider_width = 122.;
    ctx.set_style(style);
}

pub fn icon(ui: &mut Ui, tex: TextureId) {
    let (rect, _) = ui.allocate_exact_size(vec2(39., 39.), Sense::hover());
    ui.painter().image(
        tex,
        rect,
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        MINT,
    );
}

pub fn texture(ctx: &Context) -> TextureHandle {
    let image = image::load_from_memory(include_bytes!("../../../assets/icon.png"))
        .unwrap()
        .into_rgba8();
    ctx.load_texture(
        "Velyx",
        ColorImage::from_rgba_unmultiplied([256, 256], image.as_raw()),
        TextureOptions::LINEAR,
    )
}

pub fn nav(ui: &mut Ui, index: usize, label: &str, active: bool) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::click());
    let p = ui.painter();
    if active || response.hovered() {
        p.rect_filled(r, 9, if active { SELECT } else { LINE });
    }
    let c = if active { MINT } else { TEXT };
    let stroke = Stroke::new(1.65_f32, c);
    let o = r.left_center() + vec2(24., 0.);
    let at = |x, y| o + vec2(x, y);
    let line = |points: Vec<Pos2>| {
        p.add(Shape::line(points, stroke));
    };
    match index {
        0 => {
            line(vec![
                at(-9., -4.),
                at(0., -9.),
                at(9., -4.),
                at(0., 1.),
                at(-9., -4.),
            ]);
            for y in [0., 4.] {
                line(vec![at(-9., y), at(0., y + 5.), at(9., y)]);
            }
        }
        1 => {
            p.circle_stroke(at(0., -5.), 3.8, stroke);
            line(vec![
                at(-8., 8.),
                at(-7., 4.),
                at(-4., 2.),
                at(4., 2.),
                at(7., 4.),
                at(8., 8.),
            ]);
        }
        2 => {
            for x in [-5., 5.] {
                for y in [-5., 5.] {
                    p.rect_stroke(
                        Rect::from_center_size(at(x, y), vec2(6.6, 6.6)),
                        2,
                        stroke,
                        StrokeKind::Middle,
                    );
                }
            }
        }
        _ => {
            for (x, y) in [(-3., -6.), (4., 0.), (-3., 6.)] {
                p.line_segment([at(-9., y), at(9., y)], stroke);
                p.circle_filled(at(x, y), 2.6, c);
            }
        }
    }
    p.text(
        at(22., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(15.),
        c,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn block(ui: &mut Ui, id: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(46., 50.), Sense::hover());
    let p = ui.painter();
    let seed = id
        .bytes()
        .fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    let color = [
        MINT,
        Color32::from_rgb(165, 156, 255),
        Color32::from_rgb(124, 204, 255),
        AMBER,
    ][seed % 4];
    let top = r.center_top() + vec2(0., 2.);
    let x = vec2(21., 11.);
    let y = vec2(-21., 11.);
    let z = vec2(0., 23.);
    for (origin, a, b, shade) in [
        (top, x, y, 1.),
        (top + y, x, z, 0.78),
        (top + x, y, z, 0.52),
    ] {
        for j in 0..5 {
            for i in 0..5 {
                let start = origin + a * (i as f32 / 5.) + b * (j as f32 / 5.);
                let tone = (seed.wrapping_add(i * 7 + j * 11 + i * j * 3) % 11) as f32 / 62.;
                p.add(Shape::convex_polygon(
                    vec![
                        start,
                        start + a * 0.215,
                        start + (a + b) * 0.215,
                        start + b * 0.215,
                    ],
                    color.gamma_multiply(shade * (1. - tone)),
                    Stroke::NONE,
                ));
            }
        }
    }
}

/// A small voxel landscape drawn from the window size. The left stays quiet
/// so the heading remains legible at any scale.
pub fn horizon(ui: &mut Ui, title: &str, subtitle: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 144.), Sense::hover());
    let p = ui.painter().with_clip_rect(r);
    let sky = Color32::from_rgb(22, 39, 48);
    p.rect_filled(r, 14, sky);
    let px = 4.;
    let right = r.right() - 5.;
    let step = |i: i32, j: i32| pos2(right - i as f32 * px, r.top() + j as f32 * px);
    let dot = |i, j, w: i32, h: i32, c| {
        p.rect_filled(
            Rect::from_min_size(step(i, j), vec2(w as f32 * px, h as f32 * px)),
            0,
            c,
        );
    };
    let count = (r.width() / px) as i32;
    for y in 1..35 {
        let t = (1. - (y as f32 - 23.).abs() / 23.).max(0.);
        let c = Color32::from_rgb(
            (19. + 44. * t) as u8,
            (37. + 105. * t) as u8,
            (54. + 71. * t) as u8,
        );
        dot(count - 4, y, count - 4, 1, c);
    }
    for k in 0..35 {
        let x = 4 + (k * 37 + 7) % 135;
        let y = 2 + (k * 13 + k * k) % 14;
        dot(
            x,
            y,
            1,
            1,
            Color32::from_white_alpha(if k % 3 == 0 { 150 } else { 65 }),
        );
    }
    let moon = Color32::from_rgb(202, 255, 207);
    p.circle_filled(
        step(47, 12),
        39.,
        Color32::from_rgba_unmultiplied(150, 255, 195, 23),
    );
    for (x, y, w, h) in [(49, 7, 5, 11), (51, 8, 9, 9), (52, 10, 11, 5)] {
        dot(x, y, w, h, moon);
    }
    for (k, c) in [
        Color32::from_rgb(51, 119, 111),
        Color32::from_rgb(31, 83, 82),
        Color32::from_rgb(17, 53, 60),
        Color32::from_rgb(12, 35, 43),
    ]
    .iter()
    .enumerate()
    {
        let k = k as i32;
        for i in 1..count - 4 {
            let t = i as f32;
            let y = 18
                + k * 5
                + (4. * (t * 0.079 + k as f32 * 1.7).sin() + 2.1 * (t * 0.16).cos()).round() as i32;
            dot(i, y, 1, 35 - y.min(35), *c);
            if k >= 2 && (i * 3 + k * 13) % 17 == 1 && y < 35 && i > 5 {
                let h = 6 + (i * 7) % 7;
                dot(i, y - h, 1, h, *c);
                for (offset, w) in [(2, 3), (4, 5), (6, 7)] {
                    if offset < h {
                        dot(i + w / 2, y - h + offset, w, 2, *c);
                    }
                }
            }
        }
    }
    for i in 1..count - 3 {
        let opacity = ((i as f32 / count as f32 - 0.18) * 2.1).clamp(0., 1.);
        dot(
            i,
            1,
            1,
            34,
            Color32::from_rgba_unmultiplied(sky.r(), sky.g(), sky.b(), (255. * opacity) as u8),
        );
    }
    p.text(
        r.min + vec2(26., 26.),
        Align2::LEFT_TOP,
        "MINECRAFT   /   BEDROCK",
        FontId::monospace(11.5),
        MINT,
    );
    p.text(
        r.min + vec2(24., 49.),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(32.),
        TEXT,
    );
    p.text(
        r.min + vec2(26., 100.),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(14.),
        TEXT,
    );
}
