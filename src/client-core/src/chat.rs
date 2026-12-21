//! What a received chat line says, and to whom. Input strings are borrowed for
//! one call. Returned strings are released by velyx_feature_free.
use crate::features::{Day, owned, text};
use std::ffi::c_char;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::ops::Range;
use std::path::PathBuf;

/// How far into a line a server may put the name of whoever is talking.
const SPEAKER_LIMIT: usize = 64;
const SNIPPET: usize = 90;
const LINE_LIMIT: usize = 1000;
/// Blocks of text kept for a disk that refuses them, 64 KiB each.
const BACKLOG: usize = 16;

// One letter as the player reads it, and the bytes it came from.
struct Glyph {
    lower: char,
    shown: char,
    bytes: Range<usize>,
}

/// The line without its § codes. Lower case may take several letters for one.
fn glyphs(line: &str) -> Vec<Glyph> {
    let mut result = Vec::with_capacity(line.len());
    let mut chars = line.char_indices();
    while let Some((start, shown)) = chars.next() {
        if shown == '§' {
            chars.next();
            continue;
        }
        let bytes = start..start + shown.len_utf8();
        result.extend(shown.to_lowercase().map(|lower| Glyph {
            lower,
            shown,
            bytes: bytes.clone(),
        }));
    }
    result
}

fn plain(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else if !c.is_control() {
            result.push(c);
        } else if !result.ends_with(' ') {
            result.push(' ');
        }
    }
    result.trim().to_owned()
}

// A combining accent belongs to the letter before it.
fn letter(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || ('\u{300}'..='\u{36f}').contains(&c)
}

/// Whole words only: "Al" is not in "Always", and "@all" may follow anything.
fn find(line: &[Glyph], word: &[char], from: usize) -> Option<Range<usize>> {
    let (first, last) = (*word.first()?, *word.last()?);
    (from..(line.len() + 1).saturating_sub(word.len()))
        .map(|at| at..at + word.len())
        .find(|hit| {
            line[hit.clone()].iter().map(|g| &g.lower).eq(word)
                && !(letter(first) && hit.start > 0 && letter(line[hit.start - 1].lower))
                && !(letter(last) && line.get(hit.end).is_some_and(|g| letter(g.lower)))
        })
}

fn lowered(word: &str) -> Vec<char> {
    word.trim().chars().flat_map(char::to_lowercase).collect()
}

/// Many servers write the whole line themselves and leave the sender empty. Finds
/// who is talking in the usual shapes: "<Ana> hi", "[VIP] Ana: hi", "Ana » hi" and
/// "Party > Ana: hi". The second range starts where the message does.
fn speaker(line: &[Glyph]) -> Option<(Range<usize>, usize)> {
    let head = &line[..line.len().min(SPEAKER_LIMIT)];
    let spaced = |at: usize| line.get(at + 1).is_none_or(|g| g.lower.is_whitespace());
    let ends =
        |at: usize| matches!(head[at].lower, ':' | '>' | '»' | '›' | '→' | '➜') && spaced(at);
    let first = (0..head.len()).find(|&at| ends(at))?;
    if head[first].lower == '>'
        && let Some(open) = head[..first].iter().rposition(|g| g.lower == '<')
    {
        return Some((open + 1..first, first + 1));
    }
    // An arrow after a channel name is followed by the person and a colon.
    if head[first].lower != ':' {
        let next = (first + 1..head.len()).find(|&at| ends(at));
        if let Some(colon) = next.filter(|&at| head[at].lower == ':') {
            let words = head[first + 1..colon]
                .split(|g| g.lower.is_whitespace())
                .filter(|w| !w.is_empty());
            if words.count() <= 3 {
                return Some((first + 1..colon, colon + 1));
            }
        }
    }
    Some((0..first, first + 1))
}

