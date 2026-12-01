# Design Spec: GitHub Contribution Filler — 100% Pure Rust Native Windows Studio (`iced 0.14`, Zero WebView2)

**Date:** 2026-12-01  
**Status:** Audited & Ready for User Approval  
**Target Repo / Branch:** `e:\luyentaphe\portfolio\Tool` (`feat/three-zone-timeline-ui`)  
**Verified Workstation Toolchain:** `rustc 1.100.1` (`stable-x86_64-pc-windows-msvc`), `cargo 1.100.1`, MSVC Build Tools (`E:\VSBuildTools`), Windows SDK, NSIS (`C:\Users\Admin\AppData\Local\tauri\NSIS\makensis.exe`)

---

## 1. Intent & Why

The existing Tauri v2 desktop build (`src-tauri/` + React 19 UI + WebView2) shrunk the binary footprint dramatically compared to Electron, yet still launches `msedgewebview2.exe` child processes (~120–180 MB runtime RAM), maintains two parallel language stacks (TypeScript domain/UI logic + Rust core), and serializes state across JSON IPC boundaries. Meanwhile, ~250 KB of tested business logic (`models.rs`, `path_guard.rs`, `storage.rs`, `git.rs`, `gh_cli.rs`, `github.rs`) in `src-tauri/src/` already has **zero coupling to Tauri or WebView2** and compiles under `#![forbid(unsafe_code)]`.

This design migrates **GitHub Contribution Filler** to a **100% Pure Rust Native Windows Desktop Application** powered by **`iced 0.14`** (`wgpu` DirectX 12 hardware acceleration with `tiny-skia` software fallback):
1. **Zero WebView2 Runtime:** No `msedgewebview2.exe`, no HTML/CSS/JS runtime, ~25–45 MB working-set RAM, instant launch, and **0% idle CPU/GPU** (the frame clock subscription runs strictly while animations are active).
2. **Single Source of Truth in Rust:** Extract backend services + pure domain logic (`calendar`, `draft`, `autofill`, `workflow`) into `crates/core` (`git-canvas-core`), eliminating TS↔Rust parity drift and JSON IPC overhead forever.
3. **Full Preservation of the Three-Zone Timeline Studio & 12 Audited Fixes:**
   - **Top-Left — `Contributor` (`ContributorZone`):** Unified single-border card pairing `HeatmapCanvas` (dual-cached 53×7 interactive grid) with `PaintToolbar`.
   - **Bottom-Left — `Progress` (`ProgressWorkspace`):** Interactive 5-step horizontal timeline (`ProgressTimeline`) + contextual single-step stage (`StepSync`, cohesive `StepRepo`, `StepPaint`, `StepCommits`, `StepPush`), retiring `AccountBar` and `SettingsDrawer`.
   - **Right Column — `Guide` (`GuideZone` + `TargetRepoCard`):** Contextual step explanation paired with the persistent `REPO ĐÍCH` card, collapsing cleanly at `< 1120px` into a modal overlay drawer triggered from `SlimHeader`.
4. **Dual Pure-Rust Windows Packaging:** Produce both **`GitHub Contribution Filler Portable 1.0.0.exe`** and **`GitHub Contribution Filler Setup 1.0.0.exe`** (NSIS current-user installer) via `cargo xtask dist-win` — zero Node.js, zero Vite, zero WebView2 bootstrapper — and retire all legacy Tauri/Node/React/Express files at the final task.

---

## 2. Goals, Non-Goals, and Anti-Goals (Security & Compatibility Invariants)

