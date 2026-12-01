# Design Doc: GitHub Contribution Filler — 3-Zone Studio UI & Motion Choreography

**Date:** 2026-11-30
**Status:** Draft (pending user approval)
**Target Repo / Base Branch:** `e:\luyentaphe\portfolio\Tool` (`fix/audit-findings`)

---

## 1. Intent & Why

The current studio layout splits a single linear 5-step workflow (`Sync -> Repo & Email -> Paint -> Create Commits -> Push`) across **six** separate visual regions (`AccountBar`, `WorkflowStepper`, stacked left panels, `RepoStatusPanel`, `StepGuidePanel`, and a modal `SettingsDrawer`), causing duplicated status badges, modal context switching mid-workflow, and visual clutter across the viewport.

This redesign consolidates the entire workspace into **three purposeful zones** inside a slim dark chrome frame:
1. **Top-Left — `Contributor`:** Contribution graph + brush paint toolbar stay tightly anchored so drawing always happens directly below the graph.
2. **Bottom-Left — `Progress`:** A 5-step interactive horizontal timeline (`✓━━✓━━●┄┄○┄┄○`) paired with a single active step stage displaying **only the controls for the currently selected step** (eliminating both the top account bar and the slide-out `SettingsDrawer`).
3. **Right Column — `Guide`:** Combines a concise **contextual explanation** of the active step on top with a persistent, always-visible **Repo Đích (`TargetRepoCard`)** card on the bottom — showing live safety checks, commit queue counts, GitHub visibility (`Private`/`Public`), external repo link, and meaningful motion cues when commits are staged or pushed.

Motion is powered by **`motion` (Framer Motion `motion/react`, `^14.x`, React 19 compatible)** configured strictly via `<LazyMotion features={domAnimation}>` + `<MotionConfig reducedMotion="user">` for tactile, deterministic micro-interactions without sacrificing responsiveness or bloating the Tauri Windows bundle.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
1. **3-Zone Spatial Clarity:** Reduce visual fragmentation to three cohesive zones (**Contributor**, **Progress**, **Guide**) beneath a compact ~36px brand strip (`SlimHeader`), sizing cleanly from `1360×900` default down to `960×680` minimum width by collapsing `Guide` on narrow viewports with an always-accessible header chip (`📁 repo · ↑N` + `Mở Guide`).
2. **Single-Place Step Controls (No Slide-Out `SettingsDrawer` or `AccountBar`):** Move all Step 1 (Source, Username/PAT, Year, Fetch) and Step 2 (Repo Path + OS `Chọn thư mục…`, Init/Bind, Git Author + Email Match + Noreply button, Remote Origin + quick-pick `gh` repos) controls inline into the **Progress** stage. Move *Khung giờ Commit (0–23h) & Mẫu Message* into a collapsible `<details>` inside Step 4 so zero settings are lost.
3. **Persistent, Motion-Driven `Repo Đích` Card (`TargetRepoCard`):** Remain mounted across all 5 steps in `Guide` showing local path + branch, animated `Local → GitHub` flow during push, `owner/repo` + `Private`/`Public` badge + `[Mở trên GitHub ↗]` (`target="_blank" rel="noopener noreferrer"`, compatible with Tauri `on_new_window`) + `[Đổi]` (jumps to Step 2), animated commit & `↑N chờ push` counters, email/cleanliness indicators, empty state (`Chưa chọn repo đích`), and automatic Private-repo *"Include private contributions"* alert.
4. **Purposeful `motion` Choreography:**
   - Spring `layoutId="progress-active-ring"` indicator gliding along the 5-step timeline.
   - Directional `AnimatePresence mode="wait"` stage transitions (`+x` when advancing forward, `-x` when stepping back).
   - Counting `totalCommitCount` and `↑ aheadCount` transitions when creating/undoing/pushing commits.
   - Animated `Local → GitHub` transfer indicator during `pushing`, settling with a single green completion pulse on `pushJustSucceeded`.
   - Spring pop on Toast notifications and `AutoFillModal` / collapsed `Guide` drawer transitions.
