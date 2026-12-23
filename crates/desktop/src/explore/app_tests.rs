//! Explore inside the app: real events on the real screen, and a `gh` that answers from memory.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use git_canvas_core::browse::{RepoId, Sha};
use git_canvas_core::gh_cli::{GhRunError, GhRunner, GhService};
use git_canvas_core::models::AuthMode;
use git_canvas_core::workflow::StepId;
use iced::advanced::clipboard;
use iced::futures::{FutureExt, StreamExt};
use iced::{keyboard, mouse, window, Event, Point, Rectangle, Renderer, Size, Task, Vector};
use iced_runtime::user_interface::{Cache, State, UserInterface};
use iced_runtime::{task, Action};

use super::cards::Card;
use super::key::Key;
use super::load::Loader;
use super::map::MapEvent;
use super::state::Command;
use super::tree::{Branch, Tree};
use super::Message as Explored;
use crate::app::tests::{gh_account, sample_config_and_status, sample_sync, test_services, tick_frames};
use crate::app::{App, Message};
use crate::ui_audit_tests::measure_and_audit;
use crate::views::guide_zone::{overlay_harness, DrawerTab};

/// Where the map's corner is in the window: past the sidebar.
const CORNER: Vector = Vector::new(12.0 + 232.0 + 12.0, 12.0);
const LEFT: mouse::Button = mouse::Button::Left;
/// More messages than any of these tests leads to.
const MOST: usize = 400;

mod choice;
mod failures;
mod walk;

/// `me/r0`, `me/r1`, …: each with two commits, the first with three files and a pull request,
/// the second with one file.
struct Gh {
    repos: usize,
    calls: Mutex<Vec<String>>,
    running: AtomicUsize,
    most_running: AtomicUsize,
    /// `me/r0` is not listed any more.
    gone: AtomicBool,
    offline: AtomicBool,
    /// Calls that have begun do not end.
    stuck: AtomicBool,
}

impl Gh {
    fn answer(&self, asked: &str, query: &str) -> String {
        let page = r#""pageInfo":{"hasNextPage":false,"endCursor":null}"#;
        let repo = asked.split("name=").nth(1).map_or("", |rest| rest.split(' ').next().unwrap_or(""));
        if asked.starts_with("api user/repos") {
            let from = usize::from(self.gone.load(Ordering::SeqCst));
            let items: Vec<String> = (from..self.repos)
                .map(|n| {
                    format!(r#"{{"full_name":"me/r{n}","private":true,"html_url":"https://github.com/me/r{n}"}}"#)
                })
                .collect();
            return format!("[{}]", items.join(","));
        }
        if asked.starts_with("api repos/") {
            let first = asked.contains(&"1".repeat(40));
            let names: &[&str] = if first { &["src/a.rs", "src/b.rs", "src/c.rs"] } else { &["notes.md"] };
            let files: Vec<String> = names
                .iter()
                .map(|name| {
                    let patch = format!("@@ -1 +1 @@\\n-old {name}\\n+new {name}");
                    format!(
                        r#"{{"filename":"{name}","status":"modified","additions":1,"deletions":1,"blob_url":"https://github.com/me/r0/blob/x/{name}","patch":"{patch}"}}"#
                    )
                })
                .collect();
            return format!(r#"{{"html_url":"u","parents":[],"files":[{}]}}"#, files.join(","));
        }
        if query.contains("history(") {
            let node = |digit: &str, title: &str| {
                let sha = digit.repeat(40);
                format!(
                    r#"{{"oid":"{sha}","messageHeadline":"{title} {repo}","committedDate":"2026-12-01T12:00:00Z","additions":3,"deletions":3,"url":"https://github.com/me/{repo}/commit/{sha}","parents":{{"totalCount":1}},"statusCheckRollup":{{"state":"SUCCESS"}},"author":{{"name":"Me","user":{{"login":"me"}}}}}}"#
                )
            };
            let nodes = format!("{},{}", node("1", "Sửa nhịp chờ"), node("2", "Ghi chú"));
            return format!(
                r#"{{"data":{{"repository":{{"defaultBranchRef":{{"target":{{"history":{{{page},"nodes":[{nodes}]}}}}}}}}}}}}"#
            );
        }
        if query.contains("associatedPullRequests") {
            let pr = r#"{"number":7,"title":"Bản đồ","body":"Vì sao\nlàm thế này","state":"MERGED","isDraft":false,"url":"https://github.com/me/r0/pull/7","author":{"login":"me"},"comments":{"totalCount":0}}"#;
            let prs = if asked.contains(&"1".repeat(40)) { pr } else { "" };
            return format!(
                r#"{{"data":{{"repository":{{"object":{{"associatedPullRequests":{{{page},"nodes":[{prs}]}},"comments":{{{page},"nodes":[]}}}}}}}}}}"#
            );
        }
        format!(r#"{{"data":{{"repository":{{"pullRequest":{{"timelineItems":{{{page},"nodes":[]}}}}}}}}}}"#)
    }
}

/// A call that has begun, until it ends or is stopped.
struct Running<'a>(&'a AtomicUsize);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl GhRunner for Gh {
    fn run<'a>(
        &'a self,
        args: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
        Box::pin(async move {
            let running = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_running.fetch_max(running, Ordering::SeqCst);
            let running = Running(&self.running);
            // Lets every other call that may run at the same time begin.
            for _ in 0..3 {
                tokio::task::yield_now().await;
            }
            for _ in 0..MOST {
                if self.stuck.load(Ordering::SeqCst) {
                    tokio::task::yield_now().await;
                }
            }
            drop(running);
            let query = args.iter().find(|arg| arg.starts_with("query=")).map_or("", |q| q.as_str());
            let asked: Vec<&str> =
                args.iter().map(String::as_str).filter(|arg| !arg.starts_with("query=")).collect();
            let asked = asked.join(" ");
            let mut calls = self.calls.lock().expect("calls");
            calls.push(asked.clone());
            assert!(calls.len() < MOST, "asked too often");
            if self.offline.load(Ordering::SeqCst) {
                return Err(GhRunError {
                    message: "error connecting to api.github.com".into(),
                    not_found: false,
                    status: None,
                    kind: git_canvas_core::gh_cli::GhFailure::Other,
                });
            }
            Ok(self.answer(&asked, query))
        })
    }
}

/// The app in a window, driven event by event.
struct Desk {
    app: App,
    gh: Arc<Gh>,
    renderer: Renderer,
    cache: Cache,
    size: Size,
    pointer: Point,
    now: Instant,
    clipboard: Vec<String>,
    /// What would have gone to the browser.
    opened: Vec<String>,
    /// The last event left a frame asked for.
    asks: bool,
    /// Holds back what the tasks would do.
    held: Option<Vec<Task<Message>>>,
}

fn start(repos: usize) -> Desk {
    let gh = Arc::new(Gh {
        repos,
        calls: Mutex::default(),
        running: AtomicUsize::new(0),
        most_running: AtomicUsize::new(0),
        gone: AtomicBool::new(false),
        offline: AtomicBool::new(false),
        stuck: AtomicBool::new(false),
    });
    let mut services = test_services();
    Arc::get_mut(&mut services).expect("not shared yet").gh = GhService::with_runner(gh.clone());
    // What the app asks at its start is answered by hand.
    let (mut app, _) = App::boot(services);
    let config = sample_config_and_status(r"C:\ContribFillerTests\default-repo", 0);
    let _ = app.update(Message::RepoConfigLoaded(Ok(config)));
    let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("me"))));
    let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[]))));
    // The moving glass asks for frames of its own.
    app.software_gpu = true;
    app.anim.software_gpu = true;
    tick_frames(&mut app, 120);
    crate::theme::register_bundled_fonts_for_test();
    Desk {
        app,
        gh,
        renderer: crate::theme::test_renderer(13.0),
        cache: Cache::new(),
        size: Size::new(1360.0, 860.0),
        pointer: Point::new(-1.0, -1.0),
        now: Instant::now(),
        clipboard: Vec::new(),
        opened: Vec::new(),
        asks: false,
        held: None,
    }
}

