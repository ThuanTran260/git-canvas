//! Characters that no installed font has are not given to the shaper.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::shaped::shape;

/// Characters of a page that are tried before the page counts as one that no font has.
const TRIES: usize = 4;
/// What all tries of one run of the app may take together. A page not decided by then counts as
/// one that no font has.
const TRYING_TIME: Duration = Duration::from_millis(500);
/// The most that one try counts for. The first character without a glyph makes the shaper open
/// every font file, once a run, which alone can take longer than [`TRYING_TIME`] on a slow PC.
const ONE_TRY: Duration = Duration::from_millis(50);

/// What the tries of a page of 256 characters have shown.
#[derive(Default)]
struct Page {
    covered: bool,
    /// The characters tried without a glyph.
    missed: Vec<char>,
}

/// The pages tried so far, and the time that trying them has taken.
#[derive(Default)]
struct Pages(HashMap<u32, Page>, Duration);

thread_local! {
    /// Of the thread of the window, where every text is made ready; each test has its own.
    static PAGES: RefCell<Pages> = Default::default();
}

impl Pages {
    /// `text` with U+FFFD for the characters of pages that no font has. `has` says whether a
    /// character has a glyph, and what asking took.
    fn mask<'a>(&mut self, text: &'a str, mut has: impl FnMut(char) -> (bool, Duration)) -> Cow<'a, str> {
        if text.is_ascii() {
            return Cow::Borrowed(text);
        }
        let Pages(pages, spent) = self;
        // All tries first, so that a page shows the same all through the text.
        for c in text.chars().filter(|&c| !usual(c)) {
            let page = pages.entry(u32::from(c) >> 8).or_default();
            let decided = page.covered || page.missed.len() >= TRIES || page.missed.contains(&c);
            if decided || *spent >= TRYING_TIME {
                continue;
            }
            let (covered, took) = has(c);
            *spent += took.min(ONE_TRY);
            if covered {
                page.covered = true;
            } else {
                page.missed.push(c);
            }
        }
        let shown = |c| usual(c) || pages.get(&(u32::from(c) >> 8)).is_some_and(|page| page.covered);
        if text.chars().all(shown) {
            return Cow::Borrowed(text);
        }
        Cow::Owned(text.chars().map(|c| if shown(c) { c } else { '\u{fffd}' }).collect())
    }
}

/// The usual scripts and symbols, and the tags and variation selectors, which show nothing by
/// themselves: never tried and never replaced.
fn usual(c: char) -> bool {
    matches!(
        u32::from(c),
        0..=0x11ff
            | 0x1e00..=0x2bff
            | 0x2e80..=0x9fff
            | 0xac00..=0xd7af
            | 0xf900..=0xfaff
            | 0xfe00..=0xffff
            | 0x1f000..=0x1faff
            | 0x20000..=0x3ffff
            | 0xe0000..=0xe01ef
    )
}

/// Whether the shaper finds a glyph for `c` in any installed font, and how long it looked.
fn shaped_has(c: char) -> (bool, Duration) {
    // Tests have no app to load the bundled fonts.
    #[cfg(test)]
    crate::theme::register_bundled_fonts_for_test();

    let start = Instant::now();
    let text = shape(c.encode_utf8(&mut [0; 4]), crate::theme::UI_FONT);
    let mut glyphs = text.buffer().layout_runs().flat_map(|run| run.glyphs.iter());
    let has = glyphs.all(|glyph| glyph.glyph_id != 0);
    (has, start.elapsed())
}

