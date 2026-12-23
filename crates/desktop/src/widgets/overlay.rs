//! What the drawer and the modal need on their way in and out. Both widgets are
//! transparent to layout: they hand through the node of what they hold.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::widget::container;
use iced::{touch, Border, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

/// Share of its size the modal's panel starts from on its way in.
const GROW_FROM: f32 = 0.94;
/// The progress at which the panel is opaque and its content starts to show.
const OPAQUE_AT: f32 = 0.4;
/// A layer on its way out keeps new presses and wheel turns from what is under it while at
/// least this much of its way is left; after that it is nearly invisible and lets them through.
pub const SWALLOWS_FROM: f32 = 0.1;

/// How a transparent wrapper treats what it holds.
#[derive(Debug, Clone, Copy)]
enum Mode {
    /// Passes everything through, or (`inert`) is drawn but out of reach. An inert layer that
    /// `swallows` keeps every new click to itself; one that does not lets it reach what is under.
    Inert { inert: bool, swallows: bool },
    /// A panel that grows and fades in as `progress` goes to 1, its content veiled.
    Reveal {
        progress: f32,
        card: fn(&Theme) -> container::Style,
    },
}

struct Wrap<'a, Message> {
    content: Element<'a, Message>,
    mode: Mode,
}

/// The presses an inert layer swallowed, so that it swallows their releases and no others:
/// what was pressed under it before it turned inert still hears its release.
#[derive(Debug, Default)]
struct Swallowed {
    buttons: Vec<mouse::Button>,
    fingers: Vec<touch::Finger>,
}

impl Swallowed {
    /// True if `event` must not reach what is under a layer that is `inert` and has the
    /// pointer `over` it.
    fn takes(&mut self, event: &Event, over: bool, inert: bool) -> bool {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                press(&mut self.buttons, *button, inert && over)
            }
            Event::Mouse(mouse::Event::ButtonReleased(button)) => {
                release(&mut self.buttons, *button) && inert
            }
            Event::Mouse(mouse::Event::WheelScrolled { .. }) => inert && over,
            Event::Touch(touch::Event::FingerPressed { id, .. }) => {
                press(&mut self.fingers, *id, inert && over)
            }
            Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) => release(&mut self.fingers, *id) && inert,
            _ => false,
        }
    }
}

/// Holds `key` if it is `taken`; a new press replaces whatever was known of the last one.
fn press<K: PartialEq + Copy>(held: &mut Vec<K>, key: K, taken: bool) -> bool {
    release(held, key);
    if taken {
        held.push(key);
    }
    taken
}

/// Lets `key` go; true if it was held.
fn release<K: PartialEq + Copy>(held: &mut Vec<K>, key: K) -> bool {
    let before = held.len();
    held.retain(|other| *other != key);
    held.len() < before
}

/// While `inert`, `content` is still drawn but takes no input, shows no hover and publishes
/// nothing. While it also `swallows`, the layer takes every mouse press, touch press and wheel
/// turn over it, so that nothing under it is hit through it; otherwise those act below as if
/// the layer were not there. The releases of presses it took are eaten either way. The keyboard
/// passes by, as do the releases of presses made before it turned inert.
pub fn inert<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    inert: bool,
    swallows: bool,
) -> Element<'a, Message> {
    Element::new(Wrap {
        content: content.into(),
        mode: Mode::Inert { inert, swallows },
    })
}

/// A panel of the look `card` around `content`, on its way in: the panel's own surface,
/// rounded at all times, fades in while it grows to its size around its centre; the content
/// is drawn at its final place, never cut, under a veil of the panel's colour that fades once
/// the surface is opaque. At `progress` 1 it is the card itself; backwards it is the way out.
pub fn reveal<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    progress: f32,
    card: fn(&Theme) -> container::Style,
) -> Element<'a, Message> {
    Element::new(Wrap {
        content: content.into(),
        mode: Mode::Reveal {
            progress: progress.clamp(0.0, 1.0),
            card,
        },
    })
}

/// `bounds` scaled by `scale` about its centre.
fn scaled(bounds: Rectangle, scale: f32) -> Rectangle {
    let (width, height) = (bounds.width * scale, bounds.height * scale);
    Rectangle {
        x: bounds.center_x() - width / 2.0,
        y: bounds.center_y() - height / 2.0,
        width,
        height,
    }
}