### Goals
1. **Complete Preservation of Security Invariants (`#![forbid(unsafe_code)]` across all workspace crates):**
   - `SA-01..SA-05` repository path guard (`path_guard.rs` + `storage.rs`: blocks drive roots, UNC/device prefixes, protected app/storage/Windows roots, symlink traversal).
   - 4-Layer Safe Push (`git.rs`: strictly zero `--force`, zero `git reset --hard`, zero `git clean`, local branch commit append + fast-forward/upstream push only).
   - Hardened subprocess spawning (`CREATE_NO_WINDOW = 0x08000000`, `kill_on_drop(true)`, `GIT_TERMINAL_PROMPT=0`, blocked `gh auth token`).
   - **RAM-only PAT:** Personal Access Token stays exclusively in memory (`StepSync` form buffer -> passed to `fetch_contributions`, explicitly cleared/dropped on finish or auth-mode switch), never persisted to `.tool-config.json`, never logged, and stripped by `redact_secrets`.
   - **Strict External Navigation & Avatar Gating:**
     - `is_allowed_external_url`: allows only `https://github.com/...` and `https://docs.github.com/...` with empty username/password and no custom port; opened via `open::that_detached`.
     - `is_allowed_avatar_url`: allows only `https://avatars.githubusercontent.com/...` (https, no creds, no custom port), fetched with a **512 KiB** body cap and graceful monogram fallback.
   - **Zero Open TCP Ports:** App never binds `127.0.0.1` or `localhost`; single-instance lock uses a Windows Named Mutex (`single-instance` crate).
2. **100% Storage & Upgrade Compatibility:**
   - Resolve config/history directory via `dirs::data_dir()`:
     - Release: `%APPDATA%\com.thuantran.github-contribution-filler`
     - Debug: `%APPDATA%\com.thuantran.github-contribution-filler-dev`
   - Preserve exact schemas for `.tool-config.json` and `.tool-history.json` (`BatchRecord` undo stack) and default repo path `%USERPROFILE%\Documents\ContributionFiller\contribution-repo`.
3. **100% Behavioral & UX Parity (3-Zone Timeline Studio + 12 Fixes):**
   - Preserve all Vietnamese UI copy and key button labels (`Fetch GitHub`, `Gắn Repo này`, `Khởi tạo Repo mới`, `Lưu Author Local`, `Lưu Origin`, `Auto-fill ô trống…`, `Tạo Dry-run Preview`, `Tạo Empty Commits (Local Only)`, `Giữ để Undo`, `Lưu khung giờ & message`, `Tải lại trạng thái`, `Giữ để Push`, `Thử lại`).
   - Separate milestone completion (`step.state == Done`) from active stage switching (`selected_step_id`): passive graph painting or year switches **never** yank the user off their active step.
   - Preserve audit guards: `status_unconfirmed` recovery after failed `execute`/`undo`, `repo_path_unbound` locking **both** Author and Origin saves, `config_loaded` save locks, `> 500` large-batch confirmation, `HoldConfirmButton` for Push / Undo / Clear draft, compact Step 4 repo/email warning for `< 1120px` viewports, and accurate post-push 4-item Step 5 checklist.

### Non-Goals
- Preserving Node.js, React, Express, Vite, or Tauri IPC after Task 9 retirement.
- Supporting macOS/Linux OS packaging in this milestone (portable Rust code stays clean, packaging targets Windows x64 MSVC).
- Replacing system Git/GitHub CLI binaries with `libgit2` (existing hardened `git.rs` + `gh_cli.rs` CLI wrappers remain authoritative).

### Anti-Goals (Must Never Happen)
- **Never** modify, commit to, reset, or package `e:\luyentaphe\portfolio\Tool\contribution-repo` (real user repo, 17 commits).
- **Never** run `git push`, `git reset --hard*`, or `git clean -f*`.
- **Never** poll `window::frames()` at 60Hz when the UI has no active animations (`0%` idle CPU/GPU rule).
- **Never** re-introduce `unsafe` code anywhere in `crates/core`, `crates/desktop`, or `crates/xtask`.
- **Never** trigger auto-push or bypass `HoldConfirmButton` for Push, Undo, or Clear draft.

---

## 3. Cargo Workspace & Dependencies

