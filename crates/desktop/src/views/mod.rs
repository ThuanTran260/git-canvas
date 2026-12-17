pub mod autofill_modal;
pub mod backdrop;
pub mod guide_zone;
pub mod hero;
pub mod loading;
pub mod paint_toolbar;
pub mod shell;
pub mod sidebar;
pub mod steps;
pub mod target_repo_card;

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
        divider: None,
        right: right.into(),
        spacing,
        vertical_spacing,
    })
}

/// Like [`split_wrap_row`], with an optional `divider` rendered immediately left
/// of `right` when both groups fit on one row, and omitted when wrapped onto two rows.
pub fn split_wrap_row_with_divider<'a, Message: 'a>(
    left: impl Into<Element<'a, Message>>,
    divider: Option<Element<'a, Message>>,
    right: impl Into<Element<'a, Message>>,
    spacing: f32,
    vertical_spacing: f32,
) -> Element<'a, Message> {
    Element::new(SplitWrapRow {
        left: left.into(),
        divider,
        right: right.into(),
        spacing,
        vertical_spacing,
    })
}

struct SplitWrapRow<'a, Message> {
    left: Element<'a, Message>,
    divider: Option<Element<'a, Message>>,
    right: Element<'a, Message>,
    spacing: f32,
    vertical_spacing: f32,
}

