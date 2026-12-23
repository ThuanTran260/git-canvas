//! Motion core: critically damped springs, the selection-bar shape and the
//! shared wave field. Pure: time is passed in, nothing is drawn or read from a clock.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use iced::{Point, Rectangle, Renderer, Size, Vector};

/// Stiffness of the one spring that carries the selection bar (critically damped, no overshoot).
pub const SELECTION_STIFFNESS: f32 = 380.0;
/// Panels, blocks, rows, banners and counters.
pub const GLIDE_STIFFNESS: f32 = 130.0;
/// Zoom-like growth.
pub const GROW_STIFFNESS: f32 = 170.0;
/// The painted square on its way to the draft badge.
pub const FLIGHT_STIFFNESS: f32 = 110.0;
/// Switches and marks.
pub const MARK_STIFFNESS: f32 = 420.0;
/// The point of light from a finished step to the next.
pub const LIGHT_STIFFNESS: f32 = 60.0;
/// Opening and closing of the drawer, the modal and menus.
pub const OPEN_STIFFNESS: f32 = 300.0;
pub const CLOSE_STIFFNESS: f32 = 500.0;
/// The furthest a block travels as it arrives or leaves, sideways and up or down, px.
#[allow(dead_code)] // for the transitions built on this
pub const ARRIVE_X: f32 = 24.0;
#[allow(dead_code)] // for the transitions built on this
pub const ARRIVE_Y: f32 = 18.0;
/// How long after the one before it each thing that arrives together with others starts.
#[allow(dead_code)] // for the transitions built on this
pub const ARRIVE_STEP_SECS: f32 = 0.028;
/// Things past this many start with the last of them.
#[allow(dead_code)] // for the transitions built on this
pub const ARRIVE_MAX: usize = 8;
/// Seconds a wave lives; it reaches the farthest corner before this.
pub const WAVE_SECS: f32 = 0.95;
/// Width of the ring in px (the Gaussian scale in `WaveField::hit`).
pub const WAVE_WIDTH: f32 = 52.0;
/// Most waves alive at once.
pub const MAX_WAVES: usize = 6;
/// Most full-window waves that may start inside any one second (WCAG 2.3.1).
pub const FULL_WAVES_PER_SEC: usize = 3;

/// A spring at or above this strength is a full-window wave.
const FULL_STRENGTH: f32 = 0.3;
/// How far a small wave travels, in px.
const SMALL_REACH: f32 = 180.0;
/// Extra px past the farthest corner so a full wave's ring clears it.
const FULL_REACH_MARGIN: f32 = 110.0;
/// The span over which at most `FULL_WAVES_PER_SEC` full waves may start.
const FULL_WINDOW: Duration = Duration::from_secs(1);
/// Longest single spring step; beyond it the spring has long since come to rest.
const MAX_STEP_SECS: f32 = 60.0;
/// A spring this close to its target (px) and this slow (px/s) counts as settled.
const SETTLE_DISTANCE: f32 = 0.01;
const SETTLE_SPEED: f32 = 0.1;
/// The same for a share of a way (`Progress`), and per second.
const SHARE_SETTLE_DISTANCE: f32 = 0.0005;
const SHARE_SETTLE_SPEED: f32 = 0.01;
/// `sqrt(stiffness) * seconds` after which a spring from rest is within
/// `SHARE_SETTLE_DISTANCE` of the end of its way.
#[allow(dead_code)] // for the transitions built on this
const ARRIVAL_PHASE: f32 = 10.0;
/// Selection-bar stretch: at most this many px at any speed, and the speed scale for it (px/s).
const BAR_MAX_STRETCH: f32 = 10.0;
const BAR_STRETCH_SPEED: f32 = 500.0;
/// Share of the stretch by which each side narrows when drawn.
const BAR_INSET_SHARE: f32 = 0.22;

/// A critically damped spring with an exact solution, so frame rate does not change the path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    stiffness: f32,
}

impl Spring {
    /// At rest on `value`. `stiffness` is k with unit mass; damping is the critical `2 * sqrt(k)`.
    pub fn new(value: f32, stiffness: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            stiffness: usable(stiffness),
        }
    }

    /// Changes how hard it pulls; value and velocity stay.
    pub fn set_stiffness(&mut self, stiffness: f32) {
        self.stiffness = usable(stiffness);
    }

    /// Aims at a new target; value and velocity stay as they are, so motion is never cut.
    /// A target that is not finite is ignored.
    pub fn set_target(&mut self, target: f32) {
        if target.is_finite() {
            self.target = target;
        }
    }

    /// Jumps to the target and stops (reduced motion).
    pub fn snap(&mut self) {
        self.value = self.target;
        self.velocity = 0.0;
    }

    /// Advances by `dt` seconds with the exact critically damped solution. A `dt` that is not
    /// positive and finite is ignored; a very long one is capped, and the spring is then at rest.
    pub fn step(&mut self, dt: f32) {
        self.advance(dt);
        if self.is_settled() {
            self.snap();
        }
    }

    /// `step` without coming to rest: the caller decides what is close enough.
    fn advance(&mut self, dt: f32) {
        if !(dt.is_finite() && dt > 0.0) {
            return;
        }
        let dt = dt.min(MAX_STEP_SECS);
        let omega = self.stiffness.sqrt();
        let offset = self.value - self.target;
        let carried = self.velocity + omega * offset;
        let decay = (-omega * dt).exp();
        self.value = self.target + (offset + carried * dt) * decay;
        self.velocity = (self.velocity - omega * carried * dt) * decay;
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < SETTLE_DISTANCE && self.velocity.abs() < SETTLE_SPEED
    }
}

fn usable(stiffness: f32) -> f32 {
    if stiffness.is_finite() {
        stiffness.max(1.0)
    } else {
        SELECTION_STIFFNESS
    }
}

/// A spring over a share of a way, `0.0..=1.0`. Lands within 0.0005 of its target when slower
/// than 0.01 per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    spring: Spring,
}

