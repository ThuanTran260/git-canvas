# Audit frontend (`src/`, `index.html`, `public/`) — task_7683afb84e5d

## 1) Tóm tắt
- `tsc` và `build:client` đều pass. Không thấy lỗi critical, không thấy đường XSS, không có `any`.
- 2 lỗi **high** đều làm vô hiệu khóa "Chỉ tô ô trống": commit có thể được tạo trên ngày đã có contribution.
- 12 lỗi **medium** (1 chưa kiểm chứng): race/state cũ, lỗi bị nuốt, session token cache, a11y.
- Findings dựa trên đọc code và đối chiếu backend; **chưa tái hiện bằng cách chạy UI**.

## 2) Lệnh đã chạy + kết quả thật
- `npx tsc --noEmit` → **PASS** (exit 0, không output). Chỉ cover `src` và `vite.config.ts`.
- `npm run build:client` → **PASS** (exit 0): `49 modules transformed`, `index-CFhDQvYA.js 304.52 kB (gzip 93.83)`, `index-ageumMfr.css 32.62 kB`, `core-DV6XEvTN.js 0.10 kB`, `built in 959ms`. Ghi lại `build/icon.*`, `public/favicon.ico`, `public/icon-*.png`, `dist/`; `git status` không báo thay đổi ở `public/`.
- `git status` có `M src-tauri/gen/schemas/{desktop,windows}-schema.json` và thư mục `_temp-push-*` (đã có trước khi tôi chạy build; nhiều khả năng do worker khác, unverified). Lần check cuối `_temp-push-*` đã biến mất, 2 file schema vẫn modified.

## 3) Findings

### Critical
Không có.

### High
- **H1** `src/App.tsx:316-321` (+ `src/components/ContributionGraph.tsx:264`): `plannedEntries` không lọc ô `locked`. Kịch bản: tô trước khi Fetch (hoặc khi tắt khóa), sau đó Fetch/bật khóa → ngày đã có contribution vẫn vào preview/commit, và không xóa riêng được vì ô khóa bỏ qua click. Fix: dựng `plannedEntries` từ cell không `locked` (hoặc prune draft khi `fetchedDays`/`onlyEmptyCells` đổi).
- **H2** `src/App.tsx:303,380-390,824`: `syncResult` không gắn với username/năm đang chọn và không bị xóa khi đổi. Kịch bản: đổi sang 2024, request đang chạy hoặc lỗi → header ghi tổng của "last year" là "contributions in 2024", mọi ô 2024 thành trống và mở khóa, Auto-fill điền đè ngày đã có; đổi username không Fetch thì khóa theo dữ liệu user cũ. Chưa Fetch lần nào thì khóa cũng không bảo vệ gì. Fix: chỉ dùng `syncResult` khi khớp `year` + username; chặn/cảnh báo preview, Auto-fill khi chưa có dữ liệu khớp.

