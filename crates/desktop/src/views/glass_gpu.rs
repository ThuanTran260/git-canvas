//! The moving liquid glass surface on the GPU: the wallpaper, panels, light and waves are one
//! full-window fragment shader (`glass.wgsl`) drawn under the widgets.
//!
//! Everything here that is not wgpu is plain data and time passed in, so it is tested without
//! a window: the uniform layout, the drift clock, the pointer light and the decision when to
//! ask for the next frame. The widget (`shell.rs`) owns a [`SurfaceState`] in its tree and
//! steps it on every `RedrawRequested`, so drift, pointer light and waves cost no message and
//! no view rebuild. On the tiny-skia renderer none of this runs: the shell keeps the static
//! image of `glass_scene.rs`.

use std::sync::OnceLock;
use std::time::{Duration, Instant};
use std::{fs::OpenOptions, io::Write as _, path::Path, path::PathBuf};

use iced::widget::shader::Viewport;
use iced::{Point, Rectangle, Renderer, Size};
use iced_wgpu::primitive::{Pipeline, Primitive, Renderer as _};
use iced_wgpu::wgpu;

use crate::motion::{Spring, Wave, WaveField, MAX_WAVES, WAVE_WIDTH};
use crate::theme::radii;
use crate::views::glass_scene::{
    GLASS_TINT, GLASS_TINT_AMOUNT, LENS_SHIFT, LENS_W, LIGHT, MAX_BODY_LUMINANCE, RIBBONS, SATURATION, SHADOW_ALPHA, SHADOW_BLUR, SHADOW_DROP, SKY_BOTTOM, SKY_TOP,
};
use crate::widgets::veil::{Veil, MAX_VEILS};

/// Panels the shader draws; the shell has at most four.
pub const MAX_PANELS: usize = 8;
/// Float index of each block of `Uniforms`; must follow the struct in `glass.wgsl` (tested
/// against it). The blocks are `vec4`s; the two of opacities hold four of them in each.
const A: usize = 0;
const B: usize = 4;
const POINTER: usize = 8;
const PANELS: usize = 12;
const WAVES: usize = PANELS + 4 * MAX_PANELS;
const OPACITY: usize = WAVES + 4 * MAX_WAVES;
const VEILS: usize = OPACITY + 4 * MAX_PANELS.div_ceil(4);
const VEIL_ALPHA: usize = VEILS + 4 * MAX_VEILS;
const FLOATS: usize = VEIL_ALPHA + 4 * MAX_VEILS.div_ceil(4);
pub const UNIFORM_BYTES: usize = FLOATS * 4;

/// Drift runs at this interval when nothing else moves: the ribbons creep a few px a second,
/// so 30 Hz shows well under a pixel per step. Waves, springs and pointer light ask for every
/// frame instead.
pub const DRIFT_FRAME: Duration = Duration::from_millis(33);
/// A gap longer than this between two drift steps (a hidden or unfocused window) counts as
/// this long, so drift goes on from where it was instead of jumping.
const MAX_DRIFT_STEP: f32 = 0.25;
/// Radius of the pointer light, logical px.
const POINTER_RADIUS: f32 = 150.0;
/// The light's spring is softer than the selection bar's: it trails the pointer a little.
const POINTER_STIFFNESS: f32 = 170.0;
const POINTER_FADE_STIFFNESS: f32 = 90.0;
/// A wave is water: a crest with a shallow trough just before it and a deep one behind, a faint ring in
/// its wake and a thin specular line on the crest. Distances are in `WAVE_WIDTH`s from the
/// front, positive ahead of it (`x` below). The shader and the CPU copy in the tests read the
/// same numbers.
///
/// How far the wave bends what is seen through it, px at the steepest point.
const WAVE_BEND: f32 = 32.0;
/// Bend profile `-x * exp(-sharp * x^2)`: it is gone one width from the front.
const WAVE_BEND_SHARP: f32 = 7.0;
/// The amplitude is shaped by `amplitude ^ response`, so a weak wave still shows.
const WAVE_RESPONSE: f32 = 0.85;
/// Crest `exp(-sharp * x^2)`: it falls off quickly ahead of the front and slowly behind it.
const WAVE_CREST_AHEAD_SHARP: f32 = 6.0;
const WAVE_CREST_BEHIND_SHARP: f32 = 2.2;
/// Troughs. Ahead of the crest a shallow bump `(1 - ((x - at) / half)^2)^2`, which starts and
/// ends smoothly and ends inside the band, so it draws no outline round the ring; behind it a
/// broad, deeper one `exp(-sharp * (x - at)^2)`. Where troughs cross they stop at a depth of 1.
const WAVE_AHEAD_AT: f32 = 0.5;
const WAVE_AHEAD_HALF: f32 = 0.49;
/// The trough ahead as a share of the one behind.
const WAVE_AHEAD_DARK: f32 = 0.35;
const WAVE_BEHIND_AT: f32 = -0.6;
const WAVE_BEHIND_SHARP: f32 = 2.3;
/// The faint second ring in the wake.
const WAVE_RING_AT: f32 = 2.0;
const WAVE_RING_SHARP: f32 = 5.0;
const WAVE_RING_LIFT: f32 = 0.22;
/// Specular line `exp(-sharp * x^2)`.
const WAVE_LINE_SHARP: f32 = 30.0;
/// Panel bodies: darkness in the troughs (`exp(-dark * depth)` per channel, so the water goes
/// deep blue and not black) and the crest's colour. The
/// tint is mostly blue and green, which carry little of the luminance, and the shader's cap on
/// the body's luminance comes after both, so no wave can take text below its floor.
const WAVE_BODY_DARK: [f32; 3] = [1.1, 0.8, 0.25];
const WAVE_BODY_TINT: [f32; 3] = [0.04, 0.22, 0.55];
/// The share of the body's luminance cap a full trough takes away, so that text keeps its floor
/// over deep blue water.
const WAVE_TROUGH_CAP: f32 = 0.2;
/// Gaps between panels have no text: they are lit more freely, with the specular line.
const WAVE_GAP_DARK: [f32; 3] = [0.8, 0.55, 0.12];
const WAVE_GAP_TINT: [f32; 3] = [0.05, 0.32, 0.50];
const WAVE_GAP_LINE: f32 = 0.30;
/// On the rims (no text either): the crest's light and the specular line.
const WAVE_RIM_LIGHT: f32 = 0.45;
const WAVE_RIM_LINE: f32 = 0.50;
/// The frosted body: `2 * FROST_REACH + 1` taps down a column, `FROST_STEP` standard deviations
/// apart, across a Gaussian of `FROST_SIGMA` px (the static glass's three box blurs), with the
/// ribbon edges `FROST_SOFT` times as wide. Fitted until the two images are within 3 of 255.
const FROST_SIGMA: f32 = 31.0;
const FROST_STEP: f32 = 0.7;
const FROST_REACH: i32 = 4;
const FROST_SOFT: f32 = 1.45;
/// The wallpaper seen through the rim: a 4x4 grid at `±LENS_INNER` and `±LENS_OUTER` standard
/// deviations of a Gaussian of `LENS_SIGMA` px (x, y), fitted the same way.
const LENS_SIGMA: [f32; 2] = [8.0, 5.7];
const LENS_INNER: f32 = 0.5;
const LENS_OUTER: f32 = 1.55;
const LENS_SOFT: f32 = 1.1;
/// Colour of the specular line in the gaps.
pub(crate) const WAVE_LINE_TINT: [f32; 3] = [0.55, 0.85, 1.0];
/// The wallpaper's drift: how far a ribbon's edge breathes (a share of the window height),
/// how fast, how much each ribbon's phase differs, how fast the wave along an edge crawls and
/// how that differs per ribbon; and how soft and how long a ribbon's edge is.
const DRIFT_BREATHE: f32 = 0.012;
const DRIFT_BREATHE_RATE: f32 = 0.11;
const RIBBON_PHASE_STEP: f32 = 1.7;
const DRIFT_CRAWL: f32 = 0.05;
const DRIFT_CRAWL_STEP: f32 = 0.02;
const RIBBON_EDGE_SOFT: f32 = 0.05;
const RIBBON_DECAY: f32 = 2.2;
/// The pointer's light on bodies and rims.
const POINTER_BODY_TINT: [f32; 3] = [0.50, 0.60, 0.90];
const POINTER_BODY_LIFT: f32 = 0.05;
const POINTER_RIM_LIGHT: f32 = 0.30;

