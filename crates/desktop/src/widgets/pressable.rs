//! A button that fades between its style's colours, lifts its surface under the pointer and
//! dips it while pressed.
//!
//! It behaves like `iced::widget::button`: a press and a release over it publish the message,
//! and without a message it is disabled. The difference is only in what is seen. The fade and
//! the springs live in the widget tree; the widget asks for its own frames while one of them
//! moves and for none once they have settled. Only the surface moves: the label keeps its place
//! and its size, and so do the neighbours and the click area.

use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell};
use iced::widget::button::{Status, Style};
use iced::{
    gradient, touch, window, Background, Border, Color, Element, Event, Gradient, Length, Padding,
    Radians, Rectangle, Renderer, Size, Theme, Vector,
};

use crate::glass;
use crate::motion::{self, Fade, FrameClock, Mix, Progress, Spring, FADE_SECS, MARK_STIFFNESS};
use crate::widgets::wave_link;

/// Scale of the surface of a button held down.
pub const PRESSED_SCALE: f32 = 0.97;
/// The dip runs on a spring from 0 to this, so that the spring's rest test is fine enough.
const DIP_FULL: f32 = 100.0;
/// Critically damped; lands in about 0.17 s.
const DIP_STIFFNESS: f32 = 1600.0;
/// Within this of its target and this slow the dip is done: less than a hundredth of a pixel.
const DIP_LAND_DISTANCE: f32 = 0.5;
const DIP_LAND_SPEED: f32 = 20.0;

/// The spring that dips the surface of a button or a hold button.
#[derive(Debug, Clone, Copy)]
pub struct Dip(Spring);

impl Default for Dip {
    fn default() -> Self {
        Self(Spring::new(0.0, DIP_STIFFNESS))
    }
}

impl Dip {
    /// Heads down or back up and steps by `dt`; jumps under reduced motion.
    pub fn advance(&mut self, down: bool, dt: f32) {
        self.0.set_target(if down { DIP_FULL } else { 0.0 });
        if motion::reduced_motion() {
            self.0.snap();
            return;
        }
        self.0.step(dt);
        if (self.0.value - self.0.target).abs() < DIP_LAND_DISTANCE
            && self.0.velocity.abs() < DIP_LAND_SPEED
        {
            self.0.snap();
        }
    }

    pub fn is_settled(&self) -> bool {
        self.0.is_settled()
    }

    /// How far the surface has dipped, `0.0..=1.0`.
    pub fn amount(&self) -> f32 {
        (self.0.value / DIP_FULL).clamp(0.0, 1.0)
    }
}

/// How far the surface of a button or a hold button rises under the pointer, in px.
const LIFT: f32 = 1.0;

/// The spring that lifts the surface of a button or a hold button.
#[derive(Debug, Clone, Copy)]
pub struct Lift(Progress);

impl Default for Lift {
    fn default() -> Self {
        Self(Progress::new(0.0, MARK_STIFFNESS))
    }
}

impl Lift {
    /// Heads up or back down and steps by `dt`; jumps under reduced motion.
    pub fn advance(&mut self, up: bool, dt: f32) {
        self.0.aim(if up { 1.0 } else { 0.0 });
        if motion::reduced_motion() {
            self.0.snap();
        } else {
            self.0.step(dt);
        }
    }

    pub fn is_settled(&self) -> bool {
        self.0.is_settled()
    }

    /// How far up the surface is drawn, in px.
    pub fn height(&self) -> f32 {
        self.0.value() * LIFT
    }
}

/// Which of the app's button looks to wear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    /// A warning call to action.
    Guard,
    /// One of a segmented control, over its sliding bar.
    Segment,
    /// A row of a list, over its sliding bar.
    Row,
}

/// Mixes two colours in premultiplied form, so that fading from or to a see-through fill
/// does not pass through a grey.
pub fn mix_color(a: Color, b: Color, t: f32) -> Color {
    let alpha = f32::mix(a.a, b.a, t);
    if alpha <= 0.0 {
        return Color { a: 0.0, ..b };
    }
    let channel = |x: f32, y: f32| (f32::mix(x * a.a, y * b.a, t) / alpha).clamp(0.0, 1.0);
    Color {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: alpha,
    }
}

