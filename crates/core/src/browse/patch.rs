//! Turning a unified patch into numbered lines.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::Regex;

use super::{Line, LineKind};

/// The most characters of a line that are shown.
pub const LINE_LIMIT: usize = 2_000;

/// The lines of one file's patch. Anything outside a hunk is dropped. Lines under a header that
/// cannot be read are kept without numbers, because a lost change would look like none.
pub fn parse_patch(patch: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    // The next old and new line numbers, if known, while inside a hunk.
    let mut at: Option<Option<(u32, u32)>> = None;
    for raw in patch.split_terminator('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        // Code always has a prefix, so `@@` at the start is a header.
        if raw.starts_with("@@") {
            at = Some(hunk_start(raw));
            lines.push(line(LineKind::Hunk, None, None, raw));
            continue;
        }
        let Some(numbers) = at.as_mut() else { continue };
        let mut chars = raw.chars();
        // A context line may have lost its only space.
        let prefix = chars.next().unwrap_or(' ');
        let code = chars.as_str();
        let (kind, in_old, in_new) = match prefix {
            ' ' => (LineKind::Context, true, true),
            '-' => (LineKind::Remove, true, false),
            '+' => (LineKind::Add, false, true),
            '\\' => {
                lines.push(line(LineKind::Note, None, None, raw));
                continue;
            }
            _ => continue,
        };
        let (old, new) = numbers.unzip();
        lines.push(line(kind, old.filter(|_| in_old), new.filter(|_| in_new), code));
        if let Some((old, new)) = numbers {
            *old = old.saturating_add(u32::from(in_old));
            *new = new.saturating_add(u32::from(in_new));
        }
    }
    lines
}

/// The first old and new line numbers of `@@ -a[,b] +c[,d] @@ …`.
fn hunk_start(header: &str) -> Option<(u32, u32)> {
    let (ranges, _) = header.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let start = |range: &str| {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        count.parse::<u32>().ok()?;
        start.parse::<u32>().ok()
    };
    Some((start(old)?, start(new)?))
}

/// Whether a character could break or reorder the screen: a control, a direction
/// mark or a line separator. U+200D is not one, because emoji need it.
pub fn unsafe_to_draw(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Whether a character splits a line into paragraphs for the text shaper only, which ends the
/// program when their directions differ. The direction marks do not.
pub fn ends_the_shaper(c: char) -> bool {
    c.is_control() || c == '\u{2029}'
}

/// A text of more than one line made safe to draw.
pub fn drawable(text: &str) -> String {
    text.replace(|c| c != '\n' && unsafe_to_draw(c), " ")
}

/// `text` with U+FFFD for each private-use or unassigned character. No font can be counted on to
/// have them, and the shaper takes about a millisecond for each to find that out. Only for what
/// is shown: such a character is no danger to what is written back.
pub fn mask_unassigned(text: &str) -> Cow<'_, str> {
    static NO_FONT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{Cn}\p{Co}]").expect("valid character classes"));
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    NO_FONT.replace_all(text, "\u{fffd}")
}

/// One line made safe to draw: tabs reach the next multiple of 4, characters
/// that could break or reorder the screen become U+FFFD, as do those of
/// [`mask_unassigned`], and no more than [`LINE_LIMIT`] characters are kept.
/// `full` holds `code` whenever `text` differs from it.
fn line(kind: LineKind, old: Option<u32>, new: Option<u32>, code: &str) -> Line {
    let mut text = String::with_capacity(code.len().min(LINE_LIMIT));
    let mut count = 0;
    let mut cut = false;
    for c in mask_unassigned(code).chars() {
        let (shown, times) = match c {
            '\t' => (' ', 4 - count % 4),
            c if unsafe_to_draw(c) => ('\u{fffd}', 1),
            c => (c, 1),
        };
        let fits = times.min(LINE_LIMIT - count);
        text.extend(std::iter::repeat_n(shown, fits));
        count += fits;
        if fits < times {
            cut = true;
            break;
        }
    }
    if cut {
        // The last character makes room for the mark.
        text.pop();
        text.push('…');
    }
    let full = (text != code).then(|| code.to_owned());
    Line { kind, old, new, text, full }
}

#[cfg(test)]
mod tests {
    use super::super::LineKind::{self, Add, Context, Hunk, Note, Remove};
    use super::*;

