//! What is on the cards: their sections, where each one starts, and the wrapped text.
//!
//! All lengths are world px. The layout is worked out from the frame a card is heading for, so a
//! frame that is still moving does not wrap its text again on every step. While an edge or the
//! divider is held, only the lines the frame shows are wrapped, from the line that was at the top.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::Font;

use super::cards::{Card, CardId, Cards};
use super::diff_text::{Columns, DiffText, Wrapped};
use super::key::Key;

pub use super::card_source::{SectionText, Source};
use super::card_text::TextCache;
pub use super::card_text::Paragraph;

/// Height of the card header.
pub const HEAD: f32 = 38.0;
/// Height of a section header.
pub const SEC: f32 = 29.0;
/// What stands before the old path of a renamed file.
const RENAMED: &str = "Đổi tên từ ";
/// Height of a line that says where a file is, or was.
pub const INFO: f32 = 18.0;
/// Space under the body.
pub const BOTTOM: f32 = 6.0;
/// The rim of the card, which the body stands inside.
pub const RIM: f32 = 1.0;
/// Space left and right of a column.
pub const PAD: f32 = 8.0;
/// Room kept at the right of the body for the scrollbar.
pub const BAR_ROOM: f32 = 6.0;
/// Space between a line number, the sign and the code.
pub const GAP: f32 = 6.0;
/// Row height per text size.
const ROW: f32 = 1.55;
/// Advance of one mono character per text size.
pub const ADVANCE: f32 = 0.6;
/// Height of each of the two rows that stand in for a missing patch.
pub const NOTE_ROW: f32 = 20.0;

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
    /// The lines under the header that say where the file is, or was: words that stay, and a
    /// path that is cut at its start.
    pub info: Vec<(&'static str, String)>,
    /// Content px above the section.
    pub top: f32,
    /// Height of what stays at the top: the section header and the info lines. A pulled-out card
    /// has no section header.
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

/// What is shown while an edge or the divider is held: the sections from the one at the top,
/// with no more lines than the frame needs.
#[derive(Debug)]
struct Live {
    slots: Vec<Slot>,
    scroll: f32,
}

/// The line at the top of a view: its section, the line, and how far into the line's row the top
/// is. Up to 1 that is a share of the row; past the last row of a section, where only the header
/// is left to scroll, what is over 1 counts text rows, which do not stretch with the row.
/// Without a line, the px into the section.
type Anchor = (Key, Option<usize>, f32);

/// The text rows from the top of a row of `height` text rows that `offset` of an anchor means.
fn rows_down(height: usize, offset: f32) -> f32 {
    let height = height as f32;
    offset.min(1.0) * height + (offset - 1.0).max(0.0)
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
    /// The section last brought to the top.
    current: Option<Key>,
    /// A new section that is still loading, to be brought to the top again when it has its text.
    pending: Option<Key>,
    texts: TextCache,
    live: Option<Live>,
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

    /// The sections to draw and hit, and how far they are scrolled, on a card scrolled to
    /// `scroll`.
    pub fn shown(&self, scroll: f32) -> (&[Slot], f32) {
        match &self.live {
            Some(live) => (&live.slots, live.scroll),
            None => (&self.slots, scroll),
        }
    }

    /// The slot whose header or lines are at the top at `scroll`.
    pub fn top_slot(&self, scroll: f32) -> Option<&Slot> {
        let after = self.slots.partition_point(|slot| slot.top <= scroll);
        self.slots.get(after.saturating_sub(1))
    }

    /// Whether lines that two columns apply to are in a body of `height` scrolled to `scroll`.
    pub fn shows_columns(&self, scroll: f32, height: f32) -> bool {
        let (slots, scroll) = self.shown(scroll);
        slots.iter().any(|slot| {
            let from = slot.top + slot.head - scroll;
            let seen = from < Self::view_height(height) && from + slot.body > slot.head;
            seen && slot.wrapped.is_some() && !slot.source.is_prose()
        })
    }

    pub fn slot(&self, key: &Key) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.key == *key)
    }

    /// How many rows of code a card of `height` shows at once.
    pub fn visible_lines(&self, height: f32) -> usize {
        self.lines_at(height, 0.0)
    }

    /// The same for a card scrolled to `scroll`: the rows that are there, under the headers
    /// that take room.
    pub(super) fn lines_at(&self, height: f32, scroll: f32) -> usize {
        let view = Self::view_height(height);
        let (slots, scroll) = self.shown(scroll);
        let rows = |slot: &Slot| {
            if slot.wrapped.is_none() {
                return 0;
            }
            // What stays at the top covers the lines that scroll under it.
            let from = (slot.top + slot.head - scroll).max(slot.head);
            let to = (slot.bottom() - scroll).min(view);
            ((to - from).max(0.0) / self.row_height() + 1e-3).floor() as usize
        };
        slots.iter().map(rows).sum()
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

    /// The room for the lines of `source` on `card`, in whole characters, so that a dragged edge
    /// wraps again only when one fits more or less.
    fn columns_for(&self, card: &Card, source: &Source) -> Columns {
        let prose = source.is_prose();
        // A pull request or comment is one column whatever the card shows.
        let two = card.two && !prose;
        let code_x = self.code_x(&source.text, two, prose);
        let room = |width: f32, bar: f32| {
            ((width - code_x - PAD - bar) / self.advance()).floor().max(0.0)
        };
        let [(_, left), (_, right)] = self.column_areas(two, card.split);
        let left = room(left, if two { 0.0 } else { BAR_ROOM });
        Columns { two, left, right: room(right, BAR_ROOM) }
    }

    /// The paragraph that says `content`, shaped once.
    pub fn with_paragraph<R>(
        &self,
        content: &str,
        font: Font,
        px: f32,
        draw: impl FnOnce(&Paragraph) -> R,
    ) -> R {
        self.texts.with(content, font, px, draw)
    }

    /// How many texts have been shaped and are still held.
    #[cfg(test)]
    pub fn shaped(&self) -> usize {
        self.texts.len()
    }

    #[cfg(test)]
    pub fn current(&self) -> Option<&Key> {
        self.current.as_ref()
    }

    fn anchor(&self, scroll: f32) -> Option<Anchor> {
        let slot = self.top_slot(scroll)?;
        let into = scroll - slot.top;
        // A hair more, so that rounding cannot leave the row above at the top.
        let at = into / self.row_height() + 1e-3;
        let row = slot.wrapped.as_ref().and_then(|wrapped| {
            // Under the last row, while the section is pushed out, it is still the last.
            let found = wrapped.rows().get(wrapped.visible(at, at + 1.0).start);
            let row = found.or_else(|| wrapped.rows().last())?;
            let line = row.left.or(row.right)?;
            let down = (at - 1e-3 - row.top as f32).max(0.0);
            let height = row.height as f32;
            let offset = (down / height).min(1.0) + (down - height).max(0.0);
            (into >= 0.0).then_some((line, offset))
        });
        Some(match row {
            Some((line, share)) => (slot.key.clone(), Some(line), share),
            None => (slot.key.clone(), None, into),
        })
    }

    /// The scroll that puts the same line at the top again.
    fn scroll_to(&self, (key, line, offset): &Anchor) -> Option<f32> {
        let slot = self.slot(key)?;
        let into = match (line, &slot.wrapped) {
            (Some(line), Some(wrapped)) => {
                let row = wrapped.rows().get(wrapped.row_of_line(*line))?;
                (row.top as f32 + rows_down(row.height, *offset)) * self.row_height()
            }
            // Folded, or no lines any more: the top of the section.
            (Some(_), None) => 0.0,
            (None, _) => *offset,
        };
        Some(slot.top + into)
    }

    /// Whether the layout is still of what `card` holds, so that it can stand while the frame is
    /// dragged.
    fn still_of(&self, card: &Card, sources: &HashMap<Key, Arc<Source>>, text_px: f32) -> bool {
        self.text_px == text_px
            && self.slots.len() == card.sections.len()
            && self.slots.iter().zip(&card.sections).all(|(slot, section)| {
                let same_text =
                    sources.get(&section.key).is_some_and(|now| Arc::ptr_eq(now, &slot.source));
                let folded = section.folded && card.shared;
                slot.key == section.key && slot.folded == folded && same_text
            })
    }

    /// Wraps what `card` shows from `anchor` down, and adds the rows it made to `wrapped_rows`.
    fn live_layout(&self, card: &Card, anchor: Option<&Anchor>, wrapped_rows: &mut usize) -> Live {
        let at = anchor.and_then(|(key, ..)| self.slots.iter().position(|slot| slot.key == *key));
        let view = CardBody::view_height(card.target().height);
        let row = self.row_height();
        let mut slots: Vec<Slot> = Vec::new();
        let (mut y, mut scroll) = (0.0, 0.0);
        for (index, old) in self.slots.iter().skip(at.unwrap_or(0)).enumerate() {
            let (line, offset) = match anchor.filter(|_| index == 0 && at.is_some()) {
                Some((_, line, offset)) => (*line, *offset),
                None => (None, 0.0),
            };
            let columns = self.columns_for(card, &old.source);
            let wrapped = old.wrapped.is_some().then(|| {
                let text = &old.source.text;
                let need = ((view - y + scroll).max(0.0) / row).ceil() + 2.0;
                let from = line.unwrap_or(0);
                let mut window = Wrapped::window(text, columns, from, need);
                // The part of the first line above the top is wrapped on top of what shows.
                let above = window.rows().first().map_or(0.0, |first| {
                    line.map_or(0.0, |_| rows_down(first.height, offset))
                });
                if above > 0.0 && (window.height() as f32) < above + need {
                    window = Wrapped::window(text, columns, from, above + need);
                }
                *wrapped_rows += window.rows().len();
                Arc::new(window)
            });
            if index == 0 {
                scroll = match (line, &wrapped) {
                    (Some(_), Some(wrapped)) => {
                        let first = wrapped.rows().first().map_or(0, |first| first.height);
                        rows_down(first, offset) * row
                    }
                    (Some(_), None) => 0.0,
                    (None, _) => offset,
                };
            }
            let body = match &wrapped {
                Some(wrapped) => wrapped.height() as f32 * row,
                None => old.body,
            };
            slots.push(Slot {
                key: old.key.clone(),
                folded: old.folded,
                source: Arc::clone(&old.source),
                wrapped,
                columns,
                info: old.info.clone(),
                top: y,
                head: old.head,
                body,
            });
            y += old.head + body;
            if y - scroll >= view {
                break;
            }
        }
        // The content ends inside the frame, so the lines above the anchor have to fill it.
        if y - scroll < view - 0.5 {
            return self.live_tail(card, wrapped_rows);
        }
        Live { slots, scroll }
    }

    /// The layout of a frame that stands at the end of the content, wrapped from the end up
    /// until it is full or the content starts.
    fn live_tail(&self, card: &Card, wrapped_rows: &mut usize) -> Live {
        let view = CardBody::view_height(card.target().height);
        let row = self.row_height();
        let mut slots: Vec<Slot> = Vec::new();
        let mut total = 0.0;
        for old in self.slots.iter().rev() {
            let columns = self.columns_for(card, &old.source);
            let wrapped = old.wrapped.is_some().then(|| {
                let need = ((view - total).max(0.0) / row).ceil() + 2.0;
                let tail = Wrapped::tail(&old.source.text, columns, need);
                *wrapped_rows += tail.rows().len();
                Arc::new(tail)
            });
            let body = match &wrapped {
                Some(wrapped) => wrapped.height() as f32 * row,
                None => old.body,
            };
            total += old.head + body;
            slots.push(Slot {
                key: old.key.clone(),
                folded: old.folded,
                source: Arc::clone(&old.source),
                wrapped,
                columns,
                info: old.info.clone(),
                top: 0.0,
                head: old.head,
                body,
            });
            if total >= view {
                break;
            }
        }
        slots.reverse();
        let mut top = 0.0;
        for slot in &mut slots {
            slot.top = top;
            top += slot.head + slot.body;
        }
        Live { slots, scroll: (total - view).max(0.0) }
    }
}

