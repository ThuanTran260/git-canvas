use git_canvas_core::draft::is_batch_pushed;
use git_canvas_core::models::{PushRepoResponse, RepoStatus};
use git_canvas_core::workflow::StepId;
use iced::widget::{button, column, container, row, space, svg, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Theme};

use crate::icons;
use crate::theme::{self, colors, radii, tokens};
use crate::views::steps::step_commits::reload_status_button_state;
use crate::views::steps::{status_pill, sub_card, Stagger};
use crate::widgets::hold_button::{hold_confirm_button, HoldConfirmButton, HoldConfirmState, HoldTone};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushCheckState {
    Ok,
    Warning,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushCheckItem {
    pub title: &'static str,
    pub detail: String,
    pub state: PushCheckState,
}

pub fn build_push_checklist(status: Option<&RepoStatus>, just_pushed: bool) -> Vec<PushCheckItem> {
    // A repository refused by the config allowlist is treated as unusable for every check.
    let status = status.filter(|s| s.unsafe_config_key.is_none());
    let is_git_repo = status.is_some_and(|s| s.is_git_repo);

    let item1 = if let Some(s) = status.filter(|s| s.is_git_repo && !s.is_detached_head) {
        if let Some(ref branch) = s.branch {
            PushCheckItem {
                title: "Repo đã khởi tạo & nhánh hợp lệ",
                detail: format!("Nhánh hiện tại: {branch}"),
                state: PushCheckState::Ok,
            }
        } else {
            PushCheckItem {
                title: "Repo đã khởi tạo & nhánh hợp lệ",
                detail: "Chưa xác định được tên nhánh hợp lệ".to_string(),
                state: PushCheckState::Blocked,
            }
        }
    } else if status.is_some_and(|s| s.is_git_repo && s.is_detached_head) {
        PushCheckItem {
            title: "Repo đã khởi tạo & nhánh hợp lệ",
            detail: "Repository đang ở trạng thái HEAD rời".to_string(),
            state: PushCheckState::Blocked,
        }
    } else {
        PushCheckItem {
            title: "Repo đã khởi tạo & nhánh hợp lệ",
            detail: "Thư mục đích chưa được khởi tạo git repository".to_string(),
            state: PushCheckState::Blocked,
        }
    };

    let item2 = if status.is_some_and(|s| s.is_git_repo && s.is_working_tree_clean) {
        PushCheckItem {
            title: "Working tree sạch",
            detail: "Không có tệp sửa đổi hoặc untracked ngoài ý muốn".to_string(),
            state: PushCheckState::Ok,
        }
    } else if is_git_repo {
        PushCheckItem {
            title: "Working tree sạch",
            detail: "Working tree đang có thay đổi chưa dọn sạch".to_string(),
            state: PushCheckState::Blocked,
        }
    } else {
        PushCheckItem {
            title: "Working tree sạch",
            detail: "Chưa có git repository để kiểm tra working tree".to_string(),
            state: PushCheckState::Blocked,
        }
    };

    let item3 = if let Some(remote) = status
        .filter(|s| s.is_git_repo)
        .and_then(|s| s.remote_url.as_deref())
    {
        let label = status
            .and_then(|s| s.remote_repo_label.as_deref())
            .unwrap_or(remote);
        PushCheckItem {
            title: "Đã gắn Remote Origin",
            detail: format!("origin → {label}"),
            state: PushCheckState::Ok,
        }
    } else {
        PushCheckItem {
            title: "Đã gắn Remote Origin",
            detail: "Chưa cấu hình remote origin cho repository".to_string(),
            state: PushCheckState::Blocked,
        }
    };

    let item4 = if !is_git_repo {
        PushCheckItem {
            title: "Commit chờ push",
            detail: "Chưa có commit nào sẵn sàng để push".to_string(),
            state: PushCheckState::Blocked,
        }
    } else {
        let ahead_count = status.map_or(0, |s| s.ahead_count);
        if ahead_count > 0 {
            PushCheckItem {
                title: "Commit chờ push",
                detail: format!("Sẵn sàng push {ahead_count} commit lên GitHub"),
                state: PushCheckState::Ok,
            }
        } else if just_pushed || is_batch_pushed(status) {
            PushCheckItem {
                title: "Commit chờ push",
                detail: "Đã đồng bộ toàn bộ commit lên GitHub".to_string(),
                state: PushCheckState::Ok,
            }
        } else {
            PushCheckItem {
                title: "Commit chờ push",
                detail: "Chưa có commit mới chờ push (tạo ở Bước 4)".to_string(),
                state: PushCheckState::Warning,
            }
        }
    };

    vec![item1, item2, item3, item4]
}

pub fn passed_check_count(status: Option<&RepoStatus>, just_pushed: bool) -> usize {
    build_push_checklist(status, just_pushed)
        .iter()
        .filter(|item| item.state == PushCheckState::Ok)
        .count()
}

pub fn checklist_title(passed: usize) -> String {
    format!("Kiểm tra an toàn 4 lớp · {passed}/4 đạt")
}

pub fn push_ready_line(ahead_count: u32, branch: Option<&str>) -> String {
    match branch {
        Some(branch) => format!("{ahead_count} commit sẵn sàng push lên origin/{branch}"),
        None => format!("{ahead_count} commit sẵn sàng push lên origin"),
    }
}

/// The single push hold button shared by Steps 4 and 5; both send the same
/// hold messages, so the app's `can_push_now` guard covers either entry point.
pub fn push_hold_button<'a, Message: Clone + 'a>(
    state: &HoldConfirmState,
    on_start: Message,
    on_cancel: Message,
    disabled: bool,
) -> Element<'a, Message> {
    hold_confirm_button(
        HoldConfirmButton::new(state, "Giữ để Push", "Đang xác nhận Push…", on_start, on_cancel)
            .tone(HoldTone::Primary)
            .height(34.0)
            .icon(Some(icons::cloud_upload_handle()))
            .disabled(disabled),
        Length::Shrink,
    )
}

