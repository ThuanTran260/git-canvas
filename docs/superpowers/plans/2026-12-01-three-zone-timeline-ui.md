# Three-Zone Timeline UI & Deep-Module Studio Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Consolidate the six-region studio into three cohesive zones — **Contributor** (unified graph + paint surface), **Progress** (5-step timeline with running/flowing/failure states + step-scoped stage controls), and **Guide** (step guidance + persistent `TargetRepoCard` collapsing cleanly into a modal drawer below `1120px`) — backed by deep, testable frontend modules and crisp `motion` choreography.

**Architecture:** Extract all workflow milestones, ref-counted activity tracking, failure retention, non-yanking step selection, and cross-zone focus sequencing into one pure reducer module (`src/utils/workflow.ts`). Build cohesive step modules (`StepRepo` unifying repo path, author/email, and Origin behind shared guards; `GuideZone` hiding the desktop `<aside>` vs `< 1120px` modal `<dialog>` seam) alongside the existing components first, then switch `App.tsx` in one assembly task that retires the six legacy components and purges dead styles. Run `motion/react` under `<LazyMotion features={domMax} strict>` + `<MotionConfig reducedMotion="user">` so `layoutId` and toast `layout` projections work natively while continuous loops stay in CSS.

**Tech Stack:** React 19, TypeScript strict (`noUnusedLocals`, `noUnusedParameters`), Vite 6, `motion` (`motion/react` `^12.x`), Tauri v2 / Express (backends untouched), `node:test` + `tsx` + `react-dom/server` `renderToStaticMarkup`.

**Spec:** `docs/superpowers/specs/2026-11-30-three-zone-motion-studio-design.md`

## Global Constraints
- Do not modify `server/**`, `src-tauri/**`, or `contribution-repo/**`. Never run `git push`, `git clean -f*`, or `git reset --hard*`.
- UI copy is Vietnamese. Keep these exact button label substrings unchanged because tests match them: `Tạo Empty Commits`, `Giữ để Undo`, `Tải lại trạng thái`, `Giữ để Push`, `Gắn Repo này`, `Khởi tạo Repo mới`, `Lưu khung giờ`, `Lưu Origin`, `Thử lại`.
- Preserve every audit guard across all zones: `isStatusUnconfirmed`, `recoverFailedMutation` (staying busy until reload settles), `isAuthorSaveDisabled` AND `isRepoPathUnbound` (blocking **both** Author save and Origin save when `repoPath` input differs from bound `config.repoPath`), `configLoaded` save locks, `> 500` large-batch confirm, `HoldConfirmButton` for Push/Undo/clear draft, RAM-only PAT, zero `localStorage`/`sessionStorage`.
- Use `motion/react` strictly through `<LazyMotion features={domMax} strict>` and `m.*` components (never import `motion.div` / `motion.span`). Remove `.toast` CSS `transition` and `@starting-style` in `github-dark.css` when `ToastContainer` adopts `m.div layout`.
- Every looping stripe/chevron or glow CSS animation lives inside `@media (prefers-reduced-motion: no-preference)`; running spinners slow down to `6s` under `@media (prefers-reduced-motion: reduce)`. Push success glows once (`1` iteration, WCAG 2.3.1).
- Never wrap `.day-cell` heatmap buttons in `m.*`.
- New styles live in `src/styles/studio.css`, imported in `src/main.tsx` immediately after `github-dark.css`. Set `overflow-x: clip` on `StageTransition` containers so `±24px` slides never trigger horizontal scrollbar flicker.
- Each task ends green: `npm run typecheck` reports `0` errors and `npm test` reports `0` failures. Baseline before work: `231` pass, `1` skipped.

## Review Focus
1. **Passive edits must never yank the active stage:** Painting cells on the graph in Step 3 (`plannedCommitTotal: 0 -> 3`), changing the year in Step 1 (`2025 -> 2024`), or typing in Step 2 must keep `selectedStepId` on the current step until the user clicks a step CTA/node or `execute` completes (`4 -> 5`) — pinned in Task 1 (`workflowSessionReducer` tests).
2. **Concurrent background sync must not erase an operation failure, and Step 4 schedule save must spin Step 4 (not Step 2):** `activityEnd('repo', false)` while `sync` is still active keeps `failedStepId === 2`; `'schedule'` maps to Step 4 — pinned in Task 1 (`workflowSessionReducer` & `activityStep` tests).
3. **`Origin` save while typing an unbound `repoPath` in Step 2 must be blocked:** Typing `C:\OtherRepo` without clicking `Gắn Repo này` disables `Lưu Origin` with an inline hint and displays `reposError` when `gh` repo loading fails — pinned in Task 5 (`StepRepo` tests).
4. **Non-GitHub remotes, path-traversal labels (`octo/..`), and evil hosts (`evil-github.com`) must never produce a GitHub link:** `resolveTargetRepoMeta` validates exact `github.com` host and safe owner/repo segments, while `TargetRepoCard` still displays the raw non-GitHub `remoteUrl` instead of falsely claiming `Chưa gắn Origin` — pinned in Task 1 & Task 4 tests.
5. **Narrow viewport (`< 1120px`, `960×680`) safety & modal drawer dismissal:** `StepCommits` shows a compact 1-line jump-to-Step-2 warning when `!repoReady || emailWarning`, and clicking `"Đổi"` or `"Cài đặt ở Bước 2 →"` inside `GuideZone`'s modal `<dialog>` closes the drawer before focusing Step 2's target input — pinned in Task 4, Task 6, and Task 8 browser check.

---

## File Structure

