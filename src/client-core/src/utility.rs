//! Game-independent logic for the client and utility event adapters.
//! Pointers passed by the render thread are borrowed for one call. Waypoint
//! names are borrowed from the store until its next edit.
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::{CStr, c_char};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;

unsafe fn text<'a>(s: *const c_char) -> Option<&'a str> {
    if s.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(s) }.to_str().ok()
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Position {
    x: f32,
    y: f32,
    z: f32,
}

impl Position {
    fn valid(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    fn from(entry: &Value) -> Option<Self> {
        let p = Self {
            x: entry["x"].as_f64()? as f32,
            y: entry["y"].as_f64()? as f32,
            z: entry["z"].as_f64()? as f32,
        };
        p.valid().then_some(p)
    }

    fn distance(self, eye: Self) -> f32 {
        ((self.x - eye.x).powi(2) + (self.y - eye.y).powi(2) + (self.z - eye.z).powi(2)).sqrt()
    }
}

fn coordinates(
    p: Position,
    style: &str,
    decimals: i32,
    dimension: i32,
    name: &str,
) -> Option<String> {
    if !p.valid() || name.chars().any(char::is_control) {
        return None;
    }
    let digits = decimals.clamp(0, 3) as usize;
    let Position { x, y, z } = p;
    let mut body = match style {
        "Slash command" => return Some(format!("/tp {x:.digits$} {y:.digits$} {z:.digits$}")),
        "Just the numbers" => format!("{x:.digits$} {y:.digits$} {z:.digits$}"),
        _ => format!("X {x:.digits$}  Y {y:.digits$}  Z {z:.digits$}"),
    };
    if style == "With the dimension" {
        body.push_str(match dimension {
            1 => "  (Nether)",
            2 => "  (The End)",
            _ => "  (Overworld)",
        });
    }
    if !name.is_empty() {
        body = format!("{name}: {body}");
    }
    Some(body)
}

/// # Safety
/// Inputs are NUL-terminated. Output points to capacity writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_coordinates(
    p: Position,
    style: *const c_char,
    decimals: i32,
    dimension: i32,
    name: *const c_char,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let (Some(style), Some(name)) = (unsafe { text(style) }, unsafe { text(name) }) else {
        return 0;
    };
    let Some(s) = coordinates(p, style, decimals, dimension, name) else {
        return 0;
    };
    if out.is_null() || s.len() > capacity {
        return 0;
    }
    unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), out, s.len()) };
    s.len()
}

struct Point {
    position: Position,
    color: [u8; 4],
    name: String,
}

pub struct Waypoints {
    path: PathBuf,
    worlds: BTreeMap<String, Vec<Point>>,
}

enum Edit<'a> {
    Add(Position, &'a str, &'a str),
    Remove(Position, f32),
    Clear,
    // A death is a marker like any other, tagged so that only the last few stay.
    Death(Position, &'a str, &'a str, usize),
    ForgetDeaths,
}

fn is_death(entry: &Value) -> bool {
    entry["kind"] == "death"
}

