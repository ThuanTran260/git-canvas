# Audit hạ tầng / config / dependencies / docs (task_407be221fe65)

## 1) Tóm tắt
- `npm audit` sạch (0 vulnerability), lockfile khớp `package.json`; version Tauri JS/Rust hiện khớp minor 2.12.
- 1 lỗi high: `package-tauri-win.mjs` sẽ chọn nhầm installer cũ sau lần bump version đầu tiên.
- Medium: `start-app.bat` dò sai thư mục cài đặt, script đóng gói xoá `release/` trước khi build, thiếu README và CI, `gen/schemas` bị track, docs lệch code.
- Không phát hiện script nào vỡ vì path có khoảng trắng (đọc code, chưa chạy).

## 2) Lệnh đã chạy + kết quả thật
- `npm audit --omit=dev`: PASS, `found 0 vulnerabilities` (exit 0). `npm audit`: PASS, `found 0 vulnerabilities` (exit 0).
- `npm outdated`: exit 1 (có gói cũ, không phải lỗi). Current -> Latest: `@tauri-apps/api` 2.12.5->2.13.0, `@tauri-apps/cli` 2.12.6->2.13.0 (bị giữ bởi `~2.12.0`), `express` 4.22.3->5.3.0, `@types/express` 4.17.25->5.0.6, `vite` 6.4.6->8.4.0, `@vitejs/plugin-react` 4.7.0->6.3.0, `typescript` 5.9.3->7.0.2, `@types/node` 22.20.7->26.6.11, `concurrently` 9.2.5->10.0.7. Mọi gói đều `Current == Wanted`.
- `git status`: lúc đầu `working tree clean`; về sau hiện ` M src-tauri/gen/schemas/desktop-schema.json` và ` M .../windows-schema.json` (xem M5). Audit này không chạy lệnh nào ghi vào repo.
- `git log --oneline -20`: 12 commit, HEAD `696a5ac Merge pull request #1`.
- Kiểm tra bổ sung (chỉ đọc): `git ls-files`, `git diff`, `grep`, đọc `installer.nsi` đã sinh sẵn, `node --version` = v24.18.0.
- Không chạy build, test, cargo.

## 3) Findings (theo severity)
Critical: không có.

### High
- **H1** `scripts/package-tauri-win.mjs:11-13,92-99` — Hardcode `1.0.0`; khi có nhiều `*-setup.exe` thì ưu tiên tên chứa `1.0.0`.
  Lỗi: bump `tauri.conf.json` lên 1.0.1, installer 1.0.0 cũ còn trong `bundle/nsis` -> script copy installer CŨ (kèm portable mới), đặt tên 1.0.0, verify vẫn pass.
  Sửa: đọc version từ `tauri.conf.json`, yêu cầu đúng tên `<product>_<version>_x64-setup.exe` (hoặc xoá `bundle/nsis` trước build). (Xác định bằng đọc code, chưa chạy.)