impl Progress {
    /// At rest on `at`.
    pub fn new(at: f32, stiffness: f32) -> Self {
        Self { spring: Spring::new(at.clamp(0.0, 1.0), stiffness) }
    }

    /// Heads for `target` from where it is, at the speed it has.
    pub fn aim(&mut self, target: f32) {
        self.spring.set_target(target.clamp(0.0, 1.0));
    }

    pub fn aim_with(&mut self, target: f32, stiffness: f32) {
        self.spring.set_stiffness(stiffness);
        self.aim(target);
    }

    pub fn step(&mut self, dt: f32) {
        self.spring.advance(dt);
        if self.is_settled() {
            self.snap();
        }
    }

    pub fn snap(&mut self) {
        self.spring.snap();
    }

    pub fn value(&self) -> f32 {
        self.spring.value.clamp(0.0, 1.0)
    }

    pub fn target(&self) -> f32 {
        self.spring.target
    }

    pub fn is_settled(&self) -> bool {
        (self.spring.value - self.spring.target).abs() <= SHARE_SETTLE_DISTANCE
            && self.spring.velocity.abs() < SHARE_SETTLE_SPEED
    }
}

/// Share of the way of the `index`-th thing that arrives, `secs` after the first one started.
#[allow(dead_code)] // for the transitions built on this
pub fn arrived(secs: f32, index: usize, stiffness: f32) -> f32 {
    let secs = secs - ARRIVE_STEP_SECS * index.min(ARRIVE_MAX - 1) as f32;
    if secs > 0.0 {
        let phase = usable(stiffness).sqrt() * secs;
        1.0 - (1.0 + phase) * (-phase).exp()
    } else {
        0.0
    }
}

/// Seconds after which all of `ARRIVE_MAX` things are within 0.0005 of their place.
#[allow(dead_code)] // for the transitions built on this
pub fn arrival_secs(stiffness: f32) -> f32 {
    ARRIVE_STEP_SECS * (ARRIVE_MAX - 1) as f32 + ARRIVAL_PHASE / usable(stiffness).sqrt()
}

/// Seconds a control takes to fade from one look to the next.
pub const FADE_SECS: f32 = 0.083;

/// Two looks that can be blended; `t` runs from `a` (0) to `b` (1).
pub trait Mix: Copy + PartialEq {
    fn mix(a: Self, b: Self, t: f32) -> Self;
}

impl Mix for f32 {
    fn mix(a: Self, b: Self, t: f32) -> Self {
        a + (b - a) * t
    }
}

thread_local! {
    static REDUCED_MOTION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SOFTWARE_GPU: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tells the widgets of this thread (the one that builds and drives the view) whether motion is
/// reduced. The app sets it each time it builds the view.
pub fn set_reduced_motion(reduced: bool) {
    REDUCED_MOTION.with(|flag| flag.set(reduced));
}

/// True when widgets must jump to their end state.
pub fn reduced_motion() -> bool {
    REDUCED_MOTION.with(std::cell::Cell::get)
}

/// Tells the widgets of this thread that the GPU is a software one. Set with the view, like
/// reduced motion.
pub fn set_software_gpu(software: bool) {
    SOFTWARE_GPU.with(|flag| flag.set(software));
}

/// True when widgets that redraw large areas as they move must show their end state.
pub fn software_gpu() -> bool {
    SOFTWARE_GPU.with(std::cell::Cell::get)
}

/// Whether `renderer` shows at once what would redraw large areas as it moves: it draws on the
/// CPU.
pub fn stands_still(renderer: &Renderer) -> bool {
    matches!(renderer, Renderer::Secondary(_)) && !moving_in_software()
}

#[cfg(not(test))]
fn moving_in_software() -> bool {
    false
}

#[cfg(test)]
thread_local! {
    static MOVING_IN_SOFTWARE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn moving_in_software() -> bool {
    MOVING_IN_SOFTWARE.with(std::cell::Cell::get)
}

/// Tests draw with tiny-skia: this lets the widgets of this thread act there as they do on the
/// GPU.
#[cfg(test)]
pub fn set_moving_in_software(moving: bool) {
    MOVING_IN_SOFTWARE.with(|flag| flag.set(moving));
}

/// What a widget shows while it blends towards a new look. A new target starts from what is
/// on screen, so motion reversed half way never jumps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fade<T: Mix> {
    from: T,
    to: T,
    /// Share of the way from `from` to `to`, `0.0..=1.0`.
    progress: f32,
}

impl<T: Mix> Fade<T> {
    /// At rest on `value`.
    pub fn new(value: T) -> Self {
        Self { from: value, to: value, progress: 1.0 }
    }

    pub fn value(&self) -> T {
        if self.progress >= 1.0 {
            self.to
        } else {
            let left = 1.0 - self.progress;
            T::mix(self.from, self.to, 1.0 - left * left)
        }
    }

    /// Heads for `target`, starting from what is shown now.
    pub fn aim(&mut self, target: T) {
        if target != self.to {
            self.from = self.value();
            self.to = target;
            self.progress = 0.0;
        }
    }

    pub fn snap(&mut self) {
        self.progress = 1.0;
    }

    /// Advances by `dt` seconds of a fade that lasts `secs`; a long `dt` lands on the target.
    pub fn step(&mut self, dt: f32, secs: f32) {
        if dt.is_finite() && dt > 0.0 {
            self.progress = (self.progress + dt / secs).min(1.0);
        }
    }

    pub fn is_settled(&self) -> bool {
        self.progress >= 1.0
    }
}

/// The time between the frames of one moving widget. It starts over after a rest, so the first
/// frame of a motion moves nothing and the next one moves by one frame's worth.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FrameClock {
    last: Option<Instant>,
}

impl FrameClock {
    /// Seconds since the previous moving frame.
    pub fn dt(&self, now: Instant) -> f32 {
        self.last
            .map_or(0.0, |before| now.saturating_duration_since(before).as_secs_f32())
    }

    /// Remembers this frame while still moving, and forgets it once at rest.
    pub fn mark(&mut self, now: Instant, moving: bool) {
        self.last = moving.then_some(now);
    }
}

