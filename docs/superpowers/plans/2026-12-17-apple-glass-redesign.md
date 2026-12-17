# Apple-style Glass Redesign Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn the desktop app into a calm three-column "Liquid Glass" window (sidebar / heatmap hero / inspector) with role tokens, simulated glass panels, and a one-shot frosted + edge-refracted backdrop under the Guide drawer and Auto-fill modal, without leaving the tiny-skia RAM budget.

**Architecture:** Tokens live in `theme.rs` (`role`, `type_scale`, `space`, `radii`); `glass.rs` turns them into container/button styles. A new `views/shell.rs` lays out three columns over a gradient backdrop; `views/sidebar.rs`, `views/hero.rs`, `views/inspector.rs` replace the slim header, the stepper card and the stage card. A pure module `frost.rs` (downscale → blur → tint → refract) runs on a background task from a `window::screenshot`; the result replaces the dim scrim of the two overlays and is dropped when they close.

**Tech Stack:** Rust 2021, iced 0.14 (`tiny-skia`, `canvas`, `advanced`, `image-without-codecs`), image 0.25 (`imageops::fast_blur`), tokio.

**Spec:** `docs/superpowers/specs/2026-12-17-apple-glass-redesign-design.md` (read it with this plan; section numbers below refer to it).

## Global Constraints

- Renderer `tiny-skia` only; no `wgpu`, no shaders; **no new crates** (spec §6).
- RAM: private working set ≤ **25 MB** after boot settles (release Portable exe, wait 12 s, `\Process(<name>)\Working Set - Private`); +≤6 MB only while an overlay is open (§5.3b, §6).
- No idle frames: `App::needs_animation_frames()` is `false` when nothing moves (§2 anti-goals).
- No hex outside `theme.rs`; code uses role names (§4.4).
- Column panels and their children: `Shadow::default()`; only floating overlays (drawer, modal, toast, boot pill, menus) have a shadow, `blur_radius <= 16` (§4.3).
- Inter for UI; JetBrains Mono only for dates, times, commit messages, table counts, SHAs, paths (§4.2). Sentence case, Vietnamese copy, existing wording kept (§6).
- Safety invariants of §7 unchanged: no edits to `crates/core/**` or `contribution-repo/**`; push only via `action_hold` + `can_push_now(...)`; `opaque(...)` on every overlay; Reduced Motion snaps transitions.
- Every task ends with `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` green, then a commit (English message).
- Run cargo from the repo root `E:\luyentaphe\portfolio\Tool`.

## Review Focus

1. **Overlay closed before the frost job finishes** → the late `FrostReady` result is dropped (generation check), no image is shown on the next open, RAM returns. Test in Task 12.
2. **Screenshot unavailable** (`window::latest()` gives `None`, or the capture channel drops) → the overlay still opens with simulated glass, no hang. Test in Task 12.
3. **Window resized while an overlay is open** → the frozen frosted image is stretched (`ContentFit::Fill`), no crash, no recompute loop. Test in Task 12.
4. **Small screens** (work area below 1360×860, e.g. 1366×768) → default size clamped to 90% of the monitor, min size lowered to fit; the sidebar becomes the 64 px rail below 1280 px. Tests in Tasks 4 and 5.
5. **Painting while Push/Commits is selected** → the stroke applies AND the step switches to Paint, frozen preview invalidated as today; no push path is triggered. Test in Task 9.

---

### Task 1: Spike — screenshot path, timing, RAM baseline (go / no-go for §5.3b)

**Files:**
- Create: `docs/superpowers/notes/2026-12-17-frost-spike.md`
- Temporary (not committed): a `Message::DebugFrostSpike` path in `crates/desktop/src/app.rs`

- [ ] **Step 1: Measure the RAM baseline at `d6dcfc9`**

Run: `cargo build --release -p git-canvas-desktop`, launch the exe, wait 12 s, then in PowerShell: `(Get-Counter "\Process(git-canvas-desktop)\Working Set - Private").CounterSamples.CookedValue / 1MB`
Expected: a number around 15–20. Write it in the notes file.

- [ ] **Step 2: Wire a throwaway capture**

On `Message::ToggleDrawer` (open path only) return `iced::window::latest().and_then(iced::window::screenshot).map(Message::DebugFrostSpike)`; in the handler log `size`, `scale_factor`, `rgba.len()`, the first pixel and the elapsed ms since the toggle; save the bytes as PNG to `%TEMP%\frost-spike.png` with `image::save_buffer`.