/// The layouts of the cards, and the texts they show.
#[derive(Debug, Default)]
pub struct CardBodies {
    sources: HashMap<Key, Arc<Source>>,
    cards: HashMap<CardId, CardBody>,
    /// The card whose edge or divider is held, and the line that was at its top then.
    held: Option<(CardId, Option<Anchor>)>,
    /// Rows wrapped since the start, to show how much work a change costs.
    wrapped_rows: usize,
}

impl CardBodies {
    pub fn get(&self, id: CardId) -> Option<&CardBody> {
        self.cards.get(&id)
    }

    /// Takes what `details` says about every chosen key and lays the cards out again. To be
    /// called after anything that changes the choice, a card or what is known about an item.
    pub fn sync(&mut self, cards: &mut Cards, details: &dyn Fn(&Key) -> SectionText) {
        for key in cards.chosen() {
            let raw = details(key);
            if !self.sources.get(key).is_some_and(|source| source.made_from(&raw)) {
                self.sources.insert(key.clone(), Arc::new(Source::new(key, raw)));
            }
        }
        // Sets, as a commit can put thousands of files on a card.
        let chosen: HashSet<&Key> = cards.chosen().collect();
        self.sources.retain(|key, _| chosen.contains(key));
        self.reflow(cards);
    }

    /// From now until `release`, `id` wraps only what it shows.
    pub fn hold(&mut self, cards: &Cards, id: CardId) {
        let scroll = cards.get(id).map_or(0.0, |card| card.scroll);
        let anchor = self.cards.get(&id).filter(|_| scroll > 0.0).and_then(|b| b.anchor(scroll));
        self.held = Some((id, anchor));
    }

