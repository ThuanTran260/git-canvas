//! A widget around the Explore view that plays the script on it: it sends the mouse events the
//! view would get from a person, and sets the scene between phases. The real mouse and keys do
//! not reach the view.

use std::cell::{Cell, RefCell};
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Tree as WidgetTree, Widget};
use iced::advanced::{mouse, renderer, Clipboard, Shell};
use iced::window::{self, RedrawRequest};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use super::script::{csv, Bench, Phase, Phases, Run, Step, REST_GRACE_SECS};
use super::{chosen, Explore, Message};
use crate::explore::card_zone::divider_x;

/// The zoom phases go out to the first scale and in to the second, and back.
const MAP_ZOOM: (f32, f32) = (0.1, 2.9);
const CARD_ZOOM: (f32, f32) = (0.25, 2.0);
/// The wheel factor of the map per line, to turn a scale into lines.
const WHEEL_STEP: f32 = 1.2;
/// The pointer circles this far from the middle while it pans, once in this many seconds.
const PAN_RADIUS: f32 = 220.0;
const PAN_TURN_SECS: f32 = 2.0;
/// World px of the long file that go by in a second.
const SCROLL_SPEED: f32 = 6000.0;
/// A drag of a card's edge or divider is let go after this long, and taken up again while there
/// is time to let it go once more inside the phase. The pointer is back where it began then.
const DRAG_SECS: f32 = 1.5;
/// How far the corner and the divider travel from where they were taken: screen px, and a share
/// of the card's width.
const CORNER_TRAVEL: Vector = Vector { x: 160.0, y: 100.0 };
const DIVIDER_TRAVEL: f32 = 0.25;
/// Software presents do not wait for the display, so its frames are spaced by this.
const SOFTWARE_PACE: Duration = Duration::from_millis(5);

/// A button that is down.
struct Held {
    /// Where it went down, and when in the phase.
    from: Point,
    since: f32,
}

/// What the driver keeps between frames.
#[derive(Default)]
pub struct Drive {
    pub bench: Bench,
    software: bool,
    held: Option<Held>,
    /// Where the pointer is, in px from the view's corner.
    pointer: Point,
    /// The scale a zoom starts from, and where its wheel turns.
    from_scale: f32,
    anchor: Point,
    drew_ms: Cell<f32>,
    /// The camera and the cards as the frame before left them.
    seen: Vec<f32>,
}

/// The events one frame sends, each with the place of the pointer.
type Sent = Vec<(Point, Event)>;

impl Drive {
    pub fn new(software: bool) -> Self {
        Self { software, ..Self::default() }
    }

    fn mouse(&mut self, out: &mut Sent, event: mouse::Event) {
        out.push((self.pointer, Event::Mouse(event)));
    }

    fn move_to(&mut self, out: &mut Sent, to: Point) {
        self.pointer = to;
        self.mouse(out, mouse::Event::CursorMoved { position: to });
    }

    fn press(&mut self, out: &mut Sent, at: Point, since: f32) {
        self.move_to(out, at);
        self.mouse(out, mouse::Event::ButtonPressed(mouse::Button::Left));
        self.held = Some(Held { from: at, since });
    }

    fn release(&mut self, out: &mut Sent) {
        if self.held.take().is_some() {
            self.mouse(out, mouse::Event::ButtonReleased(mouse::Button::Left));
        }
    }

