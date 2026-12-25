use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthMode {
    #[default]
    Gh,
    Public,
    Pat,
}

/// Accepts any JSON number and truncates it toward zero, matching the Express backend.
fn deserialize_truncated_i64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    f64::deserialize(deserializer).map(|n| n.trunc() as i64)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolConfig {
    pub repo_path: String,
    pub github_username: String,
    pub start_hour: u8,
    pub end_hour: u8,
    pub message_templates: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolConfigPatch {
    pub repo_path: Option<String>,
    pub github_username: Option<String>,
    pub start_hour: Option<i32>,
    pub end_hour: Option<i32>,
    pub message_templates: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchRecord {
    pub id: String,
    pub repo_path: String,
    pub branch_name: String,
    pub before_head_sha: Option<String>,
    pub after_head_sha: String,
    pub commit_count: u32,
    pub created_at: String,
    pub first_date: String,
    pub last_date: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoStatus {
    pub repo_path: String,
    pub exists: bool,
    pub is_git_repo: bool,
    pub branch: Option<String>,
    pub is_detached_head: bool,
    pub head_sha: Option<String>,
    pub author_name: String,
    pub author_email: String,
    pub remote_url: Option<String>,
    pub remote_repo_label: Option<String>,
    pub ahead_count: u32,
    pub behind_count: u32,
    pub has_upstream: bool,
    pub is_working_tree_clean: bool,
    pub tracked_file_count: u32,
    pub total_commit_count: u32,
    /// First repository-local Git config key outside the allowlist, or a fixed text naming what else
    /// is refused (`gitdir` when `.git` is a file, a link or another `.git` inside it, a nested
    /// repository, a bad name in the index, too many files). When set, the tool refuses to run any
    /// other Git command on this repository.
    #[serde(default)]
    pub unsafe_config_key: Option<String>,
    pub latest_batch: Option<BatchRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedPorcelainBranchStatus {
    pub head_sha: Option<String>,
    pub branch: Option<String>,
    pub is_detached_head: bool,
    pub has_upstream: bool,
    pub ahead_count: u32,
    pub behind_count: u32,
    pub is_working_tree_clean: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushRepoResponse {
    pub pushed_branch: String,
    pub pushed_commit_count: u32,
    pub remote_repo_label: Option<String>,
    pub status: RepoStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitEntryInput {
    pub date: String,
    #[serde(deserialize_with = "deserialize_truncated_i64")]
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedCommit {
    pub date: String,
    pub iso_timestamp: String,
    pub unix_seconds: i64,
    pub tz_offset_no_colon: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewResponse {
    pub total_commits: usize,
    pub exceeds_safe_threshold: bool,
    pub threshold: usize,
    pub commits: Vec<PlannedCommit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteResponse {
    pub batch: BatchRecord,
    pub status: RepoStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoResponse {
    pub undone_batch: BatchRecord,
    pub status: RepoStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryResponse {
    pub history: Vec<BatchRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReposResponse {
    pub repos: Vec<GitHubRepoSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigAndStatusResponse {
    pub config: ToolConfig,
    pub status: RepoStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusResponse {
    pub status: RepoStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayContribution {
    pub date: String,
    pub count: u32,
    pub level: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContributionsSource {
    #[serde(rename = "graphql")]
    Graphql,
    #[serde(rename = "public-html")]
    PublicHtml,
    #[serde(rename = "gh-cli")]
    GhCli,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContributionsResponse {
    pub username: String,
    pub year: String,
    pub source: ContributionsSource,
    pub includes_private: bool,
    pub is_estimated_count: bool,
    pub total_contributions: u32,
    pub days: BTreeMap<String, DayContribution>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubAccountStatus {
    pub gh_installed: bool,
    pub authenticated: bool,
    pub login: Option<String>,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    pub html_url: Option<String>,
    pub user_id: Option<u64>,
    pub noreply_email: Option<String>,
    pub verified_emails: Vec<String>,
    pub email_scope_missing: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubRepoSummary {
    pub full_name: String,
    pub name: String,
    pub private: bool,
    pub default_branch: String,
    pub html_url: String,
    pub clone_url: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmailMatchStatus {
    #[serde(rename = "matched")]
    Matched,
    #[serde(rename = "noreply-matched")]
    NoreplyMatched,
    #[serde(rename = "mismatch")]
    Mismatch,
    #[serde(rename = "unknown")]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailMatchEvaluation {
    pub status: EmailMatchStatus,
    pub matched_email: Option<String>,
    pub suggested_noreply: Option<String>,
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickFolderResponse {
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
