//! The map widget: it draws the tree and turns pointer and keys into changes of the
//! [`MapState`]. It asks for its own frames, so moving needs no message and no view rebuild.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{operation, tree, Operation, Tree as WidgetTree, Widget};
use iced::advanced::{mouse, renderer, Clipboard, Renderer as _, Shell};
use iced::keyboard::key::Named;
use iced::{
    keyboard, window, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector,
};

use super::camera::Camera;
use super::card_layer;
use super::card_source::SectionText;
use super::card_zone::Zone;
use super::cards::CardId;
use super::key::Key;
use super::scene::{Hit, Scene};
use super::state::{Command, MapState};
use super::tree::{Direction, Tree};
use crate::motion::FrameClock;

/// Zoom per wheel line, and the px a touchpad sends for one.
const WHEEL_STEP: f32 = 1.2;
const WHEEL_PIXELS_PER_LINE: f32 = 60.0;
/// A press that moves further than this is a drag, not a click.
const DRAG_SLOP: f32 = 4.0;
/// The speed of a glide is measured over the end of the drag, and never over less than a frame.
const GLIDE_WINDOW: Duration = Duration::from_millis(80);
const GLIDE_SHORTEST: Duration = Duration::from_millis(16);

/// The id that focuses the map, for `operation::focusable::focus`.
pub const MAP_ID: &str = "explore-map";

/// What the map tells the app.
#[derive(Debug, Clone, PartialEq)]
pub enum MapEvent {
    /// Open or close a branch.
    Toggle(Key),
    /// Load a branch, or more of it when the key is a helper node.
    Load(Key),
    /// The selection, the cards or the resting camera changed: what is shown beside the map
    /// may be out of date.
    Changed,
    OpenUrl(String),
    Copy(Key),
    /// Ask again for the text of a chosen item.
    Retry(Key),
    Notice(&'static str),
}

/// What the cards show.
pub trait Details {
    /// Changes whenever an answer of `section` may have changed.
    fn stamp(&self) -> u64;
    fn section(&self, key: &Key) -> SectionText;
}

/// The map of `tree`. `still` ends every motion at once, for reduced motion, and
/// `still_in_software` does so for the software renderer; without `awake` the map leaves the
/// keys to what lies over it.
pub fn map<'a>(
    tree: &'a Tree,
    state: &'a RefCell<MapState>,
    details: &'a dyn Details,
    still: bool,
    still_in_software: bool,
    awake: bool,
) -> Element<'a, MapEvent> {
    Element::new(MapView { tree, state, details, still, awake, still_in_software, now: None })
}

struct MapView<'a> {
    tree: &'a Tree,
    state: &'a RefCell<MapState>,
    details: &'a dyn Details,
    still: bool,
    awake: bool,
    /// The software renderer follows the reduced-motion rules; a test, which can only draw with
    /// it, turns this off to see the map in motion.
    still_in_software: bool,
    /// When pointer events happen, as they do not say; `None` reads the clock, a test sets it.
    now: Option<Instant>,
}

/// A press of the left button on the map.
#[derive(Debug, Clone)]
struct Press {
    from: Point,
    /// What it was on; the scene may move before the release.
    on: Option<(Key, bool)>,
    drag: Option<Drag>,
    /// Where the map was, for Esc.
    camera: Camera,
}

/// Where the pointer was during the last moments of a drag.
#[derive(Debug, Clone, Default)]
struct Drag {
    path: VecDeque<(Instant, Point)>,
}

impl Drag {
    /// Follows the pointer and returns how far it came since the last time.
    fn move_to(&mut self, at: Point, now: Instant) -> Vector {
        let by = self.path.back().map_or(Vector::ZERO, |(_, last)| at - *last);
        self.path.push_back((now, at));
        while self.path.front().is_some_and(|(when, _)| now.duration_since(*when) > GLIDE_WINDOW) {
            self.path.pop_front();
        }
        by
    }

    /// The speed the map glides on with, px/s: over the whole window, so that two events that
    /// arrive together after a stall do not count as a throw. Zero after a rest.
    fn speed(&self, now: Instant) -> Vector {
        let mut recent =
            self.path.iter().filter(|(when, _)| now.duration_since(*when) <= GLIDE_WINDOW);
        let (Some((start, from)), Some((_, to))) = (recent.next(), recent.next_back()) else {
            return Vector::ZERO;
        };
        (*to - *from) * (1.0 / now.duration_since(*start).max(GLIDE_SHORTEST).as_secs_f32())
    }
}

/// What only matters while the widget is on screen.
#[derive(Default)]
struct Local {
    focused: bool,
    modifiers: keyboard::Modifiers,
    press: Option<Press>,
    /// What was under the pointer when it last moved: a node, or a part of a card.
    hover: Option<Hit>,
    over: Option<(CardId, Zone)>,
    /// The part of a wheel step not used yet, without motion.
    wheel: f32,
    clock: FrameClock,
}

impl operation::Focusable for Local {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
    }
}

fn wheel_lines(delta: &mouse::ScrollDelta) -> f32 {
    match delta {
        mouse::ScrollDelta::Lines { y, .. } => *y,
        mouse::ScrollDelta::Pixels { y, .. } => y / WHEEL_PIXELS_PER_LINE,
    }
}

fn has_room(bounds: Rectangle) -> bool {
    bounds.width > 0.0 && bounds.height > 0.0
}

