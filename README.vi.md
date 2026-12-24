<div align="center">

<img src="build/icon.png" alt="Logo Contribution Filler" width="96">

# GitHub Contribution Filler

**Ứng dụng Windows thuần Rust giúp xem biểu đồ contribution của GitHub, tô những ngày bạn muốn và tạo commit tương ứng trong một repository riêng.**

![Windows 10/11](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D4)
![Rust](https://img.shields.io/badge/Rust-iced%200.14-B7410E)
![unsafe forbidden](https://img.shields.io/badge/unsafe-forbidden-2EA043)

[English](README.md) · **Tiếng Việt**

</div>

[![Xem video giới thiệu 52 giây (giao diện tiếng Anh)](docs/images/demo-poster.png)](docs/videos/demo.mp4)

## Tính năng

### Tô biểu đồ

Đồng bộ biểu đồ của tài khoản, rồi kéo chuột để tô từng ngày; cọ quyết định số commit mỗi ngày. **Auto-fill** có thể tô giúp bạn: ngẫu nhiên tự nhiên, vẽ chữ pixel hoặc chuỗi liên tục. Mặc định app chỉ tô các ngày trống.

![Tô các ngày trên biểu đồ contribution](docs/images/paint.png)

### Kiểm tra trước, tạo commit sau

Xem trước từng commit với ngày, giờ và message trước khi ghi. Commit được tạo cục bộ trong repository bạn chọn. Chưa có gì lên GitHub cho đến khi bạn push, và bạn có thể hoàn tác đợt gần nhất nếu chưa push.

![Danh sách commit xem trước](docs/images/commit.png)

### Khám phá repository

Một bản đồ phóng to, thu nhỏ được: từ repo đến ngày, commit, pull request, bình luận và file đã đổi. Bấm một file để đọc diff ngay trên bản đồ. Mục này chỉ đọc.

![Bản đồ một repository với diff đang mở](docs/images/explore.png)

### Tiếng Việt và tiếng Anh

Lần đầu mở, app dùng theo ngôn ngữ của Windows. Bạn đổi lúc nào cũng được bằng nút **VI | EN** ở thanh bên.

## Cài đặt

Hiện chưa có bản phát hành, nên bạn cần build từ source.

**Để chạy app**

- Windows 10 hoặc 11 (x64)
- [Git for Windows](https://git-scm.com/download/win), gọi được `git` từ `PATH`
- [GitHub CLI](https://cli.github.com/), đã đăng nhập bằng `gh auth login`

**Để build cần thêm**

- [Rust](https://rustup.rs/) với toolchain `stable-x86_64-pc-windows-msvc`
- Visual Studio Build Tools với workload "Desktop development with C++"

```bat
git clone https://github.com/ThuanTran260/git-canvas.git
cd git-canvas
cargo run --release -p git-canvas-desktop
```

Nếu app báo thiếu quyền đọc email, chạy:

```bat
gh auth refresh -h github.com -s read:user,user:email
```

## Cách dùng

1. **Đồng bộ GitHub**: tải biểu đồ của tài khoản.
2. **Repo đích**: chọn hoặc tạo một repository riêng, đặt author và remote.
3. **Tô biểu đồ**: kéo để tô, chuột phải để xóa, hoặc dùng Auto-fill.
4. **Tạo commit**: kiểm tra danh sách rồi tạo commit cục bộ.
5. **Push lên GitHub**: đẩy commit lên GitHub.

<details>
<summary><b>Khám phá: chuột và phím tắt</b></summary>

Mục **Khám phá** cần đăng nhập bằng `gh`; nguồn Public và PAT chưa dùng được ở đây.

| Thao tác | Tác dụng |
| --- | --- |
| Bấm một node | Mở nhánh |
| Lăn chuột | Phóng to, thu nhỏ tại con trỏ |
| Kéo nền | Di chuyển bản đồ |
| `Ctrl` + bấm file | Xem nhiều file cùng lúc |
| Kéo tiêu đề một file ra ngoài | Tách thành thẻ riêng (tối đa 3) |
| Phím mũi tên | Đi giữa các node |
| `Enter` | Mở hoặc đóng node |
| `Space` | Chọn thêm file |
| `+` `-` `0` | Đổi mức zoom |
| `F` | Vừa khung các node đang mở |
| `Backspace` | Quay lại |
| `Esc` | Hoàn tác từng bước |

Dữ liệu bản đồ chỉ nằm trong bộ nhớ, không ghi xuống đĩa, và bị xóa khi đổi tài khoản.

</details>

## Bảo mật

- **Không mở cổng mạng.** Giao diện gọi thẳng thư viện lõi trong cùng một tiến trình: không server cục bộ, không WebView, không Node.js.
- **Không có code `unsafe` trong các crate của app**, được ép bằng `#![forbid(unsafe_code)]`.
- **Kiểm tra đường dẫn.** Đường dẫn tương đối, UNC, device path, tên Windows dành riêng và thư mục hệ thống đều bị từ chối làm repo đích.
- **Gọi Git an toàn.** `git` và `gh` chạy không qua shell, push không bao giờ dùng `--force`, và token bị ẩn khỏi thông báo lỗi.
- **Token chỉ ở trong bộ nhớ.** Personal access token bạn nhập không bao giờ được ghi ra đĩa.

## Dữ liệu được lưu ở đâu

Cấu hình (`.tool-config.json`), lịch sử dùng để hoàn tác (`.tool-history.json`) và ngôn ngữ đã chọn (`.tool-language`) nằm trong:

- Bản Portable, bản cài đặt và các bản release khác: `%APPDATA%\com.thuantran.github-contribution-filler\`
- Bản debug: `%APPDATA%\com.thuantran.github-contribution-filler-dev\`

## Phát triển

Workspace gồm ba crate: `crates/core` (Git, GitHub và các quy tắc an toàn), `crates/desktop` (giao diện `iced`) và `crates/xtask` (đóng gói).

```bat
cargo run -p git-canvas-desktop
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

[CI](.github/workflows/ci.yml) chạy test và clippy, cùng với `cargo audit`.

### Đóng gói

Cần [NSIS 3](https://nsis.sourceforge.io/) (`makensis.exe`).

```bat
cargo xtask dist-win
```

Lệnh này tạo bản Portable và bản Setup trong `release/`, rồi in SHA-256 của từng file. `release/` chỉ được thay khi đóng gói thành công. Nếu báo file đang bị khóa, hãy đóng app rồi chạy lại. File `.exe` chưa được ký số, nên Windows SmartScreen có thể cảnh báo.

`start-app.bat` mở bản đầu tiên tìm được: Portable, bản đã cài, rồi `target\release`. Nếu chưa có bản nào, nó build và chạy từ source. File `.exe` có sẵn luôn được ưu tiên, kể cả khi source đã thay đổi.
