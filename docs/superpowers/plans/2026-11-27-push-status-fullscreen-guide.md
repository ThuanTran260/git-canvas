# Safe Push Button, Live Repo Status, Full-Screen Studio UI & Interactive Step Guide Implementation Plan

Status: implemented

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Nâng cấp **GitHub Contribution Graph Filler** thành một **Full-Viewport PC Studio** lấp đầy màn hình rộng một cách cân đối, bổ sung **nút Push trực tiếp an toàn tuyệt đối (chỉ cho repo rỗng 0 file, không `--force`)**, bảng **Trạng thái Repo & Gắn Remote Origin trực tiếp** (`ahead`/`behind`, `origin` URL), **Thanh tiến độ 5 bước + Hướng dẫn tương tác từng bước**, cùng bộ tối ưu hiệu năng cao cấp (`git status --porcelain=v2 --branch` gộp 4 tiến trình Git thành 1, WAAPI compositor micro-pop 0 re-render, và CSS Grid 53 cột co giãn `cqi` khít 100% khung).

**Architecture:**
- **Backend (`server/services/gitService.ts`, `server/routes/repo.ts`):** Thay thế các lệnh đọc lẻ (`rev-parse HEAD`, `symbolic-ref HEAD`) bằng **1 lệnh `git status --porcelain=v2 --branch` duy nhất** chạy song song trong `Promise.all` để lấy đồng thời `headSha`, `branch`, `hasUpstream`, `aheadCount`, `behindCount` và `isWorkingTreeClean` mà giảm 35–45% số tiến trình `git.exe` cần spawn. Bổ sung `validateSafeRemoteUrl()`, `setRemoteOrigin()` (`POST /api/repo/remote`) và `pushDedicatedRepo()` (`POST /api/repo/push`) được bảo vệ bởi 4 rào chắn an toàn và `repoMutex`.
- **Frontend (`src/`):** Chuyển từ khung hẹp `1120px` sang bố cục **Full-Viewport Studio 2 cột** (`minmax(0, 1fr) 380px`, `max-width: 1920px`, `min-height: 100dvh`) với `WorkflowStepper` 5 bước ngay dưới `AccountBar`. Cột trái chứa biểu đồ 53 tuần tự động tính `--cell-size` theo `100cqi` để khít 100% bề ngang card (dùng CSS Grid 53 cột cho cả nhãn tháng để không bao giờ lệch subpixel) và hiệu ứng micro-pop bằng **Web Animations API (`element.animate`)** chạy thẳng trên GPU compositor (0 React state re-render). Cột phải cố định (`sticky`) chứa `RepoStatusPanel` (sơ đồ `branch → origin`, metrics `ahead/behind`, gắn `origin` 1-click, nút `Giữ để Push` có morphing blur-crossfade) và `StepGuidePanel` (hướng dẫn động theo bước hiện tại kèm nút CTA nhanh & thu gọn).

**Tech Stack:** Node.js 24 (`node:test` + `tsx`), Express 4, React 19, Vite 6, TypeScript 5.7, Git CLI (`--porcelain=v2 --branch`, `execFile` `shell: false`), CSS Container Queries (`cqi`), Web Animations API (WAAPI), `desogn-emil` & `modern-web-guidance`.

**Spec & Layout Options (Brainstorming Synthesis):**
- **Option A *(Mặc định trong plan này — Khuyên dùng)*:** **Full-Viewport Studio 2 Cột + Stepper Ngang + Hướng Dẫn Thu Gọn Được** — Cột trái (`1fr`) ưu tiên tối đa chiều ngang cho Biểu đồ 53 tuần, Thanh cọ và Bảng Dry-run Preview; cột phải (`380px` sticky) đặt **Live Repo Status & Safe Push Dock** + **Hướng dẫn từng bước** (có nút thu gọn thành pill `? Hướng dẫn` khi đã quen tay — kết hợp trọn vẹn ưu điểm của Option A và Option C).
- **Option B *(Tùy chọn thay thế)*:** **Full-Width Bento** — Biểu đồ 53 tuần trải ngang 100% ở tầng trên; tầng dưới chia 3 cột bằng nhau (*Trạng thái Repo & Push* | *Dry-run Preview* | *Hướng dẫn*).
- **Option C *(Tùy chọn thay thế)*:** Giống Option A nhưng mặc định thu gọn khối hướng dẫn vào popover `? Hướng dẫn (Bước X/5)` trên thanh Stepper.

