# Three-Zone Timeline UI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the six-region studio with three zones: Contributor (graph and paint), Progress (5-step timeline with loading states plus only the selected step's controls) and Guide (step explanation plus a persistent "Repo đích" card). Transitions use smooth motion.

**Architecture:** Workflow and step state move out of `App.tsx` into pure, tested helpers in `src/utils/workflow.ts`. New step panels are copies of the existing audited components with the duplicated parts removed. They are built first, then `App.tsx` switches to them in one assembly task that deletes the old components. `motion/react` runs under `LazyMotion(domAnimation)` + `MotionConfig reducedMotion="user"`. Looping effects are CSS.

**Tech Stack:** React 19, TypeScript strict, Vite 6, `motion` (motion/react), Tauri v2 / Express (backends untouched), node:test + tsx + `react-dom/server` `renderToStaticMarkup`.

**Spec:** `docs/superpowers/specs/2026-11-30-three-zone-motion-studio-design.md` (including §9 Addendum)

## Global Constraints
- Do not modify `server/**`, `src-tauri/**`, `contribution-repo/**`. Never run `git push`, `git clean -f*` or `git reset --hard*`.
- UI copy is Vietnamese. Keep these existing button labels unchanged, because tests match them: `Tạo Empty Commits`, `Giữ để Undo`, `Tải lại trạng thái`, `Giữ để Push`, `Gắn Repo này`, `Khởi tạo Repo mới`, `Lưu khung giờ`, `Lưu Origin`, `Thử lại`.
- Preserve every audit guard: `isStatusUnconfirmed`, `recoverFailedMutation`, `isAuthorSaveDisabled`/`repoPathUnbound`, `configLoaded` save locks, large-batch confirm, `HoldConfirmButton` for Push/Undo/clear draft, RAM-only PAT, no `localStorage`/`sessionStorage`.
- `motion` only through `m.*` components inside `LazyMotion strict` (never `motion.div`). Never import `domMax`.
- Every looping or flashing CSS animation lives inside `@media (prefers-reduced-motion: no-preference)`. Push success glows once (no loop).
- No heatmap cell (`.day-cell`) is wrapped in motion.
- New styles go in `src/styles/studio.css`, imported in `src/main.tsx` right after `github-dark.css`.
- Each task ends green: `npm run typecheck` reports 0 errors and `npm test` reports 0 failures. Baseline before work: 231 pass, 1 skipped.
- Test helpers (`noop`, `asyncNoop`, `repoStatus()`, `batch()`, `account()`, `buttonTag()`, `isDisabled()`, `previewOf()`) live in `tests/uiDraft.test.ts`. New UI tests go in `tests/studioUi.test.ts`. Copy the helpers you need into the top of that file; do not export them from test files.

## Review Focus
1. The user is typing in Step 2 (repo path, author, Origin) while background state changes. The panel must not be yanked away: `followStep` moves only when the computed step advances *and* the user was on the step that completed (T1 tests).
2. An operation runs while the user views another step. The timeline must still show the running node and the flowing connector, independent of the selected step (T3 test).
3. An operation fails, then the user retries. The red node clears as soon as the next operation starts (`clearFailureOnRun`, T1 test).
4. Origin is GitLab, an SSH alias or another non-GitHub host. Expect no "Mở trên GitHub" link and visibility `unknown`. SSH GitHub (`git@github.com:octo/repo.git`) must still link (T1 tests).
5. A user with no Origin yet still paints. The computed step stays 2 (Step 2 needs Origin), but painting and selecting nodes 3/4 manually must work (T1 test on `computedNextStepId`; T9 browser check).

---

### Task 1: Workflow and email helpers

**Files:**
- Create: `src/utils/workflow.ts`, `src/utils/emailMatch.ts`, `tests/workflowMeta.test.ts`
- Modify: `src/components/SettingsDrawer.tsx` (remove the `evaluateEmailMatch` body; add `export { evaluateEmailMatch } from '../utils/emailMatch';`), `src/App.tsx` (import `evaluateEmailMatch` from `./utils/emailMatch`; replace the `useMemo` at the old lines ~835-932 with `computeWorkflowState`; keep `workflowSteps`/`activeStepId` local names mapped from the result so the rest of App is unchanged in this task)

