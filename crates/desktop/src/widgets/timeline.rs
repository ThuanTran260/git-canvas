use std::f32::consts::TAU;

use git_canvas_core::workflow::{
    activity_label, connector_visual, node_visual, ActivityKind, ConnectorVisual, NodeVisual,
    StepId, WorkflowSession, WorkflowStep,
};
use iced::widget::{button, canvas, column, container, row, svg, text, Stack};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Radians, Rectangle, Theme};

use crate::anim::AnimState;
use crate::icons;
use crate::theme::{colors, MONO_FONT, UI_FONT};

const NODE_DIAMETER: f32 = 36.0;
const NODE_TOP_PAD: f32 = 4.0;
const RAIL_CENTER_Y: f32 = NODE_TOP_PAD + NODE_DIAMETER * 0.5;
const RAIL_HEIGHT: f32 = NODE_TOP_PAD + NODE_DIAMETER + 8.0;

fn column_center_x(total_width: f32, step_count: usize, col_pos: f32) -> f32 {
    let count = step_count.max(1) as f32;
    ((col_pos + 0.5) / count) * total_width
}

fn connector_span(total_width: f32, step_count: usize, from_idx: usize) -> Option<(f32, f32)> {
    let gap_margin = NODE_DIAMETER * 0.5 + 5.0;
    let x1 = column_center_x(total_width, step_count, from_idx as f32) + gap_margin;
    let x2 = column_center_x(total_width, step_count, (from_idx + 1) as f32) - gap_margin;
    (x2 > x1).then_some((x1, x2))
}

struct TimelineRail {
    connectors: Vec<ConnectorVisual>,
    running_indices: Vec<usize>,
    ring_pos: f32,
    ring_color: Color,
    spinner_phase: f32,
    reduced_motion: bool,
    step_count: usize,
}

impl<Message> canvas::Program<Message> for TimelineRail {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let cy = RAIL_CENTER_Y;

        for (idx, kind) in self.connectors.iter().enumerate() {
            let Some((x1, x2)) = connector_span(w, self.step_count, idx) else {
                continue;
            };

            match kind {
                ConnectorVisual::Empty => {
                    let line = canvas::Path::line(Point::new(x1, cy), Point::new(x2, cy));
                    frame.stroke(
                        &line,
                        canvas::Stroke {
                            style: canvas::Style::Solid(colors::BORDER),
                            width: 1.8,
                            line_dash: canvas::LineDash {
                                segments: &[4.0, 4.0],
                                offset: 0,
                            },
                            ..canvas::Stroke::default()
                        },
                    );
                }
                ConnectorVisual::Filled => {
                    let line = canvas::Path::line(Point::new(x1, cy), Point::new(x2, cy));
                    frame.stroke(
                        &line,
                        canvas::Stroke::default()
                            .with_color(colors::ACCENT_GREEN_DIM)
                            .with_width(2.5)
                            .with_line_cap(canvas::LineCap::Round),
                    );
                }
                ConnectorVisual::Flowing => {
                    if self.reduced_motion {
                        let line = canvas::Path::line(Point::new(x1, cy), Point::new(x2, cy));
                        frame.stroke(
                            &line,
                            canvas::Stroke::default()
                                .with_color(colors::ACCENT_BLUE)
                                .with_width(2.5)
                                .with_line_cap(canvas::LineCap::Round),
                        );
                    } else {
                        let base = canvas::Path::line(Point::new(x1, cy), Point::new(x2, cy));
                        frame.stroke(
                            &base,
                            canvas::Stroke::default()
                                .with_color(colors::ACCENT_BLUE.scale_alpha(0.28))
                                .with_width(2.0),
                        );

                        let span = x2 - x1;
                        let seg_len = (span * 0.36).clamp(10.0, 32.0).min(span);
                        let travel = (span - seg_len).max(0.0);
                        let sx1 = x1 + travel * self.spinner_phase.clamp(0.0, 1.0);
                        let sx2 = (sx1 + seg_len).min(x2);

                        let shimmer = canvas::Path::line(Point::new(sx1, cy), Point::new(sx2, cy));
                        frame.stroke(
                            &shimmer,
                            canvas::Stroke::default()
                                .with_color(colors::ACCENT_BLUE)
                                .with_width(3.0)
                                .with_line_cap(canvas::LineCap::Round),
                        );

                        let chevron = canvas::Path::new(|p| {
                            p.move_to(Point::new(sx2 - 4.0, cy - 3.0));
                            p.line_to(Point::new(sx2, cy));
                            p.line_to(Point::new(sx2 - 4.0, cy + 3.0));
                        });
                        frame.stroke(
                            &chevron,
                            canvas::Stroke::default()
                                .with_color(colors::TEXT_PRIMARY)
                                .with_width(1.6)
                                .with_line_cap(canvas::LineCap::Round),
                        );
                    }
                }
            }
        }

