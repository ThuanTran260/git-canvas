# Rust Workspace Review Fixes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix the High/Medium (and cheap Low) findings of the 2026-12-01 whole-branch review of the pure-Rust iced workspace.

**Architecture:** Four independent tracks with disjoint file ownership, each on its own worktree branched from `fix/rust-review-findings` (commit `30c5d71`, which already adds the shared field `RepoStatus.unsafe_config_key: Option<String>` and `git::unsafe_repo_config_message(key: &str) -> String`). The coordinator merges the tracks back into `fix/rust-review-findings`.

**Tech Stack:** Rust 1.100.1, Cargo workspace (`crates/core` = `git-canvas-core`, `crates/desktop` = `git-canvas-desktop` on iced 0.14, `crates/xtask`), Git CLI, NSIS, GitHub Actions.

**Spec:** the three review reports (gitignored, read them by absolute path):
- `E:\luyentaphe\portfolio\Tool\.superpowers\review-2026-12-01\w1-core-security.md` (W1)
- `E:\luyentaphe\portfolio\Tool\.superpowers\review-2026-12-01\w2-desktop.md` (W2)
- `E:\luyentaphe\portfolio\Tool\.superpowers\review-2026-12-01\w3-domain.md` (W3)

## Global Constraints

- Only edit the files your track owns (listed per track). Anything else: write it under "Còn lại" in your report.
- `#![forbid(unsafe_code)]` stays in every crate. No new runtime dependency except the `open` feature in Track B.
- User-facing strings are Vietnamese with diacritics; code comments, test names, commit messages are English.
- Keep the existing line endings of each file you edit (several files are CRLF).
- `git add` explicit paths only; never `git add -A`/`.`; never touch `contribution-repo/`.
- Done means: `cargo test --workspace --locked` and `cargo clippy --workspace --all-targets --locked -- -D warnings` both pass on your branch.
- Tests that create temp repos must work when `%TEMP%` is under AppData: follow how existing tests in `crates/core/src/git.rs` (`test_storage`, line ~1574) set up storage and paths.

## Review Focus

- A freshly created dedicated repo (`git init` → set author → add origin → `push -u`) must still be accepted by the allowlist: every key Git itself writes on that path is allowed. (Track A test `allowlist_accepts_keys_written_by_normal_flow`.)
- A repo bound in config that is later found unsafe must not block app startup: `repo_get_config_service` returns `Ok` with `status.unsafe_config_key = Some(..)`, and Step 2 shows the refusal so the user can pick another folder. (Track A test `unsafe_repo_status_is_ok_with_key`; Track C test `step2_shows_unsafe_config_refusal`.)
- A single click that delivers press and release in one event batch must never leave a hold running. (Track B test `press_and_release_in_one_batch_cancels`.)
- A preview computed for inputs that changed before it arrived must never be executable. (Track C test `stale_preview_is_dropped_and_not_executable`.)
- Error toasts from push/execute/undo stay visible until the user dismisses them, even when more toasts arrive. (Track B test `error_toasts_do_not_expire_and_survive_eviction`.)

---

### Task A: Core — repo-local config allowlist and init ordering (W1 H-1, W1 L-1, W2 M-2, W2 M-4)

Agent: sonnet, effort high.

**Files:**
- Modify: `crates/core/src/git.rs` (constants ~L32-50, `inspect_repo` ~L750-850, `init_dedicated_repo`, `update_local_author`, `set_remote_origin`, `execute_commit_plan`, `undo_last_batch`, `push_with_timeout`, tests module)
- Modify: `crates/core/src/services.rs` (`repo_init_service` ~L461-480, tests)

**Interfaces:**
- Consumes (already on base): `RepoStatus.unsafe_config_key: Option<String>`, `git::unsafe_repo_config_message(key: &str) -> String`.
- Produces: `get_repo_status` returns `Ok(RepoStatus)` with `is_git_repo: true`, `unsafe_config_key: Some(key)` and all other git-derived fields empty/default when the repo is refused; every write function returns `Err(unsafe_repo_config_message(key))` for such a repo.

