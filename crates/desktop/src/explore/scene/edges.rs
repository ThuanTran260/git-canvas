//! The edges between nodes, and the light that runs along them.

use std::cell::RefCell;
use std::collections::BTreeSet;

use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::Renderer as _;
use iced::widget::canvas::{self, Frame, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Vector};

use super::super::key::Key;
use super::super::state::PULSE_SECS;
use super::super::tree::Kind;
use super::{faded, Scene};
use crate::theme::explore;

/// A Bézier curve on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Curve(pub(super) [Point; 4]);

impl Curve {
    pub(super) fn at(&self, t: f32) -> Point {
        let [a, b, c, d] = self.0;
        let u = 1.0 - t;
        let mix = |p: f32, q: f32, r: f32, s: f32| {
            u * u * u * p + 3.0 * u * u * t * q + 3.0 * u * t * t * r + t * t * t * s
        };
        Point::new(mix(a.x, b.x, c.x, d.x), mix(a.y, b.y, c.y, d.y))
    }

    /// The curve never leaves the rectangle around its four points.
    pub(super) fn bounds(&self) -> Rectangle {
        let (mut low, mut high) = (self.0[0], self.0[0]);
        for point in &self.0[1..] {
            low = Point::new(low.x.min(point.x), low.y.min(point.y));
            high = Point::new(high.x.max(point.x), high.y.max(point.y));
        }
        Rectangle::new(low, Size::new(high.x - low.x, high.y - low.y))
    }

    pub(super) fn path(&self) -> Path {
        let [a, b, c, d] = self.0;
        Path::new(|builder| {
            builder.move_to(a);
            builder.bezier_curve_to(b, c, d);
        })
    }
}

/// The edges as drawn last, and what they were drawn for.
pub struct EdgeCache {
    geometry: canvas::Cache,
    of: RefCell<Option<EdgeStamp>>,
}

/// Edges look the same as long as all of this is the same. Time covers nodes that move and
/// lights that fade; it stands still while the map rests.
type EdgeStamp = (Point, f32, f32, u64, Option<Key>, BTreeSet<usize>);

impl EdgeCache {
    pub fn new() -> Self {
        Self { geometry: canvas::Cache::new(), of: RefCell::new(None) }
    }
}

impl Scene<'_> {
    /// Edges and the pulse of light. `origin` is the map's corner in the window.
    pub fn draw_edges(&self, renderer: &mut Renderer, origin: Vector) {
        let cache = &self.state.edges;
        let stamp = (
            self.state.camera.to_screen(Point::ORIGIN),
            self.scale,
            self.state.time(),
            self.tree.revision(),
            self.state.selected.clone(),
            self.paths.clone(),
        );
        if cache.of.borrow().as_ref() != Some(&stamp) {
            cache.geometry.clear();
            cache.of.replace(Some(stamp));
        }
        let edges = cache.geometry.draw(renderer, self.view.size(), |frame| {
            // The lit paths lie over the other edges.
            for on_path in [false, true] {
                self.edges(frame, on_path);
            }
            self.pulse(frame);
        });
        renderer.with_translation(origin, |renderer| renderer.draw_geometry(edges));
    }

    /// The edge that leads to a node.
    pub(super) fn curve(&self, at: usize) -> Option<Curve> {
        let above = self.tree.nodes()[at].parent?;
        let parent = self.nodes[above]?.rect;
        let child = self.nodes[at]?.rect;
        let end = Point::new(child.x, child.center_y());
        // What belongs to a pull request stands under it, so its edge comes down the side.
        let points = if self.tree.nodes()[above].kind == Kind::Pr {
            let start = Point::new(parent.x + 9.0, parent.y + parent.height);
            [start, Point::new(start.x, end.y), Point::new(start.x, end.y), end]
        } else {
            let start = Point::new(parent.x + parent.width, parent.center_y());
            let reach = (end.x - start.x) / 2.0;
            [
                start,
                Point::new(start.x + reach, start.y),
                Point::new(end.x - reach, end.y),
                end,
            ]
        };
        Some(Curve(points.map(|point| self.state.camera.to_screen(point))))
    }

    fn edges(&self, frame: &mut Frame, on_path: bool) {
        let thin = (1.4 * self.scale).clamp(0.8, 2.6);
        for at in 0..self.nodes.len() {
            if self.paths.contains(&at) != on_path {
                continue;
            }
            let Some(curve) = self.curve(at) else { continue };
            if !self.view.intersects(&curve.bounds().expand(thin + 1.0)) {
                continue;
            }
            let (colour, width) =
                if on_path { (explore::PATH, thin + 1.0) } else { (explore::EDGE, thin) };
            let stroke =
                Stroke::default().with_color(faded(colour, self.alpha(at))).with_width(width);
            frame.stroke(&curve.path(), stroke);
        }
    }

    /// A bright dot with a short tail that runs once from the root to the selection.
    fn pulse(&self, frame: &mut Frame) {
        let age = self.state.selection_age();
        let steps: Vec<Curve> = self.path.iter().filter_map(|&at| self.curve(at)).collect();
        if steps.is_empty() || !(0.0..PULSE_SECS).contains(&age) {
            return;
        }
        let head = age / PULSE_SECS * steps.len() as f32;
        for tail in (0..7).rev() {
            let at = head - tail as f32 * 0.07;
            if at < 0.0 {
                continue;
            }
            let step = (at as usize).min(steps.len() - 1);
            let point = steps[step].at((at - step as f32).min(1.0));
            let size = (6.0 - tail as f32 * 0.6) * self.scale.clamp(0.6, 1.4);
            let alpha = 1.0 - tail as f32 / 7.0;
            frame.fill(&Path::circle(point, size), faded(explore::PATH, 0.25 * alpha));
            frame.fill(&Path::circle(point, size * 0.5), faded(Color::WHITE, alpha));
        }
    }
}
