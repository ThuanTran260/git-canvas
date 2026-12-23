//! One frame of the map: nodes, edges, repo names and effects, and what is under the pointer.
//!
//! Drawing and hit-testing read the same [`Scene`], so a node is pressed where it is seen.

mod edges;
mod links;

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use git_canvas_core::browse::Ci;
use iced::advanced::{renderer, Renderer as _};
use iced::{Border, Color, Font, Point, Rectangle, Renderer, Shadow, Size, Vector};

use super::key::Key;
use super::shaped::{text_id, Cut, LINE_HEIGHT};
use super::state::{Drawn, MapState, RING_SECS};
use super::tree::{Kind, Node, Tree};
pub use edges::EdgeCache;
pub use links::LinkCache;

use crate::theme::{explore, role, MONO_FONT, UI_FONT, UI_FONT_MEDIUM, UI_FONT_SEMIBOLD};

/// Space inside a node left and right of its text, world px.
const PAD: f32 = 12.0;
const NODE_RADIUS: f32 = 10.0;
/// The box that adds a node to the choice, and the room it takes left of the text.
const BOX_SIZE: f32 = 16.0;
const BOX_LEFT: f32 = 9.0;
const BOX_ROOM: f32 = 32.0;
/// The CI dot at the right end of a commit, and its room.
const DOT_SIZE: f32 = 8.0;
const DOT_ROOM: f32 = 14.0;
/// Room of the lock left of the name of a private repository.
const LOCK_ROOM: f32 = 15.0;
const DETAIL_SIZE: f32 = 11.0;
/// The second line is a little weaker than the title.
const DETAIL_ALPHA: f32 = 0.82;
/// Repo names are never smaller than this on screen.
const NAME_PX: f32 = 11.0;
/// The chip a name stands on when its node is too low, screen px.
const CHIP_HEIGHT: f32 = 20.0;
const CHIP_PAD: f32 = 7.0;
const CHIP_GAP: f32 = 5.0;
const CHIP_TEXT_ROOM: f32 = 200.0;
/// The scales over which titles and second lines fade in.
const TITLE_FADE: (f32, f32) = (0.40, 0.48);
const DETAIL_FADE: (f32, f32) = (0.82, 0.90);
/// Steps per octave in which a name held at `NAME_PX` is cut again.
const CUT_STEPS: f32 = 16.0;
/// How far the ring spreads, screen px.
const RING_SPREAD: f32 = 22.0;

/// Fill and rim of a node.
fn colours(node: &Node) -> (Color, Color) {
    match node.kind {
        Kind::Root => explore::KIND_ROOT,
        Kind::Repo => explore::KIND_REPO,
        Kind::Day => explore::KIND_DAY,
        Kind::Commit => explore::KIND_COMMIT,
        Kind::Pr => explore::KIND_PR,
        Kind::Comment => explore::KIND_COMMENT,
        Kind::File => explore::KIND_FILE,
        Kind::Helper if matches!(node.key, Key::Failed(_)) => {
            (explore::KIND_HELPER.0, role::DANGER)
        }
        Kind::Helper => explore::KIND_HELPER,
    }
}

fn ci_colour(ci: Ci) -> Color {
    match ci {
        Ci::None => role::TERTIARY_LABEL,
        Ci::Running => role::WARNING,
        Ci::Passed => role::SUCCESS,
        Ci::Failed => role::DANGER,
    }
}

/// Title size in world px, and its font.
fn title_style(kind: Kind) -> (f32, Font) {
    match kind {
        Kind::Root | Kind::Repo => (15.0, UI_FONT_SEMIBOLD),
        Kind::Day | Kind::Commit => (13.0, UI_FONT_MEDIUM),
        Kind::Pr | Kind::Comment | Kind::Helper => (12.5, UI_FONT),
        Kind::File => (12.0, MONO_FONT),
    }
}

fn detail_font(kind: Kind) -> Font {
    match kind {
        Kind::Commit | Kind::File => MONO_FONT,
        _ => UI_FONT,
    }
}

/// Whether a node has the box that adds it to the choice.
fn has_box(kind: Kind) -> bool {
    matches!(kind, Kind::Commit | Kind::Pr | Kind::Comment | Kind::File)
}

/// Where that box is on the node at `rect`, both in world px.
fn box_of(rect: Rectangle) -> Rectangle {
    let at = Point::new(rect.x + BOX_LEFT, rect.center_y() - BOX_SIZE / 2.0);
    Rectangle::new(at, Size::new(BOX_SIZE, BOX_SIZE))
}

