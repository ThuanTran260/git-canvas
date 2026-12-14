# In-Place Stateful Commit Flow & Stitch UI Polish Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eliminate cursor travel and duplicate green CTAs by turning the right side of `paint_toolbar` into a fixed-width stateful action zone (Preview → Execute / Guard / Push) with a non-destructive `← Sửa nháp` back button, declutter Step 4 into a clean dry-run review panel, and apply Stitch's 3px top shimmer loader, amber `>500` timeline ring, and 2×2 Step 5 checklist grid.

**Architecture:** Pure action-selection state machine `resolve_next_action(NextActionInput)` lives in `views/paint_toolbar.rs` and is unit-tested independently. `App` adds `Message::BackToEditDraft`, wires the expanded `PaintToolbarProps`, passes `warning_step` to `progress_timeline`, and displays `top_shimmer_bar` on stage activity. `views/steps/step_commits.rs` moves secondary utilities into a single header row and drops the duplicate green execute button. `crates/core` is untouched.

**Tech Stack:** Rust (edition 2021), `iced 0.14`, headless `iced_runtime` + `iced_tiny_skia` widget tests.

**Spec:** `docs/superpowers/specs/2026-12-15-in-place-commit-flow-design.md`

## Global Constraints
- Do not modify `crates/core/**`, `contribution-repo/**`, or run `git push`.
- Keep all UI copy in natural Vietnamese.
- Preserve every safety & audit guard (`commit_action_gating`, `can_push_now`, `HoldConfirmButton` for Clear Draft / Undo / Push, `is_large_batch_confirmed_now`, `status_unconfirmed`).
- Zero idle frame subscriptions: `App::needs_animation_frames()` must be `false` once transitions settle.
- Every task ends green: `cargo test --workspace` (0 fail) and `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings).

## Review Focus
1. **`← Sửa nháp` preserves painted cells and slides backward:** Clicking `BackToEditDraft` clears `preview`, leaves `draft_counts` untouched, moves `selected_step_id` to `StepId::Paint` with `Direction::Backward`, and flips the toolbar back to State A (`PreviewDraft(n)`) (Task 1 test).
2. **State C blocks execution across all 4 guard conditions:** Unconfirmed `>500`, `status_unconfirmed`, `!repo_ready`, and `lock_unverified` all prevent `ExecuteReady`; ticking large-batch confirmation immediately unlocks `ExecuteReady(n)` (Task 1 tests).
3. **No duplicate green CTA on Step 4 or Step 5:** Step 4 renders zero green execute buttons (only the toolbar CTA executes); Step 5 shows `WaitingOnPushStep` status pill in the toolbar instead of a duplicate green `Tiếp tục: Push` button (Task 1 + Task 2 tests).
4. **0px cursor travel width stability:** Primary CTA in States A, B, C, and D uses a consistent `Length::Fixed(196.0)` container width so switching from `Xem trước N commit →` to `Tạo N commit (Local)` keeps the button directly under the pointer (Task 1 implementation + test).
5. **Reduced Motion honored on the 3px top shimmer bar:** When `reduced_motion == true`, `top_shimmer_bar` draws a static muted/accent indicator bar rather than sweeping, and unmounts once `stage_activity()` is `None` (Task 3 test).

---

### Task 1: Stateful Right Action Zone (`views/paint_toolbar.rs`) & `BackToEditDraft` Wiring (`app.rs`)

**Files:**
- Modify: `crates/desktop/src/views/paint_toolbar.rs`
- Modify: `crates/desktop/src/app.rs`

**Interfaces (Produces):**
```rust
// crates/desktop/src/views/paint_toolbar.rs
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecuteBlocker {
    NeedLargeBatchConfirm { total: u32, threshold: usize },
    NeedRepoSetup,
    NeedReloadStatus,
    NeedSyncFetch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextAction {
    PreviewDraft(u32),
    ExecuteReady(u32),
    ExecuteBlocked {
        blocker: ExecuteBlocker,
        has_preview: bool,
    },
    GoToPush(u32),
    WaitingOnPushStep(u32),
    Hint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NextActionInput {
    pub planned_commit_total: u32,
    pub has_matching_preview: bool,
    pub preview_total: u32,
    pub exceeds_safe_threshold: bool,
    pub safe_threshold: usize,
    pub confirmed_large_batch: bool,
    pub repo_ready: bool,
    pub status_unconfirmed: bool,
    pub lock_unverified: bool,
    pub ahead_count: u32,
    pub can_push: bool,
    pub selected_step_id: StepId,
}

pub fn resolve_next_action(input: NextActionInput) -> NextAction;
pub fn next_action_label(action: &NextAction) -> String;
```
- **Resolution rules in `resolve_next_action`:**
  1. If `input.planned_commit_total > 0`:
     - If `input.lock_unverified` → `ExecuteBlocked { blocker: NeedSyncFetch, has_preview: input.has_matching_preview }`.
     - Else if `input.has_matching_preview && input.preview_total > 0`:
       - If `input.status_unconfirmed` → `ExecuteBlocked { blocker: NeedReloadStatus, has_preview: true }`.
       - Else if `!input.repo_ready` → `ExecuteBlocked { blocker: NeedRepoSetup, has_preview: true }`.
       - Else if `input.exceeds_safe_threshold && !input.confirmed_large_batch` → `ExecuteBlocked { blocker: NeedLargeBatchConfirm { total: input.preview_total, threshold: input.safe_threshold }, has_preview: true }`.
       - Else → `ExecuteReady(input.preview_total)`.
     - Else → `PreviewDraft(input.planned_commit_total)`.
  2. Else if `input.ahead_count > 0 && input.can_push`:
     - If `input.selected_step_id == StepId::Push` → `WaitingOnPushStep(input.ahead_count)`.
     - Else → `GoToPush(input.ahead_count)`.
  3. Else → `Hint`.
- **Labels in `next_action_label`:**
  - `PreviewDraft(n)` → `format!("Xem trước {n} commit →")`
  - `ExecuteReady(n)` → `format!("Tạo {n} commit (Local)")`
  - `ExecuteBlocked { blocker: NeedLargeBatchConfirm { threshold, .. }, .. }` → `format!("Xác nhận >{threshold} ở dưới ↓")`
  - `ExecuteBlocked { blocker: NeedReloadStatus, .. }` → `"Cần tải lại trạng thái ↓".to_string()`
  - `ExecuteBlocked { blocker: NeedRepoSetup, .. }` → `"Kiểm tra Repo (Bước 2)".to_string()`
  - `ExecuteBlocked { blocker: NeedSyncFetch, .. }` → `"Fetch biểu đồ (Bước 1)".to_string()`
  - `GoToPush(n)` → `format!("Tiếp tục: Push {n} commit →")`
  - `WaitingOnPushStep(n)` → `format!("Đang ở Bước 5 · {n} commit chờ push")`
  - `Hint` → `"Kéo trên biểu đồ để tô · chuột phải để xóa".to_string()`
- **Toolbar right-zone rendering (`PRIMARY_CTA_WIDTH: f32 = 196.0`):**
  - Prepend a `1px × 20px` vertical divider (`colors::BORDER`) before any non-`Hint` action zone.
  - `PreviewDraft(_)`: `[Xóa draft]` (hold danger `94px`) + green primary CTA (`196px`, `on_proceed_to_commits`).
  - `ExecuteReady(_)`: secondary `[← Sửa nháp]` (`on_back_to_edit_draft`) + green primary CTA (`196px`, `icons::check_handle()` 14px + label, `on_execute_commits`).
  - `ExecuteBlocked { blocker, has_preview }`:
    - Left slot: `[← Sửa nháp]` if `has_preview`, else `[Xóa draft]` hold danger.
    - Right slot (`196px`, amber-bordered elevated style): clickable for `NeedRepoSetup` (`on_select_step(StepId::Repo)`) and `NeedSyncFetch` (`on_select_step(StepId::Sync)`); disabled for `NeedLargeBatchConfirm` and `NeedReloadStatus`.
  - `GoToPush(_)`: green primary CTA (`196px`, `on_go_to_push`).
  - `WaitingOnPushStep(_)`: subtle pill (`BG_ELEVATED`, `ACCENT_BLUE` border/text) with label.
  - `Hint`: muted text label (no divider).
- **Updated `PaintToolbarProps`:** add `on_back_to_edit_draft: Message`, `on_execute_commits: Message`, `on_select_step: fn(StepId) -> Message`.
- **In `crates/desktop/src/app.rs`:**
  - Add `Message::BackToEditDraft`:
    - `self.invalidate_preview();` (never clears `draft_counts`!).
    - `let prev = self.session.selected_step_id; self.session.select_step(StepId::Paint);`
    - If `prev != StepId::Paint`, `self.anim.start_stage_transition(StepId::Paint.index(), Direction::Backward);`
    - `self.heatmap_focus_active = true;`
  - Update `paint_toolbar(...)` call site in `view_contributor_zone` to pass `resolve_next_action(NextActionInput { ... })` and the new callbacks.

- [ ] **Step 1: Write failing unit tests in `crates/desktop/src/views/paint_toolbar.rs` and `crates/desktop/src/app.rs`**
  - In `paint_toolbar.rs`:
    - `resolve_next_action_covers_all_states_and_guards`: tests State A (`PreviewDraft`), State B (`ExecuteReady`), all 4 `ExecuteBlocker` cases (including large batch unlocked once `confirmed_large_batch = true`), State D (`GoToPush` on Step 4 vs `WaitingOnPushStep` on Step 5), and `Hint`.
    - `toolbar_emits_back_and_execute_in_preview_ready_state`: headless `overlay_harness::click_each` on `ExecuteReady(1)` emits BOTH `TestMsg::BackToEdit` and `TestMsg::Execute`, and does NOT emit `HoldStart` (`Xóa draft` is gone!).
    - `toolbar_blocks_large_batch_until_confirmed`: headless click on `ExecuteBlocked { blocker: NeedLargeBatchConfirm { .. }, has_preview: true }` emits `BackToEdit` on the left button but never emits `Execute`.
  - In `app.rs`:
    - `back_to_edit_draft_clears_preview_preserves_draft_and_slides_backward`: sets up synced state + paints 1 cell + completes preview on Step 4, dispatches `Message::BackToEditDraft`, asserts `app.preview.is_none()`, `app.heatmap_grid.total_planned == 4` (preserved!), `app.session.selected_step_id == StepId::Paint`, `app.session.direction == Direction::Backward`, `app.heatmap_focus_active == true`.
- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p git-canvas-desktop views::paint_toolbar::tests`
  - Expected: FAIL (new types/functions not defined).
- [ ] **Step 3: Implement `paint_toolbar.rs` and wire `Message::BackToEditDraft` + `resolve_next_action` in `app.rs`**
- [ ] **Step 4: Run full workspace tests & clippy**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit**
  - `git add crates/desktop/src/views/paint_toolbar.rs crates/desktop/src/app.rs && git commit -m "feat(desktop): stateful 0px-travel toolbar CTA and non-destructive back-to-edit"`

---

### Task 2: Declutter Step 4 into Dry-Run Review & Safety Inspector (`views/steps/step_commits.rs`)

**Files:**
- Modify: `crates/desktop/src/views/steps/step_commits.rs`
- Modify: `crates/desktop/src/app.rs` (remove now-unused `on_execute_commits` / `on_clear_preview` from `StepCommitsProps` if dropped from Step 4)

**Exact changes in `step_commits.rs`:**
1. **Header Row (single compact row matching Stitch State B/C):**
   - Left: `Bước 4 — Xem trước & kiểm tra` (`16px`) + when `props.preview` is `Some(p)`, inline `status_pill`:
     - If `p.exceeds_safe_threshold`: amber pill `format!("{} commit · Vượt ngưỡng an toàn {}", p.total_commits, p.threshold)`
     - Else: green pill `format!("{} commit · Ngưỡng an toàn {}", p.total_commits, p.threshold)`
   - Right:
     - Secondary button `"Tải lại preview"` (enabled when `gating.can_preview`, `on_press(props.on_generate_preview)`).
     - Secondary toggle button `format!("Khung giờ & mẫu ({}:00–{}:00) {}", props.saved_start_hour, props.saved_end_hour, if props.schedule_expanded { "▲" } else { "▼" })` (`on_press(props.on_toggle_schedule)`).
     - Vertical `1px × 18px` divider (`colors::BORDER`).
     - Danger hold button `"Giữ để Undo"` (`HoldTone::Danger`, disabled when `!gating.can_undo`).
2. **Remove the duplicate green `Tạo Empty Commits (Local Only)` button and old `action_row` sub-card** (Single Primary CTA lives in `paint_toolbar` right above!).
3. **Editable Schedule Panel:** When `props.schedule_expanded`, render the existing editable hours + templates + validation + `"Lưu khung giờ & mẫu"` inside a clean `sub_card` directly under the header row.
4. **Preserve all safety & status banners:** `repo_health_warning`, `status_unconfirmed` reload alert, and `commits_waiting_banner` (when `ahead > 0` and no preview).
5. **Large-batch (`>500`) Safety Callout (Stitch State C):**
   - When `preview.exceeds_safe_threshold`, render an amber-tinted callout card (`WARNING.scale_alpha(0.10)` fill, `WARNING.scale_alpha(0.45)` border) with:
     - Left column: warning title `format!("Đợt tạo lớn ({} commit) vượt ngưỡng an toàn {}", preview.total_commits, preview.threshold)` + subtitle `format!("Tick ô bên phải để mở khóa nút Tạo {} commit (Local) trên thanh công cụ.", preview.total_commits)`.
     - Right: bordered checkbox `"Xác nhận tạo đợt lớn hơn 500 commit cục bộ"` (`on_toggle(props.on_toggle_large_batch_confirm)`).
6. **Dry-run Preview Table & Footer Hint:**
   - Dark inset table card (`colors::BG_CANVAS`, `1px colors::BORDER`, `6px` radius) with header row (`NGÀY`, `THỜI GIAN`, `COMMIT MESSAGE`) separated by a `1px` hairline from the scrollable monospace rows (`190px` max height).
   - Subtle footer hint below the table:
     `format!("Nhấn 'Tạo {} commit (Local)' trên thanh công cụ để ghi vào repo cục bộ, hoặc '← Sửa nháp' để chỉnh lại trên biểu đồ.", preview.total_commits)`
   - Empty-preview state (when `props.preview.is_none()`):
     - If `!props.planned_entries_empty`: calm muted sub-card `"Nhấn 'Xem trước {N} commit →' trên thanh công cụ (hoặc 'Tải lại preview') để xem danh sách dry-run trước khi tạo."`
     - Else if `props.ahead_count == 0`: muted sub-card `"Chưa có ô nháp hợp lệ cho năm đang chọn — hãy tô trên biểu đồ hoặc dùng Auto-fill ở Bước 3."`

- [ ] **Step 1: Write/update unit tests in `crates/desktop/src/views/steps/step_commits.rs`**
  - Keep all existing pure logic tests (`commit_action_gating`, `repo_health_warning`, `visible_preview_rows`, `format_commit_time`, `schedule_summary_text`, `reload_status_button_state`, `commits_waiting_banner`).
  - Add `preview_badge_text_reflects_safe_and_exceeded_thresholds`: verifies `"1 commit · Ngưỡng an toàn 500"` vs `"540 commit · Vượt ngưỡng an toàn 500"`.
  - Add `step_commits_has_no_duplicate_execute_button_and_keeps_reload_and_schedule`: headless click test verifying clicking the header emits `GeneratePreview` and `ToggleSchedule` (and `StepCommitsProps` no longer takes `on_execute_commits`).
- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p git-canvas-desktop views::steps::step_commits::tests`
  - Expected: FAIL.
- [ ] **Step 3: Implement decluttered `step_commits.rs` and update its call site in `app.rs`**
- [ ] **Step 4: Run full workspace tests & clippy**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit**
  - `git add crates/desktop/src/views/steps/step_commits.rs crates/desktop/src/app.rs && git commit -m "feat(desktop): declutter Step 4 into single-CTA dry-run review inspector"`

---

### Task 3: Stitch Visual Polish — 3px Top Shimmer Bar, Amber `>500` Timeline Ring & 2×2 Step 5 Checklist

**Files:**
- Modify: `crates/desktop/src/views/loading.rs`
- Modify: `crates/desktop/src/widgets/timeline.rs`
- Modify: `crates/desktop/src/views/steps/step_push.rs`
- Modify: `crates/desktop/src/app.rs`

**Interfaces & Exact Changes:**
1. **`crates/desktop/src/views/loading.rs`:**
   - Add `pub fn top_shimmer_bar<'a, Message: 'a>(phase: f32, reduced_motion: bool, accent: Color) -> Element<'a, Message>`:
     - `3px`-tall full-width `canvas` widget over a faint `BG_ELEVATED` track.
     - When `!reduced_motion`: draws a rounded `42%`-wide pill in `accent` sweeping smoothly across `0.0..=1.0` driven by `phase` (with smooth ease-in-out).
     - When `reduced_motion`: draws a calm static full-width bar in `accent.scale_alpha(0.55)`.
2. **`crates/desktop/src/widgets/timeline.rs`:**
   - Update `progress_timeline` signature to accept `warning_step: Option<StepId>`:
     ```rust
     pub fn progress_timeline<'a, Message: Clone + 'a>(
         steps: &[WorkflowStep],
         session: &WorkflowSession,
         anim: &AnimState,
         warning_step: Option<StepId>,
         on_select: impl Fn(StepId) -> Message + 'a,
     ) -> Element<'a, Message>
     ```
   - When `warning_step == Some(step.id)` (and the step is not `Failed` or `Running`):
     - Timeline active ring halo & border for that step use `colors::WARNING` instead of `colors::ACCENT_BLUE`.
     - Step 4 circle border & label use `colors::WARNING` and its badge pill shows `"Cảnh báo"` in amber (`colors::WARNING`).
3. **`crates/desktop/src/views/steps/step_push.rs`:**
   - Render the 4 `PushCheckItem` entries inside a **2×2 grid** (`row![check_card(&checklist[0]), check_card(&checklist[1])].spacing(8)` + `row![check_card(&checklist[2]), check_card(&checklist[3])].spacing(8)`), where each `check_card` is a `Length::Fill` rounded inset card (`BG_CANVAS`, `1px BORDER`, `padding([10, 12])`) containing the icon, title/detail, and `OK`/`Chờ`/`Chặn` status pill.
4. **`crates/desktop/src/app.rs`:**
   - In `view_stage_card`: when `let Some(kind) = self.stage_activity()`, pin `top_shimmer_bar(self.anim.spinner_phase, self.anim.reduced_motion, if kind == ActivityKind::Push { colors::ACCENT_GREEN } else { colors::ACCENT_BLUE })` at the top edge of the stage card (above `activity_status_strip` / `preview_skeleton`).
   - In `view_left_column`: compute `let warning_step = self.preview.as_ref().is_some_and(|p| p.exceeds_safe_threshold && !self.is_large_batch_confirmed_now()).then_some(StepId::Commits);` and pass it into `progress_timeline(...)`.

- [ ] **Step 1: Write failing unit tests**
  - In `loading.rs`: `top_shimmer_bar_builds_for_normal_and_reduced_motion` (verifies `top_shimmer_bar` constructs cleanly and stays non-interactive).
  - In `timeline.rs`: `warning_step_overrides_badge_to_canh_bao` (extract pure helper `step_badge_display(step, is_warning)` and assert it returns `("Cảnh báo", colors::WARNING)` when `is_warning == true`).
  - In `step_push.rs`: `checklist_grid_rows_splits_four_items_into_two_by_two` (pure helper verifying 4 items split into 2 rows of 2).
- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p git-canvas-desktop`
  - Expected: FAIL.
- [ ] **Step 3: Implement `top_shimmer_bar`, `warning_step` in `timeline.rs`, 2×2 grid in `step_push.rs`, and wire in `app.rs`**
- [ ] **Step 4: Run full workspace tests & clippy**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit**
  - `git add crates/desktop/src/views/loading.rs crates/desktop/src/widgets/timeline.rs crates/desktop/src/views/steps/step_push.rs crates/desktop/src/app.rs && git commit -m "feat(desktop): add 3px top shimmer loader, amber >500 timeline ring and 2x2 push checklist"`

---

### Task 4: Full Verification & Release Build Check

- [ ] **Step 1: Workspace test suite & strict lint**
  - Run: `cargo test --workspace` → report exact total passed, 0 failures.
  - Run: `cargo clippy --workspace --all-targets -- -D warnings` → 0 warnings.
- [ ] **Step 2: Release build check**
  - Run: `cargo build --release -p git-canvas-desktop` → succeeds cleanly.
- [ ] **Step 3: Scope & safety audit**
  - Confirm `git diff --name-only main` touches ONLY `docs/**` and `crates/desktop/**` (`crates/core/**` and `contribution-repo/**` completely untouched).
  - Confirm `git -C contribution-repo status --short` is clean.
  - Do NOT run `git push`.
