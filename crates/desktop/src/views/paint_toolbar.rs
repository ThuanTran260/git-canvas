use iced::widget::{
    button, checkbox, column, container, mouse_area, opaque, row, slider, space, stack, text,
};
use iced::{Alignment, Background, Border, Element, Length};

use git_canvas_core::draft::MAX_PLANNED_COUNT;

use crate::theme::{self, colors};
use crate::widgets::hold_button::{
    hold_confirm_button, HoldConfirmButton, HoldConfirmState, HoldTone,
};
use crate::widgets::wheel::wheel_notch;

pub const MIN_BRUSH_COUNT: u32 = 0;
pub const MAX_BRUSH_COUNT: u32 = MAX_PLANNED_COUNT;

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

/// The single next step the paint toolbar offers on its right side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextAction {
    /// The draft holds commits that still have to be created.
    CreateCommits(u32),
    /// Commits are waiting on the remote and can be pushed now.
    GoToPush(u32),
    /// Nothing to act on yet: show how to paint.
    Hint,
}

/// A draft comes first, then pending pushes, then the hint.
pub fn next_action(planned_commit_total: u32, ahead_count: u32, can_push: bool) -> NextAction {
    if planned_commit_total > 0 {
        NextAction::CreateCommits(planned_commit_total)
    } else if ahead_count > 0 && can_push {
        NextAction::GoToPush(ahead_count)
    } else {
        NextAction::Hint
    }
}

pub fn next_action_label(action: &NextAction) -> String {
    match action {
        NextAction::CreateCommits(count) => format!("Tiếp tục: Tạo {count} commit →"),
        NextAction::GoToPush(count) => format!("Tiếp tục: Push {count} commit →"),
        NextAction::Hint => "Kéo trên biểu đồ để tô · chuột phải để xóa".to_string(),
    }
}

/// Caption next to the count: erase, the preset it matches, or the nearest one above it.
pub fn brush_caption(brush_count: u32, level_counts: [u32; 4]) -> String {
    const NAMES: [&str; 4] = ["Nhạt", "Vừa", "Đậm", "Rất đậm"];
    if brush_count == 0 {
        return "commit/ô · Xóa".to_string();
    }
    if let Some(index) = level_counts.iter().position(|&count| count == brush_count) {
        return format!("commit/ô · {}", NAMES[index]);
    }
    let index = level_counts
        .iter()
        .position(|&count| brush_count <= count)
        .unwrap_or(3);
    format!("commit/ô · {} (tùy chỉnh)", NAMES[index])
}

pub struct PaintToolbarProps<'a, Message> {
    pub brush_count: u32,
    pub level_counts: [u32; 4],
    pub brush_level: u8,
    pub exceeds_max: Option<u32>,
    pub only_empty_cells: bool,
    pub busy: bool,
    pub next_action: NextAction,
    pub clear_draft_hold: &'a HoldConfirmState,
    pub on_select_brush: Box<dyn Fn(u32) -> Message + 'a>,
    pub on_step_brush: Box<dyn Fn(i32) -> Message + 'a>,
    pub on_set_brush: Box<dyn Fn(u32) -> Message + 'a>,
    pub on_toggle_only_empty: Message,
    pub on_clear_draft_hold_start: Message,
    pub on_clear_draft_hold_cancel: Message,
    pub on_open_autofill: Message,
    pub on_proceed_to_commits: Message,
    pub on_go_to_push: Message,
}

const SWATCH_SIZE: f32 = 26.0;
const SWATCH_RADIUS: f32 = 6.0;
const RING_WIDTH: f32 = 2.0;
const RING_GAP: f32 = 1.5;
const SLIDER_WIDTH: f32 = 104.0;

/// One preset swatch (0 = erase, 1..=4 = shades); the selected one gets an inner ring.
fn swatch<'a, Message: 'a>(index: usize, selected: bool) -> Element<'a, Message> {
    let fill = colors::HEATMAP_LEVELS[index];
    let mark: Element<'a, Message> = if index == 0 {
        text("×").size(12).color(colors::TEXT_MUTED).into()
    } else {
        space::Space::new().into()
    };
    // A selected swatch shrinks its face to leave a canvas-coloured gap inside the ring.
    let ring = selected.then_some(if index == 0 {
        colors::ACCENT_BLUE
    } else {
        colors::TEXT_PRIMARY
    });
    let (inset, face_radius) = match ring {
        Some(_) => (RING_WIDTH + RING_GAP, SWATCH_RADIUS - RING_WIDTH - RING_GAP),
        None => (0.0, SWATCH_RADIUS),
    };
    let face = container(mark)
        .center(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                radius: face_radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    container(face)
        .width(Length::Fixed(SWATCH_SIZE))
        .height(Length::Fixed(SWATCH_SIZE))
        .padding(inset)
        .style(move |_| match ring {
            Some(color) => container::Style {
                background: Some(Background::Color(colors::BG_CANVAS)),
                border: Border {
                    color,
                    width: RING_WIDTH,
                    radius: SWATCH_RADIUS.into(),
                },
                ..container::Style::default()
            },
            None => container::Style::default(),
        })
        .into()
}

