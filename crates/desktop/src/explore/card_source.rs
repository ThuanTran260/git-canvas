//! What a section shows, made safe to draw and ready to wrap.

use git_canvas_core::t;
use std::borrow::Cow;
use std::sync::Arc;

use git_canvas_core::browse::patch::{mask_unassigned, LINE_LIMIT};
use git_canvas_core::browse::{FileDiff, Line, LineKind};

use super::diff_text::DiffText;
use super::glyphs::only_with_a_glyph;
use super::key::Key;

/// The most characters of a path or title that are kept.
const TITLE_LIMIT: usize = 300;

/// What the map knows about a chosen item. A file without a patch is a `Diff` without lines.
#[derive(Clone)]
pub enum SectionText {
    Loading,
    /// With what to say; the card offers to try again.
    Failed { message: String },
    /// GitHub no longer has it.
    Gone,
    Diff(Arc<FileDiff>),
    /// A file of a merge commit, whose changes are those since its first parent.
    Merged(Arc<FileDiff>),
    Prose { title: String, text: Arc<str>, url: String },
}

/// Without what is in it: that is private code.
impl std::fmt::Debug for SectionText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Loading => "Loading",
            Self::Failed { .. } => "Failed",
            Self::Gone => "Gone",

            Self::Diff(_) => "Diff",
            Self::Merged(_) => "Merged",
            Self::Prose { .. } => "Prose",
        })
    }
}

impl SectionText {
    /// Whether both show the same thing.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Loading, Self::Loading) | (Self::Gone, Self::Gone) => true,
            (Self::Failed { message: a }, Self::Failed { message: b }) => a == b,

            (Self::Diff(a), Self::Diff(b)) | (Self::Merged(a), Self::Merged(b)) => {
                Arc::ptr_eq(a, b)
            }
            (
                Self::Prose { title: a, text: b, url: c },
                Self::Prose { title: d, text: e, url: f },
            ) => a == d && b == e && c == f,
            _ => false,
        }
    }
}

/// One item with what drawing it needs, shared by the card it is on.
#[derive(Debug)]
pub struct Source {
    raw: SectionText,
    /// Path, or title of a pull request or comment; safe to draw.
    pub title: String,
    /// The path before a rename, safe to draw.
    pub old_path: Option<String>,
    pub added: u32,
    pub removed: u32,
    /// Empty when there is nothing to show but a note.
    pub text: DiffText,
}

impl Source {
    pub fn new(key: &Key, raw: SectionText) -> Self {
        // What to call an item of which nothing but the key is known.
        let name = match key {
            Key::File(_, _, path) => clean(path),
            Key::Pr(_, _, number) => format!("PR #{number}"),
            Key::Comment(..) => t!("Bình luận", "Comment").to_string(),
            _ => String::new(),
        };
        let (mut added, mut removed, mut old_path) = (0, 0, None);
        let (title, text) = match &raw {
            SectionText::Loading | SectionText::Failed { .. } | SectionText::Gone => {
                (name, DiffText::from_lines(Vec::new()))
            }
            SectionText::Diff(file) | SectionText::Merged(file) => {
                (added, removed) = (file.added, file.removed);
                old_path = file.old_path.as_deref().map(clean);
                let lines = file.lines.iter().flatten().map(drawn).collect();
                (clean(&file.path), DiffText::from_lines(lines))
            }
            SectionText::Prose { title, text, .. } => (clean(title), prose(text)),
        };
        Self { raw, title, old_path, added, removed, text }
    }

    /// Whether `raw` shows what this was made from.
    pub fn made_from(&self, raw: &SectionText) -> bool {
        self.raw.same(raw)
    }

    pub fn url(&self) -> Option<&str> {
        match &self.raw {
            SectionText::Loading | SectionText::Failed { .. } | SectionText::Gone => None,
            SectionText::Prose { url, .. } => Some(url),
            SectionText::Diff(file) | SectionText::Merged(file) => Some(&file.url),
        }
    }

    /// Whether the changes are those since the first of several parents.
    pub fn is_merged(&self) -> bool {
        matches!(self.raw, SectionText::Merged(_))
    }