    /// Ends a hold: the whole text is wrapped again, with the line from the start of the hold at
    /// the top.
    pub fn release(&mut self, cards: &mut Cards) {
        let Some(held) = self.held.take() else { return };
        if let Some(body) = self.cards.get_mut(&held.0) {
            body.live = None;
        }
        self.lay_out_all(cards, Some(held));
    }

    /// Lays the cards out again with the texts already known. The line at the top of each card
    /// stays there, and a section that is new on a card scrolls into view.
    pub fn reflow(&mut self, cards: &mut Cards) {
        self.lay_out_all(cards, None);
    }

    fn lay_out_all(&mut self, cards: &mut Cards, released: Option<(CardId, Option<Anchor>)>) {
        let text_px = cards.text_px();
        let ids: Vec<CardId> = cards.all().map(|card| card.id).collect();
        self.cards.retain(|id, _| ids.contains(id));
        for id in ids {
            let old = self.cards.remove(&id);
            let Some(card) = cards.get(id) else { continue };
            let held = self.held.as_ref().filter(|(held, _)| *held == id);
            let old = match (old, held) {
                (Some(mut body), Some((_, anchor)))
                    if body.still_of(card, &self.sources, text_px) =>
                {
                    body.width = (card.target().width - 2.0 * RIM).max(0.0);
                    body.live =
                        Some(body.live_layout(card, anchor.as_ref(), &mut self.wrapped_rows));
                    self.cards.insert(id, body);
                    continue;
                }
                (old, _) => old,
            };
            let anchor = match &released {
                Some((released, anchor)) if *released == id => anchor.clone(),
                _ => old
                    .as_ref()
                    .filter(|_| card.scroll > 0.0)
                    .and_then(|old| old.anchor(card.scroll)),
            };
            let (added, changed) = old.as_ref().map_or((None, false), |old| {
                let before: HashSet<&Key> = old.slots.iter().map(|slot| &slot.key).collect();
                let new = card.sections.iter().rev().find(|new| !before.contains(&new.key));
                let added = new.map(|section| section.key.clone());
                let changed = added.is_some() || old.slots.len() != card.sections.len();
                (added, changed)
            });
            let pending = added
                .clone()
                .or_else(|| old.as_ref().and_then(|old| old.pending.clone()));
            let shared = card.shared;
            let mut body = self.lay_out(card, old.unwrap_or_default(), text_px);
            cards.set_content_height(id, HEAD + body.height + BOTTOM);
            let Some(card) = cards.get_mut(id) else { continue };
            let end = (body.height - CardBody::view_height(card.target().height)).max(0.0);
            let new_top = pending.as_ref().and_then(|key| body.slot(key)).map(|slot| slot.top);
            let wanted =
                new_top.or_else(|| anchor.and_then(|anchor| body.scroll_to(&anchor)));
            card.scroll = wanted.unwrap_or(card.scroll).min(end).max(0.0);
            body.pending = pending.filter(|key| {
                body.slot(key).is_some_and(|slot| slot.source.is_loading())
            });
            if shared && changed {
                let top = body.top_slot(card.scroll).map(|slot| slot.key.clone());
                body.current = added.or(top);
                if let Some(key) = &body.current {
                    cards.set_current(key);
                }
            }
            self.cards.insert(id, body);
        }
    }

