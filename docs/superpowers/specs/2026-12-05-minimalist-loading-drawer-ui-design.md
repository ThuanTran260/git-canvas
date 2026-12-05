# Design Doc: Minimalist Workspace, Loading Experience & Animated Drawers

**Date:** 2026-12-05
**Status:** Approved in brainstorming/grill-me interview (pending plan Proceed)
**Target Repo / Base Branch:** `e:\luyentaphe\portfolio\Tool` (`main`, Rust `iced 0.14` desktop app in `crates/desktop` + `crates/core`)

---

## 1. Intent & Why

After migrating the studio to native Rust (`iced 0.14`), real-world usage exposed four concrete friction points:
1. **No next-step affordance after painting:** When the repo is clean, startup settles on Step 5 (Push). Clicking cells on the heatmap adds draft commits (`Nháp: 4 commit`), yet the bottom stage remains on Step 5 and the toolbar below the heatmap offers no primary CTA to proceed.
2. **Permanent right sidebar crowds the workspace:** `Hướng dẫn 5/5` and `Repo đích` occupy `336px` permanently on wide viewports (`>= 1120px`) with no way to hide them; on narrow viewports the drawer toggles abruptly with no motion.
3. **Missing loading feedback:** Launching the app shows an empty heatmap/chrome while config, `gh` account, and initial contributions load asynchronously; switching years shows stale/empty cells with only a small timeline spinner.
4. **Excessive visual chrome & buttons:** `Reduced Motion` sits in the top header, the heatmap shows a verbose mouse/keyboard hint line, and the paint toolbar renders five wide text preset buttons (`Xóa`, `Nhạt 16`, `Vừa 32`, `Đậm 48`, `Rất đậm 63`) plus an always-visible disabled `Xóa draft` button.

This redesign makes the desktop app calm, spacious, and immediately obvious to operate while preserving 100% of `crates/core` logic and all 4-layer safety & audit invariants.

---

## 2. Decisions Locked with User

1. **Paint-to-Next-Step Flow:**
   - Whenever the current year's visible draft has `> 0` commits, a primary green button **`Tiếp tục: Tạo {N} commit →`** appears on the right side of the paint toolbar (alongside hold-to-confirm `Xóa draft`).
   - Clicking it smoothly transitions the stage to **Step 4 (`StepId::Commits`)** and automatically kicks off dry-run preview generation (unless `lock_unverified` or already busy), without yanking the stage card away while the user is still painting.
2. **Always-Collapsible Animated Right Drawer (`Repo đích` & `Hướng dẫn`):**
   - Both `Repo đích` and `Hướng dẫn` are **hidden by default on all viewport widths**, giving the Contributor heatmap, 5-step Timeline, and active Stage card 100% of the window width.
   - The slim header displays two dedicated toggle chips on the right:
     - **`[● 📁 <repo> · ↑N]`** (status dot + repo name; `· ↑N` shown only when `ahead_count > 0`) → opens the right slide-over drawer to `DrawerTab::Repo`.
     - **`[? Hướng dẫn · X/5]`** → opens the right slide-over drawer to `DrawerTab::Guide`.
   - Clicking the active chip again, clicking the dimmed backdrop, or pressing `Escape` slides the drawer closed. Clicking the other chip while open smoothly cross-switches the drawer content (`Repo` ↔ `Guide`).
   - Opening/closing uses a `0.24s` cubic ease-out slide from the right edge (clipped outer slot + fixed `360px` inner panel so text never reflows mid-animation) paired with synchronized backdrop fade (`0% ↔ 56%` alpha).