---

## Global Constraints

- **4 Rào Chắn Bắt Buộc Cho Nút Push (`POST /api/repo/push`):**
  1. **Kiểm duyệt đường dẫn & nhánh:** Phải qua `validateSafeRepoPath(repoPath)` (kể cả kiểm tra `.git` trực tiếp chống ancestor repo escape `SA-01`), `isGitRepo === true`, `!isDetachedHead`, và `isValidBranchName(branch)`.
  2. **Khóa cứng chỉ cho phép Repo Rỗng Chuyên Dụng:** Bắt buộc `trackedFileCount === 0` **và** `isWorkingTreeClean === true` (không có bất kỳ file tracked, staged, modified hay untracked nào trong working tree). Nếu phát hiện có file (`trackedFileCount > 0` hoặc `!isWorkingTreeClean`), phải từ chối ngay (`400`) và tuyệt đối không gọi `git push`.
  3. **Cấm tuyệt đối `--force` / `--force-with-lease`:** Chỉ gọi `execFile('git', ['push', '-u', 'origin', `refs/heads/${branch}:refs/heads/${branch}`])` với `shell: false`, `windowsHide: true`, `timeout: 30_000`. Nếu remote có lịch sử xung đột (non-fast-forward), trả về thông báo lỗi hướng dẫn rõ ràng, không bao giờ ghi đè.
  4. **Kiểm duyệt Remote URL & Concurrency:** URL `origin` phải khớp `validateSafeRemoteUrl()` (chỉ chấp nhận `https://github.com/<owner>/<repo>(.git)?` hoặc `git@github.com:<owner>/<repo>(.git)?`, không chứa credentials hay cờ `-*`), thực thi bên trong `repoMutex.runExclusive()`, và lọc mọi output qua `redactSecrets()`.
- Giữ nguyên toàn bộ các lớp bảo mật đã kiểm toán (`SA-01` → `SA-05`, `HD-01`, `HD-02`): yêu cầu `X-App-Session` cho mọi `/api/*` (trừ `/api/health` và dev `/api/session`), không `git reset --hard`, không `git clean`, không `localStorage`/`sessionStorage`.
- Tuân thủ `modern-web-guidance` (`fluid-scaling`, `size-aware-styling`, `performance`, `natural-interactions`, `content-first-noise-reduction`, `animate-to-from-top-layer`) và `desogn-emil` (`--ease-out`, `:active scale(0.97)`, WAAPI compositor animation, blur crossfade `< 200ms`, `prefers-reduced-motion`).

---

## Review Focus

Năm kịch bản rủi ro bảo mật, mất dữ liệu và lệch giao diện cần khóa chặt bằng test:

