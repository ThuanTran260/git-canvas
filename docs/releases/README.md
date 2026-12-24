# Phát hành bản mới

Bạn đẩy một **tag** (nhãn đặt trên một commit) dạng `vX.Y.Z`. GitHub Actions build, chờ bạn duyệt, ký bộ cài rồi đăng **release** (trang tải về của một phiên bản). App đã cài chỉ chạy bộ cài được ký bằng khóa của bạn.

> **Khóa bí mật (`minisign.key`) và mật khẩu của nó không gửi cho bất kỳ ai, kể cả agent hay chatbot.** Không dán vào chat, không để trong thư mục project, không commit. Chúng chỉ nằm ở hai nơi: secrets của environment `release` và bản lưu offline của bạn.

Các lệnh dưới đây chạy trong Windows PowerShell.

## A. Làm một lần, trước release đầu tiên

### 1. Tải minisign

`minisign` là chương trình tạo khóa và ký file. Thư mục chứa khóa nằm ngoài project.

```powershell
$dir = "$env:USERPROFILE\git-canvas-keys"
New-Item -ItemType Directory -Force $dir
Set-Location $dir
Invoke-WebRequest -UseBasicParsing -Uri "https://github.com/jedisct1/minisign/releases/download/2.0.1/minisign-2.0.1-win64.zip" -OutFile minisign.zip
(Get-FileHash minisign.zip -Algorithm SHA256).Hash -eq "c96dba875b7b8ad9c0e5f1341182ee1854f03f8b0315dfd7faa39a9770297bf9"
Expand-Archive minisign.zip -DestinationPath .
```

Dòng kiểm tra hash phải in `True`. Nếu in `False`, xóa file và dừng lại.

### 2. Tạo khóa

```powershell
.\minisign-win64\x86_64\minisign.exe -G -E -p minisign.pub -s minisign.key
```

- Bắt buộc có `-E` (khóa loại Ed25519). Thiếu nó, minisign 2.0.1 tạo loại khóa khác mà app không đọc được.
- Lệnh hỏi mật khẩu hai lần. Dùng mật khẩu dài, chỉ gồm chữ không dấu, số và ký hiệu. **Tắt Unikey khi gõ**: máy ký chạy Linux, chữ có dấu gõ trên Windows sẽ không khớp.
- Không thêm `-W` (tạo khóa không có mật khẩu).

### 3. Lưu bản offline và thử nó

1. Chép `minisign.key` vào USB cất riêng. Lưu mật khẩu trong trình quản lý mật khẩu hoặc trên giấy, không để cùng USB.
2. Thử bản trên USB (đổi `E:` thành ổ của USB). Lệnh đầu hỏi mật khẩu, lệnh cuối phải in `Signature and comment signature verified`:

```powershell
Set-Content test.txt "thu"
.\minisign-win64\x86_64\minisign.exe -S -s E:\minisign.key -m test.txt
.\minisign-win64\x86_64\minisign.exe -V -H -p minisign.pub -m test.txt
```

Mất khóa hoặc quên mật khẩu thì app đã cài không nhận thêm bản cập nhật nào nữa.

### 4. Đưa khóa công khai vào source

Khóa công khai (`minisign.pub`) không bí mật. Lấy dòng thứ hai của nó:

```powershell
Get-Content "$env:USERPROFILE\git-canvas-keys\minisign.pub" | Select-Object -Index 1
```

Thêm dòng đó vào `packaging/update-keys.txt`, rồi commit và merge vào `main`. Khi file chưa có khóa, app không kiểm tra cập nhật và bước ký sẽ báo lỗi.

### 5. Tạo environment `release`

**Environment** là một nhóm cài đặt của repository, giữ **secrets** (giá trị mật mà workflow đọc được) và bắt workflow chờ duyệt.

Trên GitHub: **Settings → Environments → New environment**, đặt tên `release`, rồi:

1. Bật **Required reviewers** và chọn chính bạn. Đừng bật **Prevent self-review**, nếu không bạn không duyệt được tag do mình đẩy.
2. Bỏ chọn **Allow administrators to bypass configured protection rules**.
3. **Deployment branches and tags → Selected branches and tags → Add deployment branch or tag rule**, chọn loại **Tag**, nhập `v*`.
4. Bấm **Save protection rules**.

Bước 1 và 3 là chốt chặn: thiếu chúng, ai có quyền ghi vào repository đều lấy được bộ cài đã ký mà không cần bạn.

Sau đó thêm hai **environment secrets** (đừng dùng repository secrets, vì mọi workflow đọc được chúng):