/// What the shader draws at one moment, in logical px.
#[derive(Debug, Clone, Default)]
pub struct SurfaceFrame {
    /// Seconds of drift the wallpaper is at.
    pub drift: f32,
    pub pointer: Point,
    /// `0.0..=1.0`: how much the pointer light shows.
    pub pointer_strength: f32,
    pub waves: Vec<Wave>,
}

/// The shader's uniform block. Built in logical px, scaled when it is uploaded (the scale and
/// size are known only to the renderer).
#[derive(Debug, Clone, Copy)]
pub struct Uniforms {
    floats: [f32; FLOATS],
}

impl Uniforms {
    /// `panels` beyond `MAX_PANELS` are not drawn on the GPU.
    pub fn new(frame: &SurfaceFrame, panels: &[Rectangle]) -> Self {
        let mut floats = [0.0; FLOATS];
        floats[A + 3] = frame.drift;
        floats[B] = panels.len().min(MAX_PANELS) as f32;
        floats[B + 2] = frame.pointer_strength.clamp(0.0, 1.0);
        floats[B + 3] = 1.0;
        floats[POINTER] = frame.pointer.x;
        floats[POINTER + 1] = frame.pointer.y;
        for (slot, panel) in panels.iter().take(MAX_PANELS).enumerate() {
            let at = PANELS + 4 * slot;
            floats[at..at + 4].copy_from_slice(&[panel.x, panel.y, panel.width, panel.height]);
        }
        for (slot, wave) in frame.waves.iter().take(MAX_WAVES).enumerate() {
            let at = WAVES + 4 * slot;
            floats[at..at + 4]
                .copy_from_slice(&[wave.origin.x, wave.origin.y, wave.front, wave.amplitude]);
        }
        floats[OPACITY..VEILS].fill(1.0);
        Self { floats }
    }

    /// The same surface let through by `opacity`, to lay over what is already drawn.
    pub fn faded(mut self, opacity: f32) -> Self {
        self.floats[B + 3] = opacity.clamp(0.0, 1.0);
        self
    }

    /// How much each panel shows, in their order: its glass, rim and shadow together. A panel
    /// without an entry shows in full. Where panels cross, later ones lie on top: one that
    /// grows over others that fade comes last.
    pub fn with_panel_opacity(mut self, opacity: &[f32]) -> Self {
        for (slot, opacity) in opacity.iter().take(MAX_PANELS).enumerate() {
            self.floats[OPACITY + slot] = opacity.clamp(0.0, 1.0);
        }
        self
    }

    /// The same surface, drawn at `veils` only; those beyond `MAX_VEILS` are left out.
    fn with_veils(mut self, veils: &[Veil]) -> Self {
        self.floats[POINTER + 3] = veils.len().min(MAX_VEILS) as f32;
        for (slot, Veil { bounds, alpha }) in veils.iter().take(MAX_VEILS).enumerate() {
            let at = VEILS + 4 * slot;
            self.floats[at..at + 4]
                .copy_from_slice(&[bounds.x, bounds.y, bounds.width, bounds.height]);
            self.floats[VEIL_ALPHA + slot] = alpha.clamp(0.0, 1.0);
        }
        self
    }

    fn veil_count(&self) -> usize {
        self.floats[POINTER + 3] as usize
    }

