use git_canvas_core::{lang, t, tf};
use std::collections::HashMap;

use git_canvas_core::draft::{is_batch_pushed, validate_schedule};
use git_canvas_core::git::unsafe_repo_config_message;
use git_canvas_core::models::{PlannedCommit, PreviewResponse, RepoStatus};
use git_canvas_core::workflow::StepId;
use iced::widget::{column, container, row, space, text, text_editor, text_input};
use iced::{Alignment, Border, Element, Length};

use crate::widgets::pressable::{pressable, ButtonKind};
use crate::glass;
use crate::icons::{self, IconKind};
use crate::commit_ticks::CommitTicks;
use crate::theme::{self, role, radii, tokens};
use crate::widgets::moving_list::{row_key, screen_ticked_list, Cell, Look, Row};
use crate::widgets::notice::{with_notice, Notice};
use crate::views::steps::{
    input_style, status_pill, sub_card, text_editor_style, Stagger,
};
use crate::widgets::hold_button::{hold_confirm_button, HoldConfirmButton, HoldConfirmState, HoldTone};
use crate::widgets::check::check;
use crate::widgets::field::field;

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
                    t!(
                        "Repo đang ở trạng thái detached HEAD — hãy checkout một nhánh ở Bước 2.",
                        "The repo has a detached HEAD — check out a branch in Step 2."
                    )
                        .to_string()
                }
                None if status.is_git_repo
                    && (status.author_name.trim().is_empty()
                        || status.author_email.trim().is_empty()) =>
                {
                    t!(
                        "Repo chưa có user.name/user.email — hãy lưu Author ở Bước 2.",
                        "The repo has no user.name/user.email — save the author in Step 2."
                    ).to_string()
                }
                None => repo_not_ready_message().to_string(),
            },
            None => repo_not_ready_message().to_string(),
        };
        Some(message)
    } else if email_mismatch {
        Some(t!(
            "Email tác giả git lệch với GitHub — commit có thể không lên ô xanh.",
            "The git author email does not match GitHub — the commits may not turn days green."
        ).to_string())
    } else {
        None
    }
}

fn repo_not_ready_message() -> &'static str {
    t!(
            "Repo đích chưa sẵn sàng — hãy chọn hoặc khởi tạo git repository ở Bước 2.",
            "The target repo is not ready — choose or create a git repository in Step 2."
        )
}

pub fn visible_preview_rows(preview: &PreviewResponse) -> (&[PlannedCommit], Option<String>) {
    let shown = preview.commits.len().min(PREVIEW_DISPLAY_LIMIT);
    let caption = (preview.total_commits > PREVIEW_DISPLAY_LIMIT).then(|| {
        tf!(
                "Hiển thị {PREVIEW_DISPLAY_LIMIT}/{} commit đầu tiên.",
                "Showing the first {PREVIEW_DISPLAY_LIMIT} of {} commits.", preview.total_commits
            )
    });
    (&preview.commits[..shown], caption)
}

/// What each row of the dry run is known by: its date, its time, and its running number among
/// the commits of that same second.
fn commit_keys(commits: &[PlannedCommit]) -> Vec<u64> {
    let mut equals: HashMap<(&str, &str), usize> = HashMap::new();
    commits
        .iter()
        .map(|commit| {
            let time = format_commit_time(&commit.iso_timestamp);
            let before = equals.entry((&commit.date, time)).or_default();
            let key = row_key(&[&commit.date, time, &before.to_string()]);
            *before += 1;
            key
        })
        .collect()
}

pub fn format_commit_time(iso_timestamp: &str) -> &str {
    iso_timestamp
        .split('T')
        .nth(1)
        .and_then(|rest| rest.get(..8).filter(|s| s.is_ascii()))
        .unwrap_or(iso_timestamp)
}

pub fn schedule_summary_text(start_hour: u8, end_hour: u8, template_count: usize) -> String {
    tf!(
        "{start_hour}:00–{end_hour}:00 · {template_count} mẫu";
        "{start_hour}:00–{end_hour}:00 · {}", lang::plural(template_count, "template")
    )
}