- `src/utils/emailMatch.ts` (Create): Pure `evaluateEmailMatch` extracted from `SettingsDrawer.tsx`.
- `src/utils/workflow.ts` (Create): Deep workflow module (`computeWorkflowState`, `workflowSessionReducer` + selectors, ` nodeVisual`, `connectorVisual`, `resolveTargetRepoMeta`).
- `src/utils/useMediaQuery.ts` (Create): SSR- & stub-window-safe `useSyncExternalStore` media query hook.
- `src/components/MotionPrimitives.tsx` (Create): `MotionProvider` (`LazyMotion(domMax)` strict + `MotionConfig`), `SPRING`, `STAGE_EASE`, `AnimatedNumber`, `StageTransition`.
- `src/components/ProgressTimeline.tsx` (Create): 5-step accessible timeline rail with `layoutId="progress-active-ring"`, flowing connectors, running spinner, failure state, and polite status line.
- `src/components/TargetRepoCard.tsx` (Create): Persistent `REPO ĐÍCH` card with leaf-preserving path truncation, transfer indicator, GitHub visibility badge, safe external link, `AnimatedNumber` counters, and Private repo reminder.
- `src/components/GuideZone.tsx` (Create): Deep responsive module rendering sticky `<aside>` (`>= 1120px`) or modal `<dialog>` drawer (`< 1120px`) with automatic close-on-jump and close-on-widen.
- `src/components/steps/StepSync.tsx` (Create): Step 1 inline sync form (`h2`, segmented `role="group"` source switcher, RAM-only PAT warning, year select, `"Tiếp sang Bước 2 →"`).
- `src/components/steps/StepRepo.tsx` (Create): Deep Step 2 module unifying Repo Path, Author/Email, and GitHub Origin editor with shared `repoPathUnbound`/`configLoaded` guards and `focusRequest` ref handling.
- `src/components/steps/ScheduleSettings.tsx` (Create): Collapsible `<details>` commit window & message template form for Step 4.
- `src/components/steps/StepPaint.tsx` (Create): Step 3 draft summary, `lockUnverified` notice, Auto-fill trigger, and `"Tới Bước 4 →"` CTA.
- `src/components/steps/StepCommits.tsx` (Create): Step 4 dry-run preview, local commit execution, hold-to-undo, compact narrow-safe repo/email blocker link, and `<ScheduleSettings>`.
- `src/components/steps/StepPush.tsx` (Create): Step 5 4-item readiness checklist (including post-push green state), `HoldConfirmButton` push, and post-push re-sync CTA.
- `src/components/SlimHeader.tsx` (Create): ~36px brand strip with auth chip and `< 1120px` Guide drawer trigger chip.
- `src/components/ProgressWorkspace.tsx` (Create): Hosts `ProgressTimeline` + `StageTransition` with keyboard focus management across stage transitions.
- `src/styles/studio.css` (Create): 3-zone grid, timeline, target repo card, guide drawer, and stage styles.
- `tests/workflowMeta.test.ts` (Create): Unit tests for `workflow.ts` and `emailMatch.ts`.
- `tests/studioUi.test.ts` (Create): Static markup & tree-interaction tests for `MotionPrimitives`, `ProgressTimeline`, `TargetRepoCard`, `GuideZone`, `StepSync`..`StepPush`, and `App`.
- **Modify:** `package.json`, `src/main.tsx`, `src/components/Icons.tsx`, `src/components/ToastContainer.tsx`, `src/App.tsx`, `src/styles/github-dark.css`, `tests/uiDraft.test.ts`.
- **Delete in Task 7 (`git rm`):** `src/components/AccountBar.tsx`, `src/components/SettingsDrawer.tsx`, `src/components/WorkflowStepper.tsx`, `src/components/StepGuidePanel.tsx`, `src/components/RepoStatusPanel.tsx`, `src/components/CommitPreviewPanel.tsx`.

---

### Task 1: Deep Workflow Session Reducer, Target Repo Metadata & Email Match Module

**Files:**
- Create: `src/utils/emailMatch.ts`, `src/utils/workflow.ts`, `tests/workflowMeta.test.ts`
- Modify: `src/components/SettingsDrawer.tsx` (replace `evaluateEmailMatch` body with `export { evaluateEmailMatch } from '../utils/emailMatch';`), `src/App.tsx` (import `evaluateEmailMatch` from `./utils/emailMatch` and replace the old 98-line workflow `useMemo` with `computeWorkflowState`, mapping `steps` -> `workflowSteps` and `computedNextStepId` -> `activeStepId` temporarily until Task 7)

**Interfaces (Produces):**
```ts
// src/utils/emailMatch.ts
export function evaluateEmailMatch(
  authorEmail: string,
  account: GitHubAccountStatus | null
): EmailMatchEvaluation;

// src/utils/workflow.ts
export type ActivityKind = 'sync' | 'repo' | 'schedule' | 'preview' | 'execute' | 'undo' | 'push';
export const ACTIVITY_LABELS: Record<ActivityKind, string>;
// sync: 'Đang tải biểu đồ GitHub…'
// repo: 'Đang cập nhật repo…'
// schedule: 'Đang lưu khung giờ & mẫu message…'
// preview: 'Đang tạo bản xem trước…'
// execute: 'Đang tạo commit cục bộ…'
// undo: 'Đang hoàn tác đợt commit…'
// push: 'Đang push lên GitHub…'

export function activityStep(kind: ActivityKind): WorkflowStepId;
// sync -> 1; repo -> 2; schedule | preview | execute | undo -> 4; push -> 5

export function stepDirection(prev: WorkflowStepId, next: WorkflowStepId): 1 | -1; // next >= prev ? 1 : -1

export type RepoFocusTarget = 'repo' | 'origin';
export interface RepoFocusRequest {
  target: RepoFocusTarget;
  seq: number;
}

export interface WorkflowSessionState {
  selectedStepId: WorkflowStepId;
  startupApplied: boolean;
  userSelected: boolean;
  direction: 1 | -1;
  activeCounts: Partial<Record<ActivityKind, number>>;
  failedStepId: WorkflowStepId | null;
  repoFocus: RepoFocusRequest | null;
}

export type WorkflowSessionAction =
  | { type: 'settleStartup'; computedNextStepId: WorkflowStepId }
  | { type: 'selectStep'; stepId: WorkflowStepId }
  | { type: 'focusRepoStep'; target: RepoFocusTarget }
  | { type: 'advanceAfterExecute' }
  | { type: 'activityStart'; kind: ActivityKind }
  | { type: 'activityEnd'; kind: ActivityKind; ok: boolean };

export function createInitialWorkflowSession(initialStepId?: WorkflowStepId): WorkflowSessionState;
export function workflowSessionReducer(
  state: WorkflowSessionState,
  action: WorkflowSessionAction
): WorkflowSessionState;

export function runningActivityOf(state: WorkflowSessionState): ActivityKind | null;
// Precedence: 'push' > 'execute' > 'undo' > 'preview' > 'repo' > 'schedule' > 'sync' > null
export function isRepoBusyOf(state: WorkflowSessionState): boolean;
// True when any of 'repo' | 'schedule' | 'preview' | 'execute' | 'undo' | 'push' has count > 0
export function isPushingOf(state: WorkflowSessionState): boolean;
export function isSyncingOf(state: WorkflowSessionState): boolean;

export interface WorkflowInput {
  matchedSync: { username: string; totalContributions: number } | null;
  repoStatus: RepoStatus | null;
  repoReady: boolean;
  isRepoHealthy: boolean;
  accountAuthenticated: boolean;
  plannedCommitTotal: number;
  preview: PreviewResponse | null;
  lastCreatedBatch: BatchRecord | null;
}
export function computeWorkflowState(input: WorkflowInput): {
  steps: WorkflowStep[];
  computedNextStepId: WorkflowStepId;
};

export type NodeVisual = 'done' | 'current' | 'upcoming' | 'running' | 'failed';
export function nodeVisual(
  step: WorkflowStep,
  running: ActivityKind | null,
  failedStepId: WorkflowStepId | null
): NodeVisual;

export type ConnectorVisual = 'empty' | 'filled' | 'flowing';
export function connectorVisual(
  from: WorkflowStep,
  to: WorkflowStep,
  running: ActivityKind | null
): ConnectorVisual;

export interface TargetRepoMeta {
  visibility: 'private' | 'public' | 'unknown';
  githubWebUrl: string | null;
  displayRemote: string | null;
  repoParentPath: string | null;
  repoLeafName: string | null;
}
export function resolveTargetRepoMeta(
  status: RepoStatus | null,
  repos: GitHubRepoSummary[]
): TargetRepoMeta;
```

