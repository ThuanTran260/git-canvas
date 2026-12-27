<div align="center">

<img src="build/icon.png" alt="Logo Contribution Filler" width="96">

# GitHub Contribution Filler

**Ứng dụng Windows thuần Rust giúp xem biểu đồ contribution của GitHub, tô những ngày bạn muốn và tạo commit tương ứng trong một repository riêng.**

![Windows 10/11](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D4)
![Rust](https://img.shields.io/badge/Rust-iced%200.14-B7410E)
![unsafe forbidden](https://img.shields.io/badge/unsafe-forbidden-2EA043)

[English](README.md) · **Tiếng Việt**

</div>

<p align="center">
  <a href="docs/videos/demo.mp4"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/images/vi/hero.jpg"><source srcset="docs/images/vi/hero.webp" type="image/webp"><img src="docs/images/vi/hero.jpg" alt="Tô vài ngày bằng tay trên biểu đồ contribution, rồi Auto-fill viết chữ GIT lên đó" width="100%"></picture></a>
</p>

<p align="center"><a href="docs/videos/demo.mp4"><b>Xem video đầy đủ (52 giây, giao diện tiếng Anh)</b></a></p>

## Tính năng

<table>
<tr>
<td width="50%" valign="middle">

### Tô biểu đồ

Đồng bộ biểu đồ của tài khoản, rồi kéo chuột để tô từng ngày; cọ quyết định số commit mỗi ngày. Mặc định app chỉ tô các ngày trống.

</td>
<td width="50%">
  <a href="docs/images/vi/paint.webp"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/images/vi/paint.jpg"><source srcset="docs/images/vi/paint.webp" type="image/webp"><img src="docs/images/vi/paint.jpg" alt="Kéo chuột trên biểu đồ để tô năm ngày, bản nháp đếm số ngày đã tô" width="100%"></picture></a>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Để Auto-fill vẽ giúp

Chọn kiểu ngẫu nhiên tự nhiên, chữ pixel hoặc chuỗi liên tục, và xem trước khi đưa vào bản nháp.

</td>
<td width="50%">
  <a href="docs/images/vi/auto-fill.webp"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/images/vi/auto-fill.jpg"><source srcset="docs/images/vi/auto-fill.webp" type="image/webp"><img src="docs/images/vi/auto-fill.jpg" alt="Gõ GIT trong hộp thoại Auto-fill và chữ hiện lên biểu đồ" width="100%"></picture></a>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Kiểm tra trước, tạo commit sau

Xem ngày, giờ và message của các commit dự kiến trước khi ghi. Commit được tạo cục bộ trong repository bạn chọn. Chưa có gì lên GitHub cho đến khi bạn push, và bạn có thể hoàn tác đợt gần nhất nếu chưa push.

</td>
<td width="50%">
  <a href="docs/images/vi/commit.webp"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/images/vi/commit.jpg"><source srcset="docs/images/vi/commit.webp" type="image/webp"><img src="docs/images/vi/commit.jpg" alt="Danh sách 120 commit dự kiến, rồi nút tạo commit, và các ngày đã tô chuyển sang màu xanh" width="100%"></picture></a>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Khám phá repository

Đi từ repo đến ngày, commit, pull request, bình luận và file đã đổi trên một bản đồ phóng to, thu nhỏ được. Bấm một file để đọc diff ngay tại đó. Mục này chỉ đọc.

</td>
<td width="50%">
  <a href="docs/images/vi/explore.webp"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/images/vi/explore.jpg"><source srcset="docs/images/vi/explore.webp" type="image/webp"><img src="docs/images/vi/explore.jpg" alt="Bản đồ mở từ repository đến commit và các file, rồi đọc diff của một file ngay tại chỗ" width="100%"></picture></a>
</td>
</tr>
</table>

### Tiếng Việt và tiếng Anh

Lần đầu mở, app dùng theo ngôn ngữ của Windows. Bạn đổi lúc nào cũng được bằng nút **VI | EN** ở thanh bên.

## Cài đặt

Tải về từ [trang releases](https://github.com/ThuanTran260/git-canvas/releases):

- `GitHub-Contribution-Filler-Setup-X.Y.Z.exe` cài app vào máy, và bản đã cài tự cập nhật được.
- `GitHub-Contribution-Filler-Portable-X.Y.Z.exe` chạy luôn, không cần cài. Bản này không tự cập nhật.

Các file không có chứng chỉ ký mã của Windows, nên SmartScreen có thể cảnh báo khi bạn mở. Nếu trang chưa có bản phát hành nào, hãy build từ source.

**Để chạy app**

- Windows 10 hoặc 11 (x64)
- [Git for Windows](https://git-scm.com/download/win), gọi được `git` từ `PATH`; push cần Git 2.41 trở lên
- [GitHub CLI](https://cli.github.com/), đã đăng nhập bằng `gh auth login`

### Build từ source

**Cần thêm**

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

## Cập nhật

Bản cài bằng file Setup tìm bản mới mỗi lần khởi động. Khi có, một thẻ hiện nội dung mới. Thẻ tự mở tối đa một lần mỗi ngày cho mỗi phiên bản. Nút **Cập nhật** tải về, cài và mở lại app, các ngày bạn đã tô vẫn còn. Nút **Để sau** đóng thẻ và giữ lại một nút ở thanh bên để mở lại.

Để làm việc này, chỉ bản đã cài kết nối tới `api.github.com` và `github.com` (máy chủ này chuyển file tải về qua kho file của GitHub). Bản Portable và bản debug không gửi yêu cầu nào để cập nhật; muốn cập nhật bản Portable, bạn tải bản mới từ [trang releases](https://github.com/ThuanTran260/git-canvas/releases).

## Bảo mật

- **Cập nhật có chữ ký.** Bộ cài tải về chỉ được chạy nếu nó được ký bằng khóa phát hành của project, đúng cho phiên bản được mời.
- **Không mở cổng mạng.** Giao diện gọi thẳng thư viện lõi trong cùng một tiến trình: không server cục bộ, không WebView, không Node.js.
- **Không có code `unsafe` trong các crate của app**, được ép bằng `#![forbid(unsafe_code)]`.
- **Kiểm tra đường dẫn.** Đường dẫn tương đối, UNC, device path, tên Windows dành riêng và thư mục hệ thống đều bị từ chối làm repo đích.
- **Gọi Git an toàn.** `git` và `gh` chạy không qua shell, push không bao giờ dùng `--force`, và token bị ẩn khỏi thông báo lỗi.
- **Token chỉ ở trong bộ nhớ.** Personal access token bạn nhập không bao giờ được ghi ra đĩa.
- **Release bị khóa.** Với mọi release sau 1.1.1, GitHub khóa các file và tag. Kiểm tra file bạn tải về bằng [GitHub CLI](https://cli.github.com): `gh release verify-asset vX.Y.Z <file> --repo ThuanTran260/git-canvas`. Bản 1.1.1 trở về trước không có dữ liệu này nên lệnh sẽ báo lỗi.
- **Báo lỗi riêng tư.** Bạn tìm thấy lỗ hổng bảo mật? Xem [SECURITY.md](SECURITY.md).

## Dữ liệu được lưu ở đâu

Cấu hình (`.tool-config.json`), lịch sử dùng để hoàn tác (`.tool-history.json`), ngôn ngữ đã chọn (`.tool-language`) và `licenses.txt` (có sau khi bạn mở mục Giấy phép) nằm trong:

- Bản Portable, bản cài đặt và các bản release khác: `%APPDATA%\com.thuantran.github-contribution-filler\`
- Bản debug: `%APPDATA%\com.thuantran.github-contribution-filler-dev\`

Các ngày đã tô mà chưa tạo commit được giữ trong `.tool-update.json` trong cùng thư mục. App ghi file khi cửa sổ mất tiêu điểm, vài giây sau khi bạn đổi ngày tô, và khi đóng app, nên tắt máy cũng không mất. Lần mở sau, dù là bản cài, bản Portable hay bản khác dùng thư mục đó, app tô lại các ngày này. Ngày đã thành commit thì được bỏ khỏi file. Bản đã cài còn lưu ở đó phiên bản đang cài và lần gần nhất thẻ cập nhật được hiện.

## Phát triển

Workspace gồm ba crate: `crates/core` (Git, GitHub và các quy tắc an toàn), `crates/desktop` (giao diện `iced`) và `crates/xtask` (đóng gói).

```bat
cargo run -p git-canvas-desktop
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

[CI](.github/workflows/ci.yml) chạy test và clippy, cùng với `cargo audit`. Tag `vX.Y.Z` chạy [workflow phát hành](.github/workflows/release.yml), workflow này chỉ ký và đăng sau khi được duyệt: xem [cách phát hành](docs/releases/README.md).

### Đóng gói

Cần [NSIS 3](https://nsis.sourceforge.io/) (`makensis.exe`).

```bat
cargo xtask dist-win
```

Lệnh này tạo bản Portable và bản Setup trong `release/`, rồi in SHA-256 của từng file. `release/` chỉ được thay khi đóng gói thành công. Nếu báo file đang bị khóa, hãy đóng app rồi chạy lại. File `.exe` không có chứng chỉ ký mã của Windows, nên SmartScreen có thể cảnh báo.

`start-app.bat` mở bản đầu tiên tìm được: Portable, bản đã cài, rồi `target\release`. Nếu chưa có bản nào, nó build và chạy từ source. File `.exe` có sẵn luôn được ưu tiên, kể cả khi source đã thay đổi.

## Giấy phép

[MIT](LICENSE). Bạn được dùng, sửa, chia sẻ và bán project, kể cả cho mục đích thương mại, miễn là giữ kèm dòng bản quyền và văn bản giấy phép. Các phần do tác giả khác làm vẫn theo giấy phép riêng của chúng: `vendor/`, các font trong `crates/desktop/assets/fonts/`, các skill trong `.agents/`, và những thư viện được biên dịch vào app. Văn bản giấy phép của những gì nằm trong app có ngay trong app (Hướng dẫn → Giấy phép), trong thư mục cài đặt và trong [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
