# GitHub Contribution Filler — Tauri v2 (Rust) Windows Desktop App Implementation Plan (Hardened Audit Edition)

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the 368.68 MB Electron shell and packaging pipeline with a native Tauri v2 (Rust + WebView2) Windows desktop application targeting ~7–12 MB portable / ~3.5–6 MB NSIS Setup `.exe`, while keeping `server/` Express intact for browser dev fallback (`Hướng 1`).

**Architecture:** Port all backend security, storage, Git (`fast-import`, 4-Layer Safe Push, safe Undo), GitHub CLI, and GitHub GraphQL/HTML services into a `#![forbid(unsafe_code)]` Rust crate (`src-tauri/`) exposing 15 typed IPC commands with flat top-level parameter signatures (+ `show_main_window` anti-flash helper). Build the main window programmatically via `WebviewWindowBuilder::from_config` (`"create": false` in `tauri.conf.json`) so `.on_navigation` origin guards attach cleanly without duplicate-label panics. Route frontend requests in `src/utils/api.ts` between Tauri `invoke` and Express `fetch`, lock shared logic against `tests/fixtures/contract-vectors.json` run by both `cargo test` and `npm test`, verify full build/NSIS/Portable `.exe` outputs (< 25 MB, 0 leaks), and retire Electron only in Task 7 after all Tauri gates pass.

**Tech Stack:** Rust `1.100.1` (`stable-x86_64-pc-windows-msvc`, `std::sync::LazyLock` / `OnceLock`), MSVC `14.44.35207` (`E:\VSBuildTools`), Windows SDK `10.0.26100.0`, WebView2 `158.0.4370.45`, `@tauri-apps/cli@2.13.0`, `@tauri-apps/api@2.13.0`, `tauri` v2, `tauri-plugin-dialog`, `tauri-plugin-single-instance`, `tokio`, `serde`, `serde_json`, `reqwest` (`default-features = false`, `json` + `native-tls`), `chrono`, `regex`, `uuid`, React 19, Vite 6, `tsx --test`.

