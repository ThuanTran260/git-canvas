//! What Explore asks GitHub for, and what it does with the answers.
//!
//! Plain state: the app runs each `Ticket` with `run` and hands the reply to `Loader::receive`.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use chrono::FixedOffset;
use git_canvas_core::browse::cache::DetailCache;
use git_canvas_core::browse::{
    BrowseError, BrowseErrorKind, CommentPage, CommitDetail, FileDiff, Gap, History, RepoEntry,
    RepoId, Sha, MAX_FILE_PAGE,
};
use git_canvas_core::gh_cli::GhService;

use super::key::{Key, Note};
use super::tree::{Branch, Kind, Tree};

mod prose;
use prose::Bodies;
// Unused until Task 11 wires the app, like the rest of Explore.
#[allow(unused_imports)]
pub use prose::Prose;

/// Empty comment pages followed without being asked, in a row.
const EMPTY_PAGES: u8 = 5;
/// Details the cache refuses (too large, or without their extras) that are still kept.
const SPARE: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Repos,
    History(RepoId, Option<String>),
    Commit(RepoId, Sha),
    Files(RepoId, Sha, u32),
    Comments(Key, Option<String>),
}

impl Request {
    /// The node whose children the answer holds.
    fn branch(&self) -> Key {
        match self {
            Request::Repos => Key::Root,
            Request::History(repo, _) => Key::Repo(repo.clone()),
            Request::Commit(repo, sha) | Request::Files(repo, sha, _) => {
                Key::Commit(repo.clone(), sha.clone())
            }
            Request::Comments(pr, _) => pr.clone(),
        }
    }
}

/// The answer to a `Request`. The `bool` says that it is a first page.
#[derive(Clone)]
pub enum Reply {
    Repos(Result<Vec<RepoEntry>, BrowseError>),
    History(RepoId, bool, Result<History, BrowseError>),
    Commit(RepoId, Sha, Result<Arc<CommitDetail>, BrowseError>),
    Files(RepoId, Sha, Result<(Vec<Arc<FileDiff>>, Option<u32>), BrowseError>),
    Comments(Key, bool, Result<CommentPage, BrowseError>),
}

