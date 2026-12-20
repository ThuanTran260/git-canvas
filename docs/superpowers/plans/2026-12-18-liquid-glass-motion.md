# Living Liquid Glass and One Motion System Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** every interaction acts on one moving glass surface at 60 fps, and no control snaps.

**Architecture:** a pure motion module holds springs and waves. One wgpu fragment shader draws wallpaper, panels, light and waves under the existing widgets; the tiny-skia path keeps today's static image. Widgets read the same wave function the shader uses, so rims, cells and controls react as a front passes.

**Tech Stack:** Rust 1.100, iced 0.14 (wgpu and the vendored tiny-skia), WGSL.

**Spec:** `docs/superpowers/specs/2026-12-18-liquid-glass-motion-design.md`

## Global Constraints

- `#![forbid(unsafe_code)]` stays; no edits in `crates/core`; no change to workflow, hold-to-confirm or safety guards.
- p95 frame time at most 16.7 ms at 1360x860.
- At most 6 waves at once; never more than 3 full-window waves in any second; a wave reaches the farthest corner in 0.95 s.
- Strengths: press 0.15, step change 0.35, drawer and modal 0.35, paint drag 0.55, paint one cell 1.0, push 1.0. Pointer move and hover start no wave.
- Durations: hover 83 ms; drawer and modal 250 ms in, 167 ms out; springs are critically damped and can be interrupted, keeping position and speed.
- Text never moves with a wave, bends, or falls under 4.5:1 (tertiary 3:1), at any drift phase or wave peak.
- Reduced motion: no drift, waves, pointer light or springs; values jump to their target.
- No frames are requested while minimised, or when nothing moves.
- Without a GPU the app still starts and works, with static glass.
- Comments and commit messages in English, UI strings in Vietnamese. TDD. Never push.
- Machine load: total CPU at or below 85 percent; one cargo command at a time, `-j 4`, `--test-threads=4`.

## Review Focus

- Clicking steps faster than the bar travels: one bar, continuous motion, ends on the last click (Task 4).
- Painting fast across 50 cells: at most 3 waves per second, no growing queue, no dropped paint (Task 6).
- Losing focus or minimising in the middle of a wave, then returning: no jump, no burst of stale waves (Task 3).
- Display scale 125% and 150%, and moving between monitors: panels and widgets stay aligned (Task 3).
- Opening and closing the drawer or modal before it has settled: it reverses from where it is, and clicks never reach a closing overlay (Task 5).

---

### Task 0: GPU measurement (throwaway)

Brief: `.superpowers/research/task-0-spike.txt`. Gate for Task 3: the p95 goal holds on at least one backend. If not, stop and report to the owner.

### Task 1: Action row alignment

Brief: `.superpowers/research/task-1-action-row.txt`. Commit `84aa0aa`.

### Task 2: Motion core

**Files:** Create `crates/desktop/src/motion.rs`; modify `main.rs` (module line only). Tests inside the module.

**Interfaces, produced (all pure, time passed in):**
- `Spring { pub value: f32, pub velocity: f32, pub target: f32, stiffness: f32 }` with `new(value, stiffness)`, `set_target(f32)`, `snap()`, `step(&mut self, dt: f32)`, `is_settled() -> bool`. Exact critically damped solution, so the result does not depend on frame rate.
- `pub const SELECTION_STIFFNESS: f32 = 380.0`
- `BarShape { pub start: f32, pub length: f32, pub inset: f32 }` and `bar_shape(start, length, velocity, min, max) -> BarShape`: stretch `10.0 * (1.0 - exp(-|velocity| / 500.0))`, split evenly, clamped to `min..max`, inset `0.22 * stretch`.
- `Wave { pub origin: Point, pub front: f32, pub amplitude: f32 }`
- `WaveField` with `new()`, `spawn(now: Instant, origin: Point, strength: f32, window: Size) -> bool`, `waves(now) -> impl Iterator<Item = Wave>` (at most 6), `hit(now, at: Point) -> f32` in `0.0..=1.0`, `prune(now)`, `is_empty()`, `clear()`, `set_reduced_motion(bool)`.
- `pub const WAVE_SECS: f32 = 0.95`, `WAVE_WIDTH: f32 = 52.0`, `MAX_WAVES: usize = 6`, `FULL_WAVES_PER_SEC: usize = 3`. A wave is full-window at strength 0.3 or more; `spawn` returns `false` when the last second already holds 3 of those. Below 0.3 the reach is 180 px.
- Front: `reach * (1 - (1 - t)^1.7)`; amplitude: `strength * min(1, 9t) * (1 - t)^0.4`; `t` is age over `WAVE_SECS`. `reach` is the distance to the farthest corner plus 110 px. `hit` sums `amplitude * exp(-((distance - front) / WAVE_WIDTH)^2)` and clamps.

