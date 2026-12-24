use crate::{lang, t, tf};
use std::collections::BTreeMap;

use crate::git::extract_github_repo_label;
use crate::models::{GitHubRepoSummary, RepoStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StepId {
    Sync = 1,
    Repo = 2,
    Paint = 3,
    Commits = 4,
    Push = 5,
}

impl StepId {
    pub fn as_u8(self) -> u8 {
        self as u8
    }

    pub fn index(self) -> usize {
        (self as usize) - 1
    }

    pub fn from_index(idx: usize) -> Option<Self> {
        match idx {
            0 => Some(Self::Sync),
            1 => Some(Self::Repo),
            2 => Some(Self::Paint),
            3 => Some(Self::Commits),
            4 => Some(Self::Push),
            _ => None,
        }
    }

    pub fn all() -> [Self; 5] {
        [
            Self::Sync,
            Self::Repo,
            Self::Paint,
            Self::Commits,
            Self::Push,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActivityKind {
    Sync,
    Repo,
    Schedule,
    Preview,
    Execute,
    Undo,
    Push,
}

pub fn activity_label(kind: ActivityKind) -> &'static str {
    match kind {
        ActivityKind::Sync => t!("Đang tải biểu đồ GitHub…", "Loading the GitHub graph…"),
        ActivityKind::Repo => t!("Đang cập nhật repo…", "Updating the repo…"),
        ActivityKind::Schedule => t!("Đang lưu khung giờ & mẫu message…", "Saving hours & message templates…"),
        ActivityKind::Preview => t!("Đang tạo bản xem trước…", "Preparing the preview…"),
        ActivityKind::Execute => t!("Đang tạo commit cục bộ…", "Creating local commits…"),
        ActivityKind::Undo => t!("Đang hoàn tác đợt commit…", "Undoing the batch…"),
        ActivityKind::Push => t!("Đang push lên GitHub…", "Pushing to GitHub…"),
    }
}

pub fn activity_step(kind: ActivityKind) -> StepId {
    match kind {
        ActivityKind::Sync => StepId::Sync,
        ActivityKind::Repo => StepId::Repo,
        ActivityKind::Schedule
        | ActivityKind::Preview
        | ActivityKind::Execute
        | ActivityKind::Undo => StepId::Commits,
        ActivityKind::Push => StepId::Push,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Forward = 1,
    Backward = -1,
}

fn step_direction(prev: StepId, next: StepId) -> Direction {
    if next >= prev {
        Direction::Forward
    } else {
        Direction::Backward
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoFocusTarget {
    Repo,
    Origin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepoFocusRequest {
    pub target: RepoFocusTarget,
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowSession {
    pub selected_step_id: StepId,
    pub startup_applied: bool,
    pub user_selected: bool,
    pub direction: Direction,
    pub active_counts: BTreeMap<ActivityKind, usize>,
    pub failed_step_id: Option<StepId>,
    pub repo_focus: Option<RepoFocusRequest>,
}

impl Default for WorkflowSession {
    fn default() -> Self {
        Self::new(StepId::Sync)
    }
}

impl WorkflowSession {
    pub fn new(initial: StepId) -> Self {
        Self {
            selected_step_id: initial,
            startup_applied: false,
            user_selected: false,
            direction: Direction::Forward,
            active_counts: BTreeMap::new(),
            failed_step_id: None,
            repo_focus: None,
        }
    }

    pub fn settle_startup(&mut self, computed_next: StepId) -> bool {
        if self.startup_applied || self.user_selected {
            return false;
        }
        self.startup_applied = true;
        self.direction = step_direction(self.selected_step_id, computed_next);
        self.selected_step_id = computed_next;
        true
    }

    pub fn select_step(&mut self, step: StepId) {
        self.direction = step_direction(self.selected_step_id, step);
        self.selected_step_id = step;
        self.user_selected = true;
    }

    pub fn focus_repo_step(&mut self, target: RepoFocusTarget) {
        self.direction = step_direction(self.selected_step_id, StepId::Repo);
        self.selected_step_id = StepId::Repo;
        self.user_selected = true;
        let next_seq = self.repo_focus.map_or(1, |req| req.seq.saturating_add(1));
        self.repo_focus = Some(RepoFocusRequest {
            target,
            seq: next_seq,
        });
    }

    pub fn advance_after_execute(&mut self) {
        if self.selected_step_id == StepId::Commits {
            self.selected_step_id = StepId::Push;
            self.direction = Direction::Forward;
        }
    }

    pub fn activity_start(&mut self, kind: ActivityKind) {
        *self.active_counts.entry(kind).or_insert(0) += 1;
        self.failed_step_id = None;
    }

    pub fn activity_end(&mut self, kind: ActivityKind, ok: bool) {
        if let Some(count) = self.active_counts.get_mut(&kind) {
            if *count <= 1 {
                self.active_counts.remove(&kind);
            } else {
                *count -= 1;
            }
        }
        if !ok {
            self.failed_step_id = Some(activity_step(kind));
        }
    }

    fn has_active(&self, kind: ActivityKind) -> bool {
        self.active_counts.get(&kind).copied().unwrap_or(0) > 0
    }

    pub fn running_activity(&self) -> Option<ActivityKind> {
        const PRECEDENCE: [ActivityKind; 7] = [
            ActivityKind::Push,
            ActivityKind::Execute,
            ActivityKind::Undo,
            ActivityKind::Preview,
            ActivityKind::Repo,
            ActivityKind::Schedule,
            ActivityKind::Sync,
        ];
        PRECEDENCE.into_iter().find(|&kind| self.has_active(kind))
    }

    pub fn is_repo_busy(&self) -> bool {
        const REPO_OPS: [ActivityKind; 6] = [
            ActivityKind::Repo,
            ActivityKind::Schedule,
            ActivityKind::Preview,
            ActivityKind::Execute,
            ActivityKind::Undo,
            ActivityKind::Push,
        ];
        REPO_OPS.into_iter().any(|kind| self.has_active(kind))
    }

    pub fn is_pushing(&self) -> bool {
        self.has_active(ActivityKind::Push)
    }

    pub fn is_syncing(&self) -> bool {
        self.has_active(ActivityKind::Sync)
    }
}

/// Whether commits may be created in this repository: a git repo on a branch, with a
/// local author and no repo-local config that the tool refuses to run Git with.
pub fn is_repo_ready(status: &RepoStatus) -> bool {
    status.is_git_repo
        && !status.is_detached_head
        && !status.author_name.trim().is_empty()
        && !status.author_email.trim().is_empty()
        && status.unsafe_config_key.is_none()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Done,
    Current,
    Upcoming,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowStep {
    pub id: StepId,
    pub title: &'static str,
    pub subtitle: String,
    pub state: StepState,
    pub badge: Option<String>,
}

pub struct WorkflowInput<'a> {
    pub matched_sync_username: Option<&'a str>,
    pub matched_sync_total_contributions: u32,
    pub repo_status: Option<&'a RepoStatus>,
    pub repo_ready: bool,
    pub is_repo_healthy: bool,
    pub account_authenticated: bool,
    pub planned_commit_total: u32,
    pub preview_total_commits: Option<usize>,
    pub last_created_batch_count: Option<u32>,
}

pub struct ComputedWorkflow {
    pub steps: Vec<WorkflowStep>,
    pub computed_next_step_id: StepId,
}

pub fn compute_workflow_state(input: &WorkflowInput<'_>) -> ComputedWorkflow {
    let ahead_count = input.repo_status.map_or(0, |s| s.ahead_count);
    let has_upstream = input.repo_status.is_some_and(|s| s.has_upstream);
    let total_commit_count = input.repo_status.map_or(0, |s| s.total_commit_count);

    let step1_done = input.matched_sync_username.is_some();
    let step2_done = input.repo_ready
        && (input.is_repo_healthy || !input.account_authenticated)
        && input
            .repo_status
            .and_then(|s| s.remote_url.as_ref())
            .is_some();
    let has_created_commits = ahead_count > 0 || (has_upstream && total_commit_count > 0);
    let step3_done = input.planned_commit_total > 0 || has_created_commits;
    let step4_done = input.planned_commit_total == 0 && has_created_commits;
    let step5_done = input.planned_commit_total == 0
        && has_upstream
        && ahead_count == 0
        && total_commit_count > 0;

    let done_flags = [step1_done, step2_done, step3_done, step4_done, step5_done];
    let computed_next_step_id = StepId::all()
        .into_iter()
        .find(|step| !done_flags[step.index()])
        .unwrap_or(StepId::Push);

    let state_of = |step: StepId| -> StepState {
        if done_flags[step.index()] {
            StepState::Done
        } else if step == computed_next_step_id {
            StepState::Current
        } else {
            StepState::Upcoming
        }
    };

    let steps = vec![
        WorkflowStep {
            id: StepId::Sync,
            title: t!("Đồng bộ GitHub", "Sync GitHub"),
            subtitle: match input.matched_sync_username {
                Some(username) => format!("@{username} ({})", input.matched_sync_total_contributions),
                None => t!("Fetch biểu đồ hiện tại", "Fetch the current graph").to_string(),
            },
            state: state_of(StepId::Sync),
            badge: input
                .matched_sync_username
                .map(|username| format!("@{username}")),
        },
        WorkflowStep {
            id: StepId::Repo,
            title: t!("Repo đích", "Target repo"),
            subtitle: if step2_done {
                input
                    .repo_status
                    .and_then(|s| s.remote_repo_label.as_deref().or(s.branch.as_deref()))
                    .unwrap_or(t!("Đã sẵn sàng", "Ready"))
                    .to_string()
            } else {
                t!("Repo rỗng, email & GitHub", "Empty repo, email & GitHub").to_string()
            },
            state: state_of(StepId::Repo),
            badge: step2_done.then(|| "OK".to_string()),
        },
        WorkflowStep {
            id: StepId::Paint,
            title: t!("Tô / Auto-fill", "Paint / Auto-fill"),
            subtitle: if input.planned_commit_total > 0 {
                tf!(
                    "{} commits nháp", input.planned_commit_total;
                    "{} in draft", lang::plural(input.planned_commit_total, "commit")
                )
            } else {
                t!("Click/kéo ô hoặc Auto-fill", "Click or drag cells, or Auto-fill").to_string()
            },
            state: state_of(StepId::Paint),
            badge: (input.planned_commit_total > 0)
                .then(|| format!("+{}", input.planned_commit_total)),
        },
        WorkflowStep {
            id: StepId::Commits,
            title: t!("Tạo Commits", "Create commits"),
            subtitle: if let Some(total) = input.preview_total_commits {
                tf!("Preview {total} commits"; "Preview {}", lang::plural(total, "commit"))
            } else if let Some(count) = input.last_created_batch_count {
                tf!("Đã tạo +{count} local", "Created +{count} locally")
            } else {
                t!("Dry-run & tạo commit cục bộ", "Dry run & create local commits").to_string()
            },
            state: state_of(StepId::Commits),
            badge: input
                .preview_total_commits
                .map(|_| "Preview".to_string()),
        },
        WorkflowStep {
            id: StepId::Push,
            title: "Push GitHub",
            subtitle: if ahead_count > 0 {
                tf!(
                    "Còn {ahead_count} commit chờ push";
                    "{} waiting to be pushed", lang::plural(ahead_count, "commit")
                )
            } else if step5_done {
                t!("Đã đồng bộ lên GitHub", "Synced to GitHub").to_string()
            } else {
                t!("Giữ để Push", "Hold to push").to_string()
            },
            state: state_of(StepId::Push),
            badge: if ahead_count > 0 {
                Some(format!("↑{ahead_count}"))
            } else if step5_done {
                Some("✓".to_string())
            } else {
                None
            },
        },
    ];

    ComputedWorkflow {
        steps,
        computed_next_step_id,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeVisual {
    Done,
    Current,
    Upcoming,
    Running,
    Failed,
}

pub fn node_visual(
    step: &WorkflowStep,
    running: Option<ActivityKind>,
    failed_step: Option<StepId>,
) -> NodeVisual {
    if running.is_some_and(|kind| activity_step(kind) == step.id) {
        return NodeVisual::Running;
    }
    if failed_step == Some(step.id) {
        return NodeVisual::Failed;
    }
    match step.state {
        StepState::Done => NodeVisual::Done,
        StepState::Current => NodeVisual::Current,
        StepState::Upcoming => NodeVisual::Upcoming,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectorVisual {
    Empty,
    Filled,
    Flowing,
}

pub fn connector_visual(
    from: &WorkflowStep,
    to: &WorkflowStep,
    running: Option<ActivityKind>,
) -> ConnectorVisual {
    if running.is_some_and(|kind| activity_step(kind) == to.id) {
        return ConnectorVisual::Flowing;
    }
    if from.state == StepState::Done {
        ConnectorVisual::Filled
    } else {
        ConnectorVisual::Empty
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoVisibility {
    Private,
    Public,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetRepoMeta {
    pub visibility: RepoVisibility,
    pub github_web_url: Option<String>,
    pub display_remote: Option<String>,
    pub repo_parent_path: Option<String>,
    pub repo_leaf_name: Option<String>,
}

fn split_repo_path(repo_path: &str) -> (Option<String>, Option<String>) {
    let trimmed = repo_path.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    let clean = trimmed.trim_end_matches(['\\', '/']);
    if clean.is_empty() {
        return (None, Some(trimmed.to_string()));
    }
    if let Some(pos) = clean.rfind(['\\', '/']) {
        let parent = &clean[..=pos];
        let leaf = &clean[pos + 1..];
        (Some(parent.to_string()), Some(leaf.to_string()))
    } else {
        (None, Some(clean.to_string()))
    }
}

pub fn resolve_target_repo_meta(
    status: Option<&RepoStatus>,
    repos: &[GitHubRepoSummary],
) -> TargetRepoMeta {
    let (repo_parent_path, repo_leaf_name) = status
        .map(|s| split_repo_path(&s.repo_path))
        .unwrap_or((None, None));

    let raw_remote = status
        .and_then(|s| s.remote_url.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let Some(trimmed_remote) = raw_remote else {
        return TargetRepoMeta {
            visibility: RepoVisibility::Unknown,
            github_web_url: None,
            display_remote: None,
            repo_parent_path,
            repo_leaf_name,
        };
    };

    if let Some(label) = extract_github_repo_label(Some(trimmed_remote)) {
        let visibility = repos
            .iter()
            .find(|r| r.full_name.eq_ignore_ascii_case(&label))
            .map_or(RepoVisibility::Unknown, |r| {
                if r.private {
                    RepoVisibility::Private
                } else {
                    RepoVisibility::Public
                }
            });

        TargetRepoMeta {
            visibility,
            github_web_url: Some(format!("https://github.com/{label}")),
            display_remote: Some(label),
            repo_parent_path,
            repo_leaf_name,
        }
    } else {
        TargetRepoMeta {
            visibility: RepoVisibility::Unknown,
            github_web_url: None,
            display_remote: Some(trimmed_remote.to_string()),
            repo_parent_path,
            repo_leaf_name,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_with(repo_path: &str, remote_url: Option<&str>, ahead_count: u32) -> RepoStatus {
        RepoStatus {
            repo_path: repo_path.to_string(),
            exists: true,
            is_git_repo: true,
            branch: Some("main".to_string()),
            is_detached_head: false,
            head_sha: Some("aaa".to_string()),
            author_name: "Octo".to_string(),
            author_email: "octo@example.com".to_string(),
            remote_url: remote_url.map(str::to_string),
            remote_repo_label: None,
            ahead_count,
            behind_count: 0,
            has_upstream: true,
            is_working_tree_clean: true,
            tracked_file_count: 0,
            total_commit_count: ahead_count,
            unsafe_config_key: None,
            latest_batch: None,
        }
    }

    fn gh_repo(full_name: &str, private: bool) -> GitHubRepoSummary {
        GitHubRepoSummary {
            full_name: full_name.to_string(),
            name: full_name.split('/').next_back().unwrap_or("").to_string(),
            private,
            default_branch: "main".to_string(),
            html_url: format!("https://github.com/{full_name}"),
            clone_url: format!("https://github.com/{full_name}.git"),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn repo_ready_requires_branch_author_and_safe_config() {
        let ready = status_with("E:\\Repo", None, 0);
        assert!(is_repo_ready(&ready));

        type Breaker = fn(&mut RepoStatus);
        let broken: [(&str, Breaker); 6] = [
            ("not a git repo", |s| s.is_git_repo = false),
            ("detached head", |s| s.is_detached_head = true),
            ("empty author name", |s| s.author_name = String::new()),
            ("blank author name", |s| s.author_name = "  ".to_string()),
            ("empty author email", |s| s.author_email = String::new()),
            ("unsafe config key", |s| {
                s.unsafe_config_key = Some("include.path".to_string());
            }),
        ];
        for (label, break_it) in broken {
            let mut status = ready.clone();
            break_it(&mut status);
            assert!(!is_repo_ready(&status), "{label}");
        }
    }

    #[test]
    fn step_id_and_activity_mapping_and_labels() {
        assert_eq!(StepId::Sync.as_u8(), 1);
        assert_eq!(StepId::Push.as_u8(), 5);
        assert_eq!(StepId::Sync.index(), 0);
        assert_eq!(StepId::from_index(3), Some(StepId::Commits));
        assert_eq!(StepId::from_index(5), None);
        assert_eq!(StepId::all().len(), 5);

        assert_eq!(activity_step(ActivityKind::Sync), StepId::Sync);
        assert_eq!(activity_step(ActivityKind::Repo), StepId::Repo);
        assert_eq!(activity_step(ActivityKind::Schedule), StepId::Commits);
        assert_eq!(activity_step(ActivityKind::Preview), StepId::Commits);
        assert_eq!(activity_step(ActivityKind::Execute), StepId::Commits);
        assert_eq!(activity_step(ActivityKind::Undo), StepId::Commits);
        assert_eq!(activity_step(ActivityKind::Push), StepId::Push);

        assert_eq!(activity_label(ActivityKind::Sync), "Đang tải biểu đồ GitHub…");
        assert_eq!(
            activity_label(ActivityKind::Schedule),
            "Đang lưu khung giờ & mẫu message…"
        );
        assert_eq!(activity_label(ActivityKind::Push), "Đang push lên GitHub…");
    }

    #[test]
    fn workflow_session_settle_startup_fires_once_and_ignores_passive_edits() {
        let mut s = WorkflowSession::new(StepId::Sync);
        assert!(s.settle_startup(StepId::Paint));
        assert_eq!(s.selected_step_id, StepId::Paint);
        assert_eq!(s.direction, Direction::Forward);
        assert!(s.startup_applied);

        // Passive edit changes computed_next to Commits — must NOT yank
        assert!(!s.settle_startup(StepId::Commits));
        assert_eq!(s.selected_step_id, StepId::Paint);
    }

    #[test]
    fn workflow_session_select_step_blocks_startup_settle_and_sets_direction() {
        let mut s = WorkflowSession::new(StepId::Sync);
        s.select_step(StepId::Repo);
        assert!(s.user_selected);
        assert_eq!(s.selected_step_id, StepId::Repo);
        assert_eq!(s.direction, Direction::Forward);

        assert!(!s.settle_startup(StepId::Paint));
        assert_eq!(s.selected_step_id, StepId::Repo);

        s.select_step(StepId::Sync);
        assert_eq!(s.direction, Direction::Backward);
    }

    #[test]
    fn workflow_session_advance_after_execute_moves_4_to_5_only_when_on_commits() {
        let mut s = WorkflowSession::new(StepId::Commits);
        s.advance_after_execute();
        assert_eq!(s.selected_step_id, StepId::Push);
        assert_eq!(s.direction, Direction::Forward);

        let mut on_paint = WorkflowSession::new(StepId::Paint);
        on_paint.advance_after_execute();
        assert_eq!(on_paint.selected_step_id, StepId::Paint);
    }

    #[test]
    fn workflow_session_focus_repo_step_jumps_backward_and_increments_seq() {
        let mut s = WorkflowSession::new(StepId::Push);
        s.focus_repo_step(RepoFocusTarget::Origin);
        assert_eq!(s.selected_step_id, StepId::Repo);
        assert_eq!(s.direction, Direction::Backward);
        assert!(s.user_selected);
        assert_eq!(
            s.repo_focus,
            Some(RepoFocusRequest {
                target: RepoFocusTarget::Origin,
                seq: 1,
            })
        );

        s.focus_repo_step(RepoFocusTarget::Repo);
        assert_eq!(
            s.repo_focus,
            Some(RepoFocusRequest {
                target: RepoFocusTarget::Repo,
                seq: 2,
            })
        );
    }

    #[test]
    fn workflow_session_concurrent_sync_preserves_step2_failure_and_is_repo_busy() {
        let mut s = WorkflowSession::new(StepId::Sync);
        s.activity_start(ActivityKind::Sync);
        assert!(s.is_syncing());
        assert!(!s.is_repo_busy());
        assert_eq!(s.running_activity(), Some(ActivityKind::Sync));

        s.activity_start(ActivityKind::Repo);
        assert!(s.is_repo_busy());
        assert_eq!(s.running_activity(), Some(ActivityKind::Repo));

        s.activity_end(ActivityKind::Repo, false);
        assert_eq!(s.failed_step_id, Some(StepId::Repo));
        assert_eq!(s.running_activity(), Some(ActivityKind::Sync));
        assert!(!s.is_repo_busy());

        // Concurrent Sync finishing ok MUST NOT clear Step 2 failure
        s.activity_end(ActivityKind::Sync, true);
        assert_eq!(s.failed_step_id, Some(StepId::Repo));
        assert_eq!(s.running_activity(), None);

        // Next activity_start clears failed_step_id
        s.activity_start(ActivityKind::Schedule);
        assert_eq!(s.failed_step_id, None);
        assert!(s.is_repo_busy());
        s.activity_end(ActivityKind::Schedule, true);
        assert!(!s.is_repo_busy());
    }

    #[test]
    fn workflow_session_running_activity_precedence() {
        let mut s = WorkflowSession::new(StepId::Sync);
        for kind in [
            ActivityKind::Sync,
            ActivityKind::Schedule,
            ActivityKind::Repo,
            ActivityKind::Preview,
            ActivityKind::Undo,
            ActivityKind::Execute,
            ActivityKind::Push,
        ] {
            s.activity_start(kind);
        }
        assert!(s.is_pushing());
        assert_eq!(s.running_activity(), Some(ActivityKind::Push));
        s.activity_end(ActivityKind::Push, true);
        assert!(!s.is_pushing());
        assert_eq!(s.running_activity(), Some(ActivityKind::Execute));
        s.activity_end(ActivityKind::Execute, true);
        assert_eq!(s.running_activity(), Some(ActivityKind::Undo));
        s.activity_end(ActivityKind::Undo, true);
        assert_eq!(s.running_activity(), Some(ActivityKind::Preview));
        s.activity_end(ActivityKind::Preview, true);
        assert_eq!(s.running_activity(), Some(ActivityKind::Repo));
        s.activity_end(ActivityKind::Repo, true);
        assert_eq!(s.running_activity(), Some(ActivityKind::Schedule));
        s.activity_end(ActivityKind::Schedule, true);
        assert_eq!(s.running_activity(), Some(ActivityKind::Sync));
    }

    #[test]
    fn compute_workflow_state_requires_origin_for_step2_and_preserves_step3_done() {
        let no_origin = status_with("E:\\Repo", None, 0);
        let wf = compute_workflow_state(&WorkflowInput {
            matched_sync_username: Some("octocat"),
            matched_sync_total_contributions: 42,
            repo_status: Some(&no_origin),
            repo_ready: true,
            is_repo_healthy: true,
            account_authenticated: true,
            planned_commit_total: 5,
            preview_total_commits: None,
            last_created_batch_count: None,
        });
        assert_eq!(wf.computed_next_step_id, StepId::Repo);
        assert_eq!(wf.steps[0].state, StepState::Done);
        assert_eq!(wf.steps[1].title, "Repo đích");
        assert_eq!(wf.steps[1].subtitle, "Repo rỗng, email & GitHub");
        assert_eq!(wf.steps[1].state, StepState::Current);
        assert_eq!(wf.steps[2].state, StepState::Done);
        assert_eq!(wf.steps[4].subtitle, "Giữ để Push");

        let with_origin = status_with("E:\\Repo", Some("https://github.com/octo/repo.git"), 3);
        let wf2 = compute_workflow_state(&WorkflowInput {
            matched_sync_username: Some("octocat"),
            matched_sync_total_contributions: 42,
            repo_status: Some(&with_origin),
            repo_ready: true,
            is_repo_healthy: true,
            account_authenticated: true,
            planned_commit_total: 0,
            preview_total_commits: None,
            last_created_batch_count: Some(3),
        });
        assert_eq!(wf2.computed_next_step_id, StepId::Push);
        assert_eq!(wf2.steps[1].state, StepState::Done);
        assert_eq!(wf2.steps[3].state, StepState::Done);
        assert_eq!(wf2.steps[4].state, StepState::Current);
        assert_eq!(wf2.steps[4].badge.as_deref(), Some("↑3"));
    }

    #[test]
    fn node_visual_and_connector_visual_precedence() {
        let done_step = WorkflowStep {
            id: StepId::Commits,
            title: "Tạo Commits",
            subtitle: String::new(),
            state: StepState::Done,
            badge: None,
        };
        let upcoming_push = WorkflowStep {
            id: StepId::Push,
            title: "Push GitHub",
            subtitle: String::new(),
            state: StepState::Upcoming,
            badge: None,
        };

        // Running overrides Failed on the same step
        assert_eq!(
            node_visual(&done_step, Some(ActivityKind::Execute), Some(StepId::Commits)),
            NodeVisual::Running
        );
        assert_eq!(
            node_visual(&done_step, None, Some(StepId::Commits)),
            NodeVisual::Failed
        );
        assert_eq!(
            connector_visual(&done_step, &upcoming_push, Some(ActivityKind::Push)),
            ConnectorVisual::Flowing
        );
        assert_eq!(
            connector_visual(&done_step, &upcoming_push, None),
            ConnectorVisual::Filled
        );
        assert_eq!(
            connector_visual(&upcoming_push, &done_step, None),
            ConnectorVisual::Empty
        );
    }

    #[test]
    fn resolve_target_repo_meta_rejects_evil_host_and_traversal_supports_ssh_non_github_and_splits_windows_path()
    {
        let repos = vec![gh_repo("Octo/Repo", true)];

        // HTTPS GitHub matched case-insensitively
        let https_status = status_with(
            "E:\\Folder\\contribution-repo",
            Some("https://github.com/octo/repo.git"),
            0,
        );
        assert_eq!(
            resolve_target_repo_meta(Some(&https_status), &repos),
            TargetRepoMeta {
                visibility: RepoVisibility::Private,
                github_web_url: Some("https://github.com/octo/repo".to_string()),
                display_remote: Some("octo/repo".to_string()),
                repo_parent_path: Some("E:\\Folder\\".to_string()),
                repo_leaf_name: Some("contribution-repo".to_string()),
            }
        );

        // SSH GitHub unmatched in repos -> Unknown visibility, valid web url
        let ssh_status = status_with(
            "E:\\Folder\\contribution-repo\\",
            Some("git@github.com:octo_dev/my.repo.git"),
            0,
        );
        assert_eq!(
            resolve_target_repo_meta(Some(&ssh_status), &[]),
            TargetRepoMeta {
                visibility: RepoVisibility::Unknown,
                github_web_url: Some("https://github.com/octo_dev/my.repo".to_string()),
                display_remote: Some("octo_dev/my.repo".to_string()),
                repo_parent_path: Some("E:\\Folder\\".to_string()),
                repo_leaf_name: Some("contribution-repo".to_string()),
            }
        );

        // Non-GitHub remote keeps display_remote, no github_web_url
        let gitlab_status = status_with(
            "E:\\Repo",
            Some("  git@gitlab.com:octo/repo.git  "),
            0,
        );
        let gitlab_meta = resolve_target_repo_meta(Some(&gitlab_status), &repos);
        assert_eq!(gitlab_meta.visibility, RepoVisibility::Unknown);
        assert_eq!(gitlab_meta.github_web_url, None);
        assert_eq!(
            gitlab_meta.display_remote.as_deref(),
            Some("git@gitlab.com:octo/repo.git")
        );

        // Adversarial host & traversal rejected for GitHub web URL
        let evil_status = status_with(
            "E:\\Repo",
            Some("https://evil-github.com/octo/repo.git"),
            0,
        );
        assert_eq!(
            resolve_target_repo_meta(Some(&evil_status), &repos).github_web_url,
            None
        );

        let traversal_status = status_with(
            "E:\\Repo",
            Some("https://github.com/octo/.."),
            0,
        );
        assert_eq!(
            resolve_target_repo_meta(Some(&traversal_status), &repos).github_web_url,
            None
        );
    }
}
