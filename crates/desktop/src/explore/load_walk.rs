//! Random clicks, refreshes and replies in any order over a made-up GitHub: whatever happens,
//! once every reply has come the tree and the cards are whole. Fixed seeds. The clicks stay on
//! what a reload takes away and brings back: a commit and its PR on the second history page.

use super::*;
use super::tests::*;
use super::super::tree::Branch;

const SEEDS: u64 = 400;
const STEPS: usize = 60;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Commit 20 and then 18, a page each; two pages of files and two of comments. The title of a
/// commit's PR says after how many refreshes it was answered.
fn github(request: &Request, refreshes: u32) -> Reply {
    match request {
        Request::Repos => repos(&["a", "b"]),
        Request::History(r, after) => {
            let page: u32 = after.as_ref().map_or(0, |c| c.parse().expect("cursor"));
            let ns = [20 - 2 * page];
            let next = (page < 1).then(|| (page + 1).to_string());
            let Reply::History(_, first, result) = history(&ns, next.as_deref()) else {
                unreachable!()
            };
            Reply::History(r.clone(), first, result)
        }
        Request::Commit(r, s) => {
            let mut found = detail(&["f1"], Some(2));
            found.prs[0].title = format!("after {refreshes}");
            Reply::Commit(r.clone(), s.clone(), Ok(Arc::new(found)))
        }
        Request::Files(r, s, _) => {
            Reply::Files(r.clone(), s.clone(), Ok((vec![file("f2")], None)))
        }
        Request::Comments(key, after) => {
            let (id, next) = if after.is_none() { ("c1", Some("1")) } else { ("c2", None) };
            let Reply::Comments(_, first, result) = comments(1, &[id], next) else {
                unreachable!()
            };
            Reply::Comments(key.clone(), first, result)
        }
    }
}

fn fail(request: &Request) -> Reply {
    let no = || error(BrowseErrorKind::Other, "no");
    match request {
        Request::Repos => Reply::Repos(Err(no())),
        Request::History(r, _) => Reply::History(r.clone(), true, Err(no())),
        Request::Commit(r, s) => Reply::Commit(r.clone(), s.clone(), Err(no())),
        Request::Files(r, s, _) => Reply::Files(r.clone(), s.clone(), Err(no())),
        Request::Comments(key, _) => Reply::Comments(key.clone(), true, Err(no())),
    }
}

/// A shown node that is open must hold something or say that it is loading, at every step.
fn blank(rig: &Rig) -> Option<String> {
    let nodes = rig.tree.nodes();
    let blank = nodes.iter().find(|node| {
        matches!(node.kind, Kind::Repo | Kind::Commit | Kind::Pr)
            && node.branch == Branch::NotLoaded
            && rig.tree.path(&node.key).iter().all(|&i| nodes[i].open)
    });
    if let Some(node) = blank {
        return Some(format!("{:?} open, with nothing and not loading", node.kind));
    }
    let commit = commit_key(18);
    let open = rig.tree.get(&commit).is_some_and(|node| node.open)
        && rig.tree.path(&commit).iter().all(|&i| nodes[i].open);
    let at_hand = rig.loader.detail(&repo("a"), &sha(18)).is_some();
    let drawn = open && rig.children(&commit).iter().any(|k| matches!(k, Key::File(..)));
    (open && at_hand && !drawn).then(|| "commit at hand but not drawn".into())
}

/// Without failures, nothing from before the last refresh may still be served.
fn old(rig: &Rig, refreshes: u32) -> Option<String> {
    let detail = rig.loader.detail(&repo("a"), &sha(18))?;
    (detail.prs[0].title != format!("after {refreshes}"))
        .then(|| "pull requests from before the refresh".into())
}

/// What is wrong with the tree once every reply has come.
fn wrong(rig: &Rig) -> Option<String> {
    for node in rig.tree.nodes() {
        if node.branch == Branch::Loading {
            return Some("stuck loading".into());
        }
        let children = rig.children(&node.key);
        if node.kind == Kind::Commit
            && node.branch != Branch::NotLoaded
            && !children.iter().all(|k| matches!(k, Key::Failed(_)))
        {
            let file = children.iter().any(|k| matches!(k, Key::File(_, _, p) if &**p == "f1"));
            if !file || !children.iter().any(|k| matches!(k, Key::Pr(..))) {
                return Some("commit without its first page".into());
            }
        }
        if node.kind == Kind::Pr && node.branch == Branch::Loaded {
            let has = |id: &str| {
                children.iter().any(|k| matches!(k, Key::Comment(.., i) if &**i == id))
            };
            if has("c2") && !has("c1") {
                return Some("comments without their first page".into());
            }
        }
    }
    None
}