Key implementation rules:
- `computeWorkflowState`:
  - `step2Done = Boolean(repoReady && (isRepoHealthy || !accountAuthenticated) && repoStatus?.remoteUrl)`.
  - Step 2 title: `'Repo đích'`; not-done subtitle: `'Repo rỗng, email & GitHub'`.
  - Step 5 not-done zero-ahead subtitle: `'Giữ để Push'`.
- `workflowSessionReducer`:
  - `settleStartup`: if `state.startupApplied || state.userSelected`, returns `state` unchanged; otherwise sets `startupApplied: true`, `selectedStepId: action.computedNextStepId`, `direction: stepDirection(state.selectedStepId, action.computedNextStepId)`.
  - `advanceAfterExecute`: if `state.selectedStepId === 4`, sets `selectedStepId: 5, direction: 1`; otherwise leaves `selectedStepId` unchanged.
  - `focusRepoStep`: sets `selectedStepId: 2`, `userSelected: true`, `direction: stepDirection(state.selectedStepId, 2)`, and `repoFocus: { target: action.target, seq: (state.repoFocus?.seq ?? 0) + 1 }`.
  - `activityStart`: increments `activeCounts[kind]` and clears `failedStepId: null`.
  - `activityEnd`: decrements `activeCounts[kind]` (removing key at `<= 0`) and, when `!action.ok`, sets `failedStepId: activityStep(action.kind)`.
- `resolveTargetRepoMeta`:
  - Parse `status?.remoteUrl` strictly against GitHub HTTPS (`/^https:\/\/github\.com\/([A-Za-z0-9_.-]+)\/([A-Za-z0-9_.-]+?)(?:\.git)?\/?$/i`) or GitHub SSH (`/^(?:git@github\.com:|ssh:\/\/git@github\.com\/)([A-Za-z0-9_.-]+)\/([A-Za-z0-9_.-]+?)(?:\.git)?\/?$/i`). Reject `.` / `..` or `..` substrings in owner/repo. Only when valid, set `githubWebUrl = 'https://github.com/' + owner + '/' + repo` and `displayRemote = owner + '/' + repo`.
  - When `status?.remoteUrl` is non-empty but non-GitHub (e.g. GitLab or SSH alias), `githubWebUrl` is `null` and `displayRemote` is `status.remoteUrl` (never `null`).
  - Split `status?.repoPath` into `repoParentPath` (including trailing separator, e.g. `'E:\\ContributionFiller\\'`) and `repoLeafName` (`'contribution-repo'`).

