# GitHub Contribution Filler

Ứng dụng Windows thuần Rust (`iced 0.14`) giúp xem biểu đồ contribution của GitHub, vẽ các ngày cần bổ sung trực quan trên canvas và tạo commit tương ứng trong một repository riêng biệt (`0` WebView2, `0` Node.js, `0` cổng TCP mở).

## Yêu cầu

- Windows 10/11 (x64).
- [Git for Windows](https://git-scm.com/download/win), gọi được `git` từ `PATH`.
- [GitHub CLI](https://cli.github.com/) `gh`, đã chạy `gh auth login`. Nếu app báo thiếu quyền đọc email: `gh auth refresh -h github.com -s read:user,user:email`.
- Chỉ khi chạy hoặc build từ source: [Rust](https://rustup.rs/) (toolchain `stable-x86_64-pc-windows-msvc`) và Visual Studio Build Tools với workload "Desktop development with C++" (MSVC + Windows SDK).
- Chỉ khi đóng gói bộ cài Setup: [NSIS 3](https://nsis.sourceforge.io/) (`makensis.exe`).

## Chạy khi phát triển

```bat
cargo run -p git-canvas-desktop
```

## Khám phá

Mục **Khám phá** trong thanh bên là một bản đồ phóng to, thu nhỏ được: GitHub > repo > ngày > commit > pull request, bình luận và file đã đổi. Mục này chỉ đọc, và cần đăng nhập bằng `gh` (nguồn Public và PAT chưa dùng được).

- Bấm một node để mở nhánh; lăn chuột để phóng to tại con trỏ, kéo nền để di chuyển, "Vừa khung" để thấy mọi node đang mở.
- Bấm một file để xem thay đổi trong thẻ ngay trên bản đồ. Giữ `Ctrl` hoặc bấm ô vuông để xem nhiều file, kể cả của commit khác; kéo tiêu đề một file ra ngoài để tách nó thành thẻ riêng (tối đa 3).
- Phím khi bản đồ đang được chọn: mũi tên đi giữa các node, `Enter` mở hoặc đóng, `Space` chọn thêm file, `+` `-` `0` đổi mức zoom, `F` vừa khung, `Backspace` quay lại, `Esc` hoàn tác từng bước.
- Dữ liệu chỉ nằm trong bộ nhớ, không ghi xuống đĩa, và bị xóa khi đổi tài khoản. "Làm mới" tải lại những nhánh đang mở.

## Kiểm tra

```bat
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

CI (`.github/workflows/ci.yml`) chạy cùng những kiểm tra này trong ba job song song: test của `git-canvas-desktop`; clippy và test của các crate còn lại; `cargo audit` trên `Cargo.lock` ở root workspace.

## Đóng gói bản phát hành

```bat
cargo xtask dist-win
```

- Kết quả nằm trong `release/`, gồm `GitHub Contribution Filler Portable <version>.exe` và `GitHub Contribution Filler Setup <version>.exe` (`<version>` lấy từ `crates/desktop/Cargo.toml`).
- Trình đóng gói build vào `release.tmp/` và chỉ thay `release/` khi đóng gói thành công. Nếu báo tệp đang bị khóa, hãy đóng ứng dụng đang chạy từ `release/`, `release.old/` hoặc `release.tmp/` rồi chạy lại.
- Cuối quá trình, `cargo xtask dist-win` in SHA-256 của từng tệp để đối chiếu khi chia sẻ.
- Tệp `.exe` chưa được ký số, nên Windows SmartScreen có thể cảnh báo.
- Bản Portable chạy độc lập hoàn toàn (`0` WebView2, `0` Node.js); chỉ cần `git` và `gh` cài trên máy.

## `start-app.bat`

File này mở bản đầu tiên tìm được, theo thứ tự ưu tiên:

1. `release\GitHub Contribution Filler Portable *.exe`
2. Bản đã cài đặt: `%LOCALAPPDATA%\Programs\GitHub Contribution Filler\GitHub Contribution Filler.exe`
3. `target\release\git-canvas-desktop.exe`
4. Nếu chưa có tệp `.exe` nào: chạy `cargo run --release -p git-canvas-desktop`.

Lưu ý: Bản `.exe` có sẵn luôn được ưu tiên, kể cả khi source đã thay đổi. Muốn chạy trực tiếp từ source hiện tại, dùng `cargo run -p git-canvas-desktop`.

## Dữ liệu được lưu ở đâu

Cấu hình nằm trong `.tool-config.json`, lịch sử (dùng để hoàn tác) nằm trong `.tool-history.json`.

- Bản Portable hoặc đã cài đặt: `%APPDATA%\com.thuantran.github-contribution-filler\`
- Bản debug (`cargo run -p git-canvas-desktop`): `%APPDATA%\com.thuantran.github-contribution-filler-dev\`
- Repository mặc định được gợi ý: `Documents\ContributionFiller\contribution-repo`.

## Mô hình bảo mật

- **Không mở cổng TCP/HTTP**: toàn bộ giao diện `iced` gọi trực tiếp `git-canvas-core` trong cùng tiến trình Rust (`0` Express/loopback server, `0` IPC bridge WebView, `#![forbid(unsafe_code)]` trên toàn bộ workspace).
- **Bảo vệ đường dẫn (`path_guard`)**: từ chối đường dẫn tương đối, ký tự điều khiển, UNC/device path (`\\?\UNC\`, `\\.\`), NTFS ADS (`:`), tên thiết bị Windows dành riêng (`CON`, `NUL`, ...), thư mục hệ thống/người dùng nhạy cảm và các thư mục nội bộ của source checkout (`crates`, `.cargo`, `packaging`, `docs`, ...).
- **Cô lập Git & xác thực đầu vào**: toàn bộ lệnh `git`/`gh` chạy bằng `Command` với danh sách tham số tường minh (không qua shell), kiểm tra tên nhánh/SHA trước khi `undo`, chỉ cho phép fast-forward push không dùng `--force` trên repo chuyên dụng, và ẩn token/URL credentials (`<REDACTED>`) trong mọi thông báo lỗi.
