//! iced's text input or text editor with its face and rim drawn under it, so that focus, hover
//! and disabled fade instead of changing at once.
//!
//! The input is wrapped, not replaced: it keeps its id, focus, selection, clipboard and IME. Give
//! it [`input_style`] or [`editor_style`], which leave the face and rim to the field.

use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::Focusable;
use iced::advanced::widget::{tree, Id, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::widget::{text_editor, text_input};
use iced::{
    window, Background, Border, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme,
    Vector,
};

use crate::glass;
use crate::motion::{self, Fade, FrameClock, Mix, FADE_SECS};
use crate::widgets::pressable::{mix_background, mix_color};

/// The face and rim of a field.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Face {
    background: Background,
    border: Border,
}

impl Face {
    /// The look of `status`, which a text editor shares with a text input.
    fn of(status: text_input::Status) -> Self {
        // The app has one theme and no style reads it.
        let style = glass::input_style(&Theme::Dark, status);
        Face {
            background: style.background,
            border: style.border,
        }
    }
}

impl Mix for Face {
    fn mix(a: Self, b: Self, t: f32) -> Self {
        if t <= 0.0 {
            return a;
        }
        if t >= 1.0 {
            return b;
        }
        Face {
            background: mix_background(Some(a.background), Some(b.background), t)
                .unwrap_or(b.background),
            border: Border {
                color: mix_color(a.border.color, b.border.color, t),
                ..b.border
            },
        }
    }
}

fn bare() -> (Background, Border) {
    (Background::Color(Color::TRANSPARENT), Border::default())
}

/// `glass::input_style` without the face and rim.
pub fn input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let (background, border) = bare();
    text_input::Style {
        background,
        border,
        ..glass::input_style(theme, status)
    }
}

/// `glass::text_editor_style` without the face and rim.
pub fn editor_style(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let (background, border) = bare();
    text_editor::Style {
        background,
        border,
        ..glass::text_editor_style(theme, status)
    }
}

/// Asks the wrapped input whether it has the focus.
#[derive(Default)]
struct Probe(bool);

impl Operation for Probe {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        self.0 |= state.is_focused();
    }
}

#[derive(Default)]
struct State {
    /// The look on its way; `None` before the first redraw.
    look: Option<Fade<Face>>,
    /// What the last redraw showed.
    status: Option<text_input::Status>,
    clock: FrameClock,
}

impl State {
    /// One redraw: moves the look towards that of `status`; true while it still moves.
    fn animate(&mut self, now: Instant, status: text_input::Status) -> bool {
        self.status = Some(status);
        let target = Face::of(status);
        let look = self.look.get_or_insert_with(|| Fade::new(target));
        look.aim(target);
        let dt = self.clock.dt(now);
        if motion::reduced_motion() {
            look.snap();
        } else {
            look.step(dt, FADE_SECS);
        }
        let moving = !look.is_settled();
        self.clock.mark(now, moving);
        moving
    }
}

struct Field<'a, M> {
    input: Element<'a, M>,
    enabled: bool,
}

/// iced's text input or text editor with its border drawn by us, so that focus, hover and
/// disabled fade in 83 ms. `enabled` is false for an input without `on_input` or `on_action`.
pub fn field<'a, M: 'a>(input: impl Into<Element<'a, M>>, enabled: bool) -> Element<'a, M> {
    Element::new(Field {
        input: input.into(),
        enabled,
    })
}

impl<M> Field<'_, M> {
    fn status(&self, focused: bool, over: bool) -> text_input::Status {
        if !self.enabled {
            text_input::Status::Disabled
        } else if focused {
            text_input::Status::Focused { is_hovered: over }
        } else if over {
            text_input::Status::Hovered
        } else {
            text_input::Status::Active
        }
    }
}