/// [`start`] with Explore on screen.
fn exploring(repos: usize) -> Desk {
    let mut desk = start(repos);
    desk.tell(Message::Explore(Explored::Enter));
    desk.settle();
    desk
}

impl Desk {
    /// Hands the app a message and everything that follows from it.
    fn tell(&mut self, message: Message) {
        let mut line = vec![message];
        for _ in 0..MOST {
            if line.is_empty() {
                return;
            }
            let message = line.remove(0);
            if let Message::OpenExternalUrl(url) = message {
                self.opened.push(url);
                continue;
            }
            let task = self.app.update(message);
            match &mut self.held {
                Some(held) => held.push(task),
                None => line.extend(self.finish(task)),
            }
        }
        panic!("the app never comes to rest");
    }

    /// Runs a task to its end and returns what it says.
    fn finish(&mut self, task: Task<Message>) -> Vec<Message> {
        let Some(stream) = task::into_stream(task) else { return Vec::new() };
        let runtime = tokio::runtime::Builder::new_current_thread().build().expect("runtime");
        let actions: Vec<Action<Message>> = runtime.block_on(stream.take(MOST).collect());
        let mut messages = Vec::new();
        for action in actions {
            match action {
                Action::Output(message) => messages.push(message),
                Action::Clipboard(iced_runtime::clipboard::Action::Write { contents, .. }) => {
                    self.clipboard.push(contents);
                }
                Action::Widget(mut operation) => {
                    self.with_ui(|ui, renderer, _| ui.operate(renderer, operation.as_mut()));
                }
                _ => {}
            }
        }
        messages
    }

