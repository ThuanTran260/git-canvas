//! What is on the cards: their sections, where each one starts, and the wrapped text.
//!
//! All lengths are world px. The layout is worked out from the frame a card is heading for, so a
//! frame that is still moving does not wrap its text again on every step.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use git_canvas_core::browse::patch::LINE_LIMIT;
use git_canvas_core::browse::{FileDiff, FileStatus, Line, LineKind};
use iced::advanced::text::{self, Paragraph as _};
use iced::{alignment, Font, Pixels, Size};

use super::cards::{Card, CardId, Cards};
use super::diff_text::{Columns, DiffText, Wrapped};
use super::key::Key;

/// Height of the card header.
pub const HEAD: f32 = 38.0;
/// Height of a section header.
pub const SEC: f32 = 29.0;
/// Space under the body.
pub const BOTTOM: f32 = 6.0;
/// The rim of the card, which the body stands inside.
pub const RIM: f32 = 1.0;
/// Space left and right of a column.
pub const PAD: f32 = 8.0;
/// Space between a line number, the sign and the code.
pub const GAP: f32 = 6.0;
/// Row height per text size.
const ROW: f32 = 1.55;
/// Advance of one mono character per text size.
pub const ADVANCE: f32 = 0.6;
/// Height of each of the two rows that stand in for a missing patch.
pub const NOTE_ROW: f32 = 20.0;
/// The most characters of a path or title that are kept.
const TITLE_LIMIT: usize = 300;
/// Shaped texts kept before the older half is dropped.
const CACHE_HALF: usize = 1500;

/// What the map knows about a chosen item.
#[derive(Debug, Clone)]
pub enum SectionText {
    Loading,
    NoPatch { url: String },
    Diff(Arc<FileDiff>),
    Prose { title: String, text: Arc<str>, url: String },
}

impl SectionText {
    /// Whether both show the same thing.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Loading, Self::Loading) => true,
            (Self::NoPatch { url: a }, Self::NoPatch { url: b }) => a == b,
            (Self::Diff(a), Self::Diff(b)) => Arc::ptr_eq(a, b),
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
    pub added: u32,
    pub removed: u32,
    /// Empty when there is nothing to show but a note.
    pub text: DiffText,
}

impl Source {
    fn new(key: &Key, raw: SectionText) -> Self {
        let path = match key {
            Key::File(_, _, path) => path.as_ref(),
            _ => "",
        };
        let (mut added, mut removed) = (0, 0);
        let (title, text) = match &raw {
            SectionText::Loading | SectionText::NoPatch { .. } => (clean(path), empty_text()),
            SectionText::Diff(file) => {
                (added, removed) = (file.added, file.removed);
                let title = match &file.old_path {
                    Some(old) => format!("{} → {}", clean(old), clean(&file.path)),
                    None => clean(&file.path),
                };
                (title, DiffText::new(file))
            }
            SectionText::Prose { title, text, .. } => (clean(title), prose(text)),
        };
        Self { raw, title, added, removed, text }
    }

    pub fn url(&self) -> Option<&str> {
        match &self.raw {
            SectionText::Loading => None,
            SectionText::NoPatch { url } | SectionText::Prose { url, .. } => Some(url),
            SectionText::Diff(file) => Some(&file.url),
        }
    }

    pub fn is_prose(&self) -> bool {
        matches!(self.raw, SectionText::Prose { .. })
    }

