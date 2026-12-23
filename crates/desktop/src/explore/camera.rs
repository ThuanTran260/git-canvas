//! The view onto the map: zoom, pan and flights. Pure: time is passed in.

use iced::{Point, Rectangle, Size, Vector};

use crate::motion::Spring;

pub const MIN_SCALE: f32 = 0.08;
pub const MAX_SCALE: f32 = 3.0;
const ZOOM_STIFFNESS: f32 = 170.0;
const FLY_STIFFNESS: f32 = 95.0;
/// The spring carries `ln(scale)` times this, so its settle threshold is fine enough.
const LOG_UNITS: f32 = 1000.0;
/// Smallest scale at all, so that nothing is ever divided by zero.
const TINY_SCALE: f32 = 1e-6;
/// How far past a fit of everything the wheel may still go out, as a share of its scale.
const FIT_SLACK: f32 = 0.5;
/// Time constant of the pan inertia, seconds.
const GLIDE_SECS: f32 = 0.25;
/// A spring this close to its target and this slow has arrived (px, or `LOG_UNITS`).
/// `Spring`'s own threshold is finer than the eye and would add 0.3 s to a long flight.
const ARRIVE_DISTANCE: f32 = 0.25;
const ARRIVE_SPEED: f32 = 5.0;
/// A glide slower than this (px/s) is over.
const GLIDE_STOP: f32 = 5.0;

/// Where the camera is heading, to come back to later.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraState {
    world: Point,
    screen: Point,
    scale: f32,
    floor: f32,
}

impl CameraState {
    /// Everything in the world has moved by `by` world px: goes along.
    pub fn shift(&mut self, by: Vector) {
        let world = self.world + by;
        if finite(world) {
            self.world = world;
        }
    }
}

/// A fixed `world` point is held at a screen point; springs move that screen point and the
/// scale. Screen points are relative to the map's top-left.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    world: Point,
    x: Spring,
    y: Spring,
    zoom: Spring,
    glide: Vector,
    /// The zoom is on its way to the scale of a flight, which the next step does not build on.
    flying: bool,
    /// The smallest scale now: `MIN_SCALE`, or less after "Vừa khung" had to go below it.
    floor: f32,
    /// What the floor rises to once the zoom rests above it: that of the latest fit of everything.
    rest_floor: f32,
}

impl Camera {
    /// At 100%, with the world origin in the map's top-left.
    pub fn new() -> Self {
        Self {
            world: Point::ORIGIN,
            x: Spring::new(0.0, FLY_STIFFNESS),
            y: Spring::new(0.0, FLY_STIFFNESS),
            zoom: Spring::new(0.0, ZOOM_STIFFNESS),
            glide: Vector::ZERO,
            flying: false,
            floor: MIN_SCALE,
            rest_floor: MIN_SCALE,
        }
    }

    pub fn scale(&self) -> f32 {
        (self.zoom.value / LOG_UNITS).exp().clamp(self.floor, MAX_SCALE)
    }

    pub fn to_screen(self, world: Point) -> Point {
        let scale = self.scale();
        Point::new(
            self.x.value + (world.x - self.world.x) * scale,
            self.y.value + (world.y - self.world.y) * scale,
        )
    }

    pub fn to_world(self, screen: Point) -> Point {
        let scale = self.scale();
        Point::new(
            self.world.x + (screen.x - self.x.value) / scale,
            self.world.y + (screen.y - self.y.value) / scale,
        )
    }

    /// Multiplies the target scale by `factor`, or in a flight the scale seen now; what is at
    /// `at` stays there.
    pub fn zoom_at(&mut self, factor: f32, at: Point) {
        if !(factor.is_finite() && factor > 0.0) {
            return;
        }
        let from = if self.flying { self.zoom.value } else { self.zoom.target };
        self.hold(from + log(factor), at);
    }

    /// Heads for `scale`, whatever the camera is doing; what is at `at` stays there.
    pub fn zoom_to(&mut self, scale: f32, at: Point) {
        if scale.is_finite() && scale > 0.0 {
            self.hold(log(scale), at);
        }
    }