    /// The bytes of the block for a target of `physical` px at display `scale`.
    pub fn to_bytes(&self, scale: f32, physical: Size, srgb: bool) -> [u8; UNIFORM_BYTES] {
        let mut floats = self.floats;
        floats[A..A + 3].copy_from_slice(&[physical.width, physical.height, scale]);
        floats[B + 1] = if srgb { 1.0 } else { 0.0 };
        floats[POINTER] *= scale;
        floats[POINTER + 1] *= scale;
        floats[POINTER + 2] = POINTER_RADIUS * scale;
        let count = floats[B] as usize;
        for slot in 0..count {
            let at = PANELS + 4 * slot;
            floats[at..at + 4].iter_mut().for_each(|v| *v *= scale);
        }
        for slot in 0..MAX_WAVES {
            // x, y and the front are lengths; the amplitude is not.
            let at = WAVES + 4 * slot;
            floats[at..at + 3].iter_mut().for_each(|v| *v *= scale);
        }
        for slot in 0..self.veil_count() {
            let at = VEILS + 4 * slot;
            let [x, y, w, h] = [0, 1, 2, 3].map(|i| floats[at + i] * scale);
            let [left, top] = [snapped(x), snapped(y)];
            let size = [snapped(x + w) - left, snapped(y + h) - top];
            floats[at..at + 4].copy_from_slice(&[left, top, size[0], size[1]]);
        }
        let mut bytes = [0_u8; UNIFORM_BYTES];
        for (chunk, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(floats) {
            *chunk = value.to_le_bytes();
        }
        bytes
    }
}

/// The whole pixel that iced's quad shader puts an edge on (`quad/solid.wgsl` of iced_wgpu
/// 0.14, its nudge included): a veil takes the pixels of what it covers.
fn snapped(edge: f32) -> f32 {
    (edge + 0.001).round()
}

/// Scales the bend profile `-x * exp(-sharp * x^2)` so that its steepest point is `WAVE_BEND`.
fn wave_bend_norm() -> f32 {
    let peak_at = (1.0 / (2.0 * WAVE_BEND_SHARP)).sqrt();
    1.0 / (peak_at * (-WAVE_BEND_SHARP * peak_at * peak_at).exp())
}

/// Numbers the shader shares with the CPU image and with the widgets.
fn prelude() -> String {
    let v3 = |c: [f32; 3]| format!("vec3<f32>({:?}, {:?}, {:?})", c[0], c[1], c[2]);
    format!(
        "const SKY_TOP = {};\nconst SKY_BOTTOM = {};\nconst GLASS_TINT = {};\n\
         const GLASS_TINT_AMOUNT = {:?};\nconst SATURATION = {:?};\n\
         const MAX_BODY_LUMINANCE = {:?};\nconst LENS_W = {:?};\nconst LENS_SHIFT = {:?};\n\
         const FROST_SIGMA = {:?};\nconst FROST_STEP = {:?};\nconst FROST_REACH = {};\n\
         const FROST_SOFT = {:?};\nconst LENS_SIGMA = vec2<f32>({:?}, {:?});\n\
         const LENS_INNER = {:?};\nconst LENS_OUTER = {:?};\nconst LENS_SOFT = {:?};\nconst SHADOW_BLUR = {:?};\nconst SHADOW_ALPHA = {:?};\n\
         const SHADOW_DROP = {:?};\nconst LIGHT = vec2<f32>({:?}, {:?});\n\
         const PANEL_RADIUS = {:?};\nconst WAVE_WIDTH = {:?};\nconst WAVE_BEND = {:?};\n\
         const WAVE_BEND_SHARP = {:?};\nconst WAVE_BEND_NORM = {:?};\n\
         const WAVE_RESPONSE = {:?};\nconst WAVE_CREST_AHEAD_SHARP = {:?};\nconst WAVE_CREST_BEHIND_SHARP = {:?};\n\
         const WAVE_AHEAD_AT = {:?};\nconst WAVE_AHEAD_HALF = {:?};\nconst WAVE_AHEAD_DARK = {:?};\n\
         const WAVE_BEHIND_AT = {:?};\nconst WAVE_BEHIND_SHARP = {:?};\n\
         const WAVE_RING_AT = {:?};\nconst WAVE_RING_SHARP = {:?};\nconst WAVE_RING_LIFT = {:?};\n\
         const WAVE_LINE_SHARP = {:?};\nconst WAVE_BODY_DARK = {};\nconst WAVE_BODY_TINT = {};\nconst WAVE_TROUGH_CAP = {:?};\n\
         const WAVE_GAP_DARK = {};\nconst WAVE_GAP_TINT = {};\nconst WAVE_GAP_LINE = {:?};\n\
         const WAVE_RIM_LIGHT = {:?};\nconst WAVE_RIM_LINE = {:?};\n\
         const WAVE_LINE_TINT = {};\nconst DRIFT_BREATHE = {:?};\nconst DRIFT_BREATHE_RATE = {:?};\n\
         const RIBBON_PHASE_STEP = {:?};\nconst DRIFT_CRAWL = {:?};\nconst DRIFT_CRAWL_STEP = {:?};\n\
         const RIBBON_EDGE_SOFT = {:?};\nconst RIBBON_DECAY = {:?};\nconst POINTER_BODY_TINT = {};\n\
         const POINTER_BODY_LIFT = {:?};\nconst POINTER_RIM_LIGHT = {:?};\n",
        v3(SKY_TOP),
        v3(SKY_BOTTOM),
        v3(GLASS_TINT),
        GLASS_TINT_AMOUNT,
        SATURATION,
        MAX_BODY_LUMINANCE,
        LENS_W,
        LENS_SHIFT,
        FROST_SIGMA,
        FROST_STEP,
        FROST_REACH,
        FROST_SOFT,
        LENS_SIGMA[0],
        LENS_SIGMA[1],
        LENS_INNER,
        LENS_OUTER,
        LENS_SOFT,
        SHADOW_BLUR,
        SHADOW_ALPHA,
        SHADOW_DROP,
        LIGHT[0],
        LIGHT[1],
        radii::PANEL,
        WAVE_WIDTH,
        WAVE_BEND,
        WAVE_BEND_SHARP,
        wave_bend_norm(),
        WAVE_RESPONSE,
        WAVE_CREST_AHEAD_SHARP,
        WAVE_CREST_BEHIND_SHARP,
        WAVE_AHEAD_AT,
        WAVE_AHEAD_HALF,
        WAVE_AHEAD_DARK,
        WAVE_BEHIND_AT,
        WAVE_BEHIND_SHARP,
        WAVE_RING_AT,
        WAVE_RING_SHARP,
        WAVE_RING_LIFT,
        WAVE_LINE_SHARP,
        v3(WAVE_BODY_DARK),
        v3(WAVE_BODY_TINT),
        WAVE_TROUGH_CAP,
        v3(WAVE_GAP_DARK),
        v3(WAVE_GAP_TINT),
        WAVE_GAP_LINE,
        WAVE_RIM_LIGHT,
        WAVE_RIM_LINE,
        v3(WAVE_LINE_TINT),
        DRIFT_BREATHE,
        DRIFT_BREATHE_RATE,
        RIBBON_PHASE_STEP,
        DRIFT_CRAWL,
        DRIFT_CRAWL_STEP,
        RIBBON_EDGE_SOFT,
        RIBBON_DECAY,
        v3(POINTER_BODY_TINT),
        POINTER_BODY_LIFT,
        POINTER_RIM_LIGHT,
    )
}

/// The ribbons of `glass_scene::RIBBONS` as the calls `wall` makes.
fn ribbon_calls() -> String {
    RIBBONS
        .iter()
        .enumerate()
        .map(|(k, r)| {
            format!(
                "    c = ribbon(c, vec3<f32>({:?}, {:?}, {:?}), {:?}, {:?}, {:?}, {:?}, {:?}, {:?}, {:?}, x, v, soft, t, {:?});\n",
                r.color[0], r.color[1], r.color[2], r.strength, r.start, r.slope, r.wave,
                r.frequency, r.phase, r.fade, k as f32,
            )
        })
        .collect()
}

/// The complete WGSL: the shared numbers, then the shader with the ribbons filled in.
pub fn shader_source() -> String {
    let body = include_str!("glass.wgsl").replace("//@ribbons@", ribbon_calls().trim_end());
    prelude() + &body
}

/// The panels a block of bytes holds, in physical px.
#[cfg(test)]
pub fn panels_in(bytes: &[u8; UNIFORM_BYTES]) -> Vec<Rectangle> {
    let float = |i: usize| f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
    (0..float(B) as usize)
        .map(|slot| {
            let at = PANELS + 4 * slot;
            Rectangle::new(Point::new(float(at), float(at + 1)), Size::new(float(at + 2), float(at + 3)))
        })
        .collect()
}

// ---- drift, pointer light and the next frame -------------------------------------------

/// Seconds of drift. It only moves while drift runs, and a long pause counts as a short one,
/// so the wallpaper goes on from where it was.
#[derive(Debug, Clone, Copy, Default)]
pub struct DriftClock {
    /// Kept in f64: at 200 Hz a 5 ms step is lost in an f32 after about 36 hours.
    phase: f64,
    last: Option<Instant>,
}

impl DriftClock {
    /// The phase at `now`; it moves only when `running`.
    pub fn advance(&mut self, now: Instant, running: bool) -> f32 {
        if running {
            if let Some(before) = self.last {
                let dt = now.saturating_duration_since(before).as_secs_f64();
                self.phase += dt.min(f64::from(MAX_DRIFT_STEP));
            }
            self.last = Some(now);
        } else {
            // The pause is not counted: the next step after it starts from here.
            self.last = None;
        }
        self.phase()
    }

    /// The shader takes seconds as an f32; that is plenty for the slow sines it feeds.
    pub fn phase(&self) -> f32 {
        self.phase as f32
    }
}

/// The light that follows the pointer on springs.
#[derive(Debug, Clone, Copy)]
pub struct PointerLight {
    x: Spring,
    y: Spring,
    strength: Spring,
    last: Option<Instant>,
    placed: bool,
}

impl Default for PointerLight {
    fn default() -> Self {
        Self {
            x: Spring::new(0.0, POINTER_STIFFNESS),
            y: Spring::new(0.0, POINTER_STIFFNESS),
            strength: Spring::new(0.0, POINTER_FADE_STIFFNESS),
            last: None,
            placed: false,
        }
    }
}

impl PointerLight {
    /// Aims at the pointer, or fades out when it left the window (`None`). The first time the
    /// light is put on the pointer, it does not sweep in from a corner.
    pub fn aim(&mut self, at: Option<Point>) {
        match at {
            Some(at) => {
                if !self.placed {
                    self.x = Spring::new(at.x, POINTER_STIFFNESS);
                    self.y = Spring::new(at.y, POINTER_STIFFNESS);
                    self.placed = true;
                }
                self.x.set_target(at.x);
                self.y.set_target(at.y);
                self.strength.set_target(1.0);
            }
            None => self.strength.set_target(0.0),
        }
    }

