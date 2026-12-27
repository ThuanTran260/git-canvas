use crate::{t, tf};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::browse::patch::ends_the_shaper;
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

/// Runs a synchronous filesystem task on the blocking pool so slow drives never stall the runtime.
async fn run_blocking<T: Send + 'static>(
    task: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|e| tf!("Tác vụ lưu trữ bị gián đoạn: {e}", "A storage task was interrupted: {e}"))
}

/// Copies unparsable storage bytes to `<file>.corrupt-<unixSeconds>`. Content that is already
/// backed up is skipped, so repeated reads do not pile up copies.
pub(crate) fn backup_corrupt_file(file_path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("storage.json");
    let prefix = format!("{file_name}.corrupt-");

    if let Some(parent) = file_path.parent() {
        for entry in std::fs::read_dir(parent)?.flatten() {
            if entry.file_name().to_string_lossy().starts_with(&prefix)
                && std::fs::read(entry.path()).is_ok_and(|existing| existing == bytes)
            {
                return Ok(());
            }
        }
    }

    let mut unix_seconds = chrono::Utc::now().timestamp();
    loop {
        let backup_path = file_path.with_file_name(format!("{prefix}{unix_seconds}"));
        match std::fs::File::create_new(&backup_path) {
            Ok(mut file) => {
                file.write_all(bytes)?;
                return file.sync_all();
            }
            // Never overwrite an earlier backup that holds different content.
            Err(err) if err.kind() == ErrorKind::AlreadyExists => unix_seconds += 1,
            Err(err) => return Err(err),
        }
    }
}

/// Reads a JSON storage file. A missing file, or a corrupt one (backed up first), yields `None`.
/// Every other IO failure is an error so write paths never replace data they could not read.
async fn load_json(
    file_path: PathBuf,
    has_expected_shape: fn(&Value) -> bool,
) -> Result<Option<Value>, String> {
    run_blocking(move || {
        let bytes = match std::fs::read(&file_path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(tf!("Không thể đọc tệp lưu trữ: {err}", "Could not read the storage file: {err}")),
        };
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) if has_expected_shape(&value) => Ok(Some(value)),
            _ => {
                backup_corrupt_file(&file_path, &bytes)
                    .map_err(|err| tf!(
                        "Không thể sao lưu tệp lưu trữ bị hỏng: {err}",
                        "Could not back up the damaged storage file: {err}"
                    ))?;
                Ok(None)
            }
        }
    })
    .await?
}

async fn write_json_atomic<T: Serialize>(file_path: &Path, data: &T) -> Result<(), String> {
    let json = serde_json::to_string_pretty(data)
        .map_err(|e| tf!("Không thể tuần tự hóa JSON: {e}", "Could not serialise the JSON: {e}"))?;
    let file_path = file_path.to_path_buf();
    run_blocking(move || write_file_atomic(&file_path, &json)).await?
}

/// The step of an atomic write that failed.
enum AtomicWriteError {
    Folder(std::io::Error),
    Temporary(std::io::Error),
    Replace(std::io::Error),
}

pub(crate) fn write_file_atomic(file_path: &Path, json: &str) -> Result<(), String> {
    write_atomic(file_path, json.as_bytes()).map_err(|failure| match failure {
        AtomicWriteError::Folder(err) => tf!(
            "Không thể tạo thư mục lưu trữ: {err}",
            "Could not create the storage folder: {err}"
        ),
        AtomicWriteError::Temporary(err) => tf!(
            "Không thể ghi tệp cấu hình tạm: {err}",
            "Could not write the temporary settings file: {err}"
        ),
        AtomicWriteError::Replace(err) => tf!(
            "Không thể lưu tệp cấu hình nguyên tử: {err}",
            "Could not save the settings file: {err}"
        ),
    })
}

/// Writes a file beside the target and renames it over it, so the target is never half written.
fn write_atomic(file_path: &Path, contents: &[u8]) -> Result<(), AtomicWriteError> {
    if let Some(parent) = file_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(AtomicWriteError::Folder)?;
        }
    }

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
        file.write_all(contents)?;
        file.flush()?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AtomicWriteError::Temporary(err));
    }

    const MAX_RENAME_RETRIES: usize = 3;
    let mut attempt = 0;
    loop {
        match std::fs::rename(&tmp_path, file_path) {
            Ok(()) => return Ok(()),
            Err(err) if attempt < MAX_RENAME_RETRIES && is_transient_windows_lock_error(&err) => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(err) => {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(AtomicWriteError::Replace(err));
            }
        }
    }
}