/// What a closed node says it holds, for its "+n".
fn count(tree: &Tree, node: &Node) -> Option<usize> {
    if node.open {
        return None;
    }
    let real = |child: &&usize| tree.nodes()[**child].kind != Kind::Helper;
    Some(node.children.iter().filter(real).count()).filter(|&count| count > 0)
}

fn count_width(count: usize) -> f32 {
    16.0 + 7.0 * (count.max(1).ilog10() + 1) as f32
}

/// World px left of the text of `node`.
fn text_left(node: &Node) -> f32 {
    if has_box(node.kind) {
        BOX_ROOM
    } else if node.private {
        PAD + LOCK_ROOM
    } else {
        PAD
    }
}

/// World width left for the text of `node`.
fn text_room(tree: &Tree, node: &Node) -> f32 {
    let dot = if node.kind == Kind::Commit { DOT_ROOM } else { 0.0 };
    let count = count(tree, node).map_or(0.0, |count| count_width(count) + 6.0);
    node.kind.size().width - text_left(node) - PAD - dot - count
}

fn ramp(scale: f32, (from, to): (f32, f32)) -> f32 {
    ((scale - from) / (to - from)).clamp(0.0, 1.0)
}

fn faded(colour: Color, alpha: f32) -> Color {
    Color { a: colour.a * alpha, ..colour }
}

/// The fill of a dimmed node: darker, but never see-through.
fn dimmed(fill: Color, lit: f32) -> Color {
    let back = role::BACKDROP_BASE;
    let mix = |fill: f32, back: f32| back + (fill - back) * lit;
    Color { r: mix(fill.r, back.r), g: mix(fill.g, back.g), b: mix(fill.b, back.b), a: fill.a }
}

/// The name of a repository on a chip of its own, in px from the map's corner.
#[derive(Debug, Clone, Copy)]
struct Chip {
    node: usize,
    rect: Rectangle,
}

/// What is under a point of the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub node: usize,
    /// On the box of the node, not beside it.
    pub on_box: bool,
}

pub struct Scene<'a> {
    tree: &'a Tree,
    state: &'a MapState,
    nodes: Vec<Option<Drawn>>,
    scale: f32,
    /// The map itself, from its own corner.
    view: Rectangle,
    chosen: HashSet<&'a Key>,
    /// The selected node, or the closed one that hides it.
    selected: Option<usize>,
    /// The way from the root to the selection, and all ways to what is selected or chosen.
    path: Vec<usize>,
    paths: BTreeSet<usize>,
    chips: Vec<Chip>,
    hover: Option<Hit>,
}

impl<'a> Scene<'a> {
    /// The map as it is now; `pointer` is in px from its corner. The state must have seen the
    /// tree.
    pub fn new(tree: &'a Tree, state: &'a MapState, view: Size, pointer: Option<Point>) -> Self {
        let selected = state.selected.as_ref();
        let mut scene = Self {
            tree,
            state,
            nodes: state.drawn(),
            scale: state.camera.scale(),
            view: Rectangle::with_size(view),
            chosen: state.cards.chosen().collect(),
            selected: selected.and_then(|key| tree.shown_or_ancestor(key)),
            path: selected.map(|key| tree.path(key)).unwrap_or_default(),
            paths: state.paths(tree),
            chips: Vec::new(),
            hover: None,
        };
        scene.chips = scene.chips(None);
        scene.hover = pointer.and_then(|at| scene.hit(at));
        // A name that found no room is shown while the pointer is on its node.
        if let Some(hover) = scene.hover {
            let hidden = !scene.chips.iter().any(|chip| chip.node == hover.node);
            if hidden && !scene.chips.is_empty() && tree.nodes()[hover.node].kind == Kind::Repo {
                scene.chips = scene.chips(Some(hover.node));
            }
        }
        scene
    }

    pub fn hover(&self) -> Option<Hit> {
        self.hover
    }

    /// The topmost thing at `at`, in px from the map's corner. Parents lie over the children
    /// that come out of them.
    pub fn hit(&self, at: Point) -> Option<Hit> {
        if !self.view.contains(at) {
            return None;
        }
        if let Some(chip) = self.chips.iter().find(|chip| chip.rect.contains(at)) {
            return Some(Hit { node: chip.node, on_box: false });
        }
        let world = self.state.camera.to_world(at);
        let node = self
            .nodes
            .iter()
            .position(|node| node.is_some_and(|node| node.rect.contains(world)))?;
        let on_box = has_box(self.tree.nodes()[node].kind)
            && ramp(self.scale, TITLE_FADE) > 0.0
            && self.nodes[node].is_some_and(|node| box_of(node.rect).contains(world));
        Some(Hit { node, on_box })
    }

