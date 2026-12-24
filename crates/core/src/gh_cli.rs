use crate::{t, tf};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use regex::Regex;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::models::{
    ContributionsResponse, ContributionsSource, EmailMatchEvaluation, EmailMatchStatus,
    GitHubAccountStatus, GitHubRepoSummary,
};
use crate::path_guard::{redact_secrets, resolve_cli_binary};

pub const ACCOUNT_TTL_MS: u64 = 15_000;
pub const REPOS_TTL_MS: u64 = 30_000;

const GH_COMMAND_TIMEOUT: Duration = Duration::from_secs(15);
/// `gh` is stopped once it has written more than this to stdout.
pub const GH_OUTPUT_LIMIT: usize = 8 * 1024 * 1024;
const GH_STDERR_LIMIT: usize = 64 * 1024;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static HTTP_403_404_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bHTTP 40[34]\b").expect("valid HTTP status regex"));

static HTTP_STATUS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bHTTP (\d{3})\b").expect("valid HTTP status regex"));

static SCOPE_MENTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bscopes?\b|user:email").expect("valid scope mention regex")
});

/// A missing email scope needs both signals: a 403/404 status alone also covers rate limits.
fn is_missing_email_scope(message: &str) -> bool {
    HTTP_403_404_RE.is_match(message) && SCOPE_MENTION_RE.is_match(message)
}

/// Error returned by a [`GhRunner`] invocation, distinguishing missing CLI binaries.
#[derive(Debug, Clone)]
pub struct GhRunError {
    pub message: String,
    pub not_found: bool,
    /// HTTP status `gh` reported on stderr.
    pub status: Option<u16>,
    pub kind: GhFailure,
}

/// What made a `gh` call fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GhFailure {
    /// The `gh` binary is missing; a missing GitHub resource is `Http` with status 404.
    NotFound,
    Timeout,
    TooLarge,
    Http,
    Other,
}

impl fmt::Display for GhRunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for GhRunError {}

impl GhRunError {
    /// A failure without an HTTP status.
    fn local(kind: GhFailure, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            not_found: kind == GhFailure::NotFound,
            status: None,
            kind,
        }
    }

    fn not_installed() -> Self {
        Self::local(GhFailure::NotFound, t!("GitHub CLI (gh) chưa được cài đặt.", "GitHub CLI (gh) is not installed."))
    }
}

/// Abstraction over `gh` CLI execution so unit tests can mock CLI responses deterministically.
pub trait GhRunner: Send + Sync {
    fn run<'a>(
        &'a self,
        args: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>>;
}

/// Executes the real `gh` binary via `tokio::process::Command` without a shell.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemGhRunner;

impl GhRunner for SystemGhRunner {
    fn run<'a>(
        &'a self,
        args: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
        Box::pin(async move {
            if args.first().map(String::as_str) == Some("auth")
                && args.get(1).map(String::as_str) == Some("token")
            {
                return Err(GhRunError::local(
                    GhFailure::Other,
                    t!(
                        "Không được phép gọi gh auth token.",
                        "Calling gh auth token is not allowed."
                    ),
                ));
            }

            let gh_bin =
                resolve_cli_binary("gh", None).ok_or_else(GhRunError::not_installed)?;

            let mut cmd = tokio::process::Command::new(&gh_bin);
            cmd.args(args);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);

            run_capped(cmd, GH_OUTPUT_LIMIT, GH_COMMAND_TIMEOUT).await
        })
    }
}

