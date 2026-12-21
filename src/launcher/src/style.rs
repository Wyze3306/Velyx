use crate::i18n::t;
use eframe::egui::*;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub warn: Color32,
    pub selected: Color32,
    pub on_accent: Color32,
}

fn rgb(hex: u32) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

pub fn palette(dark: bool) -> Palette {
    use velyx_client_core::palette::{DARK, LIGHT};
    let c = if dark { DARK } else { LIGHT };
    Palette {
        bg: rgb(c.bg),
        panel: rgb(c.panel),
        line: rgb(c.line),
        text: rgb(c.text),
        muted: rgb(c.muted),
        accent: rgb(c.accent),
        warn: rgb(c.warn),
        selected: rgb(c.selected),
        on_accent: rgb(c.on_accent),
    }
}

pub fn colors(ui: &Ui) -> Palette {
    palette(ui.visuals().dark_mode)
}
pub fn dim(ui: &Ui, s: impl Into<String>) -> RichText {
    RichText::new(s).color(colors(ui).muted)
}
pub fn card(ui: &Ui) -> Frame {
    let c = colors(ui);
    Frame::new()
        .fill(c.panel)
        .corner_radius(15)
        .stroke(Stroke::new(1_f32, c.line))
        .inner_margin(16)
}
pub fn primary(ui: &mut Ui, label: &str) -> Response {
    let c = colors(ui);
    let response = ui.add(
        Button::new(RichText::new(label).strong().color(c.on_accent))
            .min_size(vec2(0., 38.))
            .corner_radius(11)
            .stroke(Stroke::NONE)
            .fill(c.accent),
    );
    if response.has_focus() {
        focus_ring(ui, response.rect, 11);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn focus_ring(ui: &Ui, rect: Rect, radius: u8) {
    ui.painter().rect_stroke(
        rect.expand(3.),
        radius + 3,
        Stroke::new(1.5_f32, colors(ui).text),
        StrokeKind::Outside,
    );
}

pub fn setup_progress(ui: &mut Ui, step: u8) {
    let c = colors(ui);
    let title = if step == 1 {
        t("Game profile", "Profil de jeu")
    } else {
        t("First instance", "Première instance")
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.;
        let (track, _) = ui.allocate_exact_size(vec2(86., 6.), Sense::hover());
        for i in 0..2 {
            let start = track.min + vec2(i as f32 * 46., 0.);
            ui.painter().rect_filled(
                Rect::from_min_size(start, vec2(40., 6.)),
                3,
                if i < step { c.accent } else { c.line },
            );
        }
        ui.label(
            RichText::new(crate::trf!("Step {step} of 2", "Étape {step} sur 2")).color(c.accent),
        );
        ui.label(title);
        if step == 1 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                let mut english = crate::i18n::english();
                for (value, label) in [(false, "Français"), (true, "English")] {
                    let response = ui
                        .selectable_value(&mut english, value, label)
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if response.has_focus() {
                        focus_ring(ui, response.rect, 9);
                    }
                    if response.changed() {
                        crate::i18n::set_english(english);
                        ui.ctx().request_discard("Language changed");
                    }
                }
            });
        }
    });
}

pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(10., 14.), Sense::hover());
    ui.painter().circle_filled(r.center(), 4., color);
}

pub fn configure(ctx: &Context, dark: bool) {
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
    set_theme(ctx, dark);
}

pub fn set_theme(ctx: &Context, dark: bool) {
    // At creation eframe hasn't received the first OS theme event yet.
    // Pin the chosen style so that event cannot restore stock widgets.
    ctx.set_theme(if dark { Theme::Dark } else { Theme::Light });
    let c = palette(dark);
    let mut style = (*ctx.style()).clone();
    style.visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    let v = &mut style.visuals;
    v.panel_fill = c.bg;
    v.window_fill = c.panel;
    v.extreme_bg_color = c.panel;
    v.faint_bg_color = c.bg;
    v.override_text_color = Some(c.text);
    v.selection.bg_fill = c.selected;
    v.selection.stroke = Stroke::new(1.7_f32, c.accent);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, c.line);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, c.text);
    v.widgets.inactive.weak_bg_fill = if dark { c.line } else { c.bg };
    v.widgets.inactive.bg_fill = c.line;
    v.widgets.inactive.bg_stroke = Stroke::new(1_f32, c.line);
    v.widgets.inactive.fg_stroke = Stroke::new(2_f32, c.accent);
    v.widgets.hovered.weak_bg_fill = c.selected;
    v.widgets.hovered.bg_fill = c.selected;
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, c.accent);
    v.widgets.hovered.fg_stroke = Stroke::new(2_f32, c.accent);
    v.widgets.active.bg_fill = c.selected;
    v.widgets.active.fg_stroke = Stroke::new(2_f32, c.text);
    for widget in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
    ] {
        widget.corner_radius = 9.into();
    }
    for (style_id, size) in [
        (TextStyle::Body, 14.5),
        (TextStyle::Button, 14.5),
        (TextStyle::Heading, 22.),
        (TextStyle::Small, 12.5),
    ] {
        style
            .text_styles
            .insert(style_id, FontId::proportional(size));
    }
    style.spacing.item_spacing = vec2(10., 9.);
    style.spacing.interact_size.y = 31.;
    style.spacing.button_padding = vec2(12., 6.);
    style.spacing.slider_width = 122.;
    ctx.set_style(style);
}

pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let c = colors(ui);
    let (r, mut response) = ui.allocate_exact_size(vec2(42., 24.), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *on, label));
    let t = ui.ctx().animate_bool(response.id, *on);
    let p = ui.painter();
    p.rect_filled(r, 12, if *on { c.accent } else { c.muted });
    p.circle_filled(
        r.left_center() + vec2(12. + t * 18., 0.),
        9.,
        if *on { c.on_accent } else { c.panel },
    );
    if response.has_focus() || response.hovered() {
        p.rect_stroke(
            r.expand(2.),
            13,
            Stroke::new(1_f32, c.accent),
            StrokeKind::Outside,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn icon(ui: &mut Ui, tex: TextureId) {
    let (rect, _) = ui.allocate_exact_size(vec2(39., 39.), Sense::hover());
    ui.painter().image(
        tex,
        rect,
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        colors(ui).accent,
    );
}

pub fn texture(ctx: &Context) -> TextureHandle {
    let image = image::load_from_memory(include_bytes!("../../../assets/icon.png"))
        .unwrap()
        .into_rgba8();
    const SIDE: usize = 96;
    let mask = velyx_client_core::palette::logo_mask(
        image.as_raw(),
        image.width() as usize,
        image.height() as usize,
        SIDE,
    )
    .unwrap();
    let mut shape = ColorImage::new([SIDE, SIDE], Color32::TRANSPARENT);
    for (pixel, alpha) in shape.pixels.iter_mut().zip(mask) {
        *pixel = Color32::from_white_alpha(alpha);
    }
    ctx.load_texture(
        "Velyx",
        shape,
        TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear)),
    )
}

pub fn nav(ui: &mut Ui, index: usize, label: &str, active: bool) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::click());
    let p = ui.painter();
    if active || response.hovered() {
        p.rect_filled(
            r,
            9,
            if active {
                colors(ui).selected
            } else {
                colors(ui).line
            },
        );
    }
    let c = if active {
        colors(ui).accent
    } else {
        colors(ui).text
    };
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
        3 => {
            line(vec![
                at(-8., -3.),
                at(-3., -8.),
                at(6., 1.),
                at(1., 6.),
                at(-8., -3.),
            ]);
            line(vec![at(-3., 2.), at(2., -3.)]);
            p.line_segment([at(5., -7.), at(9., -7.)], stroke);
            p.line_segment([at(7., -9.), at(7., -5.)], stroke);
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
        rgb(0x62d7ab),
        Color32::from_rgb(165, 156, 255),
        Color32::from_rgb(124, 204, 255),
        rgb(0xffaa7e),
    ][seed % 4];
    let top = r.center_top() + vec2(0., 2.);
    let x = vec2(21., 11.);
    let y = vec2(-21., 11.);
    let z = vec2(0., 23.);
    if !ui.is_rect_visible(r) {
        return;
    }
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
                    {
                        let tint = |v: u8| (v as f32 * shade * (1. - tone)) as u8;
                        Color32::from_rgb(tint(color.r()), tint(color.g()), tint(color.b()))
                    },
                    Stroke::NONE,
                ));
            }
        }
    }
}

/// A tiny pixel-art panorama. Upload once per theme, even when the window is resized.
pub fn panorama(ctx: &Context, dark: bool) -> TextureHandle {
    ctx.load_texture(
        "Velyx landscape",
        panorama_pixels(dark),
        TextureOptions::NEAREST,
    )
}

pub fn panorama_pixels(dark: bool) -> ColorImage {
    use velyx_client_core::palette::{SCENE_HEIGHT, SCENE_WIDTH, scene};
    ColorImage {
        size: [SCENE_WIDTH, SCENE_HEIGHT],
        pixels: scene(dark).into_iter().map(rgb).collect(),
    }
}

pub fn horizon(ui: &mut Ui, scene: &TextureHandle, title: &str, subtitle: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 154.), Sense::hover());
    Image::from_texture(scene).corner_radius(18).paint_at(ui, r);
    let p = ui.painter();
    let c = colors(ui);
    p.text(
        r.min + vec2(28., 26.),
        Align2::LEFT_TOP,
        "Minecraft Bedrock",
        FontId::proportional(15.),
        c.accent,
    );
    p.text(
        r.min + vec2(26., 48.),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(33.),
        c.text,
    );
    p.text(
        r.min + vec2(28., 104.),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(15.),
        c.text,
    );
}

#[test]
fn launcher_palette_survives_system_theme_at_first_frame() {
    let ctx = Context::default();
    for dark in [false, true, false] {
        set_theme(&ctx, dark);
        for system in [Theme::Light, Theme::Dark] {
            let input = RawInput {
                system_theme: Some(system),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let s = ctx.style();
                assert_eq!(s.visuals.dark_mode, dark);
                assert_eq!(s.visuals.window_fill, palette(dark).panel);
                assert_eq!(s.spacing.interact_size.y, 31.);
            });
        }
    }
}
