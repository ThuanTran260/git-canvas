use std::cell::RefCell;
use std::f32::consts::TAU;

use git_canvas_core::workflow::{
    activity_label, connector_visual, node_visual, ActivityKind, ConnectorVisual, NodeVisual,
    StepId, WorkflowSession, WorkflowStep,
};
use iced::widget::{button, canvas, column, container, row, text, Stack};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Radians, Rectangle, Size, Theme};

use crate::anim::{self, AnimState};
use crate::glass;
use crate::icons::{self, IconKind};
use crate::theme::{colors, radii, tokens, MONO_FONT_MEDIUM, UI_FONT, UI_FONT_SEMIBOLD};

const NODE_DIAMETER: f32 = 36.0;
const NODE_TOP_PAD: f32 = 8.0;
const RAIL_CENTER_Y: f32 = NODE_TOP_PAD + NODE_DIAMETER * 0.5;
const RAIL_HEIGHT: f32 = NODE_TOP_PAD + NODE_DIAMETER + 10.0;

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

fn flowing_shimmer_segment(x1: f32, x2: f32, shimmer_phase: f32) -> (f32, f32) {
    let span = (x2 - x1).max(0.0);
    let seg_len = (span * 0.38).clamp(14.0, 40.0).min(span);
    let eased = anim::ease_in_out_sine(shimmer_phase.rem_euclid(1.0));
    let sx1 = (x1 - seg_len) + (span + seg_len) * eased;
    (sx1, sx1 + seg_len)
}

struct TimelineRail {
    connectors: Vec<ConnectorVisual>,
    running_indices: Vec<usize>,
    ring_pos: f32,
    ring_color: Color,
    spinner_phase: f32,
    shimmer_phase: f32,
    reduced_motion: bool,
    step_count: usize,
}

#[derive(PartialEq, Eq)]
struct TimelineRailKey {
    connectors: Vec<ConnectorVisual>,
    running_indices: Vec<usize>,
    ring_pos_bits: u32,
    ring_color: [u8; 4],
    spinner_phase_bits: u32,
    shimmer_phase_bits: u32,
    reduced_motion: bool,
    step_count: usize,
    width_bits: u32,
    height_bits: u32,
}

impl TimelineRailKey {
    fn from_rail(rail: &TimelineRail, bounds: Size) -> Self {
        let has_running = !rail.running_indices.is_empty() && !rail.reduced_motion;
        let has_flowing =
            rail.connectors.contains(&ConnectorVisual::Flowing) && !rail.reduced_motion;
        Self {
            connectors: rail.connectors.clone(),
            running_indices: rail.running_indices.clone(),
            ring_pos_bits: rail.ring_pos.to_bits(),
            ring_color: rail.ring_color.into_rgba8(),
            spinner_phase_bits: if has_running { rail.spinner_phase.to_bits() } else { 0 },
            shimmer_phase_bits: if has_flowing { rail.shimmer_phase.to_bits() } else { 0 },
            reduced_motion: rail.reduced_motion,
            step_count: rail.step_count,
            width_bits: bounds.width.to_bits(),
            height_bits: bounds.height.to_bits(),
        }
    }

    fn matches(&self, rail: &TimelineRail, bounds: Size) -> bool {
        let has_running = !rail.running_indices.is_empty() && !rail.reduced_motion;
        let has_flowing =
            rail.connectors.contains(&ConnectorVisual::Flowing) && !rail.reduced_motion;
        self.reduced_motion == rail.reduced_motion
            && self.step_count == rail.step_count
            && self.ring_pos_bits == rail.ring_pos.to_bits()
            && self.ring_color == rail.ring_color.into_rgba8()
            && self.spinner_phase_bits == if has_running { rail.spinner_phase.to_bits() } else { 0 }
            && self.shimmer_phase_bits == if has_flowing { rail.shimmer_phase.to_bits() } else { 0 }
            && self.width_bits == bounds.width.to_bits()
            && self.height_bits == bounds.height.to_bits()
            && self.connectors == rail.connectors
            && self.running_indices == rail.running_indices
    }
}

#[derive(Default)]
struct TimelineRailState {
    cache: canvas::Cache,
    last_key: RefCell<Option<TimelineRailKey>>,
}

