//! The words on a card and where they stand: for drawing the headers, and for operations, which
//! tell an audit or a screen reader. The lines of code are not told; the copy button has them all.

use std::borrow::Cow;

use git_canvas_core::{lang, tf};
use iced::{Color, Point, Rectangle, Size};

use super::super::card_body::{Slot, BOTTOM, GAP, HEAD, INFO, NOTE_ROW, PAD, RIM, SEC};
use super::super::card_zone::{
    buttons_show, header_buttons, section_buttons, summarised, Zone, LABEL_PX,
};
use super::super::cards::Card;
use super::{rectangle, CardBody, Look, View, BAR_STEP, SUMMARY_BARS, SUMMARY_PX, TITLE_PX};
use crate::theme::{explore, UI_FONT_MEDIUM, UI_FONT_SEMIBOLD};

/// `+12` or `−3` in a header.
pub(super) struct Count {
    pub words: String,
    pub color: Color,
    /// From its left, in world px from the card's corner.
    pub x: f32,
    width: f32,
}

/// What the header of a card or of a section says and where, in world px from the card's corner.
pub(super) struct Heading<'a> {
    /// The top of the words.
    pub y: f32,
    pub height: f32,
    pub buttons: Vec<(Zone, Rectangle)>,
    pub title: Cow<'a, str>,
    /// Where the title starts and ends; `None` when only a useless part of it would fit.
    pub span: Option<(f32, f32)>,
    pub counts: Vec<Count>,
    /// Where the buttons begin.
    pub right: f32,
}

impl<'a> View<'a> {
    /// The counts of added and removed lines, not placed yet. There is nothing to count without
    /// a patch, while loading, or on a pull request or comment.
    fn counts(&self, added: u64, removed: u64) -> Vec<Count> {
        if added + removed == 0 {
            return Vec::new();
        }
        let both =
            [(format!("+{added}"), explore::ADDED), (format!("−{removed}"), explore::REMOVED)];
        both.into_iter()
            .map(|(words, color)| {
                let width = self.measure(&words, UI_FONT_MEDIUM, LABEL_PX);
                Count { words, color, x: 0.0, width }
            })
            .collect()
    }

    /// The header of the card: the counts follow the title.
    pub(super) fn card_heading(&self) -> Heading<'a> {
        let width = self.card.rect().width;
        let buttons = if buttons_show(self.scale) { header_buttons(self.card) } else { Vec::new() };
        let right = buttons.first().map_or(width - PAD, |(_, rect)| rect.x - GAP);
        let y = (HEAD - TITLE_PX * 1.3) / 2.0;
        let slots = &self.body.slots;
        let Some(first) = slots.first() else {
            let (title, counts) = (Cow::Borrowed(""), Vec::new());
            return Heading { y, height: HEAD, buttons, title, span: None, counts, right };
        };
        let title = if self.card.sections.len() > 1 {
            Cow::Owned(tf!("{} file", self.card.sections.len(); "{}", lang::plural(self.card.sections.len(), "file")))
        } else if first.source.is_prose() {
            Cow::Borrowed(first.source.title.as_str())
        } else {
            let path = first.source.title.as_str();
            Cow::Borrowed(path.rsplit('/').next().unwrap_or(path))
        };
        let sum = |count: fn(&Slot) -> u32| -> u64 {
            slots.iter().map(|slot| u64::from(count(slot))).sum()
        };
        let mut counts =
            self.counts(sum(|slot| slot.source.added), sum(|slot| slot.source.removed));
        let from = 12.0;
        let wide = self.measure(&title, UI_FONT_SEMIBOLD, TITLE_PX);
        let room = right - from - counts.iter().map(|count| count.width + GAP).sum::<f32>();
        // A pulled-out card says the whole path under its header, so a part of the name is no use.
        let named = self.card.shared || first.source.is_prose() || wide <= room + 0.5;
        let to = (from + wide.min(room)).max(from);
        let mut x = if named { to + GAP } else { from };
        for count in &mut counts {
            count.x = x;
            x += count.width + GAP;
        }
        let span = named.then_some((from, to));
        Heading { y, height: HEAD, buttons, title, span, counts, right }
    }

    /// The header of a section whose top is at `top`: the counts stand before the buttons.
    pub(super) fn section_heading(&self, slot: &'a Slot, top: f32) -> Heading<'a> {
        let width = self.card.rect().width;
        let buttons = if buttons_show(self.scale) {
            section_buttons(&slot.key, width, top)
        } else {
            Vec::new()
        };
        let right = buttons.first().map_or(width - PAD, |(_, rect)| rect.x - GAP);
        let mut counts = self.counts(slot.source.added.into(), slot.source.removed.into());
        let mut end = right;
        for count in counts.iter_mut().rev() {
            count.x = end - count.width;
            end = count.x - GAP;
        }
        let from = PAD + 14.0;
        Heading {
            y: top + (SEC - TITLE_PX * 1.3) / 2.0,
            height: SEC,
            buttons,
            title: Cow::Borrowed(&slot.source.title),
            span: Some((from, end.max(from))),
            counts,
            right,
        }
    }

    /// The sections whose headers show, with the top of each header.
    pub(super) fn headers(&self) -> impl Iterator<Item = (&'a Slot, f32)> {
        let end = self.card.rect().height - BOTTOM;
        let (slots, scroll) = self.body.shown(self.card.scroll);
        slots.iter().filter_map(move |slot| {
            let y = HEAD + slot.header_y(scroll);
            (slot.head > 0.0 && y + slot.head > HEAD && y < end).then_some((slot, y))
        })
    }

    /// The name and the counts of each section of the summary in `area`, with its top in the
    /// window.
    pub(super) fn summary_words(&self, area: Rectangle) -> impl Iterator<Item = (f32, &'a str, String)> {
        let inside = area.shrink(6.0);
        let step = SUMMARY_PX * 3.6 + SUMMARY_BARS as f32 * BAR_STEP;
        let tops = (0..).map(move |at| inside.y + at as f32 * step);
        let shown = tops.take_while(move |y| *y < inside.y + inside.height);
        self.body.slots.iter().zip(shown).map(|(slot, y)| {
            let source = &slot.source;
            let title = source.title.as_str();
            let counts = if source.added + source.removed > 0 {
                format!("+{} −{}", source.added, source.removed)
            } else {
                String::new()
            };
            (y, title.rsplit('/').next().unwrap_or(title), counts)
        })
    }
}