```text
Tool/
├── Cargo.toml                  # Workspace root (resolver = "2", members: core, desktop, xtask)
├── .cargo/config.toml          # [alias] xtask = "run --package xtask --"
├── crates/
│   ├── core/                   # git-canvas-core (#![forbid(unsafe_code)])
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── models.rs       # Shared DTOs (100% schema-compatible with existing JSON files)
│   │       ├── path_guard.rs   # SA-01..SA-05, redact_secrets, CLI resolution
│   │       ├── storage.rs      # Atomic JSON storage, backup_corrupt_file, StorageService
│   │       ├── git.rs          # Safe git operations, 4-Layer Safe Push, commit planner
│   │       ├── gh_cli.rs       # Hardened gh CLI wrapper + evaluate_email_match
│   │       ├── github.rs       # GraphQL + public HTML fetcher + build_http_client
│   │       ├── services.rs     # AppServices (migrated commands *_impl + security/path helpers)
│   │       ├── calendar.rs     # 53x7 calendar grid, quartile levels, keyboard neighbor lookup
│   │       ├── draft.rs        # Lock math, paint/brush helpers, guards, schedule validation
│   │       ├── autofill.rs     # Density/weekend generator with injectable RNG
│   │       └── workflow.rs     # WorkflowSession reducer, ActivityKind, TargetRepoMeta
│   ├── desktop/                # git-canvas-desktop (#![forbid(unsafe_code)])
│   │   ├── Cargo.toml
│   │   ├── build.rs            # winresource (build/icon.ico + PE metadata + DPI-Aware v2 manifest)
│   │   ├── assets/brand.svg    # Copied from public/favicon.svg before Task 9 cleanup
│   │   └── src/
│   │       ├── main.rs         # windows_subsystem = "windows", single-instance guard, iced boot
│   │       ├── app.rs          # App state, Message, async Task wiring, version_guard, ToastStack
│   │       ├── theme.rs        # GitHub Dark palette, Segoe UI / Consolas fonts, spacing tokens
│   │       ├── anim.rs         # Frame-driven motion state (0% CPU when settled) + reduced_motion
│   │       ├── icons.rs        # Embedded SVG handles & step/status vector helpers
│   │       ├── widgets/
│   │       │   ├── mod.rs
│   │       │   ├── heatmap.rs  # Dual-cached 53x7 Canvas, drag paint, arrow nav, tooltip
│   │       │   ├── hold_button.rs # HoldConfirmButton (900ms/1100ms, cancel on leave/blur/Esc)
│   │       │   └── timeline.rs # 5-step ProgressTimeline with sliding active ring & flowing bars
│   │       └── views/
│   │           ├── mod.rs
│   │           ├── slim_header.rs      # ~36px header + auth chip + <1120px Guide trigger
│   │           ├── paint_toolbar.rs    # Brush selector, only-empty toggle, hold-clear, Auto-fill
│   │           ├── target_repo_card.rs # Persistent REPO ĐÍCH card + animated transfer + alerts
│   │           ├── guide_zone.rs       # Responsive >=1120px sidebar vs <1120px modal drawer
│   │           ├── autofill_modal.rs   # Modal dialog for Auto-fill date/density/range config
│   │           └── steps/
│   │               ├── mod.rs
│   │               ├── step_sync.rs         # Step 1: gh/Public/PAT + year + Fetch GitHub
│   │               ├── step_repo.rs         # Cohesive Step 2: Repo + Author + Origin
│   │               ├── step_paint.rs        # Step 3: Draft summary + Auto-fill + next CTA
│   │               ├── step_commits.rs      # Step 4: Preview table, Execute, Undo, ScheduleSettings
│   │               └── step_push.rs         # Step 5: 4-item checklist, HoldConfirmButton Push
│   └── xtask/                  # Pure Rust release packager (#![forbid(unsafe_code)])
│       ├── Cargo.toml
│       └── src/main.rs         # cargo xtask dist-win: release build + NSIS + atomic release/ swap
├── packaging/
│   └── installer.nsi           # Current-user NSIS script (Start Menu, Uninstall, zero WebView2)
├── build/
│   ├── icon.ico
│   └── icon.png
└── tests/fixtures/contract-vectors.json
```

