//! What the map keeps for the session: the camera, the choice, the cards and what is moving.
//!
//! The app owns it, so it outlives the widget. Time is passed in and nothing is drawn here.

mod choice;
mod desk;
mod history;
mod sync;

use std::collections::BTreeSet;

use iced::{Point, Rectangle, Size, Vector};

use super::backdrop::Backdrop;
use super::camera::{Camera, CameraState};
use super::card_body::CardBodies;
use super::card_input::CardDrag;
use super::cards::{CardId, Cards};
use super::key::Key;
use super::layout;
use super::scene::{EdgeCache, LinkCache};
use super::shaped::ShapedText;
use super::tree::{Direction, Kind, Tree};
use crate::motion::Spring;

/// The zoom a session starts at.
const START_SCALE: f32 = 0.6;
/// A flight to a node never ends further out than this: its text must stay readable.
const FLY_MIN_SCALE: f32 = 0.5;
/// Space kept around what a flight brings into view, and around a file with its card. World px.
const FIT_MARGIN: f32 = 40.0;
const CARD_MARGIN: f32 = 20.0;
/// Zoom per press of + or −.
const KEY_STEP: f32 = 1.25;

/// Seconds a node takes to its place, and the wait between two that start together.
const GROW_SECS: f32 = 0.26;
const GROW_STAGGER: f32 = 0.028;
const GROW_STEPS: usize = 8;
/// Seconds the light runs along the path, and the ring around the selection spreads.
pub const PULSE_SECS: f32 = 0.6;
pub const RING_SECS: f32 = 0.55;
/// Seconds a node takes to dim or to light up.
const DIM_SECS: f32 = 0.2;
/// How strongly nodes off the selected path show.
const OFF_PATH: f32 = 0.5;
const LIGHT_STIFFNESS: f32 = 60.0;
/// The light has arrived this close to its goal (world px) and this slow. It is wide and soft,
/// so the rest cannot be seen, and it must not keep the map awake after the camera.
const LIGHT_ARRIVE: (f32, f32) = (2.0, 20.0);

/// What the app and the keys can ask of the map.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    ZoomIn,
    ZoomOut,
    ZoomTo(f32),
    /// Show every open node.
    Fit,
    Back,
    /// Select a node and fly to it.
    Show(Key),
    /// Put a world point in the middle at once.
    Centre(Point),
}

/// A node as it is seen now, in world px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drawn {
    pub rect: Rectangle,
    /// `0.0..=1.0` while it grows out of its parent.
    pub alpha: f32,
}

/// How a node comes to its place.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Entry {
    /// Out of the middle of its parent.
    Grow,
    /// From where it was, this far from its place.
    Slide { by: Vector, alpha: f32 },
}

/// A node of the tree the map last saw; an index here is one of that tree.
#[derive(Debug, Clone)]
struct Spot {
    key: Key,
    parent: Option<usize>,
    entry: Entry,
    /// When it starts moving.
    start: f32,
}

/// A branch the person has just opened, closed or asked more of: it stays where it is on
/// screen while its answer comes in.
#[derive(Debug, Clone)]
struct Follow {
    hold: Key,
    /// The branch that is loading.
    branch: Key,
    /// Whether to bring the children into view.
    fly: bool,
}

/// What the end of a fill goes back to.
#[derive(Debug, Clone, Copy)]
struct BeforeFill {
    camera: CameraState,
    view: Size,
    card: CardId,
}

/// What one frame came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tick {
    /// Another frame is wanted.
    pub moving: bool,
    /// Everything has just come to rest.
    pub settled: bool,
}

pub struct MapState {
    pub camera: Camera,
    pub cards: Cards,
    /// The text on the cards.
    pub bodies: CardBodies,
    /// What the pointer does with the cards.
    pub drag: CardDrag,
    pub selected: Option<Key>,
    view: Size,
    /// The camera has had its first place.
    placed: bool,
    spots: Vec<Spot>,
    layout: Vec<Option<Rectangle>>,
    revision: u64,
    /// Seconds of effects so far; it stands still while the map rests.
    time: f32,
    /// When the last effect ends.
    ends: f32,
    selected_at: f32,
    /// How strongly each node shows now.
    lit: Vec<f32>,
    light: (Spring, Spring),
    follow: Option<Follow>,
    /// Commits whose files are to be chosen as soon as they are loaded.
    awaited: Vec<Key>,
    history: Vec<history::Stop>,
    before_fill: Option<BeforeFill>,
    /// What the texts on the cards are of: the stamp of the details and the revision of the
    /// tree; `None` once the choice has changed.
    synced: Option<(u64, u64)>,
    /// An item just shown: the map flies there again when the text on its card has come, unless
    /// the person has moved the map since.
    aim: Option<Key>,
    /// Something changed since the map last rested.
    busy: bool,
    pub(super) texts: ShapedText,
    pub(super) backdrop: Backdrop,
    pub(super) edges: EdgeCache,
    pub(super) links: LinkCache,
}

