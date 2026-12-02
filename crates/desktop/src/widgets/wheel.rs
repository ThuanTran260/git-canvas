//! Shared mouse-wheel helpers for the brush toolbar and the heatmap.

use iced::mouse::ScrollDelta;

/// Minimum smooth-scroll (pixel) distance that counts as one wheel notch.
const PIXEL_NOTCH_THRESHOLD: f32 = 30.0;

/// Wheel delta -> brush step: one notch is +1 (up) or -1 (down), else 0.
/// Uses `x` when `y` is 0. Small touchpad `Pixels` deltas are ignored.
pub fn wheel_notch(delta: ScrollDelta) -> i32 {
    let (x, y, min) = match delta {
        ScrollDelta::Lines { x, y } => (x, y, 0.0),
        ScrollDelta::Pixels { x, y } => (x, y, PIXEL_NOTCH_THRESHOLD),
    };
    let axis = if y == 0.0 { x } else { y };
    if axis > 0.0 && axis >= min {
        1
    } else if axis < 0.0 && -axis >= min {
        -1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_notch_lines_and_pixels() {
        let lines = |x, y| ScrollDelta::Lines { x, y };
        let pixels = |x, y| ScrollDelta::Pixels { x, y };
        assert_eq!(wheel_notch(lines(0.0, 1.0)), 1);
        assert_eq!(wheel_notch(lines(0.0, -2.0)), -1);
        assert_eq!(wheel_notch(lines(1.0, 0.0)), 1);
        assert_eq!(wheel_notch(pixels(0.0, 5.0)), 0);
        assert_eq!(wheel_notch(pixels(0.0, -45.0)), -1);
        assert_eq!(wheel_notch(lines(0.0, 0.0)), 0);
        assert_eq!(wheel_notch(pixels(0.0, 0.0)), 0);
    }
}
