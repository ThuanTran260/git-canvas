//! What the pointer, the keys and the window do with the cards.

use git_canvas_core::{lang, t, tf};
use std::time::{Duration, Instant};

use iced::keyboard::{self, Modifiers};
use iced::mouse::{self, ScrollDelta};
use iced::{window, Event, Point, Rectangle, Size, Vector};

use super::camera::Camera;
use super::card_body::{CardBodies, CardBody, RIM};
use super::cards::{CardId, Cards, Edge, PullError, Stand};
use super::key::Key;

use super::card_zone::{hover, scrollbar, summarised, Scrollbar, Zone};

/// Two presses this close in time and place are a double click.
const DOUBLE_TIME: Duration = Duration::from_millis(400);
const DOUBLE_DISTANCE: f32 = 4.0;
/// A press that moves this far on screen is a drag.
const DRAG_DISTANCE: f32 = 4.0;
/// Rows scrolled by one notch of the wheel.
const NOTCH_ROWS: f32 = 3.0;
/// The divider stays between these, and catches the middle this close to it, in percent.
const SPLIT_MIN: f32 = 20.0;
const SPLIT_MAX: f32 = 80.0;
const SPLIT_CATCH: f32 = 1.5;
/// Where a card dragged out of the shared one stands from the pointer.
const DROP_GRAB: Vector = Vector { x: 60.0, y: 16.0 };

fn too_many() -> &'static str {
    t!(
        "Tối đa 3 thẻ tách ra. File này vẫn ở trong thẻ chung.",
        "Up to 3 separate cards. This file stays in the shared card."
    )
}
fn last_section() -> &'static str {
    t!("Thẻ chung cần ít nhất một file.", "The shared card needs at least one file.")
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
    /// Ask again for what did not load.
    Retry(Key),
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
    Section { id: CardId, key: Key, name: String, from: Point, moved: bool },
    /// The thumb of the scrollbar, held `grab` px below its top.
    Scroll { id: CardId, grab: f32 },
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
    /// What a card says while its frame or divider is dragged.
    label: Option<(CardId, String)>,
    /// Where the pointer was last, in screen px from the map's top-left.
    pointer: Point,
    /// The shared card, while a pulled-out card is held over it.
    over: Option<CardId>,
    /// How the held card stood before it was taken.
    before: Option<(CardId, Stand)>,
}

impl CardDrag {
    /// Whether a press on a card has not been released.
    pub fn is_dragging(&self) -> bool {
        self.held.is_some()
    }

    /// What to say at the bottom of `id`.
    pub fn label(&self, id: CardId) -> Option<&str> {
        self.label.as_ref().filter(|(on, _)| *on == id).map(|(_, text)| text.as_str())
    }

    /// The pointer that goes with what is held.
    pub fn interaction(&self) -> Option<mouse::Interaction> {
        Some(match self.held.as_ref()? {
            Held::Size { edge, .. } => edge_interaction(*edge),
            Held::Split { .. } => mouse::Interaction::ResizingHorizontally,
            Held::Move { .. } | Held::Section { moved: true, .. } => mouse::Interaction::Grabbing,
            Held::Section { .. } | Held::Button { .. } => mouse::Interaction::Pointer,
            Held::Scroll { .. } | Held::Body => mouse::Interaction::Idle,
        })
    }

    /// The card held by its header: drawn over the others, with a deeper shadow.
    pub fn lifted(&self) -> Option<CardId> {
        match self.held {
            Some(Held::Move { id, moved: true, .. }) => Some(id),
            _ => None,
        }
    }

    /// The card that takes the held one when it is let go: drawn with an outline.
    pub fn drop_target(&self) -> Option<CardId> {
        self.over
    }

    /// The name that follows the pointer while a section header is dragged, and where the
    /// pointer is in screen px from the map's top-left.
    pub fn ghost(&self) -> Option<(&str, Point)> {
        match &self.held {
            Some(Held::Section { name, moved: true, .. }) => Some((name, self.pointer)),
            _ => None,
        }
    }
}