- [ ] **Step 3: Answer three questions in the notes, with numbers**

1. Is the PNG the app's window, in RGBA order (not BGRA)?
2. Does the capture already contain the drawer when the drawer is opened in the same `update`? (Decides "capture first, then open", which Task 12 assumes; if the capture never contains the overlay, Task 12 may open immediately instead.)
3. Toggle → capture time in release at 1360×860. Plus `frost()` cost once Task 11 exists (re-check then).

- [ ] **Step 4: Decide and record**

Go if (1) yes and capture ≤ 30 ms. Otherwise write "no-go", skip Tasks 11–12, and note it at §5.3b of the spec (fallback "a").

- [ ] **Step 5: Revert the throwaway code and commit only the notes**

```bash
git checkout -- crates/desktop/src/app.rs
git add docs/superpowers/notes/2026-12-17-frost-spike.md
git commit -m "docs: frost spike results and RAM baseline"
```

---

### Task 2: Role tokens, type scale, spacing, radii

**Files:**
- Modify: `crates/desktop/src/theme.rs`

**Interfaces:**
- Produces: `theme::role::{PRIMARY, PRIMARY_HOVER, SUCCESS, WARNING, DANGER, LABEL, SECONDARY_LABEL, TERTIARY_LABEL, SEPARATOR, GLASS_FILL_TOP, GLASS_FILL_BOTTOM, GLASS_EDGE, GLASS_HIGHLIGHT, INSET_FILL, BACKDROP_BASE, BACKDROP_GLOW_BLUE, BACKDROP_GLOW_TEAL, BACKDROP_GLOW_GREEN, HEAT}` (`HEAT: [Color; 5]`), all `Color` consts with the §4.1 values (`INSET_FILL` = black @ 0.22).
- Produces: `theme::type_scale::{TITLE, TITLE2, HEADLINE, BODY, CALLOUT, CAPTION, CAPTION2}: TextStyle` where `pub struct TextStyle { pub size: f32, pub font: Font }` (sizes 28/20/15/13/13/12/11; weights per §4.2 using `UI_FONT`, `UI_FONT_MEDIUM`, `UI_FONT_SEMIBOLD`, and a new `UI_FONT_BOLD` for 700).
- Produces: `theme::space::{WINDOW_PAD = 12.0, COLUMN_GAP = 12.0, PANEL_PAD = 16.0, ROW_MIN_H = 36.0, CONTROL_H = 30.0, SEGMENT_H = 28.0}`; `theme::radii::{CELL = 3.0, CONTROL = 9.0, GROUP = 11.0, PANEL = 14.0, PILL = 999.0}` (keep `CARD` as an alias of `PANEL` until Task 13 removes it).
- Keeps compiling: every `theme::colors::*` const becomes an alias to a role (`BG_CANVAS = role::BACKDROP_BASE`, `TEXT_PRIMARY = role::LABEL`, `TEXT_MUTED = role::SECONDARY_LABEL`, `ACCENT_BLUE = role::PRIMARY`, `ACCENT_GREEN = role::SUCCESS`, `WARNING`, `DANGER`, `HEATMAP_LEVELS = role::HEAT`, `BG_SURFACE`/`BG_ELEVATED`/`BORDER` = hard-coded hex in `theme.rs` equal to `composite_over(GLASS_FILL_BOTTOM / GLASS_FILL_TOP / GLASS_EDGE, BACKDROP_BASE)`, pinned by a test that recomputes them). The 645 call sites move to roles view-by-view in Tasks 5–10 and Task 13.

- [ ] **Step 1: Write failing tests in `theme.rs` `mod tests`**

```rust
#[test]
fn role_tokens_match_spec_values() {
    assert_eq!(role::PRIMARY, color!(0x0a84ff));
    assert_eq!(role::DANGER, color!(0xff453a));
    assert!((role::SECONDARY_LABEL.a - 0.62).abs() < 1e-3);
    assert_eq!(role::HEAT[4], color!(0x3ee07a));
}

#[test]
fn labels_meet_contrast_floor_over_darkest_and_lightest_panel() {
    for backdrop in [role::BACKDROP_BASE, role::BACKDROP_GLOW_TEAL] {
        let panel = glass::composite_over(role::GLASS_FILL_TOP, backdrop);
        for (fg, floor) in [(role::LABEL, 4.5), (role::SECONDARY_LABEL, 4.5), (role::TERTIARY_LABEL, 3.0)] {
            let text = glass::composite_over(fg, panel);
            assert!(glass::contrast_ratio(text, panel) >= floor);
        }
    }
}

#[test]
fn type_scale_matches_spec() {
    assert_eq!(type_scale::TITLE.size, 28.0);
    assert_eq!(type_scale::CAPTION2.size, 11.0);
}
```

