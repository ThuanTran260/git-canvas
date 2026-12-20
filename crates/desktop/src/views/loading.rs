//! Loading visuals: the sync checklist, the heatmap loading overlay,
//! the stage activity strip, the preview skeleton, and the top shimmer bar,
//! all sharing one canvas spinner arc.

use std::f32::consts::{FRAC_PI_2, TAU};

use iced::widget::{canvas, center, column, container, opaque, row, space, text};
use iced::{
    mouse, Alignment, Background, Border, Color, Element, Length, Point, Radians,
    Rectangle, Renderer, Size, Theme,
};

use crate::widgets::pressable::{pressable, ButtonKind};
use crate::anim;
use crate::glass;
use crate::icons::{self, IconKind};
use crate::theme::{self, radii, role};
use crate::views::split_wrap_row;

const SKELETON_WIDTHS: [u16; 4] = [92, 78, 85, 64];
/// State of one row in the Step 1 startup sync checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootStepState {
    Done,
    Active,
    Pending,
}

/// One row of the Step 1 startup sync checklist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootSyncStep {
    pub title: String,
    pub status_text: String,
    pub state: BootStepState,
}

/// Computes the 3 live status rows and overall progress percentage (`0` / `33` / `68` / `100`)
/// for Boot & Initial Sync (Step 1).
pub fn boot_sync_steps(
    config_loading: bool,
    account_loading: bool,
    sync_loading: bool,
    account_login: Option<&str>,
    year_label: &str,
    repo_label: &str,
) -> ([BootSyncStep; 3], u8) {
    let login_trimmed = account_login.map(str::trim).filter(|s| !s.is_empty());
    let step1_title = match login_trimmed {
        Some(login) => format!("1. Xác thực phiên GitHub (@{login})"),
        None => "1. Xác thực phiên GitHub".to_string(),
    };
    let step1 = if account_loading {
        BootSyncStep {
            title: step1_title,
            status_text: "Đang xác thực…".to_string(),
            state: BootStepState::Active,
        }
    } else {
        BootSyncStep {
            title: step1_title,
            status_text: if login_trimmed.is_some() {
                "Hoàn tất".to_string()
            } else {
                "Chế độ Public".to_string()
            },
            state: BootStepState::Done,
        }
    };

    let step2_title = format!("2. Tải biểu đồ đóng góp {year_label}");
    let step2 = if sync_loading {
        BootSyncStep {
            title: step2_title,
            status_text: "Đang đồng bộ…".to_string(),
            state: BootStepState::Active,
        }
    } else if account_loading {
        BootSyncStep {
            title: step2_title,
            status_text: "Đang chờ".to_string(),
            state: BootStepState::Pending,
        }
    } else {
        BootSyncStep {
            title: step2_title,
            status_text: "Hoàn tất".to_string(),
            state: BootStepState::Done,
        }
    };

    let repo_trimmed = repo_label.trim();
    let step3_title = if repo_trimmed.is_empty() {
        "3. Kiểm tra repo cục bộ".to_string()
    } else {
        format!("3. Kiểm tra repo cục bộ ({repo_trimmed})")
    };
    let step3 = if config_loading {
        BootSyncStep {
            title: step3_title,
            status_text: "Đang kiểm tra…".to_string(),
            state: BootStepState::Active,
        }
    } else if account_loading || sync_loading {
        BootSyncStep {
            title: step3_title,
            status_text: "Đang chờ".to_string(),
            state: BootStepState::Pending,
        }
    } else {
        BootSyncStep {
            title: step3_title,
            status_text: "Hoàn tất".to_string(),
            state: BootStepState::Done,
        }
    };

    let progress_pct = if !config_loading && !account_loading && !sync_loading {
        100
    } else if !account_loading && sync_loading {
        68
    } else if !config_loading || !account_loading {
        33
    } else {
        0
    };

    ([step1, step2, step3], progress_pct)
}

/// A rotating arc over a faint track ring, driven by `AnimState::spinner_phase`.
struct SpinnerArc {
    phase: f32,
    reduced_motion: bool,
    stroke_width: f32,
    color: Color,
}

impl<Message> canvas::Program<Message> for SpinnerArc {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let radius = (bounds.width.min(bounds.height) - self.stroke_width) / 2.0;
        if radius <= 0.0 {
            return vec![frame.into_geometry()];
        }

        let track = canvas::Path::circle(center, radius);
        frame.stroke(
            &track,
            canvas::Stroke::default()
                .with_color(self.color.scale_alpha(0.18))
                .with_width(self.stroke_width),
        );