/// Runs `cmd` and returns its stdout, stopping it after `timeout` or past `limit` bytes of stdout.
async fn run_capped(
    mut cmd: tokio::process::Command,
    limit: usize,
    timeout: Duration,
) -> Result<String, GhRunError> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            GhRunError::not_installed()
        } else {
            GhRunError::local(
                GhFailure::Other,
                redact_secrets(&tf!("Không thể khởi chạy gh: {e}", "Could not start gh: {e}")),
            )
        }
    })?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");

    let finished = tokio::time::timeout(timeout, async {
        // Both pipes are drained together so a full one cannot block `gh`.
        let (out, err) = tokio::try_join!(
            read_stdout(stdout, limit),
            read_stderr(stderr, GH_STDERR_LIMIT)
        )?;
        let status = child.wait().await.map_err(read_failure)?;
        Ok::<_, GhRunError>((status, out, err))
    })
    .await;

    let (status, out, err) = match finished {
        Ok(Ok(done)) => done,
        Ok(Err(error)) => {
            // Killing can only fail when the process has already exited.
            let _ = child.kill().await;
            return Err(error);
        }
        Err(_) => {
            let _ = child.kill().await;
            return Err(GhRunError::local(
                GhFailure::Timeout,
                tf!(
                        "Lệnh gh vượt quá thời gian chờ ({} giây).",
                        "gh timed out after {} seconds.", timeout.as_secs()
                    ),
            ));
        }
    };

    if status.success() {
        return Ok(String::from_utf8_lossy(&out).into_owned());
    }

    let stderr_text = String::from_utf8_lossy(&err).trim().to_string();
    let stdout_text = String::from_utf8_lossy(&out).trim().to_string();
    let http_status = HTTP_STATUS_RE
        .captures(&stderr_text)
        .and_then(|found| found[1].parse().ok());
    let combined = match (stderr_text.is_empty(), stdout_text.is_empty()) {
        (false, false) => format!("{stderr_text}\n{stdout_text}"),
        (false, true) => stderr_text,
        (true, false) => stdout_text,
        (true, true) => tf!("Lệnh gh thoát với mã lỗi {:?}.", "gh exited with code {:?}.", status.code()),
    };
    Err(GhRunError {
        message: redact_secrets(&combined),
        not_found: false,
        status: http_status,
        kind: if http_status.is_some() {
            GhFailure::Http
        } else {
            GhFailure::Other
        },
    })
}

fn read_failure(error: std::io::Error) -> GhRunError {
    GhRunError::local(
        GhFailure::Other,
        redact_secrets(&tf!("Lỗi khi thực thi gh: {error}", "gh failed: {error}")),
    )
}

/// Reads stdout to its end, failing as soon as it grows past `limit`.
async fn read_stdout(
    mut pipe: impl AsyncRead + Unpin,
    limit: usize,
) -> Result<Vec<u8>, GhRunError> {
    let mut kept = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let read = pipe.read(&mut chunk).await.map_err(read_failure)?;
        if read == 0 {
            return Ok(kept);
        }
        if kept.len() + read > limit {
            return Err(GhRunError::local(
                GhFailure::TooLarge,
                tf!(
                    "Dữ liệu quá lớn: gh trả về hơn {limit} byte.",
                    "Too much data: gh returned more than {limit} bytes."
                ),
            ));
        }
        kept.extend_from_slice(&chunk[..read]);
    }
}

/// Reads stderr to its end, keeping the first `limit` bytes.
async fn read_stderr(
    mut pipe: impl AsyncRead + Unpin,
    limit: usize,
) -> Result<Vec<u8>, GhRunError> {
    let mut kept = Vec::new();
    let mut chunk = vec![0; 8 * 1024];
    loop {
        let read = pipe.read(&mut chunk).await.map_err(read_failure)?;
        if read == 0 {
            return Ok(kept);
        }
        let room = limit - kept.len();
        kept.extend_from_slice(&chunk[..read.min(room)]);
    }
}

struct CacheEntry<T> {
    value: T,
    expires_at: tokio::time::Instant,
}

struct ReposCacheEntry {
    value: Vec<GitHubRepoSummary>,
    limit: usize,
    expires_at: tokio::time::Instant,
}

/// GitHub CLI service with in-memory TTL caching for account status and repository listings.
pub struct GhService {
    pub(crate) runner: Arc<dyn GhRunner>,
    account_cache: tokio::sync::RwLock<Option<CacheEntry<GitHubAccountStatus>>>,
    repos_cache: tokio::sync::RwLock<Option<ReposCacheEntry>>,
}

impl Default for GhService {
    fn default() -> Self {
        Self::new()
    }
}

fn build_unauthenticated_status(gh_installed: bool, error: String) -> GitHubAccountStatus {
    GitHubAccountStatus {
        gh_installed,
        authenticated: false,
        login: None,
        name: None,
        avatar_url: None,
        html_url: None,
        user_id: None,
        noreply_email: None,
        verified_emails: Vec::new(),
        email_scope_missing: false,
        error: Some(error),
    }
}