pub fn preview_badge_text(
    total_commits: usize,
    threshold: usize,
    exceeds_safe_threshold: bool,
) -> String {
    if exceeds_safe_threshold {
        tf!(
            "{total_commits} commit · Vượt ngưỡng an toàn {threshold}";
            "{} · Above the safe limit of {threshold}", lang::plural(total_commits, "commit")
        )
    } else {
        tf!(
            "{total_commits} commit · Ngưỡng an toàn {threshold}";
            "{} · Safe limit {threshold}", lang::plural(total_commits, "commit")
        )
    }
}

pub fn reload_status_button_state(busy: bool, reloading_status: bool) -> (&'static str, bool) {
    let label = if reloading_status {
        t!("Đang tải lại…", "Reloading…")
    } else {
        t!("Tải lại trạng thái", "Reload status")
    };
    let enabled = !busy && !reloading_status;
    (label, enabled)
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
    /// The ticks running down the rows of a dry run whose commits now exist.
    pub ticks: Option<&'a CommitTicks>,
}

/// Preview table columns, sized to their mono text so the message takes the rest of the row.
const DATE_COLUMN_W: f32 = 76.0;
const TIME_COLUMN_W: f32 = 66.0;

/// Step 4's detail area: the schedule editor, then the dry-run table or what leads to one.
pub fn commits_detail<'a, Message: Clone + 'a>(
    props: StepCommitsProps<'a, Message>,
) -> Vec<Element<'a, Message>> {
    let mut blocks: Vec<Element<'a, Message>> = Vec::new();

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
                text(t!("Giờ bắt đầu (0–23)", "Start hour (0–23)"))
                    .size(11)
                    .color(role::SECONDARY_LABEL),
                field(
                    text_input("9", &props.schedule_start_text)
                        .on_input(props.on_schedule_start_input)
                        .padding([7, 10])
                        .size(12)
                        .font(theme::MONO_FONT)
                        .style(input_style),
                    true,
                ),
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                text(t!("Giờ kết thúc (0–23)", "End hour (0–23)"))
                    .size(11)
                    .color(role::SECONDARY_LABEL),
                field(
                    text_input("22", &props.schedule_end_text)
                        .on_input(props.on_schedule_end_input)
                        .padding([7, 10])
                        .size(12)
                        .font(theme::MONO_FONT)
                        .style(input_style),
                    true,
                ),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(10);

        let templates_editor = column![
            text(t!(
                "Mẫu commit message (mỗi dòng một mẫu, hỗ trợ {date})",
                "Commit message templates (one per line, {date} is supported)"
            ))
                .size(11)
                .color(role::SECONDARY_LABEL),
            field(
                text_editor(props.schedule_templates_editor)
                    .placeholder("chore: update activity log ({date})")
                    .on_action(props.on_schedule_templates_action)
                    .height(Length::Fixed(86.0))
                    .padding([6, 8])
                    .size(12)
                    .font(theme::MONO_FONT)
                    .style(text_editor_style),
                true,
            ),
        ]
        .spacing(4);

        let mut schedule_block = column![
            row![
                text(t!("Khung giờ Commit & Mẫu Message", "Commit hours & message templates"))
                    .size(13)
                    .color(role::LABEL)
                    .width(Length::Fill),
                text(summary)
                    .font(theme::MONO_FONT)
                    .size(11)
                    .color(role::SECONDARY_LABEL),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            hours_row,
            with_notice(
                Some(templates_editor.into()),
                schedule_validation
                    .as_ref()
                    .err()
                    .map(|err| Notice::new(err.clone(), role::DANGER)),
                8.0,
            ),
        ]
        .spacing(8);

        let mut save_schedule_btn = pressable(text(t!("Lưu khung giờ & message", "Save hours & messages")).size(12), ButtonKind::Primary, None)
            .padding([7, 13]);
        if props.config_loaded && !props.busy && schedule_validation.is_ok() {
            save_schedule_btn = save_schedule_btn.on_press(props.on_save_schedule);
        }
        schedule_block = schedule_block.push(
            row![space::horizontal(), save_schedule_btn].align_y(Alignment::Center),
        );

        blocks.push(sub_card(schedule_block));
    }

    if let Some(preview) = props.preview {
        let (rows, truncated_caption) = visible_preview_rows(preview);

        let table_header = container(
            row![
                text(t!("Ngày", "Date"))
                    .font(theme::UI_FONT_MEDIUM)
                    .size(11)
                    .color(role::SECONDARY_LABEL)
                    .width(Length::Fixed(DATE_COLUMN_W)),
                text(t!("Thời gian", "Time"))
                    .font(theme::UI_FONT_MEDIUM)
                    .size(11)
                    .color(role::SECONDARY_LABEL)
                    .width(Length::Fixed(TIME_COLUMN_W)),
                text("Commit message")
                    .font(theme::UI_FONT_MEDIUM)
                    .size(11)
                    .color(role::SECONDARY_LABEL)
                    .width(Length::Fill),
            ]
            .spacing(8),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(glass::header_bar_style);

        let row_divider = || {
            container(space::Space::new().width(Length::Fill).height(1))
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(glass::hairline_style)
        };

        let list_rows = rows
            .iter()
            .zip(commit_keys(rows))
            .enumerate()
            .map(|(index, (item, key))| {
                let time = format_commit_time(&item.iso_timestamp);
                Row {
                    key,
                    cells: vec![
                        Cell {
                            text: item.date.clone(),
                            font: theme::MONO_FONT,
                            size: 12.0,
                            color: role::LABEL,
                            width: Length::Fixed(DATE_COLUMN_W),
                            wrap: false,
                        },
                        Cell {
                            text: time.to_string(),
                            font: theme::MONO_FONT,
                            size: 12.0,
                            color: role::SECONDARY_LABEL,
                            width: Length::Fixed(TIME_COLUMN_W),
                            wrap: false,
                        },
                        Cell {
                            text: item.message.clone(),
                            font: theme::MONO_FONT,
                            size: 12.0,
                            color: role::LABEL,
                            width: Length::Fill,
                            wrap: true,
                        },
                    ],
                    ticked: props.ticks.map(|ticks| ticks.row(index)),
                }
            })
            .collect();

        let table_card = container(
            column![
                table_header,
                row_divider(),
                screen_ticked_list(list_rows, Look::Table),
            ]
            .spacing(0)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .clip(true)
        .style(glass::sub_card_style);

        let mut preview_col = column![table_card].spacing(8).width(Length::Fill);
        if let Some(caption) = truncated_caption {
            preview_col = preview_col.push(text(caption).size(11).color(role::SECONDARY_LABEL));
        }
        preview_col = preview_col.push(
            text(tf!(
                    "Nhấn 'Tạo {} commit (Local)' ở cột bên phải để ghi vào repo cục bộ, hoặc '← Sửa nháp' để chỉnh lại trên biểu đồ.", preview.total_commits;
                    "Press 'Create {} (local)' on the right to write to the local repo, or '← Edit draft' to change it on the graph.", lang::plural(preview.total_commits, "commit")
                ))
            .size(11)
            .color(role::SECONDARY_LABEL),
        );
        blocks.push(preview_col.into());
    } else if !props.planned_entries_empty {
        blocks.push(sub_card(
            text(tf!(
                    "Nhấn 'Xem trước {} commit →' ở cột bên phải (hoặc 'Tải lại preview') để xem danh sách dry-run trước khi tạo.", props.planned_commit_total;
                    "Press 'Preview {} →' on the right (or 'Reload preview') to see the dry-run list first.", lang::plural(props.planned_commit_total, "commit")
                ))
            .size(12)
            .color(role::SECONDARY_LABEL),
        ));
    } else if props.ahead_count == 0 {
        blocks.push(sub_card(
            text(t!(
                "Chưa có ô nháp hợp lệ cho năm đang chọn — hãy tô trên biểu đồ hoặc dùng Auto-fill ở Bước 3.",
                "No valid draft for the selected year — paint on the graph or use Auto-fill in Step 3."
            ))
                .size(12)
                .color(role::SECONDARY_LABEL),
        ));
    }

    blocks
}

/// Step 4's inspector body: preview and schedule tools, the undo hold and the guards.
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
    let mut reload_preview_btn = pressable(
        row![
            icons::icon(IconKind::Refresh, 14.0, role::SECONDARY_LABEL),
            text(t!("Tải lại preview", "Reload preview"))
                .font(theme::UI_FONT_MEDIUM)
                .size(11),
        ]
        .spacing(6)
        .height(Length::Fill)
        .align_y(Alignment::Center),
        ButtonKind::Secondary,
        None,
    )
    .width(Length::Fill)
    .height(Length::Fixed(28.0))
    .padding([0, 12]);
    if gating.can_preview {
        reload_preview_btn = reload_preview_btn.on_press(props.on_generate_preview);
    }

    let schedule_chevron = if props.schedule_expanded {
        IconKind::ChevronUp
    } else {
        IconKind::ChevronDown
    };
    let schedule_toggle_btn = pressable(
        row![
            icons::icon(IconKind::Schedule, 14.0, role::SECONDARY_LABEL),
            text(tf!(
                    "Khung giờ & mẫu ({}:00–{}:00)",
                    "Hours & templates ({}:00–{}:00)", props.saved_start_hour, props.saved_end_hour
                ))
            .font(theme::UI_FONT_MEDIUM)
            .size(11),
            icons::icon(schedule_chevron, 14.0, role::SECONDARY_LABEL),
        ]
        .spacing(6)
        .height(Length::Fill)
        .align_y(Alignment::Center),
        ButtonKind::Secondary,
        None,
    )
    .width(Length::Fill)
    .height(Length::Fixed(28.0))
    .padding([0, 12])
    .on_press(props.on_toggle_schedule);

    let undo_btn = hold_confirm_button(
        HoldConfirmButton::new(
            props.undo_hold,
            t!("Giữ để Undo", "Hold to undo"),
            t!("Đang giữ Undo…", "Holding to undo…"),
            props.on_undo_hold_start,
            props.on_undo_hold_cancel,
        )
        .tone(HoldTone::Danger)
        .height(28.0)
        .ghost(true)
        .icon(Some(IconKind::Undo))
        .disabled(!gating.can_undo),
        Length::Fill,
    );

    let mut blocks: Vec<Element<'a, Message>> = Vec::new();
    if let Some(preview) = props.preview {
        blocks.push(status_pill(
            preview_badge_text(
                preview.total_commits,
                preview.threshold,
                preview.exceeds_safe_threshold,
            ),
            if preview.exceeds_safe_threshold {
                role::WARNING
            } else {
                role::SUCCESS
            },
        ));
    }
    blocks.push(
        column![reload_preview_btn, schedule_toggle_btn, undo_btn]
            .spacing(8)
            .into(),
    );

    if let Some(warning) = repo_health_warning(props.repo_status, props.repo_ready, props.email_mismatch) {
        blocks.push(
            container(
                column![
                    text(warning)
                        .size(12)
                        .color(role::WARNING)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    pressable(text(t!("Mở Bước 2 →", "Open Step 2 →")).size(11), ButtonKind::Secondary, None)
                        .padding([4, 10])
                        .width(Length::Fill)
                        .on_press((props.on_select_step)(StepId::Repo)),
                ]
                .spacing(8),
            )
            .padding([8, 10])
            .width(Length::Fill)
            .style(glass::banner_style(role::WARNING))
            .into(),
        );
    }

    if props.status_unconfirmed {
        let (reload_label, reload_enabled) =
            reload_status_button_state(props.busy, props.reloading_status);
        let mut reload_btn = pressable(text(reload_label).size(11), ButtonKind::Secondary, None)
            .padding([5, 10])
            .width(Length::Fill);
        if reload_enabled {
            reload_btn = reload_btn.on_press(props.on_reload_status);
        }
        blocks.push(
            container(
                column![
                    text(t!(
                        "Trạng thái repo chưa được xác nhận sau lỗi thao tác gần nhất — hãy tải lại trạng thái trước khi tạo/hoàn tác commit.",
                        "The repo status is not confirmed since the last operation failed — reload the status before creating or undoing commits."
                    ))
                        .size(12)
                        .color(role::WARNING)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    reload_btn,
                ]
                .spacing(8),
            )
            .padding([8, 10])
            .width(Length::Fill)
            .style(glass::banner_style(role::WARNING))
            .into(),
        );
    }

    if let Some(preview) = props.preview {
        if preview.exceeds_safe_threshold {
            let confirm_box = container(
                check(
                    props.confirmed_large_batch,
                    t!(
                        "Xác nhận tạo đợt lớn hơn 500 commit cục bộ",
                        "Yes, create a batch of more than 500 local commits"
                    ),
                    Some((props.on_toggle_large_batch_confirm)(!props.confirmed_large_batch)),
                )
                .size(15.0)
                .text_size(11.0)
                .font(theme::UI_FONT_MEDIUM)
                .style(theme::warning_confirm_checkbox_style),
            )
            .padding([6, 12])
            .style(|theme| {
                let s = glass::sub_card_style(theme);
                container::Style {
                    border: Border {
                        color: role::WARNING.scale_alpha(tokens::BANNER_BORDER_ALPHA),
                        width: 1.0,
                        radius: radii::CONTROL.into(),
                    },
                    ..s
                }
            });

            blocks.push(
                container(
                    column![
                        row![
                            icons::icon(IconKind::WarningTriangle, 20.0, role::WARNING),
                            column![
                                text(tf!(
                                        "Đợt tạo lớn ({} commits) vượt ngưỡng an toàn {}",
                                        "This large batch ({} commits) is above the safe limit of {}", preview.total_commits, preview.threshold
                                    ))
                                .font(theme::UI_FONT_SEMIBOLD)
                                .size(12)
                                .color(role::WARNING)
                                .wrapping(text::Wrapping::WordOrGlyph),
                                text(tf!(
                                        "Tick ô bên dưới để mở khóa nút Tạo {} commits (Local) ở cuối cột này.",
                                        "Tick the box below to unlock 'Create {} commits (local)' at the end of this column.", preview.total_commits
                                    ))
                                .size(12)
                                .color(role::LABEL)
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
                    .spacing(8),
                )
                .padding([8, 12])
                .width(Length::Fill)
                .style(glass::banner_style(role::WARNING))
                .into(),
            );
        }

    }

    if props.preview.is_none() && props.ahead_count > 0 {
        blocks.push(sub_card(
            column![
                text(t!("Lệnh kiểm tra thủ công (terminal)", "Commands to check by hand (terminal)"))
                    .size(12)
                    .color(role::LABEL),
                container(
                    column![
                        text("git status")
                            .font(theme::MONO_FONT)
                            .size(11)
                            .color(role::SECONDARY_LABEL),
                        text("git log -n 5 --oneline")
                            .font(theme::MONO_FONT)
                            .size(11)
                            .color(role::SECONDARY_LABEL),
                        text("git push -u origin main")
                            .font(theme::MONO_FONT)
                            .size(11)
                            .color(role::SECONDARY_LABEL),
                    ]
                    .spacing(3),
                )
                .padding([8, 10])
                .width(Length::Fill)
                .style(glass::elevated_panel_style),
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
    use crate::theme::role;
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
    fn a_commit_is_known_by_its_second_and_its_number_among_the_equal_ones() {
        let commit = |date: &str, time: &str, message: &str| PlannedCommit {
            date: date.to_string(),
            iso_timestamp: format!("{date}T{time}+07:00"),
            unix_seconds: 0,
            tz_offset_no_colon: "+0700".to_string(),
            message: message.to_string(),
        };
        let first = commit("2026-01-10", "10:00:00", "a");
        let twin = commit("2026-01-10", "10:00:00", "b");
        let later = commit("2026-01-10", "10:00:01", "a");
        let next_day = commit("2026-01-11", "10:00:00", "a");
        let keys = commit_keys(&[first.clone(), twin.clone(), later.clone(), next_day.clone()]);
        let distinct: std::collections::HashSet<u64> = keys.iter().copied().collect();
        assert_eq!(distinct.len(), 4, "{keys:?}");
        // Neither the words nor what else is in the list change a commit's key.
        let reworded = commit("2026-01-10", "10:00:00", "other words");
        assert_eq!(commit_keys(&[reworded, later, next_day]), [keys[0], keys[2], keys[3]]);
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
        let _ = role::WARNING;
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

    /// Blocks of the detail area with no preview, no draft cell and `ahead_count` unpushed.
    fn empty_draft_detail_blocks(ahead_count: u32) -> usize {
        let undo_hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let editor = text_editor::Content::new();
        // Bound to a local so the blocks drop before the values they borrow.
        let blocks = commits_detail(StepCommitsProps {
            config_loaded: true,
            busy: false,
            status_unconfirmed: false,
            reloading_status: false,
            repo_ready: true,
            email_mismatch: false,
            lock_unverified: false,
            planned_entries_empty: true,
            planned_commit_total: 0,
            repo_status: None,
            preview: None,
            confirmed_large_batch: false,
            undo_hold: &undo_hold,
            ahead_count,
            schedule_expanded: false,
            saved_start_hour: 9,
            saved_end_hour: 22,
            saved_template_count: 1,
            schedule_start_text: "9".to_string(),
            schedule_end_text: "22".to_string(),
            schedule_templates_text: String::new(),
            schedule_templates_editor: &editor,
            on_select_step: |_| (),
            on_reload_status: (),
            on_generate_preview: (),
            on_toggle_large_batch_confirm: |_| (),
            on_undo_hold_start: (),
            on_undo_hold_cancel: (),
            on_toggle_schedule: (),
            on_schedule_start_input: |_| (),
            on_schedule_end_input: |_| (),
            on_schedule_templates_action: |_| (),
            on_save_schedule: (),
            stagger: Stagger::settled(),
            ticks: None,
        });
        blocks.len()
    }

    #[test]
    fn commits_detail_hides_the_paint_hint_while_commits_await_push() {
        // The only block possible here is the "no draft cells" hint.
        assert_eq!(empty_draft_detail_blocks(0), 1);
        assert_eq!(empty_draft_detail_blocks(3), 0);
    }

    #[test]
    fn step_commits_has_no_push_hold_while_commits_await_push() {
        use crate::views::guide_zone::overlay_harness;
        use iced::Size;

        #[derive(Debug, Clone, PartialEq)]
        enum Hit {
            PushHold,
            Other,
        }

        let undo_hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        let editor = text_editor::Content::new();
        let status = sample_repo_status(true, false);

        let view = step_commits(StepCommitsProps {
            config_loaded: true,
            busy: false,
            status_unconfirmed: false,
            reloading_status: false,
            repo_ready: true,
            email_mismatch: false,
            lock_unverified: false,
            planned_entries_empty: true,
            planned_commit_total: 0,
            repo_status: Some(&status),
            preview: None,
            confirmed_large_batch: false,
            undo_hold: &undo_hold,
            ahead_count: 3,
            schedule_expanded: false,
            saved_start_hour: 9,
            saved_end_hour: 22,
            saved_template_count: 1,
            schedule_start_text: "9".to_string(),
            schedule_end_text: "22".to_string(),
            schedule_templates_text: String::new(),
            schedule_templates_editor: &editor,
            on_select_step: |_| Hit::Other,
            on_reload_status: Hit::Other,
            on_generate_preview: Hit::Other,
            on_toggle_large_batch_confirm: |_| Hit::Other,
            on_undo_hold_start: Hit::Other,
            on_undo_hold_cancel: Hit::Other,
            on_toggle_schedule: Hit::Other,
            on_schedule_start_input: |_| Hit::Other,
            on_schedule_end_input: |_| Hit::Other,
            on_schedule_templates_action: |_| Hit::Other,
            on_save_schedule: Hit::Other,
            stagger: Stagger::settled(),
            ticks: None,
        });

        let hits = overlay_harness::click_each(
            view,
            Size::new(280.0, 900.0),
            overlay_harness::grid(0..280, 0..900),
        );
        assert!(!hits.is_empty(), "the body still has its tools");
        assert!(!hits.contains(&Hit::PushHold), "Step 4 offers no push");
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
            ToggleSchedule,
            StartInput(String),
            EndInput(String),
            TemplatesAction(text_editor::Action),
            SaveSchedule,
        }

        let undo_hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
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
            ticks: None,
        });

        // The tools lead the inspector body.
        let header_points = overlay_harness::grid(0..280, 0..160);
        let hits = overlay_harness::click_each(view, Size::new(280.0, 500.0), header_points);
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
            ToggleSchedule,
            StartInput(String),
            EndInput(String),
            TemplatesAction(text_editor::Action),
            SaveSchedule,
        }

        let undo_hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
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
            ticks: None,
        });

        // Inspector width: the confirmation sits under the warning, at the callout's left edge.
        let hits = overlay_harness::click_each(
            view,
            Size::new(280.0, 900.0),
            overlay_harness::grid(0..280, 0..900),
        );
        assert!(hits.contains(&TestMsg::ToggleLargeBatch(true)), "got {hits:?}");
    }
}
