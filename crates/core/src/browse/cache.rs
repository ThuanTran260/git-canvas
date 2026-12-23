//! Commit details kept in memory, least recently used first out.

use std::collections::HashMap;
use std::mem::size_of;
use std::sync::Arc;

use super::{CommentEntry, CommitDetail, FileDiff, Gap, Line, PrEntry, RepoId, Sha};

struct Entry {
    detail: Arc<CommitDetail>,
    bytes: usize,
    used: u64,
}

/// The commit details of one account, at most `limit` bytes of them.
pub struct DetailCache {
    limit: usize,
    bytes: usize,
    /// Counts uses; the entry with the lowest `used` is the oldest.
    clock: u64,
    account: Option<String>,
    entries: HashMap<(RepoId, Sha), Entry>,
}

impl DetailCache {
    /// The most bytes the app keeps.
    pub const LIMIT: usize = 64 * 1024 * 1024;

    pub fn new(limit: usize) -> Self {
        Self { limit, bytes: 0, clock: 0, account: None, entries: HashMap::new() }
    }

    /// Drops everything when `login` is not the account the entries belong to.
    pub fn set_account(&mut self, login: Option<&str>) {
        if self.account.as_deref() != login {
            self.account = login.map(str::to_owned);
            self.entries.clear();
            self.bytes = 0;
        }
    }

    pub fn get(&mut self, repo: &RepoId, sha: &Sha) -> Option<Arc<CommitDetail>> {
        let entry = self.entries.get_mut(&(repo.clone(), sha.clone()))?;
        self.clock += 1;
        entry.used = self.clock;
        Some(entry.detail.clone())
    }

    /// Keeps `detail`, dropping the oldest entries to make room. One larger
    /// than the limit is not kept, nor one whose extras failed.
    pub fn insert(&mut self, repo: RepoId, sha: Sha, detail: Arc<CommitDetail>) {
        let bytes = size(&repo, &sha, &detail);
        let key = (repo, sha);
        if let Some(old) = self.entries.remove(&key) {
            self.bytes -= old.bytes;
        }
        // A failed query is worth asking again.
        let failed = detail.gaps.iter().any(|gap| matches!(gap, Gap::Extras(_)));
        if failed || bytes > self.limit {
            return;
        }
        while self.bytes > self.limit - bytes {
            let Some(oldest) = self.entries.iter().min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone()) else {
                break;
            };
            if let Some(old) = self.entries.remove(&oldest) {
                self.bytes -= old.bytes;
            }
        }
        self.clock += 1;
        self.bytes += bytes;
        self.entries.insert(key, Entry { detail, bytes, used: self.clock });
    }

    /// The memory the entries take, near enough.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

/// The memory of one entry: its structs and the heap they own.
fn size(repo: &RepoId, sha: &Sha, detail: &CommitDetail) -> usize {
    let line = |l: &Line| l.text.capacity() + l.full.as_ref().map_or(0, String::capacity);
    let file = |f: &Arc<FileDiff>| {
        size_of::<FileDiff>()
            + f.path.capacity()
            + f.old_path.as_ref().map_or(0, String::capacity)
            + f.url.capacity()
            + f.lines.as_ref().map_or(0, |lines| {
                lines.capacity() * size_of::<Line>() + lines.iter().map(line).sum::<usize>()
            })
    };
    let pr = |p: &PrEntry| p.title.capacity() + p.body.capacity() + p.author.capacity() + p.url.capacity();
    let comment = |c: &CommentEntry| c.id.capacity() + c.author.capacity() + c.body.capacity() + c.url.capacity();
    size_of::<CommitDetail>()
        + repo.as_str().len()
        + sha.as_str().len()
        + detail.files.capacity() * size_of::<Arc<FileDiff>>()
        + detail.files.iter().map(file).sum::<usize>()
        + detail.prs.capacity() * size_of::<PrEntry>()
        + detail.prs.iter().map(pr).sum::<usize>()
        + detail.comments.capacity() * size_of::<CommentEntry>()
        + detail.comments.iter().map(comment).sum::<usize>()
}

#[cfg(test)]
mod tests {
    use super::super::{
        BrowseError, BrowseErrorKind, CommentEntry, FileDiff, FileStatus, Gap, Line, LineKind,
        PrEntry, PrState,
    };
    use super::*;

    fn repo() -> RepoId {
        RepoId::parse("a/b").expect("valid")
    }

    fn sha(n: u8) -> Sha {
        Sha::parse(&format!("{n:040x}")).expect("40 hex")
    }

    fn empty() -> CommitDetail {
        CommitDetail {
            files: Vec::new(),
            next_files: None,
            prs: Vec::new(),
            comments: Vec::new(),
            merge: false,
            gaps: Vec::new(),
        }
    }

    fn file(line: Line) -> Arc<FileDiff> {
        Arc::new(FileDiff {
            path: "p".into(),
            old_path: None,
            status: FileStatus::Modified,
            added: 1,
            removed: 0,
            lines: Some(vec![line]),
            url: String::new(),
        })
    }

    fn line(text: String, full: Option<String>) -> Line {
        Line { kind: LineKind::Add, old: None, new: Some(1), text, full }
    }

    fn detail(text_len: usize) -> Arc<CommitDetail> {
        Arc::new(CommitDetail { files: vec![file(line("x".repeat(text_len), None))], ..empty() })
    }

    fn size_of_one(detail: Arc<CommitDetail>) -> usize {
        let mut cache = DetailCache::new(usize::MAX);
        cache.insert(repo(), sha(0), detail);
        cache.bytes()
    }

