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
    storage
        .validate_path(&candidate)
        .map(|p| p.to_string_lossy().into_owned())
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

pub(crate) async fn preview_commits_impl(
    state: &AppState,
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

    state
        .storage
        .write_config(ToolConfigPatch {
            github_username: Some(data.username.clone()),
            ..Default::default()
        })
        .await
        .map_err(|e| redact_secrets(&e))?;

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
    start_hour: Option<i32>,
    end_hour: Option<i32>,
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
    limit: Option<usize>,
    force_refresh: Option<bool>,
) -> Result<ReposResponse, String> {
    let repos = state
        .gh
        .list_repos(limit, force_refresh.unwrap_or(false))
        .await
        .map_err(|e| redact_secrets(&e))?;
    Ok(ReposResponse { repos })
}

#[tauri::command]
pub async fn github_contributions(
    state: State<'_, AppState>,
    username: String,
    year: Option<String>,
    auth_mode: Option<String>,
    token: Option<String>,
) -> Result<ContributionsResponse, String> {
    fetch_github_contributions_impl(&state, username, year, auth_mode, token).await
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

#[tauri::command]
pub async fn repo_save_config(
    state: State<'_, AppState>,
    repo_path: Option<String>,
    github_username: Option<String>,
    start_hour: Option<i32>,
    end_hour: Option<i32>,
    message_templates: Option<Vec<String>>,
) -> Result<ConfigAndStatusResponse, String> {
    let safe_repo_path = match repo_path {
        Some(ref raw) if !raw.trim().is_empty() => Some(
            state
                .storage
                .validate_path(raw)
                .map_err(|e| redact_secrets(&e))?
                .to_string_lossy()
                .into_owned(),
        ),
        _ => None,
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

    let status = git::get_repo_status(&state.storage, &config.repo_path)
        .await
        .map_err(|e| redact_secrets(&e))?;
    Ok(ConfigAndStatusResponse { config, status })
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
            Ok(path_buf) => Ok(validate_picked_folder_path(&state.storage, Some(path_buf))),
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
            Some(9),
            Some(18),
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
}
