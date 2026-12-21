//! Persistent session statistics, local journals and release checks.
//! All input strings are borrowed for a single call. Owned strings are released
//! by velyx_feature_free, journal strings when the corresponding rows are freed.
use semver::Version;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::{CStr, CString, c_char};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const DAY_LIMIT: usize = 400;
const ROW_LIMIT: usize = 500;

pub(crate) unsafe fn text<'a>(s: *const c_char) -> &'a str {
    if s.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(s) }.to_str().unwrap_or_default()
}

pub(crate) fn owned(s: String) -> *mut c_char {
    CString::new(s).unwrap_or_default().into_raw()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_feature_free(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

pub(crate) fn read(path: &Path, fallback: Value) -> io::Result<Value> {
    let bytes = match fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(fallback),
        Err(e) => return Err(e),
    };
    let value: Value =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?;
    if value.is_array() != fallback.is_array() || value.is_object() != fallback.is_object() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(value)
}

pub(crate) fn save(path: &Path, doc: &Value) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut output = tempfile::NamedTempFile::new_in(parent)?;
    output.write_all(&serde_json::to_vec_pretty(doc)?)?;
    output.persist(path).map_err(|e| e.error)?;
    Ok(())
}

// The local calendar is sampled once per second. Civil-day arithmetic avoids
// repeating a date or skipping a date around daylight saving transitions.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) struct Day(pub u16, pub u16, pub u16);

impl Day {
    fn month_length(year: u16, month: u16) -> u16 {
        match month {
            4 | 6 | 9 | 11 => 30,
            2 if year.is_multiple_of(400)
                || (year.is_multiple_of(4) && !year.is_multiple_of(100)) =>
            {
                29
            }
            2 => 28,
            _ => 31,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        if s.len() != 10 || !s.is_ascii() || &s[4..5] != "-" || &s[7..8] != "-" {
            return None;
        }
        let d = Self(
            s[..4].parse().ok()?,
            s[5..7].parse().ok()?,
            s[8..].parse().ok()?,
        );
        (d.0 > 0 && (1..=12).contains(&d.1) && (1..=Self::month_length(d.0, d.1)).contains(&d.2))
            .then_some(d)
    }

    pub fn previous(self) -> Self {
        match self {
            Self(y, 1, 1) => Self(y.saturating_sub(1), 12, 31),
            Self(y, m, 1) => Self(y, m - 1, Self::month_length(y, m - 1)),
            Self(y, m, d) => Self(y, m, d - 1),
        }
    }

    pub fn key(self) -> String {
        format!("{:04}-{:02}-{:02}", self.0, self.1, self.2)
    }

    fn local() -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::{
                Foundation::SYSTEMTIME, System::SystemInformation::GetLocalTime,
            };
            let mut date = SYSTEMTIME::default();
            unsafe { GetLocalTime(&mut date) };
            Self(date.wYear, date.wMonth, date.wDay)
        }
        // The native client is Windows only. Tests inject their own calendar.
        #[cfg(not(windows))]
        Self(1970, 1, 1)
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Totals {
    today: i64,
    week: i64,
    total: i64,
    peak: i64,
    uncommitted: i64,
}

#[derive(Default)]
struct Ledger {
    days: BTreeMap<Day, i64>,
    extra: serde_json::Map<String, Value>,
}

impl Ledger {
    fn load(path: &Path) -> io::Result<Self> {
        let doc = read(path, json!({}))?;
        let mut ledger = Self::default();
        for (k, v) in doc.as_object().ok_or(io::ErrorKind::InvalidData)? {
            if let Some(day) = Day::parse(k) {
                let seconds = v
                    .as_i64()
                    .filter(|n| *n >= 0)
                    .ok_or(io::ErrorKind::InvalidData)?;
                ledger.days.insert(day, seconds);
            } else {
                ledger.extra.insert(k.clone(), v.clone());
            }
        }
        ledger.trim();
        Ok(ledger)
    }

    fn trim(&mut self) {
        while self.days.len() > DAY_LIMIT {
            self.days.pop_first();
        }
    }

