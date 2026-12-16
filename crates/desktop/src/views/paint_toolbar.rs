use iced::widget::{
    button, checkbox, column, container, mouse_area, opaque, row, slider, space, stack, svg, text,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};

use git_canvas_core::draft::MAX_PLANNED_COUNT;
use git_canvas_core::workflow::StepId;

use crate::icons;
use crate::theme::{self, colors, radii, tokens};
use crate::views::split_wrap_row_with_divider;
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

/// Reason the toolbar cannot execute commits directly yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecuteBlocker {
    NeedLargeBatchConfirm { total: u32, threshold: usize },
    NeedRepoSetup,
    NeedReloadStatus,
    NeedSyncFetch,
}

/// The single next step the paint toolbar offers on its right side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextAction {
    /// Draft exists with no matching preview yet: jump to Step 4 & preview.
    PreviewDraft(u32),
    /// Matching preview is ready and every safety guard passes: execute in place.
    ExecuteReady(u32),
    /// Draft exists, but a safety or setup guard blocks execution.
    ExecuteBlocked {
        blocker: ExecuteBlocker,
        has_preview: bool,
    },
    /// Commits are waiting locally and can be pushed from Step 5.
    GoToPush(u32),
    /// Already viewing Step 5 with pending commits: keep `Giữ để Push` as the sole CTA.
    WaitingOnPushStep(u32),
    /// Nothing to act on yet: show how to paint.
    Hint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NextActionInput {
    pub planned_commit_total: u32,
    pub has_matching_preview: bool,
    pub preview_total: u32,
    pub exceeds_safe_threshold: bool,
    pub safe_threshold: usize,
    pub confirmed_large_batch: bool,
    pub repo_ready: bool,
    pub status_unconfirmed: bool,
    pub lock_unverified: bool,
    pub ahead_count: u32,
    pub can_push: bool,
    pub selected_step_id: StepId,
}

/// Resolves the right-side toolbar state from draft, preview, safety guards, and step.
pub fn resolve_next_action(input: NextActionInput) -> NextAction {
    if input.planned_commit_total > 0 {
        if input.lock_unverified {
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedSyncFetch,
                has_preview: input.has_matching_preview,
            }
        } else if input.has_matching_preview && input.preview_total > 0 {
            if input.status_unconfirmed {
                NextAction::ExecuteBlocked {
                    blocker: ExecuteBlocker::NeedReloadStatus,
                    has_preview: true,
                }
            } else if !input.repo_ready {
                NextAction::ExecuteBlocked {
                    blocker: ExecuteBlocker::NeedRepoSetup,
                    has_preview: true,
                }
            } else if input.exceeds_safe_threshold && !input.confirmed_large_batch {
                NextAction::ExecuteBlocked {
                    blocker: ExecuteBlocker::NeedLargeBatchConfirm {
                        total: input.preview_total,
                        threshold: input.safe_threshold,
                    },
                    has_preview: true,
                }
            } else {
                NextAction::ExecuteReady(input.preview_total)
            }
        } else {
            NextAction::PreviewDraft(input.planned_commit_total)
        }
    } else if input.ahead_count > 0 && input.can_push {
        if input.selected_step_id == StepId::Push {
            NextAction::WaitingOnPushStep(input.ahead_count)
        } else {
            NextAction::GoToPush(input.ahead_count)
        }
    } else {
        NextAction::Hint
    }
}

