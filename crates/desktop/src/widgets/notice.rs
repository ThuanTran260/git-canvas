//! Banners and strips that open their place.
//!
//! The place under (or above) some content opens its height on a spring and pushes what
//! follows, while what stands in it fades in, drawn with its own alpha. When there is nothing
//! to show any more, the last thing stays while the place closes. The springs live in the
//! widget tree. A place is simply at its end state on its first layout, after a resize, off
//! screen, with reduced motion and with a software renderer or GPU. While a button or a finger is
//! down, a change waits for the release, so nothing slips from under the pointer; with motion
//! or without. A release may never arrive, so the wait ends after [`LONGEST_WAIT`].

use std::panic::Location;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::widget::Space;
use iced::{mouse, touch, window, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme,
    Vector};

use crate::motion::{self, FrameClock, Spring, GLIDE_STIFFNESS};
use crate::views::steps::banner_faded;

/// Seconds the text and fill take to fade in or out.
const FADE_SECS: f32 = 0.2;
/// A height this close to its target (px) and this slow (px/s) has landed.
const LAND_DISTANCE: f32 = 0.5;
const LAND_SPEED: f32 = 5.0;
/// The longest a change waits for a release.
const LONGEST_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    pub accent: Color,
}

impl Notice {
    pub fn new(text: impl Into<String>, accent: Color) -> Self {
        Self { text: git_canvas_core::browse::patch::drawable(&text.into()), accent }
    }
}

/// `content` with a banner under it, `gap` px apart, while `notice` is some. Always the same
/// tree shape, so it can open and close.
#[track_caller]
pub fn with_notice<'a, M: 'a>(
    content: Option<Element<'a, M>>,
    notice: Option<Notice>,
    gap: f32,
) -> Element<'a, M> {
    notice_place(content, notice, gap).into()
}

#[track_caller]
fn notice_place<'a, M: 'a>(
    content: Option<Element<'a, M>>,
    notice: Option<Notice>,
    gap: f32,
) -> Place<'a, Notice, M> {
    let content = content.unwrap_or_else(|| Space::new().into());
    with_strip(content, notice, gap, |notice, alpha| {
        banner_faded(notice.text.clone(), notice.accent, alpha)
    })
}

/// Like [`with_notice`] for anything else that comes and goes: `build` makes what stands in
/// the place from `key` at an opacity. The last key is kept while the place closes.
#[track_caller]
pub fn with_strip<'a, K, M: 'a>(
    content: Element<'a, M>,
    key: Option<K>,
    gap: f32,
    build: impl Fn(&K, f32) -> Element<'a, M> + 'a,
) -> Place<'a, K, M> {
    Place {
        content,
        wanted: key,
        build: Box::new(build),
        gap,
        above: false,
        still_in_software: true,
        site: Location::caller(),
        current: None,
        previous: None,
    }
}

/// Makes what stands in a place from its key, at an opacity.
type Build<'a, K, M> = Box<dyn Fn(&K, f32) -> Element<'a, M> + 'a>;

/// Some content and the place that opens beside it.
pub struct Place<'a, K, M> {
    content: Element<'a, M>,
    /// What the view asks to show.
    wanted: Option<K>,
    build: Build<'a, K, M>,
    gap: f32,
    above: bool,
    still_in_software: bool,
    /// Where the view made this place: state handed over from another one starts afresh.
    site: &'static Location<'static>,
    /// What stands in the place, and what it is fading from; built by `layout`.
    current: Option<Element<'a, M>>,
    previous: Option<Element<'a, M>>,
}

struct State<K> {
    site: Option<&'static Location<'static>>,
    /// What is in the place; kept while it closes.
    key: Option<K>,
    /// What `key` is fading in over.
    before: Option<K>,
    shown: bool,
    /// Height of the place, gap included.
    height: Spring,
    alpha: f32,
    /// Share of the cross-fade from `before` to `key`.
    swap: f32,
    clock: FrameClock,
    /// The mouse buttons and fingers that are down.
    buttons: Vec<mouse::Button>,
    fingers: Vec<touch::Finger>,
    /// When a change was first seen to be waiting for them.
    since: Option<Instant>,
    /// Width of the last layout.
    width: f32,
    /// False until the first layout.
    placed: bool,
}

impl<K> Default for State<K> {
    fn default() -> Self {
        Self {
            site: None,
            key: None,
            before: None,
            shown: false,
            height: Spring::new(0.0, GLIDE_STIFFNESS),
            alpha: 0.0,
            swap: 1.0,
            clock: FrameClock::default(),
            buttons: Vec::new(),
            fingers: Vec::new(),
            since: None,
            width: 0.0,
            placed: false,
        }
    }
}

