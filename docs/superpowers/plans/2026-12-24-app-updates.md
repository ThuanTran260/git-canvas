# In-App Updates Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The installed app finds a new GitHub release, and one click downloads, verifies and installs it and opens the app again.

**Architecture:** `git_canvas_core::update` reads the release, downloads the Setup exe and verifies its minisign signature, without any UI. The desktop crate holds a small state machine (`update.rs`), the machine-facing part (`update_host.rs`) and the card. The existing NSIS installer gets an `/UPDATE` mode that waits for the app, swaps the exe and starts it. A tag-driven workflow builds without secrets and signs after the owner's approval.

**Tech Stack:** Rust 1.100.1, iced 0.14, reqwest 0.13, minisign-verify 0.3.2, windows-registry 0.6.1, NSIS 3.13, minisign 2.0.1, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-24-app-updates-design.md`

## Global Constraints

- Work in `E:\orca\workspaces\Tool\app-updates`, branch `feat/app-updates`. Never push, tag, publish or change repository settings; the coordinator does that with the owner's word.
- `#![forbid(unsafe_code)]` stays. New dependencies: only `minisign-verify = "=0.3.2"` (core) and `windows-registry = "=0.6.1"` (desktop, `cfg(windows)`).
- Every text a person reads goes through `t!` / `tf!` with Vietnamese and English. Code, comments and commits are in English.
- Only the installed release build sends requests. Portable and debug builds send none.
- No file runs unless its signature and its trusted comment `git-canvas setup X.Y.Z` match the version offered.
- The app never closes while `session.is_repo_busy()` is true.
- Limits: Setup at most `64 * 1024 * 1024` bytes, signature file at most 4096 bytes, stalled transfer 30 s, release request 15 s, installer waits 30 s for the app.
- Asset names: `GitHub-Contribution-Filler-Setup-X.Y.Z.exe`, the same plus `.minisig`, `GitHub-Contribution-Filler-Portable-X.Y.Z.exe`. Tags: `vX.Y.Z`.
- Tests never touch the real `%APPDATA%\com.thuantran.github-contribution-filler`, the real registry keys or the network.
- Look up library APIs through Context7 (or the crate source in the cargo registry) before using them.
- **Machine:** total CPU at most 85%. One cargo command at a time in the worktree. No loop, retry or mock without an upper bound. No heredocs or commands that wait for input. No search over a whole drive, `target` or `node_modules`.
- **Test runs:** build once, then run independent parts at the same time, each with few threads. The parts together must cover every test:
  1. `cargo test --workspace --locked --no-run`
  2. at once: `cargo test --workspace --exclude git-canvas-desktop --locked -- --test-threads=2`, `cargo test -p git-canvas-desktop --locked explore:: -- --test-threads=4`, `cargo test -p git-canvas-desktop --locked -- --skip explore:: --test-threads=4`
  3. `cargo clippy --workspace --all-targets --locked -- -D warnings`

## Review Focus

1. The person opens the app by hand while the installer waits for it: the installer gives up quietly, the running copy says the update did not finish, nothing is half replaced. (Tasks 2, 3)
2. A release is published without its Setup or signature file: no offer, no error. (Task 1)
3. A hotel login page answers with HTML and status 200: a silent failed check, or "signature" for a download; never a file on disk. (Task 1)
4. The storage folder cannot be written when "Update" is pressed: the app stays open with the painted days and says why. (Task 3)
5. The language is switched, or the autofill window opened, while the card is up: the card follows the language and does not cover the window. (Task 4)

## Order and Workers (Orca)

- Wave 1, in parallel: Task 1 and Task 2 (no shared files; Task 2 runs no cargo).
- Wave 2, in parallel, once Task 1 is reviewed: Task 3 and Task 5 (no shared files).
- Wave 3: Task 4. Wave 4: Task 6, coordinator.
- Implementers and task reviewers: `--model sonnet`. Re-review of a small fix: `--model haiku`. Final review of the whole branch: a fresh worker, `--model claude-opus-5-5 --effort high`.
- All workers use the existing worktree (`--worktree path:E:\orca\workspaces\Tool\app-updates`) and commit only their own files by path. A failed review goes back to the same worker until it is clean.
- The coordinator limits each worker to threads `0x3FF`, runs `stall_watch.py --minutes 10`, and keeps the ledger in `.superpowers/sdd/2026-12-24-app-updates/progress.md`.

