use git_canvas_core::draft::{is_batch_pushed, validate_schedule};
use git_canvas_core::git::unsafe_repo_config_message;
use git_canvas_core::models::{PlannedCommit, PreviewResponse, RepoStatus};
use git_canvas_core::workflow::StepId;
use iced::widget::{
    button, checkbox, column, container, row, scrollable, space, svg, text, text_editor,
    text_input,
};
use iced::{Alignment, Background, Border, Element, Length};

use crate::icons;
use crate::theme::{self, colors, radii, tokens};
use crate::views::split_wrap_row;
use crate::views::steps::{
    banner, input_style, status_pill, sub_card, text_editor_style, Stagger,
};
use crate::views::steps::step_push::{push_hold_button, success_card_style};
use crate::widgets::hold_button::{hold_confirm_button, HoldConfirmButton, HoldConfirmState, HoldTone};

pub const PREVIEW_DISPLAY_LIMIT: usize = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitActionGating {
    pub can_preview: bool,
    pub can_execute: bool,
    pub can_undo: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn commit_action_gating(
    busy: bool,
    status_unconfirmed: bool,
    repo_ready: bool,
    lock_unverified: bool,
    planned_entries_empty: bool,
    preview: Option<&PreviewResponse>,
    confirmed_large_batch: bool,
    repo_status: Option<&RepoStatus>,
) -> CommitActionGating {
    let can_preview = !busy && !planned_entries_empty && !lock_unverified;
    let can_execute = !busy
        && !status_unconfirmed
        && repo_ready
        && !lock_unverified
        && preview.is_some_and(|p| {
            p.total_commits > 0 && (!p.exceeds_safe_threshold || confirmed_large_batch)
        });
    let can_undo_batch = repo_status
        .is_some_and(|status| {
        status.unsafe_config_key.is_none()
            && status.latest_batch.is_some()
            && !is_batch_pushed(Some(status))
    });
    let can_undo = !busy && !status_unconfirmed && can_undo_batch;

    CommitActionGating {
        can_preview,
        can_execute,
        can_undo,
    }
}

/// The message names why the repo is not ready, so the user knows what to fix in Step 2.
pub fn repo_health_warning(
    repo_status: Option<&RepoStatus>,
    repo_ready: bool,
    email_mismatch: bool,
) -> Option<String> {
    if !repo_ready {
        let message = match repo_status {
            Some(status) => match status.unsafe_config_key.as_deref() {
                Some(key) => unsafe_repo_config_message(key),
                None if status.is_git_repo && status.is_detached_head => {
                    "Repo đang ở trạng thái detached HEAD — hãy checkout một nhánh ở Bước 2."
                        .to_string()
                }
                None if status.is_git_repo
                    && (status.author_name.trim().is_empty()
                        || status.author_email.trim().is_empty()) =>
                {
                    "Repo chưa có user.name/user.email — hãy lưu Author ở Bước 2.".to_string()
                }
                None => REPO_NOT_READY_MESSAGE.to_string(),
            },
            None => REPO_NOT_READY_MESSAGE.to_string(),
        };
        Some(message)
    } else if email_mismatch {
        Some("Email tác giả git lệch với GitHub — commit có thể không lên ô xanh.".to_string())
    } else {
        None
    }
}

const REPO_NOT_READY_MESSAGE: &str =
    "Repo đích chưa sẵn sàng — hãy chọn hoặc khởi tạo git repository ở Bước 2.";

pub fn visible_preview_rows(preview: &PreviewResponse) -> (&[PlannedCommit], Option<String>) {
    let shown = preview.commits.len().min(PREVIEW_DISPLAY_LIMIT);
    let caption = (preview.total_commits > PREVIEW_DISPLAY_LIMIT).then(|| {
        format!(
            "Hiển thị {PREVIEW_DISPLAY_LIMIT}/{} commit đầu tiên.",
            preview.total_commits
        )
    });
    (&preview.commits[..shown], caption)
}

pub fn format_commit_time(iso_timestamp: &str) -> &str {
    iso_timestamp
        .split('T')
        .nth(1)
        .and_then(|rest| rest.get(..8).filter(|s| s.is_ascii()))
        .unwrap_or(iso_timestamp)
}

pub fn schedule_summary_text(start_hour: u8, end_hour: u8, template_count: usize) -> String {
    format!("{start_hour}:00–{end_hour}:00 · {template_count} mẫu")
}

pub fn preview_badge_text(
    total_commits: usize,
    threshold: usize,
    exceeds_safe_threshold: bool,
) -> String {
    if exceeds_safe_threshold {
        format!("{total_commits} commit · Vượt ngưỡng an toàn {threshold}")
    } else {
        format!("{total_commits} commit · Ngưỡng an toàn {threshold}")
    }
}

pub fn reload_status_button_state(busy: bool, reloading_status: bool) -> (&'static str, bool) {
    let label = if reloading_status {
        "Đang tải lại…"
    } else {
        "Tải lại trạng thái"
    };
    let enabled = !busy && !reloading_status;
    (label, enabled)
}

/// Title and detail of the Step 4 "commits waiting" banner, or `None` when there is
/// nothing to push or a preview is showing (the preview is the current task then).
pub fn commits_waiting_banner(
    ahead_count: u32,
    created_this_session: Option<u32>,
    passed_checks: usize,
    preview_showing: bool,
) -> Option<(String, String)> {
    if ahead_count == 0 || preview_showing {
        return None;
    }
    let title = match created_this_session {
        Some(created) => format!("Đã tạo +{created} commit cục bộ"),
        None => format!("{ahead_count} commit cục bộ chưa push"),
    };
    let detail = format!(
        "{ahead_count} commit đang chờ push · {passed_checks}/4 lớp an toàn đạt · không dùng force"
    );
    Some((title, detail))
}

pub struct StepCommitsProps<'a, Message> {
    pub config_loaded: bool,
    pub busy: bool,
    pub status_unconfirmed: bool,
    pub reloading_status: bool,
    pub repo_ready: bool,
    pub email_mismatch: bool,
    pub lock_unverified: bool,
    pub planned_entries_empty: bool,
    pub planned_commit_total: u32,
    pub repo_status: Option<&'a RepoStatus>,
    pub preview: Option<&'a PreviewResponse>,
    pub confirmed_large_batch: bool,
    pub undo_hold: &'a HoldConfirmState,
    pub ahead_count: u32,
    pub created_this_session: Option<u32>,
    pub passed_checks: usize,
    pub can_push: bool,
    pub action_hold: &'a HoldConfirmState,
    pub on_action_hold_start: Message,
    pub on_action_hold_cancel: Message,
    pub schedule_expanded: bool,
    pub saved_start_hour: u8,
    pub saved_end_hour: u8,
    pub saved_template_count: usize,
    pub schedule_start_text: String,
    pub schedule_end_text: String,
    pub schedule_templates_text: String,
    pub schedule_templates_editor: &'a text_editor::Content,
    pub on_select_step: fn(StepId) -> Message,
    pub on_reload_status: Message,
    pub on_generate_preview: Message,
    pub on_toggle_large_batch_confirm: fn(bool) -> Message,
    pub on_undo_hold_start: Message,
    pub on_undo_hold_cancel: Message,
    pub on_toggle_schedule: Message,
    pub on_schedule_start_input: fn(String) -> Message,
    pub on_schedule_end_input: fn(String) -> Message,
    pub on_schedule_templates_action: fn(text_editor::Action) -> Message,
    pub on_save_schedule: Message,
    pub stagger: Stagger,
}