3. **Combined Loading Experience:**
   - **Boot Splash Overlay:** On app launch, displays a minimalist centered splash over the window (brand SVG, smooth canvas spinner arc, dynamic Vietnamese status line tracking config / `gh` account / initial graph fetch). Once startup settles (whether authenticated, unauthenticated, or on config error), it fades out smoothly over `0.28s` (`opacity` + subtle scale/drift) and unmounts completely so idle frame subscription returns to `false`.
   - **Heatmap Local Loading Overlay:** After boot, whenever `sync_loading` is true (switching years or manually fetching), an opaque translucent scrim + compact spinner pill (`"Đang tải biểu đồ {year}…"`) overlays the heatmap grid, blocking accidental painting on stale cells until the fetch settles.
   - **Stage Activity Bar:** While any repo/commit/push operation (`Repo`, `Schedule`, `Preview`, `Execute`, `Undo`, `Push`) is running, a subtle animated status pill with spinner arc renders at the top of the stage card alongside the timeline spinner.
4. **Smart Minimalist Chrome:**
   - **Slim Header (`40px`):** Left = Brand icon + `Contribution Filler` + `@login` (or `Public` / `PAT (RAM)`). Right = only the two drawer chips (`[● 📁 Repo]` and `[? Hướng dẫn]`).
   - **`Reduced Motion` toggle & Heatmap shortcut hints:** Relocated into a compact footer card inside the `Hướng dẫn` drawer so nothing is lost while the main canvas stays spotless.
   - **Paint Toolbar:** Replace the 5 wide text preset buttons with **5 compact color-swatch buttons** (`24×24px` rounded squares matching `HEATMAP_LEVELS[0..=4]`, level 0 with a crisp erase glyph, active level with a bright selection border) + compact slider (`104px`) + mono count badge + `Chỉ tô ô trống` checkbox + `Auto-fill…` button. `Xóa draft` and `Tiếp tục: Tạo N commit →` render **only when `planned_commit_total > 0`**.

---

## 3. Non-Goals & Invariants

- **Non-Goals:** Zero changes to `crates/core` git/GitHub/storage/security logic or backend behavior. No changes to `AutoFillModal`, `HoldConfirmButton` durations, or 4-layer safe push rules.
- **Invariants:**
  - Zero idle CPU/GPU usage: `App::needs_animation_frames()` MUST return `false` once boot splash, drawer animation, stage slide, counters, glow, holds, and expiring toasts settle.
  - `Reduced Motion` snaps boot splash, drawer slide, tab switch, stage slide, and counters immediately to target with no transition frames (and slows spinner period to `6.0s`).
  - All overlays (boot splash while active, heatmap loading overlay while syncing, slide-over drawer while open) MUST wrap interactive regions in `iced::widget::opaque(...)` so mouse clicks and scroll wheel events never leak to widgets underneath.
  - Never modify `contribution-repo/` or run `git push`.

---

## 4. Component & State Architecture

- **`crates/desktop/src/anim.rs` (`AnimState`):**
  - Add `boot_splash_alpha: f32` (init `1.0`), `boot_splash_target: f32` (init `1.0`), `drawer_progress: f32` (init `0.0`), `drawer_target: f32` (init `0.0`), `drawer_content_slide: f32` (init `0.0`).
  - Helper methods: `dismiss_boot_splash()`, `set_drawer_open(bool)`, `start_drawer_tab_switch(Direction)`, `boot_splash_eased() -> f32`, `drawer_eased() -> f32`, `drawer_content_offset_px() -> f32`.
- **`crates/desktop/src/views/loading.rs` (New):**
  - Reusable canvas `SpinnerArc` widget driven by `anim.spinner_phase` + `anim.reduced_motion`.
  - `boot_splash_overlay(...)`: full-window opaque overlay with brand SVG, spinner arc, and live Vietnamese boot phase label.
  - `heatmap_loading_overlay(...)`: local opaque scrim + centered pill over the heatmap canvas during `sync_loading`.
  - `activity_status_strip(...)`: slim inline loading strip for active `ActivityKind` operations in the stage card.
- **`crates/desktop/src/views/paint_toolbar.rs`:**
  - Replace text preset buttons with 5 interactive color-swatch buttons (`0..=4`), keep slider + mono count badge + `Chỉ tô ô trống` + `Auto-fill…`.
  - Conditionally render `[Xóa draft]` + `[Tiếp tục: Tạo {N} commit →]` on the right when `planned_commit_total > 0`.