**Spec:** [2026-11-29-tauri-rust-windows-app-design.md](file:///e:/luyentaphe/portfolio/Tool/docs/superpowers/specs/2026-11-29-tauri-rust-windows-app-design.md)

---

## Global Constraints

- **Workstation Toolchain (Verified):** `RUSTUP_HOME=E:\Rust\.rustup`, `CARGO_HOME=E:\Rust\.cargo`, `E:\Rust\.cargo\bin` on `PATH`; `rustc 1.100.1`, `cargo 1.100.1`, `MSVC 14.44.35207`, `Windows SDK 10.0.26100.0`, `WebView2 158.0.4370.45`.
- **Zero Unsafe Rust / Pure Rust Backend:** `#![forbid(unsafe_code)]` at top of `src-tauri/src/lib.rs` (no `std::env::set_var`); resolve `git.exe` / `gh.exe` once with `OnceLock<PathBuf>` and pass per-process `.env("PATH", ...)` if needed; use `std::sync::LazyLock<Regex>` for precompiled regexes; zero Node.js sidecar.
- **Exact Wire Compatibility & Flat Top-Level IPC Args:** All Rust DTO structs MUST use `#[serde(rename_all = "camelCase")]` matching [src/types/contribution.ts](file:///e:/luyentaphe/portfolio/Tool/src/types/contribution.ts) 1:1. Every `#[tauri::command]` handler MUST declare **flat top-level snake_case arguments** (e.g. `repo_path: Option<String>`, `force_refresh: Option<bool>`, `confirm_large_batch: Option<bool>`) so Tauri v2 maps top-level JS `camelCase` keys directly without nested struct wrapper mismatches.
- **Safety & Secret Invariants (`SA-01..SA-05`, `HD-01..HD-02`, 4-Layer Safe Push):** Never run `gh auth token`, never persist PATs to disk or WebStorage, redact tokens/URLs on every returned error (`redact_secrets`), never use shell execution (`cmd.exe` / PowerShell), always set `.creation_flags(0x08000000)` (`CREATE_NO_WINDOW`) + `.kill_on_drop(true)` on Windows child processes, never use `--force`, `git reset --hard`, or `git clean`.
- **WebView2 & Programmatic Window Hardening:** Keep `withGlobalTauri: false`; set `"create": false` on the `"main"` window in `src-tauri/tauri.conf.json` and instantiate it in `setup` via `WebviewWindowBuilder::from_config(app, &window_cfg)?.on_navigation(...)?.build()?`; CSP `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' https://avatars.githubusercontent.com data:; connect-src 'self' ipc: http://ipc.localhost; manifest-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'`; lock navigation to Tauri origin (`http://tauri.localhost` / `https://tauri.localhost` / `tauri://localhost`, plus `http://127.0.0.1:5173` in debug).
- **Storage Isolation:** Packaged release stores `.tool-config.json` and `.tool-history.json` in `%APPDATA%\com.thuantran.contributionfiller\`; `tauri:dev` (`cfg!(debug_assertions)`) isolates into `%APPDATA%\com.thuantran.contributionfiller-dev\`; default suggested `repoPath` is `<Documents>\ContributionFiller\contribution-repo`.
- **User Repo Protection & Git Rules:** NEVER modify, commit to, reset, or package `e:\luyentaphe\portfolio\Tool\contribution-repo` (`17` commits on `main`). Commit only locally (`git commit`), NEVER `git push`.
- **Dual `.exe` Output & Deferred Electron Removal:** `npm run dist:win` outputs non-admin `installMode: "currentUser"` NSIS Setup `.exe` (`webviewInstallMode: "downloadBootstrapper"`) + single-file Portable `.exe`, each `< 25 MB` with zero workspace leaks. Retire `electron/` only in Task 7 after all Tauri gates pass.

---

## Review Focus (10 Audit Hardening Checks)

1. **Windows `canonicalize_clean` verbatim `\\?\` strip vs `\\?\UNC\` + `SA-01` POSIX slash normalization:** Stripping `\\?\` on drive paths (`\\?\C:\...` -> `C:\...`) while rejecting `\\?\UNC\...`, AND canonicalizing `git rev-parse --show-toplevel` (which outputs forward slashes `E:/...` on Windows) before comparing to `repoPath` -> pinned by `test_canonical_verbatim_strip_and_unc_rejection` (Task 2) and `test_sa01_ancestor_git_escape_and_posix_toplevel` (Task 3).
2. **`SA-04` per-record history filtering (`is_safe_batch_record`):** `.tool-history.json` parsed element-by-element so a malformed entry or unsafe branch name (`--evil`, `..`, `.lock`) is filtered out rather than poisoning `undo_last_batch` or crashing deserialization -> pinned by `test_contract_vectors_batch_record_sa04` (Task 2).
3. **Deadlock-free `git fast-import` & `.kill_on_drop(true)` timeout cleanup:** Pre-building the validated UTF-8 buffer (~900 KB for 5,000 commits) and running `tokio::join!` `stdin.write_all` + `drop(stdin)` concurrently with `child.wait_with_output()` inside a 30s timeout -> pinned by `test_fast_import_5000_commits_and_timeout_cleanup` (Task 3).
4. **DST / ambiguous local wall-clock hour & deterministic `now_unix_seconds` in commit validation:** Using `chrono::Local.with_ymd_and_hms(...).earliest()` fallback without panicking + explicit `now_unix_seconds` parameter in `validate_planned_commit` -> pinned by `test_build_commit_plan_boundary_hours_and_sorting` (Task 3).
5. **GitHub `public-html` attribute reordering & missing `<tool-tip>` fallback:** `data-level` before `data-date` still parses; missing tooltip triggers `LEVEL_FALLBACK_COUNTS` and sets `isEstimatedCount = true` only when `level > 0` -> pinned by `test_parse_public_html_reordered_attrs_and_tooltip_fallback` (Task 4).
6. **Tauri v2 `"create": false` + `WebviewWindowBuilder::from_config` & flat top-level IPC parameters:** Preventing duplicate `"main"` window panic on boot and ensuring all 15 commands accept flat top-level keys (`repo_path`, `force_refresh`, `confirm_large_batch`, etc.) plus `SAFE_BATCH_WARNING_THRESHOLD = 500`, `repo_init` config persistence, and `github_contributions` username persistence -> pinned by `test_ipc_command_guards_and_side_effects` (Task 5) and `tests/apiTransport.test.ts` (Task 6).

---

## File Structure

- `tests/fixtures/contract-vectors.json` (Create): Canonical JSON validation vectors shared between Node tests and Rust `cargo test` (`remoteUrlValid`, `remoteUrlInvalid`, `redactSecrets`, `plannedCommitInvalid`, `porcelainCases`, `unsafeRepoPaths`, `emailMatchCases`, `batchRecordCases`).
- `tests/contractVectors.test.ts` (Create): Verifies Express/TS backend matches `contract-vectors.json`.
- `server/services/pathGuard.ts` (Modify): Add `'src-tauri'` to `BLOCKED_WORKSPACE_SUBDIRS`.
- `vite.config.ts` (Modify): Add `strictPort: true` and `clearScreen: false` for deterministic `tauri dev` binding on `127.0.0.1:5173`.
- `.gitignore` (Modify): Add `src-tauri/target/`.
- `package.json` (Modify): Add `@tauri-apps/cli@^2.13.0`, `@tauri-apps/api@^2.13.0`, `tauri:dev`, `tauri:build`, update `dist:win` and remove `"main": "dist-electron/main.cjs"` in Task 7.
- `src-tauri/Cargo.toml` (Create): Crate deps + LTO/strip `[profile.release]`.
- `src-tauri/build.rs` (Create): Standard `tauri_build::build()`.
- `src-tauri/tauri.conf.json` (Create): Window (`create: false`, `Dark`, `#0d1117`, `visible: false`), CSP, NSIS `currentUser`, `downloadBootstrapper`, crisp icons.
- `src-tauri/capabilities/default.json` (Create): Minimal `core:default` permission set.
- `src-tauri/src/main.rs` (Create): `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` calling `github_contribution_filler_lib::run()`.
- `src-tauri/src/models.rs` (Create): All `camelCase` DTO structs & response wrappers.
- `src-tauri/src/path_guard.rs` (Create): `#![forbid(unsafe_code)]` path guard, `canonicalize_clean` verbatim normalizer, `LazyLock<Regex>` `redact_secrets`, CLI `OnceLock` resolver.
- `src-tauri/src/storage.rs` (Create): `%APPDATA%` (`-dev` in debug) storage paths, bounded-retry atomic JSON write, `sanitize_config`, `SA-04` per-record filtered LIFO history.
- `src-tauri/src/git.rs` (Create): `git` runner, `fast-import`, status parser (`canonicalize_clean` `SA-01`), commit planner, 4-Layer Safe Push, safe Undo.
- `src-tauri/src/gh_cli.rs` (Create): `gh` CLI runner (`GhRunner` trait), auth token block, 15s/30s TTL caches, email evaluator.
- `src-tauri/src/github.rs` (Create): `reqwest` (`native-tls`) GraphQL & public HTML scraper.
- `src-tauri/src/commands.rs` (Create): 15 IPC commands with flat top-level parameters + `show_main_window`.
- `src-tauri/src/lib.rs` (Create): Tauri builder, single-instance lock, `WebviewWindowBuilder::from_config` with `.on_navigation` URL guard, modal folder picker bridge.
- `src/utils/api.ts` (Modify): Dual transport adapter (`invoke` in Tauri vs `fetch` + `X-App-Session` in Express) + `isTauriRuntime()` + `isDesktopApp()` + `pickDesktopFolder()` + `notifyTauriReady()`.
- `src/types/contribution.ts` (Modify): Keep `DesktopApi` / extend runtime compatibility cleanly.
- `src/components/SettingsDrawer.tsx` (Modify): Enable `Chọn thư mục…` in Tauri desktop via `isDesktopApp()` + `pickDesktopFolder()`.
- `src/main.tsx` (Modify): Trigger `notifyTauriReady()` cleanly after mount when in Tauri.
- `tests/apiTransport.test.ts` (Create): Unit tests for Tauri/Express routing, flat `camelCase` IPC keys, query param mapping, PAT header extraction, folder picker errors.
- `scripts/package-tauri-win.mjs` (Create): Runs `tauri build`, exports Portable `.exe` & Setup `.exe` to `release/`, enforces `< 25 MB` ceiling and 0-leak audit.
- `tests/tauriAndIcons.test.ts` (Create in Task 7, replacing `tests/electronAndIcons.test.ts`): Tests crisp icons, `tauri.conf.json` / `capabilities/default.json` security invariants, and zero Electron remnants.
- `start-app.bat` (Modify in Task 7): Launches Portable `.exe` -> `src-tauri\target\release\*.exe` -> `npm run tauri:dev` -> `npm run app`.
- **Delete in Task 7 (only after Tauri passes all checks):** `electron/`, `electron-builder.yml`, `scripts/build-electron.mjs`, `scripts/package-win.mjs`, `dist-electron/`, `tests/electronAndIcons.test.ts`.

---

### Task 1: Shared Contract Vectors, Toolchain Smoke Gate & Tauri v2 Workspace Scaffold

**Files:**
- Create: `tests/fixtures/contract-vectors.json`, `tests/contractVectors.test.ts`
- Create: `src-tauri/Cargo.toml`, `src-tauri/build.rs`, `src-tauri/tauri.conf.json`, `src-tauri/capabilities/default.json`, `src-tauri/src/main.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/models.rs`
- Modify: `server/services/pathGuard.ts:34-42`, `vite.config.ts:1-16`, `.gitignore:1-10`, `package.json:1-42`

**Interfaces:**
- Consumes: [src/types/contribution.ts](file:///e:/luyentaphe/portfolio/Tool/src/types/contribution.ts), `build/icon.ico`, `build/icon.png`
- Produces:
  - `tests/fixtures/contract-vectors.json` schema sections: `referenceToday: "2026-11-29"`, `referenceUnixNow: 1795968000`, `remoteUrlValid`, `remoteUrlInvalid`, `redactSecrets`, `plannedCommitInvalid`, `porcelainCases`, `unsafeRepoPaths`, `unsafeWorkspaceSubdirs`, `emailMatchCases`, `batchRecordCases`
  - `src-tauri/src/models.rs` types (`ToolConfig`, `ToolConfigPatch`, `BatchRecord`, `RepoStatus`, `PushRepoResponse`, `PlannedCommit`, `PreviewResponse`, `ExecuteResponse`, `UndoResponse`, `HistoryResponse`, `ReposResponse`, `ConfigAndStatusResponse`, `StatusResponse`, `CommitEntryInput`, `ContributionsResponse`, `DayContribution`, `GitHubAccountStatus`, `GitHubRepoSummary`, `EmailMatchEvaluation`, `PickFolderResponse`)

- [ ] **Step 1: Verify workstation prerequisites & write failing contract-vector test + fixture**

Create `tests/fixtures/contract-vectors.json` containing real adversarial vectors extracted from existing tests:
- `remoteUrlValid` (`https://github.com/ThuanTran260/Dump-repo.git`, `git@github.com:user/repo.git`, etc. with expected `repoLabel: "ThuanTran260/Dump-repo"`)
- `remoteUrlInvalid` (`https://user:secret@github.com/a/b.git`, `http://github.com/a/b.git`, `-oProxyCommand=...`, `https://gitlab.com/a/b.git`)
- `redactSecrets` (`ghp_1234567890abcdef`, `github_pat_1234567890abcdef`, `Bearer my_secret_tok`, `https://user:pass123@github.com/x/y.git`)
- `plannedCommitInvalid` (future date `2099-01-01`, invalid calendar `2025-02-30`, bad tz `UTC+7`, empty/oversized message, negative/future `unixSeconds` against `referenceUnixNow`)
- `porcelainCases` (initial unborn branch, normal branch with ahead/behind `# branch.ab +3 -1`, detached HEAD, dirty working tree with `? untracked.txt`)
- `unsafeRepoPaths` (`""`, `"   "`, `"C:\\Windows\\System32"`, `"\\\\server\\share\\repo"`, `"C:\\temp\\repo:stream"`, `"C:\\temp\\CON"`, `"C:\\temp\\trailing."`)
- `unsafeWorkspaceSubdirs` (`["src", "src-tauri", "server", "node_modules", "dist", "tests", ".agents", "docs"]`)
- `emailMatchCases` (`matched`, `noreply-matched`, `mismatch`, `unknown`)
- `batchRecordCases` (`SA-04`: valid record vs invalid branch `--evil`, `main..bad`, `refs.lock`, invalid SHA `not-a-sha`, `commitCount: 0`)

Create `tests/contractVectors.test.ts` asserting `validateSafeRepoPath` blocks `<workspaceRoot>/src-tauri` and verifies every vector in `contract-vectors.json` against `pathGuard.ts`, `storageService.ts`, `gitService.ts`, and `ghCliService.ts`.

- [ ] **Step 2: Run test to verify FAIL (`src-tauri` not yet blocked)**

Run: `npx.cmd tsx --test tests/contractVectors.test.ts`
Expected: FAIL asserting `validateSafeRepoPath('<root>/src-tauri')` throws blocked internal subdir error.

- [ ] **Step 3: Install Tauri deps (`@tauri-apps/cli@2.13.0`, `@tauri-apps/api@2.13.0`), update `pathGuard.ts`, `vite.config.ts`, `.gitignore`, `package.json`, and scaffold `src-tauri/`**

1. Run: `npm install -D @tauri-apps/cli@^2.13.0 && npm install @tauri-apps/api@^2.13.0` (keep `node-gyp` unused; pure Rust + JS).
2. Add `'src-tauri'` to `BLOCKED_WORKSPACE_SUBDIRS` in `server/services/pathGuard.ts:34-42`, add `strictPort: true` and `clearScreen: false` in `vite.config.ts`, add `src-tauri/target/` to `.gitignore`, and add scripts `"tauri": "tauri"`, `"tauri:dev": "tauri dev"`, `"tauri:build": "npm run icons:build && tauri build"` in `package.json` (leave Electron `"dist:win"` untouched until Task 7).
3. Create `src-tauri/Cargo.toml` with package `name = "github-contribution-filler"`, lib `name = "github_contribution_filler_lib"`, dependencies:
   - `tauri = { version = "2", features = [] }`
   - `tauri-plugin-dialog = "2"`
   - `tauri-plugin-single-instance = "2"`
   - `serde = { version = "1", features = ["derive"] }`
   - `serde_json = "1"`
   - `tokio = { version = "1", features = ["process", "time", "sync", "io-util", "fs", "macros", "rt-multi-thread"] }`
   - `reqwest = { version = "0.12", default-features = false, features = ["json", "native-tls"] }`
   - `chrono = { version = "0.4", features = ["clock"] }`
   - `regex = "1"`
   - `uuid = { version = "1", features = ["v4"] }`
   - `[dev-dependencies] tempfile = "3"`
   - `[profile.release] opt-level = "s"; lto = true; codegen-units = 1; panic = "abort"; strip = true`
4. Create `src-tauri/tauri.conf.json`:
   - `productName: "GitHub Contribution Filler"`, `version: "1.0.0"`, `identifier: "com.thuantran.contributionfiller"`
   - `build`: `devUrl: "http://127.0.0.1:5173"`, `beforeDevCommand: "npm run dev:client"`, `frontendDist: "../dist"`, `beforeBuildCommand: "npm run build:client"`
   - `app`: `withGlobalTauri: false`, main window (`label: "main"`, `create: false`, `title: "GitHub Contribution Graph Filler"`, `width: 1400`, `height: 880`, `minWidth: 960`, `minHeight: 680`, `center: true`, `theme: "Dark"`, `backgroundColor: "#0d1117"`, `visible: false`), `security.csp` matching Global Constraints.
   - `bundle`: `active: true`, `targets: ["nsis"]`, `icon: ["../build/icon.ico", "../build/icon.png"]`, `windows: { webviewInstallMode: { type: "downloadBootstrapper" }, nsis: { installMode: "currentUser", installerIcon: "../build/icon.ico" } }`.
5. Create `src-tauri/capabilities/default.json` (`permissions: ["core:default"]` only), `src-tauri/build.rs`, `src-tauri/src/main.rs`, stub `src-tauri/src/lib.rs` (`#![forbid(unsafe_code)]`), and `src-tauri/src/models.rs` with all DTO structs using `#[serde(rename_all = "camelCase")]`.

- [ ] **Step 4: Run Node contract test & Rust cargo check**

Run: `npx.cmd tsx --test tests/contractVectors.test.ts; if ($LASTEXITCODE -eq 0) { cargo check --manifest-path src-tauri/Cargo.toml }`
Expected: Node test PASS; `cargo check` compiles workspace scaffold + `models.rs` with 0 errors and `#![forbid(unsafe_code)]`.

- [ ] **Step 5: Verify clean git diff & commit**

Run: `git status --short; git -C "e:\luyentaphe\portfolio\Tool\contribution-repo" rev-list --count HEAD` (`17`)
Commit locally: `git add .gitignore vite.config.ts package.json package-lock.json server/services/pathGuard.ts tests/fixtures/contract-vectors.json tests/contractVectors.test.ts src-tauri && git commit -m "chore: scaffold tauri v2 workspace and shared contract vectors"`

---

### Task 2: Rust PathGuard, Verbatim Normalizer, Secret Redactor & `SA-04` Atomic Storage

**Files:**
- Create: `src-tauri/src/path_guard.rs`, `src-tauri/src/storage.rs`
- Modify: `src-tauri/src/lib.rs` (declare `pub mod path_guard; pub mod storage;`)

**Interfaces:**
- Consumes: `crate::models::{ToolConfig, ToolConfigPatch, BatchRecord}`, `tests/fixtures/contract-vectors.json`
- Produces:
  - `path_guard::normalize_windows_verbatim(p: &Path) -> Result<PathBuf, String>`
  - `path_guard::canonicalize_clean(p: &Path) -> Result<PathBuf, String>`
  - `path_guard::validate_safe_repo_path(raw: &str, workspace_root: &Path, extra_roots: &[PathBuf]) -> Result<PathBuf, String>`
  - `path_guard::redact_secrets(text: &str) -> String`
  - `path_guard::resolve_cli_binary(name: &str, env_override: Option<&Path>) -> Option<PathBuf>`
  - `storage::is_safe_batch_record(rec: &BatchRecord) -> bool`
  - `storage::StoragePaths { pub config_file: PathBuf, pub history_file: PathBuf, pub default_repo_path: PathBuf }`
  - `storage::StorageService` (`new(paths, app_root, extra_roots)`, `read_config()`, `write_config(ToolConfigPatch)`, `read_history()`, `append_batch(BatchRecord)`, `pop_batch_by_id(&str)`, `get_latest_batch_for_repo(&Path)`)

- [ ] **Step 1: Write failing Rust unit tests in `path_guard.rs` & `storage.rs`**

Include inline `#[cfg(test)]` tests:
- `test_contract_vectors_path_guard_and_redact`: loads `../../tests/fixtures/contract-vectors.json` via `include_str!` and verifies every `unsafeRepoPaths`, `unsafeWorkspaceSubdirs`, and `redactSecrets` expectation.
- `test_canonical_verbatim_strip_and_unc_rejection` *(Review Focus #1)*: asserts `normalize_windows_verbatim(Path::new(r"\\?\C:\Temp\repo")).unwrap() == PathBuf::from(r"C:\Temp\repo")`, rejects `r"\\?\UNC\server\share"`, and rejects a real `tempdir` junction/symlink pointing to `C:\Windows\System32`.
- `test_contract_vectors_batch_record_sa04` *(Review Focus #2)*: verifies `is_safe_batch_record` against all `batchRecordCases` in `contract-vectors.json` and verifies that `read_history()` filters out corrupted/unsafe JSON records in `.tool-history.json` while preserving valid records.
- `test_storage_atomic_write_sanitize_and_history_lifo`: verifies nested directory creation, invalid `startHour`/`endHour` clamping, fallback when stored `repoPath` points to blocked `Windows`, append + LIFO `get_latest_batch_for_repo` (case-insensitive Windows match) + `pop_batch_by_id`, and atomic write `.tmp` cleanup.

- [ ] **Step 2: Run Rust tests to verify FAIL**

Run: `cargo test --manifest-path src-tauri/Cargo.toml path_guard`
Expected: FAIL (`module path_guard not defined`).

- [ ] **Step 3: Implement `path_guard.rs` and `storage.rs`**

Key algorithm points:
- `normalize_windows_verbatim`: if path string starts with `\\?\UNC\` or `\\.\`, return `Err("Đường dẫn UNC hoặc thiết bị mạng bị chặn vì không an toàn.")`; if it starts with `\\?\` followed by `[A-Za-z]:\`, strip `\\?\`.
- `canonicalize_clean(p: &Path)`: runs `std::fs::canonicalize(p)` and pipes the result through `normalize_windows_verbatim`.
- `resolve_with_real_ancestor`: pop missing trailing segments until an existing ancestor succeeds with `canonicalize_clean`, then re-append missing segments.
- `redact_secrets`: use `std::sync::LazyLock<Regex>` for `URL_CREDENTIALS_RE` and `SECRET_TOKEN_RE`.
- `read_history`: read `.tool-history.json` into `serde_json::Value`; if `Value::Array(items)`, filter-map each item via `serde_json::from_value::<BatchRecord>(item).ok().filter(is_safe_batch_record)`.
- `write_json_atomic`: serialize pretty JSON (`2`-space indentation), write + `flush` to `<file>.<pid>.<uuid>.tmp`, execute `std::fs::rename` with 3 retries (`20ms` sleep on transient Windows lock error), and `remove_file(&tmp)` on failure, serialized under `StorageService`'s `Arc<tokio::sync::Mutex<()>>`.

- [ ] **Step 4: Run `cargo test` to verify PASS**

Run: `cargo test --manifest-path src-tauri/Cargo.toml`
Expected: PASS (all `path_guard` and `storage` tests pass, 0 warnings/unsafe).

- [ ] **Step 5: Commit locally**

Run: `git add src-tauri/src && git commit -m "feat(tauri): port path_guard and sa-04 atomic storage to rust"`

---

### Task 3: Rust Git Service (`fast-import`, Canonical `SA-01`, 4-Layer Safe Push, Safe Undo)

**Files:**
- Create: `src-tauri/src/git.rs`
- Modify: `src-tauri/src/lib.rs` (declare `pub mod git;`)

**Interfaces:**
- Consumes: `crate::models::{RepoStatus, PushRepoResponse, PlannedCommit, CommitEntryInput, BatchRecord}`, `crate::path_guard::*`, `crate::storage::StorageService`
- Produces:
  - `git::SAFE_BATCH_WARNING_THRESHOLD: usize = 500`
  - `git::MAX_COMMITS_PER_BATCH: usize = 5000`
  - `git::MAX_ENTRIES_PER_PLAN: usize = 400`
  - `git::validate_planned_commit(commit: &PlannedCommit, today_str: &str, now_unix_seconds: i64) -> Result<PlannedCommit, String>`
  - `git::build_commit_plan(entries: &[CommitEntryInput], start_hour: u8, end_hour: u8, templates: &[String], today_str: &str) -> Result<Vec<PlannedCommit>, String>`
  - `git::get_repo_status(storage: &StorageService, raw_repo_path: &str) -> Result<RepoStatus, String>`
  - `git::init_dedicated_repo(storage: &StorageService, raw_repo_path: &str) -> Result<RepoStatus, String>`
  - `git::update_local_author(storage: &StorageService, raw_repo_path: &str, name: &str, email: &str) -> Result<RepoStatus, String>`
  - `git::set_remote_origin(storage: &StorageService, repo_mutex: &Mutex<()>, raw_repo_path: &str, raw_remote: &str) -> Result<RepoStatus, String>`
  - `git::execute_commit_plan(storage: &StorageService, repo_mutex: &Mutex<()>, raw_repo_path: &str, commits: Vec<PlannedCommit>) -> Result<(BatchRecord, RepoStatus), String>`
  - `git::undo_last_batch(storage: &StorageService, repo_mutex: &Mutex<()>, raw_repo_path: &str) -> Result<(BatchRecord, RepoStatus), String>`
  - `git::push_dedicated_repo(storage: &StorageService, repo_mutex: &Mutex<()>, raw_repo_path: &str, allow_local_remote_for_test: bool) -> Result<PushRepoResponse, String>`

- [ ] **Step 1: Write failing unit & temporary-repo integration tests in `git.rs`**

Tests required:
- `test_contract_vectors_git`: tests all `remoteUrlValid`, `remoteUrlInvalid`, `plannedCommitInvalid` (passing `referenceToday` and `referenceUnixNow` from `contract-vectors.json`), and `porcelainCases`.
- `test_build_commit_plan_boundary_hours_and_sorting` *(Review Focus #4)*: enforces `MAX_ENTRIES_PER_PLAN = 400`, `MAX_COMMITS_PER_BATCH = 5000`, invalid dates (`2025-02-30`), future dates, `0..=23` boundary hours, chrono DST fallback (`earliest`), `{date}`/`{index}` replacement, sorted `unixSeconds`.
- `test_sa01_ancestor_git_escape_and_posix_toplevel` *(Review Focus #1)*: temp parent repo initialized with `git init`; asserts parent `get_repo_status` returns `isGitRepo == true` (even though Windows `git rev-parse --show-toplevel` outputs forward slashes `C:/...`), while an empty child subdir inside parent returns `isGitRepo == false`.
- `test_fast_import_5000_commits_and_timeout_cleanup` *(Review Focus #3)*: executes a `5000`-commit plan into a temp repo without deadlocking stdin/stderr pipes, asserts `git rev-list --count HEAD == 5000`, and verifies batch LIFO `undo_last_batch` restores cleanly (both soft reset and unborn branch `update-ref -d`).
- `test_safe_push_layers_and_no_force`: using a temp bare remote + temp repo (`allow_local_remote_for_test = true`): (1) rejects untracked file, (2) rejects tracked file, (3) pushes clean commits updating `aheadCount == 0` & `hasUpstream == true`, (4) pushes from divergent branch rejecting non-fast-forward with Vietnamese no-`--force` message.

- [ ] **Step 2: Run tests to verify FAIL**

Run: `cargo test --manifest-path src-tauri/Cargo.toml git`
Expected: FAIL (`module git not defined`).

- [ ] **Step 3: Implement `git.rs`**

Key algorithm points:
- Spawn `git.exe` with `.creation_flags(0x08000000)` + `.kill_on_drop(true)` + `.stdin(Stdio::null())` on non-piped commands (`10s` timeout normal git, `30s` fast-import & push) and `.env("GIT_TERMINAL_PROMPT", "0")` on `push`.
- In `get_repo_status`: verify `repo_path.join(".git").exists()`, then run `git rev-parse --show-toplevel`; canonicalize both `Path::new(toplevel.trim())` and `&repo_path` via `path_guard::canonicalize_clean` and compare lowercase strings on Windows (`SA-01`). Run the 4 status queries (`status --porcelain=v2 --branch`, `config --get-regexp`, `ls-files`, `rev-list --count HEAD`) concurrently via `tokio::join!`.
- In `run_fast_import_stream`: pre-assemble the entire validated commit stream + `done\n` into a `Vec<u8>`, take `child.stdin.take()`, and inside `tokio::time::timeout(Duration::from_secs(30), ...)` run `tokio::join!` writing `payload` + dropping `stdin` while awaiting `child.wait_with_output()`.

- [ ] **Step 4: Run `cargo test` to verify PASS**

Run: `cargo test --manifest-path src-tauri/Cargo.toml`
Expected: PASS (all `path_guard`, `storage`, and `git` tests green; `contribution-repo` untouched).

- [ ] **Step 5: Commit locally**

Run: `git add src-tauri/src/git.rs src-tauri/src/lib.rs && git commit -m "feat(tauri): implement hardened rust git service and 4-layer safe push"`

---

### Task 4: Rust GitHub CLI & GitHub API Services

**Files:**
- Create: `src-tauri/src/gh_cli.rs`, `src-tauri/src/github.rs`
- Modify: `src-tauri/src/lib.rs` (declare `pub mod gh_cli; pub mod github;`)

**Interfaces:**
- Consumes: `crate::models::{GitHubAccountStatus, GitHubRepoSummary, ContributionsResponse, DayContribution, EmailMatchEvaluation}`, `crate::path_guard::{redact_secrets, resolve_cli_binary}`
- Produces:
  - `gh_cli::GhRunner` async trait (`async fn run(&self, args: &[String]) -> Result<String, GhRunError>`)
  - `gh_cli::GhService` holding `15s` `account` & `30s` `repos` `tokio::sync::RwLock` TTL caches (`get_account_status`, `list_repos`, `fetch_contributions_via_gh`, `evaluate_email_match`, `clear_cache`)
  - `github::fetch_contributions(gh: &GhService, username: &str, year: &str, auth_mode: Option<&str>, token: Option<&str>) -> Result<ContributionsResponse, String>`
  - `github::parse_public_contributions_html(html: &str, username: &str, year: &str) -> Result<ContributionsResponse, String>`

- [ ] **Step 1: Write failing unit tests in `gh_cli.rs` & `github.rs`**

Tests required:
- `test_gh_blocks_auth_token`: asserts calling `gh auth token` via runner immediately returns `"Không được phép gọi gh auth token."` without executing `gh`.
- `test_gh_account_and_cache_ttl`: mock `GhRunner` returning `user` + `user/emails`, verifies `noreplyEmail` format `{id}+{login}@users.noreply.github.com`, verifies `emailScopeMissing = true` on 404 scope error, `ghInstalled = false` on NotFound, secret redaction in error messages, `15s`/`30s` TTL cache hits and `forceRefresh = true` bypass.
- `test_contract_vectors_email_match`: asserts all `emailMatchCases` from `contract-vectors.json` match exact status & suggested noreply email.
- `test_parse_public_html_reordered_attrs_and_tooltip_fallback` *(Review Focus #5)*: tests HTML containing: (a) `<td data-level="2" id="cell-1" data-date="2025-05-01">` with matching `<tool-tip for="cell-1">7 contributions on May 1.</tool-tip>` -> `count: 7, level: 2, isEstimatedCount: false`, (b) `<td id="cell-missing" data-date="2025-05-02" data-level="3">` without tooltip -> `count: 6 (LEVEL_FALLBACK_COUNTS[3]), isEstimatedCount: true`, (c) `<h2 id="js-contribution-activity-description">1,362 contributions in the last year</h2>` -> `totalContributions: 1362`.
- `test_fetch_contributions_validates_username_and_year_redacts_pat`: rejects malformed username/year before network call and masks `ghp_...`/`Bearer ...` in errors.

- [ ] **Step 2: Run tests to verify FAIL**

Run: `cargo test --manifest-path src-tauri/Cargo.toml gh`
Expected: FAIL (`module gh_cli / github not defined`).

- [ ] **Step 3: Implement `gh_cli.rs` and `github.rs`**

Key details:
- Shared `reqwest::Client` (`timeout(Duration::from_secs(15))`, user-agent `github-contribution-filler-local`, built with `native-tls`).
- `gh.exe` subprocess runs with `CREATE_NO_WINDOW` (`0x08000000`), `.kill_on_drop(true)`, `.stdin(Stdio::null())`, `15s` timeout.
- HTML attribute parsing: use `std::sync::LazyLock<Regex>` to extract `<td ...>` tags and match `data-date="..."`, `data-level="..."`, `id="..."` independently of attribute order; match `<tool-tip ...>...</tool-tip>` similarly for `for="..."`.

- [ ] **Step 4: Run `cargo test` to verify PASS**

Run: `cargo test --manifest-path src-tauri/Cargo.toml`
Expected: PASS (all `path_guard`, `storage`, `git`, `gh_cli`, and `github` tests green).

- [ ] **Step 5: Commit locally**

Run: `git add src-tauri/src/gh_cli.rs src-tauri/src/github.rs src-tauri/src/lib.rs && git commit -m "feat(tauri): implement rust gh cli service and github contributions fetcher"`

---

### Task 5: Tauri IPC Commands (Flat Top-Level Parameters), Programmatic Window Hardening & Modal Folder Picker

**Files:**
- Create: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`, `src-tauri/tauri.conf.json`

**Interfaces:**
- Consumes: `crate::models::*`, `crate::path_guard`, `crate::storage`, `crate::git`, `crate::gh_cli`, `crate::github`
- Produces:
  - Shared `AppState` (`storage: StorageService`, `gh: GhService`, `repo_mutex: Arc<tokio::sync::Mutex<()>>`)
  - 15 Backend IPC Commands with flat top-level parameters (`commits_preview`, `commits_execute`, `commits_undo`, `commits_history`, `github_account`, `github_repos`, `github_contributions`, `repo_get_config`, `repo_save_config`, `repo_status`, `repo_init`, `repo_author`, `repo_remote`, `repo_push`, `pick_repo_folder`) + `show_main_window`
  - URL guards: `is_allowed_app_url(url: &tauri::Url, is_debug: bool) -> bool` and `is_allowed_external_url(url: &tauri::Url) -> bool`

- [ ] **Step 1: Write failing unit tests in `lib.rs` & `commands.rs` for URL guards, threshold confirmation, and `repo_init` config persistence** *(Review Focus #6)*

Tests required:
- `test_is_allowed_app_url`: release mode allows `http://tauri.localhost/`, `https://tauri.localhost/`, `tauri://localhost/` and blocks `http://127.0.0.1:5173/`, `https://github.com/`, `file:///C:/foo`; debug mode also allows `http://127.0.0.1:5173/` and `http://localhost:5173/`, while still blocking `http://127.0.0.1:3001/` and `https://evil.com/`.
- `test_is_allowed_external_url`: allows `https://github.com/owner/repo` and `https://docs.github.com/en/...`; rejects `http://github.com/...`, `https://github.com:8443/...`, `https://user:pass@github.com/...`, `https://evil.com/`, `file:///`, `javascript:alert(1)`.
- `test_ipc_command_guards_and_side_effects`:
  1. Verifies `commits_execute` logic rejects empty commits, rejects `> 5000` commits, and rejects `501` commits when `confirm_large_batch` is `None` or `Some(false)` with `"vượt ngưỡng an toàn 500"`.
  2. Verifies `repo_init` logic persists `repoPath` into `.tool-config.json` before initializing the repository and returns the updated `config` + `status`.

- [ ] **Step 2: Run tests to verify FAIL**

Run: `cargo test --manifest-path src-tauri/Cargo.toml is_allowed`
Expected: FAIL (`is_allowed_app_url` not defined).

- [ ] **Step 3: Implement `commands.rs` and `lib.rs`**

Key details:
- All 15 `#[tauri::command]` handlers use flat top-level snake_case parameters matching the Spec §5.2 table (e.g., `pub async fn commits_execute(state: State<'_, AppState>, repo_path: Option<String>, commits: Vec<PlannedCommit>, confirm_large_batch: Option<bool>) -> Result<ExecuteResponse, String>`).
- `commands::repo_init`: validates `repo_path` (falling back to `config.repo_path`), calls `state.storage.write_config(ToolConfigPatch { repo_path: Some(target), ..Default::default() }).await`, then calls `git::init_dedicated_repo(&state.storage, &updated_config.repo_path).await`, returning `ConfigAndStatusResponse { config: updated_config, status }`.
- `commands::github_contributions`: after `github::fetch_contributions(...)` succeeds, calls `let _ = state.storage.write_config(ToolConfigPatch { github_username: Some(data.username.clone()), ..Default::default() }).await;` (persisting only username, never token).
- `setup` in `lib.rs`:
  - Configures `StorageService` (`app_data_dir` in release vs `<app_data_dir>-dev` in debug; default repo `<Documents>\ContributionFiller\contribution-repo`; protected `app_root` and `current_exe()?.parent()`).
  - Builds the `"main"` window from `app.config().app.windows[0]` (which has `"create": false` in `tauri.conf.json`) via `tauri::WebviewWindowBuilder::from_config(app.handle(), &win_cfg)?.on_navigation(|url| is_allowed_app_url(url, cfg!(debug_assertions))).build()?`.
- `pick_repo_folder`: require `window.label() == "main"`, open native OS folder picker with `.set_parent(&window)` + `tokio::sync::oneshot` callback, validate chosen path with `state.storage.validate_path(&chosen)` before returning `PickFolderResponse`.

- [ ] **Step 4: Run `cargo test` & `cargo check` to verify PASS**

Run: `cargo test --manifest-path src-tauri/Cargo.toml`
Expected: PASS (all unit + integration tests green, 0 warnings, `#![forbid(unsafe_code)]`).

- [ ] **Step 5: Commit locally**

Run: `git add src-tauri && git commit -m "feat(tauri): wire 15 flat-arg ipc commands, window builder guards, and modal folder picker"`

---

### Task 6: Frontend Dual-Transport Adapter (`src/utils/api.ts`), Folder Picker & Anti-Flash Mount

**Files:**
- Modify: `src/utils/api.ts:1-85`, `src/types/contribution.ts:169-178`, `src/components/SettingsDrawer.tsx:246-269,355`, `src/main.tsx:1-10`
- Create: `tests/apiTransport.test.ts`

**Interfaces:**
- Consumes: `src-tauri/src/commands.rs` (15 commands + `show_main_window`), `window.desktopApi` (for transitional backward compatibility until Task 7)
- Produces:
  - `src/utils/api.ts`: `isTauriRuntime(): boolean`, `isDesktopApp(): boolean`, `apiJson<T>(url: string, options?: RequestInit, invoker?: TauriInvoker): Promise<T>`, `pickDesktopFolder(invoker?: TauriInvoker): Promise<{ path: string | null; error?: string }>`, `notifyTauriReady(invoker?: TauriInvoker): Promise<void>`

- [ ] **Step 1: Write failing unit tests in `tests/apiTransport.test.ts`** *(Review Focus #6)*

Test cases (using injected mock `TauriInvoker` so pure Node `tsx --test` works without DOM or bundler):
1. All 14 REST route mappings translate accurately to Tauri command names & flat top-level `camelCase` args:
   - `POST /api/commits/preview` -> `commits_preview({ entries, startHour, endHour, messageTemplates })`
   - `POST /api/commits/execute` -> `commits_execute({ repoPath, commits, confirmLargeBatch })`
   - `POST /api/commits/undo` -> `commits_undo({ repoPath })`
   - `GET /api/commits/history` -> `commits_history({})`
   - `GET /api/github/account?refresh=1` -> `github_account({ forceRefresh: true })`
   - `GET /api/github/repos?limit=25&refresh=1` -> `github_repos({ limit: 25, forceRefresh: true })`
   - `POST /api/github/contributions` with header `X-GitHub-Token: ghp_abc` -> `github_contributions({ username, year, authMode, token: 'ghp_abc' })`
   - `GET /api/repo/config` -> `repo_get_config({})`
   - `POST /api/repo/config` -> `repo_save_config({ repoPath, githubUsername, startHour, endHour, messageTemplates })`
   - `GET /api/repo/status?path=C%3A%5CRepo` -> `repo_status({ path: 'C:\\Repo' })`
   - `POST /api/repo/init` -> `repo_init({ repoPath })`
   - `POST /api/repo/author` -> `repo_author({ repoPath, name, email })`
   - `POST /api/repo/remote` -> `repo_remote({ repoPath, remoteUrl })`
   - `POST /api/repo/push` -> `repo_push({ repoPath })`
2. Throws clean `Error` if Tauri `invoke` rejects with a string error, and routes unknown `/api/...` cleanly (fails fast in Tauri mode without silently hanging).
3. Falls back to HTTP `fetch` with `X-App-Session` header when `isTauriRuntime()` is `false` and no mock `invoker` is injected.
4. `pickDesktopFolder()` calls Tauri `pick_repo_folder` when inside Tauri runtime, or `window.desktopApi.pickRepoFolder()` when Electron preload is present, or returns `{ path: null }` in plain browser.

- [ ] **Step 2: Run test to verify FAIL**

Run: `npx.cmd tsx --test tests/apiTransport.test.ts`
Expected: FAIL (`isTauriRuntime` / `pickDesktopFolder` not exported).

- [ ] **Step 3: Update `src/utils/api.ts`, `src/components/SettingsDrawer.tsx`, `src/types/contribution.ts`, and `src/main.tsx`**

- In `src/utils/api.ts`: detect Tauri safely via `typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window`; lazily load `import('@tauri-apps/api/core')` only when no mock `invoker` is passed and `isTauriRuntime()` is true (preventing Node test import failure).
- In `src/components/SettingsDrawer.tsx`: replace Electron-only `isElectronDesktop` check with `isDesktopApp()` (`isTauriRuntime() || Boolean(window.desktopApi?.isElectron)`), and route `handlePickFolder` through `pickDesktopFolder()` keeping existing `pickingFolder` lock & error alert handling.
- In `src/main.tsx`: after `createRoot(...).render(...)`, call `requestAnimationFrame(() => { void notifyTauriReady(); })` so the dark Tauri window reveals cleanly after first React paint.

- [ ] **Step 4: Run tests, typecheck & Vite build to verify PASS**

Run: `npx.cmd tsx --test tests/apiTransport.test.ts; if ($LASTEXITCODE -eq 0) { npm run typecheck }; if ($LASTEXITCODE -eq 0) { npm run build:client }`
Expected: All pass (exit 0).

- [ ] **Step 5: Commit locally**

Run: `git add src/utils/api.ts src/types/contribution.ts src/components/SettingsDrawer.tsx src/main.tsx tests/apiTransport.test.ts && git commit -m "feat(ui): wire dual tauri ipc and express transport with anti-flash show"`

---

### Task 7: Windows Dual `.exe` Packaging, Pre-Retirement Gate, Electron Removal & Final Verification

**Files:**
- Create: `scripts/package-tauri-win.mjs`, `tests/tauriAndIcons.test.ts`
- Modify: `package.json`, `start-app.bat`, `.gitignore`
- Delete *(only AFTER Step 2 passes)*: `electron/`, `electron-builder.yml`, `scripts/build-electron.mjs`, `scripts/package-win.mjs`, `dist-electron/`, `tests/electronAndIcons.test.ts`, and remove `"main": "dist-electron/main.cjs"` plus `electron`, `electron-builder`, `esbuild` from `package.json`

**Interfaces:**
- Consumes: `src-tauri/` (`tauri build`), `build/icon.ico`, `public/*`
- Produces:
  - `release/GitHub Contribution Filler Setup 1.0.0.exe` (NSIS per-user installer `< 25 MB`)
  - `release/GitHub Contribution Filler Portable 1.0.0.exe` (standalone single-file `.exe` `< 25 MB`)
  - `scripts/package-tauri-win.mjs` verifying size & zero-leak invariant

- [ ] **Step 1: Write `scripts/package-tauri-win.mjs` and pre-check test**

`scripts/package-tauri-win.mjs`:
- Cleans `release/` first so old artifacts or temp directories are purged.
- Runs `npx.cmd tauri build` (after `npm run icons:build`).
- Copies compiled `src-tauri/target/release/github-contribution-filler.exe` -> `release/GitHub Contribution Filler Portable 1.0.0.exe`.
- Copies built NSIS installer `src-tauri/target/release/bundle/nsis/*-setup.exe` -> `release/GitHub Contribution Filler Setup 1.0.0.exe`.
- Runs mandatory checks & fails fast (`process.exit(1)`):
  1. Both Setup `.exe` and Portable `.exe` exist, non-zero size, and **both `< 25 * 1024 * 1024` bytes (`< 25 MB`)**.
  2. Scans `release/` ensuring **only** the expected `.exe` files exist in `release/` and **zero** leaked `.tool-config.json`, `.tool-history.json`, `contribution-repo`, `.env*`, `server/`, `src/` files or `win-unpacked/` Electron bloat remain.

- [ ] **Step 2: Run full Tauri Pre-Retirement Gate BEFORE touching Electron**

Run:
1. `cargo test --manifest-path src-tauri/Cargo.toml`
2. `npm run typecheck`
3. `node scripts/package-tauri-win.mjs`
4. Inspect exact sizes of `release\GitHub Contribution Filler Setup 1.0.0.exe` and `release\GitHub Contribution Filler Portable 1.0.0.exe` (confirm both `< 25 MB`), and run a quick live launch smoke check of `src-tauri\target\release\github-contribution-filler.exe` (launching from `target\release\` so `release\` stays 100% clean of any runtime folders) plus confirm `contribution-repo` is untouched (`17` commits).
Expected: **Do NOT delete Electron files until Steps 1–4 here pass 100%.**

- [ ] **Step 3: Write `tests/tauriAndIcons.test.ts` (replacing `tests/electronAndIcons.test.ts`) & remove Electron artifacts**

1. Create `tests/tauriAndIcons.test.ts` validating:
   - Multi-res `build/icon.ico`, `public/icon-192.png`, `public/icon-512.png`, `public/favicon.svg`, `public/manifest.webmanifest`, `formatHiDpiAvatarUrl` (`s=64`).
   - Express `createApp({ staticDistDir })` allowlist & CSP (still active for Express web fallback!).
   - `src-tauri/tauri.conf.json` enforces dark `#0d1117` window, `"create": false`, `withGlobalTauri: false`, CSP (`object-src 'none'`, `frame-ancestors 'none'`, `script-src 'self'`), `installMode: "currentUser"`, `downloadBootstrapper`.
   - `src-tauri/capabilities/default.json` has only `core:default` (no `shell` or broad `fs` scopes).
   - Zero Electron leftovers (`!fs.existsSync('electron')`, `!fs.existsSync('electron-builder.yml')`, no `main` pointing to `dist-electron`, no `electron` / `electron-builder` in `package.json`).
2. Remove `electron/`, `electron-builder.yml`, `scripts/build-electron.mjs`, `scripts/package-win.mjs`, `dist-electron/`, `tests/electronAndIcons.test.ts`, remove `"main": "dist-electron/main.cjs"` and Electron scripts/devDependencies from `package.json`, point `"dist:win": "node scripts/package-tauri-win.mjs"`, update `.gitignore`, and update `start-app.bat` (`release\GitHub Contribution Filler Portable*.exe` -> installed `%LOCALAPPDATA%\Programs\GitHub Contribution Filler\github-contribution-filler.exe` -> `src-tauri\target\release\github-contribution-filler.exe` -> `npm run tauri:dev` -> `npm run app`).

- [ ] **Step 4: Run Final End-to-End Verification Gate & Security Scan**

Run in PowerShell:
- `cargo test --manifest-path src-tauri/Cargo.toml`
- `npm test` (confirm ALL suites pass, 0 fail, 0 skip)
- `npm run typecheck`
- `npm run dist:win` (fresh clean build producing final NSIS Setup + Portable `.exe` under `< 25 MB` & 0 leaks)
- Static security scan across `src-tauri/src/`, `server/`, `src/`: zero `unsafe` in `src-tauri/src/`, zero `--force` command args, zero `git reset --hard`, zero `git clean`, zero `localStorage`/`sessionStorage`, zero `gh auth token`.
- Live headless production UI check (`npm run build:client` + static Express `dist/` at `1440x900`) verifying zero console/CSP errors and crisp icons, AND verify `git -C "e:\luyentaphe\portfolio\Tool\contribution-repo" rev-list --count HEAD` == `17`.

- [ ] **Step 5: Commit locally (NEVER push)**

Run: `git status --short` -> confirm clean expected file list (no `.tool-config.json`, `.tool-history.json`, `release/`, `target/`, `contribution-repo/`).
Run: `git add -A && git commit -m "feat: switch windows desktop packaging from electron to tauri v2 rust"`
Verify `git status --short --branch` shows `## main...origin/main [ahead ...]` cleanly.
