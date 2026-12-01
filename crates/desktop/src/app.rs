use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use git_canvas_core::calendar::{build_calendar_grid, CalendarGrid, YearOption};
use git_canvas_core::draft::paint_cell;
use git_canvas_core::models::{AuthMode, DayContribution, GitHubAccountStatus, GitHubRepoSummary, RepoStatus};
use git_canvas_core::services::{is_allowed_external_url, AppServices};
use git_canvas_core::workflow::{
    compute_workflow_state, resolve_target_repo_meta, RepoFocusTarget, StepId, WorkflowInput,
    WorkflowSession,
};
use iced::widget::{button, column, container, image, responsive, row, space, svg, text, Stack};
use iced::{Alignment, Border, Element, Length, Subscription, Task};

use crate::anim::AnimState;
use crate::icons;
use crate::theme::{self, colors};
use crate::views::guide_zone::{
    apply_window_resize, guide_zone_layout, responsive_chrome_state, should_use_drawer,
    GuideZoneProps,
};
use crate::views::paint_toolbar::{
    paint_toolbar, step_brush_count, PaintToolbarProps, MAX_BRUSH_COUNT, MIN_BRUSH_COUNT,
};
use crate::views::slim_header::{slim_header, SlimHeaderProps};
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
    pub account_status: Option<GitHubAccountStatus>,
    pub avatar_handle: Option<image::Handle>,
    pub repos: Vec<GitHubRepoSummary>,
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

        let app = Self {
            services,
            session: WorkflowSession::default(),
            anim: AnimState::default(),
            today,
            year_option,
            auth_mode: AuthMode::Gh,
            account_status: None,
            avatar_handle: None,
            repos: Vec::new(),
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
            clear_draft_hold: HoldConfirmState::new(CLEAR_DRAFT_HOLD_DURATION),
            action_hold: HoldConfirmState::new(ACTION_HOLD_DURATION),
            window_width: DEFAULT_WINDOW_WIDTH,
            guide_drawer_open: false,
            toasts: ToastStack::default(),
        };
        (app, Task::none())
    }

    fn rebuild_heatmap_grid(&mut self) {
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
        if self.is_any_holding() || self.guide_drawer_open {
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
                if prev_step != StepId::Repo {
                    self.anim
                        .start_stage_transition(StepId::Repo.index(), self.session.direction);
                }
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
                self.toasts.push(
                    ToastKind::Info,
                    "Hộp thoại Auto-fill ô trống sẽ được mở ở bước hoàn thiện Stage 3.",
                    Instant::now(),
                );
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

    fn view_stage_placeholder(&self) -> Element<'_, Message> {
        let step = self.session.selected_step_id;
        let (title, summary) = match step {
            StepId::Sync => (
                "Bước 1/5 · Đồng bộ biểu đồ GitHub",
                "Khu vực cấu hình phương thức xác thực (GitHub CLI / Public / PAT RAM) và tải lịch sử đóng góp.",
            ),
            StepId::Repo => (
                "Bước 2/5 · Thiết lập Repo đích",
                "Khu vực chọn thư mục repository riêng, kiểm tra email tác giả và liên kết remote origin.",
            ),
            StepId::Paint => (
                "Bước 3/5 · Tô & Auto-fill trên Heatmap",
                "Sử dụng lưới heatmap và thanh công cụ tô phía trên để lên kế hoạch commit nháp theo từng ngày.",
            ),
            StepId::Commits => (
                "Bước 4/5 · Cấu hình giờ & Tạo Commit cục bộ",
                "Khu vực chọn khung giờ, mẫu message, xem trước dry-run, tạo commit cục bộ và hoàn tác đợt gần nhất.",
            ),
            StepId::Push => (
                "Bước 5/5 · Kiểm tra & Push lên GitHub",
                "Khu vực kiểm tra an toàn 4 lớp và giữ nút xác nhận để đẩy commit lên GitHub.",
            ),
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

        if step == StepId::Repo {
            let default_repo = self
                .services
                .storage
                .paths()
                .default_repo_path
                .to_string_lossy();
            footer = footer
                .push(
                    text(format!("Mặc định: {default_repo}"))
                        .font(theme::MONO_FONT)
                        .size(11)
                        .color(colors::TEXT_MUTED),
                )
                .push(
                    button(text("Kiểm tra bước 2").size(12))
                        .padding([5, 10])
                        .style(theme::secondary_button_style)
                        .on_press(Message::FocusRepoStep(RepoFocusTarget::Repo)),
                );
        } else if step == StepId::Push {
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

        container(
            column![
                text(format!("STEP {}/5", step.as_u8()))
                    .font(theme::MONO_FONT)
                    .size(11)
                    .color(colors::ACCENT_BLUE),
                text(title).size(15).color(colors::TEXT_PRIMARY),
                text(summary).size(12).color(colors::TEXT_MUTED),
                footer,
            ]
            .spacing(8),
        )
        .padding([14, 18])
        .width(Length::Fill)
        .style(theme::card_style)
        .into()
    }

    fn view_left_column(&self, matched_sync_username: Option<&str>) -> Element<'_, Message> {
        let is_git_repo = self.repo_status.as_ref().is_some_and(|s| s.is_git_repo);
        let computed_wf = compute_workflow_state(&WorkflowInput {
            matched_sync_username,
            matched_sync_total_contributions: 0,
            repo_status: self.repo_status.as_ref(),
            repo_ready: is_git_repo,
            is_repo_healthy: false,
            account_authenticated: self
                .account_status
                .as_ref()
                .is_some_and(|a| a.authenticated),
            planned_commit_total: self.heatmap_grid.total_planned,
            preview_total_commits: None,
            last_created_batch_count: None,
        });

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
        let stage_card = self.view_stage_placeholder();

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
        let matched_sync_username = self
            .account_status
            .as_ref()
            .filter(|a| a.authenticated)
            .and_then(|a| a.login.as_deref());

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
    fn hold_confirm_and_toast_expiry_activate_and_settle_to_idle() {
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

        // FocusRepoStep clears guide_drawer_open BEFORE jumping to Step 2
        let _ = app.update(Message::WindowResized(980.0));
        let _ = app.update(Message::ToggleGuideDrawer);
        assert!(app.guide_drawer_open);
        let _ = app.update(Message::FocusRepoStep(RepoFocusTarget::Origin));
        assert!(!app.guide_drawer_open);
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