### Dependency Manifest Summary
- **Workspace `[profile.release]`:** `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.
- **`crates/core`:** `serde = "1"`, `serde_json = "1"`, `reqwest = { version = "0.13", default-features = false, features = ["json", "native-tls", "system-proxy"] }`, `tokio = { version = "1", features = ["process", "time", "sync", "io-util", "fs", "macros", "rt-multi-thread"] }`, `regex = "1"`, `uuid = { version = "1", features = ["v4"] }`, `chrono = { version = "0.4", features = ["clock"] }`, `url = "2"`, `rand = "0.9"` (dev-dep `tempfile = "3"`).
- **`crates/desktop`:** `git-canvas-core = { path = "../core" }`, `iced = { version = "0.14", features = ["tokio", "canvas", "svg", "image", "wgpu", "tiny-skia"] }`, `tokio = { version = "1", features = ["sync", "time", "rt-multi-thread"] }`, `rfd = "0.15"`, `open = "5"`, `single-instance = "0.3"`, `dirs = "6"`, `url = "2"`, `chrono = { version = "0.4", features = ["clock"] }`; `[build-dependencies]`: `winresource = "0.1"`.
- **`crates/xtask`:** `sha2 = "0.10"`, `serde = "1"`, `serde_json = "1"` (dev-dep `tempfile = "3"`).

*(Exact minor crates.io patch resolutions will be verified by `cargo check` in Tasks 1–3.)*

---

## 4. Deep-Module Architecture (4 Deep Modules + Pure Domain Layer)

### 4.1 Module 1 — `crates/core` Pure Backend & Domain Layer (`calendar`, `draft`, `autofill`, `workflow`, `services`)
- **`services.rs`:** Houses `AppServices` (migrated `AppState` + the pure async `*_impl` logic from `src-tauri/src/commands.rs`: `commits_preview`, `commits_execute`, `commits_undo`, `commits_history`, `github_account`, `github_repos`, `github_contributions`, `repo_get_config`, `repo_save_config`, `repo_status`, `repo_init`, `repo_author`, `repo_remote`, `repo_push`, `validate_picked_folder_path`) plus `resolve_storage_dir`, `resolve_protected_roots`, `is_allowed_external_url`, `is_allowed_avatar_url`, and `fetch_avatar_bytes` (strictly checking URL allowlist and max `512 * 1024` bytes).
- **`calendar.rs`:** Exact Rust port of `src/utils/calendar.ts` (`YearOption::LastYear | YearOption::Specific(i32)`, `get_range_for_year`, `get_year_options`, `find_adjacent_grid_cell`, `build_calendar_grid`, quartile thresholds `[1, 3, 6]` / `[1, 2, 3]` / ceil quartiles, non-overlapping `month_labels` with `>= 2` week spacing).
- **`draft.rs`:** Exact Rust port of `src/utils/draft.ts` (`paint_cell`, `apply_brush`, `contribution_lock_from`, `visible_plan_from`, `auto_fill_changed_nothing`, `preview_input_key`, `keep_for_repo`, `is_large_batch_confirmed`, `boot_fetch_request`, `startup_identity`, `is_repo_path_unbound`, `is_author_save_disabled`, `is_origin_save_disabled`, `is_batch_pushed`, `validate_schedule`). Note: Because local Rust calls replace HTTP fetches, `recover_failed_mutation` triggers whenever `execute_commit_plan` or `undo_last_batch` returns `Err(_)`, clearing preview, marking `status_unconfirmed = true`, and forcing a fresh `get_repo_status` check before re-enabling Execute/Undo.
- **`autofill.rs`:** Exact port of `generate_auto_fill_draft` accepting `rng: &mut impl FnMut() -> f64` (`0.45` weekend multiplier, `f64::powf(1.35)` distribution bias, clamped to visible `range_start..=range_end` and `<= today`) so unit tests are 100% deterministic.
- **`workflow.rs` (`WorkflowSession` Reducer):**
  - `WorkflowStepId`: `u8` (`1..=5`, or newtype/enum `StepId { Sync = 1, Repo = 2, Paint = 3, Commits = 4, Push = 5 }`).
  - `ActivityKind`: `Sync | Repo | Schedule | Preview | Execute | Undo | Push`.
    - `activity_step`: `Sync -> 1`, `Repo -> 2`, `Schedule | Preview | Execute | Undo -> 4`, `Push -> 5`.
    - Running precedence (`running_activity()`): `Push > Execute > Undo > Preview > Repo > Schedule > Sync`.
    - `is_repo_busy()`: true if any of `Repo | Schedule | Preview | Execute | Undo | Push` has count `> 0` (locks painting & all forms even during 120s push, while `Sync`-only leaves graph interactive).
  - Non-yanking selection state machine:
    - `settle_startup(computed_next_step_id)`: runs **at most once** before `startup_applied || user_selected`.
    - `select_step(step_id)`: sets `selected_step_id`, `user_selected = true`, computes `direction` (`+1` forward / `-1` backward).
    - `advance_after_execute()`: moves `4 -> 5` cleanly only on commit creation success.
    - `focus_repo_step(target)`: moves to Step 2, increments `repo_focus.seq`, tells `StepRepo` to focus `repo` or expand+focus `origin`.
    - `activity_start` clears `failed_step_id`; `activity_end(kind, ok=false)` sets `failed_step_id = Some(activity_step(kind))` **without** being wiped by a concurrent background `Sync` ending `ok=true`!
  - `resolve_target_repo_meta(status, repos)`:
    - Delegates GitHub URL parsing **directly** to `git::extract_github_repo_label` (zero duplicate regex logic!), guaranteeing strict rejection of `evil-github.com`, credentials in URL, and `..`/`.` traversal.
    - Non-GitHub remotes preserve `display_remote = Some(remote_url.clone())`, `github_web_url = None`, `visibility = Unknown`.
    - Splits `status.repo_path` into `repo_parent_path` (including trailing separator) + `repo_leaf_name` for leaf-preserving UI display.

### 4.2 Module 2 — Cohesive `StepRepo` (`crates/desktop/src/views/steps/step_repo.rs`)
- Combines **Repo Path** (text input `"repo-path-input"`, `Chọn thư mục…` via `rfd::AsyncFileDialog::pick_folder` + `validate_picked_folder_path`, `Gắn Repo này`, `Khởi tạo Repo mới`), **Git Author/Email** (`name`, `email`, live `gh_cli::evaluate_email_match` status card + 1-click Noreply button, `Lưu Author Local`), and **GitHub Origin** (`editing_origin` toggle, input `"origin-url-input"`, `gh` repository quick-pick list, `Tải lại DS repo`, visible `repos_error` callout, `Lưu Origin`).
- Both `Lưu Author Local` and `Lưu Origin` enforce the unified guard `!config_loaded || busy || !status.is_git_repo || repo_path_unbound` with an inline reminder when the user edited the repo path box without clicking `Gắn Repo này`.
- `focus_repo_step(Repo | Origin)` handles `editing_origin = true` automatically and returns `iced::widget::operation::focus("repo-path-input" | "origin-url-input")`.

### 4.3 Module 3 — Unified Responsive `GuideZone` & `TargetRepoCard` (`guide_zone.rs`, `target_repo_card.rs`)
- Uses `iced::widget::responsive` on the workspace body:
  - Width **`>= 1120.0`**: Two-column layout (`FillPortion` / `Fill` left + fixed `336px` sticky right `GuideZone`), automatically clearing `guide_drawer_open = false` if previously open.
  - Width **`< 1120.0`** (down to `960×680`): Single-column layout; `GuideZone` renders a right-pinned modal overlay drawer above a dark scrim when `guide_drawer_open == true` (toggled from `SlimHeader`, closed on backdrop click, `Esc`, button `Đóng`, viewport widening `>= 1120.0`, or jumping to Step 2 via `[Đổi]` / `"Cài đặt ở Bước 2 →"`).
- `TargetRepoCard` stays persistent in `GuideZone`:
  - Renders local path (`repo_parent_path` ellipsized + `repo_leaf_name` bold/preserved) and active branch badge.
  - Shows animated `Local → GitHub` chevron indicator while pushing, and one-shot green pulse upon push completion.
  - Displays `owner/repo` (or non-GitHub `remote_url`), `Private`/`Public` visibility pill, safe `Mở trên GitHub ↗` button (gated by `is_allowed_external_url`), `[Đổi]` button -> Step 2 Origin focus, `AnimatedNumber` for `total_commit_count` and `↑ ahead_count chờ push`, email & working-tree cleanliness status pills, plus automatic **Private repo reminder** (*"Repo Private chỉ hiện ô xanh trên hồ sơ nếu GitHub đã bật 'Include private contributions'"*).

### 4.4 Module 4 — Single-Border `ContributorZone` (`HeatmapCanvas` + `PaintToolbar`)
- One unified `.panel-card` (`#161b22` background, `1px` `#30363d` border, zero nested border) containing:
  1. Top bar (`Biểu đồ Đóng góp` + synced username/total/year summary).
  2. `HeatmapCanvas` (`iced::widget::canvas::Canvas`):
     - Two `canvas::Cache` instances: `grid_cache` (cleared only when `CalendarGrid`, selection, or theme changes) and `overlay_cache` (cleared on cursor move or keyboard focus change — hover/drag never rebuilds all 371 cells).
     - Responsive sizing fitting 53 week columns cleanly down to `960px` (or graceful horizontal scroll only if container falls below minimum cell size `10px`).
     - Left-click & drag paints using `last_painted_date` dedupe; right-click or brush `0` erases draft; locked cells (`!in_range || is_future || (only_empty_cells && existing_count > 0)`) are skipped visibly.
     - Keyboard focus & `ArrowUp/Down/Left/Right` navigation (`calendar::find_adjacent_grid_cell`), `Space`/`Enter` paint current brush.
     - Floating Vietnamese tooltip showing date, existing commits, draft `+N`, total, and lock reason.
  3. `1px` hairline horizontal divider (`#30363d`).
  4. `PaintToolbar`: Brush presets (`0 Xóa`, `1`, `2`, `3`, `4`, custom stepper), `Chỉ tô ô trống` checkbox (`only_empty_cells`), `HoldConfirmButton` `Xóa draft`, and `Auto-fill…` button.

