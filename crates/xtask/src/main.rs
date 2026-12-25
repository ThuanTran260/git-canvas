#![forbid(unsafe_code)]

mod licenses;

use std::env;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use sha2::{Digest, Sha256};

const PRODUCT_NAME: &str = "GitHub Contribution Filler";
const MAX_PORTABLE_EXE_BYTES: u64 = 35 * 1024 * 1024;
const MAX_SETUP_EXE_BYTES: u64 = 25 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
struct ReleaseArtifacts {
    portable_path: PathBuf,
    portable_bytes: u64,
    setup_path: PathBuf,
    setup_bytes: u64,
}

fn portable_exe_name(version: &str) -> String {
    format!("{PRODUCT_NAME} Portable {version}.exe")
}

fn setup_exe_name(version: &str) -> String {
    format!("{PRODUCT_NAME} Setup {version}.exe")
}

/// Formats the lowercase SHA-256 hex digest of an in-memory byte slice.
fn format_sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path)
        .map_err(|err| format!("Không thể đọc tệp {} để tính SHA-256: {err}", path.display()))?;
    Ok(format_sha256_hex(&bytes))
}

/// Locates `makensis.exe` checking `PATH`, `Program Files (x86)`, `Program Files`, and `%LOCALAPPDATA%\tauri\NSIS`.
fn find_makensis_with(
    path_env: Option<&OsStr>,
    local_app_data: Option<&Path>,
    program_files_x86: Option<&Path>,
    program_files: Option<&Path>,
) -> Result<PathBuf, String> {
    let mut searched = Vec::new();

    if let Some(raw_path) = path_env {
        // Empty and relative entries would resolve against the current directory.
        for dir in env::split_paths(raw_path).filter(|dir| dir.is_absolute()) {
            let candidate = dir.join("makensis.exe");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
        searched.push("%PATH%\\makensis.exe".to_string());
    }

    let candidates = [
        program_files_x86.map(|base| base.join("NSIS").join("makensis.exe")),
        program_files.map(|base| base.join("NSIS").join("makensis.exe")),
        local_app_data.map(|base| base.join("tauri").join("NSIS").join("makensis.exe")),
    ];

    for candidate in candidates.into_iter().flatten() {
        if candidate.is_file() {
            return Ok(candidate);
        }
        searched.push(candidate.display().to_string());
    }

    Err(format!(
        "Không tìm thấy makensis.exe. Đã kiểm tra: {}. Hãy cài đặt NSIS 3 hoặc đặt makensis.exe vào PATH.",
        searched.join(", ")
    ))
}

fn find_makensis() -> Result<PathBuf, String> {
    let path_env = env::var_os("PATH");
    let local_app_data = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let program_files_x86 = env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(r"C:\Program Files (x86)")));
    let program_files = env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(r"C:\Program Files")));

    find_makensis_with(
        path_env.as_deref(),
        local_app_data.as_deref(),
        program_files_x86.as_deref(),
        program_files.as_deref(),
    )
}

fn resolve_workspace_root() -> Result<PathBuf, String> {
    if let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
    {
        if root.join("Cargo.toml").is_file() {
            return Ok(root.to_path_buf());
        }
    }

    let cwd = env::current_dir()
        .map_err(|err| format!("Không thể xác định thư mục làm việc hiện tại: {err}"))?;
    if cwd.join("Cargo.toml").is_file() {
        return Ok(cwd);
    }

    Err("Không tìm thấy Cargo.toml ở workspace root.".to_string())
}

fn assert_safe_output_dir(
    workspace_root: &Path,
    dir: &Path,
    expected_name: &str,
) -> Result<(), String> {
    if !workspace_root.join("Cargo.toml").is_file() {
        return Err(format!(
            "Workspace root không hợp lệ: {}",
            workspace_root.display()
        ));
    }
    if dir.parent() != Some(workspace_root) || dir.file_name() != Some(OsStr::new(expected_name)) {
        return Err(format!(
            "Từ chối thao tác trên thư mục đầu ra không hợp lệ: {}",
            dir.display()
        ));
    }
    Ok(())
}

