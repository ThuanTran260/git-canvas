# Audit `server/` + `tests/` (read-only)

## 1. Tóm tắt

- `npm test` 55/55 pass, `tsc` server sạch; không có lỗi critical.
- 3 lỗi high: bỏ qua kiểm tra `X-App-Session` bằng path viết hoa (`/API/...`); `git` gọi theo tên với `cwd` do user chọn (nghi chạy `git.exe` cài sẵn trong repo, unverified); luồng tạo/hoàn tác commit không có test nào phía Express.
- Nhóm medium chủ yếu: guard push có thể bị lách hoặc fail-open, mất history/config, thiếu error handler, giới hạn body 1 MB.
- Findings dựa trên đọc source (kèm Express 4.22.3 trong `node_modules`); chưa gửi request thật hay viết PoC vì ngoài danh sách lệnh được phép.

## 2. Lệnh đã chạy + kết quả thật

- `npm test` → exit 0; `tests 55`, `suites 20`, `pass 55`, `fail 0`, `cancelled 0`, `skipped 0`, `todo 0`, `duration_ms 8526`.
- `npx tsc -p tsconfig.server.json --noEmit` → exit 0, không có output.
- Sau `npm test`, `git status --short` báo `M src-tauri/gen/schemas/desktop-schema.json` và `windows-schema.json`. Test/tsc không chạy cargo, nên nhiều khả năng do worker khác build trên cùng checkout (unverified). Tôi không đụng vào.

## 3. Findings (theo severity)

### High

- **H1** `server/middleware/security.ts:51` — `isApiRequest` so khớp phân biệt hoa thường, còn Express mount route không phân biệt (`express/lib/application.js:147`, `router/index.js:476`). Kịch bản: `POST /API/repo/push` không có `X-App-Session` vẫn vào router và push repo đang cấu hình; Host/Origin/Sec-Fetch-Site vẫn chặn trình duyệt hiện đại, nhưng lớp token bị bỏ qua hoàn toàn. Sửa: `req.path.toLowerCase()` (hoặc bật `case sensitive routing`) + test hồi quy.
- **H2** (unverified) `server/services/gitService.ts:74`, `:603`, `:731` — spawn `'git'` không dùng đường dẫn tuyệt đối, `cwd` là thư mục user chọn; libuv trên Windows tìm exe trong `cwd` trước `PATH`. Kịch bản: repo tải về có `git.exe` ở gốc, chỉ cần xem status là chạy file đó. Sửa: resolve `git.exe` tuyệt đối một lần (Rust đã có `resolve_cli_binary`) hoặc set `NoDefaultCurrentDirectoryInExePath=1`.
- **H3** `tests/` (không file nào gọi `executeCommitPlan`, `undoLastBatch`, `/api/commits/*` ở nhánh thành công) — fast-import, ghi history, reset/`update-ref -d` không được test phía Express (Rust có `src-tauri/src/git.rs:1389`). Kịch bản: undo reset sai SHA mà suite vẫn xanh. Sửa: test integration trên repo tạm: execute → undo (unborn và có parent) → từ chối khi HEAD đổi.

### Medium

