//! The lines that join the chosen files to their cards.

use std::cell::RefCell;
use std::collections::HashSet;

use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::Renderer as _;
use iced::widget::canvas::{self, Stroke};
use iced::{Point, Renderer, Vector};

use super::edges::Curve;
use super::Scene;
use crate::theme::explore;

/// A line keeps this far from the top and the bottom of its card, in world px.
const FROM_TOP: f32 = 18.0;
const FROM_BOTTOM: f32 = 16.0;
/// The least it runs on before it turns.
const REACH: f32 = 18.0;

/// The lines as drawn last. They look the same as long as their points and widths are.
pub struct LinkCache {
    geometry: canvas::Cache,
    of: RefCell<Vec<(Curve, f32)>>,
}

impl LinkCache {
    pub fn new() -> Self {
        Self { geometry: canvas::Cache::new(), of: RefCell::new(Vec::new()) }
    }
}

impl Scene<'_> {
    /// One line per card and node: from the file, or the closed node that hides it, to the card
    /// it is on. Those that cannot be seen are left out.
    fn link_curves(&self) -> Vec<(Curve, f32)> {
        let width = (1.4 * self.scale).clamp(0.8, 2.6) + 1.0;
        let mut drawn = HashSet::new();
        let mut curves = Vec::new();
        for card in self.state.cards.all() {
            let rect = card.rect();
            for section in &card.sections {
                let Some(at) = self.tree.shown_or_ancestor(&section.key) else { continue };
                if !drawn.insert((at, card.id)) {
                    continue;
                }
                let Some(node) = self.nodes[at] else { continue };
                let start = Point::new(node.rect.x + node.rect.width, node.rect.center_y());
                let low = rect.y + FROM_TOP;
                let high = (rect.y + rect.height - FROM_BOTTOM).max(low);
                let end = Point::new(rect.x, start.y.clamp(low, high));
                let reach = ((end.x - start.x) / 2.0).max(REACH);
                let points = [
                    start,
                    Point::new(start.x + reach, start.y),
                    Point::new(end.x - reach, end.y),
                    end,
                ];
                let curve = Curve(points.map(|point| self.state.camera.to_screen(point)));
                if self.view.intersects(&curve.bounds().expand(width)) {
                    curves.push((curve, width));
                }
            }
        }
        curves
    }

    /// Where each line starts and ends, in px from the map's corner.
    #[cfg(test)]
    pub fn links(&self) -> Vec<[Point; 2]> {
        self.link_curves().iter().map(|(Curve([from, _, _, to]), _)| [*from, *to]).collect()
    }

    /// `origin` is the map's corner in the window.
    pub fn draw_links(&self, renderer: &mut Renderer, origin: Vector) {
        let cache = &self.state.links;
        let curves = self.link_curves();
        if curves.is_empty() {
            return;
        }
        if *cache.of.borrow() != curves {
            cache.geometry.clear();
            cache.of.replace(curves);
        }
        let lines = cache.geometry.draw(renderer, self.view.size(), |frame| {
            for (curve, width) in cache.of.borrow().iter() {
                let stroke = Stroke::default().with_color(explore::PATH).with_width(*width);
                frame.stroke(&curve.path(), stroke);
            }
        });
        renderer.with_translation(origin, |renderer| renderer.draw_geometry(lines));
    }
}