/// The colours at the top and the bottom of a fill. Every fill of the app is one colour or a
/// vertical two-stop gradient.
fn ends(background: Option<Background>) -> Option<(Color, Color)> {
    match background? {
        Background::Color(color) => Some((color, color)),
        Background::Gradient(Gradient::Linear(linear)) => {
            let mut stops = linear.stops.iter().flatten();
            let first = stops.next()?.color;
            Some((first, stops.last().map_or(first, |stop| stop.color)))
        }
    }
}

pub fn mix_background(a: Option<Background>, b: Option<Background>, t: f32) -> Option<Background> {
    let (from, to) = match (ends(a), ends(b)) {
        (None, None) => return None,
        (Some(from), Some(to)) => (from, to),
        // To or from no fill at all: the same colours, clear.
        (Some(from), None) => (from, (from.0.scale_alpha(0.0), from.1.scale_alpha(0.0))),
        (None, Some(to)) => ((to.0.scale_alpha(0.0), to.1.scale_alpha(0.0)), to),
    };
    let linear = gradient::Linear::new(Radians::PI)
        .add_stop(0.0, mix_color(from.0, to.0, t))
        .add_stop(1.0, mix_color(from.1, to.1, t));
    Some(Background::Gradient(Gradient::Linear(linear)))
}

fn mix_border(a: Border, b: Border, t: f32) -> Border {
    // A side without a rim fades the other side's rim in or out, at its width.
    let (from, from_width) = if a.width > 0.0 {
        (a.color, a.width)
    } else {
        (b.color.scale_alpha(0.0), b.width)
    };
    let (to, to_width) = if b.width > 0.0 {
        (b.color, b.width)
    } else {
        (a.color.scale_alpha(0.0), from_width)
    };
    Border {
        color: mix_color(from, to, t),
        width: f32::mix(from_width, to_width, t),
        radius: b.radius,
    }
}

impl Mix for Style {
    fn mix(a: Self, b: Self, t: f32) -> Self {
        if t <= 0.0 {
            return a;
        }
        if t >= 1.0 {
            return b;
        }
        Style {
            background: mix_background(a.background, b.background, t),
            text_color: mix_color(a.text_color, b.text_color, t),
            border: mix_border(a.border, b.border, t),
            ..b
        }
    }
}

type StyleFn<'a> = Box<dyn Fn(&Theme, Status) -> Style + 'a>;

pub struct Pressable<'a, Message> {
    content: Element<'a, Message>,
    kind: ButtonKind,
    selected: bool,
    style: Option<StyleFn<'a>>,
    on_press: Option<Message>,
    width: Length,
    height: Length,
    padding: Padding,
    opacity: f32,
}

/// A button of `kind` around `content`; disabled while `on_press` is `None`.
pub fn pressable<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    kind: ButtonKind,
    on_press: Option<Message>,
) -> Pressable<'a, Message> {
    let content = content.into();
    let size = content.as_widget().size_hint();
    Pressable {
        content,
        kind,
        selected: false,
        style: None,
        on_press,
        width: size.width.fluid(),
        height: size.height.fluid(),
        padding: Padding {
            top: 5.0,
            bottom: 5.0,
            right: 10.0,
            left: 10.0,
        },
        opacity: 1.0,
    }
}

impl<'a, Message> Pressable<'a, Message> {
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }

    /// The selected one of a [`ButtonKind::Segment`].
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// A look of its own, for a button that is none of the kinds.
    pub fn style(mut self, style: impl Fn(&Theme, Status) -> Style + 'a) -> Self {
        self.style = Some(Box::new(style));
        self
    }

    /// How much of the button is seen, `0.0..=1.0`: for one that is itself fading in or out.
    /// Applied as it is drawn, so it never lags behind what fades around it.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn on_press_maybe(mut self, message: Option<Message>) -> Self {
        self.on_press = message;
        self
    }

    fn look(&self, status: Status) -> Style {
        // The app has one theme and no style reads it.
        let theme = Theme::Dark;
        match (&self.style, self.kind) {
            (Some(style), _) => style(&theme, status),
            (None, ButtonKind::Primary) => glass::primary_button_style(&theme, status),
            (None, ButtonKind::Secondary) => glass::secondary_button_style(&theme, status),
            (None, ButtonKind::Guard) => glass::guard_button_style(&theme, status),
            (None, ButtonKind::Segment) => glass::bar_segment_style(self.selected)(&theme, status),
            (None, ButtonKind::Row) => glass::source_row_style(self.selected)(&theme, status),
        }
    }

    fn status(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> Status {
        if self.on_press.is_none() {
            Status::Disabled
        } else if !cursor.is_over(bounds) {
            Status::Active
        } else if state.pressed {
            Status::Pressed
        } else {
            Status::Hovered
        }
    }
}

