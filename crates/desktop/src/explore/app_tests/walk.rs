//! Long mixed sessions on the whole app: a bounded random walk with fixed seeds over clicks,
//! keys, drags, sizes, late and failed answers, account changes and leaving. After every step
//! the invariants of the map are checked.
//!
//! `EXPLORE_WALK_SEEDS` and `EXPLORE_WALK_STEPS` make a longer run.

use super::*;

use crate::explore::card_zone::{header_buttons, Zone};
use crate::explore::cards::Edge;
use crate::views::guide_zone::DrawerTab;

/// What `gh` answers now.
pub(super) const WORKS: usize = 0;
pub(super) const OFFLINE: usize = 1;
pub(super) const LIMITED: usize = 2;

/// A `gh` with several days, two pages of history, many files, long and odd lines, comments,
/// and failures on request. Every name and text holds the account it was asked for, so that
/// what is left of an earlier account can be found.
pub(super) struct Rich {
    /// The number of the account signed in now: `u{user}`.
    pub user: AtomicUsize,
    pub mode: AtomicUsize,
    pub repos: usize,
    /// Files of the second commit of every repository.
    pub many: usize,
}

impl Rich {
    fn history(&self, owner: &str, name: &str, later: bool) -> String {
        let number = |from: usize, to: usize| (from..to).collect::<Vec<_>>();
        let commits = if later { number(5, 7) } else { number(0, 5) };
        let nodes: Vec<String> = commits
            .into_iter()
            .map(|n| {
                let sha = sha_of(name, n);
                // Commits 0 and 1 share a day.
                let day = 20 - n.saturating_sub(1);
                let parents = if n == 3 { 2 } else { 1 };
                format!(
                    r#"{{"oid":"{sha}","messageHeadline":"{owner}~ sửa {n} của {name}","committedDate":"2026-12-{day:02}T12:00:00Z","additions":3,"deletions":2,"url":"https://github.com/{owner}/{name}/commit/{sha}","parents":{{"totalCount":{parents}}},"statusCheckRollup":{{"state":"PENDING"}},"author":{{"name":"Me","user":{{"login":"{owner}"}}}}}}"#
                )
            })
            .collect();
        let page = if later {
            r#""pageInfo":{"hasNextPage":false,"endCursor":null}"#
        } else {
            r#""pageInfo":{"hasNextPage":true,"endCursor":"c1"}"#
        };
        format!(
            r#"{{"data":{{"repository":{{"defaultBranchRef":{{"target":{{"history":{{{page},"nodes":[{}]}}}}}}}}}}}}"#,
            nodes.join(",")
        )
    }

