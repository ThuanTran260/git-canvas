//! Drawing the cards. Only what shows costs anything: rows outside the view are not shaped.

use iced::advanced::text::{Paragraph as _, Renderer as _};
use iced::advanced::{renderer, Renderer as _};
use iced::{border, Border, Color, Font, Point, Rectangle, Renderer, Shadow, Size, Vector};

use git_canvas_core::browse::LineKind;

use super::camera::Camera;
use super::card_body::{CardBody, Slot, ADVANCE, BOTTOM, GAP, HEAD, NOTE_ROW, PAD, RIM, SEC};
use super::card_input::{
    buttons_show, divider_x, header_buttons, section_buttons, summarised, Zone, CORNER, LABEL_PX,
};
use super::cards::{Card, Edge};
use super::diff_text;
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
}

/// Draws a card. `origin` is the map's top-left in the window and nothing is drawn outside
/// `clip`; `hover` is the zone of this card under the pointer.
pub fn draw(
    renderer: &mut Renderer,
    card: &Card,
    body: &CardBody,
    camera: &Camera,
    origin: Vector,
    clip: Rectangle,
    hover: Option<&Zone>,
) {
    let scale = camera.scale();
    let world = card.rect();
    let size = Size::new(world.width * scale, world.height * scale);
    let rect = Rectangle::new(camera.to_screen(world.position()) + origin, size);
    let drawable = rect.width > 0.0 && rect.height > 0.0 && rect.x.is_finite() && rect.y.is_finite();
    // The shadow reaches past the card.
    if !(drawable && rect.expand(48.0 * scale).intersects(&clip)) {
        return;
    }
    let view = View { card, body, rect, scale, hover };
    renderer.with_layer(clip, |renderer| {
        view.frame(renderer);
        view.header(renderer, clip);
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
    renderer.with_layer(inside, |renderer| view.on_top(renderer, inside));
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
        self.body.with_paragraph(content, font, size, |paragraph| {
            let wide = paragraph.min_width();
            let shift = match align {
                Align::Left => 0.0,
                Align::Middle => wide / 2.0,
                Align::Right => wide,
            };
            let at = self.rect.position() + Vector::new(x, y) * self.scale;
            renderer.fill_paragraph(paragraph, at - Vector::new(shift, 0.0), color, clip);
            wide / self.scale
        })
    }

    /// The width of `content` in world px.
    fn measure(&self, content: &str, font: Font, px: f32) -> f32 {
        let size = px * self.scale;
        if size < 1.0 {
            return 0.0;
        }
        self.body.with_paragraph(content, font, size, |paragraph| paragraph.min_width()) / self.scale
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

    fn frame(&self, renderer: &mut Renderer) {
        renderer.fill_quad(
            renderer::Quad {
                bounds: self.rect,
                border: Border {
                    color: explore::CARD_RIM,
                    width: 1.0,
                    radius: (RADIUS * self.scale).into(),
                },
                shadow: Shadow {
                    color: role::SHADOW,
                    offset: Vector::new(0.0, 18.0 * self.scale),
                    blur_radius: 44.0 * self.scale,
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
        let added = format!("+{}", sum(|slot| slot.source.added));
        let removed = format!("−{}", sum(|slot| slot.source.removed));
        let counts = self.measure(&added, UI_FONT_MEDIUM, LABEL_PX)
            + self.measure(&removed, UI_FONT_MEDIUM, LABEL_PX)
            + 2.0 * GAP;
        let from = 12.0;
        let y = (HEAD - TITLE_PX * 1.3) / 2.0;
        let to = from + self.measure(&title, UI_FONT_SEMIBOLD, TITLE_PX).min(right - from - counts);
        let to = to.max(from);
        self.fitted(renderer, &title, UI_FONT_SEMIBOLD, TITLE_PX, (from, to, y), false, role::LABEL, clip);
        let Some(clip) = self.place(0.0, 0.0, right, HEAD).intersection(&clip) else { return };
        let mut x = to + GAP;
        for (content, color) in [(added, explore::ADDED), (removed, explore::REMOVED)] {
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
            Zone::Copy(_) => ("Chép", false),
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
        let mut two_columns = false;
        for slot in &self.body.slots {
            let top = HEAD + slot.top + slot.head - self.card.scroll;
            if top + slot.body <= HEAD || top >= end {
                continue;
            }
            if let Some(note) = slot.source.note().filter(|_| !slot.folded) {
                let x = RIM + PAD;
                let y = top + (NOTE_ROW - 12.0 * 1.3) / 2.0;
                self.write(renderer, note, UI_FONT, 12.0, (x, y), Align::Left, role::SECONDARY_LABEL, area);
                if slot.source.url().is_some() {
                    let zone = Zone::Open(slot.key.clone());
                    let color =
                        if self.hover == Some(&zone) { role::LABEL } else { explore::LINK };
                    let at = (x, y + NOTE_ROW);
                    self.write(renderer, "Mở trên GitHub", UI_FONT, 12.0, at, Align::Left, color, area);
                }
                continue;
            }
            let Some(wrapped) = &slot.wrapped else { continue };
            let two = self.card.two && !slot.source.is_prose();
            two_columns |= two;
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
        if two_columns {
            let x = divider_x(self.card, self.body);
            let color = if self.hover == Some(&Zone::Divider) {
                explore::LINK
            } else {
                explore::DIVIDER
            };
            self.fill(renderer, rectangle(x - 1.0, HEAD, 2.0, end - HEAD), color, 0.0);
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
        for slot in &self.body.slots {
            let y = HEAD + slot.header_y(self.card.scroll);
            if slot.head == 0.0 || y + SEC <= HEAD || y >= size.height - BOTTOM {
                continue;
            }
            let header = self.place(RIM, y, size.width - 2.0 * RIM, SEC);
            if let Some(clip) = header.intersection(&area) {
                renderer.with_layer(clip, |renderer| self.section_header(renderer, slot, y, clip));
            }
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
            let counts = format!("+{} −{}", slot.source.added, slot.source.removed);
            for (content, font, color, down) in [
                (name, UI_FONT_MEDIUM, role::LABEL, 0.0),
                (counts.as_str(), UI_FONT, role::SECONDARY_LABEL, SUMMARY_PX * 1.5),
            ] {
                let at = Point::new(inside.x, y + down);
                self.body.with_paragraph(content, font, SUMMARY_PX, |paragraph| {
                    renderer.fill_paragraph(paragraph, at, color, area);
                });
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

    /// The divider's handle, the grips and the size label.
    fn on_top(&self, renderer: &mut Renderer, clip: Rectangle) {
        let Size { width, height } = self.card.rect().size();
        let readable = !summarised(self.body, self.scale);
        if self.card.two && readable && self.body.has_columns() {
            let x = divider_x(self.card, self.body);
            let y = HEAD + (height - HEAD) * 0.46;
            self.fill(renderer, rectangle(x - 4.0, y, 8.0, 34.0), explore::DIVIDER_HANDLE, 4.0);
        }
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
        if let Some(label) = &self.body.label {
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
mod tests {
    use std::cell::RefCell;
    use std::sync::Arc;

    use git_canvas_core::browse::FileDiff;
    use iced::advanced::layout::{self, Layout};
    use iced::advanced::widget::{Tree, Widget};
    use iced::advanced::{Clipboard, Shell};
    use iced::mouse::{self, ScrollDelta};
    use iced::{Element, Event, Length, Theme};

    use super::*;
    use crate::explore::card_body::tests::{details_of, file, key, numbered, open, shared, VIEW};
    use crate::explore::card_body::{CardBodies, SectionText};
    use crate::explore::card_input::{handle, hover, stacked, CardDrag, Outcome};
    use crate::explore::cards::Cards;
    use crate::glass::{composite_over, contrast_ratio};
    use crate::widgets::test_rig::{Rig, Shot};

    struct State {
        cards: Cards,
        bodies: CardBodies,
        camera: Camera,
        drag: CardDrag,
    }

    /// The part of the map widget the cards need.
    struct Host<'a>(&'a RefCell<State>);

    impl Widget<Outcome, Theme, Renderer> for Host<'_> {
        fn size(&self) -> Size<Length> {
            Size::new(Length::Fill, Length::Fill)
        }

        fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
            layout::Node::new(limits.max())
        }

        fn update(
            &mut self,
            _: &mut Tree,
            event: &Event,
            layout: Layout<'_>,
            cursor: mouse::Cursor,
            _: &Renderer,
            _: &mut dyn Clipboard,
            shell: &mut Shell<'_, Outcome>,
            _: &Rectangle,
        ) {
            let state = &mut *self.0.borrow_mut();
            let at = cursor.position_from(layout.position());
            let outcome = handle(
                event,
                at,
                &mut state.cards,
                &mut state.bodies,
                &state.camera,
                layout.bounds().size(),
                &mut state.drag,
            );
            if outcome != Outcome::Ignored {
                state.cards.snap();
                shell.request_redraw();
                shell.publish(outcome);
            }
        }

        fn draw(
            &self,
            _: &Tree,
            renderer: &mut Renderer,
            _: &Theme,
            _: &renderer::Style,
            layout: Layout<'_>,
            cursor: mouse::Cursor,
            _: &Rectangle,
        ) {
            let state = self.0.borrow();
            let State { cards, bodies, camera, .. } = &*state;
            let bounds = layout.bounds();
            let under = cursor
                .position_from(bounds.position())
                .and_then(|at| hover(cards, bodies, camera, at));
            for card in stacked(cards) {
                let Some(body) = bodies.get(card.id) else { continue };
                let zone = under.as_ref().filter(|(id, _)| *id == card.id).map(|(_, zone)| zone);
                let origin = Vector::new(bounds.x, bounds.y);
                draw(renderer, card, body, camera, origin, bounds, zone);
            }
        }
    }

    fn state(files: Vec<Arc<FileDiff>>) -> RefCell<State> {
        let (cards, bodies) = open(files);
        let mut camera = Camera::new();
        // The card stands at (650, 0); bring it into a smaller window.
        camera.pan(Vector::new(-630.0, 20.0));
        RefCell::new(State { cards, bodies, camera, drag: CardDrag::default() })
    }

    fn view(state: &RefCell<State>) -> Element<'_, Outcome> {
        Element::new(Host(state))
    }

    fn shot(rig: &mut Rig, state: &RefCell<State>) -> Shot {
        rig.frame(0, view(state))
    }

    fn shaped(state: &RefCell<State>) -> usize {
        let state = state.borrow();
        let id = shared(&state.cards).id;
        state.bodies.get(id).expect("body").shaped()
    }

    const PATCH: &str = "@@ -10,6 +10,7 @@ impl App {
 fn finish_sync(&mut self, result: SyncResult) -> Task<Message> {
-    self.status = Status::Idle;
+    self.status = Status::from_result(&result, self.last_good_sync);
+    self.toasts.retain(|toast| toast.kind != ToastKind::Progress);
     if let Err(error) = result {
         // Tiếng Việt có dấu, 漢字 và 👨\u{200d}👩 vẫn đứng đúng chỗ trên một dòng rất dài.
-        return self.fail(error);
+        return self.fail_and_keep_view(error, self.selected_day);
\\ No newline at end of file";

    #[test]
    fn only_the_visible_rows_of_a_large_file_are_shaped() {
        let state = state(vec![file(0, &numbered("big", 20_000))]);
        let mut rig = Rig::new(800.0, 600.0);
        shot(&mut rig, &state);
        let first = shaped(&state);
        // 400 px of card hold under 20 rows of 18.6 px: two numbers and one or two pieces each,
        // and the labels.
        assert!((20..120).contains(&first), "{first}");
        {
            let state = &mut *state.borrow_mut();
            let id = shared(&state.cards).id;
            state.bodies.scroll_by(&mut state.cards, id, 100_000.0);
        }
        shot(&mut rig, &state);
        assert!(shaped(&state) - first < 100, "{}", shaped(&state));
    }

    #[test]
    fn a_new_text_for_a_file_never_shows_the_old_one() {
        let mut rig = Rig::new(800.0, 600.0);
        let reused = state(vec![file(0, "@@ -1 +1 @@\n alpha alpha")]);
        let before = shot(&mut rig, &reused);
        {
            let state = &mut *reused.borrow_mut();
            let newer = details_of(vec![file(0, "@@ -1 +1 @@\n gamma gamma")]);
            state.bodies.sync(&mut state.cards, &newer);
        }
        let after = shot(&mut rig, &reused);
        assert_ne!(before.pixels(), after.pixels());
        let fresh = state(vec![file(0, "@@ -1 +1 @@\n gamma gamma")]);
        let mut other = Rig::new(800.0, 600.0);
        assert!(shot(&mut other, &fresh).pixels() == after.pixels());
    }

    #[test]
    fn the_wheel_and_the_buttons_work_through_a_widget() {
        let state = state(vec![file(0, &numbered("alpha", 80))]);
        let mut rig = Rig::new(800.0, 600.0);
        let before = shot(&mut rig, &state);
        rig.point(200.0, 200.0);
        let delta = ScrollDelta::Lines { x: 0.0, y: -2.0 };
        let wheel = Event::Mouse(mouse::Event::WheelScrolled { delta });
        let (messages, asks) = rig.send(view(&state), &[wheel]);
        assert_eq!((messages, asks), (vec![Outcome::Changed], true));
        let after = shot(&mut rig, &state);
        assert_ne!(before.pixels(), after.pixels());
        assert!(!after.asks, "at rest nothing asks for frames");
    }

    #[test]
    fn a_tiny_or_empty_map_draws_without_a_panic() {
        let state = state(vec![file(0, PATCH)]);
        {
            let state = &mut *state.borrow_mut();
            let id = shared(&state.cards).id;
            state.cards.fill(id, Size::ZERO);
            state.bodies.reflow(&mut state.cards);
            state.cards.snap();
        }
        shot(&mut Rig::new(800.0, 600.0), &state);
        shot(&mut Rig::new(1.0, 1.0), &state);
    }

    #[test]
    fn card_text_can_be_read_on_what_is_behind_it() {
        let tinted = |tint: Color| {
            let line = composite_over(with_alpha(tint, explore::TINT), explore::CARD);
            composite_over(with_alpha(tint, explore::MARK_TINT), line)
        };
        for behind in [explore::CARD, tinted(explore::ADDED), tinted(explore::REMOVED)] {
            let text = composite_over(role::LABEL, behind);
            assert!(contrast_ratio(text, behind) >= 4.5, "{behind:?}");
        }
        for tint in [explore::ADDED, explore::REMOVED] {
            let line = composite_over(with_alpha(tint, explore::TINT), explore::CARD);
            for text in [explore::FAINT, tint] {
                assert!(contrast_ratio(text, line) >= 4.5, "{text:?} on {line:?}");
            }
        }
        assert!(contrast_ratio(explore::FAINT, explore::CARD) >= 4.5);
        let hunk = composite_over(with_alpha(explore::HUNK, explore::TINT), explore::CARD);
        assert!(contrast_ratio(explore::LINK, hunk) >= 4.5);
        assert!(contrast_ratio(explore::BADGE_TEXT, explore::BADGE) >= 4.5);
    }

    /// Writes the pictures looked at by eye into the folder `EXPLORE_SHOTS` names.
    #[test]
    #[ignore = "writes files; set EXPLORE_SHOTS"]
    fn render_the_cards_to_png() {
        let Some(folder) = std::env::var_os("EXPLORE_SHOTS") else { return };
        let folder = std::path::PathBuf::from(folder);
        let save = |name: &str, state: &RefCell<State>, cursor: Option<(f32, f32)>| {
            let mut rig = Rig::new(1100.0, 620.0);
            if let Some((x, y)) = cursor {
                rig.point(x, y);
            }
            let shot = shot(&mut rig, state);
            image::save_buffer(folder.join(name), shot.pixels(), 1100, 620, image::ColorType::Rgba8)
                .expect("write png");
        };
        let long = format!("{PATCH}\n@@ -90,2 +91,2 @@\n let a = 1;\n+let b = 2;");
        let files = || vec![file(0, &long), file(1, &numbered("second", 30))];
        let act = |state: &RefCell<State>, change: &dyn Fn(&mut State)| {
            let state = &mut *state.borrow_mut();
            change(state);
            state.bodies.reflow(&mut state.cards);
            state.cards.snap();
        };

        let one = state(files());
        save("one-column.png", &one, Some((200.0, 80.0)));
        act(&one, &|state| {
            let id = shared(&state.cards).id;
            state.cards.get_mut(id).expect("card").two = true;
        });
        save("two-columns.png", &one, None);
        act(&one, &|state| {
            let id = shared(&state.cards).id;
            state.cards.pull_out(&key(1), None).expect("pull out");
            state.cards.place(610.0, 0.0, VIEW);
            state.bodies.reflow(&mut state.cards);
            state.cards.get_mut(id).expect("card").two = false;
            state.bodies.get_mut(id).expect("body").label = None;
            state.camera.zoom_to(0.72, Point::ORIGIN);
            state.camera.jump();
        });
        save("pulled-out.png", &one, None);
        act(&one, &|state| {
            state.camera.zoom_to(0.45, Point::ORIGIN);
            state.camera.jump();
        });
        save("summary.png", &one, None);
        let note = state(vec![file(0, PATCH)]);
        act(&note, &|state| {
            state.bodies.sync(&mut state.cards, &|_| SectionText::NoPatch {
                url: "https://github.com/a/b".into(),
            });
        });
        save("no-patch.png", &note, None);
        let dragged = state(files());
        {
            let state = &mut *dragged.borrow_mut();
            let id = shared(&state.cards).id;
            state.bodies.get_mut(id).expect("body").label = Some("Thấy 17 dòng".into());
        }
        save("label.png", &dragged, Some((300.0, 418.0)));
    }
}
