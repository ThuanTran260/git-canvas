//! Loading visuals: the heatmap input blocker,
//! the stage activity strip, the preview skeleton, and the top shimmer bar,
//! all sharing one canvas spinner arc.

use std::f32::consts::{FRAC_PI_2, TAU};

use iced::widget::{canvas, column, container, mouse_area, opaque, row, space, text};
use iced::{
    mouse, Alignment, Background, Border, Color, Element, Length, Point, Radians,
    Rectangle, Renderer, Size, Theme,
};

use crate::anim;
use crate::glass;
use crate::theme::role;

const SKELETON_WIDTHS: [u16; 4] = [92, 78, 85, 64];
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

/// Invisible layer over the heatmap while a fetch is in flight, so stale cells are not
/// painted. The canvas draws the loading veil itself.
pub fn heatmap_input_blocker<'a, Message: Clone + 'a>() -> Element<'a, Message> {
    opaque(
        mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .interaction(mouse::Interaction::Progress),
    )
}

/// Slim status strip shown at the top of the stage card while an activity runs.
pub fn activity_status_strip<'a, Message: Clone + 'a>(
    label: &'a str,
    spinner_phase: f32,
    reduced_motion: bool,
    alpha: f32,
) -> Element<'a, Message> {
    container(
        row![
            spinner_canvas(spinner_phase, reduced_motion, 14.0, 1.8, role::PRIMARY.scale_alpha(alpha)),
            text(label)
                .size(12)
                .color(role::LABEL.scale_alpha(alpha))
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .width(Length::Fill)
    .style(move |theme| {
        let s = glass::faded(glass::banner_style(role::PRIMARY)(theme), alpha);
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
    use crate::theme;
    use crate::views::guide_zone::overlay_harness;
    use iced::widget::{mouse_area, space, Stack};
    use iced::{mouse, Element, Length, Point, Size};
    use iced_runtime::core::widget::Tree;
    use iced_runtime::core::Layout;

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
    fn heatmap_input_blocker_swallows_clicks_underneath() {
        for button in overlay_harness::BUTTONS {
            for at in probe_points() {
                let overlay = heatmap_input_blocker();
                let messages = overlay_harness::press(over_under(overlay), SIZE, at, button);
                assert!(
                    !messages.contains(&TestMsg::Under),
                    "{button:?} at {at:?} reached the layer below: {messages:?}"
                );
            }
        }
    }

    #[test]
    fn heatmap_input_blocker_shows_the_progress_cursor() {
        let renderer = theme::test_renderer(16.0);
        let blocker: Element<'_, TestMsg> = heatmap_input_blocker();
        let node = overlay_harness::layout(heatmap_input_blocker::<TestMsg>(), SIZE);
        let tree = Tree::new(blocker.as_widget());
        let viewport = iced::Rectangle::with_size(SIZE);
        for at in probe_points() {
            let interaction = blocker.as_widget().mouse_interaction(
                &tree,
                Layout::new(&node),
                mouse::Cursor::Available(at),
                &viewport,
                &renderer,
            );
            assert_eq!(interaction, mouse::Interaction::Progress, "at {at:?}");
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
