# PC App Mode, Security Hardening, GitHub Account Connect & High-Performance UI/UX Implementation Plan

Status: implemented. Ràng buộc cấm `git push` trong plan này đã được thay thế: superseded by [2026-11-27-push-status-fullscreen-guide.md](2026-11-27-push-status-fullscreen-guide.md).

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Nâng cấp **GitHub Contribution Graph Filler** thành một **Local PC App 1-server** đạt chuẩn bảo mật sâu (chống CSRF, DNS Rebinding, Same-Site Port Hijacking, Git `fast-import` Stream Injection, Symlink/UNC Path Traversal, Race Condition) và tối ưu hiệu suất cực đại (gộp/song song hóa tiến trình Git giảm 5–7× độ trễ, TTL cache cho `gh` CLI, zero-rerender floating tooltip & memoized grid cells cho INP < 8ms, stroke-batched undo), kết hợp giao diện chuẩn **`desogn-emil`** và **`modern-web-guidance`**.

**Architecture:** Một tiến trình Node.js + Express duy nhất lắng nghe trên `127.0.0.1` phục vụ đồng thời static bundle (`dist/`) và Local API, bảo vệ bằng middleware kiểm tra `Host`, `Origin`, `Sec-Fetch-Site` (chỉ nhận `same-origin` và `none`, loại bỏ `same-site` để chống local port hijacking) và 256-bit per-launch `X-App-Session` token (tắt `/api/session` khi chạy production PC App). Mọi thao tác hệ thống tệp và Git đi qua một Deep Module (`pathGuard` + `AsyncMutex` trong `storageService` và `gitService`) với atomic file write và kiểm duyệt payload `fast-import`. Kết nối tài khoản GitHub đọc trực tiếp từ Windows Keyring qua `execFile('gh', ...)` (kèm TTL cache & secret redaction), còn tầng React dùng bố cục content-first, `<GridCell>` memoized, event-delegated instant tooltip và top-layer `<dialog>`/`[popover]` chuẩn Baseline.

**Tech Stack:** Node.js 24 (`node:test` + `tsx`), Express 4, React 19, Vite 6, TypeScript 5.7, Git (`git fast-import`), GitHub CLI (`gh`), Edge/Chrome `--app` mode trên Windows.

**Spec:** Tổng hợp từ thiết kế `/grill-me`, kiểm toán độ tin cậy/bảo mật/hiệu suất và bộ skills trong repo (`writing-plans`, `codebase-design`, `tdd`, `code-review`, `diagnosing-bugs`, `desogn-emil`, `modern-web-guidance`).

---

## Global Constraints

- **TUYỆT ĐỐI KHÔNG** chạy `git push` hoặc viết bất kỳ endpoint/hàm nào gọi `git push`.
- **TUYỆT ĐỐI KHÔNG** dùng `git reset --hard` hoặc `git clean`; Undo chỉ dùng `git reset --soft <beforeHeadSha>` hoặc `git update-ref -d refs/heads/<branch>`.
- **TUYỆT ĐỐI KHÔNG** lưu bất kỳ GitHub token hay session secret nào ra đĩa hoặc `localStorage`; token `gh` nằm trong Windows Keyring, fallback PAT chỉ nằm trong React state (RAM), và mọi lỗi trả về từ CLI/API phải đi qua `redactSecrets()` (`diagnosing-bugs`).
- Server chỉ bind trên `127.0.0.1`; mọi lệnh `git` và `gh` chỉ chạy qua `execFile` / `spawn` với mảng tham số (`shell: false`, `windowsHide: true`, có `timeout` rõ ràng).
- Giới hạn `express.json({ limit: '1mb' })` và chặn cứng `MAX_COMMITS_PER_BATCH = 5000` (cảnh báo xác nhận ở ngưỡng `SAFE_BATCH_WARNING_THRESHOLD = 500`).
- Mọi thay đổi file nằm gọn trong `e:\luyentaphe\portfolio\Tool` (thư mục này không phải Git repo nên không chạy `git commit` lên chính workspace).
- Tuân thủ nghiêm ngặt `codebase-design` (Deep Modules, Seam Discipline), `tdd` (test hành vi qua public seam, chỉ inject/mock ở system boundary), `desogn-emil` (`emil-design-eng_SKILL.md`) và `modern-web-guidance` (`security`, `performance`, `dark-mode`, `dialog`, `light-dismiss-a-dialog`, `animate-to-from-top-layer`, `natural-interactions`, `content-first-noise-reduction`, `viewport-aware-dropdowns`, `brand-consistent-forms`).

---

## Review Focus

Sáu kịch bản thực tế có rủi ro bảo mật, mất dữ liệu hoặc nghẽn hiệu suất cao nhất được khóa chặt bằng test tự động:

