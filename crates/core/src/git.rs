use crate::{t, tf};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::LazyLock;
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use regex::Regex;
use tokio::io::AsyncWriteExt;
use tokio::process::Child;
use tokio::sync::{Mutex, MutexGuard};

use crate::browse::patch::{ends_the_shaper, unsafe_to_draw};
use crate::models::{
    BatchRecord, CommitEntryInput, ParsedPorcelainBranchStatus, PlannedCommit, PushRepoResponse,
    RepoStatus,
};
pub use crate::path_guard::{is_valid_branch_name, is_valid_git_sha};
use crate::path_guard::{canonicalize_clean, redact_secrets, resolve_cli_binary};
use crate::storage::StorageService;

pub const SAFE_BATCH_WARNING_THRESHOLD: usize = 500;
pub const MAX_COMMITS_PER_BATCH: usize = 5000;
pub const MAX_ENTRIES_PER_PLAN: usize = 400;

const GIT_COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
const FAST_IMPORT_TIMEOUT: Duration = Duration::from_secs(30);
const PUSH_TIMEOUT: Duration = Duration::from_secs(120);
const KILL_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A repository picked by the user must not run programs through its own config or hooks:
/// hooks and fsmonitor are disabled with `-c`, and program-running settings in repo-local config
/// are refused by an allowlist. Limit: only repo-local config is checked. A filter driver from the
/// user's global or system config (git-lfs, for one) runs when git reads the content of a file that
/// attributes give to it. `.git/info/attributes` can, and so can `.gitattributes` in the folder
/// with a git older than 2.41 (see [`EMPTY_TREE`]). No command of the app reads content: `status`
/// has no index, and nothing adds or checks out files.
const HOOKS_PATH_OVERRIDE: &str = if cfg!(windows) {
    "core.hooksPath=NUL"
} else {
    "core.hooksPath=/dev/null"
};

/// The tree with no entries, which git knows without having it.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// The only repo-local config names accepted besides `branch.<name>.{remote,merge}`, spelled as
/// `git config --name-only --list` prints them.
const ALLOWED_LOCAL_CONFIG_KEYS: [&str; 14] = [
    "core.repositoryformatversion",
    "core.filemode",
    "core.bare",
    "core.logallrefupdates",
    "core.symlinks",
    "core.ignorecase",
    "core.precomposeunicode",
    "core.autocrlf",
    "core.eol",
    "core.safecrlf",
    "user.name",
    "user.email",
    "remote.origin.url",
    "remote.origin.fetch",
];
const GITFILE_REFUSAL_KEY: &str = "gitdir";
/// Allowed once. A push goes to every address `origin` has, and only one of them is shown.
const ORIGIN_URL_KEY: &str = "remote.origin.url";
/// Files that make git read objects from another directory, possibly a UNC path that Windows
/// opens, and authenticates against, on every read. A dedicated repository never needs them.
/// They are refused under their own names, which are not config keys.
const ALTERNATES_REFUSAL_KEYS: [&str; 2] =
    ["objects/info/alternates", "objects/info/http-alternates"];
/// Refusals of what is in the folder. The space keeps them apart from any config name.
const NESTED_REPO_REFUSAL_KEY: &str = "a subfolder has its own .git or is a link";
const TOO_MANY_FILES_REFUSAL_KEY: &str = "too many files";
const INDEX_NAME_REFUSAL_KEY: &str = "a tracked file name leads out of the folder";
const GIT_DIR_LINK_REFUSAL_KEY: &str =
    "the .git folder holds a link, another .git or an unreadable folder";
/// A dedicated repository is empty, so only a folder that is not one comes near this.
const MAX_WORK_TREE_ENTRIES: usize = 20_000;
fn unreadable_config_refusal_key() -> &'static str {
    t!("(không đọc được .git/config)", "(.git/config is unreadable)")
}

/// `--untracked-files` keeps config from hiding files from the dedicated-repo guard.
/// `--ignore-submodules=dirty` stops git from running `status` inside a submodule, which would
/// obey that submodule's own, unchecked config.
const STATUS_ARGS: [&str; 5] = [
    "status",
    "--porcelain=v2",
    "--branch",
    "--untracked-files=normal",
    "--ignore-submodules=dirty",
];

/// Git reads the config of the repository it works in early and for itself, includes and all,
/// even for `config --no-includes`. So it is pointed at no repository and only given the file.
const LOCAL_CONFIG_ARGS: [&str; 7] = [
    if cfg!(windows) {
        "--git-dir=NUL"
    } else {
        "--git-dir=/dev/null"
    },
    "config",
    "--file",
    ".git/config",
    "--no-includes",
    "--name-only",
    "--list",
];

/// Needs a valid repository and, with `--git-dir`, never looks for one in a parent folder.
const REPOSITORY_PROBE_ARGS: [&str; 3] = ["--git-dir=.git", "rev-parse", "--git-dir"];

/// The formats are pinned because a global default (`reftable`, `sha256`) would write
/// `extensions.*` keys, which the allowlist refuses.
const INIT_ARGS: [&str; 7] = [
    "-c",
    "init.defaultRefFormat=files",
    "-c",
    "init.defaultObjectFormat=sha1",
    "init",
    "-b",
    "main",
];

const PUSH_ENV: [(&str, &str); 2] = [
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_SSH_COMMAND", "ssh -o BatchMode=yes"),
];

/// `--no-recurse-submodules` beats a global `push.recurseSubmodules` or `submodule.recurse`,
/// which would run git inside a submodule under that submodule's own, unchecked config.
fn push_args(refspec: &str) -> [&str; 5] {
    ["push", "--no-recurse-submodules", "-u", "origin", refspec]
}

fn push_timeout_message() -> &'static str {
    t!(
        "Push quá thời gian chờ (120 giây). Kiểm tra mạng hoặc đăng nhập Git Credential Manager rồi thử lại.",
        "The push timed out (120 seconds). Check your network or sign in to Git Credential Manager, then try again."
    )
}
fn push_refused_message() -> &'static str {
    t!(
        "Tool chỉ cho phép push repository trống chuyên dụng (không có file tracked, staged hay untracked). Phát hiện có file trong working tree nên đã từ chối push.",
        "The app only pushes a dedicated, empty repository (no tracked, staged or untracked files). There are files in the working tree, so the push was refused."
    )
}
fn push_needs_newer_git_message() -> &'static str {
    t!(
        "Cần Git 2.41 trở lên để push an toàn. Hãy cập nhật Git rồi thử lại.",
        "Pushing safely needs Git 2.41 or newer. Update Git and try again."
    )
}
fn execute_refused_message() -> &'static str {
    t!(
        "Tool chỉ cho phép tạo commit trên repository chuyên dụng không có file nào được track; đã từ chối tạo commit.",
        "The app only creates commits in a dedicated repository with no tracked files, so it refused to create them."
    )
}
fn push_address_differs_message() -> &'static str {
    t!(
        "Địa chỉ Git sẽ push tới khác với địa chỉ đang hiển thị nên tool từ chối push. Hãy kiểm tra remote origin và cấu hình url.insteadOf của Git.",
        "Git would push to an address that differs from the one shown, so the push was refused. Check the origin remote and Git's url.insteadOf settings."
    )
}
fn history_scan_limit_note() -> &'static str {
    t!(
            "(Giới hạn: chỉ kiểm tra file hiện tại, không quét lịch sử commit.)",
            "(Limitation: only current files are checked, not the commit history.)"
        )
}
fn already_pushed_message() -> &'static str {
    t!(
            "Đợt commit này đã được push lên remote; không thể hoàn tác.",
            "This batch of commits has already been pushed and cannot be undone."
        )
}
fn on_another_remote_branch_message() -> &'static str {
    t!(
        "Đợt commit này đã có trên GitHub dưới một nhánh khác; không thể hoàn tác. Nếu nhánh đó đã bị xóa trên GitHub, hãy chạy `git fetch --prune` trong thư mục rồi thử lại.",
        "These commits are already at GitHub under another branch and cannot be undone. If that branch has been deleted at GitHub, run `git fetch --prune` in the folder and try again."
    )
}
fn init_not_a_repository_message() -> &'static str {
    t!(
        "Không thể khởi tạo Git repository tại thư mục này vì thư mục .git có sẵn không hợp lệ. Hãy sửa hoặc xóa thư mục .git, hoặc chọn thư mục khác.",
        "A Git repository cannot be created here because the existing .git folder is not valid. Repair or delete the .git folder, or choose another folder."
    )
}

/// User-facing refusal for a repository whose local Git config is outside the allowlist.
pub fn unsafe_repo_config_message(key: &str) -> String {
    if key == NESTED_REPO_REFUSAL_KEY {
        return t!(
            "Trong repository có thư mục con chứa .git riêng, hoặc có liên kết (link, junction); tool từ chối chạy Git trên repo này. Hãy gỡ mục đó hoặc chọn thư mục khác.",
            "A subfolder of this repository has its own .git, or something in it is a link or junction. The app will not run Git here. Remove it or choose another folder."
        ).to_string();
    }
    if key == TOO_MANY_FILES_REFUSAL_KEY {
        return tf!(
            "Thư mục có quá nhiều file (hơn {MAX_WORK_TREE_ENTRIES}); repository chuyên dụng phải trống. Hãy chọn thư mục khác.",
            "This folder has too many files (more than {MAX_WORK_TREE_ENTRIES}). A dedicated repository is empty, so choose another folder."
        );
    }
    if key == GIT_DIR_LINK_REFUSAL_KEY {
        return t!(
            "Thư mục .git chứa liên kết (link, junction), một .git khác hoặc thư mục không đọc được; tool từ chối chạy Git trên repo này. Hãy gỡ mục đó hoặc chọn thư mục khác.",
            "The .git folder of this repository holds a link or junction, another .git, or a folder that cannot be read. The app will not run Git here. Remove it or choose another folder."
        ).to_string();
    }
    if key == INDEX_NAME_REFUSAL_KEY {
        return t!(
            "Danh sách file của Git (.git/index) có tên trỏ ra ngoài thư mục; tool từ chối chạy Git trên repo này. Hãy chọn thư mục khác.",
            "Git's list of files (.git/index) holds a name that leads out of the folder. The app will not run Git here. Choose another folder."
        ).to_string();
    }
    let mut message = if key == ORIGIN_URL_KEY {
        t!(
            "Repository khai báo nhiều địa chỉ origin, push sẽ gửi tới tất cả; tool từ chối chạy Git trên repo này.",
            "This repository names several origin addresses, and a push would go to all of them. The app will not run Git here."
        ).to_string()
    } else {
        tf!(
            "Repository có cấu hình Git cục bộ không được hỗ trợ ({key}); tool từ chối chạy Git trên repo này để tránh thực thi lệnh từ cấu hình.",
            "This repository has an unsupported local Git setting ({key}). The app will not run Git here, because the setting could run commands."
        )
    };
    // The repository chooses the key and the user may retype the command into a shell, so it is
    // only suggested for keys without shell syntax. `gitdir` and the alternates files name no
    // setting.
    if key != GITFILE_REFUSAL_KEY
        && !ALTERNATES_REFUSAL_KEYS.contains(&key)
        && SHELL_SAFE_KEY_RE.is_match(key)
    {
        message.push_str(&tf!(
            " Gỡ khóa bằng lệnh git config --local --unset-all {key} trong thư mục repo, hoặc chọn thư mục khác.",
            " Remove it by running git config --local --unset-all {key} in the repository folder, or choose another folder."
        ));
    }
    message
}

static SAFE_GITHUB_HTTPS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https://github\.com/([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)(?:\.git)?$")
        .expect("valid GitHub HTTPS regex")
});

static SAFE_GITHUB_SSH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^git@github\.com:([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)(?:\.git)?$")
        .expect("valid GitHub SSH regex")
});

static SHELL_SAFE_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._/-]+$").expect("valid shell-safe key regex"));

/// Everything up to the last `@` of a URL authority, however the credentials are written.
static KEY_USERINFO_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"://[^/]*@").expect("valid URL userinfo regex"));

static BRANCH_AB_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\+([0-9]+)\s+-([0-9]+)$").expect("valid branch.ab regex")
});

static NEWLINE_RUNS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\r\n]+").expect("valid newline regex"));

static CONTROL_NEWLINE_NUL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\r\n\x00]+").expect("valid control newline/nul regex"));

static NON_FAST_FORWARD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)non-fast-forward|fetch first|\[rejected\]")
        .expect("valid non-fast-forward regex")
});

fn configure_git_command(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.kill_on_drop(true);
}

fn resolve_git_binary() -> Result<PathBuf, String> {
    resolve_cli_binary("git", None).ok_or_else(|| {
        t!(
            "Không tìm thấy Git CLI (git.exe) trên hệ thống. Vui lòng cài đặt Git.",
            "Git (git.exe) was not found on this computer. Please install Git."
        ).to_string()
    })
}

/// Builds a hardened, shell-free git invocation using the absolute executable path.
fn git_command(args: &[&str], cwd: &Path) -> Result<tokio::process::Command, String> {
    let mut cmd = tokio::process::Command::new(resolve_git_binary()?);
    cmd.args(["-c", "core.fsmonitor=false", "-c", HOOKS_PATH_OVERRIDE])
        .args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // `push` looks up attributes in the folder of every path in the history that it sends, and
    // opens `.gitattributes` there. Those names come from the repository and may lead to a network
    // share. With a tree as their source no such file is opened. git older than 2.41, and the
    // first release candidate of 2.41.0, ignores this.
    cmd.env("GIT_ATTR_SOURCE", EMPTY_TREE);
    // `push` sends the real commits, so `status` and `rev-list` must not show what `refs/replace`
    // puts in their place.
    cmd.env("GIT_NO_REPLACE_OBJECTS", "1");
    // An inherited location would make git act on a repository whose config was never checked.
    // `GIT_CONFIG` would also make the `config --local` queries fail, and `GIT_EXEC_PATH` could
    // lead the push to the programs of another git than the one whose version is checked.
    for key in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_CONFIG", "GIT_EXEC_PATH"] {
        cmd.env_remove(key);
    }
    configure_git_command(&mut cmd);
    Ok(cmd)
}

/// Kills a process and its descendants. The parent must still be alive, otherwise the
/// descendants can no longer be found.
async fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    let mut cmd = {
        let system_root =
            std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let taskkill = Path::new(&system_root).join("System32").join("taskkill.exe");
        let mut cmd = tokio::process::Command::new(taskkill);
        cmd.args(["/T", "/F", "/PID"]).arg(pid.to_string());
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut cmd = tokio::process::Command::new("/bin/kill");
        cmd.arg("-KILL").arg(pid.to_string());
        cmd
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let _ = tokio::time::timeout(KILL_WAIT_TIMEOUT, cmd.status()).await;
}

enum GitRunError {
    TimedOut,
    Failed(String),
}

