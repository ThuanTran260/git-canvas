//! What lies under the map: a grid of dots that moves with it, and one soft light.

use std::cell::RefCell;

use iced::advanced::graphics::core::Transformation;
use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::image::{self, Renderer as _};
use iced::advanced::Renderer as _;
use iced::widget::canvas;
use iced::{Color, Point, Rectangle, Renderer, Size, Vector};

use super::camera::Camera;
use crate::theme::explore::{DOT, LIGHT};

/// World px between two dots, and the range their distance on screen is kept in.
const SPACING: f32 = 28.0;
const SPACING_RANGE: (f32, f32) = (16.0, 44.0);
/// The dots are built at the nearest of these steps per octave of zoom and scaled from there.
const STEPS: f32 = 4.0;
/// `SPACING_RANGE` reaches this many steps below `SPACING`, and as many above it.
const LOW_STEP: usize = 3;
/// Side of a dot, screen px.
const DOT_SIZE: f32 = 1.8;
/// Radius of the light in world px, and the smallest on screen.
const LIGHT_RADIUS: f32 = 420.0;
const LIGHT_MIN_RADIUS: f32 = 260.0;
/// Side of the picture of the light.
const LIGHT_PIXELS: u32 = 128;

/// The distance between two dots on screen at `scale`: doubled or halved into its range.
pub fn spacing(scale: f32) -> f32 {
    let mut gap = SPACING * scale;
    if !(gap.is_finite() && gap > 0.0) {
        return SPACING;
    }
    while gap < SPACING_RANGE.0 {
        gap *= 2.0;
    }
    while gap > SPACING_RANGE.1 {
        gap /= 2.0;
    }
    gap
}

/// The parts of the background that are built once and only moved after that.
pub struct Backdrop {
    /// One grid for each step of the spacing, built when it is first seen.
    dots: [canvas::Cache; 2 * LOW_STEP + 1],
    light: RefCell<Option<image::Handle>>,
    /// How often `dots` was built.
    #[cfg(test)]
    builds: std::cell::Cell<usize>,
}

impl Backdrop {
    pub fn new() -> Self {
        Self {
            dots: std::array::from_fn(|_| canvas::Cache::new()),
            light: RefCell::new(None),
            #[cfg(test)]
            builds: std::cell::Cell::new(0),
        }
    }

    /// Draws the light around the world point `at`, under everything else.
    pub fn draw_light(&self, renderer: &mut Renderer, camera: Camera, at: Point, bounds: Rectangle) {
        let radius = (LIGHT_RADIUS * camera.scale()).max(LIGHT_MIN_RADIUS);
        let middle = camera.to_screen(at) + Vector::new(bounds.x, bounds.y);
        let area = Rectangle::new(
            middle - Vector::new(radius, radius),
            Size::new(2.0 * radius, 2.0 * radius),
        );
        if !area.intersects(&bounds) {
            return;
        }
        let handle = self.light.borrow_mut().get_or_insert_with(light).clone();
        renderer.draw_image(image::Image::new(handle), area, bounds);
    }

    /// Draws the dots over `bounds`.
    pub fn draw_dots(&self, renderer: &mut Renderer, camera: Camera, bounds: Rectangle) {
        let gap = spacing(camera.scale());
        let step = ((gap / SPACING).log2() * STEPS).round();
        let built = SPACING * (step / STEPS).exp2();
        let cache = &self.dots[((step + LOW_STEP as f32) as usize).min(self.dots.len() - 1)];
        let ratio = gap / built;
        // Enough for the smallest ratio of a step, as another size would build the dots again;
        // and one gap more on each side, as the grid starts up to one gap outside the map.
        let least = (-0.5 / STEPS).exp2();
        let size = Size::new(bounds.width / least + 2.0 * built, bounds.height / least + 2.0 * built);
        let dots = cache.draw(renderer, size, |frame| {
            #[cfg(test)]
            self.builds.set(self.builds.get() + 1);
            let side = Size::new(DOT_SIZE, DOT_SIZE);
            let inset = Vector::new(DOT_SIZE / 2.0, DOT_SIZE / 2.0);
            for row in 0..=(size.height / built) as usize {
                for column in 0..=(size.width / built) as usize {
                    let at = Point::new(column as f32 * built, row as f32 * built);
                    frame.fill_rectangle(at - inset, side, DOT);
                }
            }
        });
        let origin = camera.to_screen(Point::ORIGIN);
        let start = Vector::new(
            bounds.x + origin.x.rem_euclid(gap) - gap,
            bounds.y + origin.y.rem_euclid(gap) - gap,
        );
        renderer.with_translation(start, |renderer| {
            renderer.with_transformation(Transformation::scale(ratio), |renderer| {
                renderer.draw_geometry(dots);
            });
        });
    }
}

