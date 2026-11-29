use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::models::{BatchRecord, ToolConfig, ToolConfigPatch};
use crate::path_guard::{
    is_valid_branch_name, is_valid_git_sha, normalize_for_compare, normalize_windows_verbatim,
    validate_safe_repo_path,
};

pub const DEFAULT_TEMPLATES: [&str; 3] = [
    "chore: update activity log ({date})",
    "docs: daily progress notes ({date})",
    "chore: sync contribution entry ({date})",
];

static NEWLINE_RUNS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\r\n]+").expect("valid newline regex"));

/// Resolved storage file locations and default repository path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoragePaths {
    pub config_file: PathBuf,
    pub history_file: PathBuf,
    pub default_repo_path: PathBuf,
}

/// Validates a `BatchRecord` against `SA-04` invariants (non-empty ID/repo, safe branch name,
/// valid Git SHAs, and strictly positive commit count).
pub fn is_safe_batch_record(rec: &BatchRecord) -> bool {
    if rec.id.trim().is_empty() || rec.repo_path.trim().is_empty() {
        return false;
    }
    if !is_valid_branch_name(&rec.branch_name) {
        return false;
    }
    if let Some(ref before) = rec.before_head_sha {
        if !is_valid_git_sha(before) {
            return false;
        }
    }
    if !is_valid_git_sha(&rec.after_head_sha) {
        return false;
    }
    rec.commit_count > 0
}

fn is_transient_windows_lock_error(err: &std::io::Error) -> bool {
    if matches!(
        err.kind(),
        ErrorKind::PermissionDenied | ErrorKind::WouldBlock
    ) {
        return true;
    }
    // Windows ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33)
    matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

async fn write_json_atomic<T: Serialize>(file_path: &Path, data: &T) -> Result<(), String> {
    if let Some(parent) = file_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Không thể tạo thư mục lưu trữ: {e}"))?;
        }
    }

    let json = serde_json::to_string_pretty(data)
        .map_err(|e| format!("Không thể tuần tự hóa JSON: {e}"))?;

    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("storage.json");
    let tmp_name = format!(
        "{file_name}.tmp-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    );
    let tmp_path = file_path.with_file_name(tmp_name);

    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(json.as_bytes())?;
        file.flush()?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Không thể ghi tệp cấu hình tạm: {err}"));
    }

    const MAX_RENAME_RETRIES: usize = 3;
    for attempt in 0..=MAX_RENAME_RETRIES {
        match std::fs::rename(&tmp_path, file_path) {
            Ok(()) => return Ok(()),
            Err(err) if attempt < MAX_RENAME_RETRIES && is_transient_windows_lock_error(&err) => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(err) => {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!("Không thể lưu tệp cấu hình nguyên tử: {err}"));
            }
        }
    }

    let _ = std::fs::remove_file(&tmp_path);
    Err("Không thể lưu tệp cấu hình nguyên tử.".to_string())
}

fn normalize_repo_key(repo_path: &Path) -> String {
    let resolved = std::fs::canonicalize(repo_path)
        .ok()
        .and_then(|canon| normalize_windows_verbatim(&canon).ok())
        .or_else(|| {
            std::path::absolute(repo_path)
                .ok()
                .and_then(|abs| normalize_windows_verbatim(&abs).ok())
        })
        .unwrap_or_else(|| repo_path.to_path_buf());
    normalize_for_compare(&resolved)
}

/// Thread-safe, atomic JSON persistence service for `ToolConfig` and `SA-04` batch history.
#[derive(Clone)]
pub struct StorageService {
    paths: StoragePaths,
    app_root: PathBuf,
    extra_roots: Vec<PathBuf>,
    mutex: Arc<Mutex<()>>,
}

impl StorageService {
    pub fn new(paths: StoragePaths, app_root: PathBuf, extra_roots: Vec<PathBuf>) -> Self {
        Self {
            paths,
            app_root,
            extra_roots,
            mutex: Arc::new(Mutex::new(())),
        }
    }

    pub fn paths(&self) -> &StoragePaths {
        &self.paths
    }