/// Feeds `input` to a spawned git process and waits for it. On timeout the whole process tree
/// is killed and its exit awaited before returning.
async fn wait_for_git(
    child: Child,
    input: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<(Output, std::io::Result<()>), GitRunError> {
    wait_for_git_with_kill(child, input, timeout, kill_process_tree).await
}

async fn wait_for_git_with_kill<K: std::future::Future<Output = ()>>(
    mut child: Child,
    input: Option<Vec<u8>>,
    timeout: Duration,
    kill: impl FnOnce(u32) -> K,
) -> Result<(Output, std::io::Result<()>), GitRunError> {
    let pid = child.id();
    let stdin = child.stdin.take();
    let run = async move {
        let write = async move {
            match (stdin, input) {
                // `pipe` is dropped when this arm ends, which closes git's stdin.
                (Some(mut pipe), Some(bytes)) => pipe.write_all(&bytes).await,
                _ => Ok(()),
            }
        };
        tokio::join!(write, child.wait_with_output())
    };
    tokio::pin!(run);

    match tokio::time::timeout(timeout, &mut run).await {
        Ok((write_res, Ok(output))) => Ok((output, write_res)),
        Ok((_, Err(e))) => Err(GitRunError::Failed(redact_secrets(&tf!("Lỗi khi thực thi lệnh git: {e}", "git failed: {e}")))),
        Err(_) => {
            if let Some(pid) = pid {
                kill(pid).await;
            }
            match tokio::time::timeout(KILL_WAIT_TIMEOUT, &mut run).await {
                // Exit code 0 means git completed its work before the kill took effect.
                Ok((write_res, Ok(output))) if output.status.success() => Ok((output, write_res)),
                _ => Err(GitRunError::TimedOut),
            }
        }
    }
}

async fn spawn_git(
    args: &[&str],
    cwd: &Path,
    timeout: Duration,
    extra_env: &[(&str, &str)],
) -> Result<Output, GitRunError> {
    let mut cmd = git_command(args, cwd).map_err(GitRunError::Failed)?;
    cmd.stdin(Stdio::null());
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    let child = cmd.spawn().map_err(|e| {
        GitRunError::Failed(redact_secrets(&tf!("Không thể khởi chạy lệnh git: {e}", "Could not start git: {e}")))
    })?;
    let (output, _) = wait_for_git(child, None, timeout).await?;
    Ok(output)
}

fn git_failure_message(output: &Output) -> String {
    let stderr_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout_text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let combined = match (stderr_text.is_empty(), stdout_text.is_empty()) {
        (false, false) => format!("{stderr_text}\n{stdout_text}"),
        (false, true) => stderr_text,
        (true, false) => stdout_text,
        (true, true) => tf!(
            "Lệnh git thoát với mã lỗi {:?}.",
            "git exited with code {:?}.", output.status.code()
        ),
    };
    // git repeats names and values of the repository in what it says. Secrets are hidden before
    // the cleaning, which would cut a password in two, and again after it.
    let said = redact_secrets(&combined);
    let lines: Vec<String> = said.lines().map(printable).collect();
    redact_secrets(&lines.join("\n"))
}

fn git_timeout_message(timeout: Duration) -> String {
    tf!(
            "Lệnh git vượt quá thời gian chờ ({} giây).",
            "git timed out after {} seconds.", timeout.as_secs()
        )
}

/// What a successful git command printed, untrimmed.
async fn git_stdout(
    args: &[&str],
    cwd: &Path,
    timeout: Duration,
    extra_env: &[(&str, &str)],
) -> Result<String, String> {
    match spawn_git(args, cwd, timeout, extra_env).await {
        Ok(output) if output.status.success() => {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        }
        Ok(output) => Err(git_failure_message(&output)),
        Err(GitRunError::TimedOut) => Err(git_timeout_message(timeout)),
        Err(GitRunError::Failed(message)) => Err(message),
    }
}

async fn run_git_with_timeout(
    args: &[&str],
    cwd: &Path,
    timeout: Duration,
    extra_env: &[(&str, &str)],
) -> Result<String, String> {
    let stdout = git_stdout(args, cwd, timeout, extra_env).await?;
    Ok(stdout.trim().to_string())
}

async fn run_git(args: &[&str], cwd: &Path) -> Result<String, String> {
    run_git_with_timeout(args, cwd, GIT_COMMAND_TIMEOUT, &[]).await
}

async fn try_run_git(args: &[&str], cwd: &Path) -> Option<String> {
    run_git(args, cwd).await.ok()
}

/// Returns today's local date formatted as `YYYY-MM-DD`.
pub fn get_local_today_string() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

fn sanitize_git_identity(value: &str) -> String {
    let stripped_end = value.trim_end_matches(['<', '>', ' ', '\r', '\n', '\0']);
    let no_angles = stripped_end.replace(['<', '>'], "");
    CONTROL_NEWLINE_NUL_RE
        .replace_all(&no_angles, " ")
        .trim()
        .to_string()
}

/// Validates a strict `YYYY-MM-DD` real Gregorian calendar date.
pub fn is_valid_calendar_date(date_str: &str) -> bool {
    let bytes = date_str.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !bytes[0..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let Ok(y) = date_str[0..4].parse::<i32>() else {
        return false;
    };
    let Ok(m) = date_str[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(d) = date_str[8..10].parse::<u32>() else {
        return false;
    };
    NaiveDate::from_ymd_opt(y, m, d).is_some()
}

/// Validates that a remote URL is a safe GitHub HTTPS or SSH endpoint without embedded credentials,
/// traversal, control chars, whitespace, or leading `-` flags.
pub fn validate_safe_remote_url(raw_url: &str) -> Result<String, String> {
    if raw_url.bytes().any(|b| b <= 0x1f || b == 0x7f) {
        return Err(t!(
            "Remote URL chứa ký tự điều khiển không hợp lệ.",
            "The remote URL contains invalid control characters."
        ).to_string());
    }
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(t!("Remote URL không được để trống (không hợp lệ).", "The remote URL cannot be empty.").to_string());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(t!(
            "Remote URL không được chứa khoảng trắng (không hợp lệ).",
            "The remote URL cannot contain spaces."
        ).to_string());
    }
    if trimmed.starts_with('-') {
        return Err(t!(
            "Remote URL bắt đầu bằng \"-\" không an toàn.",
            "A remote URL that starts with \"-\" is not safe."
        ).to_string());
    }
    if trimmed.contains("..") {
        return Err(t!("Remote URL chứa \"..\" không hợp lệ.", "The remote URL cannot contain \"..\".").to_string());
    }
    if trimmed.starts_with("https://") && trimmed.contains('@') {
        return Err(
            t!(
                "Remote URL HTTPS không được nhúng thông tin xác thực (@) vì không an toàn.",
                "An HTTPS remote URL cannot contain credentials (@), because that is not safe."
            )
                .to_string(),
        );
    }

    let caps = SAFE_GITHUB_HTTPS_RE
        .captures(trimmed)
        .or_else(|| SAFE_GITHUB_SSH_RE.captures(trimmed))
        .ok_or_else(|| {
            t!(
                "Remote URL phải là địa chỉ GitHub hợp lệ (https://github.com/owner/repo.git hoặc git@github.com:owner/repo.git).",
                "The remote URL must be a valid GitHub address (https://github.com/owner/repo.git or git@github.com:owner/repo.git)."
            )
                .to_string()
        })?;

    let owner = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    let raw_repo = caps.get(2).map(|m| m.as_str()).unwrap_or("");
    let repo_without_git = raw_repo.strip_suffix(".git").unwrap_or(raw_repo);

    if owner.is_empty() || owner == "." || repo_without_git.is_empty() || repo_without_git == "." {
        return Err(t!(
            "Tên owner hoặc repository trong GitHub Remote URL không hợp lệ.",
            "The owner or repository name in the GitHub remote URL is not valid."
        ).to_string());
    }

    Ok(trimmed.to_string())
}

/// Extracts `owner/repo` from a validated GitHub HTTPS or SSH remote URL.
pub fn extract_github_repo_label(remote_url: Option<&str>) -> Option<String> {
    let raw = remote_url?;
    let safe_url = validate_safe_remote_url(raw).ok()?;
    let caps = SAFE_GITHUB_HTTPS_RE
        .captures(&safe_url)
        .or_else(|| SAFE_GITHUB_SSH_RE.captures(&safe_url))?;
    let owner = caps.get(1)?.as_str();
    let raw_repo = caps.get(2)?.as_str();
    let repo = raw_repo.strip_suffix(".git").unwrap_or(raw_repo);
    Some(format!("{owner}/{repo}"))
}

/// Parses `git status --porcelain=v2 --branch` output into structured branch/ahead/dirty state.
pub fn parse_porcelain_branch_status(output: Option<&str>) -> ParsedPorcelainBranchStatus {
    let mut head_sha: Option<String> = None;
    let mut branch: Option<String> = None;
    let mut is_detached_head = false;
    let mut has_configured_upstream = false;
    let mut has_upstream = false;
    let mut ahead_count: u32 = 0;
    let mut behind_count: u32 = 0;
    let mut is_working_tree_clean = true;

    let Some(raw) = output else {
        return ParsedPorcelainBranchStatus {
            head_sha,
            branch,
            is_detached_head,
            has_upstream,
            ahead_count,
            behind_count,
            is_working_tree_clean,
        };
    };

    for raw_line in raw.lines() {
        if raw_line.trim().is_empty() {
            continue;
        }
        let Some(header) = raw_line.strip_prefix("# ") else {
            is_working_tree_clean = false;
            continue;
        };

        if let Some(rest) = header.strip_prefix("branch.oid ") {
            let oid = rest.trim();
            head_sha = if !oid.is_empty() && oid != "(initial)" {
                Some(oid.to_string())
            } else {
                None
            };
        } else if let Some(rest) = header.strip_prefix("branch.head ") {
            let head_name = rest.trim();
            if head_name == "(detached)" {
                branch = None;
                is_detached_head = true;
            } else {
                branch = if head_name.is_empty() {
                    None
                } else {
                    Some(head_name.to_string())
                };
                is_detached_head = false;
            }
        } else if let Some(rest) = header.strip_prefix("branch.upstream ") {
            has_configured_upstream = !rest.trim().is_empty();
        } else if let Some(rest) = header.strip_prefix("branch.ab ") {
            if let Some(caps) = BRANCH_AB_RE.captures(rest.trim()) {
                // Only here has git compared the branch with a tracking ref. A clone of an empty
                // repository names an upstream that is not there, and says nothing of its commits.
                has_upstream = has_configured_upstream;
                ahead_count = caps
                    .get(1)
                    .and_then(|m| m.as_str().parse::<u32>().ok())
                    .unwrap_or(0);
                behind_count = caps
                    .get(2)
                    .and_then(|m| m.as_str().parse::<u32>().ok())
                    .unwrap_or(0);
            }
        }
    }

    ParsedPorcelainBranchStatus {
        head_sha,
        branch,
        is_detached_head,
        has_upstream,
        ahead_count,
        behind_count,
        is_working_tree_clean,
    }
}

/// Text from a repository must not break lines, drive a terminal or end the text shaper where it
/// is shown. A space takes the place of a character: left out, a branch name could become the
/// name of another branch.
fn printable(text: &str) -> String {
    text.replace(unsafe_to_draw, " ")
}

fn parse_git_config_output(output: Option<&str>) -> (String, String, Option<String>) {
    let mut author_name = String::new();
    let mut author_email = String::new();
    let mut remote_url: Option<String> = None;

    let Some(raw) = output else {
        return (author_name, author_email, remote_url);
    };

    // `--null` output. A value can hold line breaks, so only NUL ends an entry.
    for entry in raw.split('\0') {
        let Some((key, value)) = entry.split_once('\n') else {
            continue;
        };
        // The name and the address go into the commits: a direction mark is part of them.
        let identity = || value.replace(ends_the_shaper, " ").trim().to_string();
        let cleaned = printable(value);
        let cleaned = cleaned.trim();
        match key {
            "user.name" => author_name = identity(),
            "user.email" => author_email = identity(),
            ORIGIN_URL_KEY => {
                // Hidden before the cleaning, as in the errors, and again after it.
                remote_url = (!cleaned.is_empty())
                    .then(|| redact_secrets(printable(&redact_secrets(value)).trim()));
            }
            _ => {}
        }
    }

    (author_name, author_email, remote_url)
}

/// Calendar date (`YYYY-MM-DD`) of `unix_seconds` as seen at a `+HHMM` / `-HHMM` offset.
fn date_at_offset(unix_seconds: i64, tz_offset: &str) -> Option<String> {
    let hours: i64 = tz_offset.get(1..3)?.parse().ok()?;
    let minutes: i64 = tz_offset.get(3..5)?.parse().ok()?;
    let sign = if tz_offset.starts_with('-') { -1 } else { 1 };
    let local_seconds = unix_seconds.checked_add(sign * (hours * 3600 + minutes * 60))?;
    let local = DateTime::from_timestamp(local_seconds, 0)?;
    Some(local.format("%Y-%m-%d").to_string())
}

/// Validates and sanitizes a planned commit against `today_str` and deterministic `now_unix_seconds`.
pub fn validate_planned_commit(
    commit: &PlannedCommit,
    today_str: &str,
    now_unix_seconds: i64,
) -> Result<PlannedCommit, String> {
    if !is_valid_calendar_date(&commit.date) {
        return Err(tf!("Ngày commit không hợp lệ: {}", "Invalid commit date: {}", commit.date));
    }

    if commit.date.as_str() > today_str {
        return Err(tf!(
                "Ngày commit ở tương lai không hợp lệ: {}",
                "The commit date is in the future: {}", commit.date
            ));
    }

    let tz_bytes = commit.tz_offset_no_colon.as_bytes();
    let valid_tz = tz_bytes.len() == 5
        && matches!(tz_bytes[0], b'+' | b'-')
        && tz_bytes[1..].iter().all(u8::is_ascii_digit);
    if !valid_tz {
        return Err(t!("Múi giờ commit không hợp lệ.", "Invalid commit time zone.").to_string());
    }

    let max_allowed_unix = now_unix_seconds.saturating_add(86_400);
    if commit.unix_seconds <= 0 || commit.unix_seconds > max_allowed_unix {
        return Err(t!(
            "Timestamp unixSeconds của commit không hợp lệ.",
            "Invalid commit timestamp (unixSeconds)."
        ).to_string());
    }

    let cleaned = CONTROL_NEWLINE_NUL_RE.replace_all(&commit.message, " ");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 200 {
        return Err(t!(
            "Commit message phải có độ dài từ 1 đến 200 ký tự.",
            "A commit message must be 1 to 200 characters long."
        ).to_string());
    }

    if date_at_offset(commit.unix_seconds, &commit.tz_offset_no_colon).as_deref()
        != Some(commit.date.as_str())
    {
        return Err(tf!(
                "Timestamp unixSeconds của commit không hợp lệ: không khớp ngày {} theo múi giờ {}.",
                "Invalid commit timestamp (unixSeconds): it does not match {} in time zone {}.", commit.date, commit.tz_offset_no_colon
            ));
    }

    Ok(PlannedCommit {
        date: commit.date.clone(),
        iso_timestamp: commit.iso_timestamp.clone(),
        unix_seconds: commit.unix_seconds,
        tz_offset_no_colon: commit.tz_offset_no_colon.clone(),
        message: trimmed.to_string(),
    })
}

fn resolve_local_datetime(
    y: i32,
    m: u32,
    d: u32,
    hh: u32,
    mm: u32,
    ss: u32,
) -> Result<DateTime<Local>, String> {
    let res = Local.with_ymd_and_hms(y, m, d, hh, mm, ss);
    if let Some(dt) = res.single().or_else(|| res.earliest()).or_else(|| res.latest()) {
        return Ok(dt);
    }

    // Spring-forward DST gap: shift forward 1 hour to the nearest valid local wall-clock instant.
    let naive = NaiveDate::from_ymd_opt(y, m, d)
        .and_then(|date| date.and_hms_opt(hh, mm, ss))
        .ok_or_else(|| {
            tf!(
                "Ngày giờ không hợp lệ: {y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}",
                "Invalid date and time: {y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}"
            )
        })?;
    let shifted = naive + chrono::TimeDelta::hours(1);
    let shifted_res = Local.from_local_datetime(&shifted);
    shifted_res
        .single()
        .or_else(|| shifted_res.earliest())
        .or_else(|| shifted_res.latest())
        .ok_or_else(|| tf!(
            "Không thể phân giải thời gian cục bộ cho {y:04}-{m:02}-{d:02}",
            "Could not work out the local time for {y:04}-{m:02}-{d:02}"
        ))
}

/// Builds a chronologically sorted batch of randomized local-time `PlannedCommit` entries.
pub fn build_commit_plan(
    entries: &[CommitEntryInput],
    start_hour: u8,
    end_hour: u8,
    templates: &[String],
    today_str: &str,
) -> Result<Vec<PlannedCommit>, String> {
    if entries.len() > MAX_ENTRIES_PER_PLAN {
        return Err(tf!(
                "Số lượng ngày ({}) vượt quá giới hạn tối đa {MAX_ENTRIES_PER_PLAN} ngày mỗi đợt.",
                "Too many days ({}): a batch can have at most {MAX_ENTRIES_PER_PLAN}.", entries.len()
            ));
    }

    let min_h = u32::from(start_hour.min(23));
    let max_h = u32::from(end_hour.min(23)).max(min_h);

    let cleaned_templates: Vec<String> = templates
        .iter()
        .map(|t| NEWLINE_RUNS_RE.replace_all(t, " ").trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let effective_templates: Vec<String> = if cleaned_templates.is_empty() {
        vec!["chore: update activity log ({date})".to_string()]
    } else {
        cleaned_templates
    };

    let mut planned: Vec<PlannedCommit> = Vec::new();

    for entry in entries {
        if !is_valid_calendar_date(&entry.date) {
            return Err(tf!("Ngày không hợp lệ: {}", "Invalid date: {}", entry.date));
        }
        if entry.date.as_str() > today_str {
            return Err(tf!(
                    "Không thể tạo commit cho ngày trong tương lai: {}",
                    "Cannot create commits for a future date: {}", entry.date
                ));
        }
        if entry.count <= 0 {
            continue;
        }

        let count_usize = usize::try_from(entry.count).unwrap_or(usize::MAX);
        if count_usize > MAX_COMMITS_PER_BATCH
            || planned.len().saturating_add(count_usize) > MAX_COMMITS_PER_BATCH
        {
            return Err(tf!(
                    "Tổng số lượng commit vượt quá giới hạn tối đa {MAX_COMMITS_PER_BATCH} commit mỗi đợt.",
                    "Too many commits: a batch can have at most {MAX_COMMITS_PER_BATCH}."
                ));
        }

        let y = entry.date[0..4]
            .parse::<i32>()
            .map_err(|_| tf!("Ngày không hợp lệ: {}", "Invalid date: {}", entry.date))?;
        let m = entry.date[5..7]
            .parse::<u32>()
            .map_err(|_| tf!("Ngày không hợp lệ: {}", "Invalid date: {}", entry.date))?;
        let d = entry.date[8..10]
            .parse::<u32>()
            .map_err(|_| tf!("Ngày không hợp lệ: {}", "Invalid date: {}", entry.date))?;

        let min_sec_of_day = min_h * 3600;
        let max_sec_of_day = max_h * 3600 + 3599;
        let span = u128::from(max_sec_of_day - min_sec_of_day + 1);

        let mut seconds_list = Vec::with_capacity(count_usize);
        for _ in 0..count_usize {
            let offset = (uuid::Uuid::new_v4().as_u128() % span) as u32;
            seconds_list.push(min_sec_of_day + offset);
        }
        seconds_list.sort_unstable();

        for (i, &sec_of_day) in seconds_list.iter().enumerate() {
            let hh = sec_of_day / 3600;
            let mm = (sec_of_day % 3600) / 60;
            let ss = sec_of_day % 60;

            let local_dt = resolve_local_datetime(y, m, d, hh, mm, ss)?;
            let unix_seconds = local_dt.timestamp();
            let iso_timestamp = local_dt.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
            let tz_offset_no_colon = local_dt.format("%z").to_string();

            // `planned.len()` is this commit's 0-based position in the whole plan.
            let tpl = &effective_templates[planned.len() % effective_templates.len()];
            let replaced = tpl
                .replace("{date}", &entry.date)
                .replace("{index}", &(i + 1).to_string());
            let cleaned = CONTROL_NEWLINE_NUL_RE.replace_all(&replaced, " ");
            let truncated: String = cleaned.trim().chars().take(200).collect();
            let message = if truncated.is_empty() {
                format!("chore: update activity log ({})", entry.date)
            } else {
                truncated
            };

            planned.push(PlannedCommit {
                date: entry.date.clone(),
                iso_timestamp,
                unix_seconds,
                tz_offset_no_colon,
                message,
            });
        }
    }

    planned.sort_by_key(|c| c.unix_seconds);
    Ok(planned)
}

pub(crate) fn empty_repo_status(
    repo_path: String,
    exists: bool,
    latest_batch: Option<BatchRecord>,
) -> RepoStatus {
    RepoStatus {
        repo_path,
        exists,
        is_git_repo: false,
        branch: None,
        is_detached_head: false,
        head_sha: None,
        author_name: String::new(),
        author_email: String::new(),
        remote_url: None,
        remote_repo_label: None,
        ahead_count: 0,
        behind_count: 0,
        has_upstream: false,
        is_working_tree_clean: true,
        tracked_file_count: 0,
        total_commit_count: 0,
        unsafe_config_key: None,
        latest_batch,
    }
}

/// Names the status queries that failed. `rev-list` only counts when there is a HEAD.
fn failed_status_queries(
    status_ok: bool,
    ls_files_ok: bool,
    commit_count_ok: bool,
    has_head: bool,
) -> Vec<&'static str> {
    [
        ("status", !status_ok),
        ("ls-files", !ls_files_ok),
        ("rev-list", has_head && !commit_count_ok),
    ]
    .into_iter()
    .filter_map(|(name, failed)| failed.then_some(name))
    .collect()
}

/// Write operations fail closed: an unknown repository state is never treated as empty.
fn ensure_status_queries_succeeded(failed_queries: &[&str]) -> Result<(), String> {
    if failed_queries.is_empty() {
        return Ok(());
    }
    Err(tf!(
            "Không thể kiểm tra trạng thái repository (git {} thất bại). Đã từ chối thao tác để bảo vệ dữ liệu.",
            "Could not check the repository (git {} failed). The operation was refused to protect your data.", failed_queries.join(", ")
        ))
}

/// Execute and push only touch a dedicated repository without tracked, staged or untracked files.
/// Known limit: only the current files are checked. A history that once contained files
/// (since deleted) still passes, because past commits are not scanned.
fn is_dedicated_empty_repo(status: &RepoStatus) -> bool {
    status.tracked_file_count == 0 && status.is_working_tree_clean
}

async fn is_same_directory(left: PathBuf, right: PathBuf) -> bool {
    tokio::task::spawn_blocking(move || {
        let (Ok(left), Ok(right)) = (canonicalize_clean(&left), canonicalize_clean(&right)) else {
            return false;
        };
        if cfg!(windows) {
            left.to_string_lossy().to_lowercase() == right.to_string_lossy().to_lowercase()
        } else {
            left == right
        }
    })
    .await
    .unwrap_or(false)
}

/// `git status` opens every `.git` below the top of the work tree, and the directory it names, and
/// goes through junctions; any of these can lead to a network share. Returns the refusal key.
/// Links are not followed.
fn scan_work_tree(root: &Path, max_entries: usize) -> Option<&'static str> {
    let mut pending = vec![root.to_path_buf()];
    let mut seen = 0;
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            // git cannot list it either, but a folder that may only be passed through still
            // gives up its `.git` to a lookup by name.
            if dir != root && std::fs::symlink_metadata(dir.join(".git")).is_ok() {
                return Some(NESTED_REPO_REFUSAL_KEY);
            }
            continue;
        };
        for entry in entries.flatten() {
            // git knows its own folder only as exactly `.git` when `core.ignorecase` is off.
            if entry.file_name() == ".git" && dir == root {
                continue;
            }
            let is_dot_git = entry.file_name().eq_ignore_ascii_case(".git");
            seen += 1;
            if seen > max_entries {
                return Some(TOO_MANY_FILES_REFUSAL_KEY);
            }
            let kind = entry.file_type();
            // `is_symlink` covers junctions, but not other reparse points such as cloud files.
            if is_dot_git || kind.as_ref().is_ok_and(|kind| kind.is_symlink()) {
                return Some(NESTED_REPO_REFUSAL_KEY);
            }
            if kind.is_ok_and(|kind| kind.is_dir()) {
                pending.push(entry.path());
            }
        }
    }
    None
}

/// Whether there is, or may be, a link, junction or another `.git` anywhere in `.git`. A file
/// link can name a network share, and with developer mode an archive can create one without
/// privileges. A gitlink in the index can point into `.git`, where `status` opens the `.git` it
/// finds and what that names. Links are not followed, and there is no entry limit: a real
/// repository can hold many loose objects.
fn may_hold_a_link_or_dot_git(git_dir: &Path) -> bool {
    let mut pending = vec![git_dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            // Removed meanwhile, by `git gc` for one.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            // git opens files by name, so it reads a folder that may only be passed through.
            Err(_) => return true,
        };
        for entry in entries.flatten() {
            // Windows opens `.GIT` as `.git`.
            if entry.file_name().eq_ignore_ascii_case(".git") {
                return true;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                return true;
            }
            if kind.is_dir() {
                pending.push(entry.path());
            }
        }
    }
    false
}

/// Runs a walk of the folder off the async threads.
async fn walk_off_thread<T: Send + 'static>(
    walk: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(walk).await.map_err(|e| {
        tf!(
            "Không thể kiểm tra thư mục repository: {e}",
            "Could not check the repository folder: {e}"
        )
    })
}

/// [`scan_work_tree`] of a repository folder, with its limit.
async fn work_tree_refusal(repo_path: &Path) -> Result<Option<&'static str>, String> {
    let root = repo_path.to_path_buf();
    walk_off_thread(move || scan_work_tree(&root, MAX_WORK_TREE_ENTRIES)).await
}

/// Whether a name from the index is anything but a path below the top of the work tree. One that
/// starts with two separators is a network share to Windows.
fn name_leads_out(name: &str) -> bool {
    name.starts_with('/') || name.contains(['\\', ':']) || name.split('/').any(|part| part == "..")
}

/// Stands for the index in [`status_without_index`], in the app's own folder. Nothing writes it.
const ABSENT_INDEX_NAME: &str = ".no-git-index";

/// `git status` without the index of the folder. It opens what an index names, and whoever made
/// the folder wrote that index, so it is not given to git: a missing index file is an empty one.
/// Tracked files then show as removed and untracked.
async fn status_without_index(repo_path: &Path, storage_dir: &Path) -> Option<String> {
    let index = storage_dir.join(ABSENT_INDEX_NAME);
    // git would look for a relative path inside the folder.
    if !index.is_absolute() {
        return None;
    }
    let env = [("GIT_INDEX_FILE", index.to_str()?), ("GIT_OPTIONAL_LOCKS", "0")];
    run_git_with_timeout(&STATUS_ARGS, repo_path, GIT_COMMAND_TIMEOUT, &env)
        .await
        .ok()
}

/// Whether `git --version` names a git that takes attributes from `GIT_ATTR_SOURCE`: 2.41 or
/// newer. An older one ignores the variable, so what cannot be read counts as older. So does the
/// first release candidate of 2.41.0, which is refused together with the later ones.
fn git_reads_attributes_from_tree(version_output: &str) -> bool {
    let Some(version) = version_output.trim().strip_prefix("git version ") else {
        return false;
    };
    if version.starts_with("2.41.0.rc") || version.starts_with("2.41.0-rc") {
        return false;
    }
    let mut parts = version.split('.').map(str::parse::<u32>);
    matches!((parts.next(), parts.next()), (Some(Ok(major)), Some(Ok(minor))) if (major, minor) >= (2, 41))
}

fn is_allowed_local_config_key(name: &str) -> bool {
    if ALLOWED_LOCAL_CONFIG_KEYS.contains(&name) {
        return true;
    }
    // The variable name follows the last dot; a branch name may contain dots itself.
    name.strip_prefix("branch.")
        .and_then(|rest| rest.rsplit_once('.'))
        .is_some_and(|(branch, variable)| {
            !branch.is_empty() && matches!(variable, "remote" | "merge")
        })
}

/// What the repository's own config says about running git on it.
#[derive(Debug, PartialEq)]
enum LocalConfig {
    Accepted,
    Refused(String),
    /// `.git` is a directory git does not accept as a repository.
    NotARepository,
}

/// The config is listed before git treats `.git` as its repository, and nothing the file names is
/// executed or opened. Fails when git could not answer for a reason unrelated to what it says.
async fn check_local_config(repo_path: &Path) -> Result<LocalConfig, String> {
    // A gitfile, a link or `commondir` points git at a directory elsewhere.
    // `symlink_metadata` does not follow links, junctions included.
    let git_dir = repo_path.join(".git");
    let is_own_dir = tokio::fs::symlink_metadata(&git_dir)
        .await
        .is_ok_and(|m| m.is_dir());
    if !is_own_dir || tokio::fs::symlink_metadata(git_dir.join("commondir")).await.is_ok() {
        return Ok(LocalConfig::Refused(GITFILE_REFUSAL_KEY.to_string()));
    }
    // git opens what a link in here names, `HEAD` and `index` with its first commands, so this
    // comes before any of them.
    let walked = git_dir.clone();
    if walk_off_thread(move || may_hold_a_link_or_dot_git(&walked)).await? {
        return Ok(LocalConfig::Refused(GIT_DIR_LINK_REFUSAL_KEY.to_string()));
    }
    // Must run before any git command that reads objects (`status`, `rev-list`): git would
    // open the directories these files name.
    for key in ALTERNATES_REFUSAL_KEYS {
        if tokio::fs::symlink_metadata(git_dir.join(key)).await.is_ok() {
            return Ok(LocalConfig::Refused(key.to_string()));
        }
    }
    // The C locale keeps the messages `interpret_local_config` matches.
    let env = [("LC_ALL", "C")];
    // A repository without a config file is valid and has nothing to refuse.
    let no_config = tokio::fs::symlink_metadata(git_dir.join("config"))
        .await
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    if !no_config {
        let listed = spawn_git(&LOCAL_CONFIG_ARGS, repo_path, GIT_COMMAND_TIMEOUT, &env).await;
        let config = interpret_local_config(listed)?;
        if config != LocalConfig::Accepted {
            return Ok(config);
        }
    }
    // Discovery from a half-made `.git` would walk up into a parent repository and read its
    // config, so it only runs once this succeeds.
    interpret_repository_probe(
        spawn_git(&REPOSITORY_PROBE_ARGS, repo_path, GIT_COMMAND_TIMEOUT, &env).await,
    )
}

fn interpret_repository_probe(
    result: Result<Output, GitRunError>,
) -> Result<LocalConfig, String> {
    let output = match result {
        Ok(output) => output,
        Err(GitRunError::TimedOut) => return Err(git_timeout_message(GIT_COMMAND_TIMEOUT)),
        Err(GitRunError::Failed(message)) => return Err(message),
    };
    if output.status.success() {
        return Ok(LocalConfig::Accepted);
    }
    let message = git_failure_message(&output);
    if message.contains("not a git repository") || message.contains("Expected git repo version") {
        Ok(LocalConfig::NotARepository)
    } else {
        Err(message)
    }
}

fn interpret_local_config(result: Result<Output, GitRunError>) -> Result<LocalConfig, String> {
    let output = match result {
        Ok(output) => output,
        Err(GitRunError::TimedOut) => return Err(git_timeout_message(GIT_COMMAND_TIMEOUT)),
        Err(GitRunError::Failed(message)) => return Err(message),
    };
    if output.status.success() {
        let names = String::from_utf8_lossy(&output.stdout);
        let refused = names
            .lines()
            .find(|name| !is_allowed_local_config_key(name))
            .map(redact_config_key)
            .or_else(|| {
                (names.lines().filter(|name| *name == ORIGIN_URL_KEY).count() > 1)
                    .then(|| ORIGIN_URL_KEY.to_string())
            });
        return Ok(refused.map_or(LocalConfig::Accepted, LocalConfig::Refused));
    }
    let message = git_failure_message(&output);
    if message.contains("fatal: bad ") {
        Ok(LocalConfig::Refused(
            unreadable_config_refusal_key().to_string(),
        ))
    } else {
        Err(message)
    }
}

/// A key can embed a URL with credentials (`url.<base>.insteadOf`).
fn redact_config_key(key: &str) -> String {
    printable(&redact_secrets(
        &KEY_USERINFO_RE.replace_all(key, "://<REDACTED>@"),
    ))
}

/// The work tree git finds from `repo_path`, or `None` when there is none. This is the first
/// command to apply git's ownership check, which `--git-dir` skips, so that refusal is an error.
async fn repo_toplevel(
    repo_path: &Path,
    extra_env: &[(&str, &str)],
) -> Result<Option<String>, String> {
    let args = ["rev-parse", "--show-toplevel"];
    match run_git_with_timeout(&args, repo_path, GIT_COMMAND_TIMEOUT, extra_env).await {
        Ok(toplevel) => Ok(Some(toplevel)),
        Err(message) if message.contains("safe.directory") => Err(message),
        Err(_) => Ok(None),
    }
}

/// Write operations refuse a repository whose local config is outside the allowlist.
fn ensure_safe_local_config(status: &RepoStatus) -> Result<(), String> {
    match &status.unsafe_config_key {
        Some(key) => Err(unsafe_repo_config_message(key)),
        None => Ok(()),
    }
}

/// Nothing git says about a refused repository is reported.
fn refused_repo_status(
    repo_path: String,
    latest_batch: Option<BatchRecord>,
    key: String,
) -> RepoStatus {
    RepoStatus {
        is_git_repo: true,
        unsafe_config_key: Some(key),
        ..empty_repo_status(repo_path, true, latest_batch)
    }
}

/// Inspects repository status using canonical `SA-01` toplevel verification and concurrent git queries.
/// Failed queries fall back to empty values, which is only acceptable for display.
/// A repository refused for its config or its work tree is reported with `unsafe_config_key` set
/// and nothing else read from git. Fails when git cannot check the repository at all (git missing,
/// timeout, unreadable config file, `safe.directory`).
pub async fn get_repo_status(
    storage: &StorageService,
    raw_repo_path: &str,
) -> Result<RepoStatus, String> {
    Ok(inspect_repo(storage, raw_repo_path).await?.0)
}

/// [`get_repo_status`] plus the names of the status queries that failed, so that write
/// operations can refuse instead of trusting a fallback value.
async fn inspect_repo(
    storage: &StorageService,
    raw_repo_path: &str,
) -> Result<(RepoStatus, Vec<&'static str>), String> {
    let repo_path = storage.validate_path_async(raw_repo_path).await?;
    let repo_path_str = repo_path.to_string_lossy().into_owned();
    let latest_batch = storage.get_latest_batch_for_repo(&repo_path).await;

    let exists = tokio::fs::metadata(&repo_path)
        .await
        .map(|m| m.is_dir())
        .unwrap_or(false);
    if !exists {
        return Ok((empty_repo_status(repo_path_str, false, latest_batch), Vec::new()));
    }

    // A dangling link still counts as `.git`: `git init` would follow it.
    let has_local_dot_git = tokio::fs::symlink_metadata(repo_path.join(".git"))
        .await
        .is_ok();
    if !has_local_dot_git {
        return Ok((empty_repo_status(repo_path_str, true, latest_batch), Vec::new()));
    }

    // Must stay ahead of every other git command run on this repository.
    match check_local_config(&repo_path).await? {
        LocalConfig::Accepted => {}
        LocalConfig::NotARepository => {
            return Ok((empty_repo_status(repo_path_str, true, latest_batch), Vec::new()));
        }
        LocalConfig::Refused(key) => {
            let refused = refused_repo_status(repo_path_str, latest_batch, key);
            return Ok((refused, Vec::new()));
        }
    }

    let Some(toplevel) = repo_toplevel(&repo_path, &[]).await? else {
        return Ok((empty_repo_status(repo_path_str, true, latest_batch), Vec::new()));
    };
    let toplevel_trimmed = toplevel.trim();
    if toplevel_trimmed.is_empty()
        || !is_same_directory(PathBuf::from(toplevel_trimmed), repo_path.clone()).await
    {
        return Ok((empty_repo_status(repo_path_str, true, latest_batch), Vec::new()));
    }

    // Must stay ahead of `status`, which walks the work tree.
    if let Some(key) = work_tree_refusal(&repo_path).await? {
        let refused = refused_repo_status(repo_path_str, latest_batch, key.to_string());
        return Ok((refused, Vec::new()));
    }

    // git does not check the names when it reads an index. One that leads out of the folder was
    // put there to mislead, so such a folder is refused before anything else is run on it.
    let ls_files = ["ls-files", "-z"];
    let tracked_out = git_stdout(&ls_files, &repo_path, GIT_COMMAND_TIMEOUT, &[])
        .await
        .ok();
    let tracked_names = tracked_out.as_deref().map(|out| {
        out.split('\0').filter(|name| !name.is_empty())
    });
    if tracked_names.clone().is_some_and(|mut names| names.any(name_leads_out)) {
        let key = INDEX_NAME_REFUSAL_KEY.to_string();
        let refused = refused_repo_status(repo_path_str, latest_batch, key);
        return Ok((refused, Vec::new()));
    }

    let (porcelain_out, config_out, count_str) = tokio::join!(
        async {
            // Without the list, the names are unchecked.
            tracked_out.as_ref()?;
            status_without_index(&repo_path, storage.storage_dir()).await
        },
        try_run_git(
            &[
                "config",
                "--null",
                "--get-regexp",
                r"^(user\.(name|email)|remote\.origin\.url)$",
            ],
            &repo_path
        ),
        try_run_git(&["rev-list", "--count", "HEAD"], &repo_path),
    );

    let parsed_status = parse_porcelain_branch_status(porcelain_out.as_deref());
    let (author_name, author_email, remote_url) = parse_git_config_output(config_out.as_deref());

    let tracked_file_count = tracked_names.map_or(0, |names| names.count() as u32);

    let total_commit_count: u32 = if parsed_status.head_sha.is_some() {
        count_str
            .as_deref()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0)
    } else {
        0
    };

    let ahead_count = if !parsed_status.has_upstream && total_commit_count > 0 {
        total_commit_count
    } else {
        parsed_status.ahead_count
    };

    let remote_repo_label = extract_github_repo_label(remote_url.as_deref());
    let failed_queries = failed_status_queries(
        porcelain_out.is_some(),
        tracked_out.is_some(),
        count_str
            .as_deref()
            .is_some_and(|s| s.trim().parse::<u32>().is_ok()),
        parsed_status.head_sha.is_some(),
    );

    let status = RepoStatus {
        repo_path: repo_path_str,
        exists: true,
        is_git_repo: true,
        branch: parsed_status.branch.as_deref().map(printable),
        is_detached_head: parsed_status.is_detached_head,
        head_sha: parsed_status.head_sha,
        author_name,
        author_email,
        remote_url,
        remote_repo_label,
        ahead_count,
        behind_count: parsed_status.behind_count,
        has_upstream: parsed_status.has_upstream,
        // With no index, `status` cannot see a file that is in the index and nowhere else.
        is_working_tree_clean: parsed_status.is_working_tree_clean && tracked_file_count == 0,
        tracked_file_count,
        total_commit_count,
        unsafe_config_key: None,
        latest_batch,
    };
    Ok((status, failed_queries))
}

