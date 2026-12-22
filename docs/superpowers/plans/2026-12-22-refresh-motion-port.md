# Refresh Motion — Port onto origin/main Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Land the reviewed refresh motion (branch `refresh-motion`, base `11f3d95`) on the real product base `origin/main` (`f3de152`: GPU liquid glass, `motion.rs`, `pressable` buttons), then verify it live on the GPU build.

**Architecture:** Merge `refresh-motion` into a branch cut from `origin/main` and resolve conflicts so upstream wins everywhere outside the feature. The feature's pure parts (`refresh.rs`, `CellFx` refresh, heatmap veil) carry over unchanged; the button adapts to upstream's `pressable` press dip instead of the branch's pressed colour.

**Tech Stack:** Rust, iced 0.14 (wgpu-bare + vendored `iced_tiny_skia` fallback), chrono.

**Spec:** `docs/superpowers/specs/2026-12-22-refresh-motion-design.md` (feature), plus upstream `docs/superpowers/specs/2026-12-18-liquid-glass-motion-design.md` (motion system rules that now also bind).

## Global Constraints

- Everything in the feature spec and in `docs/superpowers/plans/2026-12-22-refresh-motion.md` Global Constraints still holds (timings 150/300/200/240/200/450 ms, dimmed opacity 0.45, no overshoot, Reduce Motion rules, boot untouched, year change keeps cascade, zero idle frames, Vietnamese copy, no raw `role::DANGER` text, no new crates).
- Upstream wins outside the feature: motion system (`motion.rs`, waves, springs, fades), `pressable`, glass/GPU surface, overlay, toasts, boot screen, selection bar, action-row layout. Do not regress any upstream test.
- Press feedback = upstream `pressable` press dip (0.97 + small wave). The branch's `role::PRIMARY_FILL_PRESSED` and the pressed-colour change in `accent_button` are dropped (with their test) unless upstream has no press feedback on primary buttons.
- "While the fetch runs the button ignores presses but stays blue" still holds, now on `pressable`.
- Work in your own worktree; build with the worktree's default target dir and `-j 13` (CPU cap ≤ 85%). Each task ends with `cargo test --workspace -j 13` and `cargo clippy --workspace --all-targets -j 13 -- -D warnings` green, then a commit (English message).

## Review Focus

1. A conflict resolved in favour of the branch that silently drops upstream behaviour (wave on press, overlay click swallowing, toast transitions, GPU-lost log) → Task P1 reports every conflicted hunk and its resolution.
2. The heatmap veil on the GPU renderer: layer order (grid, fx, veil, overlay while dimmed) and no visible tint or rim → Task P3 live captures.
3. A stale frame instant moving `fx_now` back (one frame of "Đang tải…" after the reveal) → `stale_frame_tick_does_not_rewind_reveal` (Task P2).
4. Busy primary button on `pressable`: blue, ignores presses for the whole fetch and the 300 ms hold → `busy_primary_looks_active` and the hold-press test carried over (Task P1).
5. Frame cost while loading on the GPU build: p95 ≤ 16.7 ms (upstream acceptance) → Task P3.

---

### Task P1: Merge `refresh-motion` onto `origin/main`

**Files:** every file the merge conflicts on (expected: `anim.rs`, `app.rs`, `cell_fx.rs`, `glass.rs`, `main.rs`, `theme.rs`, `ui_audit_tests.rs`, `views/loading.rs`, `views/steps/step_sync.rs`, `widgets/heatmap.rs`), plus `widgets/pressable.rs` if the busy look needs a hook.

**Interfaces:**
- Consumes: branch `refresh-motion` at its head (feature code + tests + docs).
- Produces: a merged tree where all feature tests and all upstream tests pass; `pressable` gains a busy mode if needed — exact name `busy(bool)` on `Pressable`, rendering the enabled look of its kind while ignoring presses (no hover/press dip, no wave).

- [ ] **Step 1:** In your worktree (cut from `origin/main`), run `git merge --no-ff refresh-motion`.
- [ ] **Step 2:** Resolve each conflict: keep upstream code outside the feature; re-apply the feature's change on top of upstream's version. In `step_sync.rs`, build the reload button with upstream `pressable(…, ButtonKind::Primary, None)`; while `sync_loading || loading_label` call `.busy(true)` and attach no `on_press`; label/spinner as in the feature. Drop `PRIMARY_FILL_PRESSED` and `pressed_primary_differs_from_hover_and_keeps_aa` if upstream gives primary buttons a press dip (say so in the report).
- [ ] **Step 3:** Add `busy_pressable_ignores_presses_and_keeps_its_look` in `widgets/pressable.rs` tests (busy: a press emits nothing; style equals the enabled idle style).
- [ ] **Step 4:** Run `cargo test --workspace -j 13` and clippy → PASS. Every feature test name from `refresh-motion` is present (list any renamed/removed with the reason).
- [ ] **Step 5:** Commit the merge (`Merge refresh-motion onto origin/main`), with a follow-up commit for the `busy` hook if separate. Report lists every conflicted file and, per file, what was kept from each side.

### Task P2: Monotonic frame clock and handler guard

**Files:** `crates/desktop/src/app.rs`

**Interfaces:**
- Consumes: merged tree from P1.
- Produces: in `AnimationTick`, `self.fx_now = self.fx_now.max(now)`, and `self.fx_now` (not `now`) used for the prune/tween checks in that arm; `SubmitFetch` returns early while `self.refresh_veil.shows_loading(self.fx_now)`.

- [ ] **Step 1: Failing tests:** `stale_frame_tick_does_not_rewind_reveal` (press, backdate the veil 1000 ms, `SyncCompleted(Ok)`, then `AnimationTick(app.fx_now - 5ms)` → `!refresh_veil.shows_loading(app.fx_now)`); `submit_fetch_is_ignored_during_the_hold` (reply inside the hold window, then `SubmitFetch` → no new fetch: `!sync_loading`).
- [ ] **Step 2:** Run them → FAIL. **Step 3:** Implement. **Step 4:** Full test + clippy → PASS (fix hand-written tests that tick from an older `t0` only if they now clamp; say which).
- [ ] **Step 5:** Commit `fix(desktop): keep the frame clock monotonic during a refresh`.

### Task P3: Live check on the GPU build

**Files:** `docs/superpowers/specs/2026-12-22-refresh-motion-design.md` (append "Verified on origin/main base").

- [ ] **Step 1:** `cargo build --release -p git-canvas-desktop -j 13`; copy the exe to `C:/Users/Admin/Desktop/GitHub Contribution Filler Portable 1.0.0 (refresh-motion v2).exe`; record SHA-256. Never touch the other Desktop exes.
- [ ] **Step 2:** Run scenarios A–I from `.superpowers/sdd/2026-12-22-refresh-motion/live-retest-dispatch.md` with the scripts in `.superpowers/sdd/2026-12-22-refresh-motion/retest/` (same safety and restore rules). Expected: all pass; un-dim and cross-fade frames visible.
- [ ] **Step 3:** Frame cost: with the measurement method of `.superpowers/sdd/2026-12-22-refresh-motion/perf/`, compare the v2 exe against `GitHub Contribution Filler Portable 1.0.0.exe` (origin/main) for reload and year switch. Expected: v2 within a few ms of origin/main; p95 ≤ 16.7 ms while loading.
- [ ] **Step 4:** Append the verification section, restore the owner's state, commit `docs: record refresh motion verification on origin/main`.
