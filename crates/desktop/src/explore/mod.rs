//! "Khám phá": a zoomable map of the owner's repositories.

use git_canvas_core::t;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use git_canvas_core::services::AppServices;
use iced::widget::operation;
use iced::{task, Task};

mod backdrop;
#[cfg(feature = "explore-bench")]
pub mod bench;
mod camera;
mod card_above;
mod card_body;
mod card_input;
mod card_layer;
mod card_source;
mod card_view;
mod card_zone;
mod cards;
mod chrome;
mod diff_text;
mod failure;
mod frame;
mod glyphs;
mod key;
mod layout;
mod load;
mod map;
mod minimap;
mod panel;
mod queue;
#[cfg(any(test, feature = "explore-bench"))]
pub mod sample;
mod scene;
mod shaped;
mod side;
mod state;
mod tree;

#[cfg(test)]
mod app_tests;
#[cfg(test)]
mod hostile_tests;
#[cfg(test)]
mod seam_tests;

use card_source::SectionText;
use key::Key;
use load::{Loader, Received, Reply, Ticket};
use map::{Details, MapEvent, MAP_ID};
pub use panel::ViewProps;
use queue::Queue;
use state::{Command, MapState};
use tree::{Kind, Tree};

#[derive(Debug, Clone)]
pub enum Message {
    /// "Khám phá" in the sidebar.
    Enter,
    Map(MapEvent),
    Command(Command),
    /// The answer to the ticket with this number.
    Reply(u64, Reply),
    /// "Làm mới".
    Refresh,
    /// Go to a node, or to an item on a card.
    Show(Key),
}

/// What only the app can do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    OpenUrl(String),
    Notice(&'static str),
}

/// Everything Explore keeps for the session, on screen or not.
pub struct Explore {
    open: bool,
    /// The account to read with; `None` when signed out, or with another source than `gh`.
    login: Option<String>,
    tree: Tree,
    state: RefCell<MapState>,
    loader: Loader,
    queue: Queue,
    /// What stops a call that has begun, by ticket. Dropping one does.
    calls: HashMap<u64, task::Handle>,
    /// The chosen items as the loader was last told.
    held: Vec<Key>,
    /// Changes whenever a card may have something else to show.
    stamp: u64,
    /// The software renderer follows the reduced-motion rules. Tests can draw with no other, and
    /// turn this off to see the map in motion.
    still_in_software: bool,
}

impl Details for Explore {
    fn stamp(&self) -> u64 {
        self.stamp
    }

    fn section(&self, key: &Key) -> SectionText {
        self.loader.section(key)
    }
}

impl Explore {
    pub fn new() -> Self {
        Self {
            open: false,
            login: None,
            tree: Tree::new(),
            state: RefCell::new(MapState::new()),
            loader: Loader::new(),
            queue: Queue::default(),
            calls: HashMap::new(),
            held: Vec::new(),
            stamp: 0,
            still_in_software: true,
        }
    }

