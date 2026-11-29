# Audit Tauri v2 Rust backend (`src-tauri/`), task_61b640416434

## 1) Tóm tắt
- Không có finding critical. `cargo check`, `clippy -D warnings`, `cargo test` (22/22) đều pass.
- Có 1 high: chạy bản Portable ở vị trí "cha" của repo (Documents, home, gốc ổ đĩa) thì path guard chặn luôn repo.
- Nhóm medium: toàn vẹn history/undo, git chạy theo config của repo, push (`pushurl`, auth), anti-flash không có fallback.
- Không thấy command injection (spawn không qua shell, args được validate), không thấy `unwrap`/index panic trên đường production trong phần đã đọc.
- Arg name và return shape giữa `src/utils/api.ts` và Rust khớp. Thực tế đăng ký **16** command (`lib.rs:169-186`), không phải 15.

## 2) Lệnh đã chạy (trong `src-tauri/`, cargo 1.100.1)
- `cargo check`: PASS (`Finished dev profile`).
- `cargo clippy --all-targets -- -D warnings`: PASS, không có warning.
- `cargo test`: PASS, `22 passed; 0 failed` (lib); `main.rs` và doc-tests 0 test.
- Side effect: `git status` hiện `M src-tauri/gen/schemas/{desktop,windows}-schema.json` (lúc đầu phiên là clean; mtime trùng lúc build). Blob hash sau normalize trùng HEAD, tức chỉ khác line ending do `tauri-build` ghi lại. Tôi chưa revert.
- Chưa chạy app GUI, bản Portable hay PoC nào; findings dưới đây từ đọc code, trừ khi ghi khác.

## 3) Findings