1. **Cross-Site / Same-Site Port Hijacking & DNS Rebinding vào `127.0.0.1`:** Một trang web ở `https://evil.example` (`Sec-Fetch-Site: cross-site`) hoặc một dev server khác trên cùng máy `http://localhost:8080` (`Sec-Fetch-Site: same-site`, `Origin: http://localhost:8080`) hoặc `Host: evil.local:3001` gọi `POST /api/commits/execute` hay `GET /api/session` → Server phải trả `403 Forbidden` *trước khi* kiểm tra token (chống timing leak), kèm `Vary: Sec-Fetch-Dest, Sec-Fetch-Mode, Sec-Fetch-Site`. *(Test trong Task 1)*
2. **Path Traversal, UNC Path, Symlink/Junction & Workspace Self-Targeting trong `validateSafeRepoPath`:** Người dùng hoặc payload truyền `C:\`, `E:\`, `\\evil\share\repo`, `\\?\C:\Windows`, `C:\Windows\System32`, `C:\Program Files\Test`, `os.homedir()`, `C:\Users\Admin\.ssh`, hoặc chính thư mục gốc của tool `e:\luyentaphe\portfolio\Tool` (`WORKSPACE_ROOT`) → `validateSafeRepoPath()` phải từ chối (`400`) ở cả tầng `storageService`, `gitService` và route handler, kể cả khi thông qua symlink/junction. *(Test trong Task 1)*
3. **Git `fast-import` Stream Injection & Concurrent Race Condition:** Payload gửi tới `executeCommitPlan` có `tzOffsetNoColon: "+0700\ndeleteall"`, `unixSeconds` âm/tương lai, message chứa `\r\n\0`, hoặc vượt `MAX_COMMITS_PER_BATCH (5000)` → Phải bị chặn ngay với lỗi validation trước khi mở tiến trình `git fast-import`; hai lời gọi đồng thời vào `executeCommitPlan` / `writeConfig` được tuần tự hóa bởi `AsyncMutex` và ghi file atomic (`.tmp` + `rename`) để không bao giờ làm hỏng `.tool-history.json` hay `.git/index.lock`. *(Test trong Task 1)*
4. **`gh` CLI thiếu scope `user:email` (trả HTTP 404 như hiện trạng máy), lỗi mạng, hoặc chứa token trong `stderr`:** `getGhAccountStatus()` vẫn trả `authenticated: true`, `emailScopeMissing: true`, tự tính `noreplyEmail = "${id}+${login}@users.noreply.github.com"`, cache kết quả trong 15s (bỏ qua cache khi `forceRefresh: true`), và `redactSecrets()` xóa sạch mọi chuỗi `ghp_*` / `gho_*` / `github_pat_*` nếu xuất hiện trong thông báo lỗi. *(Test trong Task 2)*
5. **Tắt `/api/session` trong Production PC App Mode & Tối ưu `Cache-Control`:** Khi `createApp({ staticDistDir })` phục vụ bản build PC App, `GET /` nhúng `<meta name="x-app-session">` với `Cache-Control: no-cache, private` (không dùng `no-store` trên document theo `modern-web-guidance: performance`), `/assets/*` có `Cache-Control: public, max-age=31536000, immutable`, và `GET /api/session` trả `404` để không mở bề mặt lấy token qua JSON. *(Test trong Task 3)*
6. **Hiệu suất UI khi quét/kéo chuột trên 371 ô lưới & hủy giữa chừng `HoldConfirmButton`:** Lia chuột qua các ô chỉ cập nhật floating tooltip (0 re-render trên 371 `<GridCell>`); kéo chuột tô 30 ô liên tiếp chỉ ghi **1 snapshot duy nhất** vào `draftHistory` khi bắt đầu nhấn (`onPaintStrokeStart`); nhả hoặc kéo chuột ra ngoài `HoldConfirmButton` trước `900ms` hủy sạch timer và thu hồi `clip-path` trong `180ms ease-out` mà không kích hoạt action. *(Test & kiểm chứng trong Task 5 & Task 6)*
7. **Post-Implementation `/security-audit` Hardening (`SA-01`..`SA-05`, `HD-01`..`HD-02`):**
   - `SA-01`: Chống Confused Deputy / Ancestor Git Repository Escape trong `getRepoStatus` (bắt buộc tồn tại `path.join(repoPath, '.git')` và `git rev-parse --show-toplevel` trùng `repoPath`).
   - `SA-02`: Yêu cầu `X-App-Session` trên cả các route `GET /api/*` (trừ `/api/health` và dev `/api/session`) và che URL basic-auth credentials trong `remoteUrl` qua `redactSecrets()`.
   - `SA-03`: Áp đặt `MAX_COMMITS_PER_BATCH (5000)`, `MAX_ENTRIES_PER_PLAN (400)` và kiểm tra ngày lịch thực tế (`isValidCalendarDate`) trong `buildCommitPlan()` (`/api/commits/preview`).
   - `SA-04`: Kiểm tra `isValidGitSha` và `isValidBranchName` chống second-order Git flag/ref injection trong `executeCommitPlan`, `undoLastBatch`, và `readHistory`.
   - `SA-05` & `HD-01`..`HD-02`: Chặn NTFS Alternate Data Streams (`:`), trailing dots/spaces trong `validateSafeRepoPath`, thêm `AbortSignal.timeout(15_000)` cho `fetch` ngoại mạng, thêm `form-action 'self'` vào `CSP_POLICY`, và kiểm tra format `sessionToken`.

---

## File Structure

| Thao tác | File | Trách nhiệm duy nhất (Deep Module) |
| :--- | :--- | :--- |
| **Create** | `server/middleware/security.ts` | Security headers (`CSP`, `COOP`, `CORP`, `Permissions-Policy`, `X-Frame-Options`, `nosniff`), `Host` allowlist, `Sec-Fetch-Site` (`same-origin`/`none` only), `Origin` guard, và `timingSafeEqual` `X-App-Session` check |
| **Create** | `server/services/pathGuard.ts` | Deep validator `validateSafeRepoPath` (chặn UNC/device path, root drives, OS dirs, sensitive dot-dirs trong `homedir`, chính `WORKSPACE_ROOT`, và resolve ancestor `realpath` chống symlink/junction) + `redactSecrets` + `AsyncMutex` |
| **Create** | `server/services/ghCliService.ts` | Adapter gọi `gh` CLI qua `execFile` (timeout 15s, TTL cache 15s, zero token exposure, redact lỗi) lấy account info, verified/noreply emails, private GraphQL contributions, repos và `evaluateEmailMatch` |
| **Create** | `server/launcher.ts` | Entry chạy PC App 1-server: bật Express phục vụ `dist/` + API trên `127.0.0.1`, tự mở cửa sổ độc lập Edge/Chrome `--app=http://127.0.0.1:<port>` |
| **Create** | `start-app.bat` | Launcher Windows mở nhanh PC App bằng double-click |
| **Create** | `src/utils/api.ts` | Fetch wrapper đọc `<meta name="x-app-session">` (fallback `GET /api/session` ở Vite dev mode) và tự đính kèm `X-App-Session` trong RAM |
| **Create** | `src/utils/topLayer.ts` | Helper `canTransitionDisplay()`, `supportsTopLayerExit()` và `closeTopLayer()` cho `<dialog>` / `[popover]` theo `modern-web-guidance: animate-to-from-top-layer` |
| **Create** | `src/components/ToastContainer.tsx` | Hệ thống toast Sonner-style (stack tối đa 4, `@starting-style`, CSS transitions interruptible, pause khi hover hoặc `document.hidden`) |
| **Create** | `src/components/HoldConfirmButton.tsx` | Nút nhấn giữ xác nhận (`900ms linear` vào, `180ms ease-out` ra bằng `clip-path: inset(...)`, hỗ trợ bàn phím & hủy an toàn) |
| **Create** | `src/components/AccountBar.tsx` | Top bar gọn (`< 56px`): trạng thái `gh` Keyring, avatar, verified email badge, popover chuyển đổi `gh` / Public / PAT, chọn năm, nút mở `SettingsDrawer` |
| **Create** | `src/components/SettingsDrawer.tsx` | Modal `<dialog>` drawer bên phải: cấu hình 1 repo đích, banner `evaluateEmailMatch` + nút điền nhanh noreply email, chọn nhanh repo từ `gh`, và `<details>` cho khung giờ/template |
| **Create** | `tests/security.test.ts` | Test `node:test` cho `createSecurityMiddleware`, `validateSafeRepoPath` (UNC, root, homedir, workspace root, symlink), `fast-import` payload injection guard, và `AsyncMutex` |
| **Create** | `tests/ghCliService.test.ts` | Test `node:test` cho `getGhAccountStatus`, fallback `404` thiếu scope `user:email`, `ENOENT`, TTL cache, `redactSecrets`, và `evaluateEmailMatch` |
| **Modify** | `package.json` | Thêm scripts `"test"` và `"app"` |
| **Modify** | `server/services/storageService.ts` | Tích hợp `validateSafeRepoPath`, `AsyncMutex`, và atomic file write (`.tmp` + `fs.rename`) cho `.tool-config.json` & `.tool-history.json` |
| **Modify** | `server/services/gitService.ts` | Song song hóa `getRepoStatus` bằng `Promise.all` + gộp `git config --get-regexp`, khóa `AsyncMutex`, validate chặt `PlannedCommit` chống `fast-import` stream injection, xử lý `stdin` backpressure |
| **Modify** | `server/index.ts`, `server/routes/github.ts`, `server/routes/repo.ts`, `server/routes/commits.ts` | Gắn `createSecurityMiddleware`, static `dist/` serving với `<meta name="x-app-session">` injection & chuẩn `Cache-Control`, tắt `/api/session` khi có `staticDistDir`, thêm `/api/github/account` và `/api/github/repos` |
| **Modify** | `src/types/contribution.ts`, `src/styles/github-dark.css`, `src/App.tsx`, `src/components/ContributionGraph.tsx`, `src/components/PaintToolbar.tsx`, `src/components/AutoFillModal.tsx`, `src/components/CommitPreviewPanel.tsx` | Bố cục content-first, `<GridCell>` memoized + event-delegated instant tooltip (0 grid re-render khi hover), stroke-batched undo, CSS containment, và trọn bộ motion polish từ `desogn-emil` & `modern-web-guidance` |

---

### Task 1: Deep Security Guards (`pathGuard`, `AsyncMutex`, `security` Middleware) & Git Fast-Import Hardening

**Files:**
- Modify: `package.json`
- Create: `server/services/pathGuard.ts`
- Create: `server/middleware/security.ts`
- Modify: `server/services/storageService.ts`
- Modify: `server/services/gitService.ts`
- Modify: `server/index.ts`
- Modify: `server/routes/repo.ts`
- Modify: `server/routes/commits.ts`
- Test: `tests/security.test.ts`

**Interfaces:**
- Consumes: `express`, `node:crypto`, `node:fs`, `node:path`, `node:os`
- Produces:
  - `server/services/pathGuard.ts`:
    - `validateSafeRepoPath(rawPath: string, workspaceRoot?: string): string`
    - `redactSecrets(text: string): string`
    - `class AsyncMutex { runExclusive<T>(fn: () => Promise<T>): Promise<T> }`
    - `repoMutex: AsyncMutex`
  - `server/middleware/security.ts`:
    - `createSecurityMiddleware(options: { sessionToken: string; allowedOrigins: Set<string>; allowedHosts: Set<string> }): express.RequestHandler`
  - `server/services/gitService.ts`:
    - `MAX_COMMITS_PER_BATCH = 5000`
    - `validatePlannedCommit(commit: PlannedCommit, todayStr: string): PlannedCommit`
  - `server/index.ts`:
    - `createApp(options?: { sessionToken?: string; staticDistDir?: string; allowedPorts?: number[] }): { app: express.Express; sessionToken: string }`

- [ ] **Step 1: Thêm script `"test": "tsx --test tests/*.test.ts"` vào `package.json` và viết failing tests trong `tests/security.test.ts`**

```ts
import assert from 'node:assert/strict';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { createApp } from '../server/index.js';
import { AsyncMutex, redactSecrets, validateSafeRepoPath } from '../server/services/pathGuard.js';
import { validatePlannedCommit } from '../server/services/gitService.js';

test('validateSafeRepoPath blocks drive roots, UNC/device paths, OS dirs, sensitive homedir subfolders, and workspace root itself', () => {
  const ws = path.resolve('e:/luyentaphe/portfolio/Tool');
  const blocked = [
    'C:\\',
    'E:\\',
    '\\\\evil.server\\share\\repo',
    '\\\\?\\C:\\Windows',
    'C:\\Windows',
    'C:\\Windows\\System32\\drivers',
    'C:\\Program Files\\MyApp',
    'C:\\ProgramData\\Test',
    'C:\\Users',
    os.homedir(),
    path.join(os.homedir(), '.ssh'),
    path.join(os.homedir(), 'AppData', 'Local'),
    ws,
    path.join(ws, 'src'),
    path.join(ws, 'server'),
  ];
  for (const candidate of blocked) {
    assert.throws(() => validateSafeRepoPath(candidate, ws), /không an toàn|bị chặn|không hợp lệ/i, `Should block ${candidate}`);
  }

  const allowed = validateSafeRepoPath(path.join(ws, 'contribution-repo'), ws);
  assert.equal(allowed, path.join(ws, 'contribution-repo'));
});

test('validatePlannedCommit blocks git fast-import stream injection and invalid offsets', () => {
  assert.throws(
    () =>
      validatePlannedCommit(
        {
          date: '2026-05-01',
          isoTimestamp: '2026-05-01T10:00:00+07:00',
          unixSeconds: 1777604400,
          tzOffsetNoColon: '+0700\ndeleteall',
          message: 'chore: test',
        },
        '2026-11-27'
      ),
    /múi giờ|offset|không hợp lệ/i
  );
});

test('redactSecrets masks GitHub tokens and Bearer headers', () => {
  const dirty = 'Error with token ghp_1234567890abcdefghijklmnopqrstuvwx and Authorization: Bearer gho_abcdef1234567890';
  const clean = redactSecrets(dirty);
  assert.equal(clean.includes('ghp_'), false);
  assert.equal(clean.includes('gho_'), false);
  assert.equal(clean.includes('<REDACTED>'), true);
});

test('AsyncMutex serializes concurrent operations in strict FIFO order', async () => {
  const mutex = new AsyncMutex();
  const order: number[] = [];
  await Promise.all([
    mutex.runExclusive(async () => {
      await new Promise((r) => setTimeout(r, 25));
      order.push(1);
    }),
    mutex.runExclusive(async () => {
      order.push(2);
    }),
  ]);
  assert.deepEqual(order, [1, 2]);
});
```

  Bổ sung thêm test HTTP cho `createApp({ sessionToken: 'test-secret-token-1234567890' })` trong cùng file `tests/security.test.ts` xác nhận:
  - `Host: evil.example:3001` → `403`.
  - `Sec-Fetch-Site: cross-site` hoặc `Sec-Fetch-Site: same-site` (từ `Origin: http://localhost:8080`) trên `/api/commits/execute` hoặc `/api/session` → `403` kèm header `Vary: Sec-Fetch-Dest, Sec-Fetch-Mode, Sec-Fetch-Site`.
  - `POST /api/repo/config` thiếu hoặc sai độ dài `X-App-Session` → `403` (không ném `500 RangeError`).
  - `GET /api/health` với `Host: 127.0.0.1:3001` trả đủ `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Cross-Origin-Resource-Policy: same-origin`, `Cross-Origin-Opener-Policy: same-origin`, `Permissions-Policy`, và `Content-Security-Policy` chứa `frame-ancestors 'none'; object-src 'none'; base-uri 'none'`.

- [ ] **Step 2: Chạy test xác nhận FAIL**
  Run: `npm test`
  Expected: FAIL (`Cannot find module '../server/services/pathGuard.js'`).

- [ ] **Step 3: Implement `server/services/pathGuard.ts` và `server/middleware/security.ts`**
  - Trong `server/services/pathGuard.ts`:
    - `validateSafeRepoPath(rawPath, workspaceRoot = process.cwd())`:
      - Từ chối chuỗi rỗng, chứa `\0` hoặc ký tự điều khiển, đường dẫn UNC/device (`/^\\\\/`, `/^\/\//`), hoặc tên thiết bị Windows (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`).
      - Chuẩn hóa bằng `path.resolve(trimmed)` và tìm thư mục cha gần nhất đã tồn tại để gọi `fs.realpathSync.native` nhằm giải mã NTFS junction/symlink trước khi kiểm tra.
      - Chặn mọi gốc ổ đĩa (`resolved === path.parse(resolved).root`), thư mục hệ thống (`windows`, `system32`, `syswow64`, `program files`, `program files (x86)`, `programdata`, `recovery`, `$recycle.bin`, `system volume information`), gốc `users`, gốc `os.homedir()`, các thư mục nhạy cảm dưới `homedir` (`.ssh`, `.gnupg`, `.aws`, `.azure`, `.kube`, `.gemini`, `.config`, `appdata`), và chính `workspaceRoot` hoặc các thư mục mã nguồn của tool (`src`, `server`, `node_modules`, `dist`, `tests`, `.agents`, `docs`).
    - `redactSecrets(text)`: thay thế `/(?:gh[pousr]_[A-Za-z0-9_]{8,}|github_pat_[A-Za-z0-9_]{8,}|Bearer\s+[^\s"']+)/gi` bằng `'<REDACTED>'`.
    - `AsyncMutex`: hàng đợi Promise nhẹ không dùng thư viện ngoài.
  - Trong `server/middleware/security.ts`:
    - Đặt `Vary: Sec-Fetch-Dest, Sec-Fetch-Mode, Sec-Fetch-Site` và bộ security headers (`CSP`, `COOP: same-origin`, `CORP: same-origin`, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Permissions-Policy: camera=(), geolocation=(), microphone=(), payment=(), usb=()`).
    - Kiểm tra `Host` thuộc `allowedHosts` (`127.0.0.1:<port>`, `localhost:<port>`).
    - Kiểm tra `Sec-Fetch-Site`: chỉ cho phép không có header (local CLI/test), `'same-origin'`, hoặc `'none'` (hoặc `'cross-site'` chỉ khi `req.method === 'GET' && req.get('Sec-Fetch-Mode') === 'navigate' && req.path === '/'`). Chặn cả `'same-site'` trên `/api/*` để ngăn ứng dụng khác trên port khác của `localhost` gọi API.
    - Kiểm tra `Origin` (nếu có): phải thuộc `allowedOrigins`.
    - Với mọi method thay đổi trạng thái (`POST`, `PUT`, `PATCH`, `DELETE`) trên `/api/*`, so sánh `req.header('x-app-session')` với `sessionToken` bằng `Buffer.byteLength` + `crypto.timingSafeEqual`.

- [ ] **Step 4: Nâng cấp `storageService.ts`, `gitService.ts`, `server/index.ts`, `repo.ts`, `commits.ts`**
  - Trong `storageService.ts`: dùng `validateSafeRepoPath` trong `sanitizeConfig`, ghi file atomic qua `.tmp-${process.pid}-${Date.now()}` + `fs.rename`, và bọc `writeConfig`, `appendBatch`, `popBatchById` trong `storageMutex`.
  - Trong `gitService.ts`:
    - Gọi `validateSafeRepoPath` ở đầu mọi hàm public (`getRepoStatus`, `initDedicatedRepo`, `updateLocalAuthor`, `executeCommitPlan`, `undoLastBatch`).
    - Tối ưu `getRepoStatus`: sau khi kiểm tra tồn tại và `--is-inside-work-tree`, dùng `Promise.all` chạy song song các lệnh đọc `HEAD`, `symbolic-ref`, `config --get-regexp ^(user\.(name|email)|remote\.origin\.url)$`, `ls-files`, và `rev-list --count HEAD` (giảm từ 8 lần spawn nối tiếp xuống 1 đợt song song).
    - Trong `executeCommitPlan`: kiểm tra `commits.length <= MAX_COMMITS_PER_BATCH (5000)`, gọi `validatePlannedCommit` cho từng commit (bắt buộc `tzOffsetNoColon` khớp `/^[+-]\d{4}$/`, `unixSeconds` nguyên dương, message strip `\r\n\0` và `<= 200` ký tự), bọc quá trình ghi `git fast-import` và ` undoLastBatch` trong `repoMutex`, xử lý `stdin.write` backpressure (`once('drain')`) + `timeout: 30_000`.
  - Trong `server/index.ts`: giảm `express.json({ limit: '1mb' })`, sinh 256-bit `sessionToken = options?.sessionToken ?? crypto.randomBytes(32).toString('hex')`, gắn `createSecurityMiddleware`.

- [ ] **Step 5: Chạy test & typecheck xác nhận PASS**
  Run: `npm test; if ($LASTEXITCODE -eq 0) { npm run typecheck }`
  Expected: Toàn bộ tests trong `tests/security.test.ts` PASS và `typecheck` exit `0`.

---

### Task 2: GitHub CLI (`gh`) Keyring Adapter, TTL Cache, Secret Redaction & Verified Email Matcher

**Files:**
- Create: `server/services/ghCliService.ts`
- Modify: `server/services/githubService.ts`
- Modify: `server/routes/github.ts`
- Test: `tests/ghCliService.test.ts`

**Interfaces:**
- Consumes: `DayContribution`, `ContributionsResponse` từ `server/services/githubService.ts`; `redactSecrets` từ `server/services/pathGuard.ts`
- Produces (`server/services/ghCliService.ts`):
  - `type GhRunner = (args: string[]) => Promise<string>`
  - `interface GitHubAccountStatus { ghInstalled: boolean; authenticated: boolean; login: string | null; name: string | null; avatarUrl: string | null; htmlUrl: string | null; userId: number | null; noreplyEmail: string | null; verifiedEmails: string[]; emailScopeMissing: boolean; error: string | null }`
  - `interface GitHubRepoSummary { fullName: string; name: string; private: boolean; defaultBranch: string; htmlUrl: string; cloneUrl: string; updatedAt: string }`
  - `interface EmailMatchEvaluation { status: 'matched' | 'noreply-matched' | 'mismatch' | 'unknown'; matchedEmail: string | null; suggestedNoreply: string | null; hint: string }`
  - `getGhAccountStatus(options?: { forceRefresh?: boolean; runner?: GhRunner }): Promise<GitHubAccountStatus>`
  - `listGhRepos(options?: { limit?: number; forceRefresh?: boolean; runner?: GhRunner }): Promise<GitHubRepoSummary[]>`
  - `fetchContributionsViaGh(params: { username: string; year: string; runner?: GhRunner }): Promise<ContributionsResponse>`
  - `evaluateEmailMatch(authorEmail: string, account: GitHubAccountStatus): EmailMatchEvaluation`
  - `clearGhCache(): void`

- [ ] **Step 1: Viết failing tests trong `tests/ghCliService.test.ts`**
  Kiểm tra qua injected `GhRunner` (tuân thủ `tdd/mocking.md` — chỉ mock ở system boundary `GhRunner`):
  - `getGhAccountStatus` parse đúng `gh api user` (`id: 241057594`, `login: 'ThuanTran260'`), tính `noreplyEmail = '241057594+ThuanTran260@users.noreply.github.com'`, và khi `gh api user/emails` lỗi HTTP 404 (`needs "user" scope`) vẫn trả `authenticated: true`, `emailScopeMissing: true`, `verifiedEmails: []`.
  - `getGhAccountStatus` dùng TTL cache (gọi lần 2 liên tiếp với default runner không gọi lại CLI trừ khi `forceRefresh: true`).
  - Khi `gh` không cài (`err.code = 'ENOENT'`), trả `ghInstalled: false, authenticated: false` mà không throw.
  - Khi runner ném lỗi chứa chuỗi `gho_secret1234567890`, trường `error` đã được `redactSecrets` che thành `<REDACTED>`.
  - `evaluateEmailMatch` phân loại chính xác 4 trạng thái `'matched'`, `'noreply-matched'`, `'mismatch'`, `'unknown'`.
  - `fetchContributionsViaGh` parse đúng GraphQL `contributionsCollection` từ output JSON của `gh api graphql` với `source: 'gh-cli'` và `includesPrivate: true`.

- [ ] **Step 2: Chạy test xác nhận FAIL**
  Run: `npm test`
  Expected: FAIL (`Cannot find module '../server/services/ghCliService.js'`).

- [ ] **Step 3: Implement `server/services/ghCliService.ts` và tích hợp vào `githubService.ts` + `server/routes/github.ts`**
  - `defaultGhRunner(args)`: gọi `execFileAsync('gh', args, { windowsHide: true, timeout: 15_000, maxBuffer: 8 * 1024 * 1024 })` — tuyệt đối không bao giờ gọi `gh auth token` và không trả token ra ngoài process.
  - Cache in-memory có TTL 15 giây cho `getGhAccountStatus` và 30 giây cho `listGhRepos` (chỉ áp dụng khi dùng default runner để unit test với custom runner luôn cô lập).
  - Mở rộng `ContributionsResponse['source']` thành `'graphql' | 'public-html' | 'gh-cli'`.
  - Thêm routes trong `server/routes/github.ts`:
    - `GET /api/github/account` (hỗ trợ `?refresh=1`)
    - `GET /api/github/repos` (hỗ trợ `?refresh=1`)
    - `POST /api/github/contributions` nhận `{ username, year, authMode?: 'gh' | 'public' | 'pat' }` (mọi thông báo lỗi đi qua `redactSecrets`).

- [ ] **Step 4: Chạy test & typecheck xác nhận PASS**
  Run: `npm test; if ($LASTEXITCODE -eq 0) { npm run typecheck }`
  Expected: Toàn bộ tests trong `tests/security.test.ts` và `tests/ghCliService.test.ts` PASS, `typecheck` exit `0`.

---

### Task 3: Single-Server PC App Mode (`launcher.ts`, `start-app.bat`), Caching Strategy & Session Client (`src/utils/api.ts`)

**Files:**
- Modify: `server/index.ts`
- Create: `server/launcher.ts`
- Create: `start-app.bat`
- Modify: `package.json`
- Create: `src/utils/api.ts`
- Modify: `tests/security.test.ts`

**Interfaces:**
- Consumes: `createApp({ sessionToken, staticDistDir, allowedPorts })` từ Task 1
- Produces:
  - `apiJson<T>(url: string, options?: RequestInit): Promise<T>` trong `src/utils/api.ts`
  - Script `"app": "npm run build && tsx server/launcher.ts"` trong `package.json`

- [ ] **Step 1: Viết failing tests trong `tests/security.test.ts` cho chế độ `staticDistDir` (PC App Mode)**
  - Tạo thư mục tạm chứa `index.html` và `assets/app.abc123.js`, truyền vào `createApp({ staticDistDir, sessionToken })`:
    - `GET /` trả status `200`, HTML có `<meta name="x-app-session" content="${sessionToken}" />`, và header `Cache-Control: no-cache, private` (tuân thủ `modern-web-guidance: performance` — không dùng `no-store` cho document).
    - `GET /assets/app.abc123.js` trả `Cache-Control: public, max-age=31536000, immutable`.
    - `GET /api/session` khi có `staticDistDir` phải trả `404` (tắt endpoint JSON session trong production PC App mode để khóa chặt bề mặt tấn công).
    - `GET /api/session` khi **không** có `staticDistDir` (Vite dev mode) trả `200 { sessionToken }` với `Cache-Control: no-store`.

- [ ] **Step 2: Chạy test xác nhận FAIL**
  Run: `npm test`
  Expected: FAIL ở test `staticDistDir` mới thêm.

- [ ] **Step 3: Cập nhật `server/index.ts`, viết `server/launcher.ts`, `start-app.bat`, `src/utils/api.ts`**
  - Trong `server/index.ts`:
    - Chỉ đăng ký `GET /api/session` khi `!options?.staticDistDir`.
    - Khi có `staticDistDir`: phục vụ `/assets` với `express.static(path.join(staticDistDir, 'assets'), { immutable: true, maxAge: '365d' })`; đọc và cache template `index.html` vào RAM một lần khi khởi động (tránh `fs.readFile` đĩa trên mỗi request), chèn `<meta name="x-app-session" content="${sessionToken}" />` trước `</head>` và phục vụ với `Cache-Control: no-cache, private`.
  - Trong `server/launcher.ts`:
    - Khởi động `createApp({ staticDistDir: path.resolve(process.cwd(), 'dist') })` trên `127.0.0.1:3001` (nếu `EADDRINUSE` thì tự lắng nghe trên port trống `0` và cập nhật `allowedHosts`/`allowedOrigins`).
    - Tìm `msedge.exe` hoặc `chrome.exe` chuẩn trên Windows và mở cửa sổ độc lập `--app=http://127.0.0.1:${port}` (`--new-window`, `windowsHide: true`).
  - Trong `start-app.bat`: kiểm tra `dist\index.html` (tự build nếu chưa có) rồi chạy `npx tsx server/launcher.ts`.
  - Trong `src/utils/api.ts`:
    - Đọc token từ `document.querySelector('meta[name="x-app-session"]')?.getAttribute('content')`; nếu chạy Vite dev (`:5173`) chưa có thẻ meta, gọi 1 lần `GET /api/session` (deduplicate concurrent calls bằng shared Promise) và giữ trong biến module RAM.
    - Tự gắn header `X-App-Session` cho mọi request gửi qua `apiJson`.

- [ ] **Step 4: Chạy test & typecheck xác nhận PASS**
  Run: `npm test; if ($LASTEXITCODE -eq 0) { npm run typecheck }`
  Expected: Toàn bộ tests PASS, `typecheck` exit `0`.

---

### Task 4: Content-First Layout, GitHub Account Bar, Settings Drawer & Sonner-Style Toasts

**Files:**
- Modify: `src/types/contribution.ts`
- Create: `src/utils/topLayer.ts`
- Create: `src/components/ToastContainer.tsx`
- Create: `src/components/AccountBar.tsx`
- Create: `src/components/SettingsDrawer.tsx`
- Modify: `src/App.tsx`

**Interfaces:**
- Consumes: `apiJson` từ `src/utils/api.ts`; `/api/github/account`, `/api/github/repos`, `/api/github/contributions` từ Task 2
- Produces:
  - `src/utils/topLayer.ts`:
    - `canTransitionDisplay(): boolean`
    - `supportsTopLayerExit(): boolean`
    - `closeTopLayer(element: HTMLDialogElement | HTMLElement): Promise<void>`
  - `src/types/contribution.ts`:
    - `AuthMode = 'gh' | 'public' | 'pat'`
    - `GitHubAccountStatus`, `GitHubRepoSummary`, `EmailMatchEvaluation`, `ToastItem`
  - `src/components/ToastContainer.tsx`:
    - `ToastContainer({ toasts, onDismiss }: { toasts: ToastItem[]; onDismiss: (id: string) => void })`
  - `src/components/AccountBar.tsx` & `src/components/SettingsDrawer.tsx`

- [ ] **Step 1: Mở rộng `src/types/contribution.ts` và tạo `src/utils/topLayer.ts`**
  - Cập nhật `src/types/contribution.ts` với `AuthMode`, `GitHubAccountStatus`, `GitHubRepoSummary`, `EmailMatchEvaluation`, `ToastItem`, và `ContributionsResponse['source']` gồm `'gh-cli'`.
  - Viết `src/utils/topLayer.ts` triển khai chính xác `canTransitionDisplay()` probe (phát hiện Firefox bug 1882408), `supportsTopLayerExit()`, và `closeTopLayer(element)` với `data-closing` + `getAnimations({ subtree: true })` theo `modern-web-guidance: animate-to-from-top-layer`.

- [ ] **Step 2: Implement `src/components/ToastContainer.tsx` (Sonner Principles từ `desogn-emil`)**
  - Hiển thị tối đa 4 toast ở góc dưới phải (`role="status"`, `aria-live="polite"`), dùng CSS transitions + `@starting-style` (không dùng `@keyframes` để có thể interrupt mượt).
  - Tự động tạm dừng bộ đếm tự đóng (4.2s) khi người dùng đang hover lên vùng toast hoặc khi `document.hidden === true` (`visibilitychange` listener).
  - Dùng `::before` lấp khoảng hở giữa các toast xếp chồng để giữ trạng thái hover không bị đứt quãng (`desogn-emil`: *"Fill gaps between stacked toasts with pseudo-elements to maintain hover state"*).

- [ ] **Step 3: Implement `src/components/AccountBar.tsx` và `src/components/SettingsDrawer.tsx`**
  - `AccountBar` (single-row compact `< 56px` theo `content-first-noise-reduction` — dưới 12% viewport height):
    - Hiển thị badge kết nối `gh Keyring` + Avatar (`width="24" height="24"` chống CLS) + `@login` khi tài khoản `gh` sẵn sàng, hoặc ô nhập Username nhanh khi ở chế độ `public`/`pat`.
    - Nút mở `<div id="auth-mode-popover" popover="auto">` để chuyển chế độ `GitHub CLI (Keyring)` / `Public Username` / `Session PAT` (tuân thủ `viewport-aware-dropdowns`: **không** gắn `role="menu"` hay `aria-haspopup` lên button-group popover).
    - Bộ chọn năm (`Last year`, `2026`..`2021`), nút `Đồng bộ GitHub`, và nút mở `SettingsDrawer` kèm chấm trạng thái (`Khớp Email & Repo sẵn sàng` vs `Cần kiểm tra`).
  - `SettingsDrawer`:
    - Sử dụng `<dialog className="settings-drawer">` mở bằng `showModal()` và đóng qua `closeTopLayer(dialog)` (bắt cả sự kiện `cancel` khi nhấn `Esc` và click backdrop).
    - Hiển thị thẻ đối chiếu **Git Author Email vs GitHub Account** (`Khớp email xác minh`, `Khớp GitHub noreply email`, hoặc cảnh báo `Lệch email — commit sẽ không lên màu trên GitHub`) kèm nút **1-click Áp dụng GitHub Noreply Email (`241057594+ThuanTran260@users.noreply.github.com`)** vào `git config --local user.email`.
    - Cấu hình 1 repo đích duy nhất + danh sách repo từ `GET /api/github/repos` để copy nhanh lệnh `git remote add origin <url>`.
    - Đặt cấu hình khung giờ (`startHour`, `endHour`) và mẫu commit message vào trong `<details>` thu gọn theo `content-first-noise-reduction`.

- [ ] **Step 4: Cập nhật `src/App.tsx` với Stroke-Batched Undo & Content-First Orchestration**
  - Khi khởi động, gọi song song `Promise.all([apiJson('/api/repo/config'), apiJson('/api/github/account')])`. Nếu `gh` đã đăng nhập và sẵn username, tự động chọn `authMode = 'gh'` và đồng bộ lưới ngay.
  - Sửa triệt để lỗi React state anti-pattern trong `handlePaintCell`:
    - Thêm `handlePaintStrokeStart()` (gọi ở `onPointerDown` hoặc phím `Enter`/`Space` trên ô lưới) chỉ chụp **1 snapshot `draftCounts` duy nhất cho cả nét kéo** vào `draftHistory`.
    - `handlePaintCell(date)` chỉ cập nhật `draftCounts[date]` một cách thuần khiết (pure state update, không gọi `setDraftHistory` lồng bên trong updater).
  - Chuyển toàn bộ thông báo thành công/lỗi sang `ToastContainer` để xóa bỏ hiện tượng nhảy layout (CLS = 0).

- [ ] **Step 5: Chạy typecheck xác nhận PASS**
  Run: `npm run typecheck`
  Expected: exit `0`.

---

### Task 5: High-Performance Grid (`React.memo` + Zero-Rerender Instant Tooltips), `HoldConfirmButton` & CSS Polish

**Files:**
- Create: `src/components/HoldConfirmButton.tsx`
- Modify: `src/components/ContributionGraph.tsx`
- Modify: `src/components/PaintToolbar.tsx`
- Modify: `src/components/AutoFillModal.tsx`
- Modify: `src/components/CommitPreviewPanel.tsx`
- Modify: `src/styles/github-dark.css`

**Interfaces:**
- Consumes: `closeTopLayer` từ `src/utils/topLayer.ts`; `CalendarCell`, `CalendarGrid` từ `src/types/contribution.ts`
- Produces:
  - `HoldConfirmButton({ label, holdingLabel, durationMs, className, disabled, onConfirm })` trong `src/components/HoldConfirmButton.tsx`
  - `ContributionGraph` nhận thêm `onPaintStrokeStart?: () => void`

- [ ] **Step 1: Implement `src/components/HoldConfirmButton.tsx` (Asymmetric Timing từ `desogn-emil`)**
  - Render lớp phủ `.hold-fill-overlay` với `clip-path: inset(0 100% 0 0)` khi nghỉ và `clip-path: inset(0 0 0 0)` khi `isHolding === true`.
  - Khi nhấn giữ (`onPointerDown` chuột trái hoặc `onKeyDown` phím `Space`/`Enter` với `!e.repeat`): bật `isHolding = true` (`transition: clip-path ${durationMs}ms linear`) và đặt timer `durationMs` (mặc định `900ms`).
  - Khi nhả hoặc hủy (`onPointerUp`, `onPointerLeave`, `onPointerCancel`, `onBlur`, `onKeyUp`): xóa timer ngay lập tức và trả `isHolding = false` (`transition: clip-path 180ms ease-out` — thu hồi nhanh gấp 5 lần tốc độ giữ).

- [ ] **Step 2: Tối ưu hiệu suất `src/components/ContributionGraph.tsx` (Memoized `<GridCell>` + Event-Delegated Instant Tooltip)**
  - Tách `<GridCell>` bọc trong `React.memo` với comparator theo `cell.date`, `cell.displayLevel`, `cell.plannedCount`, `cell.existingCount`, `cell.locked`, `cell.inRange` → Khi kéo chuột tô 1 ô, **chỉ đúng 1 `<GridCell>` đó re-render**, 370 ô còn lại không re-render.
  - Loại bỏ `useState<TooltipState>` trên component cha `ContributionGraph`! Thay bằng component con độc lập `<GraphTooltip>` hoặc cập nhật qua DOM ref + event delegation (`onPointerOver` / `onFocus` trên `.graph-weeks` đọc `dataset.date`):
    - Lần hover đầu tiên từ ngoài vào lưới: delay `110ms`, mở với transition `125ms cubic-bezier(0.23, 1, 0.32, 1)` từ `scale(0.96); opacity: 0`.
    - Khi di chuyển giữa các ô liền kề trong lưới (hoặc tái nhập trong `< 350ms`): bật `data-instant="true"` (`transition-duration: 0ms`) để tooltip bám theo con trỏ tức thì ở 120fps mà không kích hoạt bất kỳ lần re-render nào trên 371 ô lưới.

- [ ] **Step 3: Nâng cấp `AutoFillModal.tsx`, `PaintToolbar.tsx`, `CommitPreviewPanel.tsx`**
  - Trong `AutoFillModal.tsx`: tích hợp `closeTopLayer(dialogRef.current)` cho nút Đóng/Hủy, light-dismiss fallback, và sự kiện `cancel` (`Esc`) để đóng modal có exit animation mượt trên mọi trình duyệt.
  - Trong `PaintToolbar.tsx`: thay nút `Xóa hết draft` bằng `<HoldConfirmButton label="Giữ để xóa draft" holdingLabel="Đang xóa..." />`.
  - Trong `CommitPreviewPanel.tsx`: thay nút `Undo đợt vừa tạo` bằng `<HoldConfirmButton label="Giữ để Undo batch" holdingLabel="Đang hoàn tác..." />`.

- [ ] **Step 4: Nâng cấp `src/styles/github-dark.css` theo `desogn-emil` & `modern-web-guidance`**
  - Khai báo custom easing tokens trên `:root`:
    `--ease-out: cubic-bezier(0.23, 1, 0.32, 1); --ease-in-out: cubic-bezier(0.77, 0, 0.175, 1); --ease-drawer: cubic-bezier(0.32, 0.72, 0, 1);`
  - Tactile press & focus-visible (`natural-interactions` + `desogn-emil`):
    - Mọi `.btn`, `.brush-btn`: `transition: transform 150ms var(--ease-out), background-color 150ms ease, border-color 150ms ease, box-shadow 150ms var(--ease-out);` và `:active:not(:disabled) { transform: scale(0.97); }`.
    - `:where(a, button, input, select, textarea, summary, [tabindex]):focus-visible { outline: 2px solid var(--accent-blue); outline-offset: 2px; }` (tương phản > 3:1 trên nền `#0d1117`).
  - Lưới contribution & CSS Containment (`performance` + `desogn-emil`):
    - `.graph-card { contain: layout style paint; }`
    - `.preview-table-wrap { content-visibility: auto; contain-intrinsic-block-size: auto 260px; }`
    - Bọc `.contrib-cell:hover` trong `@media (hover: hover) and (pointer: fine)` và bỏ `transform: scale(1.18)` gây giật khi quét nhanh, thay bằng viền sáng sắc nét `outline: 1px solid rgba(230, 237, 243, 0.85)`.
  - Top-layer `<dialog>` & `[popover]` (`animate-to-from-top-layer` + `viewport-aware-dropdowns`):
    - Dùng `:is(dialog[open], [popover]:is(:popover-open, .\:popover-open)):where(:not([data-closing]))` với `@starting-style`, tách riêng `transition-behavior: allow-discrete` sau `transition-property: opacity, transform, display, overlay;`.
    - Với `[popover].anchored-popover`, bọc `inset: auto; margin: 0; position-area: block-end span-inline-end; position-try-fallbacks: flip-block, flip-inline;` bên trong `@supports (position-area: block-end)` để trình duyệt không hỗ trợ vẫn căn giữa an toàn thay vì nhảy về `(0, 0)`.
    - Bọc toàn bộ `transform` transitions trong `@media (prefers-reduced-motion: no-preference)` và rút ngắn thời gian fade còn `100ms` trong `@media (prefers-reduced-motion: reduce)`.

- [ ] **Step 5: Chạy test, typecheck & build xác nhận PASS**
  Run: `npm test; if ($LASTEXITCODE -eq 0) { npm run typecheck }; if ($LASTEXITCODE -eq 0) { npm run build }`
  Expected: Toàn bộ tests PASS, `typecheck` & `build` exit `0`.

---

### Task 6: Kiểm Chứng Toàn Diện (Security Audit, Performance Benchmark, E2E PC App & Browser UI)

**Files:**
- Verify only (dọn sạch mọi thư mục repo tạm sau khi kiểm thử)

- [ ] **Step 1: Chạy toàn bộ Automated Tests, Typecheck & Production Build**
  Run: `npm test; if ($LASTEXITCODE -eq 0) { npm run typecheck }; if ($LASTEXITCODE -eq 0) { npm run build }`
  Expected: 100% tests trong `tests/security.test.ts` và `tests/ghCliService.test.ts` PASS; `dist/` được sinh sạch sẽ.

- [ ] **Step 2: Quét tĩnh bảo mật (Static Security Gate)**
  Run: `Select-String -Path "server\**\*.ts","server\*.ts","src\**\*.ts","src\**\*.tsx" -Pattern "git\s+push|['`\"]push['`\"]|reset.*--hard|git\s+clean|localStorage"`
  Expected: `0` kết quả khớp (không có `git push`, `reset --hard`, `git clean`, hay `localStorage`).

- [ ] **Step 3: Kiểm thử End-to-End Single-Server PC App & Benchmark `getRepoStatus` / `fast-import`**
  - Khởi động server ở chế độ PC App (`staticDistDir: 'dist'`) và kiểm chứng tự động:
    - `GET /` trả HTML có `<meta name="x-app-session">`, `Cache-Control: no-cache, private` và đầy đủ security headers (`CSP`, `COOP`, `CORP`, `X-Frame-Options`, `nosniff`, `Permissions-Policy`).
    - `GET /api/session` trả `404` ở chế độ PC App.
    - `POST /api/commits/execute` bị chặn `403` khi thiếu `X-App-Session`, khi `Sec-Fetch-Site: cross-site`, hoặc khi `Sec-Fetch-Site: same-site`.
    - `GET /api/github/account` kết nối thành công tài khoản `gh` (`ThuanTran260`), tính đúng `241057594+ThuanTran260@users.noreply.github.com`, không lộ token, và lần gọi thứ 2 (TTL cache hit) phản hồi trong `< 5ms`.
    - Thực thi luồng `init -> preview -> execute -> undo` trên repo tạm và đo thời gian `getRepoStatus` song song.

- [ ] **Step 4: Kiểm thử trực quan trên trình duyệt (Browser Subagent)**
  - Mở `http://127.0.0.1:3001/` xác nhận:
    - Zero console/page errors.
    - `AccountBar` gọn `< 56px` hiển thị `@ThuanTran260` (`gh Keyring`).
    - Lia chuột qua lưới hiển thị instant tooltip mượt, kéo tô nhiều ô và bấm `Hoàn tác nét vẽ` hoàn tác trọn cả nét kéo trong 1 lần bấm.
    - Mở/đóng `SettingsDrawer` (kiểm tra thẻ đối chiếu email + nút áp dụng noreply email) và `AutoFillModal`.
    - Kiểm tra `HoldConfirmButton` (nhấn nhả nhanh không xóa, nhấn giữ đủ `900ms` mới thực thi).
    - Chụp ảnh màn hình giao diện hoàn chỉnh.
