//! The point of light that runs from a finished step's row to the next. It is laid over the
//! sidebar's step list, draws only, and takes no input.

use iced::advanced::{layout, renderer, widget::Tree, Layout, Renderer as _, Widget};
use iced::{mouse, Border, Element, Length, Point, Rectangle, Renderer, Shadow, Size, Theme, Vector};

use crate::theme::role;

const DOT: f32 = 8.0;
const GLOW: f32 = 8.0;

pub struct StepLight {
    way: Option<(usize, usize, f32)>,
    rows: usize,
    spacing: f32,
    x: f32,
    moves_in_software: bool,
}

/// The light `way.2` of the way from row `way.0` to row `way.1`, over `rows` rows of one height
/// that are `spacing` apart, `x` from the left.
pub fn step_light(way: Option<(usize, usize, f32)>, rows: usize, spacing: f32, x: f32) -> StepLight {
    StepLight { way, rows, spacing, x, moves_in_software: false }
}

impl StepLight {
    /// Lets the light show in the software renderer, which tests draw with.
    #[cfg(test)]
    fn moves_in_software(mut self) -> Self {
        self.moves_in_software = true;
        self
    }
}

impl<'a, M: 'a> From<StepLight> for Element<'a, M> {
    fn from(light: StepLight) -> Self {
        Element::new(light)
    }
}

impl<M> Widget<M, Theme, Renderer> for StepLight {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let still = !self.moves_in_software && matches!(renderer, Renderer::Secondary(_));
        let Some((from, to, share)) = self.way.filter(|_| !still && self.rows > 0) else {
            return;
        };
        // Bright on the way, gone where it arrives.
        let alpha = (1.6 * (1.0 - share)).clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }
        let bounds = layout.bounds();
        let gaps = self.spacing * (self.rows - 1) as f32;
        let row = (bounds.height - gaps) / self.rows as f32;
        let centre = |index: usize| bounds.y + index as f32 * (row + self.spacing) + row / 2.0;
        let y = centre(from) + (centre(to) - centre(from)) * share;
        let color = role::HANDOVER_LIGHT.scale_alpha(alpha);
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle::new(
                    Point::new(bounds.x + self.x - DOT / 2.0, y - DOT / 2.0),
                    Size::new(DOT, DOT),
                ),
                border: Border { radius: (DOT / 2.0).into(), ..Border::default() },
                shadow: Shadow { color, offset: Vector::ZERO, blur_radius: GLOW },
                ..renderer::Quad::default()
            },
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test_rig::Rig;

    fn lit(way: Option<(usize, usize, f32)>) -> Vec<u8> {
        let view: Element<'_, ()> = step_light(way, 5, 2.0, 17.0).moves_in_software().into();
        Rig::new(220.0, 170.0).frame(0, view).pixels().to_vec()
    }

    /// Rows of the picture with something of the light in them.
    fn lit_rows(way: (usize, usize, f32)) -> Vec<u32> {
        let (dark, shot) = (lit(None), lit(Some(way)));
        (0..170u32)
            .filter(|y| {
                let at = ((y * 220 + 17) * 4) as usize;
                shot[at + 2].abs_diff(dark[at + 2]) > 60
            })
            .collect()
    }

    #[test]
    fn the_light_runs_from_one_row_to_the_next_and_fades_there() {
        // Five rows of 32.4 with 2 between them.
        let at_start = lit_rows((0, 1, 0.0));
        assert!(at_start.contains(&16) && !at_start.contains(&34), "{at_start:?}");
        let half = lit_rows((0, 1, 0.5));
        assert!(half.contains(&33) && !half.contains(&16), "{half:?}");
        let third_row = lit_rows((2, 3, 0.0));
        assert!(third_row.contains(&85), "{third_row:?}");
        assert!(lit_rows((0, 1, 1.0)).is_empty(), "gone where it arrives");
    }

    #[test]
    fn the_software_renderer_shows_no_light() {
        let view: Element<'_, ()> = step_light(Some((0, 1, 0.0)), 5, 2.0, 17.0).into();
        let shot = Rig::new(220.0, 170.0).frame(0, view);
        assert_eq!(shot.pixels(), lit(None));
    }
}