- [ ] **Step 2: Run to see them fail** — `cargo test -p git-canvas-desktop theme::tests` → FAIL (`role` not found).
- [ ] **Step 3: Add the modules and aliases; point `dark_theme()` palette at roles (`primary: role::PRIMARY`, `success: role::SUCCESS`) and rename it to "Glass Dark".** If `TERTIARY_LABEL` fails 3:1 over the teal glow, raise its alpha to the smallest value that passes and note it in the commit body.
- [ ] **Step 4: Run** `cargo test --workspace` → PASS (existing contrast tests in `glass.rs` that break because values changed are updated to the new roles, not deleted).
- [ ] **Step 5: Commit** — `git commit -am "feat(desktop): role-based colour, type, spacing and radius tokens"`

---

### Task 3: Glass surfaces and window backdrop

**Files:**
- Modify: `crates/desktop/src/glass.rs`
- Create: `crates/desktop/src/views/backdrop.rs`; register in `views/mod.rs`

**Interfaces:**
- Consumes: Task 2 tokens.
- Produces in `glass.rs`: `column_panel_style(&Theme) -> container::Style` (true-alpha gradient `GLASS_FILL_TOP→GLASS_FILL_BOTTOM`, 1 px `GLASS_EDGE` border, radius `radii::PANEL`, `Shadow::default()`); `grouped_list_style`, `segmented_track_style` (opaque, pre-composited over the panel mid colour, radius `GROUP`/`CONTROL`); `floating_panel_style(&Theme)` (opaque-ish overlay glass, shadow `blur_radius = 16`, used by drawer and modal); `segmented_button_style(selected)` and `primary_button_style` restyled to `role::PRIMARY` with no glow.
- Produces: `views::backdrop::window_backdrop<'a, M>() -> Element<'a, M>` — a `Stack` of `BACKDROP_BASE` plus 3 diagonal linear gradients (blue top-left, teal top-right, green bottom), each fading to transparent, no image, no canvas cache.

- [ ] **Step 1: Failing tests in `glass.rs` tests**

```rust
#[test]
fn column_panel_is_translucent_and_shadowless() {
    let s = column_panel_style(&Theme::Dark);
    assert_eq!(s.shadow, Shadow::default());
    assert_eq!(s.border.radius, radii::PANEL.into());
    // true alpha fill: the background is a gradient whose stops are not opaque
    assert!(matches!(s.background, Some(Background::Gradient(_))));
}

#[test]
fn floating_shadow_stays_in_budget() {
    assert!(floating_panel_style(&Theme::Dark).shadow.blur_radius <= 16.0);
}
```
Narrow the existing "fills are opaque" tests to the nested-surface styles (§5.4).

- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test --workspace` → PASS.
- [ ] **Step 5: Commit** — `"feat(desktop): glass column panels, floating glass and gradient backdrop"`

---

### Task 4: Window sizes and small-screen clamp

**Files:**
- Modify: `crates/desktop/src/main.rs`, `crates/desktop/src/app.rs`

**Interfaces:**
- Produces: `app::window_plan(monitor: Option<Size>) -> WindowPlan` with `pub struct WindowPlan { pub size: Size, pub min_size: Size }` — default 1360×860, min 1120×720; with a monitor, `size` = min(default, 90% of monitor) per axis, and `min_size` = min(1120×720, monitor) per axis. (iced 0.14 exposes `window::monitor_size(id)`, not the work area; 90% of the monitor covers the taskbar. Record this deviation from §5.1 in the commit body.)
- `main.rs` settings: `size 1360×860`, `min_size 1120×720`. At boot `App::boot` returns a task `window::latest()` → `monitor_size` → `Message::MonitorMeasured(Option<Size>)`; its handler calls `window_plan` and issues `window::resize` / `window::set_min_size` only when the plan differs from the defaults.

- [ ] **Step 1: Failing tests**

```rust
#[test]
fn window_plan_keeps_defaults_on_1080p() {
    let p = window_plan(Some(Size::new(1920.0, 1080.0)));
    assert_eq!(p.size, Size::new(1360.0, 860.0));
    assert_eq!(p.min_size, Size::new(1120.0, 720.0));
}
#[test]
fn window_plan_clamps_on_1366x768() {
    let p = window_plan(Some(Size::new(1366.0, 768.0)));
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(near(p.size.width, 1229.4) && near(p.size.height, 691.2));
    assert!(near(p.min_size.width, 1120.0) && near(p.min_size.height, 691.2));
}
#[test]
fn window_plan_without_monitor_uses_defaults() {
    assert_eq!(window_plan(None).size, Size::new(1360.0, 860.0));
}
```
(Min must never exceed size: `min_size` = min(min_default, size) per axis — the second test encodes that.)

- [ ] **Step 2–4:** fail → implement → `cargo test --workspace` PASS.
- [ ] **Step 5: Commit** — `"feat(desktop): 1360x860 default window with small-screen clamp"`

---

### Task 5: Three-column shell

**Files:**
- Create: `crates/desktop/src/views/shell.rs`
- Modify: `crates/desktop/src/views/mod.rs`, `crates/desktop/src/app.rs` (`App::view`)

**Interfaces:**
- Produces: `shell::SIDEBAR_W = 232.0`, `RAIL_W = 64.0`, `INSPECTOR_W = 320.0`, `INSPECTOR_MIN_W = 300.0`, `RAIL_BREAKPOINT = 1280.0`; `pub fn sidebar_is_rail(window_width: f32) -> bool` (true when `< 1280`); `pub fn three_column<'a, M>(sidebar: Element<'a,M>, rail: Element<'a,M>, center: Element<'a,M>, inspector: Element<'a,M>) -> Element<'a,M>` — a custom layout widget (follow the `SplitWrapRow` pattern in `views/mod.rs`) that picks `rail` vs `sidebar` from its own max width, gives the inspector 320 (300 when center would drop below 700), center fills; outer padding `space::WINDOW_PAD`, gaps `COLUMN_GAP`; the whole thing sits on `backdrop::window_backdrop()`.
- `App::view` builds: backdrop → `three_column(...)` with placeholders for sidebar/center/inspector that wrap today's content (`view_left_column` goes into center, stage content into inspector) so the app keeps working; then the existing overlay stack (drawer, modal, boot, toasts) unchanged. The slim header is no longer rendered (its file stays until Task 6).

- [ ] **Step 1: Failing tests in `shell.rs`** using the headless harness already used in `views/mod.rs` tests:

```rust
#[test]
fn rail_below_1280() { assert!(sidebar_is_rail(1279.0)); assert!(!sidebar_is_rail(1280.0)); }