/// Writes the license texts as `licenses.txt` in the storage folder and returns its path. A file
/// that cannot be written but holds exactly this text already will do.
pub fn save_license_file(storage_dir: &Path, text: &str) -> Result<PathBuf, String> {
    let file = storage_dir.join("licenses.txt");
    match write_atomic(&file, text.as_bytes()) {
        Err(failure) if !std::fs::read(&file).is_ok_and(|there| there == text.as_bytes()) => {
            let (AtomicWriteError::Folder(err)
            | AtomicWriteError::Temporary(err)
            | AtomicWriteError::Replace(err)) = failure;
            Err(tf!(
                "Không thể ghi tệp giấy phép: {err}",
                "Could not write the license file: {err}"
            ))
        }
        _ => Ok(file),
    }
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
    repo_lock: Arc<Mutex<()>>,
}

impl StorageService {
    pub fn new(paths: StoragePaths, app_root: PathBuf, extra_roots: Vec<PathBuf>) -> Self {
        Self {
            paths,
            app_root,
            extra_roots,
            mutex: Arc::new(Mutex::new(())),
            repo_lock: Arc::new(Mutex::new(())),
        }
    }

    /// The folder of the settings file.
    pub fn storage_dir(&self) -> &Path {
        self.paths.config_file.parent().unwrap_or(Path::new("."))
    }

    pub fn paths(&self) -> &StoragePaths {
        &self.paths
    }

    /// Serializes every operation that mutates a repository. It lives here because `init` and
    /// `author` receive only the storage service.
    pub(crate) fn repo_lock(&self) -> &Mutex<()> {
        &self.repo_lock
    }

    /// Validates a user-supplied repository path against configured workspace & protected roots.
    pub fn validate_path(&self, raw: &str) -> Result<PathBuf, String> {
        validate_safe_repo_path(raw, &self.app_root, &self.extra_roots)
    }