impl Default for MapState {
    fn default() -> Self {
        Self::new()
    }
}

impl MapState {
    /// A new session; an account change needs one, as revisions only compare within one tree.
    pub fn new() -> Self {
        let root = Kind::Root.size();
        Self {
            camera: Camera::new(),
            cards: Cards::new(),
            bodies: CardBodies::default(),
            drag: CardDrag::default(),
            selected: None,
            view: Size::ZERO,
            placed: false,
            spots: Vec::new(),
            layout: Vec::new(),
            revision: 0,
            time: 0.0,
            ends: 0.0,
            selected_at: f32::NEG_INFINITY,
            lit: Vec::new(),
            light: (
                Spring::new(root.width / 2.0, LIGHT_STIFFNESS),
                Spring::new(root.height / 2.0, LIGHT_STIFFNESS),
            ),
            follow: None,
            awaited: Vec::new(),
            history: Vec::new(),
            before_fill: None,
            synced: None,
            aim: None,
            busy: true,
            texts: ShapedText::new(),
            backdrop: Backdrop::new(),
            edges: EdgeCache::new(),
            links: LinkCache::new(),
        }
    }

    /// Where every node of the tree is heading, by index; `None` under a closed one.
    pub fn layout(&self) -> &[Option<Rectangle>] {
        &self.layout
    }

    /// The size of the map on screen.
    pub fn view(&self) -> Size {
        self.view
    }

    pub fn scale(&self) -> f32 {
        self.camera.scale()
    }

    /// Forgets the text of every title shown so far, for when the account changes. Not between
    /// drawing a frame and showing it. [`Self::new`] forgets the rest of the session as well.
    pub fn forget_texts(&self) {
        self.texts.clear();
    }

    pub fn command(&mut self, tree: &Tree, command: Command) {
        self.sync(tree);
        self.busy = true;
        // A filled card holds the map still.
        if self.cards.filled().is_some() && !matches!(command, Command::Show(_)) {
            return;
        }
        let middle = self.middle();
        match command {
            Command::ZoomIn => self.zoom_at(KEY_STEP, middle),
            Command::ZoomOut => self.zoom_at(1.0 / KEY_STEP, middle),
            Command::ZoomTo(scale) => {
                self.let_go();
                self.camera.zoom_to(scale, middle);
            }
            Command::Fit => {
                self.remember();
                self.let_go();
                self.camera.fit_all(layout::bounds(&self.layout).expand(FIT_MARGIN), self.view);
            }
            Command::Back => self.back(tree),
            Command::Show(key) => self.show(tree, &key),
            Command::Centre(at) => {
                self.let_go();
                self.camera.stop();
                self.camera.pan(middle - self.camera.to_screen(at));
            }
        }
    }

    /// The map got `view` to draw in. The first time the camera takes its place; later a filled
    /// card is fitted again. An empty view, as of a minimised window, changes nothing.
    pub fn set_view(&mut self, view: Size) {
        let sides = [view.width, view.height];
        if !sides.iter().all(|side| side.is_finite() && *side > 0.0) || view == self.view {
            return;
        }
        self.view = view;
        self.busy = true;
        if let (false, Some(Some(root))) = (self.placed, self.layout.first()) {
            // The root at the left, half way down.
            let at = Point::new(FIT_MARGIN + root.width * START_SCALE / 2.0, view.height / 2.0);
            self.camera.fly_to(root.center(), at, START_SCALE);
            self.camera.jump();
            self.placed = true;
        }
        if let Some(id) = self.cards.filled() {
            self.cards.refit(view);
            self.cards.snap();
            self.look_at_filled(id);
            self.camera.jump();
        }
    }

    /// Moves the selection as an arrow key does; without one it starts at the root.
    pub fn walk(&mut self, tree: &Tree, to: Direction) {
        self.sync(tree);
        let next = match &self.selected {
            Some(key) if tree.find(key).is_some() => tree.neighbour(key, to),
            _ => Some(Key::Root),
        };
        if let Some(key) = next {
            self.show(tree, &key);
        }
    }

    /// Undoes one thing: a filled frame, then the cards, then the selection. `false` when
    /// there is nothing left.
    pub fn escape(&mut self) -> bool {
        self.busy = true;
        if self.cards.filled().is_some() {
            self.unfill();
        } else if self.cards.all().next().is_some() {
            self.awaited.clear();
            self.cards.retain(|_| false);
            self.synced = None;
        } else {
            return self.selected.take().is_some();
        }
        true
    }