/// Green card used for "Push hoàn tất" and the Step 4 commits-waiting banner.
pub fn success_card_style(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgba8(0x23, 0x86, 0x36, 0.14))),
        border: Border {
            color: colors::ACCENT_GREEN.scale_alpha(tokens::BANNER_BORDER_ALPHA),
            width: 1.0,
            radius: 8.0.into(),
        },
        snap: true,
        ..container::Style::default()
    }
}

pub fn can_push_repo(status: Option<&RepoStatus>) -> bool {
    status.is_some_and(|s| {
        s.is_git_repo
            && !s.is_detached_head
            && s.is_working_tree_clean
            && s.remote_url.is_some()
            && s.ahead_count > 0
    })
}

/// Push gating on top of the repo checks: a status left unconfirmed by a failed
/// operation must be reloaded before anything is pushed.
pub fn can_push_now(status: Option<&RepoStatus>, status_unconfirmed: bool) -> bool {
    !status_unconfirmed && can_push_repo(status)
}

pub struct StepPushProps<'a, Message> {
    pub busy: bool,
    pub status_unconfirmed: bool,
    pub reloading_status: bool,
    pub repo_status: Option<&'a RepoStatus>,
    pub just_pushed: bool,
    pub last_push_summary: Option<&'a PushRepoResponse>,
    pub action_hold: &'a HoldConfirmState,
    pub on_action_hold_start: Message,
    pub on_action_hold_cancel: Message,
    pub on_select_step: fn(StepId) -> Message,
    pub on_refetch_after_push: Message,
    pub on_reload_status: Message,
    pub stagger: Stagger,
}

