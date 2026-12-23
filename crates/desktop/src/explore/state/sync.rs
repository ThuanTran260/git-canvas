//! How the map follows a change of the tree.

use std::collections::HashMap;

use iced::{Rectangle, Vector};

use super::super::cards::CardId;
use super::super::key::Key;
use super::super::layout;
use super::super::tree::{Branch, Tree};
use super::{Drawn, Entry, MapState, Spot, GROW_SECS, GROW_STAGGER, GROW_STEPS};

/// A node as it was before a change of the tree.
struct Place {
    target: Option<Rectangle>,
    drawn: Option<Drawn>,
    lit: f32,
}

impl MapState {
    /// Follows a change of the tree: nodes that were there slide to their new places, new ones
    /// grow out of their parents. The camera moves only for a branch the person has just
    /// opened. Chosen files that are not in the tree stay chosen until [`Self::prune`].
    pub fn sync(&mut self, tree: &Tree) {
        if self.revision == tree.revision() && self.spots.len() == tree.nodes().len() {
            return;
        }
        let new = layout::layout(tree);
        let old = self.places();
        // Adding a node above moves all below it. What is held stays put on screen: the world
        // is renumbered under the camera by `shift`.
        let held = self.follow.as_ref().and_then(|follow| {
            let to = new[tree.find(&follow.hold)?]?;
            Some(to.position() - old.get(&follow.hold)?.drawn?.rect.position())
        });
        let shift = held.unwrap_or(Vector::ZERO);
        self.camera_shift(shift);

        let mut spots: Vec<Spot> = Vec::with_capacity(new.len());
        let mut lit = Vec::with_capacity(new.len());
        // How many new nodes a parent has so far, and how many new levels are above a node.
        let mut born = vec![0_usize; new.len()];
        let mut depth = vec![0_usize; new.len()];
        for (at, node) in tree.nodes().iter().enumerate() {
            let before = old.get(&node.key);
            let (entry, wait) = match before.and_then(|place| place.drawn).zip(new[at]) {
                Some((drawn, to)) => {
                    let by = drawn.rect.position() + shift - to.position();
                    (Entry::Slide { by, alpha: drawn.alpha }, 0)
                }
                None => {
                    let rank = node.parent.map_or(0, |parent| {
                        if spots[parent].entry == Entry::Grow {
                            depth[at] = depth[parent] + 1;
                        }
                        born[parent] += usize::from(new[at].is_some());
                        born[parent].saturating_sub(1)
                    });
                    (Entry::Grow, (rank + depth[at]).min(GROW_STEPS))
                }
            };
            let start = self.time + wait as f32 * GROW_STAGGER;
            if new[at].is_some() && entry != (Entry::Slide { by: Vector::ZERO, alpha: 1.0 }) {
                self.ends = self.ends.max(start + GROW_SECS);
            }
            lit.push(before.map(|place| place.lit));
            spots.push(Spot { key: node.key.clone(), parent: node.parent, entry, start });
        }

        self.move_cards(tree, &old, &new, shift);
        self.spots = spots;
        self.layout = new;
        self.revision = tree.revision();
        self.lit = lit
            .into_iter()
            .zip(self.lighting(tree))
            .map(|(before, goal)| before.unwrap_or(goal))
            .collect();
        self.busy = true;
        self.choose_awaited(tree);
        self.place_cards(tree);
        self.follow_branch(tree);
    }

    fn choose_awaited(&mut self, tree: &Tree) {
        for key in std::mem::take(&mut self.awaited) {
            let Some(node) = tree.get(&key) else { continue };
            match node.branch {
                Branch::NotLoaded | Branch::Loading => self.awaited.push(key),
                Branch::Loaded => {
                    let files = tree.files(&key);
                    let first = self.cards.all().next().is_none();
                    if files.iter().any(|file| self.cards.holds(file).is_none()) {
                        self.cards.toggle_all(&files);
                        self.place_cards(tree);
                        if first {
                            self.aim_at(tree, &key);
                        }
                    }
                }
                Branch::Failed(_) | Branch::Empty => {}
            }
        }
    }

    /// After a change of the tree: brings the children of a branch just opened into view, and
    /// lets go of it once it is loaded.
    fn follow_branch(&mut self, tree: &Tree) {
        let Some(follow) = self.follow.take() else { return };
        let Some(node) = tree.get(&follow.branch) else { return };
        if follow.fly && node.open {
            self.fly_to_family(tree, &follow.branch);
        }
        if matches!(node.branch, Branch::NotLoaded | Branch::Loading) {
            self.follow = Some(follow);
        }
    }

    /// The nodes of the last tree by key.
    fn places(&self) -> HashMap<Key, Place> {
        let drawn = self.drawn();
        self.spots
            .iter()
            .enumerate()
            .map(|(at, spot)| {
                let place = Place { target: self.layout[at], drawn: drawn[at], lit: self.lit[at] };
                (spot.key.clone(), place)
            })
            .collect()
    }

    /// Renumbers the world by `shift` without a change on screen.
    fn camera_shift(&mut self, shift: Vector) {
        if shift != Vector::ZERO {
            self.camera.shift(shift);
            for (spring, by) in [(&mut self.light.0, shift.x), (&mut self.light.1, shift.y)] {
                spring.value += by;
                spring.target += by;
            }
        }
    }

    /// Cards go along with their first file, or with what is left of its branch.
    fn move_cards(
        &mut self,
        tree: &Tree,
        old: &HashMap<Key, Place>,
        new: &[Option<Rectangle>],
        shift: Vector,
    ) {
        let moved = |key: &Key| {
            tree.path(key).iter().rev().find_map(|&at| {
                let from = old.get(&tree.nodes()[at].key)?.target?;
                Some(new[at]?.position() - from.position())
            })
        };
        let ids: Vec<CardId> = self.cards.all().map(|card| card.id).collect();
        for id in ids {
            let Some(card) = self.cards.get_mut(id) else { continue };
            let Some(first) = card.sections.first().map(|section| section.key.clone()) else {
                continue;
            };
            let by = moved(&first)
                .or_else(|| moved(&first.commit()?))
                .or_else(|| moved(&Key::Repo(first.repo()?.clone())))
                .unwrap_or(shift);
            if by == Vector::ZERO && shift == Vector::ZERO {
                continue;
            }
            let to = card.target().position() + by;
            // A filled card takes the camera along, so it neither moves on screen nor ends the
            // flight to it.
            let filled = card.frame.is_filled();
            card.frame.jump_to(card.rect().position() + if filled { by } else { shift });
            card.frame.move_to(to);
            if filled {
                self.camera.shift(by - shift);
                // The camera from before the fill finds the card where it was on screen.
                if let Some(before) = &mut self.before_fill {
                    before.camera.shift(by);
                }
            }
        }
    }
}