    /// [`Self::validate_path`] on the blocking pool, for async callers.
    pub(crate) async fn validate_path_async(&self, raw: &str) -> Result<PathBuf, String> {
        let service = self.clone();
        let raw = raw.to_string();
        run_blocking(move || service.validate_path(&raw)).await?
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

        // The name and the templates are shown, and some characters end the text shaper: a
        // settings file with one would end every start. Direction marks do not, and they stay.
        let github_username = raw
            .github_username
            .map(|u| u.replace(ends_the_shaper, " ").trim().to_string())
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
            .map(|item| {
                let line = NEWLINE_RUNS_RE.replace_all(&item, " ");
                line.replace(ends_the_shaper, " ").trim().to_string()
            })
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

    fn parse_lenient_config_patch(map: &serde_json::Map<String, Value>) -> ToolConfigPatch {
        let repo_path = map
            .get("repoPath")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let github_username = map
            .get("githubUsername")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        // A whole number may be written as a float (`10.0`); the cast saturates out-of-range values.
        let stored_hour = |key: &str| {
            map.get(key)
                .and_then(Value::as_f64)
                .filter(|n| n.fract() == 0.0)
                .map(|n| n as i32)
        };
        let start_hour = stored_hour("startHour");
        let end_hour = stored_hour("endHour");
        let message_templates = map.get("messageTemplates").and_then(|v| v.as_array()).map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(ToString::to_string))
                .collect()
        });

        ToolConfigPatch {
            repo_path,
            github_username,
            start_hour,
            end_hour,
            message_templates,
        }
    }

    async fn sanitize_config_async(
        &self,
        patch: ToolConfigPatch,
        strict_repo_path: bool,
    ) -> Result<ToolConfig, String> {
        let service = self.clone();
        run_blocking(move || service.sanitize_config(patch, strict_repo_path)).await?
    }

    async fn read_config_strict(&self) -> Result<ToolConfig, String> {
        match load_json(self.paths.config_file.clone(), Value::is_object).await? {
            Some(Value::Object(map)) => {
                self.sanitize_config_async(Self::parse_lenient_config_patch(&map), false)
                    .await
            }
            _ => Ok(self.default_config()),
        }
    }

    async fn read_history_strict(&self) -> Result<Vec<BatchRecord>, String> {
        let Some(Value::Array(items)) =
            load_json(self.paths.history_file.clone(), Value::is_array).await?
        else {
            return Ok(Vec::new());
        };
        Ok(items
            .into_iter()
            .filter_map(|item| {
                serde_json::from_value::<BatchRecord>(item)
                    .ok()
                    .filter(is_safe_batch_record)
            })
            .collect())
    }

    pub async fn read_config(&self) -> ToolConfig {
        let _guard = self.mutex.lock().await;
        // Display path: fall back to defaults when the file cannot be read.
        self.read_config_strict()
            .await
            .unwrap_or_else(|_| self.default_config())
    }

    pub async fn write_config(&self, patch: ToolConfigPatch) -> Result<ToolConfig, String> {
        let _guard = self.mutex.lock().await;
        let current = self.read_config_strict().await?;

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

        let merged = self.sanitize_config_async(merged_patch, true).await?;
        write_json_atomic(&self.paths.config_file, &merged).await?;
        Ok(merged)
    }

    pub async fn read_history(&self) -> Vec<BatchRecord> {
        let _guard = self.mutex.lock().await;
        // Display path: fall back to an empty list when the file cannot be read.
        self.read_history_strict().await.unwrap_or_default()
    }

    pub async fn append_batch(&self, record: BatchRecord) -> Result<Vec<BatchRecord>, String> {
        if !is_safe_batch_record(&record) {
            return Err(t!(
                "Bản ghi lịch sử batch không hợp lệ.",
                "A record in the batch history is not valid."
            ).to_string());
        }
        let _guard = self.mutex.lock().await;
        let mut history = self.read_history_strict().await?;
        history.push(record);
        write_json_atomic(&self.paths.history_file, &history).await?;
        Ok(history)
    }

    pub async fn pop_batch_by_id(&self, batch_id: &str) -> Result<Vec<BatchRecord>, String> {
        let _guard = self.mutex.lock().await;
        let history = self.read_history_strict().await?;
        let next: Vec<BatchRecord> = history
            .into_iter()
            .filter(|item| item.id != batch_id)
            .collect();
        write_json_atomic(&self.paths.history_file, &next).await?;
        Ok(next)
    }

    pub async fn get_latest_batch_for_repo(&self, repo_path: &Path) -> Option<BatchRecord> {
        let history = self.read_history().await;
        let repo_path = repo_path.to_path_buf();
        run_blocking(move || {
            let normalized_target = normalize_repo_key(&repo_path);
            history
                .into_iter()
                .rev()
                .find(|item| normalize_repo_key(Path::new(&item.repo_path)) == normalized_target)
        })
        .await
        .ok()
        .flatten()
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
    struct ConfigReadCase {
        name: String,
        stored: Value,
        expected: Value,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ConfigSaveCase {
        name: String,
        patch: SavePatch,
        expected: Option<SavedHours>,
        expected_error: Option<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct SavePatch {
        start_hour: Option<f64>,
        end_hour: Option<f64>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct SavedHours {
        start_hour: u8,
        end_hour: u8,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ContractVectors {
        batch_record_cases: Vec<BatchRecordCase>,
        config_read_cases: Vec<ConfigReadCase>,
        config_save_cases: Vec<ConfigSaveCase>,
    }

    const VECTORS_JSON: &str = include_str!("../../../tests/fixtures/contract-vectors.json");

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
    async fn test_contract_vectors_config_read() {
        let vectors: ContractVectors =
            serde_json::from_str(VECTORS_JSON).expect("valid contract-vectors.json");
        let tmp = tempfile::tempdir().expect("tempdir");
        let service = test_service(tmp.path());
        let config_file = service.paths().config_file.clone();
        std::fs::create_dir_all(config_file.parent().expect("state dir")).expect("create dir");

        for tc in &vectors.config_read_cases {
            std::fs::write(&config_file, tc.stored.to_string()).expect("write config");
            let mut actual =
                serde_json::to_value(service.read_config().await).expect("serialize config");
            actual.as_object_mut().expect("config object").remove("repoPath");
            assert_eq!(actual, tc.expected, "{}", tc.name);
        }
    }

    /// Goes through the service layer (`Option<i32>` hours). Fractional JS `f64` cases remain
    /// covered in the legacy Tauri command layer until retired.
    #[tokio::test]
    async fn test_contract_vectors_config_save() {
        let vectors: ContractVectors =
            serde_json::from_str(VECTORS_JSON).expect("valid contract-vectors.json");
        let tmp = tempfile::tempdir().expect("tempdir");
        let state = crate::services::AppServices {
            storage: test_service(tmp.path()),
            gh: crate::gh_cli::GhService::new(),
            http_client: reqwest::Client::new(),
            repo_mutex: Arc::new(Mutex::new(())),
        };

        let mut tested = 0usize;
        for tc in &vectors.config_save_cases {
            if tc.patch.start_hour.is_some_and(|h| h.fract() != 0.0)
                || tc.patch.end_hour.is_some_and(|h| h.fract() != 0.0)
            {
                assert!(
                    tc.expected_error.is_some(),
                    "{}: fractional hour case must expect error",
                    tc.name
                );
                continue;
            }
            tested += 1;
            let result = crate::services::repo_save_config_service(
                &state,
                None,
                None,
                tc.patch.start_hour.map(|h| h as i32),
                tc.patch.end_hour.map(|h| h as i32),
                None,
            )
            .await;
            match (&tc.expected, &tc.expected_error) {
                (Some(hours), None) => {
                    let saved = result.unwrap_or_else(|err| panic!("{}: {err}", tc.name));
                    assert_eq!(
                        (saved.config.start_hour, saved.config.end_hour),
                        (hours.start_hour, hours.end_hour),
                        "{}",
                        tc.name
                    );
                }
                (None, Some(expected_error)) => {
                    let err = result.expect_err(&tc.name);
                    assert!(err.contains(expected_error), "{}: {err:?}", tc.name);
                }
                _ => panic!("{}: needs exactly one of expected / expectedError", tc.name),
            }
        }
        assert!(tested >= 2, "expected at least 2 integer configSaveCases");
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

    fn state_dir(tmp_dir: &Path) -> PathBuf {
        let dir = tmp_dir.join("nested").join("state");
        std::fs::create_dir_all(&dir).expect("create state dir");
        dir
    }

    fn sample_batch(id: &str) -> BatchRecord {
        BatchRecord {
            id: id.into(),
            repo_path: r"C:\ContribFillerTests\RepoA".into(),
            branch_name: "main".into(),
            before_head_sha: None,
            after_head_sha: "a".repeat(40),
            commit_count: 1,
            created_at: "2026-11-29T10:00:00Z".into(),
            first_date: "2026-11-01".into(),
            last_date: "2026-11-01".into(),
        }
    }

    fn corrupt_backups(dir: &Path, file_name: &str) -> Vec<PathBuf> {
        let prefix = format!("{file_name}.corrupt-");
        std::fs::read_dir(dir)
            .expect("read state dir")
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
            .map(|e| e.path())
            .collect()
    }

    /// Opens a file so that readers hit a sharing violation while rename-over still works.
    #[cfg(windows)]
    fn lock_against_reads(path: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_DELETE: u32 = 0x4;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_DELETE)
            .open(path)
            .expect("open with exclusive read share mode")
    }

    #[tokio::test]
    async fn corrupt_history_backed_up() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let service = test_service(tmp.path());
        let dir = state_dir(tmp.path());
        let history_file = dir.join(".tool-history.json");

        // Both unparsable bytes and a wrong top-level shape count as corrupt.
        for (round, garbage) in [&b"[{\"id\": \xff broken"[..], &b"{\"not\":\"an array\"}"[..]]
            .into_iter()
            .enumerate()
        {
            std::fs::write(&history_file, garbage).expect("write corrupt history");

            assert!(service.read_history().await.is_empty());
            assert!(service.read_history().await.is_empty());

            let backups = corrupt_backups(&dir, ".tool-history.json");
            assert_eq!(
                backups.len(),
                round + 1,
                "one backup per distinct corrupt content, not one per read: {backups:?}"
            );
            assert!(backups
                .iter()
                .any(|b| std::fs::read(b).expect("read backup") == garbage));

            let history = service
                .append_batch(sample_batch("after-corrupt"))
                .await
                .expect("append after backup succeeds");
            assert_eq!(history.len(), 1);
        }
    }

    #[tokio::test]
    async fn corrupt_config_backed_up() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let service = test_service(tmp.path());
        let dir = state_dir(tmp.path());
        let config_file = dir.join(".tool-config.json");
        let garbage = b"{\"githubUsername\": \"octo";
        std::fs::write(&config_file, garbage).expect("write corrupt config");

        assert_eq!(service.read_config().await, service.default_config());
        service
            .write_config(ToolConfigPatch {
                github_username: Some("alice".into()),
                ..Default::default()
            })
            .await
            .expect("write after backup succeeds");

        let backups = corrupt_backups(&dir, ".tool-config.json");
        assert_eq!(backups.len(), 1, "expected one backup: {backups:?}");
        assert_eq!(std::fs::read(&backups[0]).expect("read backup"), garbage);
        assert_eq!(service.read_config().await.github_username, "alice");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn non_not_found_read_error_blocks_write() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let service = test_service(tmp.path());
        let dir = state_dir(tmp.path());

        service
            .append_batch(sample_batch("keep-me"))
            .await
            .expect("seed history");
        service
            .write_config(ToolConfigPatch {
                github_username: Some("keep-user".into()),
                ..Default::default()
            })
            .await
            .expect("seed config");

        let history_file = dir.join(".tool-history.json");
        let config_file = dir.join(".tool-config.json");
        let history_before = std::fs::read(&history_file).expect("read history");
        let config_before = std::fs::read(&config_file).expect("read config");

        {
            let _history_lock = lock_against_reads(&history_file);
            let _config_lock = lock_against_reads(&config_file);

            // Display reads fall back, write paths must refuse.
            assert!(service.read_history().await.is_empty());
            assert!(service.append_batch(sample_batch("lost")).await.is_err());
            assert!(service.pop_batch_by_id("keep-me").await.is_err());
            assert!(service
                .write_config(ToolConfigPatch {
                    start_hour: Some(1),
                    ..Default::default()
                })
                .await
                .is_err());
        }

        assert_eq!(std::fs::read(&history_file).unwrap(), history_before);
        assert_eq!(std::fs::read(&config_file).unwrap(), config_before);
        assert!(corrupt_backups(&dir, ".tool-history.json").is_empty());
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

    /// A settings file with such a text would end every start when it is drawn.
    #[tokio::test]
    async fn direction_marks_in_the_settings_file_stay() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let service = test_service(tmp.path());
        let config_file = service.paths().config_file.clone();
        std::fs::create_dir_all(config_file.parent().expect("state dir")).expect("create dir");
        let text = "\u{5d3}\u{5d5}\u{5d3}\u{200f} (Dev) \u{200e}{date}";
        let stored = serde_json::json!({ "githubUsername": text, "messageTemplates": [text] });
        std::fs::write(&config_file, stored.to_string()).expect("write config");

        let config = service.read_config().await;
        assert_eq!(config.github_username, text);
        assert_eq!(config.message_templates, [text]);
    }

    #[tokio::test]
    async fn texts_of_the_settings_file_are_safe_to_draw() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let service = test_service(tmp.path());
        let config_file = service.paths().config_file.clone();
        std::fs::create_dir_all(config_file.parent().expect("state dir")).expect("create dir");
        let stored = serde_json::json!({
            "githubUsername": "a\u{2029}\u{5d0}",
            "messageTemplates": ["a\u{2029}\u{5d0}", "two\r\nlines\t{date}", "\u{85}"],
        });
        std::fs::write(&config_file, stored.to_string()).expect("write config");

        let config = service.read_config().await;
        assert_eq!(config.github_username, "a \u{5d0}");
        // One line each, and a template with nothing left is dropped.
        assert_eq!(config.message_templates, ["a \u{5d0}", "two lines {date}"]);
    }
}