    fn with_ui<T>(
        &mut self,
        run: impl FnOnce(&mut UserInterface<'_, Message, iced::Theme, Renderer>, &mut Renderer, mouse::Cursor) -> T,
    ) -> T {
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(self.app.view(), self.size, cache, &mut self.renderer);
        let out = run(&mut ui, &mut self.renderer, mouse::Cursor::Available(self.pointer));
        self.cache = ui.into_cache();
        out
    }

    fn send(&mut self, event: Event) -> usize {
        let mut messages = Vec::new();
        let state = self.with_ui(|ui, renderer, cursor| {
            ui.update(&[event], cursor, renderer, &mut clipboard::Null, &mut messages).0
        });
        self.asks = match state {
            State::Outdated => true,
            State::Updated { redraw_request, .. } => redraw_request != window::RedrawRequest::Wait,
        };
        let count = messages.len();
        for message in messages {
            self.tell(message);
        }
        count
    }

    fn frame(&mut self) -> usize {
        self.now += Duration::from_millis(16);
        self.send(Event::Window(window::Event::RedrawRequested(self.now)))
    }

    /// Frames until none is asked for and nothing is said.
    fn settle(&mut self) {
        self.frames_to_rest();
    }

    /// [`Self::settle`], and how many frames it took.
    fn frames_to_rest(&mut self) -> usize {
        for count in 1..=300 {
            if self.frame() == 0 && !self.asks {
                return count;
            }
        }
        panic!("the screen never comes to rest");
    }

    /// Checks that the screen, once at rest, asks for no frame and says nothing.
    fn rests(&mut self, what: &str) {
        self.settle();
        for _ in 0..5 {
            assert_eq!(self.frame(), 0, "{what}: no message");
            assert!(!self.asks, "{what}: no frame");
        }
    }

    fn mouse(&mut self, event: mouse::Event) {
        self.send(Event::Mouse(event));
    }

    fn move_to(&mut self, at: Point) {
        self.pointer = at;
        self.mouse(mouse::Event::CursorMoved { position: at });
    }

    fn click(&mut self, at: Point) {
        self.move_to(at);
        self.mouse(mouse::Event::ButtonPressed(LEFT));
        self.mouse(mouse::Event::ButtonReleased(LEFT));
        self.settle();
    }

    fn drag(&mut self, from: Point, to: Point) {
        self.move_to(from);
        self.mouse(mouse::Event::ButtonPressed(LEFT));
        self.move_to(from + (to - from) * 0.5);
        self.move_to(to);
        self.mouse(mouse::Event::ButtonReleased(LEFT));
        self.settle();
    }

    fn ctrl_click(&mut self, at: Point) {
        for modifiers in [keyboard::Modifiers::CTRL, keyboard::Modifiers::empty()] {
            self.send(Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)));
            if modifiers.control() {
                self.click(at);
            }
        }
    }

    fn wheel(&mut self, at: Point) {
        self.move_to(at);
        let delta = mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 };
        self.mouse(mouse::Event::WheelScrolled { delta });
        self.settle();
    }

    fn press(&mut self, named: keyboard::key::Named) {
        let key = keyboard::Key::Named(named);
        self.send(Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        }));
        self.settle();
    }

    fn texts(&self) -> Vec<(Rectangle, String)> {
        overlay_harness::layout_with_texts(self.app.view(), self.size).1
    }

    fn find(&self, wanted: &str) -> Option<Rectangle> {
        self.texts().into_iter().find(|(_, text)| text == wanted).map(|(at, _)| at)
    }

    fn click_text(&mut self, wanted: &str) {
        let at = self.find(wanted).unwrap_or_else(|| panic!("{wanted:?} is not in {:?}", self.texts()));
        self.click(at.center());
    }

    /// The middle of a node in the window.
    fn node(&self, key: &Key) -> Point {
        let explore = &self.app.explore;
        let at = explore.tree.find(key).unwrap_or_else(|| panic!("{key:?} is not in the tree"));
        let state = explore.state.borrow();
        let rect = state.layout()[at].unwrap_or_else(|| panic!("{key:?} is hidden"));
        state.camera.to_screen(rect.center()) + CORNER
    }

    fn click_node(&mut self, key: &Key) {
        let at = self.node(key);
        self.click(at);
        assert_eq!(self.app.explore.state.borrow().selected.as_ref(), Some(key));
    }

    /// Opens a repository and its first commit with clicks.
    fn open_commit(&mut self) {
        self.click_node(&repo(0));
        self.click_node(&commit(0, 1));
    }

    fn cards(&self) -> Vec<Card> {
        self.app.explore.state.borrow().cards.all().cloned().collect()
    }

    fn chosen(&self) -> Vec<Key> {
        self.app.explore.state.borrow().cards.chosen().cloned().collect()
    }

    /// The lines on the card of an item.
    fn lines(&self, key: &Key) -> Vec<String> {
        let state = self.app.explore.state.borrow();
        let card = state.cards.holds(key).expect("a card");
        let slot = state.bodies.get(card).and_then(|body| body.slot(key)).expect("a section");
        slot.source.text.lines().iter().map(|line| line.text.to_string()).collect()
    }

    fn asked(&self, what: &str) -> usize {
        self.gh.calls.lock().expect("calls").iter().filter(|call| call.contains(what)).count()
    }
}

fn id(n: usize) -> RepoId {
    RepoId::parse(&format!("me/r{n}")).expect("repo")
}

fn sha(digit: u8) -> Sha {
    Sha::parse(&digit.to_string().repeat(40)).expect("sha")
}

fn repo(n: usize) -> Key {
    Key::Repo(id(n))
}

fn commit(n: usize, digit: u8) -> Key {
    Key::Commit(id(n), sha(digit))
}

fn file(digit: u8, path: &str) -> Key {
    Key::File(id(0), sha(digit), path.into())
}

fn pr() -> Key {
    Key::Pr(id(0), sha(1), 7)
}

fn explored(event: MapEvent) -> Message {
    Message::Explore(Explored::Map(event))
}

/// The app has a request of its own for the repositories, with another order.
const REPOS: &str = "user/repos?sort=pushed";