impl<Message> Wrap<'_, Message> {
    fn is_inert(&self) -> bool {
        matches!(self.mode, Mode::Inert { inert: true, .. })
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Wrap<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Wrap<'static, ()>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Swallowed::default())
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
        let content = |renderer: &mut Renderer, cursor| {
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
        match self.mode {
            Mode::Inert { inert: true, .. } => content(renderer, mouse::Cursor::Unavailable),
            Mode::Reveal { progress, card } => {
                let style = card(theme);
                let bounds = layout.bounds();
                // The panel's surface: its look, faded and scaled about its centre.
                let opacity = (progress / OPAQUE_AT).min(1.0);
                let surface = scaled(bounds, GROW_FROM + (1.0 - GROW_FROM) * progress);
                let mut grown = style;
                grown.background = style.background.map(|fill| fill.scale_alpha(opacity));
                grown.border.color = style.border.color.scale_alpha(opacity);
                grown.shadow.color = style.shadow.color.scale_alpha(opacity);
                grown.snap = style.snap && progress >= 1.0;
                container::draw_background(renderer, &grown, surface);
                if progress < OPAQUE_AT {
                    return;
                }
                content(renderer, cursor);
                let veil = 1.0 - (progress - OPAQUE_AT) / (1.0 - OPAQUE_AT);
                // Inside the rim, which is the surface's and not the content's.
                let inner = bounds.shrink(style.border.width);
                let Some(covered) = surface.intersection(&inner).filter(|_| veil > 0.0) else {
                    return;
                };
                let Some(fill) = style.background else {
                    return;
                };
                // A layer above the content: its text would otherwise show through.
                renderer.with_layer(covered, |renderer| {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: covered,
                            border: Border {
                                radius: style.border.radius,
                                ..Border::default()
                            },
                            ..renderer::Quad::default()
                        },
                        fill.scale_alpha(veil),
                    );
                });
            }
            _ => content(renderer, cursor),
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if !self.is_inert() {
            self.content
                .as_widget_mut()
                .operate(&mut tree.children[0], layout, renderer, operation);
        }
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
        if let Mode::Inert { swallows, .. } = self.mode {
            let over = swallows && cursor.is_over(layout.bounds());
            let swallowed = tree.state.downcast_mut::<Swallowed>();
            if swallowed.takes(event, over, self.is_inert()) {
                shell.capture_event();
                return;
            }
        }
        // Out of reach: only the window's own events get in, so that fades can end.
        let cursor = if self.is_inert() {
            if !matches!(event, Event::Window(_)) {
                return;
            }
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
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
        if self.is_inert() {
            return mouse::Interaction::default();
        }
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
        if self.is_inert() {
            return None;
        }
        self.content.as_widget_mut().overlay(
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
    use iced::widget::{container, mouse_area, space, Stack};
    use iced::{touch, Background, Border, Color, Point};

    use super::*;
    use crate::widgets::test_rig::{distance, Rig, Shot};

    /// A red panel with round corners.
    fn card_style(_theme: &Theme) -> container::Style {
        container::Style {
            background: Some(Background::Color(Color::from_rgb(1.0, 0.0, 0.0))),
            border: Border {
                radius: 24.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        }
    }

    /// 200 x 400 with a white block 24 px inside its edges.
    fn body<'a>() -> container::Container<'a, ()> {
        let block = container(space::Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::WHITE)),
                ..container::Style::default()
            });
        container(block).padding(24).width(200).height(400)
    }

    /// The panel in the middle of a 300 x 500 window: x 50..250, y 50..450.
    fn shot(progress: f32) -> Shot {
        let view = container(reveal(body(), progress, card_style)).center(Length::Fill);
        Rig::new(300.0, 500.0).frame(0, Element::<()>::from(view))
    }

    #[test]
    fn a_half_open_card_is_a_whole_rounded_panel_with_its_content_in_place() {
        let half = shot(0.5);
        let backdrop = half.pixel(5, 5);
        // At 0.97 of its size: x 53..247, y 56..444.
        let panel = half.pixel(150, 62);
        assert!(distance(panel, backdrop) > 100, "the surface is there: {panel:?}");
        for (x, y) in [(150, 52), (51, 250), (249, 250), (150, 447)] {
            assert_eq!(half.pixel(x, y), backdrop, "outside the grown surface at {x},{y}");
        }
        for (x, y) in [(55, 58), (244, 58), (55, 441), (244, 441)] {
            assert_eq!(half.pixel(x, y), backdrop, "the corner at {x},{y} is round");
        }
        // The block (x 74..226, y 74..426) is where it ends up, all of it, under a veil.
        let block = half.pixel(150, 250);
        assert!(distance(block, panel) > 20, "the content shows through: {block:?}");
        assert!(distance(block, [255, 255, 255]) > 100, "but veiled: {block:?}");
        for (x, y) in [(76, 76), (223, 76), (76, 423), (223, 423)] {
            assert_eq!(half.pixel(x, y), block, "not cut at {x},{y}");
        }
    }

    #[test]
    fn the_surface_fades_in_growing_from_094_before_the_content_shows() {
        let early = shot(0.2);
        let backdrop = early.pixel(5, 5);
        let surface = early.pixel(150, 250);
        let red = distance(surface, backdrop);
        assert!(red > 40 && distance(surface, [255, 0, 0]) > 60, "half faded in: {surface:?}");
        assert_eq!(surface, early.pixel(150, 68), "no content yet");
        // At 0.952 of its size: y 59.6..440.4.
        assert_eq!(early.pixel(150, 57), backdrop);
        assert!(distance(early.pixel(150, 62), backdrop) > 40);
    }

    #[test]
    fn fully_open_it_is_the_card_itself() {
        let plain = container(body().style(card_style)).center(Length::Fill);
        let plain = Rig::new(300.0, 500.0).frame(0, Element::<()>::from(plain));
        assert_eq!(shot(1.0).pixels(), plain.pixels());
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Under {
        Press,
        Release,
        Wheel,
    }

    /// A full-window inert wrapper over a layer that reports what reaches it.
    fn over_under<'a>(closing: bool) -> Element<'a, Under> {
        let under = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(Under::Press)
            .on_release(Under::Release)
            .on_right_press(Under::Press)
            .on_right_release(Under::Release)
            .on_scroll(|_| Under::Wheel);
        let layer = space::Space::new().width(Length::Fill).height(Length::Fill);
        Stack::new().push(under).push(inert(layer, closing, true)).into()
    }

    fn mouse_rig() -> Rig {
        let mut rig = Rig::new(100.0, 100.0);
        rig.point(50.0, 50.0);
        rig
    }

    fn down(button: mouse::Button) -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(button))
    }

    fn up(button: mouse::Button) -> Event {
        Event::Mouse(mouse::Event::ButtonReleased(button))
    }

    fn finger(event: fn(touch::Finger, Point) -> touch::Event) -> Event {
        Event::Touch(event(touch::Finger(7), Point::new(50.0, 50.0)))
    }

    #[test]
    fn a_closing_layer_swallows_presses_their_releases_touches_and_the_wheel() {
        let mut rig = mouse_rig();
        let delta = mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 };
        let events = [
            down(mouse::Button::Left),
            up(mouse::Button::Left),
            down(mouse::Button::Right),
            up(mouse::Button::Right),
            Event::Mouse(mouse::Event::WheelScrolled { delta }),
            finger(|id, position| touch::Event::FingerPressed { id, position }),
            finger(|id, position| touch::Event::FingerLifted { id, position }),
        ];
        let (messages, _) = rig.send(over_under(true), &events);
        assert_eq!(messages, vec![]);
    }

    #[test]
    fn a_release_of_a_press_from_before_the_closing_gets_through() {
        let mut rig = mouse_rig();
        let (pressed, _) = rig.send(over_under(false), &[down(mouse::Button::Left)]);
        assert_eq!(pressed, vec![Under::Press]);
        let (released, _) = rig.send(over_under(true), &[up(mouse::Button::Left)]);
        assert_eq!(released, vec![Under::Release]);
    }
}