### Medium
- **M1** `start-app.bat:9-10` — Dò `%LOCALAPPDATA%\Programs\GitHub Contribution Filler\`, nhưng NSIS cài vào `$LOCALAPPDATA\${PRODUCTNAME}` (`src-tauri/target/release/nsis/x64/installer.nsi:537`).
  Lỗi: máy đã cài app vẫn rơi xuống `tauri:dev`. Sửa: bỏ `Programs\` (plan Tauri dòng ~439 cũng ghi sai).
- **M2** `scripts/package-tauri-win.mjs:176-185` — Xoá `release/` trước khi build.
  Lỗi: build fail -> mất bản release tốt gần nhất; nếu portable trong `release/` đang chạy (`start-app.bat:5`) thì `rmSync` có thể ném `EPERM` (unverified). Sửa: build xong mới thay `release/`, bắt lỗi file lock.
- **M3** repo root, `start-app.bat:19-27` — Không có `README`/`LICENSE`, không ghi prerequisites (Node, git, gh, Rust, MSVC, WebView2), không kiểm tra `node_modules`.
  Lỗi: clone mới chạy `.bat` -> cả `tauri:dev` lẫn `app` fail, chỉ báo `Startup failed`. Sửa: thêm README (dev/test/dist) và check `node_modules` trong `.bat`.
- **M4** không có `.github/`; `package.json:13,15,17`; `tsconfig.json:19`; `tsconfig.server.json:16` — Không CI; `dist:win` không chạy `typecheck`/`test`; `tests/` và `scripts/` không được typecheck (`tsx` bỏ qua type).
  Lỗi: lỗi type/regression được merge và đóng gói. Sửa: workflow `windows-latest` chạy `npm ci`, `typecheck`, `test`, `cargo test`, `npm audit`; thêm tsconfig cho `tests`.
- **M5** `.gitignore:4`, `src-tauri/gen/schemas/*.json` — File do `tauri-build` sinh ra đang được track.
  Lỗi thật trong phiên này: 2 file bị ghi lại lúc 23:42 -> `git status` báo `M`, `git diff` rỗng (chỉ cảnh báo `LF will be replaced by CRLF`); nguồn ghi có lẽ là build của worker khác (unverified). Sửa: ignore `src-tauri/gen/schemas/` và `git rm --cached`.
- **M6** `src-tauri/Cargo.toml:13,16` vs `package.json:23,29` — Rust để `"2"`, npm khoá `~2.12.0`. Hiện khớp (lock: `tauri` 2.12.7, api 2.12.5, cli 2.12.6).
  Lỗi: `cargo update` kéo `tauri` 2.13 -> Tauri CLI báo lệch minor khi build (unverified). Sửa: đặt `tauri = "~2.12"` hoặc nâng cả hai phía cùng lúc.
- **M7** `src-tauri/tauri.conf.json:5` vs `docs/.../2026-11-29-tauri-rust-windows-app.md:22,123` và spec `:141-142` — Identifier thật là `com.thuantran.github-contribution-filler`, docs ghi `com.thuantran.contributionfiller`.
  Lỗi: tìm sai thư mục `%APPDATA%`; ai "sửa code theo docs" sẽ làm mất config/undo history của bản đã cài. Sửa: cập nhật docs, giữ identifier hiện tại.
- **M8** `.agents/skills/` (29 skill, 732K) — Bộ skill cho AI agent (nhóm mattpocock-style, `security-audit` kèm `.cjs`, `desogn-emil`; nguồn gốc suy từ tên, unverified). App không dùng; chỉ path guard/test/docs nhắc tên thư mục.
  Rủi ro: nội dung bên thứ ba không có license/attribution/lock version; `desogn` sai chính tả. Không thấy secret thật (chỉ token mẫu trong `docs/`). Sửa: gỡ khỏi repo (cài ở user scope), hoặc giữ kèm nguồn + license. Giữ mục chặn `.agents` trong path guard.

### Low
- **L1** `scripts/package-tauri-win.mjs:15-27` — Hardcode `E:\Rust\.cargo\bin`, prepend cả khi đã có cargo khác trên PATH (che bản đó), không set `RUSTUP_HOME`; `tauri:dev`/`tauri:build` không có bước này. Sửa: dùng `CARGO_HOME`/PATH, chỉ fallback khi không tìm thấy `cargo`.
- **L2** `package.json:3`, `tauri.conf.json:4`, `Cargo.toml:3`, `package-tauri-win.mjs:11-12`, `start-app.bat:4-5` — Version khai ở 5 nơi; bump sót làm sai tên/launcher. Sửa: một nguồn (`"version": "../package.json"`), `.bat` dùng wildcard.
- **L3** `start-app.bat:4-7,21-23` — Ưu tiên exe cũ trong `release/` dù source đã đổi; đóng/Ctrl+C `tauri:dev` với exit != 0 sẽ tự bật web mode. Sửa: ghi rõ trong README hoặc thêm cờ `--dev`.
- **L4** `.gitignore:1-8`; `tests/pushAndStatus.test.ts:147-149`; `tests/security.test.ts:307` — Test tạo git repo tạm trong repo root (đã thấy `_temp-push-*` xuất hiện rồi biến mất). Test bị kill -> sót lại, `git add -A` nuốt vào. Sửa: ignore `_temp-*/`, `_sa01-*/`.
- **L5** `package.json:2-5,14-16,36` — Không có `engines`; `tsx --test tests/*.test.ts` trên Windows cần Node tự expand glob (>=21); `start`/`app` cần `tsx` nhưng nó ở devDependencies (`--omit=dev` là vỡ). Sửa: `"engines": {"node": ">=22"}`.
- **L6** `src/utils/api.ts:18-21,326-328`, `src/types/contribution.ts:169-179`, `tests/apiTransport.test.ts:318-332`, `server/services/pathGuard.ts:107`, `storageService.ts:34` — Sót code/comment Electron (`window.desktopApi`, `isElectron`), plan ghi chỉ "transitional until Task 7" (plan `:349`). Test "zero Electron leftovers" (`tests/tauriAndIcons.test.ts:366`) không bắt được. Sửa: xoá nhánh này và test liên quan.
- **L7** `docs/superpowers/` — 99/99 checkbox chưa tick dù đã implement; plan `2026-11-27-pc-app...:17` cấm `git push` (đã bị plan sau thay thế); plan Electron không đánh dấu superseded; plan Tauri `:9,46` ghi 2.13.0 (thực tế 2.12.x); `:11` dùng link `file:///e:/...`. Sửa: thêm dòng `Status:` và link tương đối.
- **L8** `scripts/package-tauri-win.mjs:161` — In `0 leaks` nhưng chỉ kiểm tra tên + size file, không quét nội dung; không ký số, không checksum (SmartScreen cảnh báo). Sửa: đổi message, xuất SHA-256.
- **L9** `tauri.conf.json:37-38`, `package-tauri-win.mjs:187-206` — "Portable" chỉ là exe trần: máy thiếu WebView2 sẽ không chạy (bootstrapper chỉ ở installer), data vẫn ghi vào `%APPDATA%`. Sửa: ghi rõ trong README.
- **L10** `package.json:11,20`, `tauri.conf.json:9`, `package-tauri-win.mjs:182` — `icons:build` chạy 2 lần mỗi lần đóng gói và ghi đè binary đang track trong `build/`, `public/`. Sửa: chỉ giữ trong `beforeBuildCommand`.
- **L11** `scripts/package-tauri-win.mjs:211-216` — Gọi qua junction/symlink thì so sánh `argv[1]` có thể lệch realpath -> exit 0 không làm gì (unverified). Sửa: so sánh `fs.realpathSync` hai vế.
- **L12** `src-tauri/Cargo.toml:22` — `reqwest 0.12.28` trực tiếp, còn `tauri` dùng `0.13.5` -> biên dịch 2 bản, tăng size. Sửa: nâng lên 0.13 khi tiện. Chưa có `.gitattributes` cố định CRLF cho `.bat` (hiện dựa vào `core.autocrlf`).

## 4) Điểm tốt đáng giữ
- 0 vulnerability npm; lockfile đồng bộ, mọi `resolved` từ `registry.npmjs.org`; có commit `Cargo.lock`.
- Path được xử lý an toàn với khoảng trắng: `fileURLToPath`, `path.join`, `cd /d "%~dp0"` và quote đầy đủ; không truyền path qua `cmd /c`.
- `assertSafeReleaseDir` + `verifyTauriReleaseDir` có test; capability chỉ `core:default`, CSP chặt, NSIS `currentUser`.
- `.gitignore` đã chặn `.tool-*.json`, `contribution-repo/`, `.env*`; `build/icon.*` được track đúng vì bundling cần.
- `vite.config.ts` bind `127.0.0.1`, `strictPort`, khớp `devUrl`. Electron đã gỡ khỏi dependencies/lockfile.

## Giới hạn
- Chưa audit lỗ hổng crate Rust (không được chạy cargo) — nên thêm `cargo audit` vào CI.
