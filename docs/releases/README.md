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

Trước hết, bật xác thực hai lớp cho tài khoản GitHub của bạn: ai vào được tài khoản thì gỡ được các chốt chặn dưới đây và dùng được secrets, nên hãy giữ nó kỹ như giữ khóa ký.

Trên GitHub: **Settings → Environments → New environment**, đặt tên `release`, rồi:

1. Bật **Required reviewers** và chọn chính bạn. Đừng bật **Prevent self-review**, nếu không bạn không duyệt được tag do mình đẩy.
2. Bỏ chọn **Allow administrators to bypass configured protection rules**.
3. **Deployment branches and tags → Selected branches and tags → Add deployment branch or tag rule**, chọn loại **Tag**, nhập `v*`.
4. Bấm **Save protection rules**.

Bước 1 và 3 là chốt chặn: thiếu chúng, ai có quyền ghi vào repository đều lấy được bộ cài đã ký mà không cần bạn.

Khóa thứ hai, không bắt buộc, là **tag ruleset**: **Settings → Rules → Rulesets → New ruleset → New tag ruleset**. Đặt **Enforcement status** là **Active**, thêm **Repository admin** (chính bạn) vào **Bypass list**, ở **Target tags** chọn **Include by pattern** và nhập `v*`, rồi bật **Restrict creations**, **Restrict updates** và **Restrict deletions**. Khi đó chỉ admin tạo, dời hay xóa được tag `v*`.

Nhánh `main` được khóa bằng **branch ruleset** tên `Protect main` (**Settings → Rules → Rulesets**), nên mọi thay đổi phải đi qua pull request, kể cả của bạn. Nếu phải tạo lại: **New branch ruleset**, **Active**, để trống **Bypass list**, target **Include default branch**, bật **Restrict deletions**, **Block force pushes** và **Require a pull request before merging** với **Required approvals** là 0. Đừng tăng số này khi chỉ có một mình bạn: GitHub không cho tự duyệt pull request của mình, nên bạn sẽ không merge được. Bật thêm **Require status checks to pass** với ba check `Desktop tests`, `Clippy, core and xtask tests` và `cargo audit`, bỏ chọn ô **Require branches to be up to date before merging** (bật nó thì mỗi lần merge, các pull request khác phải chạy lại test). Đừng thêm `Build` hay `Rehearse signing`: không phải pull request nào cũng chạy chúng, và một check bắt buộc không báo kết quả sẽ chặn merge mãi.