1. **Chặn Push trên repository có chứa file (`trackedFileCount > 0` hoặc có file untracked):** Khi thư mục repo có bất kỳ file nào (dù đã commit hay chưa track), `pushDedicatedRepo()` phải ném lỗi `400` ngay trước khi chạm tới lệnh `git push`. *(Test trong Task 1)*
2. **Chặn Git Flag / Protocol / Credential Injection trong `validateSafeRemoteUrl()`:** Các giá trị như `--upload-pack=calc.exe`, `-u`, `file:///C:/repo`, `http://github.com/a/b.git`, `https://user:token@github.com/a/b.git`, hoặc `https://evil.com/a/b.git` phải bị từ chối (`400`). *(Test trong Task 1)*
3. **Tính đúng `aheadCount` / `behindCount` qua `git status --porcelain=v2 --branch` ở cả 2 trạng thái (chưa có upstream vs đã có upstream):** Khi nhánh cục bộ có 17 commits nhưng chưa từng push (`hasUpstream: false`), `aheadCount` phải bằng `17` để nút `Giữ để Push (17)` kích hoạt; ngay sau khi push lên bare remote test, `hasUpstream` thành `true` và `aheadCount` về `0`. *(Test trong Task 1)*
4. **Độ khít 100% và căn cột nhãn tháng của lưới 53 tuần trên màn hình rộng (1440px–1920px):** Lưới contribution dùng công thức `cqi` chính xác `--cell-size: clamp(11px, calc((100cqi - 44px - (52 * var(--cell-gap))) / 53), 22px)` và `.graph-months` dùng cùng `grid-template-columns: repeat(53, var(--cell-size))` với `grid-column: <weekIndex + 1> / span 4` để nhãn tháng không bao giờ lệch cột hay đè chữ. *(Kiểm chứng trong Task 3 & Task 4)*
5. **Zero Extra React Re-render khi quét tô lưới & Hold-to-Push an toàn:** Hiệu ứng micro-pop khi tô ô dùng trực tiếp WAAPI `btn.animate(...)` trên phần tử DOM mục tiêu (không tạo React state hay `setTimeout` làm re-render lại lưới); nút `Giữ để Push` hủy sạch nếu nhả chuột trước `900ms`. *(Kiểm chứng trong Task 3 & Task 4)*

---

## File Structure

| Thao tác | File | Trách nhiệm duy nhất (Deep Module) |
| :--- | :--- | :--- |
| **Modify** | `server/services/gitService.ts` | Tối ưu `getRepoStatus()` bằng `git status --porcelain=v2 --branch` (trả thêm `aheadCount`, `behindCount`, `hasUpstream`, `isWorkingTreeClean`, `remoteRepoLabel`), thêm `validateSafeRemoteUrl()`, `extractGitHubRepoLabel()`, `setRemoteOrigin()`, `pushDedicatedRepo()` |
| **Modify** | `server/routes/repo.ts` | Thêm `POST /api/repo/remote` và `POST /api/repo/push` với error handling qua `redactSecrets` |
| **Create** | `tests/pushAndStatus.test.ts` | Bộ test `node:test` kiểm tra `validateSafeRemoteUrl`, parser `--porcelain=v2 --branch`, `setRemoteOrigin`, và 4 rào chắn an toàn của `pushDedicatedRepo` |
| **Modify** | `src/types/contribution.ts` | Mở rộng `RepoStatus`, thêm `PushRepoResponse` và `WorkflowStep` |
| **Create** | `src/components/WorkflowStepper.tsx` | Thanh tiến độ 5 bước ngang gọn (`44px`) tự suy luận trạng thái thực tế (`done` / `current` / `upcoming`), cho phép click nhảy nhanh tới thao tác của từng bước và bật/tắt hướng dẫn |
| **Create** | `src/components/RepoStatusPanel.tsx` | Dock cột phải hiển thị sơ đồ `branch → origin`, 3 thẻ metric (`Commits`, `Chờ push / Đã đồng bộ`, `0 files · An toàn`), bộ gắn/đổi `origin` (nhập URL hoặc chọn 1-click từ `gh` repos), và nút `HoldConfirmButton` Push có morphing blur-crossfade |
| **Create** | `src/components/StepGuidePanel.tsx` | Card hướng dẫn từng bước thông minh bên cột phải: chỉ dẫn đúng bước hiện tại, checklist tất cả 5 bước, nút Quick Action CTA, lưu ý bật *Private contributions*, và nút thu gọn |
| **Modify** | `src/components/ContributionGraph.tsx` | Chuyển `.graph-months` sang CSS Grid 53 cột đồng bộ với `--cell-size`, kích hoạt WAAPI micro-pop (`btn.animate`) ngay trên DOM node khi tô ô (0 extra React re-render) |
| **Modify** | `src/components/CommitPreviewPanel.tsx` | Thu gọn khối lệnh terminal thủ công vào `<details>` khi đã có `origin` & nút Push trực tiếp, bổ sung nút chuyển nhanh sang bước Push sau khi tạo commit |
| **Modify** | `src/App.tsx` | Tích hợp `handleSetRemoteOrigin`, `handlePushRepo`, tính toán 5 bước `workflowSteps` live, và dựng bố cục **Full-Viewport Studio 2 cột** |
| **Modify** | `src/styles/github-dark.css` | Full-viewport layout (`max-width: 1920px; min-height: 100dvh`), `.studio-grid` 2 cột, `@container` fluid `--cell-size` khít 100% khung, ambient background glow tinh tế, và morphing blur transition theo `desogn-emil` |