**Interfaces (Produces):**
```ts
// src/utils/emailMatch.ts — moved verbatim from SettingsDrawer.tsx (old lines 27-91)
export function evaluateEmailMatch(authorEmail: string, account: GitHubAccountStatus | null): EmailMatchEvaluation;

// src/utils/workflow.ts
export type ActivityKind = 'sync' | 'repo' | 'preview' | 'execute' | 'undo' | 'push';
export const ACTIVITY_LABELS: Record<ActivityKind, string>; // sync 'Đang tải biểu đồ GitHub…', repo 'Đang cập nhật repo…', preview 'Đang tạo bản xem trước…', execute 'Đang tạo commit cục bộ…', undo 'Đang hoàn tác đợt commit…', push 'Đang push lên GitHub…'
export function activityStep(kind: ActivityKind): WorkflowStepId; // sync→1 repo→2 preview|execute|undo→4 push→5
export function runningActivityFrom(f: { syncLoading: boolean; pushing: boolean; busyKind: ActivityKind | null }): ActivityKind | null; // precedence push > busyKind > sync > null
export function clearFailureOnRun(failed: WorkflowStepId | null, running: ActivityKind | null): WorkflowStepId | null; // running !== null → null, else failed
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
export function computeWorkflowState(input: WorkflowInput): { steps: WorkflowStep[]; computedNextStepId: WorkflowStepId };
export function followStep(prevComputed: WorkflowStepId, nextComputed: WorkflowStepId, selected: WorkflowStepId | null): WorkflowStepId | null;
export function stepDirection(prev: WorkflowStepId, next: WorkflowStepId): 1 | -1; // next >= prev ? 1 : -1
export type NodeVisual = 'done' | 'current' | 'upcoming' | 'running' | 'failed';
export function nodeVisual(step: WorkflowStep, running: ActivityKind | null, failedStepId: WorkflowStepId | null): NodeVisual; // running step → 'running'; else failed → 'failed'; else step.state
export type ConnectorVisual = 'empty' | 'filled' | 'flowing';
export function connectorVisual(from: WorkflowStep, to: WorkflowStep, running: ActivityKind | null): ConnectorVisual; // running && activityStep(running)===to.id → 'flowing'; from.state==='done' → 'filled'; else 'empty'
export interface TargetRepoMeta { visibility: 'private' | 'public' | 'unknown'; githubWebUrl: string | null }
export function resolveTargetRepoMeta(status: RepoStatus | null, repos: GitHubRepoSummary[]): TargetRepoMeta;
```
- `computeWorkflowState` copies the existing App logic with these changes:
  - `step2Done = repoReady && (isRepoHealthy || !accountAuthenticated) && Boolean(repoStatus?.remoteUrl)`.
  - Step 2 title becomes `'Repo đích'`; its not-done subtitle becomes `'Repo rỗng, email & GitHub'`.
  - Step 5's not-done, zero-ahead subtitle becomes `'Giữ để Push'`.
  - All other titles, subtitles and badges stay as they are today.
- `resolveTargetRepoMeta`:
  - `label = status?.remoteRepoLabel`.
  - `githubWebUrl` is `https://github.com/${label}` only when `label` matches `/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/` and `status.remoteUrl` contains `github.com` (case-insensitive). Otherwise it is `null`.
  - `visibility` comes from the first repo whose `fullName` equals `label` (case-insensitive), or whose normalized `cloneUrl` equals the normalized `remoteUrl`. Normalize by lowercasing and stripping a trailing `/` and `.git`. Use `private ? 'private' : 'public'`; if nothing matches, `'unknown'`.

- [ ] **Step 1: Write failing tests in `tests/workflowMeta.test.ts`**
  - `computeWorkflowState`:
    - `'requires an Origin before step 2 is done'`: healthy repo with `remoteUrl: null` → `computedNextStepId === 2`; with `remoteUrl` set → `3`.
    - `'keeps step 3 done while step 2 is still current'`: `remoteUrl: null`, `plannedCommitTotal: 5` → step 3 state `'done'`, `computedNextStepId === 2`.
    - `'reaches step 5 after commits were created and the draft cleared'`: `aheadCount: 3`, planned 0, `remoteUrl` set, synced → 5.
  - `followStep`:
    - `(3,4,3) === 4`, `(3,4,2) === 2`, `(4,3,4) === 4`, `(3,4,null) === null`.
  - `stepDirection`: `(2,4) === 1`, `(4,2) === -1`.
  - Activities:
    - `runningActivityFrom({syncLoading:true,pushing:true,busyKind:null}) === 'push'`.
    - `({syncLoading:true,pushing:false,busyKind:'execute'}) === 'execute'`.
    - `({syncLoading:true,pushing:false,busyKind:null}) === 'sync'`.
    - All false → `null`.
    - `activityStep('undo') === 4`.
  - `clearFailureOnRun(4,'push') === null`; `clearFailureOnRun(4,null) === 4`.
  - Node and connector visuals:
    - `nodeVisual` with `running 'push'` on step 5 (state upcoming) → `'running'`.
    - `failedStepId 4` on step 4 → `'failed'`.
    - Running wins over failed on the same step.
    - `connectorVisual(done1, current2, null) === 'filled'`, `(upcoming3, upcoming4, null) === 'empty'`, `(done4, upcoming5, 'push') === 'flowing'`.
  - `resolveTargetRepoMeta`:
    - HTTPS GitHub plus a matching private repo → `{ visibility:'private', githubWebUrl:'https://github.com/octo/repo' }`.
    - `remoteUrl 'git@github.com:octo/repo.git'` with no repos → `{ visibility:'unknown', githubWebUrl:'https://github.com/octo/repo' }`.
    - `remoteUrl 'git@gitlab.com:octo/repo.git'` → `githubWebUrl === null`.
    - `status null` → `{ 'unknown', null }`.
  - `evaluateEmailMatch` imported from `../src/utils/emailMatch.js`: `'matches a verified email ignoring case and spaces'` (`' Octo@Example.com '` vs `verifiedEmails ['octo@example.com']` → status `'matched'`).
- [ ] **Step 2:** `npx tsx --test tests/workflowMeta.test.ts`. Expected: FAIL (module not found).
- [ ] **Step 3:** Implement `emailMatch.ts` and `workflow.ts`; wire `App.tsx` as described under Files.
- [ ] **Step 4:** `npx tsx --test tests/workflowMeta.test.ts` → PASS. Then `npm run typecheck` → 0 errors. Then `npm test` → 0 fail.
- [ ] **Step 5:** `git add src/utils/workflow.ts src/utils/emailMatch.ts src/components/SettingsDrawer.tsx src/App.tsx tests/workflowMeta.test.ts` then `git commit -m "refactor(ui): extract workflow state and email match helpers"`