/// The pointer over an edge.
pub fn edge_interaction(edge: Edge) -> mouse::Interaction {
    match edge {
        Edge::Right => mouse::Interaction::ResizingHorizontally,
        Edge::Bottom => mouse::Interaction::ResizingVertically,
        Edge::Corner => mouse::Interaction::ResizingDiagonallyDown,
    }
}

/// Takes an event of the map. `at` is the pointer in screen px from the map's top-left, also
/// outside it, `now` when it happens and `view` the size of the map. Keyboard events have to be
/// passed on too, as the wheel needs to know about Ctrl, and `window::Event::Unfocused`, which
/// ends a drag. While a card is filled, the pointer and wheel never reach the map; restoring the
/// camera afterwards is the map's part, by watching `Cards::filled`.
#[allow(clippy::too_many_arguments)]
pub fn handle(
    event: &Event,
    at: Option<Point>,
    now: Instant,
    cards: &mut Cards,
    bodies: &mut CardBodies,
    camera: &Camera,
    view: Size,
    drag: &mut CardDrag,
) -> Outcome {
    Input { cards, bodies, camera, view, drag }.take(now, event, at)
}

/// Ends what is held as if the press had never been, for Esc; `false` when nothing is held.
pub fn cancel(cards: &mut Cards, bodies: &mut CardBodies, drag: &mut CardDrag) -> bool {
    let Some(held) = drag.held.take() else { return false };
    let before = drag.before.take();
    *drag = CardDrag { modifiers: drag.modifiers, focused: drag.focused, ..CardDrag::default() };
    if let Some((id, before)) = before {
        cards.stand(id, before);
    }
    if matches!(held, Held::Size { .. } | Held::Split { .. }) {
        bodies.release(cards);
    }
    true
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
            Event::Window(window::Event::Unfocused) => self.unfocused(),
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
        hover(self.cards, self.bodies, self.camera, self.view, at)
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
        // The text under a held edge is wrapped only where it shows.
        if matches!(self.drag.held, Some(Held::Size { .. } | Held::Split { .. })) {
            return Outcome::Captured;
        }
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

    /// Ends whatever is held, and says whether there was something.
    fn let_go(&mut self) -> Option<Held> {
        self.drag.label = None;
        self.drag.over = None;
        let held = self.drag.held.take();
        if matches!(held, Some(Held::Size { .. } | Held::Split { .. })) {
            self.bodies.release(self.cards);
        }
        held
    }

    /// The release may never come: nothing is pulled out or put back.
    fn unfocused(&mut self) -> Outcome {
        self.drag.pressed = None;
        self.drag.modifiers = Modifiers::empty();
        match self.let_go() {
            Some(_) => Outcome::Changed,
            None => Outcome::Ignored,
        }
    }

    fn press(&mut self, now: Instant, at: Point) -> Outcome {
        self.let_go();
        self.drag.pointer = at;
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
            Zone::Scrollbar => return self.take_bar(id, world.y - rect.y),
            Zone::Header if !card.shared && !card.frame.is_filled() => {
                let grab = rect.position() - world;
                (Held::Move { id, grab, from: at, moved: false }, Outcome::Captured)
            }
            Zone::Section(key) => {
                let body = self.bodies.get(id);
                // A path goes by its file name; a pull request or comment by its whole title.
                let name = body.and_then(|body| body.slot(&key)).map_or("", |slot| {
                    let title = slot.source.title.as_str();
                    let file = title.rsplit('/').next().filter(|_| !slot.source.is_prose());
                    file.unwrap_or(title)
                });
                let name = name.to_string();
                (Held::Section { id, key, name, from: at, moved: false }, Outcome::Captured)
            }
            Zone::Header | Zone::Body => (Held::Body, Outcome::Captured),
            zone => (Held::Button { id, zone }, Outcome::Captured),
        };
        let sized = matches!(held, Held::Size { .. } | Held::Split { .. });
        let split = matches!(held, Held::Split { .. });
        self.drag.before = self.cards.standing(id).map(|stand| (id, stand));
        self.drag.held = Some(held);
        if sized {
            self.say(id, split);
        }
        outcome
    }

    /// Takes the thumb of the scrollbar; a press beside it first brings it under the pointer.
    fn take_bar(&mut self, id: CardId, y: f32) -> Outcome {
        let Some(bar) = self.bar(id) else { return Outcome::Captured };
        let on_thumb = y >= bar.thumb.y && y < bar.thumb.y + bar.thumb.height;
        let grab = if on_thumb { y - bar.thumb.y } else { bar.thumb.height / 2.0 };
        self.drag.held = Some(Held::Scroll { id, grab });
        self.scroll_to(id, bar.scroll_at(y - grab))
    }

    fn bar(&self, id: CardId) -> Option<Scrollbar> {
        scrollbar(self.cards.get(id)?, self.bodies.get(id)?)
    }

    fn scroll_to(&mut self, id: CardId, scroll: f32) -> Outcome {
        let Some(now) = self.cards.get(id).map(|card| card.scroll) else {
            return Outcome::Captured;
        };
        if self.bodies.scroll_by(self.cards, id, scroll - now) {
            Outcome::Changed
        } else {
            Outcome::Captured
        }
    }

    /// Says on the card how the divider splits it, or how many lines it shows.
    fn say(&mut self, id: CardId, split: bool) {
        let Some(card) = self.cards.get(id) else { return };
        let text = if split {
            format!("{} / {}", card.split.round(), (100.0 - card.split).round())
        } else {
            let (height, scroll) = (card.target().height, card.scroll);
            let body = self.bodies.get(id);
            let lines = body.map_or(0, |body: &CardBody| body.lines_at(height, scroll));
            tf!("Thấy {lines} dòng"; "{} shown", lang::plural(lines, "line"))
        };
        self.drag.label = Some((id, text));
    }

    fn moved(&mut self, at: Option<Point>) -> Outcome {
        if let Some(at) = at {
            self.drag.pointer = at;
        }
        let Some(mut held) = self.drag.held.take() else { return self.blocked(false) };
        let outcome = match at {
            Some(at) => self.drag_to(&mut held, at),
            None => Outcome::Captured,
        };
        self.drag.held = Some(held);
        outcome
    }

    fn drag_to(&mut self, held: &mut Held, at: Point) -> Outcome {
        let world = self.camera.to_world(at);
        match held {
            Held::Size { id, edge, grab, from, moved } => {
                let first = !*moved;
                *moved |= at.distance(*from) >= DRAG_DISTANCE;
                if !*moved {
                    return Outcome::Captured;
                }
                let (id, to) = (*id, world + *grab);
                if first {
                    self.bodies.hold(self.cards, id);
                }
                let scale = self.camera.scale();
                let shown = Rectangle::new(
                    self.camera.to_world(Point::ORIGIN),
                    Size::new(self.view.width / scale, self.view.height / scale),
                );
                self.cards.drag_edge(id, *edge, to, shown);
                self.bodies.reflow(self.cards);
                self.say(id, false);
                Outcome::Changed
            }
            Held::Split { id, from, moved } => {
                let first = !*moved;
                *moved |= at.distance(*from) >= DRAG_DISTANCE;
                if !*moved {
                    return Outcome::Captured;
                }
                let id = *id;
                if first {
                    self.bodies.hold(self.cards, id);
                }
                let Some(card) = self.cards.get_mut(id) else { return Outcome::Captured };
                let inner = card.target().width - 2.0 * RIM;
                if inner > 0.0 {
                    let split = (world.x - card.rect().x - RIM) / inner * 100.0;
                    let split = split.clamp(SPLIT_MIN, SPLIT_MAX);
                    let middle = (split - 50.0).abs() < SPLIT_CATCH;
                    card.split = if middle { 50.0 } else { split };
                }
                self.bodies.reflow(self.cards);
                self.say(id, true);
                Outcome::Changed
            }
            Held::Move { id, grab, from, moved } => {
                *moved |= at.distance(*from) >= DRAG_DISTANCE;
                let Some(card) = self.cards.get_mut(*id).filter(|_| *moved) else {
                    return Outcome::Captured;
                };
                card.drag_to(world + *grab);
                self.drag.over = self.shared_at(world);
                Outcome::Changed
            }
            Held::Section { from, moved, .. } => {
                *moved |= at.distance(*from) >= DRAG_DISTANCE;
                // The ghost follows.
                if *moved {
                    Outcome::Changed
                } else {
                    Outcome::Captured
                }
            }
            Held::Scroll { id, grab } => {
                let (id, grab) = (*id, *grab);
                let Some((bar, card)) = self.bar(id).zip(self.cards.get(id)) else {
                    return Outcome::Captured;
                };
                let scroll = bar.scroll_at(world.y - card.rect().y - grab);
                self.scroll_to(id, scroll)
            }
            Held::Button { .. } | Held::Body => Outcome::Captured,
        }
    }

    /// The shared card at `world`.
    fn shared_at(&self, world: Point) -> Option<CardId> {
        let shared = self.cards.all().find(|card| card.shared);
        shared.filter(|card| card.rect().contains(world)).map(|card| card.id)
    }

    fn release(&mut self, at: Option<Point>) -> Outcome {
        let Some(held) = self.let_go() else { return Outcome::Ignored };
        match held {
            Held::Size { moved, .. } | Held::Split { moved, .. } => {
                // A drag is no first half of a double click.
                if moved {
                    self.drag.pressed = None;
                }
                Outcome::Changed
            }
            Held::Move { id, moved: true, .. } => {
                self.drag.pressed = None;
                let world = at.map(|at| self.camera.to_world(at));
                let Some(shared) = world.and_then(|world| self.shared_at(world)) else {
                    return Outcome::Changed;
                };
                self.cards.put_back(id);
                self.look(shared)
            }
            Held::Section { id, key, moved, .. } => {
                if moved {
                    self.drag.pressed = None;
                }
                // A refresh may have taken the file away meanwhile.
                let gone = self.cards.holds(&key) != Some(id);
                let Some(at) = at.filter(|_| !gone) else {
                    return if moved { Outcome::Changed } else { Outcome::Captured };
                };
                if !moved {
                    return self.fold(id, &key);
                }
                let world = self.camera.to_world(at);
                let left = self.cards.get(id).is_some_and(|card| !card.rect().contains(world));
                if left {
                    self.pull_out(&key, Some(world - DROP_GRAB))
                } else {
                    Outcome::Changed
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
            Held::Move { .. } | Held::Scroll { .. } | Held::Body => Outcome::Captured,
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
            Err(PullError::TooMany) => Outcome::Notice(too_many()),
            Err(PullError::LastSection) => Outcome::Notice(last_section()),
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
            Zone::Prev | Zone::Next if !self.cards.get(id).is_some_and(|card| card.steps) => {
                Outcome::Captured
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
            Zone::Copy(key) if self.bodies.can_copy(&key) => Outcome::Copy(key),
            Zone::Open(key) => Outcome::Open(key),
            Zone::Retry(key) => Outcome::Retry(key),
            Zone::Drop(key) => {
                self.cards.drop_key(&key);
                self.reflowed(true)
            }
            Zone::Copy(_)
            | Zone::Header
            | Zone::Divider
            | Zone::Scrollbar
            | Zone::Edge(_)
            | Zone::Section(_)
            | Zone::Body => Outcome::Captured,
        }
    }
}

#[cfg(test)]
#[path = "card_input_tests.rs"]
mod tests;
