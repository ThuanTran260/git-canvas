//! Where things are on a card, and what the pointer and keys do with them.

use std::time::{Duration, Instant};

use iced::keyboard::{self, Modifiers};
use iced::mouse::{self, ScrollDelta};
use iced::{Event, Point, Rectangle, Size, Vector};

use super::camera::Camera;
use super::card_body::{CardBodies, CardBody, BOTTOM, HEAD, NOTE_ROW, RIM, SEC};
use super::cards::{Card, CardId, Cards, Edge, PullError};
use super::key::Key;

/// Body text smaller than this on screen is replaced by a summary.
pub const MIN_TEXT_PX: f32 = 7.0;
/// The header buttons show while their labels are at least this large on screen.
const MIN_BUTTON_PX: f32 = 5.0;
/// Label size in the card and section headers.
pub const LABEL_PX: f32 = 11.0;
/// Two presses this close in time and place are a double click.
const DOUBLE_TIME: Duration = Duration::from_millis(400);
const DOUBLE_DISTANCE: f32 = 4.0;
/// A press that moves this far on screen is a drag.
const DRAG_DISTANCE: f32 = 4.0;
/// Rows scrolled by one notch of the wheel.
const NOTCH_ROWS: f32 = 3.0;
/// Widths of the grips inside the right and bottom edges, and of the corner.
const GRIP: f32 = 7.0;
pub const CORNER: f32 = 20.0;
/// How far from the divider the pointer still takes it.
const DIVIDER_REACH: f32 = 7.0;
/// The divider stays between these, and catches the middle this close to it, in percent.
const SPLIT_MIN: f32 = 20.0;
const SPLIT_MAX: f32 = 80.0;
const SPLIT_CATCH: f32 = 1.5;
const BUTTON_HEIGHT: f32 = 22.0;
/// Space between header buttons, and right of the last.
const BUTTON_GAP: f32 = 4.0;
const BUTTON_RIGHT: f32 = 8.0;
/// Where a card dragged out of the shared one stands from the pointer.
const DROP_GRAB: Vector = Vector { x: 60.0, y: 16.0 };

const TOO_MANY: &str = "Tối đa 3 thẻ tách ra. File này vẫn ở trong thẻ chung.";
const LAST_SECTION: &str = "Thẻ chung cần ít nhất một file.";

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
    Edge(Edge),
    Section(Key),
    PullOut(Key),
    Copy(Key),
    Open(Key),
    Drop(Key),
    Body,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Not for a card; the map takes it.
    Ignored,
    /// Taken, and nothing to see.
    Captured,
    /// Something changed: sync, place and tick.
    Changed,
    /// ↑ (-1) or ↓ (1): `Cards::step`, then `CardBodies::show` when several files are chosen.
    Step(i32),
    Copy(Key),
    Open(Key),
    Notice(&'static str),
    /// Changed, and this card should be brought into view (at 100% while it is filled).
    Look(CardId),
}

/// What is being dragged.
#[derive(Debug, Clone)]
enum Held {
    Size { id: CardId, edge: Edge, grab: Vector, from: Point, moved: bool },
    Split { id: CardId, from: Point, moved: bool },
    Move { id: CardId, grab: Vector, from: Point, moved: bool },
    Section { id: CardId, key: Key, from: Point, moved: bool },
    Button { id: CardId, zone: Zone },
    Body,
}

/// What the cards remember between events.
#[derive(Debug, Clone, Default)]
pub struct CardDrag {
    held: Option<Held>,
    pressed: Option<(Instant, Point, CardId, Zone)>,
    modifiers: Modifiers,
    /// The last press was on a card, so Ctrl and +/- change the text size.
    focused: bool,
}