### Task 2: Motion foundation

**Files:**
- Modify: `package.json`, `package-lock.json` (via npm), `src/main.tsx`
- Create: `src/components/MotionPrimitives.tsx`, `tests/studioUi.test.ts`

**Interfaces (Produces):**
```ts
export function MotionProvider(props: { children: ReactNode }): JSX.Element; // <LazyMotion features={domAnimation} strict><MotionConfig reducedMotion="user">…
export const SPRING: { type: 'spring'; stiffness: 420; damping: 34; mass: 0.8 };
export const STAGE_EASE: readonly [0.22, 1, 0.36, 1];
export function AnimatedNumber(props: { value: number; className?: string }): JSX.Element; // <span>; first render shows value; tweens 0.35s easeOut via useMotionValue + animate, Math.round; snaps when useReducedMotion(); stops the animation on unmount/change
export function StageTransition(props: { stepKey: string | number; direction: 1 | -1; children: ReactNode }): JSX.Element; // AnimatePresence mode="wait" initial={false} custom={direction}; m.div variants enter {x: d*24, opacity:0} → center {x:0, opacity:1} → exit {x: d*-24, opacity:0}; transition {duration:0.22, ease: STAGE_EASE}
```

- [ ] **Step 1:** `npm install motion`. Confirm `node_modules/motion/package.json` peer deps accept React 19. Confirm `motion/react` exports `LazyMotion, domAnimation, MotionConfig, m, AnimatePresence, useReducedMotion, useMotionValue, animate`. Record the installed version in the commit message.
- [ ] **Step 2: Failing tests in `tests/studioUi.test.ts`**
  - `'AnimatedNumber renders its value on first paint'`: `renderToStaticMarkup(createElement(MotionProvider, null, createElement(AnimatedNumber, { value: 42 })))` matches `/>42</`.
  - `'StageTransition renders the active stage content'`: child text `'Bước 2 nội dung'` appears.
- [ ] **Step 3:** Run `npx tsx --test tests/studioUi.test.ts`. Expected: FAIL. Then implement `MotionPrimitives.tsx` and wrap `<App />` as `<MotionProvider><App /></MotionProvider>` inside `ErrorBoundary` in `main.tsx`.
- [ ] **Step 4:** Tests PASS; `npm run typecheck` reports 0 errors; `npm test` reports 0 fail.
- [ ] **Step 5:** Commit `feat(ui): add motion provider, animated number and stage transition (motion@<version>)`.

### Task 3: Progress timeline with loading states

**Files:**
- Create: `src/components/ProgressTimeline.tsx`, `src/styles/studio.css`
- Modify: `src/components/Icons.tsx` (add `CommitIcon`: Octicon git-commit 16px glyph, same `IconProps` pattern), `src/main.tsx` (import `./styles/studio.css` after `github-dark.css`), `tests/studioUi.test.ts`

**Interfaces:**
- Consumes: `nodeVisual`, `connectorVisual`, `ACTIVITY_LABELS`, `NodeVisual` (T1); `SPRING` (T2).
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
**Markup contract** (tests depend on it):
- `<nav class="progress-timeline" aria-label="Tiến trình 5 bước">` → `<ol class="timeline-track">`.
- One `<li class="timeline-step is-{NodeVisual}">` per step. From the second step on, the `li` starts with `<span class="timeline-connector is-{ConnectorVisual}" aria-hidden="true"><span class="timeline-connector-fill"></span></span>`.
- Inside the `li` is `<button type="button" class="timeline-node" aria-label="Bước {id}: {title} ({stateLabel})">`. It gets `aria-current="step"` only on the selected node, which also renders `<m.span layoutId="progress-active-ring" className="timeline-active-ring" transition={SPRING} aria-hidden="true" />`.
- The button contains an icon span (done → CheckIcon, failed → ErrorIcon, otherwise 1 SyncIcon, 2 FolderIcon, 3 SparklesIcon, 4 CommitIcon, 5 PushIcon), a `timeline-label` span with the title, and a `timeline-badge` span when there is a badge.
- `stateLabel` values: done `đã xong`, current `đang chờ bạn`, upcoming `chưa tới`, running `đang chạy`, failed `lỗi`.
- After the `ol`: `<p class="timeline-status" role="status" aria-live="polite">` containing `ACTIVITY_LABELS[runningActivity]`, or empty.

**CSS in `studio.css`:**
- `.timeline-track`: 5-column grid. Each node is a 36px circle (hit target at least 36px).
- Connector: 4px track in `var(--border-default)`. `.timeline-connector-fill` uses `transform: scaleX(0)` with `transform-origin: left` and `transition: transform 500ms var(--ease-out)`. `.is-filled` and `.is-flowing` set `scaleX(1)`.
- Node states:
  - Current: green border with a soft ring.
  - Done: green fill.
  - Running: blue border plus a `::after` spinner ring that reuses the existing `spin-360` keyframes.
  - Failed: `var(--danger)` border.
- Under `prefers-reduced-motion: no-preference`:
  - `.is-flowing .timeline-connector-fill` gets a 24px repeating stripe gradient animated by `@keyframes timeline-flow` (background-position 0 → 24px, 0.8s linear infinite).
  - `.timeline-step.is-done .timeline-node` gets a one-shot `@keyframes node-pop` (scale .85 → 1.08 → 1, 320ms).
  - The spinner rotation.
- Below 720px width, hide `.timeline-badge`.