/// Verifies `dir` contains strictly the expected Portable and Setup executables within size bounds.
fn verify_release_dir(dir: &Path, version: &str) -> Result<ReleaseArtifacts, String> {
    if !dir.is_dir() {
        return Err(format!(
            "Thư mục phát hành không tồn tại hoặc không phải thư mục: {}",
            dir.display()
        ));
    }

    let expected_portable = portable_exe_name(version);
    let expected_setup = setup_exe_name(version);

    let entries = fs::read_dir(dir)
        .map_err(|err| format!("Không thể đọc thư mục {}: {err}", dir.display()))?;

    let mut portable: Option<(PathBuf, u64)> = None;
    let mut setup: Option<(PathBuf, u64)> = None;

    for entry_res in entries {
        let entry = entry_res
            .map_err(|err| format!("Lỗi liệt kê thư mục {}: {err}", dir.display()))?;
        let path = entry.path();
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();

        let file_type = entry
            .file_type()
            .map_err(|err| format!("Không thể kiểm tra loại tệp {}: {err}", path.display()))?;
        if !file_type.is_file() {
            return Err(format!(
                "Phát hiện mục không phải tệp thông thường trong thư mục phát hành: {}",
                path.display()
            ));
        }

        let size = entry
            .metadata()
            .map_err(|err| format!("Không thể đọc kích thước {}: {err}", path.display()))?
            .len();

        if name_str == expected_portable.as_str() {
            portable = Some((path, size));
        } else if name_str == expected_setup.as_str() {
            setup = Some((path, size));
        } else {
            return Err(format!(
                "Phát hiện tệp không hợp lệ trong thư mục phát hành: {}",
                path.display()
            ));
        }
    }

    let (portable_path, portable_bytes) = portable.ok_or_else(|| {
        format!("Thiếu tệp Portable dự kiến trong {}: {expected_portable}", dir.display())
    })?;
    let (setup_path, setup_bytes) = setup.ok_or_else(|| {
        format!("Thiếu tệp Setup dự kiến trong {}: {expected_setup}", dir.display())
    })?;

    if portable_bytes == 0 || portable_bytes >= MAX_PORTABLE_EXE_BYTES {
        return Err(format!(
            "Kích thước Portable EXE không hợp lệ: {portable_bytes} bytes (yêu cầu: 1..{MAX_PORTABLE_EXE_BYTES} bytes)"
        ));
    }
    if setup_bytes == 0 || setup_bytes >= MAX_SETUP_EXE_BYTES {
        return Err(format!(
            "Kích thước Setup EXE không hợp lệ: {setup_bytes} bytes (yêu cầu: 1..{MAX_SETUP_EXE_BYTES} bytes)"
        ));
    }

    Ok(ReleaseArtifacts {
        portable_path,
        portable_bytes,
        setup_path,
        setup_bytes,
    })
}

fn format_lock_error(action: &str, path: &Path, err: &io::Error) -> String {
    format!(
        "Không thể {action} '{}' (có thể tệp .exe đang chạy — hãy đóng ứng dụng rồi thử lại): {err}",
        path.display()
    )
}

