use std::sync::Arc;
use std::time::Instant;

use git_canvas_core::services::AppServices;
use git_canvas_core::workflow::{StepId, WorkflowSession};
use iced::widget::{button, column, container, row, space, svg, text};
use iced::{Alignment, Border, Element, Length, Subscription, Task};

use crate::anim::AnimState;
use crate::icons::{self, StepIconKind};
use crate::theme::{self, colors};

#[derive(Debug, Clone)]
pub enum Message {
    SelectStep(StepId),
    ToggleReducedMotion,
    TriggerPulse,
    ResetCounters,
    AnimationTick(Instant),
}

pub struct App {
    pub services: Arc<AppServices>,
    pub session: WorkflowSession,
    pub anim: AnimState,
}

impl App {
    pub fn boot(services: Arc<AppServices>) -> (Self, Task<Message>) {
        let app = Self {
            services,
            session: WorkflowSession::default(),
            anim: AnimState::default(),
        };
        (app, Task::none())
    }

    pub fn needs_animation_frames(&self) -> bool {
        self.anim.is_active() || self.session.running_activity().is_some()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        if self.needs_animation_frames() {
            iced::window::frames().map(Message::AnimationTick)
        } else {
            Subscription::none()
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectStep(step) => {
                self.session.select_step(step);
                self.anim
                    .start_stage_transition(step.index(), self.session.direction);
            }
            Message::ToggleReducedMotion => {
                self.anim.set_reduced_motion(!self.anim.reduced_motion);
            }
            Message::TriggerPulse => {
                let next_total = self.anim.commits_display().saturating_add(1);
                let next_ahead = self.anim.ahead_display().saturating_add(1);
                self.anim.set_repo_counters(next_total, next_ahead);
                self.anim.trigger_push_glow();
            }
            Message::ResetCounters => {
                self.anim.set_repo_counters(0, 0);
            }
            Message::AnimationTick(now) => {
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

        let mut step_pills = row![].spacing(8).align_y(Alignment::Center);
        for (idx, step) in StepId::all().into_iter().enumerate() {
            if idx > 0 {
                step_pills = step_pills.push(
                    svg(icons::chevron_right_handle())
                        .width(12)
                        .height(12)
                        .style(|_, _| svg::Style {
                            color: Some(colors::TEXT_MUTED),
                        }),
                );
            }
            let selected = self.session.selected_step_id == step;
            let icon_color = if selected {
                colors::ACCENT_GREEN
            } else {
                colors::TEXT_MUTED
            };
            let label = match step {
                StepId::Sync => "1 Đồng bộ",
                StepId::Repo => "2 Repo đích",
                StepId::Paint => "3 Tô biểu đồ",
                StepId::Commits => "4 Tạo commit",
                StepId::Push => "5 Push GitHub",
            };
            let btn = button(
                row![
                    svg(icons::step_icon_handle(StepIconKind::from_step(step)))
                        .width(14)
                        .height(14)
                        .style(move |_, _| svg::Style {
                            color: Some(icon_color)
                        }),
                    text(label).size(13),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .style(if selected {
                theme::primary_button_style
            } else {
                theme::secondary_button_style
            })
            .on_press(Message::SelectStep(step));
            step_pills = step_pills.push(btn);
        }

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

        let body_card = container(
            column![
                row![
                    svg(icons::brand_handle()).width(48).height(48),
                    column![
                        text("GitHub Contribution Filler")
                            .size(20)
                            .color(colors::TEXT_PRIMARY),
                        text("iced 0.14 Pure Rust Desktop Shell · Zero WebView2")
                            .size(13)
                            .color(colors::TEXT_MUTED),
                    ]
                    .spacing(4),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
                step_pills,
                row![
                    svg(icons::folder_handle())
                        .width(15)
                        .height(15)
                        .style(|_, _| svg::Style {
                            color: Some(colors::ACCENT_BLUE)
                        }),
                    text(format!("Repo mặc định: {default_repo}"))
                        .font(theme::MONO_FONT)
                        .size(12)
                        .color(colors::TEXT_MUTED),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                row![
                    svg(status_icon)
                        .width(15)
                        .height(15)
                        .style(move |_, _| svg::Style {
                            color: Some(status_color)
                        }),
                    text(format!(
                        "ring={:.2} slide={:.1}px commits={} ahead={} glow={:.2} spinner={:.2} active={}",
                        self.anim.ring_pos,
                        self.anim.stage_slide_offset_px(),
                        self.anim.commits_display(),
                        self.anim.ahead_display(),
                        self.anim.push_glow,
                        self.anim.spinner_phase,
                        self.anim.is_active()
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
                    button(text("Test Pulse").size(13))
                        .style(theme::primary_button_style)
                        .on_press(Message::TriggerPulse),
                    button(text("Reset Counters").size(13))
                        .style(theme::danger_button_style)
                        .on_press(Message::ResetCounters),
                ]
                .spacing(10),
            ]
            .spacing(16),
        )
        .padding(20)
        .width(Length::Fill)
        .style(theme::card_style);

        container(
            column![header, body_card]
                .spacing(16)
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
        })
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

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
}
