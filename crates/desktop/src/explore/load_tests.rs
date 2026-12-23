use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

use chrono::{TimeZone, Utc};
use git_canvas_core::browse::cache::DetailCache;
use git_canvas_core::browse::{
    BrowseErrorKind, Ci, CommentEntry, CommitEntry, FileStatus, Gap, Line, LineKind, PrEntry,
    PrState, MAX_FILE_PAGE,
};
use git_canvas_core::gh_cli::{GhRunError, GhRunner};

use super::super::key::Note;
use super::super::tree::Branch;
use super::*;

fn repo(name: &str) -> RepoId {
    RepoId::parse(&format!("me/{name}")).expect("repo")
}

fn sha(n: u32) -> Sha {
    Sha::parse(&format!("{n:040x}")).expect("sha")
}

fn repo_key() -> Key {
    Key::Repo(repo("a"))
}

fn commit_key(n: u32) -> Key {
    Key::Commit(repo("a"), sha(n))
}

fn pr_key(n: u32) -> Key {
    Key::Pr(repo("a"), sha(n), 7)
}

fn file_key(n: u32, path: &str) -> Key {
    Key::File(repo("a"), sha(n), path.into())
}

fn comment_key(n: u32, id: &str) -> Key {
    Key::Comment(repo("a"), sha(n), Some(7), id.into())
}

fn offset() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).expect("offset")
}

fn repos(names: &[&str]) -> Reply {
    let entry = |name: &&str| RepoEntry { id: repo(name), private: false, url: String::new() };
    Reply::Repos(Ok(names.iter().map(entry).collect()))
}

/// Commits `ns`, on December day `n` each.
fn history(ns: &[u32], next: Option<&str>) -> Reply {
    let commit = |&n: &u32| CommitEntry {
        sha: sha(n),
        title: format!("commit {n}"),
        author: "me".into(),
        at: Utc.with_ymd_and_hms(2026, 12, n, 1, 0, 0).unwrap(),
        added: 1,
        removed: 0,
        ci: Ci::None,
        parents: 1,
        url: String::new(),
    };
    let commits = ns.iter().map(commit).collect();
    Reply::History(repo("a"), true, Ok(History { commits, next: next.map(Into::into) }))
}

fn file(path: &str) -> Arc<FileDiff> {
    let line = Line {
        kind: LineKind::Add,
        old: None,
        new: Some(1),
        text: "SECRET".into(),
        full: None,
    };
    Arc::new(FileDiff {
        path: path.into(),
        old_path: None,
        status: FileStatus::Modified,
        added: 1,
        removed: 0,
        lines: Some(vec![line]),
        url: String::new(),
    })
}

fn detail(files: &[&str], next_files: Option<u32>) -> CommitDetail {
    CommitDetail {
        files: files.iter().map(|path| file(path)).collect(),
        next_files,
        prs: vec![PrEntry {
            number: 7,
            title: "pr".into(),
            body: String::new(),
            state: PrState::Open,
            author: "me".into(),
            url: String::new(),
            comments: 0,
        }],
        comments: Vec::new(),
        merge: false,
        gaps: Vec::new(),
    }
}

fn commit_reply(n: u32, detail: CommitDetail) -> Reply {
    Reply::Commit(repo("a"), sha(n), Ok(Arc::new(detail)))
}

fn files_reply(n: u32, paths: &[&str], next: Option<u32>) -> Reply {
    let files = paths.iter().map(|path| file(path)).collect();
    Reply::Files(repo("a"), sha(n), Ok((files, next)))
}

fn comments(n: u32, ids: &[&str], next: Option<&str>) -> Reply {
    let comment = |id: &&str| CommentEntry {
        id: (*id).into(),
        author: "you".into(),
        body: format!("body {id}"),
        at: Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap(),
        url: format!("url {id}"),
    };
    let comments = ids.iter().map(comment).collect();
    Reply::Comments(pr_key(n), true, Ok(CommentPage { comments, next: next.map(Into::into) }))
}

fn error(kind: BrowseErrorKind, message: &str) -> BrowseError {
    BrowseError { kind, message: message.into() }
}

fn failed_history(kind: BrowseErrorKind, message: &str) -> Reply {
    Reply::History(repo("a"), true, Err(error(kind, message)))
}

fn requests(tickets: &[Ticket]) -> Vec<Request> {
    tickets.iter().map(|ticket| ticket.request.clone()).collect()
}

struct Rig {
    loader: Loader,
    tree: Tree,
}

impl Rig {
    /// Signed in, with repos "a" and "b" listed.
    fn new() -> Self {
        let mut rig = Self { loader: Loader::new(), tree: Tree::new() };
        let tickets = rig.loader.set_account(Some("me"), &mut rig.tree);
        assert_eq!(requests(&tickets), [Request::Repos]);
        rig.answer(&tickets, repos(&["a", "b"]));
        rig
    }

    /// With repo "a" open and these commits on its only page.
    fn with_commits(ns: &[u32]) -> Self {
        let mut rig = Self::new();
        rig.expand(&repo_key(), history(ns, None));
        rig
    }

    fn open(&mut self, key: &Key) -> Vec<Ticket> {
        self.loader.open(key, &mut self.tree)
    }

    fn refresh(&mut self) -> Vec<Ticket> {
        self.loader.refresh(&mut self.tree)
    }

    fn receive(&mut self, ticket: &Ticket, reply: Reply) -> Received {
        self.loader.receive(ticket.id, reply, offset(), &mut self.tree)
    }

    /// Answers the only ticket; gives back what is asked next and whether a reload ended.
    fn answered(&mut self, tickets: &[Ticket], reply: Reply) -> (Vec<Ticket>, bool) {
        assert_eq!(tickets.len(), 1, "{tickets:?}");
        match self.receive(&tickets[0], reply) {
            Received::Applied { more, reloaded } => (more, reloaded),
            Received::Stale => panic!("stale: {:?}", tickets[0]),
        }
    }

    fn answer(&mut self, tickets: &[Ticket], reply: Reply) -> Vec<Ticket> {
        self.answered(tickets, reply).0
    }

