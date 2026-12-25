use git_canvas_core::{lang, t, tf};
use git_canvas_core::draft::is_batch_pushed;
use git_canvas_core::models::{PushRepoResponse, RepoStatus};
use git_canvas_core::workflow::StepId;
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Color, Element, Length, Theme};

use crate::widgets::check_mark::check_mark_over;
use crate::widgets::notice::with_strip;
use crate::widgets::pressable::{pressable, ButtonKind};
use crate::glass;
use crate::icons::{self, IconKind};
use crate::theme::{self, role};
use crate::views::inspector::ACTION_H;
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
                title: t!("Repo đã khởi tạo & nhánh hợp lệ", "Repo initialised & valid branch"),
                detail: tf!("Nhánh hiện tại: {branch}", "Current branch: {branch}"),
                state: PushCheckState::Ok,
            }
        } else {
            PushCheckItem {
                title: t!("Repo đã khởi tạo & nhánh hợp lệ", "Repo initialised & valid branch"),
                detail: t!("Chưa xác định được tên nhánh hợp lệ", "No valid branch name was found").to_string(),
                state: PushCheckState::Blocked,
            }
        }
    } else if status.is_some_and(|s| s.is_git_repo && s.is_detached_head) {
        PushCheckItem {
            title: t!("Repo đã khởi tạo & nhánh hợp lệ", "Repo initialised & valid branch"),
            detail: t!("Repository đang ở trạng thái HEAD rời", "The repository has a detached HEAD").to_string(),
            state: PushCheckState::Blocked,
        }
    } else {
        PushCheckItem {
            title: t!("Repo đã khởi tạo & nhánh hợp lệ", "Repo initialised & valid branch"),
            detail: t!(
                "Thư mục đích chưa được khởi tạo git repository",
                "The target folder is not a git repository yet"
            ).to_string(),
            state: PushCheckState::Blocked,
        }
    };

    let item2 = if status.is_some_and(|s| s.is_git_repo && s.is_working_tree_clean) {
        PushCheckItem {
            title: t!("Working tree sạch", "Clean working tree"),
            detail: t!(
                "Không có tệp sửa đổi hoặc untracked ngoài ý muốn",
                "No unexpected modified or untracked files"
            ).to_string(),
            state: PushCheckState::Ok,
        }
    } else if is_git_repo {
        PushCheckItem {
            title: t!("Working tree sạch", "Clean working tree"),
            detail: t!(
                "Repo có file hoặc có thay đổi chưa commit",
                "The repository holds files or uncommitted changes"
            ).to_string(),
            state: PushCheckState::Blocked,
        }
    } else {
        PushCheckItem {
            title: t!("Working tree sạch", "Clean working tree"),
            detail: t!(
                "Chưa có git repository để kiểm tra working tree",
                "No git repository to check the working tree of"
            ).to_string(),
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
            title: t!("Đã gắn Remote Origin", "Remote origin is set"),
            detail: format!("origin → {label}"),
            state: PushCheckState::Ok,
        }
    } else {
        PushCheckItem {
            title: t!("Đã gắn Remote Origin", "Remote origin is set"),
            detail: t!(
                "Chưa cấu hình remote origin cho repository",
                "The repository has no remote origin"
            ).to_string(),
            state: PushCheckState::Blocked,
        }
    };

    let item4 = if !is_git_repo {
        PushCheckItem {
            title: t!("Commit chờ push", "Commits to push"),
            detail: t!("Chưa có commit nào sẵn sàng để push", "No commits are ready to push").to_string(),
            state: PushCheckState::Blocked,
        }
    } else {
        let ahead_count = status.map_or(0, |s| s.ahead_count);
        if ahead_count > 0 {
            PushCheckItem {
                title: t!("Commit chờ push", "Commits to push"),
                detail: tf!(
                    "Sẵn sàng push {ahead_count} commit lên GitHub";
                    "Ready to push {} to GitHub", lang::plural(ahead_count, "commit")
                ),
                state: PushCheckState::Ok,
            }
        } else if just_pushed || is_batch_pushed(status) {
            PushCheckItem {
                title: t!("Commit chờ push", "Commits to push"),
                detail: t!("Đã đồng bộ toàn bộ commit lên GitHub", "All commits are synced to GitHub").to_string(),
                state: PushCheckState::Ok,
            }
        } else {
            PushCheckItem {
                title: t!("Commit chờ push", "Commits to push"),
                detail: t!(
                    "Chưa có commit mới chờ push (tạo ở Bước 4)",
                    "No new commits to push (create them in Step 4)"
                ).to_string(),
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
    tf!("Kiểm tra an toàn 4 lớp · {passed}/4 đạt", "4 safety checks · {passed}/4 passed")
}

pub fn push_ready_line(ahead_count: u32, branch: Option<&str>) -> String {
    match branch {
        Some(branch) => tf!(
            "{ahead_count} commit sẵn sàng push lên origin/{branch}";
            "{} ready to push to origin/{branch}", lang::plural(ahead_count, "commit")
        ),
        None => tf!(
            "{ahead_count} commit sẵn sàng push lên origin";
            "{} ready to push to origin", lang::plural(ahead_count, "commit")
        ),
    }
}

/// Step 5's push hold in the action row, the only way to push; the app re-checks
/// `can_push_now` when the hold completes.
pub fn push_hold_button<'a, Message: Clone + 'a>(
    state: &HoldConfirmState,
    on_start: Message,
    on_cancel: Message,
    disabled: bool,
) -> Element<'a, Message> {
    hold_confirm_button(
        HoldConfirmButton::new(state, t!("Giữ để Push", "Hold to push"), t!("Đang xác nhận Push…", "Confirming the push…"), on_start, on_cancel)
            .tone(HoldTone::Primary)
            .height(ACTION_H)
            .icon(Some(IconKind::CloudUpload))
            .disabled(disabled),
        Length::Fill,
    )
}

/// Green card used for "Push hoàn tất".
pub fn success_card_style(theme: &Theme) -> container::Style {
    glass::success_card_style(theme)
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
    pub on_select_step: fn(StepId) -> Message,
    pub on_refetch_after_push: Message,
    pub on_reload_status: Message,
    pub stagger: Stagger,
}

/// The mark of a check: it draws its tick when the check turns good while on screen.
fn check_mark<'a, Message: 'a>(ok: bool, accent: Color, reduced_motion: bool) -> Element<'a, Message> {
    let kind = if ok { IconKind::Check } else { IconKind::Alert };
    check_mark_over(icons::icon(kind, 14.0, accent), ok, accent, reduced_motion)
}

