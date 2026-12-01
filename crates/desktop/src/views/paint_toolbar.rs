use iced::widget::{button, checkbox, container, row, space, text};
use iced::{Alignment, Background, Border, Element, Length};

use crate::theme::{self, colors};
use crate::widgets::hold_button::{
    hold_confirm_button, HoldConfirmButton, HoldConfirmState, HoldTone,
};

pub const MIN_BRUSH_COUNT: u32 = 0;
pub const MAX_BRUSH_COUNT: u32 = 50;

pub fn step_brush_count(current: u32, delta: i32) -> u32 {
    let clamped = current.clamp(MIN_BRUSH_COUNT, MAX_BRUSH_COUNT) as i64;
    (clamped + i64::from(delta)).clamp(i64::from(MIN_BRUSH_COUNT), i64::from(MAX_BRUSH_COUNT))
        as u32
}

pub struct PaintToolbarProps<'a, Message> {
    pub brush_count: u32,
    pub only_empty_cells: bool,
    pub busy: bool,
    pub draft_is_empty: bool,
    pub clear_draft_hold: &'a HoldConfirmState,
    pub on_select_brush: Box<dyn Fn(u32) -> Message + 'a>,
    pub on_step_brush: Box<dyn Fn(i32) -> Message + 'a>,
    pub on_toggle_only_empty: Message,
    pub on_clear_draft_hold_start: Message,
    pub on_clear_draft_hold_cancel: Message,
    pub on_open_autofill: Message,
}

fn preset_button_style(
    selected: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |theme, status| {
        if selected {
            button::Style {
                background: Some(Background::Color(colors::ACCENT_GREEN_DIM)),
                text_color: iced::Color::WHITE,
                border: Border {
                    color: colors::ACCENT_GREEN,
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..button::Style::default()
            }
        } else {
            theme::secondary_button_style(theme, status)
        }
    }
}

pub fn paint_toolbar<'a, Message: Clone + 'a>(
    props: PaintToolbarProps<'a, Message>,
) -> Element<'a, Message> {
    let presets: [(u32, &str); 5] = [(0, "Xóa"), (1, "1"), (2, "2"), (3, "3"), (4, "4")];

    let mut brush_controls = row![text("Cọ tô:").size(12).color(colors::TEXT_MUTED)]
        .spacing(5)
        .align_y(Alignment::Center);

    for (value, label) in presets {
        let is_selected = props.brush_count == value;
        let mut btn = button(text(label).size(12))
            .padding([5, 9])
            .style(preset_button_style(is_selected));
        if !props.busy {
            btn = btn.on_press((props.on_select_brush)(value));
        }
        brush_controls = brush_controls.push(btn);
    }

    let mut minus_btn = button(text("-").size(12))
        .padding([5, 8])
        .style(theme::secondary_button_style);
    if !props.busy && props.brush_count > MIN_BRUSH_COUNT {
        minus_btn = minus_btn.on_press((props.on_step_brush)(-1));
    }

    let count_badge = container(
        text(format!("{}", props.brush_count))
            .font(theme::MONO_FONT)
            .size(12)
            .color(colors::TEXT_PRIMARY),
    )
    .padding([4, 8])
    .style(|_| container::Style {
        background: Some(Background::Color(colors::BG_CANVAS)),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: 5.0.into(),
        },
        ..container::Style::default()
    });

    let mut plus_btn = button(text("+").size(12))
        .padding([5, 8])
        .style(theme::secondary_button_style);
    if !props.busy && props.brush_count < MAX_BRUSH_COUNT {
        plus_btn = plus_btn.on_press((props.on_step_brush)(1));
    }

    brush_controls = brush_controls
        .push(space::Space::new().width(4))
        .push(minus_btn)
        .push(count_badge)
        .push(plus_btn);

    let toggle_msg = props.on_toggle_only_empty;
    let only_empty_toggle = checkbox(props.only_empty_cells)
        .label("Chỉ tô ô trống")
        .size(15)
        .text_size(12)
        .on_toggle_maybe(if props.busy {
            None
        } else {
            Some(move |_| toggle_msg.clone())
        });

    let clear_btn = hold_confirm_button(
        HoldConfirmButton::new(
            props.clear_draft_hold,
            "Xóa draft",
            "Đang xóa…",
            props.on_clear_draft_hold_start,
            props.on_clear_draft_hold_cancel,
        )
        .tone(HoldTone::Danger)
        .disabled(props.busy || props.draft_is_empty),
        Length::Fixed(108.0),
    );

    let mut autofill_btn = button(text("Auto-fill ô trống…").size(12))
        .padding([6, 11])
        .style(theme::secondary_button_style);
    if !props.busy {
        autofill_btn = autofill_btn.on_press(props.on_open_autofill);
    }

    let hairline = container(space::Space::new().width(Length::Fill).height(1))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BORDER)),
            ..container::Style::default()
        });

    let toolbar_row = row![
        brush_controls,
        only_empty_toggle,
        space::horizontal(),
        clear_btn,
        autofill_btn,
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    iced::widget::column![hairline, container(toolbar_row).padding([10, 0])]
        .spacing(0)
        .width(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_brush_count_clamps_to_zero_through_fifty() {
        assert_eq!(step_brush_count(0, -1), 0);
        assert_eq!(step_brush_count(4, -1), 3);
        assert_eq!(step_brush_count(4, 1), 5);
        assert_eq!(step_brush_count(50, 1), 50);
        assert_eq!(step_brush_count(99, 0), 50);
    }
}