#[test]
fn the_sidebar_opens_the_map_and_the_repos_are_asked_once() {
    let mut desk = start(3);
    desk.settle();
    assert_eq!(desk.asked(REPOS), 0, "nothing is asked before Explore is open");
    desk.click_text("Khám phá");
    assert!(desk.app.explore.is_open());
    assert_eq!(desk.asked(REPOS), 1);
    assert!(desk.find("r2").is_some(), "{:?}", desk.texts());
    assert!(desk.find("Chưa chọn file").is_some(), "the sidebar says how to choose");
    assert!(desk.find("Tổng quan").is_none());

    desk.click_text("Tô biểu đồ");
    assert!(!desk.app.explore.is_open());
    assert_eq!(desk.app.session.selected_step_id, StepId::Paint);
    assert!(desk.find("r2").is_none());
    desk.click_text("Khám phá");
    assert!(desk.find("r2").is_some());
    assert_eq!(desk.asked(REPOS), 1, "once for the session");
}

#[test]
fn clicks_lead_from_a_repo_to_the_lines_of_a_file() {
    let mut desk = exploring(2);
    desk.open_commit();
    let b = file(1, "src/b.rs");
    desk.click_node(&b);
    assert_eq!(desk.chosen(), std::slice::from_ref(&b));
    assert_eq!(desk.lines(&b)[1..], ["old src/b.rs", "new src/b.rs"]);
    assert_eq!(desk.asked("/commits/"), 1, "a file needs no request of its own");
    // File and card are both on screen.
    let state = desk.app.explore.state.borrow();
    let card = state.cards.all().next().expect("a card").target();
    for corner in [card.position(), card.position() + Vector::new(card.width, card.height)] {
        let at = state.camera.to_screen(corner);
        assert!(Rectangle::with_size(state.view()).expand(0.5).contains(at), "{at:?}");
    }
}

#[test]
fn a_file_whose_commit_the_cache_has_dropped_is_loaded_again_when_it_is_chosen() {
    let mut desk = exploring(1);
    desk.open_commit();
    // A loader that knows nothing of what the tree shows, as after the cache made room.
    let mut empty = Loader::new();
    empty.set_account(Some("me"), &mut Tree::new());
    desk.app.explore.loader = empty;
    let a = file(1, "src/a.rs");
    desk.click_node(&a);
    assert_eq!(desk.asked("/commits/"), 2);
    assert_eq!(desk.lines(&a)[1..], ["old src/a.rs", "new src/a.rs"]);
}

#[test]
fn a_pull_request_shows_its_text_on_a_card() {
    let mut desk = exploring(1);
    desk.open_commit();
    desk.click_node(&pr());
    assert_eq!(desk.lines(&pr()), ["Vì sao", "làm thế này"]);
    assert!(desk.find("#7 Bản đồ").is_some(), "in the list: {:?}", desk.texts());
}

#[test]
fn leaving_and_coming_back_finds_the_same_map() {
    let mut desk = exploring(2);
    desk.open_commit();
    desk.click_node(&file(1, "src/a.rs"));
    let look = |desk: &Desk| {
        let state = desk.app.explore.state.borrow();
        (state.camera.state(), state.selected.clone())
    };
    let before = (look(&desk), desk.cards());
    desk.click_text("Repo đích");
    assert!(!desk.app.explore.is_open());
    desk.click_text("Khám phá");
    assert_eq!((look(&desk), desk.cards()), before);
}

#[test]
fn files_of_two_commits_share_one_card_and_are_listed_by_commit() {
    let mut desk = exploring(1);
    desk.open_commit();
    desk.click_node(&file(1, "src/a.rs"));
    // From here through the messages of the map: the second commit is under the card.
    desk.tell(explored(MapEvent::Load(commit(0, 2))));
    desk.tell(Message::Explore(Explored::Command(Command::Fit)));
    desk.settle();
    let notes = file(2, "notes.md");
    let at = desk.node(&notes);
    desk.ctrl_click(at);
    let cards = desk.cards();
    assert_eq!(cards.len(), 1);
    let keys: Vec<Key> = cards[0].sections.iter().map(|section| section.key.clone()).collect();
    assert_eq!(keys, [file(1, "src/a.rs"), notes]);
    let groups = desk.app.explore.chosen_groups();
    let titles: Vec<&str> = groups.iter().map(|group| group.title.as_str()).collect();
    assert_eq!(titles, ["Sửa nhịp chờ r0", "Ghi chú r0"]);
    assert!(groups[0].meta.starts_with("1111111 · 0"), "{}", groups[0].meta);
    assert!(desk.find("2 file đang chọn").is_some());
}

#[test]
fn a_click_in_the_sidebar_brings_a_file_back_into_view() {
    let mut desk = exploring(1);
    desk.open_commit();
    let a = file(1, "src/a.rs");
    desk.click_node(&a);
    let edge = CORNER + Vector::new(300.0, 700.0);
    desk.drag(Point::ORIGIN + edge, Point::new(edge.x, edge.y - 650.0));
    desk.drag(Point::ORIGIN + edge, Point::new(edge.x, edge.y - 650.0));
    let on_map = Rectangle::new(Point::ORIGIN + CORNER, Size::new(1092.0, 836.0));
    assert!(!on_map.contains(desk.node(&a)), "out of view");
    let row = desk
        .texts()
        .into_iter()
        .find(|(at, text)| text == "src/a.rs" && at.x < CORNER.x)
        .expect("a row in the sidebar")
        .0;
    desk.click(row.center());
    assert!(on_map.contains(desk.node(&a)));
}

