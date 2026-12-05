# Heatmap Motion, Step Transitions & Next-Action Flow Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give every heatmap interaction a crafted effect (paint, erase, adjust, year cascade, push celebration), stagger step transitions, keep created-but-unpushed commits visible on the heatmap, and always offer the next action (create → push) in place.

**Architecture:** A pure, time-injected effect pool (`cell_fx.rs`) answers "how does cell (w, d) look now" and "which extra shapes to draw"; the heatmap draws its grid live while the pool is active and from cache otherwise. A pure `pending.rs` model tracks per-batch pending-push days and pushed-but-not-yet-on-GitHub days; `app.rs` merges it into the grid input. Step transitions move from one whole-card slide to per-block staggered offsets in `AnimState`.

**Tech Stack:** Rust 2021, `iced 0.14` (`canvas`), headless `iced_runtime` widget tests. No new crates.

**Spec:** `docs/superpowers/specs/2026-12-06-motion-and-next-action-flow-design.md` (runs after `docs/superpowers/plans/2026-12-05-minimalist-loading-drawer-ui.md` and its 2026-12-06 amendments).

## Global Constraints

- Do not modify `crates/core/**` or `contribution-repo/**`; never run `git push`.
- No new crates (randomness from a local xorshift).
- UI copy in Vietnamese exactly as written in this plan; code comments in English.
- Push only through the existing `action_hold` + `can_push_now(...)` guard; clear-draft and undo keep their holds.
- Zero idle frames: `App::needs_animation_frames()` is `false` once every effect, transition, hold and toast settles.
- Reduced Motion: every transition snaps, `CellFx` spawns nothing and clears what is running.
- At most 64 live effect entries (`cell_fx::MAX_EFFECTS`); spawning past the cap drops the oldest.
- Every task ends green: `cargo test --workspace` (0 failures) and `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings). Build with `CARGO_BUILD_JOBS=4`.

## Review Focus

1. **Painting a cell while the year cascade is still revealing it** → the cell shows the paint at once (the cascade stops affecting that cell). Test `paint_during_cascade_reveals_cell` in Task 2.
2. **Push fails** → pending markers stay, no celebration, nothing moves to "awaiting". Test `push_failure_keeps_pending_and_spawns_nothing` in Task 8.
3. **Push succeeds while another year is shown** → no panic; only visible-year cells celebrate; all pending days still move to awaiting. Test `push_success_on_other_year_moves_all_pending` in Task 7.
4. **`SelectYear` followed by a sync error, then a manual Step 2 Fetch** → no stray cascade. Test `sync_error_clears_cascade_flag` in Task 8.
5. **Execute fails** → nothing is recorded as pending. Test `execute_failure_records_no_pending` in Task 7.

---

## Execution Order, Models & Worktrees

Both plans run on branch `feat/minimalist-loading-drawer-ui`. "P1-Tn" = Task n of the 2026-12-05 plan (with amendments); "P2-Tn" = Task n of this plan.

- **Wave 1, parallel (4 workers, each in an Orca child worktree):** P1-T1 `haiku`, P1-T2 `sonnet`, P2-T1 `haiku`, P2-T2 `sonnet`. Files are disjoint (`anim.rs`; `views/loading.rs`+`views/mod.rs`+`icons.rs`; `pending.rs`; `cell_fx.rs`). `mod cell_fx;` goes right after `mod app;` and `mod pending;` right after `mod icons;` in `main.rs`.
- **Wave 2:** P1-T3 `sonnet` → P1-T4 `haiku` → P1-T5 `sonnet` → P1-T6 `sonnet` serially in the main worktree; in parallel P2-T3 `sonnet` in a child worktree (touches `app.rs` only at the `HeatmapCanvas` literal, the `HeatmapPaint` variant/handler and test call sites; the coordinator resolves the small merge).
- **Wave 3, serial in the main worktree:** P1-T7 `haiku` → P2-T4 `haiku` → P2-T5 `sonnet` → P2-T6 `sonnet` → P2-T7 `sonnet` → P2-T8 `sonnet` → P2-T9 `haiku`.
- **Reviews:** one `sonnet` reviewer per task (spec + quality together); a re-review after small fixes uses `haiku`. One final whole-branch review by `opus` (effort `high`) after P2-T9, before any merge.
- **Builds:** every worker sets `CARGO_BUILD_JOBS=4` and `CARGO_TARGET_DIR=E:\luyentaphe\portfolio\Tool\target` so worktrees share compiled dependencies and Cargo's lock keeps builds from running at the same time. Run only the task's filtered tests while iterating; run the full workspace gate once at the end of the task.
- The coordinator merges each child worktree's commit into the feature branch after its review passes.

---

### Task 1: Pending-push model (`pending.rs`)

**Model:** `haiku`

**Files:**
- Create: `crates/desktop/src/pending.rs`
- Modify: `crates/desktop/src/main.rs` (`mod pending;` after `mod icons;`)

**Interfaces (Produces):**

```rust
use std::collections::{BTreeMap, BTreeSet};
use git_canvas_core::models::DayContribution;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendingPush {
    batches: Vec<(String, BTreeMap<String, u32>)>,  // batch id → date → commits, creation order
    awaiting: BTreeMap<String, (u32, u32)>,         // date → (baseline_fetched, added)
}