---

### Task 1: High-Performance `getRepoStatus` (`--porcelain=v2`), Safe Remote Origin & Empty-Repo Push

**Files:**
- Modify: `server/services/gitService.ts`
- Modify: `server/routes/repo.ts`
- Create: `tests/pushAndStatus.test.ts`

**Interfaces:**
- Consumes: `validateSafeRepoPath`, `redactSecrets`, `repoMutex` từ `server/services/pathGuard.ts`
- Produces (`server/services/gitService.ts`):
  - `RepoStatus` mở rộng thêm:
    - `aheadCount: number;`
    - `behindCount: number;`
    - `hasUpstream: boolean;`
    - `isWorkingTreeClean: boolean;`
    - `remoteRepoLabel: string | null;`
  - `validateSafeRemoteUrl(rawUrl: string): string`
  - `extractGitHubRepoLabel(remoteUrl: string | null): string | null`
  - `setRemoteOrigin(rawRepoPath: string, rawRemoteUrl: string): Promise<RepoStatus>`
  - `pushDedicatedRepo(rawRepoPath: string, options?: { allowLocalRemoteForTest?: boolean }): Promise<{ pushedBranch: string; pushedCommitCount: number; remoteRepoLabel: string | null; status: RepoStatus }>`
- Produces (`server/routes/repo.ts`):
  - `POST /api/repo/remote` nhận `{ repoPath?: string; remoteUrl: string }` → trả `{ status: RepoStatus }`
  - `POST /api/repo/push` nhận `{ repoPath?: string }` → trả `{ pushedBranch: string; pushedCommitCount: number; remoteRepoLabel: string | null; status: RepoStatus }`

- [ ] **Step 1: Viết failing tests trong `tests/pushAndStatus.test.ts`**

```ts
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { describe, it } from 'node:test';
import { promisify } from 'node:util';
import {
  executeCommitPlan,
  extractGitHubRepoLabel,
  getRepoStatus,
  initDedicatedRepo,
  pushDedicatedRepo,
  setRemoteOrigin,
   updateLocalAuthor,
  validateSafeRemoteUrl,
} from '../server/services/gitService.js';

const execFileAsync = promisify(execFile);

describe('validateSafeRemoteUrl & extractGitHubRepoLabel', () => {
  it('accepts valid HTTPS and SSH GitHub repo URLs and extracts owner/repo label', () => {
    assert.equal(
      validateSafeRemoteUrl('  https://github.com/ThuanTran260/Dump-repo.git '),
      'https://github.com/ThuanTran260/Dump-repo.git'
    );
    assert.equal(
      validateSafeRemoteUrl('git@github.com:ThuanTran260/Dump-repo.git'),
      'git@github.com:ThuanTran260/Dump-repo.git'
    );
    assert.equal(
      extractGitHubRepoLabel('https://github.com/ThuanTran260/Dump-repo.git'),
      'ThuanTran260/Dump-repo'
    );
    assert.equal(
      extractGitHubRepoLabel('git@github.com:ThuanTran260/Dump-repo.git'),
      'ThuanTran260/Dump-repo'
    );
  });

  it('rejects non-GitHub URLs, embedded credentials, local file paths, and option flags', () => {
    const invalidUrls = [
      '',
      '--upload-pack=calc.exe',
      '-u',
      'http://github.com/ThuanTran260/Dump-repo.git',
      'https://user:ghp_secret123456@github.com/ThuanTran260/Dump-repo.git',
      'https://gitlab.com/ThuanTran260/Dump-repo.git',
      'file:///C:/Users/Admin/repo.git',
      'https://github.com/ThuanTran260/../evil.git',
    ];
    for (const bad of invalidUrls) {
      assert.throws(() => validateSafeRemoteUrl(bad), /URL|không hợp lệ|bị chặn/i);
    }
  });
});
```

  Bổ sung thêm 3 test cases trong cùng file `tests/pushAndStatus.test.ts`:
  - Test `getRepoStatus` + `pushDedicatedRepo` trên repo tạm (`path.join(process.cwd(), '_temp-push-test-')`) nối với một bare repo tạm:
    - Khi vừa tạo 3 empty commits mà chưa push: `status.hasUpstream === false`, `status.aheadCount === 3`, `status.isWorkingTreeClean === true`.
    - Sau khi gọi `pushDedicatedRepo(repoPath, { allowLocalRemoteForTest: true })`: `pushedCommitCount === 3`, `status.hasUpstream === true`, `status.aheadCount === 0`, `status.behindCount === 0`.
  - Test `pushDedicatedRepo` **bị chặn (`assert.rejects`)** khi thư mục có file untracked (`fs.writeFileSync(path.join(repoPath, 'code.ts'), 'export {};')`) hoặc file đã track (`trackedFileCount > 0`).
  - Test HTTP routes `POST /api/repo/remote` và `POST /api/repo/push` trả `403` khi thiếu `X-App-Session` và `400` khi truyền `remoteUrl` không hợp lệ.