// Colours the words in place and gives the line its own formatting back after.
fn highlight(line: &str, glyphs: &[Glyph], hits: &[Range<usize>], colour: char) -> String {
    let mut result = String::with_capacity(line.len() + hits.len() * 8);
    let mut active = String::new();
    let mut at = 0;
    let follow = |piece: &str, active: &mut String| {
        let mut codes = piece.chars();
        while let Some(c) = codes.next() {
            if c != '§' {
                continue;
            }
            match codes.next() {
                Some('r') | None => active.clear(),
                Some(code) => active.extend(['§', code]),
            }
        }
    };
    for hit in hits {
        let bytes = glyphs[hit.start].bytes.start..glyphs[hit.end - 1].bytes.end;
        if bytes.start < at {
            continue;
        }
        let before = &line[at..bytes.start];
        result.push_str(before);
        follow(before, &mut active);
        result.extend(['§', colour]);
        let mut previous = usize::MAX;
        for glyph in &glyphs[hit.clone()] {
            if glyph.bytes.start != previous {
                result.push(glyph.shown);
            }
            previous = glyph.bytes.start;
        }
        follow(&line[bytes.clone()], &mut active);
        result.push_str("§r");
        result.push_str(&active);
        at = bytes.end;
    }
    result.push_str(&line[at..]);
    result
}

fn shorten(line: &str, limit: usize) -> String {
    match line.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line.to_owned(),
    }
}

struct Found {
    line: String,
    speaker: String,
    body: String,
}

fn mention(
    sender: &str,
    message: &str,
    own: &str,
    words: &str,
    system: bool,
    colour: Option<char>,
) -> Option<Found> {
    let line = glyphs(message);
    let talking = plain(sender);
    let (who, from) = if talking.is_empty() {
        match speaker(&line) {
            Some((who, from)) => (Some(who), from),
            None if system => (None, 0),
            None => return None,
        }
    } else {
        (None, 0)
    };
    // Nobody needs to be told about their own message.
    let from_me = |name: &[Glyph]| {
        own.split(',')
            .any(|own| find(name, &lowered(own), 0).is_some())
    };
    let mine = match &who {
        Some(who) => from_me(&line[who.clone()]),
        None => from_me(&glyphs(&talking)),
    };
    if mine {
        return None;
    }

    let mut hits = Vec::new();
    for word in words.split(',').map(lowered).filter(|w| !w.is_empty()) {
        let mut at = from;
        while let Some(hit) = find(&line, &word, at) {
            at = hit.end;
            hits.push(hit);
        }
    }
    if hits.is_empty() {
        return None;
    }
    hits.sort_by_key(|hit| (hit.start, usize::MAX - hit.end));

    let start = line.get(from).map_or(message.len(), |g| g.bytes.start);
    Some(Found {
        line: colour.map_or_else(
            || message.to_owned(),
            |c| highlight(message, &line, &hits, c),
        ),
        speaker: who.map_or(talking, |who| {
            let name: String = line[who].iter().map(|g| g.shown).collect();
            plain(&name)
        }),
        body: shorten(&plain(&message[start..]), SNIPPET),
    })
}

#[repr(C)]
pub struct Mention {
    line: *mut c_char,
    speaker: *mut c_char,
    body: *mut c_char,
}

/// # Safety
/// Inputs are NUL-terminated. Own names and words are separated by commas.
/// Output is writable. When the result is true, its three strings are the caller's
/// to release. A zero colour leaves the line alone.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_chat_mention(
    sender: *const c_char,
    message: *const c_char,
    own: *const c_char,
    words: *const c_char,
    system: bool,
    colour: u8,
    out: *mut Mention,
) -> bool {
    let [sender, message, own, words] = [sender, message, own, words].map(|s| unsafe { text(s) });
    let colour = colour.is_ascii_alphanumeric().then_some(char::from(colour));
    let found = std::panic::catch_unwind(|| mention(sender, message, own, words, system, colour));
    let (Ok(Some(found)), Some(out)) = (found, unsafe { out.as_mut() }) else {
        return false;
    };
    *out = Mention {
        line: owned(found.line),
        speaker: owned(found.speaker),
        body: owned(found.body),
    };
    true
}

