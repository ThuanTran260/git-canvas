//! Where the map has been, for "Quay lại".

use iced::{Point, Rectangle, Vector};

use super::super::camera::CameraState;
use super::super::key::Key;
use super::super::tree::Tree;
use super::MapState;

/// Steps "Quay lại" can go.
const HISTORY: usize = 30;

/// A place "Quay lại" returns to.
#[derive(Debug, Clone)]
pub(super) struct Stop {
    camera: CameraState,
    selected: Option<Key>,
    /// The same view told from the node nearest to its middle, for when nodes have moved.
    near: Option<Near>,
}

#[derive(Debug, Clone)]
struct Near {
    key: Key,
    at: Point,
    /// From there to the middle of the view.
    middle: Vector,
    scale: f32,
}

impl MapState {
    pub fn can_go_back(&self) -> bool {
        !self.history.is_empty()
    }

    /// Takes note of where the camera is heading and what is selected.
    pub(super) fn remember(&mut self) {
        if self.view.width <= 0.0 {
            return;
        }
        let mut end = self.camera;
        end.jump();
        let middle = end.to_world(self.middle());
        let distance = |rect: &Rectangle| rect.center().distance(middle);
        let near = self
            .spots
            .iter()
            .zip(&self.layout)
            .filter_map(|(spot, rect)| Some((spot, (*rect)?)))
            .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
            .map(|(spot, rect)| Near {
                key: spot.key.clone(),
                at: rect.position(),
                middle: middle - rect.position(),
                scale: end.scale(),
            });
        let stop = Stop { camera: self.camera.state(), selected: self.selected.clone(), near };
        if self.history.last().is_some_and(|last| self.is_here(last)) {
            return;
        }
        if self.history.len() >= HISTORY {
            self.history.remove(0);
        }
        self.history.push(stop);
    }

    fn is_here(&self, stop: &Stop) -> bool {
        stop.camera == self.camera.state() && stop.selected == self.selected
    }

    /// Flies to the last place that is not the one the map is at.
    pub(super) fn back(&mut self, tree: &Tree) {
        while let Some(stop) = self.history.pop() {
            if self.is_here(&stop) {
                continue;
            }
            self.follow = None;
            let moved = stop.near.as_ref().and_then(|near| {
                let now = self.layout[tree.shown_or_ancestor(&near.key)?]?.position();
                (now != near.at).then_some((now + near.middle, near.scale))
            });
            match moved {
                Some((world, scale)) => self.camera.fly_to(world, self.middle(), scale),
                None => self.camera.restore(stop.camera),
            }
            match stop.selected.filter(|key| tree.find(key).is_some()) {
                Some(key) => self.select(key),
                None => self.selected = None,
            }
            return;
        }
    }
}