impl CardDrag {
    /// Whether a press on a card has not been released.
    pub fn is_dragging(&self) -> bool {
        self.held.is_some()
    }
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

/// The buttons of the card header, with where each is from the card's corner.
pub fn header_buttons(card: &Card) -> Vec<(Zone, Rectangle)> {
    let fill = if card.frame.is_filled() { 56.0 } else { 24.0 };
    let mut buttons = vec![(Zone::Columns, 58.0)];
    if card.shared {
        buttons.extend([(Zone::Prev, 22.0), (Zone::Next, 22.0)]);
    }
    buttons.extend([(Zone::Smaller, 26.0), (Zone::Larger, 26.0)]);
    if !card.shared {
        buttons.push((Zone::PutBack, 22.0));
        if let Some(section) = card.sections.first() {
            let key = &section.key;
            buttons.extend([(Zone::Copy(key.clone()), 36.0), (Zone::Open(key.clone()), 22.0)]);
        }
    }
    buttons.extend([(Zone::Fill, fill), (Zone::Close, 22.0)]);
    right_aligned(buttons, card.rect().width, (HEAD - BUTTON_HEIGHT) / 2.0)
}

/// The buttons of a section header whose top is `top` px below the card's corner.
pub fn section_buttons(key: &Key, width: f32, top: f32) -> Vec<(Zone, Rectangle)> {
    let buttons = vec![
        (Zone::PullOut(key.clone()), 22.0),
        (Zone::Copy(key.clone()), 36.0),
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
    if summarised(body, scale) || at.y > height - BOTTOM {
        return Some(Zone::Body);
    }
    let y = at.y - HEAD;
    for slot in &body.slots {
        let top = slot.header_y(card.scroll);
        if y >= top && y < top + slot.head {
            let found = pick(section_buttons(&slot.key, width, HEAD + top), at);
            return Some(found.unwrap_or_else(|| Zone::Section(slot.key.clone())));
        }
    }
    if card.two && body.has_columns() && (at.x - divider_x(card, body)).abs() <= DIVIDER_REACH {
        return Some(Zone::Divider);
    }
    let content = y + card.scroll;
    let link = body.slots.iter().find(|slot| {
        let from = slot.top + slot.head + NOTE_ROW;
        let note = !slot.folded && slot.source.note().is_some() && slot.source.url().is_some();
        note && content >= from && content < from + NOTE_ROW
    });
    Some(link.map_or(Zone::Body, |slot| Zone::Open(slot.key.clone())))
}

/// Where the divider of two columns is, from the card's left.
pub fn divider_x(card: &Card, body: &CardBody) -> f32 {
    RIM + body.column_areas(true, card.split)[1].0
}

/// Cards in the order to draw them: the filled one last, over the rest.
pub fn stacked(cards: &Cards) -> impl Iterator<Item = &Card> {
    let filled = cards.filled();
    let others = cards.all().filter(move |card| Some(card.id) != filled);
    others.chain(filled.and_then(|id| cards.get(id)))
}

/// The card and zone under `at`, in screen px from the map's top-left.
pub fn hover(
    cards: &Cards,
    bodies: &CardBodies,
    camera: &Camera,
    at: Point,
) -> Option<(CardId, Zone)> {
    let world = camera.to_world(at);
    let under = stacked(cards).filter(|card| card.rect().contains(world)).last()?;
    let local = Point::ORIGIN + (world - under.rect().position());
    let found = zone(under, bodies.get(under.id)?, camera.scale(), local)?;
    Some((under.id, found))
}

/// Takes an event of the map. `at` is the pointer in screen px from the map's top-left, also
/// outside it, and `view` the size of the map. Keyboard events have to be passed on too, as the
/// wheel needs to know about Ctrl. While a card is filled, the pointer and wheel never reach the
/// map; restoring the camera afterwards is the map's part, by watching `Cards::filled`.
pub fn handle(
    event: &Event,
    at: Option<Point>,
    cards: &mut Cards,
    bodies: &mut CardBodies,
    camera: &Camera,
    view: Size,
    drag: &mut CardDrag,
) -> Outcome {
    Input { cards, bodies, camera, view, drag }.take(Instant::now(), event, at)
}

/// What an event is handled with.
struct Input<'a> {
    cards: &'a mut Cards,
    bodies: &'a mut CardBodies,
    camera: &'a Camera,
    view: Size,
    drag: &'a mut CardDrag,
}

impl Input<'_> {
    fn take(&mut self, now: Instant, event: &Event, at: Option<Point>) -> Outcome {
        let at = at.filter(|at| at.x.is_finite() && at.y.is_finite());
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                self.drag.modifiers = *modifiers;
                Outcome::Ignored
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                self.key(key, *modifiers)
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => self.wheel(*delta, at),
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let Some(at) = at else { return Outcome::Ignored };
                if *button == mouse::Button::Left {
                    self.press(now, at)
                } else {
                    self.blocked(self.under(at).is_some())
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => self.moved(at),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => self.release(at),
            _ => Outcome::Ignored,
        }
    }

    /// Whether the map may have an event the cards do nothing with.
    fn blocked(&self, on_card: bool) -> Outcome {
        if on_card || self.cards.filled().is_some() {
            Outcome::Captured
        } else {
            Outcome::Ignored
        }
    }

    fn under(&self, at: Point) -> Option<(CardId, Zone)> {
        hover(self.cards, self.bodies, self.camera, at)
    }

    fn key(&mut self, key: &keyboard::Key, modifiers: Modifiers) -> Outcome {
        let keyboard::Key::Character(text) = key else { return Outcome::Ignored };
        let focused = self.drag.focused && self.cards.all().next().is_some();
        if !(focused && modifiers.command()) {
            return Outcome::Ignored;
        }
        let changed = match text.as_str() {
            "+" | "=" => self.cards.larger(),
            "-" => self.cards.smaller(),
            _ => return Outcome::Ignored,
        };
        self.reflowed(changed)
    }

    fn reflowed(&mut self, changed: bool) -> Outcome {
        if !changed {
            return Outcome::Captured;
        }
        self.bodies.reflow(self.cards);
        Outcome::Changed
    }

    /// Lays out again and asks for `id` to be kept in view.
    fn look(&mut self, id: CardId) -> Outcome {
        self.bodies.reflow(self.cards);
        Outcome::Look(id)
    }

