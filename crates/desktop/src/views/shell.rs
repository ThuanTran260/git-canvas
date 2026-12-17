//! Three-column window shell: sidebar (or icon rail) / center / inspector.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use crate::theme::space;

pub const SIDEBAR_W: f32 = 232.0;
pub const RAIL_W: f32 = 64.0;
pub const INSPECTOR_W: f32 = 320.0;
pub const INSPECTOR_MIN_W: f32 = 300.0;
pub const RAIL_BREAKPOINT: f32 = 1280.0;
/// The inspector narrows before the center gets thinner than this.
const CENTER_MIN_W: f32 = 700.0;

// Child slots. Only one of `SIDEBAR` and `RAIL` is live for a given width.
const SIDEBAR: usize = 0;
const RAIL: usize = 1;

/// Whether the sidebar collapses to the icon rail at this window width.
pub fn sidebar_is_rail(window_width: f32) -> bool {
    window_width < RAIL_BREAKPOINT
}

fn hidden_slot(window_width: f32) -> usize {
    if sidebar_is_rail(window_width) {
        SIDEBAR
    } else {
        RAIL
    }
}

fn inspector_width(window_width: f32, side_width: f32) -> f32 {
    let center =
        window_width - 2.0 * (space::WINDOW_PAD + space::COLUMN_GAP) - side_width - INSPECTOR_W;
    if center < CENTER_MIN_W {
        INSPECTOR_MIN_W
    } else {
        INSPECTOR_W
    }
}

/// Fills the window with three columns, choosing `rail` over `sidebar` from its own width.
pub fn three_column<'a, M: 'a>(
    sidebar: Element<'a, M>,
    rail: Element<'a, M>,
    center: Element<'a, M>,
    inspector: Element<'a, M>,
) -> Element<'a, M> {
    Element::new(ThreeColumn {
        children: [sidebar, rail, center, inspector],
    })
}

struct ThreeColumn<'a, M> {
    /// `[sidebar, rail, center, inspector]`; the layout node has one child per live slot.
    children: [Element<'a, M>; 4],
}

impl<M> Widget<M, Theme, Renderer> for ThreeColumn<'_, M> {
    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.max();
        let hidden = hidden_slot(size.width);
        let side_w = if sidebar_is_rail(size.width) {
            RAIL_W
        } else {
            SIDEBAR_W
        };
        let inspector_w = inspector_width(size.width, side_w);
        let center_w = (size.width
            - 2.0 * (space::WINDOW_PAD + space::COLUMN_GAP)
            - side_w
            - inspector_w)
            .max(0.0);
        let height = (size.height - 2.0 * space::WINDOW_PAD).max(0.0);

        let mut x = space::WINDOW_PAD;
        let nodes = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .enumerate()
            .filter(|(slot, _)| *slot != hidden)
            .zip([side_w, center_w, inspector_w])
            .map(|((_, (child, state)), width)| {
                let exact = Size::new(width, height);
                let node = child
                    .as_widget_mut()
                    .layout(state, renderer, &layout::Limits::new(exact, exact))
                    .move_to(Point::new(x, space::WINDOW_PAD));
                x += width + space::COLUMN_GAP;
                node
            })
            .collect();

        layout::Node::with_children(size, nodes)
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
        let hidden = hidden_slot(layout.bounds().width);
        self.children
            .iter()
            .zip(&tree.children)
            .enumerate()
            .filter(|(slot, _)| *slot != hidden)
            .zip(layout.children())
            .for_each(|((_, (child, state)), layout)| {
                child
                    .as_widget()
                    .draw(state, renderer, theme, style, layout, cursor, viewport);
            });
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let hidden = hidden_slot(layout.bounds().width);
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.children
                .iter_mut()
                .zip(&mut tree.children)
                .enumerate()
                .filter(|(slot, _)| *slot != hidden)
                .zip(layout.children())
                .for_each(|((_, (child, state)), layout)| {
                    child
                        .as_widget_mut()
                        .operate(state, layout, renderer, operation);
                });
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
        let hidden = hidden_slot(layout.bounds().width);
        self.children
            .iter_mut()
            .zip(&mut tree.children)
            .enumerate()
            .filter(|(slot, _)| *slot != hidden)
            .zip(layout.children())
            .for_each(|((_, (child, state)), layout)| {
                child.as_widget_mut().update(
                    state, event, layout, cursor, renderer, clipboard, shell, viewport,
                );
            });
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let hidden = hidden_slot(layout.bounds().width);
        self.children
            .iter()
            .zip(&tree.children)
            .enumerate()
            .filter(|(slot, _)| *slot != hidden)
            .zip(layout.children())
            .map(|((_, (child, state)), layout)| {
                child
                    .as_widget()
                    .mouse_interaction(state, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let hidden = hidden_slot(layout.bounds().width);
        let overlays: Vec<_> = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .enumerate()
            .filter(|(slot, _)| *slot != hidden)
            .zip(layout.children())
            .filter_map(|((_, (child, state)), layout)| {
                child
                    .as_widget_mut()
                    .overlay(state, layout, renderer, viewport, translation)
            })
            .collect();

        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::{button, space};

    use super::*;
    use crate::views::guide_zone::overlay_harness;

    fn filler<'a>(message: u8) -> Element<'a, u8> {
        button(space())
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press(message)
            .into()
    }

    fn columns<'a>() -> Element<'a, u8> {
        three_column(filler(0), filler(1), filler(2), filler(3))
    }

    fn layout_three_column(size: Size) -> layout::Node {
        overlay_harness::layout(columns(), size)
    }

    #[test]
    fn rail_below_1280() {
        assert!(sidebar_is_rail(1279.0));
        assert!(!sidebar_is_rail(1280.0));
    }

    #[test]
    fn columns_at_default_and_min_size() {
        // 1360 wide: sidebar 232, inspector 320, center = 1360 - 24 - 24 - 232 - 320
        let n = layout_three_column(Size::new(1360.0, 860.0));
        assert_eq!(n.children()[0].bounds().width, 232.0);
        assert_eq!(n.children()[2].bounds().width, 320.0);
        assert!(n.children()[1].bounds().width >= 700.0);
        // 1120 wide: rail 64, center still >= 700
        let m = layout_three_column(Size::new(1120.0, 720.0));
        assert_eq!(m.children()[0].bounds().width, 64.0);
        assert_eq!(m.children()[2].bounds().width, INSPECTOR_MIN_W);
        assert!(m.children()[1].bounds().width >= 700.0);
    }

    #[test]
    fn columns_keep_window_padding_and_gaps() {
        let n = layout_three_column(Size::new(1360.0, 860.0));
        let bounds: Vec<Rectangle> = n.children().iter().map(layout::Node::bounds).collect();
        assert_eq!(
            bounds,
            vec![
                Rectangle::new(Point::new(12.0, 12.0), Size::new(232.0, 836.0)),
                Rectangle::new(Point::new(256.0, 12.0), Size::new(760.0, 836.0)),
                Rectangle::new(Point::new(1028.0, 12.0), Size::new(320.0, 836.0)),
            ]
        );
    }

    #[test]
    fn only_the_visible_side_column_receives_events() {
        for (width, side) in [(1360.0, 0), (1120.0, 1)] {
            let hits = overlay_harness::click_each(
                columns(),
                Size::new(width, 720.0),
                [Point::new(30.0, 30.0), Point::new(width - 30.0, 30.0)],
            );
            assert_eq!(hits, vec![side, 3], "at width {width}");
        }
    }
}