    /// Opens a node as the map does, and answers its request.
    fn expand(&mut self, key: &Key, reply: Reply) -> Vec<Ticket> {
        let tickets = self.open(key);
        self.tree.set_open(key, true);
        self.answer(&tickets, reply)
    }

    fn branch(&self, key: &Key) -> Branch {
        self.tree.get(key).expect("node").branch.clone()
    }

    fn children(&self, key: &Key) -> Vec<Key> {
        let node = self.tree.get(key).expect("node");
        node.children.iter().map(|&c| self.tree.nodes()[c].key.clone()).collect()
    }

    fn has(&self, key: &Key) -> bool {
        self.tree.find(key).is_some()
    }

    fn files(&self, n: u32) -> Vec<String> {
        let detail = self.loader.detail(&repo("a"), &sha(n)).expect("detail");
        detail.files.iter().map(|file| file.path.clone()).collect()
    }

    /// A cache so small that it keeps one short detail only.
    fn small_cache(&mut self) {
        let one = {
            let mut cache = DetailCache::new(usize::MAX);
            cache.insert(repo("a"), sha(0), Arc::new(detail(&["x"], None)));
            cache.bytes()
        };
        self.loader.cache = RefCell::new(DetailCache::new(one + one / 2));
    }
}

fn more(key: Key) -> Key {
    Key::More(Box::new(key))
}

fn failed(key: Key) -> Key {
    Key::Failed(Box::new(key))
}

#[test]
fn a_new_account_empties_the_tree_and_asks_for_repos() {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&["x"], None)));
    let revision = rig.tree.revision();
    assert!(rig.loader.set_account(Some("me"), &mut rig.tree).is_empty(), "same account");
    assert_eq!(rig.tree.revision(), revision);

    let tickets = rig.loader.set_account(Some("other"), &mut rig.tree);
    assert_eq!(requests(&tickets), [Request::Repos]);
    assert!(!rig.has(&repo_key()));
    assert!(rig.tree.revision() > revision, "a revision never goes back");
    assert_eq!(rig.branch(&Key::Root), Branch::Loading);
    assert!(rig.loader.detail(&repo("a"), &sha(1)).is_none());

    assert!(rig.loader.set_account(None, &mut rig.tree).is_empty());
    assert_eq!(rig.branch(&Key::Root), Branch::NotLoaded);
    assert!(rig.children(&Key::Root).is_empty());
    assert!(rig.refresh().is_empty(), "nobody to ask for");
}

#[test]
fn opening_a_branch_twice_asks_once() {
    let mut rig = Rig::new();
    let tickets = rig.open(&repo_key());
    assert_eq!(requests(&tickets), [Request::History(repo("a"), None)]);
    assert_eq!(rig.branch(&repo_key()), Branch::Loading);
    assert!(rig.open(&repo_key()).is_empty());
    rig.answer(&tickets, history(&[1], None));
    assert_eq!(rig.branch(&repo_key()), Branch::Loaded);
    assert!(rig.open(&repo_key()).is_empty(), "already loaded");

    let tickets = rig.open(&commit_key(1));
    assert_eq!(requests(&tickets), [Request::Commit(repo("a"), sha(1))]);
    assert!(rig.open(&commit_key(1)).is_empty());
    rig.answer(&tickets, commit_reply(1, detail(&["x"], None)));
    assert!(rig.has(&file_key(1, "x")));
    assert!(rig.open(&file_key(1, "x")).is_empty());

    let tickets = rig.open(&pr_key(1));
    assert_eq!(requests(&tickets), [Request::Comments(pr_key(1), None)]);
    assert!(rig.open(&pr_key(1)).is_empty());
}

#[test]
fn a_reply_from_before_a_refresh_or_another_account_is_stale() {
    let mut rig = Rig::new();
    let old = rig.open(&repo_key());
    rig.tree.set_open(&repo_key(), true);
    let new = rig.refresh();
    let before = rig.tree.clone();
    assert_eq!(rig.receive(&old[0], history(&[9], None)), Received::Stale);
    assert_eq!(rig.tree, before);
    assert!(new.iter().all(|ticket| ticket.id != old[0].id));

    rig.loader.set_account(Some("other"), &mut rig.tree);
    let before = rig.tree.clone();
    for ticket in &new {
        assert_eq!(rig.receive(ticket, history(&[9], None)), Received::Stale);
    }
    assert_eq!(rig.tree, before);
}

#[test]
fn a_reply_is_taken_once_and_a_closed_branch_keeps_it() {
    let mut rig = Rig::new();
    let tickets = rig.open(&repo_key());
    rig.tree.set_open(&repo_key(), false);
    rig.answer(&tickets, history(&[1], None));
    assert!(rig.has(&commit_key(1)));
    let before = rig.tree.clone();
    assert_eq!(rig.receive(&tickets[0], history(&[2], None)), Received::Stale);
    assert_eq!(rig.tree, before);
}

#[test]
fn a_reply_for_a_repo_that_is_gone_is_stale() {
    let mut rig = Rig::new();
    let listing = rig.refresh();
    let tickets = rig.open(&repo_key());
    rig.answer(&listing, repos(&["b"]));
    let before = rig.tree.clone();
    assert_eq!(rig.receive(&tickets[0], history(&[1], Some("c"))), Received::Stale);
    assert_eq!(rig.tree, before);
}

#[test]
fn a_failed_branch_shows_why_and_opening_its_node_asks_again() {
    let mut rig = Rig::new();
    let tickets = rig.open(&repo_key());
    rig.answer(&tickets, failed_history(BrowseErrorKind::Other, "Mạng lỗi"));
    assert_eq!(rig.branch(&repo_key()), Branch::Failed("Mạng lỗi".into()));
    assert_eq!(rig.children(&repo_key()), [failed(repo_key())]);
    assert_eq!(rig.tree.get(&failed(repo_key())).expect("node").detail, "Mạng lỗi");

    let again = rig.open(&failed(repo_key()));
    assert_eq!(requests(&again), requests(&tickets));
    assert!(rig.open(&failed(repo_key())).is_empty());
    rig.answer(&again, history(&[1], None));
    assert_eq!(rig.branch(&repo_key()), Branch::Loaded);
    assert!(!rig.has(&failed(repo_key())));
}