impl<Message> canvas::Program<Message> for TimelineRail {
    type State = TimelineRailState;

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        {
            let mut last = state.last_key.borrow_mut();
            if !last.as_ref().is_some_and(|k| k.matches(self, bounds.size())) {
                state.cache.clear();
                *last = Some(TimelineRailKey::from_rail(self, bounds.size()));
            }
        }

        vec![state.cache.draw(renderer, bounds.size(), |frame| {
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
                            canvas::Stroke::default()
                                .with_color(colors::BORDER)
                                .with_width(2.0)
                                .with_line_cap(canvas::LineCap::Round),
                        );
                    }
                    ConnectorVisual::Filled => {
                        let line = canvas::Path::line(Point::new(x1, cy), Point::new(x2, cy));
                        frame.stroke(
                            &line,
                            canvas::Stroke::default()
                                .with_color(colors::ACCENT_GREEN)
                                .with_width(2.0)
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
                                    .with_width(2.0)
                                    .with_line_cap(canvas::LineCap::Round),
                            );

                            let span = (x2 - x1).max(0.0);
                            if span > 0.0 {
                                let (raw_sx1, raw_sx2) =
                                    flowing_shimmer_segment(x1, x2, self.shimmer_phase);
                                let sx1 = raw_sx1.max(x1);
                                let sx2 = raw_sx2.min(x2);
                                if sx2 > sx1 {
                                    let shimmer =
                                        canvas::Path::line(Point::new(sx1, cy), Point::new(sx2, cy));
                                    frame.stroke(
                                        &shimmer,
                                        canvas::Stroke::default()
                                            .with_color(colors::ACCENT_BLUE)
                                            .with_width(3.0)
                                            .with_line_cap(canvas::LineCap::Round),
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // Animated active ring accent tracked by anim.ring_pos with soft double-halo
            let clamped_ring = self
                .ring_pos
                .clamp(0.0, self.step_count.saturating_sub(1) as f32);
            let ring_center = Point::new(column_center_x(w, self.step_count, clamped_ring), cy);
            let outer_halo = canvas::Path::circle(ring_center, NODE_DIAMETER * 0.5 + 5.5);
            frame.stroke(
                &outer_halo,
                canvas::Stroke::default()
                    .with_color(self.ring_color.scale_alpha(0.22))
                    .with_width(3.5),
            );
            let active_ring = canvas::Path::circle(ring_center, NODE_DIAMETER * 0.5 + 3.0);
            frame.stroke(
                &active_ring,
                canvas::Stroke::default()
                    .with_color(self.ring_color.scale_alpha(0.88))
                    .with_width(2.0),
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
        })]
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
            colors::WARNING.scale_alpha(0.15),
            colors::WARNING.scale_alpha(tokens::PILL_BORDER_ALPHA),
            colors::WARNING,
        ));
    }
    let badge = step.badge.as_ref()?;
    let (bg, border, text) = match visual {
        NodeVisual::Failed => (
            colors::DANGER.scale_alpha(0.15),
            colors::DANGER.scale_alpha(tokens::PILL_BORDER_ALPHA),
            colors::DANGER,
        ),
        NodeVisual::Done => (
            colors::ACCENT_GREEN_DIM.scale_alpha(0.15),
            colors::ACCENT_GREEN.scale_alpha(tokens::PILL_BORDER_ALPHA),
            colors::ACCENT_GREEN,
        ),
        NodeVisual::Current | NodeVisual::Running => (
            colors::ACCENT_BLUE.scale_alpha(0.15),
            colors::ACCENT_BLUE.scale_alpha(tokens::PILL_BORDER_ALPHA),
            colors::ACCENT_BLUE,
        ),
        NodeVisual::Upcoming => (colors::BG_CANVAS, colors::BORDER, colors::TEXT_MUTED),
    };
    Some((badge.clone(), bg, border, text))
}

