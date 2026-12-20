//! What links the widgets to the moving glass: transparent wrappers that change nothing in the
//! layout.
//!
//! - [`wave_scope`] hands the waves of the frame being drawn to everything under it, so that
//!   heatmap cells and controls can read them at their own place.
//! - [`scroll_tracked`] keeps the window position right for what sits in a scrollable.
//! - [`acted`] does for iced's own controls what `pressable` does for itself: it says where the
//!   person acted when they publish, and lights their rim as a wave passes.

use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::Scrollable;
use iced::advanced::widget::{tree, Id, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::{
    Background, Border, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector,
};

use crate::motion::{self, WaveField};
use crate::views::glass_gpu::WAVE_LINE_TINT;

/// Opacity of a control's rim at the height of a full wave.
const RIM_ALPHA: f32 = 0.45;
/// A wave weaker than this at a control draws no rim.
const RIM_FROM: f32 = 0.02;

/// Lights the rim of a control at `bounds` (widget coordinates) by what the waves do there, in
/// the colour of the wave's crest. `frame` is the border the control's style draws: one that
/// cannot be seen is not lit, so a wave never outlines what has no outline.
pub fn rim(renderer: &mut Renderer, bounds: Rectangle, frame: Border) {
    if frame.width <= 0.0 || frame.color.a <= 0.0 {
        return;
    }
    let hit = motion::frame_hit(motion::window_point(bounds.center()));
    if hit < RIM_FROM {
        return;
    }
    let [r, g, b] = WAVE_LINE_TINT;
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: Border {
                color: Color::from_rgba(r, g, b, RIM_ALPHA * hit),
                ..frame
            },
            ..renderer::Quad::default()
        },
        Background::Color(Color::TRANSPARENT),
    );
}

enum Kind<'a> {
    Scope(&'a WaveField),
    Scrolled,
    Acted { frame: Border },
}

struct Link<'a, Message> {
    content: Element<'a, Message>,
    kind: Kind<'a>,
}

/// Everything under `content` sees `waves` while it is drawn by the GPU renderer. Without it
/// there is no moving glass, and nothing swells or lights.
pub fn wave_scope<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    waves: &'a WaveField,
) -> Element<'a, Message> {
    Element::new(Link {
        content: content.into(),
        kind: Kind::Scope(waves),
    })
}

/// `content` holds a scrollable: what is inside it learns how far it is scrolled.
pub fn scroll_tracked<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Link {
        content: content.into(),
        kind: Kind::Scrolled,
    })
}

/// `control` (a toggler, checkbox or pick list) notes where it is whenever it publishes.
/// `frame` is the border its style draws around it; `Border::default()` for one that has none.
pub fn acted<'a, Message: 'a>(
    control: impl Into<Element<'a, Message>>,
    frame: Border,
) -> Element<'a, Message> {
    Element::new(Link {
        content: control.into(),
        kind: Kind::Acted { frame },
    })
}

/// Reads how far the first scrollable under a widget is scrolled.
#[derive(Default)]
struct Probe(Option<Vector>);

impl Operation for Probe {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        // Nothing past the first scrollable is of use.
        if self.0.is_none() {
            operate(self);
        }
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.0.get_or_insert(translation);
    }
}

#[derive(Default)]
struct State {
    scrolled: Vector,
}