/// What the panel says when there is no account, for one way to have none.
fn gated(change: impl Fn(&mut Desk), title: &str, action: &str) {
    let mut desk = exploring(1);
    desk.open_commit();
    desk.click_node(&file(1, "src/a.rs"));
    let asked = desk.gh.calls.lock().expect("calls").len();
    change(&mut desk);
    desk.settle();
    assert!(desk.cards().is_empty() && desk.app.explore.tree.nodes().len() <= 2, "nothing stays");
    assert!(desk.find(title).is_some(), "{:?}", desk.texts());
    assert!(desk.find("Chưa chọn file").is_none(), "nothing to choose from");
    assert_eq!(desk.gh.calls.lock().expect("calls").len(), asked, "nothing is asked");
    desk.click_text(action);
    assert!(!desk.app.explore.is_open());
    assert_eq!(desk.app.session.selected_step_id, StepId::Sync);
}

#[test]
fn without_a_gh_account_the_panel_explains_and_leads_to_the_sign_in() {
    gated(
        |desk| desk.tell(Message::AccountStatusLoaded(gh_account(None))),
        "Khám phá cần đăng nhập GitHub CLI",
        "Mở bước đăng nhập",
    );
    for mode in [AuthMode::Public, AuthMode::Pat] {
        gated(
            |desk| desk.tell(Message::SetAuthMode(mode)),
            "Khám phá cần nguồn GitHub CLI",
            "Chọn nguồn dữ liệu",
        );
    }
}

#[test]
fn another_account_starts_over_and_late_answers_of_the_old_one_are_dropped() {
    let mut desk = exploring(2);
    desk.open_commit();
    desk.click_node(&file(1, "src/a.rs"));
    // Two answers have come, but the app has not seen them, when the account changes.
    desk.held = Some(Vec::new());
    desk.tell(explored(MapEvent::Load(repo(1))));
    desk.tell(explored(MapEvent::Load(commit(0, 2))));
    let tasks = desk.held.take().expect("held back");
    let late = desk.finish(Task::batch(tasks));
    assert_eq!(late.len(), 2);
    desk.tell(Message::AccountStatusLoaded(gh_account(Some("other"))));
    assert!(desk.cards().is_empty());
    assert_eq!(desk.asked(REPOS), 2);
    let fresh = desk.app.explore.tree.clone();
    for message in late {
        desk.tell(message);
    }
    assert_eq!(desk.app.explore.tree, fresh);
    assert_eq!(desk.app.explore.tree.get(&repo(1)).map(|node| &node.branch), Some(&Branch::NotLoaded));
    desk.settle();
    assert_eq!(desk.app.explore.state.borrow().selected, None);
}

#[test]
fn at_most_four_calls_run_at_once_and_all_of_them_come_through() {
    let mut desk = exploring(9);
    desk.held = Some(Vec::new());
    for n in 0..9 {
        desk.tell(explored(MapEvent::Load(repo(n))));
    }
    let tasks = desk.held.take().expect("held back");
    for message in desk.finish(Task::batch(tasks)) {
        desk.tell(message);
    }
    for n in 0..9 {
        assert_eq!(desk.asked(&format!("name=r{n}")), 1);
        assert_eq!(desk.app.explore.tree.get(&repo(n)).map(|node| &node.branch), Some(&Branch::Loaded));
    }
    // Everything again: ten listings, and a commit that makes two calls.
    desk.tell(explored(MapEvent::Load(commit(0, 1))));
    desk.tell(Message::Explore(Explored::Refresh));
    assert_eq!(desk.gh.most_running.load(Ordering::SeqCst), 4);
}

#[test]
fn calls_in_line_wait_while_another_screen_shows() {
    let mut desk = exploring(9);
    desk.held = Some(Vec::new());
    for n in 0..9 {
        desk.tell(explored(MapEvent::Load(repo(n))));
    }
    desk.tell(Message::SelectStep(StepId::Paint));
    let tasks = desk.held.take().expect("held back");
    for message in desk.finish(Task::batch(tasks)) {
        desk.tell(message);
    }
    desk.settle();
    assert_eq!(desk.asked("name=r"), 4, "those that ran come to their end, no more begin");

    desk.tell(Message::Explore(Explored::Enter));
    desk.settle();
    assert_eq!(desk.asked("name=r"), 9);
    for n in 0..9 {
        assert_eq!(desk.app.explore.tree.get(&repo(n)).map(|node| &node.branch), Some(&Branch::Loaded));
    }
}

