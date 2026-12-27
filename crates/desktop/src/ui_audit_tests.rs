use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate};
use git_canvas_core::calendar::{build_calendar_grid, YearOption};
use git_canvas_core::git::SAFE_BATCH_WARNING_THRESHOLD;
use git_canvas_core::models::{
    AuthMode, BatchRecord, DayContribution, GitHubRepoSummary, PlannedCommit, PreviewResponse,
    PushRepoResponse, RepoStatus,
};
use git_canvas_core::workflow::StepId;
use iced::advanced::layout::{Limits, Node};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::Layout;
use iced::{Background, Element, Length, Point, Rectangle, Size};
use iced_runtime::core::renderer::Headless as _;
use iced_runtime::user_interface::{Cache, UserInterface};

use crate::app::tests::{
    days_ago, encode_rgba_png, execute_through_preview, gh_account, pin_mid_year, push_ok,
    sample_config_and_status, sample_sync, settled_boot_app,
    synced_ready_app, test_services, tick_frames,
};
use crate::app::{App, Message};
use crate::cell_fx::{CellFx, PaintOrigin};
use crate::glass;
use crate::refresh::RefreshVeil;
use crate::theme::{self, role};
use crate::views::autofill_modal::{
    autofill_modal_overlay, AutoFillModalProps, AutoFillModalState, AutoFillMode,
};
use crate::views::guide_zone::{DrawerTab, DRAWER_WIDTH_PX};
use crate::views::inspector::ACTION_H;
use crate::views::steps::step_sync::{sync_primary, YearChoice};
use crate::views::paint_toolbar::{
    brush_controls, draft_action_row, BrushProps, DraftActionProps, NextAction,
};
use crate::widgets::heatmap::{
    compute_heatmap_layout, heatmap_canvas, FxView, HeatmapCaches, HeatmapCanvas, HeatmapVeil,
};
use crate::widgets::hold_button::{
    hold_confirm_button, HoldConfirmButton, HoldConfirmState, HoldTone,
};
use crate::views::shell_stage;
use crate::widgets::toast::ToastKind;

pub(crate) const DEFAULT_VIEWPORT: Size = Size::new(1360.0, 900.0);
pub(crate) const COMPACT_DEFAULT_VIEWPORT: Size = Size::new(1120.0, 740.0);
pub(crate) const MIN_VIEWPORT: Size = Size::new(960.0, 680.0);
const BOUNDS_EPSILON: f32 = 0.5;

fn headless_renderer(font_size: f32) -> iced::Renderer {
    theme::test_renderer(font_size)
}

#[derive(Debug, Default)]
pub(crate) struct AuditOperation {
    pub(crate) scrollables: Vec<(Rectangle, Rectangle)>,
    pub(crate) texts: Vec<(Rectangle, String)>,
}

impl Operation<()> for AuditOperation {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<()>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&iced::widget::Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        _translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        self.scrollables.push((bounds, content_bounds));
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle, text: &str) {
        self.texts.push((bounds, text.to_string()));
    }
}

fn rect_approx_eq(a: Rectangle, b: Rectangle) -> bool {
    (a.x - b.x).abs() <= 0.6
        && (a.y - b.y).abs() <= 0.6
        && (a.width - b.width).abs() <= 0.6
        && (a.height - b.height).abs() <= 0.6
}

fn is_scrollable_content_edge(
    parent: Rectangle,
    child: Rectangle,
    scrollables: &[(Rectangle, Rectangle)],
) -> bool {
    scrollables
        .iter()
        .any(|(sb, cb)| rect_approx_eq(parent, *sb) && rect_approx_eq(child, *cb))
}

fn is_panel_slot_clip_edge(parent: Rectangle, child: Rectangle) -> bool {
    // `PanelSlot` intentionally holds a `DRAWER_WIDTH_PX` child while animating narrower.
    (child.width - DRAWER_WIDTH_PX).abs() <= 0.6 && parent.width < child.width - 0.5
}

fn is_zero_placeholder(rect: Rectangle) -> bool {
    rect.width <= 0.001 && rect.height <= 0.001
}

struct WalkCtx<'a> {
    viewport: Rectangle,
    scrollables: &'a [(Rectangle, Rectangle)],
    state_name: &'a str,
    violations: Vec<String>,
}

fn walk_layout_node(
    node: &Node,
    parent_origin: Point,
    parent_abs: Option<Rectangle>,
    scroll_clip_x: Option<Rectangle>,
    in_scrollable: bool,
    path: &str,
    ctx: &mut WalkCtx<'_>,
) {
    let local = node.bounds();
    let abs = Rectangle {
        x: parent_origin.x + local.x,
        y: parent_origin.y + local.y,
        width: local.width,
        height: local.height,
    };

    if !is_zero_placeholder(abs) {
        let mut skip_parent_x = false;
        let mut skip_parent_y = false;

        if let Some(parent) = parent_abs {
            if is_panel_slot_clip_edge(parent, abs) {
                skip_parent_x = true;
            }
            if is_scrollable_content_edge(parent, abs, ctx.scrollables) {
                skip_parent_y = true;
            }

            if !skip_parent_x
                && (abs.x < parent.x - BOUNDS_EPSILON
                    || abs.x + abs.width > parent.x + parent.width + BOUNDS_EPSILON)
            {
                ctx.violations.push(format!(
                    "[{} @ {}x{}] {path}: child x=[{:.1}..{:.1}] overflows parent x=[{:.1}..{:.1}]",
                    ctx.state_name,
                    ctx.viewport.width,
                    ctx.viewport.height,
                    abs.x,
                    abs.x + abs.width,
                    parent.x,
                    parent.x + parent.width
                ));
            }

            if !skip_parent_y
                && (abs.y < parent.y - BOUNDS_EPSILON
                    || abs.y + abs.height > parent.y + parent.height + BOUNDS_EPSILON)
            {
                ctx.violations.push(format!(
                    "[{} @ {}x{}] {path}: child y=[{:.1}..{:.1}] overflows parent y=[{:.1}..{:.1}]",
                    ctx.state_name,
                    ctx.viewport.width,
                    ctx.viewport.height,
                    abs.y,
                    abs.y + abs.height,
                    parent.y,
                    parent.y + parent.height
                ));
            }
        }

        if abs.x < ctx.viewport.x - BOUNDS_EPSILON
            || abs.x + abs.width > ctx.viewport.x + ctx.viewport.width + BOUNDS_EPSILON
        {
            ctx.violations.push(format!(
                "[{} @ {}x{}] {path}: node x=[{:.1}..{:.1}] overflows viewport [0..{:.1}]",
                ctx.state_name,
                ctx.viewport.width,
                ctx.viewport.height,
                abs.x,
                abs.x + abs.width,
                ctx.viewport.width
            ));
        }

        if let Some(sb) = scroll_clip_x {
            if abs.x < sb.x - BOUNDS_EPSILON
                || abs.x + abs.width > sb.x + sb.width + BOUNDS_EPSILON
            {
                ctx.violations.push(format!(
                    "[{} @ {}x{}] {path}: scrollable descendant x=[{:.1}..{:.1}] overflows scrollable x=[{:.1}..{:.1}]",
                    ctx.state_name,
                    ctx.viewport.width,
                    ctx.viewport.height,
                    abs.x,
                    abs.x + abs.width,
                    sb.x,
                    sb.x + sb.width
                ));
            }
        }

        if !in_scrollable
            && (abs.y < ctx.viewport.y - BOUNDS_EPSILON
                || abs.y + abs.height > ctx.viewport.y + ctx.viewport.height + BOUNDS_EPSILON)
        {
            ctx.violations.push(format!(
                "[{} @ {}x{}] {path}: node y=[{:.1}..{:.1}] overflows viewport [0..{:.1}]",
                ctx.state_name,
                ctx.viewport.width,
                ctx.viewport.height,
                abs.y,
                abs.y + abs.height,
                ctx.viewport.height
            ));
        }
    }

    for (idx, child) in node.children().iter().enumerate() {
        let child_local = child.bounds();
        let child_abs = Rectangle {
            x: abs.x + child_local.x,
            y: abs.y + child_local.y,
            width: child_local.width,
            height: child_local.height,
        };
        let crossing_scroll = is_scrollable_content_edge(abs, child_abs, ctx.scrollables);
        let child_in_scrollable = in_scrollable || crossing_scroll;
        let child_scroll_clip_x = if crossing_scroll {
            Some(abs)
        } else {
            scroll_clip_x
        };
        walk_layout_node(
            child,
            abs.position(),
            Some(abs),
            child_scroll_clip_x,
            child_in_scrollable,
            &format!("{path}.{idx}"),
            ctx,
        );
    }
}

pub(crate) fn measure_and_audit<'a, M>(
    mut element: Element<'a, M>,
    size: Size,
    state_name: &str,
) -> (Node, AuditOperation, Vec<String>) {
    let renderer = headless_renderer(13.0);
    let mut tree = Tree::new(element.as_widget());
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
    let mut op = AuditOperation::default();
    element
        .as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, &mut op);

    let viewport = Rectangle::with_size(size);
    let mut ctx = WalkCtx {
        viewport,
        scrollables: &op.scrollables,
        state_name,
        violations: Vec::new(),
    };
    walk_layout_node(&node, Point::ORIGIN, None, None, false, "root", &mut ctx);
    let mut violations = ctx.violations;

    for (bounds, text_content) in &op.texts {
        if text_content.trim().is_empty() {
            continue;
        }
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            violations.push(format!(
                "[{state_name} @ {}x{}] visible text {:?} has non-positive size {:?}",
                size.width, size.height, text_content, bounds
            ));
        }
        if bounds.x < -BOUNDS_EPSILON || bounds.x + bounds.width > size.width + BOUNDS_EPSILON {
            violations.push(format!(
                "[{state_name} @ {}x{}] text {:?} x=[{:.1}..{:.1}] exceeds viewport {:.1}",
                size.width,
                size.height,
                text_content,
                bounds.x,
                bounds.x + bounds.width,
                size.width
            ));
        }
    }

    (node, op, violations)
}

fn render_element_rgba<'a, M: 'a>(
    element: Element<'a, M>,
    width: u32,
    height: u32,
    bg: iced::Color,
) -> Vec<u8> {
    let size = Size::new(width as f32, height as f32);
    let mut renderer = headless_renderer(13.0);
    let app_theme = theme::dark_theme();
    let mut ui = UserInterface::build(element, size, Cache::new(), &mut renderer);
    ui.draw(
        &mut renderer,
        &app_theme,
        &iced_runtime::core::renderer::Style {
            text_color: role::LABEL,
        },
        iced::mouse::Cursor::Unavailable,
    );
    let rgba = renderer.screenshot(iced::Size::new(width, height), 1.0, bg);
    drop(ui);
    rgba
}

fn pixel_rgb(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
    let idx = ((y * width + x) * 4) as usize;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2]]
}

fn max_channel_diff(a: [u8; 3], b: [u8; 3]) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

fn make_ready_repo_status(
    repo_path: &str,
    remote_label: &str,
    remote_url: &str,
    ahead_count: u32,
) -> RepoStatus {
    RepoStatus {
        repo_path: repo_path.to_string(),
        exists: true,
        is_git_repo: true,
        branch: Some("main".to_string()),
        is_detached_head: false,
        head_sha: Some("abc1234".to_string()),
        author_name: "ThuanTran260".to_string(),
        author_email: "thuantran260@users.noreply.github.com".to_string(),
        remote_url: Some(remote_url.to_string()),
        remote_repo_label: Some(remote_label.to_string()),
        ahead_count,
        behind_count: 0,
        has_upstream: true,
        is_working_tree_clean: true,
        tracked_file_count: 0,
        total_commit_count: ahead_count.max(1),
        unsafe_config_key: None,
        latest_batch: None,
    }
}

fn configure_synced_app(
    username: &str,
    existing_days: &[(&str, u32)],
    ahead_count: u32,
) -> App {
    let mut app = synced_ready_app();
    let mut cfg = sample_config_and_status(r"E:\Work\Dump-repo", ahead_count);
    cfg.config.github_username = username.to_string();
    cfg.status = make_ready_repo_status(
        r"E:\Work\Dump-repo",
        "ThuanTran260/Dump-repo",
        "https://github.com/ThuanTran260/Dump-repo.git",
        ahead_count,
    );
    let _ = app.update(Message::RepoConfigLoaded(Ok(cfg)));
    let mut acc = gh_account(Some(username));
    acc.name = Some(username.to_string());
    acc.noreply_email = Some("thuantran260@users.noreply.github.com".to_string());
    let _ = app.update(Message::AccountStatusLoaded(acc));
    let _ = app.update(Message::SetAuthMode(AuthMode::Gh));
    let mut sync = sample_sync(username, existing_days);
    sync.total_contributions = 1683;
    let _ = app.update(Message::SyncCompleted(Ok(sync)));
    tick_frames(&mut app, 45);
    app
}

