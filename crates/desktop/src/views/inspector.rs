//! Right-hand inspector: the step's title and help, its controls in a scrolling body and
//! the action row pinned to the bottom.

use iced::widget::{column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Length, Padding};

use crate::glass;
use crate::widgets::veil;
use crate::widgets::wave_link::scroll_tracked;
use crate::theme::{role, space as layout, type_scale};

/// Width of the action row's primary slot when there are two buttons, the same in every
/// state so the primary never moves between one step of the flow and the next. Every
/// two-button label fits it (a test measures them); the secondary gets the rest, 84 px in
/// a 300 px inspector, which still holds "Đang xóa…" while the clear-draft hold runs.
pub const PRIMARY_W: f32 = 176.0;
/// Height of both action row slots.
pub const ACTION_H: f32 = 32.0;
/// The row lines up with the panel's text: the panel padding on both sides.
const ACTION_PAD_X: f32 = layout::PANEL_PAD;
/// Gap between the two slots.
pub const ACTION_SPACING: f32 = 8.0;
const ACTION_PAD_Y: f32 = 10.0;
/// Height of the pinned area: the row and its padding.
pub const ACTION_AREA_H: f32 = ACTION_H + 2.0 * ACTION_PAD_Y;
/// Room a panel's scrollbar takes from the panel's right padding.
const SCROLL_GUTTER: f32 = 12.0;

/// The row pinned under the inspector. A lone button fills the row; with two, `secondary`
/// takes the left and `primary` is right-aligned at the fixed [`PRIMARY_W`].
pub fn action_row<'a, M: Clone + 'a>(
    secondary: Option<Element<'a, M>>,
    primary: Element<'a, M>,
) -> Element<'a, M> {
    let Some(secondary) = secondary else {
        return container(primary).width(Length::Fill).into();
    };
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
    // It takes all the room there is, also for a short list, whose blocks move in from below it.
    let mut scroll = scrollable(
        container(content)
            .padding(Padding {
                right: SCROLL_GUTTER,
                ..Padding::ZERO
            })
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(glass::scrollable_style);
    if let Some(id) = id {
        scroll = scroll.id(id);
    }
    let viewport = container(scroll_tracked(scroll))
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

/// The inspector panel's content: `body` scrolls, `actions` does not. The title and help are
/// seen at `header_opacity`.
pub fn inspector<'a, M: 'a>(
    title: &str,
    help: &str,
    header_opacity: f32,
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
        veil::faded(
            container(header).padding(Padding {
                top: layout::PANEL_PAD,
                right: layout::PANEL_PAD,
                bottom: 0.0,
                left: layout::PANEL_PAD,
            }),
            header_opacity,
        ),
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

    /// The action row's bounds inside a whole inspector of `width`.
    fn row_in_inspector(
        width: f32,
        secondary: Option<Element<'static, u8>>,
    ) -> iced::Rectangle {
        let view = inspector(
            "Title",
            "Help",
            1.0,
            text("body").into(),
            action_row(secondary, slot(2)),
        );
        let node = overlay_harness::layout(view, Size::new(width, 600.0));
        // Inspector column -> actions container -> the row.
        let actions = node.children()[3].bounds();
        let row = node.children()[3].children()[0].bounds();
        iced::Rectangle {
            x: actions.x + row.x,
            y: actions.y + row.y,
            ..row
        }
    }

    #[test]
    fn action_row_has_equal_16_px_margins_in_both_inspectors() {
        for width in [320.0, 300.0] {
            for secondary in [None, Some(slot(1))] {
                let with_secondary = secondary.is_some();
                let row = row_in_inspector(width, secondary);
                let state = format!("{width}, secondary: {with_secondary}");
                assert_eq!(row.x, layout::PANEL_PAD, "left margin, {state}");
                assert_eq!(
                    width - row.x - row.width,
                    layout::PANEL_PAD,
                    "right margin, {state}"
                );
            }
        }
    }

    #[test]
    fn a_lone_button_spans_the_row() {
        for width in [312.0, 292.0, 288.0, 268.0] {
            let node = overlay_harness::layout(action_row(None, slot(2)), Size::new(width, 100.0));
            let button = node.children().last().expect("the button").bounds();
            assert_eq!((button.x, button.width), (0.0, width), "{width}");
        }
    }

    #[test]
    fn two_buttons_keep_a_fixed_right_aligned_primary_and_an_8_px_gap() {
        for width in [312.0, 292.0, 288.0, 268.0] {
            let node = overlay_harness::layout(
                action_row(Some(slot(1)), slot(2)),
                Size::new(width, 100.0),
            );
            let secondary = node.children()[0].bounds();
            let primary = node.children()[1].bounds();
            assert_eq!(primary.width, PRIMARY_W, "{width}");
            assert_eq!(primary.x + primary.width, width, "{width}");
            assert_eq!(primary.x - (secondary.x + secondary.width), 8.0, "{width}");
            assert_eq!(secondary.x, 0.0, "{width}");
        }
    }

    #[test]
    fn inspector_pins_the_actions_to_the_bottom_under_a_long_body() {
        let long_body = column((0..40).map(|_| slot(1)));
        let view = inspector("Title", "Help", 1.0, long_body.into(), slot(2));
        let size = Size::new(320.0, 600.0);
        let hits = overlay_harness::click_each(view, size, [iced::Point::new(160.0, 600.0 - 24.0)]);
        assert_eq!(hits, vec![2]);

        // Title and help lead, above anything clickable.
        let view = inspector("Title", "Help", 1.0, text("body").into(), slot(2));
        let hits = overlay_harness::click_each(view, size, [iced::Point::new(160.0, 20.0)]);
        assert!(hits.is_empty(), "got {hits:?}");
    }

    /// The title and help are veiled together, and only while they fade.
    #[test]
    fn the_header_fades() {
        use crate::widgets::{test_rig::Rig, veil};

        let Some(mut rig) = Rig::on_gpu(320.0, 600.0) else {
            eprintln!("SKIPPED: no wgpu adapter on this machine");
            return;
        };
        let mut veils_at = |ms, opacity| {
            let view: Element<'_, u8> =
                inspector("Title", "Help", opacity, space().into(), space().into());
            veil::take();
            rig.frame(ms, view);
            veil::take()
        };
        let [veil] = veils_at(0, 0.25)[..] else { panic!("one veil") };
        assert_eq!(veil.alpha, 0.75);
        assert_eq!((veil.bounds.x, veil.bounds.y, veil.bounds.width), (0.0, 0.0, 320.0));
        assert!(veil.bounds.height > layout::PANEL_PAD + 24.0, "both lines: {:?}", veil.bounds);
        assert_eq!(veils_at(16, 1.0), []);
    }
}