impl PendingPush {
    pub fn record_batch(&mut self, batch_id: &str, counts: BTreeMap<String, u32>); // empty counts → no entry
    pub fn undo_batch(&mut self, batch_id: &str) -> bool;                          // false if unknown
    pub fn clear(&mut self);                                                       // pending and awaiting
    pub fn is_empty(&self) -> bool;                                                // pending and awaiting
    pub fn pending_counts(&self) -> BTreeMap<String, u32>;                         // summed over batches
    pub fn pending_dates(&self) -> BTreeSet<String>;
    pub fn pending_total_between(&self, start: &str, end: &str) -> u32;            // inclusive, ISO dates
    pub fn shaded_dates(&self) -> BTreeSet<String>;                                // pending ∪ awaiting
    /// Moves every pending day into `awaiting` (baseline = raw fetched count, 0 if absent;
    /// a day already awaiting adds to its `added`). Returns the moved dates sorted ascending.
    pub fn mark_pushed(&mut self, raw_fetched: &BTreeMap<String, DayContribution>) -> Vec<String>;
    /// Drops awaiting days whose raw fetched count reached baseline + added.
    pub fn reconcile(&mut self, raw_fetched: &BTreeMap<String, DayContribution>);
    /// Copy of `raw_fetched` with awaiting days raised to max(fetched, baseline + added) and pending
    /// counts added on top. Days not in `raw_fetched` are inserted with `level: 0`.
    /// Returns the merged map and the set of dates whose count changed (levels to be recomputed).
    pub fn merge_into(
        &self,
        raw_fetched: &BTreeMap<String, DayContribution>,
    ) -> (BTreeMap<String, DayContribution>, BTreeSet<String>);
}
```

Accepted limitation (document in a module comment): a pushed day outside the synced year gets baseline 0.

- [ ] **Step 1: Write the failing tests in `pending.rs`** (helper `days(&[("2026-03-01", 4)])` builds a fetched map)
  - `record_and_undo_are_per_batch`: record `"b1"` `{d1: 3}`, `"b2"` `{d1: 2, d2: 5}` → `pending_counts() == {d1: 5, d2: 5}`; `undo_batch("b2")` → `true`, counts `{d1: 3}`; `undo_batch("zzz")` → `false`, unchanged.
  - `merge_adds_pending_and_reports_changed`: fetched `{d1: 4}`, pending `{d1: 3, d3: 2}` → merged `d1.count == 7`, `d3.count == 2 && d3.level == 0`, changed `== {d1, d3}`; an untouched fetched day keeps its level.
  - `push_moves_pending_to_awaiting_and_keeps_counts`: fetched `{d1: 4}`, pending `{d1: 3}` → `mark_pushed` returns `[d1]`; `pending_counts()` empty; merged `d1.count == 7`; `shaded_dates() == {d1}`.
  - `reconcile_drops_when_github_catches_up`: continuing, `reconcile({d1: 6})` keeps merged `7`; `reconcile({d1: 7})` → `is_empty()`, merged `== fetched`.
  - `pending_total_between_is_inclusive`: pending `{2025-12-31: 1, 2026-01-01: 2, 2026-12-31: 4}` → `pending_total_between("2026-01-01", "2026-12-31") == 6`.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop pending::tests` — Expected: FAIL (module missing).
- [ ] **Step 3: Implement `PendingPush`** as specified.
- [ ] **Step 4: Run** `cargo test -p git-canvas-desktop pending::tests` then the workspace gate — Expected: PASS, 0 warnings (add `#[allow(dead_code)]` on the impl only until Task 7 uses it; Task 7 removes it).
- [ ] **Step 5: Commit** `git add crates/desktop/src/pending.rs crates/desktop/src/main.rs && git commit -m "feat(desktop): add per-batch pending-push model"`

---

### Task 2: Effect pool (`cell_fx.rs`)

**Model:** `sonnet`

**Files:**
- Create: `crates/desktop/src/cell_fx.rs`
- Modify: `crates/desktop/src/main.rs` (`mod cell_fx;` after `mod app;`)

**Interfaces (Produces):**

```rust
use std::time::Instant;
use iced::Color;

pub type CellKey = (usize, usize);                  // (week_idx, day_idx) into CalendarGrid.weeks
pub const MAX_EFFECTS: usize = 64;
pub const LIGHT_COLORS: [Color; 5];                 // #8b949e #2ea043 #3fb950 #56d364 #7ee787
pub const PLUS_COLOR: Color;                        // #7ee787
pub const MINUS_COLOR: Color;                       // #ff7b72

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintOrigin { Press, Drag, Keyboard }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxKind { Paint, Erase, ClearAll, Adjust, Cascade, Celebration }

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxGeometry { pub weeks: usize, pub pitch_px: f32, pub cell_px: f32 }

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellModifier { pub scale: f32, pub white_mix: f32, pub alpha: f32, pub fill: Option<Color> }
impl CellModifier { pub const IDENTITY: Self; } // scale 1, white_mix 0, alpha 1, fill None

#[derive(Debug, Clone, PartialEq)]
pub enum FxShape {
    Ink { cell: CellKey, side_px: f32, radius_px: f32, color: Color },          // centred on the cell
    Glint { cell: CellKey, pos: f32, alpha: f32 },                               // 135° sweep, pos 0..1
    Ring { cell: CellKey, outset_px: f32, stroke_px: f32, radius_px: f32, color: Color },
    Particle { cell: CellKey, dx: f32, dy: f32, size_px: f32, angle_rad: f32, color: Color }, // offset from cell centre
    Label { cell: CellKey, text: String, dy_px: f32, color: Color },
    // The sheen is a per-cell white_mix in `modifier`, not a shape.
}

pub struct CellFx { /* private */ }
impl CellFx {
    pub fn new(seed: u32) -> Self;
    pub fn set_reduced_motion(&mut self, enabled: bool); // true → clear all, later spawns are no-ops
    pub fn is_empty(&self) -> bool;
    pub fn len(&self) -> usize;
    pub fn live_kinds(&self) -> Vec<FxKind>;
    pub fn is_active(&self, now: Instant) -> bool;       // any entry not finished at `now`
    pub fn prune(&mut self, now: Instant);               // drop finished entries
    pub fn spawn_paint(&mut self, now: Instant, cell: CellKey, old_level: u8, new_level: u8, origin: PaintOrigin);
    pub fn spawn_erase(&mut self, now: Instant, cell: CellKey, old_level: u8, new_level: u8);
    pub fn spawn_clear_all(&mut self, now: Instant, cells: Vec<(CellKey, u8, u8)>); // date order: (cell, old, new)
    pub fn spawn_adjust(&mut self, now: Instant, cell: CellKey, old_level: u8, new_level: u8, delta: i32);
    pub fn spawn_cascade(&mut self, now: Instant, weeks: usize);
    pub fn spawn_celebration(&mut self, now: Instant, cells: Vec<(CellKey, u8)>);   // date order: (cell, level)
    pub fn modifier(&self, now: Instant, cell: CellKey, geo: FxGeometry) -> CellModifier;
    pub fn shapes(&self, now: Instant, geo: FxGeometry) -> Vec<FxShape>;
}
```

