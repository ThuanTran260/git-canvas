use std::path::PathBuf;

use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::git::{self, MAX_COMMITS_PER_BATCH, SAFE_BATCH_WARNING_THRESHOLD};
use crate::github;
use crate::models::{
    CommitEntryInput, ConfigAndStatusResponse, ContributionsResponse, ExecuteResponse,
    GitHubAccountStatus, HistoryResponse, PickFolderResponse, PlannedCommit, PreviewResponse,
    PushRepoResponse, ReposResponse, StatusResponse, ToolConfigPatch, UndoResponse,
};
use crate::path_guard::redact_secrets;
use crate::storage::StorageService;
use crate::AppState;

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
async fn validate_path_blocking(
    storage: &StorageService,
    raw: String,
) -> Result<String, String> {
    let storage = storage.clone();
    tokio::task::spawn_blocking(move || {
        storage
            .validate_path(&raw)
            .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| format!("Không thể kiểm tra đường dẫn repository: {e}"))?
}

pub(crate) fn validate_picked_folder_path(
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
            error: Some("Đường dẫn thư mục chứa ký tự không hợp lệ.".to_string()),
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

/// JavaScript numbers may be fractional; truncate them instead of failing IPC deserialization.
fn truncate_hour(hour: Option<f64>) -> Option<i32> {
    hour.map(|h| h.trunc() as i32)
}

/// Saving the config mirrors Express: a fractional hour is an input error, not rounded.
fn integer_hour(hour: Option<f64>, field: &str) -> Result<Option<i32>, String> {
    if hour.is_some_and(|h| h.fract() != 0.0) {
        return Err(format!("Giá trị {field} phải là số nguyên."));
    }
    Ok(truncate_hour(hour))
}

pub(crate) async fn github_repos_impl(
    state: &AppState,
    limit: Option<f64>,
    force_refresh: Option<bool>,
) -> Result<ReposResponse, String> {
    // The float cast truncates and saturates (negatives become 0); `list_repos` clamps to 1..=100.
    let limit = limit.map(|l| l as usize);
    let repos = state
        .gh
        .list_repos(limit, force_refresh.unwrap_or(false))
        .await
        .map_err(|e| redact_secrets(&e))?;
    Ok(ReposResponse { repos })
}

pub(crate) async fn preview_commits_impl(
    state: &AppState,
    entries: Vec<CommitEntryInput>,
    start_hour: Option<f64>,
    end_hour: Option<f64>,
    message_templates: Option<Vec<String>>,
) -> Result<PreviewResponse, String> {
    let config = state.storage.read_config().await;
    let start_h = truncate_hour(start_hour)
        .map(|h| h.clamp(0, 23) as u8)
        .unwrap_or(config.start_hour);
    let end_h = truncate_hour(end_hour)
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

pub(crate) async fn execute_commits_impl(
    state: &AppState,
    repo_path: Option<String>,
    commits: Vec<PlannedCommit>,
    confirm_large_batch: Option<bool>,
) -> Result<ExecuteResponse, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;

    if commits.is_empty() {
        return Err("Danh sách commit trống.".to_string());
    }
    if commits.len() > MAX_COMMITS_PER_BATCH {
        return Err(format!(
            "Số lượng commit ({}) vượt quá giới hạn tối đa {} commit mỗi đợt.",
            commits.len(),
            MAX_COMMITS_PER_BATCH
        ));
    }
    if commits.len() > SAFE_BATCH_WARNING_THRESHOLD && !confirm_large_batch.unwrap_or(false) {
        return Err(format!(
            "Số lượng commit ({}) vượt ngưỡng an toàn {}. Vui lòng xác nhận trước khi tạo.",
            commits.len(),
            SAFE_BATCH_WARNING_THRESHOLD
        ));
    }

    let (batch, status) =
        git::execute_commit_plan(&state.storage, &state.repo_mutex, &target, commits)
            .await
            .map_err(|e| redact_secrets(&e))?;

    Ok(ExecuteResponse { batch, status })
}

pub(crate) async fn undo_commits_impl(
    state: &AppState,
    repo_path: Option<String>,
) -> Result<UndoResponse, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;

    let (undone_batch, status) =
        git::undo_last_batch(&state.storage, &state.repo_mutex, &target)
            .await
            .map_err(|e| redact_secrets(&e))?;

    Ok(UndoResponse {
        undone_batch,
        status,
    })
}

pub(crate) async fn fetch_github_contributions_impl(
    state: &AppState,
    username: String,
    year: Option<String>,
    auth_mode: Option<String>,
    token: Option<String>,
    persist_username: Option<bool>,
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

    if persist_username.unwrap_or(true) {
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

pub(crate) async fn init_repo_impl(
    state: &AppState,
    repo_path: Option<String>,
) -> Result<ConfigAndStatusResponse, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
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

    let status = git::init_dedicated_repo(&state.storage, &updated_config.repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;

    Ok(ConfigAndStatusResponse {
        config: updated_config,
        status,
    })
}

#[tauri::command]
pub async fn commits_preview(
    state: State<'_, AppState>,
    entries: Vec<CommitEntryInput>,
    start_hour: Option<f64>,
    end_hour: Option<f64>,
    message_templates: Option<Vec<String>>,
) -> Result<PreviewResponse, String> {
    preview_commits_impl(&state, entries, start_hour, end_hour, message_templates).await
}

#[tauri::command]
pub async fn commits_execute(
    state: State<'_, AppState>,
    repo_path: Option<String>,
    commits: Vec<PlannedCommit>,
    confirm_large_batch: Option<bool>,
) -> Result<ExecuteResponse, String> {
    execute_commits_impl(&state, repo_path, commits, confirm_large_batch).await
}

#[tauri::command]
pub async fn commits_undo(
    state: State<'_, AppState>,
    repo_path: Option<String>,
) -> Result<UndoResponse, String> {
    undo_commits_impl(&state, repo_path).await
}

#[tauri::command]
pub async fn commits_history(state: State<'_, AppState>) -> Result<HistoryResponse, String> {
    let history = state.storage.read_history().await;
    Ok(HistoryResponse { history })
}

#[tauri::command]
pub async fn github_account(
    state: State<'_, AppState>,
    force_refresh: Option<bool>,
) -> Result<GitHubAccountStatus, String> {
    Ok(state
        .gh
        .get_account_status(force_refresh.unwrap_or(false))
        .await)
}

#[tauri::command]
pub async fn github_repos(
    state: State<'_, AppState>,
    limit: Option<f64>,
    force_refresh: Option<bool>,
) -> Result<ReposResponse, String> {
    github_repos_impl(&state, limit, force_refresh).await
}

#[tauri::command]
pub async fn github_contributions(
    state: State<'_, AppState>,
    username: String,
    year: Option<String>,
    auth_mode: Option<String>,
    token: Option<String>,
    persist_username: Option<bool>,
) -> Result<ContributionsResponse, String> {
    fetch_github_contributions_impl(&state, username, year, auth_mode, token, persist_username)
        .await
}

#[tauri::command]
pub async fn repo_get_config(
    state: State<'_, AppState>,
) -> Result<ConfigAndStatusResponse, String> {
    let config = state.storage.read_config().await;
    let status = git::get_repo_status(&state.storage, &config.repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    Ok(ConfigAndStatusResponse { config, status })
}

pub(crate) async fn save_config_impl(
    state: &AppState,
    repo_path: Option<String>,
    github_username: Option<String>,
    start_hour: Option<f64>,
    end_hour: Option<f64>,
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
    let start_hour = integer_hour(start_hour, "startHour")?;
    let end_hour = integer_hour(end_hour, "endHour")?;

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

    let status = git::get_repo_status(&state.storage, &config.repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    Ok(ConfigAndStatusResponse { config, status })
}

#[tauri::command]
pub async fn repo_save_config(
    state: State<'_, AppState>,
    repo_path: Option<String>,
    github_username: Option<String>,
    start_hour: Option<f64>,
    end_hour: Option<f64>,
    message_templates: Option<Vec<String>>,
) -> Result<ConfigAndStatusResponse, String> {
    save_config_impl(
        &state,
        repo_path,
        github_username,
        start_hour,
        end_hour,
        message_templates,
    )
    .await
}

#[tauri::command]
pub async fn repo_status(
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<StatusResponse, String> {
    let target = resolve_target_repo(&state.storage, path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    let status = git::get_repo_status(&state.storage, &target)
        .await
        .map_err(|e| redact_secrets(&e))?;
    Ok(StatusResponse { status })
}

#[tauri::command]
pub async fn repo_init(
    state: State<'_, AppState>,
    repo_path: Option<String>,
) -> Result<ConfigAndStatusResponse, String> {
    init_repo_impl(&state, repo_path).await
}

#[tauri::command]
pub async fn repo_author(
    state: State<'_, AppState>,
    repo_path: Option<String>,
    name: Option<String>,
    email: Option<String>,
) -> Result<StatusResponse, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    let status = git::update_local_author(
        &state.storage,
        &target,
        name.as_deref().unwrap_or(""),
        email.as_deref().unwrap_or(""),
    )
    .await
    .map_err(|e| redact_secrets(&e))?;
    Ok(StatusResponse { status })
}

#[tauri::command]
pub async fn repo_remote(
    state: State<'_, AppState>,
    repo_path: Option<String>,
    remote_url: Option<String>,
) -> Result<StatusResponse, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    let status = git::set_remote_origin(
        &state.storage,
        &state.repo_mutex,
        &target,
        remote_url.as_deref().unwrap_or(""),
    )
    .await
    .map_err(|e| redact_secrets(&e))?;
    Ok(StatusResponse { status })
}

#[tauri::command]
pub async fn repo_push(
    state: State<'_, AppState>,
    repo_path: Option<String>,
) -> Result<PushRepoResponse, String> {
    let target = resolve_target_repo(&state.storage, repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    git::push_dedicated_repo(&state.storage, &state.repo_mutex, &target, false)
        .await
        .map_err(|e| redact_secrets(&e))
}

#[tauri::command]
pub async fn pick_repo_folder(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<PickFolderResponse, String> {
    if window.label() != "main" {
        return Err("Untrusted IPC window".to_string());
    }

    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_parent(&window)
        .pick_folder(move |folder| {
            let _ = tx.send(folder);
        });

    let selected = rx
        .await
        .map_err(|_| "Không thể nhận kết quả chọn thư mục.".to_string())?;

    match selected {
        None => Ok(PickFolderResponse {
            path: None,
            error: None,
        }),
        Some(file_path) => match file_path.into_path() {
            Ok(path_buf) => {
                let storage = state.storage.clone();
                tokio::task::spawn_blocking(move || {
                    validate_picked_folder_path(&storage, Some(path_buf))
                })
                .await
                .map_err(|e| format!("Không thể kiểm tra thư mục đã chọn: {e}"))
            }
            Err(err) => Ok(PickFolderResponse {
                path: None,
                error: Some(redact_secrets(&format!(
                    "Đường dẫn thư mục không hợp lệ: {err}"
                ))),
            }),
        },
    }
}

#[tauri::command]
pub fn show_main_window(window: WebviewWindow) {
    if window.label() == "main" {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::path::PathBuf;
    use std::pin::Pin;
    use std::sync::Arc;

    use crate::gh_cli::{GhRunError, GhRunner, GhService};
    use crate::git::get_local_today_string;
    use crate::github::build_http_client;
    use crate::models::{CommitEntryInput, PlannedCommit};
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
                })
            })
        }
    }

    fn test_tempdir() -> tempfile::TempDir {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("tmp-commands-tests");
        std::fs::create_dir_all(&base).expect("create tmp-commands-tests dir");
        tempfile::tempdir_in(&base).expect("create tempdir in target/tmp-commands-tests")
    }

    fn make_test_state(tmp: &tempfile::TempDir) -> (AppState, PathBuf, PathBuf) {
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

        let state = AppState {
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

    #[tokio::test]
    async fn test_ipc_command_guards_and_side_effects() {
        let tmp = test_tempdir();
        let (state, config_file, custom_repo) = make_test_state(&tmp);
        let custom_repo_str = custom_repo.to_string_lossy().into_owned();

        // 1. execute_commits_impl threshold & validation guards
        let empty_err = execute_commits_impl(&state, Some(custom_repo_str.clone()), vec![], None)
            .await
            .expect_err("empty commits must be rejected");
        assert!(empty_err.contains("Danh sách commit trống"));

        let over_max_err = execute_commits_impl(
            &state,
            Some(custom_repo_str.clone()),
            dummy_planned_commits(5001),
            Some(true),
        )
        .await
        .expect_err("5001 commits must be rejected");
        assert!(over_max_err.contains("vượt quá giới hạn tối đa 5000"));

        let over_safe_none_err = execute_commits_impl(
            &state,
            Some(custom_repo_str.clone()),
            dummy_planned_commits(501),
            None,
        )
        .await
        .expect_err("501 commits without confirm_large_batch must be rejected");
        assert!(over_safe_none_err.contains("vượt ngưỡng an toàn 500"));

        let over_safe_false_err = execute_commits_impl(
            &state,
            Some(custom_repo_str.clone()),
            dummy_planned_commits(501),
            Some(false),
        )
        .await
        .expect_err("501 commits with confirm_large_batch=false must be rejected");
        assert!(over_safe_false_err.contains("vượt ngưỡng an toàn 500"));

        // 2. init_repo_impl persists repoPath into .tool-config.json and initializes git repo
        let init_res = init_repo_impl(&state, Some(custom_repo_str.clone()))
            .await
            .expect("init_repo_impl succeeds");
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

        // 3. preview_commits_impl rejects invalid dates and redacts secrets if triggered
        let today = get_local_today_string();
        let preview_ok = preview_commits_impl(
            &state,
            vec![CommitEntryInput {
                date: today.clone(),
                count: 2,
            }],
            Some(9.0),
            Some(18.0),
            None,
        )
        .await
        .expect("valid preview succeeds");
        assert_eq!(preview_ok.total_commits, 2);
        assert!(!preview_ok.exceeds_safe_threshold);
        assert_eq!(preview_ok.threshold, 500);

        let preview_large = preview_commits_impl(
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

        let preview_bad_date = preview_commits_impl(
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

        // 4. github_contributions persists only username
        let contrib = fetch_github_contributions_impl(
            &state,
            "octocat".to_string(),
            Some("2025".to_string()),
            Some("gh".to_string()),
            None,
            None,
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
    }

    async fn fetch_octocat(
        state: &AppState,
        persist_username: Option<bool>,
    ) -> Result<crate::models::ContributionsResponse, String> {
        fetch_github_contributions_impl(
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
    async fn contributions_succeed_when_username_persist_fails() {
        let tmp = test_tempdir();
        let (state, config_file, _) = make_test_state(&tmp);
        // A directory where the config file should be makes every config write fail.
        std::fs::create_dir_all(&config_file).expect("block config file path");

        let data = fetch_octocat(&state, None)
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

        fetch_octocat(&state, Some(false)).await.expect("fetch");
        assert_eq!(state.storage.read_config().await.github_username, "saved-user");

        fetch_octocat(&state, Some(true)).await.expect("fetch");
        assert_eq!(state.storage.read_config().await.github_username, "octocat");
        assert!(config_file.is_file());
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
            // Occupy the only blocking thread until another async task gets to run,
            // which can only happen if validation yields instead of blocking in place.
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

    #[tokio::test]
    async fn save_config_rejects_fractional_hours_like_express() {
        let tmp = test_tempdir();
        let (state, config_file, _) = make_test_state(&tmp);
        save_config_impl(&state, None, None, Some(8.0), Some(20.0), None)
            .await
            .expect("seed config");
        let before = std::fs::read_to_string(&config_file).expect("seeded config");

        for (start, end, field) in [
            (Some(9.5), None, "startHour"),
            (None, Some(18.5), "endHour"),
            (Some(-0.5), Some(18.0), "startHour"),
            (Some(9.5), Some(18.5), "startHour"),
        ] {
            let err = save_config_impl(
                &state,
                None,
                Some("must-not-be-saved".to_string()),
                start,
                end,
                None,
            )
            .await
            .expect_err(&format!("{start:?}/{end:?} must be rejected"));
            assert_eq!(err, format!("Giá trị {field} phải là số nguyên."));
        }

        assert_eq!(
            std::fs::read_to_string(&config_file).expect("config"),
            before,
            "a rejected request must not write anything"
        );
    }

    #[tokio::test]
    async fn save_config_accepts_and_clamps_integral_hours() {
        let tmp = test_tempdir();
        let (state, _, _) = make_test_state(&tmp);

        let saved = save_config_impl(&state, None, None, Some(-5.0), Some(99.0), None)
            .await
            .expect("integral hours are accepted");
        assert_eq!((saved.config.start_hour, saved.config.end_hour), (0, 23));

        let kept = save_config_impl(&state, None, None, Some(7.0), None, None)
            .await
            .expect("omitted hour keeps the stored value");
        assert_eq!((kept.config.start_hour, kept.config.end_hour), (7, 23));
    }

    #[test]
    fn fractional_hours_are_truncated() {
        assert_eq!(truncate_hour(Some(9.9)), Some(9));
        assert_eq!(truncate_hour(Some(-0.5)), Some(0));
        assert_eq!(truncate_hour(Some(-5.0)), Some(-5));
        assert_eq!(truncate_hour(None), None);
    }

    #[test]
    fn fractional_commit_count_is_truncated() {
        let parse = |json: &str| {
            serde_json::from_str::<CommitEntryInput>(json).map(|entry| entry.count)
        };
        assert_eq!(parse(r#"{"date":"2025-01-01","count":2.9}"#).ok(), Some(2));
        assert_eq!(parse(r#"{"date":"2025-01-01","count":-1.5}"#).ok(), Some(-1));
        assert_eq!(parse(r#"{"date":"2025-01-01","count":3}"#).ok(), Some(3));
        assert!(parse(r#"{"date":"2025-01-01","count":"3"}"#).is_err());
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
    async fn repo_limit_is_truncated_and_clamped_like_express() {
        let tmp = test_tempdir();
        let (mut state, _, _) = make_test_state(&tmp);
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        state.gh = GhService::with_runner(Arc::new(RecordingGhRunner(calls.clone())));

        for (limit, per_page) in [
            (Some(-5.0), 1),
            (Some(0.0), 1),
            (Some(7.9), 7),
            (Some(1e12), 100),
            (None, 50),
        ] {
            github_repos_impl(&state, limit, Some(true))
                .await
                .expect("repos");
            let last = calls.lock().expect("calls").last().cloned().expect("a gh call");
            assert!(
                last.ends_with(&format!("per_page={per_page}")),
                "limit {limit:?} produced {last}"
            );
        }
    }
}
