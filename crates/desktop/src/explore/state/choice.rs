//! Clicks on nodes, and the files they put on cards.

use super::super::key::{Key, Note};
use super::super::load::keeps;
use super::super::map::MapEvent;
use super::super::tree::{Branch, Kind, Node, Tree};
use super::{Follow, MapState};

impl MapState {
    /// Does what a click on `key` does; `add` is Ctrl or the box of the node. Returns what the
    /// app has to do.
    pub fn click(&mut self, tree: &Tree, key: &Key, add: bool) -> Option<MapEvent> {
        self.sync(tree);
        let node = tree.get(key)?;
        self.busy = true;
        self.synced = None;
        if add && (key.is_item() || node.kind == Kind::Commit) {
            return self.toggle_choice(tree, node);
        }
        match node.kind {
            Kind::Helper => self.ask_again(tree, node),
            Kind::File | Kind::Comment | Kind::Pr => {
                let again = self.selected.as_ref() == Some(key);
                self.remember();
                self.let_go();
                self.awaited.clear();
                self.cards.choose_only(key.clone());
                self.select(key.clone());
                self.place_cards(tree);
                self.aim_at(tree, key);
                (node.kind == Kind::Pr && (again || !node.open)).then(|| self.toggle(node, false))
            }
            Kind::Root | Kind::Repo | Kind::Day | Kind::Commit => {
                let again = self.selected.as_ref() == Some(key);
                self.remember();
                self.let_go();
                self.select(key.clone());
                if again || !node.open {
                    return Some(self.toggle(node, true));
                }
                self.fly_to_family(tree, key);
                None
            }
        }
    }

    /// Closes the cards of what GitHub no longer has, and drops a selection the tree does not
    /// have. For when a reload is complete: during one, files are missing that will be back.
    pub fn prune(&mut self, tree: &Tree) {
        self.sync(tree);
        let filled = self.cards.filled();
        self.cards.retain(|key| keeps(tree, key));
        if filled.is_some() && self.cards.filled().is_none() {
            self.end_fill();
        }
        self.selected = self.selected.take().filter(|key| tree.find(key).is_some());
        self.place_cards(tree);
        self.synced = None;
        self.busy = true;
    }

    /// Lines the cards up with their files: a new shared card right of the file column, level
    /// with its first file.
    pub fn place_cards(&mut self, tree: &Tree) {
        self.sync(tree);
        let steps = self.can_step(tree);
        self.cards.set_steps(steps);
        let shown = |key: &Key| tree.shown_or_ancestor(key).and_then(|at| self.layout[at]);
        let Some(first) = self.cards.chosen().find_map(shown) else { return };
        // Pull requests and comments are narrower than the files below them.
        let column = first.x + Kind::File.size().width;
        let right = self
            .cards
            .chosen()
            .filter_map(shown)
            .fold(column, |right, rect| right.max(rect.x + rect.width));
        self.cards.place(right, first.y, self.view);
    }

    /// Whether ↑ and ↓ lead to another section of the shared card, or put another file on it.
    fn can_step(&self, tree: &Tree) -> bool {
        let Some(card) = self.cards.all().find(|card| card.shared) else { return false };
        match card.sections.as_slice() {
            [only] => self.cards.chosen().count() == 1 && tree.has_siblings(&only.key),
            several => several.len() > 1,
        }
    }

    /// Opens or closes a branch and keeps it in place meanwhile.
    fn toggle(&mut self, node: &Node, fly: bool) -> MapEvent {
        let key = node.key.clone();
        self.follow = Some(Follow { hold: key.clone(), branch: key.clone(), fly });
        if !node.open && node.branch == Branch::NotLoaded {
            MapEvent::Load(key)
        } else {
            MapEvent::Toggle(key)
        }
    }

    /// "Tải thêm" or "Thử lại"; what GitHub shows only on its own pages opens there.
    fn ask_again(&mut self, tree: &Tree, node: &Node) -> Option<MapEvent> {
        let branch = match &node.key {
            Key::More(branch) | Key::Failed(branch) | Key::Note(branch, Note::Extras) => branch,
            Key::Note(branch, Note::MorePrs | Note::MoreComments | Note::FileLimit) => {
                let url = tree.get(branch).map(|node| node.url.clone())?;
                return (!url.is_empty()).then_some(MapEvent::OpenUrl(url));
            }
            _ => return None,
        };
        // The helper itself goes away, so what stays put is the node before it.
        let beside = tree.get(branch).and_then(|parent| {
            let at = parent.children.iter().position(|&child| tree.nodes()[child].key == node.key)?;
            Some(tree.nodes()[parent.children[at.checked_sub(1)?]].key.clone())
        });
        let hold = beside.unwrap_or_else(|| (**branch).clone());
        self.follow = Some(Follow { hold, branch: (**branch).clone(), fly: false });
        Some(MapEvent::Load(node.key.clone()))
    }

    /// Adds a file or all files of a commit to the choice, or drops them.
    fn toggle_choice(&mut self, tree: &Tree, node: &Node) -> Option<MapEvent> {
        let first = self.cards.all().next().is_none();
        if node.kind == Kind::Commit {
            let files = tree.files(&node.key);
            if files.is_empty() {
                return self.await_files(node);
            }
            self.cards.toggle_all(&files);
        } else {
            self.cards.toggle(node.key.clone());
        }
        self.remember();
        self.select(node.key.clone());
        self.place_cards(tree);
        if first {
            self.let_go();
            self.aim_at(tree, &node.key);
        }
        None
    }

    /// Chooses the files of a commit as soon as they are there, or no longer does.
    fn await_files(&mut self, node: &Node) -> Option<MapEvent> {
        if let Some(at) = self.awaited.iter().position(|key| *key == node.key) {
            self.awaited.remove(at);
            return None;
        }
        let event = match node.branch {
            Branch::NotLoaded => Some(self.toggle(node, false)),
            Branch::Loading => None,
            Branch::Failed(_) => {
                let key = node.key.clone();
                self.follow = Some(Follow { hold: key.clone(), branch: key.clone(), fly: false });
                Some(MapEvent::Load(Key::Failed(Box::new(key))))
            }
            Branch::Loaded | Branch::Empty => return None,
        };
        self.awaited.push(node.key.clone());
        event
    }
}