impl<K: PartialEq> State<K> {
    /// Whether the view asks for something else than what is in the place.
    fn behind(&self, wanted: &Option<K>) -> bool {
        match wanted {
            Some(wanted) => !self.shown || self.key.as_ref() != Some(wanted),
            None => self.shown,
        }
    }

    fn is_down(&self) -> bool {
        !self.buttons.is_empty() || !self.fingers.is_empty()
    }

    fn let_go(&mut self) {
        self.buttons.clear();
        self.fingers.clear();
    }

    fn goal(&self) -> f32 {
        if self.shown {
            1.0
        } else {
            0.0
        }
    }

    fn is_moving(&self) -> bool {
        !self.height.is_settled() || self.alpha != self.goal() || self.swap < 1.0
    }

    /// Puts everything at its end state.
    fn land(&mut self) {
        self.height.snap();
        self.alpha = self.goal();
        self.swap = 1.0;
        self.before = None;
        self.clock = FrameClock::default();
    }

    fn step(&mut self, now: Instant) {
        let dt = self.clock.dt(now);
        self.height.step(dt);
        if (self.height.value - self.height.target).abs() < LAND_DISTANCE
            && self.height.velocity.abs() < LAND_SPEED
        {
            self.height.snap();
        }
        let fade = dt / FADE_SECS;
        self.alpha = if self.shown {
            (self.alpha + fade).min(1.0)
        } else {
            (self.alpha - fade).max(0.0)
        };
        self.swap = (self.swap + fade).min(1.0);
        if self.swap >= 1.0 {
            self.before = None;
        }
        self.clock.mark(now, self.is_moving());
    }
}

impl<K, M> Place<'_, K, M> {
    /// The place opens above the content instead of under it.
    pub fn above(mut self) -> Self {
        self.above = true;
        self
    }

    #[cfg(test)]
    fn moving_in_software(mut self) -> Self {
        self.still_in_software = false;
        self
    }
}

impl<'a, K, M> From<Place<'a, K, M>> for Element<'a, M>
where
    K: Clone + PartialEq + 'static,
    M: 'a,
{
    fn from(place: Place<'a, K, M>) -> Self {
        Element::new(place)
    }
}

/// Children of the tree and of the layout: the content, what is in the place, what that is
/// fading from. The last two are there only while there is something.
const CONTENT: usize = 0;
const CURRENT: usize = 1;
const PREVIOUS: usize = 2;