- [ ] **Step 1: Failing tests** (render with `MotionProvider` and `computeWorkflowState` fixtures):
  - `'puts aria-current on the selected node only'`: exactly one `aria-current="step"`, and it is inside step 3's button when `selectedStepId: 3`.
  - `'shows the running node and flowing connector while viewing another step'`: `runningActivity: 'push'`, `selectedStepId: 1` → step 5's `li` has `is-running`, its connector has `is-flowing`, and the html contains `Đang push lên GitHub…`.
  - `'marks the failed node'`: `failedStepId: 4` → `is-failed` and `(lỗi)` in the aria-label.
  - `'fills the connectors after done steps'`: steps 1 and 2 done → the html has exactly 2 matches of `timeline-connector is-filled`.
- [ ] **Step 2:** Run the tests → FAIL. **Step 3:** Implement. **Step 4:** Tests pass; typecheck reports 0 errors; `npm test` reports 0 fail.
- [ ] **Step 5:** Commit `feat(ui): progress timeline with running and failure states`.

### Task 4: Target repo card and guide sidebar

**Files:**
- Create: `src/components/TargetRepoCard.tsx`, `src/components/GuideSidebar.tsx`
- Modify: `src/styles/studio.css`, `tests/studioUi.test.ts`

**Interfaces:**
```ts
export interface TargetRepoCardProps {
  status: RepoStatus | null; account: GitHubAccountStatus | null; repos: GitHubRepoSummary[];
  emailMatch: EmailMatchEvaluation; pushing: boolean; pushJustSucceeded: boolean;
  onChangeRepo: () => void;
}
export function TargetRepoCard(props: TargetRepoCardProps): JSX.Element;
export const GUIDE_COPY: Record<WorkflowStepId, string>;
export function GuideSidebar(props: { steps: WorkflowStep[]; selectedStepId: WorkflowStepId; direction: 1 | -1; children: ReactNode }): JSX.Element;
```
**TargetRepoCard** (spec §4.4.2) renders `<section class="target-repo-card" aria-label="Repo đích">` with the heading `REPO ĐÍCH`.
- **Empty state** (`!status?.isGitRepo`): text `Chưa chọn repo đích (hoặc chưa git init)` and a button `Cài đặt ở Bước 2 →` that calls `onChangeRepo`.
- **Configured:**
  - Local row: FolderIcon, `status.repoPath` (mono, ellipsis, `title` = full path), and `nhánh {branch}`, or a `DETACHED` warning badge.
  - Transfer row: `<div class="repo-transfer" data-state={pushing ? 'pushing' : pushJustSucceeded ? 'success' : 'idle'}>` containing `↓ push`. The CSS chevron flow runs for `pushing`; a one-shot 0.55s green glow runs for `success`.
  - GitHub row: `remoteRepoLabel`, or `Chưa gắn Origin` (warning). Show a `Private`/`Public` badge from `resolveTargetRepoMeta`; hide it when `unknown`.
  - Actions: `<a class="btn btn-sm" href={githubWebUrl} target="_blank" rel="noopener noreferrer">Mở trên GitHub ↗</a>` only when `githubWebUrl` is set, plus a button `Đổi` that calls `onChangeRepo`.
  - Count strip: `<AnimatedNumber value={totalCommitCount}/> commit · ↑<AnimatedNumber value={aheadCount}/> chờ push`, plus ` · ↓{behindCount}` when it is above 0.
  - Email pill: matched or noreply-matched → `✓ Email khớp` + ` @{login}` when there is a login; mismatch → `✗ Email chưa khớp`; unknown → `? Chưa xác minh email`. The pill's `title` is `emailMatch.hint`.
  - Safety pill: `✓ Repo rỗng (an toàn)` when `trackedFileCount === 0 && isWorkingTreeClean`, otherwise `⚠ Repo có file hoặc thay đổi`.
  - Private banner (visibility `private`): exact copy `Repo đích là <strong>Private</strong> — hãy bật <strong>Contribution settings → Include private contributions</strong> trên GitHub để ô xanh hiển thị sau khi push.`
  - Visibility `unknown` with `remoteUrl` set: soft hint `Mẹo: Nếu repo đích là Private, nhớ bật Private contributions trên trang GitHub cá nhân.`

**GUIDE_COPY:**
1. `Tải biểu đồ contribution hiện tại từ GitHub. Các ngày đã có contribution sẽ được khóa để không tô đè.`
2. `Chọn một repo trống dành riêng cho commit rỗng, khớp email tác giả với GitHub và gắn repo GitHub đích. Repo này luôn hiện ở thẻ Repo đích bên dưới.`
3. `Kéo trên biểu đồ để chọn ngày và số commit, hoặc dùng Auto-fill. Đây mới là bản nháp, chưa có gì được ghi.`
4. `Xem trước danh sách commit rồi tạo chúng trong repo local. Commit chỉ nằm trên máy bạn cho tới Bước 5.`
5. `Đẩy các commit đang chờ lên repo đích. Biểu đồ GitHub thường cập nhật sau 1–5 phút.`

**GuideSidebar** wraps the badge `Bước {id}/5`, the title and the copy in `StageTransition` keyed by `selectedStepId`, followed by `children` (the card stays mounted and outside the transition).