    fn wheel(&mut self, delta: ScrollDelta, at: Option<Point>) -> Outcome {
        let under = at.and_then(|at| self.under(at));
        let filled = self.cards.filled().is_some();
        if self.drag.modifiers.command() {
            return if filled { Outcome::Captured } else { Outcome::Ignored };
        }
        let Some((id, _)) = under else { return self.blocked(false) };
        let scale = self.camera.scale();
        let Some(body) = self.bodies.get(id) else { return Outcome::Captured };
        if summarised(body, scale) {
            return self.blocked(false);
        }
        // Down is positive for the scroll, and negative for the wheel.
        let by = match delta {
            ScrollDelta::Lines { y, .. } => -y * NOTCH_ROWS * body.row_height(),
            ScrollDelta::Pixels { y, .. } => -y / scale,
        };
        if self.bodies.scroll_by(self.cards, id, by) {
            Outcome::Changed
        } else {
            Outcome::Captured
        }
    }

    fn press(&mut self, now: Instant, at: Point) -> Outcome {
        self.drag.held = None;
        let under = self.under(at);
        self.drag.focused = under.is_some();
        let Some((id, zone)) = under else {
            self.drag.pressed = None;
            return self.blocked(false);
        };
        let double = self.drag.pressed.take().is_some_and(|(when, place, card, what)| {
            now.saturating_duration_since(when) <= DOUBLE_TIME
                && place.distance(at) <= DOUBLE_DISTANCE
                && card == id
                && what == zone
        });
        if double {
            match zone {
                Zone::Edge(_) => {
                    self.cards.auto_size(id);
                    return self.look(id);
                }
                Zone::Divider => {
                    if let Some(card) = self.cards.get_mut(id) {
                        card.split = 50.0;
                    }
                    return self.reflowed(true);
                }
                Zone::Header => return self.toggle_fill(id),
                _ => {}
            }
        }
        self.drag.pressed = Some((now, at, id, zone.clone()));
        let world = self.camera.to_world(at);
        let Some(card) = self.cards.get(id) else { return Outcome::Captured };
        let rect = card.rect();
        let (held, outcome) = match zone {
            Zone::Edge(edge) => {
                let corner = rect.position() + Vector::new(rect.width, rect.height);
                let grab = corner - world;
                (Held::Size { id, edge, grab, from: at, moved: false }, Outcome::Changed)
            }
            Zone::Divider => (Held::Split { id, from: at, moved: false }, Outcome::Changed),
            Zone::Header if !card.shared && !card.frame.is_filled() => {
                let grab = rect.position() - world;
                (Held::Move { id, grab, from: at, moved: false }, Outcome::Captured)
            }
            Zone::Section(key) => {
                (Held::Section { id, key, from: at, moved: false }, Outcome::Captured)
            }
            Zone::Header | Zone::Body => (Held::Body, Outcome::Captured),
            zone => (Held::Button { id, zone }, Outcome::Captured),
        };
        if matches!(held, Held::Size { .. } | Held::Split { .. }) {
            self.label(id);
        }
        self.drag.held = Some(held);
        outcome
    }

    /// Says on the card how many lines it shows.
    fn label(&mut self, id: CardId) {
        let Some(height) = self.cards.get(id).map(|card| card.target().height) else { return };
        if let Some(body) = self.bodies.get_mut(id) {
            body.label = Some(format!("Thấy {} dòng", body.visible_lines(height)));
        }
    }

    fn moved(&mut self, at: Option<Point>) -> Outcome {
        let Some(held) = &mut self.drag.held else { return Outcome::Ignored };
        let Some(at) = at else { return Outcome::Captured };
        let world = self.camera.to_world(at);
        match held {
            Held::Size { id, edge, grab, from, moved } => {
                *moved |= at.distance(*from) >= DRAG_DISTANCE;
                if !*moved {
                    return Outcome::Captured;
                }
                let (id, to) = (*id, world + *grab);
                let scale = self.camera.scale();
                let shown = Rectangle::new(
                    self.camera.to_world(Point::ORIGIN),
                    Size::new(self.view.width / scale, self.view.height / scale),
                );
                self.cards.drag_edge(id, *edge, to, shown);
                self.bodies.reflow(self.cards);
                self.label(id);
                Outcome::Changed
            }
            Held::Split { id, from, moved } => {
                *moved |= at.distance(*from) >= DRAG_DISTANCE;
                if !*moved {
                    return Outcome::Captured;
                }
                let id = *id;
                let Some(card) = self.cards.get_mut(id) else { return Outcome::Captured };
                let inner = card.target().width - 2.0 * RIM;
                if inner > 0.0 {
                    let split = (world.x - card.rect().x - RIM) / inner * 100.0;
                    let split = split.clamp(SPLIT_MIN, SPLIT_MAX);
                    let middle = (split - 50.0).abs() < SPLIT_CATCH;
                    card.split = if middle { 50.0 } else { split };
                }
                self.bodies.reflow(self.cards);
                self.label(id);
                Outcome::Changed
            }
            Held::Move { id, grab, from, moved } => {
                *moved |= at.distance(*from) >= DRAG_DISTANCE;
                let Some(card) = self.cards.get_mut(*id).filter(|_| *moved) else {
                    return Outcome::Captured;
                };
                card.drag_to(world + *grab);
                Outcome::Changed
            }
            Held::Section { from, moved, .. } => {
                *moved |= at.distance(*from) >= DRAG_DISTANCE;
                Outcome::Captured
            }
            Held::Button { .. } | Held::Body => Outcome::Captured,
        }
    }

