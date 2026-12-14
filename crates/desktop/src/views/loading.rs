//! Loading visuals: the boot splash, the heatmap loading overlay, the stage
//! activity strip and the preview skeleton, all sharing one canvas spinner arc.

use std::f32::consts::{FRAC_PI_2, TAU};

use iced::widget::{canvas, center, column, container, opaque, row, space, svg, text, Stack};
use iced::{
    mouse, Alignment, Background, Border, Color, Element, Length, Point, Radians, Rectangle,
    Renderer, Theme,
};

use crate::icons;
use crate::theme::colors;

const BOOT_SPINNER_PX: f32 = 84.0;
const BOOT_BRAND_PX: f32 = 52.0;
const PHASE_ICON_PX: f32 = 14.0;
/// Skeleton bar widths, in percent of the available width.
const SKELETON_WIDTHS: [u16; 4] = [92, 78, 85, 64];

/// Where one startup step stands on the boot splash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseState {
    Done,
    Active,
    Pending,
}

/// One row of the boot splash checklist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootPhase {
    pub label: String,
    pub state: PhaseState,
}

/// The three startup rows (config, GitHub account, contribution graph).
pub fn boot_phases(
    config_loading: bool,
    account_loading: bool,
    sync_loading: bool,
    year_label: &str,
) -> [BootPhase; 3] {
    let done_unless = |loading: bool| {
        if loading {
            PhaseState::Active
        } else {
            PhaseState::Done
        }
    };
    let graph_state = if sync_loading {
        PhaseState::Active
    } else if config_loading || account_loading {
        PhaseState::Pending
    } else {
        PhaseState::Done
    };
    [
        BootPhase {
            label: "Đọc cấu hình repository".to_string(),
            state: done_unless(config_loading),
        },
        BootPhase {
            label: "Kiểm tra tài khoản GitHub".to_string(),
            state: done_unless(account_loading),
        },
        BootPhase {
            label: format!("Tải biểu đồ contribution {year_label}"),
            state: graph_state,
        },
    ]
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

/// A `size`×`size` spinner arc.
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

fn phase_row<'a, Message: 'a>(
    phase: BootPhase,
    spinner_phase: f32,
    reduced_motion: bool,
    alpha: f32,
) -> Element<'a, Message> {
    let fade = |c: Color| c.scale_alpha(alpha);
    let (indicator, label_color): (Element<'a, Message>, Color) = match phase.state {
        PhaseState::Done => (
            svg(icons::check_handle())
                .width(PHASE_ICON_PX)
                .height(PHASE_ICON_PX)
                .style(move |_, _| svg::Style {
                    color: Some(colors::ACCENT_GREEN.scale_alpha(alpha)),
                })
                .into(),
            colors::TEXT_MUTED,
        ),
        PhaseState::Active => (
            spinner_canvas(
                spinner_phase,
                reduced_motion,
                PHASE_ICON_PX,
                1.8,
                fade(colors::ACCENT_BLUE),
            ),
            colors::TEXT_PRIMARY,
        ),
        PhaseState::Pending => (
            container(space::Space::new())
                .width(PHASE_ICON_PX)
                .height(PHASE_ICON_PX)
                .style(move |_| container::Style {
                    border: Border {
                        color: colors::BORDER.scale_alpha(alpha),
                        width: 1.5,
                        radius: (PHASE_ICON_PX / 2.0).into(),
                    },
                    ..container::Style::default()
                })
                .into(),
            colors::TEXT_MUTED,
        ),
    };
    row![indicator, text(phase.label).size(12).color(fade(label_color))]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
}

/// Full-window startup splash. `alpha` fades every colour, including the backdrop.
pub fn boot_splash_overlay<'a, Message: Clone + 'a>(
    alpha: f32,
    spinner_phase: f32,
    reduced_motion: bool,
    phases: [BootPhase; 3],
) -> Element<'a, Message> {
    let fade = |c: Color| c.scale_alpha(alpha);

    let mark = Stack::new()
        .width(Length::Fixed(BOOT_SPINNER_PX))
        .height(Length::Fixed(BOOT_SPINNER_PX))
        .push(spinner_canvas(
            spinner_phase,
            reduced_motion,
            BOOT_SPINNER_PX,
            2.6,
            fade(colors::ACCENT_BLUE),
        ))
        .push(center(
            svg(icons::brand_handle())
                .width(BOOT_BRAND_PX)
                .height(BOOT_BRAND_PX)
                .opacity(alpha),
        ));

    let rows = phases.into_iter().fold(column![].spacing(8), |rows, phase| {
        rows.push(phase_row(phase, spinner_phase, reduced_motion, alpha))
    });

    let content = column![
        mark,
        column![
            text("Contribution Filler")
                .size(18)
                .color(fade(colors::TEXT_PRIMARY)),
            text("Đang chuẩn bị không gian làm việc…")
                .size(12)
                .color(fade(colors::TEXT_MUTED)),
        ]
        .spacing(4)
        .align_x(Alignment::Center),
        rows,
        text(format!("v{}", env!("CARGO_PKG_VERSION")))
            .size(11)
            .color(fade(colors::TEXT_MUTED)),
    ]
    .spacing(18)
    .align_x(Alignment::Center);

    let backdrop = container(center(content))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(colors::BG_CANVAS.scale_alpha(alpha))),
            ..container::Style::default()
        });

    // No mouse button or wheel event may reach the workspace underneath.
    opaque(backdrop)
}