fn check_row<'a, Message: 'a>(item: &PushCheckItem, reduced_motion: bool) -> Element<'a, Message> {
    let (accent, badge) = match item.state {
        PushCheckState::Ok => (role::SUCCESS, "OK"),
        PushCheckState::Warning => (role::WARNING, t!("Chờ", "Waiting")),
        PushCheckState::Blocked => (role::DANGER, t!("Chặn", "Blocked")),
    };

    let icon_el = check_mark(item.state == PushCheckState::Ok, accent, reduced_motion);

    row![
        icon_el,
        column![
            text(item.title)
                .font(theme::UI_FONT_MEDIUM)
                .size(11)
                .color(role::LABEL)
                .wrapping(text::Wrapping::WordOrGlyph),
            text(item.detail.clone())
                .font(theme::UI_FONT_MEDIUM)
                .size(11)
                .color(role::SECONDARY_LABEL)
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

fn check_card<'a, Message: 'a>(item: &PushCheckItem, reduced_motion: bool) -> Element<'a, Message> {
    container(check_row(item, reduced_motion))
        .padding([10, 12])
        .width(Length::Fill)
        .style(glass::elevated_panel_style)
        .into()
}

/// Step 5's detail area: the four safety checks, two to a row.
pub fn push_detail<'a, Message: 'a>(
    status: Option<&RepoStatus>,
    just_pushed: bool,
    reduced_motion: bool,
) -> Vec<Element<'a, Message>> {
    let checklist = build_push_checklist(status, just_pushed);
    let passed = passed_check_count(status, just_pushed);
    let checklist_header = column![
        row![
            text(checklist_title(passed))
                .font(theme::UI_FONT_SEMIBOLD)
                .size(12)
                .color(role::LABEL)
                .width(Length::Fill),
            text("Non-fast-forward blocked")
                .font(theme::UI_FONT_MEDIUM)
                .size(11)
                .color(if passed == 4 {
                    role::SUCCESS
                } else {
                    role::SECONDARY_LABEL
                }),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        container(space::Space::new().width(Length::Fill).height(1))
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(glass::hairline_style),
    ]
    .spacing(6);
    let mut checklist_col = column![checklist_header].spacing(8);
    for pair in checklist_grid_rows(&checklist) {
        let mut grid_row = row![].spacing(8).width(Length::Fill);
        for item in pair {
            grid_row = grid_row.push(check_card(item, reduced_motion));
        }
        checklist_col = checklist_col.push(grid_row);
    }
    vec![sub_card(checklist_col)]
}

/// Step 5's inspector body: what is about to be pushed and anything standing in the way.
/// The push itself is the hold in the action row.
pub fn step_push<'a, Message: Clone + 'a>(props: StepPushProps<'a, Message>) -> Element<'a, Message> {
    let is_git_repo = props.repo_status.is_some_and(|s| s.is_git_repo);
    let has_remote = props
        .repo_status
        .and_then(|s| s.remote_url.as_ref())
        .is_some();

    let stagger = props.stagger;
    let ahead_count = props.repo_status.map_or(0, |s| s.ahead_count);
    let branch_name = props.repo_status.and_then(|s| s.branch.as_deref());

    let action_title = if ahead_count > 0 && !props.just_pushed {
        push_ready_line(ahead_count, branch_name)
    } else {
        t!("Đẩy commit lên remote origin", "Push commits to the remote origin").to_string()
    };
    let title: Element<'a, Message> = text(action_title)
        .font(theme::UI_FONT_SEMIBOLD)
        .size(12)
        .color(role::LABEL)
        .wrapping(text::Wrapping::WordOrGlyph)
        .into();

    // The strips below come and go: each opens its place under all that stands above it.
    // Each strip takes the next free entrance slot.
    let not_ready = !is_git_repo || !has_remote;
    let unconfirmed_slot = 1 + usize::from(not_ready);
    let pushed_slot = unconfirmed_slot + usize::from(props.status_unconfirmed);
    let select_step = props.on_select_step;
    let blocks: Element<'a, Message> = with_strip(
        stagger.block(0, title),
        not_ready.then_some(()),
        10.0,
        move |(), alpha| stagger.block(1, not_ready_strip(select_step(StepId::Repo), alpha)),
    )
    .into();

    let (reload_label, reload_enabled) =
        reload_status_button_state(props.busy, props.reloading_status);
    let on_reload = props.on_reload_status;
    let blocks: Element<'a, Message> = with_strip(
        blocks,
        props.status_unconfirmed.then_some(()),
        10.0,
        move |(), alpha| {
            let reload = reload_enabled.then(|| on_reload.clone());
            stagger.block(unconfirmed_slot, unconfirmed_strip(reload_label, reload, alpha))
        },
    )
    .into();

    let summary_text = props.just_pushed.then(|| {
        match props.last_push_summary {
            Some(summary) => tf!(
                    "Đã push {} commit lên {} (nhánh {}).", summary.pushed_commit_count, summary.remote_repo_label.as_deref().unwrap_or("origin"), summary.pushed_branch;
                    "Pushed {} to {} (branch {}).", lang::plural(summary.pushed_commit_count, "commit"), summary.remote_repo_label.as_deref().unwrap_or("origin"), summary.pushed_branch
                ),
            None => t!("Đã đồng bộ commit lên GitHub thành công.", "The commits were synced to GitHub.").to_string(),
        }
    });
    let refetch = props.on_refetch_after_push;
    with_strip(blocks, summary_text, 10.0, move |summary, alpha| {
        stagger.block(pushed_slot, success_strip(summary.clone(), refetch.clone(), alpha))
    })
    .into()
}

