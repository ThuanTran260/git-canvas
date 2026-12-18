//! One sliding selection bar for lists and segmented controls.
//!
//! The bar is one shape on one critically damped spring. The spring carries the bar's start
//! along the list; its length (and cross-axis extent) is a pure function of that start,
//! interpolated between the lengths of the items it travels over, so start and length can
//! never drift apart. Stretch comes only from speed (`motion::bar_shape`).
//!
//! The spring lives in the widget tree, so a view rebuild keeps it. The bar does not travel
//! on the first layout, after the list changed size or shape, or when it appears: it is put in
//! place. Frames are requested only while the bar moves.

use std::time::Instant;

use iced::advanced::layout::{self, flex, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{overlay, renderer, Clipboard, Shell};
use iced::{
    mouse, window, Alignment, Background, Border, Element, Event, Length, Padding, Rectangle,
    Size, Vector,
};

use crate::motion::{bar_shape, Spring, SELECTION_STIFFNESS};

/// The bar lands on its item when within this many px of it and slower than `LAND_SPEED` px/s.
const LAND_DISTANCE: f32 = 0.4;
const LAND_SPEED: f32 = 20.0;

/// The direction the items run in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Vertical,
    Horizontal,
}

impl Axis {
    fn flex(self) -> flex::Axis {
        match self {
            Axis::Vertical => flex::Axis::Vertical,
            Axis::Horizontal => flex::Axis::Horizontal,
        }
    }

    /// `(main, cross)` extents of a rectangle for this axis, as `(start, length)` pairs.
    fn split(self, r: Rectangle) -> (f32, f32, f32, f32) {
        match self {
            Axis::Vertical => (r.y, r.height, r.x, r.width),
            Axis::Horizontal => (r.x, r.width, r.y, r.height),
        }
    }

    fn rectangle(self, main: f32, main_len: f32, cross: f32, cross_len: f32) -> Rectangle {
        match self {
            Axis::Vertical => Rectangle::new(
                iced::Point::new(cross, main),
                Size::new(cross_len, main_len),
            ),
            Axis::Horizontal => Rectangle::new(
                iced::Point::new(main, cross),
                Size::new(main_len, cross_len),
            ),
        }
    }
}

/// How the bar looks. Each place that uses a bar keeps the selected look it had before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarPaint {
    pub background: Background,
    /// Used while the pointer is over the item the bar rests on.
    pub hover: Background,
    pub border: Border,
}

/// A span along one axis, relative to the list's origin.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Extent {
    start: f32,
    len: f32,
}

/// Where one item sits: along the list and across it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Slot {
    main: Extent,
    cross: Extent,
}

/// The items as laid out, relative to the list's origin.
#[derive(Debug, Clone, PartialEq, Default)]
struct Geometry {
    slots: Vec<Slot>,
    /// Length of the list along its axis; the bar never leaves it.
    main_len: f32,
}

fn measure(layout: Layout<'_>, axis: Axis) -> Geometry {
    let bounds = layout.bounds();
    let (origin_main, main_len, origin_cross, _) = axis.split(bounds);
    let slots = layout
        .children()
        .map(|child| {
            let (start, len, cross, cross_len) = axis.split(child.bounds());
            Slot {
                main: Extent { start: start - origin_main, len },
                cross: Extent { start: cross - origin_cross, len: cross_len },
            }
        })
        .collect();
    Geometry { slots, main_len }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The slot the bar has when its start is `pos`: between two items the length and the cross
/// extent are interpolated by how far the start has travelled from one item's start to the
/// next, so the bar is exactly an item's shape when it rests on it.
fn slot_at(slots: &[Slot], pos: f32) -> Slot {
    let first = slots[0];
    if !pos.is_finite() || pos <= first.main.start {
        return first;
    }
    for pair in slots.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if pos <= b.main.start {
            let span = b.main.start - a.main.start;
            let t = if span > 0.0 { (pos - a.main.start) / span } else { 1.0 };
            return Slot {
                main: Extent { start: pos, len: lerp(a.main.len, b.main.len, t) },
                cross: Extent {
                    start: lerp(a.cross.start, b.cross.start, t),
                    len: lerp(a.cross.len, b.cross.len, t),
                },
            };
        }
    }
    slots[slots.len() - 1]
}