    /// Makes a card cover the map, at 100%.
    pub fn fill(&mut self, id: CardId) {
        if self.cards.get(id).is_none() || self.view.width <= 0.0 {
            return;
        }
        if self.cards.filled().is_none() {
            let (camera, view) = (self.camera.state(), self.view);
            self.before_fill = Some(BeforeFill { camera, view, card: id });
        }
        self.busy = true;
        self.let_go();
        self.cards.fill(id, self.view);
        self.look_at_filled(id);
    }

    /// Gives a filled card its frame back, and the map the camera it had.
    pub fn unfill(&mut self) {
        self.busy = true;
        self.cards.unfill();
        self.end_fill();
    }

    /// The person moves the map: nothing brings a branch or a card into view any more.
    fn let_go(&mut self) {
        self.follow = None;
        self.aim = None;
    }

    /// Zooms around a screen point, as the wheel does.
    pub fn zoom_at(&mut self, factor: f32, at: Point) {
        self.busy = true;
        self.let_go();
        self.camera.zoom_at(factor, at);
    }

    /// Moves the map by `by` screen px, as a drag does.
    pub fn pan(&mut self, by: Vector) {
        self.busy = true;
        self.let_go();
        self.camera.pan(by);
    }

    /// Advances everything by `dt` seconds. `still` ends every motion at once; `held` is a drag
    /// that is not over, during which the map does not count as settled.
    pub fn tick(&mut self, tree: &Tree, dt: f32, still: bool, held: bool) -> Tick {
        self.sync(tree);
        self.time += dt;
        if self.cards.filled().is_none() {
            self.before_fill = None;
        }
        self.aim_light(tree);
        let lighting = self.lighting(tree);
        if still {
            self.camera.jump();
            self.cards.snap();
            self.light.0.snap();
            self.light.1.snap();
            self.lit.clone_from(&lighting);
            self.time = self.time.max(self.ends);
        } else {
            let step = dt / DIM_SECS;
            for (lit, goal) in self.lit.iter_mut().zip(&lighting) {
                *lit += (goal - *lit).clamp(-step, step);
            }
        }
        if self.time >= self.ends {
            self.end_effects();
        }
        let (near, slow) = LIGHT_ARRIVE;
        for spring in [&mut self.light.0, &mut self.light.1] {
            spring.step(dt);
            if (spring.value - spring.target).abs() < near && spring.velocity.abs() < slow {
                spring.snap();
            }
        }
        // Every part takes its step, whether or not another one moves.
        let moving = self.camera.tick(dt)
            | self.cards.tick(dt)
            | !(self.light.0.is_settled() && self.light.1.is_settled())
            | (self.lit != lighting)
            | (self.time < self.ends);
        let settled = self.busy && !moving && !held;
        self.busy = moving || (self.busy && held);
        Tick { moving, settled }
    }

    /// Ends the pulse, the ring and the motion of nodes. Their ages are differences of rounded
    /// times and can stay a hair short of the end, with no frame to come.
    fn end_effects(&mut self) {
        self.selected_at = f32::NEG_INFINITY;
        for spot in &mut self.spots {
            spot.entry = Entry::Slide { by: Vector::ZERO, alpha: 1.0 };
        }
    }

    /// Where every node is seen now. One that has not started yet is `None`.
    pub fn drawn(&self) -> Vec<Option<Drawn>> {
        let mut out: Vec<Option<Drawn>> = Vec::with_capacity(self.spots.len());
        // A child always comes after its parent.
        for (spot, rect) in self.spots.iter().zip(&self.layout) {
            let drawn = rect.and_then(|rect| {
                let left = 1.0 - ((self.time - spot.start) / GROW_SECS).clamp(0.0, 1.0);
                let left = left * left * left;
                match spot.entry {
                    Entry::Slide { by, alpha } => {
                        Some(Drawn { rect: rect + by * left, alpha: 1.0 - (1.0 - alpha) * left })
                    }
                    Entry::Grow if left >= 1.0 => None,
                    Entry::Grow => {
                        let from = match spot.parent {
                            Some(parent) => out[parent]?.rect.center(),
                            None => rect.center(),
                        };
                        let by = (from - rect.center()) * left;
                        Some(Drawn { rect: rect + by, alpha: 1.0 - left })
                    }
                }
            });
            out.push(drawn);
        }
        out
    }

    /// How strongly each node shows now.
    pub fn lit(&self) -> &[f32] {
        &self.lit
    }

    /// Seconds of motion so far.
    pub(super) fn time(&self) -> f32 {
        self.time
    }

    /// Seconds since the selection changed.
    pub fn selection_age(&self) -> f32 {
        self.time - self.selected_at
    }

    /// The world point the light is at.
    pub fn light(&self) -> Point {
        Point::new(self.light.0.value, self.light.1.value)
    }

    fn middle(&self) -> Point {
        Point::new(self.view.width / 2.0, self.view.height / 2.0)
    }