#[test]
fn every_kind_of_branch_can_fail_and_be_opened_again() {
    let other = || error(BrowseErrorKind::Other, "no");
    let mut rig = Rig::with_commits(&[1]);

    let root = rig.refresh();
    let root: Vec<Ticket> = root.into_iter().filter(|t| t.request == Request::Repos).collect();
    rig.answer(&root, Reply::Repos(Err(other())));
    assert_eq!(requests(&rig.open(&failed(Key::Root))), [Request::Repos]);

    let tickets = rig.open(&commit_key(1));
    rig.answer(&tickets, Reply::Commit(repo("a"), sha(1), Err(other())));
    let again = rig.open(&failed(commit_key(1)));
    assert_eq!(requests(&again), requests(&tickets));
    rig.answer(&again, commit_reply(1, detail(&["x"], None)));

    let tickets = rig.open(&pr_key(1));
    rig.answer(&tickets, Reply::Comments(pr_key(1), true, Err(other())));
    assert_eq!(requests(&rig.open(&pr_key(1))), requests(&tickets), "the node itself too");
}

#[test]
fn a_rate_limit_shows_the_local_time_and_keeps_what_is_loaded() {
    let reset = Utc.with_ymd_and_hms(2026, 12, 23, 20, 5, 0).unwrap();
    let mut rig = Rig::new();
    rig.expand(&repo_key(), history(&[1], Some("c1")));
    let tickets = rig.open(&more(repo_key()));
    let kind = BrowseErrorKind::RateLimited { reset: Some(reset) };
    rig.answer(&tickets, failed_history(kind, "Đã vượt giới hạn."));
    let message = "GitHub tạm giới hạn đến 03:05".to_string();
    assert_eq!(rig.branch(&repo_key()), Branch::Failed(message));
    assert!(rig.has(&commit_key(1)));

    let again = rig.open(&failed(repo_key()));
    assert_eq!(requests(&again), requests(&tickets), "the same page, not the first");
    let kind = BrowseErrorKind::RateLimited { reset: None };
    rig.answer(&again, failed_history(kind, "Đã vượt giới hạn."));
    assert_eq!(rig.branch(&repo_key()), Branch::Failed("Đã vượt giới hạn.".into()));
}

#[test]
fn more_asks_with_the_saved_cursor() {
    let mut rig = Rig::new();
    rig.expand(&repo_key(), history(&[3], Some("c1")));
    let tickets = rig.open(&more(repo_key()));
    assert_eq!(requests(&tickets), [Request::History(repo("a"), Some("c1".into()))]);
    assert!(rig.open(&more(repo_key())).is_empty());
    assert!(rig.answer(&tickets, history(&[2], Some("c2"))).is_empty(), "not by itself");
    assert!(rig.has(&commit_key(3)) && rig.has(&commit_key(2)));
    let tickets = rig.open(&more(repo_key()));
    assert_eq!(requests(&tickets), [Request::History(repo("a"), Some("c2".into()))]);

    rig.expand(&commit_key(3), commit_reply(3, detail(&["x"], Some(2))));
    let tickets = rig.open(&more(commit_key(3)));
    assert_eq!(requests(&tickets), [Request::Files(repo("a"), sha(3), 2)]);
    rig.answer(&tickets, files_reply(3, &["y"], None));
    assert!(rig.has(&file_key(3, "y")) && !rig.has(&more(commit_key(3))));
    assert_eq!(rig.files(3), ["x", "y"]);

    rig.expand(&pr_key(3), comments(3, &["1"], Some("p1")));
    let tickets = rig.open(&more(pr_key(3)));
    assert_eq!(requests(&tickets), [Request::Comments(pr_key(3), Some("p1".into()))]);
    rig.answer(&tickets, comments(3, &["2"], None));
    assert!(rig.has(&comment_key(3, "1")) && rig.has(&comment_key(3, "2")));
}

#[test]
fn the_file_after_the_last_page_is_said_to_be_missing() {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&["p1"], Some(2))));
    let note = Key::Note(Box::new(commit_key(1)), Note::FileLimit);
    for page in 2..=MAX_FILE_PAGE {
        assert!(!rig.has(&note), "page {page}");
        let tickets = rig.open(&more(commit_key(1)));
        let next = (page < MAX_FILE_PAGE).then(|| page + 1);
        rig.answer(&tickets, files_reply(1, &[&format!("p{page}")], next));
    }
    assert!(rig.tree.get(&note).expect("note").title.contains("3.000 file"));
    assert!(rig.open(&note).is_empty());
}

#[test]
fn empty_comment_pages_are_followed_five_times_at_most() {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&[], None)));
    let mut tickets = rig.open(&pr_key(1));
    let mut followed = 0;
    for n in 0..10 {
        tickets = rig.answer(&tickets, comments(1, &[], Some(&format!("c{n}"))));
        if tickets.is_empty() {
            break;
        }
        followed += 1;
        assert_eq!(rig.branch(&pr_key(1)), Branch::Loading);
        let cursor = Some(format!("c{n}"));
        assert_eq!(requests(&tickets), [Request::Comments(pr_key(1), cursor)]);
    }
    assert_eq!(followed, 5);
    assert_eq!(rig.children(&pr_key(1)), [more(pr_key(1))]);

    // Asked by hand, it may follow five again.
    let tickets = rig.open(&more(pr_key(1)));
    assert_eq!(rig.answer(&tickets, comments(1, &[], Some("z"))).len(), 1);
}

#[test]
fn an_empty_last_comment_page_says_that_there_are_none() {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&[], None)));
    let tickets = rig.expand(&pr_key(1), comments(1, &[], Some("c")));
    assert!(rig.answer(&tickets, comments(1, &[], None)).is_empty());
    assert_eq!(rig.branch(&pr_key(1)), Branch::Empty);
}

#[test]
fn comments_reloaded_after_an_empty_page_replace_the_old_ones() {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&[], None)));
    rig.expand(&pr_key(1), comments(1, &["old"], None));
    let tickets: Vec<Ticket> = rig
        .refresh()
        .into_iter()
        .filter(|t| matches!(t.request, Request::Comments(..)))
        .collect();
    let tickets = rig.answer(&tickets, comments(1, &[], Some("c")));
    rig.answer(&tickets, comments(1, &["new"], None));
    assert_eq!(rig.children(&pr_key(1)), [comment_key(1, "new")]);
}