impl Waypoints {
    fn read(path: &PathBuf) -> io::Result<Value> {
        let data = match fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(json!({})),
            Err(e) => return Err(e),
        };
        let worlds: Value =
            serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data))?;
        if !worlds.is_object() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(worlds)
    }

    // Keep typed points in the render loop. The original JSON, including
    // unknown fields and entries from other versions, is re-read for edits.
    fn index(worlds: &Value) -> BTreeMap<String, Vec<Point>> {
        let mut result = BTreeMap::new();
        if let Some(worlds) = worlds.as_object() {
            for (key, entries) in worlds {
                let Some(entries) = entries.as_array() else {
                    continue;
                };
                let points = entries
                    .iter()
                    .filter_map(|entry| {
                        Some(Point {
                            position: Position::from(entry)?,
                            color: entry["color"]
                                .as_str()
                                .and_then(crate::rgba)
                                .unwrap_or([61, 220, 132, 255]),
                            name: entry["name"].as_str().unwrap_or("Point").to_owned(),
                        })
                    })
                    .collect();
                result.insert(key.clone(), points);
            }
        }
        result
    }

    fn list(&self, world: &str) -> &[Point] {
        self.worlds
            .get(world)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    fn edit(&mut self, world: &str, edit: Edit<'_>) -> io::Result<bool> {
        // Several game instances may share this folder. Lock a stable sidecar,
        // re-read the latest data and atomically replace only a complete file.
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.with_extension("lock"))?;
        lock.try_lock().map_err(io::Error::from)?;
        let mut next = Self::read(&self.path)?;
        let list = next
            .as_object_mut()
            .ok_or(io::ErrorKind::InvalidData)?
            .entry(world)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or(io::ErrorKind::InvalidData)?;
        match edit {
            Edit::Add(p, name, color) if p.valid() => {
                list.push(json!({"name":name,"color":color,"x":p.x,"y":p.y,"z":p.z}));
            }
            Edit::Remove(eye, within) if eye.valid() => {
                let found = list
                    .iter()
                    .enumerate()
                    .filter_map(|(i, entry)| {
                        let distance = Position::from(entry)?.distance(eye);
                        (distance <= within).then_some((i, distance))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                let Some((index, _)) = found else {
                    self.worlds = Self::index(&next);
                    return Ok(false);
                };
                list.remove(index);
            }
            Edit::Clear => list.clear(),
            Edit::Death(p, name, color, keep) if p.valid() => {
                list.push(json!({
                    "name":name,"color":color,"x":p.x,"y":p.y,"z":p.z,"kind":"death"
                }));
                let mut extra = list.iter().filter(|e| is_death(e)).count();
                extra = extra.saturating_sub(keep.max(1));
                list.retain(|entry| {
                    let drop = extra > 0 && is_death(entry);
                    extra -= usize::from(drop);
                    !drop
                });
            }
            Edit::ForgetDeaths => list.retain(|entry| !is_death(entry)),
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let mut file = File::create_new(&tmp)?;
        let write = || -> io::Result<()> {
            file.write_all(&serde_json::to_vec_pretty(&next)?)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, &self.path)
        };
        if let Err(e) = write() {
            let _ = fs::remove_file(tmp);
            return Err(e);
        }
        self.worlds = Self::index(&next);
        Ok(true)
    }
}

/// # Safety
/// The path is a NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_waypoints_open(path: *const c_char) -> *mut Waypoints {
    let Some(path) = (unsafe { text(path) }).map(PathBuf::from) else {
        return std::ptr::null_mut();
    };
    let worlds = Waypoints::read(&path)
        .map(|v| Waypoints::index(&v))
        .unwrap_or_default();
    Box::into_raw(Box::new(Waypoints { path, worlds }))
}

/// # Safety
/// Release each open handle exactly once, after its last use.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_waypoints_close(store: *mut Waypoints) {
    if !store.is_null() {
        drop(unsafe { Box::from_raw(store) })
    }
}

/// # Safety
/// Pass a live store handle and NUL-terminated world identifier.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_waypoints_count(
    store: *const Waypoints,
    world: *const c_char,
) -> usize {
    let (Some(store), Some(world)) = (unsafe { store.as_ref() }, unsafe { text(world) }) else {
        return 0;
    };
    store.list(world).len()
}

/// # Safety
/// Pass a live exclusive handle and NUL-terminated string inputs.
/// Returns 1 for a saved edit, 0 for no nearby marker, -1 for an error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_waypoints_edit(
    store: *mut Waypoints,
    world: *const c_char,
    op: u8,
    p: Position,
    name: *const c_char,
    color: *const c_char,
) -> i32 {
    let (Some(store), Some(world)) = (unsafe { store.as_mut() }, unsafe { text(world) }) else {
        return -1;
    };
    let edit = match op {
        0 => {
            let (Some(name), Some(color)) = (unsafe { text(name) }, unsafe { text(color) }) else {
                return -1;
            };
            Edit::Add(p, name, color)
        }
        1 => Edit::Remove(p, 24.),
        2 => Edit::Clear,
        3 => Edit::ForgetDeaths,
        _ => return -1,
    };
    store.edit(world, edit).map(i32::from).unwrap_or(-1)
}

