//! What the drawer and the modal need on their way in and out. Both widgets are
//! transparent to layout: they hand through the node of what they hold.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::{
    Background, Border, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector,
};

/// Distance the modal rises while it comes in, px.
const RISE_PX: f32 = 8.0;
/// Room around the card for its shadow while it unfolds, px.
const SHADOW_ROOM_PX: f32 = 40.0;

/// How a transparent wrapper treats what it holds.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    /// Passes everything through, or nothing at all: drawn, but out of reach.
    Inert(bool),
    /// Unfolds a card from its middle as `progress` goes to 1; `veil` covers its content.
    Reveal {
        progress: f32,
        veil: Color,
        radius: f32,
    },
}

struct Wrap<'a, Message> {
    content: Element<'a, Message>,
    mode: Mode,
}

/// While `inert`, `content` is still drawn but takes no input, and what is under it does.
pub fn inert<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    inert: bool,
) -> Element<'a, Message> {
    Element::new(Wrap {
        content: content.into(),
        mode: Mode::Inert(inert),
    })
}

/// A card that unfolds from its middle and rises into place while its content fades in from
/// `veil`, the card's own colour. At `progress` 1 it is the card itself.
pub fn reveal<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    progress: f32,
    veil: Color,
    radius: f32,
) -> Element<'a, Message> {
    Element::new(Wrap {
        content: content.into(),
        mode: Mode::Reveal {
            progress: progress.clamp(0.0, 1.0),
            veil,
            radius,
        },
    })
}

impl<Message> Wrap<'_, Message> {
    fn is_inert(&self) -> bool {
        self.mode == Mode::Inert(true)
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Wrap<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Wrap<'static, ()>>()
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
            Mode::Inert(true) => content(renderer, mouse::Cursor::Unavailable),
            Mode::Reveal {
                progress,
                veil,
                radius,
            } if progress < 1.0 => {
                let card = layout.bounds();
                let height = (card.height + 2.0 * SHADOW_ROOM_PX) * progress;
                let clip = Rectangle {
                    x: card.x - SHADOW_ROOM_PX,
                    y: card.center_y() - height / 2.0,
                    width: card.width + 2.0 * SHADOW_ROOM_PX,
                    height,
                };
                let rise = Vector::new(0.0, (1.0 - progress) * RISE_PX);
                renderer.with_layer(clip, |renderer| {
                    renderer.with_translation(rise, |renderer| {
                        content(renderer, cursor);
                        // A layer above the content: its text would otherwise show through.
                        // A nested layer is not cut by its parent, so the veil cuts itself.
                        let Some(covered) = card.intersection(&(clip - rise)) else {
                            return;
                        };
                        renderer.with_layer(covered, |renderer| {
                            renderer.fill_quad(
                                renderer::Quad {
                                    bounds: card,
                                    border: Border {
                                        radius: radius.into(),
                                        ..Border::default()
                                    },
                                    ..renderer::Quad::default()
                                },
                                Background::Color(veil.scale_alpha(1.0 - progress)),
                            );
                        });
                    });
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
    use super::*;
    use crate::widgets::test_rig::{distance, Rig};
    use iced::widget::{container, space};

    /// A 100 x 200 card in the middle of a 200 x 300 window, half revealed.
    fn half_revealed<'a>() -> Element<'a, ()> {
        let card = container(space::Space::new())
            .width(100)
            .height(200)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::WHITE)),
                ..container::Style::default()
            });
        container(reveal(card, 0.5, Color::from_rgb(1.0, 0.0, 0.0), 0.0))
            .center(Length::Fill)
            .into()
    }

    #[test]
    fn nothing_of_a_half_revealed_card_shows_outside_the_unfolded_part() {
        let shot = Rig::new(200.0, 300.0).frame(0, half_revealed());
        let backdrop = shot.pixel(5, 5);
        // Unfolded: y 80..220 of the card's 50..250.
        assert!(distance(shot.pixel(100, 150), backdrop) > 100, "the middle is drawn");
        for y in [60, 70, 230, 245] {
            assert_eq!(shot.pixel(100, y), backdrop, "y = {y}");
        }
    }
}
