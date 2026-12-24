//! Where things are on a card: buttons, grips, the scrollbar, and the order the cards lie in.

use iced::{Point, Rectangle, Size};

use super::camera::Camera;
use super::card_body::{CardBodies, CardBody, Slot, BOTTOM, HEAD, NOTE_ROW, RIM, SEC};
use super::cards::{Card, CardId, Cards, Edge};
use super::key::Key;

/// Body text smaller than this on screen is replaced by a summary.
pub const MIN_TEXT_PX: f32 = 7.0;
/// The header buttons show while their labels are at least this large on screen.
const MIN_BUTTON_PX: f32 = 5.0;
/// Label size in the card and section headers.
pub const LABEL_PX: f32 = 11.0;
/// Widths of the grips inside the right and bottom edges, and of the corner.
const GRIP: f32 = 7.0;
pub const CORNER: f32 = 20.0;
/// How far from the divider the pointer still takes it.
const DIVIDER_REACH: f32 = 7.0;
pub const BUTTON_HEIGHT: f32 = 22.0;
/// Space between header buttons, and right of the last.
const BUTTON_GAP: f32 = 4.0;
const BUTTON_RIGHT: f32 = 8.0;
/// Widths of the scrollbar as it is drawn and as it is taken. It stands left of the right grip.
pub const BAR_WIDTH: f32 = 4.0;
const BAR_REACH: f32 = 8.0;
/// The shortest thumb.
const THUMB_MIN: f32 = 24.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Zone {
    Fill,
    Close,
    Columns,
    Smaller,
    Larger,
    Prev,
    Next,
    PutBack,
    Header,
    Divider,
    Scrollbar,
    Edge(Edge),
    Section(Key),
    PullOut(Key),
    Copy(Key),
    Open(Key),
    /// Under the message of a section that did not load.
    Retry(Key),
    Drop(Key),
    Body,
}

/// Where the buttons of a header stand, right-aligned in `width` at `y`.
fn right_aligned(buttons: Vec<(Zone, f32)>, width: f32, y: f32) -> Vec<(Zone, Rectangle)> {
    let taken: f32 = buttons.iter().map(|(_, wide)| wide + BUTTON_GAP).sum();
    let mut x = width - BUTTON_RIGHT - taken + BUTTON_GAP;
    let place = |(zone, wide)| {
        let rect = Rectangle::new(Point::new(x, y), Size::new(wide, BUTTON_HEIGHT));
        x += wide + BUTTON_GAP;
        (zone, rect)
    };
    buttons.into_iter().map(place).collect()
}

/// How wide the buttons that say a word are.
pub const COLUMNS_WIDTH: f32 = 58.0;
pub const COPY_WIDTH: f32 = 36.0;
pub const SHRINK_WIDTH: f32 = 56.0;

/// The buttons of the card header, with where each is from the card's corner.
pub fn header_buttons(card: &Card) -> Vec<(Zone, Rectangle)> {
    let fill = if card.frame.is_filled() { SHRINK_WIDTH } else { 24.0 };
    let mut buttons = vec![(Zone::Columns, COLUMNS_WIDTH)];
    if card.shared {
        buttons.extend([(Zone::Prev, 22.0), (Zone::Next, 22.0)]);
    }
    buttons.extend([(Zone::Smaller, 26.0), (Zone::Larger, 26.0)]);
    if !card.shared {
        buttons.push((Zone::PutBack, 22.0));
        if let Some(section) = card.sections.first() {
            let key = &section.key;
            buttons.extend([(Zone::Copy(key.clone()), COPY_WIDTH), (Zone::Open(key.clone()), 22.0)]);
        }
    }
    buttons.extend([(Zone::Fill, fill), (Zone::Close, 22.0)]);
    right_aligned(buttons, card.rect().width, (HEAD - BUTTON_HEIGHT) / 2.0)
}

/// The buttons of a section header whose top is `top` px below the card's corner.
pub fn section_buttons(key: &Key, width: f32, top: f32) -> Vec<(Zone, Rectangle)> {
    let buttons = vec![
        (Zone::PullOut(key.clone()), 22.0),
        (Zone::Copy(key.clone()), COPY_WIDTH),
        (Zone::Open(key.clone()), 22.0),
        (Zone::Drop(key.clone()), 22.0),
    ];
    right_aligned(buttons, width, top + (SEC - BUTTON_HEIGHT) / 2.0)
}

/// Whether the card's text is too small on screen to be read.
pub fn summarised(body: &CardBody, scale: f32) -> bool {
    body.text_px * scale < MIN_TEXT_PX
}

/// Whether the header buttons are drawn, and so can be pressed.
pub fn buttons_show(scale: f32) -> bool {
    LABEL_PX * scale >= MIN_BUTTON_PX
}

fn pick(buttons: Vec<(Zone, Rectangle)>, at: Point) -> Option<Zone> {
    buttons.into_iter().find(|(_, rect)| rect.contains(at)).map(|(zone, _)| zone)
}

/// The scrollbar of a card whose content is taller than it, from the card's corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scrollbar {
    pub track: Rectangle,
    pub thumb: Rectangle,
    /// The furthest the content scrolls.
    pub end: f32,
}

impl Scrollbar {
    /// The scroll that puts the top of the thumb at `y`.
    pub fn scroll_at(&self, y: f32) -> f32 {
        let room = self.track.height - self.thumb.height;
        if room <= 0.0 {
            return 0.0;
        }
        ((y - self.track.y) / room).clamp(0.0, 1.0) * self.end
    }
}

