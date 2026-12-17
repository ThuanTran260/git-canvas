use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use git_canvas_core::calendar::{build_calendar_grid, YearOption};
use git_canvas_core::git::SAFE_BATCH_WARNING_THRESHOLD;
use git_canvas_core::models::{
    AuthMode, BatchRecord, DayContribution, GitHubRepoSummary, PlannedCommit, PreviewResponse,
    PushRepoResponse, RepoStatus,
};
use git_canvas_core::workflow::{compute_workflow_state, StepId, WorkflowInput, WorkflowSession};
use iced::advanced::layout::{Limits, Node};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::Layout;
use iced::{Background, Element, Length, Point, Rectangle, Size};
use iced_runtime::core::renderer::Headless as _;
use iced_runtime::user_interface::{Cache, UserInterface};

use crate::anim::AnimState;
use crate::app::tests::{
    days_ago, encode_rgba_png, execute_through_preview, gh_account, pin_mid_year, push_ok,
    sample_config_and_status, sample_repo_status_for_app, sample_sync, settled_boot_app,
    synced_ready_app, test_services, tick_frames,
};
use crate::app::{App, Message};
use crate::cell_fx::PaintOrigin;
use crate::glass;
use crate::theme::{self, colors};
use crate::views::autofill_modal::{
    autofill_modal_overlay, AutoFillModalProps, AutoFillModalState, AutoFillMode,
};
use crate::views::guide_zone::{DrawerTab, DRAWER_WIDTH_PX};
use crate::views::paint_toolbar::{paint_toolbar, NextAction, PaintToolbarProps};
use crate::widgets::heatmap::{
    compute_heatmap_layout, heatmap_canvas, HeatmapCaches, HeatmapCanvas,
};
use crate::widgets::hold_button::{
    hold_confirm_button, HoldConfirmButton, HoldConfirmState, HoldTone,
};
use crate::widgets::timeline::progress_timeline;
use crate::widgets::toast::ToastKind;

const DEFAULT_VIEWPORT: Size = Size::new(1360.0, 900.0);
const COMPACT_DEFAULT_VIEWPORT: Size = Size::new(1120.0, 740.0);
const MIN_VIEWPORT: Size = Size::new(960.0, 680.0);
const BOUNDS_EPSILON: f32 = 0.5;

fn headless_renderer(font_size: f32) -> iced::Renderer {
    theme::register_bundled_fonts_for_test();
    iced_tiny_skia::Renderer::new(theme::UI_FONT, iced::Pixels(font_size))
}

