//! The tree of repositories, days, commits and their items.

use git_canvas_core::{lang, t, tf};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{FixedOffset, NaiveDate};
use git_canvas_core::browse::patch::{mask_unassigned, unsafe_to_draw};
use git_canvas_core::browse::{
    Ci, CommentEntry, CommentPage, CommitDetail, FileDiff, Gap, History, PrState, RepoEntry,
    RepoId, Sha,
};
use iced::Size;

use super::failure::{retry, Failure};
use super::glyphs::only_with_a_glyph;
use super::key::{Key, Note};

/// Days a first page of history opens by itself.
const OPEN_DAYS: usize = 3;
/// Placeholders under a branch that is loading.
const PENDING: u8 = 3;
/// Characters kept of a title made from free text.
const TITLE_LIMIT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Root,
    Repo,
    Day,
    Commit,
    Pr,
    Comment,
    File,
    /// "Tải thêm", a loading placeholder, "Thử lại" or "nothing here".
    Helper,
}

impl Kind {
    /// World size; a node never changes it.
    pub fn size(self) -> Size {
        let (width, height) = match self {
            Kind::Root => (110.0, 40.0),
            Kind::Repo => (180.0, 46.0),
            Kind::Day => (136.0, 36.0),
            Kind::Commit => (256.0, 54.0),
            Kind::Pr => (214.0, 40.0),
            Kind::Comment => (196.0, 40.0),
            Kind::File => (222.0, 40.0),
            Kind::Helper => (160.0, 36.0),
        };
        Size::new(width, height)
    }
}

/// How far the children of a node are loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Branch {
    NotLoaded,
    Loading,
    Failed(Failure),
    Empty,
    Loaded,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub key: Key,
    pub kind: Kind,
    pub title: String,
    /// The second line, shown when zoomed in.
    pub detail: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub open: bool,
    pub branch: Branch,
    pub ci: Ci,
    pub private: bool,
    pub url: String,
    pub added: u32,
    pub removed: u32,
}

impl Node {
    /// Closed, without children; only the root starts open.
    fn new(key: Key, kind: Kind, title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            key,
            kind,
            title: title.into(),
            detail: detail.into(),
            parent: None,
            children: Vec::new(),
            open: false,
            branch: Branch::NotLoaded,
            ci: Ci::None,
            private: false,
            url: String::new(),
            added: 0,
            removed: 0,
        }
    }
}

/// Where the arrow keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// Nodes are stored in preorder (so parents come before children) with the root at 0. An
/// index is only good until the next change; a key stays.
#[derive(Debug, Clone, PartialEq)]
pub struct Tree {
    nodes: Vec<Node>,
    index: HashMap<Key, usize>,
    revision: u64,
}