#[test]
fn calls_stop_and_leave_their_places_when_the_account_goes() {
    let mut desk = exploring(9);
    desk.held = Some(Vec::new());
    for n in 0..9 {
        desk.tell(explored(MapEvent::Load(repo(n))));
    }
    let tasks = desk.held.take().expect("held back");
    let mut calls = task::into_stream(Task::batch(tasks)).expect("calls");
    let running = |desk: &Desk| desk.gh.running.load(Ordering::SeqCst);
    desk.gh.stuck.store(true, Ordering::SeqCst);
    for _ in 0..20 {
        assert!(calls.next().now_or_never().is_none(), "no answer yet");
    }
    assert_eq!(running(&desk), 4);
    desk.tell(Message::AccountStatusLoaded(gh_account(None)));
    let ended = (0..20).any(|_| calls.next().now_or_never().is_some_and(|end| end.is_none()));
    assert!(ended, "without an answer");
    assert_eq!(running(&desk), 0);
    assert_eq!(desk.asked("name=r"), 0, "none was brought to its end");
    desk.gh.stuck.store(false, Ordering::SeqCst);
    // The next account has all four places.
    desk.held = Some(Vec::new());
    desk.tell(Message::AccountStatusLoaded(gh_account(Some("other"))));
    let tasks = desk.held.take().expect("held back");
    for message in desk.finish(Task::batch(tasks)) {
        desk.tell(message);
    }
    desk.gh.most_running.store(0, Ordering::SeqCst);
    desk.held = Some(Vec::new());
    for n in 0..9 {
        desk.tell(explored(MapEvent::Load(repo(n))));
    }
    let tasks = desk.held.take().expect("held back");
    for message in desk.finish(Task::batch(tasks)) {
        desk.tell(message);
    }
    assert_eq!(desk.gh.most_running.load(Ordering::SeqCst), 4);
    assert_eq!(desk.asked("name=r"), 9);
}

#[test]
fn an_account_that_comes_while_the_panel_shows_gives_the_map_the_keys() {
    use keyboard::key::Named::ArrowRight;
    let mut desk = exploring(2);
    desk.tell(Message::AccountStatusLoaded(gh_account(None)));
    desk.settle();
    assert!(desk.find("Mở bước đăng nhập").is_some());
    desk.tell(Message::AccountStatusLoaded(gh_account(Some("me"))));
    desk.press(ArrowRight);
    assert_eq!(desk.app.explore.state.borrow().selected, Some(Key::Root));
}

#[test]
fn a_filled_card_that_goes_with_a_refresh_or_the_account_leaves_no_trace_on_the_map() {
    let camera = |desk: &Desk| desk.app.explore.state.borrow().camera.state();
    let mut desk = exploring(2);
    let start = camera(&desk);
    let fill = |desk: &mut Desk| {
        desk.open_commit();
        desk.click_node(&file(1, "src/a.rs"));
        let before = camera(desk);
        desk.click_text("⤢");
        assert!(desk.app.explore.state.borrow().cards.filled().is_some());
        assert_ne!(camera(desk), before);
        before
    };
    let before = fill(&mut desk);
    desk.gh.gone.store(true, Ordering::SeqCst);
    desk.tell(Message::Explore(Explored::Refresh));
    desk.settle();
    assert!(desk.cards().is_empty());
    assert_eq!(camera(&desk), before);
    assert!(desk.find("Vừa khung").is_some());

    let mut desk = exploring(2);
    fill(&mut desk);
    desk.tell(Message::AccountStatusLoaded(gh_account(Some("other"))));
    desk.settle();
    assert!(desk.cards().is_empty());
    assert_eq!(camera(&desk), start, "as for a new session");
    assert!(desk.find("Vừa khung").is_some());
}

#[test]
fn a_refresh_closes_the_cards_of_a_repo_that_is_gone() {
    let mut desk = exploring(2);
    desk.open_commit();
    desk.click_node(&file(1, "src/a.rs"));
    desk.click_text("Làm mới");
    assert_eq!(desk.chosen(), [file(1, "src/a.rs")], "still there, so it stays");
    assert_eq!(desk.lines(&file(1, "src/a.rs"))[1..], ["old src/a.rs", "new src/a.rs"]);
    desk.gh.gone.store(true, Ordering::SeqCst);
    desk.click_text("Làm mới");
    assert!(desk.cards().is_empty());
    assert!(desk.find("Chưa chọn file").is_some());
}

#[test]
fn a_failure_is_said_in_place_and_the_retry_loads() {
    let mut desk = start(1);
    desk.gh.offline.store(true, Ordering::SeqCst);
    desk.click_text("Khám phá");
    let failed = Key::Failed(Box::new(Key::Root));
    assert!(desk.app.explore.tree.find(&failed).is_some());
    desk.gh.offline.store(false, Ordering::SeqCst);
    let at = desk.node(&failed);
    desk.click(at);
    assert!(desk.app.explore.tree.find(&repo(0)).is_some());
}

#[test]
fn copy_reaches_the_clipboard_and_links_go_the_checked_way() {
    let mut desk = exploring(1);
    desk.open_commit();
    let a = file(1, "src/a.rs");
    desk.click_node(&a);
    desk.tell(explored(MapEvent::Copy(a)));
    assert_eq!(desk.clipboard, ["@@ -1 +1 @@\n-old src/a.rs\n+new src/a.rs\n"]);
    let url = "https://github.com/me/r0/pull/7".to_string();
    desk.tell(explored(MapEvent::OpenUrl(url.clone())));
    assert_eq!(desk.opened, [url]);
}