- [ ] **Step 1: Failing tests:**
  - `'shows the empty state with a jump to step 2'` (for `status: null` and for `repoStatus({ isGitRepo: false })`).
  - `'shows owner/repo with a Private badge and the private reminder'` (repos contain `{ fullName: 'octo/repo', private: true, ... }`).
  - `'links to GitHub in a new window safely'`: the html contains `href="https://github.com/octo/repo"`, `target="_blank"` and `rel="noopener noreferrer"`.
  - `'hides the visibility badge and shows the soft hint when visibility is unknown'`.
  - `'flags an email mismatch'`: emailMatch status `mismatch` → `Email chưa khớp`.
  - `'marks the transfer row while pushing'`: `data-state="pushing"`.
  - `'guide shows the selected step copy'`: `selectedStepId 4` → `Bước 4/5` and `Commit chỉ nằm trên máy bạn`.
- [ ] **Step 2:** FAIL → **Step 3:** implement, with the CSS for the card and transfer keyframes under reduced-motion no-preference → **Step 4:** tests pass, typecheck reports 0 errors, `npm test` reports 0 fail.
- [ ] **Step 5:** Commit `feat(ui): target repo card and guide sidebar`.

### Task 5: Step panels A (sync, repo, origin, schedule)

New files are **copies**. `AccountBar.tsx`, `SettingsDrawer.tsx` and `RepoStatusPanel.tsx` stay untouched until Task 7.

**Files:**
- Create: `src/components/progress/StepSync.tsx`, `src/components/progress/StepRepo.tsx`, `src/components/progress/OriginEditor.tsx`, `src/components/progress/ScheduleSettings.tsx`
- Modify: `tests/studioUi.test.ts`, `src/styles/studio.css`

**Interfaces:**
```ts
// StepSync: AccountBarProps minus repoStatus/emailMatch/onOpenSettings, plus:
export interface StepSyncProps { authMode; onAuthModeChange; account; accountLoading; onRefreshAccount; username; onUsernameChange; token; onTokenChange; year; onYearChange; syncLoading; onSync; synced: boolean; onNext: () => void }
export interface ScheduleSettingsProps { config: ToolConfig; configLoaded: boolean; busy: boolean; onSaveConfig: (next: Partial<ToolConfig>) => Promise<void> }
export interface OriginEditorProps { status: RepoStatus | null; account: GitHubAccountStatus | null; repos: GitHubRepoSummary[]; reposLoading: boolean; busy: boolean; onSetRemoteOrigin: (url: string) => Promise<void>; onRefreshRepos: () => void }
// StepRepo: SettingsDrawerProps minus open/onClose, plus OriginEditor's onSetRemoteOrigin
export interface StepRepoProps { config; configLoaded; onRetryLoad; status; account; repos; reposLoading; reposError; busy; onSaveConfig; onInitRepo; onUpdateAuthor; onRefreshRepos; onSetRemoteOrigin: (url: string) => Promise<void> }
```
- **StepSync**: copied from AccountBar's form logic, including `canFetch` and the avatar.
  - No brand block and no settings button.
  - Root: `<form class="stage-form step-sync" aria-label="Bước 1 — Đồng bộ GitHub">`.
  - Source picker: a segmented group of three `<button type="button" aria-pressed>` (`gh Keyring`, which is disabled when not authenticated; `Public`; `PAT (RAM)`), plus a refresh button `Làm mới gh` (disabled while `accountLoading`). This replaces the popover.
  - PAT mode shows the warning `Token chỉ giữ trong RAM của phiên này, không lưu xuống đĩa.`
  - Year select and submit button `Fetch GitHub` stay.
  - When `synced`, show the button `Tiếp sang Bước 2 →`, which calls `onNext`.
- **ScheduleSettings**: the schedule `<details className="schedule-settings-details">` moved from SettingsDrawer (drafts, `validateSchedule`, message), with no behaviour change.
- **OriginEditor**: the origin state and form moved from RepoStatusPanel (editingOrigin, remoteInput, quick pick, error, `Lưu Origin`, `Tải lại DS repo`).
  - When an Origin is set, show the current value and a toggle `Đổi Origin` / `Đóng`. When `remoteUrl` is null, the editor shows directly.
  - The URL input gets `data-focus-target="origin"`.
- **StepRepo**: SettingsDrawer's body without the `<dialog>`, its open/close effects, the light-dismiss code, the header close button, the "Quick Repo Remote Helper" `<details>` and the schedule `<details>`.
  - Root: `<section class="stage-form step-repo" aria-labelledby>` with h2 `Bước 2 — Repo đích & Email`.
  - Keep the `configLoaded` warning with `Thử lại`, feedback/error alerts, repo path + `Chọn thư mục…` + `Gắn Repo này` + `Khởi tạo Repo mới`, the email section with noreply apply and `Lưu Author Local`, and the `repoPathUnbound` hint.
  - Append a section with h3 `Repo GitHub (Origin)` containing `<OriginEditor/>`.
  - Drop imports that become unused (e.g. `closeTopLayer`, `CopyIcon`).

- [ ] **Step 1: Failing tests:**
  - `'step repo disables binding until the config has loaded'`: labels `['Gắn Repo này','Khởi tạo Repo mới']` disabled when `configLoaded false` and enabled when true; `Thử lại` present when unloaded.
  - `'schedule save is locked until the config has loaded'`: `Lưu khung giờ` disabled or enabled the same way.
  - `'origin editor opens directly when no origin is set'`: `remoteUrl: null` → `Lưu Origin` present; with a remote → `Đổi Origin` present and no `Lưu Origin`.
  - `'step sync offers gh only when logged in and hides the PAT field outside PAT mode'`: `account: null` → the `gh Keyring` button is disabled; authMode `public` → no `type="password"`; authMode `pat` → a password input plus `chỉ giữ trong RAM`.