    pub fn is_prose(&self) -> bool {
        matches!(self.raw, SectionText::Prose { .. })
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.raw, SectionText::Loading)
    }

    /// What stands in place of the lines; `None` when there are lines, or nothing to say.
    pub fn note(&self) -> Option<&str> {
        if !self.text.lines().is_empty() {
            return None;
        }
        match &self.raw {
            SectionText::Loading => Some(t!("Đang tải…", "Loading…")),
            SectionText::Failed { message } => Some(message),
            SectionText::Gone => Some(t!("GitHub không còn nội dung này", "No longer on GitHub")),
            SectionText::Prose { .. } => Some(t!("Không có nội dung", "Nothing here")),
            _ => Some(t!(
                "GitHub không gửi nội dung thay đổi cho file này",
                "GitHub did not send the changes of this file"
            )),
        }
    }

    /// Whether asking again may help.
    pub fn has_failed(&self) -> bool {
        matches!(self.raw, SectionText::Failed { .. })
    }

    /// What can be pressed under the note.
    pub fn link(&self) -> Option<&'static str> {
        self.note()?;
        if self.has_failed() {
            return Some(t!("Thử lại", "Try again"));
        }
        self.url().map(|_| t!("Mở trên GitHub", "Open on GitHub"))
    }

    pub fn can_copy(&self) -> bool {
        match &self.raw {
            SectionText::Prose { .. } => true,
            SectionText::Diff(file) | SectionText::Merged(file) => file.lines.is_some(),
            _ => false,
        }
    }

    /// The whole patch, or the whole text, with every line as GitHub sent it.
    pub fn copy(&self) -> Option<String> {
        match &self.raw {
            SectionText::Prose { text, .. } => Some(text.to_string()),
            SectionText::Diff(file) | SectionText::Merged(file) => {
                let lines = file.lines.as_ref()?;
                let mut patch = String::new();
                for line in lines {
                    patch.push_str(match line.kind {
                        LineKind::Context => " ",
                        LineKind::Add => "+",
                        LineKind::Remove => "-",
                        LineKind::Hunk | LineKind::Note => "",
                    });
                    patch.push_str(line.full.as_deref().unwrap_or(&line.text));
                    patch.push('\n');
                }
                Some(patch)
            }
            _ => None,
        }
    }
}

/// Replaces what could break or reorder the screen, and what no font can be counted on to have
/// or has, and cuts what is very long.
fn clean(text: &str) -> String {
    let safe: String = mask_unassigned(text).chars().take(TITLE_LIMIT).map(safe).collect();
    only_with_a_glyph(&safe).into_owned()
}

fn safe(c: char) -> char {
    match c {
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
            '\u{fffd}'
        }
        '\t' | '\n' => ' ',
        c if c.is_control() => '\u{fffd}',
        c => c,
    }
}

/// A line of a diff as it can be drawn; `full` keeps what came, for a copy.
fn drawn(line: &Line) -> Line {
    let mut drawn = line.clone();
    if let Cow::Owned(text) = only_with_a_glyph(&line.text) {
        let came = std::mem::replace(&mut drawn.text, text);
        drawn.full.get_or_insert(came);
    }
    drawn
}