pub fn step_commits<'a, Message: Clone + 'a>(
    props: StepCommitsProps<'a, Message>,
) -> Element<'a, Message> {
    let gating = commit_action_gating(
        props.busy,
        props.status_unconfirmed,
        props.repo_ready,
        props.lock_unverified,
        props.planned_entries_empty,
        props.preview,
        props.confirmed_large_batch,
        props.repo_status,
    );

    let stagger = props.stagger;
    let mut reload_preview_btn = button(
        row![
            svg(icons::refresh_handle())
                .width(14)
                .height(14)
                .style(|_, _| svg::Style {
                    color: Some(colors::TEXT_MUTED),
                }),
            text("Tải lại preview")
                .font(theme::UI_FONT_MEDIUM)
                .size(11),
        ]
        .spacing(6)
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(28.0))
    .padding([0, 12])
    .style(theme::secondary_button_style);
    if gating.can_preview {
        reload_preview_btn = reload_preview_btn.on_press(props.on_generate_preview);
    }

    let schedule_chevron = if props.schedule_expanded {
        icons::chevron_up_handle()
    } else {
        icons::chevron_down_handle()
    };
    let schedule_toggle_btn = button(
        row![
            svg(icons::schedule_handle())
                .width(14)
                .height(14)
                .style(|_, _| svg::Style {
                    color: Some(colors::TEXT_MUTED),
                }),
            text(format!(
                "Khung giờ & mẫu ({}:00–{}:00)",
                props.saved_start_hour, props.saved_end_hour
            ))
            .font(theme::UI_FONT_MEDIUM)
            .size(11),
            svg(schedule_chevron)
                .width(14)
                .height(14)
                .style(|_, _| svg::Style {
                    color: Some(colors::TEXT_MUTED),
                }),
        ]
        .spacing(6)
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(28.0))
    .padding([0, 12])
    .style(theme::secondary_button_style)
    .on_press(props.on_toggle_schedule);

    let header_divider = container(space::Space::new().width(1).height(18))
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(18.0))
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BORDER)),
            ..container::Style::default()
        });

    let undo_btn = hold_confirm_button(
        HoldConfirmButton::new(
            props.undo_hold,
            "Giữ để Undo",
            "Đang giữ Undo…",
            props.on_undo_hold_start,
            props.on_undo_hold_cancel,
        )
        .tone(HoldTone::Danger)
        .height(28.0)
        .ghost(true)
        .icon(Some(icons::undo_handle()))
        .disabled(!gating.can_undo),
        Length::Shrink,
    );

    let mut header_left = row![text("Bước 4 — Xem trước & kiểm tra")
        .font(theme::UI_FONT_SEMIBOLD)
        .size(15)
        .color(colors::TEXT_PRIMARY.scale_alpha(stagger.alpha(0)))]
    .spacing(10)
    .align_y(Alignment::Center);
    if let Some(preview) = props.preview {
        header_left = header_left.push(status_pill(
            preview_badge_text(
                preview.total_commits,
                preview.threshold,
                preview.exceeds_safe_threshold,
            ),
            if preview.exceeds_safe_threshold {
                colors::WARNING
            } else {
                colors::ACCENT_GREEN
            },
        ));
    }

    let header_actions = row![
        reload_preview_btn,
        schedule_toggle_btn,
        header_divider,
        undo_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let header_row = split_wrap_row(
        header_left.wrap().vertical_spacing(6),
        header_actions,
        10.0,
        8.0,
    );

    let mut blocks: Vec<Element<'a, Message>> = vec![header_row];

    if props.schedule_expanded {
        let schedule_validation = validate_schedule(
            &props.schedule_start_text,
            &props.schedule_end_text,
            &props.schedule_templates_text,
        );
        let summary = schedule_summary_text(
            props.saved_start_hour,
            props.saved_end_hour,
            props.saved_template_count,
        );

        let hours_row = row![
            column![
                text("Giờ bắt đầu (0–23)")
                    .size(11)
                    .color(colors::TEXT_MUTED),
                text_input("9", &props.schedule_start_text)
                    .on_input(props.on_schedule_start_input)
                    .padding([7, 10])
                    .size(12)
                    .font(theme::MONO_FONT)
                    .style(input_style),
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                text("Giờ kết thúc (0–23)")
                    .size(11)
                    .color(colors::TEXT_MUTED),
                text_input("22", &props.schedule_end_text)
                    .on_input(props.on_schedule_end_input)
                    .padding([7, 10])
                    .size(12)
                    .font(theme::MONO_FONT)
                    .style(input_style),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(10);

        let templates_editor = column![
            text("Mẫu commit message (mỗi dòng một mẫu, hỗ trợ {date})")
                .size(11)
                .color(colors::TEXT_MUTED),
            text_editor(props.schedule_templates_editor)
                .placeholder("chore: update activity log ({date})")
                .on_action(props.on_schedule_templates_action)
                .height(Length::Fixed(86.0))
                .padding([6, 8])
                .size(12)
                .font(theme::MONO_FONT)
                .style(text_editor_style),
        ]
        .spacing(4);

        let mut schedule_block = column![
            row![
                text("Khung giờ Commit & Mẫu Message")
                    .size(13)
                    .color(colors::TEXT_PRIMARY)
                    .width(Length::Fill),
                text(summary)
                    .font(theme::MONO_FONT)
                    .size(11)
                    .color(colors::TEXT_MUTED),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            hours_row,
            templates_editor,
        ]
        .spacing(8);

        if let Err(ref err) = schedule_validation {
            schedule_block = schedule_block.push(banner(err.clone(), colors::DANGER));
        }

        let mut save_schedule_btn = button(text("Lưu khung giờ & message").size(12))
            .padding([7, 13])
            .style(theme::primary_button_style);
        if props.config_loaded && !props.busy && schedule_validation.is_ok() {
            save_schedule_btn = save_schedule_btn.on_press(props.on_save_schedule);
        }
        schedule_block = schedule_block.push(
            row![space::horizontal(), save_schedule_btn].align_y(Alignment::Center),
        );

        blocks.push(sub_card(schedule_block));
    }

    if let Some(warning) = repo_health_warning(props.repo_status, props.repo_ready, props.email_mismatch) {
        blocks.push(
            container(
                row![
                    text(warning)
                        .size(12)
                        .color(colors::WARNING)
                        .width(Length::Fill)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    button(text("Mở Bước 2 →").size(11))
                        .padding([4, 10])
                        .style(theme::secondary_button_style)
                        .on_press((props.on_select_step)(StepId::Repo)),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([8, 10])
            .width(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(colors::WARNING.scale_alpha(0.10))),
                border: Border {
                    color: colors::WARNING.scale_alpha(tokens::BANNER_BORDER_ALPHA),
                    width: 1.0,
                    radius: 6.0.into(),
                },
                snap: true,
                ..container::Style::default()
            })
            .into(),
        );
    }

    if props.status_unconfirmed {
        let (reload_label, reload_enabled) =
            reload_status_button_state(props.busy, props.reloading_status);
        let mut reload_btn = button(text(reload_label).size(11))
            .padding([5, 10])
            .style(theme::secondary_button_style);
        if reload_enabled {
            reload_btn = reload_btn.on_press(props.on_reload_status);
        }
        blocks.push(
            container(
                row![
                    text("Trạng thái repo chưa được xác nhận sau lỗi thao tác gần nhất — hãy tải lại trạng thái trước khi tạo/hoàn tác commit.")
                        .size(12)
                        .color(colors::WARNING)
                        .width(Length::Fill)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    reload_btn,
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([8, 10])
            .width(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(colors::WARNING.scale_alpha(0.12))),
                border: Border {
                    color: colors::WARNING.scale_alpha(tokens::BANNER_BORDER_ALPHA),
                    width: 1.0,
                    radius: 6.0.into(),
                },
                snap: true,
                ..container::Style::default()
            })
            .into(),
        );
    }

    if let Some((title, detail)) = commits_waiting_banner(
        props.ahead_count,
        props.created_this_session,
        props.passed_checks,
        props.preview.is_some(),
    ) {
        let details_btn = button(text("Xem chi tiết").size(11).color(colors::TEXT_MUTED))
            .padding([4, 6])
            .style(button::text)
            .on_press((props.on_select_step)(StepId::Push));
        let push_btn = push_hold_button(
            props.action_hold,
            props.on_action_hold_start,
            props.on_action_hold_cancel,
            props.busy || !props.can_push,
        );
        blocks.push(
            container(
                row![
                    column![
                        text(title)
                            .size(13)
                            .color(colors::ACCENT_GREEN)
                            .wrapping(text::Wrapping::WordOrGlyph),
                        text(detail)
                            .size(12)
                            .color(colors::TEXT_PRIMARY)
                            .wrapping(text::Wrapping::WordOrGlyph),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    details_btn,
                    push_btn,
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding(12)
            .width(Length::Fill)
            .style(success_card_style)
            .into(),
        );
    }

    if let Some(preview) = props.preview {
        let (rows, truncated_caption) = visible_preview_rows(preview);
        if preview.exceeds_safe_threshold {
            let confirm_box = container(
                checkbox(props.confirmed_large_batch)
                    .label("Xác nhận tạo đợt lớn hơn 500 commit cục bộ")
                    .size(15)
                    .text_size(11)
                    .font(theme::UI_FONT_MEDIUM)
                    .style(theme::warning_confirm_checkbox_style)
                    .on_toggle(props.on_toggle_large_batch_confirm),
            )
            .padding([6, 12])
            .style(|_| container::Style {
                background: Some(Background::Color(colors::BG_CANVAS)),
                border: Border {
                    color: colors::WARNING.scale_alpha(tokens::BANNER_BORDER_ALPHA),
                    width: 1.0,
                    radius: radii::CONTROL.into(),
                },
                snap: true,
                ..container::Style::default()
            });

            blocks.push(
                container(
                    row![
                        row![
                            svg(icons::warning_triangle_handle())
                                .width(20)
                                .height(20)
                                .style(|_, _| svg::Style {
                                    color: Some(colors::WARNING),
                                }),
                            column![
                                text(format!(
                                    "Đợt tạo lớn ({} commits) vượt ngưỡng an toàn {}",
                                    preview.total_commits, preview.threshold
                                ))
                                .font(theme::UI_FONT_SEMIBOLD)
                                .size(12)
                                .color(colors::WARNING)
                                .wrapping(text::Wrapping::WordOrGlyph),
                                text(format!(
                                    "Tick ô bên phải để mở khóa nút Tạo {} commits (Local) trên thanh công cụ.",
                                    preview.total_commits
                                ))
                                .size(12)
                                .color(colors::TEXT_PRIMARY)
                                .wrapping(text::Wrapping::WordOrGlyph),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                        ]
                        .spacing(10)
                        .width(Length::Fill)
                        .align_y(Alignment::Center),
                        confirm_box,
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding([8, 12])
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(colors::WARNING.scale_alpha(0.10))),
                    border: Border {
                        color: colors::WARNING.scale_alpha(tokens::BANNER_BORDER_ALPHA),
                        width: 1.0,
                        radius: radii::CONTROL.into(),
                    },
                    snap: true,
                    ..container::Style::default()
                })
                .into(),
            );
        }

        let table_header = container(
            row![
                text("NGÀY")
                    .font(theme::UI_FONT_MEDIUM)
                    .size(11)
                    .color(colors::TEXT_MUTED)
                    .width(Length::Fixed(148.0)),
                text("THỜI GIAN")
                    .font(theme::UI_FONT_MEDIUM)
                    .size(11)
                    .color(colors::TEXT_MUTED)
                    .width(Length::Fixed(132.0)),
                text("COMMIT MESSAGE")
                    .font(theme::UI_FONT_MEDIUM)
                    .size(11)
                    .color(colors::TEXT_MUTED)
                    .width(Length::Fill),
            ]
            .spacing(8),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BG_SURFACE)),
            ..container::Style::default()
        });

        let row_divider = || {
            container(space::Space::new().width(Length::Fill).height(1))
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(|_| container::Style {
                    background: Some(Background::Color(colors::BORDER)),
                    ..container::Style::default()
                })
        };

        let mut list = column![].spacing(0).width(Length::Fill);
        for (idx, item) in rows.iter().enumerate() {
            if idx > 0 {
                list = list.push(row_divider());
            }
            list = list.push(
                container(
                    row![
                        text(&item.date)
                            .font(theme::MONO_FONT)
                            .size(12)
                            .color(colors::TEXT_PRIMARY)
                            .width(Length::Fixed(148.0)),
                        text(format_commit_time(&item.iso_timestamp))
                            .font(theme::MONO_FONT)
                            .size(12)
                            .color(colors::TEXT_MUTED)
                            .width(Length::Fixed(132.0)),
                        text(&item.message)
                            .font(theme::MONO_FONT)
                            .size(12)
                            .color(colors::TEXT_PRIMARY)
                            .width(Length::Fill)
                            .wrapping(text::Wrapping::WordOrGlyph),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([10, 12])
                .width(Length::Fill),
            );
        }

        let table_card = container(
            column![
                table_header,
                row_divider(),
                scrollable(list)
                    .height(Length::Fixed(190.0))
                    .width(Length::Fill),
            ]
            .spacing(0)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .clip(true)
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

        let mut preview_col = column![table_card].spacing(8).width(Length::Fill);
        if let Some(caption) = truncated_caption {
            preview_col = preview_col.push(text(caption).size(11).color(colors::TEXT_MUTED));
        }
        preview_col = preview_col.push(
            text(format!(
                "Nhấn 'Tạo {} commit (Local)' trên thanh công cụ để ghi vào repo cục bộ, hoặc '← Sửa nháp' để chỉnh lại trên biểu đồ.",
                preview.total_commits
            ))
            .size(11)
            .color(colors::TEXT_MUTED),
        );
        blocks.push(preview_col.into());
    } else if !props.planned_entries_empty {
        blocks.push(sub_card(
            text(format!(
                "Nhấn 'Xem trước {} commit →' trên thanh công cụ (hoặc 'Tải lại preview') để xem danh sách dry-run trước khi tạo.",
                props.planned_commit_total
            ))
            .size(12)
            .color(colors::TEXT_MUTED),
        ));
    } else if props.ahead_count == 0 {
        blocks.push(sub_card(
            text("Chưa có ô nháp hợp lệ cho năm đang chọn — hãy tô trên biểu đồ hoặc dùng Auto-fill ở Bước 3.")
                .size(12)
                .color(colors::TEXT_MUTED),
        ));
    }

    if props.preview.is_none() && props.ahead_count > 0 {
        blocks.push(sub_card(
            column![
                text("Lệnh kiểm tra thủ công (terminal)")
                    .size(12)
                    .color(colors::TEXT_PRIMARY),
                container(
                    column![
                        text("git status")
                            .font(theme::MONO_FONT)
                            .size(11)
                            .color(colors::TEXT_MUTED),
                        text("git log -n 5 --oneline")
                            .font(theme::MONO_FONT)
                            .size(11)
                            .color(colors::TEXT_MUTED),
                        text("git push -u origin main")
                            .font(theme::MONO_FONT)
                            .size(11)
                            .color(colors::TEXT_MUTED),
                    ]
                    .spacing(3),
                )
                .padding([8, 10])
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(colors::BG_SURFACE)),
                    border: Border {
                        color: colors::BORDER,
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    snap: true,
                    ..container::Style::default()
                }),
            ]
            .spacing(6),
        ));
    }

    column(
        blocks
            .into_iter()
            .enumerate()
            .map(|(block, content)| stagger.block(block, content)),
    )
    .spacing(10)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::colors;
    use git_canvas_core::models::BatchRecord;

    fn sample_repo_status(has_batch: bool, pushed: bool) -> RepoStatus {
        RepoStatus {
            repo_path: r"E:\Repo".to_string(),
            exists: true,
            is_git_repo: true,
            branch: Some("main".to_string()),
            is_detached_head: false,
            head_sha: Some("bbb".to_string()),
            author_name: "Octo".to_string(),
            author_email: "octo@example.com".to_string(),
            remote_url: Some("https://github.com/octo/repo.git".to_string()),
            remote_repo_label: Some("octo/repo".to_string()),
            ahead_count: if pushed { 0 } else { 3 },
            behind_count: 0,
            has_upstream: pushed || has_batch,
            is_working_tree_clean: true,
            tracked_file_count: 0,
            total_commit_count: 3,
            unsafe_config_key: None,
            latest_batch: has_batch.then(|| BatchRecord {
                id: "b1".to_string(),
                repo_path: r"E:\Repo".to_string(),
                branch_name: "main".to_string(),
                before_head_sha: Some("aaa".to_string()),
                after_head_sha: "bbb".to_string(),
                commit_count: 3,
                created_at: "2026-01-10T10:00:00Z".to_string(),
                first_date: "2026-01-10".to_string(),
                last_date: "2026-01-10".to_string(),
            }),
        }
    }

    fn sample_preview(total: usize, exceeds: bool) -> PreviewResponse {
        let commits = (0..total)
            .map(|i| PlannedCommit {
                date: "2026-01-10".to_string(),
                iso_timestamp: format!("2026-01-10T10:00:{:02}+07:00", i % 60),
                unix_seconds: 1_700_000_000 + i as i64,
                tz_offset_no_colon: "+0700".to_string(),
                message: format!("chore: #{i}"),
            })
            .collect();
        PreviewResponse {
            total_commits: total,
            exceeds_safe_threshold: exceeds,
            threshold: 500,
            commits,
        }
    }

    #[test]
    fn visible_preview_rows_truncates_above_250_with_caption() {
        let small = sample_preview(40, false);
        let (rows_small, cap_small) = visible_preview_rows(&small);
        assert_eq!(rows_small.len(), 40);
        assert!(cap_small.is_none());

        let large = sample_preview(260, false);
        let (rows_large, cap_large) = visible_preview_rows(&large);
        assert_eq!(rows_large.len(), 250);
        assert_eq!(
            cap_large.as_deref(),
            Some("Hiển thị 250/260 commit đầu tiên.")
        );
    }

    #[test]
    fn refused_repo_cannot_undo() {
        let mut refused = sample_repo_status(true, false);
        refused.unsafe_config_key = Some("filter.x.clean".to_string());
        let gating =
            commit_action_gating(false, false, true, false, false, None, false, Some(&refused));
        assert!(!gating.can_undo);
    }

    #[test]
    fn commit_action_gating_enforces_large_batch_status_unconfirmed_and_undo() {
        let status_unpushed = sample_repo_status(true, false);
        let status_pushed = sample_repo_status(true, true);
        let large_preview = sample_preview(501, true);
        let small_preview = sample_preview(5, false);

        let g_large_unconfirmed = commit_action_gating(
            false,
            false,
            true,
            false,
            false,
            Some(&large_preview),
            false,
            Some(&status_unpushed),
        );
        assert!(g_large_unconfirmed.can_preview);
        assert!(!g_large_unconfirmed.can_execute);
        assert!(g_large_unconfirmed.can_undo);

        let g_large_confirmed = commit_action_gating(
            false,
            false,
            true,
            false,
            false,
            Some(&large_preview),
            true,
            Some(&status_unpushed),
        );
        assert!(g_large_confirmed.can_execute);

        let g_unconfirmed_status = commit_action_gating(
            false,
            true,
            true,
            false,
            false,
            Some(&small_preview),
            false,
            Some(&status_unpushed),
        );
        assert!(!g_unconfirmed_status.can_execute);
        assert!(!g_unconfirmed_status.can_undo);

        let g_pushed = commit_action_gating(
            false,
            false,
            true,
            true,
            true,
            None,
            false,
            Some(&status_pushed),
        );
        assert!(!g_pushed.can_preview);
        assert!(!g_pushed.can_execute);
        assert!(!g_pushed.can_undo);
    }

    #[test]
    fn commit_action_gating_blocks_execute_while_lock_unverified() {
        let status = sample_repo_status(false, false);
        let preview = sample_preview(5, false);

        let gating = commit_action_gating(
            false,
            false,
            true,
            true,
            false,
            Some(&preview),
            false,
            Some(&status),
        );
        assert!(!gating.can_execute);
    }

    #[test]
    fn repo_health_warning_triggers_on_unready_repo_or_email_mismatch() {
        let _ = colors::WARNING;
        assert!(repo_health_warning(None, false, false).is_some());
        let ready = sample_repo_status(false, false);
        assert!(repo_health_warning(Some(&ready), true, true).is_some());
        assert!(repo_health_warning(Some(&ready), true, false).is_none());
    }

    #[test]
    fn repo_health_warning_names_the_cause_of_an_unready_repo() {
        let fallback =
            "Repo đích chưa sẵn sàng — hãy chọn hoặc khởi tạo git repository ở Bước 2.";

        let mut refused = sample_repo_status(false, false);
        refused.branch = None;
        refused.unsafe_config_key = Some("include.path".to_string());
        assert_eq!(
            repo_health_warning(Some(&refused), false, false),
            Some(unsafe_repo_config_message("include.path"))
        );

        let mut detached = sample_repo_status(false, false);
        detached.is_detached_head = true;
        assert_eq!(
            repo_health_warning(Some(&detached), false, false).as_deref(),
            Some("Repo đang ở trạng thái detached HEAD — hãy checkout một nhánh ở Bước 2.")
        );

        let mut no_author = sample_repo_status(false, false);
        no_author.author_email = " ".to_string();
        assert_eq!(
            repo_health_warning(Some(&no_author), false, false).as_deref(),
            Some("Repo chưa có user.name/user.email — hãy lưu Author ở Bước 2.")
        );

        let mut not_a_repo = sample_repo_status(false, false);
        not_a_repo.is_git_repo = false;
        assert_eq!(
            repo_health_warning(Some(&not_a_repo), false, false).as_deref(),
            Some(fallback)
        );
        assert_eq!(repo_health_warning(None, false, false).as_deref(), Some(fallback));
    }

    #[test]
    fn commits_waiting_banner_states() {
        assert_eq!(commits_waiting_banner(0, Some(3), 4, false), None);
        assert_eq!(
            commits_waiting_banner(5, Some(3), 4, false),
            Some((
                "Đã tạo +3 commit cục bộ".to_string(),
                "5 commit đang chờ push · 4/4 lớp an toàn đạt · không dùng force".to_string(),
            ))
        );
        let (title, detail) = commits_waiting_banner(5, None, 3, false).unwrap();
        assert_eq!(title, "5 commit cục bộ chưa push");
        assert_eq!(
            detail,
            "5 commit đang chờ push · 3/4 lớp an toàn đạt · không dùng force"
        );
        assert_eq!(commits_waiting_banner(5, Some(3), 4, true), None);
    }

    #[test]
    fn reload_status_button_disables_while_reloading_or_busy() {
        assert_eq!(reload_status_button_state(false, false), ("Tải lại trạng thái", true));
        assert_eq!(reload_status_button_state(false, true), ("Đang tải lại…", false));
        assert_eq!(reload_status_button_state(true, false), ("Tải lại trạng thái", false));
        assert_eq!(reload_status_button_state(true, true), ("Đang tải lại…", false));
    }

    #[test]
    fn preview_badge_text_reflects_safe_and_exceeded_thresholds() {
        assert_eq!(
            preview_badge_text(1, 500, false),
            "1 commit · Ngưỡng an toàn 500"
        );
        assert_eq!(
            preview_badge_text(540, 500, true),
            "540 commit · Vượt ngưỡng an toàn 500"
        );
    }

    #[test]
    fn step_commits_has_no_duplicate_execute_button_and_keeps_reload_and_schedule() {
        use crate::views::guide_zone::overlay_harness;
        use iced::Size;

        #[derive(Debug, Clone, PartialEq)]
        enum TestMsg {
            SelectStep(StepId),
            ReloadStatus,
            GeneratePreview,
            ToggleLargeBatch(bool),
            UndoStart,
            UndoCancel,
            ActionStart,
            ActionCancel,
            ToggleSchedule,
            StartInput(String),
            EndInput(String),
            TemplatesAction(text_editor::Action),
            SaveSchedule,
        }

        let undo_hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let action_hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let editor = text_editor::Content::with_text("chore: log ({date})");
        let status = sample_repo_status(false, false);
        let preview = sample_preview(2, false);

        let view = step_commits(StepCommitsProps {
            config_loaded: true,
            busy: false,
            status_unconfirmed: false,
            reloading_status: false,
            repo_ready: true,
            email_mismatch: false,
            lock_unverified: false,
            planned_entries_empty: false,
            planned_commit_total: 2,
            repo_status: Some(&status),
            preview: Some(&preview),
            confirmed_large_batch: false,
            undo_hold: &undo_hold,
            ahead_count: 0,
            created_this_session: None,
            passed_checks: 4,
            can_push: false,
            action_hold: &action_hold,
            on_action_hold_start: TestMsg::ActionStart,
            on_action_hold_cancel: TestMsg::ActionCancel,
            schedule_expanded: false,
            saved_start_hour: 9,
            saved_end_hour: 22,
            saved_template_count: 1,
            schedule_start_text: "9".to_string(),
            schedule_end_text: "22".to_string(),
            schedule_templates_text: "chore: log ({date})".to_string(),
            schedule_templates_editor: &editor,
            on_select_step: TestMsg::SelectStep,
            on_reload_status: TestMsg::ReloadStatus,
            on_generate_preview: TestMsg::GeneratePreview,
            on_toggle_large_batch_confirm: TestMsg::ToggleLargeBatch,
            on_undo_hold_start: TestMsg::UndoStart,
            on_undo_hold_cancel: TestMsg::UndoCancel,
            on_toggle_schedule: TestMsg::ToggleSchedule,
            on_schedule_start_input: TestMsg::StartInput,
            on_schedule_end_input: TestMsg::EndInput,
            on_schedule_templates_action: TestMsg::TemplatesAction,
            on_save_schedule: TestMsg::SaveSchedule,
            stagger: Stagger::settled(),
        });

        let header_points = overlay_harness::grid(400..1200, 0..56);
        let hits = overlay_harness::click_each(view, Size::new(1280.0, 500.0), header_points);
        assert!(hits.contains(&TestMsg::GeneratePreview), "got {hits:?}");
        assert!(hits.contains(&TestMsg::ToggleSchedule), "got {hits:?}");
    }

    #[test]
    fn step_commits_large_batch_callout_checkbox_toggles_confirmation() {
        use crate::views::guide_zone::overlay_harness;
        use iced::Size;

        #[derive(Debug, Clone, PartialEq)]
        enum TestMsg {
            SelectStep(StepId),
            ReloadStatus,
            GeneratePreview,
            ToggleLargeBatch(bool),
            UndoStart,
            UndoCancel,
            ActionStart,
            ActionCancel,
            ToggleSchedule,
            StartInput(String),
            EndInput(String),
            TemplatesAction(text_editor::Action),
            SaveSchedule,
        }

        let undo_hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let action_hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let editor = text_editor::Content::with_text("chore: log ({date})");
        let status = sample_repo_status(false, false);
        let preview = sample_preview(540, true);

        let view = step_commits(StepCommitsProps {
            config_loaded: true,
            busy: false,
            status_unconfirmed: false,
            reloading_status: false,
            repo_ready: true,
            email_mismatch: false,
            lock_unverified: false,
            planned_entries_empty: false,
            planned_commit_total: 540,
            repo_status: Some(&status),
            preview: Some(&preview),
            confirmed_large_batch: false,
            undo_hold: &undo_hold,
            ahead_count: 0,
            created_this_session: None,
            passed_checks: 4,
            can_push: false,
            action_hold: &action_hold,
            on_action_hold_start: TestMsg::ActionStart,
            on_action_hold_cancel: TestMsg::ActionCancel,
            schedule_expanded: true,
            saved_start_hour: 9,
            saved_end_hour: 22,
            saved_template_count: 1,
            schedule_start_text: "9".to_string(),
            schedule_end_text: "22".to_string(),
            schedule_templates_text: "chore: log ({date})".to_string(),
            schedule_templates_editor: &editor,
            on_select_step: TestMsg::SelectStep,
            on_reload_status: TestMsg::ReloadStatus,
            on_generate_preview: TestMsg::GeneratePreview,
            on_toggle_large_batch_confirm: TestMsg::ToggleLargeBatch,
            on_undo_hold_start: TestMsg::UndoStart,
            on_undo_hold_cancel: TestMsg::UndoCancel,
            on_toggle_schedule: TestMsg::ToggleSchedule,
            on_schedule_start_input: TestMsg::StartInput,
            on_schedule_end_input: TestMsg::EndInput,
            on_schedule_templates_action: TestMsg::TemplatesAction,
            on_save_schedule: TestMsg::SaveSchedule,
            stagger: Stagger::settled(),
        });

        let hits = overlay_harness::click_each(
            view,
            Size::new(1280.0, 700.0),
            overlay_harness::grid(800..1260, 200..360),
        );
        assert!(hits.contains(&TestMsg::ToggleLargeBatch(true)), "got {hits:?}");
    }
}
