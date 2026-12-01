# Native Rust `iced 0.14` Three-Zone Studio Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Migrate **GitHub Contribution Filler** from Tauri v2 (WebView2 + React) to a **100% Pure Rust Native Windows Desktop Application** using **`iced 0.14`** (`wgpu` DirectX 12 + `tiny-skia` software fallback) implementing the complete **Three-Zone Timeline Studio** (**Contributor**, **Progress**, **Guide**), with zero `msedgewebview2.exe` processes, ~25–45 MB working-set RAM, dual Windows packaging (`Portable .exe` + `Setup .exe` via NSIS), and complete retirement of legacy Web/Node/Tauri layers in Task 9.

**Architecture:** Extract all non-UI Rust services (`models`, `path_guard`, `storage`, `git`, `gh_cli`, `github`, `services`) plus pure domain modules (`calendar`, `draft`, `autofill`, `workflow`) into `crates/core` (`git-canvas-core`). Build the `iced 0.14` GUI in `crates/desktop` (`git-canvas-desktop`) with dual-cached `HeatmapCanvas`, `HoldConfirmButton`, 5-step `ProgressTimeline`, frame-gated animation engine (`0%` idle CPU), cohesive `StepRepo`, and responsive `< 1120px` `GuideZone` drawer. Implement pure-Rust Windows release orchestration in `crates/xtask` (`packaging/installer.nsi`). Construct side-by-side through Task 8, then retire Tauri/Node/React/Express cleanly in Task 9.

**Tech Stack:** Rust `1.100.1` (`stable-x86_64-pc-windows-msvc`), `#![forbid(unsafe_code)]`, `iced 0.14` (`tokio`, `canvas`, `svg`, `image`, `wgpu`, `tiny-skia`), `tokio`, `reqwest`, `rfd`, `open`, `single-instance`, `dirs`, `winresource`, NSIS (`makensis.exe`).

