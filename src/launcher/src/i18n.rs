//! The launcher shows one language across all windows, including worker
//! notifications. The preferred language for new game profiles is separate.
#[cfg(not(test))]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(test))]
static ENGLISH: AtomicBool = AtomicBool::new(true);

// Keep parallel UI tests isolated from each other's language selections.
#[cfg(test)]
thread_local! { static ENGLISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub fn set_english(value: bool) {
    #[cfg(not(test))]
    ENGLISH.store(value, Ordering::Relaxed);
    #[cfg(test)]
    ENGLISH.set(value);
}

pub fn english() -> bool {
    #[cfg(not(test))]
    {
        ENGLISH.load(Ordering::Relaxed)
    }
    #[cfg(test)]
    {
        ENGLISH.get()
    }
}

#[inline]
pub fn t<'a>(en: &'a str, fr: &'a str) -> &'a str {
    if english() { en } else { fr }
}

/// Format only the selected translation. Both sets of placeholders are
/// checked by Rust at compile time, including named captures.
#[macro_export]
macro_rules! trf {
    ($en:literal, $fr:literal $(, $($args:tt)*)?) => {
        if $crate::i18n::english() {
            format!($en $(, $($args)*)?)
        } else {
            format!($fr $(, $($args)*)?)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_locales_work_without_rebuilding_the_ui() {
        let n = 2;
        for en in [true, false] {
            set_english(en);
            let name = t("Window", "Fenêtre");
            let title = crate::trf!("{name} {n} of {}", "{name} {n} sur {}", 4);
            assert_eq!(
                title,
                if en {
                    "Window 2 of 4"
                } else {
                    "Fenêtre 2 sur 4"
                }
            );
        }
    }
}
