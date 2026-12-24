//! iced's toggler with its knob gliding and its colours fading.

use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, renderer, Clipboard, Renderer as _, Shell};
use iced::widget::toggler::{self, Status, Style};
use iced::{
    border, touch, window, Background, Border, Element, Event, Length, Rectangle, Renderer, Size,
    Theme,
};

use crate::motion::{self, Fade, FrameClock, Mix, Progress, FADE_SECS, MARK_STIFFNESS};
use crate::theme;
use crate::widgets::pressable::{mix_background, mix_color};

impl Mix for Style {
    fn mix(a: Self, b: Self, t: f32) -> Self {
        if t <= 0.0 {
            return a;
        }
        if t >= 1.0 {
            return b;
        }
        let fill = |a: Background, b: Background| mix_background(Some(a), Some(b), t).unwrap_or(b);
        Style {
            background: fill(a.background, b.background),
            foreground: fill(a.foreground, b.foreground),
            background_border_color: mix_color(
                a.background_border_color,
                b.background_border_color,
                t,
            ),
            foreground_border_color: mix_color(
                a.foreground_border_color,
                b.foreground_border_color,
                t,
            ),
            ..b
        }
    }
}

pub struct Switch<'a, M> {
    on: bool,
    on_toggle: Option<M>,
    size: f32,
    marker: std::marker::PhantomData<&'a ()>,
}

/// A switch showing `on`; a click publishes `on_toggle`, and without one it is disabled.
pub fn switch<'a, M: Clone + 'a>(on: bool, on_toggle: Option<M>) -> Switch<'a, M> {
    Switch {
        on,
        on_toggle,
        size: 16.0,
        marker: std::marker::PhantomData,
    }
}

impl<M> Switch<'_, M> {
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    fn status(&self, over: bool) -> Status {
        let is_toggled = self.on;
        if self.on_toggle.is_none() {
            Status::Disabled { is_toggled }
        } else if over {
            Status::Hovered { is_toggled }
        } else {
            Status::Active { is_toggled }
        }
    }
}

struct State {
    /// The knob's way from off (0) to on (1).
    knob: Progress,
    /// The colours on their way; `None` before the first redraw.
    look: Option<Fade<Style>>,
    /// What the last redraw showed.
    status: Option<Status>,
    clock: FrameClock,
}

impl State {
    fn new(on: bool) -> Self {
        Self {
            knob: Progress::new(f32::from(u8::from(on)), MARK_STIFFNESS),
            look: None,
            status: None,
            clock: FrameClock::default(),
        }
    }

    /// One redraw: moves the knob and the colours; true while either still moves.
    fn animate(&mut self, now: Instant, on: bool, target: Style) -> bool {
        let look = self.look.get_or_insert_with(|| Fade::new(target));
        look.aim(target);
        self.knob.aim(f32::from(u8::from(on)));
        let dt = self.clock.dt(now);
        if motion::reduced_motion() {
            look.snap();
            self.knob.snap();
        } else {
            look.step(dt, FADE_SECS);
            self.knob.step(dt);
        }
        let moving = !look.is_settled() || !self.knob.is_settled();
        self.clock.mark(now, moving);
        moving
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for Switch<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::new(self.on))
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        _limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(Size::new(2.0 * self.size, self.size))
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
            if state.animate(*now, self.on, toggler::default(&theme::dark_theme(), status)) {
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
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<State>();
        let style = state.look.map_or_else(
            || toggler::default(theme, self.status(cursor.is_over(bounds))),
            |look| look.value(),
        );
        let radius = style
            .border_radius
            .unwrap_or_else(|| border::Radius::new(bounds.height / 2.0));
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border {
                    radius,
                    width: style.background_border_width,
                    color: style.background_border_color,
                },
                ..renderer::Quad::default()
            },
            style.background,
        );

        let padding = (style.padding_ratio * bounds.height).round();
        let side = bounds.height - 2.0 * padding;
        let knob = renderer::Quad {
            bounds: Rectangle {
                x: bounds.x + padding + (bounds.width - bounds.height) * state.knob.value(),
                y: bounds.y + padding,
                width: side,
                height: side,
            },
            border: Border {
                radius,
                width: style.foreground_border_width,
                color: style.foreground_border_color,
            },
            ..renderer::Quad::default()
        };
        renderer.fill_quad(
            renderer::Quad {
                // Crisp at rest; on its way the knob glides between pixels.
                snap: knob.snap && state.knob.is_settled(),
                ..knob
            },
            style.foreground,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        match (cursor.is_over(layout.bounds()), &self.on_toggle) {
            (true, Some(_)) => mouse::Interaction::Pointer,
            (true, None) => mouse::Interaction::NotAllowed,
            (false, _) => mouse::Interaction::default(),
        }
    }
}

impl<'a, M: Clone + 'a> From<Switch<'a, M>> for Element<'a, M> {
    fn from(switch: Switch<'a, M>) -> Self {
        Element::new(switch)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use iced::widget::{container, toggler};
    use iced::{mouse, touch, Event, Point};

    use super::*;
    use crate::motion;
    use crate::widgets::test_rig::Rig;

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Flip,
    }