- **M1** `server/services/gitService.ts:462`, `:591-606` — chỉ validate `remote.origin.url` (giá trị cuối), nhưng `git push origin` dùng `pushurl`, `url.*.insteadOf` và mọi `url` khi có nhiều giá trị. Kịch bản: config có `pushurl` trỏ host khác → vẫn qua guard "chỉ GitHub". Sửa: validate toàn bộ output `git remote get-url --push --all origin`.
- **M2** `server/services/gitService.ts:470-472`, `:579` — `ls-files` lỗi (timeout 10s, quá `maxBuffer` 16 MB) → `trackedFileCount = 0`. Kịch bản: repo thật rất lớn, working tree sạch → guard "repo trống" cho qua và push. Sửa: fail-closed khi bất kỳ lệnh status nào lỗi; kiểm tra tree bằng `git ls-tree HEAD`.
- **M3** `server/services/gitService.ts:824-867` — execute không yêu cầu repo chuyên dụng/trống (chỉ push có guard). Kịch bản: chọn nhầm project thật → hàng nghìn empty commit vào nhánh đang làm. Sửa: áp cùng guard tracked-file cho execute.
- **M4** `server/services/storageService.ts:219-221`, `:227-229`, `:152-154` — mọi lỗi đọc/parse trả `[]` hoặc config mặc định, lần ghi sau đè lên. Kịch bản: `.tool-history.json` hỏng một ký tự → execute tiếp theo xóa toàn bộ history cũ. Sửa: chỉ fallback khi `ENOENT`; lỗi khác thì throw hoặc backup file.
- **M5** `server/services/gitService.ts:878-891` — commit đã tạo rồi mới `appendBatch`; ghi lỗi thì trả 400. Kịch bản: disk full/EPERM → user bấm lại, commit nhân đôi, không undo được đợt đầu. Sửa: ghi record "pending" trước hoặc rollback ref khi ghi lỗi.
- **M6** `server/services/gitService.ts:935-943` — undo không kiểm tra batch đã push. Kịch bản: push rồi undo → local lùi sau remote, đợt commit mới bị từ chối non-fast-forward (tool không force), contribution vẫn còn trên GitHub. Sửa: từ chối khi `afterHeadSha` đã nằm trong upstream.
- **M7** `server/index.ts:72` vs `gitService.ts:17` — body limit `1mb` nhưng cho 5000 commit (~126 byte khung + message mỗi commit, ước tính). Kịch bản: template dài hơn ~80 byte, 5000 commit → preview được, execute trả 413 HTML. Sửa: nâng limit (≥3mb) cho `/api/commits/execute`.
- **M8** `server/index.ts:72-87` — không có error handler. Kịch bản: JSON hỏng hoặc 413 → Express trả HTML kèm stack trace, lộ đường dẫn cài đặt (khi `NODE_ENV` không phải `production`), UI chỉ hiện `HTTP 400`. Sửa: handler cuối trả `{ error }` đã redact, giữ `err.status`.
- **M9** `server/services/gitService.ts:602-627` — push timeout 30s, không set `GIT_TERMINAL_PROMPT=0`, không xét `err.killed`. Kịch bản: credential prompt hoặc mạng chậm → bị kill, lỗi "Command failed" khó hiểu, tiến trình con có thể còn sống sau khi nhả mutex (phần này unverified). Sửa: tắt prompt, báo timeout rõ, kill cả process tree.
- **M10** (unverified runtime) `server/services/gitService.ts:437-465`, `:603` — chạy git trong repo bất kỳ vẫn tôn trọng `core.fsmonitor`, hooks, `core.sshCommand` của repo đó. Kịch bản: repo có `.git/config` độc → `git status` chạy lệnh tùy ý. Sửa: thêm `-c core.fsmonitor=false -c core.hooksPath=NUL`.
- **M11** `server/index.ts:78-83`, `:136-140` — `/api/session` (dev) và `GET /` (static) phát token cho mọi client trên loopback. Kịch bản: user khác/tiến trình khác trên cùng máy lấy token rồi tạo commit/push bằng credential của bạn; token chỉ chống được tấn công từ trình duyệt. Sửa: token bootstrap một lần qua URL launcher, hoặc ghi rõ giới hạn threat model.
- **M12** `tests/contractVectors.test.ts:85-91`, `tests/fixtures/contract-vectors.json:58-115` — TS bỏ qua `referenceUnixNow` (Rust dùng, `git.rs:1171`), regex chấp nhận mọi lý do, fixture không có commit hợp lệ. Kịch bản: máy có giờ trước 2026-11-28 → vector "message rỗng/quá dài" pass vì lỗi timestamp; validator từ chối tất cả cũng pass. Sửa: inject `now`, mỗi vector có `expectedError`, thêm vector hợp lệ.
- **M13** `tests/apiTransport.test.ts:70-249` — chỉ so mapping TS với kỳ vọng viết trong TS, không đối chiếu `#[tauri::command]` hay route Express; payload `:95` dùng `timestampIso` (field thật là `isoTimestamp`). Kịch bản: đổi tên tham số Rust hoặc route Express → test vẫn xanh, app hỏng. Sửa: fixture request/response dùng chung, test cả Rust lẫn Express.
- **M14** `tests/fixtures/contract-vectors.json` — các nhóm hiện có được cả TS và Rust đọc, nhưng không khóa `buildCommitPlan`, sanitize config, branch/SHA, shape JSON trả về, thông báo lỗi. Kịch bản: hai backend lệch clamp giờ hoặc tên field mà không ai biết. Sửa: bổ sung các nhóm vector này.
- **M15** `tests/security.test.ts:461-485` — chỉ thử thiếu token và token sai độ dài; không thử sai nhưng cùng độ dài, không thử biến thể path. Kịch bản: bỏ `timingSafeEqual`, chỉ so độ dài → suite vẫn pass; H1 không bị bắt. Sửa: thêm 2 case.

### Low

