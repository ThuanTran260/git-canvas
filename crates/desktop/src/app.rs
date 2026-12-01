use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use git_canvas_core::calendar::{build_calendar_grid, CalendarGrid, YearOption};
use git_canvas_core::draft::paint_cell;
use git_canvas_core::models::DayContribution;
use git_canvas_core::services::AppServices;
use git_canvas_core::workflow::{
    compute_workflow_state, ActivityKind, StepId, WorkflowInput, WorkflowSession,
};
use iced::widget::{button, column, container, row, space, svg, text, Stack};
use iced::{Alignment, Border, Element, Length, Subscription, Task};

use crate::anim::AnimState;
use crate::icons;
use crate::theme::{self, colors};
use crate::widgets::heatmap::{heatmap_canvas, HeatmapCaches, HeatmapCanvas};
use crate::widgets::hold_button::{
    hold_confirm_button, HoldConfirmButton, HoldConfirmState, HoldTone,
};
use crate::widgets::timeline::progress_timeline;
use crate::widgets::toast::{toast_stack, ToastKind, ToastStack};

const HOLD_CONFIRM_DURATION: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone)]
pub enum Message {
    SelectStep(StepId),
    ToggleReducedMotion,
    TriggerPulse,
    ResetCounters,
    HeatmapPaint(String),
    HeatmapErase(String),
    HeatmapFocusDate(String),
    HeatmapBlur,
    ToggleOnlyEmptyCells,
    ClearHeatmapDraft,
    HoldStart,
    CancelAllHolds,
    ToggleDemoRunning,
    PushDemoToast(ToastKind),
    DismissToast(u64),
    AnimationTick(Instant),
}

pub struct App {
    pub services: Arc<AppServices>,
    pub session: WorkflowSession,
    pub anim: AnimState,
    pub today: NaiveDate,
    pub fetched_days: BTreeMap<String, DayContribution>,
    pub draft_counts: BTreeMap<String, u32>,
    pub only_empty_cells: bool,
    pub grid_revision: u64,
    pub heatmap_grid: CalendarGrid,
    pub heatmap_caches: HeatmapCaches,
    pub heatmap_focus_active: bool,
    pub focused_date: Option<String>,
    pub hold_confirm: HoldConfirmState,
    pub toasts: ToastStack,
}

fn hold_cancel_event(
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
        }) => Some(Message::CancelAllHolds),
        _ => None,
    }
}

impl App {
    pub fn boot(services: Arc<AppServices>) -> (Self, Task<Message>) {
        let today = chrono::Local::now().date_naive();
        let fetched_days = BTreeMap::new();
        let draft_counts = BTreeMap::new();
        let only_empty_cells = true;
        let heatmap_grid = build_calendar_grid(
            YearOption::LastYear,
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
            fetched_days,
            draft_counts,
            only_empty_cells,
            grid_revision: 1,
            heatmap_grid,
            heatmap_caches: HeatmapCaches::new(),
            heatmap_focus_active: false,
            focused_date,
            hold_confirm: HoldConfirmState::new(HOLD_CONFIRM_DURATION),
            toasts: ToastStack::default(),
        };
        (app, Task::none())
    }

    fn rebuild_heatmap_grid(&mut self) {
        self.heatmap_grid = build_calendar_grid(
            YearOption::LastYear,
            self.today,
            &self.fetched_days,
            &self.draft_counts,
            self.only_empty_cells,
        );
        self.grid_revision = self.grid_revision.saturating_add(1);
    }