    /// An 18 px switch at (10, 10): its track is 36 x 18.
    fn view(on: bool, enabled: bool) -> Element<'static, Msg> {
        container(switch(on, enabled.then_some(Msg::Flip)).size(18.0))
            .padding(10)
            .into()
    }

    /// The control iced draws, as the app used it.
    fn old(on: bool, enabled: bool) -> Element<'static, Msg> {
        container(
            toggler(on)
                .size(18)
                .on_toggle_maybe(enabled.then_some(|_| Msg::Flip)),
        )
        .padding(10)
        .into()
    }

    const INSIDE: (f32, f32) = (20.0, 19.0);

    fn rig() -> Rig {
        motion::set_reduced_motion(false);
        motion::take_action();
        Rig::new(70.0, 40.0)
    }

    fn press() -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
    }

    fn worst(a: &[u8], b: &[u8]) -> u8 {
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
    }

    #[test]
    fn at_rest_the_pixels_equal_the_old_control() {
        for on in [false, true] {
            for enabled in [false, true] {
                for over in [false, true] {
                    let (mut new_rig, mut old_rig) = (rig(), rig());
                    if over {
                        new_rig.point(INSIDE.0, INSIDE.1);
                        old_rig.point(INSIDE.0, INSIDE.1);
                    }
                    let new = new_rig.frame(0, view(on, enabled));
                    let was = old_rig.frame(0, old(on, enabled));
                    let apart = worst(new.pixels(), was.pixels());
                    assert!(apart <= 8, "on {on} enabled {enabled} over {over}: {apart}");
                    assert!(!new.asks);
                }
            }
        }
    }

    #[test]
    fn the_knob_glides_and_turns_round_mid_way() {
        motion::set_reduced_motion(false);
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let look = |on| {
            iced::widget::toggler::default(
                &crate::theme::dark_theme(),
                iced::widget::toggler::Status::Active { is_toggled: on },
            )
        };
        let mut state = State::new(false);
        assert!(!state.animate(at(0), false, look(false)), "at rest");
        assert!(state.animate(at(1000), true, look(true)));
        assert_eq!(state.knob.value(), 0.0, "nothing jumps on the first frame");
        assert!(state.animate(at(1048), true, look(true)));
        let mid = state.knob.value();
        assert!(mid > 0.05 && mid < 0.95, "{mid}");
        // Turned round: it goes on a little with the speed it has, then comes back.
        assert!(state.animate(at(1064), false, look(false)));
        assert!((state.knob.value() - mid).abs() < 0.25, "jumped to {}", state.knob.value());
        let mut ms = 1064;
        while state.animate(at(ms), false, look(false)) {
            ms += 16;
            assert!(ms < 2500, "never settles");
        }
        assert_eq!(state.knob.value(), 0.0);
    }

    #[test]
    fn a_change_is_seen_on_its_way_and_ends_as_the_old_control() {
        let mut rig = rig();
        let off = rig.frame(0, view(false, true)).pixels().to_vec();
        rig.frame(1000, view(true, true));
        let mid = rig.frame(1040, view(true, true));
        assert!(mid.asks);
        let mut shot = rig.frame(1056, view(true, true));
        let mut ms = 1056;
        while shot.asks {
            ms += 16;
            assert!(ms < 2500, "never settles");
            shot = rig.frame(ms, view(true, true));
        }
        let on = Rig::new(70.0, 40.0).frame(0, old(true, true)).pixels().to_vec();
        assert!(worst(shot.pixels(), &on) <= 8);
        assert!(worst(mid.pixels(), &on) > 8 && worst(mid.pixels(), &off) > 8);
    }

    #[test]
    fn a_click_or_a_touch_toggles_and_says_where() {
        for event in [
            press(),
            Event::Touch(touch::Event::FingerPressed {
                id: touch::Finger(1),
                position: Point::new(INSIDE.0, INSIDE.1),
            }),
        ] {
            let mut rig = rig();
            rig.point(INSIDE.0, INSIDE.1);
            let (messages, _) = rig.send(view(false, true), &[event]);
            assert_eq!(messages, vec![Msg::Flip]);
            assert_eq!(motion::take_action(), Some(Point::new(28.0, 19.0)));
        }
    }

    #[test]
    fn a_captured_event_is_not_noted_as_the_place() {
        use iced::advanced::{clipboard, layout, Layout, Shell};

        motion::take_action();
        let renderer = crate::theme::test_renderer(13.0);
        let mut view = view(false, true);
        let mut tree = iced::advanced::widget::Tree::new(&view);
        let limits = layout::Limits::new(iced::Size::ZERO, iced::Size::new(70.0, 40.0));
        let node = view.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        shell.capture_event();
        view.as_widget_mut().update(
            &mut tree,
            &press(),
            Layout::new(&node),
            mouse::Cursor::Available(Point::new(INSIDE.0, INSIDE.1)),
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &iced::Rectangle::with_size(iced::Size::new(70.0, 40.0)),
        );
        assert_eq!(messages, vec![Msg::Flip]);
        assert_eq!(motion::take_action(), None);
    }

    #[test]
    fn disabled_takes_no_click() {
        let mut rig = rig();
        rig.point(INSIDE.0, INSIDE.1);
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
        let on = Rig::new(70.0, 40.0).frame(0, old(true, true));
        assert!(worst(now.pixels(), on.pixels()) <= 8);
    }
}