    /// Puts the light on its target at once (reduced motion).
    pub fn snap(&mut self) {
        self.x.snap();
        self.y.snap();
        self.strength.snap();
        self.last = None;
    }

    pub fn step(&mut self, now: Instant) {
        if self.is_settled() {
            self.last = None;
            return;
        }
        let dt = self
            .last
            .map_or(0.0, |before| now.saturating_duration_since(before).as_secs_f32());
        for spring in [&mut self.x, &mut self.y, &mut self.strength] {
            spring.step(dt);
        }
        self.last = if self.is_settled() { None } else { Some(now) };
    }

    pub fn is_settled(&self) -> bool {
        self.x.is_settled() && self.y.is_settled() && self.strength.is_settled()
    }

    pub fn point(&self) -> Point {
        Point::new(self.x.value, self.y.value)
    }

    pub fn strength(&self) -> f32 {
        self.strength.value.clamp(0.0, 1.0)
    }
}

/// When the surface wants its next frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redraw {
    /// Nothing moves.
    Idle,
    /// Only the slow drift moves: no sooner than this.
    At(Instant),
    /// A wave, the pointer light or a spring moves: the very next frame.
    NextFrame,
}

pub fn redraw_request(now: Instant, drift: bool, waves_alive: bool, light_moving: bool) -> Redraw {
    if waves_alive || light_moving {
        Redraw::NextFrame
    } else if drift {
        Redraw::At(now + DRIFT_FRAME)
    } else {
        Redraw::Idle
    }
}

/// What the app tells the shell about the surface; everything that changes by itself between
/// two messages (drift, waves in flight, the pointer light) the shell works out on its own.
#[derive(Clone, Copy)]
pub struct SurfaceInput<'a> {
    /// The waves as spawned; the shell evaluates them at each frame's own time.
    pub waves: Option<&'a WaveField>,
    /// `App::surface_needs_frames`: visible, no reduced motion, and drift or a wave to show.
    pub awake: bool,
    /// Drift runs: the switch is on, the window is focused and visible, no reduced motion.
    pub drift: bool,
    /// The pointer light shows (no reduced motion).
    pub pointer_light: bool,
    /// `0.0..=1.0`: how much of the bare wallpaper is laid over the panels and what is on them.
    /// 1 on the boot screen; it falls to 0 as the app fades in.
    pub cover: f32,
    /// Nothing under the cover takes clicks or keys.
    pub blocked: bool,
}

impl SurfaceInput<'_> {
    /// A surface that never moves.
    pub const STILL: SurfaceInput<'static> = SurfaceInput {
        waves: None,
        awake: false,
        drift: false,
        pointer_light: false,
        cover: 0.0,
        blocked: false,
    };
}

/// What the shell's widget keeps in its tree between frames.
#[derive(Debug, Default)]
pub struct SurfaceState {
    clock: DriftClock,
    light: PointerLight,
    frame: SurfaceFrame,
    /// The pointer as the widget last saw it, to aim the light at.
    cursor: Option<Point>,
}

impl SurfaceState {
    pub fn frame(&self) -> &SurfaceFrame {
        &self.frame
    }

    /// The pointer moved (`None`: it is outside the window). Returns whether the light needs
    /// frames to follow it.
    pub fn on_cursor(&mut self, cursor: Option<Point>, input: &SurfaceInput<'_>) -> bool {
        if cursor == self.cursor {
            return false;
        }
        self.cursor = cursor;
        if !input.pointer_light {
            return false;
        }
        self.light.aim(cursor);
        !self.light.is_settled()
    }

    /// One frame at `now`: steps the clock and the light, evaluates the waves, and says when
    /// the next frame is wanted.
    pub fn tick(&mut self, now: Instant, input: &SurfaceInput<'_>) -> Redraw {
        self.frame.drift = self.clock.advance(now, input.drift);

        if input.pointer_light {
            self.light.aim(self.cursor);
            self.light.step(now);
        } else {
            // Reduced motion: no light at all, and no easing out of it.
            self.light.aim(None);
            self.light.snap();
        }
        self.frame.pointer = self.light.point();
        self.frame.pointer_strength = self.light.strength();

        self.frame.waves.clear();
        if input.awake {
            if let Some(field) = input.waves {
                self.frame.waves.extend(field.waves(now));
            }
        }
        redraw_request(
            now,
            input.drift,
            !self.frame.waves.is_empty(),
            !self.light.is_settled(),
        )
    }
}

// ---- software adapters -----------------------------------------------------------------

/// Whether the machine offers nothing but a software adapter (or none): iced_wgpu 0.14 asks
/// for `force_fallback_adapter: false` and wgpu-core ranks a CPU adapter last, but still
/// picks it when it is the only one, and a full-window shader redrawn for drift and waves on
/// it would load the CPU. The app then keeps the glass still (`App::probe_adapters_task`).
pub fn only_software(types: impl IntoIterator<Item = wgpu::DeviceType>) -> bool {
    types.into_iter().all(|kind| kind == wgpu::DeviceType::Cpu)
}

/// The backends iced_wgpu 0.14 tries (`window/compositor.rs`, `from_env` or the default of
/// `iced_wgpu::Settings`): `WGPU_BACKEND` if it is set, otherwise every backend that is compiled
/// in, which is DX12 only on Windows (`Cargo.toml`). The probe below uses the same set.
pub fn backends() -> wgpu::Backends {
    wgpu::Backends::from_env().unwrap_or_else(wgpu::Backends::all)
}

/// Looks at the adapters iced_wgpu would choose from (the same backends).
pub fn machine_has_only_software_adapters() -> bool {
    let backends = backends();
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends,
        ..Default::default()
    });
    only_software(
        instance
            .enumerate_adapters(backends)
            .iter()
            .map(|adapter| adapter.get_info().device_type),
    )
}

// ---- wgpu ------------------------------------------------------------------------------

/// The passes of the glass in one frame, in the order they are drawn. iced prepares all of a
/// frame's primitives before it draws the first, so each pass has uniforms of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pass {
    /// Under the widgets.
    Surface,
    /// Over what fades.
    Veils,
    /// Over everything (the boot screen).
    Cover,
}

#[derive(Debug)]
struct GlassPrimitive {
    uniforms: Uniforms,
    pass: Pass,
}

/// A bench's own folder for that log; unset in the app.
static BENCH_LOG_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Where the loss of the GPU is logged: the app's own folder, unless a bench has another.
fn gpu_log_dir() -> PathBuf {
    BENCH_LOG_DIR.get().cloned().unwrap_or_else(crate::resolve_app_storage_dir)
}

/// Keeps that log beside `file`, a bench's result: a bench writes nothing in the app's folder.
#[cfg(any(test, feature = "explore-bench"))]
pub fn log_gpu_loss_beside(file: &Path) {
    let dir = file.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    // Set once, before the window and its GPU.
    let _ = BENCH_LOG_DIR.set(dir.to_path_buf());
}

/// Appends `report`, with the time, to `gpu-lost.log` in `dir`. Best effort: it runs as
/// the GPU fails, so a write that cannot be made is given up.
fn log_gpu_loss(dir: &Path, report: &str) {
    let _ = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("gpu-lost.log"))
        .and_then(|mut file| writeln!(file, "{} {report}", chrono::Local::now().to_rfc3339()));
}

