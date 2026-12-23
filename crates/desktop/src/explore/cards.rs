//! The cards that show chosen files, and their rules.
//!
//! Pure state in world px: what the map knows about files comes in as arguments, and nothing is
//! drawn. There is one shared card as soon as anything is chosen, and up to three cards pulled
//! out of it. No file is on two cards and no card is empty.

use iced::{Point, Rectangle, Size, Vector};

use super::frame::{Frame, HandSize};
use super::key::Key;

/// The text sizes, and the one a new session starts with.
const TEXT_SIZES: [f32; 5] = [10.0, 12.0, 14.0, 16.0, 20.0];
const DEFAULT_TEXT: usize = 1;
const MAX_PULLED: usize = 3;
/// A section added to a card that already holds this many starts folded.
const OPEN_SECTIONS: usize = 20;
/// Where the divider of two columns starts, in percent from the left.
const MIDDLE: f32 = 50.0;
/// The shared card opens this far right of its files.
const FILE_GAP: f32 = 40.0;
/// Space between cards side by side, and one above another.
const BESIDE_GAP: f32 = 36.0;
const BELOW_GAP: f32 = 26.0;
/// Two cards stand side by side only if both can be seen at this zoom or closer, with this much
/// of the map left as margin.
const BESIDE_ZOOM: f32 = 0.8;
const FIT_MARGIN: f32 = 44.0;
/// Where a pulled-out card starts from, measured from the shared one, before it is placed.
const PULL_OFFSET: Vector = Vector { x: 20.0, y: 40.0 };

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CardId(u32);

/// One file, pull request or comment on a card.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub key: Key,
    pub folded: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub id: CardId,
    pub sections: Vec<Section>,
    pub shared: bool,
    /// Two columns instead of one.
    pub two: bool,
    /// The divider of two columns, in percent from the left.
    pub split: f32,
    pub scroll: f32,
    /// Put somewhere by hand, so `place` leaves it.
    pub moved: bool,
    /// Whether ↑ and ↓ lead to another file or section, as `Cards::set_steps` was told.
    pub steps: bool,
    pub frame: Frame,
    /// Whether the shared card has been given its place beside the files.
    placed: bool,
    /// The section ↑ and ↓ count from; `None` for the first one.
    current: Option<Key>,
}

impl Card {
    /// The rectangle in the world, as shown now.
    pub fn rect(&self) -> Rectangle {
        self.frame.shown()
    }

    /// The rectangle the card is heading for.
    pub fn target(&self) -> Rectangle {
        self.frame.target(self.shared, self.two)
    }

    /// Follows a drag of the header. Only a pulled-out card that does not fill the view moves.
    pub fn drag_to(&mut self, at: Point) {
        if !self.shared && !self.frame.is_filled() {
            self.moved = true;
            self.frame.jump_to(at);
        }
    }

    fn holds(&self, key: &Key) -> bool {
        self.sections.iter().any(|section| section.key == *key)
    }

    /// Keeps the sections `keep` answers for. A current section that goes hands over to the next
    /// one that stays, or to the previous one at the end.
    fn retain_sections(&mut self, keep: impl Fn(&Key) -> bool) {
        if let Some(current) = &self.current {
            let keys = || self.sections.iter().map(|section| &section.key);
            let from = keys().position(|key| key == current).unwrap_or(0);
            let next = keys().skip(from).find(|key| keep(key));
            let heir = next.or_else(|| keys().take(from).filter(|key| keep(key)).last());
            self.current = heir.cloned();
        }
        self.sections.retain(|section| keep(&section.key));
    }
}

/// How a card stands, to give it back when a drag is called off.
#[derive(Debug, Clone)]
pub struct Stand {
    frame: Frame,
    moved: bool,
    split: f32,
    shared_size: HandSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Right,
    Bottom,
    Corner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullError {
    /// The shared card would be left with nothing, which also covers a file it does not hold.
    LastSection,
    TooMany,
}

#[derive(Debug, Clone)]
pub struct Cards {
    shared: Option<Card>,
    pulled: Vec<Card>,
    /// Index into `TEXT_SIZES`.
    text_size: usize,
    /// The hand-set size of the shared card, kept while there is none.
    shared_size: HandSize,
    next_id: u32,
}

impl Default for Cards {
    fn default() -> Self {
        Self::new()
    }
}

impl Cards {
    pub fn new() -> Self {
        Self {
            shared: None,
            pulled: Vec::new(),
            text_size: DEFAULT_TEXT,
            shared_size: HandSize::default(),
            next_id: 0,
        }
    }