#[test]
fn a_retry_after_a_failed_follow_up_still_replaces_the_old_comments() {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&[], None)));
    rig.expand(&pr_key(1), comments(1, &["old"], None));
    let tickets: Vec<Ticket> = rig
        .refresh()
        .into_iter()
        .filter(|t| matches!(t.request, Request::Comments(..)))
        .collect();
    let tickets = rig.answer(&tickets, comments(1, &[], Some("c")));
    let lost = Err(error(BrowseErrorKind::Other, "no"));
    rig.answer(&tickets, Reply::Comments(pr_key(1), false, lost));
    let again = rig.open(&failed(pr_key(1)));
    assert_eq!(requests(&again), [Request::Comments(pr_key(1), None)]);
    rig.answer(&again, comments(1, &["new"], None));
    assert_eq!(rig.children(&pr_key(1)), [comment_key(1, "new")]);
}

#[test]
fn a_commit_in_the_cache_opens_without_a_request() {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&["x"], Some(2))));
    rig.tree.set_branch(&commit_key(1), Branch::NotLoaded);
    assert!(rig.open(&commit_key(1)).is_empty());
    assert!(rig.has(&file_key(1, "x")));
    let tickets = rig.open(&more(commit_key(1)));
    assert_eq!(requests(&tickets), [Request::Files(repo("a"), sha(1), 2)]);
}

#[test]
fn a_failed_extras_query_offers_a_retry_beside_the_files() {
    let mut rig = Rig::with_commits(&[1]);
    let mut broken = detail(&["x"], Some(2));
    broken.prs.clear();
    broken.gaps = vec![Gap::Extras(error(BrowseErrorKind::Timeout, "Hết giờ"))];
    rig.expand(&commit_key(1), commit_reply(1, broken));
    let retry = Key::Note(Box::new(commit_key(1)), Note::Extras);
    assert!(rig.has(&retry) && rig.has(&file_key(1, "x")));
    assert_eq!(rig.files(1), ["x"], "shown although the cache refuses it");

    // Loading more files keeps the retry.
    let tickets = rig.open(&more(commit_key(1)));
    rig.answer(&tickets, files_reply(1, &["y"], None));
    assert!(rig.has(&retry));
    assert_eq!(rig.files(1), ["x", "y"]);

    let tickets = rig.open(&retry);
    assert_eq!(requests(&tickets), [Request::Commit(repo("a"), sha(1))]);
    assert!(rig.open(&retry).is_empty());
    assert!(rig.answer(&tickets, commit_reply(1, detail(&["x"], Some(2)))).is_empty());
    assert!(!rig.has(&retry) && rig.has(&pr_key(1)));
    // A commit never changes: the later page is still good.
    assert!(rig.has(&file_key(1, "y")) && !rig.has(&more(commit_key(1))));
    assert_eq!(rig.files(1), ["x", "y"]);
}

#[test]
fn chosen_files_keep_their_details_when_the_cache_drops_them() {
    let mut rig = Rig::with_commits(&[1, 2]);
    rig.small_cache();
    rig.expand(&commit_key(1), commit_reply(1, detail(&["x"], None)));
    rig.loader.hold(&[file_key(1, "x")]);
    rig.expand(&commit_key(2), commit_reply(2, detail(&["y"], None)));
    assert_eq!(rig.files(1), ["x"]);
    assert_eq!(rig.files(2), ["y"]);

    rig.loader.hold(&[file_key(2, "y")]);
    assert!(rig.loader.detail(&repo("a"), &sha(1)).is_none(), "let go");
}

#[test]
fn a_needed_file_is_asked_for_again_with_all_its_pages() {
    let mut rig = Rig::with_commits(&[1, 2]);
    rig.small_cache();
    rig.expand(&commit_key(1), commit_reply(1, detail(&["x"], Some(2))));
    let tickets = rig.open(&more(commit_key(1)));
    rig.answer(&tickets, files_reply(1, &["y"], None));
    let key = file_key(1, "y");
    assert!(rig.loader.need(&key, &mut rig.tree).is_empty(), "still there");

    rig.loader.cache = RefCell::new(DetailCache::new(usize::MAX));
    let tickets = rig.loader.need(&key, &mut rig.tree);
    assert_eq!(requests(&tickets), [Request::Commit(repo("a"), sha(1))]);
    assert!(rig.loader.need(&key, &mut rig.tree).is_empty(), "in flight");
    let tickets = rig.answer(&tickets, commit_reply(1, detail(&["x"], Some(2))));
    assert_eq!(requests(&tickets), [Request::Files(repo("a"), sha(1), 2)]);
    assert!(rig.answer(&tickets, files_reply(1, &["y"], None)).is_empty());
    assert!(rig.has(&key));
    assert_eq!(rig.files(1), ["x", "y"]);
}

#[test]
fn refresh_loads_open_branches_again_and_forgets_closed_ones() {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&["x"], None)));
    rig.expand(&pr_key(1), comments(1, &["1"], None));
    let b = Key::Repo(repo("b"));
    rig.expand(&b, Reply::History(repo("b"), true, Ok(History { commits: vec![], next: None })));
    rig.tree.set_open(&b, false);

    let tickets = rig.refresh();
    let expected = [
        Request::Repos,
        Request::History(repo("a"), None),
        Request::Comments(pr_key(1), None),
    ];
    assert_eq!(requests(&tickets), expected);
    assert_eq!(rig.branch(&b), Branch::NotLoaded);
    assert!(rig.has(&file_key(1, "x")), "old content stays while loading");
    assert!(rig.open(&repo_key()).is_empty());

    // Complete when the repos and every open repo are back.
    let (_, reloaded) = rig.answered(&tickets[1..2], history(&[1], None));
    assert!(!reloaded);
    let (_, reloaded) = rig.answered(&tickets[0..1], repos(&["a", "b"]));
    assert!(reloaded);
    let (_, reloaded) = rig.answered(&tickets[2..], comments(1, &["2"], None));
    assert!(!reloaded, "said once");
    assert!(rig.has(&file_key(1, "x")), "a commit never changes");
    assert_eq!(rig.children(&pr_key(1)), [comment_key(1, "2")]);
}