Values (all from spec Section 5; `t` = ms since the entry started, negative `t` counts as 0; `easeOut` = cubic):
- **Paint Press/Keyboard (ends 640 ms):** `fill = old colour` while `t < 260`; `Ink` side `cell_px × min(easeOutBack(t/260), 1.08)`, radius morphing from `side/2` to `2.5`; `Glint` 200–440 ms, `alpha = 0.6·sin(π·p)`; two halo `Ring`s outset 5 and 10 px growing by 4–6 px, stroke 1 px, alpha 0.45 / 0.22 → 0 over 460 ms, `LIGHT_COLORS[new]`; ripple `Ring` outset 2 → 34 px over 460 ms, stroke 2.8 → 0.6, alpha 0.95 → 0, radius 3.5 → 8.5; neighbour wave for every other cell with Euclidean `d ≤ 3.2` (cell units): `k = sin(π·t'/240)·(1 − d/4)` for `0 ≤ t' = t − 45·d ≤ 240`, scale `× (1 + 0.16k)`, `white_mix + 0.2k`; 5 sparks (2.6–4.4 px, colours from `LIGHT_COLORS[new]` and `TEXT_PRIMARY`, evenly spaced angles ± 0.4 rad jitter, 90–170 px/s, drag τ 0.16 s, gravity 240 px/s², spin 240–540 °/s, alpha ease-in to 0 over 640 ms); settle bump scale `× (1 + 0.08·sin(π·p))` for 200–420 ms.
- **Paint Drag (ends 640 ms):** scale 1 → 0.8 over 0–50 ms, then `1 − 0.2·e^(−u/150)·cos(2πu/240)` with `u = t − 50`; `fill = mix(old, new, p)` for 40–200 ms (old before 40 ms). No neighbour wave, no shapes.
- **Erase (ends 540 ms):** no fill override; scale 0.55 → 1 over 300 ms (easeOut); 4 `Particle`s of the old colour, size `cell_px/2 − 0.5`, starting at the quarter centres, vx ± 40–80 px/s away from centre, vy −60…−90 px/s, gravity 300, spin ± 140–320 °/s, size shrinks 30%, alpha ease-in to 0 over 540 ms.
- **ClearAll:** cell `i` runs Erase starting at `35·i` ms; before its start the cell's `fill = old colour`.
- **Adjust (ends 650 ms):** `fill = mix(old, new, p)` over 180 ms; scale `× (1 + 0.12·sin(π·p))` over 220 ms; `Label` `"+{delta}"` in `PLUS_COLOR` or `"−{|delta|}"` (U+2212) in `MINUS_COLOR`, `dy` 0 → −16 px over 650 ms, alpha in over the first 15%, ease-in out after.
- **Cascade (ends at `(weeks − 1 + 6)·11 + 300` ms):** cell delay `(w + d)·11` ms; before it `alpha 0, scale 0.3`; then over 300 ms scale `0.3 → 1` easeOutBack and alpha `0 → 1`.
- **Celebration:** cell `i` starts at `80·i` ms: `white_mix` 0.7 → 0 over 220 ms, scale `× (1 + 0.2·sin(π·p))` over 280 ms, `Ring` in `PLUS_COLOR` outset 0 → 36 px over 520 ms (stroke 2 → 0.6, alpha 0.9 → 0), 8 sparks as in Paint. Sheen starts at `80·(n−1) + 120` ms and runs 900 ms ease-in-out: band centre `x_c` moves from −50 px to `weeks·pitch + 50 + 0.4·pitch·6` px; for cell `(w, d)` with `x = (w + 0.5)·pitch + 0.4·pitch·d`, `white_mix + 0.3·max(0, 1 − |x − x_c| / 25)`.
- **Composition:** scale and alpha multiply, `white_mix` adds (clamped to 1), the newest entry's `fill` wins.
- **Replacement:** a new Paint/Erase/Adjust on a cell cancels the fill, scale, `Ink` and `Glint` parts of older single-cell entries on that cell and removes the cell from any running Cascade; their rings, sparks, fragments and labels finish on their own.
- **Cap:** a spawn when `len() == MAX_EFFECTS` first drops the oldest entry. Cascade, ClearAll and Celebration are one entry each.

