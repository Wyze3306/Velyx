//! Local dates and durations. Days are plain civil dates, so a daylight
//! saving change can neither repeat nor skip one.
use crate::i18n::t;

/// Days since 1 January 1970 in the player's calendar.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Day(pub i64);

impl Day {
    pub fn new(year: i64, month: i64, day: i64) -> Self {
        let y = if month <= 2 { year - 1 } else { year };
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        Self(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468)
    }

    pub fn civil(self) -> (i64, i64, i64) {
        let z = self.0 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        (year, month, doy - (153 * mp + 2) / 5 + 1)
    }

    /// The `YYYY-MM-DD` keys that the client writes in playtime.json.
    pub fn parse(s: &str) -> Option<Self> {
        if s.len() != 10 || !s.is_ascii() || &s[4..5] != "-" || &s[7..8] != "-" {
            return None;
        }
        let number = |part: &str| {
            part.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| part.parse::<i64>().ok())
                .flatten()
        };
        let date = (number(&s[..4])?, number(&s[5..7])?, number(&s[8..])?);
        if date.0 < 1 || !(1..=12).contains(&date.1) || date.2 < 1 {
            return None;
        }
        let day = Self::new(date.0, date.1, date.2);
        (day.civil() == date).then_some(day)
    }

    pub fn key(self) -> String {
        let (y, m, d) = self.civil();
        format!("{y:04}-{m:02}-{d:02}")
    }

    pub fn today() -> Self {
        local(crate::model::now()).day
    }

    /// Monday is 0.
    pub fn weekday(self) -> usize {
        (self.0 + 3).rem_euclid(7) as usize
    }

    pub fn short(self) -> String {
        let (_, m, d) = self.civil();
        crate::trf!("{} {d}", "{d} {}", month(m))
    }
}

fn month(m: i64) -> &'static str {
    let (en, fr) = [
        ("Jan", "janv."),
        ("Feb", "févr."),
        ("Mar", "mars"),
        ("Apr", "avr."),
        ("May", "mai"),
        ("Jun", "juin"),
        ("Jul", "juil."),
        ("Aug", "août"),
        ("Sep", "sept."),
        ("Oct", "oct."),
        ("Nov", "nov."),
        ("Dec", "déc."),
    ][(m - 1).clamp(0, 11) as usize];
    t(en, fr)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Moment {
    pub day: Day,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Moment {
    fn from_utc(ms: u64) -> Self {
        let seconds = (ms / 1000) as i64;
        let rest = seconds.rem_euclid(86_400);
        Self {
            day: Day(seconds.div_euclid(86_400)),
            hour: (rest / 3600) as u8,
            minute: (rest / 60 % 60) as u8,
            second: (rest % 60) as u8,
        }
    }
}

/// Wall-clock time in the Windows time zone. Other systems, used only for
/// development, show UTC.
pub fn local(ms: u64) -> Moment {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{FILETIME, SYSTEMTIME},
            System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
        };
        let ticks = ms
            .saturating_mul(10_000)
            .saturating_add(116_444_736_000_000_000);
        let file = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let (mut utc, mut time) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        if unsafe {
            FileTimeToSystemTime(&file, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut time) != 0
        } {
            return Moment {
                day: Day::new(time.wYear.into(), time.wMonth.into(), time.wDay.into()),
                hour: time.wHour as u8,
                minute: time.wMinute as u8,
                second: time.wSecond as u8,
            };
        }
    }
    Moment::from_utc(ms)
}

/// "today at 20:14", "yesterday at 20:14", then the date.
pub fn describe(ms: u64) -> String {
    describe_from(local(ms), Day::today())
}

fn describe_from(at: Moment, today: Day) -> String {
    let (h, m) = (at.hour, at.minute);
    match today.0 - at.day.0 {
        0 => crate::trf!("today at {h}:{m:02}", "aujourd’hui à {h}:{m:02}"),
        1 => crate::trf!("yesterday at {h}:{m:02}", "hier à {h}:{m:02}"),
        _ => {
            let (year, month_index, day) = at.day.civil();
            let name = month(month_index);
            if year == today.civil().0 {
                crate::trf!("on {name} {day}", "le {day} {name}")
            } else {
                crate::trf!("on {name} {day}, {year}", "le {day} {name} {year}")
            }
        }
    }
}

