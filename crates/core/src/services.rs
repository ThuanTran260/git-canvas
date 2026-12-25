use crate::{t, tf};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::gh_cli::GhService;
use crate::git::{self, MAX_COMMITS_PER_BATCH, SAFE_BATCH_WARNING_THRESHOLD};
use crate::github;
use crate::models::{
    BatchRecord, CommitEntryInput, ConfigAndStatusResponse, ContributionsResponse, ExecuteResponse,
    GitHubAccountStatus, GitHubRepoSummary, PickFolderResponse, PlannedCommit, PreviewResponse,
    PushRepoResponse, RepoStatus, ToolConfigPatch, UndoResponse,
};
use crate::path_guard::{canonicalize_clean, normalize_for_compare, redact_secrets};
use crate::storage::StorageService;

/// Maximum avatar payload accepted by [`fetch_avatar_bytes`] (512 KiB).
pub const MAX_AVATAR_BYTES: usize = 512 * 1024;

/// Shared backend services injected into UI/CLI orchestration.
pub struct AppServices {
    pub storage: StorageService,
    pub gh: GhService,
    pub http_client: reqwest::Client,
    pub repo_mutex: Arc<tokio::sync::Mutex<()>>,
}

/// Resolves the app data storage directory, appending `-dev` in debug builds for isolation.
pub fn resolve_storage_dir(app_data_dir: &Path, is_debug: bool) -> PathBuf {
    if !is_debug {
        return app_data_dir.to_path_buf();
    }
    match (
        app_data_dir.parent(),
        app_data_dir.file_name().and_then(|n| n.to_str()),
    ) {
        (Some(parent), Some(dir_name)) if !dir_name.is_empty() => {
            parent.join(format!("{dir_name}-dev"))
        }
        _ => app_data_dir.join("dev"),
    }
}

/// Compares two directories regardless of spelling (`\\?\` prefix, case, short names).
pub fn is_same_dir(a: &Path, b: &Path) -> bool {
    let key = |p: &Path| {
        let real = canonicalize_clean(p).unwrap_or_else(|_| p.to_path_buf());
        normalize_for_compare(&real)
    };
    key(a) == key(b)
}

/// Returns the repo-guard roots: `(app_root, extra_roots)`.
///
/// `app_root` is blocked itself (plus the source folders when it is a dev checkout), while every
/// entry of `extra_roots` is blocked together with all of its descendants.
pub fn resolve_protected_roots(
    is_debug: bool,
    exe_dir: Option<PathBuf>,
    resource_dir: Option<PathBuf>,
    storage_dir: &Path,
) -> (PathBuf, Vec<PathBuf>) {
    let app_root = if is_debug {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok())
            .or_else(|| exe_dir.clone())
            .unwrap_or_else(|| storage_dir.to_path_buf())
    } else {
        exe_dir
            .clone()
            .or_else(|| resource_dir.clone())
            .unwrap_or_else(|| storage_dir.to_path_buf())
    };

    let mut extra_roots = vec![storage_dir.to_path_buf()];
    if is_debug {
        if let Some(ref dir) = exe_dir {
            extra_roots.push(dir.clone());
        }
    }
    if let Some(dir) = resource_dir {
        if !exe_dir.as_deref().is_some_and(|exe| is_same_dir(exe, &dir)) {
            extra_roots.push(dir);
        }
    }

    (app_root, extra_roots)
}

fn is_allowed_https_host(raw: &str, allowed_hosts: &[&str]) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url
            .host_str()
            .is_some_and(|host| allowed_hosts.contains(&host))
}

/// Allows opening external browser URLs strictly for HTTPS `github.com` / `docs.github.com`
/// without credentials or custom ports.
pub fn is_allowed_external_url(raw: &str) -> bool {
    is_allowed_https_host(raw, &["github.com", "docs.github.com"])
}

/// Allows fetching GitHub avatar images strictly from HTTPS `avatars.githubusercontent.com`
/// without credentials or custom ports.
pub fn is_allowed_avatar_url(raw: &str) -> bool {
    is_allowed_https_host(raw, &["avatars.githubusercontent.com"])
}

async fn fetch_bounded_bytes(
    client: &reqwest::Client,
    raw_url: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let response = client
        .get(raw_url)
        .send()
        .await
        .and_then(|resp| resp.error_for_status())
        .map_err(|e| redact_secrets(&tf!("Không thể tải avatar: {e}", "Could not load the avatar: {e}")))?;

    if let Some(len) = response.content_length() {
        if len > max_bytes as u64 {
            return Err(tf!(
                    "Kích thước avatar ({len} bytes) vượt quá giới hạn {max_bytes} bytes.",
                    "The avatar ({len} bytes) is larger than the limit of {max_bytes} bytes."
                ));
        }
    }

    let initial_cap = response
        .content_length()
        .and_then(|len| usize::try_from(len).ok())
        .unwrap_or(0)
        .min(max_bytes);
    let mut bytes = Vec::with_capacity(initial_cap);
    let mut response = response;

    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| redact_secrets(&tf!("Không thể đọc dữ liệu avatar: {e}", "Could not read the avatar data: {e}")))?
    {
        let next_len = bytes.len().saturating_add(chunk.len());
        if next_len > max_bytes {
            return Err(tf!(
                    "Kích thước avatar vượt quá giới hạn {max_bytes} bytes.",
                    "The avatar is larger than the limit of {max_bytes} bytes."
                ));
        }
        bytes.extend_from_slice(&chunk);
    }

    Ok(bytes)
}