    fn lay_out(&mut self, card: &Card, old: CardBody, text_px: f32) -> CardBody {
        let mut body = CardBody {
            slots: Vec::with_capacity(card.sections.len()),
            text_px,
            width: (card.target().width - 2.0 * RIM).max(0.0),
            ..CardBody::default()
        };
        // A set of the old sections, as there can be thousands.
        let kept: HashMap<&Key, &Slot> = old.slots.iter().map(|slot| (&slot.key, slot)).collect();
        for section in &card.sections {
            let source = self.sources.entry(section.key.clone()).or_insert_with(|| {
                Arc::new(Source::new(&section.key, SectionText::Loading))
            });
            let source = Arc::clone(source);
            let folded = section.folded && card.shared;
            let columns = body.columns_for(card, &source);
            let wrapped = (!folded && !source.text.lines().is_empty()).then(|| {
                let same = kept.get(&section.key).filter(|slot| {
                    Arc::ptr_eq(&slot.source, &source) && slot.columns == columns
                });
                same.and_then(|slot| slot.wrapped.clone()).unwrap_or_else(|| {
                    let wrapped = Wrapped::new(&source.text, columns);
                    self.wrapped_rows += wrapped.rows().len();
                    Arc::new(wrapped)
                })
            });
            let tall = match &wrapped {
                _ if folded => 0.0,
                Some(wrapped) => wrapped.height() as f32 * body.row_height(),
                None if source.note().is_some() => 2.0 * NOTE_ROW,
                None => 0.0,
            };
            let path = (!card.shared && matches!(section.key, Key::File(..)))
                .then(|| ("", source.title.clone()));
            let renamed = source.old_path.as_ref().map(|old| (RENAMED, old.clone()));
            let info: Vec<_> = path.into_iter().chain(renamed).collect();
            let header = if card.shared { SEC } else { 0.0 };
            let head = header + info.len() as f32 * INFO;
            body.slots.push(Slot {
                key: section.key.clone(),
                folded,
                source,
                wrapped,
                columns,
                info,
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
        body.pending = None;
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
        body.pending = None;
        if card.shared {
            body.current = Some(key.clone());
            cards.set_current(key);
        }
    }

    /// Whether the copy button of `key` has something to give.
    pub fn can_copy(&self, key: &Key) -> bool {
        self.sources.get(key).is_some_and(|source| source.can_copy())
    }

    /// What the copy button of `key` puts on the clipboard.
    pub fn copy_text(&self, key: &Key) -> Option<String> {
        self.sources.get(key)?.copy()
    }

    /// The page of `key` on GitHub; still to be checked before it is opened.
    pub fn url(&self, key: &Key) -> Option<&str> {
        self.sources.get(key)?.url()
    }

    /// Rows wrapped since the last call.
    #[cfg(test)]
    pub fn take_wrapped_rows(&mut self) -> usize {
        std::mem::take(&mut self.wrapped_rows)
    }
}

#[cfg(test)]
#[path = "card_body_tests.rs"]
pub(crate) mod tests;
