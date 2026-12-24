//! The GitHub queries of Explore, run through `gh`.

use crate::{t, tf};
use std::collections::HashSet;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::Deserialize;

use super::patch::parse_patch;
use super::{
    BrowseError, BrowseErrorKind, Ci, CommentEntry, CommentPage, CommitDetail, CommitEntry,
    FileDiff, FileStatus, Gap, History, PrEntry, PrState, RepoEntry, RepoId, Sha, MAX_FILE_PAGE,
};
use crate::gh_cli::{GhFailure, GhRunError, GhService};
use crate::path_guard::redact_secrets;

const REPOS_PER_PAGE: usize = 100;
/// Stops a listing that never ends.
const MAX_REPO_PAGES: u32 = 100;
/// GitHub lists a commit's files 300 to a page.
const FILES_PER_PAGE: usize = 300;

const HISTORY_QUERY: &str = "query($owner: String!, $name: String!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    defaultBranchRef { target { ... on Commit {
      history(first: 30, after: $cursor) {
        pageInfo { hasNextPage endCursor }
        nodes {
          oid messageHeadline committedDate additions deletions url
          parents { totalCount }
          statusCheckRollup { state }
          author { name user { login } }
        }
      }
    } } }
  }
}";

const COMMIT_QUERY: &str = "query($owner: String!, $name: String!, $oid: GitObjectID!) {
  repository(owner: $owner, name: $name) {
    object(oid: $oid) { ... on Commit {
      associatedPullRequests(first: 10) {
        pageInfo { hasNextPage }
        nodes { number title body state isDraft url author { login } comments { totalCount } }
      }
      comments(first: 50) {
        pageInfo { hasNextPage }
        nodes { id author { login } body createdAt url }
      }
    } }
  }
}";

const PR_COMMENTS_QUERY: &str =
    "query($owner: String!, $name: String!, $number: Int!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      timelineItems(itemTypes: [ISSUE_COMMENT, PULL_REQUEST_REVIEW], first: 20, after: $cursor) {
        pageInfo { hasNextPage endCursor }
        nodes {
          __typename
          ... on IssueComment { id author { login } body createdAt url }
          ... on PullRequestReview { id author { login } body createdAt url }
        }
      }
    }
  }
}";

impl GhService {
    /// Every repository of the signed-in account, most recently pushed first.
    pub async fn browse_repos(&self) -> Result<Vec<RepoEntry>, BrowseError> {
        let mut repos = Vec::new();
        // A push between two requests can move a repository onto the next page as well.
        let mut seen = HashSet::new();
        for page in 1..=MAX_REPO_PAGES {
            let items: Vec<RawRepo> = self
                .rest(format!(
                    "user/repos?sort=pushed&per_page={REPOS_PER_PAGE}&page={page}"
                ))
                .await?;
            let last = items.len() < REPOS_PER_PAGE;
            repos.extend(items.into_iter().filter_map(|raw| {
                let id = RepoId::parse(&raw.full_name)?;
                seen.insert(id.clone()).then_some(RepoEntry {
                    id,
                    private: raw.private,
                    url: raw.html_url,
                })
            }));
            if last {
                return Ok(repos);
            }
        }
        Err(BrowseError {
            kind: BrowseErrorKind::TooLarge,
            message: t!(
                "Có quá nhiều repository để tải hết.",
                "There are too many repositories to load them all."
            ).into(),
        })
    }

    /// 30 commits of the default branch, starting after the cursor `after`.
    pub async fn browse_history(
        &self,
        repo: &RepoId,
        after: Option<&str>,
    ) -> Result<History, BrowseError> {
        let data: HistoryData = self
            .graphql(HISTORY_QUERY, repo, after.map(cursor).into_iter().collect())
            .await?;
        // An empty repository has no default branch.
        let Some(branch) = data.repository.default_branch_ref else {
            return Ok(History {
                commits: Vec::new(),
                next: None,
            });
        };
        let page = branch.target.history;
        Ok(History {
            next: page.page_info.next(),
            commits: page
                .nodes
                .into_iter()
                .filter_map(RawCommit::entry)
                .collect(),
        })
    }

    /// The first page of files, the pull requests and the comments of one commit.
    pub async fn browse_commit(
        &self,
        repo: &RepoId,
        sha: &Sha,
    ) -> Result<CommitDetail, BrowseError> {
        let oid = ("-f", format!("oid={}", sha.as_str()));
        let (files, details) = tokio::join!(
            self.commit_page(repo, sha, 1),
            self.graphql::<CommitData>(COMMIT_QUERY, repo, vec![oid])
        );
        let commit = files?;
        let details = details.and_then(|data| data.repository.object.ok_or_else(not_found));
        let mut gaps = Vec::new();
        let details = match details {
            Ok(details) => details,
            Err(error)
                if matches!(
                    error.kind,
                    BrowseErrorKind::RateLimited { .. } | BrowseErrorKind::SignedOut
                ) =>
            {
                return Err(error);
            }
            // The files are worth showing without them.
            Err(error) => {
                gaps.push(Gap::Extras(error));
                RawDetails::default()
            }
        };
        if details.associated_pull_requests.page_info.has_next_page {
            gaps.push(Gap::MorePrs);
        }
        if details.comments.page_info.has_next_page {
            gaps.push(Gap::MoreComments);
        }
        let merge = commit.parents.len() > 1;
        let (files, next_files) = commit.files(1);
        Ok(CommitDetail {
            files,
            next_files,
            prs: details
                .associated_pull_requests
                .nodes
                .into_iter()
                .map(RawPr::entry)
                .collect(),
            comments: details
                .comments
                .nodes
                .into_iter()
                .filter_map(RawComment::entry)
                .collect(),
            merge,
            gaps,
        })
    }

    /// Page `page` of a commit's files, and the number of the page after it.
    pub async fn browse_more_files(
        &self,
        repo: &RepoId,
        sha: &Sha,
        page: u32,
    ) -> Result<(Vec<Arc<FileDiff>>, Option<u32>), BrowseError> {
        Ok(self.commit_page(repo, sha, page).await?.files(page))
    }

