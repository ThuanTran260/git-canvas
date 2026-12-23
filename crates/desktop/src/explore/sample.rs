//! Made-up data for tests and measurements.

use std::sync::Arc;

use chrono::{DateTime, Days, FixedOffset, TimeZone, Utc};
use git_canvas_core::browse::{
    Ci, CommentEntry, CommentPage, CommitDetail, CommitEntry, FileDiff, FileStatus, History, Line,
    LineKind, PrEntry, PrState, RepoEntry, RepoId, Sha,
};

use super::key::Key;
use super::tree::Tree;

const REPOS: [&str; 5] = ["git-canvas", "portfolio", "so-tay", "dotfiles", "data-viewer"];
const TITLES: [&str; 6] = [
    "fix: keep the sync status consistent",
    "feat: add the glass drawer",
    "Sửa lỗi giữ trạng thái đồng bộ khi mất mạng",
    "refactor: move the heatmap colours into the theme so both renderers read the same table",
    "Thêm bản đồ tư duy cho kho mã 🚀",
    "修复：同步状态显示不一致",
];
const COMMENTS: [&str; 4] = [
    "Looks good to me",
    "Chỗ này nên tách ra một hàm riêng cho dễ đọc, và thêm test cho trường hợp danh sách rỗng",
    "nit: rename this 👀",
    "这里的边界情况需要处理",
];
const FILES: [&str; 4] = [
    "src/app.rs",
    "crates/desktop/src/views/glass_gpu.rs",
    "README.md",
    "crates/core/src/gh_cli.rs",
];
/// Real-looking hunks: the first old and new line, then the lines with their marks.
const PATCHES: [(u32, u32, &str); 3] = [
    (
        12,
        12,
        " pub fn refresh(&mut self) {\n-    self.status = Status::Idle;\n+    // Keep the last result on screen while loading.\n+    self.status = Status::Loading;\n     self.request += 1;\n }",
    ),
    (
        40,
        41,
        " fn label(day: &Day) -> String {\n-    format!(\"{} commit\", day.count)\n+    format!(\"{} đóng góp\", day.count)\n }\n \n+#[cfg(test)]\n+mod tests;",
    ),
    (
        1,
        1,
        " # Git Canvas\n \n-Draw your contribution graph.\n+Vẽ biểu đồ đóng góp của bạn 🎨\n+绘制你的贡献图。\n \n ## Cài đặt",
    ),
];
/// Lines of the long file.
const LONG_LINES: u32 = 2000;
const COMMITS_PER_DAY: usize = 3;
const COMMITS_PER_REPO: usize = 9;

/// What one made-up commit holds.
struct Plan {
    pr: bool,
    replies: usize,
    notes: usize,
    files: usize,
}

impl Plan {
    fn new(c: usize) -> Self {
        let pr = c % 3 != 2;
        Self {
            pr,
            replies: if pr && c.is_multiple_of(4) { 1 + c % 3 } else { 0 },
            notes: usize::from(!pr),
            files: 1 + c % 3,
        }
    }

    /// Nodes the commit adds, with its day and repository when it opens them.
    fn nodes(&self, c: usize) -> usize {
        usize::from(c.is_multiple_of(COMMITS_PER_REPO))
            + usize::from(c.is_multiple_of(COMMITS_PER_DAY))
            + 1
            + usize::from(self.pr)
            + self.replies
            + self.notes
            + self.files
    }
}

