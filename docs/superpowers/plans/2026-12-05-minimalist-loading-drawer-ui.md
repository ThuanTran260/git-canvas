# Minimalist Workspace, Loading Experience & Animated Drawers Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Redesign the Rust `iced 0.14` desktop UI to add a smooth startup loading splash + heatmap loading overlay, surface a primary `Tiếp tục: Tạo N commit →` button below the heatmap whenever draft commits exist, make `Repo đích` and `Hướng dẫn` always-collapsible via animated right slide-over drawers, and declutter the header and paint toolbar.

**Architecture:** All animations stay deterministic in `AnimState` (`anim.rs`) with zero idle frame subscriptions when settled. Loading visuals live in a new dedicated module `views/loading.rs` reusing a single `iced::widget::canvas` spinner arc. The old responsive `WideSidebar`/`NarrowDrawer` split in `views/guide_zone.rs` is replaced by a unified animated slide-over drawer with `DrawerTab { Repo, Guide }` toggled from two compact chips in `views/slim_header.rs`. `crates/core` stays untouched.

**Tech Stack:** Rust (edition 2021), `iced 0.14` (`canvas`, `svg`, `image`, `tokio`), headless `iced_runtime` + `iced_tiny_skia` widget tests.

**Spec:** `docs/superpowers/specs/2026-12-05-minimalist-loading-drawer-ui-design.md`

## Global Constraints
- Do not modify `crates/core/**`, `contribution-repo/**`, or run `git push`.
- Keep all UI copy in natural Vietnamese.
- Preserve every security & safety invariant: 4-layer safe push, `HoldConfirmButton` on clear draft / undo / push, RAM-only PAT, `is_allowed_external_url`, `opaque(...)` click/scroll isolation on every overlay.
- Zero idle frame subscriptions: `App::needs_animation_frames()` must be `false` when no animation, boot splash, running activity, hold, or expiring toast is active.
- Every task ends green: `cargo test --workspace` passes with 0 failures and `cargo clippy --workspace --all-targets -- -D warnings` passes with 0 warnings.

## Review Focus
1. **Boot splash never traps the user:** If `RepoConfigLoaded(Err(_))` occurs or `gh` is unauthenticated (no boot fetch dispatched), startup still finishes and dismisses the boot splash cleanly (Task 6 test).
2. **Heatmap overlay blocks stale painting while syncing:** When `sync_loading` is true after boot (e.g., switching years), clicks on the heatmap area are swallowed by `opaque(...)` and never emit `HeatmapPaint` (Task 2 test).
3. **Drawer slide-out keeps rendering content until settled, then stops frame ticks:** Closing the drawer sets `active_drawer = None` and animates `drawer_progress` `1.0 -> 0.0` using `last_drawer_tab`; once `<= SETTLE_EPSILON`, the overlay unmounts and `needs_animation_frames()` becomes `false` (Task 1 + Task 5 + Task 6 tests).
4. **`ProceedToCommitsFromDraft` handles both valid and unverified-lock states:** When valid (`!lock_unverified`, `planned > 0`, `!busy`), it jumps smoothly to `StepId::Commits` and starts `ActivityKind::Preview`; when `lock_unverified`, it jumps to `StepId::Commits` and warns without starting an invalid preview (Task 6 test).
5. **Reduced Motion snaps all new transitions cleanly and remains toggleable:** Enabling `Reduced Motion` (inside the Guide drawer footer) snaps boot splash, drawer slide, and tab slide immediately with zero frame loop, and toggling it works from inside the Guide drawer (Task 1 + Task 5 + Task 6 tests).

---

### Task 1: Extend `AnimState` for Boot Splash and Animated Drawer Transitions

**Files:**
- Modify: `crates/desktop/src/anim.rs`

**Interfaces (Produces):**
```rust
// Added fields on AnimState:
pub boot_splash_alpha: f32,   // default 1.0 when created via AnimState::for_boot(), 0.0 in AnimState::default()
pub boot_splash_target: f32,  // 1.0 while booting, 0.0 after dismiss_boot_splash()
pub drawer_progress: f32,     // 0.0 (closed) ..= 1.0 (open)
pub drawer_target: f32,       // 0.0 or 1.0
pub drawer_content_slide: f32,// -1.0 ..= 1.0 -> 0.0 when switching drawer tabs

// Added methods on AnimState:
impl AnimState {
    pub fn for_boot() -> Self;
    pub fn dismiss_boot_splash(&mut self);
    pub fn set_drawer_open(&mut self, open: bool);
    pub fn start_drawer_tab_switch(&mut self, direction: Direction);
    pub fn is_boot_splash_visible(&self) -> bool; // self.boot_splash_alpha > SETTLE_EPSILON
    pub fn is_drawer_visible(&self) -> bool;      // self.drawer_progress > SETTLE_EPSILON
    pub fn boot_splash_eased(&self) -> f32;       // cubic ease-out on boot_splash_alpha
    pub fn drawer_eased(&self) -> f32;            // cubic ease-out on drawer_progress
    pub fn drawer_content_offset_px(&self) -> f32;// cubic ease-out ±16px -> 0
}
```
- Constants: `BOOT_SPLASH_FADE_SECS: f32 = 0.28`, `DRAWER_SLIDE_SECS: f32 = 0.24`, `DRAWER_TAB_SLIDE_SECS: f32 = 0.18`, `DRAWER_TAB_SLIDE_MAX_PX: f32 = 16.0`.
- `is_active()` also checks `boot_splash_moving() || drawer_moving() || drawer_tab_moving()`.
- `snap_all()` snaps `boot_splash_alpha = boot_splash_target`, `drawer_progress = drawer_target`, `drawer_content_slide = 0.0`.
- `tick(now, has_running_activity)` steps boot splash fade, drawer slide, and drawer tab slide linearly in parameter space (with cubic ease-out applied in `*_eased()`), and keeps `last_tick = Some(now)` whenever `self.is_active() || has_running_activity`.