- [ ] **Step 1: Write the failing tests in `cell_fx.rs`** (`t0 = Instant::now()`, `ms(n) = Duration::from_millis(n)`, `geo = FxGeometry { weeks: 53, pitch_px: 15.0, cell_px: 12.0 }`)
  - `paint_press_activates_then_settles`: after `spawn_paint(t0, (10,3), 0, 2, Press)`: `is_active(t0)`; `!is_active(t0 + ms(641))`; after `prune(t0 + ms(641))`, `is_empty()`.
  - `press_waves_neighbours_but_drag_does_not`: Press at `(10,3)` → `modifier(t0 + ms(100), (11,3), geo).scale > 1.0`; on a fresh pool, Drag at `(10,3)` → that modifier `== CellModifier::IDENTITY`.
  - `cap_drops_oldest`: 65 Drag spawns on `(i, 0)` → `len() == 64`; `modifier(t0 + ms(10), (0,0), geo) == IDENTITY`; `(64,0)` is not `IDENTITY`.
  - `reduced_motion_clears_and_blocks_spawns`: spawn, `set_reduced_motion(true)` → `is_empty()`; another spawn → `is_empty()`.
  - `new_paint_replaces_cell_fill`: Press `(5,2)` 0→2 at `t0`, Press `(5,2)` 2→4 at `t0 + ms(100)` → `modifier(t0 + ms(120), ..).fill == Some(HEATMAP_LEVELS[2])`; `shapes(t0 + ms(120), geo)` contains exactly one `Ink`.
  - `erase_shrinks_and_throws_four_fragments`: `spawn_erase(t0, (4,4), 3, 0)` → `modifier(t0, ..).scale` within 0.01 of 0.55; `shapes(t0 + ms(10), geo)` has 4 `Particle`s; none at `t0 + ms(541)`.
  - `clear_all_staggers_35ms_and_holds_old_colour`: three cells → at `t0 + ms(10)`, cell 0 `scale < 1.0`, cell 2 `fill == Some(HEATMAP_LEVELS[old_2])` and `scale == 1.0`.
  - `adjust_labels_signed_delta`: delta `+1` → a `Label` with text `"+1"` and colour `PLUS_COLOR`; delta `-1` → `"−1"`, `MINUS_COLOR`.
  - `cascade_delay_grows_with_week_plus_day`: `spawn_cascade(t0, 53)` → at `t0 + ms(50)`, `(0,0)` alpha > 0 and `(10,3)` alpha == 0; `!is_active(t0 + ms(58*11 + 301))`.
  - `paint_during_cascade_reveals_cell`: cascade at `t0`, Drag paint on `(40,5)` at `t0 + ms(10)` → `modifier(t0 + ms(20), (40,5), geo).alpha == 1.0`.
  - `celebration_starts_in_date_order`: `[((5,1),3), ((2,4),2)]` → at `t0 + ms(40)` first `white_mix > 0`, second `== 0`; at `t0 + ms(120)` second `> 0`; `live_kinds() == [Celebration]`.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop cell_fx::tests` — Expected: FAIL.
- [ ] **Step 3: Implement `cell_fx.rs`** with a private `XorShift32` (seed `0` maps to a fixed non-zero constant). Particle motion is closed-form from launch values (no per-frame integration), so `shapes(now)` is pure.
- [ ] **Step 4: Run** the filtered tests, then the workspace gate (temporary `#[allow(dead_code)]` on the module, removed in Task 8) — Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit** `git add crates/desktop/src/cell_fx.rs crates/desktop/src/main.rs && git commit -m "feat(desktop): add cell effect pool for heatmap motion"`

---

### Task 3: Heatmap draws effects, pending markers and paint origin

**Model:** `sonnet`

**Files:**
- Modify: `crates/desktop/src/widgets/heatmap.rs`
- Modify: `crates/desktop/src/app.rs` (only: `Message::HeatmapPaint(String, PaintOrigin)`, its handler pattern, the `HeatmapCanvas` literal, test call sites)

**Interfaces:**
- Consumes: Task 2 `CellFx`, `CellModifier`, `FxShape`, `FxGeometry`, `PaintOrigin`.
- Produces:

```rust
#[derive(Clone, Copy)]
pub struct FxView<'a> { pub fx: &'a CellFx, pub now: Instant }

// New / changed HeatmapCanvas fields:
pub fx: Option<FxView<'a>>,
pub pending_dates: &'a BTreeSet<String>,   // changes always come with a grid_revision bump
pub on_paint: Box<dyn Fn(String, PaintOrigin) -> Message + 'a>,

pub fn find_cell_coords(grid: &CalendarGrid, date: &str) -> Option<(usize, usize)>; // now a pub free fn

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellMarker { None, Draft, Pending }
pub fn cell_marker(cell: &CalendarCell, pending: bool) -> CellMarker; // draft wins; Pending only in range

/// Applies a modifier to a cell's base colour and rect (scale about the rect centre).
pub fn apply_modifier(base: Color, rect: Rectangle, m: CellModifier) -> (Color, Rectangle);
pub fn grid_is_live(fx: Option<FxView<'_>>) -> bool; // Some and fx.is_active(now)
```

