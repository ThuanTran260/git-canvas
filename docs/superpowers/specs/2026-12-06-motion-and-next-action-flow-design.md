# Design Doc: Heatmap Motion, Step Transitions & Next-Action Flow

**Date:** 2026-12-06
**Status:** Effects picked by the user in the Effects Lab prototype; flow fix and engine choices are the agent's calls (marked below).
**Builds on:** `docs/superpowers/specs/2026-12-05-minimalist-loading-drawer-ui-design.md` and its plan. This work runs after that plan.
**Prototype:** Design canvas `https://claude.ai/artifact/TzCDVbdottSrDrAYqEJNn9`, artboards 1 (Workspace, flow), 8 (Effects Lab, motion). The prototype is a reference for look and timing, not code to port.

---

## 1. Intent & Why

The user wants the app to feel alive: "chức năng ít nên bù trừ vào đó là hiệu ứng phải chỉn chu và phức tạp để app không bị nhàm chán". Motion is a deliberate product feature here, not decoration to minimize. The contribution cell is the centre of attention: every paint, erase and adjust should feel crafted.

Second, the user hit a dead end in the prototype: after creating commits in Step 4 there was no way to push without first navigating to Step 5. The flow must always offer the next action in place.

## 2. Goals, Non-Goals, Anti-Goals

**Goals**
- Layered per-cell effects on paint, erase, Shift+wheel adjust, year switch and push success, matching the Effects Lab choices.
- Staggered step transitions in the stage card.
- One obvious next action at every point: draft → create commits → push, without hunting for the step.
- The heatmap keeps showing commits that exist locally but are not pushed yet.

**Non-Goals**
- No change to `crates/core/**` behaviour, git/GitHub logic, or the 4-layer push safety rules.
- No auto-push. No merging of Steps 4 and 5 in the core workflow.
- No sound, no new crates for randomness or animation.

**Anti-Goals (a failure even if it "works")**
- Painting feels laggy, or a fast drag turns into visual noise.
- Any idle CPU/GPU use: `App::needs_animation_frames()` must return `false` once every effect settles.
- A draft cell, a "created, not pushed" cell and a pushed cell look the same.
- Push can happen without the existing hold-to-confirm.
- Reduced Motion still animates anything.

## 3. Constraints

- `iced 0.14`. The heatmap is a `canvas::Program` (`crates/desktop/src/widgets/heatmap.rs`) with a cached grid layer and a cached overlay layer. Inside a canvas anything can be drawn: scale, rings, particles, gradients, per-shape alpha. Outside a canvas, iced widgets can only be offset (padding/translation) and recoloured; there is no blur and no whole-subtree opacity.
- Existing motion lives in `AnimState` (`crates/desktop/src/anim.rs`): ring spring, `stage_slide` (24 px, 0.22 s), counters, push glow, spinner. Frame subscriptions are attached only while `needs_animation_frames()` is true.
- Reduced Motion snaps every transition to its end state; spinners slow to a 6 s period.
- Every overlay keeps `opaque(...)` isolation; `HoldConfirmButton` guards clear-draft, undo and push.
- Task gates stay: `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` green after every task; build with `CARGO_BUILD_JOBS=4`.

## 4. Approaches Considered