/// The selection bar as drawn: its extent along the list and how far each side narrows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarShape {
    pub start: f32,
    pub length: f32,
    pub inset: f32,
}

/// The bar's shape at `velocity` px/s: it stretches with speed, half to each end, and is then
/// clipped to `min..max` so it never leaves the list. `inset` is how far each side narrows
/// when drawn.
pub fn bar_shape(start: f32, length: f32, velocity: f32, min: f32, max: f32) -> BarShape {
    let speed = if velocity.is_nan() { 0.0 } else { velocity.abs() };
    let stretch = BAR_MAX_STRETCH * (1.0 - (-speed / BAR_STRETCH_SPEED).exp());
    let from = (start - stretch / 2.0).max(min);
    let to = (start + length + stretch / 2.0).min(max);
    BarShape {
        start: from,
        length: (to - from).max(0.0),
        inset: BAR_INSET_SHARE * stretch,
    }
}

/// One wave as the shader and the widgets see it at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wave {
    pub origin: Point,
    /// Distance of the ring from the origin, px.
    pub front: f32,
    pub amplitude: f32,
}

/// What `waves` together do at `at`, `0.0..=1.0`.
fn hit_of(waves: impl Iterator<Item = Wave>, at: Point) -> f32 {
    if !(at.x.is_finite() && at.y.is_finite()) {
        return 0.0;
    }
    let sum: f32 = waves
        .map(|w| {
            let off = (w.origin.distance(at) - w.front) / WAVE_WIDTH;
            w.amplitude * (-off * off).exp()
        })
        .sum();
    sum.clamp(0.0, 1.0)
}

thread_local! {
    /// Where the person last acted, in window coordinates, until the app takes it.
    static ACTED_AT: std::cell::Cell<Option<Point>> = const { std::cell::Cell::new(None) };
    /// Where each `Place` was last drawn.
    static PLACES: std::cell::Cell<[Option<Rectangle>; 2]> =
        const { std::cell::Cell::new([None; 2]) };
    /// How far the scrollables around the widget being driven are scrolled.
    static SCROLLED: std::cell::Cell<Vector> = const { std::cell::Cell::new(Vector::ZERO) };
    /// The waves of the frame being drawn.
    static FRAME_WAVES: std::cell::Cell<[Option<Wave>; MAX_WAVES]> =
        const { std::cell::Cell::new([None; MAX_WAVES]) };
}

/// A widget that publishes a message says where the person acted, in window coordinates.
/// The app takes it as it handles that message.
pub fn note_action(at: Point) {
    ACTED_AT.with(|cell| cell.set(Some(at)));
}

/// The place noted since the last take.
pub fn take_action() -> Option<Point> {
    ACTED_AT.with(std::cell::Cell::take)
}

/// Runs `inside` as the content of a scrollable scrolled by `translation`.
pub fn with_scroll<T>(translation: Vector, inside: impl FnOnce() -> T) -> T {
    let outer = SCROLLED.with(std::cell::Cell::get);
    SCROLLED.with(|cell| cell.set(outer + translation));
    let result = inside();
    SCROLLED.with(|cell| cell.set(outer));
    result
}

/// Where a point of a widget's layout is in the window.
pub fn window_point(at: Point) -> Point {
    at - SCROLLED.with(std::cell::Cell::get)
}

/// A thing on screen that something else moves from or to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    DraftBadge,
    /// The cell the person last painted.
    PaintedCell,
}

/// A widget says where it draws `place`, in window coordinates.
pub fn note_place(place: Place, bounds: Rectangle) {
    PLACES.with(|cell| {
        let mut places = cell.get();
        places[place as usize] = Some(bounds);
        cell.set(places);
    });
}

/// Where `place` was last drawn.
pub fn place(place: Place) -> Option<Rectangle> {
    PLACES.with(|cell| cell.get()[place as usize])
}

/// Lets widgets read the waves of one frame as they draw; `None` ends it.
pub fn set_frame_waves(frame: Option<(&WaveField, Instant)>) {
    let mut waves = [None; MAX_WAVES];
    if let Some((field, now)) = frame {
        for (slot, wave) in waves.iter_mut().zip(field.waves(now)) {
            *slot = Some(wave);
        }
    }
    FRAME_WAVES.with(|cell| cell.set(waves));
}

/// Whether the frame being drawn has a wave in it.
pub fn frame_waves_alive() -> bool {
    FRAME_WAVES.with(|cell| cell.get()[0].is_some())
}

/// `WaveField::hit` of the frame being drawn, at a window point.
pub fn frame_hit(at: Point) -> f32 {
    FRAME_WAVES.with(|cell| hit_of(cell.get().into_iter().flatten(), at))
}

#[derive(Debug, Clone, Copy)]
struct Spawned {
    origin: Point,
    born: Instant,
    strength: f32,
    reach: f32,
}

#[derive(Debug, Clone, Default)]
pub struct WaveField {
    live: Vec<Spawned>,
    recent_full: VecDeque<Instant>,
    reduced_motion: bool,
}

impl Spawned {
    /// Age as a share of the wave's life; 0 before it was born, 1 or more once it is over.
    fn progress(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.born).as_secs_f32() / WAVE_SECS
    }

    /// The strength the wave stands for right now, ramp-in left out: a wave in its first 0.1 s
    /// is still climbing to this, so it is compared by it and not by how high it is yet.
    /// A wave that is over counts as 0.
    fn standing_amplitude(&self, now: Instant) -> f32 {
        let t = self.progress(now);
        if t >= 1.0 {
            0.0
        } else {
            self.strength * (1.0 - t).powf(0.4)
        }
    }

    fn at(&self, now: Instant) -> Option<Wave> {
        let t = self.progress(now);
        if t >= 1.0 {
            return None;
        }
        let left = 1.0 - t;
        Some(Wave {
            origin: self.origin,
            front: self.reach * (1.0 - left.powf(1.7)),
            amplitude: self.strength * (9.0 * t).min(1.0) * left.powf(0.4),
        })
    }
}