Allowlist (exact match on the name printed by `git config --local --no-includes --name-only --list`; Git prints section and key lowercased and keeps subsection case):
- exact: `core.repositoryformatversion`, `core.filemode`, `core.bare`, `core.logallrefupdates`, `core.symlinks`, `core.ignorecase`, `core.precomposeunicode`, `core.autocrlf`, `core.eol`, `core.safecrlf`, `user.name`, `user.email`, `remote.origin.url`, `remote.origin.fetch`
- pattern: `branch.<any non-empty subsection>.remote`, `branch.<any non-empty subsection>.merge`
- Refusal keys: first disallowed name in output order; `gitdir` when `<repo>/.git` exists but is not a directory; `(không đọc được .git/config)` when the `git config` command fails.

- [ ] **Step 1: Write failing tests in `git.rs` tests module**
  - `include_path_filter_does_not_run_on_status`: W1 PoC1 — repo with one tracked file, `.git/info/attributes` = `* filter=evil`, `.git/config` gets `include.path=<abs evil.inc>`, `evil.inc` defines `filter.evil.clean` that writes a marker; touch the file; `get_repo_status` → `Ok`, `unsafe_config_key == Some("include.path")`, marker file does not exist.
  - `local_credential_helper_refused_before_push`: W1 PoC2 config (`credential.helper=` then `credential.helper=!<writes marker>`, `http.proactiveAuth=basic`, `http.proxy=http://127.0.0.1:1`, origin `https://github.com/octocat/poc-not-real.git`); `push_dedicated_repo(.., false)` → `Err` equal to `unsafe_repo_config_message("credential.helper")`; marker absent.
  - `pushurl_is_refused_by_allowlist`: `remote.origin.pushurl` set → status key `Some("remote.origin.pushurl")`.
  - `gitfile_dot_git_is_refused`: `.git` is a file containing `gitdir: <other>` → key `Some("gitdir")`.
  - `allowlist_accepts_keys_written_by_normal_flow`: `init_dedicated_repo` → `update_local_author` → `set_remote_origin` (GitHub URL) → manually `git config branch.main.remote origin` + `branch.main.merge refs/heads/main` → `get_repo_status` has `unsafe_config_key == None`.
  - `write_ops_refuse_unsafe_repo`: on a repo with `filter.x.clean` set, `update_local_author`, `set_remote_origin`, `init_dedicated_repo` each return `Err(unsafe_repo_config_message("filter.x.clean"))` and `.git/config` is unchanged.
- [ ] **Step 2: Run** `cargo test -p git-canvas-core include_path_filter local_credential pushurl_is_refused gitfile_dot_git allowlist_accepts write_ops_refuse` → all FAIL.
- [ ] **Step 3: Implement `async fn unsafe_local_config_key(repo_path: &Path) -> Option<String>` in `git.rs`** and call it in `inspect_repo` right after the `.git` existence check and **before** `rev-parse` (replace the `has_local_dot_git` metadata check so a non-directory `.git` yields `gitdir`). When it returns `Some`, return `Ok((status, vec![]))` where status = `empty_repo_status(..)` with `is_git_repo: true` and `unsafe_config_key` set. In `init_dedicated_repo`, `update_local_author`, `set_remote_origin`, `execute_commit_plan`, `undo_last_batch`, `push_with_timeout`: right after obtaining the status, `if let Some(key) = &status.unsafe_config_key { return Err(unsafe_repo_config_message(key)); }`.
- [ ] **Step 4: Add `--untracked-files=normal`** to the `status --porcelain=v2 --branch` call (W1 L-1). Rewrite the doc comment on `HOOKS_PATH_OVERRIDE` (~L32) to say hooks/fsmonitor are disabled by `-c` and all other program-running config is refused by the allowlist.
- [ ] **Step 5: `repo_init_service` ordering (W2 M-4)** — call `git::init_dedicated_repo(&state.storage, &target)` first; only on `Ok` call `write_config`. Test in `services.rs`: `init_failure_does_not_persist_config` — bind repo A, call `repo_init_service` with a path that is an existing *file*, expect `Err`, and `read_config().repo_path` still equals A.
- [ ] **Step 6: Run** `cargo test --workspace --locked` and clippy → PASS.
- [ ] **Step 7: Commit** `fix(core): refuse repos whose local git config can run programs` (and a second commit `fix(core): persist repo path only after init succeeds` if you prefer).