---

### Task 1: Core update module

**Files:**
- Create: `crates/core/src/update/mod.rs` (types, texts, verification), `crates/core/src/update/client.rs` (requests), `crates/core/src/update/note.rs` (hand-over file), `crates/core/src/update/testdata/*`, `packaging/update-keys.txt`
- Modify: `crates/core/src/lib.rs`, `crates/core/Cargo.toml`, `Cargo.lock`, `crates/core/src/storage.rs` (`write_file_atomic` becomes `pub(crate)`), `crates/core/src/calendar.rs` (`parse_date` becomes `pub(crate)`), `crates/core/src/services.rs` (`is_same_dir` becomes `pub`)

**Interfaces — produces:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version { pub major: u32, pub minor: u32, pub patch: u32 }
impl Version { pub fn parse(text: &str) -> Option<Self>; pub fn from_tag(tag: &str) -> Option<Self>; } // Display: "1.2.3"

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notes { pub vi: Vec<String>, pub en: Vec<String> }
impl Notes { pub fn parse(body: &str) -> Self; pub fn lines(&self) -> &[String]; } // of lang::current()

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer { pub version: Version, pub notes: Notes, pub size: u64 }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError { Network, Stalled, TooLarge, BadSignature, Write(String), Start(String), NotInstalled }
impl UpdateError { pub fn text(&self) -> String; }

#[derive(Debug, Clone)]
pub struct UpdateClient { /* private */ }
impl UpdateClient {
    pub fn github() -> Result<Option<Self>, String>; // None while packaging/update-keys.txt has no key
    pub fn new(feed_url: String, files_url: String, keys: Vec<String>, stall: Duration, https_only: bool) -> Result<Self, String>;
    pub async fn find(&self, running: Version) -> Result<Option<Offer>, UpdateError>;
    pub async fn download(&self, offer: &Offer, on_percent: impl FnMut(u8) + Send) -> Result<VerifiedSetup, UpdateError>;
}
#[derive(Clone)] // Debug prints version and length only
pub struct VerifiedSetup { /* private fields: only `download` makes one */ }
impl VerifiedSetup { pub fn version(&self) -> Version; pub fn write_to(&self, file: &Path) -> std::io::Result<()>; }

pub const RELEASES_PAGE: &str = "https://github.com/ThuanTran260/git-canvas/releases/latest";
pub fn setup_file_name(version: Version) -> String;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateNote { pub installing: Option<Version>, pub draft: Option<SavedDraft>, pub shown: Option<(Version, NaiveDate)> }
#[derive(Debug, Clone, PartialEq)]
pub struct SavedDraft { pub year: YearOption, pub counts: BTreeMap<String, u32> }
pub fn load_note(storage_dir: &Path) -> UpdateNote;                         // never fails: unreadable = default
pub fn save_note(storage_dir: &Path, note: &UpdateNote) -> Result<(), String>; // `.tool-update.json`, atomic
```

**Decisions:**
- Feed: `https://api.github.com/repos/ThuanTran260/git-canvas/releases/latest`. Files: `{files_url}/v{version}/{name}` with `https://github.com/ThuanTran260/git-canvas/releases/download`. The `browser_download_url` of the answer is not used.
- `Notes::parse`: the lines under `## Tiếng Việt` and `## English`; the first five that are not empty, without a leading `- ` or `* `, control characters removed, cut to 120 characters with `…`. A missing part is replaced by the other.
- `packaging/update-keys.txt` is read with `include_str!`: one base64 key per line, `#` starts a comment. It starts with only a comment, so no build asks for updates until the owner's key is in.
- `on_percent` is called only when the whole number changes. `minisign_verify::PublicKey::verify(bytes, &signature, false)`; any listed key may match.
- Test files are made once with the official minisign 2.0.1 for Windows (zip SHA-256 `c96dba875b7b8ad9c0e5f1341182ee1854f03f8b0315dfd7faa39a9770297bf9`) and a throwaway Ed25519 key (`-G -E -W`): `test.pub`, `other.pub`, `setup.bin` (a few bytes), `setup.bin.minisig` with trusted comment `git-canvas setup 9.9.9`. The secret keys are deleted, not committed.