---

## 5. Motion Engine, Custom Widgets & Step Views

### 5.1 Frame-Gated Motion Engine (`crates/desktop/src/anim.rs`)
- **0% Idle CPU/GPU Guarantee:** `App::subscription` attaches `iced::window::frames()` **strictly when `anim.is_active()` returns `true`** (or a `HoldConfirmButton` hold timer / active indeterminate spinner is running). When idle, no frame messages fire.
- Driven animations:
  - `active_ring_x`: critically-damped spring interpolating between node centers `0..4`.
  - `stage_slide`: cubic-eased `0.22s` horizontal slide (`±24px * direction`) inside a container with `.clip(true)` (no horizontal scrollbar flicker).
  - `animated_commits` & `animated_ahead`: smooth integer interpolation on `TargetRepoCard` (`step(0)` instant when `reduced_motion` is true).
  - `push_success_glow`: single `1.0s` highlight decaying once (`iteration = 1`, WCAG 2.3.1), disabled under `reduced_motion`.
  - `spinner_phase`: slow continuous loop only while `running_activity().is_some()` (`1.0s` normal, `6.0s` in `reduced_motion`).
  - `toast_progress`: toast entry/exit slide & fade + auto-dismiss tracking.

### 5.2 Custom `HoldConfirmButton` (`crates/desktop/src/widgets/hold_button.rs`)
- Pure `iced::advanced::Widget` (no `unsafe`) supporting danger (`Giữ để Push` `1100ms`, `Giữ để Undo` `900ms`, `Xóa draft` `900ms`) and disabled states:
  - Tracks pointer press, renders smooth left-to-right progress fill underneath Vietnamese label + `"Giữ thêm..."` feedback.
  - **Strict Cancellation Rules:** Immediately resets progress to `0.0` on pointer release before 100%, cursor moving outside widget bounds, window losing focus (`window::Event::Unfocused`), or `Escape` key press.

