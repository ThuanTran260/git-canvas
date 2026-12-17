//! Static window backdrop: the base colour plus three linear colour washes.

use iced::gradient::Linear;
use iced::widget::{container, space, Stack};
use iced::{Background, Color, Degrees, Element, Gradient, Length};

use crate::theme::role;

/// Fraction of its gradient line over which a wash fades to transparent.
const FADE_END: f32 = 0.32;

fn fill_layer<'a, M: 'a>(background: Background) -> Element<'a, M> {
    container(space::Space::new())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(background),
            ..container::Style::default()
        })
        .into()
}

/// A wash that starts at `peak` alpha and fades out along `angle` (CSS convention).
fn wash<'a, M: 'a>(angle: f32, color: Color, peak: f32) -> Element<'a, M> {
    let linear = Linear::new(Degrees(angle))
        .add_stop(0.0, color.scale_alpha(peak))
        .add_stop(FADE_END, color.scale_alpha(0.0));
    fill_layer(Background::Gradient(Gradient::Linear(linear)))
}

/// Full-window backdrop behind the glass panels: plain gradient fills, no image.
pub fn window_backdrop<'a, M: 'a>() -> Element<'a, M> {
    Stack::new()
        .width(Length::Fill)
        .height(Length::Fill)
        .push(fill_layer(Background::Color(role::BACKDROP_BASE)))
        // Blue from the top left, teal from the top right, green from the bottom.
        .push(wash(
            135.0,
            role::BACKDROP_GLOW_BLUE,
            role::GLOW_PEAK_ALPHA_BLUE,
        ))
        .push(wash(
            225.0,
            role::BACKDROP_GLOW_TEAL,
            role::GLOW_PEAK_ALPHA_TEAL,
        ))
        .push(wash(
            0.0,
            role::BACKDROP_GLOW_GREEN,
            role::GLOW_PEAK_ALPHA_GREEN,
        ))
        .into()
}

#[cfg(test)]
mod tests {
    use iced_runtime::core::renderer::Headless as _;
    use iced_runtime::user_interface::{Cache, UserInterface};

    use super::*;
    use crate::glass::{composite_over, contrast_ratio};
    use crate::theme::{self, role};

    const WIDTH: u32 = 1360;
    const HEIGHT: u32 = 860;

    fn render() -> Vec<u8> {
        let mut renderer: iced::Renderer =
            iced_tiny_skia::Renderer::new(theme::UI_FONT, iced::Pixels(13.0));
        let size = iced::Size::new(WIDTH as f32, HEIGHT as f32);
        let mut ui =
            UserInterface::build(window_backdrop::<()>(), size, Cache::new(), &mut renderer);
        ui.draw(
            &mut renderer,
            &theme::dark_theme(),
            &iced_runtime::core::renderer::Style {
                text_color: role::LABEL,
            },
            iced::mouse::Cursor::Unavailable,
        );
        renderer.screenshot(iced::Size::new(WIDTH, HEIGHT), 1.0, Color::BLACK)
    }

    fn pixel(rgba: &[u8], x: u32, y: u32) -> Color {
        let i = ((y * WIDTH + x) * 4) as usize;
        Color::from_rgb8(rgba[i], rgba[i + 1], rgba[i + 2])
    }

    fn assert_labels_readable_over(backdrop: Color, at: &str) {
        let panel = composite_over(role::GLASS_FILL_TOP, backdrop);
        for fg in [role::LABEL, role::SECONDARY_LABEL] {
            let ratio = contrast_ratio(fg, panel);
            assert!(ratio >= 4.5, "{at}: {fg:?} {ratio:.2} < 4.5");
        }
    }

    #[test]
    fn labels_readable_over_lightest_backdrop_point() {
        const { assert!(role::GLOW_PEAK_ALPHA_TEAL <= 0.089) };
        // Each wash at its peak strength.
        for (name, glow, peak) in [
            ("blue", role::BACKDROP_GLOW_BLUE, role::GLOW_PEAK_ALPHA_BLUE),
            ("teal", role::BACKDROP_GLOW_TEAL, role::GLOW_PEAK_ALPHA_TEAL),
            (
                "green",
                role::BACKDROP_GLOW_GREEN,
                role::GLOW_PEAK_ALPHA_GREEN,
            ),
        ] {
            assert_labels_readable_over(
                composite_over(glow.scale_alpha(peak), role::BACKDROP_BASE),
                name,
            );
        }
        // And the drawn result, where washes may overlap.
        let rgba = render();
        for y in (0..HEIGHT).step_by(4).chain([HEIGHT - 1]) {
            for x in (0..WIDTH).step_by(4).chain([WIDTH - 1]) {
                assert_labels_readable_over(pixel(&rgba, x, y), &format!("({x},{y})"));
            }
        }
    }

    #[test]
    fn backdrop_washes_top_left_blue_top_right_teal_bottom_green() {
        let rgba = render();
        let base = role::BACKDROP_BASE.into_rgba8();
        let delta = |x, y| {
            let p = pixel(&rgba, x, y).into_rgba8();
            [0, 1, 2].map(|i| i16::from(p[i]) - i16::from(base[i]))
        };
        let [r, g, b] = delta(2, 2);
        assert!(b > g && g > r && r >= 0, "top-left blue: {r} {g} {b}");
        let [r, g, b] = delta(WIDTH - 3, 2);
        assert!(g >= 5 && g >= b, "top-right teal: {r} {g} {b}");
        let [r, g, b] = delta(WIDTH / 2, HEIGHT - 3);
        assert!(g >= 5 && g > r && g > b, "bottom green: {r} {g} {b}");
        // Every wash has faded out in the middle of the window.
        let [r, g, b] = delta(WIDTH / 2, HEIGHT / 2);
        assert!(
            r.abs() <= 1 && g.abs() <= 1 && b.abs() <= 1,
            "centre: {r} {g} {b}"
        );
    }
}
