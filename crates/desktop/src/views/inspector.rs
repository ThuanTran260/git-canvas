//! Right-hand inspector: the step's title and help, its controls in a scrolling body and
//! the action row pinned to the bottom.

use iced::widget::{column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Length, Padding};

use crate::glass;
use crate::theme::{role, space as layout, type_scale};

/// Width of the action row's primary slot, the same in every state so the pointer
/// never has to move between one step of the flow and the next.
pub const PRIMARY_W: f32 = 196.0;
/// Height of both action row slots.
pub const ACTION_H: f32 = 32.0;
/// Side padding and slot gap stay this tight so that, beside the fixed primary, the
/// secondary slot of a 300 px inspector still fits "Đang xóa…".
const ACTION_PAD_X: f32 = 4.0;
const ACTION_SPACING: f32 = 4.0;
const ACTION_PAD_Y: f32 = 10.0;
/// Height of the pinned area: the row and its padding.
pub const ACTION_AREA_H: f32 = ACTION_H + 2.0 * ACTION_PAD_Y;
/// Room a panel's scrollbar takes from the panel's right padding.
const SCROLL_GUTTER: f32 = 12.0;

/// The row pinned under the inspector: `secondary` on the left, `primary` on the right.
pub fn action_row<'a, M: Clone + 'a>(
    secondary: Option<Element<'a, M>>,
    primary: Element<'a, M>,
) -> Element<'a, M> {
    let secondary = secondary.unwrap_or_else(|| space().into());
    row![
        container(secondary).width(Length::Fill),
        container(primary).width(Length::Fixed(PRIMARY_W)),
    ]
    .spacing(ACTION_SPACING)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// A panel's content scrolling inside its padding, with the bar in the right margin.
///
/// `id` names the scrollable so its offset can be reset from outside.
pub fn scrolling_body<'a, M: 'a>(
    content: Element<'a, M>,
    top: f32,
    bottom: f32,
    id: Option<&'static str>,
) -> iced::widget::Container<'a, M> {
    let mut scroll = scrollable(
        container(content)
            .padding(Padding {
                right: SCROLL_GUTTER,
                ..Padding::ZERO
            })
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .style(glass::scrollable_style);
    if let Some(id) = id {
        scroll = scroll.id(id);
    }
    let viewport = container(scroll)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true);

    container(viewport)
        .padding(Padding {
            top,
            right: layout::PANEL_PAD - SCROLL_GUTTER,
            bottom,
            left: layout::PANEL_PAD,
        })
        .width(Length::Fill)
        .height(Length::Fill)
}

/// The inspector panel's content: `body` scrolls, `actions` does not.
pub fn inspector<'a, M: 'a>(
    title: &str,
    help: &str,
    body: Element<'a, M>,
    actions: Element<'a, M>,
) -> Element<'a, M> {
    let header = column![
        text(title.to_string())
            .font(type_scale::HEADLINE.font)
            .size(type_scale::HEADLINE.size)
            .color(role::LABEL),
        text(help.to_string())
            .font(type_scale::CAPTION.font)
            .size(type_scale::CAPTION.size)
            .color(role::SECONDARY_LABEL),
    ]
    .spacing(4)
    .width(Length::Fill);

    column![
        container(header).padding(Padding {
            top: layout::PANEL_PAD,
            right: layout::PANEL_PAD,
            bottom: 0.0,
            left: layout::PANEL_PAD,
        }),
        scrolling_body(body, 12.0, 8.0, None),
        container(space().width(Length::Fill).height(1))
            .width(Length::Fill)
            .style(glass::hairline_style),
        container(actions)
            .padding([ACTION_PAD_Y, ACTION_PAD_X])
            .width(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use iced::widget::{button, column, space, text};
    use iced::{Length, Size};

    use super::*;
    use crate::views::guide_zone::overlay_harness;

    fn slot<'a>(message: u8) -> Element<'a, u8> {
        button(space())
            .width(Length::Fill)
            .height(32)
            .on_press(message)
            .into()
    }

    #[test]
    fn action_row_primary_is_196_wide() {
        // The row's content width in the 320 px and 300 px inspectors.
        for width in [312.0, 292.0] {
            for secondary in [None, Some(slot(1))] {
                let with_secondary = secondary.is_some();
                let node = overlay_harness::layout(
                    action_row(secondary, slot(2)),
                    Size::new(width, 100.0),
                );
                let primary = node.children().last().expect("primary slot").bounds();
                assert_eq!(primary.width, PRIMARY_W, "secondary: {with_secondary}");
                assert_eq!(primary.x + primary.width, width, "secondary: {with_secondary}");
                if with_secondary {
                    let secondary = node.children()[0].bounds();
                    assert!(secondary.width > 0.0);
                    assert!(secondary.x + secondary.width < primary.x);
                }
            }
        }
    }

    #[test]
    fn inspector_pins_the_actions_to_the_bottom_under_a_long_body() {
        let long_body = column((0..40).map(|_| slot(1)));
        let view = inspector("Title", "Help", long_body.into(), slot(2));
        let size = Size::new(320.0, 600.0);
        let hits = overlay_harness::click_each(view, size, [iced::Point::new(160.0, 600.0 - 24.0)]);
        assert_eq!(hits, vec![2]);

        // Title and help lead, above anything clickable.
        let view = inspector("Title", "Help", text("body").into(), slot(2));
        let hits = overlay_harness::click_each(view, size, [iced::Point::new(160.0, 20.0)]);
        assert!(hits.is_empty(), "got {hits:?}");
    }
}