/// Local time of a line, as GetLocalTime gives it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Stamp {
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
}

impl Stamp {
    fn day(self) -> Day {
        Day(self.year, self.month, self.day)
    }
}

/// One text file a day. Lines gather in memory and reach the disk together.
pub struct ChatLog {
    folder: PathBuf,
    pending: Vec<(Day, String)>,
    cleaned: Option<(Day, u32)>,
}

impl ChatLog {
    const PREFIX: &'static str = "chat-";
    const SUFFIX: &'static str = ".txt";

    fn file(&self, day: Day) -> PathBuf {
        let name = format!("{}{}{}", Self::PREFIX, day.key(), Self::SUFFIX);
        self.folder.join(name)
    }

    fn push(&mut self, at: Stamp, sender: &str, message: &str) {
        let (sender, message) = (plain(sender), plain(message));
        // A server spelling out "/login <password>" is not a conversation.
        if message.is_empty() || message.starts_with('/') || self.pending.len() >= BACKLOG {
            return;
        }
        let message = shorten(&message, LINE_LIMIT);
        let clock = format!("[{:02}:{:02}:{:02}]", at.hour, at.minute, at.second);
        let line = if sender.is_empty() {
            format!("{clock} {message}\n")
        } else {
            format!("{clock} {sender}: {message}\n")
        };
        match self.pending.last_mut() {
            Some((day, lines)) if *day == at.day() && lines.len() < 1 << 16 => {
                lines.push_str(&line);
            }
            _ => self.pending.push((at.day(), line)),
        }
    }

    fn flush(&mut self, keep_days: u32) -> io::Result<()> {
        let Some(&(today, _)) = self.pending.last() else {
            return Ok(());
        };
        fs::create_dir_all(&self.folder)?;
        while let Some((day, lines)) = self.pending.first() {
            let mut file: File = OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.file(*day))?;
            file.write_all(lines.as_bytes())?;
            self.pending.remove(0);
        }
        if self.cleaned != Some((today, keep_days)) {
            self.cleaned = Some((today, keep_days));
            // The lines are safe. A file that resists goes on the next occasion.
            let _ = self.clean(today, keep_days);
        }
        Ok(())
    }

    // Only files this log could have written itself are ever removed.
    fn clean(&self, today: Day, keep_days: u32) -> io::Result<()> {
        if keep_days == 0 {
            return Ok(());
        }
        let oldest = (1..keep_days).fold(today, |day, _| day.previous());
        for entry in fs::read_dir(&self.folder)?.flatten() {
            let name = entry.file_name();
            let day = name
                .to_str()
                .and_then(|n| n.strip_prefix(Self::PREFIX)?.strip_suffix(Self::SUFFIX))
                .and_then(Day::parse);
            if day.is_some_and(|day| day < oldest) && entry.file_type()?.is_file() {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
}

/// # Safety
/// The folder is a NUL-terminated UTF-8 path.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_chat_log_open(folder: *const c_char) -> *mut ChatLog {
    Box::into_raw(Box::new(ChatLog {
        folder: PathBuf::from(unsafe { text(folder) }),
        pending: Vec::new(),
        cleaned: None,
    }))
}

/// # Safety
/// Release each open log exactly once. Lines not flushed yet are dropped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_chat_log_close(log: *mut ChatLog) {
    if !log.is_null() {
        drop(unsafe { Box::from_raw(log) });
    }
}

/// # Safety
/// Both strings are NUL-terminated and borrowed for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_chat_log_line(
    log: &mut ChatLog,
    at: Stamp,
    sender: *const c_char,
    message: *const c_char,
) {
    log.push(at, unsafe { text(sender) }, unsafe { text(message) });
}

