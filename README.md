# GitHub Contribution Filler

Ứng dụng Windows (Tauri v2 + React) để xem biểu đồ contribution của GitHub, vẽ các ngày cần bổ sung và tạo commit tương ứng trong một repository riêng. Có thêm chế độ web chạy bằng Express trên máy local.

## Yêu cầu

- Windows 10/11.
- [Node.js](https://nodejs.org/) 22 trở lên (kèm npm).
- [Git for Windows](https://git-scm.com/download/win), gọi được `git` từ `PATH`.
- [GitHub CLI](https://cli.github.com/) `gh`, đã chạy `gh auth login`. Nếu app báo thiếu quyền đọc email: `gh auth refresh -h github.com -s read:user,user:email`.
- Chỉ khi chạy hoặc build bản desktop từ source: [Rust](https://rustup.rs/) (toolchain `stable-x86_64-pc-windows-msvc`) và Visual Studio Build Tools với workload "Desktop development with C++" (MSVC + Windows SDK).
- [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) cho bản desktop. Windows 11 thường có sẵn.

## Cài đặt

```bat
npm ci
```

## Chạy khi phát triển

- `npm run tauri:dev`: app desktop (Tauri) chạy từ source.
- `npm run dev`: chế độ web, gồm API tại `http://127.0.0.1:3001` và Vite tại `http://127.0.0.1:5173`. Mở địa chỉ Vite trong trình duyệt.
- `npm run app`: build UI rồi chạy một server Express duy nhất và mở app trong cửa sổ Edge/Chrome.

## Kiểm tra

```bat
npm run typecheck
npm test
cd src-tauri
cargo test
cargo clippy --all-targets -- -D warnings
```

CI (`.github/workflows/ci.yml`) chạy các bước trên cùng `npm audit --omit=dev` và `cargo audit`.

## Đóng gói bản phát hành

```bat
npm run dist:win
```

- Kết quả nằm trong `release/`, gồm `GitHub Contribution Filler Setup <version>.exe` và `GitHub Contribution Filler Portable <version>.exe`. `<version>` lấy từ `package.json`.
- Script build vào `release.tmp/` và chỉ thay `release/` khi build thành công. Nếu báo file bị khoá, hãy đóng app đang chạy từ `release/`, `release.old/` hoặc `release.tmp/` rồi chạy lại.
- Cuối quá trình, script in SHA-256 của từng file để đối chiếu khi chia sẻ.
- File `.exe` chưa được ký số, nên Windows SmartScreen có thể cảnh báo.
- `npm run tauri:build` chỉ build, không tạo `release/`; kết quả nằm trong `src-tauri/target/release/`.

## Hạn chế của bản Portable

Bản "Portable" chỉ là file `.exe` không cần cài đặt, chưa phải bản tự chứa hoàn toàn:

- Máy phải có sẵn WebView2 Runtime. Chỉ bộ cài Setup mới tự tải WebView2 khi thiếu.
- Cấu hình và lịch sử vẫn ghi vào `%APPDATA%`, không nằm cạnh file `.exe`.
- Vẫn cần `git` và `gh` cài trên máy.

## `start-app.bat`

File này mở bản đầu tiên tìm được, theo thứ tự:

1. `release\GitHub Contribution Filler Portable <version>.exe`
2. Bản đã cài: `%LOCALAPPDATA%\GitHub Contribution Filler\github-contribution-filler.exe`
3. `src-tauri\target\release\github-contribution-filler.exe`
4. Nếu không có file nào: chạy `npm run tauri:dev`. Cần chạy `npm ci` trước, nếu chưa sẽ báo `Chạy npm ci trước.`

Lưu ý:

- File `.exe` có sẵn luôn được ưu tiên, kể cả khi source đã thay đổi. Muốn chạy đúng source hiện tại, dùng `npm run tauri:dev`.
- Nếu `npm run tauri:dev` kết thúc với mã lỗi (kể cả khi bạn ngắt nó giữa chừng bằng Ctrl+C mà không dừng cả batch), script tự chuyển sang chế độ web (`npm run app`). Muốn dừng hẳn thì đóng cửa sổ.

## Dữ liệu được lưu ở đâu

Cấu hình nằm trong `.tool-config.json`, lịch sử (dùng để hoàn tác) nằm trong `.tool-history.json`.

- Bản desktop đã cài hoặc Portable: `%APPDATA%\com.thuantran.github-contribution-filler\`
- `npm run tauri:dev`: `%APPDATA%\com.thuantran.github-contribution-filler-dev\`
- Chế độ web: thư mục đang chạy lệnh (đổi bằng biến môi trường `TOOL_DATA_DIR`).
- Repository mặc định được gợi ý: `Documents\ContributionFiller\contribution-repo` (desktop), `.\contribution-repo` (web, đổi bằng `TOOL_DEFAULT_REPO_DIR`).

## Mô hình mối đe doạ

Chế độ web chỉ lắng nghe trên `127.0.0.1`, kiểm tra header `Host`, `Origin`, `Sec-Fetch-Site` và yêu cầu mã phiên `X-App-Session` cho các lệnh API (trừ `/api/health` và `/api/session`).

- Mã phiên **bảo vệ trước trình duyệt**: một trang web lạ không đọc được mã nên không điều khiển được app (chống CSRF, DNS rebinding).
- Mã phiên **không bảo vệ trước tiến trình khác trên cùng máy**. Bất kỳ chương trình nào (kể cả của người dùng Windows khác) gọi được tới cổng loopback đều có thể lấy mã từ `GET /` (hoặc `/api/session` khi chạy `npm run dev`), rồi tạo commit hoặc push bằng thông tin đăng nhập Git của bạn.
- Vì vậy, không chạy chế độ web trên máy dùng chung hoặc máy không tin cậy, và tắt server khi dùng xong. Bản desktop gọi backend qua IPC của Tauri, không mở cổng API.