/// Step 2 is not done yet, at `alpha`.
fn not_ready_strip<'a, Message: Clone + 'a>(
    to_repo: Message,
    alpha: f32,
) -> Element<'a, Message> {
    container(
        column![
            text(t!(
                "Chưa đủ điều kiện push: cần khởi tạo repo và gắn Origin ở Bước 2.",
                "Not ready to push: create the repo and set its origin in Step 2."
            ))
                .size(12)
                .color(role::WARNING.scale_alpha(alpha))
                .wrapping(text::Wrapping::WordOrGlyph),
            pressable(text(t!("Tới Bước 2 →", "Go to Step 2 →")).size(11), ButtonKind::Secondary, None)
                .opacity(alpha)
                .padding([5, 10])
                .width(Length::Fill)
                .on_press(to_repo),
        ]
        .spacing(8),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(move |theme| glass::faded(glass::banner_style(role::WARNING)(theme), alpha))
    .into()
}

/// The repo status needs reading again, at `alpha`; `reload` is `None` while that cannot be.
fn unconfirmed_strip<'a, Message: Clone + 'a>(
    label: &'static str,
    reload: Option<Message>,
    alpha: f32,
) -> Element<'a, Message> {
    let mut reload_btn = pressable(text(label).size(11), ButtonKind::Secondary, None)
        .opacity(alpha)
        .padding([5, 10])
        .width(Length::Fill);
    if let Some(reload) = reload {
        reload_btn = reload_btn.on_press(reload);
    }
    column![
        text(t!(
            "Trạng thái repo chưa được xác nhận sau lỗi thao tác gần nhất — hãy tải lại trạng thái trước khi push.",
            "The repo status is not confirmed since the last operation failed — reload the status before pushing."
        ))
            .size(12)
            .color(role::WARNING.scale_alpha(alpha))
            .wrapping(text::Wrapping::WordOrGlyph),
        reload_btn,
    ]
    .spacing(8)
    .into()
}