- [ ] **Step 1: Write failing unit tests in `crates/desktop/src/anim.rs`**
  - `boot_splash_fades_out_and_settles_to_idle`: `AnimState::for_boot()` starts with `is_boot_splash_visible() == true` and `!is_active()`; calling `dismiss_boot_splash()` makes `is_active() == true`; ticking 25 frames @ 16ms brings `boot_splash_alpha == 0.0`, `is_boot_splash_visible() == false`, `!is_active()`.
  - `drawer_opens_closes_and_tab_switches_smoothly`: `set_drawer_open(true)` animates `drawer_progress` from `0.0 -> 1.0` and settles idle; `start_drawer_tab_switch(Direction::Forward)` produces positive offset converging to `0.0`; `set_drawer_open(false)` animates `1.0 -> 0.0`, `is_drawer_visible() == false`, `!is_active()`.
  - `reduced_motion_snaps_boot_splash_and_drawer`: with `set_reduced_motion(true)`, `dismiss_boot_splash()`, `set_drawer_open(true)`, and `start_drawer_tab_switch(Direction::Backward)` snap immediately with `!is_active()`.
- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p git-canvas-desktop anim::tests`
  - Expected: FAIL (compile error — new methods not defined).
- [ ] **Step 3: Implement the fields, stepping helpers, and methods in `crates/desktop/src/anim.rs`**
- [ ] **Step 4: Run tests & clippy**
  - Run: `cargo test -p git-canvas-desktop anim::tests && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit**
  - `git add crates/desktop/src/anim.rs && git commit -m "feat(desktop): add boot splash and drawer motion state to AnimState"`

---

### Task 2: Loading Visuals Module (`views/loading.rs`) + Help Icon

**Files:**
- Create: `crates/desktop/src/views/loading.rs`
- Modify: `crates/desktop/src/views/mod.rs` (export `pub mod loading;`)
- Modify: `crates/desktop/src/icons.rs` (add `ICON_HELP_SVG` — crisp `?` circle icon — and `pub fn help_handle() -> Handle`, plus `ICON_CLOSE_SVG` and `pub fn close_handle() -> Handle`)

**Interfaces (Produces):**
```rust
// crates/desktop/src/views/loading.rs
pub fn boot_status_label(config_loading: bool, account_loading: bool, sync_loading: bool) -> &'static str;
// Priority: config_loading -> "Đang đọc cấu hình repository…",
//           account_loading -> "Đang kiểm tra tài khoản GitHub…",
//           sync_loading -> "Đang tải biểu đồ contribution…",
//           otherwise -> "Đang chuẩn bị không gian làm việc…"

pub fn spinner_canvas<'a, Message: 'a>(
    phase: f32,
    reduced_motion: bool,
    size: f32,
    stroke_width: f32,
    color: Color,
) -> Element<'a, Message>;

pub fn boot_splash_overlay<'a, Message: Clone + 'a>(
    alpha: f32,
    spinner_phase: f32,
    reduced_motion: bool,
    status_text: &'a str,
) -> Element<'a, Message>;

pub fn heatmap_loading_overlay<'a, Message: Clone + 'a>(
    spinner_phase: f32,
    reduced_motion: bool,
    year_label: String,
) -> Element<'a, Message>;

pub fn activity_status_strip<'a, Message: Clone + 'a>(
    label: &'a str,
    spinner_phase: f32,
    reduced_motion: bool,
) -> Element<'a, Message>;
```
- `boot_splash_overlay` renders a full-size `opaque(...)` dark canvas backdrop scaled by `alpha` (`BG_CANVAS.scale_alpha(alpha)`), centered column with `icons::brand_handle()` (`40×40`), `"Contribution Filler"` title (`18px`), `spinner_canvas(spinner_phase, reduced_motion, 28.0, 2.6, colors::ACCENT_BLUE.scale_alpha(alpha))`, and muted status line (`status_text`) with `alpha` applied to text/border colors.
- `heatmap_loading_overlay` renders an `opaque(...)` translucent scrim (`BG_CANVAS.scale_alpha(0.68)`) with a centered rounded pill (`BG_SURFACE`, `BORDER`) containing `spinner_canvas(..., 16.0, 2.0, colors::ACCENT_BLUE)` + `"Đang tải biểu đồ {year_label}…"`.
- `activity_status_strip` renders a slim horizontal pill/strip (`ACCENT_BLUE.scale_alpha(0.08)` background, `ACCENT_BLUE.scale_alpha(0.35)` border) with `spinner_canvas(..., 14.0, 1.8, colors::ACCENT_BLUE)` + `label`.