    /// Zooms to `target` (in `LOG_UNITS`) around the screen point `at`.
    fn hold(&mut self, target: f32, at: Point) {
        if !finite(at) {
            return;
        }
        self.world = self.to_world(at);
        self.x = Spring::new(at.x, FLY_STIFFNESS);
        self.y = Spring::new(at.y, FLY_STIFFNESS);
        self.glide = Vector::ZERO;
        self.flying = false;
        // Only a zoom that is already below `MIN_SCALE` may stay down there.
        let below = self.zoom.target.min(self.zoom.value) < log(MIN_SCALE) - ARRIVE_DISTANCE;
        let low = if below { self.floor } else { MIN_SCALE };
        self.aim_zoom(target.max(log(low)), ZOOM_STIFFNESS);
    }

    /// Brings `world` to `screen` at `scale`, from wherever the camera is going now.
    pub fn fly_to(&mut self, world: Point, screen: Point, scale: f32) {
        if finite(world) && finite(screen) && scale.is_finite() && scale > 0.0 {
            self.fly(world, screen, scale.max(MIN_SCALE));
        }
    }

    /// `fly_to` without the lower limit; `scale` must not be under the floor.
    fn fly(&mut self, world: Point, screen: Point, scale: f32) {
        // The new anchor keeps the speed it has on screen, so motion is never cut.
        let place = self.to_screen(world);
        let growth = self.scale() * self.zoom.velocity / LOG_UNITS;
        let velocity = Vector::new(self.x.velocity, self.y.velocity)
            + (world - self.world) * growth
            + self.glide;
        self.world = world;
        self.x = spring(place.x, velocity.x, screen.x, FLY_STIFFNESS);
        self.y = spring(place.y, velocity.y, screen.y, FLY_STIFFNESS);
        self.glide = Vector::ZERO;
        self.flying = true;
        self.aim_zoom(log(scale), FLY_STIFFNESS);
    }

    /// Flies so that `world` is centred in `view`, as large as fits and at most `max_scale`.
    pub fn fit(&mut self, world: Rectangle, view: Size, max_scale: f32) {
        if let Some((scale, middle)) = fitting(world, view, max_scale) {
            self.fly_to(world.center(), middle, scale.min(MAX_SCALE));
        }
    }

    /// Flies so that all of `world` is seen, below `MIN_SCALE` if it takes that.
    pub fn fit_all(&mut self, world: Rectangle, view: Size) {
        let Some((scale, middle)) = fitting(world, view, 1.0) else { return };
        if !finite(world.center()) {
            return;
        }
        let scale = scale.max(TINY_SCALE);
        // The floor never rises here: the scale on screen may still be under the new one.
        self.rest_floor = (scale * FIT_SLACK).clamp(TINY_SCALE, MIN_SCALE);
        self.floor = self.floor.min(self.rest_floor);
        self.fly(world.center(), middle, scale);
    }

    /// Where the camera is heading, the rest of a glide included.
    pub fn state(&self) -> CameraState {
        CameraState {
            world: self.world,
            screen: Point::new(self.x.target, self.y.target) + self.glide * GLIDE_SECS,
            scale: (self.zoom.target / LOG_UNITS).exp(),
            floor: self.floor,
        }
    }

    /// Flies back to a state taken earlier.
    pub fn restore(&mut self, state: CameraState) {
        self.rest_floor = state.floor;
        self.floor = self.floor.min(state.floor);
        self.fly(state.world, state.screen, state.scale);
    }

    /// Moves the map by `by` screen px, as a drag does.
    pub fn pan(&mut self, by: Vector) {
        if !(by.x.is_finite() && by.y.is_finite()) {
            return;
        }
        self.glide = Vector::ZERO;
        self.x = Spring::new(self.x.value + by.x, FLY_STIFFNESS);
        self.y = Spring::new(self.y.value + by.y, FLY_STIFFNESS);
    }

    /// Everything in the world has moved by `by` world px: goes along, so that nothing moves on
    /// screen, now or for the rest of a flight, zoom or glide.
    pub fn shift(&mut self, by: Vector) {
        let world = self.world + by;
        if finite(world) {
            self.world = world;
        }
    }

    /// Lets the map glide on at `velocity` px/s after a drag.
    pub fn release(&mut self, velocity: Vector) {
        if !(velocity.x.is_finite() && velocity.y.is_finite()) {
            return;
        }
        self.pan(Vector::ZERO);
        self.glide = velocity;
    }

