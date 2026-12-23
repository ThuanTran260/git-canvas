//! The cards as a part of the map: what events do to them, and the camera that goes along.

use std::time::Instant;

use iced::{mouse, Event, Point, Rectangle};

use super::super::camera::CameraState;
use super::super::card_input::{cancel, edge_interaction, handle, Outcome};
use super::super::card_zone::{hover, Zone};
use super::super::cards::CardId;
use super::super::key::Key;
use super::super::map::{Details, MapEvent};
use super::super::tree::Tree;
use super::{BeforeFill, MapState, CARD_MARGIN, FLY_MIN_SCALE};

/// What the cards did with an event.
#[derive(Debug, Default)]
pub struct Taken {
    /// The map must leave the event alone.
    pub captured: bool,
    /// Something is to be drawn again.
    pub redraw: bool,
    pub events: Vec<MapEvent>,
}

impl MapState {
    /// Gives the cards what `details` knows by now and lines them up. For after anything that
    /// may have changed the choice.
    pub fn sync_cards(&mut self, tree: &Tree, details: &dyn Details) {
        self.sync(tree);
        self.bodies.sync(&mut self.cards, &|key| details.section(key));
        self.synced = Some((details.stamp(), tree.revision()));
        self.place_cards(tree);
        self.busy = true;
        // The flight to a card could not know how large its text would make it.
        if self.aim.as_ref().is_some_and(|key| !self.is_loading(tree, key)) {
            if let Some(key) = self.aim.take() {
                self.fly_to_card(tree, &key);
            }
        }
    }

    /// [`Self::sync_cards`], if anything has changed since the last time.
    pub fn follow_details(&mut self, tree: &Tree, details: &dyn Details) {
        if self.synced != Some((details.stamp(), tree.revision())) {
            self.sync_cards(tree, details);
        }
    }

    /// Whether the card an item is on still waits for text.
    fn is_loading(&self, tree: &Tree, key: &Key) -> bool {
        let body = self.card_of(tree, key).and_then(|id| self.bodies.get(id));
        body.is_some_and(|body| body.slots.iter().any(|slot| slot.source.is_loading()))
    }