- **L1** `gitService.ts:655-658`, `:701-702` — kiểm tra `length` trước khi filter; `messageTemplates: ["  "]` → `templates[NaN]` → TypeError (400 khó hiểu). Sửa: filter rồi mới fallback.
- **L2** `gitService.ts:701` — index `(planned.length + i)` tăng bước 2: 2 template thì cả ngày dùng một message (Rust giống hệt, `git.rs:494`). Sửa: dùng `planned.length`.
- **L3** `gitService.ts:731`, `:742-748` — fast-import thiếu `--done` nên stream đứt giữa chừng (server bị tắt) vẫn có thể cập nhật ref; khi timeout thì reject trước khi process thoát. Sửa: thêm `--done`, chờ `close` sau `kill()`.
- **L4** `gitService.ts:505-538` — init và author không nằm trong `repoMutex`. Kịch bản: đổi author trong lúc execute/request song song → lỗi `could not lock config file`. Sửa: bọc mutex.
- **L5** `gitService.ts:929-943` — check HEAD rồi mới reset (TOCTOU với git bên ngoài). Sửa: `git update-ref refs/heads/<b> <before> <after>`.
- **L6** (unverified) `gitService.ts:477-480`, `:599-600` — đổi remote vẫn giữ upstream ref cũ → `aheadCount`/`pushedCommitCount` có thể bằng 0 với remote mới. Sửa: xóa tracking ref khi `set-url`.
- **L7** `gitService.ts:182-190` — `unixSeconds` không đối chiếu `date`. Kịch bản: client gửi `date` quá khứ nhưng timestamp khác → history `firstDate/lastDate` sai. Sửa: kiểm tra khớp ngày theo offset.
- **L8** `routes/repo.ts:79-80` — lưu config trước khi init. Kịch bản: init lỗi → config trỏ vào repo hỏng. Sửa: init xong mới ghi.
- **L9** `routes/repo.ts:43-49`, `storageService.ts:119-128` — sai kiểu (`startHour: "abc"`, `githubUsername: 5`) trả 200 và reset về mặc định. Sửa: validate, trả 400.
- **L10** `routes/commits.ts:61`, `:97`, `routes/repo.ts:91` — `repoPath` không phải string → TypeError nội bộ lộ ra response. Sửa: check `typeof` như route `/push`.
- **L11** `routes/commits.ts:89`, `routes/github.ts:41`, `:63` — lỗi server/upstream đều 400; 404 suy từ chuỗi con nên username chứa `404` bị map sai. Sửa: error class mang status (404/502/504/500).
- **L12** `services/ghCliService.ts:89-91` — regex `404|403` khớp cả rate limit. Kịch bản: 403 rate limit bị báo "thiếu scope email" và nuốt lỗi. Sửa: khớp thông báo scope cụ thể.
- **L13** `services/pathGuard.ts:155-167` (unverified SMB) — `\/host\share` lọt check UNC đầu và bị `realpathSync` trước khi chặn → có thể mở SMB, lộ NTLM hash. Sửa: `/^[\\/]{2}/`.
- **L14** `services/pathGuard.ts:34-43` — không chặn `.git`, `scripts`, `public`, `build`, `release` của tool. Sửa: chặn mọi thứ dưới app root trừ `contribution-repo`.
- **L15** `launcher.ts:17-26` — port 3001 bận thì mở instance thứ hai dùng chung config/history, mutex chỉ trong RAM → lost update; `EACCES` (port bị Windows reserve) không fallback. Sửa: phát hiện instance cũ hoặc file lock; fallback cả `EACCES`.
- **L16** `launcher.ts:83-100` — Ctrl+C lần hai bị bỏ qua, `server.close` chờ connection còn mở thì không thoát được. Sửa: lần hai `process.exit`, thêm timeout `closeAllConnections()`.
- **L17** `index.ts:75`, `:152` — `/api/health` luôn báo port 3001 dù bind port khác; `listen` ở dev không xử lý `EADDRINUSE` (crash stack trace). `index.ts:68` option `allowEphemeralPortSync` không được dùng.
- **L18** `tests/ghCliService.test.ts:446-466` — assertion vô nghĩa: lỗi username không bao giờ chứa token. Sửa: ép lỗi có chứa token (mock `fetch`).
- **L19** `tests/ghCliService.test.ts:469-492` — gọi `gh` và mạng thật bằng tài khoản user, kết quả phụ thuộc môi trường, có thể chờ tới timeout. Sửa: cho inject runner qua `createApp`.
- **L20** `tests/security.test.ts:307`, `tests/pushAndStatus.test.ts:147-149` — tạo repo tạm ngay gốc dự án (không có trong `.gitignore`), đọc `.tool-history.json` thật, phụ thuộc global git config (gpgsign/hooks). Sửa: dùng thư mục tạm cô lập và `GIT_CONFIG_GLOBAL`.
- **L21** Chưa có test: parser public HTML và GraphQL PAT (`githubService.ts:162-298`), `launcher.ts`, body JSON hỏng/413, đường thành công của `/api/repo/config`, `/init`, `/author`.

## 4. Điểm tốt đáng giữ

- Bind `127.0.0.1`; allowlist Host + Origin + Sec-Fetch-Site; `timingSafeEqual`; CSP và security headers đầy đủ.
- `execFile`/`spawn` không qua shell; chặn `gh auth token`; PAT không ghi đĩa.
- fast-import framing bằng byte length, sanitize identity/message; không bao giờ `--force`; undo kiểm tra branch + HEAD.
- Ghi file atomic + mutex; path guard resolve junction trước khi chặn.
- Contract vectors dùng chung một file cho cả TS và Rust.