    /// Rests where it is now.
    pub fn stop(&mut self) {
        self.pan(Vector::ZERO);
        self.zoom = Spring::new(self.zoom.value, ZOOM_STIFFNESS);
        self.flying = false;
        self.raise_floor();
    }

    /// Finishes the motion at once.
    pub fn jump(&mut self) {
        self.x.snap();
        self.y.snap();
        self.zoom.snap();
        self.flying = false;
        self.raise_floor();
        self.pan(self.glide * GLIDE_SECS);
    }

    /// Advances by `dt` seconds; true while still moving. A `dt` that is not positive and
    /// finite moves nothing.
    pub fn tick(&mut self, dt: f32) -> bool {
        if dt.is_finite() && dt > 0.0 {
            for spring in [&mut self.x, &mut self.y, &mut self.zoom] {
                spring.step(dt);
                let near = (spring.value - spring.target).abs() < ARRIVE_DISTANCE;
                if near && spring.velocity.abs() < ARRIVE_SPEED {
                    spring.snap();
                }
            }
            // A retarget that keeps speed can carry past an end of the range.
            let (low, high) = (log(self.floor), log(MAX_SCALE));
            if !(low..=high).contains(&self.zoom.value) {
                self.zoom.value = self.zoom.value.clamp(low, high);
                self.zoom.velocity = 0.0;
            }
            if self.glide != Vector::ZERO {
                let left = (-dt / GLIDE_SECS).exp();
                let by = self.glide * (GLIDE_SECS * (1.0 - left));
                let glide = self.glide * left;
                self.pan(by);
                if glide.x.hypot(glide.y) >= GLIDE_STOP {
                    self.glide = glide;
                }
            }
        }
        let resting = |s: &Spring| s.value == s.target && s.velocity == 0.0;
        self.flying &= !resting(&self.zoom);
        if resting(&self.zoom) {
            self.raise_floor();
        }
        self.glide != Vector::ZERO || ![self.x, self.y, self.zoom].iter().all(resting)
    }

    /// Raises the floor once the zoom is at rest: back to `MIN_SCALE` in the normal range,
    /// else to that of the latest fit.
    fn raise_floor(&mut self) {
        let at_least = |scale| self.zoom.value.min(self.zoom.target) >= log(scale);
        if at_least(MIN_SCALE) {
            self.floor = MIN_SCALE;
        } else if at_least(self.rest_floor) {
            self.floor = self.rest_floor;
        }
    }

    /// Heads for `target` (in `LOG_UNITS`) with a new stiffness, keeping value and speed.
    fn aim_zoom(&mut self, target: f32, stiffness: f32) {
        let target = target.clamp(log(self.floor), log(MAX_SCALE));
        self.zoom = spring(self.zoom.value, self.zoom.velocity, target, stiffness);
    }
}

/// A scale as the zoom spring holds it.
fn log(scale: f32) -> f32 {
    scale.ln() * LOG_UNITS
}

/// The scale at which `world` fits in `view`, at most `max_scale`, and the middle of the view;
/// `None` unless every side is positive and finite.
fn fitting(world: Rectangle, view: Size, max_scale: f32) -> Option<(f32, Point)> {
    let sides = [world.width, world.height, view.width, view.height, max_scale];
    if !sides.iter().all(|side| side.is_finite() && *side > 0.0) {
        return None;
    }
    let scale = (view.width / world.width).min(view.height / world.height).min(max_scale);
    Some((scale, Point::new(view.width / 2.0, view.height / 2.0)))
}

fn spring(value: f32, velocity: f32, target: f32, stiffness: f32) -> Spring {
    let mut spring = Spring::new(value, stiffness);
    spring.velocity = velocity;
    spring.set_target(target);
    spring
}