impl<K, M> Widget<M, Theme, Renderer> for Place<'_, K, M>
where
    K: Clone + PartialEq + 'static,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<K>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<K> { site: Some(self.site), ..State::default() })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content), Tree::empty(), Tree::empty()]
    }

    fn diff(&self, tree: &mut Tree) {
        if tree.state.downcast_ref::<State<K>>().site != Some(self.site) {
            tree.state = self.state();
            tree.children = self.children();
            return;
        }
        tree.children[CONTENT].diff(self.content.as_widget());
    }

    fn size(&self) -> Size<Length> {
        let content = self.content.as_widget().size_hint();
        Size::new(content.width.enclose(Length::Fill), content.height)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let content = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[CONTENT], renderer, limits);
        let width = limits.max().width;
        let still = motion::reduced_motion()
            || motion::software_gpu()
            || (self.still_in_software && motion::stands_still(renderer));

        let state = tree.state.downcast_mut::<State<K>>();
        // Only a first layout and a resize go past a press; `still` takes the travel out of
        // a change, not the wait.
        let fresh = !state.placed || (state.width - width).abs() > 0.5;
        let jump = still || fresh;
        state.placed = true;
        state.width = width;
        if (!state.is_down() || fresh) && state.behind(&self.wanted) {
            if let Some(wanted) = &self.wanted {
                if state.key.as_ref() != Some(wanted) {
                    let old = state.key.replace(wanted.clone());
                    // A fade under way carries on: starting it over at every change would
                    // keep a text that follows the typing faint for as long as one types.
                    if state.swap >= 1.0 {
                        state.before = old.filter(|_| state.alpha > 0.0);
                        state.swap = if state.before.is_some() { 0.0 } else { 1.0 };
                    }
                }
                state.shown = true;
            } else {
                state.shown = false;
            }
        }
        if jump {
            state.alpha = state.goal();
            state.swap = 1.0;
            state.before = None;
        }

        // Closed for good: there is nothing left to build.
        if !state.shown && state.height.value == 0.0 && state.alpha == 0.0 {
            state.key = None;
        }

        let build = &self.build;
        self.current = state.key.as_ref().map(|key| build(key, state.alpha * state.swap));
        self.previous =
            state.before.as_ref().map(|key| build(key, state.alpha * (1.0 - state.swap)));
        let lay = |element: &mut Option<Element<'_, M>>, tree: &mut Tree| match element {
            Some(element) => {
                tree.diff(element.as_widget());
                element.as_widget_mut().layout(tree, renderer, &limits.loose())
            }
            None => layout::Node::new(Size::ZERO),
        };
        let current = lay(&mut self.current, &mut tree.children[CURRENT]);
        let previous = lay(&mut self.previous, &mut tree.children[PREVIOUS]);

        let target = if state.shown { current.size().height + self.gap } else { 0.0 };
        state.height.set_target(target);
        if jump {
            state.land();
        }
        let place = state.height.value.max(0.0);

        let size = Size::new(
            content.size().width.max(current.size().width),
            content.size().height + place,
        );
        let (content_y, place_y) = if self.above {
            (place, 0.0)
        } else {
            (0.0, content.size().height + self.gap)
        };
        layout::Node::with_children(
            size,
            vec![
                content.translate(Vector::new(0.0, content_y)),
                current.translate(Vector::new(0.0, place_y)),
                previous.translate(Vector::new(0.0, place_y)),
            ],
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let layouts: Vec<_> = layout.children().collect();
        self.content.as_widget().draw(
            &tree.children[CONTENT],
            renderer,
            theme,
            style,
            layouts[CONTENT],
            cursor,
            viewport,
        );
        let state = tree.state.downcast_ref::<State<K>>();
        let place = place_bounds(layout.bounds(), layouts[CONTENT].bounds(), self.above);
        let Some(clip) = place.intersection(viewport) else {
            return;
        };
        let cursor = if state.shown { inside(cursor, place) } else { mouse::Cursor::Unavailable };
        // At rest on its end state everything fits, and needs no layer of its own.
        let fits = [CURRENT, PREVIOUS].iter().all(|&at| {
            let bounds = layouts[at].bounds();
            bounds.height == 0.0 || bounds.y + bounds.height <= place.y + place.height + 0.5
        });
        let both = |renderer: &mut Renderer| {
            for (element, at) in [(&self.previous, PREVIOUS), (&self.current, CURRENT)] {
                if let Some(element) = element {
                    element.as_widget().draw(
                        &tree.children[at],
                        renderer,
                        theme,
                        style,
                        layouts[at],
                        cursor,
                        &clip,
                    );
                }
            }
        };
        if fits {
            both(renderer);
        } else {
            renderer.with_layer(clip, both);
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let shown = tree.state.downcast_ref::<State<K>>().shown;
        let layouts: Vec<_> = layout.children().collect();
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[CONTENT],
                layouts[CONTENT],
                renderer,
                operation,
            );
            if let Some(current) = self.current.as_mut().filter(|_| shown) {
                current.as_widget_mut().operate(
                    &mut tree.children[CURRENT],
                    layouts[CURRENT],
                    renderer,
                    operation,
                );
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let layouts: Vec<_> = layout.children().collect();
        self.content.as_widget_mut().update(
            &mut tree.children[CONTENT],
            event,
            layouts[CONTENT],
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        let state = tree.state.downcast_mut::<State<K>>();
        // What leaves hears the window only, never the person.
        if state.shown || matches!(event, Event::Window(_)) {
            if let Some(current) = self.current.as_mut() {
                let place = place_bounds(layout.bounds(), layouts[CONTENT].bounds(), self.above);
                let cursor =
                    if state.shown { inside(cursor, place) } else { mouse::Cursor::Unavailable };
                current.as_widget_mut().update(
                    &mut tree.children[CURRENT],
                    event,
                    layouts[CURRENT],
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    viewport,
                );
            }
        }

        let was_down = state.is_down();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => state.buttons.push(*button),
            Event::Mouse(mouse::Event::ButtonReleased(button)) => {
                state.buttons.retain(|held| held != button);
            }
            Event::Touch(touch::Event::FingerPressed { id, .. }) => state.fingers.push(*id),
            Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) => state.fingers.retain(|held| held != id),
            // A release outside the window may never arrive.
            Event::Window(window::Event::Unfocused) => state.let_go(),
            Event::Window(window::Event::RedrawRequested(now)) => {
                if state.is_down() && state.behind(&self.wanted) {
                    let until = *state.since.get_or_insert(*now) + LONGEST_WAIT;
                    if *now < until {
                        shell.request_redraw_at(until);
                    } else {
                        state.let_go();
                        state.since = None;
                        shell.invalidate_layout();
                        shell.request_redraw();
                    }
                } else {
                    state.since = None;
                }
                if !state.is_moving() {
                    return;
                }
                let bounds = layout.bounds();
                if bounds.y >= viewport.y + viewport.height || bounds.y + bounds.height < viewport.y
                {
                    state.land();
                    shell.invalidate_layout();
                    return;
                }
                state.step(*now);
                shell.invalidate_layout();
                if state.is_moving() {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
        if was_down && !state.is_down() {
            state.since = None;
            if state.behind(&self.wanted) {
                shell.invalidate_layout();
                shell.request_redraw();
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let layouts: Vec<_> = layout.children().collect();
        let content = self.content.as_widget().mouse_interaction(
            &tree.children[CONTENT],
            layouts[CONTENT],
            cursor,
            viewport,
            renderer,
        );
        let shown = tree.state.downcast_ref::<State<K>>().shown;
        match self.current.as_ref().filter(|_| shown) {
            Some(current) if content == mouse::Interaction::None => {
                let place = place_bounds(layout.bounds(), layouts[CONTENT].bounds(), self.above);
                current.as_widget().mouse_interaction(
                    &tree.children[CURRENT],
                    layouts[CURRENT],
                    inside(cursor, place),
                    viewport,
                    renderer,
                )
            }
            _ => content,
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        // Banners and strips open no overlay of their own.
        self.content.as_widget_mut().overlay(
            &mut tree.children[CONTENT],
            layout.children().next()?,
            renderer,
            viewport,
            translation,
        )
    }
}

/// The part of the widget that is the place, gap included.
fn place_bounds(whole: Rectangle, content: Rectangle, above: bool) -> Rectangle {
    let height = whole.height - content.height;
    let y = if above { whole.y } else { content.y + content.height };
    Rectangle { y, height, ..whole }
}

/// The cursor, only while it is over what can be seen of the place.
fn inside(cursor: mouse::Cursor, place: Rectangle) -> mouse::Cursor {
    if cursor.is_over(place) {
        cursor
    } else {
        mouse::Cursor::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::{button, column, container, space, text};
    use iced::{mouse, window, Background, Element, Event, Length};

    use super::*;
    use crate::motion;
    use crate::theme::role;
    use crate::views::steps::banner;
    use crate::widgets::test_rig::{Rig, Shot};

    const WIDTH: f32 = 200.0;
    const HEIGHT: f32 = 240.0;
    /// Height of what stands above the banner, so the marker rests here without one.
    const HEAD: u32 = 20;
    const GAP: f32 = 6.0;
    const LONG: &str = "Một lời nhắc đủ dài để phải xuống hàng trong khung hẹp này của bài kiểm tra.";

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Below,
        Strip,
    }

    fn head<'a>() -> Element<'a, Msg> {
        space().width(Length::Fill).height(HEAD as f32).into()
    }

    /// A white button right under the place: its top edge says how far the place is open.
    fn marker<'a>() -> Element<'a, Msg> {
        button(space())
            .width(Length::Fill)
            .height(30)
            .on_press(Msg::Below)
            .style(|_, _| button::Style {
                background: Some(Background::Color(Color::WHITE)),
                ..button::Style::default()
            })
            .into()
    }

    fn some(words: &str) -> Option<Notice> {
        Some(Notice { text: words.to_string(), accent: role::DANGER })
    }

    fn placed<'a>(notice: Option<Notice>) -> Place<'a, Notice, Msg> {
        notice_place(Some(head()), notice, GAP)
    }

    /// The view with motion on, also on tiny-skia.
    fn moving<'a>(words: Option<&str>) -> Element<'a, Msg> {
        let notice = words.and_then(some);
        column![Element::from(placed(notice).moving_in_software()), marker()].into()
    }

    fn rig() -> Rig {
        motion::set_reduced_motion(false);
        Rig::new(WIDTH, HEIGHT)
    }

    fn marker_top(shot: &Shot) -> u32 {
        (0..HEIGHT as u32)
            .find(|&y| shot.pixel(100, y) == [255, 255, 255])
            .expect("the marker is on screen")
    }

    /// Draws every 16 ms from `from` for `ms`; the last frame.
    fn run(rig: &mut Rig, from: u64, ms: u64, words: Option<&str>) -> Shot {
        let mut shot = rig.frame(from, moving(words));
        for at in (from + 16..=from + ms).step_by(16) {
            shot = rig.frame(at, moving(words));
        }
        shot
    }

    /// Where the marker rests with the banner there.
    fn open_top(words: &str) -> u32 {
        marker_top(&rig().frame(0, moving(Some(words))))
    }

    #[test]
    fn opens_its_place_and_pushes_what_is_below() {
        let end = open_top(LONG);
        assert!(end > HEAD + 20);
        let mut rig = rig();
        rig.frame(0, moving(None));
        let first = rig.frame(16, moving(Some(LONG)));
        assert_eq!(marker_top(&first), HEAD);
        assert!(first.asks);
        let mut last = HEAD;
        let mut between = false;
        for at in (32..1200).step_by(16) {
            let top = marker_top(&rig.frame(at, moving(Some(LONG))));
            assert!(top >= last, "no overshoot or step back: {last} -> {top}");
            between |= top > HEAD && top < end;
            last = top;
        }
        assert!(between);
        assert_eq!(last, end);
    }

    #[test]
    fn closes_with_its_last_text() {
        let closing = |words: &str| {
            let mut rig = rig();
            rig.frame(0, moving(Some(words)));
            rig.frame(16, moving(None));
            rig.frame(32, moving(None));
            let mid = rig.frame(64, moving(None));
            assert!(marker_top(&mid) > HEAD && marker_top(&mid) < open_top(words));
            let end = run(&mut rig, 80, 1200, None);
            assert_eq!(marker_top(&end), HEAD);
            mid
        };
        // Two texts of one height: only the words can tell the half-closed frames apart.
        assert_ne!(closing("AAAAAAAA").pixels(), closing("MMMMMMMM").pixels());
    }

    #[test]
    fn turned_round_mid_way() {
        let mut rig = rig();
        rig.frame(0, moving(None));
        let mid = run(&mut rig, 16, 96, Some(LONG));
        let at_turn = marker_top(&mid);
        assert!(at_turn > HEAD && at_turn < open_top(LONG));
        let turned = rig.frame(128, moving(None));
        assert!(marker_top(&turned).abs_diff(at_turn) <= 6, "no jump");
        assert_eq!(marker_top(&run(&mut rig, 144, 1200, None)), HEAD);
    }

    #[test]
    fn present_at_the_first_layout_it_is_simply_there() {
        let mut rig = rig();
        let shot = rig.frame(0, moving(Some(LONG)));
        assert_eq!(marker_top(&shot), open_top(LONG));
        assert!(!shot.asks);
    }

    #[test]
    fn another_place_in_the_same_spot_is_simply_there() {
        // A step just entered: the tree may hand one step's state to the next.
        fn other<'a>() -> Element<'a, Msg> {
            let place = notice_place(Some(head()), some(LONG), GAP).moving_in_software();
            column![Element::from(place), marker()].into()
        }
        let mut rig = rig();
        rig.frame(0, moving(None));
        let shot = rig.frame(16, other());
        assert_eq!(marker_top(&shot), open_top(LONG));
        assert!(!shot.asks);
    }

    #[test]
    fn a_resize_lands_on_the_end_state() {
        let mut rig = rig();
        rig.frame(0, moving(None));
        rig.frame(16, moving(Some(LONG)));
        rig.size.width = 260.0;
        let shot = rig.frame(32, moving(Some(LONG)));
        let mut fresh = Rig::new(260.0, HEIGHT);
        assert_eq!(shot.pixels(), fresh.frame(0, moving(Some(LONG))).pixels());
        assert!(!shot.asks);
    }

    #[test]
    fn a_changed_text_cross_fades_and_the_height_glides() {
        let (short, long) = (open_top("Ngắn."), open_top(LONG));
        let mut rig = rig();
        rig.frame(0, moving(Some("Ngắn.")));
        rig.frame(16, moving(Some(LONG)));
        rig.frame(32, moving(Some(LONG)));
        let mid = rig.frame(96, moving(Some(LONG)));
        assert!(marker_top(&mid) > short && marker_top(&mid) < long);
        let end = run(&mut rig, 112, 1200, Some(LONG));
        assert_eq!(end.pixels(), self::rig().frame(0, moving(Some(LONG))).pixels());
        assert!(!end.asks);
    }

    #[test]
    fn a_text_that_keeps_changing_does_not_stay_faint() {
        // A hint that follows what is typed changes again before it has faded in. The newest
        // words must still get there now and then, not only once the typing stops.
        let words = ["AAAAAAAA", "MMMMMMMM"];
        let rest: Vec<Vec<u8>> = words
            .iter()
            .map(|word| rig().frame(0, moving(Some(word))).pixels().to_vec())
            .collect();
        let mut rig = rig();
        rig.frame(0, moving(Some(words[0])));
        let arrived = (1..40).filter(|step| {
            let which = (step / 2) % 2;
            let shot = rig.frame(step * 16, moving(Some(words[which as usize])));
            *step > 2 && shot.pixels() == rest[which as usize].as_slice()
        });
        assert!(arrived.count() > 0);
    }

    #[test]
    fn waits_for_the_release_of_a_press() {
        let left = |event: fn(mouse::Button) -> mouse::Event| Event::Mouse(event(mouse::Button::Left));
        let mut rig = rig();
        rig.frame(0, moving(None));
        rig.point(100.0, f32::from(HEAD as u16) + 15.0);
        rig.send(moving(None), &[left(mouse::Event::ButtonPressed)]);
        let held = run(&mut rig, 16, 320, Some(LONG));
        assert_eq!(marker_top(&held), HEAD);
        assert_eq!(held.wake, window::RedrawRequest::At(rig.at(16 + 2000)));
        let (messages, _) = rig.send(moving(Some(LONG)), &[left(mouse::Event::ButtonReleased)]);
        assert_eq!(messages, vec![Msg::Below]);
        rig.leave();
        assert_eq!(marker_top(&run(&mut rig, 400, 1200, Some(LONG))), open_top(LONG));

        // Closing waits too, and for a finger that left the window.
        rig.send(moving(Some(LONG)), &[left(mouse::Event::ButtonPressed)]);
        assert_eq!(marker_top(&run(&mut rig, 1700, 320, None)), open_top(LONG));
        rig.send(moving(None), &[Event::Window(window::Event::Unfocused)]);
        assert_eq!(marker_top(&run(&mut rig, 2100, 1200, None)), HEAD);
    }

    fn press(button: mouse::Button) -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(button))
    }

    fn release(button: mouse::Button) -> Event {
        Event::Mouse(mouse::Event::ButtonReleased(button))
    }

    /// The pointer over the button below a closed place.
    fn over_marker(rig: &mut Rig) {
        rig.point(100.0, HEAD as f32 + 15.0);
    }

    #[test]
    fn a_release_that_never_comes_is_waited_for_two_seconds() {
        let mut rig = rig();
        rig.frame(0, moving(None));
        rig.send(moving(None), &[press(mouse::Button::Left)]);
        let wake = window::RedrawRequest::At(rig.at(16 + 2000));
        for at in [16, 500, 1900] {
            let held = rig.frame(at, moving(Some(LONG)));
            assert_eq!(marker_top(&held), HEAD, "{at} ms");
            // Only that one wake-up, no stream of frames.
            assert_eq!(held.wake, wake, "{at} ms");
        }
        let woken = rig.frame(2016, moving(Some(LONG)));
        assert!(woken.asks);
        assert_eq!(marker_top(&run(&mut rig, 2032, 1200, Some(LONG))), open_top(LONG));
    }

    #[test]
    fn the_wait_for_two_seconds_starts_over_at_each_wait() {
        let mut rig = rig();
        rig.frame(0, moving(None));
        rig.send(moving(None), &[press(mouse::Button::Left)]);
        rig.frame(16, moving(Some(LONG)));
        rig.send(moving(Some(LONG)), &[release(mouse::Button::Left)]);
        run(&mut rig, 32, 1200, Some(LONG));
        rig.send(moving(Some(LONG)), &[press(mouse::Button::Left)]);
        let held = rig.frame(3000, moving(None));
        assert_eq!(held.wake, window::RedrawRequest::At(rig.at(5000)));
    }

    /// Presses the button below, lets the notice arrive, releases: the button publishes and
    /// the place is open at once.
    fn waits_then_opens_at_once(view: fn(Option<&str>) -> Element<'static, Msg>) {
        // Not `open_top`: that turns motion back on.
        let height = marker_top(&Rig::new(WIDTH, HEIGHT).frame(0, moving(Some(LONG))));
        let mut rig = Rig::new(WIDTH, HEIGHT);
        rig.frame(0, view(None));
        over_marker(&mut rig);
        rig.send(view(None), &[press(mouse::Button::Left)]);
        let held = rig.frame(16, view(Some(LONG)));
        assert_eq!(marker_top(&held), HEAD);
        let (messages, _) = rig.send(view(Some(LONG)), &[release(mouse::Button::Left)]);
        assert_eq!(messages, vec![Msg::Below]);
        rig.leave();
        let open = rig.frame(32, view(Some(LONG)));
        assert_eq!(marker_top(&open), height);
        assert!(!open.asks);
    }

    fn still_view<'a>(words: Option<&str>) -> Element<'a, Msg> {
        column![Element::from(placed(words.and_then(some))), marker()].into()
    }

    #[test]
    fn reduced_motion_waits_for_the_release() {
        motion::set_reduced_motion(true);
        waits_then_opens_at_once(moving);
        motion::set_reduced_motion(false);
    }

    #[test]
    fn software_renderer_waits_for_the_release() {
        waits_then_opens_at_once(still_view);
    }

    #[test]
    fn a_software_gpu_waits_for_the_release() {
        motion::set_software_gpu(true);
        waits_then_opens_at_once(moving);
        motion::set_software_gpu(false);
    }

    #[test]
    fn the_wait_goes_on_until_everything_is_released() {
        use iced::touch;

        let finger = touch::Finger(7);
        let position = iced::Point::new(1.0, 1.0);
        let holds: [(Event, Event); 2] = [
            (press(mouse::Button::Left), release(mouse::Button::Left)),
            (
                Event::Touch(touch::Event::FingerPressed { id: finger, position }),
                Event::Touch(touch::Event::FingerLifted { id: finger, position }),
            ),
        ];
        for (down, up) in holds {
            let mut rig = rig();
            rig.frame(0, moving(None));
            let click = [press(mouse::Button::Right), release(mouse::Button::Right)];
            rig.send(moving(None), &[down]);
            rig.send(moving(Some(LONG)), &click);
            assert_eq!(marker_top(&run(&mut rig, 16, 320, Some(LONG))), HEAD);
            rig.send(moving(Some(LONG)), &[up]);
            assert_eq!(marker_top(&run(&mut rig, 400, 1200, Some(LONG))), open_top(LONG));
        }
    }

    #[test]
    fn two_notices_in_one_block_stand_apart_while_one_opens() {
        fn two<'a>(second: Option<&str>) -> Element<'a, Msg> {
            let first = Element::from(placed(some("Một.")).moving_in_software());
            let place = notice_place(Some(first), second.and_then(some), GAP);
            column![Element::from(place.moving_in_software()), marker()].into()
        }
        let plain = |texts: &[&'static str]| -> Element<'static, Msg> {
            let mut list = column![head()].spacing(GAP);
            for words in texts {
                list = list.push(banner(*words, role::DANGER));
            }
            column![list, marker()].into()
        };
        let one = rig().frame(0, plain(&["Một."]));
        let both = rig().frame(0, plain(&["Một.", LONG]));
        let mut rig = rig();
        assert_eq!(rig.frame(0, two(None)).pixels(), one.pixels());
        rig.frame(16, two(Some(LONG)));
        rig.frame(32, two(Some(LONG)));
        let mid = rig.frame(80, two(Some(LONG)));
        assert!(marker_top(&mid) > marker_top(&one) && marker_top(&mid) < marker_top(&both));
        // The first notice does not move while the second opens under it.
        // The row above the marker is shared with it in part.
        let above = ((marker_top(&one) - 1) * WIDTH as u32 * 4) as usize;
        assert_eq!(mid.pixels()[..above], one.pixels()[..above]);
        for at in (96..1200).step_by(16) {
            rig.frame(at, two(Some(LONG)));
        }
        assert_eq!(rig.frame(1216, two(Some(LONG))).pixels(), both.pixels());
    }

    #[test]
    fn at_rest_the_pixels_equal_banner() {
        let plain = |words: Option<&str>| -> Element<'_, Msg> {
            let mut list = column![head()].spacing(GAP);
            if let Some(words) = words {
                list = list.push(banner(words, role::DANGER));
            }
            column![list, marker()].into()
        };
        for words in [None, Some(LONG)] {
            let expected = rig().frame(0, plain(words));
            assert_eq!(rig().frame(0, moving(words)).pixels(), expected.pixels());
        }
        let mut opened = rig();
        opened.frame(0, moving(None));
        let end = run(&mut opened, 16, 1200, Some(LONG));
        assert_eq!(end.pixels(), rig().frame(0, plain(Some(LONG))).pixels());
    }

    #[test]
    fn rest_asks_for_no_frame() {
        for words in [None, Some(LONG)] {
            let mut rig = rig();
            rig.frame(0, moving(words));
            assert!(!rig.frame(16, moving(words)).asks);
        }
        let mut rig = rig();
        rig.frame(0, moving(None));
        assert!(!run(&mut rig, 16, 1200, Some(LONG)).asks);
        assert!(!run(&mut rig, 1300, 1200, None).asks);
    }

    #[test]
    fn off_screen_it_jumps() {
        fn far<'a>(words: Option<&str>) -> Element<'a, Msg> {
            let place = placed(words.and_then(some)).moving_in_software();
            column![space().height(HEIGHT + 100.0), Element::from(place)].into()
        }
        let mut rig = rig();
        rig.frame(0, far(None));
        // One relayout puts it in place; nothing is asked for after that.
        rig.frame(16, far(Some(LONG)));
        assert!(!rig.frame(32, far(Some(LONG))).asks);
    }

    #[test]
    fn reduced_motion_jumps() {
        let mut rig = rig();
        motion::set_reduced_motion(true);
        rig.frame(0, moving(None));
        let open = rig.frame(16, moving(Some(LONG)));
        let height = open_top(LONG);
        motion::set_reduced_motion(true);
        let closed = rig.frame(32, moving(None));
        motion::set_reduced_motion(false);
        assert_eq!(marker_top(&open), height);
        assert_eq!(marker_top(&closed), HEAD);
        assert!(!open.asks && !closed.asks);
    }

    #[test]
    fn software_renderer_jumps() {
        fn still<'a>(words: Option<&str>) -> Element<'a, Msg> {
            column![Element::from(placed(words.and_then(some))), marker()].into()
        }
        let mut rig = rig();
        rig.frame(0, still(None));
        let open = rig.frame(16, still(Some(LONG)));
        assert_eq!(marker_top(&open), open_top(LONG));
        assert!(!open.asks);
        let closed = rig.frame(32, still(None));
        assert_eq!(marker_top(&closed), HEAD);
        assert!(!closed.asks);
    }

    #[test]
    fn a_software_gpu_jumps() {
        // wgpu on a software adapter is not the software renderer, but moves as little.
        let mut rig = rig();
        rig.frame(0, moving(None));
        motion::set_software_gpu(true);
        let open = rig.frame(16, moving(Some(LONG)));
        motion::set_software_gpu(false);
        assert_eq!(marker_top(&open), open_top(LONG));
        assert!(!open.asks);
    }

    #[test]
    fn a_closed_place_lets_go_of_what_it_showed() {
        let built = std::rc::Rc::new(std::cell::Cell::new(0));
        let view = |shown: bool| -> Element<'static, Msg> {
            let built = built.clone();
            let place = with_strip(head(), shown.then_some(()), GAP, move |_, _| {
                built.set(built.get() + 1);
                space().height(20).into()
            });
            Element::from(place.moving_in_software())
        };
        let mut rig = rig();
        rig.frame(0, view(true));
        for at in (16..1200).step_by(16) {
            rig.frame(at, view(false));
        }
        let before = built.get();
        rig.frame(1216, view(false));
        assert_eq!(built.get(), before);
    }

    #[test]
    fn a_leaving_strip_takes_no_input() {
        fn strip<'a>(shown: bool) -> Element<'a, Msg> {
            let place = with_strip(head(), shown.then_some(()), GAP, |_, _| {
                button(text("Nút")).on_press(Msg::Strip).into()
            });
            column![Element::from(place.moving_in_software()), marker()].into()
        }
        let click = [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ];
        let mut rig = rig();
        rig.frame(0, strip(true));
        rig.point(10.0, HEAD as f32 + GAP + 8.0);
        assert_eq!(rig.send(strip(true), &click).0, vec![Msg::Strip]);
        rig.frame(16, strip(false));
        assert!(rig.send(strip(false), &click).0.is_empty());
    }

    #[test]
    fn a_strip_above_pushes_the_content_down() {
        fn above<'a>(shown: bool) -> Element<'a, Msg> {
            let place = with_strip(marker(), shown.then_some(()), GAP, |_, _| {
                container(space()).width(Length::Fill).height(24).into()
            })
            .above();
            Element::from(place.moving_in_software())
        }
        let mut rig = rig();
        assert_eq!(marker_top(&rig.frame(0, above(false))), 0);
        rig.frame(16, above(true));
        rig.frame(32, above(true));
        let mid = marker_top(&rig.frame(80, above(true)));
        assert!(mid > 0 && mid < 30);
        for at in (96..1200).step_by(16) {
            rig.frame(at, above(true));
        }
        assert_eq!(marker_top(&rig.frame(1216, above(true))), 30);
    }
}