    /// Validates a user-supplied repository path against configured workspace & protected roots.
    pub fn validate_path(&self, raw: &str) -> Result<PathBuf, String> {
        validate_safe_repo_path(raw, &self.app_root, &self.extra_roots)
    }

    pub fn default_config(&self) -> ToolConfig {
        ToolConfig {
            repo_path: self.paths.default_repo_path.to_string_lossy().into_owned(),
            github_username: String::new(),
            start_hour: 9,
            end_hour: 22,
            message_templates: DEFAULT_TEMPLATES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        }
    }

    fn sanitize_config(
        &self,
        raw: ToolConfigPatch,
        strict_repo_path: bool,
    ) -> Result<ToolConfig, String> {
        let defaults = self.default_config();

        let repo_path = match raw.repo_path {
            Some(ref candidate) if !candidate.trim().is_empty() => {
                if strict_repo_path {
                    self.validate_path(candidate)?
                        .to_string_lossy()
                        .into_owned()
                } else {
                    self.validate_path(candidate)
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or(defaults.repo_path)
                }
            }
            _ => defaults.repo_path,
        };

        let github_username = raw
            .github_username
            .map(|u| u.trim().to_string())
            .unwrap_or(defaults.github_username);

        let start_hour: u8 = raw
            .start_hour
            .map(|h| h.clamp(0, 23) as u8)
            .unwrap_or(defaults.start_hour);

        let end_hour: u8 = raw
            .end_hour
            .map(|h| h.clamp(start_hour as i32, 23) as u8)
            .unwrap_or_else(|| defaults.end_hour.max(start_hour));

        let sanitized_templates: Vec<String> = raw
            .message_templates
            .unwrap_or_default()
            .into_iter()
            .map(|item| NEWLINE_RUNS_RE.replace_all(&item, " ").trim().to_string())
            .filter(|item| !item.is_empty())
            .collect();

        let message_templates = if sanitized_templates.is_empty() {
            defaults.message_templates
        } else {
            sanitized_templates
        };

        Ok(ToolConfig {
            repo_path,
            github_username,
            start_hour,
            end_hour,
            message_templates,
        })
    }

    fn parse_lenient_config_patch(raw_json: &str) -> Option<ToolConfigPatch> {
        let Value::Object(map) = serde_json::from_str::<Value>(raw_json).ok()? else {
            return None;
        };

        let repo_path = map
            .get("repoPath")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let github_username = map
            .get("githubUsername")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let start_hour = map
            .get("startHour")
            .and_then(|v| v.as_i64())
            .map(|n| n.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
        let end_hour = map
            .get("endHour")
            .and_then(|v| v.as_i64())
            .map(|n| n.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
        let message_templates = map.get("messageTemplates").and_then(|v| v.as_array()).map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(ToString::to_string))
                .collect()
        });