fn check_row<'a, Message: 'a>(item: &PushCheckItem) -> Element<'a, Message> {
    let (accent, badge) = match item.state {
        PushCheckState::Ok => (colors::ACCENT_GREEN, "OK"),
        PushCheckState::Warning => (colors::WARNING, "Chờ"),
        PushCheckState::Blocked => (colors::DANGER, "Chặn"),
    };

    let icon_el: Element<'a, Message> = if item.state == PushCheckState::Ok {
        svg(icons::check_handle())
            .width(14)
            .height(14)
            .style(move |_, _| svg::Style {
                color: Some(accent),
            })
            .into()
    } else {
        svg(icons::alert_handle())
            .width(14)
            .height(14)
            .style(move |_, _| svg::Style {
                color: Some(accent),
            })
            .into()
    };

    row![
        icon_el,
        column![
            text(item.title)
                .font(theme::UI_FONT_MEDIUM)
                .size(11)
                .color(colors::TEXT_PRIMARY)
                .wrapping(text::Wrapping::WordOrGlyph),
            text(item.detail.clone())
                .font(theme::MONO_FONT_MEDIUM)
                .size(11)
                .color(colors::TEXT_MUTED)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(2)
        .width(Length::Fill),
        status_pill(badge, accent),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

pub fn checklist_grid_rows(items: &[PushCheckItem]) -> Vec<&[PushCheckItem]> {
    items.chunks(2).collect()
}

fn check_card<'a, Message: 'a>(item: &PushCheckItem) -> Element<'a, Message> {
    container(check_row(item))
        .padding([10, 12])
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BG_SURFACE)),
            border: Border {
                color: colors::BORDER,
                width: 1.0,
                radius: radii::CONTROL.into(),
            },
            snap: true,
            ..container::Style::default()
        })
        .into()
}