- Origins: press → `Press` (`heatmap.rs:283`), drag → `Drag` (`:335`), keyboard → `Keyboard` (`:424`).
- `draw`: when `grid_is_live`, draw the grid into a fresh frame every call with `modifier(now, (w, d), geo)` applied per in-range cell (labels unchanged); otherwise use `grid_cache` exactly as today. Overlay layer unchanged. A third fresh frame draws `shapes(now, geo)` only when live. `geo` comes from `compute_heatmap_layout` (`pitch_px = layout.pitch()`, `cell_px = layout.cell_size`).
- Pending marker (cached grid and live grid alike): 1 px `ACCENT_GREEN` border instead of `BORDER`, and a hollow circle (radius 1.8, stroke 1.0, `ACCENT_GREEN`) where the draft dot sits.
- Glint and gradients: builder's choice of iced API (`Frame::with_clip` per cell is fine).

- [ ] **Step 1: Write the failing tests in `heatmap.rs`**
  - `press_drag_and_keyboard_report_paint_origin`: with the existing event helpers, a left press on an editable cell emits `TestMsg::Paint(date, PaintOrigin::Press)`; moving onto the next cell while held emits `Paint(next, PaintOrigin::Drag)`; focus + `Space` emits `Paint(date, PaintOrigin::Keyboard)`.
  - `cell_marker_prefers_draft_and_needs_range`: planned > 0 + pending → `Draft`; planned 0 + pending → `Pending`; out-of-range + pending → `None`.
  - `apply_modifier_scales_whitens_and_overrides`: rect `(10,10,12,12)`, `scale 1.5` → `(7,7,18,18)`; `white_mix 0.5` on black → `(0.5,0.5,0.5)`; `fill Some(c)` replaces base; `alpha 0.5` halves `a`.
  - `grid_live_only_while_effects_run`: `None` → false; empty pool → false; after `spawn_paint` → true at spawn time, false at +700 ms.
  - Update existing tests' `on_paint` to `Box::new(TestMsg::Paint)` with the new `Paint(String, PaintOrigin)` variant.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop widgets::heatmap::tests` — Expected: FAIL.
- [ ] **Step 3: Implement** the heatmap changes; in `app.rs` pass `fx: None` and an empty `BTreeSet` field on `App` (`pending_dates: BTreeSet<String>`, initialised empty) for now, and match `HeatmapPaint(date, _origin)`.
- [ ] **Step 4: Run** filtered tests, then the workspace gate — Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit** `git add crates/desktop/src/widgets/heatmap.rs crates/desktop/src/app.rs && git commit -m "feat(desktop): draw cell effects, pending markers and paint origin in heatmap"`

---

### Task 4: Next-action CTA in the paint toolbar

**Model:** `haiku`

**Files:**
- Modify: `crates/desktop/src/views/paint_toolbar.rs`
- Modify: `crates/desktop/src/app.rs` (`paint_toolbar(...)` call site only)

**Interfaces:**
- Consumes: P1-T3 `PaintToolbarProps` (`planned_commit_total`, `on_proceed_to_commits`), `can_push_now` from `views/steps/step_push.rs`.
- Produces:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextAction { CreateCommits(u32), GoToPush(u32), Hint }

pub fn next_action(planned_commit_total: u32, ahead_count: u32, can_push: bool) -> NextAction;
// planned > 0 → CreateCommits(planned); else ahead > 0 && can_push → GoToPush(ahead); else Hint.

pub fn next_action_label(action: &NextAction) -> String;
// CreateCommits(n) → "Tiếp tục: Tạo {n} commit →"; GoToPush(n) → "Tiếp tục: Push {n} commit →";
// Hint → "Kéo trên biểu đồ để tô · chuột phải để xóa"

// PaintToolbarProps gains:
pub next_action: NextAction,
pub on_go_to_push: Message,
```

- Right side: `CreateCommits` → hold `Xóa draft` + green button (`on_proceed_to_commits`); `GoToPush` → green button only (`on_go_to_push`), no `Xóa draft`; `Hint` → muted 12 px text. `proceed_cta_label` is replaced by `next_action_label`.
- App passes `next_action(self.heatmap_grid.total_planned, ahead, can_push_now(self.repo_status.as_ref(), self.status_unconfirmed))` with `ahead = repo_status.ahead_count` (0 when none) and `on_go_to_push: Message::SelectStep(StepId::Push)`.

- [ ] **Step 1: Write the failing tests** — `next_action_prefers_draft_then_push_then_hint`: `(4,2,true)` → `CreateCommits(4)`; `(0,2,true)` → `GoToPush(2)`; `(0,2,false)` → `Hint`; `(0,0,true)` → `Hint`; labels as above. `toolbar_emits_go_to_push_for_push_action`: `overlay_harness::click_each` over the right half with `GoToPush(3)` emits `TestMsg::GoToPush` and never `TestMsg::Proceed`. Replace `proceed_cta_label_only_present_when_draft_non_empty`.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop views::paint_toolbar::tests` — Expected: FAIL.
- [ ] **Step 3: Implement** the enum, functions, props and rendering; update the call site.
- [ ] **Step 4: Run** filtered tests, then the workspace gate — Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit** `git add crates/desktop/src/views/paint_toolbar.rs crates/desktop/src/app.rs && git commit -m "feat(desktop): context-aware next action in paint toolbar"`

---

### Task 5: Staggered step transition ("So le từng dòng")

**Model:** `sonnet`

**Files:**
- Modify: `crates/desktop/src/anim.rs`
- Modify: `crates/desktop/src/views/steps/mod.rs`, `step_sync.rs`, `step_repo.rs`, `step_paint.rs`, `step_commits.rs`, `step_push.rs`
- Modify: `crates/desktop/src/app.rs` (`view_stage_card`, tests that read `stage_slide`)

**Interfaces (Produces):**