#[test]
fn a_closed_pull_request_is_forgotten_by_refresh() {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&["x"], None)));
    rig.expand(&pr_key(1), comments(1, &["1"], None));
    rig.tree.set_open(&pr_key(1), false);
    let tickets = rig.refresh();
    assert_eq!(tickets.len(), 2, "{tickets:?}");
    assert_eq!(rig.branch(&pr_key(1)), Branch::NotLoaded);
}

#[test]
fn refresh_asks_for_as_many_pages_as_were_loaded_and_brings_them_back() {
    let mut rig = Rig::new();
    rig.expand(&repo_key(), history(&[3], Some("c1")));
    let tickets = rig.open(&more(repo_key()));
    rig.answer(&tickets, history(&[2], Some("c2")));
    // Commit 2 is on the second page, open, with a second page of files and comments.
    let day = rig.tree.nodes()[rig.tree.path(&commit_key(2))[2]].key.clone();
    rig.tree.set_open(&day, true);
    rig.expand(&commit_key(2), commit_reply(2, detail(&["x"], Some(2))));
    let tickets = rig.open(&more(commit_key(2)));
    rig.answer(&tickets, files_reply(2, &["y"], None));
    rig.expand(&pr_key(2), comments(2, &["1"], Some("p1")));
    let tickets = rig.open(&more(pr_key(2)));
    rig.answer(&tickets, comments(2, &["2"], None));

    let tickets = rig.refresh();
    let (listing, rest): (Vec<Ticket>, Vec<Ticket>) =
        tickets.into_iter().partition(|t| t.request == Request::Repos);
    let (history_tickets, pr_tickets): (Vec<Ticket>, Vec<Ticket>) =
        rest.into_iter().partition(|t| matches!(t.request, Request::History(..)));
    rig.answer(&listing, repos(&["a", "b"]));
    let (next, reloaded) = rig.answered(&history_tickets, history(&[3], Some("n1")));
    assert_eq!(requests(&next), [Request::History(repo("a"), Some("n1".into()))]);
    assert!(!reloaded);
    assert!(!rig.has(&commit_key(2)));
    // The PR is gone for now, so its reply changes nothing.
    assert_eq!(rig.receive(&pr_tickets[0], comments(2, &["1"], Some("p1"))), Received::Stale);

    let (more_tickets, reloaded) = rig.answered(&next, history(&[2], Some("n2")));
    assert!(reloaded, "as many pages as before");
    assert!(rig.tree.get(&day).expect("day").open);
    assert!(rig.tree.get(&commit_key(2)).expect("commit").open);
    assert!(rig.has(&file_key(2, "x")) && rig.has(&file_key(2, "y")));
    // Its PR was open, so its comments come back, both pages.
    assert_eq!(requests(&more_tickets), [Request::Comments(pr_key(2), None)]);
    let next = rig.answer(&more_tickets, comments(2, &["1"], Some("p1")));
    assert_eq!(requests(&next), [Request::Comments(pr_key(2), Some("p1".into()))]);
    assert!(rig.answer(&next, comments(2, &["2"], None)).is_empty());
    assert!(rig.tree.get(&pr_key(2)).expect("pr").open);
    assert!(rig.has(&comment_key(2, "1")) && rig.has(&comment_key(2, "2")));
}

/// Commit 2, on the second page of history, with one more page of files and of comments.
fn second_page_rig() -> Rig {
    let mut rig = Rig::new();
    rig.expand(&repo_key(), history(&[3], Some("c1")));
    let tickets = rig.open(&more(repo_key()));
    rig.answer(&tickets, history(&[2], None));
    rig.expand(&commit_key(2), commit_reply(2, detail(&["x"], Some(2))));
    rig.expand(&pr_key(2), comments(2, &["1"], Some("p1")));
    rig
}

#[test]
fn a_later_page_of_files_never_stands_alone_on_a_commit_listed_again() {
    let replies = [
        files_reply(2, &["y"], None),
        Reply::Files(repo("a"), sha(2), Err(error(BrowseErrorKind::Other, "no"))),
    ];
    for reply in replies {
        let mut rig = second_page_rig();
        let listing = rig.refresh();
        // Asked while the old commit is still on screen.
        let files = rig.open(&more(commit_key(2)));
        let next = rig.answer(&listing[1..2], history(&[3], Some("n1")));
        rig.answer(&next, history(&[2], None));
        assert_eq!(rig.branch(&commit_key(2)), Branch::NotLoaded);

        assert!(rig.answer(&files, reply).iter().all(|t| !matches!(t.request, Request::Files(..))));
        assert!(rig.has(&file_key(2, "x")) && rig.has(&pr_key(2)));
        assert!(rig.has(&more(commit_key(2))), "the page can be asked for again");
    }
}

#[test]
fn a_later_page_of_comments_never_stands_alone_on_a_pr_listed_again() {
    let mut rig = second_page_rig();
    // Only the history is loaded again, so the request for comments stays good.
    rig.tree.set_branch(&repo_key(), Branch::NotLoaded);
    let listing = rig.open(&repo_key());
    rig.answer(&listing, history(&[2], None));
    assert!(rig.open(&commit_key(2)).is_empty(), "from the cache");
    let tickets = rig.expand(&pr_key(2), comments(2, &["1"], Some("p1")));
    assert!(tickets.is_empty());
    let second = rig.open(&more(pr_key(2)));
    rig.answer(&second, comments(2, &["2"], Some("p2")));
    let late = rig.open(&more(pr_key(2)));
    rig.tree.set_branch(&pr_key(2), Branch::NotLoaded);

    // The two pages there were come back; the third can be asked for again.
    let again = rig.answer(&late, comments(2, &["3"], None));
    assert_eq!(requests(&again), [Request::Comments(pr_key(2), None)]);
    assert!(!rig.has(&comment_key(2, "3")));
    let next = rig.answer(&again, comments(2, &["1"], Some("p1")));
    assert_eq!(requests(&next), [Request::Comments(pr_key(2), Some("p1".into()))]);
    assert!(rig.answer(&next, comments(2, &["2"], Some("p2"))).is_empty());
    assert!(rig.has(&comment_key(2, "1")) && rig.has(&comment_key(2, "2")));
    assert!(rig.has(&more(pr_key(2))));
}