#[test]
fn columns_at_default_and_min_size() {
    // 1360 wide: sidebar 232, inspector 320, center = 1360 - 24 - 24 - 232 - 320
    let n = layout_three_column(Size::new(1360.0, 860.0));
    assert_eq!(n.children()[0].bounds().width, 232.0);
    assert_eq!(n.children()[2].bounds().width, 320.0);
    assert!(n.children()[1].bounds().width >= 700.0);
    // 1120 wide: rail 64, center still ≥ 700
    let m = layout_three_column(Size::new(1120.0, 720.0));
    assert_eq!(m.children()[0].bounds().width, 64.0);
    assert!(m.children()[1].bounds().width >= 700.0);
}
```
- [ ] **Step 2–4:** fail → implement → `cargo test --workspace` PASS. Fix `ui_audit_tests.rs` assertions about the header height/presence by updating them to the shell (not deleting).
- [ ] **Step 5: Commit** — `"feat(desktop): three-column glass shell over gradient backdrop"`

---

### Task 6: Sidebar and icon rail

**Files:**
- Create: `crates/desktop/src/views/sidebar.rs`
- Modify: `crates/desktop/src/app.rs`, `crates/desktop/src/widgets/timeline.rs` (keep `step_badge_display`, drop `progress_timeline` once unused), delete `crates/desktop/src/views/slim_header.rs` after moving `ahead_pill_text`, `repo_chip_label`, `syncing_auth_label`, `RepoChipTone` and their tests into `sidebar.rs`.

**Interfaces:**
- Produces: `pub struct SidebarProps<'a, M>` with the fields `SlimHeaderProps` has today plus `steps: [StepRow; 5]`, where `pub struct StepRow { pub id: StepId, pub label: &'static str, pub glyph: StepGlyph, pub trailing: Option<String> }` and `pub enum StepGlyph { Number(u8), Done, Warning, Active }` (amber `Warning` replaces the >500 ring); `pub fn sidebar<'a, M: Clone + 'a>(p: SidebarProps<'a, M>) -> Element<'a, M>`; `pub fn icon_rail<'a, M: Clone + 'a>(p: SidebarProps<'a, M>) -> Element<'a, M>` (step dots with `tooltip`, avatar, repo status dot).
- Rows send `on_select_step(id)`; a "Hướng dẫn" row sends `on_toggle_drawer(DrawerTab::Guide)`; the repo card sends `on_toggle_drawer(DrawerTab::Repo)`. Usernames, repo names, pills use Inter (not mono).
- `App::step_rows(&self) -> [StepRow; 5]` builds rows from the same data `progress_timeline` used (reuse `step_badge_display`).

- [ ] **Step 1: Failing tests** — `step_rows_mark_done_active_and_warning` (a settled app with >500 pending shows `Warning` on Tạo commit and `Active` on the selected step), `sidebar_row_click_selects_step` (headless click on row 3 → `SelectStep(StepId::Paint)`), `rail_shows_tooltips_not_labels` (rail layout width 64).
- [ ] **Step 2–4:** fail → implement → `cargo test --workspace` PASS (move, don't delete, slim-header tests).
- [ ] **Step 5: Commit** — `"feat(desktop): sidebar source list and collapsed icon rail"`

---

### Task 7: Center hero and detail area

**Files:**
- Create: `crates/desktop/src/views/hero.rs`
- Modify: `crates/desktop/src/app.rs` (split `view_left_column` into hero + detail), `crates/desktop/src/glass.rs` (remove `year_button_style` when unused)

**Interfaces:**
- Produces: `pub fn hero<'a>(app: &'a App) -> Element<'a, Message>` (or a props struct, builder's choice) with headline `total` in `type_scale::TITLE`, secondary line "trong năm {year} · {n} ô đang tô nháp", year segmented control top-right, axes, heatmap, legend bottom-right; `pub fn year_segments(years: &[YearChoice], max_visible: usize) -> (Vec<YearChoice>, Vec<YearChoice>)` — first 4 visible, rest in a `pick_list` overflow menu.
- Produces: `App::view_detail_area(&self) -> Element<'_, Message>` — second glass panel filling remaining height, `scrollable`, showing per §5 "Center detail area": Step 4 dry-run table + schedule/template editor, Paint draft list, Push 2×2 checklist, Sync details, Repo details. Rule: lists/tables here, controls in the inspector.

- [ ] **Step 1: Failing tests** — `year_segments_overflow_after_four` (`6 years → (4, 2)`), `hero_headline_shows_year_total`, `detail_area_holds_dry_run_table_on_commits_step` (headless: the table widget is under the center column, not the inspector).
- [ ] **Step 2–4:** fail → implement → PASS. Heatmap markers, paint origin and cell effects untouched.
- [ ] **Step 5: Commit** — `"feat(desktop): heatmap hero with year segments and step detail area"`

---

### Task 8: Inspector and fixed action row

**Files:**
- Create: `crates/desktop/src/views/inspector.rs`
- Modify: `crates/desktop/src/views/paint_toolbar.rs` (content split: controls → inspector, CTA → action row), `crates/desktop/src/views/steps/*.rs` (bodies keep only controls and short help), `crates/desktop/src/app.rs`

**Interfaces:**
- Produces: `pub fn action_row<'a, M: Clone + 'a>(secondary: Option<Element<'a, M>>, primary: Element<'a, M>) -> Element<'a, M>` — secondary left, primary right fixed 196 px (`PRIMARY_W = 196.0`), pinned to the inspector bottom; `pub fn inspector<'a, M: 'a>(title: &str, help: &str, body: Element<'a, M>, actions: Element<'a, M>) -> Element<'a, M>` — body scrolls, actions don't.
- `App::view_action_row(&self) -> Element<'_, Message>` implements the §5.0 table exactly: Sync → `Tải lại biểu đồ`; Repo → the step's existing main action; Paint/Commits → the draft state machine's secondary and primary slots (states A, B, C, D, Idle, unchanged messages and guards); Push → `Giữ để Push` via `action_hold` + `can_push_now(...)`, D2 pill dropped. `Giữ để Undo` stays in the Commits body.

