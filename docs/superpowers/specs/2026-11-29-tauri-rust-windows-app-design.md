# Design Doc: GitHub Contribution Filler — Tauri v2 (Rust) Windows Desktop App (Hardened Audit Edition)

**Date:** 2026-11-29
**Status:** Audited & Hardened (10 Architectural/Security Refinements Applied)
**Target Repo:** `e:\luyentaphe\portfolio\Tool`

---

## 1. Intent & Why

The existing Electron 45 Windows build works and passes all 43 automated tests, but unpacks to **368.68 MB** (`GitHub Contribution Filler Setup 1.0.0.exe` is **117.2 MB**), because Electron bundles an entire Chromium binary (`~239 MB`), 55 Chromium locale packs (`~49 MB`), graphics/media DLLs (`~70 MB`), and redundant `node_modules` inside `app.asar` (`~10.7 MB`), while our actual compiled app code is under **2 MB**.

Replacing the Electron shell and desktop backend with **Tauri v2 (Rust)** using the built-in **Windows WebView2 Runtime** (already verified present on Windows 10/11) eliminates both Chromium and Node/Express from the distributed desktop executable. Target footprint:
- **Unpacked / Portable `.exe`:** `~7–12 MB` (single binary, ~12–18 MB unpacked NSIS install; down ~95% from `368.68 MB`)
- **NSIS Windows Setup `.exe`:** `~3.5–6 MB` (down ~94%–96% from `117.2 MB`)

At the same time, **100% of the React + TypeScript UI, multi-resolution crisp icons, and all security invariants remain intact**.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
1. **Pure Rust Desktop Backend (`src-tauri/`):** Port all backend logic from `server/services/*` (`pathGuard`, `storageService`, `gitService`, `ghCliService`, `githubService`) into native Rust Tauri commands with **zero Node.js sidecar**.
2. **Preserve Web Dev Fallback (`Hướng 1`):** Keep `server/` (Express backend), `npm run dev`, and `npm run app` working cleanly for fast browser debugging without needing Rust recompilation on UI-only edits.
3. **Retire Electron Completely (After Tauri Verification):** Once Tauri builds and passes all Rust + frontend + live UI checks, remove `electron/`, `electron-builder.yml`, `scripts/build-electron.mjs`, `scripts/package-win.mjs`, `"main": "dist-electron/main.cjs"`, and `electron` / `electron-builder` / `esbuild` devDependencies so the repo stays clean.
4. **100% Contract & Security Parity:** Keep exact `camelCase` JSON payloads matching `src/types/contribution.ts`, exact `SA-01..SA-05`, `HD-01`, `HD-02`, and 4-Layer Safe Push guarantees, plus per-user non-admin NSIS packaging (`installMode: "currentUser"`).

### Non-Goals
- Rewriting React components, styling (`src/styles/github-dark.css`), crisp icon pipeline (`scripts/build-icons.mjs`), or `Icons.tsx`.
- Supporting macOS/Linux installers in this phase (focus is Windows x64 NSIS / WebView2, though standard cross-platform Rust crates keep portability open).
- Implementing commercial Authenticode EV code signing (the personal build remains unsigned, with clear SmartScreen run instructions).

### Anti-Goals (Must Never Happen)
- **Never** touch, modify, commit to, or package the user's real repository at `e:\luyentaphe\portfolio\Tool\contribution-repo`.
- **Never** weaken `validateSafeRepoPath`, `validateSafeRemoteUrl`, 4-Layer Safe Push, or safe `undoLastBatch` (`--soft` / `update-ref -d` only; **never** `--force`, `git reset --hard`, or `git clean`).
- **Never** spawn `cmd.exe` / PowerShell / shell interpolation when executing `git` or `gh`, and **never** call `gh auth token` or persist GitHub PATs to disk or WebStorage.
- **Never** bundle a Node.js sidecar into the Tauri build (that would leave the app at ~85 MB instead of ~15 MB).