    /// The texts that can be read now, each with the place of its node on the map.
    pub fn labels(&self) -> Vec<(Rectangle, &'a str)> {
        let titles = ramp(self.scale, TITLE_FADE) > 0.0;
        let details = ramp(self.scale, DETAIL_FADE) > 0.0;
        let mut labels = Vec::new();
        for (at, node) in self.tree.nodes().iter().enumerate() {
            let Some(seen) = self.on_map(at).and_then(|rect| rect.intersection(&self.view)) else {
                continue;
            };
            if titles || (node.kind == Kind::Repo && self.names_fit_nodes()) {
                labels.push((seen, node.title.as_str()));
            }
            if details && !node.detail.is_empty() {
                labels.push((seen, node.detail.as_str()));
            }
        }
        for chip in &self.chips {
            if let Some(seen) = chip.rect.intersection(&self.view) {
                labels.push((seen, self.tree.nodes()[chip.node].title.as_str()));
            }
        }
        labels
    }

    pub fn draw_nodes(&self, renderer: &mut Renderer, origin: Vector) {
        // Parents last, so a child comes out from under its parent.
        for at in (0..self.nodes.len()).rev() {
            self.node(renderer, at, origin);
        }
        self.ring(renderer, origin);
    }

    /// The repo names that have left their nodes.
    pub fn draw_chips(&self, renderer: &mut Renderer, origin: Vector) {
        for chip in &self.chips {
            let node = &self.tree.nodes()[chip.node];
            let alpha = self.alpha(chip.node);
            let rect = chip.rect + origin;
            renderer.fill_quad(
                renderer::Quad {
                    bounds: rect,
                    border: Border {
                        color: faded(colours(node).1, 0.6 * alpha),
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    snap: false,
                    ..renderer::Quad::default()
                },
                faded(explore::CHIP, self.grown(chip.node)),
            );
            let texts = &self.state.texts;
            let (_, font) = title_style(Kind::Repo);
            let name = texts.fit(&node.title, font, NAME_PX, CHIP_TEXT_ROOM, Cut::End);
            let at = Point::new(
                rect.x + CHIP_PAD,
                rect.center_y() - NAME_PX * LINE_HEIGHT / 2.0,
            );
            let colour = faded(role::LABEL, alpha);
            let clip = self.view + origin;
            texts.draw(renderer, text_id(&name), &name, font, NAME_PX, at, colour, clip);
        }
    }

    /// How far a node has grown, `0.0..=1.0`.
    fn grown(&self, at: usize) -> f32 {
        self.nodes[at].map_or(0.0, |node| node.alpha)
    }

    /// How strongly what is on a node shows.
    fn alpha(&self, at: usize) -> f32 {
        self.grown(at) * self.state.lit()[at]
    }

    /// A world rectangle in px from the map's corner.
    fn on_screen(&self, rect: Rectangle) -> Rectangle {
        Rectangle::new(self.state.camera.to_screen(rect.position()), rect.size() * self.scale)
    }

    fn on_map(&self, at: usize) -> Option<Rectangle> {
        self.nodes[at].map(|node| self.on_screen(node.rect))
    }

    /// Whether a node of a repository is tall enough for its name.
    fn names_fit_nodes(&self) -> bool {
        Kind::Repo.size().height * self.scale >= NAME_PX * LINE_HEIGHT
    }

    /// The chips of the names, none over another: `first`, then the selected repository, the
    /// open ones and the rest, each from top to bottom.
    fn chips(&self, first: Option<usize>) -> Vec<Chip> {
        if self.names_fit_nodes() {
            return Vec::new();
        }
        let nodes = self.tree.nodes();
        let mut repos: Vec<usize> =
            nodes[0].children.iter().copied().filter(|&at| nodes[at].kind == Kind::Repo).collect();
        repos.sort_by_key(|&at| match at {
            _ if first == Some(at) => 0,
            _ if self.path.contains(&at) => 1,
            _ if nodes[at].open => 2,
            _ => 3,
        });
        let (_, font) = title_style(Kind::Repo);
        let mut chips: Vec<Chip> = Vec::new();
        for node in repos {
            let Some(rect) = self.on_map(node) else { continue };
            let place = |width: f32| {
                let at = Point::new(
                    rect.x + rect.width + CHIP_GAP,
                    rect.center_y() - CHIP_HEIGHT / 2.0,
                );
                Rectangle::new(at, Size::new(width, CHIP_HEIGHT))
            };
            // Measuring is only for those that may be seen.
            if !self.view.intersects(&place(CHIP_TEXT_ROOM + 2.0 * CHIP_PAD)) {
                continue;
            }
            let texts = &self.state.texts;
            let name = texts.fit(&nodes[node].title, font, NAME_PX, CHIP_TEXT_ROOM, Cut::End);
            let width = texts.width(text_id(&name), &name, font, NAME_PX);
            let rect = place(width + 2.0 * CHIP_PAD);
            let free = chips.iter().all(|other| !other.rect.expand(1.0).intersects(&rect));
            if free && self.view.intersects(&rect) {
                chips.push(Chip { node, rect });
            }
        }
        chips
    }

    /// One ring that spreads from the node just selected.
    fn ring(&self, renderer: &mut Renderer, origin: Vector) {
        let age = self.state.selection_age();
        if !(0.0..RING_SECS).contains(&age) {
            return;
        }
        let Some((at, rect)) = self.selected.and_then(|at| Some((at, self.on_map(at)?))) else {
            return;
        };
        let share = age / RING_SECS;
        let spread = share * RING_SPREAD;
        renderer.fill_quad(
            renderer::Quad {
                bounds: rect.expand(spread) + origin,
                border: Border {
                    color: faded(colours(&self.tree.nodes()[at]).1, 1.0 - share),
                    width: 2.0,
                    radius: (NODE_RADIUS * self.scale + spread).into(),
                },
                snap: false,
                ..renderer::Quad::default()
            },
            Color::TRANSPARENT,
        );
    }

    fn node(&self, renderer: &mut Renderer, at: usize, origin: Vector) {
        let Some(on_map) = self.on_map(at).filter(|rect| self.view.intersects(rect)) else {
            return;
        };
        let node = &self.tree.nodes()[at];
        let (fill, rim) = colours(node);
        let alpha = self.alpha(at);
        let rect = on_map + origin;
        let selected = self.selected == Some(at);
        let chosen = self.is_chosen(node);
        // Far out a full rim would hide the colour of the node.
        let thin = (rect.height * 0.12).min(1.0);
        renderer.fill_quad(
            renderer::Quad {
                bounds: rect,
                border: Border {
                    color: faded(if selected || chosen { Color::WHITE } else { rim }, alpha),
                    width: if selected { 1.6 * thin } else { thin },
                    radius: (NODE_RADIUS * self.scale).into(),
                },
                shadow: if selected {
                    Shadow {
                        color: faded(rim, 0.9 * alpha),
                        offset: Vector::ZERO,
                        blur_radius: 22.0 * self.scale.clamp(0.4, 1.4),
                    }
                } else {
                    Shadow::default()
                },
                snap: false,
            },
            faded(dimmed(fill, self.state.lit()[at]), self.grown(at)),
        );
        // A node that still grows lies under its parent's text: its own comes in late.
        let ink = alpha * self.grown(at);
        let Some(clip) = on_map.intersection(&self.view) else { return };
        self.texts(renderer, node, rect, clip + origin, ink);
        let shown = ink * ramp(self.scale, TITLE_FADE);
        if shown > 0.0 {
            self.marks(renderer, node, rect, clip + origin, shown);
            let hovered = self.hover.is_some_and(|hover| hover.node == at);
            let offered = hovered
                || (!self.chosen.is_empty() && matches!(node.kind, Kind::File | Kind::Commit));
            if has_box(node.kind) && (chosen || offered) {
                self.tick_box(renderer, rect, clip + origin, chosen, fill, shown);
            }
        }
    }

    /// Whether the node is on a card; a commit is when all its files are.
    fn is_chosen(&self, node: &Node) -> bool {
        if node.kind != Kind::Commit {
            return self.chosen.contains(&node.key);
        }
        let nodes = self.tree.nodes();
        let mut files =
            node.children.iter().map(|&at| &nodes[at]).filter(|child| child.kind == Kind::File);
        let mut any = false;
        files.all(|file| {
            any = true;
            self.chosen.contains(&file.key)
        }) && any
    }

    /// Title and second line.
    fn texts(&self, renderer: &mut Renderer, node: &Node, rect: Rectangle, clip: Rectangle, ink: f32) {
        let scale = self.scale;
        let texts = &self.state.texts;
        let is_repo = node.kind == Kind::Repo;
        let title_alpha = match is_repo {
            true => f32::from(u8::from(self.names_fit_nodes())),
            false => ramp(scale, TITLE_FADE),
        };
        if title_alpha * ink <= 0.0 {
            return;
        }
        let detail_alpha = if node.detail.is_empty() { 0.0 } else { ramp(scale, DETAIL_FADE) };
        let (size, font) = title_style(node.kind);
        let title_height = size * LINE_HEIGHT;
        let height = node.kind.size().height;
        // The title makes room as the second line comes in.
        let one = (height - title_height) / 2.0;
        let two = (height - title_height - DETAIL_SIZE * LINE_HEIGHT) / 2.0;
        let top = one + (two - one) * detail_alpha;
        let left = rect.x + text_left(node) * scale;
        let title = self.title(node);
        let (px, y) = if self.holds_name(node) {
            (NAME_PX, rect.center_y() - NAME_PX * LINE_HEIGHT / 2.0)
        } else {
            (size * scale, rect.y + top * scale)
        };
        let colour = faded(Color::WHITE, title_alpha * ink);
        texts.draw(renderer, text_id(&title), &title, font, px, Point::new(left, y), colour, clip);
        if detail_alpha > 0.0 {
            let font = detail_font(node.kind);
            let detail = self.detail(node);
            let at = Point::new(left, rect.y + (two + title_height) * scale);
            let colour = faded(Color::WHITE, DETAIL_ALPHA * detail_alpha * ink);
            let px = DETAIL_SIZE * scale;
            texts.draw(renderer, text_id(&detail), &detail, font, px, at, colour, clip);
        }
    }

    /// Whether the name keeps its size while the node shrinks.
    fn holds_name(&self, node: &Node) -> bool {
        node.kind == Kind::Repo && title_style(node.kind).0 * self.scale < NAME_PX
    }

    /// The title as it is drawn, cut to the node.
    fn title(&self, node: &Node) -> Arc<str> {
        let (size, font) = title_style(node.kind);
        let room = text_room(self.tree, node);
        let cut = if node.kind == Kind::File { Cut::Start } else { Cut::End };
        if self.holds_name(node) {
            // Cut again in small steps, to a room that is never wider than the node's.
            let step = ((self.scale.log2() * CUT_STEPS).floor() / CUT_STEPS).exp2();
            return self.state.texts.fit(&node.title, font, NAME_PX, room * step, cut);
        }
        self.state.texts.fit(&node.title, font, size, room, cut)
    }

    /// The second line as it is drawn, cut to the node.
    fn detail(&self, node: &Node) -> Arc<str> {
        let room = text_room(self.tree, node);
        self.state.texts.fit(&node.detail, detail_font(node.kind), DETAIL_SIZE, room, Cut::End)
    }

    /// The lines of a node that can be read now, as they are drawn.
    #[cfg(test)]
    pub fn drawn_words(&self, at: usize) -> Vec<String> {
        let node = &self.tree.nodes()[at];
        let shows = |fade| ramp(self.scale, fade) > 0.0;
        let title = shows(TITLE_FADE).then(|| self.title(node).to_string());
        let detail = shows(DETAIL_FADE).then(|| self.detail(node).to_string());
        title.into_iter().chain(detail).collect()
    }

    /// CI dot, "+n" and the lock of a private repository.
    fn marks(&self, renderer: &mut Renderer, node: &Node, rect: Rectangle, clip: Rectangle, shown: f32) {
        let scale = self.scale;
        let mut right = rect.x + rect.width - PAD * scale;
        let mut pill = |bounds: Rectangle, colour: Color, border: Border| {
            let quad = renderer::Quad { bounds, border, snap: false, ..renderer::Quad::default() };
            renderer.fill_quad(quad, colour);
        };
        let round = |radius: f32| Border { radius: (radius * scale).into(), ..Border::default() };
        if node.kind == Kind::Commit {
            let side = DOT_SIZE * scale;
            let at = Point::new(right - side, rect.center_y() - side / 2.0);
            let dot = Rectangle::new(at, Size::new(side, side));
            pill(dot, faded(ci_colour(node.ci), shown), round(DOT_SIZE / 2.0));
            right -= DOT_ROOM * scale;
        }
        if node.private {
            // A body with a shackle over it.
            let colour = faded(role::LABEL, shown);
            let left = rect.x + PAD * scale;
            let body = Rectangle::new(
                Point::new(left, rect.center_y() - 1.0 * scale),
                Size::new(9.0 * scale, 6.5 * scale),
            );
            let shackle = Rectangle::new(
                Point::new(left + 1.5 * scale, rect.center_y() - 5.5 * scale),
                Size::new(6.0 * scale, 7.0 * scale),
            );
            let line = Border { color: colour, width: 1.2 * scale, radius: (3.0 * scale).into() };
            pill(shackle, Color::TRANSPARENT, line);
            pill(body, colour, round(1.5));
        }
        if let Some(count) = count(self.tree, node) {
            let width = count_width(count) * scale;
            let bounds = Rectangle::new(
                Point::new(right - width, rect.center_y() - 9.0 * scale),
                Size::new(width, 18.0 * scale),
            );
            pill(bounds, faded(colours(node).1, 0.35 * shown), round(9.0));
            let label = format!("+{count}");
            let texts = &self.state.texts;
            let (id, px) = (text_id(&label), 10.0 * scale);
            let wide = texts.width(id, &label, UI_FONT_MEDIUM, px);
            let at = Point::new(
                bounds.center_x() - wide / 2.0,
                bounds.center_y() - px * LINE_HEIGHT / 2.0,
            );
            let colour = faded(Color::WHITE, shown);
            texts.draw(renderer, id, &label, UI_FONT_MEDIUM, px, at, colour, clip);
        }
    }

    fn tick_box(
        &self,
        renderer: &mut Renderer,
        node: Rectangle,
        clip: Rectangle,
        ticked: bool,
        ink: Color,
        shown: f32,
    ) {
        let scale = self.scale;
        let corner = Point::new(
            node.x + BOX_LEFT * scale,
            node.center_y() - BOX_SIZE / 2.0 * scale,
        );
        let bounds = Rectangle::new(corner, Size::new(BOX_SIZE, BOX_SIZE) * scale);
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border {
                    color: faded(Color::WHITE, if ticked { shown } else { 0.6 * shown }),
                    width: 1.5 * scale,
                    radius: (5.0 * scale).into(),
                },
                snap: false,
                ..renderer::Quad::default()
            },
            faded(Color::WHITE, if ticked { shown } else { 0.0 }),
        );
        if ticked {
            let texts = &self.state.texts;
            let (mark, px) = ("✓", 12.0 * scale);
            let id = text_id(mark);
            let wide = texts.width(id, mark, UI_FONT_SEMIBOLD, px);
            let at = Point::new(
                bounds.center_x() - wide / 2.0,
                bounds.center_y() - px * LINE_HEIGHT / 2.0,
            );
            texts.draw(renderer, id, mark, UI_FONT_SEMIBOLD, px, at, faded(ink, shown), clip);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explore::sample::sample;
    use crate::explore::state::Command;
    use crate::theme;

    const VIEW: Size = Size::new(1000.0, 700.0);

    /// A map of `tree` at rest.
    fn rested(tree: &Tree) -> MapState {
        theme::register_bundled_fonts_for_test();
        let mut state = MapState::new();
        state.sync(tree);
        state.set_view(VIEW);
        state.tick(tree, 0.0, true, false);
        state
    }

    fn zoom(state: &mut MapState, tree: &Tree, scale: f32) {
        let repo = tree.nodes()[0].children[0];
        let at = state.layout()[repo].expect("shown").center();
        state.camera.fly_to(at, Point::new(300.0, 300.0), scale);
        state.camera.jump();
    }

    #[test]
    fn edges_follow_nodes_that_move_while_the_camera_rests() {
        use iced::advanced::renderer::Headless as _;
        let mut tree = sample(60).0;
        let mut renderer = theme::test_renderer(13.0);
        let mut state = MapState::new();
        state.sync(&tree);
        state.set_view(VIEW);
        let mut shot = |state: &MapState, tree: &Tree| {
            renderer.reset(Rectangle::with_size(VIEW));
            Scene::new(tree, state, VIEW, None).draw_edges(&mut renderer, Vector::ZERO);
            theme::skia(&mut renderer).screenshot(Size::new(1000, 700), 1.0, Color::BLACK)
        };
        // Nodes grow, then slide as a branch closes; nothing is selected all the while.
        for closes in [false, true] {
            if closes {
                let repo = tree.nodes()[tree.nodes()[0].children[0]].key.clone();
                tree.set_open(&repo, false);
                state.sync(&tree);
            }
            for _ in 0..8 {
                state.tick(&tree, 0.05, false, false);
                let seen = shot(&state, &tree);
                state.edges = EdgeCache::new();
                let fresh = shot(&state, &tree);
                assert!(seen == fresh, "old edges, closes: {closes}");
            }
            assert!(shot(&state, &tree).iter().any(|&byte| byte != 0 && byte != 255));
        }
    }

    #[test]
    fn repo_names_stay_readable_and_never_overlap() {
        const { assert!(NAME_PX >= 11.0) };
        // Many closed repositories, so that the names compete for room.
        let mut tree = sample(600).0;
        let repos: Vec<Key> =
            tree.nodes()[0].children.iter().map(|&at| tree.nodes()[at].key.clone()).collect();
        for key in &repos[1..] {
            tree.set_open(key, false);
        }
        let mut state = rested(&tree);
        let mut scale: f32 = 0.03;
        let (mut hidden, mut on_nodes) = (false, false);
        while scale < 3.0 {
            zoom(&mut state, &tree, scale.max(0.08));
            if scale < 0.08 {
                state.command(&tree, Command::Fit);
                state.camera.jump();
            }
            let scene = Scene::new(&tree, &state, VIEW, None);
            for (i, chip) in scene.chips.iter().enumerate() {
                let node = scene.on_map(chip.node).expect("shown");
                assert!(chip.rect.x > node.x + node.width);
                for other in &scene.chips[..i] {
                    assert!(!chip.rect.intersects(&other.rect), "at {scale}");
                }
            }
            on_nodes |= scene.chips.is_empty() && scene.names_fit_nodes();
            let in_view = repos.iter().filter(|key| {
                let at = tree.find(key).expect("a repo");
                scene.on_map(at).is_some_and(|rect| rect.is_within(&scene.view))
            });
            if !scene.names_fit_nodes() {
                assert!(!scene.chips.is_empty(), "no name at {scale}");
                hidden |= scene.chips.len() < in_view.count();
            }
            scale *= 1.07;
        }
        assert!(hidden && on_nodes);
    }

    #[test]
    fn the_selected_and_open_repos_keep_their_names_and_hover_shows_a_hidden_one() {
        let mut tree = sample(600).0;
        let repos: Vec<Key> =
            tree.nodes()[0].children.iter().map(|&at| tree.nodes()[at].key.clone()).collect();
        for key in repos.iter().filter(|&key| *key != repos[4]) {
            tree.set_open(key, false);
        }
        let mut state = rested(&tree);
        zoom(&mut state, &tree, 0.1);
        state.selected = Some(repos[1].clone());
        let scene = Scene::new(&tree, &state, VIEW, None);
        let named = |scene: &Scene<'_>, key: &Key| {
            let at = tree.find(key).expect("a repo");
            scene.chips.iter().any(|chip| chip.node == at)
        };
        assert!(named(&scene, &repos[1]) && named(&scene, &repos[4]));
        let hidden = repos.iter().find(|key| !named(&scene, key)).expect("a hidden name");
        let node = scene.on_map(tree.find(hidden).expect("a repo")).expect("shown");
        let scene = Scene::new(&tree, &state, VIEW, Some(node.center()));
        assert!(named(&scene, hidden));
        // Pressing a name is pressing its repository, whatever lies under the chip.
        let chip = scene.chips[0];
        let hit = scene.hit(chip.rect.center()).expect("the chip");
        assert_eq!(hit, Hit { node: chip.node, on_box: false });
    }