- [ ] Write failing tests: a spring over 160 px settles (within 0.5 px) inside 450 ms and never passes its target, at 60 and at 200 Hz with results within 0.1 px; retargeting in flight keeps value and velocity; a `dt` of 5 s does not blow up; `bar_shape` with length 36 is at most 46 at any speed and stays inside its limits; the front covers every window corner before the wave ends, for origins in all four corners; a fourth full wave inside one second is refused and accepted after it; 50 small spawns leave at most 6 waves; `hit` is 0 without waves and never above 1; reduced motion clears and refuses.
- [ ] Run them and see them fail, implement, run `cargo test -p git-canvas-desktop motion`, then the full suite and clippy with `-D warnings`.
- [ ] Commit `feat(desktop): motion core with springs and shared waves`.

### Task 3: Moving glass surface

**Files:** Create `crates/desktop/src/views/glass_gpu.rs` and `crates/desktop/src/views/glass.wgsl`; modify `crates/desktop/Cargo.toml`, `main.rs`, `views/shell.rs`, `views/glass_scene.rs` (share constants only), `app.rs`, `views/guide_zone.rs` (switch row).

**Interfaces:**
- Consumes `WaveField`, `Spring`.
- Produces `SurfaceFrame { pub drift: f32, pub pointer: Point, pub pointer_strength: f32, pub waves: Vec<Wave> }`, passed into `three_column(.., scale, surface: SurfaceFrame)`; `App::spawn_wave(&mut self, origin: Point, strength: f32)`; `Message::ToggleMotionBackground`, `Message::WindowUnfocused`, `Message::PointerMoved(Point)`.

- [ ] Failing tests: WGSL parses and validates (naga as a dev-dependency at the version wgpu uses); the uniform bytes have the length and order the WGSL struct declares; a CPU copy of the shader's body colour keeps the text floors over a grid of points, 8 drift phases and a wave peak; `needs_animation_frames()` is true with drift on and focused, and false when minimised, unfocused and settled, in reduced motion, and with the switch off and nothing moving; drift resumes without a jump after a 60 s gap; panel bounds sent to the shader match the widgets at scale 1.0, 1.25 and 1.5.
- [ ] Implement. Draw through `draw_primitive` in the scene's layer, under the content layer; match on the renderer and keep `SceneCache` for tiny-skia. Use Task 0's report for backend choice and pitfalls. Drift and pointer light must not rebuild more of the view than needed.
- [ ] Add the switch "Nền chuyển động" beside the reduced-motion row. Both last for the session, as reduced motion does today, because settings live in `crates/core`.
- [ ] Full suite, clippy, and a screenshot on each renderer.
- [ ] Commit `feat(desktop): moving liquid glass surface on the GPU`.

### Task 4: One selection bar

**Files:** Create `crates/desktop/src/widgets/selection_bar.rs`; modify `widgets/mod.rs`, `views/sidebar.rs` (`step_list`, `icon_rail`), `views/hero.rs` (years), `views/steps/step_sync.rs` (source), `views/guide_zone.rs` (drawer tabs), `glass.rs` (`source_row_style`, `segmented_button_style` lose their selected fill).