    /// Every card, the shared one first.
    pub fn all(&self) -> impl Iterator<Item = &Card> {
        self.shared.iter().chain(&self.pulled)
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Card> {
        self.shared.iter_mut().chain(&mut self.pulled)
    }

    pub fn get(&self, id: CardId) -> Option<&Card> {
        self.all().find(|card| card.id == id)
    }

    pub fn get_mut(&mut self, id: CardId) -> Option<&mut Card> {
        self.all_mut().find(|card| card.id == id)
    }

    /// Every chosen key, card by card.
    pub fn chosen(&self) -> impl Iterator<Item = &Key> {
        self.all().flat_map(|card| card.sections.iter().map(|section| &section.key))
    }

    pub fn holds(&self, key: &Key) -> Option<CardId> {
        self.all().find(|card| card.holds(key)).map(|card| card.id)
    }

    /// Chooses `key` and nothing else. A shared card that already holds it stays where it is;
    /// otherwise a new one opens, to be placed beside the file.
    pub fn choose_only(&mut self, key: Key) {
        self.pulled.clear();
        match self.shared.as_mut().filter(|card| card.holds(&key)) {
            Some(card) => {
                if card.sections.len() > 1 {
                    card.scroll = 0.0;
                }
                card.retain_sections(|other| *other == key);
                card.sections[0].folded = false;
                card.current = None;
            }
            None => self.shared = Some(self.open_shared(key)),
        }
    }

    /// Adds `key` to the shared card, or takes it off the card it is on.
    pub fn toggle(&mut self, key: Key) {
        if self.holds(&key).is_some() {
            self.drop_key(&key);
        } else {
            self.add(key);
        }
    }

    /// Drops all of `keys` when all are chosen, and otherwise adds the missing ones.
    pub fn toggle_all(&mut self, keys: &[Key]) {
        if keys.iter().all(|key| self.holds(key).is_some()) {
            self.retain(|key| !keys.contains(key));
            return;
        }
        for key in keys {
            if self.holds(key).is_none() {
                self.add(key.clone());
            }
        }
    }

    /// Says which section of the shared card is in view, at the top; ↑ and ↓ count from it.
    pub fn set_current(&mut self, key: &Key) {
        if let Some(card) = self.shared.as_mut().filter(|card| card.holds(key)) {
            card.current = Some(key.clone());
        }
    }

    /// Says whether ↑ and ↓ of the shared card lead anywhere, which only the tree can tell for
    /// a single file.
    pub fn set_steps(&mut self, steps: bool) {
        if let Some(card) = &mut self.shared {
            card.steps = steps;
        }
    }

    /// The ↑ and ↓ of the shared card, `by` being -1 or 1. With one file chosen it is replaced
    /// by a neighbour in `files`, round the ends; with several, the answer is the section to
    /// scroll to. `None` when there is nothing to go to.
    pub fn step(&mut self, files: &[Key], by: i32) -> Option<Key> {
        let chosen = self.chosen().count();
        let card = self.shared.as_mut()?;
        let round = |from: usize, len: usize| {
            (from as i64 + i64::from(by)).rem_euclid(len as i64) as usize
        };
        if chosen > 1 {
            let current = card.current.as_ref();
            let from = card.sections.iter().position(|section| Some(&section.key) == current);
            let to = round(from.unwrap_or(0), card.sections.len());
            card.current = Some(card.sections[to].key.clone());
            return card.current.clone();
        }
        let section = card.sections.first_mut()?;
        let from = files.iter().position(|file| *file == section.key)?;
        section.key = files[round(from, files.len())].clone();
        section.folded = false;
        card.scroll = 0.0;
        card.current = None;
        Some(section.key.clone())
    }

    /// Gives `key` a card of its own, at `at` when it was dragged there. A file that already has
    /// one answers with it.
    pub fn pull_out(&mut self, key: &Key, at: Option<Point>) -> Result<CardId, PullError> {
        if let Some(card) = self.pulled.iter().find(|card| card.holds(key)) {
            return Ok(card.id);
        }
        let shared = self.shared.as_ref().ok_or(PullError::LastSection)?;
        let index = shared
            .sections
            .iter()
            .position(|section| section.key == *key)
            .filter(|_| shared.sections.len() > 1)
            .ok_or(PullError::LastSection)?;
        if self.pulled.len() >= MAX_PULLED {
            return Err(PullError::TooMany);
        }
        self.unfill();
        let at = at.filter(|at| at.x.is_finite() && at.y.is_finite());
        let id = self.new_id();
        let text_px = self.text_px();
        let shared = self.shared.as_mut().ok_or(PullError::LastSection)?;
        let mut section = shared.sections[index].clone();
        shared.retain_sections(|other| other != key);
        section.folded = false;
        let start = at.unwrap_or_else(|| shared.target().position() + PULL_OFFSET);
        let two = shared.two;
        let card = Card {
            id,
            sections: vec![section],
            shared: false,
            two,
            split: shared.split,
            scroll: 0.0,
            moved: at.is_some(),
            steps: false,
            frame: Frame::new(start, text_px, HandSize::default(), false, two),
            placed: true,
            current: None,
        };
        self.pulled.push(card);
        Ok(id)
    }

    /// Returns a pulled-out card's file to the shared card.
    pub fn put_back(&mut self, id: CardId) {
        let Some(index) = self.pulled.iter().position(|card| card.id == id) else {
            return;
        };
        self.unfill();
        let card = self.pulled.remove(index);
        if let Some(shared) = &mut self.shared {
            shared.sections.extend(card.sections);
        }
    }

    /// Closes a card; its files are no longer chosen.
    pub fn close(&mut self, id: CardId) {
        self.pulled.retain(|card| card.id != id);
        if self.shared.as_ref().is_some_and(|card| card.id == id) {
            let old = self.shared.take();
            self.promote(old);
        }
    }

    pub fn drop_key(&mut self, key: &Key) {
        self.retain(|chosen| chosen != key);
    }

    /// Keeps the files `keep` answers for; cards left empty close.
    pub fn retain(&mut self, keep: impl Fn(&Key) -> bool) {
        for card in self.all_mut() {
            card.retain_sections(&keep);
        }
        self.pulled.retain(|card| !card.sections.is_empty());
        if self.shared.as_ref().is_some_and(|card| card.sections.is_empty()) {
            let old = self.shared.take();
            self.promote(old);
        }
    }

    pub fn text_px(&self) -> f32 {
        TEXT_SIZES[self.text_size]
    }

    /// Takes the next larger text size; `false` at the largest.
    pub fn larger(&mut self) -> bool {
        self.set_text_size(self.text_size + 1)
    }

    /// Takes the next smaller text size; `false` at the smallest.
    pub fn smaller(&mut self) -> bool {
        self.text_size.checked_sub(1).is_some_and(|size| self.set_text_size(size))
    }

    /// Drags an edge to the pointer at `to`; `map` is the part of the world the map shows.
    pub fn drag_edge(&mut self, id: CardId, edge: Edge, to: Point, map: Rectangle) {
        let Some(card) = self.get_mut(id).filter(|card| !card.frame.is_filled()) else {
            return;
        };
        let from = card.target().position();
        let width = (edge != Edge::Bottom).then_some(to.x - from.x);
        let height = (edge != Edge::Right).then_some(to.y - from.y);
        card.frame.drag_size(width, height, map);
        if card.shared {
            self.shared_size = card.frame.hand();
        }
    }

    /// Forgets the hand-set size.
    pub fn auto_size(&mut self, id: CardId) {
        let Some(card) = self.get_mut(id).filter(|card| !card.frame.is_filled()) else {
            return;
        };
        card.frame.set_hand(HandSize::default());
        if card.shared {
            self.shared_size = HandSize::default();
        }
    }

    /// Makes a card cover a map of size `view`; a card filled before gets its frame back.
    pub fn fill(&mut self, id: CardId, view: Size) {
        if self.get(id).is_none() {
            return;
        }
        self.unfill();
        if let Some(card) = self.get_mut(id) {
            card.frame.fill(view);
        }
    }

    pub fn unfill(&mut self) {
        self.all_mut().for_each(|card| card.frame.unfill());
    }

    pub fn filled(&self) -> Option<CardId> {
        self.all().find(|card| card.frame.is_filled()).map(|card| card.id)
    }

    pub fn standing(&self, id: CardId) -> Option<Stand> {
        self.get(id).map(|card| Stand {
            frame: card.frame.clone(),
            moved: card.moved,
            split: card.split,
            shared_size: self.shared_size,
        })
    }

    /// Puts a card back as it stood.
    pub fn stand(&mut self, id: CardId, before: Stand) {
        let Some(card) = self.get_mut(id) else { return };
        card.frame = before.frame;
        card.moved = before.moved;
        card.split = before.split;
        self.shared_size = before.shared_size;
    }

    /// Fits the filled card to a map that changed size.
    pub fn refit(&mut self, view: Size) {
        if let Some(card) = self.all_mut().find(|card| card.frame.is_filled()) {
            card.frame.fill(view);
        }
    }

    /// The height the card would be with all its content shown.
    pub fn set_content_height(&mut self, id: CardId, height: f32) {
        if let Some(card) = self.get_mut(id) {
            card.frame.set_content_height(height, card.shared, card.two);
        }
    }

    /// Puts a new shared card right of its files, level with the first one, and lines up the
    /// pulled-out cards nobody moved: right of the shared card, or below it on a narrow map.
    pub fn place(&mut self, column_right: f32, first_file_y: f32, view: Size) {
        let Some(shared) = &mut self.shared else {
            return;
        };
        if !shared.placed && column_right.is_finite() && first_file_y.is_finite() {
            shared.frame.jump_to(Point::new(column_right + FILE_GAP, first_file_y));
            shared.placed = true;
        }
        let base = Rectangle::new(
            shared.target().position(),
            shared.frame.resting_size(true, shared.two),
        );
        let mut beside_y = base.y;
        let mut below_y = base.y + base.height + BELOW_GAP;
        for card in self.pulled.iter_mut().filter(|card| !card.moved) {
            let size = card.frame.resting_size(false, card.two);
            let both = base.width + BESIDE_GAP + size.width;
            let (x, y) = if (view.width - FIT_MARGIN) / both < BESIDE_ZOOM {
                (base.x, &mut below_y)
            } else {
                (base.x + base.width + BESIDE_GAP, &mut beside_y)
            };
            if !card.frame.is_filled() {
                card.frame.move_to(Point::new(x, *y));
            }
            *y += size.height + BELOW_GAP;
        }
    }

    /// Advances every card by `dt` seconds; `true` while any still moves.
    pub fn tick(&mut self, dt: f32) -> bool {
        self.all_mut()
            .fold(false, |moving, card| card.frame.tick(dt, card.shared, card.two) | moving)
    }

    /// Ends every motion (reduced motion).
    pub fn snap(&mut self) {
        self.all_mut().for_each(|card| card.frame.snap(card.shared, card.two));
    }

    fn set_text_size(&mut self, size: usize) -> bool {
        let Some(&text_px) = TEXT_SIZES.get(size) else {
            return false;
        };
        self.text_size = size;
        self.all_mut().for_each(|card| card.frame.set_text_px(text_px));
        true
    }

    fn new_id(&mut self) -> CardId {
        self.next_id = self.next_id.wrapping_add(1);
        CardId(self.next_id)
    }

    fn open_shared(&mut self, key: Key) -> Card {
        Card {
            id: self.new_id(),
            sections: vec![Section { key, folded: false }],
            shared: true,
            two: false,
            split: MIDDLE,
            scroll: 0.0,
            moved: false,
            steps: true,
            frame: Frame::new(Point::ORIGIN, self.text_px(), self.shared_size, true, false),
            placed: false,
            current: None,
        }
    }

    fn add(&mut self, key: Key) {
        match &mut self.shared {
            Some(card) => {
                let folded = card.sections.len() >= OPEN_SECTIONS;
                card.sections.push(Section { key, folded });
            }
            None => self.shared = Some(self.open_shared(key)),
        }
    }

    /// Makes the first pulled-out card the shared one, where `old` stood. It keeps its hand-set
    /// size, takes the remembered one of the shared card for what it was not given, and that is
    /// remembered from then on. A fill ends, as the card moves from under the camera.
    fn promote(&mut self, old: Option<Card>) {
        if self.pulled.is_empty() {
            return;
        }
        let mut card = self.pulled.remove(0);
        card.shared = true;
        card.moved = false;
        card.frame.unfill();
        self.shared_size = card.frame.hand().or(self.shared_size);
        card.frame.set_hand(self.shared_size);
        card.placed = old.as_ref().is_some_and(|old| old.placed);
        if let Some(old) = old.filter(|old| old.placed) {
            card.frame.move_to(old.target().position());
        }
        self.shared = Some(card);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use git_canvas_core::browse::{RepoId, Sha};
    use iced::{Point, Rectangle, Size};

    use super::*;

    const VIEW: Size = Size { width: 1600.0, height: 900.0 };
    const MAP: Rectangle = Rectangle { x: 0.0, y: 0.0, width: 4000.0, height: 3000.0 };

    fn key(n: usize) -> Key {
        let repo = RepoId::parse("a/b").expect("valid repo");
        let sha = Sha::parse(&"1".repeat(40)).expect("valid sha");
        Key::File(repo, sha, format!("f{n}").into())
    }

    fn keys(n: usize) -> Vec<Key> {
        (0..n).map(key).collect()
    }

    /// The first `n` keys chosen on the shared card, placed and at rest.
    fn chosen(n: usize) -> Cards {
        let mut cards = Cards::new();
        cards.toggle_all(&keys(n));
        cards.place(500.0, 100.0, VIEW);
        cards.snap();
        cards
    }

    fn shared(cards: &Cards) -> &Card {
        cards.all().find(|card| card.shared).expect("a shared card")
    }

    fn shared_id(cards: &Cards) -> CardId {
        shared(cards).id
    }

    fn pulled(cards: &Cards) -> Vec<&Card> {
        cards.all().filter(|card| !card.shared).collect()
    }

    fn held(card: &Card) -> Vec<Key> {
        card.sections.iter().map(|section| section.key.clone()).collect()
    }

    fn size(cards: &Cards, id: CardId) -> (f32, f32) {
        let rect = cards.get(id).expect("card").target();
        (rect.width, rect.height)
    }

    // Choosing files.

    #[test]
    fn choosing_only_one_file_drops_the_others_and_closes_pulled_out_cards() {
        let mut cards = chosen(3);
        cards.pull_out(&key(1), None).expect("pull out");
        cards.choose_only(key(2));
        assert_eq!(cards.all().count(), 1);
        assert_eq!(held(shared(&cards)), vec![key(2)]);
    }

    #[test]
    fn choosing_only_a_file_already_on_the_shared_card_keeps_that_card_where_it_is() {
        let mut cards = chosen(3);
        let (id, at) = (shared_id(&cards), shared(&cards).target());
        cards.choose_only(key(1));
        cards.place(900.0, 700.0, VIEW);
        assert_eq!(shared_id(&cards), id);
        assert_eq!(shared(&cards).target().position(), at.position());
    }

    #[test]
    fn choosing_only_another_file_opens_the_card_afresh_beside_it() {
        let mut cards = chosen(1);
        cards.choose_only(key(7));
        cards.place(900.0, 700.0, VIEW);
        assert_eq!(shared(&cards).target().position(), Point::new(940.0, 700.0));
    }

    #[test]
    fn toggle_adds_a_file_to_the_shared_card_and_takes_it_off_again() {
        let mut cards = Cards::new();
        cards.toggle(key(0));
        cards.toggle(key(1));
        assert_eq!(held(shared(&cards)), keys(2));
        assert_eq!(cards.holds(&key(1)), Some(shared_id(&cards)));
        cards.toggle(key(0));
        assert_eq!(cards.chosen().cloned().collect::<Vec<_>>(), vec![key(1)]);
        cards.toggle(key(1));
        assert_eq!(cards.all().count(), 0);
        assert_eq!(cards.holds(&key(1)), None);
    }

    #[test]
    fn toggle_all_adds_what_is_missing_and_drops_all_when_all_are_chosen() {
        let mut cards = Cards::new();
        cards.toggle(key(1));
        cards.toggle(key(9));
        cards.toggle_all(&[key(0), key(1), key(2), key(0)]);
        assert_eq!(held(shared(&cards)), vec![key(1), key(9), key(0), key(2)]);
        cards.toggle_all(&keys(3));
        assert_eq!(held(shared(&cards)), vec![key(9)]);
        cards.toggle_all(&[]);
        assert_eq!(held(shared(&cards)), vec![key(9)]);
    }

    // The shared card.

    #[test]
    fn the_shared_card_opens_40_right_of_the_files_and_stays_while_files_are_added() {
        let mut cards = chosen(1);
        assert_eq!(shared(&cards).rect().position(), Point::new(540.0, 100.0));
        cards.toggle(key(1));
        cards.place(900.0, 40.0, VIEW);
        assert_eq!(shared(&cards).target().position(), Point::new(540.0, 100.0));
    }

    #[test]
    fn sections_past_the_twentieth_start_folded() {
        let mut cards = chosen(22);
        let folded: Vec<bool> = shared(&cards).sections.iter().map(|s| s.folded).collect();
        assert_eq!(folded.iter().filter(|f| **f).count(), 2);
        assert!(!folded[19] && folded[20] && folded[21]);
        cards.toggle(key(30));
        assert!(shared(&cards).sections.last().expect("section").folded);
    }

    #[test]
    fn step_with_one_file_replaces_it_and_wraps_round_without_moving_the_card() {
        let mut cards = Cards::new();
        cards.choose_only(key(2));
        cards.place(500.0, 100.0, VIEW);
        cards.snap();
        let (id, at) = (shared_id(&cards), shared(&cards).rect());
        cards.get_mut(id).expect("card").scroll = 80.0;
        let files = keys(3);
        assert_eq!(cards.step(&files, 1), Some(key(0)));
        assert_eq!(cards.step(&files, -1), Some(key(2)));
        assert_eq!(cards.step(&files, -1), Some(key(1)));
        assert_eq!(held(shared(&cards)), vec![key(1)]);
        assert_eq!(shared_id(&cards), id);
        assert_eq!(shared(&cards).rect(), at);
        assert_eq!(shared(&cards).scroll, 0.0);
    }

    #[test]
    fn step_with_several_files_walks_the_sections() {
        let mut cards = chosen(3);
        assert_eq!(cards.step(&[], 1), Some(key(1)));
        assert_eq!(cards.step(&[], 1), Some(key(2)));
        assert_eq!(cards.step(&[], 1), Some(key(0)));
        assert_eq!(cards.step(&[], -1), Some(key(2)));
        assert_eq!(held(shared(&cards)), keys(3));
    }

    #[test]
    fn step_counts_from_the_same_section_after_one_above_it_is_dropped() {
        let mut cards = chosen(3);
        assert_eq!(cards.step(&[], 1), Some(key(1)));
        cards.drop_key(&key(0));
        assert_eq!(cards.step(&[], 1), Some(key(2)));
    }

    #[test]
    fn step_counts_from_the_section_in_view() {
        let mut cards = chosen(6);
        cards.set_current(&key(4));
        assert_eq!(cards.step(&[], 1), Some(key(5)));
        cards.set_current(&key(2));
        cards.set_current(&key(30));
        assert_eq!(cards.step(&[], -1), Some(key(1)), "a key not on the card is ignored");
    }

    #[test]
    fn a_dropped_current_section_hands_over_to_the_next_one() {
        let mut cards = chosen(5);
        cards.set_current(&key(1));
        cards.retain(|k| *k != key(1) && *k != key(2));
        // Now on key 3.
        assert_eq!(cards.step(&[], 1), Some(key(4)));
    }

    #[test]
    fn a_current_section_pulled_out_from_the_end_hands_over_to_the_previous_one() {
        let mut cards = chosen(4);
        cards.set_current(&key(3));
        cards.pull_out(&key(3), None).expect("pull out");
        // Now on key 2.
        assert_eq!(cards.step(&[], -1), Some(key(1)));
    }

    #[test]
    fn step_without_a_choice_or_outside_the_files_does_nothing() {
        let mut cards = Cards::new();
        assert_eq!(cards.step(&keys(3), 1), None);
        cards.choose_only(key(9));
        assert_eq!(cards.step(&keys(3), 1), None);
        assert_eq!(held(shared(&cards)), vec![key(9)]);
    }

    // Pulled-out cards.

    #[test]
    fn a_pulled_out_card_takes_its_file_and_the_columns_of_the_shared_one() {
        let mut cards = chosen(3);
        let id = shared_id(&cards);
        let card = cards.get_mut(id).expect("card");
        card.two = true;
        card.split = 30.0;
        let out = cards.pull_out(&key(1), None).expect("pull out");
        let card = cards.get(out).expect("card");
        assert_eq!((held(card), card.two, card.split, card.moved), (vec![key(1)], true, 30.0, false));
        assert_eq!(held(shared(&cards)), vec![key(0), key(2)]);
        assert_eq!(cards.holds(&key(1)), Some(out));
        // Already out: the same card again.
        assert_eq!(cards.pull_out(&key(1), None), Ok(out));
        assert_eq!(cards.all().count(), 2);
    }

    #[test]
    fn a_card_dragged_out_stands_where_it_was_dropped_and_place_leaves_it() {
        let mut cards = chosen(2);
        let out = cards.pull_out(&key(1), Some(Point::new(30.0, 40.0))).expect("pull out");
        cards.place(500.0, 100.0, VIEW);
        let card = cards.get(out).expect("card");
        assert!(card.moved);
        assert_eq!(card.rect().position(), Point::new(30.0, 40.0));
    }

    #[test]
    fn the_last_section_cannot_be_pulled_out() {
        let mut cards = chosen(1);
        assert_eq!(cards.pull_out(&key(0), None), Err(PullError::LastSection));
        assert_eq!(cards.pull_out(&key(5), None), Err(PullError::LastSection));
        assert_eq!(cards.all().count(), 1);
        assert_eq!(held(shared(&cards)), keys(1));
    }

    #[test]
    fn a_fourth_pull_out_is_too_many_and_changes_nothing() {
        let mut cards = chosen(6);
        for n in 1..4 {
            cards.pull_out(&key(n), None).expect("pull out");
        }
        cards.place(500.0, 100.0, VIEW);
        cards.fill(shared_id(&cards), VIEW);
        let before: Vec<Card> = cards.all().cloned().collect();
        assert_eq!(cards.pull_out(&key(4), None), Err(PullError::TooMany));
        assert_eq!(cards.all().cloned().collect::<Vec<_>>(), before);
    }

    #[test]
    fn put_back_returns_the_file_to_the_shared_card() {
        let mut cards = chosen(3);
        let out = cards.pull_out(&key(0), None).expect("pull out");
        cards.put_back(out);
        assert_eq!(cards.all().count(), 1);
        assert_eq!(held(shared(&cards)), vec![key(1), key(2), key(0)]);
        cards.put_back(shared_id(&cards));
        assert_eq!(held(shared(&cards)).len(), 3);
    }

    #[test]
    fn closing_a_card_drops_its_files_from_the_choice() {
        let mut cards = chosen(3);
        let out = cards.pull_out(&key(1), None).expect("pull out");
        cards.close(out);
        assert_eq!(cards.chosen().cloned().collect::<Vec<_>>(), vec![key(0), key(2)]);
        cards.close(shared_id(&cards));
        assert_eq!(cards.all().count(), 0);
    }

    #[test]
    fn closing_the_shared_card_promotes_the_first_pulled_out_card_to_its_place() {
        let mut cards = chosen(3);
        let at = shared(&cards).target().position();
        let first = cards.pull_out(&key(1), Some(Point::new(9.0, 9.0))).expect("pull out");
        let second = cards.pull_out(&key(2), None).expect("pull out");
        cards.close(shared_id(&cards));
        let card = shared(&cards);
        assert_eq!((card.id, card.moved), (first, false));
        assert_eq!(card.target().position(), at);
        assert_eq!(card.target().width, 410.0);
        assert_eq!(pulled(&cards).iter().map(|c| c.id).collect::<Vec<_>>(), vec![second]);
    }

    #[test]
    fn dropping_or_losing_the_last_file_of_the_shared_card_promotes_too() {
        let mut cards = chosen(2);
        let out = cards.pull_out(&key(1), None).expect("pull out");
        cards.drop_key(&key(0));
        assert_eq!(shared_id(&cards), out);

        let mut cards = chosen(2);
        let out = cards.pull_out(&key(1), None).expect("pull out");
        cards.retain(|k| *k == key(1));
        assert_eq!(shared_id(&cards), out);
        assert_eq!(cards.all().count(), 1);
    }

    #[test]
    fn retain_keeps_the_cards_of_files_that_are_still_there() {
        let mut cards = chosen(4);
        let gone = cards.pull_out(&key(1), None).expect("pull out");
        let kept = cards.pull_out(&key(2), None).expect("pull out");
        cards.retain(|k| *k == key(2) || *k == key(3));
        assert_eq!(cards.get(gone), None);
        assert_eq!(held(cards.get(kept).expect("card")), vec![key(2)]);
        assert_eq!(held(shared(&cards)), vec![key(3)]);
    }

    #[test]
    fn a_pulled_out_card_opens_right_of_the_shared_one() {
        let mut cards = chosen(3);
        let first = cards.pull_out(&key(1), None).expect("pull out");
        let second = cards.pull_out(&key(2), None).expect("pull out");
        cards.place(500.0, 100.0, VIEW);
        cards.snap();
        let base = shared(&cards).rect();
        let (a, b) = (cards.get(first).expect("card").rect(), cards.get(second).expect("card").rect());
        assert_eq!(a.position(), Point::new(base.x + base.width + 36.0, base.y));
        assert_eq!(b.position(), Point::new(a.x, a.y + a.height + 26.0));
    }

    #[test]
    fn it_opens_below_when_side_by_side_would_need_a_zoom_under_80_percent() {
        // 410 + 36 + 360 = 806 world px fit at 80% from 44 + 644.8 px of map on.
        for (width, below) in [(690.0, false), (688.0, true)] {
            let mut cards = chosen(2);
            let out = cards.pull_out(&key(1), None).expect("pull out");
            cards.place(500.0, 100.0, Size::new(width, 900.0));
            let base = shared(&cards).target();
            let at = cards.get(out).expect("card").target().position();
            let expected = if below {
                Point::new(base.x, base.y + base.height + 26.0)
            } else {
                Point::new(base.x + base.width + 36.0, base.y)
            };
            assert_eq!(at, expected, "map {width} wide");
        }
    }

    // Text size and frame size.

    #[test]
    fn text_size_steps_between_10_and_20_from_12() {
        let mut cards = Cards::new();
        assert_eq!(cards.text_px(), 12.0);
        assert!(cards.smaller());
        assert_eq!(cards.text_px(), 10.0);
        assert!(!cards.smaller());
        for px in [12.0, 14.0, 16.0, 20.0] {
            assert!(cards.larger());
            assert_eq!(cards.text_px(), px);
        }
        assert!(!cards.larger());
    }

    #[test]
    fn automatic_width_follows_columns_and_text_up_to_860() {
        for (px, one, pulled_one, two) in [
            (10.0, 410.0, 360.0, 600.0),
            (12.0, 410.0, 360.0, 600.0),
            (16.0, 410.0 * (0.85 * 16.0 / 12.0 + 0.15), 360.0 * (0.85 * 16.0 / 12.0 + 0.15), 600.0 * (0.85 * 16.0 / 12.0 + 0.15)),
            (20.0, 410.0 * (0.85 * 20.0 / 12.0 + 0.15), 360.0 * (0.85 * 20.0 / 12.0 + 0.15), 860.0),
        ] {
            let mut cards = chosen(2);
            let out = cards.pull_out(&key(1), None).expect("pull out");
            // Five sizes, so four steps reach any of them.
            for _ in 0..4 {
                if cards.text_px() > px {
                    cards.smaller();
                } else if cards.text_px() < px {
                    cards.larger();
                }
            }
            assert_eq!(cards.text_px(), px);
            let id = shared_id(&cards);
            assert!((size(&cards, id).0 - one).abs() < 0.01, "shared at {px}: {}", size(&cards, id).0);
            assert!((size(&cards, out).0 - pulled_one).abs() < 0.01, "pulled at {px}");
            cards.get_mut(id).expect("card").two = true;
            cards.get_mut(out).expect("card").two = true;
            assert!((size(&cards, id).0 - two).abs() < 0.01, "two at {px}");
            assert!((size(&cards, out).0 - two).abs() < 0.01, "two pulled at {px}");
        }
    }

    #[test]
    fn a_card_opened_after_the_text_grew_has_the_wider_width() {
        let mut cards = Cards::new();
        cards.larger();
        cards.choose_only(key(0));
        let width = shared(&cards).rect().width;
        assert!((width - 410.0 * (0.85 * 14.0 / 12.0 + 0.15)).abs() < 0.01, "{width}");
    }

    #[test]
    fn height_follows_the_content_up_to_400_and_290() {
        let mut cards = chosen(2);
        let out = cards.pull_out(&key(1), None).expect("pull out");
        let id = shared_id(&cards);
        assert_eq!((size(&cards, id).1, size(&cards, out).1), (400.0, 290.0));
        cards.set_content_height(id, 123.0);
        cards.set_content_height(out, 9000.0);
        assert_eq!((size(&cards, id).1, size(&cards, out).1), (123.0, 290.0));
        cards.set_content_height(id, f32::NAN);
        assert_eq!(size(&cards, id).1, 123.0);
    }

    #[test]
    fn the_first_content_height_is_shown_at_once_and_later_ones_animate() {
        let mut cards = chosen(1);
        let id = shared_id(&cards);
        cards.set_content_height(id, 120.0);
        assert_eq!(shared(&cards).rect().height, 120.0);
        assert!(!cards.tick(1.0 / 60.0));
        cards.set_content_height(id, 300.0);
        assert!(cards.tick(1.0 / 60.0));
        let shown = shared(&cards).rect().height;
        assert!(shown > 120.0 && shown < 300.0, "{shown}");
    }

    #[test]
    fn dragging_an_edge_follows_the_pointer_and_is_clamped() {
        let mut cards = chosen(1);
        let id = shared_id(&cards);
        let at = shared(&cards).rect();
        let to = |dx: f32, dy: f32| Point::new(at.x + dx, at.y + dy);

        cards.drag_edge(id, Edge::Right, to(500.0, 50.0), MAP);
        assert_eq!(size(&cards, id), (500.0, 400.0));
        assert_eq!(shared(&cards).rect().width, 500.0, "no spring behind the pointer");
        cards.drag_edge(id, Edge::Bottom, to(700.0, 200.0), MAP);
        assert_eq!(size(&cards, id), (500.0, 200.0));
        cards.drag_edge(id, Edge::Corner, to(10.0, -10.0), MAP);
        assert_eq!(size(&cards, id), (320.0, 150.0));
        cards.drag_edge(id, Edge::Corner, to(9000.0, 9000.0), MAP);
        assert_eq!(size(&cards, id), (1600.0, 1200.0));

        let map = Rectangle { x: 0.0, y: 0.0, width: at.x + 450.0, height: at.y + 250.0 };
        cards.drag_edge(id, Edge::Corner, to(9000.0, 9000.0), map);
        assert_eq!(size(&cards, id), (450.0, 250.0));
        let tiny = Rectangle { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };
        cards.drag_edge(id, Edge::Corner, to(9000.0, 9000.0), tiny);
        assert_eq!(size(&cards, id), (320.0, 150.0));
        cards.drag_edge(id, Edge::Corner, Point::new(f32::NAN, f32::NAN), MAP);
        assert_eq!(size(&cards, id), (320.0, 150.0));
    }

    #[test]
    fn a_hand_set_size_survives_text_column_and_content_changes_until_auto_size() {
        let mut cards = chosen(1);
        let id = shared_id(&cards);
        let at = shared(&cards).rect();
        cards.drag_edge(id, Edge::Corner, Point::new(at.x + 500.0, at.y + 300.0), MAP);
        cards.larger();
        cards.get_mut(id).expect("card").two = true;
        cards.set_content_height(id, 100.0);
        assert_eq!(size(&cards, id), (500.0, 300.0));
        cards.auto_size(id);
        let (width, height) = size(&cards, id);
        assert!((width - 600.0 * (0.85 * 14.0 / 12.0 + 0.15)).abs() < 0.01);
        assert_eq!(height, 100.0);
    }

    #[test]
    fn the_shared_card_keeps_its_hand_set_size_after_it_closes_and_reopens() {
        let mut cards = chosen(2);
        let id = shared_id(&cards);
        let at = shared(&cards).rect();
        cards.drag_edge(id, Edge::Corner, Point::new(at.x + 500.0, at.y + 300.0), MAP);
        cards.close(id);
        cards.choose_only(key(5));
        assert_eq!(size(&cards, shared_id(&cards)), (500.0, 300.0));
        assert_eq!(shared(&cards).rect().width, 500.0);
        cards.auto_size(shared_id(&cards));
        cards.close(shared_id(&cards));
        cards.choose_only(key(6));
        assert_eq!(size(&cards, shared_id(&cards)), (410.0, 400.0));
    }

    #[test]
    fn a_pulled_out_card_forgets_its_hand_set_size_when_it_closes() {
        let mut cards = chosen(2);
        let out = cards.pull_out(&key(1), Some(Point::new(0.0, 0.0))).expect("pull out");
        cards.drag_edge(out, Edge::Corner, Point::new(500.0, 300.0), MAP);
        assert_eq!(size(&cards, out), (500.0, 300.0));
        cards.put_back(out);
        let again = cards.pull_out(&key(1), None).expect("pull out");
        assert_eq!(size(&cards, again), (360.0, 290.0));
        assert_eq!(size(&cards, shared_id(&cards)), (410.0, 400.0));
    }

    #[test]
    fn a_promoted_card_keeps_its_own_hand_set_size() {
        let mut cards = chosen(2);
        let id = shared_id(&cards);
        let at = shared(&cards).rect();
        cards.drag_edge(id, Edge::Corner, Point::new(at.x + 700.0, at.y + 300.0), MAP);
        let out = cards.pull_out(&key(1), Some(Point::new(0.0, 0.0))).expect("pull out");
        cards.drag_edge(out, Edge::Corner, Point::new(500.0, 250.0), MAP);
        cards.close(id);
        assert_eq!(size(&cards, out), (500.0, 250.0));
        // It is the shared card now, so this is the size that is remembered.
        cards.close(out);
        cards.choose_only(key(3));
        assert_eq!(size(&cards, shared_id(&cards)), (500.0, 250.0));
    }

    #[test]
    fn a_promoted_card_without_a_hand_set_size_takes_the_shared_ones() {
        let mut cards = chosen(2);
        let id = shared_id(&cards);
        let at = shared(&cards).rect();
        cards.drag_edge(id, Edge::Corner, Point::new(at.x + 700.0, at.y + 300.0), MAP);
        let out = cards.pull_out(&key(1), None).expect("pull out");
        cards.close(id);
        assert_eq!(size(&cards, out), (700.0, 300.0));
    }

    #[test]
    fn a_promoted_card_takes_only_the_parts_it_was_not_given() {
        let mut cards = chosen(2);
        let id = shared_id(&cards);
        let at = shared(&cards).rect();
        cards.drag_edge(id, Edge::Corner, Point::new(at.x + 700.0, at.y + 300.0), MAP);
        let out = cards.pull_out(&key(1), Some(Point::new(0.0, 0.0))).expect("pull out");
        cards.drag_edge(out, Edge::Bottom, Point::new(0.0, 250.0), MAP);
        cards.close(id);
        assert_eq!(size(&cards, out), (700.0, 250.0));
    }

    #[test]
    fn a_dragged_header_moves_a_pulled_out_card_but_not_the_shared_one() {
        let mut cards = chosen(2);
        let out = cards.pull_out(&key(1), None).expect("pull out");
        cards.get_mut(out).expect("card").drag_to(Point::new(70.0, 80.0));
        let card = cards.get(out).expect("card");
        assert!(card.moved);
        assert_eq!(card.rect().position(), Point::new(70.0, 80.0));
        let id = shared_id(&cards);
        let at = shared(&cards).rect();
        cards.get_mut(id).expect("card").drag_to(Point::new(70.0, 80.0));
        assert_eq!(shared(&cards).rect(), at);
    }

    // Filling the view.

    #[test]
    fn fill_is_the_view_less_10_px_a_side_and_unfill_gives_the_old_rectangle_back() {
        let mut cards = chosen(2);
        let id = shared_id(&cards);
        cards.set_content_height(id, 222.0);
        cards.snap();
        let old = shared(&cards).target();
        cards.fill(id, VIEW);
        assert_eq!(cards.filled(), Some(id));
        assert_eq!(size(&cards, id), (1580.0, 880.0));
        assert_eq!(shared(&cards).target().position(), old.position());
        // What the wider card reports, and dragging, leave the old frame alone.
        cards.set_content_height(id, 111.0);
        cards.drag_edge(id, Edge::Corner, Point::new(900.0, 900.0), MAP);
        cards.auto_size(id);
        cards.place(0.0, 0.0, VIEW);
        assert_eq!(size(&cards, id), (1580.0, 880.0));
        cards.unfill();
        assert_eq!(cards.filled(), None);
        assert_eq!(shared(&cards).target(), old);
    }

    #[test]
    fn filling_another_card_first_unfills() {
        let mut cards = chosen(2);
        let out = cards.pull_out(&key(1), None).expect("pull out");
        let id = shared_id(&cards);
        let old = shared(&cards).target();
        cards.fill(id, VIEW);
        cards.fill(out, VIEW);
        assert_eq!(cards.filled(), Some(out));
        assert_eq!(shared(&cards).target(), old);
    }

    #[test]
    fn pulling_out_and_putting_back_end_a_fill() {
        let mut cards = chosen(3);
        cards.fill(shared_id(&cards), VIEW);
        let out = cards.pull_out(&key(1), None).expect("pull out");
        assert_eq!(cards.filled(), None);
        cards.fill(shared_id(&cards), VIEW);
        cards.put_back(out);
        assert_eq!(cards.filled(), None);
    }

    #[test]
    fn a_filled_pulled_out_card_is_neither_placed_nor_dragged() {
        let mut cards = chosen(2);
        let out = cards.pull_out(&key(1), None).expect("pull out");
        cards.place(500.0, 100.0, VIEW);
        let old = cards.get(out).expect("card").target();
        cards.fill(out, VIEW);
        // A narrow map would put it below the shared card.
        cards.place(500.0, 100.0, Size::new(600.0, 900.0));
        cards.get_mut(out).expect("card").drag_to(Point::new(70.0, 80.0));
        cards.unfill();
        let card = cards.get(out).expect("card");
        assert_eq!((card.target(), card.moved), (old, false));
    }

    #[test]
    fn a_fill_ends_with_its_card_or_when_the_card_becomes_the_shared_one() {
        let mut cards = chosen(2);
        let out = cards.pull_out(&key(1), None).expect("pull out");
        cards.fill(out, VIEW);
        cards.close(out);
        assert_eq!(cards.filled(), None);

        let out = {
            cards.toggle(key(1));
            cards.pull_out(&key(1), None).expect("pull out")
        };
        cards.fill(out, VIEW);
        cards.drop_key(&key(0));
        assert_eq!((shared_id(&cards), cards.filled()), (out, None));
    }

    #[test]
    fn refit_follows_the_window_and_survives_any_view() {
        let mut cards = chosen(1);
        let id = shared_id(&cards);
        cards.refit(Size::new(100.0, 100.0));
        assert_eq!(size(&cards, id), (410.0, 400.0), "nothing filled");
        cards.fill(id, VIEW);
        cards.refit(Size::new(800.0, 600.0));
        assert_eq!(size(&cards, id), (780.0, 580.0));
        for view in [
            Size::new(19.0, 5.0),
            Size::ZERO,
            Size::new(-5.0, f32::NAN),
            Size::new(f32::INFINITY, 10.0),
        ] {
            cards.refit(view);
            cards.snap();
            let rect = shared(&cards).rect();
            assert_eq!((rect.width, rect.height), (0.0, 0.0), "{view:?}");
            assert!(rect.x.is_finite() && rect.y.is_finite());
        }
    }

    // Motion and safety.

    #[test]
    fn snap_equals_ticking_to_the_end() {
        let script = |cards: &mut Cards| {
            let out = cards.pull_out(&key(1), None).expect("pull out");
            cards.larger();
            cards.place(500.0, 100.0, VIEW);
            cards.set_content_height(out, 200.0);
        };
        let (mut ticked, mut snapped) = (chosen(3), chosen(3));
        script(&mut ticked);
        script(&mut snapped);
        assert!(ticked.tick(1.0 / 60.0), "moving");
        let mut frames = 0;
        while ticked.tick(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 600, "never at rest");
        }
        snapped.snap();
        let rects = |cards: &Cards| cards.all().map(Card::rect).collect::<Vec<_>>();
        assert_eq!(rects(&ticked), rects(&snapped));
        assert_eq!(rects(&ticked), ticked.all().map(Card::target).collect::<Vec<_>>());
        assert!(!snapped.tick(1.0 / 60.0));
    }

    #[test]
    fn a_thousand_random_calls_keep_the_rules() {
        let mut rng = fastrand::Rng::with_seed(6);
        let mut cards = Cards::new();
        let files = keys(30);
        for call in 0..1000 {
            let one = files[rng.usize(..files.len())].clone();
            let ids: Vec<CardId> = cards.all().map(|card| card.id).collect();
            let id = ids.get(rng.usize(..ids.len().max(1))).copied();
            match rng.usize(..17) {
                0 => cards.choose_only(one),
                1 | 2 => cards.toggle(one),
                3 => cards.toggle_all(&files[..rng.usize(..files.len())]),
                4 => {
                    cards.step(&files, rng.i32(-3..4));
                }
                5 | 6 => {
                    // A chosen file, so that pulling out really happens.
                    let chosen: Vec<Key> = cards.chosen().cloned().collect();
                    if !chosen.is_empty() {
                        let _ = cards.pull_out(&chosen[rng.usize(..chosen.len())], None);
                    }
                }
                7 => id.into_iter().for_each(|id| cards.put_back(id)),
                8 => id.into_iter().for_each(|id| cards.close(id)),
                9 => cards.drop_key(&one),
                10 => cards.retain(|k| *k != one),
                11 => cards.unfill(),
                12 => cards.refit(Size::new(rng.f32() * 2000.0, rng.f32() * 1000.0)),
                13 => {
                    let to = Point::new(rng.f32() * 3000.0, rng.f32() * 2000.0);
                    id.into_iter().for_each(|id| cards.drag_edge(id, Edge::Corner, to, MAP));
                }
                14 => {
                    if rng.bool() {
                        cards.larger();
                    } else {
                        cards.smaller();
                    }
                }
                15 => cards.set_current(&one),
                _ => {
                    id.into_iter().for_each(|id| cards.fill(id, VIEW));
                    cards.place(500.0, 100.0, VIEW);
                    cards.tick(0.02);
                }
            }
            let all: Vec<Key> = cards.chosen().cloned().collect();
            let unique: HashSet<&Key> = all.iter().collect();
            assert_eq!(unique.len(), all.len(), "call {call}: a key in two places");
            assert!(cards.all().all(|card| !card.sections.is_empty()), "call {call}: empty card");
            assert!(cards.all().count() <= 4, "call {call}");
            let filled = cards.all().filter(|card| card.frame.is_filled()).count();
            assert!(filled <= 1, "call {call}: two filled cards");
            let shared = cards.all().filter(|card| card.shared).count();
            assert_eq!(shared, usize::from(cards.all().count() > 0), "call {call}: one shared card");
        }
    }
}