pub fn next_action_label(action: &NextAction) -> String {
    match action {
        NextAction::PreviewDraft(count) => format!("Xem trước {count} commit →"),
        NextAction::ExecuteReady(count) => format!("Tạo {count} commit (Local)"),
        NextAction::ExecuteBlocked { blocker, .. } => match blocker {
            ExecuteBlocker::NeedLargeBatchConfirm { threshold, .. } => {
                format!("Xác nhận >{threshold} ở dưới ↓")
            }
            ExecuteBlocker::NeedReloadStatus => "Cần tải lại trạng thái ↓".to_string(),
            ExecuteBlocker::NeedRepoSetup => "Kiểm tra Repo (Bước 2)".to_string(),
            ExecuteBlocker::NeedSyncFetch => "Fetch biểu đồ (Bước 1)".to_string(),
        },
        NextAction::GoToPush(count) => format!("Tiếp tục: Push {count} commit →"),
        NextAction::WaitingOnPushStep(count) => format!("Đang ở Bước 5 · {count} commit chờ push"),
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
    pub on_back_to_edit_draft: Message,
    pub on_execute_commits: Message,
    pub on_go_to_push: Message,
    pub on_select_step: fn(StepId) -> Message,
}

const SWATCH_SIZE: f32 = 26.0;
const SWATCH_RADIUS: f32 = 4.0;
const RING_WIDTH: f32 = 2.0;
const RING_GAP: f32 = 1.5;
const SLIDER_WIDTH: f32 = 104.0;
#[cfg_attr(not(test), allow(dead_code))]
const TOOLBAR_HEIGHT: f32 = 52.0;

/// One preset swatch (0 = erase, 1..=4 = shades); the selected one gets an inner ring.
fn swatch<'a, Message: 'a>(index: usize, selected: bool) -> Element<'a, Message> {
    let fill = colors::HEATMAP_LEVELS[index];
    let mark: Element<'a, Message> = if index == 0 {
        text("×")
            .font(theme::MONO_FONT_MEDIUM)
            .size(11)
            .color(colors::TEXT_MUTED)
            .into()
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
        Some(_) => (RING_WIDTH + RING_GAP, (SWATCH_RADIUS - 1.5).max(1.5)),
        None => (0.0, SWATCH_RADIUS),
    };
    let face = container(mark)
        .center(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                color: if index == 0 && !selected {
                    colors::BORDER
                } else {
                    Color::TRANSPARENT
                },
                width: if index == 0 && !selected { 1.0 } else { 0.0 },
                radius: face_radius.into(),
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

/// Green call-to-action button sized flexibly to its label so text never clips.
fn next_cta<'a, Message: Clone + 'a>(
    label: String,
    with_check: bool,
    on_press: Message,
    busy: bool,
) -> Element<'a, Message> {
    let label_text = text(label)
        .font(theme::UI_FONT_SEMIBOLD)
        .size(12)
        .wrapping(text::Wrapping::None);
    let inner: Element<'a, Message> = if with_check {
        row![
            svg(icons::check_handle())
                .width(14)
                .height(14)
                .style(|_, _| svg::Style {
                    color: Some(Color::WHITE),
                }),
            label_text,
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    } else {
        label_text.into()
    };

    let mut btn = button(container(inner).center_y(Length::Fill))
        .padding([0, 12])
        .width(Length::Shrink)
        .height(Length::Fixed(32.0))
        .style(theme::primary_button_style);
    if !busy {
        btn = btn.on_press(on_press);
    }
    btn.into()
}

fn guard_button_style(_theme: &iced::Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(colors::BG_ELEVATED)),
        text_color: colors::WARNING,
        border: Border {
            color: colors::WARNING.scale_alpha(tokens::PILL_BORDER_ALPHA),
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        snap: true,
        ..button::Style::default()
    };
    match status {
        button::Status::Active => base,
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(colors::WARNING.scale_alpha(0.14))),
            border: Border {
                color: colors::WARNING,
                ..base.border
            },
            ..base
        },
        button::Status::Pressed => button::Style {
            background: Some(Background::Color(colors::WARNING.scale_alpha(0.22))),
            ..base
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(colors::BG_ELEVATED)),
            text_color: colors::WARNING.scale_alpha(0.80),
            border: Border {
                color: colors::WARNING.scale_alpha(tokens::PILL_BORDER_ALPHA),
                ..base.border
            },
            ..base
        },
    }
}

fn action_divider<'a, Message: 'a>() -> Element<'a, Message> {
    container(space::Space::new().width(1).height(20))
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(20.0))
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BORDER)),
            ..container::Style::default()
        })
        .into()
}

fn clear_draft_button<'a, Message: Clone + 'a>(
    hold: &'a HoldConfirmState,
    on_start: Message,
    on_cancel: Message,
    busy: bool,
) -> Element<'a, Message> {
    hold_confirm_button(
        HoldConfirmButton::new(hold, "Xóa draft", "Đang xóa…", on_start, on_cancel)
            .tone(HoldTone::Danger)
            .height(32.0)
            .ghost(true)
            .disabled(busy),
        Length::Shrink,
    )
}