/// Runs `update` on a shell of its own and, if it published, notes `at` as the place the
/// person acted.
fn noting<Message>(
    shell: &mut Shell<'_, Message>,
    at: iced::Point,
    update: impl FnOnce(&mut Shell<'_, Message>),
) {
    // A captured event stays captured for the control.
    if shell.is_event_captured() {
        update(shell);
        return;
    }
    let mut published = Vec::new();
    let mut own = Shell::new(&mut published);
    update(&mut own);
    if !own.is_empty() {
        motion::note_action(at);
    }
    shell.merge(own, |message| message);
}

impl<Message> Widget<Message, Theme, Renderer> for Link<'_, Message> {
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
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
        let draw = |renderer: &mut Renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        };
        match self.kind {
            Kind::Scope(waves) => {
                let shader = matches!(renderer, Renderer::Primary(_));
                motion::set_frame_waves(shader.then(|| (waves, Instant::now())));
                draw(renderer);
                motion::set_frame_waves(None);
            }
            Kind::Scrolled => {
                let scrolled = tree.state.downcast_ref::<State>().scrolled;
                motion::with_scroll(scrolled, || draw(renderer));
            }
            Kind::Acted { frame } => {
                draw(renderer);
                rim(renderer, layout.bounds(), frame);
            }
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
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
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let content = &mut self.content;
        let child = &mut tree.children[0];
        let mut forward = |shell: &mut Shell<'_, Message>| {
            content.as_widget_mut().update(
                child, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        };
        match self.kind {
            Kind::Scope(_) => forward(shell),
            Kind::Scrolled => {
                let state = tree.state.downcast_mut::<State>();
                motion::with_scroll(state.scrolled, || forward(shell));
                // The event may have scrolled it.
                let mut probe = Probe::default();
                content
                    .as_widget_mut()
                    .operate(child, layout, renderer, &mut probe);
                state.scrolled = probe.0.unwrap_or_default();
            }
            Kind::Acted { .. } => {
                let at = motion::window_point(layout.bounds().center());
                noting(shell, at, forward);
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
        self.content.as_widget().mouse_interaction(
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
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        // A menu belongs to the control that opened it: choosing in it acts there.
        let at = matches!(self.kind, Kind::Acted { .. })
            .then(|| motion::window_point(layout.bounds().center() + translation));
        let menu = self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )?;
        Some(match at {
            Some(at) => overlay::Element::new(Box::new(Menu { menu, at })),
            None => menu,
        })
    }
}

/// An open menu that notes its control's place when something is chosen.
struct Menu<'a, Message> {
    menu: overlay::Element<'a, Message, Theme, Renderer>,
    at: iced::Point,
}