---

## 3. Dev Environment Constraints & Prerequisites

Direct inspection on `2026-11-29` established that all required toolchains are installed and active:
- **Node & Package Manager:** `Node v24.18.0`, `winget`, `@tauri-apps/cli@2.12.x`, `@tauri-apps/api@2.12.x`.
- **Rust Toolchain:** `rustc 1.100.1`, `cargo 1.100.1`, default `stable-x86_64-pc-windows-msvc`, `RUSTUP_HOME=E:\Rust\.rustup`, `CARGO_HOME=E:\Rust\.cargo`, `E:\Rust\.cargo\bin` on `PATH` (supports standard library `std::sync::LazyLock` and `std::sync::OnceLock` out of the box).
- **MSVC & Windows SDK:** `E:\VSBuildTools` (`MSVC 14.44.35207`, `Microsoft.VisualStudio.Component.VC.Tools.x86.x64`), `Windows SDK 10.0.26100.0`.
- **Browser & WebView2:** Microsoft **Edge WebView2 Runtime** `158.0.4370.45`, Microsoft Edge, `git`, `gh`, plus built multi-resolution icons at `build/icon.ico` and `build/icon.png`.
- **Implication:** No blocking setup remains; implementation starts directly with a fast toolchain smoke assertion before scaffolding `src-tauri/`. End-user machines receiving the built `.exe` need nothing extra (NSIS also sets WebView2 `downloadBootstrapper` as fallback for legacy Windows 10 systems).

---

## 4. Approaches Considered & Selected

Three architectural options were evaluated during brainstorming:

| Option | Unpacked Size | Setup `.exe` | Tradeoff Summary |
| :--- | :---: | :---: | :--- |
| **A — Trim Electron 45** (keep 2 locales, strip duplicate `node_modules`) | ~305–312 MB | ~85–95 MB | Fast tweak, still ships Chromium (~300 MB floor). Rejected by user ("space require tận hơn 300mb"). |
| **B — Edge `--app` Mode + Node SEA / local Node** | ~80–90 MB (SEA) / ~3–5 MB (local) | ~35–40 MB / ~2–3 MB | No Rust needed, relies on Edge window + PowerShell folder dialog, less native desktop polish. |
| **C — Tauri v2 (Rust + WebView2)** | **~12–18 MB** | **~4–7 MB** | **Chosen.** Smallest standalone native Windows app (~95% smaller), zero Chromium/Node shipped; requires porting backend logic to Rust + installing MSVC/Rust toolchain once on dev machine. |

**Coexistence Strategy Selected (`Hướng 1 — Khuyên dùng`):**
- **Tauri v2 (`src-tauri/`)** becomes the production Windows desktop runtime and primary desktop app.
- **`server/` (Express)** stays in the repo strictly for browser-based UI development (`npm run dev` / `npm run app`). `src/utils/api.ts` detects whether the frontend runs inside Tauri (`isTauriRuntime()`) or a regular browser: inside Tauri it routes calls via `@tauri-apps/api/core` `invoke(...)`; in a browser it keeps using `fetch` + `X-App-Session`.
- **Rejection rationale for Hướng 2 (deleting `server/`):** Keeping Express dev mode avoids waiting for Rust/Cargo incremental rebuilds while tweaking CSS/React in a browser tab, at zero runtime cost to the packaged Tauri `.exe`.

---

## 5. Architecture & Technical Specification (Hardened After Strict Audit)