/// Zero days keeps every file. False means that the lines are still in memory.
#[unsafe(no_mangle)]
pub extern "C" fn velyx_chat_log_flush(log: &mut ChatLog, keep_days: u32) -> bool {
    log.flush(keep_days).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(sender: &str, message: &str) -> Option<Found> {
        let words = "Zoé_12, diamond, @all";
        mention(sender, message, "Zoé_12", words, false, Some('e'))
    }

    #[test]
    fn mentions_match_whole_words_in_any_case_through_formatting() {
        for line in [
            "hey zoé_12!",
            "HEY ZOÉ_12",
            "§aZo§bé_§l12§r, come",
            "a Diamond?",
            "@ALL ready",
            "ping@all",
        ] {
            assert!(said("Ana", line).is_some(), "{line}");
        }
        for line in ["zoé_123", "xzoé_12", "diamonds", "zoe_12", "@allo", ""] {
            assert!(said("Ana", line).is_none(), "{line}");
        }
        assert!(mention("Ana", "hello", "", " , ", false, None).is_none());
        assert!(mention("Ana", "with Red Fox 9", "", "red fox 9", false, None).is_some());
    }

    #[test]
    fn my_own_messages_never_count_whoever_writes_the_line() {
        assert!(said("Zoé_12", "Zoé_12 has a diamond").is_none());
        assert!(said("§7[VIP] §aZoé_12§r", "diamond").is_none());
        assert!(mention("Red", "fox", "Zed, red", "fox", false, None).is_none());
        for line in [
            "<Zoé_12> diamond",
            "[VIP] Zoé_12: diamond",
            "§8Party §7> §bZoé_12§f: diamond",
            "Zoé_12 » diamond",
        ] {
            assert!(said("", line).is_none(), "{line}");
        }
        for (line, who) in [
            ("<Ana> Zoé_12: come here", "Ana"),
            ("[VIP] Ana: hi Zoé_12", "[VIP] Ana"),
            ("§8Party §7> §bAna§f: a diamond", "Ana"),
            ("Ana » hi zoé_12", "Ana"),
            ("12:30 Ana: Zoé_12?", "12:30 Ana"),
        ] {
            assert_eq!(said("", line).unwrap().speaker, who, "{line}");
        }
        // A word of mine in the name of whoever talks is not in the message.
        assert!(said("", "Diamond: hello").is_none());
    }

    #[test]
    fn announcements_count_only_on_request() {
        let line = "Zoé_12 joined the game";
        assert!(said("", line).is_none());
        let found = mention("", line, "Zoé_12", "Zoé_12", true, None).unwrap();
        assert_eq!((found.speaker.as_str(), found.body.as_str()), ("", line));
    }

    #[test]
    fn highlight_restores_the_formatting_of_the_line() {
        assert_eq!(
            said("Ana", "§a§lhey zoé_12 and Zoé_12").unwrap().line,
            "§a§lhey §ezoé_12§r§a§l and §eZoé_12§r§a§l"
        );
        assert_eq!(
            said("Ana", "§cx§r Z§boé_12 go").unwrap().line,
            "§cx§r §eZoé_12§r§b go"
        );
        // Overlapping words are coloured once.
        let both = mention("Ana", "red fox", "", "fox, red, red fox", false, Some('6'));
        assert_eq!(both.unwrap().line, "§6red fox§r");
        let long = "x ".repeat(200) + "diamond";
        let found = said("Ana", &long).unwrap();
        assert!(found.body.ends_with('…') && found.body.chars().count() <= SNIPPET + 1);
        assert!(found.line.ends_with("§ediamond§r"));
        // Letters whose lower case is longer than they are.
        assert!(mention("Ana", "İİ zoé_12", "", "Zoé_12", false, Some('e')).is_some());
        assert!(mention("Ana", "§", "", "Zoé_12", false, Some('e')).is_none());
    }

    #[test]
    fn boundary_rejects_missing_strings() {
        let mut out = std::mem::MaybeUninit::<Mention>::uninit();
        let null = std::ptr::null();
        assert!(!unsafe {
            velyx_chat_mention(null, null, null, null, true, b'e', out.as_mut_ptr())
        });
        let ask = |out| unsafe {
            velyx_chat_mention(
                c"Ana".as_ptr(),
                c"hi zed".as_ptr(),
                null,
                c"Zed".as_ptr(),
                false,
                0,
                out,
            )
        };
        assert!(!ask(std::ptr::null_mut()));
        assert!(ask(out.as_mut_ptr()));
        let out = unsafe { out.assume_init() };
        assert_eq!(unsafe { text(out.line) }, "hi zed");
        for s in [out.line, out.speaker, out.body] {
            unsafe { crate::features::velyx_feature_free(s) };
        }
    }

    fn at(day: Day, hour: u16) -> Stamp {
        Stamp {
            year: day.0,
            month: day.1,
            day: day.2,
            hour,
            minute: 5,
            second: 9,
        }
    }

    #[test]
    fn log_writes_one_plain_file_a_day_and_only_removes_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("chat");
        let mut log = ChatLog {
            folder: folder.clone(),
            pending: Vec::new(),
            cleaned: None,
        };
        log.flush(7).unwrap();
        assert!(!folder.exists());

        fs::create_dir(&folder).unwrap();
        let kept = ["chat-2026-02-24.txt", "chat-2020-13-01.txt", "notes.txt"];
        for name in kept.iter().chain(&["chat-2026-02-23.txt"]) {
            fs::write(folder.join(name), "old").unwrap();
        }
        log.push(at(Day(2026, 2, 28), 23), "§aAna", "hi§r there\nall");
        log.push(at(Day(2026, 2, 28), 23), "", "§e§lWelcome");
        log.push(at(Day(2026, 2, 28), 23), "", "§7/login <password>");
        log.push(at(Day(2026, 3, 1), 0), "Zoé", "late");
        log.push(at(Day(2026, 3, 1), 0), "Zoé", "  ");
        log.flush(6).unwrap();

        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        assert_eq!(
            read("chat-2026-02-28.txt"),
            "[23:05:09] Ana: hi there all\n[23:05:09] Welcome\n"
        );
        assert_eq!(read("chat-2026-03-01.txt"), "[00:05:09] Zoé: late\n");
        assert!(!folder.join("chat-2026-02-23.txt").exists());
        for name in kept {
            assert_eq!(read(name), "old");
        }

        log.push(at(Day(2026, 3, 1), 1), "Ana", "more");
        log.flush(0).unwrap();
        assert!(read("chat-2026-03-01.txt").ends_with("late\n[01:05:09] Ana: more\n"));
        assert!(log.pending.is_empty());

        // A shorter retention applies at the next line, not the next day.
        log.push(at(Day(2026, 3, 1), 2), "Ana", "last");
        log.flush(1).unwrap();
        assert!(!folder.join("chat-2026-02-28.txt").exists());
        assert!(read("chat-2026-03-01.txt").ends_with("Ana: last\n"));
    }

    #[test]
    fn log_keeps_its_lines_when_the_folder_cannot_be_used() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("chat");
        fs::write(&blocked, "a file").unwrap();
        let mut log = ChatLog {
            folder: blocked.clone(),
            pending: Vec::new(),
            cleaned: None,
        };
        log.push(at(Day(2026, 3, 1), 0), "Ana", "hello");
        assert!(!velyx_chat_log_flush(&mut log, 7));
        fs::remove_file(&blocked).unwrap();
        assert!(velyx_chat_log_flush(&mut log, 7));
        assert_eq!(
            fs::read_to_string(log.file(Day(2026, 3, 1))).unwrap(),
            "[00:05:09] Ana: hello\n"
        );
    }
}