    /// Sets the scene of `phase`; `true` when the view must be built anew for it.
    fn enter(&mut self, explore: &Explore, phase: Phase, view: Size, out: &mut Sent) -> bool {
        let keys = chosen(&explore.tree);
        let mut state = explore.state.borrow_mut();
        let state = &mut *state;
        self.from_scale = state.scale();
        self.anchor = Point::new(view.width / 2.0, view.height / 2.0);
        let Some(long) = keys.first() else { return false };
        match phase {
            Phase::OpenCards => {
                for key in &keys {
                    state.cards.toggle(key.clone());
                }
                state.sync_cards(&explore.tree, explore);
                for key in &keys[1..] {
                    // Four are fewer than the cards there is room for.
                    let _ = state.cards.pull_out(key, None);
                }
                state.sync_cards(&explore.tree, explore);
                state.cards.snap();
                let cards = state.cards.all().map(|card| card.target());
                if let Some(all) = cards.reduce(|all, card| all.union(&card)) {
                    state.camera.fit(all.expand(all.width / 8.0), view, 1.0);
                    state.camera.jump();
                }
            }
            Phase::CardZoom => {
                // The wheel over a card would scroll it, so it turns over bare map.
                if let Some(at) = bare(state, view) {
                    self.anchor = at;
                }
                return false;
            }
            Phase::OpenFill => {
                let Some(id) = state.cards.holds(long) else { return false };
                if let Some(card) = state.cards.get_mut(id) {
                    card.two = true;
                }
                state.bodies.reflow(&mut state.cards);
                state.cards.snap();
                let Some(rect) = state.cards.get(id).map(|card| card.target()) else {
                    return false;
                };
                state.camera.fit(rect.expand(rect.width / 8.0), view, 1.0);
                state.camera.jump();
                // A double click on the header fills the card, as a person does it.
                let header = state.camera.to_screen(rect.position() + Vector::new(40.0, 12.0));
                for _ in 0..2 {
                    self.press(out, header, 0.0);
                    self.release(out);
                }
            }
            Phase::OpenFrame | Phase::OpenDivider => {
                state.unfill();
                state.cards.snap();
                let card = state.cards.holds(long).and_then(|id| state.cards.get(id));
                if let Some(rect) = card.map(|card| card.target()) {
                    // Room around it for the corner to travel.
                    state.camera.fit(rect.expand(rect.width / 4.0), view, 1.0);
                    state.camera.jump();
                }
            }
            _ => return false,
        }
        true
    }

    /// What the script has the pointer do in this frame.
    fn gesture(&mut self, explore: &Explore, step: Step, view: Size, out: &mut Sent) {
        let middle = Point::new(view.width / 2.0, view.height / 2.0);
        let Step { phase, t, dt, .. } = step;
        match phase {
            Phase::ZoomCold | Phase::ZoomWarm | Phase::CardZoom => {
                let range = if phase == Phase::CardZoom { CARD_ZOOM } else { MAP_ZOOM };
                let at = |t: f32| wave(self.from_scale, range, t / phase.secs());
                let y = (at(t) / at((t - dt).max(0.0))).ln() / WHEEL_STEP.ln();
                self.move_to(out, self.anchor);
                let delta = mouse::ScrollDelta::Lines { x: 0.0, y };
                self.mouse(out, mouse::Event::WheelScrolled { delta });
            }
            Phase::Pan => {
                let turn = TAU * t / PAN_TURN_SECS;
                let at = middle + Vector::new(turn.cos(), turn.sin()) * PAN_RADIUS;
                match self.held {
                    Some(_) => self.move_to(out, at),
                    None => self.press(out, at, t),
                }
            }
            Phase::CardScroll => {
                let down = if t < phase.secs() / 2.0 { 1.0 } else { -1.0 };
                let y = -down * SCROLL_SPEED * dt * explore.state.borrow().scale();
                self.move_to(out, middle);
                let delta = mouse::ScrollDelta::Pixels { x: 0.0, y };
                self.mouse(out, mouse::Event::WheelScrolled { delta });
            }
            Phase::FrameDrag | Phase::DividerDrag => {
                let Some(held) = &self.held else {
                    let in_time = t + DRAG_SECS < phase.secs();
                    if let Some(at) = handle(explore, phase).filter(|_| in_time) {
                        self.press(out, at, t);
                    }
                    return;
                };
                let (from, age) = (held.from, t - held.since);
                let swing = (TAU * age).sin();
                let travel = if phase == Phase::FrameDrag {
                    CORNER_TRAVEL
                } else {
                    Vector::new(card_width(explore) * DIVIDER_TRAVEL, 0.0)
                };
                self.move_to(out, from + travel * swing);
                if age >= DRAG_SECS {
                    self.release(out);
                }
            }
            _ => {}
        }
    }
}

/// The scale `u` of the way through a zoom: out to `low`, in to `high` and back to `from`.
fn wave(from: f32, (low, high): (f32, f32), u: f32) -> f32 {
    let stops = [(0.0, from), (0.25, low), (0.75, high), (1.0, from)];
    let u = u.clamp(0.0, 1.0);
    let after = stops.iter().position(|&(at, _)| at >= u).unwrap_or(3).max(1);
    let ((a, x), (b, y)) = (stops[after - 1], stops[after]);
    x * (y / x).powf((u - a) / (b - a))
}