/// The uniforms of one pass.
struct Slot {
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

struct GlassPipeline {
    pipeline: wgpu::RenderPipeline,
    /// By `Pass`.
    slots: [Slot; 3],
    srgb: bool,
}

impl Pipeline for GlassPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        // iced has no recovery from a lost device; at least say so, where the next
        // bug report can find it: a release build has no console.
        device.set_device_lost_callback(|reason, message| {
            let report = format!("the GPU device was lost ({reason:?}): {message}");
            eprintln!("{report}");
            log_gpu_loss(&gpu_log_dir(), &report);
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid glass"),
            source: wgpu::ShaderSource::Wgsl(shader_source().into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("liquid glass layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let slot = || {
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("liquid glass uniform"),
                size: UNIFORM_BYTES as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("liquid glass bind group"),
                layout: &layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                }],
            });
            Slot { uniform, bind_group }
        };
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("liquid glass pipeline layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("liquid glass pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // Opaque unless the layer over the content is fading away.
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        Self {
            pipeline,
            slots: [slot(), slot(), slot()],
            // The shader works in sRGB values; an sRGB target converts them again itself.
            srgb: format.is_srgb(),
        }
    }
}

impl Primitive for GlassPrimitive {
    type Pipeline = GlassPipeline;

    fn prepare(
        &self,
        pipeline: &mut GlassPipeline,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let size = viewport.physical_size();
        let bytes = self.uniforms.to_bytes(
            viewport.scale_factor(),
            Size::new(size.width as f32, size.height as f32),
            pipeline.srgb,
        );
        queue.write_buffer(&pipeline.slots[self.pass as usize].uniform, 0, &bytes);
    }

    fn draw(&self, pipeline: &GlassPipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &pipeline.slots[self.pass as usize].bind_group, &[]);
        match self.pass {
            Pass::Surface | Pass::Cover => pass.draw(0..3, 0..1),
            Pass::Veils => pass.draw(0..6, 0..self.uniforms.veil_count() as u32),
        }
        true
    }
}

/// Draws the surface over `bounds`, under the widgets or (`over`) on top of them. The caller
/// puts it in a layer of its own and calls this on the wgpu renderer only.
pub fn draw(renderer: &mut Renderer, bounds: Rectangle, uniforms: Uniforms, over: bool) {
    submit(renderer, bounds, uniforms, if over { Pass::Cover } else { Pass::Surface });
}

/// Lays the surface of `uniforms` once more over what is drawn, only at `veils` and each at its
/// own opacity: one pass for all of them, and none when there are none. `uniforms` are those
/// the surface of this frame was drawn with. The layer and the renderer are as for [`draw`].
pub fn draw_veils(renderer: &mut Renderer, bounds: Rectangle, uniforms: Uniforms, veils: &[Veil]) {
    if !veils.is_empty() {
        submit(renderer, bounds, uniforms.with_veils(veils), Pass::Veils);
    }
}

fn submit(renderer: &mut Renderer, bounds: Rectangle, uniforms: Uniforms, pass: Pass) {
    #[cfg(test)]
    tests::SUBMITTED.with_borrow_mut(|passes| passes.push(pass));
    renderer.draw_primitive(bounds, GlassPrimitive { uniforms, pass });
}

#[cfg(test)]
pub(crate) mod tests {
    use iced::Color;

    use super::*;
    use crate::glass::{composite_over, contrast_ratio, readable_accent_text};
    use crate::theme::role;

    pub(crate) mod render;