/// Runs `build(staging_dir)` and atomically swaps `staging_dir` into `release_dir` on success.
fn swap_release_dir<F>(
    release_dir: &Path,
    staging_dir: &Path,
    build: F,
) -> Result<(), String>
where
    F: FnOnce(&Path) -> Result<(), String>,
{
    if staging_dir.exists() {
        fs::remove_dir_all(staging_dir)
            .map_err(|err| format_lock_error("dọn thư mục tạm", staging_dir, &err))?;
    }

    if let Err(err) = build(staging_dir) {
        let _ = fs::remove_dir_all(staging_dir);
        return Err(err);
    }

    let backup_dir = release_dir.with_file_name("release.old");
    if backup_dir.exists() {
        fs::remove_dir_all(&backup_dir)
            .map_err(|err| format_lock_error("xóa bản sao lưu cũ", &backup_dir, &err))?;
    }

    let had_existing = release_dir.exists();
    if had_existing {
        if let Err(err) = fs::rename(release_dir, &backup_dir) {
            let _ = fs::remove_dir_all(staging_dir);
            return Err(format_lock_error("thay thế thư mục release", release_dir, &err));
        }
    }

    if let Err(err) = fs::rename(staging_dir, release_dir) {
        if had_existing {
            let _ = fs::rename(&backup_dir, release_dir);
        }
        return Err(format_lock_error("chuyển thư mục release mới", release_dir, &err));
    }

    if had_existing && backup_dir.exists() {
        fs::remove_dir_all(&backup_dir)
            .map_err(|err| format_lock_error("xóa thư mục sao lưu release.old", &backup_dir, &err))?;
    }

    Ok(())
}

/// Output directory forced on cargo, so the packaged exe is always the one just built.
fn release_target_dir(workspace_root: &Path) -> PathBuf {
    workspace_root.join("target")
}

fn release_exe_path(workspace_root: &Path) -> PathBuf {
    release_target_dir(workspace_root)
        .join("release")
        .join("git-canvas-desktop.exe")
}

fn release_build_command(cargo: &OsStr, workspace_root: &Path) -> Command {
    let mut command = Command::new(cargo);
    command
        .current_dir(workspace_root)
        .args(["build", "--release", "-p", "git-canvas-desktop", "--target-dir"])
        .arg(release_target_dir(workspace_root))
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET");
    command
}

/// A leftover exe must never be packaged if cargo writes elsewhere (e.g. `build.target` config).
fn remove_stale_exe(exe: &Path) -> Result<(), String> {
    match fs::remove_file(exe) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format_lock_error("xóa tệp build cũ", exe, &err)),
    }
}

/// The run of NSIS that makes the Setup exe from the Portable one.
fn nsis_command(
    makensis: &OsStr,
    workspace_root: &Path,
    version: &str,
    portable: &Path,
    setup: &Path,
) -> Command {
    let mut command = Command::new(makensis);
    command
        .current_dir(workspace_root)
        .arg("/V3")
        .arg(format!("/DPRODUCT_NAME={PRODUCT_NAME}"))
        .arg(format!("/DVERSION={version}"))
        .arg(format!("/DPORTABLE_SRC={}", portable.display()))
        .arg(format!("/DOUT_SETUP={}", setup.display()))
        .arg(format!("/DICON_FILE={}", workspace_root.join("build").join("icon.ico").display()))
        .arg(format!("/DLICENSE_SRC={}", workspace_root.join("LICENSE").display()))
        .arg(format!("/DTHIRD_PARTY_SRC={}", workspace_root.join(licenses::OUTPUT).display()))
        .arg(format!("/DREPO_ROOT={}", workspace_root.display()))
        .arg(workspace_root.join("packaging").join("installer.nsi"));
    command
}

/// No package goes out without the license texts compiled into the exe.
fn verify_exe_holds_licenses(exe: &Path) -> Result<(), String> {
    let bytes = fs::read(exe)
        .map_err(|err| format!("Không thể đọc {} để tìm văn bản giấy phép: {err}", exe.display()))?;
    let title = licenses::TITLE.as_bytes();
    if bytes.windows(title.len()).any(|window| window == title) {
        Ok(())
    } else {
        Err(format!(
            "{} không chứa văn bản giấy phép (THIRD-PARTY-LICENSES.txt), nên không được phát hành.",
            exe.display()
        ))
    }
}