```rust
// anim.rs — replaces `stage_slide` and `stage_slide_offset_px()`
pub const STAGE_BLOCK_SLIDE_PX: f32 = 18.0;
pub const STAGE_BLOCK_SECS: f32 = 0.26;
pub const STAGE_BLOCK_STAGGER_SECS: f32 = 0.045;
pub const STAGE_MAX_BLOCKS: usize = 8;               // blocks ≥ 7 share block 7's delay
pub stage_elapsed: Option<f32>,                       // None when settled
pub stage_sign: f32,                                  // Forward +1 (enters from the right), Backward −1
impl AnimState {
    pub fn is_stage_staggering(&self) -> bool;
    pub fn stage_block_offset_px(&self, block: usize) -> f32; // sign·18·(1 − easeOut(p)), p = clamp((elapsed − 0.045·min(block,7)) / 0.26)
    pub fn stage_block_alpha(&self, block: usize) -> f32;     // easeOut(p); 1.0 when settled
}

// views/steps/mod.rs
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stagger { offsets: [f32; STAGE_MAX_BLOCKS], alphas: [f32; STAGE_MAX_BLOCKS] }
impl Stagger {
    pub fn from_anim(anim: &AnimState) -> Self;
    pub fn settled() -> Self;
    pub fn alpha(&self, block: usize) -> f32;
    pub fn block<'a, M: 'a>(&self, block: usize, content: impl Into<Element<'a, M>>) -> Element<'a, M>;
    // wraps content in a container with left padding = offset (or right padding = −offset)
}
```

- `start_stage_transition` sets `stage_elapsed = Some(0.0)` and the sign (Reduced Motion: `None`); `tick` advances it and sets `None` once `elapsed ≥ 0.26 + 0.045·7`; `is_active()` includes it; `snap_all` clears it. The ring spring is unchanged.
- Every step props struct gains `pub stagger: Stagger`. Block 0 is the step title (its text colour is scaled by `stagger.alpha(0)`); each top-level `content.push(...)` after it is the next block, wrapped with `stagger.block(i, ..)`. Other blocks move without alpha.
- `view_stage_card` drops the whole-card slide padding and passes `Stagger::from_anim(&self.anim)`.

- [ ] **Step 1: Write the failing tests in `anim.rs`** — replace `stage_transition_converges_and_settles_to_idle` with `stage_blocks_stagger_then_settle`: Forward, one tick of 16 ms → `0 < offset(0) < offset(1) <= 18.0`; tick to 0.6 s → all offsets `0.0`, `!is_active()`. `stage_blocks_backward_are_negative`: Backward → `offset(0) < 0`. In the reduced-motion test: `start_stage_transition` → `!is_stage_staggering()` and `offset(0) == 0.0`. In `app.rs`, assertions on `anim.stage_slide != 0.0` become `anim.is_stage_staggering()`.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop anim::tests` — Expected: FAIL.
- [ ] **Step 3: Implement** the anim fields and methods, `Stagger`, the step wrapping and the stage card change.
- [ ] **Step 4: Run** the workspace gate — Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit** `git add crates/desktop/src/anim.rs crates/desktop/src/views/steps crates/desktop/src/app.rs && git commit -m "feat(desktop): staggered per-block step transitions"`

---

### Task 6: Push from Step 4, action-first Step 5, after-push copy

**Model:** `sonnet`

**Files:**
- Modify: `crates/desktop/src/views/steps/step_commits.rs`, `crates/desktop/src/views/steps/step_push.rs`
- Modify: `crates/desktop/src/app.rs` (both props call sites + tests)

**Interfaces (Produces):**

```rust
// step_push.rs
pub fn passed_check_count(status: Option<&RepoStatus>, just_pushed: bool) -> usize; // PushCheckState::Ok rows
pub fn checklist_title(passed: usize) -> String;      // "Kiểm tra an toàn 4 lớp · {passed}/4 đạt"
pub fn push_ready_line(ahead_count: u32, branch: Option<&str>) -> String;
// Some(b) → "{n} commit sẵn sàng push lên origin/{b}"; None → "{n} commit sẵn sàng push lên origin"

// step_commits.rs
pub fn commits_waiting_banner(
    ahead_count: u32, created_this_session: Option<u32>, passed_checks: usize, preview_showing: bool,
) -> Option<(String, String)>;
// None when ahead_count == 0 || preview_showing.
// title: Some(n) → "Đã tạo +{n} commit cục bộ"; None → "{ahead_count} commit cục bộ chưa push"
// detail: "{ahead_count} commit đang chờ push · {passed}/4 lớp an toàn đạt · không dùng force"