/// # Safety
/// Pass a live exclusive handle and NUL-terminated string inputs.
/// Keeps the given number of deaths in this world, the new one included.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_waypoints_death(
    store: *mut Waypoints,
    world: *const c_char,
    p: Position,
    name: *const c_char,
    color: *const c_char,
    keep: u32,
) -> bool {
    let (Some(store), Some(world), Some(name), Some(color)) = (
        unsafe { store.as_mut() },
        unsafe { text(world) },
        unsafe { text(name) },
        unsafe { text(color) },
    ) else {
        return false;
    };
    store
        .edit(world, Edit::Death(p, name, color, keep as usize))
        .is_ok()
}

#[repr(C)]
pub struct Marker {
    position: Position,
    color: [u8; 4],
    distance: i32,
    height: i32,
    name: *const u8,
    len: usize,
}

/// # Safety
/// Use a live handle, a NUL-terminated world and writable marker output.
/// Name bytes stay valid until the next edit or close.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_waypoints_get(
    store: *const Waypoints,
    world: *const c_char,
    index: usize,
    eye: Position,
    range: f32,
    out: *mut Marker,
) -> bool {
    let (Some(store), Some(world), Some(out)) =
        (unsafe { store.as_ref() }, unsafe { text(world) }, unsafe {
            out.as_mut()
        })
    else {
        return false;
    };
    let Some(entry) = store.list(world).get(index) else {
        return false;
    };
    let position = entry.position;
    let distance = position.distance(eye);
    if !distance.is_finite() || distance > range {
        return false;
    }
    let name = &entry.name;
    *out = Marker {
        position,
        color: entry.color,
        distance: distance as i32,
        height: (position.y - eye.y).round() as i32,
        name: name.as_ptr(),
        len: name.len(),
    };
    true
}

#[repr(C)]
pub struct XY {
    x: f32,
    y: f32,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_marker_edge(screen: XY, inset: f32, direction: XY) -> XY {
    let center = XY {
        x: screen.x * 0.5,
        y: screen.y * 0.5,
    };
    let dx = direction.x.abs();
    let dy = direction.y.abs();
    if !dx.is_finite() || !dy.is_finite() || dx.max(dy) < 0.001 {
        return center;
    }
    let horizontal = if dx > 0. {
        (center.x - inset).max(0.) / dx
    } else {
        f32::INFINITY
    };
    let vertical = if dy > 0. {
        (center.y - inset).max(0.) / dy
    } else {
        f32::INFINITY
    };
    let step = horizontal.min(vertical);
    XY {
        x: center.x + direction.x * step,
        y: center.y + direction.y * step,
    }
}

// Direct2D consumes four rows of coefficients followed by an offset row.
// Compose lift/gain or contrast, saturation, warmth and colour simulation
// directly. The alpha channel is never changed.
#[repr(C)]
pub struct Grade {
    pub(crate) matrix: [f32; 20],
    strength: f32,
    active: bool,
}

pub(crate) fn grade(scale: f32, offset: f32, saturation: f32, night: f32, kind: &str) -> Grade {
    let simulation = match kind {
        "Protanopia" => Some([[0.567, 0.558, 0.], [0.433, 0.442, 0.242], [0., 0., 0.758]]),
        "Deuteranopia" => Some([[0.625, 0.70, 0.], [0.375, 0.30, 0.30], [0., 0., 0.70]]),
        "Tritanopia" => Some([[0.95, 0., 0.], [0.05, 0.433, 0.475], [0., 0.567, 0.525]]),
        _ => None,
    };
    let active = simulation.is_some()
        || night > 0.001
        || (scale - 1.).abs() > 0.001
        || offset.abs() > 0.001
        || (saturation - 1.).abs() > 0.001;
    let mut matrix = [0.; 20];
    matrix[15] = 1.;
    let warmth = [1., 1. - 0.12 * night, 1. - 0.38 * night];
    for (i, luma) in [0.2126, 0.7152, 0.0722].into_iter().enumerate() {
        for (j, w) in warmth.iter().enumerate() {
            let channel = luma * (1. - saturation) + if i == j { saturation } else { 0. };
            matrix[i * 4 + j] = scale * channel * w;
        }
        matrix[16 + i] = offset * warmth[i];
    }
    if let Some(sim) = simulation {
        for row in matrix.as_chunks_mut::<4>().0 {
            let [r, g, b] = [row[0], row[1], row[2]];
            for j in 0..3 {
                row[j] = r * sim[0][j] + g * sim[1][j] + b * sim[2][j];
            }
        }
    }
    Grade {
        matrix,
        strength: 1.,
        active,
    }
}

fn bounded(value: f32, low: f32, high: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.clamp(low, high)
    } else {
        default
    }
}