impl<Message> Widget<Message, Theme, Renderer> for SplitWrapRow<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.left), Tree::new(&self.right)];
        if let Some(divider) = &self.divider {
            children.push(Tree::new(divider));
        }
        children
    }

    fn diff(&self, tree: &mut Tree) {
        if let Some(divider) = &self.divider {
            tree.diff_children(&[&self.left, &self.right, divider]);
        } else {
            tree.diff_children(&[&self.left, &self.right]);
        }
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
        let (left_tree, rest) = tree.children.split_at_mut(1);
        let (right_tree, div_tree) = rest.split_at_mut(1);
        let left_node = self
            .left
            .as_widget_mut()
            .layout(&mut left_tree[0], renderer, &child_limits);
        let right_node = self
            .right
            .as_widget_mut()
            .layout(&mut right_tree[0], renderer, &child_limits);
        let div_node = self.divider.as_mut().map(|divider| {
            divider
                .as_widget_mut()
                .layout(&mut div_tree[0], renderer, &child_limits)
        });

        let left_size = left_node.size();
        let right_size = right_node.size();
        let div_size = div_node.as_ref().map_or(Size::ZERO, layout::Node::size);
        let div_needed = if div_node.is_some() {
            self.spacing + div_size.width
        } else {
            0.0
        };
        let max_w = limits.max().width;

        if !max_w.is_finite() {
            let row_w = left_size.width + self.spacing + div_needed + right_size.width;
            let row_h = left_size
                .height
                .max(right_size.height)
                .max(div_size.height);
            let left_y = ((row_h - left_size.height) * 0.5).max(0.0);
            let right_y = ((row_h - right_size.height) * 0.5).max(0.0);
            let div_x = left_size.width + self.spacing;
            let right_x = div_x + div_needed;
            let size = limits.resolve(Length::Fill, Length::Shrink, Size::new(row_w, row_h));
            let mut nodes = vec![
                left_node.move_to(Point::new(0.0, left_y)),
                right_node.move_to(Point::new(right_x, right_y)),
            ];
            if let Some(div_node) = div_node {
                let div_y = ((row_h - div_size.height) * 0.5).max(0.0);
                nodes.push(div_node.move_to(Point::new(div_x, div_y)));
            }
            return layout::Node::with_children(size, nodes);
        }

        if left_size.width + self.spacing + div_needed + right_size.width <= max_w + 0.01 {
            let row_h = left_size
                .height
                .max(right_size.height)
                .max(div_size.height);
            let left_y = ((row_h - left_size.height) * 0.5).max(0.0);
            let right_y = ((row_h - right_size.height) * 0.5).max(0.0);
            let right_x = (max_w - right_size.width).max(0.0);
            let size = limits.resolve(Length::Fill, Length::Shrink, Size::new(max_w, row_h));
            let mut nodes = vec![
                left_node.move_to(Point::new(0.0, left_y)),
                right_node.move_to(Point::new(right_x, right_y)),
            ];
            if let Some(div_node) = div_node {
                let div_x = (right_x - self.spacing - div_size.width).max(0.0);
                let div_y = ((row_h - div_size.height) * 0.5).max(0.0);
                nodes.push(div_node.move_to(Point::new(div_x, div_y)));
            }
            layout::Node::with_children(size, nodes)
        } else {
            let total_h = left_size.height + self.vertical_spacing + right_size.height;
            let right_y = left_size.height + self.vertical_spacing;
            let size = limits.resolve(Length::Fill, Length::Shrink, Size::new(max_w, total_h));
            let mut nodes = vec![
                left_node.move_to(Point::ORIGIN),
                right_node.move_to(Point::new(0.0, right_y)),
            ];
            if div_node.is_some() {
                // Hidden while wrapped onto two rows so no orphan divider appears on row 2.
                nodes.push(layout::Node::new(Size::ZERO));
            }
            layout::Node::with_children(size, nodes)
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
        let mut children_layouts = layout.children();
        if let Some(left_layout) = children_layouts.next() {
            self.left.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                left_layout,
                cursor,
                viewport,
            );
        }
        if let Some(right_layout) = children_layouts.next() {
            self.right.as_widget().draw(
                &tree.children[1],
                renderer,
                theme,
                style,
                right_layout,
                cursor,
                viewport,
            );
        }
        if let (Some(divider), Some(div_layout)) = (&self.divider, children_layouts.next()) {
            if div_layout.bounds().width > 0.0 && div_layout.bounds().height > 0.0 {
                divider.as_widget().draw(
                    &tree.children[2],
                    renderer,
                    theme,
                    style,
                    div_layout,
                    cursor,
                    viewport,
                );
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
        let mut children_layouts = layout.children();
        if let Some(left_layout) = children_layouts.next() {
            self.left
                .as_widget_mut()
                .operate(&mut tree.children[0], left_layout, renderer, operation);
        }
        if let Some(right_layout) = children_layouts.next() {
            self.right
                .as_widget_mut()
                .operate(&mut tree.children[1], right_layout, renderer, operation);
        }
        if let (Some(divider), Some(div_layout)) = (self.divider.as_mut(), children_layouts.next())
        {
            if div_layout.bounds().width > 0.0 && div_layout.bounds().height > 0.0 {
                divider.as_widget_mut().operate(
                    &mut tree.children[2],
                    div_layout,
                    renderer,
                    operation,
                );
            }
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
        let mut children_layouts = layout.children();
        if let Some(left_layout) = children_layouts.next() {
            self.left.as_widget_mut().update(
                &mut tree.children[0],
                event,
                left_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        if let Some(right_layout) = children_layouts.next() {
            self.right.as_widget_mut().update(
                &mut tree.children[1],
                event,
                right_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        if let (Some(divider), Some(div_layout)) = (self.divider.as_mut(), children_layouts.next())
        {
            if div_layout.bounds().width > 0.0 && div_layout.bounds().height > 0.0 {
                divider.as_widget_mut().update(
                    &mut tree.children[2],
                    event,
                    div_layout,
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    viewport,
                );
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
        let mut children_layouts = layout.children();
        let left_int = children_layouts
            .next()
            .map_or(mouse::Interaction::None, |l| {
                self.left
                    .as_widget()
                    .mouse_interaction(&tree.children[0], l, cursor, viewport, renderer)
            });
        let right_int = children_layouts
            .next()
            .map_or(mouse::Interaction::None, |l| {
                self.right
                    .as_widget()
                    .mouse_interaction(&tree.children[1], l, cursor, viewport, renderer)
            });
        let div_int = match (&self.divider, children_layouts.next()) {
            (Some(divider), Some(l)) if l.bounds().width > 0.0 && l.bounds().height > 0.0 => divider
                .as_widget()
                .mouse_interaction(&tree.children[2], l, cursor, viewport, renderer),
            _ => mouse::Interaction::None,
        };
        left_int.max(right_int).max(div_int)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let mut overlays = Vec::new();
        let mut children_layouts = layout.children();
        let (left_tree, rest) = tree.children.split_at_mut(1);
        let (right_tree, div_tree) = rest.split_at_mut(1);
        if let Some(left_layout) = children_layouts.next() {
            if let Some(ov) = self.left.as_widget_mut().overlay(
                &mut left_tree[0],
                left_layout,
                renderer,
                viewport,
                translation,
            ) {
                overlays.push(ov);
            }
        }
        if let Some(right_layout) = children_layouts.next() {
            if let Some(ov) = self.right.as_widget_mut().overlay(
                &mut right_tree[0],
                right_layout,
                renderer,
                viewport,
                translation,
            ) {
                overlays.push(ov);
            }
        }
        if let (Some(divider), Some(div_layout)) = (self.divider.as_mut(), children_layouts.next())
        {
            if div_layout.bounds().width > 0.0 && div_layout.bounds().height > 0.0 {
                if let Some(ov) = divider.as_widget_mut().overlay(
                    &mut div_tree[0],
                    div_layout,
                    renderer,
                    viewport,
                    translation,
                ) {
                    overlays.push(ov);
                }
            }
        }

        if overlays.is_empty() {
            None
        } else {
            Some(overlay::Group::with_children(overlays).overlay())
        }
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

    #[test]
    fn split_wrap_row_with_divider_shows_divider_on_one_row_and_hides_when_wrapped() {
        let make = || {
            split_wrap_row_with_divider(
                button(text("L")).width(120).height(30).on_press(Msg::Left),
                Some(space().width(1).height(20).into()),
                button(text("R")).width(80).height(20).on_press(Msg::Right),
                10.0,
                8.0,
            )
        };

        let wide = overlay_harness::layout(make(), Size::new(400.0, 200.0));
        assert_eq!(wide.bounds().height, 30.0);
        // [left, right, divider]
        let div_wide = wide.children()[2].bounds();
        assert_eq!(div_wide.width, 1.0);
        assert_eq!(div_wide.x, 400.0 - 80.0 - 10.0 - 1.0);

        // 120 + 10 + (10 + 1) + 80 = 221 > 210 -> wraps and hides divider
        let narrow = overlay_harness::layout(make(), Size::new(210.0, 200.0));
        assert_eq!(narrow.bounds().height, 58.0);
        assert_eq!(narrow.children()[2].bounds().size(), Size::ZERO);
    }
}