impl MapView<'_> {
    fn is_still(&self, renderer: &Renderer) -> bool {
        self.still || (self.still_in_software && matches!(renderer, Renderer::Secondary(_)))
    }

    fn now(&self) -> Instant {
        self.now.unwrap_or_else(Instant::now)
    }

    /// Does what a click on a node does and tells the app.
    fn click(&self, state: &mut MapState, key: &Key, add: bool, shell: &mut Shell<'_, MapEvent>) {
        if let Some(event) = state.click(self.tree, key, add) {
            shell.publish(event);
        }
        shell.publish(MapEvent::Changed);
    }

    /// Pointer events; `true` when the map took the event.
    fn pointer(
        &self,
        state: &mut MapState,
        local: &mut Local,
        event: &mouse::Event,
        at: Option<Point>,
        still: bool,
        shell: &mut Shell<'_, MapEvent>,
    ) -> bool {
        // A filled card covers the map, which then neither pans nor zooms.
        let covered = state.cards.filled().is_some();
        match event {
            mouse::Event::WheelScrolled { delta } => {
                let Some(at) = at else { return false };
                let mut lines = wheel_lines(delta);
                if still {
                    // Touchpads send parts of a step.
                    local.wheel += lines;
                    lines = local.wheel.trunc();
                    local.wheel -= lines;
                }
                if !covered && lines != 0.0 {
                    state.zoom_at(WHEEL_STEP.powf(lines), at);
                }
                true
            }
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let Some(at) = at else { return false };
                if !covered {
                    let hit = Scene::new(self.tree, state, state.view(), Some(at)).hover();
                    let on = hit.map(|hit| (self.tree.nodes()[hit.node].key.clone(), hit.on_box));
                    state.stop();
                    let camera = state.camera;
                    local.press = Some(Press { from: at, on, drag: None, camera });
                }
                true
            }
            // The other buttons do nothing but stop the map.
            mouse::Event::ButtonPressed(_) => {
                if at.is_some() && !covered {
                    state.stop();
                    shell.request_redraw();
                }
                false
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                let Some(press) = local.press.take() else { return false };
                if let Some(drag) = press.drag {
                    if !still {
                        state.camera.release(drag.speed(self.now()));
                    }
                } else if let Some((key, on_box)) = press.on {
                    self.click(state, &key, on_box || local.modifiers.command(), shell);
                }
                true
            }
            _ => false,
        }
    }

    /// The pointer moved to `at`, which may be outside the map during a drag.
    fn pointer_moved(
        &self,
        state: &mut MapState,
        local: &mut Local,
        at: Point,
        inside: bool,
        shell: &mut Shell<'_, MapEvent>,
    ) {
        if let Some(press) = &mut local.press {
            if press.drag.is_none() && press.from.distance(at) > DRAG_SLOP {
                let mut drag = Drag::default();
                drag.move_to(press.from, self.now());
                press.drag = Some(drag);
            }
            if let Some(drag) = &mut press.drag {
                let by = drag.move_to(at, self.now());
                state.pan(by);
                shell.capture_event();
                shell.request_redraw();
            }
            return;
        }
        let over = state.card_at(at).filter(|_| inside);
        let node = inside && over.is_none() && state.cards.filled().is_none();
        let hover = Scene::new(self.tree, state, state.view(), node.then_some(at)).hover();
        if (hover, &over) != (local.hover, &local.over) {
            (local.hover, local.over) = (hover, over);
            shell.request_redraw();
        }
    }

    /// Lets the cards have an event first; `true` when the map must leave it alone.
    fn cards(
        &self,
        state: &mut MapState,
        local: &Local,
        event: &Event,
        cursor: mouse::Cursor,
        bounds: Rectangle,
        shell: &mut Shell<'_, MapEvent>,
    ) -> bool {
        let dragging = state.drag.is_dragging();
        let concerns = match event {
            // A press or the wheel beside the map, or on what lies over it, is not for a card.
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }) => {
                cursor.is_over(bounds)
            }
            Event::Mouse(_) => dragging,
            Event::Keyboard(keyboard::Event::KeyPressed { .. }) => self.awake && local.focused,
            _ => true,
        };
        if !concerns {
            return false;
        }
        // What is held goes along, and is let go, over the chrome too.
        let cursor = if dragging { cursor.land() } else { cursor };
        let at = cursor.position_from(bounds.position());
        let taken = state.card_event(self.tree, self.details, event, at, self.now());
        for event in taken.events {
            shell.publish(event);
        }
        if taken.redraw {
            shell.request_redraw();
        }
        if taken.captured {
            shell.capture_event();
        }
        taken.captured
    }

    /// Ends a drag of the map or of a card as if it had not begun.
    fn cancel_drag(state: &mut MapState, local: &mut Local) -> bool {
        if let Some(press) = local.press.take_if(|press| press.drag.is_some()) {
            state.camera = press.camera;
            return true;
        }
        state.cancel_drag()
    }

    /// Keys while the map has the focus; `true` when the map took the key.
    fn key(
        &self,
        state: &mut MapState,
        local: &mut Local,
        key: &keyboard::Key,
        shell: &mut Shell<'_, MapEvent>,
    ) -> bool {
        let filled = state.cards.filled().is_some();
        let command = match key.as_ref() {
            keyboard::Key::Named(Named::Escape) => {
                let undone = Self::cancel_drag(state, local) || state.escape();
                if undone {
                    shell.publish(MapEvent::Changed);
                }
                return undone;
            }
            // Everything else would move the map under the filled card.
            _ if filled => return false,
            keyboard::Key::Character("+" | "=") => Command::ZoomIn,
            keyboard::Key::Character("-" | "_") => Command::ZoomOut,
            keyboard::Key::Character("0") => Command::ZoomTo(1.0),
            keyboard::Key::Character("f" | "F") => Command::Fit,
            keyboard::Key::Named(Named::Backspace) => Command::Back,
            keyboard::Key::Named(named @ (Named::Enter | Named::Space)) => {
                let Some(selected) = state.selected.clone() else { return false };
                let add = named == Named::Space;
                if add && !(selected.is_item() || matches!(selected, Key::Commit(..))) {
                    return false;
                }
                self.click(state, &selected, add, shell);
                return true;
            }
            keyboard::Key::Named(named) => {
                let to = match named {
                    Named::ArrowLeft => Direction::Left,
                    Named::ArrowRight => Direction::Right,
                    Named::ArrowUp => Direction::Up,
                    Named::ArrowDown => Direction::Down,
                    _ => return false,
                };
                state.walk(self.tree, to);
                shell.publish(MapEvent::Changed);
                return true;
            }
            _ => return false,
        };
        state.command(self.tree, command);
        shell.publish(MapEvent::Changed);
        true
    }
}