/// Both history pages, every day open, commit 18 of the second page and its PR open.
fn start() -> Rig {
    let mut rig = Rig::new();
    for key in [repo_key(), more(repo_key())] {
        let tickets = rig.open(&key);
        rig.answer(&tickets, github(&tickets[0].request, 0));
    }
    rig.tree.set_open(&repo_key(), true);
    let days: Vec<Key> =
        rig.tree.nodes().iter().filter(|n| n.kind == Kind::Day).map(|n| n.key.clone()).collect();
    for day in days {
        rig.tree.set_open(&day, true);
    }
    for key in [commit_key(18), pr_key(18)] {
        let tickets = rig.open(&key);
        rig.tree.set_open(&key, true);
        rig.answer(&tickets, github(&tickets[0].request, 0));
    }
    rig
}

/// Opens one of the nodes that matter here, if it is there; now and then closes one.
fn click(rig: &mut Rig, rng: &mut Rng) -> Vec<Ticket> {
    let failed = |key| Key::Failed(Box::new(key));
    let keys = [
        repo_key(),
        commit_key(18),
        pr_key(18),
        more(commit_key(18)),
        more(pr_key(18)),
        failed(repo_key()),
        failed(commit_key(18)),
        failed(pr_key(18)),
        more(repo_key()),
    ];
    let there: Vec<Key> = keys.into_iter().filter(|key| rig.has(key)).collect();
    if there.is_empty() {
        return Vec::new();
    }
    let key = there[rng.below(there.len())].clone();
    // "Tải thêm" and "Thử lại" are only pressed; a click on an open node does not load it.
    if matches!(key, Key::More(_) | Key::Failed(_)) {
        return rig.open(&key);
    }
    if rig.tree.get(&key).is_some_and(|node| node.open) {
        if rng.below(8) == 0 {
            rig.tree.set_open(&key, false);
        }
        return Vec::new();
    }
    rig.tree.set_open(&key, true);
    rig.open(&key)
}

fn walk(seed: u64, failures: bool) -> Option<String> {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut rig = start();
    let held = Key::Comment(repo("a"), sha(18), Some(7), "c1".into());
    // With no card open, nothing is asked again for one, which would hide a stuck node.
    if seed.is_multiple_of(2) {
        rig.loader.hold(std::slice::from_ref(&held));
    }
    let mut flying: Vec<Ticket> = Vec::new();
    let mut waiting = false;
    let mut refreshes = 0;
    // A repository closed at a refresh forgets its pages, so it may no longer list the commit.
    let mut forgotten = false;
    for _ in 0..STEPS {
        match rng.below(16) {
            0 => {
                refreshes += 1;
                forgotten |= !rig.tree.get(&repo_key()).expect("repo").open;
                flying.extend(rig.refresh());
                waiting = true;
            }
            1..=6 => flying.extend(click(&mut rig, &mut rng)),
            _ if flying.is_empty() => {}
            _ => {
                let ticket = flying.swap_remove(rng.below(flying.len()));
                let bad = failures && rng.below(5) == 0;
                let reply = if bad {
                    fail(&ticket.request)
                } else {
                    github(&ticket.request, refreshes)
                };
                if let Received::Applied { more, reloaded } = rig.receive(&ticket, reply) {
                    flying.extend(more);
                    if reloaded {
                        if !waiting {
                            return Some("reloaded said twice".into());
                        }
                        waiting = false;
                        if !forgotten && !keeps(&rig.tree, &held) {
                            return Some("a listed card would close".into());
                        }
                    }
                }
            }
        }
        if let Some(what) = blank(&rig) {
            return Some(what);
        }
    }
    for _ in 0..500 {
        let Some(ticket) = flying.pop() else { break };
        let reply = github(&ticket.request, refreshes);
        if let Received::Applied { more, reloaded } = rig.receive(&ticket, reply) {
            flying.extend(more);
            waiting &= !reloaded;
        }
    }
    if !flying.is_empty() || !rig.loader.pending.is_empty() {
        return Some("requests never end".into());
    }
    if waiting && !failures {
        return Some("reloaded never said".into());
    }
    if shown(&rig, &held) == "gone" {
        return Some("held comment said to be gone".into());
    }
    if !failures {
        if let Some(what) = old(&rig, refreshes) {
            return Some(what);
        }
    }
    blank(&rig).or_else(|| wrong(&rig))
}

fn check(failures: bool) {
    let mut found = BTreeMap::new();
    for seed in 1..=SEEDS {
        if let Some(what) = walk(seed, failures) {
            found.entry(what).or_insert_with(Vec::new).push(seed);
        }
    }
    let found: Vec<_> = found.iter().map(|(what, seeds)| (what, seeds.len(), seeds[0])).collect();
    assert!(found.is_empty(), "(what, seeds, first): {found:?}");
}

#[test]
fn any_order_of_replies_leaves_the_tree_whole() {
    check(false);
}

#[test]
fn any_order_of_replies_and_failures_leaves_the_tree_whole() {
    check(true);
}