        Some(ToolConfigPatch {
            repo_path,
            github_username,
            start_hour,
            end_hour,
            message_templates,
        })
    }

    async fn read_config_unlocked(&self) -> ToolConfig {
        let Ok(raw) = tokio::fs::read_to_string(&self.paths.config_file).await else {
            return self.default_config();
        };
        let Some(patch) = Self::parse_lenient_config_patch(&raw) else {
            return self.default_config();
        };
        self.sanitize_config(patch, false)
            .unwrap_or_else(|_| self.default_config())
    }

    async fn read_history_unlocked(&self) -> Vec<BatchRecord> {
        let Ok(raw) = tokio::fs::read_to_string(&self.paths.history_file).await else {
            return Vec::new();
        };
        let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&raw) else {
            return Vec::new();
        };
        items
            .into_iter()
            .filter_map(|item| {
                serde_json::from_value::<BatchRecord>(item)
                    .ok()
                    .filter(is_safe_batch_record)
            })
            .collect()
    }

    pub async fn read_config(&self) -> ToolConfig {
        let _guard = self.mutex.lock().await;
        self.read_config_unlocked().await
    }

    pub async fn write_config(&self, patch: ToolConfigPatch) -> Result<ToolConfig, String> {
        let _guard = self.mutex.lock().await;
        let current = self.read_config_unlocked().await;

        let merged_patch = ToolConfigPatch {
            repo_path: Some(patch.repo_path.unwrap_or(current.repo_path)),
            github_username: Some(patch.github_username.unwrap_or(current.github_username)),
            start_hour: Some(patch.start_hour.unwrap_or(current.start_hour as i32)),
            end_hour: Some(patch.end_hour.unwrap_or(current.end_hour as i32)),
            message_templates: Some(
                patch
                    .message_templates
                    .unwrap_or(current.message_templates),
            ),
        };

        let merged = self.sanitize_config(merged_patch, true)?;
        write_json_atomic(&self.paths.config_file, &merged).await?;
        Ok(merged)
    }

    pub async fn read_history(&self) -> Vec<BatchRecord> {
        let _guard = self.mutex.lock().await;
        self.read_history_unlocked().await
    }

    pub async fn append_batch(&self, record: BatchRecord) -> Result<Vec<BatchRecord>, String> {
        if !is_safe_batch_record(&record) {
            return Err("Bản ghi lịch sử batch không hợp lệ.".to_string());
        }
        let _guard = self.mutex.lock().await;
        let mut history = self.read_history_unlocked().await;
        history.push(record);
        write_json_atomic(&self.paths.history_file, &history).await?;
        Ok(history)
    }

    pub async fn pop_batch_by_id(&self, batch_id: &str) -> Result<Vec<BatchRecord>, String> {
        let _guard = self.mutex.lock().await;
        let history = self.read_history_unlocked().await;
        let next: Vec<BatchRecord> = history
            .into_iter()
            .filter(|item| item.id != batch_id)
            .collect();
        write_json_atomic(&self.paths.history_file, &next).await?;
        Ok(next)
    }

    pub async fn get_latest_batch_for_repo(&self, repo_path: &Path) -> Option<BatchRecord> {
        let normalized_target = normalize_repo_key(repo_path);
        let history = self.read_history().await;
        history
            .into_iter()
            .rev()
            .find(|item| normalize_repo_key(Path::new(&item.repo_path)) == normalized_target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct BatchRecordCase {
        name: String,
        record: BatchRecord,
        valid: bool,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ContractVectors {
        batch_record_cases: Vec<BatchRecordCase>,
    }

    const VECTORS_JSON: &str = include_str!("../../tests/fixtures/contract-vectors.json");

    fn test_service(tmp_dir: &Path) -> StorageService {
        let paths = StoragePaths {
            config_file: tmp_dir.join("nested").join("state").join(".tool-config.json"),
            history_file: tmp_dir.join("nested").join("state").join(".tool-history.json"),
            default_repo_path: PathBuf::from(r"C:\ContribFillerTests\default-repo"),
        };
        StorageService::new(
            paths,
            PathBuf::from(r"C:\ContribFillerTests\app-root"),
            vec![],
        )
    }

    #[tokio::test]
    async fn test_contract_vectors_batch_record_sa04() {
        let vectors: ContractVectors =
            serde_json::from_str(VECTORS_JSON).expect("valid contract-vectors.json");

        for tc in &vectors.batch_record_cases {
            assert_eq!(
                is_safe_batch_record(&tc.record),
                tc.valid,
                "SA-04 batch case failed: {}",
                tc.name
            );
        }

        let tmp = tempfile::tempdir().expect("tempdir");
        let service = test_service(tmp.path());

        let raw_vectors: Value = serde_json::from_str(VECTORS_JSON).expect("parse raw json");
        let mut mixed_entries = raw_vectors["batchRecordCases"]
            .as_array()
            .expect("batchRecordCases array")
            .iter()
            .map(|c| c["record"].clone())
            .collect::<Vec<_>>();
        mixed_entries.push(serde_json::json!({
            "id": 999,
            "corrupted": true
        }));

        std::fs::create_dir_all(tmp.path().join("nested").join("state"))
            .expect("create nested dir");
        std::fs::write(
            tmp.path()
                .join("nested")
                .join("state")
                .join(".tool-history.json"),
            serde_json::to_string_pretty(&mixed_entries).unwrap(),
        )
        .expect("write mixed history");

        let loaded = service.read_history().await;
        let expected_ids: Vec<&str> = vectors
            .batch_record_cases
            .iter()
            .filter(|c| c.valid)
            .map(|c| c.record.id.as_str())
            .collect();
        let loaded_ids: Vec<&str> = loaded.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(loaded_ids, expected_ids);
    }

    #[tokio::test]
    async fn test_storage_atomic_write_sanitize_and_history_lifo() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let service = test_service(tmp.path());

        // 1. Default config when missing
        let initial = service.read_config().await;
        assert_eq!(initial.repo_path, r"C:\ContribFillerTests\default-repo");
        assert_eq!(initial.start_hour, 9);
        assert_eq!(initial.end_hour, 22);
        assert_eq!(initial.message_templates.len(), 3);

        // 2. Write config creates nested directories, clamps hours, sanitizes templates, leaves no .tmp
        let updated = service
            .write_config(ToolConfigPatch {
                repo_path: Some(r"C:\ContribFillerTests\custom-repo".into()),
                github_username: Some("  ThuanTran260  ".into()),
                start_hour: Some(-5),
                end_hour: Some(99),
                message_templates: Some(vec![
                    "   \r\n  ".into(),
                    "chore: first\r\nline ({date})".into(),
                ]),
            })
            .await
            .expect("write_config valid");

        assert_eq!(updated.repo_path, r"C:\ContribFillerTests\custom-repo");
        assert_eq!(updated.github_username, "ThuanTran260");
        assert_eq!(updated.start_hour, 0);
        assert_eq!(updated.end_hour, 23);
        assert_eq!(
            updated.message_templates,
            vec!["chore: first line ({date})".to_string()]
        );

        let state_dir = tmp.path().join("nested").join("state");
        assert!(state_dir.join(".tool-config.json").is_file());
        let leftover_tmps: Vec<_> = std::fs::read_dir(&state_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "Leftover .tmp files found: {:?}",
            leftover_tmps
        );

        // 3. Reject unsafe repoPath on write_config without clobbering disk
        let bad_write = service
            .write_config(ToolConfigPatch {
                repo_path: Some(r"C:\Windows\System32".into()),
                ..Default::default()
            })
            .await;
        assert!(bad_write.is_err());
        assert_eq!(
            service.read_config().await.repo_path,
            r"C:\ContribFillerTests\custom-repo"
        );

        // 4. Fallback to default repoPath when on-disk config contains blocked path + bad hours
        std::fs::write(
            state_dir.join(".tool-config.json"),
            serde_json::json!({
                "repoPath": r"C:\Windows",
                "githubUsername": "  octocat ",
                "startHour": 25,
                "endHour": 5,
                "messageTemplates": []
            })
            .to_string(),
        )
        .expect("write unsafe config");

        let sanitized_read = service.read_config().await;
        assert_eq!(
            sanitized_read.repo_path,
            r"C:\ContribFillerTests\default-repo"
        );
        assert_eq!(sanitized_read.github_username, "octocat");
        assert_eq!(sanitized_read.start_hour, 23);
        assert_eq!(sanitized_read.end_hour, 23);
        assert_eq!(sanitized_read.message_templates.len(), 3);

        // 5. History append + LIFO get_latest_batch_for_repo + pop_batch_by_id
        let b1 = BatchRecord {
            id: "b1".into(),
            repo_path: r"C:\ContribFillerTests\RepoA".into(),
            branch_name: "main".into(),
            before_head_sha: None,
            after_head_sha: "a".repeat(40),
            commit_count: 2,
            created_at: "2026-11-29T10:00:00Z".into(),
            first_date: "2026-11-01".into(),
            last_date: "2026-11-02".into(),
        };
        let b2 = BatchRecord {
            id: "b2".into(),
            repo_path: r"C:\ContribFillerTests\RepoB".into(),
            branch_name: "main".into(),
            before_head_sha: Some("a".repeat(40)),
            after_head_sha: "b".repeat(40),
            commit_count: 3,
            created_at: "2026-11-29T10:01:00Z".into(),
            first_date: "2026-11-03".into(),
            last_date: "2026-11-04".into(),
        };
        let b3 = BatchRecord {
            id: "b3".into(),
            repo_path: r"c:\contribfillertests\repoa\".into(),
            branch_name: "feat/x".into(),
            before_head_sha: Some("b".repeat(40)),
            after_head_sha: "c".repeat(40),
            commit_count: 4,
            created_at: "2026-11-29T10:02:00Z".into(),
            first_date: "2026-11-05".into(),
            last_date: "2026-11-06".into(),
        };

        service.append_batch(b1).await.expect("append b1");
        service.append_batch(b2).await.expect("append b2");
        let after_b3 = service.append_batch(b3).await.expect("append b3");
        assert_eq!(after_b3.len(), 3);

        let latest_a = service
            .get_latest_batch_for_repo(Path::new(r"C:\ContribFillerTests\RepoA"))
            .await
            .expect("latest for RepoA");
        assert_eq!(latest_a.id, "b3");

        let after_pop = service.pop_batch_by_id("b3").await.expect("pop b3");
        assert_eq!(after_pop.len(), 2);

        let latest_a_after_pop = service
            .get_latest_batch_for_repo(Path::new(r"C:\ContribFillerTests\RepoA"))
            .await
            .expect("latest after pop");
        assert_eq!(latest_a_after_pop.id, "b1");

        let leftover_hist_tmps: Vec<_> = std::fs::read_dir(&state_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftover_hist_tmps.is_empty());
    }

    #[tokio::test]
    async fn test_atomic_write_cleans_tmp_on_rename_failure_and_serializes_concurrent_appends() {
        let tmp = tempfile::tempdir().expect("tempdir");

        // 1. Force rename failure by placing a directory where config_file should be
        let bad_cfg_path = tmp.path().join("conflict").join(".tool-config.json");
        std::fs::create_dir_all(&bad_cfg_path).expect("create dir at config path");
        let bad_service = StorageService::new(
            StoragePaths {
                config_file: bad_cfg_path.clone(),
                history_file: tmp.path().join("conflict").join(".tool-history.json"),
                default_repo_path: PathBuf::from(r"C:\ContribFillerTests\default-repo"),
            },
            PathBuf::from(r"C:\ContribFillerTests\app-root"),
            vec![],
        );

        let err = bad_service
            .write_config(ToolConfigPatch {
                github_username: Some("alice".into()),
                ..Default::default()
            })
            .await;
        assert!(err.is_err());

        let parent_dir = bad_cfg_path.parent().unwrap();
        let leftover_tmps: Vec<_> = std::fs::read_dir(parent_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "Failed atomic write must remove .tmp files: {:?}",
            leftover_tmps
        );

        // 2. Concurrent append_batch calls must all be preserved without lost updates
        let service = test_service(tmp.path());
        let mk_batch = |idx: u32| BatchRecord {
            id: format!("concurrent-{idx}"),
            repo_path: r"C:\ContribFillerTests\ConcurrentRepo".into(),
            branch_name: "main".into(),
            before_head_sha: None,
            after_head_sha: format!("{idx:040x}"),
            commit_count: idx + 1,
            created_at: "2026-11-29T10:00:00Z".into(),
            first_date: "2026-11-01".into(),
            last_date: "2026-11-01".into(),
        };

        let (r1, r2, r3, r4) = tokio::join!(
            service.append_batch(mk_batch(1)),
            service.append_batch(mk_batch(2)),
            service.append_batch(mk_batch(3)),
            service.append_batch(mk_batch(4)),
        );
        assert!(r1.is_ok() && r2.is_ok() && r3.is_ok() && r4.is_ok());

        let final_history = service.read_history().await;
        assert_eq!(final_history.len(), 4);
    }
}