pub(crate) fn build_audit_states() -> Vec<(&'static str, App)> {
    let mut states = Vec::new();

    // 1. boot_step1 (the boot screen, with the app covered under it)
    {
        let (mut app, _) = App::boot(test_services());
        pin_mid_year(&mut app);
        let mut cfg = sample_config_and_status(r"E:\Work\Dump-repo", 0);
        cfg.config.github_username = "ThuanTran260".to_string();
        let _ = app.update(Message::RepoConfigLoaded(Ok(cfg)));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("ThuanTran260"))));
        app.anim.spinner_phase = 0.25;
        app.anim.shimmer_phase = 0.45;
        assert!(app.anim.is_boot_splash_visible());
        states.push(("boot_step1", app));
    }

    // 2. step1_sync_gh
    {
        let mut app = settled_boot_app();
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("ThuanTran260"))));
        let _ = app.update(Message::SetAuthMode(AuthMode::Gh));
        let _ = app.update(Message::SelectStep(StepId::Sync));
        tick_frames(&mut app, 45);
        states.push(("step1_sync_gh", app));
    }

    // 3. step1_sync_readout_long_user
    {
        let long_user = "very-long-github-organization-contributor-handle-2026";
        let mut app = configure_synced_app(long_user, &[], 0);
        let _ = app.update(Message::SelectStep(StepId::Sync));
        tick_frames(&mut app, 45);
        states.push(("step1_sync_readout_long_user", app));
    }

    // 4. step1_sync_error
    {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SetAuthMode(AuthMode::Public));
        let _ = app.update(Message::SyncUsernameInput("octocat".to_string()));
        let _ = app.update(Message::SyncCompleted(Err(
            "GitHub API rate limit exceeded (403 Forbidden) for public contribution fetch"
                .to_string(),
        )));
        let _ = app.update(Message::SelectStep(StepId::Sync));
        tick_frames(&mut app, 45);
        states.push(("step1_sync_error", app));
    }

    // 5. step2_repo_unbound
    {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SelectStep(StepId::Repo));
        tick_frames(&mut app, 45);
        states.push(("step2_repo_unbound", app));
    }

    // 6. step2_repo_ready_long_remote
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let mut cfg = sample_config_and_status(
            r"E:\Work\very-long-contribution-repository-workspace\nested-folder",
            0,
        );
        cfg.config.github_username = "ThuanTran260".to_string();
        cfg.status = make_ready_repo_status(
            r"E:\Work\very-long-contribution-repository-workspace\nested-folder",
            "extremely-long-github-owner-name/extremely-long-contribution-repository-name-2026",
            "https://github.com/extremely-long-github-owner-name/extremely-long-contribution-repository-name-2026.git",
            0,
        );
        let _ = app.update(Message::RepoConfigLoaded(Ok(cfg)));
        let _ = app.update(Message::SelectStep(StepId::Repo));
        tick_frames(&mut app, 45);
        states.push(("step2_repo_ready_long_remote", app));
    }

    // 7. step2_repo_editing_origin
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let _ = app.update(Message::SelectStep(StepId::Repo));
        let _ = app.update(Message::StartEditOrigin);
        let seq = app.repos_seq;
        let _ = app.update(Message::ReposLoaded(
            seq,
            Ok(vec![GitHubRepoSummary {
                full_name: "ThuanTran260/Dump-repo".to_string(),
                name: "Dump-repo".to_string(),
                private: true,
                default_branch: "main".to_string(),
                html_url: "https://github.com/ThuanTran260/Dump-repo".to_string(),
                clone_url: "https://github.com/ThuanTran260/Dump-repo.git".to_string(),
                updated_at: "2026-06-01T00:00:00Z".to_string(),
            }]),
        ));
        tick_frames(&mut app, 45);
        states.push(("step2_repo_editing_origin", app));
    }

    // 8. step2_repo_refused
    {
        let mut app = settled_boot_app();
        let mut cfg = sample_config_and_status(r"E:\Work\unsafe-repo", 0);
        cfg.status.unsafe_config_key = Some("core.hooksPath".to_string());
        let _ = app.update(Message::RepoConfigLoaded(Ok(cfg)));
        let _ = app.update(Message::SelectStep(StepId::Repo));
        tick_frames(&mut app, 45);
        states.push(("step2_repo_refused", app));
    }

    // 9. step3_paint_empty
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let _ = app.update(Message::SelectStep(StepId::Paint));
        tick_frames(&mut app, 45);
        states.push(("step3_paint_empty", app));
    }

    // 10. step3_paint_active_only_empty_cells
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let existing_dates = [
            (days_ago(&app, 35), 1),
            (days_ago(&app, 28), 3),
            (days_ago(&app, 21), 6),
            (days_ago(&app, 14), 12),
        ];
        let refs: Vec<(&str, u32)> = existing_dates.iter().map(|(d, c)| (d.as_str(), *c)).collect();
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("ThuanTran260", &refs))));
        app.only_empty_cells = true;
        let _ = app.update(Message::SetBrushCount(4));
        let _ = app.update(Message::HeatmapPaint(days_ago(&app, 3), PaintOrigin::Press));
        let _ = app.update(Message::HeatmapPaint(days_ago(&app, 4), PaintOrigin::Press));
        let _ = app.update(Message::SelectStep(StepId::Paint));
        tick_frames(&mut app, 45);
        states.push(("step3_paint_active_only_empty_cells", app));
    }

    // 11. step3_paint_exceeds_max
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let existing_date = days_ago(&app, 20);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync(
            "ThuanTran260",
            &[(existing_date.as_str(), 5)],
        ))));
        let _ = app.update(Message::SetBrushCount(15));
        let _ = app.update(Message::HeatmapPaint(days_ago(&app, 2), PaintOrigin::Press));
        let _ = app.update(Message::SelectStep(StepId::Paint));
        tick_frames(&mut app, 45);
        states.push(("step3_paint_exceeds_max", app));
    }

    // step3_paint_earlier_run: commits that are not pushed, and not of this run.
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 1234);
        let _ = app.update(Message::HeatmapPaint(days_ago(&app, 3), PaintOrigin::Press));
        let _ = app.update(Message::SelectStep(StepId::Paint));
        tick_frames(&mut app, 45);
        states.push(("step3_paint_earlier_run", app));
    }

    // 12. step4_commits_no_preview
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let _ = app.update(Message::HeatmapPaint(days_ago(&app, 3), PaintOrigin::Press));
        let _ = app.update(Message::SelectStep(StepId::Commits));
        tick_frames(&mut app, 45);
        states.push(("step4_commits_no_preview", app));
    }

    // 13. step4_commits_540_large_batch
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        for i in 0..90i64 {
            let d = days_ago(&app, i + 40);
            app.draft_counts.insert(d, 6);
        }
        app.rebuild_heatmap_grid_for_test();
        assert_eq!(app.heatmap_grid.total_planned, 540);
        let _ = app.update(Message::ProceedToCommitsFromDraft);
        let mut planned_commits = Vec::with_capacity(540);
        for idx in 0..540 {
            let d = days_ago(&app, (idx % 90) as i64 + 40);
            planned_commits.push(PlannedCommit {
                date: d.clone(),
                iso_timestamp: format!("{d}T10:{:02}:00+07:00", idx % 60),
                unix_seconds: 1_770_000_000 + (idx as i64) * 60,
                tz_offset_no_colon: "+0700".to_string(),
                message: format!("chore: update activity log ({d})"),
            });
        }
        let _ = app.update(Message::PreviewCompleted(Ok(PreviewResponse {
            total_commits: 540,
            exceeds_safe_threshold: true,
            threshold: SAFE_BATCH_WARNING_THRESHOLD,
            commits: planned_commits,
        })));
        tick_frames(&mut app, 45);
        states.push(("step4_commits_540_large_batch", app));
    }

    // 14. step4_commits_schedule_expanded
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let _ = app.update(Message::SelectStep(StepId::Commits));
        let _ = app.update(Message::ToggleScheduleSettings);
        tick_frames(&mut app, 45);
        states.push(("step4_commits_schedule_expanded", app));
    }

    // 15. step4_commits_waiting_banner
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let d = days_ago(&app, 4);
        execute_through_preview(&mut app, "batch-wait-1", &d, 3);
        let _ = app.update(Message::SelectStep(StepId::Commits));
        tick_frames(&mut app, 45);
        states.push(("step4_commits_waiting_banner", app));
    }

    // 16. step5_push_ready ("Đang ở Bước 5 · 1 commit chờ push" + Giữ để Push + 4/4 checklist)
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 1);
        let _ = app.update(Message::SelectStep(StepId::Push));
        tick_frames(&mut app, 45);
        states.push(("step5_push_ready", app));
    }

    // 17. step5_push_just_pushed
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 1);
        let _ = app.update(Message::SelectStep(StepId::Push));
        let _ = app.update(push_ok());
        app.last_push_summary = Some(PushRepoResponse {
            pushed_branch: "main".to_string(),
            pushed_commit_count: 1,
            remote_repo_label: Some("ThuanTran260/Dump-repo".to_string()),
            status: make_ready_repo_status(
                r"E:\Work\Dump-repo",
                "ThuanTran260/Dump-repo",
                "https://github.com/ThuanTran260/Dump-repo.git",
                0,
            ),
        });
        tick_frames(&mut app, 45);
        states.push(("step5_push_just_pushed", app));
    }

    // 18. autofill_modal_natural
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let _ = app.update(Message::OpenAutoFillModal);
        tick_frames(&mut app, 45);
        states.push(("autofill_modal_natural", app));
    }

    // 19. autofill_modal_text_pixel
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let _ = app.update(Message::OpenAutoFillModal);
        let _ = app.update(Message::AutoFillSelectMode(AutoFillMode::TextPixel));
        let _ = app.update(Message::AutoFillPixelTextInput("HELLO".to_string()));
        tick_frames(&mut app, 45);
        states.push(("autofill_modal_text_pixel", app));
    }

    // 20. autofill_modal_streak_error
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let _ = app.update(Message::OpenAutoFillModal);
        let _ = app.update(Message::AutoFillSelectMode(AutoFillMode::Streak));
        let _ = app.update(Message::AutoFillFromDateInput("2026-12-31".to_string()));
        let _ = app.update(Message::AutoFillToDateInput("2026-01-01".to_string()));
        let _ = app.update(Message::ApplyAutoFill);
        assert!(app.autofill_modal.validation_error.is_some());
        tick_frames(&mut app, 45);
        states.push(("autofill_modal_streak_error", app));
    }

    // 21. drawer_repo_long_names (Private reminder + unmatched email + dirty tree)
    {
        let long_repo =
            "extremely-long-github-owner-name/extremely-long-private-contribution-repository-2026";
        let mut app = configure_synced_app("long-github-username-for-audit", &[], 2);
        let mut cfg = sample_config_and_status(
            r"E:\Work\extremely-long-local-repository-directory-name\contrib",
            2,
        );
        cfg.config.github_username = "long-github-username-for-audit".to_string();
        cfg.status = RepoStatus {
            is_working_tree_clean: false,
            author_email: "unmatched-local-email@example.org".to_string(),
            latest_batch: Some(BatchRecord {
                id: "b1".to_string(),
                repo_path: cfg.config.repo_path.clone(),
                branch_name: "main".to_string(),
                before_head_sha: Some("1111111".to_string()),
                after_head_sha: "2222222".to_string(),
                commit_count: 2,
                created_at: "2026-06-15T10:00:00Z".to_string(),
                first_date: "2026-06-14".to_string(),
                last_date: "2026-06-15".to_string(),
            }),
            ..make_ready_repo_status(
                &cfg.config.repo_path,
                long_repo,
                &format!("https://github.com/{long_repo}.git"),
                2,
            )
        };
        let _ = app.update(Message::RepoConfigLoaded(Ok(cfg)));
        let mut acc = gh_account(Some("long-github-username-for-audit"));
        acc.verified_emails = vec!["verified@github.example.com".to_string()];
        let _ = app.update(Message::AccountStatusLoaded(acc));
        let seq = app.repos_seq;
        let _ = app.update(Message::ReposLoaded(
            seq,
            Ok(vec![GitHubRepoSummary {
                full_name: long_repo.to_string(),
                name: "extremely-long-private-contribution-repository-2026".to_string(),
                private: true,
                default_branch: "main".to_string(),
                html_url: format!("https://github.com/{long_repo}"),
                clone_url: format!("https://github.com/{long_repo}.git"),
                updated_at: "2026-06-15T00:00:00Z".to_string(),
            }]),
        ));
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Repo));
        tick_frames(&mut app, 45);
        assert!(app.anim.drawer_eased() >= 0.999);
        states.push(("drawer_repo_long_names", app));
    }

    // 22. drawer_guide
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let _ = app.update(Message::SelectStep(StepId::Paint));
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        tick_frames(&mut app, 45);
        assert!(app.anim.drawer_eased() >= 0.999);
        states.push(("drawer_guide", app));
    }

    // 23. toast_stack_error
    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let now = Instant::now();
        app.toasts.push(
            ToastKind::Info,
            "Đã lưu khung giờ tạo commit mới.",
            now,
        );
        app.toasts.push(
            ToastKind::Warning,
            "Batch lớn hơn 500 commit — hãy kiểm tra kỹ trước khi tạo.",
            now,
        );
        app.toasts.push(
            ToastKind::Error,
            "Không thể mở liên kết: https://github.com/extremely-long-organization-name/very-long-repository-path-without-spaces/issues/1234567890",
            now,
        );
        let _ = app.update(Message::OpenExternalUrl("http://insecure.invalid".to_string()));
        states.push(("toast_stack_error", app));
    }

    // The update card in every state, and the sidebar entry that opens it again.
    {
        use crate::views::update_card::test_support::{app_in, hidden_download, Case};
        // The note of the run is read while the app is built, and nothing later needs the folder.
        let in_state = |case| {
            let dir = tempfile::tempdir().expect("temp dir");
            app_in(dir.path(), case)
        };
        for (name, case) in [
            ("update_found", Case::Found),
            ("update_found_long_notes", Case::FoundWithLongNotes),
            ("update_found_busy", Case::FoundBusy),
            ("update_found_folder", Case::FoundFolder),
            ("update_downloading", Case::Downloading),
            ("update_looking", Case::Looking),
            ("update_ready", Case::Ready),
            ("update_ready_busy", Case::ReadyBusy),
            ("update_ready_folder", Case::ReadyFolder),
            ("update_failed", Case::Failed),
            #[cfg(windows)]
            ("update_failed_running", Case::StillRunning),
        ] {
            states.push((name, in_state(case)));
        }
        let mut app = in_state(Case::Found);
        let _ = app.update(Message::Update(crate::update::Message::Later));
        tick_frames(&mut app, 45);
        states.push(("update_sidebar_entry", app));
        let dir = tempfile::tempdir().expect("temp dir");
        states.push(("update_hidden_download", hidden_download(dir.path(), 100)));
        let mut app = in_state(Case::NotInstalled);
        let _ = app.update(Message::Update(crate::update::Message::Later));
        tick_frames(&mut app, 45);
        states.push(("update_failed_entry", app));
    }

    states
}

