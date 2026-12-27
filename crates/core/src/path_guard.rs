use crate::browse::patch::ends_the_shaper;
use crate::{t, tf};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{LazyLock, OnceLock};

use regex::Regex;

const BLOCKED_SYSTEM_DIRS: [&str; 7] = [
    "Windows",
    "Program Files",
    "Program Files (x86)",
    "ProgramData",
    "Recovery",
    "$Recycle.Bin",
    "System Volume Information",
];

const BLOCKED_HOME_SUBDIRS: [&str; 14] = [
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".gemini",
    ".config",
    ".docker",
    ".cargo",
    ".rustup",
    ".npm",
    ".git-credentials",
    ".gitconfig",
    "AppData",
];

const BLOCKED_WORKSPACE_SUBDIRS: [&str; 16] = [
    "src",
    "src-tauri",
    "server",
    "node_modules",
    "dist",
    "tests",
    ".agents",
    "docs",
    ".git",
    "scripts",
    "public",
    "build",
    "release",
    "crates",
    ".cargo",
    "packaging",
];

static RESERVED_WINDOWS_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])$")
        .expect("valid reserved Windows device regex")
});

static URL_CREDENTIALS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(https?://)([^/\s:@]+:[^/\s@]+@)")
        .expect("valid URL credentials regex")
});

static SECRET_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:gh[pousr]_[A-Za-z0-9_]{8,}|github_pat_[A-Za-z0-9_]{8,}|Bearer\s+[^\s"']+)"#)
        .expect("valid secret token regex")
});

static GIT_BIN_CACHE: OnceLock<PathBuf> = OnceLock::new();
static GH_BIN_CACHE: OnceLock<PathBuf> = OnceLock::new();

fn has_unc_or_device_prefix(raw: &str) -> bool {
    matches!(raw.as_bytes(), [b'\\' | b'/', b'\\' | b'/', ..])
}

fn has_non_disk_prefix(p: &Path) -> bool {
    p.components().any(|comp| {
        matches!(
            comp,
            Component::Prefix(prefix) if !matches!(prefix.kind(), Prefix::Disk(_))
        )
    })
}

/// Normalizes a Windows verbatim path (`\\?\C:\...` -> `C:\...`) while rejecting
/// UNC namespaces (`\\?\UNC\...`, `\\server\share`, `//server/share`, mixed-slash `/\...`, `\/...`)
/// and Win32 device paths (`\\.\...`, `/\.\...`, `\/.\...`).
pub fn normalize_windows_verbatim(p: &Path) -> Result<PathBuf, String> {
    let raw = p
        .to_str()
        .ok_or_else(|| t!("Đường dẫn repository không hợp lệ.", "The repository path is not valid.").to_string())?;

    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            let stripped = PathBuf::from(rest);
            if !has_unc_or_device_prefix(rest) && !has_non_disk_prefix(&stripped) {
                return Ok(stripped);
            }
        }
        return Err(t!(
            "Đường dẫn UNC hoặc thiết bị mạng bị chặn vì không an toàn.",
            "UNC and network device paths are blocked because they are not safe."
        ).to_string());
    }

    if has_unc_or_device_prefix(raw) || has_non_disk_prefix(p) {
        return Err(t!(
            "Đường dẫn UNC hoặc thiết bị mạng bị chặn vì không an toàn.",
            "UNC and network device paths are blocked because they are not safe."
        ).to_string());
    }

    Ok(p.to_path_buf())
}

/// Canonicalizes an existing filesystem path and strips safe Windows `\\?\` drive prefixes.
pub fn canonicalize_clean(p: &Path) -> Result<PathBuf, String> {
    let canonical = std::fs::canonicalize(p)
        .map_err(|e| tf!("Không thể phân giải đường dẫn: {e}", "Could not resolve the path: {e}"))?;
    normalize_windows_verbatim(&canonical)
}

