# Design Doc: GitHub Contribution Filler — 3-Zone Studio UI & Deep-Module Motion Architecture

**Date:** 2026-12-01
**Status:** Audited & Deepened (Ready for User Approval)
**Target Repo / Branch:** `e:\luyentaphe\portfolio\Tool` (`feat/three-zone-timeline-ui`)

---

## 1. Intent & Why

The current studio layout splits a single linear 5-step workflow (`Sync -> Repo Đích -> Paint -> Create Commits -> Push`) across **six** separate visual regions (`AccountBar`, `WorkflowStepper`, stacked left panels, `RepoStatusPanel`, `StepGuidePanel`, and a modal `SettingsDrawer`), causing duplicated status badges, modal context switching mid-workflow, and visual clutter across the viewport. At the same time, `src/App.tsx` (`1,181` lines) carries scattered busy/pushing/sync booleans, ad-hoc DOM focus selectors, and wide 14–16-prop component surfaces.

This redesign consolidates the entire workspace into **three purposeful visual zones** inside a slim dark chrome frame while **deepening** the frontend architecture (`codebase-design`):
1. **Top-Left — `Contributor` (`.contributor-zone`):** Contribution graph + brush paint toolbar share one unified surface so drawing happens directly above the brush controls with maximum inline width (`100cqi`, zero nested double borders).
2. **Bottom-Left — `Progress` (`ProgressWorkspace`):** An interactive 5-step horizontal timeline (`✓━━✓━━●┄┄○┄┄○`) with live running/flowing/failure states paired with a single active step stage displaying **only the controls for the currently selected step** (retiring both `AccountBar` and `SettingsDrawer`).
3. **Right Column — `Guide` (`GuideZone`):** Combines a concise **contextual explanation** of the active step on top with a persistent, always-visible **Repo Đích (`TargetRepoCard`)** card on the bottom — collapsing automatically behind one responsive seam into a modal `<dialog>` drawer below `1120px`.

Motion is powered by **`motion` (`motion/react`, `^12.x`, React 19 compatible)** configured strictly via `<LazyMotion features={domMax} strict>` + `<MotionConfig reducedMotion="user">` so both `layoutId="progress-active-ring"` and toast `layout` projections work genuinely in the browser (~28–31 KB gzip total, `< 0.25%` of the local Tauri binary), while continuous loops (connector stripes, spinner ring, push chevrons) run purely on CSS keyframes gated by `prefers-reduced-motion`.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
1. **3-Zone Spatial Clarity:** Reduce visual fragmentation to three cohesive zones (**Contributor**, **Progress**, **Guide**) beneath a compact ~36px brand strip (`SlimHeader`), sizing cleanly from `1360×900` default down to `960×680` minimum width (`minmax(0, 1fr) minmax(300px, 348px)` on `>= 1120px`, single-column + modal `Guide` drawer below `1120px` triggered via the `SlimHeader` chip).
2. **Deep Modules & Clean Seams (`codebase-design`):**
   - **`WorkflowSession` module (`src/utils/workflow.ts`):** Collapse scattered `busy`, `pushing`, `syncLoading`, `busyKind`, `failedStepId`, `selectedState`, `direction`, and `repoFocus` state into one pure, ref-counted reducer (`workflowSessionReducer`) testable directly through its interface without a DOM.
   - **Cohesive `StepRepo` module (`src/components/steps/StepRepo.tsx`):** Keep Repo Path, Git Author/Email, and GitHub Origin in one module so `repoPathUnbound`, `!status?.isGitRepo`, `configLoaded`, `reposError`, and `focusRequest` (`'repo' | 'origin'`) share full **locality** with zero `document.querySelector` timers.
   - **Cohesive `GuideZone` module (`src/components/GuideZone.tsx`):** Hide the `>= 1120px` sticky `<aside>` vs `< 1120px` modal `<dialog>` seam behind one interface, automatically closing the modal drawer on step jumps (`onFocusRepoStep`) or viewport widening.