    /// Lets the cards have an event before the map. `at` is the pointer in screen px from the
    /// map's corner, also outside it during a drag.
    pub fn card_event(
        &mut self,
        tree: &Tree,
        details: &dyn Details,
        event: &Event,
        at: Option<Point>,
        now: Instant,
    ) -> Taken {
        let camera = self.camera.state();
        let (filled, shape) = (self.cards.filled(), self.shape());
        let outcome = handle(
            event,
            at,
            now,
            &mut self.cards,
            &mut self.bodies,
            &self.camera,
            self.view,
            &mut self.drag,
        );
        if outcome == Outcome::Ignored {
            return Taken::default();
        }
        if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_))) && filled.is_none() {
            // A press stops the map, or the card would slip away under the pointer.
            self.let_go();
            self.camera.stop();
        }
        let mut taken = Taken { captured: true, redraw: true, events: Vec::new() };
        if let (None, Some(card)) = (filled, self.cards.filled()) {
            self.begin_fill(camera, card);
        }
        let ended = filled.is_some() && self.cards.filled().is_none();
        if ended {
            self.end_fill();
        }
        match outcome {
            Outcome::Ignored | Outcome::Captured => taken.redraw = false,
            Outcome::Changed => {
                self.busy = true;
                self.place_cards(tree);
            }
            Outcome::Look(id) => {
                self.busy = true;
                self.place_cards(tree);
                // The end of a fill has its own way back to that card.
                if !(ended && filled == Some(id)) {
                    self.look_at_card(id);
                }
            }
            Outcome::Step(by) => {
                self.busy = true;
                self.step(tree, details, by);
                taken.events.push(MapEvent::Changed);
            }
            Outcome::Copy(key) => taken.events.push(MapEvent::Copy(key)),
            Outcome::Open(key) => {
                let known = self.bodies.url(&key).map(str::to_string);
                let url = known.or_else(|| tree.get(&key).map(|node| node.url.clone()));
                taken.events.extend(url.filter(|url| !url.is_empty()).map(MapEvent::OpenUrl));
            }
            Outcome::Retry(key) => taken.events.push(MapEvent::Retry(key)),
            Outcome::Notice(words) => taken.events.push(MapEvent::Notice(words)),
        }
        if self.shape() != shape && !taken.events.contains(&MapEvent::Changed) {
            taken.events.push(MapEvent::Changed);
        }
        taken
    }

    /// What else is on screen has to know of the cards: which is filled, how many there are and
    /// how much is chosen.
    fn shape(&self) -> (Option<CardId>, usize, usize) {
        (self.cards.filled(), self.cards.all().count(), self.cards.chosen().count())
    }

    /// Ends a drag of a card as if it had not begun; `false` when there is none.
    pub fn cancel_drag(&mut self) -> bool {
        let cancelled = cancel(&mut self.cards, &mut self.bodies, &mut self.drag);
        self.busy |= cancelled;
        cancelled
    }

    /// ↑ and ↓: another file of the commit on the same card, or another section of it.
    fn step(&mut self, tree: &Tree, details: &dyn Details, by: i32) {
        let commit = self.cards.chosen().next().and_then(Key::commit);
        let files = commit.map(|commit| tree.files(&commit)).unwrap_or_default();
        let Some(key) = self.cards.step(&files, by) else { return };
        if self.cards.chosen().count() > 1 {
            self.bodies.show(&mut self.cards, &key);
        } else {
            self.sync_cards(tree, details);
            self.select(key);
        }
    }

    /// `card` has just been filled, with the map at `camera` until then.
    pub(super) fn begin_fill(&mut self, camera: CameraState, card: CardId) {
        self.let_go();
        self.before_fill = Some(BeforeFill { camera, view: self.view, card });
    }

    /// The camera returns to where it was before a card was filled. From there it may miss the
    /// card in a map that has another size by now.
    pub(super) fn end_fill(&mut self) {
        let Some(before) = self.before_fill.take() else { return };
        self.busy = true;
        self.camera.restore(before.camera);
        if before.view != self.view {
            self.look_at_card(before.card);
        }
    }

    /// Brings a card into view, a filled one at 100%. The map stays where it is when all of the
    /// card is seen already.
    fn look_at_card(&mut self, id: CardId) {
        if self.cards.filled() == Some(id) {
            self.look_at_filled(id);
            return;
        }
        let Some(card) = self.cards.get(id) else { return };
        let (own, shared) = (card.target(), card.shared);
        let mut end = self.camera;
        end.jump();
        let on_screen = Rectangle::new(end.to_screen(own.position()), own.size() * end.scale());
        if on_screen.is_within(&Rectangle::with_size(self.view).expand(0.5)) {
            return;
        }
        let fits = |rect: Rectangle| {
            let room = rect.expand(CARD_MARGIN);
            (self.view.width / room.width).min(self.view.height / room.height)
        };
        // A pulled-out card is looked at beside the others, as long as they can be read.
        let all = self.cards.all().fold(own, |all, card| all.union(&card.target()));
        let rect = if !shared && fits(all) >= FLY_MIN_SCALE { all } else { own };
        let scale = fits(rect).min(end.scale()).max(FLY_MIN_SCALE);
        if fits(rect) > 0.0 {
            self.remember();
            self.camera.fly_to(rect.center(), self.middle(), scale);
        }
    }

    /// The card and what of it is at `at`, in screen px from the map's corner.
    pub fn card_at(&self, at: Point) -> Option<(CardId, Zone)> {
        hover(&self.cards, &self.bodies, &self.camera, self.view, at)
    }

    /// The pointer for what the cards hold, or for what of them is at `at`.
    pub fn card_interaction(&self, at: Option<Point>) -> Option<mouse::Interaction> {
        if let Some(held) = self.drag.interaction() {
            return Some(held);
        }
        let (id, zone) = self.card_at(at?)?;
        Some(match zone {
            Zone::Edge(edge) => edge_interaction(edge),
            Zone::Divider => mouse::Interaction::ResizingHorizontally,
            Zone::Header => match self.cards.get(id) {
                Some(card) if !card.shared && !card.frame.is_filled() => mouse::Interaction::Grab,
                _ => mouse::Interaction::Idle,
            },
            Zone::Body | Zone::Scrollbar => mouse::Interaction::Idle,
            _ => mouse::Interaction::Pointer,
        })
    }

    /// The whole patch or text of a chosen item, for the clipboard.
    pub fn copy_text(&self, key: &Key) -> Option<String> {
        self.bodies.copy_text(key)
    }
}