/// `text` as it can be drawn. A character that no font has costs the shaper about a millisecond
/// each time, as it asks every font, so it shows as U+FFFD. For what is drawn only: copies, links
/// and requests keep the text as it came.
pub fn only_with_a_glyph(text: &str) -> Cow<'_, str> {
    PAGES.with_borrow_mut(|pages| pages.mask(text, shaped_has))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Lets the page of `c` count as one that no font has, whatever is installed on this PC.
    pub fn no_font_for(c: char) {
        PAGES.with_borrow_mut(|pages| {
            let page = pages.0.entry(u32::from(c) >> 8).or_default();
            *page = Page { covered: false, missed: vec!['\0'; TRIES] };
        });
    }

    /// What `pages` shows of `text` when a font has the characters of `covered` and each try
    /// takes `cost` milliseconds, and the characters that were tried.
    fn masked(pages: &mut Pages, text: &str, covered: &str, cost: u64) -> (String, String) {
        let mut tried = String::new();
        let shown = pages.mask(text, |c| {
            tried.push(c);
            (covered.contains(c), Duration::from_millis(cost))
        });
        (shown.into_owned(), tried)
    }

    fn page_of(first: u32, characters: u32) -> String {
        (first..first + characters).filter_map(char::from_u32).collect()
    }

    /// The first characters of so many pages that are not usual.
    fn first_of_pages(count: u32) -> String {
        (0..count).filter_map(|page| char::from_u32(0x17000 + page * 256)).collect()
    }

    #[test]
    fn a_page_is_given_up_after_four_characters_without_a_glyph() {
        let mut pages = Pages::default();
        let tangut = page_of(0x17000, 10);
        let replaced = "\u{fffd}".repeat(10);
        let (shown, tried) = masked(&mut pages, &tangut, "", 1);
        assert_eq!((shown.as_str(), tried), (replaced.as_str(), page_of(0x17000, 4)));
        let (shown, tried) = masked(&mut pages, &tangut, "", 1);
        assert_eq!((shown.as_str(), tried.as_str()), (replaced.as_str(), ""));
    }

    #[test]
    fn the_same_character_is_tried_once() {
        let mut pages = Pages::default();
        let (_, tried) = masked(&mut pages, "\u{17000}\u{17000}\u{17000}", "", 1);
        assert_eq!(tried, "\u{17000}");
        let (_, tried) = masked(&mut pages, "\u{17000}\u{17001}", "", 1);
        assert_eq!(tried, "\u{17001}");
    }

    #[test]
    fn one_glyph_leaves_the_whole_page_alone() {
        let mut pages = Pages::default();
        let tangut = page_of(0x17000, 10);
        let (shown, tried) = masked(&mut pages, &tangut, "\u{17002}", 1);
        assert_eq!((shown.as_str(), tried), (tangut.as_str(), page_of(0x17000, 3)));
        let (shown, tried) = masked(&mut pages, "a \u{17050}", "", 1);
        assert_eq!((shown.as_str(), tried.as_str()), ("a \u{17050}", ""));
        // The next page is another question.
        let (shown, tried) = masked(&mut pages, "\u{17100}", "", 1);
        assert_eq!((shown.as_str(), tried.as_str()), ("\u{fffd}", "\u{17100}"));
    }

    #[test]
    fn tries_end_when_half_a_second_has_gone_into_them() {
        let mut pages = Pages::default();
        let all = first_of_pages(15);
        let (shown, tried) = masked(&mut pages, &all, &all, 50);
        let ten: String = all.chars().take(10).collect();
        assert_eq!(tried, ten);
        assert_eq!(shown, format!("{ten}{}", "\u{fffd}".repeat(5)));
        // What was decided stays decided; nothing new is asked.
        let (shown, tried) = masked(&mut pages, &all, &all, 0);
        assert_eq!((shown, tried.as_str()), (format!("{ten}{}", "\u{fffd}".repeat(5)), ""));
    }

    #[test]
    fn a_first_try_that_opens_every_font_leaves_time_for_the_others() {
        let mut pages = Pages::default();
        let all = first_of_pages(15);
        let mut tries = 0;
        let shown = pages.mask(&all, |c| {
            tries += 1;
            let took = if tries == 1 { 3_000 } else { 2 };
            (!all.starts_with(c), Duration::from_millis(took))
        });
        let others: String = all.chars().skip(1).collect();
        assert_eq!((shown.into_owned(), tries), (format!("\u{fffd}{others}"), 15));
    }

    #[test]
    fn usual_scripts_are_neither_tried_nor_changed() {
        let usual = "Tiếng Việt đầy đủ, 中文漢字, 한국어, עברית, العربية, ไทย, हिन्दी, ᄀ\u{11ff}, \
                     \u{1e00}⌘→\u{2bff}, \u{2e80}\u{9fff}, \u{ac00}\u{d7af}, \u{f900}\u{faff}, \
                     \u{fe0f}\u{fffd}, 🚀👩\u{200d}💻\u{1f000}\u{1faff}, \u{20000}\u{3ffff}, \
                     🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f} 葛\u{e0100}\u{e01ef}";
        let mut pages = Pages::default();
        let shown = pages.mask(usual, |c| panic!("tried U+{:04X}", u32::from(c)));
        assert!(matches!(shown, Cow::Borrowed(shown) if shown == usual));
        for next_to in [0x1200, 0x1dff, 0x2c00, 0x2e7f, 0xa000, 0xabff, 0xd7b0, 0xfb00, 0xfdff, 0x10000, 0x1efff, 0x1fb00, 0x40000, 0xe01f0] {
            let c = char::from_u32(next_to).expect("a character");
            let (_, tried) = masked(&mut Pages::default(), &c.to_string(), "", 0);
            assert_eq!(tried, c.to_string(), "U+{next_to:04X}");
        }
    }

    /// Windows has a font for Ethiopic and none for Tangut.
    #[test]
    fn the_shaper_says_which_characters_have_a_glyph() {
        assert_eq!(only_with_a_glyph("a\u{17000}b\u{1200}"), "a\u{fffd}b\u{1200}");
    }
}