3. **Persistent, Motion-Driven `Repo Đích` Card (`TargetRepoCard`):** Remain mounted in `GuideZone` showing local path (with leaf directory preserved on single-line truncation) + branch, animated `Local → GitHub` transfer state during push, `owner/repo` (or non-GitHub `remoteUrl` fallback) + `Private`/`Public` badge + strictly validated `[Mở trên GitHub ↗]` + `[Đổi]` (opens Origin editor in Step 2 and focuses input), animated commit & `↑N chờ push` counters, email/cleanliness pills, and Private-repo reminder banner.
4. **Non-Yanking Step Progression:** Separate milestone completion (`step.state === 'done'`) from active stage switching (`selectedStepId`). Passive edits (painting cells on the graph in Step 3, changing years in Step 1, or typing in Step 2) **never** yank the active panel out from under the user. Stage transitions occur only on initial startup settle (before user selection), explicit user navigation (clicking timeline nodes or step CTA buttons `"Tiếp sang Bước 2 →"`, `"Tiếp sang Bước 3 →"`, `"Tới Bước 4 →"`), or completing `Tạo Empty Commits` (`4 → 5`).
5. **100% Security & Audit Invariant Preservation:** Preserve all `fix/audit-findings` invariants (`src/utils/draft.ts`, `repoPathUnbound` across BOTH Author and Origin saves, `isStatusUnconfirmed`, `loadErrors` retry banner, `recoverFailedMutation`, RAM-only PAT, zero `localStorage`/`sessionStorage`, 4-Layer Safe Push, CSP, `capabilities/default.json`, `< 25 MB` Tauri bundle ceiling).

### Non-Goals
- Modifying any Rust backend (`src-tauri/src/*.rs`) or Express backend (`server/*`) routes/contracts.
- Wrapping the 365+ `<button className="day-cell">` heatmap cells in `m.button` (hover/drag paint stays pure CSS on the compositor thread).
- Manual collapse toggle for `GuideZone` on wide (`>= 1120px`) screens or adding `motion` to `AutoFillModal` (YAGNI).

### Anti-Goals (Must Never Happen)
- **Never** lose existing controls or test-locked button labels (`Tạo Empty Commits`, `Giữ để Undo`, `Tải lại trạng thái`, `Giữ để Push`, `Gắn Repo này`, `Khởi tạo Repo mới`, `Lưu khung giờ`, `Lưu Origin`, `Thử lại`).
- **Never** trigger auto-push or bypass `HoldConfirmButton` for `Push`, `Undo`, or `Xóa draft`.
- **Never** import un-tree-shaken `motion.*` components (enforce `<LazyMotion features={domMax} strict>` + `m.*` everywhere).
- **Never** leave CSS `transition: transform` on `.toast` elements managed by `m.div layout` (prevents CSS vs WAAPI/inline-transform fighting).
- **Never** flash more than once on push success (WCAG 2.3.1 compliance).
- **Never** modify `e:\luyentaphe\portfolio\Tool\contribution-repo` or run `git push`.

---

## 3. Architecture & Deep-Module Design

### 3.1 Overall Viewport Grid & `SlimHeader`
- **Slim Brand Strip (`SlimHeader`, ~36px height):**
  - Left: Crisp brand SVG + `<h1>Contribution Filler</h1>` + current auth chip (`@login` + `s=64` avatar when `gh` is authenticated and `authMode === 'gh'`, otherwise `Public` or `PAT (RAM)` badge).
  - Right (shown only when `< 1120px`): `<button type="button" aria-haspopup="dialog" aria-expanded={guideDrawerOpen}>` displaying `📁 {repoChipLabel} · ↑{aheadCount} · Hướng dẫn {selectedStepId}/5` (where `repoChipLabel` prefers `remoteRepoLabel`, falling back to the local repo folder leaf name when initialized locally without an Origin yet, or `'Chưa có repo'`).
- **3-Zone Grid (`.studio-3zone-grid`):**
  - **Desktop (`>= 1120px`):** `grid-template-columns: minmax(0, 1fr) minmax(300px, 348px); gap: 16px; align-items: start;`.
    - Left stack (`.studio-left-stack`): unified `.contributor-zone.panel-card` (`ContributionGraph` + `PaintToolbar` sharing a single card frame, preserving full inline width for `@container graph-stage`) on top + `ProgressWorkspace` below.
    - Right column (`GuideZone` rendering `<aside className="guide-sidebar">`): sticky (`top: 14px; max-height: calc(100dvh - 28px); overflow-y: auto; overflow-x: clip;`).
  - **Compact (`< 1120px`, down to `960×680`):** Single column `minmax(0, 1fr)`; `GuideZone` renders a right-pinned modal `<dialog className="app-dialog guide-drawer">` opened from `SlimHeader`.