    fn add(&mut self, day: Day, seconds: i64) {
        if seconds > 0 {
            let count = self.days.entry(day).or_default();
            *count = count.saturating_add(seconds);
            self.trim();
        }
    }

    fn store(&self, path: &Path) -> io::Result<()> {
        let mut map = self.extra.clone();
        map.extend(
            self.days
                .iter()
                .map(|(day, seconds)| (day.key(), Value::from(*seconds))),
        );
        save(path, &Value::Object(map))
    }
}

struct Clock {
    path: PathBuf,
    ledger: Ledger,
    current: Day,
    pending: i64,
    fraction: f64,
    dirty: bool,
    writable: bool,
    committed: Totals,
}

impl Clock {
    fn open(path: PathBuf, current: Day) -> Self {
        let ledger = Ledger::load(&path);
        let mut clock = Self {
            path,
            writable: ledger.is_ok(),
            ledger: ledger.unwrap_or_default(),
            current,
            pending: 0,
            fraction: 0.,
            dirty: false,
            committed: Totals::default(),
        };
        clock.recount();
        clock
    }

    fn recount(&mut self) {
        let mut from = self.current;
        for _ in 1..7 {
            from = from.previous();
        }
        self.committed = Totals {
            today: self.ledger.days.get(&self.current).copied().unwrap_or(0),
            week: self
                .ledger
                .days
                .range(from..=self.current)
                .fold(0_i64, |sum, (_, n)| sum.saturating_add(*n)),
            total: self
                .ledger
                .days
                .values()
                .copied()
                .fold(0_i64, i64::saturating_add),
            peak: self.ledger.days.values().copied().max().unwrap_or(0),
            uncommitted: 0,
        };
    }

    fn totals(&self) -> Totals {
        let t = self.committed;
        let today = t.today.saturating_add(self.pending);
        Totals {
            today,
            week: t.week.saturating_add(self.pending),
            total: t.total.saturating_add(self.pending),
            peak: t.peak.max(today),
            uncommitted: self.pending,
        }
    }

    fn flush(&mut self) -> bool {
        if self.pending > 0 {
            self.ledger
                .add(self.current, std::mem::take(&mut self.pending));
            self.recount();
            self.dirty = true;
        }
        if self.dirty && self.writable && self.ledger.store(&self.path).is_ok() {
            self.dirty = false;
        }
        !self.dirty
    }

    fn advance(&mut self, day: Day, seconds: i64) -> bool {
        let changed = self.current != day;
        if changed {
            self.flush();
            self.current = day;
            self.recount();
        }
        self.pending = self.pending.saturating_add(seconds.max(0));
        if self.pending >= 60 {
            return self.flush();
        }
        !changed || !self.dirty
    }

    fn tick(&mut self, dt: f32, date: impl FnOnce() -> Day) -> bool {
        if !(dt > 0. && dt <= 1.) {
            return true;
        }
        self.fraction += f64::from(dt);
        if self.fraction < 1. {
            return true;
        }
        self.fraction -= 1.;
        self.advance(date(), 1)
    }