    /// What stands in place of the lines; `None` when there are lines, or nothing to say.
    pub fn note(&self) -> Option<&'static str> {
        if !self.text.lines().is_empty() {
            return None;
        }
        match self.raw {
            SectionText::Loading => Some("Đang tải…"),
            SectionText::Prose { .. } => None,
            _ => Some("GitHub không gửi nội dung thay đổi cho file này"),
        }
    }

    /// The whole patch, or the whole text, with every line as GitHub sent it.
    fn copy(&self) -> Option<String> {
        match &self.raw {
            SectionText::Prose { text, .. } => Some(text.to_string()),
            SectionText::Diff(file) => {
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

/// Replaces what could break or reorder the screen, and cuts what is very long.
fn clean(text: &str) -> String {
    text.chars().take(TITLE_LIMIT).map(safe).collect()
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

fn diff_of(lines: Vec<Line>) -> DiffText {
    DiffText::new(&FileDiff {
        path: String::new(),
        old_path: None,
        status: FileStatus::Modified,
        added: 0,
        removed: 0,
        lines: Some(lines),
        url: String::new(),
    })
}

fn empty_text() -> DiffText {
    diff_of(Vec::new())
}

/// A pull request or comment body as lines that wrap like code.
fn prose(text: &str) -> DiffText {
    let lines = text.lines().map(|line| Line {
        kind: LineKind::Context,
        old: None,
        new: None,
        text: line.chars().take(LINE_LIMIT).map(safe).collect(),
        full: None,
    });
    diff_of(lines.collect())
}

/// One section of a card, at its place.
#[derive(Debug)]
pub struct Slot {
    pub key: Key,
    pub folded: bool,
    pub source: Arc<Source>,
    /// `None` while folded or without lines.
    pub wrapped: Option<Arc<Wrapped>>,
    /// The room `wrapped` was cut for.
    columns: Columns,
    /// Content px above the section.
    pub top: f32,
    /// Height of its header: 0 on a pulled-out card, which has none.
    pub head: f32,
    /// Height under the header.
    pub body: f32,
}

impl Slot {
    fn bottom(&self) -> f32 {
        self.top + self.head + self.body
    }

    /// Where the header is drawn, from the top of the body: it stays at the top while its
    /// section scrolls, until the next one pushes it out.
    pub fn header_y(&self, scroll: f32) -> f32 {
        (self.top - scroll).max(0.0).min(self.bottom() - self.head - scroll)
    }
}

/// Shaped paragraphs keyed by what they say, so that no file can show another's text. Stands in
/// until the map's shared cache takes over.
#[derive(Default)]
struct TextCache {
    young: HashMap<(Box<str>, Font, u32), Paragraph>,
    old: HashMap<(Box<str>, Font, u32), Paragraph>,
}

pub type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;

impl std::fmt::Debug for TextCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TextCache({} texts)", self.young.len() + self.old.len())
    }
}

/// The layout of one card.
#[derive(Debug, Default)]
pub struct CardBody {
    pub slots: Vec<Slot>,
    pub text_px: f32,
    /// Width of the body.
    pub width: f32,
    /// Height of all the sections.
    pub height: f32,
    /// Shown at the bottom of the card while its frame or divider is dragged.
    pub label: Option<String>,
    /// The section last brought to the top.
    current: Option<Key>,
    texts: RefCell<TextCache>,
}

impl CardBody {
    pub fn row_height(&self) -> f32 {
        self.text_px * ROW
    }

    pub fn advance(&self) -> f32 {
        self.text_px * ADVANCE
    }

    /// The height of the body a card of `height` shows.
    pub fn view_height(height: f32) -> f32 {
        (height - HEAD - BOTTOM).max(0.0)
    }

    /// The slot whose header or lines are at the top at `scroll`.
    pub fn top_slot(&self, scroll: f32) -> Option<&Slot> {
        let after = self.slots.partition_point(|slot| slot.top <= scroll);
        self.slots.get(after.saturating_sub(1))
    }

    /// Whether any section shows lines that two columns apply to.
    pub fn has_columns(&self) -> bool {
        self.slots.iter().any(|slot| slot.wrapped.is_some() && !slot.source.is_prose())
    }

    pub fn slot(&self, key: &Key) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.key == *key)
    }

    /// How many rows of code a card of `height` shows at once.
    pub fn visible_lines(&self, height: f32) -> usize {
        let head = self.slots.first().map_or(0.0, |slot| slot.head);
        let room = (Self::view_height(height) - head).max(0.0);
        (room / self.row_height()).floor() as usize
    }

    /// Where the columns of a diff stand, from the left of the body: `(x, width)` of the left
    /// or only one, then of the right one.
    pub fn column_areas(&self, two: bool, split: f32) -> [(f32, f32); 2] {
        if !two {
            return [(0.0, self.width), (self.width, 0.0)];
        }
        let left = self.width * split / 100.0;
        [(0.0, left), (left, self.width - left)]
    }

    /// Where the code of a column starts, from the left of that column.
    pub fn code_x(&self, text: &DiffText, two: bool, prose: bool) -> f32 {
        if prose {
            return PAD;
        }
        let numbers = text.number_chars() as f32 * self.advance() + GAP;
        let columns = if two { 1.0 } else { 2.0 };
        PAD + columns * numbers + self.advance() + GAP
    }

    /// The paragraph that says `content`, shaped once.
    pub fn with_paragraph<R>(
        &self,
        content: &str,
        font: Font,
        px: f32,
        draw: impl FnOnce(&Paragraph) -> R,
    ) -> R {
        let key = (Box::from(content), font, px.to_bits());
        let mut texts = self.texts.borrow_mut();
        let TextCache { young, old } = &mut *texts;
        if young.len() >= CACHE_HALF && !young.contains_key(&key) {
            *old = std::mem::take(young);
        }
        let paragraph = young.entry(key).or_insert_with_key(|key| {
            old.remove(key).unwrap_or_else(|| shape(content, font, px))
        });
        draw(paragraph)
    }

    /// How many texts have been shaped and are still held.
    #[cfg(test)]
    pub fn shaped(&self) -> usize {
        let texts = self.texts.borrow();
        texts.young.len() + texts.old.len()
    }

    #[cfg(test)]
    pub fn current(&self) -> Option<&Key> {
        self.current.as_ref()
    }

    fn wrapped_for(&self, key: &Key, source: &Arc<Source>, columns: Columns) -> Arc<Wrapped> {
        let kept = self.slot(key).filter(|slot| Arc::ptr_eq(&slot.source, source));
        let kept = kept.filter(|slot| slot.columns == columns);
        kept.and_then(|slot| slot.wrapped.clone())
            .unwrap_or_else(|| Arc::new(Wrapped::new(&source.text, columns)))
    }

    /// The line at the top of the view: its section, the line, and how far into the line's row
    /// the top is, as a share of the row. Without a line, the px into the section.
    fn anchor(&self, scroll: f32) -> Option<(Key, Option<usize>, f32)> {
        let slot = self.top_slot(scroll)?;
        let into = scroll - slot.top;
        // A hair more, so that rounding cannot leave the row above at the top.
        let at = into / self.row_height() + 1e-3;
        let row = slot.wrapped.as_ref().and_then(|wrapped| {
            let row = wrapped.rows().get(wrapped.visible(at, at + 1.0).start)?;
            let line = row.left.or(row.right)?;
            (into >= 0.0).then(|| (line, ((at - 1e-3 - row.top as f32) / row.height as f32).max(0.0)))
        });
        Some(match row {
            Some((line, share)) => (slot.key.clone(), Some(line), share),
            None => (slot.key.clone(), None, into),
        })
    }

    /// The scroll that puts the same line at the top again.
    fn scroll_to(&self, (key, line, offset): &(Key, Option<usize>, f32)) -> Option<f32> {
        let slot = self.slot(key)?;
        let into = match (line, &slot.wrapped) {
            (Some(line), Some(wrapped)) => {
                let row = wrapped.rows().get(wrapped.row_of_line(*line))?;
                (row.top as f32 + offset * row.height as f32) * self.row_height()
            }
            // Folded, or no lines any more: the top of the section.
            (Some(_), None) => 0.0,
            (None, _) => *offset,
        };
        Some(slot.top + into)
    }
}