fn rect_contains(outer: Rectangle, inner: Rectangle) -> bool {
    inner.x >= outer.x - 0.6
        && inner.y >= outer.y - 0.6
        && inner.x + inner.width <= outer.x + outer.width + 0.6
        && inner.y + inner.height <= outer.y + outer.height + 0.6
}

fn find_largest_button_ancestor(
    node: &Node,
    origin: Point,
    text_bounds: Rectangle,
    max_width: f32,
) -> Option<Rectangle> {
    let abs = Rectangle {
        x: origin.x + node.bounds().x,
        y: origin.y + node.bounds().y,
        width: node.bounds().width,
        height: node.bounds().height,
    };
    if !rect_contains(abs, text_bounds) {
        return None;
    }
    let mut best = (abs.height <= 42.0 && abs.width < max_width).then_some(abs);
    for child in node.children() {
        if let Some(child_best) =
            find_largest_button_ancestor(child, abs.position(), text_bounds, max_width)
        {
            best = Some(match best {
                Some(b) if b.width >= child_best.width => b,
                _ => child_best,
            });
        }
    }
    best
}

fn assert_stage_controls_clear_scrollbar_gutter(
    root: &Node,
    op: &AuditOperation,
    labels: &[&str],
    state_name: &str,
    size: Size,
) {
    // The stage scrolls inside the inspector, the rightmost column.
    let stage_sb = op
        .scrollables
        .iter()
        .map(|(sb, _)| *sb)
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap_or_else(|| panic!("[{state_name} @ {}x{}] missing stage scrollable", size.width, size.height));
    let gutter_limit = stage_sb.x + stage_sb.width - 11.5;

    for label in labels {
        let text_bounds = op
            .texts
            .iter()
            .find(|(_, txt)| txt == label)
            .map(|(b, _)| *b)
            .unwrap_or_else(|| {
                panic!("[{state_name} @ {}x{}] missing label {label:?}", size.width, size.height);
            });
        let control_bounds =
            find_largest_button_ancestor(root, Point::ORIGIN, text_bounds, stage_sb.width * 0.6)
                .unwrap_or(text_bounds);
        assert!(
            control_bounds.x + control_bounds.width <= gutter_limit,
            "[{state_name} @ {}x{}] control {label:?} right={:.1} encroaches 12px scrollbar gutter (limit={gutter_limit:.1}, sb_right={:.1})",
            size.width,
            size.height,
            control_bounds.x + control_bounds.width,
            stage_sb.x + stage_sb.width
        );
    }
}

#[test]
fn public_mode_long_username_keeps_the_sync_label_on_one_line() {
    let user = "very-long-public-contributor-handle-39c";
    let mut app = synced_ready_app();
    app.sync_username_input = user.to_string();
    app.sync_result = Some(sample_sync(user, &[]));
    app.rebuild_heatmap_grid_for_test();
    assert_eq!(app.auth_mode, AuthMode::Public);

    let (_, op, _) = measure_and_audit(app.view(), DEFAULT_VIEWPORT, "public_long_user");
    let in_sidebar = |text: &str| {
        op.texts
            .iter()
            .find(|(bounds, t)| t == text && bounds.x < shell_stage::SIDEBAR_W)
            .map(|(bounds, _)| *bounds)
            .unwrap_or_else(|| panic!("sidebar is missing {text:?}"))
    };
    let label = in_sidebar("Đồng bộ GitHub");
    assert!(label.height < 20.0, "label wrapped: {label:?}");
    let name = in_sidebar(&format!("@{user}"));
    assert!(
        name.x + name.width <= shell_stage::SIDEBAR_W + 12.0,
        "username leaves the sidebar: {name:?}"
    );
}

#[test]
fn layout_bounds_pass_across_all_states_and_viewports() {
    let states = build_audit_states();
    assert_eq!(states.len(), if cfg!(windows) { 38 } else { 37 });
    // Each update state shows what it is named for.
    for (name, app) in &states {
        let wanted = match *name {
            "update_found" | "update_found_long_notes" | "update_found_busy" => "Có bản mới 9.9.9",
            "update_found_folder" => {
                "Cửa sổ chọn thư mục đang mở. Đóng cửa sổ đó rồi hãy cập nhật."
            }
            "update_ready_folder" => "Cửa sổ chọn thư mục đang mở. Đóng cửa sổ đó rồi hãy cài.",
            "update_downloading" => "Đang tải bản 9.9.9",
            "update_looking" => "Đang tìm bản mới",
            "update_ready" | "update_ready_busy" => "Bản 9.9.9 đã tải xong",
            "update_failed" => "Chưa cập nhật được",
            "update_failed_running" => "Bộ cài của lần trước vẫn đang chạy.",
            "update_sidebar_entry" => "Có bản mới 9.9.9",
            "update_hidden_download" => "Đang tải 100.200.300 · 100%",
            "update_failed_entry" => "Chưa cập nhật được",
            _ => continue,
        };
        // The entry's words are in the sidebar, which the narrow window has no room for.
        let (_, op, _) = measure_and_audit(app.view(), DEFAULT_VIEWPORT, name);
        let shown = op.texts.iter().any(|(_, text)| text.starts_with(wanted));
        assert!(shown, "[{name}] lacks {wanted:?}");
    }

    let mut all_violations = Vec::new();
    for (name, app) in &states {
        for size in [DEFAULT_VIEWPORT, COMPACT_DEFAULT_VIEWPORT, MIN_VIEWPORT] {
            let (_node, op, mut violations) = measure_and_audit(app.view(), size, name);
            all_violations.append(&mut violations);

            if *name == "step5_push_ready" {
                assert!(
                    !op.texts.iter().any(|(_, txt)| txt.starts_with("Đang ở Bước 5")),
                    "[{name}] the D2 pill is dropped"
                );
                let hold = op
                    .texts
                    .iter()
                    .find(|(_, txt)| txt == "Giữ để Push")
                    .map(|(b, _)| *b)
                    .unwrap_or_else(|| {
                        panic!("[{name} @ {}x{}] missing the push hold", size.width, size.height);
                    });
                assert!(
                    hold.y + hold.height > size.height - 60.0 && hold.height < 20.0,
                    "[{name} @ {}x{}] the hold is not in the action row: {hold:?}",
                    size.width,
                    size.height
                );
            }

            if *name == "drawer_repo_long_names" && size == MIN_VIEWPORT {
                // `root` (Stack: workspace, overlays) -> `Stack[shell, flights, drawer]`
                let content_stack = &_node.children()[0].children()[0];
                let columns = &content_stack.children()[0];
                let rail = columns.children()[0].bounds();
                assert_eq!(rail.width, shell_stage::RAIL_W, "long names must not widen the rail");
                let drawer = content_stack.children()[2].bounds();
                assert_eq!(
                    (drawer.y, drawer.height),
                    (0.0, size.height),
                    "the drawer has no header to sit below"
                );
            }

            if *name == "step1_sync_gh" {
                assert_stage_controls_clear_scrollbar_gutter(
                    &_node,
                    &op,
                    &["Làm mới gh"],
                    name,
                    size,
                );
            }

            if *name == "step1_sync_readout_long_user" || *name == "step1_sync_error" {
                assert_stage_controls_clear_scrollbar_gutter(
                    &_node,
                    &op,
                    &["Làm mới gh"],
                    name,
                    size,
                );
            }

            if *name == "step4_commits_540_large_batch" {
                assert_stage_controls_clear_scrollbar_gutter(
                    &_node,
                    &op,
                    &["Giữ để Undo"],
                    name,
                    size,
                );
            }
        }
    }

    assert!(
        all_violations.is_empty(),
        "Layout bounds violations found ({}):\n{}",
        all_violations.len(),
        all_violations.join("\n")
    );
}

#[test]
fn paint_controls_and_action_row_fit_the_inspector() {
    let hold_state = HoldConfirmState::new(Duration::from_millis(900));
    let make_row = |next_action: NextAction| {
        draft_action_row(DraftActionProps {
            next_action,
            selected_step: StepId::Commits,
            busy: false,
            clear_draft_hold: &hold_state,
            on_clear_draft_hold_start: (),
            on_clear_draft_hold_cancel: (),
            on_proceed_to_commits: (),
            on_back_to_edit_draft: (),
            on_execute_commits: (),
            on_go_to_push: (),
            on_select_step: |_| (),
        })
    };

    // The row's content width in the 320 px and 300 px inspectors.
    for width in [288.0, 268.0] {
        for (action, labels) in [
            (NextAction::PreviewDraft(540), ["Xóa draft", "Xem trước 540 commit →"]),
            (NextAction::ExecuteReady(540), ["← Sửa nháp", "Tạo 540 commit (Local)"]),
        ] {
            let (node, op, violations) =
                measure_and_audit(make_row(action), Size::new(width, 80.0), "action_row");
            assert!(violations.is_empty(), "{width}: {violations:?}");
            assert_eq!(node.size().height, ACTION_H, "{width}");
            let bounds = labels.map(|label| {
                op.texts
                    .iter()
                    .find(|(_, text)| text == label)
                    .map(|(bounds, _)| *bounds)
                    .unwrap_or_else(|| panic!("{width}: missing {label:?}"))
            });
            for (label, bound) in labels.iter().zip(bounds) {
                assert!(bound.height < 20.0, "{width}: {label:?} wrapped: {bound:?}");
            }
            assert!(
                bounds[0].x >= 0.0 && bounds[0].x + bounds[0].width < bounds[1].x,
                "{width}: labels collide: {bounds:?}"
            );
            assert!(bounds[1].x + bounds[1].width <= width, "{width}: {bounds:?}");
        }
    }

    for exceeds_max in [None, Some(12)] {
        let controls = brush_controls(BrushProps {
            brush_count: 4,
            level_counts: [1, 4, 8, 12],
            brush_level: 2,
            exceeds_max,
            only_empty_cells: true,
            busy: false,
            autofill_enabled: true,
            on_select_brush: |_| (),
            on_step_brush: |_| (),
            on_set_brush: |_| (),
            on_toggle_only_empty: (),
            on_open_autofill: (),
        });
        // The inspector body at its narrowest.
        let (_, _, violations) =
            measure_and_audit(controls, Size::new(268.0, 400.0), "brush_controls");
        assert!(violations.is_empty(), "{violations:?}");
    }
}