#[test]
fn a_reload_that_failed_is_complete_only_after_its_retry() {
    let mut rig = Rig::new();
    rig.expand(&repo_key(), history(&[3], Some("c1")));
    let tickets = rig.refresh();
    let (_, reloaded) = rig.answered(&tickets[0..1], repos(&["a"]));
    assert!(!reloaded);
    let (_, reloaded) =
        rig.answered(&tickets[1..], failed_history(BrowseErrorKind::Other, "no"));
    assert!(!reloaded);
    let again = rig.open(&failed(repo_key()));
    let (_, reloaded) = rig.answered(&again, history(&[3], Some("c1")));
    assert!(reloaded);
}

#[test]
fn a_repo_that_left_the_list_does_not_hold_up_the_reload() {
    let mut rig = Rig::with_commits(&[1]);
    let tickets = rig.refresh();
    let (_, reloaded) = rig.answered(&tickets[0..1], repos(&["b"]));
    assert!(reloaded);
    assert_eq!(rig.receive(&tickets[1], history(&[1], None)), Received::Stale);
}

#[test]
fn a_commit_that_was_loading_is_asked_for_again() {
    let mut rig = Rig::with_commits(&[1, 2]);
    let old = rig.open(&commit_key(1));
    rig.tree.set_open(&commit_key(1), true);
    rig.open(&commit_key(2));
    let tickets = rig.refresh();
    assert!(requests(&tickets).contains(&Request::Commit(repo("a"), sha(1))));
    assert!(!requests(&tickets).contains(&Request::Commit(repo("a"), sha(2))));
    assert_eq!(rig.branch(&commit_key(2)), Branch::NotLoaded);
    assert_eq!(rig.receive(&old[0], commit_reply(1, detail(&[], None))), Received::Stale);
}

#[test]
fn refresh_after_a_failed_page_of_files_gets_more_back() {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&["x"], Some(2))));
    let tickets = rig.open(&more(commit_key(1)));
    let lost = Reply::Files(repo("a"), sha(1), Err(error(BrowseErrorKind::Other, "no")));
    rig.answer(&tickets, lost);
    assert!(!rig.has(&more(commit_key(1))));
    rig.refresh();
    assert_eq!(rig.branch(&commit_key(1)), Branch::Loaded);
    assert!(rig.has(&more(commit_key(1))) && !rig.has(&failed(commit_key(1))));
}

#[test]
fn a_card_stays_while_its_commit_may_still_be_listed() {
    let mut rig = Rig::with_commits(&[1]);
    let key = file_key(1, "x");
    assert!(keeps(&rig.tree, &key), "listed, whether or not it is opened");
    assert!(!keeps(&rig.tree, &file_key(2, "x")), "not listed");
    assert!(!keeps(&rig.tree, &Key::File(repo("gone"), sha(1), "x".into())));
    rig.tree.set_open(&repo_key(), false);
    rig.refresh();
    assert!(keeps(&rig.tree, &file_key(2, "x")), "a closed repo cannot tell");
}

#[test]
fn a_reply_never_shows_what_it_holds() {
    let replies = [
        commit_reply(1, detail(&["secret.rs"], None)),
        files_reply(1, &["secret.rs"], None),
        comments(1, &["SECRET"], None),
        failed_history(BrowseErrorKind::Other, "SECRET"),
    ];
    for reply in replies {
        let shown = format!("{reply:?}").to_lowercase();
        assert!(shown.starts_with("reply::") && !shown.contains("secret"), "{shown}");
    }
}

/// Answers by what is asked, and gives up after a few calls so that nothing loops.
#[derive(Default)]
struct Mock(Mutex<Vec<String>>);