- [ ] **Step 1: Failing tests** — `action_row_primary_is_196_wide`, `push_hold_lives_in_action_row_and_is_guarded` (with `can_push_now` false the hold is disabled), `paint_cta_states_unchanged` (re-run the existing state-machine tests against the new location; each `NextAction` maps to the same message as before), `undo_hold_not_in_action_row`.
- [ ] **Step 2–4:** fail → implement → PASS; existing `paint_toolbar` and `step_push` tests updated to the new location, not deleted.
- [ ] **Step 5: Commit** — `"feat(desktop): inspector with fixed action row per step"`

---

### Task 9: Painting from any step switches to Paint

**Files:**
- Modify: `crates/desktop/src/app.rs`

**Interfaces:**
- In `update`, before applying `HeatmapPaint`, `HeatmapErase` and `HeatmapAdjustCell` (keyboard): if `selected_step_id != StepId::Paint`, run the same code path as `Message::SelectStep(StepId::Paint)` (same slide transition), then apply the stroke as today.

- [ ] **Step 1: Failing tests**

```rust
#[test]
fn painting_on_push_step_switches_to_paint_and_applies() {
    let mut app = settled_boot_app();
    let _ = app.update(Message::SelectStep(StepId::Push));
    let date = /* a past date in the viewed year */;
    let _ = app.update(Message::HeatmapPaint(date.clone(), PaintOrigin::Pointer));
    assert_eq!(app.session.selected_step_id, StepId::Paint);
    assert!(app.has_draft_cell(&date)); // use the existing draft accessor
}
#[test]
fn keyboard_adjust_on_commits_step_switches_to_paint() { /* HeatmapAdjustCell(date, 1) */ }
#[test]
fn stroke_from_other_step_still_invalidates_frozen_preview() { /* reuse existing invalidation assertion */ }
```
(Use whatever names the existing tests use for the `PaintOrigin` variant and draft lookup.)
- [ ] **Step 2–4:** fail → implement → PASS.
- [ ] **Step 5: Commit** — `"feat(desktop): painting from any step jumps to the Paint step"`

---

### Task 10: Overlays restyle (drawer right, modal, toasts, boot)

**Files:**
- Modify: `crates/desktop/src/views/guide_zone.rs`, `crates/desktop/src/views/autofill_modal.rs`, `crates/desktop/src/widgets/toast.rs`, `crates/desktop/src/views/loading.rs`, `crates/desktop/src/glass.rs`

**Interfaces:**
- Rename `drawer_overlay_below_header` → `drawer_overlay` (it now covers the full window height, sliding over the inspector side from the right; motion and Reduced Motion unchanged).
- Both overlays gain a `backdrop: Option<iced::widget::image::Handle>` prop (set to `None` in this task); when `Some`, the scrim is `image(handle).content_fit(ContentFit::Fill).filter_method(FilterMethod::Linear).opacity(progress)` inside the existing `mouse_area`, otherwise today's black scrim. Panels use `glass::floating_panel_style`.
- Autofill modal: wrap `modal_card` in `iced::widget::sensor(...).on_show(on_panel_measured)` with a new prop `on_panel_measured: fn(Size) -> Message` (used in Task 12).
- Step 4 table header becomes sentence case: `Ngày / Thời gian / Commit message`.

- [ ] **Step 1: Failing tests** — `drawer_panel_hugs_right_edge_full_height`, `overlay_scrim_uses_backdrop_image_when_given` (headless: with `Some(handle)` the scrim child is an image), `overlays_still_opaque_to_clicks_and_wheel` (existing tests must stay green), `table_header_sentence_case`.
- [ ] **Step 2–4:** fail → implement → PASS.
- [ ] **Step 5: Commit** — `"feat(desktop): floating glass overlays, drawer from the right"`

---

### Task 11: `frost.rs` — downscale, blur, tint, edge refraction (pure)

Skip if Task 1 said no-go.

**Files:**
- Create: `crates/desktop/src/frost.rs`; add `mod frost;` in `main.rs`