#[derive(Default)]
struct State {
    pressed: bool,
    /// What the last redraw showed; `None` before the first one.
    status: Option<Status>,
    look: Option<Fade<Style>>,
    dip: Dip,
    lift: Lift,
    clock: FrameClock,
}

impl State {
    /// One redraw: aims the springs and the fade at what `status` looks like and steps them.
    /// True while any still moves. `lifts` is false for what lies on a sliding bar.
    fn animate(&mut self, now: Instant, status: Status, target: Style, lifts: bool) -> bool {
        self.status = Some(status);
        // A button seen for the first time is already what it is.
        let look = self.look.get_or_insert_with(|| Fade::new(target));
        look.aim(target);
        let dt = self.clock.dt(now);
        if motion::reduced_motion() {
            look.snap();
        } else {
            look.step(dt, FADE_SECS);
        }
        self.dip.advance(status == Status::Pressed, dt);
        self.lift.advance(lifts && status == Status::Hovered, dt);
        let moving = !look.is_settled() || !self.dip.is_settled() || !self.lift.is_settled();
        self.clock.mark(now, moving);
        moving
    }
}

/// The surface of a button dipped by `dipped`: scaled about its centre.
pub fn dipped_bounds(bounds: Rectangle, dipped: f32) -> Rectangle {
    let scale = 1.0 - (1.0 - PRESSED_SCALE) * dipped;
    let (width, height) = (bounds.width * scale, bounds.height * scale);
    Rectangle {
        x: bounds.x + (bounds.width - width) / 2.0,
        y: bounds.y + (bounds.height - height) / 2.0,
        width,
        height,
    }
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for Pressable<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::padded(limits, self.width, self.height, self.padding, |limits| {
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits)
        })
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            if let Some(content) = layout.children().next() {
                self.content.as_widget_mut().operate(
                    &mut tree.children[0],
                    content,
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
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Some(content) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                content,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        if shell.is_event_captured() {
            return;
        }

        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if self.on_press.is_some() && cursor.is_over(bounds) {
                    state.pressed = true;
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. }) => {
                // Let go even when disabled, or the press would outlast the button's return.
                let was_pressed = std::mem::take(&mut state.pressed);
                if let Some(message) = self.on_press.as_ref().filter(|_| was_pressed) {
                    if cursor.is_over(bounds) {
                        motion::note_action(motion::window_point(bounds.center()));
                        shell.publish(message.clone());
                    }
                    shell.capture_event();
                }
            }
            Event::Touch(touch::Event::FingerLost { .. }) => state.pressed = false,
            _ => {}
        }

        let status = self.status(state, bounds, cursor);
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let target = self.look(status);
            let lifts = !matches!(self.kind, ButtonKind::Row | ButtonKind::Segment);
            if state.animate(*now, status, target, lifts) {
                shell.request_redraw();
            }
        } else if state.status.is_some_and(|shown| shown != status) {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<State>();
        let style = state.look.map_or_else(
            || self.look(self.status(state, bounds, cursor)),
            |look| look.value(),
        );
        let dipped = state.dip.amount();
        let lift = state.lift.height();
        let surface = dipped_bounds(bounds, dipped) - Vector::new(0.0, lift);
        let opacity = self.opacity;
        let style = Style {
            background: style
                .background
                .map(|background| background.scale_alpha(opacity)),
            text_color: style.text_color.scale_alpha(opacity),
            border: Border {
                color: style.border.color.scale_alpha(opacity),
                ..style.border
            },
            shadow: iced::Shadow {
                color: style.shadow.color.scale_alpha(opacity),
                ..style.shadow
            },
            ..style
        };

        if style.background.is_some() || style.border.width > 0.0 || style.shadow.color.a > 0.0 {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: surface,
                    border: style.border,
                    shadow: style.shadow,
                    // Crisp at rest; on its way the surface glides between pixels.
                    snap: style.snap && dipped == 0.0 && (lift == 0.0 || lift == LIFT),
                },
                style
                    .background
                    .unwrap_or(Background::Color(Color::TRANSPARENT)),
            );
        }

        if let Some(content) = layout.children().next() {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                &renderer::Style {
                    text_color: style.text_color,
                },
                content,
                cursor,
                viewport,
            );
        }
        wave_link::rim(renderer, surface, style.border);
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.on_press.is_some() && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.children().next()?,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: Clone + 'a> From<Pressable<'a, Message>> for Element<'a, Message> {
    fn from(button: Pressable<'a, Message>) -> Self {
        Element::new(button)
    }
}