/// A round light that fades out smoothly towards its rim; `iced` has no radial gradient.
fn light() -> image::Handle {
    let half = LIGHT_PIXELS as f32 / 2.0;
    let mut pixels = Vec::with_capacity((LIGHT_PIXELS * LIGHT_PIXELS * 4) as usize);
    for y in 0..LIGHT_PIXELS {
        for x in 0..LIGHT_PIXELS {
            let away = (x as f32 + 0.5 - half).hypot(y as f32 + 0.5 - half) / half;
            let left = 1.0 - away.min(1.0);
            let shown = left * left * (3.0 - 2.0 * left);
            pixels.extend(Color { a: LIGHT.a * shown, ..LIGHT }.into_rgba8());
        }
    }
    image::Handle::from_rgba(LIGHT_PIXELS, LIGHT_PIXELS, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explore::camera::{MAX_SCALE, MIN_SCALE};
    use crate::theme;
    use iced::advanced::renderer::Headless as _;

    #[test]
    fn the_dots_keep_their_distance_at_every_zoom() {
        let mut scale = MIN_SCALE / 40.0;
        while scale <= MAX_SCALE {
            let gap = spacing(scale);
            assert!((16.0..=44.0).contains(&gap), "{gap} at {scale}");
            let doublings = (gap / (SPACING * scale)).log2();
            assert!((doublings - doublings.round()).abs() < 1e-3, "{doublings} at {scale}");
            scale *= 1.03;
        }
        assert_eq!(spacing(1.0), 28.0);
        for odd in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(spacing(odd), 28.0);
        }
    }

    /// The places of the dots in a picture of the backdrop alone.
    fn dots(camera: Camera, bounds: Rectangle) -> Vec<(i32, i32)> {
        let mut renderer = theme::test_renderer(13.0);
        iced::advanced::Renderer::reset(&mut renderer, Rectangle::with_size(Size::new(400.0, 300.0)));
        renderer.with_layer(bounds, |renderer| {
            Backdrop::new().draw_dots(renderer, camera, bounds);
        });
        let shot = theme::skia(&mut renderer).screenshot(Size::new(400, 300), 1.0, Color::BLACK);
        shot.as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[2] > 20)
            .map(|(i, _)| ((i % 400) as i32, (i / 400) as i32))
            .collect()
    }

    #[test]
    fn a_dot_stands_on_the_world_origin_and_the_grid_fills_the_map() {
        let bounds = Rectangle::new(Point::new(50.0, 20.0), Size::new(300.0, 200.0));
        for (scale, pan) in [(1.0, Vector::new(133.0, 77.0)), (0.3, Vector::new(-40.0, 900.0))] {
            let mut camera = Camera::new();
            camera.zoom_to(scale, Point::ORIGIN);
            camera.jump();
            camera.pan(pan);
            let found = dots(camera, bounds);
            assert!(found.iter().all(|&(x, y)| {
                bounds.expand(1.0).contains(Point::new(x as f32, y as f32))
            }));
            let gap = spacing(scale);
            let origin = camera.to_screen(Point::ORIGIN) + Vector::new(bounds.x, bounds.y);
            let mut expected = 0;
            for row in -80..80 {
                for column in -80..80 {
                    let at = origin + Vector::new(column as f32 * gap, row as f32 * gap);
                    if !bounds.shrink(3.0).contains(at) {
                        continue;
                    }
                    expected += 1;
                    let near = found.iter().any(|&(x, y)| {
                        (x as f32 + 0.5 - at.x).abs() < 2.0 && (y as f32 + 0.5 - at.y).abs() < 2.0
                    });
                    assert!(near, "no dot at {at:?} at {scale}");
                }
            }
            assert!(expected > 30, "{expected}");
        }
    }

    /// How often the dots are built while the map is drawn once at each of `scales`.
    fn builds(scales: impl Iterator<Item = f32>) -> usize {
        let mut renderer = theme::test_renderer(13.0);
        let backdrop = Backdrop::new();
        let bounds = Rectangle::with_size(Size::new(1900.0, 980.0));
        for scale in scales {
            let mut camera = Camera::new();
            camera.zoom_to(scale, Point::new(700.0, 300.0));
            camera.jump();
            iced::advanced::Renderer::reset(&mut renderer, bounds);
            backdrop.draw_dots(&mut renderer, camera, bounds);
        }
        backdrop.builds.get()
    }

    #[test]
    fn zooming_builds_the_dots_once_per_step() {
        // A step reaches an eighth of an octave to each side.
        assert_eq!(builds((-11..=11).map(|i| (i as f32 / 96.0).exp2())), 1);
        // From 100% to 25% in 121 frames. The dots go from 28 px to 16 px apart in 4 steps, then
        // start again at 32 px, which is a fifth, and pass the same ones.
        let whole = || (0..=120).map(|i| (i as f32 / -60.0).exp2());
        assert_eq!(builds(whole()), 5);
        assert_eq!(builds(whole().chain(whole())), 5, "a second zoom builds nothing");
        // Every step there is.
        assert_eq!(builds((0..=700).map(|i| 0.05 * (i as f32 / 100.0).exp2())), 2 * LOW_STEP + 1);
    }

    #[test]
    fn the_light_is_brightest_at_its_point_and_ends_softly() {
        let mut renderer = theme::test_renderer(13.0);
        let bounds = Rectangle::with_size(Size::new(400.0, 300.0));
        iced::advanced::Renderer::reset(&mut renderer, bounds);
        let at = Point::new(100.0, 150.0);
        Backdrop::new().draw_light(&mut renderer, Camera::new(), at, bounds);
        let shot = theme::skia(&mut renderer).screenshot(Size::new(400, 300), 1.0, Color::BLACK);
        let blue = |x: usize| shot[(150 * 400 + x) * 4 + 2];
        assert!(blue(100) > 60 && blue(100) > blue(250) && blue(250) > blue(395), "{}", blue(100));
        for x in 101..400 {
            assert!(blue(x).abs_diff(blue(x - 1)) <= 3, "a step at {x}");
        }
    }
}