/// Only the kind: replies hold private code and text, which must never reach a log.
impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self {
            Reply::Repos(_) => "Repos",
            Reply::History(..) => "History",
            Reply::Commit(..) => "Commit",
            Reply::Files(..) => "Files",
            Reply::Comments(..) => "Comments",
        };
        write!(f, "Reply::{kind}(..)")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ticket {
    pub id: u64,
    pub request: Request,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Received {
    /// `more` is to be run. `reloaded` is said once, when a `refresh` has brought back every
    /// listing: only then may cards be pruned, with `keeps`.
    Applied { more: Vec<Ticket>, reloaded: bool },
    Stale,
}

struct Pending {
    request: Request,
    /// The answer replaces what is there; kept while empty pages are followed.
    first: bool,
    /// Empty comment pages followed so far.
    empty: u8,
}

type CommitId = (RepoId, Sha);

pub struct Loader {
    account: Option<String>,
    /// Ticket numbers are never used twice, so a reply that is not pending is out of date.
    last_ticket: u64,
    pending: HashMap<u64, Pending>,
    /// The request a failed branch asks again, and the message it shows.
    failed: HashMap<Key, (Request, String)>,
    /// The request for the next page of a branch.
    next: HashMap<Key, Request>,
    /// Pages of a branch that have been loaded.
    pages: HashMap<Key, u32>,
    /// Pages a branch is to have again; followed without being asked.
    target: HashMap<Key, u32>,
    /// What a first page of history took away, and whether it was open. Brought back when the
    /// repository has its pages again; in key order, so commits come before their PRs.
    lost: BTreeMap<Key, bool>,
    /// Listings a `refresh` still waits for.
    reload: Option<HashSet<Key>>,
    cache: RefCell<DetailCache>,
    spare: VecDeque<(CommitId, Arc<CommitDetail>)>,
    /// The details of the commits with a chosen file.
    held: HashMap<CommitId, Option<Arc<CommitDetail>>>,
    /// The text of pull request comments.
    bodies: Bodies,
}

impl Loader {
    pub fn new() -> Self {
        Self {
            account: None,
            last_ticket: 0,
            pending: HashMap::new(),
            failed: HashMap::new(),
            next: HashMap::new(),
            pages: HashMap::new(),
            target: HashMap::new(),
            lost: BTreeMap::new(),
            reload: None,
            cache: RefCell::new(DetailCache::new(DetailCache::LIMIT)),
            spare: VecDeque::new(),
            held: HashMap::new(),
            bodies: Bodies::default(),
        }
    }

    /// A new account empties the tree and asks for its repositories.
    pub fn set_account(&mut self, login: Option<&str>, tree: &mut Tree) -> Vec<Ticket> {
        if self.account.as_deref() == login {
            return Vec::new();
        }
        let last_ticket = self.last_ticket;
        let mut cache = std::mem::replace(self, Self::new()).cache.into_inner();
        cache.set_account(login);
        self.cache = RefCell::new(cache);
        self.last_ticket = last_ticket;
        self.account = login.map(str::to_owned);
        // Emptied in place: a new tree would start its revision again.
        tree.set_repos(Vec::new());
        tree.set_branch(&Key::Root, Branch::NotLoaded);
        let mut out = Vec::new();
        if login.is_some() {
            self.issue(Request::Repos, tree, &mut out);
        }
        out
    }

    /// Loads the node, loads its next page or tries again; nothing while that is in flight.
    pub fn open(&mut self, key: &Key, tree: &mut Tree) -> Vec<Ticket> {
        let mut out = Vec::new();
        self.start(key, tree, &mut out);
        out
    }

    /// Asks again for what the card of a chosen item lacks: the detail of its commit, or the
    /// comments of its pull request. For when an item is chosen or shown anew, not for every
    /// frame: it asks again after a failure too.
    pub fn need(&mut self, key: &Key, tree: &mut Tree) -> Vec<Ticket> {
        let mut out = Vec::new();
        if let Key::Comment(repo, sha, Some(number), _) = key {
            let pr = Key::Pr(repo.clone(), sha.clone(), *number);
            self.need_comment(key, &pr, tree, &mut out);
        } else if let Some(Key::Commit(repo, sha)) = key.commit() {
            let branch = Key::Commit(repo.clone(), sha.clone());
            if self.detail(&repo, &sha).is_none() && !self.in_flight(&branch) {
                self.issue(Request::Commit(repo, sha), tree, &mut out);
            }
        }
        out
    }

    /// Loads the repositories and every open branch again, as many pages as there were;
    /// closed ones are forgotten. Commits never change, so their details stay.
    pub fn refresh(&mut self, tree: &mut Tree) -> Vec<Ticket> {
        let mut out = Vec::new();
        if self.account.is_none() {
            return out;
        }
        self.pending.clear();
        self.failed.clear();
        let mut reload = HashSet::from([Key::Root]);
        self.issue(Request::Repos, tree, &mut out);
        // Keys, not indices: the tree changes underneath.
        let nodes: Vec<(Key, Kind)> =
            tree.nodes().iter().map(|node| (node.key.clone(), node.kind)).collect();
        for (key, kind) in nodes {
            let Some(node) = tree.get(&key) else { continue };
            let (open, branch) = (node.open, node.branch.clone());
            match (kind, &key) {
                (Kind::Repo, Key::Repo(repo)) => {
                    if open && branch != Branch::NotLoaded {
                        self.raise_target(&key);
                        reload.insert(key.clone());
                        self.issue(Request::History(repo.clone(), None), tree, &mut out);
                    } else if open {
                        reload.insert(key.clone());
                        self.start(&key, tree, &mut out);
                    } else {
                        self.forget(&key);
                        tree.set_branch(&key, Branch::NotLoaded);
                    }
                }
                (Kind::Commit, _) => {
                    // Its request is gone, so it starts over.
                    if matches!(branch, Branch::Loading | Branch::Failed(_)) {
                        tree.set_branch(&key, Branch::NotLoaded);
                        self.restore_commit(&key, open, tree, &mut out);
                    }
                }
                (Kind::Pr, Key::Pr(..)) => {
                    if open && branch != Branch::NotLoaded {
                        self.raise_target(&key);
                        let request = Request::Comments(key.clone(), None);
                        self.issue(request, tree, &mut out);
                    } else if !open {
                        self.forget(&key);
                        tree.set_branch(&key, Branch::NotLoaded);
                    }
                }
                _ => {}
            }
        }
        self.reload = Some(reload);
        // The searches for bodies went with the other requests.
        for pr in self.bodies.wanted() {
            if !self.in_flight(&pr) {
                self.search(pr, tree, &mut out);
            }
        }
        self.sweep(tree);
        out
    }

    /// Puts an answer in the tree. `offset` is the local time zone.
    pub fn receive(
        &mut self,
        ticket: u64,
        reply: Reply,
        offset: FixedOffset,
        tree: &mut Tree,
    ) -> Received {
        let Some(pending) = self.pending.remove(&ticket) else { return Received::Stale };
        let branch = pending.request.branch();
        // A commit's details are worth keeping even when its node is gone.
        // So are the comments a card waits for.
        let kept = matches!(pending.request, Request::Commit(..) | Request::Files(..))
            || self.bodies.wants(&branch);
        if !kept && tree.find(&branch).is_none() {
            return Received::Stale;
        }
        let waiting = self.reload.is_some();
        let mut out = Vec::new();
        // A later page for a node that a reload took away and listed again would stand there
        // alone, so the node is loaded from its start instead.
        let later = matches!(pending.request, Request::Files(..))
            || (!pending.first && matches!(pending.request, Request::Comments(..)));
        if later && tree.get(&branch).is_some_and(|node| node.branch == Branch::NotLoaded) {
            self.raise_target(&branch);
            self.start(&branch, tree, &mut out);
            return Received::Applied { more: out, reloaded: false };
        }
        let applied = match (&pending.request, reply) {
            (Request::Repos, Reply::Repos(result)) => result.map(|repos| {
                tree.set_repos(repos);
                if let Some(reload) = &mut self.reload {
                    reload.retain(|key| *key != Key::Root && tree.find(key).is_some());
                }
            }),
            (Request::History(repo, _), Reply::History(_, _, result)) => result.map(|page| {
                self.add_history(repo, page, pending.first, offset, tree, &mut out);
            }),
            (Request::Commit(repo, sha), Reply::Commit(_, _, result)) => result.map(|detail| {
                self.add_detail(repo, sha, detail, tree, &mut out);
            }),
            (Request::Files(_, _, number), Reply::Files(repo, sha, result)) => {
                result.map(|page| self.add_files((repo, sha), *number, page, tree, &mut out))
            }
            (Request::Comments(pr, _), Reply::Comments(_, _, result)) => result.map(|page| {
                self.add_comments(pr, page, &pending, tree, &mut out);
            }),
            // `run` never answers one request with another's reply.
            _ => return Received::Stale,
        };
        if let Err(error) = applied {
            if matches!(pending.request, Request::Commit(..)) {
                tree.set_extras_loading(&branch, false);
            }
            let retry = match pending.request {
                // Nothing has replaced the old comments yet, so it starts over.
                Request::Comments(pr, Some(_)) if pending.first => Request::Comments(pr, None),
                request => request,
            };
            let message = message(error, offset);
            self.failed.insert(branch.clone(), (retry, message.clone()));
            tree.set_branch(&branch, Branch::Failed(message));
        }
        self.sweep(tree);
        let reloaded = waiting && self.reload.as_ref().is_some_and(HashSet::is_empty);
        if reloaded {
            self.reload = None;
        }
        Received::Applied { more: out, reloaded }
    }

    /// The commit's details with every page of files loaded so far.
    pub fn detail(&self, repo: &RepoId, sha: &Sha) -> Option<Arc<CommitDetail>> {
        let id = (repo.clone(), sha.clone());
        if let Some(Some(detail)) = self.held.get(&id) {
            return Some(detail.clone());
        }
        if let Some((_, detail)) = self.spare.iter().find(|(spare, _)| *spare == id) {
            return Some(detail.clone());
        }
        self.cache.borrow_mut().get(repo, sha)
    }

    fn in_flight(&self, branch: &Key) -> bool {
        self.pending.values().any(|pending| pending.request.branch() == *branch)
    }

    fn issue(&mut self, request: Request, tree: &mut Tree, out: &mut Vec<Ticket>) {
        let first = matches!(request, Request::History(_, None) | Request::Comments(_, None));
        self.send(Pending { request, first, empty: 0 }, tree, out);
    }

    fn send(&mut self, pending: Pending, tree: &mut Tree, out: &mut Vec<Ticket>) {
        let branch = pending.request.branch();
        self.failed.remove(&branch);
        tree.set_branch(&branch, Branch::Loading);
        if matches!(pending.request, Request::Commit(..)) {
            tree.set_extras_loading(&branch, true);
        }
        self.last_ticket += 1;
        out.push(Ticket { id: self.last_ticket, request: pending.request.clone() });
        self.pending.insert(self.last_ticket, pending);
    }

    fn start(&mut self, key: &Key, tree: &mut Tree, out: &mut Vec<Ticket>) {
        let (branch, request) = match key {
            Key::More(parent) => ((**parent).clone(), self.next.get(parent).cloned()),
            Key::Failed(parent) => {
                ((**parent).clone(), self.failed.get(parent).map(|(request, _)| request.clone()))
            }
            Key::Note(parent, Note::Extras) => match &**parent {
                Key::Commit(repo, sha) => {
                    let request = Request::Commit(repo.clone(), sha.clone());
                    ((**parent).clone(), Some(request))
                }
                _ => return,
            },
            _ => {
                let Some(node) = tree.get(key) else { return };
                if !matches!(node.branch, Branch::NotLoaded | Branch::Failed(_))
                    || self.in_flight(key)
                {
                    return;
                }
                if let Some((request, _)) = self.failed.get(key) {
                    (key.clone(), Some(request.clone()))
                } else {
                    let request = match key {
                        Key::Root => Some(Request::Repos),
                        Key::Repo(repo) => Some(Request::History(repo.clone(), None)),
                        Key::Pr(..) => Some(Request::Comments(key.clone(), None)),
                        Key::Commit(repo, sha) => match self.detail(repo, sha) {
                            Some(detail) if !without_extras(&detail) => {
                                self.show_detail(repo, sha, &detail, tree);
                                self.advance(key, tree, out);
                                None
                            }
                            _ => Some(Request::Commit(repo.clone(), sha.clone())),
                        },
                        _ => None,
                    };
                    (key.clone(), request)
                }
            }
        };
        if let Some(request) = request.filter(|_| !self.in_flight(&branch)) {
            self.issue(request, tree, out);
        }
    }

    /// Asks for the next page by itself while the branch had more of them; `false` when it
    /// has what it should.
    fn advance(&mut self, branch: &Key, tree: &mut Tree, out: &mut Vec<Ticket>) -> bool {
        let short = self.pages.get(branch) < self.target.get(branch);
        match self.next.get(branch).filter(|_| short) {
            Some(request) => {
                if !self.in_flight(branch) {
                    self.issue(request.clone(), tree, out);
                }
                true
            }
            None => {
                self.target.remove(branch);
                false
            }
        }
    }

    fn raise_target(&mut self, branch: &Key) {
        let loaded = self.pages.get(branch).copied().unwrap_or(1);
        let target = self.target.entry(branch.clone()).or_insert(loaded);
        *target = loaded.max(*target);
    }

    fn set_next(&mut self, branch: Key, request: Option<Request>) {
        match request {
            Some(request) => self.next.insert(branch, request),
            None => self.next.remove(&branch),
        };
    }

    /// Forgets how far a repository or a PR was loaded.
    fn forget(&mut self, key: &Key) {
        let under = |other: &Key| match key {
            Key::Repo(repo) => other.repo() == Some(repo) && !matches!(other, Key::Commit(..)),
            _ => other == key,
        };
        self.next.retain(|other, _| !under(other));
        self.pages.retain(|other, _| !under(other));
        self.target.retain(|other, _| !under(other));
        self.lost.retain(|other, _| !under(other));
    }

    fn add_history(
        &mut self,
        repo: &RepoId,
        page: History,
        first: bool,
        offset: FixedOffset,
        tree: &mut Tree,
        out: &mut Vec<Ticket>,
    ) {
        let branch = Key::Repo(repo.clone());
        let next = page.next.clone().map(|cursor| Request::History(repo.clone(), Some(cursor)));
        self.set_next(branch.clone(), next);
        let pages = self.pages.entry(branch.clone()).or_default();
        *pages = if first { 1 } else { *pages + 1 };
        let shown: Vec<(Key, bool)> = tree
            .nodes()
            .iter()
            .filter(|node| node.key.repo() == Some(repo))
            .filter(|node| match node.kind {
                Kind::Day => node.open,
                Kind::Commit | Kind::Pr => node.open || node.branch != Branch::NotLoaded,
                _ => false,
            })
            .map(|node| (node.key.clone(), node.open))
            .collect();
        tree.add_history(repo, page, first, offset);
        self.lost.extend(shown.into_iter().filter(|(key, _)| tree.find(key).is_none()));
        if !self.advance(&branch, tree, out) {
            if let Some(reload) = &mut self.reload {
                reload.remove(&branch);
            }
            self.restore(tree, out);
        }
    }

    /// Brings back what a reload took away, in the repositories that have all their pages.
    fn restore(&mut self, tree: &mut Tree, out: &mut Vec<Ticket>) {
        let lost: Vec<(Key, bool)> =
            self.lost.iter().map(|(key, open)| (key.clone(), *open)).collect();
        for (key, open) in lost {
            let loading = key.repo().is_some_and(|repo| {
                self.target.contains_key(&Key::Repo(repo.clone()))
            });
            if loading || tree.find(&key).is_none() {
                continue;
            }
            self.lost.remove(&key);
            tree.set_open(&key, open);
            match key {
                Key::Commit(..) => self.restore_commit(&key, open, tree, out),
                Key::Pr(..) if open => self.start(&key, tree, out),
                _ => {}
            }
        }
    }

    /// An open commit is loaded again; a closed one only from what is still at hand.
    fn restore_commit(&mut self, key: &Key, open: bool, tree: &mut Tree, out: &mut Vec<Ticket>) {
        let Key::Commit(repo, sha) = key else { return };
        if open || self.detail(repo, sha).is_some_and(|detail| !without_extras(&detail)) {
            self.start(key, tree, out);
        }
    }

    fn add_detail(
        &mut self,
        repo: &RepoId,
        sha: &Sha,
        detail: Arc<CommitDetail>,
        tree: &mut Tree,
        out: &mut Vec<Ticket>,
    ) {
        let branch = Key::Commit(repo.clone(), sha.clone());
        let loaded = self.pages.get(&branch).copied().unwrap_or(1);
        let detail = match self.detail(repo, sha) {
            // A commit never changes, so the later pages already here are still good.
            Some(old) if loaded > 1 => {
                let mut detail = (*detail).clone();
                append(&mut detail.files, &old.files);
                detail.next_files = old.next_files;
                Arc::new(detail)
            }
            _ => {
                if loaded > 1 {
                    let target = self.target.entry(branch.clone()).or_default();
                    *target = loaded.max(*target);
                }
                self.pages.insert(branch.clone(), 1);
                detail
            }
        };
        self.store(repo, sha, detail.clone());
        self.show_detail(repo, sha, &detail, tree);
        self.advance(&branch, tree, out);
        self.restore(tree, out);
    }

    fn show_detail(&mut self, repo: &RepoId, sha: &Sha, detail: &CommitDetail, tree: &mut Tree) {
        let branch = Key::Commit(repo.clone(), sha.clone());
        tree.set_detail(repo, sha, detail);
        if *self.pages.entry(branch.clone()).or_insert(1) >= MAX_FILE_PAGE {
            tree.add_file_limit(repo, sha);
        }
        let next = detail.next_files.map(|page| Request::Files(repo.clone(), sha.clone(), page));
        self.set_next(branch, next);
    }

    fn add_files(
        &mut self,
        (repo, sha): CommitId,
        number: u32,
        (files, next): (Vec<Arc<FileDiff>>, Option<u32>),
        tree: &mut Tree,
        out: &mut Vec<Ticket>,
    ) {
        let (repo, sha) = (&repo, &sha);
        let branch = Key::Commit(repo.clone(), sha.clone());
        self.pages.insert(branch.clone(), number);
        self.set_next(branch.clone(), next.map(|page| Request::Files(repo.clone(), sha.clone(), page)));
        tree.add_files(repo, sha, &files, next.is_some());
        if number >= MAX_FILE_PAGE {
            tree.add_file_limit(repo, sha);
        }
        if let Some(old) = self.detail(repo, sha) {
            let mut detail = (*old).clone();
            append(&mut detail.files, &files);
            detail.next_files = next;
            self.store(repo, sha, Arc::new(detail));
        }
        self.advance(&branch, tree, out);
    }

    /// Keeps a commit's details where `detail` finds them.
    fn store(&mut self, repo: &RepoId, sha: &Sha, detail: Arc<CommitDetail>) {
        let id = (repo.clone(), sha.clone());
        self.spare.retain(|(spare, _)| *spare != id);
        if let Some(held) = self.held.get_mut(&id) {
            *held = Some(detail.clone());
        }
        let cache = self.cache.get_mut();
        cache.insert(repo.clone(), sha.clone(), detail.clone());
        if cache.get(repo, sha).is_none() {
            self.spare.push_front((id, detail));
            self.spare.truncate(SPARE);
        }
    }

    fn add_comments(
        &mut self,
        pr: &Key,
        page: CommentPage,
        pending: &Pending,
        tree: &mut Tree,
        out: &mut Vec<Ticket>,
    ) {
        let next = page.next.clone().map(|cursor| Request::Comments(pr.clone(), Some(cursor)));
        self.set_next(pr.clone(), next.clone());
        let from_start = matches!(pending.request, Request::Comments(_, None));
        let pages = self.pages.entry(pr.clone()).or_default();
        *pages = if from_start { 1 } else { *pages + 1 };
        let pages = *pages;
        let last = next.is_none();
        self.bodies.add_page(pr, from_start, pages, &page.comments);
        match next {
            Some(request) if page.comments.is_empty() && pending.empty < EMPTY_PAGES => {
                let pending =
                    Pending { request, first: pending.first, empty: pending.empty + 1 };
                self.send(pending, tree, out);
            }
            _ => {
                tree.add_comments(pr, &page, pending.first);
                // As far as there ever was: what is not here by now is not there any more.
                if !self.advance(pr, tree, out) && (last || pages >= self.bodies.depth(pr)) {
                    self.bodies.close(pr);
                }
            }
        }
    }
}

/// Whether a card may stay after a reload: its commit is still listed, or its repository is
/// still there but not loaded far enough to say.
pub fn keeps(tree: &Tree, key: &Key) -> bool {
    let Some(repo) = key.repo().and_then(|repo| tree.get(&Key::Repo(repo.clone()))) else {
        return false;
    };
    !matches!(repo.branch, Branch::Loaded | Branch::Empty)
        || key.commit().is_some_and(|commit| tree.find(&commit).is_some())
}

/// Asks GitHub for what a request says.
pub async fn run(gh: &GhService, request: Request) -> Reply {
    match request {
        Request::Repos => Reply::Repos(gh.browse_repos().await),
        Request::History(repo, after) => {
            let page = gh.browse_history(&repo, after.as_deref()).await;
            Reply::History(repo, after.is_none(), page)
        }
        Request::Commit(repo, sha) => {
            let detail = gh.browse_commit(&repo, &sha).await.map(Arc::new);
            Reply::Commit(repo, sha, detail)
        }
        Request::Files(repo, sha, page) => {
            let files = gh.browse_more_files(&repo, &sha, page).await;
            Reply::Files(repo, sha, files)
        }
        Request::Comments(key, after) => {
            let page = match &key {
                Key::Pr(repo, _, number) => {
                    gh.browse_pr_comments(repo, *number, after.as_deref()).await
                }
                // The loader asks for the comments of pull requests only.
                _ => Err(BrowseError {
                    kind: BrowseErrorKind::NotFound,
                    message: "Không tìm thấy trên GitHub.".into(),
                }),
            };
            Reply::Comments(key, after.is_none(), page)
        }
    }
}

fn without_extras(detail: &CommitDetail) -> bool {
    detail.gaps.iter().any(|gap| matches!(gap, Gap::Extras(_)))
}

/// Adds the files that are not there yet.
fn append(files: &mut Vec<Arc<FileDiff>>, more: &[Arc<FileDiff>]) {
    let have: HashSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
    let new: Vec<Arc<FileDiff>> =
        more.iter().filter(|file| !have.contains(file.path.as_str())).cloned().collect();
    files.extend(new);
}

/// The message of a failed branch.
fn message(error: BrowseError, offset: FixedOffset) -> String {
    match error.kind {
        BrowseErrorKind::RateLimited { reset: Some(reset) } => {
            format!("GitHub tạm giới hạn đến {}", reset.with_timezone(&offset).format("%H:%M"))
        }
        _ => error.message,
    }
}

#[cfg(test)]
#[path = "load_tests.rs"]
mod tests;
