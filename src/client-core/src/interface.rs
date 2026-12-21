//! Render-thread decisions shared by the Windows menu and HUD. The adapters
//! retain widget state and provide borrowed slices. No texture or module
//! pointer enters the Rust layout code.
use crate::animation::{ease, velyx_ui_step};
use std::ffi::{CStr, c_char};

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Point {
    x: f32,
    y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Rect {
    fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Navigation {
    page: u32,
    filter: u32,
    details: bool,
    advanced: bool,
    focus_search: bool,
}

// Page, filter and action numbers mirror InterfaceCore.hpp. Only a deliberate
// tab change clears a search. Back from a module restores the previous list.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_navigate(
    nav: &mut Navigation,
    action: u32,
    value: u32,
    simple: bool,
) -> bool {
    nav.focus_search = false;
    match action {
        0 => {
            nav.page = 0;
            nav.details = false;
            nav.focus_search = true;
        }
        1 if value <= 6 => {
            nav.page = value;
            nav.details = false;
        }
        2 if value <= 9 => {
            nav.page = 0;
            nav.filter = value;
            nav.details = false;
        }
        4 => {
            nav.page = 0;
            nav.details = true;
        }
        5 => nav.details = false,
        6 => nav.advanced = value != 0,
        _ => {}
    }
    if simple {
        if !matches!(nav.page, 0 | 1 | 4) {
            nav.page = 0;
            nav.details = false;
        }
        if nav.filter > 1 {
            nav.filter = 0;
        }
        nav.advanced = false;
    }
    matches!(action, 1 | 2)
}

#[repr(C)]
pub struct Entry {
    name: *const c_char,
    category: u32,
    essential: u32,
    enabled: u32,
    favourite: u32,
}

// The category selector has a different display order from ModuleCategory.
// Only the All tab sorts enabled modules first. Keep favourites in registry
// order and essentials in the curated order given by the adapter.
const CATEGORY: [u32; 8] = [0, 2, 3, 4, 5, 7, 6, 1];

/// # Safety
/// The two buffers must be distinct and contain count entries. Name pointers
/// must stay valid and NUL-terminated for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_visible_modules(
    entries: *const Entry,
    count: usize,
    filter: u32,
    simple: bool,
    indices: *mut u32,
) -> usize {
    if entries.is_null() || indices.is_null() || count == 0 || count > u32::MAX as usize {
        return 0;
    }
    let entries = unsafe { std::slice::from_raw_parts(entries, count) };
    let indices = unsafe { std::slice::from_raw_parts_mut(indices, count) };
    let mut shown = 0;
    for (i, row) in entries.iter().enumerate() {
        let visible = match filter {
            1 => row.favourite != 0,
            _ if simple => row.essential > 0,
            0 => row.category != 6,
            f => CATEGORY.get((f - 2) as usize) == Some(&row.category),
        };
        if visible {
            indices[shown] = i as u32;
            shown += 1;
        }
    }
    let cells = &mut indices[..shown];
    if filter == 1 {
        return shown;
    }
    if simple {
        cells.sort_unstable_by_key(|i| entries[*i as usize].essential);
    } else {
        cells.sort_unstable_by_key(|i| {
            let item = &entries[*i as usize];
            let label = unsafe { CStr::from_ptr(item.name) };
            (filter == 0 && item.enabled == 0, label, *i)
        });
    }
    shown
}