---

### Task B: Desktop widgets — hold button, overlays, opener, sticky errors (W2 H-1, M-1, M-3, M-5)

Agent: sonnet, effort medium.

**Files:**
- Modify: `crates/desktop/src/widgets/hold_button.rs`, `crates/desktop/src/widgets/toast.rs`, `crates/desktop/src/views/guide_zone.rs` (~L224-258), `crates/desktop/src/views/autofill_modal.rs` (~L163-172, L260-287), `crates/desktop/Cargo.toml`, `Cargo.lock`

**Interfaces:**
- Produces: `HoldConfirmButton` public API unchanged. `ToastStack::push` signature unchanged; `ToastItem.lifetime` becomes `Option<Duration>` (`None` for `ToastKind::Error`).

- [ ] **Step 1: Failing test `press_and_release_in_one_batch_cancels`** in `hold_button.rs`: build a `HoldConfirmButton` with `pressing = false`, a `bool` state, bounds `Rectangle::new(Point::ORIGIN, Size::new(100.0, 36.0))`, cursor `mouse::Cursor::Available(Point::new(10.0, 10.0))`; call `Program::update` with `ButtonPressed(Left)` then `ButtonReleased(Left)` on the same state; assert the published messages are `[start, cancel]`. Also `release_without_press_publishes_nothing`.
- [ ] **Step 2: Implement** `type State = bool;` — set `*state = true` when a press starts a hold; on release publish `on_cancel` (captured) when `*state || self.pressing`, then reset `*state = false`. Cursor-left/moved-out also reset the flag.
- [ ] **Step 3: Sticky error toasts (W2 M-5).** Tests in `toast.rs`: `error_toasts_do_not_expire_and_survive_eviction` (push 1 Error then 5 Info; after `now + 10s` pruning, the Error is still present and visible count ≤ `MAX_VISIBLE_TOASTS`), `info_toasts_still_expire`. Implement: `lifetime: Option<Duration>` (`None` for Error); expiry skips `None`; eviction removes the oldest non-Error item first, and only removes an Error when all items are Errors.
- [ ] **Step 4: Block click-through (W2 M-1).** Wrap the drawer panel in `guide_zone.rs` and the whole autofill modal overlay (backdrop + card) in `iced::widget::opaque(...)`; the backdrop must swallow every mouse button, not only left. If a headless `iced_runtime::UserInterface` harness compiles with the current dependency set (W2 used one; see its "Cách kiểm chứng"), add `drawer_panel_swallows_clicks` and `autofill_backdrop_swallows_right_click`; otherwise state in the report that this was verified by code reading only.
- [ ] **Step 5: Opener without powershell lookup (W2 M-3).** `crates/desktop/Cargo.toml`: `open = { version = "5", features = ["shellexecute-on-windows"] }`; run `cargo build -p git-canvas-desktop` so `Cargo.lock` updates; commit the lock change.
- [ ] **Step 6: Run** workspace tests + clippy → PASS.
- [ ] **Step 7: Commit** e.g. `fix(desktop): cancel holds released in the same event batch`, `fix(desktop): keep error toasts until dismissed`, `fix(desktop): block clicks through drawer and modal overlays`, `fix(desktop): open URLs via ShellExecuteExW`.

---

### Task C: Desktop app lifecycle — preview/execute/push guards and identity (W3 M1-M4, L1, L2, L4; W2 L-1, L-2, L-3)

Agent: sonnet, effort high.