#[test]
fn r2_green_and_future_cells_have_zero_diagonal_slash() {
    let today = NaiveDate::from_ymd_opt(2026, 6, 15).expect("valid date");
    let mut fetched = BTreeMap::new();
    // Counts 1, 4, 8, 12 establish quartile levels 1..=4 in 2026.
    let green_dates = [
        ("2026-02-02", 1u32),
        ("2026-02-09", 4u32),
        ("2026-02-16", 8u32),
        ("2026-02-23", 12u32),
    ];
    for (date, count) in green_dates {
        fetched.insert(
            date.to_string(),
            DayContribution {
                date: date.to_string(),
                count,
                level: 1,
            },
        );
    }
    let draft = BTreeMap::new();
    let grid = build_calendar_grid(YearOption::Specific(2026), today, &fetched, &draft, true);
    let caches = HeatmapCaches::new();
    let pending = std::collections::BTreeSet::new();

    let width = 900u32;
    let height = 168u32;
    let layout = compute_heatmap_layout(Size::new(width as f32, height as f32), grid.weeks.len());
    assert!(layout.cell_size >= 10.0, "expected >= 10 px cell size");

    let elem: Element<'_, ()> = heatmap_canvas(
        HeatmapCanvas {
            grid: &grid,
            grid_revision: 1,
            only_empty_cells: true,
            busy: false,
            focus_active: false,
            focused_date: None,
            caches: &caches,
            fx: None,
            veil: HeatmapVeil::NONE,
            pending_dates: &pending,
            on_paint: Box::new(|_, _| ()),
            on_erase: Box::new(|_| ()),
            on_focus_date: Box::new(|_| ()),
            on_blur: Box::new(|| ()),
            on_adjust_cell: Box::new(|_, _| ()),
            on_step_brush: Box::new(|_| ()),
        },
        height as f32,
    );

    let rgba = render_element_rgba(elem, width, height, role::BACKDROP_BASE);

    let mut checked_green_cells = 0usize;
    let mut checked_future_cells = 0usize;
    let side = layout.cell_size as u32;

    for (week_idx, week) in grid.weeks.iter().enumerate() {
        for (day_idx, cell) in week.iter().enumerate() {
            if !cell.in_range {
                continue;
            }
            let tl = layout.cell_top_left(week_idx, day_idx);
            let x0 = tl.x.round() as u32;
            let y0 = tl.y.round() as u32;

            if cell.display_level > 0 && cell.locked && cell.planned_count == 0 {
                checked_green_cells += 1;
                let expected = role::HEAT[cell.display_level.min(4) as usize].into_rgba8();
                let expected_rgb = [expected[0], expected[1], expected[2]];
                for py in (y0 + 2)..(y0 + side - 2) {
                    for px in (x0 + 2)..(x0 + side - 2) {
                        let actual = pixel_rgb(&rgba, width, px, py);
                        assert!(
                            max_channel_diff(actual, expected_rgb) <= 1,
                            "green locked cell {} (level {}) pixel ({px},{py}) expected {expected_rgb:?}, got {actual:?}",
                            cell.date,
                            cell.display_level
                        );
                    }
                }
            } else if cell.is_future && cell.locked && cell.display_level == 0 {
                checked_future_cells += 1;
                // Level 0 is translucent, so the pixel is its composite over the canvas.
                let expected =
                    glass::composite_over(role::HEAT[0], role::BACKDROP_BASE).into_rgba8();
                let expected_rgb = [expected[0], expected[1], expected[2]];
                for py in (y0 + 2)..(y0 + side - 2) {
                    for px in (x0 + 2)..(x0 + side - 2) {
                        let actual = pixel_rgb(&rgba, width, px, py);
                        assert!(
                            max_channel_diff(actual, expected_rgb) <= 1,
                            "future locked cell {} pixel ({px},{py}) expected {expected_rgb:?}, got {actual:?}",
                            cell.date
                        );
                    }
                }
            }
        }
    }

    assert_eq!(checked_green_cells, 4, "must inspect all 4 green levels");
    assert!(
        checked_future_cells > 100,
        "must inspect future locked cells"
    );
}

#[test]
fn heatmap_veil_dims_cells_toward_the_surface() {
    let today = NaiveDate::from_ymd_opt(2026, 6, 15).expect("valid date");
    let empty = BTreeMap::new();
    let mut grid = build_calendar_grid(
        YearOption::Specific(2026),
        today,
        &empty,
        &BTreeMap::new(),
        true,
    );
    let (week, day) = (20, 3);
    assert!(grid.weeks[week][day].in_range);
    grid.weeks[week][day].display_level = 4;

    let (width, height) = (900u32, 168u32);
    let layout = compute_heatmap_layout(Size::new(width as f32, height as f32), grid.weeks.len());
    let caches = HeatmapCaches::new();
    let pending = std::collections::BTreeSet::new();
    let render = |veil: HeatmapVeil| {
        let elem: Element<'_, ()> = heatmap_canvas(
            HeatmapCanvas {
                grid: &grid,
                grid_revision: 1,
                only_empty_cells: true,
                busy: false,
                focus_active: false,
                focused_date: None,
                caches: &caches,
                fx: None,
                veil,
                pending_dates: &pending,
                on_paint: Box::new(|_, _| ()),
                on_erase: Box::new(|_| ()),
                on_focus_date: Box::new(|_| ()),
                on_blur: Box::new(|| ()),
                on_adjust_cell: Box::new(|_, _| ()),
                on_step_brush: Box::new(|_| ()),
            },
            height as f32,
        );
        render_element_rgba(elem, width, height, role::SURFACE_SOLID)
    };

    let top_left = layout.cell_top_left(week, day);
    let centre_x = top_left.x + layout.cell_size / 2.0;
    let centre_y = top_left.y + layout.cell_size / 2.0;
    let cell_px = |rgba: &[u8]| pixel_rgb(rgba, width, centre_x as u32, centre_y as u32);
    let gap_px = |rgba: &[u8]| {
        let x = top_left.x + layout.cell_size + layout.gap / 2.0;
        pixel_rgb(rgba, width, x as u32, centre_y as u32)
    };
    let rgb = |color: iced::Color| {
        let c = color.into_rgba8();
        [c[0], c[1], c[2]]
    };

    let clear = render(HeatmapVeil::NONE);
    let dimmed = render(HeatmapVeil {
        dim: 1.0,
        sheen_phase: None,
    });

    let heat = rgb(role::HEAT[4]);
    assert!(max_channel_diff(cell_px(&clear), heat) <= 8);
    assert!(
        max_channel_diff(cell_px(&dimmed), rgb(role::SURFACE_SOLID))
            < max_channel_diff(cell_px(&dimmed), heat),
        "dimmed cell {:?} must sit nearer the surface than {heat:?}",
        cell_px(&dimmed)
    );
    assert_eq!(gap_px(&clear), gap_px(&dimmed), "gaps are not veiled");

    // The sheen band is centred on x = (-0.25 + 1.5 p) w at mid-height and runs at 45 degrees.
    let band_x = centre_x + centre_y - height as f32 / 2.0;
    let on_cell = render(HeatmapVeil {
        dim: 1.0,
        sheen_phase: Some((band_x / width as f32 + 0.25) / 1.5),
    });
    let off_grid = render(HeatmapVeil {
        dim: 1.0,
        sheen_phase: Some(0.0),
    });
    let brightness = |px: [u8; 3]| px.iter().map(|c| u32::from(*c)).sum::<u32>();
    assert!(
        brightness(cell_px(&on_cell)) > brightness(cell_px(&dimmed)),
        "sheen must lighten the cell it crosses"
    );
    assert_eq!(cell_px(&off_grid), cell_px(&dimmed));
    assert_eq!(gap_px(&on_cell), gap_px(&dimmed), "the sheen skips gaps");
}

/// Dim and cross-fade let the glass behind the grid through: no surface paint over it.
#[test]
fn veil_and_crossfade_never_paint_over_the_glass() {
    // The GPU glass as measured behind the grid.
    let glass = iced::Color {
        r: 15.0 / 255.0,
        g: 45.0 / 255.0,
        b: 118.0 / 255.0,
        a: 1.0,
    };
    let today = NaiveDate::from_ymd_opt(2026, 6, 15).expect("valid date");
    let empty = BTreeMap::new();
    let grid = build_calendar_grid(
        YearOption::Specific(2026),
        today,
        &empty,
        &BTreeMap::new(),
        true,
    );
    let (week, day) = (20, 3);
    assert!(grid.weeks[week][day].in_range);
    let (width, height) = (900u32, 168u32);
    let layout = compute_heatmap_layout(Size::new(width as f32, height as f32), grid.weeks.len());
    let caches = HeatmapCaches::new();
    let pending = std::collections::BTreeSet::new();
    let now = Instant::now();
    let render = |dim: f32, fx: Option<&CellFx>| {
        let elem: Element<'_, ()> = heatmap_canvas(
            HeatmapCanvas {
                grid: &grid,
                grid_revision: 1,
                only_empty_cells: true,
                busy: false,
                focus_active: false,
                focused_date: None,
                caches: &caches,
                fx: fx.map(|fx| FxView { fx, now }),
                veil: HeatmapVeil {
                    dim,
                    sheen_phase: None,
                },
                pending_dates: &pending,
                on_paint: Box::new(|_, _| ()),
                on_erase: Box::new(|_| ()),
                on_focus_date: Box::new(|_| ()),
                on_blur: Box::new(|| ()),
                on_adjust_cell: Box::new(|_, _| ()),
                on_step_brush: Box::new(|_| ()),
            },
            height as f32,
        );
        render_element_rgba(elem, width, height, glass)
    };
    let top_left = layout.cell_top_left(week, day);
    let centre_y = (top_left.y + layout.cell_size / 2.0) as u32;
    let centre_x = (top_left.x + layout.cell_size / 2.0) as u32;

    let dimmed = render(1.0, None);
    let cell = pixel_rgb(&dimmed, width, centre_x, centre_y);
    assert!(
        max_channel_diff(cell, [22, 52, 122]) <= 3,
        "dimmed empty cell {cell:?} must be a fainter cell on the glass"
    );

    let mut fx = CellFx::new(7);
    fx.spawn_refresh(now, vec![((week, day), 0, 4)]);
    let clear = render(0.0, None);
    let fading = render(0.0, Some(&fx));
    // The first pixel of the gap on either side of the cross-fading cell.
    for x in [top_left.x as u32 - 1, (top_left.x + layout.cell_size) as u32] {
        assert_eq!(
            pixel_rgb(&clear, width, x, centre_y),
            pixel_rgb(&fading, width, x, centre_y),
            "gap pixel at x = {x} beside a cross-fading cell"
        );
    }
}

#[test]
fn veil_keeps_overlay_on_top() {
    let today = NaiveDate::from_ymd_opt(2026, 6, 15).expect("valid date");
    let empty = BTreeMap::new();
    let grid = build_calendar_grid(
        YearOption::Specific(2026),
        today,
        &empty,
        &BTreeMap::new(),
        true,
    );
    let (width, height) = (900u32, 168u32);
    let size = Size::new(width as f32, height as f32);
    let layout = compute_heatmap_layout(size, grid.weeks.len());
    let half = layout.cell_size / 2.0;
    let hovered = layout.cell_top_left(20, 4);
    let fading = layout.cell_top_left(40, 3);
    // At t = 0 an adjust still paints the old level 4 fill from the live fx layer.
    let now = Instant::now();
    let mut fx = CellFx::new(7);
    fx.spawn_adjust(now, (40, 3), 4, 0, -1);
    let caches = HeatmapCaches::new();
    let pending = std::collections::BTreeSet::new();

    // Puts the sheen band, the one thing the veil layer still paints, under the tooltip.
    let band_x = hovered.x + half + (hovered.y - 17.0) - height as f32 / 2.0;
    let across_tooltip = (band_x / width as f32 + 0.25) / 1.5;

    let render = |dim: f32| {
        let elem: Element<'_, ()> = heatmap_canvas(
            HeatmapCanvas {
                grid: &grid,
                grid_revision: 1,
                only_empty_cells: true,
                busy: false,
                focus_active: false,
                focused_date: None,
                caches: &caches,
                fx: Some(FxView { fx: &fx, now }),
                veil: HeatmapVeil {
                    dim,
                    sheen_phase: (dim > 0.0).then_some(across_tooltip),
                },
                pending_dates: &pending,
                on_paint: Box::new(|_, _| ()),
                on_erase: Box::new(|_| ()),
                on_focus_date: Box::new(|_| ()),
                on_blur: Box::new(|| ()),
                on_adjust_cell: Box::new(|_, _| ()),
                on_step_brush: Box::new(|_| ()),
            },
            height as f32,
        );
        let mut renderer = headless_renderer(13.0);
        let mut ui = UserInterface::build(elem, size, Cache::new(), &mut renderer);
        let position = Point::new(hovered.x + half, hovered.y + half);
        let cursor = iced::mouse::Cursor::Available(position);
        let _ = ui.update(
            &[iced::Event::Mouse(iced::mouse::Event::CursorMoved { position })],
            cursor,
            &mut renderer,
            &mut iced_runtime::core::clipboard::Null,
            &mut Vec::new(),
        );
        ui.draw(
            &mut renderer,
            &theme::dark_theme(),
            &iced_runtime::core::renderer::Style {
                text_color: role::LABEL,
            },
            cursor,
        );
        renderer.screenshot(iced::Size::new(width, height), 1.0, role::BACKDROP_BASE)
    };
    let clear = render(0.0);
    let dimmed = render(1.0);

    // The tooltip is 24 px tall, 6 px above the hovered cell, and covers whole cells. Its
    // fill is 96% opaque, hence the one-step tolerance.
    let centre = (hovered.x + half) as u32;
    let top = hovered.y as u32;
    for y in top - 28..top - 8 {
        for x in centre - 70..centre + 70 {
            let before = pixel_rgb(&clear, width, x, y);
            let after = pixel_rgb(&dimmed, width, x, y);
            assert!(
                max_channel_diff(before, after) <= 1,
                "tooltip pixel ({x},{y}) is veiled: {before:?} -> {after:?}"
            );
        }
    }

    let fx_px = |rgba: &[u8]| {
        pixel_rgb(rgba, width, (fading.x + half) as u32, (fading.y + half) as u32)
    };
    let rgb = |color: iced::Color| {
        let c = color.into_rgba8();
        [c[0], c[1], c[2]]
    };
    let heat = rgb(role::HEAT[4]);
    assert!(max_channel_diff(fx_px(&clear), heat) <= 8);
    let faded = rgb(glass::composite_over(
        role::HEAT[4].scale_alpha(0.45),
        role::BACKDROP_BASE,
    ));
    assert!(
        max_channel_diff(fx_px(&dimmed), faded) <= 8,
        "live fx cell {:?} must be dimmed with the rest",
        fx_px(&dimmed)
    );
}