/// What the tree keeps between frames and rebuilds.
#[derive(Debug)]
struct State {
    spring: Spring,
    /// The layout the spring was last aimed in.
    geometry: Geometry,
    selected: Option<usize>,
    last_frame: Option<Instant>,
    /// False until the bar has been put in place once.
    placed: bool,
}

impl State {
    fn new() -> Self {
        Self {
            spring: Spring::new(0.0, SELECTION_STIFFNESS),
            geometry: Geometry::default(),
            selected: None,
            last_frame: None,
            placed: false,
        }
    }

    /// Aims the bar at `selected`. It travels only when the selection changed in a layout that
    /// stayed the same; anything else (first layout, a resize, a different list, the bar
    /// appearing, reduced motion) puts it in place.
    fn follow(&mut self, geometry: Geometry, selected: Option<usize>, reduced_motion: bool) {
        let selected = selected.filter(|index| *index < geometry.slots.len());
        let Some(index) = selected else {
            *self = Self { geometry, ..Self::new() };
            return;
        };
        let target = geometry.slots[index].main.start;
        let same_layout = self.placed && self.selected.is_some() && self.geometry == geometry;
        if reduced_motion || !same_layout {
            self.spring = Spring::new(target, SELECTION_STIFFNESS);
            self.last_frame = None;
        } else if self.spring.target != target {
            self.spring.set_target(target);
        }
        self.geometry = geometry;
        self.selected = selected;
        self.placed = true;
    }

    /// Steps the spring to `now`; true while the bar is still moving.
    fn advance(&mut self, now: Instant) -> bool {
        if self.spring.is_settled() {
            self.last_frame = None;
            return false;
        }
        let dt = self
            .last_frame
            .map_or(0.0, |before| now.saturating_duration_since(before).as_secs_f32());
        self.spring.step(dt);
        // The spring's own rest test is far finer than an eye or a pixel; the bar lands as soon
        // as it is this close and slow, so frames stop when motion can no longer be seen.
        let close = (self.spring.value - self.spring.target).abs() < LAND_DISTANCE
            && self.spring.velocity.abs() < LAND_SPEED;
        if close {
            self.spring.snap();
        }
        if self.spring.is_settled() {
            self.last_frame = None;
            false
        } else {
            self.last_frame = Some(now);
            true
        }
    }

    fn is_moving(&self) -> bool {
        !self.spring.is_settled()
    }
}

/// The bar as drawn: its rectangle relative to the list's origin, or `None` without a selection.
fn bar_rect(
    state: &State,
    geometry: &Geometry,
    selected: Option<usize>,
    axis: Axis,
    reduced_motion: bool,
) -> Option<Rectangle> {
    let index = selected.filter(|index| *index < geometry.slots.len())?;
    let rest = geometry.slots[index];
    let aimed = state.placed && state.selected == selected && state.geometry == *geometry;
    if !aimed || reduced_motion || !state.is_moving() {
        return Some(axis.rectangle(rest.main.start, rest.main.len, rest.cross.start, rest.cross.len));
    }
    let slot = slot_at(&geometry.slots, state.spring.value);
    let shape = bar_shape(
        slot.main.start,
        slot.main.len,
        state.spring.velocity,
        0.0,
        geometry.main_len,
    );
    let cross_start = slot.cross.start + shape.inset;
    let cross_len = (slot.cross.len - 2.0 * shape.inset).max(0.0);
    Some(axis.rectangle(shape.start, shape.length, cross_start, cross_len))
}

