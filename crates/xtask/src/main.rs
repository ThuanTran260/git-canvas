#![forbid(unsafe_code)]

use std::env;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use sha2::{Digest, Sha256};

const PRODUCT_NAME: &str = "GitHub Contribution Filler";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const PORTABLE_EXE_NAME: &str = "GitHub Contribution Filler Portable 1.0.0.exe";
const SETUP_EXE_NAME: &str = "GitHub Contribution Filler Setup 1.0.0.exe";
const MAX_PORTABLE_EXE_BYTES: u64 = 35 * 1024 * 1024;
const MAX_SETUP_EXE_BYTES: u64 = 25 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
struct ReleaseArtifacts {
    portable_path: PathBuf,
    portable_bytes: u64,
    setup_path: PathBuf,
    setup_bytes: u64,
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
        for dir in env::split_paths(raw_path) {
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
fn verify_release_dir(dir: &Path) -> Result<ReleaseArtifacts, String> {
    if !dir.is_dir() {
        return Err(format!(
            "Thư mục phát hành không tồn tại hoặc không phải thư mục: {}",
            dir.display()
        ));
    }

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

        if name_str == PORTABLE_EXE_NAME {
            portable = Some((path, size));
        } else if name_str == SETUP_EXE_NAME {
            setup = Some((path, size));
        } else {
            return Err(format!(
                "Phát hiện tệp không hợp lệ trong thư mục phát hành: {}",
                path.display()
            ));
        }
    }

    let (portable_path, portable_bytes) = portable.ok_or_else(|| {
        format!("Thiếu tệp Portable dự kiến trong {}: {PORTABLE_EXE_NAME}", dir.display())
    })?;
    let (setup_path, setup_bytes) = setup.ok_or_else(|| {
        format!("Thiếu tệp Setup dự kiến trong {}: {SETUP_EXE_NAME}", dir.display())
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

fn resolve_target_dir(workspace_root: &Path) -> PathBuf {
    env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root.join("target"))
}

fn run_dist_win() -> Result<(), String> {
    let workspace_root = resolve_workspace_root()?;
    let release_dir = workspace_root.join("release");
    let staging_dir = workspace_root.join("release.tmp");
    assert_safe_output_dir(&workspace_root, &release_dir, "release")?;
    assert_safe_output_dir(&workspace_root, &staging_dir, "release.tmp")?;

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
        let build_status = Command::new(cargo)
            .current_dir(&workspace_root)
            .args(["build", "--release", "-p", "git-canvas-desktop"])
            .status()
            .map_err(|err| format!("Không thể chạy cargo build --release: {err}"))?;
        if !build_status.success() {
            return Err(format!(
                "cargo build --release -p git-canvas-desktop thất bại với mã {build_status}"
            ));
        }

        let built_exe = resolve_target_dir(&workspace_root)
            .join("release")
            .join("git-canvas-desktop.exe");
        if !built_exe.is_file() {
            return Err(format!(
                "Không tìm thấy tệp thực thi sau khi build: {}",
                built_exe.display()
            ));
        }

        let portable_dst = stage.join(PORTABLE_EXE_NAME);
        fs::copy(&built_exe, &portable_dst).map_err(|err| {
            format!(
                "Không thể sao chép {} sang {}: {err}",
                built_exe.display(),
                portable_dst.display()
            )
        })?;

        let setup_dst = stage.join(SETUP_EXE_NAME);
        let nsis_status = Command::new(&makensis)
            .current_dir(&workspace_root)
            .arg("/V3")
            .arg(format!("/DPRODUCT_NAME={PRODUCT_NAME}"))
            .arg(format!("/DVERSION={VERSION}"))
            .arg(format!("/DPORTABLE_SRC={}", portable_dst.display()))
            .arg(format!("/DOUT_SETUP={}", setup_dst.display()))
            .arg(format!("/DICON_FILE={}", icon_file.display()))
            .arg(format!("/DREPO_ROOT={}", workspace_root.display()))
            .arg(&nsi_script)
            .status()
            .map_err(|err| format!("Không thể chạy makensis.exe: {err}"))?;
        if !nsis_status.success() {
            return Err(format!("makensis.exe thất bại với mã {nsis_status}"));
        }

        verify_release_dir(stage)?;
        Ok(())
    })?;

    let artifacts = verify_release_dir(&release_dir)?;
    let portable_sha = sha256_file_hex(&artifacts.portable_path)?;
    let setup_sha = sha256_file_hex(&artifacts.setup_path)?;

    println!();
    println!("Release artifacts verified in {}:", release_dir.display());
    println!(
        "  Portable: {} ({} bytes | {:.2} MiB) SHA-256: {}",
        PORTABLE_EXE_NAME,
        artifacts.portable_bytes,
        artifacts.portable_bytes as f64 / (1024.0 * 1024.0),
        portable_sha
    );
    println!(
        "  Setup:    {} ({} bytes | {:.2} MiB) SHA-256: {}",
        SETUP_EXE_NAME,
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
        let missing = tmp.path().join("does-not-exist");
        assert!(verify_release_dir(&missing).is_err());

        let valid_dir = tmp.path().join("valid");
        fs::create_dir_all(&valid_dir).expect("mkdir");
        create_sized_file(&valid_dir.join(PORTABLE_EXE_NAME), 1024);
        create_sized_file(&valid_dir.join(SETUP_EXE_NAME), 512);
        let verified = verify_release_dir(&valid_dir).expect("valid 2-file layout");
        assert_eq!(verified.portable_bytes, 1024);
        assert_eq!(verified.setup_bytes, 512);

        // Rejects leaked config/history files
        create_sized_file(&valid_dir.join(".tool-config.json"), 10);
        assert!(verify_release_dir(&valid_dir).is_err());
        fs::remove_file(valid_dir.join(".tool-config.json")).expect("cleanup");

        create_sized_file(&valid_dir.join(".tool-history.json"), 10);
        assert!(verify_release_dir(&valid_dir).is_err());
        fs::remove_file(valid_dir.join(".tool-history.json")).expect("cleanup");

        // Rejects extra file
        create_sized_file(&valid_dir.join("extra.exe"), 10);
        assert!(verify_release_dir(&valid_dir).is_err());
        fs::remove_file(valid_dir.join("extra.exe")).expect("cleanup");

        // Rejects subdirectory
        fs::create_dir_all(valid_dir.join("subdir")).expect("mkdir sub");
        assert!(verify_release_dir(&valid_dir).is_err());
        fs::remove_dir(valid_dir.join("subdir")).expect("rmdir sub");

        // Rejects 0-byte exe
        create_sized_file(&valid_dir.join(PORTABLE_EXE_NAME), 0);
        assert!(verify_release_dir(&valid_dir).is_err());

        // Rejects oversized portable (>= MAX_PORTABLE_EXE_BYTES)
        create_sized_file(&valid_dir.join(PORTABLE_EXE_NAME), MAX_PORTABLE_EXE_BYTES);
        assert!(verify_release_dir(&valid_dir).is_err());

        // Restore valid portable, test oversized setup (>= MAX_SETUP_EXE_BYTES)
        create_sized_file(&valid_dir.join(PORTABLE_EXE_NAME), 1024);
        create_sized_file(&valid_dir.join(SETUP_EXE_NAME), MAX_SETUP_EXE_BYTES);
        assert!(verify_release_dir(&valid_dir).is_err());

        // Rejects missing setup
        fs::remove_file(valid_dir.join(SETUP_EXE_NAME)).expect("rm setup");
        assert!(verify_release_dir(&valid_dir).is_err());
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
}