    /// 20 conversation comments and review summaries of a pull request.
    pub async fn browse_pr_comments(
        &self,
        repo: &RepoId,
        number: u64,
        after: Option<&str>,
    ) -> Result<CommentPage, BrowseError> {
        // `-F` sends a number; `-f` would send a string, which `Int!` rejects.
        let mut values = vec![("-F", format!("number={number}"))];
        values.extend(after.map(cursor));
        let data: CommentsData = self.graphql(PR_COMMENTS_QUERY, repo, values).await?;
        let page = data.repository.pull_request.timeline_items;
        Ok(CommentPage {
            next: page.page_info.next(),
            comments: page
                .nodes
                .into_iter()
                .filter(|raw| {
                    raw.typename != "PullRequestReview" || !raw.body.trim().is_empty()
                })
                .filter_map(RawComment::entry)
                .collect(),
        })
    }

    async fn commit_page(
        &self,
        repo: &RepoId,
        sha: &Sha,
        page: u32,
    ) -> Result<RawDetail, BrowseError> {
        self.rest(format!(
            "repos/{}/commits/{}?per_page={FILES_PER_PAGE}&page={page}",
            repo.as_str(),
            sha.as_str()
        ))
        .await
    }

    async fn rest<T: DeserializeOwned>(&self, path: String) -> Result<T, BrowseError> {
        self.call(vec!["api".into(), path], "core").await
    }

    /// Runs `query` on `repo`; values travel as fields, never inside the query text.
    async fn graphql<T: DeserializeOwned>(
        &self,
        query: &str,
        repo: &RepoId,
        values: Vec<(&str, String)>,
    ) -> Result<T, BrowseError> {
        let mut args: Vec<String> = vec![
            "api".into(),
            "graphql".into(),
            "-f".into(),
            format!("query={query}"),
            "-f".into(),
            format!("owner={}", repo.owner()),
            "-f".into(),
            format!("name={}", repo.name()),
        ];
        for (flag, value) in values {
            args.push(flag.into());
            args.push(value);
        }
        let reply: Envelope<T> = self.call(args, "graphql").await?;
        // `gh` normally fails on these itself; data that comes with errors is not complete.
        if let Some(first) = reply.errors.into_iter().flatten().next() {
            let error = GhRunError {
                message: format!("gh: {}", first.message),
                not_found: false,
                status: None,
                kind: GhFailure::Other,
            };
            return Err(self.browse_error(error, "graphql").await);
        }
        reply.data.ok_or_else(|| unreadable(t!("thiếu dữ liệu", "data is missing")))
    }

    /// `resource` names the rate limit this call counts against.
    async fn call<T: DeserializeOwned>(
        &self,
        args: Vec<String>,
        resource: &str,
    ) -> Result<T, BrowseError> {
        let stdout = match self.runner.run(&args).await {
            Ok(stdout) => stdout,
            Err(error) => return Err(self.browse_error(error, resource).await),
        };
        // serde's own message can quote the reply, so only its place is reported.
        serde_json::from_str(&stdout).map_err(|e| {
            unreadable(&tf!(
                    "lỗi {:?} ở dòng {}, cột {}",
                    "{:?} error at line {}, column {}", e.classify(), e.line(), e.column()
                ))
        })
    }

    async fn browse_error(&self, error: GhRunError, resource: &str) -> BrowseError {
        // The first line is what `gh` says; the rest is the reply body, which may hold
        // private text.
        let said = error.message.lines().next().unwrap_or_default();
        let lower = said.to_ascii_lowercase();
        let status = error.status;
        let rate_limited = match status {
            Some(403 | 429) => lower.contains("rate limit"),
            // GraphQL reports its limit without a failing HTTP status.
            None => lower.contains("api rate limit") || lower.contains("secondary rate limit"),
            Some(_) => false,
        };
        let (kind, message) = if error.kind == GhFailure::NotFound {
            (BrowseErrorKind::NotInstalled, error.message.clone())
        } else if error.kind == GhFailure::TooLarge {
            (BrowseErrorKind::TooLarge, t!("Dữ liệu quá lớn", "Too much data").into())
        } else if error.kind == GhFailure::Timeout {
            (BrowseErrorKind::Timeout, error.message.clone())
        } else if status == Some(401) || lower.contains("gh auth login") {
            (
                BrowseErrorKind::SignedOut,
                t!("Chưa đăng nhập GitHub CLI.", "Not signed in to GitHub CLI.").into(),
            )
        } else if rate_limited {
            // A secondary limit does not show in `rate_limit`.
            let reset = if lower.contains("secondary") {
                None
            } else {
                self.rate_limit_reset(resource).await
            };
            (
                BrowseErrorKind::RateLimited { reset },
                t!(
                    "Đã vượt giới hạn yêu cầu của GitHub.",
                    "GitHub's request limit has been reached."
                ).into(),
            )
        } else if matches!(status, Some(404 | 422)) || lower.contains("could not resolve to") {
            return not_found();
        } else {
            (
                BrowseErrorKind::Other,
                tf!("GitHub CLI báo lỗi: {said}", "GitHub CLI reported: {said}"),
            )
        };
        BrowseError {
            kind,
            message: redact_secrets(&message),
        }
    }

    async fn rate_limit_reset(&self, resource: &str) -> Option<DateTime<Utc>> {
        let args = ["api".to_string(), "rate_limit".to_string()];
        let stdout = self.runner.run(&args).await.ok()?;
        let reply: serde_json::Value = serde_json::from_str(&stdout).ok()?;
        DateTime::from_timestamp(reply["resources"][resource]["reset"].as_i64()?, 0)
    }
}

fn not_found() -> BrowseError {
    BrowseError {
        kind: BrowseErrorKind::NotFound,
        message: t!("Không tìm thấy trên GitHub.", "Not found on GitHub.").into(),
    }
}

fn unreadable(why: &str) -> BrowseError {
    BrowseError {
        kind: BrowseErrorKind::Other,
        message: tf!(
            "Không đọc được dữ liệu từ GitHub CLI: {why}",
            "Could not read the data from GitHub CLI: {why}"
        ),
    }
}