    fn files(&self, owner: &str, name: &str, sha: &str) -> String {
        let n: usize = sha[39..].parse().unwrap_or(0);
        let count = match n {
            1 => self.many,
            _ => 3,
        };
        let files: Vec<String> = (0..count)
            .map(|i| {
                let path = match (n, i) {
                    (2, 0) => format!("{owner}~/một/đường/dẫn/rất/dài/để/xem/nó/bị/cắt/ở/đâu/{}.rs", "tên".repeat(12)),
                    (2, 1) => format!("{owner}~/漢字/🎉👨‍👩‍👧.txt"),
                    _ => format!("{owner}~/src/f{n}_{i:02}.rs"),
                };
                let patch = match (n, i) {
                    (2, 0) => format!("@@ -1 +1 @@\\n-{owner}~ {}\\n+{owner}~ {}", "x ".repeat(700), "漢".repeat(400)),
                    (4, 0) => String::new(),
                    _ => {
                        let lines: Vec<String> = (0..(5 + (i * 7) % 40))
                            .map(|l| match l % 4 {
                                0 => format!("-{owner}~     let old_{l} = value({l});"),
                                1 => format!("+{owner}~     let new_{l} = other({l}); // chú thích dài dài dài"),
                                _ => format!(" {owner}~ unchanged {l}"),
                            })
                            .collect();
                        format!("@@ -1,40 +1,40 @@\\n{}", lines.join("\\n"))
                    }
                };
                let patch = if patch.is_empty() {
                    format!(r#""previous_filename":"{owner}~/old.bin""#)
                } else {
                    format!(r#""patch":"{patch}""#)
                };
                format!(
                    r#"{{"filename":"{path}","status":"modified","additions":3,"deletions":2,"blob_url":"https://github.com/{owner}/{name}/blob/x/f",{patch}}}"#
                )
            })
            .collect();
        let parents = if n == 3 { r#"{},{}"# } else { "{}" };
        format!(
            r#"{{"html_url":"https://github.com/{owner}/{name}/commit/{sha}","parents":[{parents}],"files":[{}]}}"#,
            files.join(",")
        )
    }

    pub(super) fn answer(&self, args: &[String]) -> Result<String, GhRunError> {
        let field = |key: &str| {
            args.iter()
                .find_map(|arg| arg.strip_prefix(key))
                .unwrap_or("")
                .to_string()
        };
        let path = args.get(1).cloned().unwrap_or_default();
        let user = format!("u{}", self.user.load(Ordering::SeqCst));
        let mode = self.mode.load(Ordering::SeqCst);
        if mode != WORKS {
            let (message, status) = match mode {
                LIMITED => ("gh: API rate limit exceeded (HTTP 403)", Some(403)),
                _ => ("error connecting to api.github.com", None),
            };
            if path != "rate_limit" {
                return Err(GhRunError {
                    message: message.into(),
                    not_found: false,
                    status,
                    kind: git_canvas_core::gh_cli::GhFailure::Other,
                });
            }
        }
        if path == "rate_limit" {
            return Ok(
                r#"{"resources":{"core":{"reset":1798034700},"graphql":{"reset":1798034700}}}"#
                    .into(),
            );
        }
        if path.starts_with("user/repos") {
            if !path.ends_with("&page=1") {
                return Ok("[]".into());
            }
            let repos: Vec<String> = (0..self.repos)
                .map(|n| format!(r#"{{"full_name":"{user}/r{n}","private":{},"html_url":"https://github.com/{user}/r{n}"}}"#, n % 2 == 0))
                .collect();
            return Ok(format!("[{}]", repos.join(",")));
        }
        if let Some(rest) = path.strip_prefix("repos/") {
            let mut parts = rest.split(['/', '?']);
            let (owner, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let sha = parts.nth(1).unwrap_or("");
            if sha.len() != 40 {
                return Ok("{}".into());
            }
            return Ok(self.files(owner, name, sha));
        }
        let (query, owner, name) = (field("query="), field("owner="), field("name="));
        let page = r#""pageInfo":{"hasNextPage":false,"endCursor":null}"#;
        if query.contains("history(") {
            return Ok(self.history(&owner, &name, !field("cursor=").is_empty()));
        }
        if query.contains("associatedPullRequests") {
            let n: usize = field("oid=")
                .get(39..)
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
            let pr = |number: usize| {
                format!(
                    r#"{{"number":{number},"title":"{owner}~ Bản đồ {number}","body":"{owner}~ Vì sao\nlàm thế này","state":"MERGED","isDraft":false,"url":"https://github.com/{owner}/{name}/pull/{number}","author":{{"login":"{owner}"}},"comments":{{"totalCount":2}}}}"#
                )
            };
            let prs = match n {
                0 => pr(7),
                1 => format!("{},{}", pr(8), pr(9)),
                _ => String::new(),
            };
            let comments = if n == 0 {
                format!(
                    r#"{{"id":"C1","author":{{"login":"{owner}"}},"body":"{owner}~ ghi chú trên commit","createdAt":"2026-12-20T10:00:00Z","url":"https://github.com/{owner}/{name}"}}"#
                )
            } else {
                String::new()
            };
            return Ok(format!(
                r#"{{"data":{{"repository":{{"object":{{"associatedPullRequests":{{{page},"nodes":[{prs}]}},"comments":{{{page},"nodes":[{comments}]}}}}}}}}}}"#
            ));
        }
        let later = !field("cursor=").is_empty();
        let number = field("number=");
        let base = if later { 20 } else { 0 };
        let comments: Vec<String> = (base..base + 2)
            .map(|i| {
                format!(r#"{{"__typename":"IssueComment","id":"P{number}_{i}","author":{{"login":"{owner}"}},"body":"{owner}~ bình luận {i} trên PR {number}","createdAt":"2026-12-20T11:00:00Z","url":"https://github.com/{owner}/{name}"}}"#)
            })
            .collect();
        let page = if later {
            page.to_string()
        } else {
            r#""pageInfo":{"hasNextPage":true,"endCursor":"p1"}"#.to_string()
        };
        Ok(format!(
            r#"{{"data":{{"repository":{{"pullRequest":{{"timelineItems":{{{page},"nodes":[{}]}}}}}}}}}}"#,
            comments.join(",")
        ))
    }
}

/// The `n`th commit of a repository: `n` is its last digit.
fn sha_of(name: &str, n: usize) -> String {
    let repo: usize = name.trim_start_matches('r').parse().unwrap_or(0);
    format!("{repo:039}{n}")
}

impl GhRunner for Rich {
    fn run<'a>(
        &'a self,
        args: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
        Box::pin(async move { self.answer(args) })
    }
}

/// [`start`], with [`Rich`] behind the app.
pub(super) fn rich_desk(repos: usize, many: usize) -> (Desk, Arc<Rich>) {
    let rich = Arc::new(Rich {
        user: AtomicUsize::new(1),
        mode: AtomicUsize::new(WORKS),
        repos,
        many,
    });
    (desk_on(rich.clone()), rich)
}

/// [`start`], with `gh` behind the app and `u1` signed in.
pub(super) fn desk_on(gh: Arc<dyn GhRunner>) -> Desk {
    let mut desk = start(1);
    let mut services = test_services();
    Arc::get_mut(&mut services).expect("not shared yet").gh = GhService::with_runner(gh);
    let (mut app, _) = App::boot(services);
    let config = sample_config_and_status(r"C:\ContribFillerTests\default-repo", 0);
    let _ = app.update(Message::RepoConfigLoaded(Ok(config)));
    let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("u1"))));
    let _ = app.update(Message::SyncCompleted(Ok(sample_sync("u1", &[]))));
    app.software_gpu = true;
    app.anim.software_gpu = true;
    tick_frames(&mut app, 120);
    desk.app = app;
    desk
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

pub(super) struct Walk {
    pub desk: Desk,
    pub gh: Arc<Rich>,
    /// Answers on their way to the app.
    late: Vec<Message>,
    /// So many of the first in `late` answer calls that ended with their account. They still
    /// arrive, but hold no place in the queue.
    ended: usize,
    rng: Rng,
    log: Vec<String>,
}

impl Drop for Walk {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let from = self.log.len().saturating_sub(60);
            eprintln!("the last steps:\n{}", self.log[from..].join("\n"));
        }
    }
}

impl Walk {
    pub(super) fn new(seed: u64, repos: usize, many: usize) -> Self {
        let (mut desk, gh) = rich_desk(repos, many);
        desk.held = Some(Vec::new());
        let mut walk = Walk {
            desk,
            gh,
            late: Vec::new(),
            ended: 0,
            rng: Rng(seed.wrapping_mul(0x9E37_79B9) | 1),
            log: Vec::new(),
        };
        walk.desk.tell(Message::Explore(Explored::Enter));
        walk.collect();
        walk.deepen();
        walk
    }

    /// Opens a repository and two commits and pulls a file out, so that a session starts where
    /// there is something to break.
    fn deepen(&mut self) {
        self.drain();
        let repo = self
            .desk
            .app
            .explore
            .tree
            .nodes()
            .iter()
            .find(|n| matches!(n.key, Key::Repo(_)))
            .map(|n| n.key.clone());
        let Some(repo) = repo else { return };
        self.desk.tell(explored(MapEvent::Load(repo.clone())));
        self.drain();
        for _ in 0..2 {
            let closed = self
                .desk
                .app
                .explore
                .tree
                .nodes()
                .iter()
                .find(|n| matches!(n.key, Key::Commit(..)) && n.branch == Branch::NotLoaded);
            let Some(key) = closed.map(|n| n.key.clone()) else {
                return;
            };
            self.desk.tell(explored(MapEvent::Load(key)));
            self.drain();
        }
        for n in 0..6 {
            self.open_file(n > 0);
        }
        self.pull_out();
        self.settle();
    }

    fn drain(&mut self) {
        for _ in 0..100 {
            self.collect();
            if self.late.is_empty() {
                return;
            }
            self.deliver(0);
        }
    }

    /// ⧉ on the first section header of the shared card, or a drag of that header.
    fn pull_out(&mut self) {
        let shared = self
            .card_rects()
            .into_iter()
            .find(|(_, card)| card.shared && card.sections.len() > 1);
        let Some((rect, card)) = shared else { return };
        let scale = self.desk.app.explore.state.borrow().scale();
        let y = rect.y + 52.0 * scale;
        if self.rng.chance(60) {
            let at = Point::new(rect.x + (card.rect().width - 111.0) * scale, y);
            self.log.push(format!("pull out button {at:?}"));
            self.click(at);
        } else {
            let (at, to) = (Point::new(rect.x + 40.0 * scale, y), self.point());
            self.log.push(format!("pull out drag {at:?} -> {to:?}"));
            self.desk.move_to(at);
            self.desk.mouse(mouse::Event::ButtonPressed(LEFT));
            self.desk.move_to(to);
            self.desk.mouse(mouse::Event::ButtonReleased(LEFT));
        }
    }

    /// Goes to a file, pull request or comment and clicks it, as a person would.
    fn open_file(&mut self, ctrl: bool) {
        let items: Vec<Key> = self
            .desk
            .app
            .explore
            .tree
            .nodes()
            .iter()
            .filter(|n| n.key.is_item())
            .map(|n| n.key.clone())
            .collect();
        if items.is_empty() || !self.desk.app.explore.is_open() {
            return;
        }
        let key = items[self.rng.below(items.len())].clone();
        self.log.push(format!("open item ctrl={ctrl} {key:?}"));
        self.desk
            .tell(Message::Explore(Explored::Show(key.clone())));
        self.collect();
        self.settle();
        let explore = &self.desk.app.explore;
        let Some(at) = explore.tree.find(&key) else {
            return;
        };
        let point = {
            let state = explore.state.borrow();
            let Some(rect) = state.layout()[at] else {
                return;
            };
            let point = state.camera.to_screen(rect.center());
            if !Rectangle::with_size(state.view()).contains(point) {
                return;
            }
            point + CORNER
        };
        if ctrl {
            self.modifiers(keyboard::Modifiers::CTRL);
        }
        self.click(point);
        if ctrl {
            self.modifiers(keyboard::Modifiers::empty());
        }
    }

    /// Runs the tasks the app asked for; answers to Explore wait in `late`.
    fn collect(&mut self) {
        for _ in 0..20 {
            let tasks = std::mem::take(self.desk.held.as_mut().expect("held"));
            if tasks.is_empty() {
                return;
            }
            for task in tasks {
                for message in self.desk.finish(task) {
                    if matches!(message, Message::Explore(_)) {
                        self.late.push(message);
                    }
                }
            }
        }
        panic!("tasks without end");
    }

    fn deliver(&mut self, at: usize) {
        let message = self.late.remove(at);
        self.ended -= usize::from(at < self.ended);
        self.log.push(format!("deliver {message:?}"));
        self.desk.tell(message);
        self.collect();
    }

    fn running(&self) -> usize {
        self.late[self.ended..]
            .iter()
            .map(|message| match format!("{message:?}") {
                text if text.contains("Reply::Commit") => 2,
                text if text.contains("Reply::") => 1,
                _ => 0,
            })
            .sum()
    }

    fn point(&mut self) -> Point {
        let (w, h) = (
            self.desk.size.width.max(1.0) as usize,
            self.desk.size.height.max(1.0) as usize,
        );
        Point::new(self.rng.below(w) as f32, self.rng.below(h) as f32)
    }

    /// The window rectangle of every card.
    fn card_rects(&self) -> Vec<(Rectangle, Card)> {
        let state = self.desk.app.explore.state.borrow();
        state
            .cards
            .all()
            .map(|card| {
                let world = card.rect();
                let at = state.camera.to_screen(world.position()) + CORNER;
                (
                    Rectangle::new(at, world.size() * state.scale()),
                    card.clone(),
                )
            })
            .collect()
    }

    /// Somewhere on a card that does something: a button, an edge, a header or the text.
    fn spot(&mut self) -> Option<(Point, &'static str)> {
        let cards = self.card_rects();
        if cards.is_empty() {
            return None;
        }
        let (rect, card) = cards[self.rng.below(cards.len())].clone();
        let scale = self.desk.app.explore.state.borrow().scale();
        let (x, y) = (
            self.rng.below(100) as f32 / 100.0,
            self.rng.below(100) as f32 / 100.0,
        );
        Some(match self.rng.below(7) {
            0 => {
                let buttons = header_buttons(&card);
                let (_, button) = &buttons[self.rng.below(buttons.len())];
                let centre = button.center();
                (
                    rect.position() + Vector::new(centre.x, centre.y) * scale,
                    "button",
                )
            }
            // Section headers and their buttons sit under the card header.
            1 => (
                rect.position()
                    + Vector::new(
                        card.rect().width * x,
                        38.0 + 14.0 + 29.0 * (self.rng.below(3) as f32),
                    ) * scale,
                "section",
            ),
            2 => (
                Point::new(
                    rect.x + card.rect().width * scale
                        - (8.0 + 24.0 * (self.rng.below(5) as f32)) * scale,
                    rect.y + 52.0 * scale,
                ),
                "section button",
            ),
            3 => {
                let edge = [Edge::Right, Edge::Bottom, Edge::Corner][self.rng.below(3)];
                let at = match edge {
                    Edge::Right => Point::new(
                        rect.x + rect.width - 3.0 * scale,
                        rect.y + rect.height * 0.6,
                    ),
                    Edge::Bottom => Point::new(
                        rect.x + rect.width * 0.4,
                        rect.y + rect.height - 3.0 * scale,
                    ),
                    Edge::Corner => Point::new(
                        rect.x + rect.width - 6.0 * scale,
                        rect.y + rect.height - 6.0 * scale,
                    ),
                };
                (at, "edge")
            }
            4 => (
                Point::new(rect.x + rect.width * 0.3, rect.y + 16.0 * scale),
                "header",
            ),
            5 => (
                Point::new(
                    rect.x + rect.width * 0.5,
                    rect.y + rect.height * (0.3 + 0.6 * y),
                ),
                "divider",
            ),
            _ => (
                Point::new(rect.x + rect.width * x, rect.y + rect.height * y),
                "card",
            ),
        })
    }

    /// The window point of a node that is on screen.
    fn node_spot(&mut self) -> Option<(Point, Key)> {
        let explore = &self.desk.app.explore;
        let state = explore.state.borrow();
        let view = Rectangle::with_size(state.view());
        let seen: Vec<(Point, Key)> = explore
            .tree
            .nodes()
            .iter()
            .zip(state.layout())
            .filter_map(|(node, rect)| {
                let at = state.camera.to_screen((*rect)?.center());
                view.contains(at).then(|| (at + CORNER, node.key.clone()))
            })
            .collect();
        drop(state);
        (!seen.is_empty()).then(|| seen[self.rng.below(seen.len())].clone())
    }

    /// Any node, on screen or not.
    fn any_node(&mut self) -> Key {
        let nodes = self.desk.app.explore.tree.nodes();
        let at = self.rng.below(nodes.len());
        nodes[at].key.clone()
    }

    fn click(&mut self, at: Point) {
        self.desk.move_to(at);
        self.desk.mouse(mouse::Event::ButtonPressed(LEFT));
        self.desk.mouse(mouse::Event::ButtonReleased(LEFT));
    }

    fn modifiers(&mut self, modifiers: keyboard::Modifiers) {
        self.desk
            .send(Event::Keyboard(keyboard::Event::ModifiersChanged(
                modifiers,
            )));
    }

    fn key(&mut self, key: keyboard::Key, modifiers: keyboard::Modifiers) {
        // What the app's subscription makes of Esc while something is over the screen.
        let escape = key == keyboard::Key::Named(keyboard::key::Named::Escape);
        let over = self.desk.app.active_drawer.is_some() || self.desk.app.autofill_modal.open;
        self.desk.send(Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyF),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }));
        if escape && over {
            self.desk.tell(Message::EscapePressed);
        }
    }

    fn account(&mut self) {
        let what = self.rng.below(5);
        self.change_account(what);
    }

    fn change_account(&mut self, what: usize) {
        self.log.push(format!("account {what}"));
        let before = self.desk.app.explore.login().map(str::to_string);
        match what {
            0 => {
                let next = self.gh.user.fetch_add(1, Ordering::SeqCst) + 1;
                self.desk
                    .tell(Message::AccountStatusLoaded(gh_account(Some(&format!(
                        "u{next}"
                    )))));
            }
            1 => {
                self.gh.user.fetch_add(1, Ordering::SeqCst);
                self.desk
                    .tell(Message::AccountStatusLoaded(gh_account(None)));
            }
            2 => self.desk.tell(Message::SetAuthMode(AuthMode::Public)),
            3 => self.desk.tell(Message::SetAuthMode(AuthMode::Gh)),
            _ => {
                let user = format!("u{}", self.gh.user.load(Ordering::SeqCst));
                self.desk
                    .tell(Message::AccountStatusLoaded(gh_account(Some(&user))));
            }
        }
        if self.desk.app.explore.login() != before.as_deref() {
            self.ended = self.late.len();
        }
    }

    fn step(&mut self) {
        use keyboard::key::Named;
        let none = keyboard::Modifiers::empty();
        if !self.late.is_empty() && self.rng.chance(20) {
            let at = self.rng.below(self.late.len());
            self.deliver(at);
        }
        if self.desk.app.explore.is_open() && self.rng.chance(8) {
            let ctrl = self.rng.chance(70);
            self.open_file(ctrl);
            return;
        }
        if self.desk.app.explore.is_open() && self.rng.chance(8) {
            self.pull_out();
            return;
        }
        let what = self.rng.below(100);
        let exploring = self.desk.app.explore.is_open();
        if !exploring && self.rng.chance(85) {
            self.log.push("enter".into());
            self.desk.tell(Message::Explore(Explored::Enter));
            return;
        }
        match what {
            // A node, with or without Ctrl.
            0..=19 => {
                if let Some((at, key)) = self.node_spot() {
                    let ctrl = self.rng.chance(35);
                    self.log.push(format!("click node ctrl={ctrl} {key:?}"));
                    if ctrl {
                        self.modifiers(keyboard::Modifiers::CTRL);
                    }
                    self.click(at);
                    if ctrl {
                        self.modifiers(none);
                    }
                }
            }
            20..=33 => {
                if let Some((at, part)) = self.spot() {
                    let twice = self.rng.chance(15);
                    self.log
                        .push(format!("click card {part} twice={twice} {at:?}"));
                    self.click(at);
                    if twice {
                        self.click(at);
                    }
                }
            }
            34..=43 => {
                if let Some((at, part)) = self.spot() {
                    let to = self.point();
                    let release = self.rng.chance(75);
                    self.log
                        .push(format!("drag {part} {at:?} -> {to:?} release={release}"));
                    self.desk.move_to(at);
                    self.desk.mouse(mouse::Event::ButtonPressed(LEFT));
                    self.desk.move_to(to);
                    if release {
                        self.desk.mouse(mouse::Event::ButtonReleased(LEFT));
                    }
                }
            }
            44..=47 => {
                let (from, to) = (self.point(), self.point());
                self.log.push(format!("drag map {from:?} -> {to:?}"));
                self.desk.move_to(from);
                self.desk.mouse(mouse::Event::ButtonPressed(LEFT));
                self.desk.move_to(to);
                self.desk.mouse(mouse::Event::ButtonReleased(LEFT));
            }
            48..=55 => {
                let at = match self.spot() {
                    Some((at, _)) if self.rng.chance(60) => at,
                    _ => self.point(),
                };
                let ctrl = self.rng.chance(20);
                let y = [-20.0, -3.0, -1.0, -0.3, 0.3, 1.0, 3.0, 20.0][self.rng.below(8)];
                self.log.push(format!("wheel {y} ctrl={ctrl} {at:?}"));
                if ctrl {
                    self.modifiers(keyboard::Modifiers::CTRL);
                }
                self.desk.move_to(at);
                let delta = mouse::ScrollDelta::Lines { x: 0.0, y };
                self.desk.mouse(mouse::Event::WheelScrolled { delta });
                if ctrl {
                    self.modifiers(none);
                }
            }
            56..=66 => {
                let named = [
                    Named::Escape,
                    Named::Enter,
                    Named::Space,
                    Named::Backspace,
                    Named::ArrowLeft,
                    Named::ArrowRight,
                    Named::ArrowUp,
                    Named::ArrowDown,
                ];
                let letters = ["+", "-", "0", "f"];
                let (key, modifiers) = if self.rng.chance(70) {
                    (
                        keyboard::Key::Named(named[self.rng.below(named.len())]),
                        none,
                    )
                } else {
                    let ctrl = self.rng.chance(50);
                    let modifiers = if ctrl {
                        keyboard::Modifiers::CTRL
                    } else {
                        none
                    };
                    (
                        keyboard::Key::Character(letters[self.rng.below(4)].into()),
                        modifiers,
                    )
                };
                self.log.push(format!("key {key:?} {modifiers:?}"));
                self.key(key, modifiers);
            }
            67..=70 => {
                const SIZES: [(f32, f32); 9] = [
                    (0.0, 0.0),
                    (10.0, 10.0),
                    (270.0, 200.0),
                    (600.0, 500.0),
                    (1120.0, 720.0),
                    (1360.0, 860.0),
                    (1900.0, 980.0),
                    (1360.0, 0.0),
                    (3840.0, 2100.0),
                ];
                let (w, h) = SIZES[self.rng.below(SIZES.len())];
                self.log.push(format!("resize {w}x{h}"));
                self.desk.size = Size::new(w, h);
            }
            // Buttons and rows by their words.
            71..=76 => {
                let texts = self.desk.texts();
                if !texts.is_empty() {
                    let (rect, text) = texts[self.rng.below(texts.len())].clone();
                    self.log.push(format!("click text {text:?}"));
                    self.click(rect.center());
                }
            }
            77 => {
                self.log.push("refresh".into());
                self.desk.tell(Message::Explore(Explored::Refresh));
            }
            78 => {
                let key = self.any_node();
                self.log.push(format!("show {key:?}"));
                self.desk.tell(Message::Explore(Explored::Show(key)));
            }
            79 => {
                let key = self.any_node();
                self.log.push(format!("load {key:?}"));
                self.desk.tell(explored(MapEvent::Load(key)));
            }
            80 => {
                let chosen = self.desk.chosen();
                if !chosen.is_empty() {
                    let key = chosen[self.rng.below(chosen.len())].clone();
                    self.log.push(format!("show chosen {key:?}"));
                    self.desk.tell(Message::Explore(Explored::Show(key)));
                }
            }
            81 => {
                // The fill button.
                let rects = self.card_rects();
                if !rects.is_empty() {
                    let (rect, card) = &rects[self.rng.below(rects.len())];
                    let fill = header_buttons(card)
                        .into_iter()
                        .find(|(zone, _)| matches!(zone, Zone::Fill));
                    if let Some((_, button)) = fill {
                        let scale = self.desk.app.explore.state.borrow().scale();
                        let centre = button.center();
                        let at = rect.position() + Vector::new(centre.x, centre.y) * scale;
                        self.log.push(format!("fill button {at:?}"));
                        self.click(at);
                    }
                }
            }
            82 => {
                if self.rng.chance(40) {
                    self.account();
                }
            }
            83 => {
                let step = [StepId::Sync, StepId::Repo, StepId::Paint][self.rng.below(3)];
                self.log.push(format!("leave to {step:?}"));
                self.desk.tell(Message::SelectStep(step));
            }
            84 => {
                self.log.push("drawer".into());
                match self.rng.below(3) {
                    0 => self.desk.tell(Message::ToggleDrawer(DrawerTab::Repo)),
                    1 => self.desk.tell(Message::CloseDrawer),
                    _ => self.desk.tell(Message::OpenAutoFillModal),
                }
            }
            85 => {
                self.log.push("unfocused".into());
                self.desk.send(Event::Window(window::Event::Unfocused));
            }
            86 => {
                let mode = [WORKS, WORKS, WORKS, OFFLINE, LIMITED][self.rng.below(5)];
                self.log.push(format!("mode {mode}"));
                self.gh.mode.store(mode, Ordering::SeqCst);
            }
            87 => {
                self.log.push("release".into());
                self.desk.mouse(mouse::Event::ButtonReleased(LEFT));
            }
            88..=93 => {
                let cards = self.card_rects();
                if !cards.is_empty() {
                    // A button of a section or of a card header.
                    if let Some((at, part)) = self.spot() {
                        self.log.push(format!("press {part} {at:?}"));
                        self.click(at);
                    }
                }
            }
            _ => {
                if !self.late.is_empty() {
                    let at = self.rng.below(self.late.len());
                    self.deliver(at);
                }
            }
        }
    }

    pub(super) fn check(&self) {
        let explore = &self.desk.app.explore;
        let state = explore.state.borrow();
        let origin = state.camera.to_screen(Point::ORIGIN);
        let scale = state.scale();
        assert!(
            scale.is_finite() && scale > 0.0 && origin.x.is_finite() && origin.y.is_finite(),
            "{scale} {origin:?}"
        );
        let cards: Vec<&Card> = state.cards.all().collect();
        assert!(cards.len() <= 4, "{} cards", cards.len());
        assert_eq!(
            cards.iter().filter(|card| card.shared).count(),
            usize::from(!cards.is_empty())
        );
        assert!(
            cards.iter().all(|card| !card.sections.is_empty()),
            "an empty card"
        );
        let mut seen = std::collections::BTreeSet::new();
        for key in state.cards.chosen() {
            assert!(seen.insert(key), "{key:?} on two cards");
        }
        for card in &cards {
            let rect = card.rect();
            assert!(
                [rect.x, rect.y, rect.width, rect.height, card.scroll]
                    .iter()
                    .all(|v| v.is_finite()),
                "{rect:?} {}",
                card.scroll
            );
            assert!(card.scroll >= 0.0);
        }
        let filled: Vec<&&Card> = cards.iter().filter(|card| card.frame.is_filled()).collect();
        assert!(filled.len() <= 1);
        if let Some(card) = filled.first() {
            let view = state.view();
            let wanted = Size::new((view.width - 20.0).max(0.0), (view.height - 20.0).max(0.0));
            assert_eq!(
                card.target().size(),
                wanted,
                "a filled card covers the map of {view:?}"
            );
        }
        assert!(self.running() <= 4, "{} calls run", self.running());

        // Nothing of an earlier account.
        let now = self.gh.user.load(Ordering::SeqCst);
        let signed = explore.login().is_some();
        let old = |text: &str| {
            (1..=now).filter(|&u| u != now || !signed).any(|u| {
                [format!("u{u}~"), format!("u{u}/")]
                    .iter()
                    .any(|mark| text.contains(mark.as_str()))
            })
        };
        for node in explore.tree.nodes() {
            assert!(
                !old(&node.title) && !old(&node.detail),
                "old node {:?} at u{now}",
                node.key
            );
        }
        for key in state.cards.chosen().chain(&state.selected) {
            assert!(!old(&format!("{key:?}")), "old key {key:?} at u{now}");
            if let Some(body) = state.cards.holds(key).and_then(|id| state.bodies.get(id)) {
                for slot in &body.slots {
                    assert!(!old(&slot.source.title), "old title on a card");
                    assert!(
                        slot.source.text.lines().iter().all(|line| !old(&line.text)),
                        "old text on a card"
                    );
                }
            }
        }
    }

    /// Delivers every answer and lets the screen come to rest; then nothing may wait and no
    /// frame may be asked for.
    pub(super) fn rest(&mut self) {
        self.log.push("rest".into());
        self.desk.mouse(mouse::Event::ButtonReleased(LEFT));
        for _ in 0..300 {
            self.collect();
            if self.late.is_empty() {
                break;
            }
            let at = self.rng.below(self.late.len());
            self.deliver(at);
        }
        assert!(self.late.is_empty(), "answers without end");
        let lost = self.desk.size.width <= 270.0 || self.desk.size.height <= 100.0;
        if lost {
            self.desk.size = Size::new(1360.0, 860.0);
        }
        if !self.desk.app.explore.is_open() {
            self.desk.tell(Message::Explore(Explored::Enter));
        }
        if self.desk.app.active_drawer.is_some() || self.desk.app.autofill_modal.open {
            self.desk.tell(Message::EscapePressed);
        }
        self.settle();
        self.collect();
        if !self.late.is_empty() {
            return;
        }
        self.check();
        for _ in 0..3 {
            assert_eq!(self.desk.frame(), 0, "a message at rest");
            assert!(!self.desk.asks, "a frame asked for at rest");
        }
        let explore = &self.desk.app.explore;
        for node in explore.tree.nodes() {
            assert_ne!(
                node.branch,
                Branch::Loading,
                "{:?} waits for ever",
                node.key
            );
        }
        let state = explore.state.borrow();
        for key in state.cards.chosen() {
            let id = state.cards.holds(key).expect("a card");
            let slot = state.bodies.get(id).and_then(|body| body.slot(key));
            let slot = slot.unwrap_or_else(|| panic!("{key:?} has no section"));
            assert!(
                !slot.source.is_loading(),
                "the card of {key:?} waits for ever"
            );
        }
        if let Some(id) = state.cards.filled() {
            let card = state.cards.get(id).expect("the filled card");
            let corner = state.camera.to_screen(card.rect().position());
            assert!(
                corner.distance(Point::new(10.0, 10.0)) < 1.0,
                "filled card at {corner:?}"
            );
            assert!(
                (state.scale() - 1.0).abs() < 1e-2,
                "filled at {}",
                state.scale()
            );
        }
    }

    /// Frames until the screen rests; answers that come of them wait in `late`.
    fn settle(&mut self) {
        for _ in 0..600 {
            let said = self.desk.frame();
            self.collect();
            if said == 0 && !self.desk.asks {
                return;
            }
        }
        panic!("the screen never comes to rest");
    }

    /// The most cards and chosen keys seen at once, and how many steps had a filled card.
    pub(super) fn run(&mut self, steps: usize) -> (usize, usize, usize) {
        let mut seen = (0, 0, 0);
        for step in 0..steps {
            self.step();
            self.collect();
            for _ in 0..self.rng.below(3) {
                self.desk.frame();
                self.collect();
            }
            self.check();
            let state = self.desk.app.explore.state.borrow();
            seen.0 = seen.0.max(state.cards.all().count());
            seen.1 = seen.1.max(state.cards.chosen().count());
            seen.2 += usize::from(state.cards.filled().is_some());
            drop(state);
            if step % 40 == 39 {
                self.rest();
            }
        }
        self.rest();
        seen
    }
}