- [ ] **Step 1: Write failing tests in `tests/workflowMeta.test.ts`**
  - `computeWorkflowState`: requires Origin before Step 2 is `'done'`; keeps Step 3 `'done'` while Step 2 is still `'current'` when `remoteUrl` is null and `plannedCommitTotal > 0`; reaches `computedNextStepId === 5` when commits were created (`aheadCount > 0`), draft is `0`, `remoteUrl` is set, and synced.
  - `workflowSessionReducer` *(Review Focus #1 & #2)*:
    - `'settleStartup lands once on computed step and ignores subsequent passive changes'`: initial `1` -> `settleStartup(3)` moves to `3`, then `settleStartup(4)` (simulating painting a cell) stays on `3`.
    - `'skips settleStartup if the user already clicked a step'`: `selectStep(2)` then `settleStartup(3)` stays on `2`.
    - `'advanceAfterExecute moves stage 4 to 5 with forward direction'`.
    - `'focusRepoStep jumps to step 2 with backward direction from step 5 and increments focus seq'`.
    - `'preserves step 2 failure even while a background sync remains active'`: `activityStart('sync')` -> `activityStart('repo')` -> `activityEnd('repo', false)` -> `failedStepId === 2` AND `runningActivityOf(s) === 'sync'`; next `activityStart('repo')` clears `failedStepId` to `null`.
    - `'maps schedule saves to step 4 and keeps isRepoBusyOf true across repo/push ops but false for sync-only'`.
  - `nodeVisual` & `connectorVisual`: running overrides failed on the same step; `connectorVisual(done4, upcoming5, 'push') === 'flowing'`; `connectorVisual(done1, current2, null) === 'filled'`.
  - `resolveTargetRepoMeta` *(Review Focus #4)*:
    - HTTPS GitHub + matching private repo -> `{ visibility: 'private', githubWebUrl: 'https://github.com/octo/repo', displayRemote: 'octo/repo' }`.
    - SSH GitHub `git@github.com:octo_dev/my.repo.git` with empty repos -> `{ visibility: 'unknown', githubWebUrl: 'https://github.com/octo_dev/my.repo', displayRemote: 'octo_dev/my.repo' }`.
    - Non-GitHub `git@gitlab.com:octo/repo.git` -> `{ visibility: 'unknown', githubWebUrl: null, displayRemote: 'git@gitlab.com:octo/repo.git' }`.
    - Adversarial `https://evil-github.com/octo/repo.git` and label `octo/..` -> `githubWebUrl === null`.
    - Splits Windows path `E:\\Folder\\contribution-repo` into `repoParentPath: 'E:\\Folder\\'` and `repoLeafName: 'contribution-repo'`.
  - `evaluateEmailMatch`: case-insensitive & trimmed verified/noreply match.
- [ ] **Step 2:** Run `npx tsx --test tests/workflowMeta.test.ts` -> Expected: FAIL (`Cannot find module`).
- [ ] **Step 3:** Implement `src/utils/emailMatch.ts` and `src/utils/workflow.ts`; update `SettingsDrawer.tsx` and `App.tsx` imports/memo.
- [ ] **Step 4:** Run `npx tsx --test tests/workflowMeta.test.ts` -> PASS; `npm run typecheck` -> 0 errors; `npm test` -> 0 failures.
- [ ] **Step 5:** Commit `git add src/utils/emailMatch.ts src/utils/workflow.ts src/components/SettingsDrawer.tsx src/App.tsx tests/workflowMeta.test.ts && git commit -m "refactor(ui): add deep workflow session reducer and target repo meta"`

---

### Task 2: Motion Foundation (`domMax` Strict) & Spring Toasts

**Files:**
- Modify: `package.json`, `package-lock.json`, `src/main.tsx`, `src/components/ToastContainer.tsx`, `src/styles/github-dark.css`
- Create: `src/components/MotionPrimitives.tsx`, `tests/studioUi.test.ts`

**Interfaces (Produces):**
```ts
// src/components/MotionPrimitives.tsx
export function MotionProvider(props: { children: ReactNode }): JSX.Element;
// <LazyMotion features={domMax} strict><MotionConfig reducedMotion="user">{children}</MotionConfig></LazyMotion>
export const SPRING: { readonly type: 'spring'; readonly stiffness: 420; readonly damping: 34; readonly mass: 0.8 };
export const STAGE_EASE: readonly [0.22, 1, 0.36, 1];
export function AnimatedNumber(props: { value: number; className?: string }): JSX.Element;
// Initializes React state to `value` so SSR/first paint renders exact integer; tweens 0.35s easeOut via useMotionValue + animate (Math.round); snaps immediately when useReducedMotion(); cleans up controls on change/unmount.
export function StageTransition(props: {
  stepKey: string | number;
  direction: 1 | -1;
  className?: string;
  children: ReactNode;
}): JSX.Element;
// <div className="stage-transition-viewport"> (overflow-x: clip) wrapping <AnimatePresence mode="wait" initial={false} custom={direction}> + <m.div key={stepKey} ...>
```

- [ ] **Step 1:** Run `npm install motion`. Verify `motion/react` exports `LazyMotion`, `domMax`, `MotionConfig`, `m`, `AnimatePresence`, `useReducedMotion`, `useMotionValue`, `animate` and peer-supports React 19.
- [ ] **Step 2: Write failing tests in `tests/studioUi.test.ts`**
  - `'AnimatedNumber renders its exact integer value on first paint'`: `renderToStaticMarkup` inside `MotionProvider` with `{ value: 42 }` matches `/>42</`.
  - `'StageTransition renders active stage content immediately without opacity:0 on initial mount'`: `renderToStaticMarkup` contains `'Bước 2 nội dung'` and does not contain `opacity:0`.
  - `'ToastContainer renders inside MotionProvider and preserves role="alert" on error toasts'`.
- [ ] **Step 3:** Run `npx tsx --test tests/studioUi.test.ts` -> Expected: FAIL. Implement `MotionPrimitives.tsx`, wrap `<App />` in `<MotionProvider>` inside `ErrorBoundary` in `src/main.tsx`, update `ToastContainer.tsx` to wrap `visibleToasts` in `<AnimatePresence initial={false}>` with `<m.div layout initial={{ opacity: 0, y: 8, scale: 0.98 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, y: -4 }} transition={SPRING} ...>`, and **remove** conflicting `transition: opacity ..., transform ...` and `@starting-style` rules on `.toast` in `src/styles/github-dark.css`.
- [ ] **Step 4:** Run `npx tsx --test tests/studioUi.test.ts tests/autofill.test.ts` -> PASS; `npm run typecheck` -> 0 errors; `npm test` -> 0 failures.
- [ ] **Step 5:** Commit `git add package.json package-lock.json src/main.tsx src/components/MotionPrimitives.tsx src/components/ToastContainer.tsx src/styles/github-dark.css tests/studioUi.test.ts && git commit -m "feat(ui): add domMax motion primitives and spring toasts"`

---

### Task 3: Interactive 5-Step `ProgressTimeline` with Running, Flowing & Failure States

**Files:**
- Create: `src/components/ProgressTimeline.tsx`, `src/styles/studio.css`
- Modify: `src/components/Icons.tsx` (add `CommitIcon`: 16×16 git-commit circle + horizontal arms using `IconShell`), `src/main.tsx` (import `./styles/studio.css` after `./styles/github-dark.css`), `tests/studioUi.test.ts`

**Interfaces:**
- Consumes: `nodeVisual`, `connectorVisual`, `ACTIVITY_LABELS`, `ActivityKind` (Task 1); `SPRING` (Task 2).
- Produces:
```ts
export interface ProgressTimelineProps {
  steps: WorkflowStep[];
  selectedStepId: WorkflowStepId;
  runningActivity: ActivityKind | null;
  failedStepId: WorkflowStepId | null;
  onSelectStep: (id: WorkflowStepId) => void;
}
export function ProgressTimeline(props: ProgressTimelineProps): JSX.Element;
```

Markup & CSS contract:
- `<nav className="progress-timeline" aria-label="Tiến trình 5 bước">` -> `<ol className="timeline-track">`.
- Each `<li className="timeline-step is-{NodeVisual}">` renders (for index > 0) `<span className="timeline-connector is-{ConnectorVisual}" aria-hidden="true"><span className="timeline-connector-fill" /></span>` followed by `<button type="button" className="timeline-node" aria-current={isSelected ? 'step' : undefined} aria-label="Bước {id}: {title} ({stateLabel})">`.
- Inside `.timeline-node`:
  - `<span className="timeline-node-circle">` (36×36px circle) holding the icon (`done` -> `CheckIcon`, `failed` -> `ErrorIcon`, else `1: SyncIcon`, `2: FolderIcon`, `3: SparklesIcon`, `4: CommitIcon`, `5: PushIcon`) AND, when selected, `<m.span layoutId="progress-active-ring" className="timeline-active-ring" transition={SPRING} aria-hidden="true" />`.
  - `<span className="timeline-label">{step.title}</span>` and optional `<span className="timeline-badge">{step.badge}</span>`.
- `stateLabel`: `done` `'đã xong'`, `current` `'đang chờ bạn'`, `upcoming` `'chưa tới'`, `running` `'đang chạy'`, `failed` `'lỗi'`.
- Below `<ol>`: `<p className="timeline-status" role="status" aria-live="polite">{runningActivity ? ACTIVITY_LABELS[runningActivity] : ''}</p>`.
- In `studio.css`: `.stage-transition-viewport { overflow-x: clip; }`; `.is-flowing .timeline-connector-fill` animated stripe inside `@media (prefers-reduced-motion: no-preference)`; `.timeline-step.is-running .timeline-node-circle::after` spinner rotating `0.9s linear infinite` under `no-preference` and slowed to `6s linear infinite` under `@media (prefers-reduced-motion: reduce)`.

- [ ] **Step 1: Write failing tests in `tests/studioUi.test.ts`**
  - `'puts aria-current="step" on the selected node only'`.
  - `'shows the running node and flowing connector while viewing another step'` (`runningActivity: 'push'`, `selectedStepId: 1` -> step 5 `is-running`, connector `is-flowing`, status line `'Đang push lên GitHub…'`).
  - `'marks the failed node with ErrorIcon and (lỗi) label'` (`failedStepId: 4`).
  - `'fills connectors after completed steps'`.
- [ ] **Step 2:** Run `npx tsx --test tests/studioUi.test.ts` -> FAIL.
- [ ] **Step 3:** Implement `CommitIcon`, `ProgressTimeline.tsx`, and `studio.css` timeline + viewport rules; import `studio.css` in `src/main.tsx`.
- [ ] **Step 4:** Tests PASS; `npm run typecheck` -> 0 errors; `npm test` -> 0 failures.
- [ ] **Step 5:** Commit `git add src/components/Icons.tsx src/components/ProgressTimeline.tsx src/styles/studio.css src/main.tsx tests/studioUi.test.ts && git commit -m "feat(ui): add progress timeline with running, flowing and failure states"`

---

### Task 4: `TargetRepoCard` & Unified Responsive `GuideZone`

**Files:**
- Create: `src/utils/useMediaQuery.ts`, `src/components/TargetRepoCard.tsx`, `src/components/GuideZone.tsx`
- Modify: `src/styles/studio.css`, `tests/studioUi.test.ts`

**Interfaces:**
```ts
// src/utils/useMediaQuery.ts
export function useMediaQuery(query: string, serverDefault?: boolean /* default true */): boolean;
// Guard `typeof window !== 'undefined' && typeof window.matchMedia === 'function'` so SSR and stubbed window objects fall back cleanly to `serverDefault`.

// src/components/TargetRepoCard.tsx
export interface TargetRepoCardProps {
  status: RepoStatus | null;
  account: GitHubAccountStatus | null;
  repos: GitHubRepoSummary[];
  emailMatch: EmailMatchEvaluation;
  pushing: boolean;
  pushJustSucceeded: boolean;
  onFocusRepoStep: (target: RepoFocusTarget) => void;
}
export function TargetRepoCard(props: TargetRepoCardProps): JSX.Element;

// src/components/GuideZone.tsx
export const GUIDE_COPY: Record<WorkflowStepId, string>;
export interface GuideZoneProps {
  isWide: boolean;
  drawerOpen: boolean;
  onCloseDrawer: () => void;
  steps: WorkflowStep[];
  selectedStepId: WorkflowStepId;
  direction: 1 | -1;
  status: RepoStatus | null;
  account: GitHubAccountStatus | null;
  repos: GitHubRepoSummary[];
  emailMatch: EmailMatchEvaluation;
  pushing: boolean;
  pushJustSucceeded: boolean;
  onFocusRepoStep: (target: RepoFocusTarget) => void;
}
export function GuideZone(props: GuideZoneProps): JSX.Element;
```

Key implementation rules:
- `TargetRepoCard`:
  - Empty (`!status?.isGitRepo`): text `'Chưa chọn repo đích (hoặc chưa git init)'` + button `'Cài đặt ở Bước 2 →'` calling `onFocusRepoStep('repo')`.
  - Configured (`status.isGitRepo`):
    - Local row: `FolderIcon`, leaf-preserving path `<span className="repo-path-display" title={status.repoPath}><span className="repo-path-parent">{meta.repoParentPath}</span><span className="repo-path-leaf">{meta.repoLeafName}</span></span>` + `nhánh {branch}` (or `DETACHED` warning badge).
    - Transfer row: `<div className="repo-transfer" data-state={pushing ? 'pushing' : pushJustSucceeded ? 'success' : 'idle'}>↓ push</div>`.
    - Remote row: renders `meta.displayRemote` (`owner/repo` for GitHub, or raw `remoteUrl` for non-GitHub), or `'Chưa gắn Origin'` only when `!meta.displayRemote`. Shows `Private`/`Public` badge when `meta.visibility !== 'unknown'`.
    - Actions: `<a className="btn btn-sm" href={meta.githubWebUrl} target="_blank" rel="noopener noreferrer">Mở trên GitHub ↗</a>` only when `meta.githubWebUrl` is non-null, plus `<button type="button" className="btn btn-sm" onClick={() => onFocusRepoStep('origin')}>Đổi</button>`.
    - Count strip with `<AnimatedNumber>` (`totalCommitCount`, `↑aheadCount`, and conditional `↓behindCount`), email match pill, safety pill, and Private / unknown-visibility reminder banner.
- `GuideZone`:
  - Automatically calls `onCloseDrawer()` in an effect if `isWide && drawerOpen`.
  - Wraps `onFocusRepoStep` so when `!isWide && drawerOpen`, clicking `'Đổi'` or `'Cài đặt ở Bước 2 →'` closes the modal `<dialog>` (`closeTopLayer` -> `onCloseDrawer()`) and triggers `onFocusRepoStep(target)`.
  - Renders `<aside className="guide-sidebar" aria-label="Hướng dẫn và repo đích">` when `isWide`, or right-pinned `<dialog className="app-dialog guide-drawer" aria-labelledby={drawerTitleId}>` (including its own `100svh` right-sheet & `prefers-reduced-motion: reduce` rules in `studio.css`) when `!isWide`.

- [ ] **Step 1: Write failing tests in `tests/studioUi.test.ts`**
  - `'TargetRepoCard shows empty state and dispatches focusRepoStep("repo")'`.
  - `'TargetRepoCard shows owner/repo, Private badge, safe GitHub link, and private reminder'`.
  - `'TargetRepoCard displays non-GitHub remoteUrl without a GitHub link and hides visibility badge'` *(Review Focus #4)*.
  - `'TargetRepoCard keeps leaf directory name outside the truncated parent span'`.
  - `'GuideZone renders sticky aside when wide and modal dialog when narrow, closing drawer when jumping to Step 2'` *(Review Focus #5)*.
- [ ] **Step 2:** Run `npx tsx --test tests/studioUi.test.ts` -> FAIL.
- [ ] **Step 3:** Implement `useMediaQuery.ts`, `TargetRepoCard.tsx`, `GuideZone.tsx`, and `studio.css` styles.
- [ ] **Step 4:** Tests PASS; `npm run typecheck` -> 0 errors; `npm test` -> 0 failures.
- [ ] **Step 5:** Commit `git add src/utils/useMediaQuery.ts src/components/TargetRepoCard.tsx src/components/GuideZone.tsx src/styles/studio.css tests/studioUi.test.ts && git commit -m "feat(ui): add target repo card and unified responsive guide zone"`

---

### Task 5: Step Modules Part A — `StepSync`, Deep `StepRepo` & `ScheduleSettings`

Existing `AccountBar.tsx`, `SettingsDrawer.tsx`, and `RepoStatusPanel.tsx` remain untouched until Task 7.

**Files:**
- Create: `src/components/steps/StepSync.tsx`, `src/components/steps/StepRepo.tsx`, `src/components/steps/ScheduleSettings.tsx`
- Modify: `src/styles/studio.css`, `tests/studioUi.test.ts`

**Interfaces:**
```ts
// src/components/steps/StepSync.tsx
export interface StepSyncProps {
  authMode: AuthMode;
  onAuthModeChange: (mode: AuthMode) => void;
  account: GitHubAccountStatus | null;
  accountLoading: boolean;
  onRefreshAccount: () => void;
  username: string;
  onUsernameChange: (val: string) => void;
  token: string;
  onTokenChange: (val: string) => void;
  year: YearOption;
  onYearChange: (val: YearOption) => void;
  syncLoading: boolean;
  onSync: () => void;
  synced: boolean;
  onNext: () => void;
}

// src/components/steps/ScheduleSettings.tsx
export interface ScheduleSettingsProps {
  config: ToolConfig;
  configLoaded: boolean;
  busy: boolean;
  onSaveConfig: (next: Partial<ToolConfig>) => Promise<void>;
}

// src/components/steps/StepRepo.tsx
export interface StepRepoProps {
  config: ToolConfig;
  configLoaded: boolean;
  onRetryLoad: () => void;
  status: RepoStatus | null;
  account: GitHubAccountStatus | null;
  repos: GitHubRepoSummary[];
  reposLoading: boolean;
  reposError: string | null;
  busy: boolean;
  step2Done: boolean;
  focusRequest: RepoFocusRequest | null;
  onSaveConfig: (next: Partial<ToolConfig>) => Promise<void>;
  onInitRepo: (repoPath: string) => Promise<void>;
  onUpdateAuthor: (name: string, email: string) => Promise<void>;
  onSetRemoteOrigin: (remoteUrl: string) => Promise<void>;
  onRefreshRepos: () => void;
  onNext: () => void;
}
```

Key implementation rules:
- `StepSync`: starts with `<h2 className="stage-title" tabIndex={-1}>Bước 1 — Đồng bộ GitHub</h2>`; `<div className="segmented-control" role="group" aria-label="Nguồn dữ liệu GitHub">` with 3 `aria-pressed` buttons (`gh Keyring` disabled when not authenticated, `Public`, `PAT (RAM)`) + `Làm mới gh`; PAT mode shows `'Token chỉ giữ trong RAM của phiên này, không lưu xuống đĩa.'`; year `<select>` + `Fetch GitHub`; when `synced`, renders `'Tiếp sang Bước 2 →'`.
- `StepRepo` *(Review Focus #3)*:
  - Starts with `<h2 className="stage-title" tabIndex={-1}>Bước 2 — Repo đích & Email</h2>`.
  - Integrates Repo Target, Author/Email Match, AND `<h3>Repo GitHub (Origin)</h3>` inside one cohesive module.
  - Origin URL draft uses `formValue(remoteDraft, status?.remoteUrl ?? '')` and resets `remoteDraft` + `originError` when `config.repoPath` changes or when binding a new repo.
  - When `status?.remoteUrl` is set and `!editingOrigin`, shows current Origin + `'Đổi Origin'` button; when `!status?.remoteUrl` or `editingOrigin`, renders the Origin form (`gh` repo quick-pick `<select>`, `'Tải lại DS repo'`, `reposError` alert when non-null, URL input, and `'Lưu Origin'`).
  - **Shared guard:** `originSaveDisabled = busy || !configLoaded || !status?.isGitRepo || repoPathUnbound || !remoteUrlValue.trim()`. When `repoPathUnbound` is true, shows inline hint `'Đường dẫn repo đang sửa chưa được gắn — bấm “Gắn Repo này” trước khi lưu Author hoặc Origin.'`
  - Handles `focusRequest` via `useEffect` on `focusRequest?.seq`: if `target === 'origin'`, sets `editingOrigin(true)` and focuses `originInputRef.current`; if `target === 'repo'`, focuses `repoPathInputRef.current`.
  - When `step2Done` is true, renders `'Tiếp sang Bước 3: Tô biểu đồ →'` calling `onNext`.
- `ScheduleSettings`: collapsible `<details className="drawer-details schedule-settings-details">` preserving `validateSchedule` and `'Lưu khung giờ & message'`.

- [ ] **Step 1: Write failing tests in `tests/studioUi.test.ts`**
  - `'StepRepo locks repo bind, author save, and origin save until configLoaded and blocks origin save when repoPath is unbound'` *(Review Focus #3)*.
  - `'StepRepo surfaces reposError inside the Origin section and expands Origin editor on focusRequest("origin")'` *(Review Focus #3)*.
  - `'ScheduleSettings locks Lưu khung giờ until configLoaded is true'`.
  - `'StepSync wraps source buttons in role="group", disables gh Keyring when unauthenticated, and isolates PAT input to PAT mode'`.
- [ ] **Step 2:** Run `npx tsx --test tests/studioUi.test.ts` -> FAIL.
- [ ] **Step 3:** Implement `StepSync.tsx`, `StepRepo.tsx`, `ScheduleSettings.tsx`, and `studio.css` stage form rules.
- [ ] **Step 4:** Tests PASS; `npm run typecheck` -> 0 errors; `npm test` -> 0 failures.
- [ ] **Step 5:** Commit `git add src/components/steps/StepSync.tsx src/components/steps/StepRepo.tsx src/components/steps/ScheduleSettings.tsx src/styles/studio.css tests/studioUi.test.ts && git commit -m "feat(ui): add cohesive step modules for sync, repo+origin and schedule"`

---

### Task 6: Step Modules Part B — `StepPaint`, `StepCommits` & `StepPush`

**Files:**
- Create: `src/components/steps/StepPaint.tsx`, `src/components/steps/StepCommits.tsx`, `src/components/steps/StepPush.tsx`
- Modify: `src/styles/studio.css`, `tests/studioUi.test.ts`

**Interfaces:**
```ts
// src/components/steps/StepPaint.tsx
export interface StepPaintProps {
  plannedCommitTotal: number;
  plannedDayCount: number;
  lockUnverified: boolean;
  busy: boolean;
  onOpenAutoFill: () => void;
  onContinue: () => void;
}

// src/components/steps/StepCommits.tsx
export interface StepCommitsProps {
  plannedDayCount: number;
  plannedCommitTotal: number;
  preview: PreviewResponse | null;
  status: RepoStatus | null;
  lastCreatedBatch: BatchRecord | null;
  busy: boolean;
  emailWarning: string | null;
  statusUnconfirmed: boolean;
  config: ToolConfig;
  configLoaded: boolean;
  onNotify: (toast: Omit<ToastItem, 'id'>) => void;
  onGeneratePreview: () => Promise<void>;
  onExecute: (confirmLargeBatch: boolean) => Promise<void>;
  onUndoLastBatch: () => Promise<void>;
  onReloadStatus: () => Promise<void>;
  onSaveConfig: (next: Partial<ToolConfig>) => Promise<void>;
  onGoToRepoStep: (target: RepoFocusTarget) => void;
}

// src/components/steps/StepPush.tsx
export interface StepPushProps {
  status: RepoStatus | null;
  busy: boolean;
  pushing: boolean;
  pushJustSucceeded: boolean;
  syncLoading: boolean;
  onPushRepo: () => Promise<void>;
  onFetchGraph: () => void;
  onGoToRepoStep: (target: RepoFocusTarget) => void;
}
```

Key implementation rules:
- `StepPaint`: `<h2 className="stage-title" tabIndex={-1}>Bước 3 — Tô & Auto-fill</h2>`; draft summary (`'{X} commit trên {Y} ngày'` or `'Chưa có ô nào được tô — kéo trên biểu đồ phía trên.'`); `lockUnverified` warning; `'Auto-fill ô trống…'` and `'Tới Bước 4: Xem trước & Tạo commit →'` (disabled when `plannedCommitTotal === 0 || busy`).
- `StepCommits` *(Review Focus #5)*:
  - `<h2 className="stage-title" tabIndex={-1}>Bước 4 — Xem trước & tạo commit</h2>`.
  - Compact 1-line blocker bar when `!repoReady || emailWarning`: displays the concise reason + button `'Mở Bước 2 →'` calling `onGoToRepoStep('repo')` (guarantees `< 1120px` and keyboard users never miss an unready repo or mismatched email).
  - Execute success toast description updated to `'Đã chuyển sang Bước 5 — bạn có thể bấm Giữ để Push lên GitHub hoặc kiểm tra bằng git log.'`; cmd-box header updated to `'Có thể đẩy ở Bước 5 hoặc chạy tay:'`.
  - Preserves `statusUnconfirmed` banner (`'Tải lại trạng thái'`), `> 500` large-batch confirmation, `HoldConfirmButton` `'Giữ để Undo'`, 250-row table, and `<ScheduleSettings>` at bottom.
- `StepPush`:
  - `<h2 className="stage-title" tabIndex={-1}>Bước 5 — Push lên GitHub</h2>`.
  - `<ul className="push-checklist" role="list">` with 4 items (`is-ok` vs `is-blocked`, **all gated on `Boolean(status?.isGitRepo)`**):
    1. `Repo đã git init` (`Boolean(status?.isGitRepo && !status.isDetachedHead)`)
    2. `0 file theo dõi · working tree sạch` (`Boolean(status?.isGitRepo && status.trackedFileCount === 0 && status.isWorkingTreeClean)`)
    3. `Origin GitHub đã gắn` (`Boolean(status?.isGitRepo && status.remoteRepoLabel)`)
    4. Commit queue: `is-ok` `'Còn {aheadCount} commit chờ push'` when `aheadCount > 0 && behindCount === 0`; `is-ok` `'Đã đồng bộ toàn bộ commit lên GitHub'` when `aheadCount === 0 && behindCount === 0 && (pushJustSucceeded || (status?.hasUpstream && status.totalCommitCount > 0))`; otherwise `is-blocked`.
  - When `!status?.isGitRepo || !status.remoteRepoLabel`, `blockedNotice` renders `'Tới Bước 2'` calling `onGoToRepoStep(!status?.isGitRepo ? 'repo' : 'origin')`.
  - Keeps `HoldConfirmButton` `'Giữ để Push'` and post-push `'Fetch lại biểu đồ GitHub'` without duplicating `aria-live` pushing announcements already spoken by `ProgressTimeline`.

- [ ] **Step 1: Write failing tests in `tests/studioUi.test.ts`**
  - Port the 3 `CommitPreviewPanel` tests (`disables hold-to-undo when pushed`, `blocks execute and undo when statusUnconfirmed`, `two-line PowerShell-safe push commands`) + add `'StepCommits shows compact Mở Bước 2 → warning on email mismatch or unready repo'` *(Review Focus #5)*.
  - Port `disables Push while behind remote` + add `'StepPush marks checklist items blocked when !isGitRepo, shows Tới Bước 2 when Origin is missing, and keeps all 4 checklist items green right after push succeeds'`.
  - `'StepPaint disables continue without a draft and enables with planned commits'`.
- [ ] **Step 2:** Run `npx tsx --test tests/studioUi.test.ts` -> FAIL.
- [ ] **Step 3:** Implement `StepPaint.tsx`, `StepCommits.tsx`, `StepPush.tsx`, and `studio.css` checklist rules.
- [ ] **Step 4:** Tests PASS; `npm run typecheck` -> 0 errors; `npm test` -> 0 failures.
- [ ] **Step 5:** Commit `git add src/components/steps/StepPaint.tsx src/components/steps/StepCommits.tsx src/components/steps/StepPush.tsx src/styles/studio.css tests/studioUi.test.ts && git commit -m "feat(ui): add step modules for paint, commits and push"`

---

### Task 7: Assemble the 3-Zone Studio, Wire `App.tsx` to `workflowSessionReducer`, & Retire 6 Legacy Components

**Files:**
- Create: `src/components/SlimHeader.tsx`, `src/components/ProgressWorkspace.tsx`
- Modify: `src/App.tsx`, `src/styles/studio.css`, `tests/uiDraft.test.ts`, `tests/studioUi.test.ts`
- Delete (`git rm`): `src/components/AccountBar.tsx`, `src/components/SettingsDrawer.tsx`, `src/components/WorkflowStepper.tsx`, `src/components/StepGuidePanel.tsx`, `src/components/RepoStatusPanel.tsx`, `src/components/CommitPreviewPanel.tsx`

**Interfaces:**
```ts
// src/components/SlimHeader.tsx
export interface SlimHeaderProps {
  account: GitHubAccountStatus | null;
  authMode: AuthMode;
  guideCollapsed: boolean;
  guideDrawerOpen: boolean;
  repoChipLabel: string | null;
  aheadCount: number;
  selectedStepId: WorkflowStepId;
  onOpenGuide: () => void;
}
export function SlimHeader(props: SlimHeaderProps): JSX.Element;

// src/components/ProgressWorkspace.tsx
export interface ProgressWorkspaceProps extends ProgressTimelineProps {
  direction: 1 | -1;
  children: ReactNode;
}
export function ProgressWorkspace(props: ProgressWorkspaceProps): JSX.Element;
```

Key assembly details:
1. **Unified `.contributor-zone` (no double border, full `100cqi` width):** Wrap `<ContributionGraph>` and `<PaintToolbar>` inside `<div className="panel-card contributor-zone" role="region" aria-label="Biểu đồ và công cụ tô contribution">`, overriding inner `.contributor-zone > .graph-card` and `.contributor-zone > .paint-toolbar` borders/radii in `studio.css` to a single seamless card with a `1px solid var(--border-muted)` divider between graph and toolbar.
2. **`ProgressWorkspace` keyboard focus safety:** When `selectedStepId` changes while `document.activeElement` was inside `.progress-workspace` (and not on `.timeline-node`) or has fallen back to `document.body` after an in-stage CTA button unmounts, focus the newly mounted `.stage-title` (`tabIndex={-1}`, `preventScroll: true`) unless `focusRequest` is targeting an input in `StepRepo`.
3. **`App.tsx` deep state wiring:**
   - Replace `busy`, `pushing`, `syncLoading`, `settingsOpen`, `guideOpen`, `commitPanelRef`, `repoPanelRef`, and `handleStepAction` with `const [workflowSession, dispatchWorkflow] = useReducer(workflowSessionReducer, undefined, createInitialWorkflowSession)` and `runWithActivity(kind, fn)`.
   - Derive `repoBusy = isRepoBusyOf(workflowSession)`, `pushing = isPushingOf(workflowSession)`, `syncLoading = isSyncingOf(workflowSession)`, `runningActivity = runningActivityOf(workflowSession)`. Assign `repoBusyRef.current = repoBusy` and use `repoBusyRef.current` in `handlePaintCell`, `handleApplyAutoFill`, `handleOpenAutoFill`, and window `focus` `refreshStatus`.
   - At the end of `loadStartupData` (once startup settles without fatal config error), set `startupSettled = true`; a `useLayoutEffect([startupSettled, computedNextStepId])` dispatches `{ type: 'settleStartup', computedNextStepId }`.
   - Lazy-load `gh` repos when `(workflowSession.selectedStepId === 2 || Boolean(repoStatus?.isGitRepo)) && account?.authenticated && !reposLoadedRef.current && !reposLoading`.
   - Pass `rangeStart={grid.rangeStart}` and `rangeEnd={defaultAutoFillEnd}` to `<AutoFillModal>`.
   - Compute `repoChipLabel = repoStatus?.remoteRepoLabel ?? targetMeta.repoLeafName` for `SlimHeader`.
4. **Tests:** Remove the 3 retired component render blocks from `tests/uiDraft.test.ts` (keeping all `draft.ts` tests intact), ensure no other test imports retired files (check `tests/tauriAndIcons.test.ts` imports `formatHiDpiAvatarUrl` directly from `../src/utils/avatar.js`), and add `'App renders all three zones cleanly on first paint'` to `tests/studioUi.test.ts`.

- [ ] **Step 1:** Add `'App renders all three zones cleanly on first paint'` in `tests/studioUi.test.ts` -> FAIL.
- [ ] **Step 2:** Implement `SlimHeader.tsx`, `ProgressWorkspace.tsx`, `App.tsx`, and `.studio-3zone-grid` / `.contributor-zone` CSS; `git rm` the 6 retired component files; update `tests/uiDraft.test.ts` (and `tests/tauriAndIcons.test.ts` import path if needed).
- [ ] **Step 3:** Verify zero stale references across `src` and `tests` for `AccountBar|SettingsDrawer|WorkflowStepper|StepGuidePanel|RepoStatusPanel|CommitPreviewPanel|settingsOpen|guideOpen`.
- [ ] **Step 4:** `npm run typecheck` -> 0 errors; `npm test` -> 0 failures.
- [ ] **Step 5:** Commit `git add -A && git commit -m "feat(ui): assemble three-zone timeline studio and retire legacy panels"`

---

### Task 8: Retired CSS Purge, Security/Motion Invariants & Dual-Viewport Verification

**Files:**
- Modify: `src/styles/github-dark.css`

- [ ] **Step 1: Purge dead rules from `src/styles/github-dark.css`.** Candidate selector families: `.studio-grid`, `.studio-main-col`, `.studio-side-col`, `.account-bar*`, `.status-dot`, `.caret-glyph`, `.workflow-stepper`, `.stepper-*`, `.step-guide-*`, `.step-check*`, `.step-current-dot`, `.settings-drawer`, `.drawer-subtitle`, `.repo-conn-diagram`, `.conn-*`, `.repo-metric*`, `.repo-helper-*`, `.repo-panel-header`, `.private-contrib-tip`, `.source-trigger-btn`, `.settings-trigger-btn`, `.anchored-popover`, `.popover-*`. Verify each candidate class is unreferenced across `src/**/*.tsx` before deleting; keep shared classes still used (`.panel-card`, `.drawer-section`, `.drawer-details`, `.brand-badge`, `.app-dialog`, `.cmd-box`, `.preview-table`, `.origin-*` if reused, etc.).
- [ ] **Step 2: Run static invariant checks.**
  - Zero `localStorage` / `sessionStorage` in `src/`.
  - Zero `motion.(div|span|button|li|p|section)` in `src/` (only `m.*` inside `LazyMotion strict`).
  - Zero `day-cell` wrapped in `m.*`.
  - Every `infinite` stripe/chevron or glow animation in `studio.css` lives inside `@media (prefers-reduced-motion: no-preference)`.
  - `git -C "e:\luyentaphe\portfolio\Tool\contribution-repo" rev-list --count HEAD` equals `17` (untouched).
- [ ] **Step 3: Run full test, typecheck & build verification.**
  - `npm run typecheck` -> 0 errors.
  - `npm test` -> 0 failures (report pass count).
  - `npm run build` -> exit 0; report JS & CSS gzip sizes.
  - `cargo test --manifest-path src-tauri/Cargo.toml` -> pass.
- [ ] **Step 4: Dual-viewport live browser check.**
  - Start `npm run dev` as a daemon and delegate to the `browser` subagent at `http://127.0.0.1:5173`:
    - **`1360×900`:** Verify 3 zones (**Contributor**, **Progress**, **Guide**), `layoutId` active ring gliding across all 5 timeline nodes, directional stage & guide transitions without horizontal scrollbar flicker, painting cells on Step 3 keeps `StepPaint` mounted and updates `{X} commit trên {Y} ngày`, Step 2 protects `Lưu Origin` when path is unbound, Step 4 `<details>` schedule settings toggle cleanly, and `TargetRepoCard` stays mounted.
    - **`960×680`:** Verify `Guide` collapses into the `SlimHeader` chip, clicking the chip opens the modal `Guide` drawer, clicking `"Cài đặt ở Bước 2 →"` / `"Đổi"` inside the drawer closes the drawer and focuses Step 2, and zero horizontal page overflow or console/CSP errors occur.
- [ ] **Step 5:** Commit `git add src/styles/github-dark.css && git commit -m "chore(ui): purge retired six-region styles"` (never `git push`).