/// A point of the view with no card under it, away from the controls; the nearest to the
/// middle.
fn bare(state: &crate::explore::state::MapState, view: Size) -> Option<Point> {
    let middle = Point::new(view.width / 2.0, view.height / 2.0);
    let steps = |length: f32| (1..(length / 20.0) as u32).map(|step| step as f32 * 20.0);
    steps(view.width - 100.0)
        .flat_map(|x| steps(view.height - 100.0).map(move |y| Point::new(x, y)))
        .filter(|at| at.x > 260.0 && at.y > 80.0 && state.card_at(*at).is_none())
        .min_by(|a, b| a.distance(middle).total_cmp(&b.distance(middle)))
}

/// Where the long card's corner or divider is on screen.
fn handle(explore: &Explore, phase: Phase) -> Option<Point> {
    let long = chosen(&explore.tree).into_iter().next()?;
    let state = explore.state.borrow();
    let id = state.cards.holds(&long)?;
    let (card, body) = (state.cards.get(id)?, state.bodies.get(id)?);
    let rect = card.rect();
    Some(if phase == Phase::FrameDrag {
        let corner = state.camera.to_screen(rect.position() + Vector::new(rect.width, rect.height));
        corner - Vector::new(2.0, 2.0)
    } else {
        let x = rect.x + divider_x(card, body);
        state.camera.to_screen(Point::new(x, rect.center_y()))
    })
}

/// The long card's width on screen.
fn card_width(explore: &Explore) -> f32 {
    let long = chosen(&explore.tree).into_iter().next();
    let state = explore.state.borrow();
    let card = long.and_then(|long| state.cards.holds(&long)).and_then(|id| state.cards.get(id));
    card.map_or(0.0, |card| card.rect().width * state.scale())
}

/// What `phase` drives, as it is now: the scale of a zoom, where the pan has the map, the
/// scroll, the width of the card or the place of its divider.
fn probe(explore: &Explore, phase: Phase) -> Option<f32> {
    let long = chosen(&explore.tree).into_iter().next()?;
    let state = explore.state.borrow();
    let card = || state.cards.holds(&long).and_then(|id| state.cards.get(id));
    match phase {
        Phase::ZoomCold | Phase::ZoomWarm | Phase::CardZoom => Some(state.scale()),
        Phase::Pan => Some(state.camera.to_screen(Point::ORIGIN).x),
        Phase::CardScroll => card().map(|card| card.scroll),
        Phase::FrameDrag => card().map(|card| card.rect().width),
        Phase::DividerDrag => card().map(|card| card.split),
        _ => None,
    }
}

/// All that a frame can change: the camera, and of each card its frame, scroll and columns.
fn scene(explore: &Explore) -> Vec<f32> {
    let state = explore.state.borrow();
    let corner = state.camera.to_screen(Point::ORIGIN);
    let mut scene = vec![corner.x, corner.y, state.scale()];
    for card in state.cards.all() {
        let rect = card.rect();
        let two = f32::from(u8::from(card.two));
        scene.extend([rect.x, rect.y, rect.width, rect.height, card.scroll, card.split, two]);
    }
    scene
}

/// When the driver wants the next frame.
pub(crate) fn pace<P: Phases>(software: bool, phase: P, now: Instant, ends: Instant) -> RedrawRequest {
    match phase {
        _ if phase == P::DONE => RedrawRequest::Wait,
        _ if phase == P::REST => RedrawRequest::At(ends),
        _ if software => RedrawRequest::At(now + SOFTWARE_PACE),
        // The GPU presents at the display's pace.
        _ => RedrawRequest::NextFrame,
    }
}

/// [`pace`] at rest, where the frames the view asks for are let through.
pub(crate) fn rest_pace(
    software: bool,
    asked: RedrawRequest,
    now: Instant,
    ends: Instant,
) -> RedrawRequest {
    // The earlier of two requests is the lesser one, and "none" is the last of all.
    let spaced = if software { asked.max(RedrawRequest::At(now + SOFTWARE_PACE)) } else { asked };
    let spaced = if asked == RedrawRequest::Wait { asked } else { spaced };
    spaced.min(RedrawRequest::At(ends))
}