**Interfaces:** `selection_list(items: Vec<Element<M>>, selected: Option<usize>, axis: Axis, spacing: f32, reduced_motion: bool) -> Element<M>` with `Axis { Vertical, Horizontal }`. The widget keeps the springs in its tree state, draws one bar under the items, and draws the focus ring inside the row once settled. It asks for redraws only while moving.

- [ ] Failing tests through `overlay_harness`: for every pair of the five steps there is exactly one bar per frame, at most 46 px long for a 36 px row, inside the list; it ends exactly on the selected item; changing the selection in flight never moves it more than its speed allows; `selected: None` draws no bar; items of different width (years) animate position and length; reduced motion jumps; clicks and keyboard focus still reach every item.
- [ ] Implement, full suite, clippy.
- [ ] Commit `feat(desktop): one sliding selection bar for lists and segments`.

### Task 5: Controls, drawer, modal and toasts

**Files:** Create `crates/desktop/src/widgets/pressable.rs`; modify `widgets/mod.rs`, `anim.rs`, `glass.rs`, `theme.rs`, `views/guide_zone.rs`, `views/autofill_modal.rs`, `views/paint_toolbar.rs`, `widgets/toast.rs`, `widgets/hold_button.rs`, and the views that build buttons.

**Interfaces:** `pressable(content, kind: ButtonKind, on_press: Option<M>)` with `ButtonKind { Primary, Secondary, Guard, Segment, Row }`: fades between the existing style colours in 83 ms, and scales its surface (never its text) to 0.97 while pressed. `AnimState` gains `modal_progress`, with the same reversal rule as the drawer.

- [ ] Failing tests: halfway through the fade the fill is between the two style colours, and contrast of its label stays at or above the present floor; leaving in flight reverses without a jump; a disabled button does not animate; space and enter still press; the modal stays mounted until closed and takes no clicks while closing; drawer and modal times are 250 and 167 ms; toasts fade and slide, and the rest move up smoothly; hold progress timing is unchanged.
- [ ] Implement. The drawer and modal panels are near-opaque tinted glass (no blur of widgets behind them).
- [ ] Full suite, clippy. Commit `feat(desktop): transitions for controls, drawer, modal and toasts`.

### Task 6: Link every interaction to the surface

**Files:** Modify `app.rs`, `cell_fx.rs`, `widgets/heatmap.rs`, `widgets/pressable.rs`, `widgets/selection_bar.rs`, `views/glass_gpu.rs`.

**Interfaces:** consumes `App::spawn_wave`, `WaveField::hit`. `FxView` gains `waves: &WaveField` and the grid's window origin. Widgets publish their window position with the press, so waves start where the user acted.

- [ ] Failing tests: a pressed cell starts one wave of 1.0 at the centre of that cell; dragging over 50 cells in one second paints all 50 and starts at most 3 waves of 0.55; keyboard paint and wheel adjust start one each under the same limit; step change, drawer and modal 0.35; press 0.15; push success 1.0; a failed push starts none; erase starts none; cells scale by at most 1.22 and brighten with `hit`, then return exactly to their base; reduced motion starts none; the existing local effects on the painted cell are unchanged.
- [ ] Implement, including rim light on controls as a front passes.
- [ ] Full suite, clippy. Commit `feat(desktop): every interaction moves the same glass`.

### Task 7: Measure and finish

- [ ] Release build; three runs per scene of the spec's section 9 (drift, step change, drawer, paint drag); record in `docs/superpowers/notes/2026-12-18-liquid-glass-measurements.md`.
- [ ] Screenshots of the five steps, drawer and modal at 1360x860 and 1120x720, on both renderers; check alignment and text.
- [ ] Update `README.md` where it states memory or renderer facts.
- [ ] Commit `docs: liquid glass measurements`.

Then the final whole-branch review by Opus, one fix wave, and the report to the owner. Merging and pushing are the owner's decision.