### 5.1 Workspace Layout Changes
- **Add:** `src-tauri/`
  - `Cargo.toml`, `build.rs`, `tauri.conf.json`, `capabilities/default.json`
  - `src/main.rs`, `src/lib.rs`
  - `src/models.rs` — All serde structs/enums matching `src/types/contribution.ts` with `#[serde(rename_all = "camelCase")]`
  - `src/path_guard.rs` — Windows/junction/symlink path validator, `canonicalize_clean` verbatim normalizer, `std::sync::LazyLock<Regex>` secret redactor, CLI `OnceLock` resolver
  - `src/storage.rs` — Atomic JSON config & per-record `SA-04`-filtered batch history persistence under Tauri `app_data_dir()`
  - `src/git.rs` — `git` command runner, `fast-import`, status parser (`canonicalize_clean` `SA-01` toplevel check), commit planner, 4-Layer Safe Push, safe undo
  - `src/gh_cli.rs` — `gh` CLI runner (`gh auth token` strictly blocked), TTL caches (`15s` account, `30s` repos), GraphQL via `gh`
  - `src/github.rs` — `reqwest` (`default-features = false`, `json` + `native-tls` Windows SChannel) direct GitHub GraphQL (`PAT`) + public HTML contributions scraper/parser
  - `src/commands.rs` — 15 `#[tauri::command]` handlers using flat top-level parameter signatures exposed to WebView2 IPC + `show_main_window` anti-flash command
- **Modify:**
  - `vite.config.ts` — Add `strictPort: true` and `clearScreen: false` so `tauri dev` always binds `http://127.0.0.1:5173` deterministically
  - `src/utils/api.ts` — Unified transport router (`invoke` in Tauri runtime vs HTTP `fetch` in Express browser mode) + `pickDesktopFolder()` + `notifyTauriReady()`
  - `src/types/contribution.ts` — Generalize `DesktopApi` / runtime folder picking contract
  - `src/components/SettingsDrawer.tsx` — Enable the `Chọn thư mục…` button in both Tauri desktop mode (`isDesktopApp()`) and fallback tests
  - `src/main.tsx` — Call `notifyTauriReady()` (`show_main_window`) cleanly after React mounts in Tauri mode to prevent white flash
  - `server/services/pathGuard.ts` — Add `'src-tauri'` to `BLOCKED_WORKSPACE_SUBDIRS` alongside `'src'`, `'server'`, etc.
  - `package.json` & `.gitignore` — Add `@tauri-apps/cli`, `@tauri-apps/api`, `tauri:dev`, `tauri:build`, `dist:win` pointing to Tauri; ignore `src-tauri/target/` and keep ignoring `release/`
  - `start-app.bat` — Launch built Tauri `.exe` if present, otherwise `npm run tauri:dev` -> `npm run app`
- **Add Shared Contract Vectors:**
  - `tests/fixtures/contract-vectors.json` — Shared validation vectors (`pathGuard`, `redactSecrets`, `validateSafeRemoteUrl`, `extractGitHubRepoLabel`, `validatePlannedCommit`, `parsePorcelainBranchStatus`, `evaluateEmailMatch`, `batchRecordCases`) verified identically by both `cargo test` and `npm test` to prevent dual-backend drift.
- **Remove (after Tauri build & verification pass):**
  - `electron/`, `electron-builder.yml`, `scripts/build-electron.mjs`, `scripts/package-win.mjs`, `dist-electron/`, `"main": "dist-electron/main.cjs"`, and `electron` / `electron-builder` / `esbuild` from `package.json` (`tests/electronAndIcons.test.ts` retired/replaced by `tests/tauriAndIcons.test.ts`).

### 5.2 Tauri IPC Command Contract (1:1 Parity with Express Routes & Flat Argument Convention)

All frontend API calls in `src/App.tsx` go through `apiJson<T>(url, options)` in `src/utils/api.ts`. Rather than changing every call site across React components, `apiJson` parses the method + path/query and maps cleanly to the exact 15 Rust `#[tauri::command]` endpoints below.