**Files:**
- Modify: `crates/desktop/src/app.rs`, `crates/desktop/src/views/steps/step_commits.rs`, `crates/desktop/src/views/steps/step_push.rs`, `crates/desktop/src/views/steps/step_repo.rs`, `crates/desktop/src/views/steps/step_sync.rs` (only if needed for L4), `crates/core/src/workflow.rs`
- Modify (one line only): `crates/desktop/src/main.rs` window settings → `exit_on_close_request: false`

**Interfaces:**
- Consumes: `RepoStatus.unsafe_config_key`, `git_canvas_core::git::unsafe_repo_config_message`.
- Produces: `pub fn is_repo_ready(status: &RepoStatus) -> bool` in `crates/core/src/workflow.rs` = `is_git_repo && !is_detached_head && !author_name.trim().is_empty() && !author_email.trim().is_empty() && unsafe_config_key.is_none()`.

- [ ] **Step 1: Stale preview (W3 M1, W2 L-1).** Tests in `app.rs`: `stale_preview_is_dropped_and_not_executable` (dispatch preview, change `only_empty_cells` / year / `sync_username_input`, deliver `PreviewCompleted(Ok)` → `app.preview.is_none()`; with a preview whose key no longer matches, `ExecuteCommits` does not start `ActivityKind::Execute`), `execute_refused_while_lock_unverified`. Implement: store `preview_request_key: Option<String>` (from `current_preview_input_key()`) when dispatching; accept `PreviewCompleted` only if it equals the current key; `ExecuteCommits` returns early unless the stored key equals the current key and the lock is verified; add `!lock_unverified` to `can_execute` in `commit_action_gating`.
- [ ] **Step 2: Locked draft cells (W3 M2).** Test `locked_draft_cells_not_counted`: draft 4 commits on a date, then sync returns that date with contributions and only-empty on → `heatmap_grid.total_planned == 0`. Implement: build the grid's `draft_counts` from `visible_plan_from(&self.draft_counts, &locked_dates, self.year_option, self.today)` (convert entries back to a date→count map).
- [ ] **Step 3: Repo readiness (W3 M3 + allowlist UI).** Tests in `workflow.rs`: `repo_ready_requires_branch_author_and_safe_config` (detached / empty author / empty email / `unsafe_config_key` each → false). Test in `app.rs`: `step2_shows_unsafe_config_refusal` (status with key → Step 2 not Done and the view state carries `unsafe_repo_config_message(key)`). Implement `is_repo_ready` and use it at the three sites W3 names (`compute_workflow` `repo_ready`, `ExecuteCommits`, `view_stage_card` Commits branch); render the refusal text in `step_repo.rs` when the key is set.
- [ ] **Step 4: Effective username (W3 M4).** Test `boot_sync_matches_gh_login_when_saved_username_differs`. Implement `fn effective_username(&self) -> &str` (auth mode `Gh` and account authenticated → account login, else `sync_username_input`) and use it for lock, grid and fetch; apply `startup_identity` only on the first successful config load.
- [ ] **Step 5: Push guards (W2 L-2).** Tests: `push_disabled_while_status_unconfirmed`, `push_error_triggers_status_recovery`. Implement: `can_push` also requires `!status_unconfirmed`; `PushCompleted(Err)` goes through `recover_failed_mutation(err)`.
- [ ] **Step 6: Small parity fixes (W3 L1, L2, L4).** Tests: `select_year_refetches_when_synced` (not in PAT mode), `today_refreshes_on_window_focus`, `gh_refresh_with_new_login_reloads_repos_and_drops_gh_mode_when_logged_out`. Implement: `SelectYear` dispatches a fetch when `sync_result.is_some()` and mode ≠ `Pat`; refresh `self.today` on `window::Event::Focused` (rebuild grid, invalidate preview when the date changed); in `AccountStatusLoaded` clear `repos` and reload when login changed, and switch `Gh` → `Public` when not authenticated.
- [ ] **Step 7: Close while busy (W2 L-3).** Set `exit_on_close_request: false` in `main.rs`; subscribe to `window::close_requests()` (or the iced 0.14 equivalent); if `session.is_repo_busy()` push a Warning toast `Đang thực hiện thao tác với repository; vui lòng chờ xong rồi đóng ứng dụng.` and keep the window, else `window::close(id)`. Test `close_request_ignored_while_busy`.
- [ ] **Step 8: Run** workspace tests + clippy → PASS.
- [ ] **Step 9: Commit** one commit per step group (`fix(desktop): drop stale previews before execute`, …).