fn parse_verified_emails(emails_raw: &str) -> Result<Vec<String>, String> {
    let payload: serde_json::Value = serde_json::from_str(emails_raw)
        .map_err(|e| tf!(
            "Không đọc được danh sách email GitHub CLI: {e}",
            "Could not read the email list from GitHub CLI: {e}"
        ))?;
    let Some(entries) = payload.as_array() else {
        return Ok(Vec::new());
    };

    let verified = entries
        .iter()
        .filter_map(|entry| {
            let obj = entry.as_object()?;
            if obj.get("verified").and_then(|v| v.as_bool()) != Some(true) {
                return None;
            }
            let email = obj.get("email").and_then(|v| v.as_str())?.trim();
            if email.is_empty() {
                None
            } else {
                Some(email.to_string())
            }
        })
        .collect();

    Ok(verified)
}

impl GhService {
    /// Creates a `GhService` backed by the system `gh` CLI executable.
    pub fn new() -> Self {
        Self::with_runner(Arc::new(SystemGhRunner))
    }

    /// Creates a `GhService` with a custom [`GhRunner`] implementation.
    pub fn with_runner(runner: Arc<dyn GhRunner>) -> Self {
        Self {
            runner,
            account_cache: tokio::sync::RwLock::new(None),
            repos_cache: tokio::sync::RwLock::new(None),
        }
    }

    /// Clears in-memory TTL caches for account status and repository listings.
    pub async fn clear_cache(&self) {
        *self.account_cache.write().await = None;
        *self.repos_cache.write().await = None;
    }

    /// Reads the authenticated GitHub CLI account and verified emails, cached for 15 seconds.
    /// A forced refresh also drops cached repositories, which may belong to a previous account.
    pub async fn get_account_status(&self, force_refresh: bool) -> GitHubAccountStatus {
        if force_refresh {
            self.clear_cache().await;
        } else {
            let guard = self.account_cache.read().await;
            if let Some(entry) = guard.as_ref() {
                if entry.expires_at > tokio::time::Instant::now() {
                    return entry.value.clone();
                }
            }
        }

        let user_args = vec!["api".to_string(), "user".to_string()];
        let result = match self.runner.run(&user_args).await {
            Err(err) => {
                if err.not_found {
                    build_unauthenticated_status(
                        false,
                        t!(
                            "GitHub CLI (gh) chưa được cài đặt.",
                            "GitHub CLI (gh) is not installed."
                        ).to_string(),
                    )
                } else {
                    build_unauthenticated_status(true, redact_secrets(&err.message))
                }
            }
            Ok(user_raw) => match serde_json::from_str::<serde_json::Value>(&user_raw) {
                Err(e) => build_unauthenticated_status(
                    true,
                    redact_secrets(&tf!(
                        "Không đọc được dữ liệu tài khoản GitHub CLI: {e}",
                        "Could not read the account data from GitHub CLI: {e}"
                    )),
                ),
                Ok(user_payload) => {
                    let user_id = user_payload.get("id").and_then(|v| v.as_u64());
                    let login = user_payload
                        .get("login")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let name = user_payload
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let avatar_url = user_payload
                        .get("avatar_url")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let html_url = user_payload
                        .get("html_url")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let noreply_email = user_id
                        .zip(login.as_ref())
                        .map(|(id, l)| format!("{id}+{l}@users.noreply.github.com"));

                    let mut verified_emails = Vec::new();
                    let mut email_scope_missing = false;
                    let mut email_error = None;

                    let email_args = vec!["api".to_string(), "user/emails".to_string()];
                    match self.runner.run(&email_args).await {
                        Ok(emails_raw) => match parse_verified_emails(&emails_raw) {
                            Ok(emails) => verified_emails = emails,
                            Err(msg) => email_error = Some(redact_secrets(&msg)),
                        },
                        Err(err) => {
                            let redacted = redact_secrets(&err.message);
                            if is_missing_email_scope(&redacted) {
                                email_scope_missing = true;
                            } else {
                                email_error = Some(redacted);
                            }
                        }
                    }

                    GitHubAccountStatus {
                        gh_installed: true,
                        authenticated: login.is_some(),
                        login,
                        name,
                        avatar_url,
                        html_url,
                        user_id,
                        noreply_email,
                        verified_emails,
                        email_scope_missing,
                        error: email_error,
                    }
                }
            },
        };

        let mut guard = self.account_cache.write().await;
        *guard = Some(CacheEntry {
            value: result.clone(),
            expires_at: tokio::time::Instant::now() + Duration::from_millis(ACCOUNT_TTL_MS),
        });

        result
    }