        // Animated active ring accent tracked by anim.ring_pos
        let clamped_ring = self
            .ring_pos
            .clamp(0.0, self.step_count.saturating_sub(1) as f32);
        let ring_center = Point::new(column_center_x(w, self.step_count, clamped_ring), cy);
        let outer_halo = canvas::Path::circle(ring_center, NODE_DIAMETER * 0.5 + 5.5);
        frame.stroke(
            &outer_halo,
            canvas::Stroke::default()
                .with_color(self.ring_color.scale_alpha(0.20))
                .with_width(3.0),
        );
        let active_ring = canvas::Path::circle(ring_center, NODE_DIAMETER * 0.5 + 3.0);
        frame.stroke(
            &active_ring,
            canvas::Stroke::default()
                .with_color(self.ring_color.scale_alpha(0.85))
                .with_width(1.8),
        );

        // Spinner arcs for Running step nodes
        for &idx in &self.running_indices {
            let center = Point::new(column_center_x(w, self.step_count, idx as f32), cy);
            let arc_radius = NODE_DIAMETER * 0.5 + 3.0;
            let start = self.spinner_phase * TAU - std::f32::consts::FRAC_PI_2;
            let arc = canvas::Path::new(|p| {
                p.arc(canvas::path::Arc {
                    center,
                    radius: arc_radius,
                    start_angle: Radians(start),
                    end_angle: Radians(start + TAU * 0.65),
                });
            });
            frame.stroke(
                &arc,
                canvas::Stroke::default()
                    .with_color(colors::ACCENT_BLUE)
                    .with_width(2.4)
                    .with_line_cap(canvas::LineCap::Round),
            );
        }

        vec![frame.into_geometry()]
    }
}

pub fn step_badge_display(
    step: &WorkflowStep,
    visual: NodeVisual,
    is_warning: bool,
) -> Option<(String, Color, Color, Color)> {
    if is_warning && !matches!(visual, NodeVisual::Running | NodeVisual::Failed) {
        return Some((
            "Cảnh báo".to_string(),
            Color::from_rgb8(0x2d, 0x22, 0x11),
            colors::WARNING.scale_alpha(0.55),
            colors::WARNING,
        ));
    }
    let badge = step.badge.as_ref()?;
    let (bg, border, text) = match visual {
        NodeVisual::Failed => (
            Color::from_rgb8(0x2d, 0x16, 0x19),
            colors::DANGER,
            colors::DANGER,
        ),
        NodeVisual::Done => (
            Color::from_rgb8(0x13, 0x2b, 0x1d),
            colors::ACCENT_GREEN_DIM,
            colors::ACCENT_GREEN,
        ),
        _ => (colors::BG_ELEVATED, colors::BORDER, colors::TEXT_MUTED),
    };
    Some((badge.clone(), bg, border, text))
}