    fn release(&mut self, at: Option<Point>) -> Outcome {
        let Some(held) = self.drag.held.take() else { return Outcome::Ignored };
        match held {
            Held::Size { id, .. } | Held::Split { id, .. } => {
                if let Some(body) = self.bodies.get_mut(id) {
                    body.label = None;
                }
                Outcome::Changed
            }
            Held::Move { id, moved: true, .. } => {
                self.drag.pressed = None;
                let Some(world) = at.map(|at| self.camera.to_world(at)) else {
                    return Outcome::Changed;
                };
                let shared = self.cards.all().find(|card| card.shared);
                let Some(shared) = shared.filter(|card| card.rect().contains(world)) else {
                    return Outcome::Changed;
                };
                let shared = shared.id;
                self.cards.put_back(id);
                self.look(shared)
            }
            Held::Section { id, key, moved, .. } => {
                let Some(at) = at else { return Outcome::Captured };
                if !moved {
                    return self.fold(id, &key);
                }
                self.drag.pressed = None;
                let world = self.camera.to_world(at);
                let left = self.cards.get(id).is_some_and(|card| !card.rect().contains(world));
                if left {
                    self.pull_out(&key, Some(world - DROP_GRAB))
                } else {
                    Outcome::Captured
                }
            }
            Held::Button { id, zone } => {
                let under = at.and_then(|at| self.under(at));
                if under.is_some_and(|(card, what)| card == id && what == zone) {
                    self.act(id, zone)
                } else {
                    Outcome::Captured
                }
            }
            Held::Move { .. } | Held::Body => Outcome::Captured,
        }
    }

    fn fold(&mut self, id: CardId, key: &Key) -> Outcome {
        let section = self.cards.get_mut(id).and_then(|card| {
            card.sections.iter_mut().find(|section| section.key == *key)
        });
        let Some(section) = section else { return Outcome::Captured };
        section.folded = !section.folded;
        self.reflowed(true)
    }

    fn pull_out(&mut self, key: &Key, at: Option<Point>) -> Outcome {
        match self.cards.pull_out(key, at) {
            Ok(id) => self.look(id),
            Err(PullError::TooMany) => Outcome::Notice(TOO_MANY),
            Err(PullError::LastSection) => Outcome::Notice(LAST_SECTION),
        }
    }

    fn toggle_fill(&mut self, id: CardId) -> Outcome {
        if self.cards.filled() == Some(id) {
            self.cards.unfill();
        } else {
            self.cards.fill(id, self.view);
        }
        self.look(id)
    }

    /// What a button does.
    fn act(&mut self, id: CardId, zone: Zone) -> Outcome {
        match zone {
            Zone::Fill => self.toggle_fill(id),
            Zone::Close => {
                self.cards.close(id);
                self.reflowed(true)
            }
            Zone::Columns => {
                if let Some(card) = self.cards.get_mut(id) {
                    card.two = !card.two;
                }
                self.look(id)
            }
            Zone::Larger => {
                if self.cards.larger() {
                    self.look(id)
                } else {
                    Outcome::Captured
                }
            }
            Zone::Smaller => {
                let changed = self.cards.smaller();
                self.reflowed(changed)
            }
            Zone::Prev => Outcome::Step(-1),
            Zone::Next => Outcome::Step(1),
            Zone::PutBack => {
                self.cards.put_back(id);
                let shared = self.cards.all().find(|card| card.shared).map(|card| card.id);
                match shared {
                    Some(shared) => self.look(shared),
                    None => self.reflowed(true),
                }
            }
            Zone::PullOut(key) => self.pull_out(&key, None),
            Zone::Copy(key) => Outcome::Copy(key),
            Zone::Open(key) => Outcome::Open(key),
            Zone::Drop(key) => {
                self.cards.drop_key(&key);
                self.reflowed(true)
            }
            Zone::Header | Zone::Divider | Zone::Edge(_) | Zone::Section(_) | Zone::Body => {
                Outcome::Captured
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::card_body::tests::{file, key, numbered, open, shared, VIEW};
    use super::*;

    struct Map {
        cards: Cards,
        bodies: CardBodies,
        camera: Camera,
        drag: CardDrag,
        now: Instant,
    }

    impl Map {
        fn new(files: usize) -> Self {
            let files = (0..files)
                .map(|n| file(n, &numbered(&format!("t{n}"), 60)))
                .collect();
            let (cards, bodies) = open(files);
            Self {
                cards,
                bodies,
                camera: Camera::new(),
                drag: CardDrag::default(),
                now: Instant::now(),
            }
        }

        fn scaled(mut self, scale: f32) -> Self {
            self.camera.zoom_to(scale, Point::ORIGIN);
            self.camera.jump();
            self
        }

        fn card(&self) -> &Card {
            shared(&self.cards)
        }

        fn id(&self) -> CardId {
            self.card().id
        }

        fn body(&self) -> &CardBody {
            self.bodies.get(self.id()).expect("body")
        }

        /// The screen point of `local`, px from the shared card's corner.
        fn on(&self, local: (f32, f32)) -> Point {
            let corner = self.card().rect().position();
            self.camera.to_screen(corner + Vector::new(local.0, local.1))
        }

        fn zone(&self, x: f32, y: f32) -> Option<Zone> {
            zone(self.card(), self.body(), self.camera.scale(), Point::new(x, y))
        }

        fn send(&mut self, event: Event, at: Option<Point>) -> Outcome {
            let mut input = Input {
                cards: &mut self.cards,
                bodies: &mut self.bodies,
                camera: &self.camera,
                view: VIEW,
                drag: &mut self.drag,
            };
            let outcome = input.take(self.now, &event, at);
            self.cards.snap();
            outcome
        }

        fn press(&mut self, at: Point) -> Outcome {
            self.send(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), Some(at))
        }

        fn release(&mut self, at: Point) -> Outcome {
            self.send(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), Some(at))
        }

        fn moved(&mut self, at: Point) -> Outcome {
            self.send(Event::Mouse(mouse::Event::CursorMoved { position: at }), Some(at))
        }

        /// A click long after the one before.
        fn click(&mut self, at: Point) -> Outcome {
            self.now += Duration::from_secs(1);
            self.press(at);
            self.release(at)
        }

        fn double_click(&mut self, at: Point) -> Outcome {
            self.now += Duration::from_secs(1);
            self.press(at);
            self.release(at);
            self.now += Duration::from_millis(200);
            let outcome = self.press(at);
            self.release(at);
            outcome
        }

        fn drag_from(&mut self, from: Point, to: Point) -> Outcome {
            self.now += Duration::from_secs(1);
            self.press(from);
            self.moved(to);
            self.release(to)
        }

        fn wheel(&mut self, notches: f32, at: Point) -> Outcome {
            let delta = ScrollDelta::Lines { x: 0.0, y: notches };
            self.send(Event::Mouse(mouse::Event::WheelScrolled { delta }), Some(at))
        }

        fn modifiers(&mut self, modifiers: Modifiers) -> Outcome {
            self.send(Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)), None)
        }

