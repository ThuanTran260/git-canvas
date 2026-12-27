use git_canvas_core::lang::{self, Lang};
use git_canvas_core::{t, tf};
use git_canvas_core::browse::patch::{drawable, ends_the_shaper, unsafe_to_draw};
use git_canvas_core::update::{note_path, SavedDraft};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate};
use git_canvas_core::calendar::{
    build_calendar_grid, get_range_for_year, get_year_options, CalendarGrid, LevelScale,
    YearOption,
};
use git_canvas_core::draft::{
    adjust_cell, auto_fill_changed_nothing, boot_fetch_request, contribution_lock_from, form_value,
    is_author_save_disabled, is_batch_pushed, is_large_batch_confirmed, is_origin_save_disabled,
    keep_for_repo, paint_cell, preview_input_key, startup_identity, validate_schedule,
    visible_plan_from, BootFetchParams, ContributionLock, MAX_PLANNED_COUNT,
};
use git_canvas_core::gh_cli::evaluate_email_match;
use git_canvas_core::git::SAFE_BATCH_WARNING_THRESHOLD;
use git_canvas_core::models::{
    AuthMode, BatchRecord, CommitEntryInput, ConfigAndStatusResponse, ContributionsResponse,
    DayContribution, EmailMatchStatus, ExecuteResponse, GitHubAccountStatus, GitHubRepoSummary,
    PickFolderResponse, PreviewResponse, PushRepoResponse, RepoStatus, ToolConfig, UndoResponse,
};
use git_canvas_core::services::{
    commits_execute_service, commits_preview_service, commits_undo_service, fetch_avatar_bytes,
    github_account_service, github_contributions_service, github_repos_service,
    is_allowed_avatar_url, is_allowed_external_url, repo_author_service, repo_get_config_service,
    repo_init_service, repo_push_service, repo_remote_service, repo_save_config_service,
    repo_status_service, validate_picked_folder_path, AppServices,
};
use git_canvas_core::storage::DEFAULT_TEMPLATES;
use git_canvas_core::workflow::{
    activity_label, compute_workflow_state, is_repo_ready, node_visual, resolve_target_repo_meta,
    ActivityKind, ComputedWorkflow, Direction, NodeVisual, RepoFocusTarget, StepId, StepState,
    WorkflowInput, WorkflowSession,
};
use iced::widget::{
    column, container, image, operation, responsive, scrollable, text, text_editor, Stack, space,
};
use iced::{Element, Length, Point, Size, Subscription, Task};

use crate::anim::AnimState;
use crate::cell_fx::{level_color, CellFx, CellKey, FxKind, PaintOrigin};
use crate::commit_ticks::CommitTicks;
use crate::explore::{self, Explore};
use crate::flight::{flight_layer, pill, Flights};
use crate::glass::{glass_panel, glass_panel_fit};
use crate::handover::HandOver;
use crate::licenses;
use crate::widgets::notice::with_strip;
use crate::widgets::wave_link::wave_scope;
use crate::motion::{self, FrameClock, WaveField};
use crate::pending::PendingPush;
use crate::refresh::{level_changes, RefreshOutcome, RefreshVeil, TotalTween};
use crate::theme::{self, radii, role};
use crate::update::{self, Updates};
use crate::update_host::{self, Host};
use crate::views::autofill_modal::{
    autofill_modal_overlay, compute_autofill_preview_and_draft, default_modal_state,
    AutoFillModalProps, AutoFillModalState, AutoFillMode, AutoFillPlan,
};
use crate::views::guide_zone::{drawer_overlay, DrawerOverlayProps, DrawerTab, DRAWER_WIDTH_PX};
use crate::views::hero::{hero, DraftBadge, HeroProps};
use crate::views::inspector::{action_row, inspector, scrolling_body};
use crate::views::boot::{self, BootScreen, BootStatus};
use crate::views::loading::{
    activity_status_strip, heatmap_input_blocker, preview_skeleton, top_shimmer_bar,
};
use crate::views::paint_toolbar::{
    draft_action_row, resolve_next_action, step_brush_count, BrushProps, DraftActionProps,
    NextAction, NextActionInput, MAX_BRUSH_COUNT, MIN_BRUSH_COUNT,
};
use crate::views::glass_gpu::SurfaceInput;
use crate::views::shell::{shell, ShellProps};
use crate::views::shell_stage::STEPS_GONE;
use crate::views::sidebar::{
    authenticated_login, icon_rail, sidebar, RepoChipTone,
    ExploreEntry, SidebarProps, StepGlyph, StepRow,
};
use crate::views::steps::step_commits::{commits_detail, step_commits, StepCommitsProps};
use crate::views::steps::step_paint::{draft_list, step_paint, StepPaintProps};
use crate::views::steps::step_push::{
    can_push_now, push_detail, push_hold_button, step_push, StepPushProps,
};
use crate::views::steps::step_repo::{
    focus_target_id, repo_detail, repo_primary, step_repo, RepoPickOption, StepRepoProps,
};
use crate::views::steps::Stagger;
use crate::views::steps::step_sync::{
    step_sync, sync_detail, sync_primary, StepSyncProps, YearChoice,
};
use crate::views::update_card::{self, update_card, Hold};
use crate::widgets::heatmap::{
    find_cell_coords, heatmap_canvas, heatmap_fitted_height, FxView, HeatmapCaches, HeatmapCanvas,
    HeatmapVeil,
};
use crate::widgets::hold_button::HoldConfirmState;
use crate::widgets::timeline::step_badge_display;
use crate::widgets::toast::{toast_stack, ToastKind, ToastStack};

const DEFAULT_WINDOW_SIZE: Size = Size::new(1360.0, 860.0);
const MIN_WINDOW_SIZE: Size = Size::new(1120.0, 720.0);
/// Share of the monitor the window may take.
const MONITOR_FIT_RATIO: f32 = 0.9;
/// Logical pixels kept free around the client area: side borders, and the title bar plus taskbar.
const WIDTH_RESERVE: f32 = 32.0;
const HEIGHT_RESERVE: f32 = 96.0;

/// Logical height of the Windows taskbar and of a native title bar.
const TASKBAR_HEIGHT: f32 = 48.0;
const TITLE_BAR_HEIGHT: f32 = 31.0;

/// Window dimensions, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowPlan {
    pub size: Size,
    pub min_size: Size,
}

/// The default window, shrunk per axis on monitors too small to hold it.
pub fn window_plan(monitor: Option<Size>) -> WindowPlan {
    let size = monitor.map_or(DEFAULT_WINDOW_SIZE, |monitor| {
        Size::new(
            DEFAULT_WINDOW_SIZE
                .width
                .min(monitor.width * MONITOR_FIT_RATIO)
                .min(monitor.width - WIDTH_RESERVE),
            DEFAULT_WINDOW_SIZE
                .height
                .min(monitor.height * MONITOR_FIT_RATIO)
                .min(monitor.height - HEIGHT_RESERVE),
        )
    });
    let min_size = Size::new(
        MIN_WINDOW_SIZE.width.min(size.width),
        MIN_WINDOW_SIZE.height.min(size.height),
    );
    WindowPlan { size, min_size }
}

/// Centres a window of inner `size`, title bar included, in the area above the taskbar.
fn window_position(monitor: Size, size: Size) -> Point {
    let free_height = monitor.height - TASKBAR_HEIGHT - TITLE_BAR_HEIGHT - size.height;
    Point::new(
        ((monitor.width - size.width) / 2.0).max(0.0),
        (free_height / 2.0).max(0.0),
    )
}

/// Where the window opens. The OS default cascades every launch further down, until the
/// action row sits below the taskbar.
pub fn initial_window_position(size: Size, monitor: Size) -> Point {
    window_position(monitor, size)
}

/// One year offered by the hero's year control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct YearEntry {
    option: YearOption,
    active: bool,
    enabled: bool,
}

const CLEAR_DRAFT_HOLD_DURATION: Duration = Duration::from_millis(900);
const UNDO_HOLD_DURATION: Duration = Duration::from_millis(900);
const ACTION_HOLD_DURATION: Duration = Duration::from_millis(1100);
/// Two clicks within this time are a double click (the default of Windows).
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// How often the app looks whether unsaved painted days are due to be written.
const SAVE_TICK: Duration = Duration::from_millis(500);

const AVATAR_MAX_DIM: u32 = 36;
const MAX_AVATAR_DECODE_DIM: u32 = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedAvatar {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// One line made safe to draw: some characters end the text shaper.
fn clean_line(text: &mut String) {
    *text = text.replace(unsafe_to_draw, " ");
}

fn avatar_decode_limits() -> ::image::Limits {
    let mut limits = ::image::Limits::default();
    limits.max_image_width = Some(MAX_AVATAR_DECODE_DIM);
    limits.max_image_height = Some(MAX_AVATAR_DECODE_DIM);
    limits.max_alloc = Some(64 * 1024 * 1024);
    limits
}

fn open_avatar_reader(bytes: &[u8]) -> Result<::image::ImageReader<std::io::Cursor<&[u8]>>, String> {
    let mut reader = ::image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|err| tf!("Không thể đọc định dạng avatar: {err}", "Could not read the avatar format: {err}"))?;
    reader.limits(avatar_decode_limits());
    Ok(reader)
}

fn decode_and_downscale_avatar(bytes: &[u8]) -> Result<DecodedAvatar, String> {
    if bytes.is_empty() {
        return Err("Avatar payload is empty.".to_string());
    }

    let header_reader = open_avatar_reader(bytes)?;
    let (w, h) = header_reader
        .into_dimensions()
        .map_err(|err| tf!("Không thể đọc kích thước avatar: {err}", "Could not read the avatar size: {err}"))?;
    if w == 0 || h == 0 {
        return Err("Avatar image has zero dimensions.".to_string());
    }
    if w > MAX_AVATAR_DECODE_DIM || h > MAX_AVATAR_DECODE_DIM {
        return Err(format!(
            "Avatar dimensions ({w}x{h}) exceed maximum ({MAX_AVATAR_DECODE_DIM}px)."
        ));
    }
    // Guard extreme aspect ratios before resize_to_fill upscales the shorter side to 36px.
    if w.max(h) > AVATAR_MAX_DIM {
        let min_dim = w.min(h);
        let scaled_max = (u64::from(w.max(h)) * u64::from(AVATAR_MAX_DIM)) / u64::from(min_dim);
        if scaled_max > u64::from(MAX_AVATAR_DECODE_DIM) {
            return Err(format!(
                "Avatar aspect ratio ({w}x{h}) is too extreme to downscale safely."
            ));
        }
    }

    let decode_reader = open_avatar_reader(bytes)?;
    let img = decode_reader
        .decode()
        .map_err(|err| tf!("Không thể giải mã avatar: {err}", "Could not decode the avatar: {err}"))?;
    let (dw, dh) = (img.width(), img.height());
    if dw == 0 || dh == 0 || dw > MAX_AVATAR_DECODE_DIM || dh > MAX_AVATAR_DECODE_DIM {
        return Err("Avatar image has invalid decoded dimensions.".to_string());
    }
    let resized = if dw.max(dh) > AVATAR_MAX_DIM {
        img.resize_to_fill(
            AVATAR_MAX_DIM,
            AVATAR_MAX_DIM,
            ::image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    let rgba = resized.into_rgba8();
    let (rw, rh) = rgba.dimensions();
    if rw == 0 || rh == 0 {
        return Err("Decoded avatar has zero dimensions.".to_string());
    }
    Ok(DecodedAvatar {
        width: rw,
        height: rh,
        rgba: rgba.into_raw(),
    })
}

#[derive(Debug, Clone)]
pub enum Message {
    /// "Khám phá" and everything in it.
    Explore(explore::Message),
    /// The update of the installed app.
    Update(update::Message),
    SelectStep(StepId),
    FocusRepoStep(RepoFocusTarget),
    ToggleReducedMotion,
    /// The `VI | EN` switch.
    SetLanguage(Lang),
    /// "Nền chuyển động": the glass drifts or stands still.
    ToggleMotionBackground,
    /// The background look at the machine's adapters. With no real GPU the glass stands still.
    AdaptersProbed { software_only: bool },
    ToggleDrawer(DrawerTab),
    SelectDrawerTab(DrawerTab),
    CloseDrawer,
    WindowFocused,
    WindowUnfocused,
    /// The logical size of the window; a window with no area is minimised.
    WindowResized(Size),
    WindowOpened(iced::window::Id),
    WindowRescaled(f32),
    CloseRequested(iced::window::Id),
    /// Sent while painted days wait to be written into the note, with the time.
    SaveDays(Instant),
    /// The logical size of the monitor the window opened on.
    MonitorMeasured(Option<Size>),
    HeatmapPaint(String, PaintOrigin),
    HeatmapErase(String),
    HeatmapFocusDate(String),
    HeatmapBlur,
    HeatmapAdjustCell(String, i32),
    SetBrushCount(u32),
    StepBrushCount(i32),
    ToggleOnlyEmptyCells,
    OpenAutoFillModal,
    CloseAutoFillModal,
    AutoFillModalAbsorbClick,
    AutoFillSelectMode(AutoFillMode),
    AutoFillPixelTextInput(String),
    AutoFillFromDateInput(String),
    AutoFillToDateInput(String),
    AutoFillMinCommitsInput(String),
    AutoFillMaxCommitsInput(String),
    #[cfg_attr(not(test), allow(dead_code))]
    AutoFillDensityInput(String),
    AutoFillDensitySlider(u8),
    AutoFillToggleOnlyEmptyCells(bool),
    AutoFillToggleReduceWeekends(bool),
    ApplyAutoFill,
    SetAuthMode(AuthMode),
    RefreshGhAccount,
    AccountStatusLoaded(GitHubAccountStatus),
    AvatarDecoded(String, Result<DecodedAvatar, String>),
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
    ReposLoaded(u64, Result<Vec<GitHubRepoSummary>, String>),
    OpenExternalUrl(String),
    /// The line "Licenses" at the end of the Guide drawer.
    ShowLicenses,
    LicensesShown(Result<(), String>),
    ToggleScheduleSettings,
    ScheduleStartInput(String),
    ScheduleEndInput(String),
    ScheduleTemplatesAction(text_editor::Action),
    SaveSchedule,
    ScheduleSaved(Result<ConfigAndStatusResponse, String>),
    GeneratePreview,
    /// The paint toolbar's next-step CTA: go to Step 4 and preview the draft.
    ProceedToCommitsFromDraft,
    /// Non-destructive return from Step 4 preview back to Step 3 editing.
    BackToEditDraft,
    PreviewCompleted(Result<PreviewResponse, String>),
    ToggleLargeBatchConfirm(bool),
    ExecuteCommits,
    ExecuteCommitsCompleted(Result<ExecuteResponse, String>),
    UndoHoldStart,
    UndoCommitsCompleted(Result<UndoResponse, String>),
    ReloadRepoStatus,
    ReloadRepoStatusCompleted {
        seq: u64,
        target_repo: String,
        result: Result<RepoStatus, String>,
    },
    PushCompleted(Result<PushRepoResponse, String>),
    RefetchAfterPush,
    ClearDraftHoldStart,
    ActionHoldStart,
    CancelAllHolds,
    EscapePressed,
    DismissToast(u64),
    AnimationTick(Instant),
    /// A press, a touch, a wheel turn or a key while new commits are ticked.
    EndCommitTicks,
    /// "Thử lại" on the boot screen.
    BootRetry,
    /// "Vào app" on the boot screen.
    BootEnter,
}

pub struct App {
    pub services: Arc<AppServices>,
    pub session: WorkflowSession,
    pub anim: AnimState,
    pub today: NaiveDate,
    /// Display scale of the window, at which the glass panels are rendered.
    pub window_scale: f32,
    /// Waves of the moving glass in flight, evaluated by the shell at each frame's own time.
    pub waves: WaveField,
    /// Whether the glass drifts. Lasts for the session, like reduced motion.
    pub motion_background: bool,
    /// Only a software adapter (see `probe_adapters_task`): no drift, waves or pointer light
    /// for this session.
    pub software_gpu: bool,
    /// No activity strip stood above the content a step change takes away.
    strip_waits: bool,
    /// The step changed under Explore, out of reach of a scroll: it still has to open at its top.
    opens_at_top: bool,
    pub window_focused: bool,
    pub window_minimized: bool,
    pub window_size: Size,
    pub year_option: YearOption,
    pub auth_mode: AuthMode,
    pub sync_username_input: String,
    pub pat_input: String,
    pub sync_result: Option<ContributionsResponse>,
    pub sync_error: Option<String>,
    pub sync_loading: bool,
    /// The year changed while a fetch was in flight; fetch again once it completes.
    pub year_refetch_pending: bool,
    pub account_loading: bool,
    pub identity_touched: bool,
    pub user_interacted_sync: bool,
    pub boot_fetch_dispatched: bool,
    /// Startup finished once. The boot screen may still be up then, on a failure.
    pub boot_splash_dismissed: bool,
    pub boot_screen: BootScreen,
    pub account_status: Option<GitHubAccountStatus>,
    pub avatar_url_loaded: Option<String>,
    pub avatar_handle: Option<image::Handle>,
    pub repos: Vec<GitHubRepoSummary>,
    pub repos_loading: bool,
    /// Sequence of the latest repo list request; replies to older ones are ignored.
    pub repos_seq: u64,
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
    pub preview: Option<PreviewResponse>,
    /// Input key captured when the current preview was requested; a preview is only
    /// accepted and executable while the live inputs still produce this key.
    pub preview_request_key: Option<String>,
    pub confirmed_large_batch: Option<(String, usize)>,
    pub status_unconfirmed: bool,
    pub reloading_status: bool,
    pub reload_seq: u64,
    pub reload_target_repo: Option<String>,
    pub last_created_batch: Option<BatchRecord>,
    pub just_pushed: bool,
    pub last_push_summary: Option<PushRepoResponse>,
    /// The last press of "Xem trước N commit →".
    proceeded_at: Option<Instant>,
    /// The system's window to choose a folder is open; a second press opens no other.
    folder_window_open: bool,
    pub schedule_expanded: bool,
    pub schedule_start_draft: Option<String>,
    pub schedule_end_draft: Option<String>,
    pub schedule_templates_text: Option<String>,
    pub schedule_templates_editor: text_editor::Content,
    pub fetched_days: BTreeMap<String, DayContribution>,
    pub draft_counts: BTreeMap<String, u32>,
    /// Commits per day sent to the in-flight Execute; cleared from the draft and
    /// recorded as pending once it succeeds.
    pub executing_counts: BTreeMap<String, u32>,
    /// What undoing put on days of the draft that have not been painted since.
    restored_counts: BTreeMap<String, u32>,
    /// The `grid_revision` whose painted days, year and switch the update has been told.
    watched_revision: u64,
    /// Commits created locally but not pushed yet, plus pushed days GitHub has not shown.
    pub pending_push: PendingPush,
    /// Days whose commits are queued for the next push; drawn with a pending marker.
    pub pending_dates: BTreeSet<String>,
    pub brush_count: u32,
    pub only_empty_cells: bool,
    pub grid_revision: u64,
    pub heatmap_grid: CalendarGrid,
    pub heatmap_caches: HeatmapCaches,
    /// Cell effects drawn over the heatmap; frames run only while it holds entries.
    pub cell_fx: CellFx,
    /// The instant the heatmap samples `cell_fx` at: the latest frame or spawn.
    pub fx_now: Instant,
    /// The painted squares on their way to the draft badge.
    pub flights: Flights,
    /// Loading veil and status line of the latest refresh.
    pub refresh_veil: RefreshVeil,
    /// Count-up of the headline total while a refresh reveals; dropped once it lands.
    pub total_tween: Option<TotalTween>,
    /// Wall-clock time of the last successful fetch.
    pub last_synced_at: Option<chrono::NaiveTime>,
    /// Reveal instant of the latest reply. A fetch started before it cancels what was
    /// scheduled for that instant.
    pending_reveal: Option<Instant>,
    /// The year whose fetch should play the cascade once its data lands.
    pub cascade_pending_year: Option<YearOption>,
    pub heatmap_focus_active: bool,
    pub focused_date: Option<String>,
    pub autofill_modal: AutoFillModalState,
    pub autofill_preview_cache: Option<AutoFillPlan>,
    /// The preview the modal showed when it was closed, drawn while it leaves.
    pub autofill_leaving_preview: Option<AutoFillPlan>,
    pub year_label_cache: String,
    pub clear_draft_hold: HoldConfirmState,
    pub undo_hold: HoldConfirmState,
    pub action_hold: HoldConfirmState,
    pub active_drawer: Option<DrawerTab>,
    /// The tab the drawer shows while it slides closed, and the one it last opened on.
    pub last_drawer_tab: DrawerTab,
    pub toasts: ToastStack,
    pub explore: Explore,
    pub updates: Updates,
    /// Opens the license file. Tests put their own in its place.
    pub open_file: Arc<licenses::Open>,
    /// The last press that put other buttons under the pointer, and when.
    moved_buttons: Option<(update::Message, Instant)>,
    /// When the update card was last closed with its own button.
    card_put_away: Option<Instant>,
    /// The marks of finished steps, and the light from one to the next.
    pub handover: HandOver,
    /// New commits being ticked: step 4 is drawn from the preview they keep.
    pub commit_ticks: Option<CommitTicks>,
    /// The time between the frames of those two.
    mark_clock: FrameClock,
    /// Where the interactions that reach the moving glass happened.
    links: WaveLinks,
}

/// Strength of the wave each interaction starts (spec section 5).
const PRESS_WAVE: f32 = 0.15;
/// A step, drawer or modal change.
const CHANGE_WAVE: f32 = 0.35;
/// Painting by drag or wheel.
const STROKE_WAVE: f32 = 0.55;
/// One cell painted, or a push that went through.
const FULL_WAVE: f32 = 1.0;
/// Drag and wheel waves start at least this far apart: three a second, spread out.
const STROKE_GAP: Duration = Duration::from_millis(333);

/// Window positions the app remembers between an action and the wave it leads to.
#[derive(Debug, Default)]
struct WaveLinks {
    /// Where the person acted for the message being handled.
    acted_at: Option<Point>,
    /// The hold button being held.
    hold: Option<Point>,
    /// The push button, until the push answers.
    push: Option<Point>,
    /// When the last paint wave started.
    stroke: Option<Instant>,
}

/// True if `then` is sent from where the button that sent `first` was, now that `first` has
/// changed what stands there.
fn comes_up_under(then: &Message, first: &update::Message) -> bool {
    use update::Message as Press;
    match first {
        // "Hủy" and "Ẩn" come up where "Cập nhật" and "Thử lại" were.
        Press::Start => matches!(then, Message::Update(Press::Cancel | Press::Later)),
        Press::Cancel => matches!(then, Message::Update(Press::Start)),
        // A refused installer brings up "Thử lại" and "Để sau" there.
        Press::Install => matches!(then, Message::Update(Press::Start | Press::Later)),
        // The sidebar's entry goes, and the language switch comes down to its place.
        Press::Open => matches!(then, Message::SetLanguage(_)),
        _ => false,
    }
}

/// Whether a message is the person's own doing. Only these may take the place a widget noted,
/// and only these can start a wave through `App::link_wave`. The focus and absorb messages
/// come along with a press on something else, so they are not.
fn from_the_person(message: &Message) -> bool {
    if let Message::Update(message) = message {
        return message.is_from_the_person();
    }
    !matches!(
        message,
        Message::AnimationTick(_)
            | Message::Explore(explore::Message::Reply(..) | explore::Message::Map(_))
            | Message::AdaptersProbed { .. }
            | Message::WindowFocused
            | Message::WindowUnfocused
            | Message::WindowResized(_)
            | Message::WindowOpened(_)
            | Message::WindowRescaled(_)
            | Message::CloseRequested(_)
            | Message::SaveDays(_)
            | Message::MonitorMeasured(_)
            | Message::AccountStatusLoaded(_)
            | Message::AvatarDecoded(..)
            | Message::SyncCompleted(_)
            | Message::RepoConfigLoaded(_)
            | Message::FolderPicked(_)
            | Message::RepoConfigUpdated(_)
            | Message::RepoStatusUpdated(_)
            | Message::ReposLoaded(..)
            | Message::ScheduleSaved(_)
            | Message::PreviewCompleted(_)
            | Message::ExecuteCommitsCompleted(_)
            | Message::UndoCommitsCompleted(_)
            | Message::ReloadRepoStatusCompleted { .. }
            | Message::PushCompleted(_)
            | Message::LicensesShown(_)
            | Message::CancelAllHolds
            | Message::HeatmapFocusDate(_)
            | Message::HeatmapBlur
            | Message::AutoFillModalAbsorbClick
    )
}

/// Messages whose handler starts the wave itself, or rightly none: paint, erase and the start
/// of a hold (which has done nothing yet).
fn makes_its_own_wave(message: &Message) -> bool {
    matches!(
        message,
        Message::HeatmapPaint(..)
            | Message::HeatmapErase(_)
            | Message::HeatmapAdjustCell(..)
            | Message::UndoHoldStart
            | Message::ClearDraftHoldStart
            | Message::ActionHoldStart
    )
}

fn normalize_repo_path_str(p: &str) -> String {
    let trimmed = p.trim();
    let normalized_seps = if cfg!(windows) {
        trimmed.replace('/', "\\")
    } else {
        trimmed.to_string()
    };
    let trimmed_end = normalized_seps.trim_end_matches(['\\', '/']);
    if cfg!(windows) {
        trimmed_end.to_ascii_lowercase()
    } else {
        trimmed_end.to_string()
    }
}

fn step_label(step: StepId) -> &'static str {
    match step {
        StepId::Sync => t!("Đồng bộ GitHub", "Sync GitHub"),
        StepId::Repo => t!("Repo đích", "Target repo"),
        StepId::Paint => t!("Tô biểu đồ", "Paint graph"),
        StepId::Commits => t!("Tạo commit", "Create commits"),
        StepId::Push => t!("Push lên GitHub", "Push to GitHub"),
    }
}

fn same_repo_path(a: &str, b: &str) -> bool {
    normalize_repo_path_str(a) == normalize_repo_path_str(b)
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

fn window_event(
    event: iced::Event,
    _status: iced::event::Status,
    window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Window(iced::window::Event::Focused) => Some(Message::WindowFocused),
        iced::Event::Window(iced::window::Event::Unfocused) => Some(Message::WindowUnfocused),
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        iced::Event::Window(iced::window::Event::Opened { .. }) => {
            Some(Message::WindowOpened(window))
        }
        iced::Event::Window(iced::window::Event::Rescaled(scale)) => {
            Some(Message::WindowRescaled(scale))
        }
        _ => None,
    }
}

/// While new commits are ticked, any press, touch, wheel turn or key ends the ticks.
pub(crate) fn commit_ticks_event(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    matches!(
        event,
        iced::Event::Mouse(
            iced::mouse::Event::ButtonPressed(_) | iced::mouse::Event::WheelScrolled { .. }
        ) | iced::Event::Touch(iced::touch::Event::FingerPressed { .. })
            | iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { .. })
    )
    .then_some(Message::EndCommitTicks)
}

/// Panel padding around a vertical scrollable, whose gutter is part of the right padding.
fn scrolling_panel_body(content: Element<'_, Message>) -> container::Container<'_, Message> {
    scrolling_body(
        content,
        theme::space::PANEL_PAD,
        theme::space::PANEL_PAD,
        Some(DETAIL_SCROLL_ID),
    )
}

/// The center column's detail scrollable. It is one widget for every step, so its
/// offset is reset when the step changes.
const DETAIL_SCROLL_ID: &str = "detail-scroll";

impl App {
    /// A build that looks for no update, as the tests and the measurement runs do.
    #[cfg(any(test, feature = "explore-bench"))]
    pub fn boot(services: Arc<AppServices>) -> (Self, Task<Message>) {
        Self::boot_with(services, None)
    }

    pub fn boot_with(services: Arc<AppServices>, host: Option<Host>) -> (Self, Task<Message>) {
        let today = chrono::Local::now().date_naive();
        // Painted days an update handed over are there before the first grid is built.
        let note = update_host::read_note(services.storage.storage_dir(), today);
        let running = update_host::running_version();
        let updates = match host {
            Some(host) => Updates::new(host, running, &note),
            None => Updates::off().with_note(running, &note),
        };
        let only_empty_cells = note.draft.as_ref().is_none_or(|draft| draft.only_empty_cells);
        let (year_option, draft_counts) = note.draft.map_or_else(
            || (YearOption::Specific(today.year()), BTreeMap::new()),
            |draft| (draft.year, draft.counts),
        );
        let fetched_days = BTreeMap::new();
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

        let explicit_backend = std::env::var_os("ICED_BACKEND");
        let forced_software = Self::forces_software(explicit_backend.as_deref());
        let startup_task = Task::batch([
            Self::load_config_task(&services),
            Self::load_account_task(&services, false),
            Self::load_repos_task(&services, 0, false),
            Self::measure_monitor_task(),
            Self::probe_adapters_task(explicit_backend),
        ]);

        let mut app = Self {
            services,
            session: WorkflowSession::default(),
            anim: AnimState::for_boot(),
            today,
            window_scale: 1.0,
            waves: WaveField::new(),
            motion_background: false,
            software_gpu: false,
            strip_waits: false,
            opens_at_top: false,
            window_focused: true,
            window_minimized: false,
            window_size: DEFAULT_WINDOW_SIZE,
            year_option,
            auth_mode: AuthMode::Gh,
            sync_username_input: String::new(),
            pat_input: String::new(),
            sync_result: None,
            sync_error: None,
            sync_loading: false,
            year_refetch_pending: false,
            account_loading: true,
            identity_touched: false,
            user_interacted_sync: false,
            boot_fetch_dispatched: false,
            boot_splash_dismissed: false,
            boot_screen: BootScreen::default(),
            account_status: None,
            avatar_url_loaded: None,
            avatar_handle: None,
            repos: Vec::new(),
            repos_loading: true,
            repos_seq: 0,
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
            preview: None,
            preview_request_key: None,
            confirmed_large_batch: None,
            status_unconfirmed: false,
            reloading_status: false,
            reload_seq: 0,
            reload_target_repo: None,
            last_created_batch: None,
            just_pushed: false,
            last_push_summary: None,
            proceeded_at: None,
            folder_window_open: false,
            schedule_expanded: false,
            schedule_start_draft: None,
            schedule_end_draft: None,
            schedule_templates_text: None,
            schedule_templates_editor: text_editor::Content::with_text(&DEFAULT_TEMPLATES.join("\n")),
            fetched_days,
            draft_counts,
            executing_counts: BTreeMap::new(),
            restored_counts: BTreeMap::new(),
            watched_revision: 1,
            pending_push: PendingPush::default(),
            pending_dates: BTreeSet::new(),
            brush_count: 4,
            only_empty_cells,
            grid_revision: 1,
            heatmap_grid,
            heatmap_caches: HeatmapCaches::new(),
            cell_fx: CellFx::new(0x9E37_79B9),
            flights: Flights::default(),
            fx_now: Instant::now(),
            refresh_veil: RefreshVeil::default(),
            total_tween: None,
            last_synced_at: None,
            pending_reveal: None,
            cascade_pending_year: None,
            heatmap_focus_active: false,
            focused_date,
            autofill_modal: AutoFillModalState::default(),
            autofill_preview_cache: None,
            autofill_leaving_preview: None,
            year_label_cache: year_option.label(),
            clear_draft_hold: HoldConfirmState::new(CLEAR_DRAFT_HOLD_DURATION),
            undo_hold: HoldConfirmState::new(UNDO_HOLD_DURATION),
            action_hold: HoldConfirmState::new(ACTION_HOLD_DURATION),
            active_drawer: None,
            last_drawer_tab: DrawerTab::Repo,
            toasts: ToastStack::default(),
            explore: Explore::new(),
            updates,
            open_file: licenses::system_opener(),
            moved_buttons: None,
            card_put_away: None,
            handover: HandOver::default(),
            commit_ticks: None,
            mark_clock: FrameClock::default(),
            links: WaveLinks::default(),
        };
        // The probe is for the adapters wgpu would use: a forced software backend says itself.
        if forced_software {
            app.use_software_renderer();
        }
        (app, startup_task)
    }

    /// Looks for a real GPU off the UI thread: enumerating the adapters takes about 150 ms, and
    /// the window does not wait for it. An explicit `ICED_BACKEND` is the user's choice, so
    /// then nothing is probed.
    fn probe_adapters_task(explicit_backend: Option<std::ffi::OsString>) -> Task<Message> {
        if explicit_backend.is_some() {
            return Task::none();
        }
        Task::perform(
            async {
                // A probe that panicked says nothing: go on as with a real GPU.
                tokio::task::spawn_blocking(crate::views::glass_gpu::machine_has_only_software_adapters)
                    .await
                    .unwrap_or(false)
            },
            |software_only| Message::AdaptersProbed { software_only },
        )
    }

    /// Whether `ICED_BACKEND` names the software renderer first: iced then takes it.
    fn forces_software(explicit_backend: Option<&std::ffi::OsStr>) -> bool {
        explicit_backend
            .and_then(std::ffi::OsStr::to_str)
            .and_then(|list| list.split(',').find(|name| !name.is_empty()))
            .is_some_and(|name| matches!(name, "tiny-skia" | "tiny_skia"))
    }

    /// The CPU draws: the glass stands still and nothing leaves at a step change.
    fn use_software_renderer(&mut self) {
        self.software_gpu = true;
        self.anim.software_gpu = true;
        self.anim.land();
        self.commit_ticks = None;
        self.waves.clear();
    }

    fn measure_monitor_task() -> Task<Message> {
        iced::window::latest()
            .and_then(iced::window::monitor_size)
            .map(Message::MonitorMeasured)
    }

    fn fit_window_task(monitor: Option<Size>) -> Task<Message> {
        let Some(monitor) = monitor else {
            return Task::none();
        };
        let plan = window_plan(Some(monitor));
        if plan == window_plan(None) {
            return Task::none();
        }
        let position = window_position(monitor, plan.size);
        iced::window::latest().and_then(move |id| {
            // Lower the minimum first, or the OS refuses to shrink below the old one.
            iced::window::set_min_size(id, Some(plan.min_size))
                .chain(iced::window::resize(id, plan.size))
                // The OS placed the window for its old size, possibly past the taskbar.
                .chain(iced::window::move_to(id, position))
        })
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

    fn load_repos_task(
        services: &Arc<AppServices>,
        seq: u64,
        force_refresh: bool,
    ) -> Task<Message> {
        let services = Arc::clone(services);
        Task::perform(
            async move { github_repos_service(&services, None, force_refresh).await },
            move |result| Message::ReposLoaded(seq, result),
        )
    }

    /// Starts a repo list request that supersedes any still in flight.
    fn start_load_repos(&mut self) -> Task<Message> {
        self.repos_seq = self.repos_seq.wrapping_add(1);
        self.repos_loading = true;
        self.repos_error = None;
        Self::load_repos_task(&self.services, self.repos_seq, true)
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

    /// The `gh` login that overrides the typed username while the `gh` source is active.
    fn gh_login(&self) -> Option<&str> {
        if self.auth_mode != AuthMode::Gh {
            return None;
        }
        authenticated_login(self.account_status.as_ref())
    }

    /// Username whose contributions drive the lock, the grid and every fetch.
    fn effective_username(&self) -> &str {
        self.gh_login().unwrap_or(&self.sync_username_input)
    }

    /// Starts a contributions fetch for the selected year and auth mode.
    fn start_fetch(
        &mut self,
        username: String,
        token: Option<String>,
        persist_username: bool,
    ) -> Task<Message> {
        self.begin_refresh();
        // A retry under the boot screen is still the first fetch.
        if !self.boot_screen_up() {
            self.handover.arm(StepId::Sync);
        }
        self.sync_loading = true;
        self.sync_error = None;
        self.session.activity_start(ActivityKind::Sync);
        Self::fetch_contributions_task(
            &self.services,
            username,
            self.year_option,
            self.auth_mode,
            token,
            persist_username,
        )
    }

    /// The fetch made by itself once the account is known.
    pub(crate) fn boot_fetch(&self, account: &GitHubAccountStatus) -> Option<BootFetchParams> {
        let mut params =
            boot_fetch_request(Some(account), self.user_interacted_sync, self.today.year())?;
        // Painted days an update handed over may be of another year, which is the one on screen.
        params.target_year = self.year_option;
        Some(params)
    }

    /// Nothing covers the app, so a fetch may show its refresh motion.
    fn refresh_visible(&self) -> bool {
        !self.boot_screen_up()
    }

    /// Starts the loading veil for a fetch. One under the boot screen, a retry included, is
    /// covered by it, and starts its veil only if the screen is left before the reply.
    fn begin_refresh(&mut self) {
        if !self.refresh_visible() {
            return;
        }
        let now = self.fx_spawn_now();
        if self.pending_reveal.take().is_some_and(|reveal| now < reveal) {
            self.total_tween = None;
            self.cell_fx.cancel_refresh();
        }
        self.refresh_veil.start(now);
    }

    /// Schedules what a successful reply changed to appear at the veil's reveal instant.
    /// `before`, `old_total` and `visible` describe the screen when the reply arrived.
    fn reveal_refresh(
        &mut self,
        now: Instant,
        before: &CalendarGrid,
        old_total: Option<u64>,
        cascade: bool,
        visible: bool,
    ) {
        let reveal = self.refresh_veil.finish(now, RefreshOutcome::Success);
        self.pending_reveal = Some(reveal);
        self.last_synced_at = Some(chrono::Local::now().time());
        self.total_tween = None;
        if !visible || self.anim.reduced_motion {
            return;
        }
        // A year change has its cascade; `level_changes` rejects any other change of range.
        if !cascade {
            if let Some(changes) = level_changes(before, &self.heatmap_grid) {
                self.cell_fx.spawn_refresh(reveal, changes);
            }
        }
        if let (Some(from), Some(to)) = (old_total, self.displayed_total(now)) {
            if from != to {
                self.total_tween = Some(TotalTween::new(from, to, reveal));
            }
        }
    }

    /// The headline total as shown at `now`: mid count-up while a refresh reveals.
    fn displayed_total(&self, now: Instant) -> Option<u64> {
        let total = u64::from(self.matched_sync()?.total_contributions);
        let running = self.total_tween.filter(|tween| !tween.is_done(now));
        Some(running.map_or(total, |tween| tween.value(now)))
    }

    /// Fetches the newly selected year without user input. PAT mode cannot: the token
    /// is dropped after every fetch.
    fn refetch_selected_year(&mut self) -> Task<Message> {
        let username = self.effective_username().trim().to_string();
        if self.auth_mode == AuthMode::Pat || username.is_empty() {
            return Task::none();
        }
        self.start_fetch(username, None, false)
    }

    /// Moves "today" forward, e.g. when the app was left open past midnight.
    fn apply_today(&mut self, today: NaiveDate) {
        if today != self.today {
            self.today = today;
            self.invalidate_preview();
            self.rebuild_heatmap_grid();
        }
    }

    fn matched_sync(&self) -> Option<&ContributionsResponse> {
        self.current_lock().matched_sync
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

    fn saved_schedule_defaults(&self) -> (u8, u8, Vec<String>) {
        if let Some(cfg) = &self.saved_config {
            (
                cfg.start_hour,
                cfg.end_hour,
                cfg.message_templates.clone(),
            )
        } else {
            (
                9,
                22,
                DEFAULT_TEMPLATES.iter().map(|s| (*s).to_string()).collect(),
            )
        }
    }

    fn current_schedule_start(&self) -> String {
        let (start_hour, _, _) = self.saved_schedule_defaults();
        let saved = start_hour.to_string();
        form_value(self.schedule_start_draft.as_deref(), &saved).to_string()
    }

    fn current_schedule_end(&self) -> String {
        let (_, end_hour, _) = self.saved_schedule_defaults();
        let saved = end_hour.to_string();
        form_value(self.schedule_end_draft.as_deref(), &saved).to_string()
    }

    fn current_schedule_templates(&self) -> String {
        self.schedule_templates_text
            .clone()
            .unwrap_or_else(|| self.schedule_templates_editor.text())
    }

    /// Selects `step`, handing the stage over when it changes.
    fn show_step(&mut self, step: StepId) {
        let prev_step = self.session.selected_step_id;
        self.session.select_step(step);
        self.hand_over_stage(prev_step, self.session.direction);
    }

    /// Hands the columns over from step `from` to the selected one.
    fn hand_over_stage(&mut self, from: StepId, direction: Direction) {
        if from == self.session.selected_step_id {
            return;
        }
        // Over content with no strip above it, one that comes up now is the new step's. A change
        // still leaving has the same content on screen, so it keeps its answer.
        if !self.anim.is_stage_leaving() {
            self.strip_waits = self.stage_activity().is_none();
        }
        // The new blocks come partly from the height of the click that asked for them.
        let from_y = self.links.acted_at.map(|at| at.y);
        self.anim.start_stage_transition(from, direction, from_y);
        // Under Explore nothing of the old step is on screen.
        if self.anim.explore_stage() >= STEPS_GONE {
            self.anim.skip_stage_leave();
        }
        if self.window_minimized {
            self.anim.finish_stage_transition();
        }
    }

    /// The step whose controls and lists are on screen: the old one while it leaves, and step 4
    /// while its new commits are ticked.
    pub(crate) fn shown_step(&self) -> StepId {
        match &self.commit_ticks {
            Some(ticks) if !ticks.is_over() => StepId::Commits,
            _ => self.anim.shown_step(self.session.selected_step_id),
        }
    }

    /// The ticks whose preview step 4 is drawn from, while it is on screen.
    fn held_step_4(&self) -> Option<&CommitTicks> {
        self.commit_ticks.as_ref().filter(|_| self.shown_step() == StepId::Commits)
    }

    /// The poses of the step's blocks. Step 4 held for its ticks takes no input.
    fn stagger(&self) -> Stagger {
        let stagger = Stagger::from_anim(&self.anim);
        if self.held_step_4().is_some() {
            stagger.inert()
        } else {
            stagger
        }
    }

    /// Ends the ticks: step 4 hands over to the selected step, as at any step change.
    fn end_commit_ticks(&mut self) {
        if self.commit_ticks.as_ref().is_none_or(CommitTicks::is_over) {
            return;
        }
        // While the ticks still hold step 4, so that its activity strip leaves with it.
        self.hand_over_stage(StepId::Commits, Direction::Forward);
        if let Some(ticks) = &mut self.commit_ticks {
            ticks.finish();
        }
    }

    /// The sidebar's marks, with every unfinished step as its number: a dot or a warning over it
    /// does not say that.
    fn hand_over_marks(&self) -> [StepGlyph; 5] {
        let workflow = self.compute_workflow();
        self.step_rows_of(&workflow).map(|row| {
            if workflow.steps[row.id.index()].state == StepState::Done {
                row.glyph
            } else {
                StepGlyph::Number(row.id.as_u8())
            }
        })
    }

    /// A reply that says the repository is refused finished nothing of step 2, as a failed one.
    fn disarm_if_refused(&mut self) {
        if self.repo_status.as_ref().is_some_and(|s| s.unsafe_config_key.is_some()) {
            self.handover.disarm(StepId::Repo);
        }
    }

    /// Lets the finished steps hand over, as far as this window shows motion.
    fn watch_marks(&mut self) {
        // With nothing painted, only commits can finish step 3, and no painting made those.
        if self.heatmap_grid.total_planned == 0 {
            self.handover.disarm(StepId::Paint);
        }
        self.handover.observe(self.hand_over_marks());
        if self.anim.reduced_motion || self.window_minimized {
            self.handover.snap();
        } else if self.software_gpu {
            self.handover.drop_light();
        }
    }

    /// A heatmap stroke brings up the Paint step, so the brush is on screen.
    fn show_paint_step(&mut self) {
        if self.session.selected_step_id != StepId::Paint {
            self.show_step(StepId::Paint);
        }
    }

    fn invalidate_preview(&mut self) {
        self.preview = None;
        self.confirmed_large_batch = None;
    }

    /// Shade preset counts, the brush's current level and the max-exceeded warning,
    /// all derived from the grid that is on screen.
    fn toolbar_levels(&self) -> ([u32; 4], u8, Option<u32>) {
        let scale = LevelScale::from_grid(&self.heatmap_grid);
        (
            scale.preset_counts(),
            scale.level_for(self.brush_count),
            scale
                .exceeds_max(self.brush_count)
                .then_some(scale.max_total),
        )
    }

    /// Years offered by the hero's year control, newest first. A selected year that
    /// has scrolled out of the list (app left open over New Year) is appended so the
    /// selection stays visible.
    fn year_entries(&self) -> Vec<YearEntry> {
        let busy = self.session.is_repo_busy();
        let mut options: Vec<YearOption> = get_year_options(self.today.year())
            .into_iter()
            .map(|(option, _)| option)
            .collect();
        if !options.contains(&self.year_option) {
            options.push(self.year_option);
        }
        options
            .into_iter()
            .map(|option| YearEntry {
                option,
                active: option == self.year_option,
                enabled: !busy,
            })
            .collect()
    }

    /// True when no draft cell falls inside the year being viewed.
    fn year_draft_is_empty(&self) -> bool {
        let (start, end) = get_range_for_year(self.year_option, self.today);
        !self
            .draft_counts
            .keys()
            .any(|date| date.as_str() >= start.as_str() && date.as_str() <= end.as_str())
    }

    /// "Only empty cells" lock derived from the live username, year and fetched data.
    fn current_lock(&self) -> ContributionLock<'_> {
        let year_api = self.year_option.as_api_string();
        contribution_lock_from(
            self.sync_result.as_ref(),
            self.effective_username(),
            &year_api,
            self.only_empty_cells,
        )
    }

    /// Days a draft may not touch: fetched contributions under "Chỉ tô ô trống", plus
    /// days whose commits are created but not yet shown by GitHub.
    fn effective_locked_dates(&self) -> BTreeSet<String> {
        let mut locked = self.current_lock().locked_dates;
        if self.only_empty_cells && !self.pending_push.is_empty() {
            locked.extend(self.pending_push.shaded_dates());
        }
        locked
    }

    /// Moves every pending day to "pushed, awaiting GitHub" and redraws the grid.
    /// Returns the moved dates in ascending order.
    fn on_push_success_pending(&mut self) -> Vec<String> {
        let raw = self
            .current_lock()
            .matched_sync
            .map(|s| s.days.clone())
            .unwrap_or_default();
        let moved = self.pending_push.mark_pushed(&raw);
        self.rebuild_heatmap_grid();
        moved
    }

    /// Commit count of the last batch created for the bound repo.
    fn created_batch_count(&self) -> Option<u32> {
        self.last_created_batch
            .as_ref()
            .filter(|b| b.repo_path == self.bound_repo_path())
            .map(|b| b.commit_count)
    }

    fn preview_matches_inputs(&self) -> bool {
        self.preview_request_key.as_deref() == Some(self.current_preview_input_key().as_str())
    }

    fn current_preview_input_key(&self) -> String {
        let lock = self.current_lock();
        let entries = visible_plan_from(
            &self.draft_counts,
            &self.effective_locked_dates(),
            self.year_option,
            self.today,
        );
        let (start_hour, end_hour, templates) = self.saved_schedule_defaults();
        preview_input_key(
            &entries,
            start_hour,
            end_hour,
            &templates,
            self.bound_repo_path(),
            lock.lock_unverified,
        )
    }

    fn is_large_batch_confirmed_now(&self) -> bool {
        let current_key = self.current_preview_input_key();
        is_large_batch_confirmed(
            self.confirmed_large_batch.as_ref().map(|(_, t)| *t),
            self.confirmed_large_batch.as_ref().map(|(k, _)| k.as_str()),
            self.preview.as_ref(),
            &current_key,
        )
    }

    fn reload_repo_status_task(
        services: &Arc<AppServices>,
        seq: u64,
        repo_path: String,
    ) -> Task<Message> {
        let services = Arc::clone(services);
        let target = (!repo_path.trim().is_empty()).then_some(repo_path.clone());
        Task::perform(
            async move { repo_status_service(&services, target).await },
            move |result| Message::ReloadRepoStatusCompleted {
                seq,
                target_repo: repo_path,
                result,
            },
        )
    }

    fn start_reload_repo_status(&mut self) -> Task<Message> {
        let target_repo = self.bound_repo_path().to_string();
        self.reload_seq = self.reload_seq.wrapping_add(1);
        let seq = self.reload_seq;
        self.reloading_status = true;
        self.reload_target_repo = Some(target_repo.clone());
        Self::reload_repo_status_task(&self.services, seq, target_repo)
    }

    fn cancel_pending_repo_reload(&mut self) {
        self.reload_seq = self.reload_seq.wrapping_add(1);
        self.reloading_status = false;
        self.reload_target_repo = None;
    }

    fn recover_failed_mutation(&mut self, err: String) -> Task<Message> {
        self.invalidate_preview();
        self.status_unconfirmed = true;
        self.toasts.push(ToastKind::Error, err, Instant::now());
        self.start_reload_repo_status()
    }

    fn repo_ready(&self) -> bool {
        self.repo_status.as_ref().is_some_and(is_repo_ready)
    }

    /// Repo status dot: Blocked on a hard Git problem, Ready when the repo can be used
    /// (has a remote and no email mismatch), Attention otherwise.
    fn repo_chip_tone(&self) -> RepoChipTone {
        let Some(status) = self.repo_status.as_ref() else {
            return RepoChipTone::Attention;
        };
        if status.unsafe_config_key.is_some()
            || status.is_detached_head
            || !status.is_working_tree_clean
        {
            return RepoChipTone::Blocked;
        }
        if self.repo_ready() && status.remote_url.is_some() && !self.email_mismatch() {
            RepoChipTone::Ready
        } else {
            RepoChipTone::Attention
        }
    }

    fn email_mismatch(&self) -> bool {
        match (
            self.repo_status.as_ref().filter(|s| s.is_git_repo),
            self.account_status.as_ref().filter(|a| a.authenticated),
        ) {
            (Some(status), Some(acc)) => {
                evaluate_email_match(&status.author_email, acc).status == EmailMatchStatus::Mismatch
            }
            _ => false,
        }
    }

    fn compute_workflow(&self) -> ComputedWorkflow {
        let matched = self.matched_sync();
        let matched_sync_username = matched.map(|s| s.username.as_str());
        let matched_sync_total_contributions = matched.map_or(0, |s| s.total_contributions);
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

        let preview_total_commits = self.preview.as_ref().map(|p| p.total_commits);
        let last_created_batch_count = self.created_batch_count();

        compute_workflow_state(&WorkflowInput {
            matched_sync_username,
            matched_sync_total_contributions,
            repo_status: self.repo_status.as_ref(),
            repo_ready: self.repo_ready(),
            is_repo_healthy,
            account_authenticated,
            planned_commit_total: self.heatmap_grid.total_planned,
            preview_total_commits,
            last_created_batch_count,
        })
    }

    fn maybe_settle_startup(&mut self) {
        if self.config_loaded && !self.account_loading && !self.sync_loading {
            let wf = self.compute_workflow();
            self.session.settle_startup(wf.computed_next_step_id);
        }
        // A failed config load still ends startup, so its error banner is not hidden.
        if !self.boot_splash_dismissed
            && !self.config_loading
            && !self.account_loading
            && !self.sync_loading
        {
            self.boot_splash_dismissed = true;
        }
        // A failure keeps the boot screen up, to be retried or left by hand.
        if self.boot_splash_dismissed
            && self.boot_screen_up()
            && !self.boot_waiting()
            && self.boot_failure().is_none()
        {
            self.leave_boot_screen();
        }
    }

    /// The boot screen is up: it covers the app and takes every click and key.
    fn boot_screen_up(&self) -> bool {
        self.anim.boot_splash_target > 0.0
    }

    /// The boot screen is up with something still loading, a retry included.
    fn boot_waiting(&self) -> bool {
        self.boot_screen_up()
            && (self.config_loading || self.account_loading || self.sync_loading)
    }

    /// Enter on the boot screen means "Thử lại".
    pub fn boot_takes_enter(&self) -> bool {
        self.boot_screen_up() && self.boot_screen.status.failed()
    }

    /// What keeps the app from starting as it should: the account, or the boot fetch.
    fn boot_failure(&self) -> Option<BootStatus> {
        self.account_status
            .as_ref()
            .and_then(BootStatus::of_account)
            .or_else(|| {
                (self.boot_fetch_dispatched
                    && self.sync_error.as_deref().is_some_and(boot::is_connection_failure))
                    .then(|| BootStatus::FetchFailed(self.year_option.label()))
            })
    }

    /// What the boot screen's status line should say now.
    fn boot_status(&self) -> BootStatus {
        if self.account_loading {
            BootStatus::Connecting
        } else if self.sync_loading {
            BootStatus::Loading(self.year_option.label())
        } else if self.config_loading {
            BootStatus::Config
        } else {
            // With nothing wrong the screen is leaving: its last line fades with it.
            self.boot_failure()
                .unwrap_or_else(|| self.boot_screen.status.clone())
        }
    }

    /// Fades the app in over the boot screen, or shows it at once when the screen never did.
    fn leave_boot_screen(&mut self) {
        if self.boot_screen.is_shown() {
            self.anim.dismiss_boot_splash();
            let middle = Point::new(self.window_size.width / 2.0, self.window_size.height / 2.0);
            self.spawn_wave(middle, boot::ARRIVAL_STRENGTH);
        } else {
            self.anim.skip_boot_splash();
        }
        if let Some(error) = self.boot_screen.held_toast.take() {
            self.toasts.push(ToastKind::Error, error, Instant::now());
        }
        // A year-switch cascade that landed in the same update already reveals the grid.
        if self.sync_result.is_some() && !self.cell_fx.live_kinds().contains(&FxKind::Cascade) {
            let now = self.fx_spawn_now();
            self.cell_fx.spawn_sweep(now, self.heatmap_grid.weeks.len());
        }
    }

    /// True while the boot splash still waits on config, the gh account or the boot fetch.
    pub fn is_boot_pending(&self) -> bool {
        !self.boot_splash_dismissed
            && (self.config_loading
                || self.account_loading
                || (self.boot_fetch_dispatched && self.sync_loading))
    }

    /// The activity shown in the stage card's status strip; a sync dims the heatmap instead.
    fn stage_activity(&self) -> Option<ActivityKind> {
        if self.held_step_4().is_some() {
            return Some(ActivityKind::Execute);
        }
        self.session
            .running_activity()
            .filter(|&kind| kind != ActivityKind::Sync)
    }

    /// Starts a preview of the visible draft, unless the repo is busy, the lock is
    /// unverified (warns instead) or the draft is empty.
    fn start_preview_task(&mut self) -> Task<Message> {
        if self.session.is_repo_busy() {
            return Task::none();
        }
        let lock = self.current_lock();
        if lock.lock_unverified {
            self.toasts.push(
                ToastKind::Warning,
                t!(
                    "Đang bật 'Chỉ tô ô trống' — hãy Fetch ở Bước 1 trước khi xem trước.",
                    "'Empty days only' is on: Fetch in Step 1 before previewing."
                ),
                Instant::now(),
            );
            return Task::none();
        }
        let entries = visible_plan_from(
            &self.draft_counts,
            &self.effective_locked_dates(),
            self.year_option,
            self.today,
        );
        if entries.is_empty() {
            return Task::none();
        }
        let (start_hour, end_hour, templates) = self.saved_schedule_defaults();
        self.preview_request_key = Some(self.current_preview_input_key());
        self.session.activity_start(ActivityKind::Preview);
        let services = Arc::clone(&self.services);
        Task::perform(
            async move {
                commits_preview_service(
                    &services,
                    entries,
                    Some(i32::from(start_hour)),
                    Some(i32::from(end_hour)),
                    Some(templates),
                )
                .await
            },
            Message::PreviewCompleted,
        )
    }

    /// The brush as the Paint step's inspector shows it.
    fn brush_props(&self) -> BrushProps<Message> {
        let (level_counts, brush_level, exceeds_max) = self.toolbar_levels();
        let busy = self.session.is_repo_busy();
        BrushProps {
            brush_count: self.brush_count,
            level_counts,
            brush_level,
            exceeds_max,
            only_empty_cells: self.only_empty_cells,
            busy,
            autofill_enabled: !(busy || self.current_lock().lock_unverified),
            on_select_brush: Message::SetBrushCount,
            on_step_brush: Message::StepBrushCount,
            on_set_brush: Message::SetBrushCount,
            on_toggle_only_empty: Message::ToggleOnlyEmptyCells,
            on_open_autofill: Message::OpenAutoFillModal,
        }
    }

    /// Step 3 summary figures, taken from the draft cells that would really be committed.
    fn step_paint_props(&self) -> StepPaintProps<Message> {
        let lock = self.current_lock();
        let planned_entries = self.planned_entries();
        let counts = planned_entries
            .iter()
            .map(|e| u32::try_from(e.count.max(0)).unwrap_or(u32::MAX));
        StepPaintProps {
            brush: self.brush_props(),
            planned_commit_total: counts.clone().fold(0u32, u32::saturating_add),
            planned_day_count: planned_entries.len(),
            max_cell_count: counts.max().unwrap_or(0),
            lock_unverified: lock.lock_unverified,
            earlier_run_commits: self.earlier_run_commits(),
            stagger: Stagger::from_anim(&self.anim),
        }
    }

    /// The commits that wait for a push and that "Empty days only" knows nothing of: none of
    /// this run is pending.
    fn earlier_run_commits(&self) -> u32 {
        self.repo_status
            .as_ref()
            .filter(|_| self.only_empty_cells && self.pending_push.is_empty())
            .map_or(0, |status| status.ahead_count)
    }

    /// The painted days, year and switch as the note is to hold them.
    fn painted(&self) -> Option<SavedDraft> {
        update::as_saved(self.year_option, &self.draft_counts, self.only_empty_cells)
    }

    fn note_file(&self) -> String {
        note_path(self.services.storage.storage_dir()).display().to_string()
    }

    /// Days of a note this run could not read at its start are painted too, before anything is
    /// written over it; days painted since win. `Err` as `save_days`.
    fn paint_unseen_days(&mut self, now: Instant) -> Result<(), bool> {
        // With nothing painted nothing is written.
        if self.draft_counts.is_empty() {
            return Ok(());
        }
        let storage_dir = self.services.storage.storage_dir();
        let Some(unseen) = self.updates.read_unseen(storage_dir, self.today, now)? else {
            return Ok(());
        };
        for (date, count) in unseen.counts {
            self.draft_counts.entry(date).or_insert(count);
        }
        self.invalidate_preview();
        self.rebuild_heatmap_grid();
        Ok(())
    }

    /// Writes what is painted into the note, if that holds something else. `Err` when it could
    /// not, with `true` if that has not been said yet.
    fn save_days(&mut self, now: Instant) -> Result<(), bool> {
        // Nothing is written while commits are made: the days of the batch are out of the file.
        if self.session.running_activity() == Some(ActivityKind::Execute) {
            return Ok(());
        }
        self.paint_unseen_days(now)?;
        let painted = self.painted();
        self.updates.save(self.services.storage.storage_dir(), painted, now)
    }

    /// As `save_days`, and says so once when it does not work.
    fn save_days_or_say(&mut self, now: Instant) {
        if self.save_days(now) == Err(true) {
            let file = self.note_file();
            self.toasts.push(
                ToastKind::Error,
                tf!(
                    "Chưa lưu được ngày đã tô vào {file}. Ngày vẫn còn trên màn hình, app sẽ \
                     thử lại.",
                    "Could not save the painted days to {file}. They are still on screen, and \
                     the app will try again."
                ),
                Instant::now(),
            );
        }
    }

    /// The days that are about to become commits leave the note. `false` when they may still be
    /// in it.
    fn take_batch_out_of_note(&mut self, now: Instant) -> bool {
        if self.paint_unseen_days(now).is_err() {
            return false;
        }
        let painted = self.painted();
        let storage_dir = self.services.storage.storage_dir();
        self.updates.before_commits(storage_dir, painted, &self.executing_counts, now)
    }

    /// Days of an undone batch, to be made again: painted as before, except where something else
    /// has been painted since. A day that still holds what an earlier undo put there gets this
    /// batch on top.
    fn paint_again(&mut self, days: BTreeMap<String, u32>) {
        for (date, count) in days {
            let count = match self.draft_counts.get(&date) {
                None => count,
                Some(now) if self.restored_counts.get(&date) == Some(now) => {
                    (now + count).min(MAX_PLANNED_COUNT)
                }
                Some(_) => continue,
            };
            self.draft_counts.insert(date.clone(), count);
            self.restored_counts.insert(date, count);
        }
    }

    fn apply_config_and_status(&mut self, resp: ConfigAndStatusResponse, clear_drafts: bool) {
        let was_unconfigured = self.saved_config.is_none();
        let prev_repo_path = self.bound_repo_path().to_string();
        let schedule_changed = self.saved_config.as_ref().is_some_and(|prev| {
            prev.repo_path != resp.config.repo_path
                || prev.start_hour != resp.config.start_hour
                || prev.end_hour != resp.config.end_hour
                || prev.message_templates != resp.config.message_templates
        });

        self.config_loaded = true;
        self.config_loading = false;
        self.config_error = None;
        self.anim
            .set_repo_counters(resp.status.total_commit_count, resp.status.ahead_count);
        let saved_username = resp.config.github_username.clone();
        let next_repo_path = resp.config.repo_path.clone();
        let templates_joined = resp.config.message_templates.join("\n");
        self.saved_config = Some(resp.config);
        self.repo_status = Some(resp.status);

        if was_unconfigured || prev_repo_path != next_repo_path || schedule_changed {
            self.invalidate_preview();
        }
        if !same_repo_path(&prev_repo_path, &next_repo_path) {
            self.status_unconfirmed = false;
            self.cancel_pending_repo_reload();
            // Commits waiting in the old repo are not this repo's.
            self.pending_push.clear();
            self.rebuild_heatmap_grid();
        }
        self.last_created_batch = keep_for_repo(
            self.last_created_batch.take(),
            |b| b.repo_path.as_str(),
            &next_repo_path,
        );
        if self
            .last_push_summary
            .as_ref()
            .is_some_and(|s| s.status.repo_path != next_repo_path)
        {
            self.just_pushed = false;
            self.last_push_summary = None;
        }

        if clear_drafts {
            self.repo_path_draft = None;
            self.author_name_draft = None;
            self.author_email_draft = None;
            self.remote_url_draft = None;
            self.editing_origin = false;
            self.schedule_start_draft = None;
            self.schedule_end_draft = None;
            self.schedule_templates_text = None;
            self.schedule_templates_editor = text_editor::Content::with_text(&templates_joined);
        } else if self.schedule_templates_text.is_none() {
            self.schedule_templates_editor = text_editor::Content::with_text(&templates_joined);
        }

        if was_unconfigured {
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
        }
        self.maybe_settle_startup();
    }

    fn rebuild_heatmap_grid(&mut self) {
        let lock = self.current_lock();
        let raw_days = lock
            .matched_sync
            .map(|s| s.days.clone())
            .unwrap_or_default();
        // Created-but-unpushed commits count as existing contributions.
        let (mut merged, changed) = self.pending_push.merge_into(&raw_days);
        // The grid shows only what would really be committed: locked and out-of-range
        // draft cells stay in `draft_counts` but are neither drawn nor counted.
        let visible_draft: BTreeMap<String, u32> = visible_plan_from(
            &self.draft_counts,
            &self.effective_locked_dates(),
            self.year_option,
            self.today,
        )
        .into_iter()
        .map(|entry| (entry.date, u32::try_from(entry.count).unwrap_or(u32::MAX)))
        .collect();
        let build = |days: &BTreeMap<String, DayContribution>| {
            build_calendar_grid(
                self.year_option,
                self.today,
                days,
                &visible_draft,
                self.only_empty_cells,
            )
        };
        let mut grid = build(&merged);
        if !changed.is_empty() {
            // Days raised by pending commits have no GitHub level; derive it from the
            // grid's own scale, then build again with those levels.
            let scale = LevelScale::from_grid(&grid);
            for date in &changed {
                if let Some(day) = merged.get_mut(date) {
                    day.level = scale.level_for(day.count);
                }
            }
            grid = build(&merged);
        }
        self.heatmap_grid = grid;
        self.fetched_days = merged;
        self.pending_dates = self.pending_push.pending_dates();
        self.grid_revision = self.grid_revision.saturating_add(1);
        self.year_label_cache = self.year_option.label();
        self.refresh_autofill_preview();
    }

    fn refresh_autofill_preview(&mut self) {
        if !self.autofill_modal.open && self.autofill_preview_cache.is_some() {
            self.autofill_leaving_preview = self.autofill_preview_cache.take();
        }
        self.autofill_preview_cache = if self.autofill_modal.open {
            compute_autofill_preview_and_draft(
                &self.autofill_modal,
                &self.fetched_days,
                &self.draft_counts,
                &self.effective_locked_dates(),
                Some(&self.heatmap_grid.range_start),
                Some(&self.heatmap_grid.range_end),
                self.today,
                self.autofill_modal.preview_seed,
            )
            .ok()
        } else {
            None
        };
    }

    /// The grid position of `date` and the level it is drawn at, if it is on screen.
    fn visible_cell(&self, date: &str) -> Option<(CellKey, u8)> {
        let (week, day) = find_cell_coords(&self.heatmap_grid, date)?;
        Some(((week, day), self.heatmap_grid.weeks[week][day].display_level))
    }

    fn cell_level(&self, (week, day): CellKey) -> u8 {
        self.heatmap_grid.weeks[week][day].display_level
    }

    /// The spawn instant for a new cell effect; the heatmap samples effects at it.
    fn fx_spawn_now(&mut self) -> Instant {
        let now = Instant::now();
        self.fx_now = now;
        now
    }

    fn spawn_cascade_now(&mut self) {
        let now = self.fx_spawn_now();
        self.cell_fx.spawn_cascade(now, self.heatmap_grid.weeks.len());
    }

    /// Redraws the grid after the effective username may have moved, dropping a preview
    /// built from inputs that no longer hold.
    fn refresh_after_identity_change(&mut self, key_before: &str) {
        self.rebuild_heatmap_grid();
        if self.current_preview_input_key() != key_before {
            self.invalidate_preview();
        }
    }

    fn is_any_holding(&self) -> bool {
        self.clear_draft_hold.is_holding()
            || self.undo_hold.is_holding()
            || self.action_hold.is_holding()
    }

    fn cancel_all_holds(&mut self) {
        self.clear_draft_hold.cancel();
        self.undo_hold.cancel();
        self.action_hold.cancel();
    }

    /// Shows `tab` in the open drawer; the content glides toward Guide or back toward Repo.
    fn switch_drawer_tab(&mut self, tab: DrawerTab) {
        self.active_drawer = Some(tab);
        self.last_drawer_tab = tab;
        let direction = if tab == DrawerTab::Guide {
            Direction::Forward
        } else {
            Direction::Backward
        };
        self.anim.start_drawer_tab_switch(direction);
    }

    /// Slides the drawer closed; it keeps showing `last_drawer_tab` until it is gone.
    fn close_drawer(&mut self) {
        self.active_drawer = None;
        self.anim.set_drawer_open(false);
    }

    pub fn needs_animation_frames(&self) -> bool {
        self.anim.is_active()
            || self.commit_ticks.is_some()
            || self.handover.is_active()
            || self.boot_waiting()
            || self.session.running_activity().is_some()
            || self.is_any_holding()
            || !self.cell_fx.is_empty()
            || !self.flights.is_empty()
            || self
                .refresh_veil
                .is_animating(self.fx_now, self.anim.reduced_motion)
            || self
                .total_tween
                .is_some_and(|tween| !tween.is_done(self.fx_now))
    }

    /// Drift runs: there is a GPU, the switch is on and the window is focused, visible and not in
    /// reduced motion.
    pub fn drift_running(&self) -> bool {
        self.motion_background
            && !self.software_gpu
            && self.window_focused
            && !self.window_minimized
            && !self.anim.reduced_motion
    }

    /// The moving glass may ask for frames: it drifts, or a wave is in flight. The shell asks
    /// for them itself on every redraw, so this is not part of `needs_animation_frames`, which
    /// drives the `AnimationTick` messages and a view rebuild per frame.
    #[cfg(test)]
    pub fn surface_needs_frames(&self) -> bool {
        self.surface_needs_frames_at(Instant::now())
    }

    /// `surface_needs_frames` at `now`. A wave is asked by its own age, not by whether
    /// `AnimationTick` has pruned it yet: nothing may keep the surface awake after the last
    /// wave is over, and without a tick nothing prunes.
    pub fn surface_needs_frames_at(&self, now: Instant) -> bool {
        !self.software_gpu
            && !self.window_minimized
            && !self.anim.reduced_motion
            && (self.drift_running() || self.waves.waves(now).next().is_some())
    }

    /// What the shell needs to know about the moving glass.
    pub fn surface_input(&self) -> SurfaceInput<'_> {
        let now = Instant::now();
        SurfaceInput {
            waves: Some(&self.waves),
            awake: self.surface_needs_frames_at(now),
            drift: self.drift_running(),
            pointer_light: !self.software_gpu && !self.window_minimized && !self.anim.reduced_motion,
            cover: if self.anim.is_boot_splash_visible() {
                self.anim.boot_splash_eased()
            } else {
                0.0
            },
            blocked: self.boot_screen_up(),
        }
    }

    /// Starts a wave of `strength` at `origin` (window coordinates); false when refused
    /// (no real GPU, reduced motion, minimised, or the wave limits of `WaveField::spawn`).
    pub fn spawn_wave(&mut self, origin: Point, strength: f32) -> bool {
        if self.software_gpu || self.window_minimized {
            return false;
        }
        let now = self.fx_spawn_now();
        self.waves.spawn(now, origin, strength, self.window_size)
    }

    /// The wave of a paint stroke (drag or wheel), if the last one is far enough back.
    fn stroke_wave(&mut self) {
        let Some(at) = self.links.acted_at else {
            return;
        };
        let now = Instant::now();
        if self
            .links
            .stroke
            .is_none_or(|last| now.saturating_duration_since(last) >= STROKE_GAP)
            && self.spawn_wave(at, STROKE_WAVE)
        {
            self.links.stroke = Some(now);
        }
    }

    /// The press wave of a hold that did its work.
    fn hold_wave(&mut self) {
        if let Some(at) = self.links.hold.take() {
            self.spawn_wave(at, PRESS_WAVE);
        }
    }

    /// The wave for what the person just did: from where they acted, stronger when it changed
    /// the step or opened or closed an overlay. From the keyboard there is no such place, so
    /// an overlay's wave starts at its opening edge and nothing else starts one.
    fn link_wave(&mut self, step: StepId, drawer: bool, modal: bool) {
        let drawer_moved = self.active_drawer.is_some() != drawer;
        let modal_moved = self.autofill_modal.open != modal;
        let changed = self.session.selected_step_id != step || drawer_moved || modal_moved;
        let Size { width, height } = self.window_size;
        let edge = if drawer_moved {
            Some(Point::new(width - DRAWER_WIDTH_PX, height / 2.0))
        } else {
            modal_moved.then(|| Point::new(width / 2.0, height / 2.0))
        };
        if let Some(at) = self.links.acted_at.or(edge) {
            self.spawn_wave(at, if changed { CHANGE_WAVE } else { PRESS_WAVE });
        }
    }

    pub fn needs_toast_expiry_ticks(&self) -> bool {
        self.toasts.has_expiring()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = Vec::with_capacity(5);
        subs.push(iced::event::listen_with(window_event));
        subs.push(iced::window::close_requests().map(Message::CloseRequested));
        if self.needs_animation_frames() {
            subs.push(iced::window::frames().map(Message::AnimationTick));
        } else if self.needs_toast_expiry_ticks() {
            subs.push(iced::time::every(Duration::from_millis(250)).map(Message::AnimationTick));
        }
        if self.is_any_holding() || self.active_drawer.is_some() || self.autofill_modal.open {
            subs.push(iced::event::listen_with(active_overlay_or_hold_event));
        }
        if self.boot_takes_enter() {
            subs.push(iced::event::listen_with(boot::key_event));
        }
        let creating = self.session.running_activity() == Some(ActivityKind::Execute);
        if self.updates.days_wait() && !creating {
            subs.push(iced::time::every(SAVE_TICK).map(Message::SaveDays));
        }
        if self.commit_ticks.as_ref().is_some_and(|ticks| !ticks.is_over()) {
            subs.push(iced::event::listen_with(commit_ticks_event));
        }
        Subscription::batch(subs)
    }

    /// True for the second half of a double click that lands on a button the first half put
    /// there, which is not what the person pressed. Remembers the first halves.
    fn is_second_of_a_double_click(&mut self, message: &Message) -> bool {
        let now = self.fx_now.max(Instant::now());
        let stray = self.moved_buttons.as_ref().is_some_and(|(first, at)| {
            now.saturating_duration_since(*at) < DOUBLE_CLICK && comes_up_under(message, first)
        });
        if let Message::Update(press) = message {
            use update::Message as Press;
            let moves = matches!(press, Press::Start | Press::Cancel | Press::Install | Press::Open);
            if moves && !stray {
                self.moved_buttons = Some((press.clone(), now));
            }
        }
        stray
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        // The installer is started: nothing may begin before the app has closed.
        if self.updates.is_leaving() || self.is_second_of_a_double_click(&message) {
            return Task::none();
        }
        let step = self.session.selected_step_id;
        let shown = self.shown_step();
        let drawer = self.active_drawer.is_some();
        let modal = self.autofill_modal.open;
        let person = from_the_person(&message);
        let link = person && !makes_its_own_wave(&message);
        self.links.acted_at = person.then(motion::take_action).flatten();
        // Whatever the person does ends the ticks first, and then acts on the step change.
        if person {
            self.end_commit_ticks();
        }
        let mut task = self.handle_message(message);
        // Every change of the painted days, the year or the switch builds the grid anew.
        if self.grid_revision != self.watched_revision {
            self.watched_revision = self.grid_revision;
            let painted = self.painted();
            self.updates.watch(painted, Instant::now());
        }
        self.settle_flights();
        // The map takes the keys when the drawer goes, and when it replaces the panel that asks
        // for an account.
        let mut uncovered = drawer;
        if self.explore.login() != self.gh_login() {
            let login = self.gh_login().map(str::to_string);
            uncovered |= login.is_some();
            let load = self.explore.set_login(login, &self.services);
            task = Task::batch([task, load.map(Message::Explore)]);
        }
        let covered = self.active_drawer.is_some() || self.autofill_modal.open;
        if uncovered && !covered && self.explore.is_open() {
            task = Task::batch([task, Explore::focus().map(Message::Explore)]);
        }
        self.anim.set_modal_open(self.autofill_modal.open);
        // A covered card is gone at once, so that it never lies over what covers it.
        let covered = self.update_card_covered();
        self.anim.set_update_open(self.updates.card_open() && !covered);
        if covered {
            self.anim.update.snap();
        }
        let exploring = self.explore.is_open();
        self.anim.set_exploring(exploring);
        if exploring && self.anim.explore_stage() >= STEPS_GONE {
            // The steps are not drawn any more: nothing of them moves where nobody sees it.
            self.anim.settle_steps();
        }
        if self.window_minimized {
            self.anim.land();
        }
        if link {
            self.link_wave(step, drawer, modal);
        }
        if self.boot_screen_up() {
            let status = self.boot_status();
            self.boot_screen.say(status);
        } else if let Some((words, check)) =
            self.updates.app_shown(self.services.storage.storage_dir())
        {
            if let Some(words) = words {
                self.toasts.push(ToastKind::Success, words, Instant::now());
            }
            task = Task::batch([task, check.map(Message::Update)]);
        }
        // The kept preview goes once step 4 has left the screen.
        if self.commit_ticks.as_ref().is_some_and(CommitTicks::is_over)
            && !self.anim.is_stage_leaving()
        {
            self.commit_ticks = None;
        }
        self.watch_marks();
        if self.commit_ticks.is_none() && !self.handover.is_active() {
            self.mark_clock = FrameClock::default();
        }
        // Whatever the message stopped, with no frames to come the clock stops with it.
        if !self.needs_animation_frames() {
            self.anim.rest_clock();
        }
        let changed = self.shown_step() != shown;
        let returns = self.opens_at_top && !exploring;
        self.opens_at_top = exploring && (changed || self.opens_at_top);
        if !changed && !returns {
            return task;
        }
        // Every step shares one detail scrollable: each opens at its top, once it is on screen.
        Task::batch([
            task,
            operation::snap_to(DETAIL_SCROLL_ID, scrollable::RelativeOffset::START),
        ])
    }

    /// The painted square's flight to the draft badge, for what the person painted.
    fn launch_square(&mut self, now: Instant, level: u8, drag: bool) {
        let places =
            motion::place(motion::Place::PaintedCell).zip(motion::place(motion::Place::DraftBadge));
        if let Some((from, to)) = places.filter(|_| self.links.acted_at.is_some()) {
            self.flights.launch(now, from, to, level_color(level), drag);
        }
    }

    /// The squares and the draft badge after a message. Nothing travels where it cannot be
    /// seen, without motion, or to a badge that is leaving.
    fn settle_flights(&mut self) {
        let unseen = self.explore.is_open() || self.window_minimized;
        let emptied = self.heatmap_grid.total_planned == 0;
        if unseen || emptied || self.software_gpu || self.anim.reduced_motion {
            self.flights.clear();
        }
        self.anim
            .aim_draft(self.heatmap_grid.total_planned, !self.flights.is_empty());
        if unseen {
            self.anim.snap_draft();
        } else if self.software_gpu {
            // The number counts there too; the badge itself is just there or not.
            self.anim.draft_badge.snap();
        }
    }

    fn handle_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Update(message) => {
                if message.is_from_the_person() {
                    self.heatmap_focus_active = false;
                }
                match message {
                    update::Message::Later => self.card_put_away = Some(Instant::now()),
                    // The person brought the card back, to press it.
                    update::Message::Open => self.card_put_away = None,
                    _ => {}
                }
                use update::Message as Press;
                if matches!(message, Press::Install | Press::Downloaded(Ok(_))) {
                    // Days of a note not read yet are painted before the hand-over writes it.
                    // If it cannot be read, the hand-over says so.
                    let _ = self.paint_unseen_days(Instant::now());
                }
                let unseen = self.update_card_unseen();
                let context = update::Context {
                    storage_dir: self.services.storage.storage_dir(),
                    busy: self.holds_the_update().is_some(),
                    unseen,
                    today: self.today,
                    year: self.year_option,
                    draft: &self.draft_counts,
                    only_empty_cells: self.only_empty_cells,
                };
                let (task, effect) = self.updates.update(message, context);
                let task = task.map(Message::Update);
                if let Some(update::Effect::OpenUrl(url)) = effect {
                    let open = Message::OpenExternalUrl(url.to_string());
                    return Task::batch([task, Task::done(open)]);
                }
                return task;
            }
            Message::Explore(message) => {
                // An answer may come when another screen is up.
                if !matches!(message, explore::Message::Reply(..)) {
                    self.heatmap_focus_active = false;
                }
                let (task, effect) = self.explore.update(message, &self.services);
                let task = task.map(Message::Explore);
                match effect {
                    Some(explore::Effect::OpenUrl(url)) => {
                        return Task::batch([task, Task::done(Message::OpenExternalUrl(url))]);
                    }
                    Some(explore::Effect::Notice(words)) => {
                        self.toasts.push(ToastKind::Info, words, Instant::now());
                    }
                    None => {}
                }
                return task;
            }
            Message::SelectStep(step) => {
                self.heatmap_focus_active = false;
                self.explore.leave();
                self.show_step(step);
            }
            Message::FocusRepoStep(target) => {
                self.heatmap_focus_active = false;
                self.explore.leave();
                self.close_drawer();
                let prev_step = self.session.selected_step_id;
                self.session.focus_repo_step(target);
                if target == RepoFocusTarget::Origin {
                    self.editing_origin = true;
                }
                self.hand_over_stage(prev_step, self.session.direction);
                // The field has to be there to take the keys.
                self.anim.skip_stage_leave();
                return operation::focus(focus_target_id(target));
            }
            Message::ToggleReducedMotion => {
                self.heatmap_focus_active = false;
                self.anim.set_reduced_motion(!self.anim.reduced_motion);
                self.cell_fx.set_reduced_motion(self.anim.reduced_motion);
                self.waves.set_reduced_motion(self.anim.reduced_motion);
                self.total_tween = None;
            }
            Message::SetLanguage(language) => {
                self.heatmap_focus_active = false;
                if language == lang::current() {
                    return Task::none();
                }
                lang::set(language);
                let file = lang::file_in(self.services.storage.storage_dir());
                if let Err(err) = lang::save(&file, language) {
                    let msg = tf!(
                        "Không thể lưu lựa chọn ngôn ngữ: {err}",
                        "Could not save the language choice: {err}"
                    );
                    self.toasts.push(ToastKind::Error, msg, Instant::now());
                }
                // The map keeps the words of its nodes, so its open branches are read again.
                if self.explore.node_count() > 1 {
                    return self.update(Message::Explore(explore::Message::Refresh));
                }
            }
            Message::ToggleMotionBackground => {
                self.heatmap_focus_active = false;
                // The switch is locked without a real GPU.
                if !self.software_gpu {
                    self.motion_background = !self.motion_background;
                }
            }
            Message::AdaptersProbed { software_only } => {
                if software_only {
                    self.use_software_renderer();
                }
            }
            Message::ToggleDrawer(tab) => {
                self.heatmap_focus_active = false;
                if self.active_drawer == Some(tab) {
                    self.close_drawer();
                } else if self.active_drawer.is_some() {
                    self.switch_drawer_tab(tab);
                } else {
                    self.active_drawer = Some(tab);
                    self.last_drawer_tab = tab;
                    self.anim.set_drawer_open(true);
                }
            }
            Message::SelectDrawerTab(tab) => {
                self.heatmap_focus_active = false;
                // The drawer's own tabs never close it: picking the open tab does nothing.
                if self.active_drawer.is_some_and(|open| open != tab) {
                    self.switch_drawer_tab(tab);
                }
            }
            Message::CloseDrawer => {
                self.heatmap_focus_active = false;
                self.close_drawer();
            }
            Message::WindowOpened(id) => {
                return iced::window::scale_factor(id).map(Message::WindowRescaled);
            }
            Message::WindowRescaled(scale) => self.window_scale = scale,
            Message::WindowFocused => {
                self.window_focused = true;
                self.apply_today(chrono::Local::now().date_naive());
            }
            Message::WindowUnfocused => {
                self.window_focused = false;
                // A shutdown brings no close message, and mostly starts with a click elsewhere.
                self.save_days_or_say(Instant::now());
            }
            Message::WindowResized(size) => {
                let minimized = size.width < 1.0 || size.height < 1.0;
                // The places the squares fly between have moved.
                self.flights.clear();
                if minimized {
                    // Old waves must not wait for the window to come back.
                    self.waves.clear();
                }
                // Nothing travels through a resize, and nothing moves off screen.
                if minimized || size != self.window_size {
                    self.anim.land();
                    self.commit_ticks = None;
                    self.handover.snap();
                }
                if !minimized {
                    self.window_size = size;
                }
                self.window_minimized = minimized;
            }
            Message::SaveDays(now) => {
                if self.updates.save_is_due(now) {
                    self.save_days_or_say(now);
                }
            }
            Message::CloseRequested(id) => {
                // Quitting mid-operation can leave commits without undo history or kill a push.
                if self.session.is_repo_busy() {
                    self.toasts.push(
                        ToastKind::Warning,
                        t!(
                            "Đang thực hiện thao tác với repository; vui lòng chờ xong rồi đóng ứng dụng.",
                            "A repository operation is running. Please wait for it to finish, then close the app."
                        ),
                        Instant::now(),
                    );
                } else if self.save_days(Instant::now()).is_err() && self.updates.hold_close() {
                    let file = self.note_file();
                    self.toasts.push(
                        ToastKind::Error,
                        tf!(
                            "Chưa lưu được ngày đã tô vào {file}. Bấm đóng lần nữa để thoát \
                             mà không lưu.",
                            "Could not save the painted days to {file}. Close again to leave \
                             without saving them."
                        ),
                        Instant::now(),
                    );
                } else {
                    return iced::window::close(id);
                }
            }
            Message::HeatmapPaint(date, origin) => {
                self.show_paint_step();
                self.heatmap_focus_active = true;
                self.focused_date = Some(date.clone());
                let brush = self.brush_count.clamp(MIN_BRUSH_COUNT, MAX_BRUSH_COUNT);
                let before = self.visible_cell(&date);
                if paint_cell(
                    &mut self.draft_counts,
                    &date,
                    brush,
                    self.session.is_repo_busy(),
                ) {
                    self.restored_counts.remove(&date);
                    self.handover.arm(StepId::Paint);
                    self.invalidate_preview();
                    self.rebuild_heatmap_grid();
                    if let Some((cell, old_level)) = before {
                        let new_level = self.cell_level(cell);
                        let now = self.fx_spawn_now();
                        self.cell_fx.spawn_paint(now, cell, old_level, new_level, origin);
                        self.launch_square(now, new_level, origin == PaintOrigin::Drag);
                        if origin == PaintOrigin::Drag {
                            self.stroke_wave();
                        } else if let Some(at) = self.links.acted_at {
                            // One cell painted: the wave runs the whole window from it.
                            self.spawn_wave(at, FULL_WAVE);
                            self.links.stroke = Some(now);
                        }
                    }
                }
            }
            Message::HeatmapErase(date) => {
                self.show_paint_step();
                self.heatmap_focus_active = true;
                self.focused_date = Some(date.clone());
                let before = self.visible_cell(&date);
                if paint_cell(&mut self.draft_counts, &date, 0, self.session.is_repo_busy()) {
                    self.restored_counts.remove(&date);
                    self.invalidate_preview();
                    self.rebuild_heatmap_grid();
                    if let Some((cell, old_level)) = before {
                        let new_level = self.cell_level(cell);
                        let now = self.fx_spawn_now();
                        self.cell_fx.spawn_erase(now, cell, old_level, new_level);
                    }
                }
            }
            Message::HeatmapFocusDate(date) => {
                self.heatmap_focus_active = true;
                self.focused_date = Some(date);
            }
            Message::HeatmapBlur => {
                self.heatmap_focus_active = false;
            }
            Message::HeatmapAdjustCell(date, delta) => {
                // Wheel adjust leaves keyboard focus alone: the cursor, not focus, picks the cell.
                self.show_paint_step();
                let before = self.visible_cell(&date);
                if !self.session.is_repo_busy() && adjust_cell(&mut self.draft_counts, &date, delta)
                {
                    self.restored_counts.remove(&date);
                    self.handover.arm(StepId::Paint);
                    self.invalidate_preview();
                    self.rebuild_heatmap_grid();
                    if let Some((cell, old_level)) = before {
                        let new_level = self.cell_level(cell);
                        let now = self.fx_spawn_now();
                        self.cell_fx.spawn_adjust(now, cell, old_level, new_level, delta);
                        self.stroke_wave();
                    }
                }
            }
            Message::SetBrushCount(count) => {
                self.heatmap_focus_active = false;
                self.brush_count = count.clamp(MIN_BRUSH_COUNT, MAX_BRUSH_COUNT);
            }
            Message::StepBrushCount(0) => {}
            Message::StepBrushCount(delta) => {
                self.heatmap_focus_active = false;
                self.brush_count = step_brush_count(self.brush_count, delta);
            }
            Message::ToggleOnlyEmptyCells => {
                self.heatmap_focus_active = false;
                self.only_empty_cells = !self.only_empty_cells;
                self.invalidate_preview();
                self.rebuild_heatmap_grid();
            }
            Message::OpenAutoFillModal => {
                self.heatmap_focus_active = false;
                if !self.session.is_repo_busy() {
                    if self.current_lock().lock_unverified {
                        self.toasts.push(
                            ToastKind::Info,
                            t!(
                                "Đang bật 'Chỉ tô ô trống' — hãy Fetch ở Bước 1 trước khi Auto-fill.",
                                "'Empty days only' is on: Fetch in Step 1 before using Auto-fill."
                            ),
                            Instant::now(),
                        );
                    } else {
                        self.autofill_modal = default_modal_state(self.year_option, self.today);
                        self.autofill_modal.only_empty_cells = self.only_empty_cells;
                        self.refresh_autofill_preview();
                    }
                }
            }
            Message::CloseAutoFillModal => {
                self.heatmap_focus_active = false;
                self.autofill_modal.open = false;
                self.refresh_autofill_preview();
            }
            Message::AutoFillModalAbsorbClick => {
                self.heatmap_focus_active = false;
            }
            Message::AutoFillSelectMode(mode) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.mode = mode;
                self.autofill_modal.validation_error = None;
                self.refresh_autofill_preview();
            }
            Message::AutoFillPixelTextInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.pixel_text = val;
                self.autofill_modal.validation_error = None;
                self.refresh_autofill_preview();
            }
            Message::AutoFillFromDateInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.from_date = val;
                self.autofill_modal.validation_error = None;
                self.refresh_autofill_preview();
            }
            Message::AutoFillToDateInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.to_date = val;
                self.autofill_modal.validation_error = None;
                self.refresh_autofill_preview();
            }
            Message::AutoFillMinCommitsInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.min_commits = val;
                self.autofill_modal.validation_error = None;
                self.refresh_autofill_preview();
            }
            Message::AutoFillMaxCommitsInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.max_commits = val;
                self.autofill_modal.validation_error = None;
                self.refresh_autofill_preview();
            }
            Message::AutoFillDensityInput(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.density_percent = val;
                self.autofill_modal.validation_error = None;
                self.refresh_autofill_preview();
            }
            Message::AutoFillDensitySlider(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.density_percent = val.min(100).to_string();
                self.autofill_modal.validation_error = None;
                self.refresh_autofill_preview();
            }
            Message::AutoFillToggleOnlyEmptyCells(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.only_empty_cells = val;
                self.only_empty_cells = val;
                self.autofill_modal.validation_error = None;
                self.invalidate_preview();
                self.rebuild_heatmap_grid();
            }
            Message::AutoFillToggleReduceWeekends(val) => {
                self.heatmap_focus_active = false;
                self.autofill_modal.reduce_weekends = val;
                self.refresh_autofill_preview();
            }
            Message::ApplyAutoFill => {
                self.heatmap_focus_active = false;
                if self.session.is_repo_busy() {
                    return Task::none();
                }
                if self.only_empty_cells != self.autofill_modal.only_empty_cells {
                    self.only_empty_cells = self.autofill_modal.only_empty_cells;
                    self.invalidate_preview();
                    self.rebuild_heatmap_grid();
                }
                let lock = self.current_lock();
                if lock.lock_unverified {
                    self.toasts.push(
                        ToastKind::Warning,
                        t!(
                            "Chưa thể Auto-fill khi 'Chỉ tô ô trống' chưa có dữ liệu khớp.",
                            "Auto-fill needs matching data while 'Empty days only' is on."
                        ),
                        Instant::now(),
                    );
                    return Task::none();
                }
                let locked_dates = self.effective_locked_dates();
                match compute_autofill_preview_and_draft(
                    &self.autofill_modal,
                    &self.fetched_days,
                    &self.draft_counts,
                    &locked_dates,
                    Some(&self.heatmap_grid.range_start),
                    Some(&self.heatmap_grid.range_end),
                    self.today,
                    self.autofill_modal.preview_seed,
                ) {
                    Err(err) => {
                        self.autofill_modal.validation_error = Some(err);
                    }
                    Ok(plan) => {
                        if auto_fill_changed_nothing(
                            &self.draft_counts,
                            &plan.next_draft,
                            &locked_dates,
                            self.year_option,
                            self.today,
                        ) {
                            self.toasts.push(
                                ToastKind::Info,
                                t!(
                                    "Không có ô hợp lệ nào thay đổi.",
                                    "No valid day was changed."
                                ),
                                Instant::now(),
                            );
                        } else {
                            let before = &self.draft_counts;
                            self.restored_counts.retain(|date, _| {
                                plan.next_draft.get(date) == before.get(date)
                            });
                            self.draft_counts = plan.next_draft;
                            self.handover.arm(StepId::Paint);
                            self.invalidate_preview();
                            self.autofill_modal.open = false;
                            self.autofill_modal.validation_error = None;
                            self.rebuild_heatmap_grid();
                            self.toasts.push(
                                ToastKind::Success,
                                t!(
                                    "Đã áp dụng Auto-fill lên biểu đồ nháp.",
                                    "Auto-fill was applied to the draft."
                                ),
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
                let key_before = self.current_preview_input_key();
                self.auth_mode = mode;
                if mode != AuthMode::Pat {
                    self.pat_input.clear();
                }
                self.refresh_after_identity_change(&key_before);
            }
            Message::RefreshGhAccount => {
                self.heatmap_focus_active = false;
                if !(self.sync_loading || self.account_loading) {
                    self.account_loading = true;
                    return Self::load_account_task(&self.services, true);
                }
            }
            Message::AccountStatusLoaded(mut account) => {
                // Its texts are shown, and some go into fields.
                let texts = [&mut account.login, &mut account.error];
                texts.into_iter().flatten().for_each(clean_line);
                // The name and the addresses fill the author: their direction marks stay.
                let author = [&mut account.name, &mut account.noreply_email];
                for text in author.into_iter().flatten().chain(&mut account.verified_emails) {
                    *text = text.replace(ends_the_shaper, " ");
                }
                self.account_loading = false;
                let key_before = self.current_preview_input_key();
                // `None` until a first account status exists: nothing to replace yet.
                let previous_login = self
                    .account_status
                    .as_ref()
                    .map(|a| authenticated_login(Some(a)).map(str::to_string));
                let new_login = authenticated_login(Some(&account));
                let login_changed =
                    previous_login.is_some_and(|previous| previous.as_deref() != new_login);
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
                }
                if self.auth_mode == AuthMode::Gh && new_login.is_none() {
                    self.auth_mode = AuthMode::Public;
                }
                self.refresh_after_identity_change(&key_before);

                let mut tasks = Vec::new();
                if login_changed {
                    // Repositories of the previous account must not survive or arrive late.
                    self.repos.clear();
                    if new_login.is_some() {
                        tasks.push(self.start_load_repos());
                    } else {
                        self.repos_seq = self.repos_seq.wrapping_add(1);
                        self.repos_loading = false;
                        self.repos_error = None;
                    }
                }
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
                                let res = match fetch_avatar_bytes(&client, &url_owned).await {
                                    Ok(bytes) => tokio::task::spawn_blocking(move || {
                                        decode_and_downscale_avatar(&bytes)
                                    })
                                    .await
                                    .map_err(|err| format!("Avatar decode task failed: {err}"))
                                    .and_then(|inner| inner),
                                    Err(err) => Err(err),
                                };
                                (url_owned, res)
                            },
                            |(url, res)| Message::AvatarDecoded(url, res),
                        ));
                    }
                }

                if !self.boot_fetch_dispatched && !self.sync_loading {
                    if let Some(params) = self.boot_fetch(&account) {
                        self.boot_fetch_dispatched = true;
                        // Usually still under the splash, but a later account reload
                        // can also get here.
                        self.begin_refresh();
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
            Message::AvatarDecoded(url, Ok(avatar)) => {
                self.avatar_url_loaded = Some(url);
                self.avatar_handle = Some(image::Handle::from_rgba(
                    avatar.width,
                    avatar.height,
                    avatar.rgba,
                ));
            }
            Message::AvatarDecoded(_, Err(_)) => {}
            Message::SyncUsernameInput(val) => {
                self.heatmap_focus_active = false;
                self.identity_touched = true;
                self.user_interacted_sync = true;
                self.sync_username_input = val;
                self.invalidate_preview();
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
                self.invalidate_preview();
                // Effects are keyed by grid position, so old ones would draw on the new year.
                self.cell_fx.clear();
                self.flights.clear();
                self.rebuild_heatmap_grid();
                let mut task = Task::none();
                let fetches_year = if self.auth_mode == AuthMode::Pat {
                    false
                } else if self.sync_loading {
                    // Also covers the boot fetch, which has no result to refetch yet.
                    self.year_refetch_pending = true;
                    true
                } else if self.sync_result.is_some() {
                    task = self.refetch_selected_year();
                    self.sync_loading
                } else {
                    false
                };
                if fetches_year {
                    // The cascade waits for this year's data instead of revealing stale cells.
                    self.cascade_pending_year = Some(self.year_option);
                } else {
                    self.cascade_pending_year = None;
                    self.spawn_cascade_now();
                }
                return task;
            }
            Message::SubmitFetch => {
                self.heatmap_focus_active = false;
                self.user_interacted_sync = true;
                let username = self.effective_username().trim().to_string();
                // The veil's hold keeps the button busy after the reply, so a press in it is ignored.
                if self.sync_loading
                    || self.refresh_veil.shows_loading(self.fx_now)
                    || username.is_empty()
                {
                    return Task::none();
                }
                let token = if self.auth_mode == AuthMode::Pat {
                    let trimmed = self.pat_input.trim().to_string();
                    if trimmed.is_empty() {
                        self.sync_error = Some(t!("Vui lòng nhập PAT trước khi Fetch.", "Enter a PAT before fetching.").to_string());
                        return Task::none();
                    }
                    Some(trimmed)
                } else {
                    None
                };

                return self.start_fetch(username, token, true);
            }
            Message::SyncCompleted(result) => {
                // RAM-only PAT invariant: clear immediately on completion regardless of outcome.
                self.pat_input.clear();
                self.sync_loading = false;
                let now = self.fx_spawn_now();
                // Read before handling: the boot reply must not cross-fade, even though
                // handling it takes the boot screen down.
                let visible = self.refresh_visible();
                // A year picked mid-fetch gets its own fetch below, so this reply must not
                // end the loading that fetch continues.
                let superseded = self.year_refetch_pending;
                let outcome = match result {
                    Ok(resp) => {
                        let before = self.heatmap_grid.clone();
                        let old_total = self.displayed_total(now);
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
                        let msg = tf!(
                                "Đã đồng bộ {} contributions cho @{}.", resp.total_contributions, resp.username;
                                "Synced {} for @{}.", lang::plural(resp.total_contributions, "contribution"), resp.username
                            );
                        self.pending_push.reconcile(&resp.days);
                        let cascade = self.cascade_pending_year == Some(self.year_option)
                            && resp.year == self.year_option.as_api_string();
                        self.sync_result = Some(resp);
                        self.invalidate_preview();
                        self.rebuild_heatmap_grid();
                        if cascade {
                            self.cascade_pending_year = None;
                            self.spawn_cascade_now();
                        }
                        if !superseded {
                            self.reveal_refresh(now, &before, old_total, cascade, visible);
                        }
                        self.toasts.push(ToastKind::Success, msg, Instant::now());
                        RefreshOutcome::Success
                    }
                    Err(err) => {
                        self.session.activity_end(ActivityKind::Sync, false);
                        // Before the follow-up fetch below, which arms again.
                        self.handover.disarm(StepId::Sync);
                        if !superseded {
                            let reveal = self.refresh_veil.finish(now, RefreshOutcome::Failure);
                            self.pending_reveal = Some(reveal);
                        }
                        self.cascade_pending_year = None;
                        self.sync_error = Some(err.clone());
                        if self.boot_screen_up() {
                            self.boot_screen.held_toast = Some(err);
                        } else {
                            self.toasts.push(ToastKind::Error, err, Instant::now());
                        }
                        RefreshOutcome::Failure
                    }
                };
                let follow_up = if std::mem::take(&mut self.year_refetch_pending) {
                    self.refetch_selected_year()
                } else {
                    Task::none()
                };
                // The follow-up did not start, so nothing else would ever end the loading.
                if superseded && !self.sync_loading {
                    self.refresh_veil.finish(now, outcome);
                }
                self.maybe_settle_startup();
                return follow_up;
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
                        // Drawn as it is, not through a toast or a notice.
                        self.config_error = Some(drawable(&err));
                        self.maybe_settle_startup();
                    }
                }
            }
            Message::RepoPathInput(val) => {
                self.heatmap_focus_active = false;
                self.repo_path_draft = Some(val);
            }
            Message::PickRepoFolder => {
                self.heatmap_focus_active = false;
                if !self.config_loaded || self.session.is_repo_busy() || self.folder_window_open {
                    return Task::none();
                }
                self.folder_window_open = true;
                let services = Arc::clone(&self.services);
                // With the app's window as its parent the folder window is modal: it stays in
                // front, and the app takes no clicks behind it.
                let opened = iced::window::latest().and_then(|id| {
                    iced::window::run(id, |window| {
                        rfd::AsyncFileDialog::new().set_parent(&window).pick_folder()
                    })
                });
                return opened.then(move |picking| {
                    let services = Arc::clone(&services);
                    Task::perform(
                        async move {
                            let chosen = picking.await.map(|handle| handle.path().to_path_buf());
                            let storage = services.storage.clone();
                            tokio::task::spawn_blocking(move || {
                                validate_picked_folder_path(&storage, chosen)
                            })
                            .await
                            .unwrap_or_else(|e| PickFolderResponse {
                                path: None,
                                error: Some(tf!(
                                    "Không thể kiểm tra thư mục đã chọn: {e}",
                                    "Could not check the selected folder: {e}"
                                )),
                            })
                        },
                        Message::FolderPicked,
                    )
                });
            }
            Message::FolderPicked(resp) => {
                self.folder_window_open = false;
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
                self.handover.arm(StepId::Repo);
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
                self.handover.arm(StepId::Repo);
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
                    self.status_unconfirmed = false;
                    self.cancel_pending_repo_reload();
                    // A refused repo is still bound, but it is not usable, so do not report success.
                    let refusal = resp.status.unsafe_config_key.clone();
                    self.apply_config_and_status(resp, true);
                    self.disarm_if_refused();
                    match refusal {
                        Some(key) => self.toasts.push(
                            ToastKind::Warning,
                            git_canvas_core::git::unsafe_repo_config_message(&key),
                            Instant::now(),
                        ),
                        None => self.toasts.push(
                            ToastKind::Success,
                            t!(
                                "Đã cập nhật repository đích.",
                                "The target repository was updated."
                            ),
                            Instant::now(),
                        ),
                    };
                }
                Err(err) => {
                    self.session.activity_end(ActivityKind::Repo, false);
                    self.handover.disarm(StepId::Repo);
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
                    self.handover.arm(StepId::Repo);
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
                self.handover.arm(StepId::Repo);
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
                self.handover.arm(StepId::Repo);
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
                    self.disarm_if_refused();
                    self.author_name_draft = None;
                    self.author_email_draft = None;
                    self.remote_url_draft = None;
                    self.editing_origin = false;
                    self.toasts.push(
                        ToastKind::Success,
                        t!("Đã lưu cấu hình repository.", "The repository settings were saved."),
                        Instant::now(),
                    );
                }
                Err(err) => {
                    self.session.activity_end(ActivityKind::Repo, false);
                    self.handover.disarm(StepId::Repo);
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
                    return self.start_load_repos();
                }
            }
            Message::ReposLoaded(seq, result) => {
                if seq != self.repos_seq {
                    return Task::none();
                }
                self.repos_loading = false;
                match result {
                    Ok(mut repos) => {
                        for repo in &mut repos {
                            let texts = [
                                &mut repo.full_name,
                                &mut repo.name,
                                &mut repo.default_branch,
                                &mut repo.clone_url,
                            ];
                            texts.into_iter().for_each(clean_line);
                        }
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
                        t!(
                            "URL ngoài không hợp lệ hoặc không thuộc GitHub.",
                            "The link is not valid or is not on GitHub."
                        ),
                        Instant::now(),
                    );
                } else if let Err(err) = open::that_detached(&url) {
                    self.toasts.push(
                        ToastKind::Error,
                        tf!(
                            "Không thể mở trình duyệt: {err}",
                            "Could not open the browser: {err}"
                        ),
                        Instant::now(),
                    );
                }
            }
            // It touches nothing of the workflow, so it works during an operation too.
            Message::ShowLicenses => {
                self.heatmap_focus_active = false;
                let storage_dir = self.services.storage.storage_dir().to_path_buf();
                let open = Arc::clone(&self.open_file);
                let show = move || licenses::show(&storage_dir, open.as_ref());
                return Task::perform(
                    async move {
                        let shown = tokio::task::spawn_blocking(show).await;
                        shown.unwrap_or_else(|err| Err(err.to_string()))
                    },
                    Message::LicensesShown,
                );
            }
            Message::LicensesShown(result) => {
                if let Err(err) = result {
                    self.toasts.push(
                        ToastKind::Error,
                        tf!("Không thể mở giấy phép: {err}", "Could not open the licenses: {err}"),
                        Instant::now(),
                    );
                }
            }
            Message::ToggleScheduleSettings => {
                self.heatmap_focus_active = false;
                self.schedule_expanded = !self.schedule_expanded;
            }
            Message::ScheduleStartInput(val) => {
                self.heatmap_focus_active = false;
                self.schedule_start_draft = Some(val);
            }
            Message::ScheduleEndInput(val) => {
                self.heatmap_focus_active = false;
                self.schedule_end_draft = Some(val);
            }
            Message::ScheduleTemplatesAction(action) => {
                self.heatmap_focus_active = false;
                let is_edit = action.is_edit();
                self.schedule_templates_editor.perform(action);
                if is_edit {
                    self.schedule_templates_text = Some(self.schedule_templates_editor.text());
                }
            }
            Message::SaveSchedule => {
                self.heatmap_focus_active = false;
                if !self.config_loaded || self.session.is_repo_busy() {
                    return Task::none();
                }
                let start_text = self.current_schedule_start();
                let end_text = self.current_schedule_end();
                let templates_text = self.current_schedule_templates();
                let validated = match validate_schedule(&start_text, &end_text, &templates_text) {
                    Ok(v) => v,
                    Err(err) => {
                        self.toasts.push(ToastKind::Error, err, Instant::now());
                        return Task::none();
                    }
                };
                self.session.activity_start(ActivityKind::Schedule);
                let services = Arc::clone(&self.services);
                return Task::perform(
                    async move {
                        repo_save_config_service(
                            &services,
                            None,
                            None,
                            Some(i32::from(validated.start_hour)),
                            Some(i32::from(validated.end_hour)),
                            Some(validated.message_templates),
                        )
                        .await
                    },
                    Message::ScheduleSaved,
                );
            }
            Message::ScheduleSaved(result) => match result {
                Ok(resp) => {
                    self.session.activity_end(ActivityKind::Schedule, true);
                    self.schedule_start_draft = None;
                    self.schedule_end_draft = None;
                    self.schedule_templates_text = None;
                    let joined = resp.config.message_templates.join("\n");
                    self.schedule_templates_editor = text_editor::Content::with_text(&joined);
                    self.invalidate_preview();
                    self.apply_config_and_status(resp, false);
                    self.toasts.push(
                        ToastKind::Success,
                        t!(
                            "Đã lưu khung giờ & mẫu commit message.",
                            "The hours & message templates were saved."
                        ),
                        Instant::now(),
                    );
                }
                Err(err) => {
                    self.session.activity_end(ActivityKind::Schedule, false);
                    self.toasts.push(ToastKind::Error, err, Instant::now());
                }
            },
            Message::GeneratePreview => {
                self.heatmap_focus_active = false;
                return self.start_preview_task();
            }
            Message::ProceedToCommitsFromDraft => {
                self.heatmap_focus_active = false;
                self.proceeded_at = Some(self.fx_now.max(Instant::now()));
                self.close_drawer();
                let prev_step = self.session.selected_step_id;
                self.session.select_step(StepId::Commits);
                self.hand_over_stage(prev_step, self.session.direction);
                if !self.session.is_repo_busy()
                    && (self.preview.is_none() || !self.preview_matches_inputs())
                {
                    return self.start_preview_task();
                }
            }
            Message::BackToEditDraft => {
                self.heatmap_focus_active = true;
                self.invalidate_preview();
                let prev_step = self.session.selected_step_id;
                self.session.select_step(StepId::Paint);
                self.hand_over_stage(prev_step, Direction::Backward);
                // Step 4 lost its preview above: what would leave was never on screen.
                self.anim.skip_stage_leave();
            }
            Message::PreviewCompleted(result) => match result {
                Ok(preview) => {
                    self.session.activity_end(ActivityKind::Preview, true);
                    if self.preview_matches_inputs() {
                        self.confirmed_large_batch = None;
                        self.preview = Some(preview);
                    } else {
                        self.invalidate_preview();
                        self.toasts.push(
                            ToastKind::Info,
                            t!(
                                "Dữ liệu đã thay đổi trong lúc tạo preview — hãy xem trước lại.",
                                "The data changed while the preview was being made. Please preview again."
                            ),
                            Instant::now(),
                        );
                    }
                }
                Err(err) => {
                    self.session.activity_end(ActivityKind::Preview, false);
                    self.invalidate_preview();
                    self.toasts.push(ToastKind::Error, err, Instant::now());
                }
            },
            Message::ToggleLargeBatchConfirm(checked) => {
                self.heatmap_focus_active = false;
                if checked {
                    if let Some(preview) = &self.preview {
                        let key = self.current_preview_input_key();
                        self.confirmed_large_batch = Some((key, preview.total_commits));
                    }
                } else {
                    self.confirmed_large_batch = None;
                }
            }
            Message::ExecuteCommits => {
                self.heatmap_focus_active = false;
                if self.session.is_repo_busy() || self.status_unconfirmed || !self.repo_ready() {
                    return Task::none();
                }
                if self.current_lock().lock_unverified || !self.preview_matches_inputs() {
                    return Task::none();
                }
                // "Tạo N commit" comes up under the pointer that pressed "Xem trước": the second
                // half of a double click there is not a wish to create them.
                let now = self.fx_now.max(Instant::now());
                if self
                    .proceeded_at
                    .is_some_and(|at| now.saturating_duration_since(at) < DOUBLE_CLICK)
                {
                    return Task::none();
                }
                let confirmed = self.is_large_batch_confirmed_now();
                let Some(preview) = self.preview.as_ref() else {
                    return Task::none();
                };
                if preview.commits.is_empty() || (preview.exceeds_safe_threshold && !confirmed) {
                    return Task::none();
                }
                let commits = preview.commits.clone();
                // Only these days get committed; every other draft cell must survive.
                self.executing_counts = BTreeMap::new();
                for commit in &commits {
                    *self.executing_counts.entry(commit.date.clone()).or_insert(0) += 1;
                }
                let repo_path = self.bound_repo_path().to_string();
                if !self.take_batch_out_of_note(Instant::now()) {
                    self.executing_counts.clear();
                    let file = self.note_file();
                    self.toasts.push(
                        ToastKind::Error,
                        tf!(
                            "Chưa tạo commit: không sửa được {file}, file còn có thể giữ ngày \
                             của đợt này. Đóng chương trình đang giữ file rồi thử lại.",
                            "No commits were made: {file} may still hold days of this batch and \
                             cannot be changed. Close what holds the file and try again."
                        ),
                        Instant::now(),
                    );
                    return Task::none();
                }
                self.handover.arm(StepId::Commits);
                self.session.activity_start(ActivityKind::Execute);
                let services = Arc::clone(&self.services);
                return Task::perform(
                    async move {
                        commits_execute_service(&services, Some(repo_path), commits, confirmed)
                            .await
                    },
                    Message::ExecuteCommitsCompleted,
                );
            }
            Message::ExecuteCommitsCompleted(result) => match result {
                Ok(resp) => {
                    self.session.activity_end(ActivityKind::Execute, true);
                    let count = resp.batch.commit_count;
                    let executed = std::mem::take(&mut self.executing_counts);
                    self.draft_counts.retain(|date, _| !executed.contains_key(date));
                    self.restored_counts.retain(|date, _| self.draft_counts.contains_key(date));
                    self.pending_push.record_batch(&resp.batch.id, executed);
                    // Step 4 stays for its ticks if it was seen when the reply came.
                    let seen = self.session.selected_step_id == StepId::Commits
                        && !self.explore.is_open()
                        && !self.anim.is_stage_leaving();
                    let moves = !(self.anim.reduced_motion
                        || self.software_gpu
                        || self.window_minimized);
                    let kept = self.preview.take().filter(|_| seen && moves);
                    self.invalidate_preview();
                    self.just_pushed = false;
                    self.last_push_summary = None;
                    self.status_unconfirmed = false;
                    self.cancel_pending_repo_reload();
                    self.last_created_batch = Some(resp.batch);
                    self.anim
                        .set_repo_counters(resp.status.total_commit_count, resp.status.ahead_count);
                    self.repo_status = Some(resp.status);
                    self.rebuild_heatmap_grid();
                    let prev_step = self.session.selected_step_id;
                    self.session.advance_after_execute();
                    match kept {
                        // The hand-over follows the ticks.
                        Some(preview) => self.commit_ticks = Some(CommitTicks::new(preview)),
                        None => {
                            self.hand_over_stage(prev_step, Direction::Forward);
                            // As on the way back: step 4 has no preview left to leave with.
                            self.anim.skip_stage_leave();
                        }
                    }
                    self.toasts.push(
                        ToastKind::Success,
                        tf!(
                            "Đã tạo {count} commit cục bộ (chỉ local, chưa push).";
                            "Created {} (local only, not pushed).", lang::plural(count, "local commit")
                        ),
                        Instant::now(),
                    );
                }
                Err(err) => {
                    self.session.activity_end(ActivityKind::Execute, false);
                    self.handover.disarm(StepId::Commits);
                    self.executing_counts.clear();
                    return self.recover_failed_mutation(err);
                }
            },
            Message::UndoHoldStart => {
                self.heatmap_focus_active = false;
                let can_undo = self
                    .repo_status
                    .as_ref()
                    .is_some_and(|s| {
                        s.unsafe_config_key.is_none()
                            && s.latest_batch.is_some()
                            && !is_batch_pushed(Some(s))
                    });
                if !self.session.is_repo_busy() && !self.status_unconfirmed && can_undo {
                    self.clear_draft_hold.cancel();
                    self.action_hold.cancel();
                    self.undo_hold.start(Instant::now());
                    self.links.hold = self.links.acted_at;
                }
            }
            Message::UndoCommitsCompleted(result) => match result {
                Ok(resp) => {
                    self.session.activity_end(ActivityKind::Undo, true);
                    let count = resp.undone_batch.commit_count;
                    let undone = self.pending_push.undo_batch(&resp.undone_batch.id);
                    self.paint_again(undone.unwrap_or_default());
                    self.invalidate_preview();
                    self.rebuild_heatmap_grid();
                    self.last_created_batch = None;
                    self.just_pushed = false;
                    self.last_push_summary = None;
                    self.status_unconfirmed = false;
                    self.cancel_pending_repo_reload();
                    self.anim
                        .set_repo_counters(resp.status.total_commit_count, resp.status.ahead_count);
                    self.repo_status = Some(resp.status);
                    self.toasts.push(
                        ToastKind::Success,
                        tf!(
                            "Đã hoàn tác đợt {count} commit gần nhất.";
                            "Undid the last batch of {}.", lang::plural(count, "commit")
                        ),
                        Instant::now(),
                    );
                }
                Err(err) => {
                    self.session.activity_end(ActivityKind::Undo, false);
                    return self.recover_failed_mutation(err);
                }
            },
            Message::ReloadRepoStatus => {
                self.heatmap_focus_active = false;
                if !self.session.is_repo_busy() && !self.reloading_status {
                    return self.start_reload_repo_status();
                }
            }
            Message::ReloadRepoStatusCompleted {
                seq,
                target_repo,
                result,
            } => {
                let matches_active_seq = self.reloading_status && seq == self.reload_seq;
                let matches_target = self
                    .reload_target_repo
                    .as_deref()
                    .is_some_and(|active| same_repo_path(active, &target_repo))
                    && same_repo_path(&target_repo, self.bound_repo_path());
                let matches_status_repo = match &result {
                    Ok(status) => {
                        self.bound_repo_path().trim().is_empty()
                            || same_repo_path(&status.repo_path, self.bound_repo_path())
                    }
                    Err(_) => true,
                };
                if !matches_active_seq || !matches_target || !matches_status_repo {
                    return Task::none();
                }
                self.reloading_status = false;
                self.reload_target_repo = None;
                match result {
                    Ok(status) => {
                        self.status_unconfirmed = false;
                        self.anim
                            .set_repo_counters(status.total_commit_count, status.ahead_count);
                        self.repo_status = Some(status);
                    }
                    Err(err) => {
                        self.toasts.push(ToastKind::Error, err, Instant::now());
                    }
                }
            }
            Message::PushCompleted(result) => match result {
                Ok(resp) => {
                    self.session.activity_end(ActivityKind::Push, true);
                    self.just_pushed = true;
                    self.anim
                        .set_repo_counters(resp.status.total_commit_count, resp.status.ahead_count);
                    self.anim.trigger_push_glow();
                    let middle = Point::new(
                        self.window_size.width / 2.0,
                        self.window_size.height / 2.0,
                    );
                    let at = self.links.push.take().unwrap_or(middle);
                    self.spawn_wave(at, FULL_WAVE);
                    self.repo_status = Some(resp.status.clone());
                    let pushed: Vec<(CellKey, u8)> = self
                        .on_push_success_pending()
                        .iter()
                        .filter_map(|date| self.visible_cell(date))
                        .collect();
                    let now = self.fx_spawn_now();
                    self.cell_fx.spawn_celebration(now, pushed);
                    let msg = tf!(
                            "Đã push {} commit lên {} ({}).", resp.pushed_commit_count, resp.remote_repo_label.as_deref().unwrap_or("origin"), resp.pushed_branch;
                            "Pushed {} to {} ({}).", lang::plural(resp.pushed_commit_count, "commit"), resp.remote_repo_label.as_deref().unwrap_or("origin"), resp.pushed_branch
                        );
                    self.last_push_summary = Some(resp);
                    self.toasts.push(ToastKind::Success, msg, Instant::now());
                }
                Err(err) => {
                    self.session.activity_end(ActivityKind::Push, false);
                    self.handover.disarm(StepId::Push);
                    return self.recover_failed_mutation(err);
                }
            },
            Message::RefetchAfterPush => {
                self.heatmap_focus_active = false;
                let prev_step = self.session.selected_step_id;
                self.session.select_step(StepId::Sync);
                self.hand_over_stage(prev_step, self.session.direction);
                let username = self.effective_username().trim().to_string();
                let pat_ready =
                    self.auth_mode != AuthMode::Pat || !self.pat_input.trim().is_empty();
                if !self.sync_loading && !username.is_empty() && pat_ready {
                    let token = (self.auth_mode == AuthMode::Pat)
                        .then(|| self.pat_input.trim().to_string());
                    return self.start_fetch(username, token, true);
                }
            }
            Message::ClearDraftHoldStart => {
                self.heatmap_focus_active = false;
                if !self.session.is_repo_busy() && !self.year_draft_is_empty() {
                    self.undo_hold.cancel();
                    self.action_hold.cancel();
                    self.clear_draft_hold.start(Instant::now());
                    self.links.hold = self.links.acted_at;
                }
            }
            Message::ActionHoldStart => {
                self.heatmap_focus_active = false;
                if !self.session.is_repo_busy() && !self.status_unconfirmed {
                    self.clear_draft_hold.cancel();
                    self.undo_hold.cancel();
                    self.action_hold.start(Instant::now());
                    self.links.hold = self.links.acted_at;
                }
            }
            Message::CancelAllHolds => {
                self.cancel_all_holds();
            }
            Message::EscapePressed => {
                self.heatmap_focus_active = false;
                self.cancel_all_holds();
                self.close_drawer();
                self.autofill_modal.open = false;
                self.refresh_autofill_preview();
            }
            Message::MonitorMeasured(monitor) => return Self::fit_window_task(monitor),
            Message::DismissToast(id) => {
                self.heatmap_focus_active = false;
                self.toasts.dismiss(id);
            }
            Message::BootRetry => {
                if !self.boot_takes_enter() {
                    return Task::none();
                }
                // Whatever the retry finds is what there is to say.
                self.boot_screen.held_toast = None;
                if matches!(self.boot_screen.status, BootStatus::FetchFailed(_)) {
                    return self.refetch_selected_year();
                }
                self.account_loading = true;
                return Self::load_account_task(&self.services, true);
            }
            Message::BootEnter => {
                if self.boot_screen_up() && self.boot_screen.offers_entry() {
                    self.leave_boot_screen();
                    if self.sync_loading {
                        self.begin_refresh();
                    }
                }
            }
            Message::EndCommitTicks => {}
            Message::AnimationTick(frame_at) => {
                // A frame instant can arrive late, older than a clock a reply has already
                // used. Keep the clock monotonic so a stale frame cannot reopen the veil.
                self.fx_now = self.fx_now.max(frame_at);
                let now = self.fx_now;
                self.waves.prune(now);
                self.cell_fx.prune(now);
                if self.flights.step(now) > 0 {
                    // A square has landed: the badge counts up to the draft.
                    self.anim.aim_draft(self.heatmap_grid.total_planned, false);
                }
                if self.total_tween.is_some_and(|tween| tween.is_done(now)) {
                    self.total_tween = None;
                }
                let mut tasks = Vec::new();
                if self.clear_draft_hold.advance(now) && !self.year_draft_is_empty() {
                    let (start, end) = get_range_for_year(self.year_option, self.today);
                    let drafted: Vec<(CellKey, u8)> = self
                        .heatmap_grid
                        .weeks
                        .iter()
                        .enumerate()
                        .flat_map(|(week, days)| {
                            days.iter()
                                .enumerate()
                                .filter(|(_, cell)| cell.planned_count > 0)
                                .map(move |(day, cell)| ((week, day), cell.display_level))
                        })
                        .collect();
                    self.draft_counts.retain(|date, _| {
                        date.as_str() < start.as_str() || date.as_str() > end.as_str()
                    });
                    self.restored_counts.retain(|date, _| self.draft_counts.contains_key(date));
                    self.invalidate_preview();
                    self.rebuild_heatmap_grid();
                    let cleared = drafted
                        .into_iter()
                        .map(|(cell, old_level)| (cell, old_level, self.cell_level(cell)))
                        .collect();
                    let fx_now = self.fx_spawn_now();
                    self.cell_fx.spawn_clear_all(fx_now, cleared);
                    self.toasts.push(
                        ToastKind::Info,
                        t!(
                            "Đã xóa toàn bộ ô nháp của năm đang xem.",
                            "The whole draft of this year was cleared."
                        ),
                        now,
                    );
                    self.hold_wave();
                }
                if self.undo_hold.advance(now) {
                    let can_undo = self
                        .repo_status
                        .as_ref()
                        .is_some_and(|s| {
                            s.unsafe_config_key.is_none()
                                && s.latest_batch.is_some()
                                && !is_batch_pushed(Some(s))
                        });
                    if !self.session.is_repo_busy() && !self.status_unconfirmed && can_undo {
                        self.hold_wave();
                        self.session.activity_start(ActivityKind::Undo);
                        let services = Arc::clone(&self.services);
                        let repo_path = self.bound_repo_path().to_string();
                        tasks.push(Task::perform(
                            async move { commits_undo_service(&services, Some(repo_path)).await },
                            Message::UndoCommitsCompleted,
                        ));
                    }
                }
                if self.action_hold.advance(now) {
                    if !self.session.is_repo_busy()
                        && can_push_now(self.repo_status.as_ref(), self.status_unconfirmed)
                    {
                        self.links.push = self.links.hold;
                        self.hold_wave();
                        self.handover.arm(StepId::Push);
                        self.session.activity_start(ActivityKind::Push);
                        let services = Arc::clone(&self.services);
                        let repo_path = self.bound_repo_path().to_string();
                        tasks.push(Task::perform(
                            async move { repo_push_service(&services, Some(repo_path)).await },
                            Message::PushCompleted,
                        ));
                    } else {
                        self.toasts.push(
                            ToastKind::Warning,
                            t!(
                                "Chưa đủ điều kiện để push lên GitHub.",
                                "Not ready to push to GitHub yet."
                            ),
                            now,
                        );
                    }
                }
                let dt = self.mark_clock.dt(now);
                self.handover.step(dt);
                if self.commit_ticks.as_mut().is_some_and(|t| !t.is_over() && !t.step(dt)) {
                    self.end_commit_ticks();
                }
                self.mark_clock
                    .mark(now, self.commit_ticks.is_some() || self.handover.is_active());
                self.toasts.tick(now);
                if self.boot_waiting() && self.boot_screen.wait(now) {
                    self.spawn_wave(boot::mark_center(self.window_size), boot::PULSE_STRENGTH);
                }
                // The boot splash spinner keeps turning while startup is pending.
                // The reload button's spinner outlasts the sync activity by the veil's hold.
                let has_running_activity = self.session.running_activity().is_some()
                    || self.is_boot_pending()
                    || self.refresh_veil.shows_loading(now)
                    // The held step 4 keeps its spinner turning.
                    || self.commit_ticks.is_some();
                self.anim.tick(now, has_running_activity);
                if !tasks.is_empty() {
                    return Task::batch(tasks);
                }
            }
        }
        Task::none()
    }

    /// The heatmap as the canvas draws it, built anew for every layout pass.
    fn heatmap_program(&self) -> HeatmapCanvas<'_, Message> {
        HeatmapCanvas {
            grid: &self.heatmap_grid,
            grid_revision: self.grid_revision,
            only_empty_cells: self.only_empty_cells,
            busy: self.session.is_repo_busy(),
            focus_active: self.heatmap_focus_active,
            focused_date: self.focused_date.as_deref(),
            caches: &self.heatmap_caches,
            fx: Some(FxView {
                fx: &self.cell_fx,
                now: self.fx_now,
            }),
            veil: HeatmapVeil {
                dim: self
                    .refresh_veil
                    .dim(self.fx_now, self.anim.reduced_motion),
                sheen_phase: self
                    .refresh_veil
                    .sheen_phase(self.fx_now, self.anim.reduced_motion),
            },
            pending_dates: &self.pending_dates,
            on_paint: Box::new(Message::HeatmapPaint),
            on_erase: Box::new(Message::HeatmapErase),
            on_focus_date: Box::new(Message::HeatmapFocusDate),
            on_blur: Box::new(|| Message::HeatmapBlur),
            on_adjust_cell: Box::new(Message::HeatmapAdjustCell),
            on_step_brush: Box::new(Message::StepBrushCount),
        }
    }

    /// Draft and local-commit counters shown beside the legend. The draft's number is the
    /// badge's own, on its way to the total; everything else goes by the total.
    fn heatmap_badges<'a>(&self) -> (DraftBadge, Option<Element<'a, Message>>) {
        let draft_exceeds_safe = self.heatmap_grid.total_planned
            > SAFE_BATCH_WARNING_THRESHOLD as u32
            || self
                .preview
                .as_ref()
                .filter(|_| self.preview_matches_inputs())
                .is_some_and(|p| p.exceeds_safe_threshold);
        let accent = if draft_exceeds_safe {
            role::WARNING
        } else {
            role::PRIMARY
        };
        let draft = DraftBadge {
            label: tf!(
                "Nháp: {} commit", self.anim.draft_display();
                "Draft: {}", lang::plural(self.anim.draft_display(), "commit")
            ),
            accent,
            shown: self.anim.draft_badge.value(),
            there: self.anim.draft_badge.target() > 0.0,
        };
        let pending_total = self
            .pending_push
            .pending_total_between(&self.heatmap_grid.range_start, &self.heatmap_grid.range_end);
        let pending = (pending_total > 0).then(|| {
            pill(
                tf!(
                    "Local: {pending_total} commit chờ push";
                    "Local: {} to push", lang::plural(pending_total, "commit")
                ),
                role::SUCCESS,
                1.0,
            )
        });
        (draft, pending)
    }

    /// Headline, year control, heatmap and legend.
    fn view_hero(&self) -> Element<'_, Message> {
        let weeks = self.heatmap_grid.weeks.len();
        let heatmap = responsive(move |size| {
            heatmap_canvas(
                self.heatmap_program(),
                heatmap_fitted_height(size.width, weeks),
            )
        })
        .height(Length::Shrink);
        let mut heatmap = Stack::new().width(Length::Fill).push(heatmap);
        // The boot fetch is covered by the boot screen. Later fetches block input from the
        // press, before the veil shows.
        if self.refresh_visible() && self.sync_loading {
            heatmap = heatmap.push(heatmap_input_blocker());
        }

        let draft_cells = self
            .heatmap_grid
            .weeks
            .iter()
            .flatten()
            .filter(|cell| cell.in_range && cell.planned_count > 0)
            .count();
        let entries = self.year_entries();
        let (draft, pending) = self.heatmap_badges();
        hero(HeroProps {
            total: self.displayed_total(self.fx_now),
            year_label: self.year_option.label(),
            draft_cells,
            years: entries
                .iter()
                .map(|entry| YearChoice {
                    option: entry.option,
                })
                .collect(),
            selected_year: YearChoice {
                option: self.year_option,
            },
            years_enabled: entries.iter().all(|entry| entry.enabled),
            on_select_year: Message::SelectYear,
            reduced_motion: self.anim.reduced_motion,
            heatmap: heatmap.into(),
            draft,
            pending,
        })
    }

    pub(crate) fn step_sync_props(&self) -> StepSyncProps<'_, Message> {
        StepSyncProps {
            auth_mode: self.auth_mode,
            username_input: self.effective_username(),
            username_locked: self.gh_login().is_some(),
            pat_input: &self.pat_input,
            year_option: self.year_option,
            current_year: self.today.year(),
            sync_loading: self.sync_loading,
            loading_label: self.refresh_veil.shows_loading(self.fx_now),
            year_loading: self.sync_loading && self.cascade_pending_year.is_some(),
            status: self.refresh_veil.status(self.fx_now),
            status_alpha: self
                .refresh_veil
                .status_alpha(self.fx_now, self.anim.reduced_motion),
            synced_at: self
                .last_synced_at
                .map(|at| at.format("%H:%M:%S").to_string()),
            account_loading: self.account_loading,
            spinner_phase: self.anim.spinner_phase,
            reduced_motion: self.anim.reduced_motion,
            account: self.account_status.as_ref(),
            matched_sync: self.matched_sync(),
            sync_error: self.sync_error.as_deref(),
            on_set_auth_mode: Message::SetAuthMode,
            on_refresh_gh: Message::RefreshGhAccount,
            on_username_input: Message::SyncUsernameInput,
            on_pat_input: Message::PatInput,
            on_select_year: Message::SelectYear,
            on_submit_fetch: Message::SubmitFetch,
            on_select_step: Message::SelectStep,
            stagger: Stagger::from_anim(&self.anim),
        }
    }

    /// While step 4 is held for its ticks it reads as it did when its commits were sent off.
    fn step_commits_props(&self) -> StepCommitsProps<'_, Message> {
        let held = self.held_step_4();
        let lock = self.current_lock();
        let planned_entries = self.planned_entries();
        let planned_commit_total: u32 = planned_entries
            .iter()
            .map(|e| u32::try_from(e.count.max(0)).unwrap_or(u32::MAX))
            .fold(0u32, u32::saturating_add);
        let (saved_start_hour, saved_end_hour, saved_templates) = self.saved_schedule_defaults();

        StepCommitsProps {
            config_loaded: self.config_loaded,
            busy: held.is_some() || self.session.is_repo_busy(),
            status_unconfirmed: self.status_unconfirmed,
            reloading_status: self.reloading_status,
            repo_ready: held.is_some() || self.repo_ready(),
            email_mismatch: self.email_mismatch(),
            lock_unverified: held.is_none() && lock.lock_unverified,
            planned_entries_empty: held.is_none() && planned_entries.is_empty(),
            planned_commit_total,
            repo_status: self.repo_status.as_ref(),
            preview: held.map(CommitTicks::preview).or(self.preview.as_ref()),
            // A batch over the threshold was sent off with its box ticked.
            confirmed_large_batch: held.map_or_else(
                || self.is_large_batch_confirmed_now(),
                |ticks| ticks.preview().exceeds_safe_threshold,
            ),
            undo_hold: &self.undo_hold,
            ahead_count: self.repo_status.as_ref().map_or(0, |s| s.ahead_count),
            schedule_expanded: self.schedule_expanded,
            saved_start_hour,
            saved_end_hour,
            saved_template_count: saved_templates.len(),
            schedule_start_text: self.current_schedule_start(),
            schedule_end_text: self.current_schedule_end(),
            schedule_templates_text: self.current_schedule_templates(),
            schedule_templates_editor: &self.schedule_templates_editor,
            on_select_step: Message::SelectStep,
            on_reload_status: Message::ReloadRepoStatus,
            on_generate_preview: Message::GeneratePreview,
            on_toggle_large_batch_confirm: Message::ToggleLargeBatchConfirm,
            on_undo_hold_start: Message::UndoHoldStart,
            on_undo_hold_cancel: Message::CancelAllHolds,
            on_toggle_schedule: Message::ToggleScheduleSettings,
            on_schedule_start_input: Message::ScheduleStartInput,
            on_schedule_end_input: Message::ScheduleEndInput,
            on_schedule_templates_action: Message::ScheduleTemplatesAction,
            on_save_schedule: Message::SaveSchedule,
            stagger: self.stagger(),
            ticks: held,
        }
    }

    /// The draft as it would be committed for the viewed year.
    fn planned_entries(&self) -> Vec<CommitEntryInput> {
        visible_plan_from(
            &self.draft_counts,
            &self.effective_locked_dates(),
            self.year_option,
            self.today,
        )
    }

    /// The draft flow's next step, from the draft, its preview, the guards and the step.
    fn next_action(&self) -> NextAction {
        let has_matching_preview = self.preview.is_some() && self.preview_matches_inputs();
        let (preview_total, exceeds_safe_threshold, safe_threshold) = match self.preview.as_ref() {
            Some(p) if has_matching_preview => (
                u32::try_from(p.total_commits).unwrap_or(u32::MAX),
                p.exceeds_safe_threshold,
                p.threshold,
            ),
            _ => (0, false, SAFE_BATCH_WARNING_THRESHOLD),
        };
        resolve_next_action(NextActionInput {
            planned_commit_total: self.heatmap_grid.total_planned,
            has_matching_preview,
            preview_total,
            exceeds_safe_threshold,
            safe_threshold,
            confirmed_large_batch: self.is_large_batch_confirmed_now(),
            repo_ready: self.repo_ready(),
            status_unconfirmed: self.status_unconfirmed,
            lock_unverified: self.current_lock().lock_unverified,
            ahead_count: self.repo_status.as_ref().map_or(0, |s| s.ahead_count),
            can_push: can_push_now(self.repo_status.as_ref(), self.status_unconfirmed),
        })
    }

    /// The panel under the hero: the lists and tables of `step`. Controls stay in
    /// the inspector.
    fn view_detail_area(&self, step: StepId) -> Element<'_, Message> {
        let stagger = self.stagger();
        let (title, content) = match step {
            StepId::Sync => (
                Some(t!("Chi tiết đồng bộ", "Sync details").to_string()),
                sync_detail(self.step_sync_props()),
            ),
            StepId::Repo => (
                Some(t!("Chi tiết repository", "Repository details").to_string()),
                repo_detail(self.repo_status.as_ref()),
            ),
            StepId::Paint => {
                let entries = self.planned_entries();
                (
                    Some(tf!(
                        "Ô đang tô nháp · {} ngày", entries.len();
                        "Draft · {}", lang::plural(entries.len(), "day")
                    )),
                    draft_list(entries),
                )
            }
            StepId::Commits => {
                let mut content = commits_detail(self.step_commits_props());
                if self.stage_activity() == Some(ActivityKind::Preview) {
                    content.insert(0, preview_skeleton());
                }
                (Some(t!("Danh sách dry-run", "Dry-run list").to_string()), content)
            }
            // The checklist carries its own title.
            StepId::Push => (
                None,
                push_detail(
                    self.repo_status.as_ref(),
                    self.just_pushed,
                    self.anim.reduced_motion,
                ),
            ),
        };

        let title = title.map(|title| {
            text(title)
                .font(theme::type_scale::HEADLINE.font)
                .size(theme::type_scale::HEADLINE.size)
                .color(role::LABEL)
                .into()
        });
        let blocks = column(
            title
                .into_iter()
                .chain(content)
                .enumerate()
                .map(|(block, content)| stagger.block(block, content)),
        )
        .spacing(10)
        .width(Length::Fill);

        scrolling_panel_body(blocks.into()).into()
    }

    fn step_repo_props(&self) -> StepRepoProps<'_, Message> {
        let step2_done = self
            .compute_workflow()
            .steps
            .get(StepId::Repo.index())
            .is_some_and(|s| s.state == StepState::Done);
        StepRepoProps {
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
            stagger: Stagger::from_anim(&self.anim),
        }
    }

    /// The buttons pinned under the inspector for the selected step.
    fn view_action_row(&self) -> Element<'_, Message> {
        let busy = self.session.is_repo_busy();
        let (secondary, primary) = match self.session.selected_step_id {
            StepId::Sync => (None, sync_primary(self.step_sync_props())),
            StepId::Repo => (None, repo_primary(self.step_repo_props())),
            StepId::Paint | StepId::Commits => return draft_action_row(DraftActionProps {
                next_action: self.next_action(),
                selected_step: self.session.selected_step_id,
                busy,
                clear_draft_hold: &self.clear_draft_hold,
                on_clear_draft_hold_start: Message::ClearDraftHoldStart,
                on_clear_draft_hold_cancel: Message::CancelAllHolds,
                on_proceed_to_commits: Message::ProceedToCommitsFromDraft,
                on_back_to_edit_draft: Message::BackToEditDraft,
                on_execute_commits: Message::ExecuteCommits,
                on_go_to_push: Message::SelectStep(StepId::Push),
                on_select_step: Message::SelectStep,
            }),
            StepId::Push => {
                let can_push =
                    can_push_now(self.repo_status.as_ref(), self.status_unconfirmed);
                (
                    None,
                    push_hold_button(
                        &self.action_hold,
                        Message::ActionHoldStart,
                        Message::CancelAllHolds,
                        busy || !can_push,
                    ),
                )
            }
        };
        action_row(secondary, primary)
    }

    /// The right column: the controls of `step` over the selected step's action row.
    fn view_inspector(&self, step: StepId) -> Element<'_, Message> {
        let stagger = self.stagger();

        let (title, help, inner): (_, _, Element<'_, Message>) = match step {
            StepId::Sync => (
                t!("Bước 1 — Đồng bộ GitHub", "Step 1 — Sync GitHub"),
                t!(
                    "Chọn nguồn, tài khoản và năm cần đọc.",
                    "Choose the source, account and year to read."
                ),
                step_sync(self.step_sync_props()),
            ),
            StepId::Repo => (
                t!("Bước 2 — Repo đích & Email", "Step 2 — Target repo & email"),
                t!(
                    "Chọn repo riêng, author local và remote origin.",
                    "Choose a separate repo, its local author and remote origin."
                ),
                step_repo(self.step_repo_props()),
            ),
            StepId::Paint => (
                t!("Bước 3 — Tô & Auto-fill", "Step 3 — Paint & Auto-fill"),
                t!(
                    "Chọn cọ rồi tô trên biểu đồ, hoặc dùng Auto-fill.",
                    "Pick a brush and paint on the graph, or use Auto-fill."
                ),
                step_paint(self.step_paint_props()),
            ),
            StepId::Commits => (
                t!("Bước 4 — Xem trước & kiểm tra", "Step 4 — Preview & check"),
                t!(
                    "Kiểm tra danh sách dry-run trước khi tạo commit cục bộ.",
                    "Check the dry-run list before creating local commits."
                ),
                step_commits(self.step_commits_props()),
            ),
            StepId::Push => (
                t!("Bước 5 — Push lên GitHub", "Step 5 — Push to GitHub"),
                t!(
                    "Giữ nút 1.1 giây để xác nhận push an toàn (không dùng force).",
                    "Hold the button for 1.1 seconds to confirm a safe push (never forced)."
                ),
                step_push(StepPushProps {
                    busy: self.session.is_repo_busy(),
                    status_unconfirmed: self.status_unconfirmed,
                    reloading_status: self.reloading_status,
                    repo_status: self.repo_status.as_ref(),
                    just_pushed: self.just_pushed,
                    last_push_summary: self.last_push_summary.as_ref(),
                    on_select_step: Message::SelectStep,
                    on_refetch_after_push: Message::RefetchAfterPush,
                    on_reload_status: Message::ReloadRepoStatus,
                    stagger,
                }),
            ),
        };

        let active_stage = self.stage_activity();
        let (phase, reduced_motion) = (self.anim.spinner_phase, self.anim.reduced_motion);
        // Opening over the leaving content, the strip would push that content down.
        let strip = active_stage.filter(|_| !(self.strip_waits && self.anim.is_stage_leaving()));
        let inner: Element<'_, Message> =
            with_strip(inner, strip, 10.0, move |&kind, alpha| {
                activity_status_strip(activity_label(kind), phase, reduced_motion, alpha)
            })
            .above()
            .into();

        let mut card_stack = Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(inspector(title, help, stagger.alpha(0), inner, self.view_action_row()));
        if let Some(kind) = active_stage {
            let accent = if kind == ActivityKind::Push {
                role::SUCCESS
            } else {
                role::PRIMARY
            };
            // Inset so the bar stays inside the panel's rounded corners.
            card_stack = card_stack.push(
                container(top_shimmer_bar(
                    self.anim.shimmer_phase,
                    self.anim.reduced_motion,
                    accent,
                ))
                .padding([0.0, radii::PANEL]),
            );
        }

        card_stack.into()
    }

    /// The step held back by the >500 commit guard, until the user confirms the batch.
    fn warning_step(&self) -> Option<StepId> {
        self.preview
            .as_ref()
            .filter(|_| self.preview_matches_inputs())
            .is_some_and(|p| p.exceeds_safe_threshold && !self.is_large_batch_confirmed_now())
            .then_some(StepId::Commits)
    }

    /// The five rows of the sidebar, from the same state the workflow is computed from.
    pub(crate) fn step_rows(&self) -> [StepRow; 5] {
        self.step_rows_of(&self.compute_workflow())
    }

    /// [`Self::step_rows`] for a caller that has the workflow already.
    fn step_rows_of(&self, workflow: &ComputedWorkflow) -> [StepRow; 5] {
        let running = self.session.running_activity();
        let warning_step = self.warning_step();
        StepId::all().map(|id| {
            let step = &workflow.steps[id.index()];
            let visual = node_visual(step, running, self.session.failed_step_id);
            let failed = visual == NodeVisual::Failed;
            let warning = warning_step == Some(id) && visual != NodeVisual::Running;
            let glyph = if failed || warning {
                StepGlyph::Warning
            } else if (self.session.selected_step_id == id && !self.explore.is_open())
                || visual == NodeVisual::Running
            {
                StepGlyph::Active
            } else if visual == NodeVisual::Done {
                StepGlyph::Done
            } else {
                StepGlyph::Number(id.as_u8())
            };
            let trailing = if failed {
                Some(t!("Lỗi", "Error").to_string())
            } else if id == StepId::Sync {
                // Its badge is the username, which the account row shows in full.
                None
            } else {
                step_badge_display(step, visual, warning).filter(|badge| {
                    // "OK" and "✓" say nothing the done mark does not.
                    !(glyph == StepGlyph::Done && matches!(badge.as_str(), "OK" | "✓"))
                })
            };
            StepRow {
                id,
                label: step_label(id),
                glyph,
                trailing,
            }
        })
    }

    /// Which sides of the shell are on screen or on their way there: the steps, and Explore.
    /// Only a change from one to the other needs both, and on the way to Explore only until the
    /// steps are gone.
    fn sides(&self) -> (bool, bool) {
        let (exploring, stage) = (self.explore.is_open(), self.anim.explore_stage());
        (!exploring || stage < STEPS_GONE, exploring || stage > 0.0)
    }

    /// The main panel of Explore.
    fn view_explore(&self) -> Element<'_, Message> {
        glass_panel(self.explore.view(explore::ViewProps {
            still: self.anim.reduced_motion,
            awake: self.active_drawer.is_none()
                && !self.autofill_modal.open
                && !self.boot_screen_up(),
            has_account: authenticated_login(self.account_status.as_ref()).is_some(),
            on_sign_in: Message::SelectStep(StepId::Sync),
            wrap: Message::Explore,
        }))
    }

    /// The hero panel over the detail panel.
    fn view_center_column(&self) -> Element<'_, Message> {
        column![
            glass_panel_fit(self.view_hero()),
            glass_panel(self.view_detail_area(self.shown_step())),
        ]
        .spacing(theme::space::COLUMN_GAP)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    /// Until when a press on the place of a card put away is the rest of a double click.
    fn card_place_shut_until(&self) -> Option<Instant> {
        self.card_put_away.map(|at| at + DOUBLE_CLICK)
    }

    /// The boot screen or the autofill window is up, or still on its way out: no update card.
    fn update_card_covered(&self) -> bool {
        self.boot_screen_up() || self.autofill_modal.open || self.anim.is_modal_visible()
    }

    /// What keeps the update from closing the app now, if anything: a repository operation, or
    /// else an open folder window, under which nothing closes. The card is drawn and its messages
    /// are answered by this one rule.
    fn holds_the_update(&self) -> Option<Hold> {
        if self.session.is_repo_busy() {
            return Some(Hold::Repository);
        }
        self.folder_window_open.then_some(Hold::FolderWindow)
    }

    /// The person cannot have read the card: it is covered, or has not come in far enough. The
    /// rules `view` draws it by.
    fn update_card_unseen(&self) -> bool {
        self.update_card_covered() || !update_card::is_seen(self.anim.update_eased())
    }

    /// The sidebar's way back to the update card: there while the card is closed and it has
    /// something to say, a release or a failure.
    fn update_entry(&self) -> Option<(String, Message)> {
        if self.updates.card_open() {
            return None;
        }
        let label = match (self.updates.offered(), self.updates.phase()) {
            (Some(offer), update::Phase::Downloading { percent }) => {
                let version = offer.version;
                tf!("Đang tải {version} · {percent}%", "Downloading {version} · {percent}%")
            }
            (Some(offer), _) => {
                let version = offer.version;
                tf!("Có bản mới {version}", "Version {version} available")
            }
            // No release is known, only that an update failed: the card has the way out.
            (None, update::Phase::Failed(_)) => {
                t!("Chưa cập nhật được", "The update did not finish").to_string()
            }
            (None, _) => return None,
        };
        Some((label, Message::Update(update::Message::Open)))
    }

    pub fn view(&self) -> Element<'_, Message> {
        motion::set_reduced_motion(self.anim.reduced_motion);
        motion::set_software_gpu(self.software_gpu);
        let target_meta = resolve_target_repo_meta(self.repo_status.as_ref(), &self.repos);
        let is_git_repo = self.repo_status.as_ref().is_some_and(|s| s.is_git_repo);
        let ahead_count = self.repo_status.as_ref().map_or(0, |s| s.ahead_count);
        let repo_chip_tone = self.repo_chip_tone();

        let steps = self.step_rows();
        let exploring = self.explore.is_open();
        let sidebar_props = |below| SidebarProps {
            auth_mode: self.auth_mode,
            account: self.account_status.as_ref(),
            synced_user: self.matched_sync().map(|sync| sync.username.as_str()),
            avatar_handle: self.avatar_handle.as_ref(),
            target_meta: target_meta.clone(),
            is_git_repo,
            repo_chip_tone,
            ahead_count,
            branch: self
                .repo_status
                .as_ref()
                .filter(|status| status.is_git_repo)
                .and_then(|status| status.branch.as_deref()),
            selected_step_id: self.session.selected_step_id,
            active_drawer: self.active_drawer,
            is_syncing: self.sync_loading || self.is_boot_pending(),
            spinner_phase: self.anim.spinner_phase,
            reduced_motion: self.anim.reduced_motion,
            interactive_chips: !self.boot_screen_up(),
            on_toggle_drawer: Message::ToggleDrawer,
            on_select_step: Message::SelectStep,
            steps: steps.clone(),
            handover: Some(&self.handover),
            explore: ExploreEntry {
                selected: exploring,
                on_select: Message::Explore(explore::Message::Enter),
                below,
            },
            on_set_language: Message::SetLanguage,
            update: self.update_entry(),
        };
        let chosen = exploring.then(|| self.explore.chosen(Message::Explore)).flatten();
        let (steps_side, explore_side) = self.sides();
        let shell = shell(ShellProps {
            sidebar: glass_panel(sidebar(sidebar_props(chosen))),
            rail: glass_panel(icon_rail(sidebar_props(None))),
            steps: steps_side.then(|| {
                (self.view_center_column(), glass_panel(self.view_inspector(self.shown_step())))
            }),
            map: explore_side.then(|| self.view_explore()),
            stage: self.anim.explore_stage(),
            exploring,
            scale: self.window_scale,
            surface: self.surface_input(),
        });

        let mut content_stack = Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(shell)
            // Over the panels and under all that covers them. Always there, so that the
            // drawer keeps its place in the stack, and with it its state.
            .push(flight_layer(&self.flights));
        let drawer = drawer_overlay(DrawerOverlayProps {
            // While sliding closed the drawer keeps showing the tab it was closed on.
            active_tab: self.active_drawer.unwrap_or(self.last_drawer_tab),
            selected_step_id: self.session.selected_step_id,
            status: self.repo_status.as_ref(),
            meta: target_meta.clone(),
            account: self.account_status.as_ref(),
            anim: &self.anim,
            is_pushing: self.session.is_pushing(),
            on_select_tab: Message::SelectDrawerTab,
            on_close: Message::CloseDrawer,
            on_toggle_reduced_motion: Message::ToggleReducedMotion,
            motion_background: self.motion_background,
            motion_background_available: !self.software_gpu,
            on_toggle_motion_background: Message::ToggleMotionBackground,
            on_focus_repo: Message::FocusRepoStep,
            on_open_external_url: Message::OpenExternalUrl,
            on_show_licenses: Message::ShowLicenses,
        });
        if let Some(drawer) = drawer {
            content_stack = content_stack.push(drawer);
        }

        let workspace = container(content_stack)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            text_color: Some(role::LABEL),
            ..container::Style::default()
        });

        let mut root = Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(workspace);
        // Each layer keeps its place in the stack whether or not it shows anything: the
        // widgets in the layers after it keep their state.
        let absent = || space::Space::new().width(Length::Fill).height(Length::Fill);
        let open = self.autofill_modal.open;
        if open || self.anim.is_modal_visible() {
            root = root.push(autofill_modal_overlay(AutoFillModalProps {
                state: &self.autofill_modal,
                busy: self.session.is_repo_busy(),
                year_label: &self.year_label_cache,
                preview_plan: if open {
                    self.autofill_preview_cache.as_ref()
                } else {
                    self.autofill_leaving_preview.as_ref()
                },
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
                progress: self.anim.modal_eased(),
                closing: !open,
            }));
        } else {
            root = root.push(absent());
        }
        let card_open = self.updates.card_open();
        let covered = self.update_card_covered();
        let card = !covered && (card_open || self.anim.is_update_visible());
        let held = self.holds_the_update();
        let drawn = card.then(|| {
            let progress = self.anim.update_eased();
            update_card(&self.updates, held, progress, !card_open).map(Message::Update)
        });
        // For a moment after "Hide" and "Later" the card's place takes no press, also when the
        // card has come back there by itself.
        let shut = self.card_place_shut_until().filter(|_| !covered);
        root = root.push(update_card::keep_place(drawn, shut));
        // The wallpaper under it, and the blocked panels, are the shell's (`SurfaceInput`).
        if self.anim.is_boot_splash_visible() {
            root = root.push(boot::boot_screen(
                &self.boot_screen,
                self.anim.boot_splash_eased(),
                self.boot_screen_up(),
            ));
        } else {
            root = root.push(absent());
        }
        // Always there: a toast that has left the stack still has to fade out. The toasts stand
        // at the card's edge of the window, and move aside when they would meet it.
        let measured = card.then(|| update_card::measured(&self.updates, held)).flatten();
        root = root.push(update_card::make_room(
            toast_stack(&self.toasts, Message::DismissToast),
            measured.map(|card| card.map(Message::Update)),
        ));
        crate::widgets::safe_paste::safe_paste(wave_scope(root, &self.waves))
    }
}

#[cfg(test)]
#[allow(dead_code)]
impl App {
    /// As if `ago` had passed since "Hide" or "Later" was pressed, however long the machine
    /// takes until the next press: within a double click the place stays shut for a minute.
    /// `the_place_of_the_card_is_shut_for_a_double_click` holds the length itself.
    pub fn card_put_away_for_test(&mut self, ago: Duration) {
        let now = Instant::now();
        let at = if ago < DOUBLE_CLICK {
            now.checked_add(Duration::from_secs(60))
        } else {
            now.checked_sub(ago)
        };
        self.card_put_away = self.card_put_away.and(at);
    }

    pub fn apply_today_for_test(&mut self, today: NaiveDate) {
        self.apply_today(today);
    }

    pub fn rebuild_heatmap_grid_for_test(&mut self) {
        self.rebuild_heatmap_grid();
        // A draft put in place by a test is one that was there all along.
        self.anim.aim_draft(self.heatmap_grid.total_planned, false);
        self.anim.snap_draft();
    }

    pub fn current_preview_input_key_for_test(&self) -> String {
        self.current_preview_input_key()
    }
}

#[cfg(test)]
#[path = "app_handover_tests.rs"]
mod handover_tests;

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::path::PathBuf;

    use crate::motion::Progress;
    use crate::refresh::RefreshStatus;
    use crate::views::steps::step_repo::unsafe_config_refusal;

    use git_canvas_core::gh_cli::GhService;
    use git_canvas_core::git::unsafe_repo_config_message;
    use git_canvas_core::github::build_http_client;
    use git_canvas_core::models::{ContributionsSource, PlannedCommit};
    use git_canvas_core::storage::{StoragePaths, StorageService};

    /// A storage folder that no other test sees, removed when the test's thread ends: the app
    /// writes the painted days into it.
    fn own_storage_dir() -> PathBuf {
        type Folders = std::cell::RefCell<Vec<tempfile::TempDir>>;
        thread_local!(static FOLDERS: Folders = Default::default());
        let folder = tempfile::tempdir().expect("temp dir");
        let path = folder.path().to_path_buf();
        FOLDERS.with_borrow_mut(|folders| folders.push(folder));
        path
    }

    pub fn test_services() -> Arc<AppServices> {
        let storage_dir = own_storage_dir();
        let storage = StorageService::new(
            StoragePaths {
                config_file: storage_dir.join(".tool-config.json"),
                history_file: storage_dir.join(".tool-history.json"),
                default_repo_path: PathBuf::from(r"C:\ContribFillerTests\default-repo"),
            },
            PathBuf::from(r"C:\ContribFillerTests\app-root"),
            vec![storage_dir],
        );
        Arc::new(AppServices {
            storage,
            gh: GhService::new(),
            http_client: build_http_client().expect("http client"),
            repo_mutex: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    /// Ticks 16 ms frames from the later of the real clock and the app's clock; returns the
    /// time of the last frame. The app's clock may already be ahead of real time after an
    /// earlier run of frames, and a frame older than it is clamped away.
    pub fn tick_frames(app: &mut App, frames: u64) -> Instant {
        let t0 = Instant::now().max(app.fx_now);
        for i in 0..=frames {
            let _ = app.update(Message::AnimationTick(t0 + Duration::from_millis(i * 16)));
        }
        t0 + Duration::from_millis(frames * 16)
    }

    /// The frames of the `ms` after `from`, as a hold needs them (one jump would be a stall), up
    /// to the one that ends the hold.
    pub fn frames_for(app: &mut App, from: Instant, ms: u64) {
        let holds = |app: &App| {
            [&app.clear_draft_hold, &app.undo_hold, &app.action_hold].iter().any(|h| h.is_holding())
        };
        // Frames drawn before may have run ahead of the clock.
        let from = from.max(app.fx_now);
        for at in (50..=ms).step_by(50) {
            let held = holds(app);
            let _ = app.update(Message::AnimationTick(from + Duration::from_millis(at)));
            if held && !holds(app) {
                break;
            }
        }
    }

    /// Pins "today" to 15 June of the current year, so dates a few days back stay
    /// inside the viewed year even when the suite runs on 1-3 January.
    pub fn pin_mid_year(app: &mut App) {
        let mid_year = NaiveDate::from_ymd_opt(app.today.year(), 6, 15).expect("date");
        app.apply_today(mid_year);
    }

    /// A booted app whose startup has finished (config failed, no gh login) and whose
    /// splash has faded out, so nothing animates and the selected step is still Sync.
    pub fn settled_boot_app() -> App {
        let (mut app, _) = App::boot(test_services());
        pin_mid_year(&mut app);
        let _ = app.update(Message::RepoConfigLoaded(Err("io err".to_string())));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(None)));
        tick_frames(&mut app, 25);
        assert!(!app.needs_animation_frames(), "boot settled");
        app
    }

    // ---- the moving glass surface --------------------------------------------------

    fn after(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn the_surface_asks_for_frames_only_while_something_moves() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::ToggleMotionBackground);
        // Drift on and the window focused: the surface wants frames, the app's own ticks do not.
        assert!(app.surface_needs_frames());
        assert!(!app.needs_animation_frames(), "drift is driven by the widget, not by messages");

        let _ = app.update(Message::WindowUnfocused);
        assert!(!app.surface_needs_frames(), "unfocused and settled");
        let _ = app.update(Message::WindowFocused);
        assert!(app.surface_needs_frames());

        let _ = app.update(Message::WindowResized(Size::new(0.0, 0.0)));
        assert!(!app.surface_needs_frames(), "minimised");
        let _ = app.update(Message::WindowResized(Size::new(1360.0, 860.0)));
        assert!(app.surface_needs_frames(), "restored");

        let _ = app.update(Message::ToggleMotionBackground);
        assert!(!app.surface_needs_frames(), "the switch is off and nothing moves");
        let _ = app.update(Message::ToggleMotionBackground);
        assert!(app.surface_needs_frames());

        let _ = app.update(Message::ToggleReducedMotion);
        assert!(!app.surface_needs_frames(), "reduced motion");
        assert!(!app.drift_running());
        let _ = app.update(Message::ToggleReducedMotion);
        assert!(app.surface_needs_frames());
    }

    #[test]
    fn the_background_stands_still_by_default() {
        let app = settled_boot_app();
        assert!(!app.motion_background);
        assert!(!app.drift_running());
        assert!(!app.surface_needs_frames());
    }

    #[test]
    fn the_drift_can_be_switched_on() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::ToggleMotionBackground);
        assert!(app.motion_background);
        assert!(app.drift_running());
        assert!(app.surface_needs_frames());
    }

    #[test]
    fn a_wave_keeps_the_surface_awake_only_while_it_lasts_with_or_without_a_tick() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::WindowUnfocused);
        assert!(!app.surface_needs_frames());
        assert!(app.spawn_wave(Point::new(600.0, 400.0), 1.0));
        let born = app.fx_now;
        assert!(app.surface_needs_frames_at(born + Duration::from_millis(100)), "a wave is moving, focus or not");
        assert!(!app.drift_running());
        // No `AnimationTick` ran, so nothing pruned the wave; it is over all the same.
        assert!(
            !app.surface_needs_frames_at(born + Duration::from_secs(2)),
            "two seconds on, with no tick, the surface sleeps"
        );
    }

    #[test]
    fn a_software_only_answer_stops_every_surface_frame_for_the_session() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::ToggleMotionBackground);
        assert!(app.spawn_wave(Point::new(600.0, 400.0), 1.0));
        let _ = app.update(Message::AdaptersProbed { software_only: true });
        assert!(app.waves.is_empty(), "the wave in flight is dropped");
        assert!(!app.drift_running());
        assert!(!app.surface_needs_frames());
        let input = app.surface_input();
        assert!(!input.awake && !input.drift && !input.pointer_light);
        // Nothing brings it back: not a wave, not the switch, not focus or a restore.
        assert!(!app.spawn_wave(Point::new(600.0, 400.0), 1.0));
        let _ = app.update(Message::ToggleMotionBackground);
        let _ = app.update(Message::ToggleMotionBackground);
        let _ = app.update(Message::WindowFocused);
        let _ = app.update(Message::WindowResized(Size::new(1360.0, 860.0)));
        assert!(!app.surface_needs_frames());
    }

    #[test]
    fn a_real_gpu_answer_changes_nothing() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::ToggleMotionBackground);
        assert!(app.spawn_wave(Point::new(600.0, 400.0), 1.0));
        let _ = app.update(Message::AdaptersProbed { software_only: false });
        assert!(!app.waves.is_empty());
        assert!(app.surface_needs_frames());
        let input = app.surface_input();
        assert!(input.awake && input.drift && input.pointer_light);
        assert!(app.spawn_wave(Point::new(600.0, 400.0), 1.0));
    }

    #[test]
    fn an_explicit_iced_backend_starts_no_adapter_probe() {
        assert_eq!(App::probe_adapters_task(Some("tiny-skia".into())).units(), 0);
        assert_eq!(App::probe_adapters_task(None).units(), 1);
    }

    #[test]
    fn minimising_and_reduced_motion_drop_every_wave_and_none_start_after() {
        let mut app = settled_boot_app();
        app.spawn_wave(Point::new(600.0, 400.0), 1.0);
        assert!(!app.waves.is_empty());
        let _ = app.update(Message::WindowResized(Size::new(0.0, 0.0)));
        assert!(app.waves.is_empty(), "no stale wave waits for the window to return");
        app.spawn_wave(Point::new(600.0, 400.0), 1.0);
        let _ = app.update(Message::WindowResized(Size::new(1360.0, 860.0)));
        assert!(app.waves.is_empty(), "a wave spawned while minimised is not kept");

        let _ = app.update(Message::ToggleReducedMotion);
        app.spawn_wave(Point::new(600.0, 400.0), 1.0);
        assert!(app.waves.is_empty(), "reduced motion refuses waves");
    }

    /// Where the tests' person acts.
    const HERE: Point = Point::new(437.0, 291.0);

    /// `message` as a widget at `HERE` would send it.
    fn act(app: &mut App, message: Message) {
        motion::note_action(HERE);
        let _ = app.update(message);
    }

    /// The waves started as (origin, strength), oldest first.
    fn waves_of(app: &App) -> Vec<(Point, f32)> {
        app.waves.spawned()
    }

    /// The waves of one action alone: the field and its rate limit start over before it.
    fn waves_after(app: &mut App, message: Message) -> Vec<(Point, f32)> {
        app.waves = WaveField::new();
        act(app, message);
        waves_of(app)
    }

    fn editable_dates(app: &App, count: usize) -> Vec<String> {
        let dates: Vec<String> = app
            .heatmap_grid
            .weeks
            .iter()
            .flatten()
            .filter(|c| c.in_range && !c.locked && !c.is_future)
            .take(count)
            .map(|c| c.date.clone())
            .collect();
        assert_eq!(dates.len(), count);
        dates
    }

    #[test]
    fn a_painted_cell_starts_one_full_wave_from_where_it_is() {
        let mut app = settled_boot_app();
        let dates = editable_dates(&app, 2);
        for (date, origin) in dates.iter().zip([PaintOrigin::Press, PaintOrigin::Keyboard]) {
            let waves = waves_after(&mut app, Message::HeatmapPaint(date.clone(), origin));
            assert_eq!(waves, vec![(HERE, 1.0)], "{origin:?}: one wave, none for the step it moved to");
        }
        // Erasing starts none.
        assert!(waves_after(&mut app, Message::HeatmapErase(dates[0].clone())).is_empty());
    }

    #[test]
    fn dragging_over_50_cells_paints_them_all_with_at_most_three_waves_a_second() {
        let mut app = settled_boot_app();
        let dates = editable_dates(&app, 52);
        let started = Instant::now();
        for date in &dates[..50] {
            act(&mut app, Message::HeatmapPaint(date.clone(), PaintOrigin::Drag));
        }
        assert!(dates[..50].iter().all(|d| app.draft_counts.contains_key(d)), "no paint dropped");
        let waves = waves_of(&app);
        // One per third of a second at most, and never a fourth inside one second.
        let allowed = 1 + (started.elapsed().as_millis() / STROKE_GAP.as_millis()) as usize;
        assert!(!waves.is_empty() && waves.len() <= allowed, "{waves:?} in {:?}", started.elapsed());
        assert!(waves.iter().all(|w| *w == (HERE, 0.55)), "{waves:?}");
        // A third of a second on there is room for the next one, and no queue of old ones.
        app.links.stroke = Instant::now().checked_sub(STROKE_GAP);
        let before = waves.len();
        act(&mut app, Message::HeatmapPaint(dates[50].clone(), PaintOrigin::Drag));
        act(&mut app, Message::HeatmapPaint(dates[51].clone(), PaintOrigin::Drag));
        assert_eq!(waves_of(&app).len(), before + 1);
    }

    #[test]
    fn a_wheel_adjust_starts_a_stroke_wave_under_the_same_limit() {
        let mut app = settled_boot_app();
        let date = editable_dates(&app, 1).remove(0);
        app.links.stroke = None;
        assert_eq!(waves_after(&mut app, Message::HeatmapAdjustCell(date.clone(), 1)), vec![(HERE, 0.55)]);
        // The next notch comes at once: no second wave.
        act(&mut app, Message::HeatmapAdjustCell(date, 1));
        assert_eq!(waves_of(&app).len(), 1);
    }

    #[test]
    fn steps_drawer_and_modal_start_035_and_a_press_015() {
        let mut app = synced_ready_app();
        app.waves = WaveField::new();
        for (message, strength) in [
            (Message::SelectStep(StepId::Commits), 0.35),
            (Message::SelectStep(StepId::Commits), 0.15),
            (Message::ToggleDrawer(DrawerTab::Repo), 0.35),
            (Message::SelectDrawerTab(DrawerTab::Guide), 0.15),
            (Message::CloseDrawer, 0.35),
            (Message::OpenAutoFillModal, 0.35),
            (Message::CloseAutoFillModal, 0.35),
            (Message::SetBrushCount(3), 0.15),
            (Message::ToggleMotionBackground, 0.15),
        ] {
            let name = format!("{message:?}");
            assert_eq!(waves_after(&mut app, message), vec![(HERE, strength)], "{name}");
        }
    }

    #[test]
    fn what_no_widget_placed_starts_no_wave_but_an_overlay_from_its_edge() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SetBrushCount(3));
        let _ = app.update(Message::SelectStep(StepId::Paint));
        assert!(app.waves.is_empty());
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        app.waves = WaveField::new();
        let _ = app.update(Message::EscapePressed);
        let edge = Point::new(app.window_size.width - DRAWER_WIDTH_PX, app.window_size.height / 2.0);
        assert_eq!(waves_of(&app), vec![(edge, 0.35)]);
        app.waves = WaveField::new();
        let _ = app.update(Message::EscapePressed);
        assert!(app.waves.is_empty(), "Escape with nothing open");
        // Neither a message of the machine's nor one that comes along with a press (the heatmap
        // letting go of the focus) takes the person's place.
        motion::note_action(HERE);
        let _ = app.update(Message::WindowFocused);
        let _ = app.update(Message::HeatmapBlur);
        let _ = app.update(Message::HeatmapFocusDate("2026-01-05".to_string()));
        assert!(app.waves.is_empty());
        let _ = app.update(Message::SetBrushCount(2));
        assert_eq!(waves_of(&app), vec![(HERE, 0.15)]);
    }

    #[test]
    fn no_wave_in_reduced_motion_or_minimised() {
        for quiet in [Message::ToggleReducedMotion, Message::WindowResized(Size::new(0.0, 0.0))] {
            let mut app = settled_boot_app();
            let date = editable_dates(&app, 1).remove(0);
            let _ = app.update(quiet);
            act(&mut app, Message::HeatmapPaint(date, PaintOrigin::Press));
            act(&mut app, Message::SelectStep(StepId::Sync));
            act(&mut app, Message::ToggleDrawer(DrawerTab::Guide));
            assert!(app.waves.is_empty());
        }
    }

    #[test]
    fn a_hold_starts_its_wave_only_when_it_is_done_and_a_push_that_went_through_a_full_one() {
        let mut app = synced_ready_app();
        app.repo_status = Some(sample_repo_status_for_app(2));
        app.waves = WaveField::new();
        act(&mut app, Message::ActionHoldStart);
        assert!(app.action_hold.is_holding() && app.waves.is_empty(), "nothing has happened yet");
        let _ = app.update(Message::CancelAllHolds);
        assert!(app.waves.is_empty(), "let go early");

        act(&mut app, Message::ActionHoldStart);
        frames_for(&mut app, Instant::now(), 1150);
        assert_eq!(app.session.running_activity(), Some(ActivityKind::Push));
        assert_eq!(waves_of(&app), vec![(HERE, 0.15)]);

        app.waves = WaveField::new();
        let _ = app.update(Message::PushCompleted(Ok(PushRepoResponse {
            pushed_branch: "main".to_string(),
            pushed_commit_count: 2,
            remote_repo_label: None,
            status: sample_repo_status_for_app(0),
        })));
        assert_eq!(waves_of(&app), vec![(HERE, 1.0)], "from the push button");

        app.waves = WaveField::new();
        app.session.activity_start(ActivityKind::Push);
        let _ = app.update(Message::PushCompleted(Err("rejected".to_string())));
        assert!(app.waves.is_empty(), "a failed push starts none");
    }

    #[test]
    fn the_surface_input_follows_the_app_state() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::ToggleMotionBackground);
        let input = app.surface_input();
        assert!(input.awake && input.drift && input.pointer_light);
        let _ = app.update(Message::ToggleReducedMotion);
        let input = app.surface_input();
        assert!(!input.awake && !input.drift && !input.pointer_light);
        let _ = app.update(Message::ToggleReducedMotion);
        let _ = app.update(Message::WindowUnfocused);
        let input = app.surface_input();
        assert!(!input.drift && input.pointer_light, "unfocused: no drift, the light still follows");
    }

    #[test]
    fn window_size_is_tracked_and_waves_reach_the_far_corner() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::WindowResized(Size::new(1120.0, 720.0)));
        assert_eq!(app.window_size, Size::new(1120.0, 720.0));
        app.spawn_wave(Point::new(0.0, 0.0), 1.0);
        let far = (1120.0_f32.hypot(720.0)) + 100.0;
        let mut reached = 0.0_f32;
        let t0 = Instant::now();
        for ms in (0..950).step_by(10) {
            reached = reached.max(app.waves.waves(after(t0, ms)).map(|w| w.front).fold(0.0, f32::max));
        }
        assert!(reached > far - 1.0, "front {reached} against the corner {far}");
    }

    #[test]
    fn window_plan_keeps_defaults_on_1080p() {
        let p = window_plan(Some(Size::new(1920.0, 1080.0)));
        assert_eq!(p.size, Size::new(1360.0, 860.0));
        assert_eq!(p.min_size, Size::new(1120.0, 720.0));
    }

    #[test]
    fn window_plan_clamps_on_1366x768() {
        let p = window_plan(Some(Size::new(1366.0, 768.0)));
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(near(p.size.width, 1229.4) && near(p.size.height, 672.0));
        assert!(near(p.min_size.width, 1120.0) && near(p.min_size.height, 672.0));
    }

    #[test]
    fn window_plan_reserves_title_bar_and_taskbar_on_1280x720() {
        let p = window_plan(Some(Size::new(1280.0, 720.0)));
        assert_eq!(p.size, Size::new(1152.0, 624.0));
        assert_eq!(p.min_size, Size::new(1120.0, 624.0));
    }

    #[test]
    fn window_position_centres_the_framed_window_above_the_taskbar() {
        let p = window_position(Size::new(1280.0, 720.0), Size::new(1152.0, 624.0));
        assert_eq!(p, Point::new(64.0, 8.5));
    }

    #[test]
    fn window_position_never_goes_above_the_screen_top() {
        let p = window_position(Size::new(1366.0, 700.0), Size::new(1229.0, 640.0));
        assert_eq!(p, Point::new(68.5, 0.0));
    }

    #[test]
    fn window_opens_centred_above_the_taskbar_on_1080p() {
        let size = window_plan(None).size;
        let monitor = Size::new(1920.0, 1080.0);
        let p = initial_window_position(size, monitor);
        assert_eq!(p, Point::new(280.0, 70.5));
        assert!(p.y + TITLE_BAR_HEIGHT + size.height <= monitor.height - TASKBAR_HEIGHT);
    }

    #[test]
    fn window_opens_on_screen_even_when_it_is_larger_than_the_monitor() {
        let p = initial_window_position(window_plan(None).size, Size::new(1280.0, 720.0));
        assert_eq!(p, Point::ORIGIN);
    }

    #[test]
    fn window_plan_without_monitor_uses_defaults() {
        assert_eq!(window_plan(None).size, Size::new(1360.0, 860.0));
    }

    #[test]
    fn boot_queries_the_monitor_alongside_the_startup_loads() {
        let (_, task) = App::boot(test_services());
        let probe = App::probe_adapters_task(std::env::var_os("ICED_BACKEND")).units();
        assert_eq!(task.units(), 4 + probe, "config, account, repos, monitor and the adapters");
    }

    #[test]
    fn monitor_measurement_refits_the_window_only_when_it_is_too_small() {
        let (mut app, _) = App::boot(test_services());
        let large = app.update(Message::MonitorMeasured(Some(Size::new(1920.0, 1080.0))));
        assert_eq!(large.units(), 0, "defaults already fit");
        let unknown = app.update(Message::MonitorMeasured(None));
        assert_eq!(unknown.units(), 0, "no monitor, keep the defaults");
        let small = app.update(Message::MonitorMeasured(Some(Size::new(1366.0, 768.0))));
        assert!(small.units() > 0, "window is resized to fit");
    }

    #[test]
    fn boot_animates_splash_and_settles_to_zero_idle_frames() {
        let (mut app, _) = App::boot(test_services());
        assert!(app.is_boot_pending());
        assert!(app.anim.is_boot_splash_visible());
        assert!(app.needs_animation_frames());

        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
            r"C:\ContribFillerTests\default-repo",
            0,
        ))));
        assert!(app.is_boot_pending(), "still waiting on the gh account");
        let _ = app.update(Message::AccountStatusLoaded(gh_account(None)));
        tick_frames(&mut app, 25);

        assert!(!app.is_boot_pending());
        assert!(!app.anim.is_boot_splash_visible());
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn boot_splash_dismisses_even_when_config_load_fails() {
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::RepoConfigLoaded(Err("io err".to_string())));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(None)));
        assert!(app.boot_splash_dismissed);
        assert_eq!(app.anim.boot_splash_target, 0.0);
        assert_eq!(app.config_error.as_deref(), Some("io err"));
    }

    #[test]
    fn boot_splash_waits_for_the_boot_fetch() {
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
            r"C:\ContribFillerTests\default-repo",
            0,
        ))));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("me"))));
        assert!(app.boot_fetch_dispatched && app.sync_loading);
        assert!(app.is_boot_pending());
        assert!(!app.boot_splash_dismissed);

        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[]))));
        assert!(!app.is_boot_pending());
        assert!(app.boot_splash_dismissed);
        assert_eq!(app.anim.boot_splash_target, 0.0);
    }

    /// Config and repo bound, "octocat" synced for the viewed year, so the lock is verified.
    /// Startup has settled (no gh login) and the splash has faded out.
    pub fn synced_ready_app() -> App {
        let (mut app, _) = App::boot(test_services());
        pin_mid_year(&mut app);
        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
            r"C:\ContribFillerTests\default-repo",
            0,
        ))));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(None)));
        tick_frames(&mut app, 25);
        assert!(!app.is_boot_pending(), "boot settled");
        let _ = app.update(Message::SetAuthMode(AuthMode::Public));
        app.sync_username_input = "octocat".to_string();
        app.sync_result = Some(sample_sync("octocat", &[]));
        app.rebuild_heatmap_grid();
        assert!(!app.current_lock().lock_unverified);
        app
    }

    #[test]
    fn proceed_to_commits_switches_step_and_starts_preview() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SelectStep(StepId::Push));
        tick_frames(&mut app, 80);
        assert!(!app.anim.is_stage_staggering());
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));

        let date = app.today.format("%Y-%m-%d").to_string();
        let _ = app.update(Message::HeatmapPaint(date, PaintOrigin::Press));
        let _ = app.update(Message::ProceedToCommitsFromDraft);

        assert_eq!(app.session.selected_step_id, StepId::Commits);
        assert!(app.anim.is_stage_staggering());
        assert_eq!(app.session.running_activity(), Some(ActivityKind::Preview));
        assert!(!app.heatmap_focus_active);
        assert_eq!(app.active_drawer, None);
        assert_eq!(app.anim.drawer.target(), 0.0);

        // A preview that still matches the draft is not regenerated.
        let _ = app.update(Message::PreviewCompleted(Ok(sample_preview_with_commit())));
        assert!(app.preview.is_some());
        let _ = app.update(Message::ProceedToCommitsFromDraft);
        assert_eq!(app.session.running_activity(), None);
    }

    #[test]
    fn back_to_edit_draft_clears_preview_preserves_draft_and_slides_backward() {
        let mut app = synced_ready_app();
        let date = app.today.format("%Y-%m-%d").to_string();
        let _ = app.update(Message::HeatmapPaint(date, PaintOrigin::Press));
        let planned_before = app.heatmap_grid.total_planned;
        assert!(planned_before > 0);

        let _ = app.update(Message::ProceedToCommitsFromDraft);
        let _ = app.update(Message::PreviewCompleted(Ok(sample_preview_with_commit())));
        assert_eq!(app.session.selected_step_id, StepId::Commits);
        assert!(app.preview.is_some());
        tick_frames(&mut app, 50);

        let _ = app.update(Message::BackToEditDraft);
        assert!(app.preview.is_none());
        assert_eq!(app.heatmap_grid.total_planned, planned_before);
        assert_eq!(app.session.selected_step_id, StepId::Paint);
        assert_eq!(app.session.direction, Direction::Backward);
        assert!(app.heatmap_focus_active);
    }

    // ---- the step change -----------------------------------------------------------

    /// A settled app on Sync, whose body has controls to click.
    fn app_on_sync() -> App {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SetAuthMode(AuthMode::Public));
        app
    }

    #[test]
    fn the_action_row_is_the_new_steps_at_once() {
        let mut app = app_on_step4_with_commits_ahead();
        let _ = app.update(Message::SelectStep(StepId::Push));
        assert_eq!(app.shown_step(), StepId::Commits, "step 4 is still leaving");
        assert!(action_row_messages(&app).contains("ActionHoldStart"));
    }

    #[test]
    fn old_content_takes_no_click() {
        let mut app = app_on_sync();
        assert!(!inspector_body_clicks(&app).is_empty(), "the Sync body has controls");

        let _ = app.update(Message::SelectStep(StepId::Repo));
        assert_eq!(app.shown_step(), StepId::Sync);
        let clicks = inspector_body_clicks(&app);
        assert!(clicks.is_empty(), "{clicks:?}");

        tick_frames(&mut app, 6);
        assert_eq!(app.shown_step(), StepId::Repo);
        assert!(!inspector_body_clicks(&app).is_empty(), "what arrives takes input at once");
    }

    #[test]
    fn after_the_change_no_frames() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SelectStep(StepId::Paint));
        assert!(app.needs_animation_frames());
        tick_frames(&mut app, 80);
        assert!(!app.anim.is_stage_staggering() && !app.needs_animation_frames());
        assert_eq!(app.shown_step(), StepId::Paint);
    }

    #[test]
    fn the_height_of_the_click_reaches_the_change() {
        let mut app = settled_boot_app();
        motion::note_action(Point::new(60.0, 400.0));
        let _ = app.update(Message::SelectStep(StepId::Repo));
        tick_frames(&mut app, 6);
        // A block at 300 starts (400 - 300) * 0.1 px lower.
        let rise = app.anim.stage_block(0).y.at(300.0);
        assert!((rise - 10.0).abs() < 0.5, "{rise}");
    }

    #[test]
    fn a_resize_or_minimise_mid_change_lands_on_the_new_step() {
        let mut app = settled_boot_app();
        let same = app.window_size;
        let _ = app.update(Message::SelectStep(StepId::Repo));
        let _ = app.update(Message::WindowResized(same));
        assert!(app.anim.is_stage_staggering(), "nothing changed size");
        for size in [Size::new(1200.0, 800.0), Size::ZERO] {
            let _ = app.update(Message::SelectStep(StepId::Paint));
            let _ = app.update(Message::SelectStep(StepId::Repo));
            let _ = app.update(Message::WindowResized(size));
            assert!(!app.anim.is_stage_staggering(), "{size:?}");
            assert_eq!(app.shown_step(), StepId::Repo);
        }
        // Nothing starts while the window is minimised.
        let _ = app.update(Message::SelectStep(StepId::Sync));
        assert!(!app.anim.is_stage_staggering());
    }

    #[test]
    fn with_nothing_of_the_old_step_wanted_the_new_one_arrives_at_once() {
        // Coming from Explore, which covers the steps.
        let mut app = settled_boot_app();
        let _ = app.update(Message::Explore(explore::Message::Enter));
        assert!(app.explore.is_open());
        tick_frames(&mut app, 80);
        let _ = app.update(Message::SelectStep(StepId::Repo));
        assert_eq!(app.shown_step(), StepId::Repo);
        assert!(app.anim.is_stage_staggering(), "the blocks still arrive");

        // Sent to a field, which has to be there to take the keys.
        tick_frames(&mut app, 80);
        let _ = app.update(Message::SelectStep(StepId::Sync));
        tick_frames(&mut app, 80);
        let _ = app.update(Message::FocusRepoStep(RepoFocusTarget::Origin));
        assert_eq!(app.shown_step(), StepId::Repo);
    }

    fn enter_explore(app: &mut App) {
        let _ = app.update(Message::Explore(explore::Message::Enter));
        assert!(app.explore.is_open());
    }

    /// Explore on its way in, with some of the steps still on screen.
    fn opening_explore() -> App {
        let mut app = settled_boot_app();
        enter_explore(&mut app);
        tick_frames(&mut app, 5);
        let stage = app.anim.explore_stage();
        assert!(stage > 0.0 && stage < STEPS_GONE, "{stage}");
        app
    }

    const STEPS_ONLY: (bool, bool) = (true, false);
    const EXPLORE_ONLY: (bool, bool) = (false, true);

    #[test]
    fn at_rest_only_one_side_is_built() {
        let mut app = settled_boot_app();
        assert_eq!(app.sides(), STEPS_ONLY);
        enter_explore(&mut app);
        assert_eq!(app.sides(), (true, true), "both, for the first frame of the change");
        tick_frames(&mut app, 5);
        assert_eq!(app.sides(), (true, true));
        tick_frames(&mut app, 80);
        assert_eq!(app.sides(), EXPLORE_ONLY);
        let _ = app.update(Message::SelectStep(StepId::Repo));
        assert_eq!(app.sides(), (true, true));
        tick_frames(&mut app, 80);
        assert_eq!(app.sides(), STEPS_ONLY);
    }

    #[test]
    fn on_the_way_to_explore_the_steps_are_built_only_while_they_are_seen() {
        let mut app = opening_explore();
        let (mut now, mut without) = (app.fx_now, 0);
        for _ in 0..80 {
            now += Duration::from_millis(16);
            let _ = app.update(Message::AnimationTick(now));
            let gone = app.anim.explore_stage() >= STEPS_GONE;
            assert_eq!(app.sides(), (!gone, true));
            without += usize::from(gone && app.anim.explore_stage() < 1.0);
        }
        assert!(without > 10, "{without}");

        // Turned round where they are gone, they are there from the first frame.
        let mut app = opening_explore();
        for _ in 0..60 {
            if app.anim.explore_stage() >= STEPS_GONE {
                break;
            }
            tick_frames(&mut app, 1);
        }
        assert_eq!(app.sides(), EXPLORE_ONLY);
        let _ = app.update(Message::SelectStep(StepId::Repo));
        assert_eq!(app.sides(), (true, true));
    }

    #[test]
    fn work_that_runs_under_explore_keeps_its_spinner_turning() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        enter_explore(&mut app);
        tick_frames(&mut app, 80);
        assert_eq!(app.sides(), EXPLORE_ONLY);
        let phase = app.anim.spinner_phase;
        tick_frames(&mut app, 5);
        assert_ne!(app.anim.spinner_phase, phase);
    }

    #[test]
    fn the_drawer_over_explore_keeps_its_own_motion() {
        let mut app = settled_boot_app();
        enter_explore(&mut app);
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Repo));
        tick_frames(&mut app, 80);
        assert!(app.anim.is_drawer_visible() && !app.anim.is_active());
        app.anim.set_repo_counters(400, 30);
        app.anim.trigger_push_glow();
        tick_frames(&mut app, 3);
        assert!(app.anim.commits_display() < 400 && app.anim.is_active());
        tick_frames(&mut app, 200);
        assert_eq!(app.anim.commits_display(), 400);
        assert!(!app.anim.is_active());
    }

    #[test]
    fn after_the_change_to_explore_or_back_no_frames() {
        let mut app = settled_boot_app();
        assert!(!app.needs_animation_frames());
        enter_explore(&mut app);
        assert!(app.needs_animation_frames());
        tick_frames(&mut app, 80);
        assert!(!app.needs_animation_frames(), "Explore rests");
        let _ = app.update(Message::SelectStep(StepId::Repo));
        assert!(app.needs_animation_frames());
        tick_frames(&mut app, 120);
        assert!(!app.needs_animation_frames(), "the steps rest");
    }

    #[test]
    fn a_step_and_explore_again_turn_round_from_where_things_are() {
        let mut app = opening_explore();
        let there = app.anim.explore_stage();
        let _ = app.update(Message::SelectStep(StepId::Repo));
        assert!(!app.explore.is_open());
        assert_eq!(app.anim.explore_stage(), there);
        tick_frames(&mut app, 3);
        let there = app.anim.explore_stage();
        assert!(there > 0.0);
        enter_explore(&mut app);
        assert_eq!(app.anim.explore_stage(), there);
        tick_frames(&mut app, 80);
        assert_eq!(app.anim.explore_stage(), 1.0);
        assert_eq!(app.sides(), EXPLORE_ONLY);
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn a_step_change_goes_on_until_explore_covers_the_steps() {
        for frames_before in [2, 9] {
            let mut app = settled_boot_app();
            let _ = app.update(Message::SelectStep(StepId::Repo));
            let mut now = tick_frames(&mut app, frames_before);
            let blocks = |app: &App| [0, 1, 2].map(|index| app.anim.stage_block(index));
            let before = blocks(&app);
            enter_explore(&mut app);
            assert_eq!(blocks(&app), before, "nothing jumps after {frames_before} frames");

            let (mut drawn, mut last) = (0, before);
            for _ in 0..60 {
                now += Duration::from_millis(16);
                let _ = app.update(Message::AnimationTick(now));
                if app.anim.explore_stage() >= STEPS_GONE {
                    break;
                }
                assert!(app.anim.is_stage_staggering());
                assert_ne!(blocks(&app), last, "it moves on while it is seen");
                last = blocks(&app);
                drawn += 1;
            }
            assert!(drawn > 2, "{drawn}");
            assert!(!app.anim.is_stage_staggering(), "it lands once nobody sees it");
            assert_eq!(app.shown_step(), StepId::Repo);
            assert!(app.anim.explore_stage() < 1.0, "Explore still has its way to go");
        }
    }

    /// Step 4 with a long dry run, whose commits are being made.
    fn app_making_many_commits() -> App {
        let mut app = app_on_step4_with_commits_ahead();
        // The end of the boot screen, which goes to the step to do next.
        let _ = app.update(Message::AccountStatusLoaded(gh_account(None)));
        app.session.selected_step_id = StepId::Commits;
        app.preview_request_key = Some(app.current_preview_input_key());
        app.preview = Some(long_preview());
        app.session.activity_start(ActivityKind::Execute);
        app
    }

    #[test]
    fn commits_done_under_explore_leave_nothing_moving_and_push_at_its_top() {
        crate::theme::register_bundled_fonts_for_test();
        // So low that step 5 has something to scroll too.
        let window = Size::new(1360.0, 420.0);
        let mut app = app_making_many_commits();
        tick_frames(&mut app, 80);
        let mut tree = iced::advanced::widget::Tree::empty();
        let mut run = |app: &App, operations| {
            run_on_view_in(window, app, &mut tree, operations, DETAIL_SCROLL_ID)
        };
        let scroll = iced::widget::operation::scroll_to(
            DETAIL_SCROLL_ID,
            iced::widget::scrollable::AbsoluteOffset { x: None, y: Some(60.0) },
        );
        let read = run(&app, widget_operations(scroll)).expect("step 4 is on screen");
        assert_eq!(read.2, 60.0);

        enter_explore(&mut app);
        tick_frames(&mut app, 80);
        assert!(run(&app, Vec::new()).is_none(), "Explore covers the steps");
        let done = Message::ExecuteCommitsCompleted(Ok(sample_execute_response()));
        let task = app.update(done);
        run(&app, widget_operations(task));
        assert_eq!(app.shown_step(), StepId::Push);
        assert!(!app.anim.is_active() && !app.needs_animation_frames(), "nobody sees the change");

        let task = app.update(Message::SelectStep(StepId::Push));
        let (viewport, content, offset) =
            run(&app, widget_operations(task)).expect("step 5 is on screen");
        assert!(content > viewport + 60.0, "nothing to scroll: {content} in {viewport}");
        assert_eq!(offset, 0.0, "step 5 opens part-way down");

        // The wish was for that one time.
        tick_frames(&mut app, 80);
        let task = app.update(Message::SelectStep(StepId::Push));
        assert!(widget_operations(task).is_empty());
    }

    #[test]
    fn a_step_change_as_explore_leaves_shows_nothing_of_the_old_step() {
        let mut app = settled_boot_app();
        enter_explore(&mut app);
        tick_frames(&mut app, 80);
        let _ = app.update(Message::SelectStep(StepId::Sync));
        tick_frames(&mut app, 2);
        assert!(app.anim.explore_stage() >= STEPS_GONE);
        // Not a click on a step: a stroke, a reply and the like.
        app.show_step(StepId::Repo);
        assert_eq!(app.shown_step(), StepId::Repo);
    }

    #[test]
    fn resize_mid_way_lands() {
        // Across the width at which the rail becomes the sidebar, and back out again.
        for (open, width) in [(true, 1100.0), (true, 1900.0), (false, 1100.0), (false, 1900.0)] {
            let mut app = opening_explore();
            if !open {
                let _ = app.update(Message::SelectStep(StepId::Repo));
            }
            let _ = app.update(Message::WindowResized(Size::new(width, 800.0)));
            assert_eq!(app.sides(), if open { EXPLORE_ONLY } else { STEPS_ONLY });
            assert!(!app.anim.is_active());
        }
    }

    #[test]
    fn reduced_motion_mid_way_lands() {
        let mut app = opening_explore();
        let _ = app.update(Message::ToggleReducedMotion);
        assert_eq!(app.sides(), EXPLORE_ONLY);
        assert!(!app.anim.is_active());
        let _ = app.update(Message::SelectStep(StepId::Repo));
        assert_eq!(app.sides(), STEPS_ONLY);
    }

    #[test]
    fn minimising_or_losing_the_gpu_mid_way_lands() {
        for event in [
            Message::WindowResized(Size::ZERO),
            Message::AdaptersProbed { software_only: true },
        ] {
            let mut app = opening_explore();
            let _ = app.update(event);
            assert_eq!(app.sides(), EXPLORE_ONLY);
            assert!(!app.needs_animation_frames());
        }
        let mut app = settled_boot_app();
        let _ = app.update(Message::WindowResized(Size::ZERO));
        enter_explore(&mut app);
        assert_eq!(app.sides(), EXPLORE_ONLY, "nobody sees the way of a minimised window");
    }

    #[test]
    fn a_software_adapter_leaves_only_the_slide() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::AdaptersProbed { software_only: true });
        let _ = app.update(Message::SelectStep(StepId::Repo));
        assert_eq!(app.shown_step(), StepId::Repo);
        assert!(app.anim.is_stage_staggering() && !app.anim.is_stage_leaving());
    }

    /// The first two frames of a change that is started long after `t0`.
    fn frames_long_after(app: &mut App, t0: Instant) {
        for ms in [5000, 5016] {
            let _ = app.update(Message::AnimationTick(t0 + Duration::from_millis(ms)));
        }
    }

    #[test]
    fn a_change_after_one_cut_short_still_plays() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SelectStep(StepId::Repo));
        let t0 = tick_frames(&mut app, 6);
        let _ = app.update(Message::WindowResized(Size::new(1200.0, 800.0)));
        let _ = app.update(Message::SelectStep(StepId::Paint));
        // The time between the two clicks is no part of the change.
        frames_long_after(&mut app, t0);
        assert!(app.anim.is_stage_leaving());
    }

    #[test]
    fn a_change_after_a_reply_stopped_the_frames_still_plays() {
        let mut app = settled_boot_app();
        app.session.activity_start(ActivityKind::Repo);
        let t0 = tick_frames(&mut app, 6);
        let _ = app.update(Message::RepoConfigUpdated(Err("no".to_string())));
        // An error stays on screen and asks for no ticks.
        assert!(!app.needs_animation_frames() && !app.needs_toast_expiry_ticks());
        let _ = app.update(Message::SelectStep(StepId::Repo));
        frames_long_after(&mut app, t0);
        assert!(app.anim.is_stage_leaving());
    }

    /// What a first frame of the window draws inside `place`.
    fn drawn_in(app: &App, place: iced::Rectangle) -> Vec<[u8; 3]> {
        let size = DEFAULT_WINDOW_SIZE;
        let shot = crate::widgets::test_rig::Rig::new(size.width, size.height).frame(0, app.view());
        let columns = place.x as u32..(place.x + place.width) as u32;
        (place.y as u32..(place.y + place.height) as u32)
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .map(|(x, y)| shot.pixel(x, y))
            .collect()
    }

    /// Step 4 with a preview on screen, past the boot screen, which would cover all of it.
    fn step4_past_boot() -> App {
        let mut app = app_on_step4_with_commits_ahead();
        let _ = app.update(Message::AccountStatusLoaded(gh_account(None)));
        tick_frames(&mut app, 25);
        app.session.selected_step_id = StepId::Commits;
        app.preview = Some(sample_preview_with_commit());
        app
    }

    /// Makes `change` on step 4 and checks the window's next frame after it: the controls of
    /// step `title`, and step 4's list gone from where its title stood. A leaving block takes no
    /// part in `operate`, so only the pixels say whether the list is still drawn.
    fn assert_nothing_of_step_4(app: &mut App, title: &str, change: impl FnOnce(&mut App)) {
        let dry_run = window_texts(app)
            .into_iter()
            .find(|(_, text)| text == "Danh sách dry-run")
            .expect("step 4 is on screen")
            .0;
        let before = drawn_in(app, dry_run);
        change(app);
        let texts = window_texts(app);
        let has = |label: &str| texts.iter().any(|(_, text)| text == label);
        assert!(has(title), "{texts:?}");
        assert!(!has("Bước 4 — Xem trước & kiểm tra"), "{texts:?}");
        assert!(drawn_in(app, dry_run) != before, "step 4's list is still drawn");
    }

    #[test]
    fn back_to_the_draft_shows_nothing_of_step_4() {
        let mut app = step4_past_boot();
        assert_nothing_of_step_4(&mut app, "Bước 3 — Tô & Auto-fill", |app| {
            let _ = app.update(Message::BackToEditDraft);
        });
    }

    #[test]
    fn after_the_commits_nothing_of_step_4_is_shown() {
        let mut app = step4_past_boot();
        app.session.activity_start(ActivityKind::Execute);
        assert_nothing_of_step_4(&mut app, "Bước 5 — Push lên GitHub", |app| {
            let _ = app.update(Message::ExecuteCommitsCompleted(Ok(sample_execute_response())));
            // Past the ticks and the leaving of step 4.
            let _ = app.update(Message::EndCommitTicks);
            tick_frames(app, 8);
        });
    }

    /// The inspector's texts after the frame at `at`, on a widget tree that lives on in `cache`.
    fn inspector_frame(
        app: &App,
        cache: &mut iced_runtime::user_interface::Cache,
        renderer: &mut iced::Renderer,
        at: Instant,
    ) -> Vec<(iced::Rectangle, String)> {
        let mut ui = iced_runtime::UserInterface::build(
            app.view_inspector(app.shown_step()),
            Size::new(320.0, 900.0),
            std::mem::take(cache),
            renderer,
        );
        let _ = ui.update(
            &[iced::Event::Window(iced::window::Event::RedrawRequested(at))],
            iced::mouse::Cursor::Unavailable,
            renderer,
            &mut iced::advanced::clipboard::Null,
            &mut Vec::new(),
        );
        let mut texts = Texts::default();
        ui.operate(renderer, &mut texts);
        *cache = ui.into_cache();
        texts.0
    }

    fn shows(texts: &[(iced::Rectangle, String)], label: &str) -> bool {
        texts.iter().any(|(_, text)| text == label)
    }

    #[test]
    fn a_strip_that_comes_up_with_the_change_waits_for_the_new_content() {
        let mut app = synced_ready_app();
        let day = days_ago(&app, 3);
        let _ = app.update(Message::HeatmapPaint(day, PaintOrigin::Press));
        let _ = app.update(Message::SelectStep(StepId::Paint));
        let t0 = tick_frames(&mut app, 80);
        let label = activity_label(ActivityKind::Preview);
        let (mut cache, mut renderer) = (Default::default(), headless_renderer());
        let _ = inspector_frame(&app, &mut cache, &mut renderer, t0);

        let _ = app.update(Message::ProceedToCommitsFromDraft);
        assert_eq!(app.stage_activity(), Some(ActivityKind::Preview));
        assert!(app.anim.is_stage_leaving());
        // Over the leaving content it would push that content down.
        let texts = inspector_frame(&app, &mut cache, &mut renderer, t0 + Duration::from_millis(16));
        assert!(!shows(&texts, label), "{texts:?}");

        tick_frames(&mut app, 6);
        assert_eq!(app.shown_step(), StepId::Commits);
        let texts = inspector_frame(&app, &mut cache, &mut renderer, t0 + Duration::from_millis(96));
        assert!(shows(&texts, label), "{texts:?}");
    }

    #[test]
    fn a_strip_already_up_stays_while_the_old_content_leaves() {
        let mut app = settled_boot_app();
        app.session.activity_start(ActivityKind::Repo);
        let _ = app.update(Message::SelectStep(StepId::Repo));
        assert!(app.anim.is_stage_leaving());
        let (mut cache, mut renderer) = (Default::default(), headless_renderer());
        let texts = inspector_frame(&app, &mut cache, &mut renderer, Instant::now());
        assert!(shows(&texts, activity_label(ActivityKind::Repo)), "{texts:?}");
    }

    #[test]
    fn a_forced_software_backend_counts_as_no_gpu() {
        let forced = |value: &str| App::forces_software(Some(value.as_ref()));
        assert!(forced("tiny-skia") && forced("tiny_skia,wgpu"));
        assert!(!forced("wgpu") && !forced("wgpu,tiny-skia"));
        assert!(!App::forces_software(None));
    }

    #[test]
    fn proceed_to_commits_warns_without_preview_when_lock_unverified() {
        let mut app = settled_boot_app();
        assert!(app.only_empty_cells);
        assert!(app.sync_result.is_none());
        let date = app.today.format("%Y-%m-%d").to_string();
        let _ = app.update(Message::HeatmapPaint(date, PaintOrigin::Press));
        assert!(!app.toasts.has_active());

        let _ = app.update(Message::ProceedToCommitsFromDraft);

        assert_eq!(app.session.selected_step_id, StepId::Commits);
        assert_eq!(app.session.running_activity(), None);
        assert!(app.toasts.has_active(), "lock warning toast");
    }

    #[test]
    fn toggle_drawer_opens_switches_tabs_and_closes_to_idle() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Repo));
        assert_eq!(app.active_drawer, Some(DrawerTab::Repo));
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        assert_eq!(app.active_drawer, Some(DrawerTab::Guide));
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        assert_eq!(app.active_drawer, None);
        assert!(app.needs_animation_frames());

        tick_frames(&mut app, 50);
        assert!(!app.anim.is_drawer_visible());
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn step3_tiles_report_draft_stats() {
        let (mut app, _) = App::boot(test_services());
        app.only_empty_cells = false;
        // A fixed mid-year day, so both painted days sit inside the viewed year.
        app.year_option = YearOption::Specific(2026);
        app.apply_today(NaiveDate::from_ymd_opt(2026, 6, 15).expect("date"));
        let _ = app.update(Message::SetBrushCount(4));
        let _ = app.update(Message::HeatmapPaint(
            "2026-06-14".to_string(),
            PaintOrigin::Press,
        ));
        let _ = app.update(Message::SetBrushCount(9));
        let _ = app.update(Message::HeatmapPaint(
            "2026-06-15".to_string(),
            PaintOrigin::Press,
        ));

        let props = app.step_paint_props();
        assert_eq!(
            (
                props.planned_commit_total,
                props.planned_day_count,
                props.max_cell_count
            ),
            (13, 2, 9)
        );
    }

    #[test]
    fn running_preview_shows_strip_but_sync_does_not() {
        let (mut app, _) = App::boot(test_services());
        assert!(app.stage_activity().is_none());
        app.session.activity_start(ActivityKind::Sync);
        assert!(app.stage_activity().is_none(), "sync has the heatmap overlay instead");
        app.session.activity_start(ActivityKind::Preview);
        assert_eq!(app.stage_activity(), Some(ActivityKind::Preview));
    }

    #[test]
    fn closing_the_modal_keeps_it_drawn_until_it_is_gone() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SelectStep(StepId::Paint));
        tick_frames(&mut app, 50);
        let _ = app.update(Message::OpenAutoFillModal);
        assert!(app.needs_animation_frames());
        assert!(app.anim.modal_eased() < 1.0);
        tick_frames(&mut app, 45);
        assert_eq!(app.anim.modal_eased(), 1.0);

        let _ = app.update(Message::CloseAutoFillModal);
        assert!(!app.autofill_modal.open);
        assert!(app.anim.is_modal_visible(), "still drawn");
        assert!(app.autofill_leaving_preview.is_some(), "it leaves with its preview");
        assert!(app.needs_animation_frames());
        tick_frames(&mut app, 45);
        assert!(!app.anim.is_modal_visible());
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn selecting_step_activates_frames_and_settles_to_idle() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SelectStep(StepId::Paint));
        assert!(app.needs_animation_frames());

        let t0 = Instant::now().max(app.fx_now);
        for i in 0..=80 {
            let _ = app.update(Message::AnimationTick(t0 + Duration::from_millis(i * 16)));
        }
        assert!(!app.needs_animation_frames());
        assert_eq!(app.session.selected_step_id, StepId::Paint);
    }

    #[test]
    fn selecting_same_step_does_not_start_transition() {
        let mut app = settled_boot_app();
        assert_eq!(app.session.selected_step_id, StepId::Sync);
        let _ = app.update(Message::SelectStep(StepId::Sync));
        assert!(!app.needs_animation_frames());
        assert!(!app.anim.is_stage_staggering());
    }

    #[test]
    fn sticky_error_toast_does_not_keep_frames_running() {
        let mut app = settled_boot_app();
        app.toasts
            .push(ToastKind::Error, "push failed".to_string(), Instant::now());
        assert!(app.toasts.has_active());
        assert!(!app.needs_animation_frames());
        assert!(!app.needs_toast_expiry_ticks());
    }

    #[test]
    fn hold_confirm_and_toast_expiry_activate_and_settles_to_idle() {
        let mut app = settled_boot_app();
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
        frames_for(&mut app, t0, 1150);
        assert!(!app.action_hold.is_holding());
        assert!(app.toasts.has_active());
        assert!(app.needs_toast_expiry_ticks() && !app.needs_animation_frames());

        // Advance past 3.5s toast lifetime and 1s glow
        let _ = app.update(Message::AnimationTick(t0 + Duration::from_millis(5000)));
        assert!(!app.toasts.has_active());
        assert!(!app.anim.is_active());
        assert!(!app.needs_toast_expiry_ticks());
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn avatar_decode_downscales_oversized_preserves_small_and_rejects_invalid() {
        let big_rgba = vec![0x44u8; 100 * 80 * 4];
        let big_png = encode_rgba_png(100, 80, &big_rgba);
        let decoded_big = decode_and_downscale_avatar(&big_png).expect("downscale oversized avatar");
        assert_eq!(decoded_big.width, AVATAR_MAX_DIM);
        assert_eq!(decoded_big.height, AVATAR_MAX_DIM);
        assert_eq!(decoded_big.rgba.len(), (AVATAR_MAX_DIM * AVATAR_MAX_DIM * 4) as usize);

        let small_rgba = vec![0x55u8; 24 * 18 * 4];
        let small_png = encode_rgba_png(24, 18, &small_rgba);
        let decoded_small = decode_and_downscale_avatar(&small_png).expect("preserve small avatar");
        assert_eq!(decoded_small.width, 24);
        assert_eq!(decoded_small.height, 18);
        assert_eq!(decoded_small.rgba.len(), 24 * 18 * 4);

        let wide_rgba = vec![0x66u8; 200 * 50 * 4];
        let wide_png = encode_rgba_png(200, 50, &wide_rgba);
        let decoded_wide = decode_and_downscale_avatar(&wide_png).expect("downscale 200x50 avatar");
        assert_eq!(decoded_wide.width, AVATAR_MAX_DIM);
        assert_eq!(decoded_wide.height, AVATAR_MAX_DIM);

        let huge_png = encode_rgba_png(5000, 1, &vec![0x77u8; 5000 * 4]);
        assert!(
            decode_and_downscale_avatar(&huge_png).is_err(),
            "dimensions above MAX_AVATAR_DECODE_DIM must be rejected"
        );
        let extreme_strip_png = encode_rgba_png(4096, 1, &vec![0x88u8; 4096 * 4]);
        assert!(
            decode_and_downscale_avatar(&extreme_strip_png).is_err(),
            "extreme aspect ratio strip must be rejected before resize_to_fill"
        );

        assert!(decode_and_downscale_avatar(&[]).is_err());
        assert!(decode_and_downscale_avatar(b"not-an-image").is_err());

        let mut app = settled_boot_app();
        let _ = app.update(Message::AvatarDecoded(
            "https://avatars.githubusercontent.com/u/1".to_string(),
            Err("bad payload".to_string()),
        ));
        assert!(app.avatar_handle.is_none());
        assert!(app.avatar_url_loaded.is_none());

        let _ = app.update(Message::AvatarDecoded(
            "https://avatars.githubusercontent.com/u/1".to_string(),
            Ok(decoded_big),
        ));
        assert!(app.avatar_handle.is_some());
        assert_eq!(
            app.avatar_url_loaded.as_deref(),
            Some("https://avatars.githubusercontent.com/u/1")
        );
    }

    #[test]
    fn heatmap_blur_and_non_heatmap_actions_clear_focus() {
        let (mut app, _) = App::boot(test_services());
        assert!(!app.heatmap_focus_active);

        let _ = app.update(Message::HeatmapFocusDate("2026-05-01".to_string()));
        assert!(app.heatmap_focus_active);

        let _ = app.update(Message::HeatmapBlur);
        assert!(!app.heatmap_focus_active);

        let _ = app.update(Message::HeatmapPaint(
            "2026-05-02".to_string(),
            PaintOrigin::Press,
        ));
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
    fn toggle_drawer_opens_switches_tabs_and_closes() {
        let (mut app, _) = App::boot(test_services());
        assert_eq!(app.active_drawer, None);
        assert_eq!(app.last_drawer_tab, DrawerTab::Repo);

        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        assert_eq!(app.active_drawer, Some(DrawerTab::Guide));
        assert_eq!(app.last_drawer_tab, DrawerTab::Guide);
        assert_eq!(app.anim.drawer.target(), 1.0);

        // Another tab while open switches content and slides it backward (toward Repo).
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Repo));
        assert_eq!(app.active_drawer, Some(DrawerTab::Repo));
        assert_eq!(app.last_drawer_tab, DrawerTab::Repo);
        assert_eq!(app.anim.drawer.target(), 1.0);
        assert!(app.anim.drawer_content_offset_px() < 0.0);

        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        assert!(app.anim.drawer_content_offset_px() > 0.0);

        // The open tab's own chip closes the drawer and keeps the last tab.
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        assert_eq!(app.active_drawer, None);
        assert_eq!(app.last_drawer_tab, DrawerTab::Guide);
        assert_eq!(app.anim.drawer.target(), 0.0);

        let _ = app.update(Message::ToggleDrawer(DrawerTab::Repo));
        let _ = app.update(Message::CloseDrawer);
        assert_eq!(app.active_drawer, None);
        assert_eq!(app.anim.drawer.target(), 0.0);
    }

    #[test]
    fn open_drawer_covers_the_sidebar_and_its_tabs_still_switch() {
        use crate::views::guide_zone::overlay_harness;

        let mut app = settled_boot_app();
        // Reduced motion snaps the drawer fully open without animation ticks.
        let _ = app.update(Message::ToggleReducedMotion);
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Repo));
        assert!(app.anim.is_drawer_visible());

        let size = iced::Size::new(1360.0, 900.0);
        // The drawer layer now spans the window: a sidebar click lands on its scrim.
        let sidebar = overlay_harness::grid(12..244, 12..300);
        let messages = overlay_harness::click_each(app.view(), size, sidebar);
        assert!(!messages.is_empty());
        assert!(
            messages.iter().all(|m| matches!(m, Message::CloseDrawer)),
            "got {messages:?}"
        );

        let tabs = overlay_harness::grid(900..1360, 0..60);
        let messages = overlay_harness::click_each(app.view(), size, tabs);
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Message::SelectDrawerTab(DrawerTab::Guide))),
            "got {messages:?}"
        );
    }

    /// A double click on the dark area beside a closing layer: the second press lands where
    /// the workspace's heatmap is, while the layer is still drawn almost whole.
    fn double_click_beside_a_layer(open: Message, close: Message, layer: fn(&mut App) -> &mut Progress) {
        use crate::views::guide_zone::overlay_harness;
        use iced::mouse::Button::Left;

        let size = iced::Size::new(1360.0, 900.0);
        let mut app = settled_boot_app();
        let _ = app.update(Message::SelectStep(StepId::Paint));
        tick_frames(&mut app, 60);
        let cell = overlay_harness::grid(270..390, 100..700)
            .into_iter()
            .find(|at| {
                let messages = overlay_harness::press(app.view(), size, *at, Left);
                matches!(messages[..], [Message::HeatmapPaint(..)])
            })
            .expect("a heatmap cell left of the layers");
        // Without a fetched repo, auto-fill refuses to open over "only empty cells".
        app.only_empty_cells = false;
        let _ = app.update(open);
        layer(&mut app).snap(); // all the way in

        let first = overlay_harness::click_each(app.view(), size, [cell]);
        assert_eq!(format!("{first:?}"), format!("[{close:?}]"));
        let _ = app.update(close);
        let second = overlay_harness::click_each(app.view(), size, [cell]);
        assert!(second.is_empty(), "swallowed by the closing layer: {second:?}");

        // Gone: the same point paints at once.
        layer(&mut app).snap(); // all the way out
        let after = overlay_harness::press(app.view(), size, cell, Left);
        assert!(matches!(after[..], [Message::HeatmapPaint(..)]), "{after:?}");
    }

    #[test]
    fn a_double_click_that_closes_the_drawer_paints_nothing() {
        double_click_beside_a_layer(
            Message::ToggleDrawer(DrawerTab::Guide),
            Message::CloseDrawer,
            |app| &mut app.anim.drawer,
        );
    }

    #[test]
    fn a_double_click_that_closes_the_modal_paints_nothing() {
        double_click_beside_a_layer(
            Message::OpenAutoFillModal,
            Message::CloseAutoFillModal,
            |app| &mut app.anim.modal,
        );
    }

    #[test]
    fn rail_keeps_both_drawers_reachable_below_1280() {
        use crate::views::guide_zone::overlay_harness;

        let app = settled_boot_app();
        let rail = overlay_harness::grid(12..76, 12..708);
        let messages =
            overlay_harness::click_each(app.view(), iced::Size::new(1120.0, 720.0), rail);
        for tab in [DrawerTab::Repo, DrawerTab::Guide] {
            assert!(
                messages
                    .iter()
                    .any(|m| matches!(m, Message::ToggleDrawer(t) if *t == tab)),
                "{tab:?} unreachable: {messages:?}"
            );
        }
    }

    #[test]
    fn boot_splash_blocks_the_workspace_until_dismissed() {
        use crate::views::guide_zone::overlay_harness;

        let size = iced::Size::new(1360.0, 900.0);
        let sidebar = || overlay_harness::grid(12..244, 12..888);
        let (mut app, _) = App::boot(test_services());
        let messages = overlay_harness::click_each(app.view(), size, sidebar());
        assert!(messages.is_empty(), "clicks reached the workspace: {messages:?}");

        let _ = app.update(Message::RepoConfigLoaded(Err("io err".to_string())));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(None)));
        tick_frames(&mut app, 25);
        let messages = overlay_harness::click_each(app.view(), size, sidebar());
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Message::ToggleDrawer(DrawerTab::Repo))),
            "got {messages:?}"
        );
    }

    #[test]
    fn drawer_tabs_switch_but_never_close_or_open_the_drawer() {
        let (mut app, _) = App::boot(test_services());

        // A closed drawer stays closed.
        let _ = app.update(Message::SelectDrawerTab(DrawerTab::Guide));
        assert_eq!(app.active_drawer, None);
        assert_eq!(app.anim.drawer.target(), 0.0);

        let _ = app.update(Message::ToggleDrawer(DrawerTab::Repo));
        let _ = app.update(Message::SelectDrawerTab(DrawerTab::Repo));
        assert_eq!(app.active_drawer, Some(DrawerTab::Repo));
        assert_eq!(app.anim.drawer.target(), 1.0);
        assert_eq!(app.anim.drawer_content_offset_px(), 0.0);

        let _ = app.update(Message::SelectDrawerTab(DrawerTab::Guide));
        assert_eq!(app.active_drawer, Some(DrawerTab::Guide));
        assert_eq!(app.last_drawer_tab, DrawerTab::Guide);
        assert_eq!(app.anim.drawer.target(), 1.0);
        assert!(app.anim.drawer_content_offset_px() > 0.0);
    }

    #[test]
    fn drawer_closes_on_focus_repo_step_and_escape() {
        let (mut app, _) = App::boot(test_services());

        // FocusRepoStep closes the drawer BEFORE jumping to Step 2 and auto-expands origin editor
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Repo));
        assert_eq!(app.active_drawer, Some(DrawerTab::Repo));
        assert!(!app.editing_origin);
        let _ = app.update(Message::FocusRepoStep(RepoFocusTarget::Origin));
        assert_eq!(app.active_drawer, None);
        assert_eq!(app.anim.drawer.target(), 0.0);
        assert!(app.editing_origin);
        assert_eq!(app.session.selected_step_id, StepId::Repo);
        assert_eq!(
            app.session.repo_focus.map(|f| f.target),
            Some(RepoFocusTarget::Origin)
        );

        // Escape closes open drawer and cancels any active holds
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        let _ = app.update(Message::ActionHoldStart);
        assert_eq!(app.active_drawer, Some(DrawerTab::Guide));
        assert!(app.action_hold.is_holding());
        let _ = app.update(Message::EscapePressed);
        assert_eq!(app.active_drawer, None);
        assert_eq!(app.anim.drawer.target(), 0.0);
        assert!(!app.action_hold.is_holding());
    }

    #[test]
    fn reduced_motion_message_flips_the_setting() {
        let (mut app, _) = App::boot(test_services());
        assert!(!app.anim.reduced_motion);
        let _ = app.update(Message::ToggleReducedMotion);
        assert!(app.anim.reduced_motion);
        let _ = app.update(Message::ToggleReducedMotion);
        assert!(!app.anim.reduced_motion);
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
            year: chrono::Local::now().year().to_string(),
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
        assert!(
            app.autofill_preview_cache.is_none(),
            "closing modal via ApplyAutoFill must drop autofill_preview_cache"
        );
    }

    #[test]
    fn apply_autofill_rejects_when_lock_unverified() {
        let (mut app, _) = App::boot(test_services());
        app.only_empty_cells = true;
        app.sync_username_input = "octocat".to_string();
        app.sync_result = None;
        app.autofill_modal = default_modal_state(app.year_option, app.today);
        app.autofill_modal.density_percent = "100".to_string();

        let _ = app.update(Message::ApplyAutoFill);
        assert!(app.draft_counts.is_empty());
        assert!(app.autofill_modal.open);
        assert!(app.toasts.has_active());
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
        let _ = app.update(Message::HeatmapPaint(date.clone(), PaintOrigin::Press));
        assert_eq!(app.draft_counts.get(&date).copied(), Some(4));

        let t0 = Instant::now();
        app.clear_draft_hold.start(t0);
        frames_for(&mut app, t0, 500);
        assert!(app.clear_draft_hold.is_holding() && !app.draft_counts.is_empty());
        frames_for(&mut app, t0, 950);
        assert!(app.draft_counts.is_empty());
        assert_eq!(app.heatmap_grid.total_planned, 0);
    }

    pub fn sample_repo_status_for_app(ahead_count: u32) -> RepoStatus {
        RepoStatus {
            repo_path: r"C:\ContribFillerTests\default-repo".to_string(),
            exists: true,
            is_git_repo: true,
            branch: Some("main".to_string()),
            is_detached_head: false,
            head_sha: Some("bbb".to_string()),
            author_name: "Octo".to_string(),
            author_email: "octo@example.com".to_string(),
            remote_url: Some("https://github.com/octo/repo.git".to_string()),
            remote_repo_label: Some("octo/repo".to_string()),
            ahead_count,
            behind_count: 0,
            has_upstream: true,
            is_working_tree_clean: true,
            tracked_file_count: 0,
            total_commit_count: ahead_count,
            unsafe_config_key: None,
            latest_batch: None,
        }
    }

    pub fn sample_preview_for_app() -> PreviewResponse {
        PreviewResponse {
            total_commits: 2,
            exceeds_safe_threshold: false,
            threshold: 500,
            commits: Vec::new(),
        }
    }

    pub fn sample_repo_status_for_path(repo_path: &str, ahead_count: u32) -> RepoStatus {
        RepoStatus {
            repo_path: repo_path.to_string(),
            ..sample_repo_status_for_app(ahead_count)
        }
    }

    pub fn sample_config_and_status(repo_path: &str, ahead_count: u32) -> ConfigAndStatusResponse {
        ConfigAndStatusResponse {
            config: ToolConfig {
                repo_path: repo_path.to_string(),
                github_username: "octocat".to_string(),
                start_hour: 9,
                end_hour: 22,
                message_templates: vec!["chore: log ({date})".to_string()],
            },
            status: sample_repo_status_for_path(repo_path, ahead_count),
        }
    }

    #[test]
    fn execute_commits_error_sets_status_unconfirmed_clears_preview_and_reload_recovers() {
        let (mut app, _) = App::boot(test_services());
        app.session.select_step(StepId::Commits);
        app.preview = Some(sample_preview_for_app());
        app.confirmed_large_batch = Some(("k".to_string(), 2));
        app.session.activity_start(ActivityKind::Execute);

        let _ = app.update(Message::ExecuteCommitsCompleted(Err("git error".to_string())));
        assert!(app.status_unconfirmed);
        assert!(app.reloading_status);
        assert!(app.preview.is_none());
        assert!(app.confirmed_large_batch.is_none());
        assert!(app.toasts.has_active());
        assert_eq!(app.session.failed_step_id, Some(StepId::Commits));
        let first_seq = app.reload_seq;

        // Failed reload MUST preserve status_unconfirmed = true and clear reloading_status
        let _ = app.update(Message::ReloadRepoStatusCompleted {
            seq: first_seq,
            target_repo: app.bound_repo_path().to_string(),
            result: Err("still broken".to_string()),
        });
        assert!(app.status_unconfirmed);
        assert!(!app.reloading_status);

        // User retries reload and succeeds -> clears status_unconfirmed
        let _ = app.update(Message::ReloadRepoStatus);
        assert!(app.reloading_status);
        let second_seq = app.reload_seq;
        let reloaded = sample_repo_status_for_app(1);
        let _ = app.update(Message::ReloadRepoStatusCompleted {
            seq: second_seq,
            target_repo: app.bound_repo_path().to_string(),
            result: Ok(reloaded.clone()),
        });
        assert!(!app.status_unconfirmed);
        assert!(!app.reloading_status);
        assert_eq!(app.repo_status, Some(reloaded));
    }

    #[test]
    fn failed_mutation_sets_status_unconfirmed_and_repo_config_updated_clears_and_cancels_reload() {
        let repo_a = r"C:\ContribFillerTests\repo-a";
        let repo_b = r"C:\ContribFillerTests\repo-b";
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
            repo_a, 1,
        ))));
        assert!(!app.status_unconfirmed);

        // Failed Execute sets status_unconfirmed + starts reload; switching to repo_b clears both
        app.session.activity_start(ActivityKind::Execute);
        let _ = app.update(Message::ExecuteCommitsCompleted(Err("execute fail".to_string())));
        assert!(app.status_unconfirmed);
        assert!(app.reloading_status);
        let stale_seq_a = app.reload_seq;

        app.session.activity_start(ActivityKind::Repo);
        let resp_b = sample_config_and_status(repo_b, 4);
        let _ = app.update(Message::RepoConfigUpdated(Ok(resp_b.clone())));
        assert!(!app.status_unconfirmed);
        assert!(!app.reloading_status);
        assert!(app.reload_target_repo.is_none());
        assert!(app.reload_seq > stale_seq_a);
        assert_eq!(app.repo_status, Some(resp_b.status));

        // Failed Undo on repo_b sets status_unconfirmed + starts reload; re-binding repo_b clears both
        app.session.activity_start(ActivityKind::Undo);
        let _ = app.update(Message::UndoCommitsCompleted(Err("undo fail".to_string())));
        assert!(app.status_unconfirmed);
        assert!(app.reloading_status);
        let stale_seq_b = app.reload_seq;

        app.session.activity_start(ActivityKind::Repo);
        let resp_b_reinit = sample_config_and_status(repo_b, 0);
        let _ = app.update(Message::RepoConfigUpdated(Ok(resp_b_reinit.clone())));
        assert!(!app.status_unconfirmed);
        assert!(!app.reloading_status);
        assert!(app.reload_target_repo.is_none());
        assert!(app.reload_seq > stale_seq_b);
        assert_eq!(app.repo_status, Some(resp_b_reinit.status));
    }

    #[test]
    fn stale_reload_from_repo_a_after_switching_to_repo_b_is_ignored() {
        let repo_a = r"C:\ContribFillerTests\repo-a";
        let repo_b = r"C:\ContribFillerTests\repo-b";
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
            repo_a, 1,
        ))));

        // Start in-flight reload on repo_a via failed execute
        app.session.activity_start(ActivityKind::Execute);
        let _ = app.update(Message::ExecuteCommitsCompleted(Err("git error".to_string())));
        let stale_seq_a = app.reload_seq;
        assert!(app.status_unconfirmed);
        assert!(app.reloading_status);

        // Switch to repo_b before repo_a reload completes
        app.session.activity_start(ActivityKind::Repo);
        let resp_b = sample_config_and_status(repo_b, 7);
        let _ = app.update(Message::RepoConfigUpdated(Ok(resp_b.clone())));
        assert!(!app.status_unconfirmed);
        assert!(!app.reloading_status);
        assert_eq!(app.repo_status, Some(resp_b.status.clone()));

        // Late Ok(repo_a_status) from repo_a MUST be ignored cleanly
        let stale_a_status = sample_repo_status_for_path(repo_a, 99);
        let _ = app.update(Message::ReloadRepoStatusCompleted {
            seq: stale_seq_a,
            target_repo: repo_a.to_string(),
            result: Ok(stale_a_status),
        });
        assert_eq!(app.repo_status, Some(resp_b.status.clone()));
        assert!(!app.status_unconfirmed);
        assert!(!app.reloading_status);

        // Even if repo_b now starts its own reload, late Ok/Err from repo_a MUST NOT touch repo_b
        app.session.activity_start(ActivityKind::Undo);
        let _ = app.update(Message::UndoCommitsCompleted(Err("repo b error".to_string())));
        let seq_b = app.reload_seq;
        assert!(app.status_unconfirmed);
        assert!(app.reloading_status);

        let _ = app.update(Message::ReloadRepoStatusCompleted {
            seq: stale_seq_a,
            target_repo: repo_a.to_string(),
            result: Ok(sample_repo_status_for_path(repo_a, 42)),
        });
        let _ = app.update(Message::ReloadRepoStatusCompleted {
            seq: stale_seq_a,
            target_repo: repo_a.to_string(),
            result: Err("late repo a failure".to_string()),
        });
        assert!(app.status_unconfirmed);
        assert!(app.reloading_status);
        assert_eq!(app.repo_status, Some(resp_b.status));

        // Active repo_b reload still completes normally
        let reloaded_b = sample_repo_status_for_path(repo_b, 5);
        let _ = app.update(Message::ReloadRepoStatusCompleted {
            seq: seq_b,
            target_repo: repo_b.to_string(),
            result: Ok(reloaded_b.clone()),
        });
        assert!(!app.status_unconfirmed);
        assert!(!app.reloading_status);
        assert_eq!(app.repo_status, Some(reloaded_b));
    }

    #[test]
    fn initial_repo_config_loaded_invalidates_pre_config_preview() {
        let (mut app, _) = App::boot(test_services());
        assert!(app.saved_config.is_none());
        app.preview = Some(sample_preview_for_app());
        app.confirmed_large_batch = Some(("k".to_string(), 2));

        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
            r"C:\ContribFillerTests\default-repo",
            0,
        ))));
        assert!(app.preview.is_none());
        assert!(app.confirmed_large_batch.is_none());
    }

    #[test]
    fn execute_commits_ok_advances_step_4_to_5_and_clears_draft_and_preview() {
        let (mut app, _) = App::boot(test_services());
        app.session.select_step(StepId::Commits);
        app.draft_counts.insert("2026-01-10".to_string(), 2);
        app.executing_counts.insert("2026-01-10".to_string(), 2);
        app.preview = Some(sample_preview_for_app());
        app.just_pushed = true;
        app.session.activity_start(ActivityKind::Execute);

        let batch = BatchRecord {
            id: "b1".to_string(),
            repo_path: r"C:\ContribFillerTests\default-repo".to_string(),
            branch_name: "main".to_string(),
            before_head_sha: Some("aaa".to_string()),
            after_head_sha: "bbb".to_string(),
            commit_count: 2,
            created_at: "2026-01-10T10:00:00Z".to_string(),
            first_date: "2026-01-10".to_string(),
            last_date: "2026-01-10".to_string(),
        };
        let status = sample_repo_status_for_app(2);

        let _ = app.update(Message::ExecuteCommitsCompleted(Ok(ExecuteResponse {
            batch: batch.clone(),
            status: status.clone(),
        })));
        assert!(app.draft_counts.is_empty());
        assert!(app.preview.is_none());
        assert!(!app.just_pushed);
        assert_eq!(app.last_created_batch, Some(batch));
        assert_eq!(app.repo_status, Some(status));
        assert_eq!(app.session.selected_step_id, StepId::Push);
        // Step 4 stays for the ticks of its commits, then hands over: step 5 comes from the right.
        assert_eq!(app.shown_step(), StepId::Commits);
        let _ = app.update(Message::EndCommitTicks);
        tick_frames(&mut app, 8);
        assert_eq!(app.shown_step(), StepId::Push);
        assert!(app.anim.stage_block(0).x > 0.0);
    }

    #[test]
    fn a_second_press_does_not_open_a_second_folder_window() {
        let (mut app, _) = App::boot(test_services());
        app.config_loaded = true;

        assert_eq!(app.update(Message::PickRepoFolder).units(), 1);
        assert_eq!(app.update(Message::PickRepoFolder).units(), 0, "the first is still open");

        // Closed without a choice, with one, or with a folder the app refuses: it opens again.
        for (path, error) in [(None, None), (Some("D:/log".to_string()), None), (None, Some("x".to_string()))] {
            let _ = app.update(Message::FolderPicked(PickFolderResponse { path, error }));
            assert_eq!(app.update(Message::PickRepoFolder).units(), 1);
        }
        assert_eq!(app.repo_path_draft.as_deref(), Some("D:/log"));
    }

    #[test]
    fn save_schedule_tracks_activity_on_step_4_and_clears_focus() {
        let (mut app, _) = App::boot(test_services());
        app.config_loaded = true;
        app.preview = Some(sample_preview_for_app());
        app.heatmap_focus_active = true;

        let _ = app.update(Message::ToggleScheduleSettings);
        assert!(app.schedule_expanded);
        assert!(!app.heatmap_focus_active);

        let _ = app.update(Message::ScheduleStartInput("10".to_string()));
        let _ = app.update(Message::ScheduleEndInput("18".to_string()));
        let _ = app.update(Message::SaveSchedule);

        assert_eq!(app.session.running_activity(), Some(ActivityKind::Schedule));
        assert_eq!(
            git_canvas_core::workflow::activity_step(ActivityKind::Schedule),
            StepId::Commits
        );

        let saved_cfg = ToolConfig {
            repo_path: r"C:\ContribFillerTests\default-repo".to_string(),
            github_username: "octocat".to_string(),
            start_hour: 10,
            end_hour: 18,
            message_templates: vec!["chore: log ({date})".to_string()],
        };
        let _ = app.update(Message::ScheduleSaved(Ok(ConfigAndStatusResponse {
            config: saved_cfg,
            status: sample_repo_status_for_app(0),
        })));
        assert_eq!(app.session.running_activity(), None);
        assert!(app.schedule_start_draft.is_none());
        assert!(app.preview.is_none());
    }

    pub fn sample_preview_with_commit() -> PreviewResponse {
        PreviewResponse {
            total_commits: 1,
            commits: vec![PlannedCommit {
                date: "2026-01-10".to_string(),
                iso_timestamp: "2026-01-10T10:00:00+07:00".to_string(),
                unix_seconds: 1_768_014_000,
                tz_offset_no_colon: "+0700".to_string(),
                message: "chore: log (2026-01-10)".to_string(),
            }],
            ..sample_preview_for_app()
        }
    }

    pub fn sample_execute_response() -> ExecuteResponse {
        ExecuteResponse {
            batch: BatchRecord {
                id: "b1".to_string(),
                repo_path: r"C:\ContribFillerTests\default-repo".to_string(),
                branch_name: "main".to_string(),
                before_head_sha: Some("aaa".to_string()),
                after_head_sha: "bbb".to_string(),
                commit_count: 1,
                created_at: "2026-01-10T10:00:00Z".to_string(),
                first_date: "2026-01-10".to_string(),
                last_date: "2026-01-10".to_string(),
            },
            status: sample_repo_status_for_app(1),
        }
    }

    pub fn sample_sync(username: &str, days: &[(&str, u32)]) -> ContributionsResponse {
        ContributionsResponse {
            username: username.to_string(),
            year: chrono::Local::now().year().to_string(),
            source: ContributionsSource::Graphql,
            includes_private: true,
            is_estimated_count: false,
            total_contributions: days.iter().map(|(_, count)| count).sum(),
            days: days
                .iter()
                .map(|&(date, count)| {
                    (
                        date.to_string(),
                        DayContribution {
                            date: date.to_string(),
                            count,
                            level: u8::from(count > 0),
                        },
                    )
                })
                .collect(),
        }
    }

    /// A bound, ready repo with one drafted day that is inside the "last year" range.
    pub fn app_with_ready_repo_and_draft() -> (App, String) {
        let (mut app, _) = App::boot(test_services());
        pin_mid_year(&mut app);
        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
            r"C:\ContribFillerTests\default-repo",
            0,
        ))));
        let date = (app.today - chrono::Duration::days(1))
            .format("%Y-%m-%d")
            .to_string();
        app.draft_counts.insert(date.clone(), 4);
        app.rebuild_heatmap_grid();
        (app, date)
    }

    #[test]
    fn stale_preview_is_dropped_and_not_executable() {
        type Change = fn(&mut App, &str);
        let changes: [(&str, Change); 3] = [
            ("only_empty_cells", |app, _| {
                let _ = app.update(Message::ToggleOnlyEmptyCells);
            }),
            ("year", |app, _| {
                let _ = app.update(Message::SelectYear(YearChoice {
                    option: YearOption::Specific(2020),
                }));
            }),
            ("sync_username_input", |app, date| {
                // Lock is verified for "octocat" first, then the username moves away.
                app.only_empty_cells = true;
                app.sync_result = Some(sample_sync("octocat", &[(date, 0)]));
                let key_before = app.current_preview_input_key();
                app.preview_request_key = Some(key_before);
                let _ = app.update(Message::SyncUsernameInput("someoneelse".to_string()));
            }),
        ];

        for (label, change) in changes {
            let (mut app, date) = app_with_ready_repo_and_draft();
            app.only_empty_cells = false;
            let _ = app.update(Message::GeneratePreview);
            assert_eq!(
                app.session.running_activity(),
                Some(ActivityKind::Preview),
                "{label}: preview dispatched"
            );

            change(&mut app, &date);
            let _ = app.update(Message::PreviewCompleted(Ok(sample_preview_with_commit())));
            assert!(app.preview.is_none(), "{label}: stale preview kept");
            assert_eq!(app.session.running_activity(), None, "{label}: activity ended");

            let _ = app.update(Message::ExecuteCommits);
            assert_eq!(app.session.running_activity(), None, "{label}: executed");
        }

        // A preview that is still on screen while its inputs moved on is not executable either.
        let (mut app, date) = app_with_ready_repo_and_draft();
        app.only_empty_cells = false;
        app.preview_request_key = Some(app.current_preview_input_key());
        app.preview = Some(sample_preview_with_commit());
        app.draft_counts.insert(date, 9);
        let _ = app.update(Message::ExecuteCommits);
        assert_eq!(app.session.running_activity(), None);
    }

    #[test]
    fn matching_preview_is_accepted_and_executable() {
        let (mut app, _) = app_with_ready_repo_and_draft();
        app.only_empty_cells = false;
        let _ = app.update(Message::GeneratePreview);
        let _ = app.update(Message::PreviewCompleted(Ok(sample_preview_with_commit())));
        assert_eq!(app.preview, Some(sample_preview_with_commit()));

        let _ = app.update(Message::ExecuteCommits);
        assert_eq!(app.session.running_activity(), Some(ActivityKind::Execute));
    }

    /// Over the same place "Xem trước" turns into "Tạo N commit".
    #[test]
    fn a_double_click_on_the_dry_run_button_creates_no_commits() {
        // The preview is there already, or it comes between the two clicks.
        for ready in [true, false] {
            let (mut app, _) = app_with_ready_repo_and_draft();
            app.only_empty_cells = false;
            if ready {
                app.preview_request_key = Some(app.current_preview_input_key());
                app.preview = Some(sample_preview_with_commit());
            }
            let _ = app.update(Message::ProceedToCommitsFromDraft);
            if !ready {
                let _ = app.update(Message::PreviewCompleted(Ok(sample_preview_with_commit())));
            }
            assert!(app.preview.is_some());

            let _ = app.update(Message::ExecuteCommits);
            assert_eq!(app.session.running_activity(), None, "preview ready before: {ready}");

            // A click of its own, once a double click is over.
            let later = Instant::now() + Duration::from_millis(510);
            let _ = app.update(Message::AnimationTick(later));
            let _ = app.update(Message::ExecuteCommits);
            assert_eq!(app.session.running_activity(), Some(ActivityKind::Execute));
        }
    }

    #[test]
    fn execute_refused_while_lock_unverified() {
        let (mut app, _) = app_with_ready_repo_and_draft();
        app.only_empty_cells = true;
        app.sync_result = None;
        app.preview_request_key = Some(app.current_preview_input_key());
        app.preview = Some(sample_preview_with_commit());

        let _ = app.update(Message::ExecuteCommits);
        assert_eq!(app.session.running_activity(), None);
    }

    #[test]
    fn locked_draft_cells_not_counted() {
        let (mut app, date) = app_with_ready_repo_and_draft();
        app.only_empty_cells = true;
        app.sync_username_input = "octocat".to_string();
        assert_eq!(app.heatmap_grid.total_planned, 4);

        app.session.activity_start(ActivityKind::Sync);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[(&date, 7)]))));

        assert_eq!(app.heatmap_grid.total_planned, 0);
        let cell = app
            .heatmap_grid
            .weeks
            .iter()
            .flatten()
            .find(|c| c.date == date)
            .expect("drafted cell");
        assert_eq!(cell.planned_count, 0);
        // The draft itself survives, so turning the lock off brings it back.
        let _ = app.update(Message::ToggleOnlyEmptyCells);
        assert_eq!(app.heatmap_grid.total_planned, 4);
    }

    #[test]
    fn step2_shows_unsafe_config_refusal() {
        let (mut app, _) = App::boot(test_services());
        let mut resp = sample_config_and_status(r"C:\ContribFillerTests\default-repo", 0);
        resp.status.unsafe_config_key = Some("include.path".to_string());
        let _ = app.update(Message::RepoConfigLoaded(Ok(resp)));

        let step2 = &app.compute_workflow().steps[StepId::Repo.index()];
        assert_ne!(step2.state, StepState::Done);
        assert_eq!(
            unsafe_config_refusal(app.repo_status.as_ref()),
            Some(unsafe_repo_config_message("include.path"))
        );
    }

    #[test]
    fn binding_a_refused_repo_warns_instead_of_reporting_success() {
        let (mut app, _) = App::boot(test_services());
        let mut resp = sample_config_and_status(r"C:\ContribFillerTests\poisoned-repo", 0);
        resp.status.unsafe_config_key = Some("include.path".to_string());
        app.session.activity_start(ActivityKind::Repo);

        let _ = app.update(Message::RepoConfigUpdated(Ok(resp)));

        let toasts = app.toasts.items();
        assert!(
            toasts.iter().all(|t| t.kind != ToastKind::Success),
            "a refused repo must not show a success toast: {toasts:?}"
        );
        assert!(toasts.iter().any(|t| {
            t.kind == ToastKind::Warning && t.message == unsafe_repo_config_message("include.path")
        }));
    }

    #[test]
    fn binding_a_usable_repo_still_reports_success() {
        let (mut app, _) = App::boot(test_services());
        app.session.activity_start(ActivityKind::Repo);

        let _ = app.update(Message::RepoConfigUpdated(Ok(sample_config_and_status(
            r"C:\ContribFillerTests\good-repo",
            0,
        ))));

        assert!(app.toasts.items().iter().any(|t| {
            t.kind == ToastKind::Success && t.message == "Đã cập nhật repository đích."
        }));
    }

    #[test]
    fn undo_hold_completion_is_ignored_for_a_refused_repo() {
        let (mut app, _) = app_with_ready_repo_and_draft();
        let mut status = sample_repo_status_for_app(2);
        status.latest_batch = Some(BatchRecord {
            id: "b1".to_string(),
            repo_path: status.repo_path.clone(),
            branch_name: "main".to_string(),
            before_head_sha: Some("aaa".to_string()),
            after_head_sha: "bbb".to_string(),
            commit_count: 2,
            created_at: "2026-01-10T10:00:00Z".to_string(),
            first_date: "2026-01-10".to_string(),
            last_date: "2026-01-10".to_string(),
        });
        app.repo_status = Some(status);

        // Control: the same state without a refusal starts the undo.
        let t0 = Instant::now();
        app.undo_hold.start(t0);
        frames_for(&mut app, t0, 3100);
        assert_eq!(app.session.running_activity(), Some(ActivityKind::Undo));
        app.session.activity_end(ActivityKind::Undo, true);

        if let Some(status) = app.repo_status.as_mut() {
            status.unsafe_config_key = Some("include.path".to_string());
        }
        let t1 = Instant::now();
        app.undo_hold.start(t1);
        frames_for(&mut app, t1, 3100);
        assert_eq!(app.session.running_activity(), None);
    }

    #[test]
    fn unready_repo_blocks_step2_and_execute() {
        let (mut app, _) = app_with_ready_repo_and_draft();
        app.only_empty_cells = false;
        assert_eq!(
            app.compute_workflow().steps[StepId::Repo.index()].state,
            StepState::Done
        );
        assert_eq!(unsafe_config_refusal(app.repo_status.as_ref()), None);

        if let Some(status) = app.repo_status.as_mut() {
            status.is_detached_head = true;
        }
        assert_ne!(
            app.compute_workflow().steps[StepId::Repo.index()].state,
            StepState::Done
        );
        app.preview_request_key = Some(app.current_preview_input_key());
        app.preview = Some(sample_preview_with_commit());
        let _ = app.update(Message::ExecuteCommits);
        assert_eq!(app.session.running_activity(), None);
    }

    #[test]
    fn only_what_the_person_did_in_the_update_counts_as_theirs() {
        let theirs = |message| from_the_person(&Message::Update(message));
        assert!(theirs(update::Message::Later));
        assert!(theirs(update::Message::Start));
        assert!(!theirs(update::Message::Percent(40)));
        assert!(!theirs(update::Message::Checked(Ok(None))));
    }

    pub fn gh_account(login: Option<&str>) -> GitHubAccountStatus {
        GitHubAccountStatus {
            gh_installed: true,
            authenticated: login.is_some(),
            login: login.map(str::to_string),
            name: None,
            avatar_url: None,
            html_url: None,
            user_id: None,
            noreply_email: None,
            verified_emails: Vec::new(),
            email_scope_missing: false,
            error: None,
        }
    }

    fn config_with_saved_username(username: &str) -> ConfigAndStatusResponse {
        let mut resp = sample_config_and_status(r"C:\ContribFillerTests\default-repo", 0);
        resp.config.github_username = username.to_string();
        resp
    }

    #[test]
    fn boot_sync_matches_gh_login_when_saved_username_differs() {
        for config_first in [true, false] {
            let (mut app, _) = App::boot(test_services());
            pin_mid_year(&mut app);
            let config = Message::RepoConfigLoaded(Ok(config_with_saved_username("someoneelse")));
            let account = Message::AccountStatusLoaded(gh_account(Some("me")));
            let (first, second) = if config_first {
                (config, account)
            } else {
                (account, config)
            };
            let _ = app.update(first);
            let _ = app.update(second);
            assert!(app.sync_loading, "boot fetch dispatched");

            let date = (app.today - chrono::Duration::days(1))
                .format("%Y-%m-%d")
                .to_string();
            let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[(&date, 3)]))));

            assert_eq!(app.effective_username(), "me");
            assert!(app.matched_sync().is_some(), "config_first={config_first}");
            assert_eq!(app.heatmap_grid.total_existing, 3);
            assert!(!app.current_lock().lock_unverified);
            assert_eq!(
                app.compute_workflow().steps[StepId::Sync.index()].state,
                StepState::Done
            );
        }
    }

    #[test]
    fn effective_username_follows_auth_mode() {
        let (mut app, _) = App::boot(test_services());
        pin_mid_year(&mut app);
        let _ = app.update(Message::RepoConfigLoaded(Ok(config_with_saved_username(
            "someoneelse",
        ))));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("me"))));
        let date = (app.today - chrono::Duration::days(1))
            .format("%Y-%m-%d")
            .to_string();
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[(&date, 3)]))));
        app.preview = Some(sample_preview_with_commit());

        // Public mode reads the typed username, so the "me" data no longer applies.
        let _ = app.update(Message::SetAuthMode(AuthMode::Public));
        assert_eq!(app.effective_username(), "someoneelse");
        assert_eq!(app.heatmap_grid.total_existing, 0);
        assert!(app.preview.is_none());

        let _ = app.update(Message::SetAuthMode(AuthMode::Gh));
        assert_eq!(app.effective_username(), "me");
        assert_eq!(app.heatmap_grid.total_existing, 3);
    }

    #[test]
    fn later_config_updates_do_not_reapply_startup_identity() {
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::RepoConfigLoaded(Ok(config_with_saved_username("first"))));
        assert_eq!(app.sync_username_input, "first");

        app.session.activity_start(ActivityKind::Schedule);
        let _ = app.update(Message::ScheduleSaved(Ok(config_with_saved_username("second"))));
        assert_eq!(app.sync_username_input, "first");
    }

    #[test]
    fn push_disabled_while_status_unconfirmed() {
        let (mut app, _) = app_with_ready_repo_and_draft();
        if let Some(status) = app.repo_status.as_mut() {
            status.ahead_count = 2;
        }
        app.status_unconfirmed = true;

        let _ = app.update(Message::ActionHoldStart);
        assert!(!app.action_hold.is_holding());

        // A hold that was already running when the status became unconfirmed must not push.
        let t0 = Instant::now();
        app.action_hold.start(t0);
        frames_for(&mut app, t0, 1150);
        assert_eq!(app.session.running_activity(), None);

        app.status_unconfirmed = false;
        let t1 = Instant::now();
        app.action_hold.start(t1);
        frames_for(&mut app, t1, 1150);
        assert_eq!(app.session.running_activity(), Some(ActivityKind::Push));
    }

    fn app_on_step4_with_commits_ahead() -> App {
        let (mut app, _) = app_with_ready_repo_and_draft();
        if let Some(status) = app.repo_status.as_mut() {
            status.ahead_count = 2;
        }
        app.session.selected_step_id = StepId::Commits;
        app
    }

    #[test]
    fn step4_hold_push_starts_push_when_allowed() {
        let mut app = app_on_step4_with_commits_ahead();
        assert!(can_push_now(app.repo_status.as_ref(), app.status_unconfirmed));

        let _ = app.update(Message::ActionHoldStart);
        assert!(app.action_hold.is_holding());
        frames_for(&mut app, Instant::now(), 1200);
        assert_eq!(app.session.running_activity(), Some(ActivityKind::Push));
    }

    #[test]
    fn step4_hold_push_blocked_when_status_unconfirmed() {
        let mut app = app_on_step4_with_commits_ahead();
        app.status_unconfirmed = true;

        let _ = app.update(Message::ActionHoldStart);
        frames_for(&mut app, Instant::now(), 1200);
        assert_eq!(app.session.running_activity(), None);
    }

    /// Messages published by clicking everywhere in the inspector's action row.
    fn action_row_clicks(app: &App) -> Vec<Message> {
        use crate::views::guide_zone::overlay_harness;
        overlay_harness::click_each(
            app.view_action_row(),
            iced::Size::new(300.0, 40.0),
            overlay_harness::grid(0..300, 0..40),
        )
    }

    /// Messages published by clicking everywhere above the inspector's action row.
    fn inspector_body_clicks(app: &App) -> Vec<Message> {
        use crate::views::guide_zone::overlay_harness;
        overlay_harness::click_each(
            app.view_inspector(app.shown_step()),
            iced::Size::new(320.0, 900.0),
            overlay_harness::grid(0..320, 0..830),
        )
    }

    /// The distinct messages the action row can publish, by their debug names.
    fn action_row_messages(app: &App) -> BTreeSet<String> {
        action_row_clicks(app)
            .iter()
            .map(|message| format!("{message:?}"))
            .collect()
    }

    fn names(expected: &[&str]) -> BTreeSet<String> {
        expected.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn push_hold_lives_in_action_row_and_is_guarded() {
        let holds = |messages: Vec<Message>| {
            messages
                .iter()
                .any(|m| matches!(m, Message::ActionHoldStart))
        };
        let mut app = app_on_step4_with_commits_ahead();
        app.session.selected_step_id = StepId::Push;
        assert!(holds(action_row_clicks(&app)));
        assert!(!holds(inspector_body_clicks(&app)), "the hold left the body");

        app.status_unconfirmed = true;
        assert!(!holds(action_row_clicks(&app)), "unconfirmed status");
        app.status_unconfirmed = false;

        app.repo_status.as_mut().expect("status").ahead_count = 0;
        assert!(!holds(action_row_clicks(&app)), "nothing to push");
        app.repo_status.as_mut().expect("status").ahead_count = 2;

        app.session.activity_start(ActivityKind::Preview);
        assert!(!holds(action_row_clicks(&app)), "repository busy");
    }

    #[test]
    fn paint_cta_states_unchanged() {
        // Hint, then the push hand-off once commits wait locally.
        let (mut app, date) = app_with_ready_repo_and_draft();
        app.only_empty_cells = false;
        app.session.selected_step_id = StepId::Paint;
        app.draft_counts.clear();
        app.rebuild_heatmap_grid();
        assert_eq!(action_row_messages(&app), names(&[]));
        app.repo_status.as_mut().expect("status").ahead_count = 2;
        assert_eq!(action_row_messages(&app), names(&["SelectStep(Push)"]));

        // A: a draft without a preview.
        app.draft_counts.insert(date, 4);
        app.rebuild_heatmap_grid();
        let editing = names(&[
            "CancelAllHolds",
            "ClearDraftHoldStart",
            "ProceedToCommitsFromDraft",
        ]);
        assert_eq!(action_row_messages(&app), editing);

        // B: a matching preview, on Paint and on Commits.
        app.preview_request_key = Some(app.current_preview_input_key());
        app.preview = Some(sample_preview_with_commit());
        let ready = names(&["BackToEditDraft", "ExecuteCommits"]);
        for step in [StepId::Paint, StepId::Commits] {
            app.session.selected_step_id = step;
            assert_eq!(action_row_messages(&app), ready, "{step:?}");
        }

        // C: each guard keeps its own message.
        app.status_unconfirmed = true;
        assert_eq!(action_row_messages(&app), names(&["BackToEditDraft"]));
        app.status_unconfirmed = false;

        app.repo_status.as_mut().expect("status").is_detached_head = true;
        assert_eq!(
            action_row_messages(&app),
            names(&["BackToEditDraft", "SelectStep(Repo)"])
        );
        app.repo_status.as_mut().expect("status").is_detached_head = false;

        app.only_empty_cells = true;
        app.sync_result = None;
        assert_eq!(
            action_row_messages(&app),
            names(&["CancelAllHolds", "ClearDraftHoldStart", "SelectStep(Sync)"])
        );
        app.only_empty_cells = false;

        preview_over_threshold(&mut app);
        assert_eq!(action_row_messages(&app), names(&["BackToEditDraft"]));

        // On Paint the same blocker points at Step 4, where it is resolved.
        app.session.selected_step_id = StepId::Paint;
        assert_eq!(
            action_row_messages(&app),
            names(&["CancelAllHolds", "ClearDraftHoldStart", "SelectStep(Commits)"])
        );
        app.session.selected_step_id = StepId::Commits;

        // Nothing is offered while the repository is busy.
        app.session.activity_start(ActivityKind::Execute);
        assert_eq!(action_row_messages(&app), names(&[]));
    }

    #[test]
    fn undo_hold_not_in_action_row() {
        let undoes = |messages: Vec<Message>| {
            messages
                .iter()
                .any(|m| matches!(m, Message::UndoHoldStart))
        };
        let mut app = app_on_step4_with_commits_ahead();
        app.repo_status.as_mut().expect("status").latest_batch = Some(BatchRecord {
            id: "b1".to_string(),
            repo_path: r"C:\ContribFillerTests\default-repo".to_string(),
            branch_name: "main".to_string(),
            before_head_sha: Some("aaa".to_string()),
            after_head_sha: "bbb".to_string(),
            commit_count: 2,
            created_at: "2026-01-10T10:00:00Z".to_string(),
            first_date: "2026-01-10".to_string(),
            last_date: "2026-01-10".to_string(),
        });
        for drafted in [true, false] {
            if !drafted {
                app.draft_counts.clear();
                app.rebuild_heatmap_grid();
            }
            assert!(!undoes(action_row_clicks(&app)), "drafted: {drafted}");
            assert!(undoes(inspector_body_clicks(&app)), "drafted: {drafted}");
        }
    }

    #[test]
    fn sync_action_row_reloads_the_chart() {
        let (mut app, _) = app_with_ready_repo_and_draft();
        app.session.selected_step_id = StepId::Sync;
        assert_eq!(action_row_messages(&app), names(&["SubmitFetch"]));

        app.sync_loading = true;
        assert_eq!(action_row_messages(&app), names(&[]));
    }

    #[test]
    fn reload_ignores_presses_through_the_minimum_hold() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        backdate_refresh(&mut app, 200);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
        assert!(app.refresh_veil.shows_loading(app.fx_now), "still holding");
        assert_eq!(action_row_messages(&app), names(&[]));

        tick_frames(&mut app, 40);
        assert_eq!(action_row_messages(&app), names(&["SubmitFetch"]));
    }

    #[test]
    fn repo_action_row_carries_the_step_main_action() {
        let (mut app, _) = app_with_ready_repo_and_draft();
        app.session.selected_step_id = StepId::Repo;
        assert_eq!(action_row_messages(&app), names(&["SelectStep(Paint)"]));

        app.editing_origin = true;
        assert_eq!(action_row_messages(&app), names(&["SaveOrigin"]));

        app.author_name_draft = Some("Someone".to_string());
        assert_eq!(action_row_messages(&app), names(&["SaveLocalAuthor"]));
        assert!(
            !inspector_body_clicks(&app)
                .iter()
                .any(|m| matches!(m, Message::SaveLocalAuthor)),
            "the promoted button is not repeated in the body"
        );

        app.repo_path_draft = Some(r"C:\ContribFillerTests\other".to_string());
        assert_eq!(action_row_messages(&app), names(&["InitDedicatedRepo"]));
    }

    /// Steps 1, 2 and 5 each put one button in the row. Each label must show in full,
    /// inside the row, in both inspector sizes (`--nocapture` prints the widths).
    #[test]
    fn single_button_labels_fit_the_row_in_both_inspectors() {
        use crate::icons::IconKind;
        use crate::views::guide_zone::overlay_harness;
        use crate::widgets::hold_button::{hold_confirm_button, HoldConfirmButton, HoldTone};

        crate::theme::register_bundled_fonts_for_test();
        const MARGIN: f32 = 4.0;
        let check_text = |app: &App, width: f32, label: &str| {
            let (node, texts) = overlay_harness::layout_with_texts(
                app.view_action_row(),
                iced::Size::new(width, 40.0),
            );
            let row = node.bounds();
            assert_eq!((row.x, row.width), (0.0, width), "{label:?} spans the row");
            let text = texts
                .iter()
                .find(|(_, text)| text == label)
                .map(|(bounds, _)| *bounds)
                .unwrap_or_else(|| panic!("no {label:?} at {width}"));
            assert!(text.height < 20.0, "{label:?} wraps at {width}: {text:?}");
            eprintln!("width {width}: {label:?} text {:.1} px in row {width} px", text.width);
            assert!(
                text.x >= MARGIN && width - text.x - text.width >= MARGIN,
                "{label:?} is cramped or clipped at {width}: {text:?}"
            );
        };

        let (mut app, _) = app_with_ready_repo_and_draft();
        for width in [288.0, 268.0] {
            app.session.selected_step_id = StepId::Sync;
            app.sync_loading = false;
            check_text(&app, width, "Tải lại biểu đồ");
            // The label follows the veil, which shows 150 ms into a fetch.
            let started = app.fx_now.checked_sub(Duration::from_millis(200));
            app.refresh_veil.start(started.expect("instant in range"));
            app.sync_loading = true;
            check_text(&app, width, "Đang tải…");
            app.sync_loading = false;
            app.refresh_veil = RefreshVeil::default();

            app.session.selected_step_id = StepId::Repo;
            app.editing_origin = false;
            app.author_name_draft = None;
            app.repo_path_draft = None;
            check_text(&app, width, "Tiếp sang Bước 3 →");
            app.editing_origin = true;
            check_text(&app, width, "Lưu Origin");
            app.author_name_draft = Some("Someone".to_string());
            check_text(&app, width, "Lưu Author Local");
            app.repo_path_draft = Some(r"C:\ContribFillerTests\other".to_string());
            check_text(&app, width, "Khởi tạo Repo mới");
            app.editing_origin = false;
            app.author_name_draft = None;
            app.repo_path_draft = None;

            // The push hold shows "Giữ để Push" with its icon, or the confirming label.
            let hold = hold_confirm_button(
                HoldConfirmButton::new(
                    &app.action_hold,
                    "Giữ để Push",
                    "Đang xác nhận Push…",
                    Message::ActionHoldStart,
                    Message::CancelAllHolds,
                )
                .tone(HoldTone::Primary)
                .height(crate::views::inspector::ACTION_H)
                .icon(Some(IconKind::CloudUpload)),
                iced::Length::Shrink,
            );
            let needed = overlay_harness::layout(hold, iced::Size::new(width, 40.0))
                .bounds()
                .width;
            eprintln!("width {width}: push hold needs {needed:.1} px in row {width} px");
            assert!(needed <= width, "the push hold needs {needed}, the row is {width}");
        }
    }

    #[test]
    fn paint_controls_live_in_the_inspector() {
        use crate::views::guide_zone::overlay_harness;

        let (mut app, _) = app_with_ready_repo_and_draft();
        app.only_empty_cells = false;
        app.session.selected_step_id = StepId::Paint;
        let is_control = |m: &Message| {
            matches!(
                m,
                Message::OpenAutoFillModal
                    | Message::ToggleOnlyEmptyCells
                    | Message::SetBrushCount(_)
            )
        };
        let body = inspector_body_clicks(&app);
        for expected in ["OpenAutoFillModal", "ToggleOnlyEmptyCells", "SetBrushCount"] {
            assert!(
                body.iter().any(|m| format!("{m:?}").starts_with(expected)),
                "inspector is missing {expected}"
            );
        }
        let hero = overlay_harness::click_each(
            app.view_hero(),
            iced::Size::new(760.0, 836.0),
            overlay_harness::grid(0..760, 60..836),
        );
        assert!(!hero.iter().any(is_control), "controls left the center");
    }

    #[test]
    fn push_error_triggers_status_recovery() {
        let (mut app, _) = app_with_ready_repo_and_draft();
        app.preview = Some(sample_preview_with_commit());
        app.session.activity_start(ActivityKind::Push);

        let _ = app.update(Message::PushCompleted(Err("push rejected".to_string())));

        assert!(app.status_unconfirmed);
        assert!(app.reloading_status);
        assert!(app.preview.is_none());
        assert!(app.toasts.has_active());
        assert_eq!(app.session.failed_step_id, Some(StepId::Push));
        assert_eq!(app.session.running_activity(), None);
    }

    #[test]
    fn select_year_refetches_when_synced() {
        let choose = |year: i32| {
            Message::SelectYear(YearChoice {
                option: YearOption::Specific(year),
            })
        };
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::SetAuthMode(AuthMode::Public));
        app.sync_username_input = "octocat".to_string();

        // Nothing synced yet: changing the year only changes the selection.
        let _ = app.update(choose(2024));
        assert!(!app.sync_loading);

        app.sync_result = Some(sample_sync("octocat", &[]));
        let _ = app.update(choose(2025));
        assert!(app.sync_loading);
        assert_eq!(app.session.running_activity(), Some(ActivityKind::Sync));

        // A year picked while that fetch is in flight is fetched once it lands.
        let _ = app.update(choose(2023));
        assert_eq!(app.session.active_counts.get(&ActivityKind::Sync), Some(&1));
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
        assert!(app.sync_loading, "follow-up fetch for the newest year");
        assert_eq!(app.session.active_counts.get(&ActivityKind::Sync), Some(&1));
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
        assert!(!app.sync_loading, "no refetch loop");

        // PAT mode has already dropped the token, so it cannot refetch by itself.
        let _ = app.update(Message::SetAuthMode(AuthMode::Pat));
        let _ = app.update(choose(2022));
        assert!(!app.sync_loading);
    }

    #[test]
    fn today_refreshes_on_window_focus() {
        let (mut app, _) = App::boot(test_services());
        let real_today = chrono::Local::now().date_naive();

        app.preview = Some(sample_preview_for_app());
        let _ = app.update(Message::WindowFocused);
        assert!(app.preview.is_some(), "same day keeps the preview");

        app.today = NaiveDate::from_ymd_opt(2020, 1, 1).expect("date");
        app.rebuild_heatmap_grid();
        let _ = app.update(Message::WindowFocused);
        assert_eq!(app.today, real_today);
        assert_eq!(
            app.heatmap_grid.range_end,
            format!("{:04}-12-31", real_today.year())
        );
        assert!(app.preview.is_none());
    }

    #[test]
    fn window_event_maps_to_message() {
        let id = iced::window::Id::unique();
        let focused = window_event(
            iced::Event::Window(iced::window::Event::Focused),
            iced::event::Status::Ignored,
            id,
        );
        assert!(matches!(focused, Some(Message::WindowFocused)));
        // Losing focus and resizing now reach the app: the moving glass stops with the first
        // and a window with no area (minimised) with the second.
        let unfocused = window_event(
            iced::Event::Window(iced::window::Event::Unfocused),
            iced::event::Status::Ignored,
            id,
        );
        assert!(matches!(unfocused, Some(Message::WindowUnfocused)));
        let resized = window_event(
            iced::Event::Window(iced::window::Event::Resized(Size::new(1360.0, 860.0))),
            iced::event::Status::Ignored,
            id,
        );
        assert!(matches!(resized, Some(Message::WindowResized(size)) if size == Size::new(1360.0, 860.0)));
    }

    fn sample_repo_summary(full_name: &str) -> GitHubRepoSummary {
        GitHubRepoSummary {
            full_name: full_name.to_string(),
            name: "repo".to_string(),
            private: false,
            default_branch: "main".to_string(),
            html_url: format!("https://github.com/{full_name}"),
            clone_url: format!("https://github.com/{full_name}.git"),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn gh_refresh_with_new_login_reloads_repos_and_drops_gh_mode_when_logged_out() {
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("me"))));
        let first_seq = app.repos_seq;
        let _ = app.update(Message::ReposLoaded(
            first_seq,
            Ok(vec![sample_repo_summary("me/repo")]),
        ));
        assert_eq!(app.repos.len(), 1);

        // Same login again keeps the list.
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("me"))));
        assert_eq!(app.repos.len(), 1);
        assert!(!app.repos_loading);

        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("other"))));
        assert!(app.repos.is_empty());
        assert!(app.repos_loading);

        // A late reply for the previous account is ignored.
        let _ = app.update(Message::ReposLoaded(
            first_seq,
            Ok(vec![sample_repo_summary("me/repo")]),
        ));
        assert!(app.repos.is_empty());
        assert!(app.repos_loading);
        let _ = app.update(Message::ReposLoaded(
            app.repos_seq,
            Ok(vec![sample_repo_summary("other/repo")]),
        ));
        assert_eq!(app.repos.len(), 1);

        // The user picked gh explicitly, then logged out.
        let _ = app.update(Message::SetAuthMode(AuthMode::Gh));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(None)));
        assert_eq!(app.auth_mode, AuthMode::Public);
        assert!(app.repos.is_empty());
        assert!(!app.repos_loading);
    }

    #[test]
    fn close_request_ignored_while_busy() {
        let (mut app, _) = App::boot(test_services());
        let id = iced::window::Id::unique();
        app.session.activity_start(ActivityKind::Execute);

        let task = app.update(Message::CloseRequested(id));
        assert_eq!(task.units(), 0, "window stays open");
        assert!(app.toasts.items().iter().any(|toast| {
            toast.kind == ToastKind::Warning
                && toast.message
                    == "Đang thực hiện thao tác với repository; vui lòng chờ xong rồi đóng ứng dụng."
        }));

        app.session.activity_end(ActivityKind::Execute, true);
        let task = app.update(Message::CloseRequested(id));
        assert_eq!(task.units(), 1, "window is closed");
    }

    /// Painted days are kept over a close; what became commits is not painted again.
    #[test]
    fn days_that_became_commits_are_not_painted_again_at_the_next_start() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut app = synced_ready_app();
        app.services = crate::views::update_card::test_support::services_in(dir.path());
        // A past year: the next start drops days that are after its own today.
        let year = app.today.year() - 1;
        app.year_option = YearOption::Specific(year);
        app.only_empty_cells = false;
        let (made, left) = (format!("{year}-03-02"), format!("{year}-07-09"));
        app.draft_counts.insert(left.clone(), 4);
        execute_through_preview(&mut app, "b1", &made, 3);
        let _ = app.update(Message::CloseRequested(iced::window::Id::unique()));

        let (next, _) = App::boot(Arc::clone(&app.services));
        assert_eq!(next.draft_counts, BTreeMap::from([(left, 4)]));
    }

    #[test]
    fn close_request_allowed_while_only_syncing() {
        let (mut app, _) = App::boot(test_services());
        app.session.activity_start(ActivityKind::Sync);

        let task = app.update(Message::CloseRequested(iced::window::Id::unique()));
        assert_eq!(task.units(), 1);
        assert!(!app.toasts.has_active());
    }

    #[test]
    fn push_completed_sets_just_pushed_summary_and_triggers_glow() {
        let (mut app, _) = App::boot(test_services());
        app.session.activity_start(ActivityKind::Push);

        let _ = app.update(Message::PushCompleted(Ok(PushRepoResponse {
            pushed_branch: "main".to_string(),
            pushed_commit_count: 3,
            remote_repo_label: Some("octo/repo".to_string()),
            status: sample_repo_status_for_app(0),
        })));

        assert!(app.just_pushed);
        assert!(app.last_push_summary.is_some());
        assert!(app.anim.push_glow > 0.0);
        assert_eq!(app.session.running_activity(), None);
    }

    /// A synced response for `year` with four in-year days so the level scale is 5/10/15/20.
    fn synced_year_with_max_20(year: i32) -> ContributionsResponse {
        let days = [
            (format!("{year}-01-05"), 5),
            (format!("{year}-01-06"), 10),
            (format!("{year}-01-07"), 15),
            (format!("{year}-01-08"), 20),
        ];
        let refs: Vec<(&str, u32)> = days.iter().map(|(d, c)| (d.as_str(), *c)).collect();
        let mut sync = sample_sync("octocat", &refs);
        sync.year = year.to_string();
        sync
    }

    #[test]
    fn default_year_is_current_calendar_year() {
        let (app, _) = App::boot(test_services());
        assert_eq!(app.year_option, YearOption::Specific(app.today.year()));
        assert_eq!(
            app.heatmap_grid.range_start,
            format!("{:04}-01-01", app.today.year())
        );
    }

    #[test]
    fn preset_click_sets_brush_to_level_count() {
        let (mut app, _) = App::boot(test_services());
        app.sync_username_input = "octocat".to_string();
        app.sync_result = Some(synced_year_with_max_20(app.today.year()));
        app.rebuild_heatmap_grid();

        let (counts, _, _) = app.toolbar_levels();
        assert_eq!(counts, [5, 10, 15, 20]);
        let _ = app.update(Message::SetBrushCount(counts[2]));
        assert_eq!(app.brush_count, 15);
    }

    #[test]
    fn toolbar_props_follow_brush_count() {
        let (mut app, _) = App::boot(test_services());
        app.sync_username_input = "octocat".to_string();
        app.sync_result = Some(synced_year_with_max_20(app.today.year()));
        app.rebuild_heatmap_grid();

        let _ = app.update(Message::SetBrushCount(21));
        assert_eq!(app.toolbar_levels(), ([5, 10, 15, 20], 4, Some(20)));
        let _ = app.update(Message::SetBrushCount(20));
        assert_eq!(app.toolbar_levels(), ([5, 10, 15, 20], 4, None));
        let _ = app.update(Message::SetBrushCount(7));
        assert_eq!(app.toolbar_levels(), ([5, 10, 15, 20], 2, None));
        let _ = app.update(Message::SetBrushCount(0));
        assert_eq!(app.toolbar_levels().1, 0);
    }

    #[test]
    fn adjust_cell_updates_draft_and_grid() {
        let (mut app, _) = App::boot(test_services());
        let date = app.today.format("%Y-%m-%d").to_string();
        app.preview = Some(sample_preview_for_app());

        let _ = app.update(Message::HeatmapAdjustCell(date.clone(), 1));
        let _ = app.update(Message::HeatmapAdjustCell(date.clone(), 1));
        assert_eq!(app.draft_counts.get(&date).copied(), Some(2));
        assert_eq!(app.heatmap_grid.total_planned, 2);
        assert!(app.preview.is_none());

        let _ = app.update(Message::HeatmapAdjustCell(date.clone(), -5));
        assert!(!app.draft_counts.contains_key(&date));
        assert_eq!(app.heatmap_grid.total_planned, 0);
    }

    #[test]
    fn adjust_cell_ignored_while_busy() {
        let (mut app, _) = App::boot(test_services());
        let date = app.today.format("%Y-%m-%d").to_string();
        app.session.activity_start(ActivityKind::Push);
        app.preview = Some(sample_preview_for_app());

        let _ = app.update(Message::HeatmapAdjustCell(date.clone(), 1));
        assert!(app.draft_counts.is_empty());
        assert_eq!(app.heatmap_grid.total_planned, 0);
        assert!(app.preview.is_some());
    }

    #[test]
    fn year_switch_recomputes_level_presets() {
        let (mut app, _) = App::boot(test_services());
        let year = app.today.year();
        let _ = app.update(Message::SetAuthMode(AuthMode::Public));
        app.sync_username_input = "octocat".to_string();
        app.sync_result = Some(synced_year_with_max_20(year - 1));
        app.rebuild_heatmap_grid();
        // The synced data is for another year, so the current year has no scale yet.
        assert_eq!(app.toolbar_levels().0, [1, 3, 6, 7]);

        let _ = app.update(Message::SelectYear(YearChoice {
            option: YearOption::Specific(year - 1),
        }));
        assert_eq!(app.toolbar_levels().0, [5, 10, 15, 20]);
    }

    fn listed_years(app: &App) -> Vec<YearOption> {
        app.year_entries().iter().map(|entry| entry.option).collect()
    }

    #[test]
    fn year_list_lists_current_and_five_previous() {
        let (app, _) = App::boot(test_services());
        let year = app.today.year();
        let listed = listed_years(&app);
        assert_eq!(listed.len(), 6);
        assert_eq!(listed.first(), Some(&YearOption::Specific(year)));
        assert_eq!(listed.last(), Some(&YearOption::Specific(year - 5)));
        assert!(!listed.contains(&YearOption::LastYear));
        let active: Vec<YearOption> = app
            .year_entries()
            .iter()
            .filter(|entry| entry.active)
            .map(|entry| entry.option)
            .collect();
        assert_eq!(active, vec![YearOption::Specific(year)]);
    }

    #[test]
    fn year_list_appends_a_selected_year_that_scrolled_out() {
        let (mut app, _) = App::boot(test_services());
        let old = YearOption::Specific(app.today.year() - 9);
        app.year_option = old;
        let entries = app.year_entries();
        assert_eq!(entries.len(), 7);
        let last = entries.last().expect("entry");
        assert_eq!((last.option, last.active), (old, true));
        assert_eq!(entries.iter().filter(|entry| entry.active).count(), 1);
    }

    #[test]
    fn year_buttons_are_disabled_while_the_repo_is_busy() {
        let (mut app, _) = App::boot(test_services());
        assert!(app.year_entries().iter().all(|entry| entry.enabled));
        app.session.activity_start(ActivityKind::Preview);
        assert!(app.year_entries().iter().all(|entry| !entry.enabled));
        // Syncing is fine: a year picked meanwhile is queued as a refetch.
        app.session.activity_end(ActivityKind::Preview, true);
        app.session.activity_start(ActivityKind::Sync);
        assert!(app.year_entries().iter().all(|entry| entry.enabled));
    }

    fn headless_renderer() -> iced::Renderer {
        crate::theme::test_renderer(16.0)
    }

    #[test]
    fn hero_heatmap_fills_the_row_at_both_window_widths() {
        use crate::widgets::heatmap::{compute_heatmap_layout, LEFT_LABEL_WIDTH};

        // Center column less the panel padding, at 1360 and 1120 wide.
        for width in [728.0, 676.0] {
            let height = heatmap_fitted_height(width, 53);
            let layout = compute_heatmap_layout(iced::Size::new(width, height), 53);
            let grid_right = LEFT_LABEL_WIDTH + 53.0 * layout.pitch();
            assert!(width - grid_right < 53.0, "{width}: grid ends at {grid_right}");
            let grid_bottom = layout.origin_y + 7.0 * layout.pitch();
            assert!(height - grid_bottom < 2.0, "{width}: {height} vs {grid_bottom}");
        }
    }

    #[test]
    fn hero_year_segments_select_their_year_and_busy_ones_do_nothing() {
        use crate::views::guide_zone::overlay_harness;

        let (mut app, _) = App::boot(test_services());
        let size = iced::Size::new(760.0, 836.0);
        let area = overlay_harness::grid(400..760, 0..60);

        let enabled = overlay_harness::click_each(app.view_hero(), size, area.clone());
        assert!(
            enabled.iter().any(|m| matches!(m, Message::SelectYear(_))),
            "got {enabled:?}"
        );

        app.session.activity_start(ActivityKind::Preview);
        let busy = overlay_harness::click_each(app.view_hero(), size, area);
        assert!(busy.is_empty(), "got {busy:?}");
    }

    /// Drafts 540 commits and previews them, past the safe batch threshold.
    fn preview_over_threshold(app: &mut App) {
        for i in 0..90i64 {
            let day = days_ago(app, i + 50);
            app.draft_counts.insert(day, 6);
        }
        app.rebuild_heatmap_grid();
        let _ = app.update(Message::GeneratePreview);
        let _ = app.update(Message::PreviewCompleted(Ok(PreviewResponse {
            total_commits: 540,
            exceeds_safe_threshold: true,
            threshold: SAFE_BATCH_WARNING_THRESHOLD,
            ..sample_preview_with_commit()
        })));
    }

    #[test]
    fn step_rows_mark_done_active_and_warning() {
        let mut app = synced_ready_app();
        preview_over_threshold(&mut app);
        let _ = app.update(Message::SelectStep(StepId::Paint));

        let rows = app.step_rows();
        assert_eq!(
            rows.each_ref().map(|r| r.label),
            [
                "Đồng bộ GitHub",
                "Repo đích",
                "Tô biểu đồ",
                "Tạo commit",
                "Push lên GitHub"
            ]
        );
        assert_eq!(rows[0].glyph, StepGlyph::Done);
        assert_eq!(rows[2].glyph, StepGlyph::Active);
        assert_eq!(rows[2].trailing.as_deref(), Some("+540"));
        assert_eq!(rows[3].glyph, StepGlyph::Warning);
        assert_eq!(rows[3].trailing.as_deref(), Some("Cảnh báo"));
        assert_eq!(rows[4].glyph, StepGlyph::Number(5));
    }

    #[test]
    fn step_rows_leave_the_username_to_the_account_row() {
        let mut app = synced_ready_app();
        assert_eq!(app.auth_mode, AuthMode::Public);
        assert!(app.matched_sync().is_some());
        let _ = app.update(Message::SelectStep(StepId::Paint));
        assert_eq!(app.step_rows()[0].trailing, None);
    }

    #[test]
    fn step_rows_mark_a_failed_step() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SelectStep(StepId::Paint));
        app.session.failed_step_id = Some(StepId::Push);

        let rows = app.step_rows();
        assert_eq!(rows[4].glyph, StepGlyph::Warning);
        assert_eq!(rows[4].trailing.as_deref(), Some("Lỗi"));
    }

    #[test]
    fn repo_chip_tone_follows_repo_health() {
        let (mut app, _) = App::boot(test_services());
        app.repo_status = Some(sample_repo_status_for_app(0));
        assert_eq!(app.repo_chip_tone(), RepoChipTone::Ready);

        if let Some(status) = app.repo_status.as_mut() {
            status.remote_url = None;
        }
        assert_eq!(app.repo_chip_tone(), RepoChipTone::Attention);

        app.repo_status = Some(sample_repo_status_for_app(0));
        if let Some(status) = app.repo_status.as_mut() {
            status.is_working_tree_clean = false;
        }
        assert_eq!(app.repo_chip_tone(), RepoChipTone::Blocked);
    }

    #[test]
    fn execute_keeps_drafts_of_other_years_and_hidden_cells() {
        let (mut app, date) = app_with_ready_repo_and_draft();
        let year = app.today.year();
        let other_year = format!("{}-06-01", year - 1);
        app.draft_counts.insert(other_year.clone(), 3);
        app.only_empty_cells = false;
        let _ = app.update(Message::GeneratePreview);
        let mut preview = sample_preview_with_commit();
        preview.commits[0].date = date.clone();
        let _ = app.update(Message::PreviewCompleted(Ok(preview)));
        let _ = app.update(Message::ExecuteCommits);
        assert_eq!(app.session.running_activity(), Some(ActivityKind::Execute));

        let _ = app.update(Message::ExecuteCommitsCompleted(Ok(sample_execute_response())));

        assert!(!app.draft_counts.contains_key(&date), "committed day is cleared");
        assert_eq!(app.draft_counts.get(&other_year).copied(), Some(3));
    }

    #[test]
    fn clear_draft_only_clears_the_viewed_year() {
        let (mut app, date) = app_with_ready_repo_and_draft();
        let other_year = format!("{}-06-01", app.today.year() - 1);
        app.draft_counts.insert(other_year.clone(), 3);
        app.rebuild_heatmap_grid();
        assert!(!app.year_draft_is_empty());

        let t0 = Instant::now();
        app.clear_draft_hold.start(t0);
        frames_for(&mut app, t0, 950);

        assert!(!app.draft_counts.contains_key(&date));
        assert_eq!(app.draft_counts.get(&other_year).copied(), Some(3));
        assert!(app.year_draft_is_empty());

        // Nothing left to clear in this year, so the hold does not even start.
        let _ = app.update(Message::ClearDraftHoldStart);
        assert!(!app.clear_draft_hold.is_holding());
    }

    #[test]
    fn year_picked_during_the_boot_fetch_is_refetched_afterwards() {
        let (mut app, _) = App::boot(test_services());
        let year = app.today.year();
        let _ = app.update(Message::SetAuthMode(AuthMode::Public));
        app.sync_username_input = "octocat".to_string();
        // The boot fetch is in flight and nothing has been synced yet.
        app.sync_loading = true;
        app.session.activity_start(ActivityKind::Sync);
        assert!(app.sync_result.is_none());

        let _ = app.update(Message::SelectYear(YearChoice {
            option: YearOption::Specific(year - 1),
        }));
        assert!(app.year_refetch_pending);

        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
        assert!(app.sync_loading, "follow-up fetch for the newly picked year");
        assert!(!app.year_refetch_pending);
    }

    #[test]
    fn step_brush_zero_is_a_strict_noop() {
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::HeatmapFocusDate("2026-05-01".to_string()));
        assert!(app.heatmap_focus_active);
        let before = app.brush_count;

        let _ = app.update(Message::StepBrushCount(0));
        assert!(app.heatmap_focus_active);
        assert_eq!(app.brush_count, before);

        let _ = app.update(Message::StepBrushCount(1));
        assert!(!app.heatmap_focus_active);
    }

    /// A date `days_ago` days before today, as `YYYY-MM-DD`.
    pub fn days_ago(app: &App, days: i64) -> String {
        (app.today - chrono::Duration::days(days))
            .format("%Y-%m-%d")
            .to_string()
    }

    fn grid_cell<'a>(app: &'a App, date: &str) -> &'a git_canvas_core::calendar::CalendarCell {
        app.heatmap_grid
            .weeks
            .iter()
            .flatten()
            .find(|c| c.date == date)
            .expect("cell in grid")
    }

    /// Drafts `count` commits on `date`, previews them and runs Execute to a successful
    /// reply whose batch is `batch_id`.
    pub fn execute_through_preview(app: &mut App, batch_id: &str, date: &str, count: u32) {
        app.draft_counts.insert(date.to_string(), count);
        app.rebuild_heatmap_grid();
        let _ = app.update(Message::GeneratePreview);
        let commits: Vec<PlannedCommit> = (0..count)
            .map(|_| PlannedCommit {
                date: date.to_string(),
                ..sample_preview_with_commit().commits[0].clone()
            })
            .collect();
        let _ = app.update(Message::PreviewCompleted(Ok(PreviewResponse {
            total_commits: commits.len(),
            commits,
            ..sample_preview_for_app()
        })));
        let _ = app.update(Message::ExecuteCommits);
        assert_eq!(app.session.running_activity(), Some(ActivityKind::Execute));
        assert_eq!(app.executing_counts.get(date).copied(), Some(count));

        let mut resp = sample_execute_response();
        resp.batch.id = batch_id.to_string();
        resp.batch.commit_count = count;
        resp.status = sample_repo_status_for_app(count);
        let _ = app.update(Message::ExecuteCommitsCompleted(Ok(resp)));
    }

    pub fn push_ok() -> Message {
        Message::PushCompleted(Ok(PushRepoResponse {
            pushed_branch: "main".to_string(),
            pushed_commit_count: 3,
            remote_repo_label: Some("octo/repo".to_string()),
            status: sample_repo_status_for_app(0),
        }))
    }

    #[test]
    fn execute_records_pending_per_batch_and_lands_on_push() {
        let mut app = synced_ready_app();
        let d = days_ago(&app, 1);
        app.sync_result = Some(sample_sync("octocat", &[(&d, 2)]));
        app.only_empty_cells = false;
        app.session.select_step(StepId::Commits);

        execute_through_preview(&mut app, "b1", &d, 3);

        assert_eq!(
            app.pending_push.pending_counts(),
            BTreeMap::from([(d.clone(), 3)])
        );
        assert!(app.executing_counts.is_empty());
        assert_eq!(app.session.selected_step_id, StepId::Push);
        assert_eq!(app.pending_dates, BTreeSet::from([d.clone()]));
        let cell = grid_cell(&app, &d);
        assert_eq!(cell.existing_count, 2 + 3);
        assert_eq!(cell.planned_count, 0);
        let scale = LevelScale::from_grid(&app.heatmap_grid);
        assert_eq!(cell.existing_level, scale.level_for(5));
        assert!(cell.existing_level > 0);
        // Auto-fill sees the pending day as an existing contribution.
        assert_eq!(app.fetched_days.get(&d).map(|day| day.count), Some(5));
    }

    #[test]
    fn undo_removes_only_undone_batch() {
        let mut app = synced_ready_app();
        let d1 = days_ago(&app, 1);
        let d2 = days_ago(&app, 2);
        execute_through_preview(&mut app, "b1", &d1, 2);
        execute_through_preview(&mut app, "b2", &d2, 4);
        assert_eq!(app.pending_push.pending_dates().len(), 2);

        let mut undone = sample_execute_response().batch;
        undone.id = "b2".to_string();
        undone.commit_count = 4;
        app.session.activity_start(ActivityKind::Undo);
        let _ = app.update(Message::UndoCommitsCompleted(Ok(UndoResponse {
            undone_batch: undone,
            status: sample_repo_status_for_app(2),
        })));

        assert_eq!(
            app.pending_push.pending_counts(),
            BTreeMap::from([(d1.clone(), 2)])
        );
        assert_eq!(app.pending_dates, BTreeSet::from([d1]));
        assert_eq!(grid_cell(&app, &d2).existing_count, 0);
    }

    fn undo_reply(id: &str, count: u32, left: u32) -> Message {
        let mut undone = sample_execute_response().batch;
        undone.id = id.to_string();
        undone.commit_count = count;
        Message::UndoCommitsCompleted(Ok(UndoResponse {
            undone_batch: undone,
            status: sample_repo_status_for_app(left),
        }))
    }

    #[test]
    fn undo_gives_the_painted_days_back() {
        let mut app = synced_ready_app();
        let day = days_ago(&app, 1);
        execute_through_preview(&mut app, "b1", &day, 3);
        assert!(app.draft_counts.is_empty());
        // A preview made before the undo does not hold the days that come back.
        app.preview = Some(sample_preview_with_commit());
        app.session.activity_start(ActivityKind::Undo);
        let _ = app.update(undo_reply("b1", 3, 0));

        assert_eq!(app.draft_counts.get(&day).copied(), Some(3));
        let cell = grid_cell(&app, &day);
        assert_eq!((cell.existing_count, cell.planned_count), (0, 3), "drawn as painted");
        assert!(cell.display_level > 0);
        assert_eq!(app.heatmap_grid.total_planned, 3);
        assert!(app.preview.is_none());
        assert!(app.pending_push.is_empty());
    }

    /// What was painted since then wins, and only the undone batch comes back.
    #[test]
    fn undo_does_not_touch_what_was_painted_since() {
        let mut app = synced_ready_app();
        app.only_empty_cells = false;
        let (d1, d2) = (days_ago(&app, 1), days_ago(&app, 2));
        execute_through_preview(&mut app, "b1", &d1, 2);
        execute_through_preview(&mut app, "b2", &d2, 4);
        app.draft_counts.insert(d2.clone(), 9);
        app.session.activity_start(ActivityKind::Undo);
        let _ = app.update(undo_reply("b2", 4, 2));
        assert_eq!(app.draft_counts, BTreeMap::from([(d2, 9)]));

        // A batch of an earlier run: its days are not known.
        app.session.activity_start(ActivityKind::Undo);
        let _ = app.update(undo_reply("from before", 7, 0));
        assert_eq!(app.draft_counts.len(), 1);
    }

    /// Two batches on one day, undone one after the other; the day holds at most 50.
    #[test]
    fn two_batches_of_one_day_give_their_sum_back() {
        for (first, second, sum) in [(3, 2, 5), (30, 30, 50)] {
            let mut app = synced_ready_app();
            app.only_empty_cells = false;
            let day = days_ago(&app, 1);
            execute_through_preview(&mut app, "b1", &day, first);
            execute_through_preview(&mut app, "b2", &day, second);
            app.session.activity_start(ActivityKind::Undo);
            let _ = app.update(undo_reply("b2", second, first));
            assert_eq!(app.draft_counts.get(&day).copied(), Some(second));
            app.session.activity_start(ActivityKind::Undo);
            let _ = app.update(undo_reply("b1", first, 0));
            assert_eq!(app.draft_counts.get(&day).copied(), Some(sum));
        }
    }

    /// Painted again between the two, also with the same number, the day is the user's.
    #[test]
    fn a_day_painted_between_two_undos_is_not_added_to() {
        let mut app = synced_ready_app();
        app.only_empty_cells = false;
        let day = days_ago(&app, 1);
        execute_through_preview(&mut app, "b1", &day, 3);
        execute_through_preview(&mut app, "b2", &day, 2);
        app.session.activity_start(ActivityKind::Undo);
        let _ = app.update(undo_reply("b2", 2, 3));
        let _ = app.update(Message::HeatmapErase(day.clone()));
        let _ = app.update(Message::SetBrushCount(2));
        let _ = app.update(Message::HeatmapPaint(day.clone(), PaintOrigin::Press));
        assert_eq!(app.draft_counts.get(&day).copied(), Some(2));
        app.session.activity_start(ActivityKind::Undo);
        let _ = app.update(undo_reply("b1", 3, 0));
        assert_eq!(app.draft_counts.get(&day).copied(), Some(2));
    }

    /// Auto-fill of other days in between leaves the day as the first undo put it back.
    #[test]
    fn undoing_two_batches_of_a_day_gives_the_sum_across_an_auto_fill() {
        let mut app = synced_ready_app();
        app.only_empty_cells = false;
        let day = days_ago(&app, 1);
        execute_through_preview(&mut app, "b1", &day, 3);
        execute_through_preview(&mut app, "b2", &day, 2);
        app.session.activity_start(ActivityKind::Undo);
        let _ = app.update(undo_reply("b2", 2, 3));
        app.only_empty_cells = true;
        app.rebuild_heatmap_grid();
        let _ = app.update(Message::OpenAutoFillModal);
        let _ = app.update(Message::AutoFillToDateInput(days_ago(&app, 5)));
        let _ = app.update(Message::AutoFillDensitySlider(100));
        let _ = app.update(Message::ApplyAutoFill);
        assert!(app.draft_counts.len() > 1, "Auto-fill painted something");
        app.session.activity_start(ActivityKind::Undo);
        let _ = app.update(undo_reply("b1", 3, 0));
        assert_eq!(app.draft_counts.get(&day).copied(), Some(5));
    }

    #[test]
    fn repo_change_clears_pending() {
        let mut app = synced_ready_app();
        let d = days_ago(&app, 1);
        execute_through_preview(&mut app, "b1", &d, 3);
        app.pending_push.mark_pushed(&BTreeMap::new());
        let d2 = days_ago(&app, 2);
        execute_through_preview(&mut app, "b2", &d2, 1);
        assert!(!app.pending_dates.is_empty());

        app.session.activity_start(ActivityKind::Repo);
        let _ = app.update(Message::RepoConfigUpdated(Ok(sample_config_and_status(
            r"C:\ContribFillerTests\repo-b",
            0,
        ))));

        assert!(app.pending_push.is_empty());
        assert!(app.pending_dates.is_empty());
        assert_eq!(grid_cell(&app, &d).existing_count, 0);
        assert!(!grid_cell(&app, &d).locked);
    }

    #[test]
    fn pending_day_is_locked_when_only_empty_cells() {
        let mut app = synced_ready_app();
        assert!(app.only_empty_cells);
        let d = days_ago(&app, 1);
        app.draft_counts.insert(d.clone(), 5);
        app.rebuild_heatmap_grid();
        let key_with_draft = app.current_preview_input_key();
        app.draft_counts.remove(&d);
        assert_ne!(key_with_draft, app.current_preview_input_key(), "draft on d is planned");

        app.pending_push
            .record_batch("b1", BTreeMap::from([(d.clone(), 2)]));
        app.rebuild_heatmap_grid();
        let key_without_draft = app.current_preview_input_key();
        app.draft_counts.insert(d.clone(), 5);
        app.rebuild_heatmap_grid();

        assert!(grid_cell(&app, &d).locked);
        assert_eq!(grid_cell(&app, &d).planned_count, 0);
        assert!(app.effective_locked_dates().contains(&d));
        assert_eq!(app.current_preview_input_key(), key_without_draft);

        // Turning the lock off makes the pending day paintable again.
        let _ = app.update(Message::ToggleOnlyEmptyCells);
        assert!(!app.effective_locked_dates().contains(&d));
        assert_eq!(grid_cell(&app, &d).planned_count, 5);
    }

    /// "Empty days only" locks the days of commits made in this run only. The others are named
    /// next to the switch.
    #[test]
    fn unpushed_commits_of_an_earlier_run_are_named_in_step_3() {
        let said = |app: &App| {
            let size = Size::new(1360.0, 860.0);
            let (_, op, _) = crate::ui_audit_tests::measure_and_audit(app.view(), size, "earlier");
            let start = "Có 3 commit chưa push từ lần chạy trước";
            op.texts.iter().any(|(_, text)| text.starts_with(start))
        };
        let with_ahead = |ahead| {
            let mut app = synced_ready_app();
            app.repo_status = Some(sample_repo_status_for_app(ahead));
            let _ = app.update(Message::SelectStep(StepId::Paint));
            tick_frames(&mut app, 45);
            app
        };

        let mut app = with_ahead(3);
        assert!(said(&app));
        let _ = app.update(Message::ToggleOnlyEmptyCells);
        tick_frames(&mut app, 45);
        assert!(!said(&app), "the switch is off");

        assert!(!said(&with_ahead(0)), "nothing waits for a push");

        // A batch of this run: its days are locked.
        let mut app = with_ahead(3);
        app.pending_push.record_batch("b1", BTreeMap::from([(days_ago(&app, 1), 3)]));
        assert!(!said(&app), "the commits are this run's");
    }

    #[test]
    fn the_commands_to_check_by_hand_do_not_push() {
        let mut app = synced_ready_app();
        app.repo_status = Some(sample_repo_status_for_app(3));
        let _ = app.update(Message::SelectStep(StepId::Commits));
        tick_frames(&mut app, 45);
        let size = Size::new(1360.0, 860.0);
        let (_, op, _) = crate::ui_audit_tests::measure_and_audit(app.view(), size, "commands");
        let said = |wanted: &str| op.texts.iter().any(|(_, text)| text == wanted);
        assert!(said("git status") && said("git log -n 5 --oneline"), "the checks are there");
        assert!(!said("git push -u origin main"), "a push is no check");
    }

    #[test]
    fn push_success_keeps_counts_until_sync_catches_up() {
        let mut app = synced_ready_app();
        let d = days_ago(&app, 1);
        app.sync_result = Some(sample_sync("octocat", &[(&d, 4)]));
        app.pending_push
            .record_batch("b1", BTreeMap::from([(d.clone(), 3)]));
        app.rebuild_heatmap_grid();
        assert_eq!(grid_cell(&app, &d).existing_count, 7);

        app.session.activity_start(ActivityKind::Push);
        let _ = app.update(push_ok());

        assert_eq!(grid_cell(&app, &d).existing_count, 7);
        assert!(app.pending_dates.is_empty(), "pushed days lose the pending marker");
        assert!(grid_cell(&app, &d).locked, "awaiting days stay locked");

        // GitHub still lags behind: the pushed count stays on screen.
        app.session.activity_start(ActivityKind::Sync);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[(&d, 5)]))));
        assert!(!app.pending_push.is_empty());
        assert_eq!(grid_cell(&app, &d).existing_count, 7);

        app.session.activity_start(ActivityKind::Sync);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[(&d, 7)]))));
        assert!(app.pending_push.is_empty());
        assert_eq!(grid_cell(&app, &d).existing_count, 7);
    }

    #[test]
    fn push_error_leaves_pending_untouched() {
        let mut app = synced_ready_app();
        let d = days_ago(&app, 1);
        app.pending_push
            .record_batch("b1", BTreeMap::from([(d.clone(), 3)]));
        app.rebuild_heatmap_grid();

        app.session.activity_start(ActivityKind::Push);
        let _ = app.update(Message::PushCompleted(Err("push rejected".to_string())));

        assert_eq!(
            app.pending_push.pending_counts(),
            BTreeMap::from([(d.clone(), 3)])
        );
        assert_eq!(app.pending_dates, BTreeSet::from([d]));
    }

    #[test]
    fn push_success_on_other_year_moves_all_pending() {
        let mut app = synced_ready_app();
        let other_year = format!("{}-06-01", app.today.year() - 1);
        app.pending_push
            .record_batch("b1", BTreeMap::from([(other_year.clone(), 2)]));
        app.rebuild_heatmap_grid();

        assert_eq!(app.on_push_success_pending(), vec![other_year]);
        assert!(app.pending_push.pending_dates().is_empty());
        assert!(app.pending_dates.is_empty());
    }

    #[test]
    fn execute_failure_records_no_pending() {
        let mut app = synced_ready_app();
        let d = days_ago(&app, 1);
        app.draft_counts.insert(d.clone(), 2);
        app.rebuild_heatmap_grid();
        let _ = app.update(Message::GeneratePreview);
        let mut preview = sample_preview_with_commit();
        preview.commits[0].date = d.clone();
        let _ = app.update(Message::PreviewCompleted(Ok(preview)));
        let _ = app.update(Message::ExecuteCommits);
        assert_eq!(app.executing_counts.get(&d).copied(), Some(1));

        let _ = app.update(Message::ExecuteCommitsCompleted(Err("git error".to_string())));

        assert!(app.pending_push.is_empty());
        assert!(app.pending_dates.is_empty());
        assert!(app.executing_counts.is_empty());
        assert_eq!(app.draft_counts.get(&d).copied(), Some(2), "draft survives a failure");
    }

    /// Gathers the texts of a widget tree, with where they are laid out.
    #[derive(Default)]
    struct Texts(Vec<(iced::Rectangle, String)>);

    impl iced_runtime::core::widget::Operation<()> for Texts {
        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn iced_runtime::core::widget::Operation<()>),
        ) {
            operate(self);
        }

        fn text(&mut self, _: Option<&iced::widget::Id>, bounds: iced::Rectangle, text: &str) {
            self.0.push((bounds, text.to_string()));
        }
    }

    /// Every text of the whole window at the default size, with where it is laid out.
    fn window_texts(app: &App) -> Vec<(iced::Rectangle, String)> {
        use iced_runtime::core::layout::{Layout, Limits};
        use iced_runtime::core::widget::Tree;

        theme::register_bundled_fonts_for_test();
        let renderer = headless_renderer();
        let mut view = app.view();
        let mut tree = Tree::new(view.as_widget());
        let limits = Limits::new(iced::Size::ZERO, DEFAULT_WINDOW_SIZE);
        let node = view.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let mut texts = Texts::default();
        view.as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut texts);
        texts.0
    }

    /// Horizontal extent of the center column at the default window size.
    const CENTER_X: std::ops::Range<f32> = 256.0..1016.0;

    /// Whether every occurrence of `label` sits in the center column, and there is one.
    fn only_in_center(texts: &[(iced::Rectangle, String)], label: &str) -> bool {
        let mut found = texts.iter().filter(|(_, text)| text == label).peekable();
        found.peek().is_some() && found.all(|(bounds, _)| CENTER_X.contains(&bounds.x))
    }

    fn open_step(app: &mut App, step: StepId) -> Vec<(iced::Rectangle, String)> {
        let _ = app.update(Message::SelectStep(step));
        tick_frames(app, 45);
        window_texts(app)
    }

    #[test]
    fn hero_headline_shows_year_total() {
        let mut app = synced_ready_app();
        let year = app.year_option.label();
        let day = days_ago(&app, 3);
        let mut sync = sample_sync("octocat", &[]);
        sync.total_contributions = 1234;
        let _ = app.update(Message::SyncUsernameInput("octocat".to_string()));
        let _ = app.update(Message::SyncCompleted(Ok(sync)));
        tick_frames(&mut app, 40); // let the count-up land
        let _ = app.update(Message::HeatmapPaint(day, PaintOrigin::Press));
        assert!(app.matched_sync().is_some(), "sample sync must match");

        let texts = window_texts(&app);
        assert!(only_in_center(&texts, "1.234 contribution"), "{texts:?}");
        let headline = texts
            .iter()
            .find(|(_, text)| text == "1.234 contribution")
            .expect("headline");
        assert!(headline.0.height >= 28.0, "headline height {}", headline.0.height);
        let line = format!("trong năm {year} · 1 ô đang tô nháp");
        assert!(only_in_center(&texts, &line), "{texts:?}");
    }

    #[test]
    fn detail_area_holds_dry_run_table_on_commits_step() {
        let mut app = synced_ready_app();
        let day = days_ago(&app, 3);
        let _ = app.update(Message::HeatmapPaint(day, PaintOrigin::Press));
        let _ = app.update(Message::GeneratePreview);
        let _ = app.update(Message::PreviewCompleted(Ok(sample_preview_with_commit())));
        let message = sample_preview_with_commit().commits[0].message.clone();

        let texts = open_step(&mut app, StepId::Commits);
        for label in ["Ngày", "Thời gian", "Commit message", message.as_str()] {
            assert!(only_in_center(&texts, label), "{label:?}: {texts:?}");
        }
        assert!(!only_in_center(&texts, "Bước 4 — Xem trước & kiểm tra"));

        let _ = app.update(Message::ToggleScheduleSettings);
        let texts = window_texts(&app);
        assert!(only_in_center(&texts, "Lưu khung giờ & message"), "{texts:?}");
    }

    #[test]
    fn detail_area_follows_the_selected_step() {
        let mut app = synced_ready_app();
        let day = days_ago(&app, 3);
        let _ = app.update(Message::HeatmapPaint(day.clone(), PaintOrigin::Press));

        let texts = open_step(&mut app, StepId::Paint);
        assert!(only_in_center(&texts, &day), "draft list: {texts:?}");

        let texts = open_step(&mut app, StepId::Push);
        for label in ["Working tree sạch", "Đã gắn Remote Origin", "Commit chờ push"] {
            assert!(only_in_center(&texts, label), "{label:?}: {texts:?}");
        }

        let texts = open_step(&mut app, StepId::Repo);
        assert!(only_in_center(&texts, "Tổng commit"), "{texts:?}");

        let _ = app.update(Message::SyncUsernameInput("octocat".to_string()));
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
        let readout = format!(
            "@octocat · {} contributions",
            app.matched_sync().expect("matched").total_contributions
        );
        let texts = open_step(&mut app, StepId::Sync);
        assert!(only_in_center(&texts, &readout), "{texts:?}");
        assert!(!only_in_center(&texts, "Tiếp sang Bước 2 →"), "buttons stay right");
    }

    fn sync_for_year(username: &str, year: i32) -> ContributionsResponse {
        ContributionsResponse {
            year: year.to_string(),
            ..sample_sync(username, &[])
        }
    }

    fn choose_year(year: i32) -> Message {
        Message::SelectYear(YearChoice {
            option: YearOption::Specific(year),
        })
    }

    #[test]
    fn painting_on_push_step_switches_to_paint_and_applies() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SelectStep(StepId::Push));
        tick_frames(&mut app, 50);
        let date = days_ago(&app, 1);
        let _ = app.update(Message::HeatmapPaint(date.clone(), PaintOrigin::Press));

        assert_eq!(app.session.selected_step_id, StepId::Paint);
        assert_eq!(app.session.direction, Direction::Backward);
        assert!(app.anim.is_stage_staggering(), "same slide as a step click");
        assert!(app.draft_counts.contains_key(&date));
        assert!(app.heatmap_focus_active);
        assert_eq!(app.session.running_activity(), None, "no push path");
    }

    #[test]
    fn erasing_on_sync_step_switches_to_paint() {
        let mut app = settled_boot_app();
        let date = days_ago(&app, 1);
        app.draft_counts.insert(date.clone(), 2);
        assert_eq!(app.session.selected_step_id, StepId::Sync);
        let _ = app.update(Message::HeatmapErase(date.clone()));

        assert_eq!(app.session.selected_step_id, StepId::Paint);
        assert!(!app.draft_counts.contains_key(&date));
    }

    /// What a probe of the widget tree reports about one scrollable.
    #[derive(Debug, Default)]
    struct ScrollProbe {
        target: &'static str,
        /// `(bounds height, content height, scrolled by)` of the scrollable named `target`.
        found: Option<(f32, f32, f32)>,
    }

    impl iced::advanced::widget::Operation for ScrollProbe {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            id: Option<&iced::widget::Id>,
            bounds: iced::Rectangle,
            content_bounds: iced::Rectangle,
            translation: iced::Vector,
            _state: &mut dyn iced::advanced::widget::operation::Scrollable,
        ) {
            if id == Some(&iced::widget::Id::new(self.target)) {
                self.found = Some((bounds.height, content_bounds.height, translation.y));
            }
        }
    }

    /// The widget operations a task would run, in order.
    fn widget_operations(task: Task<Message>) -> Vec<Box<dyn iced::advanced::widget::Operation>> {
        use iced::futures::StreamExt;
        let Some(stream) = iced_runtime::task::into_stream(task) else {
            return Vec::new();
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        runtime
            .block_on(stream.collect::<Vec<_>>())
            .into_iter()
            .filter_map(|action| match action {
                iced_runtime::Action::Widget(operation) => Some(operation),
                _ => None,
            })
            .collect()
    }

    /// A dry run of 120 commits.
    fn long_preview() -> PreviewResponse {
        PreviewResponse {
            total_commits: 120,
            commits: (0..120)
                .map(|n| PlannedCommit {
                    message: format!("chore: log {n}"),
                    ..sample_preview_with_commit().commits.remove(0)
                })
                .collect(),
            ..sample_preview_with_commit()
        }
    }

    /// Lays out `app`'s view on `tree`, runs `operations` on it, then probes the scrollable.
    fn run_on_view(
        app: &App,
        tree: &mut iced::advanced::widget::Tree,
        operations: Vec<Box<dyn iced::advanced::widget::Operation>>,
        target: &'static str,
    ) -> (f32, f32, f32) {
        run_on_view_in(Size::new(1360.0, 860.0), app, tree, operations, target)
            .expect("the scrollable is on screen")
    }

    /// [`run_on_view`] in a window of `size`; `None` when the scrollable is not on screen.
    fn run_on_view_in(
        size: Size,
        app: &App,
        tree: &mut iced::advanced::widget::Tree,
        operations: Vec<Box<dyn iced::advanced::widget::Operation>>,
        target: &'static str,
    ) -> Option<(f32, f32, f32)> {
        use iced::advanced::layout::{Layout, Limits};
        let renderer = crate::theme::test_renderer(13.0);
        let mut element = app.view();
        tree.diff(element.as_widget());
        let node = element.as_widget_mut().layout(
            tree,
            &renderer,
            &Limits::new(Size::ZERO, size),
        );
        for mut operation in operations {
            element
                .as_widget_mut()
                .operate(tree, Layout::new(&node), &renderer, operation.as_mut());
        }
        let mut probe = ScrollProbe {
            target,
            found: None,
        };
        element
            .as_widget_mut()
            .operate(tree, Layout::new(&node), &renderer, &mut probe);
        probe.found
    }

    #[test]
    fn detail_scroll_returns_to_the_top_when_the_step_changes() {
        crate::theme::register_bundled_fonts_for_test();
        let (mut app, _) = app_with_ready_repo_and_draft();
        // Long content on both Step 3 (draft list) and Step 4 (dry-run table).
        for back in 2..120 {
            let day = days_ago(&app, back);
            app.draft_counts.insert(day, 2);
        }
        app.rebuild_heatmap_grid();
        app.preview_request_key = Some(app.current_preview_input_key());
        app.preview = Some(long_preview());
        let _ = app.update(Message::SelectStep(StepId::Commits));
        tick_frames(&mut app, 80);

        let mut tree = iced::advanced::widget::Tree::empty();
        let (viewport, content, _) = run_on_view(&app, &mut tree, Vec::new(), DETAIL_SCROLL_ID);
        assert!(content > viewport + 400.0, "the dry-run table must overflow: {content} in {viewport}");
        let scroll = iced::widget::operation::scroll_to(
            DETAIL_SCROLL_ID,
            iced::widget::scrollable::AbsoluteOffset { x: None, y: Some(300.0) },
        );
        let (_, _, scrolled) = run_on_view(&app, &mut tree, widget_operations(scroll), DETAIL_SCROLL_ID);
        assert_eq!(scrolled, 300.0, "the test scrolled the table");

        let task = app.update(Message::SelectStep(StepId::Paint));
        let (_, _, offset) =
            run_on_view(&app, &mut tree, widget_operations(task), DETAIL_SCROLL_ID);
        assert_eq!(offset, 300.0, "the old content leaves from where it was read");

        // The frame that brings the new content opens it at its top.
        // From the app's clock, not the real one: on a slow machine the time since the last frame
        // would let the first of these end the leave, and its task is not looked at.
        let t0 = app.fx_now;
        let _ = app.update(Message::AnimationTick(t0));
        assert_eq!(app.shown_step(), StepId::Commits, "the leave has begun");
        let task = app.update(Message::AnimationTick(t0 + Duration::from_millis(96)));
        let (viewport, content, offset) =
            run_on_view(&app, &mut tree, widget_operations(task), DETAIL_SCROLL_ID);
        assert_eq!(app.shown_step(), StepId::Paint);
        assert!(content > viewport + 400.0, "the draft list must overflow: {content} in {viewport}");
        assert_eq!(offset, 0.0, "the draft list opens part-way down");
    }

    #[test]
    fn the_place_of_the_card_is_shut_for_a_double_click() {
        let mut app = settled_boot_app();
        assert_eq!(app.card_place_shut_until(), None);
        let before = Instant::now();
        let _ = app.update(Message::Update(update::Message::Later));
        let after = Instant::now();
        let until = app.card_place_shut_until().expect("shut");
        assert!(before + DOUBLE_CLICK <= until && until <= after + DOUBLE_CLICK);
        let _ = app.update(Message::Update(update::Message::Open));
        assert_eq!(app.card_place_shut_until(), None);
    }

    #[test]
    fn wheel_adjust_on_commits_step_switches_to_paint() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SelectStep(StepId::Commits));
        let date = days_ago(&app, 1);
        let _ = app.update(Message::HeatmapAdjustCell(date.clone(), 1));

        assert_eq!(app.session.selected_step_id, StepId::Paint);
        assert!(app.draft_counts.contains_key(&date));
        assert!(!app.heatmap_focus_active, "a wheel adjust leaves focus alone");
    }

    #[test]
    fn keyboard_paint_on_commits_step_switches_to_paint_and_keeps_focus() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SelectStep(StepId::Commits));
        let date = days_ago(&app, 1);
        let _ = app.update(Message::HeatmapPaint(date.clone(), PaintOrigin::Keyboard));

        assert_eq!(app.session.selected_step_id, StepId::Paint);
        assert!(app.draft_counts.contains_key(&date));
        assert!(app.heatmap_focus_active, "a keyboard paint keeps the grid focused");
        assert_eq!(app.focused_date.as_deref(), Some(date.as_str()));
    }

    #[test]
    fn stroke_from_other_step_still_invalidates_frozen_preview() {
        let mut app = synced_ready_app();
        let date = app.today.format("%Y-%m-%d").to_string();
        let _ = app.update(Message::HeatmapPaint(date, PaintOrigin::Press));
        let _ = app.update(Message::ProceedToCommitsFromDraft);
        let _ = app.update(Message::PreviewCompleted(Ok(sample_preview_with_commit())));
        assert!(app.preview.is_some());
        let _ = app.update(Message::SelectStep(StepId::Push));

        let _ = app.update(Message::HeatmapPaint(days_ago(&app, 1), PaintOrigin::Drag));

        assert_eq!(app.session.selected_step_id, StepId::Paint);
        assert!(app.preview.is_none());
    }

    #[test]
    fn paint_spawns_effect_then_frames_stop() {
        let mut app = settled_boot_app();
        // Already on the Paint step, so the cell effect is the only thing that animates.
        let _ = app.update(Message::SelectStep(StepId::Paint));
        tick_frames(&mut app, 50);
        let now = Instant::now();
        let _ = app.update(Message::HeatmapPaint(days_ago(&app, 1), PaintOrigin::Press));

        assert!(!app.cell_fx.is_empty());
        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Paint]);
        assert!(app.needs_animation_frames());

        let _ = app.update(Message::AnimationTick(now + Duration::from_secs(2)));
        assert!(app.cell_fx.is_empty());
        // The draft badge counts up after it.
        let _ = app.update(Message::AnimationTick(now + Duration::from_secs(4)));
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn reduced_motion_paint_spawns_nothing() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::ToggleReducedMotion);
        let date = days_ago(&app, 1);
        let _ = app.update(Message::HeatmapPaint(date.clone(), PaintOrigin::Press));

        assert!(app.draft_counts.contains_key(&date), "the paint itself still lands");
        assert!(app.cell_fx.is_empty());
    }

    #[test]
    fn erase_and_adjust_spawn_their_effects() {
        let mut app = settled_boot_app();
        let date = days_ago(&app, 1);
        let _ = app.update(Message::HeatmapAdjustCell(date.clone(), 1));
        let _ = app.update(Message::HeatmapErase(date.clone()));
        // Erasing an empty cell changes nothing and spawns nothing.
        let _ = app.update(Message::HeatmapErase(date));

        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Adjust, FxKind::Erase]);
    }

    #[test]
    fn select_year_without_refetch_cascades_now() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SetAuthMode(AuthMode::Pat));
        let _ = app.update(choose_year(app.today.year() - 1));

        assert!(!app.sync_loading);
        assert_eq!(app.cascade_pending_year, None);
        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Cascade]);
    }

    #[test]
    fn select_year_refetch_cascades_on_matching_sync_only() {
        let mut app = synced_ready_app();
        let year = app.today.year();
        let _ = app.update(choose_year(year - 1));
        assert!(app.sync_loading);
        // Picked while that fetch is in flight: fetched once it lands.
        let _ = app.update(choose_year(year - 2));
        assert_eq!(app.cascade_pending_year, Some(YearOption::Specific(year - 2)));
        assert!(app.cell_fx.is_empty(), "no cascade before the data arrives");

        let _ = app.update(Message::SyncCompleted(Ok(sync_for_year("octocat", year - 1))));
        assert!(app.sync_loading, "follow-up fetch for the selected year");
        assert!(!app.cell_fx.live_kinds().contains(&FxKind::Cascade));

        let _ = app.update(Message::SyncCompleted(Ok(sync_for_year("octocat", year - 2))));
        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Cascade]);
        assert!(!app.cell_fx.live_kinds().contains(&FxKind::Refresh));
        assert_eq!(app.cascade_pending_year, None);
    }

    #[test]
    fn sync_error_clears_cascade_flag() {
        let mut app = synced_ready_app();
        let year = app.today.year() - 1;
        let _ = app.update(choose_year(year));
        assert_eq!(app.cascade_pending_year, Some(YearOption::Specific(year)));

        let _ = app.update(Message::SyncCompleted(Err("network error".to_string())));
        assert_eq!(app.cascade_pending_year, None);

        let _ = app.update(Message::SubmitFetch);
        assert!(app.sync_loading);
        let _ = app.update(Message::SyncCompleted(Ok(sync_for_year("octocat", year))));
        assert!(!app.cell_fx.live_kinds().contains(&FxKind::Cascade));
    }

    #[test]
    fn boot_splash_dismissal_cascades_once() {
        let (mut app, _) = App::boot(test_services());
        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
            r"C:\ContribFillerTests\default-repo",
            0,
        ))));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("me"))));
        assert!(app.cell_fx.is_empty(), "the splash still covers the grid");

        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[]))));
        assert!(app.boot_splash_dismissed);
        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Cascade]);

        // Later settles never replay the boot cascade.
        let _ = app.update(Message::SubmitFetch);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[]))));
        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Cascade]);
    }

    /// Moves the current refresh's start into the past: `update` reads the real clock, so
    /// ticking frames cannot make a reply count as slow.
    fn backdate_refresh(app: &mut App, ago_ms: u64) {
        let started = Instant::now()
            .checked_sub(Duration::from_millis(ago_ms))
            .expect("instant in range");
        app.refresh_veil = RefreshVeil::default();
        app.refresh_veil.start(started);
    }

    /// A reply for "octocat" that adds three contributions yesterday.
    fn changed_sync(app: &App) -> ContributionsResponse {
        let date = days_ago(app, 1);
        sample_sync("octocat", &[(&date, 3)])
    }

    #[test]
    fn refresh_veil_starts_on_submit_fetch_after_boot() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        assert!(app
            .refresh_veil
            .shows_loading(app.fx_now + Duration::from_millis(200)));
        assert!(app.needs_animation_frames());
    }

    #[test]
    fn a_slow_refresh_dims_the_heatmap() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        assert_eq!(app.heatmap_program().veil.dim, 0.0);
        tick_frames(&mut app, 25);
        assert!(app.heatmap_program().veil.dim > 0.0);
    }

    #[test]
    fn fast_refresh_crossfades_changed_cells_without_cascade() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        let reply = changed_sync(&app);
        let _ = app.update(Message::SyncCompleted(Ok(reply)));

        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Refresh]);
        assert!(app.last_synced_at.is_some());
        assert_eq!(app.refresh_veil.status(app.fx_now), RefreshStatus::Updated);
    }

    #[test]
    fn unchanged_refresh_spawns_nothing() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));

        assert!(app.cell_fx.is_empty());
        assert!(app.total_tween.is_none());
    }

    #[test]
    fn refresh_counts_total_up() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        let reply = changed_sync(&app);
        let _ = app.update(Message::SyncCompleted(Ok(reply)));

        assert!(app.total_tween.is_some());
        assert_eq!(app.displayed_total(app.fx_now), Some(0));
        tick_frames(&mut app, 40);
        assert_eq!(app.displayed_total(app.fx_now), Some(3));
        assert!(app.total_tween.is_none());
    }

    #[test]
    fn year_change_keeps_cascade_and_skips_crossfade() {
        let mut app = synced_ready_app();
        let year = app.today.year() - 1;
        let _ = app.update(choose_year(year));
        let date = format!("{year}-06-10");
        let reply = ContributionsResponse {
            year: year.to_string(),
            ..sample_sync("octocat", &[(&date, 3)])
        };
        let _ = app.update(Message::SyncCompleted(Ok(reply)));

        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Cascade]);
        assert!(app.total_tween.is_none(), "no previous total for this year");
        assert_eq!(app.displayed_total(app.fx_now), Some(3));
    }

    #[test]
    fn failed_refresh_undims_and_reports_failed() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        backdate_refresh(&mut app, 1000);
        let _ = app.update(Message::SyncCompleted(Err("network error".to_string())));

        assert_eq!(app.refresh_veil.status(app.fx_now), RefreshStatus::Failed);
        assert_eq!(app.refresh_veil.dim(app.fx_now, false), 1.0);
        assert!(app.cell_fx.is_empty());
        assert!(app.last_synced_at.is_none());
        tick_frames(&mut app, 40);
        assert_eq!(app.refresh_veil.dim(app.fx_now, false), 0.0);
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn reduced_motion_refresh_snaps() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::ToggleReducedMotion);
        let _ = app.update(Message::SubmitFetch);
        let reply = changed_sync(&app);
        let _ = app.update(Message::SyncCompleted(Ok(reply)));

        assert!(app.cell_fx.is_empty());
        assert!(app.total_tween.is_none());
        assert_eq!(app.displayed_total(app.fx_now), Some(3));
    }

    #[test]
    fn enabling_reduced_motion_ends_a_running_count_up() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        let reply = changed_sync(&app);
        let _ = app.update(Message::SyncCompleted(Ok(reply)));
        let _ = app.update(Message::ToggleReducedMotion);

        assert!(app.total_tween.is_none());
        assert_eq!(app.displayed_total(app.fx_now), Some(3));
    }

    #[test]
    fn refresh_settles_to_zero_idle_frames() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        backdate_refresh(&mut app, 200);
        let reply = changed_sync(&app);
        let _ = app.update(Message::SyncCompleted(Ok(reply)));
        assert!(app.needs_animation_frames());

        tick_frames(&mut app, 60);
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn year_change_during_refresh_keeps_loading() {
        let replies: [fn(i32) -> Result<ContributionsResponse, String>; 2] = [
            |year| Ok(sync_for_year("octocat", year)),
            |_| Err("network error".to_string()),
        ];
        for reply in replies {
            let mut app = synced_ready_app();
            let year = app.today.year();
            let _ = app.update(Message::SubmitFetch);
            backdate_refresh(&mut app, 1000);
            let _ = app.update(choose_year(year - 1));
            assert!(app.year_refetch_pending);

            let _ = app.update(Message::SyncCompleted(reply(year)));

            assert!(app.sync_loading, "follow-up fetch for the selected year");
            for at in (0..=200).step_by(10) {
                let now = app.fx_now + Duration::from_millis(at);
                assert!(app.refresh_veil.shows_loading(now), "{at} ms");
                assert_eq!(app.refresh_veil.status(now), RefreshStatus::Loading, "{at} ms");
                assert_eq!(app.refresh_veil.dim(now, false), 1.0, "{at} ms");
            }
        }
    }

    #[test]
    fn superseded_reply_without_follow_up_settles() {
        let replies: [fn(i32) -> Result<ContributionsResponse, String>; 2] = [
            |year| Ok(sync_for_year("octocat", year)),
            |_| Err("network error".to_string()),
        ];
        for reply in replies {
            let mut app = synced_ready_app();
            let year = app.today.year();
            let _ = app.update(Message::SubmitFetch);
            backdate_refresh(&mut app, 1000);
            let _ = app.update(choose_year(year - 1));
            // PAT mode cannot refetch on its own: the token is gone.
            app.auth_mode = AuthMode::Pat;

            let _ = app.update(Message::SyncCompleted(reply(year)));

            assert!(!app.sync_loading);
            assert!(!app.refresh_veil.shows_loading(app.fx_now));
            tick_frames(&mut app, 60);
            assert!(!app.needs_animation_frames());
        }
    }

    #[test]
    fn restart_before_reveal_cancels_scheduled_crossfade() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        backdate_refresh(&mut app, 200);
        let reply = changed_sync(&app);
        let _ = app.update(Message::SyncCompleted(Ok(reply)));
        assert!(app.pending_reveal.is_some_and(|reveal| reveal > app.fx_now));
        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Refresh]);
        assert!(app.total_tween.is_some());

        // SubmitFetch is ignored during the hold, so the restart uses the unguarded refetch
        // path. It leaves cell FX alone, unlike a year change, which clears them first.
        let _ = app.update(Message::RefetchAfterPush);

        assert!(app.sync_loading);
        assert!(!app.cell_fx.live_kinds().contains(&FxKind::Refresh));
        assert!(app.total_tween.is_none());
        assert!(app.refresh_veil.shows_loading(app.fx_now));
    }

    #[test]
    fn spinner_keeps_turning_through_the_minimum_hold() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        backdate_refresh(&mut app, 200);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
        tick_frames(&mut app, 5);

        assert!(app.refresh_veil.shows_loading(app.fx_now), "still holding");
        assert!(app.anim.spinner_phase > 0.0);
    }

    #[test]
    fn stale_frame_tick_does_not_rewind_reveal() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        backdate_refresh(&mut app, 1000);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
        // A frame instant delivered late, from before the reply, must not move the clock back.
        let _ = app.update(Message::AnimationTick(app.fx_now - Duration::from_millis(5)));

        assert!(!app.refresh_veil.shows_loading(app.fx_now));
    }

    #[test]
    fn submit_fetch_is_ignored_during_the_hold() {
        let mut app = synced_ready_app();
        let _ = app.update(Message::SubmitFetch);
        backdate_refresh(&mut app, 200);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("octocat", &[]))));
        assert!(app.refresh_veil.shows_loading(app.fx_now), "the hold is still running");

        let _ = app.update(Message::SubmitFetch);

        assert!(!app.sync_loading, "a press during the hold starts no fetch");
    }

    #[test]
    fn account_fetch_after_the_splash_starts_the_veil() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("me"))));
        assert!(app.sync_loading, "late boot fetch dispatched");
        assert!(app
            .refresh_veil
            .shows_loading(app.fx_now + Duration::from_millis(200)));
    }

    #[test]
    fn boot_sync_with_data_does_not_crossfade() {
        let (mut app, _) = App::boot(test_services());
        pin_mid_year(&mut app);
        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
            r"C:\ContribFillerTests\default-repo",
            0,
        ))));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("me"))));
        let date = days_ago(&app, 1);
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[(&date, 3)]))));

        assert!(app.boot_splash_dismissed);
        assert_eq!(app.displayed_total(app.fx_now), Some(3), "the reply changed the grid");
        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Cascade]);
        assert!(app.total_tween.is_none());
    }

    #[test]
    fn push_success_celebrates_visible_pushed_days() {
        let mut app = synced_ready_app();
        let d1 = days_ago(&app, 1);
        let d2 = days_ago(&app, 2);
        app.pending_push
            .record_batch("b1", BTreeMap::from([(d1, 2), (d2, 3)]));
        app.rebuild_heatmap_grid();

        app.session.activity_start(ActivityKind::Push);
        let _ = app.update(push_ok());

        assert!(app.cell_fx.live_kinds().contains(&FxKind::Celebration));
    }

    #[test]
    fn push_failure_keeps_pending_and_spawns_nothing() {
        let mut app = synced_ready_app();
        let d = days_ago(&app, 1);
        app.pending_push
            .record_batch("b1", BTreeMap::from([(d.clone(), 3)]));
        app.rebuild_heatmap_grid();

        app.session.activity_start(ActivityKind::Push);
        let _ = app.update(Message::PushCompleted(Err("push rejected".to_string())));

        assert_eq!(app.pending_dates, BTreeSet::from([d]));
        assert!(app.cell_fx.is_empty());
    }

    #[test]
    fn clear_draft_shatters_visible_cells() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::ToggleOnlyEmptyCells);
        app.draft_counts.insert(days_ago(&app, 1), 4);
        app.draft_counts.insert(days_ago(&app, 3), 2);
        app.rebuild_heatmap_grid();

        let t0 = Instant::now();
        app.clear_draft_hold.start(t0);
        frames_for(&mut app, t0, 950);

        assert!(app.year_draft_is_empty());
        assert!(app.cell_fx.live_kinds().contains(&FxKind::ClearAll));
    }

    #[test]
    fn select_year_drops_running_effects_of_the_old_year() {
        let mut app = settled_boot_app();
        let _ = app.update(Message::ToggleOnlyEmptyCells);
        app.draft_counts.insert(days_ago(&app, 3), 2);
        app.rebuild_heatmap_grid();
        let t0 = Instant::now();
        app.clear_draft_hold.start(t0);
        frames_for(&mut app, t0, 950);
        let _ = app.update(Message::HeatmapPaint(days_ago(&app, 1), PaintOrigin::Press));
        let kinds = app.cell_fx.live_kinds();
        assert!(kinds.contains(&FxKind::Paint) && kinds.contains(&FxKind::ClearAll));

        // PAT mode cannot refetch, so the year switch cascades right away.
        let _ = app.update(Message::SetAuthMode(AuthMode::Pat));
        let _ = app.update(choose_year(app.today.year() - 1));

        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Cascade]);
    }

    #[test]
    fn autofill_text_pixel_and_streak_match_preview_plan_on_apply() {
        let mut app = synced_ready_app();
        app.only_empty_cells = false;
        app.rebuild_heatmap_grid();

        let _ = app.update(Message::OpenAutoFillModal);
        assert!(!app.autofill_modal.only_empty_cells);

        // TextPixel mode
        let _ = app.update(Message::AutoFillSelectMode(AutoFillMode::TextPixel));
        let _ = app.update(Message::AutoFillPixelTextInput("hi!".to_string()));
        let _ = app.update(Message::AutoFillDensitySlider(100));
        let expected_pixel = compute_autofill_preview_and_draft(
            &app.autofill_modal,
            &app.fetched_days,
            &app.draft_counts,
            &app.effective_locked_dates(),
            Some(&app.heatmap_grid.range_start),
            Some(&app.heatmap_grid.range_end),
            app.today,
            app.autofill_modal.preview_seed,
        )
        .expect("pixel preview");
        assert!(expected_pixel.projected_added_commits > 0);

        let _ = app.update(Message::ApplyAutoFill);
        assert!(!app.autofill_modal.open);
        assert_eq!(app.draft_counts, expected_pixel.next_draft);
        assert_eq!(
            app.heatmap_grid.total_planned,
            expected_pixel.projected_added_commits
        );

        // Streak mode on top of existing draft
        app.draft_counts.clear();
        app.rebuild_heatmap_grid();
        let _ = app.update(Message::OpenAutoFillModal);
        let _ = app.update(Message::AutoFillSelectMode(AutoFillMode::Streak));
        let _ = app.update(Message::AutoFillDensitySlider(40));
        let _ = app.update(Message::AutoFillToggleReduceWeekends(true));
        let expected_streak = compute_autofill_preview_and_draft(
            &app.autofill_modal,
            &app.fetched_days,
            &app.draft_counts,
            &app.effective_locked_dates(),
            Some(&app.heatmap_grid.range_start),
            Some(&app.heatmap_grid.range_end),
            app.today,
            app.autofill_modal.preview_seed,
        )
        .expect("streak preview");
        assert!(expected_streak.projected_added_commits > 0);

        let _ = app.update(Message::ApplyAutoFill);
        assert!(!app.autofill_modal.open);
        assert_eq!(app.draft_counts, expected_streak.next_draft);
        assert_eq!(
            app.heatmap_grid.total_planned,
            expected_streak.projected_added_commits
        );
    }

    #[test]
    fn autofill_toggle_only_empty_cells_syncs_and_enforces_lock_guard() {
        let mut app = settled_boot_app();
        app.only_empty_cells = false;
        app.sync_username_input = "octocat".to_string();
        app.sync_result = None;
        app.rebuild_heatmap_grid();

        let _ = app.update(Message::OpenAutoFillModal);
        assert!(app.autofill_modal.open);
        assert!(!app.autofill_modal.only_empty_cells);

        // Turning "Chỉ tô ô trống" back ON inside the modal syncs `app.only_empty_cells`
        // and causes `ApplyAutoFill` to stop at the `lock_unverified` guard.
        let _ = app.update(Message::AutoFillToggleOnlyEmptyCells(true));
        assert!(app.only_empty_cells);
        assert!(app.autofill_modal.only_empty_cells);

        let _ = app.update(Message::ApplyAutoFill);
        assert!(app.autofill_modal.open);
        assert!(app.draft_counts.is_empty());
        assert!(app.toasts.has_active());

        // When synced, locked dates stay untouched by Auto-fill.
        let locked_day = days_ago(&app, 1);
        app.sync_result = Some(sample_sync("octocat", &[(&locked_day, 5)]));
        app.rebuild_heatmap_grid();
        let _ = app.update(Message::AutoFillSelectMode(AutoFillMode::Streak));
        let _ = app.update(Message::AutoFillDensitySlider(100));
        let _ = app.update(Message::ApplyAutoFill);
        assert!(!app.autofill_modal.open);
        assert!(!app.draft_counts.contains_key(&locked_day));
        assert!(!app.draft_counts.is_empty());
    }

    fn crc32_ieee(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    fn adler32(data: &[u8]) -> u32 {
        const MOD_ADLER: u32 = 65_521;
        let mut s1: u32 = 1;
        let mut s2: u32 = 0;
        for &b in data {
            s1 = (s1 + u32::from(b)) % MOD_ADLER;
            s2 = (s2 + s1) % MOD_ADLER;
        }
        (s2 << 16) | s1
    }

    fn push_png_chunk(out: &mut Vec<u8>, chunk_type: [u8; 4], data: &[u8]) {
        let len = u32::try_from(data.len()).expect("png chunk len");
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&chunk_type);
        out.extend_from_slice(data);
        let mut crc_input = Vec::with_capacity(4 + data.len());
        crc_input.extend_from_slice(&chunk_type);
        crc_input.extend_from_slice(data);
        out.extend_from_slice(&crc32_ieee(&crc_input).to_be_bytes());
    }

    pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
        let row_bytes = (width as usize) * 4;
        assert_eq!(rgba.len(), row_bytes * (height as usize));

        let mut raw_scanlines = Vec::with_capacity((row_bytes + 1) * (height as usize));
        for row in rgba.chunks_exact(row_bytes) {
            raw_scanlines.push(0); // filter type 0 (None)
            raw_scanlines.extend_from_slice(row);
        }

        let mut zlib = Vec::with_capacity(raw_scanlines.len() + 64);
        zlib.extend_from_slice(&[0x78, 0x01]);
        let chunks: Vec<&[u8]> = if raw_scanlines.is_empty() {
            vec![&[][..]]
        } else {
            raw_scanlines.chunks(65_535).collect()
        };
        for (idx, block) in chunks.iter().enumerate() {
            let is_last = idx + 1 == chunks.len();
            zlib.push(u8::from(is_last));
            let len = u16::try_from(block.len()).expect("deflate stored block <= 65535");
            zlib.extend_from_slice(&len.to_le_bytes());
            zlib.extend_from_slice(&(!len).to_le_bytes());
            zlib.extend_from_slice(block);
        }
        zlib.extend_from_slice(&adler32(&raw_scanlines).to_be_bytes());

        let mut png = Vec::with_capacity(zlib.len() + 64);
        png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

        let mut ihdr = [0u8; 13];
        ihdr[0..4].copy_from_slice(&width.to_be_bytes());
        ihdr[4..8].copy_from_slice(&height.to_be_bytes());
        ihdr[8] = 8; // bit depth
        ihdr[9] = 6; // RGBA
        push_png_chunk(&mut png, *b"IHDR", &ihdr);
        push_png_chunk(&mut png, *b"IDAT", &zlib);
        push_png_chunk(&mut png, *b"IEND", &[]);
        png
    }

    fn render_app_to_png(app: &App, path: &std::path::Path) {
        use iced_runtime::core::renderer::Headless as _;
        use iced_runtime::user_interface::{Cache, UserInterface};

        theme::register_bundled_fonts_for_test();
        let width: u32 = 1360;
        let height: u32 = 900;
        let size = iced::Size::new(width as f32, height as f32);
        let mut renderer: iced::Renderer =
            crate::theme::test_renderer(13.0);
        let app_theme = theme::dark_theme();
        let mut ui = UserInterface::build(app.view(), size, Cache::new(), &mut renderer);
        ui.draw(
            &mut renderer,
            &app_theme,
            &iced_runtime::core::renderer::Style {
                text_color: role::LABEL,
            },
            iced::mouse::Cursor::Unavailable,
        );
        let rgba = renderer.screenshot(
            iced::Size::new(width, height),
            1.0,
            role::BACKDROP_BASE,
        );
        drop(ui);
        let png = encode_rgba_png(width, height, &rgba);
        std::fs::write(path, png).expect("write snapshot png");
    }

    #[test]
    fn png_encoder_writes_valid_rgba_png_and_renders_snapshots_when_enabled() {
        let sample = encode_rgba_png(2, 1, &[13, 17, 23, 255, 57, 211, 83, 255]);
        assert_eq!(&sample[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&sample[12..16], b"IHDR");
        assert!(sample.windows(4).any(|w| w == b"IDAT"));
        assert_eq!(&sample[sample.len() - 8..sample.len() - 4], b"IEND");

        if std::env::var_os("GIT_CANVAS_RENDER_SNAPSHOTS").is_none() {
            return;
        }

        let out_dir = std::env::var_os("GIT_CANVAS_RENDER_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("git-canvas-renders"));
        std::fs::create_dir_all(&out_dir).expect("create renders dir");

        let make_repo_status = |ahead: u32, total: u32| RepoStatus {
            repo_path: r"E:\Work\Dump-repo".to_string(),
            exists: true,
            is_git_repo: true,
            branch: Some("main".to_string()),
            is_detached_head: false,
            head_sha: Some("abc1234".to_string()),
            author_name: "ThuanTran260".to_string(),
            author_email: "thuantran260@users.noreply.github.com".to_string(),
            remote_url: Some("https://github.com/ThuanTran260/Dump-repo.git".to_string()),
            remote_repo_label: Some("ThuanTran260/Dump-repo".to_string()),
            ahead_count: ahead,
            behind_count: 0,
            has_upstream: true,
            is_working_tree_clean: true,
            tracked_file_count: 0,
            total_commit_count: total,
            unsafe_config_key: None,
            latest_batch: None,
        };

        // 1. Main UI with @ThuanTran260, 540 planned commits, Step 4 amber >500 warning + table
        {
            let mut app = settled_boot_app();
            let mut cfg = sample_config_and_status(r"E:\Work\Dump-repo", 0);
            cfg.config.github_username = "ThuanTran260".to_string();
            cfg.status = make_repo_status(0, 12);
            let _ = app.update(Message::RepoConfigLoaded(Ok(cfg)));
            let mut acc = gh_account(Some("ThuanTran260"));
            acc.name = Some("ThuanTran260".to_string());
            let _ = app.update(Message::AccountStatusLoaded(acc));
            let _ = app.update(Message::SetAuthMode(AuthMode::Gh));

            let mut existing_days = Vec::new();
            for offset in [40i64, 38, 35, 29, 21, 14, 7] {
                existing_days.push((days_ago(&app, offset), 4));
            }
            let existing_refs: Vec<(String, u32)> = existing_days;
            let borrowed: Vec<(&str, u32)> =
                existing_refs.iter().map(|(d, c)| (d.as_str(), *c)).collect();
            let mut sync = sample_sync("ThuanTran260", &borrowed);
            sync.total_contributions = 1683;
            let _ = app.update(Message::SyncCompleted(Ok(sync)));

            for i in 0..90i64 {
                let d = days_ago(&app, i + 50);
                app.draft_counts.insert(d, 6);
            }
            app.rebuild_heatmap_grid();
            assert_eq!(app.heatmap_grid.total_planned, 540);

            let _ = app.update(Message::ProceedToCommitsFromDraft);
            let mut planned_commits = Vec::with_capacity(540);
            for idx in 0..540 {
                let d = days_ago(&app, (idx % 90) as i64 + 50);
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
            render_app_to_png(&app, &out_dir.join("main_ui_540.png"));
        }

        // 2. Auto-fill Modal open (TextPixel / HELLO preview)
        {
            let mut app = settled_boot_app();
            let mut cfg = sample_config_and_status(r"E:\Work\Dump-repo", 0);
            cfg.config.github_username = "ThuanTran260".to_string();
            cfg.status = make_repo_status(0, 12);
            let _ = app.update(Message::RepoConfigLoaded(Ok(cfg)));
            let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("ThuanTran260"))));
            let _ = app.update(Message::SyncCompleted(Ok(sample_sync("ThuanTran260", &[]))));
            tick_frames(&mut app, 45);

            let _ = app.update(Message::OpenAutoFillModal);
            let _ = app.update(Message::AutoFillSelectMode(AutoFillMode::TextPixel));
            let _ = app.update(Message::AutoFillPixelTextInput("HELLO".to_string()));
            render_app_to_png(&app, &out_dir.join("autofill_modal.png"));
        }

        // 3. Boot & Initial Sync (Step 1)
        {
            let (mut app, _) = App::boot(test_services());
            pin_mid_year(&mut app);
            let mut cfg = sample_config_and_status(r"E:\Work\Dump-repo", 0);
            cfg.config.github_username = "ThuanTran260".to_string();
            cfg.status = make_repo_status(0, 12);
            let _ = app.update(Message::RepoConfigLoaded(Ok(cfg)));
            let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("ThuanTran260"))));
            app.anim.spinner_phase = 0.28;
            app.anim.shimmer_phase = 0.42;
            render_app_to_png(&app, &out_dir.join("boot_step1.png"));
        }

        // 4. Step 5 Push active with target_repo_card shimmer
        {
            let mut app = settled_boot_app();
            let mut cfg = sample_config_and_status(r"E:\Work\Dump-repo", 12);
            cfg.config.github_username = "ThuanTran260".to_string();
            cfg.status = make_repo_status(12, 24);
            let _ = app.update(Message::RepoConfigLoaded(Ok(cfg)));
            let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("ThuanTran260"))));
            let _ = app.update(Message::SyncCompleted(Ok(sample_sync("ThuanTran260", &[]))));
            let _ = app.update(Message::SelectStep(StepId::Push));
            tick_frames(&mut app, 45);

            let _ = app.update(Message::ToggleReducedMotion);
            let _ = app.update(Message::ToggleDrawer(DrawerTab::Repo));
            let _ = app.update(Message::ToggleReducedMotion);
            app.session.activity_start(ActivityKind::Push);
            app.anim.shimmer_phase = 0.45;
            app.anim.spinner_phase = 0.35;
            render_app_to_png(&app, &out_dir.join("step5_push_active.png"));
        }
    }

    const SCREEN: iced::Size<u32> = iced::Size {
        width: 1920,
        height: 1009,
    };

    /// Records the app's current view, as the window does before presenting it.
    fn record(
        app: &App,
        size: iced::Size,
        cache: iced_runtime::user_interface::Cache,
        renderer: &mut iced::Renderer,
    ) -> iced_runtime::user_interface::Cache {
        use iced_runtime::user_interface::UserInterface;

        let mut ui = UserInterface::build(app.view(), size, cache, renderer);
        ui.draw(
            renderer,
            &theme::dark_theme(),
            &iced_runtime::core::renderer::Style {
                text_color: role::LABEL,
            },
            iced::mouse::Cursor::Unavailable,
        );
        ui.into_cache()
    }

    fn headless() -> iced::Renderer {
        theme::register_bundled_fonts_for_test();
        crate::theme::test_renderer(13.0)
    }

    /// The vendored renderer draws a small damaged region into its own tile. Whatever the
    /// region cuts through, the result must be the same as redrawing the whole window.
    #[test]
    fn partial_redraw_matches_a_full_redraw() {
        use iced_tiny_skia::graphics::Viewport;

        let mut plain = settled_boot_app();
        let _ = plain.update(Message::SelectStep(StepId::Paint));
        tick_frames(&mut plain, 60);
        let mut drawer = settled_boot_app();
        let _ = drawer.update(Message::ToggleDrawer(DrawerTab::Guide));
        tick_frames(&mut drawer, 60);
        let mut modal = settled_boot_app();
        let _ = modal.update(Message::OpenAutoFillModal);
        modal
            .toasts
            .push(ToastKind::Success, "Đã đồng bộ", Instant::now());

        for (name, app) in [("plain", &plain), ("drawer", &drawer), ("modal", &modal)] {
            for scale in [1.0_f32, 1.25] {
                let physical = iced::Size::new(1360_u32, 860_u32);
                let viewport = Viewport::with_physical_size(physical, scale);
                let mut renderer = headless();
                let _ = record(app, viewport.logical_size(), Default::default(), &mut renderer);

                let mut mask = tiny_skia::Mask::new(physical.width, physical.height).unwrap();
                let mut full = tiny_skia::Pixmap::new(physical.width, physical.height).unwrap();
                let mut partial = full.clone();
                let window = iced::Rectangle::with_size(viewport.logical_size());
                theme::skia(&mut renderer).draw(&mut full.as_mut(), &mut mask, &viewport, &[window], role::BACKDROP_BASE);

                // Regions of uneven size that together cover the window.
                let (columns, rows) = (5_u8, 4_u8);
                let tile = iced::Size::new(
                    window.width / f32::from(columns),
                    window.height / f32::from(rows),
                );
                let regions: Vec<iced::Rectangle> = (0..rows)
                    .flat_map(|row| {
                        (0..columns).map(move |column| iced::Rectangle {
                            x: f32::from(column) * tile.width,
                            y: f32::from(row) * tile.height,
                            width: tile.width,
                            height: tile.height,
                        })
                    })
                    .collect();
                // One at a time: together they would count as a full redraw.
                for region in regions {
                    theme::skia(&mut renderer).draw(&mut partial.as_mut(), &mut mask, &viewport, &[region], role::BACKDROP_BASE);
                }

                let worst = full
                    .data()
                    .iter()
                    .zip(partial.data())
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap_or_default();
                let differing = full
                    .data()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(partial.data().as_chunks::<4>().0)
                    .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 2))
                    .count();
                // At 1:1 the results match. A fractional scale leaves invisible rounding
                // differences on antialiased edges, where a shifted glyph would be obvious.
                let allowed = if scale == 1.0 { 2 } else { 24 };
                let first = full
                    .data()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(partial.data().as_chunks::<4>().0)
                    .position(|(a, b)| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > allowed))
                    .map(|i| (i % physical.width as usize, i / physical.width as usize));
                assert!(
                    worst <= allowed,
                    "{name} @ {scale}: {differing} pixels differ, by up to {worst}, from {first:?}"
                );
            }
        }
    }

    /// Cost of real animations, with the damage the window would compute for each frame.
    /// `cargo test --release -p git-canvas-desktop frame_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "benchmark"]
    fn frame_cost() {
        use iced_tiny_skia::graphics::{damage, Viewport};

        let size = iced::Size::new(SCREEN.width as f32, SCREEN.height as f32);
        let viewport = Viewport::with_physical_size(SCREEN, 1.0);
        let mut pixels = tiny_skia::Pixmap::new(SCREEN.width, SCREEN.height).unwrap();
        let mut mask = tiny_skia::Mask::new(SCREEN.width, SCREEN.height).unwrap();
        let window = iced::Rectangle::with_size(size);

        let mut run = |name: &str, app: &mut App, start: &dyn Fn(&mut App)| {
            let mut renderer = headless();
            let mut cache = record(app, size, Default::default(), &mut renderer);
            theme::skia(&mut renderer).draw(&mut pixels.as_mut(), &mut mask, &viewport, &[window], role::BACKDROP_BASE);
            start(app);
            let (mut times, mut recorded) = (Vec::new(), 0.0);
            while times.len() < 60 {
                tick_frames(app, 1);
                let previous = theme::skia(&mut renderer).layers().to_vec();
                let begin = std::time::Instant::now();
                cache = record(app, size, cache, &mut renderer);
                recorded += begin.elapsed().as_secs_f64() * 1e3;
                let regions = damage::group(
                    damage::diff(
                        &previous,
                        theme::skia(&mut renderer).layers(),
                        |layer| vec![layer.bounds],
                        iced_tiny_skia::Layer::damage,
                    ),
                    window,
                );
                theme::skia(&mut renderer).draw(&mut pixels.as_mut(), &mut mask, &viewport, &regions, role::BACKDROP_BASE);
                times.push(begin.elapsed().as_secs_f64() * 1e3);
                if !app.needs_animation_frames() {
                    break;
                }
            }
            times.sort_by(f64::total_cmp);
            println!(
                "{name:<18} {:>3} frames  median {:5.2} ms  worst {:5.2} ms  (layout {:5.2} ms)",
                times.len(),
                times[times.len() / 2],
                times[times.len() - 1],
                recorded / times.len() as f64,
            );
        };

        let mut app = settled_boot_app();
        let _ = app.update(Message::SelectStep(StepId::Paint));
        tick_frames(&mut app, 60);
        run("step change", &mut app, &|app| {
            let _ = app.update(Message::SelectStep(StepId::Repo));
        });
        run("drawer open", &mut app, &|app| {
            let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        });
        run("drawer close", &mut app, &|app| {
            let _ = app.update(Message::CloseDrawer);
        });
        let (mut booting, _) = App::boot(test_services());
        run("loading", &mut booting, &|_| {});
        let mut open = settled_boot_app();
        let _ = open.update(Message::ToggleDrawer(DrawerTab::Guide));
        tick_frames(&mut open, 60);
        for (name, app) in [("full frame", &app), ("full, drawer open", &open)] {
            let mut renderer = headless();
            let _ = record(app, size, Default::default(), &mut renderer);
            theme::skia(&mut renderer).draw(&mut pixels.as_mut(), &mut mask, &viewport, &[window], role::BACKDROP_BASE);
            let begin = std::time::Instant::now();
            for _ in 0..20 {
                theme::skia(&mut renderer).draw(&mut pixels.as_mut(), &mut mask, &viewport, &[window], role::BACKDROP_BASE);
            }
            println!("{name:<18} {:5.2} ms", begin.elapsed().as_secs_f64() * 50.0);
        }
        let begin = std::time::Instant::now();
        let mut renderer = headless();
        let _ = record(&app, size, Default::default(), &mut renderer);
        println!("first frame record {:5.2} ms", begin.elapsed().as_secs_f64() * 1e3);
    }
}