impl WaveField {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a wave of `strength` (`0.0..=1.0`) at `origin`; `false` when refused: reduced
    /// motion, input that is not a finite point, size and strength, a fourth full wave
    /// (strength 0.3 or more) inside one second, or a wave weaker than all six already alive.
    /// When six are alive the one with the lowest standing amplitude is dropped (the oldest
    /// of equals); a wave is compared by the amplitude it ramps up to, not the height it has reached.
    pub fn spawn(&mut self, now: Instant, origin: Point, strength: f32, window: Size) -> bool {
        let sane = origin.x.is_finite()
            && origin.y.is_finite()
            && strength.is_finite()
            && strength > 0.0
            && window.width.is_finite()
            && window.height.is_finite();
        if self.reduced_motion || !sane {
            return false;
        }
        let strength = strength.min(1.0);
        let full = strength >= FULL_STRENGTH;
        if full {
            self.forget_old_full(now);
            if self.recent_full.len() >= FULL_WAVES_PER_SEC {
                return false;
            }
        }
        // Decide who makes room before anything is recorded, so a refusal costs nothing.
        let replaced = if self.live.len() >= MAX_WAVES {
            let (weakest, amplitude) = self
                .live
                .iter()
                .enumerate()
                .map(|(i, w)| (i, w.standing_amplitude(now)))
                .fold((0, f32::INFINITY), |best, next| if next.1 < best.1 { next } else { best });
            if strength < amplitude {
                return false;
            }
            Some(weakest)
        } else {
            None
        };
        if full {
            self.recent_full.push_back(now);
        }
        let reach = if full {
            let (dx, dy) = (
                origin.x.max(window.width - origin.x),
                origin.y.max(window.height - origin.y),
            );
            dx.hypot(dy) + FULL_REACH_MARGIN
        } else {
            SMALL_REACH
        };
        if let Some(weakest) = replaced {
            self.live.remove(weakest);
        }
        self.live.push(Spawned { origin, born: now, strength, reach });
        true
    }