5. **100% Security & Audit Invariant Preservation:** Preserve all `fix/audit-findings` fixes (`src/utils/draft.ts`, `repoPathUnbound`, `isStatusUnconfirmed`, `loadErrors` retry banner, `recoverFailedMutation`, RAM-only PAT, zero `localStorage`/`sessionStorage`, 4-Layer Safe Push, CSP, `capabilities/default.json` `core:default`, `< 25 MB` Tauri bundle ceiling).

### Non-Goals
- Modifying any Rust backend (`src-tauri/src/*.rs`) or Express backend (`server/*`) routes/contracts (all 15 IPC commands and REST routes already supply every required field).
- Wrapping the 365+ `<button className="day-cell">` heatmap cells in `m.button` (hover/drag paint stays pure CSS on the compositor thread for zero-lag 60fps pointer dragging).
- Rewriting `AutoFillModal` internals beyond optional crisp motion entry/exit.

### Anti-Goals (Must Never Happen)
- **Never** lose existing controls: *Khung giờ & Mẫu Message*, PAT RAM-only warning, GitHub Noreply 1-click apply, Large Batch (>500) confirm, `Giữ để Undo`, or stale-status reload banner (`isStatusUnconfirmed`).
- **Never** trigger auto-push or bypass 4-Layer Safe Push (`HoldConfirmButton` remains mandatory for irreversible/remote actions like `Push` and destructive/local batch actions `Undo`/`Xóa draft`).
- **Never** import full `motion` bundle (`domMax`) when `LazyMotion features={domAnimation}` covers all needed layout/opacity/transform animations cleanly.
- **Never** flash more than once cleanly on push success (strictly comply with WCAG 2.3.1 — max `1` subtle confirmation glow, zero looping seizure-risk flashing).
- **Never** modify `e:\luyentaphe\portfolio\Tool\contribution-repo` or run `git push`.

---

## 3. Approaches Considered & Selected

Three motion implementations were evaluated:

| Approach | Scope & Feel | Bundle / Deps Impact | Tradeoff |
| :--- | :--- | :--- | :--- |
| **1 — Pure CSS (`transform`/`opacity`, keyframes, `rAF` numbers)** | Fast compositor slides, arrow flow, counter `rAF`. | `0 KB` | Lacks shared `layoutId` spring morphing and unmount orchestration across dynamic step panels. |
| **2 — Native View Transitions + CSS** | Browser-native `startViewTransition({ update, types })` snapshots + CSS keyframes. | `0 KB` | Requires `flushSync` coordination and careful `view-transition-name` isolation around the 365-cell heatmap. |
| **3 — `motion` (`motion/react`)** *(Selected by user)* | Shared `layoutId` timeline indicator, directional `AnimatePresence` step/guide switching, `animate()` motion-value counters, crisp spring micro-interactions. | `+~18–22 KB` gzip via `LazyMotion(domAnimation)` (tiny fraction of `5.06 MB` Tauri binary; zero impact on Rust backend size) | Adds `motion` dependency; over-bouncy springs or heavy SVG re-renders can feel busy if not damped cleanly (`stiffness: 420, damping: 34, mass: 0.8`) and kept off the 365 heatmap cells. |