#[test]
fn r3_canvas_borders_are_symmetric_and_unclipped() {
    let bg_surface_rgb = {
        let c = role::SURFACE_SOLID.into_rgba8();
        [c[0], c[1], c[2]]
    };
    let bg_canvas_rgb = {
        let c = role::BACKDROP_BASE.into_rgba8();
        [c[0], c[1], c[2]]
    };

    // 1. HoldConfirmButton ("Giữ để Push" Primary & "Xóa draft" Danger ghost)
    for (label, holding, tone, ghost, height) in [
        ("Giữ để Push", "Đang xác nhận Push…", HoldTone::Primary, false, 34.0_f32),
        ("Xóa draft", "Đang xóa…", HoldTone::Danger, true, 28.0_f32),
    ] {
        let state = HoldConfirmState::new(Duration::from_millis(900));
        let btn = hold_confirm_button(
            HoldConfirmButton::new(&state, label, holding, (), ())
                .tone(tone)
                .ghost(ghost)
                .height(height),
            Length::Shrink,
        );
        let pad = 12u32;
        let wrapped: Element<'_, ()> = iced::widget::container(btn)
            .padding(pad as u16)
            .style(|_| iced::widget::container::Style {
                background: Some(Background::Color(role::SURFACE_SOLID)),
                ..iced::widget::container::Style::default()
            })
            .into();

        let (node, _, _) = measure_and_audit(wrapped, Size::new(320.0, 80.0), label);
        let btn_bounds = node.children()[0].bounds();
        let bx = (pad as f32).round() as u32;
        let by = (pad as f32).round() as u32;
        let bw = btn_bounds.width.floor() as u32;
        let bh = btn_bounds.height.round() as u32;

        let state2 = HoldConfirmState::new(Duration::from_millis(900));
        let btn2 = hold_confirm_button(
            HoldConfirmButton::new(&state2, label, holding, (), ())
                .tone(tone)
                .ghost(ghost)
                .height(height),
            Length::Shrink,
        );
        let wrapped2: Element<'_, ()> = iced::widget::container(btn2)
            .padding(pad as u16)
            .style(|_| iced::widget::container::Style {
                background: Some(Background::Color(role::SURFACE_SOLID)),
                ..iced::widget::container::Style::default()
            })
            .into();
        let rgba = render_element_rgba(wrapped2, 320, 80, role::SURFACE_SOLID);

        let mid_x = bx + bw / 2;
        let mid_y = by + bh / 2;
        let top_px = pixel_rgb(&rgba, 320, mid_x, by);
        let bottom_px = pixel_rgb(&rgba, 320, mid_x, by + bh - 1);
        let left_px = pixel_rgb(&rgba, 320, bx, mid_y);
        let right_px = pixel_rgb(&rgba, 320, bx + bw - 1, mid_y);

        assert_ne!(top_px, bg_surface_rgb, "{label}: top border missing");
        assert_ne!(bottom_px, bg_surface_rgb, "{label}: bottom border missing");
        assert_ne!(left_px, bg_surface_rgb, "{label}: left border missing");
        assert_ne!(right_px, bg_surface_rgb, "{label}: right border missing");
        assert!(
            max_channel_diff(top_px, bottom_px) <= 2,
            "{label}: top {top_px:?} vs bottom {bottom_px:?} border asymmetric"
        );
        assert!(
            max_channel_diff(left_px, right_px) <= 2,
            "{label}: left {left_px:?} vs right {right_px:?} border asymmetric"
        );
    }

    // 2. autofill_modal_overlay (MiniHeatmapPreview corner level-0 cell borders)
    {
        let modal_state = AutoFillModalState::default();
        let make_modal = || {
            autofill_modal_overlay(AutoFillModalProps {
                state: &modal_state,
                busy: false,
                year_label: "2026",
                preview_plan: None,
                on_close: (),
                on_absorb_click: (),
                on_select_mode: |_| (),
                on_pixel_text_change: |_| (),
                on_from_date_change: |_| (),
                on_to_date_change: |_| (),
                on_min_commits_change: |_| (),
                on_max_commits_change: |_| (),
                on_density_slider_change: |_| (),
                on_toggle_only_empty_cells: |_| (),
                on_toggle_reduce_weekends: |_| (),
                on_apply: (),
                progress: 1.0,
                closing: false,
            })
        };
        fn find_size_bounds(node: &Node, origin: Point, target: Size) -> Option<Rectangle> {
            let abs = Rectangle {
                x: origin.x + node.bounds().x,
                y: origin.y + node.bounds().y,
                width: node.bounds().width,
                height: node.bounds().height,
            };
            if (abs.width - target.width).abs() <= 0.5 && (abs.height - target.height).abs() <= 0.5
            {
                return Some(abs);
            }
            for child in node.children() {
                if let Some(found) = find_size_bounds(child, abs.position(), target) {
                    return Some(found);
                }
            }
            None
        }
        // 20 cols * 13 + 19 * 4 = 336.0; 7 rows * 13 + 6 * 4 = 115.0
        let padded_modal = |pad_top: f32| -> Element<'_, ()> {
            iced::widget::container(make_modal())
                .padding(iced::Padding::ZERO.top(pad_top))
                .into()
        };
        let preview_bounds = |pad_top: f32| {
            let (node, _, _) =
                measure_and_audit(padded_modal(pad_top), Size::new(700.0, 640.0), "mini_preview");
            find_size_bounds(&node, Point::ORIGIN, Size::new(336.0, 115.0))
                .expect("MiniHeatmapPreview canvas bounds")
        };
        // Centering can put the canvas between pixel rows, where the top and bottom strokes
        // get different coverage. Nudge it onto whole pixels before comparing them; the
        // centered modal moves by half of the added top padding.
        let pad_top = 2.0 * (1.0 - preview_bounds(0.0).y.fract()).fract();
        let canvas_bounds = preview_bounds(pad_top);
        assert_eq!(canvas_bounds.y.fract(), 0.0, "preview must be pixel aligned");
        let rgba = render_element_rgba(padded_modal(pad_top), 700, 640, role::BACKDROP_BASE);

        // Top-left cell (0,0) and bottom-right cell (19,6)
        for (col, row) in [(0u32, 0u32), (19u32, 6u32)] {
            let cx = canvas_bounds.x.round() as u32 + col * 17;
            let cy = canvas_bounds.y.round() as u32 + row * 17;
            let top_px = pixel_rgb(&rgba, 700, cx + 6, cy);
            let bottom_px = pixel_rgb(&rgba, 700, cx + 6, cy + 12);
            let left_px = pixel_rgb(&rgba, 700, cx, cy + 6);
            let right_px = pixel_rgb(&rgba, 700, cx + 12, cy + 6);

            assert_ne!(top_px, bg_canvas_rgb, "mini preview ({col},{row}) top border missing");
            assert_ne!(bottom_px, bg_canvas_rgb, "mini preview ({col},{row}) bottom border missing");
            assert_ne!(left_px, bg_canvas_rgb, "mini preview ({col},{row}) left border missing");
            assert_ne!(right_px, bg_canvas_rgb, "mini preview ({col},{row}) right border missing");
            assert!(
                max_channel_diff(top_px, bottom_px) <= 2,
                "mini preview ({col},{row}) top {top_px:?} vs bottom {bottom_px:?} asymmetric"
            );
            assert!(
                max_channel_diff(left_px, right_px) <= 2,
                "mini preview ({col},{row}) left {left_px:?} vs right {right_px:?} asymmetric"
            );
        }
    }
}

#[test]
fn export_round_snapshots_when_enabled() {
    if std::env::var_os("GIT_CANVAS_RENDER_SNAPSHOTS").is_none() {
        return;
    }

    let out_dir = std::env::var_os("GIT_CANVAS_RENDER_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("git-canvas-renders"));
    std::fs::create_dir_all(&out_dir).expect("create GIT_CANVAS_RENDER_DIR");

    let write_png = |filename: &str, width: u32, height: u32, rgba: Vec<u8>| {
        let png = encode_rgba_png(width, height, &rgba);
        std::fs::write(out_dir.join(filename), png).expect("write audit snapshot png");
    };

    for (name, app) in build_audit_states() {
        for (w, h, tag) in [(1360u32, 900u32, "1360x900"), (960u32, 680u32, "960x680")] {
            let rgba = render_element_rgba(app.view(), w, h, role::BACKDROP_BASE);
            write_png(&format!("{name}_{tag}.png"), w, h, rgba);
        }
    }

    // Close-up widget PNGs
    {
        let hold_state = HoldConfirmState::new(Duration::from_millis(900));
        let push_btn = iced::widget::container(hold_confirm_button(
            HoldConfirmButton::new(
                &hold_state,
                "Giữ để Push",
                "Đang xác nhận Push…",
                (),
                (),
            )
            .tone(HoldTone::Primary)
            .height(34.0),
            Length::Shrink,
        ))
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| iced::widget::container::Style {
            background: Some(Background::Color(role::SURFACE_SOLID)),
            ..iced::widget::container::Style::default()
        });
        write_png(
            "widget_hold_push.png",
            260,
            80,
            render_element_rgba(push_btn.into(), 260, 80, role::SURFACE_SOLID),
        );

        let mut holding_state = HoldConfirmState::new(Duration::from_millis(900));
        let t0 = Instant::now();
        holding_state.start(t0);
        for at in (45..=495).step_by(50) {
            assert!(!holding_state.advance(t0 + Duration::from_millis(at)));
        }
        let push_holding_btn = iced::widget::container(hold_confirm_button(
            HoldConfirmButton::new(
                &holding_state,
                "Giữ để Push",
                "Đang xác nhận Push…",
                (),
                (),
            )
            .tone(HoldTone::Primary)
            .height(34.0),
            Length::Shrink,
        ))
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| iced::widget::container::Style {
            background: Some(Background::Color(role::SURFACE_SOLID)),
            ..iced::widget::container::Style::default()
        });
        write_png(
            "widget_hold_push_holding.png",
            260,
            80,
            render_element_rgba(push_holding_btn.into(), 260, 80, role::SURFACE_SOLID),
        );

        let push_disabled_btn = iced::widget::container(hold_confirm_button(
            HoldConfirmButton::new(
                &hold_state,
                "Giữ để Push",
                "Đang xác nhận Push…",
                (),
                (),
            )
            .tone(HoldTone::Primary)
            .disabled(true)
            .height(34.0),
            Length::Shrink,
        ))
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| iced::widget::container::Style {
            background: Some(Background::Color(role::SURFACE_SOLID)),
            ..iced::widget::container::Style::default()
        });
        write_png(
            "widget_hold_push_disabled.png",
            260,
            80,
            render_element_rgba(push_disabled_btn.into(), 260, 80, role::SURFACE_SOLID),
        );

        let clear_btn = iced::widget::container(hold_confirm_button(
            HoldConfirmButton::new(&hold_state, "Xóa draft", "Đang xóa…", (), ())
                .tone(HoldTone::Danger)
                .ghost(true)
                .height(28.0),
            Length::Shrink,
        ))
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| iced::widget::container::Style {
            background: Some(Background::Color(role::SURFACE_SOLID)),
            ..iced::widget::container::Style::default()
        });
        write_png(
            "widget_hold_clear.png",
            220,
            72,
            render_element_rgba(clear_btn.into(), 220, 72, role::SURFACE_SOLID),
        );
    }

    {
        let today = NaiveDate::from_ymd_opt(2026, 6, 15).expect("date");
        let mut fetched = BTreeMap::new();
        for (d, c) in [
            ("2026-02-02", 1u32),
            ("2026-02-09", 4u32),
            ("2026-02-16", 8u32),
            ("2026-02-23", 12u32),
            ("2026-03-02", 6u32),
            ("2026-03-03", 10u32),
        ] {
            fetched.insert(
                d.to_string(),
                DayContribution {
                    date: d.to_string(),
                    count: c,
                    level: 2,
                },
            );
        }
        let mut draft = BTreeMap::new();
        draft.insert("2026-06-12".to_string(), 4);
        let grid = build_calendar_grid(YearOption::Specific(2026), today, &fetched, &draft, true);
        let caches = HeatmapCaches::new();
        let pending = std::collections::BTreeSet::new();
        let elem: Element<'_, ()> = iced::widget::container(heatmap_canvas(
            HeatmapCanvas {
                grid: &grid,
                grid_revision: 1,
                only_empty_cells: true,
                busy: false,
                focus_active: false,
                focused_date: None,
                caches: &caches,
                fx: None,
                veil: HeatmapVeil::NONE,
                pending_dates: &pending,
                on_paint: Box::new(|_, _| ()),
                on_erase: Box::new(|_| ()),
                on_focus_date: Box::new(|_| ()),
                on_blur: Box::new(|| ()),
                on_adjust_cell: Box::new(|_, _| ()),
                on_step_brush: Box::new(|_| ()),
            },
            168.0,
        ))
        .padding(12)
        .style(|_| iced::widget::container::Style {
            background: Some(Background::Color(role::SURFACE_SOLID)),
            ..iced::widget::container::Style::default()
        })
        .into();
        write_png(
            "widget_heatmap_only_empty.png",
            924,
            192,
            render_element_rgba(elem, 924, 192, role::SURFACE_SOLID),
        );
    }

    {
        let mut app = configure_synced_app("ThuanTran260", &[], 0);
        let _ = app.update(Message::OpenAutoFillModal);
        let _ = app.update(Message::AutoFillSelectMode(AutoFillMode::TextPixel));
        let _ = app.update(Message::AutoFillPixelTextInput("HELLO".to_string()));
        let modal_elem = autofill_modal_overlay(AutoFillModalProps {
            state: &app.autofill_modal,
            busy: false,
            year_label: &app.year_label_cache,
            preview_plan: app.autofill_preview_cache.as_ref(),
            on_close: Message::CloseAutoFillModal,
            on_absorb_click: Message::AutoFillModalAbsorbClick,
            on_select_mode: Message::AutoFillSelectMode,
            on_pixel_text_change: Message::AutoFillPixelTextInput,
            on_from_date_change: Message::AutoFillFromDateInput,
            on_to_date_change: Message::AutoFillToDateInput,
            on_min_commits_change: Message::AutoFillMinCommitsInput,
            on_max_commits_change: Message::AutoFillMaxCommitsInput,
            on_density_slider_change: Message::AutoFillDensitySlider,
            on_toggle_only_empty_cells: Message::AutoFillToggleOnlyEmptyCells,
            on_toggle_reduce_weekends: Message::AutoFillToggleReduceWeekends,
            on_apply: Message::ApplyAutoFill,
            progress: 1.0,
            closing: false,
        });
        write_png(
            "widget_autofill_preview.png",
            640,
            600,
            render_element_rgba(modal_elem, 640, 600, role::BACKDROP_BASE),
        );
    }
}