// StepCommitsProps gains:
pub ahead_count: u32,
pub created_this_session: Option<u32>,   // app: last_created_batch.map(|b| b.commit_count)
pub passed_checks: usize,
pub can_push: bool,                      // app: can_push_now(repo_status, status_unconfirmed)
pub action_hold: &'a HoldConfirmState,
pub on_action_hold_start: Message,
pub on_action_hold_cancel: Message,
```

- Step 4 banner: green card (same style as `Push hoàn tất`) with the title (`ACCENT_GREEN` 13 px), the detail (12 px), a quiet `Xem chi tiết` text button → `on_select_step(StepId::Push)`, and `hold_confirm_button` (`"Giữ để Push"` / `"Đang xác nhận Push…"`, `HoldTone::Primary`, disabled when `busy || !can_push`, width 165). The undo hold stays where it is.
- Step 5 order: title; action row first (`push_ready_line` when `ahead_count > 0 && !just_pushed`, else the existing `Đẩy commit lên remote origin` copy) with the hold button; then the checklist card titled `checklist_title(passed)`; then the existing warnings; then the `Push hoàn tất` block, which adds the 12 px muted line `GitHub có thể mất vài phút để cập nhật biểu đồ contribution.` and renames its button to `Làm mới biểu đồ` (still `on_refetch_after_push`).

- [ ] **Step 1: Write the failing tests**
  - `step_push`: `push_ready_line_names_branch` (`(3, Some("main"))` → `"3 commit sẵn sàng push lên origin/main"`, `(3, None)` → `"3 commit sẵn sàng push lên origin"`); `passed_check_count_counts_ok_rows` (use `status_with` so exactly 4 rows are `Ok`, then a dirty tree → 3); `checklist_title(3) == "Kiểm tra an toàn 4 lớp · 3/4 đạt"`.
  - `step_commits`: `commits_waiting_banner_states`: `(0, Some(3), 4, false)` → `None`; `(5, Some(3), 4, false)` → `("Đã tạo +3 commit cục bộ", "5 commit đang chờ push · 4/4 lớp an toàn đạt · không dùng force")`; `(5, None, 3, false)` → title `"5 commit cục bộ chưa push"`; `(5, Some(3), 4, true)` → `None`.
  - `app.rs`: `step4_hold_push_starts_push_when_allowed` (Step Commits, ahead 2, clean repo with remote → `ActionHoldStart`, `AnimationTick(now + 1.2 s)` → `running_activity() == Some(ActivityKind::Push)`); `step4_hold_push_blocked_when_status_unconfirmed` (same with `status_unconfirmed = true` → no Push activity).
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop views::steps` — Expected: FAIL.
- [ ] **Step 3: Implement** functions, props, layouts and call sites.
- [ ] **Step 4: Run** the workspace gate — Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit** `git add crates/desktop/src/views/steps crates/desktop/src/app.rs && git commit -m "feat(desktop): push from step 4 and action-first step 5"`

---

### Task 7: Wire pending-push data into the app

**Model:** `sonnet`

**Files:**
- Modify: `crates/desktop/src/app.rs`
- Modify: `crates/desktop/src/pending.rs` (drop the temporary `#[allow(dead_code)]`)

**Interfaces:**
- Consumes: Task 1 `PendingPush`; Task 3 `pending_dates` field on `HeatmapCanvas`.
- Produces on `App`: `pub pending_push: PendingPush`, `pub pending_dates: BTreeSet<String>` (refreshed in `rebuild_heatmap_grid`), `pub executing_counts: BTreeMap<String, u32>` (replaces `executing_dates`), `fn effective_locked_dates(&self) -> BTreeSet<String>`, and `PushCompleted(Ok)` exposes the moved dates to Task 8 through `fn on_push_success_pending(&mut self) -> Vec<String>`.

Changes:
1. `ExecuteCommits` start: `executing_counts` counts planned commits per date. `ExecuteCommitsCompleted(Ok)`: `pending_push.record_batch(&resp.batch.id, executing_counts)` before the draft `retain`; `Err` records nothing.
2. `UndoCommitsCompleted(Ok)`: `pending_push.undo_batch(&resp.undone_batch.id)`, then `rebuild_heatmap_grid()`.
3. `apply_config_and_status`, inside `if !same_repo_path(..)`: `pending_push.clear()`; make sure the grid is rebuilt afterwards.
4. `PushCompleted(Ok)`: `on_push_success_pending()` = `pending_push.mark_pushed(raw)` (raw = `current_lock().matched_sync` days, empty when none) then `rebuild_heatmap_grid()`; `Err` leaves `pending_push` untouched.
5. `SyncCompleted(Ok)`: `pending_push.reconcile(&resp.days)` before `rebuild_heatmap_grid()`.
6. `rebuild_heatmap_grid`: `raw` = matched sync days → `(merged, changed) = pending_push.merge_into(&raw)`; build once, `scale = LevelScale::from_grid(&grid)`, set `level = scale.level_for(count)` for `changed`, build again; `self.fetched_days = merged` (so Auto-fill sees pending days too); `self.pending_dates = pending_push.pending_dates()`.
7. `effective_locked_dates()` = `current_lock().locked_dates` plus `pending_push.shaded_dates()` when `only_empty_cells`; use it at all six `&lock.locked_dates` sites (`app.rs:685, 893, 1153, 1745, 2266, 2287`).
8. Heatmap header: a green `Chờ push {N}` badge (`ACCENT_GREEN` text on `ACCENT_GREEN.scale_alpha(0.14)`, radius 6) next to the draft badge when `N = pending_total_between(range_start, range_end) > 0`.

