use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate};
use git_canvas_core::autofill::{generate_auto_fill_draft, AutoFillParams};
use git_canvas_core::calendar::{build_calendar_grid, CalendarGrid, YearOption};
use git_canvas_core::draft::{
    auto_fill_changed_nothing, boot_fetch_request, contribution_lock_from, form_value,
    is_author_save_disabled, is_origin_save_disabled, paint_cell, startup_identity,
    visible_plan_from,
};
use git_canvas_core::gh_cli::evaluate_email_match;
use git_canvas_core::models::{
    AuthMode, ConfigAndStatusResponse, ContributionsResponse, DayContribution, EmailMatchStatus,
    GitHubAccountStatus, GitHubRepoSummary, PickFolderResponse, RepoStatus, ToolConfig,
};
use git_canvas_core::services::{
    fetch_avatar_bytes, github_account_service, github_contributions_service, github_repos_service,
    is_allowed_avatar_url, is_allowed_external_url, repo_author_service, repo_get_config_service,
    repo_init_service, repo_remote_service, repo_save_config_service, validate_picked_folder_path,
    AppServices,
};
use git_canvas_core::workflow::{
    compute_workflow_state, resolve_target_repo_meta, ActivityKind, ComputedWorkflow,
    RepoFocusTarget, StepId, StepState, WorkflowInput, WorkflowSession,
};
use iced::widget::{
    column, container, image, operation, responsive, row, scrollable, space, svg, text, Stack,
};
use iced::{Alignment, Border, Element, Length, Subscription, Task};

use crate::anim::AnimState;
use crate::icons;
use crate::theme::{self, colors};
use crate::views::autofill_modal::{
    autofill_modal_overlay, default_modal_state, parse_autofill_form, AutoFillModalProps,
    AutoFillModalState,
};
use crate::views::guide_zone::{
    apply_window_resize, guide_zone_layout, responsive_chrome_state, should_use_drawer,
    GuideZoneProps,
};
use crate::views::paint_toolbar::{
    paint_toolbar, step_brush_count, PaintToolbarProps, MAX_BRUSH_COUNT, MIN_BRUSH_COUNT,
};
use crate::views::slim_header::{slim_header, SlimHeaderProps};
use crate::views::steps::step_paint::{step_paint, StepPaintProps};
use crate::views::steps::step_repo::{
    focus_target_id, step_repo, RepoPickOption, StepRepoProps,
};
use crate::views::steps::step_sync::{step_sync, StepSyncProps, YearChoice};
use crate::widgets::heatmap::{heatmap_canvas, HeatmapCaches, HeatmapCanvas};
use crate::widgets::hold_button::{
    hold_confirm_button, HoldConfirmButton, HoldConfirmState, HoldTone,
};
use crate::widgets::timeline::progress_timeline;
use crate::widgets::toast::{toast_stack, ToastKind, ToastStack};

const CLEAR_DRAFT_HOLD_DURATION: Duration = Duration::from_millis(900);
const ACTION_HOLD_DURATION: Duration = Duration::from_millis(1100);
const DEFAULT_WINDOW_WIDTH: f32 = 1360.0;

#[derive(Debug, Clone)]
pub enum Message {
    SelectStep(StepId),
    FocusRepoStep(RepoFocusTarget),
    ToggleReducedMotion,
    ToggleGuideDrawer,
    CloseGuideDrawer,
    WindowResized(f32),
    HeatmapPaint(String),
    HeatmapErase(String),
    HeatmapFocusDate(String),
    HeatmapBlur,
    SetBrushCount(u32),
    StepBrushCount(i32),
    ToggleOnlyEmptyCells,
    OpenAutoFillModal,
    CloseAutoFillModal,
    AutoFillModalAbsorbClick,
    AutoFillFromDateInput(String),
    AutoFillToDateInput(String),
    AutoFillMinCommitsInput(String),
    AutoFillMaxCommitsInput(String),
    AutoFillDensityInput(String),
    AutoFillToggleReduceWeekends(bool),
    ApplyAutoFill,
    SetAuthMode(AuthMode),
    RefreshGhAccount,
    AccountStatusLoaded(GitHubAccountStatus),
    AvatarBytesLoaded(String, Result<Vec<u8>, String>),
    SyncUsernameInput(String),
    PatInput(String),
    SelectYear(YearChoice),
    SubmitFetch,
    SyncCompleted(Result<ContributionsResponse, String>),
    RetryLoadConfig,
    RepoConfigLoaded(Result<ConfigAndStatusResponse, String>),
    RepoPathInput(String),
    PickRepoFolder,
    FolderPicked(PickFolderResponse),
    BindRepoPath,
    InitDedicatedRepo,
    RepoConfigUpdated(Result<ConfigAndStatusResponse, String>),
    AuthorNameInput(String),
    AuthorEmailInput(String),
    UseNoreplyEmail(String),
    SaveLocalAuthor,
    RepoStatusUpdated(Result<RepoStatus, String>),
    RemoteUrlInput(String),
    StartEditOrigin,
    CancelEditOrigin,
    SaveOrigin,
    SelectGhRepo(RepoPickOption),
    RefreshGhRepos,
    ReposLoaded(Result<Vec<GitHubRepoSummary>, String>),
    OpenExternalUrl(String),
    ClearDraftHoldStart,
    ActionHoldStart,
    CancelAllHolds,
    EscapePressed,
    DismissToast(u64),
    AnimationTick(Instant),
}

pub struct App {
    pub services: Arc<AppServices>,
    pub session: WorkflowSession,
    pub anim: AnimState,
    pub today: NaiveDate,
    pub year_option: YearOption,
    pub auth_mode: AuthMode,
    pub sync_username_input: String,
    pub pat_input: String,
    pub sync_result: Option<ContributionsResponse>,
    pub sync_error: Option<String>,
    pub sync_loading: bool,
    pub account_loading: bool,
    pub identity_touched: bool,
    pub user_interacted_sync: bool,
    pub boot_fetch_dispatched: bool,
    pub account_status: Option<GitHubAccountStatus>,
    pub avatar_url_loaded: Option<String>,
    pub avatar_handle: Option<image::Handle>,
    pub repos: Vec<GitHubRepoSummary>,
    pub repos_loading: bool,
    pub repos_error: Option<String>,
    pub config_loaded: bool,
    pub config_loading: bool,
    pub config_error: Option<String>,
    pub saved_config: Option<ToolConfig>,
    pub repo_path_draft: Option<String>,
    pub author_name_draft: Option<String>,
    pub author_email_draft: Option<String>,
    pub remote_url_draft: Option<String>,
    pub editing_origin: bool,
    pub repo_status: Option<RepoStatus>,
    pub fetched_days: BTreeMap<String, DayContribution>,
    pub draft_counts: BTreeMap<String, u32>,
    pub brush_count: u32,
    pub only_empty_cells: bool,
    pub grid_revision: u64,
    pub heatmap_grid: CalendarGrid,
    pub heatmap_caches: HeatmapCaches,
    pub heatmap_focus_active: bool,
    pub focused_date: Option<String>,
    pub autofill_modal: AutoFillModalState,
    pub clear_draft_hold: HoldConfirmState,
    pub action_hold: HoldConfirmState,
    pub window_width: f32,
    pub guide_drawer_open: bool,
    pub toasts: ToastStack,
}

fn active_overlay_or_hold_event(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Window(iced::window::Event::Unfocused)
        | iced::Event::Mouse(iced::mouse::Event::CursorLeft)
        | iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            Some(Message::CancelAllHolds)
        }
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            ..
        }) => Some(Message::EscapePressed),
        _ => None,
    }
}

