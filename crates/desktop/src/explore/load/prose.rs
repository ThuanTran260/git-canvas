//! The text of pull requests and comments, for the cards. Private text: kept in memory only,
//! never formatted or logged, and gone with the `Loader` of an account.

use git_canvas_core::tf;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use git_canvas_core::browse::patch::unsafe_to_draw;
use git_canvas_core::browse::{CommentEntry, CommitDetail, Gap};

use super::super::tree::one_line;
use super::{Branch, Key, Loader, Request, Ticket, Tree};

/// What the card of a pull request or a comment shows. No `Debug`: it holds private text.
pub enum Prose {
    /// `title` is one line; `body` keeps its line breaks. Both are safe to draw.
    /// `url` is as GitHub sent it: open it only if `is_allowed_external_url` passes it.
    Text { title: String, body: String, url: String },
    Loading,
    /// With the message to show; `need` tries again.
    Failed(String),
    /// GitHub no longer has it.
    Gone,
}

/// A comment a card holds, or waits for.
enum Held {
    Wanted,
    Body(CommentEntry),
    Gone,
}

#[derive(Default)]
pub(super) struct Bodies {
    /// The comments of the pages a pull request has now, while its node is loaded.
    threads: HashMap<Key, Vec<CommentEntry>>,
    /// The comments `hold` names: they outlast their pages and their node.
    held: HashMap<Key, Held>,
    /// The most pages of comments each pull request has had; a search goes no further.
    depth: HashMap<Key, u32>,
}

/// The pull request a comment is on; `None` for a comment on a commit and for other keys.
fn pr_of(key: &Key) -> Option<Key> {
    match key {
        Key::Comment(repo, sha, Some(number), _) => {
            Some(Key::Pr(repo.clone(), sha.clone(), *number))
        }
        _ => None,
    }
}

fn find<'a>(comments: &'a [CommentEntry], key: &Key) -> Option<&'a CommentEntry> {
    let Key::Comment(.., id) = key else { return None };
    comments.iter().find(|comment| comment.id.as_str() == &**id)
}

impl Bodies {
    pub(super) fn add_page(&mut self, pr: &Key, from_start: bool, page: u32, new: &[CommentEntry]) {
        let depth = self.depth.entry(pr.clone()).or_default();
        *depth = page.max(*depth);
        let thread = self.threads.entry(pr.clone()).or_default();
        if from_start {
            thread.clear();
        }
        let ids: HashSet<&str> = new.iter().map(|comment| comment.id.as_str()).collect();
        thread.retain(|comment| !ids.contains(comment.id.as_str()));
        thread.extend_from_slice(new);
        for (key, held) in &mut self.held {
            if let Some(comment) = find(new, key).filter(|_| pr_of(key).as_ref() == Some(pr)) {
                *held = Held::Body(comment.clone());
            }
        }
    }

    pub(super) fn depth(&self, pr: &Key) -> u32 {
        self.depth.get(pr).copied().unwrap_or(1)
    }

    /// Every page there was is here, so a held comment that is not among them is gone.
    pub(super) fn close(&mut self, pr: &Key) {
        let thread = self.threads.get(pr).map_or(&[][..], Vec::as_slice);
        for (key, held) in &mut self.held {
            if pr_of(key).as_ref() == Some(pr) && find(thread, key).is_none() {
                *held = Held::Gone;
            }
        }
    }

    /// Whether a card names a comment of this pull request.
    pub(super) fn wants(&self, pr: &Key) -> bool {
        self.held.keys().any(|key| pr_of(key).as_ref() == Some(pr))
    }

    /// The pull requests with a comment on a card that GitHub may still have.
    pub(super) fn prs(&self) -> BTreeSet<Key> {
        let live = self.held.iter().filter(|(_, held)| !matches!(held, Held::Gone));
        live.filter_map(|(key, _)| pr_of(key)).collect()
    }

    /// Whether a card still waits for the text of a comment of this pull request.
    pub(super) fn awaits(&self, pr: &Key) -> bool {
        let mut wanted = self.held.iter().filter(|(_, held)| matches!(held, Held::Wanted));
        wanted.any(|(key, _)| pr_of(key).as_ref() == Some(pr))
    }

    pub(super) fn retain_depth(&mut self, keep: impl Fn(&Key) -> bool) {
        self.depth.retain(|pr, _| keep(pr));
    }

    fn hold(&mut self, chosen: &[Key]) {
        let mut old = std::mem::take(&mut self.held);
        for key in chosen {
            let Some(pr) = pr_of(key) else { continue };
            let held = old.remove(key).unwrap_or_else(|| {
                let thread = self.threads.get(&pr).map_or(&[][..], Vec::as_slice);
                find(thread, key).map_or(Held::Wanted, |comment| Held::Body(comment.clone()))
            });
            self.held.insert(key.clone(), held);
        }
    }
}