- [ ] **Step 2: Chạy test xác nhận FAIL**
  Run: `npx.cmd tsx --test tests/pushAndStatus.test.ts`
  Expected: FAIL (`validateSafeRemoteUrl` / `pushDedicatedRepo` chưa được export).

- [ ] **Step 3: Implement trong `server/services/gitService.ts` và `server/routes/repo.ts`**
  - Trong `server/services/gitService.ts`:
    - Thêm `parsePorcelainBranchStatus(output: string | null)`: đọc `# branch.oid`, `# branch.head`, `# branch.upstream`, `# branch.ab +A -B`, và kiểm tra không có dòng entry file nào (bắt đầu khác `# `) để suy ra `isWorkingTreeClean`.
    - Cập nhật `getRepoStatus`: gộp vào `Promise.all([tryRunGit(['status', '--porcelain=v2', '--branch'], repoPath), tryRunGit(['config', '--get-regexp', '^(user\\.(name|email)|remote\\.origin\\.url)$'], repoPath), tryRunGit(['ls-files'], repoPath), tryRunGit(['rev-list', '--count', 'HEAD'], repoPath)])` (chỉ còn 4 tiến trình song song thay vì 5–7!). Nếu `!hasUpstream` và `totalCommitCount > 0`, đặt `aheadCount = totalCommitCount`.
    - Implement `validateSafeRemoteUrl(rawUrl)` và `extractGitHubRepoLabel(remoteUrl)`.
    - Implement `setRemoteOrigin(rawRepoPath, rawRemoteUrl)` trong `repoMutex.runExclusive`.
    - Implement `pushDedicatedRepo(rawRepoPath, options)` trong `repoMutex.runExclusive` tuân thủ chặt 4 rào chắn an toàn trong Global Constraints (`trackedFileCount === 0`, `isWorkingTreeClean === true`, không `--force`, timeout `30_000`, `redactSecrets`).
  - Trong `server/routes/repo.ts`: thêm `POST /api/repo/remote` và `POST /api/repo/push`.

- [ ] **Step 4: Chạy test & typecheck xác nhận PASS**
  Run: `npm test; if ($LASTEXITCODE -eq 0) { npm run typecheck }`
  Expected: Toàn bộ tests PASS, `typecheck` exit `0`.

---

### Task 2: Workflow Stepper, Live Repo Status & Push Dock, and Interactive Step Guide

**Files:**
- Modify: `src/types/contribution.ts`
- Create: `src/components/WorkflowStepper.tsx`
- Create: `src/components/RepoStatusPanel.tsx`
- Create: `src/components/StepGuidePanel.tsx`
- Modify: `src/App.tsx`