/// Words with the place they are seen at, in window coordinates.
pub type Label = (Rectangle, String);

/// The words on a card that show inside `look.clip`.
pub fn labels(card: &Card, body: &CardBody, look: &Look<'_>) -> Vec<Label> {
    let Some(view) = View::new(card, body, look) else { return Vec::new() };
    let mut out = Out { view: &view, clip: look.clip, labels: Vec::new() };
    out.heading(&view.card_heading());
    let Size { width, height } = card.rect().size();
    let under_header = view.place(0.0, HEAD, width, height - HEAD - BOTTOM);
    let Some(area) = under_header.intersection(&look.clip) else { return out.labels };
    out.clip = area;
    if summarised(body, view.scale) {
        for (y, name, counts) in view.summary_words(area) {
            for (down, words) in [(0.0, name.to_string()), (SUMMARY_PX * 1.5, counts)] {
                let size = Size::new(area.width, SUMMARY_PX * 1.3);
                out.push(Rectangle::new(Point::new(area.x, y + down), size), words);
            }
        }
        return out.labels;
    }
    for (slot, y) in view.headers() {
        let mut below = y;
        if card.shared {
            let heading = view.section_heading(slot, y);
            below += heading.height;
            out.heading(&heading);
        }
        for (words, path) in &slot.info {
            out.put(rectangle(PAD, below, width - 2.0 * PAD, INFO), format!("{words}{path}"));
            below += INFO;
        }
    }
    let (slots, scroll) = body.shown(card.scroll);
    for slot in slots.iter().filter(|slot| !slot.folded) {
        let Some(note) = slot.source.note() else { continue };
        let top = HEAD + slot.top + slot.head - scroll;
        for (row, words) in [Some(note), slot.source.link()].into_iter().flatten().enumerate() {
            let y = top + row as f32 * NOTE_ROW;
            out.put(rectangle(RIM + PAD, y, width - 2.0 * (RIM + PAD), NOTE_ROW), words.into());
        }
    }
    out.labels
}

struct Out<'a> {
    view: &'a View<'a>,
    clip: Rectangle,
    labels: Vec<Label>,
}

impl Out<'_> {
    /// Adds what stands at `at` in the window, as far as it is seen.
    fn push(&mut self, at: Rectangle, words: String) {
        if let Some(seen) = at.intersection(&self.clip).filter(|_| !words.is_empty()) {
            self.labels.push((seen, words));
        }
    }

    /// Adds what stands at `local`, in world px from the card's corner.
    fn put(&mut self, local: Rectangle, words: String) {
        self.push(self.view.place(local.x, local.y, local.width, local.height), words);
    }

    fn heading(&mut self, heading: &Heading<'_>) {
        // As in `View::write`: smaller than this, nothing is written.
        if TITLE_PX * self.view.scale >= 1.0 {
            if let Some((from, to)) = heading.span {
                let place = rectangle(from, heading.y, to - from, TITLE_PX * 1.3);
                self.put(place, heading.title.to_string());
            }
            for count in &heading.counts {
                let place = rectangle(count.x, heading.y, count.width, LABEL_PX * 1.3);
                self.put(place, count.words.clone());
            }
        }
        for (zone, rect) in &heading.buttons {
            self.put(*rect, self.view.button_label(zone).0.to_string());
        }
    }
}