- [ ] **Step 2:** FAIL → **Step 3:** implement (copy, then trim) → **Step 4:** tests pass, typecheck reports 0 errors, `npm test` reports 0 fail.
- [ ] **Step 5:** Commit `feat(ui): step panels for sync, repo, origin and schedule`.

### Task 6: Step panels B (paint, commits, push)

**Files:**
- Create: `src/components/progress/StepPaint.tsx`, `src/components/progress/StepCommits.tsx`, `src/components/progress/StepPush.tsx`
- Modify: `tests/studioUi.test.ts`, `src/styles/studio.css`

**Interfaces:**
```ts
export interface StepPaintProps { plannedCommitTotal: number; plannedDayCount: number; lockUnverified: boolean; busy: boolean; onOpenAutoFill: () => void; onContinue: () => void }
// StepCommits: CommitPreviewPanelProps minus emailWarning/onOpenSettings/panelRef, plus ScheduleSettingsProps fields
export interface StepCommitsProps { plannedDayCount; plannedCommitTotal; preview; status; lastCreatedBatch; busy; onNotify; onGeneratePreview; onExecute; onUndoLastBatch; statusUnconfirmed; onReloadStatus; config: ToolConfig; configLoaded: boolean; onSaveConfig: (next: Partial<ToolConfig>) => Promise<void> }
export interface StepPushProps { status: RepoStatus | null; busy: boolean; pushing: boolean; pushJustSucceeded: boolean; syncLoading: boolean; onPushRepo: () => Promise<void>; onFetchGraph: () => void; onGoToRepoStep: () => void }
```
- **StepPaint**:
  - With a draft: `{X} commit trên {Y} ngày`.
  - Without one: `Chưa có ô nào được tô — kéo trên biểu đồ phía trên.`
  - When `lockUnverified`: notice `Chưa đồng bộ GitHub cho năm này nên chưa khóa được ô đã có contribution.`
  - Buttons: `Auto-fill ô trống…` and `Tới Bước 4: Xem trước & Tạo commit →` (disabled when the total is 0 or `busy`).
- **StepCommits**: a copy of CommitPreviewPanel.
  - Delete the `!repoReady` and `emailWarning` alerts and their props.
  - Give the execute button `title="Repo đích chưa sẵn sàng — xem thẻ Repo đích"` when `!repoReady`.
  - Panel title: `Bước 4 — Xem trước & tạo commit`.
  - In the cmd-box header, replace `Có thể đẩy bằng nút Push ở cột phải hoặc chạy tay:` with `Có thể đẩy ở Bước 5 hoặc chạy tay:`.
  - Keep everything else, including the 250-row cap, large-batch confirm, unconfirmed-status alert and labels.
  - Append `<ScheduleSettings>` at the bottom.
- **StepPush**: a copy of RepoStatusPanel without the header Origin button, the connection diagram, the metrics grid and the origin editor.
  - Add `<ul class="push-checklist">` with 4 items, each `li` getting class `is-ok` or `is-blocked` and a Check or Warning icon:
    1. `Repo đã git init` (isGitRepo && !detached)
    2. `0 file theo dõi · working tree sạch`
    3. `Origin GitHub đã gắn`
    4. `Còn {aheadCount} commit chờ push` (ok when ahead > 0 and behind === 0)
  - Keep `blockedNotice`. When `!isGitRepo || !remoteUrl`, change the remote-missing text to `Chưa gắn repo GitHub. Hãy gắn ở Bước 2.` and render the button `Tới Bước 2`, which calls `onGoToRepoStep`.
  - Keep the `HoldConfirmButton` push, the morph feedback and `Fetch lại biểu đồ GitHub`.
  - Panel title: `Bước 5 — Push lên GitHub`.

- [ ] **Step 1: Failing tests.** Port the three CommitPreviewPanel tests from `tests/uiDraft.test.ts` verbatim to `StepCommits`, with the new props (`config`, `configLoaded: true`, `onSaveConfig: asyncNoop`):
  - `disables hold-to-undo…`
  - `blocks execute and undo until…`
  - `shows the first-push commands…`

  Then add:
  - Port `'disables Push while the local branch is behind the remote'` to `StepPush`.
  - `'step push sends the user to step 2 when no origin is set'`: `remoteUrl: null` → `Tới Bước 2` present, push disabled.
  - `'step paint cannot continue without a draft'`: `plannedCommitTotal 0` → `Tới Bước 4` disabled; with 5 → enabled.
- [ ] **Step 2:** FAIL → **Step 3:** implement → **Step 4:** tests pass, typecheck reports 0 errors, `npm test` reports 0 fail.
- [ ] **Step 5:** Commit `feat(ui): step panels for paint, commits and push`.

### Task 7: Assemble the three zones and retire the old components

**Files:**
- Create: `src/components/SlimHeader.tsx`, `src/components/ContributorZone.tsx`, `src/components/ProgressWorkspace.tsx`, `src/components/GuideDrawer.tsx`, `src/utils/useMediaQuery.ts`
- Modify: `src/App.tsx`, `src/styles/studio.css`, `tests/uiDraft.test.ts`, `tests/studioUi.test.ts`
- Delete: `src/components/AccountBar.tsx`, `SettingsDrawer.tsx`, `WorkflowStepper.tsx`, `StepGuidePanel.tsx`, `RepoStatusPanel.tsx`, `CommitPreviewPanel.tsx` (use `git rm`)