pub struct SelectionList<'a, Message, Theme, Renderer> {
    items: Vec<Element<'a, Message, Theme, Renderer>>,
    selected: Option<usize>,
    axis: Axis,
    spacing: f32,
    align: Alignment,
    width: Length,
    height: Length,
    reduced_motion: bool,
    paint: BarPaint,
}

impl<'a, Message, Theme, Renderer> SelectionList<'a, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    pub fn new(
        items: Vec<Element<'a, Message, Theme, Renderer>>,
        selected: Option<usize>,
        axis: Axis,
        spacing: f32,
        reduced_motion: bool,
        paint: BarPaint,
    ) -> Self {
        // Like a row or a column: as wide and as tall as the items ask for.
        let (mut width, mut height) = (Length::Shrink, Length::Shrink);
        for item in &items {
            let hint = item.as_widget().size_hint();
            width = width.enclose(hint.width);
            height = height.enclose(hint.height);
        }
        Self {
            items,
            selected,
            axis,
            spacing,
            align: Alignment::Start,
            width,
            height,
            reduced_motion,
            paint,
        }
    }

    /// How items line up across the list.
    pub fn align(mut self, align: Alignment) -> Self {
        self.align = align;
        self
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for SelectionList<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::new())
    }

    fn children(&self) -> Vec<Tree> {
        self.items.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.items);
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        flex::resolve(
            self.axis.flex(),
            renderer,
            limits,
            self.width,
            self.height,
            Padding::ZERO,
            self.spacing,
            self.align,
            &mut self.items,
            &mut tree.children,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.items
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
                .for_each(|((item, state), layout)| {
                    item.as_widget_mut().operate(state, layout, renderer, operation);
                });
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for ((item, state), layout) in self
            .items
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            item.as_widget_mut()
                .update(state, event, layout, cursor, renderer, clipboard, shell, viewport);
        }
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let state = tree.state.downcast_mut::<State>();
            state.follow(measure(layout, self.axis), self.selected, self.reduced_motion);
            if !self.reduced_motion && state.advance(*now) {
                shell.request_redraw();
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.items
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((item, state), layout)| {
                item.as_widget()
                    .mouse_interaction(state, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(clipped) = layout.bounds().intersection(viewport) else {
            return;
        };
        let state = tree.state.downcast_ref::<State>();
        let geometry = measure(layout, self.axis);
        if let Some(local) =
            bar_rect(state, &geometry, self.selected, self.axis, self.reduced_motion)
        {
            let origin = layout.bounds().position();
            let bounds = local + Vector::new(origin.x, origin.y);
            let resting = !state.is_moving();
            let hovered = resting && cursor.is_over(bounds);
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: self.paint.border,
                    shadow: iced::Shadow::default(),
                    // Crisp edges at rest; while moving the bar glides between pixels.
                    snap: resting,
                },
                if hovered { self.paint.hover } else { self.paint.background },
            );
        }
        for ((item, state), layout) in self
            .items
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .filter(|(_, layout)| layout.bounds().intersects(&clipped))
        {
            item.as_widget()
                .draw(state, renderer, theme, style, layout, cursor, &clipped);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(&mut self.items, tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Message, Theme, Renderer> From<SelectionList<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(list: SelectionList<'a, Message, Theme, Renderer>) -> Self {
        Element::new(list)
    }
}

/// Items in a row or column with one bar sliding under the selected one. `selected` is the
/// index of the item the bar rests on; `None` draws no bar.
pub fn selection_list<'a, Message: 'a>(
    items: Vec<Element<'a, Message>>,
    selected: Option<usize>,
    axis: Axis,
    spacing: f32,
    reduced_motion: bool,
    paint: BarPaint,
) -> Element<'a, Message> {
    SelectionList::new(items, selected, axis, spacing, reduced_motion, paint).into()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use iced::advanced::layout::{Limits, Node};
    use iced::advanced::widget::operation::Focusable;
    use iced::advanced::Layout;
    use iced::{Color, Theme, Transformation};

    use super::*;

    /// A renderer that only remembers the quads it was asked to fill, so a test sees what the
    /// widget draws without a window.
    #[derive(Default)]
    struct Rec {
        quads: Vec<(Rectangle, bool)>,
    }

    impl iced::advanced::Renderer for Rec {
        fn start_layer(&mut self, _bounds: Rectangle) {}
        fn end_layer(&mut self) {}
        fn start_transformation(&mut self, _transformation: Transformation) {}
        fn end_transformation(&mut self) {}
        fn fill_quad(&mut self, quad: renderer::Quad, _background: impl Into<Background>) {
            self.quads.push((quad.bounds, quad.snap));
        }
        fn reset(&mut self, _new_bounds: Rectangle) {}
        fn allocate_image(
            &mut self,
            _handle: &iced::advanced::image::Handle,
            _callback: impl FnOnce(
                    Result<iced::advanced::image::Allocation, iced::advanced::image::Error>,
                ) + Send
                + 'static,
        ) {
        }
    }

    /// A leaf of a fixed size that counts clicks and offers itself for keyboard focus.
    struct Probe {
        size: Size,
        id: u8,
    }

    struct Focus(bool);

    impl Focusable for Focus {
        fn is_focused(&self) -> bool {
            self.0
        }
        fn focus(&mut self) {
            self.0 = true;
        }
        fn unfocus(&mut self) {
            self.0 = false;
        }
    }

    impl Widget<u8, Theme, Rec> for Probe {
        fn size(&self) -> Size<Length> {
            Size::new(Length::Fixed(self.size.width), Length::Fixed(self.size.height))
        }

        fn layout(&mut self, _tree: &mut Tree, _renderer: &Rec, _limits: &layout::Limits) -> Node {
            Node::new(self.size)
        }

        fn draw(
            &self,
            _tree: &Tree,
            _renderer: &mut Rec,
            _theme: &Theme,
            _style: &renderer::Style,
            _layout: Layout<'_>,
            _cursor: mouse::Cursor,
            _viewport: &Rectangle,
        ) {
        }

        fn operate(
            &mut self,
            _tree: &mut Tree,
            layout: Layout<'_>,
            _renderer: &Rec,
            operation: &mut dyn Operation,
        ) {
            operation.focusable(None, layout.bounds(), &mut Focus(false));
        }

        fn update(
            &mut self,
            _tree: &mut Tree,
            event: &Event,
            layout: Layout<'_>,
            cursor: mouse::Cursor,
            _renderer: &Rec,
            _clipboard: &mut dyn Clipboard,
            shell: &mut Shell<'_, u8>,
            _viewport: &Rectangle,
        ) {
            if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)))
                && cursor.is_over(layout.bounds())
            {
                shell.publish(self.id);
            }
        }
    }

    const PAINT: BarPaint = BarPaint {
        background: Background::Color(Color::WHITE),
        hover: Background::Color(Color::BLACK),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: iced::border::Radius {
                top_left: 9.0,
                top_right: 9.0,
                bottom_right: 9.0,
                bottom_left: 9.0,
            },
        },
    };

    /// What one frame showed.
    struct Frame {
        bars: Vec<Rectangle>,
        snapped: Vec<bool>,
        asks_for_frame: bool,
        list: Rectangle,
        items: Vec<Rectangle>,
    }

    /// One list drawn frame after frame. The view is rebuilt every frame, like the app does;
    /// only the widget tree is kept.
    struct Rig {
        tree: Option<Tree>,
        rec: Rec,
        t0: Instant,
        axis: Axis,
        spacing: f32,
        sizes: Vec<Size>,
        reduced: bool,
        space: Size,
    }

    impl Rig {
        fn new(axis: Axis, sizes: Vec<Size>, spacing: f32) -> Self {
            Self {
                tree: None,
                rec: Rec::default(),
                t0: Instant::now(),
                axis,
                spacing,
                sizes,
                reduced: false,
                space: Size::new(600.0, 600.0),
            }
        }

        /// Five 36 px rows of a 220 px sidebar.
        fn steps() -> Self {
            Self::new(Axis::Vertical, vec![Size::new(220.0, 36.0); 5], 2.0)
        }

        fn view(&self, selected: Option<usize>) -> Element<'static, u8, Theme, Rec> {
            let items = self
                .sizes
                .iter()
                .enumerate()
                .map(|(i, size)| Element::new(Probe { size: *size, id: i as u8 }))
                .collect();
            SelectionList::new(items, selected, self.axis, self.spacing, self.reduced, PAINT)
                .align(Alignment::Center)
                .into()
        }

        fn frame(&mut self, ms: f64, selected: Option<usize>) -> Frame {
            let now = self.t0 + Duration::from_secs_f64(ms / 1000.0);
            let mut view = self.view(selected);
            match &mut self.tree {
                Some(tree) => tree.diff(&view),
                None => self.tree = Some(Tree::new(&view)),
            }
            let tree = self.tree.as_mut().expect("tree");
            let node = view
                .as_widget_mut()
                .layout(tree, &self.rec, &Limits::new(Size::ZERO, self.space));
            let layout = Layout::new(&node);
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            let mut clipboard = iced::advanced::clipboard::Null;
            view.as_widget_mut().update(
                tree,
                &Event::Window(window::Event::RedrawRequested(now)),
                layout,
                mouse::Cursor::Unavailable,
                &self.rec,
                &mut clipboard,
                &mut shell,
                &Rectangle::with_size(self.space),
            );
            let asks_for_frame = shell.redraw_request() != window::RedrawRequest::Wait;
            self.rec.quads.clear();
            view.as_widget().draw(
                tree,
                &mut self.rec,
                &Theme::Dark,
                &renderer::Style::default(),
                layout,
                mouse::Cursor::Unavailable,
                &Rectangle::with_size(self.space),
            );
            Frame {
                bars: self.rec.quads.iter().map(|(r, _)| *r).collect(),
                snapped: self.rec.quads.iter().map(|(_, s)| *s).collect(),
                asks_for_frame,
                list: layout.bounds(),
                items: layout.children().map(|c| c.bounds()).collect(),
            }
        }

        /// Frames at 60 Hz from `from_ms` until the list stops asking for more (at most
        /// 120). Returns every frame and the time of the last one that asked.
        fn run(&mut self, from_ms: f64, selected: Option<usize>) -> (Vec<Frame>, f64) {
            let mut frames = Vec::new();
            let mut last_asked = from_ms;
            for n in 0..120 {
                let ms = from_ms + n as f64 * 1000.0 / 60.0;
                let frame = self.frame(ms, selected);
                let asked = frame.asks_for_frame;
                if asked {
                    last_asked = ms;
                }
                frames.push(frame);
                if !asked && n > 0 {
                    break;
                }
            }
            (frames, last_asked)
        }
    }

    fn near(a: Rectangle, b: Rectangle) -> bool {
        (a.x - b.x).abs() < 1e-3
            && (a.y - b.y).abs() < 1e-3
            && (a.width - b.width).abs() < 1e-3
            && (a.height - b.height).abs() < 1e-3
    }

    #[test]
    fn every_pair_of_the_five_steps_has_one_bar_that_stays_short_and_inside_the_list() {
        let mut worst_overall = 0.0_f32;
        let mut worst_settle = 0.0_f64;
        let mut table = Vec::new();
        for from in 0..5 {
            for to in (0..5).filter(|to| *to != from) {
                let mut rig = Rig::steps();
                let (first, _) = rig.run(0.0, Some(from));
                assert!(near(first[0].bars[0], first[0].items[from]), "starts in place");
                let (frames, settled_at) = rig.run(1000.0, Some(to));
                let mut longest = 0.0_f32;
                for (n, frame) in frames.iter().enumerate() {
                    assert_eq!(frame.bars.len(), 1, "{from}->{to} frame {n}: one bar");
                    let bar = frame.bars[0];
                    longest = longest.max(bar.height);
                    assert!(bar.height <= 46.0 + 1e-3, "{from}->{to}: {} px long", bar.height);
                    assert!(
                        bar.y >= frame.list.y - 1e-3
                            && bar.y + bar.height <= frame.list.y + frame.list.height + 1e-3,
                        "{from}->{to} frame {n}: outside the list"
                    );
                }
                let last = frames.last().expect("frames");
                assert!(near(last.bars[0], last.items[to]), "{from}->{to}: ends on the item");
                assert!(!last.asks_for_frame, "{from}->{to}: asks for frames once settled");
                let settle = settled_at - 1000.0;
                assert!(settle <= 450.0, "{from}->{to}: settled after {settle} ms");
                worst_overall = worst_overall.max(longest);
                worst_settle = worst_settle.max(settle);
                table.push(format!("{from}->{to}: longest {longest:.2} px, settled {settle:.0} ms"));
            }
        }
        eprintln!("{}", table.join("\n"));
        eprintln!("worst: longest {worst_overall:.2} px, settle {worst_settle:.0} ms");
    }

    #[test]
    fn clicking_faster_than_the_bar_travels_keeps_one_continuous_bar_that_ends_on_the_last_click() {
        let mut rig = Rig::steps();
        rig.run(0.0, Some(0));
        let mut reference = Spring::new(0.0, SELECTION_STIFFNESS);
        let clicks = [4, 1, 3, 0, 2, 4, 2];
        let mut ms = 1000.0;
        let mut previous: Option<f32> = None;
        for (n, target) in clicks.iter().enumerate() {
            reference.set_target(*target as f32 * 38.0);
            // A click every 80 ms, well before the bar has arrived.
            for _ in 0..5 {
                let frame = rig.frame(ms, Some(*target));
                if n > 0 || ms > 1000.0 {
                    reference.step(1.0 / 60.0);
                }
                assert_eq!(frame.bars.len(), 1, "one bar at {ms} ms");
                let bar = frame.bars[0];
                // One spring: the bar's middle follows it, give or take the clipped stretch.
                let middle = bar.y + bar.height / 2.0 - 18.0;
                assert!((middle - reference.value).abs() <= 5.1, "{ms} ms: {middle} vs {}", reference.value);
                if let Some(before) = previous {
                    assert!((middle - before).abs() <= 24.0, "{ms} ms: jumped {}", (middle - before).abs());
                }
                previous = Some(middle);
                ms += 1000.0 / 60.0;
            }
        }
        let (frames, _) = rig.run(ms, Some(2));
        let end = frames.last().expect("frames");
        assert!(near(end.bars[0], end.items[2]), "ends on the last click");
        assert!(!end.asks_for_frame);
    }

    #[test]
    fn a_selection_of_none_draws_no_bar_and_the_bar_comes_back_in_place() {
        let mut rig = Rig::steps();
        assert!(rig.frame(0.0, None).bars.is_empty());
        rig.run(10.0, Some(1));
        let gone = rig.frame(1000.0, None);
        assert!(gone.bars.is_empty());
        assert!(!gone.asks_for_frame);
        let back = rig.frame(1100.0, Some(3));
        assert_eq!(back.bars.len(), 1);
        assert!(near(back.bars[0], back.items[3]), "it appears on the item, it does not travel");
        assert!(!back.asks_for_frame);
    }

    #[test]
    fn the_first_layout_is_in_place_and_asks_for_no_frames() {
        let mut rig = Rig::steps();
        let first = rig.frame(0.0, Some(3));
        assert_eq!(first.bars.len(), 1);
        assert!(near(first.bars[0], first.items[3]));
        assert!(!first.asks_for_frame);
    }

    #[test]
    fn items_of_different_width_animate_start_and_length_as_one_shape() {
        let widths = [48.0, 52.0, 64.0, 80.0];
        let mut rig = Rig::new(
            Axis::Horizontal,
            widths.iter().map(|w| Size::new(*w, 24.0)).collect(),
            2.0,
        );
        rig.run(0.0, Some(0));
        let (frames, _) = rig.run(1000.0, Some(3));
        let mut lengths = Vec::new();
        for frame in &frames {
            assert_eq!(frame.bars.len(), 1);
            let bar = frame.bars[0];
            assert!(bar.width >= 48.0 - 1e-3 && bar.width <= 80.0 + 10.0 + 1e-3, "{}", bar.width);
            assert!(bar.x >= frame.list.x - 1e-3 && bar.x + bar.width <= frame.list.x + frame.list.width + 1e-3);
            lengths.push(bar.width);
        }
        assert!(
            lengths.iter().any(|w| *w > 49.0 && *w < 79.0),
            "the length takes values between the two items': {lengths:?}"
        );
        let end = frames.last().expect("frames");
        assert!(near(end.bars[0], end.items[3]));
        assert_eq!(end.bars[0].width, 80.0);
        // One shape: on every frame the width is the length interpolated between the items at
        // the bar's position, plus at most the 10 px of speed stretch. A length on a spring of
        // its own would lag behind the start and break this.
        let list = frames[0].list;
        let starts: Vec<f32> = frames[0].items.iter().map(|item| item.x - list.x).collect();
        let lens: Vec<f32> = frames[0].items.iter().map(|item| item.width).collect();
        let length_at = |pos: f32| -> f32 {
            if pos <= starts[0] {
                return lens[0];
            }
            for i in 1..starts.len() {
                if pos <= starts[i] {
                    let t = (pos - starts[i - 1]) / (starts[i] - starts[i - 1]);
                    return lens[i - 1] + (lens[i] - lens[i - 1]) * t;
                }
            }
            lens[lens.len() - 1]
        };
        for (n, frame) in frames.iter().enumerate() {
            let bar = frame.bars[0];
            // Where the spring is: the bar's middle is `pos + length / 2` (stretch splits evenly).
            let middle = bar.x - list.x + bar.width / 2.0;
            let (mut low, mut high) = (starts[0], starts[starts.len() - 1]);
            for _ in 0..40 {
                let mid = (low + high) / 2.0;
                if mid + length_at(mid) / 2.0 < middle {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            let expected = length_at(low);
            assert!(
                bar.width >= expected - 1.0 && bar.width <= expected + 10.0 + 1.0,
                "frame {n}: width {} against the interpolated {expected} (+ up to 10)",
                bar.width
            );
        }
    }

    #[test]
    fn reduced_motion_jumps_and_asks_for_no_frames() {
        let mut rig = Rig::steps();
        rig.reduced = true;
        rig.frame(0.0, Some(0));
        let jumped = rig.frame(16.0, Some(4));
        assert_eq!(jumped.bars.len(), 1);
        assert!(near(jumped.bars[0], jumped.items[4]));
        assert!(!jumped.asks_for_frame);
    }

    #[test]
    fn turning_reduced_motion_on_in_flight_puts_the_bar_in_place() {
        let mut rig = Rig::steps();
        rig.run(0.0, Some(0));
        let moving = rig.frame(1000.0, Some(4));
        assert!(moving.asks_for_frame || near(moving.bars[0], moving.items[0]));
        rig.frame(1016.0, Some(4));
        rig.reduced = true;
        let now = rig.frame(1032.0, Some(4));
        assert!(near(now.bars[0], now.items[4]));
        assert!(!now.asks_for_frame);
    }

    #[test]
    fn an_idle_list_asks_for_no_frames() {
        let mut rig = Rig::steps();
        rig.run(0.0, Some(2));
        for ms in [2000.0, 3000.0, 60_000.0] {
            let frame = rig.frame(ms, Some(2));
            assert!(!frame.asks_for_frame, "{ms} ms");
            assert!(near(frame.bars[0], frame.items[2]));
        }
    }

    #[test]
    fn a_long_gap_between_frames_in_mid_slide_lands_the_bar_and_asks_for_no_more() {
        let mut rig = Rig::steps();
        rig.run(0.0, Some(0));
        let start = rig.frame(1000.0, Some(4));
        assert!(start.asks_for_frame, "it is travelling");
        let mid = rig.frame(1016.0, Some(4));
        assert!(!near(mid.bars[0], mid.items[4]), "still on its way");
        // The window was hidden for a minute: the next frame finds the bar on its target.
        let back = rig.frame(61_000.0, Some(4));
        assert!(near(back.bars[0], back.items[4]), "{:?}", back.bars[0]);
        assert!(!back.asks_for_frame, "no frame is requested once it has landed");
        assert!(!rig.frame(61_016.0, Some(4)).asks_for_frame);
    }

    #[test]
    fn a_resize_or_a_different_list_in_the_same_place_does_not_animate() {
        let mut rig = Rig::steps();
        rig.run(0.0, Some(1));
        // Window resize: the rows get wider and the selection changes in the same frame.
        rig.sizes = vec![Size::new(300.0, 36.0); 5];
        let resized = rig.frame(1000.0, Some(3));
        assert!(near(resized.bars[0], resized.items[3]), "{:?}", resized.bars[0]);
        assert!(!resized.asks_for_frame);
        // Sidebar to icon rail: the same slot now holds smaller, taller-spaced items.
        rig.sizes = vec![Size::new(40.0, 32.0); 6];
        rig.spacing = 6.0;
        let rail = rig.frame(1100.0, Some(5));
        assert!(near(rail.bars[0], rail.items[5]));
        assert!(!rail.asks_for_frame);
        // Same layout, new selection: now it travels.
        let moving = rig.frame(1200.0, Some(0));
        assert!(moving.asks_for_frame || near(moving.bars[0], moving.items[0]));
        let later = rig.frame(1216.0, Some(0));
        assert!(later.asks_for_frame, "it travels when only the selection changed");
    }

    #[test]
    fn a_moving_bar_is_not_pixel_snapped_and_a_resting_one_is() {
        let mut rig = Rig::steps();
        rig.run(0.0, Some(0));
        rig.frame(1000.0, Some(4));
        let moving = rig.frame(1016.0, Some(4));
        assert_eq!(moving.snapped, vec![false]);
        let (frames, _) = rig.run(1032.0, Some(4));
        assert_eq!(frames.last().expect("frames").snapped, vec![true]);
    }

    #[test]
    fn every_item_still_gets_clicks_and_keyboard_focus() {
        let rig = Rig::steps();
        let mut view = rig.view(Some(1));
        let mut tree = Tree::new(&view);
        let node = view
            .as_widget_mut()
            .layout(&mut tree, &rig.rec, &Limits::new(Size::ZERO, rig.space));
        let layout = Layout::new(&node);
        // Clicks.
        let mut pressed = Vec::new();
        for (i, item) in layout.children().enumerate() {
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            let mut clipboard = iced::advanced::clipboard::Null;
            view.as_widget_mut().update(
                &mut tree,
                &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                layout,
                mouse::Cursor::Available(item.bounds().center()),
                &rig.rec,
                &mut clipboard,
                &mut shell,
                &Rectangle::with_size(rig.space),
            );
            pressed.push((i, messages));
        }
        for (i, messages) in pressed {
            assert_eq!(messages, vec![i as u8], "item {i}");
        }
        // Focus: an operation sees every focusable item.
        struct Count(usize);
        impl Operation for Count {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn focusable(&mut self, _id: Option<&iced::widget::Id>, _bounds: Rectangle, _state: &mut dyn Focusable) {
                self.0 += 1;
            }
        }
        let mut count = Count(0);
        view.as_widget_mut().operate(&mut tree, layout, &rig.rec, &mut count);
        assert_eq!(count.0, 5);
    }
}
