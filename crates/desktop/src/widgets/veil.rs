//! Fading a group of widgets "through glass". iced has no opacity for a group, so content that
//! fades is drawn in full and the shell then lays its own glass over it once more, at an
//! opacity (`glass_gpu::draw_veils`): texts, icons and controls go together.
//!
//! What fades says so while it is drawn, with [`faded`] or [`push`], and the shell takes the
//! veils of the frame once its children are drawn. A veil brings back the shell's glass and
//! nothing else, so what fades must lie straight on it: a card behind it would go too, and what
//! is drawn above the shell (drawer, modal, menus) cannot fade this way.

use std::cell::RefCell;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

use crate::motion;

/// Veils of one frame. What fades past them is shown at full.
pub const MAX_VEILS: usize = 24;

/// The shell's glass laid over a part of the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Veil {
    /// In window coordinates.
    pub bounds: Rectangle,
    /// `0.0..=1.0`; 1 hides what is under it.
    pub alpha: f32,
}

thread_local! {
    /// The veils of the frame being drawn, until the shell takes them.
    static VEILS: RefCell<Vec<Veil>> = const { RefCell::new(Vec::new()) };
}

/// For widgets that fade themselves: what is in `bounds` is seen at `opacity` in this frame.
/// The caller has resolved scroll and translation (`motion::window_point`) and cut `bounds` to
/// what is visible.
pub fn push(bounds: Rectangle, opacity: f32) {
    let seen = opacity < 1.0 && bounds.width > 0.0 && bounds.height > 0.0;
    VEILS.with_borrow_mut(|veils| {
        if seen && veils.len() < MAX_VEILS {
            veils.push(Veil { bounds, alpha: 1.0 - opacity.max(0.0) });
        }
    });
}

/// The veils pushed since the last take.
pub fn take() -> Vec<Veil> {
    VEILS.with(RefCell::take)
}

/// Content seen at `opacity` (`0.0..=1.0`). At 1 it adds nothing; at 0 it draws nothing.
/// Layout, state and input are the content's own at any opacity. The veil finds its place in
/// the window by `motion::with_scroll`, so a widget that draws what it holds shifted must say
/// so with it.
pub fn faded<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    opacity: f32,
) -> Element<'a, Message> {
    Element::new(Faded {
        content: content.into(),
        opacity,
    })
}

struct Faded<'a, Message> {
    content: Element<'a, Message>,
    opacity: f32,
}