#[cfg(test)]
mod tests {
    use iced::keyboard;
    use iced::widget::{column, container, space, text};

    use super::*;
    use crate::theme::role;
    use crate::widgets::test_rig::{distance, Rig, Shot};

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Go,
        Other,
    }

    /// A 100x32 button at (20, 20) with a 100x32 neighbour under it.
    fn view<'a>(kind: ButtonKind, on_press: Option<Msg>) -> Element<'a, Msg> {
        container(
            column![
                pressable(text("Xem trước").size(12), kind, on_press)
                    .width(100)
                    .height(32),
                pressable(space(), ButtonKind::Primary, Some(Msg::Other))
                    .width(100)
                    .height(32),
            ]
            .spacing(8),
        )
        .padding(20)
        .into()
    }

    const INSIDE: (f32, f32) = (30.0, 36.0);
    /// Fill only: left padding of the button, clear of the label and the corners.
    const FILL: (u32, u32) = (25, 36);

    fn rig() -> Rig {
        motion::set_reduced_motion(false);
        Rig::new(160.0, 120.0)
    }

    fn primary() -> Element<'static, Msg> {
        view(ButtonKind::Primary, Some(Msg::Go))
    }

    fn fill(shot: &Shot) -> [u8; 3] {
        shot.pixel(FILL.0, FILL.1)
    }

    fn rgb(color: Color) -> [u8; 3] {
        let [r, g, b, _] = color.into_rgba8();
        [r, g, b]
    }

    /// Frames every 16 ms from `from` until the button stops asking; the last shot.
    fn settle(rig: &mut Rig, from: u64, view: impl Fn() -> Element<'static, Msg>) -> (Shot, u64) {
        let mut ms = from;
        let mut shot = rig.frame(ms, view());
        while shot.asks {
            ms += 16;
            assert!(ms < from + 1000, "never settles");
            shot = rig.frame(ms, view());
        }
        (shot, ms)
    }

    fn left(event: fn(mouse::Button) -> mouse::Event) -> Event {
        Event::Mouse(event(mouse::Button::Left))
    }

    #[test]
    fn hover_fades_between_the_two_style_colours() {
        let mut rig = rig();
        let rest = rig.frame(0, primary());
        assert!(!rest.asks, "a button at rest asks for no frame");
        assert!(distance(fill(&rest), rgb(role::PRIMARY)) <= 1, "{:?}", fill(&rest));

        rig.point(INSIDE.0, INSIDE.1);
        let first = rig.frame(1000, primary());
        assert!(first.asks);
        assert_eq!(fill(&first), fill(&rest), "nothing jumps on the first frame");

        let half = rig.frame(1032, primary());
        let hover = rgb(role::PRIMARY_FILL_HOVER);
        assert!(half.asks);
        assert!(
            distance(fill(&half), rgb(role::PRIMARY)) > 4 && distance(fill(&half), hover) > 2,
            "halfway the fill is between the two: {:?}",
            fill(&half)
        );
        let faded = rig.frame(1120, primary());
        assert!(distance(fill(&faded), hover) <= 1, "the 83 ms fade is over: {:?}", fill(&faded));

        let (end, ms) = settle(&mut rig, 1136, primary);
        assert!(distance(fill(&end), hover) <= 1, "{:?}", fill(&end));
        // The frames go on until the lift has landed too.
        assert!(ms - 1000 <= 600, "took {} ms", ms - 1000);
        assert!(!rig.frame(5000, primary()).asks);
    }

    #[test]
    fn leaving_in_flight_reverses_without_a_jump() {
        let mut rig = rig();
        rig.frame(0, primary());
        rig.point(INSIDE.0, INSIDE.1);
        rig.frame(1000, primary());
        let mid = fill(&rig.frame(1032, primary()));
        rig.leave();
        let turned = fill(&rig.frame(1048, primary()));
        assert!(distance(turned, mid) <= 6, "jumped from {mid:?} to {turned:?}");
        let (end, _) = settle(&mut rig, 1064, primary);
        assert!(distance(fill(&end), rgb(role::PRIMARY)) <= 1);
    }

    #[test]
    fn a_disabled_button_does_not_animate() {
        let disabled = || view(ButtonKind::Primary, None);
        let mut rig = rig();
        let rest = rig.frame(0, disabled());
        rig.point(INSIDE.0, INSIDE.1);
        let (_, asks) = rig.send(disabled(), &[left(mouse::Event::ButtonPressed)]);
        assert!(!asks, "a disabled button asks for nothing");
        let pressed = rig.frame(1000, disabled());
        assert!(!pressed.asks);
        assert_eq!(pressed.pixels(), rest.pixels());
    }

    /// Busy is `.style(..)` with no message: no press, no hover, no dip, and the idle look.
    #[test]
    fn busy_pressable_ignores_presses_and_keeps_its_look() {
        let busy = || -> Element<'static, Msg> {
            container(
                pressable(text("Đang tải…").size(12), ButtonKind::Primary, None)
                    .style(glass::primary_button_busy_style)
                    .width(100)
                    .height(32),
            )
            .padding(20)
            .into()
        };
        let mut rig = rig();
        let rest = rig.frame(0, busy());
        assert!(distance(fill(&rest), rgb(role::PRIMARY)) <= 1, "{:?}", fill(&rest));

        rig.point(INSIDE.0, INSIDE.1);
        let (messages, asks) = rig.send(busy(), &[left(mouse::Event::ButtonPressed)]);
        assert!(messages.is_empty() && !asks);
        let held = rig.frame(1000, busy());
        assert!(!held.asks, "no hover fade and no dip");
        assert_eq!(held.pixels(), rest.pixels());
        let (messages, _) = rig.send(busy(), &[left(mouse::Event::ButtonReleased)]);
        assert!(messages.is_empty(), "{messages:?}");
    }

    #[test]
    fn disabled_to_enabled_fades() {
        let disabled = || view(ButtonKind::Primary, None);
        let mut rig = rig();
        let off = fill(&rig.frame(0, disabled()));
        rig.frame(1000, primary());
        let half = fill(&rig.frame(1032, primary()));
        let (on, _) = settle(&mut rig, 1048, primary);
        let on = fill(&on);
        assert!(distance(off, on) > 30, "the two looks differ: {off:?} {on:?}");
        assert!(distance(half, off) > 6 && distance(half, on) > 6, "{off:?} {half:?} {on:?}");
    }

    #[test]
    fn a_press_dips_the_surface_alone() {
        let mut rig = rig();
        rig.point(INSIDE.0, INSIDE.1);
        rig.frame(0, primary());
        let (hovered, _) = settle(&mut rig, 16, primary);
        rig.send(primary(), &[left(mouse::Event::ButtonPressed)]);
        let first = rig.frame(1000, primary());
        assert!(first.asks, "it is moving");
        let (held, _) = settle(&mut rig, 1016, primary);

        // The outermost column of the surface (x = 20) gives way to the backdrop.
        let backdrop = rgb(role::BACKDROP_BASE);
        assert!(distance(hovered.pixel(20, 36), backdrop) > 40);
        assert!(distance(held.pixel(20, 36), backdrop) < distance(hovered.pixel(20, 36), backdrop) / 2);
        // The neighbour (y 60..92) has not moved by a pixel.
        for y in 59..94 {
            for x in 16..124 {
                assert_eq!(held.pixel(x, y), hovered.pixel(x, y), "neighbour at {x},{y}");
            }
        }
        // The label is where it was: its brightest pixels are the same ones.
        let label = |shot: &Shot| -> Vec<(u32, u32)> {
            (24..50)
                .flat_map(|y| (30..110).map(move |x| (x, y)))
                .filter(|(x, y)| shot.pixel(*x, *y).iter().all(|c| *c > 200))
                .collect()
        };
        assert!(!label(&hovered).is_empty());
        assert_eq!(label(&held), label(&hovered));
        assert_eq!(dipped_bounds(Rectangle::with_size(Size::new(100.0, 32.0)), 1.0).width, 97.0);

        // Letting go springs back and publishes once.
        let (messages, _) = rig.send(primary(), &[left(mouse::Event::ButtonReleased)]);
        assert_eq!(messages, vec![Msg::Go]);
        let (back, _) = settle(&mut rig, 2000, primary);
        assert_eq!(back.pixels(), hovered.pixels());
    }

    #[test]
    fn a_release_off_the_button_publishes_nothing() {
        let mut rig = rig();
        rig.point(INSIDE.0, INSIDE.1);
        rig.frame(0, primary());
        rig.send(primary(), &[left(mouse::Event::ButtonPressed)]);
        rig.point(140.0, 10.0);
        let (messages, _) = rig.send(primary(), &[left(mouse::Event::ButtonReleased)]);
        assert!(messages.is_empty());
    }

    #[test]
    fn a_button_disabled_while_held_does_not_stay_pressed() {
        let mut rig = rig();
        rig.point(INSIDE.0, INSIDE.1);
        rig.frame(0, primary());
        rig.send(primary(), &[left(mouse::Event::ButtonPressed)]);
        let disabled = view(ButtonKind::Primary, None);
        let (messages, _) = rig.send(disabled, &[left(mouse::Event::ButtonReleased)]);
        assert!(messages.is_empty());
        // Enabled again: a release without a press of its own is not a click.
        let (messages, _) = rig.send(primary(), &[left(mouse::Event::ButtonReleased)]);
        assert!(messages.is_empty(), "{messages:?}");
    }

    #[test]
    fn a_long_gap_lands_on_the_target() {
        let mut rig = rig();
        rig.frame(0, primary());
        rig.point(INSIDE.0, INSIDE.1);
        rig.send(primary(), &[left(mouse::Event::ButtonPressed)]);
        rig.frame(1000, primary());
        rig.frame(1016, primary());
        let back = rig.frame(61_000, primary());
        assert!(!back.asks, "landed, no further frame");
        assert!(distance(fill(&back), rgb(role::PRIMARY_FILL_HOVER)) <= 1);
    }

    /// One look for every status, so that only the lift and the dip change a pixel.
    fn flat(kind: ButtonKind, on_press: Option<Msg>) -> Element<'static, Msg> {
        container(
            pressable(text("Xem trước").size(12), kind, on_press)
                .style(|_, _| Style {
                    background: Some(Background::Color(role::PRIMARY)),
                    text_color: Color::WHITE,
                    ..Style::default()
                })
                .width(100)
                .height(32),
        )
        .padding(20)
        .into()
    }

    /// White pixels of the label.
    fn label_pixels(shot: &Shot) -> Vec<(u32, u32)> {
        (22..50)
            .flat_map(|y| (30..110).map(move |x| (x, y)))
            .filter(|(x, y)| shot.pixel(*x, *y).iter().all(|c| *c > 200))
            .collect()
    }

    #[test]
    fn hover_lifts_the_surface_by_one_pixel_and_not_the_label() {
        let view = || flat(ButtonKind::Primary, Some(Msg::Go));
        let mut rig = rig();
        let rest = rig.frame(0, view());
        rig.point(INSIDE.0, INSIDE.1);
        rig.frame(1000, view());
        let (up, _) = settle(&mut rig, 1016, view);
        // The surface was y 20..52 and is y 19..51.
        assert_eq!(up.pixel(30, 19), rgb(role::PRIMARY));
        assert_eq!(up.pixel(30, 50), rgb(role::PRIMARY));
        assert_eq!(up.pixel(30, 51), rest.pixel(30, 52), "backdrop under it");
        assert_eq!(up.pixel(30, 18), rest.pixel(30, 18), "one pixel, no more");
        assert!(!label_pixels(&rest).is_empty());
        assert_eq!(label_pixels(&up), label_pixels(&rest));
        // Held, it is down again.
        rig.send(view(), &[left(mouse::Event::ButtonPressed)]);
        rig.frame(2000, view());
        let (held, _) = settle(&mut rig, 2016, view);
        assert_eq!(held.pixel(30, 19), rest.pixel(30, 19));
    }

    #[test]
    fn a_disabled_button_does_not_lift() {
        let view = || flat(ButtonKind::Primary, None);
        let mut rig = rig();
        let rest = rig.frame(0, view());
        rig.point(INSIDE.0, INSIDE.1);
        let over = rig.frame(1000, view());
        assert!(!over.asks);
        assert_eq!(over.pixels(), rest.pixels());
    }

    #[test]
    fn what_lies_on_a_sliding_bar_does_not_lift() {
        for kind in [ButtonKind::Row, ButtonKind::Segment] {
            let view = move || flat(kind, Some(Msg::Go));
            let mut rig = rig();
            let rest = rig.frame(0, view());
            rig.point(INSIDE.0, INSIDE.1);
            let over = rig.frame(1000, view());
            assert!(!over.asks, "{kind:?}");
            assert_eq!(over.pixels(), rest.pixels(), "{kind:?}");
        }
    }

    #[test]
    fn rest_asks_for_no_frame() {
        let mut rig = rig();
        assert!(!rig.frame(0, primary()).asks);
        rig.point(INSIDE.0, INSIDE.1);
        rig.frame(1000, primary());
        settle(&mut rig, 1016, primary);
        assert!(!rig.frame(3000, primary()).asks, "lifted and at rest");
    }

    #[test]
    fn reduced_motion_jumps() {
        let mut rig = rig();
        rig.frame(0, primary());
        motion::set_reduced_motion(true);
        rig.point(INSIDE.0, INSIDE.1);
        let now = rig.frame(1000, primary());
        assert!(!now.asks);
        assert!(distance(fill(&now), rgb(role::PRIMARY_FILL_HOVER)) <= 1);
        motion::set_reduced_motion(false);
    }

    /// Buttons take no keyboard focus in iced 0.14; space and enter are left for the app.
    #[test]
    fn space_and_enter_are_not_swallowed() {
        let mut rig = rig();
        rig.point(INSIDE.0, INSIDE.1);
        rig.frame(0, primary());
        for key in [keyboard::key::Named::Space, keyboard::key::Named::Enter] {
            let event = Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key),
                modified_key: keyboard::Key::Named(key),
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Space),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::empty(),
                text: None,
                repeat: false,
            });
            let cache_probe = rig.send(primary(), &[event]);
            assert!(cache_probe.0.is_empty());
        }
    }

    #[test]
    fn the_label_keeps_its_contrast_all_through_a_fade() {
        use crate::glass::{composite_over, contrast_ratio};

        let theme = Theme::Dark;
        let base = composite_over(role::GLASS_FILL_BOTTOM, role::BACKDROP_BASE);
        let ratios = |style: Style| {
            let (top, bottom) = ends(style.background).unwrap_or((Color::TRANSPARENT, Color::TRANSPARENT));
            [top, bottom].map(|fill| {
                let under = composite_over(fill, base);
                contrast_ratio(composite_over(style.text_color, under), under)
            })
        };
        let styles: [fn(&Theme, Status) -> Style; 3] = [
            glass::primary_button_style,
            glass::secondary_button_style,
            glass::guard_button_style,
        ];
        let statuses = [Status::Active, Status::Hovered, Status::Pressed];
        for style in styles {
            for from in statuses {
                for to in statuses {
                    let (a, b) = (style(&theme, from), style(&theme, to));
                    let floor = ratios(a)
                        .into_iter()
                        .chain(ratios(b))
                        .fold(f32::INFINITY, f32::min);
                    for step in 0..=10 {
                        for ratio in ratios(Style::mix(a, b, step as f32 / 10.0)) {
                            assert!(
                                ratio >= floor - 0.05,
                                "{from:?}->{to:?} at {step}/10: {ratio:.2} under {floor:.2}"
                            );
                        }
                    }
                }
            }
        }
    }
}