#[repr(C)]
#[derive(Default)]
pub struct Layout {
    window: Rect,
    sidebar: Rect,
    header: Rect,
    banner: Rect,
    content: Rect,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_menu_layout(width: f32, height: f32, rise: f32, out: &mut Layout) {
    // When the user snaps two games side by side, spend less of the viewport
    // on margins and the sidebar. A minimized window never inverts rectangles.
    let width = width.max(0.);
    let height = height.max(0.);
    let w = (width - if width < 720. { 12. } else { 40. }).clamp(0., 1160.);
    let h = (height - if height < 540. { 12. } else { 40. }).clamp(0., 680.);
    let x = (width - w) * 0.5;
    let y = (height - h) * 0.5 + rise.max(0.).min((height - h) * 0.5);
    let side = if w < 640. {
        140.
    } else if w < 840. {
        172.
    } else {
        206_f32
    }
    .min(w);
    let main = w - side;
    let head = if h < 420. { 50_f32 } else { 66. }.min(h);
    out.window = Rect::new(x, y, w, h);
    out.sidebar = Rect::new(x, y, side, h);
    out.header = Rect::new(x + side, y, main, head);
    out.content = Rect::new(x + side, y + head, main, h - head);
    // The landscape is the first thing to go when room is scarce. An empty
    // banner tells the menu to write a plain title instead.
    out.banner = if h >= 600. && main >= 600. {
        Rect::new(x + side + 20., y + 18., main - 40., 108.)
    } else {
        Rect::default()
    };
}

#[repr(C)]
#[derive(Default)]
pub struct Grid {
    width: f32,
    height: f32,
    pitch_x: f32,
    pitch_y: f32,
    content: f32,
    columns: u32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_menu_grid(
    width: f32,
    scale: f32,
    simple: bool,
    count: u32,
    out: &mut Grid,
) {
    let width = width.max(0.);
    let scale = scale.max(0.7);
    let columns = ((width / (260. * scale)) as u32).clamp(1, if simple { 2 } else { 3 });
    let card = ((width + 4.) / columns as f32 - 12.).max(0.);
    let h = 78. * scale.clamp(1., 1.5);
    *out = Grid {
        width: card,
        height: h,
        columns,
        pitch_x: card + 12.,
        pitch_y: h + 12.,
        content: count.div_ceil(columns) as f32 * (h + 12.),
    };
}

#[repr(C)]
#[derive(Default)]
pub struct Range {
    start: u32,
    end: u32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_grid_range(
    grid: &Grid,
    offset: f32,
    height: f32,
    count: u32,
    out: &mut Range,
) {
    let top = (-offset).max(0.);
    let pitch = grid.pitch_y.max(1.);
    let first = ((top / pitch).floor() as u32).saturating_mul(grid.columns);
    let end = (((top + height.max(0.)) / pitch).ceil() as u32).saturating_mul(grid.columns);
    out.start = first.min(count);
    out.end = end.min(count);
}

#[repr(C)]
#[derive(Default)]
pub struct Scroll {
    offset: f32,
    target: f32,
    thumb: f32,
    height: f32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_scroll_step(
    state: &mut Scroll,
    wheel: f32,
    content: f32,
    view: f32,
    dt: f32,
    speed: f32,
) {
    let max = (content - view).max(0.);
    if max == 0. || view <= 0. {
        *state = Scroll::default();
        return;
    }
    state.target = (state.target - wheel * 60.).clamp(0., max);
    state.offset = velyx_ui_step(state.offset, state.target, dt, 18., speed).clamp(0., max);
    let track = (view - 4.).max(0.);
    state.height = (view * view / content).max(32.).min(track);
    state.thumb = 2. + (track - state.height) * (state.offset / max);
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_slider_value(x: f32, width: f32, low: f32, high: f32, step: f32) -> f32 {
    if high <= low || x <= 0. {
        return low;
    }
    if x >= width {
        return high;
    }
    let relative = (high - low) * (x / width.max(1.));
    let value = if step > 0. {
        (relative / step).round() * step
    } else {
        relative
    };
    (low + value).clamp(low, high)
}

#[repr(C)]
#[derive(Default)]
pub struct Notice {
    card: Rect,
    slide: f32,
    opacity: f32,
    remaining: f32,
    next: f32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_notice_step(
    notice: &mut Notice,
    screen: &Point,
    offset: f32,
    age: f32,
    lifetime: f32,
    dt: f32,
    speed: f32,
    curve: u32,
    scale: f32,
    body: bool,
    right: bool,
    bottom: bool,
) -> bool {
    let time = lifetime.max(0.1);
    let expired = age >= time;
    notice.slide = velyx_ui_step(notice.slide, if expired { 0. } else { 1. }, dt, 16., speed);
    if expired && notice.slide < 0.01 {
        return false;
    }
    notice.opacity = ease(curve, notice.slide).clamp(0., 1.);
    notice.remaining = (1. - age / time).clamp(0., 1.);
    let margin = 16.;
    let width = (320. * scale).min((screen.x - 2. * margin).max(0.));
    let height = (if body { 58. } else { 42. }) * scale;
    let visible = (width + margin) * notice.opacity;
    let x = if right {
        screen.x - visible
    } else {
        visible - width
    };
    let y = if bottom {
        screen.y - margin - offset - height
    } else {
        margin + offset
    };
    notice.card = Rect::new(x, y, width, height);
    notice.next = offset + height + 8.;
    true
}

#[repr(C)]
#[derive(Default)]
pub struct Movement {
    item: Rect,
    group: Rect,
    desired: Point,
    screen: Point,
    grid: f32,
    snap_edges: u32,
}

// Fold the closest eligible alignment into one scalar. The previous editor
// allocated two vectors per drag frame and chose the first match in registry
// order, even when the mouse was exactly on a later alignment.
struct Axis {
    from: f32,
    best: f32,
    distance: f32,
}

impl Axis {
    fn new(pos: f32, grid: f32) -> Self {
        let from = if grid >= 2. {
            (pos / grid).round() * grid
        } else {
            pos
        };
        Self {
            from,
            best: from,
            distance: 9.,
        }
    }

    fn consider(&mut self, positions: &[f32]) {
        for &candidate in positions {
            let distance = (self.from - candidate).abs();
            if distance <= 8. && distance < self.distance {
                self.best = candidate;
                self.distance = distance;
            }
        }
    }

    fn align(&mut self, start: f32, end: f32, extent: f32) {
        self.consider(&[
            start,
            end,
            end - extent,
            start - extent,
            (start + end - extent) * 0.5,
        ]);
    }

    fn delta(&self, origin: f32, start: f32, end: f32, screen: f32) -> f32 {
        // Preserve the spacing inside a group even when a display has
        // shrunk below the group's own width.
        let min = -start;
        let max = screen - end;
        (self.best - origin).clamp(min.min(max), max.max(min))
    }
}

fn movement(m: &Movement, others: &[Rect]) -> Point {
    let mut x = Axis::new(m.desired.x, m.grid);
    let mut y = Axis::new(m.desired.y, m.grid);
    if m.snap_edges != 0 {
        let w = m.item.right - m.item.left;
        let h = m.item.bottom - m.item.top;
        let sx = m.screen.x - w;
        let sy = m.screen.y - h;
        x.consider(&[0., sx * 0.5, sx]);
        y.consider(&[0., sy * 0.5, sy]);
        for r in others {
            x.align(r.left, r.right, w);
            y.align(r.top, r.bottom, h);
        }
    }
    Point {
        x: x.delta(m.item.left, m.group.left, m.group.right, m.screen.x),
        y: y.delta(m.item.top, m.group.top, m.group.bottom, m.screen.y),
    }
}

/// # Safety
/// The others buffer must contain count contiguous rectangles, or be null when empty.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_hud_move(
    m: &Movement,
    others: *const Rect,
    count: usize,
    delta: &mut Point,
) {
    let others = if others.is_null() || count == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(others, count) }
    };
    *delta = movement(m, others);
}

// Each rectangle in lines encodes one segment, with two endpoints.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_guides(a: &Rect, b: &Rect, lines: &mut [Rect; 2]) -> u32 {
    fn same(a: f32, b: f32, c: f32, d: f32) -> Option<f32> {
        [
            (a, c),
            (b, d),
            ((a + b) * 0.5, (c + d) * 0.5),
            (a, d),
            (b, c),
        ]
        .into_iter()
        .find_map(|(x, y)| ((x - y).abs() < 0.75).then_some(x))
    }
    let mut n = 0;
    if let Some(x) = same(a.left, a.right, b.left, b.right) {
        lines[n] = Rect {
            left: x,
            top: a.top.min(b.top) - 20.,
            right: x,
            bottom: a.bottom.max(b.bottom) + 20.,
        };
        n += 1;
    }
    if let Some(y) = same(a.top, a.bottom, b.top, b.bottom) {
        lines[n] = Rect {
            left: a.left.min(b.left) - 20.,
            top: y,
            right: a.right.max(b.right) + 20.,
            bottom: y,
        };
        n += 1;
    }
    n as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_hud_toolbar(ring: &Rect, screen: &Point, width: f32, out: &mut Rect) {
    let w = width.min((screen.x - 12.).max(0.));
    let x = ring.left.clamp(6., (screen.x - w - 6.).max(6.));
    let y = if ring.top >= 50. {
        ring.top - 44.
    } else {
        ring.bottom + 8.
    };
    *out = Rect::new(x, y.clamp(6., (screen.y - 42.).max(6.)), w, 36.);
}

#[repr(C)]
#[derive(Default)]
pub struct Edit {
    length: usize,
    surrogate: u32,
    changed: u32,
    blur: u32,
}

// Windows may deliver UTF-16 halves on separate frames. Capacity is in bytes,
// as in the native profile file. Never append half a character, and never
// leave an orphaned UTF-8 lead byte after backspace.
fn edit_text(edit: &mut Edit, text: &mut [u8], input: &[u32]) {
    let mut len = edit.length.min(text.len());
    edit.blur = 0;
    edit.changed = 0;
    for &code in input {
        let high = std::mem::take(&mut edit.surrogate);
        let code = match code {
            8 => {
                if len > 0 {
                    len -= 1;
                    while len > 0 && text[len] & 0xc0 == 0x80 {
                        len -= 1;
                    }
                    edit.changed = 1;
                }
                continue;
            }
            13 | 27 => {
                edit.blur = 1;
                break;
            }
            0xd800..=0xdbff => {
                edit.surrogate = code;
                continue;
            }
            0xdc00..=0xdfff if (0xd800..=0xdbff).contains(&high) => {
                0x10000 + ((high - 0xd800) << 10) + (code - 0xdc00)
            }
            c => c,
        };
        let Some(ch) = char::from_u32(code).filter(|c| !c.is_control()) else {
            continue;
        };
        if ch.len_utf8() <= text.len() - len {
            len += ch.encode_utf8(&mut text[len..]).len();
            edit.changed = 1;
        }
    }
    edit.length = len;
}

/// # Safety
/// Pass a writable UTF-8 buffer with capacity bytes and input with count
/// Unicode values or UTF-16 units. The two slices must not overlap.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_ui_edit(
    edit: &mut Edit,
    text: *mut u8,
    capacity: usize,
    input: *const u32,
    count: usize,
) {
    if text.is_null() || input.is_null() {
        return;
    }
    let text = unsafe { std::slice::from_raw_parts_mut(text, capacity) };
    let keys = unsafe { std::slice::from_raw_parts(input, count) };
    edit_text(edit, text, keys);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_settings_and_back_retain_query_until_tab_change() {
        let mut nav = Navigation::default();
        assert!(velyx_navigate(&mut nav, 2, 9, false));
        assert_eq!(nav.filter, 9);
        assert!(!velyx_navigate(&mut nav, 0, 0, false));
        assert!(nav.focus_search);
        assert!(!velyx_navigate(&mut nav, 4, 0, false));
        assert!(nav.details && !nav.focus_search);
        assert!(!velyx_navigate(&mut nav, 5, 0, false));
        assert!(!nav.details);
        velyx_navigate(&mut nav, 6, 1, false);
        assert!(nav.advanced);
        assert!(velyx_navigate(&mut nav, 1, 6, false));
        velyx_navigate(&mut nav, 3, 0, true);
        assert_eq!((nav.page, nav.filter), (0, 0));
        assert!(!nav.advanced);
        velyx_navigate(&mut nav, 1, 4, true);
        assert_eq!(nav.page, 4);
    }

    #[test]
    fn stable_filter_order_and_favourites() {
        let row = |name: &'static CStr, category, essential, enabled, favourite| Entry {
            name: name.as_ptr(),
            category,
            essential,
            enabled,
            favourite,
        };
        let all = [
            row(c"Zoom", 0, 0, 1, 1),
            row(c"Crosshair", 3, 2, 0, 0),
            row(c"Menu", 6, 0, 0, 1),
            row(c"FPS", 2, 1, 0, 0),
            row(c"Armour", 2, 0, 1, 1),
        ];
        let visible = |filter, simple| {
            let mut ids = [0; 5];
            let count = unsafe {
                velyx_visible_modules(all.as_ptr(), all.len(), filter, simple, ids.as_mut_ptr())
            };
            ids[..count].to_vec()
        };
        assert_eq!(visible(0, false), [4, 0, 1, 3]);
        assert_eq!(visible(0, true), [3, 1]);
        assert_eq!(visible(1, true), [0, 2, 4]);
        assert_eq!(visible(3, false), [4, 3]);
        assert_eq!(visible(8, false), [2]);
    }