/// The result of a push, at `alpha`.
fn success_strip<'a, Message: Clone + 'a>(
    summary: String,
    refetch: Message,
    alpha: f32,
) -> Element<'a, Message> {
    container(
        column![
            row![
                icons::icon(IconKind::Check, 16.0, role::SUCCESS.scale_alpha(alpha)),
                text(t!("Push hoàn tất", "Push complete"))
                    .size(13)
                    .color(role::SUCCESS.scale_alpha(alpha)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(summary)
                .size(12)
                .color(role::LABEL.scale_alpha(alpha))
                .wrapping(text::Wrapping::WordOrGlyph),
            text(t!(
                "GitHub có thể mất vài phút để cập nhật biểu đồ contribution.",
                "GitHub may take a few minutes to update the contribution graph."
            ))
                .size(12)
                .color(role::SECONDARY_LABEL.scale_alpha(alpha))
                .wrapping(text::Wrapping::WordOrGlyph),
            pressable(text(t!("Làm mới biểu đồ", "Refresh graph")).size(12), ButtonKind::Secondary, None)
                .opacity(alpha)
                .padding([6, 12])
                .width(Length::Fill)
                .on_press(refetch),
        ]
        .spacing(6),
    )
    .padding(12)
    .width(Length::Fill)
    .style(move |theme| glass::faded(success_card_style(theme), alpha))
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
    fn a_strip_that_has_faded_out_leaves_nothing_to_see_buttons_included() {
        use crate::widgets::test_rig::Rig;

        let blank = || -> Element<'static, ()> { space::Space::new().into() };
        let strips: [fn(f32) -> Element<'static, ()>; 3] = [
            |alpha| not_ready_strip((), alpha),
            |alpha| unconfirmed_strip("Tải lại trạng thái", Some(()), alpha),
            |alpha| success_strip("Đã push 1 commit.".to_string(), (), alpha),
        ];
        let empty = Rig::new(320.0, 220.0).frame(0, blank());
        for (index, strip) in strips.into_iter().enumerate() {
            assert_ne!(Rig::new(320.0, 220.0).frame(0, strip(1.0)).pixels(), empty.pixels());
            let faded = Rig::new(320.0, 220.0).frame(0, strip(0.0));
            assert_eq!(faded.pixels(), empty.pixels(), "strip {index}");
        }
    }

    const MARK: f32 = 14.0;

    fn mark_frame(rig: &mut crate::widgets::test_rig::Rig, ms: u64, ok: bool, still: bool) -> (Vec<u8>, bool) {
        let shot = rig.frame(ms, check_mark::<()>(ok, role::SUCCESS, still));
        (shot.pixels().to_vec(), shot.asks)
    }

    #[test]
    fn a_check_that_turns_good_on_screen_draws_its_tick() {
        use crate::widgets::test_rig::Rig;
        let rig = || Rig::new(MARK, MARK);

        // Good from the start: it just shows.
        let mut settled = rig();
        let (check, asks) = mark_frame(&mut settled, 0, true, false);
        assert!(!asks);

        let mut turning = rig();
        let (alert, _) = mark_frame(&mut turning, 0, false, false);
        assert_ne!(alert, check);
        let (first, asks) = mark_frame(&mut turning, 16, true, false);
        assert!(asks && first != check && first != alert);
        let mut last = (first, asks);
        for n in 2..60 {
            last = mark_frame(&mut turning, 16 * n, true, false);
        }
        assert_eq!(last, (check.clone(), false), "it rests as the icon and asks for nothing");

        let mut still = rig();
        mark_frame(&mut still, 0, false, true);
        assert_eq!(mark_frame(&mut still, 16, true, true), (check, false));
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
