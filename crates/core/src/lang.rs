//! The language of everything the app says. Both texts stand side by side where they are used, so
//! a missing translation does not compile.

use std::cell::Cell;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};

/// One word, next to the settings file. It is not a field of the settings: startup errors need it
/// before those are loaded.
const FILE_NAME: &str = ".tool-language";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Vi,
    En,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

thread_local! {
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

impl Lang {
    /// For a locale name such as `vi-VN`. Everyone but Vietnamese readers gets English.
    pub fn from_locale(locale: Option<&str>) -> Self {
        let primary = locale.and_then(|name| name.split(['-', '_']).next());
        match primary {
            Some(primary) if primary.eq_ignore_ascii_case("vi") => Self::Vi,
            _ => Self::En,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Vi => "vi",
            Self::En => "en",
        }
    }
}

pub fn current() -> Lang {
    OVERRIDE.get().unwrap_or_else(|| match CURRENT.load(Ordering::Relaxed) {
        0 => Lang::Vi,
        _ => Lang::En,
    })
}

/// The language of the whole process from now on, or only of this thread until the end of an
/// enclosing `with_lang`. Texts made earlier keep theirs.
pub fn set(lang: Lang) {
    if OVERRIDE.get().is_some() {
        OVERRIDE.set(Some(lang));
    } else {
        CURRENT.store(u8::from(lang == Lang::En), Ordering::Relaxed);
    }
}

/// Runs `f` in `lang` on this thread only, so tests in other threads keep theirs.
pub fn with_lang<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Lang>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.set(self.0);
        }
    }
    let _restore = Restore(OVERRIDE.replace(Some(lang)));
    f()
}

pub fn file_in(storage_dir: &Path) -> PathBuf {
    storage_dir.join(FILE_NAME)
}

/// The saved choice; `None` when there is none or it cannot be understood.
pub fn load(file: &Path) -> Option<Lang> {
    match std::fs::read_to_string(file).ok()?.trim() {
        "vi" => Some(Lang::Vi),
        "en" => Some(Lang::En),
        _ => None,
    }
}

pub fn save(file: &Path, lang: Lang) -> std::io::Result<()> {
    std::fs::write(file, lang.code())
}

/// An English count: "1 commit", "2 commits".
pub fn plural(count: impl Display, noun: &str) -> String {
    let count = count.to_string();
    let ending = if count == "1" { "" } else { "s" };
    format!("{count} {noun}{ending}")
}

/// `t!("tiếng Việt", "English")`: the text in the current language, a `&'static str`.
#[macro_export]
macro_rules! t {
    ($vi:literal, $en:literal $(,)?) => {
        match $crate::lang::current() {
            $crate::lang::Lang::Vi => $vi,
            $crate::lang::Lang::En => $en,
        }
    };
}

/// `t!` for `format!`: `tf!("vi {}", "en {}", args)`, or `tf!("vi {}", args; "en {}", args)` when
/// the two need different arguments.
#[macro_export]
macro_rules! tf {
    ($vi:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        match $crate::lang::current() {
            $crate::lang::Lang::Vi => format!($vi $(, $arg)*),
            $crate::lang::Lang::En => format!($en $(, $arg)*),
        }
    };
    ($vi:literal $(, $vi_arg:expr)*; $en:literal $(, $en_arg:expr)* $(,)?) => {
        match $crate::lang::current() {
            $crate::lang::Lang::Vi => format!($vi $(, $vi_arg)*),
            $crate::lang::Lang::En => format!($en $(, $en_arg)*),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_macros_follow_the_language() {
        let name = "x";
        let say = || (t!("chào", "hello"), tf!("chào {name} {}", "hello {name} {}", 2));
        assert_eq!(with_lang(Lang::Vi, say), ("chào", "chào x 2".to_string()));
        assert_eq!(with_lang(Lang::En, say), ("hello", "hello x 2".to_string()));
        let count = |n: u32| tf!("{n} ngày"; "{}", plural(n, "day"));
        assert_eq!(with_lang(Lang::Vi, || count(1)), "1 ngày");
        assert_eq!(with_lang(Lang::En, || [0, 1, 11].map(count)), ["0 days", "1 day", "11 days"]);
    }

    #[test]
    fn the_language_comes_back_after_a_panic() {
        let before = current();
        let other = if before == Lang::Vi { Lang::En } else { Lang::Vi };
        let _ = std::panic::catch_unwind(|| with_lang(other, || panic!("stop")));
        assert_eq!(current(), before);
    }

    #[test]
    fn only_vietnamese_locales_get_vietnamese() {
        for name in ["vi", "vi-VN", "VI_vn"] {
            assert_eq!(Lang::from_locale(Some(name)), Lang::Vi, "{name}");
        }
        for name in [None, Some(""), Some("en-US"), Some("vie-x"), Some("fr-FR")] {
            assert_eq!(Lang::from_locale(name), Lang::En, "{name:?}");
        }
    }

    #[test]
    fn a_saved_choice_is_read_back_and_junk_is_not() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = file_in(dir.path());
        assert_eq!(load(&file), None);
        for lang in [Lang::En, Lang::Vi] {
            save(&file, lang).expect("save");
            assert_eq!(load(&file), Some(lang));
        }
        std::fs::write(&file, " en\r\n").expect("write");
        assert_eq!(load(&file), Some(Lang::En));
        for junk in [&b""[..], b"english", b"\xff\xfe"] {
            std::fs::write(&file, junk).expect("write");
            assert_eq!(load(&file), None, "{junk:?}");
        }
    }
}