    /// Lists GitHub repositories accessible to the authenticated `gh` account, cached for 30 seconds.
    pub async fn list_repos(
        &self,
        limit: Option<usize>,
        force_refresh: bool,
    ) -> Result<Vec<GitHubRepoSummary>, String> {
        let normalized_limit = limit.unwrap_or(50).clamp(1, 100);

        if !force_refresh {
            let guard = self.repos_cache.read().await;
            if let Some(entry) = guard.as_ref() {
                if entry.limit == normalized_limit
                    && entry.expires_at > tokio::time::Instant::now()
                {
                    return Ok(entry.value.clone());
                }
            }
        }

        let args = vec![
            "api".to_string(),
            format!("user/repos?sort=updated&per_page={normalized_limit}"),
        ];
        let stdout = self
            .runner
            .run(&args)
            .await
            .map_err(|e| redact_secrets(&e.message))?;

        let parsed: serde_json::Value = serde_json::from_str(&stdout).map_err(|e| {
            redact_secrets(&tf!(
                "Không đọc được danh sách repository từ GitHub CLI: {e}",
                "Could not read the repository list from GitHub CLI: {e}"
            ))
        })?;

        let repos: Vec<GitHubRepoSummary> = parsed
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_object())
                    .map(|item| GitHubRepoSummary {
                        full_name: item
                            .get("full_name")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        name: item
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        private: item
                            .get("private")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        default_branch: item
                            .get("default_branch")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("main")
                            .to_string(),
                        html_url: item
                            .get("html_url")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        clone_url: item
                            .get("clone_url")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        updated_at: item
                            .get("updated_at")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut guard = self.repos_cache.write().await;
        *guard = Some(ReposCacheEntry {
            value: repos.clone(),
            limit: normalized_limit,
            expires_at: tokio::time::Instant::now() + Duration::from_millis(REPOS_TTL_MS),
        });

        Ok(repos)
    }

    /// Fetches the contribution calendar via `gh api graphql` using the CLI keyring session.
    pub async fn fetch_contributions_via_gh(
        &self,
        username: &str,
        year: &str,
    ) -> Result<ContributionsResponse, String> {
        let (from_iso, to_iso) = crate::github::build_contribution_date_range(year);
        let args = vec![
            "api".to_string(),
            "graphql".to_string(),
            "-f".to_string(),
            format!("query={}", crate::github::CONTRIBUTION_CALENDAR_GRAPHQL_QUERY),
            "-f".to_string(),
            format!("login={username}"),
            "-f".to_string(),
            format!("from={from_iso}"),
            "-f".to_string(),
            format!("to={to_iso}"),
        ];

        let stdout = self
            .runner
            .run(&args)
            .await
            .map_err(|e| redact_secrets(&e.message))?;

        let payload: serde_json::Value = serde_json::from_str(&stdout).map_err(|e| {
            redact_secrets(&tf!(
                "Không đọc được dữ liệu GraphQL từ GitHub CLI: {e}",
                "Could not read the GraphQL data from GitHub CLI: {e}"
            ))
        })?;

        crate::github::build_contributions_from_graphql_payload(
            &payload,
            username,
            year,
            ContributionsSource::GhCli,
        )
    }
}

/// Evaluates whether a local git `user.email` matches the authenticated GitHub account.
pub fn evaluate_email_match(
    author_email: &str,
    account: &GitHubAccountStatus,
) -> EmailMatchEvaluation {
    let trimmed_author = author_email.trim();
    let normalized_author = trimmed_author.to_lowercase();
    let suggested_noreply = account.noreply_email.clone();

    if normalized_author.is_empty() {
        let hint = match suggested_noreply.as_deref() {
            Some(noreply) => tf!(
                    "Chưa cấu hình git user.email. Nên áp dụng GitHub noreply email ({noreply}) để commit lên màu.",
                    "git user.email is not set. Use your GitHub noreply email ({noreply}) so the commits count on your graph."
                ),
            None => t!(
                "Chưa cấu hình git user.email trong repository.",
                "git user.email is not set in this repository."
            ).to_string(),
        };
        return EmailMatchEvaluation {
            status: EmailMatchStatus::Unknown,
            matched_email: None,
            suggested_noreply,
            hint,
        };
    }

    if !account.authenticated {
        return EmailMatchEvaluation {
            status: EmailMatchStatus::Unknown,
            matched_email: None,
            suggested_noreply,
            hint: t!(
                "Chưa đăng nhập GitHub CLI nên không thể đối chiếu email tác giả.",
                "Not signed in to GitHub CLI, so the author email cannot be checked."
            ).to_string(),
        };
    }

    if let Some(matched_verified) = account
        .verified_emails
        .iter()
        .find(|email| email.trim().to_lowercase() == normalized_author)
    {
        return EmailMatchEvaluation {
            status: EmailMatchStatus::Matched,
            matched_email: Some(matched_verified.clone()),
            suggested_noreply,
            hint: tf!(
                    "Email tác giả ({matched_verified}) khớp với email đã xác minh trên GitHub.",
                    "The author email ({matched_verified}) matches a verified email on GitHub."
                ),
        };
    }

    if let Some(ref noreply) = account.noreply_email {
        if noreply.trim().to_lowercase() == normalized_author {
            return EmailMatchEvaluation {
                status: EmailMatchStatus::NoreplyMatched,
                matched_email: Some(noreply.clone()),
                suggested_noreply,
                hint: tf!(
                    "Email tác giả khớp với GitHub noreply email ({noreply}).",
                    "The author email matches your GitHub noreply email ({noreply})."
                ),
            };
        }
    }

    if !account.verified_emails.is_empty() {
        let hint = match suggested_noreply.as_deref() {
            Some(noreply) => tf!(
                    "Email tác giả ({trimmed_author}) chưa được xác minh trên tài khoản GitHub — commit sẽ không lên màu. Nên chuyển sang {noreply}.",
                    "The author email ({trimmed_author}) is not verified on your GitHub account, so the commits will not count on your graph. Switch to {noreply}."
                ),
            None => tf!(
                    "Email tác giả ({trimmed_author}) không khớp với các email đã xác minh trên GitHub.",
                    "The author email ({trimmed_author}) does not match any verified email on GitHub."
                ),
        };
        return EmailMatchEvaluation {
            status: EmailMatchStatus::Mismatch,
            matched_email: None,
            suggested_noreply,
            hint,
        };
    }

    let fallback_target = suggested_noreply
        .as_deref()
        .unwrap_or("GitHub noreply email");
    EmailMatchEvaluation {
        status: EmailMatchStatus::Unknown,
        matched_email: None,
        suggested_noreply: suggested_noreply.clone(),
        hint: tf!(
                "Thiếu quyền đọc email GitHub CLI. Hãy chạy \"gh auth refresh -h github.com -s read:user,user:email\" hoặc áp dụng {fallback_target}.",
                "GitHub CLI lacks permission to read your emails. Run \"gh auth refresh -h github.com -s read:user,user:email\" or use {fallback_target}."
            ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type MockResponder = Box<dyn Fn(&[String], usize) -> Result<String, GhRunError> + Send + Sync>;

    struct MockGhRunner {
        calls: AtomicUsize,
        responder: MockResponder,
    }

    impl MockGhRunner {
        fn new<F>(f: F) -> Self
        where
            F: Fn(&[String], usize) -> Result<String, GhRunError> + Send + Sync + 'static,
        {
            Self {
                calls: AtomicUsize::new(0),
                responder: Box::new(f),
            }
        }

        fn call_count(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl GhRunner for MockGhRunner {
        fn run<'a>(
            &'a self,
            args: &'a [String],
        ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
            Box::pin(async move {
                let idx = self.calls.fetch_add(1, Ordering::SeqCst);
                (self.responder)(args, idx)
            })
        }
    }

    #[tokio::test]
    async fn test_gh_blocks_auth_token() {
        let runner = SystemGhRunner;
        let args = vec!["auth".to_string(), "token".to_string()];
        let err = runner
            .run(&args)
            .await
            .expect_err("gh auth token must be rejected");
        assert!(!err.not_found);
        assert_eq!(err.message, "Không được phép gọi gh auth token.");
    }

    #[tokio::test]
    async fn test_gh_account_cache_ttl_and_scope_errors() {
        // 1. Account cache hit within 15s TTL, bypass on force_refresh, expiry after 15s, and 404 scope missing
        let scope_runner = Arc::new(MockGhRunner::new(|args, _idx| {
            if args == ["api", "user"] {
                Ok(r#"{
                    "id": 241057594,
                    "login": "ThuanTran260",
                    "name": "Thuan Tran",
                    "avatar_url": "https://avatars.githubusercontent.com/u/241057594?v=4",
                    "html_url": "https://github.com/ThuanTran260"
                }"#
                .to_string())
            } else if args == ["api", "user/emails"] {
                Err(GhRunError {
                    message: "gh: HTTP 404: needs \"user\" scope with ghp_1234567890abcdef"
                        .to_string(),
                    not_found: false,
                    status: None,
                    kind: GhFailure::Other,
                })
            } else {
                Ok("[]".to_string())
            }
        }));

        let svc = GhService::with_runner(scope_runner.clone());
        let first = svc.get_account_status(false).await;
        assert!(first.gh_installed);
        assert!(first.authenticated);
        assert_eq!(first.login.as_deref(), Some("ThuanTran260"));
        assert_eq!(
            first.noreply_email.as_deref(),
            Some("241057594+ThuanTran260@users.noreply.github.com")
        );
        assert!(first.email_scope_missing);
        assert!(first.verified_emails.is_empty());
        assert_eq!(first.error, None);
        assert_eq!(scope_runner.call_count(), 2);

        // Cache hit: call count stays 2, TTL is ~15s
        let cached = svc.get_account_status(false).await;
        assert_eq!(cached, first);
        assert_eq!(scope_runner.call_count(), 2);
        {
            let guard = svc.account_cache.read().await;
            let entry = guard.as_ref().expect("account cache populated");
            let remaining = entry
                .expires_at
                .saturating_duration_since(tokio::time::Instant::now());
            assert!(
                remaining <= Duration::from_millis(ACCOUNT_TTL_MS)
                    && remaining > Duration::from_millis(ACCOUNT_TTL_MS - 2_000)
            );
        }

        // Force refresh bypasses cache
        let refreshed = svc.get_account_status(true).await;
        assert_eq!(refreshed, first);
        assert_eq!(scope_runner.call_count(), 4);

        // Simulate 15s TTL expiration
        {
            let mut guard = svc.account_cache.write().await;
            guard.as_mut().unwrap().expires_at =
                tokio::time::Instant::now() - Duration::from_millis(1);
        }
        let _expired_refresh = svc.get_account_status(false).await;
        assert_eq!(scope_runner.call_count(), 6);

        // 2. Repos cache 30s TTL + force_refresh + limit key + clear_cache
        let repos_runner = Arc::new(MockGhRunner::new(|args, _idx| {
            if args.len() == 2 && args[0] == "api" && args[1].starts_with("user/repos") {
                Ok(r#"[{
                    "full_name": "ThuanTran260/demo",
                    "name": "demo",
                    "private": true,
                    "html_url": "https://github.com/ThuanTran260/demo",
                    "clone_url": "https://github.com/ThuanTran260/demo.git",
                    "updated_at": "2026-11-29T00:00:00Z"
                }]"#
                .to_string())
            } else {
                Err(GhRunError {
                    message: "unexpected".to_string(),
                    not_found: false,
                    status: None,
                    kind: GhFailure::Other,
                })
            }
        }));
        let repo_svc = GhService::with_runner(repos_runner.clone());
        let repos_1 = repo_svc.list_repos(None, false).await.expect("list repos");
        assert_eq!(repos_1.len(), 1);
        assert_eq!(repos_1[0].default_branch, "main");
        assert_eq!(repos_runner.call_count(), 1);

        let repos_cached = repo_svc.list_repos(Some(50), false).await.expect("cached");
        assert_eq!(repos_cached, repos_1);
        assert_eq!(repos_runner.call_count(), 1);
        {
            let guard = repo_svc.repos_cache.read().await;
            let entry = guard.as_ref().expect("repos cache populated");
            assert_eq!(entry.limit, 50);
            let remaining = entry
                .expires_at
                .saturating_duration_since(tokio::time::Instant::now());
            assert!(
                remaining <= Duration::from_millis(REPOS_TTL_MS)
                    && remaining > Duration::from_millis(REPOS_TTL_MS - 2_000)
            );
        }

        // Simulate 30s expiration
        {
            let mut guard = repo_svc.repos_cache.write().await;
            guard.as_mut().unwrap().expires_at =
                tokio::time::Instant::now() - Duration::from_millis(1);
        }
        let _repos_after_expiry = repo_svc.list_repos(Some(50), false).await.unwrap();
        assert_eq!(repos_runner.call_count(), 2);

        // force_refresh bypasses repos cache
        let _repos_forced = repo_svc.list_repos(Some(50), true).await.unwrap();
        assert_eq!(repos_runner.call_count(), 3);

        // clear_cache invalidates cache
        repo_svc.clear_cache().await;
        let _repos_after_clear = repo_svc.list_repos(Some(50), false).await.unwrap();
        assert_eq!(repos_runner.call_count(), 4);

        // 3. not_found => gh_installed = false
        let missing_runner = Arc::new(MockGhRunner::new(|_args, _idx| {
            Err(GhRunError {
                message: "not found".to_string(),
                not_found: true,
                status: None,
                kind: GhFailure::NotFound,
            })
        }));
        let missing_svc = GhService::with_runner(missing_runner);
        let missing_status = missing_svc.get_account_status(false).await;
        assert!(!missing_status.gh_installed);
        assert!(!missing_status.authenticated);
        assert_eq!(
            missing_status.error.as_deref(),
            Some("GitHub CLI (gh) chưa được cài đặt.")
        );

        // 4. Non-scope error in user/emails masks secrets with redact_secrets
        let secret_err_runner = Arc::new(MockGhRunner::new(|args, _idx| {
            if args == ["api", "user"] {
                Ok(r#"{"id": 1, "login": "alice"}"#.to_string())
            } else {
                Err(GhRunError {
                    message: "network error Bearer secret.jwt.token and ghp_1234567890abcdef"
                        .to_string(),
                    not_found: false,
                    status: None,
                    kind: GhFailure::Other,
                })
            }
        }));
        let secret_svc = GhService::with_runner(secret_err_runner);
        let secret_status = secret_svc.get_account_status(false).await;
        assert!(secret_status.authenticated);
        assert!(!secret_status.email_scope_missing);
        let err_msg = secret_status.error.expect("email error present");
        assert!(!err_msg.contains("secret.jwt.token"));
        assert!(!err_msg.contains("ghp_1234567890abcdef"));
        assert!(err_msg.contains("<REDACTED>"));
    }

    async fn account_status_for_email_error(message: &'static str) -> GitHubAccountStatus {
        let runner = Arc::new(MockGhRunner::new(move |args, _idx| {
            if args == ["api", "user"] {
                Ok(r#"{"id": 1, "login": "alice"}"#.to_string())
            } else {
                Err(GhRunError {
                    message: message.to_string(),
                    not_found: false,
                    status: None,
                    kind: GhFailure::Other,
                })
            }
        }));
        GhService::with_runner(runner).get_account_status(false).await
    }

    #[tokio::test]
    async fn rate_limit_403_not_scope_error() {
        for message in [
            "gh: API rate limit exceeded for user ID 1. (HTTP 403)",
            "gh: Resource not accessible by personal access token (HTTP 403)",
            "gh: Not Found (HTTP 404)",
            // A status-like number outside an HTTP status, and a scope word without 403/404.
            "dial tcp 10.0.0.1:40404: connection refused",
            "gh: Server Error (HTTP 502) while checking scope",
        ] {
            let status = account_status_for_email_error(message).await;
            assert!(!status.email_scope_missing, "not a scope error: {message}");
            assert_eq!(status.error.as_deref(), Some(message));
        }

        for message in [
            "gh: Not Found (HTTP 404)\ngh: This API operation needs the \"user\" scope.",
            "gh: HTTP 403: token lacks the user:email permission",
        ] {
            let status = account_status_for_email_error(message).await;
            assert!(status.email_scope_missing, "scope error: {message}");
            assert_eq!(status.error, None);
        }
    }

    #[tokio::test]
    async fn force_refresh_clears_repo_cache() {
        let repo_calls = Arc::new(AtomicUsize::new(0));
        let counter = repo_calls.clone();
        let runner = Arc::new(MockGhRunner::new(move |args, _idx| {
            if args[1].starts_with("user/repos") {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok("[]".to_string())
            } else if args[1] == "user" {
                Ok(r#"{"id": 1, "login": "alice"}"#.to_string())
            } else {
                Ok("[]".to_string())
            }
        }));
        let service = GhService::with_runner(runner);

        service.list_repos(None, false).await.expect("list repos");
        service.get_account_status(false).await;
        service.list_repos(None, false).await.expect("cached repos");
        assert_eq!(
            repo_calls.load(Ordering::SeqCst),
            1,
            "a normal account read keeps the repo cache"
        );

        service.get_account_status(true).await;
        service.list_repos(None, false).await.expect("refetched repos");
        assert_eq!(repo_calls.load(Ordering::SeqCst), 2);
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct EmailMatchCase {
        author_email: String,
        account: GitHubAccountStatus,
        expected_status: EmailMatchStatus,
        expected_matched_email: Option<String>,
        expected_suggested_noreply: Option<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ContractVectors {
        email_match_cases: Vec<EmailMatchCase>,
    }

    const VECTORS_JSON: &str = include_str!("../../../tests/fixtures/contract-vectors.json");

    #[test]
    fn test_contract_vectors_email_match() {
        let vectors: ContractVectors =
            serde_json::from_str(VECTORS_JSON).expect("valid contract-vectors.json");
        assert!(!vectors.email_match_cases.is_empty());

        for case in &vectors.email_match_cases {
            let result = evaluate_email_match(&case.author_email, &case.account);
            assert_eq!(result.status, case.expected_status);
            assert_eq!(result.matched_email, case.expected_matched_email);
            assert_eq!(result.suggested_noreply, case.expected_suggested_noreply);
            assert!(!result.hint.trim().is_empty());
        }
    }

    /// Stands in for `gh`: the test binary runs itself and only this test does anything.
    #[test]
    fn capped_child() {
        use std::io::Write;
        let Ok(mode) = std::env::var("GH_CAPPED_CHILD") else {
            return;
        };
        let mut out = std::io::stdout();
        match mode.as_str() {
            // Both linger past their parent's patience, then mark that they are still alive.
            "spew" | "linger" => {
                if mode == "spew" {
                    // 1 MB, past the test's limit; a write fails once the reader is gone.
                    for _ in 0..256 {
                        if out.write_all(&[b'x'; 4096]).is_err() {
                            break;
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(2));
                let marker = std::env::var_os("GH_CAPPED_MARKER").expect("marker path");
                std::fs::write(marker, b"alive").expect("marker");
                std::process::exit(0);
            }
            "noisy" => {
                std::io::stderr()
                    .write_all(&vec![b'e'; 512 * 1024])
                    .expect("stderr");
                out.write_all(b"done").expect("stdout");
            }
            "fail" => {
                out.write_all(br#"{"message":"No commit found","status":"422"}"#)
                    .expect("stdout");
                eprint!("gh: No commit found (HTTP 422) ghp_1234567890abcdef");
                std::process::exit(1);
            }
            other => panic!("unknown mode {other}"),
        }
        out.flush().expect("flush");
        std::process::exit(0);
    }

    fn child(mode: &str) -> tokio::process::Command {
        let mut cmd = tokio::process::Command::new(std::env::current_exe().expect("test binary"));
        cmd.args([
            "gh_cli::tests::capped_child",
            "--exact",
            "--nocapture",
            "--quiet",
        ])
        .env("GH_CAPPED_CHILD", mode);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }

    async fn run_child(
        mode: &str,
        limit: usize,
        timeout: Duration,
    ) -> Result<String, GhRunError> {
        run_capped(child(mode), limit, timeout).await
    }

    /// Runs a child that would leave a marker file 2 s from now, and checks that it never does.
    async fn stopped_child(mode: &str, limit: usize, timeout: Duration) -> GhRunError {
        let dir = tempfile::tempdir().expect("temp dir");
        let marker = dir.path().join("alive");
        let mut cmd = child(mode);
        cmd.env("GH_CAPPED_MARKER", &marker);
        let err = run_capped(cmd, limit, timeout).await.expect_err("stopped");
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!marker.exists(), "the child outlived the call");
        err
    }

    const AMPLE: Duration = Duration::from_secs(10);

    #[tokio::test]
    async fn output_over_the_limit_stops_gh() {
        let err = stopped_child("spew", 64 * 1024, AMPLE).await;
        assert_eq!(err.kind, GhFailure::TooLarge);
        assert!(err.message.contains("Dữ liệu quá lớn"), "{}", err.message);
    }

    #[tokio::test]
    async fn stderr_is_drained_while_stdout_is_read() {
        let out = run_child("noisy", GH_OUTPUT_LIMIT, AMPLE).await.expect("success");
        assert!(out.ends_with("done"));
    }

    #[tokio::test]
    async fn a_failure_keeps_the_http_status_and_redacts() {
        let err = run_child("fail", GH_OUTPUT_LIMIT, AMPLE).await.expect_err("exit 1");
        assert_eq!((err.kind, err.status), (GhFailure::Http, Some(422)));
        assert!(err.message.starts_with("gh: No commit found (HTTP 422)"), "{}", err.message);
        assert!(err.message.contains(r#""status":"422""#));
        assert!(!err.message.contains("ghp_1234567890abcdef"));
    }

    #[tokio::test]
    async fn a_silent_gh_times_out() {
        let err = stopped_child("linger", GH_OUTPUT_LIMIT, Duration::from_millis(500)).await;
        assert_eq!(err.kind, GhFailure::Timeout);
    }
}