**Interfaces:**
```ts
export function useMediaQuery(query: string, serverDefault?: boolean /* default true */): boolean; // useSyncExternalStore over window.matchMedia; server snapshot = serverDefault
export interface SlimHeaderProps { account: GitHubAccountStatus | null; authMode: AuthMode; guideCollapsed: boolean; repoChipLabel: string | null; aheadCount: number; selectedStepId: WorkflowStepId; onOpenGuide: () => void }
export function ContributorZone(props: { children: ReactNode }): JSX.Element; // <section class="panel-card contributor-zone" aria-label="Biểu đồ contribution">
export interface ProgressWorkspaceProps extends ProgressTimelineProps { direction: 1 | -1; stage: ReactNode } // <section class="panel-card progress-workspace" aria-label="Tiến trình">: timeline + <StageTransition stepKey={selectedStepId} direction>{stage}</StageTransition>
export function GuideDrawer(props: { open: boolean; onClose: () => void; children: ReactNode }): JSX.Element; // native <dialog class="app-dialog guide-drawer">, same showModal/closeTopLayer/closedby pattern as AutoFillModal, close button 'Đóng'
```
**SlimHeader** (about 36px):
- Left: the brand SVG moved from AccountBar, h1 `Contribution Filler`, and an auth chip. The chip is the avatar (`formatHiDpiAvatarUrl`) + `@login` when gh is authenticated and authMode is `gh`; otherwise the badge `Public` or `PAT (RAM)`.
- Right, only when `guideCollapsed`: a button `📁 {repoChipLabel ?? 'Chưa có repo'} · ↑{aheadCount} · Hướng dẫn {selectedStepId}/5` that calls `onOpenGuide`.

**App.tsx changes:**
1. Remove the `settingsOpen`, `guideOpen`, `commitPanelRef`, `repoPanelRef` and `handleStepAction` state and code, and the imports of the deleted components.
2. Add `busyKind` state (`ActivityKind | null`). Set it next to every `setBusy(true)` and clear it next to every `setBusy(false)`:
   - `handleSaveConfig` → `'repo'`
   - `handleInitRepo` → `'repo'`
   - `handleUpdateAuthor` → `'repo'`
   - `handleSetRemoteOrigin` → `'repo'`
   - `handleGeneratePreview` → `'preview'`
   - `handleExecute` → `'execute'`
   - `handleUndoLastBatch` → `'undo'`
3. Compute `const runningActivity = runningActivityFrom({ syncLoading, pushing, busyKind })`.
4. Add `failedStepId` state. Set it in these catch blocks (keep the existing toasts and rethrows):
   - the `fetchAndSetContributions` catch, when the seq is current → 1
   - the `handlePushRepo` catch → 5
   - the `handleExecute` and `handleUndoLastBatch` catches → 4
   - `handleGeneratePreview`: wrap in try/catch, set 4, rethrow
   - `handleInitRepo`, `handleUpdateAuthor`, `handleSetRemoteOrigin`, and `handleSaveConfig` when `nextPartial.repoPath !== undefined`: catch, set 2, rethrow

   Add `useEffect(() => setFailedStepId((f) => clearFailureOnRun(f, runningActivity)), [runningActivity])`.
5. Replace the workflow `useMemo` with `computeWorkflowState(...)` → `{ steps, computedNextStepId }`.
6. Selection state:
   - State: `selectedState: WorkflowStepId | null` (init null), `direction: 1 | -1` (init 1), and `prevComputedRef`.
   - In a `useLayoutEffect` on `computedNextStepId`: `setSelectedState((s) => followStep(prevComputedRef.current, computedNextStepId, s))`, set direction 1 when it advances, then update the ref.
   - `const selectedStepId = selectedState ?? computedNextStepId`.
   - `selectStep(id)` does `setDirection(stepDirection(selectedStepId, id)); setSelectedState(id)`.
   - `goToRepoStep()` does `selectStep(2)` and then `window.setTimeout(() => document.querySelector<HTMLInputElement>('[data-focus-target="origin"]')?.focus(), 300)`.
7. Repos lazy-load effect: replace `settingsOpen` with `selectedStepId === 2`.
8. Media query and drawer state: `const guideWide = useMediaQuery('(min-width: 1120px)')` and `guideDrawerOpen` state.
9. `stage` switch on `selectedStepId`:
   - 1 → `StepSync` (`synced = Boolean(matchedSync)`, `onNext = () => selectStep(2)`)
   - 2 → `StepRepo` (`onSetRemoteOrigin = handleSetRemoteOrigin`)
   - 3 → `StepPaint`. `onContinue = () => { selectStep(4); if (plannedCommitTotal > 0 && !preview && !busy && !pushing) void handleGeneratePreview().catch(err => pushToast({ tone: 'error', title: 'Không thể tạo Dry-run preview', description: … })) }`. This is the old `case 4` logic.
   - 4 → `StepCommits`
   - 5 → `StepPush` (`onFetchGraph = () => handleSyncGitHub()`, `onGoToRepoStep = goToRepoStep`)