impl<Message> overlay::Overlay<Message, Theme, Renderer> for Menu<'_, Message> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        self.menu.as_overlay_mut().layout(renderer, bounds)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.menu
            .as_overlay()
            .draw(renderer, theme, style, layout, cursor);
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.menu
            .as_overlay_mut()
            .operate(layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let menu = &mut self.menu;
        noting(shell, self.at, |shell| {
            menu.as_overlay_mut()
                .update(event, layout, cursor, renderer, clipboard, shell);
        });
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.menu
            .as_overlay()
            .mouse_interaction(layout, cursor, renderer)
    }

    fn overlay<'a>(
        &'a mut self,
        layout: Layout<'a>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        self.menu.as_overlay_mut().overlay(layout, renderer)
    }

    fn index(&self) -> f32 {
        self.menu.as_overlay().index()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use iced::widget::{checkbox, column, container, pick_list, scrollable, space, text, toggler};
    use iced::Point;

    use super::*;
    use crate::glass;
    use crate::theme;
    use crate::widgets::hold_button::{hold_confirm_button, HoldConfirmButton, HoldConfirmState};
    use crate::widgets::pressable::{pressable, ButtonKind};
    use crate::widgets::test_rig::Rig;

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Go,
        Stop,
        Toggled(bool),
        Chose(&'static str),
    }

    fn rig() -> Rig {
        motion::set_reduced_motion(false);
        motion::take_action();
        Rig::new(200.0, 220.0)
    }

    fn button(event: fn(mouse::Button) -> mouse::Event) -> Event {
        Event::Mouse(event(mouse::Button::Left))
    }

    /// Presses and releases at `at`; what was published and where it says it happened.
    fn click(rig: &mut Rig, view: impl Fn() -> Element<'static, Msg>, at: (f32, f32)) -> (Vec<Msg>, Option<Point>) {
        rig.point(at.0, at.1);
        let (mut messages, _) = rig.send(view(), &[button(mouse::Event::ButtonPressed)]);
        let (released, _) = rig.send(view(), &[button(mouse::Event::ButtonReleased)]);
        messages.extend(released);
        (messages, motion::take_action())
    }

    fn scrolled() -> Element<'static, Msg> {
        let list = column![
            space().height(300),
            pressable(space(), ButtonKind::Primary, Some(Msg::Go)).width(100).height(30),
            space().height(300),
        ];
        container(scroll_tracked(scrollable(list).height(200).width(150)))
            .padding(10)
            .into()
    }

    #[test]
    fn a_press_in_a_scrolled_list_says_where_it_is_on_the_screen() {
        let mut rig = rig();
        rig.frame(0, scrolled());
        rig.point(50.0, 100.0);
        let wheel = Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -250.0 },
        });
        rig.send(scrolled(), &[wheel]);
        rig.frame(16, scrolled());
        // The button's layout is at y 310..340; scrolled by 250 it shows at 60..90.
        let (messages, at) = click(&mut rig, scrolled, (30.0, 75.0));
        assert_eq!(messages, vec![Msg::Go]);
        assert_eq!(at, Some(Point::new(60.0, 75.0)));
    }

    #[test]
    fn a_toggle_says_where_it_is_only_when_it_acts() {
        let enabled = || {
            container(acted(toggler(false).size(20).on_toggle(Msg::Toggled), Border::default()))
                .padding(10)
                .into()
        };
        let (messages, at) = click(&mut rig(), enabled, (20.0, 20.0));
        assert_eq!(messages, vec![Msg::Toggled(true)]);
        let at = at.expect("noted");
        assert!((at.y - 20.0).abs() < 1.0 && at.x > 10.0 && at.x < 60.0, "{at:?}");
        let disabled = || container(acted(toggler(false).size(20), Border::default())).padding(10).into();
        assert_eq!(click(&mut rig(), disabled, (20.0, 20.0)), (vec![], None));
    }

    #[test]
    fn a_choice_from_a_menu_says_where_its_list_is() {
        let view = || {
            let list = pick_list(["một", "hai"], None::<&str>, Msg::Chose).width(100);
            container(acted(list, Border::default())).padding(10).into()
        };
        let mut rig = rig();
        rig.frame(0, view());
        let (messages, at) = click(&mut rig, view, (30.0, 20.0));
        assert_eq!((messages, at), (vec![], None), "opening the menu does nothing yet");
        // The first entry is just under the list.
        rig.point(30.0, 48.0);
        let moved = Event::Mouse(mouse::Event::CursorMoved { position: Point::new(30.0, 48.0) });
        rig.send(view(), &[moved]);
        let (messages, _) = rig.send(view(), &[button(mouse::Event::ButtonPressed)]);
        assert_eq!(messages, vec![Msg::Chose("một")]);
        let at = motion::take_action().expect("noted");
        assert!((at.x - 60.0).abs() < 1.0 && at.y < 40.0, "the list's middle: {at:?}");
    }

    #[test]
    fn a_hold_button_says_where_it_is_as_the_hold_starts_and_a_disabled_one_does_not() {
        for disabled in [false, true] {
            let view = move || {
                let state = HoldConfirmState::new(Duration::from_secs(1));
                let button = HoldConfirmButton::new(&state, "Giữ", "Đang giữ", Msg::Go, Msg::Stop)
                    .disabled(disabled);
                container(hold_confirm_button(button, Length::Fixed(120.0))).padding(10).into()
            };
            let mut rig = rig();
            rig.point(30.0, 28.0);
            rig.send(view(), &[button(mouse::Event::ButtonPressed)]);
            let want = (!disabled).then(|| Point::new(70.0, 28.0));
            assert_eq!(motion::take_action(), want);
        }
    }

    /// `view` drawn at rest and at the moment the front of a full wave is on (70, 35).
    fn at_rest_and_at_the_peak(view: impl Fn() -> Element<'static, Msg>) -> [Vec<u8>; 2] {
        let at = Point::new(70.0, 35.0);
        let t0 = Instant::now();
        let mut field = WaveField::new();
        assert!(field.spawn(t0, Point::new(700.0, 35.0), 1.0, Size::new(800.0, 220.0)));
        let peak = (0..950)
            .map(|ms| t0 + Duration::from_millis(ms))
            .max_by(|a, b| field.hit(*a, at).total_cmp(&field.hit(*b, at)))
            .expect("a moment");
        assert!(field.hit(peak, at) > 0.6);
        let mut rig = rig();
        let rest = rig.frame(0, view()).pixels().to_vec();
        motion::set_frame_waves(Some((&field, peak)));
        let lit = rig.frame(16, view()).pixels().to_vec();
        motion::set_frame_waves(None);
        [rest, lit]
    }

    fn padded(content: impl Into<Element<'static, Msg>>) -> Element<'static, Msg> {
        container(content).padding(20).into()
    }

    type Kinds<const N: usize> = [(&'static str, fn() -> Element<'static, Msg>); N];

    #[test]
    fn a_control_without_a_frame_gets_no_outline() {
        let kinds: Kinds<4> = [
            ("sidebar row", || {
                padded(pressable(text("Repo đích"), ButtonKind::Row, Some(Msg::Go)).width(100))
            }),
            ("segment", || {
                padded(pressable(text("2025"), ButtonKind::Segment, Some(Msg::Go)).width(100))
            }),
            ("checkbox", || {
                let control = checkbox(true)
                    .label("Chỉ tô")
                    .style(theme::github_checkbox_style)
                    .on_toggle(Msg::Toggled);
                padded(acted(control, Border::default()))
            }),
            ("toggler", || {
                padded(acted(toggler(true).on_toggle(Msg::Toggled), Border::default()))
            }),
        ];
        for (name, view) in kinds {
            let [rest, lit] = at_rest_and_at_the_peak(view);
            assert_eq!(lit, rest, "{name}");
        }
    }

    #[test]
    fn a_framed_control_lights_its_own_rim_softly_in_the_crest_tint() {
        let kinds: Kinds<3> = [
            ("button", || {
                padded(pressable(space(), ButtonKind::Secondary, Some(Msg::Go)).width(100).height(30))
            }),
            ("pick list", || {
                let frame =
                    glass::pick_list_style(&Theme::Dark, pick_list::Status::Active).border;
                let list = pick_list(["một"], None::<&str>, Msg::Chose)
                    .width(100)
                    .style(glass::pick_list_style);
                padded(acted(list, frame))
            }),
            ("hold button", || {
                let state = HoldConfirmState::new(Duration::from_secs(1));
                let button = HoldConfirmButton::new(&state, "Giữ", "Đang giữ", Msg::Go, Msg::Stop);
                padded(hold_confirm_button(button, Length::Fixed(100.0)))
            }),
        ];
        let tint = WAVE_LINE_TINT.map(|c| c * 255.0);
        for (name, view) in kinds {
            let [rest, lit] = at_rest_and_at_the_peak(view);
            let mut lit_pixels = 0;
            for (before, after) in rest.chunks(4).zip(lit.chunks(4)) {
                if before == after {
                    continue;
                }
                lit_pixels += 1;
                // Each channel moves towards the tint, by no more than the rim's alpha.
                for channel in 0..3 {
                    let was = f32::from(before[channel]);
                    let moved = f32::from(after[channel]) - was;
                    let most = 0.45 * (tint[channel] - was);
                    assert!(
                        moved >= most.min(0.0) - 2.0 && moved <= most.max(0.0) + 2.0,
                        "{name}: channel {channel} {was} moved {moved}, at most {most}"
                    );
                }
            }
            assert!(lit_pixels > 100, "{name}: a rim all round, got {lit_pixels}");
        }
    }

    #[test]
    fn a_rim_lights_as_a_front_passes_and_only_on_the_gpu_renderer() {
        let view = || -> Element<'static, Msg> {
            container(pressable(space(), ButtonKind::Secondary, Some(Msg::Go)).width(100).height(30))
                .padding(20)
                .into()
        };
        let centre = Point::new(70.0, 35.0);
        let t0 = Instant::now();
        let mut field = WaveField::new();
        assert!(field.spawn(t0, Point::new(700.0, 35.0), 1.0, Size::new(800.0, 220.0)));
        let peak = (0..950)
            .map(|ms| t0 + Duration::from_millis(ms))
            .max_by(|a, b| field.hit(*a, centre).total_cmp(&field.hit(*b, centre)))
            .expect("a moment");
        let mut rig = rig();
        let rest = rig.frame(0, view());
        motion::set_frame_waves(Some((&field, peak)));
        let lit = rig.frame(16, view());
        motion::set_frame_waves(None);
        let over = rig.frame(32, view());
        assert!(lit.pixel(70, 20)[2] > rest.pixel(70, 20)[2] + 15, "{:?}", lit.pixel(70, 20));
        assert_eq!(lit.pixel(70, 35), rest.pixel(70, 35), "the face, where text stands, is untouched");
        assert_eq!(over.pixels(), rest.pixels());
        // The scope hands nothing on to tiny-skia: no glass, no light.
        let mut live = WaveField::new();
        assert!(live.spawn(Instant::now(), centre, 1.0, Size::new(800.0, 220.0)));
        std::thread::sleep(Duration::from_millis(120));
        let scoped = rig.frame(48, wave_scope(view(), &live));
        assert_eq!(scoped.pixels(), rest.pixels());
    }
}
