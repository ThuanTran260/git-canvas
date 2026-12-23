//! Browsing the owner's repositories on GitHub: the plain types Explore shows.

pub mod cache;
pub mod patch;
mod query;

use std::sync::Arc;

use chrono::{DateTime, Utc};

/// A repository as `owner/name`, both safe to place in an API path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoId(Arc<str>);

impl RepoId {
    pub fn parse(s: &str) -> Option<Self> {
        let (owner, name) = s.split_once('/')?;
        let safe = |part: &str| {
            (1..=100).contains(&part.len())
                && part != "."
                && part != ".."
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        };
        (safe(owner) && safe(name)).then(|| Self(s.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn owner(&self) -> &str {
        self.0.split_once('/').map_or("", |(owner, _)| owner)
    }

    pub fn name(&self) -> &str {
        self.0.split_once('/').map_or("", |(_, name)| name)
    }
}

/// A full commit id: 40 lowercase hex digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sha(Arc<str>);

impl Sha {
    pub fn parse(s: &str) -> Option<Self> {
        (s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| Self(s.to_ascii_lowercase().into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first 7 digits.
    pub fn short(&self) -> &str {
        &self.0[..7]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ci {
    None,
    Running,
    Passed,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RepoEntry {
    pub id: RepoId,
    pub private: bool,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommitEntry {
    pub sha: Sha,
    pub title: String,
    pub author: String,
    pub at: DateTime<Utc>,
    pub added: u32,
    pub removed: u32,
    pub ci: Ci,
    pub parents: u32,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct History {
    pub commits: Vec<CommitEntry>,
    /// Cursor of the next page.
    pub next: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrState {
    Open,
    Draft,
    Merged,
    Closed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrEntry {
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: PrState,
    pub author: String,
    pub url: String,
    pub comments: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommentEntry {
    pub id: String,
    pub author: String,
    pub body: String,
    pub at: DateTime<Utc>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommentPage {
    pub comments: Vec<CommentEntry>,
    /// Cursor of the next page.
    pub next: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Added,
    Modified,
    Removed,
    Renamed,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Add,
    Remove,
    Hunk,
    /// `\ No newline at end of file`.
    Note,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
    /// The line as GitHub sent it, without its prefix, whenever `text` differs
    /// from it (tabs, replaced characters or a cut).
    pub full: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileStatus,
    pub added: u32,
    pub removed: u32,
    /// `None`: GitHub sent no patch.
    pub lines: Option<Vec<Line>>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommitDetail {
    pub files: Vec<Arc<FileDiff>>,
    /// The next page of files.
    pub next_files: Option<u32>,
    pub prs: Vec<PrEntry>,
    pub comments: Vec<CommentEntry>,
    pub merge: bool,
    /// What `prs` and `comments` are missing; empty when both are complete.
    pub gaps: Vec<Gap>,
}

/// A part of a commit's details that could not be had.
#[derive(Debug, Clone, PartialEq)]
pub enum Gap {
    /// The query for pull requests and comments failed, so both are unknown.
    Extras(BrowseError),
    /// The commit has more pull requests than were asked for.
    MorePrs,
    /// The commit has more comments than were asked for.
    MoreComments,
}

/// The last page of files GitHub serves: it stops at 3,000 files.
pub const MAX_FILE_PAGE: u32 = 10;

#[derive(Debug, Clone, PartialEq)]
pub enum BrowseErrorKind {
    NotInstalled,
    SignedOut,
    RateLimited { reset: Option<DateTime<Utc>> },
    TooLarge,
    NotFound,
    Timeout,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrowseError {
    pub kind: BrowseErrorKind,
    /// Vietnamese, redacted.
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_id_accepts_owner_slash_name() {
        for text in ["a/b", "Ab-1/c.d_e"] {
            let id = RepoId::parse(text).expect(text);
            assert_eq!(id.as_str(), text);
        }
        let id = RepoId::parse("Ab-1/c.d_e").expect("valid");
        assert_eq!((id.owner(), id.name()), ("Ab-1", "c.d_e"));
        let longest = "a".repeat(100);
        assert!(RepoId::parse(&format!("{longest}/{longest}")).is_some());
    }

    #[test]
    fn repo_id_rejects_anything_that_is_not_two_safe_names() {
        for text in ["", "a", "a/b/c", "/b", "a/", "../x", "a/..", "./x", "a/.", "a/b?x", "a b/c", "a/é", "a\\b/c"] {
            assert!(RepoId::parse(text).is_none(), "{text:?}");
        }
        let long = "a".repeat(101);
        assert!(RepoId::parse(&format!("{long}/b")).is_none());
        assert!(RepoId::parse(&format!("a/{long}")).is_none());
    }

    #[test]
    fn sha_is_forty_hex_digits_kept_lower_case() {
        let sha = Sha::parse("0123456789ABCDEF0123456789abcdef01234567").expect("40 hex");
        assert_eq!(sha.as_str(), "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(sha.short(), "0123456");
        for text in ["a".repeat(39), "a".repeat(41), format!("{}g", "a".repeat(39)), String::new()] {
            assert!(Sha::parse(&text).is_none(), "{text:?}");
        }
    }
}