**Interfaces:**
- Produces:
  - `pub const DOWNSCALE: u32 = 4; pub const BLUR_SIGMA: f32 = 6.0; pub const BAND_LOGICAL: f32 = 12.0; pub const MAX_OFFSET_LOGICAL: f32 = 8.0;`
  - `pub struct PanelShape { pub bounds: iced::Rectangle /* logical px */, pub radius: f32 }`
  - `pub struct Frosted { pub width: u32, pub height: u32, pub rgba: Vec<u8> }`
  - `pub fn downscale(rgba: &[u8], w: u32, h: u32, factor: u32) -> (Vec<u8>, u32, u32)` — box average; output dims `w / factor`, `h / factor` (floor, min 1).
  - `pub fn tint(rgba: &mut [u8], top: Color, bottom: Color)` — vertical `composite_over` of the glass fill.
  - `pub fn refraction_offset(dist_inside: f32, band: f32, max: f32) -> f32` — `t = (1 - dist_inside / band).clamp(0, 1); max * t * t`.
  - `pub fn rounded_rect_inside(p: Point, r: Rectangle, radius: f32) -> Option<(f32, Vector)>` — distance from `p` to the nearest edge when inside, plus the outward unit normal; `None` outside.
  - `pub fn refract(src: &[u8], w: u32, h: u32, panel_px: &PanelShape) -> Vec<u8>` — one output buffer; pixels inside the band sample `src` at `p + normal * offset` (bilinear, clamped to the image); others copied.
  - `pub fn frost(shot: &[u8], size: Size<u32>, scale_factor: f32, panel: Option<&PanelShape>) -> Frosted` — downscale → `image::imageops::fast_blur` (σ = `BLUR_SIGMA`) → tint with `role::GLASS_FILL_TOP/BOTTOM` → refract when `panel` is `Some`, with panel bounds, radius, band and offset converted `logical × scale_factor / DOWNSCALE`.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn downscale_dims_for_default_window() {
    let (_, w, h) = downscale(&vec![0; 1360*860*4], 1360, 860, 4);
    assert_eq!((w, h), (340, 215));
}
#[test] fn downscale_keeps_uniform_colour() { /* all pixels [10,20,30,255] stay so */ }
#[test] fn offset_zero_inside_band_and_max_at_rim() {
    assert_eq!(refraction_offset(12.0, 12.0, 8.0), 0.0);
    assert_eq!(refraction_offset(0.0, 12.0, 8.0), 8.0);
    assert!(refraction_offset(3.0, 12.0, 8.0) > refraction_offset(6.0, 12.0, 8.0));
}
#[test] fn refract_leaves_uniform_image_unchanged() { /* any panel → output == input */ }
#[test] fn refract_only_touches_the_band() {
    // gradient image; pixels deeper than the band and pixels outside the panel are identical to src
}
#[test] fn corner_normal_points_diagonally_out() {
    let (_, n) = rounded_rect_inside(Point::new(2.0, 2.0), Rectangle::new(Point::ORIGIN, Size::new(100.0, 100.0)), 14.0).unwrap();
    assert!(n.x < 0.0 && n.y < 0.0);
}
#[test] #[ignore] fn frost_default_window_under_20ms_release() {
    // cargo test --release -p git-canvas-desktop frost -- --ignored
}
```
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test --workspace` PASS, then `cargo test --release -p git-canvas-desktop frost_default_window -- --ignored --nocapture` and add the ms to the Task 1 notes. If capture + frost > 50 ms, drop refraction only (spec §5.3b fallback): `frost(..., None)`.
- [ ] **Step 5: Commit** — `"feat(desktop): frost pipeline with baked edge refraction"`

---

### Task 12: Frost wiring — capture, background job, lifetime

Skip if Task 1 said no-go.

**Files:**
- Modify: `crates/desktop/src/app.rs`

**Interfaces:**
- Consumes: `frost::frost`, `frost::PanelShape`, Task 10 `backdrop` and `on_panel_measured` props.
- Produces in `app.rs`:
  - `pub enum FrostTarget { Drawer, Modal }`
  - `pub struct FrostLayer { pub target: FrostTarget, pub generation: u64, pub shot: Option<iced::window::Screenshot>, pub panel: Option<frost::PanelShape>, pub handle: Option<iced::widget::image::Handle> }`; `App.frost: Option<FrostLayer>`, `App.frost_generation: u64`.
  - Messages: `FrostCaptured(u64, Option<Screenshot>)`, `FrostPanelMeasured(Size)`, `FrostReady(u64, Frosted)`.