/// Translucent scrim with a spinner pill, laid over the heatmap while a year loads.
pub fn heatmap_loading_overlay<'a, Message: Clone + 'a>(
    spinner_phase: f32,
    reduced_motion: bool,
    year_label: String,
) -> Element<'a, Message> {
    let pill = container(
        row![
            spinner_canvas(spinner_phase, reduced_motion, 16.0, 2.0, colors::ACCENT_BLUE),
            text(format!("Đang tải biểu đồ {year_label}…"))
                .size(12)
                .color(colors::TEXT_PRIMARY),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([8, 14])
    .style(|_| container::Style {
        background: Some(Background::Color(colors::BG_SURFACE)),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: 999.0.into(),
        },
        ..container::Style::default()
    });

    let scrim = container(center(pill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BG_CANVAS.scale_alpha(0.68))),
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
            spinner_canvas(spinner_phase, reduced_motion, 14.0, 1.8, colors::ACCENT_BLUE),
            text(label).size(12).color(colors::TEXT_PRIMARY),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .width(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(colors::ACCENT_BLUE.scale_alpha(0.08))),
        border: Border {
            color: colors::ACCENT_BLUE.scale_alpha(0.35),
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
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
                    background: Some(Background::Color(colors::BG_ELEVATED)),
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
        frame.fill(&track, colors::BG_ELEVATED);

        if self.reduced_motion {
            let static_bar = canvas::Path::rectangle(Point::ORIGIN, bounds.size());
            frame.fill(&static_bar, self.accent.scale_alpha(0.55));
        } else if bounds.width > 0.0 && bounds.height > 0.0 {
            let t = self.phase.rem_euclid(1.0);
            let eased = if t < 0.5 {
                2.0 * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
            };
            let pill_w = (bounds.width * 0.42).max(24.0).min(bounds.width);
            let travel = bounds.width + pill_w;
            let x = -pill_w + travel * eased;
            let pill = canvas::Path::rounded_rectangle(
                Point::new(x, 0.0),
                iced::Size::new(pill_w, bounds.height),
                1.5.into(),
            );
            frame.fill(&pill, self.accent);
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
    fn boot_phases_follow_startup_flags() {
        use PhaseState::{Active, Done, Pending};
        let states = |flags: (bool, bool, bool)| {
            boot_phases(flags.0, flags.1, flags.2, "2025").map(|phase| phase.state)
        };
        assert_eq!(states((true, true, false)), [Active, Active, Pending]);
        assert_eq!(states((false, true, false)), [Done, Active, Pending]);
        assert_eq!(states((false, false, true)), [Done, Done, Active]);
        assert_eq!(states((false, false, false)), [Done, Done, Done]);

        let phases = boot_phases(false, false, false, "2025");
        assert_eq!(phases[0].label, "Đọc cấu hình repository");
        assert_eq!(phases[1].label, "Kiểm tra tài khoản GitHub");
        assert_eq!(phases[2].label, "Tải biểu đồ contribution 2025");
    }

    #[test]
    fn boot_splash_swallows_clicks_underneath() {
        for button in overlay_harness::BUTTONS {
            for at in probe_points() {
                let phases = boot_phases(true, true, false, "2025");
                let splash = boot_splash_overlay(1.0, 0.25, false, phases);
                let messages = overlay_harness::press(over_under(splash), SIZE, at, button);
                assert!(
                    !messages.contains(&TestMsg::Under),
                    "{button:?} at {at:?} reached the layer below: {messages:?}"
                );
            }
        }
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
        let normal: Element<'_, TestMsg> = top_shimmer_bar(0.35, false, colors::ACCENT_BLUE);
        let reduced: Element<'_, TestMsg> = top_shimmer_bar(0.35, true, colors::ACCENT_GREEN);
        let size = Size::new(600.0, 20.0);
        assert!(overlay_harness::press(normal, size, Point::new(100.0, 1.5), iced::mouse::Button::Left).is_empty());
        assert!(overlay_harness::press(reduced, size, Point::new(100.0, 1.5), iced::mouse::Button::Left).is_empty());
    }
}