fn number(name: &str, or: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(or)
}

#[test]
fn a_long_mixed_session_keeps_the_map_sound() {
    let steps = number("EXPLORE_WALK_STEPS", 90) as usize;
    let first = number("EXPLORE_WALK_FIRST", 1);
    for seed in first..first + number("EXPLORE_WALK_SEEDS", 2) {
        let (cards, chosen, filled) = Walk::new(seed, 3, 24).run(steps);
        eprintln!("seed {seed}: cards {cards}, chosen {chosen}, filled steps {filled}");
    }
}

/// Calls end with their account, so their late answers hold none of the four places.
#[test]
fn answers_of_an_earlier_account_are_not_counted_as_running() {
    let mut walk = Walk::new(1, 6, 24);
    walk.drain();
    let closed: Vec<Key> = walk
        .desk
        .app
        .explore
        .tree
        .nodes()
        .iter()
        .filter(|n| matches!(n.key, Key::Repo(_)) && n.branch == Branch::NotLoaded)
        .map(|n| n.key.clone())
        .collect();
    for key in closed {
        walk.desk.tell(explored(MapEvent::Load(key)));
        walk.collect();
    }
    assert_eq!(walk.running(), 4, "every place is taken");

    walk.change_account(0);
    walk.collect();
    assert_eq!(walk.running(), 1, "only the list of the new account");
    assert!(walk.late.len() > 4, "the old answers are still on their way");
    walk.check();
    walk.drain();
    assert_eq!((walk.running(), walk.ended), (0, 0));
}