10. `guide` = `<GuideSidebar steps selectedStepId direction><TargetRepoCard … onChangeRepo={goToRepoStep} /></GuideSidebar>`.
11. Layout:
```
<main className="app-shell">
  <SlimHeader … guideCollapsed={!guideWide} repoChipLabel={repoStatus?.remoteRepoLabel ?? null} aheadCount={repoStatus?.aheadCount ?? 0} onOpenGuide={() => setGuideDrawerOpen(true)} />
  {loadErrors alert — unchanged}
  <div className="studio-3zone-grid">
    <div className="studio-left-stack">
      <ContributorZone><ContributionGraph …/><PaintToolbar …/></ContributorZone>
      <ProgressWorkspace steps selectedStepId runningActivity failedStepId onSelectStep={selectStep} direction stage={stage} />
    </div>
    {guideWide && <aside className="guide-sidebar" aria-label="Hướng dẫn và repo đích">{guide}</aside>}
  </div>
  {!guideWide && <GuideDrawer open={guideDrawerOpen} onClose={() => setGuideDrawerOpen(false)}>{guide}</GuideDrawer>}
  <AutoFillModal … unchanged />
</main>
<ToastContainer … />
```
12. **CSS:**
    - `.studio-3zone-grid { display:grid; grid-template-columns: minmax(0,1fr) minmax(300px,348px); gap:16px; align-items:start }`
    - `.studio-left-stack { display:flex; flex-direction:column; gap:14px; min-width:0 }`
    - `.guide-sidebar { position:sticky; top:14px; max-height:calc(100dvh - 28px); overflow:auto; display:flex; flex-direction:column; gap:14px }`
    - `@media (max-width:1119.98px) { .studio-3zone-grid { grid-template-columns: minmax(0,1fr) } }`
    - SlimHeader, GuideDrawer and stage-form styles.
13. **Tests:**
    - In `tests/uiDraft.test.ts`, delete the imports of the three removed components and the `renderPreviewPanel`, `renderRepoPanel` and `settings drawer save guards` render tests (already ported in T5/T6). Keep every `draft.ts` test.
    - Add to `studioUi.test.ts` `'app renders the three zones on first paint'`: `renderToStaticMarkup(createElement(MotionProvider, null, createElement(App)))` contains `contributor-zone`, `progress-timeline`, `guide-sidebar` and `Chưa chọn repo đích`. Effects do not run in SSR, so the initial state has `repoStatus null`.

- [ ] **Step 1:** Write the app smoke test → FAIL.
- [ ] **Step 2:** Implement the changes above; `git rm` the 6 old components.
- [ ] **Step 3:** `rg -n "AccountBar|SettingsDrawer|WorkflowStepper|StepGuidePanel|RepoStatusPanel|CommitPreviewPanel|settingsOpen|guideOpen" src tests` → no matches.
- [ ] **Step 4:** `npm run typecheck` reports 0 errors; `npm test` reports 0 fail.
- [ ] **Step 5:** Commit `feat(ui): three-zone studio with timeline-driven stages`.

### Task 8: Toast motion

**Files:** Modify `src/components/ToastContainer.tsx`.
- Wrap the list in `AnimatePresence initial={false}`. Each toast becomes an `m.div` with `layout`, `initial {opacity:0, y:8, scale:0.98}`, `animate {opacity:1, y:0, scale:1}`, `exit {opacity:0, y:-4}` and `transition={SPRING}`.
- Keep the roles, auto-dismiss logic and class names.
- [ ] **Step 1:** `npx tsx --test tests/autofill.test.ts` passes before and after (the `ToastContainer — error toasts` tests must stay green; render them inside `MotionProvider` only if strict LazyMotion requires it, adjusting the existing test render call minimally).
- [ ] **Step 2:** typecheck reports 0 errors; `npm test` reports 0 fail. Commit `feat(ui): spring toasts`.

### Task 9: CSS cleanup and full verification

- [ ] **Step 1: Remove dead rules from `src/styles/github-dark.css`.** These families are candidates: `.account-bar*`, `.workflow-stepper`, `.stepper-*`, `.step-guide-*`, `.step-check*`, `.step-current-dot`, `.settings-drawer`, `.drawer-subtitle`, `.repo-conn-diagram`, `.conn-*`, `.repo-metric*`, `.repo-helper-*`, `.repo-panel-header`, `.private-contrib-tip`, `.source-trigger-btn`, `.settings-trigger-btn`, `.anchored-popover`, `.popover-*`. Delete a block only when `rg -n "<class-name>" src --glob "*.tsx"` returns nothing. Keep anything still referenced (e.g. `.drawer-section`, `.brand-badge`, `.app-dialog`).
- [ ] **Step 2: Invariant greps.**
  - `rg -n "localStorage|sessionStorage" src` → none.
  - `rg -n "motion\.(div|span|button|li|p|section)" src` → none.
  - `rg -n "domMax" src` → none.
  - In `studio.css`, every `animation:` declaration with `infinite` or a glow sits inside `@media (prefers-reduced-motion: no-preference)` (manual read).
- [ ] **Step 3: Commands.**
  - `npm run typecheck` → 0 errors.
  - `npm test` → 0 fail (report the pass count).
  - `npm run build` → succeeds; report the gzip size of the main JS chunk from the Vite output (motion should add roughly 35 KB gzip or less).
  - If a Rust toolchain is present, `cd src-tauri; cargo test` → pass (backend untouched).
- [ ] **Step 4: Browser check.**
  - Start `npm run dev` as a daemon.
  - Delegate to the browser subagent: open http://127.0.0.1:5173.
  - At 1360×900, verify: three zones; 5 timeline nodes; clicking nodes slides the stage and the guide text; the Repo đích card stays visible; with no Origin the computed step stays 2, yet nodes 3/4 can be opened manually and painting works.
  - At 960×680, verify: Guide is hidden, the header chip opens the Guide drawer, and there is no horizontal page scroll.
  - Report console errors, if any.
- [ ] **Step 5:** Commit `chore(ui): remove retired styles`. Do not push.
