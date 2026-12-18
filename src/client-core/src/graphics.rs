//! Direct2D calculations and DirectWrite cache policy. The render thread owns
//! the COM objects. Rust owns their keys and only hands back slot numbers.
use crate::utility::grade;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hash, RandomState};

type Matrix = [f32; 20];

/// Direct2D uses row vectors. Applying A then B also transforms A's offset.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_matrix_multiply(a: &Matrix, b: &Matrix, out: &mut Matrix) {
    for (i, row) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        for (j, value) in row.iter_mut().enumerate() {
            *value = if i == 4 { b[16 + j] } else { 0. };
            for k in 0..4 {
                *value += a[i * 4 + k] * b[k * 4 + j];
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_matrix(
    scale: f32,
    offset: f32,
    saturation: f32,
    warmth: f32,
    simulation: u32,
    out: &mut Matrix,
) {
    let kind = match simulation {
        1 => "Protanopia",
        2 => "Deuteranopia",
        3 => "Tritanopia",
        _ => "",
    };
    *out = grade(scale, offset, saturation, warmth, kind).matrix;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pixels {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

/// Round after clipping. Rounding just the width can underallocate a buffer
/// when both endpoints are fractional or the overlay crosses a screen edge.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_snapshot_region(
    rect: Bounds,
    width: f32,
    height: f32,
    out: &mut Pixels,
) -> bool {
    if ![width, height, rect.left, rect.top, rect.right, rect.bottom]
        .into_iter()
        .all(f32::is_finite)
        || width < 1.
        || height < 1.
        || rect.left >= rect.right
        || rect.top >= rect.bottom
    {
        return false;
    }
    *out = Pixels {
        left: rect.left.floor().max(0.) as u32,
        top: rect.top.floor().max(0.) as u32,
        right: rect.right.ceil().min(width) as u32,
        bottom: rect.bottom.ceil().min(height) as u32,
    };
    out.right > out.left && out.bottom > out.top
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_gradient_line(rect: Bounds, degrees: f32, out: &mut Bounds) {
    let half_width = (rect.right - rect.left) * 0.5;
    let half_height = (rect.bottom - rect.top) * 0.5;
    let center = (rect.left + half_width, rect.top + half_height);
    let (dy, dx) = degrees.to_radians().sin_cos();
    let extent = dx.abs() * half_width + dy.abs() * half_height;
    *out = Bounds {
        left: center.0 - dx * extent,
        top: center.1 - dy * extent,
        right: center.0 + dx * extent,
        bottom: center.1 + dy * extent,
    };
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_arc_line(
    x: f32,
    y: f32,
    radius: f32,
    start: f32,
    sweep: f32,
    out: &mut Bounds,
) {
    let (sin, cos) = start.to_radians().sin_cos();
    let (last_sin, last_cos) = (start + sweep).to_radians().sin_cos();
    *out = Bounds {
        left: x + cos * radius,
        top: y + sin * radius,
        right: x + last_cos * radius,
        bottom: y + last_sin * radius,
    };
}

#[repr(C)]
#[derive(Default, Copy, Clone, Debug)]
pub struct Shadow {
    grow: f32,
    alpha: f32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_shadow_layers(spread: f32, alpha: f32, out: &mut [Shadow; 24]) -> usize {
    if !spread.is_finite() || spread <= 0. || !alpha.is_finite() || alpha <= 0. {
        return 0;
    }
    let steps = spread.clamp(1., 24.) as usize;
    // The outermost layer of the quadratic falloff is transparent.
    for (i, layer) in out[..steps - 1].iter_mut().enumerate() {
        let t = (steps - 1 - i) as f32 / steps as f32;
        *layer = Shadow {
            grow: spread * t,
            alpha: alpha * (1. - t) * (1. - t) * 0.6,
        };
    }
    steps - 1
}

// Byte ranges refer to the caller's string. The renderer can draw each one
// immediately and stop scanning once the horizontal clip limit is reached.
#[repr(C)]
#[derive(Debug, Default)]
pub struct TextRun {
    start: usize,
    end: usize,
    // ARGB, zero restores the caller's original colour.
    color: u32,
    bold: bool,
    italic: bool,
}

const PALETTE: [u32; 16] = [
    0xff000000, 0xff0000aa, 0xff00aa00, 0xff00aaaa, 0xffaa0000, 0xffaa00aa, 0xffffaa00, 0xffaaaaaa,
    0xff555555, 0xff5555ff, 0xff55ff55, 0xff55ffff, 0xffff5555, 0xffff55ff, 0xffffff55, 0xffffffff,
];

fn next_run(bytes: &[u8], run: &mut TextRun) -> bool {
    run.start = run.end;
    while run.end < bytes.len() {
        let i = run.end;
        // An isolated 0xa7 is the legacy one-byte section sign. Do not
        // interpret the continuation byte of ç or another UTF-8 letter as one.
        let (prefix, code) = match bytes[i..] {
            [0xc2, 0xa7, code, ..] if code.is_ascii() => (2, code),
            [0xa7, code, ..] if code.is_ascii() => (1, code),
            _ => {
                let len = match bytes[i] {
                    0xc2..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf4 => 4,
                    _ => 1,
                };
                run.end += len.min(bytes.len() - i);
                continue;
            }
        };
        if run.end != run.start {
            return true;
        }
        match code.to_ascii_lowercase() {
            b'l' => run.bold = true,
            b'o' => run.italic = true,
            b'r' => {
                run.color = 0;
                run.bold = false;
                run.italic = false;
            }
            c => {
                if let Some(index) = char::from(c).to_digit(16) {
                    run.color = PALETTE[index as usize];
                }
            }
        }
        run.end += prefix + 1;
        run.start = run.end;
    }
    run.end != run.start
}

/// # Safety
/// The input must be readable for len bytes. The cursor is zeroed before
/// the first call and kept only for the current string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_next_text_run(
    data: *const u8,
    len: usize,
    run: &mut TextRun,
) -> bool {
    if data.is_null() || run.end > len {
        return false;
    }
    next_run(unsafe { std::slice::from_raw_parts(data, len) }, run)
}

// Borrowed request. Exactly compare all fields and byte strings on hits,
// including when two distinct strings happen to share the same hash.
#[repr(C)]
pub struct FontRequest {
    text: *const u8,
    len: usize,
    family: *const u8,
    family_len: usize,
    size: f32,
    width: f32,
    height: f32,
    spacing: f32,
    weight: u32,
    flags: u32,
}

#[derive(Hash, Copy, Clone)]
struct CacheKey<'a> {
    text: &'a [u8],
    family: &'a [u8],
    options: [u32; 6],
}

impl FontRequest {
    unsafe fn key(&self) -> CacheKey<'_> {
        let bits = |f: f32| if f == 0. { 0 } else { f.to_bits() };
        let bytes = |p: *const u8, n| {
            if n == 0 {
                &[][..]
            } else {
                unsafe { std::slice::from_raw_parts(p, n) }
            }
        };
        CacheKey {
            text: bytes(self.text, self.len),
            family: bytes(self.family, self.family_len),
            options: [
                bits(self.size),
                bits(self.width),
                bits(self.height),
                bits(self.spacing),
                self.weight,
                self.flags,
            ],
        }
    }
}

#[derive(Default)]
struct Entry {
    hash: u64,
    text: Vec<u8>,
    family: Vec<u8>,
    options: [u32; 6],
    prev: Option<usize>,
    next: Option<usize>,
}

impl Entry {
    fn matches(&self, key: CacheKey<'_>) -> bool {
        self.options == key.options && self.text == key.text && self.family == key.family
    }
    fn assign(&mut self, hash: u64, key: CacheKey<'_>) {
        self.hash = hash;
        self.options = key.options;
        self.text.clear();
        self.text.extend_from_slice(key.text);
        self.family.clear();
        self.family.extend_from_slice(key.family);
    }
}

#[repr(C)]
#[derive(Debug, PartialEq, Eq)]
pub struct CacheSlot {
    index: usize,
    hit: bool,
}

/// Bounded exact LRU. Entry indices stay stable across list operations.
/// The two byte buffers per slot are reused when its layout is replaced.
pub struct RenderCache {
    hash: RandomState,
    by_hash: HashMap<u64, usize>,
    entries: Vec<Entry>,
    limit: usize,
    newest: Option<usize>,
    oldest: Option<usize>,
}

impl RenderCache {
    fn new(limit: usize) -> Self {
        Self {
            hash: RandomState::new(),
            by_hash: HashMap::with_capacity(limit),
            entries: Vec::with_capacity(limit),
            limit,
            newest: None,
            oldest: None,
        }
    }

    fn promote(&mut self, index: usize) {
        if self.newest == Some(index) {
            return;
        }
        let (prev, next) = (self.entries[index].prev, self.entries[index].next);
        if let Some(p) = prev {
            self.entries[p].next = next;
        }
        if let Some(n) = next {
            self.entries[n].prev = prev;
        }
        if self.oldest == Some(index) {
            self.oldest = prev;
        }
        self.entries[index].next = self.newest;
        self.entries[index].prev = None;
        if let Some(head) = self.newest {
            self.entries[head].prev = Some(index);
        }
        self.newest = Some(index);
        self.oldest.get_or_insert(index);
    }

    fn select(&mut self, key: CacheKey<'_>) -> CacheSlot {
        let hash = self.hash.hash_one(key);
        let index = if let Some(&slot) = self.by_hash.get(&hash) {
            // A collision evicts only that slot instead of returning the wrong layout.
            if self.entries[slot].matches(key) {
                self.promote(slot);
                return CacheSlot {
                    index: slot,
                    hit: true,
                };
            }
            slot
        } else if self.entries.len() < self.limit {
            self.entries.push(Entry::default());
            self.entries.len() - 1
        } else {
            let last = self.oldest.expect("non-empty LRU");
            self.by_hash.remove(&self.entries[last].hash);
            last
        };
        self.entries[index].assign(hash, key);
        self.by_hash.insert(hash, index);
        self.promote(index);
        CacheSlot { index, hit: false }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_render_cache_new(capacity: usize) -> *mut RenderCache {
    if !(1..=4096).contains(&capacity) {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(RenderCache::new(capacity)))
}

/// # Safety
/// Drop the matching native cache once, after its last use.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_render_cache_drop(cache: *mut RenderCache) {
    if !cache.is_null() {
        drop(unsafe { Box::from_raw(cache) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_render_cache_size(cache: &RenderCache) -> usize {
    cache.entries.len()
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_render_cache_clear(cache: &mut RenderCache) {
    cache.entries.clear();
    cache.by_hash.clear();
    cache.newest = None;
    cache.oldest = None;
}

/// # Safety
/// The font family and text in the request are borrowed for this call.
/// Non-empty strings must point to readable buffers of their stated size.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_render_cache_slot(
    cache: &mut RenderCache,
    request: &FontRequest,
) -> CacheSlot {
    cache.select(unsafe { request.key() })
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewSize {
    width: u32,
    height: u32,
}

/// The gallery only shows thumbnails. Even a very large input should
/// occupy at most 512 * 512 * 4 bytes in the decoded bitmap cache.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_preview_size(width: u32, height: u32) -> PreviewSize {
    let edge = width.max(height);
    if edge <= 512 || width == 0 || height == 0 {
        return PreviewSize { width, height };
    }
    let scaled = |side: u32| ((u64::from(side) * 512) / u64::from(edge)).max(1) as u32;
    PreviewSize {
        width: scaled(width),
        height: scaled(height),
    }
}

/// # Safety
/// Pass the backing bytes of the native file name, valid for this call.
/// The caller uses a separate cache for images and text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_preview_slot(
    cache: &mut RenderCache,
    data: *const u8,
    len: usize,
) -> CacheSlot {
    let path = unsafe { std::slice::from_raw_parts(data, len) };
    cache.select(CacheKey {
        text: path,
        family: &[],
        options: [0; 6],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(pixel: [f32; 4], matrix: &Matrix) -> [f32; 4] {
        std::array::from_fn(|j| {
            (0..4).fold(matrix[16 + j], |sum, i| sum + pixel[i] * matrix[i * 4 + j])
        })
    }
    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 0.0001, "{a} != {b}");
    }

    #[test]
    fn grading_preserves_alpha_and_composes_offsets_in_draw_order() {
        let mut a = [0.; 20];
        let mut b = [0.; 20];
        let mut combined = [0.; 20];
        velyx_matrix(1.3, -0.15, 1.4, 0.3, 1, &mut a);
        velyx_matrix(0.75, 0.25, 0.8, 0.2, 3, &mut b);
        velyx_matrix_multiply(&a, &b, &mut combined);
        for pixel in [[0., 0., 0., 1.], [0.12, 0.75, 0.6, 0.75], [1., 1., 1., 1.]] {
            let got = apply(pixel, &combined);
            let want = apply(apply(pixel, &a), &b);
            for (g, w) in got.into_iter().zip(want) {
                near(g, w);
            }
            assert_eq!(got[3], pixel[3]);
        }
    }

    #[test]
    fn grading_keeps_reference_colours_and_neutral_values() {
        let mut m = [0.; 20];
        let red = [1., 0., 0., 1.];
        velyx_matrix(1., 0., 1., 0., 0, &mut m);
        assert_eq!(apply(red, &m), red);
        velyx_matrix(1., 0., 0., 0., 0, &mut m);
        assert_eq!(apply(red, &m), [0.2126, 0.2126, 0.2126, 1.]);
        for (simulation, expected) in [
            (1, [0.567, 0.558, 0., 1.]),
            (2, [0.625, 0.70, 0., 1.]),
            (3, [0.95, 0., 0., 1.]),
        ] {
            velyx_matrix(1., 0., 1., 0., simulation, &mut m);
            assert_eq!(apply(red, &m), expected);
        }
    }

    #[test]
    fn formatting_uses_borrowed_utf8_and_resets_styling() {
        let bytes = "Façade §a§lété §O!§R🤝§".as_bytes();
        let mut run = TextRun::default();
        for (part, color, bold, italic) in [
            ("Façade ", 0, false, false),
            ("été ", 0xff55ff55, true, false),
            ("!", 0xff55ff55, true, true),
            ("🤝§", 0, false, false),
        ] {
            assert!(next_run(bytes, &mut run));
            assert_eq!(&bytes[run.start..run.end], part.as_bytes());
            assert_eq!((run.color, run.bold, run.italic), (color, bold, italic));
        }
        assert!(!next_run(bytes, &mut run));
        let mut run = TextRun::default();
        assert!(next_run(b"\xa70black", &mut run));
        assert_eq!(run.color, 0xff000000);
    }

    #[test]
    fn capture_clips_before_converting_to_pixel_coordinates() {
        let mut out = Pixels::default();
        let mut rect = Bounds {
            left: 10.4,
            top: -1.7,
            right: 11.5,
            bottom: 68.,
        };
        assert!(velyx_snapshot_region(rect, 120., 60., &mut out));
        assert_eq!(
            out,
            Pixels {
                left: 10,
                top: 0,
                right: 12,
                bottom: 60
            }
        );
        rect.left = -40.;
        rect.right = -1.;
        assert!(!velyx_snapshot_region(rect, 120., 60., &mut out));
        rect.right = f32::NAN;
        assert!(!velyx_snapshot_region(rect, 120., 60., &mut out));
    }

    #[test]
    fn geometry_remains_inside_original_bounds_and_skips_empty_layers() {
        let mut out = Bounds::default();
        velyx_gradient_line(
            Bounds {
                left: 12.,
                top: 24.,
                right: 48.,
                bottom: 44.,
            },
            0.,
            &mut out,
        );
        assert_eq!(
            out,
            Bounds {
                left: 12.,
                top: 34.,
                right: 48.,
                bottom: 34.
            }
        );
        velyx_arc_line(3., 4., 5., 90., -90., &mut out);
        near(out.left, 3.);
        near(out.top, 9.);
        near(out.right, 8.);
        near(out.bottom, 4.);
        let mut layers = [Shadow::default(); 24];
        assert_eq!(velyx_shadow_layers(64., 0., &mut layers), 0);
        let count = velyx_shadow_layers(48., 1., &mut layers);
        assert_eq!(count, 23);
        assert!(
            layers[..count]
                .windows(2)
                .all(|p| p[0].alpha < p[1].alpha && p[0].grow > p[1].grow)
        );
    }

    #[test]
    fn gallery_previews_bound_memory_and_retain_aspect() {
        assert_eq!(
            velyx_preview_size(3840, 2160),
            PreviewSize {
                width: 512,
                height: 288
            }
        );
        assert_eq!(
            velyx_preview_size(1080, 1920),
            PreviewSize {
                width: 288,
                height: 512
            }
        );
        assert_eq!(
            velyx_preview_size(17, 21),
            PreviewSize {
                width: 17,
                height: 21
            }
        );
        assert_eq!(
            velyx_preview_size(u32::MAX, 1),
            PreviewSize {
                width: 512,
                height: 1
            }
        );
    }

    #[test]
    fn render_cache_reuses_entries_in_exact_lru_order() {
        let mut cache = RenderCache::new(8);
        let mut lru = Vec::<u8>::new();
        let mut slots = [None; 8];
        for i in 0..4000u32 {
            let id = ((i * i * 3 + i * 31 + i / 7) % 13) as u8;
            let stored = lru.iter().position(|&x| x == id);
            let slot = cache.select(CacheKey {
                text: &[id],
                family: b"Space Grotesk",
                options: [0; 6],
            });
            assert_eq!(slot.hit, stored.is_some());
            if let Some(position) = stored {
                lru.remove(position);
                assert_eq!(slots[slot.index], Some(id));
            } else if lru.len() == 8 {
                assert_eq!(slots[slot.index], lru.pop());
            }
            slots[slot.index] = Some(id);
            lru.insert(0, id);
            assert_eq!(velyx_render_cache_size(&cache), lru.len());
        }
        velyx_render_cache_clear(&mut cache);
        assert_eq!(velyx_render_cache_size(&cache), 0);
        assert_eq!(
            cache.select(CacheKey {
                text: b"x",
                family: b"",
                options: [0; 6]
            }),
            CacheSlot {
                index: 0,
                hit: false
            }
        );
    }

    #[test]
    fn font_keys_include_style_bounds_and_spacing_without_signed_zero_misses() {
        let mut cache = RenderCache::new(2);
        let mut req = FontRequest {
            text: b"FPS".as_ptr(),
            len: 3,
            family: b"Arial".as_ptr(),
            family_len: 5,
            size: 18.,
            width: 100.,
            height: 42.,
            spacing: 0.,
            weight: 400,
            flags: 0,
        };
        let mut probe = |q: &FontRequest| unsafe { velyx_render_cache_slot(&mut cache, q) }.hit;
        assert!(!probe(&req));
        req.spacing = -0.;
        assert!(probe(&req));
        req.width = 200.;
        assert!(!probe(&req));
        req.spacing = 2.;
        assert!(!probe(&req));
        req.flags = 2;
        assert!(!probe(&req));
        req.family = b"Inter".as_ptr();
        assert!(!probe(&req));
        assert!(probe(&req));
    }
}
