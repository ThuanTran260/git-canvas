pub mod autofill_modal;
pub mod boot;
pub mod glass_gpu;
pub mod glass_scene;
pub mod guide_zone;
pub mod hero;
pub mod inspector;
pub mod loading;
pub mod paint_toolbar;
pub mod shell;
pub mod shell_stage;
pub mod sidebar;
pub mod steps;
pub mod target_repo_card;
pub mod update_card;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

/// A two-group horizontal row (`left` and `right`) that stays on one row with
/// `right` right-aligned when `left.width + spacing + right.width <= max_width`,
/// and wraps `right` onto a second row below `left` when narrower.
pub fn split_wrap_row<'a, Message: 'a>(
    left: impl Into<Element<'a, Message>>,
    right: impl Into<Element<'a, Message>>,
    spacing: f32,
    vertical_spacing: f32,
) -> Element<'a, Message> {
    Element::new(SplitWrapRow {
        left: left.into(),
        right: right.into(),
        spacing,
        vertical_spacing,
    })
}

struct SplitWrapRow<'a, Message> {
    left: Element<'a, Message>,
    right: Element<'a, Message>,
    spacing: f32,
    vertical_spacing: f32,
}

impl<Message> Widget<Message, Theme, Renderer> for SplitWrapRow<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.left), Tree::new(&self.right)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.left, &self.right]);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn size_hint(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let child_limits = limits.loose();
        let (left_tree, right_tree) = tree.children.split_at_mut(1);
        let left_node = self
            .left
            .as_widget_mut()
            .layout(&mut left_tree[0], renderer, &child_limits);
        let right_node = self
            .right
            .as_widget_mut()
            .layout(&mut right_tree[0], renderer, &child_limits);

        let left_size = left_node.size();
        let right_size = right_node.size();
        let max_w = limits.max().width;
        let row_w = left_size.width + self.spacing + right_size.width;
        let row_h = left_size.height.max(right_size.height);
        let left_y = ((row_h - left_size.height) * 0.5).max(0.0);
        let right_y = ((row_h - right_size.height) * 0.5).max(0.0);

        // On one row the right group hugs the far edge; with no edge it simply follows.
        let (size, right_at) = if !max_w.is_finite() {
            (
                Size::new(row_w, row_h),
                Point::new(left_size.width + self.spacing, right_y),
            )
        } else if row_w <= max_w + 0.01 {
            (
                Size::new(max_w, row_h),
                Point::new((max_w - right_size.width).max(0.0), right_y),
            )
        } else {
            let second_row = left_size.height + self.vertical_spacing;
            return layout::Node::with_children(
                limits.resolve(
                    Length::Fill,
                    Length::Shrink,
                    Size::new(max_w, second_row + right_size.height),
                ),
                vec![
                    left_node.move_to(Point::ORIGIN),
                    right_node.move_to(Point::new(0.0, second_row)),
                ],
            );
        };

        layout::Node::with_children(
            limits.resolve(Length::Fill, Length::Shrink, size),
            vec![
                left_node.move_to(Point::new(0.0, left_y)),
                right_node.move_to(right_at),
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
        for ((child, state), layout) in [&self.left, &self.right]
            .into_iter()
            .zip(&tree.children)
            .zip(layout.children())
        {
            child
                .as_widget()
                .draw(state, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((child, state), layout) in [&mut self.left, &mut self.right]
            .into_iter()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child
                .as_widget_mut()
                .operate(state, layout, renderer, operation);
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
        for ((child, state), layout) in [&mut self.left, &mut self.right]
            .into_iter()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                state, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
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
        [&self.left, &self.right]
            .into_iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, state), layout)| {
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
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let overlays: Vec<_> = [&mut self.left, &mut self.right]
            .into_iter()
            .zip(&mut tree.children)
            .zip(layout.children())
            .filter_map(|((child, state), layout)| {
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
    use super::*;
    use crate::views::guide_zone::overlay_harness;
    use iced::widget::{button, space, text};

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Left,
        Right,
    }

    #[test]
    fn split_wrap_row_right_aligns_on_one_row_and_wraps_when_narrow() {
        let make = || {
            split_wrap_row(
                button(text("L")).width(120).height(30).on_press(Msg::Left),
                button(text("R")).width(80).height(20).on_press(Msg::Right),
                12.0,
                8.0,
            )
        };

        // Wide: single row of height 30, right-aligned at x = 320, centered vertically at y = 5
        let wide = overlay_harness::layout(make(), Size::new(400.0, 200.0));
        assert_eq!(wide.bounds().width, 400.0);
        assert_eq!(wide.bounds().height, 30.0);
        let left_b = wide.children()[0].bounds();
        let right_b = wide.children()[1].bounds();
        assert_eq!(left_b, Rectangle::new(Point::new(0.0, 0.0), Size::new(120.0, 30.0)));
        assert_eq!(right_b, Rectangle::new(Point::new(320.0, 5.0), Size::new(80.0, 20.0)));

        // Narrow: 120 + 12 + 80 = 212 > 180 -> wraps onto two rows (30 + 8 + 20 = 58)
        let narrow = overlay_harness::layout(make(), Size::new(180.0, 200.0));
        assert_eq!(narrow.bounds().width, 180.0);
        assert_eq!(narrow.bounds().height, 58.0);
        let n_left = narrow.children()[0].bounds();
        let n_right = narrow.children()[1].bounds();
        assert_eq!(n_left, Rectangle::new(Point::new(0.0, 0.0), Size::new(120.0, 30.0)));
        assert_eq!(n_right, Rectangle::new(Point::new(0.0, 38.0), Size::new(80.0, 20.0)));

        // Click routing works in both rows
        let hits = overlay_harness::click_each(
            make(),
            Size::new(180.0, 200.0),
            [Point::new(10.0, 10.0), Point::new(10.0, 45.0)],
        );
        assert_eq!(hits, vec![Msg::Left, Msg::Right]);

        // Keep space import used if needed
        let _s = space();
    }
}