**CSP Verification Note for `motion`:** Existing CSP in [tauri.conf.json](file:///e:/luyentaphe/portfolio/Tool/src-tauri/tauri.conf.json) and [security.ts](file:///e:/luyentaphe/portfolio/Tool/server/middleware/security.ts) permits `style-src 'self' 'unsafe-inline'` and prefers compositor `transform` + `opacity` inline styles, so `motion` runs with zero CSP violations.

---

## 4. Architecture & Detailed UI Design

### 4.1 Overall Viewport Grid & Slim Chrome Header
- **Slim Brand Strip (`SlimHeader`, ~36px height):**
  - Left: Crisp `AppBrandIcon` + `Contribution Filler` + current auth chip (`@login` + avatar `s=64` when `gh` authenticated, or concise source badge).
  - Right (only when needed): Compact collapsed-Guide pill shown at narrow widths or when user collapses Guide (`📁 dump-repo · ↑42` + `Hướng dẫn · Bước X/5`).
  - Directly below strip (when `loadErrors.config || loadErrors.account` is present): keep the alert + `Thử lại` action bar intact.
- **3-Zone Grid (`studio-3zone-grid`):**
  - **Desktop (`>= 1120px`, default `1360×900`):** Two CSS columns `minmax(760px, 1fr) minmax(300px, 348px)`:
    - Left column (`studio-left-stack`): `ContributorZone` (top) + `ProgressWorkspace` (bottom, `flex: 1` filling remaining height cleanly).
    - Right column (`GuideSidebar`): full height beside `Contributor + Progress`, internal sticky/scroll management so `TargetRepoCard` is always visible.
  - **Compact / Minimum Window (`< 1120px`, including `960×680`):** Switches cleanly to single-column full-width (`ContributorZone` on top with full >= 800px breathing room + `ProgressWorkspace` below), while `GuideSidebar` collapses by default into a slide-over drawer (`GuideDrawer` triggered via `Mở Guide` / repo chip in `SlimHeader`) so `ContributionGraph` never crushes or forces horizontal page scroll. Users can also manually collapse/expand `GuideSidebar` on wide screens.

### 4.2 Zone 1 — `ContributorZone`
- Unifies `ContributionGraph` (53-week grid, year & sync delta summary pills `Đã có / Sau khi push`, legend) directly with `PaintToolbar` (`Xóa`, `Nhạt (1)`, `Vừa (3)`, `Khá (6)`, `Đậm (10)`, `Tùy chỉnh`, checkbox `Chỉ tô ô trống`, `Auto-fill ô trống…`, `Hoàn tác nét vẽ`, `Giữ để xóa draft`) inside one cohesive visual surface (`panel-card contributor-zone`).
- Preserves CSS-only pointer hover/paint pulse on `.day-cell` for instant drag painting.

### 4.3 Zone 2 — `ProgressWorkspace` (Timeline + Active Stage)

#### Step State Model: Progress vs. Viewing Step
Separates two distinct pieces of UI state (kept cleanly testable in `src/utils/workflow.ts` alongside `draft.ts`):
- **`computedNextStepId` (1..5):** Derived automatically from domain state (matching `App.tsx` existing state logic: unsynced -> 1; no healthy repo/email -> 2; zero draft & no preview & no batch -> 3; draft/preview ready -> 4; `aheadCount > 0` or synced -> 5). Controls which nodes display checkmarks `✓` vs dot/ring progress along the timeline.
- **`selectedStepId` (1..5) + `stepDirection` (`1 | -1`):** Tracks which step the user is currently working in / inspecting inside **Progress** and **Guide**.
  - On initial startup settle: defaults to `computedNextStepId`.
  - Clicking any timeline node sets `selectedStepId` explicitly (determining `direction = next > prev ? 1 : -1` for directional slide transitions).
  - Natural workflow completions nudge `selectedStepId` forward cleanly when the user completes an action from that step (e.g. clicking `Gắn / Khởi tạo Repo` + email valid + origin saved, or clicking `Tạo Empty Commits` succeeds -> advances to Step 5 `Push`; clicking `[Đổi]` in `TargetRepoCard` jumps `selectedStepId` to `2`).

#### Interactive 5-Step Timeline (`✓━━✓━━●┄┄○┄┄○`)
- Horizontal 5-node rail rendered at the top of `ProgressWorkspace`:
  - Completed segments render solid green connectors (`✓`), active node displays a `motion` **`layoutId="progress-active-ring"`** spring halo + badge (`@user`, `OK`, `+N`, `Preview`, `↑N`), upcoming segments render dashed connectors.
  - Every node is an accessible `<button>` with `aria-current="step"` when selected and `aria-label` showing step title + state.

#### Step-Scoped Action Stage (`AnimatePresence mode="wait" custom={direction}`)
Renders **only** the UI for `selectedStepId` (using `m.div` keyed by `selectedStepId`, entering from `direction * 24px` + `opacity: 0` to `x: 0, opacity: 1`):
1. **Bước 1 — Đồng bộ GitHub:**
   - Source segmented switcher (`gh Keyring` when authenticated / `Public` / `PAT (RAM)`), `@account` badge + refresh `gh` button (`disabled={accountLoading}`), Username input or RAM-only PAT input (with warning text: token stays strictly in React RAM), Year `<select>`, and primary `Fetch GitHub` button (`syncLoading` spinner).
   - Displays latest synced summary or inline validation CTA when username/PAT is missing, plus subtle `"Tiếp sang Bước 2 →"` link when synced.
2. **Bước 2 — Cài đặt Repo & Email:**
   - **Repo Target:** Directory path input + OS `Chọn thư mục…` button (enabled via `isDesktopApp()`, calls `pickDesktopFolder()`) + `Gắn Repo này` / `Khởi tạo Git Repo`.
   - **Author & Email Verification:** Git `user.name` + `user.email` inputs, live `evaluateEmailMatch` status pill (`matched` / `noreply-matched` / `mismatch` / `unknown` with scope refresh hint), 1-click `Áp dụng Noreply` button, and `Lưu Author Local` (disabled with clear inline hint when `repoPathUnbound` is true!).
   - **Remote Origin:** Inline Origin URL form (`HTTPS` / `SSH`), quick-pick dropdown populated from authenticated `gh` repositories (plus `Tải lại DS repo`), and `Lưu Origin`. *(Replaces both `SettingsDrawer` repo sections and `RepoStatusPanel`'s Origin editor cleanly in one canonical place.)*
3. **Bước 3 — Tô & Auto-fill:**
   - Concise live summary of planned draft (`X commits` trên `Y ngày`, plus `lockUnverified` notice if *"Chỉ tô ô trống"* is checked before syncing) so brushing on **Contributor** above gives immediate feedback in **Progress**.
   - Buttons: `Auto-fill ô trống…` (opens `AutoFillModal`) and `Tới Bước 4: Xem trước & Tạo commit →` (triggers dry-run preview automatically if draft > 0 and moves to Step 4).
4. **Bước 4 — Tạo Empty Commits (Local Only):**
   - Action row: `Tạo Dry-run Preview (N)`, `Tạo Empty Commits (Local Only)` (preserving the `> 500` large-batch interactive confirmation panel AND `isStatusUnconfirmed` reload recovery alert), and `Giữ để Undo (N)` (`HoldConfirmButton`).
   - Scrollable compact commit preview list / latest created local batch confirmation banner (`+N commits trên nhánh main`).
   - **Collapsible Settings (`<details className="schedule-settings-details">`):** Houses `Giờ bắt đầu (0–23)`, `Giờ kết thúc (0–23)`, `Mẫu Commit Message`, and `Lưu khung giờ & message` (exact same schedule validation & feedback behavior preserved from `SettingsDrawer`).
5. **Bước 5 — Push lên GitHub:**
   - Displays concise 4-Layer readiness checklist (`Repo đã git init`, `0 files tracked / Working tree sạch`, `Origin GitHub hợp lệ`, `Còn N commit chờ push` hoặc lý do chặn cụ thể nếu thiếu).
   - Primary control: `Giữ để Push (N)` (`HoldConfirmButton`, disabled when blocked or `aheadCount === 0`), live pushing status indicator, and post-push success panel (`+N commit đã push lên owner/repo`) with 1-click `Fetch lại biểu đồ` button.

### 4.4 Zone 3 — `GuideSidebar` (Contextual Guidance + Persistent `TargetRepoCard`)

1. **Top Section — Hướng dẫn bước hiện tại (`AnimatePresence mode="wait"`):**
   - Badge `Bước {selectedStepId}/5` + step title.
   - Short actionable Vietnamese description (2–3 lines) explaining why this step matters right now + any step-specific safety note (e.g. Step 4 clarifies commits remain strictly local until Step 5 Push).
2. **Bottom Section — `REPO ĐÍCH` (`TargetRepoCard`, always mounted):**
   - **When `!status || !status.isGitRepo` (Empty / Uninitialized state):**
     - Clear card copy `"Chưa chọn repo đích (hoặc chưa git init)"` + button `"Cài đặt ở Bước 2 →"` setting `selectedStepId = 2`.
   - **When `status.isGitRepo`:**
     - Local row: Folder icon + shortened/title-tooltip `status.repoPath` + `nhánh {branch}` badge (`DETACHED` warning if detached).
     - Transfer row (`↓ push`): Animated vertical arrow/stream indicator between Local and GitHub (`motion` subtle downward stream during `pushing`; single crisp emerald glow on `pushJustSucceeded`).
     - GitHub row: Octo/Repo icon + `owner/repo` (`remoteRepoLabel`, or `"Chưa gắn Origin"`) + **Visibility badge**:
       - Looks up matching repo in `repos` by normalized `fullName` (case-insensitive) or `cloneUrl` (`resolveRemoteRepoVisibility(status.remoteRepoLabel, status.remoteUrl, repos)` -> `'private' | 'public' | 'unknown'`).
       - Renders **`Private`** or **`Public`** badge when matched (hidden when `'unknown'`, e.g. Public/PAT mode without `gh` CLI).
       - Actions when `remoteRepoLabel` exists: `[Mở trên GitHub ↗]` (`<a href="https://github.com/${remoteRepoLabel}" target="_blank" rel="noopener noreferrer">` — strictly safe HTTPS GitHub link allowed by Tauri `on_new_window`) and `[Đổi]` (jumps `selectedStepId = 2` and focuses Remote Origin input).
     - Animated count strip: `<AnimatedCounter value={totalCommitCount} /> commit` · `↑<AnimatedCounter value={aheadCount} /> chờ push` (counts smoothly over ~350ms when batches are created, undone, or pushed).
     - Compact verification pills:
       - Email match pill (`✓ Email khớp @login` vs mismatch/unknown prompt linking to Step 2).
       - Safety guard pill (`✓ Repo rỗng (an toàn)` when `trackedFileCount === 0 && isWorkingTreeClean`, else warning badge).
     - **Private Repo Reminder Banner:**
       - Shows an accented amber/info reminder when visibility is `'private'`: *"Repo đích là **Private** — hãy bật **Contribution settings → Include private contributions** trên GitHub để ô xanh hiển thị sau khi push."*
       - Shows a softer compact hint when visibility is `'unknown'` and `remoteUrl` is set: *"Mẹo: Nếu repo đích là Private, nhớ bật Private contributions trên trang GitHub cá nhân."*

---

## 5. Module Refactoring & Component Map

- **New / Refactored Shared Utilities:**
  - `src/utils/emailMatch.ts`: Extract `evaluateEmailMatch` cleanly from `SettingsDrawer.tsx` for UI use (keeping existing UI copy; `tests/contractVectors.test.ts` and `tests/ghCliService.test.ts` remain untouched testing `server/services/ghCliService.ts`, while UI tests assert `src/utils/emailMatch.ts` directly).
  - `src/utils/workflow.ts`: Pure typed helpers for `computeWorkflowState(...)` (5 `WorkflowStep[]` + `computedNextStepId`), `resolveTargetRepoMeta(status, repos)` (`visibility: 'private' | 'public' | 'unknown'`, sanitized `githubWebUrl`), and `stepDirection(prev, next)`. Fully unit-tested in Node without DOM!
  - `src/components/MotionPrimitives.tsx`: `<MotionProvider>` (`LazyMotion` + `domAnimation` + `MotionConfig reducedMotion="user"`), `<AnimatedNumber value={n} />` (motion-value number tween respecting `prefers-reduced-motion`), `<StageTransition stepKey={...} direction={...}>`.
- **New UI Zone Components:**
  - `src/components/SlimHeader.tsx`
  - `src/components/ContributorZone.tsx` (wraps `ContributionGraph` + `PaintToolbar`)
  - `src/components/ProgressWorkspace.tsx` (5-step `layoutId` timeline + Step 1..5 stage panels)
  - `src/components/GuideSidebar.tsx` + `src/components/TargetRepoCard.tsx`
- **Preserved Core Components (unchanged logic):**
  - `ContributionGraph.tsx`, `PaintToolbar.tsx`, `AutoFillModal.tsx`, `HoldConfirmButton.tsx`, `Icons.tsx`, `ToastContainer.tsx` (upgraded with `AnimatePresence` + `m.div` spring pop).
- **Removed After Migration & Verification:**
  - `AccountBar.tsx`, `SettingsDrawer.tsx`, `WorkflowStepper.tsx`, `RepoStatusPanel.tsx`, `StepGuidePanel.tsx`, `CommitPreviewPanel.tsx`.
  - Test migration: `tests/uiDraft.test.ts` (component smoke render assertions updated from retired components to `TargetRepoCard` / `ProgressWorkspace` / `GuideSidebar` while keeping **all** `draft.ts` logic tests intact), and new `tests/workflowMeta.test.ts` covering `workflow.ts` and `emailMatch.ts` helpers.

---

## 6. Motion Tuning & Accessibility Invariants

1. **Timing & Springs (Developer-Tool Precision):**
   - Timeline `layoutId` pill/ring & micro-transitions: `type: 'spring', stiffness: 420, damping: 34, mass: 0.8` (snappy, zero cartoonish wobble).
   - Step stage horizontal transition: `24px` travel + `opacity: 0 -> 1` in `0.22s` (`cubic-bezier(0.22, 1, 0.36, 1)`), with `AnimatePresence mode="wait" initial={false}`.
   - Counter roll (`AnimatedNumber`): `0.35s` ease-out via `useMotionValue` + `animate` (skipped immediately to final integer when `useReducedMotion()` is `true`).
   - Push arrow flow: subtle vertical particle/chevron pulse while `pushing === true`; single `0.55s` emerald border/node settle highlight when `pushJustSucceeded === true`.
2. **Accessibility (`prefers-reduced-motion` + Keyboard):**
   - `<MotionConfig reducedMotion="user">` disables spatial transform animations automatically when Windows `"Show animations in Windows"` is turned off, while keeping functional state colors/focus visible.
   - `AnimatedNumber` checks `useReducedMotion()` explicitly and snaps immediately when true.
   - Focus management: switching steps via timeline buttons keeps keyboard focus accessible cleanly (using explicit `[data-focus-target]` only on user click/jump shortcuts like `[Đổi]` -> Origin input, never stealing focus unexpectedly on background polling).
   - Contrast & Hit Targets: all interactive timeline step buttons maintain `>= 36px` height and high-contrast GitHub Dark tokens.

---

## 7. Verification Strategy

1. **Pure Logic & Contract Tests (`npm test`):**
   - `cargo test --manifest-path src-tauri/Cargo.toml` (`22/22` Rust backend untouched/passing).
   - `npm test`: `uiDraft.test.ts`, `contractVectors.test.ts`, `ghCliService.test.ts`, `pushAndStatus.test.ts`, `security.test.ts`, `apiTransport.test.ts`, `tauriAndIcons.test.ts`, plus new `tests/workflowMeta.test.ts`.
2. **Typecheck & Packaging Ceiling (`npm run typecheck`, `npm run dist:win`):**
   - Verify clean compilation with strict TS (`noUnusedLocals`, `noUnusedParameters`, `strict`).
   - Confirm `motion` (`LazyMotion` + `domAnimation`) keeps `Setup 1.0.0.exe` and `Portable 1.0.0.exe` **well below `< 25 MB`** (expected `~1.88 MB` Setup / `~5.1 MB` Portable, zero leak).
3. **Dual-Viewport Live UI Verification (`browser` subagent):**
   - **Desktop `1360×900`:** Verify 3-zone grid (`Contributor` + `Progress` + `Guide`), switch cleanly across Steps 1 -> 5 observing directional animation & persistent `TargetRepoCard` (`Local -> GitHub`, `Private`/reminder behavior), collapse/expand `<details>` schedule settings in Step 4, zero console/CSP errors, zero horizontal page overflow.
   - **Minimum `960×680`:** Verify `Guide` collapses cleanly into header chip + on-demand drawer while `ContributionGraph` retains full usable width without horizontal page clipping or crushed controls.
   - **Safety:** `contribution-repo` remains completely untouched (`17` commits).

---

## 8. Explicit Decisions Left to the Builder

- Exact component file breakdown inside `src/components/progress/` (`StepSync.tsx`, `StepRepo.tsx`, `StepPaint.tsx`, `StepCommits.tsx`, `StepPush.tsx` vs unified `ProgressWorkspace.tsx` if kept cohesive and small).
- Exact CSS token naming and responsive breakpoint fine-tuning around `1040px–1120px` so both `1360×900` and `960×680` look balanced on real rendered glyph widths.
- Whether collapsed `GuideDrawer` on `< 1120px` uses native modal `<dialog>` + `m.div` (matching existing `AutoFillModal` top-layer Escape/backdrop ergonomics) or `AnimatePresence` fixed overlay.

---

## 9. Addendum (2026-12-01) — decisions from the brainstorming conversation

- **Timeline loading (user requirement: "thêm phần loading").** While an operation runs, its timeline node shows a spinner ring, the connector leading into that node shows a flowing stripe, and a status line under the rail names the activity. Activities and their steps: `sync`→1, `repo`→2, `preview`/`execute`/`undo`→4, `push`→5. No percentage is shown: both backends (Express and Tauri) answer each operation with a single response and emit no progress events, so any % would be fake.
- **Failure state.** If an operation fails, its node turns red (ErrorIcon) until the next operation starts. The error text itself stays in the existing toasts and inline alerts.
- **Step 2 now requires an Origin.** The Origin editor moves into Step 2, so Step 2 is done only when the repo is ready, the email matches (or there is no gh login), **and** `remoteUrl` is set.
- **Auto-follow rule.** `selectedStepId` is `null` (meaning "follow the computed step") until the user clicks a node. After a click it moves forward automatically only when the computed step advances *and* the user was on the step that just completed (`followStep`).
- **Migration order.** New step panels are created as copies first and the old components stay untouched. The assembly task then switches `App.tsx`, deletes the old components and ports their tests.
- **Where loops run.** Looping effects (connector flow, spinner ring, push-transfer chevrons, the one-shot success glow) are CSS keyframes inside `@media (prefers-reduced-motion: no-preference)`. `motion` handles the `layoutId` ring, stage/guide transitions, counters and toasts.
- **Grid columns.** The grid uses `minmax(0, 1fr) minmax(300px, 348px)` rather than `minmax(760px, 1fr)`: 760 + 348 + gaps + padding overflows at 1120px. The graph already scales through container queries.
- **Dropped (YAGNI).** Manual collapse of Guide on wide screens; motion on `AutoFillModal`.
- **"Mở trên GitHub ↗"** stays as `target="_blank"`. `src-tauri/src/lib.rs` `on_new_window` already opens allowed external URLs through the opener plugin and denies the in-app window.