impl App {
    pub fn boot(services: Arc<AppServices>) -> (Self, Task<Message>) {
        let today = chrono::Local::now().date_naive();
        let year_option = YearOption::LastYear;
        let fetched_days = BTreeMap::new();
        let draft_counts = BTreeMap::new();
        let only_empty_cells = true;
        let heatmap_grid = build_calendar_grid(
            year_option,
            today,
            &fetched_days,
            &draft_counts,
            only_empty_cells,
        );
        let focused_date = heatmap_grid
            .weeks
            .iter()
            .flatten()
            .find(|c| c.in_range && !c.locked)
            .map(|c| c.date.clone());

        let startup_task = Task::batch([
            Self::load_config_task(&services),
            Self::load_account_task(&services, false),
            Self::load_repos_task(&services, false),
        ]);

        let app = Self {
            services,
            session: WorkflowSession::default(),
            anim: AnimState::default(),
            today,
            year_option,
            auth_mode: AuthMode::Gh,
            sync_username_input: String::new(),
            pat_input: String::new(),
            sync_result: None,
            sync_error: None,
            sync_loading: false,
            account_loading: true,
            identity_touched: false,
            user_interacted_sync: false,
            boot_fetch_dispatched: false,
            account_status: None,
            avatar_url_loaded: None,
            avatar_handle: None,
            repos: Vec::new(),
            repos_loading: true,
            repos_error: None,
            config_loaded: false,
            config_loading: true,
            config_error: None,
            saved_config: None,
            repo_path_draft: None,
            author_name_draft: None,
            author_email_draft: None,
            remote_url_draft: None,
            editing_origin: false,
            repo_status: None,
            fetched_days,
            draft_counts,
            brush_count: 4,
            only_empty_cells,
            grid_revision: 1,
            heatmap_grid,
            heatmap_caches: HeatmapCaches::new(),
            heatmap_focus_active: false,
            focused_date,
            autofill_modal: AutoFillModalState::default(),
            clear_draft_hold: HoldConfirmState::new(CLEAR_DRAFT_HOLD_DURATION),
            action_hold: HoldConfirmState::new(ACTION_HOLD_DURATION),
            window_width: DEFAULT_WINDOW_WIDTH,
            guide_drawer_open: false,
            toasts: ToastStack::default(),
        };
        (app, startup_task)
    }

    fn load_config_task(services: &Arc<AppServices>) -> Task<Message> {
        let services = Arc::clone(services);
        Task::perform(
            async move { repo_get_config_service(&services).await },
            Message::RepoConfigLoaded,
        )
    }

    fn load_account_task(services: &Arc<AppServices>, force_refresh: bool) -> Task<Message> {
        let services = Arc::clone(services);
        Task::perform(
            async move { github_account_service(&services, force_refresh).await },
            Message::AccountStatusLoaded,
        )
    }

    fn load_repos_task(services: &Arc<AppServices>, force_refresh: bool) -> Task<Message> {
        let services = Arc::clone(services);
        Task::perform(
            async move { github_repos_service(&services, None, force_refresh).await },
            Message::ReposLoaded,
        )
    }

    fn fetch_contributions_task(
        services: &Arc<AppServices>,
        username: String,
        year: YearOption,
        auth_mode: AuthMode,
        token: Option<String>,
        persist_username: bool,
    ) -> Task<Message> {
        let services = Arc::clone(services);
        let auth_mode_str = match auth_mode {
            AuthMode::Gh => "gh",
            AuthMode::Public => "public",
            AuthMode::Pat => "pat",
        }
        .to_string();
        let year_str = year.as_api_string();
        Task::perform(
            async move {
                github_contributions_service(
                    &services,
                    username,
                    Some(year_str),
                    Some(auth_mode_str),
                    token,
                    persist_username,
                )
                .await
            },
            Message::SyncCompleted,
        )
    }

    fn matched_sync(&self) -> Option<&ContributionsResponse> {
        let year_api = self.year_option.as_api_string();
        contribution_lock_from(
            self.sync_result.as_ref(),
            &self.sync_username_input,
            &year_api,
            self.only_empty_cells,
        )
        .matched_sync
    }

    fn bound_repo_path(&self) -> &str {
        self.saved_config
            .as_ref()
            .map_or("", |cfg| cfg.repo_path.as_str())
    }

    fn current_repo_path(&self) -> &str {
        form_value(self.repo_path_draft.as_deref(), self.bound_repo_path())
    }

    fn current_author_name(&self) -> &str {
        let saved = self
            .repo_status
            .as_ref()
            .map_or("", |s| s.author_name.as_str());
        form_value(self.author_name_draft.as_deref(), saved)
    }

    fn current_author_email(&self) -> &str {
        let saved = self
            .repo_status
            .as_ref()
            .map_or("", |s| s.author_email.as_str());
        form_value(self.author_email_draft.as_deref(), saved)
    }

    fn current_remote_url(&self) -> &str {
        let saved = self
            .repo_status
            .as_ref()
            .and_then(|s| s.remote_url.as_deref())
            .unwrap_or("");
        form_value(self.remote_url_draft.as_deref(), saved)
    }

    fn compute_workflow(&self) -> ComputedWorkflow {
        let matched = self.matched_sync();
        let matched_sync_username = matched.map(|s| s.username.as_str());
        let matched_sync_total_contributions = matched.map_or(0, |s| s.total_contributions);
        let is_git_repo = self.repo_status.as_ref().is_some_and(|s| s.is_git_repo);
        let account_authenticated = self
            .account_status
            .as_ref()
            .is_some_and(|a| a.authenticated);

        let is_repo_healthy = match (
            self.repo_status.as_ref().filter(|s| s.is_git_repo),
            self.account_status.as_ref().filter(|a| a.authenticated),
        ) {
            (Some(status), Some(acc)) => matches!(
                evaluate_email_match(&status.author_email, acc).status,
                EmailMatchStatus::Matched | EmailMatchStatus::NoreplyMatched
            ),
            _ => false,
        };

        compute_workflow_state(&WorkflowInput {
            matched_sync_username,
            matched_sync_total_contributions,
            repo_status: self.repo_status.as_ref(),
            repo_ready: is_git_repo,
            is_repo_healthy,
            account_authenticated,
            planned_commit_total: self.heatmap_grid.total_planned,
            preview_total_commits: None,
            last_created_batch_count: None,
        })
    }

    fn maybe_settle_startup(&mut self) {
        if self.config_loaded && !self.account_loading && !self.sync_loading {
            let wf = self.compute_workflow();
            self.session.settle_startup(wf.computed_next_step_id);
        }
    }

    fn apply_config_and_status(&mut self, resp: ConfigAndStatusResponse, clear_drafts: bool) {
        self.config_loaded = true;
        self.config_loading = false;
        self.config_error = None;
        self.anim
            .set_repo_counters(resp.status.total_commit_count, resp.status.ahead_count);
        let saved_username = resp.config.github_username.clone();
        self.saved_config = Some(resp.config);
        self.repo_status = Some(resp.status);

        if clear_drafts {
            self.repo_path_draft = None;
            self.author_name_draft = None;
            self.author_email_draft = None;
            self.remote_url_draft = None;
            self.editing_origin = false;
        }

        let identity = startup_identity(
            self.identity_touched,
            &saved_username,
            None,
            self.account_status.as_ref(),
        );
        if let Some(username) = identity.username {
            self.sync_username_input = username;
            self.rebuild_heatmap_grid();
        }
        self.maybe_settle_startup();
    }