- [ ] **Step 1: Write failing tests in `crates/desktop/src/views/loading.rs`**
  - `boot_status_label_follows_startup_phases`: verifies all 4 combinations (`(true,true,false)`, `(false,true,false)`, `(false,false,true)`, `(false,false,false)`).
  - `boot_splash_swallows_clicks_underneath`: uses `crate::views::guide_zone::overlay_harness` to stack `boot_splash_overlay` over a `mouse_area` reporting `TestMsg::Under` and asserts none of the 3 mouse buttons leak through.
  - `heatmap_loading_overlay_swallows_clicks_underneath`: stacks `heatmap_loading_overlay` over a `mouse_area` reporting `TestMsg::Under` and asserts clicks never leak through.
- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p git-canvas-desktop views::loading::tests`
  - Expected: FAIL (module/functions not yet implemented).
- [ ] **Step 3: Add `help_handle()` & `close_handle()` in `icons.rs`, implement `views/loading.rs`, register in `views/mod.rs`**
- [ ] **Step 4: Run tests & clippy**
  - Run: `cargo test -p git-canvas-desktop views::loading::tests && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit**
  - `git add crates/desktop/src/icons.rs crates/desktop/src/views/mod.rs crates/desktop/src/views/loading.rs && git commit -m "feat(desktop): add boot splash, heatmap loading overlay and activity strip"`

---

### Task 3: Minimalist `PaintToolbar` with Swatch Presets & Conditional `Tiếp tục` CTA

**Files:**
- Modify: `crates/desktop/src/views/paint_toolbar.rs`

**Interfaces (Produces):**
```rust
// Updated PaintToolbarProps:
pub struct PaintToolbarProps<'a, Message> {
    pub brush_count: u32,
    pub level_counts: [u32; 4],
    pub brush_level: u8,
    pub exceeds_max: Option<u32>,
    pub only_empty_cells: bool,
    pub busy: bool,
    pub planned_commit_total: u32, // replaces draft_is_empty: bool
    pub clear_draft_hold: &'a HoldConfirmState,
    pub on_select_brush: Box<dyn Fn(u32) -> Message + 'a>,
    pub on_step_brush: Box<dyn Fn(i32) -> Message + 'a>,
    pub on_set_brush: Box<dyn Fn(u32) -> Message + 'a>,
    pub on_toggle_only_empty: Message,
    pub on_clear_draft_hold_start: Message,
    pub on_clear_draft_hold_cancel: Message,
    pub on_open_autofill: Message,
    pub on_proceed_to_commits: Message, // NEW
}

pub fn proceed_cta_label(planned_commit_total: u32) -> Option<String>;
// Some(format!("Tiếp tục: Tạo {planned_commit_total} commit →")) when > 0, else None
```
- **Visual design of `paint_toolbar`:**
  - Left group: `Cọ:` muted label + **5 compact color-swatch buttons** (`24×24px` rounded `5px` squares, spacing `5px`):
    - Index `0` (Erase / `0`): `HEATMAP_L0` fill + centered `"×"` (`12px` muted/white).
    - Index `1..=4`: `HEATMAP_LEVELS[1..=4]` fill.
    - Selected swatch gets a crisp `2.0px` `colors::TEXT_PRIMARY` border (or `colors::ACCENT_BLUE` for erase); unselected gets `1.0px` `colors::BORDER`.
  - Next to swatches: compact slider (`104px`, same wheel-step & busy overlay logic) + mono count badge (`props.brush_count`) + `Chỉ tô ô trống` checkbox + secondary button `Auto-fill…`.
  - Right group (`space::horizontal()`):
    - **Only when `props.planned_commit_total > 0`**:
      - Hold-to-clear button `"Xóa draft"` (`HoldTone::Danger`, `Length::Fixed(94.0)`).
      - Primary green button (`theme::primary_button_style`, padding `[6, 12]`) displaying `Tiếp tục: Tạo {N} commit →`, enabled when `!props.busy`, dispatching `props.on_proceed_to_commits`.
    - When `props.planned_commit_total == 0`, render neither button so the right half stays clean and calm.
  - Keep `warning_line(props.exceeds_max)` underneath when present.

- [ ] **Step 1: Write failing unit tests in `crates/desktop/src/views/paint_toolbar.rs`**
  - `proceed_cta_label_only_present_when_draft_non_empty`: `0 -> None`, `4 -> Some("Tiếp tục: Tạo 4 commit →".into())`.
  - `toolbar_emits_proceed_only_when_draft_non_empty`: headless `overlay_harness::click_each` over the right half of `paint_toolbar` asserts `TestMsg::Proceed` is emitted when `planned_commit_total == 4` and NOT emitted when `planned_commit_total == 0`.
- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p git-canvas-desktop views::paint_toolbar::tests`
  - Expected: FAIL.
- [ ] **Step 3: Implement the minimalist swatch toolbar and conditional CTA in `crates/desktop/src/views/paint_toolbar.rs`**
  - Update the `paint_toolbar(...)` call site in `app.rs` in sync (passing a temporary `Message::SelectStep(StepId::Commits)` until Task 6 wires `ProceedToCommitsFromDraft`) so the crate compiles and passes at every step.
- [ ] **Step 4: Run full workspace tests & clippy**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit**
  - `git add crates/desktop/src/views/paint_toolbar.rs crates/desktop/src/app.rs && git commit -m "feat(desktop): minimalist swatch paint toolbar with conditional next-step CTA"`

---

### Task 4: Minimalist `SlimHeader` with Dedicated `Repo đích` & `Hướng dẫn` Chips

**Files:**
- Modify: `crates/desktop/src/views/guide_zone.rs` (add `pub enum DrawerTab { Repo, Guide }` cleanly so both `slim_header` and `guide_zone` can use it)
- Modify: `crates/desktop/src/views/slim_header.rs`
- Modify: `crates/desktop/src/app.rs` (sync `SlimHeaderProps` call site so the crate stays green)

**Interfaces (Produces):**
```rust
// In guide_zone.rs:
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerTab {
    Repo,
    Guide,
}

// In slim_header.rs:
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoChipTone {
    Ready,
    Attention,
    Blocked,
}

pub fn repo_chip_display(meta: &TargetRepoMeta, is_git_repo: bool, ahead_count: u32) -> String;
// When ahead_count > 0: format!("{label} · ↑{ahead_count}"), else label

pub struct SlimHeaderProps<'a, Message> {
    pub auth_mode: AuthMode,
    pub account: Option<&'a GitHubAccountStatus>,
    pub avatar_handle: Option<&'a image::Handle>,
    pub target_meta: TargetRepoMeta,
    pub is_git_repo: bool,
    pub repo_chip_tone: RepoChipTone,
    pub ahead_count: u32,
    pub selected_step_id: StepId,
    pub active_drawer: Option<DrawerTab>,
    pub on_toggle_drawer: fn(DrawerTab) -> Message,
}
```
- **Visual design of `slim_header`:**
  - Left: Brand SVG (`22×22`) + `"Contribution Filler"` (`15px`) + `auth_chip` (identical to existing).
  - Right (`spacing(8)`):
    1. **Repo chip button** (`on_press((props.on_toggle_drawer)(DrawerTab::Repo))`):
       - `7×7px` circular status dot (`ACCENT_GREEN` for `Ready`, `WARNING` for `Attention`, `DANGER` for `Blocked`) + `icons::folder_handle()` (`13×13`) + `repo_chip_display(...)`.
       - Border highlights `colors::ACCENT_BLUE` when `active_drawer == Some(DrawerTab::Repo)`.
    2. **Guide chip button** (`on_press((props.on_toggle_drawer)(DrawerTab::Guide))`):
       - `icons::help_handle()` (`13×13`) + `format!("Hướng dẫn · {}/5", props.selected_step_id.as_u8())`.
       - Border highlights `colors::ACCENT_BLUE` when `active_drawer == Some(DrawerTab::Guide)`.
  - **`Reduced Motion` button is removed from `slim_header`** (relocated into `Guide` drawer in Task 5).

- [ ] **Step 1: Write failing unit tests in `crates/desktop/src/views/slim_header.rs`**
  - `repo_chip_display_omits_zero_ahead_and_shows_pending_ahead`: verifies `"octocat/hello-world"` when `ahead_count == 0` and `"octocat/hello-world · ↑4"` when `ahead_count == 4`.
  - Keep `repo_chip_label_prefers_remote_then_leaf_then_fallback`.
- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p git-canvas-desktop views::slim_header::tests`
  - Expected: FAIL.
- [ ] **Step 3: Add `DrawerTab` in `guide_zone.rs`, implement minimalist `slim_header.rs`, and update the `slim_header(...)` call site in `app.rs`**
- [ ] **Step 4: Run full workspace tests & clippy**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit**
  - `git add crates/desktop/src/views/guide_zone.rs crates/desktop/src/views/slim_header.rs crates/desktop/src/app.rs && git commit -m "feat(desktop): minimalist header with Repo and Guide drawer chips"`

---

### Task 5: Always-Collapsible Animated Slide-Over Drawer (`views/guide_zone.rs`)

**Files:**
- Modify: `crates/desktop/src/views/guide_zone.rs`
- Modify: `crates/desktop/src/app.rs` (switch layout to full-width main column + `drawer_overlay` at all window widths, update `Message::ToggleDrawer(DrawerTab)` / `Message::CloseDrawer`, remove `should_use_drawer` / `apply_window_resize` / `responsive_chrome_state` usage)