    fn days(&self, out: &mut [Daily]) {
        let mut day = self.current;
        for row in out.iter_mut().rev() {
            let _ = write!(
                &mut row.date[..10],
                "{:04}-{:02}-{:02}",
                day.0,
                day.1,
                day.2
            );
            row.date[10] = 0;
            row.seconds = if day == self.current {
                self.totals().today
            } else {
                self.ledger.days.get(&day).copied().unwrap_or(0)
            };
            day = day.previous();
        }
    }
}

pub struct Timer(Mutex<Clock>);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Daily {
    seconds: i64,
    date: [u8; 11],
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_play_open(path: *const c_char) -> *mut Timer {
    let timer = Clock::open(PathBuf::from(unsafe { text(path) }), Day::local());
    Box::into_raw(Box::new(Timer(Mutex::new(timer))))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_play_close(timer: *mut Timer) {
    if !timer.is_null() {
        drop(unsafe { Box::from_raw(timer) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_play_frame(timer: &Timer, delta: f32) -> bool {
    timer.0.lock().is_ok_and(|mut c| c.tick(delta, Day::local))
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_play_save(timer: &Timer, seconds: i64) -> bool {
    timer.0.lock().is_ok_and(|mut c| {
        if seconds > 0 {
            c.advance(Day::local(), seconds);
        }
        c.flush()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_play_totals(timer: &Timer) -> Totals {
    timer.0.lock().map(|c| c.totals()).unwrap_or_default()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_play_days(timer: &Timer, out: *mut Daily, count: usize) {
    if !out.is_null()
        && count <= DAY_LIMIT
        && let Ok(c) = timer.0.lock()
    {
        c.days(unsafe { std::slice::from_raw_parts_mut(out, count) });
    }
}

// Both files are bounded journals. Preserve older extension fields when
// appending. A damaged or unreadable file is never silently reset.
struct Record {
    timestamp: i64,
    seconds: i64,
    server: CString,
    note: CString,
    kills: i32,
    deaths: i32,
    blocks: f32,
    average: f32,
    low: f32,
}

impl Record {
    fn parse(entry: &Value, clips: bool) -> Option<Self> {
        let stamp = if clips { "at" } else { "endedAt" };
        let duration = if clips { "session" } else { "seconds" };
        let string = |v: &Value| CString::new(v.as_str().unwrap_or_default()).unwrap_or_default();
        let count = |v: &Value| v.as_i64().unwrap_or(0).clamp(0, i64::from(i32::MAX)) as i32;
        let number = |v: &Value| {
            v.as_f64()
                .filter(|n| (0.0..=f64::from(f32::MAX)).contains(n))
                .unwrap_or(0.) as f32
        };
        Some(Self {
            timestamp: entry[stamp].as_i64().filter(|n| *n >= 0)?,
            seconds: entry[duration].as_i64().unwrap_or_default().max(0),
            server: string(&entry["server"]),
            note: string(&entry["note"]),
            kills: count(&entry["kills"]),
            deaths: count(&entry["deaths"]),
            blocks: number(&entry["blocks"]),
            average: number(&entry["averageFps"]),
            low: number(&entry["onePercentLow"]),
        })
    }

    fn view(&self) -> Entry {
        Entry {
            timestamp: self.timestamp,
            seconds: self.seconds,
            server: self.server.as_ptr(),
            note: self.note.as_ptr(),
            kills: self.kills,
            deaths: self.deaths,
            blocks: self.blocks,
            average: self.average,
            low: self.low,
        }
    }
}

#[repr(C)]
pub struct Entry {
    timestamp: i64,
    seconds: i64,
    server: *const c_char,
    note: *const c_char,
    kills: i32,
    deaths: i32,
    blocks: f32,
    average: f32,
    low: f32,
}

pub struct Journal(Vec<Record>);

impl Journal {
    fn load(path: &Path, clips: bool) -> io::Result<Self> {
        let doc = read(path, json!([]))?;
        let mut rows: Vec<_> = doc
            .as_array()
            .ok_or(io::ErrorKind::InvalidData)?
            .iter()
            .rev()
            .take(ROW_LIMIT)
            .filter_map(|row| Record::parse(row, clips))
            .collect();
        if clips {
            rows.reverse()
        } else {
            rows.sort_by_key(|r| std::cmp::Reverse(r.timestamp))
        }
        Ok(Self(rows))
    }
    fn append(path: &Path, row: Value) -> io::Result<()> {
        let mut doc = read(path, json!([]))?;
        let rows = doc.as_array_mut().ok_or(io::ErrorKind::InvalidData)?;
        rows.push(row);
        rows.drain(..rows.len().saturating_sub(ROW_LIMIT));
        save(path, &doc)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_journal_open(path: *const c_char, clips: bool) -> *mut Journal {
    let path = Path::new(unsafe { text(path) });
    match Journal::load(path, clips) {
        Ok(journal) => Box::into_raw(Box::new(journal)),
        Err(_) => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_journal_close(rows: *mut Journal) {
    if !rows.is_null() {
        drop(unsafe { Box::from_raw(rows) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_journal_entry(rows: &Journal, index: usize, out: &mut Entry) -> bool {
    let Some(row) = rows.0.get(index) else {
        return false;
    };
    *out = row.view();
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_journal_append(
    path: *const c_char,
    clips: bool,
    row: &mut Entry,
) -> bool {
    let path = Path::new(unsafe { text(path) });
    row.timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let server = unsafe { text(row.server) };
    let entry = if clips {
        json!({"at":row.timestamp,"session":row.seconds,"server":server,"note":unsafe {text(row.note)}})
    } else {
        json!({"endedAt":row.timestamp,"seconds":row.seconds,"server":server,
               "kills":row.kills,"deaths":row.deaths,"blocks":row.blocks,
               "averageFps":row.average,"onePercentLow":row.low})
    };
    Journal::append(path, entry).is_ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_clips_clear(path: *const c_char) -> bool {
    save(Path::new(unsafe { text(path) }), &json!([])).is_ok()
}

#[derive(Default)]
struct Clicks {
    history: [VecDeque<i64>; 2],
    totals: ClickSummary,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct ClickSummary {
    total: i64,
    count: [i32; 2],
    peak: [i32; 2],
}

impl Clicks {
    fn click(&mut self, right: bool, time: i64) {
        let times = &mut self.history[right as usize];
        times.push_back(time);
        self.totals.total = self.totals.total.saturating_add(1);
    }
    fn frame(&mut self, now: i64) -> ClickSummary {
        for (i, times) in self.history.iter_mut().enumerate() {
            while times
                .front()
                .is_some_and(|t| now.saturating_sub(*t) >= 1000)
            {
                times.pop_front();
            }
            self.totals.count[i] = times.len() as i32;
            self.totals.peak[i] = self.totals.peak[i].max(self.totals.count[i]);
        }
        self.totals
    }
}

// Input and presentation callbacks may run on different threads.
static CLICKS: std::sync::LazyLock<Mutex<Clicks>> = std::sync::LazyLock::new(Mutex::default);

#[unsafe(no_mangle)]
pub extern "C" fn velyx_click_record(right: bool, time: i64) {
    if let Ok(mut state) = CLICKS.lock() {
        state.click(right, time)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_click_snapshot(now: i64, reset: bool) -> ClickSummary {
    let Ok(mut state) = CLICKS.lock() else {
        return ClickSummary::default();
    };
    if reset {
        *state = Clicks::default();
    }
    state.frame(now)
}

fn mask(s: &str, name: bool) -> String {
    if s.is_empty() {
        return String::new();
    }
    if !name {
        return "•••".to_owned();
    }
    let mut chars = s.chars();
    let first = chars.next().unwrap_or('•');
    let n = chars.count();
    if n == 0 {
        return "•".to_owned();
    }
    format!("{}{}", first, "•".repeat(n))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_mask(value: *const c_char, name: bool) -> *mut c_char {
    owned(mask(unsafe { text(value) }, name))
}

// Release links are built from validated tags on the repository origin.
// Neither a remote URL nor a draft can be opened by the client.
fn version(tag: &str) -> Option<Version> {
    let v = tag.strip_prefix(['v', 'V']).unwrap_or(tag);
    if v.len() > 128 {
        return None;
    }
    Version::parse(v).ok()
}

fn select_release(body: &[u8], channel: &str, installed: &str) -> Option<Value> {
    let doc: Value = serde_json::from_slice(body).ok()?;
    let installed = version(installed)?;
    let previews = matches!(channel, "beta" | "nightly");
    let best = doc
        .as_array()?
        .iter()
        .filter_map(|row| {
            if row["draft"].as_bool() != Some(false) {
                return None;
            }
            let tag = row["tag_name"].as_str()?;
            let v = version(tag)?;
            let preview = row["prerelease"].as_bool()? || !v.pre.is_empty();
            if preview && !previews {
                return None;
            }
            Some((v, preview, tag, row))
        })
        .max_by(|a, b| a.0.cmp_precedence(&b.0).then_with(|| b.1.cmp(&a.1)))?;
    let (release, preview, tag, entry) = best;
    Some(json!({
        "tag":tag, "name":entry["name"].as_str().unwrap_or(tag),
        "notes":entry["body"].as_str().unwrap_or(""),
        "url":format!("https://github.com/Wyze3306/Velyx/releases/tag/{tag}"),
        "publishedAt":entry["published_at"].as_str().unwrap_or(""),
        "prerelease":preview, "available":release.cmp_precedence(&installed).is_gt(),
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_compare_versions(left: *const c_char, right: *const c_char) -> i32 {
    let a = version(unsafe { text(left) });
    let b = version(unsafe { text(right) });
    match (a, b) {
        (Some(a), Some(b)) => a.cmp_precedence(&b) as i32,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_select_release(
    body: *const u8,
    len: usize,
    channel: *const c_char,
    installed: *const c_char,
) -> *mut c_char {
    if body.is_null() || len > 4 * 1024 * 1024 {
        return std::ptr::null_mut();
    }
    let result = select_release(
        unsafe { std::slice::from_raw_parts(body, len) },
        unsafe { text(channel) },
        unsafe { text(installed) },
    );
    result
        .map(|v| owned(v.to_string()))
        .unwrap_or(std::ptr::null_mut())
}

// Scan at most the directory levels used by Velyx (server/date/file). Keep
// only the newest requested items even when the gallery spans many years.
fn gallery(root: &Path, limit: usize) -> Value {
    use std::collections::BinaryHeap;
    let mut newest = BinaryHeap::new();
    let mut folders = vec![(root.to_path_buf(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        let Ok(entries) = folder.read_dir() else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() && depth < 2 {
                folders.push((path, depth + 1));
            } else if kind.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                && let Ok(info) = entry.metadata()
                && let Ok(stamp) = info.modified()
            {
                let ms = stamp
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as i64;
                newest.push(std::cmp::Reverse((ms, path, info.len())));
                if newest.len() > limit {
                    newest.pop();
                }
            }
        }
    }
    let mut rows = Vec::with_capacity(newest.len());
    for std::cmp::Reverse((stamp, path, size)) in newest.into_sorted_vec() {
        let Some(rel) = path.strip_prefix(root).ok() else {
            continue;
        };
        let mut pieces = rel.components().rev().skip(1);
        let mut next = || {
            pieces
                .next()
                .and_then(|p| p.as_os_str().to_str())
                .unwrap_or("")
        };
        let day = next();
        let server = next();
        if let Some(path) = path.to_str() {
            rows.push(json!({"path":path,"server":server,"day":day,"size":size,"modified":stamp}));
        }
    }
    Value::Array(rows)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_gallery(root: *const c_char, limit: usize) -> *mut c_char {
    owned(gallery(Path::new(unsafe { text(root) }), limit).to_string())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_capture_bgra(
    source: *const u8,
    pitch: usize,
    out: *mut u8,
    width: usize,
    height: usize,
) -> bool {
    let Some(stride) = width.checked_mul(4) else {
        return false;
    };
    if stride == 0
        || height == 0
        || source.is_null()
        || out.is_null()
        || pitch < stride
        || pitch
            .checked_mul(height)
            .is_none_or(|n| n > isize::MAX as usize)
    {
        return false;
    }
    for y in 0..height {
        let src = unsafe { std::slice::from_raw_parts(source.add(pitch * y), stride) };
        let dst = unsafe { std::slice::from_raw_parts_mut(out.add(stride * y), stride) };
        for (src, dst) in src
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst.as_chunks_mut::<4>().0)
        {
            *dst = [src[0], src[1], src[2], 255];
        }
    }
    true
}

#[cfg(windows)]
mod clipboard {
    use super::*;
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Threading::GetCurrentProcessId,
        },
        UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    };

    const UNICODE_TEXT: u32 = 13;
    const MAX_BYTES: usize = 16 * 1024 * 1024;

    struct Clipboard;
    impl Clipboard {
        fn open() -> Option<Self> {
            // The thread presenting the menu can differ from the window thread.
            let window = unsafe { GetForegroundWindow() };
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(window, &mut pid) };
            if window.is_null() || pid != unsafe { GetCurrentProcessId() } {
                return None;
            }
            (unsafe { OpenClipboard(window) } != 0).then_some(Self)
        }
    }
    impl Drop for Clipboard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn velyx_clipboard_copy(data: *const u8, len: usize) -> bool {
        if data.is_null() || len > MAX_BYTES {
            return false;
        }
        let Ok(text) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) }) else {
            return false;
        };
        if text.contains('\0') {
            return false;
        }
        let utf16: Vec<_> = text.encode_utf16().chain([0]).collect();
        let bytes = utf16.len() * size_of::<u16>();
        if bytes > MAX_BYTES {
            return false;
        }
        let Some(_clipboard) = Clipboard::open() else {
            return false;
        };
        let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) };
        if memory.is_null() {
            return false;
        }
        let pointer = unsafe { GlobalLock(memory) }.cast::<u16>();
        if !pointer.is_null() {
            unsafe {
                std::ptr::copy_nonoverlapping(utf16.as_ptr(), pointer, utf16.len());
                GlobalUnlock(memory);
                if EmptyClipboard() != 0 && !SetClipboardData(UNICODE_TEXT, memory).is_null() {
                    // After a successful copy Windows owns the memory.
                    return true;
                }
            }
        }
        unsafe { GlobalFree(memory) };
        false
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn velyx_clipboard_read() -> *mut c_char {
        let Some(_clipboard) = Clipboard::open() else {
            return std::ptr::null_mut();
        };
        let handle = unsafe { GetClipboardData(UNICODE_TEXT) };
        if handle.is_null() {
            return std::ptr::null_mut();
        }
        let bytes = unsafe { GlobalSize(handle) };
        if !(2..=MAX_BYTES).contains(&bytes) {
            return std::ptr::null_mut();
        }
        let raw = unsafe { GlobalLock(handle) }.cast::<u16>();
        if raw.is_null() {
            return std::ptr::null_mut();
        }
        let data = unsafe { std::slice::from_raw_parts(raw, bytes / 2) };
        let text = data
            .iter()
            .position(|&x| x == 0)
            .and_then(|end| String::from_utf16(&data[..end]).ok());
        unsafe {
            GlobalUnlock(handle);
        }
        text.map(owned).unwrap_or(std::ptr::null_mut())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    #[test]
    fn day_boundaries_follow_the_calendar() {
        assert_eq!(Day(2024, 3, 1).previous(), Day(2024, 2, 29));
        assert_eq!(Day(2100, 3, 1).previous(), Day(2100, 2, 28));
        assert_eq!(Day(2025, 1, 1).previous(), Day(2024, 12, 31));
        assert_eq!(Day::parse("2024-02-29"), Some(Day(2024, 2, 29)));
        assert!(Day::parse("2024-02-30").is_none());
        assert!(Day::parse("🏡mènü").is_none());
    }
    #[test]
    fn live_clock_counts_each_second_once_and_preserves_extension_keys() -> io::Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("playtime.json");
        save(
            &path,
            &json!({"2024-03-26":6,"2024-03-25":40,"extension":"🌞"}),
        )?;
        let day = Day(2024, 4, 1);
        let mut clock = Clock::open(path.clone(), day);
        for dt in [0., 1.1, f32::NAN, -1.] {
            assert!(clock.tick(dt, || panic!("invalid sample")));
        }
        let mut samples = 0;
        for _ in 0..(60 * 240) {
            assert!(clock.tick(1. / 240., || {
                samples += 1;
                day
            }));
        }
        assert_eq!(samples, 60);
        let t = clock.totals();
        assert_eq!(
            (t.today, t.week, t.total, t.peak, t.uncommitted),
            (60, 66, 106, 60, 0)
        );
        assert!(clock.tick(0.5, || day));
        assert!(clock.tick(0.5, || day));
        assert!(clock.advance(day, 13));
        assert_eq!(clock.totals().uncommitted, 14);
        let mut chart = [Daily::default(); 7];
        clock.days(&mut chart);
        assert_eq!(&chart[0].date, b"2024-03-26\0");
        assert_eq!(chart[6].seconds, 74);
        assert_eq!(
            clock.totals().week,
            chart.iter().map(|d| d.seconds).sum::<i64>()
        );
        let next = Day(2024, 4, 2);
        assert!(clock.advance(next, 3));
        assert_eq!(clock.totals().week, 77);
        assert!(clock.flush());
        assert!(clock.flush());
        assert_eq!(Clock::open(path.clone(), next).totals().total, 123);
        assert_eq!(read(&path, json!({}))?["extension"], "🌞");
        Ok(())
    }

    #[test]
    fn damaged_history_survives_saves() -> io::Result<()> {
        let dir = tempdir()?;
        for bytes in ["{", "null", r#"{"2024-02-01":-3}"#] {
            let path = dir.path().join("legacy.json");
            fs::write(&path, bytes)?;
            let day = Day(2024, 5, 1);
            let mut clock = Clock::open(path.clone(), day);
            assert!(!clock.advance(day, 60));
            assert_eq!(clock.totals().today, 60);
            assert!(Journal::append(&path, json!({})).is_err());
            assert_eq!(fs::read_to_string(path)?, bytes);
        }
        Ok(())
    }

    #[test]
    fn history_is_bounded_even_on_long_sessions() {
        let mut ledger = Ledger::default();
        let mut d = Day(2026, 1, 1);
        for _ in 0..500 {
            ledger.add(d, 1);
            d = d.previous();
        }
        assert_eq!(ledger.days.len(), 400);
        ledger.add(Day(2026, 1, 2), i64::MAX);
        ledger.add(Day(2026, 1, 2), 1);
        assert_eq!(ledger.days.len(), 400);
        assert_eq!(ledger.days[&Day(2026, 1, 2)], i64::MAX);
    }

    #[test]
    fn journal_roundtrips_and_recovers_valid_rows() -> io::Result<()> {
        let dir = tempdir()?;
        let file = dir.path().join("joueur été.json");
        save(
            &file,
            &json!([null,{"server":"café","at":300,"session":6,"next":7},{"at":9,"note":5}]),
        )?;
        let path = CString::new(file.to_str().unwrap()).unwrap();
        let note = CString::new("arrivée").unwrap();
        let mut entry = Entry {
            server: c"fête".as_ptr(),
            note: note.as_ptr(),
            timestamp: 0,
            seconds: 61,
            kills: 5,
            deaths: 3,
            blocks: 4.,
            average: 80.,
            low: 40.,
        };
        unsafe { assert!(velyx_journal_append(path.as_ptr(), true, &mut entry)) };
        let rows = Journal::load(&file, true)?;
        assert_eq!(rows.0.len(), 3);
        assert_eq!(rows.0[2].note.to_bytes(), note.to_bytes());
        assert_eq!(rows.0[0].server.to_str().unwrap(), "café");
        assert_eq!(read(&file, json!([]))?[1]["next"], 7);
        let matches = dir.path().join("matches.json");
        let records: Vec<_> = (0..500).map(|i| json!({"endedAt":i,"kills":1})).collect();
        save(&matches, &json!(records))?;
        Journal::append(&matches, json!({"endedAt":501,"averageFps":32.5}))?;
        let history = Journal::load(&matches, false)?;
        assert_eq!(history.0.len(), 500);
        assert_eq!(history.0[0].average, 32.5);
        assert_eq!(history.0[499].timestamp, 1);
        Ok(())
    }

    #[test]
    fn click_peaks_are_separate_and_expire_on_time() {
        let mut clicks = Clicks::default();
        for n in 0..10 {
            clicks.click(n >= 7, n);
        }
        let live = clicks.frame(20);
        assert_eq!(live.count, [7, 3]);
        assert_eq!(clicks.frame(1000).count, [6, 3]);
        let idle = clicks.frame(1010);
        assert_eq!(idle.total, 10);
        assert_eq!(idle.count, [0, 0]);
        assert_eq!(idle.peak, [7, 3]);
    }

    #[test]
    fn privacy_handles_unicode_and_hides_addresses_completely() {
        assert_eq!(mask("Éléonore", true), "É•••••••");
        assert_eq!(mask("🤠", true), "•");
        assert_eq!(mask("192.0.2.9:19132", false), "•••");
        assert_eq!(mask("", false), "");
    }

    #[test]
    fn release_tags_channels_and_origins_are_checked() {
        let list=json!([
            null,{"draft":true,"tag_name":"v9.0.0","prerelease":false},
            {"draft":false,"tag_name":"v7.invalid","prerelease":false},
            {"draft":false,"tag_name":"1.0.1","prerelease":false},
            {"draft":false,"tag_name":"v1.0.2-beta.1","prerelease":false},
            {"draft":false,"tag_name":"v1.0.2-beta.9","prerelease":true},
            {"draft":false,"tag_name":"v1.0.2-beta.10","prerelease":true,"html_url":"file:///x","body":null},
            {"draft":false,"tag_name":"v99.0.0/redirect","prerelease":false},
        ]).to_string();
        let stable = select_release(list.as_bytes(), "stable", "1.0.1+build").unwrap();
        assert_eq!(stable["tag"], "1.0.1");
        assert_eq!(stable["available"], false);
        let beta = select_release(list.as_bytes(), "beta", "1.0.2-beta.9").unwrap();
        assert_eq!(beta["available"], true);
        assert_eq!(
            beta["url"],
            "https://github.com/Wyze3306/Velyx/releases/tag/v1.0.2-beta.10"
        );
        assert_eq!(beta["notes"], "");
        assert!(select_release(b"{}", "nightly", "1.0.0").is_none());
        assert!(select_release(b"not json", "stable", "1.0.0").is_none());
    }

    #[test]
    fn screenshot_rows_ignore_padding_and_write_opaque_alpha() {
        let source = [
            1, 2, 3, 4, 5, 6, 7, 8, 90, 90, 90, 90, 10, 11, 12, 13, 14, 15, 16, 17,
        ];
        let mut out = [0u8; 16];
        unsafe {
            assert!(!velyx_capture_bgra(
                source.as_ptr(),
                4,
                out.as_mut_ptr(),
                2,
                2
            ));
            assert!(velyx_capture_bgra(
                source.as_ptr(),
                12,
                out.as_mut_ptr(),
                2,
                2
            ));
        }
        assert_eq!(
            out,
            [1, 2, 3, 255, 5, 6, 7, 255, 10, 11, 12, 255, 14, 15, 16, 255]
        );
    }

    #[test]
    fn gallery_honours_limit_and_unicode_paths() -> io::Result<()> {
        let dir = tempdir()?;
        let folder = dir.path().join("été").join("2026-03-09");
        fs::create_dir_all(&folder)?;
        for (index, name) in ["a.png", "b.PNG", "c.png", "d.jpg"].iter().enumerate() {
            let file = fs::File::create(folder.join(name))?;
            file.set_modified(
                UNIX_EPOCH + std::time::Duration::from_secs(1700000000 + index as u64 * 10),
            )?;
        }
        let list = gallery(dir.path(), 2);
        assert_eq!(list.as_array().unwrap().len(), 2);
        assert!(list[0]["path"].as_str().unwrap().ends_with("c.png"));
        assert_eq!(list[1]["server"], "été");
        assert_eq!(list[1]["day"], "2026-03-09");
        assert!(gallery(dir.path(), 0).as_array().unwrap().is_empty());
        Ok(())
    }
}