- [ ] **Step 1: Write the failing tests.** `mod.rs`:

```rust
assert!(Version::parse("1.10.0") > Version::parse("1.9.9"));
for bad in ["", "1.2", "1.2.3.4", "1.2.x", "01.2.3", "+1.2.3", "1.2.3-beta", "99999999999.0.0"] { assert_eq!(Version::parse(bad), None, "{bad}"); }
assert_eq!(Version::from_tag("v1.2.3"), Version::parse("1.2.3"));
assert_eq!(Version::from_tag("1.2.3"), None);
```

  `the_signature_is_bound_to_the_version`: `setup.bin` with its signature is accepted for 9.9.9 and is `BadSignature` for 9.9.8, for one changed byte, for the trusted comment edited to `git-canvas setup 9.9.8`, for `other.pub`, for an empty key list and for the text `<html>`. `notes_follow_the_language`, `notes_are_plain_short_lines` (six lines in, five out; a 300 character line ends in `…`; `\u{1b}` is gone), `a_missing_language_part_uses_the_other`.
- [ ] **Step 2: Write the failing client tests** in `client.rs`, against a `std::net::TcpListener` server on `127.0.0.1:0` that serves a fixed number of requests and then ends, with `stall` 300 ms:
  - `finds_only_a_higher_version`: tag `v9.9.9` against 9.9.8 is an offer, against 9.9.9 and 10.0.0 is `None`.
  - `a_release_without_its_files_is_no_offer`: Setup missing, signature missing, Setup with state `open`, and status 404 each give `Ok(None)`.
  - `a_login_page_is_no_release`: status 200 with HTML gives `Err(Network)`.
  - `a_good_download_is_verified`: percent values rise strictly and end at 100; `write_to` writes the same bytes.
  - `a_bad_download_is_refused`: HTML of the expected length gives `BadSignature`; a body shorter than `size` gives `Network`; an offer above 64 MB, and a body longer than `size`, give `TooLarge`; a server that stops sending gives `Stalled` in under 3 s.
  - `plain_http_is_refused_when_https_only`.
- [ ] **Step 3: Write the failing note tests** in `note.rs`: a full note comes back equal, with both kinds of `YearOption`; a missing file, `{`, `[]` and a wrong `year` give the default without a panic; counts of 0 and 51 and the day `2026-02-30` are dropped while the valid days stay.
- [ ] **Step 4: Run** `cargo test -p git-canvas-core --locked update:: -- --test-threads=4`. Expected: does not compile, the module is missing. (Add the dependency first with `cargo add -p git-canvas-core minisign-verify@=0.3.2`.)
- [ ] **Step 5: Implement the module.** The client has `connect_timeout` 15 s and `read_timeout(stall)` and no total time limit; `find` sets 15 s on its own request. Read bodies with `Response::chunk()` and stop at the limit. Texts:

| Error | Vietnamese | English |
|---|---|---|
| `Network` | Không tải được bản mới. Hãy kiểm tra kết nối mạng. | Could not download the new version. Check your connection. |
| `Stalled` | Quá trình tải bị ngắt giữa chừng. | The download stopped halfway. |
| `TooLarge` | File tải về không đúng kích thước. | The downloaded file has the wrong size. |
| `BadSignature` | Chữ ký của bộ cài không hợp lệ, nên app không chạy file này. | The installer's signature is not valid, so it was not run. |
| `Write(e)` | Không lưu được bộ cài: {e} | Could not save the installer: {e} |
| `Start(e)` | Windows không cho chạy bộ cài: {e} | Windows did not run the installer: {e} |
| `NotInstalled` | Bộ cài chưa thay được bản cũ. | The installer could not replace the old version. |