- **`crates/desktop/src/views/slim_header.rs`:**
  - Remove `Reduced Motion` button and narrow-only check.
  - Always show the 2 right-side toggle chips (`DrawerTab::Repo` with health status dot + optional `↑N`, and `DrawerTab::Guide` with `X/5`).
- **`crates/desktop/src/views/guide_zone.rs`:**
  - Introduce `DrawerTab { Repo, Guide }`.
  - Replace `WideSidebar` / `NarrowDrawer` split with a single always-collapsible animated slide-over overlay (`drawer_overlay(...)`).
  - Include tab switcher (`Repo đích` | `Hướng dẫn`) + `Đóng` button in drawer header.
  - Place heatmap shortcut legend + `Reduced Motion` toggle inside the `Guide` tab footer.
- **`crates/desktop/src/app.rs`:**
  - Replace `guide_drawer_open: bool` with `active_drawer: Option<DrawerTab>`, `last_drawer_tab: DrawerTab`, and `boot_splash_dismissed: bool`.
  - Replace `ToggleGuideDrawer` / `CloseGuideDrawer` with `ToggleDrawer(DrawerTab)` / `CloseDrawer`, and add `ProceedToCommitsFromDraft`.
  - Wire boot splash dismissal in `maybe_settle_startup()` (including error/unauthenticated paths), heatmap loading overlay in `view_contributor_zone()`, and animated drawer overlay in `view()`.

---

## 5. Amendments After the Design Preview (2026-12-06)

Shown in the design canvas `https://claude.ai/artifact/TzCDVbdottSrDrAYqEJNn9` (artboards 1–7); agent's calls, not objected to by the user. Follow-up motion and flow work lives in `2026-12-06-motion-and-next-action-flow-design.md`.

1. **Drawer sits below the header.** The slide-over drawer and its backdrop start under the 44 px header (a non-opaque spacer row on top of the overlay layer), so both header chips stay clickable while the drawer is open. Otherwise the backdrop would swallow a click on the other chip and close the drawer instead of switching tabs, contradicting Decision 2.
2. **Boot splash shows phases.** Replace the single status line with three rows — `Đọc cấu hình repository`, `Kiểm tra tài khoản GitHub`, `Tải biểu đồ contribution {year}` — each Done (green check), Active (14 px spinner) or Pending (hollow circle), driven by `config_loading`, `account_loading`, `sync_loading`. The large spinner becomes an 84 px arc orbiting the 52 px brand mark; subtitle `Đang chuẩn bị không gian làm việc…`; `v{version}` muted at the bottom.
3. **Header is 44 px**, chips 30 px tall with 8 px radius; an open chip uses an `ACCENT_BLUE` border and a 12% blue fill. The Repo chip's `↑N` is a separate blue mono pill.
4. **Paint toolbar details.** Swatches sit in a dark tray (`BG_CANVAS`, 1 px `BORDER`, 9 px radius, 3 px padding), 26 px squares; the selected one gets a 2 px `TEXT_PRIMARY` inner ring with a 1.5 px dark gap (erase: 2 px `ACCENT_BLUE`). Next to the slider: a mono count box and `commit/ô · {level name}`, adding ` (tùy chỉnh)` when the count is not a preset. With no draft and nothing to push, the right side shows the muted hint `Kéo trên biểu đồ để tô · chuột phải để xóa` instead of empty space.
5. **Stage and Guide drawer polish.** The stage activity strip shows four grey skeleton bars under it while a preview is generating. Step 3 with a draft shows three stat tiles (commit nháp, số ngày được tô, ô đậm nhất). The Guide drawer lists the five steps as a vertical stepper (current step expanded with its guide text), shows shortcuts as keycaps, and the Reduced Motion control becomes a switch labelled `Giảm chuyển động` with the hint `Tắt hiệu ứng trượt, mờ dần và đếm số`.