/// A made-up account of exactly `nodes` nodes (at least the root), all open, the same on
/// every call; and the detail of each of its commits.
pub fn sample(nodes: usize) -> (Tree, Vec<(RepoId, Sha, Arc<CommitDetail>)>) {
    let mut left = nodes.saturating_sub(1);
    let mut plans: Vec<Plan> = Vec::new();
    loop {
        let c = plans.len();
        let plan = Plan::new(c);
        let Some(rest) = left.checked_sub(plan.nodes(c)) else { break };
        left = rest;
        plans.push(plan);
    }
    // What is left is smaller than one more commit: comments, or bare repositories.
    let mut bare = 0;
    if plans.is_empty() {
        bare = left;
    } else {
        for i in 0..left {
            let at = i % plans.len();
            plans[at].notes += 1;
        }
    }

    let mut tree = Tree::new();
    let mut details = Vec::new();
    let repo_count = plans.len().div_ceil(COMMITS_PER_REPO) + bare;
    if repo_count == 0 {
        return (tree, details);
    }
    let repos: Vec<RepoId> = (0..repo_count).map(repo_id).collect();
    tree.set_repos(
        repos
            .iter()
            .enumerate()
            .map(|(i, id)| RepoEntry {
                id: id.clone(),
                private: i % 2 == 0,
                url: format!("https://github.com/{}", id.as_str()),
            })
            .collect(),
    );
    let offset = FixedOffset::east_opt(7 * 3600).expect("a valid offset");
    for (r, chunk) in plans.chunks(COMMITS_PER_REPO).enumerate() {
        let repo = &repos[r];
        let first = r * COMMITS_PER_REPO;
        let commits = (first..first + chunk.len()).map(|c| commit(repo, c)).collect();
        tree.add_history(repo, History { commits, next: None }, true, offset);
        for (c, plan) in (first..).zip(chunk) {
            let detail = detail(repo, c, plan);
            let sha = sha(c);
            tree.set_detail(repo, &sha, &detail);
            if plan.replies > 0 {
                let comments = (0..plan.replies).map(|i| comment(repo, c + i + 1, i)).collect();
                let pr = Key::Pr(repo.clone(), sha.clone(), number(c));
                tree.add_comments(&pr, &CommentPage { comments, next: None }, true);
            }
            details.push((repo.clone(), sha, Arc::new(detail)));
        }
    }
    let closed: Vec<Key> = tree
        .nodes()
        .iter()
        .filter(|node| !node.open && !node.children.is_empty())
        .map(|node| node.key.clone())
        .collect();
    for key in closed {
        tree.set_open(&key, true);
    }
    (tree, details)
}

fn repo_id(i: usize) -> RepoId {
    let name = REPOS[i % REPOS.len()];
    RepoId::parse(&format!("mau/{name}-{}", i + 1)).expect("a valid repository name")
}

