//! Drawing the cards. Only what shows costs anything: rows outside the view are not shaped.

use iced::advanced::{renderer, Renderer as _};
use iced::{border, Border, Color, Font, Point, Rectangle, Renderer, Shadow, Size, Vector};

use git_canvas_core::browse::LineKind;

use super::camera::Camera;
use super::card_body::{
    CardBody, Slot, ADVANCE, BOTTOM, GAP, HEAD, INFO, NOTE_ROW, PAD, RIM, SEC,
};
use super::card_input::CardDrag;
use super::card_zone::{
    buttons_show, divider_x, header_buttons, link_zone, scrollbar, section_buttons, summarised,
    Zone, CORNER, LABEL_PX,
};
use super::cards::{Card, Edge};
use super::diff_text;
use super::shaped::{text_id, ShapedText};
use crate::theme::{explore, role, MONO_FONT, UI_FONT, UI_FONT_MEDIUM, UI_FONT_SEMIBOLD};

const RADIUS: f32 = 14.0;
const TITLE_PX: f32 = 12.0;
/// Text of the summary, screen px: it does not zoom.
const SUMMARY_PX: f32 = 11.0;
const SUMMARY_BARS: usize = 12;
/// Screen px between two bars of the summary.
const BAR_STEP: f32 = 4.0;

#[derive(Clone, Copy)]
enum Align {
    Left,
    Middle,
    Right,
}

/// A card on screen.
struct View<'a> {
    card: &'a Card,
    body: &'a CardBody,
    /// Where the card is, in window coordinates.
    rect: Rectangle,
    scale: f32,
    hover: Option<&'a Zone>,
    texts: &'a ShapedText,
}

/// How a card is looked at.
pub struct Look<'a> {
    pub camera: &'a Camera,
    pub texts: &'a ShapedText,
    /// The map's top-left in the window.
    pub origin: Vector,
    /// Nothing is drawn outside.
    pub clip: Rectangle,
    /// The zone of this card under the pointer.
    pub hover: Option<&'a Zone>,
    /// Whether the card is held or aimed at, and what its size label reads.
    pub drag: &'a CardDrag,
}

/// Draws a card. Cards are drawn in the order of `stacked(cards, drag.lifted())`, and
/// `card_above::draw_above` after the last one.
pub fn draw(renderer: &mut Renderer, card: &Card, body: &CardBody, look: Look<'_>) {
    let Look { camera, texts, origin, clip, hover, drag } = look;
    let scale = camera.scale();
    let world = card.rect();
    let size = Size::new(world.width * scale, world.height * scale);
    let rect = Rectangle::new(camera.to_screen(world.position()) + origin, size);
    let drawable = rect.width > 0.0 && rect.height > 0.0 && rect.x.is_finite() && rect.y.is_finite();
    // The shadow reaches past the card.
    if !(drawable && rect.expand(100.0 * scale).intersects(&clip)) {
        return;
    }
    let view = View { card, body, rect, scale, hover, texts };
    renderer.with_layer(clip, |renderer| {
        view.frame(renderer, drag.lifted() == Some(card.id));
        view.header(renderer, clip);
        // After the frame, whose shadow would cover it.
        if drag.drop_target() == Some(card.id) {
            let ring = view.place(-3.0, -3.0, world.width + 6.0, world.height + 6.0);
            let border = Border {
                color: explore::DROP_OUTLINE,
                width: 3.0 * scale,
                radius: ((RADIUS + 3.0) * scale).into(),
            };
            quad(renderer, ring, Color::TRANSPARENT, border);
        }
    });
    let Some(inside) = rect.intersection(&clip) else { return };
    let under_header = view.place(0.0, HEAD, world.width, world.height - HEAD - BOTTOM);
    if let Some(area) = under_header.intersection(&clip) {
        if summarised(body, scale) {
            renderer.with_layer(area, |renderer| view.summary(renderer, area));
        } else {
            renderer.with_layer(area, |renderer| view.lines(renderer, area));
            view.section_headers(renderer, area);
        }
    }
    renderer.with_layer(inside, |renderer| view.on_top(renderer, drag.label(card.id), inside));
}