/// A sortable name accepted by Windows.
pub fn stamp(ms: u64) -> String {
    let m = local(ms);
    format!(
        "{} {:02}.{:02}.{:02}",
        m.day.key(),
        m.hour,
        m.minute,
        m.second
    )
}

pub fn duration(seconds: u64) -> String {
    let minutes = seconds / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) if seconds > 0 => t("under 1 min", "moins d’1 min").into(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{} h", group(h)),
        (h, m) => crate::trf!("{} h {m} min", "{} h {m:02}", group(h)),
    }
}

/// Thousands separated the way each language does it.
pub fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + 6);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(t(",", "\u{a0}"));
        }
        out.push(c);
    }
    out
}

pub fn size(bytes: u64) -> String {
    let (value, unit) = match bytes {
        0..1_024 => return crate::trf!("{bytes} B", "{bytes} o"),
        1_024..1_048_576 => (bytes as f64 / 1024., t("KB", "Ko")),
        1_048_576..1_073_741_824 => (bytes as f64 / 1_048_576., t("MB", "Mo")),
        _ => (bytes as f64 / 1_073_741_824., t("GB", "Go")),
    };
    if value >= 99.95 {
        format!("{value:.0} {unit}")
    } else {
        let text = format!("{value:.1}");
        let text = text.strip_suffix(".0").unwrap_or(&text);
        format!("{} {unit}", text.replace('.', t(".", ",")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_round_trip_across_leap_years_and_centuries() {
        assert_eq!(Day::new(1970, 1, 1), Day(0));
        assert_eq!(Day::new(2000, 3, 1).0 - Day::new(2000, 2, 28).0, 2);
        assert_eq!(Day::new(2100, 3, 1).0 - Day::new(2100, 2, 28).0, 1);
        for n in -1000..60_000 {
            let (y, m, d) = Day(n).civil();
            assert_eq!(Day::new(y, m, d), Day(n));
        }
        assert_eq!(Day::new(2026, 12, 21).weekday(), 0);
        assert_eq!(Day::parse("2024-02-29"), Some(Day::new(2024, 2, 29)));
        for bad in [
            "2023-02-29",
            "2024-13-01",
            "2024-00-10",
            "2024-1-1",
            "+024-01-01",
            "extension",
            "é024-01-0",
            "",
        ] {
            assert_eq!(Day::parse(bad), None, "{bad}");
        }
        assert_eq!(Day::new(2026, 1, 5).key(), "2026-01-05");
    }

    #[test]
    fn both_languages_describe_dates_times_and_sizes() {
        let today = Day::new(2026, 12, 21);
        let at = |day: Day| Moment {
            day,
            hour: 9,
            minute: 5,
            second: 0,
        };
        let text = |day| describe_from(at(day), today);
        assert_eq!(text(today), "aujourd’hui à 9:05");
        assert_eq!(text(Day(today.0 - 1)), "hier à 9:05");
        assert_eq!(text(Day::new(2026, 8, 2)), "le 2 août");
        assert_eq!(text(Day::new(2025, 8, 2)), "le 2 août 2025");
        assert_eq!(duration(59), "moins d’1 min");
        assert_eq!(duration(3 * 3600 + 5 * 60), "3 h 05");
        assert_eq!(size(1_572_864), "1,5 Mo");
        assert_eq!(group(1_234_567), "1\u{a0}234\u{a0}567");
        assert_eq!(today.short(), "21 déc.");
        crate::i18n::set_english(true);
        assert_eq!(text(today), "today at 9:05");
        assert_eq!(text(Day::new(2025, 8, 2)), "on Aug 2, 2025");
        assert_eq!(duration(3 * 3600 + 5 * 60), "3 h 5 min");
        assert_eq!(duration(0), "0 min");
        assert_eq!(size(1_572_864), "1.5 MB");
        assert_eq!(size(12), "12 B");
        assert_eq!(group(1_234), "1,234");
        assert_eq!(today.short(), "Dec 21");
        crate::i18n::set_english(false);
    }

    #[test]
    fn stamps_are_valid_windows_names() {
        let stamp = stamp(1_766_348_045_000);
        assert_eq!(stamp.len(), 19);
        assert!(!stamp.contains([':', '/', '\\']));
    }
}