#[derive(Debug, Default)]
struct AuditOperation {
    scrollables: Vec<(Rectangle, Rectangle)>,
    texts: Vec<(Rectangle, String)>,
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

fn measure_and_audit<'a, M>(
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
            text_color: colors::TEXT_PRIMARY,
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

fn build_audit_states() -> Vec<(&'static str, App)> {
    let mut states = Vec::new();

    // 1. boot_step1 (view_boot_overlay including 3 checklist items)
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
    let stage_sb = op
        .scrollables
        .iter()
        .map(|(sb, _)| *sb)
        .max_by(|a, b| a.height.total_cmp(&b.height))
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
fn layout_bounds_pass_across_all_states_and_viewports() {
    let states = build_audit_states();
    assert_eq!(states.len(), 23);

    let mut all_violations = Vec::new();
    for (name, app) in &states {
        for size in [DEFAULT_VIEWPORT, COMPACT_DEFAULT_VIEWPORT, MIN_VIEWPORT] {
            let (_node, op, mut violations) = measure_and_audit(app.view(), size, name);
            all_violations.append(&mut violations);

            if *name == "step5_push_ready" {
                let target_text = "Đang ở Bước 5 · 1 commit chờ push";
                let found = op
                    .texts
                    .iter()
                    .find(|(_, txt)| txt == target_text)
                    .map(|(b, _)| *b);
                let text_bounds = found.unwrap_or_else(|| {
                    panic!("[{name} @ {}x{}] missing toolbar pill text {target_text:?}", size.width, size.height);
                });
                assert!(
                    text_bounds.width > 168.0,
                    "[{name} @ {}x{}] pill text unexpectedly narrow: {:?}",
                    size.width,
                    size.height,
                    text_bounds
                );
            }

            if *name == "drawer_repo_long_names" && size == MIN_VIEWPORT {
                // `root` (Stack: backdrop, workspace) -> `column![header, content_stack]`
                let workspace_col = &_node.children()[1].children()[0];
                let header_bounds = workspace_col.children()[0].bounds();
                let content_stack = &workspace_col.children()[1];
                let content_stack_bounds = content_stack.bounds();
                let drawer_local = content_stack.children()[1].bounds();
                let drawer_y = content_stack_bounds.y + drawer_local.y;
                let header_bottom = header_bounds.y + header_bounds.height;
                assert!(
                    header_bounds.height > 40.0,
                    "expected slim_header to wrap above 40 px with long repo at 960x680, got {}",
                    header_bounds.height
                );
                assert!(
                    header_bottom <= content_stack_bounds.y + 0.01 && header_bottom <= drawer_y + 0.01,
                    "slim_header (bottom={header_bottom:.1}) overlaps drawer_overlay_below_header (y={drawer_y:.1})"
                );
            }

            if *name == "step1_sync_gh" {
                assert_stage_controls_clear_scrollbar_gutter(
                    &_node,
                    &op,
                    &["Làm mới gh", "Đang tải…"],
                    name,
                    size,
                );
            }

            if *name == "step1_sync_readout_long_user" || *name == "step1_sync_error" {
                assert_stage_controls_clear_scrollbar_gutter(
                    &_node,
                    &op,
                    &["Làm mới gh", "Fetch GitHub"],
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
fn step5_toolbar_pill_and_paint_toolbar_wrap_responsively() {
    let hold_state = HoldConfirmState::new(Duration::from_millis(900));
    let make_toolbar = |next_action: NextAction, exceeds_max: Option<u32>| {
        paint_toolbar(PaintToolbarProps {
            brush_count: 4,
            level_counts: [1, 4, 8, 12],
            brush_level: 2,
            exceeds_max,
            only_empty_cells: true,
            busy: false,
            next_action,
            clear_draft_hold: &hold_state,
            on_select_brush: Box::new(|_| ()),
            on_step_brush: Box::new(|_| ()),
            on_set_brush: Box::new(|_| ()),
            on_toggle_only_empty: (),
            on_clear_draft_hold_start: (),
            on_clear_draft_hold_cancel: (),
            on_open_autofill: (),
            on_proceed_to_commits: (),
            on_back_to_edit_draft: (),
            on_execute_commits: (),
            on_go_to_push: (),
            on_select_step: |_| (),
        })
    };

    // Single-row 52.0 px at 1360x900 (inner card width 1322 px) for WaitingOnPushStep(1)
    let (node_wide, op_wide, violations_wide) = measure_and_audit(
        make_toolbar(NextAction::WaitingOnPushStep(1), None),
        Size::new(1322.0, 200.0),
        "paint_toolbar_1360",
    );
    assert!(violations_wide.is_empty(), "{violations_wide:?}");
    assert!(
        (node_wide.size().height - 52.0).abs() <= 0.5,
        "expected 52.0 px single-row toolbar at 1360x900, got {}",
        node_wide.size().height
    );

    // Check pill width > 192.0 and >= text_width + 24.0 horizontal padding
    let target_text = "Đang ở Bước 5 · 1 commit chờ push";
    let text_bounds = op_wide
        .texts
        .iter()
        .find(|(_, t)| t == target_text)
        .map(|(b, _)| *b)
        .expect("WaitingOnPushStep label present");
    fn find_pill_parent(node: &Node, origin: Point, target: Rectangle) -> Option<Rectangle> {
        let abs = Rectangle {
            x: origin.x + node.bounds().x,
            y: origin.y + node.bounds().y,
            width: node.bounds().width,
            height: node.bounds().height,
        };
        for child in node.children() {
            let child_abs = Rectangle {
                x: abs.x + child.bounds().x,
                y: abs.y + child.bounds().y,
                width: child.bounds().width,
                height: child.bounds().height,
            };
            if rect_approx_eq(child_abs, target) && (abs.height - 32.0).abs() <= 0.5 {
                return Some(abs);
            }
            if let Some(found) = find_pill_parent(child, abs.position(), target) {
                return Some(found);
            }
        }
        None
    }
    let pill_bounds = find_pill_parent(&node_wide, Point::ORIGIN, text_bounds)
        .expect("container pill around WaitingOnPushStep label");
    assert!(
        pill_bounds.width > 192.0,
        "WaitingOnPushStep pill must expand past 192.0 px, got {:.1}",
        pill_bounds.width
    );
    assert!(
        pill_bounds.width >= text_bounds.width + 23.5,
        "pill width {:.1} must fit text {:.1} + 24 px horizontal padding",
        pill_bounds.width,
        text_bounds.width
    );

    // At 960x680 (inner card width 922 px), wider actions wrap onto 2 rows and all controls stay in bounds
    for (action, expects_wrap) in [
        (NextAction::WaitingOnPushStep(1), false),
        (NextAction::PreviewDraft(540), true),
        (NextAction::ExecuteReady(540), true),
    ] {
        let (node_narrow, _, violations_narrow) = measure_and_audit(
            make_toolbar(action.clone(), None),
            Size::new(922.0, 240.0),
            "paint_toolbar_960",
        );
        assert!(
            violations_narrow.is_empty(),
            "toolbar overflow at 960x680 for {action:?}: {violations_narrow:?}"
        );
        assert!(
            node_narrow.size().width <= 922.5,
            "toolbar width overflow at 960x680 for {action:?}: {:?}",
            node_narrow.size()
        );
        if expects_wrap {
            assert!(
                node_narrow.size().height > 52.0,
                "expected wrapped multi-row toolbar at 960x680 for {action:?}, got {:?}",
                node_narrow.size()
            );
        } else {
            assert!(
                node_narrow.size().height >= 52.0,
                "expected >= 52px toolbar at 960x680 for {action:?}, got {:?}",
                node_narrow.size()
            );
        }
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

    let rgba = render_element_rgba(elem, width, height, colors::BG_CANVAS);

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
                let expected = colors::HEATMAP_LEVELS[cell.display_level.min(4) as usize].into_rgba8();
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
                    glass::composite_over(colors::HEATMAP_L0, colors::BG_CANVAS).into_rgba8();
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
fn r3_canvas_borders_and_timeline_halo_are_symmetric_and_unclipped() {
    let bg_surface_rgb = {
        let c = colors::BG_SURFACE.into_rgba8();
        [c[0], c[1], c[2]]
    };
    let bg_canvas_rgb = {
        let c = colors::BG_CANVAS.into_rgba8();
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
                background: Some(Background::Color(colors::BG_SURFACE)),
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
                background: Some(Background::Color(colors::BG_SURFACE)),
                ..iced::widget::container::Style::default()
            })
            .into();
        let rgba = render_element_rgba(wrapped2, 320, 80, colors::BG_SURFACE);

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
        let rgba = render_element_rgba(padded_modal(pad_top), 700, 640, colors::BG_CANVAS);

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

    // 3. progress_timeline (TimelineRail active halo unclipped on all 4 sides)
    {
        let wf = compute_workflow_state(&WorkflowInput {
            matched_sync_username: Some("octocat"),
            matched_sync_total_contributions: 10,
            repo_status: Some(&sample_repo_status_for_app(0)),
            repo_ready: true,
            is_repo_healthy: true,
            account_authenticated: true,
            planned_commit_total: 0,
            preview_total_commits: None,
            last_created_batch_count: None,
        });
        let session = WorkflowSession::new(StepId::Paint);
        let anim = AnimState {
            ring_pos: 2.0,
            ring_target: 2.0,
            ..AnimState::default()
        };
        let tl: Element<'_, ()> = iced::widget::container(progress_timeline(
            &wf.steps,
            &session,
            &anim,
            None,
            |_| (),
        ))
        .width(Length::Fixed(900.0))
        .style(|_| iced::widget::container::Style {
            background: Some(Background::Color(colors::BG_SURFACE)),
            ..iced::widget::container::Style::default()
        })
        .into();

        let rgba = render_element_rgba(tl, 900, 120, colors::BG_SURFACE);
        // StepId::Paint is index 2 of 5 -> cx = 2.5 / 5.0 * 900 = 450, cy = 26
        let cx = 450u32;
        let top_peak = (1..=5)
            .map(|y| max_channel_diff(pixel_rgb(&rgba, 900, cx, y), bg_surface_rgb))
            .max()
            .unwrap_or(0);
        let bottom_peak = (47..=51)
            .map(|y| max_channel_diff(pixel_rgb(&rgba, 900, cx, y), bg_surface_rgb))
            .max()
            .unwrap_or(0);
        let left_peak = (cx - 26..=cx - 21)
            .map(|x| max_channel_diff(pixel_rgb(&rgba, 900, x, 21), bg_surface_rgb))
            .max()
            .unwrap_or(0);
        let right_peak = (cx + 21..=cx + 26)
            .map(|x| max_channel_diff(pixel_rgb(&rgba, 900, x, 21), bg_surface_rgb))
            .max()
            .unwrap_or(0);
        let top_edge_y0 = max_channel_diff(pixel_rgb(&rgba, 900, cx, 0), bg_surface_rgb);

        assert!(top_peak > 20, "timeline halo top edge missing (peak={top_peak})");
        assert!(bottom_peak > 20, "timeline halo bottom edge missing (peak={bottom_peak})");
        assert!(left_peak > 20, "timeline halo left edge missing (peak={left_peak})");
        assert!(right_peak > 20, "timeline halo right edge missing (peak={right_peak})");
        assert!(
            top_edge_y0 < top_peak,
            "timeline halo clipped at y=0 (y0={top_edge_y0}, peak={top_peak})"
        );
        assert!(
            top_peak.abs_diff(bottom_peak) <= 8,
            "timeline halo top ({top_peak}) vs bottom ({bottom_peak}) asymmetric"
        );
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
            let rgba = render_element_rgba(app.view(), w, h, colors::BG_CANVAS);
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
            background: Some(Background::Color(colors::BG_SURFACE)),
            ..iced::widget::container::Style::default()
        });
        write_png(
            "widget_hold_push.png",
            260,
            80,
            render_element_rgba(push_btn.into(), 260, 80, colors::BG_SURFACE),
        );

        let mut holding_state = HoldConfirmState::new(Duration::from_millis(900));
        let t0 = Instant::now();
        holding_state.start(t0);
        assert!(!holding_state.advance(t0 + Duration::from_millis(495)));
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
            background: Some(Background::Color(colors::BG_SURFACE)),
            ..iced::widget::container::Style::default()
        });
        write_png(
            "widget_hold_push_holding.png",
            260,
            80,
            render_element_rgba(push_holding_btn.into(), 260, 80, colors::BG_SURFACE),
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
            background: Some(Background::Color(colors::BG_SURFACE)),
            ..iced::widget::container::Style::default()
        });
        write_png(
            "widget_hold_push_disabled.png",
            260,
            80,
            render_element_rgba(push_disabled_btn.into(), 260, 80, colors::BG_SURFACE),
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
            background: Some(Background::Color(colors::BG_SURFACE)),
            ..iced::widget::container::Style::default()
        });
        write_png(
            "widget_hold_clear.png",
            220,
            72,
            render_element_rgba(clear_btn.into(), 220, 72, colors::BG_SURFACE),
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
            background: Some(Background::Color(colors::BG_SURFACE)),
            ..iced::widget::container::Style::default()
        })
        .into();
        write_png(
            "widget_heatmap_only_empty.png",
            924,
            192,
            render_element_rgba(elem, 924, 192, colors::BG_SURFACE),
        );
    }

    {
        let wf = compute_workflow_state(&WorkflowInput {
            matched_sync_username: Some("octocat"),
            matched_sync_total_contributions: 10,
            repo_status: Some(&sample_repo_status_for_app(0)),
            repo_ready: true,
            is_repo_healthy: true,
            account_authenticated: true,
            planned_commit_total: 0,
            preview_total_commits: None,
            last_created_batch_count: None,
        });
        let session = WorkflowSession::new(StepId::Paint);
        let anim = AnimState {
            ring_pos: 2.0,
            ring_target: 2.0,
            ..AnimState::default()
        };
        let elem: Element<'_, ()> = iced::widget::container(progress_timeline(
            &wf.steps,
            &session,
            &anim,
            None,
            |_| (),
        ))
        .padding(12)
        .width(Length::Fill)
        .style(|_| iced::widget::container::Style {
            background: Some(Background::Color(colors::BG_SURFACE)),
            ..iced::widget::container::Style::default()
        })
        .into();
        write_png(
            "widget_timeline_halo.png",
            900,
            130,
            render_element_rgba(elem, 900, 130, colors::BG_SURFACE),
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
        });
        write_png(
            "widget_autofill_preview.png",
            640,
            600,
            render_element_rgba(modal_elem, 640, 600, colors::BG_CANVAS),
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
    assert!(glass::boot_pill_style(&theme).shadow.blur_radius <= 16.0);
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
    let card_rgba = render_element_rgba(card, 220, 120, colors::BG_CANVAS);
    let canvas = colors::BG_CANVAS.into_rgba8();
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
    let btn_rgba = render_element_rgba(buttons_elem, 260, 60, colors::BG_CANVAS);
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
    let drawer_rgba = render_element_rgba(app_drawer.view(), 1120, 740, colors::BG_CANVAS);
    assert_eq!(drawer_rgba.len(), 1120 * 740 * 4);
}