    fn select(&mut self, key: Key) {
        if self.selected.as_ref() != Some(&key) {
            self.selected = Some(key);
            self.selected_at = self.time;
            self.ends = self.ends.max(self.time + PULSE_SECS.max(RING_SECS));
        }
    }

    /// Selects `key` and brings it into view, or the closed node that hides it. What is on a
    /// card scrolls into view there, also when a reload has taken its node away.
    fn show(&mut self, tree: &Tree, key: &Key) {
        let card = self.cards.holds(key);
        let listed = tree.find(key).is_some();
        if !listed && card.is_none() {
            return;
        }
        self.busy = true;
        self.bodies.show(&mut self.cards, key);
        let filled = self.cards.filled();
        if filled.is_some() && filled == card {
            if listed {
                self.select(key.clone());
            }
            return;
        }
        if filled.is_some() {
            self.unfill();
        }
        self.remember();
        self.let_go();
        if listed {
            self.select(key.clone());
        }
        match card {
            Some(_) => self.aim_at(tree, key),
            None => self.fly_to_family(tree, key),
        }
    }

    /// Flies to a node and its card, and again when the card has its text.
    fn aim_at(&mut self, tree: &Tree, key: &Key) {
        self.fly_to_card(tree, key);
        self.aim = Some(key.clone());
        self.synced = None;
    }

    /// Flies to a node with its children, as far as they stay readable.
    fn fly_to_family(&mut self, tree: &Tree, key: &Key) {
        let Some(at) = tree.shown_or_ancestor(key) else { return };
        let Some(rect) = self.layout[at] else { return };
        let family = tree.nodes()[at]
            .children
            .iter()
            .filter_map(|&child| self.layout[child])
            .fold(rect, |all, child| all.union(&child))
            .expand(FIT_MARGIN);
        let fits = (self.view.width / family.width).min(self.view.height / family.height);
        if fits >= FLY_MIN_SCALE {
            self.camera.fit(family, self.view, 1.0);
        } else if fits > 0.0 {
            let at = Point::new(self.view.width / 4.0, self.view.height / 2.0);
            self.camera.fly_to(rect.center(), at, FLY_MIN_SCALE);
        }
    }

    /// Flies so that a node and the card it is on are in view. A commit goes with the card of
    /// its files.
    fn fly_to_card(&mut self, tree: &Tree, key: &Key) {
        let held = self.card_of(tree, key);
        let Some(card) = held.and_then(|id| self.cards.get(id)) else { return };
        let node = tree.shown_or_ancestor(key).and_then(|at| self.layout[at]);
        let both = node.map_or(card.target(), |rect| rect.union(&card.target()));
        let both = both.expand(CARD_MARGIN);
        let fits = (self.view.width / both.width).min(self.view.height / both.height);
        if fits > 0.0 {
            self.camera.fly_to(both.center(), self.middle(), fits.clamp(FLY_MIN_SCALE, 1.0));
        }
    }

    /// The card an item is on, or one with a file of a commit.
    fn card_of(&self, tree: &Tree, key: &Key) -> Option<CardId> {
        let of_file = || tree.files(key).iter().find_map(|file| self.cards.holds(file));
        self.cards.holds(key).or_else(of_file)
    }

    fn look_at_filled(&mut self, id: CardId) {
        if let Some(card) = self.cards.get(id) {
            self.camera.fly_to(card.target().center(), self.middle(), 1.0);
        }
    }

    /// How strongly each node should show: once something is selected or chosen, that, its path
    /// from the root and everything under the selection are lit, and the rest is dimmed.
    fn lighting(&self, tree: &Tree) -> Vec<f32> {
        let nodes = tree.nodes();
        let paths = self.paths(tree);
        if paths.is_empty() {
            return vec![1.0; nodes.len()];
        }
        let selected = self.selected.as_ref().and_then(|key| tree.find(key));
        // A child always comes after its parent, so one pass carries the light down.
        let mut under = vec![false; nodes.len()];
        for (at, node) in nodes.iter().enumerate() {
            under[at] =
                Some(at) == selected || node.parent.is_some_and(|parent| under[parent]);
        }
        let lit = |(at, under)| if under || paths.contains(&at) { 1.0 } else { OFF_PATH };
        under.into_iter().enumerate().map(lit).collect()
    }

    /// The nodes on the way from the root to the selection and to every chosen file.
    pub fn paths(&self, tree: &Tree) -> BTreeSet<usize> {
        self.selected.iter().chain(self.cards.chosen()).flat_map(|key| tree.path(key)).collect()
    }