### 3.2 `WorkflowSession` Reducer (`src/utils/workflow.ts`)
Consolidates workflow milestones, ref-counted activity tracking, failure state, directional step selection, and cross-zone focus requests behind a single pure interface:
- **Activities (`ActivityKind`):** `'sync'` (Step 1), `'repo'` (Step 2), `'schedule'` (Step 4 — saving commit hours/templates), `'preview'` (Step 4), `'execute'` (Step 4), `'undo'` (Step 4), `'push'` (Step 5).
- **Ref-Counted Concurrency & Failure Retention:**
  - `activityStart(kind)` increments `activeCounts[kind]` and clears `failedStepId` immediately at the moment a new operation begins.
  - `activityEnd(kind, ok)` decrements `activeCounts[kind]` and sets `failedStepId = activityStep(kind)` when `!ok`. A background `'sync'` still in flight does **not** erase a failure recorded on Step 2/4/5.
  - `isRepoBusyOf(state)` returns `true` whenever any repository/config/commit/push operation (`repo | schedule | preview | execute | undo | push`) has count `> 0`, providing a single lock flag across `App.tsx`, painting, and all step forms.
  - `runningActivityOf(state)` resolves the highest-priority active operation (`push > execute > undo > preview > repo > schedule > sync`) for `ProgressTimeline`.
- **Non-Yanking Selection Rules:**
  - `settleStartup(computedNextStepId)`: runs **at most once** after initial startup data (`config`, `account`, and optional `bootFetch`) settles, moving `selectedStepId` to `computedNextStepId` only if `userSelected === false`.
  - `selectStep(stepId)`: sets `selectedStepId = stepId`, `userSelected = true`, and `direction = stepId >= prev ? 1 : -1`.
  - `advanceAfterExecute`: transitions `selectedStepId` from `4` to `5` (`direction = 1`) when local commit creation succeeds.
  - `focusRepoStep(target: 'repo' | 'origin')`: sets `selectedStepId = 2`, computes `direction`, and increments `repoFocus = { target, seq: prevSeq + 1 }` so `StepRepo` deterministically expands/focuses the exact input via React refs.

### 3.3 `ProgressTimeline` & Step Stage Modules
- **`ProgressTimeline`:**
  - `<nav className="progress-timeline" aria-label="Tiến trình 5 bước"><ol className="timeline-track">`.
  - Each `<li>` (`timeline-step is-{NodeVisual}`) contains from step 2 onward `<span className="timeline-connector is-{ConnectorVisual}" aria-hidden="true"><span className="timeline-connector-fill" /></span>` and a `<button type="button" className="timeline-node">` (`aria-current="step"` on the selected step).
  - Inside the button: `<span className="timeline-node-circle">` (36×36px circle holding the step/state icon, spinner `::after` ring when running, and `<m.span layoutId="progress-active-ring" className="timeline-active-ring" transition={SPRING} aria-hidden="true" />` when selected), `<span className="timeline-label">{title}</span>`, and optional `<span className="timeline-badge">{badge}</span>`.
  - Status bar below the rail: `<p className="timeline-status" role="status" aria-live="polite">` rendering `ACTIVITY_LABELS[runningActivity]` (empty when idle).