/// `view` with the script played on it.
pub(super) fn driver<'a>(
    view: Element<'a, Message, Theme, Renderer>,
    explore: &'a Explore,
    drive: &'a RefCell<Drive>,
    backend: &'static str,
) -> Element<'a, Message, Theme, Renderer> {
    Element::new(Driver { view, explore, drive, backend })
}

struct Driver<'a> {
    view: Element<'a, Message, Theme, Renderer>,
    explore: &'a Explore,
    drive: &'a RefCell<Drive>,
    backend: &'static str,
}

/// What an event is handed on with.
struct Onward<'a, 'b> {
    tree: &'a mut WidgetTree,
    layout: Layout<'a>,
    renderer: &'a Renderer,
    clipboard: &'a mut dyn Clipboard,
    shell: &'a mut Shell<'b, Message>,
    viewport: &'a Rectangle,
}

impl Driver<'_> {
    /// Hands an event to the view and passes on what it published. What it asks of the frames
    /// is returned instead: the driver sets the pace.
    fn forward(&mut self, on: &mut Onward<'_, '_>, event: &Event, cursor: mouse::Cursor) -> RedrawRequest {
        let mut messages = Vec::new();
        let mut own = Shell::new(&mut messages);
        self.view.as_widget_mut().update(
            &mut on.tree.children[0],
            event,
            on.layout,
            cursor,
            on.renderer,
            on.clipboard,
            &mut own,
            on.viewport,
        );
        let asks = own.redraw_request();
        let (layout, widgets) = (own.is_layout_invalid(), own.are_widgets_invalid());
        if layout {
            on.shell.invalidate_layout();
        }
        if widgets {
            on.shell.invalidate_widgets();
        }
        for message in messages {
            on.shell.publish(message);
        }
        asks
    }

    fn frame(&mut self, on: &mut Onward<'_, '_>, event: &Event, now: Instant) {
        let bounds = on.layout.bounds();
        let corner = bounds.position() - Point::ORIGIN;
        let size = bounds.size();
        let mut drive = self.drive.borrow_mut();
        let drew = drive.drew_ms.get();
        // `None` when iced hands the same frame out again after a message.
        let step = drive.bench.frame(now, drew);
        let mut sent = Vec::new();
        if let Some(step) = step {
            if step.phase == Phase::Done {
                if step.left.is_some() {
                    let run = Run {
                        backend: self.backend,
                        width: on.viewport.width,
                        height: on.viewport.height,
                    };
                    on.shell.publish(Message::Benched(csv(&run, &drive.bench.rows())));
                }
                return;
            }
            if step.left.is_some() {
                drive.release(&mut sent);
                if drive.enter(self.explore, step.phase, size, &mut sent) {
                    on.shell.publish(Message::Rebuild);
                }
                if step.phase == Phase::Rest {
                    on.shell.publish(Message::Rest);
                }
            }
            drive.gesture(self.explore, step, size, &mut sent);
        }
        let pointer = mouse::Cursor::Available(drive.pointer + corner);
        let (software, phase, ends) = (drive.software, drive.bench.phase, drive.bench.ends());
        // The view borrows the map state, which the driver must not hold meanwhile.
        drop(drive);
        for (at, event) in sent {
            let event = match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    Event::Mouse(mouse::Event::CursorMoved { position: position + corner })
                }
                event => event,
            };
            // Its redraw requests give way to the pace below.
            let _ = self.forward(on, &event, mouse::Cursor::Available(at + corner));
        }
        let asks = self.forward(on, event, pointer);
        if let Some(step) = step {
            let value = probe(self.explore, step.phase);
            let scene = scene(self.explore);
            let mut drive = self.drive.borrow_mut();
            drive.bench.note(value);
            if drive.seen != scene {
                drive.seen = scene;
                drive.bench.changed();
            }
        }
        if let Some(step) = step {
            if step.phase == Phase::Rest && step.t >= REST_GRACE_SECS && asks != RedrawRequest::Wait {
                self.drive.borrow_mut().bench.rest_requests += 1;
            }
        }
        if let Some(ends) = ends {
            on.shell.request_redraw_at(match phase {
                Phase::Rest => rest_pace(software, asks, now, ends),
                _ => pace(software, phase, now, ends),
            });
        }
    }
}

