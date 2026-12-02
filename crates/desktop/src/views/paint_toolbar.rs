use iced::widget::{
    button, checkbox, column, container, mouse_area, opaque, row, slider, space, stack, text,
};
use iced::mouse::ScrollDelta;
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

/// Preset index to highlight (0 = clear, 1..=4 = shades), if any.
pub fn active_preset(brush_count: u32, _level_counts: [u32; 4], brush_level: u8) -> Option<usize> {
    if brush_count == 0 {
        Some(0)
    } else if brush_level > 0 {
        Some(usize::from(brush_level))
    } else {
        None
    }
}

pub fn exceeds_max_text(max: u32) -> String {
    format!("Vượt mức cao nhất ({max}) — các ô khác sẽ nhạt hơn")
}

pub fn warning_line(exceeds_max: Option<u32>) -> Option<String> {
    exceeds_max.map(exceeds_max_text)
}

/// Minimum smooth-scroll (pixel) distance that counts as one wheel notch.
const PIXEL_NOTCH_THRESHOLD: f32 = 30.0;

/// Wheel delta -> brush step: one notch is +1 (up) or -1 (down), else 0.
/// Uses `x` when `y` is 0. Small touchpad `Pixels` deltas are ignored.
pub fn wheel_notch(delta: ScrollDelta) -> i32 {
    let (x, y, min) = match delta {
        ScrollDelta::Lines { x, y } => (x, y, 0.0),
        ScrollDelta::Pixels { x, y } => (x, y, PIXEL_NOTCH_THRESHOLD),
    };
    let axis = if y == 0.0 { x } else { y };
    if axis > 0.0 && axis >= min {
        1
    } else if axis < 0.0 && -axis >= min {
        -1
    } else {
        0
    }
}

pub struct PaintToolbarProps<'a, Message> {
    pub brush_count: u32,
    pub level_counts: [u32; 4],
    pub brush_level: u8,
    pub exceeds_max: Option<u32>,
    pub only_empty_cells: bool,
    pub busy: bool,
    pub draft_is_empty: bool,
    pub clear_draft_hold: &'a HoldConfirmState,
    pub on_select_brush: Box<dyn Fn(u32) -> Message + 'a>,
    pub on_step_brush: Box<dyn Fn(i32) -> Message + 'a>,
    pub on_set_brush: Box<dyn Fn(u32) -> Message + 'a>,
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
    let labels = [
        "Xóa".to_string(),
        format!("Nhạt {}", props.level_counts[0]),
        format!("Vừa {}", props.level_counts[1]),
        format!("Đậm {}", props.level_counts[2]),
        format!("Rất đậm {}", props.level_counts[3]),
    ];
    let preset_values = [
        0,
        props.level_counts[0],
        props.level_counts[1],
        props.level_counts[2],
        props.level_counts[3],
    ];
    let active = active_preset(props.brush_count, props.level_counts, props.brush_level);

    let mut brush_controls = row![text("Cọ tô:").size(12).color(colors::TEXT_MUTED)]
        .spacing(5)
        .align_y(Alignment::Center);

    for (index, label) in labels.into_iter().enumerate() {
        let mut btn = button(text(label).size(12))
            .padding([5, 9])
            .style(preset_button_style(active == Some(index)));
        if !props.busy {
            btn = btn.on_press((props.on_select_brush)(preset_values[index]));
        }
        brush_controls = brush_controls.push(btn);
    }

    let on_set_brush = props.on_set_brush;
    let on_step_brush = props.on_step_brush;
    let brush_slider: Element<'a, Message> = slider(
        MIN_BRUSH_COUNT..=MAX_BRUSH_COUNT,
        props.brush_count.clamp(MIN_BRUSH_COUNT, MAX_BRUSH_COUNT),
        on_set_brush,
    )
    .width(Length::Fixed(120.0))
    .into();
    let slider_control: Element<'a, Message> = if props.busy {
        // iced's slider has no disabled state: block input with an opaque overlay.
        stack![
            brush_slider,
            opaque(space::Space::new().width(Length::Fixed(120.0)).height(Length::Fill))
        ]
        .width(Length::Fixed(120.0))
        .into()
    } else {
        mouse_area(brush_slider)
            .on_scroll(move |delta| on_step_brush(wheel_notch(delta)))
            .into()
    };

    let swatch = container(space::Space::new())
        .width(Length::Fixed(14.0))
        .height(Length::Fixed(14.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(
                colors::HEATMAP_LEVELS[usize::from(props.brush_level.min(4))],
            )),
            border: Border {
                color: colors::BORDER,
                width: 1.0,
                radius: 3.0.into(),
            },
            ..container::Style::default()
        });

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

    brush_controls = brush_controls
        .push(space::Space::new().width(4))
        .push(slider_control)
        .push(count_badge)
        .push(swatch);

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

    let mut content = column![hairline, container(toolbar_row).padding([10, 0])]
        .spacing(0)
        .width(Length::Fill);
    if let Some(warning) = warning_line(props.exceeds_max) {
        content = content.push(
            container(text(warning).size(12).color(colors::TEXT_MUTED)),
        );
    }
    content.into()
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

    #[test]
    fn active_preset_follows_level() {
        assert_eq!(active_preset(0, [1, 2, 3, 4], 0), Some(0));
        assert_eq!(active_preset(2, [1, 2, 3, 4], 2), Some(2));
        assert_eq!(active_preset(7, [1, 2, 3, 4], 0), None);
    }

    #[test]
    fn exceeds_max_warning_only_above_max() {
        assert_eq!(
            exceeds_max_text(12),
            "Vượt mức cao nhất (12) — các ô khác sẽ nhạt hơn"
        );
        assert_eq!(warning_line(None), None);
        assert_eq!(
            warning_line(Some(12)),
            Some("Vượt mức cao nhất (12) — các ô khác sẽ nhạt hơn".to_string())
        );
    }

    #[test]
    fn wheel_notch_lines_and_pixels() {
        let lines = |x, y| ScrollDelta::Lines { x, y };
        let pixels = |x, y| ScrollDelta::Pixels { x, y };
        assert_eq!(wheel_notch(lines(0.0, 1.0)), 1);
        assert_eq!(wheel_notch(lines(0.0, -2.0)), -1);
        assert_eq!(wheel_notch(lines(1.0, 0.0)), 1);
        assert_eq!(wheel_notch(pixels(0.0, 5.0)), 0);
        assert_eq!(wheel_notch(pixels(0.0, -45.0)), -1);
        assert_eq!(wheel_notch(lines(0.0, 0.0)), 0);
        assert_eq!(wheel_notch(pixels(0.0, 0.0)), 0);
    }
}