/// A pull request or comment body as lines that wrap like code; a very long paragraph ends in
/// "…". Only the lines are cleaned here: a copy gives `text` itself.
fn prose(text: &str) -> DiffText {
    let lines = text.lines().map(|line| {
        let safe: String = mask_unassigned(line).chars().take(LINE_LIMIT).map(safe).collect();
        let mut shown = only_with_a_glyph(&safe).into_owned();
        if line.chars().nth(LINE_LIMIT).is_some() {
            shown.push('…');
        }
        Line { kind: LineKind::Context, old: None, new: None, text: shown, full: None }
    });
    DiffText::from_lines(lines.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_canvas_core::browse::{FileStatus, RepoId, Sha};

    fn file_key(path: &str) -> Key {
        let repo = RepoId::parse("me/r").expect("a repository");
        let sha = Sha::parse(&"0".repeat(40)).expect("a commit");
        Key::File(repo, sha, path.into())
    }

    #[test]
    fn characters_no_font_has_are_not_drawn_in_a_comment_and_are_copied() {
        crate::explore::glyphs::tests::no_font_for('\u{17000}');
        let body: Arc<str> = "a\u{17000}b\n中 \u{17001}".into();
        let raw = SectionText::Prose {
            title: "t\u{17000}".into(),
            text: body.clone(),
            url: "https://github.com/me/r/\u{17000}".into(),
        };
        let source = Source::new(&file_key("x"), raw);
        let lines: Vec<&str> = source.text.lines().iter().map(|line| line.text.as_str()).collect();
        assert_eq!((source.title.as_str(), lines), ("t\u{fffd}", vec!["a\u{fffd}b", "中 \u{fffd}"]));
        assert_eq!(source.copy().as_deref(), Some(&*body));
        assert_eq!(source.url(), Some("https://github.com/me/r/\u{17000}"));
    }

    #[test]
    fn characters_no_font_has_are_not_drawn_in_a_diff_and_are_copied() {
        crate::explore::glyphs::tests::no_font_for('\u{17000}');
        // The tab is shown as spaces, so this line already had its text apart from what came.
        let patch = "@@ -1 +1 @@\n-\tlet a = \u{17000}\u{17001}; // same\n+\tlet a = x; // same";
        let file = FileDiff {
            path: "\u{17000}.rs".into(),
            old_path: Some("o\u{17000}".into()),
            status: FileStatus::Renamed,
            added: 1,
            removed: 1,
            lines: Some(git_canvas_core::browse::patch::parse_patch(patch)),
            url: String::new(),
        };
        let source = Source::new(&file_key(&file.path), SectionText::Diff(Arc::new(file)));
        assert_eq!((source.title.as_str(), source.old_path.as_deref()), ("\u{fffd}.rs", Some("o\u{fffd}")));
        let marked = |at: usize| {
            let text = &source.text.lines()[at].text;
            (text.trim_start(), &text[source.text.mark(at).expect("a changed word")])
        };
        assert_eq!(marked(1), ("let a = \u{fffd}\u{fffd}; // same", "\u{fffd}\u{fffd}"));
        assert_eq!(marked(2), ("let a = x; // same", "x"));
        assert_eq!(source.copy().as_deref(), Some(&*format!("{patch}\n")));
    }

    /// No font can be counted on for these, so none reaches the shaper; a copy still has them.
    #[test]
    fn private_and_unassigned_characters_are_not_drawn_and_are_copied() {
        let body: Arc<str> = "a\u{f0000}b\n\u{378}c".into();
        let raw = SectionText::Prose {
            title: "t\u{e000}".into(),
            text: body.clone(),
            url: String::new(),
        };
        let source = Source::new(&file_key("x"), raw);
        let lines: Vec<&str> = source.text.lines().iter().map(|line| line.text.as_str()).collect();
        assert_eq!((source.title.as_str(), lines), ("t\u{fffd}", vec!["a\u{fffd}b", "\u{fffd}c"]));
        assert_eq!(source.copy().as_deref(), Some(&*body));

        let file = FileDiff {
            path: "p\u{e000}".into(),
            old_path: Some("o\u{378}".into()),
            status: FileStatus::Renamed,
            added: 1,
            removed: 0,
            lines: Some(git_canvas_core::browse::patch::parse_patch("@@ -0 +1 @@\n+z\u{f0000}")),
            url: String::new(),
        };
        let source = Source::new(&file_key(&file.path), SectionText::Diff(Arc::new(file)));
        assert_eq!((source.title.as_str(), source.old_path.as_deref()), ("p\u{fffd}", Some("o\u{fffd}")));
        assert_eq!(source.text.lines()[1].text, "z\u{fffd}");
        assert_eq!(source.copy().as_deref(), Some("@@ -0 +1 @@\n+z\u{f0000}\n"));
        let waiting = Source::new(&file_key("w\u{e000}"), SectionText::Loading);
        assert_eq!(waiting.title, "w\u{fffd}");
    }
}