**Interfaces:**
- Consumes: `apiJson` từ `src/utils/api.ts`; `HoldConfirmButton` từ `src/components/HoldConfirmButton.tsx`
- Produces:
  - `src/types/contribution.ts`:
    - Mở rộng `RepoStatus` thêm `aheadCount: number; behindCount: number; hasUpstream: boolean; isWorkingTreeClean: boolean; remoteRepoLabel: string | null;`
    - `export interface PushRepoResponse { pushedBranch: string; pushedCommitCount: number; remoteRepoLabel: string | null; status: RepoStatus }`
    - `export type WorkflowStepId = 1 | 2 | 3 | 4 | 5;`
    - `export interface WorkflowStep { id: WorkflowStepId; title: string; subtitle: string; state: 'done' | 'current' | 'upcoming'; badge?: string; }`
  - `src/components/WorkflowStepper.tsx`:
    - `WorkflowStepper({ steps, activeStepId, guideOpen, onStepAction, onToggleGuide })`
  - `src/components/RepoStatusPanel.tsx`:
    - `RepoStatusPanel({ status, account, emailMatch, repos, reposLoading, busy, pushing, pushJustSucceeded, onSetRemoteOrigin, onPushRepo, onRefreshRepos, onOpenSettings, onSyncGitHub })`
  - `src/components/StepGuidePanel.tsx`:
    - `StepGuidePanel({ steps, activeStepId, status, account, plannedCommitTotal, onStepAction, onClose })`

- [ ] **Step 1: Mở rộng `src/types/contribution.ts`**
  Cập nhật `RepoStatus` và thêm `PushRepoResponse`, `WorkflowStepId`, `WorkflowStep`.

- [ ] **Step 2: Implement `WorkflowStepper.tsx`, `RepoStatusPanel.tsx`, `StepGuidePanel.tsx`**
  - `WorkflowStepper.tsx`:
    - Hiển thị 5 bước liên kết ngang trên 1 thanh mỏng (`44px`):
      1. `Đồng bộ GitHub` (`done` khi `syncResult !== null` hoặc `account?.authenticated`)
      2. `Repo & Email` (`done` khi `isRepoHealthy`)
      3. `Tô / Auto-fill` (`done` khi `plannedCommitTotal > 0` hoặc `status?.totalCommitCount > 0`)
      4. `Tạo Empty Commits` (`done` khi `status?.totalCommitCount > 0 && plannedCommitTotal === 0`)
      5. `Push lên GitHub` (`done` khi `status?.hasUpstream && status?.aheadCount === 0 && status?.totalCommitCount > 0`)
    - Có nút pill bên phải `? Hướng dẫn (Bước X/5)` để bật/tắt nhanh `StepGuidePanel`.
  - `RepoStatusPanel.tsx`:
    - Hiển thị sơ đồ kết nối trực quan: `[Local: main]` ➔ `[GitHub: ThuanTran260/Dump-repo]` (kèm nút `Đổi Origin` mở form inline chọn 1-click từ `repos` của `gh` hoặc dán URL GitHub).
    - Hiển thị 3 ô chỉ số:
      - `Tổng Commit`: `status.totalCommitCount`
      - `Đồng bộ Remote`: `↑ ${status.aheadCount} chờ push` (nổi bật màu xanh dương khi `aheadCount > 0`) hoặc `✓ Đã đồng bộ` (xanh lá khi `hasUpstream && aheadCount === 0`).
      - `Bảo vệ Repo`: `0 files · Repo rỗng` (xanh lá) hoặc cảnh báo vàng/đỏ nếu `trackedFileCount > 0` / `!isWorkingTreeClean`.
    - Nút chính **`HoldConfirmButton` (`Giữ để Push (${status.aheadCount} commits)`)**:
      - Chỉ bật khi `status.isGitRepo && !status.isDetachedHead && status.trackedFileCount === 0 && status.isWorkingTreeClean && Boolean(status.remoteUrl) && status.aheadCount > 0`.
      - Hiển thị hiệu ứng morphing mượt giữa `Giữ để Push` → `Đang push lên GitHub...` → `Đã Push thành công ✓` (kèm nút 1-click `Fetch lại biểu đồ GitHub`).
  - `StepGuidePanel.tsx`:
    - Làm nổi bật bước hiện tại (`activeStepId`) với lời giải thích súc tích + **nút Hành động nhanh (Quick Action CTA)** thực thi trực tiếp bước đó (VD: *"Mở Auto-fill ô trống"*, *"Xem Dry-run & Tạo Commit"*, *"Gắn Remote Origin"*).
    - Hiển thị hộp mẹo quan trọng ở Bước 5: bật **`Contribution settings → Private contributions`** trên trang GitHub Profile để commit ở repo Private hiện màu xanh.