/// # Safety
/// Kind points to a NUL-terminated option name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_screen_grade(
    night: f32,
    saturation: f32,
    contrast: f32,
    kind: *const c_char,
) -> Grade {
    let c = bounded(contrast, 0.5, 1.8, 1.);
    grade(
        c,
        0.5 * (1. - c),
        bounded(saturation, 0., 2., 1.),
        bounded(night, 0., 1., 0.),
        unsafe { text(kind) }.unwrap_or_default(),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_brightness(
    current: f32,
    delta: f32,
    fade: f32,
    lift: f32,
    gain: f32,
    saturation: f32,
) -> Grade {
    let t = if fade > 0.01 {
        crate::modules::velyx_transition(current, 1., delta, fade.recip())
    } else {
        1.
    };
    let lift = bounded(lift, 0., 0.8, 0.) * t;
    let gain = 1. + (bounded(gain, 0.8, 1.6, 1.) - 1.) * t;
    let sat = 1. + (bounded(saturation, 0.6, 1.8, 1.) - 1.) * t;
    let mut g = grade((1. - lift) * gain, lift * gain, sat, 0., "");
    g.strength = t;
    g.active &= t > 0.01;
    g
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_tint_fade(life: f32, delta: f32, duration: f32) -> f32 {
    bounded(life - delta.max(0.) / duration.max(0.05), 0., 1., 0.)
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_damage_strength(intensity: f32, damage: f32, scaled: bool) -> f32 {
    let scale = if scaled {
        bounded(damage / 10., 0.25, 1.5, 1.)
    } else {
        1.
    };
    bounded(intensity * scale, 0., 1., 0.)
}

#[repr(C)]
pub struct Capture {
    remaining: u8,
    hide_hud: bool,
    hide_ui: bool,
    ready: bool,
}

// RenderTop already contains this frame's overlays. Wait for two fresh
// presentations when hiding anything. Repeated keys cannot restart the wait.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_capture_step(
    remaining: u8,
    requested: bool,
    hud: bool,
    ui: bool,
) -> Capture {
    let start = remaining == 0 && requested;
    let wait = start && (hud || ui);
    Capture {
        remaining: if wait { 2 } else { remaining.saturating_sub(1) },
        hide_hud: start && hud,
        hide_ui: start && ui,
        ready: remaining == 1 || (start && !wait),
    }
}

// The shared HUD ring only covers the last few seconds. Keep this sample
// private to avoid both truncating long runs and resetting the live HUD.
#[derive(Default)]
pub struct Benchmark {
    elapsed: f64,
    frames: Vec<f32>,
}

#[repr(C)]
#[derive(Default)]
pub struct Reading {
    progress: f32,
    remaining: i32,
    average: i32,
    low: i32,
    tier: i32,
}

impl Benchmark {
    fn sample(&mut self, delta: f32, duration: i32) -> Reading {
        let duration = f64::from(duration.clamp(5, 120));
        if delta.is_finite() && delta > 0. {
            // Bound storage even with an invalid sub-microsecond timer.
            let dt = delta.max(0.0001);
            self.elapsed += f64::from(dt);
            self.frames.push(dt);
        }
        let remaining = (duration - self.elapsed).max(0.).ceil() as i32;
        let progress = (self.elapsed / duration).min(1.) as f32;
        if remaining > 0 {
            return Reading {
                progress,
                remaining,
                ..Reading::default()
            };
        }
        let count = self.frames.len();
        let slow = count.div_ceil(100);
        self.frames
            .select_nth_unstable_by(slow - 1, |a, b| b.total_cmp(a));
        let elapsed: f64 = self.frames[..slow].iter().copied().map(f64::from).sum();
        let average = (count as f64 / self.elapsed).round() as i32;
        let low = (slow as f64 / elapsed).round() as i32;
        let tier = if average >= 200 && low >= 120 {
            3
        } else if average >= 120 && low >= 60 {
            2
        } else if average >= 60 {
            1
        } else {
            0
        };
        Reading {
            progress,
            remaining,
            average,
            low,
            tier,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_benchmark_start() -> *mut Benchmark {
    Box::into_raw(Box::default())
}

/// # Safety
/// Pass an exclusive live benchmark handle until remaining reaches zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_benchmark_sample(
    handle: *mut Benchmark,
    delta: f32,
    duration: i32,
) -> Reading {
    unsafe { handle.as_mut() }
        .map(|b| b.sample(delta, duration))
        .unwrap_or_default()
}

/// # Safety
/// Release each started benchmark exactly once after its last sample.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_benchmark_free(handle: *mut Benchmark) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_wait_for_clean_frames_only_when_requested() {
        let start = velyx_capture_step(0, true, false, true);
        assert!(start.hide_ui && !start.hide_hud && !start.ready);
        let next = velyx_capture_step(start.remaining, true, true, true);
        assert!(!next.ready && !next.hide_hud);
        let last = velyx_capture_step(next.remaining, false, false, false);
        assert!(last.ready);
        assert_eq!(last.remaining, 0);
        assert!(!velyx_capture_step(0, false, false, false).ready);
        assert!(velyx_capture_step(0, true, false, false).ready);
    }

    #[test]
    fn coordinates_keep_all_layouts_and_reject_invalid_input() {
        let p = Position {
            x: -2.75,
            y: 61.,
            z: 3.,
        };
        assert_eq!(
            coordinates(p, "Plain", 2, 0, "").unwrap(),
            "X -2.75  Y 61.00  Z 3.00"
        );
        assert_eq!(
            coordinates(p, "With the dimension", 0, 1, "Zoé").unwrap(),
            "Zoé: X -3  Y 61  Z 3  (Nether)"
        );
        assert_eq!(
            coordinates(p, "Just the numbers", 0, 0, "").unwrap(),
            "-3 61 3"
        );
        assert_eq!(
            coordinates(p, "Slash command", 99, 0, "Zoé").unwrap(),
            "/tp -2.750 61.000 3.000"
        );
        assert!(coordinates(p, "Plain", 0, 0, "bad\nname").is_none());
        assert!(coordinates(Position { x: f32::NAN, ..p }, "Plain", 0, 0, "").is_none());
        let mut tiny = [1u8; 2];
        let size = unsafe {
            velyx_coordinates(
                p,
                c"Plain".as_ptr(),
                0,
                0,
                c"".as_ptr(),
                tiny.as_mut_ptr(),
                tiny.len(),
            )
        };
        assert_eq!(size, 0);
        assert_eq!(tiny, [1, 1]);
    }

    #[test]
    fn edits_merge_worlds_and_preserve_corrupt_files() {
        let dir = std::env::temp_dir().join(format!(
            "velyx-utility-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("waypoints.json");
        fs::write(&path, br#"{"other":[{"metadata":42}],"A":[{"x":null}]}"#).unwrap();
        let mut a = Waypoints {
            path: path.clone(),
            worlds: BTreeMap::new(),
        };
        let mut b = Waypoints {
            path: path.clone(),
            worlds: BTreeMap::new(),
        };
        let origin = Position::default();
        let far = Position { x: 30., ..origin };
        a.edit("A", Edit::Add(far, "Far", "#fff")).unwrap();
        b.edit("A", Edit::Add(origin, "Home", "#abcdef7f")).unwrap();
        assert_eq!(b.list("A").len(), 2);
        let mut marker = std::mem::MaybeUninit::<Marker>::zeroed();
        let loaded =
            unsafe { velyx_waypoints_get(&b, c"A".as_ptr(), 1, origin, 25., marker.as_mut_ptr()) };
        assert!(loaded);
        let marker = unsafe { marker.assume_init() };
        assert_eq!(marker.color, [171, 205, 239, 127]);
        assert_eq!(marker.len, 4);
        assert!(a.edit("A", Edit::Remove(origin, 24.)).unwrap());
        assert!(!b.edit("A", Edit::Remove(origin, 24.)).unwrap());
        assert_eq!(b.list("A")[0].name, "Far");
        b.edit("A", Edit::Clear).unwrap();
        assert_eq!(
            Waypoints::read(&path).unwrap(),
            json!({"other":[{"metadata":42}],"A":[]})
        );
        fs::write(&path, "{").unwrap();
        assert!(a.edit("other", Edit::Clear).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deaths_replace_the_oldest_death_and_never_a_marker() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Waypoints {
            path: dir.path().join("waypoints.json"),
            worlds: BTreeMap::new(),
        };
        let at = Position::default();
        store
            .edit("A", Edit::Death(at, "First", "#f00", 3))
            .unwrap();
        store.edit("A", Edit::Add(at, "Home", "#fff")).unwrap();
        for name in ["Second", "Third", "Fourth"] {
            store.edit("A", Edit::Death(at, name, "#f00", 2)).unwrap();
        }
        let names = |s: &Waypoints| {
            s.list("A")
                .iter()
                .map(|p| p.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&store), ["Home", "Third", "Fourth"]);
        let lost = Position { x: f32::NAN, ..at };
        assert!(store.edit("A", Edit::Death(lost, "?", "#f00", 2)).is_err());
        store.edit("A", Edit::ForgetDeaths).unwrap();
        assert_eq!(names(&store), ["Home"]);
    }

    #[test]
    fn edge_projection_handles_an_oversized_margin() {
        let screen = XY { x: 120., y: 100. };
        let edge = velyx_marker_edge(screen, 10., XY { x: -2., y: 1. });
        assert_eq!((edge.x, edge.y), (10., 75.));
        let tiny = velyx_marker_edge(XY { x: 2., y: 2. }, 30., XY { x: 0., y: -1. });
        assert_eq!((tiny.x, tiny.y), (1., 1.));
    }

    #[test]
    fn neutral_filters_skip_work_and_active_filters_keep_alpha() {
        let neutral = grade(1., 0., 1., 0., "None");
        assert!(!neutral.active);
        for kind in ["Protanopia", "Deuteranopia", "Tritanopia"] {
            let g = grade(1., 0., 1., 0., kind);
            assert!(g.active);
            assert_eq!(g.matrix[15], 1.);
            assert_eq!(g.matrix[19], 0.);
            for j in 0..3 {
                assert!((g.matrix[j] + g.matrix[j + 4] + g.matrix[j + 8] - 1.).abs() < 1e-5);
            }
        }
        let bright = velyx_brightness(0., 0.01, 0., 0.5, 1.2, 1.);
        assert_eq!(bright.strength, 1.);
        assert!((bright.matrix[16] - 0.6).abs() < 1e-5);
        assert!((bright.matrix[0] - 0.6).abs() < 1e-5);
    }

    #[test]
    fn tint_never_amplifies_on_negative_time() {
        assert_eq!(velyx_tint_fade(0.5, -1., 0.25), 0.5);
        assert_eq!(velyx_tint_fade(0.1, 1., 0.25), 0.);
        assert_eq!(velyx_damage_strength(0.5, 10., true), 0.5);
        assert_eq!(velyx_damage_strength(0.9, 100., true), 1.);
        assert_eq!(velyx_damage_strength(0.9, 100., false), 0.9);
    }

    #[test]
    fn benchmark_includes_slow_frames_from_the_start_of_the_run() {
        let mut run = Benchmark::default();
        assert_eq!(run.sample(f32::NAN, 5).remaining, 5);
        for _ in 0..10 {
            run.sample(0.125, 5);
        }
        let mut result = Reading::default();
        for _ in 0..960 {
            result = run.sample(1. / 256., 5);
        }
        assert_eq!(result.remaining, 0);
        assert_eq!(result.average, 194);
        assert_eq!(result.low, 8);
        assert_eq!(result.tier, 1);
        assert_eq!(result.progress, 1.);
    }
}
