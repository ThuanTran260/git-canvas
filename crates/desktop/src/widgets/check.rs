//! iced's checkbox with its box fading and its tick drawn and undrawn.

use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::text::{self, Renderer as _};
use iced::advanced::widget::{text as label_text, tree, Tree, Widget};
use iced::advanced::{mouse, renderer, Clipboard, Renderer as _, Shell};
use iced::widget::checkbox::{Status, Style};
use iced::{
    alignment, touch, window, Background, Element, Event, Font, Length, Pixels, Rectangle,
    Renderer, Size, Theme,
};

use crate::motion::{self, Fade, FrameClock, Mix, Progress, FADE_SECS, MARK_STIFFNESS};
use crate::theme;
use crate::widgets::pressable::{mix_background, mix_color};

/// The part of the box's width the tick's glyph spans, from its left edge: the wipe that draws
/// the tick runs over this.
const INK_FROM: f32 = 0.15;
const INK_WIDTH: f32 = 0.7;

type Paragraph = <Renderer as text::Renderer>::Paragraph;

impl Mix for Style {
    fn mix(a: Self, b: Self, t: f32) -> Self {
        if t <= 0.0 {
            return a;
        }
        if t >= 1.0 {
            return b;
        }
        let mut border = b.border;
        border.color = mix_color(a.border.color, b.border.color, t);
        Style {
            background: mix_background(Some(a.background), Some(b.background), t)
                .unwrap_or(Background::Color(b.icon_color)),
            icon_color: mix_color(a.icon_color, b.icon_color, t),
            border,
            text_color: match (a.text_color, b.text_color) {
                (Some(a), Some(b)) => Some(mix_color(a, b, t)),
                (_, b) => b,
            },
        }
    }
}

pub struct Check<'a, M> {
    on: bool,
    label: &'a str,
    on_toggle: Option<M>,
    size: f32,
    spacing: f32,
    text_size: Option<f32>,
    font: Option<Font>,
    style: fn(&Theme, Status) -> Style,
}

/// A checkbox showing `on` next to `label`; a click publishes `on_toggle`, and without one it is
/// disabled.
pub fn check<'a, M: Clone + 'a>(on: bool, label: &'a str, on_toggle: Option<M>) -> Check<'a, M> {
    Check {
        on,
        label,
        on_toggle,
        size: 16.0,
        spacing: 8.0,
        text_size: None,
        font: None,
        style: theme::github_checkbox_style,
    }
}

impl<M> Check<'_, M> {
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing;
        self
    }

    pub fn text_size(mut self, text_size: f32) -> Self {
        self.text_size = Some(text_size);
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = Some(font);
        self
    }

    pub fn style(mut self, style: fn(&Theme, Status) -> Style) -> Self {
        self.style = style;
        self
    }

    fn status(&self, over: bool) -> Status {
        let is_checked = self.on;
        if self.on_toggle.is_none() {
            Status::Disabled { is_checked }
        } else if over {
            Status::Hovered { is_checked }
        } else {
            Status::Active { is_checked }
        }
    }

    /// The look of `status`, with the colour the tick has when checked: an unchecked box still
    /// shows its tick while that is being undrawn.
    fn look(&self, theme: &Theme, status: Status) -> Style {
        let ticked = match status {
            Status::Active { .. } => Status::Active { is_checked: true },
            Status::Hovered { .. } => Status::Hovered { is_checked: true },
            Status::Disabled { .. } => Status::Disabled { is_checked: true },
        };
        Style {
            icon_color: (self.style)(theme, ticked).icon_color,
            ..(self.style)(theme, status)
        }
    }
}

struct State {
    /// How much of the tick is drawn.
    tick: Progress,
    /// The colours on their way; `None` before the first redraw.
    look: Option<Fade<Style>>,
    /// While the tick is being undrawn: the box's look as that began, and how much of the tick
    /// there was.
    undraw: Option<(Style, f32)>,
    /// What the last redraw showed.
    status: Option<Status>,
    clock: FrameClock,
    label: label_text::State<Paragraph>,
}

