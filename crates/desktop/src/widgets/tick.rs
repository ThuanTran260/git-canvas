//! A tick that can be drawn part of the way: the short arm first, then the long one.

use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::Renderer as _;
use iced::widget::canvas::{Frame, LineCap, LineJoin, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Vector};

/// Start, corner and end of the tick, as shares of its bounds.
const POINTS: [(f32, f32); 3] = [(0.18, 0.52), (0.42, 0.74), (0.82, 0.30)];

/// The tick, drawn up to `progress` of its length, short arm first, inside `bounds`.
#[allow(dead_code)] // for the step marks built on this
pub fn draw_tick(
    renderer: &mut Renderer,
    bounds: Rectangle,
    progress: f32,
    color: Color,
    width: f32,
) {
    let progress = progress.clamp(0.0, 1.0);
    if progress <= 0.0 || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return;
    }
    let [start, corner, end] =
        POINTS.map(|(x, y)| Point::new(x * bounds.width, y * bounds.height));
    let (short, long) = (start.distance(corner), corner.distance(end));
    let drawn = progress * (short + long);
    let along = |from: Point, to: Point, share: f32| from + (to - from) * share.min(1.0);
    let path = Path::new(|path| {
        path.move_to(start);
        path.line_to(along(start, corner, drawn / short));
        if drawn > short {
            path.line_to(along(corner, end, (drawn - short) / long));
        }
    });

    let mut frame = Frame::new(renderer, bounds.size());
    frame.stroke(
        &path,
        Stroke::default()
            .with_color(color)
            .with_width(width)
            .with_line_cap(LineCap::Round)
            .with_line_join(LineJoin::Round),
    );
    let geometry = frame.into_geometry();
    renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
        renderer.draw_geometry(geometry);
    });
}

#[cfg(test)]
mod tests {
    use iced::advanced::renderer::Headless as _;
    use iced::{Point, Size};

    use super::*;
    use crate::theme::{self, role};

    /// Columns of a 40x40 tick that have something drawn in them.
    fn drawn_columns(progress: f32) -> Vec<u32> {
        let mut renderer = theme::test_renderer(13.0);
        let size = Size::new(40.0, 40.0);
        iced::advanced::Renderer::reset(&mut renderer, Rectangle::with_size(size));
        draw_tick(&mut renderer, Rectangle::new(Point::ORIGIN, size), progress, Color::WHITE, 3.0);
        let rgba = theme::skia(&mut renderer).screenshot(
            Size::new(40, 40),
            1.0,
            Color { a: 1.0, ..role::BACKDROP_BASE },
        );
        (0..40)
            .filter(|x| (0..40).any(|y| rgba[((y * 40 + x) * 4) as usize] > 128))
            .collect()
    }

    #[test]
    fn the_tick_is_drawn_in_order() {
        assert!(drawn_columns(0.0).is_empty());
        let quarter = drawn_columns(0.25);
        let whole = drawn_columns(1.0);
        assert!(!quarter.is_empty(), "something of the short arm");
        // The short arm is on the left, the long one reaches to the right.
        assert!(*quarter.last().unwrap() < 20, "{quarter:?}");
        assert!(*whole.first().unwrap() <= 9 && *whole.last().unwrap() >= 31, "{whole:?}");
        let half = drawn_columns(0.6);
        assert!(half.last() > quarter.last() && half.last() < whole.last(), "{half:?}");
    }
}