impl<Message> Widget<Message, Theme, Renderer> for Faded<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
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
        self.content.as_widget_mut().layout(tree, renderer, limits)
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
        if self.opacity <= 0.0 {
            return;
        }
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
        // The software renderer has no shader to veil with.
        if matches!(renderer, Renderer::Primary(_)) {
            if let Some(visible) = layout.bounds().intersection(viewport) {
                let at = motion::window_point(visible.position());
                push(Rectangle::new(at, visible.size()), self.opacity);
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
            .operate(tree, layout, renderer, operation);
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
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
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
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::{button, column, container, scrollable, space};
    use iced::{Background, Color, Point};

    use super::*;
    use crate::widgets::test_rig::Rig;
    use crate::widgets::wave_link::scroll_tracked;

    #[derive(Debug, Clone, PartialEq)]
    struct Pressed;

    type View = Element<'static, Pressed>;

    /// A white block.
    fn block(width: u32, height: u32) -> View {
        container(space())
            .width(width)
            .height(height)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::WHITE)),
                ..container::Style::default()
            })
            .into()
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        Rectangle::new(Point::new(x, y), Size::new(width, height))
    }

    /// The veils `view` pushes as `rig` draws it.
    fn veils_of(rig: &mut Rig, ms: u64, view: View) -> Vec<Veil> {
        take();
        rig.frame(ms, view);
        take()
    }

    fn gpu_rig() -> Option<Rig> {
        let rig = Rig::on_gpu(200.0, 220.0);
        if rig.is_none() {
            eprintln!("SKIPPED: no wgpu adapter on this machine");
        }
        rig
    }

    #[test]
    fn past_24_veils_content_is_shown() {
        take();
        for i in 0..MAX_VEILS + 6 {
            push(rect(0.0, i as f32 * 10.0, 50.0, 8.0), 0.25);
        }
        let veils = take();
        assert_eq!(veils.len(), MAX_VEILS);
        for (i, veil) in veils.iter().enumerate() {
            assert_eq!(*veil, Veil { bounds: rect(0.0, i as f32 * 10.0, 50.0, 8.0), alpha: 0.75 });
        }
        assert!(take().is_empty(), "taken once");
    }

    #[test]
    fn at_full_opacity_no_veil_is_pushed() {
        take();
        push(rect(0.0, 0.0, 10.0, 10.0), 1.0);
        push(rect(0.0, 0.0, 0.0, 10.0), 0.5);
        assert_eq!(take(), []);

        let Some(mut rig) = gpu_rig() else { return };
        assert_eq!(veils_of(&mut rig, 0, faded(block(50, 40), 1.0)), []);
        // Nothing is drawn at 0, so there is nothing to veil either.
        assert_eq!(veils_of(&mut rig, 16, faded(block(50, 40), 0.0)), []);
        let half = Veil { bounds: rect(0.0, 0.0, 50.0, 40.0), alpha: 0.5 };
        assert_eq!(veils_of(&mut rig, 32, faded(block(50, 40), 0.5)), [half]);
    }

    /// A 150 x 200 scrollable at (10, 10) with a 100 x 60 fading block 300 px down.
    fn list() -> View {
        let list = column![
            space().height(300),
            faded(block(100, 60), 0.5),
            space().height(300),
        ];
        container(scroll_tracked(scrollable(list).height(200).width(150)))
            .padding(10)
            .into()
    }

    #[test]
    fn a_veil_in_a_scrollable_is_cut_to_the_viewport() {
        let Some(mut rig) = gpu_rig() else { return };
        assert_eq!(veils_of(&mut rig, 0, list()), [], "below the visible part");
        rig.point(50.0, 100.0);
        let wheel = |y: f32| {
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -y },
            })
        };
        // The block is laid out at y 310..370 and shows at 60..120.
        rig.send(list(), &[wheel(250.0)]);
        let whole = Veil { bounds: rect(10.0, 60.0, 100.0, 60.0), alpha: 0.5 };
        assert_eq!(veils_of(&mut rig, 16, list()), [whole]);
        // 75 px further its upper 25 px are above the scrollable, which begins at 10.
        rig.send(list(), &[wheel(75.0)]);
        let cut = Veil { bounds: rect(10.0, 10.0, 100.0, 35.0), alpha: 0.5 };
        assert_eq!(veils_of(&mut rig, 32, list()), [cut]);
    }

    #[test]
    fn software_shows_content_at_full_above_zero_and_nothing_at_zero() {
        let mut rig = Rig::new(200.0, 220.0);
        take();
        let plain = rig.frame(0, block(50, 40));
        for (ms, opacity) in [(16, 1.0), (32, 0.5), (48, 0.01)] {
            let shot = rig.frame(ms, faded(block(50, 40), opacity));
            assert_eq!(shot.pixels(), plain.pixels(), "at {opacity}");
        }
        let gone = rig.frame(64, faded(block(50, 40), 0.0));
        assert_eq!(gone.pixel(20, 20), plain.pixel(150, 150));
        assert!(take().is_empty(), "no veils without the shader");
    }

    #[test]
    fn clicks_reach_faded_content() {
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        for opacity in [0.0, 0.3, 1.0] {
            let view = |opacity| -> View {
                faded(button(space()).width(80).height(30).on_press(Pressed), opacity)
            };
            let mut rig = Rig::new(200.0, 220.0);
            rig.point(40.0, 15.0);
            // The press is held while the opacity changes: the button keeps its state.
            let (none, _) = rig.send(view(opacity), std::slice::from_ref(&press));
            assert_eq!(none, []);
            let (messages, _) = rig.send(view(1.0), std::slice::from_ref(&release));
            assert_eq!(messages, [Pressed], "at {opacity}");
        }
    }
}