- [ ] **Step 3: Cập nhật `src/App.tsx`**
  - Bổ sung `handleSetRemoteOrigin(remoteUrl)` (`POST /api/repo/remote`) và `handlePushRepo()` (`POST /api/repo/push`).
  - Tính toán mảng `workflowSteps` và `activeStepId` bằng `useMemo`.
  - Chuyển cấu trúc JSX sang **Full-Viewport Studio 2 cột** (`.studio-grid`): cột trái (`.studio-main-col`) chứa `ContributionGraph`, `PaintToolbar`, `CommitPreviewPanel`; cột phải (`.studio-side-col`) chứa `RepoStatusPanel` và `StepGuidePanel`.

- [ ] **Step 4: Chạy typecheck xác nhận PASS**
  Run: `npm run typecheck`
  Expected: exit `0`.

---

### Task 3: Fluid Full-Viewport Studio CSS (`100cqi` 53-Column Grid), WAAPI Micro-Pop & Motion Polish

**Files:**
- Modify: `src/components/ContributionGraph.tsx`
- Modify: `src/components/CommitPreviewPanel.tsx`
- Modify: `src/styles/github-dark.css`

**Interfaces:**
- Consumes: Components từ Task 2
- Produces: Full-screen studio layout, 100%-width fluid contribution grid, WAAPI micro-pop animation.

- [ ] **Step 1: Tối ưu `ContributionGraph.tsx` (CSS Grid 53 cột cho nhãn tháng + WAAPI Micro-Pop 0 Re-render)**
  - Trong `.graph-months`, bỏ `style={{ left: `${m.weekIndex * 14}px` }}` và thay bằng `style={{ gridColumn: `${m.weekIndex + 1} / span 4` }}` trên nền CSS Grid 53 cột dùng chung `--cell-size` và `--cell-gap` với `.graph-weeks`.
  - Thêm hàm helper `triggerCellMicroPop(el: HTMLElement)` sử dụng `el.animate([{ transform: 'scale(1)' }, { transform: 'scale(1.24)' }, { transform: 'scale(1)' }], { duration: 180, easing: 'cubic-bezier(0.23, 1, 0.32, 1)' })` (chỉ chạy khi không bật `prefers-reduced-motion: reduce`) ngay khi tô ô bằng chuột hoặc bàn phím — **0 React state phụ, 0 re-render thừa**.
  - Bổ sung dải **Summary Pills** trên header của biểu đồ (`Đã có: X`, `Dự kiến: +Y`, `Sau khi push: X + Y`).

- [ ] **Step 2: Tinh gọn `CommitPreviewPanel.tsx`**
  - Khi repo đã gắn `remoteUrl`, thu gọn hộp lệnh terminal thủ công vào `<details className="manual-cmd-details">` (*"Xem lệnh Git terminal tương đương"*) để giao diện chính sạch sẽ, nhường tâm điểm cho nút **Giữ để Push** ở cột phải.

