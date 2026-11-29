# Audit Fixes (High → Low) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix every finding (high, medium, low) from the 2026-11-29 whole-project audit, keeping the Express and Tauri backends behaviourally identical.

**Architecture:** Work is split into 8 parallel tracks that own disjoint files (one worker + one child worktree + one branch per track), then one contract-test task after merge. Each track fixes its findings test-first, runs its verification commands, and commits on its own branch; the coordinator merges branches into `fix/audit-findings`.

**Tech Stack:** Node 22+/Express 4/tsx test runner, React 19 + Vite 6, Tauri 2.12 / Rust (tokio), git + gh CLIs on Windows.

**Spec:** the audit reports in `docs/superpowers/audits/2026-11-29/` — `rust.md` (R-), `server.md` (S-), `frontend.md` (F-), `infra.md` (I-). A finding is named `<prefix>-<id>`, e.g. `S-H1` = server.md H1. Line numbers in reports are approximate; locate code by the quoted symbol.

## Global Constraints

- Only edit files your track owns (table below). Need a change elsewhere → report it in your final report, do not make it.
- Express and Rust must stay in parity: when a finding exists in both backends, each owning track implements the **same decision** written in "Shared decisions".
- User-facing error strings stay Vietnamese with diacritics; code comments, commit messages in English. Commit style: `fix(<area>): <summary> (<finding ids>)`.
- Never use `--force` git operations in product code. Never weaken an existing security check to make a test pass.
- Every behavioural fix gets a regression test unless the finding is docs/CSS/dead-code. Unverified findings: first try to reproduce with a test; if it cannot be reproduced, still apply the hardening and say "hardened, not reproduced" in the report.
- Do not delete `.agents/skills/` (I-M8 needs a user decision — out of scope).
- Baseline before any change: `npm test` 55/55 pass, `npm run typecheck` exit 0, `cargo test` (in `src-tauri/`) 22/22, `cargo clippy --all-targets -- -D warnings` clean. These must still pass at the end of every track.

## Shared decisions (both backends)

1. **Corrupt storage (S-M4, R-M1):** reading config/history: `ENOENT`/`NotFound` → empty/default. JSON parse error → copy the file to `<file>.corrupt-<unixSeconds>` then treat as empty. Any other IO error → the *write* path (append/pop/write config) returns an error and writes nothing; read-only display paths may still fall back. Public function signatures stay the same.
2. **Persist failure after commits created (S-M5, R-M2):** if fast-import succeeded but reading the new HEAD or appending history fails, roll the branch back with `git update-ref refs/heads/<branch> <beforeSha> <newSha>` (or `git update-ref -d refs/heads/<branch> <newSha>` when the branch was unborn), then return the error. Test: inject a history-write failure → branch HEAD equals before-state, no history record.
3. **Undo (S-M6, R-M3, S-L5, R-L5, F-M8):** refuse undo when the batch's `afterHeadSha` is reachable from the upstream tracking ref (`git merge-base --is-ancestor <after> @{u}` exit 0) with error `Đợt commit này đã được push lên remote; không thể hoàn tác.` Move the ref with compare-and-swap `git update-ref refs/heads/<b> <before> <after>` (unborn: `update-ref -d <ref> <after>`), not `reset` after a check. If HEAD already equals the record's `beforeHeadSha`, pop the record and return success (idempotent undo).
4. **Git hardening (S-H2, S-M10, R-M4, R-L2):** every git invocation uses an absolute git executable resolved once (Express: new `resolveGitBinary()` that searches `PATH` entries that are absolute, accepts only `git.exe` on Windows, never the cwd; Rust: `resolve_cli_binary` accepts only `.exe` on Windows and skips non-absolute PATH entries) and prepends `-c core.fsmonitor=false -c core.hooksPath=NUL` (`/dev/null` on non-Windows).
5. **Push guard (S-M1, S-M2, R-M5, R-L3):** validate *every* line of `git remote get-url --push --all origin` with the existing GitHub-URL validator; any status query (`ls-files`, `status`, `rev-list`) failing → push refused (fail-closed), never treated as 0.
6. **Execute guard (S-M3, parity in Rust):** execute (create commits) applies the same "repo has no tracked files" guard and message the push guard already uses.
7. **Push process (S-M9, R-M6):** push timeout 120 s; env `GIT_TERMINAL_PROMPT=0`, `GIT_SSH_COMMAND=ssh -o BatchMode=yes`; on timeout the error is `Push quá thời gian chờ (120 giây). Kiểm tra mạng hoặc đăng nhập Git Credential Manager rồi thử lại.`; kill the whole process tree (`taskkill /T /F /PID` on Windows).
8. **Template index (S-L1, S-L2, R-L1):** filter blank templates first, then fall back to the default template if none remain; message for the k-th commit of the whole plan (0-based, counting commits already planned on earlier days) is `templates[k % templates.length]`.
9. **Repo mutex (S-L4, R-L6):** `init`, `author` and remote set-url take the same repo mutex as execute/push/undo.
10. **fast-import (S-L3, parity in Rust if it applies):** run with `--done`, write `done\n` at the end of the stream, and on timeout await process exit after kill before rejecting.
11. **Rate-limit vs scope (S-L12, R-L11/L12):** only map to "missing email scope" when stderr matches `HTTP 40[34]` **and** mentions `scope`/`user:email`; otherwise surface the original (redacted) error. Force-refresh of account clears the repos cache.
12. **Username persistence (F-L9):** contributions request takes optional `persistUsername` (default `true`). Express: body field `persistUsername: boolean`. Tauri: command arg `persist_username: Option<bool>` (JS key `persistUsername`). Boot auto-fetch sends `false`. Failure to persist username never fails the fetch (R-H1 second half) — log and continue.