/// Downloads avatar image bytes from a validated `avatars.githubusercontent.com` URL,
/// enforcing `MAX_AVATAR_BYTES` (512 KiB) on both `Content-Length` and streamed chunks.
pub async fn fetch_avatar_bytes(
    client: &reqwest::Client,
    raw_url: &str,
) -> Result<Vec<u8>, String> {
    if !is_allowed_avatar_url(raw_url) {
        return Err(t!(
            "URL avatar không hợp lệ hoặc không thuộc avatars.githubusercontent.com.",
            "The avatar URL is not valid or is not on avatars.githubusercontent.com."
        ).to_string());
    }
    fetch_bounded_bytes(client, raw_url, MAX_AVATAR_BYTES).await
}

async fn resolve_target_repo(
    storage: &StorageService,
    repo_path: Option<String>,
) -> Result<String, String> {
    let candidate = match repo_path {
        Some(raw) if !raw.trim().is_empty() => raw,
        _ => storage.read_config().await.repo_path,
    };
    validate_path_blocking(storage, candidate).await
}

/// Path validation canonicalizes on disk, which can hang on network or removable drives, so it
/// runs on the blocking pool instead of an async worker.
async fn validate_path_blocking(storage: &StorageService, raw: String) -> Result<String, String> {
    let storage = storage.clone();
    tokio::task::spawn_blocking(move || {
        storage
            .validate_path(&raw)
            .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| tf!(
        "Không thể kiểm tra đường dẫn repository: {e}",
        "Could not check the repository path: {e}"
    ))?
}

/// Validates a folder path chosen via a native file dialog against `SA-02` path guards.
pub fn validate_picked_folder_path(
    storage: &StorageService,
    chosen: Option<PathBuf>,
) -> PickFolderResponse {
    let Some(path_buf) = chosen else {
        return PickFolderResponse {
            path: None,
            error: None,
        };
    };

    let Some(raw_str) = path_buf.to_str() else {
        return PickFolderResponse {
            path: None,
            error: Some(t!(
                "Đường dẫn thư mục chứa ký tự không hợp lệ.",
                "The folder path contains invalid characters."
            ).to_string()),
        };
    };

    match storage.validate_path(raw_str) {
        Ok(valid) => PickFolderResponse {
            path: Some(valid.to_string_lossy().into_owned()),
            error: None,
        },
        Err(err) => PickFolderResponse {
            path: None,
            error: Some(redact_secrets(&err)),
        },
    }
}

/// Generates a chronologically sorted dry-run preview of planned commits.
pub async fn commits_preview_service(
    state: &AppServices,
    entries: Vec<CommitEntryInput>,
    start_hour: Option<i32>,
    end_hour: Option<i32>,
    message_templates: Option<Vec<String>>,
) -> Result<PreviewResponse, String> {
    let config = state.storage.read_config().await;
    let start_h = start_hour
        .map(|h| h.clamp(0, 23) as u8)
        .unwrap_or(config.start_hour);
    let end_h = end_hour
        .map(|h| h.clamp(0, 23) as u8)
        .unwrap_or(config.end_hour);
    let templates = message_templates.unwrap_or(config.message_templates);
    let today = git::get_local_today_string();

    let commits = git::build_commit_plan(&entries, start_h, end_h, &templates, &today)
        .map_err(|e| redact_secrets(&e))?;

    Ok(PreviewResponse {
        total_commits: commits.len(),
        exceeds_safe_threshold: commits.len() > SAFE_BATCH_WARNING_THRESHOLD,
        threshold: SAFE_BATCH_WARNING_THRESHOLD,
        commits,
    })
}

/// Executes a planned commit batch into the dedicated local repository with `SA-04` history tracking.
pub async fn commits_execute_service(
    state: &AppServices,
    repo_path: Option<String>,
    commits: Vec<PlannedCommit>,
    confirm_large_batch: bool,
) -> Result<ExecuteResponse, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;

    if commits.is_empty() {
        return Err(t!("Danh sách commit trống.", "The commit list is empty.").to_string());
    }
    if commits.len() > MAX_COMMITS_PER_BATCH {
        return Err(tf!(
                "Số lượng commit ({}) vượt quá giới hạn tối đa {} commit mỗi đợt.",
                "Too many commits ({}): a batch can have at most {}.", commits.len(), MAX_COMMITS_PER_BATCH
            ));
    }
    if commits.len() > SAFE_BATCH_WARNING_THRESHOLD && !confirm_large_batch {
        return Err(tf!(
                "Số lượng commit ({}) vượt ngưỡng an toàn {}. Vui lòng xác nhận trước khi tạo.",
                "{} commits is above the safe limit of {}. Please confirm before creating them.", commits.len(), SAFE_BATCH_WARNING_THRESHOLD
            ));
    }

    let (batch, status) =
        git::execute_commit_plan(&state.storage, &state.repo_mutex, &target, commits)
            .await
            .map_err(|e| redact_secrets(&e))?;

    Ok(ExecuteResponse { batch, status })
}

/// Safely undoes the latest unpushed batch created by the tool for the target repository.
pub async fn commits_undo_service(
    state: &AppServices,
    repo_path: Option<String>,
) -> Result<UndoResponse, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;

    let (undone_batch, status) = git::undo_last_batch(&state.storage, &state.repo_mutex, &target)
        .await
        .map_err(|e| redact_secrets(&e))?;

    Ok(UndoResponse {
        undone_batch,
        status,
    })
}

/// Returns the persisted commit batch history.
pub async fn commits_history_service(state: &AppServices) -> Vec<BatchRecord> {
    state.storage.read_history().await
}

/// Reads the GitHub CLI account status and verified email list.
pub async fn github_account_service(
    state: &AppServices,
    force_refresh: bool,
) -> GitHubAccountStatus {
    state.gh.get_account_status(force_refresh).await
}