    /// The waves alive at `now`, oldest first; at most `MAX_WAVES`.
    pub fn waves(&self, now: Instant) -> impl Iterator<Item = Wave> + '_ {
        self.live.iter().filter_map(move |w| w.at(now))
    }

    /// Origin and strength of every wave started and not yet dropped, oldest first.
    #[cfg(test)]
    pub fn spawned(&self) -> Vec<(Point, f32)> {
        self.live.iter().map(|w| (w.origin, w.strength)).collect()
    }

    /// How strongly the waves touch `at` right now, `0.0..=1.0`.
    pub fn hit(&self, now: Instant, at: Point) -> f32 {
        hit_of(self.waves(now), at)
    }

    /// Drops finished waves and old rate-limit entries.
    pub fn prune(&mut self, now: Instant) {
        self.live.retain(|w| w.progress(now) < 1.0);
        self.forget_old_full(now);
    }

    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    /// Removes every wave. The one-second rate limit keeps counting, so clearing cannot be
    /// used to start more than three full waves in a second.
    pub fn clear(&mut self) {
        self.live.clear();
    }

    /// With reduced motion on, waves are cleared and none start.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            self.clear();
        }
    }

    fn forget_old_full(&mut self, now: Instant) {
        while let Some(born) = self.recent_full.front() {
            if now.saturating_duration_since(*born) >= FULL_WINDOW {
                self.recent_full.pop_front();
            } else {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_software_renderer_stands_still_unless_a_test_lets_it_move() {
        let renderer = crate::theme::test_renderer(13.0);
        assert!(stands_still(&renderer));
        set_moving_in_software(true);
        assert!(!stands_still(&renderer));
        set_moving_in_software(false);
        assert!(stands_still(&renderer));
    }

    /// Steps a spring from rest over `dist` px at `hz` and returns (path, value after `secs`).
    fn run(dist: f32, hz: f32, secs: f32) -> (Vec<f32>, f32) {
        let mut s = Spring::new(0.0, SELECTION_STIFFNESS);
        s.set_target(dist);
        let dt = 1.0 / hz;
        let n = (secs * hz).round() as usize;
        let mut path = Vec::with_capacity(n);
        for _ in 0..n {
            s.step(dt);
            path.push(s.value);
        }
        (path, s.value)
    }

    /// First time (ms, 1 ms steps) the spring is within `tol` px of the target and stays there.
    fn settle_ms(dist: f32, tol: f32) -> u32 {
        let mut s = Spring::new(0.0, SELECTION_STIFFNESS);
        s.set_target(dist);
        let mut last_outside = 0;
        for ms in 1..=3000 {
            s.step(0.001);
            if (s.value - dist).abs() > tol {
                last_outside = ms;
            }
        }
        last_outside + 1
    }

    #[test]
    fn progress_lands_exactly_and_never_overshoots() {
        let mut p = Progress::new(0.0, GLIDE_STIFFNESS);
        p.aim(1.0);
        let mut previous = 0.0;
        for _ in 0..75 {
            p.step(0.016);
            assert!(p.value() >= previous && p.value() <= 1.0, "{previous} -> {}", p.value());
            previous = p.value();
        }
        assert_eq!(p.value(), 1.0);
        assert!(p.is_settled());
    }

    #[test]
    fn progress_turned_round_keeps_place_and_speed() {
        let mut p = Progress::new(0.0, GLIDE_STIFFNESS);
        p.aim(1.0);
        for _ in 0..25 {
            p.step(0.004);
        }
        let before = p.value();
        p.aim(0.0);
        assert_eq!(p.value(), before, "aiming moves nothing");
        p.step(0.004);
        let after = p.value();
        assert!(after > before, "the speed it had carries it on: {before} -> {after}");
        let mut previous = after;
        for _ in 0..500 {
            p.step(0.004);
            assert!((p.value() - previous).abs() < 0.03, "{previous} -> {}", p.value());
            previous = p.value();
        }
        assert_eq!((p.value(), p.target()), (0.0, 0.0));
        assert!(p.is_settled());
    }

    #[test]
    fn progress_is_the_same_at_30_and_144_hz() {
        let at = |hz: f32| {
            let mut p = Progress::new(0.0, GLIDE_STIFFNESS);
            p.aim(1.0);
            let frames = (0.3 * hz).floor();
            for _ in 0..frames as usize {
                p.step(1.0 / hz);
            }
            p.step(0.3 - frames / hz);
            p.value()
        };
        assert!((at(30.0) - at(144.0)).abs() < 0.001, "{} vs {}", at(30.0), at(144.0));
    }

    #[test]
    fn progress_stays_between_its_ends_and_ignores_a_target_that_is_not_a_number() {
        let mut p = Progress::new(0.0, GLIDE_STIFFNESS);
        p.aim(1.0);
        p.step(0.1);
        p.aim_with(0.0, CLOSE_STIFFNESS);
        p.step(0.05);
        p.aim_with(1.0, GLIDE_STIFFNESS);
        // Falling fast near zero and turned round: the spring dips, the share does not.
        for _ in 0..200 {
            p.step(0.004);
            assert!((0.0..=1.0).contains(&p.value()), "{}", p.value());
        }
        p.aim(f32::NAN);
        assert_eq!(p.target(), 1.0);
        p.aim(7.0);
        assert_eq!(p.target(), 1.0);
        p.aim(0.0);
        p.snap();
        assert_eq!(p.value(), 0.0);
        assert!(p.is_settled());
    }

    #[test]
    fn a_new_stiffness_keeps_the_place_and_the_speed() {
        let mut s = Spring::new(0.0, GLIDE_STIFFNESS);
        s.set_target(100.0);
        s.step(0.08);
        let (value, velocity) = (s.value, s.velocity);
        s.set_stiffness(CLOSE_STIFFNESS);
        assert_eq!((s.value, s.velocity, s.target), (value, velocity, 100.0));
        let mut soft = s;
        soft.set_stiffness(GLIDE_STIFFNESS);
        s.step(0.05);
        soft.step(0.05);
        assert!(s.value > soft.value, "the stiffer one is further: {} vs {}", s.value, soft.value);
    }

    #[test]
    fn arrivals_follow_by_28_ms_and_the_ninth_comes_with_the_eighth() {
        let k = GLIDE_STIFFNESS;
        assert_eq!(arrived(ARRIVE_STEP_SECS, 1, k), 0.0);
        assert_eq!(arrived(0.0, 0, k), 0.0);
        for t in [0.05, 0.2, 0.4] {
            assert_eq!(arrived(t, 8, k), arrived(t, 7, k));
            assert!(arrived(t, 7, k) < arrived(t, 6, k) || t < 7.0 * ARRIVE_STEP_SECS);
            assert!((arrived(t, 0, k) - arrived(t + ARRIVE_STEP_SECS, 1, k)).abs() < 1e-6);
        }
        // The same path as a `Progress` that starts from rest.
        let mut p = Progress::new(0.0, k);
        p.aim(1.0);
        p.step(0.2);
        assert!((arrived(0.2, 0, k) - p.value()).abs() < 1e-6);
    }

    #[test]
    fn every_arrival_is_in_place_after_arrival_secs() {
        for k in [GLIDE_STIFFNESS, GROW_STIFFNESS, OPEN_STIFFNESS] {
            let secs = arrival_secs(k);
            assert!(1.0 - arrived(secs, ARRIVE_MAX - 1, k) <= 0.0005, "{k}: {secs}");
            assert!(1.0 - arrived(secs - 0.03, ARRIVE_MAX - 1, k) > 0.0005, "{k}: too long");
        }
    }

    #[test]
    fn spring_over_160px_settles_within_450ms_and_never_passes_the_target() {
        for hz in [60.0, 200.0] {
            let (path, end) = run(160.0, hz, 0.45);
            assert!((end - 160.0).abs() <= 0.5, "{hz} Hz ended at {end}");
            assert!(path.iter().all(|v| *v <= 160.0 + 1e-3), "{hz} Hz overshot");
            assert!(
                path.windows(2).all(|w| w[1] >= w[0] - 1e-3),
                "{hz} Hz went backwards"
            );
        }
        let ms = settle_ms(160.0, 0.5);
        eprintln!(
            "settle within 0.5 px: 160 px = {ms} ms, 20 px = {} ms, 600 px = {} ms",
            settle_ms(20.0, 0.5),
            settle_ms(600.0, 0.5)
        );
        assert!(ms <= 450, "settled after {ms} ms");
    }

    #[test]
    fn spring_path_does_not_depend_on_frame_rate() {
        // 60 Hz and 200 Hz frames both land on every 50 ms mark.
        for secs in [0.05, 0.1, 0.25, 0.5] {
            let (_, a) = run(160.0, 60.0, secs);
            let (_, b) = run(160.0, 200.0, secs);
            assert!((a - b).abs() < 0.1, "at {secs}s: {a} vs {b}");
        }
    }

    #[test]
    fn retargeting_in_flight_keeps_value_and_velocity() {
        let mut s = Spring::new(0.0, SELECTION_STIFFNESS);
        s.set_target(100.0);
        s.step(0.08);
        let (v0, x0) = (s.velocity, s.value);
        assert!(v0 > 100.0 && x0 > 10.0 && x0 < 100.0, "x={x0} v={v0}");
        s.set_target(-40.0);
        assert_eq!((s.value, s.velocity), (x0, v0));
        // One tiny step moves by about v * dt, so there is no jump or stop.
        s.step(0.001);
        assert!((s.value - (x0 + v0 * 0.001)).abs() < 0.2, "x={}", s.value);
        assert!(s.velocity > 0.0 && s.velocity < v0, "carried on, braking");
        for _ in 0..600 {
            s.step(1.0 / 60.0);
        }
        assert!(s.is_settled() && s.value == -40.0);
    }

    #[test]
    fn a_huge_dt_does_not_blow_up() {
        for dt in [5.0, 1.0e6, f32::MAX] {
            let mut s = Spring::new(10.0, SELECTION_STIFFNESS);
            s.set_target(300.0);
            s.velocity = 4000.0;
            s.step(dt);
            assert!(s.value.is_finite() && s.velocity.is_finite(), "dt {dt}");
            assert_eq!(s.value, 300.0, "dt {dt}");
            assert!(s.is_settled());
        }
        let mut s = Spring::new(10.0, SELECTION_STIFFNESS);
        s.set_target(20.0);
        for dt in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
            s.step(dt);
            assert_eq!((s.value, s.velocity), (10.0, 0.0), "dt {dt}");
        }
    }

    #[test]
    fn snap_jumps_to_the_target_and_stops() {
        let mut s = Spring::new(0.0, SELECTION_STIFFNESS);
        s.set_target(50.0);
        s.step(0.05);
        assert!(!s.is_settled());
        s.snap();
        assert_eq!((s.value, s.velocity), (50.0, 0.0));
        assert!(s.is_settled());
    }

    #[test]
    fn bar_never_exceeds_46px_for_a_36px_bar_and_stays_inside_its_limits() {
        let mut longest = 0.0_f32;
        for v in [0.0, 1.0, 100.0, 500.0, 2000.0, 1.0e5, 1.0e9, -1.0e9, -300.0, f32::MAX] {
            for start in [0.0, 10.0, 100.0, 164.0, 200.0] {
                let b = bar_shape(start, 36.0, v, 0.0, 200.0);
                longest = longest.max(b.length);
                assert!(b.length <= 46.0, "v {v}: {}", b.length);
                assert!(b.start >= 0.0 && b.start + b.length <= 200.0, "v {v} start {start}: {b:?}");
                assert!(b.inset >= 0.0 && b.inset <= 0.22 * 10.0 + 1e-6);
            }
        }
        eprintln!("longest 36 px bar: {longest} px");
    }

    #[test]
    fn bar_stretch_follows_speed_split_evenly_with_a_small_inset() {
        let rest = bar_shape(100.0, 36.0, 0.0, 0.0, 400.0);
        assert_eq!(rest, BarShape { start: 100.0, length: 36.0, inset: 0.0 });
        let v = 500.0;
        let stretch = 10.0 * (1.0 - (-1.0_f32).exp());
        let b = bar_shape(100.0, 36.0, v, 0.0, 400.0);
        assert!((b.length - (36.0 + stretch)).abs() < 1e-4);
        assert!((b.start - (100.0 - stretch / 2.0)).abs() < 1e-4);
        assert!((b.inset - 0.22 * stretch).abs() < 1e-4);
        // Direction does not matter.
        assert_eq!(bar_shape(100.0, 36.0, -v, 0.0, 400.0), b);
    }

    #[test]
    fn bar_is_clipped_to_the_list_edges() {
        let top = bar_shape(0.0, 36.0, 5000.0, 0.0, 400.0);
        assert_eq!(top.start, 0.0);
        let bottom = bar_shape(364.0, 36.0, 5000.0, 0.0, 400.0);
        assert!((bottom.start + bottom.length - 400.0).abs() < 1e-4);
        // An empty or inverted range never yields a negative length.
        assert!(bar_shape(10.0, 36.0, 0.0, 50.0, 20.0).length >= 0.0);
    }

    fn base() -> Instant {
        Instant::now()
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    const WINDOW: Size = Size { width: 1360.0, height: 860.0 };

    #[test]
    fn the_front_covers_every_corner_before_the_wave_ends() {
        let t0 = base();
        let corners = [
            Point::new(0.0, 0.0),
            Point::new(WINDOW.width, 0.0),
            Point::new(0.0, WINDOW.height),
            Point::new(WINDOW.width, WINDOW.height),
        ];
        for (i, origin) in corners.iter().enumerate() {
            let far = corners[3 - i];
            let mut field = WaveField::new();
            assert!(field.spawn(t0, *origin, 1.0, WINDOW));
            let mut peak = 0.0_f32;
            let mut reached_ms = None;
            for ms in 0..(WAVE_SECS * 1000.0) as u64 {
                let now = at(t0, ms);
                let w = field.waves(now).next().expect("alive");
                if reached_ms.is_none() && w.front >= far.distance(*origin) {
                    reached_ms = Some(ms);
                }
                peak = peak.max(field.hit(now, far));
            }
            let ms = reached_ms.unwrap_or_else(|| panic!("corner {i} never covered"));
            eprintln!("origin corner {i}: far corner covered at {ms} ms, peak hit there {peak:.2}");
            assert!(ms < 950);
            assert!(peak > 0.3, "corner {i}: peak {peak}");
        }
    }

    #[test]
    fn front_and_amplitude_follow_the_curves() {
        let t0 = base();
        let mut field = WaveField::new();
        let origin = Point::new(0.0, 0.0);
        assert!(field.spawn(t0, origin, 0.5, WINDOW));
        let reach = (WINDOW.width * WINDOW.width + WINDOW.height * WINDOW.height).sqrt() + 110.0;
        let w = field.waves(at(t0, 475)).next().unwrap();
        let t = 0.5_f32;
        assert!((w.front - reach * (1.0 - (1.0 - t).powf(1.7))).abs() < 0.5, "front {}", w.front);
        assert!((w.amplitude - 0.5 * (1.0 - t).powf(0.4)).abs() < 1e-3, "amp {}", w.amplitude);
        // Quick fade-in, no pop at the start.
        let early = field.waves(at(t0, 20)).next().unwrap();
        assert!(early.amplitude < 0.5 * 0.25);
        assert_eq!(field.waves(at(t0, 0)).next().unwrap().amplitude, 0.0);
        // Gone once it has run its course.
        assert_eq!(field.waves(at(t0, 951)).count(), 0);
    }

    #[test]
    fn a_small_wave_reaches_180px() {
        let t0 = base();
        let mut field = WaveField::new();
        assert!(field.spawn(t0, Point::new(600.0, 400.0), 0.15, WINDOW));
        let w = field.waves(at(t0, 949)).next().unwrap();
        assert!((w.front - 180.0).abs() < 1.0, "front {}", w.front);
    }

    #[test]
    fn a_fourth_full_wave_inside_one_second_is_refused_then_accepted() {
        let t0 = base();
        let mut field = WaveField::new();
        let o = Point::new(100.0, 100.0);
        assert!(field.spawn(at(t0, 0), o, 1.0, WINDOW));
        assert!(field.spawn(at(t0, 100), o, 0.55, WINDOW));
        assert!(field.spawn(at(t0, 200), o, 0.3, WINDOW));
        assert!(!field.spawn(at(t0, 300), o, 1.0, WINDOW), "fourth refused");
        assert!(!field.spawn(at(t0, 999), o, 0.35, WINDOW), "still inside the second");
        assert_eq!(field.waves(at(t0, 300)).count(), 3, "a refusal adds nothing");
        // Quiet waves are not limited by it.
        assert!(field.spawn(at(t0, 400), o, 0.15, WINDOW));
        // One second after the first full wave there is room again.
        assert!(field.spawn(at(t0, 1010), o, 1.0, WINDOW));
        assert!(!field.spawn(at(t0, 1020), o, 1.0, WINDOW), "second and third are still inside");
    }

    #[test]
    fn fifty_small_spawns_leave_at_most_six_waves() {
        let t0 = base();
        let mut field = WaveField::new();
        for i in 0..50 {
            assert!(field.spawn(at(t0, i * 10), Point::new(i as f32 * 20.0, 300.0), 0.15, WINDOW));
            assert!(field.waves(at(t0, i * 10)).count() <= MAX_WAVES);
        }
        assert_eq!(field.waves(at(t0, 500)).count(), MAX_WAVES);
        // The newest survive.
        assert!(field.waves(at(t0, 500)).any(|w| w.origin.x == 49.0 * 20.0));
    }

    #[test]
    fn hit_is_zero_without_waves_and_never_above_one() {
        let t0 = base();
        let mut field = WaveField::new();
        assert_eq!(field.hit(t0, Point::new(10.0, 10.0)), 0.0);
        for i in 0..8 {
            field.spawn(at(t0, i * 5), Point::new(300.0, 300.0), 1.0, WINDOW);
        }
        let mut max = 0.0_f32;
        for ms in (0..960).step_by(10) {
            for x in (0..1360).step_by(40) {
                let h = field.hit(at(t0, ms), Point::new(x as f32, 300.0));
                assert!((0.0..=1.0).contains(&h), "hit {h}");
                max = max.max(h);
            }
        }
        assert!(max > 0.3, "waves can be felt");
        assert_eq!(field.hit(at(t0, 2000), Point::new(300.0, 300.0)), 0.0);
    }

    #[test]
    fn the_frame_waves_hit_as_the_field_does_and_end_with_the_frame() {
        let t0 = base();
        let mut field = WaveField::new();
        assert!(field.spawn(t0, Point::new(300.0, 300.0), 1.0, WINDOW));
        let (now, at_point) = (at(t0, 300), Point::new(300.0, 600.0));
        assert!(!frame_waves_alive());
        set_frame_waves(Some((&field, now)));
        assert!(frame_waves_alive());
        assert_eq!(frame_hit(at_point), field.hit(now, at_point));
        // A frame drawn after the wave is over has none.
        set_frame_waves(Some((&field, at(t0, 2000))));
        assert!(!frame_waves_alive());
        assert_eq!(frame_hit(at_point), 0.0);
        set_frame_waves(None);
    }

    #[test]
    fn a_noted_action_is_taken_once_and_scrolling_is_taken_off() {
        note_action(Point::new(1.0, 2.0));
        note_action(Point::new(3.0, 4.0));
        assert_eq!(take_action(), Some(Point::new(3.0, 4.0)));
        assert_eq!(take_action(), None);
        let seen = with_scroll(Vector::new(0.0, 100.0), || {
            with_scroll(Vector::new(5.0, 0.0), || window_point(Point::new(50.0, 300.0)))
        });
        assert_eq!(seen, Point::new(45.0, 200.0));
        assert_eq!(window_point(Point::new(1.0, 1.0)), Point::new(1.0, 1.0));
    }

    #[test]
    fn each_place_keeps_where_it_was_last_drawn() {
        let badge = Rectangle::new(Point::new(10.0, 20.0), Size::new(90.0, 18.0));
        let cell = Rectangle::new(Point::new(300.0, 40.0), Size::new(12.0, 12.0));
        note_place(Place::DraftBadge, cell);
        note_place(Place::DraftBadge, badge);
        note_place(Place::PaintedCell, cell);
        assert_eq!(place(Place::DraftBadge), Some(badge));
        assert_eq!(place(Place::PaintedCell), Some(cell), "reading takes nothing");
        assert_eq!(place(Place::DraftBadge), Some(badge));
    }

    #[test]
    fn prune_and_clear_empty_the_field() {
        let t0 = base();
        let mut field = WaveField::new();
        assert!(field.is_empty());
        field.spawn(t0, Point::new(1.0, 1.0), 0.35, WINDOW);
        assert!(!field.is_empty());
        field.prune(at(t0, 500));
        assert!(!field.is_empty());
        field.prune(at(t0, 960));
        assert!(field.is_empty());
        field.spawn(at(t0, 1000), Point::new(1.0, 1.0), 0.35, WINDOW);
        field.clear();
        assert!(field.is_empty());
    }

    #[test]
    fn reduced_motion_clears_and_refuses() {
        let t0 = base();
        let mut field = WaveField::new();
        assert!(field.spawn(t0, Point::new(5.0, 5.0), 1.0, WINDOW));
        field.set_reduced_motion(true);
        assert!(field.is_empty());
        assert!(!field.spawn(at(t0, 10), Point::new(5.0, 5.0), 1.0, WINDOW));
        assert!(!field.spawn(at(t0, 20), Point::new(5.0, 5.0), 0.15, WINDOW));
        assert!(field.is_empty());
        assert_eq!(field.hit(at(t0, 30), Point::new(5.0, 5.0)), 0.0);
        field.set_reduced_motion(false);
        assert!(field.spawn(at(t0, 40), Point::new(5.0, 5.0), 0.15, WINDOW));
    }

    #[test]
    fn a_non_finite_target_is_ignored() {
        let mut s = Spring::new(10.0, SELECTION_STIFFNESS);
        s.set_target(50.0);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            s.set_target(bad);
            assert_eq!(s.target, 50.0, "target {bad} must be ignored");
        }
        s.step(1.0 / 60.0);
        assert!(s.value.is_finite() && s.velocity.is_finite());
        // A spring that never had a finite target keeps resting where it is.
        let mut rest = Spring::new(3.0, SELECTION_STIFFNESS);
        rest.set_target(f32::NAN);
        rest.step(0.5);
        assert_eq!((rest.value, rest.velocity, rest.target), (3.0, 0.0, 3.0));
    }

    #[test]
    fn hit_is_zero_for_a_point_that_is_not_finite() {
        let t0 = base();
        let mut field = WaveField::new();
        assert!(field.spawn(t0, Point::new(300.0, 300.0), 1.0, WINDOW));
        let now = at(t0, 300);
        assert!(field.hit(now, Point::new(300.0, 500.0)).is_finite());
        for bad in [
            Point::new(f32::NAN, 10.0),
            Point::new(10.0, f32::NAN),
            Point::new(f32::INFINITY, 10.0),
            Point::new(10.0, f32::NEG_INFINITY),
        ] {
            assert_eq!(field.hit(now, bad), 0.0, "{bad:?}");
        }
    }

    /// Six quiet waves; the second one is by far the weakest. Returns the field and the x of
    /// each origin, oldest first.
    fn six_waves_with_one_weak(t0: Instant) -> (WaveField, [f32; 6]) {
        let mut field = WaveField::new();
        let strengths = [0.25, 0.04, 0.2, 0.22, 0.24, 0.21];
        let xs = [100.0, 200.0, 300.0, 400.0, 500.0, 600.0];
        for (i, (strength, x)) in strengths.iter().zip(xs).enumerate() {
            assert!(field.spawn(at(t0, i as u64 * 20), Point::new(x, 300.0), *strength, WINDOW));
        }
        (field, xs)
    }

    fn origins(field: &WaveField, now: Instant) -> Vec<f32> {
        field.waves(now).map(|w| w.origin.x).collect()
    }

    #[test]
    fn a_seventh_wave_replaces_the_weakest_not_the_oldest() {
        let t0 = base();
        let (mut field, xs) = six_waves_with_one_weak(t0);
        let now = at(t0, 300);
        assert_eq!(field.waves(now).count(), MAX_WAVES);
        assert!(field.spawn(now, Point::new(900.0, 300.0), 0.2, WINDOW));
        let alive = origins(&field, now);
        assert_eq!(alive.len(), MAX_WAVES);
        assert!(alive.contains(&xs[0]), "the oldest, still strong, survives: {alive:?}");
        assert!(!alive.contains(&xs[1]), "the weakest is replaced: {alive:?}");
        assert_eq!(alive.last(), Some(&900.0), "the newest comes last");
    }

    #[test]
    fn a_new_wave_that_is_itself_the_weakest_is_refused() {
        let t0 = base();
        let (mut field, _) = six_waves_with_one_weak(t0);
        let now = at(t0, 300);
        let before = origins(&field, now);
        assert!(!field.spawn(now, Point::new(900.0, 300.0), 0.01, WINDOW));
        assert_eq!(origins(&field, now), before, "a refusal changes nothing");
        // Equal to the weakest is not weaker: it takes the place of the older one.
        assert!(field.spawn(now, Point::new(950.0, 300.0), 0.2, WINDOW));
    }

    #[test]
    fn a_wave_still_ramping_in_is_not_evicted_as_the_weakest() {
        let t0 = base();
        let mut field = WaveField::new();
        // Five older quiet waves, then a strong newborn.
        for i in 0..5u64 {
            assert!(field.spawn(at(t0, i * 5), Point::new(100.0 + i as f32 * 100.0, 300.0), 0.1, WINDOW));
        }
        assert!(field.spawn(at(t0, 100), Point::new(800.0, 300.0), 0.28, WINDOW));
        // 10 ms later the newborn is at a tenth of its height, far below the old waves.
        let now = at(t0, 110);
        let newborn = field.waves(now).last().expect("newborn").amplitude;
        assert!(newborn < 0.05, "still ramping: {newborn}");
        assert!(field.spawn(now, Point::new(900.0, 300.0), 0.2, WINDOW));
        let alive = origins(&field, now);
        assert_eq!(alive.len(), MAX_WAVES);
        assert!(alive.contains(&800.0), "the strong newborn survives: {alive:?}");
        assert!(alive.contains(&900.0), "the newcomer is in: {alive:?}");
    }

    #[test]
    fn a_finished_wave_still_in_the_list_is_replaced_first() {
        let t0 = base();
        let mut field = WaveField::new();
        for i in 0..MAX_WAVES as u64 {
            assert!(field.spawn(at(t0, i * 10), Point::new(i as f32 * 50.0, 300.0), 0.25, WINDOW));
        }
        // Everything alive so far is over by now, but nobody pruned it.
        let later = at(t0, 5000);
        assert_eq!(field.waves(later).count(), 0);
        assert!(field.spawn(later, Point::new(700.0, 300.0), 0.05, WINDOW));
        assert_eq!(origins(&field, later), vec![700.0]);
    }

    #[test]
    fn nonsense_input_is_refused_instead_of_poisoning_the_field() {
        let t0 = base();
        let mut field = WaveField::new();
        assert!(!field.spawn(t0, Point::new(f32::NAN, 0.0), 1.0, WINDOW));
        assert!(!field.spawn(t0, Point::new(0.0, 0.0), f32::NAN, WINDOW));
        assert!(!field.spawn(t0, Point::new(0.0, 0.0), 0.0, WINDOW));
        assert!(!field.spawn(t0, Point::new(0.0, 0.0), 1.0, Size::new(f32::NAN, 100.0)));
        assert!(field.is_empty());
    }
}