Ruleset này không cản người có quyền ghi tự merge pull request của họ. Trước khi thêm người như vậy, bật thêm **Restrict updates** và đưa **Repository admin** vào **Bypass list** với chế độ **For pull requests only**: khi đó chỉ admin merge được, và vẫn phải qua pull request. Lưu ý: khi có tên trong **Bypass list**, bạn cũng merge được cả khi check đỏ, nên hãy tự nhìn check trước.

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

   Nếu có dependency thay đổi, chạy `cargo xtask licenses` rồi commit `THIRD-PARTY-LICENSES.txt`.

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
7. **Kiểm tra trước khi duyệt.** Workflow chạy theo file ở chính commit được gắn tag, nên bước duyệt này là chốt chặn cuối. Chạy trong thư mục project, trên máy bạn đã đẩy tag:

   ```powershell
   git fetch origin
   gh run list --repo ThuanTran260/git-canvas --status waiting --json workflowName,headBranch,headSha,url
   git rev-parse "v1.1.0^{commit}"
   git merge-base --is-ancestor "v1.1.0" origin/main; $LASTEXITCODE
   ```

   Rồi xem bản này phát hành **cái gì**. Chạy dòng này trước, trong cùng cửa sổ PowerShell:

   ```powershell
   $env:GIT_PAGER = "less -+R -+F"
   ```

   Nhờ nó, `git` hiện từng trang và in ký tự điều khiển thành chữ (như `ESC[2K`). Thiếu nó, một commit có thể tự xóa dòng của mình khỏi danh sách. Bấm phím cách để xem tiếp tới `(END)`, bấm `q` để thoát. Đừng thêm `--no-pager`.

   **Lần phát hành đầu tiên** chưa có tag cũ để so, nên xem toàn bộ lịch sử, và xem riêng các commit đụng tới phần build và ký:

   ```powershell
   git show "v1.1.0:packaging/update-keys.txt"
   Get-Content "$env:USERPROFILE\git-canvas-keys\minisign.pub" | Select-Object -Index 1
   git log --no-color --format="%h %ad %an %s" --date=short v1.1.0
   git log --no-color --stat --format="%h %ad %an %s" --date=short v1.1.0 -- packaging .github Cargo.lock
   ```

   **Từ lần thứ hai**, so với release công khai mới nhất (ví dụ đang phát hành 1.2.0):

   ```powershell
   $previous = gh release view --repo ThuanTran260/git-canvas --json tagName --jq .tagName
   $previous
   git show "v1.2.0:packaging/update-keys.txt"
   Get-Content "$env:USERPROFILE\git-canvas-keys\minisign.pub" | Select-Object -Index 1
   git log --no-color --format="%h %ad %an %s" --date=short "$previous^{commit}..v1.2.0"
   git diff --no-color --text "$previous^{commit}" v1.2.0 -- packaging .github Cargo.lock
   ```

   Dòng `$previous` phải in đúng tag mà **bạn** phát hành lần trước. Nếu nó in tag khác, không in gì, hoặc một lệnh `git` báo lỗi thì đừng duyệt. Ngoại lệ: chính bạn đã chuyển release trước thành pre-release (mục C hoặc D). Khi đó gán tay tag bạn phát hành lần trước, ví dụ `$previous = "v1.1.0"`, rồi chạy các lệnh `git` còn lại.

   Chỉ duyệt khi đủ cả sáu:

   - Chỉ có **đúng một** lần chạy đang chờ cho tag đó. Có hai trở lên thì Reject tất cả.
   - Lần chạy đó có `workflowName` là `Release`, và `headBranch` đúng là tag bạn vừa tự đẩy (`v1.1.0`).
   - `headSha` của nó trùng với dòng `git rev-parse` in ra.
   - Dòng `git merge-base` cho ra `0`, tức commit nằm trên `main`.
   - **Danh sách khóa** ở tag (`git show`) chỉ có khóa công khai của chính bạn, trùng với dòng lấy từ `minisign.pub`. Danh sách này chỉ được đổi khi bạn thay khóa theo mục C: bản N có thêm khóa trong `minisign-new.pub`, từ bản N+1 chỉ còn khóa đó. Ai thêm được một khóa vào đây thì về sau tự ký được bản cập nhật, không cần bạn.
   - Bạn **biết mọi commit** trong danh sách, và mọi thay đổi trong `packaging`, `.github`, `Cargo.lock`, và không dòng nào có ký tự điều khiển (`ESC[...`, `^M`...). Tên tác giả và ngày của commit giả được: commit bạn không biết thì **Reject**, dù nó ghi tên bạn.

   Mọi trường hợp khác, kể cả một lần chạy chờ duyệt mà bạn không tạo ra: mở `url` của nó và chọn **Reject**. Nếu đủ sáu điều, mở `url`, bấm **Review deployments**, chọn `release`, **Approve and deploy**.

   **Sau khi Reject một lần chạy bạn không hiểu vì sao có** (ví dụ tag đã bị dời sang commit khác, hoặc có commit hay khóa lạ): người đẩy nó có quyền ghi vào repository. Xem lại **Settings → Collaborators** và các token, đổi mật khẩu, bật xác thực hai lớp, và xem `main` có commit lạ không. Nếu có, revert nó qua pull request trước khi đặt lại tag. Sau đó xem version của tag đó đã có release công khai chưa:

   - **Chưa có**: xóa tag trên GitHub (`git push origin --delete v1.1.0`). Nếu đó là version bạn đang phát hành, chạy thêm `git tag -d v1.1.0` rồi làm lại bước 5.
   - **Đã có**: đừng xóa tag. Với release sau 1.1.1, GitHub đã khóa tag nên nó không dời được, bạn không phải sửa gì ở tag. Chỉ `v1.1.0` và `v1.1.1` không bị khóa: xóa tag của chúng thì GitHub có thể đưa release về bản nháp và app đã cài không còn thấy nó. Nếu tag của một trong hai bản này bị dời, đẩy nó về lại commit cũ (`git push --force origin v1.1.0`, từ máy còn tag đúng), rồi Reject lần chạy mà việc đó tạo ra.