/// The status after a change that is done and recorded. It is never an error: a change called
/// failed is made again by the user, and then it is there twice. When git cannot say (it timed out
/// on a busy PC), this is `expected`: the status read before the change, with the change added.
async fn status_after_change(
    storage: &StorageService,
    repo_str: &str,
    expected: RepoStatus,
) -> RepoStatus {
    match inspect_repo(storage, repo_str).await {
        // Said to be no repository: git did not answer the question where the work tree is.
        Ok((status, failed_queries)) if failed_queries.is_empty() && status.is_git_repo => status,
        Ok((_, failed_queries)) => {
            eprintln!("Status after the change is not complete: {failed_queries:?}");
            expected
        }
        Err(err) => {
            eprintln!("Failed to read the status after the change: {}", redact_secrets(&err));
            expected
        }
    }
}

/// Holds both repository locks for a mutating operation: the caller's `repo_mutex`, then the
/// storage-wide lock shared with `init` and `author`. Always acquired in this order.
async fn lock_repo<'a>(
    storage: &'a StorageService,
    repo_mutex: &'a Mutex<()>,
) -> (MutexGuard<'a, ()>, MutexGuard<'a, ()>) {
    let outer = repo_mutex.lock().await;
    let shared = storage.repo_lock().lock().await;
    (outer, shared)
}

/// Initializes a dedicated Git repository on branch `main` if not already initialized.
pub async fn init_dedicated_repo(
    storage: &StorageService,
    raw_repo_path: &str,
) -> Result<RepoStatus, String> {
    let repo_path = storage.validate_path_async(raw_repo_path).await?;
    let repo_str = repo_path.to_string_lossy().into_owned();

    let _guard = storage.repo_lock().lock().await;
    tokio::fs::create_dir_all(&repo_path)
        .await
        .map_err(|e| redact_secrets(&tf!(
            "Không thể tạo thư mục repository: {e}",
            "Could not create the repository folder: {e}"
        )))?;

    let current = get_repo_status(storage, &repo_str).await?;
    ensure_safe_local_config(&current)?;
    if current.is_git_repo {
        return Ok(current);
    }

    // A folder that is going to be refused must not get a `.git` first.
    if let Some(key) = work_tree_refusal(&repo_path).await? {
        return Err(unsafe_repo_config_message(key));
    }

    run_git(&INIT_ARGS, &repo_path).await?;
    // `git init` writes into `.git`, so it is checked again.
    let initialized = get_repo_status(storage, &repo_str).await?;
    ensure_safe_local_config(&initialized)?;
    // `git init` also reports success on a `.git` it cannot repair, such as one with a bad HEAD.
    if !initialized.is_git_repo {
        return Err(init_not_a_repository_message().to_string());
    }
    Ok(initialized)
}

/// Updates repository-local `user.name` and `user.email`.
pub async fn update_local_author(
    storage: &StorageService,
    raw_repo_path: &str,
    name: &str,
    email: &str,
) -> Result<RepoStatus, String> {
    let repo_path = storage.validate_path_async(raw_repo_path).await?;
    let repo_str = repo_path.to_string_lossy().into_owned();

    let _guard = storage.repo_lock().lock().await;
    let status = get_repo_status(storage, &repo_str).await?;
    ensure_safe_local_config(&status)?;
    if !status.is_git_repo {
        return Err(t!(
            "Thư mục được chọn chưa phải là một Git repository.",
            "The selected folder is not a Git repository yet."
        ).to_string());
    }

    let safe_name = sanitize_git_identity(name);
    let safe_email = sanitize_git_identity(email);
    if safe_name.is_empty() || safe_email.is_empty() {
        return Err(t!("Tên và Email Git không được để trống.", "The Git name and email cannot be empty.").to_string());
    }

    run_git(&["config", "--local", "user.name", &safe_name], &repo_path).await?;
    run_git(&["config", "--local", "user.email", &safe_email], &repo_path).await?;
    get_repo_status(storage, &repo_str).await
}

/// Whether two remote URLs point at the same repository (same URL, or same GitHub `owner/repo`).
fn is_same_remote_repo(previous_url: Option<&str>, next_url: &str) -> bool {
    if previous_url == Some(next_url) {
        return true;
    }
    let label = |url| extract_github_repo_label(url).map(|l| l.to_ascii_lowercase());
    label(previous_url).is_some_and(|previous| label(Some(next_url)) == Some(previous))
}

/// Forgets what the previous remote contained, so ahead counts and the pushed-batch guard are
/// not computed against it.
async fn drop_origin_tracking(repo_path: &Path, branch: &str) -> Result<(), String> {
    let tracking_ref = format!("refs/remotes/origin/{branch}");
    run_git(&["update-ref", "-d", &tracking_ref], repo_path).await?;

    let remote_key = format!("branch.{branch}.remote");
    let upstream_remote =
        try_run_git(&["config", "--local", "--get", &remote_key], repo_path).await;
    if upstream_remote.as_deref() == Some("origin") {
        // A configured upstream without a tracking ref would report 0 commits ahead.
        run_git(&["config", "--local", "--unset-all", &remote_key], repo_path).await?;
        let merge_key = format!("branch.{branch}.merge");
        // The merge key may legitimately be absent.
        let _ = try_run_git(&["config", "--local", "--unset-all", &merge_key], repo_path).await;
    }
    Ok(())
}

/// Validates and sets or updates `remote.origin.url` under the repository mutex.
pub async fn set_remote_origin(
    storage: &StorageService,
    repo_mutex: &Mutex<()>,
    raw_repo_path: &str,
    raw_remote: &str,
) -> Result<RepoStatus, String> {
    let repo_path = storage.validate_path_async(raw_repo_path).await?;
    let repo_str = repo_path.to_string_lossy().into_owned();
    let safe_url = validate_safe_remote_url(raw_remote)?;

    let _guard = lock_repo(storage, repo_mutex).await;
    let status = get_repo_status(storage, &repo_str).await?;
    ensure_safe_local_config(&status)?;
    if !status.is_git_repo {
        return Err(t!(
            "Thư mục được chọn chưa phải là một Git repository.",
            "The selected folder is not a Git repository yet."
        ).to_string());
    }

    let subcommand = if status.remote_url.is_some() {
        "set-url"
    } else {
        "add"
    };
    run_git(&["remote", subcommand, "origin", &safe_url], &repo_path).await?;
    if subcommand == "set-url" && !is_same_remote_repo(status.remote_url.as_deref(), &safe_url) {
        if let Some(branch) = status.branch.as_deref() {
            drop_origin_tracking(&repo_path, branch).await?;
        }
    }
    get_repo_status(storage, &repo_str).await
}

fn build_fast_import_payload(
    branch_ref: &str,
    before_head_sha: Option<&str>,
    safe_name: &str,
    safe_email: &str,
    commits: &[PlannedCommit],
) -> Vec<u8> {
    let mut stream = String::with_capacity(commits.len().saturating_mul(180));
    for (i, c) in commits.iter().enumerate() {
        let msg_bytes = c.message.len();
        let _ = writeln!(stream, "commit {branch_ref}");
        let _ = writeln!(stream, "mark :{}", i + 1);
        let _ = writeln!(
            stream,
            "author {safe_name} <{safe_email}> {} {}",
            c.unix_seconds, c.tz_offset_no_colon
        );
        let _ = writeln!(
            stream,
            "committer {safe_name} <{safe_email}> {} {}",
            c.unix_seconds, c.tz_offset_no_colon
        );
        let _ = writeln!(stream, "data {msg_bytes}");
        let _ = writeln!(stream, "{}", c.message);
        if i == 0 {
            if let Some(before_sha) = before_head_sha {
                let _ = writeln!(stream, "from {before_sha}");
            }
        }
    }
    // The blank line closes the last commit so its mark can be read back: fast-import prints
    // the new tip itself, unaffected by anything that moves HEAD afterwards.
    let _ = writeln!(stream, "\nget-mark :{}", commits.len());
    stream.push_str("done\n");
    stream.into_bytes()
}

/// What one execute call asks `git fast-import` to write.
struct ImportPlan<'a> {
    repo_path: &'a Path,
    branch_ref: &'a str,
    before_head_sha: Option<&'a str>,
    safe_name: &'a str,
    safe_email: &'a str,
    commits: &'a [PlannedCommit],
}

impl ImportPlan<'_> {
    fn payload(&self) -> Vec<u8> {
        build_fast_import_payload(
            self.branch_ref,
            self.before_head_sha,
            self.safe_name,
            self.safe_email,
            self.commits,
        )
    }
}

/// Streams `payload` through `fast-import` and returns the new branch tip. After any failure,
/// commits the import still managed to write are removed before the error is returned.
async fn import_or_discard(
    plan: &ImportPlan<'_>,
    payload: Vec<u8>,
    timeout: Duration,
) -> Result<String, String> {
    let import_err = match run_fast_import(plan.repo_path, payload, timeout).await {
        Ok(stdout) if is_valid_git_sha(&stdout) => return Ok(stdout),
        Ok(_) => t!(
            "git fast-import không trả về SHA của commit mới.",
            "git fast-import did not return the SHA of the new commit."
        ).to_string(),
        Err(message) => message,
    };
    match discard_failed_import(plan).await {
        Ok(()) => Err(import_err),
        Err(rollback_err) => {
            let branch = plan.branch_ref.trim_start_matches("refs/heads/");
            Err(redact_secrets(&tf!(
                    "Tạo commit thất bại và không thể tự rollback nhánh {branch}. Lỗi tạo commit: {import_err}. Lỗi rollback: {rollback_err}",
                    "Creating the commits failed, and branch {branch} could not be rolled back. Commit error: {import_err}. Rollback error: {rollback_err}"
                )))
        }
    }
}

/// Tip of `branch_ref`, or `None` while the branch is unborn.
async fn read_branch_sha(repo_path: &Path, branch_ref: &str) -> Result<Option<String>, String> {
    match spawn_git(
        &["rev-parse", "--verify", "--quiet", branch_ref],
        repo_path,
        GIT_COMMAND_TIMEOUT,
        &[],
    )
    .await
    {
        Ok(output) => match output.status.code() {
            Some(0) => Ok(Some(
                String::from_utf8_lossy(&output.stdout).trim().to_string(),
            )),
            // 1: the ref does not exist.
            Some(1) => Ok(None),
            _ => Err(git_failure_message(&output)),
        },
        Err(GitRunError::TimedOut) => Err(git_timeout_message(GIT_COMMAND_TIMEOUT)),
        Err(GitRunError::Failed(message)) => Err(message),
    }
}

/// A failed import may still have moved the branch (git can finish just as it is being stopped).
/// Those commits have no history record, so they are removed. A tip written by anyone else stays.
async fn discard_failed_import(plan: &ImportPlan<'_>) -> Result<(), String> {
    let Some(tip) = read_branch_sha(plan.repo_path, plan.branch_ref).await? else {
        return Ok(());
    };
    if Some(tip.as_str()) == plan.before_head_sha {
        return Ok(());
    }
    let Some(last) = plan.commits.last() else {
        return Ok(());
    };

    // The tip is this import's only if it adds exactly the planned number of commits and ends
    // with the last planned one.
    let range = match plan.before_head_sha {
        Some(before) => format!("{before}..{tip}"),
        None => tip.clone(),
    };
    let added_count = run_git(&["rev-list", "--count", &range], plan.repo_path).await?;
    let raw_tip = run_git(&["cat-file", "commit", &tip], plan.repo_path).await?;
    let expected_end = format!(
        "\ncommitter {} <{}> {} {}\n\n{}",
        plan.safe_name, plan.safe_email, last.unix_seconds, last.tz_offset_no_colon, last.message
    );
    if added_count == plan.commits.len().to_string() && raw_tip.ends_with(&expected_end) {
        move_branch_ref(plan.repo_path, plan.branch_ref, &tip, plan.before_head_sha).await?;
    }
    Ok(())
}

/// Runs `git fast-import --done` and returns its trimmed stdout.
async fn run_fast_import(
    repo_path: &Path,
    payload: Vec<u8>,
    timeout: Duration,
) -> Result<String, String> {
    // `--done` rejects a truncated stream instead of updating the ref with part of it.
    let mut cmd = git_command(&["fast-import", "--quiet", "--done"], repo_path)?;
    cmd.stdin(Stdio::piped());

    let child = cmd
        .spawn()
        .map_err(|e| redact_secrets(&tf!("Không thể khởi chạy git fast-import: {e}", "Could not start git fast-import: {e}")))?;

    let (output, write_res) = match wait_for_git(child, Some(payload), timeout).await {
        Ok(done) => done,
        Err(GitRunError::TimedOut) => {
            return Err(t!(
                "git fast-import vượt quá thời gian chờ (30 giây).",
                "git fast-import timed out (30 seconds)."
            ).to_string());
        }
        Err(GitRunError::Failed(message)) => return Err(message),
    };

    // Exit code 0 is success even if the pipe broke: with `--done`, git has the whole stream.
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_string());
    }
    let stderr_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let msg = match write_res {
        _ if !stderr_text.is_empty() => stderr_text,
        Err(e) => tf!(
            "Lỗi ghi dữ liệu vào git fast-import: {e}",
            "Could not write data to git fast-import: {e}"
        ),
        Ok(()) => tf!(
                "git fast-import thoát với mã lỗi {:?}.",
                "git fast-import exited with code {:?}.", output.status.code()
            ),
    };
    Err(redact_secrets(&msg))
}

/// Validates commits, streams them through `git fast-import`, records the `SA-04` batch, and returns status.
pub async fn execute_commit_plan(
    storage: &StorageService,
    repo_mutex: &Mutex<()>,
    raw_repo_path: &str,
    commits: Vec<PlannedCommit>,
) -> Result<(BatchRecord, RepoStatus), String> {
    let repo_path = storage.validate_path_async(raw_repo_path).await?;
    let repo_str = repo_path.to_string_lossy().into_owned();

    if commits.is_empty() {
        return Err(t!("Không có commit nào để tạo.", "There are no commits to create.").to_string());
    }
    if commits.len() > MAX_COMMITS_PER_BATCH {
        return Err(tf!(
                "Số lượng commit ({}) vượt quá giới hạn tối đa {MAX_COMMITS_PER_BATCH} commit mỗi đợt.",
                "Too many commits ({}): a batch can have at most {MAX_COMMITS_PER_BATCH}.", commits.len()
            ));
    }

    let today_str = get_local_today_string();
    let now_unix = Local::now().timestamp();
    let mut validated_commits = Vec::with_capacity(commits.len());
    for c in &commits {
        validated_commits.push(validate_planned_commit(c, &today_str, now_unix)?);
    }
    validated_commits.sort_by_key(|c| c.unix_seconds);

    let _guard = lock_repo(storage, repo_mutex).await;
    let (status, failed_queries) = inspect_repo(storage, &repo_str).await?;
    ensure_safe_local_config(&status)?;
    if !status.is_git_repo {
        return Err(t!(
            "Repository đích chưa được khởi tạo Git.",
            "The target repository has not been initialised with Git."
        ).to_string());
    }
    ensure_status_queries_succeeded(&failed_queries)?;
    if status.is_detached_head || status.branch.is_none() {
        return Err(
            t!(
                "Repository đang ở trạng thái detached HEAD. Vui lòng checkout một nhánh trước.",
                "The repository has a detached HEAD. Please check out a branch first."
            )
                .to_string(),
        );
    }
    let branch = status.branch.as_deref().unwrap_or("");
    if !is_valid_branch_name(branch) {
        return Err(t!(
            "Tên nhánh Git hiện tại không hợp lệ hoặc chứa ký tự không an toàn.",
            "The current Git branch name is not valid or contains unsafe characters."
        ).to_string());
    }
    if !is_dedicated_empty_repo(&status) {
        return Err(execute_refused_message().to_string());
    }

    let safe_name = sanitize_git_identity(&status.author_name);
    let safe_email = sanitize_git_identity(&status.author_email);
    if safe_name.is_empty() || safe_email.is_empty() {
        return Err(t!(
            "Chưa cấu hình git user.name hoặc user.email cho repository.",
            "git user.name or user.email is not set for this repository."
        ).to_string());
    }

    let before_head_sha = status.head_sha.clone();
    if let Some(ref sha) = before_head_sha {
        if !is_valid_git_sha(sha) {
            return Err(t!(
                "HEAD SHA hiện tại của repository không hợp lệ.",
                "The repository's current HEAD SHA is not valid."
            ).to_string());
        }
    }

    let branch_ref = format!("refs/heads/{branch}");
    let plan = ImportPlan {
        repo_path: &repo_path,
        branch_ref: &branch_ref,
        before_head_sha: before_head_sha.as_deref(),
        safe_name: &safe_name,
        safe_email: &safe_email,
        commits: &validated_commits,
    };
    let after_head_sha = import_or_discard(&plan, plan.payload(), FAST_IMPORT_TIMEOUT).await?;

    let batch = BatchRecord {
        id: uuid::Uuid::new_v4().to_string(),
        repo_path: repo_str.clone(),
        branch_name: branch.to_string(),
        before_head_sha,
        after_head_sha,
        commit_count: validated_commits.len() as u32,
        created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        first_date: validated_commits[0].date.clone(),
        last_date: validated_commits[validated_commits.len() - 1].date.clone(),
    };

    // Commits without a history record could never be undone, so take them back.
    if let Err(persist_err) = storage.append_batch(batch.clone()).await {
        let rollback = move_branch_ref(
            &repo_path,
            &branch_ref,
            &batch.after_head_sha,
            batch.before_head_sha.as_deref(),
        )
        .await;
        return Err(match rollback {
            Ok(()) => persist_err,
            Err(rollback_err) => tf!(
                    "{persist_err} Không thể tự hoàn tác các commit vừa tạo: {rollback_err}",
                    "{persist_err} The commits just created could not be undone automatically: {rollback_err}"
                ),
        });
    }
    let expected = RepoStatus {
        head_sha: Some(batch.after_head_sha.clone()),
        total_commit_count: status.total_commit_count.saturating_add(batch.commit_count),
        ahead_count: status.ahead_count.saturating_add(batch.commit_count),
        latest_batch: Some(batch.clone()),
        ..status
    };
    let next_status = status_after_change(storage, &repo_str, expected).await;
    Ok((batch, next_status))
}

/// Moves `branch_ref` from `expected_sha` to `target_sha` (deleting it when `None`) as one
/// compare-and-swap, so commits added in between are never dropped.
async fn move_branch_ref(
    repo_path: &Path,
    branch_ref: &str,
    expected_sha: &str,
    target_sha: Option<&str>,
) -> Result<(), String> {
    match target_sha {
        Some(target) => {
            run_git(&["update-ref", branch_ref, target, expected_sha], repo_path).await?
        }
        None => run_git(&["update-ref", "-d", branch_ref, expected_sha], repo_path).await?,
    };
    Ok(())
}

/// Whether `sha` is already contained in the upstream tracking branch, i.e. it was pushed.
/// Exit code 1 (not an ancestor) and 128 (no upstream) both mean it was not; any other
/// outcome is an error, so that undo never proceeds on an unanswered question.
async fn is_in_upstream(repo_path: &Path, sha: &str) -> Result<bool, String> {
    match spawn_git(
        &["merge-base", "--is-ancestor", sha, "@{u}"],
        repo_path,
        GIT_COMMAND_TIMEOUT,
        &[],
    )
    .await
    {
        Ok(output) => match output.status.code() {
            Some(0) => Ok(true),
            Some(1 | 128) => Ok(false),
            _ => Err(git_failure_message(&output)),
        },
        Err(GitRunError::TimedOut) => Err(git_timeout_message(GIT_COMMAND_TIMEOUT)),
        Err(GitRunError::Failed(message)) => Err(message),
    }
}

/// Whether a branch of a remote holds `sha`, whatever its name: renamed there, the upstream of
/// the branch is gone and the commits are at the remote all the same. An error stops the undo.
async fn is_on_a_remote_branch(repo_path: &Path, sha: &str) -> Result<bool, String> {
    let args = ["for-each-ref", "--count=1", "--contains", sha, "refs/remotes/"];
    Ok(!run_git(&args, repo_path).await?.is_empty())
}

/// Safely reverts the most recent tool-created batch with a compare-and-swap `git update-ref`.
pub async fn undo_last_batch(
    storage: &StorageService,
    repo_mutex: &Mutex<()>,
    raw_repo_path: &str,
) -> Result<(BatchRecord, RepoStatus), String> {
    let repo_path = storage.validate_path_async(raw_repo_path).await?;
    let repo_str = repo_path.to_string_lossy().into_owned();

    let _guard = lock_repo(storage, repo_mutex).await;
    let res: Result<(BatchRecord, RepoStatus), String> = async {
        let (status, failed_queries) = inspect_repo(storage, &repo_str).await?;
        ensure_safe_local_config(&status)?;
        if !status.is_git_repo {
            return Err(t!(
                "Thư mục hiện tại không phải là Git repository.",
                "The current folder is not a Git repository."
            ).to_string());
        }
        ensure_status_queries_succeeded(&failed_queries)?;

        let latest = storage
            .get_latest_batch_for_repo(&repo_path)
            .await
            .ok_or_else(|| {
                t!(
                    "Không có đợt commit nào do tool tạo để hoàn tác cho repository này.",
                    "There is no batch of commits made by this app to undo in this repository."
                ).to_string()
            })?;

        if !is_valid_branch_name(&latest.branch_name) || !is_valid_git_sha(&latest.after_head_sha) {
            return Err(t!(
                "Dữ liệu lịch sử batch bị hỏng hoặc không hợp lệ.",
                "The batch history is damaged or not valid."
            ).to_string());
        }

        if let Some(ref before) = latest.before_head_sha {
            if !is_valid_git_sha(before) {
                return Err(t!(
                    "Mã beforeHeadSha trong lịch sử batch không hợp lệ.",
                    "The beforeHeadSha in the batch history is not valid."
                ).to_string());
            }
        }

        if status.branch.as_deref() != Some(latest.branch_name.as_str()) {
            return Err(tf!(
                    "Nhánh hiện tại ({}) không khớp nhánh của đợt commit ({}).",
                    "The current branch ({}) is not the branch of the batch ({}).", status.branch.as_deref().unwrap_or("detached"), latest.branch_name
                ));
        }

        // HEAD already at the pre-batch state (e.g. an earlier undo could not update the
        // history): only the stale record is left to remove.
        let mut removed_count = 0;
        if status.head_sha != latest.before_head_sha {
            if status.head_sha.as_deref() != Some(latest.after_head_sha.as_str()) {
                return Err(
                    t!(
                        "HEAD của repository đã thay đổi sau đợt commit gần nhất. Tool từ chối hoàn tác tự động để tránh mất dữ liệu ngoài ý muốn.",
                        "HEAD has moved since the last batch. The app will not undo it automatically, to avoid losing data."
                    )
                        .to_string(),
                );
            }
            if is_in_upstream(&repo_path, &latest.after_head_sha).await? {
                return Err(already_pushed_message().to_string());
            }
            // The oldest of the batch: whatever holds any of its commits holds that one.
            let back = latest.commit_count.saturating_sub(1);
            let oldest = format!("{}~{back}", latest.after_head_sha);
            if is_on_a_remote_branch(&repo_path, &oldest).await? {
                return Err(on_another_remote_branch_message().to_string());
            }
            move_branch_ref(
                &repo_path,
                &format!("refs/heads/{}", latest.branch_name),
                &latest.after_head_sha,
                latest.before_head_sha.as_deref(),
            )
            .await?;
            removed_count = latest.commit_count;
        }

        storage.pop_batch_by_id(&latest.id).await?;
        let expected = RepoStatus {
            head_sha: latest.before_head_sha.clone(),
            total_commit_count: status.total_commit_count.saturating_sub(removed_count),
            ahead_count: status.ahead_count.saturating_sub(removed_count),
            latest_batch: storage.get_latest_batch_for_repo(&repo_path).await,
            ..status
        };
        let next_status = status_after_change(storage, &repo_str, expected).await;
        Ok((latest, next_status))
    }
    .await;

    res.map_err(|e| redact_secrets(&e))
}

/// `listed` is what `git remote get-url --push --all` printed. Every URL must be a safe GitHub one,
/// and there must be only one, naming the repository the user sees.
fn ensure_push_goes_where_shown(listed: &str, shown_label: Option<&str>) -> Result<(), String> {
    // Only the line end git adds is dropped, so anything else in the value shows up below.
    let listed = listed.strip_suffix('\n').unwrap_or(listed);
    let mut checked = String::new();
    for url in listed.split('\n') {
        checked = validate_safe_remote_url(url)?;
    }
    let label = extract_github_repo_label(Some(&checked));
    let same_repository = label
        .zip(shown_label)
        .is_some_and(|(pushed, shown)| pushed.eq_ignore_ascii_case(shown));
    // With more than one URL, or one with spaces around it, `checked` is not all of `listed`.
    if checked != listed || !same_repository {
        return Err(push_address_differs_message().to_string());
    }
    Ok(())
}

/// Pushes a dedicated empty-tree repository to `origin` after passing all 4 safety layers (never `--force`).
pub async fn push_dedicated_repo(
    storage: &StorageService,
    repo_mutex: &Mutex<()>,
    raw_repo_path: &str,
    allow_local_remote_for_test: bool,
) -> Result<PushRepoResponse, String> {
    push_with_timeout(
        storage,
        repo_mutex,
        raw_repo_path,
        allow_local_remote_for_test,
        PUSH_TIMEOUT,
        &PUSH_ENV,
    )
    .await
}