impl Widget<MapEvent, Theme, Renderer> for MapView<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Local>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Local::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _widget: &mut WidgetTree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        // Every new view passes here before anything else, so from here on the state fits the
        // tree of this view.
        let mut state = self.state.borrow_mut();
        state.sync(self.tree);
        state.set_view(limits.max());
        state.follow_details(self.tree, self.details);
        layout::Node::new(limits.max())
    }

    fn operate(
        &mut self,
        widget: &mut WidgetTree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let bounds = layout.bounds();
        let local = widget.state.downcast_mut::<Local>();
        operation.focusable(Some(&MAP_ID.into()), bounds, local);
        if has_room(bounds) {
            let state = self.state.borrow();
            // A filled card covers the nodes.
            if state.cards.filled().is_none() {
                let origin = Vector::new(bounds.x, bounds.y);
                for (place, text) in Scene::new(self.tree, &state, bounds.size(), None).labels() {
                    operation.text(None, place + origin, text);
                }
            }
            for (place, text) in card_layer::labels(&state, bounds) {
                operation.text(None, place, &text);
            }
        }
    }

    fn update(
        &mut self,
        widget: &mut WidgetTree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, MapEvent>,
        _viewport: &Rectangle,
    ) {
        let local = widget.state.downcast_mut::<Local>();
        let bounds = layout.bounds();
        if !has_room(bounds) {
            local.press = None;
            return;
        }
        let still = self.is_still(renderer);
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event {
            local.focused = cursor.is_over(bounds);
        }
        // The cards lie over the map.
        if self.cards(state, local, event, cursor, bounds, shell) {
            return;
        }
        let taken = match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                let held = local.press.as_ref().is_some_and(|press| press.drag.is_some())
                    || state.drag.is_dragging();
                let tick = state.tick(self.tree, local.clock.dt(*now), still, held);
                local.clock.mark(*now, tick.moving);
                if tick.moving {
                    shell.request_redraw();
                }
                if tick.settled {
                    shell.publish(MapEvent::Changed);
                }
                return;
            }
            // The release of a drag may never come to a window that lost the focus.
            Event::Window(window::Event::Unfocused) => {
                local.modifiers = keyboard::Modifiers::empty();
                if local.press.take().is_some_and(|press| press.drag.is_some()) {
                    // The next frame tells that the map has come to rest.
                    shell.request_redraw();
                }
                return;
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                local.modifiers = *modifiers;
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, repeat, .. }) => {
                let other = modifiers.control() || modifiers.alt() || modifiers.logo();
                // Held down, these would open and close, or choose and drop, again and again.
                let once = matches!(
                    key,
                    keyboard::Key::Named(Named::Enter | Named::Space | Named::Escape)
                );
                let ours = self.awake && local.focused && !other;
                ours && ((*repeat && once) || self.key(state, local, key, shell))
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                if local.hover.take().is_some() | local.over.take().is_some() {
                    shell.request_redraw();
                }
                return;
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let at = Point::new(position.x - bounds.x, position.y - bounds.y);
                self.pointer_moved(state, local, at, cursor.is_over(bounds), shell);
                return;
            }
            Event::Mouse(event) => {
                self.pointer(state, local, event, cursor.position_in(bounds), still, shell)
            }
            _ => false,
        };
        if taken {
            // A choice just made shows its text at once.
            state.follow_details(self.tree, self.details);
            shell.capture_event();
            shell.request_redraw();
        }
    }

    fn mouse_interaction(
        &self,
        widget: &WidgetTree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let local = widget.state.downcast_ref::<Local>();
        if local.press.as_ref().is_some_and(|press| press.drag.is_some()) {
            return mouse::Interaction::Grabbing;
        }
        let bounds = layout.bounds();
        let state = self.state.borrow();
        let at = cursor.position_in(bounds);
        if let Some(interaction) = state.card_interaction(at) {
            return interaction;
        }
        let Some(at) = at else { return mouse::Interaction::None };
        if state.cards.filled().is_some() {
            return mouse::Interaction::Idle;
        }
        match Scene::new(self.tree, &state, bounds.size(), Some(at)).hover() {
            Some(_) => mouse::Interaction::Pointer,
            None => mouse::Interaction::Grab,
        }
    }

    fn draw(
        &self,
        _widget: &WidgetTree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if !has_room(bounds) {
            return;
        }
        // Layers do not cut each other: each is told what can be seen of the map.
        let Some(seen) = bounds.intersection(viewport) else { return };
        let state = self.state.borrow();
        state.texts.begin_frame();
        let pointer = cursor.position_in(bounds);
        // A node under a card is not under the pointer.
        let on_card = |at: &Point| state.cards.filled().is_some() || state.card_at(*at).is_some();
        let on_map = pointer.filter(|at| !state.drag.is_dragging() && !on_card(at));
        let scene = Scene::new(self.tree, &state, bounds.size(), on_map);
        let origin = Vector::new(bounds.x, bounds.y);
        // Within one layer shapes are drawn over quads and pictures over shapes, so what lies
        // over something else is in a later layer.
        renderer.with_layer(seen, |renderer| {
            state.backdrop.draw_light(renderer, state.camera, state.light(), bounds);
        });
        renderer.with_layer(seen, |renderer| {
            state.backdrop.draw_dots(renderer, state.camera, bounds);
            scene.draw_edges(renderer, origin);
            scene.draw_links(renderer, origin);
        });
        renderer.with_layer(seen, |renderer| scene.draw_nodes(renderer, origin));
        renderer.with_layer(seen, |renderer| scene.draw_chips(renderer, origin));
        card_layer::draw(renderer, &state, bounds, seen, pointer);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use git_canvas_core::browse::{CommitDetail, FileDiff, RepoId, Sha};
    use iced::advanced::clipboard;
    use iced::advanced::widget::operation::Focusable;
    use iced::widget::{container, Space};
    use iced::Padding;
    use iced_runtime::user_interface::{Cache, State, UserInterface};

    use super::*;
    use crate::explore::cards::CardId;
    use crate::explore::sample::sample;
    use crate::explore::tree::{Branch, Kind};
    use crate::theme;

    mod cards;

    /// What the loader would know: the details of commits.
    #[derive(Default)]
    struct Known {
        commits: Vec<(RepoId, Sha, Arc<CommitDetail>)>,
        stamp: u64,
    }

    impl Details for Known {
        fn stamp(&self) -> u64 {
            self.stamp
        }

        fn section(&self, key: &Key) -> SectionText {
            let commit = key.commit();
            let detail = self.commits.iter().find(|(repo, sha, _)| {
                Some(Key::Commit(repo.clone(), sha.clone())) == commit
            });
            let Some((_, _, detail)) = detail else { return SectionText::Loading };
            match key {
                Key::File(_, _, path) => detail
                    .files
                    .iter()
                    .find(|file| *file.path == **path)
                    .map_or(SectionText::Gone, |file| SectionText::Diff(file.clone())),
                _ => SectionText::Failed { message: "GitHub tạm giới hạn đến 14:05".into() },
            }
        }
    }

    /// Where the map's corner is in the window.
    const OFFSET: Vector = Vector::new(264.0, 12.0);
    const VIEW: Size = Size::new(1000.0, 700.0);
    const MIDDLE: Point = Point::new(500.0, 350.0);
    const LEFT: mouse::Button = mouse::Button::Left;

    /// The map in a window, driven event by event; all points are from the map's corner.
    struct Drive {
        tree: Tree,
        state: RefCell<MapState>,
        known: Known,
        cache: Cache,
        renderer: Renderer,
        now: Instant,
        view: Size,
        pointer: Point,
        modifiers: keyboard::Modifiers,
        still: bool,
        awake: bool,
        /// Whether the last event left a frame asked for.
        asks: bool,
    }

    impl Drive {
        fn new(tree: Tree) -> Self {
            let mut drive = Self {
                tree,
                state: RefCell::new(MapState::new()),
                known: Known::default(),
                cache: Cache::new(),
                renderer: theme::test_renderer(13.0),
                now: Instant::now(),
                view: VIEW,
                pointer: Point::new(-1.0, -1.0),
                modifiers: keyboard::Modifiers::empty(),
                still: false,
                awake: true,
                asks: false,
            };
            drive.rest();
            drive
        }

        fn with_ui<T>(&mut self, run: impl FnOnce(&mut Ui<'_>, &mut Renderer, mouse::Cursor) -> T) -> T {
            let view = MapView {
                tree: &self.tree,
                state: &self.state,
                details: &self.known,
                still: self.still,
                awake: self.awake,
                still_in_software: false,
                now: Some(self.now),
            };
            let window = Size::new(self.view.width + OFFSET.x, self.view.height + OFFSET.y);
            let view = container(Element::new(view))
                .padding(Padding { left: OFFSET.x, top: OFFSET.y, right: 0.0, bottom: 0.0 });
            let cache = std::mem::take(&mut self.cache);
            let mut ui = UserInterface::build(view, window, cache, &mut self.renderer);
            let cursor = mouse::Cursor::Available(self.pointer + OFFSET);
            let out = run(&mut ui, &mut self.renderer, cursor);
            self.cache = ui.into_cache();
            out
        }

        fn send(&mut self, event: Event) -> Vec<MapEvent> {
            let mut messages = Vec::new();
            let state = self.with_ui(|ui, renderer, cursor| {
                ui.update(&[event], cursor, renderer, &mut clipboard::Null, &mut messages).0
            });
            self.asks = match state {
                State::Outdated => true,
                State::Updated { redraw_request, .. } => {
                    redraw_request != window::RedrawRequest::Wait
                }
            };
            messages
        }

        fn mouse(&mut self, event: mouse::Event, at: Point) -> Vec<MapEvent> {
            self.pointer = at;
            self.send(Event::Mouse(event))
        }

        fn move_to(&mut self, at: Point) -> Vec<MapEvent> {
            self.mouse(mouse::Event::CursorMoved { position: at + OFFSET }, at)
        }

        fn click(&mut self, at: Point) -> Vec<MapEvent> {
            let mut events = self.mouse(mouse::Event::ButtonPressed(LEFT), at);
            events.extend(self.mouse(mouse::Event::ButtonReleased(LEFT), at));
            events.retain(|event| *event != MapEvent::Changed);
            events
        }

        fn hold(&mut self, modifiers: keyboard::Modifiers) {
            self.modifiers = modifiers;
            self.send(Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)));
        }

        fn ctrl_click(&mut self, at: Point) -> Vec<MapEvent> {
            self.hold(keyboard::Modifiers::CTRL);
            let events = self.click(at);
            self.hold(keyboard::Modifiers::empty());
            events
        }

        fn wheel(&mut self, y: f32, at: Point) {
            let delta = mouse::ScrollDelta::Lines { x: 0.0, y };
            self.mouse(mouse::Event::WheelScrolled { delta }, at);
        }

        fn press(&mut self, key: keyboard::Key) -> Vec<MapEvent> {
            self.press_or_hold(key, false)
        }

        fn press_or_hold(&mut self, key: keyboard::Key, repeat: bool) -> Vec<MapEvent> {
            let mut events = self.send(Event::Keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key,
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyF),
                location: keyboard::Location::Standard,
                modifiers: self.modifiers,
                text: None,
                repeat,
            }));
            events.retain(|event| *event != MapEvent::Changed);
            events
        }

        fn letter(&mut self, key: &str) -> Vec<MapEvent> {
            self.press(keyboard::Key::Character(key.into()))
        }

        fn named(&mut self, key: keyboard::key::Named) -> Vec<MapEvent> {
            self.press(keyboard::Key::Named(key))
        }

        fn frame(&mut self) -> Vec<MapEvent> {
            self.now += Duration::from_millis(16);
            self.send(Event::Window(window::Event::RedrawRequested(self.now)))
        }

        fn frames(&mut self, count: usize) {
            for _ in 0..count {
                self.frame();
            }
        }

        /// Frames until none is asked for; returns how many it took.
        fn rest(&mut self) -> usize {
            for count in 1..=300 {
                self.frame();
                if !self.asks {
                    return count;
                }
            }
            panic!("the map never rests");
        }

        fn focus(&mut self) {
            self.with_ui(|ui, renderer, _| {
                let mut focus = operation::focusable::focus::<()>(MAP_ID.into());
                ui.operate(renderer, &mut focus);
            });
        }

        /// What the app does with the messages of a click.
        fn answer(&mut self, events: Vec<MapEvent>) {
            for event in events {
                match event {
                    MapEvent::Toggle(key) => {
                        let open = self.tree.get(&key).expect("a node").open;
                        self.tree.set_open(&key, !open);
                    }
                    MapEvent::Load(key) => {
                        self.tree.set_open(&key, true);
                        self.tree.set_branch(&key, Branch::Loading);
                    }
                    _ => {}
                }
            }
        }

        fn scale(&self) -> f32 {
            self.state.borrow().scale()
        }

        fn selected(&self) -> Option<Key> {
            self.state.borrow().selected.clone()
        }

        fn chosen(&self) -> Vec<Key> {
            self.state.borrow().cards.chosen().cloned().collect()
        }

        /// The middle of a node on screen as drawn now.
        fn at(&self, key: &Key) -> Point {
            let state = self.state.borrow();
            let node = self.tree.find(key).expect("in the tree");
            state.camera.to_screen(state.drawn()[node].expect("visible").rect.center())
        }

        /// Brings a node to the middle at 100% and returns where it is.
        fn look_at(&mut self, key: &Key) -> Point {
            let node = self.tree.find(key).expect("in the tree");
            let centre = self.state.borrow().layout()[node].expect("visible").center();
            {
                let state = &mut *self.state.borrow_mut();
                state.camera.fly_to(centre, MIDDLE, 1.0);
                state.camera.jump();
            }
            self.rest();
            self.at(key)
        }

        fn first(&self, kind: Kind) -> Key {
            let node = self.tree.nodes().iter().find(|node| node.kind == kind);
            node.expect("one of that kind").key.clone()
        }

        fn draw(&mut self) -> Vec<u8> {
            use iced::advanced::renderer::Headless as _;
            let window = Size::new(self.view.width + OFFSET.x, self.view.height + OFFSET.y);
            iced::advanced::Renderer::reset(&mut self.renderer, Rectangle::with_size(window));
            self.with_ui(|ui, renderer, cursor| {
                let style = renderer::Style { text_color: theme::role::LABEL };
                ui.draw(renderer, &theme::dark_theme(), &style, cursor);
            });
            let size = Size::new(window.width as u32, window.height as u32);
            let back = iced::Color { a: 1.0, ..theme::role::BACKDROP_BASE };
            theme::skia(&mut self.renderer).screenshot(size, 1.0, back).to_vec()
        }
    }

    type Ui<'a> = UserInterface<'a, MapEvent, Theme, Renderer>;

    fn closed(mut tree: Tree, key: &Key, branch: Branch) -> Tree {
        tree.set_branch(key, branch);
        tree.set_open(key, false);
        tree
    }

    /// A commit with three files, and the files.
    fn three_files(tree: &Tree) -> (Key, Vec<Key>) {
        tree.nodes()
            .iter()
            .filter(|node| node.kind == Kind::Commit)
            .map(|node| (node.key.clone(), tree.files(&node.key)))
            .find(|(_, files)| files.len() == 3)
            .expect("a commit with three files")
    }

    #[test]
    fn a_map_without_room_draws_nothing_and_keeps_the_camera() {
        let mut map = Drive::new(sample(60).0);
        let before = map.state.borrow().camera.state();
        map.view = Size::ZERO;
        for event in [
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0.0, y: 3.0 },
            }),
            Event::Mouse(mouse::Event::ButtonPressed(LEFT)),
            Event::Mouse(mouse::Event::ButtonReleased(LEFT)),
        ] {
            map.pointer = Point::ORIGIN;
            assert_eq!(map.send(event), vec![]);
        }
        map.focus();
        map.letter("f");
        map.letter("0");
        map.frame();
        map.draw();
        let layers = theme::skia(&mut map.renderer).layers();
        assert!(layers.iter().all(|layer| {
            layer.quads.is_empty() && layer.text.is_empty() && layer.primitives.is_empty()
        }));
        map.view = VIEW;
        map.rest();
        assert_eq!(map.state.borrow().camera.state(), before);
        assert!(map.scale().is_finite() && map.at(&Key::Root).x.is_finite());
    }

    #[test]
    fn a_click_selects_and_a_second_one_closes_the_node_in_place() {
        let mut map = Drive::new(sample(60).0);
        let repo = map.first(Kind::Repo);
        let at = map.at(&repo);
        assert_eq!(map.click(at), vec![]);
        assert_eq!(map.selected(), Some(repo.clone()));
        map.rest();
        let at = map.at(&repo);
        let events = map.click(at);
        assert_eq!(events, vec![MapEvent::Toggle(repo.clone())]);
        map.answer(events);
        map.rest();
        assert!(map.at(&repo).distance(at) < 0.05);
        let below = map.tree.nodes()[map.tree.find(&repo).unwrap()].children[0];
        assert!(map.state.borrow().layout()[below].is_none());
    }

    #[test]
    fn a_node_that_opens_stays_put_while_its_children_come_and_then_all_fit() {
        let tree = sample(200).0;
        let repo = tree.nodes().iter().filter(|node| node.kind == Kind::Repo).nth(1).unwrap().key.clone();
        let mut map = Drive::new(closed(tree, &repo, Branch::Loaded));
        let at = map.look_at(&repo);
        let events = map.click(at);
        assert_eq!(events, vec![MapEvent::Toggle(repo.clone())]);
        map.answer(events);
        map.send(Event::Window(window::Event::RedrawRequested(map.now)));
        assert!(map.at(&repo).distance(at) < 1.0, "{:?} {at:?}", map.at(&repo));
        map.rest();
        let node = map.tree.get(&repo).unwrap().clone();
        for key in node.children.iter().map(|&child| map.tree.nodes()[child].key.clone()) {
            assert!(Rectangle::with_size(VIEW).contains(map.at(&key)), "{key:?}");
        }
    }

    #[test]
    fn a_closed_commit_asks_to_load_once_and_toggles_when_loaded() {
        let tree = sample(60).0;
        let (commit, _) = three_files(&tree);
        for (branch, wanted) in [
            (Branch::NotLoaded, MapEvent::Load(commit.clone())),
            (Branch::Loaded, MapEvent::Toggle(commit.clone())),
            (Branch::Failed("hỏng".into()), MapEvent::Toggle(commit.clone())),
        ] {
            let mut map = Drive::new(closed(tree.clone(), &commit, branch));
            let at = map.look_at(&commit);
            assert_eq!(map.click(at), vec![wanted]);
            assert_eq!(map.selected(), Some(commit.clone()));
        }
    }

    #[test]
    fn helper_nodes_ask_again_and_placeholders_do_nothing() {
        let mut tree = sample(60).0;
        let (commit, _) = three_files(&tree);
        tree.set_branch(&commit, Branch::Failed("mất mạng".into()));
        let failed = Key::Failed(Box::new(commit.clone()));
        let mut map = Drive::new(tree.clone());
        let at = map.look_at(&failed);
        assert_eq!(map.click(at), vec![MapEvent::Load(failed)]);
        assert_eq!(map.selected(), None);

        tree.set_branch(&commit, Branch::NotLoaded);
        tree.set_branch(&commit, Branch::Loading);
        let pending = Key::Pending(Box::new(commit), 1);
        let mut map = Drive::new(tree);
        let at = map.look_at(&pending);
        assert_eq!(map.click(at), vec![]);
    }

    #[test]
    fn a_click_on_a_file_opens_its_card_beside_it_in_view() {
        let mut map = Drive::new(sample(60).0);
        let (_, files) = three_files(&map.tree);
        for file in &files {
            let at = map.look_at(file);
            assert_eq!(map.click(at), vec![]);
            map.rest();
            assert_eq!(map.chosen(), vec![file.clone()]);
            let state = map.state.borrow();
            let card = state.cards.all().next().unwrap().rect();
            let node = state.layout()[map.tree.find(file).unwrap()].unwrap();
            assert!((card.x - (node.x + node.width) - 40.0).abs() < 0.05 && card.y == node.y);
            let seen = Rectangle::with_size(VIEW);
            for corner in [node.position(), card.position() + Vector::new(card.width, card.height)] {
                assert!(seen.contains(state.camera.to_screen(corner)), "{corner:?}");
            }
        }
    }

    #[test]
    fn ctrl_and_the_box_add_to_the_choice() {
        let mut map = Drive::new(sample(60).0);
        let (commit, files) = three_files(&map.tree);
        let at = map.look_at(&files[0]);
        map.click(at);
        let at = map.look_at(&files[1]);
        map.ctrl_click(at);
        assert_eq!(map.chosen(), files[..2]);
        // The box is at the left end of the node.
        let at = map.look_at(&files[2]);
        map.click(at - Vector::new(222.0 / 2.0 - 17.0, 0.0));
        assert_eq!(map.chosen(), files);
        let at = map.look_at(&files[0]);
        map.ctrl_click(at);
        assert_eq!(map.chosen(), files[1..]);

        // A commit stands for its files; a plain click on it only selects.
        let at = map.look_at(&commit);
        map.click(at);
        assert_eq!(map.chosen().len(), 2);
        let at = map.look_at(&commit);
        assert_eq!(map.ctrl_click(at), vec![]);
        assert_eq!(map.chosen().len(), 3);
        map.ctrl_click(at);
        assert_eq!(map.chosen(), vec![]);
    }

    #[test]
    fn a_commit_chosen_before_it_is_loaded_gives_its_files_later() {
        let (tree, details) = sample(60);
        let (commit, files) = three_files(&tree);
        let mut map = Drive::new(closed(tree, &commit, Branch::NotLoaded));
        let at = map.look_at(&commit);
        let events = map.ctrl_click(at);
        assert_eq!(events, vec![MapEvent::Load(commit.clone())]);
        map.answer(events);
        map.rest();
        assert_eq!(map.chosen(), vec![]);
        let (repo, sha, detail) =
            details.iter().find(|(repo, sha, _)| Key::Commit(repo.clone(), sha.clone()) == commit).unwrap();
        map.tree.set_detail(repo, sha, detail);
        map.rest();
        assert_eq!(map.chosen(), files);
        // Only once: a later change of the tree does not choose them again.
        map.state.borrow_mut().cards.retain(|_| false);
        map.tree.set_detail(repo, sha, detail);
        map.rest();
        assert_eq!(map.chosen(), vec![]);
    }

    #[test]
    fn a_wheel_step_holds_the_point_under_the_pointer_until_the_zoom_rests() {
        let mut map = Drive::new(sample(60).0);
        let at = Point::new(300.0, 200.0);
        let (under, start) = (map.state.borrow().camera.to_world(at), map.scale());
        map.wheel(1.0, at);
        let mut between = 0;
        for _ in 0..125 {
            map.frame();
            assert!(map.state.borrow().camera.to_screen(under).distance(at) < 0.05);
            between += usize::from(map.scale() > start && map.scale() < start * 1.2 - 0.001);
        }
        assert!(between > 3, "the zoom is animated");
        assert!((map.scale() / (start * 1.2) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn scrolling_out_during_a_flight_zooms_out() {
        for frames in [2, 6, 12, 20] {
            let mut map = Drive::new(sample(200).0);
            map.focus();
            map.letter("f");
            map.rest();
            let repo = map.first(Kind::Repo);
            let at = map.at(&repo);
            map.click(at);
            map.frames(frames);
            let seen = map.scale();
            map.wheel(-1.0, at);
            map.rest();
            assert!(map.scale() < seen, "frame {frames}: {seen} to {}", map.scale());
        }
    }

    #[test]
    fn without_motion_the_wheel_goes_in_whole_steps() {
        let mut map = Drive::new(sample(60).0);
        map.still = true;
        let start = map.scale();
        for _ in 0..3 {
            map.wheel(0.3, MIDDLE);
            map.frame();
            assert_eq!(map.scale(), start, "not a whole step yet");
        }
        map.wheel(0.3, MIDDLE);
        map.frame();
        assert!((map.scale() / (start * 1.2) - 1.0).abs() < 1e-3, "{}", map.scale() / start);
    }

    #[test]
    fn a_drag_pans_and_glides_without_selecting() {
        let by = Vector::new(80.0, -40.0);
        for still in [false, true] {
            let mut map = Drive::new(sample(60).0);
            map.still = still;
            let from = map.at(&Key::Root);
            let mut events = map.mouse(mouse::Event::ButtonPressed(LEFT), from);
            for share in [0.5, 1.0] {
                events.extend(map.move_to(from + by * share));
                events.extend(map.frame());
            }
            assert!(map.at(&Key::Root).distance(from + by) < 0.05);
            events.extend(map.mouse(mouse::Event::ButtonReleased(LEFT), from + by));
            assert_eq!(events, vec![], "nothing is told before the map rests");
            assert_eq!(map.selected(), None);
            map.rest();
            let glided = map.at(&Key::Root) - (from + by);
            if still {
                assert!(glided.x.hypot(glided.y) < 0.05, "{glided:?}");
            } else {
                assert!(glided.x > 1.0 && glided.y < -0.5, "{glided:?}");
            }
        }
    }

    #[test]
    fn a_drag_that_rested_before_its_release_does_not_glide() {
        let mut map = Drive::new(sample(60).0);
        let from = Point::new(400.0, 300.0);
        map.mouse(mouse::Event::ButtonPressed(LEFT), from);
        for step in 1..=5 {
            map.frame();
            map.move_to(from + Vector::new(20.0, 0.0) * step as f32);
        }
        map.frames(10);
        let at = map.at(&Key::Root);
        map.mouse(mouse::Event::ButtonReleased(LEFT), map.pointer);
        map.rest();
        assert!(map.at(&Key::Root).distance(at) < 0.05);
    }

    #[test]
    fn a_drag_ends_with_the_focus_of_the_window_and_the_map_is_told_to_rest() {
        let mut map = Drive::new(sample(60).0);
        map.mouse(mouse::Event::ButtonPressed(LEFT), MIDDLE);
        map.move_to(MIDDLE + Vector::new(50.0, 0.0));
        map.rest();
        map.send(Event::Window(window::Event::Unfocused));
        assert!(map.asks);
        assert_eq!(map.frame(), vec![MapEvent::Changed]);
        assert!(!map.asks);
        map.send(Event::Window(window::Event::Unfocused));
        assert!(!map.asks);
    }

    #[test]
    fn nothing_is_hovered_once_the_pointer_has_left_the_window() {
        let mut map = Drive::new(sample(60).0);
        let repo = map.first(Kind::Repo);
        let at = map.look_at(&repo);
        map.move_to(at);
        map.frame();
        let outside = Point::new(-20.0, 5.0);
        map.mouse(mouse::Event::CursorLeft, outside);
        assert!(map.asks);
        map.frame();
        map.mouse(mouse::Event::CursorLeft, outside);
        assert!(!map.asks);
        // Back on the same node its box has to appear again.
        map.move_to(at);
        assert!(map.asks);
    }

    #[test]
    fn a_held_key_opens_and_chooses_once() {
        use keyboard::key::Named;
        let mut map = Drive::new(sample(60).0);
        map.focus();
        let (commit, files) = three_files(&map.tree);
        map.state.borrow_mut().command(&map.tree, Command::Show(commit.clone()));
        map.rest();
        assert_eq!(map.named(Named::Enter), vec![MapEvent::Toggle(commit)]);
        assert_eq!(map.press_or_hold(keyboard::Key::Named(Named::Enter), true), vec![]);
        map.named(Named::Space);
        map.press_or_hold(keyboard::Key::Named(Named::Space), true);
        assert_eq!(map.chosen(), files);
        // Escape undoes one thing per press.
        map.named(Named::Escape);
        map.press_or_hold(keyboard::Key::Named(Named::Escape), true);
        assert!(map.chosen().is_empty() && map.selected().is_some());
        // Zooming goes on while its key is held.
        map.rest();
        let start = map.scale();
        map.press_or_hold(keyboard::Key::Character("+".into()), true);
        map.rest();
        assert!(map.scale() > start);
    }

    #[test]
    fn a_closed_pull_request_opens_with_its_card_in_view() {
        for (branch, late) in [
            (Branch::NotLoaded, 0),
            (Branch::NotLoaded, 6),
            (Branch::Loaded, 0),
            (Branch::Loaded, 6),
        ] {
            let tree = sample(200).0;
            let holds = |node: &&crate::explore::tree::Node| {
                node.kind == Kind::Pr && !node.children.is_empty()
            };
            let pull = tree.nodes().iter().find(holds).expect("one with comments").key.clone();
            let mut map = Drive::new(closed(tree, &pull, branch));
            let at = map.look_at(&pull);
            let events = map.click(at);
            assert_eq!(events.len(), 1);
            map.frames(late);
            map.answer(events);
            map.rest();
            let state = map.state.borrow();
            let card = state.cards.all().next().expect("a card").rect();
            let node = state.layout()[map.tree.find(&pull).unwrap()].unwrap();
            for part in [node, card] {
                let low = state.camera.to_screen(part.position());
                let high = state.camera.to_screen(part.position() + Vector::new(part.width, part.height));
                let seen = Rectangle::with_size(VIEW);
                assert!(seen.contains(low) && seen.contains(high), "late {late}: {low:?} {high:?}");
            }
        }
    }

    #[test]
    fn a_press_stops_a_flight_where_it_is() {
        let mut map = Drive::new(sample(60).0);
        map.state.borrow_mut().command(&map.tree, Command::ZoomTo(2.0));
        map.frames(5);
        let empty = Point::new(5.0, 5.0);
        map.mouse(mouse::Event::ButtonPressed(LEFT), empty);
        let scale = map.scale();
        assert!(scale > 0.6 && scale < 1.9);
        map.mouse(mouse::Event::ButtonReleased(LEFT), empty);
        map.rest();
        assert_eq!(map.scale(), scale);
    }

    #[test]
    fn the_state_outlives_the_widget() {
        let mut map = Drive::new(sample(60).0);
        let (_, files) = three_files(&map.tree);
        let at = map.look_at(&files[1]);
        map.click(at);
        map.rest();
        map.state.borrow_mut().cards.larger();
        map.rest();
        let kept = |map: &Drive| {
            let state = map.state.borrow();
            (state.camera.state(), state.selected.clone(), state.cards.text_px())
        };
        let (before, chosen) = (kept(&map), map.chosen());

        let cache = std::mem::take(&mut map.cache);
        let away: Element<'_, MapEvent> = Space::new().into();
        let ui: Ui<'_> = UserInterface::build(away, VIEW, cache, &mut map.renderer);
        map.cache = ui.into_cache();
        assert_eq!(map.rest(), 1, "nothing starts to move on the way back");
        assert_eq!((kept(&map), map.chosen()), (before, chosen));
    }

    #[test]
    fn new_nodes_leave_the_view_alone_and_old_ones_start_where_they_were() {
        let (tree, details) = sample(200);
        let mut map = Drive::new(tree);
        let (_, files) = three_files(&map.tree);
        let at = map.look_at(&files[0]);
        map.click(at);
        map.state.borrow_mut().cards.larger();
        map.rest();
        let kept = |map: &Drive| {
            let state = map.state.borrow();
            (state.camera.state(), state.selected.clone(), state.cards.text_px())
        };
        let before = kept(&map);
        let places: Vec<(Key, Point)> =
            map.tree.nodes().iter().map(|node| (node.key.clone(), map.at(&node.key))).collect();

        // Ten more files on the first commit.
        let (repo, sha, detail) = &details[0];
        let more: Vec<Arc<FileDiff>> = (0..10)
            .map(|i| Arc::new(FileDiff { path: format!("more/{i}.rs"), ..(*detail.files[0]).clone() }))
            .collect();
        map.tree.add_files(repo, sha, &more, false);
        map.send(Event::Window(window::Event::RedrawRequested(map.now)));
        assert_eq!(kept(&map), before);
        for (key, place) in &places {
            assert!(map.at(key).distance(*place) < 0.05, "{key:?} jumped");
        }
        map.rest();
        assert_eq!(kept(&map), before);
        let moved = places.iter().filter(|(key, place)| map.at(key).distance(*place) > 10.0).count();
        assert!(moved > 50, "{moved} nodes made room");
    }

    /// What an operation is told of the map.
    #[derive(Default)]
    struct Audit {
        texts: Vec<(Rectangle, String)>,
        focusable: usize,
    }

    impl Operation for Audit {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn text(&mut self, _: Option<&iced::widget::Id>, bounds: Rectangle, text: &str) {
            self.texts.push((bounds, text.to_string()));
        }
        fn focusable(
            &mut self,
            id: Option<&iced::widget::Id>,
            _: Rectangle,
            _: &mut dyn Focusable,
        ) {
            assert_eq!(id, Some(&MAP_ID.into()));
            self.focusable += 1;
        }
    }

    #[test]
    fn labels_and_focus_are_told_to_operations() {
        let mut map = Drive::new(sample(60).0);
        let (_, files) = three_files(&map.tree);
        map.look_at(&files[0]);
        let mut audit = Audit::default();
        map.with_ui(|ui, renderer, _| ui.operate(renderer, &mut audit));
        assert_eq!(audit.focusable, 1);
        let window = Rectangle::new(Point::ORIGIN + OFFSET, VIEW);
        assert!(audit.texts.iter().all(|(bounds, _)| bounds.is_within(&window)));
        let node = map.tree.get(&files[0]).unwrap();
        let at = map.at(&files[0]) + OFFSET;
        for text in [&node.title, &node.detail] {
            assert!(audit.texts.iter().any(|(bounds, shown)| shown == text && bounds.contains(at)));
        }
        let shown = audit.texts.len();
        assert!(shown > 5 && shown < 60, "{shown}: only what is in view");
    }

    #[test]
    fn keys_do_nothing_without_focus() {
        let mut map = Drive::new(sample(60).0);
        let before = map.state.borrow().camera.state();
        let press = |map: &mut Drive| {
            for key in ["f", "0", "+", "-"] {
                map.letter(key);
            }
            map.named(keyboard::key::Named::ArrowRight);
            map.rest();
        };
        press(&mut map);
        assert_eq!((map.selected(), map.state.borrow().camera.state()), (None, before));
        // A click beside the map takes the focus away again.
        map.click(Point::new(5.0, 5.0));
        map.click(Point::new(-20.0, 5.0));
        press(&mut map);
        assert_eq!((map.selected(), map.state.borrow().camera.state()), (None, before));
        map.click(Point::new(5.0, 5.0));
        press(&mut map);
        assert_eq!(map.selected(), Some(Key::Root));
    }

    #[test]
    fn keys_with_ctrl_or_alt_are_not_for_the_map() {
        let mut map = Drive::new(sample(60).0);
        map.focus();
        for modifiers in [keyboard::Modifiers::CTRL, keyboard::Modifiers::ALT] {
            let start = map.scale();
            map.hold(modifiers);
            map.letter("+");
            map.hold(keyboard::Modifiers::empty());
            map.rest();
            assert_eq!(map.scale(), start);
        }
    }

    #[test]
    fn the_keys_walk_open_choose_and_zoom() {
        use keyboard::key::Named;
        let mut map = Drive::new(sample(60).0);
        map.focus();
        for kind in [Kind::Root, Kind::Repo, Kind::Day, Kind::Commit] {
            assert_eq!(map.named(Named::ArrowRight), vec![]);
            map.rest();
            let key = map.selected().expect("something is selected");
            assert_eq!(map.tree.get(&key).unwrap().kind, kind);
            assert!(Rectangle::with_size(VIEW).contains(map.at(&key)));
        }
        let commit = map.selected().unwrap();
        map.named(Named::ArrowDown);
        assert_ne!(map.selected(), Some(commit.clone()));
        map.named(Named::ArrowUp);
        assert_eq!(map.selected(), Some(commit.clone()));
        map.named(Named::ArrowLeft);
        assert!(matches!(map.selected(), Some(Key::Day(..))));
        map.named(Named::ArrowRight);

        assert_eq!(map.named(Named::Enter), vec![MapEvent::Toggle(commit.clone())]);
        let files = map.tree.files(&commit);
        map.named(Named::Space);
        assert_eq!(map.chosen(), files);
        map.named(Named::Space);
        assert_eq!(map.chosen(), vec![]);
        // Space on what is no file chooses nothing.
        map.named(Named::ArrowLeft);
        map.named(Named::Space);
        assert_eq!(map.chosen(), vec![]);

        map.letter("0");
        map.rest();
        assert!((map.scale() - 1.0).abs() < 1e-3);
        map.letter("+");
        map.rest();
        assert!((map.scale() - 1.25).abs() < 2e-3, "{}", map.scale());
        map.letter("-");
        map.rest();
        assert!((map.scale() - 1.0).abs() < 2e-3);
        map.letter("f");
        map.rest();
        let all = map.state.borrow().layout().iter().flatten().count();
        let seen = map.tree.nodes().iter().filter(|node| {
            Rectangle::with_size(VIEW).contains(map.at(&node.key))
        });
        assert_eq!(seen.count(), all);
        map.named(Named::Backspace);
        map.rest();
        assert!((map.scale() - 1.0).abs() < 2e-3, "back from F: {}", map.scale());
    }

    #[test]
    fn key_0_ends_at_100_percent_whatever_the_camera_is_doing() {
        let mut map = Drive::new(sample(600).0);
        map.focus();
        for frames in [0, 6] {
            for _ in 0..3 {
                map.wheel(1.0, MIDDLE);
            }
            map.frames(frames);
            map.letter("0");
            map.rest();
            assert!((map.scale() - 1.0).abs() < 1e-3, "after {frames}: {}", map.scale());
        }
        map.letter("f");
        map.letter("0");
        map.frames(2);
        map.letter("0");
        map.rest();
        assert!((map.scale() - 1.0).abs() < 1e-3, "{}", map.scale());
    }

    #[test]
    fn the_glide_takes_the_speed_of_the_last_moments() {
        let start = Instant::now();
        let ms = |ms: u64| start + Duration::from_millis(ms);
        let drag = |path: &[(u64, f32)]| {
            let mut drag = Drag::default();
            for &(at, x) in path {
                drag.move_to(Point::new(x, 0.0), ms(at));
            }
            drag
        };
        let steady: Vec<(u64, f32)> = (0..=20).map(|i| (i * 10, i as f32 * 5.0)).collect();
        assert!((drag(&steady).speed(ms(200)).x - 500.0).abs() < 1.0);
        // Two events handled together after a stall of 40 ms are no throw.
        let late = drag(&[(0, 0.0), (10, 5.0), (20, 10.0), (60, 25.0), (60, 30.0)]);
        assert!((late.speed(ms(60)).x - 500.0).abs() < 1.0, "{:?}", late.speed(ms(60)));
        // Rested before the release.
        assert_eq!(drag(&steady).speed(ms(300)), Vector::ZERO);
        assert_eq!(drag(&[(0, 0.0)]).speed(ms(0)), Vector::ZERO);
    }

    fn fill_first(map: &mut Drive) -> CardId {
        let id = map.state.borrow().cards.all().next().expect("a card").id;
        map.state.borrow_mut().fill(id);
        map.rest();
        id
    }

    #[test]
    fn escape_undoes_the_fill_then_the_cards_then_the_selection() {
        use keyboard::key::Named::Escape;
        let mut map = Drive::new(sample(60).0);
        map.focus();
        let file = map.first(Kind::File);
        let at = map.look_at(&file);
        map.click(at);
        map.rest();
        let camera = map.state.borrow().camera.state();
        fill_first(&mut map);
        assert_ne!(map.state.borrow().camera.state(), camera);
        map.named(Escape);
        map.rest();
        assert_eq!(map.state.borrow().cards.filled(), None);
        assert_eq!(map.state.borrow().camera.state(), camera);
        assert_eq!((map.chosen(), map.selected()), (vec![file.clone()], Some(file.clone())));
        map.named(Escape);
        assert_eq!((map.chosen(), map.selected()), (vec![], Some(file)));
        map.named(Escape);
        assert_eq!(map.selected(), None);
    }

    #[test]
    fn a_filled_card_holds_the_map_and_follows_the_window() {
        let mut map = Drive::new(sample(60).0);
        map.focus();
        let file = map.first(Kind::File);
        let at = map.look_at(&file);
        map.click(at);
        map.rest();
        let id = fill_first(&mut map);
        let covers = |map: &Drive| {
            let state = map.state.borrow();
            let card = state.cards.get(id).unwrap().rect();
            let at = state.camera.to_screen(card.position());
            assert!((state.scale() - 1.0).abs() < 1e-3);
            assert!((at.x - 10.0).abs() < 0.1 && (at.y - 10.0).abs() < 0.1, "{at:?}");
            assert!((card.width - (map.view.width - 20.0)).abs() < 0.1);
            assert!((card.height - (map.view.height - 20.0)).abs() < 0.1);
        };
        covers(&map);
        map.wheel(2.0, MIDDLE);
        for key in ["+", "f", "0"] {
            map.letter(key);
        }
        map.mouse(mouse::Event::ButtonPressed(LEFT), MIDDLE);
        map.move_to(MIDDLE + Vector::new(50.0, 50.0));
        map.mouse(mouse::Event::ButtonReleased(LEFT), MIDDLE);
        map.rest();
        covers(&map);
        map.view = Size::new(700.0, 480.0);
        map.rest();
        covers(&map);
        assert_eq!(map.selected(), Some(file));
    }

    #[test]
    fn at_rest_the_map_asks_for_no_frame() {
        let mut map = Drive::new(sample(200).0);
        assert!(!map.asks);
        for _ in 0..20 {
            assert_eq!(map.frame(), vec![]);
            assert!(!map.asks);
        }
        // Moving the pointer over empty space neither; over a node its box has to appear.
        map.move_to(Point::new(5.0, 5.0));
        assert!(!map.asks);
        let repo = map.first(Kind::Repo);
        let at = map.look_at(&repo);
        map.move_to(at);
        assert!(map.asks);
        map.frame();
        map.move_to(at + Vector::new(1.0, 0.0));
        assert!(!map.asks);
    }

    #[test]
    fn a_change_is_told_when_the_map_has_come_to_rest() {
        let mut map = Drive::new(sample(60).0);
        map.wheel(1.0, MIDDLE);
        let mut told = Vec::new();
        for _ in 0..200 {
            let events = map.frame();
            assert!(events.is_empty() || !map.asks, "told in motion");
            told.extend(events);
        }
        assert_eq!(told, vec![MapEvent::Changed]);
        let repo = map.first(Kind::Repo);
        let at = map.look_at(&repo);
        map.mouse(mouse::Event::ButtonPressed(LEFT), at);
        let events = map.mouse(mouse::Event::ButtonReleased(LEFT), at);
        assert_eq!(events, vec![MapEvent::Changed], "a new selection is told at once");
    }

    #[test]
    fn without_motion_one_frame_ends_everything() {
        let mut map = Drive::new(sample(200).0);
        map.still = true;
        map.focus();
        let file = map.first(Kind::File);
        let repo = map.first(Kind::Repo);
        let steps: [&dyn Fn(&mut Drive); 6] = [
            &|map| map.wheel(1.0, MIDDLE),
            &|map| drop(map.letter("f")),
            &|map| {
                let at = map.at(&file);
                map.click(at);
            },
            &|map| {
                fill_first(map);
            },
            &|map| drop(map.named(keyboard::key::Named::Escape)),
            &|map| map.tree.set_open(&repo, false),
        ];
        for (i, step) in steps.iter().enumerate() {
            step(&mut map);
            map.frame();
            assert!(!map.asks, "step {i} still moves");
            let state = map.state.borrow();
            let settled = state.drawn().iter().zip(state.layout()).all(|(drawn, rect)| {
                drawn.map(|node| node.rect) == *rect && drawn.is_none_or(|node| node.alpha == 1.0)
            });
            assert!(settled, "step {i}");
            assert!(state.lit().iter().all(|&lit| lit == 1.0 || lit == 0.5));
            assert!(state.selection_age() >= 0.6, "step {i}: no pulse and no ring");
        }
    }

    #[test]
    fn the_software_renderer_never_animates() {
        let tree = sample(60).0;
        let state = RefCell::new(MapState::new());
        let mut rig = crate::widgets::test_rig::Rig::new(400.0, 300.0);
        for ms in [0, 16] {
            rig.frame(ms, map(&tree, &state, &Known::default(), false, true, true));
        }
        assert!(!rig.frame(32, map(&tree, &state, &Known::default(), false, true, true)).asks);
        assert_eq!(state.borrow().drawn().iter().flatten().count(), tree.nodes().len());
    }

    #[test]
    fn a_press_finds_the_node_where_it_is_drawn_in_motion() {
        let tree = sample(60).0;
        let repo = tree.nodes().iter().find(|node| node.kind == Kind::Repo).unwrap().key.clone();
        let mut map = Drive::new(closed(tree, &Key::Root, Branch::Loaded));
        map.tree.set_open(&Key::Root, true);
        map.frames(8);
        let node = map.tree.find(&repo).unwrap();
        let (now, end) = {
            let state = map.state.borrow();
            (state.drawn()[node].expect("on its way").rect, state.layout()[node].unwrap())
        };
        assert!(now.x < end.x - 5.0, "{now:?} {end:?}");
        let (corner, beyond) = {
            let camera = map.state.borrow().camera;
            (
                camera.to_screen(Point::new(now.x + now.width - 3.0, now.center_y())),
                camera.to_screen(Point::new(end.x + end.width - 2.0, end.center_y())),
            )
        };
        let state = map.state.borrow();
        let scene = Scene::new(&map.tree, &state, VIEW, None);
        assert_eq!(scene.hit(corner).map(|hit| hit.node), Some(node));
        assert_ne!(scene.hit(beyond).map(|hit| hit.node), Some(node));
    }

    /// Prints what a frame costs on the CPU while zooming and panning, without rasterising.
    #[test]
    #[ignore = "a measurement; run it alone with --nocapture"]
    fn cost_of_a_frame() {
        for nodes in [600, 2000] {
            let mut map = Drive::new(sample(nodes).0);
            map.view = Size::new(1900.0, 980.0);
            let middle = Point::new(950.0, 490.0);
            map.state.borrow_mut().command(&map.tree, Command::Fit);
            map.rest();
            let (_, files) = three_files(&map.tree);
            let node = map.tree.find(&files[0]).unwrap();
            let centre = map.state.borrow().layout()[node].unwrap().center();
            for (what, rounds) in [("zoom", 3), ("pan", 3)] {
                for round in 0..rounds {
                    let mut costs = Vec::new();
                    for frame in 0..=40 {
                        {
                            let camera = &mut map.state.borrow_mut().camera;
                            let out = if what == "zoom" { frame as f32 / -20.0 } else { -1.0 };
                            camera.fly_to(centre, middle, out.exp2());
                            camera.jump();
                            if what == "pan" {
                                camera.pan(Vector::new(frame as f32 * 7.0, frame as f32 * 5.0));
                            }
                        }
                        let window = Size::new(map.view.width + OFFSET.x, map.view.height + OFFSET.y);
                        iced::advanced::Renderer::reset(&mut map.renderer, Rectangle::with_size(window));
                        map.now += Duration::from_millis(16);
                        let event = Event::Window(window::Event::RedrawRequested(map.now));
                        let start = Instant::now();
                        map.with_ui(|ui, renderer, cursor| {
                            let mut told = Vec::new();
                            let _ = ui.update(&[event], cursor, renderer, &mut clipboard::Null, &mut told);
                            let style = renderer::Style { text_color: theme::role::LABEL };
                            ui.draw(renderer, &theme::dark_theme(), &style, cursor);
                        });
                        costs.push(start.elapsed().as_secs_f32() * 1000.0);
                    }
                    costs.sort_by(f32::total_cmp);
                    println!(
                        "{nodes} nodes, {what} {round}: p50 {:.1} p95 {:.1} max {:.1} ms",
                        costs[20], costs[38], costs[40]
                    );
                }
            }
        }
    }

    /// Writes pictures for the eye to the folder named by `EXPLORE_PNG_DIR`.
    #[test]
    #[ignore = "checks nothing by itself; run it with EXPLORE_PNG_DIR set"]
    fn pictures_of_the_map() {
        let folder = std::env::var_os("EXPLORE_PNG_DIR").expect("EXPLORE_PNG_DIR");
        let folder = std::path::PathBuf::from(folder);
        let mut map = Drive::new(sample(200).0);
        map.view = Size::new(1360.0, 860.0);
        let middle = Point::new(680.0, 430.0);
        let (commit, files) = three_files(&map.tree);
        let save = |map: &mut Drive, name: &str| {
            let rgba = map.draw();
            let size = (map.view.width + OFFSET.x, map.view.height + OFFSET.y);
            let picture = image::RgbaImage::from_raw(size.0 as u32, size.1 as u32, rgba);
            picture.expect("a whole picture").save(folder.join(name)).expect("saved");
        };
        let zoom = |map: &mut Drive, scale: f32| {
            let node = map.tree.find(&commit).unwrap();
            let mut state = map.state.borrow_mut();
            let at = state.layout()[node].unwrap().center();
            state.camera.fly_to(at, middle, scale);
        };
        for (scale, name) in [(1.0, "map-100.png"), (0.6, "map-60.png"), (0.25, "map-25.png")] {
            zoom(&mut map, scale);
            map.rest();
            save(&mut map, name);
        }
        map.state.borrow_mut().click(&map.tree, &files[0], false);
        map.state.borrow_mut().click(&map.tree, &files[1], true);
        map.rest();
        save(&mut map, "map-chosen.png");
        let repo = map.first(Kind::Repo);
        map.state.borrow_mut().command(&map.tree, Command::Show(repo));
        map.frames(16);
        save(&mut map, "map-flight.png");
        map.state.borrow_mut().command(&map.tree, Command::Fit);
        map.rest();
        save(&mut map, "map-fit.png");
    }
}