### Medium
- **M1** `src/App.tsx:461-506`: lưới và toolbar không khóa khi `busy`. Tô trong lúc preview đang chạy → `setPreview(res)` cài preview cũ, Execute tạo commit khác draft đang thấy; tô trong lúc execute → bị `setDraftCounts({})` xóa. Fix: version draft, bỏ response cũ; khóa paint khi busy.
- **M2** `src/App.tsx:413-443`: đổi giờ/template/repo không xóa `preview`, đổi repo không xóa `lastCreatedBatch`. Execute dùng giờ/message cũ; hộp lệnh hiện `cd` repo A với trạng thái remote của repo B. Fix: `setPreview(null)` + `setLastCreatedBatch(null)` tương ứng.
- **M3** `src/components/CommitPreviewPanel.tsx:42,52` + `src/App.tsx:741-749`: `confirmLargeBatch` chỉ reset khi bấm nút preview trong panel hoặc execute thành công. Tick xác nhận, tô thêm, tạo preview từ stepper → batch >500 mới đã được tick sẵn. Fix: reset checkbox khi `preview` đổi.
- **M4** `src/App.tsx:171-175`: lỗi `/api/repo/config` và `/api/github/account` bị `.catch(() => null)`. Server chưa chạy/repo path hỏng → UI hiện `...`, form default, không thông báo, không retry; lưu khung giờ lúc này có thể ghi đè config bằng default. Fix: toast lỗi + nút thử lại, disable lưu khi chưa load config.
- **M5** `src/App.tsx:186-196`: boot luôn fetch `'last-year'` sau khi chờ account. Trong lúc chờ (gh chậm) user chọn 2024 hoặc Fetch user khác → boot chạy sau, thắng `seq`, đè auth mode/username/dữ liệu; lưới 2024 nhận dữ liệu last-year. Fix: bỏ auto-fetch nếu user đã tương tác (`syncSeqRef`/dirty flag).
- **M6** `src/utils/api.ts:218-221`: session token cache vĩnh viễn. `tsx watch` restart server (token mới, `server/index.ts:38`) → mọi call 403 "Thiếu hoặc sai mã phiên" đến khi reload. Fix: gặp 403 session thì xóa cache, lấy lại `/api/session` và retry 1 lần.
- **M7** `src/App.tsx:252-258` + `233-250`: "Làm mới trạng thái gh" gọi `setRepos([])` và reset ref, nhưng không dependency nào của effect đổi → danh sách repo trống đến khi mở Settings. `loadRepos` (216-230) cũng không có seq guard nên response tài khoản cũ có thể ghi đè. Fix: gọi `loadRepos(true)` sau refresh, thêm request seq.
- **M8** `src/components/CommitPreviewPanel.tsx:46-49`: Undo vẫn bật sau khi batch đã push. Undo chỉ reset local, commit vẫn trên GitHub, local tụt sau remote, lần push sau dễ bị non-fast-forward; toast không cảnh báo. Fix: chặn hoặc cảnh báo khi `hasUpstream && aheadCount < latestBatch.commitCount`.
- **M9** `src/components/SettingsDrawer.tsx:144-156`: effect theo `config`/`status` reset cả form. Gõ author chưa lưu rồi bấm "Lưu khung giờ" → mất. Ngược lại, sửa đường dẫn chưa gắn rồi "Lưu Author Local" → ghi vào repo cũ (`src/App.tsx:451`). Fix: chỉ sync field đã đổi/chưa dirty; disable lưu author khi path lệch.
- **M10** `src/components/ContributionGraph.tsx:81,429-437`: `role="grid"` nhưng mỗi ô một tab stop (~365), không có phím mũi tên; `role="row"` đặt trên cột tuần; ô khóa không có `aria-disabled`. Người dùng bàn phím phải Tab hàng trăm lần mới qua lưới. Fix: roving tabindex + arrow keys, sửa semantics, thêm `aria-disabled`.
- **M11** `src/components/HoldConfirmButton.tsx:83-102`: chỉ kích hoạt bằng giữ pointer/key. Screen reader (browse mode) hoặc switch/voice control chỉ phát `click` → không Push/Undo/Xóa draft được (unverified với AT thật). Fix: `onClick` với `detail === 0` mở bước xác nhận thay thế.
- **M12 (unverified)** `src/main.tsx:13-15`: cửa sổ Tauri `visible:false` chỉ được hiện qua `requestAnimationFrame`. Nếu WebView2 tạm dừng rAF khi ẩn, hoặc bundle lỗi trước dòng này, app chạy mà không có cửa sổ (không thấy fallback trong `src-tauri/src/lib.rs`). Fix: thêm fallback timeout phía Rust hoặc `setTimeout`.