        fn button(&self, zone: &Zone) -> Point {
            let found = header_buttons(self.card()).into_iter().find(|(z, _)| z == zone);
            let (_, rect) = found.expect("a header button");
            self.on((rect.center_x(), rect.center_y()))
        }

        /// The middle of a button of the first section's header.
        fn section_button(&self, zone: &Zone) -> Point {
            let buttons = section_buttons(&key(0), self.card().rect().width, HEAD);
            let (_, rect) = buttons.into_iter().find(|(z, _)| z == zone).expect("a button");
            self.on((rect.center_x(), rect.center_y()))
        }

        fn label(&self) -> Option<&str> {
            self.body().label.as_deref()
        }
    }

    fn every_zone(map: &Map) {
        let card = map.card().rect();
        let (w, h) = (card.width, card.height);
        let buttons = [Zone::Columns, Zone::Prev, Zone::Next, Zone::Smaller, Zone::Larger];
        let found: Vec<Zone> = header_buttons(map.card()).iter().map(|(z, _)| z.clone()).collect();
        assert_eq!(found[..5], buttons);
        assert_eq!(found[5..], [Zone::Fill, Zone::Close]);
        for (wanted, rect) in header_buttons(map.card()) {
            assert!(rect.x > 0.0 && rect.x + rect.width < w, "{wanted:?} inside the card");
            assert_eq!(map.zone(rect.center_x(), rect.center_y()), Some(wanted));
        }
        for (wanted, rect) in section_buttons(&key(0), w, HEAD) {
            assert_eq!(map.zone(rect.center_x(), rect.center_y()), Some(wanted));
        }
        assert_eq!(map.zone(20.0, 10.0), Some(Zone::Header));
        assert_eq!(map.zone(20.0, HEAD + 10.0), Some(Zone::Section(key(0))));
        assert_eq!(map.zone(20.0, HEAD + SEC + 10.0), Some(Zone::Body));
        assert_eq!(map.zone(w - 3.0, h / 2.0), Some(Zone::Edge(Edge::Right)));
        assert_eq!(map.zone(w / 2.0, h - 3.0), Some(Zone::Edge(Edge::Bottom)));
        assert_eq!(map.zone(w - 5.0, h - 5.0), Some(Zone::Edge(Edge::Corner)));
        for outside in [(-1.0, 5.0), (5.0, -1.0), (w + 1.0, 5.0), (5.0, h + 1.0)] {
            assert_eq!(map.zone(outside.0, outside.1), None, "{outside:?}");
        }
    }

    #[test]
    fn every_zone_is_at_its_place() {
        let mut map = Map::new(2);
        assert_eq!(map.card().rect().position(), Point::new(650.0, 0.0));
        every_zone(&map);
        assert_eq!(map.zone(map.card().rect().width / 2.0, 100.0), Some(Zone::Body));
        let id = map.id();
        map.cards.get_mut(id).expect("card").two = true;
        map.bodies.reflow(&mut map.cards);
        map.cards.snap();
        let w = map.card().rect().width;
        assert_eq!(map.zone(w / 2.0, 100.0), Some(Zone::Divider));
        assert_eq!(map.zone(w / 2.0, HEAD + 10.0), Some(Zone::Section(key(0))), "headers cover it");
    }

    #[test]
    fn every_zone_is_found_at_50_percent_zoom() {
        let mut map = Map::new(2);
        map.cards.larger();
        map.bodies.reflow(&mut map.cards);
        map.cards.snap();
        // 14 px text shows at 7 px, which is still read.
        let map = map.scaled(0.5);
        every_zone(&map);
        let copy = map.section_button(&Zone::Copy(key(0)));
        assert_eq!(hover(&map.cards, &map.bodies, &map.camera, copy), Some((map.id(), Zone::Copy(key(0)))));
    }

    #[test]
    fn a_summary_has_only_the_frame_and_far_off_no_buttons() {
        let map = Map::new(2).scaled(0.5);
        assert_eq!(map.zone(20.0, HEAD + 10.0), Some(Zone::Body), "no section headers");
        let close = header_buttons(map.card()).pop().expect("close").1;
        assert_eq!(map.zone(close.center_x(), close.center_y()), Some(Zone::Close));
        let map = map.scaled(0.2);
        assert_eq!(map.zone(close.center_x(), close.center_y()), Some(Zone::Header));
    }

    #[test]
    fn the_wheel_scrolls_the_card_and_never_zooms_it() {
        let mut map = Map::new(2);
        let at = map.on((100.0, 100.0));
        assert_eq!(map.wheel(-1.0, at), Outcome::Changed);
        assert_eq!(map.card().scroll, 3.0 * map.body().row_height());
        assert_eq!(map.wheel(1.0, at), Outcome::Changed);
        assert_eq!(map.wheel(1.0, at), Outcome::Captured, "already at the top");
        let pixels = ScrollDelta::Pixels { x: 0.0, y: -30.0 };
        let event = Event::Mouse(mouse::Event::WheelScrolled { delta: pixels });
        map.send(event, Some(at));
        assert_eq!(map.card().scroll, 30.0);
        assert_eq!(map.wheel(-1.0, map.on((-20.0, 100.0))), Outcome::Ignored);
    }

    #[test]
    fn ctrl_and_wheel_goes_to_the_map() {
        let mut map = Map::new(1);
        let at = map.on((100.0, 100.0));
        assert_eq!(map.modifiers(Modifiers::CTRL), Outcome::Ignored);
        assert_eq!(map.wheel(-1.0, at), Outcome::Ignored);
        assert_eq!(map.card().scroll, 0.0);
        map.modifiers(Modifiers::empty());
        assert_eq!(map.wheel(-1.0, at), Outcome::Changed);
    }

    #[test]
    fn the_wheel_over_a_summary_goes_to_the_map() {
        let mut map = Map::new(1).scaled(0.55);
        let at = map.on((100.0, 100.0));
        assert_eq!(map.wheel(-1.0, at), Outcome::Ignored);
        assert_eq!(map.card().scroll, 0.0);
    }

    #[test]
    fn dragging_an_edge_changes_the_size_and_says_how_many_lines_show() {
        let mut map = Map::new(1).scaled(0.8);
        let start = map.card().rect();
        let right = map.on((start.width - 3.0, 100.0));
        map.press(right);
        assert_eq!(map.moved(right + Vector::new(80.0, 40.0)), Outcome::Changed);
        assert_eq!(map.card().rect().width, start.width + 100.0);
        assert_eq!(map.card().rect().height, start.height, "the right edge is width only");
        map.release(right + Vector::new(80.0, 40.0));
        assert_eq!(map.label(), None);

        let size = map.card().rect();
        let corner = map.on((size.width - 5.0, size.height - 5.0));
        map.now += Duration::from_secs(1);
        map.press(corner);
        map.moved(corner + Vector::new(0.0, -100.0 * 0.8));
        assert_eq!(map.card().rect().height, 300.0);
        // 300 - 38 header - 6 - 29 section header is 227 px, rows of 18.6 px.
        assert_eq!(map.label(), Some("Thấy 12 dòng"));
        map.moved(corner + Vector::new(0.0, 100.0 * 0.8));
        assert_eq!(map.label(), Some("Thấy 22 dòng"));
        map.release(corner);
    }

    #[test]
    fn dragging_the_divider_splits_between_20_and_80_and_catches_the_middle() {
        let mut map = Map::new(1);
        let id = map.id();
        map.cards.get_mut(id).expect("card").two = true;
        map.bodies.reflow(&mut map.cards);
        map.cards.snap();
        let width = map.card().rect().width - 2.0 * RIM;
        let at = |map: &Map, percent: f32| map.on((RIM + width * percent / 100.0, 150.0));
        let from = at(&map, 50.0);
        map.press(from);
        assert_eq!(map.moved(at(&map, 30.0)), Outcome::Changed);
        assert!((map.card().split - 30.0).abs() < 0.01);
        assert_eq!(map.label(), Some("Thấy 17 dòng"));
        map.moved(at(&map, 51.0));
        assert_eq!(map.card().split, 50.0);
        map.moved(at(&map, 3.0));
        assert_eq!(map.card().split, 20.0);
        map.moved(at(&map, 99.0));
        assert_eq!(map.card().split, 80.0);
        map.release(at(&map, 99.0));
        assert_eq!(map.label(), None);

        let split = at(&map, 80.0);
        assert_eq!(map.double_click(split), Outcome::Changed);
        assert_eq!(map.card().split, 50.0);
    }

    #[test]
    fn a_click_that_trembles_changes_no_size_and_no_split() {
        let mut map = Map::new(1);
        let id = map.id();
        map.cards.get_mut(id).expect("card").two = true;
        map.bodies.reflow(&mut map.cards);
        map.cards.snap();
        let start = map.card().rect();
        let edge = map.on((start.width - 3.0, 100.0));
        map.drag_from(edge, edge + Vector::new(2.0, 1.0));
        assert_eq!(map.card().rect(), start);
        let divider = map.on((start.width / 2.0 + 5.0, 150.0));
        map.drag_from(divider, divider + Vector::new(2.0, 1.0));
        assert_eq!(map.card().split, 50.0);
    }

    #[test]
    fn a_card_without_a_diff_has_no_divider() {
        let mut map = Map::new(1);
        let id = map.id();
        map.cards.get_mut(id).expect("card").two = true;
        map.bodies.sync(&mut map.cards, &|_| super::super::card_body::SectionText::Prose {
            title: "a comment".into(),
            text: "text".into(),
            url: String::new(),
        });
        map.cards.snap();
        let middle = map.card().rect().width / 2.0;
        assert_eq!(map.zone(middle, HEAD + SEC + 5.0), Some(Zone::Body));
    }

    #[test]
    fn a_double_click_on_an_edge_returns_to_the_automatic_size() {
        let mut map = Map::new(1);
        let start = map.card().rect();
        let right = map.on((start.width - 3.0, 100.0));
        map.drag_from(right, right + Vector::new(200.0, 0.0));
        let edge = map.on((map.card().rect().width - 3.0, 100.0));
        assert_eq!(map.double_click(edge), Outcome::Look(map.id()));
        assert_eq!(map.card().rect().width, start.width);
    }

    #[test]
    fn a_double_click_on_the_header_fills_and_restores() {
        let mut map = Map::new(1);
        let start = map.card().rect();
        assert_eq!(map.double_click(map.on((20.0, 10.0))), Outcome::Look(map.id()));
        assert_eq!(map.cards.filled(), Some(map.id()));
        assert_eq!(map.card().rect().size(), Size::new(VIEW.width - 20.0, VIEW.height - 20.0));
        // No grips while filled, and the rest of the map is out of reach.
        assert_eq!(map.zone(map.card().rect().width - 3.0, 100.0), Some(Zone::Body));
        let outside = map.on((-30.0, 100.0));
        assert_eq!(map.press(outside), Outcome::Captured);
        map.release(outside);
        assert_eq!(map.wheel(-1.0, outside), Outcome::Captured);
        assert_eq!(map.double_click(map.on((20.0, 10.0))), Outcome::Look(map.id()));
        assert_eq!(map.cards.filled(), None);
        assert_eq!(map.card().rect(), start);
    }

    #[test]
    fn two_presses_far_apart_in_time_or_place_are_not_a_double_click() {
        for (wait, shift) in [(401, 0.0), (100, 5.0)] {
            let mut map = Map::new(1);
            let at = map.on((20.0, 10.0));
            map.click(at);
            map.now += Duration::from_millis(wait);
            map.press(at + Vector::new(shift, 0.0));
            assert_eq!(map.cards.filled(), None, "{wait} {shift}");
        }
        let mut map = Map::new(1);
        let at = map.on((20.0, 10.0));
        map.click(at);
        map.now += Duration::from_millis(400);
        map.press(at + Vector::new(4.0, 0.0));
        assert!(map.cards.filled().is_some());
    }

    #[test]
    fn header_buttons_act_when_released_on_them() {
        let mut map = Map::new(2);
        let id = map.id();
        assert_eq!(map.click(map.button(&Zone::Columns)), Outcome::Look(id));
        assert!(map.card().two);
        assert_eq!(map.click(map.button(&Zone::Larger)), Outcome::Look(id));
        assert_eq!(map.cards.text_px(), 14.0);
        assert_eq!(map.body().text_px, 14.0);
        assert_eq!(map.click(map.button(&Zone::Smaller)), Outcome::Changed);
        map.click(map.button(&Zone::Smaller));
        assert_eq!(map.click(map.button(&Zone::Smaller)), Outcome::Captured, "at 10 px");
        assert_eq!(map.click(map.button(&Zone::Prev)), Outcome::Step(-1));
        assert_eq!(map.click(map.button(&Zone::Next)), Outcome::Step(1));
        assert_eq!(map.click(map.button(&Zone::Fill)), Outcome::Look(id));
        assert_eq!(map.cards.filled(), Some(id));
        map.click(map.button(&Zone::Fill));
        assert_eq!(map.cards.filled(), None);
        // Released somewhere else, nothing happens.
        map.press(map.button(&Zone::Close));
        map.release(map.on((100.0, 100.0)));
        assert!(map.cards.get(id).is_some());
        assert_eq!(map.click(map.button(&Zone::Close)), Outcome::Changed);
        assert!(map.cards.get(id).is_none());
        assert!(map.bodies.get(id).is_none());
    }

    #[test]
    fn section_buttons_copy_open_drop_and_pull_out() {
        let mut map = Map::new(2);
        let copy = map.section_button(&Zone::Copy(key(0)));
        assert_eq!(map.click(copy), Outcome::Copy(key(0)));
        let open_it = map.section_button(&Zone::Open(key(0)));
        assert_eq!(map.click(open_it), Outcome::Open(key(0)));
        let pull = map.section_button(&Zone::PullOut(key(0)));
        let Outcome::Look(out) = map.click(pull) else { panic!("pulled out") };
        assert_eq!(map.cards.holds(&key(0)), Some(out));
        assert!(map.bodies.get(out).is_some(), "laid out at once");
        // The map lines the new card up, out of the way.
        map.cards.place(610.0, 0.0, VIEW);
        map.cards.snap();
        let drop = map.section_button(&Zone::Drop(key(0)));
        let last = map.section_button(&Zone::PullOut(key(0)));
        // The first section is now the other file, the last one.
        assert_eq!(map.click(last), Outcome::Notice(LAST_SECTION));
        assert_eq!(map.click(drop), Outcome::Changed);
        assert_eq!(map.cards.holds(&key(1)), None);
    }

    #[test]
    fn a_click_on_a_section_header_folds_it() {
        let mut map = Map::new(2);
        let header = map.on((20.0, HEAD + 10.0));
        assert_eq!(map.click(header), Outcome::Changed);
        assert!(map.card().sections[0].folded);
        assert_eq!(map.body().slots[1].top, SEC);
        map.click(header);
        assert!(!map.card().sections[0].folded);
    }

    #[test]
    fn dragging_a_section_header_out_of_the_card_pulls_it_out() {
        let mut map = Map::new(2);
        let header = map.on((20.0, HEAD + 10.0));
        let inside = map.on((200.0, 200.0));
        assert_eq!(map.drag_from(header, inside), Outcome::Captured);
        assert_eq!(map.cards.all().count(), 1);
        assert!(!map.card().sections[0].folded, "a drag folds nothing");

        let outside = map.on((-300.0, 200.0));
        let Outcome::Look(out) = map.drag_from(header, outside) else { panic!("pulled out") };
        let card = map.cards.get(out).expect("card");
        assert_eq!(card.rect().position(), Point::new(650.0 - 300.0 - 60.0, 200.0 - 16.0));
        assert!(card.moved);
    }

    #[test]
    fn a_fourth_card_is_refused_with_a_word() {
        let mut map = Map::new(5);
        for n in 0..3 {
            map.cards.pull_out(&key(n), None).expect("pull out");
        }
        map.cards.place(610.0, 0.0, VIEW);
        map.bodies.reflow(&mut map.cards);
        map.cards.snap();
        let header = map.on((20.0, HEAD + 10.0));
        let outside = map.on((-300.0, 200.0));
        assert_eq!(map.drag_from(header, outside), Outcome::Notice(TOO_MANY));
    }

    #[test]
    fn a_pulled_out_card_moves_by_its_header_and_returns_when_dropped_on_the_shared_one() {
        let mut map = Map::new(2);
        let out = map.cards.pull_out(&key(1), Some(Point::new(0.0, 500.0))).expect("pull out");
        map.bodies.reflow(&mut map.cards);
        map.cards.snap();
        let held = Point::new(10.0, 510.0);
        map.drag_from(held, held + Vector::new(30.0, 40.0));
        assert_eq!(map.cards.get(out).expect("card").rect().position(), Point::new(30.0, 540.0));
        let held = Point::new(40.0, 550.0);
        let onto = map.on((100.0, 100.0));
        assert_eq!(map.drag_from(held, onto), Outcome::Look(map.id()));
        assert!(map.cards.get(out).is_none());
        assert_eq!(map.cards.holds(&key(1)), Some(map.id()));
    }

    #[test]
    fn ctrl_and_plus_or_minus_size_the_text_of_a_focused_card() {
        let mut map = Map::new(1);
        let plus = |text: &str| {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Character(text.into()),
                modified_key: keyboard::Key::Character(text.into()),
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers: Modifiers::CTRL,
                text: None,
                repeat: false,
            })
        };
        assert_eq!(map.send(plus("+"), None), Outcome::Ignored, "no card focused");
        map.click(map.on((100.0, 100.0)));
        assert_eq!(map.send(plus("="), None), Outcome::Changed);
        assert_eq!(map.cards.text_px(), 14.0);
        assert_eq!(map.send(plus("-"), None), Outcome::Changed);
        assert_eq!(map.cards.text_px(), 12.0);
        map.click(map.on((-50.0, 100.0)));
        assert_eq!(map.send(plus("+"), None), Outcome::Ignored);
    }

    #[test]
    fn nothing_breaks_on_a_map_without_size() {
        let mut map = Map::new(1);
        let id = map.id();
        map.cards.fill(id, Size::ZERO);
        map.bodies.reflow(&mut map.cards);
        map.cards.snap();
        let at = map.on((0.0, 0.0));
        map.wheel(-1.0, at);
        map.press(at);
        map.moved(at + Vector::new(f32::NAN, 5.0));
        map.release(at);
        assert!(map.card().scroll.is_finite());
    }

}