- [ ] **Step 6: Run** the tests of Step 4, then `cargo clippy -p git-canvas-core --all-targets --locked -- -D warnings`. Expected: all pass, no warning.
- [ ] **Step 7: Commit** `feat(core): find, download and verify a new release`.

---

### Task 2: Installer update mode

**Files:**
- Modify: `packaging/installer.nsi` (keep its UTF-8 BOM)
- Create: `packaging/test-installer.ps1`

**Interfaces — produces:** `Setup.exe /S /UPDATE`. Exit code 0 installed, 3 the app never closed, 4 the exe could not be replaced. `makensis` defines that can be overridden: `APP_MUTEX`, `REG_KEY` (default `Software\GitHubContributionFiller`), `UNINSTALL_KEY` (default `Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller`), `WAIT_STEPS` (default 60, of 500 ms), `SWAP_STEPS` (default 20, of 500 ms).

**Decisions:**
- `/UPDATE` is read in `.onInit` with `${GetParameters}` and `${GetOptions}`; it also forces `SetSilent silent`. It waits for the mutex. Still held after `WAIT_STEPS`: exit code 3, and nothing is started, because the app is running.
- Swap, in update mode only: write `${PRODUCT_NAME}.new.exe` (`SetOverwrite try`), delete a left-over `.old.exe`, rename the exe to `.old.exe`, rename `.new.exe` to the exe, each with retries. On failure rename `.old.exe` back, delete `.new.exe`, leave the registry alone, exit code 4. Then start the exe in either case and delete `.old.exe` if possible. `.onInstFailed` also starts the exe in update mode.
- Without `/UPDATE` nothing changes. The uninstaller also deletes `.new.exe` and `.old.exe`.

- [ ] **Step 1: Write `test-installer.ps1`** for Windows PowerShell 5.1, parameter `-MakeNsis <path>`. It builds two stub programs with `Add-Type -OutputAssembly` (each writes its version to `started.txt` beside itself and ends), and Setup 1 and Setup 2 from them with the product name `GitCanvas Installer Test`, its own mutex and registry keys, `WAIT_STEPS` 6 and `SWAP_STEPS` 4. Every wait has a limit, and a `finally` block removes only what the script created. Cases, each printing `ok` or `FAIL` and what it saw:
  1. A plain `/S` install puts version 1 in a custom folder and starts nothing.
  2. `/S /UPDATE` puts version 2 in the same folder, sets `DisplayVersion` to 2, starts it, leaves no `.old.exe` or `.new.exe`, exit code 0.
  3. The mutex is held for 1.5 s and released: the update succeeds.
  4. The mutex is held all the time: exit code 3, version 1 untouched, nothing started.
  5. The exe is open without sharing: exit code 4, version 1 untouched and started, `DisplayVersion` still 1.
  6. Uninstall with left-over `.old.exe` and `.new.exe`: the folder and both registry keys are gone.
- [ ] **Step 2: Run** `powershell -NoProfile -ExecutionPolicy Bypass -File packaging/test-installer.ps1 -MakeNsis "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe"`. Expected: case 1 is ok and case 2 fails; the script ends with exit code 1 in about a minute.
- [ ] **Step 3: Implement the update mode.**
- [ ] **Step 4: Run** the script again. Expected: six `ok`, exit code 0, and `HKCU\Software\GitHubContributionFiller` is as before.
- [ ] **Step 5: Commit** `feat(installer): replace a running version in place and start it again`.

---

### Task 3: Update state in the app

**Files:**
- Create: `crates/desktop/src/update.rs` (state machine and its tests), `crates/desktop/src/update_host.rs` (registry, storage, starting the installer, rehearsal)
- Modify: `crates/desktop/src/app.rs`, `crates/desktop/src/main.rs`, `crates/desktop/Cargo.toml`, `Cargo.lock`

**Interfaces:**
- Consumes: everything Task 1 produces; exit behaviour of Task 2.
- Produces:

