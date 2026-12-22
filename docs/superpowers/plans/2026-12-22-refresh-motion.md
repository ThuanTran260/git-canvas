# Refresh Motion (Option 1: dim + cross-fade) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the snap-in scrim/checklist on a contributions refresh with one shared rhythm: delayed dim + sheen while loading, cross-fade of changed cells, count-up of the total, a fixed-height status line, and a button that stays blue.

**Architecture:** A new pure module `refresh.rs` owns all timing (150 ms show delay, 300 ms minimum, dim/un-dim curves, status, sheen phase, total tween) as functions of `Instant`, so it is unit-testable without a renderer. `CellFx` gains one effect kind (`Refresh`) that cross-fades listed cells. The heatmap canvas gets a `HeatmapVeil` input it paints as its top layer. `App` only starts/finishes the veil and passes sampled values to views.

**Tech Stack:** Rust, iced 0.14 (tiny-skia, canvas), chrono. No new crates.

**Spec:** `docs/superpowers/specs/2026-12-22-refresh-motion-design.md` (visual reference: `docs/superpowers/notes/2026-12-22-refresh-motion-prototype.html`, panel "Option 1").

## Global Constraints

- Timings, verbatim: show delay 150 ms; minimum shown 300 ms; dim-in 200 ms ease-out; un-dim and cell cross-fade 240 ms ease-out; status fade 200 ms; total count-up 450 ms ease-out cubic; dimmed heatmap opacity 0.45; sheen period 1.4 s (`anim::SHIMMER_PERIOD_SECS`). No overshoot anywhere.
- Reduce Motion (`anim.reduced_motion`): no sheen, no cross-fade, no count-up; dim/un-dim instant; 150/300 ms rule still applies.
- The boot fetch (before `boot_splash_dismissed`) is untouched: no veil, no cross-fade. Year change keeps its cascade.
- Idle must cost zero frames: `needs_animation_frames()` returns false once everything settled (existing test `boot_animates_splash_and_settles_to_zero_idle_frames` must stay green).
- No new dependencies; do not use `iced::Animation` — follow the project's own `anim.rs` style.
- UI copy in Vietnamese with diacritics, exactly: `Đang tải…`, `Đang tải {year_label}…`, `Đã cập nhật lúc {HH:MM:SS}`, `Không tải được — thử lại`. Code comments, commit messages: English, `feat(desktop): …` / `test(desktop): …`.
- Never colour text with raw `role::DANGER` (test `no_text_is_coloured_with_the_raw_danger_role`); use the readable danger colour `banner()` already uses.
- Scaffold (already committed on branch `refresh-motion`): `anim::ease_out_cubic`, `mod refresh;` in `main.rs`, and the `refresh.rs` constants. Code that stays unused outside tests until Task 4 may carry `#[allow(dead_code)]` with the comment `// Task 4 removes this allow`; Task 4 removes every such allow (including the scaffold's).
- Tasks 1–3 run in parallel worktrees; build with `CARGO_TARGET_DIR=E:/luyentaphe/portfolio/Tool/target` (shared cache; cargo's lock serialises parallel builds, keeping CPU under the cap).
- CPU cap (owner rule): build/test with `-j 13` (16 cores, stay ≤ 85%). Each task ends with
  `cargo test --workspace -j 13` and `cargo clippy --workspace --all-targets -j 13 -- -D warnings` green, then a commit.

## Review Focus

1. Second press right after a result (during the 240 ms un-dim): the dim must continue smoothly, not jump to 0 and back → `restart_during_undim_is_continuous` (Task 1).
2. Reply between 150 ms and 450 ms: loading visuals must still last 300 ms and the cross-fade must wait for the reveal instant, not play under the dim → `slow_reply_dims_after_delay_and_holds_min` (Task 1), `refresh_before_start_holds_old_colour` (Task 2).
3. Painting a cell right after the reveal, while its cross-fade runs: the paint effect wins, no stale colour → `paint_cancels_refresh_on_that_cell` (Task 2).
4. Fetch for a different date range (year change, or a `year_refetch_pending` follow-up): no cross-fade between unrelated grids → `level_changes_rejects_different_ranges` (Task 1), `year_change_keeps_cascade_and_skips_crossfade` (Task 4).
5. Refresh fails: grid un-dims, nothing changes, status says so, frames stop → `failed_refresh_undims_and_reports_failed` (Task 4).

---

### Task 1: `refresh.rs` — timing model

**Files:**
- Modify: `crates/desktop/src/refresh.rs` (scaffold holds the constants; tests in its `#[cfg(test)] mod tests`)

**Interfaces:**
- Produces:
  - Already in the scaffold (use, do not redefine): `anim::ease_out_cubic`; `refresh::{SHOW_DELAY, MIN_SHOWN, DIM_IN, UNDIM, STATUS_FADE, TOTAL_COUNT, DIMMED_OPACITY}`.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum RefreshOutcome { Success, Failure }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum RefreshStatus { Idle, Loading, Updated, Failed }`
  - `#[derive(Debug, Clone, Default)] pub struct RefreshVeil` with:
    - `pub fn start(&mut self, now: Instant)`
    - `pub fn finish(&mut self, now: Instant, outcome: RefreshOutcome) -> Instant` — returns the reveal instant: `now` if never shown (reply before `start + SHOW_DELAY`) or never started; otherwise `max(now, shown_at + MIN_SHOWN)` where `shown_at = start + SHOW_DELAY`.
    - `pub fn dim(&self, now: Instant, reduced_motion: bool) -> f32` — `0.0` clear … `1.0` fully dimmed. Before shown: 0 (or the carried-over un-dim, see Review Focus 1). Shown → reveal: `ease_out_cubic((now - shown_at) / DIM_IN)`. After reveal: `dim_at_reveal * (1 - ease_out_cubic((now - reveal) / UNDIM))`. Reduced motion: 1.0 from `shown_at` to reveal, else 0.0.
    - `pub fn shows_loading(&self, now: Instant) -> bool` — true from `shown_at` until reveal.
    - `pub fn status(&self, now: Instant) -> RefreshStatus` — `Loading` while `shows_loading`; from reveal on, the outcome (`Updated`/`Failed`); otherwise the last settled status (`Idle` before any finish).
    - `pub fn status_alpha(&self, now: Instant, reduced_motion: bool) -> f32` — `ease_out_cubic((now - last_status_change) / STATUS_FADE)`; 1.0 with reduced motion or when nothing changed yet.
    - `pub fn sheen_phase(&self, now: Instant, reduced_motion: bool) -> Option<f32>` — `None` if reduced motion or `dim == 0`; else `((now - shown_at) / SHIMMER_PERIOD_SECS).fract()` (keeps running through the un-dim; never resets mid-fade).
    - `pub fn is_animating(&self, now: Instant) -> bool` — true while dim is moving or non-zero, or the status fade runs.
  - `#[derive(Debug, Clone, Copy)] pub struct TotalTween` with `pub fn new(from: u64, to: u64, start: Instant) -> Self`, `pub fn value(&self, now: Instant) -> u64` (rounded; `from` before `start`; `to` from `start + TOTAL_COUNT`), `pub fn is_done(&self, now: Instant) -> bool`.
  - `pub fn level_changes(before: &CalendarGrid, after: &CalendarGrid) -> Option<Vec<(CellKey, u8, u8)>>` — `None` unless `range_start`, `range_end` and week count match; otherwise `(cell, old display_level, new display_level)` for every in-range cell whose `display_level` differs (`CellKey` from `cell_fx`).

- [ ] **Step 1: Write the failing tests** in `refresh.rs` (use a fixed `t0 = Instant::now()` and `ms(n)` helper):
  - `fast_reply_never_shows_loading`: start(t0); `finish(t0+120ms, Success) == t0+120ms`; for every 10 ms in 0..=120: `!shows_loading`, `dim(_, false) == 0.0`.
  - `slow_reply_dims_after_delay_and_holds_min`: start(t0); finish(t0+200ms) returns `t0+450ms`; `dim(t0+150ms)==0.0`; `dim(t0+350ms)==1.0`; `shows_loading(t0+449ms)`; `!shows_loading(t0+450ms)`; `dim(t0+690ms)==0.0`.
  - `long_reply_reveals_at_reply_time`: finish(t0+2000ms) returns `t0+2000ms`.
  - `dim_is_bounded_and_monotonic_per_phase`: slow cycle sampled every 5 ms: in `0..=1`, non-decreasing before reveal, non-increasing after.
  - `reduced_motion_dim_is_instant`: `dim(t0+151ms, true)==1.0`; `dim(reveal+1ms, true)==0.0`; `sheen_phase(_, true)==None`.
  - `status_keeps_previous_until_loading_shows`: after a Success cycle, start again at t1: `status(t1+100ms)==Updated`, `status(t1+160ms)==Loading`; failure cycle → `Failed` at reveal.
  - `status_alpha_fades_in`: `status_alpha(change)==0.0`, `== 1.0` at `+200ms`, strictly between at `+100ms`; reduced → 1.0.
  - `restart_during_undim_is_continuous`: slow cycle; `d = dim(reveal+100ms)`; `start(reveal+100ms)`; `|dim(reveal+100ms) - d| < 1e-3`; sampled every 10 ms for 400 ms no step exceeds 0.1.
  - `is_animating_settles`: default → false; after fast finish: true at reveal, false at `reveal+241ms`.
  - `sheen_phase_runs_through_undim`: slow cycle; `sheen_phase(reveal+100ms)` is `Some` and equals `((reveal+100ms - shown_at)/1.4s).fract()`; `None` after un-dim ends.
  - `total_tween_eases_without_overshoot`: `new(1780, 1800, t0)`: `value(t0)==1780`, `value(t0+450ms)==1800`, `value(t0+225ms)` in `(1790, 1800)`, monotonic, never > 1800; decreasing `new(1800, 1780, …)` mirrors; `value(t0-…)` before start is `from`.
  - `level_changes_finds_changed_cells`, `level_changes_rejects_different_ranges`: build grids with `git_canvas_core::calendar::build_calendar_grid` (see its use in `ui_audit_tests.rs`); identical → `Some(vec![])`; one day changed → exactly that cell with old/new levels; different year → `None`.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop -j 13 refresh::` → FAIL (module missing).
- [ ] **Step 3: Implement** the interfaces above. State is instants only (`started`, `shown`, `reveal`, `outcome`, `dim_at_reveal`, previous fade carried on restart, `last_status_change`); every query is a pure function of `now`.
- [ ] **Step 4: Run** `cargo test -p git-canvas-desktop -j 13 refresh::` → PASS, then the full workspace test + clippy commands → PASS.
- [ ] **Step 5: Commit** `feat(desktop): add refresh timing model`.

### Task 2: `CellFx` refresh cross-fade

**Files:**
- Modify: `crates/desktop/src/cell_fx.rs` (tests in its existing test module)

**Interfaces:**
- Consumes: `anim::ease_out_cubic` (Task 1).
- Produces: `FxKind::Refresh`; `pub fn spawn_refresh(&mut self, start: Instant, cells: Vec<(CellKey, u8, u8)>)` — no-op when reduced motion or `cells` empty. Duration 240 ms. For a listed cell the modifier sets `fill = Some(mix(level_color(old), level_color(new), ease_out_cubic(t / 240)))`; `t` saturates to 0 before `start`, so the old colour holds until the reveal. `modified_cells` returns exactly the listed (non-cancelled) cells. `release_cell` cancels the refresh for that cell.

- [ ] **Step 1: Write the failing tests:** `refresh_crossfades_from_old_to_new_colour` (fill == `level_color(old)` at start, every channel strictly between old and new at +120 ms, `modifier == IDENTITY` after +240 ms); `refresh_before_start_holds_old_colour` (`now = start - 100ms` → old colour); `refresh_is_localized` (`modified_cells == Some(cells)`); `reduced_motion_skips_refresh`; `paint_cancels_refresh_on_that_cell` (spawn_refresh on (10,3), then `spawn_paint` on (10,3): no refresh fill on that cell); `live_kinds` reports `FxKind::Refresh`.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop -j 13 cell_fx::` → FAIL.
- [ ] **Step 3: Implement** `Body::Refresh(Vec<RefreshCell>)` following the `ClearAll` pattern (`cell_fx.rs:526-538`).
- [ ] **Step 4: Run** the module tests, then the full workspace test + clippy → PASS.
- [ ] **Step 5: Commit** `feat(desktop): cross-fade refreshed heatmap cells`.

### Task 3: Heatmap veil layer

**Files:**
- Modify: `crates/desktop/src/widgets/heatmap.rs` (struct field, draw, test helpers that build `HeatmapCanvas`), `crates/desktop/src/app.rs` (`heatmap_program()` passes `HeatmapVeil::NONE` for now)
- Test: `crates/desktop/src/ui_audit_tests.rs`

**Interfaces:**
- Consumes: `refresh::DIMMED_OPACITY`.
- Produces: `#[derive(Debug, Clone, Copy, PartialEq)] pub struct HeatmapVeil { pub dim: f32, pub sheen_phase: Option<f32> }` with `pub const NONE: Self` (`dim 0.0`, `None`); `HeatmapCanvas` gets `pub veil: HeatmapVeil`.
- Drawing (last layer, only when `dim > 0`): for every in-range cell, fill its rounded rect with `role::SURFACE_SOLID.scale_alpha((1.0 - DIMMED_OPACITY) * dim)` — the same surface approximation the fx layer uses at `heatmap.rs:626-631`; gaps between cells are not painted. When `sheen_phase` is `Some(p)`, also fill each in-range cell with an `iced::widget::canvas::gradient::Linear` diagonal band (width 25% of bounds, centre x moving from `-0.25w` to `1.25w` with `p`, stops transparent → white alpha `0.06 * dim` → transparent). The grid cache is not invalidated by the veil.

- [ ] **Step 1: Write the failing test** `heatmap_veil_dims_cells_toward_the_surface` in `ui_audit_tests.rs`: render the same grid (one level-4 cell) with `render_element_rgba` at `dim 0.0` and `dim 1.0`; the cell-centre pixel at dim 0 is within 8 of `HEAT[4]`; at dim 1 it is closer to `SURFACE_SOLID` than to `HEAT[4]`; a pixel in the gap between two cells is identical in both renders.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop -j 13 heatmap_veil` → FAIL.
- [ ] **Step 3: Implement** field, `NONE`, drawing; update every `HeatmapCanvas { … }` literal (tests' `wheel_program` too).
- [ ] **Step 4: Run** the test, then the full workspace test + clippy → PASS.
- [ ] **Step 5: Commit** `feat(desktop): paint a dim and sheen veil over the heatmap`.

### Task 4: Wire the refresh into `App`

**Files:**
- Modify: `crates/desktop/src/app.rs`, `crates/desktop/src/views/loading.rs`

**Interfaces:**
- Consumes: Tasks 1–3.
- Produces (fields on `App`): `refresh_veil: RefreshVeil`, `total_tween: Option<TotalTween>`, `last_synced_at: Option<chrono::NaiveTime>`; `fn displayed_total(&self, now: Instant) -> Option<u64>` (tween value while running, else `matched_sync()` total); `pub fn heatmap_input_blocker<'a, Message: 'a>() -> Element<'a, Message>` in `loading.rs` replacing `heatmap_loading_overlay`.

Decisions:
- `start_fetch`: when `self.boot_splash_dismissed`, `let now = self.fx_spawn_now(); self.refresh_veil.start(now);`.
- `SyncCompleted`: before mutating, take `now = self.fx_spawn_now()`, `was_dismissed = self.boot_splash_dismissed`, a clone of `heatmap_grid`, and `displayed_total(now)`. Ok: after `rebuild_heatmap_grid()`, `reveal = refresh_veil.finish(now, Success)`; if `was_dismissed && !cascade && !reduced_motion` and `level_changes(&before, &self.heatmap_grid)` is `Some(non-empty)` → `cell_fx.spawn_refresh(reveal, changes)`; if `was_dismissed && !reduced_motion` and old/new totals are both `Some` and differ → `total_tween = Some(TotalTween::new(old, new, reveal))`; `last_synced_at = Some(chrono::Local::now().time())`. Err: `refresh_veil.finish(now, Failure)`.
- `needs_animation_frames()`: also `self.refresh_veil.is_animating(self.fx_now)` or a running `total_tween`. `AnimationTick`: drop a finished `total_tween`.
- `heatmap_program()`: `veil: HeatmapVeil { dim: refresh_veil.dim(fx_now, rm), sheen_phase: refresh_veil.sheen_phase(fx_now, rm) }`.
- `view_hero`: push `heatmap_input_blocker()` while `boot_splash_dismissed && sync_loading` (from the press, not after 150 ms); hero `total` = `displayed_total(self.fx_now)`.
- `heatmap_input_blocker`: `opaque` over a transparent fill; show `mouse::Interaction::Progress` if `mouse_area(..).interaction(..)` inside `opaque` delivers it, else default cursor (say which in the report). Delete `heatmap_loading_overlay`; port its test `heatmap_loading_overlay_swallows_clicks_underneath` (`loading.rs:1072`) to the blocker.

- [ ] **Step 1: Write the failing tests** in `app.rs` tests (use `synced_ready_app`, `sample_sync`, `tick_frames`):
  - `refresh_veil_starts_on_submit_fetch_after_boot`: after `SubmitFetch`, `refresh_veil.shows_loading(fx_now + 200ms)`.
  - `fast_refresh_crossfades_changed_cells_without_cascade`: one day's count changed in the reply → `cell_fx.live_kinds() == vec![FxKind::Refresh]`.
  - `unchanged_refresh_spawns_nothing`: identical reply → `cell_fx.is_empty()`.
  - `refresh_counts_total_up`: totals differ → `total_tween.is_some()` and `displayed_total(fx_now) == Some(old)`; after `tick_frames(app, 40)` equals the new total and `total_tween.is_none()`.
  - `year_change_keeps_cascade_and_skips_crossfade`: extend `select_year_refetch_cascades_on_matching_sync_only` (`app.rs:6264`) with `!live_kinds().contains(&FxKind::Refresh)`.
  - `failed_refresh_undims_and_reports_failed`: `SyncCompleted(Err)` → `refresh_veil.status(fx_now) == Failed`; after `tick_frames(app, 40)`, `dim == 0.0` and `!needs_animation_frames()`.
  - `reduced_motion_refresh_snaps`: after `ToggleReducedMotion`, a changed reply → `cell_fx.is_empty()` and `total_tween.is_none()`.
  - `refresh_settles_to_zero_idle_frames`: after a changed reply, `tick_frames(app, 60)` → `!needs_animation_frames()`.
  - Keep `boot_splash_dismissal_cascades_once` unchanged and green (proves boot does not cross-fade).
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop -j 13 refresh` → FAIL.
- [ ] **Step 3: Implement** the decisions above.
- [ ] **Step 4: Run** the full workspace test + clippy → PASS.
- [ ] **Step 5: Commit** `feat(desktop): drive heatmap refresh through the veil`.

### Task 5: Button and "Chi tiết đồng bộ"

**Files:**
- Modify: `crates/desktop/src/theme.rs`, `crates/desktop/src/glass.rs`, `crates/desktop/src/views/steps/step_sync.rs`, `crates/desktop/src/app.rs` (`step_sync_props()`)
- Test: `crates/desktop/src/glass.rs` tests, `crates/desktop/src/ui_audit_tests.rs`

**Interfaces:**
- Consumes: `RefreshVeil::{shows_loading, status, status_alpha}`, `App::last_synced_at` (Task 4), `loading::spinner_canvas`.
- Produces: `role::PRIMARY_FILL_PRESSED: Color = color!(0x0060c8)`; `accent_button` uses it for `Pressed` (hover keeps `PRIMARY_FILL_HOVER`); `pub fn primary_button_busy_style(_theme: &Theme, status: button::Status) -> button::Style` = the `Active` accent look for every status. `StepSyncProps` gains `loading_label: bool`, `status: RefreshStatus`, `status_alpha: f32`, `synced_at: Option<String>` (formatted `%H:%M:%S`); drop props that become unused (`config_loading`, `account_loading`, if clippy says so).

Decisions:
- `sync_primary`: label `row![spinner_canvas(phase, rm, 10.0, 1.5, Color::WHITE), text("Đang tải…")]` when `loading_label`, else `"Tải lại biểu đồ"`; style `primary_button_busy_style` when `sync_loading`, else `primary_button_style`; `on_press` rule unchanged (`can_submit`).
- `sync_detail`: delete the `if props.sync_loading { boot_sync_checklist_card … }` block (`step_sync.rs:72-97`). Add one status slot as the first block, always present, `height(Length::Fixed(16.0))`, size 11: `Loading` → `Đang tải {year_label}…` (`SECONDARY_LABEL`); `Updated` with `synced_at` → `Đã cập nhật lúc {t}` (`TERTIARY_LABEL`); `Failed` → `Không tải được — thử lại` (readable danger); `Idle` → empty. Text colour alpha × `status_alpha`.

- [ ] **Step 1: Write the failing tests:**
  - `glass.rs`: `pressed_primary_differs_from_hover_and_keeps_aa` (pressed background ≠ hover; white label contrast ≥ 4.5 with the existing contrast helper); `busy_primary_looks_active` (busy style for `Disabled` == `primary_button_style` for `Active`).
  - `ui_audit_tests.rs` (collect texts with `AuditOperation`): `readout_does_not_move_while_refreshing` — synced app on Step 1: y of the text starting `@` is identical before `SubmitFetch` and after `tick_frames(app, 15)`; `refresh_status_line_texts` — after `SubmitFetch` + `tick_frames(app, 15)` texts contain `Đang tải…` and `Đang tải {year}…`; after `SyncCompleted(Ok)` + `tick_frames(app, 30)` a text starts with `Đã cập nhật lúc `; after `Err` one equals `Không tải được — thử lại`; `fast_refresh_never_shows_loading_label` — `SubmitFetch` then `SyncCompleted(Ok)` within the same instant: no frame shows `Đang tải…`.
  - `app.rs`: keep `sync_action_row_reloads_the_chart` green (no `on_press` while loading).
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop -j 13 refresh_ readout_ pressed_primary busy_primary` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the full workspace test + clippy → PASS (fix audit tests that assumed the checklist card in `sync_detail` by updating them, not deleting).
- [ ] **Step 5: Commit** `feat(desktop): keep the reload button and sync details steady during refresh`.

### Task 6: Live check and cleanup

**Files:**
- Modify: `crates/desktop/src/views/loading.rs` (remove dead code only), `docs/superpowers/specs/2026-12-22-refresh-motion-design.md` (append "Verified" notes)

- [ ] **Step 1:** `cargo build --release -p git-canvas-desktop -j 13`; launch; on Step 1 press "Tải lại biểu đồ" 5 times. Expected: no scrim, no grey button, no layout jump in "Chi tiết đồng bộ"; with a slow reply (switch year with `gh` online, or throttle the network) the grid dims after a beat, sheen sweeps, changed cells fade, total counts. Toggle Reduce Motion and repeat: instant dim/un-dim, no sheen.
- [ ] **Step 2:** check the veil on the glass card: dimmed cells must not show a visible square tint different from the card around them. If they do, record it and switch the veil colour to a sampled card colour constant in `theme.rs` (one-line change + rerun Task 3 test).
- [ ] **Step 3:** idle cost: 10 s after the last refresh, Task Manager shows the process at ~0% CPU (frames stopped).
- [ ] **Step 4:** `grep -rn "heatmap_loading_overlay\|boot_sync_checklist_card" crates/desktop/src` → only boot-overlay uses remain; remove anything dead; full workspace test + clippy → PASS.
- [ ] **Step 5: Commit** `docs: record refresh motion verification`.
