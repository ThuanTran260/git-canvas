# Paint Levels, Live Shade Sync and Calendar-Year Heatmap Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Shade presets derived from real data, a slider + wheel brush control kept in sync with the shade, Shift+wheel per-cell editing, and a calendar-year heatmap with a GitHub-style year list.

**Architecture:** Core (`crates/core`) gains a `LevelScale` computed from a `CalendarGrid` and a per-cell `adjust_cell` draft operation; the desktop paint toolbar and heatmap widget take plain data/callback props; `app.rs` wires them and owns the year list. Tasks 1-3 have disjoint files and run in parallel; Task 4 wires everything after they merge.

**Tech Stack:** Rust 1.100.1, iced 0.14 (canvas, slider, mouse_area), chrono.

**Spec:** `docs/superpowers/specs/2026-12-02-paint-levels-year-view-design.md`

## Global Constraints

- Branch `feat/paint-levels-year-view`; each task works in its own worktree branched from it and edits only its listed files.
- Brush range stays `MIN_BRUSH_COUNT = 0`..=`MAX_BRUSH_COUNT = 50`; one wheel notch = ±1.
- UI copy (Vietnamese, exact): `Xóa`, `Nhạt`, `Vừa`, `Đậm`, `Rất đậm`, warning `Vượt mức cao nhất ({max}) — các ô khác sẽ nhạt hơn`.
- Plain mouse wheel is never captured by the heatmap or toolbar.
- `#![forbid(unsafe_code)]`; no new dependencies; keep each file's line endings (most are CRLF).
- Done = `cargo test --workspace --locked` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass. Run cargo with `CARGO_BUILD_JOBS=4` (user's CPU).

## Review Focus

- Grid with no contributions and no draft (max = 0): presets must still be usable and increasing (Task 1 test `level_scale_empty_grid_uses_default_thresholds`).
- Shift+wheel on a locked / future / out-of-range cell, or while busy, must change nothing (Task 3 test `shift_wheel_ignores_locked_future_and_out_of_range_cells`; Task 4 test `adjust_cell_ignored_while_busy`).
- Windows may deliver Shift+wheel as a horizontal delta (`x` instead of `y`): it must still adjust the cell (Task 3 test `shift_wheel_uses_horizontal_delta_when_vertical_is_zero`).
- Switching year must keep the draft of other years out of the visible plan and recompute presets for the new year (Task 4 test `year_switch_recomputes_level_presets`).
- Brush above the current max: swatch shows level 4 and the warning appears; at or below max no warning (Task 2 test `exceeds_max_warning_only_above_max`).

---

### Task 1: Core — LevelScale, adjust_cell, calendar-year defaults

Agent: sonnet, effort medium.

**Files:**
- Modify: `crates/core/src/calendar.rs` (`get_year_options` ~L89, add `LevelScale`, tests)
- Modify: `crates/core/src/draft.rs` (`boot_fetch_request` ~L185, add `adjust_cell` near `apply_brush` ~L103, tests)

**Interfaces:**
- Produces (calendar.rs):
  - `pub struct LevelScale { pub thresholds: [u32; 3], pub max_total: u32 }`
  - `impl LevelScale { pub fn from_grid(grid: &CalendarGrid) -> Self; pub fn preset_counts(&self) -> [u32; 4]; pub fn level_for(&self, count: u32) -> u8; pub fn exceeds_max(&self, count: u32) -> bool }`
  - `get_year_options(current_year: i32) -> Vec<(YearOption, String)>` now returns only `Specific(y)` for `current_year` down to `current_year - 5`.
- Produces (draft.rs):
  - `pub fn adjust_cell(draft: &mut BTreeMap<String, u32>, date: &str, delta: i32) -> bool` — new count = clamp(current + delta, 0, 50); 0 removes the key; returns whether it changed.
  - `boot_fetch_request(account: Option<&GitHubAccountStatus>, user_interacted: bool, current_year: i32) -> Option<BootFetchParams>` with `target_year: YearOption::Specific(current_year)`.

Semantics: `from_grid` uses in-range cells' `total_count`; `thresholds = compute_quartile_thresholds(&totals)` (existing fn), `max_total` = max of those totals (0 if none). `preset_counts = [q1, q2, q3, max(max_total, q3 + 1)]`. `level_for(0) = 0`; `level_for(c) = 4` when `c > max_total` and `max_total > 0`; otherwise `count_to_level(c, thresholds)` (existing fn). `exceeds_max(c) = max_total > 0 && c > max_total`.

- [ ] **Step 1: Failing tests** in calendar.rs: `level_scale_from_max_20` (one cell total 20 → thresholds `[5, 10, 15]`, presets `[5, 10, 15, 20]`, `level_for(8) == 2`, `level_for(21) == 4`, `exceeds_max(21)`, `!exceeds_max(20)`); `level_scale_small_max_uses_1_2_3` (max 3 → presets `[1, 2, 3, 4]`); `level_scale_empty_grid_uses_default_thresholds` (no counts → thresholds `[1, 3, 6]`, presets `[1, 3, 6, 7]`, `!exceeds_max(50)`); `level_scale_ignores_out_of_range_cells`; update `get_year_options_returns_last_year_and_six_years` → `get_year_options_returns_six_calendar_years` (`2026..=2021`, first is `Specific(2026)`). In draft.rs: `adjust_cell_clamps_and_removes_zero` (absent +1 → 1; 50 +1 stays 50, returns false; 1 −1 removes key; absent −1 returns false); update `boot_fetch_request` tests to pass `2026` and expect `Specific(2026)`.
- [ ] **Step 2: Run** `cargo test -p git-canvas-core level_scale adjust_cell get_year_options boot_fetch` → FAIL.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p git-canvas-core` → PASS. The desktop crate will not compile until Task 4 updates the `boot_fetch_request` call — that is expected; note it in the report, run `cargo clippy -p git-canvas-core --all-targets -- -D warnings` instead of the workspace clippy.
- [ ] **Step 5: Commit** `feat(core): add LevelScale, adjust_cell and calendar-year defaults`.

---

### Task 2: Desktop paint toolbar — shade presets, slider, swatch, warning

Agent: sonnet, effort medium.

**Files:**
- Modify: `crates/desktop/src/views/paint_toolbar.rs`

**Interfaces:**
- Produces: `PaintToolbarProps` gains `pub level_counts: [u32; 4]`, `pub brush_level: u8` (0..=4, level of `brush_count`), `pub exceeds_max: Option<u32>` (Some(max) when the brush exceeds the current max), and `pub on_set_brush: Box<dyn Fn(u32) -> Message + 'a>` (slider). Existing `on_select_brush` (preset click, receives the count) and `on_step_brush` (±1) stay.
- Produces: `pub fn active_preset(brush_count: u32, level_counts: [u32; 4], brush_level: u8) -> Option<usize>` — returns the preset index (0 = Xóa, 1..=4 = shades) to highlight: `Some(0)` when count is 0, else `Some(brush_level as usize)` when `brush_level > 0`.
- Produces: `pub fn exceeds_max_text(max: u32) -> String` = `format!("Vượt mức cao nhất ({max}) — các ô khác sẽ nhạt hơn")`.

- [ ] **Step 1: Failing tests:** `active_preset_follows_level` (count 0 → Some(0); level 2 → Some(2)); `exceeds_max_warning_only_above_max` (`exceeds_max_text(12)` exact copy; the toolbar shows the warning only when `exceeds_max.is_some()` — test via a small pure helper `warning_line(exceeds_max: Option<u32>) -> Option<String>`).
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop paint_toolbar` → FAIL.
- [ ] **Step 3: Implement:** preset buttons `Xóa`, `Nhạt {c}`, `Vừa {c}`, `Đậm {c}`, `Rất đậm {c}` (click sends `on_select_brush(count)`, preset 0 sends 0); highlight via `active_preset`; replace `- [n] +` with `iced::widget::slider(MIN_BRUSH_COUNT..=MAX_BRUSH_COUNT, brush_count, on_set_brush)` wrapped in `mouse_area(..).on_scroll(..)` mapping wheel up → `on_step_brush(1)`, down → `on_step_brush(-1)` (use `y`, fall back to `x` when `y == 0`); numeric count text after the slider; a 14×14 swatch filled with `colors::HEATMAP_LEVELS[brush_level as usize]`; the warning line under the toolbar when `exceeds_max` is Some. Busy disables presets and slider as today.
- [ ] **Step 4: Run** desktop tests + workspace clippy → PASS (app.rs call site: add the new props with temporary values `level_counts: [1, 2, 3, 4]`, `brush_level: 0`, `exceeds_max: None`, `on_set_brush: Box::new(Message::SetBrushCount)` so the crate compiles; Task 4 replaces them).
- [ ] **Step 5: Commit** `feat(desktop): shade presets, brush slider and swatch in paint toolbar`.

---

### Task 3: Desktop heatmap widget — Shift/Ctrl wheel

Agent: sonnet, effort medium.

**Files:**
- Modify: `crates/desktop/src/widgets/heatmap.rs`

**Interfaces:**
- Produces: `HeatmapCanvas` gains `pub on_adjust_cell: Box<dyn Fn(String, i32) -> Message + 'a>` and `pub on_step_brush: Box<dyn Fn(i32) -> Message + 'a>`. `HeatmapState` gains `pub modifiers: keyboard::Modifiers` updated from `keyboard::Event::ModifiersChanged`.
- Behavior: on `mouse::Event::WheelScrolled { delta }` with cursor over the canvas: notch = sign of `y` (Lines or Pixels), falling back to sign of `x` when `y == 0`; zero → ignore. Shift held and cursor over an in-range, non-future, non-locked cell, and not busy → publish `on_adjust_cell(date, notch)` and capture. Ctrl held (not busy) → publish `on_step_brush(notch)` and capture. Otherwise return `None` (do not capture).

- [ ] **Step 1: Failing tests** (call `Program::update` directly, like existing tests at ~L831): `shift_wheel_adjusts_hovered_cell` (+1 notch → `[AdjustCell(date, 1)]`); `shift_wheel_uses_horizontal_delta_when_vertical_is_zero`; `shift_wheel_ignores_locked_future_and_out_of_range_cells`; `ctrl_wheel_steps_brush`; `plain_wheel_is_not_captured` (returns None); `wheel_ignored_while_busy`.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop heatmap` → FAIL.
- [ ] **Step 3: Implement** as above. In `app.rs` (minimal, so the crate compiles): add `Message::HeatmapAdjustCell(String, i32)`, pass `on_adjust_cell: Box::new(Message::HeatmapAdjustCell)` and `on_step_brush: Box::new(Message::StepBrushCount)` to the canvas, and add an empty `Message::HeatmapAdjustCell(..) => {}` arm with the comment `// Wired in Task 4.` — Task 4 owns its behavior.
- [ ] **Step 4: Run** desktop tests + workspace clippy → PASS.
- [ ] **Step 5: Commit** `feat(desktop): shift-wheel cell adjust and ctrl-wheel brush step in heatmap`.

---

### Task 4: App wiring — live sync, cell adjust, year list (after Tasks 1-3 are merged)

Agent: sonnet, effort high.

**Files:**
- Modify: `crates/desktop/src/app.rs`, `crates/desktop/src/views/steps/step_sync.rs` (only if the year picker needs adapting)

**Interfaces:**
- Consumes: Task 1 `LevelScale`, `adjust_cell`, `boot_fetch_request(.., current_year)`, `get_year_options`; Task 2 toolbar props; Task 3 heatmap props and `Message::HeatmapAdjustCell`.

- [ ] **Step 1: Failing tests** in app.rs: `default_year_is_current_calendar_year` (boot → `year_option == Specific(today.year())`); `preset_click_sets_brush_to_level_count` (fetched max 20 → clicking preset 3 sets `brush_count == 15`); `toolbar_props_follow_brush_count` (brush 21 with max 20 → `brush_level == 4`, `exceeds_max == Some(20)`); `adjust_cell_updates_draft_and_grid` (Shift+wheel +1 twice → draft 2, grid planned 2, preview invalidated); `adjust_cell_ignored_while_busy`; `year_switch_recomputes_level_presets`; `year_list_lists_current_and_five_previous`.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop` → FAIL.
- [ ] **Step 3: Implement:** default `year_option = YearOption::Specific(today.year())`; pass `today.year()` to `boot_fetch_request`; compute `LevelScale::from_grid(&self.heatmap_grid)` when building the toolbar (`level_counts = preset_counts()`, `brush_level = level_for(brush_count)`, `exceeds_max = exceeds_max(brush_count).then_some(max_total)`); `on_set_brush` → `Message::SetBrushCount`; `HeatmapAdjustCell(date, delta)`: ignore when busy, then `adjust_cell` + `invalidate_preview` + `rebuild_heatmap_grid` (mirror `HeatmapPaint` ~L927); year list: a vertical column of buttons (`get_year_options(today.year())`) to the right of the heatmap in the "Contribution Heatmap" card (~L2006), selected year highlighted, click → `Message::SelectYear(..)`; header label shows the selected year.
- [ ] **Step 4: Run** workspace tests + clippy → PASS.
- [ ] **Step 5: Commit** `feat(desktop): wire live shade sync, cell wheel adjust and year list`.