### High
- **H1** `src-tauri/src/lib.rs:118-124` + `path_guard.rs:345-353`: `exe_dir` bị đưa vào `extra_roots`, chặn mọi thư mục con. Lỗi: portable exe đặt ở `Documents`/home/`D:\` làm default repo (`lib.rs:92-98`) hoặc cả ổ D bị "Thư mục ứng dụng được bảo vệ"; `repo_get_config` lỗi, `write_config` luôn fail (`storage.rs:305-318`) nên `github_contributions` cũng fail dù fetch xong (`commands.rs:174-181`). Fix: chỉ chặn chính `exe_dir` (so bằng) + file/thư mục của app, không chặn descendant; không để lỗi persist username làm fail fetch.

### Medium
- **M1** `storage.rs:279-294, 327-346`: lỗi đọc bất kỳ (sharing violation, JSON hỏng, BOM) trả `[]`, lần `append_batch`/`pop_batch_by_id` sau ghi đè mất toàn bộ history, hết undo. `storage.rs:268-277` tương tự với config (reset về default khi ghi). Express cũng vậy (`server/services/storageService.ts:220`). Fix: chỉ coi `NotFound` là rỗng; lỗi khác trả `Err` hoặc backup file trước khi ghi.
- **M2** `git.rs:882-906`: fast-import xong mà `rev-parse`/`append_batch` fail (rename bị AV khóa, chỉ retry 3×20ms, `storage.rs:100-112`) thì user nhận lỗi nhưng commit đã tạo, không có record; bấm lại tạo trùng, đợt đầu không undo được. Fix: ghi record "pending" trước hoặc rollback bằng `update-ref` khi persist fail.
- **M3** `git.rs:958-965`: `reset`/`update-ref -d` xong mà `pop_batch_by_id` fail thì record cũ kẹt đầu history; HEAD không khớp nên undo repo đó bị từ chối mãi. Fix: khi HEAD == `before_head_sha` thì tự pop record.
- **M4** `git.rs:54-58, 593-605, 1033`: git chạy với config/hook của repo do user chọn. Repo giải nén từ nguồn lạ có `core.fsmonitor=<cmd>` sẽ thực thi lệnh ngay khi `git status`; `pre-push`/`reference-transaction` chạy khi push/undo. **unverified** (chưa dựng PoC). Fix: thêm `-c core.fsmonitor=false -c core.hooksPath=NUL` cho mọi lệnh (cả Express).
- **M5** `git.rs:596-600, 1011-1034`: layer 3 chỉ validate `remote.origin.url`, nhưng `git push origin` dùng `remote.origin.pushurl` / `url.*.insteadOf` nếu có, nên push tới host không phải GitHub mà vẫn qua check. Fix: validate mọi dòng của `git remote get-url --push --all origin`.
- **M6** `git.rs:1033-1038`: push timeout 30s, chỉ set `GIT_TERMINAL_PROMPT=0`. Lần đầu đăng nhập Git Credential Manager quá 30s bị kill; SSH hỏi passphrase/host key (không console, stdin null) treo tới timeout. Kill `git.exe` có thể để lại process con. **unverified**. Fix: timeout push dài hơn (≥120s), `GIT_SSH_COMMAND="ssh -o BatchMode=yes"`, message timeout riêng.
- **M7** `tauri.conf.json:19` + `lib.rs:154-165` + `src/main.tsx:13-15`: window ẩn, chỉ hiện khi JS gọi `show_main_window` (lỗi bị nuốt, `api.ts:344-346`). Bundle lỗi hoặc App throw lúc import thì process chạy mà không có cửa sổ (mở lần 2 mới `show()`). `requestAnimationFrame` trong WebView ẩn có thể không chạy (**unverified**). Fix: thêm fallback Rust (hiện sau ~3s hoặc `on_page_load`).

### Low
- **L1** `git.rs:494` (và `server/services/gitService.ts:701`): index `(planned.len() + i)` tăng 2 mỗi commit; với 2 template, mọi commit trong ngày dùng cùng 1 template; 4 template chỉ dùng 2. Fix: dùng `planned.len() % n`.
- **L2** `path_guard.rs:398, 440-466, 500-501`: nhận cả file không đuôi (`dir\git`, `dir\gh`) và PATH entry tương đối. Shim sh không đuôi đứng trước trên PATH được chọn, spawn lỗi os error 193 và bị cache; entry tương đối cho phép binary planting theo CWD. Fix: Windows chỉ nhận `.exe`, bỏ dir không absolute.
- **L3** `git.rs:610-613, 1003`: `ls-files` fail/timeout thì `tracked_file_count = 0` (fail-open); nếu `status` vẫn OK thì layer 2 cho push repo có file. Fix: push phải fail khi bất kỳ query nào fail.
- **L4** `git.rs:1003`: chỉ check tree hiện tại; history từng có file (đã xóa) vẫn được push. Fix: kiểm tra mọi commit trong range push có tree rỗng, hoặc ghi rõ giới hạn.
- **L5** `git.rs:951-963`: check HEAD rồi mới reset; commit bên ngoài chen giữa sẽ bị lùi khỏi branch. Fix: `git update-ref <ref> <before> <after>` (compare-and-swap).
- **L6** `git.rs:654-698`: `repo_init`/`repo_author` không giữ `repo_mutex`, chạy song song execute/push có thể đụng `config.lock` hoặc đổi author giữa chừng. Fix: lấy cùng mutex.
- **L7** `path_guard.rs:113-117, 253-282`: chấp nhận path tương đối, resolve theo CWD của app (khó đoán ở bản release). Fix: bắt buộc `is_absolute()`.
- **L8** `path_guard.rs:147`, `storage.rs:87-93, 118-129, 349-356`: `canonicalize`, `write`, `sync_all` đồng bộ trong async; `get_latest_batch_for_repo` canonicalize mọi record, ổ mạng/USB treo sẽ block worker. Fix: `spawn_blocking` / `tokio::fs`.
- **L9** `capabilities/default.json:6` + `build.rs:2`: UI chỉ dùng `invoke` command của app, nhưng cấp `core:default` (window/webview/event/menu/tray...). Fix: `permissions: []` + khai báo `AppManifest::commands` để allow tường minh; cần smoke test lại.
- **L10** `lib.rs:86, 156-163`: opener plugin mặc định inject script chặn click `<a target="_blank">` rồi invoke `plugin:opener|open_url`, không có permission nên link sẽ chết (đã đọc `init-iife.js` của 2.7.3). Hiện UI không có link nên là lỗi tiềm ẩn. Fix: `Builder::new().open_js_links_on_click(false)`.
- **L11** `gh_cli.rs:221, 341-349`: `clear_cache` chỉ được test gọi; đổi tài khoản gh rồi refresh account, repos của tài khoản cũ còn tới 30s. Fix: clear repos cache khi `force_refresh` account.
- **L12** `gh_cli.rs:24`: regex bắt mọi chuỗi chứa `403`/`404`, rate limit bị báo thành thiếu email scope. Fix: match `HTTP 403|404` + thông điệp scope.
- **L13** `Cargo.toml:22`: `default-features = false` tắt `system-proxy`; máy chỉ cấu hình proxy trong Windows registry không sync được public/PAT. Fix: bật feature `system-proxy`.
- **L14** Contract parity `commands.rs:219, 262` / `models.rs:86`: `limit` âm, `count`/hour lẻ thì IPC lỗi deserialize, Express clamp/floor/bỏ qua. UI hiện hầu như không gửi (ô giờ có thể nhận số lẻ, `SettingsDrawer.tsx:610-625`). Fix: `Math.trunc` ở `api.ts`.
- **L15** (Express) `server/index.ts:72`: body limit `1mb`; 5000 commit × ~165 byte ≈ 0.8MB, template dài/tiếng Việt vượt limit thì 413, Tauri thì chạy. Ước tính, **unverified**. Fix: tăng limit cho `/api/commits/execute`.

## 4) Điểm tốt đáng giữ
- `git`/`gh` spawn không qua shell, `CREATE_NO_WINDOW`, `stdin` null (trừ fast-import), timeout + `kill_on_drop`.
- Chặn `gh auth token`; redact secret ở lỗi; token PAT không ghi xuống đĩa.
- Validate username/year/branch/SHA/remote URL; không `--force`; `forbid(unsafe_code)`.
- CSP chặt, `withGlobalTauri: false`, khóa navigation/new window theo allowlist có test; dialog/opener không cấp cho JS.
- Folder picker async (oneshot), check window label, validate path trả về; ghi JSON atomic; contract vectors dùng chung TS/Rust.