#[test]
fn r4_liquid_glass_surfaces_render_gradients_specular_rims_and_shadow_budget() {
    use iced::widget::{button, container, space};

    let theme = theme::dark_theme();

    // Non-floating surfaces have zero shadow; floating overlays stay <= 16.0 blur_radius.
    assert_eq!(glass::card_style(&theme).shadow.color.a, 0.0);
    assert_eq!(glass::sub_card_style(&theme).shadow.color.a, 0.0);
    assert_eq!(glass::elevated_panel_style(&theme).shadow.color.a, 0.0);
    assert_eq!(glass::header_bar_style(&theme).shadow.color.a, 0.0);
    assert!(glass::modal_card_style(&theme).shadow.blur_radius <= 16.0);
    assert!(glass::drawer_panel_style(1.0)(&theme).shadow.blur_radius <= 16.0);
    assert!(glass::toast_card_style(&theme).shadow.blur_radius <= 16.0);
    assert!(glass::pick_list_menu_style(&theme).shadow.blur_radius <= 16.0);

    // Render a Liquid Glass card at (10..210, 10..110) on BG_CANVAS and verify top sheen > mid body
    // and crisp 1px specular rim on top/bottom/left/right.
    let card: Element<'_, ()> = container(
        container(space::Space::new())
            .width(Length::Fixed(200.0))
            .height(Length::Fixed(100.0))
            .style(glass::card_style),
    )
    .padding(10)
    .into();
    let card_rgba = render_element_rgba(card, 220, 120, role::BACKDROP_BASE);
    let canvas = role::BACKDROP_BASE.into_rgba8();
    let bg_canvas_rgb = [canvas[0], canvas[1], canvas[2]];

    // Specular rim at (110, 10), (110, 109), (10, 60), (209, 60)
    for (rx, ry) in [(110, 10), (110, 109), (10, 60), (209, 60)] {
        let rim = pixel_rgb(&card_rgba, 220, rx, ry);
        assert_ne!(rim, bg_canvas_rgb, "missing glass rim at ({rx},{ry})");
    }

    // Top specular band (y = 12) must be strictly brighter than mid-card body (y = 75).
    let top_band = pixel_rgb(&card_rgba, 220, 110, 12);
    let mid_body = pixel_rgb(&card_rgba, 220, 110, 75);
    let lum = |rgb: [u8; 3]| -> u16 { u16::from(rgb[0]) + u16::from(rgb[1]) + u16::from(rgb[2]) };
    assert!(
        lum(top_band) > lum(mid_body),
        "expected Liquid Glass top specular reflection ({top_band:?}) brighter than mid body ({mid_body:?})"
    );

    // The primary button is a flat accent fill; the secondary one stays top-lit glass.
    // Headless buttons draw as disabled, so paint each `Active` style on a container.
    let swatch = |style: button::Style| {
        container(space::Space::new())
            .width(Length::Fixed(110.0))
            .height(Length::Fixed(34.0))
            .style(move |_| container::Style {
                background: style.background,
                border: style.border,
                ..container::Style::default()
            })
    };
    let buttons_elem: Element<'_, ()> = iced::widget::row![
        swatch(glass::primary_button_style(&theme, button::Status::Active)),
        swatch(glass::secondary_button_style(&theme, button::Status::Active)),
    ]
    .spacing(12)
    .padding(10)
    .into();
    let btn_rgba = render_element_rgba(buttons_elem, 260, 60, role::BACKDROP_BASE);
    let pri_top = pixel_rgb(&btn_rgba, 260, 65, 12);
    let pri_bot = pixel_rgb(&btn_rgba, 260, 65, 41);
    let primary = theme::role::PRIMARY.into_rgba8();
    let primary_rgb = [primary[0], primary[1], primary[2]];
    assert_eq!([pri_top, pri_bot], [primary_rgb; 2], "primary must be solid");
    let sec_top = pixel_rgb(&btn_rgba, 260, 187, 12);
    let sec_bot = pixel_rgb(&btn_rgba, 260, 187, 41);
    assert!(
        lum(sec_top) > lum(sec_bot),
        "expected secondary glass top ({sec_top:?}) > bottom ({sec_bot:?})"
    );

    // Full app render at 1120x740 with drawer and autofill modal renders cleanly without panic.
    let mut app_drawer = configure_synced_app("ThuanTran260", &[], 1);
    let _ = app_drawer.update(Message::ToggleDrawer(DrawerTab::Guide));
    tick_frames(&mut app_drawer, 45);
    let drawer_rgba = render_element_rgba(app_drawer.view(), 1120, 740, role::BACKDROP_BASE);
    assert_eq!(drawer_rgba.len(), 1120 * 740 * 4);
}

#[test]
fn r5_tiny_skia_damage_and_frame_budget() {
    use iced::advanced::Renderer as _;

    let size = COMPACT_DEFAULT_VIEWPORT;
    let phys = iced::Size::new(size.width as u32, size.height as u32);
    let app_theme = theme::dark_theme();
    let style = iced_runtime::core::renderer::Style {
        text_color: role::LABEL,
    };

    // 1. Unchanged frame damage on main canvas.
    let app_idle = configure_synced_app("ThuanTran260", &[], 1);
    let mut renderer = headless_renderer(13.0);
    let mut ui1 = UserInterface::build(app_idle.view(), size, Cache::new(), &mut renderer);
    ui1.draw(
        &mut renderer,
        &app_theme,
        &style,
        iced::mouse::Cursor::Unavailable,
    );
    let prev_layers = theme::skia(&mut renderer).layers().to_vec();
    let cache = ui1.into_cache();

    renderer.reset(Rectangle::with_size(size));
    let mut ui2 = UserInterface::build(app_idle.view(), size, cache, &mut renderer);
    ui2.draw(
        &mut renderer,
        &app_theme,
        &style,
        iced::mouse::Cursor::Unavailable,
    );
    let next_layers = theme::skia(&mut renderer).layers().to_vec();

    let unchanged_damage = iced_tiny_skia::graphics::damage::diff(
        &prev_layers,
        &next_layers,
        |layer| vec![layer.bounds],
        iced_tiny_skia::Layer::damage,
    );
    let grouped_unchanged = iced_tiny_skia::graphics::damage::group(
        unchanged_damage.clone(),
        Rectangle::with_size(size),
    );
    drop(ui2);

    // Measure empty-screen screenshot() allocation + BGRA->RGBA overhead.
    let blank_elem = || -> Element<'static, ()> {
        iced::widget::container(iced::widget::space::Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };
    let mut blank_r = headless_renderer(13.0);
    let mut blank_ui = UserInterface::build(blank_elem(), size, Cache::new(), &mut blank_r);
    blank_ui.draw(
        &mut blank_r,
        &app_theme,
        &style,
        iced::mouse::Cursor::Unavailable,
    );
    let _ = blank_r.screenshot(phys, 1.0, role::BACKDROP_BASE);
    let mut blank_cache = blank_ui.into_cache();
    let blank_start = Instant::now();
    for _ in 0..10 {
        blank_r.reset(Rectangle::with_size(size));
        let mut ui = UserInterface::build(blank_elem(), size, blank_cache, &mut blank_r);
        ui.draw(
            &mut blank_r,
            &app_theme,
            &style,
            iced::mouse::Cursor::Unavailable,
        );
        let _ = blank_r.screenshot(phys, 1.0, role::BACKDROP_BASE);
        blank_cache = ui.into_cache();
    }
    let blank_screenshot_ms = blank_start.elapsed().as_secs_f64() * 1000.0 / 10.0;

    // Helper closure-macro to avoid lifetime issues with Element<'_, Message>.
    macro_rules! bench_app_frames {
        ($app:expr, $frames:expr, $on_frame:expr) => {{
            let mut r = headless_renderer(13.0);
            let mut ui_cache = Cache::new();
            // Warmup frame (glyph + static caches).
            let mut warmup_ui = UserInterface::build($app.view(), size, ui_cache, &mut r);
            warmup_ui.draw(
                &mut r,
                &app_theme,
                &style,
                iced::mouse::Cursor::Unavailable,
            );
            let _ = r.screenshot(phys, 1.0, role::BACKDROP_BASE);
            let mut prev = theme::skia(&mut r).layers().to_vec();
            ui_cache = warmup_ui.into_cache();

            let mut total_ui_secs = 0.0_f64;
            let mut total_full_secs = 0.0_f64;
            let mut total_damage_area = 0.0_f32;
            let mut last_grouped = Vec::new();
            for i in 0..$frames {
                ($on_frame)(&mut $app, i);
                let frame_start = Instant::now();
                r.reset(Rectangle::with_size(size));
                let mut ui = UserInterface::build($app.view(), size, ui_cache, &mut r);
                ui.draw(
                    &mut r,
                    &app_theme,
                    &style,
                    iced::mouse::Cursor::Unavailable,
                );
                let cur = theme::skia(&mut r).layers().to_vec();
                let dmg = iced_tiny_skia::graphics::damage::diff(
                    &prev,
                    &cur,
                    |layer| vec![layer.bounds],
                    iced_tiny_skia::Layer::damage,
                );
                let grouped = iced_tiny_skia::graphics::damage::group(
                    dmg,
                    Rectangle::with_size(size),
                );
                total_ui_secs += frame_start.elapsed().as_secs_f64();
                total_damage_area += grouped.iter().map(|rc| rc.width * rc.height).sum::<f32>();
                last_grouped = grouped;
                prev = cur;
                let _rgba = r.screenshot(phys, 1.0, role::BACKDROP_BASE);
                total_full_secs += frame_start.elapsed().as_secs_f64();
                ui_cache = ui.into_cache();
            }
            let ui_ms = total_ui_secs * 1000.0 / ($frames as f64);
            let full_ms = total_full_secs * 1000.0 / ($frames as f64);
            let scene_ms = (full_ms - blank_screenshot_ms).max(0.0);
            let avg_dmg_area = total_damage_area / ($frames as f32);
            (ui_ms, scene_ms, full_ms, avg_dmg_area, last_grouped)
        }};
    }

    // 2. Drawer open benchmark (10 frames).
    let mut app_drawer = configure_synced_app("ThuanTran260", &[], 1);
    let _ = app_drawer.update(Message::ToggleDrawer(DrawerTab::Guide));
    tick_frames(&mut app_drawer, 45);
    let (drawer_ui_ms, drawer_scene_ms, drawer_full_ms, drawer_dmg_area, _) =
        bench_app_frames!(app_drawer, 10, |_, _| {});

    // 3. AutoFill modal open benchmark (10 frames).
    let mut app_modal = configure_synced_app("ThuanTran260", &[], 1);
    let _ = app_modal.update(Message::SelectStep(StepId::Paint));
    let _ = app_modal.update(Message::OpenAutoFillModal);
    tick_frames(&mut app_modal, 45);
    let (modal_ui_ms, modal_scene_ms, modal_full_ms, modal_dmg_area, _) =
        bench_app_frames!(app_modal, 10, |_, _| {});

    // 4. Single-cell HeatmapPaint FX benchmark (10 frames @ 16ms).
    let mut app_paint = configure_synced_app("ThuanTran260", &[], 1);
    let _ = app_paint.update(Message::SelectStep(StepId::Paint));
    tick_frames(&mut app_paint, 80);
    assert!(
        !app_paint.needs_animation_frames(),
        "SelectStep transition must settle before paint_fx bench"
    );
    let _ = app_paint.update(Message::SetBrushCount(4));
    let target_day = days_ago(&app_paint, 3);
    let _ = app_paint.update(Message::HeatmapPaint(target_day, PaintOrigin::Press));
    let paint_t0 = Instant::now().max(app_paint.fx_now);
    let _ = app_paint.update(Message::AnimationTick(paint_t0));
    assert!(
        app_paint.needs_animation_frames(),
        "single-cell HeatmapPaint must trigger live cell_fx animation"
    );
    let (paint_ui_ms, paint_scene_ms, paint_full_ms, paint_dmg_area, paint_grouped) =
        bench_app_frames!(app_paint, 10, |a: &mut App, i| {
            let _ = a.update(Message::AnimationTick(
                paint_t0 + Duration::from_millis((i as u64 + 1) * 16),
            ));
        });

    eprintln!(
        "[r5] unchanged_raw={} unchanged_grouped={} blank_screenshot={blank_screenshot_ms:.2}ms/frame drawer=(ui={drawer_ui_ms:.2}ms scene={drawer_scene_ms:.2}ms full={drawer_full_ms:.2}ms dmg={drawer_dmg_area:.0}px2) modal=(ui={modal_ui_ms:.2}ms scene={modal_scene_ms:.2}ms full={modal_full_ms:.2}ms dmg={modal_dmg_area:.0}px2) paint_fx=(ui={paint_ui_ms:.2}ms scene={paint_scene_ms:.2}ms full={paint_full_ms:.2}ms dmg={paint_dmg_area:.0}px2)",
        unchanged_damage.len(),
        grouped_unchanged.len(),
    );

    assert!(
        unchanged_damage.is_empty(),
        "unchanged frame must produce empty damage, got {} raw regions: {unchanged_damage:?}",
        unchanged_damage.len()
    );
    assert!(
        grouped_unchanged.is_empty(),
        "unchanged frame must produce empty grouped damage"
    );
    assert_eq!(
        drawer_dmg_area, 0.0,
        "settled drawer frame must produce zero damage, got {drawer_dmg_area:.0}px2"
    );
    assert_eq!(
        modal_dmg_area, 0.0,
        "settled modal frame must produce zero damage, got {modal_dmg_area:.0}px2"
    );
    assert!(
        paint_dmg_area < 40_000.0,
        "single-cell paint_fx damage {paint_dmg_area:.0}px2 exceeded 40000px2 budget; grouped={paint_grouped:?}"
    );

    if !cfg!(debug_assertions) {
        assert!(
            drawer_ui_ms < 5.0,
            "drawer release ui_ms {drawer_ui_ms:.2}ms exceeded 5ms budget"
        );
        assert!(
            modal_ui_ms < 5.0,
            "modal release ui_ms {modal_ui_ms:.2}ms exceeded 5ms budget"
        );
        assert!(
            paint_ui_ms < 5.0,
            "paint_fx release ui_ms {paint_ui_ms:.2}ms exceeded 5ms budget"
        );
        assert!(
            drawer_scene_ms < 45.0,
            "drawer dual-layer full-viewport release scene_ms {drawer_scene_ms:.2}ms exceeded 45ms budget"
        );
        assert!(
            modal_scene_ms < 45.0,
            "modal dual-layer full-viewport release scene_ms {modal_scene_ms:.2}ms exceeded 45ms budget"
        );
        assert!(
            paint_scene_ms < 25.0,
            "paint_fx release scene_ms {paint_scene_ms:.2}ms exceeded 25ms budget"
        );
    }
}