/// No package goes out that needs the Visual C++ runtime: a fresh Windows may lack it, and no
/// package brings it. A `RUSTFLAGS` variable silently replaces `+crt-static` of `.cargo/config.toml`.
fn verify_exe_needs_no_runtime(exe: &Path) -> Result<(), String> {
    let mut bytes = fs::read(exe)
        .map_err(|err| format!("Không thể đọc {} để tìm vcruntime140: {err}", exe.display()))?;
    // Windows ignores the letter case of a DLL name.
    bytes.make_ascii_lowercase();
    let name = b"vcruntime140";
    if bytes.windows(name.len()).any(|window| window == name) {
        Err(format!(
            "{} cần vcruntime140.dll, thứ một máy Windows mới có thể thiếu, nên không được phát hành. \
             Kiểm tra biến môi trường RUSTFLAGS: nó thay thế cấu hình trong .cargo/config.toml.",
            exe.display()
        ))
    } else {
        Ok(())
    }
}

/// Reads the literal `[package] version` of the desktop crate.
fn desktop_version(workspace_root: &Path) -> Result<String, String> {
    let manifest = workspace_root
        .join("crates")
        .join("desktop")
        .join("Cargo.toml");
    let text = fs::read_to_string(&manifest)
        .map_err(|err| format!("Không thể đọc {}: {err}", manifest.display()))?;

    text.lines()
        .map(str::trim)
        .skip_while(|line| *line != "[package]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim() == "version")
        .and_then(|(_, value)| value.trim().strip_prefix('"')?.split_once('"'))
        .map(|(version, _)| version.to_string())
        .ok_or_else(|| {
            format!(
                "Không tìm thấy [package] version trong {}",
                manifest.display()
            )
        })
}

fn run_dist_win() -> Result<(), String> {
    let workspace_root = resolve_workspace_root()?;
    let release_dir = workspace_root.join("release");
    let staging_dir = workspace_root.join("release.tmp");
    assert_safe_output_dir(&workspace_root, &release_dir, "release")?;
    assert_safe_output_dir(&workspace_root, &staging_dir, "release.tmp")?;

    let version = desktop_version(&workspace_root)?;
    let makensis = find_makensis()?;
    let nsi_script = workspace_root.join("packaging").join("installer.nsi");
    if !nsi_script.is_file() {
        return Err(format!("Không tìm thấy NSIS script: {}", nsi_script.display()));
    }
    let icon_file = workspace_root.join("build").join("icon.ico");
    if !icon_file.is_file() {
        return Err(format!("Không tìm thấy tệp biểu tượng: {}", icon_file.display()));
    }

    println!("Using makensis: {}", makensis.display());

    swap_release_dir(&release_dir, &staging_dir, |stage| {
        fs::create_dir_all(stage)
            .map_err(|err| format!("Không thể tạo thư mục tạm {}: {err}", stage.display()))?;

        let cargo = env::var_os("CARGO").unwrap_or_else(|| OsStr::new("cargo").to_os_string());
        let built_exe = release_exe_path(&workspace_root);
        remove_stale_exe(&built_exe)?;
        let build_status = release_build_command(&cargo, &workspace_root)
            .status()
            .map_err(|err| format!("Không thể chạy cargo build --release: {err}"))?;
        if !build_status.success() {
            return Err(format!(
                "cargo build --release -p git-canvas-desktop thất bại với mã {build_status}"
            ));
        }

        if !built_exe.is_file() {
            return Err(format!(
                "Không tìm thấy tệp thực thi sau khi build: {}",
                built_exe.display()
            ));
        }

        let portable_dst = stage.join(portable_exe_name(&version));
        fs::copy(&built_exe, &portable_dst).map_err(|err| {
            format!(
                "Không thể sao chép {} sang {}: {err}",
                built_exe.display(),
                portable_dst.display()
            )
        })?;
        verify_exe_holds_licenses(&portable_dst)?;
        verify_exe_needs_no_runtime(&portable_dst)?;

        let setup_dst = stage.join(setup_exe_name(&version));
        let nsis_status = nsis_command(makensis.as_os_str(), &workspace_root, &version, &portable_dst, &setup_dst)
            .status()
            .map_err(|err| format!("Không thể chạy makensis.exe: {err}"))?;
        if !nsis_status.success() {
            return Err(format!("makensis.exe thất bại với mã {nsis_status}"));
        }

        verify_release_dir(stage, &version)?;
        Ok(())
    })?;

    let artifacts = verify_release_dir(&release_dir, &version)?;
    let portable_sha = sha256_file_hex(&artifacts.portable_path)?;
    let setup_sha = sha256_file_hex(&artifacts.setup_path)?;

    println!();
    println!("Release artifacts verified in {}:", release_dir.display());
    println!(
        "  Portable: {} ({} bytes | {:.2} MiB) SHA-256: {}",
        portable_exe_name(&version),
        artifacts.portable_bytes,
        artifacts.portable_bytes as f64 / (1024.0 * 1024.0),
        portable_sha
    );
    println!(
        "  Setup:    {} ({} bytes | {:.2} MiB) SHA-256: {}",
        setup_exe_name(&version),
        artifacts.setup_bytes,
        artifacts.setup_bytes as f64 / (1024.0 * 1024.0),
        setup_sha
    );

    Ok(())
}

fn print_usage() {
    println!("Usage: cargo xtask <COMMAND>");
    println!();
    println!("Commands:");
    println!("  dist-win    Build release Portable & NSIS Setup EXEs into release/");
    println!("  licenses    Write THIRD-PARTY-LICENSES.txt from the dependencies of the app");
    println!("  --help, -h  Show this help message");
}

fn run_cli<I>(args: I) -> Result<(), String>
where
    I: IntoIterator<Item = String>,
{
    let args: Vec<String> = args.into_iter().collect();
    match args.as_slice() {
        [flag] if flag == "--help" || flag == "-h" || flag == "help" => {
            print_usage();
            Ok(())
        }
        [cmd] if cmd == "dist-win" => run_dist_win(),
        [cmd] if cmd == "licenses" => resolve_workspace_root().and_then(|root| licenses::write(&root)),
        [] => Err("Thiếu lệnh xtask. Dùng --help để xem hướng dẫn.".to_string()),
        _ => Err(format!(
            "Tham số không hợp lệ: {}. Dùng --help để xem hướng dẫn.",
            args.join(" ")
        )),
    }
}

fn main() -> ExitCode {
    match run_cli(env::args().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("xtask error: {err}");
            print_usage();
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::fs::File;
    use tempfile::TempDir;

    fn create_sized_file(path: &Path, len: u64) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        let file = File::create(path).expect("create test file");
        file.set_len(len).expect("set test file len");
    }

    #[test]
    fn format_sha256_hex_matches_known_vectors() {
        assert_eq!(
            format_sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            format_sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn find_makensis_with_respects_priority_and_errors_when_absent() {
        let tmp = TempDir::new().expect("temp dir");
        let path_dir = tmp.path().join("path_bin");
        let pf86 = tmp.path().join("pf86");
        let pf = tmp.path().join("pf");
        let local = tmp.path().join("local");

        let err = find_makensis_with(
            Some(path_dir.as_os_str()),
            Some(&local),
            Some(&pf86),
            Some(&pf),
        )
        .expect_err("should fail when makensis is absent");
        assert!(err.contains("makensis.exe"));

        let local_exe = local.join("tauri").join("NSIS").join("makensis.exe");
        create_sized_file(&local_exe, 16);
        assert_eq!(
            find_makensis_with(None, Some(&local), Some(&pf86), Some(&pf)).unwrap(),
            local_exe
        );

        let pf_exe = pf.join("NSIS").join("makensis.exe");
        create_sized_file(&pf_exe, 16);
        assert_eq!(
            find_makensis_with(None, Some(&local), Some(&pf86), Some(&pf)).unwrap(),
            pf_exe
        );

        let pf86_exe = pf86.join("NSIS").join("makensis.exe");
        create_sized_file(&pf86_exe, 16);
        assert_eq!(
            find_makensis_with(None, Some(&local), Some(&pf86), Some(&pf)).unwrap(),
            pf86_exe
        );

        let path_exe = path_dir.join("makensis.exe");
        create_sized_file(&path_exe, 16);
        let path_env = OsString::from(path_dir.as_os_str());
        assert_eq!(
            find_makensis_with(Some(&path_env), Some(&local), Some(&pf86), Some(&pf)).unwrap(),
            path_exe
        );
    }

    #[test]
    fn verify_release_dir_enforces_exact_two_file_layout_and_size_bounds() {
        let tmp = TempDir::new().expect("temp dir");
        let portable_name = portable_exe_name("1.0.0");
        let setup_name = setup_exe_name("1.0.0");
        let missing = tmp.path().join("does-not-exist");
        assert!(verify_release_dir(&missing, "1.0.0").is_err());

        let valid_dir = tmp.path().join("valid");
        fs::create_dir_all(&valid_dir).expect("mkdir");
        create_sized_file(&valid_dir.join(&portable_name), 1024);
        create_sized_file(&valid_dir.join(&setup_name), 512);
        let verified = verify_release_dir(&valid_dir, "1.0.0").expect("valid 2-file layout");
        assert_eq!(verified.portable_bytes, 1024);
        assert_eq!(verified.setup_bytes, 512);

        // Rejects leaked config/history files
        create_sized_file(&valid_dir.join(".tool-config.json"), 10);
        assert!(verify_release_dir(&valid_dir, "1.0.0").is_err());
        fs::remove_file(valid_dir.join(".tool-config.json")).expect("cleanup");

        create_sized_file(&valid_dir.join(".tool-history.json"), 10);
        assert!(verify_release_dir(&valid_dir, "1.0.0").is_err());
        fs::remove_file(valid_dir.join(".tool-history.json")).expect("cleanup");

        // Rejects extra file
        create_sized_file(&valid_dir.join("extra.exe"), 10);
        assert!(verify_release_dir(&valid_dir, "1.0.0").is_err());
        fs::remove_file(valid_dir.join("extra.exe")).expect("cleanup");

        // Rejects subdirectory
        fs::create_dir_all(valid_dir.join("subdir")).expect("mkdir sub");
        assert!(verify_release_dir(&valid_dir, "1.0.0").is_err());
        fs::remove_dir(valid_dir.join("subdir")).expect("rmdir sub");

        // Rejects 0-byte exe
        create_sized_file(&valid_dir.join(&portable_name), 0);
        assert!(verify_release_dir(&valid_dir, "1.0.0").is_err());

        // Rejects oversized portable (>= MAX_PORTABLE_EXE_BYTES)
        create_sized_file(&valid_dir.join(&portable_name), MAX_PORTABLE_EXE_BYTES);
        assert!(verify_release_dir(&valid_dir, "1.0.0").is_err());

        // Restore valid portable, test oversized setup (>= MAX_SETUP_EXE_BYTES)
        create_sized_file(&valid_dir.join(&portable_name), 1024);
        create_sized_file(&valid_dir.join(&setup_name), MAX_SETUP_EXE_BYTES);
        assert!(verify_release_dir(&valid_dir, "1.0.0").is_err());

        // Rejects missing setup
        fs::remove_file(valid_dir.join(&setup_name)).expect("rm setup");
        assert!(verify_release_dir(&valid_dir, "1.0.0").is_err());
    }

    #[test]
    fn swap_release_dir_preserves_previous_on_error_and_swaps_on_ok() {
        let tmp = TempDir::new().expect("temp dir");
        let release_dir = tmp.path().join("release");
        let staging_dir = tmp.path().join("release.tmp");

        fs::create_dir_all(&release_dir).expect("mkdir release");
        fs::write(release_dir.join("old.txt"), b"keep-me").expect("write old");

        let err = swap_release_dir(&release_dir, &staging_dir, |stage| {
            fs::create_dir_all(stage).expect("mkdir stage");
            fs::write(stage.join("partial.txt"), b"bad").expect("write partial");
            Err("simulated build failure".to_string())
        })
        .expect_err("should propagate build error");
        assert!(err.contains("simulated build failure"));
        assert_eq!(
            fs::read(release_dir.join("old.txt")).expect("old still intact"),
            b"keep-me"
        );
        assert!(!staging_dir.exists());

        swap_release_dir(&release_dir, &staging_dir, |stage| {
            fs::create_dir_all(stage).expect("mkdir stage");
            fs::write(stage.join("new.txt"), b"fresh").expect("write fresh");
            Ok(())
        })
        .expect("swap should succeed");

        assert!(!release_dir.join("old.txt").exists());
        assert_eq!(
            fs::read(release_dir.join("new.txt")).expect("new present"),
            b"fresh"
        );
        assert!(!staging_dir.exists());
        assert!(!tmp.path().join("release.old").exists());
    }

    #[test]
    fn cli_help_and_safe_output_dir_guards() {
        assert!(run_cli(["--help".to_string()]).is_ok());
        assert!(run_cli(["-h".to_string()]).is_ok());
        assert!(run_cli(Vec::<String>::new()).is_err());
        assert!(run_cli(["unknown-cmd".to_string()]).is_err());

        let tmp = TempDir::new().expect("temp dir");
        fs::write(tmp.path().join("Cargo.toml"), "[workspace]\n").expect("write Cargo.toml");
        assert!(assert_safe_output_dir(tmp.path(), &tmp.path().join("release"), "release").is_ok());
        assert!(assert_safe_output_dir(tmp.path(), &tmp.path().join("other"), "release").is_err());
        assert!(assert_safe_output_dir(tmp.path(), Path::new(r"C:\release"), "release").is_err());
    }

    #[test]
    fn find_makensis_skips_relative_and_empty_path_entries() {
        struct RemoveOnDrop(PathBuf);
        impl Drop for RemoveOnDrop {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
            }
        }

        // An empty entry resolves against the current directory.
        let planted = PathBuf::from("makensis.exe");
        create_sized_file(&planted, 16);
        let _planted_guard = RemoveOnDrop(planted);
        assert!(find_makensis_with(Some(OsStr::new("")), None, None, None).is_err());

        let relative_root = tempfile::Builder::new()
            .prefix("relative-path-entry")
            .tempdir_in(".")
            .expect("temp dir in cwd");
        let relative = PathBuf::from(relative_root.path().file_name().expect("dir name"));
        create_sized_file(&relative.join("makensis.exe"), 16);
        assert!(find_makensis_with(Some(relative.as_os_str()), None, None, None).is_err());

        let tmp = TempDir::new().expect("temp dir");
        let absolute_exe = tmp.path().join("makensis.exe");
        create_sized_file(&absolute_exe, 16);
        let path_env = env::join_paths([relative.as_path(), tmp.path()]).expect("join PATH");
        assert_eq!(
            find_makensis_with(Some(&path_env), None, None, None).unwrap(),
            absolute_exe
        );
    }

    #[test]
    fn release_exe_path_uses_workspace_target_dir() {
        let root = Path::new(r"C:\workspace");
        let target = root.join("target");

        // Run with CARGO_TARGET_DIR set to prove it is ignored.
        env::set_var("CARGO_TARGET_DIR", r"C:\elsewhere");
        let exe = release_exe_path(root);
        env::remove_var("CARGO_TARGET_DIR");
        assert_eq!(exe, target.join("release").join("git-canvas-desktop.exe"));

        let command = release_build_command(OsStr::new("cargo"), root);
        let args: Vec<&OsStr> = command.get_args().collect();
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "--target-dir" && pair[1] == target.as_os_str()));
        for name in ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_BUILD_TARGET"] {
            assert!(
                command
                    .get_envs()
                    .any(|(key, value)| key == name && value.is_none()),
                "{name} must be removed from the build environment"
            );
        }
    }

    #[test]
    fn stale_release_exe_is_removed_before_build() {
        let tmp = TempDir::new().expect("temp dir");
        let exe = tmp.path().join("git-canvas-desktop.exe");
        assert!(remove_stale_exe(&exe).is_ok());
        create_sized_file(&exe, 16);
        remove_stale_exe(&exe).expect("remove stale exe");
        assert!(!exe.exists());
    }

    #[test]
    fn the_setup_is_built_with_the_license_texts() {
        let root = Path::new(r"C:\workspace");
        let command = nsis_command(
            OsStr::new("makensis"),
            root,
            "1.2.3",
            Path::new("portable.exe"),
            Path::new("setup.exe"),
        );
        let args: Vec<String> =
            command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect();
        for expected in [
            format!("/DLICENSE_SRC={}", root.join("LICENSE").display()),
            format!("/DTHIRD_PARTY_SRC={}", root.join("THIRD-PARTY-LICENSES.txt").display()),
        ] {
            assert!(args.contains(&expected), "{expected} in {args:?}");
        }
        // NSIS reads its defines only before the script.
        assert_eq!(args.last(), Some(&root.join("packaging").join("installer.nsi").display().to_string()));
    }

    #[test]
    fn a_portable_exe_without_the_license_texts_is_refused() {
        let tmp = TempDir::new().expect("temp dir");
        let exe = tmp.path().join("portable.exe");
        assert!(verify_exe_holds_licenses(&exe).is_err(), "no file");

        // The title cut off, as other bytes could have it.
        let title = licenses::TITLE.as_bytes();
        fs::write(&exe, [b"MZ", &title[..title.len() - 1], b"\0\0"].concat()).expect("write");
        let err = verify_exe_holds_licenses(&exe).expect_err("no license text");
        assert!(err.contains("portable.exe"), "{err}");

        fs::write(&exe, [b"MZ\0\0".as_slice(), title, b"\r\n"].concat()).expect("write");
        verify_exe_holds_licenses(&exe).expect("holds the text");
    }

    #[test]
    fn a_portable_exe_that_needs_the_c_runtime_dll_is_refused() {
        let tmp = TempDir::new().expect("temp dir");
        let exe = tmp.path().join("portable.exe");
        // As the import table has it, and in other letter cases: Windows ignores the case.
        for name in ["VCRUNTIME140.dll", "vcruntime140.dll", "VcRuntime140_1.dll"] {
            fs::write(&exe, [b"MZ\0\0".as_slice(), name.as_bytes(), b"\0"].concat()).expect("write");
            let err = verify_exe_needs_no_runtime(&exe).expect_err(name);
            assert!(err.contains("portable.exe"), "{err}");
        }
    }

    #[test]
    fn a_portable_exe_with_the_c_runtime_inside_is_accepted() {
        let tmp = TempDir::new().expect("temp dir");
        let exe = tmp.path().join("portable.exe");
        assert!(verify_exe_needs_no_runtime(&exe).is_err(), "no file");

        fs::write(&exe, b"MZ\0\0KERNEL32.dll\0VCRUNTIME\0").expect("write");
        verify_exe_needs_no_runtime(&exe).expect("needs no runtime DLL");
    }

    #[test]
    fn desktop_version_is_read_from_manifest() {
        let tmp = TempDir::new().expect("temp dir");
        let manifest = tmp.path().join("crates").join("desktop").join("Cargo.toml");
        fs::create_dir_all(manifest.parent().expect("parent")).expect("mkdir");

        let with_version = [
            "[package]",
            r#"name = "git-canvas-desktop""#,
            r#"version = "2.3.4" # release"#,
            "",
            "[dependencies]",
            r#"open = { version = "5" }"#,
        ];
        fs::write(&manifest, with_version.join("\r\n")).expect("write manifest");
        assert_eq!(desktop_version(tmp.path()).unwrap(), "2.3.4");

        let without_version = [
            "[package]",
            r#"name = "x""#,
            "",
            "[dependencies.open]",
            r#"version = "5""#,
        ];
        fs::write(&manifest, without_version.join("\n"))
            .expect("write manifest without package version");
        assert!(desktop_version(tmp.path()).is_err());
    }
}