```rust
// update.rs
#[derive(Debug, Clone, PartialEq)]
pub enum Phase { Quiet, Found, Downloading { percent: u8 }, Ready, Failed(UpdateError) }
#[derive(Debug, Clone)]
pub enum Message { Checked(Result<Option<Offer>, UpdateError>), Open, Later, Start, Percent(u8), Downloaded(Result<VerifiedSetup, UpdateError>), Cancel, Install, OpenPage }
pub struct Updates { /* private */ }
impl Updates {
    pub fn off() -> Self;                                   // never sends a request
    pub fn new(host: Host, running: Version, note: &UpdateNote) -> Self;
    pub fn phase(&self) -> &Phase;
    pub fn running(&self) -> Version;
    pub fn offered(&self) -> Option<&Offer>;
    pub fn card_open(&self) -> bool;
}
// update_host.rs
#[derive(Clone)]
pub struct Host { pub client: UpdateClient, pub start: Arc<dyn Fn(&Path) -> std::io::Result<()> + Send + Sync> }
pub fn detect() -> Option<Host>;                            // None in portable and debug builds
pub fn running_version() -> Version;                        // CARGO_PKG_VERSION, or the rehearsal's
pub fn is_installed_copy(exe_dir: &Path, install_dir: Option<&Path>) -> bool;
// app.rs: field `pub updates: Updates`, variant `Message::Update(update::Message)`
```

**Decisions:**
- `App::boot(services)` keeps its signature and calls `App::boot_with(services, updates_host: Option<Host>)`; `main.rs` passes `update_host::detect()`, tests pass `None` or a fake.
- Boot reads the note once: painted days go into `draft_counts` and `year_option` before the first grid is built (a year after the current one is dropped); then the note is saved without `draft` and `installing`. `installing` equal to the running version: success toast `Đã cập nhật lên {v}` / `Updated to {v}`. Higher: `Failed(NotInstalled)` with the card open. `update-setup.exe` in the storage folder is deleted if it can be.
- The check starts once, in `App::update`, the first time the boot screen is no longer up. The card opens by itself unless `shown` is the same version and day; opening it by itself saves `shown`.
- `Start` without an offer (after a failed installation) checks first. A failed check shows `Failed` only then; otherwise it is silent. An offer that arrives during `Failed` is stored and the phase stays.
- The download is `Task::sip(...).abortable()` with the handle kept `abort_on_drop`; `Cancel` drops it and goes back to `Found`.
- `Downloaded(Ok)`: not busy installs at once; busy goes to `Ready` and waits for `Install`, also after the operation ends.
- Installing runs in one `update` call, so nothing can start in between: check `is_repo_busy()`, write `update-setup.exe`, save the note, start it with `/S /UPDATE`, `iced::exit()`. If a step fails, `installing` and `draft` are taken out of the note again, the phase is `Failed`, and the app stays open.
- `from_the_person` lists `Checked`, `Percent` and `Downloaded` as not the person's doing.
- Cargo feature `update-rehearsal`, never in a release, like `explore-bench`: feed, files URL, key and running version come from `UPDATE_REHEARSAL_FEED`, `_FILES`, `_KEY` (run time) and `_VERSION` (build time); plain HTTP is allowed; storage folder, mutex and registry key get the ending `-rehearsal`.