- [ ] **Step 3: Nâng cấp toàn diện `src/styles/github-dark.css` cho Full-Screen Studio & Fluid Grid**
  - **Full-Viewport Studio Shell:**
    - `.app-shell`: `width: 100%; max-width: 1920px; min-height: 100dvh; margin: 0 auto; padding: 14px clamp(16px, 2vw, 28px) 24px; gap: 12px;` với ambient radial background tinh tế (`radial-gradient(1200px 420px at 50% -120px, rgba(56, 139, 253, 0.08), transparent 70%)`).
    - `.studio-grid`: `display: grid; grid-template-columns: minmax(0, 1fr) 380px; gap: 16px; align-items: start; flex: 1;` (responsive 1 cột dưới `1180px`).
    - `.studio-side-col`: `position: sticky; top: 14px; display: flex; flex-direction: column; gap: 14px;`.
  - **Fluid Contribution Grid (`modern-web-guidance: fluid-scaling` & `size-aware-styling`):**
    - `.graph-card`: `container-type: inline-size; container-name: graph-stage; contain: layout style paint; --cell-size: 12px; --cell-gap: 3px;`.
    - Trong `@supports (width: 1cqi)`:
      `--cell-gap: clamp(3px, 0.28cqi, 5px);`
      `--cell-size: clamp(11px, calc((100cqi - 76px - (52 * var(--cell-gap))) / 53), 22px);`
    - `.graph-grid-outer`: `display: grid; grid-template-columns: 36px 1fr; width: 100%;`.
    - `.graph-months`: `display: grid; grid-template-columns: repeat(53, var(--cell-size)); column-gap: var(--cell-gap); align-items: end; height: 18px;`.
    - `.graph-weekdays` & `.graph-week-col`: `grid-template-rows: repeat(7, var(--cell-size)); gap: var(--cell-gap);`.
    - `.graph-weeks`: `display: grid; grid-template-columns: repeat(53, var(--cell-size)); column-gap: var(--cell-gap);`.
    - `.contrib-cell`: `width: var(--cell-size); height: var(--cell-size); border-radius: clamp(2px, calc(var(--cell-size) * 0.2), 4px);`.
  - **Stepper, Repo Status Dock & Push Morphing Transitions (`desogn-emil`):**
    - Styling cho `.workflow-stepper`, `.repo-status-panel`, `.step-guide-panel`, `.push-state-morph` (`transition: filter 180ms ease, opacity 180ms ease, transform 180ms var(--ease-out)`), và `@media (prefers-reduced-motion: reduce)`.

- [ ] **Step 4: Chạy test, typecheck & build xác nhận PASS**
  Run: `npm test; if ($LASTEXITCODE -eq 0) { npm run typecheck }; if ($LASTEXITCODE -eq 0) { npm run build }`
  Expected: Toàn bộ tests PASS, `typecheck` & `build` exit `0`.

---

### Task 4: Kiểm Chứng Toàn Diện (Automated Tests, Static Security Audit & Live Full-Screen Browser UI)

**Files:**
- Verify only (xóa mọi thư mục/file tạm sau kiểm thử)

- [ ] **Step 1: Chạy toàn bộ Automated Test Suite, Typecheck & Build**
  Run: `npm test; if ($LASTEXITCODE -eq 0) { npm run typecheck }; if ($LASTEXITCODE -eq 0) { npm run build }`
  Expected: 100% tests trong `tests/security.test.ts`, `tests/ghCliService.test.ts`, và `tests/pushAndStatus.test.ts` PASS; `dist/` build sạch.

- [ ] **Step 2: Quét bảo mật tĩnh (Static Security Gate)**
  Run: `Select-String -Path "server\**\*.ts","server\*.ts","src\**\*.ts","src\**\*.tsx" -Pattern "--force|reset.*--hard|git\s+clean|localStorage|sessionStorage|gh\s+auth\s+token"`
  Expected: `0` kết quả khớp.

- [ ] **Step 3: Kiểm thử trực quan Full-Screen trên trình duyệt (`1440×900` / `1920×1080`)**
  - Khởi động server PC App (`dist/` trên `127.0.0.1:3001`) và kiểm tra bằng Browser Subagent:
    - Zero console/page/CSP errors.
    - Bố cục **Full-Viewport Studio 2 cột** phủ kín màn hình rộng, lưới 53 tuần phóng to khít 100% bề ngang card, nhãn tháng thẳng hàng từng cột.
    - Thanh `WorkflowStepper` 5 bước hiển thị đúng trạng thái tiến độ.
    - Cột phải hiển thị `RepoStatusPanel` (`main → ThuanTran260/Dump-repo`, `17 commits`, `0 files · Repo rỗng`, trạng thái đồng bộ & nút `Giữ để Push`) và `StepGuidePanel` (hướng dẫn từng bước + thu gọn/mở lại mượt).
    - Chụp ảnh màn hình toàn cảnh xác nhận giao diện mới.