fn back_to_edit_button<'a, Message: Clone + 'a>(
    on_press: Message,
    busy: bool,
) -> Element<'a, Message> {
    let mut btn = button(
        container(
            text("← Sửa nháp")
                .font(theme::UI_FONT_SEMIBOLD)
                .size(12)
                .wrapping(text::Wrapping::None),
        )
        .center_y(Length::Fill),
    )
    .padding([0, 12])
    .height(Length::Fixed(32.0))
    .style(theme::secondary_button_style);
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
            radius: radii::CONTROL.into(),
        },
        snap: true,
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
    .style(theme::github_slider_style)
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

    let count_text = text(format!("{}", props.brush_count))
        .font(theme::MONO_FONT_MEDIUM)
        .size(11)
        .color(colors::TEXT_PRIMARY)
        .wrapping(text::Wrapping::None);
    let count_box = if props.brush_count < 100 {
        container(count_text)
            .width(Length::Fixed(26.0))
            .height(Length::Fixed(24.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
    } else {
        container(count_text)
            .padding([0, 6])
            .height(Length::Fixed(24.0))
            .align_y(Alignment::Center)
    }
    .style(|_| container::Style {
        background: Some(Background::Color(colors::BG_CANVAS)),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        snap: true,
        ..container::Style::default()
    });
    let caption = text(brush_caption(props.brush_count, props.level_counts))
        .font(theme::UI_FONT)
        .size(12)
        .color(colors::TEXT_MUTED)
        .wrapping(text::Wrapping::None);

    let brush_controls = row![
        text("Cọ:")
            .font(theme::UI_FONT)
            .size(12)
            .color(colors::TEXT_MUTED)
            .wrapping(text::Wrapping::None),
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
        .font(theme::UI_FONT)
        .style(theme::github_checkbox_style)
        .on_toggle_maybe(if props.busy {
            None
        } else {
            Some(move |_| toggle_msg.clone())
        });

    let mut autofill_btn = button(
        container(
            text("Auto-fill…")
                .font(theme::UI_FONT_SEMIBOLD)
                .size(12)
                .wrapping(text::Wrapping::None),
        )
        .center_y(Length::Fill),
    )
    .padding([0, 12])
    .height(Length::Fixed(30.0))
    .style(theme::secondary_button_style);
    if !props.busy {
        autofill_btn = autofill_btn.on_press(props.on_open_autofill);
    }

    // The right side always shows the single next action; the hairline divider sits between
    // `left_group` and `next_actions` on single-row layouts and hides automatically when wrapped.
    let label = next_action_label(&props.next_action);
    let show_divider = !matches!(props.next_action, NextAction::Hint);
    let next_actions: Element<'a, Message> = match &props.next_action {
        NextAction::PreviewDraft(_) => row![
            clear_draft_button(
                props.clear_draft_hold,
                props.on_clear_draft_hold_start,
                props.on_clear_draft_hold_cancel,
                props.busy,
            ),
            next_cta(label, false, props.on_proceed_to_commits, props.busy),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into(),
        NextAction::ExecuteReady(_) => row![
            back_to_edit_button(props.on_back_to_edit_draft, props.busy),
            next_cta(label, true, props.on_execute_commits, props.busy),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into(),
        NextAction::ExecuteBlocked {
            blocker,
            has_preview,
        } => {
            let left_slot = if *has_preview {
                back_to_edit_button(props.on_back_to_edit_draft, props.busy)
            } else {
                clear_draft_button(
                    props.clear_draft_hold,
                    props.on_clear_draft_hold_start,
                    props.on_clear_draft_hold_cancel,
                    props.busy,
                )
            };
            let target_step = match blocker {
                ExecuteBlocker::NeedRepoSetup => Some(StepId::Repo),
                ExecuteBlocker::NeedSyncFetch => Some(StepId::Sync),
                ExecuteBlocker::NeedLargeBatchConfirm { .. }
                | ExecuteBlocker::NeedReloadStatus => None,
            };
            let mut guard_btn = button(
                container(
                    text(label)
                        .font(theme::UI_FONT_SEMIBOLD)
                        .size(12)
                        .wrapping(text::Wrapping::None),
                )
                .center_y(Length::Fill),
            )
            .padding([0, 12])
            .width(Length::Shrink)
            .height(Length::Fixed(32.0))
            .style(guard_button_style);
            if !props.busy {
                if let Some(step) = target_step {
                    guard_btn = guard_btn.on_press((props.on_select_step)(step));
                }
            }
            row![left_slot, guard_btn]
                .spacing(8)
                .align_y(Alignment::Center)
                .into()
        }
        NextAction::GoToPush(_) => next_cta(label, false, props.on_go_to_push, props.busy),
        NextAction::WaitingOnPushStep(_) => container(
            text(label)
                .font(theme::UI_FONT_SEMIBOLD)
                .size(12)
                .color(colors::ACCENT_BLUE)
                .wrapping(text::Wrapping::None),
        )
        .padding([0, 12])
        .width(Length::Shrink)
        .height(Length::Fixed(32.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BG_ELEVATED)),
            border: Border {
                color: colors::ACCENT_BLUE.scale_alpha(tokens::PILL_BORDER_ALPHA),
                width: 1.0,
                radius: radii::CONTROL.into(),
            },
            snap: true,
            ..container::Style::default()
        })
        .into(),
        NextAction::Hint => text(label)
            .font(theme::UI_FONT)
            .size(12)
            .color(colors::TEXT_MUTED)
            .wrapping(text::Wrapping::Word)
            .into(),
    };

    let hairline = container(space::Space::new().width(Length::Fill).height(1))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BORDER)),
            ..container::Style::default()
        });

    let left_group = row![brush_controls, only_empty_toggle, autofill_btn]
        .spacing(12)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6);

    let toolbar_row = split_wrap_row_with_divider(
        left_group,
        show_divider.then(action_divider),
        next_actions,
        10.0,
        8.0,
    );

    let mut content = column![
        hairline,
        container(toolbar_row)
            .padding(Padding {
                top: 9.5,
                right: 16.0,
                bottom: 9.5,
                left: 16.0,
            })
            .width(Length::Fill)
            .align_y(Alignment::Center),
    ]
    .spacing(0)
    .width(Length::Fill);
    if let Some(warning) = warning_line(props.exceeds_max) {
        content = content.push(
            container(
                text(warning)
                    .font(theme::UI_FONT)
                    .size(12)
                    .color(colors::TEXT_MUTED),
            )
            .padding(Padding {
                top: 0.0,
                right: 16.0,
                bottom: 8.0,
                left: 16.0,
            }),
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
        BackToEdit,
        Execute,
        GoToPush,
        SelectStep(StepId),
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
            on_back_to_edit_draft: TestMsg::BackToEdit,
            on_execute_commits: TestMsg::Execute,
            on_go_to_push: TestMsg::GoToPush,
            on_select_step: TestMsg::SelectStep,
        })
    }

    fn right_half() -> Vec<iced::Point> {
        overlay_harness::grid(700..1400, 0..80)
    }

    fn base_input() -> NextActionInput {
        NextActionInput {
            planned_commit_total: 0,
            has_matching_preview: false,
            preview_total: 0,
            exceeds_safe_threshold: false,
            safe_threshold: 500,
            confirmed_large_batch: false,
            repo_ready: true,
            status_unconfirmed: false,
            lock_unverified: false,
            ahead_count: 0,
            can_push: false,
            selected_step_id: StepId::Paint,
        }
    }

    #[test]
    fn resolve_next_action_covers_all_states_and_guards() {
        assert_eq!(resolve_next_action(base_input()), NextAction::Hint);
        assert_eq!(
            next_action_label(&NextAction::Hint),
            "Kéo trên biểu đồ để tô · chuột phải để xóa"
        );

        let editing = NextActionInput {
            planned_commit_total: 4,
            ..base_input()
        };
        assert_eq!(resolve_next_action(editing), NextAction::PreviewDraft(4));
        assert_eq!(
            next_action_label(&NextAction::PreviewDraft(4)),
            "Xem trước 4 commit →"
        );

        let preview_ready = NextActionInput {
            planned_commit_total: 4,
            has_matching_preview: true,
            preview_total: 4,
            ..base_input()
        };
        assert_eq!(
            resolve_next_action(preview_ready),
            NextAction::ExecuteReady(4)
        );
        assert_eq!(
            next_action_label(&NextAction::ExecuteReady(4)),
            "Tạo 4 commit (Local)"
        );

        let need_sync = NextActionInput {
            planned_commit_total: 4,
            lock_unverified: true,
            ..base_input()
        };
        assert_eq!(
            resolve_next_action(need_sync),
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedSyncFetch,
                has_preview: false,
            }
        );
        assert_eq!(
            next_action_label(&NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedSyncFetch,
                has_preview: false,
            }),
            "Fetch biểu đồ (Bước 1)"
        );

        let need_reload = NextActionInput {
            status_unconfirmed: true,
            ..preview_ready
        };
        assert_eq!(
            resolve_next_action(need_reload),
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedReloadStatus,
                has_preview: true,
            }
        );

        let need_repo = NextActionInput {
            repo_ready: false,
            ..preview_ready
        };
        assert_eq!(
            resolve_next_action(need_repo),
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedRepoSetup,
                has_preview: true,
            }
        );

        let large_unconfirmed = NextActionInput {
            planned_commit_total: 540,
            has_matching_preview: true,
            preview_total: 540,
            exceeds_safe_threshold: true,
            confirmed_large_batch: false,
            ..base_input()
        };
        assert_eq!(
            resolve_next_action(large_unconfirmed),
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedLargeBatchConfirm {
                    total: 540,
                    threshold: 500,
                },
                has_preview: true,
            }
        );
        assert_eq!(
            next_action_label(&NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedLargeBatchConfirm {
                    total: 540,
                    threshold: 500,
                },
                has_preview: true,
            }),
            "Xác nhận >500 ở dưới ↓"
        );

        let large_confirmed = NextActionInput {
            confirmed_large_batch: true,
            ..large_unconfirmed
        };
        assert_eq!(
            resolve_next_action(large_confirmed),
            NextAction::ExecuteReady(540)
        );

        let push_from_step4 = NextActionInput {
            ahead_count: 2,
            can_push: true,
            selected_step_id: StepId::Commits,
            ..base_input()
        };
        assert_eq!(
            resolve_next_action(push_from_step4),
            NextAction::GoToPush(2)
        );
        assert_eq!(
            next_action_label(&NextAction::GoToPush(2)),
            "Tiếp tục: Push 2 commit →"
        );

        let already_on_push = NextActionInput {
            selected_step_id: StepId::Push,
            ..push_from_step4
        };
        assert_eq!(
            resolve_next_action(already_on_push),
            NextAction::WaitingOnPushStep(2)
        );
        assert_eq!(
            next_action_label(&NextAction::WaitingOnPushStep(2)),
            "Đang ở Bước 5 · 2 commit chờ push"
        );
    }

    #[test]
    fn toolbar_emits_proceed_only_for_preview_draft() {
        let hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let with_draft = overlay_harness::click_each(
            toolbar(&hold, NextAction::PreviewDraft(4)),
            SIZE,
            right_half(),
        );
        assert!(with_draft.contains(&TestMsg::Proceed), "got {with_draft:?}");

        let hint = overlay_harness::click_each(toolbar(&hold, NextAction::Hint), SIZE, right_half());
        assert!(!hint.contains(&TestMsg::Proceed), "got {hint:?}");
    }

    #[test]
    fn toolbar_emits_back_and_execute_in_preview_ready_state() {
        let hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let hits = overlay_harness::click_each(
            toolbar(&hold, NextAction::ExecuteReady(1)),
            SIZE,
            right_half(),
        );
        assert!(hits.contains(&TestMsg::BackToEdit), "got {hits:?}");
        assert!(hits.contains(&TestMsg::Execute), "got {hits:?}");
        assert!(!hits.contains(&TestMsg::HoldStart), "Xóa draft must be hidden: {hits:?}");
    }

    #[test]
    fn toolbar_blocks_large_batch_until_confirmed() {
        let hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let hits = overlay_harness::click_each(
            toolbar(
                &hold,
                NextAction::ExecuteBlocked {
                    blocker: ExecuteBlocker::NeedLargeBatchConfirm {
                        total: 540,
                        threshold: 500,
                    },
                    has_preview: true,
                },
            ),
            SIZE,
            right_half(),
        );
        assert!(hits.contains(&TestMsg::BackToEdit), "got {hits:?}");
        assert!(!hits.contains(&TestMsg::Execute), "got {hits:?}");
    }

    #[test]
    fn toolbar_emits_go_to_push_only_when_not_on_push_step() {
        let hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let pushes = overlay_harness::click_each(
            toolbar(&hold, NextAction::GoToPush(3)),
            SIZE,
            right_half(),
        );
        assert!(pushes.contains(&TestMsg::GoToPush), "got {pushes:?}");
        assert!(!pushes.contains(&TestMsg::Proceed), "got {pushes:?}");

        let waiting = overlay_harness::click_each(
            toolbar(&hold, NextAction::WaitingOnPushStep(3)),
            SIZE,
            right_half(),
        );
        assert!(!waiting.contains(&TestMsg::GoToPush), "got {waiting:?}");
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

    #[test]
    fn toolbar_renders_at_52px_single_row_across_states() {
        crate::theme::register_bundled_fonts_for_test();
        let hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let layout_node = overlay_harness::layout(toolbar(&hold, NextAction::ExecuteReady(1)), SIZE);
        assert!(
            (layout_node.bounds().height - TOOLBAR_HEIGHT).abs() < 0.01,
            "expected {TOOLBAR_HEIGHT}px toolbar height, got {}",
            layout_node.bounds().height
        );

        let mut renderer: iced::Renderer = iced_renderer::fallback::Renderer::Secondary(
            iced_tiny_skia::Renderer::new(theme::UI_FONT, iced::Pixels(13.0)),
        );
        let dark = crate::theme::dark_theme();
        for action in [
            NextAction::Hint,
            NextAction::PreviewDraft(4),
            NextAction::ExecuteReady(4),
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedLargeBatchConfirm {
                    total: 540,
                    threshold: 500,
                },
                has_preview: true,
            },
            NextAction::GoToPush(4),
            NextAction::WaitingOnPushStep(4),
        ] {
            let mut ui = iced_runtime::UserInterface::build(
                toolbar(&hold, action),
                SIZE,
                iced_runtime::user_interface::Cache::new(),
                &mut renderer,
            );
            ui.draw(
                &mut renderer,
                &dark,
                &iced_runtime::core::renderer::Style {
                    text_color: colors::TEXT_PRIMARY,
                },
                iced::mouse::Cursor::Unavailable,
            );
        }
    }

    #[test]
    fn toolbar_wraps_cleanly_at_narrow_width_and_expands_long_ctas_past_192px() {
        crate::theme::register_bundled_fonts_for_test();
        let hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let narrow_size = Size::new(924.0, 200.0);

        for action in [
            NextAction::PreviewDraft(540),
            NextAction::ExecuteReady(540),
            NextAction::WaitingOnPushStep(1),
            NextAction::GoToPush(12),
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedLargeBatchConfirm {
                    total: 540,
                    threshold: 500,
                },
                has_preview: true,
            },
        ] {
            let root = overlay_harness::layout(toolbar(&hold, action.clone()), narrow_size);
            let b = root.bounds();
            assert!(
                b.width <= narrow_size.width + 0.5,
                "{action:?} overflowed narrow width: {}",
                b.width
            );
            assert!(
                b.height >= TOOLBAR_HEIGHT - 0.01,
                "{action:?} unexpected height: {}",
                b.height
            );
            if matches!(
                action,
                NextAction::PreviewDraft(_)
                    | NextAction::ExecuteReady(_)
                    | NextAction::ExecuteBlocked { .. }
            ) {
                assert!(
                    b.height > TOOLBAR_HEIGHT + 10.0,
                    "{action:?} should wrap onto 2 rows at 924px, got height {}",
                    b.height
                );
            }
        }

        // Verify WaitingOnPushStep(1) wraps cleanly when narrower (820px) and expands past 192px.
        let very_narrow = overlay_harness::layout(
            toolbar(&hold, NextAction::WaitingOnPushStep(1)),
            Size::new(820.0, 200.0),
        );
        assert!(very_narrow.bounds().width <= 820.5);
        assert!(very_narrow.bounds().height > TOOLBAR_HEIGHT + 10.0);

        let wide_waiting =
            overlay_harness::layout(toolbar(&hold, NextAction::WaitingOnPushStep(1)), SIZE);
        let toolbar_container = &wide_waiting.children()[1];
        let split_row = &toolbar_container.children()[0];
        let pill_node = &split_row.children()[1];
        assert!(
            pill_node.bounds().width > 192.0,
            "expected WaitingOnPushStep(1) pill > 192px, got {}",
            pill_node.bounds().width
        );
    }
}