fn lexical_absolutize(p: &Path) -> Result<PathBuf, String> {
    let cleaned = normalize_windows_verbatim(p)?;
    let abs = std::path::absolute(&cleaned)
        .map_err(|e| tf!("Không thể phân giải đường dẫn: {e}", "Could not resolve the path: {e}"))?;
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::Prefix(prefix) => {
                if !matches!(prefix.kind(), Prefix::Disk(_)) {
                    return Err(
                        t!(
                            "Đường dẫn UNC hoặc thiết bị mạng bị chặn vì không an toàn.",
                            "UNC and network device paths are blocked because they are not safe."
                        ).to_string(),
                    );
                }
                out.push(prefix.as_os_str());
            }
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    Ok(out)
}

fn resolve_with_real_ancestor(target: &Path) -> Result<PathBuf, String> {
    let abs = lexical_absolutize(target)?;
    let mut missing_segments = Vec::new();
    let mut current = abs.clone();

    loop {
        match std::fs::canonicalize(&current) {
            Ok(canon) => {
                let mut clean = normalize_windows_verbatim(&canon)?;
                for seg in missing_segments.iter().rev() {
                    clean.push(seg);
                }
                return Ok(clean);
            }
            Err(_) => {
                // Reject broken symlinks or junctions rather than falling back to their parent directory.
                if std::fs::read_link(&current).is_ok() {
                    return Err(t!(
                        "Đường dẫn đích sau khi phân giải không an toàn.",
                        "The resolved target path is not safe."
                    ).to_string());
                }
                if let Some(name) = current.file_name().map(|n| n.to_os_string()) {
                    missing_segments.push(name);
                    if !current.pop() {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
    }

    normalize_windows_verbatim(&abs)
}

fn has_alternate_data_stream_colon(target_path: &str) -> bool {
    let bytes = target_path.as_bytes();
    let without_drive = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        &target_path[2..]
    } else {
        target_path
    };
    without_drive.contains(':')
}

fn has_reserved_device_segment(target_path: &str) -> bool {
    for segment in target_path.split(['\\', '/']).filter(|s| !s.is_empty()) {
        if segment.ends_with('.') || segment.ends_with(' ') {
            return true;
        }
        let base_name = segment.trim().split('.').next().unwrap_or("");
        if RESERVED_WINDOWS_NAME_RE.is_match(base_name) {
            return true;
        }
    }
    false
}

pub(crate) fn normalize_for_compare(p: &Path) -> String {
    let raw = p.to_string_lossy();
    let normalized_seps = if cfg!(windows) {
        raw.replace('/', "\\")
    } else {
        raw.into_owned()
    };
    let trimmed = normalized_seps.trim_end_matches(['\\', '/']);
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

fn is_same_or_descendant(candidate: &Path, target: &Path) -> bool {
    let c = normalize_for_compare(candidate);
    let t = normalize_for_compare(target);
    if t.is_empty() {
        return false;
    }
    if c == t {
        return true;
    }
    c.len() > t.len()
        && c.starts_with(&t)
        && matches!(c.as_bytes().get(t.len()), Some(b'\\' | b'/'))
}

fn extract_root_dir(p: &Path) -> Option<PathBuf> {
    let mut root = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Prefix(prefix) => root.push(prefix.as_os_str()),
            Component::RootDir => root.push(comp.as_os_str()),
            _ => break,
        }
    }
    if root.as_os_str().is_empty() {
        None
    } else {
        Some(root)
    }
}

fn resolve_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("HOME").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

fn is_source_checkout(root: &Path) -> bool {
    root.join("crates").join("desktop").join("Cargo.toml").is_file()
        || root.join("src-tauri").join("tauri.conf.json").is_file()
}

/// Validates that a user-supplied repository path is safe for local git operations.
/// Rejects relative paths, control chars, UNC/device prefixes, NTFS ADS colons,
/// Windows reserved device names, drive roots, OS system directories, user home root/dotfiles,
/// and protected tool directories.
pub fn validate_safe_repo_path(
    raw: &str,
    workspace_root: &Path,
    extra_roots: &[PathBuf],
) -> Result<PathBuf, String> {
    // The path is shown, and some characters end the text shaper.
    if raw.chars().any(ends_the_shaper) {
        return Err(t!(
            "Đường dẫn repository chứa ký tự điều khiển không hợp lệ.",
            "The repository path contains invalid control characters."
        ).to_string());
    }

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(t!(
            "Đường dẫn repository không được để trống (không hợp lệ).",
            "The repository path cannot be empty."
        ).to_string());
    }

    if has_unc_or_device_prefix(trimmed) || has_non_disk_prefix(Path::new(trimmed)) {
        return Err(t!(
            "Đường dẫn UNC hoặc thiết bị mạng bị chặn vì không an toàn.",
            "UNC and network device paths are blocked because they are not safe."
        ).to_string());
    }

    // A relative path would resolve against whatever the process working directory happens to be.
    if !Path::new(trimmed).is_absolute() {
        return Err(
            t!(
                "Đường dẫn repository không hợp lệ: cần nhập đường dẫn tuyệt đối.",
                "The repository path is not valid: enter an absolute path."
            ).to_string(),
        );
    }

    if has_alternate_data_stream_colon(trimmed) {
        return Err(t!(
            "Đường dẫn chứa NTFS Alternate Data Stream (:) bị chặn vì không an toàn.",
            "A path with an NTFS Alternate Data Stream (:) is blocked because it is not safe."
        ).to_string());
    }

    if has_reserved_device_segment(trimmed) {
        return Err(
            t!(
                "Tên thiết bị dành riêng hoặc dấu chấm cuối của Windows bị chặn vì không hợp lệ.",
                "Reserved Windows device names and trailing dots are blocked because they are not valid."
            )
                .to_string(),
        );
    }

    let resolved = resolve_with_real_ancestor(Path::new(trimmed))?;
    let resolved_str = resolved.to_string_lossy();

    if has_unc_or_device_prefix(&resolved_str)
        || has_non_disk_prefix(&resolved)
        || has_alternate_data_stream_colon(&resolved_str)
        || has_reserved_device_segment(&resolved_str)
        // A link can lead to a name that the typed path does not hold.
        || resolved_str.chars().any(ends_the_shaper)
    {
        return Err(t!(
            "Đường dẫn đích sau khi phân giải không an toàn.",
            "The resolved target path is not safe."
        ).to_string());
    }

    if let Some(parsed_root) = extract_root_dir(&resolved) {
        if normalize_for_compare(&resolved) == normalize_for_compare(&parsed_root) {
            return Err(
                t!(
                    "Không được chọn thư mục gốc ổ đĩa làm repository vì không an toàn.",
                    "The root of a drive cannot be used as a repository because it is not safe."
                ).to_string(),
            );
        }

        for system_dir in BLOCKED_SYSTEM_DIRS {
            if is_same_or_descendant(&resolved, &parsed_root.join(system_dir)) {
                return Err(tf!(
                        "Thư mục hệ thống ({system_dir}) bị chặn vì không an toàn.",
                        "The system folder ({system_dir}) is blocked because it is not safe."
                    ));
            }
        }

        if normalize_for_compare(&resolved) == normalize_for_compare(&parsed_root.join("Users")) {
            return Err(t!(
                "Thư mục Users gốc bị chặn vì không an toàn.",
                "The Users folder is blocked because it is not safe."
            ).to_string());
        }
    }

    if let Some(home) = resolve_home_dir() {
        let real_home = resolve_with_real_ancestor(&home)?;
        if normalize_for_compare(&resolved) == normalize_for_compare(&real_home) {
            return Err(
                t!(
                    "Không được chọn trực tiếp thư mục người dùng gốc vì không an toàn.",
                    "Your home folder itself cannot be used because it is not safe."
                ).to_string(),
            );
        }

        for sensitive_dir in BLOCKED_HOME_SUBDIRS {
            if is_same_or_descendant(&resolved, &real_home.join(sensitive_dir)) {
                return Err(tf!(
                        "Thư mục nhạy cảm ({sensitive_dir}) bị chặn vì không an toàn.",
                        "The sensitive folder ({sensitive_dir}) is blocked because it is not safe."
                    ));
            }
        }
    }

    let real_workspace = resolve_with_real_ancestor(workspace_root)?;
    if normalize_for_compare(&resolved) == normalize_for_compare(&real_workspace) {
        return Err(
            t!(
                "Không được chọn trực tiếp thư mục gốc của công cụ vì không an toàn.",
                "The app's own root folder cannot be used because it is not safe."
            ).to_string(),
        );
    }

    // These folders belong to the tool only when it runs from its source checkout; next to a
    // release exe, names like `docs` or `src` are the user's own folders.
    if is_source_checkout(&real_workspace) {
        for tool_subdir in BLOCKED_WORKSPACE_SUBDIRS {
            if is_same_or_descendant(&resolved, &real_workspace.join(tool_subdir)) {
                return Err(tf!(
                        "Thư mục nội bộ của công cụ ({tool_subdir}) bị chặn vì không an toàn.",
                        "The app's internal folder ({tool_subdir}) is blocked because it is not safe."
                    ));
            }
        }
    }

    for extra_root in extra_roots {
        if extra_root.as_os_str().is_empty() {
            continue;
        }
        let real_extra = resolve_with_real_ancestor(extra_root)?;
        if is_same_or_descendant(&resolved, &real_extra) {
            return Err(t!(
                "Thư mục ứng dụng được bảo vệ bị chặn vì không an toàn.",
                "The protected app folder is blocked because it is not safe."
            ).to_string());
        }
    }

    Ok(resolved)
}

/// Replaces GitHub tokens, Bearer credentials, and URL basic-auth credentials with `<REDACTED>`.
pub fn redact_secrets(text: &str) -> String {
    let step1 = URL_CREDENTIALS_RE.replace_all(text, "${1}<REDACTED>@");
    SECRET_TOKEN_RE
        .replace_all(&step1, "<REDACTED>")
        .into_owned()
}

/// Validates a 40-to-64-character hexadecimal Git commit SHA (`^[0-9a-fA-F]{40,64}$`).
pub fn is_valid_git_sha(sha: &str) -> bool {
    (40..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Validates a safe Git branch name without ref traversal, flag injection, or `.lock` suffixes.
pub fn is_valid_branch_name(branch: &str) -> bool {
    if branch.is_empty() || branch.len() > 120 {
        return false;
    }
    if branch.starts_with('-')
        || branch.starts_with('/')
        || branch.ends_with('/')
        || branch.ends_with('.')
        || branch.ends_with(".lock")
        || branch.contains("..")
        || branch.contains("//")
        || branch.contains("@{")
    {
        return false;
    }
    branch
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
}

/// On Windows only real executables qualify: extensionless shell shims cannot be spawned, and
/// `.cmd` / `.bat` files would run through `cmd.exe`.
fn is_spawnable_file_name(path: &Path) -> bool {
    !cfg!(windows)
        || path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
}

fn cli_candidate_filename(name: &str) -> String {
    if !cfg!(windows) || name.to_ascii_lowercase().ends_with(".exe") {
        name.to_string()
    } else {
        format!("{name}.exe")
    }
}

fn windows_fallback_cli_dirs() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return Vec::new();
    }

    let program_files = std::env::var_os("ProgramFiles")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let program_files_x86 = std::env::var_os("ProgramFiles(x86)")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));

    let mut dirs = vec![
        program_files.join("Git").join("cmd"),
        program_files.join("GitHub CLI"),
        program_files_x86.join("Git").join("cmd"),
        program_files_x86.join("GitHub CLI"),
    ];

    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        let local = PathBuf::from(local_app_data);
        dirs.push(local.join("Programs").join("Git").join("cmd"));
        dirs.push(local.join("Programs").join("GitHub CLI"));
    }

    dirs
}

