//! Pure, time-injected effect pool for heatmap cell animations.
//!
//! The pool answers two questions for a given instant: how a cell should be
//! modified (`modifier`) and which extra shapes to draw on top (`shapes`).
//! Nothing here draws; all motion is closed-form from launch values, so both
//! queries are pure functions of `now`.

use std::f32::consts::{PI, TAU};
use std::time::Instant;

use iced::Color;

use crate::anim::ease_out_cubic;
use crate::refresh::UNDIM;
use crate::theme::role::{self, HEAT, LABEL};

/// `(week_idx, day_idx)` into `CalendarGrid.weeks`.
pub type CellKey = (usize, usize);

pub const MAX_EFFECTS: usize = 64;
pub const LIGHT_COLORS: [Color; 5] = role::FX_LIGHT;
pub const PLUS_COLOR: Color = role::FX_PLUS;
pub const MINUS_COLOR: Color = role::FX_MINUS;

const CELL_RADIUS_PX: f32 = 2.5;

const PAINT_MS: f32 = 640.0;
const INK_MS: f32 = 260.0;
const INK_MAX_SCALE: f32 = 1.08;
const GLINT_START_MS: f32 = 200.0;
const GLINT_END_MS: f32 = 440.0;
const GLINT_PEAK_ALPHA: f32 = 0.6;
const RING_MS: f32 = 460.0;
/// `(outset_px, growth_px, start_alpha)` for the inner and outer halo.
const HALOS: [(f32, f32, f32); 2] = [(5.0, 4.0, 0.45), (10.0, 6.0, 0.22)];
const WAVE_MAX_DIST: f32 = 3.2;
const WAVE_MS: f32 = 240.0;
const WAVE_DELAY_PER_CELL_MS: f32 = 45.0;
const SETTLE_START_MS: f32 = 200.0;
const SETTLE_END_MS: f32 = 420.0;
const PAINT_SPARKS: usize = 5;

const DRAG_PRESS_MS: f32 = 50.0;
const DRAG_FADE_START_MS: f32 = 40.0;
const DRAG_FADE_MS: f32 = 160.0;

const ERASE_MS: f32 = 540.0;
const ERASE_GROW_MS: f32 = 300.0;
const ERASE_START_SCALE: f32 = 0.55;
const CLEAR_STAGGER_MS: f32 = 35.0;

const REFRESH_MS: f32 = UNDIM.as_millis() as f32;

const ADJUST_MS: f32 = 650.0;
const ADJUST_FADE_MS: f32 = 180.0;
const ADJUST_BUMP_MS: f32 = 220.0;
const LABEL_RISE_PX: f32 = 16.0;
const LABEL_FADE_IN: f32 = 0.15;

const CASCADE_STEP_MS: f32 = 11.0;
const CASCADE_CELL_MS: f32 = 300.0;
/// The reveal after boot goes left to right, one column this long after the one before.
const SWEEP_COLUMN_MS: f32 = 16.0;
const CASCADE_START_SCALE: f32 = 0.3;
const LAST_DAY_IDX: usize = 6;

const CELEB_STAGGER_MS: f32 = 80.0;
const CELEB_FLASH_MS: f32 = 220.0;
const CELEB_BUMP_MS: f32 = 280.0;
const CELEB_RING_MS: f32 = 520.0;
const CELEB_SPARKS: usize = 8;
const SHEEN_DELAY_MS: f32 = 120.0;
const SHEEN_MS: f32 = 900.0;
const SHEEN_EDGE_PX: f32 = 50.0;
const SHEEN_HALF_WIDTH_PX: f32 = 25.0;
const SHEEN_SLANT: f32 = 0.4;
const SHEEN_MAX_MIX: f32 = 0.3;