- Flow (capture first, then open — from Task 1 answer 2):
  1. Opening the drawer (`ToggleDrawer` open path) or the modal (`OpenAutoFillModal` success path): bump `frost_generation`, set `frost = Some(FrostLayer { target, generation, .. })`, return `window::latest()` → `screenshot` → `FrostCaptured(gen, Some(shot))`; `None` id → `FrostCaptured(gen, None)`. The overlay opens in the `FrostCaptured` handler (both `Some` and `None`) so its first frame is never in the capture.
  2. Drawer panel shape is known: right `DRAWER_WIDTH_PX` strip, full height, radius `radii::PANEL`. Modal shape comes from `FrostPanelMeasured(size)`: centered in the window (`shot.size / scale_factor`).
  3. When `shot` and `panel` are both present, spawn `Task::perform(tokio::task::spawn_blocking(move || frost::frost(...)), ...)` → `FrostReady(gen, frosted)`; drop `shot` right after spawning.
  4. `FrostReady(gen, f)`: ignore unless `frost.generation == gen` and the overlay is still open; else build `Handle::from_rgba(f.width, f.height, f.rgba)`.
  5. Closing (`close_drawer`, `CloseAutoFillModal`, apply success): `self.frost = None` once the close animation ends (drawer: when `!anim.is_drawer_visible()`; modal: immediately).
  - `needs_animation_frames` is not changed by frost state.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn drawer_opens_only_after_capture_result() { /* ToggleDrawer → drawer not open; FrostCaptured(g, None) → open */ }
#[test] fn missing_window_id_still_opens_with_simulated_glass() { /* FrostCaptured(g, None) → open, frost.handle None */ }
#[test] fn stale_frost_result_is_dropped() { /* open, close, FrostReady(old_gen, f) → frost None */ }
#[test] fn frost_released_after_close() { /* open, ready, close, tick frames → frost None */ }
#[test] fn resize_while_open_keeps_image_and_does_not_recompute() { /* Window resized event → handle unchanged, no new task */ }
#[test] fn frost_does_not_keep_frames_running() { /* settled, overlay open & ready, anim done → !needs_animation_frames() */ }
```
- [ ] **Step 2–4:** fail → implement → PASS.
- [ ] **Step 5: Manual check (release):** open/close the drawer and the modal 10 times; RAM goes back within 1 MB of the closed value; the open feels instant (< 50 ms from click to first overlay frame by the Task 1 log).
- [ ] **Step 6: Commit** — `"feat(desktop): frosted, refracted backdrop under drawer and modal"`

---

### Task 13: Typography sweep, token cleanup, acceptance

**Files:**
- Modify: any file still using `theme::colors::*`, `MONO_FONT` for non-data, ALL-CAPS strings; `crates/desktop/src/ui_audit_tests.rs`; `crates/desktop/src/theme.rs` (delete the `colors` alias module and `radii::CARD`)

- [ ] **Step 1: Add audit tests to `ui_audit_tests.rs`** — `no_hex_colours_outside_theme` (scan `src/**/*.rs` except `theme.rs` for `color!(0x` / `Color::from_rgb8(` and fail with the file list), `no_legacy_colors_module` (no `colors::` outside `theme.rs`), `mono_font_only_in_data_sites` (allowlist of files/functions: heatmap dates, commit table, SHA/path rows), `no_all_caps_labels` (no Vietnamese/English string literal of ≥ 3 letters that is fully uppercase in `views/`).
- [ ] **Step 2: Run** → FAIL with the list. **Step 3: Migrate** each hit to roles / Inter / sentence case. **Step 4:** `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` PASS.
- [ ] **Step 5: Layout acceptance** — headless test per step at 1360×860: the shell's main layout height ≤ 860 with no outer `scrollable` overflow; at 1120×720 only the inspector/detail panels scroll.
- [ ] **Step 6: RAM acceptance** — release build, same method as Task 1: closed ≤ 25 MB (report next to the baseline), overlay open ≤ closed + 6 MB. Add the numbers to the notes file.
- [ ] **Step 7: Commit** — `"refactor(desktop): role tokens everywhere, typography audit, acceptance numbers"`

Owner visual pass on the release build against `%TEMP%\gcf-design-shots\preview.html` follows this task (spec §9).