pub fn scrollbar(card: &Card, body: &CardBody) -> Option<Scrollbar> {
    let Size { width, height } = card.rect().size();
    let view = CardBody::view_height(height);
    let end = body.height - view;
    // Under what stays at the top, and above the bottom grip.
    let top = HEAD + body.shown(card.scroll).0.first().map_or(0.0, |slot| slot.head);
    let length = height - GRIP - top;
    if end <= 0.5 || length < THUMB_MIN {
        return None;
    }
    let thumb = (length * view / body.height).clamp(THUMB_MIN, length);
    let down = (card.scroll / end).clamp(0.0, 1.0) * (length - thumb);
    let x = width - GRIP - BAR_WIDTH;
    let bar = |y, tall| Rectangle::new(Point::new(x, y), Size::new(BAR_WIDTH, tall));
    Some(Scrollbar { track: bar(top, length), thumb: bar(top + down, thumb), end })
}

/// The button of a section header under `at`.
fn section_button(card: &Card, body: &CardBody, at: Point) -> Option<Zone> {
    let (slots, scroll) = body.shown(card.scroll);
    let y = at.y - HEAD;
    let slot = slots.iter().find(|slot| {
        let top = slot.header_y(scroll);
        y >= top && y < top + SEC
    })?;
    let top = HEAD + slot.header_y(scroll);
    pick(section_buttons(&slot.key, card.rect().width, top), at)
}

/// What is at `at`, in world px from the card's corner, on a map at `scale`.
pub fn zone(card: &Card, body: &CardBody, scale: f32, at: Point) -> Option<Zone> {
    let Size { width, height } = card.rect().size();
    if !(at.x >= 0.0 && at.y >= 0.0 && at.x <= width && at.y <= height) {
        return None;
    }
    let buttons = buttons_show(scale);
    if let Some(zone) = buttons.then(|| pick(header_buttons(card), at)).flatten() {
        return Some(zone);
    }
    let lines = !summarised(body, scale) && at.y >= HEAD && at.y <= height - BOTTOM;
    // A short card's section buttons win over the corner grip under them.
    if lines && card.shared {
        if let Some(zone) = section_button(card, body, at) {
            return Some(zone);
        }
    }
    if !card.frame.is_filled() {
        if at.x >= width - CORNER && at.y >= height - CORNER {
            return Some(Zone::Edge(Edge::Corner));
        }
        if at.x >= width - GRIP && at.y >= HEAD {
            return Some(Zone::Edge(Edge::Right));
        }
        if at.y >= height - GRIP {
            return Some(Zone::Edge(Edge::Bottom));
        }
    }
    if at.y < HEAD {
        return Some(Zone::Header);
    }
    if !lines {
        return Some(Zone::Body);
    }
    let (slots, scroll) = body.shown(card.scroll);
    let y = at.y - HEAD;
    if card.shared {
        let header = slots.iter().find(|slot| {
            let top = slot.header_y(scroll);
            y >= top && y < top + slot.head
        });
        if let Some(slot) = header {
            return Some(Zone::Section(slot.key.clone()));
        }
    } else if slots.first().is_some_and(|slot| y < slot.head) {
        // The path lines of a pulled-out card cover the divider.
        return Some(Zone::Body);
    }
    if scrollbar(card, body).is_some_and(|bar| {
        let from = bar.track.x + BAR_WIDTH - BAR_REACH;
        at.x >= from && at.x < bar.track.x + BAR_WIDTH && at.y >= bar.track.y
    }) {
        return Some(Zone::Scrollbar);
    }
    let divided = card.two && body.shows_columns(card.scroll, height);
    if divided && (at.x - divider_x(card, body)).abs() <= DIVIDER_REACH {
        return Some(Zone::Divider);
    }
    let content = y + scroll;
    let link = slots.iter().find(|slot| {
        let from = slot.top + slot.head + NOTE_ROW;
        let link = !slot.folded && slot.source.link().is_some();
        link && content >= from && content < from + NOTE_ROW
    });
    Some(link.map_or(Zone::Body, link_zone))
}

/// What the line under the note of a section does.
pub fn link_zone(slot: &Slot) -> Zone {
    if slot.source.has_failed() {
        Zone::Retry(slot.key.clone())
    } else {
        Zone::Open(slot.key.clone())
    }
}

/// Where the divider of two columns is, from the card's left.
pub fn divider_x(card: &Card, body: &CardBody) -> f32 {
    RIM + body.column_areas(true, card.split)[1].0
}

/// Cards in the order to draw them: the one held by its header over the others
/// (`CardDrag::lifted`), and the filled one over all.
pub fn stacked(cards: &Cards, lifted: Option<CardId>) -> impl Iterator<Item = &Card> {
    let filled = cards.filled();
    let lifted = lifted.filter(|id| filled != Some(*id));
    let on_top = move |id| filled == Some(id) || lifted == Some(id);
    let others = cards.all().filter(move |card| !on_top(card.id));
    others.chain([lifted, filled].into_iter().flatten().filter_map(|id| cards.get(id)))
}

/// The card and zone under `at`, in screen px from the map's top-left; nothing outside the map,
/// which is `view` large.
pub fn hover(
    cards: &Cards,
    bodies: &CardBodies,
    camera: &Camera,
    view: Size,
    at: Point,
) -> Option<(CardId, Zone)> {
    let inside = at.x >= 0.0 && at.y >= 0.0 && at.x < view.width && at.y < view.height;
    if !inside {
        return None;
    }
    let world = camera.to_world(at);
    let under = stacked(cards, None).filter(|card| card.rect().contains(world)).last()?;
    let local = Point::ORIGIN + (world - under.rect().position());
    let found = zone(under, bodies.get(under.id)?, camera.scale(), local)?;
    Some((under.id, found))
}