#[test]
fn r5_tiny_skia_damage_and_frame_budget() {
    use iced::advanced::Renderer as _;

    let size = COMPACT_DEFAULT_VIEWPORT;
    let phys = iced::Size::new(size.width as u32, size.height as u32);
    let app_theme = theme::dark_theme();
    let style = iced_runtime::core::renderer::Style {
        text_color: colors::TEXT_PRIMARY,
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
    let prev_layers = renderer.layers().to_vec();
    let cache = ui1.into_cache();

    renderer.reset(Rectangle::with_size(size));
    let mut ui2 = UserInterface::build(app_idle.view(), size, cache, &mut renderer);
    ui2.draw(
        &mut renderer,
        &app_theme,
        &style,
        iced::mouse::Cursor::Unavailable,
    );
    let next_layers = renderer.layers().to_vec();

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
    let _ = blank_r.screenshot(phys, 1.0, colors::BG_CANVAS);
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
        let _ = blank_r.screenshot(phys, 1.0, colors::BG_CANVAS);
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
            let _ = r.screenshot(phys, 1.0, colors::BG_CANVAS);
            let mut prev = r.layers().to_vec();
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
                let cur = r.layers().to_vec();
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
                let _rgba = r.screenshot(phys, 1.0, colors::BG_CANVAS);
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
    tick_frames(&mut app_paint, 45);
    assert!(
        !app_paint.needs_animation_frames(),
        "SelectStep transition must settle before paint_fx bench"
    );
    let _ = app_paint.update(Message::SetBrushCount(4));
    let target_day = days_ago(&app_paint, 3);
    let _ = app_paint.update(Message::HeatmapPaint(target_day, PaintOrigin::Press));
    let paint_t0 = Instant::now();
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