    #[test]
    fn windows_and_grid_keep_a_partial_last_row() {
        let mut layout = Layout::default();
        for (w, h) in [(0., 0.), (480., 340.), (640., 360.), (1920., 1080.)] {
            velyx_menu_layout(w, h, 12., &mut layout);
            assert!(layout.window.left >= 0. && layout.window.bottom <= h);
            assert!(layout.content.right >= layout.content.left);
            assert!(layout.content.bottom >= layout.content.top);
            assert!(layout.sidebar.right <= layout.header.left);
            assert!(layout.banner.right <= layout.content.right);
            let shown = layout.banner.bottom > layout.banner.top;
            assert_eq!(shown, h >= 1080.);
        }
        let mut grid = Grid::default();
        velyx_menu_grid(900., 1., false, 61, &mut grid);
        assert_eq!((grid.columns, grid.content), (3, 21. * 90.));
        let mut range = Range::default();
        velyx_grid_range(&grid, -20. * 90., 78., 61, &mut range);
        assert_eq!((range.start, range.end), (60, 61));
        velyx_menu_grid(900., 1., true, 8, &mut grid);
        assert_eq!(grid.columns, 2);
        velyx_menu_grid(330., 1.4, false, 45, &mut grid);
        assert_eq!(grid.columns, 1);
    }