    thread_local! {
        /// The passes handed to the renderer by this thread since the last look.
        pub(crate) static SUBMITTED: std::cell::RefCell<Vec<Pass>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    /// The only test that sets the folder, which stays set for the whole run.
    #[test]
    fn a_bench_keeps_its_gpu_log_out_of_the_apps_folder() {
        assert_eq!(gpu_log_dir(), crate::resolve_app_storage_dir(), "a normal start");
        let out = std::env::temp_dir().join("gcf-bench-out").join("gpu.csv");
        log_gpu_loss_beside(&out);
        assert_eq!(gpu_log_dir(), out.parent().unwrap());
    }

    #[test]
    fn a_lost_gpu_is_appended_to_a_log_and_a_failed_write_is_given_up() {
        let dir = std::env::temp_dir().join(format!("gcf-gpu-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        log_gpu_loss(&dir, "first loss");
        log_gpu_loss(&dir, "second loss");
        let log = std::fs::read_to_string(dir.join("gpu-lost.log")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines.len(), 2, "{log}");
        assert!(lines[0].ends_with(" first loss") && lines[1].ends_with(" second loss"), "{log}");
        assert!(chrono::DateTime::parse_from_rfc3339(lines[0].split(' ').next().unwrap()).is_ok());
        // The folder is gone now: nothing is written and nothing panics.
        log_gpu_loss(&dir, "nowhere to go");
        assert!(!dir.exists());
    }

    fn parse() -> naga::Module {
        naga::front::wgsl::parse_str(&shader_source()).unwrap_or_else(|error| {
            panic!("the glass shader does not parse:\n{}", error.emit_to_string(&shader_source()))
        })
    }

    #[test]
    fn the_shader_parses_and_validates() {
        let module = parse();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("the glass shader is valid");
        let entries: Vec<_> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(entries, ["vs", "fs"]);
    }

    /// The Rust block must have the length and field order the WGSL struct declares.
    #[test]
    fn the_uniform_bytes_have_the_length_and_order_the_shader_declares() {
        let module = parse();
        let mut layouter = naga::proc::Layouter::default();
        layouter.update(module.to_ctx()).expect("layout");
        let (handle, ty) = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some("Uniforms"))
            .expect("struct Uniforms");
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("Uniforms is a struct");
        };
        assert_eq!(layouter[handle].size as usize, UNIFORM_BYTES);
        assert_eq!(*span as usize, UNIFORM_BYTES);
        let offsets: Vec<(String, usize)> = members
            .iter()
            .map(|m| (m.name.clone().unwrap_or_default(), m.offset as usize))
            .collect();
        assert_eq!(
            offsets,
            [
                ("a".to_string(), A * 4),
                ("b".to_string(), B * 4),
                ("pointer".to_string(), POINTER * 4),
                ("panels".to_string(), PANELS * 4),
                ("waves".to_string(), WAVES * 4),
                ("opacity".to_string(), OPACITY * 4),
                ("veils".to_string(), VEILS * 4),
                ("veil_alpha".to_string(), VEIL_ALPHA * 4),
            ]
        );
        // Array lengths: 8 panels, 6 waves and 24 veils of one vec4 each, four opacities to one.
        let length = |name: &str| {
            let member = members.iter().find(|m| m.name.as_deref() == Some(name)).expect(name);
            match &module.types[member.ty].inner {
                naga::TypeInner::Array { size: naga::ArraySize::Constant(n), .. } => n.get() as usize,
                other => panic!("{name}: {other:?}"),
            }
        };
        assert_eq!((length("panels"), length("waves")), (MAX_PANELS, MAX_WAVES));
        assert_eq!(length("opacity"), MAX_PANELS.div_ceil(4));
        assert_eq!((length("veils"), length("veil_alpha")), (MAX_VEILS, MAX_VEILS.div_ceil(4)));
    }

    fn float(bytes: &[u8; UNIFORM_BYTES], index: usize) -> f32 {
        f32::from_le_bytes(bytes[index * 4..index * 4 + 4].try_into().unwrap())
    }

    #[test]
    fn the_block_carries_the_frame_in_physical_px_in_the_order_of_the_struct() {
        let frame = SurfaceFrame {
            drift: 12.5,
            pointer: Point::new(100.0, 50.0),
            pointer_strength: 0.75,
            waves: vec![Wave { origin: Point::new(10.0, 20.0), front: 30.0, amplitude: 0.5 }],
        };
        let panels = [Rectangle::new(Point::new(12.0, 12.0), Size::new(232.0, 836.0))];
        let bytes = Uniforms::new(&frame, &panels).to_bytes(1.5, Size::new(2040.0, 1290.0), true);
        let at = |i| float(&bytes, i);
        assert_eq!([at(A), at(A + 1), at(A + 2), at(A + 3)], [2040.0, 1290.0, 1.5, 12.5]);
        assert_eq!([at(B), at(B + 1), at(B + 2)], [1.0, 1.0, 0.75]);
        assert_eq!([at(POINTER), at(POINTER + 1)], [150.0, 75.0]);
        assert_eq!(at(POINTER + 2), POINTER_RADIUS * 1.5);
        assert_eq!([at(PANELS), at(PANELS + 1), at(PANELS + 2), at(PANELS + 3)], [18.0, 18.0, 348.0, 1254.0]);
        assert_eq!([at(WAVES), at(WAVES + 1), at(WAVES + 2), at(WAVES + 3)], [15.0, 30.0, 45.0, 0.5]);
        // Unused slots are empty: no wave (amplitude 0) and no panel past the count.
        assert_eq!(at(WAVES + 4 + 3), 0.0);
        let more = vec![panels[0]; 12];
        let capped = Uniforms::new(&frame, &more).to_bytes(1.0, Size::new(1.0, 1.0), false);
        assert_eq!(float(&capped, B), MAX_PANELS as f32);
        assert_eq!(float(&capped, B + 1), 0.0);
    }

    #[test]
    fn the_block_carries_panel_opacities_and_veils() {
        let bytes_of = |uniforms: Uniforms| uniforms.to_bytes(1.5, Size::new(2040.0, 1290.0), false);
        let panels = [Rectangle::new(Point::ORIGIN, Size::new(10.0, 10.0)); 3];
        let plain = Uniforms::new(&SurfaceFrame::default(), &panels);

        let opacities = |bytes: &[u8; UNIFORM_BYTES]| [0, 1, 2, 3, 4, 5, 6, 7].map(|i| float(bytes, OPACITY + i));
        assert_eq!(opacities(&bytes_of(plain)), [1.0; MAX_PANELS], "in full by default");
        let some = bytes_of(plain.with_panel_opacity(&[0.25, 1.5]));
        assert_eq!(opacities(&some), [0.25, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]);
        let too_many = bytes_of(plain.with_panel_opacity(&[-1.0; 20]));
        assert_eq!(opacities(&too_many), [0.0; MAX_PANELS]);

        assert_eq!(float(&bytes_of(plain), POINTER + 3), 0.0, "no veil: the whole window");
        let veil = |i: usize| Veil {
            bounds: Rectangle::new(Point::new(10.0 * i as f32, 20.0), Size::new(30.0, 40.0)),
            alpha: i as f32 / 100.0,
        };
        let veils: Vec<Veil> = (0..MAX_VEILS + 3).map(veil).collect();
        // Edges go to whole pixels as iced's do: a half one goes up.
        let half = Veil { bounds: Rectangle::new(Point::new(1.0, 3.0), Size::new(2.0, 4.0)), alpha: 1.0 };
        let snapped = bytes_of(plain.with_veils(&[half]));
        assert_eq!([0, 1, 2, 3].map(|i| float(&snapped, VEILS + i)), [2.0, 5.0, 3.0, 6.0]);
        let bytes = bytes_of(plain.with_veils(&veils[..2]));
        let at = |i| float(&bytes, i);
        assert_eq!(at(POINTER + 3), 2.0);
        assert_eq!([4, 5, 6, 7].map(|i| at(VEILS + i)), [15.0, 30.0, 45.0, 60.0], "in physical px");
        assert_eq!([0, 1, 2].map(|i| at(VEIL_ALPHA + i)), [0.0, 0.01, 0.0]);
        let capped = bytes_of(plain.with_veils(&veils));
        assert_eq!(float(&capped, POINTER + 3), MAX_VEILS as f32);
        assert_eq!(float(&capped, VEIL_ALPHA + MAX_VEILS - 1), 0.23);
    }

    #[test]
    fn the_shader_shares_its_numbers_with_the_cpu_image() {
        let source = shader_source();
        for needle in [
            format!("const MAX_BODY_LUMINANCE = {:?};", MAX_BODY_LUMINANCE),
            format!("const LENS_W = {:?};", LENS_W),
            format!("const PANEL_RADIUS = {:?};", radii::PANEL),
            format!("const WAVE_WIDTH = {:?};", WAVE_WIDTH),
        ] {
            assert!(source.contains(&needle), "missing {needle}");
        }
        assert_eq!(source.matches("c = ribbon(").count(), RIBBONS.len());
        assert!(!source.contains("@ribbons@"), "the marker is replaced");
    }

    // ---- the body colour, copied from the shader --------------------------------------

    pub(super) type Rgb = [f32; 3];

    fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
        [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
    }

    fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
        let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// `wall` of the shader.
    fn wall(x: f32, v: f32, soft: f32, t: f32) -> Rgb {
        let mut c = mix(SKY_TOP, SKY_BOTTOM, v.clamp(0.0, 1.0));
        for (k, r) in RIBBONS.iter().enumerate() {
            let k = k as f32;
            let breathe = DRIFT_BREATHE
                * ((t * DRIFT_BREATHE_RATE + k * RIBBON_PHASE_STEP).sin() - (k * RIBBON_PHASE_STEP).sin());
            let edge = r.start
                + breathe
                + r.slope * x
                + r.wave * (r.frequency * x + r.phase + t * (DRIFT_CRAWL + DRIFT_CRAWL_STEP * k)).sin();
            let below = (v - edge) / r.fade;
            let light = smooth(-RIBBON_EDGE_SOFT * soft, RIBBON_EDGE_SOFT * soft, below) * (-RIBBON_DECAY * below.max(0.0)).exp();
            c = mix(c, r.color, light * r.strength);
        }
        c
    }

    fn luminance(c: Rgb) -> f32 {
        0.2126 * c[0] * c[0] + 0.7152 * c[1] * c[1] + 0.0722 * c[2] * c[2]
    }

    /// What the waves do at one pixel, as the shader's loop adds it up: crest light, trough
    /// darkness, specular line and the wallpaper's bend in px.
    #[derive(Debug, Clone, Copy, Default, PartialEq)]
    pub(super) struct WaveTerms {
        pub lift: f32,
        pub dark: f32,
        pub line: f32,
        pub bend: [f32; 2],
    }

    /// One wave at `x` widths from its front (positive ahead of it) and `amplitude`, with the
    /// outward direction `dir` of the pixel from the origin.
    pub(super) fn wave_terms_at(x: f32, amplitude: f32, dir: [f32; 2]) -> WaveTerms {
        let a = amplitude.powf(WAVE_RESPONSE);
        let g = |at: f32, sharp: f32| (-(x - at) * (x - at) * sharp).exp();
        let shape = -x * (-x * x * WAVE_BEND_SHARP).exp() * a * WAVE_BEND * wave_bend_norm();
        WaveTerms {
            lift: (g(0.0, if x > 0.0 { WAVE_CREST_AHEAD_SHARP } else { WAVE_CREST_BEHIND_SHARP }) + WAVE_RING_LIFT * g(-WAVE_RING_AT, WAVE_RING_SHARP)) * a,
            dark: (WAVE_AHEAD_DARK * (1.0 - ((x - WAVE_AHEAD_AT) / WAVE_AHEAD_HALF).powi(2)).max(0.0).powi(2)
                + g(WAVE_BEHIND_AT, WAVE_BEHIND_SHARP))
                * a,
            line: g(0.0, WAVE_LINE_SHARP) * a,
            bend: [dir[0] * shape, dir[1] * shape],
        }
    }

    /// The sum over `waves` at pixel `p` (logical px; scale 1), like the shader's loop.
    pub(super) fn wave_terms(p: [f32; 2], waves: &[Wave]) -> WaveTerms {
        let mut sum = WaveTerms::default();
        for w in waves.iter().filter(|w| w.amplitude > 0.0) {
            let o = [p[0] - w.origin.x, p[1] - w.origin.y];
            let d = (o[0] * o[0] + o[1] * o[1]).sqrt();
            let t = wave_terms_at((d - w.front) / WAVE_WIDTH, w.amplitude, [o[0] / d.max(1.0), o[1] / d.max(1.0)]);
            sum.lift += t.lift;
            sum.dark += t.dark;
            sum.line += t.line;
            sum.bend = [sum.bend[0] + t.bend[0], sum.bend[1] + t.bend[1]];
        }
        sum
    }

    /// The glass body of the shader at window fractions `(x, v)` for the wave terms `wave` and
    /// a pointer `near`; `(x, v)` is already the sample moved by the wave's bend.
    pub(super) fn body_colour(x: f32, v: f32, t: f32, wave: WaveTerms, near: f32, scale_px: f32) -> Rgb {
        let dv = FROST_STEP * FROST_SIGMA * scale_px / 860.0;
        let (side, edge) = (2.0 / 1360.0, 2.0 / 860.0);
        let (x, v) = (x.clamp(side, 1.0 - side), v.clamp(edge, 1.0 - edge));
        let mut frost: Rgb = [0.0; 3];
        let mut weights = 0.0;
        for k in -FROST_REACH..=FROST_REACH {
            let k = k as f32;
            let w = (-0.5 * k * k * FROST_STEP * FROST_STEP).exp();
            let tap = wall(x, (v + k * dv).clamp(edge, 1.0 - edge), FROST_SOFT, t);
            frost = [0, 1, 2].map(|i| frost[i] + tap[i] * w);
            weights += w;
        }
        let frost: Rgb = frost.map(|c| c / weights);
        let grey = (frost[0] + frost[1] + frost[2]) / 3.0;
        let mut body = frost.map(|c| (grey + (c - grey) * SATURATION).clamp(0.0, 1.0));
        body = mix(body, GLASS_TINT, GLASS_TINT_AMOUNT);
        for i in 0..3 {
            body[i] *= (-wave.dark.min(1.0) * WAVE_BODY_DARK[i]).exp();
            body[i] += WAVE_BODY_TINT[i] * wave.lift;
            body[i] += POINTER_BODY_TINT[i] * near * POINTER_BODY_LIFT;
        }
        let over = luminance(body) / (MAX_BODY_LUMINANCE * (1.0 - WAVE_TROUGH_CAP * wave.dark.min(1.0)));
        if over > 1.0 {
            body = body.map(|c| c / over.sqrt());
        }
        body
    }

    #[test]
    fn at_drift_zero_the_wallpaper_is_the_cpu_image() {
        // Same maths as glass_scene's `wallpaper`, so the two renderers agree at rest.
        for (x, v) in [(0.1, 0.1), (0.5, 0.4), (0.9, 0.8), (0.3, 1.0)] {
            let here = wall(x, v, 1.0, 0.0);
            let there = crate::views::glass_scene::wallpaper(x, v);
            for i in 0..3 {
                assert!((here[i] - there[i]).abs() < 1e-5, "({x},{v}) channel {i}");
            }
        }
    }

    /// The most one wave can add at any distance from its front, at full amplitude.
    fn strongest_terms() -> WaveTerms {
        let mut best = WaveTerms::default();
        for i in -400..=400 {
            let t = wave_terms_at(i as f32 * 0.01, 1.0, [1.0, 0.0]);
            best.lift = best.lift.max(t.lift);
            best.dark = best.dark.max(t.dark);
            best.line = best.line.max(t.line);
        }
        best
    }

    #[test]
    fn text_keeps_its_floors_at_every_drift_phase_wave_crest_crossing_and_pointer_light() {
        let danger = readable_accent_text(role::DANGER);
        let (w, h) = (1360.0_f32, 860.0_f32);
        let one = strongest_terms();
        let mut worst = f32::INFINITY;
        // Eight drift phases; no wave, one crest, two crests crossing and six stacked, each
        // alone and together with the deepest troughs; with and without the pointer; and a
        // sample bent by a wave.
        for t in [0.0, 7.0, 19.0, 40.0, 83.0, 160.0, 311.0, 1000.0] {
            for (crests, troughs, near) in
                [
                    (0.0, 0.0, 0.0),
                    (1.0, 0.0, 0.0),
                    (0.0, 1.0, 0.0),
                    (0.25, 1.0, 0.0),
                    (0.5, 1.0, 0.0),
                    (0.75, 1.0, 0.0),
                    (1.0, 1.0, 0.0),
                    (2.0, 0.0, 0.0),
                    (2.0, 2.0, 1.0),
                    (6.0, 6.0, 1.0),
                ]
            {
                let wave = WaveTerms { lift: one.lift * crests, dark: one.dark * troughs, ..Default::default() };
                for bend in [0.0, 0.025] {
                    for y in (24..836).step_by(36) {
                        for x in (24..1340).step_by(36) {
                            let body = body_colour(x as f32 / w, y as f32 / h + bend, t, wave, near, 1.0);
                            let body = Color::from_rgb(body[0], body[1], body[2]);
                            for (text, floor) in [
                                (role::LABEL, 4.5),
                                (role::SECONDARY_LABEL, 4.5),
                                (role::TERTIARY_LABEL, 3.0),
                                (danger, 4.5),
                            ] {
                                let ratio = contrast_ratio(text, body);
                                worst = worst.min(ratio / floor);
                                assert!(
                                    ratio >= floor,
                                    "t={t} crests={crests} troughs={troughs} near={near} ({x},{y}) {text:?}: {ratio:.2} < {floor}"
                                );
                            }
                            let hovered = composite_over(role::DANGER.scale_alpha(0.10), body);
                            assert!(contrast_ratio(danger, hovered) >= 4.5, "hovered danger at t={t}");
                        }
                    }
                }
            }
        }
        eprintln!("tightest text contrast against its floor: {worst:.3}x");
    }

    #[test]
    fn the_cap_comes_after_every_light_added_to_the_body() {
        let source = shader_source();
        let cap = source.find("body = body / sqrt(over)").expect("the cap");
        let mut last_addition = 0;
        for (at, _) in source.match_indices("body +=") {
            last_addition = last_addition.max(at);
        }
        assert!(last_addition > 0 && last_addition < cap, "a light is added after the cap");
        assert!(source.contains("MAX_BODY_LUMINANCE"));
    }

    // ---- clock, light, frames ----------------------------------------------------------

    fn t0() -> Instant {
        Instant::now()
    }

    fn after(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn drift_runs_only_while_it_may_and_keeps_its_place() {
        let start = t0();
        let mut clock = DriftClock::default();
        assert_eq!(clock.advance(start, true), 0.0, "the first step has no past");
        let one = clock.advance(after(start, 100), true);
        assert!((one - 0.1).abs() < 1e-4, "{one}");
        // Paused (focus lost, switch off): the phase stays.
        assert_eq!(clock.advance(after(start, 5_000), false), one);
        assert_eq!(clock.advance(after(start, 9_000), false), one);
    }

    #[test]
    fn drift_resumes_without_a_jump_after_a_minute_away() {
        let start = t0();
        let mut clock = DriftClock::default();
        clock.advance(start, true);
        let before = clock.advance(after(start, 1_000), true);
        // Frames stopped for 60 s while unfocused; the next running frame picks up from there.
        let resumed = clock.advance(after(start, 61_000), true);
        assert!(resumed >= before);
        assert!(resumed - before <= MAX_DRIFT_STEP + 1e-4, "jumped {}", resumed - before);
        // Even if it never saw a paused frame in between.
        let mut straight = DriftClock::default();
        straight.advance(start, true);
        let a = straight.advance(after(start, 100), true);
        let b = straight.advance(after(start, 60_100), true);
        assert!(b - a <= MAX_DRIFT_STEP + 1e-4);
    }

    #[test]
    fn drift_keeps_counting_5_ms_frames_after_36_hours_focused() {
        let start = t0();
        let mut clock = DriftClock { phase: 36.0 * 3600.0, last: None };
        clock.advance(start, true);
        let from = clock.phase;
        for frame in 1..=1000 {
            clock.advance(after(start, frame * 5), true);
        }
        let moved = clock.phase - from;
        assert!((moved - 5.0).abs() < 1e-6, "1000 frames of 5 ms moved the drift by {moved} s");
    }

    #[test]
    fn the_light_follows_the_pointer_without_sweeping_in_and_then_settles() {
        let start = t0();
        let mut light = PointerLight::default();
        light.aim(Some(Point::new(400.0, 300.0)));
        assert_eq!(light.point(), Point::new(400.0, 300.0), "first placement is in place");
        assert!(!light.is_settled(), "the light is still fading in");
        light.aim(Some(Point::new(700.0, 500.0)));
        let mut previous = light.point().x;
        for ms in (0..1500).step_by(16) {
            light.step(after(start, ms));
            let x = light.point().x;
            assert!(x >= previous - 1e-3 && x <= 700.0 + 1e-3, "no overshoot: {x}");
            previous = x;
        }
        assert!(light.is_settled());
        assert_eq!(light.point(), Point::new(700.0, 500.0));
        assert_eq!(light.strength(), 1.0);
        // Leaving the window fades the light out and then asks for nothing.
        light.aim(None);
        for ms in (1600..3200).step_by(16) {
            light.step(after(start, ms));
        }
        assert!(light.is_settled());
        assert_eq!(light.strength(), 0.0);
    }

    #[test]
    fn frames_follow_what_moves() {
        let now = t0();
        assert_eq!(redraw_request(now, false, false, false), Redraw::Idle);
        assert_eq!(redraw_request(now, true, false, false), Redraw::At(now + DRIFT_FRAME));
        assert_eq!(redraw_request(now, true, true, false), Redraw::NextFrame);
        assert_eq!(redraw_request(now, false, false, true), Redraw::NextFrame);
        assert_eq!(redraw_request(now, false, true, false), Redraw::NextFrame);
    }

    fn input(waves: Option<&WaveField>, drift: bool) -> SurfaceInput<'_> {
        SurfaceInput {
            waves,
            awake: drift || waves.is_some_and(|w| !w.is_empty()),
            drift,
            pointer_light: true,
            ..SurfaceInput::STILL
        }
    }

    const WINDOW: Size = Size::new(1360.0, 860.0);

    #[test]
    fn the_state_asks_for_the_slow_rate_for_drift_and_every_frame_for_waves() {
        let start = t0();
        let mut state = SurfaceState::default();
        let drifting = input(None, true);
        assert_eq!(state.tick(start, &drifting), Redraw::At(start + DRIFT_FRAME));
        assert!(state.frame().waves.is_empty());

        let mut field = WaveField::new();
        assert!(field.spawn(after(start, 100), Point::new(600.0, 400.0), 1.0, WINDOW));
        let frame_at = after(start, 150);
        assert_eq!(state.tick(frame_at, &input(Some(&field), true)), Redraw::NextFrame);
        assert_eq!(state.frame().waves.len(), 1);
        assert!(state.frame().waves[0].front > 0.0);
        // Once the wave is over, drift alone is back at the slow rate, without any pruning.
        let later = after(start, 1_300);
        assert_eq!(state.tick(later, &input(Some(&field), true)), Redraw::At(later + DRIFT_FRAME));
        assert!(state.frame().waves.is_empty());
    }

    #[test]
    fn the_state_goes_idle_when_nothing_moves_and_in_reduced_motion() {
        let start = t0();
        let mut state = SurfaceState::default();
        assert_eq!(state.tick(start, &input(None, false)), Redraw::Idle);
        // Pointer light in flight asks for frames, and stops asking once it has settled.
        assert!(state.on_cursor(Some(Point::new(300.0, 300.0)), &input(None, false)));
        let mut asked = 0;
        for ms in (16..2000).step_by(16) {
            if state.tick(after(start, ms), &input(None, false)) == Redraw::NextFrame {
                asked += 1;
            }
        }
        assert!(asked > 0 && asked < 100, "{asked}");
        assert_eq!(state.tick(after(start, 2_100), &input(None, false)), Redraw::Idle);
        // Reduced motion: no light, no waves, no frames, even with a wave in the field.
        let mut field = WaveField::new();
        field.spawn(after(start, 2_100), Point::new(10.0, 10.0), 1.0, WINDOW);
        let still = SurfaceInput { waves: Some(&field), awake: false, drift: false, ..SurfaceInput::STILL };
        assert_eq!(state.tick(after(start, 2_120), &still), Redraw::Idle);
        assert!(state.frame().waves.is_empty());
        assert_eq!(state.frame().pointer_strength, 0.0);
    }

    /// The probe must look at what iced will choose from: the same backends, and on Windows
    /// only DX12, which is the only one compiled in.
    #[test]
    fn the_probe_and_iced_use_the_same_backends_and_on_windows_only_dx12() {
        if std::env::var_os("WGPU_BACKEND").is_none() {
            assert_eq!(backends(), iced_wgpu::Settings::default().backends);
        }
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: backends(),
            ..Default::default()
        });
        for adapter in instance.enumerate_adapters(backends()) {
            let info = adapter.get_info();
            eprintln!("adapter seen by the probe: {} ({:?}, {:?})", info.name, info.device_type, info.backend);
            if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
                assert_eq!(info.backend, wgpu::Backend::Dx12, "{} is not on DX12", info.name);
            }
        }
    }

    #[test]
    fn software_adapters_are_told_apart_from_real_ones() {
        use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, Other, VirtualGpu};
        assert!(only_software([]), "no adapter at all: tiny-skia");
        assert!(only_software([Cpu]), "Microsoft Basic Render Driver alone");
        assert!(only_software([Cpu, Cpu]));
        for real in [DiscreteGpu, IntegratedGpu, VirtualGpu, Other] {
            assert!(!only_software([Cpu, real]), "{real:?} beside a software adapter");
        }
    }
}