### 5.3 Interactive `ProgressTimeline` (`crates/desktop/src/widgets/timeline.rs`)
- Renders 5 step nodes (`1 Đồng bộ`, `2 Repo đích`, `3 Tô biểu đồ`, `4 Tạo commit`, `5 Push GitHub`) separated into:
  - Fixed `36×36` circular indicator (`done` green check, `running` spinner ring, `failed` `#f85149` alert circle, `current`/`upcoming` step number) + animated sliding ring overlay (`active_ring_x`).
  - Connector bars between nodes (`filled`, `empty` dashed, or animated `flowing` chevrons during active ops when `!reduced_motion`).
  - Label + contextual badge (`@user`, `Local only` / `GitHub ✓`, `+N`, `↑N`), plus live activity status text below (`Đang tải biểu đồ GitHub…`, `Đang push lên GitHub…`, etc.).

### 5.4 Step Views (`StepSync`, `StepRepo`, `StepPaint` + `AutoFillModal`, `StepCommits` + `ScheduleSettings`, `StepPush`)
- Exact mapping of the Three-Zone design doc:
  - **Step 1 (`StepSync`):** Segmented source buttons (`gh Keyring`, `Public`, `PAT (RAM)`) + `Làm mới gh`; username input; secure masked PAT input (`secure(true)`) with explicit *"Chỉ giữ trong RAM, xóa ngay khi đổi chế độ hoặc thoát app"* warning; year `<pick_list>`; `Fetch GitHub` button; `"Tiếp sang Bước 2 →"` CTA when matched sync exists.
  - **Step 2 (`StepRepo`):** Cohesive module per Section 4.2 + `"Tiếp sang Bước 3: Tô biểu đồ →"`.
  - **Step 3 (`StepPaint`):** Live `{planned_commit_total} commit trên {planned_day_count} ngày` counter (or empty guidance), `lock_unverified` warning callout if `only_empty_cells && matched_sync.is_none()`, `Auto-fill ô trống…` modal trigger, `"Tới Bước 4: Xem trước & Tạo commit →"` CTA.
  - **Step 4 (`StepCommits`):** Compact 1-line warning banner with `"Mở Bước 2 →"` whenever `!repo_ready || email_mismatch` (critical on `< 1120px` when `GuideZone` drawer is closed); `Tạo Dry-run Preview` + `Tạo Empty Commits (Local Only)` + `HoldConfirmButton` `Giữ để Undo`; `status_unconfirmed` amber warning with `Tải lại trạng thái`; `> 500` large-batch confirmation checkbox (`exceeds_safe_threshold`); 250-row scrollable preview table; copyable/readable manual git inspection commands; collapsible `ScheduleSettings` (`Khung giờ Commit & Mẫu Message` — `start_hour`, `end_hour`, `message_templates`, `Lưu khung giờ & message`).
  - **Step 5 (`StepPush`):** Accurate 4-item checklist (1. `repo` đã init + branch hợp lệ, 2. Working tree sạch — all gated by `status.is_git_repo` so an uninitialized dir never shows a false green tick, 3. Origin URL đã cấu hình, 4. Có commit `ahead_count > 0` **or** giữ trạng thái xanh `"Đã đồng bộ toàn bộ commit lên GitHub"` sau khi vừa push xong); `blockedNotice` with `"Tới Bước 2 →"`; `HoldConfirmButton` `Giữ để Push` (1100ms); post-push success box + `"Fetch lại biểu đồ GitHub"` button.