```powershell
Get-Content -Raw "$env:USERPROFILE\git-canvas-keys\minisign.key" | gh secret set MINISIGN_SECRET_KEY --env release --repo ThuanTran260/git-canvas
gh secret set MINISIGN_PASSWORD --env release --repo ThuanTran260/git-canvas
```

Lệnh thứ hai hiện ô nhập ẩn: gõ hoặc dán mật khẩu khóa vào đó.

Khi bản offline đã thử được và secrets đã thêm xong, bạn có thể xóa khóa trên máy:

```powershell
Remove-Item "$env:USERPROFILE\git-canvas-keys\minisign.key"
```

## B. Mỗi lần phát hành

Ví dụ phát hành 1.1.0.

1. Trên một branch mới: sửa `version` trong `crates/desktop/Cargo.toml`, rồi cập nhật `Cargo.lock`:

   ```powershell
   cargo update --workspace
   ```

2. Viết `docs/releases/1.1.0.md` với hai phần `## Tiếng Việt` và `## English`. App chỉ hiện 5 dòng đầu của mỗi phần, mỗi dòng tối đa 120 ký tự, dạng chữ thường (không link, không định dạng).
3. Chạy test:

   ```powershell
   cargo test --workspace --locked
   ```

4. Mở pull request và merge vào `main`.
5. Đặt tag trên `main` và đẩy lên:

   ```powershell
   git switch main
   git pull --ff-only
   git tag v1.1.0
   git push origin v1.1.0
   ```

6. Vào tab **Actions**, mở lần chạy **Release**. Đợi **Tests** và **Build** xong.
7. Trước khi duyệt, xem commit của lần chạy đúng là commit bạn muốn phát hành và nằm trên `main`. Workflow chạy theo file ở chính commit được gắn tag, nên bước duyệt này là chốt chặn cuối: thấy lạ thì chọn **Reject**. Nếu đúng, bấm **Review deployments**, chọn `release`, **Approve and deploy**.
8. Mở trang **Releases**: phải có 3 file (Setup, Setup `.minisig`, Portable) và nhãn **Latest**. Mở một bản đã cài cũ hơn để xem thẻ cập nhật hiện ra.

### Khi workflow báo lỗi

- **Build lỗi** (tag lệch version, thiếu release notes, commit không nằm trên `main`): sửa qua pull request, rồi xóa tag và đặt lại. Chỉ làm khi version đó **chưa** có release công khai.

  ```powershell
  git push origin --delete v1.1.0
  git tag -d v1.1.0
  ```

- **Sign and publish lỗi**: vào trang **Releases**, nếu có bản **Draft** (nháp) của tag đó thì xóa nó, rồi bấm **Re-run failed jobs**.

Pull request đụng tới `packaging/`, `crates/xtask/` hoặc `release.yml` sẽ build và ký thử bằng một khóa dùng một lần. Lần chạy đó không đọc secrets của bạn.

## C. Thay khóa, qua hai bản phát hành

App đã cài chỉ tin các khóa công khai được build sẵn bên trong nó. Vì vậy phải cho nó biết khóa mới trước khi ký bằng khóa mới.

1. Tạo khóa mới như mục A.2 và A.3, đặt tên khác: `-p minisign-new.pub -s minisign-new.key`.
2. **Bản N**: thêm khóa công khai mới vào `packaging/update-keys.txt`, **giữ** khóa cũ, **chưa** đổi secrets (bản này vẫn ký bằng khóa cũ). Phát hành.
3. Chờ một thời gian cho người dùng cập nhật lên bản N.
4. **Bản N+1**: đổi cả hai secrets sang khóa mới, xóa khóa cũ khỏi `update-keys.txt`. Phát hành.

Ai còn ở bản cũ hơn N khi N+1 ra sẽ thấy lỗi chữ ký. Họ tải bộ cài từ trang Releases và cài đè.

- **Khóa bị lộ**: làm như trên càng sớm càng tốt, bật xác thực hai lớp cho tài khoản GitHub, xem lại ai có quyền ghi và kiểm tra trang Releases không có bản lạ. Bản app cũ vẫn tin khóa cũ cho tới khi nó được cập nhật.
- **Khóa hoặc mật khẩu bị mất**: không làm được bản N. Tạo khóa mới, đổi cả `update-keys.txt` và secrets, phát hành; mọi người phải tải và cài tay một lần.

## D. Sau một bản lỗi

- Phát hành **version cao hơn** (ví dụ 1.1.1). App không quay về bản cũ.
- Đừng thay file trong release cũ và đừng dùng lại số version.
- Nếu bản lỗi nguy hiểm, trong lúc chờ bản sửa: mở release đó, **Edit**, chọn **Set as a pre-release**, lưu. App ngừng mời cập nhật lên nó. Người đã cài vẫn cần bản sửa.