### Low
- **L1** `src/components/ToastContainer.tsx:5,112,136-137`: toast lỗi (stderr git dài) tự tắt sau 4.2s, dùng `role="status"`. Fix: lỗi không auto-dismiss, `role="alert"`.
- **L2** `src/App.tsx:395-411`, `src/utils/autofill.ts:21-23`, `AutoFillModal.tsx:144-161`: ngày tương lai/ngoài năm đang xem vẫn toast "Đã áp dụng" dù không thấy gì; date input không `min`/`max`, gõ năm rất cũ tạo hàng chục nghìn entry. Fix: clamp theo `grid.rangeStart/End`, báo khi 0 ô thay đổi.
- **L3** `src/App.tsx:335-337`: snapshot undo được push cả khi nét vẽ không đổi gì → "Hoàn tác" bấm không thấy tác dụng. Fix: chỉ push khi draft thực sự đổi.
- **L4** `src/components/RepoStatusPanel.tsx:112-120,134-135`: cảnh báo `behindCount > 0` nhưng nút Push vẫn bật. Fix: thêm vào `pushDisabled` hoặc đổi thành cảnh báo mềm.
- **L5** `src/utils/api.ts:103,160`: UI không bao giờ gọi `/api/repo/status`; commit/sửa file ngoài app thì trạng thái cũ, phải reload. Fix: thêm nút/refresh on focus.
- **L6** `src/utils/api.ts:284-308`: không timeout/abort; mất mạng hiện `Failed to fetch` thô; body 2xx rỗng thành `{}` ép kiểu `T`, không validate, không có ErrorBoundary → có thể trắng màn hình. Fix: `AbortSignal.timeout`, throw khi body rỗng, thêm ErrorBoundary.
- **L7** `src/components/CommitPreviewPanel.tsx:114`: lệnh gợi ý dùng `&&`, lỗi parser trên Windows PowerShell 5.1. Fix: tách 2 dòng.
- **L8** `src/components/SettingsDrawer.tsx:611,625,650-655`: xóa ô giờ thành 0; end < start bị nâng ngầm, template rỗng bị thay default mà vẫn báo thành công; feedback nằm đầu drawer, dễ bị cuộn khuất. Fix: validate + báo lỗi cạnh nút.
- **L9** `src/App.tsx:190-196` + `server/routes/github.ts:59`: boot fetch `account.login` làm backend ghi đè `githubUsername` đã lưu. Fix: không persist ở auto-fetch.
- **L10** `public/manifest.webmanifest:1-28`: JSON và kích thước icon đúng, nhưng thiếu `id`, `scope`, `lang`, `description`, icon `maskable`; launcher đổi port ngẫu nhiên khi 3001 bận (`server/launcher.ts:21-22`) nên PWA đã cài trỏ sai origin (unverified). Fix: bổ sung field + maskable.
- **L11** `src/styles/github-dark.css:137-144`: side column sticky không `max-height`, cao hơn cửa sổ 680px thì phần dưới guide khó tới. Kéo để tô trên touch có lẽ không chạy vì thiếu `touch-action`/release pointer capture (`ContributionGraph.tsx:259-273`). Cả hai unverified. Fix: `max-height` + `overflow:auto`; xử lý touch.
- **L12** Dead code: `Icons.tsx:118,157` (`ExternalLinkIcon`, `TrashIcon`); CSS `.graph-workspace`, `.planned-badge`, `.toast-item` (`github-dark.css:828,902,2013`); nhánh Electron `desktopApi` (`api.ts:21,326-328`, `types/contribution.ts:169-179`, còn test ở `tests/apiTransport.test.ts:322`). Fix: xóa kèm test.

## 4) Điểm tốt đáng giữ
- Không `dangerouslySetInnerHTML`/`innerHTML`; tooltip dùng `textContent`; CSP chặt ở cả Express lẫn Tauri.
- PAT chỉ nằm trong React state, gửi qua header/IPC arg, không persist.
- `syncSeqRef` chống response cũ cho contributions; effect listener/timer chính đều có cleanup.
- Một adapter `apiJson` duy nhất, route không map thì throw rõ ràng, lỗi IPC được chuẩn hóa thành `Error`.
- Có label, `focus-visible`, `prefers-reduced-motion`, native `<dialog>`/popover; `strict` TS, không `any`.