---

## 6. 10 Audited Technical & Windows Native Traps (with Mitigations)

| # | Trap / Risk | Concrete Mitigation Baked Into Plan |
|---|---|---|
| 1 | **`CARGO_MANIFEST_DIR` & `contract-vectors.json` path shift** (`src-tauri/src/` depth 2 -> `crates/core/src/` depth 3) | Update `include_str!("../../../tests/fixtures/contract-vectors.json")` and workspace-root helpers (`parent().parent()`) in Task 1; keep test tempdirs inside workspace `target/`. |
| 2 | **`iced 0.14` API changes vs 0.13** (`iced::application(boot, update, view)`, `widget::operation::focus(id)`, `window::frames()`) | Pin `iced = "0.14"` in `crates/desktop/Cargo.toml` and verify builder/widget signatures directly at Task 3 compile time. |
| 3 | **60fps polling draining battery/GPU while idle** | Gate `iced::window::frames()` strictly on `state.needs_animation_frames()` (returns `false` when settled). |
| 4 | **`HoldConfirmButton` stuck/accidental trigger** on mouse drag-out, Alt-Tab blur, or `Esc` | Cancel hold immediately on `CursorMoved` outside bounds, `window::Event::Unfocused`, and `keyboard::Event::KeyPressed(Escape)`. |
| 5 | **Config & Undo history lost on Tauri -> Pure Rust upgrade** | Resolve `%APPDATA%\com.thuantran.github-contribution-filler` (`-dev` in debug) via `dirs::data_dir()`, matching Tauri v2's `identifier` directory byte-for-byte. |
| 6 | **Multiple app instances or banned localhost IPC port** | Use `single-instance` Windows Named Mutex (still `#![forbid(unsafe_code)]` in user crates) + show crisp `rfd::MessageDialog` if already running. |
| 7 | **Main UI thread freeze during Win32 folder picker or network drive `canonicalize`** | Use `rfd::AsyncFileDialog` asynchronously via `iced::Task::perform` and offload `validate_picked_folder_path` onto `tokio::task::spawn_blocking`. |
| 8 | **Missed `F-H1` status_unconfirmed guard after removing HTTP `TransportError`** | Treat any `Err(_)` returned from `execute_commit_plan` or `undo_last_batch` inside `App` as ambiguous disk/git mutation state: clear preview, set `status_unconfirmed = true`, and automatically reload `get_repo_status`. |
| 9 | **Blank console window flash, blurry HiDPI, missing `.ico`, or VM GPU init failure** | `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`, `winresource` embedding `build/icon.ico` + Per-Monitor DPI-Aware v2 XML manifest, plus `iced` `["wgpu", "tiny-skia"]` software fallback. |
| 10 | **Packaging regression without Node (`npm run dist:win`)** | Implement pure Rust `crates/xtask` (`cargo xtask dist-win`) reusing the proven atomic `release.tmp` -> `release.old` -> `release` swap, SHA-256 checksums, `MAX_EXE_BYTES`, and NSIS auto-discovery (including `%LOCALAPPDATA%\tauri\NSIS\makensis.exe`). |

---

## 7. Side-by-Side Build & Final Retirement Plan (Task 9)

- **Tasks 1–8 (Safe Parallel Construction):** Build and test `crates/core`, `crates/desktop`, and `crates/xtask` without deleting `src-tauri/`, `src/`, `server/`, or `package.json`, allowing direct contract vector checks and side-by-side comparison of UI copy/behavior.
- **Task 9 (Clean Retirement to 100% Pure Rust):** Once `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo xtask dist-win`, and live Windows RAM/WebView2/UI verification all pass, use `git rm` to retire `src-tauri/`, `src/`, `server/`, `package.json`, `package-lock.json`, `tsconfig*.json`, `vite.config.ts`, `index.html`, `scripts/`, and `tests/*.test.ts` (preserving `tests/fixtures/contract-vectors.json`, `build/icon.ico`, `build/icon.png`, and `docs/`), update `.gitignore` and `README.md`, and re-run the entire verification suite cleanly.