#[test]
fn an_answer_that_comes_after_explore_is_left_changes_nothing_on_the_other_screen() {
    let mut desk = exploring(2);
    desk.held = Some(Vec::new());
    desk.tell(explored(MapEvent::Load(repo(0))));
    let late = desk.held.take().expect("held back");
    desk.tell(Message::SelectStep(StepId::Paint));
    desk.app.heatmap_focus_active = true;
    for task in late {
        for message in desk.finish(task) {
            desk.tell(message);
        }
    }
    assert!(desk.app.heatmap_focus_active);
    assert_eq!(desk.app.session.selected_step_id, StepId::Paint);
    assert!(!desk.app.explore.is_open());
    assert_eq!(desk.app.explore.tree.get(&repo(0)).map(|node| &node.branch), Some(&Branch::Loaded));
}

#[test]
fn a_notice_of_the_map_becomes_a_toast() {
    let mut desk = exploring(1);
    desk.tell(explored(MapEvent::Notice("Tối đa 3 thẻ")));
    assert!(desk.app.toasts.items().iter().any(|toast| toast.message == "Tối đa 3 thẻ"));
}

#[test]
fn the_controls_keep_the_pointer_from_the_map_but_never_hold_its_drag() {
    let mut desk = exploring(3);
    let scale = |desk: &Desk| desk.app.explore.state.borrow().scale();
    let state = |desk: &Desk| desk.app.explore.state.borrow().camera.state();
    let plus = desk.find("+").expect("the zoom bar").center();
    let before = state(&desk);
    // Between the buttons of the bar, over the way, and over the overview.
    let bar = desk.find("60%").expect("the zoom").center();
    // The root on the map has the same name as the first step of the way.
    let texts = desk.texts();
    let way = texts.iter().find(|(at, text)| text == "GitHub" && at.y < 60.0).expect("the way");
    let way = way.0.center();
    let overview = Point::new(CORNER.x + 80.0, plus.y - 60.0);
    for at in [bar, way, overview] {
        desk.wheel(at);
        assert_eq!(state(&desk), before, "the wheel over a control at {at:?}");
    }
    desk.click(plus);
    assert!((scale(&desk) - 0.75).abs() < 1e-3, "{}", scale(&desk));
    assert!(desk.find("75%").is_some());

    let from = Point::ORIGIN + CORNER + Vector::new(700.0, 500.0);
    desk.drag(from, bar);
    let dropped = state(&desk);
    desk.move_to(from);
    assert_eq!(state(&desk), dropped, "the drag ended over the bar");
}

#[test]
fn the_overview_moves_the_map() {
    let mut desk = exploring(3);
    let seen = |desk: &Desk| desk.app.explore.state.borrow().seen();
    let before = seen(&desk);
    let plus = desk.find("+").expect("the zoom bar").center();
    desk.click(Point::new(CORNER.x + 80.0, plus.y - 60.0));
    let after = seen(&desk);
    assert_ne!(before.position(), after.position());
    assert_eq!(before.size(), after.size());
}

#[test]
fn a_filled_card_hides_the_controls_and_esc_undoes_one_thing_at_a_time() {
    use keyboard::key::Named::Escape;
    let mut desk = exploring(1);
    desk.open_commit();
    desk.click_node(&file(1, "src/a.rs"));
    let id = desk.cards()[0].id;
    desk.click_text("⤢");
    assert!(desk.find("Vừa khung").is_none() && desk.find("Làm mới").is_none());
    let filled = |desk: &Desk| desk.app.explore.state.borrow().cards.filled();
    // A smaller window fits the frame again.
    desk.size = Size::new(1120.0, 720.0);
    desk.settle();
    let state = desk.app.explore.state.borrow();
    let frame = state.cards.get(id).expect("the card").target();
    assert_eq!(frame.size(), state.view() - Size::new(20.0, 20.0));
    drop(state);

    // The drawer is over the map, so it goes first.
    desk.click_text("Hướng dẫn");
    assert!(desk.app.active_drawer.is_some());
    desk.press(Escape);
    assert_eq!(filled(&desk), Some(id), "the key was the drawer's");
    // What the app's own subscription makes of that key; the map has the keys again after it.
    desk.tell(Message::EscapePressed);
    desk.press(Escape);
    assert_eq!(filled(&desk), None);
    assert!(desk.find("Vừa khung").is_some());
    assert_eq!(desk.cards().len(), 1);
    desk.press(Escape);
    assert!(desk.cards().is_empty());
    assert!(desk.app.explore.state.borrow().selected.is_some());
    desk.press(Escape);
    assert_eq!(desk.app.explore.state.borrow().selected, None);
}

#[test]
fn the_map_has_the_keys_as_soon_as_it_opens_and_after_a_press_beside_it() {
    use keyboard::key::Named::{ArrowDown, ArrowRight};
    let mut desk = start(2);
    desk.click_text("Khám phá");
    let selected = |desk: &Desk| desk.app.explore.state.borrow().selected.clone();
    desk.press(ArrowRight);
    assert_eq!(selected(&desk), Some(Key::Root));
    desk.press(ArrowRight);
    assert_eq!(selected(&desk), Some(repo(0)));
    desk.click_text("+");
    desk.press(ArrowDown);
    assert_eq!(selected(&desk), Some(repo(1)));
}

/// Explore as on a real GPU, where the map moves, with a file on its way into view.
fn in_motion(reduced: bool) -> Desk {
    let mut desk = exploring(2);
    desk.app.explore.still_in_software = false;
    if reduced {
        desk.tell(Message::ToggleReducedMotion);
    }
    desk.open_commit();
    desk.click_node(&file(1, "src/a.rs"));
    desk.tell(Message::Explore(Explored::Show(repo(1))));
    desk
}