/// Lists repositories accessible to the authenticated GitHub CLI user.
pub async fn github_repos_service(
    state: &AppServices,
    limit: Option<usize>,
    force_refresh: bool,
) -> Result<Vec<GitHubRepoSummary>, String> {
    state
        .gh
        .list_repos(limit, force_refresh)
        .await
        .map_err(|e| redact_secrets(&e))
}

/// Fetches a user's GitHub contribution calendar and drops any RAM-only PAT immediately after use.
pub async fn github_contributions_service(
    state: &AppServices,
    username: String,
    year: Option<String>,
    auth_mode: Option<String>,
    token: Option<String>,
    persist_username: bool,
) -> Result<ContributionsResponse, String> {
    let trimmed_username = username.trim().to_string();
    let normalized_year = year
        .as_deref()
        .map(str::trim)
        .filter(|y| !y.is_empty())
        .unwrap_or("last-year")
        .to_string();
    let parsed_auth_mode = auth_mode
        .as_deref()
        .map(str::trim)
        .filter(|m| matches!(*m, "gh" | "public" | "pat"));

    let data = github::fetch_contributions(
        &state.http_client,
        &state.gh,
        &trimmed_username,
        &normalized_year,
        parsed_auth_mode,
        token.as_deref(),
    )
    .await
    .map_err(|e| redact_secrets(&e))?;
    drop(token);

    if persist_username {
        let saved = state
            .storage
            .write_config(ToolConfigPatch {
                github_username: Some(data.username.clone()),
                ..Default::default()
            })
            .await;
        // Remembering the username is a convenience: the fetched data is still returned.
        if let Err(err) = saved {
            eprintln!(
                "Failed to persist GitHub username: {}",
                redact_secrets(&err)
            );
        }
    }

    Ok(data)
}

/// Reads the current persisted configuration together with live repository status.
/// App startup depends on this call, so it succeeds even when the status cannot be read.
pub async fn repo_get_config_service(
    state: &AppServices,
) -> Result<ConfigAndStatusResponse, String> {
    let config = state.storage.read_config().await;
    let status = status_or_unreadable(&state.storage, &config.repo_path).await;
    Ok(ConfigAndStatusResponse { config, status })
}

/// A status that cannot be read is shown as "not a Git repository", so the user can still pick
/// another folder; later actions report the cause.
async fn status_or_unreadable(storage: &StorageService, repo_path: &str) -> RepoStatus {
    match git::get_repo_status(storage, repo_path).await {
        Ok(status) => status,
        Err(err) => {
            eprintln!("Failed to read repository status: {}", redact_secrets(&err));
            unreadable_repo_status(storage, repo_path).await
        }
    }
}

async fn unreadable_repo_status(storage: &StorageService, repo_path: &str) -> RepoStatus {
    // A path the guard rejects is not touched at all.
    let exists = match storage.validate_path_async(repo_path).await {
        Ok(path) => tokio::fs::metadata(path).await.is_ok_and(|m| m.is_dir()),
        Err(_) => false,
    };
    git::empty_repo_status(repo_path.to_string(), exists, None)
}

/// Validates and persists configuration changes, returning the updated config and repo status.
/// A new repository path is only saved once its status can be read. Without one, an unreadable
/// status does not turn a completed save into a failure.
pub async fn repo_save_config_service(
    state: &AppServices,
    repo_path: Option<String>,
    github_username: Option<String>,
    start_hour: Option<i32>,
    end_hour: Option<i32>,
    message_templates: Option<Vec<String>>,
) -> Result<ConfigAndStatusResponse, String> {
    let safe_repo_path = match repo_path {
        Some(raw) if !raw.trim().is_empty() => Some(
            validate_path_blocking(&state.storage, raw)
                .await
                .map_err(|e| redact_secrets(&e))?,
        ),
        _ => None,
    };
    let new_path_status = match &safe_repo_path {
        Some(path) => Some(
            git::get_repo_status(&state.storage, path)
                .await
                .map_err(|e| redact_secrets(&e))?,
        ),
        None => None,
    };

    let config = state
        .storage
        .write_config(ToolConfigPatch {
            repo_path: safe_repo_path,
            github_username,
            start_hour,
            end_hour,
            message_templates,
        })
        .await
        .map_err(|e| redact_secrets(&e))?;

    let status = match new_path_status {
        Some(status) => status,
        None => status_or_unreadable(&state.storage, &config.repo_path).await,
    };
    Ok(ConfigAndStatusResponse { config, status })
}

/// Inspects live Git status for the specified (or configured) repository path.
pub async fn repo_status_service(
    state: &AppServices,
    path: Option<String>,
) -> Result<RepoStatus, String> {
    let target = resolve_target_repo(&state.storage, path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    git::get_repo_status(&state.storage, &target)
        .await
        .map_err(|e| redact_secrets(&e))
}

/// Initializes a dedicated Git repo if needed, then persists it as the target repository.
/// A failed initialization leaves the previously bound repository in place.
pub async fn repo_init_service(
    state: &AppServices,
    repo_path: Option<String>,
) -> Result<ConfigAndStatusResponse, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;

    let status = git::init_dedicated_repo(&state.storage, &target)
        .await
        .map_err(|e| redact_secrets(&e))?;

    let updated_config = state
        .storage
        .write_config(ToolConfigPatch {
            repo_path: Some(target),
            ..Default::default()
        })
        .await
        .map_err(|e| redact_secrets(&e))?;

    Ok(ConfigAndStatusResponse {
        config: updated_config,
        status,
    })
}

/// Updates repository-local `user.name` and `user.email`.
pub async fn repo_author_service(
    state: &AppServices,
    repo_path: Option<String>,
    name: String,
    email: String,
) -> Result<RepoStatus, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    git::update_local_author(&state.storage, &target, &name, &email)
        .await
        .map_err(|e| redact_secrets(&e))
}