8. Mở trang **Releases**: phải có 3 file (Setup, Setup `.minisig`, Portable), nhãn **Latest**, và hình ổ khóa kèm chữ **Immutable** dưới tiêu đề. Không thấy chữ đó thì bật **Settings → General → Releases → Enable release immutability**; nó chỉ có tác dụng với các release sau. Mở một bản đã cài cũ hơn để xem thẻ cập nhật hiện ra.

### Khi workflow báo lỗi

Mở job màu đỏ, đọc dòng lỗi rồi chọn đúng cách. Mỗi lần chạy lại **Sign and publish** đều phải duyệt lại (kiểm tra như bước 7).

- **Lỗi mạng** ở **Tests** hoặc **Build** (không tải được NSIS, crate...), hoặc ở **Sign and publish** (không tải được minisign, `gh` hay `git fetch` không hỏi được GitHub): chỉ cần bấm **Re-run failed jobs**. Không đặt lại tag.
- **Lỗi nằm trong source** (test hỏng, tag lệch version, thiếu release notes, commit không nằm trên `main`, khóa công khai trong `packaging/update-keys.txt` thiếu hoặc sai): chạy lại vẫn dùng đúng commit cũ nên sẽ lỗi mãi. Sửa qua pull request, merge, xóa tag cũ rồi làm lại bước 5. Chỉ làm khi version đó **chưa** có release công khai.

  ```powershell
  git push origin --delete v1.1.0
  git tag -d v1.1.0
  ```

- **`cargo audit` đỏ**: một lỗ hổng vừa được công bố. Sửa trên một branch mới theo mục F, merge, xóa tag cũ rồi làm lại bước 5. Chỉ làm khi version đó **chưa** có release công khai.
- **`apps installed from vX.Y.Z would refuse this release`**: chữ ký không được khóa nào trong `packaging/update-keys.txt` của release mới nhất chấp nhận, nên app đã cài sẽ từ chối bản này. Thường là secrets đã đổi quá sớm khi thay khóa: đặt lại hai secrets bằng khóa cũ (mục A.5) rồi **Re-run failed jobs**. Thay khóa đúng cách ở mục C.
- **`none is marked latest`**: mở trang **Releases**, **Edit** release mới nhất không phải pre-release, chọn **Set as the latest release**, lưu rồi **Re-run failed jobs**.
- **Bước `Sign the Setup exe` báo `holds no key` hoặc `no key of ... accepts`**: so dòng khóa công khai ở mục A.4 với `packaging/update-keys.txt`. File trong source thiếu hoặc sai: làm như mục trên. File đúng: secret `MINISIGN_SECRET_KEY` đang chứa khóa khác, sửa secret rồi **Re-run failed jobs**.
- **Sai mật khẩu** (`Wrong password`) hoặc thiếu secret: sửa secret trong environment `release`, rồi **Re-run failed jobs**.
- **Upload hỏng** ở bước đăng: `gh` tự xóa bản nháp nó vừa tạo. Nếu trang **Releases** vẫn còn một bản **Draft** của tag đó (lần chạy bị hủy, quá giờ hoặc mất mạng), xóa nó đi. Rồi bấm **Re-run failed jobs**.
- **`a release with the same tag name already exists`**: tag này đã có release công khai. Kiểm tra nó đủ 3 file; đủ thì không cần làm gì thêm.
- **`the build says version ... but the tag is ...`**: lần chạy bình thường không thể gặp. Đừng duyệt lại; xem log **Build** và các dependency mới đổi.

Pull request đụng tới `packaging/`, `crates/xtask/` hoặc `release.yml` sẽ build và ký thử bằng một khóa dùng một lần. Lần chạy đó không đọc secrets của bạn.

## C. Thay khóa, qua hai bản phát hành

App đã cài chỉ tin các khóa công khai được build sẵn bên trong nó. Vì vậy phải cho nó biết khóa mới trước khi ký bằng khóa mới.

Trước khi công khai, workflow kiểm tra chữ ký bằng `packaging/update-keys.txt` của release mới nhất (bước **Check the signature against the latest release**). Nếu bạn đổi secrets quá sớm, lần chạy dừng ở đó, hoặc sớm hơn ở bước ký, và không có gì được đăng.