/// Green call-to-action button; inert while the repo is busy.
fn next_cta<'a, Message: Clone + 'a>(
    label: String,
    on_press: Message,
    busy: bool,
) -> Element<'a, Message> {
    let mut btn = button(text(label).size(12))
        .padding([6, 12])
        .style(theme::primary_button_style);
    if !busy {
        btn = btn.on_press(on_press);
    }
    btn.into()
}

pub fn paint_toolbar<'a, Message: Clone + 'a>(
    props: PaintToolbarProps<'a, Message>,
) -> Element<'a, Message> {
    let preset_values = [
        0,
        props.level_counts[0],
        props.level_counts[1],
        props.level_counts[2],
        props.level_counts[3],
    ];
    let active = active_preset(props.brush_count, props.level_counts, props.brush_level);

    let mut swatches = row![].spacing(4).align_y(Alignment::Center);
    for (index, value) in preset_values.into_iter().enumerate() {
        let mut btn = button(swatch(index, active == Some(index)))
            .padding(0)
            .style(|_, _| button::Style::default());
        if !props.busy {
            btn = btn.on_press((props.on_select_brush)(value));
        }
        swatches = swatches.push(btn);
    }
    let swatch_tray = container(swatches).padding(3).style(|_| container::Style {
        background: Some(Background::Color(colors::BG_CANVAS)),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: 9.0.into(),
        },
        ..container::Style::default()
    });

    let on_set_brush = props.on_set_brush;
    let on_step_brush = props.on_step_brush;
    let brush_slider: Element<'a, Message> = slider(
        MIN_BRUSH_COUNT..=MAX_BRUSH_COUNT,
        props.brush_count.clamp(MIN_BRUSH_COUNT, MAX_BRUSH_COUNT),
        on_set_brush,
    )
    .width(Length::Fixed(SLIDER_WIDTH))
    .into();
    let slider_control: Element<'a, Message> = if props.busy {
        // iced's slider has no disabled state: block input with an opaque overlay.
        stack![
            brush_slider,
            opaque(space::Space::new().width(Length::Fixed(SLIDER_WIDTH)).height(Length::Fill))
        ]
        .width(Length::Fixed(SLIDER_WIDTH))
        .into()
    } else {
        mouse_area(brush_slider)
            .on_scroll(move |delta| on_step_brush(wheel_notch(delta)))
            .into()
    };

    let count_box = container(
        text(format!("{}", props.brush_count))
            .font(theme::MONO_FONT)
            .size(12)
            .color(colors::TEXT_PRIMARY),
    )
    .padding([2, 8])
    .style(|_| container::Style {
        background: Some(Background::Color(colors::BG_CANVAS)),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..container::Style::default()
    });
    let caption = text(brush_caption(props.brush_count, props.level_counts))
        .size(12)
        .color(colors::TEXT_MUTED);

    let brush_controls = row![
        text("Cọ:").size(12).color(colors::TEXT_MUTED),
        swatch_tray,
        slider_control,
        count_box,
        caption,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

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

    let mut autofill_btn = button(text("Auto-fill…").size(12))
        .padding([6, 11])
        .style(theme::secondary_button_style);
    if !props.busy {
        autofill_btn = autofill_btn.on_press(props.on_open_autofill);
    }

    // The right side always shows the single next action.
    let label = next_action_label(&props.next_action);
    let next_actions: Element<'a, Message> = match props.next_action {
        NextAction::CreateCommits(_) => {
            let clear_btn = hold_confirm_button(
                HoldConfirmButton::new(
                    props.clear_draft_hold,
                    "Xóa draft",
                    "Đang xóa…",
                    props.on_clear_draft_hold_start,
                    props.on_clear_draft_hold_cancel,
                )
                .tone(HoldTone::Danger)
                .disabled(props.busy),
                Length::Fixed(94.0),
            );
            row![clear_btn, next_cta(label, props.on_proceed_to_commits, props.busy)]
                .spacing(8)
                .align_y(Alignment::Center)
                .into()
        }
        NextAction::GoToPush(_) => next_cta(label, props.on_go_to_push, props.busy),
        NextAction::Hint => text(label).size(12).color(colors::TEXT_MUTED).into(),
    };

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
        autofill_btn,
        space::horizontal(),
        next_actions,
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
    use crate::views::guide_zone::overlay_harness;
    use iced::Size;

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Brush(u32),
        Step(i32),
        ToggleOnlyEmpty,
        HoldStart,
        HoldCancel,
        OpenAutofill,
        Proceed,
        GoToPush,
    }

    const SIZE: Size = Size::new(1400.0, 80.0);

    fn toolbar(hold: &HoldConfirmState, next_action: NextAction) -> Element<'_, TestMsg> {
        paint_toolbar(PaintToolbarProps {
            brush_count: 16,
            level_counts: [16, 32, 48, 63],
            brush_level: 1,
            exceeds_max: None,
            only_empty_cells: false,
            busy: false,
            next_action,
            clear_draft_hold: hold,
            on_select_brush: Box::new(TestMsg::Brush),
            on_step_brush: Box::new(TestMsg::Step),
            on_set_brush: Box::new(TestMsg::Brush),
            on_toggle_only_empty: TestMsg::ToggleOnlyEmpty,
            on_clear_draft_hold_start: TestMsg::HoldStart,
            on_clear_draft_hold_cancel: TestMsg::HoldCancel,
            on_open_autofill: TestMsg::OpenAutofill,
            on_proceed_to_commits: TestMsg::Proceed,
            on_go_to_push: TestMsg::GoToPush,
        })
    }

    fn right_half() -> Vec<iced::Point> {
        overlay_harness::grid(700..1400, 0..80)
    }

    #[test]
    fn next_action_prefers_draft_then_push_then_hint() {
        assert_eq!(next_action(4, 2, true), NextAction::CreateCommits(4));
        assert_eq!(next_action(0, 2, true), NextAction::GoToPush(2));
        assert_eq!(next_action(0, 2, false), NextAction::Hint);
        assert_eq!(next_action(0, 0, true), NextAction::Hint);
        assert_eq!(
            next_action_label(&NextAction::CreateCommits(4)),
            "Tiếp tục: Tạo 4 commit →"
        );
        assert_eq!(
            next_action_label(&NextAction::GoToPush(2)),
            "Tiếp tục: Push 2 commit →"
        );
        assert_eq!(
            next_action_label(&NextAction::Hint),
            "Kéo trên biểu đồ để tô · chuột phải để xóa"
        );
    }

    #[test]
    fn toolbar_emits_proceed_only_for_create_action() {
        let hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let with_draft = overlay_harness::click_each(
            toolbar(&hold, NextAction::CreateCommits(4)),
            SIZE,
            right_half(),
        );
        assert!(with_draft.contains(&TestMsg::Proceed), "got {with_draft:?}");

        let hint = overlay_harness::click_each(
            toolbar(&hold, NextAction::Hint),
            SIZE,
            right_half(),
        );
        assert!(!hint.contains(&TestMsg::Proceed), "got {hint:?}");
    }

    #[test]
    fn toolbar_emits_go_to_push_for_push_action() {
        let hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let pushes = overlay_harness::click_each(
            toolbar(&hold, NextAction::GoToPush(3)),
            SIZE,
            right_half(),
        );
        assert!(pushes.contains(&TestMsg::GoToPush), "got {pushes:?}");
        assert!(!pushes.contains(&TestMsg::Proceed), "got {pushes:?}");
    }

    #[test]
    fn brush_caption_names_presets_and_custom() {
        let levels = [16, 32, 48, 63];
        assert_eq!(brush_caption(0, levels), "commit/ô · Xóa");
        assert_eq!(brush_caption(16, levels), "commit/ô · Nhạt");
        assert_eq!(brush_caption(20, levels), "commit/ô · Vừa (tùy chỉnh)");
        assert_eq!(brush_caption(63, levels), "commit/ô · Rất đậm");
        assert_eq!(brush_caption(70, levels), "commit/ô · Rất đậm (tùy chỉnh)");
    }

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
}