    #[test]
    fn the_box_is_only_there_once_it_can_be_seen() {
        let tree = sample(60).0;
        let mut state = rested(&tree);
        let file = tree.nodes().iter().position(|node| node.kind == Kind::File).expect("a file");
        let rect = state.layout()[file].expect("shown");
        for (scale, wanted) in [(1.0, true), (0.3, false)] {
            state.camera.fly_to(rect.center(), Point::new(500.0, 350.0), scale);
            state.camera.jump();
            let scene = Scene::new(&tree, &state, VIEW, None);
            let at = state.camera.to_screen(box_of(rect).center());
            assert_eq!(scene.hit(at), Some(Hit { node: file, on_box: wanted }));
            assert!(!scene.hit(state.camera.to_screen(rect.center())).unwrap().on_box);
        }
    }

    #[test]
    fn a_closed_node_counts_what_it_holds_without_helpers() {
        let mut tree = sample(60).0;
        let commit = tree.nodes().iter().find(|node| node.kind == Kind::Commit).unwrap().key.clone();
        let held = tree.get(&commit).unwrap().children.len();
        tree.set_branch(&commit, crate::explore::tree::Branch::Failed("hỏng".into()));
        assert_eq!(count(&tree, tree.get(&commit).unwrap()), None, "open");
        tree.set_open(&commit, false);
        assert_eq!(count(&tree, tree.get(&commit).unwrap()), Some(held));
        for (count, digits) in [(1, 1.0), (9, 1.0), (10, 2.0), (120, 3.0)] {
            assert_eq!(count_width(count), 16.0 + 7.0 * digits);
        }
    }