impl Loader {
    /// The text for a pull request, a commit comment, or a conversation comment or review
    /// summary of a pull request. `None`: not at hand and not asked for, so call `need`.
    pub fn prose(&self, key: &Key) -> Option<Prose> {
        match key {
            Key::Pr(repo, sha, number) => {
                let detail = self.detail(repo, sha);
                let pr = detail.iter().flat_map(|d| &d.prs).find(|pr| pr.number == *number);
                match pr {
                    Some(pr) => Some(text(&format!("#{number} {}", pr.title), &pr.body, &pr.url)),
                    None => self.not_in(&key.commit()?, detail),
                }
            }
            Key::Comment(repo, sha, None, _) => {
                let detail = self.detail(repo, sha);
                match detail.as_deref().and_then(|d| find(&d.comments, key)) {
                    Some(comment) => Some(of(comment)),
                    None => self.not_in(&key.commit()?, detail),
                }
            }
            Key::Comment(.., Some(_), _) => {
                let pr = pr_of(key)?;
                match self.bodies.held.get(key) {
                    Some(Held::Body(comment)) => return Some(of(comment)),
                    Some(Held::Gone) => return Some(Prose::Gone),
                    Some(Held::Wanted) | None => {}
                }
                let thread = self.bodies.threads.get(&pr);
                match thread.and_then(|thread| find(thread, key)) {
                    Some(comment) => Some(of(comment)),
                    None => self.on_its_way(&pr),
                }
            }
            _ => None,
        }
    }

    /// Says which items are on cards, whenever that changes: their details and text stay
    /// until then, whatever the cache drops or a reload takes away.
    pub fn hold(&mut self, chosen: &[Key]) {
        let held = chosen
            .iter()
            .filter_map(|key| match key.commit()? {
                Key::Commit(repo, sha) => {
                    let detail = self.detail(&repo, &sha);
                    Some(((repo, sha), detail))
                }
                _ => None,
            })
            .collect();
        self.held = held;
        self.bodies.hold(chosen);
    }

    pub(super) fn on_its_way(&self, branch: &Key) -> Option<Prose> {
        if self.in_flight(branch) {
            return Some(Prose::Loading);
        }
        self.failed.get(branch).map(|(_, failure)| failed(&failure.message))
    }

    /// Why an item is not in its commit's detail.
    fn not_in(&self, commit: &Key, detail: Option<Arc<CommitDetail>>) -> Option<Prose> {
        self.on_its_way(commit).or_else(|| {
            let gap = detail?.gaps.iter().find_map(|gap| match gap {
                Gap::Extras(error) => Some(failed(&error.message)),
                _ => None,
            });
            Some(gap.unwrap_or(Prose::Gone))
        })
    }

    pub(super) fn need_comment(
        &mut self,
        key: &Key,
        pr: &Key,
        tree: &mut Tree,
        out: &mut Vec<Ticket>,
    ) {
        if matches!(self.prose(key), Some(Prose::Text { .. } | Prose::Gone)) {
            return;
        }
        self.bodies.held.entry(key.clone()).or_insert(Held::Wanted);
        if self.in_flight(pr) {
            self.raise_to_depth(pr);
        } else {
            self.search(pr.clone(), tree, out);
        }
    }

    /// Loads a pull request's comments from the start, as many pages as it ever had.
    pub(super) fn search(&mut self, pr: Key, tree: &mut Tree, out: &mut Vec<Ticket>) {
        self.raise_to_depth(&pr);
        self.issue(Request::Comments(pr, None), tree, out);
    }

    fn raise_to_depth(&mut self, pr: &Key) {
        let depth = self.bodies.depth(pr);
        if depth > 1 {
            let target = self.target.entry(pr.clone()).or_default();
            *target = depth.max(*target);
        }
    }

    /// Drops the pages of the pull requests whose nodes are gone or forgotten.
    pub(super) fn sweep(&mut self, tree: &Tree) {
        let pending = &self.pending;
        self.bodies.threads.retain(|pr, _| {
            pending.values().any(|p| p.request.branch() == *pr)
                || tree.get(pr).is_some_and(|node| node.branch != Branch::NotLoaded)
        });
    }
}

fn of(comment: &CommentEntry) -> Prose {
    text(&tf!("Bình luận của {}", "Comment by {}", comment.author), &comment.body, &comment.url)
}

/// An error can quote what `gh` printed, so it is made safe like the rest.
fn failed(message: &str) -> Prose {
    Prose::Failed(one_line(message))
}

/// Line breaks stay; everything else unsafe to draw is replaced, as in titles.
fn text(title: &str, body: &str, url: &str) -> Prose {
    let body = body
        .replace('\r', "")
        .replace('\t', "    ")
        .chars()
        .map(|c| if c != '\n' && unsafe_to_draw(c) { '\u{fffd}' } else { c })
        .collect();
    Prose::Text { title: one_line(title), body, url: url.to_string() }
}