impl Widget<Message, Theme, Renderer> for Driver<'_> {
    fn children(&self) -> Vec<WidgetTree> {
        vec![WidgetTree::new(&self.view)]
    }

    fn diff(&self, tree: &mut WidgetTree) {
        tree.diff_children(std::slice::from_ref(&self.view));
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut WidgetTree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let view = self.view.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(view.size(), vec![view])
    }

    fn update(
        &mut self,
        tree: &mut WidgetTree,
        event: &Event,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let Some(layout) = layout.children().next() else { return };
        let mut on = Onward { tree, layout, renderer, clipboard, shell, viewport };
        match event {
            // The person's own pointer and keys are not part of the script.
            Event::Mouse(_) | Event::Keyboard(_) | Event::Touch(_) => {}
            // Nor is the end of a drag that a lost focus brings; the rows say it was lost.
            Event::Window(window::Event::Focused) => self.drive.borrow_mut().bench.focus(true),
            Event::Window(window::Event::Unfocused) => self.drive.borrow_mut().bench.focus(false),
            Event::Window(window::Event::RedrawRequested(now)) => self.frame(&mut on, event, *now),
            _ => {
                let asks = self.forward(&mut on, event, mouse::Cursor::Unavailable);
                on.shell.request_redraw_at(asks);
            }
        }
    }

    fn draw(
        &self,
        tree: &WidgetTree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(layout) = layout.children().next() else { return };
        let drive = self.drive.borrow();
        let corner = layout.bounds().position() - Point::ORIGIN;
        let cursor = mouse::Cursor::Available(drive.pointer + corner);
        let from = Instant::now();
        self.view.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        drive.drew_ms.set(from.elapsed().as_secs_f32() * 1000.0);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use iced::{mouse, window, Event};

    use super::super::script::HEADER;
    use super::super::{chosen, sample_explore};
    use super::*;
    use crate::explore::ViewProps;
    use crate::widgets::test_rig::Rig;

    /// The map as one frame left it.
    #[derive(Debug, Clone, Copy)]
    struct Seen {
        phase: Phase,
        scale: f32,
        corner: Point,
        cards: usize,
        pulled: usize,
        filled: bool,
        two: bool,
        scroll: f32,
        other_scroll: f32,
        width: f32,
        split: f32,
        held: bool,
    }

    struct Played {
        seen: Vec<Seen>,
        csv: String,
        rest_requests: usize,
        loading: usize,
    }

    fn view<'a>(explore: &'a Explore, drive: &'a RefCell<Drive>) -> Element<'a, Message> {
        let view = explore.view(ViewProps {
            still: false,
            awake: true,
            has_account: true,
            on_sign_in: Message::Rebuild,
            wrap: |_| Message::Explore,
        });
        driver(view, explore, drive, "tiny-skia")
    }

    fn look(explore: &Explore, phase: Phase) -> Seen {
        let long = chosen(&explore.tree).swap_remove(0);
        let state = explore.state.borrow();
        let card = state.cards.holds(&long).and_then(|id| state.cards.get(id));
        let filled = state.cards.filled();
        Seen {
            phase,
            scale: state.scale(),
            corner: state.camera.to_world(Point::ORIGIN),
            cards: state.cards.all().count(),
            pulled: state.cards.all().filter(|card| !card.shared).count(),
            filled: card.is_some_and(|card| filled == Some(card.id)),
            two: card.is_some_and(|card| card.two),
            scroll: card.map_or(0.0, |card| card.scroll),
            other_scroll: state.cards.all().filter(|c| !c.shared).map(|c| c.scroll).sum(),
            width: card.map_or(0.0, |card| card.target().width),
            split: card.map_or(0.0, |card| card.split),
            held: state.drag.is_dragging(),
        }
    }

    /// The whole script, a frame every 25 ms, played once for all the tests.
    fn played() -> &'static Played {
        static PLAYED: OnceLock<Played> = OnceLock::new();
        PLAYED.get_or_init(|| {
            let explore = sample_explore();
            let drive = RefCell::new(Drive::new(true));
            let mut rig = Rig::new(1360.0, 860.0);
            let start = Instant::now();
            let focused = Event::Window(window::Event::Focused);
            rig.send(view(&explore, &drive), &[focused]);
            let mut seen = Vec::new();
            let frames = (Phase::DONE.start() / 0.025) as u64 + 40;
            for frame in 0..frames {
                let now = start + Duration::from_millis(frame * 25);
                let redraw = Event::Window(window::Event::RedrawRequested(now));
                let (messages, _) = rig.send(view(&explore, &drive), &[redraw]);
                let phase = drive.borrow().bench.phase;
                seen.push(look(&explore, phase));
                let done = messages.into_iter().find_map(|message| match message {
                    Message::Benched(csv) => Some(csv),
                    _ => None,
                });
                if let Some(csv) = done {
                    let loading = {
                        let state = explore.state.borrow();
                        let slots = state.cards.all().filter_map(|c| state.bodies.get(c.id));
                        slots.flat_map(|b| &b.slots).filter(|s| s.source.is_loading()).count()
                    };
                    let rest_requests = drive.borrow().bench.rest_requests;
                    return Played { seen, csv, rest_requests, loading };
                }
            }
            panic!("the script never ended");
        })
    }

    fn of(phase: Phase) -> Vec<Seen> {
        let seen: Vec<Seen> =
            played().seen.iter().copied().filter(|seen| seen.phase == phase).collect();
        assert!(!seen.is_empty(), "{phase:?} never ran");
        seen
    }

    fn range(values: impl Iterator<Item = f32>) -> (f32, f32) {
        values.fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v), high.max(v)))
    }

    #[test]
    fn the_zoom_phases_go_far_out_and_far_in() {
        for phase in [Phase::ZoomCold, Phase::ZoomWarm] {
            let (low, high) = range(of(phase).iter().map(|seen| seen.scale));
            assert!(low < 0.2 && high > 2.0, "{phase:?} {low}..{high}");
        }
    }

    #[test]
    fn the_pan_moves_the_map_without_zooming() {
        let seen = of(Phase::Pan);
        let (left, right) = range(seen.iter().map(|seen| seen.corner.x));
        let (top, bottom) = range(seen.iter().map(|seen| seen.corner.y));
        assert!(right - left > 300.0 && bottom - top > 300.0, "{left}..{right} {top}..{bottom}");
        let (low, high) = range(seen.iter().map(|seen| seen.scale));
        assert_eq!(low, high);
    }

    #[test]
    fn card_zoom_runs_with_four_loaded_cards_and_scrolls_none() {
        for seen in of(Phase::CardZoom) {
            assert_eq!((seen.cards, seen.pulled, seen.filled), (4, 3, false));
            assert_eq!((seen.scroll, seen.other_scroll), (0.0, 0.0));
        }
        let (low, high) = range(of(Phase::CardZoom).iter().map(|seen| seen.scale));
        assert!(low < 0.4 && high > 1.5, "{low}..{high}");
        assert_eq!(played().loading, 0);
    }

    #[test]
    fn the_long_file_is_scrolled_filled_in_two_columns() {
        let seen = of(Phase::CardScroll);
        assert!(seen.iter().all(|seen| seen.filled && seen.two));
        let (low, high) = range(seen.iter().map(|seen| seen.scroll));
        assert!(high - low > 8000.0, "{low}..{high}");
        assert!(seen.last().unwrap().scroll < high - 4000.0, "it comes back up");
    }

    #[test]
    fn the_frame_is_dragged_wider_and_narrower_and_let_go() {
        let seen = of(Phase::FrameDrag);
        // Both drags are let go inside the phase, so that both wraps are timed in it.
        assert!(!seen.last().unwrap().held);
        assert!(seen.iter().all(|seen| !seen.filled && seen.two));
        let (low, high) = range(seen.iter().map(|seen| seen.width));
        assert!(high - low > 150.0, "{low}..{high}");
        assert!(seen.iter().any(|seen| seen.held));
        // Two drags, each let go: the wrap of the whole file is part of the phase.
        let releases = seen.windows(2).filter(|w| w[0].held && !w[1].held).count();
        assert_eq!(releases, 2);
    }

    #[test]
    fn the_divider_is_dragged_and_let_go() {
        let seen = of(Phase::DividerDrag);
        let (low, high) = range(seen.iter().map(|seen| seen.split));
        assert!(high - low > 20.0, "{low}..{high}");
        let (narrow, wide) = range(seen.iter().map(|seen| seen.width));
        assert_eq!(narrow, wide, "the divider drag must not resize the card");
    }

    #[test]
    fn at_rest_the_map_asks_for_nothing_and_the_file_has_every_row() {
        let played = played();
        assert_eq!(played.rest_requests, 0);
        assert!(of(Phase::Rest).iter().all(|seen| !seen.held));
        let lines: Vec<&str> = played.csv.lines().collect();
        assert_eq!((lines[0], lines.len()), (HEADER, 9));
        for line in &lines[1..8] {
            let cells: Vec<&str> = line.split(',').collect();
            assert!(!cells[0].contains("unfocused"), "{line}");
            assert_eq!(cells[1..4], ["tiny-skia", "1360", "860"], "{line}");
            assert!(cells[4].parse::<usize>().unwrap() > 50, "{line}");
        }
        // Each phase says how far what it drives went: a run in which nothing moved shows it.
        let cell = |line: &str, at: usize| line.split(',').nth(at).unwrap().parse::<f32>().unwrap();
        let moved = |line: &str| cell(line, 9);
        // In software the wheel goes in whole steps: most frames of a zoom change nothing.
        for line in &lines[1..3] {
            assert!(cell(line, 10) > 10.0 && cell(line, 10) < cell(line, 4) / 2.0, "{line}");
        }
        let least = [2.0, 2.0, 300.0, 1.0, 8000.0, 150.0, 20.0];
        for (line, least) in lines[1..8].iter().zip(least) {
            assert!(moved(line) > least, "{line}");
        }
        assert!(lines[8].starts_with("rest,tiny-skia,1360,860,0,"), "{}", lines[8]);
        assert!(!played.csv.contains("!invalid"), "{}", played.csv);
    }

    #[test]
    fn the_real_pointer_and_a_lost_focus_leave_the_script_alone() {
        let explore = sample_explore();
        let drive = RefCell::new(Drive::new(true));
        let mut rig = Rig::new(1360.0, 860.0);
        let now = Instant::now();
        let redraw = |ms| Event::Window(window::Event::RedrawRequested(now + Duration::from_millis(ms)));
        rig.send(view(&explore, &drive), &[redraw(0)]);
        let scale = explore.state.borrow().scale();
        rig.point(600.0, 400.0);
        let wheel = Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: 3.0 },
        });
        rig.send(view(&explore, &drive), &[wheel]);
        assert_eq!(explore.state.borrow().scale(), scale);
        rig.send(view(&explore, &drive), &[Event::Window(window::Event::Unfocused)]);
        rig.send(view(&explore, &drive), &[redraw(2500)]);
        rig.send(view(&explore, &drive), &[redraw(2525)]);
        assert!(drive.borrow().bench.rows()[0].unfocused);
    }

    #[test]
    fn software_frames_are_paced_and_the_rest_waits_for_its_end() {
        let now = Instant::now();
        let ends = now + Duration::from_secs(3);
        assert_eq!(pace(false, Phase::Pan, now, ends), RedrawRequest::NextFrame);
        assert_eq!(pace(true, Phase::Pan, now, ends), RedrawRequest::At(now + SOFTWARE_PACE));
        assert_eq!(pace(false, Phase::Rest, now, ends), RedrawRequest::At(ends));
        assert_eq!(pace(true, Phase::Done, now, ends), RedrawRequest::Wait);
        // At rest what the map asks for does happen, or one that never rests would count as one
        // that does; in software it is spaced like every other frame.
        let soon = RedrawRequest::At(now + SOFTWARE_PACE);
        let next = RedrawRequest::NextFrame;
        assert_eq!(rest_pace(false, next, now, ends), next);
        assert_eq!(rest_pace(true, next, now, ends), soon);
        assert_eq!(rest_pace(true, RedrawRequest::Wait, now, ends), RedrawRequest::At(ends));
        assert!(SOFTWARE_PACE >= Duration::from_millis(5), "never an uncapped loop");
    }
}