async fn push_with_timeout(
    storage: &StorageService,
    repo_mutex: &Mutex<()>,
    raw_repo_path: &str,
    allow_local_remote_for_test: bool,
    push_timeout: Duration,
    push_env: &[(&str, &str)],
) -> Result<PushRepoResponse, String> {
    let repo_path = storage.validate_path_async(raw_repo_path).await?;
    let repo_str = repo_path.to_string_lossy().into_owned();

    let _guard = lock_repo(storage, repo_mutex).await;
    let (status, failed_queries) = inspect_repo(storage, &repo_str).await?;

    // Layer 1: Valid initialized git repo with safe local config & non-detached safe branch
    ensure_safe_local_config(&status)?;
    if !status.is_git_repo {
        return Err(t!(
            "Repository đích chưa được khởi tạo Git.",
            "The target repository has not been initialised with Git."
        ).to_string());
    }
    ensure_status_queries_succeeded(&failed_queries)?;
    if status.is_detached_head || status.branch.is_none() {
        return Err(
            t!(
                "Repository đang ở trạng thái detached HEAD. Vui lòng checkout một nhánh trước khi push.",
                "The repository has a detached HEAD. Please check out a branch before pushing."
            )
                .to_string(),
        );
    }
    let branch = status.branch.as_deref().unwrap_or("");
    if !is_valid_branch_name(branch) {
        return Err(t!(
            "Tên nhánh Git hiện tại không hợp lệ hoặc chứa ký tự không an toàn.",
            "The current Git branch name is not valid or contains unsafe characters."
        ).to_string());
    }

    // Layer 2: Dedicated empty-tree check (zero tracked, staged, or untracked files)
    if !is_dedicated_empty_repo(&status) {
        return Err(format!(
            "{} {}",
            push_refused_message(),
            history_scan_limit_note()
        ));
    }

    // Layer 3: Configured & safe GitHub remote URL check
    if status.remote_url.is_none() {
        return Err(
            t!(
                "Repository chưa được cấu hình remote origin. Vui lòng gắn GitHub remote URL trước khi push.",
                "The repository has no remote origin. Please add a GitHub remote URL before pushing."
            )
                .to_string(),
        );
    }
    if !allow_local_remote_for_test {
        // Validate where git will really push: every URL, after `pushurl` and `insteadOf`.
        // Asked in the push's environment, so both read the same settings.
        let push_urls = git_stdout(
            &["remote", "get-url", "--push", "--all", "origin"],
            &repo_path,
            GIT_COMMAND_TIMEOUT,
            push_env,
        )
        .await?;
        ensure_push_goes_where_shown(&push_urls, status.remote_repo_label.as_deref())?;
    }

    // Layer 4: Non-empty commit history & non-force fast-forward-only push
    if status.total_commit_count == 0 {
        return Err(t!(
            "Repository chưa có commit nào để push lên remote.",
            "The repository has no commits to push yet."
        ).to_string());
    }

    let pushed_commit_count = if status.ahead_count > 0 {
        status.ahead_count
    } else if !status.has_upstream {
        status.total_commit_count
    } else {
        0
    };

    // Must stay ahead of `push`: an older git opens what the history names (see `git_command`).
    let version = try_run_git(&["--version"], &repo_path).await;
    if !version.is_some_and(|v| git_reads_attributes_from_tree(&v)) {
        return Err(push_needs_newer_git_message().to_string());
    }

    let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
    let args = push_args(&refspec);
    let output = match spawn_git(&args, &repo_path, push_timeout, push_env).await {
        Ok(output) => output,
        Err(GitRunError::TimedOut) => return Err(push_timeout_message().to_string()),
        Err(GitRunError::Failed(message)) => return Err(message),
    };
    if !output.status.success() {
        let err_msg = git_failure_message(&output);
        if NON_FAST_FORWARD_RE.is_match(&err_msg) {
            return Err(
                t!(
                    "Push bị từ chối vì remote đã có commit khác (non-fast-forward). Tool không sử dụng --force để bảo vệ lịch sử remote.",
                    "The push was rejected because the remote has other commits (non-fast-forward). The app never uses --force, to protect the remote history."
                )
                    .to_string(),
            );
        }
        return Err(err_msg);
    }

    let pushed_branch = branch.to_string();
    let remote_repo_label = status.remote_repo_label.clone();
    // `push -u` has set the upstream, and it only moves a remote that is not ahead.
    let expected = RepoStatus {
        has_upstream: true,
        ahead_count: 0,
        behind_count: 0,
        ..status
    };
    Ok(PushRepoResponse {
        pushed_branch,
        pushed_commit_count,
        remote_repo_label,
        status: status_after_change(storage, &repo_str, expected).await,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    use crate::storage::StoragePaths;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RemoteUrlValidCase {
        url: String,
        expected_label: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RemoteUrlInvalidCase {
        url: String,
        expected_error: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PlannedCommitValidCase {
        #[serde(flatten)]
        commit: PlannedCommit,
        expected_message: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PlannedCommitInvalidCase {
        #[serde(flatten)]
        commit: PlannedCommit,
        expected_error: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PlanInput {
        entries: Vec<CommitEntryInput>,
        start_hour: f64,
        end_hour: f64,
        message_templates: Vec<String>,
    }

    #[derive(Deserialize)]
    struct ExpectedCommit {
        date: String,
        message: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PlanCase {
        name: String,
        #[serde(flatten)]
        input: PlanInput,
        expected_hour_range: (u32, u32),
        expected_commits: Vec<ExpectedCommit>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PlanInvalidCase {
        name: String,
        #[serde(flatten)]
        input: PlanInput,
        entry_repeat: Option<usize>,
        expected_error: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PorcelainCase {
        name: String,
        raw: Option<String>,
        expected: ParsedPorcelainBranchStatus,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ContractVectors {
        reference_today: String,
        reference_unix_now: i64,
        remote_url_valid: Vec<RemoteUrlValidCase>,
        remote_url_invalid: Vec<RemoteUrlInvalidCase>,
        planned_commit_valid: Vec<PlannedCommitValidCase>,
        planned_commit_invalid: Vec<PlannedCommitInvalidCase>,
        planned_commit_keys: Vec<String>,
        build_commit_plan_cases: Vec<PlanCase>,
        build_commit_plan_invalid: Vec<PlanInvalidCase>,
        porcelain_cases: Vec<PorcelainCase>,
    }

    const VECTORS_JSON: &str = include_str!("../../../tests/fixtures/contract-vectors.json");

    fn test_tempdir() -> tempfile::TempDir {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace parent")
            .join("target")
            .join("tmp-git-tests");
        std::fs::create_dir_all(&base).expect("create tmp-git-tests dir");
        tempfile::tempdir_in(&base).expect("create tempdir in target/tmp-git-tests")
    }

    fn test_storage(tmp_dir: &Path) -> StorageService {
        let state_dir = tmp_dir.join("state");
        let paths = StoragePaths {
            config_file: state_dir.join(".tool-config.json"),
            history_file: state_dir.join(".tool-history.json"),
            default_repo_path: tmp_dir.join("default-repo"),
        };
        StorageService::new(
            paths,
            PathBuf::from(r"C:\ContribFillerTests\app-root"),
            vec![],
        )
    }

    async fn run_test_git(args: &[&str], cwd: &Path) -> String {
        let git_bin = resolve_cli_binary("git", None).expect("git.exe installed");
        let mut cmd = tokio::process::Command::new(git_bin);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let out = cmd.output().await.expect("run test git");
        assert!(
            out.status.success(),
            "test git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn test_contract_vectors_git() {
        let vectors: ContractVectors =
            serde_json::from_str(VECTORS_JSON).expect("valid contract-vectors.json");

        for tc in &vectors.remote_url_valid {
            assert_eq!(
                validate_safe_remote_url(&tc.url).expect("valid remote URL"),
                tc.url
            );
            assert_eq!(
                extract_github_repo_label(Some(&tc.url)),
                Some(tc.expected_label.clone())
            );
        }

        for tc in &vectors.remote_url_invalid {
            let err = validate_safe_remote_url(&tc.url)
                .expect_err(&format!("Expected invalid remote URL {:?} to fail", tc.url));
            assert!(
                !tc.expected_error.is_empty() && err.contains(&tc.expected_error),
                "remote URL {:?}: unexpected error {err:?}",
                tc.url
            );
            assert_eq!(extract_github_repo_label(Some(&tc.url)), None);
        }
        assert_eq!(extract_github_repo_label(None), None);

        for tc in &vectors.planned_commit_valid {
            let actual = validate_planned_commit(
                &tc.commit,
                &vectors.reference_today,
                vectors.reference_unix_now,
            )
            .unwrap_or_else(|err| panic!("valid commit {:?} rejected: {err}", tc.commit));
            let expected = PlannedCommit {
                message: tc.expected_message.clone(),
                ..tc.commit.clone()
            };
            assert_eq!(actual, expected);
        }

        for tc in &vectors.planned_commit_invalid {
            let err = validate_planned_commit(
                &tc.commit,
                &vectors.reference_today,
                vectors.reference_unix_now,
            )
            .expect_err(&format!("Expected planned commit {:?} to fail", tc.commit));
            assert!(
                !tc.expected_error.is_empty() && err.contains(&tc.expected_error),
                "planned commit {:?}: unexpected error {err:?}",
                tc.commit
            );
        }

        for tc in &vectors.porcelain_cases {
            let actual = parse_porcelain_branch_status(tc.raw.as_deref());
            assert_eq!(actual, tc.expected, "Porcelain case failed: {}", tc.name);
        }
    }

    /// Goes through the service layer, where requested hours are clamped to `0..=23`.
    #[tokio::test]
    async fn test_contract_vectors_build_commit_plan() {
        let vectors: ContractVectors =
            serde_json::from_str(VECTORS_JSON).expect("valid contract-vectors.json");
        let tmp = test_tempdir();
        let state = crate::services::AppServices {
            storage: test_storage(tmp.path()),
            gh: crate::gh_cli::GhService::new(),
            http_client: reqwest::Client::new(),
            repo_mutex: std::sync::Arc::new(Mutex::new(())),
        };

        for tc in vectors.build_commit_plan_cases {
            let preview = crate::services::commits_preview_service(
                &state,
                tc.input.entries,
                Some(tc.input.start_hour.trunc() as i32),
                Some(tc.input.end_hour.trunc() as i32),
                Some(tc.input.message_templates),
            )
            .await
            .unwrap_or_else(|err| panic!("{}: {err}", tc.name));

            let actual: Vec<(&str, &str)> = preview
                .commits
                .iter()
                .map(|c| (c.date.as_str(), c.message.as_str()))
                .collect();
            let expected: Vec<(&str, &str)> = tc
                .expected_commits
                .iter()
                .map(|c| (c.date.as_str(), c.message.as_str()))
                .collect();
            assert_eq!(actual, expected, "{}", tc.name);

            let (min_hour, max_hour) = tc.expected_hour_range;
            for commit in &preview.commits {
                let json = serde_json::to_value(commit).expect("serialize commit");
                let mut keys: Vec<&String> =
                    json.as_object().expect("commit object").keys().collect();
                keys.sort();
                assert_eq!(
                    keys,
                    vectors.planned_commit_keys.iter().collect::<Vec<_>>(),
                    "{}",
                    tc.name
                );
                let hour: u32 = commit.iso_timestamp[11..13].parse().expect("hour");
                assert!(
                    (min_hour..=max_hour).contains(&hour),
                    "{}: hour {hour}",
                    tc.name
                );
            }
        }

        for tc in vectors.build_commit_plan_invalid {
            let entries: Vec<CommitEntryInput> = (0..tc.entry_repeat.unwrap_or(1))
                .flat_map(|_| tc.input.entries.clone())
                .collect();
            let err = crate::services::commits_preview_service(
                &state,
                entries,
                Some(tc.input.start_hour.trunc() as i32),
                Some(tc.input.end_hour.trunc() as i32),
                Some(tc.input.message_templates),
            )
            .await
            .expect_err(&format!("Expected plan case {} to fail", tc.name));
            assert!(
                !tc.expected_error.is_empty() && err.contains(&tc.expected_error),
                "{}: unexpected error {err:?}",
                tc.name
            );
        }
    }

    #[test]
    fn test_build_commit_plan_boundary_hours_and_sorting() {
        assert_eq!(SAFE_BATCH_WARNING_THRESHOLD, 500);
        assert_eq!(MAX_COMMITS_PER_BATCH, 5000);
        assert_eq!(MAX_ENTRIES_PER_PLAN, 400);

        assert!(is_valid_calendar_date("2025-02-28"));
        assert!(is_valid_calendar_date("2024-02-29"));
        assert!(!is_valid_calendar_date("2025-02-29"));
        assert!(!is_valid_calendar_date("2025-02-30"));
        assert!(!is_valid_calendar_date("2025-99-99"));

        let too_many_entries: Vec<CommitEntryInput> = (0..=MAX_ENTRIES_PER_PLAN)
            .map(|_| CommitEntryInput {
                date: "2026-11-01".into(),
                count: 1,
            })
            .collect();
        assert!(build_commit_plan(&too_many_entries, 9, 18, &[], "2026-11-29").is_err());

        assert!(build_commit_plan(
            &[CommitEntryInput {
                date: "2026-11-01".into(),
                count: (MAX_COMMITS_PER_BATCH + 1) as i64,
            }],
            9,
            18,
            &[],
            "2026-11-29",
        )
        .is_err());

        assert!(build_commit_plan(
            &[
                CommitEntryInput {
                    date: "2026-11-01".into(),
                    count: 3000,
                },
                CommitEntryInput {
                    date: "2026-11-02".into(),
                    count: 2001,
                },
            ],
            9,
            18,
            &[],
            "2026-11-29",
        )
        .is_err());

        assert!(build_commit_plan(
            &[CommitEntryInput {
                date: "2025-02-30".into(),
                count: 1,
            }],
            9,
            18,
            &[],
            "2026-11-29",
        )
        .is_err());

        assert!(build_commit_plan(
            &[CommitEntryInput {
                date: "2026-11-30".into(),
                count: 1,
            }],
            9,
            18,
            &[],
            "2026-11-29",
        )
        .is_err());

        // Boundary hours 0..=23, DST spring-forward/fall-back dates, templating & chronological sort
        let entries = vec![
            CommitEntryInput {
                date: "2026-11-01".into(),
                count: 3,
            },
            CommitEntryInput {
                date: "2026-03-08".into(),
                count: 2,
            },
            CommitEntryInput {
                date: "2026-10-15".into(),
                count: 0,
            },
        ];
        let templates = vec!["feat({date}): item #{index}".to_string()];
        let plan = build_commit_plan(&entries, 0, 23, &templates, "2026-11-29")
            .expect("plan across DST boundary dates");
        assert_eq!(plan.len(), 5);
        for w in plan.windows(2) {
            assert!(
                w[0].unix_seconds <= w[1].unix_seconds,
                "Expected sorted timestamps: {} <= {}",
                w[0].unix_seconds,
                w[1].unix_seconds
            );
        }
        for c in &plan {
            assert!(c.message.contains(&c.date));
            assert!(c.message.contains('#'));
            assert_eq!(c.tz_offset_no_colon.len(), 5);
            assert!(c.iso_timestamp.starts_with(&c.date));
        }

        // Clamping when end_hour < start_hour and > 23
        let clamped_plan = build_commit_plan(
            &[CommitEntryInput {
                date: "2026-11-20".into(),
                count: 4,
            }],
            25,
            5,
            &[],
            "2026-11-29",
        )
        .expect("clamped hour plan");
        assert_eq!(clamped_plan.len(), 4);
        for c in &clamped_plan {
            assert!(c.iso_timestamp.contains("T23:"));
        }
    }

    #[tokio::test]
    async fn test_sa01_ancestor_git_escape_and_posix_toplevel() {
        let tmp = test_tempdir();
        let storage = test_storage(tmp.path());
        let parent_repo = tmp.path().join("parent-repo");
        let child_dir = parent_repo.join("nested-child");
        let fake_child_dir = parent_repo.join("fake-dotgit-child");
        let parent_str = parent_repo.to_string_lossy().into_owned();
        let child_str = child_dir.to_string_lossy().into_owned();
        let fake_child_str = fake_child_dir.to_string_lossy().into_owned();

        let status = init_dedicated_repo(&storage, &parent_str)
            .await
            .expect("init parent repo");
        assert!(status.exists);
        assert!(
            status.is_git_repo,
            "Parent repo must be recognized despite POSIX rev-parse --show-toplevel"
        );
        assert_eq!(status.branch.as_deref(), Some("main"));

        std::fs::create_dir_all(&child_dir).expect("create child dir");
        let child_status = get_repo_status(&storage, &child_str)
            .await
            .expect("status child dir");
        assert!(child_status.exists);
        assert!(
            !child_status.is_git_repo,
            "Child subdir without own .git must NOT inherit parent repo"
        );

        // Even with a dummy empty .git folder, rev-parse --show-toplevel resolves to parent_repo -> must be rejected
        std::fs::create_dir_all(fake_child_dir.join(".git")).expect("create dummy .git dir");
        let fake_child_status = get_repo_status(&storage, &fake_child_str)
            .await
            .expect("status fake child dir");
        assert!(fake_child_status.exists);
        assert!(
            !fake_child_status.is_git_repo,
            "Child subdir with non-repo .git must NOT pass SA-01 toplevel check"
        );

        let child_init = init_dedicated_repo(&storage, &child_str)
            .await
            .expect("init child repo");
        assert!(child_init.is_git_repo);
        assert!(child_dir.join(".git").exists());

        let child_mutex = Mutex::new(());
        let child_remote = set_remote_origin(
            &storage,
            &child_mutex,
            &child_str,
            "git@github.com:octocat/child-contrib.git",
        )
        .await
        .expect("set_remote_origin adds origin on fresh repo");
        assert_eq!(
            child_remote.remote_repo_label.as_deref(),
            Some("octocat/child-contrib")
        );
    }

    #[tokio::test]
    async fn test_fast_import_5000_commits_and_timeout_cleanup() {
        let tmp = test_tempdir();
        let storage = test_storage(tmp.path());
        let repo_mutex = Mutex::new(());
        let repo_dir = tmp.path().join("batch-repo");
        let repo_str = repo_dir.to_string_lossy().into_owned();

        init_dedicated_repo(&storage, &repo_str)
            .await
            .expect("init repo");
        update_local_author(&storage, &repo_str, "Thuan Test", "test@example.com")
            .await
            .expect("set local author");

        // 1. Execute 5000-commit plan (from unborn state -> beforeHeadSha is None)
        let commits_5000 = build_commit_plan(
            &[CommitEntryInput {
                date: "2026-11-28".into(),
                count: MAX_COMMITS_PER_BATCH as i64,
            }],
            9,
            21,
            &["chore: burst #{index} ({date})".into()],
            "2026-11-29",
        )
        .expect("build 5000 commits");
        assert_eq!(commits_5000.len(), 5000);

        let (batch_5000, status_after_5000) =
            execute_commit_plan(&storage, &repo_mutex, &repo_str, commits_5000)
                .await
                .expect("execute 5000 commits");
        assert_eq!(batch_5000.commit_count, 5000);
        assert_eq!(batch_5000.before_head_sha, None);
        assert!(is_valid_git_sha(&batch_5000.after_head_sha));
        assert_eq!(status_after_5000.total_commit_count, 5000);
        assert_eq!(
            run_test_git(&["rev-list", "--count", "HEAD"], &repo_dir).await,
            "5000"
        );

        // 2. Undo batch back to unborn state via update-ref -d
        let (undone_unborn, status_unborn) = undo_last_batch(&storage, &repo_mutex, &repo_str)
            .await
            .expect("undo unborn batch");
        assert_eq!(undone_unborn.id, batch_5000.id);
        assert_eq!(status_unborn.total_commit_count, 0);
        assert_eq!(status_unborn.head_sha, None);
        assert_eq!(status_unborn.branch.as_deref(), Some("main"));

        // 3. Soft-reset undo when beforeHeadSha.is_some() + UTF-8 multi-byte commit message
        let first_batch_commits = build_commit_plan(
            &[CommitEntryInput {
                date: "2026-11-27".into(),
                count: 2,
            }],
            10,
            12,
            &["chore: cập nhật nhật ký #{index} ({date})".into()],
            "2026-11-29",
        )
        .expect("build base batch");
        let (base_batch, _) =
            execute_commit_plan(&storage, &repo_mutex, &repo_str, first_batch_commits)
                .await
                .expect("execute base batch");
        let last_msg = run_test_git(&["log", "-1", "--pretty=%s"], &repo_dir).await;
        assert!(
            last_msg.starts_with("chore: cập nhật nhật ký #"),
            "Expected UTF-8 message preserved, got: {last_msg}"
        );

        let second_batch_commits = build_commit_plan(
            &[CommitEntryInput {
                date: "2026-11-28".into(),
                count: 3,
            }],
            10,
            12,
            &[],
            "2026-11-29",
        )
        .expect("build second batch");
        let (second_batch, status_five) =
            execute_commit_plan(&storage, &repo_mutex, &repo_str, second_batch_commits)
                .await
                .expect("execute second batch");
        assert_eq!(
            second_batch.before_head_sha,
            Some(base_batch.after_head_sha.clone())
        );
        assert_eq!(status_five.total_commit_count, 5);

        // If HEAD changes outside tool, undo_last_batch must refuse safely
        run_test_git(&["commit", "--allow-empty", "-m", "manual advance"], &repo_dir).await;
        let head_changed_err = undo_last_batch(&storage, &repo_mutex, &repo_str)
            .await
            .expect_err("undo must refuse when HEAD moved externally");
        assert!(head_changed_err.contains("HEAD của repository đã thay đổi"));
        run_test_git(&["reset", "--soft", "HEAD~1"], &repo_dir).await;

        let (undone_second, status_restored) = undo_last_batch(&storage, &repo_mutex, &repo_str)
            .await
            .expect("undo second batch via soft reset");
        assert_eq!(undone_second.id, second_batch.id);
        assert_eq!(status_restored.total_commit_count, 2);
        assert_eq!(status_restored.head_sha, Some(base_batch.after_head_sha));

        // 4. Timeout cancellation & secret redaction on run_git_with_timeout
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind blackhole listener");
        let port = listener.local_addr().expect("local addr").port();
        let hold_task = tokio::spawn(async move {
            if let Ok((sock, _)) = listener.accept().await {
                tokio::time::sleep(Duration::from_secs(5)).await;
                drop(sock);
            }
        });
        let blackhole_url = format!("http://127.0.0.1:{port}/repo.git");
        let timeout_err = run_git_with_timeout(
            &["-c", "http.proxy=", "ls-remote", &blackhole_url],
            &repo_dir,
            Duration::from_millis(150),
            &[("GIT_TERMINAL_PROMPT", "0")],
        )
        .await
        .expect_err("blackhole ls-remote must time out");
        assert!(
            timeout_err.contains("vượt quá thời gian chờ"),
            "Unexpected timeout error: {timeout_err}"
        );
        hold_task.abort();

        let redacted_err = run_git_with_timeout(
            &[
                "ls-remote",
                "https://user:ghp_secretToken987654@127.0.0.1:1/nonexistent.git",
            ],
            &repo_dir,
            Duration::from_secs(3),
            &[("GIT_TERMINAL_PROMPT", "0")],
        )
        .await
        .expect_err("invalid remote should fail");
        assert!(!redacted_err.contains("ghp_secretToken987654"));
    }

    struct RepoFixture {
        tmp: tempfile::TempDir,
        storage: StorageService,
        mutex: Mutex<()>,
        dir: PathBuf,
        path: String,
    }

    impl RepoFixture {
        /// An initialized, unborn repo with a local author. The directory name contains spaces
        /// and Vietnamese characters so every test also covers such paths.
        async fn new() -> Self {
            let tmp = test_tempdir();
            let storage = test_storage(tmp.path());
            let dir = tmp.path().join("kho dữ liệu thử");
            let path = dir.to_string_lossy().into_owned();
            init_dedicated_repo(&storage, &path).await.expect("init repo");
            update_local_author(&storage, &path, "Thuan Test", "test@example.com")
                .await
                .expect("set author");
            Self {
                tmp,
                storage,
                mutex: Mutex::new(()),
                dir,
                path,
            }
        }

        async fn execute(&self, count: i64) -> Result<(BatchRecord, RepoStatus), String> {
            execute_commit_plan(&self.storage, &self.mutex, &self.path, sample_plan(count)).await
        }

        async fn undo(&self) -> Result<(BatchRecord, RepoStatus), String> {
            undo_last_batch(&self.storage, &self.mutex, &self.path).await
        }

        async fn push(&self, allow_local_remote: bool) -> Result<PushRepoResponse, String> {
            push_dedicated_repo(&self.storage, &self.mutex, &self.path, allow_local_remote).await
        }

        async fn git(&self, args: &[&str]) -> String {
            run_test_git(args, &self.dir).await
        }

        /// Tip of `refs/heads/main`, empty while the branch is unborn.
        async fn main_sha(&self) -> String {
            self.git(&["for-each-ref", "--format=%(objectname)", "refs/heads/main"])
                .await
        }

        async fn add_bare_origin(&self) -> PathBuf {
            // No spaces: the URL guard must refuse it for not being GitHub, nothing else.
            let bare = self.tmp.path().join("bare-remote.git");
            std::fs::create_dir_all(&bare).expect("create bare dir");
            run_test_git(&["init", "--bare", "-b", "main"], &bare).await;
            self.git(&["remote", "add", "origin", &bare.to_string_lossy()])
                .await;
            bare
        }

        fn history_file(&self) -> PathBuf {
            self.tmp.path().join("state").join(".tool-history.json")
        }
    }

    fn sample_plan(count: i64) -> Vec<PlannedCommit> {
        build_commit_plan(
            &[CommitEntryInput {
                date: "2026-11-28".into(),
                count,
            }],
            9,
            18,
            &[],
            "2026-11-29",
        )
        .expect("build sample plan")
    }

    #[tokio::test]
    async fn execute_then_undo_on_unborn_repo_restores_unborn_branch() {
        let repo = RepoFixture::new().await;

        let (first, status) = repo.execute(2).await.expect("execute on unborn repo");
        assert_eq!(first.before_head_sha, None);
        assert_eq!(status.total_commit_count, 2);
        assert_eq!(repo.main_sha().await, first.after_head_sha);

        let (undone, status) = repo.undo().await.expect("undo to unborn");
        assert_eq!(undone.id, first.id);
        assert_eq!(status.head_sha, None);
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(repo.main_sha().await, "");

        let (second, status) = repo.execute(3).await.expect("execute again after undo");
        assert_eq!(second.before_head_sha, None);
        assert_eq!(status.total_commit_count, 3);
        assert_eq!(repo.storage.read_history().await, vec![second]);
    }

    #[tokio::test]
    async fn execute_then_undo_with_parent_restores_before_sha() {
        let repo = RepoFixture::new().await;
        let (first, _) = repo.execute(1).await.expect("first batch");
        let (second, _) = repo.execute(2).await.expect("second batch");
        assert_eq!(second.before_head_sha.as_deref(), Some(first.after_head_sha.as_str()));

        let (undone, status) = repo.undo().await.expect("undo second batch");
        assert_eq!(undone.id, second.id);
        assert_eq!(status.head_sha.as_deref(), Some(first.after_head_sha.as_str()));
        assert_eq!(repo.storage.read_history().await, vec![first]);
    }

    #[tokio::test]
    async fn undo_refused_when_head_moved() {
        let repo = RepoFixture::new().await;
        repo.execute(1).await.expect("batch");
        repo.git(&["commit", "--allow-empty", "-m", "manual advance"])
            .await;
        let moved = repo.main_sha().await;

        let err = repo.undo().await.expect_err("HEAD moved");
        assert!(err.contains("HEAD của repository đã thay đổi"), "{err}");
        assert_eq!(repo.main_sha().await, moved);
        assert_eq!(repo.storage.read_history().await.len(), 1);
    }

    #[tokio::test]
    async fn undo_refused_after_push() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        let (pushed, _) = repo.execute(2).await.expect("batch");
        repo.push(true).await.expect("push");

        let err = repo.undo().await.expect_err("pushed batch");
        assert_eq!(
            err,
            "Đợt commit này đã được push lên remote; không thể hoàn tác."
        );
        assert_eq!(repo.main_sha().await, pushed.after_head_sha);
        assert_eq!(repo.storage.read_history().await.len(), 1);

        // A later batch that is only local can still be undone despite the upstream.
        repo.execute(1).await.expect("unpushed batch");
        repo.undo().await.expect("undo unpushed batch");
        assert_eq!(repo.main_sha().await, pushed.after_head_sha);
    }

    #[tokio::test]
    async fn undo_is_idempotent_when_head_already_at_before() {
        let repo = RepoFixture::new().await;
        let (unborn_batch, _) = repo.execute(1).await.expect("unborn batch");
        repo.git(&["update-ref", "-d", "refs/heads/main"]).await;

        let (undone, _) = repo.undo().await.expect("already unborn");
        assert_eq!(undone.id, unborn_batch.id);
        assert!(repo.storage.read_history().await.is_empty());

        let (base, _) = repo.execute(1).await.expect("base batch");
        let (next, _) = repo.execute(1).await.expect("next batch");
        repo.git(&["update-ref", "refs/heads/main", &base.after_head_sha])
            .await;

        let (undone, status) = repo.undo().await.expect("already at before");
        assert_eq!(undone.id, next.id);
        assert_eq!(status.head_sha.as_deref(), Some(base.after_head_sha.as_str()));
        assert_eq!(repo.storage.read_history().await, vec![base]);
    }

    #[tokio::test]
    async fn execute_refused_when_repo_has_tracked_files() {
        let repo = RepoFixture::new().await;
        repo.execute(1).await.expect("empty repo is accepted");
        let before = repo.main_sha().await;
        // The push guard's condition with execute's own message, as in the Express backend.
        let guard_message = "Tool chỉ cho phép tạo commit trên repository chuyên dụng không có file nào được track; đã từ chối tạo commit.";

        std::fs::write(repo.dir.join("app.txt"), "real project\n").expect("write file");
        let err = repo.execute(1).await.expect_err("untracked file blocks execute");
        assert_eq!(err, guard_message);

        repo.git(&["add", "app.txt"]).await;
        let err = repo.execute(1).await.expect_err("staged file blocks execute");
        assert_eq!(err, guard_message);

        repo.git(&["commit", "-m", "track file"]).await;
        let err = repo.execute(1).await.expect_err("tracked file blocks execute");
        assert_eq!(err, guard_message);

        assert_eq!(repo.git(&["rev-parse", "HEAD~1"]).await, before);
        assert_eq!(repo.storage.read_history().await.len(), 1);
    }

    #[tokio::test]
    async fn history_write_failure_rolls_back_ref() {
        // A directory at the history path makes every history write fail.
        let repo = RepoFixture::new().await;
        std::fs::create_dir_all(repo.history_file()).expect("block history path");
        repo.execute(2).await.expect_err("history write must fail");
        assert_eq!(repo.main_sha().await, "", "unborn branch must stay unborn");

        std::fs::remove_dir(repo.history_file()).expect("unblock history path");
        let (base, _) = repo.execute(1).await.expect("base batch");
        std::fs::remove_file(repo.history_file()).expect("remove history");
        std::fs::create_dir_all(repo.history_file()).expect("block history path");

        repo.execute(2).await.expect_err("history write must fail");
        assert_eq!(repo.main_sha().await, base.after_head_sha);
    }

    #[test]
    fn two_templates_alternate_across_days() {
        let entries: Vec<CommitEntryInput> = [("2026-11-01", 2), ("2026-11-02", 1), ("2026-11-03", 3)]
            .into_iter()
            .map(|(date, count)| CommitEntryInput {
                date: date.into(),
                count,
            })
            .collect();
        let templates = vec!["A".to_string(), "  ".to_string(), "B".to_string()];

        let plan = build_commit_plan(&entries, 9, 18, &templates, "2026-11-29").expect("plan");
        let messages: Vec<&str> = plan.iter().map(|c| c.message.as_str()).collect();
        assert_eq!(messages, ["A", "B", "A", "B", "A", "B"]);
    }

    #[test]
    fn blank_templates_fall_back_to_default() {
        let templates = vec!["   ".to_string(), "\r\n".to_string()];
        let plan = build_commit_plan(
            &[CommitEntryInput {
                date: "2026-11-01".into(),
                count: 1,
            }],
            9,
            18,
            &templates,
            "2026-11-29",
        )
        .expect("plan");
        assert_eq!(plan[0].message, "chore: update activity log (2026-11-01)");
    }

    fn write_hook(repo_dir: &Path, name: &str, body: &str) {
        let hooks = repo_dir.join(".git").join("hooks");
        std::fs::create_dir_all(&hooks).expect("create hooks dir");
        std::fs::write(hooks.join(name), format!("#!/bin/sh\n{body}\n")).expect("write hook");
    }

    #[tokio::test]
    async fn git_ignores_repo_fsmonitor_and_hooks() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        let hook_marker = repo.tmp.path().join("hook-ran");
        let fsmonitor_marker = repo.tmp.path().join("fsmonitor-ran");
        write_hook(&repo.dir, "reference-transaction", "echo ran > ../hook-ran");
        write_hook(&repo.dir, "pre-push", "echo ran > ../hook-ran; exit 1");
        // Setup git calls above run without hardening, so drop anything they triggered.
        let _ = std::fs::remove_file(&hook_marker);

        repo.execute(1).await.expect("execute");
        repo.undo().await.expect("undo");
        repo.execute(1).await.expect("execute again");
        repo.push(true).await.expect("pre-push hook must not run");

        assert!(!hook_marker.exists(), "repository hook was executed");

        // The allowlist refuses a local core.fsmonitor. The `-c` override also has to beat a
        // global one, so it is checked on the status query itself.
        repo.git(&[
            "config",
            "core.fsmonitor",
            "echo ran > ../fsmonitor-ran #",
        ])
        .await;
        let _ = std::fs::remove_file(&fsmonitor_marker);
        status_without_index(&repo.dir, repo.storage.storage_dir())
            .await
            .expect("status query");
        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");
        assert_eq!(status.unsafe_config_key.as_deref(), Some("core.fsmonitor"));
        assert!(!fsmonitor_marker.exists(), "core.fsmonitor was executed");
    }

    #[tokio::test]
    async fn pushurl_non_github_refused() {
        let repo = RepoFixture::new().await;
        let bare = repo.add_bare_origin().await;
        let bare_str = bare.to_string_lossy().into_owned();
        repo.execute(1).await.expect("batch");
        // SSH under BatchMode: even a broken guard could not prompt for credentials.
        let github = "git@github.com:octocat/contrib-log.git";
        repo.git(&["remote", "set-url", "origin", github]).await;

        // Every push URL is checked, not only the first one. A second one can now only come from
        // outside the repository's config.
        let err = repo
            .push_with_setting("remote.origin.url", &bare_str)
            .await
            .expect_err("second push url is local");
        assert!(err.contains("GitHub hợp lệ"), "{err}");
        let err = repo
            .push_with_setting("remote.origin.url", github)
            .await
            .expect_err("two push urls");
        assert!(err.contains("khác với địa chỉ đang hiển thị"), "{err}");

        // Local rewrites of the destination are refused by the config allowlist.
        let insteadof = format!("url.{}.insteadof", bare_str.replace('\\', "/"));
        for (key, value) in [
            ("remote.origin.pushurl", bare_str.as_str()),
            (insteadof.as_str(), github),
        ] {
            repo.git(&["config", key, value]).await;
            let err = repo.push(false).await.expect_err(key);
            assert_eq!(err, unsafe_repo_config_message(key));
            repo.git(&["config", "--unset-all", key]).await;
        }

        assert_eq!(
            run_test_git(&["for-each-ref"], &bare).await,
            "",
            "nothing may reach the non-GitHub remote"
        );
    }

    #[tokio::test]
    async fn ls_files_failure_refuses_push() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        repo.execute(1).await.expect("batch");
        let before = repo.main_sha().await;
        std::fs::write(repo.dir.join(".git").join("index"), b"not a git index")
            .expect("corrupt index");

        let message = "Không thể kiểm tra trạng thái repository (git status, ls-files thất bại). Đã từ chối thao tác để bảo vệ dữ liệu.";
        let err = repo.push(true).await.expect_err("push must fail closed");
        assert_eq!(err, message);
        let err = repo.execute(1).await.expect_err("execute must fail closed");
        assert_eq!(err, message);
        let err = repo.undo().await.expect_err("undo must fail closed");
        assert_eq!(err, message);
        assert_eq!(repo.main_sha().await, before);
        assert_eq!(repo.storage.read_history().await.len(), 1);
    }

    #[tokio::test]
    async fn push_refusal_for_files_states_history_limit() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        repo.execute(1).await.expect("batch");
        std::fs::write(repo.dir.join("README.md"), "# nope\n").expect("write untracked");

        let err = repo.push(true).await.expect_err("untracked file blocks push");
        assert!(err.starts_with("Tool chỉ cho phép push repository trống chuyên dụng"), "{err}");
        assert!(err.contains("không quét lịch sử commit"), "{err}");
    }

    #[tokio::test]
    async fn upstream_check_errors_are_not_read_as_unpushed() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        let (first, _) = repo.execute(1).await.expect("first");

        // Exit 128: no upstream configured yet.
        assert_eq!(is_in_upstream(&repo.dir, &first.after_head_sha).await, Ok(false));

        repo.push(true).await.expect("push");
        let (second, _) = repo.execute(1).await.expect("second");
        // Exit 0 and exit 1.
        assert_eq!(is_in_upstream(&repo.dir, &first.after_head_sha).await, Ok(true));
        assert_eq!(is_in_upstream(&repo.dir, &second.after_head_sha).await, Ok(false));

        // Exit 129 (usage error): git could not answer, so the caller must not proceed.
        let err = is_in_upstream(&repo.dir, "--no-such-option")
            .await
            .expect_err("an unexpected exit code is an error");
        assert!(err.contains("no-such-option"), "{err}");
    }

    fn commit_at(date: &str, instant: &str, tz: &str) -> PlannedCommit {
        PlannedCommit {
            date: date.into(),
            iso_timestamp: instant.into(),
            unix_seconds: DateTime::parse_from_rfc3339(instant)
                .expect("rfc3339 instant")
                .timestamp(),
            tz_offset_no_colon: tz.into(),
            message: "chore: dated".into(),
        }
    }

    #[test]
    fn unix_seconds_must_fall_on_the_commit_date() {
        let now = DateTime::parse_from_rfc3339("2026-11-29T12:00:00Z")
            .expect("rfc3339 instant")
            .timestamp();
        let check = |commit: PlannedCommit| validate_planned_commit(&commit, "2026-11-29", now);

        // The offset decides the local date on both sides of midnight.
        for (date, instant, tz) in [
            ("2026-11-28", "2026-11-27T20:00:00Z", "+0700"),
            ("2026-11-27", "2026-11-28T02:00:00Z", "-0500"),
            ("2026-11-28", "2026-11-27T18:30:00Z", "+0530"),
            ("2026-11-28", "2026-11-28T23:59:59Z", "+0000"),
        ] {
            check(commit_at(date, instant, tz)).expect("timestamp on the stated date");
        }

        for (date, instant, tz) in [
            ("2026-11-27", "2026-11-27T20:00:00Z", "+0700"),
            ("2026-11-28", "2026-11-28T02:00:00Z", "-0500"),
            ("2026-11-28", "2026-11-27T18:29:59Z", "+0530"),
            ("2026-11-27", "2026-11-28T00:00:00Z", "+0000"),
        ] {
            assert_eq!(
                check(commit_at(date, instant, tz)).expect_err("timestamp on another date"),
                format!(
                    "Timestamp unixSeconds của commit không hợp lệ: không khớp ngày {date} theo múi giờ {tz}."
                )
            );
        }
    }

    #[tokio::test]
    async fn execute_refuses_timestamp_on_another_date() {
        let repo = RepoFixture::new().await;
        let mut commits = sample_plan(2);
        commits[1].date = "2026-11-27".into();

        let err = execute_commit_plan(&repo.storage, &repo.mutex, &repo.path, commits)
            .await
            .expect_err("mismatched entry");
        assert!(err.contains("không khớp ngày 2026-11-27"), "{err}");
        assert_eq!(repo.main_sha().await, "");
        assert!(repo.storage.read_history().await.is_empty());
    }

    impl RepoFixture {
        async fn set_origin(&self, url: &str) -> RepoStatus {
            set_remote_origin(&self.storage, &self.mutex, &self.path, url)
                .await
                .expect("set origin")
        }

        async fn tracking_refs(&self) -> String {
            self.git(&["for-each-ref", "--format=%(refname)", "refs/remotes"])
                .await
        }
    }

    #[tokio::test]
    async fn changing_origin_repo_drops_stale_tracking() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        repo.execute(2).await.expect("batch");
        repo.push(true).await.expect("push");
        assert_eq!(repo.tracking_refs().await, "refs/remotes/origin/main");

        let status = repo.set_origin("https://github.com/octocat/first.git").await;
        assert_eq!(repo.tracking_refs().await, "");
        assert!(!status.has_upstream);
        assert_eq!(status.ahead_count, 2);
        // The new remote never received the batch, so it can be undone.
        repo.undo().await.expect("undo after switching remote");
    }

    #[tokio::test]
    async fn same_origin_repo_keeps_tracking() {
        let repo = RepoFixture::new().await;
        repo.execute(1).await.expect("batch");
        repo.set_origin("https://github.com/OctoCat/Log.git").await;
        repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"])
            .await;
        repo.git(&["config", "branch.main.remote", "origin"]).await;
        repo.git(&["config", "branch.main.merge", "refs/heads/main"])
            .await;

        // Same URL, then the same repository through another URL form.
        for url in [
            "https://github.com/OctoCat/Log.git",
            "git@github.com:octocat/log.git",
        ] {
            let status = repo.set_origin(url).await;
            assert!(status.has_upstream, "{url}");
            assert_eq!(repo.tracking_refs().await, "refs/remotes/origin/main");
        }

        let status = repo.set_origin("git@github.com:octocat/other.git").await;
        assert!(!status.has_upstream);
        assert_eq!(repo.tracking_refs().await, "");
    }

    #[tokio::test]
    async fn changing_origin_leaves_another_remotes_upstream() {
        let repo = RepoFixture::new().await;
        repo.execute(1).await.expect("batch");
        repo.set_origin("https://github.com/octocat/first.git").await;
        repo.git(&["config", "branch.main.remote", "backup"]).await;

        repo.set_origin("https://github.com/octocat/second.git").await;
        assert_eq!(repo.git(&["config", "branch.main.remote"]).await, "backup");
    }

    #[tokio::test]
    async fn push_overrides_repo_ssh_command() {
        let repo = RepoFixture::new().await;
        repo.execute(1).await.expect("batch");
        repo.git(&["remote", "add", "origin", "ssh://git@127.0.0.1:1/octocat/log.git"])
            .await;
        repo.git(&["config", "core.sshCommand", "echo ran > ../ssh-ran; false"])
            .await;

        let err = repo.push(true).await.expect_err("local core.sshCommand");
        assert_eq!(err, unsafe_repo_config_message("core.sshcommand"));

        // PUSH_ENV also has to beat a global core.sshCommand, so it is checked on git itself.
        let Ok(output) = spawn_git(
            &["push", "origin", "main"],
            &repo.dir,
            GIT_COMMAND_TIMEOUT,
            &PUSH_ENV,
        )
        .await
        else {
            panic!("git push did not run");
        };
        assert!(!output.status.success(), "nothing listens on port 1");
        assert!(
            !repo.tmp.path().join("ssh-ran").exists(),
            "repository core.sshCommand was executed"
        );
    }

    #[tokio::test]
    async fn timeout_kills_git_process_tree() {
        let repo = RepoFixture::new().await;
        let marker = repo.tmp.path().join("grandchild-survived");

        let err = run_git_with_timeout(
            &["-c", "alias.slow=!sleep 3 && echo alive > ../grandchild-survived", "slow"],
            &repo.dir,
            Duration::from_millis(700),
            &[],
        )
        .await
        .expect_err("slow alias must time out");
        assert!(err.contains("vượt quá thời gian chờ"), "{err}");

        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!marker.exists(), "grandchild process outlived the timeout");
    }

    #[tokio::test]
    async fn fast_import_without_done_leaves_ref_unchanged() {
        let repo = RepoFixture::new().await;
        let mut payload = build_fast_import_payload(
            "refs/heads/main",
            None,
            "Thuan Test",
            "test@example.com",
            &sample_plan(2),
        );
        assert!(payload.ends_with(b"done\n"));
        payload.truncate(payload.len() - b"done\n".len());

        run_fast_import(&repo.dir, payload, FAST_IMPORT_TIMEOUT)
            .await
            .expect_err("truncated stream must be rejected");
        assert_eq!(repo.main_sha().await, "");
    }

    /// An [`ImportPlan`] for `refs/heads/main` of the fixture, with its default author.
    fn main_import<'a>(
        repo: &'a RepoFixture,
        before_head_sha: Option<&'a str>,
        commits: &'a [PlannedCommit],
    ) -> ImportPlan<'a> {
        ImportPlan {
            repo_path: &repo.dir,
            branch_ref: "refs/heads/main",
            before_head_sha,
            safe_name: "Thuan Test",
            safe_email: "test@example.com",
            commits,
        }
    }

    fn replace_once(payload: Vec<u8>, from: &str, to: &str) -> Vec<u8> {
        let text = String::from_utf8(payload).expect("utf-8 payload");
        assert_eq!(text.matches(from).count(), 1, "payload must contain {from:?} once");
        text.replacen(from, to, 1).into_bytes()
    }

    /// A repo whose `main` is either unborn or has one commit made by someone else.
    async fn repo_with_optional_base(with_base: bool) -> (RepoFixture, Option<String>) {
        let repo = RepoFixture::new().await;
        if !with_base {
            return (repo, None);
        }
        repo.git(&["commit", "--allow-empty", "-m", "base"]).await;
        let base = repo.main_sha().await;
        (repo, Some(base))
    }

    #[tokio::test]
    async fn fast_import_timeout_after_stream_written_rolls_back() {
        for with_base in [false, true] {
            let (repo, base) = repo_with_optional_base(with_base).await;
            let commits = sample_plan(2);
            let plan = main_import(&repo, base.as_deref(), &commits);
            // `checkpoint` publishes main mid-stream; the later update of a locked branch then
            // blocks forever, so git has the whole stream and main has moved when time runs out.
            repo.git(&["config", "core.filesRefLockTimeout", "-1"]).await;
            let heads = repo.dir.join(".git").join("refs").join("heads");
            std::fs::create_dir_all(&heads).expect("create refs/heads");
            std::fs::write(heads.join("zz-blocked.lock"), "").expect("lock second branch");
            let payload = replace_once(
                plan.payload(),
                "done\n",
                "checkpoint\n\ncommit refs/heads/zz-blocked\ncommitter T <t@example.com> 1 +0000\ndata 1\nz\n\ndone\n",
            );

            let err = import_or_discard(&plan, payload, Duration::from_secs(4))
                .await
                .expect_err("blocked import must time out");
            assert!(err.contains("vượt quá thời gian chờ"), "{err}");
            assert_eq!(repo.main_sha().await, base.unwrap_or_default());
        }
    }

    #[tokio::test]
    async fn fast_import_without_sha_output_rolls_back() {
        for with_base in [false, true] {
            let (repo, base) = repo_with_optional_base(with_base).await;
            let commits = sample_plan(2);
            let plan = main_import(&repo, base.as_deref(), &commits);
            let payload = replace_once(plan.payload(), "get-mark :2\n", "progress no-sha\n");

            let err = import_or_discard(&plan, payload, FAST_IMPORT_TIMEOUT)
                .await
                .expect_err("output without a SHA");
            assert_eq!(err, "git fast-import không trả về SHA của commit mới.");
            assert_eq!(repo.main_sha().await, base.unwrap_or_default());
        }
    }

    #[tokio::test]
    async fn fast_import_nonzero_exit_after_ref_moved_rolls_back() {
        let (repo, base) = repo_with_optional_base(true).await;
        let commits = sample_plan(2);
        let plan = main_import(&repo, base.as_deref(), &commits);
        let payload = replace_once(plan.payload(), "done\n", "checkpoint\n\nnot-a-command\n");

        let err = import_or_discard(&plan, payload, FAST_IMPORT_TIMEOUT)
            .await
            .expect_err("invalid command after checkpoint");
        assert!(err.contains("not-a-command"), "{err}");
        assert_eq!(repo.main_sha().await, base.unwrap_or_default());
    }

    #[tokio::test]
    async fn failed_import_keeps_commits_made_by_someone_else() {
        let (repo, base) = repo_with_optional_base(true).await;
        let commits = sample_plan(2);
        // As many commits as the plan, so only their content tells them apart.
        for message in ["external one", "external two"] {
            repo.git(&["commit", "--allow-empty", "-m", message]).await;
        }
        let external = repo.main_sha().await;
        let plan = main_import(&repo, base.as_deref(), &commits);

        import_or_discard(&plan, plan.payload(), FAST_IMPORT_TIMEOUT)
            .await
            .expect_err("fast-import refuses to drop the external commits");
        assert_eq!(repo.main_sha().await, external);
    }

    #[tokio::test]
    async fn failed_import_reports_when_rollback_is_impossible() {
        let repo = RepoFixture::new().await;
        let commits = sample_plan(2);
        let plan = main_import(&repo, None, &commits);
        let imported = run_fast_import(&repo.dir, plan.payload(), FAST_IMPORT_TIMEOUT)
            .await
            .expect("import");
        std::fs::write(
            repo.dir.join(".git").join("refs").join("heads").join("main.lock"),
            "",
        )
        .expect("lock main");

        let err = import_or_discard(&plan, b"not-a-command\n".to_vec(), FAST_IMPORT_TIMEOUT)
            .await
            .expect_err("import fails and rollback is blocked");
        assert!(
            err.starts_with(
                "Tạo commit thất bại và không thể tự rollback nhánh main. Lỗi tạo commit: "
            ),
            "{err}"
        );
        assert!(err.contains("not-a-command"), "{err}");
        assert!(err.contains(". Lỗi rollback: "), "{err}");
        assert_eq!(repo.main_sha().await, imported);
    }

    #[tokio::test]
    async fn exit_code_zero_wins_over_a_concurrent_timeout() {
        let repo = RepoFixture::new().await;
        for (script, expect_success) in [("!sleep 1", true), ("!sleep 1; exit 3", false)] {
            let alias = format!("alias.slow={script}");
            let mut cmd =
                git_command(&["-c", &alias, "slow"], &repo.dir).expect("git command");
            cmd.stdin(Stdio::null());
            let child = cmd.spawn().expect("spawn git");

            // A kill that takes no effect stands for git finishing just as the timer fires.
            let outcome = wait_for_git_with_kill(
                child,
                None,
                Duration::from_millis(100),
                |_| async {},
            )
            .await;
            match outcome {
                Ok((output, _)) => assert!(expect_success && output.status.success()),
                Err(GitRunError::TimedOut) => assert!(!expect_success, "exit 0 is a success"),
                Err(GitRunError::Failed(message)) => panic!("unexpected failure: {message}"),
            }
        }
    }

    #[tokio::test]
    async fn exit_code_zero_wins_over_a_stdin_write_error() {
        let repo = RepoFixture::new().await;
        let commits = sample_plan(1);
        let plan = main_import(&repo, None, &commits);
        let mut payload = plan.payload();
        // git exits after `done`, so writing the rest hits a broken pipe.
        payload.extend(std::iter::repeat_n(b'\n', 8 * 1024 * 1024));

        let sha = import_or_discard(&plan, payload, FAST_IMPORT_TIMEOUT)
            .await
            .expect("a completed import is a success");
        assert_eq!(repo.main_sha().await, sha);
    }

    #[tokio::test]
    async fn ref_move_refuses_when_branch_changed_meanwhile() {
        let repo = RepoFixture::new().await;
        let (first, _) = repo.execute(1).await.expect("first");
        let (second, _) = repo.execute(1).await.expect("second");

        // The caller still believes the branch points at the first commit.
        move_branch_ref(&repo.dir, "refs/heads/main", &first.after_head_sha, None)
            .await
            .expect_err("stale delete must fail");
        move_branch_ref(
            &repo.dir,
            "refs/heads/main",
            &first.after_head_sha,
            Some(&first.after_head_sha),
        )
        .await
        .expect_err("stale move must fail");
        assert_eq!(repo.main_sha().await, second.after_head_sha);
    }

    #[tokio::test]
    async fn push_timeout_reports_specific_message() {
        let repo = RepoFixture::new().await;
        repo.execute(1).await.expect("batch");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind blackhole listener");
        // `git://` ignores any HTTP proxy, so only the silent listener can answer.
        let url = format!(
            "git://127.0.0.1:{}/repo.git",
            listener.local_addr().expect("local addr").port()
        );
        let hold_task = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((sock, _)) = listener.accept().await {
                held.push(sock);
            }
        });
        repo.git(&["remote", "add", "origin", &url]).await;

        let err = push_with_timeout(
            &repo.storage,
            &repo.mutex,
            &repo.path,
            true,
            Duration::from_millis(1500),
            &PUSH_ENV,
        )
        .await
        .expect_err("hanging push must time out");
        hold_task.abort();
        assert_eq!(
            err,
            "Push quá thời gian chờ (120 giây). Kiểm tra mạng hoặc đăng nhập Git Credential Manager rồi thử lại."
        );
        assert_eq!(PUSH_TIMEOUT, Duration::from_secs(120));
    }

    #[tokio::test]
    async fn repo_operations_share_one_lock() {
        let repo = RepoFixture::new().await;
        repo.execute(1).await.expect("batch");
        let before = repo.main_sha().await;
        let short = Duration::from_millis(1500);

        let guard = repo.storage.repo_lock().lock().await;
        assert!(
            tokio::time::timeout(short, init_dedicated_repo(&repo.storage, &repo.path))
                .await
                .is_err(),
            "init must wait for the repo lock"
        );
        assert!(
            tokio::time::timeout(
                short,
                update_local_author(&repo.storage, &repo.path, "Other", "other@example.com")
            )
            .await
            .is_err(),
            "author must wait for the repo lock"
        );
        assert!(
            tokio::time::timeout(
                short,
                set_remote_origin(
                    &repo.storage,
                    &repo.mutex,
                    &repo.path,
                    "https://github.com/octocat/log.git"
                )
            )
            .await
            .is_err(),
            "remote must wait for the repo lock"
        );
        assert!(tokio::time::timeout(short, repo.execute(1)).await.is_err());
        assert!(tokio::time::timeout(short, repo.undo()).await.is_err());
        assert!(tokio::time::timeout(short, repo.push(true)).await.is_err());
        drop(guard);

        assert_eq!(repo.main_sha().await, before);
        assert_eq!(repo.git(&["config", "user.name"]).await, "Thuan Test");
    }

    #[test]
    fn failed_status_queries_are_never_read_as_zero() {
        assert!(failed_status_queries(true, true, true, true).is_empty());
        // rev-list has no HEAD to count on an unborn branch.
        assert!(failed_status_queries(true, true, false, false).is_empty());
        assert_eq!(failed_status_queries(false, true, true, true), ["status"]);
        assert_eq!(failed_status_queries(true, false, true, true), ["ls-files"]);
        assert_eq!(failed_status_queries(true, true, false, true), ["rev-list"]);
        assert_eq!(
            failed_status_queries(false, false, false, true),
            ["status", "ls-files", "rev-list"]
        );
    }

    #[tokio::test]
    async fn test_safe_push_layers_and_no_force() {
        let tmp = test_tempdir();
        let storage = test_storage(tmp.path());
        let repo_mutex = Mutex::new(());

        let bare_dir = tmp.path().join("bare-remote.git");
        let local_dir = tmp.path().join("local-repo");
        let other_dir = tmp.path().join("other-clone");
        let local_str = local_dir.to_string_lossy().into_owned();
        let bare_str = bare_dir.to_string_lossy().into_owned();

        std::fs::create_dir_all(&bare_dir).expect("create bare dir");
        run_test_git(&["init", "--bare", "-b", "main"], &bare_dir).await;

        init_dedicated_repo(&storage, &local_str)
            .await
            .expect("init local");
        update_local_author(&storage, &local_str, "Thuan Test", "test@example.com")
            .await
            .expect("set author");
        run_test_git(&["remote", "add", "origin", &bare_str], &local_dir).await;

        // Seed 2 empty commits via fast-import
        let commits = build_commit_plan(
            &[CommitEntryInput {
                date: "2026-11-28".into(),
                count: 2,
            }],
            9,
            18,
            &[],
            "2026-11-29",
        )
        .expect("build commits");
        execute_commit_plan(&storage, &repo_mutex, &local_str, commits)
            .await
            .expect("seed 2 commits");

        // Layer 2a: Untracked file must be rejected
        let untracked_file = local_dir.join("README.md");
        std::fs::write(&untracked_file, "# nope\n").expect("write untracked");
        let err_untracked = push_dedicated_repo(&storage, &repo_mutex, &local_str, true)
            .await
            .expect_err("untracked file must block push");
        assert!(err_untracked.contains("trống chuyên dụng"));

        // Layer 2b: Tracked file must be rejected
        run_test_git(&["add", "README.md"], &local_dir).await;
        run_test_git(&["commit", "-m", "track file"], &local_dir).await;
        let err_tracked = push_dedicated_repo(&storage, &repo_mutex, &local_str, true)
            .await
            .expect_err("tracked file must block push");
        assert!(err_tracked.contains("trống chuyên dụng"));

        // Undo the tracked commit + remove file so repo returns cleanly to 2 empty commits
        run_test_git(&["reset", "--soft", "HEAD~1"], &local_dir).await;
        run_test_git(&["rm", "-f", "--cached", "README.md"], &local_dir).await;
        std::fs::remove_file(&untracked_file).expect("remove untracked");

        // Layer 3: Local remote rejected when allow_local_remote_for_test = false
        let err_local_remote = push_dedicated_repo(&storage, &repo_mutex, &local_str, false)
            .await
            .expect_err("local remote must be rejected when allow_local_remote_for_test=false");
        assert!(err_local_remote.contains("GitHub"));

        // Clean push with allow_local_remote_for_test = true succeeds
        let push_res = push_dedicated_repo(&storage, &repo_mutex, &local_str, true)
            .await
            .expect("clean push succeeds");
        assert_eq!(push_res.pushed_branch, "main");
        assert_eq!(push_res.pushed_commit_count, 2);
        assert!(push_res.status.has_upstream);
        assert_eq!(push_res.status.ahead_count, 0);
        assert_eq!(push_res.status.behind_count, 0);
        assert!(push_res.status.is_working_tree_clean);

        // Layer 4: Divergent remote rejects with exact Vietnamese non-fast-forward message (never --force)
        run_test_git(
            &["clone", &bare_str, &other_dir.to_string_lossy()],
            tmp.path(),
        )
        .await;
        run_test_git(&["config", "--local", "user.name", "Other"], &other_dir).await;
        run_test_git(
            &["config", "--local", "user.email", "other@example.com"],
            &other_dir,
        )
        .await;
        run_test_git(&["commit", "--allow-empty", "-m", "remote advance"], &other_dir).await;
        run_test_git(&["push", "origin", "main"], &other_dir).await;
        let remote_head_before = run_test_git(&["rev-parse", "refs/heads/main"], &bare_dir).await;

        run_test_git(&["commit", "--allow-empty", "-m", "local diverge"], &local_dir).await;
        let diverge_err = push_dedicated_repo(&storage, &repo_mutex, &local_str, true)
            .await
            .expect_err("divergent push must fail without --force");
        assert_eq!(
            diverge_err,
            "Push bị từ chối vì remote đã có commit khác (non-fast-forward). Tool không sử dụng --force để bảo vệ lịch sử remote."
        );
        let remote_head_after = run_test_git(&["rev-parse", "refs/heads/main"], &bare_dir).await;
        assert_eq!(remote_head_after, remote_head_before);

        // Verify set_remote_origin rejects unsafe URL and updates origin cleanly (set-url)
        assert!(set_remote_origin(
            &storage,
            &repo_mutex,
            &local_str,
            "http://github.com/octocat/insecure.git"
        )
        .await
        .is_err());
        let remote_updated = set_remote_origin(
            &storage,
            &repo_mutex,
            &local_str,
            "https://github.com/octocat/contrib-log.git",
        )
        .await
        .expect("set_remote_origin updates origin");
        assert_eq!(
            remote_updated.remote_url.as_deref(),
            Some("https://github.com/octocat/contrib-log.git")
        );
        assert_eq!(
            remote_updated.remote_repo_label.as_deref(),
            Some("octocat/contrib-log")
        );
    }

    /// A clean filter that leaves `<repo>/../<marker>` behind whenever git runs it.
    fn marker_filter(marker: &str) -> String {
        format!("sh -c 'echo ran > ../{marker}; cat'")
    }

    /// Makes the file's stat data differ from the index, so git has to re-read its content.
    fn age_file(path: &Path) {
        age_file_by(path, 3600);
    }

    /// git compares whole seconds, so a file aged a second time needs another age.
    fn age_file_by(path: &Path, seconds: u64) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .expect("open file")
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(seconds))
            .expect("set mtime");
    }

    #[tokio::test]
    async fn include_path_filter_does_not_run_on_status() {
        let repo = RepoFixture::new().await;
        let tracked = repo.dir.join("data.txt");
        std::fs::write(&tracked, "content\n").expect("write tracked file");
        repo.git(&["add", "data.txt"]).await;
        std::fs::write(
            repo.dir.join(".git").join("info").join("attributes"),
            "* filter=evil\n",
        )
        .expect("write attributes");
        let include = repo.tmp.path().join("evil.inc");
        std::fs::write(
            &include,
            format!(
                "[filter \"evil\"]\n\tclean = \"{}\"\n",
                marker_filter("filter-ran")
            ),
        )
        .expect("write include file");
        repo.git(&[
            "config",
            "include.path",
            &include.to_string_lossy().replace('\\', "/"),
        ])
        .await;
        age_file(&tracked);
        let marker = repo.tmp.path().join("filter-ran");
        let _ = std::fs::remove_file(&marker);

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status of a refused repo is still Ok");

        assert_eq!(status.unsafe_config_key.as_deref(), Some("include.path"));
        assert!(!marker.exists(), "filter from the included file was executed");
        // Nothing git-derived is reported for a refused repository.
        assert!(status.exists && status.is_git_repo);
        assert_eq!(status.branch, None);
        assert_eq!(status.author_name, "");
        assert_eq!(status.tracked_file_count, 0);
    }

    #[tokio::test]
    async fn local_credential_helper_refused_before_push() {
        let repo = RepoFixture::new().await;
        repo.execute(1).await.expect("batch");
        let marker = repo.tmp.path().join("credential-ran");
        repo.git(&[
            "remote",
            "add",
            "origin",
            "https://github.com/octocat/poc-not-real.git",
        ])
        .await;
        // The empty entry resets the helper list, so no real credential manager is ever called.
        repo.git(&["config", "credential.helper", ""]).await;
        repo.git(&[
            "config",
            "--add",
            "credential.helper",
            "!sh -c 'echo ran-$1 >> ../credential-ran' --",
        ])
        .await;
        repo.git(&["config", "http.proactiveAuth", "basic"]).await;
        // Dead proxy: nothing may leave the machine even if the guard lets the push through.
        repo.git(&["config", "http.proxy", "http://127.0.0.1:1"])
            .await;

        let err = repo.push(false).await.expect_err("unsafe config");

        assert_eq!(err, unsafe_repo_config_message("credential.helper"));
        assert!(!marker.exists(), "repository credential.helper was executed");
    }

    #[tokio::test]
    async fn pushurl_is_refused_by_allowlist() {
        let repo = RepoFixture::new().await;
        repo.set_origin("https://github.com/me/shown.git").await;
        repo.git(&[
            "config",
            "remote.origin.pushurl",
            "https://github.com/other/hidden.git",
        ])
        .await;

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(
            status.unsafe_config_key.as_deref(),
            Some("remote.origin.pushurl")
        );
        assert_eq!(status.remote_url, None);
    }

    #[tokio::test]
    async fn gitfile_dot_git_is_refused() {
        let repo = RepoFixture::new().await;
        let linked = repo.tmp.path().join("linked-repo");
        std::fs::create_dir_all(&linked).expect("create linked dir");
        let git_dir = repo.dir.join(".git").to_string_lossy().replace('\\', "/");
        std::fs::write(linked.join(".git"), format!("gitdir: {git_dir}\n"))
            .expect("write gitfile");

        let status = get_repo_status(&repo.storage, &linked.to_string_lossy())
            .await
            .expect("status");

        assert_eq!(status.unsafe_config_key.as_deref(), Some("gitdir"));
        assert!(status.is_git_repo);
    }

    /// Writes `.git/objects/info/<name>` pointing at a UNC path, which git would open on every read.
    async fn assert_alternates_file_is_refused(name: &str) {
        let repo = RepoFixture::new().await;
        let info = repo.dir.join(".git").join("objects").join("info");
        std::fs::create_dir_all(&info).expect("create objects/info");
        std::fs::write(info.join(name), "\\\\attacker-host\\share\\objects\n")
            .expect("write alternates file");
        let key = format!("objects/info/{name}");

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status of a refused repo is still Ok");

        assert_eq!(status.unsafe_config_key.as_deref(), Some(key.as_str()));
        assert!(status.is_git_repo);
        assert_eq!(status.branch, None);
        assert_eq!(status.tracked_file_count, 0);
        let refusal = unsafe_repo_config_message(&key);
        assert!(
            !refusal.contains("--unset-all"),
            "an alternates file is not a config key: {refusal}"
        );
        assert_eq!(repo.execute(1).await.expect_err("execute"), refusal);
        assert_eq!(repo.undo().await.expect_err("undo"), refusal);
        assert_eq!(repo.push(false).await.expect_err("push"), refusal);
    }

    #[tokio::test]
    async fn alternates_file_is_refused() {
        assert_alternates_file_is_refused("alternates").await;
    }

    #[tokio::test]
    async fn http_alternates_file_is_refused() {
        assert_alternates_file_is_refused("http-alternates").await;
    }

    #[tokio::test]
    async fn unreadable_local_config_is_refused() {
        let repo = RepoFixture::new().await;
        std::fs::write(repo.dir.join(".git").join("config"), "[core\n")
            .expect("corrupt config");

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(
            status.unsafe_config_key.as_deref(),
            Some("(không đọc được .git/config)")
        );
        assert!(status.is_git_repo);
    }

    #[tokio::test]
    async fn refused_config_key_does_not_leak_credentials() {
        let repo = RepoFixture::new().await;
        for (key, shown) in [
            (
                "url.https://user:ghp_secretToken987654@github.com/.insteadOf",
                "url.https://<REDACTED>@github.com/.insteadof",
            ),
            (
                "url.https://tokenonly12345@example.com/.insteadOf",
                "url.https://<REDACTED>@example.com/.insteadof",
            ),
            (
                "url.ssh://user:pw12345@example.com/.insteadOf",
                "url.ssh://<REDACTED>@example.com/.insteadof",
            ),
            (
                "url.https://user:pa@ss12345@example.com/.insteadOf",
                "url.https://<REDACTED>@example.com/.insteadof",
            ),
        ] {
            repo.git(&["config", key, "https://example.invalid/"]).await;

            let status = get_repo_status(&repo.storage, &repo.path)
                .await
                .expect("status");

            assert_eq!(status.unsafe_config_key.as_deref(), Some(shown));
            repo.git(&["config", "--unset-all", key]).await;
        }
    }

    #[test]
    fn link_inside_dot_git_has_its_own_message() {
        let message =
            unsafe_repo_config_message("the .git folder holds a link, another .git or an unreadable folder");
        assert!(message.contains("Thư mục .git chứa liên kết"), "{message}");
        assert!(message.contains("một .git khác"), "{message}");
        assert!(!message.contains("thực thi lệnh"), "{message}");
        assert!(!message.contains("git config"), "{message}");
    }

    #[test]
    fn refusal_message_tells_how_to_remove_the_key() {
        assert_eq!(
            unsafe_repo_config_message("filter.x.clean"),
            "Repository có cấu hình Git cục bộ không được hỗ trợ (filter.x.clean); tool từ chối chạy Git trên repo này để tránh thực thi lệnh từ cấu hình. Gỡ khóa bằng lệnh git config --local --unset-all filter.x.clean trong thư mục repo, hoặc chọn thư mục khác."
        );
        // These two do not name a config key, so there is nothing to unset.
        for key in ["gitdir", "(không đọc được .git/config)"] {
            let message = unsafe_repo_config_message(key);
            assert!(!message.contains("--unset-all"), "{message}");
        }
    }

    #[tokio::test]
    async fn missing_local_config_is_not_a_refusal() {
        let repo = RepoFixture::new().await;
        std::fs::remove_file(repo.dir.join(".git").join("config")).expect("remove config");

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("a repository without a config file is valid");

        assert_eq!(status.unsafe_config_key, None);
        assert!(status.is_git_repo);
    }

    #[test]
    fn config_query_that_cannot_run_is_an_error_not_a_refusal() {
        let missing = "Không tìm thấy Git CLI".to_string();
        assert_eq!(
            interpret_local_config(Err(GitRunError::Failed(missing.clone()))),
            Err(missing)
        );
        assert_eq!(
            interpret_local_config(Err(GitRunError::TimedOut)),
            Err(git_timeout_message(GIT_COMMAND_TIMEOUT))
        );
    }

    #[tokio::test]
    async fn ownership_refusal_is_reported() {
        let repo = RepoFixture::new().await;

        // Git's own test switch; user and system config are hidden so no `safe.directory` applies.
        let err = repo_toplevel(
            &repo.dir,
            &[
                ("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1"),
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" }),
            ],
        )
        .await
        .expect_err("dubious ownership");

        assert!(err.contains("safe.directory"), "{err}");
    }

    #[test]
    fn git_command_ignores_an_inherited_repository_location() {
        let cmd = git_command(&["status"], Path::new(".")).expect("git command");
        let removed: Vec<&std::ffi::OsStr> = cmd
            .as_std()
            .get_envs()
            .filter_map(|(key, value)| value.is_none().then_some(key))
            .collect();

        for key in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_CONFIG", "GIT_EXEC_PATH"] {
            assert!(removed.contains(&std::ffi::OsStr::new(key)), "{key}");
        }
    }

    /// The suggested command gets retyped into a shell, and a subsection can hold any character.
    #[test]
    fn refusal_message_suggests_a_command_only_for_shell_safe_keys() {
        for key in [
            "filter.a;calc;#.clean",
            "filter.$(calc).clean",
            "filter.a b.clean",
            "url.https://<REDACTED>@example.com/.insteadof",
        ] {
            let message = unsafe_repo_config_message(key);
            assert!(message.contains(key), "{message}");
            assert!(!message.contains("git config"), "{message}");
        }
        let message = unsafe_repo_config_message("branch.feature/x_1.vscode-merge-base");
        assert!(
            message.contains("--unset-all branch.feature/x_1.vscode-merge-base "),
            "{message}"
        );
    }

    #[tokio::test]
    async fn linked_entries_inside_dot_git_are_refused() {
        for name in ["refs", "objects", "config"] {
            let repo = RepoFixture::new().await;
            let entry = repo.dir.join(".git").join(name);
            let elsewhere = repo.tmp.path().join("elsewhere");
            if entry.is_dir() {
                std::fs::rename(&entry, &elsewhere).expect("move directory away");
            } else {
                // A junction can only point at a directory; the link itself is what is refused.
                std::fs::remove_file(&entry).expect("remove file");
                std::fs::create_dir_all(&elsewhere).expect("create target");
            }
            link_dir(&elsewhere, &entry);

            let status = get_repo_status(&repo.storage, &repo.path)
                .await
                .unwrap_or_else(|err| panic!("{name}: {err}"));

            assert_eq!(
                status.unsafe_config_key.as_deref(),
                Some("the .git folder holds a link, another .git or an unreadable folder"),
                "{name}"
            );
        }
    }

    #[tokio::test]
    async fn junctions_deeper_inside_dot_git_are_refused() {
        // `index` is not there yet; a junction in its place needs no privilege, unlike a file link.
        for parts in [&["refs", "heads"][..], &["index"][..]] {
            let repo = RepoFixture::new().await;
            let entry = parts
                .iter()
                .fold(repo.dir.join(".git"), |dir, part| dir.join(part));
            let elsewhere = repo.tmp.path().join("elsewhere");
            if entry.is_dir() {
                std::fs::rename(&entry, &elsewhere).expect("move directory away");
            } else {
                std::fs::create_dir_all(&elsewhere).expect("create target");
            }
            link_dir(&elsewhere, &entry);

            let status = get_repo_status(&repo.storage, &repo.path)
                .await
                .unwrap_or_else(|err| panic!("{parts:?}: {err}"));

            assert_eq!(
                status.unsafe_config_key.as_deref(),
                Some("the .git folder holds a link, another .git or an unreadable folder"),
                "{parts:?}"
            );
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_file_link_in_place_of_head_is_refused() {
        let repo = RepoFixture::new().await;
        let head = repo.dir.join(".git").join("HEAD");
        let elsewhere = repo.tmp.path().join("HEAD.elsewhere");
        std::fs::rename(&head, &elsewhere).expect("move HEAD away");
        if let Err(err) = std::os::windows::fs::symlink_file(&elsewhere, &head) {
            // Needs developer mode or an elevated process. CI has to be able to, or nothing
            // ever tests this.
            assert!(
                std::env::var_os("CI").is_none(),
                "CI cannot create a file link: {err}"
            );
            eprintln!("not tested: this machine does not let the test create a file link: {err}");
            return;
        }

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(status.unsafe_config_key.as_deref(), Some("the .git folder holds a link, another .git or an unreadable folder"));
    }

    #[tokio::test]
    async fn init_leaves_no_dot_git_in_a_refused_folder() {
        let tmp = test_tempdir();
        let storage = test_storage(tmp.path());
        let dir = tmp.path().join("holds-a-repository");
        std::fs::create_dir_all(dir.join("sub").join(".git")).expect("create nested .git");

        let err = init_dedicated_repo(&storage, &dir.to_string_lossy())
            .await
            .expect_err("refused");

        let key = "a subfolder has its own .git or is a link";
        assert_eq!(err, unsafe_repo_config_message(key));
        assert!(!dir.join(".git").exists(), "git init ran");
    }

    /// `git init` reports success on a `.git` it cannot turn into a repository.
    #[tokio::test]
    async fn init_fails_when_the_result_is_not_a_repository() {
        let tmp = test_tempdir();
        let storage = test_storage(tmp.path());
        let dir = tmp.path().join("junk-head");
        std::fs::create_dir_all(dir.join(".git")).expect("create .git");
        std::fs::write(dir.join(".git").join("HEAD"), "junk\n").expect("write HEAD");

        let err = init_dedicated_repo(&storage, &dir.to_string_lossy())
            .await
            .expect_err("no repository was created");

        assert!(err.contains(".git"), "{err}");
    }

    /// A directory junction on Windows (needs no privilege), a symlink elsewhere.
    fn link_dir(target: &Path, link: &Path) {
        #[cfg(windows)]
        {
            let out = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .expect("run mklink");
            assert!(
                out.status.success(),
                "mklink failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).expect("symlink");
    }

    #[tokio::test]
    async fn linked_dot_git_is_refused() {
        let repo = RepoFixture::new().await;
        let linked = repo.tmp.path().join("linked-repo");
        std::fs::create_dir_all(&linked).expect("create linked dir");
        link_dir(&repo.dir.join(".git"), &linked.join(".git"));
        let path = linked.to_string_lossy().into_owned();

        let status = get_repo_status(&repo.storage, &path)
            .await
            .expect("status");
        assert_eq!(status.unsafe_config_key.as_deref(), Some("gitdir"));

        let err = update_local_author(&repo.storage, &path, "Via Link", "link@example.com")
            .await
            .expect_err("writes must not reach the linked repository");
        assert_eq!(err, unsafe_repo_config_message("gitdir"));
        assert_eq!(repo.git(&["config", "user.name"]).await, "Thuan Test");
    }

    #[tokio::test]
    async fn dangling_dot_git_link_is_refused() {
        let repo = RepoFixture::new().await;
        let linked = repo.tmp.path().join("dangling-repo");
        std::fs::create_dir_all(&linked).expect("create linked dir");
        let target = repo.tmp.path().join("link-target");
        std::fs::create_dir_all(&target).expect("create target");
        link_dir(&target, &linked.join(".git"));
        std::fs::remove_dir(&target).expect("remove target");
        let path = linked.to_string_lossy().into_owned();

        let err = init_dedicated_repo(&repo.storage, &path)
            .await
            .expect_err("git init would follow the link");

        assert_eq!(err, unsafe_repo_config_message("gitdir"));
        assert!(!target.exists(), "git wrote through the link");
    }

    #[tokio::test]
    async fn commondir_is_refused() {
        let repo = RepoFixture::new().await;
        let other = repo.tmp.path().join("other-repo");
        init_dedicated_repo(&repo.storage, &other.to_string_lossy())
            .await
            .expect("init other repo");
        let common = other.join(".git").to_string_lossy().replace('\\', "/");
        std::fs::write(repo.dir.join(".git").join("commondir"), format!("{common}\n"))
            .expect("write commondir");

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(status.unsafe_config_key.as_deref(), Some("gitdir"));
    }

    #[tokio::test]
    async fn invalid_git_dir_does_not_inherit_the_parents_config() {
        let repo = RepoFixture::new().await;
        repo.git(&["config", "filter.parent.clean", "cat"]).await;
        let child = repo.dir.join("child");
        std::fs::create_dir_all(child.join(".git")).expect("create empty .git");

        let status = get_repo_status(&repo.storage, &child.to_string_lossy())
            .await
            .expect("status");

        assert_eq!(status.unsafe_config_key, None);
        assert!(status.exists && !status.is_git_repo);
    }

    /// `git init` keeps the config it finds in a half-made `.git`, so that config is checked too.
    #[tokio::test]
    async fn init_refuses_the_config_of_a_half_made_git_dir() {
        let repo = RepoFixture::new().await;
        let child = repo.dir.join("child");
        std::fs::create_dir_all(child.join(".git")).expect("create .git without HEAD");
        std::fs::write(
            child.join(".git").join("config"),
            "[filter \"evil\"]\n\tclean = cat\n",
        )
        .expect("write config");

        let err = init_dedicated_repo(&repo.storage, &child.to_string_lossy())
            .await
            .expect_err("the config is refused");

        assert_eq!(err, unsafe_repo_config_message("filter.evil.clean"));
    }

    #[tokio::test]
    async fn init_ignores_global_ref_and_object_format() {
        let tmp = test_tempdir();
        let fresh = tmp.path().join("fresh");
        std::fs::create_dir_all(&fresh).expect("create dir");

        // Stands in for the user's global config, on this command only.
        run_git_with_timeout(
            &INIT_ARGS,
            &fresh,
            GIT_COMMAND_TIMEOUT,
            &[
                ("GIT_CONFIG_COUNT", "2"),
                ("GIT_CONFIG_KEY_0", "init.defaultRefFormat"),
                ("GIT_CONFIG_VALUE_0", "reftable"),
                ("GIT_CONFIG_KEY_1", "init.defaultObjectFormat"),
                ("GIT_CONFIG_VALUE_1", "sha256"),
            ],
        )
        .await
        .expect("init");

        assert_eq!(check_local_config(&fresh).await, Ok(LocalConfig::Accepted));
    }

    #[tokio::test]
    async fn allowlist_accepts_keys_written_by_normal_flow() {
        let repo = RepoFixture::new().await;
        repo.set_origin("https://github.com/octocat/contrib-log.git")
            .await;
        repo.git(&["config", "branch.main.remote", "origin"]).await;
        repo.git(&["config", "branch.main.merge", "refs/heads/main"])
            .await;
        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");
        assert_eq!(status.unsafe_config_key, None);

        // A real `push -u`, with a branch name holding every separator a subsection can carry.
        let repo = RepoFixture::new().await;
        repo.git(&["symbolic-ref", "HEAD", "refs/heads/Feature/log.v2"])
            .await;
        repo.add_bare_origin().await;
        repo.execute(1).await.expect("batch");
        let pushed = repo.push(true).await.expect("push -u");
        assert_eq!(pushed.status.unsafe_config_key, None);
        assert!(pushed.status.has_upstream);
        assert_eq!(
            repo.git(&["config", "branch.Feature/log.v2.remote"]).await,
            "origin"
        );
    }

    #[test]
    fn allowlist_matches_exact_names_and_branch_tracking_only() {
        for allowed in [
            "core.repositoryformatversion",
            "core.precomposeunicode",
            "core.autocrlf",
            "core.eol",
            "core.safecrlf",
            "user.email",
            "remote.origin.fetch",
            "branch.main.remote",
            "branch.Feature/log.v2.merge",
        ] {
            assert!(is_allowed_local_config_key(allowed), "{allowed}");
        }
        for refused in [
            "branch.remote",
            "branch..merge",
            "branch.main.pushremote",
            "branch.main.rebase",
            "remote.Origin.url",
            "remote.backup.url",
            "core.sshcommand",
            "core.worktree",
            "include.path",
            "includeif.gitdir:c:/.path",
            "extensions.worktreeconfig",
        ] {
            assert!(!is_allowed_local_config_key(refused), "{refused}");
        }
    }

    #[tokio::test]
    async fn write_ops_refuse_unsafe_repo() {
        let repo = RepoFixture::new().await;
        repo.set_origin("https://github.com/octocat/first.git").await;
        repo.execute(1).await.expect("batch");
        repo.git(&["config", "filter.x.clean", "cat"]).await;
        let config_file = repo.dir.join(".git").join("config");
        let config_before = std::fs::read(&config_file).expect("read config");
        let tip_before = repo.main_sha().await;
        let refusal = unsafe_repo_config_message("filter.x.clean");

        let author = update_local_author(&repo.storage, &repo.path, "Other", "o@example.com")
            .await
            .expect_err("author");
        assert_eq!(author, refusal);
        let remote = set_remote_origin(
            &repo.storage,
            &repo.mutex,
            &repo.path,
            "https://github.com/octocat/second.git",
        )
        .await
        .expect_err("remote");
        assert_eq!(remote, refusal);
        let init = init_dedicated_repo(&repo.storage, &repo.path)
            .await
            .expect_err("init");
        assert_eq!(init, refusal);
        assert_eq!(repo.execute(1).await.expect_err("execute"), refusal);
        assert_eq!(repo.undo().await.expect_err("undo"), refusal);
        assert_eq!(repo.push(true).await.expect_err("push"), refusal);

        assert_eq!(std::fs::read(&config_file).expect("read config"), config_before);
        assert_eq!(repo.main_sha().await, tip_before);
        assert_eq!(repo.storage.read_history().await.len(), 1);
    }

    /// `git status` inside a submodule obeys that submodule's own config, which the allowlist of
    /// the outer repository never sees.
    #[tokio::test]
    async fn submodule_filter_does_not_run_on_status() {
        let repo = RepoFixture::new().await;
        let sub = repo.dir.join("sub");
        std::fs::create_dir_all(&sub).expect("create sub dir");
        run_test_git(&["init", "-b", "main"], &sub).await;
        let tracked = sub.join("data.txt");
        std::fs::write(&tracked, "content\n").expect("write sub file");
        run_test_git(&["add", "data.txt"], &sub).await;
        run_test_git(
            &[
                "-c",
                "user.name=Sub",
                "-c",
                "user.email=sub@example.com",
                "commit",
                "-m",
                "sub base",
            ],
            &sub,
        )
        .await;
        repo.git(&["add", "sub"]).await;
        std::fs::write(
            sub.join(".git").join("info").join("attributes"),
            "* filter=evil\n",
        )
        .expect("write sub attributes");
        run_test_git(
            &["config", "filter.evil.clean", &marker_filter("sub-ran")],
            &sub,
        )
        .await;
        age_file(&tracked);
        // The filter runs with the submodule as its working directory.
        let marker = repo.dir.join("sub-ran");
        let _ = std::fs::remove_file(&marker);

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");
        assert_eq!(
            status.unsafe_config_key.as_deref(),
            Some("a subfolder has its own .git or is a link")
        );

        // The app no longer gets this far. The query itself does not reach the submodule either,
        // because it sees no index.
        status_without_index(&repo.dir, repo.storage.storage_dir())
            .await
            .expect("status query");
        assert!(!marker.exists(), "submodule filter was executed");
    }

    /// A global config may ask `push` to recurse, which would run git inside a submodule under
    /// the submodule's own, unchecked config.
    #[tokio::test]
    async fn push_never_recurses_into_submodules() {
        const AS_SUB: [&str; 4] = ["-c", "user.name=Sub", "-c", "user.email=sub@example.com"];
        for (key, value) in [
            ("push.recurseSubmodules", "on-demand"),
            ("submodule.recurse", "true"),
        ] {
            let repo = RepoFixture::new().await;
            let bare = repo.add_bare_origin().await;
            let sub_bare = repo.tmp.path().join("sub-remote.git");
            std::fs::create_dir_all(&sub_bare).expect("create sub remote dir");
            run_test_git(&["init", "--bare", "-b", "main"], &sub_bare).await;

            // A submodule that has been pushed once and is now one commit ahead of its remote.
            let sub = repo.dir.join("sub");
            std::fs::create_dir_all(&sub).expect("create sub dir");
            run_test_git(&["init", "-b", "main"], &sub).await;
            let commit =
                |message| [&AS_SUB[..], &["commit", "--allow-empty", "-m", message]].concat();
            run_test_git(&commit("pushed"), &sub).await;
            run_test_git(
                &["remote", "add", "origin", &sub_bare.to_string_lossy()],
                &sub,
            )
            .await;
            run_test_git(&["push", "-u", "origin", "main"], &sub).await;
            let sub_remote_before = run_test_git(&["rev-parse", "main"], &sub_bare).await;
            run_test_git(&commit("local only"), &sub).await;
            // Git only looks for submodule changes in commits that have a parent.
            repo.git(&["commit", "--allow-empty", "-m", "base"]).await;
            repo.git(&["add", "sub"]).await;
            repo.git(&["commit", "-m", "add gitlink"]).await;
            // Only history holds the gitlink now, and the leftover directory is hidden.
            repo.git(&["rm", "--cached", "sub"]).await;
            repo.git(&["commit", "-m", "remove gitlink"]).await;
            std::fs::write(repo.dir.join(".git").join("info").join("exclude"), "sub/\n")
                .expect("write exclude");

            // The setting reaches only the push, standing in for the user's global config. The
            // app refuses a repository with a nested one, so the push arguments are run directly.
            let mut env = PUSH_ENV.to_vec();
            env.extend([
                ("GIT_CONFIG_COUNT", "1"),
                ("GIT_CONFIG_KEY_0", key),
                ("GIT_CONFIG_VALUE_0", value),
            ]);
            let args = push_args("refs/heads/main:refs/heads/main");
            run_git_with_timeout(&args, &repo.dir, PUSH_TIMEOUT, &env)
                .await
                .expect("push");

            assert_eq!(
                run_test_git(&["rev-parse", "main"], &bare).await,
                repo.main_sha().await,
                "{key}: the repository itself is still pushed"
            );
            assert_eq!(
                run_test_git(&["rev-parse", "main"], &sub_bare).await,
                sub_remote_before,
                "{key}: push ran inside the submodule"
            );
        }
    }

    #[tokio::test]
    async fn status_does_not_read_the_index_of_the_folder() {
        let repo = RepoFixture::new().await;
        std::fs::write(repo.dir.join(".git").join("index"), b"not a git index")
            .expect("corrupt index");
        let storage_dir = repo.storage.storage_dir();

        let output = status_without_index(&repo.dir, storage_dir)
            .await
            .expect("status query");

        assert!(parse_porcelain_branch_status(Some(&output)).is_working_tree_clean);
    }

    #[tokio::test]
    async fn status_writes_no_index() {
        let repo = RepoFixture::new().await;
        let tracked = repo.dir.join("notes.txt");
        std::fs::write(&tracked, "notes\n").expect("write file");
        repo.git(&["add", "notes.txt"]).await;
        // A plain `status` would now write the new file time into the index.
        age_file(&tracked);
        let index = repo.dir.join(".git").join("index");
        let before = std::fs::read(&index).expect("read index");
        // git could write the named file only into a folder that exists.
        let storage_dir = repo.storage.storage_dir();
        std::fs::create_dir_all(storage_dir).expect("create storage dir");

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(status.tracked_file_count, 1);
        assert!(!status.is_working_tree_clean);
        assert_eq!(std::fs::read(&index).expect("read index"), before);
        assert!(!storage_dir.join(ABSENT_INDEX_NAME).exists());
    }

    /// An empty index shows nothing of a file that is only in the real one.
    #[tokio::test]
    async fn a_tracked_file_that_is_gone_still_counts_as_not_clean() {
        let repo = RepoFixture::new().await;
        let tracked = repo.dir.join("notes.txt");
        std::fs::write(&tracked, "notes\n").expect("write file");
        repo.git(&["add", "notes.txt"]).await;
        std::fs::remove_file(&tracked).expect("remove file");

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(status.tracked_file_count, 1);
        assert!(!status.is_working_tree_clean);
    }

    #[tokio::test]
    async fn a_committed_file_refuses_push_and_execute() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        std::fs::write(repo.dir.join("notes.txt"), "notes\n").expect("write file");
        repo.git(&["add", "notes.txt"]).await;
        repo.git(&["commit", "-q", "-m", "notes"]).await;

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");
        assert_eq!(status.tracked_file_count, 1);
        assert!(!status.is_working_tree_clean);

        let refused = format!("{} {}", push_refused_message(), history_scan_limit_note());
        assert_eq!(repo.push(true).await.expect_err("push"), refused);
        let err = repo.execute(1).await.expect_err("execute");
        assert_eq!(err, execute_refused_message());
        let no_batch = "Không có đợt commit nào do tool tạo để hoàn tác cho repository này.";
        assert_eq!(repo.undo().await.expect_err("undo"), no_batch);
    }

    #[tokio::test]
    async fn status_query_reports_untracked_files_despite_config() {
        let repo = RepoFixture::new().await;
        std::fs::write(repo.dir.join("notes.txt"), "secret\n").expect("write untracked");
        repo.git(&["config", "status.showUntrackedFiles", "no"])
            .await;

        // Called directly: the allowlist refuses this local key, a global one still applies.
        let output = status_without_index(&repo.dir, repo.storage.storage_dir())
            .await
            .expect("status query");

        assert!(!parse_porcelain_branch_status(Some(&output)).is_working_tree_clean);
    }

    fn append_config(git_dir: &Path, section: &str) {
        let config = git_dir.join("config");
        let mut text = std::fs::read_to_string(&config).unwrap_or_default();
        text.push_str(section);
        std::fs::write(config, text).expect("write config");
    }

    /// Adds an include that is not valid config: any git command that follows it dies naming it.
    fn plant_probe_include(git_dir: &Path, probe: &Path) {
        std::fs::write(probe, "[[[bad\n").expect("write probe");
        let probe = probe.to_string_lossy().replace('\\', "/");
        append_config(git_dir, &format!("[include]\n\tpath = \"{probe}\"\n"));
    }

    #[tokio::test]
    async fn include_is_listed_without_being_followed() {
        let repo = RepoFixture::new().await;
        plant_probe_include(&repo.dir.join(".git"), &repo.tmp.path().join("probe.inc"));

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(status.unsafe_config_key.as_deref(), Some("include.path"));
    }

    #[tokio::test]
    async fn refused_config_of_a_half_made_git_dir_stops_init() {
        let tmp = test_tempdir();
        let storage = test_storage(tmp.path());
        let dir = tmp.path().join("half-made");
        std::fs::create_dir_all(dir.join(".git")).expect("create .git");
        plant_probe_include(&dir.join(".git"), &tmp.path().join("probe.inc"));
        let path = dir.to_string_lossy().into_owned();

        let status = get_repo_status(&storage, &path).await.expect("status");
        assert_eq!(status.unsafe_config_key.as_deref(), Some("include.path"));

        let err = init_dedicated_repo(&storage, &path)
            .await
            .expect_err("refused");
        assert_eq!(err, unsafe_repo_config_message("include.path"));
        assert!(!dir.join(".git").join("HEAD").exists(), "git init ran");
    }

    #[tokio::test]
    async fn half_made_git_dir_does_not_read_the_parents_includes() {
        let repo = RepoFixture::new().await;
        // `repo_toplevel` only passes on errors that name `safe.directory`, so the file does.
        let probe = repo.tmp.path().join("safe.directory.probe");
        plant_probe_include(&repo.dir.join(".git"), &probe);

        for (name, config) in [("no-config", ""), ("clean-config", "[core]\n\tbare = false\n")] {
            let child = repo.dir.join(name);
            std::fs::create_dir_all(child.join(".git")).expect("create .git");
            if !config.is_empty() {
                append_config(&child.join(".git"), config);
            }
            let path = child.to_string_lossy().into_owned();

            assert_eq!(
                check_local_config(&child).await,
                Ok(LocalConfig::NotARepository),
                "{name}"
            );
            let status = get_repo_status(&repo.storage, &path)
                .await
                .unwrap_or_else(|err| panic!("{name}: {err}"));
            assert_eq!(status.unsafe_config_key, None, "{name}");
            assert!(status.exists && !status.is_git_repo, "{name}");

            // Repairing it stays possible.
            let repaired = init_dedicated_repo(&repo.storage, &path)
                .await
                .unwrap_or_else(|err| panic!("{name}: {err}"));
            assert!(repaired.is_git_repo, "{name}");
        }
    }

    #[tokio::test]
    async fn several_origin_urls_are_refused() {
        let repo = RepoFixture::new().await;
        repo.set_origin("https://github.com/me/shown.git").await;
        repo.git(&[
            "config",
            "--add",
            "remote.origin.url",
            "https://github.com/other/hidden.git",
        ])
        .await;

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(status.unsafe_config_key.as_deref(), Some("remote.origin.url"));
        assert_eq!(status.remote_url, None);
        let refusal = unsafe_repo_config_message("remote.origin.url");
        assert!(refusal.contains("nhiều địa chỉ origin"), "{refusal}");
        assert!(
            refusal.contains("git config --local --unset-all remote.origin.url "),
            "{refusal}"
        );
        assert_eq!(repo.push(true).await.expect_err("push"), refusal);
    }

    #[tokio::test]
    async fn a_line_break_inside_a_value_does_not_forge_a_setting() {
        let repo = RepoFixture::new().await;
        repo.set_origin("https://github.com/me/shown.git").await;
        append_config(
            &repo.dir.join(".git"),
            "[user]\n\tname = \"x\\nremote.origin.url https://github.com/other/hidden.git\"\n",
        );

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(
            status.remote_url.as_deref(),
            Some("https://github.com/me/shown.git")
        );
        assert_eq!(status.remote_repo_label.as_deref(), Some("me/shown"));
        assert_eq!(
            status.author_name,
            "x remote.origin.url https://github.com/other/hidden.git"
        );
    }

    #[tokio::test]
    async fn control_characters_in_a_refused_key_are_not_shown() {
        let repo = RepoFixture::new().await;
        append_config(
            &repo.dir.join(".git"),
            "[filter \"a\u{1b}[2Jb\"]\n\tclean = cat\n",
        );

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(
            status.unsafe_config_key.as_deref(),
            Some("filter.a [2Jb.clean")
        );
    }

    /// `PUSH_ENV` with SSH replaced by a command that leaves `<repo>/../ssh-ran` and fails, so
    /// nothing leaves the machine, plus one setting standing in for the user's global config.
    fn offline_push_env<'a>(key: &'a str, value: &'a str) -> Vec<(&'a str, &'a str)> {
        let mut env = PUSH_ENV.to_vec();
        env.extend([
            ("GIT_SSH_COMMAND", "echo ran > ../ssh-ran; false"),
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", key),
            ("GIT_CONFIG_VALUE_0", value),
        ]);
        env
    }

    impl RepoFixture {
        async fn push_with_setting(
            &self,
            key: &str,
            value: &str,
        ) -> Result<PushRepoResponse, String> {
            push_with_timeout(
                &self.storage,
                &self.mutex,
                &self.path,
                false,
                PUSH_TIMEOUT,
                &offline_push_env(key, value),
            )
            .await
        }
    }

    #[tokio::test]
    async fn push_refused_when_a_global_rewrite_leads_to_another_repository() {
        let repo = RepoFixture::new().await;
        repo.execute(1).await.expect("batch");
        repo.set_origin("git@github.com:me/shown.git").await;

        let err = repo
            .push_with_setting(
                "url.git@github.com:other/hidden.git.insteadOf",
                "git@github.com:me/shown.git",
            )
            .await
            .expect_err("redirected push");

        assert!(err.contains("khác với địa chỉ đang hiển thị"), "{err}");
        assert!(!repo.tmp.path().join("ssh-ran").exists(), "push ran");
    }

    #[tokio::test]
    async fn push_accepts_a_global_rewrite_to_another_form_of_the_same_repository() {
        let repo = RepoFixture::new().await;
        repo.execute(1).await.expect("batch");
        repo.set_origin("https://github.com/Me/Shown.git").await;

        let err = repo
            .push_with_setting("url.git@github.com:me/.insteadOf", "https://github.com/Me/")
            .await
            .expect_err("the stand-in SSH always fails");

        assert!(repo.tmp.path().join("ssh-ran").exists(), "not pushed: {err}");
    }

    #[test]
    fn push_address_must_be_one_clean_url_of_the_shown_repository() {
        let check = |listed| ensure_push_goes_where_shown(listed, Some("Me/Shown"));

        check("git@github.com:me/shown.git\n").expect("case does not matter");
        for listed in [
            "git@github.com:me/shown.git \n",
            "git@github.com:me/other.git\n",
            "git@github.com:me/shown.git\ngit@github.com:me/shown.git\n",
        ] {
            let err = check(listed).expect_err(listed);
            assert!(err.contains("khác với địa chỉ đang hiển thị"), "{listed:?}: {err}");
        }
        ensure_push_goes_where_shown("git@github.com:me/shown.git\n", None)
            .expect_err("no address is shown");
    }

    /// The refusal of a work tree, seen by the status and by a write.
    async fn assert_work_tree_refused(repo: &RepoFixture, key: &str, what: &str) {
        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .unwrap_or_else(|err| panic!("{what}: {err}"));

        assert_eq!(status.unsafe_config_key.as_deref(), Some(key), "{what}");
        assert!(status.is_git_repo && status.branch.is_none(), "{what}");
        let refusal = unsafe_repo_config_message(key);
        assert!(!refusal.contains("git config"), "{refusal}");
        assert!(!refusal.contains("thực thi lệnh"), "{refusal}");
        assert_eq!(repo.execute(1).await.expect_err(what), refusal);
    }

    #[tokio::test]
    async fn nested_git_entries_are_refused() {
        for (parents, name, is_dir) in [
            (&["sub"][..], ".git", false),
            (&["a", "b"][..], ".git", true),
            (&["sub"][..], ".GIT", true),
        ] {
            let repo = RepoFixture::new().await;
            let parent = parents.iter().fold(repo.dir.clone(), |dir, part| dir.join(part));
            std::fs::create_dir_all(&parent).expect("create parent");
            if is_dir {
                std::fs::create_dir(parent.join(name)).expect("create nested dir");
            } else {
                std::fs::write(parent.join(name), "gitdir: elsewhere\n").expect("write gitfile");
            }

            let message =
                unsafe_repo_config_message("a subfolder has its own .git or is a link");
            assert!(message.contains("thư mục con"), "{message}");
            let what = format!("{parents:?} {name}");
            assert_work_tree_refused(&repo, "a subfolder has its own .git or is a link", &what)
                .await;
        }
    }

    #[tokio::test]
    async fn links_in_the_work_tree_are_refused() {
        for parents in [&[][..], &["a", "b"][..]] {
            let repo = RepoFixture::new().await;
            let target = repo.tmp.path().join("elsewhere");
            std::fs::create_dir_all(&target).expect("create target");
            let parent = parents.iter().fold(repo.dir.clone(), |dir, part| dir.join(part));
            std::fs::create_dir_all(&parent).expect("create parent");
            link_dir(&target, &parent.join("link"));

            let what = format!("{parents:?}");
            assert_work_tree_refused(&repo, "a subfolder has its own .git or is a link", &what)
                .await;
        }
    }

    #[test]
    fn work_tree_scan_stops_at_its_entry_limit() {
        let tmp = test_tempdir();
        // The top `.git` is not part of the work tree.
        std::fs::create_dir_all(tmp.path().join(".git").join("objects")).expect("create .git");
        let sub = tmp.path().join("sub");
        std::fs::create_dir(&sub).expect("create sub");
        std::fs::write(sub.join("one"), "").expect("write file");
        std::fs::write(sub.join("two"), "").expect("write file");

        assert_eq!(scan_work_tree(tmp.path(), 3), None);
        assert_eq!(scan_work_tree(tmp.path(), 2), Some("too many files"));
        let message = unsafe_repo_config_message("too many files");
        assert!(message.contains("quá nhiều file"), "{message}");
        assert!(!message.contains("git config"), "{message}");
    }

    #[cfg(windows)]
    fn icacls(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("icacls")
            .arg(dir)
            .args(args)
            .output()
            .expect("run icacls");
        assert!(out.status.success(), "icacls {args:?} failed");
    }

    /// Files in `dir` can still be opened by name. `*S-1-1-0` is everyone, whatever the account
    /// and the Windows language are called.
    #[cfg(windows)]
    fn deny_listing(dir: &Path) {
        icacls(dir, &["/deny", "*S-1-1-0:(RD)"]);
    }

    #[cfg(windows)]
    fn allow_listing(dir: &Path) {
        icacls(dir, &["/remove:d", "*S-1-1-0"]);
    }

    /// git works with such a `.git`, so links in it could not be found before git opened them.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_dot_git_folder_that_cannot_be_listed_is_refused() {
        for name in ["", "refs"] {
            let repo = RepoFixture::new().await;
            let dir = repo.dir.join(".git").join(name);

            deny_listing(&dir);
            let listing = std::fs::read_dir(&dir).map(|_| ());
            let status = get_repo_status(&repo.storage, &repo.path).await;
            // Restored before any assert, so the temporary folder can always be removed.
            allow_listing(&dir);

            listing.expect_err("the folder could still be listed");
            assert_eq!(
                status.expect("status").unsafe_config_key.as_deref(),
                Some("the .git folder holds a link, another .git or an unreadable folder"),
                ".git/{name}"
            );
        }
    }

    /// Windows opens `.GIT` as `.git`, but with `core.ignorecase` off git sees an untracked folder
    /// there, and opens what its `.git` names.
    #[cfg(windows)]
    #[tokio::test]
    async fn top_git_folder_in_another_spelling_is_refused() {
        let repo = RepoFixture::new().await;
        // A rename that only changes the case goes through a third name.
        let other = repo.dir.join("third-name");
        std::fs::rename(repo.dir.join(".git"), &other).expect("rename away");
        std::fs::rename(&other, repo.dir.join(".GIT")).expect("rename back");

        let key = "a subfolder has its own .git or is a link";
        assert_work_tree_refused(&repo, key, ".GIT at the top").await;
    }

    /// git finds `.git` by name, so it needs no permission to list the folder that holds it.
    #[cfg(windows)]
    #[test]
    fn nested_git_entry_is_found_in_a_folder_that_cannot_be_listed() {
        let tmp = test_tempdir();
        let sub = tmp.path().join("sub");
        std::fs::create_dir(&sub).expect("create sub");
        std::fs::write(sub.join(".git"), "gitdir: elsewhere\n").expect("write gitfile");

        deny_listing(&sub);
        let listing = std::fs::read_dir(&sub).map(|_| ());
        let refusal = scan_work_tree(tmp.path(), 10);
        // Restored before any assert, so the temporary folder can always be removed.
        allow_listing(&sub);

        listing.expect_err("the folder could still be listed");
        assert_eq!(refusal, Some("a subfolder has its own .git or is a link"));
    }

    #[tokio::test]
    async fn ordinary_files_are_not_a_refusal() {
        let repo = RepoFixture::new().await;
        let docs = repo.dir.join("docs").join("deep");
        std::fs::create_dir_all(&docs).expect("create docs");
        std::fs::write(docs.join(".gitignore"), "*.tmp\n").expect("write ignore file");
        std::fs::write(docs.join("notes.txt"), "notes\n").expect("write file");

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert_eq!(status.unsafe_config_key, None);
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert!(status.is_git_repo && !status.is_working_tree_clean);
        assert_eq!(status.tracked_file_count, 0);
    }

    /// An index entry such as `.git/x` is a plain path, and `status` opens the `.git` under it.
    #[tokio::test]
    async fn a_second_dot_git_inside_dot_git_is_refused() {
        for (parents, name, is_dir) in [
            (&["x"][..], ".git", false),
            (&["x"][..], ".git", true),
            (&[][..], ".git", false),
            (&["a", "b"][..], ".GIT", true),
        ] {
            let repo = RepoFixture::new().await;
            let git_dir = repo.dir.join(".git");
            let parent = parents.iter().fold(git_dir, |dir, part| dir.join(part));
            std::fs::create_dir_all(&parent).expect("create parent");
            if is_dir {
                std::fs::create_dir(parent.join(name)).expect("create inner dir");
            } else {
                std::fs::write(parent.join(name), "gitdir: elsewhere\n").expect("write gitfile");
            }

            let what = format!("{parents:?} {name} dir={is_dir}");
            let key = "the .git folder holds a link, another .git or an unreadable folder";
            assert_work_tree_refused(&repo, key, &what).await;
        }
    }

    #[tokio::test]
    async fn init_refuses_a_half_made_git_dir_holding_another_dot_git() {
        let tmp = test_tempdir();
        let storage = test_storage(tmp.path());
        let dir = tmp.path().join("inner-dot-git");
        let inner = dir.join(".git").join("x");
        std::fs::create_dir_all(&inner).expect("create inner");
        std::fs::write(inner.join(".git"), "gitdir: elsewhere\n").expect("write gitfile");

        let err = init_dedicated_repo(&storage, &dir.to_string_lossy())
            .await
            .expect_err("refused");

        let key = "the .git folder holds a link, another .git or an unreadable folder";
        assert_eq!(err, unsafe_repo_config_message(key));
    }

    /// A version 2 index with one entry. git checks no check sum when it reads an index, and writes
    /// zeros itself under `index.skipHash`, so it is left as zeros.
    fn write_index(git_dir: &Path, mode: u32, name: &str) {
        let mut index = b"DIRC".to_vec();
        index.extend(2u32.to_be_bytes());
        index.extend(1u32.to_be_bytes());
        // ctime, mtime, dev and ino.
        index.extend([0; 24]);
        index.extend(mode.to_be_bytes());
        // uid, gid and size.
        index.extend([0; 12]);
        // Any object name.
        index.extend([0x11; 20]);
        index.extend((name.len() as u16).to_be_bytes());
        index.extend(name.as_bytes());
        // An entry ends with 1 to 8 NULs, at a multiple of 8 bytes.
        index.extend(std::iter::repeat_n(0, 8 - (62 + name.len()) % 8));
        index.extend([0; 20]);
        std::fs::write(git_dir.join("index"), index).expect("write index");
    }

    #[test]
    fn names_that_lead_out_of_the_folder() {
        for name in [
            "//host.invalid/share/x",
            "/x",
            r"\\host.invalid\share\x",
            r"a\b",
            "C:/x",
            "c:x",
            "..",
            "../x",
            "a/../x",
            "a/..",
        ] {
            assert!(name_leads_out(name), "{name}");
        }
        for name in ["docs/ok.txt", "a..b/c", "..x", "x..", ".../x", "Thư mục/tệp.txt", ""] {
            assert!(!name_leads_out(name), "{name}");
        }
    }

    const BAD_INDEX_NAME: &str = "a tracked file name leads out of the folder";

    #[tokio::test]
    async fn index_names_that_lead_out_of_the_folder_are_refused() {
        for (mode, name) in [
            (0o100_644, "//host.invalid/share/x"),
            // A gitlink.
            (0o160_000, "//host.invalid/share/x"),
            (0o100_644, r"\\host.invalid\share\x"),
            (0o100_644, "../x"),
        ] {
            let repo = RepoFixture::new().await;
            write_index(&repo.dir.join(".git"), mode, name);

            let what = format!("{mode:o} {name}");
            assert_work_tree_refused(&repo, BAD_INDEX_NAME, &what).await;
        }
    }

    #[tokio::test]
    async fn init_refuses_a_half_made_git_dir_holding_such_an_index() {
        let tmp = test_tempdir();
        let storage = test_storage(tmp.path());
        let dir = tmp.path().join("only-an-index");
        std::fs::create_dir_all(dir.join(".git")).expect("create .git");
        write_index(&dir.join(".git"), 0o100_644, "//host.invalid/share/x");

        let err = init_dedicated_repo(&storage, &dir.to_string_lossy())
            .await
            .expect_err("refused");

        assert_eq!(err, unsafe_repo_config_message(BAD_INDEX_NAME));
    }

    /// `push` sends every commit, and looks up attributes in the folder of every path in them. A
    /// tree may name a path outside the repository, a network share for one. A folder of this
    /// computer stands in for it: git warns about the line in its `.gitattributes` if it reads it.
    #[tokio::test]
    async fn push_opens_no_attributes_file_that_history_names() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        let outside = repo.tmp.path().join("outside");
        std::fs::create_dir(&outside).expect("create outside");
        std::fs::write(outside.join(".gitattributes"), "!x delta\n").expect("write attributes");
        let blob_file = repo.tmp.path().join("blob");
        std::fs::write(&blob_file, "content\n").expect("write blob");
        let blob = repo
            .git(&["hash-object", "-w", &blob_file.to_string_lossy()])
            .await;

        // One entry, named by the whole path of a file in that folder.
        let name = outside.join("x").to_string_lossy().replace('\\', "/");
        let mut tree = format!("100644 {name}\0").into_bytes();
        tree.extend((0..20).map(|i| u8::from_str_radix(&blob[2 * i..][..2], 16).expect("hex")));
        let tree_file = repo.tmp.path().join("tree");
        std::fs::write(&tree_file, tree).expect("write tree");
        let tree_path = tree_file.to_string_lossy().into_owned();
        let args = ["hash-object", "--literally", "-t", "tree", "-w", &tree_path];
        let tree = repo.git(&args).await;
        let old = repo.git(&["commit-tree", &tree, "-m", "old"]).await;
        let new = repo
            .git(&["commit-tree", EMPTY_TREE, "-p", &old, "-m", "new"])
            .await;
        repo.git(&["update-ref", "refs/heads/main", &new]).await;
        // Only history holds the name, so the app takes the repository for an empty one.
        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");
        assert!(is_dedicated_empty_repo(&status) && status.unsafe_config_key.is_none());

        let args = push_args("refs/heads/main:refs/heads/main");
        let Ok(output) = spawn_git(&args, &repo.dir, PUSH_TIMEOUT, &PUSH_ENV).await else {
            panic!("git push did not run");
        };

        let printed = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{printed}");
        assert!(!printed.contains("Negative patterns"), "{printed}");
    }

    /// Filter drivers of the user's own config run on the files that attributes give them to.
    /// `.gitattributes` in the folder gives none any more, `.git/info/attributes` still does.
    #[tokio::test]
    async fn only_info_attributes_of_the_folder_pick_a_filter() {
        let repo = RepoFixture::new().await;
        let tracked = repo.dir.join("notes.txt");
        std::fs::write(&tracked, "notes\n").expect("write file");
        repo.git(&["add", "notes.txt"]).await;
        let marker = repo.tmp.path().join("filter-ran");
        repo.git(&["config", "filter.mark.clean", "echo ran > ../filter-ran; cat"])
            .await;
        std::fs::write(repo.dir.join(".gitattributes"), "* filter=mark\n")
            .expect("write attributes");

        // A `status` that reads the index, unlike the app's, compares the content of the file.
        age_file(&tracked);
        run_git(&STATUS_ARGS, &repo.dir).await.expect("status");
        assert!(!marker.exists(), ".gitattributes picked a filter");

        let info = repo.dir.join(".git").join("info");
        std::fs::create_dir_all(&info).expect("create info");
        std::fs::write(info.join("attributes"), "* filter=mark\n").expect("write attributes");
        age_file_by(&tracked, 7200);
        status_without_index(&repo.dir, repo.storage.storage_dir())
            .await
            .expect("status query");
        assert!(!marker.exists(), "status without the index ran a filter");

        run_git(&STATUS_ARGS, &repo.dir).await.expect("status");
        assert!(marker.exists(), "info/attributes picked no filter");
    }

    /// `push` sends the real commits, whatever `refs/replace` puts in their place on this computer.
    #[tokio::test]
    async fn a_replaced_commit_does_not_hide_the_file_it_holds() {
        let repo = RepoFixture::new().await;
        let file = repo.dir.join("not-shown.txt");
        std::fs::write(&file, "content\n").expect("write file");
        repo.git(&["add", "not-shown.txt"]).await;
        let tree = repo.git(&["write-tree"]).await;
        repo.git(&["rm", "-q", "-f", "not-shown.txt"]).await;
        let real = repo.git(&["commit-tree", &tree, "-m", "real"]).await;
        let shown = repo.git(&["commit-tree", EMPTY_TREE, "-m", "shown"]).await;
        repo.git(&["update-ref", "refs/heads/main", &real]).await;
        repo.git(&["replace", &real, &shown]).await;

        let status = get_repo_status(&repo.storage, &repo.path)
            .await
            .expect("status");

        assert!(status.is_git_repo && !file.exists());
        assert!(!is_dedicated_empty_repo(&status));
    }

    #[test]
    fn only_git_2_41_or_newer_takes_attributes_from_a_tree() {
        for output in [
            "git version 2.41.0",
            "git version 2.41.0.windows.1",
            "git version 2.52.0.windows.1\n",
            "git version 3.0",
        ] {
            assert!(git_reads_attributes_from_tree(output), "{output}");
        }
        for output in [
            "git version 2.40.1",
            // The variable came after the first release candidate.
            "git version 2.41.0.rc0.windows.1",
            "git version 2.41.0-rc0",
            "git version 2.39.5 (Apple Git-154)",
            "git version 1.9",
            "git version 2",
            "git version next",
            "2.52.0",
            "",
        ] {
            assert!(!git_reads_attributes_from_tree(output), "{output}");
        }
    }

    /// What a clone of an empty repository looks like: an upstream, and no tracking ref.
    #[tokio::test]
    async fn an_upstream_without_a_tracking_ref_counts_as_not_pushed() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        repo.git(&["config", "branch.main.remote", "origin"]).await;
        repo.git(&["config", "branch.main.merge", "refs/heads/main"]).await;

        let (_, status) = repo.execute(3).await.expect("batch");
        assert_eq!(status.ahead_count, 3);
        assert!(!crate::draft::is_batch_pushed(Some(&status)));

        let pushed = repo.push(true).await.expect("push");
        assert_eq!(pushed.pushed_commit_count, 3);
        assert_eq!(pushed.status.ahead_count, 0);
        assert!(pushed.status.has_upstream);
        assert!(crate::draft::is_batch_pushed(Some(&pushed.status)));
    }

    /// The same with a real `git clone` of an empty repository, before and after the commits.
    #[tokio::test]
    async fn commits_in_a_clone_of_an_empty_repository_wait_for_the_push() {
        let repo = RepoFixture::new().await;
        let bare = repo.add_bare_origin().await;
        let clone = repo.tmp.path().join("clone");
        run_test_git(
            &["clone", &bare.to_string_lossy(), &clone.to_string_lossy()],
            repo.tmp.path(),
        )
        .await;
        let path = clone.to_string_lossy().into_owned();
        let status = get_repo_status(&repo.storage, &path).await.expect("status");
        assert_eq!(status.unsafe_config_key, None, "a clone is accepted");
        assert_eq!((status.total_commit_count, status.ahead_count), (0, 0));
        update_local_author(&repo.storage, &path, "Thuan Test", "test@example.com")
            .await
            .expect("author");
        let (_, status) = execute_commit_plan(&repo.storage, &repo.mutex, &path, sample_plan(3))
            .await
            .expect("batch");
        let at_remote = run_test_git(&["for-each-ref"], &bare).await;
        assert_eq!(at_remote, "", "nothing is at the remote");
        assert_eq!(status.ahead_count, 3);
        assert!(!crate::draft::is_batch_pushed(Some(&status)));

        let (_, status) = undo_last_batch(&repo.storage, &repo.mutex, &path).await.expect("undo");
        assert_eq!((status.total_commit_count, status.ahead_count), (0, 0));
    }

    /// The other side: with a tracking ref the counts stay what git says.
    #[tokio::test]
    async fn a_pushed_behind_or_deleted_upstream_is_counted_as_it_is() {
        let repo = RepoFixture::new().await;
        let bare = repo.add_bare_origin().await;
        repo.execute(2).await.expect("batch");
        let pushed = repo.push(true).await.expect("push").status;
        assert_eq!((pushed.has_upstream, pushed.ahead_count, pushed.behind_count), (true, 0, 0));
        assert!(crate::draft::is_batch_pushed(Some(&pushed)));

        // One local commit more.
        let (_, ahead) = repo.execute(1).await.expect("second batch");
        assert_eq!((ahead.has_upstream, ahead.ahead_count), (true, 1));
        assert!(!crate::draft::is_batch_pushed(Some(&ahead)));
        repo.push(true).await.expect("second push");

        // Two commits more at the remote, made by another clone.
        let other = repo.tmp.path().join("other");
        run_test_git(&["clone", &bare.to_string_lossy(), &other.to_string_lossy()], repo.tmp.path())
            .await;
        for _ in 0..2 {
            run_test_git(
                &[
                    "-c", "user.name=O", "-c", "user.email=o@example.com",
                    "commit", "--allow-empty", "-m", "x",
                ],
                &other,
            )
            .await;
        }
        run_test_git(&["push", "origin", "main"], &other).await;
        repo.git(&["fetch", "origin"]).await;
        let behind = get_repo_status(&repo.storage, &repo.path).await.expect("behind");
        assert_eq!((behind.has_upstream, behind.ahead_count, behind.behind_count), (true, 0, 2));
        assert!(crate::draft::is_batch_pushed(Some(&behind)));

        // A global setting that turns the counts off does not reach the porcelain format.
        repo.git(&["config", "status.aheadBehind", "false"]).await;
        let raw = repo.git(&["status", "--porcelain=v2", "--branch"]).await;
        assert!(raw.contains("# branch.ab +0 -2"), "{raw}");
        repo.git(&["config", "--unset", "status.aheadBehind"]).await;

        // The branch is deleted at the remote, and the user fetches with --prune.
        run_test_git(&["update-ref", "-d", "refs/heads/main"], &bare).await;
        repo.git(&["fetch", "--prune", "origin"]).await;
        let gone = get_repo_status(&repo.storage, &repo.path).await.expect("gone");
        assert_eq!(gone.ahead_count, 3, "nothing of it is at the remote");
        let again = repo.push(true).await.expect("push again");
        assert_eq!((again.pushed_commit_count, again.status.ahead_count), (3, 0));
    }

    /// The branch is renamed at GitHub: after a fetch with --prune the upstream is gone, and the
    /// commits are there under the new name.
    #[tokio::test]
    async fn commits_on_a_renamed_branch_of_the_remote_are_not_undone() {
        let repo = RepoFixture::new().await;
        let bare = repo.add_bare_origin().await;
        repo.execute(2).await.expect("batch");
        repo.push(true).await.expect("push");
        run_test_git(&["branch", "-m", "main", "trunk"], &bare).await;
        repo.git(&["fetch", "--prune", "origin"]).await;
        let head = repo.git(&["rev-parse", "HEAD"]).await;

        let refused = repo.undo().await.expect_err("the commits are at the remote");
        assert_eq!(refused, on_another_remote_branch_message());
        assert_eq!(repo.git(&["rev-parse", "HEAD"]).await, head);
    }

    /// Only the oldest commit of the batch is at the remote, and that is enough. A batch that is
    /// not there at all is undone, also with an older one on the remote.
    #[tokio::test]
    async fn undo_looks_at_every_branch_of_the_remote_for_the_batch() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        repo.execute(2).await.expect("first batch");
        repo.push(true).await.expect("push");
        repo.execute(3).await.expect("second batch");
        repo.git(&["push", "origin", "HEAD~2:refs/heads/elsewhere"]).await;
        let refused = repo.undo().await.expect_err("one commit of the batch is there");
        assert_eq!(refused, on_another_remote_branch_message());

        repo.git(&["push", "origin", "--delete", "elsewhere"]).await;
        let (undone, status) = repo.undo().await.expect("only the first batch is there");
        assert_eq!((undone.commit_count, status.total_commit_count), (3, 2));
    }

    /// The refusal names `git fetch --prune`, which is what helps when the branch is gone there.
    #[tokio::test]
    async fn undo_works_after_a_branch_deleted_at_the_remote_is_pruned() {
        let repo = RepoFixture::new().await;
        let bare = repo.add_bare_origin().await;
        repo.execute(2).await.expect("batch");
        repo.git(&["push", "origin", "HEAD:refs/heads/elsewhere"]).await;
        run_test_git(&["update-ref", "-d", "refs/heads/elsewhere"], &bare).await;
        let refused = repo.undo().await.expect_err("the old ref still holds the commits");
        assert_eq!(refused, on_another_remote_branch_message());
        repo.git(&["fetch", "--prune", "origin"]).await;
        repo.undo().await.expect("undone");
    }

    /// Pushed in a terminal, while the app still says that the commits wait. Without `-u` the
    /// branch has no upstream that would tell.
    #[tokio::test]
    async fn undo_keeps_commits_that_were_pushed_by_hand() {
        for args in [&["push", "-u", "origin", "HEAD"][..], &["push", "origin", "HEAD"]] {
            let repo = RepoFixture::new().await;
            repo.add_bare_origin().await;
            repo.execute(3).await.expect("batch");
            repo.git(args).await;
            let head = repo.git(&["rev-parse", "HEAD"]).await;

            repo.undo().await.expect_err("the commits are at the remote");
            assert_eq!(repo.git(&["rev-parse", "HEAD"]).await, head, "{args:?}");
        }
    }

    /// Without a number git gives an error.
    const BAD_CONFIG: (&str, &str) = ("config", "[core]\n\trepositoryformatversion = x\n");
    /// Without a branch or a commit in it, the folder is no repository to git.
    const BAD_HEAD: (&str, &str) = ("HEAD", "x\n");

    /// Runs `change`, and makes the repository unreadable for git as soon as `done` says that the
    /// change is made. The status read that follows it fails, as on a PC that is too busy.
    async fn with_unreadable_end<T>(
        repo: &RepoFixture,
        (file, bad): (&str, &str),
        done: impl Fn() -> bool,
        change: impl std::future::Future<Output = T>,
    ) -> T {
        let file = repo.dir.join(".git").join(file);
        let mut good = None;
        let mut change = std::pin::pin!(change);
        let answer = std::future::poll_fn(|cx| {
            let polled = change.as_mut().poll(cx);
            if polled.is_pending() && good.is_none() && done() {
                good = Some(std::fs::read(&file).expect("read"));
                std::fs::write(&file, bad).expect("break");
            }
            polled
        })
        .await;
        let status = get_repo_status(&repo.storage, &repo.path).await;
        assert!(!status.is_ok_and(|status| status.is_git_repo), "git cannot read it");
        std::fs::write(&file, good.expect("the end of the change was seen")).expect("mend");
        answer
    }

    fn batches_on_disk(repo: &RepoFixture) -> usize {
        std::fs::read_to_string(repo.history_file())
            .map_or(0, |text| text.matches("\"afterHeadSha\"").count())
    }

    /// Told that it failed, the user creates the same days again and has them twice.
    #[tokio::test]
    async fn commits_that_are_made_are_not_called_failed_when_the_status_cannot_be_read() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        let real = || get_repo_status(&repo.storage, &repo.path);

        let done = || batches_on_disk(&repo) == 1;
        let made = with_unreadable_end(&repo, BAD_CONFIG, done, repo.execute(2)).await;
        let (first, status) = made.expect("the first commits of the branch are there");
        assert_eq!(repo.main_sha().await, first.after_head_sha);
        assert_eq!(status.ahead_count, 2);
        assert_eq!(status, real().await.expect("status"));

        repo.push(true).await.expect("push");
        let done = || batches_on_disk(&repo) == 2;
        let made = with_unreadable_end(&repo, BAD_CONFIG, done, repo.execute(3)).await;
        let (second, status) = made.expect("the commits are there");
        assert_eq!(repo.storage.read_history().await, vec![first, second]);
        assert_eq!((status.total_commit_count, status.ahead_count), (5, 3));
        assert_eq!(status, real().await.expect("status"));

        let done = || batches_on_disk(&repo) == 3;
        let made = with_unreadable_end(&repo, BAD_HEAD, done, repo.execute(1)).await;
        let (_, status) = made.expect("the commit is there");
        assert_eq!(status, real().await.expect("status"), "not said to be no repository");
    }

    #[tokio::test]
    async fn an_undo_that_is_done_is_not_called_failed_when_the_status_cannot_be_read() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        let real = || get_repo_status(&repo.storage, &repo.path);
        repo.execute(2).await.expect("first batch");
        let done = || batches_on_disk(&repo) == 0;
        let undone = with_unreadable_end(&repo, BAD_CONFIG, done, repo.undo()).await;
        let (_, status) = undone.expect("back to an unborn branch");
        assert_eq!((status.head_sha.as_ref(), status.total_commit_count), (None, 0));
        assert_eq!(status, real().await.expect("status"));

        let (first, _) = repo.execute(2).await.expect("first batch again");
        repo.push(true).await.expect("push");
        repo.execute(3).await.expect("second batch");
        let done = || batches_on_disk(&repo) == 1;
        let undone = with_unreadable_end(&repo, BAD_CONFIG, done, repo.undo()).await;
        let (_, status) = undone.expect("back to the first batch");
        assert_eq!(status.latest_batch.as_ref(), Some(&first));
        assert_eq!((status.total_commit_count, status.ahead_count), (2, 0));
        assert_eq!(status, real().await.expect("status"));
    }

    #[tokio::test]
    async fn a_push_that_is_done_is_not_called_failed_when_the_status_cannot_be_read() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        let at_remote = || std::fs::read_to_string(repo.dir.join(".git/refs/remotes/origin/main"));
        for count in [2, 3] {
            let (batch, _) = repo.execute(count).await.expect("batch");
            let done = || at_remote().is_ok_and(|sha| sha.trim() == batch.after_head_sha);
            let pushed = with_unreadable_end(&repo, BAD_CONFIG, done, repo.push(true)).await;
            let pushed = pushed.expect("the commits are at the remote");
            assert_eq!(pushed.pushed_commit_count, count as u32);
            assert_eq!((pushed.status.has_upstream, pushed.status.ahead_count), (true, 0));
            let real = get_repo_status(&repo.storage, &repo.path).await.expect("status");
            assert_eq!(pushed.status, real);
        }
    }

    /// The history could not be written after the branch had moved back. The app must let the
    /// user undo again, which takes the record away and gives the painted days back.
    #[tokio::test]
    async fn an_undo_without_its_record_removed_can_be_repeated_on_a_pushed_branch() {
        let repo = RepoFixture::new().await;
        repo.add_bare_origin().await;
        let (first, _) = repo.execute(2).await.expect("first batch");
        repo.push(true).await.expect("push");
        let (second, _) = repo.execute(3).await.expect("second batch");
        repo.git(&["update-ref", "refs/heads/main", &first.after_head_sha]).await;

        let status = get_repo_status(&repo.storage, &repo.path).await.expect("status");
        assert_eq!((status.has_upstream, status.ahead_count), (true, 0));
        assert_eq!(status.latest_batch.as_ref(), Some(&second));
        assert!(!crate::draft::is_batch_pushed(Some(&status)));
        let (undone, status) = repo.undo().await.expect("the record is left to remove");
        assert_eq!((undone, status.latest_batch.as_ref()), (second, Some(&first)));
        assert!(crate::draft::is_batch_pushed(Some(&status)), "the first one is at the remote");
    }

    /// Right-to-left names hold marks that do no harm to the shaper.
    #[tokio::test]
    async fn direction_marks_of_a_name_go_into_the_commits() {
        let repo = RepoFixture::new().await;
        let name = "\u{5d3}\u{5d5}\u{5d3}\u{200f} (Dev)";
        let email = "\u{200e}dev@example.com";
        repo.git(&["config", "user.name", name]).await;
        repo.git(&["config", "user.email", email]).await;
        let (_, status) = repo.execute(1).await.expect("batch");
        assert_eq!((status.author_name.as_str(), status.author_email.as_str()), (name, email));
        assert_eq!(repo.git(&["log", "-1", "--format=%an|%ae"]).await, format!("{name}|{email}"));
    }

    /// One such character beside text of another direction ends the app in the text shaper.
    const BREAKS_THE_SHAPER: &str = "a\u{2029}\u{5d0}";

    fn drawn_texts(status: &RepoStatus) -> Vec<String> {
        [
            status.branch.clone(),
            Some(status.author_name.clone()),
            Some(status.author_email.clone()),
            status.remote_url.clone(),
            status.unsafe_config_key.clone(),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    async fn status_of_a_folder_that_says(text: &str) -> RepoStatus {
        let repo = RepoFixture::new().await;
        std::fs::write(repo.dir.join(".git/HEAD"), format!("ref: refs/heads/{text}\n"))
            .expect("HEAD");
        repo.git(&["config", "user.name", text]).await;
        repo.git(&["config", "user.email", text]).await;
        repo.git(&["config", "remote.origin.url", text]).await;
        get_repo_status(&repo.storage, &repo.path).await.expect("status")
    }

    #[tokio::test]
    async fn texts_of_a_folder_are_safe_to_draw() {
        // Control: text of two directions without the separator stays as it is.
        let plain = status_of_a_folder_that_says("a-\u{5d0}").await;
        assert_eq!(drawn_texts(&plain), ["a-\u{5d0}"; 4]);

        let status = status_of_a_folder_that_says(BREAKS_THE_SHAPER).await;
        assert!(status.is_git_repo && status.unsafe_config_key.is_none(), "it is accepted");
        let texts = drawn_texts(&status);
        assert_eq!(texts.len(), 4);
        for text in &texts {
            assert!(!text.chars().any(crate::browse::patch::unsafe_to_draw), "{text:?}");
        }
        // The cleaned name is no name that a commit or a push accepts.
        assert!(!is_valid_branch_name(status.branch.as_deref().expect("branch")));
    }

    #[tokio::test]
    async fn what_git_says_of_a_folder_is_safe_to_draw() {
        let repo = RepoFixture::new().await;
        let config = repo.dir.join(".git/config");
        std::fs::write(
            &config,
            format!("[core]\n\trepositoryformatversion = {BREAKS_THE_SHAPER}\n"),
        )
        .expect("config");
        // git quotes the value in what it says.
        let said = get_repo_status(&repo.storage, &repo.path).await.expect_err("bad number");
        assert!(said.contains("a \u{5d0}"), "{said:?}");
        let bad = |c| c != '\n' && crate::browse::patch::unsafe_to_draw(c);
        assert!(!said.chars().any(bad), "{said:?}");
        std::fs::write(&config, format!("[a \"{BREAKS_THE_SHAPER}\"]\n\tb = c\n")).expect("config");
        let refused = get_repo_status(&repo.storage, &repo.path).await.expect("refused");
        let key = refused.unsafe_config_key.expect("key");
        assert!(!key.chars().any(crate::browse::patch::unsafe_to_draw), "{key:?}");
    }

    /// A mark pasted into a password becomes a space when the text is cleaned, and the pattern
    /// that hides credentials ends at a space.
    #[test]
    fn a_hidden_character_in_a_password_does_not_switch_its_hiding_off() {
        for mark in ['\u{200e}', '\u{202c}', '\u{1f}'] {
            let url = format!("https://me:hunter{mark}2@github.com/o/r.git");
            let config = format!("remote.origin.url\n{url}\0");
            let origin = parse_git_config_output(Some(&config)).2.expect("origin");
            assert_eq!(origin, "https://<REDACTED>@github.com/o/r.git", "{mark:?}");
            let said = git_failure_message(&Output {
                status: Default::default(),
                stdout: Vec::new(),
                stderr: format!("fatal: unable to access '{url}/': x").into_bytes(),
            });
            assert_eq!(said, "fatal: unable to access 'https://<REDACTED>@github.com/o/r.git/': x");
        }
        // An address stays one line.
        let origin = parse_git_config_output(Some("remote.origin.url\nhttps://a/b\nc\0")).2;
        assert_eq!(origin.as_deref(), Some("https://a/b c"));
    }

    #[test]
    fn a_folder_name_that_cannot_be_drawn_is_refused() {
        let tmp = test_tempdir();
        let storage = test_storage(tmp.path());
        let path = |name: &str| tmp.path().join(name).to_string_lossy().into_owned();
        assert!(storage.validate_path(&path("a-\u{5d0}")).is_ok());
        assert!(storage.validate_path(&path("a\u{200f}\u{5d0}")).is_ok(), "a mark does no harm");
        assert!(storage.validate_path(&path(BREAKS_THE_SHAPER)).is_err());
    }
}