    /// The light heads for the middle of the chosen files, or of the selection without any.
    fn aim_light(&mut self, tree: &Tree) {
        let centre = |key: &Key| Some(self.layout[tree.shown_or_ancestor(key)?]?.center());
        let mut at: Vec<Point> = self.cards.chosen().filter_map(centre).collect();
        if at.is_empty() {
            at.extend(self.selected.as_ref().and_then(centre));
        }
        if at.is_empty() {
            return;
        }
        let share = 1.0 / at.len() as f32;
        let sum = at.iter().fold(Vector::ZERO, |sum, at| sum + (*at - Point::ORIGIN));
        self.light.0.set_target(sum.x * share);
        self.light.1.set_target(sum.y * share);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explore::map::MapEvent;
    use crate::explore::sample::sample;
    use crate::explore::tree::Branch;

    const VIEW: Size = Size::new(1000.0, 700.0);

    fn rested(tree: &Tree) -> MapState {
        let mut state = MapState::new();
        state.sync(tree);
        state.set_view(VIEW);
        rest(&mut state, tree);
        state
    }

    fn rest(state: &mut MapState, tree: &Tree) {
        for _ in 0..400 {
            if !state.tick(tree, 0.016, false, false).moving {
                return;
            }
        }
        panic!("never rests");
    }

    fn keys(tree: &Tree, kind: Kind) -> Vec<Key> {
        let nodes = tree.nodes().iter().filter(|node| node.kind == kind);
        nodes.map(|node| node.key.clone()).collect()
    }

    fn target(state: &MapState, tree: &Tree, key: &Key) -> Rectangle {
        state.layout()[tree.find(key).expect("in the tree")].expect("shown")
    }

    #[test]
    fn the_first_view_shows_the_root_at_the_left_and_nodes_appear_one_after_another() {
        let tree = sample(60).0;
        let mut state = MapState::new();
        state.sync(&tree);
        state.set_view(VIEW);
        let root = state.camera.to_screen(target(&state, &tree, &Key::Root).center());
        assert!((root.y - 350.0).abs() < 0.01 && root.x < 100.0, "{root:?}");
        assert_eq!(state.scale(), START_SCALE);
        assert_eq!(state.drawn().iter().flatten().count(), 0);
        state.tick(&tree, 0.05, false, false);
        let seen = state.drawn().iter().flatten().count();
        assert!(seen > 0 && seen < tree.nodes().len(), "{seen}");
        rest(&mut state, &tree);
        assert_eq!(state.drawn().iter().flatten().count(), tree.nodes().len());
    }

    #[test]
    fn a_change_in_mid_motion_does_not_make_nodes_jump() {
        let mut tree = sample(200).0;
        let mut state = rested(&tree);
        let repos = keys(&tree, Kind::Repo);
        tree.set_open(&repos[0], false);
        state.sync(&tree);
        state.tick(&tree, 0.08, false, false);
        let before = state.drawn()[tree.find(&repos[1]).unwrap()].unwrap();
        tree.set_open(&repos[0], true);
        state.sync(&tree);
        let after = state.drawn()[tree.find(&repos[1]).unwrap()].unwrap();
        assert!(before.rect.position().distance(after.rect.position()) < 0.05);
        assert_eq!(before.alpha, after.alpha);
    }

    #[test]
    fn what_is_selected_or_chosen_is_lit_with_its_path_and_the_rest_is_dimmed() {
        let tree = sample(200).0;
        let mut state = rested(&tree);
        assert!(state.lit().iter().all(|&lit| lit == 1.0));
        let day = keys(&tree, Kind::Day)[1].clone();
        let file = keys(&tree, Kind::File).pop().unwrap();
        state.cards.choose_only(file.clone());
        state.selected = Some(day.clone());
        state.tick(&tree, 0.05, false, false);
        assert!(state.lit().iter().any(|&lit| lit > 0.5 && lit < 1.0), "it fades");
        rest(&mut state, &tree);
        let (to_day, to_file) = (tree.path(&day), tree.path(&file));
        let day = tree.find(&day).unwrap();
        let mut below = 0;
        for (at, node) in tree.nodes().iter().enumerate() {
            let under = tree.path(&node.key).contains(&day);
            let lit = under || to_day.contains(&at) || to_file.contains(&at);
            assert_eq!(state.lit()[at], if lit { 1.0 } else { 0.5 }, "{:?}", node.key);
            below += usize::from(under);
        }
        assert!(below > 5);
    }

    #[test]
    fn a_card_goes_along_with_its_file_and_stays_when_the_branch_closes() {
        let mut tree = sample(200).0;
        let mut state = rested(&tree);
        let file = keys(&tree, Kind::File).pop().unwrap();
        state.click(&tree, &file, false);
        rest(&mut state, &tree);
        let gap = |state: &MapState, tree: &Tree| {
            let card = state.cards.all().next().unwrap().rect();
            card.position() - target(state, tree, &file).position()
        };
        let before = gap(&state, &tree);
        let place = target(&state, &tree, &file);
        tree.set_open(&keys(&tree, Kind::Repo)[0], false);
        state.sync(&tree);
        rest(&mut state, &tree);
        assert!(target(&state, &tree, &file).position().distance(place.position()) > 100.0);
        let after = gap(&state, &tree);
        assert!((after.x - before.x).abs() < 0.05 && (after.y - before.y).abs() < 0.05);

        // Its own commit closes: the file is still chosen and the card keeps its column.
        let x = state.cards.all().next().unwrap().rect().x;
        tree.set_open(&file.commit().unwrap(), false);
        state.sync(&tree);
        rest(&mut state, &tree);
        assert_eq!(state.cards.chosen().collect::<Vec<_>>(), [&file]);
        assert!((state.cards.all().next().unwrap().rect().x - x).abs() < 0.05);
    }

    #[test]
    fn a_filled_card_stays_put_on_screen_when_the_tree_changes() {
        let mut tree = sample(200).0;
        let mut state = rested(&tree);
        let file = keys(&tree, Kind::File).pop().unwrap();
        state.click(&tree, &file, false);
        rest(&mut state, &tree);
        let id = state.cards.all().next().unwrap().id;
        state.fill(id);
        rest(&mut state, &tree);
        let corner = |state: &MapState| {
            state.camera.to_screen(state.cards.get(id).unwrap().rect().position())
        };
        let before = corner(&state);
        tree.set_open(&keys(&tree, Kind::Repo)[0], false);
        state.sync(&tree);
        assert!(corner(&state).distance(before) < 0.05);
        rest(&mut state, &tree);
        assert!(corner(&state).distance(before) < 0.05);
    }

    #[test]
    fn a_card_covers_the_map_although_the_tree_changes_on_the_way() {
        // One change moves the card, the other leaves it where it is.
        for moves in [true, false] {
            let mut tree = sample(200).0;
            let mut state = rested(&tree);
            let file = keys(&tree, Kind::File).pop().unwrap();
            state.click(&tree, &file, false);
            rest(&mut state, &tree);
            let id = state.cards.all().next().unwrap().id;
            let from = state.cards.get(id).unwrap().target().position();
            state.fill(id);
            for _ in 0..4 {
                state.tick(&tree, 0.016, false, false);
            }
            let before = tree.revision();
            if moves {
                tree.set_open(&keys(&tree, Kind::Repo)[0], false);
            } else {
                tree.set_branch(&file.commit().unwrap(), Branch::Loading);
            }
            assert_ne!(tree.revision(), before);
            state.sync(&tree);
            rest(&mut state, &tree);
            let card = state.cards.get(id).unwrap().rect();
            assert_eq!(card.position().distance(from) > 100.0, moves);
            let corner = state.camera.to_screen(card.position());
            assert!(corner.distance(Point::new(10.0, 10.0)) < 0.5, "{corner:?}");
            assert!((state.scale() - 1.0).abs() < 1e-3);
        }
    }

    #[test]
    fn no_effect_outlives_the_motion_whenever_it_started() {
        let tree = sample(200).0;
        for still in [true, false] {
            let mut state = rested(&tree);
            // Many moments, as the sums of `f32` seconds round differently at each.
            for (i, node) in tree.nodes().iter().enumerate() {
                state.command(&tree, Command::Show(node.key.clone()));
                let dt = 0.016 + i as f32 * 0.000_013;
                if still {
                    assert!(!state.tick(&tree, dt, true, false).moving);
                } else {
                    assert!((0..2_000).any(|_| !state.tick(&tree, dt, false, false).moving), "never at rest");
                }
                let age = state.selection_age();
                assert!(age >= PULSE_SECS.max(RING_SECS), "still {still}, {i}: {age}");
            }
        }
    }

    #[test]
    fn a_tree_changed_since_the_last_view_is_followed_first() {
        type Call = dyn Fn(&mut MapState, &Tree, &Key);
        let calls: [(&str, &Call); 7] = [
            ("prune", &|state, tree, _| state.prune(tree)),
            ("show", &|state, tree, key| state.command(tree, Command::Show(key.clone()))),
            ("fit", &|state, tree, _| state.command(tree, Command::Fit)),
            ("click", &|state, tree, key| drop(state.click(tree, key, false))),
            ("walk", &|state, tree, _| state.walk(tree, Direction::Down)),
            ("place", &|state, tree, _| state.place_cards(tree)),
            ("tick", &|state, tree, _| {
                state.tick(tree, 0.016, false, false);
            }),
        ];
        for (name, call) in calls {
            let (mut tree, details) = sample(200);
            let mut state = rested(&tree);
            let last = keys(&tree, Kind::File).pop().unwrap();
            state.click(&tree, &last, false);
            rest(&mut state, &tree);
            let (repo, sha, detail) = &details[0];
            let file = |i| {
                let path = format!("next/{i}.rs");
                std::sync::Arc::new(git_canvas_core::browse::FileDiff { path, ..(*detail.files[0]).clone() })
            };
            tree.add_files(repo, sha, &(0..12).map(file).collect::<Vec<_>>(), false);
            call(&mut state, &tree, &last);
            assert_eq!(state.layout().len(), tree.nodes().len(), "{name}");
            assert_eq!(state.layout(), layout::layout(&tree), "{name}");
        }
    }

    #[test]
    fn the_light_does_not_keep_the_map_awake() {
        let tree = sample(200).0;
        let mut state = rested(&tree);
        let file = keys(&tree, Kind::File).pop().unwrap();
        state.command(&tree, Command::Show(file));
        let (mut frame, mut stood) = (0, 0);
        let mut last = state.camera.to_screen(Point::ORIGIN);
        while state.tick(&tree, 0.016, false, false).moving {
            frame += 1;
            assert!(frame < 2_000, "never at rest");
            let now = state.camera.to_screen(Point::ORIGIN);
            if now != last {
                stood = frame;
            }
            last = now;
        }
        assert!(stood > 20 && frame - stood <= 15, "camera until {stood}, frames until {frame}");
    }

    #[test]
    fn choosing_a_commit_that_failed_loads_it_again_and_then_its_files() {
        let (mut tree, details) = sample(200);
        let (repo, sha, detail) = &details[0];
        let commit = Key::Commit(repo.clone(), sha.clone());
        tree.set_branch(&commit, Branch::NotLoaded);
        tree.set_branch(&commit, Branch::Failed("mất mạng".into()));
        for open in [true, false] {
            let mut tree = tree.clone();
            tree.set_open(&commit, open);
            let mut state = rested(&tree);
            let failed = Key::Failed(Box::new(commit.clone()));
            assert_eq!(state.click(&tree, &commit, true), Some(MapEvent::Load(failed)));
            tree.set_branch(&commit, Branch::Loading);
            state.sync(&tree);
            tree.set_detail(repo, sha, detail);
            state.sync(&tree);
            assert!(state.cards.chosen().count() > 0);
            assert_eq!(state.cards.chosen().cloned().collect::<Vec<_>>(), tree.files(&commit));
        }
    }

    #[test]
    fn chosen_files_missing_during_a_reload_stay_until_they_are_pruned() {
        let mut tree = sample(200).0;
        let mut state = rested(&tree);
        let files = keys(&tree, Kind::File);
        let gone = files[0].clone();
        let kept = files.last().unwrap().clone();
        state.click(&tree, &kept, false);
        state.click(&tree, &gone, true);
        rest(&mut state, &tree);
        tree.set_branch(&gone.commit().unwrap(), Branch::NotLoaded);
        state.sync(&tree);
        rest(&mut state, &tree);
        // Its commit is still listed.
        state.prune(&tree);
        assert_eq!(state.cards.chosen().count(), 2);
        let repo = Key::Repo(gone.repo().unwrap().clone());
        let repos = tree.nodes().iter().filter(|node| node.kind == Kind::Repo && node.key != repo);
        let repos = repos.map(|node| git_canvas_core::browse::RepoEntry {
            id: node.key.repo().unwrap().clone(),
            private: node.private,
            url: node.url.clone(),
        });
        let repos = repos.collect();
        tree.set_repos(repos);
        state.sync(&tree);
        assert_eq!(state.cards.chosen().count(), 2);
        state.prune(&tree);
        assert_eq!(state.cards.chosen().collect::<Vec<_>>(), [&kept]);
        assert_eq!(state.selected, None);
    }

    #[test]
    fn back_returns_to_the_view_and_selection_before() {
        let mut tree = sample(200).0;
        let mut state = rested(&tree);
        assert!(!state.can_go_back());
        let commits = keys(&tree, Kind::Commit);
        let mut stops = Vec::new();
        for key in &commits[..3] {
            stops.push((state.camera.state(), state.selected.clone()));
            state.command(&tree, Command::Show(key.clone()));
            rest(&mut state, &tree);
        }
        for (camera, selected) in stops[1..].iter().rev() {
            state.command(&tree, Command::Back);
            rest(&mut state, &tree);
            assert_eq!((&state.camera.state(), &state.selected), (camera, selected));
        }

        // The last commit moves up as the repository above it closes: back finds it there.
        let last = commits.last().unwrap();
        state.command(&tree, Command::Show(last.clone()));
        rest(&mut state, &tree);
        let seen = |state: &MapState, tree: &Tree| {
            state.camera.to_screen(target(state, tree, last).center())
        };
        let before = seen(&state, &tree);
        state.command(&tree, Command::Show(commits[0].clone()));
        rest(&mut state, &tree);
        tree.set_open(&keys(&tree, Kind::Repo)[0], false);
        state.sync(&tree);
        rest(&mut state, &tree);
        state.command(&tree, Command::Back);
        rest(&mut state, &tree);
        assert!(seen(&state, &tree).distance(before) < 0.5, "{:?} {before:?}", seen(&state, &tree));
        assert_eq!(state.selected.as_ref(), Some(last));
    }

    #[test]
    fn the_history_ends_at_thirty_steps() {
        let tree = sample(600).0;
        let mut state = rested(&tree);
        for key in &keys(&tree, Kind::File)[..40] {
            state.command(&tree, Command::Show(key.clone()));
        }
        let mut steps = 0;
        while state.can_go_back() {
            state.command(&tree, Command::Back);
            steps += 1;
            assert!(steps <= 30);
        }
        assert_eq!(steps, 30);
    }

    #[test]
    fn show_finds_a_file_in_a_closed_branch_and_ends_the_fill_of_another_card() {
        let mut tree = sample(200).0;
        let mut state = rested(&tree);
        let files = keys(&tree, Kind::File);
        let (first, last) = (files[0].clone(), files.last().unwrap().clone());
        state.click(&tree, &first, false);
        let id = state.cards.all().next().unwrap().id;
        state.fill(id);
        state.command(&tree, Command::Show(first.clone()));
        assert_eq!(state.cards.filled(), Some(id), "already on the filled card");
        for command in [Command::ZoomIn, Command::Fit, Command::Back, Command::Centre(Point::ORIGIN)] {
            let before = state.camera.state();
            state.command(&tree, command);
            assert_eq!(state.camera.state(), before, "a filled card holds the map");
        }

        let commit = last.commit().unwrap();
        tree.set_open(&commit, false);
        state.sync(&tree);
        state.command(&tree, Command::Show(last.clone()));
        rest(&mut state, &tree);
        assert_eq!(state.cards.filled(), None);
        assert_eq!(state.selected, Some(last));
        let at = state.camera.to_screen(target(&state, &tree, &commit).center());
        assert!(Rectangle::with_size(VIEW).contains(at), "{at:?}");
    }

    #[test]
    fn centre_puts_a_world_point_in_the_middle_at_once() {
        let tree = sample(60).0;
        let mut state = rested(&tree);
        let at = Point::new(700.0, -120.0);
        state.command(&tree, Command::Centre(at));
        let scale = state.scale();
        assert!(state.camera.to_screen(at).distance(Point::new(500.0, 350.0)) < 0.01);
        assert!(!state.tick(&tree, 0.016, false, false).moving);
        assert_eq!(state.scale(), scale);
    }

    #[test]
    fn the_light_glides_to_the_middle_of_the_chosen_files() {
        let tree = sample(200).0;
        let mut state = rested(&tree);
        let files = keys(&tree, Kind::File);
        state.click(&tree, &files[0], false);
        state.click(&tree, &files[5], true);
        state.tick(&tree, 0.05, false, false);
        let on_the_way = state.light();
        rest(&mut state, &tree);
        let (a, b) = (target(&state, &tree, &files[0]), target(&state, &tree, &files[5]));
        let middle = Point::new(a.center_x(), (a.center_y() + b.center_y()) / 2.0);
        assert!(state.light().distance(middle) < 0.1);
        assert!(on_the_way.distance(middle) > 10.0);
    }

    #[test]
    fn more_of_a_branch_leaves_the_node_above_it_in_place() {
        let (mut tree, details) = sample(200);
        let (repo, sha, detail) = &details[0];
        tree.add_files(repo, sha, &[], true);
        let commit = Key::Commit(repo.clone(), sha.clone());
        let more = Key::More(Box::new(commit.clone()));
        let last = tree.files(&commit).pop().unwrap();
        let mut state = rested(&tree);
        assert_eq!(state.click(&tree, &more, false), Some(MapEvent::Load(more)));
        assert_eq!(state.selected, None);
        let seen = |state: &MapState, tree: &Tree| {
            let at = state.drawn()[tree.find(&last).unwrap()].unwrap().rect.center();
            state.camera.to_screen(at)
        };
        let before = seen(&state, &tree);
        tree.set_branch(&commit, Branch::Loading);
        state.sync(&tree);
        let files: Vec<_> = (0..12)
            .map(|i| {
                let path = format!("next/{i}.rs");
                std::sync::Arc::new(git_canvas_core::browse::FileDiff { path, ..(*detail.files[0]).clone() })
            })
            .collect();
        tree.add_files(repo, sha, &files, false);
        state.sync(&tree);
        rest(&mut state, &tree);
        assert!(seen(&state, &tree).distance(before) < 0.05);
    }
}