impl View<'_> {
    /// The rectangle at `(x, y)` from the card's corner, in world px.
    fn place(&self, x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        Rectangle::new(
            self.rect.position() + Vector::new(x, y) * self.scale,
            Size::new((width * self.scale).max(0.0), (height * self.scale).max(0.0)),
        )
    }

    /// Writes `content` of `px` world px with its `align` side at `x` and the top of its line at
    /// `y`, and answers with its width in world px.
    #[allow(clippy::too_many_arguments)]
    fn write(
        &self,
        renderer: &mut Renderer,
        content: &str,
        font: Font,
        px: f32,
        (x, y): (f32, f32),
        align: Align,
        color: Color,
        clip: Rectangle,
    ) -> f32 {
        let size = px * self.scale;
        if size < 1.0 || content.is_empty() {
            return 0.0;
        }
        let id = text_id(content);
        let shift = match align {
            Align::Left => 0.0,
            Align::Middle => self.texts.width(id, content, font, size) / 2.0,
            Align::Right => self.texts.width(id, content, font, size),
        };
        let at = self.rect.position() + Vector::new(x, y) * self.scale - Vector::new(shift, 0.0);
        self.texts.draw(renderer, id, content, font, size, at, color, clip) / self.scale
    }

    /// The width of `content` in world px.
    fn measure(&self, content: &str, font: Font, px: f32) -> f32 {
        let size = px * self.scale;
        if size < 1.0 {
            return 0.0;
        }
        self.texts.width(text_id(content), content, font, size) / self.scale
    }

    /// Writes into `from..to`. What does not fit is clipped, never cut as a string, so that no
    /// character is split: a path keeps its end, anything else its start.
    #[allow(clippy::too_many_arguments)]
    fn fitted(
        &self,
        renderer: &mut Renderer,
        content: &str,
        font: Font,
        px: f32,
        (from, to, y): (f32, f32, f32),
        keep_end: bool,
        color: Color,
        clip: Rectangle,
    ) {
        let room = to - from;
        let wide = self.measure(content, font, px);
        let window = |x: f32, width: f32| {
            self.place(x, y - 4.0, width, px * 2.0).intersection(&clip)
        };
        // Half a pixel of slack: `to` is often `from` plus this very width.
        if wide <= room + 0.5 {
            if let Some(clip) = window(from, room + 0.5) {
                self.write(renderer, content, font, px, (from, y), Align::Left, color, clip);
            }
            return;
        }
        let dots = self.measure("…", font, px);
        let (text_from, dots_at) =
            if keep_end { (from + dots, from) } else { (from, to - dots) };
        if let Some(clip) = window(text_from, room - dots) {
            let (x, align) = if keep_end { (to, Align::Right) } else { (from, Align::Left) };
            self.write(renderer, content, font, px, (x, y), align, color, clip);
        }
        if let Some(clip) = window(dots_at, dots) {
            self.write(renderer, "…", font, px, (dots_at, y), Align::Left, color, clip);
        }
    }

    fn fill(&self, renderer: &mut Renderer, local: Rectangle, color: Color, radius: f32) {
        let bounds = self.place(local.x, local.y, local.width, local.height);
        quad(renderer, bounds, color, border::rounded(radius * self.scale));
    }

    /// `held` gives the card the deeper shadow of one that is lifted.
    fn frame(&self, renderer: &mut Renderer, held: bool) {
        let (color, down, blur) = if held {
            (explore::HELD_SHADOW, 30.0, 70.0)
        } else {
            (role::SHADOW, 18.0, 44.0)
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds: self.rect,
                border: Border {
                    color: explore::CARD_RIM,
                    width: 1.0,
                    radius: (RADIUS * self.scale).into(),
                },
                shadow: Shadow {
                    color,
                    offset: Vector::new(0.0, down * self.scale),
                    blur_radius: blur * self.scale,
                },
                snap: false,
            },
            explore::CARD,
        );
    }

    fn header(&self, renderer: &mut Renderer, clip: Rectangle) {
        let width = self.card.rect().width;
        let top = (RADIUS - RIM) * self.scale;
        quad(
            renderer,
            self.place(RIM, RIM, width - 2.0 * RIM, HEAD - RIM),
            explore::CARD_HEADER,
            Border { radius: border::Radius { top_left: top, top_right: top, ..0.0.into() }, ..Border::default() },
        );
        self.fill(renderer, rectangle(RIM, HEAD - 1.0, width - 2.0 * RIM, 1.0), role::SEPARATOR, 0.0);

        let buttons = if buttons_show(self.scale) { header_buttons(self.card) } else { Vec::new() };
        let right = buttons.first().map_or(width - PAD, |(_, rect)| rect.x - GAP);
        for (zone, rect) in &buttons {
            let (label, off) = self.button_label(zone);
            self.button(renderer, zone, *rect, label, off, clip);
        }

        let Some(first) = self.body.slots.first() else { return };
        let title = if self.card.sections.len() > 1 {
            format!("{} file", self.card.sections.len())
        } else if first.source.is_prose() {
            first.source.title.clone()
        } else {
            let path = first.source.title.as_str();
            path.rsplit('/').next().unwrap_or(path).to_string()
        };
        let sum = |count: fn(&Slot) -> u32| -> u64 {
            self.body.slots.iter().map(|slot| u64::from(count(slot))).sum()
        };
        let (added, removed) = (sum(|slot| slot.source.added), sum(|slot| slot.source.removed));
        // Nothing to count without a patch, while loading, or on a pull request or comment.
        let shown: Vec<(String, Color)> = if added + removed > 0 {
            vec![
                (format!("+{added}"), explore::ADDED),
                (format!("−{removed}"), explore::REMOVED),
            ]
        } else {
            Vec::new()
        };
        let counts: f32 = shown
            .iter()
            .map(|(content, _)| self.measure(content, UI_FONT_MEDIUM, LABEL_PX) + GAP)
            .sum();
        let from = 12.0;
        let y = (HEAD - TITLE_PX * 1.3) / 2.0;
        let wide = self.measure(&title, UI_FONT_SEMIBOLD, TITLE_PX);
        let room = right - from - counts;
        // A pulled-out card says the whole path under its header, so a part of the name is no use.
        let named = self.card.shared || first.source.is_prose() || wide <= room + 0.5;
        let to = (from + wide.min(room)).max(from);
        if named {
            let span = (from, to, y);
            self.fitted(renderer, &title, UI_FONT_SEMIBOLD, TITLE_PX, span, false, role::LABEL, clip);
        }
        let Some(clip) = self.place(0.0, 0.0, right, HEAD).intersection(&clip) else { return };
        let mut x = if named { to + GAP } else { from };
        for (content, color) in shown {
            let at = (x, y + 0.5);
            x += self.write(renderer, &content, UI_FONT_MEDIUM, LABEL_PX, at, Align::Left, color, clip);
            x += GAP;
        }
    }

    /// What a button says, and whether it can do nothing.
    fn button_label(&self, zone: &Zone) -> (&'static str, bool) {
        match zone {
            Zone::Columns if self.card.two => ("Một cột", false),
            Zone::Columns => ("Hai cột", false),
            Zone::Prev => ("↑", false),
            Zone::Next => ("↓", false),
            Zone::Smaller => ("A−", self.body.text_px <= 10.0),
            Zone::Larger => ("A+", self.body.text_px >= 20.0),
            Zone::PutBack => ("⇤", false),
            Zone::PullOut(_) => ("⧉", self.body.slots.len() < 2),
            Zone::Copy(key) => {
                let slot = self.body.slot(key);
                ("Chép", !slot.is_some_and(|slot| slot.source.can_copy()))
            }
            Zone::Open(_) => ("↗", false),
            Zone::Fill if self.card.frame.is_filled() => ("Thu lại", false),
            Zone::Fill => ("⤢", false),
            _ => ("✕", false),
        }
    }

    fn button(
        &self,
        renderer: &mut Renderer,
        zone: &Zone,
        rect: Rectangle,
        label: &str,
        off: bool,
        clip: Rectangle,
    ) {
        let wash = match (off, self.hover == Some(zone)) {
            (true, _) => explore::BUTTON_OFF,
            (false, true) => explore::BUTTON_HOVER,
            (false, false) => explore::BUTTON,
        };
        self.fill(renderer, rect, wash, 6.0);
        let color = if off { role::TERTIARY_LABEL } else { role::LABEL };
        // These two glyphs are drawn small by the fonts that have them.
        let px = if matches!(label, "⤢" | "⇤") { 15.0 } else { LABEL_PX };
        let at = (rect.center_x(), rect.center_y() - px * 0.65);
        self.write(renderer, label, UI_FONT, px, at, Align::Middle, color, clip);
    }

    /// The rows of the sections that show, and the divider between two columns.
    fn lines(&self, renderer: &mut Renderer, area: Rectangle) {
        let card = self.card.rect();
        let end = card.height - BOTTOM;
        let (slots, scroll) = self.body.shown(self.card.scroll);
        for slot in slots {
            let top = HEAD + slot.top + slot.head - scroll;
            if top + slot.body <= HEAD || top >= end {
                continue;
            }
            if let Some(note) = slot.source.note().filter(|_| !slot.folded) {
                let x = RIM + PAD;
                let y = top + (NOTE_ROW - 12.0 * 1.3) / 2.0;
                self.write(renderer, note, UI_FONT, 12.0, (x, y), Align::Left, role::SECONDARY_LABEL, area);
                if let Some(link) = slot.source.link() {
                    let zone = link_zone(slot);
                    let color =
                        if self.hover == Some(&zone) { role::LABEL } else { explore::LINK };
                    let at = (x, y + NOTE_ROW);
                    self.write(renderer, link, UI_FONT, 12.0, at, Align::Left, color, area);
                }
                continue;
            }
            let Some(wrapped) = &slot.wrapped else { continue };
            let two = self.card.two && !slot.source.is_prose();
            let height = self.body.row_height();
            let shown = wrapped.visible((HEAD - top) / height, (end - top) / height);
            for row in &wrapped.rows()[shown] {
                let y = top + row.top as f32 * height;
                let tall = row.height as f32 * height;
                let text = &slot.source.text;
                let hunk = row.left.filter(|&line| text.lines()[line].kind == LineKind::Hunk);
                let areas = self.body.column_areas(two, self.card.split);
                if let Some(line) = hunk {
                    let band = rectangle(RIM, y, self.body.width, tall);
                    self.fill(renderer, band, with_alpha(explore::HUNK, explore::TINT), 0.0);
                    let pieces = wrapped.pieces(text, line, false);
                    self.pieces(renderer, &text.lines()[line].text, &pieces, (RIM + PAD, y), None, explore::LINK, area);
                    continue;
                }
                let sides = [(row.left, false), (row.right, true)];
                for ((line, right), (x, width)) in sides.into_iter().zip(areas) {
                    if right && !two {
                        break;
                    }
                    let band = rectangle(RIM + x, y, width, tall);
                    let Some(line) = line else {
                        self.fill(renderer, band, explore::NO_LINE, 0.0);
                        continue;
                    };
                    let column = self.place(band.x, band.y, band.width, band.height);
                    if let Some(clip) = column.intersection(&area) {
                        self.line(renderer, slot, line, two.then_some(right), band, clip);
                    }
                }
            }
        }
        // Under the section headers, which take the pointer where they cover it.
        if self.card.two && self.body.shows_columns(self.card.scroll, card.height) {
            let x = divider_x(self.card, self.body);
            let color = if self.hover == Some(&Zone::Divider) {
                explore::LINK
            } else {
                explore::DIVIDER
            };
            self.fill(renderer, rectangle(x - 1.0, HEAD, 2.0, end - HEAD), color, 0.0);
            let handle = rectangle(x - 4.0, HEAD + (card.height - HEAD) * 0.46, 8.0, 34.0);
            self.fill(renderer, handle, explore::DIVIDER_HANDLE, 4.0);
        }
        if let Some(bar) = scrollbar(self.card, self.body) {
            let color = if self.hover == Some(&Zone::Scrollbar) {
                explore::GRIP
            } else {
                explore::SCROLL_THUMB
            };
            self.fill(renderer, bar.thumb, color, 2.0);
        }
    }

    /// One line in `band`; `right` is its side of two columns.
    fn line(
        &self,
        renderer: &mut Renderer,
        slot: &Slot,
        index: usize,
        right: Option<bool>,
        band: Rectangle,
        clip: Rectangle,
    ) {
        let text = &slot.source.text;
        let line = &text.lines()[index];
        let Some(wrapped) = &slot.wrapped else { return };
        let (tint, sign) = match line.kind {
            LineKind::Add => (Some(explore::ADDED), "+"),
            LineKind::Remove => (Some(explore::REMOVED), "−"),
            _ => (None, ""),
        };
        if let Some(tint) = tint {
            self.fill(renderer, band, with_alpha(tint, explore::TINT), 0.0);
        }
        let px = self.body.text_px;
        let advance = self.body.advance();
        let prose = slot.source.is_prose();
        let code_x = band.x + self.body.code_x(text, right.is_some(), prose);
        let y = band.y + (self.body.row_height() - px * 1.3) / 2.0;
        let pieces = wrapped.pieces(text, index, right == Some(true));
        if let (Some(mark), Some(tint)) = (text.mark(index), tint) {
            for (row, piece) in pieces.iter().enumerate() {
                let from = mark.start.max(piece.bytes.start);
                let to = mark.end.min(piece.bytes.end);
                if from >= to {
                    continue;
                }
                let before = diff_text::width(&line.text[piece.bytes.start..from]);
                let area = rectangle(
                    code_x + (piece.indent + before) * advance,
                    band.y + row as f32 * self.body.row_height(),
                    diff_text::width(&line.text[from..to]) * advance,
                    self.body.row_height(),
                );
                self.fill(renderer, area, with_alpha(tint, explore::MARK_TINT), 2.0);
            }
        }
        if !prose {
            let digits = text.number_chars() as f32 * advance;
            let numbers: &[Option<u32>] = match right {
                Some(false) => &[line.old],
                Some(true) => &[line.new],
                None => &[line.old, line.new],
            };
            let mut x = band.x + PAD;
            for number in numbers {
                if let Some(number) = number {
                    let at = (x + digits, y);
                    let number = number.to_string();
                    self.write(renderer, &number, MONO_FONT, px, at, Align::Right, explore::FAINT, clip);
                }
                x += digits + GAP;
            }
            if let Some(tint) = tint {
                self.write(renderer, sign, MONO_FONT, px, (x, y), Align::Left, tint, clip);
            }
        }
        let color = if line.kind == LineKind::Note { explore::FAINT } else { role::LABEL };
        self.pieces(renderer, &line.text, &pieces, (code_x, band.y), Some(advance), color, clip);
    }

    /// The text rows of a line from `(x, y)`; those outside the body are left out, which a
    /// minified line in a narrow column has many of.
    #[allow(clippy::too_many_arguments)]
    fn pieces(
        &self,
        renderer: &mut Renderer,
        line: &str,
        pieces: &[diff_text::Piece],
        (x, y): (f32, f32),
        advance: Option<f32>,
        color: Color,
        clip: Rectangle,
    ) {
        let height = self.body.row_height();
        let px = self.body.text_px;
        let end = self.card.rect().height - BOTTOM;
        let advance = advance.unwrap_or(px * ADVANCE);
        for (row, piece) in pieces.iter().enumerate() {
            let top = y + row as f32 * height;
            if top + height <= HEAD || top >= end {
                continue;
            }
            let at = (x + piece.indent * advance, top + (height - px * 1.3) / 2.0);
            let content = &line[piece.bytes.clone()];
            self.write(renderer, content, MONO_FONT, px, at, Align::Left, color, clip);
        }
    }

    /// Each header that shows gets a layer of its own, over the lines that scroll under it.
    fn section_headers(&self, renderer: &mut Renderer, area: Rectangle) {
        let size = self.card.rect().size();
        let (slots, scroll) = self.body.shown(self.card.scroll);
        for slot in slots {
            let y = HEAD + slot.header_y(scroll);
            if slot.head == 0.0 || y + slot.head <= HEAD || y >= size.height - BOTTOM {
                continue;
            }
            let header = self.place(RIM, y, size.width - 2.0 * RIM, slot.head);
            if let Some(clip) = header.intersection(&area) {
                renderer.with_layer(clip, |renderer| {
                    if self.card.shared {
                        self.section_header(renderer, slot, y, clip);
                    }
                    let below = if self.card.shared { y + SEC } else { y };
                    self.info(renderer, slot, below, clip);
                });
            }
        }
    }

    /// Where the file is, or was: each path cut at its start, so that its name stays.
    fn info(&self, renderer: &mut Renderer, slot: &Slot, mut y: f32, clip: Rectangle) {
        let width = self.card.rect().width;
        for (words, path) in &slot.info {
            let band = rectangle(RIM, y, width - 2.0 * RIM, INFO);
            self.fill(renderer, band, explore::CARD_SECTION, 0.0);
            let text_y = y + (INFO - LABEL_PX * 1.3) / 2.0;
            let color = role::SECONDARY_LABEL;
            let at = (PAD, text_y);
            let wide = self.write(renderer, words, UI_FONT, LABEL_PX, at, Align::Left, color, clip);
            let span = (PAD + wide, width - PAD, text_y);
            self.fitted(renderer, path, MONO_FONT, LABEL_PX, span, true, color, clip);
            y += INFO;
        }
    }

    fn section_header(&self, renderer: &mut Renderer, slot: &Slot, y: f32, clip: Rectangle) {
        let width = self.card.rect().width;
        let band = rectangle(RIM, y, width - 2.0 * RIM, SEC);
        self.fill(renderer, band, explore::CARD_SECTION, 0.0);
        self.fill(renderer, rectangle(RIM, y + SEC - 1.0, band.width, 1.0), role::SEPARATOR, 0.0);
        let text_y = y + (SEC - TITLE_PX * 1.3) / 2.0;
        let caret = if slot.folded { "▸" } else { "▾" };
        self.write(renderer, caret, UI_FONT, TITLE_PX, (PAD, text_y), Align::Left, role::SECONDARY_LABEL, clip);

        let buttons = if buttons_show(self.scale) {
            section_buttons(&slot.key, width, y)
        } else {
            Vec::new()
        };
        let mut right = buttons.first().map_or(width - PAD, |(_, rect)| rect.x - GAP);
        for (zone, rect) in &buttons {
            let (label, off) = self.button_label(zone);
            self.button(renderer, zone, *rect, label, off, clip);
        }
        if slot.source.added + slot.source.removed > 0 {
            let counts = [
                (format!("−{}", slot.source.removed), explore::REMOVED),
                (format!("+{}", slot.source.added), explore::ADDED),
            ];
            for (content, color) in counts {
                let at = (right, text_y + 0.5);
                right -= self.write(renderer, &content, UI_FONT_MEDIUM, LABEL_PX, at, Align::Right, color, clip);
                right -= GAP;
            }
        }
        let from = PAD + 14.0;
        let (font, keep_end) =
            if slot.source.is_prose() { (UI_FONT, false) } else { (MONO_FONT, true) };
        let span = (from, right.max(from), text_y);
        self.fitted(renderer, &slot.source.title, font, TITLE_PX, span, keep_end, role::LABEL, clip);
    }

    /// Too small to read: the names, the counts and a sketch of each patch in bars.
    fn summary(&self, renderer: &mut Renderer, area: Rectangle) {
        let inside = area.shrink(6.0);
        let step = SUMMARY_PX * 3.6 + SUMMARY_BARS as f32 * BAR_STEP;
        let mut y = inside.y;
        for slot in &self.body.slots {
            if y >= inside.y + inside.height {
                break;
            }
            let title = slot.source.title.as_str();
            let name = title.rsplit('/').next().unwrap_or(title);
            let counts = if slot.source.added + slot.source.removed > 0 {
                format!("+{} −{}", slot.source.added, slot.source.removed)
            } else {
                String::new()
            };
            for (content, font, color, down) in [
                (name, UI_FONT_MEDIUM, role::LABEL, 0.0),
                (counts.as_str(), UI_FONT, role::SECONDARY_LABEL, SUMMARY_PX * 1.5),
            ] {
                let at = Point::new(inside.x, y + down);
                let id = text_id(content);
                self.texts.draw(renderer, id, content, font, SUMMARY_PX, at, color, area);
            }
            let lines = slot.source.text.lines();
            for bar in 0..SUMMARY_BARS.min(lines.len()) {
                let line = &lines[bar * lines.len() / SUMMARY_BARS.min(lines.len())];
                let color = match line.kind {
                    LineKind::Add => explore::ADDED,
                    LineKind::Remove => explore::REMOVED,
                    LineKind::Hunk => explore::HUNK,
                    LineKind::Context | LineKind::Note => explore::DIVIDER,
                };
                let share = (line.text.len() as f32 / 60.0).clamp(0.2, 1.0);
                let at = Point::new(inside.x, y + SUMMARY_PX * 3.2 + bar as f32 * BAR_STEP);
                let size = Size::new(inside.width.max(0.0) * share, BAR_STEP * 0.6);
                quad(renderer, Rectangle::new(at, size), color, border::rounded(1.0));
            }
            y += step;
        }
    }

    /// The grips and the size label.
    fn on_top(&self, renderer: &mut Renderer, label: Option<&str>, clip: Rectangle) {
        let Size { width, height } = self.card.rect().size();
        if !self.card.frame.is_filled() {
            let strip = match self.hover {
                Some(Zone::Edge(Edge::Right)) => {
                    Some(rectangle(width - 7.0, HEAD, 7.0, height - HEAD - CORNER))
                }
                Some(Zone::Edge(Edge::Bottom)) => Some(rectangle(12.0, height - 7.0, width - 12.0 - CORNER, 7.0)),
                _ => None,
            };
            if let Some(strip) = strip {
                self.fill(renderer, strip, explore::GRIP_HOVER, 0.0);
            }
            let color = if self.hover == Some(&Zone::Edge(Edge::Corner)) {
                role::LABEL
            } else {
                explore::GRIP
            };
            self.fill(renderer, rectangle(width - 14.0, height - 7.0, 9.0, 2.0), color, 1.0);
            self.fill(renderer, rectangle(width - 7.0, height - 14.0, 2.0, 9.0), color, 1.0);
        }
        if let Some(label) = label {
            let wide = self.measure(label, UI_FONT_SEMIBOLD, TITLE_PX) + 18.0;
            let badge = rectangle((width - wide) / 2.0, height - 30.0, wide, 22.0);
            self.fill(renderer, badge, explore::BADGE, 7.0);
            let at = (width / 2.0, badge.y + (22.0 - TITLE_PX * 1.3) / 2.0);
            self.write(renderer, label, UI_FONT_SEMIBOLD, TITLE_PX, at, Align::Middle, explore::BADGE_TEXT, clip);
        }
    }
}

fn rectangle(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    Rectangle { x, y, width, height }
}

fn with_alpha(color: Color, a: f32) -> Color {
    Color { a, ..color }
}

fn quad(renderer: &mut Renderer, bounds: Rectangle, color: Color, border: Border) {
    let quad = renderer::Quad { bounds, border, snap: false, ..renderer::Quad::default() };
    renderer.fill_quad(quad, color);
}

#[cfg(test)]
#[path = "card_view_tests.rs"]
mod tests;