fn node_circle_view<'a, Message: 'a>(
    step: &WorkflowStep,
    visual: NodeVisual,
    selected: bool,
    is_warning: bool,
) -> Element<'a, Message> {
    let (bg, border_color, inner): (Color, Color, Element<'a, Message>) = if is_warning
        && !matches!(visual, NodeVisual::Running | NodeVisual::Failed)
    {
        (
            Color::from_rgb8(0x2d, 0x22, 0x11),
            colors::WARNING,
            text(step.id.as_u8().to_string())
                .font(MONO_FONT)
                .size(13)
                .color(colors::WARNING)
                .into(),
        )
    } else {
        match visual {
            NodeVisual::Done => (
                colors::ACCENT_GREEN_DIM,
                if selected {
                    colors::ACCENT_BLUE
                } else {
                    colors::ACCENT_GREEN
                },
                svg(icons::check_handle())
                    .width(16)
                    .height(16)
                    .style(|_, _| svg::Style {
                        color: Some(Color::WHITE),
                    })
                    .into(),
            ),
            NodeVisual::Running => (
                colors::BG_ELEVATED,
                colors::ACCENT_BLUE,
                text(step.id.as_u8().to_string())
                    .font(MONO_FONT)
                    .size(13)
                    .color(colors::ACCENT_BLUE)
                    .into(),
            ),
            NodeVisual::Failed => (
                Color::from_rgb8(0x2d, 0x16, 0x19),
                colors::DANGER,
                svg(icons::alert_handle())
                    .width(16)
                    .height(16)
                    .style(|_, _| svg::Style {
                        color: Some(colors::DANGER),
                    })
                    .into(),
            ),
            NodeVisual::Current => (
                Color::from_rgb8(0x13, 0x26, 0x3f),
                colors::ACCENT_BLUE,
                text(step.id.as_u8().to_string())
                    .font(MONO_FONT)
                    .size(13)
                    .color(Color::WHITE)
                    .into(),
            ),
            NodeVisual::Upcoming => (
                colors::BG_SURFACE,
                if selected {
                    colors::ACCENT_BLUE
                } else {
                    colors::BORDER
                },
                text(step.id.as_u8().to_string())
                    .font(MONO_FONT)
                    .size(13)
                    .color(if selected {
                        colors::TEXT_PRIMARY
                    } else {
                        colors::TEXT_MUTED
                    })
                    .into(),
            ),
        }
    };

    container(inner)
        .width(Length::Fixed(NODE_DIAMETER))
        .height(Length::Fixed(NODE_DIAMETER))
        .center_x(NODE_DIAMETER)
        .center_y(NODE_DIAMETER)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: border_color,
                width: if selected { 2.0 } else { 1.5 },
                radius: (NODE_DIAMETER * 0.5).into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn step_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered => Some(Background::Color(colors::BG_ELEVATED.scale_alpha(0.35))),
        button::Status::Pressed => Some(Background::Color(colors::BG_ELEVATED.scale_alpha(0.55))),
        button::Status::Active | button::Status::Disabled => None,
    };
    button::Style {
        background,
        text_color: colors::TEXT_PRIMARY,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        ..button::Style::default()
    }
}