- [ ] **Step 1: Write the failing tests** in `update.rs`, with a fake `start` that records the path and the test files of Task 1:
  - `portable_and_debug_builds_never_ask`: `is_installed_copy` is true only for the same folder (other case and `\\?\` included), false for `None`; with `Updates::off()` no message leads to a task.
  - `the_check_waits_for_the_boot_screen_and_runs_once`.
  - `the_card_opens_by_itself_once_a_day_for_each_version`.
  - `later_keeps_the_offer`; `cancel_goes_back_to_found`; `a_silent_check_failure_shows_nothing`.
  - `a_finished_download_installs_at_once_when_idle`: the setup file exists, the note holds version, year and painted days, `start` ran once, one exit task.
  - `a_finished_download_waits_while_the_repository_is_busy`: phase `Ready`, `start` not called, also not after the operation ends; `Install` then starts it.
  - `install_is_refused_while_busy`, for each of the six operations in `is_repo_busy`.
  - `a_note_that_cannot_be_written_stops_the_update` (a folder stands where the file goes) and `an_installer_that_does_not_start_stops_the_update`: phase `Failed`, app open, `draft_counts` unchanged.
  - `painted_days_survive_the_restart`: a second `App::boot_with` on the same storage has the same days and year after `RepoConfigLoaded`, `AccountStatusLoaded` and `SyncCompleted`; a third has none.
  - `the_next_start_tells_how_it_went`: toast for the equal version, `Failed(NotInstalled)` for a higher one, nothing for a damaged file.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop --locked update -- --test-threads=4`. Expected: does not compile.
- [ ] **Step 3: Implement** both files and the changes in `app.rs` and `main.rs`.
- [ ] **Step 4: Run** the whole test run of the Global Constraints, and `cargo clippy -p git-canvas-desktop --features update-rehearsal --locked -- -D warnings`. Expected: all pass, no warning.
- [ ] **Step 5: Commit** `feat(desktop): find and install updates without losing painted days`.

---

### Task 4: Update card and sidebar entry

**Files:**
- Create: `crates/desktop/src/views/update_card.rs`
- Modify: `crates/desktop/src/views/mod.rs`, `crates/desktop/src/views/sidebar.rs`, `crates/desktop/src/anim.rs`, `crates/desktop/src/app.rs`, `crates/desktop/src/ui_audit_tests.rs`

**Interfaces:**
- Consumes: `Updates`, `Phase`, `update::Message` (Task 3); `UpdateError::text`, `Notes::lines` (Task 1).
- Produces: `pub fn update_card<'a>(updates: &'a Updates, busy: bool, progress: f32, closing: bool) -> Element<'a, update::Message>`; `SidebarProps.update: Option<(String, M)>` (label and message); `AnimState::{set_update_open, is_update_visible, update_eased}`, the same way as the modal.

**Decisions:**
- The card is 360 px wide, 20 px from the top and right edges, drawn with `overlay::reveal` and `glass::toast_card_style`. Its layer lies above the drawer and the autofill window and below the boot screen, and always keeps its place in the stack. It is shown while `card_open()` and neither the boot screen nor the autofill window is up. Clicks beside it reach what is under it.
- Colours: `role::PRIMARY` for found, downloading and ready, `role::WARNING` while busy, `role::DANGER` for failed. "Update", "Install and restart" and "Try again" are primary buttons; the others are secondary.
- The sidebar entry stands between the language switch and the repo card, and on the rail as a dot in `role::PRIMARY` with the label as its tooltip. It is there while an offer is known and the card is closed.
- With the card at rest the app asks for no frames.

| State | Vietnamese | English |
|---|---|---|
| Found, title | Có bản mới {v} | Version {v} is available |
| with notes | Bạn đang dùng {r}. Bản này có: | You have {r}. What is new: |
| without notes | Bạn đang dùng {r}. | You have {r}. |
| buttons | Để sau · Cập nhật | Later · Update |
| Found while busy | Đang có thao tác với repository. Bạn có thể cập nhật khi thao tác xong. | A repository operation is running. You can update when it finishes. |
| Downloading, title | Đang tải bản {v} | Downloading {v} |
| text | {p}% · Tải xong, app sẽ đóng rồi tự mở lại. | {p}% · The app will then close and open again. |
| button | Hủy | Cancel |
| Ready, title | Bản {v} đã tải xong | Version {v} is ready |
| text | App sẽ đóng rồi tự mở lại. Các ngày đang vẽ được giữ nguyên. | The app will close and open again. Your painted days are kept. |
| Ready while busy | Đang có thao tác với repository. Bạn có thể cài khi thao tác xong. | A repository operation is running. You can install when it finishes. |
| buttons | Để sau · Cài và mở lại | Later · Install and restart |
| Failed, title | Chưa cập nhật được | The update did not finish |
| text | {error} Bạn vẫn đang dùng bản {r}. | {error} You still have version {r}. |
| buttons | Mở trang tải · Để sau · Thử lại | Download page · Later · Try again |
| Sidebar | Có bản mới {v} | Version {v} available |

- [ ] **Step 1: Write the failing tests.** Add the audit states `update_found`, `update_found_long_notes`, `update_found_busy`, `update_downloading`, `update_ready`, `update_ready_busy`, `update_failed` (with the longest error) and `update_sidebar_entry` to `build_audit_states`; the existing audits then check fit and English at every size. In `update_card.rs`:
  - `each_button_sends_its_message`; `update_and_install_do_nothing_while_busy`.
  - `the_card_follows_the_language_while_it_is_open`.
  - `the_card_stays_away_from_the_boot_screen_and_the_autofill_window`.
  - `a_click_beside_the_card_reaches_the_app`.
  - `a_card_at_rest_asks_for_no_frames`, with reduced motion on and off.

  In `sidebar.rs`: `the_update_entry_opens_the_card_from_the_sidebar_and_the_rail`; it sends nothing under the boot screen.
- [ ] **Step 2: Run** `cargo test -p git-canvas-desktop --locked -- update audit --test-threads=4`. Expected: the new tests fail.
- [ ] **Step 3: Implement** the card, the entry and the motion.
- [ ] **Step 4: Run** the whole test run of the Global Constraints. Expected: all pass, no warning.
- [ ] **Step 5: Commit** `feat(desktop): offer a new version in a card and in the sidebar`.

---

### Task 5: Release pipeline and guides

**Files:**
- Create: `.github/workflows/release.yml`, `packaging/sign-release.sh`, `crates/core/tests/release_files.rs`, `docs/releases/README.md`, `docs/releases/1.1.0.md`
- Modify: `.github/workflows/ci.yml` (add `workflow_call`), `README.md`, `README.vi.md`

**Interfaces:**
- Consumes: `setup_file_name`, `Notes::parse` (Task 1); `packaging/update-keys.txt` (Task 1); `packaging/test-installer.ps1 -MakeNsis` (Task 2).
- Produces: `packaging/sign-release.sh <secret-key-file> <setup-exe> <version>`, password on standard input, writes `<setup-exe>.minisig`, then verifies it with a key of `${UPDATE_KEYS_FILE:-packaging/update-keys.txt}` and compares the trusted comment. Any mismatch ends with a code other than 0.

**Decisions:**
- `release.yml` runs on tags `v*` and on pull requests that touch `packaging/**`, `crates/xtask/**` or the workflow itself. `permissions: contents: read`. No `concurrency` group, because a called `ci.yml` would share it. Every action is pinned by SHA: `checkout` as in `ci.yml`, `upload-artifact` `cf430e030ddbb5b0abf93d22962f4752f3646cd9` (v7.0.2), `download-artifact` `9000827ccba6bdab643e8b6fd33ac0654aef8333` (v8.0.2).
- Jobs:
  1. `checks`, tags only: `uses: ./.github/workflows/ci.yml`.
  2. `build`, `windows-latest`, no secrets. On a tag: `v` plus the desktop version equals the tag, the commit is an ancestor of `origin/main`, `docs/releases/X.Y.Z.md` has both language parts that are not empty. NSIS from `https://downloads.sourceforge.net/project/nsis/NSIS%203/3.13/nsis-3.13.zip`, SHA-256 `ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8`, on `GITHUB_PATH`. Then `test-installer.ps1`, `cargo xtask dist-win`, copy to the asset names, upload.
  3. `rehearse-signing`, pull requests only, `ubuntu-latest`: a throwaway key with a password, sign, verify; then a changed file, a wrong version and a wrong password must each fail.
  4. `publish`, tags only, `needs: [checks, build]`, `environment: release`, `contents: write`: key from `MINISIGN_SECRET_KEY` to a file with `umask 077` that a `trap` removes, password from `MINISIGN_PASSWORD`, sign, `gh release create --draft --verify-tag` with the notes and three files, then `gh release edit --draft=false --latest`.
- minisign: `https://github.com/jedisct1/minisign/releases/download/2.0.1/minisign-2.0.1-linux.tar.gz`, SHA-256 `a6e6f0eb5affcd13b730fcd04acc0537c9260ef03eee0b510af2c35255c4273d`, binary `minisign-linux/x86_64/minisign`.
- Tag, version and file names reach scripts only through `env:`, never through `${{ }}` inside `run:`.
- `docs/releases/README.md`, in Vietnamese and for the owner: making the key (`minisign -G -E`), the offline copy, the environment `release` (required reviewer, tag rule `v*`, two secrets), the steps of a release, replacing the key over two releases, and what to do after a bad release (publish a higher version).
- The READMEs get: how updates work, that only the installed build contacts `api.github.com` and `github.com` for them, `.tool-update.json` in the data section, and the releases page as the place to download.

- [ ] **Step 1: Write the failing test** `release_files.rs`: `the_workflow_publishes_the_name_the_app_asks_for` (`release.yml` contains `setup_file_name` of 1.2.3 with `1.2.3` replaced by `$VERSION`, and that name plus `.minisig`) and `every_release_note_has_both_languages` (each `docs/releases/*.*.*.md`: `vi` and `en` are not empty and differ).
- [ ] **Step 2: Run** `cargo test -p git-canvas-core --locked --test release_files`. Expected: fails, the files are missing.
- [ ] **Step 3: Write** the workflow, the script, the notes for 1.1.0 (from the merged pull requests since 1.0.0 and this feature) and the guides.
- [ ] **Step 4: Check:** the test passes; `bash -n packaging/sign-release.sh`; both workflow files parse as YAML; no `${{` inside a `run:` block. The signing itself is proven by `rehearse-signing` on the pull request; say so in the report.
- [ ] **Step 5: Commit** `ci: build, sign and publish a release from a tag`.

---

### Task 6: Rehearsal, version and final review (coordinator)

**Files:**
- Create: `packaging/rehearse-update.ps1`
- Modify: `crates/desktop/Cargo.toml`, `Cargo.lock` (version 1.1.0)

- [ ] **Step 1: Write `rehearse-update.ps1`:** builds 9.0.0 and 9.0.1 with `--features update-rehearsal`, no LTO, in `target/rehearsal`; packs both with the rehearsal names; signs 9.0.1 with a throwaway key; serves feed and files on `127.0.0.1`; installs 9.0.0 and starts it. `-Cleanup` uninstalls it and removes only the rehearsal folder, keys and files.
- [ ] **Step 2: Tell the owner that windows will open, then rehearse** in the real window. Expected for each:
  1. Paint three days, press "Update": the app closes, opens as 9.0.1, says so, and the three days are there.
  2. A Setup signed with another key: "Failed" with the signature text, 9.0.0 still runs.
  3. The server stopped before the start: no message at all. Stopped once the card is open: "Update" fails
     with the network text, and "Try again" works when the server is back.
  4. The app opened by hand while the installer waits: it says the update did not finish; the next try works.
  5. A custom install folder is kept, and the real registry key and data folder are unchanged.
- [ ] **Step 3: Set version 1.1.0** and commit `chore: version 1.1.0`. Run the whole test run of the Global Constraints and `cargo xtask dist-win`.
- [ ] **Step 4: Final review** of `origin/main...feat/app-updates` by a fresh worker (`claude-opus-5-5`, effort `high`) against the spec, this plan and the Review Focus. Fix and review again until it is clean.
- [ ] **Step 5: Report to the owner** and ask before pushing and opening the pull request. `rehearse-signing` and `build` must be green there.

## Owner's Steps, after the build and before the first release

1. Make the key pair by `docs/releases/README.md`, keep an offline copy, and send only the public key; the coordinator adds it to `packaging/update-keys.txt`.
2. Create the environment `release` with the two secrets.
3. Merge, then push the tag `v1.1.0` and approve the `publish` job.
4. Install 1.1.0 by hand once. The first real update is 1.1.0 to the version after it.