1. Tạo khóa mới như mục A.2 và A.3, đặt tên khác: `-p minisign-new.pub -s minisign-new.key`.
2. **Bản N**: thêm khóa công khai mới vào `packaging/update-keys.txt`, **giữ** khóa cũ, **chưa** đổi secrets (bản này vẫn ký bằng khóa cũ). Phát hành.
3. Chờ một thời gian cho người dùng cập nhật lên bản N.
4. **Bản N+1**: đổi cả hai secrets sang khóa mới, xóa khóa cũ khỏi `update-keys.txt`. Phát hành.

Ai còn ở bản cũ hơn N khi N+1 ra sẽ thấy lỗi chữ ký. Họ tải bộ cài từ trang Releases và cài đè.

- **Khóa bị lộ**: làm như trên càng sớm càng tốt, bật xác thực hai lớp cho tài khoản GitHub, xem lại ai có quyền ghi và kiểm tra trang Releases không có bản lạ. Bản app cũ vẫn tin khóa cũ cho tới khi nó được cập nhật.
- **Khóa hoặc mật khẩu bị mất**: không làm được bản N. Tạo khóa mới, đổi cả `update-keys.txt` và secrets; mọi người phải tải và cài tay một lần. Workflow sẽ chặn bản này, đúng vì app đã cài không nhận nó. Để đi tiếp, trên trang **Releases** hãy **Edit** từng release phát hành bằng workflow này và chọn **Set as a pre-release**, rồi **Re-run failed jobs**. Làm việc này chỉ khi khóa thật sự đã mất.

## D. Sau một bản lỗi

- Phát hành **version cao hơn** (ví dụ 1.1.1). App không quay về bản cũ.
- Đừng thay file trong release cũ và đừng dùng lại số version.
- Với release sau 1.1.1, GitHub không cho đổi file và tag đã công khai. Xóa release cũng không lấy lại được số version: tag đó không bao giờ dùng lại được. Tiêu đề, release notes, dấu pre-release và latest vẫn sửa được, nên cách ở dòng dưới vẫn làm được.
- Nếu bản lỗi nguy hiểm, trong lúc chờ bản sửa: mở release đó, **Edit**, chọn **Set as a pre-release**, lưu. App ngừng mời cập nhật lên nó. Người đã cài vẫn cần bản sửa. Đừng thay khóa trong bản sửa đó: khi mọi release đều là pre-release, workflow không còn danh sách nào để kiểm tra và chỉ in cảnh báo.

## E. Không được đổi sau release công khai đầu tiên

**Bản cũ** đã cài là bên tìm, tải và chạy Setup của bản mới. Đổi một trong các thứ dưới đây thì bản cũ không còn thấy hay cài được bản mới, hoặc làm mất ngày đã tô, và thường không báo gì.

- **Trên GitHub**: repository `ThuanTran260/git-canvas`; tag `vX.Y.Z`; hai file `GitHub-Contribution-Filler-Setup-X.Y.Z.exe` và `GitHub-Contribution-Filler-Setup-X.Y.Z.exe.minisig`.
- **Chữ ký**: minisign Ed25519 dạng prehashed, comment `git-canvas setup X.Y.Z`; file Setup không quá 64 MB. Thay khóa chỉ theo mục C.
- **Lệnh chạy Setup**: Setup mới phải hiểu `/S /NCRC /UPDATE` và chạy được mà không cần quyền admin (`RequestExecutionLevel user`).
- **Tên trên máy**: mutex `com.thuantran.github-contribution-filler.desktop`; registry key `HKCU\Software\GitHubContributionFiller` và value `InstallDir`; tên sản phẩm `GitHub Contribution Filler` (cũng là tên file exe); thư mục `%APPDATA%\com.thuantran.github-contribution-filler`.
- **File `.tool-update.json`**: các trường `installing`, `draft` (`year`, `counts`, `only_empty_cells`) và `shown`. Được thêm trường mới, không đổi tên hay đổi nghĩa trường cũ.

Test trong `crates/core/tests/release_files.rs` báo lỗi khi app và `installer.nsi` lệch nhau về mutex, registry hoặc `/UPDATE`. Đổi cả hai phía cùng lúc thì test không biết.

## F. Giữa hai lần phát hành

**Pull request `actions` của Dependabot.** Mỗi tuần, Dependabot gom các bản mới của GitHub Actions vào một pull request. Đọc phần thay đổi: chỉ được có các dòng `uses:` đổi mã commit và số version, và tên action giữ nguyên. Rồi merge khi các check đã xanh.