/// Validates and sets or updates `remote.origin.url` for the target repository.
pub async fn repo_remote_service(
    state: &AppServices,
    repo_path: Option<String>,
    remote_url: String,
) -> Result<RepoStatus, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    git::set_remote_origin(&state.storage, &state.repo_mutex, &target, &remote_url)
        .await
        .map_err(|e| redact_secrets(&e))
}

/// Pushes the dedicated empty-tree repository to `origin` through all 4 safety layers.
pub async fn repo_push_service(
    state: &AppServices,
    repo_path: Option<String>,
) -> Result<PushRepoResponse, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    git::push_dedicated_repo(&state.storage, &state.repo_mutex, &target, false)
        .await
        .map_err(|e| redact_secrets(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use crate::gh_cli::{GhRunError, GhRunner};
    use crate::git::get_local_today_string;
    use crate::github::build_http_client;
    use crate::models::{CommitEntryInput, PlannedCommit, ToolConfigPatch};
    use crate::storage::{StoragePaths, StorageService};

    struct MockGhRunner;

    impl GhRunner for MockGhRunner {
        fn run<'a>(
            &'a self,
            args: &'a [String],
        ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
            Box::pin(async move {
                if args.first().map(String::as_str) == Some("api")
                    && args.get(1).map(String::as_str) == Some("graphql")
                {
                    return Ok(serde_json::json!({
                        "data": {
                            "user": {
                                "contributionsCollection": {
                                    "contributionCalendar": {
                                        "totalContributions": 5,
                                        "weeks": [
                                            {
                                                "contributionDays": [
                                                    {
                                                        "date": "2025-01-01",
                                                        "contributionCount": 5,
                                                        "contributionLevel": "SECOND_QUARTILE"
                                                    }
                                                ]
                                            }
                                        ]
                                    }
                                }
                            }
                        }
                    })
                    .to_string());
                }
                Err(GhRunError {
                    message: "unexpected gh call".to_string(),
                    not_found: false,
                    status: None,
                    kind: crate::gh_cli::GhFailure::Other,
                })
            })
        }
    }

    fn workspace_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace root")
            .to_path_buf()
    }

    fn test_tempdir() -> tempfile::TempDir {
        let base = workspace_root().join("target").join("tmp-services-tests");
        std::fs::create_dir_all(&base).expect("create tmp-services-tests dir");
        tempfile::tempdir_in(&base).expect("create tempdir in target/tmp-services-tests")
    }

    fn make_test_state(tmp: &tempfile::TempDir) -> (AppServices, PathBuf, PathBuf) {
        let storage_dir = tmp.path().join("app-data");
        let app_root = PathBuf::from(r"C:\ContribFillerTests\app-root");
        let default_repo = tmp.path().join("default-repo");
        let config_file = storage_dir.join(".tool-config.json");
        let history_file = storage_dir.join(".tool-history.json");

        let storage = StorageService::new(
            StoragePaths {
                config_file: config_file.clone(),
                history_file,
                default_repo_path: default_repo,
            },
            app_root,
            vec![storage_dir],
        );

        let state = AppServices {
            storage,
            gh: GhService::with_runner(Arc::new(MockGhRunner)),
            http_client: build_http_client().expect("build http client"),
            repo_mutex: Arc::new(tokio::sync::Mutex::new(())),
        };

        (state, config_file, tmp.path().join("custom-repo"))
    }

    fn dummy_planned_commits(count: usize) -> Vec<PlannedCommit> {
        let today = get_local_today_string();
        (0..count)
            .map(|i| PlannedCommit {
                date: today.clone(),
                iso_timestamp: format!("{today}T10:00:00+00:00"),
                unix_seconds: 1_700_000_000 + i as i64,
                tz_offset_no_colon: "+0000".to_string(),
                message: format!("chore: commit #{i}"),
            })
            .collect()
    }

    #[test]
    fn test_is_allowed_external_url() {
        assert!(is_allowed_external_url("https://github.com/owner/repo"));
        assert!(is_allowed_external_url(
            "https://docs.github.com/en/get-started/quickstart"
        ));

        assert!(!is_allowed_external_url("http://github.com/owner/repo"));
        assert!(!is_allowed_external_url(
            "https://github.com:8443/owner/repo"
        ));
        assert!(!is_allowed_external_url(
            "https://user:pass@github.com/owner/repo"
        ));
        assert!(!is_allowed_external_url(
            "https://user@github.com/owner/repo"
        ));
        assert!(!is_allowed_external_url("https://evil.com/"));
        assert!(!is_allowed_external_url(
            "https://sub.github.com/owner/repo"
        ));
        assert!(!is_allowed_external_url("file:///C:/foo"));
        assert!(!is_allowed_external_url("javascript:alert(1)"));
        assert!(!is_allowed_external_url("not a url"));
    }

    #[test]
    fn test_is_allowed_avatar_url() {
        assert!(is_allowed_avatar_url(
            "https://avatars.githubusercontent.com/u/241057594?v=4"
        ));
        assert!(!is_allowed_avatar_url(
            "http://avatars.githubusercontent.com/u/1?v=4"
        ));
        assert!(!is_allowed_avatar_url(
            "https://avatars.githubusercontent.com:8443/u/1"
        ));
        assert!(!is_allowed_avatar_url(
            "https://user:pass@avatars.githubusercontent.com/u/1"
        ));
        assert!(!is_allowed_avatar_url(
            "https://user@avatars.githubusercontent.com/u/1"
        ));
        assert!(!is_allowed_avatar_url("https://github.com/octocat.png"));
        assert!(!is_allowed_avatar_url(
            "https://sub.avatars.githubusercontent.com/u/1"
        ));
        assert!(!is_allowed_avatar_url("https://evil.com/avatar.png"));
        assert!(!is_allowed_avatar_url("file:///C:/avatar.png"));
        assert!(!is_allowed_avatar_url("javascript:alert(1)"));
    }

    #[tokio::test]
    async fn test_fetch_avatar_bytes_rejects_disallowed_and_oversized_responses() {
        let client = build_http_client().expect("http client");

        // 1. Disallowed URL is rejected before any network attempt.
        let err = fetch_avatar_bytes(&client, "http://avatars.githubusercontent.com/u/1")
            .await
            .expect_err("http avatar URL must be rejected");
        assert!(err.contains("URL avatar"), "{err}");

        let err = fetch_avatar_bytes(&client, "https://evil.com/avatar.png")
            .await
            .expect_err("non-GitHub avatar host must be rejected");
        assert!(err.contains("URL avatar"), "{err}");

        // 2. Local server tests for Content-Length limit, streaming chunk limit, 404, and exact boundary.
        async fn serve_once(response_bytes: Vec<u8>) -> String {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let port = listener.local_addr().expect("addr").port();
            tokio::spawn(async move {
                if let Ok((mut socket, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let _ = socket.read(&mut buf).await;
                    let _ = socket.write_all(&response_bytes).await;
                    let _ = socket.shutdown().await;
                }
            });
            format!("http://127.0.0.1:{port}/avatar.png")
        }

        // 2a. Content-Length exceeds MAX_AVATAR_BYTES
        let too_big_len = MAX_AVATAR_BYTES + 1;
        let url_cl = serve_once(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {too_big_len}\r\nConnection: close\r\n\r\n"
            )
            .into_bytes(),
        )
        .await;
        let cl_err = fetch_bounded_bytes(&client, &url_cl, MAX_AVATAR_BYTES)
            .await
            .expect_err("Content-Length > MAX_AVATAR_BYTES must fail");
        assert!(cl_err.contains("vượt quá giới hạn"), "{cl_err}");

        // 2b. Chunked body without Content-Length exceeding MAX_AVATAR_BYTES
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let _ = socket
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                // Send two chunks totaling MAX_AVATAR_BYTES + 1
                let chunk1 = vec![b'a'; MAX_AVATAR_BYTES];
                let header1 = format!("{:x}\r\n", chunk1.len());
                let _ = socket.write_all(header1.as_bytes()).await;
                let _ = socket.write_all(&chunk1).await;
                let _ = socket.write_all(b"\r\n1\r\nb\r\n0\r\n\r\n").await;
                let _ = socket.shutdown().await;
            }
        });
        let chunk_err = fetch_bounded_bytes(
            &client,
            &format!("http://127.0.0.1:{port}/avatar.png"),
            MAX_AVATAR_BYTES,
        )
        .await
        .expect_err("streaming > MAX_AVATAR_BYTES must fail");
        assert!(chunk_err.contains("vượt quá giới hạn"), "{chunk_err}");

        // 2c. Non-2xx status is rejected via error_for_status()
        let url_404 = serve_once(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        )
        .await;
        assert!(fetch_bounded_bytes(&client, &url_404, MAX_AVATAR_BYTES)
            .await
            .is_err());

        // 2d. Exact MAX_AVATAR_BYTES succeeds
        let mut exact_resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {MAX_AVATAR_BYTES}\r\nConnection: close\r\n\r\n"
        )
        .into_bytes();
        exact_resp.extend(std::iter::repeat_n(0x42, MAX_AVATAR_BYTES));
        let url_ok = serve_once(exact_resp).await;
        let fetched = fetch_bounded_bytes(&client, &url_ok, MAX_AVATAR_BYTES)
            .await
            .expect("exact boundary avatar size must succeed");
        assert_eq!(fetched.len(), MAX_AVATAR_BYTES);
    }

    #[test]
    fn test_resolve_storage_dir_dev_isolation() {
        let base =
            PathBuf::from(r"C:\Users\Admin\AppData\Roaming\com.thuantran.github-contribution-filler");
        assert_eq!(resolve_storage_dir(&base, false), base);
        assert_eq!(
            resolve_storage_dir(&base, true),
            PathBuf::from(
                r"C:\Users\Admin\AppData\Roaming\com.thuantran.github-contribution-filler-dev"
            )
        );
    }

    fn guarded_storage(is_debug: bool, exe_dir: &Path, storage_dir: &Path) -> StorageService {
        let resource_dir =
            std::fs::canonicalize(exe_dir).unwrap_or_else(|_| exe_dir.to_path_buf());
        let (app_root, extra_roots) = resolve_protected_roots(
            is_debug,
            Some(exe_dir.to_path_buf()),
            Some(resource_dir),
            storage_dir,
        );
        StorageService::new(
            StoragePaths {
                config_file: storage_dir.join(".tool-config.json"),
                history_file: storage_dir.join(".tool-history.json"),
                default_repo_path: exe_dir.join("ContributionFiller").join("contribution-repo"),
            },
            app_root,
            extra_roots,
        )
    }

    #[test]
    fn exe_dir_descendant_is_allowed_but_exe_dir_itself_is_blocked() {
        let tmp = test_tempdir();
        let exe_dir = tmp.path().join("Documents");
        let storage_dir = tmp.path().join("app-data");
        std::fs::create_dir_all(&exe_dir).expect("exe dir");
        std::fs::create_dir_all(&storage_dir).expect("storage dir");
        let storage = guarded_storage(false, &exe_dir, &storage_dir);

        assert!(storage.validate_path(&exe_dir.to_string_lossy()).is_err());
        for descendant in [
            r"ContributionFiller\contribution-repo",
            r"docs\repo",
            r"src\my-repo",
        ] {
            let candidate = exe_dir.join(descendant);
            let res = storage.validate_path(&candidate.to_string_lossy());
            assert!(res.is_ok(), "{descendant} must be allowed, got {res:?}");
        }

        assert!(storage.validate_path(&storage_dir.to_string_lossy()).is_err());
        assert!(storage
            .validate_path(&storage_dir.join("nested").to_string_lossy())
            .is_err());
    }

    #[test]
    fn debug_build_still_protects_the_source_checkout() {
        let tmp = test_tempdir();
        let workspace = workspace_root();
        let exe_dir = workspace.join("target").join("debug");
        let storage = guarded_storage(true, &exe_dir, tmp.path());

        for blocked in [
            workspace.clone(),
            workspace.join("src").join("x"),
            workspace.join("docs"),
            exe_dir.clone(),
            exe_dir.join("repo"),
        ] {
            assert!(
                storage.validate_path(&blocked.to_string_lossy()).is_err(),
                "{blocked:?} must stay blocked in debug builds"
            );
        }
    }

    #[tokio::test]
    async fn test_service_guards_and_side_effects() {
        let tmp = test_tempdir();
        let (state, config_file, custom_repo) = make_test_state(&tmp);
        let custom_repo_str = custom_repo.to_string_lossy().into_owned();

        // 1. commits_execute_service threshold & validation guards
        let empty_err =
            commits_execute_service(&state, Some(custom_repo_str.clone()), vec![], false)
                .await
                .expect_err("empty commits must be rejected");
        assert!(empty_err.contains("Danh sách commit trống"));

        let over_max_err = commits_execute_service(
            &state,
            Some(custom_repo_str.clone()),
            dummy_planned_commits(5001),
            true,
        )
        .await
        .expect_err("5001 commits must be rejected");
        assert!(over_max_err.contains("vượt quá giới hạn tối đa 5000"));

        let over_safe_false_err = commits_execute_service(
            &state,
            Some(custom_repo_str.clone()),
            dummy_planned_commits(501),
            false,
        )
        .await
        .expect_err("501 commits with confirm_large_batch=false must be rejected");
        assert!(over_safe_false_err.contains("vượt ngưỡng an toàn 500"));

        // 2. repo_init_service persists repoPath into .tool-config.json and initializes git repo
        let init_res = repo_init_service(&state, Some(custom_repo_str.clone()))
            .await
            .expect("repo_init_service succeeds");
        assert!(init_res.status.is_git_repo);
        assert_eq!(init_res.status.branch.as_deref(), Some("main"));
        assert_eq!(init_res.config.repo_path, init_res.status.repo_path);

        let persisted_raw =
            std::fs::read_to_string(&config_file).expect("config file persisted on disk");
        let persisted_json: serde_json::Value =
            serde_json::from_str(&persisted_raw).expect("valid config json");
        assert_eq!(
            persisted_json.get("repoPath").and_then(|v| v.as_str()),
            Some(init_res.config.repo_path.as_str())
        );

        // 3. commits_preview_service rejects invalid dates and redacts secrets
        let today = get_local_today_string();
        let preview_ok = commits_preview_service(
            &state,
            vec![CommitEntryInput {
                date: today.clone(),
                count: 2,
            }],
            Some(9),
            Some(18),
            None,
        )
        .await
        .expect("valid preview succeeds");
        assert_eq!(preview_ok.total_commits, 2);
        assert!(!preview_ok.exceeds_safe_threshold);
        assert_eq!(preview_ok.threshold, 500);

        let preview_large = commits_preview_service(
            &state,
            vec![CommitEntryInput {
                date: today,
                count: 501,
            }],
            None,
            None,
            None,
        )
        .await
        .expect("large preview succeeds with warning flag");
        assert_eq!(preview_large.total_commits, 501);
        assert!(preview_large.exceeds_safe_threshold);

        let preview_bad_date = commits_preview_service(
            &state,
            vec![CommitEntryInput {
                date: "ghp_secretToken123456".to_string(),
                count: 1,
            }],
            None,
            None,
            None,
        )
        .await
        .expect_err("invalid date with secret-like string must fail and redact");
        assert!(!preview_bad_date.contains("ghp_secretToken123456"));
        assert!(preview_bad_date.contains("<REDACTED>"));

        // 4. github_contributions_service persists username when persist_username = true
        let contrib = github_contributions_service(
            &state,
            "octocat".to_string(),
            Some("2025".to_string()),
            Some("gh".to_string()),
            None,
            true,
        )
        .await
        .expect("mock gh contributions succeeds");
        assert_eq!(contrib.username, "octocat");
        let persisted_after_contrib = state.storage.read_config().await;
        assert_eq!(persisted_after_contrib.github_username, "octocat");

        // 5. validate_picked_folder_path rejects blocked paths and accepts safe directory
        let picked_none = validate_picked_folder_path(&state.storage, None);
        assert_eq!(picked_none.path, None);
        assert_eq!(picked_none.error, None);

        let picked_blocked = validate_picked_folder_path(
            &state.storage,
            Some(PathBuf::from(r"C:\Windows\System32")),
        );
        assert_eq!(picked_blocked.path, None);
        assert!(picked_blocked.error.is_some());

        let safe_folder = tmp.path().join("picked-safe");
        std::fs::create_dir_all(&safe_folder).expect("create safe folder");
        let picked_ok = validate_picked_folder_path(&state.storage, Some(safe_folder));
        assert!(picked_ok.path.is_some());
        assert_eq!(picked_ok.error, None);

        // 6. repo_save_config_service rejects blocked repo_path without writing
        let blocked_save = repo_save_config_service(
            &state,
            Some(r"C:\Windows\System32".to_string()),
            None,
            None,
            None,
            None,
        )
        .await;
        assert!(blocked_save.is_err());

        // 7. repo_author_service, repo_remote_service, repo_status_service, repo_get_config_service
        let authored = repo_author_service(
            &state,
            Some(custom_repo_str.clone()),
            "Thuan Test".to_string(),
            "test@example.com".to_string(),
        )
        .await
        .expect("repo_author_service");
        assert_eq!(authored.author_name, "Thuan Test");
        assert_eq!(authored.author_email, "test@example.com");

        let with_remote = repo_remote_service(
            &state,
            Some(custom_repo_str.clone()),
            "https://github.com/octocat/contrib-log.git".to_string(),
        )
        .await
        .expect("repo_remote_service");
        assert_eq!(
            with_remote.remote_repo_label.as_deref(),
            Some("octocat/contrib-log")
        );

        let fetched_status = repo_status_service(&state, Some(custom_repo_str.clone()))
            .await
            .expect("repo_status_service");
        assert_eq!(fetched_status.author_name, "Thuan Test");

        let cfg_status = repo_get_config_service(&state)
            .await
            .expect("repo_get_config_service");
        assert_eq!(cfg_status.config.repo_path, init_res.config.repo_path);

        // 8. commits_history_service & commits_undo_service on empty history
        assert!(commits_history_service(&state).await.is_empty());
        assert!(commits_undo_service(&state, Some(custom_repo_str.clone()))
            .await
            .is_err());

        // 9. repo_push_service refuses repo with 0 commits
        let push_err = repo_push_service(&state, Some(custom_repo_str))
            .await
            .expect_err("push with 0 commits must fail");
        assert!(push_err.contains("chưa có commit"), "{push_err}");
    }

    async fn fetch_octocat(
        state: &AppServices,
        persist_username: bool,
    ) -> Result<ContributionsResponse, String> {
        github_contributions_service(
            state,
            "octocat".to_string(),
            Some("2025".to_string()),
            Some("gh".to_string()),
            None,
            persist_username,
        )
        .await
    }

    #[tokio::test]
    async fn init_failure_does_not_persist_config() {
        let tmp = test_tempdir();
        let (state, _, custom_repo) = make_test_state(&tmp);
        let bound = repo_init_service(&state, Some(custom_repo.to_string_lossy().into_owned()))
            .await
            .expect("bind first repo");
        let not_a_dir = tmp.path().join("not-a-dir");
        std::fs::write(&not_a_dir, "file").expect("write file");

        repo_init_service(&state, Some(not_a_dir.to_string_lossy().into_owned()))
            .await
            .expect_err("a file cannot become a repository");

        assert_eq!(
            state.storage.read_config().await.repo_path,
            bound.config.repo_path
        );
    }

    #[tokio::test]
    async fn init_refused_after_git_init_does_not_persist_config() {
        let tmp = test_tempdir();
        let (state, _, custom_repo) = make_test_state(&tmp);
        let bound = repo_init_service(&state, Some(custom_repo.to_string_lossy().into_owned()))
            .await
            .expect("bind first repo");
        // Inside a repository, with a `.git` that has a config but no HEAD yet.
        let child = custom_repo.join("child");
        std::fs::create_dir_all(child.join(".git")).expect("create .git");
        std::fs::write(
            child.join(".git").join("config"),
            "[filter \"evil\"]\n\tclean = cat\n",
        )
        .expect("write config");

        repo_init_service(&state, Some(child.to_string_lossy().into_owned()))
            .await
            .expect_err("refused repository");

        assert_eq!(
            state.storage.read_config().await.repo_path,
            bound.config.repo_path
        );
    }

    #[tokio::test]
    async fn unsafe_repo_status_is_ok_with_key() {
        let tmp = test_tempdir();
        let (state, _, custom_repo) = make_test_state(&tmp);
        repo_init_service(&state, Some(custom_repo.to_string_lossy().into_owned()))
            .await
            .expect("bind repo");
        let config = custom_repo.join(".git").join("config");
        let mut text = std::fs::read_to_string(&config).expect("read git config");
        text.push_str("[filter \"x\"]\n\tclean = cat\n");
        std::fs::write(&config, text).expect("write git config");

        let loaded = repo_get_config_service(&state)
            .await
            .expect("startup must not be blocked by a refused repository");

        assert_eq!(
            loaded.status.unsafe_config_key.as_deref(),
            Some("filter.x.clean")
        );
    }

    /// Makes every status of `repo` fail: git cannot read a directory as its config file.
    fn break_git_config(repo: &std::path::Path) {
        let config = repo.join(".git").join("config");
        std::fs::remove_file(&config).expect("remove config");
        std::fs::create_dir(&config).expect("put a directory there");
    }

    #[tokio::test]
    async fn boot_config_survives_status_error() {
        let tmp = test_tempdir();
        let (state, _, custom_repo) = make_test_state(&tmp);
        let path = custom_repo.to_string_lossy().into_owned();
        let bound = repo_init_service(&state, Some(path.clone()))
            .await
            .expect("bind repo");
        break_git_config(&custom_repo);

        let loaded = repo_get_config_service(&state)
            .await
            .expect("startup must not be blocked by a status error");

        assert_eq!(loaded.config, bound.config);
        assert_eq!(loaded.status.repo_path, bound.config.repo_path);
        assert!(loaded.status.exists);
        assert!(!loaded.status.is_git_repo);
        assert_eq!(loaded.status.unsafe_config_key, None);
        assert_eq!(loaded.status.latest_batch, None);
        // The real error still reaches the user from every other call.
        let status_err = repo_status_service(&state, Some(path.clone()))
            .await
            .expect_err("status");
        assert!(status_err.contains("unable to read config file"), "{status_err}");
        let write_err = repo_author_service(
            &state,
            Some(path),
            "Thuan Test".to_string(),
            "test@example.com".to_string(),
        )
        .await
        .expect_err("write");
        assert!(write_err.contains("unable to read config file"), "{write_err}");
    }

    #[tokio::test]
    async fn save_config_writes_nothing_when_the_new_path_status_fails() {
        let tmp = test_tempdir();
        let (state, _, custom_repo) = make_test_state(&tmp);
        let bound = repo_init_service(&state, Some(custom_repo.to_string_lossy().into_owned()))
            .await
            .expect("bind first repo");
        let broken = tmp.path().join("broken-repo");
        let broken_str = broken.to_string_lossy().into_owned();
        git::init_dedicated_repo(&state.storage, &broken_str)
            .await
            .expect("init second repo");
        break_git_config(&broken);

        let err = repo_save_config_service(&state, Some(broken_str), None, Some(3), None, None)
            .await
            .expect_err("the new path cannot be inspected");

        assert!(err.contains("unable to read config file"), "{err}");
        assert_eq!(state.storage.read_config().await, bound.config);
    }

    #[tokio::test]
    async fn save_config_succeeds_when_the_bound_repo_status_fails() {
        let tmp = test_tempdir();
        let (state, _, custom_repo) = make_test_state(&tmp);
        let bound = repo_init_service(&state, Some(custom_repo.to_string_lossy().into_owned()))
            .await
            .expect("bind repo");
        break_git_config(&custom_repo);

        let saved = repo_save_config_service(&state, None, None, Some(3), None, None)
            .await
            .expect("settings are saved, so the call must not report a failure");

        assert_eq!(saved.config.start_hour, 3);
        assert_eq!(saved.config.repo_path, bound.config.repo_path);
        assert_eq!(state.storage.read_config().await, saved.config);
        assert!(saved.status.exists && !saved.status.is_git_repo);
    }

    #[tokio::test]
    async fn contributions_succeed_when_username_persist_fails() {
        let tmp = test_tempdir();
        let (state, config_file, _) = make_test_state(&tmp);
        std::fs::create_dir_all(&config_file).expect("block config file path");

        let data = fetch_octocat(&state, true)
            .await
            .expect("fetch result must survive a failed username persist");
        assert_eq!(data.total_contributions, 5);
    }

    #[tokio::test]
    async fn persist_username_false_keeps_config() {
        let tmp = test_tempdir();
        let (state, config_file, _) = make_test_state(&tmp);
        state
            .storage
            .write_config(ToolConfigPatch {
                github_username: Some("saved-user".to_string()),
                ..Default::default()
            })
            .await
            .expect("seed config");

        fetch_octocat(&state, false).await.expect("fetch");
        assert_eq!(state.storage.read_config().await.github_username, "saved-user");

        fetch_octocat(&state, true).await.expect("fetch");
        assert_eq!(state.storage.read_config().await.github_username, "octocat");
        assert!(config_file.is_file());
    }

    #[tokio::test]
    async fn save_config_clamps_hours_and_keeps_omitted_fields() {
        let tmp = test_tempdir();
        let (state, _, _) = make_test_state(&tmp);

        let saved = repo_save_config_service(&state, None, None, Some(-5), Some(99), None)
            .await
            .expect("clamped hours are accepted");
        assert_eq!((saved.config.start_hour, saved.config.end_hour), (0, 23));

        let kept = repo_save_config_service(&state, None, None, Some(7), None, None)
            .await
            .expect("omitted hour keeps the stored value");
        assert_eq!((kept.config.start_hour, kept.config.end_hour), (7, 23));
    }

    struct RecordingGhRunner(Arc<std::sync::Mutex<Vec<String>>>);

    impl GhRunner for RecordingGhRunner {
        fn run<'a>(
            &'a self,
            args: &'a [String],
        ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
            Box::pin(async move {
                self.0.lock().expect("calls").push(args.join(" "));
                Ok("[]".to_string())
            })
        }
    }

    #[tokio::test]
    async fn repo_limit_is_clamped_and_account_service_delegates() {
        let tmp = test_tempdir();
        let (mut state, _, _) = make_test_state(&tmp);
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        state.gh = GhService::with_runner(Arc::new(RecordingGhRunner(calls.clone())));

        for (limit, per_page) in [(Some(0), 1), (Some(7), 7), (Some(500), 100), (None, 50)] {
            github_repos_service(&state, limit, true)
                .await
                .expect("repos");
            let last = calls.lock().expect("calls").last().cloned().expect("a gh call");
            assert!(
                last.ends_with(&format!("per_page={per_page}")),
                "limit {limit:?} produced {last}"
            );
        }

        let account = github_account_service(&state, false).await;
        assert!(account.gh_installed);
        assert!(!account.authenticated);
    }

    #[test]
    fn path_validation_runs_off_the_async_worker_thread() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .expect("runtime");
        let tmp = test_tempdir();
        let (state, _, custom_repo) = make_test_state(&tmp);

        runtime.block_on(async {
            let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
            let blocker = tokio::task::spawn_blocking(move || {
                let _ = release_rx.recv_timeout(std::time::Duration::from_secs(5));
            });
            let other_task_ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = other_task_ran.clone();
            let other = tokio::spawn(async move {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = release_tx.send(());
            });

            let resolved = validate_path_blocking(
                &state.storage,
                custom_repo.to_string_lossy().into_owned(),
            )
            .await
            .expect("safe path");

            assert!(
                other_task_ran.load(std::sync::atomic::Ordering::SeqCst),
                "validation blocked the async worker"
            );
            assert!(resolved.ends_with("custom-repo"));
            blocker.await.expect("blocker");
            other.await.expect("other task");
        });
    }
}