pub fn step_push<'a, Message: Clone + 'a>(props: StepPushProps<'a, Message>) -> Element<'a, Message> {
    let checklist = build_push_checklist(props.repo_status, props.just_pushed);
    let can_push = can_push_now(props.repo_status, props.status_unconfirmed);
    let is_git_repo = props.repo_status.is_some_and(|s| s.is_git_repo);
    let has_remote = props
        .repo_status
        .and_then(|s| s.remote_url.as_ref())
        .is_some();

    let stagger = props.stagger;
    let ahead_count = props.repo_status.map_or(0, |s| s.ahead_count);
    let branch_name = props.repo_status.and_then(|s| s.branch.as_deref());
    let mut header_row = row![text("Bước 5 — Push lên GitHub")
        .font(theme::UI_FONT_SEMIBOLD)
        .size(15)
        .color(colors::TEXT_PRIMARY.scale_alpha(stagger.alpha(0)))]
    .spacing(10)
    .align_y(Alignment::Center);
    if ahead_count > 0 && !props.just_pushed {
        let branch_label = branch_name.unwrap_or("main");
        header_row = header_row.push(status_pill(
            format!("origin/{branch_label} · {ahead_count} commit chờ đẩy"),
            colors::ACCENT_BLUE,
        ));
    }

    let mut blocks: Vec<Element<'a, Message>> = vec![header_row.wrap().vertical_spacing(6).into()];

    // The push action leads; the checklist below explains why it is enabled or not.
    let action_title = if ahead_count > 0 && !props.just_pushed {
        push_ready_line(ahead_count, branch_name)
    } else {
        "Đẩy commit lên remote origin".to_string()
    };
    let push_btn = push_hold_button(
        props.action_hold,
        props.on_action_hold_start,
        props.on_action_hold_cancel,
        props.busy || !can_push,
    );
    blocks.push(sub_card(
        row![
            column![
                text(action_title)
                    .font(theme::UI_FONT_SEMIBOLD)
                    .size(12)
                    .color(colors::TEXT_PRIMARY)
                    .wrapping(text::Wrapping::WordOrGlyph),
                text("Giữ nút 1.1 giây để xác nhận push an toàn (không dùng force).")
                    .size(12)
                    .color(colors::TEXT_MUTED)
                    .wrapping(text::Wrapping::WordOrGlyph),
            ]
            .spacing(2)
            .width(Length::Fill),
            push_btn,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    ));

    let passed = passed_check_count(props.repo_status, props.just_pushed);
    let checklist_header = column![
        row![
            text(checklist_title(passed))
                .font(theme::UI_FONT_SEMIBOLD)
                .size(12)
                .color(colors::TEXT_PRIMARY)
                .width(Length::Fill),
            text("Non-fast-forward blocked")
                .font(theme::MONO_FONT_MEDIUM)
                .size(11)
                .color(if passed == 4 {
                    colors::ACCENT_GREEN
                } else {
                    colors::TEXT_MUTED
                }),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        container(space::Space::new().width(Length::Fill).height(1))
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(|_| container::Style {
                background: Some(Background::Color(colors::BORDER)),
                ..container::Style::default()
            }),
    ]
    .spacing(6);
    let mut checklist_col = column![checklist_header].spacing(8);
    for pair in checklist_grid_rows(&checklist) {
        let mut grid_row = row![].spacing(8).width(Length::Fill);
        for item in pair {
            grid_row = grid_row.push(check_card(item));
        }
        checklist_col = checklist_col.push(grid_row);
    }
    blocks.push(sub_card(checklist_col));

    if !is_git_repo || !has_remote {
        blocks.push(
            container(
                row![
                    text("Chưa đủ điều kiện push: cần khởi tạo repo và gắn Origin ở Bước 2.")
                        .size(12)
                        .color(colors::WARNING)
                        .width(Length::Fill)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    button(text("Tới Bước 2 →").size(11))
                        .padding([5, 10])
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
            row![
                text("Trạng thái repo chưa được xác nhận sau lỗi thao tác gần nhất — hãy tải lại trạng thái trước khi push.")
                    .size(12)
                    .color(colors::WARNING)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
                reload_btn,
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        );
    }

    if props.just_pushed {
        let summary_text = match props.last_push_summary {
            Some(summary) => format!(
                "Đã push {} commit lên {} (nhánh {}).",
                summary.pushed_commit_count,
                summary.remote_repo_label.as_deref().unwrap_or("origin"),
                summary.pushed_branch
            ),
            None => "Đã đồng bộ commit lên GitHub thành công.".to_string(),
        };

        blocks.push(
            container(
                row![
                    svg(icons::check_handle())
                        .width(16)
                        .height(16)
                        .style(|_, _| svg::Style {
                            color: Some(colors::ACCENT_GREEN),
                        }),
                    column![
                        text("Push hoàn tất")
                            .size(13)
                            .color(colors::ACCENT_GREEN),
                        text(summary_text)
                            .size(12)
                            .color(colors::TEXT_PRIMARY)
                            .wrapping(text::Wrapping::WordOrGlyph),
                        text("GitHub có thể mất vài phút để cập nhật biểu đồ contribution.")
                            .size(12)
                            .color(colors::TEXT_MUTED)
                            .wrapping(text::Wrapping::WordOrGlyph),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    button(text("Làm mới biểu đồ").size(12))
                        .padding([6, 12])
                        .style(theme::primary_button_style)
                        .on_press(props.on_refetch_after_push),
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

    fn status_with(
        is_git_repo: bool,
        clean: bool,
        remote: Option<&str>,
        ahead_count: u32,
        has_upstream: bool,
    ) -> RepoStatus {
        RepoStatus {
            repo_path: r"E:\Repo".to_string(),
            exists: true,
            is_git_repo,
            branch: is_git_repo.then(|| "main".to_string()),
            is_detached_head: false,
            head_sha: is_git_repo.then(|| "bbb".to_string()),
            author_name: "Octo".to_string(),
            author_email: "octo@example.com".to_string(),
            remote_url: remote.map(str::to_string),
            remote_repo_label: remote.map(|_| "octo/repo".to_string()),
            ahead_count,
            behind_count: 0,
            has_upstream,
            is_working_tree_clean: clean,
            tracked_file_count: 0,
            total_commit_count: ahead_count,
            unsafe_config_key: None,
            latest_batch: None,
        }
    }

    #[test]
    fn refused_repo_has_no_ok_checks() {
        let mut refused =
            status_with(true, true, Some("https://github.com/octo/repo.git"), 1, false);
        refused.unsafe_config_key = Some("filter.x.clean".to_string());
        let checklist = build_push_checklist(Some(&refused), false);
        assert!(checklist.iter().all(|item| item.state != PushCheckState::Ok));
    }

    #[test]
    fn push_ready_line_names_branch() {
        assert_eq!(
            push_ready_line(3, Some("main")),
            "3 commit sẵn sàng push lên origin/main"
        );
        assert_eq!(push_ready_line(3, None), "3 commit sẵn sàng push lên origin");
    }

    #[test]
    fn passed_check_count_counts_ok_rows() {
        let ready = status_with(true, true, Some("https://github.com/octo/repo.git"), 2, true);
        assert_eq!(passed_check_count(Some(&ready), false), 4);

        let dirty = status_with(true, false, Some("https://github.com/octo/repo.git"), 2, true);
        assert_eq!(passed_check_count(Some(&dirty), false), 3);
    }

    #[test]
    fn checklist_title_shows_passed_count() {
        assert_eq!(checklist_title(3), "Kiểm tra an toàn 4 lớp · 3/4 đạt");
    }

    #[test]
    fn push_gating_requires_confirmed_status() {
        let ahead = status_with(true, true, Some("https://github.com/octo/repo.git"), 2, true);
        assert!(can_push_now(Some(&ahead), false));
        assert!(!can_push_now(Some(&ahead), true));
    }

    #[test]
    fn checklist_non_git_repo_marks_working_tree_and_commits_not_ok() {
        let non_git = status_with(false, true, None, 0, false);
        let items = build_push_checklist(Some(&non_git), false);
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].state, PushCheckState::Blocked);
        assert_eq!(items[1].state, PushCheckState::Blocked);
        assert_eq!(items[2].state, PushCheckState::Blocked);
        assert_eq!(items[3].state, PushCheckState::Blocked);
        assert_eq!(items[3].detail, "Chưa có commit nào sẵn sàng để push");
        assert!(!can_push_repo(Some(&non_git)));
    }

    #[test]
    fn checklist_handles_ahead_just_pushed_and_idle_states() {
        let ahead_status = status_with(true, true, Some("https://github.com/octo/repo.git"), 5, true);
        let ahead_items = build_push_checklist(Some(&ahead_status), false);
        assert_eq!(ahead_items[3].state, PushCheckState::Ok);
        assert_eq!(
            ahead_items[3].detail,
            "Sẵn sàng push 5 commit lên GitHub"
        );
        assert!(can_push_repo(Some(&ahead_status)));

        let synced_status = status_with(true, true, Some("https://github.com/octo/repo.git"), 0, true);
        let pushed_items = build_push_checklist(Some(&synced_status), true);
        assert_eq!(pushed_items[3].state, PushCheckState::Ok);
        assert_eq!(
            pushed_items[3].detail,
            "Đã đồng bộ toàn bộ commit lên GitHub"
        );
        assert!(!can_push_repo(Some(&synced_status)));

        let idle_items = build_push_checklist(Some(&synced_status), false);
        assert_eq!(idle_items[3].state, PushCheckState::Warning);
        assert_eq!(
            idle_items[3].detail,
            "Chưa có commit mới chờ push (tạo ở Bước 4)"
        );
    }

    #[test]
    fn checklist_grid_rows_splits_four_items_into_two_by_two() {
        let status = status_with(true, true, Some("https://github.com/octo/repo.git"), 2, true);
        let items = build_push_checklist(Some(&status), false);
        let rows = checklist_grid_rows(&items);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].len(), 2);
        assert_eq!(rows[1].len(), 2);
        assert_eq!(rows[0][0].title, items[0].title);
        assert_eq!(rows[1][1].title, items[3].title);
    }
}