---

### Task D: Tooling — xtask, CI, installer, startup errors, dependency audit (W2 L-4..L-8)

Agent: sonnet, effort medium.

**Files:**
- Modify: `crates/xtask/src/main.rs`, `.github/workflows/ci.yml`, `crates/desktop/build.rs`, `packaging/installer.nsi`, `crates/desktop/src/main.rs` (error handling of `main` only — do not touch the `window::Settings` block, Track C edits it)
- Create: `rust-toolchain.toml`

- [ ] **Step 1: makensis PATH lookup (W2 L-6).** Test `find_makensis_skips_relative_and_empty_path_entries`; implement: ignore PATH entries that are empty or not `is_absolute()`.
- [ ] **Step 2: Explicit target dir (W2 L-5).** Test `release_exe_path_uses_workspace_target_dir`; implement: xtask always runs `cargo build --release -p git-canvas-desktop --target-dir <workspace_root>/target` (absolute) and reads the exe from that same path, ignoring `CARGO_TARGET_DIR`/`CARGO_BUILD_TARGET_DIR`.
- [ ] **Step 3: Version from Cargo (W2 L-7).** `build.rs` uses `env!("CARGO_PKG_VERSION")`/`std::env::var("CARGO_PKG_VERSION")`; xtask reads `version` from `crates/desktop/Cargo.toml` (or `cargo metadata`) instead of the hardcoded `1.0.0`. Test `desktop_version_is_read_from_manifest`.
- [ ] **Step 4: CI pinning (W2 L-7).** `actions/checkout` pinned to the full commit SHA of the current v4 release (look it up with `gh api repos/actions/checkout/git/ref/tags/v4.2.2` or the latest v4 tag; comment the tag next to the SHA) with `persist-credentials: false`; `rust-toolchain.toml` with `channel = "1.100.1"`, `components = ["clippy"]`, `profile = "minimal"`; CI uses that toolchain; `cargo install cargo-audit --locked --version <latest stable you verify>`.
- [ ] **Step 5: Installer refuses while the app runs (W2 L-8).** In `.onInit` and `un.onInit`: `System::Call 'kernel32::OpenMutexW(i 0x00100000, i 0, w "com.thuantran.github-contribution-filler.desktop") p .r0'`; if `$0` ≠ 0, close the handle, show `GitHub Contribution Filler đang chạy. Hãy đóng ứng dụng rồi thử lại.` and `Abort`. Verify the mutex name against `SINGLE_INSTANCE_ID` in `crates/desktop/src/main.rs` and how the `single-instance` 0.3 crate names its Windows mutex. Compile the script with makensis into `%TEMP%` to check syntax.
- [ ] **Step 6: Startup errors visible (W2 L-4).** In `main.rs`, wrap the fallible startup (`build_app_services`, `iced::application(..).run()`) so any `Err` shows `rfd::MessageDialog` (level Error, title `GitHub Contribution Filler`, description = the error) before returning the error.
- [ ] **Step 7: Dependency audit.** `cargo install cargo-audit --locked --version <same pinned version>` then `cargo audit`; put the full result (advisories or "0 vulnerabilities") in the report. Do not change dependencies to fix advisories; list them.
- [ ] **Step 8: Run** workspace tests + clippy → PASS.
- [ ] **Step 9: Commit** per step group (`fix(xtask): …`, `ci: pin actions and toolchain`, `fix(installer): …`, `fix(desktop): show startup errors`).

---

## Deferred (not in this plan)

- W3 L3 draft stroke undo (feature work, needs UX decision).
- `GIT_SSH_COMMAND` overriding the user's own SSH config (old Minor 4) — needs a design for detecting user SSH setup.
- Avatar redirect host re-check / image dimension cap (W1/W2 hardening notes).