impl<M> Widget<M, Theme, Renderer> for Field<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.input)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.input));
    }

    fn size(&self) -> Size<Length> {
        self.input.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.input.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.input
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.input
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        self.input.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let mut probe = Probe::default();
        self.input
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, &mut probe);
        let status = self.status(probe.0, cursor.is_over(layout.bounds()));
        let state = tree.state.downcast_mut::<State>();
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            if state.animate(*now, status) {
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
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let face = state.look.map_or_else(
            || Face::of(self.status(false, cursor.is_over(layout.bounds()))),
            |look| look.value(),
        );
        renderer.fill_quad(
            renderer::Quad {
                bounds: layout.bounds(),
                border: face.border,
                ..renderer::Quad::default()
            },
            face.background,
        );
        self.input.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.input.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.input.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::widget::operation::focusable::{focus, focus_next};
    use iced::keyboard::{self, key, Key, Location, Modifiers};
    use iced::widget::{column, container, text_editor, text_input, Id};
    use iced::{mouse, Element, Event};

    use super::*;
    use crate::motion;
    use crate::theme;
    use crate::views::steps::step_repo::REPO_PATH_INPUT_ID;
    use crate::widgets::test_rig::{Rig, Shot};

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Typed(String),
        Second(String),
        Edited(text_editor::Action),
    }

    // The input is 160 x 31.6 at (10, 10).
    const RIM: (u32, u32) = (10, 26);
    const INSIDE: (f32, f32) = (60.0, 26.0);

    fn input<'a>(enabled: bool) -> text_input::TextInput<'a, Msg> {
        let input = text_input("Tên", "an")
            .id(REPO_PATH_INPUT_ID)
            .padding([8, 10])
            .size(12)
            .font(theme::MONO_FONT)
            .width(160);
        input.on_input_maybe(enabled.then_some(Msg::Typed))
    }

    fn view(enabled: bool) -> Element<'static, Msg> {
        container(field(input(enabled).style(input_style), enabled))
            .padding(10)
            .into()
    }

    /// The control as the app used it.
    fn old(enabled: bool) -> Element<'static, Msg> {
        container(input(enabled).style(glass::input_style)).padding(10).into()
    }

    fn editor(content: &text_editor::Content, enabled: bool, bare: bool) -> Element<'_, Msg> {
        let mut editor = text_editor(content)
            .id("templates")
            .height(60)
            .padding([6, 8])
            .size(12)
            .font(theme::MONO_FONT);
        if enabled {
            editor = editor.on_action(Msg::Edited);
        }
        if bare {
            container(field(editor.style(editor_style), enabled)).padding(10).into()
        } else {
            container(editor.style(glass::text_editor_style)).padding(10).into()
        }
    }

    fn rig() -> Rig {
        motion::set_reduced_motion(false);
        motion::take_action();
        Rig::new(200.0, 100.0)
    }

    fn press() -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
    }

    fn release() -> Event {
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
    }

    fn worst(a: &[u8], b: &[u8]) -> u8 {
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
    }

    fn apart(a: [u8; 3], b: [u8; 3]) -> u8 {
        crate::widgets::test_rig::distance(a, b)
    }

    fn between(mid: [u8; 3], from: [u8; 3], to: [u8; 3]) -> bool {
        apart(mid, from) > 12 && apart(mid, to) > 12
    }

    #[test]
    fn at_rest_the_pixels_equal_the_old_control() {
        for enabled in [false, true] {
            for over in [false, true] {
                for focused in [false, true] {
                    let case = format!("enabled {enabled} over {over} focused {focused}");
                    let (mut new_rig, mut old_rig) = (rig(), rig());
                    if over {
                        new_rig.point(INSIDE.0, INSIDE.1);
                        old_rig.point(INSIDE.0, INSIDE.1);
                    }
                    if focused {
                        new_rig.operate(view(enabled), focus::<()>(Id::from(REPO_PATH_INPUT_ID)));
                        old_rig.operate(old(enabled), focus::<()>(Id::from(REPO_PATH_INPUT_ID)));
                    }
                    let new = new_rig.frame(0, view(enabled));
                    let was = old_rig.frame(0, old(enabled));
                    assert!(worst(new.pixels(), was.pixels()) <= 8, "input {case}");

                    // iced never draws a disabled editor's own look, so there is none to equal.
                    if !enabled {
                        continue;
                    }
                    let content = text_editor::Content::with_text("chore: log ({date})");
                    let (mut new_rig, mut old_rig) = (rig(), rig());
                    if over {
                        new_rig.point(INSIDE.0, INSIDE.1);
                        old_rig.point(INSIDE.0, INSIDE.1);
                    }
                    if focused {
                        let id = Id::from("templates");
                        new_rig.operate(editor(&content, true, true), focus::<()>(id.clone()));
                        old_rig.operate(editor(&content, true, false), focus::<()>(id));
                    }
                    let new = new_rig.frame(0, editor(&content, true, true));
                    let was = old_rig.frame(0, editor(&content, true, false));
                    assert!(worst(new.pixels(), was.pixels()) <= 8, "editor {case}");
                }
            }
        }
    }

    #[test]
    fn focus_fades_the_border_in_83_ms() {
        let mut rig = rig();
        rig.point(INSIDE.0, INSIDE.1);
        let before = rig.frame(0, view(true)).pixel(RIM.0, RIM.1);
        let (_, asks) = rig.send(view(true), &[press()]);
        assert!(asks, "a click asks for the frame that starts the fade");
        rig.send(view(true), &[release()]);
        assert_eq!(rig.frame(1000, view(true)).pixel(RIM.0, RIM.1), before, "nothing jumps");
        let mid = rig.frame(1041, view(true)).pixel(RIM.0, RIM.1);
        let done: Shot = rig.frame(1084, view(true));
        let after = done.pixel(RIM.0, RIM.1);
        assert!(between(mid, before, after), "{before:?} {mid:?} {after:?}");
        let mut focused = Rig::new(200.0, 100.0);
        focused.operate(old(true), focus::<()>(Id::from(REPO_PATH_INPUT_ID)));
        assert_eq!(after, focused.frame(0, old(true)).pixel(RIM.0, RIM.1));
        // A click elsewhere fades it out again.
        rig.point(190.0, 90.0);
        rig.send(view(true), &[press()]);
        rig.frame(2000, view(true));
        let leaving = rig.frame(2041, view(true)).pixel(RIM.0, RIM.1);
        let left = rig.frame(2084, view(true));
        assert!(between(leaving, after, left.pixel(RIM.0, RIM.1)), "{leaving:?}");
        assert!(!left.asks);
    }

    #[test]
    fn disabled_fades_in_too() {
        let mut rig = rig();
        let before = rig.frame(0, view(true)).pixel(RIM.0, RIM.1);
        rig.frame(1000, view(false));
        let mid = rig.frame(1041, view(false)).pixel(RIM.0, RIM.1);
        let done = rig.frame(1084, view(false));
        assert!(!done.asks);
        let after = done.pixel(RIM.0, RIM.1);
        assert!(apart(before, mid) > 4 && apart(mid, after) > 4, "{before:?} {mid:?} {after:?}");
    }

    fn typed(text: &str) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character(text.into()),
            modified_key: Key::Character(text.into()),
            physical_key: key::Physical::Code(key::Code::KeyX),
            location: Location::Standard,
            modifiers: Modifiers::default(),
            text: Some(text.into()),
            repeat: false,
        })
    }

    #[test]
    fn focus_by_id_still_works() {
        let mut rig = rig();
        let before = rig.frame(0, view(true)).pixel(RIM.0, RIM.1);
        rig.operate(view(true), focus::<()>(Id::from(REPO_PATH_INPUT_ID)));
        rig.frame(1000, view(true));
        let shot = rig.frame(1100, view(true));
        assert!(apart(shot.pixel(RIM.0, RIM.1), before) > 40, "lit");
        assert_eq!(rig.send(view(true), &[typed("x")]).0, vec![Msg::Typed("anx".into())]);

        // Tab order: the next field after it is the second one.
        let two = || -> Element<'static, Msg> {
            let second = text_input("Email", "").on_input(Msg::Second).style(input_style);
            column![field(input(true).style(input_style), true), field(second, true)].into()
        };
        let mut rig = Rig::new(200.0, 100.0);
        rig.operate(two(), focus_next::<()>());
        assert_eq!(rig.send(two(), &[typed("x")]).0, vec![Msg::Typed("anx".into())]);
        rig.operate(two(), focus_next::<()>());
        assert_eq!(rig.send(two(), &[typed("x")]).0, vec![Msg::Second("x".into())]);
    }

    #[test]
    fn rest_asks_for_no_frame() {
        for enabled in [false, true] {
            let mut rig = rig();
            assert!(!rig.frame(0, view(enabled)).asks);
            assert!(!rig.frame(1000, view(enabled)).asks);
            rig.point(INSIDE.0, INSIDE.1);
            let mut ms = 2000;
            while rig.frame(ms, view(enabled)).asks {
                ms += 16;
                assert!(ms < 2500, "never settles");
            }
            assert!(!rig.frame(5000, view(enabled)).asks);
        }
    }

    #[test]
    fn reduced_motion_jumps() {
        let mut rig = rig();
        rig.frame(0, view(true));
        motion::set_reduced_motion(true);
        let now = rig.frame(1000, view(false));
        motion::set_reduced_motion(false);
        assert!(!now.asks);
        let was = Rig::new(200.0, 100.0).frame(0, old(false));
        assert!(worst(now.pixels(), was.pixels()) <= 8);
    }
}