pub fn progress_timeline<'a, Message: Clone + 'a>(
    steps: &[WorkflowStep],
    session: &WorkflowSession,
    anim: &AnimState,
    warning_step: Option<StepId>,
    on_select: impl Fn(StepId) -> Message + 'a,
) -> Element<'a, Message> {
    let running: Option<ActivityKind> = session.running_activity();
    let step_count = steps.len().max(1);

    let mut connectors = Vec::with_capacity(steps.len().saturating_sub(1));
    for pair in steps.windows(2) {
        connectors.push(connector_visual(&pair[0], &pair[1], running));
    }

    let mut running_indices = Vec::new();
    let mut step_columns = row![].spacing(0).width(Length::Fill);

    for (idx, step) in steps.iter().enumerate() {
        let visual = node_visual(step, running, session.failed_step_id);
        if visual == NodeVisual::Running {
            running_indices.push(idx);
        }
        let selected = session.selected_step_id == step.id;
        let is_warning = warning_step == Some(step.id)
            && !matches!(visual, NodeVisual::Running | NodeVisual::Failed);

        let title_color = if is_warning {
            colors::WARNING
        } else if selected || matches!(visual, NodeVisual::Current | NodeVisual::Running) {
            colors::TEXT_PRIMARY
        } else if visual == NodeVisual::Failed {
            colors::DANGER
        } else if visual == NodeVisual::Done {
            colors::TEXT_PRIMARY
        } else {
            colors::TEXT_MUTED
        };

        let mut col = column![
            node_circle_view(step, visual, selected, is_warning),
            text(step.title)
                .font(UI_FONT)
                .size(12)
                .color(title_color)
                .align_x(iced::alignment::Horizontal::Center),
        ]
        .spacing(6)
        .align_x(Alignment::Center)
        .width(Length::Fill);

        if let Some((badge, badge_bg, badge_border, badge_text)) =
            step_badge_display(step, visual, is_warning)
        {
            col = col.push(
                container(text(badge).font(MONO_FONT).size(10.5).color(badge_text))
                    .padding([2, 7])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(badge_bg)),
                        border: Border {
                            color: badge_border,
                            width: 1.0,
                            radius: 999.0.into(),
                        },
                        ..container::Style::default()
                    }),
            );
        }

        let step_btn = button(col)
            .width(Length::FillPortion(1))
            .padding([NODE_TOP_PAD as u16, 4])
            .style(step_button_style)
            .on_press(on_select(step.id));

        step_columns = step_columns.push(step_btn);
    }

    let selected_idx = session.selected_step_id.index();
    let ring_color = if warning_step == Some(session.selected_step_id)
        && !running_indices.contains(&selected_idx)
        && session.failed_step_id != Some(session.selected_step_id)
    {
        colors::WARNING
    } else {
        colors::ACCENT_BLUE
    };

    let rail_canvas: Element<'a, Message> = canvas(TimelineRail {
        connectors,
        running_indices,
        ring_pos: anim.ring_pos,
        ring_color,
        spinner_phase: anim.spinner_phase,
        reduced_motion: anim.reduced_motion,
        step_count,
    })
    .width(Length::Fill)
    .height(Length::Fixed(RAIL_HEIGHT))
    .into();

    let rail_stack: Element<'a, Message> = Stack::new()
        .width(Length::Fill)
        .push(step_columns)
        .push_under(rail_canvas)
        .into();

    let mut root = column![rail_stack].spacing(8).width(Length::Fill);

    if let Some(kind) = running {
        root = root.push(
            container(
                row![
                    svg(icons::step_icon_handle(icons::StepIconKind::from_step(
                        git_canvas_core::workflow::activity_step(kind)
                    )))
                    .width(13)
                    .height(13)
                    .style(|_, _| svg::Style {
                        color: Some(colors::ACCENT_BLUE),
                    }),
                    text(activity_label(kind))
                        .font(UI_FONT)
                        .size(12)
                        .color(colors::ACCENT_BLUE),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .center_x(Length::Fill),
        );
    }

    root.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_centers_and_connector_spans_are_evenly_spaced_with_circle_clearance() {
        let width = 1000.0;
        assert!((column_center_x(width, 5, 0.0) - 100.0).abs() < 0.01);
        assert!((column_center_x(width, 5, 2.0) - 500.0).abs() < 0.01);
        assert!((column_center_x(width, 5, 4.0) - 900.0).abs() < 0.01);

        let (x1, x2) = connector_span(width, 5, 0).expect("connector span");
        // Circle 0 center 100 + 23 = 123; Circle 1 center 300 - 23 = 277
        assert!((x1 - 123.0).abs() < 0.01);
        assert!((x2 - 277.0).abs() < 0.01);
        assert!(connector_span(80.0, 5, 0).is_none());
    }

    #[test]
    fn warning_step_overrides_badge_to_canh_bao() {
        let step = WorkflowStep {
            id: StepId::Commits,
            title: "Tạo Commits",
            subtitle: "Preview 540 commits".to_string(),
            state: git_canvas_core::workflow::StepState::Current,
            badge: Some("Preview".to_string()),
        };

        let (label, _bg, _border, text_color) =
            step_badge_display(&step, NodeVisual::Current, true).expect("warning badge");
        assert_eq!(label, "Cảnh báo");
        assert_eq!(text_color, colors::WARNING);

        let (normal_label, _, _, _) =
            step_badge_display(&step, NodeVisual::Current, false).expect("normal badge");
        assert_eq!(normal_label, "Preview");

        // Running/Failed still supersede the warning badge.
        let (failed_label, _, _, failed_color) =
            step_badge_display(&step, NodeVisual::Failed, true).expect("failed badge");
        assert_eq!(failed_label, "Preview");
        assert_eq!(failed_color, colors::DANGER);
    }
}