**Pull request vá lỗi crate.** Dependabot chỉ mở pull request cho crate khi có bản vá bảo mật. Test giấy phép sẽ đỏ cho tới khi bạn tạo lại `THIRD-PARTY-LICENSES.txt`. Ví dụ với pull request số 20 (đổi `20` thành số của bạn):

```powershell
gh pr checkout 20
cargo xtask licenses
git add THIRD-PARTY-LICENSES.txt crates/xtask/src/licenses.rs
git commit -m "chore: update the license list"
git push
```

Nếu `cargo xtask licenses` dừng và nhắc tới một bảng (`PARTS`, `UPSTREAM`, `LEFT_OUT` hoặc `FONTS`) trong `crates/xtask/src/licenses.rs`, hãy xem các file giấy phép trong source của bản crate mới trước. Sau đó mới sửa bảng và chạy lại lệnh. Nếu bạn sửa file trong `packaging/licenses`, thêm cả thư mục đó vào `git add`.

Có nhiều pull request loại này thì làm xong và merge từng cái một. Dependabot tự cập nhật những cái bạn chưa đẩy commit vào.

Merge xong thì app đã cài vẫn còn lỗi đó: người dùng chỉ nhận bản vá khi bạn phát hành bản mới (mục B).

**`cargo audit` đỏ.** Một lỗ hổng vừa công bố làm đỏ mọi pull request đang mở, dù bạn không đổi crate nào. Sửa ngay trong pull request bạn muốn merge trước. Ví dụ crate bị nêu tên là `tokio`:

```powershell
cargo update -p tokio
cargo xtask licenses
git add Cargo.lock THIRD-PARTY-LICENSES.txt crates/xtask/src/licenses.rs
git commit -m "fix: update tokio for a security advisory"
git push
```

Nếu chưa có bản vá (`No fixed upgrade is available!`), hoặc `cargo update` không lên tới phiên bản nêu ở dòng `Solution` vì một crate khác giữ bản cũ, hãy tự đánh giá rủi ro. Chấp nhận được thì cũng trong pull request đó, thêm ID kèm lý do và ngày vào `.cargo/audit.toml` (chưa có file thì tạo mới):

```toml
[advisories]
ignore = ["RUSTSEC-2026-0000"] # reason, date
```

Merge xong, các pull request khác vẫn đỏ. **Re-run** không giúp được, vì nó chạy lại trên commit cũ. Đưa `main` mới vào từng cái, ví dụ số 21: `gh pr update-branch 21`.

**Crate nằm trong `vendor`.** Không công cụ nào ở trên kiểm tra `vendor/iced_tiny_skia`. Khi cập nhật `iced`, hãy tự xem bản gốc có vá lỗi bảo mật nào không.

**Cảnh báo CodeQL.** Xem tại https://github.com/ThuanTran260/git-canvas/security/code-scanning. Cảnh báo đúng thì sửa code. Cảnh báo sai thì bấm **Dismiss alert** và chọn lý do.

**Kẹt không merge được.** Đừng tắt ruleset ngay. Xem check bắt buộc đang ở trạng thái nào:

- **Đỏ hoặc bị hủy**: mở lần chạy và đọc lỗi. Lỗi mạng hay bị hủy thì bấm **Re-run all jobs**. Lỗi thật thì sửa trong pull request. Đừng bao giờ tắt ruleset để merge một check đỏ.
- **Chưa báo kết quả, pull request từ fork**: GitHub chờ bạn cho phép chạy. Đọc kỹ phần thay đổi, nhất là trong `.github`, rồi bấm **Approve workflows to run**.
- **Chưa báo kết quả, pull request có conflict**: GitHub không chạy workflow cho tới khi bạn sửa xong conflict.
- **Chưa báo kết quả, commit cuối có `[skip ci]`**: đẩy thêm một commit không có chữ đó.
- **Tên job trong `ci.yml` đã đổi**: sửa tên check trong **Settings → Rules → Rulesets → Protect main** cho khớp.

Chỉ khi không rơi vào trường hợp nào ở trên và bạn đã tự chạy test trên máy: vào ruleset đó, đổi **Enforcement status** thành **Disabled**, merge, rồi đặt lại **Active** ngay.