    pub fn needs_animation_frames(&self) -> bool {
        self.anim.is_active()
            || self.session.running_activity().is_some()
            || self.hold_confirm.is_holding()
            || self.toasts.has_active()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = Vec::new();
        if self.needs_animation_frames() {
            subs.push(iced::window::frames().map(Message::AnimationTick));
        }
        if self.hold_confirm.is_holding() {
            subs.push(iced::event::listen_with(hold_cancel_event));
        }
        if subs.is_empty() {
            Subscription::none()
        } else {
            Subscription::batch(subs)
        }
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
            Message::ToggleReducedMotion => {
                self.heatmap_focus_active = false;
                self.anim.set_reduced_motion(!self.anim.reduced_motion);
            }
            Message::TriggerPulse => {
                self.heatmap_focus_active = false;
                let next_total = self.anim.commits_display().saturating_add(1);
                let next_ahead = self.anim.ahead_display().saturating_add(1);
                self.anim.set_repo_counters(next_total, next_ahead);
                self.anim.trigger_push_glow();
            }
            Message::ResetCounters => {
                self.heatmap_focus_active = false;
                self.anim.set_repo_counters(0, 0);
            }
            Message::HeatmapPaint(date) => {
                self.heatmap_focus_active = true;
                self.focused_date = Some(date.clone());
                if paint_cell(&mut self.draft_counts, &date, 4, self.session.is_repo_busy()) {
                    self.rebuild_heatmap_grid();
                    let planned = self.heatmap_grid.total_planned;
                    self.anim
                        .set_repo_counters(planned, self.anim.ahead_display());
                }
            }
            Message::HeatmapErase(date) => {
                self.heatmap_focus_active = true;
                self.focused_date = Some(date.clone());
                if paint_cell(&mut self.draft_counts, &date, 0, self.session.is_repo_busy()) {
                    self.rebuild_heatmap_grid();
                    let planned = self.heatmap_grid.total_planned;
                    self.anim
                        .set_repo_counters(planned, self.anim.ahead_display());
                }
            }
            Message::HeatmapFocusDate(date) => {
                self.heatmap_focus_active = true;
                self.focused_date = Some(date);
            }
            Message::HeatmapBlur => {
                self.heatmap_focus_active = false;
            }
            Message::ToggleOnlyEmptyCells => {
                self.heatmap_focus_active = false;
                self.only_empty_cells = !self.only_empty_cells;
                self.rebuild_heatmap_grid();
            }
            Message::ClearHeatmapDraft => {
                self.heatmap_focus_active = false;
                if !self.draft_counts.is_empty() {
                    self.draft_counts.clear();
                    self.rebuild_heatmap_grid();
                    self.anim.set_repo_counters(0, self.anim.ahead_display());
                    self.toasts
                        .push(ToastKind::Info, "Đã xóa toàn bộ ô nháp trên biểu đồ.", Instant::now());
                }
            }
            Message::HoldStart => {
                self.heatmap_focus_active = false;
                self.hold_confirm.start(Instant::now());
            }
            Message::CancelAllHolds => {
                self.hold_confirm.cancel();
            }
            Message::ToggleDemoRunning => {
                self.heatmap_focus_active = false;
                if self.session.running_activity().is_some() {
                    self.session.activity_end(ActivityKind::Execute, true);
                } else {
                    self.session.activity_start(ActivityKind::Execute);
                }
            }
            Message::PushDemoToast(kind) => {
                self.heatmap_focus_active = false;
                let msg = match kind {
                    ToastKind::Info => "Đã cập nhật trạng thái phiên làm việc.",
                    ToastKind::Success => "Thao tác hoàn tất an toàn.",
                    ToastKind::Error => "Không thể kết nối GitHub CLI.",
                };
                self.toasts.push(kind, msg, Instant::now());
            }
            Message::DismissToast(id) => {
                self.heatmap_focus_active = false;
                self.toasts.dismiss(id);
            }
            Message::AnimationTick(now) => {
                if self.hold_confirm.advance(now) {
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

    pub fn view(&self) -> Element<'_, Message> {
        let header = row![
            svg(icons::brand_handle()).width(24).height(24),
            text("GitHub Contribution Filler")
                .size(16)
                .color(colors::TEXT_PRIMARY),
            space::horizontal(),
            svg(icons::github_handle())
                .width(15)
                .height(15)
                .style(|_, _| svg::Style {
                    color: Some(colors::TEXT_MUTED)
                }),
            text("Native Pure Rust Studio")
                .size(12)
                .color(colors::TEXT_MUTED),
            button(
                row![
                    svg(icons::reduced_motion_handle())
                        .width(14)
                        .height(14)
                        .style(|_, _| svg::Style {
                            color: Some(colors::TEXT_PRIMARY)
                        }),
                    text(if self.anim.reduced_motion {
                        "Reduced Motion: ON"
                    } else {
                        "Reduced Motion: OFF"
                    })
                    .size(12),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .style(theme::secondary_button_style)
            .on_press(Message::ToggleReducedMotion),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let computed_wf = compute_workflow_state(&WorkflowInput {
            matched_sync_username: None,
            matched_sync_total_contributions: 0,
            repo_status: None,
            repo_ready: false,
            is_repo_healthy: false,
            account_authenticated: false,
            planned_commit_total: self.heatmap_grid.total_planned,
            preview_total_commits: None,
            last_created_batch_count: None,
        });

        let timeline_card = container(progress_timeline(
            &computed_wf.steps,
            &self.session,
            &self.anim,
            Message::SelectStep,
        ))
        .padding([14, 18])
        .width(Length::Fill)
        .style(theme::card_style);

        let mut legend = row![text("Mức heatmap:").size(12).color(colors::TEXT_MUTED)]
            .spacing(6)
            .align_y(Alignment::Center);
        for level_color in colors::HEATMAP_LEVELS {
            legend = legend.push(
                container(space::Space::new().width(14).height(14)).style(move |_| {
                    container::Style {
                        background: Some(iced::Background::Color(level_color)),
                        border: Border {
                            color: colors::BORDER,
                            width: 1.0,
                            radius: 3.0.into(),
                        },
                        ..container::Style::default()
                    }
                }),
            );
        }

        let default_repo = self
            .services
            .storage
            .paths()
            .default_repo_path
            .to_string_lossy();
        let status_icon = if self.anim.is_active() {
            icons::alert_handle()
        } else {
            icons::check_handle()
        };
        let status_color = if self.anim.is_active() {
            colors::ACCENT_BLUE
        } else {
            colors::ACCENT_GREEN
        };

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

        let body_card = container(
            column![
                row![
                    svg(icons::brand_handle()).width(40).height(40),
                    column![
                        text("Bảng tô Contribution Heatmap")
                            .size(18)
                            .color(colors::TEXT_PRIMARY),
                        text("Trái: tô nháp (giữ kéo liên tục) · Phải: xóa · Mũi tên + Space/Enter khi focus")
                            .size(12)
                            .color(colors::TEXT_MUTED),
                    ]
                    .spacing(3),
                    space::horizontal(),
                    text(format!(
                        "Nháp: {} commit",
                        self.heatmap_grid.total_planned
                    ))
                    .font(theme::MONO_FONT)
                    .size(12)
                    .color(colors::ACCENT_BLUE),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
                heatmap_view,
                row![
                    svg(icons::folder_handle())
                        .width(14)
                        .height(14)
                        .style(|_, _| svg::Style {
                            color: Some(colors::ACCENT_BLUE)
                        }),
                    svg(icons::chevron_right_handle())
                        .width(12)
                        .height(12)
                        .style(|_, _| svg::Style {
                            color: Some(colors::TEXT_MUTED)
                        }),
                    text(format!("Repo mặc định: {default_repo}"))
                        .font(theme::MONO_FONT)
                        .size(12)
                        .color(colors::TEXT_MUTED),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                row![
                    svg(status_icon)
                        .width(15)
                        .height(15)
                        .style(move |_, _| svg::Style {
                            color: Some(status_color)
                        }),
                    text(format!(
                        "ring={:.2} slide={:.1}px commits={} ahead={} glow={:.2} active={}",
                        self.anim.ring_pos,
                        self.anim.stage_slide_offset_px(),
                        self.anim.commits_display(),
                        self.anim.ahead_display(),
                        self.anim.push_glow,
                        self.needs_animation_frames()
                    ))
                    .font(theme::MONO_FONT)
                    .size(12)
                    .color(colors::TEXT_MUTED),
                    space::horizontal(),
                    legend,
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                row![
                    hold_confirm_button(
                        HoldConfirmButton::new(
                            &self.hold_confirm,
                            "Giữ 1.2s để xác nhận",
                            "Đang giữ...",
                            Message::HoldStart,
                            Message::CancelAllHolds,
                        )
                        .tone(HoldTone::Danger),
                        Length::Fixed(185.0),
                    ),
                    button(text(if self.session.running_activity().is_some() {
                        "Dừng Spinner"
                    } else {
                        "Demo Spinner"
                    }).size(13))
                        .style(theme::primary_button_style)
                        .on_press(Message::ToggleDemoRunning),
                    button(text(if self.only_empty_cells {
                        "Chỉ ô trống: ON"
                    } else {
                        "Chỉ ô trống: OFF"
                    }).size(13))
                        .style(theme::secondary_button_style)
                        .on_press(Message::ToggleOnlyEmptyCells),
                    button(text("Xóa nháp").size(13))
                        .style(theme::danger_button_style)
                        .on_press(Message::ClearHeatmapDraft),
                    button(text("Test Pulse").size(13))
                        .style(theme::secondary_button_style)
                        .on_press(Message::TriggerPulse),
                    button(text("Reset").size(13))
                        .style(theme::secondary_button_style)
                        .on_press(Message::ResetCounters),
                    button(text("Toast Info").size(13))
                        .style(theme::secondary_button_style)
                        .on_press(Message::PushDemoToast(ToastKind::Info)),
                    button(text("Toast Error").size(13))
                        .style(theme::danger_button_style)
                        .on_press(Message::PushDemoToast(ToastKind::Error)),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(14),
        )
        .padding(18)
        .width(Length::Fill)
        .style(theme::card_style);

        let main_layout = container(
            column![header, timeline_card, body_card]
                .spacing(14)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .padding(20)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(iced::Background::Color(colors::BG_CANVAS)),
            text_color: Some(colors::TEXT_PRIMARY),
            ..container::Style::default()
        });

        let mut root = Stack::new().width(Length::Fill).height(Length::Fill).push(main_layout);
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
        let _ = app.update(Message::HoldStart);
        assert!(app.hold_confirm.is_holding());
        assert!(app.needs_animation_frames());

        // Cancel immediately via Escape / Unfocused / Release handler
        let _ = app.update(Message::CancelAllHolds);
        assert!(!app.hold_confirm.is_holding());
        assert!(!app.needs_animation_frames());

        // Complete a hold cleanly and let resulting toast + push glow expire to idle
        let t0 = Instant::now();
        app.hold_confirm.start(t0);
        assert!(app.needs_animation_frames());
        let _ = app.update(Message::AnimationTick(t0 + Duration::from_millis(1250)));
        assert!(!app.hold_confirm.is_holding());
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

        let _ = app.update(Message::HoldStart);
        assert!(!app.heatmap_focus_active);
        let _ = app.update(Message::CancelAllHolds);
    }
}