fn shape(content: &str, font: Font, px: f32) -> Paragraph {
    Paragraph::with_text(text::Text {
        content,
        bounds: Size::INFINITE,
        size: Pixels(px),
        line_height: text::LineHeight::default(),
        font,
        align_x: text::Alignment::Left,
        align_y: alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    })
}

/// The layouts of the cards, and the texts they show.
#[derive(Debug, Default)]
pub struct CardBodies {
    sources: HashMap<Key, Arc<Source>>,
    cards: HashMap<CardId, CardBody>,
}

impl CardBodies {
    pub fn get(&self, id: CardId) -> Option<&CardBody> {
        self.cards.get(&id)
    }

    pub fn get_mut(&mut self, id: CardId) -> Option<&mut CardBody> {
        self.cards.get_mut(&id)
    }

    /// Takes what `details` says about every chosen key and lays the cards out again. To be
    /// called after anything that changes the choice, a card or what is known about an item.
    pub fn sync(&mut self, cards: &mut Cards, details: &dyn Fn(&Key) -> SectionText) {
        for key in cards.chosen() {
            let raw = details(key);
            if !self.sources.get(key).is_some_and(|source| source.raw.same(&raw)) {
                self.sources.insert(key.clone(), Arc::new(Source::new(key, raw)));
            }
        }
        // Sets, as a commit can put thousands of files on a card.
        let chosen: HashSet<&Key> = cards.chosen().collect();
        self.sources.retain(|key, _| chosen.contains(key));
        self.reflow(cards);
    }