**Interfaces (Produces):**
```rust
// crates/desktop/src/views/guide_zone.rs
pub const DRAWER_WIDTH_PX: f32 = 360.0;

#[derive(Clone)]
pub struct DrawerOverlayProps<'a, Message> {
    pub active_tab: DrawerTab,
    pub selected_step_id: StepId,
    pub status: Option<&'a RepoStatus>,
    pub meta: TargetRepoMeta,
    pub account: Option<&'a GitHubAccountStatus>,
    pub anim: &'a AnimState,
    pub is_pushing: bool,
    pub on_select_tab: fn(DrawerTab) -> Message,
    pub on_close: Message,
    pub on_toggle_reduced_motion: Message,
    pub on_focus_repo: fn(RepoFocusTarget) -> Message,
    pub on_open_external_url: fn(String) -> Message,
}

pub fn drawer_overlay<'a, Message: Clone + 'a>(
    props: DrawerOverlayProps<'a, Message>,
) -> Option<Element<'a, Message>>;
// Returns None when !props.anim.is_drawer_visible()
```
- **Smooth slide & fade implementation in `drawer_overlay`:**
  - Computes `progress = props.anim.drawer_eased().clamp(0.0, 1.0)`. Returns `None` if `progress <= 0.002`.
  - `backdrop`: `mouse_area` filling remaining width with `Color::from_rgba8(0, 0, 0, 0.56 * progress)`, `.on_press(props.on_close.clone())`.
  - `drawer_inner`: fixed width `DRAWER_WIDTH_PX` (`360.0`), height `Length::Fill`, padding `14`, background `colors::BG_CANVAS`, left border `1.0px colors::BORDER`, shadow scaled by `progress`.
    - **Drawer top header:** Two clean segmented tab buttons (`Repo đích` and `Hướng dẫn`) calling `(props.on_select_tab)(...)` + `space::horizontal()` + compact `Đóng` button (`icons::close_handle()` + `"Đóng"`) calling `props.on_close`.
    - **Animated content slot:** Applies subtle horizontal padding offset from `props.anim.drawer_content_offset_px()` (clipped) so switching `Repo` ↔ `Guide` glides smoothly!
      - `DrawerTab::Repo`: renders `target_repo_card(...)` inside `scrollable(...)`.
      - `DrawerTab::Guide`: renders `step_guide_card(props.selected_step_id)` + a compact `"Phím tắt & Tùy chọn"` card listing heatmap interactions (`Trái: tô nháp (kéo liên tục) · Phải: xóa · Shift+Cuộn: chỉnh ô · Ctrl+Cuộn: cỡ cọ · Mũi tên + Space/Enter`) + the **`Reduced Motion`** toggle button (`props.on_toggle_reduced_motion`), all inside `scrollable(...)`.
  - `clipped_slot`: `container(drawer_inner).width(Length::Fixed((DRAWER_WIDTH_PX * progress).max(1.0))).height(Length::Fill).clip(true)` — guarantees smooth right-edge slide-in/out with zero text reflow!
  - Wraps `row![backdrop, clipped_slot]` in `opaque(...)` so no click or wheel event leaks through.
- Remove obsolete `GuideLayoutMode`, `ResponsiveChromeState`, `should_use_drawer`, `apply_window_resize`, `responsive_chrome_state`, `guide_zone_layout`.

- [ ] **Step 1: Write/update tests in `crates/desktop/src/views/guide_zone.rs`**
  - `drawer_returns_none_when_closed`: default `AnimState` (`drawer_progress == 0.0`) → `drawer_overlay(...).is_none()`.
  - `drawer_swallows_clicks`: with `drawer_progress = 1.0`, clicks on backdrop and drawer panel never reach `TestMsg::Under`.
  - `drawer_backdrop_click_closes`: clicking backdrop emits `TestMsg::Close`.
  - `drawer_close_button_and_tab_switch_work`: clicking header tabs emits `TestMsg::SelectTab(DrawerTab::Repo)` / `TestMsg::SelectTab(DrawerTab::Guide)` and clicking close emits `TestMsg::Close`.
  - `guide_tab_exposes_reduced_motion_toggle`: clicking inside the Guide tab footer emits `TestMsg::ToggleReducedMotion`.
  - Keep `step_guide_covers_all_five_steps`.
- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p git-canvas-desktop views::guide_zone::tests`
  - Expected: FAIL.
- [ ] **Step 3: Implement `drawer_overlay` in `guide_zone.rs` and wire `active_drawer` / `last_drawer_tab` / `ToggleDrawer` / `CloseDrawer` in `app.rs`**
  - In `App`:
    - `active_drawer: Option<DrawerTab>` (init `None`), `last_drawer_tab: DrawerTab` (init `DrawerTab::Repo`).
    - `Message::ToggleDrawer(tab)`:
      - If `self.active_drawer == Some(tab)` → close (`self.active_drawer = None; self.anim.set_drawer_open(false)`).
      - Else if `let Some(prev) = self.active_drawer` → switch tab (`self.active_drawer = Some(tab); self.last_drawer_tab = tab; let dir = if tab == DrawerTab::Guide { Direction::Forward } else { Direction::Backward }; self.anim.start_drawer_tab_switch(dir)`).
      - Else → open (`self.active_drawer = Some(tab); self.last_drawer_tab = tab; self.anim.set_drawer_open(true)`).
    - `Message::CloseDrawer` & `Message::EscapePressed` & `Message::FocusRepoStep` close the drawer via `self.active_drawer = None; self.anim.set_drawer_open(false)`.
    - In `subscription()`: keep keyboard/mouse listener active whenever `self.is_any_holding() || self.active_drawer.is_some() || self.autofill_modal.open`.
    - In `view()`: `main_layout` renders full-width `column![header, left_column]` (no `responsive` breakpoint split needed for the sidebar!), and `root` `Stack` pushes `drawer_overlay(...)` above `main_layout` (below `autofill_modal` and `toasts`).
- [ ] **Step 4: Run full workspace tests & clippy**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 warnings.
- [ ] **Step 5: Commit**
  - `git add crates/desktop/src/views/guide_zone.rs crates/desktop/src/app.rs && git commit -m "feat(desktop): unified animated slide-over Repo and Guide drawer"`

---

### Task 6: Wire Boot Splash, Heatmap Loading Overlay, Stage Activity Strip & `ProceedToCommitsFromDraft` in `App`

**Files:**
- Modify: `crates/desktop/src/app.rs`

**Exact changes in `crates/desktop/src/app.rs`:**
1. **Boot Splash Lifecycle:**
   - Initialize `anim: AnimState::for_boot()` in `App::new(...)`, and add `pub boot_splash_dismissed: bool` (init `false`).
   - Add helper `pub fn is_boot_pending(&self) -> bool`:
     `!self.boot_splash_dismissed && (self.config_loading || self.account_loading || (self.boot_fetch_dispatched && self.sync_loading))`
   - Update `maybe_settle_startup(&mut self)`:
     - Keep settling workflow step when `self.config_loaded && !self.account_loading && !self.sync_loading`.
     - Dismiss boot splash whenever `!self.boot_splash_dismissed && !self.config_loading && !self.account_loading && !self.sync_loading`: set `self.boot_splash_dismissed = true; self.anim.dismiss_boot_splash();`.
     - Also call `self.maybe_settle_startup()` in `Message::RepoConfigLoaded(Err(_))` so a startup config failure still dismisses the splash and reveals the error banner!
   - Update `needs_animation_frames(&self)`:
     `self.anim.is_active() || self.is_boot_pending() || self.session.running_activity().is_some() || self.is_any_holding() || self.toasts.has_expiring()`
   - Update `Message::AnimationTick(now)`: pass `has_running_activity = self.session.running_activity().is_some() || self.is_boot_pending()` into `self.anim.tick(now, has_running_activity)` so the boot splash spinner rotates smoothly while waiting on config/`gh`/sync.
   - In `view()`: when `self.anim.is_boot_splash_visible()`, push `boot_splash_overlay(self.anim.boot_splash_eased(), self.anim.spinner_phase, self.anim.reduced_motion, boot_status_label(self.config_loading, self.account_loading, self.sync_loading))` onto `root` `Stack` (above `main_layout` and drawer, below `toasts`).
2. **Heatmap Local Loading Overlay & Minimalist Heatmap Header:**
   - In `view_contributor_zone`:
     - Remove the verbose subtitle `text("Trái: tô nháp (kéo liên tục) · Phải: xóa · Mũi tên + Space/Enter")` from `header_row` (single clean title `Contribution Heatmap`).
     - Show the `Nháp: {N} commit` badge only when `self.heatmap_grid.total_planned > 0`.
     - Wrap `heatmap_view` in a `Stack`: base `heatmap_view`, and if `self.boot_splash_dismissed && self.sync_loading`, push `heatmap_loading_overlay(self.anim.spinner_phase, self.anim.reduced_motion, self.year_option.label())`.
3. **Stage Activity Status Strip:**
   - In `view_stage_card`: if `let Some(kind) = self.session.running_activity()` and `kind != ActivityKind::Sync`, prepend `activity_status_strip(activity_label(kind), self.anim.spinner_phase, self.anim.reduced_motion)` above `inner` inside a compact column.
4. **`Message::ProceedToCommitsFromDraft`:**
   - Add variant `ProceedToCommitsFromDraft` to `Message` and pass `on_proceed_to_commits: Message::ProceedToCommitsFromDraft` to `paint_toolbar`.
   - Extract `fn start_preview_task(&mut self) -> Task<Message>` from `Message::GeneratePreview` so both `GeneratePreview` and `ProceedToCommitsFromDraft` share the exact same guarded preview logic.
   - Handler for `Message::ProceedToCommitsFromDraft`:
     - `self.heatmap_focus_active = false;`
     - Close drawer if open (`self.active_drawer = None; self.anim.set_drawer_open(false);`).
     - Transition smoothly to `StepId::Commits` (`select_step` + `start_stage_transition` if `prev_step != StepId::Commits`).
     - If `!self.session.is_repo_busy()` and `self.preview.is_none()` (or `self.preview_request_key.as_deref() != Some(self.current_preview_input_key().as_str())`), call `return self.start_preview_task();`.
5. **Repo Chip Tone Helper:**
   - Add `fn repo_chip_tone(&self) -> RepoChipTone`:
     - `Blocked` if `repo_status` has `unsafe_config_key.is_some()` or `is_detached_head` or `!is_working_tree_clean`.
     - `Ready` if `self.repo_ready()`, `remote_url.is_some()`, and email match is not `Mismatch`.
     - `Attention` otherwise.

- [ ] **Step 1: Write/update unit tests in `crates/desktop/src/app.rs`**
  - Update `boot_starts_with_zero_idle_frame_subscription` -> `boot_animates_splash_and_settles_to_zero_idle_frames`: asserts `app.is_boot_pending()` and `app.needs_animation_frames()` at boot; after `RepoConfigLoaded(Ok(...))` + `AccountStatusLoaded(unauthenticated)` + ticking 25 frames @ 16ms, asserts `!app.is_boot_pending()`, `!app.anim.is_boot_splash_visible()`, and `!app.needs_animation_frames()`.
  - Add `boot_splash_dismisses_even_when_config_load_fails`: after `RepoConfigLoaded(Err("io err"))` + `AccountStatusLoaded(unauthenticated)`, asserts `app.boot_splash_dismissed == true` and `app.anim.boot_splash_target == 0.0`.
  - Add `proceed_to_commits_switches_step_and_starts_preview`: sets up synced state + paints 1 cell while on `StepId::Push`, dispatches `Message::ProceedToCommitsFromDraft`, asserts `selected_step_id == StepId::Commits`, `anim.stage_slide != 0.0`, and `session.running_activity() == Some(ActivityKind::Preview)`.
  - Add `proceed_to_commits_warns_without_preview_when_lock_unverified`: with `only_empty_cells == true` and no sync result, paints a cell, dispatches `ProceedToCommitsFromDraft`, asserts `selected_step_id == StepId::Commits`, `session.running_activity() == None`, and a warning toast was pushed.
  - Add `toggle_drawer_opens_switches_tabs_and_closes_to_idle`: tests `ToggleDrawer(Repo)` -> `ToggleDrawer(Guide)` -> `ToggleDrawer(Guide)` -> ticks to idle -> asserts `!needs_animation_frames()`.
- [ ] **Step 2: Run tests to verify failure**
  - Run: `cargo test -p git-canvas-desktop app::tests`
  - Expected: FAIL.
- [ ] **Step 3: Implement all changes in `crates/desktop/src/app.rs`**
- [ ] **Step 4: Run full workspace tests & clippy**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  - Expected: PASS, 0 failures, 0 warnings.
- [ ] **Step 5: Commit**
  - `git add crates/desktop/src/app.rs && git commit -m "feat(desktop): wire boot splash, heatmap loading, and proceed-to-commits CTA"`

---

### Task 7: Final Verification & Polish Check

- [ ] **Step 1: Full test & lint verification**
  - Run: `cargo test --workspace` → report exact pass count, 0 failures.
  - Run: `cargo clippy --workspace --all-targets -- -D warnings` → 0 warnings.
  - Run: `cargo build --release -p git-canvas-desktop` → succeeds cleanly.
- [ ] **Step 2: Invariant & cleanliness check**
  - Confirm `git diff --name-only main` touches ONLY `docs/**` and `crates/desktop/**` (`crates/core/**` and `contribution-repo/**` untouched).
  - Confirm `git -C contribution-repo status --short` is clean and commit count is unchanged.
  - Do NOT run `git push`.

---

## Amendments (2026-12-06) — apply on top of Tasks 1–7

Source: spec Section 5 "Amendments After the Design Preview". Where an amendment conflicts with the task text above, the amendment wins. Execution order, worktrees and model routing for this plan and the follow-up plan live in `docs/superpowers/plans/2026-12-06-motion-and-next-action-flow.md` ("Execution Order").

**Model per task:** Task 1 `haiku` · Task 2 `sonnet` · Task 3 `sonnet` · Task 4 `haiku` · Task 5 `sonnet` · Task 6 `sonnet` · Task 7 `haiku`. Each task gets one `sonnet` reviewer (spec + quality in one pass); a re-review after small fixes uses `haiku`.

### A2 → Task 2 (boot splash phases)

Replace `boot_status_label` with:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseState { Done, Active, Pending }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootPhase { pub label: String, pub state: PhaseState }

pub fn boot_phases(config_loading: bool, account_loading: bool, sync_loading: bool, year_label: &str) -> [BootPhase; 3];
// Labels: "Đọc cấu hình repository", "Kiểm tra tài khoản GitHub", format!("Tải biểu đồ contribution {year_label}")
// Row 1: Active if config_loading else Done. Row 2: Active if account_loading else Done.
// Row 3: Active if sync_loading; else Pending if config_loading || account_loading; else Done.

pub fn boot_splash_overlay<'a, Message: Clone + 'a>(
    alpha: f32, spinner_phase: f32, reduced_motion: bool, phases: [BootPhase; 3],
) -> Element<'a, Message>;
```

- Layout: 84 px spinner arc (`spinner_canvas(.., 84.0, 2.6, ACCENT_BLUE)`) stacked around a 52 px `brand_handle()`; title `Contribution Filler` 18 px; subtitle `Đang chuẩn bị không gian làm việc…` muted 12 px; the three rows (Done = `check_handle()` green 14 px, Active = `spinner_canvas(.., 14.0, 1.8, ACCENT_BLUE)`, Pending = 14 px hollow circle `BORDER` 1.5 px); `v{env!("CARGO_PKG_VERSION")}` muted 11 px at the bottom. All colours scaled by `alpha`.
- Test `boot_status_label_follows_startup_phases` becomes `boot_phases_follow_startup_flags`: `(true,true,false)` → `[Active, Active, Pending]`; `(false,true,false)` → `[Done, Active, Pending]`; `(false,false,true)` → `[Done, Done, Active]`; `(false,false,false)` → `[Done, Done, Done]`; row 3 label for `"2025"` is `"Tải biểu đồ contribution 2025"`.
- Also add `pub fn preview_skeleton<'a, Message: 'a>() -> Element<'a, Message>`: four `BG_ELEVATED` bars, 10 px tall, radius 4, widths 92% / 78% / 85% / 64%, spacing 8.
- Task 6 call site: `boot_splash_overlay(.., boot_phases(self.config_loading, self.account_loading, self.sync_loading, &self.year_option.label()))`.

### A3 → Task 3 (swatch tray, caption, hint)

- Swatches are 26 × 26 px inside a tray container (`BG_CANVAS` fill, 1 px `BORDER`, radius 9, padding 3, spacing 4). Selected swatch: 2 px `TEXT_PRIMARY` inner ring with a 1.5 px `BG_CANVAS` gap (erase swatch: 2 px `ACCENT_BLUE`). Unselected: no ring.
- Next to the slider: the count in a mono box (`MONO_FONT`, `BG_CANVAS`, 1 px `BORDER`, radius 6, padding `[2, 8]`) and the caption from:

```rust
pub fn brush_caption(brush_count: u32, level_counts: [u32; 4]) -> String;
// names = ["Nhạt", "Vừa", "Đậm", "Rất đậm"]
// If brush_count == level_counts[i] for some i → format!("commit/ô · {}", names[i]).
// Otherwise i = first index with brush_count <= level_counts[i] (or 3) → format!("commit/ô · {} (tùy chỉnh)", names[i]).
```

- With `planned_commit_total == 0` the right side shows the muted 12 px hint `Kéo trên biểu đồ để tô · chuột phải để xóa` (the follow-up plan turns this slot into `NextAction`).
- Extra tests: `brush_caption_names_presets_and_custom` (`level_counts = [16, 32, 48, 63]`: `16` → `"commit/ô · Nhạt"`, `20` → `"commit/ô · Vừa (tùy chỉnh)"`, `63` → `"commit/ô · Rất đậm"`, `70` → `"commit/ô · Rất đậm (tùy chỉnh)"`).

### A4 → Task 4 (header 44 px, chip look, ahead pill)

- `pub const HEADER_HEIGHT_PX: f32 = 44.0;` in `slim_header.rs`; chips are 30 px tall, radius 8, padding `[0, 10]`. An open chip uses a 1 px `ACCENT_BLUE` border and `ACCENT_BLUE.scale_alpha(0.12)` fill; closed chips use `BORDER` and `BG_SURFACE`.
- `↑N` is a separate pill, not part of the label. Replace `repo_chip_display` with `pub fn ahead_pill_text(ahead_count: u32) -> Option<String>` (`0` → `None`, `4` → `Some("↑4")`), rendered as `MONO_FONT` 11 px `ACCENT_BLUE` text on `ACCENT_BLUE.scale_alpha(0.14)`, radius 6, padding `[1, 6]`. The test becomes `ahead_pill_only_when_ahead`.

### A5 → Task 5 (drawer below header, Guide tab content)

- The drawer layer is a column of a fixed `HEADER_HEIGHT_PX` spacer (any non-interactive widget of that height) above `opaque(row![backdrop, clipped_slot])`. The spacer is not opaque, so header chips stay clickable while the drawer is open.
- New test `drawer_leaves_header_clickable`: stack `drawer_overlay` (progress 1.0) over a `mouse_area` that emits `TestMsg::Under`; a click at y = 20 emits `Under`; a click at y = 200 on the backdrop emits `Close` and not `Under`.
- Guide tab: the five steps as a vertical stepper (number badge 20 px, line between badges; the current step is expanded with its `step_guide_card` text, the others show the title only); shortcuts as keycaps (`MONO_FONT` 11 px, `BG_ELEVATED`, 1 px `BORDER`, radius 4, padding `[1, 6]`) for `Chuột trái`, `Chuột phải`, `Shift + cuộn`, `Ctrl + cuộn`, `← ↑ → ↓`, `Space / Enter`; Reduced Motion is a switch row labelled `Giảm chuyển động` with the muted hint `Tắt hiệu ứng trượt, mờ dần và đếm số` (`iced::widget::toggler`, emitting `on_toggle_reduced_motion`). `guide_tab_exposes_reduced_motion_toggle` clicks the switch.

### A6 → Task 6 (skeleton under the activity strip, Step 3 tiles)

- When `running_activity() == Some(ActivityKind::Preview)`, render `preview_skeleton()` under the activity strip.
- Step 3 (`views/steps/step_paint.rs`): with a draft, the summary card becomes three stat tiles in a row: `commit nháp` (`planned_commit_total`), `số ngày được tô` (`planned_day_count`), `ô đậm nhất` (new prop `max_cell_count: u32`, the largest visible draft count). Tile: `BG_CANVAS`, 1 px `BORDER`, radius 8, padding 10, value `MONO_FONT` 18 px `TEXT_PRIMARY`, caption 11 px muted. `app.rs` passes `max_cell_count` from the visible draft.
- Extra test in `app.rs`: `step3_tiles_report_draft_stats` — paint two cells with brush 4 and 9, assert the props builder (`fn step_paint_props(&self)` extracted for testability) returns `(planned_commit_total, planned_day_count, max_cell_count) == (13, 2, 9)`.