const SPARK_DRAG_TAU_S: f32 = 0.16;
const SPARK_GRAVITY: f32 = 240.0;
const FRAGMENT_GRAVITY: f32 = 300.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintOrigin {
    Press,
    Drag,
    Keyboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxKind {
    Paint,
    Erase,
    ClearAll,
    Adjust,
    Cascade,
    Celebration,
    Refresh,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxGeometry {
    pub weeks: usize,
    pub pitch_px: f32,
    pub cell_px: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellModifier {
    pub scale: f32,
    pub white_mix: f32,
    pub alpha: f32,
    pub fill: Option<Color>,
    /// White laid over the cell, on top of its fill: a wave passing.
    pub glow: f32,
}

impl CellModifier {
    pub const IDENTITY: Self = Self {
        scale: 1.0,
        white_mix: 0.0,
        alpha: 1.0,
        fill: None,
        glow: 0.0,
    };
}

#[derive(Debug, Clone, PartialEq)]
pub enum FxShape {
    /// Square of the new level colour, centred on the cell.
    Ink {
        cell: CellKey,
        side_px: f32,
        radius_px: f32,
        color: Color,
    },
    /// 135° white highlight sweeping across the cell, `pos` in `0..1`.
    Glint { cell: CellKey, pos: f32, alpha: f32 },
    Ring {
        cell: CellKey,
        outset_px: f32,
        stroke_px: f32,
        radius_px: f32,
        color: Color,
    },
    /// Square particle; `dx`/`dy` are offsets from the cell centre.
    Particle {
        cell: CellKey,
        dx: f32,
        dy: f32,
        size_px: f32,
        angle_rad: f32,
        color: Color,
    },
    Label {
        cell: CellKey,
        text: String,
        dy_px: f32,
        color: Color,
    },
}

/// Tiny deterministic PRNG so effects need no extra crate.
#[derive(Debug, Clone)]
struct XorShift32(u32);

impl XorShift32 {
    const ZERO_SEED_REPLACEMENT: u32 = 0x9E37_79B9;

    fn new(seed: u32) -> Self {
        Self(if seed == 0 {
            Self::ZERO_SEED_REPLACEMENT
        } else {
            seed
        })
    }

    fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let unit = (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32;
        lo + (hi - lo) * unit
    }

    fn sign(&mut self) -> f32 {
        if self.next_u32() & 0x8000_0000 == 0 {
            1.0
        } else {
            -1.0
        }
    }
}

/// Launch values for a paint/celebration spark (exponential drag + gravity).
#[derive(Debug, Clone, Copy)]
struct Spark {
    vx: f32,
    vy: f32,
    size_px: f32,
    spin_rad_s: f32,
    color: Color,
}

impl Spark {
    fn burst(rng: &mut XorShift32, count: usize, light: Color) -> Vec<Self> {
        (0..count)
            .map(|i| {
                let angle = TAU * i as f32 / count as f32 + rng.range(-0.4, 0.4);
                let speed = rng.range(90.0, 170.0);
                Self {
                    vx: angle.cos() * speed,
                    vy: angle.sin() * speed,
                    size_px: rng.range(2.6, 4.4),
                    spin_rad_s: rng.sign() * rng.range(240.0, 540.0).to_radians(),
                    color: if i % 2 == 0 { light } else { LABEL },
                }
            })
            .collect()
    }

    fn shape(&self, cell: CellKey, t: f32) -> Option<FxShape> {
        if !(0.0..PAINT_MS).contains(&t) {
            return None;
        }
        let secs = t / 1000.0;
        let travel = SPARK_DRAG_TAU_S * (1.0 - (-secs / SPARK_DRAG_TAU_S).exp());
        Some(FxShape::Particle {
            cell,
            dx: self.vx * travel,
            dy: self.vy * travel + SPARK_GRAVITY * SPARK_DRAG_TAU_S * (secs - travel),
            size_px: self.size_px,
            angle_rad: self.spin_rad_s * secs,
            color: with_alpha(self.color, 1.0 - ease_in(t / PAINT_MS)),
        })
    }
}

/// Launch values for one erase quarter fragment (plain projectile).
#[derive(Debug, Clone, Copy)]
struct Fragment {
    sign_x: f32,
    sign_y: f32,
    vx: f32,
    vy: f32,
    spin_rad_s: f32,
}

impl Fragment {
    fn quarters(rng: &mut XorShift32) -> [Self; 4] {
        [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].map(|(sign_x, sign_y)| Self {
            sign_x,
            sign_y,
            vx: sign_x * rng.range(40.0, 80.0),
            vy: -rng.range(60.0, 90.0),
            spin_rad_s: rng.sign() * rng.range(140.0, 320.0).to_radians(),
        })
    }

    fn shape(&self, cell: CellKey, t: f32, cell_px: f32, color: Color) -> FxShape {
        let secs = t / 1000.0;
        let p = t / ERASE_MS;
        let quarter = cell_px / 4.0;
        FxShape::Particle {
            cell,
            dx: self.sign_x * quarter + self.vx * secs,
            dy: self.sign_y * quarter + self.vy * secs + 0.5 * FRAGMENT_GRAVITY * secs * secs,
            size_px: (cell_px / 2.0 - 0.5) * (1.0 - 0.3 * p),
            angle_rad: self.spin_rad_s * secs,
            color: with_alpha(color, 1.0 - ease_in(p)),
        }
    }
}

#[derive(Debug, Clone)]
struct PaintFx {
    cell: CellKey,
    old: u8,
    new: u8,
    origin: PaintOrigin,
    cancelled: bool,
    sparks: Vec<Spark>,
}

#[derive(Debug, Clone)]
struct EraseFx {
    cell: CellKey,
    old: u8,
    cancelled: bool,
    fragments: [Fragment; 4],
}

#[derive(Debug, Clone)]
struct AdjustFx {
    cell: CellKey,
    old: u8,
    new: u8,
    delta: i32,
    cancelled: bool,
}

#[derive(Debug, Clone, Copy)]
struct RefreshCell {
    cell: CellKey,
    old: u8,
    new: u8,
}

#[derive(Debug, Clone)]
struct CelebrationCell {
    cell: CellKey,
    sparks: Vec<Spark>,
}

#[derive(Debug, Clone)]
enum Body {
    Paint(PaintFx),
    Erase(EraseFx),
    /// Erases in date order; entry `i` starts at `CLEAR_STAGGER_MS * i`.
    ClearAll(Vec<EraseFx>),
    Adjust(AdjustFx),
    /// `step` is the delay added per column and per day.
    Cascade { weeks: usize, step: (f32, f32), revealed: Vec<CellKey> },
    Celebration(Vec<CelebrationCell>),
    /// Cross-fades cells whose level changed in a refresh; holds `old` until the entry starts.
    Refresh(Vec<RefreshCell>),
}

#[derive(Debug, Clone)]
struct Entry {
    start: Instant,
    body: Body,
}

impl Entry {
    fn kind(&self) -> FxKind {
        match self.body {
            Body::Paint(_) => FxKind::Paint,
            Body::Erase(_) => FxKind::Erase,
            Body::ClearAll(_) => FxKind::ClearAll,
            Body::Adjust(_) => FxKind::Adjust,
            Body::Cascade { .. } => FxKind::Cascade,
            Body::Celebration(_) => FxKind::Celebration,
            Body::Refresh(_) => FxKind::Refresh,
        }
    }

    fn duration_ms(&self) -> f32 {
        match &self.body {
            Body::Paint(_) => PAINT_MS,
            Body::Erase(_) => ERASE_MS,
            Body::ClearAll(cells) => stagger(CLEAR_STAGGER_MS, cells.len()) + ERASE_MS,
            Body::Adjust(_) => ADJUST_MS,
            Body::Cascade { weeks, step, .. } => {
                weeks.saturating_sub(1) as f32 * step.0
                    + LAST_DAY_IDX as f32 * step.1
                    + CASCADE_CELL_MS
            }
            Body::Celebration(cells) => sheen_start_ms(cells.len()) + SHEEN_MS,
            Body::Refresh(_) => REFRESH_MS,
        }
    }

    fn elapsed_ms(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.start).as_secs_f32() * 1000.0
    }

    /// Cancels this entry's fill/scale/ink/glint on `cell` and reveals it in a cascade.
    fn release_cell(&mut self, cell: CellKey) {
        match &mut self.body {
            Body::Paint(p) if p.cell == cell => p.cancelled = true,
            Body::Erase(e) if e.cell == cell => e.cancelled = true,
            Body::Adjust(a) if a.cell == cell => a.cancelled = true,
            Body::ClearAll(cells) => cells
                .iter_mut()
                .filter(|e| e.cell == cell)
                .for_each(|e| e.cancelled = true),
            Body::Cascade { revealed, .. } => revealed.push(cell),
            Body::Refresh(cells) => cells.retain(|c| c.cell != cell),
            _ => {}
        }
    }
}

pub struct CellFx {
    entries: Vec<Entry>,
    rng: XorShift32,
    reduced_motion: bool,
}

impl CellFx {
    pub fn new(seed: u32) -> Self {
        Self {
            entries: Vec::new(),
            rng: XorShift32::new(seed),
            reduced_motion: false,
        }
    }

    /// Enabling clears every running effect; while enabled, spawns are no-ops.
    pub fn set_reduced_motion(&mut self, enabled: bool) {
        self.reduced_motion = enabled;
        if enabled {
            self.entries.clear();
        }
    }

    /// Drops every running effect, e.g. when the grid now shows other dates.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn live_kinds(&self) -> Vec<FxKind> {
        self.entries.iter().map(Entry::kind).collect()
    }

    /// `true` while any entry has not finished at `now`.
    pub fn is_active(&self, now: Instant) -> bool {
        self.entries
            .iter()
            .any(|e| e.elapsed_ms(now) < e.duration_ms())
    }

    pub fn prune(&mut self, now: Instant) {
        self.entries.retain(|e| e.elapsed_ms(now) < e.duration_ms());
    }

    pub fn spawn_paint(
        &mut self,
        now: Instant,
        cell: CellKey,
        old_level: u8,
        new_level: u8,
        origin: PaintOrigin,
    ) {
        if self.reduced_motion {
            return;
        }
        let sparks = match origin {
            PaintOrigin::Drag => Vec::new(),
            PaintOrigin::Press | PaintOrigin::Keyboard => {
                Spark::burst(&mut self.rng, PAINT_SPARKS, light_color(new_level))
            }
        };
        self.release_cell(cell);
        self.push(now, Body::Paint(PaintFx {
            cell,
            old: old_level,
            new: new_level,
            origin,
            cancelled: false,
            sparks,
        }));
    }

    /// The heatmap already draws `new_level`; the erase only shrinks and shatters.
    pub fn spawn_erase(&mut self, now: Instant, cell: CellKey, old_level: u8, _new_level: u8) {
        if self.reduced_motion {
            return;
        }
        let erase = self.erase_fx(cell, old_level);
        self.release_cell(cell);
        self.push(now, Body::Erase(erase));
    }

    /// `cells` in date order: `(cell, old_level, new_level)`.
    pub fn spawn_clear_all(&mut self, now: Instant, cells: Vec<(CellKey, u8, u8)>) {
        if self.reduced_motion || cells.is_empty() {
            return;
        }
        let erases = cells
            .into_iter()
            .map(|(cell, old, _new)| self.erase_fx(cell, old))
            .collect();
        self.push(now, Body::ClearAll(erases));
    }

    pub fn spawn_adjust(
        &mut self,
        now: Instant,
        cell: CellKey,
        old_level: u8,
        new_level: u8,
        delta: i32,
    ) {
        if self.reduced_motion {
            return;
        }
        self.release_cell(cell);
        self.push(now, Body::Adjust(AdjustFx {
            cell,
            old: old_level,
            new: new_level,
            delta,
            cancelled: false,
        }));
    }

    pub fn spawn_cascade(&mut self, now: Instant, weeks: usize) {
        self.spawn_reveal(now, weeks, (CASCADE_STEP_MS, CASCADE_STEP_MS));
    }

    /// The reveal as the app arrives after boot.
    pub fn spawn_sweep(&mut self, now: Instant, weeks: usize) {
        self.spawn_reveal(now, weeks, (SWEEP_COLUMN_MS, 0.0));
    }

    fn spawn_reveal(&mut self, now: Instant, weeks: usize, step: (f32, f32)) {
        if self.reduced_motion || weeks == 0 {
            return;
        }
        self.push(now, Body::Cascade {
            weeks,
            step,
            revealed: Vec::new(),
        });
    }

    /// `cells` in date order: `(cell, level)`.
    pub fn spawn_celebration(&mut self, now: Instant, cells: Vec<(CellKey, u8)>) {
        if self.reduced_motion || cells.is_empty() {
            return;
        }
        let cells = cells
            .into_iter()
            .map(|(cell, level)| CelebrationCell {
                cell,
                sparks: Spark::burst(&mut self.rng, CELEB_SPARKS, light_color(level)),
            })
            .collect();
        self.push(now, Body::Celebration(cells));
    }

    /// Cross-fades `(cell, old_level, new_level)` from `start`, which may lie in the future:
    /// the old colour holds until then.
    pub fn spawn_refresh(&mut self, start: Instant, cells: Vec<(CellKey, u8, u8)>) {
        if self.reduced_motion || cells.is_empty() {
            return;
        }
        let cells = cells
            .into_iter()
            .map(|(cell, old, new)| RefreshCell { cell, old, new })
            .collect();
        self.push(start, Body::Refresh(cells));
    }

    /// Drops scheduled and running cross-fades, leaving every other effect.
    pub fn cancel_refresh(&mut self) {
        self.entries.retain(|e| e.kind() != FxKind::Refresh);
    }

    /// Composes every live entry: scale and alpha multiply, `white_mix` adds
    /// (clamped to 1), the newest entry's `fill` wins.
    pub fn modifier(&self, now: Instant, cell: CellKey, geo: FxGeometry) -> CellModifier {
        let mut m = CellModifier::IDENTITY;
        for entry in &self.entries {
            let t = entry.elapsed_ms(now);
            if t >= entry.duration_ms() {
                continue;
            }
            match &entry.body {
                Body::Paint(p) => paint_modifier(p, t, cell, &mut m),
                Body::Erase(e) => erase_modifier(e, t, cell, &mut m),
                Body::ClearAll(erases) => {
                    for (i, e) in erases.iter().enumerate() {
                        let delay = CLEAR_STAGGER_MS * i as f32;
                        if e.cell != cell || e.cancelled {
                            continue;
                        }
                        if t < delay {
                            m.fill = Some(level_color(e.old));
                        } else {
                            erase_modifier(e, t - delay, cell, &mut m);
                        }
                    }
                }
                Body::Adjust(a) => adjust_modifier(a, t, cell, &mut m),
                Body::Cascade { weeks, step, revealed } => {
                    cascade_modifier(*weeks, *step, revealed, t, cell, &mut m);
                }
                Body::Celebration(cells) => celebration_modifier(cells, t, cell, geo, &mut m),
                Body::Refresh(cells) => refresh_modifier(cells, t, cell, &mut m),
            }
        }
        m.white_mix = m.white_mix.min(1.0);
        m
    }

    pub fn shapes(&self, now: Instant, geo: FxGeometry) -> Vec<FxShape> {
        let mut out = Vec::new();
        for entry in &self.entries {
            let t = entry.elapsed_ms(now);
            if t >= entry.duration_ms() {
                continue;
            }
            match &entry.body {
                Body::Paint(p) => paint_shapes(p, t, geo, &mut out),
                Body::Erase(e) => erase_shapes(e, t, geo, &mut out),
                Body::ClearAll(erases) => {
                    for (i, e) in erases.iter().enumerate() {
                        erase_shapes(e, t - CLEAR_STAGGER_MS * i as f32, geo, &mut out);
                    }
                }
                Body::Adjust(a) => out.push(adjust_label(a, t)),
                Body::Cascade { .. } | Body::Refresh(_) => {}
                Body::Celebration(cells) => {
                    for (i, c) in cells.iter().enumerate() {
                        celebration_shapes(c, t - CELEB_STAGGER_MS * i as f32, &mut out);
                    }
                }
            }
        }
        out
    }

    /// Returns all `(week_idx, day_idx)` cells whose appearance can differ from
    /// `CellModifier::IDENTITY` at `now`, or `None` if a full-grid effect
    /// (`Cascade` or `Celebration`) is currently active.
    pub fn modified_cells(&self, now: Instant, weeks: usize) -> Option<Vec<CellKey>> {
        if weeks == 0 {
            return Some(Vec::new());
        }
        let mut cells = Vec::new();
        for entry in &self.entries {
            let t = entry.elapsed_ms(now);
            if t >= entry.duration_ms() {
                continue;
            }
            match &entry.body {
                Body::Cascade { .. } | Body::Celebration(_) => return None,
                Body::Paint(p) => {
                    if p.origin == PaintOrigin::Drag {
                        if !p.cancelled && p.cell.0 < weeks && p.cell.1 <= LAST_DAY_IDX {
                            cells.push(p.cell);
                        }
                    } else {
                        let r = WAVE_MAX_DIST.ceil() as usize;
                        let min_w = p.cell.0.saturating_sub(r);
                        let max_w = (p.cell.0 + r).min(weeks - 1);
                        let min_d = p.cell.1.saturating_sub(r);
                        let max_d = (p.cell.1 + r).min(LAST_DAY_IDX);
                        for w in min_w..=max_w {
                            for d in min_d..=max_d {
                                let dw = w as f32 - p.cell.0 as f32;
                                let dd = d as f32 - p.cell.1 as f32;
                                if dw.hypot(dd) <= WAVE_MAX_DIST {
                                    cells.push((w, d));
                                }
                            }
                        }
                    }
                }
                Body::Erase(e) => {
                    if !e.cancelled && e.cell.0 < weeks && e.cell.1 <= LAST_DAY_IDX {
                        cells.push(e.cell);
                    }
                }
                Body::Adjust(a) => {
                    if !a.cancelled && a.cell.0 < weeks && a.cell.1 <= LAST_DAY_IDX {
                        cells.push(a.cell);
                    }
                }
                Body::ClearAll(erases) => {
                    for e in erases {
                        if !e.cancelled && e.cell.0 < weeks && e.cell.1 <= LAST_DAY_IDX {
                            cells.push(e.cell);
                        }
                    }
                }
                Body::Refresh(refreshed) => cells.extend(
                    refreshed
                        .iter()
                        .map(|c| c.cell)
                        .filter(|c| c.0 < weeks && c.1 <= LAST_DAY_IDX),
                ),
            }
        }
        cells.sort_unstable();
        cells.dedup();
        Some(cells)
    }

    fn erase_fx(&mut self, cell: CellKey, old: u8) -> EraseFx {
        EraseFx {
            cell,
            old,
            cancelled: false,
            fragments: Fragment::quarters(&mut self.rng),
        }
    }

    fn release_cell(&mut self, cell: CellKey) {
        for entry in &mut self.entries {
            entry.release_cell(cell);
        }
    }

    fn push(&mut self, now: Instant, body: Body) {
        if self.entries.len() >= MAX_EFFECTS {
            self.entries.remove(0);
        }
        self.entries.push(Entry { start: now, body });
    }
}

fn paint_modifier(p: &PaintFx, t: f32, cell: CellKey, m: &mut CellModifier) {
    if p.cell != cell {
        if p.origin != PaintOrigin::Drag {
            neighbour_wave(p.cell, t, cell, m);
        }
        return;
    }
    if p.cancelled {
        return;
    }
    match p.origin {
        PaintOrigin::Drag => {
            m.scale *= if t < DRAG_PRESS_MS {
                1.0 - 0.2 * ease_out(t / DRAG_PRESS_MS)
            } else {
                let u = t - DRAG_PRESS_MS;
                1.0 - 0.2 * (-u / 150.0).exp() * (TAU * u / 240.0).cos()
            };
            if t < DRAG_FADE_START_MS {
                m.fill = Some(level_color(p.old));
            } else if t < DRAG_FADE_START_MS + DRAG_FADE_MS {
                let q = ease_out((t - DRAG_FADE_START_MS) / DRAG_FADE_MS);
                m.fill = Some(mix(level_color(p.old), level_color(p.new), q));
            }
        }
        PaintOrigin::Press | PaintOrigin::Keyboard => {
            if t < INK_MS {
                m.fill = Some(level_color(p.old));
            }
            if (SETTLE_START_MS..SETTLE_END_MS).contains(&t) {
                let q = (t - SETTLE_START_MS) / (SETTLE_END_MS - SETTLE_START_MS);
                m.scale *= 1.0 + 0.08 * (PI * q).sin();
            }
        }
    }
}

fn neighbour_wave(origin: CellKey, t: f32, cell: CellKey, m: &mut CellModifier) {
    let dw = cell.0 as f32 - origin.0 as f32;
    let dd = cell.1 as f32 - origin.1 as f32;
    let d = dw.hypot(dd);
    if d > WAVE_MAX_DIST {
        return;
    }
    let local = t - WAVE_DELAY_PER_CELL_MS * d;
    if !(0.0..=WAVE_MS).contains(&local) {
        return;
    }
    let k = (PI * local / WAVE_MS).sin() * (1.0 - d / 4.0);
    m.scale *= 1.0 + 0.16 * k;
    m.white_mix += 0.2 * k;
}

fn erase_modifier(e: &EraseFx, t: f32, cell: CellKey, m: &mut CellModifier) {
    if e.cell != cell || e.cancelled || t >= ERASE_GROW_MS {
        return;
    }
    m.scale *= ERASE_START_SCALE + (1.0 - ERASE_START_SCALE) * ease_out(t / ERASE_GROW_MS);
}

fn adjust_modifier(a: &AdjustFx, t: f32, cell: CellKey, m: &mut CellModifier) {
    if a.cell != cell || a.cancelled {
        return;
    }
    if t < ADJUST_FADE_MS {
        let q = ease_out(t / ADJUST_FADE_MS);
        m.fill = Some(mix(level_color(a.old), level_color(a.new), q));
    }
    if t < ADJUST_BUMP_MS {
        m.scale *= 1.0 + 0.12 * (PI * t / ADJUST_BUMP_MS).sin();
    }
}

fn refresh_modifier(cells: &[RefreshCell], t: f32, cell: CellKey, m: &mut CellModifier) {
    if let Some(c) = cells.iter().find(|c| c.cell == cell) {
        let p = ease_out_cubic(t / REFRESH_MS);
        m.fill = Some(mix(level_color(c.old), level_color(c.new), p));
    }
}

fn cascade_modifier(
    weeks: usize,
    step: (f32, f32),
    revealed: &[CellKey],
    t: f32,
    cell: CellKey,
    m: &mut CellModifier,
) {
    if cell.0 >= weeks || revealed.contains(&cell) {
        return;
    }
    let delay = cell.0 as f32 * step.0 + cell.1 as f32 * step.1;
    if t < delay {
        m.alpha = 0.0;
        m.scale *= CASCADE_START_SCALE;
        return;
    }
    let q = (t - delay) / CASCADE_CELL_MS;
    if q < 1.0 {
        m.scale *= CASCADE_START_SCALE + (1.0 - CASCADE_START_SCALE) * ease_out_back(q);
        m.alpha *= ease_out(q);
    }
}

fn celebration_modifier(
    cells: &[CelebrationCell],
    t: f32,
    cell: CellKey,
    geo: FxGeometry,
    m: &mut CellModifier,
) {
    for (i, c) in cells.iter().enumerate() {
        let local = t - CELEB_STAGGER_MS * i as f32;
        if c.cell != cell || local < 0.0 {
            continue;
        }
        if local < CELEB_FLASH_MS {
            m.white_mix += 0.7 * (1.0 - ease_out(local / CELEB_FLASH_MS));
        }
        if local < CELEB_BUMP_MS {
            m.scale *= 1.0 + 0.2 * (PI * local / CELEB_BUMP_MS).sin();
        }
    }

    let sheen_t = t - sheen_start_ms(cells.len());
    if !(0.0..SHEEN_MS).contains(&sheen_t) {
        return;
    }
    let pitch = geo.pitch_px;
    let slant = SHEEN_SLANT * pitch;
    let end = geo.weeks as f32 * pitch + SHEEN_EDGE_PX + slant * LAST_DAY_IDX as f32;
    let band_x = -SHEEN_EDGE_PX + (end + SHEEN_EDGE_PX) * ease_in_out(sheen_t / SHEEN_MS);
    let x = (cell.0 as f32 + 0.5) * pitch + slant * cell.1 as f32;
    m.white_mix += SHEEN_MAX_MIX * (1.0 - (x - band_x).abs() / SHEEN_HALF_WIDTH_PX).max(0.0);
}

fn paint_shapes(p: &PaintFx, t: f32, geo: FxGeometry, out: &mut Vec<FxShape>) {
    if p.origin == PaintOrigin::Drag {
        return;
    }
    let cell = p.cell;
    if !p.cancelled && t < INK_MS {
        let q = t / INK_MS;
        let side = geo.cell_px * ease_out_back(q).clamp(0.0, INK_MAX_SCALE);
        let half = side / 2.0;
        out.push(FxShape::Ink {
            cell,
            side_px: side,
            radius_px: lerp(half, CELL_RADIUS_PX, ease_out(q)).min(half),
            color: level_color(p.new),
        });
    }
    if !p.cancelled && (GLINT_START_MS..GLINT_END_MS).contains(&t) {
        let pos = (t - GLINT_START_MS) / (GLINT_END_MS - GLINT_START_MS);
        out.push(FxShape::Glint {
            cell,
            pos,
            alpha: GLINT_PEAK_ALPHA * (PI * pos).sin(),
        });
    }
    if t < RING_MS {
        let e = ease_out(t / RING_MS);
        let light = light_color(p.new);
        for (outset, growth, alpha) in HALOS {
            let outset_px = outset + growth * e;
            out.push(FxShape::Ring {
                cell,
                outset_px,
                stroke_px: 1.0,
                radius_px: CELL_RADIUS_PX + outset_px,
                color: with_alpha(light, alpha * (1.0 - e)),
            });
        }
        out.push(FxShape::Ring {
            cell,
            outset_px: lerp(2.0, 34.0, e),
            stroke_px: lerp(2.8, 0.6, e),
            radius_px: lerp(3.5, 8.5, e),
            color: with_alpha(light, 0.95 * (1.0 - e)),
        });
    }
    out.extend(p.sparks.iter().filter_map(|s| s.shape(cell, t)));
}

fn erase_shapes(e: &EraseFx, t: f32, geo: FxGeometry, out: &mut Vec<FxShape>) {
    if !(0.0..ERASE_MS).contains(&t) {
        return;
    }
    let color = level_color(e.old);
    out.extend(
        e.fragments
            .iter()
            .map(|f| f.shape(e.cell, t, geo.cell_px, color)),
    );
}

fn adjust_label(a: &AdjustFx, t: f32) -> FxShape {
    let (text, color) = if a.delta >= 0 {
        (format!("+{}", a.delta), PLUS_COLOR)
    } else {
        (format!("\u{2212}{}", a.delta.unsigned_abs()), MINUS_COLOR)
    };
    let q = t / ADJUST_MS;
    let alpha = if q < LABEL_FADE_IN {
        q / LABEL_FADE_IN
    } else {
        1.0 - ease_in((q - LABEL_FADE_IN) / (1.0 - LABEL_FADE_IN))
    };
    FxShape::Label {
        cell: a.cell,
        text,
        dy_px: -LABEL_RISE_PX * ease_out(q),
        color: with_alpha(color, alpha),
    }
}

fn celebration_shapes(c: &CelebrationCell, t: f32, out: &mut Vec<FxShape>) {
    if (0.0..CELEB_RING_MS).contains(&t) {
        let e = ease_out(t / CELEB_RING_MS);
        out.push(FxShape::Ring {
            cell: c.cell,
            outset_px: 36.0 * e,
            stroke_px: lerp(2.0, 0.6, e),
            radius_px: lerp(CELL_RADIUS_PX, 8.5, e),
            color: with_alpha(PLUS_COLOR, 0.9 * (1.0 - e)),
        });
    }
    out.extend(c.sparks.iter().filter_map(|s| s.shape(c.cell, t)));
}

/// Start offset of the last of `count` items spaced `step_ms` apart.
fn stagger(step_ms: f32, count: usize) -> f32 {
    step_ms * count.saturating_sub(1) as f32
}

fn sheen_start_ms(cells: usize) -> f32 {
    stagger(CELEB_STAGGER_MS, cells) + SHEEN_DELAY_MS
}

fn level_color(level: u8) -> Color {
    HEAT[usize::from(level.min(4))]
}

fn light_color(level: u8) -> Color {
    LIGHT_COLORS[usize::from(level.min(4))]
}

fn with_alpha(c: Color, alpha: f32) -> Color {
    Color {
        a: c.a * alpha.clamp(0.0, 1.0),
        ..c
    }
}

/// Interpolates with premultiplied alpha, so a translucent end only weighs as much as it
/// covers. Straight per-channel interpolation flashes pale when fading to or from the
/// translucent level 0.
fn mix(a: Color, b: Color, p: f32) -> Color {
    let alpha = lerp(a.a, b.a, p);
    if alpha <= 0.0 {
        return Color::TRANSPARENT;
    }
    let channel = |from: f32, to: f32| lerp(from * a.a, to * b.a, p) / alpha;
    Color {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: alpha,
    }
}

fn lerp(a: f32, b: f32, p: f32) -> f32 {
    a + (b - a) * p
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

fn ease_in(x: f32) -> f32 {
    x.clamp(0.0, 1.0).powi(3)
}

fn ease_in_out(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

fn ease_out_back(x: f32) -> f32 {
    const C1: f32 = 1.701_58;
    const C3: f32 = C1 + 1.0;
    let x = x.clamp(0.0, 1.0) - 1.0;
    1.0 + C3 * x.powi(3) + C1 * x.powi(2)
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::composite_over;
    use crate::theme::role::HEAT;
    use crate::theme::role;
    use std::time::Duration;

    const GEO: FxGeometry = FxGeometry {
        weeks: 53,
        pitch_px: 15.0,
        cell_px: 12.0,
    };

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn count_ink(shapes: &[FxShape]) -> usize {
        shapes
            .iter()
            .filter(|s| matches!(s, FxShape::Ink { .. }))
            .count()
    }

    fn count_particles(shapes: &[FxShape]) -> usize {
        shapes
            .iter()
            .filter(|s| matches!(s, FxShape::Particle { .. }))
            .count()
    }

    #[test]
    fn fill_fade_with_translucent_level_zero_stays_between_its_ends() {
        let shown = |c: Color| {
            let c = composite_over(c, role::BACKDROP_BASE);
            [c.r, c.g, c.b]
        };
        for level in 1..role::HEAT.len() {
            for (from, to) in [(0, level), (level, 0)] {
                for p in [0.25, 0.5, 0.75] {
                    let got = shown(mix(role::HEAT[from], role::HEAT[to], p));
                    let ends = shown(role::HEAT[from]).into_iter().zip(shown(role::HEAT[to]));
                    for (channel, (a, b)) in got.into_iter().zip(ends) {
                        assert!(
                            (a.min(b) - 1e-4..=a.max(b) + 1e-4).contains(&channel),
                            "level {from}->{to} at {p}: {got:?} leaves the range of its ends"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn paint_press_activates_then_settles() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_paint(t0, (10, 3), 0, 2, PaintOrigin::Press);
        assert!(fx.is_active(t0));
        assert!(!fx.is_active(t0 + ms(641)));
        fx.prune(t0 + ms(641));
        assert!(fx.is_empty());
    }

    #[test]
    fn press_waves_neighbours_but_drag_does_not() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_paint(t0, (10, 3), 0, 2, PaintOrigin::Press);
        assert!(fx.modifier(t0 + ms(100), (11, 3), GEO).scale > 1.0);

        let mut fx = CellFx::new(7);
        fx.spawn_paint(t0, (10, 3), 0, 2, PaintOrigin::Drag);
        assert_eq!(
            fx.modifier(t0 + ms(100), (11, 3), GEO),
            CellModifier::IDENTITY
        );
    }

    #[test]
    fn cap_drops_oldest() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        for i in 0..65 {
            fx.spawn_paint(t0, (i, 0), 1, 3, PaintOrigin::Drag);
        }
        assert_eq!(fx.len(), MAX_EFFECTS);
        assert_eq!(fx.modifier(t0 + ms(10), (0, 0), GEO), CellModifier::IDENTITY);
        assert_ne!(fx.modifier(t0 + ms(10), (64, 0), GEO), CellModifier::IDENTITY);
    }

    #[test]
    fn reduced_motion_clears_and_blocks_spawns() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_paint(t0, (1, 1), 0, 1, PaintOrigin::Press);
        fx.set_reduced_motion(true);
        assert!(fx.is_empty());
        fx.spawn_erase(t0, (1, 1), 1, 0);
        assert!(fx.is_empty());
    }

    #[test]
    fn clear_drops_every_entry() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_paint(t0, (1, 1), 0, 1, PaintOrigin::Press);
        fx.spawn_clear_all(t0, vec![((2, 1), 3, 0)]);
        fx.spawn_cascade(t0, 53);
        fx.clear();
        assert!(fx.is_empty());
        // Clearing does not block later spawns.
        fx.spawn_cascade(t0, 53);
        assert_eq!(fx.live_kinds(), vec![FxKind::Cascade]);
    }

    #[test]
    fn the_boot_sweep_lights_one_column_after_another_16_ms_apart() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_sweep(t0, 53);
        assert_eq!(fx.live_kinds(), vec![FxKind::Cascade]);
        let alpha = |ms_after, cell| fx.modifier(t0 + ms(ms_after), cell, GEO).alpha;
        for column in [0usize, 1, 20, 52] {
            let start = column as u64 * 16;
            for day in [0, 6] {
                if start > 0 {
                    assert_eq!(alpha(start - 1, (column, day)), 0.0, "column {column} waits");
                }
                assert!(alpha(start + 8, (column, day)) > 0.0, "column {column} lights");
            }
        }
        fx.prune(t0 + ms(52 * 16 + 320));
        assert!(fx.is_empty(), "and it ends");
    }

    #[test]
    fn new_paint_replaces_cell_fill() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_paint(t0, (5, 2), 0, 2, PaintOrigin::Press);
        fx.spawn_paint(t0 + ms(100), (5, 2), 2, 4, PaintOrigin::Press);
        let now = t0 + ms(120);
        assert_eq!(fx.modifier(now, (5, 2), GEO).fill, Some(HEAT[2]));
        assert_eq!(count_ink(&fx.shapes(now, GEO)), 1);
    }

    #[test]
    fn erase_shrinks_and_throws_four_fragments() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_erase(t0, (4, 4), 3, 0);
        assert!((fx.modifier(t0, (4, 4), GEO).scale - 0.55).abs() < 0.01);
        assert_eq!(count_particles(&fx.shapes(t0 + ms(10), GEO)), 4);
        assert_eq!(count_particles(&fx.shapes(t0 + ms(541), GEO)), 0);
    }

    #[test]
    fn clear_all_staggers_35ms_and_holds_old_colour() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_clear_all(t0, vec![((1, 1), 2, 0), ((2, 1), 3, 0), ((3, 1), 4, 0)]);
        let now = t0 + ms(10);
        assert!(fx.modifier(now, (1, 1), GEO).scale < 1.0);
        let third = fx.modifier(now, (3, 1), GEO);
        assert_eq!(third.fill, Some(HEAT[4]));
        assert_eq!(third.scale, 1.0);
    }

    #[test]
    fn adjust_labels_signed_delta() {
        let t0 = Instant::now();
        let label = |delta: i32| {
            let mut fx = CellFx::new(7);
            fx.spawn_adjust(t0, (6, 6), 2, 3, delta);
            fx.shapes(t0 + ms(200), GEO)
                .into_iter()
                .find_map(|s| match s {
                    FxShape::Label { text, color, .. } => Some((text, color)),
                    _ => None,
                })
                .expect("adjust spawns a label")
        };
        let (text, color) = label(1);
        assert_eq!(text, "+1");
        assert_eq!(Color { a: 1.0, ..color }, PLUS_COLOR);
        let (text, color) = label(-1);
        assert_eq!(text, "\u{2212}1");
        assert_eq!(Color { a: 1.0, ..color }, MINUS_COLOR);
    }

    #[test]
    fn cascade_delay_grows_with_week_plus_day() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_cascade(t0, 53);
        let now = t0 + ms(50);
        assert!(fx.modifier(now, (0, 0), GEO).alpha > 0.0);
        assert_eq!(fx.modifier(now, (10, 3), GEO).alpha, 0.0);
        assert!(!fx.is_active(t0 + ms(58 * 11 + 301)));
    }

    #[test]
    fn paint_during_cascade_reveals_cell() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_cascade(t0, 53);
        fx.spawn_paint(t0 + ms(10), (40, 5), 0, 3, PaintOrigin::Drag);
        assert_eq!(fx.modifier(t0 + ms(20), (40, 5), GEO).alpha, 1.0);
    }

    #[test]
    fn celebration_starts_in_date_order() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_celebration(t0, vec![((5, 1), 3), ((2, 4), 2)]);
        assert!(fx.modifier(t0 + ms(40), (5, 1), GEO).white_mix > 0.0);
        assert_eq!(fx.modifier(t0 + ms(40), (2, 4), GEO).white_mix, 0.0);
        assert!(fx.modifier(t0 + ms(120), (2, 4), GEO).white_mix > 0.0);
        assert_eq!(fx.live_kinds(), vec![FxKind::Celebration]);
    }

    #[test]
    fn shapes_are_pure_for_the_same_instant() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(0);
        fx.spawn_paint(t0, (10, 3), 0, 4, PaintOrigin::Press);
        fx.spawn_erase(t0, (12, 1), 3, 0);
        let now = t0 + ms(150);
        assert_eq!(fx.shapes(now, GEO), fx.shapes(now, GEO));
        assert_eq!(count_particles(&fx.shapes(now, GEO)), 9);
    }

    #[test]
    fn modified_cells_localizes_paint_drag_erase_adjust_and_falls_back_for_full_grid() {
        let t0 = Instant::now();

        let mut drag = CellFx::new(1);
        drag.spawn_paint(t0, (10, 3), 0, 2, PaintOrigin::Drag);
        assert_eq!(drag.modified_cells(t0 + ms(30), 53), Some(vec![(10, 3)]));

        let mut press = CellFx::new(1);
        press.spawn_paint(t0, (10, 3), 0, 2, PaintOrigin::Press);
        let cells = press
            .modified_cells(t0 + ms(30), 53)
            .expect("press should be localized");
        assert!(cells.contains(&(10, 3)));
        assert!(cells.contains(&(11, 3)));
        assert!(cells.contains(&(13, 3)));
        assert!(!cells.contains(&(20, 3)));
        assert!(cells.len() < 40);

        let mut erase = CellFx::new(1);
        erase.spawn_erase(t0, (8, 2), 3, 0);
        assert_eq!(erase.modified_cells(t0 + ms(50), 53), Some(vec![(8, 2)]));

        let mut adjust = CellFx::new(1);
        adjust.spawn_adjust(t0, (8, 2), 1, 2, 1);
        assert_eq!(adjust.modified_cells(t0 + ms(50), 53), Some(vec![(8, 2)]));

        let mut cascade = CellFx::new(1);
        cascade.spawn_cascade(t0, 53);
        assert_eq!(cascade.modified_cells(t0 + ms(50), 53), None);

        let mut celeb = CellFx::new(1);
        celeb.spawn_celebration(t0, vec![((5, 1), 3)]);
        assert_eq!(celeb.modified_cells(t0 + ms(50), 53), None);
    }

    fn assert_fill(m: CellModifier, want: Color) {
        let got = m.fill.expect("cell has a fill");
        for (g, w) in [
            (got.r, want.r),
            (got.g, want.g),
            (got.b, want.b),
            (got.a, want.a),
        ] {
            assert!((g - w).abs() < 1e-5, "fill {got:?} != {want:?}");
        }
    }

    #[test]
    fn refresh_crossfades_from_old_to_new_colour() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_refresh(t0, vec![((10, 3), 1, 3)]);
        assert_fill(fx.modifier(t0, (10, 3), GEO), HEAT[1]);

        let mid = fx.modifier(t0 + ms(120), (10, 3), GEO).fill.expect("mid fill");
        for (channel, old, new) in [
            (mid.r, HEAT[1].r, HEAT[3].r),
            (mid.g, HEAT[1].g, HEAT[3].g),
            (mid.b, HEAT[1].b, HEAT[3].b),
        ] {
            assert!(old.min(new) < channel && channel < old.max(new), "{mid:?}");
        }
        // Ease-out: more than half of the way there at half time.
        assert!(mid.g > (HEAT[1].g + HEAT[3].g) / 2.0);

        assert!(fx.is_active(t0 + ms(239)));
        assert!(!fx.is_active(t0 + ms(241)));
        assert_eq!(
            fx.modifier(t0 + ms(241), (10, 3), GEO),
            CellModifier::IDENTITY
        );
    }

    #[test]
    fn refresh_before_start_holds_old_colour() {
        let now = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_refresh(now + ms(100), vec![((10, 3), 2, 4)]);
        assert!(fx.is_active(now));
        fx.prune(now);
        assert_fill(fx.modifier(now, (10, 3), GEO), HEAT[2]);
    }

    #[test]
    fn refresh_is_localized() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_refresh(t0, vec![((2, 1), 0, 2), ((40, 6), 3, 1)]);
        assert_eq!(fx.live_kinds(), vec![FxKind::Refresh]);
        assert_eq!(
            fx.modified_cells(t0 + ms(50), 53),
            Some(vec![(2, 1), (40, 6)])
        );
        assert_eq!(
            fx.modifier(t0 + ms(50), (3, 1), GEO),
            CellModifier::IDENTITY
        );
        assert!(fx.shapes(t0 + ms(50), GEO).is_empty());
    }

    #[test]
    fn reduced_motion_skips_refresh() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.set_reduced_motion(true);
        fx.spawn_refresh(t0, vec![((2, 1), 0, 2)]);
        assert!(fx.is_empty());
    }

    #[test]
    fn refresh_without_changes_spawns_nothing() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_refresh(t0, Vec::new());
        assert!(fx.is_empty());
    }

    #[test]
    fn cancel_refresh_removes_only_refresh_entries() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_paint(t0, (1, 1), 0, 1, PaintOrigin::Press);
        fx.spawn_refresh(t0 + ms(100), vec![((10, 3), 1, 3)]);
        fx.spawn_erase(t0, (2, 2), 3, 0);
        fx.cancel_refresh();
        assert_eq!(fx.live_kinds(), vec![FxKind::Paint, FxKind::Erase]);
    }

    #[test]
    fn paint_cancels_refresh_on_that_cell() {
        let t0 = Instant::now();
        let mut fx = CellFx::new(7);
        fx.spawn_refresh(t0, vec![((10, 3), 1, 3), ((20, 2), 1, 3)]);
        fx.spawn_paint(t0 + ms(10), (10, 3), 3, 4, PaintOrigin::Drag);
        // Past the drag paint's own fill, but still inside the cross-fade.
        let now = t0 + ms(220);
        assert_eq!(fx.modifier(now, (10, 3), GEO).fill, None);
        assert!(fx.modifier(now, (20, 2), GEO).fill.is_some());
    }
}