    #[test]
    fn scroll_never_leaves_a_blank_view_after_filtering() {
        let mut state = Scroll::default();
        velyx_scroll_step(&mut state, -4., 600., 130., 0., 0.);
        assert_eq!(state.offset, 240.);
        velyx_scroll_step(&mut state, 0., 160., 130., 0., 1.);
        assert_eq!((state.offset, state.target), (30., 30.));
        velyx_scroll_step(&mut state, 0., 120., 130., 0., 1.);
        assert_eq!((state.offset, state.height), (0., 0.));
        velyx_scroll_step(&mut state, -1., 400., 17., 1., 1.);
        assert!(state.thumb + state.height <= 17.);
    }

    #[test]
    fn slider_steps_are_relative_to_minimum_and_endpoints_are_reachable() {
        assert_eq!(velyx_slider_value(30., 100., 1., 11., 3.), 4.);
        assert_eq!(velyx_slider_value(100., 100., 1., 11., 3.), 11.);
        assert_eq!(velyx_slider_value(-10., 100., 1., 11., 3.), 1.);
    }

    #[test]
    fn hud_uses_the_nearest_match_then_keeps_the_whole_group_visible() {
        let mut drag = Movement {
            item: Rect::new(0., 0., 20., 12.),
            group: Rect::new(0., 0., 90., 32.),
            desired: Point { x: 58., y: 100. },
            screen: Point { x: 300., y: 120. },
            grid: 0.,
            snap_edges: 1,
        };
        let others = [Rect::new(52., 5., 100., 10.), Rect::new(59., 5., 110., 10.)];
        assert_eq!(movement(&drag, &others), Point { x: 59., y: 88. });
        drag.grid = 8.;
        drag.snap_edges = 0;
        assert_eq!(movement(&drag, &others), Point { x: 56., y: 88. });
        drag.desired.x = 470.;
        assert_eq!(movement(&drag, &others).x, 210.);
        let mut guides = [Rect::default(); 2];
        assert_eq!(velyx_hud_guides(&others[0], &others[1], &mut guides), 1);
        let mut bar = Rect::default();
        velyx_hud_toolbar(
            &Rect::new(280., 10., 20., 10.),
            &drag.screen,
            180.,
            &mut bar,
        );
        assert!(bar.right < 300. && bar.top > 20.);
    }