    fn rebuild_heatmap_grid(&mut self) {
        let year_api = self.year_option.as_api_string();
        let matched_days = self
            .sync_result
            .as_ref()
            .filter(|s| {
                contribution_lock_from(
                    Some(s),
                    &self.sync_username_input,
                    &year_api,
                    self.only_empty_cells,
                )
                .matched_sync
                .is_some()
            })
            .map(|s| s.days.clone())
            .unwrap_or_default();
        self.fetched_days = matched_days;
        self.heatmap_grid = build_calendar_grid(
            self.year_option,
            self.today,
            &self.fetched_days,
            &self.draft_counts,
            self.only_empty_cells,
        );
        self.grid_revision = self.grid_revision.saturating_add(1);
    }

    fn is_any_holding(&self) -> bool {
        self.clear_draft_hold.is_holding() || self.action_hold.is_holding()
    }

    fn cancel_all_holds(&mut self) {
        self.clear_draft_hold.cancel();
        self.action_hold.cancel();
    }

    pub fn needs_animation_frames(&self) -> bool {
        self.anim.is_active()
            || self.session.running_activity().is_some()
            || self.is_any_holding()
            || self.toasts.has_active()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = Vec::with_capacity(3);
        subs.push(
            iced::window::resize_events().map(|(_id, size)| Message::WindowResized(size.width)),
        );
        if self.needs_animation_frames() {
            subs.push(iced::window::frames().map(Message::AnimationTick));
        }
        if self.is_any_holding() || self.guide_drawer_open || self.autofill_modal.open {
            subs.push(iced::event::listen_with(active_overlay_or_hold_event));
        }
        Subscription::batch(subs)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectStep(step) => {
                self.heatmap_focus_active = false;
                let prev_step = self.session.selected_step_id;
                self.session.select_step(step);
                if step != prev_step {
                    self.anim
                        .start_stage_transition(step.index(), self.session.direction);
                }
            }
            Message::FocusRepoStep(target) => {
                self.heatmap_focus_active = false;
                self.guide_drawer_open = false;
                let prev_step = self.session.selected_step_id;
                self.session.focus_repo_step(target);
                if target == RepoFocusTarget::Origin {
                    self.editing_origin = true;
                }
                if prev_step != StepId::Repo {
                    self.anim
                        .start_stage_transition(StepId::Repo.index(), self.session.direction);
                }
                return operation::focus(focus_target_id(target));
            }
            Message::ToggleReducedMotion => {
                self.heatmap_focus_active = false;
                self.anim.set_reduced_motion(!self.anim.reduced_motion);
            }
            Message::ToggleGuideDrawer => {
                self.heatmap_focus_active = false;
                if should_use_drawer(self.window_width) {
                    self.guide_drawer_open = !self.guide_drawer_open;
                } else {
                    self.guide_drawer_open = false;
                }
            }
            Message::CloseGuideDrawer => {
                self.heatmap_focus_active = false;
                self.guide_drawer_open = false;
            }
            Message::WindowResized(width) => {
                self.window_width = width;
                apply_window_resize(&mut self.guide_drawer_open, width);
            }
            Message::HeatmapPaint(date) => {
                self.heatmap_focus_active = true;
                self.focused_date = Some(date.clone());
                let brush = self.brush_count.clamp(MIN_BRUSH_COUNT, MAX_BRUSH_COUNT);
                if paint_cell(
                    &mut self.draft_counts,
                    &date,
                    brush,
                    self.session.is_repo_busy(),
                ) {
                    self.rebuild_heatmap_grid();
                }
            }
            Message::HeatmapErase(date) => {
                self.heatmap_focus_active = true;
                self.focused_date = Some(date.clone());
                if paint_cell(&mut self.draft_counts, &date, 0, self.session.is_repo_busy()) {
                    self.rebuild_heatmap_grid();
                }
            }
            Message::HeatmapFocusDate(date) => {
                self.heatmap_focus_active = true;
                self.focused_date = Some(date);
            }
            Message::HeatmapBlur => {
                self.heatmap_focus_active = false;
            }
            Message::SetBrushCount(count) => {
                self.heatmap_focus_active = false;
                self.brush_count = count.clamp(MIN_BRUSH_COUNT, MAX_BRUSH_COUNT);
            }
            Message::StepBrushCount(delta) => {
                self.heatmap_focus_active = false;
                self.brush_count = step_brush_count(self.brush_count, delta);
            }
            Message::ToggleOnlyEmptyCells => {
                self.heatmap_focus_active = false;
                self.only_empty_cells = !self.only_empty_cells;
                self.rebuild_heatmap_grid();
            }
            Message::OpenAutoFillModal => {
                self.heatmap_focus_active = false;
                if !self.session.is_repo_busy() {
                    let year_api = self.year_option.as_api_string();
                    let lock = contribution_lock_from(
                        self.sync_result.as_ref(),
                        &self.sync_username_input,
                        &year_api,
                        self.only_empty_cells,
                    );
                    if lock.lock_unverified {
                        self.toasts.push(
                            ToastKind::Info,
                            "Đang bật 'Chỉ tô ô trống' — hãy Fetch ở Bước 1 trước khi Auto-fill.",
                            Instant::now(),
                        );
                    } else {
                        self.autofill_modal = default_modal_state(self.year_option, self.today);
                    }
                }
            }
            Message::CloseAutoFillModal => {
                self.heatmap_focus_active = false;
                self.autofill_modal.open = false;
            }
            Message::AutoFillModalAbsorbClick => {
                self.heatmap_focus_active = false;
            }
            Message::AutoFillFromDateInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.from_date = val;
                self.autofill_modal.validation_error = None;
            }
            Message::AutoFillToDateInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.to_date = val;
                self.autofill_modal.validation_error = None;
            }
            Message::AutoFillMinCommitsInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.min_commits = val;
                self.autofill_modal.validation_error = None;
            }
            Message::AutoFillMaxCommitsInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.max_commits = val;
                self.autofill_modal.validation_error = None;
            }
            Message::AutoFillDensityInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.density_percent = val;
                self.autofill_modal.validation_error = None;
            }
            Message::AutoFillToggleReduceWeekends(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.reduce_weekends = val;
            }
            Message::ApplyAutoFill => {
                self.heatmap_focus_active = false;
                if self.session.is_repo_busy() {
                    return Task::none();
                }
                match parse_autofill_form(&self.autofill_modal) {
                    Err(err) => {
                        self.autofill_modal.validation_error = Some(err);
                    }
                    Ok(config) => {
                        let year_api = self.year_option.as_api_string();
                        let lock = contribution_lock_from(
                            self.sync_result.as_ref(),
                            &self.sync_username_input,
                            &year_api,
                            self.only_empty_cells,
                        );
                        let mut rng = fastrand::Rng::new();
                        let next_draft = generate_auto_fill_draft(
                            AutoFillParams {
                                config: &config,
                                fetched_days: &self.fetched_days,
                                current_draft: &self.draft_counts,
                                only_empty_cells: self.only_empty_cells,
                                range_start: Some(&self.heatmap_grid.range_start),
                                range_end: Some(&self.heatmap_grid.range_end),
                                today: self.today,
                            },
                            &mut || rng.f64(),
                        );

                        if auto_fill_changed_nothing(
                            &self.draft_counts,
                            &next_draft,
                            &lock.locked_dates,
                            self.year_option,
                            self.today,
                        ) {
                            self.toasts.push(
                                ToastKind::Info,
                                "Không có ô hợp lệ nào thay đổi.",
                                Instant::now(),
                            );
                        } else {
                            self.draft_counts = next_draft;
                            self.rebuild_heatmap_grid();
                            self.autofill_modal.open = false;
                            self.autofill_modal.validation_error = None;
                            self.toasts.push(
                                ToastKind::Success,
                                "Đã áp dụng Auto-fill lên biểu đồ nháp.",
                                Instant::now(),
                            );
                        }
                    }
                }
            }
            Message::SetAuthMode(mode) => {
                self.heatmap_focus_active = false;
                self.identity_touched = true;
                self.user_interacted_sync = true;
                self.auth_mode = mode;
                if mode != AuthMode::Pat {
                    self.pat_input.clear();
                }
            }
            Message::RefreshGhAccount => {
                self.heatmap_focus_active = false;
                if !(self.sync_loading || self.account_loading) {
                    self.account_loading = true;
                    return Self::load_account_task(&self.services, true);
                }
            }
            Message::AccountStatusLoaded(account) => {
                self.account_loading = false;
                self.account_status = Some(account.clone());

                let saved_username = self
                    .saved_config
                    .as_ref()
                    .map_or("", |c| c.github_username.as_str());
                let identity = startup_identity(
                    self.identity_touched,
                    saved_username,
                    Some(&account),
                    Some(&account),
                );
                if let Some(mode) = identity.auth_mode {
                    self.auth_mode = mode;
                    if mode != AuthMode::Pat {
                        self.pat_input.clear();
                    }
                }
                if let Some(username) = identity.username {
                    self.sync_username_input = username;
                    self.rebuild_heatmap_grid();
                }

                let mut tasks = Vec::new();
                if let Some(avatar_url) = account
                    .avatar_url
                    .as_deref()
                    .filter(|u| is_allowed_avatar_url(u))
                {
                    if self.avatar_url_loaded.as_deref() != Some(avatar_url) {
                        let url_owned = avatar_url.to_string();
                        let client = self.services.http_client.clone();
                        tasks.push(Task::perform(
                            async move {
                                let res = fetch_avatar_bytes(&client, &url_owned).await;
                                (url_owned, res)
                            },
                            |(url, res)| Message::AvatarBytesLoaded(url, res),
                        ));
                    }
                }

                if !self.boot_fetch_dispatched && !self.sync_loading {
                    if let Some(params) =
                        boot_fetch_request(Some(&account), self.user_interacted_sync)
                    {
                        self.boot_fetch_dispatched = true;
                        self.sync_loading = true;
                        self.session.activity_start(ActivityKind::Sync);
                        tasks.push(Self::fetch_contributions_task(
                            &self.services,
                            params.target_username,
                            params.target_year,
                            params.target_auth_mode,
                            None,
                            params.persist_username,
                        ));
                    }
                }

                self.maybe_settle_startup();
                if !tasks.is_empty() {
                    return Task::batch(tasks);
                }
            }
            Message::AvatarBytesLoaded(url, Ok(bytes)) => {
                self.avatar_url_loaded = Some(url);
                self.avatar_handle = Some(image::Handle::from_bytes(bytes));
            }
            Message::AvatarBytesLoaded(_, Err(_)) => {}
            Message::SyncUsernameInput(val) => {
                self.heatmap_focus_active = false;
                self.identity_touched = true;
                self.user_interacted_sync = true;
                self.sync_username_input = val;
                self.rebuild_heatmap_grid();
            }
            Message::PatInput(val) => {
                self.heatmap_focus_active = false;
                self.user_interacted_sync = true;
                self.pat_input = val;
            }
            Message::SelectYear(choice) => {
                self.heatmap_focus_active = false;
                self.user_interacted_sync = true;
                self.year_option = choice.option;
                self.rebuild_heatmap_grid();
            }
            Message::SubmitFetch => {
                self.heatmap_focus_active = false;
                self.user_interacted_sync = true;
                let username = self.sync_username_input.trim().to_string();
                if self.sync_loading || username.is_empty() {
                    return Task::none();
                }
                let token = if self.auth_mode == AuthMode::Pat {
                    let trimmed = self.pat_input.trim().to_string();
                    if trimmed.is_empty() {
                        self.sync_error = Some("Vui lòng nhập PAT trước khi Fetch.".to_string());
                        return Task::none();
                    }
                    Some(trimmed)
                } else {
                    None
                };

                self.sync_loading = true;
                self.sync_error = None;
                self.session.activity_start(ActivityKind::Sync);
                return Self::fetch_contributions_task(
                    &self.services,
                    username,
                    self.year_option,
                    self.auth_mode,
                    token,
                    true,
                );
            }
            Message::SyncCompleted(result) => {
                // RAM-only PAT invariant: clear immediately on completion regardless of outcome.
                self.pat_input.clear();
                self.sync_loading = false;
                match result {
                    Ok(resp) => {
                        self.session.activity_end(ActivityKind::Sync, true);
                        self.sync_error = None;
                        if self.sync_username_input.trim().is_empty()
                            || self
                                .sync_username_input
                                .trim()
                                .eq_ignore_ascii_case(&resp.username)
                        {
                            self.sync_username_input = resp.username.clone();
                        }
                        let msg = format!(
                            "Đã đồng bộ {} contributions cho @{}.",
                            resp.total_contributions, resp.username
                        );
                        self.sync_result = Some(resp);
                        self.rebuild_heatmap_grid();
                        self.toasts.push(ToastKind::Success, msg, Instant::now());
                    }
                    Err(err) => {
                        self.session.activity_end(ActivityKind::Sync, false);
                        self.sync_error = Some(err.clone());
                        self.toasts.push(ToastKind::Error, err, Instant::now());
                    }
                }
                self.maybe_settle_startup();
            }
            Message::RetryLoadConfig => {
                self.heatmap_focus_active = false;
                if !self.config_loading {
                    self.config_loading = true;
                    self.config_error = None;
                    return Self::load_config_task(&self.services);
                }
            }
            Message::RepoConfigLoaded(result) => {
                self.config_loading = false;
                match result {
                    Ok(resp) => {
                        self.apply_config_and_status(resp, false);
                    }
                    Err(err) => {
                        self.config_loaded = false;
                        self.config_error = Some(err);
                    }
                }
            }
            Message::RepoPathInput(val) => {
                self.heatmap_focus_active = false;
                self.repo_path_draft = Some(val);
            }
            Message::PickRepoFolder => {
                self.heatmap_focus_active = false;
                if !self.config_loaded || self.session.is_repo_busy() {
                    return Task::none();
                }
                let services = Arc::clone(&self.services);
                return Task::perform(
                    async move {
                        let chosen = rfd::AsyncFileDialog::new()
                            .pick_folder()
                            .await
                            .map(|handle| handle.path().to_path_buf());
                        let storage = services.storage.clone();
                        tokio::task::spawn_blocking(move || {
                            validate_picked_folder_path(&storage, chosen)
                        })
                        .await
                        .unwrap_or_else(|e| PickFolderResponse {
                            path: None,
                            error: Some(format!("Không thể kiểm tra thư mục đã chọn: {e}")),
                        })
                    },
                    Message::FolderPicked,
                );
            }
            Message::FolderPicked(resp) => {
                if let Some(path) = resp.path {
                    self.repo_path_draft = Some(path);
                } else if let Some(err) = resp.error {
                    self.toasts.push(ToastKind::Error, err, Instant::now());
                }
            }
            Message::BindRepoPath => {
                self.heatmap_focus_active = false;
                let path = self.current_repo_path().trim().to_string();
                if !self.config_loaded || self.session.is_repo_busy() || path.is_empty() {
                    return Task::none();
                }
                self.session.activity_start(ActivityKind::Repo);
                let services = Arc::clone(&self.services);
                return Task::perform(
                    async move {
                        repo_save_config_service(&services, Some(path), None, None, None, None)
                            .await
                    },
                    Message::RepoConfigUpdated,
                );
            }
            Message::InitDedicatedRepo => {
                self.heatmap_focus_active = false;
                let path = self.current_repo_path().trim().to_string();
                if !self.config_loaded || self.session.is_repo_busy() || path.is_empty() {
                    return Task::none();
                }
                self.session.activity_start(ActivityKind::Repo);
                let services = Arc::clone(&self.services);
                return Task::perform(
                    async move { repo_init_service(&services, Some(path)).await },
                    Message::RepoConfigUpdated,
                );
            }
            Message::RepoConfigUpdated(result) => match result {
                Ok(resp) => {
                    self.session.activity_end(ActivityKind::Repo, true);
                    self.apply_config_and_status(resp, true);
                    self.toasts.push(
                        ToastKind::Success,
                        "Đã cập nhật repository đích.",
                        Instant::now(),
                    );
                }
                Err(err) => {
                    self.session.activity_end(ActivityKind::Repo, false);
                    self.toasts.push(ToastKind::Error, err, Instant::now());
                }
            },
            Message::AuthorNameInput(val) => {
                self.heatmap_focus_active = false;
                self.author_name_draft = Some(val);
            }
            Message::AuthorEmailInput(val) => {
                self.heatmap_focus_active = false;
                self.author_email_draft = Some(val);
            }
            Message::UseNoreplyEmail(noreply) => {
                self.heatmap_focus_active = false;
                self.author_email_draft = Some(noreply.clone());
                if self.current_author_name().trim().is_empty() {
                    if let Some(fallback_name) = self
                        .account_status
                        .as_ref()
                        .and_then(|a| a.name.as_deref().or(a.login.as_deref()))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        self.author_name_draft = Some(fallback_name.to_string());
                    }
                }
                let is_git_repo = self.repo_status.as_ref().is_some_and(|s| s.is_git_repo);
                let disabled = is_author_save_disabled(
                    self.config_loaded,
                    self.session.is_repo_busy(),
                    is_git_repo,
                    self.current_repo_path(),
                    self.bound_repo_path(),
                );
                let name = self.current_author_name().trim().to_string();
                if !disabled && !name.is_empty() {
                    let repo_path = self.bound_repo_path().to_string();
                    self.session.activity_start(ActivityKind::Repo);
                    let services = Arc::clone(&self.services);
                    return Task::perform(
                        async move {
                            repo_author_service(&services, Some(repo_path), name, noreply).await
                        },
                        Message::RepoStatusUpdated,
                    );
                }
            }
            Message::SaveLocalAuthor => {
                self.heatmap_focus_active = false;
                let is_git_repo = self.repo_status.as_ref().is_some_and(|s| s.is_git_repo);
                if is_author_save_disabled(
                    self.config_loaded,
                    self.session.is_repo_busy(),
                    is_git_repo,
                    self.current_repo_path(),
                    self.bound_repo_path(),
                ) {
                    return Task::none();
                }
                let repo_path = self.bound_repo_path().to_string();
                let name = self.current_author_name().trim().to_string();
                let email = self.current_author_email().trim().to_string();
                self.session.activity_start(ActivityKind::Repo);
                let services = Arc::clone(&self.services);
                return Task::perform(
                    async move {
                        repo_author_service(&services, Some(repo_path), name, email).await
                    },
                    Message::RepoStatusUpdated,
                );
            }
            Message::RemoteUrlInput(val) => {
                self.heatmap_focus_active = false;
                self.remote_url_draft = Some(val);
            }
            Message::StartEditOrigin => {
                self.heatmap_focus_active = false;
                self.editing_origin = true;
                return operation::focus(focus_target_id(RepoFocusTarget::Origin));
            }
            Message::CancelEditOrigin => {
                self.heatmap_focus_active = false;
                self.editing_origin = false;
                self.remote_url_draft = None;
            }
            Message::SaveOrigin => {
                self.heatmap_focus_active = false;
                let is_git_repo = self.repo_status.as_ref().is_some_and(|s| s.is_git_repo);
                let remote_url = self.current_remote_url().trim().to_string();
                if is_origin_save_disabled(
                    self.config_loaded,
                    self.session.is_repo_busy(),
                    is_git_repo,
                    self.current_repo_path(),
                    self.bound_repo_path(),
                    &remote_url,
                ) {
                    return Task::none();
                }
                let repo_path = self.bound_repo_path().to_string();
                self.session.activity_start(ActivityKind::Repo);
                let services = Arc::clone(&self.services);
                return Task::perform(
                    async move { repo_remote_service(&services, Some(repo_path), remote_url).await },
                    Message::RepoStatusUpdated,
                );
            }
            Message::RepoStatusUpdated(result) => match result {
                Ok(status) => {
                    self.session.activity_end(ActivityKind::Repo, true);
                    self.anim
                        .set_repo_counters(status.total_commit_count, status.ahead_count);
                    self.repo_status = Some(status);
                    self.author_name_draft = None;
                    self.author_email_draft = None;
                    self.remote_url_draft = None;
                    self.editing_origin = false;
                    self.toasts.push(
                        ToastKind::Success,
                        "Đã lưu cấu hình repository.",
                        Instant::now(),
                    );
                }
                Err(err) => {
                    self.session.activity_end(ActivityKind::Repo, false);
                    self.toasts.push(ToastKind::Error, err, Instant::now());
                }
            },
            Message::SelectGhRepo(option) => {
                self.heatmap_focus_active = false;
                self.editing_origin = true;
                self.remote_url_draft = Some(option.clone_url);
            }
            Message::RefreshGhRepos => {
                self.heatmap_focus_active = false;
                if !self.repos_loading {
                    self.repos_loading = true;
                    self.repos_error = None;
                    return Self::load_repos_task(&self.services, true);
                }
            }
            Message::ReposLoaded(result) => {
                self.repos_loading = false;
                match result {
                    Ok(repos) => {
                        self.repos = repos;
                        self.repos_error = None;
                    }
                    Err(err) => {
                        self.repos_error = Some(err);
                    }
                }
            }
            Message::OpenExternalUrl(url) => {
                self.heatmap_focus_active = false;
                if !is_allowed_external_url(&url) {
                    self.toasts.push(
                        ToastKind::Error,
                        "URL ngoài không hợp lệ hoặc không thuộc GitHub.",
                        Instant::now(),
                    );
                } else if let Err(err) = open::that_detached(&url) {
                    self.toasts.push(
                        ToastKind::Error,
                        format!("Không thể mở trình duyệt: {err}"),
                        Instant::now(),
                    );
                }
            }
            Message::ClearDraftHoldStart => {
                self.heatmap_focus_active = false;
                if !self.session.is_repo_busy() && !self.draft_counts.is_empty() {
                    self.action_hold.cancel();
                    self.clear_draft_hold.start(Instant::now());
                }
            }
            Message::ActionHoldStart => {
                self.heatmap_focus_active = false;
                if !self.session.is_repo_busy() {
                    self.clear_draft_hold.cancel();
                    self.action_hold.start(Instant::now());
                }
            }
            Message::CancelAllHolds => {
                self.cancel_all_holds();
            }
            Message::EscapePressed => {
                self.heatmap_focus_active = false;
                self.cancel_all_holds();
                self.guide_drawer_open = false;
                self.autofill_modal.open = false;
            }
            Message::DismissToast(id) => {
                self.heatmap_focus_active = false;
                self.toasts.dismiss(id);
            }
            Message::AnimationTick(now) => {
                if self.clear_draft_hold.advance(now) && !self.draft_counts.is_empty() {
                    self.draft_counts.clear();
                    self.rebuild_heatmap_grid();
                    self.toasts.push(
                        ToastKind::Info,
                        "Đã xóa toàn bộ ô nháp trên biểu đồ.",
                        now,
                    );
                }
                if self.action_hold.advance(now) {
                    self.anim.trigger_push_glow();
                    self.toasts.push(
                        ToastKind::Success,
                        "Xác nhận giữ nút thành công!",
                        now,
                    );
                }
                self.toasts.tick(now);
                self.anim
                    .tick(now, self.session.running_activity().is_some());
            }
        }
        Task::none()
    }

    fn view_contributor_zone(&self, matched_sync_username: Option<&str>) -> Element<'_, Message> {
        let mut legend = row![text("Ít").size(11).color(colors::TEXT_MUTED)]
            .spacing(4)
            .align_y(Alignment::Center);
        for level_color in colors::HEATMAP_LEVELS {
            legend = legend.push(
                container(space::Space::new().width(11).height(11)).style(move |_| {
                    container::Style {
                        background: Some(iced::Background::Color(level_color)),
                        border: Border {
                            color: colors::BORDER,
                            width: 1.0,
                            radius: 2.0.into(),
                        },
                        ..container::Style::default()
                    }
                }),
            );
        }
        legend = legend.push(text("Nhiều").size(11).color(colors::TEXT_MUTED));

        let sync_badge = match matched_sync_username {
            Some(user) => format!("@{} · {}", user, self.year_option.label()),
            None => format!("Chưa đồng bộ · {}", self.year_option.label()),
        };

        let header_row = row![
            column![
                text("Contribution Heatmap")
                    .size(15)
                    .color(colors::TEXT_PRIMARY),
                text("Trái: tô nháp (kéo liên tục) · Phải: xóa · Mũi tên + Space/Enter")
                    .size(11)
                    .color(colors::TEXT_MUTED),
            ]
            .spacing(2),
            space::horizontal(),
            text(sync_badge)
                .font(theme::MONO_FONT)
                .size(11)
                .color(colors::TEXT_MUTED),
            container(
                text(format!("Nháp: {} commit", self.heatmap_grid.total_planned))
                    .font(theme::MONO_FONT)
                    .size(11)
                    .color(colors::ACCENT_BLUE),
            )
            .padding([3, 8])
            .style(|_| container::Style {
                background: Some(iced::Background::Color(colors::BG_ELEVATED)),
                border: Border {
                    color: colors::BORDER,
                    width: 1.0,
                    radius: 999.0.into(),
                },
                ..container::Style::default()
            }),
            legend,
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let heatmap_view = heatmap_canvas(
            HeatmapCanvas {
                grid: &self.heatmap_grid,
                grid_revision: self.grid_revision,
                only_empty_cells: self.only_empty_cells,
                busy: self.session.is_repo_busy(),
                focus_active: self.heatmap_focus_active,
                focused_date: self.focused_date.as_deref(),
                caches: &self.heatmap_caches,
                on_paint: Box::new(Message::HeatmapPaint),
                on_erase: Box::new(Message::HeatmapErase),
                on_focus_date: Box::new(Message::HeatmapFocusDate),
                on_blur: Box::new(|| Message::HeatmapBlur),
            },
            168.0,
        );

        let toolbar = paint_toolbar(PaintToolbarProps {
            brush_count: self.brush_count,
            only_empty_cells: self.only_empty_cells,
            busy: self.session.is_repo_busy(),
            draft_is_empty: self.draft_counts.is_empty(),
            clear_draft_hold: &self.clear_draft_hold,
            on_select_brush: Box::new(Message::SetBrushCount),
            on_step_brush: Box::new(Message::StepBrushCount),
            on_toggle_only_empty: Message::ToggleOnlyEmptyCells,
            on_clear_draft_hold_start: Message::ClearDraftHoldStart,
            on_clear_draft_hold_cancel: Message::CancelAllHolds,
            on_open_autofill: Message::OpenAutoFillModal,
        });

        container(
            column![
                container(header_row).padding([12, 16]),
                container(heatmap_view).padding([0, 16]),
                container(toolbar).padding([8, 16]),
            ]
            .spacing(6)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .style(theme::card_style)
        .into()
    }

    fn view_stage_card(&self, computed_wf: &ComputedWorkflow) -> Element<'_, Message> {
        let step = self.session.selected_step_id;
        let year_api = self.year_option.as_api_string();
        let lock = contribution_lock_from(
            self.sync_result.as_ref(),
            &self.sync_username_input,
            &year_api,
            self.only_empty_cells,
        );

        let inner: Element<'_, Message> = match step {
            StepId::Sync => step_sync(StepSyncProps {
                auth_mode: self.auth_mode,
                username_input: &self.sync_username_input,
                pat_input: &self.pat_input,
                year_option: self.year_option,
                current_year: self.today.year(),
                sync_loading: self.sync_loading,
                account_loading: self.account_loading,
                account: self.account_status.as_ref(),
                matched_sync: lock.matched_sync,
                sync_error: self.sync_error.as_deref(),
                on_set_auth_mode: Message::SetAuthMode,
                on_refresh_gh: Message::RefreshGhAccount,
                on_username_input: Message::SyncUsernameInput,
                on_pat_input: Message::PatInput,
                on_select_year: Message::SelectYear,
                on_submit_fetch: Message::SubmitFetch,
                on_select_step: Message::SelectStep,
            }),
            StepId::Repo => {
                let step2_done = computed_wf
                    .steps
                    .get(StepId::Repo.index())
                    .is_some_and(|s| s.state == StepState::Done);
                step_repo(StepRepoProps {
                    config_loaded: self.config_loaded,
                    config_loading: self.config_loading,
                    config_error: self.config_error.as_deref(),
                    busy: self.session.is_repo_busy(),
                    bound_repo_path: self.bound_repo_path(),
                    repo_path_draft: self.repo_path_draft.as_deref(),
                    author_name_draft: self.author_name_draft.as_deref(),
                    author_email_draft: self.author_email_draft.as_deref(),
                    remote_url_draft: self.remote_url_draft.as_deref(),
                    editing_origin: self.editing_origin,
                    repo_status: self.repo_status.as_ref(),
                    account: self.account_status.as_ref(),
                    repos: &self.repos,
                    repos_loading: self.repos_loading,
                    repos_error: self.repos_error.as_deref(),
                    step2_done,
                    on_retry_config: Message::RetryLoadConfig,
                    on_repo_path_input: Message::RepoPathInput,
                    on_pick_folder: Message::PickRepoFolder,
                    on_bind_repo: Message::BindRepoPath,
                    on_init_repo: Message::InitDedicatedRepo,
                    on_author_name_input: Message::AuthorNameInput,
                    on_author_email_input: Message::AuthorEmailInput,
                    on_use_noreply: Message::UseNoreplyEmail,
                    on_save_author: Message::SaveLocalAuthor,
                    on_remote_url_input: Message::RemoteUrlInput,
                    on_start_edit_origin: Message::StartEditOrigin,
                    on_cancel_edit_origin: Message::CancelEditOrigin,
                    on_save_origin: Message::SaveOrigin,
                    on_select_gh_repo: Message::SelectGhRepo,
                    on_refresh_repos: Message::RefreshGhRepos,
                    on_select_step: Message::SelectStep,
                })
            }
            StepId::Paint => {
                let planned_entries = visible_plan_from(
                    &self.draft_counts,
                    &lock.locked_dates,
                    self.year_option,
                    self.today,
                );
                let planned_day_count = planned_entries.len();
                let planned_commit_total: u32 = planned_entries
                    .iter()
                    .map(|e| u32::try_from(e.count.max(0)).unwrap_or(u32::MAX))
                    .fold(0u32, u32::saturating_add);
                step_paint(StepPaintProps {
                    planned_commit_total,
                    planned_day_count,
                    lock_unverified: lock.lock_unverified,
                    busy: self.session.is_repo_busy(),
                    on_open_autofill: Message::OpenAutoFillModal,
                    on_select_step: Message::SelectStep,
                })
            }
            StepId::Commits | StepId::Push => self.view_stage_placeholder(),
        };

        container(scrollable(inner).width(Length::Fill))
            .padding([14, 18])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::card_style)
            .into()
    }

    fn view_stage_placeholder(&self) -> Element<'_, Message> {
        let step = self.session.selected_step_id;
        let (title, summary) = match step {
            StepId::Commits => (
                "Bước 4/5 · Cấu hình giờ & Tạo Commit cục bộ",
                "Khu vực chọn khung giờ, mẫu message, xem trước dry-run, tạo commit cục bộ và hoàn tác đợt gần nhất.",
            ),
            StepId::Push => (
                "Bước 5/5 · Kiểm tra & Push lên GitHub",
                "Khu vực kiểm tra an toàn 4 lớp và giữ nút xác nhận để đẩy commit lên GitHub.",
            ),
            _ => ("", ""),
        };

        let mut footer = row![
            svg(icons::check_handle())
                .width(14)
                .height(14)
                .style(|_, _| svg::Style {
                    color: Some(colors::ACCENT_GREEN),
                }),
            text(format!(
                "Stage {} sẵn sàng (slide={:.1}px)",
                step.as_u8(),
                self.anim.stage_slide_offset_px()
            ))
            .font(theme::MONO_FONT)
            .size(11)
            .color(colors::TEXT_MUTED),
            space::horizontal(),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        if step == StepId::Push {
            let can_push = self
                .repo_status
                .as_ref()
                .is_some_and(|s| s.is_git_repo && s.ahead_count > 0 && s.remote_url.is_some());
            footer = footer.push(hold_confirm_button(
                HoldConfirmButton::new(
                    &self.action_hold,
                    "Giữ 1.1s để Push",
                    "Đang xác nhận Push…",
                    Message::ActionHoldStart,
                    Message::CancelAllHolds,
                )
                .tone(HoldTone::Primary)
                .disabled(self.session.is_repo_busy() || !can_push),
                Length::Fixed(165.0),
            ));
        }

        column![
            text(format!("STEP {}/5", step.as_u8()))
                .font(theme::MONO_FONT)
                .size(11)
                .color(colors::ACCENT_BLUE),
            text(title).size(15).color(colors::TEXT_PRIMARY),
            text(summary).size(12).color(colors::TEXT_MUTED),
            footer,
        ]
        .spacing(8)
        .into()
    }

    fn view_left_column(&self, matched_sync_username: Option<&str>) -> Element<'_, Message> {
        let computed_wf = self.compute_workflow();

        let contributor_zone = self.view_contributor_zone(matched_sync_username);
        let timeline_card = container(progress_timeline(
            &computed_wf.steps,
            &self.session,
            &self.anim,
            Message::SelectStep,
        ))
        .padding([14, 18])
        .width(Length::Fill)
        .style(theme::card_style);
        let stage_card = self.view_stage_card(&computed_wf);

        column![contributor_zone, timeline_card, stage_card]
            .spacing(14)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let target_meta = resolve_target_repo_meta(self.repo_status.as_ref(), &self.repos);
        let is_git_repo = self.repo_status.as_ref().is_some_and(|s| s.is_git_repo);
        let ahead_count = self.repo_status.as_ref().map_or(0, |s| s.ahead_count);
        let matched_sync_username = self.matched_sync().map(|s| s.username.as_str());

        let main_layout = responsive(move |size| {
            let chrome = responsive_chrome_state(size.width);

            let header = slim_header(SlimHeaderProps {
                auth_mode: self.auth_mode,
                account: self.account_status.as_ref(),
                avatar_handle: self.avatar_handle.as_ref(),
                reduced_motion: self.anim.reduced_motion,
                is_narrow: chrome.show_drawer_chip,
                target_meta: target_meta.clone(),
                is_git_repo,
                ahead_count,
                selected_step_id: self.session.selected_step_id,
                guide_drawer_open: self.guide_drawer_open,
                on_toggle_reduced_motion: Message::ToggleReducedMotion,
                on_toggle_guide_drawer: Message::ToggleGuideDrawer,
            });

            let left_column = self.view_left_column(matched_sync_username);
            let workspace_body = guide_zone_layout(
                left_column,
                chrome.guide_mode,
                GuideZoneProps {
                    selected_step_id: self.session.selected_step_id,
                    status: self.repo_status.as_ref(),
                    meta: target_meta.clone(),
                    account: self.account_status.as_ref(),
                    anim: &self.anim,
                    is_pushing: self.session.is_pushing(),
                    guide_drawer_open: self.guide_drawer_open,
                    on_close_drawer: Message::CloseGuideDrawer,
                    on_focus_repo: Message::FocusRepoStep,
                    on_open_external_url: Message::OpenExternalUrl,
                },
            );

            container(
                column![header, workspace_body]
                    .spacing(14)
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .padding([12, 18])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(iced::Background::Color(colors::BG_CANVAS)),
                text_color: Some(colors::TEXT_PRIMARY),
                ..container::Style::default()
            })
            .into()
        })
        .width(Length::Fill)
        .height(Length::Fill);

        let mut root = Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(main_layout);
        if self.autofill_modal.open {
            root = root.push(autofill_modal_overlay(AutoFillModalProps {
                state: &self.autofill_modal,
                busy: self.session.is_repo_busy(),
                on_close: Message::CloseAutoFillModal,
                on_absorb_click: Message::AutoFillModalAbsorbClick,
                on_from_date_change: Message::AutoFillFromDateInput,
                on_to_date_change: Message::AutoFillToDateInput,
                on_min_commits_change: Message::AutoFillMinCommitsInput,
                on_max_commits_change: Message::AutoFillMaxCommitsInput,
                on_density_change: Message::AutoFillDensityInput,
                on_toggle_reduce_weekends: Message::AutoFillToggleReduceWeekends,
                on_apply: Message::ApplyAutoFill,
            }));
        }
        if self.toasts.has_active() {
            root = root.push(toast_stack(&self.toasts, Message::DismissToast));
        }
        root.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use git_canvas_core::gh_cli::GhService;
    use git_canvas_core::github::build_http_client;
    use git_canvas_core::models::ContributionsSource;
    use git_canvas_core::storage::{StoragePaths, StorageService};

    fn test_services() -> Arc<AppServices> {
        let storage = StorageService::new(
            StoragePaths {
                config_file: PathBuf::from(r"C:\ContribFillerTests\app-data\.tool-config.json"),
                history_file: PathBuf::from(r"C:\ContribFillerTests\app-data\.tool-history.json"),
                default_repo_path: PathBuf::from(r"C:\ContribFillerTests\default-repo"),
            },
            PathBuf::from(r"C:\ContribFillerTests\app-root"),
            vec![PathBuf::from(r"C:\ContribFillerTests\app-data")],
        );
        Arc::new(AppServices {
            storage,
            gh: GhService::new(),
            http_client: build_http_client().expect("http client"),
            repo_mutex: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    #[test]
    fn boot_starts_with_zero_idle_frame_subscription() {
        let (app, _) = App::boot(test_services());
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn selecting_step_activates_frames_and_settles_to_idle() {
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::SelectStep(StepId::Paint));
        assert!(app.needs_animation_frames());

        let t0 = Instant::now();
        for i in 0..=50 {
            let _ = app.update(Message::AnimationTick(t0 + Duration::from_millis(i * 16)));
        }
        assert!(!app.needs_animation_frames());
        assert_eq!(app.session.selected_step_id, StepId::Paint);
    }

    #[test]
    fn selecting_same_step_does_not_start_transition() {
        let (mut app, _) = App::boot(test_services());
        assert_eq!(app.session.selected_step_id, StepId::Sync);
        let _ = app.update(Message::SelectStep(StepId::Sync));
        assert!(!app.needs_animation_frames());
        assert_eq!(app.anim.stage_slide, 0.0);
    }

    #[test]
    fn hold_confirm_and_toast_expiry_activate_and_settles_to_idle() {
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::ActionHoldStart);
        assert!(app.action_hold.is_holding());
        assert!(app.needs_animation_frames());

        // Cancel immediately via Escape / Unfocused / Release handler
        let _ = app.update(Message::CancelAllHolds);
        assert!(!app.action_hold.is_holding());
        assert!(!app.needs_animation_frames());

        // Complete action_hold cleanly and let resulting toast + push glow expire to idle
        let t0 = Instant::now();
        app.action_hold.start(t0);
        assert!(app.needs_animation_frames());
        let _ = app.update(Message::AnimationTick(t0 + Duration::from_millis(1150)));
        assert!(!app.action_hold.is_holding());
        assert!(app.toasts.has_active());
        assert!(app.needs_animation_frames());

        // Advance past 3.5s toast lifetime and 1s glow
        let _ = app.update(Message::AnimationTick(t0 + Duration::from_millis(5000)));
        assert!(!app.toasts.has_active());
        assert!(!app.anim.is_active());
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn heatmap_blur_and_non_heatmap_actions_clear_focus() {
        let (mut app, _) = App::boot(test_services());
        assert!(!app.heatmap_focus_active);

        let _ = app.update(Message::HeatmapFocusDate("2026-05-01".to_string()));
        assert!(app.heatmap_focus_active);

        let _ = app.update(Message::HeatmapBlur);
        assert!(!app.heatmap_focus_active);

        let _ = app.update(Message::HeatmapPaint("2026-05-02".to_string()));
        assert!(app.heatmap_focus_active);

        let _ = app.update(Message::SelectStep(StepId::Repo));
        assert!(!app.heatmap_focus_active);

        let _ = app.update(Message::HeatmapFocusDate("2026-05-03".to_string()));
        assert!(app.heatmap_focus_active);
        let _ = app.update(Message::RepoPathInput("C:\\Temp\\repo".to_string()));
        assert!(!app.heatmap_focus_active);

        let _ = app.update(Message::HeatmapFocusDate("2026-05-04".to_string()));
        assert!(app.heatmap_focus_active);
        let _ = app.update(Message::ActionHoldStart);
        assert!(!app.heatmap_focus_active);
        let _ = app.update(Message::CancelAllHolds);
    }

    #[test]
    fn drawer_auto_closes_on_wide_resize_focus_repo_step_and_escape() {
        let (mut app, _) = App::boot(test_services());

        // Narrow width allows drawer toggle
        let _ = app.update(Message::WindowResized(1000.0));
        assert_eq!(app.window_width, 1000.0);
        let _ = app.update(Message::ToggleGuideDrawer);
        assert!(app.guide_drawer_open);

        // Resizing >= 1120.0 auto-closes drawer
        let _ = app.update(Message::WindowResized(1120.0));
        assert!(!app.guide_drawer_open);

        // FocusRepoStep clears guide_drawer_open BEFORE jumping to Step 2 and auto-expands origin editor
        let _ = app.update(Message::WindowResized(980.0));
        let _ = app.update(Message::ToggleGuideDrawer);
        assert!(app.guide_drawer_open);
        assert!(!app.editing_origin);
        let _ = app.update(Message::FocusRepoStep(RepoFocusTarget::Origin));
        assert!(!app.guide_drawer_open);
        assert!(app.editing_origin);
        assert_eq!(app.session.selected_step_id, StepId::Repo);
        assert_eq!(
            app.session.repo_focus.map(|f| f.target),
            Some(RepoFocusTarget::Origin)
        );

        // Escape closes open drawer and cancels any active holds
        let _ = app.update(Message::ToggleGuideDrawer);
        let _ = app.update(Message::ActionHoldStart);
        assert!(app.guide_drawer_open);
        assert!(app.action_hold.is_holding());
        let _ = app.update(Message::EscapePressed);
        assert!(!app.guide_drawer_open);
        assert!(!app.action_hold.is_holding());
    }

    #[test]
    fn pat_buffer_clears_on_auth_mode_switch_and_sync_completion() {
        let (mut app, _) = App::boot(test_services());

        let _ = app.update(Message::SetAuthMode(AuthMode::Pat));
        let _ = app.update(Message::PatInput("ghp_secret_ram_token".to_string()));
        assert_eq!(app.pat_input, "ghp_secret_ram_token");

        // Switching away from AuthMode::Pat immediately clears pat_input
        let _ = app.update(Message::SetAuthMode(AuthMode::Public));
        assert!(app.pat_input.is_empty());

        // Staying on AuthMode::Pat preserves typing, and SyncCompleted clears on both Err and Ok
        let _ = app.update(Message::SetAuthMode(AuthMode::Pat));
        let _ = app.update(Message::PatInput("ghp_another_token".to_string()));
        let _ = app.update(Message::SyncCompleted(Err("network error".to_string())));
        assert!(app.pat_input.is_empty());

        let _ = app.update(Message::PatInput("ghp_ok_token".to_string()));
        let _ = app.update(Message::SyncCompleted(Ok(ContributionsResponse {
            username: "octocat".to_string(),
            year: "last-year".to_string(),
            source: ContributionsSource::Graphql,
            includes_private: true,
            is_estimated_count: false,
            total_contributions: 12,
            days: BTreeMap::new(),
        })));
        assert!(app.pat_input.is_empty());
    }

    #[test]
    fn autofill_modal_applies_and_reports_no_change_cleanly() {
        let (mut app, _) = App::boot(test_services());
        app.only_empty_cells = false;
        app.rebuild_heatmap_grid();

        let _ = app.update(Message::OpenAutoFillModal);
        assert!(app.autofill_modal.open);

        // Density 0% changes nothing -> keeps modal open and pushes Info toast
        let _ = app.update(Message::AutoFillDensityInput("0".to_string()));
        let _ = app.update(Message::ApplyAutoFill);
        assert!(app.autofill_modal.open);
        assert!(app.draft_counts.is_empty());
        assert!(app.toasts.has_active());

        // Density 100% populates draft_counts, closes modal, and updates heatmap total
        let _ = app.update(Message::AutoFillDensityInput("100".to_string()));
        let _ = app.update(Message::AutoFillToggleReduceWeekends(false));
        let _ = app.update(Message::ApplyAutoFill);
        assert!(!app.autofill_modal.open);
        assert!(app.heatmap_grid.total_planned > 0);
    }

    #[test]
    fn open_external_url_rejects_disallowed_urls_with_error_toast() {
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::OpenExternalUrl("https://evil.com/phish".to_string()));
        assert!(app.toasts.has_active());
    }

    #[test]
    fn brush_count_paint_and_clear_draft_hold_900ms() {
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::SetBrushCount(3));
        assert_eq!(app.brush_count, 3);
        let _ = app.update(Message::StepBrushCount(1));
        assert_eq!(app.brush_count, 4);

        let date = app.focused_date.clone().expect("focused date");
        let _ = app.update(Message::HeatmapPaint(date.clone()));
        assert_eq!(app.draft_counts.get(&date).copied(), Some(4));

        let t0 = Instant::now();
        app.clear_draft_hold.start(t0);
        assert!(!app.clear_draft_hold.advance(t0 + Duration::from_millis(500)));
        let _ = app.update(Message::AnimationTick(t0 + Duration::from_millis(950)));
        assert!(app.draft_counts.is_empty());
        assert_eq!(app.heatmap_grid.total_planned, 0);
    }
}