fn finite(point: Point) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    /// Ticks until rest and returns the seconds it took.
    fn settle(camera: &mut Camera, mut each: impl FnMut(&Camera)) -> f32 {
        for frame in 1..1200 {
            let moving = camera.tick(DT);
            each(camera);
            if !moving {
                return frame as f32 * DT;
            }
        }
        panic!("the camera never came to rest");
    }

    fn finite(camera: &Camera) -> bool {
        let p = camera.to_screen(Point::new(10.0, 20.0));
        camera.scale().is_finite() && p.x.is_finite() && p.y.is_finite()
    }

    #[test]
    fn zoom_keeps_the_point_under_the_pointer() {
        for at in [Point::ORIGIN, Point::new(1600.0, 900.0), Point::new(800.0, 450.0)] {
            for factor in [2.5, 0.2, 100.0, 0.001] {
                let mut camera = Camera::new();
                camera.pan(Vector::new(37.0, -91.0));
                let under = camera.to_world(at);
                camera.zoom_at(factor, at);
                settle(&mut camera, |c| {
                    let drift = c.to_screen(under).distance(at);
                    assert!(drift < 0.05, "at {at:?} x{factor}: drift {drift}");
                    assert!((MIN_SCALE..=MAX_SCALE).contains(&c.scale()));
                });
                let wanted = f32::clamp(factor, MIN_SCALE, MAX_SCALE);
                assert!((camera.scale() / wanted - 1.0).abs() < 1e-3, "{}", camera.scale());
            }
        }
    }

    #[test]
    fn zoom_stays_in_range() {
        let at = Point::new(300.0, 200.0);
        for (factor, end) in [(1.5, MAX_SCALE), (0.5, MIN_SCALE)] {
            let mut camera = Camera::new();
            for _ in 0..100 {
                camera.zoom_at(factor, at);
                camera.tick(DT);
                assert!((MIN_SCALE..=MAX_SCALE).contains(&camera.scale()));
            }
            settle(&mut camera, |_| {});
            assert!((camera.scale() - end).abs() < 1e-4, "{}", camera.scale());
        }
    }

    #[test]
    fn a_reversed_zoom_at_full_speed_stays_in_range() {
        let mut camera = Camera::new();
        camera.zoom_at(MIN_SCALE, Point::ORIGIN);
        camera.jump();
        camera.zoom_at(100.0, Point::ORIGIN);
        for _ in 0..9 {
            camera.tick(DT);
        }
        // Too fast for the softer spring to brake before the end of the range.
        camera.fly_to(Point::ORIGIN, Point::ORIGIN, MAX_SCALE);
        // The spring's own value: `scale()` clamps by itself and would hide an overshoot.
        settle(&mut camera, |c| {
            let value = c.zoom.value;
            assert!(value <= MAX_SCALE.ln() * LOG_UNITS + 0.01, "{value}");
        });
    }

    #[test]
    fn fly_to_ends_on_target() {
        let mut camera = Camera::new();
        let (world, screen) = (Point::new(4000.0, -2500.0), Point::new(640.0, 360.0));
        camera.fly_to(world, screen, 0.4);
        let secs = settle(&mut camera, |_| {});
        assert!(secs < 1.5, "{secs} s");
        assert!(camera.to_screen(world).distance(screen) < 0.5);
        assert!((camera.scale() / 0.4 - 1.0).abs() < 0.001);
    }

    #[test]
    fn a_shift_of_the_world_shows_nowhere_and_the_motion_goes_on() {
        let by = Vector::new(-310.0, 725.0);
        let starts: [&dyn Fn(&mut Camera); 3] = [
            &|c| c.fly_to(Point::new(900.0, 400.0), Point::new(500.0, 350.0), 0.4),
            &|c| c.zoom_at(2.0, Point::new(200.0, 100.0)),
            &|c| c.release(Vector::new(800.0, -300.0)),
        ];
        for (i, start) in starts.iter().enumerate() {
            let mut plain = Camera::new();
            start(&mut plain);
            for _ in 0..5 {
                plain.tick(DT);
            }
            let mut shifted = plain;
            shifted.shift(by);
            let mut frames = 0;
            loop {
                for at in [Point::ORIGIN, Point::new(900.0, 400.0)] {
                    let apart = shifted.to_screen(at + by).distance(plain.to_screen(at));
                    assert!(apart < 0.05, "motion {i}, frame {frames}: {apart}");
                }
                assert_eq!(shifted.scale(), plain.scale());
                let moving = plain.tick(DT);
                assert_eq!(shifted.tick(DT), moving);
                if !moving {
                    break;
                }
                frames += 1;
                assert!(frames < 1200);
            }
            assert!(frames > 5);
        }
        let mut camera = Camera::new();
        camera.shift(Vector::new(f32::NAN, 1.0));
        assert_eq!(camera.state(), Camera::new().state());
    }

    #[test]
    fn a_new_flight_does_not_jump() {
        let mut camera = Camera::new();
        camera.fly_to(Point::new(900.0, 900.0), Point::new(100.0, 100.0), 2.0);
        for _ in 0..10 {
            camera.tick(DT);
        }
        let watched = Point::new(50.0, 60.0);
        let (before, scale) = (camera.to_screen(watched), camera.scale());
        camera.fly_to(Point::new(-300.0, 20.0), Point::new(500.0, 400.0), 0.5);
        assert!(camera.to_screen(watched).distance(before) < 0.05);
        assert_eq!(camera.scale(), scale);
    }

    #[test]
    fn fit_centres_the_rectangle_and_respects_the_largest_scale() {
        let view = Size::new(1000.0, 600.0);
        let wide = Rectangle::new(Point::new(100.0, -50.0), Size::new(4000.0, 400.0));
        let small = Rectangle::new(Point::new(10.0, 10.0), Size::new(20.0, 20.0));
        for (rect, scale) in [(wide, 0.25), (small, 1.0)] {
            let mut camera = Camera::new();
            camera.fit(rect, view, 1.0);
            camera.jump();
            assert!((camera.scale() - scale).abs() < 1e-4, "{}", camera.scale());
            assert!(camera.to_screen(rect.center()).distance(Point::new(500.0, 300.0)) < 0.05);
            assert!(!camera.tick(DT));
        }
    }

    #[test]
    fn inertia_fades_and_stops() {
        let mut camera = Camera::new();
        camera.release(Vector::new(1000.0, 0.0));
        let mut last = 0.0;
        let mut step = f32::INFINITY;
        settle(&mut camera, |c| {
            let x = c.to_screen(Point::ORIGIN).x;
            assert!(x >= last && x - last <= step + 1e-3, "speeds up at {x}");
            step = x - last;
            last = x;
        });
        // The glide covers velocity times the 250 ms time constant.
        assert!((last - 250.0).abs() < 5.0, "{last}");
    }

    #[test]
    fn jump_lands_a_glide_where_it_would_have_ended() {
        let mut camera = Camera::new();
        camera.release(Vector::new(1000.0, -400.0));
        camera.jump();
        assert_eq!(camera.to_screen(Point::ORIGIN), Point::new(250.0, -100.0));
        assert!(!camera.tick(DT));
    }

    #[test]
    fn stop_ends_motion_at_once() {
        let mut camera = Camera::new();
        camera.fly_to(Point::new(900.0, 900.0), Point::new(100.0, 100.0), 2.0);
        camera.release(Vector::new(800.0, 800.0));
        camera.tick(DT);
        camera.stop();
        let (place, scale) = (camera.to_screen(Point::ORIGIN), camera.scale());
        assert!(!camera.tick(DT));
        assert_eq!((camera.to_screen(Point::ORIGIN), camera.scale()), (place, scale));
    }

    #[test]
    fn bad_input_is_ignored() {
        let mut camera = Camera::new();
        let rect = Rectangle::new(Point::ORIGIN, Size::new(100.0, 100.0));
        for view in [Size::ZERO, Size::new(f32::NAN, 100.0), Size::new(800.0, 0.0)] {
            camera.fit(rect, view, 1.0);
        }
        camera.fit(Rectangle::new(Point::ORIGIN, Size::ZERO), Size::new(800.0, 600.0), 1.0);
        camera.fit(rect, Size::new(800.0, 600.0), f32::NAN);
        for factor in [f32::NAN, f32::INFINITY, 0.0, -2.0] {
            camera.zoom_at(factor, Point::ORIGIN);
        }
        let nan = Point::new(f32::NAN, 0.0);
        camera.zoom_at(2.0, nan);
        camera.fly_to(nan, Point::ORIGIN, 1.0);
        camera.fly_to(Point::ORIGIN, nan, 1.0);
        camera.fly_to(Point::ORIGIN, Point::ORIGIN, f32::NAN);
        camera.pan(Vector::new(f32::NAN, 0.0));
        camera.release(Vector::new(0.0, f32::INFINITY));
        assert!(!camera.tick(DT));
        assert_eq!(camera.scale(), 1.0);
        assert_eq!(camera.to_screen(Point::new(3.0, 4.0)), Point::new(3.0, 4.0));

        camera.zoom_at(2.0, Point::ORIGIN);
        for dt in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
            assert!(camera.tick(dt), "still has somewhere to go");
            assert_eq!(camera.scale(), 1.0);
        }
        assert!(finite(&camera));
    }

    /// 200,000 px of nodes in a map 700 px high.
    fn fitted_far_out() -> (Camera, Rectangle, Size) {
        let world = Rectangle::new(Point::new(-50.0, -80_000.0), Size::new(1400.0, 200_000.0));
        let view = Size::new(1000.0, 700.0);
        let mut camera = Camera::new();
        camera.fit_all(world, view);
        camera.jump();
        (camera, world, view)
    }

    #[test]
    fn the_zoom_spring_is_the_spec_one() {
        let mut camera = Camera::new();
        camera.zoom_at(2.0, Point::ORIGIN);
        camera.tick(0.1);
        let mut spring = Spring::new(0.0, 170.0);
        spring.set_target(2.0_f32.ln() * LOG_UNITS);
        spring.step(0.1);
        assert!((camera.zoom.value - spring.value).abs() < 1e-3, "{}", camera.zoom.value);
    }

    #[test]
    fn fit_all_shows_all_of_a_very_tall_map() {
        let (camera, world, view) = fitted_far_out();
        assert!(camera.scale() < MIN_SCALE, "{}", camera.scale());
        let top = camera.to_screen(world.position());
        let bottom = camera.to_screen(Point::new(world.x + world.width, world.y + world.height));
        assert!(top.x >= -0.5 && top.y >= -0.5, "{top:?}");
        assert!(bottom.x <= view.width + 0.5 && bottom.y <= view.height + 0.5, "{bottom:?}");
        assert!((bottom.y - top.y - view.height).abs() < 1.0, "it fills the height");
    }

    #[test]
    fn fit_all_does_not_enlarge_a_small_map() {
        let small = Rectangle::new(Point::ORIGIN, Size::new(20.0, 20.0));
        let mut camera = Camera::new();
        camera.fit_all(small, Size::new(1000.0, 700.0));
        camera.jump();
        assert!((camera.scale() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn a_wheel_step_from_far_out_does_not_jump() {
        let at = Point::new(300.0, 200.0);
        for factor in [1.2, 1.0 / 1.2] {
            let (mut camera, ..) = fitted_far_out();
            let (before, under) = (camera.scale(), camera.to_world(at));
            camera.zoom_at(factor, at);
            assert!((camera.scale() / before - 1.0).abs() < 1e-4, "jumps at once");
            settle(&mut camera, |c| {
                let s = c.scale() / before;
                assert!(s >= factor.min(1.0) - 1e-3 && s <= factor.max(1.0) + 1e-3, "{s}");
                assert!(c.to_screen(under).distance(at) < 0.05);
            });
            assert!((camera.scale() / (before * factor) - 1.0).abs() < 1e-3, "{}", camera.scale());
        }
    }

    #[test]
    fn the_wheel_climbs_from_far_out_to_the_top_and_the_floor_returns() {
        let (mut camera, ..) = fitted_far_out();
        let mut scale = camera.scale();
        while scale * 2.0 < MAX_SCALE {
            camera.zoom_at(2.0, Point::ORIGIN);
            camera.jump();
            assert!((camera.scale() / (scale * 2.0) - 1.0).abs() < 1e-3);
            scale = camera.scale();
        }
        camera.zoom_at(2.0, Point::ORIGIN);
        camera.jump();
        assert!((camera.scale() - MAX_SCALE).abs() < 1e-3);
        camera.tick(DT);
        camera.zoom_at(1e-9, Point::ORIGIN);
        camera.jump();
        assert!((camera.scale() - MIN_SCALE).abs() < 1e-5, "{}", camera.scale());
    }

    #[test]
    fn far_out_the_wheel_still_has_an_end() {
        let (mut camera, ..) = fitted_far_out();
        let fitted = camera.scale();
        for _ in 0..50 {
            camera.zoom_at(0.8, Point::ORIGIN);
            camera.tick(DT);
        }
        settle(&mut camera, |_| {});
        assert!((camera.scale() / (fitted / 2.0) - 1.0).abs() < 1e-3, "{}", camera.scale());
    }

    #[test]
    fn restore_returns_to_the_same_point_and_scale() {
        let watched = Point::new(120.0, 45.0);
        let near = |mut camera: Camera| {
            camera.zoom_at(1.7, Point::new(400.0, 300.0));
            camera.jump();
            camera.pan(Vector::new(-33.0, 71.0));
            camera
        };
        for mut camera in [near(Camera::new()), fitted_far_out().0] {
            let (state, place, scale) = (camera.state(), camera.to_screen(watched), camera.scale());
            camera.fly_to(Point::new(5000.0, 5000.0), Point::new(10.0, 10.0), 2.5);
            camera.jump();
            camera.tick(DT);
            camera.restore(state);
            let start = camera.to_screen(watched);
            assert!(camera.tick(DT), "flies back, not jumps");
            assert!(camera.to_screen(watched).distance(start) < start.distance(place));
            settle(&mut camera, |_| {});
            assert!(camera.to_screen(watched).distance(place) < 0.5, "{place:?}");
            assert!((camera.scale() / scale - 1.0).abs() < 1e-3, "{}", camera.scale());
        }
    }

    #[test]
    fn a_later_smaller_fit_raises_the_floor_once_it_rests() {
        let (mut camera, ..) = fitted_far_out();
        let smaller = Rectangle::new(Point::ORIGIN, Size::new(1000.0, 14_000.0));
        camera.fit_all(smaller, Size::new(1000.0, 700.0));
        settle(&mut camera, |_| {});
        assert!((camera.scale() - 0.05).abs() < 1e-4, "{}", camera.scale());
        camera.zoom_at(1e-9, Point::ORIGIN);
        camera.jump();
        assert!((camera.scale() - 0.025).abs() < 1e-4, "{}", camera.scale());
    }

    #[test]
    fn a_state_taken_in_a_glide_is_where_it_would_stop() {
        let mut camera = Camera::new();
        camera.release(Vector::new(1000.0, -400.0));
        camera.tick(DT);
        let state = camera.state();
        let mut landed = camera;
        landed.jump();
        camera.stop();
        camera.restore(state);
        camera.jump();
        let (a, b) = (camera.to_screen(Point::ORIGIN), landed.to_screen(Point::ORIGIN));
        assert!(a.distance(b) < 0.05, "{a:?} {b:?}");
    }

    #[test]
    fn a_state_taken_in_motion_is_where_it_was_heading() {
        let mut camera = Camera::new();
        let (world, screen) = (Point::new(700.0, 300.0), Point::new(400.0, 200.0));
        camera.fly_to(world, screen, 0.5);
        camera.tick(DT);
        let state = camera.state();
        camera.stop();
        camera.restore(state);
        camera.jump();
        assert!(camera.to_screen(world).distance(screen) < 0.05);
        assert!((camera.scale() - 0.5).abs() < 1e-4);
    }

    #[test]
    fn bad_views_change_nothing_when_fitting_all() {
        let rect = Rectangle::new(Point::ORIGIN, Size::new(100.0, 100.0));
        let good = Size::new(800.0, 600.0);
        let mut camera = Camera::new();
        for view in [
            Size::ZERO,
            Size::new(800.0, 0.0),
            Size::new(-800.0, 600.0),
            Size::new(800.0, f32::NAN),
            Size::new(f32::INFINITY, 600.0),
        ] {
            camera.fit_all(rect, view);
        }
        camera.fit_all(Rectangle::new(Point::ORIGIN, Size::ZERO), good);
        camera.fit_all(Rectangle::new(Point::new(f32::NAN, 0.0), good), good);
        assert!(!camera.tick(DT));
        assert_eq!(camera.scale(), 1.0);
        assert_eq!(camera.to_screen(Point::new(3.0, 4.0)), Point::new(3.0, 4.0));
        // A view of almost nothing still leaves numbers that can be used.
        camera.fit_all(rect, Size::new(1e-30, 1e-30));
        camera.jump();
        assert!(finite(&camera) && camera.scale() > 0.0);
        assert!(camera.to_world(Point::new(1.0, 1.0)).x.is_finite());
    }
}