fn cursor(after: &str) -> (&'static str, String) {
    ("-f", format!("cursor={after}"))
}

fn time(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// The name GitHub shows for a deleted account.
fn login(author: Option<Login>) -> String {
    author.map_or_else(|| "ghost".into(), |a| a.login)
}

#[derive(Deserialize)]
struct RawRepo {
    full_name: String,
    private: bool,
    html_url: String,
}

#[derive(Deserialize)]
struct Envelope<T> {
    data: Option<T>,
    errors: Option<Vec<GraphqlError>>,
}

#[derive(Deserialize)]
struct GraphqlError {
    message: String,
}

#[derive(Deserialize)]
struct Repository<T> {
    repository: T,
}

type HistoryData = Repository<RawBranch>;
type CommitData = Repository<RawObject>;
type CommentsData = Repository<RawPullRequest>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBranch {
    default_branch_ref: Option<RawRef>,
}

#[derive(Deserialize)]
struct RawRef {
    target: RawTarget,
}

#[derive(Deserialize)]
struct RawTarget {
    history: Page<RawCommit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    page_info: PageInfo,
    nodes: Vec<T>,
}

impl<T> Default for Page<T> {
    fn default() -> Self {
        Self {
            page_info: PageInfo::default(),
            nodes: Vec::new(),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

impl PageInfo {
    fn next(self) -> Option<String> {
        self.end_cursor.filter(|_| self.has_next_page)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCommit {
    oid: String,
    message_headline: String,
    committed_date: String,
    additions: u32,
    deletions: u32,
    url: String,
    parents: Count,
    status_check_rollup: Option<Rollup>,
    author: Option<RawAuthor>,
}

impl RawCommit {
    fn entry(self) -> Option<CommitEntry> {
        let ci = match self.status_check_rollup.as_ref().map(|r| r.state.as_str()) {
            Some("SUCCESS") => Ci::Passed,
            Some("FAILURE" | "ERROR") => Ci::Failed,
            Some("PENDING" | "EXPECTED") => Ci::Running,
            _ => Ci::None,
        };
        let author = self.author.and_then(|a| match a.user {
            Some(user) => Some(user.login),
            None => a.name,
        });
        Some(CommitEntry {
            sha: Sha::parse(&self.oid)?,
            title: self.message_headline,
            author: author.unwrap_or_default(),
            at: time(&self.committed_date)?,
            added: self.additions,
            removed: self.deletions,
            ci,
            parents: self.parents.total_count,
            url: self.url,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Count {
    total_count: u32,
}

#[derive(Deserialize)]
struct Rollup {
    state: String,
}

#[derive(Deserialize)]
struct RawAuthor {
    name: Option<String>,
    user: Option<Login>,
}

#[derive(Deserialize)]
struct Login {
    login: String,
}

#[derive(Deserialize)]
struct RawDetail {
    html_url: String,
    parents: Vec<serde::de::IgnoredAny>,
    #[serde(default)]
    files: Vec<RawFile>,
}

impl RawDetail {
    /// The files of page `page`, and the number of the next page.
    fn files(self, page: u32) -> (Vec<Arc<FileDiff>>, Option<u32>) {
        let more = self.files.len() >= FILES_PER_PAGE && page < MAX_FILE_PAGE;
        let commit_url = self.html_url;
        let files = self
            .files
            .into_iter()
            .map(|raw| Arc::new(raw.diff(&commit_url)))
            .collect();
        (files, more.then(|| page + 1))
    }
}

#[derive(Deserialize)]
struct RawFile {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    additions: u32,
    deletions: u32,
    patch: Option<String>,
    blob_url: Option<String>,
}

impl RawFile {
    fn diff(self, commit_url: &str) -> FileDiff {
        FileDiff {
            path: self.filename,
            old_path: self.previous_filename,
            status: match self.status.as_str() {
                "added" => FileStatus::Added,
                "modified" => FileStatus::Modified,
                "removed" => FileStatus::Removed,
                "renamed" => FileStatus::Renamed,
                _ => FileStatus::Other,
            },
            added: self.additions,
            removed: self.deletions,
            // A patch without a readable line counts as missing, not as "no changes".
            lines: self.patch.as_deref().map(parse_patch).filter(|lines| !lines.is_empty()),
            url: self.blob_url.unwrap_or_else(|| commit_url.to_string()),
        }
    }
}

#[derive(Deserialize)]
struct RawObject {
    object: Option<RawDetails>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawDetails {
    associated_pull_requests: Page<RawPr>,
    comments: Page<RawComment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPr {
    number: u64,
    title: String,
    body: String,
    state: String,
    is_draft: bool,
    url: String,
    author: Option<Login>,
    comments: Count,
}

impl RawPr {
    fn entry(self) -> PrEntry {
        PrEntry {
            number: self.number,
            title: self.title,
            body: self.body,
            state: match self.state.as_str() {
                "MERGED" => PrState::Merged,
                "CLOSED" => PrState::Closed,
                _ if self.is_draft => PrState::Draft,
                _ => PrState::Open,
            },
            author: login(self.author),
            url: self.url,
            comments: self.comments.total_count,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPullRequest {
    pull_request: RawTimeline,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTimeline {
    timeline_items: Page<RawComment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawComment {
    /// Asked for only where reviews and comments are mixed.
    #[serde(default, rename = "__typename")]
    typename: String,
    id: String,
    author: Option<Login>,
    body: String,
    created_at: Option<String>,
    url: String,
}

impl RawComment {
    fn entry(self) -> Option<CommentEntry> {
        Some(CommentEntry {
            id: self.id,
            author: login(self.author),
            body: self.body,
            at: time(&self.created_at?)?,
            url: self.url,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex;
    use std::time::Duration;

    use serde_json::{json, Value};

    use super::*;
    use crate::gh_cli::GhRunner;

    type Reply = Result<String, GhRunError>;
    type Responder = Box<dyn Fn(&[String]) -> Reply + Send + Sync>;

    /// Records every call and answers from a closure. With `gate`, the two halves of a commit
    /// wait for each other, so they only finish when they run at the same time.
    struct Mock {
        calls: Mutex<Vec<Vec<String>>>,
        reply: Responder,
        gate: Option<tokio::sync::Barrier>,
    }

    impl GhRunner for Mock {
        fn run<'a>(
            &'a self,
            args: &'a [String],
        ) -> Pin<Box<dyn Future<Output = Reply> + Send + 'a>> {
            Box::pin(async move {
                self.calls.lock().expect("calls").push(args.to_vec());
                if let Some(gate) = &self.gate {
                    gate.wait().await;
                }
                (self.reply)(args)
            })
        }
    }

    fn service(
        reply: impl Fn(&[String]) -> Reply + Send + Sync + 'static,
    ) -> (GhService, Arc<Mock>) {
        mock(reply, None)
    }

    fn mock(
        reply: impl Fn(&[String]) -> Reply + Send + Sync + 'static,
        gate: Option<tokio::sync::Barrier>,
    ) -> (GhService, Arc<Mock>) {
        let mock = Arc::new(Mock {
            calls: Mutex::default(),
            reply: Box::new(reply),
            gate,
        });
        (GhService::with_runner(mock.clone()), mock)
    }

    fn calls(mock: &Mock) -> Vec<Vec<String>> {
        mock.calls.lock().expect("calls").clone()
    }

    fn graphql(args: &[String]) -> bool {
        args.get(1).map(String::as_str) == Some("graphql")
    }

    /// The `-f` / `-F` values of a GraphQL call, without the query itself.
    fn variables(args: &[String]) -> Vec<(String, String)> {
        args[2..]
            .chunks(2)
            .filter(|pair| !pair[1].starts_with("query="))
            .map(|pair| (pair[0].clone(), pair[1].clone()))
            .collect()
    }

    fn query_text(args: &[String]) -> &str {
        args.iter()
            .find_map(|a| a.strip_prefix("query="))
            .expect("query")
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    fn repo() -> RepoId {
        RepoId::parse("cli/cli").expect("repo")
    }

    fn sha() -> Sha {
        Sha::parse(&"a".repeat(40)).expect("sha")
    }

    fn time(text: &str) -> DateTime<Utc> {
        text.parse().expect("time")
    }

    fn failure(message: &str, status: Option<u16>, kind: GhFailure) -> GhRunError {
        GhRunError {
            message: message.to_string(),
            not_found: kind == GhFailure::NotFound,
            status,
            kind,
        }
    }

    fn http(status: u16, message: &str) -> GhRunError {
        failure(message, Some(status), GhFailure::Http)
    }

    #[tokio::test]
    async fn repos_reads_pages_until_one_is_short() {
        let (gh, mock) = service(|args| {
            let page: usize = args[1].rsplit('=').next().unwrap().parse().unwrap();
            let count = if page < 3 { 100 } else { 30 };
            let items: Vec<Value> = (0..count)
                .map(|i| {
                    let name = format!("me/r{page}-{i}");
                    json!({
                        "full_name": name,
                        "private": i == 0,
                        "html_url": format!("https://github.com/{name}"),
                    })
                })
                .collect();
            Ok(Value::from(items).to_string())
        });

        let repos = gh.browse_repos().await.expect("repos");

        assert_eq!(repos.len(), 230);
        assert_eq!(repos[0].id.as_str(), "me/r1-0");
        assert!(repos[0].private);
        assert!(!repos[1].private);
        assert_eq!(repos[229].url, "https://github.com/me/r3-29");
        let paths: Vec<_> = calls(&mock).iter().map(|c| c.join(" ")).collect();
        assert_eq!(
            paths,
            [1, 2, 3].map(|n| format!("api user/repos?sort=pushed&per_page=100&page={n}"))
        );
    }

    fn history_node(digit: char, state: Value) -> Value {
        json!({
            "oid": digit.to_string().repeat(40),
            "messageHeadline": "feat: a \"title\"",
            "committedDate": "2026-12-01T10:00:00Z",
            "additions": 12,
            "deletions": 3,
            "url": "https://github.com/cli/cli/commit/1",
            "parents": { "totalCount": 2 },
            "statusCheckRollup": state,
            "author": { "name": "Full Name", "user": { "login": "octo" } },
        })
    }

    fn history_reply(nodes: Vec<Value>, more: bool) -> String {
        json!({ "data": { "repository": { "defaultBranchRef": { "target": { "history": {
            "pageInfo": { "hasNextPage": more, "endCursor": "abc 29" },
            "nodes": nodes,
        } } } } } })
        .to_string()
    }

    #[tokio::test]
    async fn history_is_one_graphql_call_with_values_as_fields() {
        let (gh, mock) = service(|_| {
            let mut no_user = history_node('2', Value::Null);
            no_user["author"]["user"] = Value::Null;
            Ok(history_reply(
                vec![history_node('1', json!({ "state": "SUCCESS" })), no_user],
                true,
            ))
        });

        let history = gh.browse_history(&repo(), None).await.expect("history");

        let first = &history.commits[0];
        assert_eq!(first.sha.as_str(), "1".repeat(40));
        assert_eq!(first.title, "feat: a \"title\"");
        assert_eq!(first.author, "octo");
        assert_eq!(first.at, time("2026-12-01T10:00:00Z"));
        assert_eq!((first.added, first.removed, first.parents), (12, 3, 2));
        assert_eq!(first.ci, Ci::Passed);
        assert_eq!(first.url, "https://github.com/cli/cli/commit/1");
        assert_eq!(history.commits[1].author, "Full Name");
        assert_eq!(history.next.as_deref(), Some("abc 29"));

        let calls = calls(&mock);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0][..2], ["api", "graphql"]);
        assert_eq!(
            variables(&calls[0]),
            pairs(&[("-f", "owner=cli"), ("-f", "name=cli")])
        );
        let query = query_text(&calls[0]);
        assert!(query.contains("defaultBranchRef"));
        assert!(query.contains("history(first: 30, after: $cursor)"));
        assert!(query.contains("messageHeadline"));
        assert!(!query.contains("cli"), "values are never pasted into the query");
    }

    #[tokio::test]
    async fn history_passes_the_cursor_and_ends_without_a_next_page() {
        let (gh, mock) = service(|_| Ok(history_reply(Vec::new(), false)));

        let history = gh
            .browse_history(&repo(), Some("abc 29"))
            .await
            .expect("history");

        assert_eq!(history.next, None);
        assert!(variables(&calls(&mock)[0]).contains(&("-f".into(), "cursor=abc 29".into())));
    }

    #[tokio::test]
    async fn history_of_an_empty_repo_is_empty() {
        let (gh, _) = service(|_| {
            Ok(json!({ "data": { "repository": { "defaultBranchRef": null } } }).to_string())
        });

        let history = gh.browse_history(&repo(), None).await.expect("history");

        assert_eq!(
            history,
            History {
                commits: Vec::new(),
                next: None
            }
        );
    }

    #[tokio::test]
    async fn history_maps_the_check_states() {
        let states = [
            (json!({ "state": "SUCCESS" }), Ci::Passed),
            (json!({ "state": "FAILURE" }), Ci::Failed),
            (json!({ "state": "ERROR" }), Ci::Failed),
            (json!({ "state": "PENDING" }), Ci::Running),
            (json!({ "state": "EXPECTED" }), Ci::Running),
            (Value::Null, Ci::None),
        ];
        let nodes: Vec<Value> = states
            .iter()
            .map(|(state, _)| history_node('1', state.clone()))
            .collect();
        let (gh, _) = service(move |_| Ok(history_reply(nodes.clone(), false)));

        let history = gh.browse_history(&repo(), None).await.expect("history");

        let got: Vec<Ci> = history.commits.iter().map(|c| c.ci).collect();
        assert_eq!(got, states.map(|(_, ci)| ci));
    }

    fn files_reply(count: usize, parents: usize) -> String {
        let files: Vec<Value> = (0..count)
            .map(|i| {
                json!({
                    "filename": format!("f{i}"),
                    "status": "modified",
                    "additions": 1,
                    "deletions": 0,
                    "blob_url": "https://github.com/cli/cli/blob/x/f",
                    "patch": "@@ -1 +1 @@",
                })
            })
            .collect();
        json!({
            "html_url": "https://github.com/cli/cli/commit/x",
            "parents": vec![json!({}); parents],
            "files": files,
        })
        .to_string()
    }

    fn details_reply() -> String {
        json!({ "data": { "repository": { "object": {
            "associatedPullRequests": { "pageInfo": { "hasNextPage": false }, "nodes": [
                {
                    "number": 7, "title": "Seven", "body": "why", "state": "MERGED",
                    "isDraft": false, "url": "https://github.com/cli/cli/pull/7",
                    "author": { "login": "octo" }, "comments": { "totalCount": 4 },
                },
                {
                    "number": 8, "title": "Eight", "body": "", "state": "OPEN",
                    "isDraft": true, "url": "https://github.com/cli/cli/pull/8",
                    "author": null, "comments": { "totalCount": 0 },
                },
                {
                    "number": 9, "title": "Nine", "body": "", "state": "OPEN",
                    "isDraft": false, "url": "u", "author": null,
                    "comments": { "totalCount": 0 },
                },
                {
                    "number": 10, "title": "Ten", "body": "", "state": "CLOSED",
                    "isDraft": true, "url": "u", "author": null,
                    "comments": { "totalCount": 0 },
                },
            ] },
            "comments": { "pageInfo": { "hasNextPage": false }, "nodes": [
                {
                    "id": "CC_1", "author": { "login": "octo" }, "body": "nice",
                    "createdAt": "2026-12-02T08:00:00Z",
                    "url": "https://github.com/cli/cli/commit/x#c1",
                },
            ] },
        } } } })
        .to_string()
    }

    #[tokio::test]
    async fn commit_asks_for_files_and_details_at_the_same_time() {
        let (gh, mock) = mock(
            |args| {
                Ok(if graphql(args) {
                    details_reply()
                } else {
                    files_reply(2, 2)
                })
            },
            Some(tokio::sync::Barrier::new(2)),
        );

        let (repo, sha) = (repo(), sha());
        let detail = tokio::time::timeout(Duration::from_secs(5), gh.browse_commit(&repo, &sha))
            .await
            .expect("both halves in flight")
            .expect("commit");

        assert!(detail.merge);
        assert_eq!(detail.next_files, None);
        assert_eq!(detail.files.len(), 2);
        let states: Vec<_> = detail.prs.iter().map(|p| p.state).collect();
        assert_eq!(
            states,
            [PrState::Merged, PrState::Draft, PrState::Open, PrState::Closed]
        );
        let pr = &detail.prs[0];
        assert_eq!((pr.number, pr.title.as_str(), pr.body.as_str()), (7, "Seven", "why"));
        assert_eq!((pr.author.as_str(), pr.comments), ("octo", 4));
        assert_eq!(pr.url, "https://github.com/cli/cli/pull/7");
        assert_eq!(detail.prs[1].author, "ghost");
        let comment = &detail.comments[0];
        assert_eq!((comment.id.as_str(), comment.body.as_str()), ("CC_1", "nice"));
        assert_eq!(comment.at, time("2026-12-02T08:00:00Z"));

        let calls = calls(&mock);
        let rest = calls.iter().find(|c| !graphql(c)).expect("REST");
        assert_eq!(
            rest.join(" "),
            format!("api repos/cli/cli/commits/{}?per_page=300&page=1", sha.as_str())
        );
        let details = calls.iter().find(|c| graphql(c)).expect("GraphQL");
        assert_eq!(
            variables(details),
            pairs(&[
                ("-f", "owner=cli"),
                ("-f", "name=cli"),
                ("-f", &format!("oid={}", sha.as_str())),
            ])
        );
        let query = query_text(details);
        assert!(query.contains("object(oid: $oid)"));
        assert!(query.contains("associatedPullRequests(first: 10)"));
        assert!(query.contains("comments(first: 50)"));
        assert_eq!(query.matches("pageInfo { hasNextPage }").count(), 2);
        assert_eq!(detail.gaps, []);
    }

    #[tokio::test]
    async fn commit_says_when_a_list_was_cut_off() {
        let (gh, _) = service(|args| {
            Ok(if graphql(args) {
                let mut reply: Value = serde_json::from_str(&details_reply()).expect("JSON");
                let commit = &mut reply["data"]["repository"]["object"];
                for list in ["associatedPullRequests", "comments"] {
                    commit[list]["pageInfo"]["hasNextPage"] = true.into();
                }
                reply.to_string()
            } else {
                files_reply(1, 1)
            })
        });

        let detail = gh.browse_commit(&repo(), &sha()).await.expect("commit");

        assert_eq!(detail.gaps, [Gap::MorePrs, Gap::MoreComments]);
        assert_eq!((detail.prs.len(), detail.comments.len()), (4, 1));
    }

    #[tokio::test]
    async fn commit_files_keep_status_rename_and_missing_patch() {
        let (gh, _) = service(|args| {
            if graphql(args) {
                return Ok(details_reply());
            }
            let file = |name: &str, status: &str| {
                json!({ "filename": name, "status": status, "additions": 2, "deletions": 1,
                        "blob_url": format!("https://github.com/cli/cli/blob/x/{name}"),
                        "patch": "@@ -1 +1 @@" })
            };
            let renamed = json!({ "filename": "new", "previous_filename": "old",
                "status": "renamed", "additions": 0, "deletions": 0, "blob_url": null });
            let unreadable = json!({ "filename": "u", "status": "modified", "additions": 1,
                "deletions": 0, "blob_url": null, "patch": "+no header" });
            Ok(json!({
                "html_url": "https://github.com/cli/cli/commit/x",
                "parents": [{}],
                "files": [file("a", "added"), file("m", "modified"), file("r", "removed"),
                          file("c", "copied"), renamed, unreadable],
            })
            .to_string())
        });

        let detail = gh.browse_commit(&repo(), &sha()).await.expect("commit");

        assert!(!detail.merge);
        let states: Vec<_> = detail.files.iter().map(|f| f.status).collect();
        assert_eq!(
            states,
            [
                FileStatus::Added,
                FileStatus::Modified,
                FileStatus::Removed,
                FileStatus::Other,
                FileStatus::Renamed,
                FileStatus::Modified
            ]
        );
        let first = &detail.files[0];
        assert_eq!((first.path.as_str(), first.added, first.removed), ("a", 2, 1));
        assert_eq!(first.url, "https://github.com/cli/cli/blob/x/a");
        assert!(first.lines.is_some());
        let renamed = &detail.files[4];
        assert_eq!(renamed.old_path.as_deref(), Some("old"));
        assert_eq!(renamed.lines, None);
        assert_eq!(renamed.url, "https://github.com/cli/cli/commit/x");
        assert_eq!(detail.files[5].lines, None, "an unreadable patch is a missing one");
    }

    #[tokio::test]
    async fn files_come_in_pages_of_300_and_page_10_is_the_last() {
        let (gh, mock) = service(|args| {
            Ok(if graphql(args) {
                details_reply()
            } else if args[1].ends_with("page=3") {
                files_reply(153, 1)
            } else {
                files_reply(300, 1)
            })
        });

        let first = gh.browse_commit(&repo(), &sha()).await.expect("commit");
        assert_eq!(first.next_files, Some(2));

        let (files, next) = gh.browse_more_files(&repo(), &sha(), 2).await.expect("2");
        assert_eq!((files.len(), next), (300, Some(3)));
        let (files, next) = gh.browse_more_files(&repo(), &sha(), 3).await.expect("3");
        assert_eq!((files.len(), next), (153, None));
        let (_, next) = gh.browse_more_files(&repo(), &sha(), 9).await.expect("9");
        assert_eq!(next, Some(MAX_FILE_PAGE));
        let (_, next) = gh
            .browse_more_files(&repo(), &sha(), MAX_FILE_PAGE)
            .await
            .expect("10");
        assert_eq!(next, None);
        assert_eq!(
            calls(&mock).last().expect("call").join(" "),
            format!(
                "api repos/cli/cli/commits/{}?per_page=300&page=10",
                sha().as_str()
            )
        );
    }

    #[tokio::test]
    async fn commit_keeps_its_files_when_only_the_details_fail() {
        let (gh, _) = service(|args| {
            if graphql(args) {
                Err(failure("gh: something went wrong", None, GhFailure::Other))
            } else {
                Ok(files_reply(1, 1))
            }
        });

        let detail = gh.browse_commit(&repo(), &sha()).await.expect("files");

        assert_eq!(detail.files.len(), 1);
        assert!(detail.prs.is_empty() && detail.comments.is_empty());
        assert_eq!(
            detail.gaps,
            [Gap::Extras(BrowseError {
                kind: BrowseErrorKind::Other,
                message: "GitHub CLI báo lỗi: gh: something went wrong".into(),
            })]
        );
    }

    #[tokio::test]
    async fn unusable_details_are_a_gap() {
        for (reply, kind) in [
            (
                json!({ "data": { "repository": { "object": null } } }),
                BrowseErrorKind::NotFound,
            ),
            (
                json!({ "data": { "repository": { "object": null } },
                        "errors": [{ "message": "timed out" }] }),
                BrowseErrorKind::Other,
            ),
        ] {
            let (gh, _) = service(move |args| {
                Ok(if graphql(args) {
                    reply.to_string()
                } else {
                    files_reply(1, 1)
                })
            });

            let detail = gh.browse_commit(&repo(), &sha()).await.expect("files");

            assert!(
                matches!(&detail.gaps[..], [Gap::Extras(e)] if e.kind == kind),
                "{:?}",
                detail.gaps
            );
        }
    }

    #[tokio::test]
    async fn a_reply_with_errors_is_not_read_as_an_empty_repo() {
        let (gh, _) = service(|_| {
            Ok(json!({ "data": { "repository": { "defaultBranchRef": null } },
                       "errors": [{ "message": "Something broke" }] })
            .to_string())
        });

        let err = gh
            .browse_history(&repo(), None)
            .await
            .expect_err("not an empty repo");

        assert_eq!(err.kind, BrowseErrorKind::Other);
        assert!(err.message.contains("Something broke"), "{}", err.message);
    }

    fn repo_page(names: impl Iterator<Item = usize>) -> String {
        let items: Vec<Value> = names
            .map(|n| json!({ "full_name": format!("me/r{n}"), "private": false, "html_url": "u" }))
            .collect();
        Value::from(items).to_string()
    }

    #[tokio::test]
    async fn a_repo_that_moved_between_pages_is_listed_once() {
        let (gh, _) = service(|args| {
            Ok(if args[1].ends_with("page=1") {
                repo_page(0..100)
            } else {
                repo_page(99..101)
            })
        });

        let repos = gh.browse_repos().await.expect("repos");

        assert_eq!(repos.len(), 101);
        assert_eq!(repos[100].id.as_str(), "me/r100");
    }

    #[tokio::test]
    async fn repos_stop_after_100_pages_and_say_so() {
        // Full pages up to one past the cap, then an error, so a missing cap fails instead of
        // looping for ever.
        let (gh, mock) = service(|args| {
            let page: u32 = args[1].rsplit('=').next().unwrap().parse().unwrap();
            if page <= 101 {
                Ok(repo_page(0..100))
            } else {
                Err(failure("asked too far", None, GhFailure::Other))
            }
        });

        let err = gh.browse_repos().await.expect_err("endless list");

        assert_eq!(err.kind, BrowseErrorKind::TooLarge);
        assert_eq!(calls(&mock).len(), 100);
    }

    #[tokio::test]
    async fn an_unreadable_reply_does_not_quote_the_reply() {
        let (gh, _) = service(|_| {
            Ok(json!([{ "full_name": "a/b", "private": "private text", "html_url": "u" }])
                .to_string())
        });

        let err = gh.browse_repos().await.expect_err("wrong type");

        assert!(!err.message.contains("private text"), "{}", err.message);
    }

    #[tokio::test]
    async fn commit_fails_when_the_details_hit_a_rate_limit_or_sign_in() {
        for (error, expected) in [
            (
                failure(
                    "gh: API rate limit exceeded for user ID 1.",
                    None,
                    GhFailure::Other,
                ),
                BrowseErrorKind::RateLimited {
                    reset: DateTime::from_timestamp(2000, 0),
                },
            ),
            (
                http(401, "gh: Bad credentials (HTTP 401)"),
                BrowseErrorKind::SignedOut,
            ),
        ] {
            let (gh, _) = service(move |args| {
                if graphql(args) {
                    Err(error.clone())
                } else if args[1] == "rate_limit" {
                    Ok(rate_limit_reply())
                } else {
                    Ok(files_reply(1, 1))
                }
            });

            let err = gh.browse_commit(&repo(), &sha()).await.expect_err("fails");

            assert_eq!(err.kind, expected);
        }
    }

    fn comment(id: &str, body: &str) -> Value {
        json!({
            "id": id, "author": { "login": "octo" }, "body": body,
            "createdAt": "2026-12-03T09:00:00Z", "url": "https://github.com/cli/cli/pull/7#x",
        })
    }

    #[tokio::test]
    async fn pr_comments_leave_out_reviews_without_text() {
        let (gh, mock) = service(|_| {
            let mut empty = comment("R_2", "  \n");
            empty["__typename"] = "PullRequestReview".into();
            let mut review = comment("R_3", "looks good");
            review["__typename"] = "PullRequestReview".into();
            let mut issue = comment("IC_1", "hello");
            issue["__typename"] = "IssueComment".into();
            Ok(json!({ "data": { "repository": { "pullRequest": { "timelineItems": {
                "pageInfo": { "hasNextPage": true, "endCursor": "c20" },
                "nodes": [issue, empty, review],
            } } } } })
            .to_string())
        });

        let page = gh
            .browse_pr_comments(&repo(), 7, None)
            .await
            .expect("comments");

        let ids: Vec<_> = page.comments.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["IC_1", "R_3"]);
        assert_eq!(page.next.as_deref(), Some("c20"));
        assert_eq!(page.comments[0].author, "octo");
        let calls = calls(&mock);
        assert_eq!(calls.len(), 1);
        assert_eq!(
            variables(&calls[0]),
            pairs(&[("-f", "owner=cli"), ("-f", "name=cli"), ("-F", "number=7")])
        );
        assert!(query_text(&calls[0]).contains(
            "timelineItems(itemTypes: [ISSUE_COMMENT, PULL_REQUEST_REVIEW], first: 20, after: $cursor)"
        ));
    }

    #[tokio::test]
    async fn pr_comments_pass_the_cursor() {
        let (gh, mock) = service(|_| {
            Ok(json!({ "data": { "repository": { "pullRequest": { "timelineItems": {
                "pageInfo": { "hasNextPage": false, "endCursor": "c40" },
                "nodes": [],
            } } } } })
            .to_string())
        });

        let page = gh
            .browse_pr_comments(&repo(), 7, Some("c20"))
            .await
            .expect("comments");

        assert_eq!(page.next, None);
        assert!(variables(&calls(&mock)[0]).contains(&("-f".into(), "cursor=c20".into())));
    }

    fn rate_limit_reply() -> String {
        json!({ "resources": {
            "core": { "reset": 1000 },
            "graphql": { "reset": 2000 },
        } })
        .to_string()
    }

    async fn history_error(error: GhRunError) -> BrowseError {
        let (gh, _) = service(move |args| {
            if args[1] == "rate_limit" {
                Ok(rate_limit_reply())
            } else {
                Err(error.clone())
            }
        });
        gh.browse_history(&repo(), None).await.expect_err("fails")
    }

    #[tokio::test]
    async fn errors_are_told_apart() {
        let limited = |seconds| BrowseErrorKind::RateLimited {
            reset: seconds,
        };
        let graphql_reset = limited(DateTime::from_timestamp(2000, 0));
        for (error, expected) in [
            (
                failure("missing", None, GhFailure::NotFound),
                BrowseErrorKind::NotInstalled,
            ),
            (http(401, "gh: Bad credentials"), BrowseErrorKind::SignedOut),
            (
                failure(
                    "To get started with GitHub CLI, please run:  gh auth login",
                    None,
                    GhFailure::Other,
                ),
                BrowseErrorKind::SignedOut,
            ),
            (
                http(403, "gh: API rate limit exceeded for user ID 1. (HTTP 403)"),
                graphql_reset.clone(),
            ),
            (
                http(429, "gh: API rate limit exceeded (HTTP 429)"),
                graphql_reset.clone(),
            ),
            (
                failure("gh: API rate limit exceeded", None, GhFailure::Other),
                graphql_reset,
            ),
            // A secondary limit has no reset time of its own.
            (
                http(403, "gh: You have exceeded a secondary rate limit (HTTP 403)"),
                limited(None),
            ),
            (
                failure(
                    "gh: You have exceeded a secondary rate limit",
                    None,
                    GhFailure::Other,
                ),
                limited(None),
            ),
            (
                http(403, "gh: Resource not accessible (HTTP 403)"),
                BrowseErrorKind::Other,
            ),
            (http(404, "gh: Not Found (HTTP 404)"), BrowseErrorKind::NotFound),
            (http(422, "gh: No commit found (HTTP 422)"), BrowseErrorKind::NotFound),
            (
                failure(
                    "gh: Could not resolve to a Repository with the name 'a/b'.",
                    None,
                    GhFailure::Other,
                ),
                BrowseErrorKind::NotFound,
            ),
            (
                failure("over", None, GhFailure::TooLarge),
                BrowseErrorKind::TooLarge,
            ),
            (
                failure("slow", None, GhFailure::Timeout),
                BrowseErrorKind::Timeout,
            ),
            (http(502, "gh: Server Error (HTTP 502)"), BrowseErrorKind::Other),
        ] {
            let text = error.message.clone();
            assert_eq!(history_error(error).await.kind, expected, "{text}");
        }
    }

    #[tokio::test]
    async fn a_rest_rate_limit_reads_the_core_reset() {
        let (gh, mock) = service(|args| {
            if args[1] == "rate_limit" {
                Ok(rate_limit_reply())
            } else {
                Err(http(403, "gh: API rate limit exceeded (HTTP 403)"))
            }
        });

        let err = gh.browse_repos().await.expect_err("limited");

        assert_eq!(
            err.kind,
            BrowseErrorKind::RateLimited {
                reset: DateTime::from_timestamp(1000, 0)
            }
        );
        assert_eq!(calls(&mock)[1], ["api", "rate_limit"]);
    }

    #[tokio::test]
    async fn error_messages_are_redacted_and_leave_the_reply_body_out() {
        let err = history_error(failure(
            "gh: broke with ghp_1234567890abcdef\n{\"data\":{\"body\":\"private text\"}}",
            None,
            GhFailure::Other,
        ))
        .await;
        assert!(err.message.contains("gh: broke with <REDACTED>"), "{}", err.message);
        assert!(!err.message.contains("private text"));

        let too_large = history_error(failure("over", None, GhFailure::TooLarge)).await;
        assert_eq!(too_large.message, "Dữ liệu quá lớn");
    }

    #[tokio::test]
    async fn an_unreadable_reply_is_an_error() {
        let (gh, _) = service(|_| Ok("<html>".to_string()));

        let err = gh.browse_repos().await.expect_err("not JSON");

        assert_eq!(err.kind, BrowseErrorKind::Other);
        assert!(err.message.starts_with("Không đọc được dữ liệu"));
    }

    /// Calls the real API for a public repository:
    /// `cargo test -p git-canvas-core --locked live_public_repo -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "needs gh signed in and the network"]
    async fn live_public_repo() {
        let gh = GhService::new();
        let repo = repo();

        let repos = gh.browse_repos().await.expect("repos");
        println!("repos: {} entries", repos.len());

        let history = gh.browse_history(&repo, None).await.expect("history");
        println!(
            "history: {} commits, next={}",
            history.commits.len(),
            history.next.is_some()
        );
        let older = gh
            .browse_history(&repo, history.next.as_deref())
            .await
            .expect("second page");
        println!("history page 2: {} commits", older.commits.len());

        let head = &history.commits[0];
        println!("head: {head:?}");
        let detail = gh.browse_commit(&repo, &head.sha).await.expect("commit");
        println!(
            "commit: {} files, next_files={:?}, merge={}, {} prs, {} comments",
            detail.files.len(),
            detail.next_files,
            detail.merge,
            detail.prs.len(),
            detail.comments.len()
        );
        if let Some(pr) = detail.prs.first() {
            println!("pr: #{} {:?} comments={}", pr.number, pr.state, pr.comments);
            let page = gh
                .browse_pr_comments(&repo, pr.number, None)
                .await
                .expect("pr comments");
            println!(
                "pr comments: {}, next={}",
                page.comments.len(),
                page.next.is_some()
            );
        }

        // A merge of 453 files.
        let big = Sha::parse("26256ff0a0a6ce42e0f50d28a0e78264129251e0").expect("sha");
        let detail = gh.browse_commit(&repo, &big).await.expect("big commit");
        println!(
            "big: {} files, next_files={:?}, merge={}",
            detail.files.len(),
            detail.next_files,
            detail.merge
        );
        let (files, next) = gh.browse_more_files(&repo, &big, 2).await.expect("page 2");
        println!("big page 2: {} files, next={next:?}", files.len());

        let unknown = Sha::parse(&"0".repeat(40)).expect("sha");
        println!("unknown sha: {:?}", gh.browse_commit(&repo, &unknown).await.err());
        let missing = RepoId::parse("cli/no-such-repo-zz").expect("repo");
        println!("missing repo: {:?}", gh.browse_history(&missing, None).await.err());
    }
}