    /// Lays the cards out again with the texts already known. The line at the top of each card
    /// stays there, and a section that is new on a card scrolls into view.
    pub fn reflow(&mut self, cards: &mut Cards) {
        let text_px = cards.text_px();
        let ids: Vec<CardId> = cards.all().map(|card| card.id).collect();
        self.cards.retain(|id, _| ids.contains(id));
        for id in ids {
            let old = self.cards.remove(&id);
            let Some(card) = cards.get(id) else { continue };
            let anchor = old
                .as_ref()
                .filter(|_| card.scroll > 0.0)
                .and_then(|old| old.anchor(card.scroll));
            let added = old.as_ref().and_then(|old| {
                let before: HashSet<&Key> = old.slots.iter().map(|slot| &slot.key).collect();
                let new = card.sections.iter().rev().find(|new| !before.contains(&new.key));
                new.map(|section| section.key.clone())
            });
            let body = self.lay_out(card, old.unwrap_or_default(), text_px);
            cards.set_content_height(id, HEAD + body.height + BOTTOM);
            let Some(card) = cards.get_mut(id) else { continue };
            let end = (body.height - CardBody::view_height(card.target().height)).max(0.0);
            let wanted = added
                .and_then(|key| body.slot(&key).map(|slot| slot.top))
                .or_else(|| anchor.and_then(|anchor| body.scroll_to(&anchor)));
            card.scroll = wanted.unwrap_or(card.scroll).min(end).max(0.0);
            self.cards.insert(id, body);
        }
    }

    fn lay_out(&mut self, card: &Card, old: CardBody, text_px: f32) -> CardBody {
        let mut body = CardBody {
            slots: Vec::with_capacity(card.sections.len()),
            text_px,
            width: (card.target().width - 2.0 * RIM).max(0.0),
            height: 0.0,
            label: None,
            current: None,
            texts: RefCell::default(),
        };
        let head = if card.shared { SEC } else { 0.0 };
        for section in &card.sections {
            let source = self.sources.entry(section.key.clone()).or_insert_with(|| {
                Arc::new(Source::new(&section.key, SectionText::Loading))
            });
            let source = Arc::clone(source);
            let folded = section.folded && card.shared;
            let mut columns = Columns { two: false, left: 0.0, right: 0.0 };
            let wrapped = (!folded && !source.text.lines().is_empty()).then(|| {
                let prose = source.is_prose();
                // A pull request or comment is one column whatever the card shows.
                let two = card.two && !prose;
                let code_x = body.code_x(&source.text, two, prose);
                // In whole characters, so that a dragged edge wraps again only when one fits
                // more or less.
                let room = |width: f32| ((width - code_x - PAD) / body.advance()).floor().max(0.0);
                let [(_, left), (_, right)] = body.column_areas(two, card.split);
                columns = Columns { two, left: room(left), right: room(right) };
                old.wrapped_for(&section.key, &source, columns)
            });
            let tall = match &wrapped {
                _ if folded => 0.0,
                Some(wrapped) => wrapped.height() as f32 * body.row_height(),
                None if source.note().is_some() => 2.0 * NOTE_ROW,
                None => 0.0,
            };
            body.slots.push(Slot {
                key: section.key.clone(),
                folded,
                source,
                wrapped,
                columns,
                top: body.height,
                head,
                body: tall,
            });
            body.height += head + tall;
        }
        body.current = old.current;
        body.texts = old.texts;
        body
    }

    /// Scrolls a card by `by` px; `true` if it moved.
    pub fn scroll_by(&mut self, cards: &mut Cards, id: CardId, by: f32) -> bool {
        let (Some(body), Some(card)) = (self.cards.get_mut(&id), cards.get_mut(id)) else {
            return false;
        };
        if !by.is_finite() {
            return false;
        }
        let end = (body.height - CardBody::view_height(card.target().height)).max(0.0);
        let scroll = (card.scroll + by).min(end).max(0.0);
        if scroll == card.scroll {
            return false;
        }
        card.scroll = scroll;
        let top = body.top_slot(scroll).map(|slot| slot.key.clone());
        if card.shared && top != body.current {
            body.current = top;
            if let Some(key) = &body.current {
                cards.set_current(key);
            }
        }
        true
    }