**Critical Tauri v2 Deserialization Rule (Audit Fix #2):**
Every `#[tauri::command]` function in `src-tauri/src/commands.rs` MUST declare **flat top-level snake_case arguments** (NOT a nested `req: Struct` parameter). Tauri v2 automatically maps each snake_case Rust parameter (`repo_path`, `force_refresh`, `confirm_large_batch`, `start_hour`, `end_hour`, `message_templates`, `auth_mode`) to the corresponding top-level `camelCase` key in the JSON object passed to `invoke(cmd, args)`:

| Express Route | Tauri Command | Rust Top-Level Parameters (`snake_case` -> JS `camelCase`) | Output Payload (`camelCase`) |
| :--- | :--- | :--- | :--- |
| `POST /api/commits/preview` | `commits_preview` | `entries: Vec<CommitEntryInput>, start_hour: Option<u8>, end_hour: Option<u8>, message_templates: Option<Vec<String>>` | `PreviewResponse { totalCommits, exceedsSafeThreshold, threshold, commits }` |
| `POST /api/commits/execute` | `commits_execute` | `repo_path: Option<String>, commits: Vec<PlannedCommit>, confirm_large_batch: Option<bool>` | `ExecuteResponse { batch, status }` |
| `POST /api/commits/undo` | `commits_undo` | `repo_path: Option<String>` | `UndoResponse { undoneBatch, status }` |
| `GET /api/commits/history` | `commits_history` | *(none)* | `HistoryResponse { history }` |
| `GET /api/github/account` | `github_account` | `force_refresh: Option<bool>` | `GitHubAccountStatus` |
| `GET /api/github/repos` | `github_repos` | `limit: Option<usize>, force_refresh: Option<bool>` | `ReposResponse { repos }` |
| `POST /api/github/contributions` | `github_contributions` | `username: String, year: Option<String>, auth_mode: Option<String>, token: Option<String>` | `ContributionsResponse` |
| `GET /api/repo/config` | `repo_get_config` | *(none)* | `ConfigAndStatusResponse { config, status }` |
| `POST /api/repo/config` | `repo_save_config` | `repo_path: Option<String>, github_username: Option<String>, start_hour: Option<u8>, end_hour: Option<u8>, message_templates: Option<Vec<String>>` | `ConfigAndStatusResponse { config, status }` |
| `GET /api/repo/status` | `repo_status` | `path: Option<String>` | `StatusResponse { status }` |
| `POST /api/repo/init` | `repo_init` | `repo_path: Option<String>` | `ConfigAndStatusResponse { config, status }` |
| `POST /api/repo/author` | `repo_author` | `repo_path: Option<String>, name: Option<String>, email: Option<String>` | `StatusResponse { status }` |
| `POST /api/repo/remote` | `repo_remote` | `repo_path: Option<String>, remote_url: Option<String>` | `StatusResponse { status }` |
| `POST /api/repo/push` | `repo_push` | `repo_path: Option<String>` | `PushRepoResponse` |
| *(Desktop IPC)* | `pick_repo_folder` | `window: tauri::Window` | `PickFolderResponse { path, error }` |

**Contract & Route Side-Effect Parity Rules (Audit Fixes #5, #6, #7):**
- **Threshold confirmation in `commits_execute`:** Must enforce `SAFE_BATCH_WARNING_THRESHOLD = 500`:
  - `commits.is_empty()` -> `"Danh sách commit trống."`
  - `commits.len() > MAX_COMMITS_PER_BATCH` (5000) -> `"Số lượng commit (...) vượt quá giới hạn tối đa 5000 commit mỗi đợt."`
  - `commits.len() > 500 && !confirm_large_batch.unwrap_or(false)` -> `"Số lượng commit (...) vượt ngưỡng an toàn 500. Vui lòng xác nhận trước khi tạo."`
- **`repo_init` persists `repoPath` first:** Just like `server/routes/repo.ts:79-81`, `repo_init` validates the target path, persists it via `state.storage.write_config(ToolConfigPatch { repo_path: Some(target_path), ..Default::default() })`, and then calls `git::init_dedicated_repo`, returning `{ config, status }`.
- **`github_contributions` persists only `githubUsername`:** When `github_contributions` succeeds, it calls `state.storage.write_config(ToolConfigPatch { github_username: Some(data.username.clone()), ..Default::default() })` and drops `token` immediately from RAM (matching `server/routes/github.ts:59`).
- **Errors:** Every `Result<T, String>` returned from Rust runs its error message through `path_guard::redact_secrets(&msg)` before returning to WebView2.

### 5.3 Rust Core Services & Invariant Mapping (Hardened for Rust `1.100.1` + Windows)

1. **`path_guard.rs` (Port of `server/services/pathGuard.ts`)**
   - Uses `#![forbid(unsafe_code)]` across the entire `src-tauri` crate and `std::sync::LazyLock<Regex>` for precompiled regexes.
   - Blocks control chars (`0x00..=0x1f`), empty paths, UNC/network prefixes (`\\`, `//`, including `\\?\UNC\` and `\\.\`), NTFS Alternate Data Streams (`:` outside leading drive letter `C:`), trailing `.` / space on segments, Windows reserved device names (`CON|PRN|AUX|NUL|COM1-9|LPT1-9`).
   - Resolves existing ancestor via `std::fs::canonicalize` and **strips Windows verbatim `\\?\` prefix (`\\?\C:\...` -> `C:\...`) via `canonicalize_clean` while continuing to reject `\\?\UNC\...`** so drive-root/junction/toplevel equality works reliably without false UNC rejections.
   - Re-checks canonicalized path against: drive roots (`C:\`), Windows system dirs (`Windows`, `Program Files`, `Program Files (x86)`, `ProgramData`, `Recovery`, `$Recycle.Bin`, `System Volume Information`), `Users` root, user home root, sensitive home subdirs (`.ssh`, `.gnupg`, `.aws`, `.azure`, `.kube`, `.gemini`, `.config`, `.docker`, `.cargo`, `.rustup`, `.npm`, `.git-credentials`, `.gitconfig`, `AppData`), tool workspace subdirs (`src`, `src-tauri`, `server`, `node_modules`, `dist`, `tests`, `.agents`, `docs`), plus configured `app_root` & executable directory (`std::env::current_exe()?.parent()`).
   - `redact_secrets`: Regex scanner masking `gh[pousr]_[A-Za-z0-9_]{8,}`, `github_pat_[A-Za-z0-9_]{8,}`, `Bearer <token>`, and `https?://user:pass@` URL credentials with `<REDACTED>`.

2. **`storage.rs` (Port of `server/services/storageService.ts` + Audit Fix #4 `SA-04`)**
   - Packaged release Tauri desktop stores `.tool-config.json` and `.tool-history.json` in `app.path().app_data_dir()` (`%APPDATA%\com.thuantran.github-contribution-filler`), creating the directory recursively if missing.
   - In `tauri:dev` (`cfg!(debug_assertions)` without explicit override), isolates storage into `%APPDATA%\com.thuantran.github-contribution-filler-dev\` so dev runs never mutate workspace `.tool-config.json`, `.tool-history.json`, or `contribution-repo`.
   - Default suggested `repoPath`: `<Documents>\ContributionFiller\contribution-repo` via `app.path().document_dir()`, falling back cleanly if Documents is unavailable.
   - Atomic writes: serialize JSON -> write + `flush` to `<file>.<pid>.<uuid>.tmp` -> `std::fs::rename` with **bounded 3x retry (`20ms` backoff)** for transient Windows Defender / AV file locks, unlinking `.tmp` on failure, under `storage_mutex`.
   - **Per-Record `SA-04` History Validation (`read_history`):** Parses `.tool-history.json` as `serde_json::Value::Array`, deserializes each element individually, and filters with `is_safe_batch_record(&rec)` (verifying non-empty `id` and `repo_path`, `git::is_valid_branch_name(&rec.branch_name)`, `git::is_valid_git_sha(&rec.after_head_sha)`, valid optional `before_head_sha`, and `commit_count > 0`) so a single malformed record never bricks history or injects git flags.

3. **`git.rs` (Port of `server/services/gitService.ts` + Audit Fixes #3, #7, #9)**
   - Resolves `git.exe` via `OnceLock<PathBuf>` probing `PATH` + standard Windows fallback directories (`C:\Program Files\Git\cmd`, `Program Files (x86)\Git\cmd`, `%LOCALAPPDATA%\Programs\Git\cmd`) without `env::set_var`.
   - All `tokio::process::Command` spawns use `.creation_flags(0x08000000)` (`CREATE_NO_WINDOW`) on Windows, `.kill_on_drop(true)` so timeouts never orphan `.git/index.lock` holders, `Stdio::null()` on non-piped `stdin`, `GIT_TERMINAL_PROMPT=0` env on `push`, and enforce timeouts (`10s` regular git, `30s` `git fast-import` and `git push`).
   - **Canonicalized `SA-01` Toplevel Check (Audit Fix #3):** `git rev-parse --show-toplevel` on Windows outputs POSIX forward slashes (`E:/foo/bar`). `get_repo_status` canonicalizes both `Path::new(toplevel.trim())` and `repo_path` via `path_guard::canonicalize_clean` (and compares case-insensitively on Windows) so valid Windows repos never fail due to `/` vs `\` or `\\?\` prefix differences, while child subdirectories inside a parent `.git` repo are still strictly rejected.
   - **Deterministic `validate_planned_commit(commit, today_str, now_unix_seconds)` (Audit Fix #9):** Accepts `now_unix_seconds: i64` (`max_allowed_unix = now_unix_seconds + 86_400`) so contract-vector tests run deterministically at any wall-clock time.
   - **Deadlock-Free `fast-import` Streaming (Audit Fix #7):** Pre-builds the validated UTF-8 stream (`Vec<u8>`, ~900 KB max for 5,000 commits) + `done\n`, writes to `stdin` and drops `stdin` concurrently with `child.wait_with_output()` inside a 30s timeout.
   - **4-Layer Safe Push (`push_dedicated_repo`):** Requires initialized repo + valid non-detached branch + `trackedFileCount == 0 && isWorkingTreeClean` + `validate_safe_remote_url` + `totalCommitCount > 0`, runs `git push -u origin refs/heads/<branch>:refs/heads/<branch>` (**never `--force`**), and converts non-fast-forward rejection into the Vietnamese user-safe message.

4. **`gh_cli.rs` & `github.rs` (Port of `server/services/ghCliService.ts` & `githubService.ts`)**
   - `gh.exe` resolved via `OnceLock` (`PATH` + `C:\Program Files\GitHub CLI`, etc.) with `.creation_flags(0x08000000)`, `.kill_on_drop(true)`, and `15s` timeout.
   - Blocks `gh auth token` at runner entry identically to Node (`"Không được phép gọi gh auth token."`).
   - Uses `tokio::sync::RwLock` in-memory caches (`15s` TTL for `github_account`, `30s` TTL for `github_repos`, honoring `forceRefresh`).
   - Parses `gh api user` and `gh api user/emails` (gracefully setting `emailScopeMissing = true` on 403/404 scope errors) and `gh api "user/repos?sort=updated&per_page=N"`.
   - Priority order in `github::fetch_contributions`:
     1. Non-empty `token` -> `reqwest` GraphQL (`source: "graphql"`, `includesPrivate: true`)
     2. `authMode == Some("gh")` -> `gh api graphql` (`source: "gh-cli"`, `includesPrivate: true`)
     3. Default/public -> `reqwest` Public HTML (`source: "public-html"`, `includesPrivate: false`)

### 5.4 Tauri v2 Window Creation, Security & Windows NSIS Packaging

1. **Programmatic `WebviewWindowBuilder` with `"create": false` (Audit Fix #1)**
   - In `src-tauri/tauri.conf.json`, the `"main"` entry in `app.windows` sets `"create": false` (or `app.windows` is built via `WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?` inside `.setup(...)`).
   - This prevents Tauri v2 from auto-spawning `"main"` before `.on_navigation(...)` is attached and prevents the `"window with label 'main' already exists"` panic.
   - `.on_navigation(|url| is_allowed_app_url(url, cfg!(debug_assertions)))` locks the main WebView strictly to Tauri internal origins (`http://tauri.localhost`, `https://tauri.localhost`, `tauri://localhost`, plus `http://127.0.0.1:5173` / `http://localhost:5173` in debug builds).

2. **Strict CSP & Capabilities (`tauri.conf.json` + `capabilities/default.json`)**
   - `withGlobalTauri: false`; CSP:
     `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' https://avatars.githubusercontent.com data:; connect-src 'self' ipc: http://ipc.localhost; manifest-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'`
   - `capabilities/default.json` grants **only** `core:default`. Native folder picking runs inside Rust (`commands::pick_repo_folder`), validating `window.label() == "main"`, attaching `.set_parent(&window)`, awaiting via `tokio::sync::oneshot`, and validating the selected path with `storage.validate_path(&chosen)` before returning `PickFolderResponse`.

3. **Windows Bundle, Dual `.exe` Artifacts & Clean Temp Smoke Test (Audit Fix #10)**
   - `[profile.release]` enables `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.
   - `scripts/package-tauri-win.mjs` outputs `release/GitHub Contribution Filler Setup 1.0.0.exe` and `release/GitHub Contribution Filler Portable 1.0.0.exe`, verifies both are `< 25 MB`, verifies `release/` contains **only** those two `.exe` files (0 leaked config/history/repo/source files), and when running live launch smoke checks, copies or launches the binary with working directory outside `release/` so WebView2 never drops temp folders inside `release/`.

---

## 6. Testing & Verification Strategy

1. **Shared Contract Vectors (`tests/fixtures/contract-vectors.json`):** Verified identically by both `cargo test` (Rust) and `tests/contractVectors.test.ts` (Node) covering `validateSafeRepoPath`, `redactSecrets`, `validateSafeRemoteUrl`, `extractGitHubRepoLabel`, `validatePlannedCommit` (with fixed reference `nowUnixSeconds`), `parsePorcelainBranchStatus`, `evaluateEmailMatch`, and `batchRecordCases` (`SA-04`).
2. **Rust Unit & Integration Tests (`cargo test` in `src-tauri/`):** Covers `SA-01` (including forward-slash `rev-parse --show-toplevel` on Windows) through `SA-04`, Windows verbatim `\\?\` normalization, atomic writes + lock retry, `fast-import` 5,000-commit streaming & timeout drop safety, 500-commit threshold confirmation in `commits_execute`, `repo_init` config persistence, 4-Layer Safe Push, safe Undo, mocked `gh` runner (`15s`/`30s` TTL cache, `gh auth token` block), and HTML scraper + fallback counts.
3. **Frontend & Express Fallback Tests (`npm test`):** Covers `contractVectors.test.ts`, `apiTransport.test.ts` (`apiJson` + folder picker Tauri/Browser switching + flat `camelCase` IPC keys), `tauriAndIcons.test.ts` (crisp icons + Tauri capability/CSP/bundle guards + zero Electron leftovers), plus `security.test.ts`, `ghCliService.test.ts`, and `pushAndStatus.test.ts`.
4. **Packaged Windows Build & Live Verification:** Run `cargo test`, `npm test`, `npm run typecheck`, `npm run build:client`, and `npm run dist:win`; record exact Setup `.exe` & Portable `.exe` sizes; verify WebView2 launch + clean UI; confirm `e:\luyentaphe\portfolio\Tool\contribution-repo` untouched (`17` commits).