        let turn = self.phase.rem_euclid(1.0) * TAU;
        // Reduced Motion keeps a fixed arc; otherwise the arc breathes once per turn.
        let sweep = if self.reduced_motion {
            0.30 * TAU
        } else {
            (0.45 + 0.25 * turn.sin()) * TAU
        };
        let start = turn - FRAC_PI_2;
        let arc = canvas::Path::new(|p| {
            p.arc(canvas::path::Arc {
                center,
                radius,
                start_angle: Radians(start),
                end_angle: Radians(start + sweep),
            });
        });
        frame.stroke(
            &arc,
            canvas::Stroke::default()
                .with_color(self.color)
                .with_width(self.stroke_width)
                .with_line_cap(canvas::LineCap::Round),
        );

        vec![frame.into_geometry()]
    }
}

/// A `size`×`size` spinner arc. Frozen shared signature used by `sidebar.rs` and others.
pub fn spinner_canvas<'a, Message: 'a>(
    phase: f32,
    reduced_motion: bool,
    size: f32,
    stroke_width: f32,
    color: Color,
) -> Element<'a, Message> {
    canvas(SpinnerArc {
        phase,
        reduced_motion,
        stroke_width,
        color,
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .into()
}

/// Step 1 startup checklist card with progress pill, retry button, 3px blue progress bar,
/// and 3-row live status list.
pub fn boot_sync_checklist_card<'a, Message: Clone + 'a>(
    progress_pct: u8,
    steps: [BootSyncStep; 3],
    spinner_phase: f32,
    reduced_motion: bool,
    can_retry: bool,
    on_retry: Message,
) -> Element<'a, Message> {
    let clamped_pct = progress_pct.min(100);
    let progress_pill = container(
        text(format!("Tiến độ: {clamped_pct}%"))
            .font(theme::UI_FONT_MEDIUM)
            .size(11)
            .color(glass::accent_text()),
    )
    .padding([2, 8])
    .style(glass::pill_style(role::PRIMARY));

    let mut retry_btn = pressable(
        row![
            icons::icon(IconKind::Refresh, 13.0, role::SECONDARY_LABEL),
            text("Thử lại kết nối")
                .font(theme::UI_FONT_MEDIUM)
                .size(11),
        ]
        .spacing(6)
        .height(Length::Fill)
        .align_y(Alignment::Center),
        ButtonKind::Secondary,
        None,
    )
    .height(Length::Fixed(28.0))
    .padding([0, 12]);
    if can_retry {
        retry_btn = retry_btn.on_press(on_retry);
    }

    let header = split_wrap_row(
        row![
            text("Bước 1 — Đồng bộ dữ liệu khởi động")
                .font(theme::UI_FONT_SEMIBOLD)
                .size(15)
                .color(role::LABEL),
            progress_pill,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6),
        retry_btn,
        10.0,
        8.0,
    );

    let progress_bar: Element<'a, Message> = {
        let filled = u16::from(clamped_pct);
        let remaining = u16::from(100 - clamped_pct);
        let mut bar_row = row![].width(Length::Fill).height(Length::Fixed(3.0));
        if filled > 0 {
            bar_row = bar_row.push(
                container(space::Space::new())
                    .width(Length::FillPortion(filled))
                    .height(Length::Fill)
                    .style(|_| container::Style {
                        background: Some(Background::Color(role::PRIMARY)),
                        border: Border {
                            radius: radii::PILL.into(),
                            ..Border::default()
                        },
                        ..container::Style::default()
                    }),
            );
        }
        if remaining > 0 {
            bar_row = bar_row.push(space::Space::new().width(Length::FillPortion(remaining)));
        }
        container(bar_row)
            .width(Length::Fill)
            .height(Length::Fixed(3.0))
            .style(|_| container::Style {
                background: Some(Background::Color(role::CONTROL_SOLID)),
                border: Border {
                    radius: radii::PILL.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            })
            .into()
    };

    let mut rows = column![].spacing(8).width(Length::Fill);
    for step in steps {
        let (icon_el, title_color, title_font, status_color): (
            Element<'a, Message>,
            Color,
            iced::Font,
            Color,
        ) = match step.state {
            BootStepState::Done => (
                icons::icon(IconKind::Check, 14.0, role::SUCCESS),
                role::LABEL,
                theme::UI_FONT,
                role::SUCCESS,
            ),
            BootStepState::Active => (
                spinner_canvas(
                    spinner_phase,
                    reduced_motion,
                    14.0,
                    1.8,
                    role::PRIMARY,
                ),
                role::LABEL,
                theme::UI_FONT_MEDIUM,
                glass::accent_text(),
            ),
            BootStepState::Pending => (
                icons::icon(IconKind::Schedule, 14.0, role::SECONDARY_LABEL),
                role::SECONDARY_LABEL,
                theme::UI_FONT,
                role::SECONDARY_LABEL,
            ),
        };

        let row_card = container(
            row![
                icon_el,
                text(step.title)
                    .font(title_font)
                    .size(12)
                    .color(title_color)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
                text(step.status_text)
                    .font(theme::UI_FONT_MEDIUM)
                    .size(11)
                    .color(status_color),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(glass::elevated_panel_style);

        rows = rows.push(row_card);
    }

    let checklist_box = container(rows)
        .padding(12)
        .width(Length::Fill)
        .style(glass::sub_card_style);

    column![header, progress_bar, checklist_box]
        .spacing(10)
        .width(Length::Fill)
        .into()
}

/// Translucent scrim with a spinner pill, laid over the heatmap while a year loads.
pub fn heatmap_loading_overlay<'a, Message: Clone + 'a>(
    spinner_phase: f32,
    reduced_motion: bool,
    year_label: String,
) -> Element<'a, Message> {
    let pill = container(
        row![
            spinner_canvas(spinner_phase, reduced_motion, 16.0, 2.0, role::PRIMARY),
            text(format!("Đang tải biểu đồ {year_label}…"))
                .size(12)
                .color(role::LABEL),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([8, 14])
    .style(glass::boot_pill_style);

    let scrim = container(center(pill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(role::BACKDROP_BASE.scale_alpha(0.68))),
            ..container::Style::default()
        });

    // Stale cells must not be painted while the fetch is in flight.
    opaque(scrim)
}

/// Slim status strip shown at the top of the stage card while an activity runs.
pub fn activity_status_strip<'a, Message: Clone + 'a>(
    label: &'a str,
    spinner_phase: f32,
    reduced_motion: bool,
) -> Element<'a, Message> {
    container(
        row![
            spinner_canvas(spinner_phase, reduced_motion, 14.0, 1.8, role::PRIMARY),
            text(label)
                .size(12)
                .color(role::LABEL)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .width(Length::Fill)
    .style(|theme| {
        let s = glass::banner_style(role::PRIMARY)(theme);
        container::Style {
            border: Border {
                radius: 8.0.into(),
                ..s.border
            },
            ..s
        }
    })
    .into()
}

/// Four grey placeholder bars shown while a preview is generating.
pub fn preview_skeleton<'a, Message: 'a>() -> Element<'a, Message> {
    let bar = |percent: u16| {
        row![
            container(space::Space::new())
                .width(Length::FillPortion(percent))
                .height(Length::Fixed(10.0))
                .style(|_| container::Style {
                    background: Some(Background::Color(role::CONTROL_SOLID)),
                    border: Border {
                        radius: 4.0.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
            space::Space::new().width(Length::FillPortion(100 - percent)),
        ]
    };
    SKELETON_WIDTHS
        .into_iter()
        .fold(column![].spacing(8).width(Length::Fill), |bars, percent| {
            bars.push(bar(percent))
        })
        .into()
}

struct TopShimmerProgram {
    phase: f32,
    reduced_motion: bool,
    accent: Color,
}

impl<Message> canvas::Program<Message> for TopShimmerProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let track = canvas::Path::rectangle(Point::ORIGIN, bounds.size());
        frame.fill(&track, role::CONTROL_SOLID);

        if self.reduced_motion {
            let static_bar = canvas::Path::rectangle(Point::ORIGIN, bounds.size());
            frame.fill(&static_bar, self.accent.scale_alpha(0.55));
        } else if bounds.width > 0.0 && bounds.height > 0.0 {
            let eased = anim::ease_in_out_sine(self.phase.rem_euclid(1.0));
            let pill_w = (bounds.width * 0.42).max(24.0).min(bounds.width);
            let travel = bounds.width + pill_w;
            let x = -pill_w + travel * eased;
            let clip_rect = Rectangle::new(Point::ORIGIN, bounds.size());

            frame.with_clip(clip_rect, |clipped| {
                let aura_pad = 8.0;
                let aura = canvas::Path::rounded_rectangle(
                    Point::new(x - aura_pad, 0.0),
                    Size::new(pill_w + aura_pad * 2.0, bounds.height),
                    1.5.into(),
                );
                clipped.fill(&aura, self.accent.scale_alpha(0.30));

                let pill = canvas::Path::rounded_rectangle(
                    Point::new(x, 0.0),
                    Size::new(pill_w, bounds.height),
                    1.5.into(),
                );
                clipped.fill(&pill, self.accent);
            });
        }

        vec![frame.into_geometry()]
    }
}

/// 3px indeterminate progress bar pinned to the top edge of the active stage card.
pub fn top_shimmer_bar<'a, Message: 'a>(
    phase: f32,
    reduced_motion: bool,
    accent: Color,
) -> Element<'a, Message> {
    canvas(TopShimmerProgram {
        phase,
        reduced_motion,
        accent,
    })
    .width(Length::Fill)
    .height(Length::Fixed(3.0))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::guide_zone::overlay_harness;
    use iced::widget::{mouse_area, space, Stack};
    use iced::{Element, Length, Point, Size};

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Under,
        Retry,
    }

    const SIZE: Size = Size::new(1000.0, 800.0);

    /// `overlay` stacked over a layer that reports every press as `Under`.
    fn over_under(overlay: Element<'_, TestMsg>) -> Element<'_, TestMsg> {
        let under = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(TestMsg::Under)
            .on_right_press(TestMsg::Under)
            .on_middle_press(TestMsg::Under);
        Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(under)
            .push(overlay)
            .into()
    }

    /// A corner, the centre and a point near the bottom edge.
    fn probe_points() -> [Point; 3] {
        [
            Point::new(12.0, 12.0),
            Point::new(SIZE.width / 2.0, SIZE.height / 2.0),
            Point::new(SIZE.width - 30.0, SIZE.height - 20.0),
        ]
    }

    #[test]
    fn boot_sync_steps_compute_progress_and_states() {
        use BootStepState::{Active, Done, Pending};

        let (steps0, pct0) = boot_sync_steps(true, true, false, None, "2026", "octo/repo");
        assert_eq!(pct0, 0);
        assert_eq!(steps0.each_ref().map(|s| s.state), [Active, Pending, Active]);

        let (steps1, pct1) =
            boot_sync_steps(false, true, false, None, "2026", "octo/repo");
        assert_eq!(pct1, 33);
        assert_eq!(steps1.each_ref().map(|s| s.state), [Active, Pending, Pending]);

        let (steps2, pct2) =
            boot_sync_steps(false, false, true, Some("ThuanTran260"), "2021-2026", "ThuanTran260/Dump-repo");
        assert_eq!(pct2, 68);
        assert_eq!(steps2.each_ref().map(|s| s.state), [Done, Active, Pending]);
        assert!(steps2[0].title.contains("@ThuanTran260"));
        assert!(steps2[1].title.contains("2021-2026"));
        assert!(steps2[2].title.contains("ThuanTran260/Dump-repo"));

        let (steps3, pct3) =
            boot_sync_steps(false, false, false, Some("ThuanTran260"), "2026", "octo/repo");
        assert_eq!(pct3, 100);
        assert_eq!(steps3.each_ref().map(|s| s.state), [Done, Done, Done]);
    }

    #[test]
    fn boot_sync_checklist_card_triggers_retry_only_when_enabled() {
        let (steps, pct) = boot_sync_steps(false, false, true, Some("octocat"), "2026", "octo/repo");
        let disabled = boot_sync_checklist_card(pct, steps.clone(), 0.2, false, false, TestMsg::Retry);
        let hits_disabled = overlay_harness::click_each(
            disabled,
            Size::new(1200.0, 300.0),
            overlay_harness::grid(800..1195, 0..50),
        );
        assert!(hits_disabled.is_empty(), "disabled retry clicked: {hits_disabled:?}");

        let enabled = boot_sync_checklist_card(pct, steps, 0.2, false, true, TestMsg::Retry);
        let hits_enabled = overlay_harness::click_each(
            enabled,
            Size::new(1200.0, 300.0),
            overlay_harness::grid(800..1195, 0..50),
        );
        assert!(hits_enabled.contains(&TestMsg::Retry), "got {hits_enabled:?}");
    }

    #[test]
    fn heatmap_loading_overlay_swallows_clicks_underneath() {
        for button in overlay_harness::BUTTONS {
            for at in probe_points() {
                let overlay = heatmap_loading_overlay(0.5, false, "2025".to_string());
                let messages = overlay_harness::press(over_under(overlay), SIZE, at, button);
                assert!(
                    !messages.contains(&TestMsg::Under),
                    "{button:?} at {at:?} reached the layer below: {messages:?}"
                );
            }
        }
    }

    #[test]
    fn top_shimmer_bar_builds_for_normal_and_reduced_motion() {
        let normal: Element<'_, TestMsg> = top_shimmer_bar(0.35, false, role::PRIMARY);
        let reduced: Element<'_, TestMsg> = top_shimmer_bar(0.35, true, role::SUCCESS);
        let size = Size::new(600.0, 20.0);
        assert!(
            overlay_harness::press(normal, size, Point::new(100.0, 1.5), iced::mouse::Button::Left)
                .is_empty()
        );
        assert!(
            overlay_harness::press(reduced, size, Point::new(100.0, 1.5), iced::mouse::Button::Left)
                .is_empty()
        );
    }
}