    type Row<'a> = (LineKind, Option<u32>, Option<u32>, &'a str);

    fn rows(lines: &[Line]) -> Vec<Row<'_>> {
        lines.iter().map(|l| (l.kind, l.old, l.new, l.text.as_str())).collect()
    }

    #[test]
    fn numbers_restart_at_each_hunk_header() {
        let lines = parse_patch("@@ -1 +1 @@\n-a\n+b\n@@ -10,2 +20,3 @@ fn main() {\n x\n+y\n z\n");
        assert_eq!(
            rows(&lines),
            [
                (Hunk, None, None, "@@ -1 +1 @@"),
                (Remove, Some(1), None, "a"),
                (Add, None, Some(1), "b"),
                (Hunk, None, None, "@@ -10,2 +20,3 @@ fn main() {"),
                (Context, Some(10), Some(20), "x"),
                (Add, None, Some(21), "y"),
                (Context, Some(11), Some(22), "z"),
            ]
        );
        assert!(lines.iter().all(|l| l.full.is_none()));
    }

    #[test]
    fn the_missing_newline_mark_is_a_note_without_numbers() {
        let lines = parse_patch("@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+a\n");
        assert_eq!(
            rows(&lines)[2..],
            [(Note, None, None, "\\ No newline at end of file"), (Add, None, Some(1), "a")]
        );
    }

    #[test]
    fn crlf_loses_its_carriage_return() {
        let lines = parse_patch("@@ -1 +1 @@\r\n-a\r\n+b\r");
        assert_eq!(
            rows(&lines),
            [(Hunk, None, None, "@@ -1 +1 @@"), (Remove, Some(1), None, "a"), (Add, None, Some(1), "b")]
        );
        assert!(lines.iter().all(|l| l.full.is_none()));
    }

    #[test]
    fn code_that_looks_like_a_header_stays_code() {
        let lines = parse_patch("@@ -1,3 +1,3 @@\n @@ -9 +9 @@\n---- a\n++++ b\n-@@\n+@@\n");
        assert_eq!(
            rows(&lines)[1..],
            [
                (Context, Some(1), Some(1), "@@ -9 +9 @@"),
                (Remove, Some(2), None, "--- a"),
                (Add, None, Some(2), "+++ b"),
                (Remove, Some(3), None, "@@"),
                (Add, None, Some(3), "@@"),
            ]
        );
    }

    #[test]
    fn tabs_reach_the_next_multiple_of_four_characters() {
        let lines = parse_patch("@@ -1 +1,3 @@\n+\ta\n+ab\tc\td\n+é漢😀\tx\n");
        let texts: Vec<&str> = lines[1..].iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["    a", "ab  c   d", "é漢😀 x"]);
        let fulls: Vec<Option<&str>> = lines[1..].iter().map(|l| l.full.as_deref()).collect();
        assert_eq!(fulls, [Some("\ta"), Some("ab\tc\td"), Some("é漢😀\tx")]);
    }

    #[test]
    fn a_makefile_line_copies_back_with_its_tab() {
        let lines = parse_patch("@@ -1 +1 @@\n+\tcargo build\n");
        assert_eq!(lines[1].text, "    cargo build");
        assert_eq!(lines[1].full.as_deref().unwrap_or(&lines[1].text), "\tcargo build");
    }

    #[test]
    fn a_zero_width_joiner_stays() {
        let family = "👨\u{200d}👩\u{200d}👧";
        let lines = parse_patch(&format!("@@ -1 +1 @@\n+{family}\n"));
        assert_eq!((lines[1].text.as_str(), &lines[1].full), (family, &None));
    }

    #[test]
    fn control_and_bidi_characters_are_replaced_in_text_and_kept_in_full() {
        for bad in ['\0', '\u{1b}', '\r', '\u{7f}', '\u{85}', '\u{202a}', '\u{202e}', '\u{2066}', '\u{2069}', '\u{200e}', '\u{200f}', '\u{061c}', '\u{2028}', '\u{2029}'] {
            let lines = parse_patch(&format!("@@ -1 +1 @@ h{bad}\n+a{bad}b\n"));
            assert_eq!(lines[1].text, "a\u{fffd}b", "{bad:?}");
            assert_eq!(lines[1].full, Some(format!("a{bad}b")), "{bad:?}");
            // The header's own last `\r` is its line ending.
            if bad != '\r' {
                assert_eq!(lines[0].text, "@@ -1 +1 @@ h\u{fffd}", "{bad:?}");
            }
        }
    }

    #[test]
    fn private_and_unassigned_characters_are_replaced_in_text_and_kept_in_full() {
        // Unassigned: U+0378, U+FFFF, U+E0080. The others are for private use.
        let bad = "\u{378}\u{ffff}\u{e0080}\u{e000}\u{f8ff}\u{f0000}\u{10fffd}";
        for bad in bad.chars() {
            let lines = parse_patch(&format!("@@ -1 +1 @@ h{bad}\n+a{bad}b\n"));
            assert_eq!(lines[0].text, "@@ -1 +1 @@ h\u{fffd}", "{bad:?}");
            assert_eq!(lines[1].text, "a\u{fffd}b", "{bad:?}");
            assert_eq!(lines[1].full, Some(format!("a{bad}b")), "{bad:?}");
        }
    }

    #[test]
    fn text_made_of_assigned_characters_is_not_copied() {
        let usual = "a\tb Tiếng Việt 中文 한글 אב 👨\u{200d}👩\u{fe0f} \u{2029}\u{202e}";
        assert!(matches!(mask_unassigned(usual), Cow::Borrowed(text) if text == usual));
        assert_eq!(mask_unassigned("é\u{e000}中\u{378}"), "é\u{fffd}中\u{fffd}");
    }

    #[test]
    fn a_very_long_line_is_cut_for_display_and_kept_whole() {
        let long = "漢".repeat(100_000);
        let lines = parse_patch(&format!("@@ -1 +1 @@\n+{long}\n"));
        assert_eq!(lines[1].text.chars().count(), LINE_LIMIT);
        assert_eq!(lines[1].text, format!("{}…", "漢".repeat(LINE_LIMIT - 1)));
        assert_eq!(lines[1].full.as_deref(), Some(long.as_str()));
    }

    #[test]
    fn a_line_at_the_limit_is_not_cut() {
        let exact = "a".repeat(LINE_LIMIT);
        let lines = parse_patch(&format!("@@ -1 +1,2 @@\n+{exact}\n+{exact}b\n"));
        assert_eq!((lines[1].text.as_str(), &lines[1].full), (exact.as_str(), &None));
        assert!(lines[2].text.ends_with('…'));
        assert_eq!(lines[2].text.chars().count(), LINE_LIMIT);
    }

    #[test]
    fn a_tab_that_crosses_the_limit_is_cut() {
        let line = format!("{}\tz", "a".repeat(LINE_LIMIT - 2));
        let lines = parse_patch(&format!("@@ -1 +1 @@\n+{line}\n"));
        assert_eq!(lines[1].text.chars().count(), LINE_LIMIT);
        assert!(lines[1].text.ends_with('…'));
        assert_eq!(lines[1].full, Some(line));
    }

    #[test]
    fn lines_under_an_unreadable_header_stay_without_numbers() {
        for header in ["@@", "@@ @@", "@@ -x +1 @@", "@@ -1, +1 @@", "@@ -1 +99999999999 @@"] {
            let lines = parse_patch(&format!("@@ -1 +1 @@\n a\n{header}\n-b\n+c\n d\n@@ -7 +8 @@\n e\n"));
            assert_eq!(
                rows(&lines)[2..],
                [
                    (Hunk, None, None, header),
                    (Remove, None, None, "b"),
                    (Add, None, None, "c"),
                    (Context, None, None, "d"),
                    (Hunk, None, None, "@@ -7 +8 @@"),
                    (Context, Some(7), Some(8), "e"),
                ]
            );
        }
    }

    #[test]
    fn an_empty_or_damaged_patch_does_not_panic() {
        for patch in ["", "\n", "garbage", "+a\n-b\n"] {
            assert!(parse_patch(patch).is_empty(), "{patch:?}");
        }
        // Huge numbers do not overflow, and an unknown or empty line does not stop the hunk.
        let max = u32::MAX;
        let lines = parse_patch(&format!("@@ -{max} +{max} @@\n a\n\n?\n b"));
        assert_eq!(lines.len(), 4);
        assert_eq!(rows(&lines)[3], (Context, Some(max), Some(max), "b"));
    }
}