**Spec:** [2026-12-01-native-rust-iced-studio-design.md](file:///e:/luyentaphe/portfolio/Tool/docs/superpowers/specs/2026-12-01-native-rust-iced-studio-design.md)

---

## Global Constraints

- **Workspace Safety & Git:** Never modify, commit to, reset, or package `e:\luyentaphe\portfolio\Tool\contribution-repo` (real user repo, 17 commits). Never run `git push`, `git clean -f*`, or `git reset --hard*`.
- **Shell Compatibility (Windows PowerShell 5.1):** Chain commands using `; if ($LASTEXITCODE -eq 0) { ... }` — never `&&`.
- **Security Invariants:**
  - Every crate root (`crates/core/src/lib.rs`, `crates/desktop/src/main.rs`, `crates/xtask/src/main.rs`) **must** begin with `#![forbid(unsafe_code)]`.
  - Preserve `SA-01..SA-05`, 4-Layer Safe Push, `CREATE_NO_WINDOW`, `kill_on_drop(true)`, `GIT_TERMINAL_PROMPT=0`, blocked `gh auth token`, `redact_secrets`, `is_allowed_external_url`, `is_allowed_avatar_url` (max `512 KiB`), and RAM-only PAT (explicitly dropped/cleared on completion, mode switch, or shutdown).
  - Never open localhost TCP ports; use `single-instance` Named Mutex + `%APPDATA%\com.thuantran.github-contribution-filler` (`-dev` in debug) for 100% upgrade compatibility.
- **UI & Motion Invariants:**
  - Preserve exact Vietnamese copy and button labels: `Fetch GitHub`, `Gắn Repo này`, `Khởi tạo Repo mới`, `Lưu Author Local`, `Lưu Origin`, `Auto-fill ô trống…`, `Tạo Dry-run Preview`, `Tạo Empty Commits (Local Only)`, `Giữ để Undo`, `Lưu khung giờ & message`, `Tải lại trạng thái`, `Giữ để Push`, `Thử lại`.
  - **0% Idle CPU/GPU:** Subscribe to `iced::window::frames()` **only** when animations/holds/spinners are active.
- **Green Verification Gate:** Every task ends with `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` exiting `0` (plus `npm test` untouched until Task 9 retires JS/TS).

## Review Focus

1. **Non-yanking stage transitions:** Passive graph painting in Step 3 (`planned_commit_total: 0 -> 3`), changing the year in Step 1, or typing in Step 2 must **never** change `selected_step_id`. Only `settle_startup` (once), explicit step/CTA selection, or `advance_after_execute` (`4 -> 5`) transitions stages — pinned in Task 2 (`workflow.rs` tests).
2. **Concurrent `Sync` vs failure retention & `Schedule` step mapping:** Background `Sync` finishing `ok=true` must not erase `failed_step_id == Some(2)` from a failed `Repo` operation; saving commit hours (`ActivityKind::Schedule`) maps to Step 4 and `is_repo_busy()` locks painting during `Push` — pinned in Task 2 (`workflow.rs` tests).
3. **`repo_path_unbound` locks BOTH Author & Origin saves + `status_unconfirmed` recovery:** Typing an unbound path disables both `Lưu Author Local` and `Lưu Origin`, and any failed `execute_commit_plan` / `undo_last_batch` marks `status_unconfirmed = true` and reloads repo status — pinned in Tasks 2, 6, and 7.
4. **Strict external URL & `TargetRepoMeta` parity:** `resolve_target_repo_meta` delegates directly to `git::extract_github_repo_label` (blocking `evil-github.com` and `octo/..`), preserves non-GitHub `display_remote` with `github_web_url = None`, and `is_allowed_external_url` / `is_allowed_avatar_url` enforce strict HTTPS host/no-creds checks — pinned in Tasks 1 & 2.
5. **Dual-Viewport (`1360×900` & `960×680`) + Zero `msedgewebview2.exe` Live Verification:** Verify modal drawer dismissal on `< 1120px` jumps, `HoldConfirmButton` cancellation on cursor-exit/blur/`Escape`, `StepCommits` 1-line repo/email blocker, `0` WebView2 processes, low idle CPU, and `WorkingSet` RAM < 80 MB — pinned in Task 8.

---

## File Structure

- **Create (Tasks 1–2 — `crates/core`):**
  - `Cargo.toml` (workspace root), `.cargo/config.toml`
  - `crates/core/Cargo.toml`, `crates/core/src/{lib.rs,models.rs,path_guard.rs,storage.rs,git.rs,gh_cli.rs,github.rs,services.rs,calendar.rs,draft.rs,autofill.rs,workflow.rs}`
- **Create (Tasks 3–7 — `crates/desktop`):**
  - `crates/desktop/Cargo.toml`, `crates/desktop/build.rs`, `crates/desktop/assets/brand.svg`
  - `crates/desktop/src/{main.rs,app.rs,theme.rs,anim.rs,icons.rs}`
  - `crates/desktop/src/widgets/{mod.rs,heatmap.rs,hold_button.rs,timeline.rs}`
  - `crates/desktop/src/views/{mod.rs,slim_header.rs,paint_toolbar.rs,target_repo_card.rs,guide_zone.rs,autofill_modal.rs}`
  - `crates/desktop/src/views/steps/{mod.rs,step_sync.rs,step_repo.rs,step_paint.rs,step_commits.rs,step_push.rs}`
- **Create (Task 8 — Packaging):**
  - `crates/xtask/Cargo.toml`, `crates/xtask/src/main.rs`
  - `packaging/installer.nsi`
- **Keep Shared Assets:** `build/icon.ico`, `build/icon.png`, `tests/fixtures/contract-vectors.json`, `docs/**`
- **Retire in Task 9 (`git rm`):** `src-tauri/`, `src/`, `server/`, `package.json`, `package-lock.json`, `tsconfig.json`, `tsconfig.server.json`, `tsconfig.tests.json`, `vite.config.ts`, `index.html`, `public/`, `scripts/`, `tests/*.test.ts`
- **Update in Task 9:** `.gitignore`, `README.md`

---

### Task 1: Workspace Root & Extract `crates/core` Services

**Files:**
- Create: `Cargo.toml`, `.cargo/config.toml`, `crates/core/Cargo.toml`, `crates/core/src/lib.rs`, `crates/core/src/services.rs`
- Copy & Adapt from `src-tauri/src/`: `crates/core/src/{models.rs,path_guard.rs,storage.rs,git.rs,gh_cli.rs,github.rs}`

**Interfaces (Produces):**
```rust
// crates/core/src/services.rs
pub struct AppServices {
    pub storage: StorageService,
    pub gh: GhService,
    pub http_client: reqwest::Client,
    pub repo_mutex: Arc<tokio::sync::Mutex<()>>,
}

pub fn resolve_storage_dir(app_data_dir: &Path, is_debug: bool) -> PathBuf;
pub fn resolve_protected_roots(
    is_debug: bool,
    exe_dir: Option<PathBuf>,
    resource_dir: Option<PathBuf>,
    storage_dir: &Path,
) -> (PathBuf, Vec<PathBuf>);
pub fn is_allowed_external_url(raw: &str) -> bool;
pub fn is_allowed_avatar_url(raw: &str) -> bool;
pub async fn fetch_avatar_bytes(client: &reqwest::Client, raw_url: &str) -> Result<Vec<u8>, String>;

pub fn validate_picked_folder_path(storage: &StorageService, chosen: Option<PathBuf>) -> PickFolderResponse;
pub async fn commits_preview_service(state: &AppServices, entries: Vec<CommitEntryInput>, start_hour: Option<i32>, end_hour: Option<i32>, message_templates: Option<Vec<String>>) -> Result<PreviewResponse, String>;
pub async fn commits_execute_service(state: &AppServices, repo_path: Option<String>, commits: Vec<PlannedCommit>, confirm_large_batch: bool) -> Result<ExecuteResponse, String>;
pub async fn commits_undo_service(state: &AppServices, repo_path: Option<String>) -> Result<UndoResponse, String>;
pub async fn commits_history_service(state: &AppServices) -> Vec<BatchRecord>;
pub async fn github_account_service(state: &AppServices, force_refresh: bool) -> GitHubAccountStatus;
pub async fn github_repos_service(state: &AppServices, limit: Option<usize>, force_refresh: bool) -> Result<Vec<GitHubRepoSummary>, String>;
pub async fn github_contributions_service(state: &AppServices, username: String, year: Option<String>, auth_mode: Option<String>, token: Option<String>, persist_username: bool) -> Result<ContributionsResponse, String>;
pub async fn repo_get_config_service(state: &AppServices) -> Result<ConfigAndStatusResponse, String>;
pub async fn repo_save_config_service(state: &AppServices, repo_path: Option<String>, github_username: Option<String>, start_hour: Option<i32>, end_hour: Option<i32>, message_templates: Option<Vec<String>>) -> Result<ConfigAndStatusResponse, String>;
pub async fn repo_status_service(state: &AppServices, path: Option<String>) -> Result<RepoStatus, String>;
pub async fn repo_init_service(state: &AppServices, repo_path: Option<String>) -> Result<ConfigAndStatusResponse, String>;
pub async fn repo_author_service(state: &AppServices, repo_path: Option<String>, name: String, email: String) -> Result<RepoStatus, String>;
pub async fn repo_remote_service(state: &AppServices, repo_path: Option<String>, remote_url: String) -> Result<RepoStatus, String>;
pub async fn repo_push_service(state: &AppServices, repo_path: Option<String>) -> Result<PushRepoResponse, String>;
```

- [ ] **Step 1: Write failing tests first in `crates/core/src/services.rs`** covering `is_allowed_external_url` (`https://github.com/*`, `https://docs.github.com/*`, rejecting `http://`, creds, custom ports, `sub.github.com`), `is_allowed_avatar_url` (`https://avatars.githubusercontent.com/u/1?v=4`, rejecting non-avatar hosts), `resolve_storage_dir`, `resolve_protected_roots`, and command/service guards (`empty commits`, `> 5000`, `501 without confirm`, `init_repo_service`, `save_config_service` path validation).
- [ ] **Step 2: Create root `Cargo.toml` (initially `members = ["crates/core"]`, adding `desktop` and `xtask` as each task creates them) and `crates/core/Cargo.toml` (`name = "git-canvas-core"`).**
- [ ] **Step 3: Migrate the 6 pure backend files (`models.rs`, `path_guard.rs`, `storage.rs`, `git.rs`, `gh_cli.rs`, `github.rs`) into `crates/core/src/`.**
  - Update `include_str!("../../tests/fixtures/contract-vectors.json")` -> `include_str!("../../../tests/fixtures/contract-vectors.json")` in `path_guard.rs`, `storage.rs`, `git.rs`, and `gh_cli.rs`.
  - Update workspace root lookups in `#[cfg(test)]` helpers (`Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent)`) because depth moved from `src-tauri/` (1) to `crates/core/` (2).
  - Ensure `fetch_avatar_bytes` streams/checks `content_length` and caps read bytes at `512 * 1024`.
- [ ] **Step 4: Run verification:**
  ```powershell
  cargo test -p git-canvas-core ; if ($LASTEXITCODE -eq 0) { cargo clippy -p git-canvas-core --all-targets -- -D warnings }
  ```
  Expected: All existing contract-vector tests + new `services` unit tests PASS; `0` clippy warnings; `#![forbid(unsafe_code)]` enforced.

---

### Task 2: Port Pure Domain Logic (`calendar`, `draft`, `autofill`, `workflow`) to `crates/core`

**Files:**
- Create: `crates/core/src/{calendar.rs,draft.rs,autofill.rs,workflow.rs}`
- Modify: `crates/core/src/lib.rs`, `crates/core/Cargo.toml`

**Interfaces (Produces):**
```rust
// crates/core/src/calendar.rs
pub enum YearOption { LastYear, Specific(i32) }
pub fn get_range_for_year(year: YearOption, today: chrono::NaiveDate) -> (String, String);
pub fn get_year_options(current_year: i32) -> Vec<(YearOption, String)>;
pub fn find_adjacent_grid_cell<'a>(weeks: &'a [Vec<CalendarCell>], date: &str, dir: GridDirection) -> Option<&'a CalendarCell>;
pub fn build_calendar_grid(year: YearOption, today: chrono::NaiveDate, fetched_days: &BTreeMap<String, DayContribution>, draft_counts: &BTreeMap<String, u32>, only_empty_cells: bool) -> CalendarGrid;

// crates/core/src/draft.rs
pub fn contribution_lock_from(sync: Option<&ContributionsResponse>, username: &str, year: &str, only_empty_cells: bool) -> ContributionLock;
pub fn visible_plan_from(draft: &BTreeMap<String, u32>, locked_dates: &BTreeSet<String>, year: YearOption, today: chrono::NaiveDate) -> Vec<CommitEntryInput>;
pub fn apply_brush(draft: &mut BTreeMap<String, u32>, date: &str, brush_count: u32) -> bool;
pub fn is_repo_path_unbound(repo_path: &str, bound_repo_path: &str) -> bool;
pub fn is_author_save_disabled(config_loaded: bool, busy: bool, is_git_repo: bool, repo_path: &str, bound_repo_path: &str) -> bool;
pub fn is_origin_save_disabled(config_loaded: bool, busy: bool, is_git_repo: bool, repo_path: &str, bound_repo_path: &str, remote_url: &str) -> bool;
pub fn is_batch_pushed(status: Option<&RepoStatus>) -> bool;
pub fn validate_schedule(start_text: &str, end_text: &str, templates_text: &str) -> Result<ValidatedSchedule, String>;

// crates/core/src/autofill.rs
pub fn generate_auto_fill_draft(params: AutoFillParams<'_>, rng: &mut impl FnMut() -> f64) -> BTreeMap<String, u32>;

// crates/core/src/workflow.rs
pub enum StepId { Sync = 1, Repo = 2, Paint = 3, Commits = 4, Push = 5 }
pub enum ActivityKind { Sync, Repo, Schedule, Preview, Execute, Undo, Push }
pub struct WorkflowSession { /* non-yanking state, active_counts, failed_step_id, repo_focus */ }
pub struct TargetRepoMeta {
    pub visibility: RepoVisibility,
    pub github_web_url: Option<String>,
    pub display_remote: Option<String>,
    pub repo_parent_path: Option<String>,
    pub repo_leaf_name: Option<String>,
}
pub fn compute_workflow_state(input: &WorkflowInput) -> ComputedWorkflow;
pub fn resolve_target_repo_meta(status: Option<&RepoStatus>, repos: &[GitHubRepoSummary]) -> TargetRepoMeta;
```

- [ ] **Step 1: Write comprehensive failing unit tests in `calendar.rs`, `draft.rs`, `autofill.rs`, and `workflow.rs`** *(Review Focus #1, #2, #3, #4)*:
  - `calendar`: `LastYear` 365-day span ending `today`, 53×7 alignment, quartile thresholds, `find_adjacent_grid_cell` skipping out-of-range cells.
  - `draft`: `apply_brush` zero deletion, `only_empty_cells` lock math, `is_repo_path_unbound` disabling BOTH Author and Origin saves, `validate_schedule` boundaries (`0..=23`, `end < start`, empty templates), `is_batch_pushed`.
  - `autofill`: deterministic test with scripted RNG verifying weekend `0.45` density attenuation, `only_empty_cells` skip, clamping to `[range_start, min(range_end, today)]`.
  - `workflow`: `settle_startup` fires once and ignores subsequent painting/year updates; `select_step` sets `user_selected = true`; `advance_after_execute` moves `4 -> 5`; `focus_repo_step(Origin)` jumps `5 -> 2` with `Backward` direction & incremented `seq`; background `Sync` finishing ok preserves `failed_step_id == Some(Repo)`; `ActivityKind::Schedule` maps to `StepId::Commits`; `is_repo_busy()` includes `Push` and excludes `Sync`; `resolve_target_repo_meta` delegates to `git::extract_github_repo_label` (blocking `evil-github.com` / `octo/..`, preserving non-GitHub `display_remote` with `github_web_url = None`, splitting `E:\Folder\contribution-repo` into parent + leaf).
- [ ] **Step 2: Implement `calendar.rs`, `draft.rs`, `autofill.rs`, and `workflow.rs` and export them in `crates/core/src/lib.rs`.**
- [ ] **Step 3: Run verification:**
  ```powershell
  cargo test -p git-canvas-core ; if ($LASTEXITCODE -eq 0) { cargo clippy -p git-canvas-core --all-targets -- -D warnings }
  ```
  Expected: All domain tests pass (`workflow`, `draft`, `autofill`, `calendar`, plus Task 1 backend tests); `0` warnings.

---

### Task 3: Scaffold `crates/desktop` (`iced 0.14` Shell, Single-Instance, Theme, Motion Engine, SVG Icons)

**Files:**
- Modify: `Cargo.toml` (add `"crates/desktop"` to workspace members)
- Create: `crates/desktop/Cargo.toml`, `crates/desktop/build.rs`, `crates/desktop/assets/brand.svg` (copied from `public/favicon.svg`)
- Create: `crates/desktop/src/{main.rs,theme.rs,anim.rs,icons.rs}`

**Interfaces (Produces):**
```rust
// crates/desktop/src/theme.rs
pub const UI_FONT: iced::Font = iced::Font::with_name("Segoe UI");
pub const MONO_FONT: iced::Font = iced::Font::with_name("Consolas");
pub mod colors { /* BG_CANVAS #0d1117, BG_SURFACE #161b22, BORDER #30363d, ACCENT_GREEN #39d353, ... */ }
pub fn dark_theme() -> iced::Theme;
pub fn card_style(theme: &iced::Theme) -> iced::widget::container::Style;
pub fn primary_button_style(...) -> iced::widget::button::Style;

// crates/desktop/src/anim.rs
pub struct AnimState { /* ring_pos, ring_vel, stage_slide, commits_anim, ahead_anim, push_glow, spinner_phase, reduced_motion */ }
impl AnimState {
    pub fn is_active(&self) -> bool; // CRITICAL: drives 0% idle CPU invariant
    pub fn tick(&mut self, now: std::time::Instant, has_running_activity: bool);
    pub fn start_stage_transition(&mut self, target_step: usize, direction: i8);
    pub fn trigger_push_glow(&mut self);
}

// crates/desktop/src/icons.rs
pub fn brand_handle() -> iced::widget::svg::Handle;
pub fn step_icon_handle(kind: StepIconKind) -> iced::widget::svg::Handle;
```

- [ ] **Step 1: Write unit tests for `AnimState` (`anim.rs`) and storage/root setup helpers before finalizing views:**
  - Verify `AnimState::default().is_active() == false` (idle = zero frame ticks).
  - Verify `start_stage_transition` activates animation, stepping `tick()` past `0.5s` converges `ring_pos` to target and returns `is_active() == false` when no running spinner/hold remains.
  - Verify `reduced_motion == true` snaps ring/counters immediately without multi-frame glide, slows spinner phase period to `6.0s`, and suppresses `trigger_push_glow`.
- [ ] **Step 2: Configure `crates/desktop/Cargo.toml` & `crates/desktop/build.rs`:**
  - `winresource`: set `../../build/icon.ico`, `ProductName = "GitHub Contribution Filler"`, `FileVersion = "1.0.0"`, and embed an XML application manifest declaring `<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>`.
- [ ] **Step 3: Write `crates/desktop/src/main.rs`:**
  - Add `#![forbid(unsafe_code)]` and `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`.
  - Enforce `SingleInstance::new("com.thuantran.github-contribution-filler.desktop")`: if `!instance.is_single()`, show a concise `rfd::MessageDialog` (*"GitHub Contribution Filler đang chạy ở một cửa sổ khác."*) and return cleanly without panicking. Keep `instance` alive for the lifetime of `main`.
  - Resolve `%APPDATA%\com.thuantran.github-contribution-filler` via `dirs::data_dir()` + `resolve_storage_dir(..., cfg!(debug_assertions))`, default repo via `dirs::document_dir()`, protected roots via `resolve_protected_roots`, create `AppServices`.
  - Launch `iced::application(boot, update, view)` with `.title("GitHub Contribution Filler")`, `.theme(theme::dark_theme)`, `.default_font(theme::UI_FONT)`, `.subscription(subscription)`, and window settings (`size: 1360×900`, `min_size: 960×680`, dark icon decoded from `include_bytes!("../../../build/icon.png")` via minimal RGBA or PNG loader — verify `iced::window::icon::from_file_data`).
- [ ] **Step 4: Run verification:**
  ```powershell
  cargo test --workspace ; if ($LASTEXITCODE -eq 0) { cargo clippy --workspace --all-targets -- -D warnings }
  ```
  Expected: `git-canvas-core` + `git-canvas-desktop` compile cleanly under `rustc 1.100.1` (`iced 0.14` API verified), all unit tests pass, `0` warnings.

---

### Task 4: Custom Interactive Widgets (`HeatmapCanvas`, `HoldConfirmButton`, `ProgressTimeline`, `ToastStack`)

**Files:**
- Create: `crates/desktop/src/widgets/{mod.rs,heatmap.rs,hold_button.rs,timeline.rs}`

**Interfaces (Produces):**
```rust
// crates/desktop/src/widgets/heatmap.rs
pub struct HeatmapViewModel<'a> {
    pub grid: &'a CalendarGrid,
    pub selected_date: Option<&'a str>,
    pub focused_date: Option<&'a str>,
    pub busy: bool,
}
pub fn heatmap_canvas<'a>(vm: HeatmapViewModel<'a>, on_paint: ..., on_erase: ..., on_focus: ...) -> iced::Element<'a, Message>;

// crates/desktop/src/widgets/hold_button.rs
pub struct HoldConfirmState { /* pressing: bool, progress: f32, started_at: Option<Instant>, duration: Duration */ }
impl HoldConfirmState {
    pub fn cancel(&mut self);
    pub fn advance(&mut self, now: Instant) -> bool; // true once when reaching 1.0
}
pub fn hold_confirm_button<'a>(...) -> iced::Element<'a, Message>;

// crates/desktop/src/widgets/timeline.rs
pub fn progress_timeline<'a>(steps: &'a [WorkflowStep], session: &'a WorkflowSession, anim: &'a AnimState, on_select: impl Fn(StepId) -> Message) -> iced::Element<'a, Message>;
```

- [ ] **Step 1: Write unit tests for `HoldConfirmState` and `HeatmapCanvas` hit-testing geometry before wiring views:**
  - `HoldConfirmState`: returns `false` at `50%` duration, returns `true` once at `>= duration` and resets, `cancel()` mid-hold resets `progress = 0.0` cleanly so releasing never fires confirmation.
  - `HeatmapCanvas` hit-test helper `(x, y, cell_size, gap, label_offset) -> Option<(week_idx, day_idx)>`: accurate hit boxes at edges, returns `None` over axis labels or outside bounds.
- [ ] **Step 2: Implement `HeatmapCanvas`:**
  - Dual `canvas::Cache`: `grid_cache` draws month labels, `Mon`/`Wed`/`Fri` weekday labels, and 53×7 rounded cells with GitHub Dark level colors `#161b22 / #0e4429 / #006d32 / #26a641 / #39d353` plus draft hatch/outline indicator (`planned_count > 0`); `overlay_cache` draws hovered cell ring, keyboard focus ring, and floating Vietnamese tooltip.
  - Drag painting tracks `last_painted_date` in canvas internal `State` so moving within the same day cell only emits one message; right-click or brush `0` erases draft; locked cells remain non-paintable.
- [ ] **Step 3: Implement `HoldConfirmButton`:**
  - Renders smooth left-to-right progress overlay (`900ms` danger / `1100ms` push).
  - Cancels immediately on mouse release, cursor leaving widget bounds (`mouse::Event::CursorMoved`), `window::Event::Unfocused`, or `keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. }`.
- [ ] **Step 4: Implement `ProgressTimeline` + `ToastStack` helper:**
  - 5-step horizontal rail with `36×36` node circle strictly separated from step label and badge, smoothly animated sliding selection ring (`anim.ring_pos`), connector states (`Empty` dashed / `Filled` / `Flowing` chevrons), failed step `#f85149` highlight, and status caption line.
  - `ToastStack`: auto-expiring (3.5s) bottom-right toast cards (`Info`, `Success`, `Error`) with explicit close `×` button and animated slide/opacity.
- [ ] **Step 5: Run verification:**
  ```powershell
  cargo test --workspace ; if ($LASTEXITCODE -eq 0) { cargo clippy --workspace --all-targets -- -D warnings }
  ```
  Expected: Widget unit tests pass, `0` warnings.

---

### Task 5: Chrome & Persistent Zones (`SlimHeader`, `ContributorZone` / `PaintToolbar`, `TargetRepoCard`, Responsive `GuideZone`)

**Files:**
- Create: `crates/desktop/src/views/{mod.rs,slim_header.rs,paint_toolbar.rs,target_repo_card.rs,guide_zone.rs}`

- [ ] **Step 1: Implement `SlimHeader` (`~38px` compact strip):**
  - Left: SVG brand icon + `"Contribution Filler"` title + auth chip (`@login` with validated GitHub avatar or monogram circle when `gh` authenticated, otherwise `Public` or `PAT (RAM)` pill) + `Reduced Motion` subtle toggle icon/chip.
  - Right (rendered when viewport width `< 1120.0`): button `📁 {repo_chip_label} · ↑{ahead_count} · Hướng dẫn {step}/5` opening `GuideZone` modal drawer.
- [ ] **Step 2: Implement unified single-border `ContributorZone` + `PaintToolbar`:**
  - Single `.panel-card` wrapping graph header + `HeatmapCanvas` + `1px` divider + `PaintToolbar` (preset buttons `0..4` + custom stepper, `Chỉ tô ô trống` checkbox, `HoldConfirmButton` `Xóa draft` (`900ms`), `Auto-fill…`). Zero double borders.
- [ ] **Step 3: Implement `TargetRepoCard`:**
  - Empty state when `!status.is_git_repo`: `"Chưa chọn repo đích"` + button `"Chọn ở Bước 2 →"` calling `FocusRepoStep(Repo)`.
  - Configured state: leaf-preserving path display (`repo_parent_path` + bold `repo_leaf_name`) + branch pill; animated `Local -> GitHub` transfer indicator (flowing chevrons when pushing, single pulse glow on push completion); `owner/repo` (or raw `display_remote` for non-GitHub remotes) + `Private`/`Public`/`Unknown` badge + strictly gated `Mở trên GitHub ↗` button (hidden when `github_web_url.is_none()`) + `[Đổi]` button (`FocusRepoStep(Origin)`); `AnimatedNumber` for `total_commit_count` and `↑ ahead_count chờ push`; email match & working tree status pills; **Private repo reminder box** (`"Repo Private: nhớ bật 'Include private contributions' trên GitHub profile để ô xanh hiển thị"`).
- [ ] **Step 4: Implement `GuideZone` responsive container:**
  - Uses `iced::widget::responsive` checking `size.width >= 1120.0`:
    - Wide: sticky right column (`336px`) showing Step `N/5` contextual explanation on top + persistent `TargetRepoCard` below.
    - Narrow (`< 1120.0`): modal scrim + right-pinned drawer panel (with `Đóng` button) when `guide_drawer_open == true`. Clicking `[Đổi]`, `"Chọn ở Bước 2 →"`, scrim, `Esc`, or widening window `>= 1120px` closes the drawer cleanly.
- [ ] **Step 5: Run verification:**
  ```powershell
  cargo test --workspace ; if ($LASTEXITCODE -eq 0) { cargo clippy --workspace --all-targets -- -D warnings }
  ```
  Expected: Zero compile/clippy warnings, all unit tests pass.

---

### Task 6: Step Views Part A (`StepSync`, Cohesive `StepRepo`, `StepPaint` + `AutoFillModal`)

**Files:**
- Create: `crates/desktop/src/views/autofill_modal.rs`
- Create: `crates/desktop/src/views/steps/{mod.rs,step_sync.rs,step_repo.rs,step_paint.rs}`

- [ ] **Step 1: Implement `StepSync` (Step 1):**
  - Heading `"Bước 1 — Đồng bộ GitHub"`.
  - Segmented auth mode selector (`gh Keyring`, `Public`, `PAT (RAM)`) + `Làm mới gh` button (disabled while fetching).
  - Username input + `YearOption` `pick_list` + PAT `text_input(...).secure(true)` (shown only in `Pat` mode with explicit RAM-only security warning).
  - Submit button `"Fetch GitHub"` (`on_submit` + button press) + `"Tiếp sang Bước 2 →"` CTA when `matched_sync.is_some()`.
- [ ] **Step 2: Implement cohesive `StepRepo` (Step 2 — Deep Module):**
  - `!config_loaded` error callout with `Thử lại` button.
  - Repo Path section: `text_input` with `id("repo-path-input")`, `"Chọn thư mục…"` (`rfd::AsyncFileDialog::new().pick_folder()`), `"Gắn Repo này"`, `"Khởi tạo Repo mới"`. Show inline hint whenever `is_repo_path_unbound`.
  - Author / Email section: Name + Email inputs, `evaluate_email_match` status card + 1-click `"Dùng GitHub noreply"` button when `suggested_noreply.is_some()`, `"Lưu Author Local"` guarded by `is_author_save_disabled`.
  - Integrated GitHub Origin section: expandable editor (`editing_origin` forced `true` on `FocusRepoStep(Origin)`), `text_input` with `id("origin-url-input")`, `gh` repo quick-pick selector + `"Tải lại DS repo"` + inline `repos_error` callout, `"Lưu Origin"` guarded by `is_origin_save_disabled(config_loaded, busy, is_git_repo, repo_path, bound_repo_path, remote_url_draft)` + unbound reminder.
  - `"Tiếp sang Bước 3: Tô biểu đồ →"` when Step 2 milestone is done.
- [ ] **Step 3: Implement `StepPaint` (Step 3) & `AutoFillModal`:**
  - Live draft counter `"{planned_commit_total} commit trên {planned_day_count} ngày"`, `lock_unverified` amber warning if `only_empty_cells && matched_sync.is_none()`, `"Auto-fill ô trống…"` button opening `AutoFillModal` (date range, min/max commits per day, density %, reduce weekends toggle, preview apply), `"Tới Bước 4: Xem trước & Tạo commit →"` CTA.
- [ ] **Step 4: Run verification:**
  ```powershell
  cargo test --workspace ; if ($LASTEXITCODE -eq 0) { cargo clippy --workspace --all-targets -- -D warnings }
  ```
  Expected: Zero compile/clippy warnings, all unit tests pass.

---

### Task 7: Step Views Part B (`StepCommits`, `StepPush`) & Full `App` Async Lifecycle Wiring

**Files:**
- Create: `crates/desktop/src/views/steps/{step_commits.rs,step_push.rs}`
- Create/Complete: `crates/desktop/src/app.rs` (replacing temporary scaffold in `main.rs`)

- [ ] **Step 1: Implement `StepCommits` (Step 4):**
  - Compact 1-line warning callout with `"Mở Bước 2 →"` whenever `!repo_ready || email_mismatch` (guarantees narrow `< 1120px` and keyboard users never miss email/repo blockers).
  - Action bar: `"Tạo Dry-run Preview"`, `"Tạo Empty Commits (Local Only)"`, `HoldConfirmButton` `"Giữ để Undo"` (`900ms`, shown/enabled when undoable local batch exists).
  - `status_unconfirmed` amber banner with `"Tải lại trạng thái"` button; large-batch `> 500` confirmation checkbox (`exceeds_safe_threshold`).
  - Scrollable 250-row preview table (`DATE | TIMESTAMP | MESSAGE` in `Consolas`), plus manual inspection commands (`git status`, `git log -n 5 --oneline`).
  - Collapsible `ScheduleSettings` (`Khung giờ Commit & Mẫu Message`): `start_hour`, `end_hour`, multi-line `message_templates`, `"Lưu khung giờ & message"` triggering `ActivityKind::Schedule` (Step 4 spinner).
- [ ] **Step 2: Implement `StepPush` (Step 5):**
  - 4-item readiness checklist:
    1. Repo đã khởi tạo (`status.is_git_repo`) & nhánh hợp lệ (not detached)
    2. Working tree sạch (`status.is_git_repo && status.is_working_tree_clean`)
    3. Đã gắn Remote Origin (`status.is_git_repo && status.remote_url.is_some()`)
    4. Trạng thái commit chờ push (`status.is_git_repo && ahead_count > 0` -> `"Sẵn sàng push N commit"`; if `just_pushed || is_batch_pushed` & `ahead_count == 0` -> green `"Đã đồng bộ toàn bộ commit lên GitHub"`; otherwise warning `"Chưa có commit mới chờ push"`).
  - Blocked notice when uninitialized or missing Origin with `"Tới Bước 2 →"` CTA.
  - `HoldConfirmButton` `"Giữ để Push"` (`1100ms`), status spinner while pushing, post-push confirmation box + `"Fetch lại biểu đồ GitHub"` button.
- [ ] **Step 3: Wire complete `App` state & async `Task<Message>` in `crates/desktop/src/app.rs`:**
  - Startup loads (`repo_get_config_service`, `github_account_service`, `github_repos_service`, conditional `boot_fetch_request`), single-shot `settle_startup`, `version_guard` ignoring stale contribution fetches, `avatar` fetch with 512 KiB cap, **explicit PAT drop/zero-clear** when switching auth mode away from `Pat` or finishing fetch, **`recover_failed_mutation`** setting `status_unconfirmed = true` + clearing preview + reloading `repo_status_service` whenever `commits_execute_service` or `commits_undo_service` returns `Err(_)`, and stage horizontal slide animation inside `.clip(true)`.
- [ ] **Step 4: Run verification:**
  ```powershell
  cargo test --workspace ; if ($LASTEXITCODE -eq 0) { cargo clippy --workspace --all-targets -- -D warnings } ; if ($LASTEXITCODE -eq 0) { cargo build -p git-canvas-desktop }
  ```
  Expected: Full pure-Rust app compiles cleanly and all unit/integration tests pass with zero warnings.

---

### Task 8: Pure Rust Windows Packaging (`crates/xtask` + NSIS) & Live Windows Verification

**Files:**
- Modify: `Cargo.toml` (add `"crates/xtask"`), `.cargo/config.toml` (`[alias] xtask = "run --package xtask --"`)
- Create: `crates/xtask/Cargo.toml`, `crates/xtask/src/main.rs`, `packaging/installer.nsi`

**Interfaces (Produces):**
```text
cargo xtask dist-win
-> Produces release/:
   - release/GitHub Contribution Filler Portable 1.0.0.exe
   - release/GitHub Contribution Filler Setup 1.0.0.exe
```

- [ ] **Step 1: Write `crates/xtask` unit tests first:**
  - Safe `release/` directory validation (rejects unexpected extra entries, `.tool-config.json`, `.tool-history.json`, or files `>= MAX_EXE_BYTES`), NSIS path discovery priority (`PATH` -> `Program Files (x86)\NSIS\makensis.exe` -> `%LOCALAPPDATA%\tauri\NSIS\makensis.exe`), atomic `swap_release_dir` preserving prior `release/` on simulated build failure.
- [ ] **Step 2: Author `packaging/installer.nsi`:**
  - Unicode (`Unicode True`), `InstallDir "$LOCALAPPDATA\Programs\GitHub Contribution Filler"`, `RequestExecutionLevel user`, MUI2 dark/clean modern pages or standard clean wizard with `build\icon.ico`, installs binary, creates Start Menu shortcut + Uninstall entry in `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller`, removes `%APPDATA%` **only** if user confirms (default preserves user config/history), **zero WebView2 bootstrapper**.
- [ ] **Step 3: Implement `crates/xtask/src/main.rs` (`#![forbid(unsafe_code)]`):**
  - Runs `cargo build --release -p git-canvas-desktop`, locates `target/release/git-canvas-desktop.exe`, invokes `makensis.exe` writing installer into staging dir, verifies exact 2 `.exe` outputs, executes atomic `release.tmp -> release.old -> release` swap, prints SHA-256 checksums.
- [ ] **Step 4: Run packaging + automated verification:**
  ```powershell
  cargo test --workspace ; if ($LASTEXITCODE -eq 0) { cargo clippy --workspace --all-targets -- -D warnings } ; if ($LASTEXITCODE -eq 0) { cargo xtask dist-win }
  ```
- [ ] **Step 5: Live Windows Desktop & Zero-WebView Verification** *(Review Focus #5)*:
  - Launch `release\GitHub Contribution Filler Portable 1.0.0.exe`, verify UI opens natively (`1360×900`), resize down to `960×680` and verify responsive `< 1120px` Guide drawer trigger, test Vietnamese diacritic input (Unikey/EVKey), `HoldConfirmButton` cancel on cursor-leave/`Escape`, and external `Mở trên GitHub ↗` link.
  - Run process/memory check while app is running and idle:
    ```powershell
    Get-Process git-canvas-desktop, "*webview*" -ErrorAction SilentlyContinue | Select-Object ProcessName, Id, @{N='MB';E={[math]::Round($_.WorkingSet64/1MB,1)}}, CPU
    ```
    Expected: `git-canvas-desktop` RAM ~25–60 MB (well below WebView2's ~150+ MB), **zero** `msedgewebview2` processes, idle CPU delta `~0%`.
  - Launch a second instance and verify the single-instance dialog prevents duplicate windows cleanly. Close the app cleanly afterwards.

---

### Task 9: Retire Legacy Tauri / Node / React / Express Layers (100% Pure Rust Repo)

**Files:**
- Remove via `git rm -r`: `src-tauri/`, `src/`, `server/`, `scripts/`, `public/`
- Remove via `git rm`: `package.json`, `package-lock.json`, `tsconfig.json`, `tsconfig.server.json`, `tsconfig.tests.json`, `vite.config.ts`, `index.html`, `tests/*.test.ts` (if `tests/` only holds `tests/fixtures/contract-vectors.json` after removing `*.test.ts`, preserve `tests/fixtures/contract-vectors.json`)
- Modify: `.gitignore`, `README.md`

- [ ] **Step 1: Verify `crates/desktop/assets/brand.svg`, `build/icon.ico`, `build/icon.png`, `tests/fixtures/contract-vectors.json`, and `docs/` are self-contained without referencing any retired files.**
- [ ] **Step 2: Run `git rm` cleanly on the retired Node/React/Tauri/Express files (never touch `contribution-repo/` or `.env*`).**
- [ ] **Step 3: Update `.gitignore` (remove `dist/`, `dist-electron/`, `src-tauri/target/`, keep `target/`, `release/`, `release.tmp/`, `release.old/`, `.tool-config.json`, `.tool-history.json`) and update `README.md` (document Pure Rust `iced 0.14` architecture, `cargo run -p git-canvas-desktop`, `cargo test --workspace`, `cargo xtask dist-win`, zero WebView2).**
- [ ] **Step 4: Final Full Verification Suite:**
  ```powershell
  cargo test --workspace ; if ($LASTEXITCODE -eq 0) { cargo clippy --workspace --all-targets -- -D warnings } ; if ($LASTEXITCODE -eq 0) { cargo xtask dist-win } ; if ($LASTEXITCODE -eq 0) { git -C contribution-repo rev-list --count HEAD } ; if ($LASTEXITCODE -eq 0) { Get-ChildItem release | Select-Object Name, Length }
  ```
  Expected: All workspace Rust tests pass, zero clippy warnings, `release/` contains strictly `GitHub Contribution Filler Portable 1.0.0.exe` and `GitHub Contribution Filler Setup 1.0.0.exe`, `contribution-repo` untouched at `17` commits, zero `git push` run.