fn node_circle_view<'a, Message: 'a>(
    step: &WorkflowStep,
    visual: NodeVisual,
    selected: bool,
    is_warning: bool,
) -> Element<'a, Message> {
    let (bg, border_color, border_width, inner): (Color, Color, f32, Element<'a, Message>) =
        if is_warning && !matches!(visual, NodeVisual::Running | NodeVisual::Failed) {
            (
                colors::BG_ELEVATED,
                colors::WARNING,
                2.0,
                text(step.id.as_u8().to_string())
                    .font(MONO_FONT_MEDIUM)
                    .size(11)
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
                    if selected { 2.0 } else { 1.0 },
                    icons::icon(IconKind::Check, 16.0, Color::WHITE),
                ),
                NodeVisual::Running => (
                    colors::BG_ELEVATED,
                    colors::ACCENT_BLUE,
                    2.0,
                    text(step.id.as_u8().to_string())
                        .font(MONO_FONT_MEDIUM)
                        .size(11)
                        .color(colors::ACCENT_BLUE)
                        .into(),
                ),
                NodeVisual::Failed => (
                    Color::from_rgb8(0x2d, 0x16, 0x19),
                    colors::DANGER,
                    2.0,
                    icons::icon(IconKind::Alert, 16.0, colors::DANGER),
                ),
                NodeVisual::Current => (
                    colors::BG_ELEVATED,
                    colors::ACCENT_BLUE,
                    2.0,
                    text(step.id.as_u8().to_string())
                        .font(MONO_FONT_MEDIUM)
                        .size(11)
                        .color(colors::ACCENT_BLUE)
                        .into(),
                ),
                NodeVisual::Upcoming => (
                    colors::BG_CANVAS,
                    if selected {
                        colors::ACCENT_BLUE
                    } else {
                        colors::BORDER
                    },
                    if selected { 2.0 } else { 1.0 },
                    text(step.id.as_u8().to_string())
                        .font(MONO_FONT_MEDIUM)
                        .size(11)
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
            background: Some(glass::vertical_gradient_bg(&[
                (0.0, glass::blend_color(bg, Color::WHITE, 0.08)),
                (0.48, bg),
                (1.0, glass::blend_color(bg, Color::BLACK, 0.12)),
            ])),
            border: Border {
                color: border_color,
                width: border_width,
                radius: radii::PILL.into(),
            },
            snap: true,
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
        } else if matches!(visual, NodeVisual::Current | NodeVisual::Running) {
            colors::ACCENT_BLUE
        } else if visual == NodeVisual::Failed {
            colors::DANGER
        } else if visual == NodeVisual::Done || selected {
            colors::TEXT_PRIMARY
        } else {
            colors::TEXT_MUTED
        };

        let mut col = column![
            node_circle_view(step, visual, selected, is_warning),
            text(step.title)
                .font(UI_FONT_SEMIBOLD)
                .size(12)
                .color(title_color)
                .align_x(iced::alignment::Horizontal::Center),
        ]
        .spacing(4)
        .align_x(Alignment::Center)
        .width(Length::Fill);

        if let Some((badge, badge_bg, badge_border, badge_text)) =
            step_badge_display(step, visual, is_warning)
        {
            col = col.push(
                container(
                    text(badge)
                        .font(MONO_FONT_MEDIUM)
                        .size(11)
                        .color(badge_text)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .align_x(iced::alignment::Horizontal::Center),
                )
                .padding([2, 10])
                .style(move |_| container::Style {
                    background: Some(glass::vertical_gradient_bg(&[
                        (0.0, glass::blend_color(badge_bg, Color::WHITE, 0.05)),
                        (0.50, badge_bg),
                        (1.0, glass::blend_color(badge_bg, Color::BLACK, 0.08)),
                    ])),
                    border: Border {
                        color: badge_border,
                        width: 1.0,
                        radius: 10.0.into(),
                    },
                    snap: true,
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
        shimmer_phase: anim.shimmer_phase,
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
                    icons::icon(
                        IconKind::from_step(git_canvas_core::workflow::activity_step(kind)),
                        13.0,
                        colors::ACCENT_BLUE,
                    ),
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

    #[test]
    fn flowing_shimmer_travels_smoothly_from_left_entry_to_right_exit() {
        let (x1, x2) = (123.0, 277.0);
        let (start_x1, start_x2) = flowing_shimmer_segment(x1, x2, 0.0);
        assert!(start_x1 < x1, "shimmer starts off left edge before clip");
        assert!((start_x2 - x1).abs() < 0.01, "leading edge meets x1 at phase 0");

        let (mid_x1, mid_x2) = flowing_shimmer_segment(x1, x2, 0.5);
        assert!(mid_x1 > x1 && mid_x2 < x2, "centered mid-span: ({mid_x1}, {mid_x2})");

        let (end_x1, end_x2) = flowing_shimmer_segment(x1, x2, 0.99);
        assert!(
            end_x1 > x2 - 2.0 && end_x2 > x2,
            "near-exit past x2 at phase 0.99: ({end_x1}, {end_x2})"
        );

        let (wrap_x1, wrap_x2) = flowing_shimmer_segment(x1, x2, 1.0);
        assert!(
            (wrap_x1 - start_x1).abs() < 0.01 && (wrap_x2 - start_x2).abs() < 0.01,
            "phase 1.0 wraps back to phase 0.0: ({wrap_x1}, {wrap_x2}) vs ({start_x1}, {start_x2})"
        );
    }

    #[test]
    fn timeline_rail_draws_flowing_shimmer_and_reduced_motion_without_chevrons() {
        crate::theme::register_bundled_fonts_for_test();
        let mut renderer: iced::Renderer =
            iced_tiny_skia::Renderer::new(UI_FONT, iced::Pixels(13.0));
        let theme = crate::theme::dark_theme();
        let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(900.0, RAIL_HEIGHT));

        for reduced_motion in [false, true] {
            let rail = TimelineRail {
                connectors: vec![
                    ConnectorVisual::Filled,
                    ConnectorVisual::Flowing,
                    ConnectorVisual::Empty,
                    ConnectorVisual::Empty,
                ],
                running_indices: vec![1],
                ring_pos: 1.0,
                ring_color: colors::ACCENT_BLUE,
                spinner_phase: 0.4,
                shimmer_phase: 0.5,
                reduced_motion,
                step_count: 5,
            };
            let state = TimelineRailState::default();
            let geoms = <TimelineRail as canvas::Program<()>>::draw(
                &rail,
                &state,
                &renderer,
                &theme,
                bounds,
                iced::mouse::Cursor::Unavailable,
            );
            assert_eq!(geoms.len(), 1);
        }

        // Also build & draw full progress_timeline
        let session = WorkflowSession::new(StepId::Sync);
        let steps = vec![
            WorkflowStep {
                id: StepId::Sync,
                title: "1. Đồng bộ GitHub",
                subtitle: String::new(),
                state: git_canvas_core::workflow::StepState::Current,
                badge: Some("Đang tải".to_string()),
            },
            WorkflowStep {
                id: StepId::Repo,
                title: "2. Repo đích",
                subtitle: String::new(),
                state: git_canvas_core::workflow::StepState::Upcoming,
                badge: Some("Chờ".to_string()),
            },
            WorkflowStep {
                id: StepId::Paint,
                title: "3. Tô / Auto-fill",
                subtitle: String::new(),
                state: git_canvas_core::workflow::StepState::Upcoming,
                badge: Some("Chờ".to_string()),
            },
            WorkflowStep {
                id: StepId::Commits,
                title: "4. Tạo Commits",
                subtitle: String::new(),
                state: git_canvas_core::workflow::StepState::Upcoming,
                badge: Some("Chờ".to_string()),
            },
            WorkflowStep {
                id: StepId::Push,
                title: "5. Push GitHub",
                subtitle: String::new(),
                state: git_canvas_core::workflow::StepState::Upcoming,
                badge: Some("Chờ".to_string()),
            },
        ];
        let anim = AnimState {
            shimmer_phase: 0.35,
            ..AnimState::default()
        };
        let view: Element<'_, StepId> = progress_timeline(&steps, &session, &anim, None, |s| s);
        let mut ui = iced_runtime::UserInterface::build(
            view,
            iced::Size::new(1000.0, 140.0),
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
        ui.draw(
            &mut renderer,
            &theme,
            &iced_runtime::core::renderer::Style {
                text_color: colors::TEXT_PRIMARY,
            },
            iced::mouse::Cursor::Unavailable,
        );
    }

    #[test]
    fn outer_halo_fits_inside_rail_bounds_without_clipping() {
        let outer_halo_extent = NODE_DIAMETER * 0.5 + 5.5 + 3.5 * 0.5;
        assert!(
            RAIL_CENTER_Y - outer_halo_extent > 0.0,
            "outer_halo top ({}) must stay inside rail y >= 0",
            RAIL_CENTER_Y - outer_halo_extent
        );
        assert!(
            RAIL_CENTER_Y + outer_halo_extent < RAIL_HEIGHT,
            "outer_halo bottom ({}) must stay inside rail height ({RAIL_HEIGHT})",
            RAIL_CENTER_Y + outer_halo_extent
        );
    }
}