- [ ] **Step 1: Write the failing tests in `app.rs`**
  - `execute_records_pending_per_batch_and_lands_on_push`: execute Ok for 3 commits on `d` → `pending_push.pending_counts() == {d: 3}`, `selected_step_id == StepId::Push`, grid cell `d` has `existing_count == fetched + 3` and `planned_count == 0`.
  - `undo_removes_only_undone_batch`: two batches `b1` `{d1}` and `b2` `{d2}` → undo response for `b2` → only `d1` pending.
  - `repo_change_clears_pending`.
  - `pending_day_is_locked_when_only_empty_cells`: with pending on `d` and `only_empty_cells`, the grid cell is `locked`; a draft already on `d` is not in `current_preview_input_key()` entries.
  - `push_success_keeps_counts_until_sync_catches_up`: fetched `d: 4`, pending `d: 3` → push Ok → cell `existing_count == 7`, `pending_dates` empty; `SyncCompleted` with `d: 7` → `pending_push.is_empty()`.
  - `push_success_on_other_year_moves_all_pending` (Review Focus 3): pending on a 2025 date while viewing 2026 → push Ok returns that date and `pending_push.pending_dates()` is empty.
  - `execute_failure_records_no_pending` (Review Focus 5).
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop app::tests` — Expected: FAIL.
- [ ] **Step 3: Implement** changes 1–8.
- [ ] **Step 4: Run** the workspace gate — Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit** `git add crates/desktop/src/app.rs crates/desktop/src/pending.rs && git commit -m "feat(desktop): keep created-but-unpushed commits visible on the heatmap"`

---

### Task 8: Wire cell effects into the app

**Model:** `sonnet`

**Files:**
- Modify: `crates/desktop/src/app.rs`
- Modify: `crates/desktop/src/cell_fx.rs` (drop the temporary `#[allow(dead_code)]` if still present)

**Interfaces:**
- Consumes: Task 2 `CellFx` API, Task 3 `FxView` / `find_cell_coords` / `HeatmapPaint(String, PaintOrigin)`, Task 7 `on_push_success_pending()`.
- Produces on `App`: `pub cell_fx: CellFx` (`CellFx::new(0x9E37_79B9)`), `pub fx_now: Instant`, `pub cascade_pending_year: Option<YearOption>`.

Changes (every spawn uses `let now = Instant::now(); self.fx_now = now;`; levels are `display_level` read from `heatmap_grid` before and after `rebuild_heatmap_grid()`; nothing spawns when the cell is not in the visible grid or nothing changed):
1. `AnimationTick(now)`: `self.fx_now = now; self.cell_fx.prune(now);`. `needs_animation_frames()` adds `|| !self.cell_fx.is_empty()`. `ToggleReducedMotion` calls `cell_fx.set_reduced_motion(self.anim.reduced_motion)`.
2. `HeatmapPaint(date, origin)` → `spawn_paint`; `HeatmapErase` → `spawn_erase`; `HeatmapAdjustCell(date, delta)` → `spawn_adjust`.
3. Clear-draft completion (`AnimationTick`, `clear_draft_hold.advance`): collect `(cell, old_level)` for visible cells with `planned_count > 0` in date order before the `retain`, rebuild, read `new_level`, `spawn_clear_all`.
4. Cascade: `SelectYear` that starts a refetch (or sets `year_refetch_pending`) sets `cascade_pending_year = Some(self.year_option)`; a `SelectYear` that does not refetch spawns `spawn_cascade(now, heatmap_grid.weeks.len())` right after the rebuild. `SyncCompleted(Ok(resp))` spawns and clears the flag only when `cascade_pending_year == Some(self.year_option)` and `resp.year == self.year_option.as_api_string()`; `SyncCompleted(Err)` clears the flag. In `maybe_settle_startup`, at the moment the boot splash is dismissed (P1-T6), spawn one cascade if `sync_result.is_some()`.
5. `PushCompleted(Ok)`: dates from `on_push_success_pending()` → visible cells in date order with their new level → `spawn_celebration`. `Err` spawns nothing.
6. `HeatmapCanvas` gets `fx: Some(FxView { fx: &self.cell_fx, now: self.fx_now })`.

- [ ] **Step 1: Write the failing tests in `app.rs`**
  - `paint_spawns_effect_then_frames_stop`: paint → `!cell_fx.is_empty()` and `needs_animation_frames()`; `AnimationTick(now + 2 s)` → `!needs_animation_frames()`.
  - `reduced_motion_paint_spawns_nothing`.
  - `select_year_without_refetch_cascades_now` (PAT mode) → `cell_fx.live_kinds() == [Cascade]`.
  - `select_year_refetch_cascades_on_matching_sync_only`: `SyncCompleted` for the previous year → no Cascade; for the selected year → Cascade.
  - `sync_error_clears_cascade_flag` (Review Focus 4): `SelectYear` → `SyncCompleted(Err)` → `cascade_pending_year == None`; a later `SubmitFetch` + `SyncCompleted(Ok)` spawns no Cascade.
  - `push_success_celebrates_visible_pushed_days`: pending on two visible dates → push Ok → `live_kinds()` contains `Celebration`.
  - `push_failure_keeps_pending_and_spawns_nothing` (Review Focus 2).
  - `clear_draft_shatters_visible_cells` → `live_kinds()` contains `ClearAll`.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop app::tests` — Expected: FAIL.
- [ ] **Step 3: Implement** changes 1–6.
- [ ] **Step 4: Run** the workspace gate — Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit** `git add crates/desktop/src/app.rs crates/desktop/src/cell_fx.rs && git commit -m "feat(desktop): play cell effects on paint, erase, year switch and push"`

---

### Task 9: Final verification

**Model:** `haiku`

- [ ] **Step 1:** `cargo test --workspace` → report the exact pass count and 0 failures; `cargo clippy --workspace --all-targets -- -D warnings` → 0 warnings; `cargo build --release -p git-canvas-desktop` → succeeds.
- [ ] **Step 2:** `git diff --name-only main` lists only `docs/**` and `crates/desktop/**`; `git -C contribution-repo status --short` is empty.
- [ ] **Step 3:** `grep -n "allow(dead_code)" crates/desktop/src/cell_fx.rs crates/desktop/src/pending.rs` returns nothing.
- [ ] **Step 4:** Report; do not push. Visual timing is checked by hand by the user in the built app (`cargo run -p git-canvas-desktop --release`).
