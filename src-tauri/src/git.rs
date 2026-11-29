use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use regex::Regex;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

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
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static SAFE_GITHUB_HTTPS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https://github\.com/([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)(?:\.git)?$")
        .expect("valid GitHub HTTPS regex")
});

static SAFE_GITHUB_SSH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^git@github\.com:([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)(?:\.git)?$")
        .expect("valid GitHub SSH regex")
});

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
        "Không tìm thấy Git CLI (git.exe) trên hệ thống. Vui lòng cài đặt Git.".to_string()
    })
}

async fn run_git_with_timeout(
    args: &[&str],
    cwd: &Path,
    timeout: Duration,
    extra_env: &[(&str, &str)],
) -> Result<String, String> {
    let git_bin = resolve_git_binary()?;
    let mut cmd = tokio::process::Command::new(&git_bin);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_git_command(&mut cmd);
    for (key, value) in extra_env {
        cmd.env(key, value);
    }

    let child = cmd
        .spawn()
        .map_err(|e| redact_secrets(&format!("Không thể khởi chạy lệnh git: {e}")))?;

    let timed = tokio::time::timeout(timeout, child.wait_with_output()).await;
    let output = match timed {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => {
            return Err(redact_secrets(&format!("Lỗi khi thực thi lệnh git: {e}")));
        }
        Err(_) => {
            return Err(redact_secrets(&format!(
                "Lệnh git vượt quá thời gian chờ ({} giây).",
                timeout.as_secs()
            )));
        }
    };

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let stderr_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout_text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let combined = match (stderr_text.is_empty(), stdout_text.is_empty()) {
            (false, false) => format!("{stderr_text}\n{stdout_text}"),
            (false, true) => stderr_text,
            (true, false) => stdout_text,
            (true, true) => format!("Lệnh git thoát với mã lỗi {:?}.", output.status.code()),
        };
        Err(redact_secrets(&combined))
    }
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
        return Err("Remote URL chứa ký tự điều khiển không hợp lệ.".to_string());
    }
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("Remote URL không được để trống (không hợp lệ).".to_string());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err("Remote URL không được chứa khoảng trắng (không hợp lệ).".to_string());
    }
    if trimmed.starts_with('-') {
        return Err("Remote URL bắt đầu bằng \"-\" không an toàn.".to_string());
    }
    if trimmed.contains("..") {
        return Err("Remote URL chứa \"..\" không hợp lệ.".to_string());
    }
    if trimmed.starts_with("https://") && trimmed.contains('@') {
        return Err(
            "Remote URL HTTPS không được nhúng thông tin xác thực (@) vì không an toàn."
                .to_string(),
        );
    }

    let caps = SAFE_GITHUB_HTTPS_RE
        .captures(trimmed)
        .or_else(|| SAFE_GITHUB_SSH_RE.captures(trimmed))
        .ok_or_else(|| {
            "Remote URL phải là địa chỉ GitHub hợp lệ (https://github.com/owner/repo.git hoặc git@github.com:owner/repo.git)."
                .to_string()
        })?;

    let owner = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    let raw_repo = caps.get(2).map(|m| m.as_str()).unwrap_or("");
    let repo_without_git = raw_repo.strip_suffix(".git").unwrap_or(raw_repo);

    if owner.is_empty() || owner == "." || repo_without_git.is_empty() || repo_without_git == "." {
        return Err("Tên owner hoặc repository trong GitHub Remote URL không hợp lệ.".to_string());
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
            if !rest.trim().is_empty() {
                has_upstream = true;
            }
        } else if let Some(rest) = header.strip_prefix("branch.ab ") {
            if let Some(caps) = BRANCH_AB_RE.captures(rest.trim()) {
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

fn parse_git_config_output(output: Option<&str>) -> (String, String, Option<String>) {
    let mut author_name = String::new();
    let mut author_email = String::new();
    let mut remote_url: Option<String> = None;

    let Some(raw) = output else {
        return (author_name, author_email, remote_url);
    };

    for line in raw.lines() {
        let Some((k, v)) = line.split_once(' ') else {
            continue;
        };
        let key = k.trim();
        let value = v.trim();
        if key.is_empty() {
            continue;
        }
        match key {
            "user.name" => author_name = value.to_string(),
            "user.email" => author_email = value.to_string(),
            "remote.origin.url" => {
                remote_url = if value.is_empty() {
                    None
                } else {
                    Some(redact_secrets(value))
                };
            }
            _ => {}
        }
    }

    (author_name, author_email, remote_url)
}

/// Validates and sanitizes a planned commit against `today_str` and deterministic `now_unix_seconds`.
pub fn validate_planned_commit(
    commit: &PlannedCommit,
    today_str: &str,
    now_unix_seconds: i64,
) -> Result<PlannedCommit, String> {
    if !is_valid_calendar_date(&commit.date) {
        return Err(format!("Ngày commit không hợp lệ: {}", commit.date));
    }

    if commit.date.as_str() > today_str {
        return Err(format!(
            "Ngày commit ở tương lai không hợp lệ: {}",
            commit.date
        ));
    }

    let tz_bytes = commit.tz_offset_no_colon.as_bytes();
    let valid_tz = tz_bytes.len() == 5
        && matches!(tz_bytes[0], b'+' | b'-')
        && tz_bytes[1..].iter().all(u8::is_ascii_digit);
    if !valid_tz {
        return Err("Múi giờ commit không hợp lệ.".to_string());
    }

    let max_allowed_unix = now_unix_seconds.saturating_add(86_400);
    if commit.unix_seconds <= 0 || commit.unix_seconds > max_allowed_unix {
        return Err("Timestamp unixSeconds của commit không hợp lệ.".to_string());
    }

    let cleaned = CONTROL_NEWLINE_NUL_RE.replace_all(&commit.message, " ");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 200 {
        return Err("Commit message phải có độ dài từ 1 đến 200 ký tự.".to_string());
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
            format!("Ngày giờ không hợp lệ: {y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
        })?;
    let shifted = naive + chrono::TimeDelta::hours(1);
    let shifted_res = Local.from_local_datetime(&shifted);
    shifted_res
        .single()
        .or_else(|| shifted_res.earliest())
        .or_else(|| shifted_res.latest())
        .ok_or_else(|| format!("Không thể phân giải thời gian cục bộ cho {y:04}-{m:02}-{d:02}"))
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
        return Err(format!(
            "Số lượng ngày ({}) vượt quá giới hạn tối đa {MAX_ENTRIES_PER_PLAN} ngày mỗi đợt.",
            entries.len()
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
            return Err(format!("Ngày không hợp lệ: {}", entry.date));
        }
        if entry.date.as_str() > today_str {
            return Err(format!(
                "Không thể tạo commit cho ngày trong tương lai: {}",
                entry.date
            ));
        }
        if entry.count <= 0 {
            continue;
        }

        let count_usize = usize::try_from(entry.count).unwrap_or(usize::MAX);
        if count_usize > MAX_COMMITS_PER_BATCH
            || planned.len().saturating_add(count_usize) > MAX_COMMITS_PER_BATCH
        {
            return Err(format!(
                "Tổng số lượng commit vượt quá giới hạn tối đa {MAX_COMMITS_PER_BATCH} commit mỗi đợt."
            ));
        }

        let y = entry.date[0..4]
            .parse::<i32>()
            .map_err(|_| format!("Ngày không hợp lệ: {}", entry.date))?;
        let m = entry.date[5..7]
            .parse::<u32>()
            .map_err(|_| format!("Ngày không hợp lệ: {}", entry.date))?;
        let d = entry.date[8..10]
            .parse::<u32>()
            .map_err(|_| format!("Ngày không hợp lệ: {}", entry.date))?;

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

            let tpl = &effective_templates[(planned.len() + i) % effective_templates.len()];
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

fn empty_repo_status(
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
        latest_batch,
    }
}

/// Inspects repository status using canonical `SA-01` toplevel verification and concurrent git queries.
pub async fn get_repo_status(
    storage: &StorageService,
    raw_repo_path: &str,
) -> Result<RepoStatus, String> {
    let repo_path = storage.validate_path(raw_repo_path)?;
    let repo_path_str = repo_path.to_string_lossy().into_owned();
    let latest_batch = storage.get_latest_batch_for_repo(&repo_path).await;

    let exists = tokio::fs::metadata(&repo_path)
        .await
        .map(|m| m.is_dir())
        .unwrap_or(false);
    if !exists {
        return Ok(empty_repo_status(repo_path_str, false, latest_batch));
    }

    let has_local_dot_git = tokio::fs::metadata(repo_path.join(".git")).await.is_ok();
    if !has_local_dot_git {
        return Ok(empty_repo_status(repo_path_str, true, latest_batch));
    }

    let Some(toplevel) = try_run_git(&["rev-parse", "--show-toplevel"], &repo_path).await else {
        return Ok(empty_repo_status(repo_path_str, true, latest_batch));
    };
    let toplevel_trimmed = toplevel.trim();
    if toplevel_trimmed.is_empty() {
        return Ok(empty_repo_status(repo_path_str, true, latest_batch));
    }

    let (Ok(canon_toplevel), Ok(canon_repo)) = (
        canonicalize_clean(Path::new(toplevel_trimmed)),
        canonicalize_clean(&repo_path),
    ) else {
        return Ok(empty_repo_status(repo_path_str, true, latest_batch));
    };

    let same_toplevel = if cfg!(windows) {
        canon_toplevel.to_string_lossy().to_lowercase()
            == canon_repo.to_string_lossy().to_lowercase()
    } else {
        canon_toplevel == canon_repo
    };
    if !same_toplevel {
        return Ok(empty_repo_status(repo_path_str, true, latest_batch));
    }

    let (porcelain_out, config_out, tracked_out, count_str) = tokio::join!(
        try_run_git(&["status", "--porcelain=v2", "--branch"], &repo_path),
        try_run_git(
            &[
                "config",
                "--get-regexp",
                r"^(user\.(name|email)|remote\.origin\.url)$",
            ],
            &repo_path
        ),
        try_run_git(&["ls-files"], &repo_path),
        try_run_git(&["rev-list", "--count", "HEAD"], &repo_path),
    );

    let parsed_status = parse_porcelain_branch_status(porcelain_out.as_deref());
    let (author_name, author_email, remote_url) = parse_git_config_output(config_out.as_deref());

    let tracked_file_count: u32 = tracked_out
        .as_deref()
        .map(|s| s.lines().filter(|line| !line.trim().is_empty()).count() as u32)
        .unwrap_or(0);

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

    Ok(RepoStatus {
        repo_path: repo_path_str,
        exists: true,
        is_git_repo: true,
        branch: parsed_status.branch,
        is_detached_head: parsed_status.is_detached_head,
        head_sha: parsed_status.head_sha,
        author_name,
        author_email,
        remote_url,
        remote_repo_label,
        ahead_count,
        behind_count: parsed_status.behind_count,
        has_upstream: parsed_status.has_upstream,
        is_working_tree_clean: parsed_status.is_working_tree_clean,
        tracked_file_count,
        total_commit_count,
        latest_batch,
    })
}

/// Initializes a dedicated Git repository on branch `main` if not already initialized.
pub async fn init_dedicated_repo(
    storage: &StorageService,
    raw_repo_path: &str,
) -> Result<RepoStatus, String> {
    let repo_path = storage.validate_path(raw_repo_path)?;
    let repo_str = repo_path.to_string_lossy().into_owned();

    tokio::fs::create_dir_all(&repo_path)
        .await
        .map_err(|e| redact_secrets(&format!("Không thể tạo thư mục repository: {e}")))?;

    let current = get_repo_status(storage, &repo_str).await?;
    if current.is_git_repo {
        return Ok(current);
    }

    run_git(&["init", "-b", "main"], &repo_path).await?;
    get_repo_status(storage, &repo_str).await
}

/// Updates repository-local `user.name` and `user.email`.
pub async fn update_local_author(
    storage: &StorageService,
    raw_repo_path: &str,
    name: &str,
    email: &str,
) -> Result<RepoStatus, String> {
    let repo_path = storage.validate_path(raw_repo_path)?;
    let repo_str = repo_path.to_string_lossy().into_owned();

    let status = get_repo_status(storage, &repo_str).await?;
    if !status.is_git_repo {
        return Err("Thư mục được chọn chưa phải là một Git repository.".to_string());
    }

    let safe_name = sanitize_git_identity(name);
    let safe_email = sanitize_git_identity(email);
    if safe_name.is_empty() || safe_email.is_empty() {
        return Err("Tên và Email Git không được để trống.".to_string());
    }

    run_git(&["config", "--local", "user.name", &safe_name], &repo_path).await?;
    run_git(&["config", "--local", "user.email", &safe_email], &repo_path).await?;
    get_repo_status(storage, &repo_str).await
}

/// Validates and sets or updates `remote.origin.url` under the repository mutex.
pub async fn set_remote_origin(
    storage: &StorageService,
    repo_mutex: &Mutex<()>,
    raw_repo_path: &str,
    raw_remote: &str,
) -> Result<RepoStatus, String> {
    let repo_path = storage.validate_path(raw_repo_path)?;
    let repo_str = repo_path.to_string_lossy().into_owned();
    let safe_url = validate_safe_remote_url(raw_remote)?;

    let _guard = repo_mutex.lock().await;
    let status = get_repo_status(storage, &repo_str).await?;
    if !status.is_git_repo {
        return Err("Thư mục được chọn chưa phải là một Git repository.".to_string());
    }

    let subcommand = if status.remote_url.is_some() {
        "set-url"
    } else {
        "add"
    };
    run_git(&["remote", subcommand, "origin", &safe_url], &repo_path).await?;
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
    stream.push_str("done\n");
    stream.into_bytes()
}

async fn run_fast_import_stream(
    repo_path: &Path,
    branch_ref: &str,
    before_head_sha: Option<&str>,
    safe_name: &str,
    safe_email: &str,
    commits: &[PlannedCommit],
) -> Result<(), String> {
    let payload =
        build_fast_import_payload(branch_ref, before_head_sha, safe_name, safe_email, commits);
    let git_bin = resolve_git_binary()?;

    let mut cmd = tokio::process::Command::new(&git_bin);
    cmd.args(["fast-import", "--quiet"])
        .current_dir(repo_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_git_command(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| redact_secrets(&format!("Không thể khởi chạy git fast-import: {e}")))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Không thể mở stdin cho git fast-import.".to_string())?;

    let timed = tokio::time::timeout(FAST_IMPORT_TIMEOUT, async move {
        let write_fut = async move {
            let res = stdin.write_all(&payload).await;
            drop(stdin);
            res
        };
        let wait_fut = child.wait_with_output();
        tokio::join!(write_fut, wait_fut)
    })
    .await;

    let (write_res, wait_res) =
        timed.map_err(|_| "git fast-import vượt quá thời gian chờ (30 giây).".to_string())?;

    let output = wait_res
        .map_err(|e| redact_secrets(&format!("Lỗi khi chờ git fast-import: {e}")))?;

    if !output.status.success() {
        let stderr_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let msg = if stderr_text.is_empty() {
            format!(
                "git fast-import thoát với mã lỗi {:?}.",
                output.status.code()
            )
        } else {
            stderr_text
        };
        return Err(redact_secrets(&msg));
    }

    write_res
        .map_err(|e| redact_secrets(&format!("Lỗi ghi dữ liệu vào git fast-import: {e}")))?;
    Ok(())
}

/// Validates commits, streams them through `git fast-import`, records the `SA-04` batch, and returns status.
pub async fn execute_commit_plan(
    storage: &StorageService,
    repo_mutex: &Mutex<()>,
    raw_repo_path: &str,
    commits: Vec<PlannedCommit>,
) -> Result<(BatchRecord, RepoStatus), String> {
    let repo_path = storage.validate_path(raw_repo_path)?;
    let repo_str = repo_path.to_string_lossy().into_owned();

    if commits.is_empty() {
        return Err("Không có commit nào để tạo.".to_string());
    }
    if commits.len() > MAX_COMMITS_PER_BATCH {
        return Err(format!(
            "Số lượng commit ({}) vượt quá giới hạn tối đa {MAX_COMMITS_PER_BATCH} commit mỗi đợt.",
            commits.len()
        ));
    }

    let today_str = get_local_today_string();
    let now_unix = Local::now().timestamp();
    let mut validated_commits = Vec::with_capacity(commits.len());
    for c in &commits {
        validated_commits.push(validate_planned_commit(c, &today_str, now_unix)?);
    }
    validated_commits.sort_by_key(|c| c.unix_seconds);

    let _guard = repo_mutex.lock().await;
    let status = get_repo_status(storage, &repo_str).await?;
    if !status.is_git_repo {
        return Err("Repository đích chưa được khởi tạo Git.".to_string());
    }
    if status.is_detached_head || status.branch.is_none() {
        return Err(
            "Repository đang ở trạng thái detached HEAD. Vui lòng checkout một nhánh trước."
                .to_string(),
        );
    }
    let branch = status.branch.as_deref().unwrap_or("");
    if !is_valid_branch_name(branch) {
        return Err("Tên nhánh Git hiện tại không hợp lệ hoặc chứa ký tự không an toàn.".to_string());
    }

    let safe_name = sanitize_git_identity(&status.author_name);
    let safe_email = sanitize_git_identity(&status.author_email);
    if safe_name.is_empty() || safe_email.is_empty() {
        return Err("Chưa cấu hình git user.name hoặc user.email cho repository.".to_string());
    }

    let before_head_sha = status.head_sha.clone();
    if let Some(ref sha) = before_head_sha {
        if !is_valid_git_sha(sha) {
            return Err("HEAD SHA hiện tại của repository không hợp lệ.".to_string());
        }
    }

    let branch_ref = format!("refs/heads/{branch}");
    run_fast_import_stream(
        &repo_path,
        &branch_ref,
        before_head_sha.as_deref(),
        &safe_name,
        &safe_email,
        &validated_commits,
    )
    .await?;

    let after_head_sha = run_git(&["rev-parse", "--verify", "HEAD"], &repo_path).await?;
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

    storage.append_batch(batch.clone()).await?;
    let next_status = get_repo_status(storage, &repo_str).await?;
    Ok((batch, next_status))
}

/// Safely reverts the most recent tool-created batch using only `git reset --soft` or `git update-ref -d`.
pub async fn undo_last_batch(
    storage: &StorageService,
    repo_mutex: &Mutex<()>,
    raw_repo_path: &str,
) -> Result<(BatchRecord, RepoStatus), String> {
    let repo_path = storage.validate_path(raw_repo_path)?;
    let repo_str = repo_path.to_string_lossy().into_owned();

    let _guard = repo_mutex.lock().await;
    let res: Result<(BatchRecord, RepoStatus), String> = async {
        let status = get_repo_status(storage, &repo_str).await?;
        if !status.is_git_repo {
            return Err("Thư mục hiện tại không phải là Git repository.".to_string());
        }

        let latest = storage
            .get_latest_batch_for_repo(&repo_path)
            .await
            .ok_or_else(|| {
                "Không có đợt commit nào do tool tạo để hoàn tác cho repository này.".to_string()
            })?;

        if !is_valid_branch_name(&latest.branch_name) || !is_valid_git_sha(&latest.after_head_sha) {
            return Err("Dữ liệu lịch sử batch bị hỏng hoặc không hợp lệ.".to_string());
        }

        if let Some(ref before) = latest.before_head_sha {
            if !is_valid_git_sha(before) {
                return Err("Mã beforeHeadSha trong lịch sử batch không hợp lệ.".to_string());
            }
        }

        if status.branch.as_deref() != Some(latest.branch_name.as_str()) {
            return Err(format!(
                "Nhánh hiện tại ({}) không khớp nhánh của đợt commit ({}).",
                status.branch.as_deref().unwrap_or("detached"),
                latest.branch_name
            ));
        }

        if status.head_sha.as_deref() != Some(latest.after_head_sha.as_str()) {
            return Err(
                "HEAD của repository đã thay đổi sau đợt commit gần nhất. Tool từ chối hoàn tác tự động để tránh mất dữ liệu ngoài ý muốn."
                    .to_string(),
            );
        }

        if let Some(ref before_sha) = latest.before_head_sha {
            run_git(&["reset", "--soft", before_sha], &repo_path).await?;
        } else {
            let branch_ref = format!("refs/heads/{}", latest.branch_name);
            run_git(&["update-ref", "-d", &branch_ref], &repo_path).await?;
        }

        storage.pop_batch_by_id(&latest.id).await?;
        let next_status = get_repo_status(storage, &repo_str).await?;
        Ok((latest, next_status))
    }
    .await;

    res.map_err(|e| redact_secrets(&e))
}

/// Pushes a dedicated empty-tree repository to `origin` after passing all 4 safety layers (never `--force`).
pub async fn push_dedicated_repo(
    storage: &StorageService,
    repo_mutex: &Mutex<()>,
    raw_repo_path: &str,
    allow_local_remote_for_test: bool,
) -> Result<PushRepoResponse, String> {
    let repo_path = storage.validate_path(raw_repo_path)?;
    let repo_str = repo_path.to_string_lossy().into_owned();

    let _guard = repo_mutex.lock().await;
    let status = get_repo_status(storage, &repo_str).await?;

    // Layer 1: Valid initialized git repo & non-detached safe branch
    if !status.is_git_repo {
        return Err("Repository đích chưa được khởi tạo Git.".to_string());
    }
    if status.is_detached_head || status.branch.is_none() {
        return Err(
            "Repository đang ở trạng thái detached HEAD. Vui lòng checkout một nhánh trước khi push."
                .to_string(),
        );
    }
    let branch = status.branch.as_deref().unwrap_or("");
    if !is_valid_branch_name(branch) {
        return Err("Tên nhánh Git hiện tại không hợp lệ hoặc chứa ký tự không an toàn.".to_string());
    }

    // Layer 2: Dedicated empty-tree check (zero tracked, staged, or untracked files)
    if status.tracked_file_count != 0 || !status.is_working_tree_clean {
        return Err(
            "Tool chỉ cho phép push repository trống chuyên dụng (không có file tracked, staged hay untracked). Phát hiện có file trong working tree nên đã từ chối push."
                .to_string(),
        );
    }

    // Layer 3: Configured & safe GitHub remote URL check
    let remote_url = status.remote_url.as_deref().ok_or_else(|| {
        "Repository chưa được cấu hình remote origin. Vui lòng gắn GitHub remote URL trước khi push."
            .to_string()
    })?;
    if !allow_local_remote_for_test {
        validate_safe_remote_url(remote_url)?;
    }

    // Layer 4: Non-empty commit history & non-force fast-forward-only push
    if status.total_commit_count == 0 {
        return Err("Repository chưa có commit nào để push lên remote.".to_string());
    }

    let pushed_commit_count = if status.ahead_count > 0 {
        status.ahead_count
    } else if !status.has_upstream {
        status.total_commit_count
    } else {
        0
    };

    let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
    if let Err(err_msg) = run_git_with_timeout(
        &["push", "-u", "origin", &refspec],
        &repo_path,
        FAST_IMPORT_TIMEOUT,
        &[("GIT_TERMINAL_PROMPT", "0")],
    )
    .await
    {
        if NON_FAST_FORWARD_RE.is_match(&err_msg) {
            return Err(
                "Push bị từ chối vì remote đã có commit khác (non-fast-forward). Tool không sử dụng --force để bảo vệ lịch sử remote."
                    .to_string(),
            );
        }
        let cleaned = redact_secrets(&err_msg);
        return Err(if cleaned.trim().is_empty() {
            "Không thể push commit lên remote.".to_string()
        } else {
            cleaned
        });
    }

    Ok(PushRepoResponse {
        pushed_branch: branch.to_string(),
        pushed_commit_count,
        remote_repo_label: status.remote_repo_label,
        status: get_repo_status(storage, &repo_str).await?,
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
        remote_url_invalid: Vec<String>,
        planned_commit_invalid: Vec<PlannedCommit>,
        porcelain_cases: Vec<PorcelainCase>,
    }

    const VECTORS_JSON: &str = include_str!("../../tests/fixtures/contract-vectors.json");

    fn test_tempdir() -> tempfile::TempDir {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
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

        for bad_url in &vectors.remote_url_invalid {
            assert!(
                validate_safe_remote_url(bad_url).is_err(),
                "Expected invalid remote URL {bad_url:?} to fail"
            );
            assert_eq!(extract_github_repo_label(Some(bad_url)), None);
        }
        assert_eq!(extract_github_repo_label(None), None);

        for bad_commit in &vectors.planned_commit_invalid {
            assert!(
                validate_planned_commit(
                    bad_commit,
                    &vectors.reference_today,
                    vectors.reference_unix_now
                )
                .is_err(),
                "Expected invalid planned commit {:?} to fail",
                bad_commit
            );
        }

        let valid_sanitized = validate_planned_commit(
            &PlannedCommit {
                date: "2026-11-28".into(),
                iso_timestamp: "2026-11-28T10:00:00+07:00".into(),
                unix_seconds: vectors.reference_unix_now,
                tz_offset_no_colon: "+0700".into(),
                message: "  chore: update\r\nlog\0entry  ".into(),
            },
            &vectors.reference_today,
            vectors.reference_unix_now,
        )
        .expect("valid commit with control chars sanitized");
        assert_eq!(valid_sanitized.message, "chore: update log entry");

        for tc in &vectors.porcelain_cases {
            let actual = parse_porcelain_branch_status(tc.raw.as_deref());
            assert_eq!(actual, tc.expected, "Porcelain case failed: {}", tc.name);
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
}