impl State {
    /// One redraw: moves the tick and the colours; true while either still moves. Switched off,
    /// the box fades by the same share of the way as the tick goes, so that the tick is seen
    /// going.
    fn animate(&mut self, now: Instant, on: bool, target: Style) -> bool {
        let look = self.look.get_or_insert_with(|| Fade::new(target));
        let share = self.tick.value();
        if on || share <= 0.0 {
            self.undraw = None;
        } else if self.undraw.is_none() {
            self.undraw = Some((look.value(), share));
        }
        self.tick.aim(f32::from(u8::from(on)));
        let dt = self.clock.dt(now);
        if motion::reduced_motion() {
            self.tick.snap();
        } else {
            self.tick.step(dt);
        }
        if let Some((from, start)) = self.undraw {
            let left = (self.tick.value() / start).min(1.0);
            *look = Fade::new(Style::mix(target, from, left));
        } else {
            look.aim(target);
            if motion::reduced_motion() {
                look.snap();
            } else {
                look.step(dt, FADE_SECS);
            }
        }
        let moving = !look.is_settled() || !self.tick.is_settled();
        self.clock.mark(now, moving);
        moving
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for Check<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            tick: Progress::new(f32::from(u8::from(self.on)), MARK_STIFFNESS),
            look: None,
            undraw: None,
            status: None,
            clock: FrameClock::default(),
            label: label_text::State::default(),
        })
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        layout::next_to_each_other(
            &limits.width(Length::Shrink),
            self.spacing,
            |_| layout::Node::new(Size::new(self.size, self.size)),
            |limits| {
                label_text::layout(
                    &mut state.label,
                    renderer,
                    limits,
                    self.label,
                    label_text::Format {
                        width: Length::Shrink,
                        height: Length::Shrink,
                        line_height: text::LineHeight::default(),
                        size: self.text_size.map(Pixels),
                        font: self.font,
                        align_x: text::Alignment::Default,
                        align_y: alignment::Vertical::Top,
                        shaping: text::Shaping::default(),
                        wrapping: text::Wrapping::default(),
                    },
                )
            },
        )
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let over = cursor.is_over(bounds);
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        | Event::Touch(touch::Event::FingerPressed { .. }) = event
        {
            if let Some(message) = self.on_toggle.as_ref().filter(|_| over) {
                // What was already taken by something above is not the person acting here.
                if !shell.is_event_captured() {
                    motion::note_action(motion::window_point(bounds.center()));
                }
                shell.publish(message.clone());
                shell.capture_event();
            }
        }

        let status = self.status(over);
        let state = tree.state.downcast_mut::<State>();
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            state.status = Some(status);
            // The app has one theme and no style reads it.
            if state.animate(*now, self.on, self.look(&Theme::Dark, status)) {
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
        defaults: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let style = state.look.map_or_else(
            || self.look(theme, self.status(cursor.is_over(layout.bounds()))),
            |look| look.value(),
        );
        let mut children = layout.children();

        if let Some(bounds) = children.next().map(|child| child.bounds()) {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: style.border,
                    ..renderer::Quad::default()
                },
                style.background,
            );
            let share = state.tick.value();
            let glyph = |renderer: &mut Renderer| {
                renderer.fill_text(
                    text::Text {
                        content: Renderer::CHECKMARK_ICON.to_string(),
                        font: Renderer::ICON_FONT,
                        size: Pixels(bounds.height * 0.7),
                        line_height: text::LineHeight::default(),
                        bounds: bounds.size(),
                        align_x: text::Alignment::Center,
                        align_y: alignment::Vertical::Center,
                        shaping: text::Shaping::Basic,
                        wrapping: text::Wrapping::default(),
                    },
                    bounds.center(),
                    style.icon_color,
                    *viewport,
                );
            };
            if share >= 1.0 {
                glyph(renderer);
            } else if share > 0.0 {
                // Wiped in from the left: the short arm first.
                let wiped = Rectangle {
                    width: bounds.width * (INK_FROM + INK_WIDTH * share),
                    ..bounds
                };
                if let Some(clip) = wiped.intersection(viewport) {
                    renderer.with_layer(clip, glyph);
                }
            }
        }

        if let Some(label) = children.next() {
            label_text::draw(
                renderer,
                defaults,
                label.bounds(),
                state.label.raw(),
                label_text::Style {
                    color: style.text_color,
                },
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) && self.on_toggle.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

impl<'a, M: Clone + 'a> From<Check<'a, M>> for Element<'a, M> {
    fn from(check: Check<'a, M>) -> Self {
        Element::new(check)
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::{checkbox, container};
    use iced::{mouse, Event, Point, Theme};

    use super::*;
    use crate::motion;
    use crate::widgets::test_rig::{distance, Rig, Shot};

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Flip,
    }

    type StyleOf = fn(&Theme, Status) -> Style;

    const STYLES: [StyleOf; 2] = [
        theme::github_checkbox_style,
        theme::warning_confirm_checkbox_style,
    ];

    /// A 15 px box at (10, 10) with its label after it.
    fn styled(on: bool, enabled: bool, style: StyleOf) -> Element<'static, Msg> {
        container(
            check(on, "Chỉ tô ô trống", enabled.then_some(Msg::Flip))
                .size(15.0)
                .text_size(12.0)
                .font(theme::UI_FONT_MEDIUM)
                .style(style),
        )
        .padding(10)
        .into()
    }

    fn view(on: bool, enabled: bool) -> Element<'static, Msg> {
        styled(on, enabled, theme::github_checkbox_style)
    }

    /// The control iced draws, as the app used it.
    fn old(on: bool, enabled: bool, style: StyleOf) -> Element<'static, Msg> {
        container(
            checkbox(on)
                .label("Chỉ tô ô trống")
                .size(15)
                .text_size(12)
                .font(theme::UI_FONT_MEDIUM)
                .style(style)
                .on_toggle_maybe(enabled.then_some(|_| Msg::Flip)),
        )
        .padding(10)
        .into()
    }

    const BOX: (f32, f32) = (17.0, 18.0);
    /// Over the label, well right of the box.
    const LABEL: (f32, f32) = (70.0, 18.0);

    fn rig() -> Rig {
        motion::set_reduced_motion(false);
        motion::take_action();
        Rig::new(160.0, 40.0)
    }

    fn press() -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
    }

    fn worst(a: &[u8], b: &[u8]) -> u8 {
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
    }

    fn settle(rig: &mut Rig, from: u64, on: bool) -> Shot {
        let mut ms = from;
        let mut shot = rig.frame(ms, view(on, true));
        while shot.asks {
            ms += 16;
            assert!(ms < from + 1500, "never settles");
            shot = rig.frame(ms, view(on, true));
        }
        shot
    }

    /// Columns of the box holding the dark tick on its blue face.
    fn ticked_columns(shot: &Shot) -> Vec<u32> {
        (12..23)
            .filter(|x| (13..23).any(|y| shot.pixel(*x, y)[2] < 140))
            .collect()
    }

    #[test]
    fn at_rest_the_pixels_equal_the_old_control() {
        for style in STYLES {
            for on in [false, true] {
                for enabled in [false, true] {
                    for over in [false, true] {
                        let (mut new_rig, mut old_rig) = (rig(), rig());
                        if over {
                            new_rig.point(BOX.0, BOX.1);
                            old_rig.point(BOX.0, BOX.1);
                        }
                        let new = new_rig.frame(0, styled(on, enabled, style));
                        let was = old_rig.frame(0, old(on, enabled, style));
                        let apart = worst(new.pixels(), was.pixels());
                        assert!(apart <= 8, "on {on} enabled {enabled} over {over}: {apart}");
                        assert!(!new.asks);
                    }
                }
            }
        }
    }

    #[test]
    fn the_tick_is_drawn_in_order_and_undrawn() {
        let mut rig = rig();
        rig.frame(0, view(false, true));
        rig.frame(1000, view(true, true));
        // Past the 83 ms of the box's fade, the tick is still on its way.
        let mid = rig.frame(1096, view(true, true));
        assert!(mid.asks);
        let whole = ticked_columns(&settle(&mut rig, 1112, true));
        let mid = ticked_columns(&mid);
        assert!(!mid.is_empty() && !whole.is_empty());
        assert_eq!(mid.first(), whole.first(), "the short arm first");
        assert!(mid.last() < whole.last(), "{mid:?} of {whole:?}");

        rig.frame(3000, view(false, true));
        let going = rig.frame(3040, view(false, true));
        assert!(going.asks);
        let gone = settle(&mut rig, 3056, false);
        let off = Rig::new(160.0, 40.0).frame(0, old(false, true, STYLES[0]));
        assert!(worst(gone.pixels(), off.pixels()) <= 8);
    }

    /// The widget's own update, on a shell whose event something above has already taken.
    fn pressed_after_capture<'a>(view: Element<'a, Msg>) -> Vec<Msg> {
        use iced::advanced::{clipboard, layout, Layout, Shell};

        let renderer = theme::test_renderer(13.0);
        let mut view = view;
        let mut tree = iced::advanced::widget::Tree::new(&view);
        let limits = layout::Limits::new(iced::Size::ZERO, iced::Size::new(160.0, 40.0));
        let node = view.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        shell.capture_event();
        view.as_widget_mut().update(
            &mut tree,
            &press(),
            Layout::new(&node),
            mouse::Cursor::Available(Point::new(BOX.0, BOX.1)),
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &iced::Rectangle::with_size(iced::Size::new(160.0, 40.0)),
        );
        messages
    }

    #[test]
    fn a_captured_event_is_not_noted_as_the_place() {
        motion::take_action();
        assert_eq!(pressed_after_capture(view(false, true)), vec![Msg::Flip]);
        assert_eq!(motion::take_action(), None);
    }

    #[test]
    fn a_touch_toggles_and_says_where() {
        let mut rig = rig();
        rig.point(LABEL.0, LABEL.1);
        let touch = Event::Touch(iced::touch::Event::FingerPressed {
            id: iced::touch::Finger(1),
            position: Point::new(LABEL.0, LABEL.1),
        });
        let (messages, _) = rig.send(view(false, true), &[touch]);
        assert_eq!(messages, vec![Msg::Flip]);
        assert!(motion::take_action().is_some());
    }

    #[test]
    fn the_tick_is_seen_going() {
        let mut rig = rig();
        let ticked = rig.frame(0, view(true, true));
        // A pixel of the short arm: the darkest one on the left half of the box.
        let (x, y) = (11..17)
            .flat_map(|x| (13..23).map(move |y| (x, y)))
            .min_by_key(|(x, y)| ticked.pixel(*x, *y)[2])
            .expect("a pixel");
        rig.frame(1000, view(false, true));
        // Half of the undraw with spring 420.
        let mid = rig.frame(1082, view(false, true));
        assert!(mid.asks);
        let (tick, face) = (mid.pixel(x, y), mid.pixel(12, 13));
        assert!(distance(tick, face) >= 40, "tick {tick:?} on {face:?}");
        let gone = settle(&mut rig, 1098, false);
        let off = Rig::new(160.0, 40.0).frame(0, old(false, true, STYLES[0]));
        assert!(worst(gone.pixels(), off.pixels()) <= 8);
        assert!(!rig.frame(5000, view(false, true)).asks);
    }

    #[test]
    fn a_click_on_the_label_toggles() {
        for at in [BOX, LABEL] {
            let mut rig = rig();
            rig.point(at.0, at.1);
            let (messages, _) = rig.send(view(false, true), &[press()]);
            assert_eq!(messages, vec![Msg::Flip], "{at:?}");
            let acted: Point = motion::take_action().expect("noted");
            assert!(acted.x > 30.0 && acted.x < 90.0, "the middle of the control: {acted:?}");
        }
    }

    #[test]
    fn disabled_takes_no_click() {
        let mut rig = rig();
        rig.point(BOX.0, BOX.1);
        let (messages, asks) = rig.send(view(false, false), &[press()]);
        assert!(messages.is_empty() && !asks);
        assert_eq!(motion::take_action(), None);
    }

    #[test]
    fn rest_asks_for_no_frame() {
        let mut rig = rig();
        assert!(!rig.frame(0, view(true, true)).asks);
        assert!(!rig.frame(1000, view(true, true)).asks);
    }

    #[test]
    fn reduced_motion_jumps() {
        let mut rig = rig();
        rig.frame(0, view(false, true));
        motion::set_reduced_motion(true);
        let now = rig.frame(1000, view(true, true));
        motion::set_reduced_motion(false);
        assert!(!now.asks);
        let on = Rig::new(160.0, 40.0).frame(0, old(true, true, STYLES[0]));
        assert!(worst(now.pixels(), on.pixels()) <= 8);
    }
}