    #[test]
    fn static_notifications_fit_both_edges_and_expire_on_time() {
        let mut n = Notice::default();
        let screen = Point { x: 290., y: 480. };
        for right in [true, false] {
            assert!(velyx_notice_step(
                &mut n, &screen, 0., 1., 4., 0., 0., 2, 1., true, right, true
            ));
            assert_eq!(n.card, Rect::new(16., 406., 258., 58.));
            assert_eq!((n.remaining, n.opacity, n.next), (0.75, 1., 66.));
            assert!(!velyx_notice_step(
                &mut n, &screen, 0., 4., 4., 0., 0., 2, 1., false, right, false
            ));
        }
    }

    #[test]
    fn editing_preserves_accents_and_surrogates_across_frames() {
        let mut edit = Edit::default();
        let mut text = [0; 7];
        edit_text(&mut edit, &mut text, &[65, 0xe9, 0xd83c]);
        assert_eq!(&text[..edit.length], "Aé".as_bytes());
        edit_text(&mut edit, &mut text, &[0xdf33, 65]);
        assert_eq!(&text[..edit.length], "Aé🌳".as_bytes());
        edit_text(&mut edit, &mut text, &[8, 8, 66, 13, 67]);
        assert_eq!(&text[..edit.length], b"AB");
        assert_eq!(edit.blur, 1);
        edit_text(&mut edit, &mut text, &[0xdc00, 0xd800, 88, 0x110000]);
        assert_eq!(&text[..edit.length], b"ABX");
        let mut short = [0; 1];
        let mut edit = Edit::default();
        edit_text(&mut edit, &mut short, &[0xe9]);
        assert_eq!((edit.length, edit.changed), (0, 0));
    }
}