impl Tree {
    pub fn new() -> Self {
        let mut root = Node::new(Key::Root, Kind::Root, "GitHub", "");
        root.open = true;
        Self { nodes: vec![root], index: HashMap::from([(Key::Root, 0)]), revision: 0 }
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn find(&self, key: &Key) -> Option<usize> {
        self.index.get(key).copied()
    }

    pub fn get(&self, key: &Key) -> Option<&Node> {
        self.find(key).map(|i| &self.nodes[i])
    }

    /// A number that grows with every change.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The repositories, in this order; what is loaded under those that stay is kept.
    pub fn set_repos(&mut self, repos: Vec<RepoEntry>) {
        self.nodes[0].children.clear();
        for repo in repos {
            let key = Key::Repo(repo.id.clone());
            let mut node = Node::new(key, Kind::Repo, repo.id.name(), repo.id.as_str());
            node.private = repo.private;
            node.url = repo.url;
            self.attach(0, node);
        }
        self.close_branch(0);
        self.finish();
    }

    /// A page of history. The first one replaces the commits, keeping what is loaded under
    /// those still there; a later one adds to them.
    pub fn add_history(&mut self, repo: &RepoId, page: History, first: bool, offset: FixedOffset) {
        let repo_key = Key::Repo(repo.clone());
        let Some(at) = self.find(&repo_key) else { return };
        self.drop_helpers(at, true);
        let mut kept = HashSet::new();
        if first {
            for day in std::mem::take(&mut self.nodes[at].children) {
                self.nodes[day].children.clear();
                kept.insert(self.nodes[day].key.clone());
            }
        }
        let mut listed = HashSet::new();
        for commit in page.commits {
            if !listed.insert(commit.sha.clone()) {
                continue;
            }
            let date = commit.at.with_timezone(&offset).date_naive();
            let detail =
                format!("{}  +{} −{}", commit.sha.short(), commit.added, commit.removed);
            let key = Key::Commit(repo.clone(), commit.sha);
            let mut node = Node::new(key, Kind::Commit, one_line(&commit.title), detail);
            node.ci = commit.ci;
            node.url = commit.url;
            node.added = commit.added;
            node.removed = commit.removed;
            // A commit already shown stays under its day, whatever day this page puts it on.
            let shown = (!first).then(|| self.find(&node.key)).flatten();
            let day = match shown.and_then(|c| self.nodes[c].parent) {
                Some(day) => day,
                None => {
                    let title = date.format("%d/%m/%Y").to_string();
                    let mut day = Node::new(Key::Day(repo.clone(), date), Kind::Day, title, "");
                    day.branch = Branch::Loaded;
                    self.attach(at, day)
                }
            };
            self.attach(day, node);
        }
        let mut days = std::mem::take(&mut self.nodes[at].children);
        let mut seen = HashSet::new();
        days.retain(|&day| seen.insert(day));
        days.sort_by_key(|&day| std::cmp::Reverse(date_of(&self.nodes[day].key)));
        if first {
            for &day in days.iter().take(OPEN_DAYS) {
                if !kept.contains(&self.nodes[day].key) {
                    self.nodes[day].open = true;
                }
            }
        }
        self.nodes[at].children = days;
        if page.next.is_some() {
            self.attach_more(at, t!("Tải thêm", "Load more"));
        }
        self.close_branch(at);
        self.finish();
    }

    /// What a commit holds: its pull requests, comments and first files, and what is missing
    /// from them.
    pub fn set_detail(&mut self, repo: &RepoId, sha: &Sha, detail: &CommitDetail) {
        let Some(at) = self.find(&Key::Commit(repo.clone(), sha.clone())) else { return };
        self.nodes[at].children.clear();
        for pr in &detail.prs {
            let state = match pr.state {
                PrState::Open => t!("đang mở", "open"),
                PrState::Draft => t!("bản nháp", "draft"),
                PrState::Merged => t!("đã merge", "merged"),
                PrState::Closed => t!("đã đóng", "closed"),
            };
            let key = Key::Pr(repo.clone(), sha.clone(), pr.number);
            let title = one_line(&format!("#{} {}", pr.number, pr.title));
            let mut node = Node::new(key, Kind::Pr, title, state);
            node.url = pr.url.clone();
            self.attach(at, node);
        }
        if detail.gaps.contains(&Gap::MorePrs) {
            self.attach_note(at, Note::MorePrs, t!("Chưa hiện hết PR", "More PRs not shown"), t!("Xem đủ trên GitHub", "See all on GitHub"));
        }
        for comment in &detail.comments {
            self.attach_comment(at, repo, sha, None, comment);
        }
        if detail.gaps.contains(&Gap::MoreComments) {
            self.attach_note(at, Note::MoreComments, t!("Còn bình luận khác", "There are more comments"), t!("Xem đủ trên GitHub", "See all on GitHub"));
        }
        for gap in &detail.gaps {
            if let Gap::Extras(error) = gap {
                self.attach_note(at, Note::Extras, retry(), &Failure::short(error));
            }
        }
        for file in &detail.files {
            self.attach_file(at, repo, sha, file);
        }
        if detail.next_files.is_some() {
            self.attach_more(at, t!("Tải thêm file", "Load more files"));
        }
        self.close_branch(at);
        self.finish();
    }

    /// A later page of a commit's files.
    pub fn add_files(&mut self, repo: &RepoId, sha: &Sha, files: &[Arc<FileDiff>], more: bool) {
        let Some(at) = self.find(&Key::Commit(repo.clone(), sha.clone())) else { return };
        self.drop_helpers(at, true);
        for file in files {
            self.attach_file(at, repo, sha, file);
        }
        if more {
            self.attach_more(at, t!("Tải thêm file", "Load more files"));
        }
        self.close_branch(at);
        self.finish();
    }

    /// A page of a pull request's comments; the first one replaces those there.
    pub fn add_comments(&mut self, pr: &Key, page: &CommentPage, first: bool) {
        let Key::Pr(repo, sha, number) = pr else { return };
        let Some(at) = self.find(pr) else { return };
        self.drop_helpers(at, true);
        if first {
            self.nodes[at].children.clear();
        }
        for comment in &page.comments {
            self.attach_comment(at, repo, sha, Some(*number), comment);
        }
        if page.next.is_some() {
            self.attach_more(at, t!("Tải thêm bình luận", "Load more comments"));
        }
        self.close_branch(at);
        self.finish();
    }

    /// Says under a commit that GitHub serves no more of its files.
    pub fn add_file_limit(&mut self, repo: &RepoId, sha: &Sha) {
        let Some(at) = self.find(&Key::Commit(repo.clone(), sha.clone())) else { return };
        self.attach_note(at, Note::FileLimit, t!("Tối đa 3.000 file", "3,000 files at most"), t!("GitHub không gửi thêm", "GitHub sends no more"));
        self.finish();
    }

    /// Shows on a commit's "Thử lại" whether the retry is under way.
    pub fn set_extras_loading(&mut self, commit: &Key, loading: bool) {
        let key = Key::Note(Box::new(commit.clone()), Note::Extras);
        let Some(at) = self.find(&key) else { return };
        let title = if loading { t!("Đang tải…", "Loading…") } else { retry() };
        if self.nodes[at].title != title {
            self.nodes[at].title = title.into();
            self.revision += 1;
        }
    }

    /// Records how far a branch is loaded and shows it: placeholders while loading, a retry
    /// after a failure. What is already loaded stays, unless the branch is empty or forgotten.
    pub fn set_branch(&mut self, key: &Key, branch: Branch) {
        let Some(at) = self.find(key) else { return };
        if matches!(self.nodes[at].kind, Kind::Comment | Kind::File | Kind::Helper) {
            return;
        }
        // A refresh forgets every closed branch, and each change lays the whole tree out again.
        let node = &self.nodes[at];
        let forgotten = node.branch == Branch::NotLoaded && node.children.is_empty();
        if forgotten && branch == Branch::NotLoaded {
            return;
        }
        // "More" goes only when the retry takes its place.
        self.drop_helpers(at, matches!(branch, Branch::Failed(_)));
        let under = Box::new(key.clone());
        match &branch {
            Branch::NotLoaded => self.nodes[at].children.clear(),
            Branch::Loading if self.nodes[at].children.is_empty() => {
                for i in 0..PENDING {
                    let key = Key::Pending(under.clone(), i);
                    self.attach(at, Node::new(key, Kind::Helper, t!("Đang tải…", "Loading…"), ""));
                }
            }
            Branch::Failed(Failure { title, short, .. }) => {
                let node =
                    Node::new(Key::Failed(under), Kind::Helper, title.as_str(), one_line(short));
                self.attach(at, node);
            }
            Branch::Empty => {
                self.nodes[at].children.clear();
                self.attach_empty(at);
            }
            Branch::Loading | Branch::Loaded => {}
        }
        self.nodes[at].branch = branch;
        self.finish();
    }

    pub fn set_open(&mut self, key: &Key, open: bool) {
        if let Some(at) = self.find(key) {
            if self.nodes[at].open != open {
                self.nodes[at].open = open;
                self.revision += 1;
            }
        }
    }

    /// The indices from the root down to the node; empty for a key that is not there.
    pub fn path(&self, key: &Key) -> Vec<usize> {
        let mut path: Vec<usize> =
            std::iter::successors(self.find(key), |&at| self.nodes[at].parent).collect();
        path.reverse();
        path
    }

    /// Whether the commit of a file has another one loaded.
    pub fn has_siblings(&self, file: &Key) -> bool {
        let commit = file.commit().and_then(|commit| self.get(&commit));
        let files = commit.iter().flat_map(|node| &node.children).map(|&at| &self.nodes[at]);
        let mut files = files.filter(|node| node.kind == Kind::File);
        self.find(file).is_some()
            && matches!(file, Key::File(..))
            && files.any(|node| node.key != *file)
    }

    /// The loaded files of a commit.
    pub fn files(&self, commit: &Key) -> Vec<Key> {
        let children = self.get(commit).map_or(&[][..], |node| &node.children);
        children
            .iter()
            .map(|&child| &self.nodes[child])
            .filter(|node| node.kind == Kind::File)
            .map(|node| node.key.clone())
            .collect()
    }

    /// Where an arrow key leads: the parent, the first child, or the next shown node of the
    /// same level above or below.
    pub fn neighbour(&self, key: &Key, to: Direction) -> Option<Key> {
        let at = self.find(key)?;
        let node = &self.nodes[at];
        let level = self.path(key).len();
        // Preorder is also top to bottom within one level.
        let same_level = |&i: &usize| {
            let path = self.path(&self.nodes[i].key);
            path.len() == level && path[..level - 1].iter().all(|&up| self.nodes[up].open)
        };
        let found = match to {
            Direction::Left => node.parent,
            Direction::Right => node.children.first().copied().filter(|_| node.open),
            Direction::Up => (0..at).rev().find(same_level),
            Direction::Down => (at + 1..self.nodes.len()).find(same_level),
        };
        found.map(|i| self.nodes[i].key.clone())
    }

    /// The node, or the closed node that hides it.
    pub fn shown_or_ancestor(&self, key: &Key) -> Option<usize> {
        let path = self.path(key);
        let (&node, above) = path.split_last()?;
        Some(above.iter().copied().find(|&up| !self.nodes[up].open).unwrap_or(node))
    }

    /// Puts `node` last under `parent`. A node already in the tree takes the new texts and keeps
    /// its children, open flag and branch. Listing a child twice is settled by `finish`.
    fn attach(&mut self, parent: usize, node: Node) -> usize {
        let at = match self.index.get(&node.key) {
            Some(&at) => {
                let old = &mut self.nodes[at];
                old.title = node.title;
                old.detail = node.detail;
                old.ci = node.ci;
                old.private = node.private;
                old.url = node.url;
                old.added = node.added;
                old.removed = node.removed;
                at
            }
            None => {
                let at = self.nodes.len();
                self.index.insert(node.key.clone(), at);
                self.nodes.push(node);
                at
            }
        };
        self.nodes[parent].children.push(at);
        at
    }

    fn attach_comment(
        &mut self,
        parent: usize,
        repo: &RepoId,
        sha: &Sha,
        pr: Option<u64>,
        comment: &CommentEntry,
    ) {
        let key = Key::Comment(repo.clone(), sha.clone(), pr, comment.id.as_str().into());
        let title = one_line(&comment.body);
        let mut node = Node::new(key, Kind::Comment, title, comment.author.as_str());
        node.branch = Branch::Loaded;
        node.url = comment.url.clone();
        self.attach(parent, node);
    }

    fn attach_file(&mut self, parent: usize, repo: &RepoId, sha: &Sha, file: &FileDiff) {
        let key = Key::File(repo.clone(), sha.clone(), file.path.as_str().into());
        let detail = format!("+{} −{}", file.added, file.removed);
        // A path is left whole: its end names the file, and the map cuts to the room it has.
        let mut node = Node::new(key, Kind::File, clean(&file.path), detail);
        node.branch = Branch::Loaded;
        node.url = file.url.clone();
        node.added = file.added;
        node.removed = file.removed;
        self.attach(parent, node);
    }

    fn attach_more(&mut self, parent: usize, title: &str) {
        let key = Key::More(Box::new(self.nodes[parent].key.clone()));
        self.attach(parent, Node::new(key, Kind::Helper, title, ""));
    }

    fn attach_note(&mut self, parent: usize, note: Note, title: &str, detail: &str) {
        let key = Key::Note(Box::new(self.nodes[parent].key.clone()), note);
        self.attach(parent, Node::new(key, Kind::Helper, title, one_line(detail)));
    }

    fn attach_empty(&mut self, parent: usize) {
        let title = match self.nodes[parent].kind {
            Kind::Root => t!("Chưa có repo", "No repos yet"),
            Kind::Repo => t!("Chưa có commit", "No commits yet"),
            Kind::Pr => t!("Chưa có bình luận", "No comments yet"),
            _ => t!("Không có gì để xem", "Nothing to see"),
        };
        let key = Key::Empty(Box::new(self.nodes[parent].key.clone()));
        self.attach(parent, Node::new(key, Kind::Helper, title, ""));
    }

    /// Takes away the placeholders under a node, and "More" too if asked.
    fn drop_helpers(&mut self, at: usize, more: bool) {
        let mut children = std::mem::take(&mut self.nodes[at].children);
        children.retain(|&child| match self.nodes[child].key {
            Key::Pending(..) | Key::Failed(_) | Key::Empty(_) => false,
            Key::More(_) => !more,
            _ => true,
        });
        self.nodes[at].children = children;
    }

    /// Ends an answer: the branch is loaded, or says that it is empty.
    fn close_branch(&mut self, at: usize) {
        if self.nodes[at].children.is_empty() {
            self.attach_empty(at);
            self.nodes[at].branch = Branch::Empty;
        } else {
            self.nodes[at].branch = Branch::Loaded;
        }
    }

    /// Puts the nodes back in preorder, forgets those no longer under the root and rebuilds
    /// the parents and the index. Every change of shape ends here.
    fn finish(&mut self) {
        const GONE: usize = usize::MAX;
        let mut place = vec![GONE; self.nodes.len()];
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut todo = vec![(0, None)];
        while let Some((old, parent)) = todo.pop() {
            if place[old] != GONE {
                continue;
            }
            place[old] = order.len();
            order.push((old, parent));
            todo.extend(self.nodes[old].children.iter().rev().map(|&child| (child, Some(old))));
        }
        let mut old_nodes: Vec<Option<Node>> =
            std::mem::take(&mut self.nodes).into_iter().map(Some).collect();
        self.index.clear();
        for (old, parent) in order {
            let Some(mut node) = old_nodes[old].take() else { continue };
            node.parent = parent.map(|p| place[p]);
            let mut seen = HashSet::new();
            node.children.retain(|&child| seen.insert(child));
            for child in &mut node.children {
                *child = place[*child];
            }
            self.index.insert(node.key.clone(), self.nodes.len());
            self.nodes.push(node);
        }
        self.count_days();
        self.revision += 1;
    }

    fn count_days(&mut self) {
        for at in 0..self.nodes.len() {
            if self.nodes[at].kind == Kind::Day {
                let children = self.nodes[at].children.iter();
                let commits = children.filter(|&&c| self.nodes[c].kind == Kind::Commit).count();
                self.nodes[at].detail = tf!("{commits} commit"; "{}", lang::plural(commits, "commit"));
            }
        }
    }
}

fn date_of(key: &Key) -> Option<NaiveDate> {
    match key {
        Key::Day(_, date) => Some(*date),
        _ => None,
    }
}

/// Characters unsafe to draw become U+FFFD, so text from GitHub can never break or reorder
/// what is around it; so do those no font can be counted on to have, or none has.
fn clean(text: &str) -> String {
    let text = mask_unassigned(text);
    let safe: String =
        text.chars().map(|c| if unsafe_to_draw(c) { '\u{fffd}' } else { c }).collect();
    only_with_a_glyph(&safe).into_owned()
}

/// Free text as one short line: runs of white space become one space, and it ends in "…" when
/// longer than `TITLE_LIMIT`.
pub(super) fn one_line(text: &str) -> String {
    let mut line = String::new();
    let mut length = 0;
    for word in text.split_whitespace() {
        if length > 0 {
            line.push(' ');
            length += 1;
        }
        // One past the limit is enough to know that it must be cut.
        for c in word.chars().take(TITLE_LIMIT + 1 - length.min(TITLE_LIMIT)) {
            line.push(c);
            length += 1;
        }
        if length > TITLE_LIMIT {
            let end = line.char_indices().nth(TITLE_LIMIT - 1).map_or(line.len(), |(i, _)| i);
            line.truncate(end);
            line.push('…');
            break;
        }
    }
    clean(&line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_no_font_has_are_not_drawn_in_names_and_titles() {
        super::super::glyphs::tests::no_font_for('\u{17000}');
        assert_eq!(clean("src/\u{17000}.rs"), "src/\u{fffd}.rs");
        assert_eq!(one_line("x \u{17001}\n中"), "x \u{fffd} 中");

        let mut tree = Tree::new();
        tree.set_repos(repos(&["a"]));
        tree.add_history(&repo_id("a"), history(vec![commit(1, 20)], None), true, utc());
        let path = "\u{17000}.rs";
        tree.set_detail(&repo_id("a"), &sha(1), &detail(&[], &[], &[path], false));
        // What is asked for by the path keeps it as it came.
        let file = tree.get(&file_key("a", 1, path)).expect("the file by its own path");
        assert_eq!(file.title, "\u{fffd}.rs");
    }

    #[test]
    fn private_and_unassigned_characters_are_replaced_in_names_and_titles() {
        assert_eq!(clean("a\u{e000}/\u{378}.rs"), "a\u{fffd}/\u{fffd}.rs");
        assert_eq!(one_line("x \u{f0000}\n\u{ffff} 中"), "x \u{fffd} \u{fffd} 中");
    }
    use chrono::{TimeZone, Utc};
    use git_canvas_core::browse::{BrowseError, BrowseErrorKind, CommitEntry, FileStatus, Gap, PrEntry};

    fn repo_id(name: &str) -> RepoId {
        RepoId::parse(&format!("me/{name}")).expect("valid repo")
    }

    fn sha(n: u32) -> Sha {
        Sha::parse(&format!("{n:040x}")).expect("valid sha")
    }

    fn repos(names: &[&str]) -> Vec<RepoEntry> {
        names
            .iter()
            .map(|name| RepoEntry { id: repo_id(name), private: *name == "a", url: "u".into() })
            .collect()
    }

    /// A commit at 12:00 UTC on December `day`.
    fn commit(n: u32, day: u32) -> CommitEntry {
        CommitEntry {
            sha: sha(n),
            title: format!("commit {n}"),
            author: "me".into(),
            at: Utc.with_ymd_and_hms(2026, 12, day, 12, 0, 0).unwrap(),
            added: 5,
            removed: 2,
            ci: Ci::Passed,
            parents: 1,
            url: "u".into(),
        }
    }

    fn history(commits: Vec<CommitEntry>, next: Option<&str>) -> History {
        History { commits, next: next.map(Into::into) }
    }

    fn utc() -> FixedOffset {
        FixedOffset::east_opt(0).unwrap()
    }

    fn file(path: &str) -> Arc<FileDiff> {
        Arc::new(FileDiff {
            path: path.into(),
            old_path: None,
            status: FileStatus::Modified,
            added: 3,
            removed: 1,
            lines: None,
            url: "u".into(),
        })
    }

    fn pr(number: u64) -> PrEntry {
        PrEntry {
            number,
            title: format!("pr {number}"),
            body: String::new(),
            state: PrState::Merged,
            author: "me".into(),
            url: "u".into(),
            comments: 2,
        }
    }

    fn comment(id: &str) -> CommentEntry {
        CommentEntry {
            id: id.into(),
            author: "you".into(),
            body: format!("body of {id}"),
            at: Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap(),
            url: "u".into(),
        }
    }

    fn comments(ids: &[&str], next: Option<&str>) -> CommentPage {
        CommentPage { comments: ids.iter().map(|id| comment(id)).collect(), next: next.map(Into::into) }
    }

    fn detail(prs: &[u64], notes: &[&str], files: &[&str], more: bool) -> CommitDetail {
        CommitDetail {
            files: files.iter().map(|path| file(path)).collect(),
            next_files: more.then_some(2),
            prs: prs.iter().map(|&n| pr(n)).collect(),
            comments: notes.iter().map(|id| comment(id)).collect(),
            merge: false,
            gaps: Vec::new(),
        }
    }

    fn repo_key(name: &str) -> Key {
        Key::Repo(repo_id(name))
    }

    fn commit_key(name: &str, n: u32) -> Key {
        Key::Commit(repo_id(name), sha(n))
    }

    fn file_key(name: &str, n: u32, path: &str) -> Key {
        Key::File(repo_id(name), sha(n), path.into())
    }

    fn day_key(name: &str, day: u32) -> Key {
        Key::Day(repo_id(name), NaiveDate::from_ymd_opt(2026, 12, day).unwrap())
    }

    fn child_keys(tree: &Tree, key: &Key) -> Vec<Key> {
        let node = tree.get(key).expect("node");
        node.children.iter().map(|&c| tree.nodes()[c].key.clone()).collect()
    }

    /// Repo "a" with commits 1..=2 on the 20th and 3 on the 19th; commit 1 has its detail.
    fn loaded() -> Tree {
        let mut tree = Tree::new();
        tree.set_repos(repos(&["a", "b"]));
        let page = history(vec![commit(1, 20), commit(2, 20), commit(3, 19)], None);
        tree.add_history(&repo_id("a"), page, true, utc());
        tree.set_detail(&repo_id("a"), &sha(1), &detail(&[7], &["k"], &["x.rs", "y.rs"], false));
        for key in [repo_key("a"), commit_key("a", 1)] {
            tree.set_open(&key, true);
        }
        tree
    }

    fn check(tree: &Tree) {
        let nodes = tree.nodes();
        assert_eq!(nodes[0].key, Key::Root);
        assert_eq!(nodes[0].parent, None);
        for (i, node) in nodes.iter().enumerate() {
            assert_eq!(tree.find(&node.key), Some(i), "{:?}", node.key);
            if i > 0 {
                let parent = node.parent.expect("only the root has no parent");
                assert!(parent < i, "{:?}", node.key);
                assert_eq!(nodes[parent].children.iter().filter(|&&c| c == i).count(), 1);
            }
            for &child in &node.children {
                assert_eq!(nodes[child].parent, Some(i));
            }
        }
        let keys: HashSet<&Key> = nodes.iter().map(|n| &n.key).collect();
        assert_eq!(keys.len(), nodes.len(), "a key twice");
    }

    #[test]
    fn a_new_tree_is_the_root_alone() {
        let tree = Tree::new();
        check(&tree);
        assert_eq!(tree.nodes().len(), 1);
        assert_eq!(tree.nodes()[0].branch, Branch::NotLoaded);
        assert!(tree.nodes()[0].open);
    }

    #[test]
    fn sizes_are_those_of_the_spec() {
        let sizes = [
            (Kind::Root, 110.0, 40.0),
            (Kind::Repo, 180.0, 46.0),
            (Kind::Day, 136.0, 36.0),
            (Kind::Commit, 256.0, 54.0),
            (Kind::Pr, 214.0, 40.0),
            (Kind::Comment, 196.0, 40.0),
            (Kind::File, 222.0, 40.0),
            (Kind::Helper, 160.0, 36.0),
        ];
        for (kind, w, h) in sizes {
            assert_eq!(kind.size(), Size::new(w, h), "{kind:?}");
        }
    }

    #[test]
    fn nodes_carry_what_the_map_shows() {
        let tree = loaded();
        check(&tree);
        let repo = tree.get(&repo_key("a")).unwrap();
        assert_eq!((repo.kind, repo.title.as_str(), repo.private), (Kind::Repo, "a", true));
        let day = tree.get(&day_key("a", 20)).unwrap();
        assert_eq!((day.title.as_str(), day.detail.as_str()), ("20/12/2026", "2 commit"));
        let commit = tree.get(&commit_key("a", 1)).unwrap();
        assert_eq!(commit.title, "commit 1");
        assert_eq!(commit.detail, "0000000  +5 −2");
        assert_eq!((commit.ci, commit.added, commit.removed), (Ci::Passed, 5, 2));
        let pr = tree.get(&Key::Pr(repo_id("a"), sha(1), 7)).unwrap();
        assert_eq!((pr.title.as_str(), pr.detail.as_str(), pr.open), ("#7 pr 7", "đã merge", false));
        assert_eq!(pr.branch, Branch::NotLoaded);
        let note = tree.get(&Key::Comment(repo_id("a"), sha(1), None, "k".into())).unwrap();
        assert_eq!((note.title.as_str(), note.detail.as_str()), ("body of k", "you"));
        let file = tree.get(&file_key("a", 1, "x.rs")).unwrap();
        assert_eq!((file.title.as_str(), file.detail.as_str()), ("x.rs", "+3 −1"));
        assert_eq!((file.added, file.removed, file.url.as_str()), (3, 1, "u"));
    }

    #[test]
    fn free_text_becomes_one_clean_short_line() {
        let mut tree = Tree::new();
        tree.set_repos(repos(&["a"]));
        let mut entry = commit(1, 20);
        entry.title = "  a\tb\r\nc\u{202e}d\u{7}e  ".into();
        tree.add_history(&repo_id("a"), history(vec![entry], None), true, utc());
        assert_eq!(tree.get(&commit_key("a", 1)).unwrap().title, "a b c\u{fffd}d\u{fffd}e");
        let mut notes = detail(&[], &["k"], &["p\u{2066}.rs"], false);
        notes.comments[0].body = "ữ🚀".repeat(1000);
        tree.set_detail(&repo_id("a"), &sha(1), &notes);
        let note = tree.get(&Key::Comment(repo_id("a"), sha(1), None, "k".into())).unwrap();
        assert_eq!(note.title.chars().count(), TITLE_LIMIT);
        assert!(note.title.ends_with('…'));
        // The key keeps the path as it is; only what is drawn is cleaned.
        let file = tree.get(&file_key("a", 1, "p\u{2066}.rs")).unwrap();
        assert_eq!(file.title, "p\u{fffd}.rs");
    }

    #[test]
    fn invisible_marks_and_separators_never_reach_a_title_or_a_path() {
        let mut tree = Tree::new();
        tree.set_repos(repos(&["a"]));
        let mut entry = commit(1, 20);
        entry.title = "a\u{2028}b\u{2029}c\u{200e}d\u{202e}e\u{200d}f".into();
        tree.add_history(&repo_id("a"), history(vec![entry], None), true, utc());
        // A separator is white space in free text.
        let title = &tree.get(&commit_key("a", 1)).unwrap().title;
        assert_eq!(title, "a b c\u{fffd}d\u{fffd}e\u{200d}f");
        let path = "a\u{2028}b\u{2029}c\u{200e}d\u{202e}e\u{200d}f.rs";
        tree.set_detail(&repo_id("a"), &sha(1), &detail(&[], &[], &[path], false));
        let file = tree.get(&file_key("a", 1, path)).unwrap();
        assert_eq!(file.title, "a\u{fffd}b\u{fffd}c\u{fffd}d\u{fffd}e\u{200d}f.rs");
    }

    #[test]
    fn a_day_counts_its_commits_only() {
        let mut tree = loaded();
        let day = day_key("a", 19);
        tree.set_branch(&day, Branch::Failed("x".into()));
        assert_eq!(tree.get(&day).unwrap().detail, "1 commit");
        tree.set_branch(&day, Branch::Empty);
        assert_eq!(tree.get(&day).unwrap().detail, "0 commit");
    }

    #[test]
    fn the_newest_three_days_are_open_after_the_first_page() {
        let mut tree = Tree::new();
        tree.set_repos(repos(&["a"]));
        let commits = (1..=5).map(|n| commit(n, 21 - n)).collect();
        tree.add_history(&repo_id("a"), history(commits, None), true, utc());
        let days = child_keys(&tree, &repo_key("a"));
        assert_eq!(days, [20, 19, 18, 17, 16].map(|d| day_key("a", d)));
        let open: Vec<bool> = days.iter().map(|d| tree.get(d).unwrap().open).collect();
        assert_eq!(open, [true, true, true, false, false]);
    }

    #[test]
    fn a_second_page_adds_to_a_day_without_repeating_it() {
        let mut tree = Tree::new();
        tree.set_repos(repos(&["a"]));
        let page = history(vec![commit(1, 20), commit(2, 19)], Some("c1"));
        tree.add_history(&repo_id("a"), page, true, utc());
        tree.set_open(&day_key("a", 20), false);
        let more = Key::More(Box::new(repo_key("a")));
        assert_eq!(child_keys(&tree, &repo_key("a")).last(), Some(&more));
        assert_eq!(tree.get(&more).unwrap().title, "Tải thêm");

        let page = history(vec![commit(2, 19), commit(3, 19), commit(4, 18)], None);
        tree.add_history(&repo_id("a"), page, false, utc());
        check(&tree);
        assert_eq!(child_keys(&tree, &repo_key("a")), [20, 19, 18].map(|d| day_key("a", d)));
        assert_eq!(child_keys(&tree, &day_key("a", 19)), [2, 3].map(|n| commit_key("a", n)));
        assert_eq!(tree.get(&day_key("a", 19)).unwrap().detail, "2 commit");
        assert!(!tree.get(&day_key("a", 20)).unwrap().open, "stays as the person left it");
        assert!(tree.get(&day_key("a", 19)).unwrap().open);
        assert!(!tree.get(&day_key("a", 18)).unwrap().open, "older days start closed");
        assert!(tree.find(&more).is_none(), "no next page");

        // The same commit again, now said to be of another day: it does not move.
        let page = history(vec![commit(1, 17), commit(1, 16)], None);
        tree.add_history(&repo_id("a"), page, false, utc());
        check(&tree);
        assert_eq!(child_keys(&tree, &day_key("a", 20)), [commit_key("a", 1)]);
        assert_eq!(child_keys(&tree, &repo_key("a")).len(), 3, "no empty day");
    }

    #[test]
    fn a_reload_keeps_what_is_loaded_under_commits_that_stay() {
        let mut tree = loaded();
        tree.set_open(&day_key("a", 19), false);
        let page = history(vec![commit(9, 21), commit(1, 20), commit(3, 19)], Some("c"));
        tree.add_history(&repo_id("a"), page, true, utc());
        check(&tree);
        assert_eq!(child_keys(&tree, &day_key("a", 20)), [commit_key("a", 1)]);
        assert!(tree.find(&commit_key("a", 2)).is_none(), "gone from the new page");
        assert!(tree.get(&commit_key("a", 1)).unwrap().open);
        assert!(tree.find(&file_key("a", 1, "x.rs")).is_some());
        assert!(!tree.get(&day_key("a", 19)).unwrap().open);
        assert!(tree.get(&day_key("a", 21)).unwrap().open, "a new day among the newest");
    }

    #[test]
    fn days_follow_the_given_offset() {
        let mut tree = Tree::new();
        tree.set_repos(repos(&["a"]));
        let mut late = commit(1, 20);
        late.at = Utc.with_ymd_and_hms(2026, 12, 20, 23, 30, 0).unwrap();
        let seven = FixedOffset::east_opt(7 * 3600).unwrap();
        tree.add_history(&repo_id("a"), history(vec![late], None), true, seven);
        assert_eq!(child_keys(&tree, &repo_key("a")), [day_key("a", 21)]);
    }

    #[test]
    fn set_repos_keeps_the_branches_of_those_that_stay() {
        let mut tree = loaded();
        tree.add_history(&repo_id("b"), history(vec![commit(5, 2)], None), true, utc());
        let before = tree.nodes().len();
        tree.set_repos(repos(&["c", "a"]));
        check(&tree);
        assert_eq!(child_keys(&tree, &Key::Root), [repo_key("c"), repo_key("a")]);
        assert!(tree.find(&repo_key("b")).is_none());
        assert!(tree.find(&commit_key("b", 5)).is_none());
        assert!(tree.nodes().len() < before);
        assert!(tree.get(&repo_key("a")).unwrap().open);
        assert_eq!(tree.get(&repo_key("a")).unwrap().branch, Branch::Loaded);
        assert!(tree.get(&commit_key("a", 1)).unwrap().open);
        assert!(tree.find(&file_key("a", 1, "y.rs")).is_some());
        assert_eq!(tree.get(&repo_key("c")).unwrap().branch, Branch::NotLoaded);
        assert!(!tree.get(&repo_key("c")).unwrap().open);
    }

    #[test]
    fn empty_answers_say_so() {
        let mut tree = Tree::new();
        tree.set_repos(Vec::new());
        assert_eq!(child_keys(&tree, &Key::Root), [Key::Empty(Box::new(Key::Root))]);
        assert_eq!(tree.nodes()[0].branch, Branch::Empty);

        tree.set_repos(repos(&["a"]));
        tree.add_history(&repo_id("a"), history(Vec::new(), None), true, utc());
        assert_eq!(tree.get(&repo_key("a")).unwrap().branch, Branch::Empty);
        assert_eq!(child_keys(&tree, &repo_key("a")), [Key::Empty(Box::new(repo_key("a")))]);

        tree.add_history(&repo_id("a"), history(vec![commit(1, 1)], None), true, utc());
        tree.set_detail(&repo_id("a"), &sha(1), &detail(&[], &[], &[], false));
        let key = commit_key("a", 1);
        assert_eq!(child_keys(&tree, &key), [Key::Empty(Box::new(key.clone()))]);
        check(&tree);
    }

    #[test]
    fn a_commit_lists_prs_comments_files_and_more() {
        let mut tree = loaded();
        let key = commit_key("a", 1);
        tree.set_detail(&repo_id("a"), &sha(1), &detail(&[7], &["k"], &["x.rs"], true));
        let more = Key::More(Box::new(key.clone()));
        let pr = Key::Pr(repo_id("a"), sha(1), 7);
        let note = Key::Comment(repo_id("a"), sha(1), None, "k".into());
        let expected = [pr, note, file_key("a", 1, "x.rs"), more.clone()];
        assert_eq!(child_keys(&tree, &key), expected);
        assert_eq!(tree.get(&more).unwrap().title, "Tải thêm file");

        tree.add_files(&repo_id("a"), &sha(1), &[file("x.rs"), file("z.rs")], false);
        check(&tree);
        let files = ["x.rs", "z.rs"].map(|p| file_key("a", 1, p));
        assert_eq!(tree.files(&key), files);
        assert!(tree.find(&more).is_none());

        tree.add_files(&repo_id("a"), &sha(1), &[file("w.rs")], true);
        assert_eq!(child_keys(&tree, &key).last(), Some(&more));
    }

    #[test]
    fn a_commit_says_what_it_is_missing() {
        let mut tree = loaded();
        let key = commit_key("a", 1);
        let note = |what| Key::Note(Box::new(commit_key("a", 1)), what);
        let mut partial = detail(&[7], &["k"], &["x.rs"], true);
        partial.gaps = vec![
            Gap::MorePrs,
            Gap::MoreComments,
            Gap::Extras(BrowseError { kind: BrowseErrorKind::Timeout, message: "Hết giờ".into() }),
        ];
        tree.set_detail(&repo_id("a"), &sha(1), &partial);
        check(&tree);
        let pr = Key::Pr(repo_id("a"), sha(1), 7);
        let comment = Key::Comment(repo_id("a"), sha(1), None, "k".into());
        let more = Key::More(Box::new(key.clone()));
        let expected = [
            pr,
            note(Note::MorePrs),
            comment,
            note(Note::MoreComments),
            note(Note::Extras),
            file_key("a", 1, "x.rs"),
            more.clone(),
        ];
        assert_eq!(child_keys(&tree, &key), expected);
        let retry = tree.get(&note(Note::Extras)).unwrap();
        let shown = (retry.title.as_str(), retry.detail.as_str());
        assert_eq!(shown, ("Thử lại", "GitHub trả lời quá lâu"));
        for what in [Note::MorePrs, Note::MoreComments, Note::Extras] {
            assert_eq!(tree.get(&note(what)).unwrap().kind, Kind::Helper, "{what:?}");
        }

        // They outlast a later page of files and a failed one.
        tree.set_branch(&key, Branch::Failed("x".into()));
        tree.add_files(&repo_id("a"), &sha(1), &[file("y.rs")], false);
        tree.add_file_limit(&repo_id("a"), &sha(1));
        check(&tree);
        assert!(tree.find(&note(Note::Extras)).is_some());
        assert_eq!(child_keys(&tree, &key).last(), Some(&note(Note::FileLimit)));
        assert_eq!(tree.get(&note(Note::FileLimit)).unwrap().title, "Tối đa 3.000 file");

        tree.set_detail(&repo_id("a"), &sha(1), &detail(&[7], &[], &["x.rs"], false));
        assert!(tree.find(&note(Note::Extras)).is_none());
        assert!(tree.find(&note(Note::MorePrs)).is_none());
    }

    #[test]
    fn comments_of_a_pr_come_in_pages_and_survive_a_new_detail() {
        let mut tree = loaded();
        let pr = Key::Pr(repo_id("a"), sha(1), 7);
        let note = |id: &str| Key::Comment(repo_id("a"), sha(1), Some(7), id.into());
        let more = Key::More(Box::new(pr.clone()));
        tree.add_comments(&pr, &comments(&["1", "2"], Some("c")), true);
        tree.set_open(&pr, true);
        assert_eq!(child_keys(&tree, &pr), [note("1"), note("2"), more.clone()]);
        assert_eq!(tree.get(&more).unwrap().title, "Tải thêm bình luận");
        tree.add_comments(&pr, &comments(&["2", "3"], None), false);
        check(&tree);
        assert_eq!(child_keys(&tree, &pr), ["1", "2", "3"].map(note));

        tree.set_detail(&repo_id("a"), &sha(1), &detail(&[7], &[], &["x.rs"], false));
        check(&tree);
        assert!(tree.get(&pr).unwrap().open);
        assert_eq!(child_keys(&tree, &pr).len(), 3);

        tree.add_comments(&pr, &comments(&[], None), true);
        assert_eq!(child_keys(&tree, &pr), [Key::Empty(Box::new(pr.clone()))]);
        assert_eq!(tree.get(&pr).unwrap().branch, Branch::Empty);
    }

    #[test]
    fn a_loading_or_failed_branch_shows_it_there() {
        let mut tree = loaded();
        let key = commit_key("a", 2);
        let pending = [0, 1, 2].map(|i| Key::Pending(Box::new(key.clone()), i));
        let failed = Key::Failed(Box::new(key.clone()));
        tree.set_branch(&key, Branch::Loading);
        assert_eq!(child_keys(&tree, &key), pending);
        assert_eq!(tree.get(&pending[0]).unwrap().kind, Kind::Helper);
        tree.set_branch(&key, Branch::Failed("Hết giờ".into()));
        assert_eq!(child_keys(&tree, &key), std::slice::from_ref(&failed));
        let node = tree.get(&failed).unwrap();
        assert_eq!((node.title.as_str(), node.detail.as_str()), ("Thử lại", "Hết giờ"));
        tree.set_branch(&key, Branch::Empty);
        assert_eq!(child_keys(&tree, &key), [Key::Empty(Box::new(key.clone()))]);
        tree.set_branch(&key, Branch::NotLoaded);
        assert!(child_keys(&tree, &key).is_empty());
        assert_eq!(tree.get(&key).unwrap().branch, Branch::NotLoaded);
        check(&tree);
    }

    #[test]
    fn loading_again_keeps_what_is_loaded() {
        let mut tree = loaded();
        let repo = repo_key("a");
        let days = child_keys(&tree, &repo);
        tree.set_branch(&repo, Branch::Loading);
        assert_eq!(child_keys(&tree, &repo), days);
        tree.set_branch(&repo, Branch::Failed("x".into()));
        let mut with_retry = days.clone();
        with_retry.push(Key::Failed(Box::new(repo.clone())));
        assert_eq!(child_keys(&tree, &repo), with_retry);
        tree.set_branch(&repo, Branch::Loaded);
        assert_eq!(child_keys(&tree, &repo), days);
        tree.set_branch(&repo, Branch::NotLoaded);
        assert!(child_keys(&tree, &repo).is_empty());
        check(&tree);
    }

    #[test]
    fn the_revision_moves_with_every_change_and_only_then() {
        let mut tree = loaded();
        let mut last = tree.revision();
        tree.set_open(&repo_key("a"), true);
        tree.set_open(&repo_key("nobody"), false);
        tree.set_branch(&file_key("a", 1, "x.rs"), Branch::Loading);
        tree.add_history(&repo_id("nobody"), history(vec![commit(1, 1)], None), true, utc());
        tree.set_detail(&repo_id("a"), &sha(99), &detail(&[], &[], &[], false));
        tree.add_files(&repo_id("a"), &sha(99), &[], false);
        tree.add_comments(&commit_key("a", 1), &comments(&["1"], None), true);
        assert_eq!(tree.revision(), last);
        for change in [
            (|t| t.set_open(&repo_key("a"), false)) as fn(&mut Tree),
            |t| t.set_branch(&commit_key("a", 2), Branch::Loading),
            |t| t.set_repos(repos(&["a"])),
        ] {
            change(&mut tree);
            assert!(tree.revision() > last);
            last = tree.revision();
        }
    }

    #[test]
    fn forgetting_what_was_never_loaded_leaves_the_tree_alone() {
        let mut tree = Tree::new();
        tree.set_repos(repos(&["a", "b"]));
        let before = tree.revision();
        tree.set_branch(&repo_key("a"), Branch::NotLoaded);
        assert_eq!(tree.revision(), before, "a refresh does this for every closed branch");
        tree.set_branch(&repo_key("a"), Branch::Loading);
        tree.set_branch(&repo_key("a"), Branch::NotLoaded);
        let at = tree.find(&repo_key("a")).expect("the repository");
        assert!(tree.nodes()[at].children.is_empty(), "its placeholders go");
    }

    #[test]
    fn paths_and_neighbours_follow_what_is_shown() {
        let tree = loaded();
        let day = day_key("a", 20);
        let first = commit_key("a", 1);
        let x = file_key("a", 1, "x.rs");
        let keys: Vec<&Key> = tree.path(&x).iter().map(|&i| &tree.nodes()[i].key).collect();
        assert_eq!(keys, [&Key::Root, &repo_key("a"), &day, &first, &x]);
        assert!(tree.path(&repo_key("nobody")).is_empty());
        assert_eq!(tree.files(&first), [x.clone(), file_key("a", 1, "y.rs")]);

        use Direction::{Down, Left, Right, Up};
        assert_eq!(tree.neighbour(&x, Left), Some(first.clone()));
        assert_eq!(tree.neighbour(&Key::Root, Left), None);
        assert_eq!(tree.neighbour(&Key::Root, Right), Some(repo_key("a")));
        assert_eq!(tree.neighbour(&commit_key("a", 2), Right), None);
        assert_eq!(tree.neighbour(&first, Down), Some(commit_key("a", 2)));
        // Across days, and back.
        assert_eq!(tree.neighbour(&commit_key("a", 2), Down), Some(commit_key("a", 3)));
        assert_eq!(tree.neighbour(&commit_key("a", 3), Up), Some(commit_key("a", 2)));
        assert_eq!(tree.neighbour(&first, Up), None);
        assert_eq!(tree.neighbour(&repo_key("a"), Down), Some(repo_key("b")));

        let mut tree = tree;
        tree.set_open(&day_key("a", 19), false);
        assert_eq!(tree.neighbour(&commit_key("a", 2), Down), None);
        assert_eq!(tree.neighbour(&day_key("a", 19), Right), None);
    }

    #[test]
    fn a_hidden_node_is_stood_in_for_by_the_closed_one() {
        let mut tree = loaded();
        let x = file_key("a", 1, "x.rs");
        assert_eq!(tree.shown_or_ancestor(&x), tree.find(&x));
        tree.set_open(&commit_key("a", 1), false);
        tree.set_open(&repo_key("a"), false);
        assert_eq!(tree.shown_or_ancestor(&x), tree.find(&repo_key("a")));
        assert_eq!(tree.shown_or_ancestor(&repo_key("a")), tree.find(&repo_key("a")));
        assert_eq!(tree.shown_or_ancestor(&repo_key("nobody")), None);
    }

    #[test]
    fn five_hundred_random_changes_keep_the_order_and_the_index() {
        let mut rng = fastrand::Rng::with_seed(7);
        let mut tree = Tree::new();
        let names = ["a", "b", "c", "d"];
        let paths = ["x", "y", "z", "w"];
        for step in 0..500 {
            let name = names[rng.usize(..names.len())];
            let (repo, n) = (repo_id(name), rng.u32(1..8));
            let pr = Key::Pr(repo.clone(), sha(n), u64::from(rng.u32(1..3)));
            let some = tree.nodes()[rng.usize(..tree.nodes().len())].key.clone();
            match rng.u32(0..8) {
                0 => {
                    let kept: Vec<&str> = names.iter().copied().filter(|_| rng.u8(..4) > 0).collect();
                    tree.set_repos(repos(&kept));
                }
                1 => {
                    let commits =
                        (0..rng.u32(0..6)).map(|_| commit(rng.u32(1..8), rng.u32(1..9))).collect();
                    let next = rng.bool().then_some("c");
                    tree.add_history(&repo, history(commits, next), rng.bool(), utc());
                }
                2 => {
                    let prs: &[u64] = if rng.bool() { &[1, 2] } else { &[] };
                    let notes: &[&str] = if rng.bool() { &["k", "k"] } else { &[] };
                    let files = &paths[..rng.usize(..paths.len())];
                    tree.set_detail(&repo, &sha(n), &detail(prs, notes, files, rng.bool()));
                }
                3 => {
                    let files = [file(paths[rng.usize(..4)]), file(paths[rng.usize(..4)])];
                    tree.add_files(&repo, &sha(n), &files, rng.bool());
                }
                4 => {
                    let ids: &[&str] = if rng.bool() { &["1", "2"] } else { &["2", "3"] };
                    let next = rng.bool().then_some("c");
                    tree.add_comments(&pr, &comments(ids, next), rng.bool());
                }
                5 => tree.set_open(&some, rng.bool()),
                _ => {
                    let branch = match rng.u8(..5) {
                        0 => Branch::NotLoaded,
                        1 => Branch::Loading,
                        2 => Branch::Failed("x".into()),
                        3 => Branch::Empty,
                        _ => Branch::Loaded,
                    };
                    tree.set_branch(&some, branch);
                }
            }
            check(&tree);
            for node in tree.nodes() {
                for &child in node.children.iter().rev().skip(1) {
                    let key = &tree.nodes()[child].key;
                    assert!(!matches!(key, Key::More(_)), "step {step}: {key:?} is not last");
                }
            }
        }
        assert!(tree.revision() > 100);
    }
}
