//! Stable keys of the Explore tree: the same thing keeps its key across reloads.

use std::sync::Arc;

use chrono::NaiveDate;
use git_canvas_core::browse::{RepoId, Sha};

/// The identity of a node.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Root,
    Repo(RepoId),
    Day(RepoId, NaiveDate),
    Commit(RepoId, Sha),
    Pr(RepoId, Sha, u64),
    /// A comment on a pull request, or on the commit itself when there is no number.
    Comment(RepoId, Sha, Option<u64>, Arc<str>),
    File(RepoId, Sha, Arc<str>),
    // Helper nodes under a parent.
    More(Box<Key>),
    Pending(Box<Key>, u8),
    Failed(Box<Key>),
    Empty(Box<Key>),
    /// Something a commit could not show.
    Note(Box<Key>, Note),
}

/// What is missing from a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Note {
    /// The query for pull requests and comments failed; the node asks again.
    Extras,
    MorePrs,
    MoreComments,
    /// GitHub serves no files after the last page.
    FileLimit,
}

impl Key {
    /// The repository the node is in; `None` only at and directly under the root.
    pub fn repo(&self) -> Option<&RepoId> {
        match self {
            Key::Root => None,
            Key::Repo(repo)
            | Key::Day(repo, _)
            | Key::Commit(repo, _)
            | Key::Pr(repo, ..)
            | Key::Comment(repo, ..)
            | Key::File(repo, ..) => Some(repo),
            Key::More(parent)
            | Key::Pending(parent, _)
            | Key::Failed(parent)
            | Key::Empty(parent)
            | Key::Note(parent, _) => parent.repo(),
        }
    }

    /// The key of the commit the node is, or is under.
    pub fn commit(&self) -> Option<Key> {
        match self {
            Key::Root | Key::Repo(_) | Key::Day(..) => None,
            Key::Commit(repo, sha)
            | Key::Pr(repo, sha, _)
            | Key::Comment(repo, sha, ..)
            | Key::File(repo, sha, _) => Some(Key::Commit(repo.clone(), sha.clone())),
            Key::More(parent)
            | Key::Pending(parent, _)
            | Key::Failed(parent)
            | Key::Empty(parent)
            | Key::Note(parent, _) => parent.commit(),
        }
    }

    /// Whether the node can be shown on a card.
    pub fn is_item(&self) -> bool {
        matches!(self, Key::File(..) | Key::Pr(..) | Key::Comment(..))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> RepoId {
        RepoId::parse("a/b").expect("valid repo")
    }

    fn sha() -> Sha {
        Sha::parse(&"1".repeat(40)).expect("valid sha")
    }

    fn items() -> [Key; 3] {
        [
            Key::File(repo(), sha(), "src/main.rs".into()),
            Key::Pr(repo(), sha(), 7),
            Key::Comment(repo(), sha(), Some(7), "c1".into()),
        ]
    }

    fn others() -> [Key; 8] {
        let day = NaiveDate::from_ymd_opt(2026, 12, 23).expect("valid date");
        let file = Box::new(items()[0].clone());
        [
            Key::Root,
            Key::Repo(repo()),
            Key::Day(repo(), day),
            Key::Commit(repo(), sha()),
            Key::More(file.clone()),
            Key::Pending(file.clone(), 0),
            Key::Failed(file.clone()),
            Key::Empty(file),
        ]
    }

    #[test]
    fn items_and_commits_answer_with_their_commit() {
        let commit = Key::Commit(repo(), sha());
        for key in items() {
            assert_eq!(key.commit(), Some(commit.clone()), "{key:?}");
        }
        assert_eq!(commit.commit(), Some(commit.clone()));
        let day = NaiveDate::from_ymd_opt(2026, 12, 23).expect("valid date");
        for key in [Key::Root, Key::Repo(repo()), Key::Day(repo(), day)] {
            assert_eq!(key.commit(), None, "{key:?}");
        }
    }

    #[test]
    fn every_key_but_the_root_belongs_to_a_repo() {
        assert_eq!(Key::Root.repo(), None);
        for key in items().into_iter().chain(others()).filter(|key| *key != Key::Root) {
            assert_eq!(key.repo(), Some(&repo()), "{key:?}");
        }
    }

    #[test]
    fn helper_nodes_answer_for_their_parent() {
        let commit = Key::Commit(repo(), sha());
        let more = Key::More(Box::new(commit.clone()));
        assert_eq!(more.commit(), Some(commit));
        assert_eq!(Key::Empty(Box::new(Key::Root)).repo(), None);
    }

    #[test]
    fn only_files_pull_requests_and_comments_are_items() {
        for key in items() {
            assert!(key.is_item(), "{key:?}");
        }
        for key in others() {
            assert!(!key.is_item(), "{key:?}");
        }
    }
}