    #[test]
    fn what_is_put_in_comes_out_again() {
        let mut cache = DetailCache::new(DetailCache::LIMIT);
        let put = detail(10);
        cache.insert(repo(), sha(1), put.clone());
        let got = cache.get(&repo(), &sha(1)).expect("kept");
        assert!(Arc::ptr_eq(&got, &put));
        assert!(cache.get(&repo(), &sha(2)).is_none());
        assert!(cache.get(&RepoId::parse("a/c").expect("valid"), &sha(1)).is_none());
    }

    #[test]
    fn every_kind_of_text_is_counted() {
        let big = || "x".repeat(10_000);
        let pr = |title: String, body: String| PrEntry {
            number: 1,
            title,
            body,
            state: PrState::Open,
            author: String::new(),
            url: String::new(),
            comments: 0,
        };
        let comment = |body: String| CommentEntry {
            id: String::new(),
            author: String::new(),
            body,
            at: Default::default(),
            url: String::new(),
        };
        let with_file = |f: FileDiff| CommitDetail { files: vec![Arc::new(f)], ..empty() };
        let base = || (*file(line(String::new(), None))).clone();
        let cases = [
            ("text", CommitDetail { files: vec![file(line(big(), None))], ..empty() }),
            ("full", CommitDetail { files: vec![file(line(String::new(), Some(big())))], ..empty() }),
            ("path", with_file(FileDiff { path: big(), ..base() })),
            ("old path", with_file(FileDiff { old_path: Some(big()), ..base() })),
            ("file url", with_file(FileDiff { url: big(), ..base() })),
            ("pr title", CommitDetail { prs: vec![pr(big(), String::new())], ..empty() }),
            ("pr body", CommitDetail { prs: vec![pr(String::new(), big())], ..empty() }),
            ("comment body", CommitDetail { comments: vec![comment(big())], ..empty() }),
        ];
        for (name, detail) in cases {
            assert!(size_of_one(Arc::new(detail)) >= 10_000, "{name}");
        }
    }

    #[test]
    fn the_oldest_unused_entry_leaves_first() {
        let one = size_of_one(detail(1_000));
        let mut cache = DetailCache::new(one * 3);
        for n in 1..=3 {
            cache.insert(repo(), sha(n), detail(1_000));
        }
        assert!(cache.get(&repo(), &sha(1)).is_some());
        cache.insert(repo(), sha(4), detail(1_000));
        assert!(cache.get(&repo(), &sha(2)).is_none());
        for n in [1, 3, 4] {
            assert!(cache.get(&repo(), &sha(n)).is_some(), "{n}");
        }
        assert_eq!(cache.bytes(), one * 3);
    }

    #[test]
    fn bytes_never_pass_the_limit() {
        let limit = size_of_one(detail(1_000)) * 3;
        let mut cache = DetailCache::new(limit);
        for n in 0..50 {
            cache.insert(repo(), sha(n), detail(usize::from(n) * 90 % 2_500));
            assert!(cache.bytes() <= limit, "after {n}");
        }
        assert!(cache.bytes() > 0);
    }

    #[test]
    fn an_entry_larger_than_the_limit_is_not_kept() {
        let mut cache = DetailCache::new(size_of_one(detail(100)));
        cache.insert(repo(), sha(1), detail(100));
        cache.insert(repo(), sha(2), detail(101));
        assert!(cache.get(&repo(), &sha(2)).is_none());
        assert!(cache.get(&repo(), &sha(1)).is_some(), "nothing else leaves for it");
        cache.insert(repo(), sha(1), detail(101));
        assert!(cache.get(&repo(), &sha(1)).is_none(), "the stale value goes");
        assert_eq!(cache.bytes(), 0);
    }

    #[test]
    fn reinserting_a_key_does_not_count_it_twice() {
        let mut cache = DetailCache::new(DetailCache::LIMIT);
        cache.insert(repo(), sha(1), detail(500));
        let once = cache.bytes();
        cache.insert(repo(), sha(1), detail(500));
        assert_eq!(cache.bytes(), once);
        assert!(once >= 500);
    }

    #[test]
    fn a_detail_whose_extras_failed_is_not_kept() {
        let mut cache = DetailCache::new(DetailCache::LIMIT);
        let with = |gap: Gap| Arc::new(CommitDetail { gaps: vec![gap], ..empty() });
        let failed = Gap::Extras(BrowseError {
            kind: BrowseErrorKind::Timeout,
            message: "slow".into(),
        });
        cache.insert(repo(), sha(1), with(failed.clone()));
        assert!(cache.get(&repo(), &sha(1)).is_none());
        assert_eq!(cache.bytes(), 0);
        // A cut-off list is what GitHub gave, so asking again would not help.
        for gap in [Gap::MorePrs, Gap::MoreComments] {
            cache.insert(repo(), sha(1), with(gap));
            assert!(cache.get(&repo(), &sha(1)).is_some());
        }
        cache.insert(repo(), sha(1), with(failed));
        assert!(cache.get(&repo(), &sha(1)).is_none(), "the stale value goes");
        assert_eq!(cache.bytes(), 0);
    }

    #[test]
    fn only_another_account_empties_it() {
        let mut cache = DetailCache::new(DetailCache::LIMIT);
        cache.set_account(Some("one"));
        cache.insert(repo(), sha(1), detail(10));
        cache.set_account(Some("one"));
        assert!(cache.get(&repo(), &sha(1)).is_some());
        for other in [Some("two"), None] {
            cache.insert(repo(), sha(1), detail(10));
            cache.set_account(other);
            assert!(cache.get(&repo(), &sha(1)).is_none(), "{other:?}");
            assert_eq!(cache.bytes(), 0);
        }
    }
}