// ---- Source audits (spec §4.2 and §4.4) ----

/// `(path relative to src, source)` of every Rust file in the crate.
fn crate_sources() -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).expect("read source dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                walk(&path, root, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let name = path.strip_prefix(root).expect("under src");
                let name = name.to_string_lossy().replace('\\', "/");
                let source = std::fs::read_to_string(&path).expect("read source");
                out.push((name, source.replace("\r\n", "\n")));
            }
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    walk(&root, &root, &mut out);
    out.sort();
    assert!(out.len() > 20, "source scan found only {} files", out.len());
    out
}

/// The source above the file's test module.
pub(crate) fn without_tests(source: &str) -> &str {
    let mut offset = 0;
    while let Some(found) = source[offset..].find("#[cfg(test)]\n") {
        let start = offset + found;
        offset = start + "#[cfg(test)]\n".len();
        let item = source[offset..].lines().next().unwrap_or_default();
        if item.starts_with("mod ") || item.starts_with("pub(crate) mod ") {
            return &source[..start];
        }
    }
    source
}

/// Whether `source` builds a colour from a literal with `constructor`.
fn builds_literal_colour(source: &str, constructor: &str) -> bool {
    source
        .match_indices(constructor)
        .any(|(at, _)| source[at + constructor.len()..].trim_start().starts_with(|c: char| c.is_ascii_digit()))
}

#[test]
fn no_hex_colours_outside_theme() {
    let offenders: Vec<String> = crate_sources()
        .into_iter()
        .filter(|(name, _)| name != "theme.rs")
        .filter(|(_, source)| {
            [
                concat!("color!", "("),
                concat!("Color::from_rgb8", "("),
                concat!("Color::from_rgba8", "("),
            ]
            .iter()
            .any(|constructor| builds_literal_colour(source, constructor))
        })
        .map(|(name, _)| name)
        .collect();
    assert!(offenders.is_empty(), "literal colours outside theme.rs: {offenders:?}");
}

#[test]
fn no_legacy_colors_module() {
    let legacy = concat!("colors", "::");
    let mut offenders: Vec<String> = Vec::new();
    for (name, source) in crate_sources() {
        if name == "theme.rs" {
            assert!(
                !source.contains(concat!("mod ", "colors")),
                "the legacy alias module is still in theme.rs"
            );
        } else if source.contains(legacy) {
            offenders.push(name);
        }
    }
    assert!(offenders.is_empty(), "legacy colour names in: {offenders:?}");
}

/// `(file, function, uses)`: the only places data is set in the mono face — dates,
/// times, commit messages, counts in tables, SHAs, paths and the commands shown as code.
const MONO_DATA_SITES: &[(&str, &str, usize)] = &[
    // Date range fields.
    ("views/autofill_modal.rs", "autofill_modal_overlay", 2),
    // Schedule hours and templates, the commit table and the manual git commands.
    ("views/steps/step_commits.rs", "commits_detail", 7),
    ("views/steps/step_commits.rs", "step_commits", 2),
    // Planned dates and counts.
    ("views/steps/step_paint.rs", "day_rows", 2),
    ("views/steps/step_paint.rs", "stat_row", 1),
    // Path, HEAD, remote URL and commit counts.
    ("views/steps/step_repo.rs", "repo_detail", 7),
    // Repository path and remote URL fields.
    ("views/steps/step_repo.rs", "step_repo", 3),
    // Local folder path.
    ("views/target_repo_card.rs", "target_repo_card", 2),
];

/// Explore files that draw code or paths, which may use the mono face anywhere.
const MONO_CODE_FILES: &[&str] = &[
    "explore/card_above.rs",
    "explore/card_body.rs",
    "explore/card_view.rs",
    "explore/diff_text.rs",
    "explore/scene.rs",
    "explore/side.rs",
];

#[test]
fn mono_font_only_in_data_sites() {
    let mut found: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (name, source) in crate_sources() {
        if name == "theme.rs" || MONO_CODE_FILES.contains(&name.as_str()) {
            continue;
        }
        let mut function = String::new();
        for line in without_tests(&source).lines() {
            let line = line.trim_start();
            if line.starts_with("//") || line.starts_with("use ") {
                continue;
            }
            let declaration = ["fn ", "pub fn ", "pub(crate) fn "]
                .iter()
                .find_map(|prefix| line.strip_prefix(prefix));
            if let Some(rest) = declaration {
                function = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
            }
            let uses = [
                concat!("MONO_", "FONT"),
                concat!("Font::", "MONOSPACE"),
                concat!("JetBrains ", "Mono"),
            ]
            .iter()
            .map(|needle| line.matches(needle).count())
            .sum::<usize>();
            if uses > 0 {
                *found.entry((name.clone(), function.clone())).or_default() += uses;
            }
        }
    }
    let allowed: BTreeMap<(String, String), usize> = MONO_DATA_SITES
        .iter()
        .map(|(file, function, uses)| ((file.to_string(), function.to_string()), *uses))
        .collect();
    assert_eq!(found, allowed, "mono face used outside the data sites (left: found)");
}

/// The string literals of `source` with their line numbers; comments are skipped.
fn string_literals(source: &str) -> Vec<(usize, String)> {
    let chars: Vec<char> = source.chars().collect();
    let mut literals = Vec::new();
    let mut line = 1;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\n' => line += 1,
            '/' if chars.get(i + 1) == Some(&'/') => {
                while i + 1 < chars.len() && chars[i + 1] != '\n' {
                    i += 1;
                }
            }
            // A char literal such as `'"'`; lifetimes fall through.
            '\'' if chars.get(i + 1) == Some(&'\\') => {
                i += 2;
                while i + 1 < chars.len() && chars[i + 1] != '\'' {
                    i += 1;
                }
                i += 1;
            }
            '\'' if chars.get(i + 2) == Some(&'\'') => i += 2,
            '"' => {
                let start = line;
                let mut literal = String::new();
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' {
                        i += 1;
                        // Escapes carry no letters of their own.
                        if chars.get(i) == Some(&'u') {
                            while i < chars.len() && chars[i] != '}' {
                                i += 1;
                            }
                        }
                    } else {
                        literal.push(chars[i]);
                    }
                    if chars.get(i) == Some(&'\n') {
                        line += 1;
                    }
                    i += 1;
                }
                literals.push((start, literal));
            }
            _ => {}
        }
        i += 1;
    }
    literals
}

/// Acronyms and the git ref that stay upper case; none is longer than four letters.
const ACRONYMS: &[&str] = &[
    "PAT", "SHA", "URL", "API", "OK", "UTF", "CLI", "GIT", "CTA", "RAM", "HEAD",
];
/// Sample art the Auto-fill draws on the heatmap, not a label.
const PIXEL_TEXT_SAMPLE: &str = "HELLO";

/// Whether a literal reads as an ALL-CAPS label. `{placeholders}` are ignored.
fn is_all_caps_label(literal: &str) -> bool {
    let mut visible = String::new();
    let mut depth = 0usize;
    for c in literal.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => visible.push(c),
            _ => {}
        }
    }
    let letters = visible.chars().filter(|c| c.is_alphabetic()).count();
    letters >= 3
        && !visible.chars().any(char::is_lowercase)
        && visible
            .split(|c: char| !c.is_alphabetic())
            .filter(|word| !word.is_empty())
            .any(|word| !ACRONYMS.contains(&word))
}

#[test]
fn no_all_caps_labels() {
    assert!(ACRONYMS.iter().all(|word| word.len() <= 4));
    assert!(is_all_caps_label("HƯỚNG DẪN BƯỚC {n}/5"));
    assert!(is_all_caps_label("REPO ĐÍCH"));
    assert!(!is_all_caps_label("PAT (RAM)"));
    assert!(!is_all_caps_label("{HEAD} · Nhánh"));

    // Upper-casing at run time: the pixel font's input (drawn as cells, never as text)
    // and the avatar initial, a single letter.
    const UPPERCASED_AT_RUN_TIME: &[(&str, usize)] =
        &[("views/autofill_modal.rs", 1), ("views/sidebar.rs", 1)];
    let mut offenders: Vec<String> = Vec::new();
    for (name, source) in crate_sources() {
        if !name.starts_with("views/") {
            continue;
        }
        // `env!` names a build variable, not copy.
        let code = without_tests(&source).replace("env!(\"CARGO_PKG_VERSION\")", "");
        for (line, literal) in string_literals(&code) {
            if literal != PIXEL_TEXT_SAMPLE && is_all_caps_label(&literal) {
                offenders.push(format!("{name}:{line} {literal:?}"));
            }
        }
        let uppercased = code.matches("uppercase()").count();
        let allowed = UPPERCASED_AT_RUN_TIME
            .iter()
            .find(|(file, _)| *file == name)
            .map_or(0, |(_, uses)| *uses);
        if uppercased != allowed {
            offenders.push(format!("{name}: {uppercased} upper-casing calls, {allowed} allowed"));
        }
    }
    assert!(offenders.is_empty(), "ALL-CAPS labels:\n{}", offenders.join("\n"));
}

// ---- Layout acceptance (spec §5.1) ----

/// The absolute bounds of the three columns, found by their window-padding edges.
fn find_columns(node: &Node, origin: Point, window: Size) -> Option<[(Rectangle, &Node); 3]> {
    let abs = node.bounds() + iced::Vector::new(origin.x, origin.y);
    let children = node.children();
    if let [side, center, inspector] = children {
        let pad = theme::space::WINDOW_PAD;
        let edges = (
            abs.x + side.bounds().x,
            abs.x + inspector.bounds().x + inspector.bounds().width,
        );
        if edges == (pad, window.width - pad) {
            let column = |child: &Node| child.bounds() + iced::Vector::new(abs.x, abs.y);
            return Some([
                (column(side), side),
                (column(center), center),
                (column(inspector), inspector),
            ]);
        }
    }
    children
        .iter()
        .find_map(|child| find_columns(child, abs.position(), window))
}