**Motion engine (agent's call)**
1. **Chosen — pure effect pool + live grid while active.** New module `crates/desktop/src/cell_fx.rs` owns a capped pool of timed effects and answers "how should cell (w, d) look now" plus "which extra shapes to draw". While the pool is active the heatmap draws the grid without cache and applies per-cell modifiers; when idle it returns to the cached grid. Pure logic is unit-testable with injected time; drawing 371 rounded rects per frame is cheap and only happens while something moves.
2. Rejected — keep the cached grid and draw effects on top. Shrinking or shattering a cell would leave the cached full-size cell visible underneath.
3. Rejected — iced widgets per cell. Too heavy, and widgets cannot scale or rotate.

**Next-action flow (agent's call)**
1. **Chosen — context-aware CTA + inline push + pending-push markers** (Section 6).
2. Rejected — merge Steps 4 and 5 into one stage: needs `crates/core` workflow changes, which are out of scope.
3. Rejected — auto-push right after creating commits: push must stay an explicit hold.

## 5. Motion Decisions

Picked by the user in the Effects Lab: **Paint = "Kết hợp"**, **Erase = "Vỡ vụn"**, **Year switch = "Chéo"**, **Step transition = "So le từng dòng"**. The push celebration and the ±1 label were shown in the lab and accepted ("animation vậy là được"). Times are effect-time milliseconds; all easing is cubic ease-out unless stated.

**Paint, single press or keyboard (Kết hợp)**
- Ink fill: the cell keeps its old colour while a square of the new level colour grows from the centre, `easeOutBack` over 260 ms, corner radius morphing from round to the cell radius. Clamp overshoot to 1.08 × cell.
- Glint: from 200 ms to 440 ms a diagonal white highlight (linear gradient, peak alpha 0.6, 135°) sweeps across the cell.
- Halo: two 1 px rings in the level's light colour at cell+5 px and cell+10 px, growing by 4–6 px, alpha 0.45/0.22 fading to 0 over 460 ms.
- Ripple ring: one ring from cell+2 px growing by 32 px over 460 ms, stroke 2.8 px → 0.6 px, alpha 0.95 fading to 0, corner radius 3.5 → 8.5 px.
- Neighbour wave: cells within Euclidean distance 3.2 (in cell units) bump in scale by `1 + 0.16·k` and mix toward white by `0.2·k`, where `k = sin(π·t'/240)·(1 − d/4)` and `t' = t − 45·d`.
- Sparks: 5 square particles (2.6–4.4 px) in the level's light colours and `TEXT_PRIMARY`, launched evenly around the cell with ±0.4 rad jitter at 90–170 px/s, exponential drag (τ = 0.16 s), gravity 240 px/s², spin 240–540 °/s, fading out (ease-in) over 640 ms.
- Settle bump: scale `1 + 0.08·sin(π·p)` from 200 ms to 420 ms.
- Light colours per level: `#8b949e`, `#2ea043`, `#3fb950`, `#56d364`, `#7ee787`.

**Paint while dragging (agent's call: the lab's "rút gọn khi kéo" default)**
- Only "Nảy": press to 0.8 × in 50 ms, then a damped spring `1 − 0.2·e^(−u/150)·cos(2πu/240)` (≈ 9% overshoot, settled by 640 ms), plus a 160 ms colour cross-fade starting at 40 ms.
- The heatmap must tell the app whether a paint came from the initial press, a drag, or the keyboard.

**Erase (Vỡ vụn)**
- The cell shows its new (lower) colour at once and grows from 0.55 × to 1 × over 300 ms.
- Four quarter fragments of the old colour (size cell/2 − 0.5) start at the quarter centres and fly outward (±40–80 px/s horizontally, −60…−90 px/s upward bias), gravity 300 px/s², spin ±140–320 °/s, shrinking 30% and fading out (ease-in) over 540 ms.
- "Xóa draft" (clear all) erases cells in date order with a 35 ms stagger.

**Shift + wheel adjust**
- Colour cross-fade 180 ms, scale bump `1 + 0.12·sin(π·p)` over 220 ms.
- A mono `+1` (`#7ee787`) or `−1` (`#ff7b72`) label floats up 16 px above the cell over 650 ms: fade in during the first 15%, fade out (ease-in) after.

**Year switch (Chéo)**
- When the new year's grid is ready, every cell appears with delay `(week + day) × 11 ms`: scale `0.3 → 1` with `easeOutBack`, alpha `0 → 1`, 300 ms each.
- Runs when the visible year's data finishes loading (after the heatmap loading overlay disappears), not on every grid rebuild.
- Trigger points (agent's call, after the builder check): (a) `SelectYear` that starts a refetch → cascade on that fetch's `SyncCompleted(Ok)` for the selected year; (b) `SelectYear` that does not refetch (PAT mode, or no `sync_result` yet) → cascade right after the grid rebuild; (c) once at boot, when the splash starts dismissing and a grid with data exists, as the entrance reveal. It does not run for the Step 2 manual Fetch, `RefetchAfterPush`, or any other rebuild. Track it with a `cascade_pending_year: Option<YearOption>` style flag set by `SelectYear` and consumed by the matching sync result.

**Push success celebration**
- For the pushed days (Section 6), in date order with an 80 ms stagger: white flash (0.7 → 0 over 220 ms), scale bump 0.2 over 280 ms, a ring in `#7ee787` growing by 36 px over 520 ms, and 8 sparks.
- After the last cell plus 120 ms, a sheen sweeps left to right over 900 ms (ease-in-out): a band 50 px wide, slanted 0.4 × pitch per row, mixing up to 30% white.
- The existing success toast and push glow stay.

**Step transition (So le từng dòng)**
- The stage card's title and each top-level block enter with their own horizontal offset `±18 px → 0` over 260 ms, staggered 45 ms per block, direction from `session.direction`.
- Where a block's colours are under our control (title, plain text rows), fade alpha `0 → 1` with the same curve; otherwise offset only (iced has no subtree opacity).
- The timeline ring keeps its existing spring.

**Engine rules (agent's calls)**
- At most 64 live effects; spawning past the cap drops the oldest.
- A new paint/erase on a cell replaces that cell's running fill/scale effects; rings, sparks, fragments and labels finish on their own.
- Randomness from a tiny local xorshift seeded per spawn; no new crates.
- Enabling Reduced Motion clears all running effects. With Reduced Motion on, spawns are no-ops and every change is instant.

## 6. Next-Action Flow (agent's calls, shown in prototype artboard 1)

**One CTA spot.** The right side of the paint toolbar always shows the next action:
- Draft for the visible year > 0: `Tiếp tục: Tạo N commit →` (from the 2026-12-05 plan) plus hold-to-clear `Xóa draft`.
- No draft, `ahead_count > 0` and the repo can push: `Tiếp tục: Push N commit →`. It jumps to Step 5 and does not push.
- Otherwise: the muted hint `Kéo trên biểu đồ để tô · chuột phải để xóa`.
Expose this as a pure function so it can be unit-tested.

**After creating commits.** Keep today's auto-advance to Step 5 (`advance_after_execute`), now with the staggered transition. Step 5 leads with the action: a row reading `{N} commit sẵn sàng push lên origin/{branch}` with the existing hold-to-push button on the right, then `Kiểm tra an toàn 4 lớp · {passed}/4 đạt` and the checklist below.

**Step 4 when commits are waiting.** If the user is on Step 4 and `ahead_count > 0` with no preview showing, show a success block: `Đã tạo +N commit cục bộ` (or `N commit cục bộ chưa push` when this session did not create them), `{ahead} commit đang chờ push · {passed}/4 lớp an toàn đạt · không dùng force`, a quiet `Xem chi tiết` link to Step 5, and the hold-to-push button. It uses the same `action_hold` and the same `can_push_now` guard as Step 5; the undo hold stays available.

**Pending-push cells.** When commits are created, the desktop app records the executed days and counts (`pending_push_days`, desktop-only, not persisted). Those cells keep their colour on the heatmap with a green 1 px border and a hollow green ring marker in the top-right corner, unlike drafts (blue border, filled blue dot). The heatmap header shows a green `Chờ push N` badge next to the blue `Nháp +N` badge. The map is cleared by a successful undo, by changing the bound repo, and by a successful push (which first starts the celebration on those days).

**Pending and pushed data model (agent's calls, after the builder check).** Grounded in `core/src/calendar.rs:212-303` (`build_calendar_grid` takes `fetched_days`, quartile levels over existing + planned, `only_empty_cells` locks `existing_count > 0`) and `ExecuteResponse.batch.id` / `UndoResponse.undone_batch.id` (`core/src/models.rs:129-139`).
- **Store per batch.** `pending_push_days` holds one entry per executed batch id: `batch_id → BTreeMap<date, count>` built from the executed draft counts. A successful undo removes only `undone_batch.id` (an id not in the map, e.g. from an earlier session, removes nothing). Repo change clears all. Commits created in earlier app sessions get no markers; that is accepted.
- **Merge into the existing side.** Before calling `build_calendar_grid`, the desktop builds a display copy of `fetched_days` where each pending day's `count` is raised by its pending total and its `level` is recomputed from the merged counts. The quartile helpers in `calendar.rs` are private, so do it in two passes with public API only: build the grid from the merged counts, take `LevelScale::from_grid(&grid)`, set each merged day's `level = scale.level_for(count)`, then build again (core itself is not changed). So pending commits behave exactly like real contributions: they shift the quartile thresholds (that is how GitHub will show them), count as non-empty for `Chỉ tô ô trống` (locked), feed the exceeds-max warning, and can be painted over with more draft when `Chỉ tô ô trống` is off (draft clamps to `MAX_PLANNED_COUNT` as today). The core preview still sees only sync data; that is fine because locking happens on the desktop side.
- **Counts.** `Nháp +N` and the create CTA use the draft total only. `Chờ push N` uses the sum of pending counts for the visible year. The push CTA and the Step 4/5 push rows use `ahead_count`, because that is exactly what a push sends (it may include other years or earlier sessions).
- **Only-empty lock.** When `Chỉ tô ô trống` is on, pending and pushed-awaiting dates are added to the core's `locked_dates` before `visible_plan_from`, so a draft left on such a day is neither drawn nor sent to preview.
- **Pushed, waiting for GitHub.** A successful push moves every pending day into `pushed_awaiting_sync: BTreeMap<date, (baseline_fetched, added)>`, then starts the celebration. Those days display `max(current_fetched, baseline_fetched + added)` with no marker, so they look like normal contributions (distinct from draft and pending) and do not drop colour while GitHub catches up. After each successful sync, an entry is removed once the fetched count reaches `baseline_fetched + added`. Repo change clears it; it is not persisted.

**After push.** Step 5 shows `Push hoàn tất`, the line `GitHub có thể mất vài phút để cập nhật biểu đồ contribution.` and a `Làm mới biểu đồ` button wired to the existing `RefetchAfterPush`.

## 7. Architecture Summary

- `crates/desktop/src/cell_fx.rs` (new, pure): effect pool, spawn API (paint press/drag, erase, clear-all stagger, adjust, cascade, celebrate + sheen), `tick`/prune, `is_active`, per-cell modifiers (scale, white mix, alpha, fill override) and extra shapes (rings, ink squares, glints, sparks, fragments, labels). Time is injected.
- `crates/desktop/src/widgets/heatmap.rs`: takes a reference to the effect state; draws the grid uncached with modifiers while effects are active, cached otherwise; draws effect shapes in a third layer; draws pending-push markers; reports paint origin.
- `crates/desktop/src/anim.rs`: staggered stage offsets per block (and alpha where used).
- `crates/desktop/src/app.rs`: owns the effect pool, spawns from paint/erase/adjust/year-ready/push-success handlers, records and clears `pending_push_days`, feeds `needs_animation_frames()`, wires the CTA, Step 4 inline push and Step 5 layout.
- `crates/desktop/src/views/paint_toolbar.rs`, `views/steps/step_commits.rs`, `views/steps/step_push.rs`: CTA states, Step 4 success block, Step 5 action-first layout.

## 8. Testing

- `cell_fx`: spawn makes the pool active and it is idle after the longest duration; the cap drops the oldest; Reduced Motion spawns nothing; diagonal cascade delays increase with `week + day`; celebration starts cells in date order; a new paint on a cell replaces its fill effect.
- App: executing commits records pending days per batch and lands on Step 5; undo removes only the undone batch, repo change clears all; pending days count as existing in the grid (levels, `Chỉ tô ô trống` lock); pushed days keep their merged count until a sync catches up; year cascade fires for the three trigger points and not for Step 2 Fetch or `RefetchAfterPush`; push success clears them and spawns the celebration; the CTA function returns create / push / hint for the three states; `needs_animation_frames()` is `false` after every effect settles; Step 4 inline push is blocked by the same guard as Step 5.
- Visual timing is checked by hand in the built app.

## 9. Left to the Builder

- Exact iced APIs for gradients and per-shape alpha inside the canvas.
- Whether stage blocks fade alpha or only slide, per block.
- How the heatmap reports paint origin (message variant or extra argument).
- Small spacing and size tuning to match the prototype on a real window.