    /// Scrolls the card that holds `key` to its section, unfolding it: for `Cards::step` with
    /// several files, and a file picked in the sidebar.
    pub fn show(&mut self, cards: &mut Cards, key: &Key) {
        let Some(id) = cards.holds(key) else { return };
        if let Some(card) = cards.get_mut(id) {
            card.sections.iter_mut().filter(|s| s.key == *key).for_each(|s| s.folded = false);
        }
        self.reflow(cards);
        let Some(body) = self.cards.get_mut(&id) else { return };
        let Some(top) = body.slot(key).map(|slot| slot.top) else { return };
        let Some(card) = cards.get_mut(id) else { return };
        let end = (body.height - CardBody::view_height(card.target().height)).max(0.0);
        card.scroll = top.min(end).max(0.0);
        if card.shared {
            body.current = Some(key.clone());
            cards.set_current(key);
        }
    }

    /// What the copy button of `key` puts on the clipboard.
    pub fn copy_text(&self, key: &Key) -> Option<String> {
        self.sources.get(key)?.copy()
    }

    /// The page of `key` on GitHub; still to be checked before it is opened.
    pub fn url(&self, key: &Key) -> Option<&str> {
        self.sources.get(key)?.url()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use git_canvas_core::browse::patch::parse_patch;
    use git_canvas_core::browse::{RepoId, Sha};
    use iced::{Point, Size};

    use super::*;

    pub const VIEW: Size = Size { width: 1600.0, height: 900.0 };

    pub fn key(n: usize) -> Key {
        let repo = RepoId::parse("a/b").expect("valid repo");
        let sha = Sha::parse(&"1".repeat(40)).expect("valid sha");
        Key::File(repo, sha, format!("src/f{n}.rs").into())
    }

    pub fn file(n: usize, patch: &str) -> Arc<FileDiff> {
        let lines = parse_patch(patch);
        let count = |kind| lines.iter().filter(|line| line.kind == kind).count() as u32;
        Arc::new(FileDiff {
            path: format!("src/f{n}.rs"),
            old_path: None,
            status: FileStatus::Modified,
            added: count(LineKind::Add),
            removed: count(LineKind::Remove),
            lines: Some(lines),
            url: format!("https://github.com/a/b/blob/main/src/f{n}.rs"),
        })
    }

    /// A patch of `lines` context lines, each naming `tag` and its number.
    pub fn numbered(tag: &str, lines: usize) -> String {
        let mut patch = format!("@@ -1,{lines} +1,{lines} @@\n");
        for n in 0..lines {
            patch.push_str(&format!(" {tag} line {n} of the file with enough words to wrap\n"));
        }
        patch
    }

    pub fn details_of(files: Vec<Arc<FileDiff>>) -> impl Fn(&Key) -> SectionText {
        move |wanted| {
            let found = files.iter().enumerate().find(|(n, _)| key(*n) == *wanted);
            found.map_or(SectionText::Loading, |(_, file)| SectionText::Diff(Arc::clone(file)))
        }
    }

    /// `files` chosen on the shared card, which stands at (650, 0), laid out and at rest.
    pub fn open(files: Vec<Arc<FileDiff>>) -> (Cards, CardBodies) {
        let mut cards = Cards::new();
        for n in 0..files.len() {
            cards.toggle(key(n));
        }
        cards.place(610.0, 0.0, VIEW);
        let mut bodies = CardBodies::default();
        bodies.sync(&mut cards, &details_of(files));
        cards.snap();
        (cards, bodies)
    }

    pub fn shared(cards: &Cards) -> &Card {
        cards.all().find(|card| card.shared).expect("a shared card")
    }

    /// The text of the line at the top of the shared card.
    fn top_line(cards: &Cards, bodies: &CardBodies) -> String {
        let card = shared(cards);
        let body = bodies.get(card.id).expect("body");
        let (key, line, _) = body.anchor(card.scroll).expect("a section");
        let slot = body.slot(&key).expect("slot");
        slot.source.text.lines()[line.expect("a line")].text.clone()
    }

    fn two_files() -> (Cards, CardBodies) {
        open(vec![file(0, &numbered("alpha", 40)), file(1, &numbered("beta", 40))])
    }

    fn scroll_to_line(cards: &mut Cards, bodies: &mut CardBodies, slot: usize, line: usize) {
        let id = shared(cards).id;
        let body = bodies.get(id).expect("body");
        let slot = &body.slots[slot];
        let wrapped = slot.wrapped.as_ref().expect("lines");
        let row = wrapped.rows()[wrapped.row_of_line(line)];
        let to = slot.top + row.top as f32 * body.row_height();
        let by = to - shared(cards).scroll;
        bodies.scroll_by(cards, id, by);
    }

    #[test]
    fn sections_stand_one_under_another_and_fold_to_their_header() {
        let (mut cards, mut bodies) = two_files();
        let id = shared(&cards).id;
        let body = bodies.get(id).expect("body");
        assert_eq!(body.slots[0].top, 0.0);
        assert_eq!(body.slots[1].top, SEC + body.slots[0].body);
        assert_eq!(body.height, 2.0 * SEC + body.slots[0].body + body.slots[1].body);
        cards.get_mut(id).expect("card").sections[0].folded = true;
        bodies.reflow(&mut cards);
        let body = bodies.get(id).expect("body");
        assert_eq!(body.slots[1].top, SEC);
    }

    #[test]
    fn section_headers_stick_until_the_next_one_pushes_them_out() {
        let (cards, bodies) = two_files();
        let body = bodies.get(shared(&cards).id).expect("body");
        let [first, second] = [&body.slots[0], &body.slots[1]];
        assert_eq!(first.header_y(0.0), 0.0);
        assert_eq!(first.header_y(100.0), 0.0, "stuck at the top");
        assert_eq!(second.header_y(100.0), second.top - 100.0, "still below");
        assert_eq!(first.header_y(second.top - 10.0), -(SEC - 10.0), "pushed out");
        assert_eq!(second.header_y(second.top + 50.0), 0.0);
    }

    #[test]
    fn the_top_line_stays_when_width_columns_divider_and_text_change() {
        let (mut cards, mut bodies) = two_files();
        let id = shared(&cards).id;
        scroll_to_line(&mut cards, &mut bodies, 1, 10);
        let top = top_line(&cards, &bodies);
        assert!(top.starts_with("beta line 9 "), "{top}");
        type Change = fn(&mut Cards, CardId);
        let changes: [Change; 6] = [
            |cards, id| {
                let to = Point::new(650.0 + 800.0, 0.0);
                let map = iced::Rectangle::new(Point::ORIGIN, Size::new(9000.0, 9000.0));
                cards.drag_edge(id, super::super::cards::Edge::Right, to, map);
            },
            |cards, id| cards.get_mut(id).expect("card").two = true,
            |cards, id| cards.get_mut(id).expect("card").split = 25.0,
            |cards, _| {
                cards.larger();
            },
            |cards, _| {
                cards.smaller();
                cards.smaller();
            },
            |cards, id| cards.get_mut(id).expect("card").two = false,
        ];
        for (step, change) in changes.iter().enumerate() {
            let before = bodies.get(id).expect("body").height;
            change(&mut cards, id);
            bodies.reflow(&mut cards);
            assert_eq!(top_line(&cards, &bodies), top, "change {step}");
            assert_ne!(bodies.get(id).expect("body").height, before, "change {step} rewrapped");
        }
    }

    #[test]
    fn a_new_section_scrolls_into_view() {
        let files =
            vec![file(0, &numbered("alpha", 40)), file(1, &numbered("beta", 40))];
        let details = details_of(files.clone());
        let (mut cards, mut bodies) = open(files[..1].to_vec());
        let id = shared(&cards).id;
        cards.toggle(key(1));
        bodies.sync(&mut cards, &details);
        let body = bodies.get(id).expect("body");
        assert_eq!(shared(&cards).scroll, body.slots[1].top);
    }

    #[test]
    fn scrolling_another_section_to_the_top_makes_it_the_current_one() {
        let (mut cards, mut bodies) = two_files();
        let id = shared(&cards).id;
        assert!(bodies.scroll_by(&mut cards, id, 1.0));
        assert_eq!(bodies.get(id).expect("body").current(), Some(&key(0)));
        scroll_to_line(&mut cards, &mut bodies, 1, 3);
        assert_eq!(bodies.get(id).expect("body").current(), Some(&key(1)));
        // The arrows count from the section at the top: the next of the second is the first.
        assert_eq!(cards.clone().step(&[], 1), Some(key(0)));
        bodies.show(&mut cards, &key(0));
        assert_eq!(shared(&cards).scroll, 0.0);
        assert_eq!(bodies.get(id).expect("body").current(), Some(&key(0)));
    }

    #[test]
    fn scroll_stops_at_both_ends() {
        let (mut cards, mut bodies) = two_files();
        let id = shared(&cards).id;
        assert!(!bodies.scroll_by(&mut cards, id, -50.0));
        assert!(!bodies.scroll_by(&mut cards, id, f32::NAN));
        assert!(bodies.scroll_by(&mut cards, id, 1e9));
        let body = bodies.get(id).expect("body");
        let view = CardBody::view_height(shared(&cards).target().height);
        assert_eq!(shared(&cards).scroll, body.height - view);
    }

    #[test]
    fn two_files_never_show_each_others_text() {
        let (mut cards, mut bodies) = two_files();
        let texts = |bodies: &CardBodies, cards: &Cards| -> Vec<Vec<String>> {
            let body = bodies.get(shared(cards).id).expect("body");
            body.slots
                .iter()
                .map(|slot| slot.source.text.lines().iter().map(|l| l.text.clone()).collect())
                .collect()
        };
        for (slot, tag) in texts(&bodies, &cards).iter().zip(["alpha", "beta"]) {
            assert!(slot[1..].iter().all(|line| line.starts_with(tag)), "{tag}");
        }
        // A newer reply for the same key replaces the old text.
        bodies.sync(
            &mut cards,
            &details_of(vec![file(0, &numbered("gamma", 4)), file(1, &numbered("beta", 40))]),
        );
        let now = texts(&bodies, &cards);
        assert!(now[0][1].starts_with("gamma"));
        assert!(now[1][1].starts_with("beta"));
    }

    #[test]
    fn a_file_without_a_patch_says_so_and_keeps_its_link() {
        let mut cards = Cards::new();
        cards.toggle(key(0));
        let url = "https://github.com/a/b/blob/main/logo.png".to_string();
        let mut bodies = CardBodies::default();
        bodies.sync(&mut cards, &|_| SectionText::NoPatch { url: url.clone() });
        let body = bodies.get(shared(&cards).id).expect("body");
        let note = body.slots[0].source.note();
        assert_eq!(note, Some("GitHub không gửi nội dung thay đổi cho file này"));
        assert_eq!(body.slots[0].body, 2.0 * NOTE_ROW);
        assert_eq!(bodies.url(&key(0)), Some(url.as_str()));
        assert_eq!(bodies.copy_text(&key(0)), None);
    }

    #[test]
    fn copy_gives_the_whole_patch_with_uncut_lines() {
        let long = "x".repeat(5000);
        let patch = format!("@@ -1,2 +1,2 @@ fn a\n \tkept\n-old\n+{long}\n\\ No newline at end of file");
        let (_, bodies) = open(vec![file(0, &patch)]);
        assert_eq!(bodies.copy_text(&key(0)), Some(format!("{patch}\n")));
    }

    #[test]
    fn titles_and_prose_cannot_reorder_the_screen() {
        let mut cards = Cards::new();
        cards.toggle(key(0));
        let mut bodies = CardBodies::default();
        bodies.sync(&mut cards, &|_| SectionText::Prose {
            title: "a\u{202e}b\nc".into(),
            text: "one\u{2066}\u{7}\ttwo 👨\u{200d}👩\r\nthree".into(),
            url: String::new(),
        });
        let body = bodies.get(shared(&cards).id).expect("body");
        let source = &body.slots[0].source;
        assert_eq!(source.title, "a\u{fffd}b c");
        let lines: Vec<&str> = source.text.lines().iter().map(|l| l.text.as_str()).collect();
        assert_eq!(lines, ["one\u{fffd}\u{fffd} two 👨\u{200d}👩", "three"]);
    }

    #[test]
    fn bodies_of_closed_cards_and_dropped_files_go() {
        let (mut cards, mut bodies) = two_files();
        let id = shared(&cards).id;
        cards.close(id);
        bodies.sync(&mut cards, &|_| SectionText::Loading);
        assert!(bodies.get(id).is_none());
        assert_eq!(bodies.url(&key(0)), None);
    }
}