- **Five Step Stage Modules (`src/components/steps/`):**
  - Every step begins with `<h2 className="stage-title" tabIndex={-1}>` so heading hierarchy (`h1 -> h2 -> h3`) is unbroken and keyboard focus lands cleanly when stage buttons unmount during transitions (`overflow-x: clip` on stage viewports prevents horizontal scrollbar flicker).
  1. **`StepSync`:** `<h2 className="stage-title">Bước 1 — Đồng bộ GitHub</h2>`, segmented source group (`role="group" aria-label="Nguồn dữ liệu GitHub"` with `gh Keyring`, `Public`, `PAT (RAM)` `aria-pressed` buttons) + `Làm mới gh`, username / PAT (RAM warning) inputs, year `<select>`, `Fetch GitHub` submit button, and `"Tiếp sang Bước 2 →"` button when `synced`.
  2. **`StepRepo`:** `<h2 className="stage-title">Bước 2 — Repo đích & Email</h2>`, `!configLoaded` warning + `Thử lại`, Repo Path input + `Chọn thư mục…` + `Gắn Repo này` + `Khởi tạo Repo mới`, Author Name/Email + Email Match banner + 1-click Noreply + `Lưu Author Local`, and integrated **`<h3>Repo GitHub (Origin)</h3>`** editor (`formValue` draft, `gh` repo quick-pick, `Tải lại DS repo`, `reposError` alert, `Lưu Origin` guarded by `!configLoaded || busy || !status?.isGitRepo || repoPathUnbound`), plus `"Tiếp sang Bước 3: Tô biểu đồ →"` when `step2Done`.
  3. **`StepPaint`:** `<h2 className="stage-title">Bước 3 — Tô & Auto-fill</h2>`, live `{plannedCommitTotal} commit trên {plannedDayCount} ngày` summary (or empty hint), `lockUnverified` warning, `Auto-fill ô trống…`, and `Tới Bước 4: Xem trước & Tạo commit →`.
  4. **`StepCommits`:** `<h2 className="stage-title">Bước 4 — Xem trước & tạo commit</h2>`, compact 1-line `!repoReady || emailWarning` callout with `"Mở Bước 2 →"` action (ensuring `< 1120px` and keyboard users always see repo/email blockers), `Tạo Dry-run Preview`, `Tạo Empty Commits (Local Only)`, `Giữ để Undo`, `statusUnconfirmed` reload banner, `> 500` large-batch confirmation, 250-row preview table, updated manual git command box, and collapsible `<ScheduleSettings>` (`Lưu khung giờ & message`).
  5. **`StepPush`:** `<h2 className="stage-title">Bước 5 — Push lên GitHub</h2>`, accurate 4-item `<ul className="push-checklist" role="list">` (all 4 items gated on `status?.isGitRepo`, and item 4 staying `is-ok` `"Đã đồng bộ toàn bộ commit lên GitHub"` after push succeeds), `blockedNotice` with `"Tới Bước 2"` button when uninitialized or missing Origin, `HoldConfirmButton` `Giữ để Push`, and post-push `"Fetch lại biểu đồ GitHub"` CTA (without duplicating `ProgressTimeline`'s polite live-region announcement while pushing).

### 3.4 `GuideZone` & `TargetRepoCard`
- **`TargetRepoCard`:**
  - Strict GitHub URL validation in `resolveTargetRepoMeta`: permits only `github.com` host (HTTPS or SSH) and owner/repo segments free of `.` / `..` traversal. Non-GitHub remotes display their `remoteUrl` text cleanly without rendering `Mở trên GitHub ↗` and resolve `visibility: 'unknown'`.
  - Local path renders `<span className="repo-path-parent">{repoParentPath}</span><span className="repo-path-leaf">{repoLeafName}</span>` so single-line ellipsis truncates middle/parent folders first while keeping the target folder name readable.
- **`GuideZone`:**
  - Desktop (`>= 1120px`): `<aside className="guide-sidebar">` containing `StageTransition`-wrapped `Bước {id}/5` guide copy on top and persistent `<TargetRepoCard>` below.
  - Narrow (`< 1120px`): `<dialog className="app-dialog guide-drawer">` with `Đóng` button; invoking `onFocusRepoStep` from inside `TargetRepoCard` closes the modal `<dialog>` cleanly before focusing Step 2.

---

## 4. Motion & Accessibility Invariants

1. **Motion Engine:** `<LazyMotion features={domMax} strict>` + `<MotionConfig reducedMotion="user">`; `SPRING = { type: 'spring', stiffness: 420, damping: 34, mass: 0.8 }`; `STAGE_EASE = [0.22, 1, 0.36, 1]` (`0.22s`, `±24px` inside `overflow-x: clip`).
2. **Reduced Motion:**
   - Continuous decorative animations (`.is-flowing` stripe movement, `.repo-transfer[data-state="pushing"]` chevrons, one-shot success glow) live exclusively inside `@media (prefers-reduced-motion: no-preference)`.
   - Indeterminate activity spinners (`.timeline-step.is-running .timeline-node-circle::after`) slow down to `6s linear infinite` under `@media (prefers-reduced-motion: reduce)` so busy feedback remains perceptible without disorienting fast rotation.
   - `AnimatedNumber` initializes state to `value` for SSR/first paint and snaps immediately when `useReducedMotion()` is `true`.
3. **Toast Motion:** `ToastContainer` uses `AnimatePresence initial={false}` + `m.div layout`, and `.toast`'s legacy CSS `transition` / `@starting-style` rules in `github-dark.css` are removed so CSS never fights inline FLIP transforms.