impl GhRunner for Mock {
    fn run<'a>(
        &'a self,
        args: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
        Box::pin(async move {
            let asked: Vec<&str> =
                args.iter().map(String::as_str).filter(|a| !a.starts_with("query=")).collect();
            let asked = asked.join(" ");
            let mut calls = self.0.lock().expect("calls");
            calls.push(asked.clone());
            assert!(calls.len() <= 8, "asked too often");
            let empty = r#"{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]}"#;
            let query = args.iter().find(|a| a.starts_with("query=")).map_or("", |q| q.as_str());
            Ok(if asked.starts_with("api user/repos") {
                "[]".into()
            } else if asked.starts_with("api repos/") {
                r#"{"html_url":"u","parents":[],"files":[]}"#.into()
            } else if query.contains("history(") {
                r#"{"data":{"repository":{"defaultBranchRef":null}}}"#.into()
            } else if query.contains("associatedPullRequests") {
                let object =
                    format!(r#"{{"associatedPullRequests":{empty},"comments":{empty}}}"#);
                format!(r#"{{"data":{{"repository":{{"object":{object}}}}}}}"#)
            } else {
                let pull = format!(r#"{{"timelineItems":{empty}}}"#);
                format!(r#"{{"data":{{"repository":{{"pullRequest":{pull}}}}}}}"#)
            })
        })
    }
}

#[tokio::test]
async fn run_maps_each_request_to_its_call() {
    let mock = Arc::new(Mock::default());
    let gh = GhService::with_runner(mock.clone());
    let cursor = || Some("cur".to_string());
    let oid = sha(1).as_str().to_string();

    let reply = run(&gh, Request::Repos).await;
    assert!(matches!(reply, Reply::Repos(Ok(_))), "{reply:?}");
    let reply = run(&gh, Request::History(repo("a"), None)).await;
    assert!(matches!(reply, Reply::History(_, true, Ok(_))), "{reply:?}");
    let reply = run(&gh, Request::History(repo("a"), cursor())).await;
    assert!(matches!(reply, Reply::History(_, false, Ok(_))), "{reply:?}");
    let reply = run(&gh, Request::Files(repo("a"), sha(1), 4)).await;
    assert!(matches!(reply, Reply::Files(_, _, Ok(_))), "{reply:?}");
    let reply = run(&gh, Request::Comments(pr_key(1), cursor())).await;
    assert!(matches!(reply, Reply::Comments(_, false, Ok(_))), "{reply:?}");
    let reply = run(&gh, Request::Comments(repo_key(), None)).await;
    assert!(matches!(reply, Reply::Comments(_, true, Err(_))), "{reply:?}");

    let calls = mock.0.lock().expect("calls").clone();
    assert_eq!(calls.len(), 5, "{calls:?}");
    assert!(calls[0].starts_with("api user/repos?"), "{}", calls[0]);
    assert!(calls[1].ends_with("name=a") && !calls[1].contains("cursor="), "{}", calls[1]);
    assert!(calls[2].ends_with("cursor=cur"), "{}", calls[2]);
    assert!(calls[3].starts_with(&format!("api repos/me/a/commits/{oid}?")), "{}", calls[3]);
    assert!(calls[3].ends_with("page=4"), "{}", calls[3]);
    assert!(calls[4].contains("number=7") && calls[4].ends_with("cursor=cur"), "{}", calls[4]);

    // A commit is two calls at once.
    let reply = run(&gh, Request::Commit(repo("a"), sha(1))).await;
    assert!(matches!(&reply, Reply::Commit(_, _, Ok(d)) if d.gaps.is_empty()), "{reply:?}");
    let calls = mock.0.lock().expect("calls").clone();
    assert_eq!(calls.len(), 7, "{calls:?}");
    assert!(calls[5..].iter().any(|c| c.contains(&format!("oid={oid}"))));
}

/// What a card would show, in one line.
fn shown(rig: &Rig, key: &Key) -> String {
    match rig.loader.prose(key) {
        None => "none".into(),
        Some(Prose::Loading) => "loading".into(),
        Some(Prose::Gone) => "gone".into(),
        Some(Prose::Failed(message)) => format!("failed: {message}"),
        Some(Prose::Text { title, body, url }) => format!("{title} | {body} | {url}"),
    }
}

fn text(id: &str) -> String {
    format!("Bình luận của you | body {id} | url {id}")
}

/// Commit 1 open, and its PR open with two pages of comments, "1" and "2"; there are more.
fn two_pages() -> Rig {
    let mut rig = Rig::with_commits(&[1]);
    rig.expand(&commit_key(1), commit_reply(1, detail(&["x"], None)));
    rig.expand(&pr_key(1), comments(1, &["1"], Some("p1")));
    let tickets = rig.open(&more(pr_key(1)));
    rig.answer(&tickets, comments(1, &["2"], Some("p2")));
    rig
}

fn need(rig: &mut Rig, key: &Key) -> Vec<Ticket> {
    rig.loader.need(key, &mut rig.tree)
}

/// Refreshes with the PR closed and answers what a reload asks.
fn refresh_closed(rig: &mut Rig) {
    rig.tree.set_open(&pr_key(1), false);
    let tickets = rig.refresh();
    assert_eq!(tickets.len(), 2, "{tickets:?}");
    rig.answer(&tickets[0..1], repos(&["a"]));
    rig.answer(&tickets[1..], history(&[1], None));
    assert_eq!(rig.branch(&pr_key(1)), Branch::NotLoaded);
}

#[test]
fn a_card_gets_the_whole_text_of_a_pr_and_of_both_kinds_of_comment() {
    let mut rig = Rig::with_commits(&[1]);
    let mut full = detail(&["x"], None);
    full.prs[0].title = "Fix\u{202e}\nit".into();
    full.prs[0].body = "why\r\n\tbecause\u{202e}\u{7}".into();
    full.prs[0].url = "pr url".into();
    full.comments = vec![CommentEntry {
        id: "k".into(),
        author: "me".into(),
        body: "line\n\nline".into(),
        at: Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap(),
        url: "k url".into(),
    }];
    rig.expand(&commit_key(1), commit_reply(1, full));
    assert_eq!(shown(&rig, &pr_key(1)), "#7 Fix\u{fffd} it | why\n    because\u{fffd}\u{fffd} | pr url");
    let note = Key::Comment(repo("a"), sha(1), None, "k".into());
    assert_eq!(shown(&rig, &note), "Bình luận của me | line\n\nline | k url");

    let tickets = rig.open(&pr_key(1));
    assert_eq!(shown(&rig, &comment_key(1, "1")), "loading");
    rig.answer(&tickets, comments(1, &["1"], None));
    assert_eq!(shown(&rig, &comment_key(1, "1")), text("1"));

    assert_eq!(shown(&rig, &file_key(1, "x")), "none");
    assert_eq!(shown(&rig, &commit_key(1)), "none");
    let absent = Key::Comment(repo("a"), sha(1), None, "z".into());
    assert_eq!(shown(&rig, &absent), "gone", "the commit's comments are complete");
}

#[test]
fn a_pr_whose_query_failed_says_why() {
    let mut rig = Rig::with_commits(&[1]);
    let mut broken = detail(&["x"], None);
    broken.prs.clear();
    broken.gaps = vec![Gap::Extras(error(BrowseErrorKind::Timeout, "Hết giờ"))];
    rig.expand(&commit_key(1), commit_reply(1, broken));
    assert_eq!(shown(&rig, &pr_key(1)), "failed: Hết giờ");
}

#[test]
fn bodies_go_with_their_pages_or_their_node_unless_held() {
    // A closed PR loses its node.
    let mut rig = two_pages();
    rig.loader.hold(&[comment_key(1, "2")]);
    refresh_closed(&mut rig);
    assert_eq!(shown(&rig, &comment_key(1, "1")), "none");
    assert_eq!(shown(&rig, &comment_key(1, "2")), text("2"));
    assert!(keeps(&rig.tree, &comment_key(1, "2")));
    assert!(need(&mut rig, &comment_key(1, "2")).is_empty(), "the body is here");
    rig.loader.hold(&[]);
    assert_eq!(shown(&rig, &comment_key(1, "2")), "none", "let go");

    // An open PR's pages are replaced.
    let mut rig = two_pages();
    let tickets = rig.refresh();
    let pr: Vec<Ticket> =
        tickets.into_iter().filter(|t| matches!(t.request, Request::Comments(..))).collect();
    let next = rig.answer(&pr, comments(1, &["3"], Some("p1")));
    assert_eq!(shown(&rig, &comment_key(1, "1")), "loading");
    rig.answer(&next, comments(1, &["4"], None));
    assert_eq!(shown(&rig, &comment_key(1, "3")), text("3"));
    assert_eq!(shown(&rig, &comment_key(1, "1")), "none");
}

#[test]
fn a_missing_body_is_asked_for_with_no_more_pages_than_there_were() {
    for repo_closed in [false, true] {
        let mut rig = two_pages();
        if repo_closed {
            rig.tree.set_open(&repo_key(), false);
            let tickets = rig.refresh();
            rig.answer(&tickets, repos(&["a"]));
            assert!(!rig.has(&pr_key(1)));
        } else {
            refresh_closed(&mut rig);
        }
        let key = comment_key(1, "2");
        assert_eq!(shown(&rig, &key), "none");
        let tickets = need(&mut rig, &key);
        assert_eq!(requests(&tickets), [Request::Comments(pr_key(1), None)]);
        assert_eq!(shown(&rig, &key), "loading");
        assert!(need(&mut rig, &key).is_empty(), "in flight");
        let next = rig.answer(&tickets, comments(1, &["1"], Some("p1")));
        assert_eq!(requests(&next), [Request::Comments(pr_key(1), Some("p1".into()))]);
        assert!(rig.answer(&next, comments(1, &["2"], Some("p2"))).is_empty(), "two pages");
        assert_eq!(shown(&rig, &key), text("2"), "repo closed: {repo_closed}");
    }
}

#[test]
fn a_comment_github_no_longer_has_is_said_to_be_gone() {
    // Not in the pages there were, though GitHub has more.
    let mut rig = two_pages();
    refresh_closed(&mut rig);
    let key = comment_key(1, "2");
    let tickets = need(&mut rig, &key);
    let next = rig.answer(&tickets, comments(1, &["1"], Some("p1")));
    rig.answer(&next, comments(1, &["3"], Some("p2")));
    assert_eq!(shown(&rig, &key), "gone");
    assert!(need(&mut rig, &key).is_empty());
    rig.loader.hold(std::slice::from_ref(&key));
    assert_eq!(shown(&rig, &key), "gone");

    // A held one that a reload no longer brings, on a PR with fewer pages now.
    let mut rig = two_pages();
    rig.loader.hold(std::slice::from_ref(&key));
    let tickets = rig.refresh();
    let pr: Vec<Ticket> =
        tickets.into_iter().filter(|t| matches!(t.request, Request::Comments(..))).collect();
    let next = rig.answer(&pr, comments(1, &["1"], Some("p1")));
    assert_eq!(shown(&rig, &key), text("2"), "still to come");
    rig.answer(&next, comments(1, &[], None));
    assert_eq!(shown(&rig, &key), "gone");
}

#[test]
fn a_first_page_loaded_again_by_hand_does_not_lose_a_held_comment() {
    let mut rig = two_pages();
    let key = comment_key(1, "2");
    rig.loader.hold(std::slice::from_ref(&key));
    refresh_closed(&mut rig);
    // Opening the PR loads page 1 alone, which says nothing about page 2.
    rig.expand(&pr_key(1), comments(1, &["1"], Some("p1")));
    assert_eq!(shown(&rig, &key), text("2"));
}

#[test]
fn a_failed_search_for_a_body_says_why_and_can_be_tried_again() {
    let mut rig = two_pages();
    refresh_closed(&mut rig);
    let key = comment_key(1, "2");
    let tickets = need(&mut rig, &key);
    let lost = Err(error(BrowseErrorKind::Other, "Mạng lỗi"));
    rig.answer(&tickets, Reply::Comments(pr_key(1), true, lost));
    assert_eq!(shown(&rig, &key), "failed: Mạng lỗi");
    assert_eq!(requests(&need(&mut rig, &key)), [Request::Comments(pr_key(1), None)]);
    assert_eq!(shown(&rig, &key), "loading");
}

#[test]
fn a_refresh_asks_again_for_a_body_that_was_on_its_way() {
    let mut rig = two_pages();
    refresh_closed(&mut rig);
    let key = comment_key(1, "2");
    let old = need(&mut rig, &key);
    rig.loader.hold(std::slice::from_ref(&key));
    let tickets = rig.refresh();
    assert!(requests(&tickets).contains(&Request::Comments(pr_key(1), None)));
    assert_eq!(rig.receive(&old[0], comments(1, &["2"], None)), Received::Stale);
    assert_eq!(shown(&rig, &key), "loading");
}

#[test]
fn another_account_sees_none_of_the_text() {
    let mut rig = two_pages();
    let keys = [comment_key(1, "1"), pr_key(1)];
    rig.loader.hold(&keys);
    assert!(keys.iter().all(|key| shown(&rig, key) != "none"));
    rig.loader.set_account(Some("other"), &mut rig.tree);
    for key in &keys {
        assert_eq!(shown(&rig, key), "none");
    }
}

#[test]
fn the_extras_retry_reads_loading_while_it_is_in_flight() {
    let mut rig = Rig::with_commits(&[1]);
    let mut broken = detail(&["x"], None);
    broken.gaps = vec![Gap::Extras(error(BrowseErrorKind::Timeout, "Hết giờ"))];
    rig.expand(&commit_key(1), commit_reply(1, broken));
    let retry = Key::Note(Box::new(commit_key(1)), Note::Extras);
    let title = |rig: &Rig| rig.tree.get(&retry).expect("note").title.clone();

    let revision = rig.tree.revision();
    let tickets = rig.open(&retry);
    assert_eq!(title(&rig), "Đang tải…");
    assert!(rig.tree.revision() > revision);
    assert!(rig.open(&retry).is_empty());
    let lost = Err(error(BrowseErrorKind::Other, "no"));
    rig.answer(&tickets, Reply::Commit(repo("a"), sha(1), lost));
    assert_eq!(title(&rig), "Thử lại");
}