#[test]
fn acceptance_only_inspector_and_detail_scroll_at_default_and_min_size() {
    let states = build_audit_states();
    let mut steps_seen = std::collections::BTreeSet::new();

    for (name, app) in states.iter().filter(|(name, _)| name.starts_with("step")) {
        steps_seen.insert(&name[..5]);
        for size in [Size::new(1360.0, 860.0), Size::new(1120.0, 720.0)] {
            let at = format!("[{name} @ {}x{}]", size.width, size.height);
            let (root, op, violations) = measure_and_audit(app.view(), size, name);
            assert!(violations.is_empty(), "{violations:?}");
            assert_eq!(root.size(), size, "{at}: the window layout outgrew the viewport");

            let [(side, _), (center, center_node), (inspector, _)] =
                find_columns(&root, Point::ORIGIN, size)
                    .unwrap_or_else(|| panic!("{at}: no three-column shell"));
            for column in [side, center, inspector] {
                assert_eq!(
                    column.height,
                    size.height - 2.0 * theme::space::WINDOW_PAD,
                    "{at}: a column does not fill the window: {column:?}"
                );
            }

            let [hero, detail] = center_node.children() else {
                panic!("{at}: the center column is hero over detail");
            };
            let detail = detail.bounds() + iced::Vector::new(center.x, center.y);
            assert!(detail.height >= 120.0, "{at}: the hero starves the detail area: {detail:?}");
            assert!(
                hero.bounds().height + detail.height <= center.height,
                "{at}: hero and detail overlap"
            );

            for (bounds, content) in &op.scrollables {
                if content.height <= bounds.height + BOUNDS_EPSILON
                    && content.width <= bounds.width + BOUNDS_EPSILON
                {
                    continue;
                }
                assert!(
                    rect_contains(inspector, *bounds) || rect_contains(detail, *bounds),
                    "{at}: a panel outside the inspector and detail area scrolls: {bounds:?}"
                );
                eprintln!(
                    "{at} scrolls in the {}: {:.0} px of {:.0}",
                    if rect_contains(inspector, *bounds) { "inspector" } else { "detail area" },
                    content.height,
                    bounds.height
                );
            }
        }
    }

    assert_eq!(steps_seen.into_iter().collect::<Vec<_>>(), ["step1", "step2", "step3", "step4", "step5"]);
}

/// Index just past the `(...)` group that opens at `open`, skipping string literals.
fn close_of_group(source: &str, open: usize) -> usize {
    let bytes = source.as_bytes();
    let (mut depth, mut i) = (0usize, open);
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

/// Line numbers of the `scrollable(...)` calls in `source` whose builder chain does
/// not end in the glass scrollbar style.
fn unstyled_scrollables(source: &str) -> Vec<usize> {
    const CALL: &str = "scrollable(";
    const STYLE: &str = ".style(glass::scrollable_style)";
    let mut found = Vec::new();
    for (at, _) in source.match_indices(CALL) {
        let before = &source[..at];
        let line_start = before.rfind('\n').map_or(0, |n| n + 1);
        // After a dot it is what an operation does with one, not a widget.
        let is_call = !before.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.')
            && !before[line_start..].trim_start().starts_with("//")
            && !before.ends_with("fn ");
        if !is_call {
            continue;
        }
        let mut end = close_of_group(source, at + CALL.len() - 1);
        // Follow the builder chain: `.width(..)`, `.height(..)`, `.style(..)`.
        loop {
            let rest = source[end..].trim_start();
            let Some(method) = rest.strip_prefix('.') else { break };
            let name = method
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(method.len());
            let open = source.len() - method.len() + name;
            if !source[open..].starts_with('(') {
                break;
            }
            end = close_of_group(source, open);
        }
        if !source[at..end].contains(STYLE) {
            found.push(before.matches('\n').count() + 1);
        }
    }
    found
}

#[test]
fn scrollable_audit_tells_styled_from_unstyled() {
    let styled = "let a = scrollable(content).width(Length::Fill).style(glass::scrollable_style);";
    let bare = "let a = scrollable(container(\"(\")).width(Length::Fill);\nlet b = scrollable(x);";
    assert!(unstyled_scrollables(styled).is_empty());
    assert_eq!(unstyled_scrollables(bare), [1, 2]);
    // Imports, declarations, comments and methods are not calls.
    assert!(unstyled_scrollables("operation.scrollable(id, bounds);").is_empty());
    assert!(unstyled_scrollables("use iced::widget::{row, scrollable};\nfn scrollable(a: u8) {}\n// scrollable(x)").is_empty());
}

/// Every scrollable wears the neutral glass scrollbar; iced's default is derived from
/// the navy backdrop and paints a saturated blue bar.
#[test]
fn every_scrollable_uses_the_glass_scrollbar_style() {
    let mut calls = 0usize;
    let mut offenders: Vec<String> = Vec::new();
    for (name, source) in crate_sources() {
        if name == "ui_audit_tests.rs" {
            continue;
        }
        let code = without_tests(&source);
        calls += code.matches("scrollable(").count();
        offenders.extend(
            unstyled_scrollables(code)
                .into_iter()
                .map(|line| format!("{name}:{line}")),
        );
    }
    assert!(calls >= 4, "the scan found only {calls} scrollables");
    assert!(offenders.is_empty(), "unstyled scrollables: {offenders:?}");
}

/// Small text never takes the raw danger red: it is below 4.5:1 on a panel
/// (`glass::readable_accent_text(role::DANGER)` is the text tint).
#[test]
fn no_text_is_coloured_with_the_raw_danger_role() {
    let mut offenders: Vec<String> = Vec::new();
    for (name, source) in crate_sources() {
        if name == "ui_audit_tests.rs" {
            continue;
        }
        for (index, line) in without_tests(&source).lines().enumerate() {
            let line = line.trim_start();
            if !line.starts_with("//") && line.contains(".color(role::DANGER)") {
                offenders.push(format!("{name}:{}", index + 1));
            }
        }
    }
    assert!(offenders.is_empty(), "raw danger text: {offenders:?}");
}

/// Green marks data and success only (spec §2), so no control is painted with it.
#[test]
fn no_button_or_checkbox_style_uses_green() {
    const STYLE_MARKERS: &[&str] = &[
        "button::Status",
        "button::Style",
        "checkbox::Status",
        "checkbox::Style",
        // The hold button paints itself on a canvas.
        "HoldTone::Primary =>",
    ];
    const GREENS: &[&str] = &["role::SUCCESS", "role::HEAT", ".success"];

    let mut styled = 0usize;
    let mut offenders: Vec<String> = Vec::new();
    for (name, source) in crate_sources() {
        if name == "theme.rs" || name == "glass.rs" || name.starts_with("views/") || name.starts_with("widgets/") {
            let code = without_tests(&source);
            // One block per function, from its declaration to the next one.
            let mut blocks = vec![String::new()];
            for line in code.lines().map(str::trim_start) {
                if line.starts_with("//") {
                    continue;
                }
                if ["fn ", "pub fn ", "pub(crate) fn "].iter().any(|p| line.starts_with(p)) {
                    blocks.push(String::new());
                }
                let block = blocks.last_mut().expect("at least one block");
                block.push_str(line);
                block.push('\n');
            }
            for block in blocks {
                if !STYLE_MARKERS.iter().any(|marker| block.contains(marker)) {
                    continue;
                }
                styled += 1;
                if GREENS.iter().any(|green| block.contains(green)) {
                    let declaration = block.lines().next().unwrap_or_default();
                    offenders.push(format!("{name}: {declaration}"));
                }
            }
        }
    }
    assert!(styled > 10, "the scan found only {styled} control styles");
    assert!(offenders.is_empty(), "green on a control:\n{}", offenders.join("\n"));
}

/// Every text the view lays out at the default window size.
fn view_texts(app: &App) -> Vec<(Rectangle, String)> {
    measure_and_audit(app.view(), DEFAULT_VIEWPORT, "refresh").1.texts
}

fn view_has_text(app: &App, wanted: &str) -> bool {
    view_texts(app).iter().any(|(_, text)| text == wanted)
}

#[test]
fn readout_does_not_move_while_refreshing() {
    let mut app = synced_ready_app();
    tick_frames(&mut app, 45);
    let readout_y = |app: &App| {
        view_texts(app)
            .iter()
            .find(|(_, text)| text.starts_with('@') && text.contains("contributions"))
            .map(|(bounds, _)| bounds.y)
            .expect("readout")
    };
    let before = readout_y(&app);

    let _ = app.update(Message::SubmitFetch);
    tick_frames(&mut app, 15);

    assert_eq!(readout_y(&app), before);
}

#[test]
fn refresh_status_line_texts() {
    let mut app = synced_ready_app();
    let _ = app.update(Message::SubmitFetch);
    tick_frames(&mut app, 15);
    let loading = format!("Đang tải {}…", app.year_option.label());
    assert!(view_has_text(&app, "Đang tải…"), "button label");
    assert!(view_has_text(&app, &loading), "status line {loading:?}");

    let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
    tick_frames(&mut app, 30);
    assert!(
        view_texts(&app)
            .iter()
            .any(|(_, text)| text.starts_with("Đã cập nhật lúc ")),
        "updated status"
    );

    let _ = app.update(Message::SubmitFetch);
    let _ = app.update(Message::SyncCompleted(Err("network error".to_string())));
    tick_frames(&mut app, 30);
    assert!(view_has_text(&app, "Không tải được — thử lại"));
}

#[test]
fn empty_state_card_stays_until_loading_shows() {
    let has_card = |app: &App| {
        view_texts(app)
            .iter()
            .any(|(_, text)| text.starts_with("Chưa có dữ liệu đóng góp"))
    };
    let mut app = synced_ready_app();
    app.sync_result = None;
    tick_frames(&mut app, 45);
    assert!(has_card(&app), "idle");

    let _ = app.update(Message::SubmitFetch);
    assert!(has_card(&app), "at the press");
    tick_frames(&mut app, 15);
    assert!(!has_card(&app), "while the status line says loading");

    let _ = app.update(Message::SyncCompleted(Err("network error".to_string())));
    tick_frames(&mut app, 30);
    assert!(has_card(&app), "after a failure");
}

/// Neither the empty card nor a timestamp may contradict the other: a year fetch speaks for
/// itself, and a readout that no longer matches the selection has no "updated" line.
#[test]
fn status_and_empty_card_never_contradict_each_other() {
    let has_card = |app: &App| {
        view_texts(app)
            .iter()
            .any(|(_, text)| text.starts_with("Chưa có dữ liệu đóng góp"))
    };
    let has_updated = |app: &App| {
        view_texts(app)
            .iter()
            .any(|(_, text)| text.starts_with("Đã cập nhật lúc "))
    };
    let updated_app = || {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
        tick_frames(&mut app, 30);
        assert!(has_updated(&app), "updated before the change");
        app
    };

    let mut app = updated_app();
    let year = app.today.year() - 1;
    let _ = app.update(Message::SelectYear(YearChoice {
        option: YearOption::Specific(year),
    }));
    assert!(app.sync_loading, "the year is being fetched");
    assert!(!has_card(&app), "card right after the year change");
    assert!(!has_updated(&app), "timestamp of the other year");

    let mut app = updated_app();
    let _ = app.update(Message::SyncUsernameInput("someoneelse".to_string()));
    assert!(!app.sync_loading);
    assert!(has_card(&app), "nothing matches the typed username");
    assert!(!has_updated(&app), "timestamp of the other username");
}

/// The busy button keeps the primary fill instead of greying out, both while the fetch is in
/// flight and while its loading is held past the reply.
#[test]
fn busy_fetch_button_keeps_the_primary_fill() {
    let fill = |app: &App| {
        let (width, height) = (200u32, crate::views::inspector::ACTION_H as u32);
        let button = sync_primary(app.step_sync_props());
        let rgba = render_element_rgba(button, width, height, role::BACKDROP_BASE);
        pixel_rgb(&rgba, width, 12, height / 2)
    };
    let primary = {
        let c = role::PRIMARY.into_rgba8();
        [c[0], c[1], c[2]]
    };
    let mut app = synced_ready_app();
    let _ = app.update(Message::SubmitFetch);
    tick_frames(&mut app, 15);
    assert!(app.sync_loading);
    assert!(max_channel_diff(fill(&app), primary) <= 1, "while fetching: {:?}", fill(&app));

    // `update` reads the real clock, so only a backdated start makes the reply count as slow.
    let started = Instant::now()
        .checked_sub(Duration::from_millis(200))
        .expect("instant in range");
    app.refresh_veil = RefreshVeil::default();
    app.refresh_veil.start(started);
    let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
    assert!(!app.sync_loading && app.refresh_veil.shows_loading(app.fx_now), "held");
    assert!(max_channel_diff(fill(&app), primary) <= 1, "during the hold: {:?}", fill(&app));
}

#[test]
fn fast_refresh_never_shows_loading_label() {
    let mut waiting = synced_ready_app();
    let _ = waiting.update(Message::SubmitFetch);
    assert!(!view_has_text(&waiting, "Đang tải…"), "before the reply");

    // Both updates read the real clock and laying out a view can take longer than the delay
    // before loading shows, so nothing is laid out between the request and its reply.
    let mut app = synced_ready_app();
    let _ = app.update(Message::SubmitFetch);
    let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));

    let start = app.fx_now;
    for frame in 0..=30 {
        let _ = app.update(Message::AnimationTick(start + Duration::from_millis(frame * 16)));
        assert!(!view_has_text(&app, "Đang tải…"), "frame {frame}");
    }
}