fn sha(c: usize) -> Sha {
    // Spread the digits, so that short ids differ.
    let n = (c as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    Sha::parse(&format!("{n:016x}{n:016x}{:08x}", c)).expect("40 hex digits")
}

fn number(c: usize) -> u64 {
    c as u64 + 1
}

/// Each day of a repository is one before the last.
fn time(c: usize) -> DateTime<Utc> {
    let start = Utc.with_ymd_and_hms(2026, 12, 23, 9, 0, 0).single().expect("a valid time");
    let days = (c % COMMITS_PER_REPO / COMMITS_PER_DAY) as u64;
    start.checked_sub_days(Days::new(days)).expect("a valid day")
}

fn commit(repo: &RepoId, c: usize) -> CommitEntry {
    let sha = sha(c);
    CommitEntry {
        url: format!("https://github.com/{}/commit/{}", repo.as_str(), sha.as_str()),
        sha,
        title: TITLES[c % TITLES.len()].into(),
        author: "mau".into(),
        at: time(c),
        added: 3 + (c % 90) as u32,
        removed: (c % 17) as u32,
        ci: [Ci::Passed, Ci::Passed, Ci::Failed, Ci::Running, Ci::None][c % 5],
        parents: 1,
    }
}

fn comment(repo: &RepoId, i: usize, n: usize) -> CommentEntry {
    CommentEntry {
        id: format!("c{i}-{n}"),
        author: "reviewer".into(),
        body: COMMENTS[i % COMMENTS.len()].into(),
        at: time(i),
        url: format!("https://github.com/{}#c{i}-{n}", repo.as_str()),
    }
}

fn detail(repo: &RepoId, c: usize, plan: &Plan) -> CommitDetail {
    let prs = plan.pr.then(|| PrEntry {
        number: number(c),
        title: TITLES[(c + 1) % TITLES.len()].into(),
        body: COMMENTS[(c + 1) % COMMENTS.len()].into(),
        state: [PrState::Merged, PrState::Open, PrState::Draft, PrState::Closed][c % 4],
        author: "mau".into(),
        url: format!("https://github.com/{}/pull/{}", repo.as_str(), number(c)),
        comments: plan.replies as u32,
    });
    CommitDetail {
        files: (0..plan.files).map(|f| Arc::new(file(repo, c, f))).collect(),
        next_files: None,
        prs: prs.into_iter().collect(),
        comments: (0..plan.notes).map(|n| comment(repo, c + n, n)).collect(),
        merge: false,
        gaps: Vec::new(),
    }
}

/// File `f` of commit `c`. The first three commits hold the special ones.
fn file(repo: &RepoId, c: usize, f: usize) -> FileDiff {
    let mut path = String::from(FILES[(c + f) % FILES.len()]);
    let mut old_path = None;
    let mut status = FileStatus::Modified;
    let (old, new, patch) = PATCHES[(c + f) % PATCHES.len()];
    let mut lines = Some(hunk(old, new, patch));
    match (c, f) {
        (0, 0) => {
            path = "src/generated/bảng_màu.rs".into();
            status = FileStatus::Added;
            lines = Some(long_hunk());
        }
        (1, 0) => {
            old_path = Some("src/views/old_drawer.rs".into());
            path = "src/views/drawer.rs".into();
            status = FileStatus::Renamed;
        }
        (2, 0) => {
            path = "docs/ảnh-chụp.png".into();
            lines = None;
        }
        _ => {}
    }
    let count = |kind| lines.iter().flatten().filter(|line| line.kind == kind).count() as u32;
    FileDiff {
        added: count(LineKind::Add),
        removed: count(LineKind::Remove),
        url: format!("https://github.com/{}/blob/{}/{path}", repo.as_str(), sha(c).as_str()),
        path,
        old_path,
        status,
        lines,
    }
}

fn line(kind: LineKind, old: Option<u32>, new: Option<u32>, text: String) -> Line {
    Line { kind, old, new, text, full: None }
}

/// One hunk, numbered from `old` and `new`; each line of `patch` starts with its mark.
fn hunk(mut old: u32, mut new: u32, patch: &str) -> Vec<Line> {
    let count = |skip| patch.split('\n').filter(|l| !l.starts_with(skip)).count();
    let header = format!("@@ -{old},{} +{new},{} @@", count('+'), count('-'));
    let mut lines = vec![line(LineKind::Hunk, None, None, header)];
    for source in patch.split('\n') {
        let text = source.get(1..).unwrap_or_default().to_string();
        lines.push(match source.chars().next() {
            Some('+') => {
                new += 1;
                line(LineKind::Add, None, Some(new - 1), text)
            }
            Some('-') => {
                old += 1;
                line(LineKind::Remove, Some(old - 1), None, text)
            }
            _ => {
                (old, new) = (old + 1, new + 1);
                line(LineKind::Context, Some(old - 1), Some(new - 1), text)
            }
        });
    }
    lines
}

/// A new file of `LONG_LINES` lines.
fn long_hunk() -> Vec<Line> {
    let header = format!("@@ -0,0 +1,{LONG_LINES} @@");
    let mut lines = vec![line(LineKind::Hunk, None, None, header)];
    lines.extend((1..=LONG_LINES).map(|n| {
        let text = match n % 50 {
            0 => format!("// Nhóm màu {}: {}", n / 50, COMMENTS[1].repeat(2)),
            _ => format!("pub const SHADE_{n:04}: u32 = 0x{:06x};", n * 0x1f1f % 0x100_0000),
        };
        line(LineKind::Add, None, Some(n), text)
    }));
    lines
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use git_canvas_core::browse::{FileStatus, LineKind};

    use super::*;
    use crate::explore::key::Key;
    use crate::explore::tree::{Branch, Kind};

    #[test]
    fn sample_has_exactly_the_requested_open_nodes_every_time() {
        for target in [1, 2, 7, 20, 200, 600, 610, 2000] {
            let (tree, details) = sample(target);
            assert_eq!(tree.nodes().len(), target);
            assert_eq!((tree.clone(), details.clone()), sample(target));
            for node in tree.nodes().iter().filter(|n| !n.children.is_empty()) {
                assert!(node.open, "{:?}", node.key);
                assert_eq!(node.branch, Branch::Loaded);
            }
        }
    }

    #[test]
    fn every_commit_of_the_tree_has_its_detail() {
        let (tree, details) = sample(600);
        let commits = tree.nodes().iter().filter(|n| n.kind == Kind::Commit).count();
        assert_eq!(details.len(), commits);
        assert!(commits > 60);
        for (repo, sha, detail) in &details {
            let key = Key::Commit(repo.clone(), sha.clone());
            assert_eq!(tree.files(&key).len(), detail.files.len());
            assert!((1..=3).contains(&detail.files.len()));
            assert!(!detail.prs.is_empty() || !detail.comments.is_empty());
        }
    }

    #[test]
    fn sample_titles_include_long_vietnamese_emoji_and_cjk_ones() {
        let (tree, _) = sample(200);
        let titles = || tree.nodes().iter().map(|n| n.title.as_str());
        assert!(titles().any(|t| t.chars().count() > 60));
        assert!(titles().any(|t| t.contains('ữ')));
        assert!(titles().any(|t| t.contains('🚀')));
        assert!(titles().any(|t| t.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))));
    }

    #[test]
    fn sample_has_a_binary_file_a_rename_and_a_long_one() {
        let (_, details) = sample(200);
        let files: Vec<_> = details.iter().flat_map(|(_, _, d)| d.files.iter()).collect();
        assert_eq!(files.iter().filter(|f| f.lines.is_none()).count(), 1);
        assert!(files.iter().any(|f| f.status == FileStatus::Renamed && f.old_path.is_some()));
        assert!(files.iter().any(|f| f.lines.as_ref().is_some_and(|l| l.len() >= 2000)));
        for (_, _, detail) in &details {
            let paths: HashSet<&str> = detail.files.iter().map(|f| f.path.as_str()).collect();
            assert_eq!(paths.len(), detail.files.len());
        }
    }

    #[test]
    fn sample_patches_are_numbered_like_real_ones() {
        let (_, details) = sample(200);
        for file in details.iter().flat_map(|(_, _, d)| d.files.iter()) {
            let Some(lines) = &file.lines else { continue };
            assert_eq!(lines[0].kind, LineKind::Hunk);
            let (mut old, mut new, mut added, mut removed) = (0, 0, 0, 0);
            for line in lines {
                match line.kind {
                    LineKind::Hunk => {
                        assert!(line.text.starts_with("@@ -"), "{}", line.text);
                        assert_eq!((line.old, line.new), (None, None));
                        let mut starts = line.text.split([' ', ',']);
                        let mut at = |sign| {
                            let part = starts.find(|p| p.starts_with(sign)).expect("a start");
                            part[1..].parse::<u32>().expect("a number")
                        };
                        (old, new) = (at('-'), at('+'));
                        continue;
                    }
                    LineKind::Context => {
                        assert_eq!((line.old, line.new), (Some(old), Some(new)));
                        (old, new) = (old + 1, new + 1);
                    }
                    LineKind::Remove => {
                        assert_eq!((line.old, line.new), (Some(old), None));
                        (old, removed) = (old + 1, removed + 1);
                    }
                    LineKind::Add => {
                        assert_eq!((line.old, line.new), (None, Some(new)));
                        (new, added) = (new + 1, added + 1);
                    }
                    LineKind::Note => {}
                }
            }
            assert_eq!((added, removed), (file.added, file.removed), "{}", file.path);
        }
    }
}