## File ownership (tracks)

| Track | Model / effort | Owns |
|---|---|---|
| A server-http | sonnet / high | `server/middleware/security.ts`, `server/index.ts`, `server/launcher.ts`, `tests/security.test.ts` |
| B1 server-git | sonnet / high | `server/services/gitService.ts`, `server/services/storageService.ts`, new `server/services/gitBinary.ts`, `tests/pushAndStatus.test.ts`, new `tests/commitLifecycle.test.ts`, new `tests/storage.test.ts` |
| B2 server-routes | sonnet / medium | `server/routes/*.ts`, `server/services/pathGuard.ts`, `server/services/ghCliService.ts`, `server/services/githubService.ts`, new `server/services/httpError.ts`, `tests/ghCliService.test.ts`, new `tests/routes.test.ts` |
| C1 tauri-shell | sonnet / high | `src-tauri/src/lib.rs`, `path_guard.rs`, `commands.rs`, `models.rs`, `main.rs`, `build.rs`, `src-tauri/capabilities/*`, `src-tauri/tauri.conf.json` |
| C2 tauri-git | sonnet / high | `src-tauri/src/git.rs`, `storage.rs`, `gh_cli.rs`, `github.rs`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` |
| D1 ui-state | sonnet / high | `src/App.tsx`, `src/main.tsx`, `src/utils/api.ts`, `src/types/*`, `src/components/{CommitPreviewPanel,SettingsDrawer,RepoStatusPanel,AccountBar,WorkflowStepper,StepGuidePanel,PaintToolbar}.tsx`, new `src/utils/draft.ts`, `tests/apiTransport.test.ts`, new `tests/uiDraft.test.ts` |
| D2 ui-a11y | haiku / high | `src/components/{ContributionGraph,HoldConfirmButton,ToastContainer,Icons,AutoFillModal}.tsx`, `src/utils/{autofill,calendar,topLayer,avatar}.ts`, `src/styles/*`, `public/manifest.webmanifest`, new `tests/autofill.test.ts` |
| E infra | sonnet / high | `scripts/*`, `start-app.bat`, `.gitignore`, new `.gitattributes`, `package.json`, `package-lock.json`, `tsconfig*.json`, new `README.md`, new `.github/workflows/ci.yml`, `docs/superpowers/plans/2026-11-2[78]-*.md`, `docs/superpowers/plans/2026-11-29-tauri-rust-windows-app.md`, `docs/superpowers/specs/*`, `tests/tauriAndIcons.test.ts`, `src-tauri/gen/schemas/*` (untrack only) |
| F contracts (after merge) | sonnet / medium | `tests/contractVectors.test.ts`, `tests/fixtures/contract-vectors.json`, `tests/apiTransport.test.ts`, contract-test module in Rust if the fixture loader lives there (coordinate: only the `#[cfg(test)]` vector loader) |

Each track's worker works in its own child worktree on branch `fix/audit-<track>` from `fix/audit-findings`, runs `npm ci` first (Rust tracks: also `cargo build` in `src-tauri/`).

## Review Focus

- Repo path containing spaces / Unicode (e.g. `D:\Dữ liệu\repo test`) — every spawn with absolute git path must still work. Owner B1, C2: add a test that runs status/execute in a temp dir with a space and a Vietnamese character in its name.
- Unborn branch (fresh `git init`, no commits) for execute → undo → execute again. Owner B1, C2: lifecycle test starts from an unborn repo.
- Two template messages with a 3-day plan — messages must alternate across the whole plan. Owner F: contract vector with exact expected message sequence, consumed by TS and Rust.
- User changes year/username while a fetch is in flight, then paints. Owner D1: test that stale `syncResult` never locks/unlocks cells of the newly selected year.
- Server restarted under `tsx watch` while UI open (new session token). Owner D1: `apiJson` retries once after a 403 session error with a refetched token.

---

### Task A: Express HTTP layer (sonnet/high)

**Findings:** S-H1, S-M7, S-M8, S-M15, S-L15, S-L16, S-L17, F-M6 server half (none), S-M11 (document only → report text for E's README, no code).

**Interfaces — Produces:** API error body stays `{ error: string }` for every status, including 400 malformed JSON and 413.

- [ ] Step 1: Tests in `tests/security.test.ts`: `rejects uppercase /API path without session` (`POST /API/repo/push`, `POST /Api/commits/execute` without `X-App-Session` → 403); `rejects wrong same-length token` (403); `malformed JSON returns JSON 400` (`Content-Type: application/json`, body `{`, expect 400 and `res.body.error` string, no `<html`); `execute accepts 3 MB body` (route `/api/commits/execute` not 413 for 2.5 MB payload — any non-413 status passes); `oversized body returns JSON 413` (other route, 2 MB).
- [ ] Step 2: Run `npx tsx --test tests/security.test.ts` → new tests FAIL.
- [ ] Step 3: `security.ts`: compute `const p = req.path.toLowerCase()` for `isApiRequest`/`isPublicApiGet`. `index.ts`: `express.json({ limit: '4mb' })` mounted for `/api/commits/execute` before the global `1mb` parser; final error handler `(err, req, res, next)` → `res.status(err.status ?? err.statusCode ?? 500).json({ error: <redacted message> })`, never a stack; `/api/health` reports the actual bound port; dev `listen` handles `EADDRINUSE` with a one-line message and `process.exit(1)`; drop unused `allowEphemeralPortSync`.
- [ ] Step 4: `launcher.ts`: fall back to an ephemeral port on `EACCES` as well as `EADDRINUSE`; second Ctrl+C → `process.exit(130)`; shutdown calls `server.closeAllConnections()` after 2 s.
- [ ] Step 5: `npm test` and `npm run typecheck` pass. Commit `fix(server): case-insensitive api guard, json errors, body limit (S-H1,S-M7,S-M8,S-M15,S-L15-17)`.

### Task B1: Express git + storage (sonnet/high)

**Findings:** S-H2, S-H3, S-M1, S-M2, S-M3, S-M4, S-M5, S-M6, S-M9, S-M10, S-L1, S-L2, S-L3, S-L4, S-L5, S-L6, S-L7, S-L20 (pushAndStatus temp dirs → `os.tmpdir()` + `GIT_CONFIG_GLOBAL` pointing to an empty temp file). Implements Shared decisions 1–10.

**Interfaces — Produces:** `server/services/gitBinary.ts`: `export function resolveGitBinary(): string` (cached; throws `Error('Không tìm thấy git.exe trong PATH.')`). `gitService` exported function names/signatures unchanged.

- [ ] Step 1: `tests/commitLifecycle.test.ts` (temp repo outside project root, name contains a space and `ữ`): `execute then undo on unborn repo restores unborn branch`; `execute then undo with parent restores before SHA`; `undo refused when HEAD moved`; `undo refused after push` (bare temp remote as upstream, message from Shared decision 3); `undo is idempotent when HEAD already at before`; `execute refused when repo has tracked files`; `history write failure rolls back ref` (make history path a directory or stub the writer); `two templates alternate across days`; `blank templates fall back to default`.
- [ ] Step 2: `tests/storage.test.ts`: `corrupt history is backed up and treated empty` (expect `.corrupt-*` file exists); `non-ENOENT read error blocks write`. `tests/pushAndStatus.test.ts`: `push refused when pushurl is not github`; `push refused when ls-files fails` (stub runner or corrupt index).
- [ ] Step 3: Run `npx tsx --test tests/commitLifecycle.test.ts tests/storage.test.ts tests/pushAndStatus.test.ts` → FAIL.
- [ ] Step 4: Implement Shared decisions 1–10 in `gitService.ts` / `storageService.ts` / `gitBinary.ts`; validate `unixSeconds` matches `date` under the configured offset (S-L7); on `set-url` delete stale `refs/remotes/origin/*` tracking for the branch (S-L6).
- [ ] Step 5: `npm test`, `npm run typecheck` pass. Commit `fix(server): harden git execution, push/undo guards, storage recovery (S-H2,S-H3,S-M1-6,S-M9,S-M10,S-L1-7,S-L20)`.

### Task B2: Express routes, path guard, gh/github services (sonnet/medium)

**Findings:** S-L8, S-L9, S-L10, S-L11, S-L12, S-L13, S-L14, S-L18, S-L19 (only if possible without editing `server/index.ts`; else report), S-L21 (route + githubService parser tests), Shared decisions 11, 12 (Express side).

**Interfaces — Produces:** `server/services/httpError.ts`: `export class HttpError extends Error { constructor(public status: number, message: string) }`; routes map `HttpError.status`, otherwise 500 for unexpected errors, 400 only for validation.

- [ ] Step 1: `tests/routes.test.ts`: `config rejects non-numeric startHour with 400`; `repoPath non-string returns 400 json`; `init failure does not persist config`; `username containing 404 is not mapped to 404`; `contributions with persistUsername false does not change stored githubUsername`. `tests/ghCliService.test.ts`: `403 rate limit is not reported as missing scope`; replace the meaningless token assertion (S-L18) with one that forces an error containing the token and asserts it is redacted; gate the real-`gh` test behind `process.env.RUN_GH_E2E === '1'` (S-L19 fallback). Add parser tests for `githubService` public HTML and GraphQL responses using inline fixtures. `pathGuard`: `rejects /\\host\\share mixed-slash UNC`, `rejects tool .git/scripts/public/build/release`.
- [ ] Step 2: Run them → FAIL. Step 3: implement (UNC check `/^[\\/]{2}/` before any `realpathSync`; block everything under app root except `contribution-repo`). Step 4: `npm test`, `npm run typecheck` pass. Commit `fix(server): route validation, status codes, path guard, gh error mapping (S-L8-14,S-L18,S-L19,S-L21)`.

### Task C1: Tauri shell, path guard, commands (sonnet/high)

**Findings:** R-H1, R-M7, F-M12, R-L7, R-L8 (path_guard part), R-L9, R-L10, R-L14 (Rust side: accept and clamp like Express — `limit` negative → clamp to existing min, fractional numbers accepted via `f64` then `trunc`), I-L2 (`tauri.conf.json` `"version": "../package.json"`), R-L2 (path_guard `.exe`-only + absolute PATH entries), Shared decision 12 (Tauri side: `persist_username: Option<bool>`; persist failure logs, never fails fetch).

**Interfaces — Consumes:** `storage` API unchanged (C2 keeps signatures). **Produces:** `github_contributions(username, year, auth_mode, token, persist_username: Option<bool>)`.

- [ ] Step 1: Rust tests: `exe_dir_descendant_is_allowed_but_exe_dir_itself_is_blocked`; `relative_repo_path_rejected`; `resolve_cli_binary_ignores_extensionless_and_relative_entries`; `contributions_succeed_when_username_persist_fails`; `persist_username_false_keeps_config`.
- [ ] Step 2: `cargo test` → FAIL. Step 3: implement. R-M7: in `lib.rs` show the main window from Rust after `on_page_load` Finished **or** a 3 s timeout, whichever first (keep the JS `show_main_window` path). R-L9: capability `permissions` reduced to what the UI really uses (app commands via `AppManifest::commands` in `build.rs`); verify with `npm run tauri:dev` smoke if possible, else report "not smoke-tested". R-L10: opener plugin `open_js_links_on_click(false)`. R-L8: wrap `canonicalize` calls in async paths with `tokio::task::spawn_blocking`.
- [ ] Step 4: `cargo test`, `cargo clippy --all-targets -- -D warnings` pass. Commit `fix(tauri): path guard scope, window fallback, capabilities, persistUsername (R-H1,R-M7,R-L2,R-L7-10,R-L14,I-L2)`.

### Task C2: Tauri git, storage, gh (sonnet/high)

**Findings:** R-M1, R-M2, R-M3, R-M4, R-M5, R-M6, R-L1, R-L3, R-L4 (document limit in code comment + error text only; no full-history scan), R-L5, R-L6, R-L8 (storage part), R-L11, R-L12, R-L13 (`reqwest` feature `system-proxy`), I-M6 (`tauri = "~2.12"`, same for plugins), I-L12 (`reqwest` → 0.13 only if it builds cleanly; else report). Implements Shared decisions 1–3, 5–11 and Rust side of 4 for git args (`-c` flags); parity test for S-M3 execute guard.

**Interfaces — Produces:** `storage` public signatures unchanged; new private `read_history_strict()` / `read_config_strict()` returning `Result<_, String>` used by write paths.

- [ ] Step 1: Rust tests mirroring Task B1 Step 1 names (snake_case), plus `corrupt_history_backed_up`, `pushurl_non_github_refused`, `ls_files_failure_refuses_push`, `rate_limit_403_not_scope_error`, `force_refresh_clears_repo_cache`.
- [ ] Step 2: `cargo test` → FAIL. Step 3: implement; wrap sync fs in `spawn_blocking`/`tokio::fs`. Step 4: `cargo test`, `cargo clippy --all-targets -- -D warnings` pass. Commit `fix(tauri): git hardening, undo/push guards, storage recovery (R-M1-6,R-L1,R-L3-6,R-L8,R-L11-13,I-M6)`.

### Task D1: UI state and transport (sonnet/high)

**Findings:** F-H1, F-H2, F-M1–F-M9, F-L3, F-L4, F-L5, F-L6, F-L7, F-L8, F-L9 (UI side), F-L12 Electron part + I-L6 (remove `window.desktopApi`, `isElectron`, related types and `tests/apiTransport.test.ts:318-332` case), R-L14 UI side (`Math.trunc` numbers in `api.ts`), Shared decision 12 (send `persistUsername: false` on boot auto-fetch; map key in Tauri transport).

**Interfaces — Consumes:** request body field `persistUsername` / Tauri arg `persistUsername`.

Pure logic needed for tests goes into new `src/utils/draft.ts` (owned by D1): `export function plannedEntriesFrom(draft: Record<string, number>, lockedDates: Set<string>): Array<{ date: string; count: number }>` and `export function syncMatches(sync: { username: string; year: string } | null, username: string, year: string): boolean`.

- [ ] Step 1: Tests in new `tests/uiDraft.test.ts` (D1 owns it): `locked dates are excluded from planned entries`; `syncResult for other year does not match`; `syncResult for other username does not match`. In `tests/apiTransport.test.ts`: `retries once after 403 session error with refreshed token`; `persistUsername forwarded to tauri and express`; `fractional hour is truncated`.
- [ ] Step 2: Run → FAIL. Step 3: implement: lock uses only matching `syncResult`; preview/Auto-fill show a warning toast and are blocked when "Chỉ tô ô trống" is on and no matching data was fetched; paint disabled while `busy` and stale preview responses dropped by a draft version counter; preview cleared on hour/template/repo change; `lastCreatedBatch` cleared on repo change; `confirmLargeBatch` reset whenever `preview` changes; config/account load errors → error toast + retry button, config save disabled until loaded; boot auto-fetch skipped once the user interacted; `loadRepos(true)` after gh refresh with a request seq guard; Undo hold-button disabled with tooltip when the batch is pushed (`hasUpstream && aheadCount < commitCount`); Settings form syncs only non-dirty fields; author save disabled when path differs from bound repo; Push disabled when `behindCount > 0`; status refresh on window focus; `apiJson` uses `AbortSignal.timeout(30000)` (120000 for push), throws on empty 2xx body, plus a top-level ErrorBoundary in `main.tsx`; command hint split into two lines; hour inputs validated with inline error.
- [ ] Step 4: `npm test`, `npm run typecheck`, `npm run build:client` pass. Commit `fix(ui): lock correctness, stale state, transport retries (F-H1,F-H2,F-M1-9,F-L3-9,F-L12,I-L6)`.

### Task D2: UI accessibility and polish (haiku/high)

**Findings:** F-M10, F-M11, F-L1, F-L2 (autofill/AutoFillModal part), F-L10, F-L11, F-L12 (unused `ExternalLinkIcon`, `TrashIcon`, CSS `.graph-workspace`, `.planned-badge`, `.toast-item` — grep first; delete only if unreferenced).

- [ ] Step 1: Test in new `tests/autofill.test.ts`: `autofill clamps to grid range` (dates before `rangeStart`/after `rangeEnd` produce no entries) and `autofill reports zero changes` (returns `changed: 0`). Run → FAIL, implement in `src/utils/autofill.ts` (`AutoFillModal` date inputs get `min`/`max` = grid range; caller-facing toast text is D1's — return the count only).
- [ ] Step 2: `ContributionGraph`: roving tabindex (only one cell `tabIndex=0`), Arrow keys move by day/week, Enter/Space paints, locked cells `aria-disabled="true"`, fix `role` semantics (`grid` → rows are weekdays); `touch-action: none` on the grid and release pointer capture on `pointerup`. `HoldConfirmButton`: `onClick` with `event.detail === 0` opens a native `confirm()`-style second step (use existing dialog component if present). `ToastContainer`: error toasts `role="alert"` and no auto-dismiss. CSS: side column `max-height: calc(100vh - <top offset>)` + `overflow:auto`. Manifest: add `id`, `scope`, `lang: "vi"`, `description`, a `maskable` icon entry reusing `icon-512.png`.
- [ ] Step 3: `npm test`, `npm run typecheck`, `npm run build:client` pass. Commit `fix(ui): keyboard grid, accessible confirm, toasts, manifest (F-M10,F-M11,F-L1,F-L2,F-L10-12)`.

### Task E: Infra, packaging, docs (sonnet/high)

**Findings:** I-H1, I-M1, I-M2, I-M3, I-M4, I-M5, I-M7, I-L1, I-L3 (README note), I-L4, I-L5, I-L7, I-L8, I-L9 (README), I-L10, I-L11, I-L12 `.gitattributes` part, S-M11 (README threat-model section).

- [ ] Step 1: Tests in `tests/tauriAndIcons.test.ts`: `picks installer matching tauri.conf version` (two fake `*-setup.exe`, 1.0.0 and 1.0.1, version 1.0.1 → picks 1.0.1); `fails when no installer matches version`; `release dir kept when build fails` (export the function that swaps release dirs and test it with a fake builder). Run → FAIL.
- [ ] Step 2: `package-tauri-win.mjs`: read version from `package.json` (single source; C1 points `tauri.conf.json` at it), require exact `<productName>_<version>_x64-setup.exe`; build into `release.tmp/`, then swap into `release/` only on success, catching `EPERM` with a clear message; PATH: only add `%CARGO_HOME%\bin` / `%USERPROFILE%\.cargo\bin` when `cargo` is not found, no hardcoded `E:\Rust`; message `0 leaks` → `artifact names/sizes verified`; print SHA-256 of each artifact; compare `fs.realpathSync` of both sides for the main-module check; remove duplicate `icons:build` from `tauri:build` script (keep in `beforeBuildCommand`).
- [ ] Step 3: `start-app.bat`: look in `%LOCALAPPDATA%\GitHub Contribution Filler\`; check `node_modules` exists else print `Chạy npm ci trước.`; version-agnostic exe lookup via wildcard. `.gitignore`: add `src-tauri/gen/schemas/`, `_temp-*/`, `_sa01-*/`, `release.tmp/`, then `git rm --cached -r src-tauri/gen/schemas`. `.gitattributes`: `*.bat text eol=crlf`. `package.json`: `"engines": {"node": ">=22"}`; `tsconfig.tests.json` (extends server config, includes `tests/**/*.ts`, `scripts/**/*.mjs` with `allowJs`+`checkJs: false`) and `typecheck` script runs it.
- [ ] Step 4: `README.md` (Vietnamese): prerequisites (Node ≥22, git, gh, Rust + MSVC, WebView2), dev/test/dist commands, data location `%APPDATA%\com.thuantran.github-contribution-filler`, portable limitations (I-L9), `start-app.bat` behaviour (I-L3), threat model: session token protects against browsers, not other local processes (S-M11). `.github/workflows/ci.yml` on `windows-latest`: `npm ci`, `npm run typecheck`, `npm test`, `npm audit --omit=dev`, `cargo test` + `cargo clippy --all-targets -- -D warnings` + `cargo install cargo-audit --locked && cargo audit` in `src-tauri`. Docs: fix identifier (I-M7), add `Status: implemented` / `Status: superseded by <plan>` line at top of each older plan, fix 2.13.0 → 2.12.x, replace `file:///` links with relative links (I-L7).
- [ ] Step 5: `npm test`, `npm run typecheck` pass; `node scripts/package-tauri-win.mjs --help` or a dry import does not throw. Commit `fix(infra): versioned packaging, safe release swap, README, CI (I-H1,I-M1-5,I-M7,I-L1-12)`.

### Task F: Contract vectors (after A–E merged; sonnet/medium)

**Findings:** S-M12, S-M13, S-M14.

- [ ] Step 1: Fixture: add `referenceUnixNow` use on the TS side (inject `now`), an `expectedError` substring per invalid vector, at least one valid vector per group, and new groups: `buildCommitPlan` (two-template alternation over 3 days — Review Focus), config sanitize (hour clamps), branch/SHA validation. Express-route ↔ Tauri-command mapping table in the fixture, asserted by `tests/apiTransport.test.ts` against the `#[tauri::command]` names parsed from `src-tauri/src/commands.rs` and the routes registered in `server/routes/*.ts`.
- [ ] Step 2: TS and Rust contract tests both consume the new groups; `npm test` and `cargo test` pass. Commit `test(contract): lock plan building, sanitize and routing across backends (S-M12-14)`.

### Final: whole-branch review

Opus (effort high), fresh context, reviews `git diff main...fix/audit-findings` against this plan and the four audit reports; fixes go back to the owning track's worker.
