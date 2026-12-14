# Design Doc: In-Place Stateful Commit Flow, Back-to-Edit & Stitch UI Polish

**Date:** 2026-12-15
**Status:** Approved (Stitch project `8595579182989213725` reviewed + 4 UX adjustments confirmed; pending plan Proceed)
**Target Repo / Base Branch:** `e:\luyentaphe\portfolio\Tool` (`main`, Rust `iced 0.14` desktop app in `crates/desktop`)

---

## 1. Intent & Why

Currently, painting draft commits on the heatmap surfaces `Tiếp tục: Tạo N commit →` in `paint_toolbar`. Clicking it opens Step 4 and generates a dry-run preview, yet the toolbar button stays unchanged (a dead click) while a second green primary CTA (`Tạo Empty Commits (Local Only)`) appears at the bottom-left of Step 4 — forcing unnecessary cursor travel and violating the Single Primary CTA rule (Apple HIG & Microsoft Fluent 2).

Following **Approach A** and the reviewed Stitch design (`GitHub Contribution Filler UI Redesign`, project `8595579182989213725`), this update transforms the right side of `paint_toolbar` into a fixed-width, **0px-cursor-travel** stateful action zone with a non-destructive **`← Sửa nháp`** back button, declutters Step 4 into a clean Dry-run Review & Safety Inspector, and applies three high-value Stitch visual refinements (3px top shimmer loader, amber warning ring on Step 4 timeline for `>500` commits, and a compact 2×2 safety checklist in Step 5).

---

## 2. Core UX Specification

### 2.1 Paint Toolbar Right Action Zone (0px Cursor Travel)
Isolated from brush/options by a `1px × 20px` vertical divider (`colors::BORDER`). The right-most CTA uses a fixed width (`196px`, centered label) across all interactive states so clicking **Preview → Execute** requires **0px pointer movement**:

| State | Condition | Secondary Slot (left of CTA) | Primary Slot (`196px` fixed) |
| :--- | :--- | :--- | :--- |
| **A — Editing Draft** | `planned > 0`, no matching preview | `Xóa draft` (hold danger outline) | Green Primary: `Xem trước N commit →` (`ProceedToCommitsFromDraft`) |
| **B — Preview Ready** | `planned > 0`, matching preview ready, all guards pass | Safe Secondary: `← Sửa nháp` (`BackToEditDraft`) | Green Primary: `✓ Tạo N commit (Local)` (`ExecuteCommits`) |
| **C — Guard Blocked** | `planned > 0`, preview or draft blocked | `← Sửa nháp` (when preview showing) | Amber Guard (`196px`):<br>• `>500` unconfirmed → disabled `Xác nhận >500 ở dưới ↓`<br>• `status_unconfirmed` → disabled `Cần tải lại trạng thái ↓`<br>• `!repo_ready` → clickable `Kiểm tra Repo (Bước 2)`<br>• `lock_unverified` → clickable `Fetch biểu đồ (Bước 1)` |
| **D — Post-Execute (Steps 1–4)** | `planned == 0`, `ahead > 0`, `can_push`, `step != Push` | *(none)* | Green Primary: `Tiếp tục: Push N commit →` (`SelectStep(Push)`) |
| **D2 — Already on Step 5** | `planned == 0`, `ahead > 0`, `can_push`, `step == Push` | *(none)* | Calm status pill: `Đang ở Bước 5 · N commit chờ push` *(avoids duplicate CTA with Step 5's `Giữ để Push`)* |
| **Idle** | Otherwise | *(none)* | Muted hint: `Kéo trên biểu đồ để tô · chuột phải để xóa` |

### 2.2 Non-Destructive Backflow (`BackToEditDraft`)
- Triggered by clicking **`← Sửa nháp`** (NN/g Heuristic #3: Back button sits to the left of Primary CTA, replaces red `Xóa draft` during confirmation to prevent accidental deletion).
- **Behavior:**
  1. Preserves 100% of `draft_counts` (never clears painted cells).
  2. Clears the frozen preview (`invalidate_preview()`).
  3. Transitions `selected_step_id` to `StepId::Paint` with `Direction::Backward` slide animation (matching directional spatial map).
  4. Re-activates `heatmap_focus_active = true` so the user can edit cells immediately.
- Direct editing on the heatmap while in State B continues to call `invalidate_preview()`, seamlessly flipping the toolbar back to State A (`Xem trước N commit →`) with the updated count.

### 2.3 Decluttered Step 4 (`Bước 4 — Xem trước & kiểm tra`)
- **Single Primary CTA compliance:** Removes the duplicate green `Tạo Empty Commits (Local Only)` button and the old redundant action sub-card.
- **Single-row Header:**
  - Left: `Bước 4 — Xem trước & kiểm tra` + inline pill when preview exists (`N commit · Ngưỡng an toàn 500` green, or `N commit · Vượt ngưỡng an toàn 500` amber).
  - Right: `[Tải lại preview]` (secondary), `[Khung giờ & mẫu (9:00–22:00)]` (collapsible toggle), vertical `1px × 18px` divider, `[Giữ để Undo]` (separated danger hold button).
- **Editable Schedule Form:** Expanding `Khung giờ & mẫu` reveals the real editable start/end hour inputs, message templates editor, validation, and `Lưu khung giờ & mẫu` button (preserving all existing functionality).
- **Safety Callout (`>500` commits):** Amber callout card with explicit instruction `"Tick ô bên phải để mở khóa nút Tạo N commit (Local) trên thanh công cụ"` + inline checkbox `"Xác nhận tạo đợt lớn hơn 500 commit cục bộ"`.
- **Dry-run Preview Table:** Clean dark inset container (`BG_CANVAS`, `1px BORDER`) with monospace columns `NGÀY`, `THỜI GIAN`, `COMMIT MESSAGE` (up to 250 rows + truncation note) and subtle footer hint referencing the toolbar CTA and `← Sửa nháp`.
- **Preserved Alerts & Banners:** `repo_health_warning`, `status_unconfirmed` reload bar, and `commits_waiting_banner` (when `ahead > 0` and no preview) remain intact.

### 2.4 Stitch Visual Polish
1. **3px Top Shimmer Loader (`views/loading.rs`):** Indeterminate sweeping 3px accent bar pinned to the top edge of the stage card while any stage activity (`Preview`, `Execute`, `Undo`, `Push`, `Repo`, `Schedule`) is active; respects `reduced_motion`.
2. **Amber Warning Ring on Step 4 Timeline (`widgets/timeline.rs`):** When a preview exceeds the 500-commit safe threshold and is unconfirmed, Step 4's active ring and badge shift from blue to amber (`colors::WARNING`, badge `"Cảnh báo"`).
3. **2×2 Safety Checklist Grid in Step 5 (`views/steps/step_push.rs`):** Displays the 4 safety checks as two crisp 2-column rows (`2×2` cards) instead of 4 stacked full-width rows, saving vertical height so Step 5 fits comfortably at `1360×900` without scrolling.

---

## 3. Non-Goals & Safety Invariants
- Zero changes to `crates/core/**` or `contribution-repo/**`.
- `ExecuteCommits` retains all server/client safety guards (`!busy`, `!status_unconfirmed`, `repo_ready`, `!lock_unverified`, `preview_matches_inputs()`, `!exceeds_safe_threshold || confirmed`).
- `App::needs_animation_frames()` remains `false` when idle.
- Never run `git push`.