    #[test]
    fn every_text_stays_inside_its_node() {
        let mut tree = sample(200).0;
        for key in tree.nodes().iter().map(|node| node.key.clone()).collect::<Vec<_>>() {
            if key != Key::Root {
                tree.set_open(&key, false);
            }
        }
        let state = rested(&tree);
        let mut cut = 0;
        for node in tree.nodes() {
            let (size, font) = title_style(node.kind);
            let room = text_room(&tree, node);
            assert!(room > 60.0, "{:?}: {room}", node.kind);
            assert!(text_left(node) + room <= node.kind.size().width - PAD);
            let title = state.texts.fit(&node.title, font, size, room, Cut::End);
            assert!(state.texts.width(text_id(&title), &title, font, size) <= room);
            cut += usize::from(*title != *node.title);
        }
        assert!(cut > 10, "{cut}");
    }

    #[test]
    fn text_on_nodes_and_chips_has_enough_contrast() {
        let channel = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let light = |c: Color| 0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b);
        let over = |top: Color, back: Color| Color {
            r: back.r + (top.r - back.r) * top.a,
            g: back.g + (top.g - back.g) * top.a,
            b: back.b + (top.b - back.b) * top.a,
            a: 1.0,
        };
        let ratio = |ink: Color, back: Color| {
            let (a, b) = (light(over(ink, back)) + 0.05, light(back) + 0.05);
            a.max(b) / a.min(b)
        };
        let fills = [
            explore::KIND_ROOT,
            explore::KIND_REPO,
            explore::KIND_DAY,
            explore::KIND_COMMIT,
            explore::KIND_PR,
            explore::KIND_COMMENT,
            explore::KIND_FILE,
            explore::KIND_HELPER,
        ];
        for (fill, rim) in fills {
            assert!(ratio(Color::WHITE, fill) >= 4.5, "title on {fill:?}");
            // The root has no second line and no count.
            if fill != explore::KIND_ROOT.0 {
                assert!(ratio(faded(Color::WHITE, DETAIL_ALPHA), fill) >= 4.5, "detail on {fill:?}");
                assert!(ratio(Color::WHITE, over(faded(rim, 0.35), fill)) >= 4.5, "count on {fill:?}");
            }
        }
        // A chip may lie over the brightest rim.
        for (_, rim) in fills {
            assert!(ratio(role::LABEL, over(explore::CHIP, rim)) >= 4.5, "chip over {rim:?}");
        }
    }

    #[test]
    fn comments_hang_under_their_pull_request_and_the_rest_to_the_right() {
        let tree = sample(200).0;
        let state = rested(&tree);
        let scene = Scene::new(&tree, &state, VIEW, None);
        assert!(scene.curve(0).is_none(), "nothing leads to the root");
        let mut under = 0;
        for (at, node) in tree.nodes().iter().enumerate().skip(1) {
            let curve = scene.curve(at).expect("shown");
            let parent = scene.on_map(node.parent.unwrap()).unwrap();
            let child = scene.on_map(at).unwrap();
            assert!((curve.at(1.0).x - child.x).abs() < 0.01);
            assert!((curve.at(1.0).y - child.center_y()).abs() < 0.01);
            if tree.nodes()[node.parent.unwrap()].kind == Kind::Pr {
                assert!((curve.at(0.0).y - parent.y - parent.height).abs() < 0.01);
                assert!(curve.bounds().x > parent.x);
                under += 1;
            } else {
                assert!((curve.at(0.0).x - parent.x - parent.width).abs() < 0.01);
            }
            for step in 0..=10 {
                let bounds = curve.bounds().expand(0.01);
                assert!(bounds.contains(curve.at(step as f32 / 10.0)));
            }
        }
        assert!(under > 3);
    }
}