fn probe_cli_binary(name: &str) -> Option<PathBuf> {
    let mut search_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path_env| std::env::split_paths(&path_env).collect())
        .unwrap_or_default();
    search_dirs.extend(windows_fallback_cli_dirs());
    probe_cli_binary_in(name, search_dirs)
}

fn probe_cli_binary_in(name: &str, dirs: Vec<PathBuf>) -> Option<PathBuf> {
    let file_name = cli_candidate_filename(name);
    let mut seen_dirs = HashSet::new();

    dirs.into_iter()
        // Relative (and empty) entries would let the working directory plant a binary.
        .filter(|dir| dir.is_absolute())
        .filter(|dir| seen_dirs.insert(normalize_for_compare(dir)))
        .map(|dir| dir.join(&file_name))
        .find(|candidate| candidate.is_file())
}

/// Resolves a CLI executable (`git` or `gh`) from an optional override path, or by probing
/// `PATH` and standard Windows installation directories (cached via `OnceLock` when `env_override` is `None`).
pub fn resolve_cli_binary(name: &str, env_override: Option<&Path>) -> Option<PathBuf> {
    if let Some(override_path) = env_override {
        let candidate = if override_path.is_dir() {
            override_path.join(cli_candidate_filename(name))
        } else {
            override_path.to_path_buf()
        };
        return (candidate.is_file() && is_spawnable_file_name(&candidate)).then_some(candidate);
    }

    let base_key = name.trim().to_ascii_lowercase();
    let cache = match base_key.strip_suffix(".exe").unwrap_or(&base_key) {
        "git" => Some(&GIT_BIN_CACHE),
        "gh" => Some(&GH_BIN_CACHE),
        _ => None,
    };

    if let Some(lock) = cache {
        if let Some(cached) = lock.get() {
            return Some(cached.clone());
        }
        let found = probe_cli_binary(name)?;
        let _ = lock.set(found.clone());
        return Some(found);
    }

    probe_cli_binary(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RedactCase {
        input: String,
        expected: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct UnsafePathCase {
        path: String,
        expected_error: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct UnsafeSubdirCase {
        subdir: String,
        expected_error: String,
    }

    #[derive(Deserialize)]
    struct ValidityCase {
        value: String,
        valid: bool,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ContractVectors {
        safe_repo_paths: Vec<String>,
        unsafe_repo_paths: Vec<UnsafePathCase>,
        safe_workspace_subdirs: Vec<String>,
        unsafe_workspace_subdirs: Vec<UnsafeSubdirCase>,
        branch_name_cases: Vec<ValidityCase>,
        git_sha_cases: Vec<ValidityCase>,
        redact_secrets: Vec<RedactCase>,
    }

    const VECTORS_JSON: &str = include_str!("../../../tests/fixtures/contract-vectors.json");

    struct JunctionCleanup(PathBuf);
    impl Drop for JunctionCleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn test_contract_vectors_path_guard_and_redact() {
        let vectors: ContractVectors =
            serde_json::from_str(VECTORS_JSON).expect("valid contract-vectors.json");

        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace parent")
            .to_path_buf();

        for raw_path in &vectors.safe_repo_paths {
            let res = validate_safe_repo_path(raw_path, &workspace_root, &[]);
            assert!(res.is_ok(), "safeRepoPath {raw_path:?} rejected: {res:?}");
        }
        for subdir in &vectors.safe_workspace_subdirs {
            let candidate = workspace_root.join(subdir);
            let res = validate_safe_repo_path(&candidate.to_string_lossy(), &workspace_root, &[]);
            assert!(res.is_ok(), "safeWorkspaceSubdir {subdir:?} rejected: {res:?}");
        }

        let assert_rejected = |raw: &str, expected_error: &str| {
            let err = validate_safe_repo_path(raw, &workspace_root, &[])
                .expect_err(&format!("Expected path {raw:?} to be rejected"));
            assert!(
                !expected_error.is_empty() && err.contains(expected_error),
                "path {raw:?}: unexpected error {err:?}"
            );
        };
        for tc in &vectors.unsafe_repo_paths {
            assert_rejected(&tc.path, &tc.expected_error);
        }
        for tc in &vectors.unsafe_workspace_subdirs {
            let candidate = workspace_root.join(&tc.subdir);
            assert_rejected(&candidate.to_string_lossy(), &tc.expected_error);
        }

        for tc in &vectors.branch_name_cases {
            assert_eq!(is_valid_branch_name(&tc.value), tc.valid, "branch {:?}", tc.value);
        }
        for tc in &vectors.git_sha_cases {
            assert_eq!(is_valid_git_sha(&tc.value), tc.valid, "sha {:?}", tc.value);
        }

        // Workspace root itself and extra_roots must be rejected, while contribution-repo is allowed
        assert!(validate_safe_repo_path(
            &workspace_root.to_string_lossy(),
            &workspace_root,
            &[]
        )
        .is_err());

        let extra_protected = PathBuf::from(r"C:\ProtectedAppResources");
        assert!(validate_safe_repo_path(
            r"C:\ProtectedAppResources\nested\repo",
            &workspace_root,
            &[extra_protected]
        )
        .is_err());

        let allowed_contrib = workspace_root.join("contribution-repo");
        assert!(validate_safe_repo_path(
            &allowed_contrib.to_string_lossy(),
            &workspace_root,
            &[]
        )
        .is_ok());

        for tc in &vectors.redact_secrets {
            assert_eq!(redact_secrets(&tc.input), tc.expected);
        }
    }

    #[test]
    fn test_canonical_verbatim_strip_and_unc_rejection() {
        assert_eq!(
            normalize_windows_verbatim(Path::new(r"\\?\C:\Temp\repo")).unwrap(),
            PathBuf::from(r"C:\Temp\repo")
        );
        assert_eq!(
            normalize_windows_verbatim(Path::new(r"C:\Temp\repo")).unwrap(),
            PathBuf::from(r"C:\Temp\repo")
        );
        assert!(normalize_windows_verbatim(Path::new(r"\\?\UNC\server\share")).is_err());
        assert!(normalize_windows_verbatim(Path::new(r"\\.\PhysicalDrive0")).is_err());

        let tmp = tempfile::tempdir().expect("create tempdir");
        let junction_path = tmp.path().join("sys32-junction");
        let _cleanup = JunctionCleanup(junction_path.clone());

        let mklink = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction_path)
            .arg(r"C:\Windows\System32")
            .output()
            .expect("spawn cmd mklink /J");
        assert!(
            mklink.status.success(),
            "mklink /J failed: {}",
            String::from_utf8_lossy(&mklink.stderr)
        );

        let canonical = canonicalize_clean(&junction_path).expect("canonicalize junction");
        assert_eq!(
            canonical.to_string_lossy().to_lowercase(),
            r"c:\windows\system32"
        );

        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace parent");
        let err = validate_safe_repo_path(
            &junction_path.to_string_lossy(),
            workspace_root,
            &[],
        )
        .expect_err("junction targeting System32 must be rejected");
        assert!(
            err.contains("Windows"),
            "Expected Windows system directory rejection message, got: {err}"
        );
    }

    #[test]
    fn test_sha_branch_and_cli_resolver() {
        assert!(is_valid_git_sha(&"a".repeat(40)));
        assert!(is_valid_git_sha(&"0123456789ABCDEF".repeat(4)));
        assert!(!is_valid_git_sha("short"));
        assert!(!is_valid_git_sha("--hard"));

        assert!(is_valid_branch_name("main"));
        assert!(is_valid_branch_name("feature/gh-1_test"));
        assert!(!is_valid_branch_name("--evil"));
        assert!(!is_valid_branch_name("main..bad"));
        assert!(!is_valid_branch_name("refs.lock"));
        assert!(!is_valid_branch_name("a/b//c"));
        assert!(!is_valid_branch_name("main@{1}"));

        let tmp = tempfile::tempdir().expect("tempdir");
        let fake_exe = tmp.path().join("fake-git.exe");
        std::fs::write(&fake_exe, b"stub").expect("write stub");
        assert_eq!(
            resolve_cli_binary("git", Some(&fake_exe)),
            Some(fake_exe.clone())
        );

        let git_in_dir = tmp.path().join("git.exe");
        std::fs::write(&git_in_dir, b"stub").expect("write git stub");
        assert_eq!(
            resolve_cli_binary("git", Some(tmp.path())),
            Some(git_in_dir)
        );

        let missing = tmp.path().join("does-not-exist");
        assert_eq!(resolve_cli_binary("git", Some(&missing)), None);
        assert!(resolve_cli_binary("git", None).is_some());
    }

    #[test]
    fn test_blocks_home_dotfiles_drive_roots_and_control_chars() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace parent");

        for bad in [
            "D:\\",
            "D:\\ProgramData",
            "C:\\temp\\bad\0repo",
            "\\\\?\\C:\\temp\\repo",
            "C:\\temp\\trailing-space \\sub",
            "C:\\temp\\trailing-dot.\\sub",
        ] {
            assert!(
                validate_safe_repo_path(bad, workspace_root, &[]).is_err(),
                "Expected {bad:?} to be blocked"
            );
        }

        // Outer whitespace around an otherwise safe path is trimmed cleanly
        assert!(validate_safe_repo_path(
            "  C:\\ContribFillerTests\\trimmed-ok  ",
            workspace_root,
            &[]
        )
        .is_ok());

        if let Some(home) = resolve_home_dir() {
            assert!(validate_safe_repo_path(&home.to_string_lossy(), workspace_root, &[]).is_err());
            for subdir in [".ssh", ".gnupg", ".aws", ".cargo", ".gitconfig", "AppData"] {
                let candidate = home.join(subdir);
                assert!(
                    validate_safe_repo_path(&candidate.to_string_lossy(), workspace_root, &[])
                        .is_err(),
                    "Expected home subdir {subdir} to be blocked"
                );
            }
        }
    }

    #[test]
    fn test_blocks_mixed_slash_unc_and_device_namespace_paths() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace parent");

        let mixed_and_device = [
            r"/\server\share\sub",
            r"\/server/share/sub",
            r"/\?\UNC\server\share",
            r"/\.\PhysicalDrive0",
            r"\/.\PhysicalDrive0",
            r"//?/C:/Temp/repo",
            r"\\?\Volume{12345678-1234-1234-1234-123456789012}\repo",
        ];

        for bad in mixed_and_device {
            assert!(
                normalize_windows_verbatim(Path::new(bad)).is_err(),
                "Expected normalize_windows_verbatim to reject {bad:?}"
            );
            assert!(
                validate_safe_repo_path(bad, workspace_root, &[]).is_err(),
                "Expected validate_safe_repo_path to reject {bad:?}"
            );
        }
    }

    #[test]
    fn relative_repo_path_rejected() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace parent");

        for relative in [
            "contribution-repo",
            r".\contribution-repo",
            r"..\outside\repo",
            "nested/repo",
            r"\rooted\without\drive",
            "C:drive-relative",
        ] {
            let err = validate_safe_repo_path(relative, workspace_root, &[])
                .expect_err(&format!("{relative:?} must be rejected"));
            assert!(
                err.contains("tuyệt đối"),
                "{relative:?} rejected for the wrong reason: {err}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn resolve_cli_binary_ignores_extensionless_and_relative_entries() {
        // cargo runs tests from the crate directory, so a path below workspace target/ is reachable relatively.
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace parent");
        let base = workspace_root
            .join("target")
            .join("tmp-path-guard-tests");
        std::fs::create_dir_all(&base).expect("create test base");
        let tmp = tempfile::tempdir_in(&base).expect("tempdir");
        let tool = "audit-fake-tool";

        let planted = tmp.path().join("planted");
        let shim = tmp.path().join("shim");
        let real = tmp.path().join("real");
        for dir in [&planted, &shim, &real] {
            std::fs::create_dir_all(dir).expect("create dir");
        }
        std::fs::write(planted.join(format!("{tool}.exe")), b"stub").expect("planted exe");
        std::fs::write(shim.join(tool), b"#!/bin/sh").expect("extensionless shim");
        std::fs::write(shim.join(format!("{tool}.cmd")), b"@echo off").expect("cmd shim");
        let real_exe = real.join(format!("{tool}.exe"));
        std::fs::write(&real_exe, b"stub").expect("real exe");

        let relative_planted = Path::new("..")
            .join("..")
            .join("target")
            .join("tmp-path-guard-tests")
            .join(tmp.path().file_name().expect("tmp name"))
            .join("planted");
        assert!(
            relative_planted.join(format!("{tool}.exe")).is_file(),
            "relative entry must be resolvable for this test to mean anything"
        );

        assert_eq!(
            probe_cli_binary_in(tool, vec![relative_planted.clone(), shim.clone(), real]),
            Some(real_exe)
        );
        assert_eq!(
            probe_cli_binary_in(tool, vec![relative_planted, shim.clone()]),
            None
        );

        // Explicit overrides follow the same executable rule.
        assert_eq!(resolve_cli_binary(tool, Some(&shim.join(tool))), None);
        assert_eq!(
            resolve_cli_binary(tool, Some(&shim.join(format!("{tool}.cmd")))),
            None
        );
        assert_eq!(resolve_cli_binary(tool, Some(&shim)), None);
        assert_eq!(resolve_cli_binary(&format!("{tool}.cmd"), Some(&shim)), None);
    }

    #[test]
    fn pure_rust_source_checkout_blocks_workspace_subdirs_without_src_tauri() {
        let real_workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace parent");
        let base = real_workspace_root
            .join("target")
            .join("tmp-path-guard-tests");
        std::fs::create_dir_all(&base).expect("create test base");
        let tmp = tempfile::tempdir_in(&base).expect("tempdir");
        let checkout = tmp.path().join("pure-rust-checkout");
        let desktop_dir = checkout.join("crates").join("desktop");
        std::fs::create_dir_all(&desktop_dir).expect("create crates/desktop");
        std::fs::write(desktop_dir.join("Cargo.toml"), "[package]\nname = \"test\"\n")
            .expect("write Cargo.toml");

        assert!(
            is_source_checkout(&checkout),
            "Pure Rust workspace with crates/desktop/Cargo.toml must be detected as source checkout"
        );

        for blocked in [
            checkout.join("crates"),
            checkout.join("crates").join("core"),
            checkout.join(".cargo"),
            checkout.join("packaging"),
            checkout.join("docs"),
        ] {
            let err = validate_safe_repo_path(&blocked.to_string_lossy(), &checkout, &[])
                .expect_err(&format!("{blocked:?} must be blocked in Pure Rust checkout"));
            assert!(
                err.contains("Thư mục nội bộ của công cụ"),
                "Unexpected error for {blocked:?}: {err}"
            );
        }

        let allowed = checkout.join("contribution-repo");
        assert!(
            validate_safe_repo_path(&allowed.to_string_lossy(), &checkout, &[]).is_ok(),
            "contribution-repo inside Pure Rust checkout must remain allowed"
        );

        let non_checkout = tmp.path().join("portable-release-dir");
        std::fs::create_dir_all(&non_checkout).expect("create portable dir");
        assert!(!is_source_checkout(&non_checkout));
        assert!(
            validate_safe_repo_path(
                &non_checkout.join("crates").to_string_lossy(),
                &non_checkout,
                &[],
            )
            .is_ok(),
            "user folders next to release exe must not be treated as internal tool subdirs"
        );
    }

    /// The path a link leads to is what gets saved and shown.
    #[cfg(windows)]
    #[test]
    fn a_link_to_a_folder_that_cannot_be_drawn_is_refused() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp-path-tests");
        std::fs::create_dir_all(&base).expect("base");
        let tmp = tempfile::tempdir_in(base.canonicalize().expect("base")).expect("dir");
        let dir = PathBuf::from(tmp.path().to_string_lossy().trim_start_matches(r"\\?\"));
        let target = dir.join("a\u{2029}\u{5d0}");
        std::fs::create_dir(&target).expect("target");
        let link = dir.join("plain");
        // cmd.exe cannot take the separator in a command line; PowerShell reads it from a variable.
        let made = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg("New-Item -ItemType Junction -Path $env:LINK -Target $env:TARGET")
            .env("LINK", &link)
            .env("TARGET", &target)
            .stdin(std::process::Stdio::null())
            .output()
            .expect("run PowerShell");
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let _cleanup = JunctionCleanup(link.clone());

        let workspace = dir.join("app-root");
        let checked = validate_safe_repo_path(&link.to_string_lossy(), &workspace, &[]);
        assert!(checked.is_err(), "{checked:?}");
    }
}