#[test]
fn a_map_that_has_moved_comes_to_rest_and_then_asks_for_nothing() {
    let mut desk = in_motion(false);
    let took = desk.frames_to_rest();
    assert!(took > 10, "{took} frames: the map was to fly");
    let calls = desk.gh.calls.lock().expect("calls").len();
    desk.rests("the map");
    desk.tell(Message::Explore(Explored::Show(file(1, "src/a.rs"))));
    desk.settle();
    desk.click_text("⤢");
    desk.rests("a filled card");
    desk.press(keyboard::key::Named::Escape);
    desk.tell(Message::ToggleDrawer(DrawerTab::Guide));
    tick_frames(&mut desk.app, 45);
    desk.rests("under the drawer");
    desk.tell(Message::EscapePressed);
    tick_frames(&mut desk.app, 45);
    // Left in the middle of a flight.
    desk.tell(Message::Explore(Explored::Show(repo(0))));
    desk.frame();
    assert!(desk.asks);
    desk.tell(Message::SelectStep(StepId::Repo));
    tick_frames(&mut desk.app, 45);
    desk.rests("another screen");
    assert_eq!(desk.gh.calls.lock().expect("calls").len(), calls);
}

#[test]
fn with_reduced_motion_the_map_is_there_at_once() {
    let mut desk = in_motion(true);
    let took = desk.frames_to_rest();
    assert!(took <= 2, "{took} frames");
}

#[test]
fn a_finished_step_keeps_its_mark_while_explore_is_open() {
    let mut desk = start(1);
    let mark = |desk: &Desk| desk.app.step_rows()[0].glyph;
    desk.tell(Message::SelectStep(StepId::Paint));
    let done = mark(&desk);
    desk.tell(Message::SelectStep(StepId::Sync));
    assert_ne!(mark(&desk), done, "the step on screen has its own mark");
    desk.tell(Message::Explore(Explored::Enter));
    assert_eq!(mark(&desk), done);
}

#[test]
fn every_state_of_explore_passes_the_audit_at_every_size() {
    let mut desk = exploring(9);
    let mut found = Vec::new();
    let mut check = |desk: &Desk, name: &str| {
        for size in [Size::new(1360.0, 860.0), Size::new(1120.0, 720.0), Size::new(1900.0, 980.0)] {
            found.extend(measure_and_audit(desk.app.view(), size, name).2);
        }
    };
    check(&desk, "explore_repos");
    desk.open_commit();
    desk.click_node(&file(1, "src/a.rs"));
    check(&desk, "explore_card");
    assert!(desk.find("a.rs").is_some(), "the audit sees the words on a card");
    let b = desk.node(&file(1, "src/b.rs"));
    desk.ctrl_click(b);
    desk.click_text("⧉");
    assert_eq!(desk.cards().len(), 2);
    check(&desk, "explore_two_cards");
    desk.click_text("⤢");
    check(&desk, "explore_filled");
    desk.click_text("Thu lại");
    desk.tell(Message::ToggleDrawer(DrawerTab::Repo));
    tick_frames(&mut desk.app, 45);
    check(&desk, "explore_drawer");
    desk.tell(Message::SetAuthMode(AuthMode::Public));
    check(&desk, "explore_gate");
    assert!(found.is_empty(), "{found:#?}");
}

/// Writes pictures for the eye to the folder named by `EXPLORE_PNG_DIR`.
#[test]
#[ignore = "checks nothing by itself; run it with EXPLORE_PNG_DIR set"]
fn pictures_of_explore() {
    let folder = std::env::var_os("EXPLORE_PNG_DIR").expect("EXPLORE_PNG_DIR");
    let folder = std::path::PathBuf::from(folder);
    let save = |desk: &mut Desk, name: &str| {
        let size = desk.size;
        let rgba = desk.with_ui(|ui, renderer, cursor| {
            iced::advanced::Renderer::reset(renderer, Rectangle::with_size(size));
            let style = iced::advanced::renderer::Style { text_color: crate::theme::role::LABEL };
            ui.draw(renderer, &crate::theme::dark_theme(), &style, cursor);
            use iced::advanced::renderer::Headless as _;
            crate::theme::skia(renderer).screenshot(
                Size::new(size.width as u32, size.height as u32),
                1.0,
                crate::theme::role::BACKDROP_BASE,
            )
        });
        let picture = image::RgbaImage::from_raw(size.width as u32, size.height as u32, rgba);
        picture.expect("a whole picture").save(folder.join(name)).expect("saved");
    };
    let mut desk = exploring(6);
    save(&mut desk, "app-repos.png");
    desk.open_commit();
    let a = file(1, "src/a.rs");
    desk.click_node(&a);
    desk.tell(explored(MapEvent::Load(commit(0, 2))));
    desk.tell(Message::Explore(Explored::Show(a)));
    desk.settle();
    save(&mut desk, "app-card.png");
    desk.size = Size::new(1120.0, 720.0);
    desk.settle();
    save(&mut desk, "app-small.png");
    desk.tell(Message::SetAuthMode(AuthMode::Public));
    desk.settle();
    save(&mut desk, "app-gate.png");
}