    /// How many nodes are on the map.
    pub fn node_count(&self) -> usize {
        self.tree.nodes().len()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Another screen takes its place; the map stays as it is. The calls that run may end, those
    /// in line wait for the next visit.
    pub fn leave(&mut self) {
        self.open = false;
    }

    /// Gives the keys to the map, when what lay over it is gone.
    pub fn focus() -> Task<Message> {
        operation::focus(MAP_ID)
    }

    pub fn login(&self) -> Option<&str> {
        self.login.as_deref()
    }

    /// Another account, or none: nothing of the one before may stay.
    pub fn set_login(&mut self, login: Option<String>, services: &Arc<AppServices>) -> Task<Message> {
        self.loader.set_account(None, &mut self.tree);
        // Every call of the old account ends here, so all places are free.
        self.calls.clear();
        self.queue = Queue::default();
        self.state = RefCell::new(MapState::new());
        self.held.clear();
        self.stamp += 1;
        self.login = login;
        let tickets = self.connect();
        self.run(tickets, services)
    }

    pub fn update(
        &mut self,
        message: Message,
        services: &Arc<AppServices>,
    ) -> (Task<Message>, Option<Effect>) {
        // The map takes the keys again after a press beside it.
        let focus = matches!(message, Message::Enter | Message::Command(_) | Message::Show(_));
        let mut effect = None;
        let mut copy = Task::none();
        let tickets = match message {
            Message::Enter => {
                self.open = true;
                self.connect()
            }
            Message::Map(MapEvent::Changed) => Vec::new(),
            Message::Map(MapEvent::Toggle(key)) => {
                let open = self.tree.get(&key).is_some_and(|node| node.open);
                self.tree.set_open(&key, !open);
                Vec::new()
            }
            Message::Map(MapEvent::Load(key)) => {
                // "Tải thêm" and "Thử lại" leave the branch as it is, open or closed.
                if self.tree.get(&key).is_some_and(|node| node.kind != Kind::Helper) {
                    self.tree.set_open(&key, true);
                }
                self.loader.open(&key, &mut self.tree)
            }
            Message::Map(MapEvent::Retry(key)) => self.loader.need(&key, &mut self.tree),
            Message::Map(MapEvent::OpenUrl(url)) => {
                effect = Some(Effect::OpenUrl(url));
                Vec::new()
            }
            Message::Map(MapEvent::Notice(words)) => {
                effect = Some(Effect::Notice(words));
                Vec::new()
            }
            Message::Map(MapEvent::Copy(key)) => {
                if let Some(text) = self.state.borrow().copy_text(&key) {
                    copy = iced::clipboard::write(text);
                    effect = Some(Effect::Notice(t!("Đã sao chép nội dung.", "Copied.")));
                }
                Vec::new()
            }
            Message::Command(command) => {
                self.state.borrow_mut().command(&self.tree, command);
                Vec::new()
            }
            Message::Show(key) => {
                let tickets = if key.is_item() {
                    self.loader.need(&key, &mut self.tree)
                } else {
                    Vec::new()
                };
                self.state.borrow_mut().command(&self.tree, Command::Show(key));
                tickets
            }
            Message::Refresh => self.loader.refresh(&mut self.tree),
            Message::Reply(id, reply) => self.receive(id, reply),
        };
        let load = self.run(tickets, services);
        let focus = if focus { Self::focus() } else { Task::none() };
        (Task::batch([load, copy, focus]), effect)
    }

    /// Nothing is asked of GitHub before Explore is on screen with an account.
    fn connect(&mut self) -> Vec<Ticket> {
        match &self.login {
            Some(login) if self.open => self.loader.set_account(Some(login), &mut self.tree),
            _ => Vec::new(),
        }
    }

    fn receive(&mut self, id: u64, reply: Reply) -> Vec<Ticket> {
        self.queue.done(id);
        self.calls.remove(&id);
        let offset = *chrono::Local::now().offset();
        match self.loader.receive(id, reply, offset, &mut self.tree) {
            Received::Stale => Vec::new(),
            Received::Applied { more, reloaded } => {
                self.stamp += 1;
                if reloaded {
                    self.state.borrow_mut().prune(&self.tree);
                }
                more
            }
        }
    }

    /// Tells the loader what is on the cards now, and asks for what is new there.
    fn follow_choice(&mut self) -> Vec<Ticket> {
        let chosen: Vec<Key> = {
            let mut state = self.state.borrow_mut();
            // Files waited for are chosen when the map sees them.
            state.sync(&self.tree);
            state.cards.chosen().cloned().collect()
        };
        if chosen == self.held {
            return Vec::new();
        }
        self.loader.hold(&chosen);
        self.stamp += 1;
        let before: HashSet<Key> = std::mem::replace(&mut self.held, chosen).into_iter().collect();
        let new = self.held.iter().filter(|key| !before.contains(key));
        new.flat_map(|key| self.loader.need(key, &mut self.tree)).collect()
    }

    /// Puts the tickets in line and starts those there is room for.
    fn run(&mut self, tickets: Vec<Ticket>, services: &Arc<AppServices>) -> Task<Message> {
        let chosen = self.follow_choice();
        if !(tickets.is_empty() && chosen.is_empty()) {
            self.stamp += 1;
        }
        self.queue.add(tickets);
        self.queue.add(chosen);
        let start = if self.open {
            self.queue.start(|id| self.loader.is_pending(id))
        } else {
            Vec::new()
        };
        let mut tasks = Vec::with_capacity(start.len());
        for Ticket { id, request } in start {
            let services = Arc::clone(services);
            let call = Task::perform(
                async move { load::run(&services.gh, request).await },
                move |reply| Message::Reply(id, reply),
            );
            let (call, handle) = call.abortable();
            self.calls.insert(id, handle.abort_on_drop());
            tasks.push(call);
        }
        Task::batch(tasks)
    }
}
