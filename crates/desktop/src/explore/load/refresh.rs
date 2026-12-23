//! "Làm mới", how far branches are to be loaded again, and bringing back what a reload took
//! away.

use std::collections::HashSet;

use super::{without_extras, Branch, CommitId, Key, Kind, Loader, RepoId, Request, Ticket, Tree};

impl Loader {
    /// Loads the repositories and every open branch again, as many pages as there were;
    /// closed ones are forgotten. The files of a commit never change but its pull requests and
    /// comments do, so an open commit, or one a card holds, is asked again; what is shown
    /// stays until the answer is there.
    pub fn refresh(&mut self, tree: &mut Tree) -> Vec<Ticket> {
        let mut out = Vec::new();
        if self.account.is_none() {
            return out;
        }
        self.pending.clear();
        self.failed.clear();
        let mut held: Vec<CommitId> = self.held.keys().cloned().collect();
        held.sort();
        let mut keep: HashSet<CommitId> = held.iter().cloned().collect();
        // A closed repository asks none of its commits again, so nothing of them may stay.
        let shown = |repo: &RepoId| tree.get(&Key::Repo(repo.clone())).is_some_and(|n| n.open);
        keep.extend(tree.nodes().iter().filter_map(|node| match &node.key {
            Key::Commit(repo, sha)
                if node.open && node.branch != Branch::NotLoaded && shown(repo) =>
            {
                Some((repo.clone(), sha.clone()))
            }
            _ => None,
        }));
        self.drop_details(&keep);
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
                (Kind::Commit, Key::Commit(repo, sha)) => {
                    let held = self.held.contains_key(&(repo.clone(), sha.clone()));
                    if !open && !held {
                        self.forget(&key);
                        tree.set_branch(&key, Branch::NotLoaded);
                    } else if branch != Branch::NotLoaded {
                        self.issue(Request::Commit(repo.clone(), sha.clone()), tree, &mut out);
                    } else if open {
                        self.start(&key, tree, &mut out);
                    }
                }
                (Kind::Pr, Key::Pr(..)) => {
                    if !open {
                        self.forget(&key);
                        tree.set_branch(&key, Branch::NotLoaded);
                    } else if branch == Branch::NotLoaded {
                        self.start(&key, tree, &mut out);
                    } else {
                        self.raise_target(&key);
                        let request = Request::Comments(key.clone(), None);
                        self.issue(request, tree, &mut out);
                    }
                }
                _ => {}
            }
        }
        self.reload = Some(reload);
        // Before the searches below, which would keep the pages of a forgotten node.
        self.sweep(tree);
        // What the cards hold and the tree does not show.
        for (repo, sha) in held {
            if !self.in_flight(&Key::Commit(repo.clone(), sha.clone())) {
                self.issue(Request::Commit(repo, sha), tree, &mut out);
            }
        }
        for pr in self.bodies.prs() {
            if !self.in_flight(&pr) {
                self.search(pr, tree, &mut out);
            }
        }
        out
    }

    /// Takes every detail out of the cache but those of `keep`.
    fn drop_details(&mut self, keep: &HashSet<CommitId>) {
        let kept: Vec<_> = keep
            .iter()
            .filter_map(|(repo, sha)| Some((repo, sha, self.detail(repo, sha)?)))
            .collect();
        self.spare.clear();
        let cache = self.cache.get_mut();
        // A change of account empties it, and it stays as large as it was.
        cache.set_account(None);
        cache.set_account(self.account.as_deref());
        for (repo, sha, detail) in kept {
            self.store(repo, sha, detail);
        }
    }

    pub(super) fn raise_target(&mut self, branch: &Key) {
        let loaded = self.pages.get(branch).copied().unwrap_or(1);
        let target = self.target.entry(branch.clone()).or_insert(loaded);
        *target = loaded.max(*target);
    }

    /// Forgets how far a branch was loaded. A repository takes its pull requests with it; the
    /// pages of a commit a card holds are still good, but nothing of it is to be brought back.
    fn forget(&mut self, key: &Key) {
        let under = |other: &Key| match key {
            Key::Repo(repo) => other.repo() == Some(repo) && !matches!(other, Key::Commit(..)),
            _ => other == key,
        };
        let held = |other: &Key| match other {
            Key::Commit(repo, sha) => self.held.contains_key(&(repo.clone(), sha.clone())),
            _ => false,
        };
        if !held(key) {
            self.next.retain(|other, _| !under(other));
            self.pages.retain(|other, _| !under(other));
        }
        self.target.retain(|other, _| !under(other));
        self.lost.retain(|other, _| match key {
            Key::Repo(repo) => other.repo() != Some(repo),
            _ => other != key,
        });
    }

    /// Forgets what is kept about the repositories that left the list.
    pub(super) fn forget_gone(&mut self, tree: &Tree) {
        let listed = |key: &Key| {
            key.repo().is_none_or(|repo| tree.find(&Key::Repo(repo.clone())).is_some())
        };
        self.next.retain(|key, _| listed(key));
        self.pages.retain(|key, _| listed(key));
        self.target.retain(|key, _| listed(key));
        self.failed.retain(|key, _| listed(key));
        self.lost.retain(|key, _| listed(key));
        self.bodies.retain_depth(listed);
    }

    /// Brings back what a reload took away, in the repositories that have all their pages.
    pub(super) fn restore(&mut self, tree: &mut Tree, out: &mut Vec<Ticket>) {
        let lost: Vec<(Key, bool)> =
            self.lost.iter().map(|(key, open)| (key.clone(), *open)).collect();
        for (key, open) in lost {
            let loading = key.repo().is_some_and(|repo| {
                self.target.contains_key(&Key::Repo(repo.clone()))
            });
            if loading {
                continue;
            }
            if tree.find(&key).is_none() {
                // Its pull requests come with a commit that is listed; nothing else will.
                if key.commit().is_none_or(|commit| tree.find(&commit).is_none()) {
                    self.lost.remove(&key);
                }
                continue;
            }
            self.lost.remove(&key);
            tree.set_open(&key, open);
            match key {
                Key::Commit(..) => self.restore_commit(&key, open, tree, out),
                Key::Pr(..) if open => {
                    self.raise_target(&key);
                    self.start(&key, tree, out);
                }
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
}
