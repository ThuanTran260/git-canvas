//! Window shell of glass columns: sidebar (or icon rail) / center / inspector for the steps, the
//! full sidebar and one main panel for Explore, and the way from one to the other.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::Scrollable;
use iced::advanced::widget::{tree, Id, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::{
    keyboard, window, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector,
};

use crate::views::glass_gpu::{self, Redraw, SurfaceInput, SurfaceState, Uniforms, MAX_PANELS};
use crate::views::glass_scene::SceneCache;
use crate::views::shell_stage::{poses, sidebar_is_rail, Columns, StagePoses};
use crate::widgets::veil;

// Child slots. In a layout only those that are live have a node, in this order.
const SIDEBAR: usize = 0;
const RAIL: usize = 1;
const CENTER: usize = 2;
const INSPECTOR: usize = 3;
const MAP: usize = 4;
const SLOTS: usize = 5;

/// What the shell shows. It fills the window.
pub struct ShellProps<'a, M> {
    pub sidebar: Element<'a, M>,
    /// In the sidebar's place at the steps of a narrow window.
    pub rail: Element<'a, M>,
    /// Center and inspector, while any of them can be seen and all the way back to them. The
    /// center is the hero panel over the detail panel.
    pub steps: Option<(Element<'a, M>, Element<'a, M>)>,
    /// The main panel of Explore, while any of it can be seen (`stage > 0`).
    pub map: Option<Element<'a, M>>,
    /// 0 at the steps, 1 at Explore.
    pub stage: f32,
    /// Explore is where `stage` is going or has come to: it takes the input and the steps do not.
    /// What it goes to is needed all the way, what it leaves while that is seen.
    pub exploring: bool,
    /// The display scale the CPU glass image is rendered at; the GPU surface takes the
    /// renderer's own.
    pub scale: f32,
    /// What the app knows about the moving glass.
    pub surface: SurfaceInput<'a>,
}

/// The glass columns over the wallpaper. The steps that are not given keep their widget state,
/// so that they come back as they were left.
pub fn shell<'a, M: 'a>(props: ShellProps<'a, M>) -> Element<'a, M> {
    Element::new(GlassShell::new(props))
}

/// What the layout decided, for everything that comes after it.
#[derive(Debug, Clone, Copy, Default)]
struct Placed {
    poses: StagePoses,
    /// The slots with a node.
    live: [bool; SLOTS],
    /// Nothing is on its way.
    resting: bool,
}

impl Placed {
    /// The live slots with their layouts.
    fn slots<'l>(self, layout: Layout<'l>) -> impl Iterator<Item = (usize, Layout<'l>)> {
        (0..SLOTS).filter(move |slot| self.live[*slot]).zip(layout.children())
    }

    /// How much is seen of what is in `slot`.
    fn opacity(&self, slot: usize) -> f32 {
        let poses = &self.poses;
        let (shown, pose) = match slot {
            SIDEBAR => (!poses.shows_rail, poses.side),
            RAIL => (poses.shows_rail, poses.side),
            CENTER => (!poses.shows_map, poses.hero_or_map),
            INSPECTOR => (!poses.shows_map, poses.inspector),
            _ => (poses.shows_map, poses.hero_or_map),
        };
        if shown { pose.content } else { 0.0 }
    }

    /// The parts of the window where what is in `slot` can be seen on the way: on its own
    /// panel, and not where another one lies over it.
    fn parts(&self, slot: usize) -> [Option<Rectangle>; 2] {
        let poses = &self.poses;
        match slot {
            SIDEBAR | RAIL => [Some(poses.side.rect), None],
            CENTER => [Some(poses.hero), poses.detail_seen()],
            INSPECTOR => poses.inspector_seen(),
            _ => [Some(poses.hero_or_map.rect), None],
        }
    }

    /// Whether another panel, or none at all, is seen at `at` instead of what is in `slot`.
    fn covered(&self, slot: usize, at: Point) -> bool {
        let poses = &self.poses;
        let (side, over) = (poses.side.rect.contains(at), poses.hero_or_map.rect.contains(at));
        match slot {
            SIDEBAR | RAIL => !side,
            CENTER => side || (over && !poses.hero.contains(at)),
            INSPECTOR => over,
            _ => !over,
        }
    }

    /// The glass panels and their opacities, without a heap allocation.
    fn panels(&self) -> ([Rectangle; MAX_PANELS], [f32; MAX_PANELS], usize) {
        let mut rects = [Rectangle::default(); MAX_PANELS];
        let mut opacities = [1.0; MAX_PANELS];
        let mut count = 0;
        for ((rect, opacity), panel) in rects.iter_mut().zip(&mut opacities).zip(self.poses.panels()) {
            (*rect, *opacity) = panel;
            count += 1;
        }
        (rects, opacities, count)
    }
}

/// What the shell keeps in its tree: the static glass for the CPU renderer, the clock, light and
/// waves of the moving glass for the GPU one, and what its layout decided.
#[derive(Default)]
struct ShellState {
    cache: SceneCache,
    /// The wallpaper without panels, held only while it covers them.
    bare: SceneCache,
    surface: SurfaceState,
    /// The hero's height when the steps were last laid out.
    hero_h: f32,
    placed: Placed,
    /// The keys held down now, as the window last told.
    modifiers: keyboard::Modifiers,
    /// The slots that took no input for a while, and may think of a button or a key as held down
    /// that was let go since.
    behind: [bool; SLOTS],
}

struct GlassShell<'a, M> {
    slots: [Option<Element<'a, M>>; SLOTS],
    stage: f32,
    exploring: bool,
    /// The software renderer shows the end of the way at once; a test, which can always draw
    /// with it, turns this off to see the way.
    still_in_software: bool,
    scale: f32,
    surface: SurfaceInput<'a>,
}

/// Lets an operation scroll and measure what leaves, and do nothing else there: a field keeps the
/// focus it had, whatever takes the keys now.
struct ScrollOnly<'a>(&'a mut dyn Operation);

impl Operation for ScrollOnly<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        self.0.traverse(&mut |inner| operate(&mut ScrollOnly(inner)));
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        self.0.container(id, bounds);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        self.0.scrollable(id, bounds, content_bounds, translation, state);
    }
}

impl<'a, M> GlassShell<'a, M> {
    fn new(props: ShellProps<'a, M>) -> Self {
        let (center, inspector) = props.steps.unzip();
        Self {
            slots: [Some(props.sidebar), Some(props.rail), center, inspector, props.map],
            stage: props.stage,
            exploring: props.exploring,
            still_in_software: true,
            scale: props.scale,
            surface: props.surface,
        }
    }

    /// The pointer as the panels see it: nowhere while they are blocked.
    fn cursor_under(&self, cursor: mouse::Cursor) -> mouse::Cursor {
        if self.surface.blocked {
            mouse::Cursor::Unavailable
        } else {
            cursor
        }
    }

    /// Whether what is in `slot` belongs to the side the shell goes to or rests on.
    fn stays(&self, slot: usize, window_width: f32) -> bool {
        match slot {
            SIDEBAR => self.exploring || !sidebar_is_rail(window_width),
            RAIL => !self.exploring && sidebar_is_rail(window_width),
            MAP => self.exploring,
            _ => !self.exploring,
        }
    }

    /// Whether what is in `slot` takes clicks and keys: what arrives does so from the first
    /// frame it is seen in, and what leaves does not.
    fn takes_input(&self, placed: &Placed, slot: usize, window_width: f32) -> bool {
        self.stays(slot, window_width) && placed.opacity(slot) > 0.0
    }

    /// The pointer as what is in `slot` sees it: nowhere when that takes no input, or when
    /// something else is seen at that place.
    fn cursor_in(
        &self,
        placed: &Placed,
        slot: usize,
        window_width: f32,
        cursor: mouse::Cursor,
    ) -> mouse::Cursor {
        let hidden = |at| !placed.resting && placed.covered(slot, at);
        if !self.takes_input(placed, slot, window_width) || cursor.position().is_some_and(hidden) {
            mouse::Cursor::Unavailable
        } else {
            self.cursor_under(cursor)
        }
    }

    /// Frames for the moving glass: asked for from here on every redraw, so drift, the
    /// pointer light and waves need no message and no view rebuild.
    fn drive_surface(
        &self,
        state: &mut SurfaceState,
        event: &Event,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
    ) {
        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                state.on_cursor(cursor.position(), &self.surface);
                match state.tick(*now, &self.surface) {
                    Redraw::NextFrame => shell.request_redraw(),
                    Redraw::At(at) => shell.request_redraw_at(at),
                    Redraw::Idle => {}
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position })
                if state.on_cursor(Some(*position), &self.surface) =>
            {
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::CursorLeft) if state.on_cursor(None, &self.surface) => {
                shell.request_redraw();
            }
            _ => {}
        }
    }
}

/// What `slot` is told before the first event it takes again: nothing is pressed any more, and
/// which keys are held down.
fn catch_up(slot: usize, modifiers: keyboard::Modifiers) -> [Event; 2] {
    let let_go = if slot == MAP {
        // The map takes a release for a click wherever the pointer is.
        Event::Window(window::Event::Unfocused)
    } else {
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
    };
    [let_go, Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers))]
}

impl<M> Widget<M, Theme, Renderer> for GlassShell<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<ShellState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(ShellState::default())
    }

    fn children(&self) -> Vec<Tree> {
        let tree = |slot: &Option<Element<'_, M>>| slot.as_ref().map_or_else(Tree::empty, Tree::new);
        self.slots.iter().map(tree).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        for (slot, (child, state)) in self.slots.iter().zip(&mut tree.children).enumerate() {
            match child {
                Some(child) => state.diff(child),
                // The map keeps what lasts in its own state. Its widget would come back with the
                // press, the held keys and the clock of the moment it left.
                None if slot == MAP => *state = Tree::empty(),
                None => {}
            }
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.max();
        let columns = Columns::new(size);
        let still = self.still_in_software && matches!(renderer, Renderer::Secondary(_));
        let stage = match (still, self.exploring) {
            (false, _) => self.stage.clamp(0.0, 1.0),
            (true, true) => 1.0,
            (true, false) => 0.0,
        };
        let state = tree.state.downcast_mut::<ShellState>();
        state.placed = Placed {
            poses: poses(size, state.hero_h, stage),
            live: [false; SLOTS],
            resting: stage == 0.0 || stage == 1.0,
        };

        let mut nodes = Vec::with_capacity(SLOTS);
        for slot in 0..SLOTS {
            let seen = state.placed.opacity(slot) > 0.0;
            let stays = self.stays(slot, size.width);
            let Some(child) = self.slots[slot].as_mut().filter(|_| seen || stays) else { continue };
            state.placed.live[slot] = true;
            // Everything keeps the size it has at rest. On the way only its place changes.
            let at_rest = match slot {
                SIDEBAR => columns.sidebar,
                RAIL => columns.side,
                CENTER => columns.center,
                INSPECTOR => columns.inspector,
                _ => columns.map,
            };
            let exact = layout::Limits::new(at_rest.size(), at_rest.size());
            let node = child.as_widget_mut().layout(&mut tree.children[slot], renderer, &exact);
            if slot == CENTER {
                state.hero_h = node.children().first().map_or(0.0, |hero| hero.bounds().height);
                state.placed.poses = poses(size, state.hero_h, stage);
            }
            let poses = &state.placed.poses;
            let node = match slot {
                CENTER if stage > 0.0 => apart(
                    node,
                    Vector::new(poses.hero.x - at_rest.x, 0.0),
                    Vector::new(0.0, poses.away),
                ),
                _ => node,
            };
            let place = if slot == INSPECTOR { poses.inspector.rect.position() } else { at_rest.position() };
            nodes.push(node.move_to(place));
        }
        for slot in 0..SLOTS {
            state.behind[slot] |= !self.takes_input(&state.placed, slot, size.width);
        }
        layout::Node::with_children(size, nodes)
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
        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<ShellState>();
        let placed = &state.placed;
        let cover = self.surface.cover.clamp(0.0, 1.0);
        let gpu = matches!(renderer, Renderer::Primary(_));
        // Fully covered, the panels and what is on them are not drawn at all.
        if cover < 1.0 {
            let (panels, opacities, count) = placed.panels();
            let (panels, opacities) = (&panels[..count], &opacities[..count]);
            let glass = gpu.then(|| {
                Uniforms::new(state.surface.frame(), panels).with_panel_opacity(opacities)
            });
            if let Some(uniforms) = glass {
                // The moving glass is one shader. A layer of its own keeps it under the content.
                renderer.with_layer(bounds, |renderer| {
                    glass_gpu::draw(renderer, bounds, uniforms, false);
                });
            } else {
                // Tiny-skia draws nothing for a shader: the static image stays its fallback.
                state.cache.draw(renderer, bounds, self.scale, panels.to_vec(), 1.0);
            }

            // Veils pushed above the shell since its last frame have no glass to show.
            veil::take();
            let draw = |renderer: &mut Renderer, slot: usize, layout: Layout<'_>, viewport: &Rectangle| {
                if let Some(child) = &self.slots[slot] {
                    let cursor = self.cursor_in(placed, slot, bounds.width, cursor);
                    let state = &tree.children[slot];
                    child.as_widget().draw(state, renderer, theme, style, layout, cursor, viewport);
                }
            };
            let seen = placed.slots(layout).filter(|(slot, _)| placed.opacity(*slot) > 0.0);
            if placed.resting {
                // A layer of its own: the scene image would otherwise cover the content.
                renderer.with_layer(bounds, |renderer| {
                    seen.for_each(|(slot, layout)| draw(renderer, slot, layout, viewport));
                });
            } else {
                for (slot, layout) in seen {
                    for part in placed.parts(slot).into_iter().flatten() {
                        let Some(part) = part.intersection(viewport) else { continue };
                        // Before the content, whose own veils may take all there are.
                        if gpu {
                            veil::push(part, placed.opacity(slot));
                        }
                        renderer.with_layer(part, |renderer| draw(renderer, slot, layout, &part));
                    }
                }
            }

            let veils = veil::take();
            if let Some(uniforms) = glass.filter(|_| !veils.is_empty()) {
                renderer.with_layer(bounds, |renderer| {
                    glass_gpu::draw_veils(renderer, bounds, uniforms, &veils);
                });
            }
        }

        if cover > 0.0 {
            // The bare wallpaper over everything: what shows through it fades in as one.
            if gpu {
                let uniforms = Uniforms::new(state.surface.frame(), &[]).faded(cover);
                renderer.with_layer(bounds, |renderer| {
                    glass_gpu::draw(renderer, bounds, uniforms, true);
                });
            } else {
                renderer.with_layer(bounds, |renderer| {
                    state
                        .bare
                        .draw(renderer, bounds, self.scale, Vec::new(), cover);
                });
            }
        } else {
            state.bare.clear();
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let placed = tree.state.downcast_ref::<ShellState>().placed;
        let width = layout.bounds().width;
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            for (slot, layout) in placed.slots(layout) {
                let stays = self.stays(slot, width);
                let Some(child) = &mut self.slots[slot] else { continue };
                let state = &mut tree.children[slot];
                if stays {
                    child.as_widget_mut().operate(state, layout, renderer, operation);
                } else {
                    let mut operation = ScrollOnly(operation);
                    child.as_widget_mut().operate(state, layout, renderer, &mut operation);
                }
            }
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
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<ShellState>();
        let placed = state.placed;
        if matches!(renderer, Renderer::Primary(_)) && layout.bounds().width > 0.0 {
            self.drive_surface(&mut state.surface, event, cursor, shell);
        }
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) = event {
            state.modifiers = *modifiers;
        }
        // Under the boot screen the widgets still keep their own time, and nothing else.
        if self.surface.blocked && !matches!(event, Event::Window(_)) {
            return;
        }
        let width = layout.bounds().width;
        for (slot, layout) in placed.slots(layout) {
            let takes_input = self.takes_input(&placed, slot, width);
            let heard = match event {
                // What cannot be seen keeps no time, and so asks for no frames.
                Event::Window(window::Event::RedrawRequested(_)) => placed.opacity(slot) > 0.0,
                Event::Window(_) => true,
                _ => takes_input,
            };
            if !heard {
                continue;
            }
            let cursor = self.cursor_in(&placed, slot, width, cursor);
            let Some(child) = &mut self.slots[slot] else { continue };
            let mut tell = |event: &Event, cursor| {
                child.as_widget_mut().update(
                    &mut tree.children[slot], event, layout, cursor, renderer, clipboard, shell, viewport,
                );
            };
            if takes_input && std::mem::take(&mut state.behind[slot]) {
                for missed in catch_up(slot, state.modifiers) {
                    tell(&missed, mouse::Cursor::Unavailable);
                }
            }
            tell(event, cursor);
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
        if self.surface.blocked {
            return mouse::Interaction::default();
        }
        let placed = tree.state.downcast_ref::<ShellState>().placed;
        let width = layout.bounds().width;
        placed
            .slots(layout)
            .filter(|(slot, _)| self.takes_input(&placed, *slot, width))
            .filter_map(|(slot, layout)| {
                let cursor = self.cursor_in(&placed, slot, width, cursor);
                let child = self.slots[slot].as_ref()?.as_widget();
                Some(child.mouse_interaction(&tree.children[slot], layout, cursor, viewport, renderer))
            })
            .max()
            .unwrap_or_default()
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        if self.surface.blocked {
            return None;
        }
        let placed = tree.state.downcast_ref::<ShellState>().placed;
        let width = layout.bounds().width;
        let input: [bool; SLOTS] = std::array::from_fn(|slot| self.takes_input(&placed, slot, width));
        let mut layouts = [None; SLOTS];
        for (slot, layout) in placed.slots(layout) {
            layouts[slot] = input[slot].then_some(layout);
        }
        let overlays: Vec<_> = self
            .slots
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layouts)
            .filter_map(|((child, state), layout)| {
                child
                    .as_mut()?
                    .as_widget_mut()
                    .overlay(state, layout?, renderer, viewport, translation)
            })
            .collect();

        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

/// The center column with its hero moved by `hero` and everything below it by `below`.
fn apart(center: layout::Node, hero: Vector, below: Vector) -> layout::Node {
    let moved = |(at, panel): (usize, &layout::Node)| {
        panel.clone().translate(if at == 0 { hero } else { below })
    };
    let panels = center.children().iter().enumerate().map(moved).collect();
    layout::Node::with_children(center.size(), panels)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    use iced::advanced::widget::operation::focusable::focus;
    use iced::advanced::widget::operation::scrollable::{scroll_to, snap_to, AbsoluteOffset, RelativeOffset};
    use iced::advanced::widget::operation::Focusable;
    use iced::widget::{button, column, container, scrollable, space as gap, text_input};

    use super::*;
    use crate::theme::space;
    use crate::views::glass_gpu::{tests::SUBMITTED, Pass};
    use crate::views::guide_zone::overlay_harness;
    use crate::views::shell_stage::{INSPECTOR_MIN_W, STEPS_GONE};
    use crate::widgets::field::field;
    use crate::widgets::test_rig::{Rig, Shot};
    use crate::widgets::wave_link::scroll_tracked;

    /// What `drive_surface` asks of the shell for one `RedrawRequested` at `now`.
    fn redraw_asked_after(surface: SurfaceInput<'_>, now: Instant) -> window::RedrawRequest {
        let column = GlassShell::new(steps_of(filler(2), filler(3), surface));
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        let mut state = SurfaceState::default();
        column.drive_surface(
            &mut state,
            &Event::Window(window::Event::RedrawRequested(now)),
            mouse::Cursor::Unavailable,
            &mut shell,
        );
        shell.redraw_request()
    }

    #[test]
    fn a_redraw_leads_to_the_next_one_after_the_drift_frame_at_once_in_a_wave_and_never_when_idle() {
        use crate::motion::WaveField;
        use crate::views::glass_gpu::DRIFT_FRAME;

        let now = Instant::now();
        assert!(matches!(redraw_asked_after(SurfaceInput::STILL, now), window::RedrawRequest::Wait), "idle");

        let drifting = SurfaceInput { awake: true, drift: true, ..SurfaceInput::STILL };
        match redraw_asked_after(drifting, now) {
            window::RedrawRequest::At(at) => assert_eq!(at, now + DRIFT_FRAME, "drift alone: the slow rate"),
            other => panic!("drift should ask for a frame at the slow rate, got {other:?}"),
        }

        let mut waves = WaveField::new();
        assert!(waves.spawn(now, Point::new(300.0, 200.0), 1.0, Size::new(1360.0, 860.0)));
        let in_a_wave = SurfaceInput { waves: Some(&waves), awake: true, drift: true, ..SurfaceInput::STILL };
        let later = now + Duration::from_millis(200);
        assert!(
            matches!(redraw_asked_after(in_a_wave, later), window::RedrawRequest::NextFrame),
            "a wave in flight: the very next frame, drift or not"
        );
        // The wave is over a second on: back to the slow rate, and with drift off to nothing.
        let over = now + Duration::from_secs(2);
        assert!(matches!(redraw_asked_after(in_a_wave, over), window::RedrawRequest::At(_)));
        let over_no_drift = SurfaceInput { drift: false, ..in_a_wave };
        assert!(matches!(redraw_asked_after(over_no_drift, over), window::RedrawRequest::Wait));
    }

    fn filler<'a>(message: u8) -> Element<'a, u8> {
        button(gap())
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press(message)
            .into()
    }

    /// The steps at rest, with a sidebar that says 0 and a rail that says 1.
    fn steps_of<'a>(
        center: Element<'a, u8>,
        inspector: Element<'a, u8>,
        surface: SurfaceInput<'a>,
    ) -> ShellProps<'a, u8> {
        ShellProps {
            sidebar: filler(0),
            rail: filler(1),
            steps: Some((center, inspector)),
            map: None,
            stage: 0.0,
            exploring: false,
            scale: 1.0,
            surface,
        }
    }

    fn explore_of<'a>(map: Element<'a, u8>) -> ShellProps<'a, u8> {
        ShellProps {
            sidebar: filler(0),
            rail: filler(1),
            steps: None,
            map: Some(map),
            stage: 1.0,
            exploring: true,
            scale: 1.0,
            surface: SurfaceInput::STILL,
        }
    }

    fn columns<'a>() -> Element<'a, u8> {
        shell(steps_of(filler(2), filler(3), SurfaceInput::STILL))
    }

    /// The shell as the GPU has it, whatever draws it here.
    fn moving<'a>(props: ShellProps<'a, u8>) -> Element<'a, u8> {
        Element::new(GlassShell { still_in_software: false, ..GlassShell::new(props) })
    }

    const HERO_H: f32 = 200.0;
    /// No clicks.
    const NONE: [u8; 0] = [];

    /// A hero panel that says 2 over a detail panel.
    fn center_of<'a>(detail: Element<'a, u8>) -> Element<'a, u8> {
        column![container(filler(2)).height(HERO_H), detail].spacing(space::COLUMN_GAP).into()
    }

    /// On the way: sidebar 0, rail 1, hero 2, detail 3, inspector 4, map 5.
    fn on_the_way<'a>(stage: f32, exploring: bool) -> Element<'a, u8> {
        moving(ShellProps {
            map: Some(filler(5)),
            stage,
            exploring,
            ..steps_of(center_of(filler(3)), filler(4), SurfaceInput::STILL)
        })
    }

    /// The layout of `view` after the steps were at rest, and what the shell decided with it.
    fn laid_out(mut view: Element<'_, u8>, size: Size) -> (layout::Node, Placed) {
        let renderer = crate::theme::test_renderer(13.0);
        let limits = layout::Limits::new(Size::ZERO, size);
        let mut rest = on_the_way(0.0, false);
        let mut tree = Tree::new(rest.as_widget());
        rest.as_widget_mut().layout(&mut tree, &renderer, &limits);
        tree.diff(view.as_widget());
        let node = view.as_widget_mut().layout(&mut tree, &renderer, &limits);
        (node, tree.state.downcast_ref::<ShellState>().placed)
    }

    fn panel_bounds(view: Element<'_, u8>, size: Size) -> Vec<Rectangle> {
        let (panels, _, count) = laid_out(view, size).1.panels();
        panels[..count].to_vec()
    }

    fn layout_three_column(size: Size) -> layout::Node {
        overlay_harness::layout(columns(), size)
    }

    #[test]
    fn columns_at_default_and_min_size() {
        // 1360 wide: sidebar 232, inspector 320, center = 1360 - 24 - 24 - 232 - 320
        let n = layout_three_column(Size::new(1360.0, 860.0));
        assert_eq!(n.children()[0].bounds().width, 232.0);
        assert_eq!(n.children()[2].bounds().width, 320.0);
        assert!(n.children()[1].bounds().width >= 700.0);
        // 1120 wide: rail 64, center still >= 700
        let m = layout_three_column(Size::new(1120.0, 720.0));
        assert_eq!(m.children()[0].bounds().width, 64.0);
        assert_eq!(m.children()[2].bounds().width, INSPECTOR_MIN_W);
        assert!(m.children()[1].bounds().width >= 700.0);
    }

    #[test]
    fn columns_keep_window_padding_and_gaps() {
        let n = layout_three_column(Size::new(1360.0, 860.0));
        let bounds: Vec<Rectangle> = n.children().iter().map(layout::Node::bounds).collect();
        assert_eq!(
            bounds,
            vec![
                Rectangle::new(Point::new(12.0, 12.0), Size::new(232.0, 836.0)),
                Rectangle::new(Point::new(256.0, 12.0), Size::new(760.0, 836.0)),
                Rectangle::new(Point::new(1028.0, 12.0), Size::new(320.0, 836.0)),
            ]
        );
    }

    #[test]
    fn each_center_child_gets_its_own_glass_panel() {
        let center = iced::widget::column![
            container(gap()).width(Length::Fill).height(200),
            container(gap()).width(Length::Fill).height(Length::Fill),
        ]
        .spacing(space::COLUMN_GAP);
        let shell = shell(steps_of(center.into(), filler(3), SurfaceInput::STILL));
        let (node, placed) = laid_out(shell, Size::new(1360.0, 860.0));
        let [side, center, inspector] = node.children() else { panic!("three columns") };
        let [hero, detail] = center.children() else { panic!("hero over detail") };
        assert_eq!((hero.bounds().height, detail.bounds().height), (200.0, 624.0));
        let in_window = |panel: &layout::Node| panel.bounds() + (center.bounds().position() - Point::ORIGIN);
        // The hero, which grows over the others, comes last.
        let widgets = [in_window(detail), inspector.bounds(), side.bounds(), in_window(hero)];
        assert_eq!(placed.panels().0[..placed.panels().2], widgets);
    }

    /// The GPU surface and the widgets must agree on every panel edge at any display scale,
    /// whether or not the selection bar (a widget, not part of the shader) is moving.
    #[test]
    fn panel_bounds_sent_to_the_shader_match_the_widgets_at_every_scale() {
        use crate::views::glass_gpu::{panels_in, SurfaceFrame};

        let center = iced::widget::column![
            container(gap()).width(Length::Fill).height(200),
            container(gap()).width(Length::Fill).height(Length::Fill),
        ]
        .spacing(space::COLUMN_GAP);
        let shell = shell(steps_of(center.into(), filler(3), SurfaceInput::STILL));
        let widgets = panel_bounds(shell, Size::new(1360.0, 860.0));
        assert_eq!(widgets.len(), 4);
        for scale in [1.0_f32, 1.25, 1.5] {
            let physical = Size::new((1360.0 * scale).round(), (860.0 * scale).round());
            let bytes = Uniforms::new(&SurfaceFrame::default(), &widgets)
                .to_bytes(scale, physical, false);
            let sent = panels_in(&bytes);
            assert_eq!(sent.len(), widgets.len());
            for (sent, widget) in sent.iter().zip(&widgets) {
                // What the CPU image draws for the same panel (`panel * scale`).
                let expected = *widget * scale;
                for (a, b) in [
                    (sent.x, expected.x),
                    (sent.y, expected.y),
                    (sent.width, expected.width),
                    (sent.height, expected.height),
                ] {
                    assert!((a - b).abs() < 1e-3, "scale {scale}: {sent:?} against {expected:?}");
                }
            }
        }
    }

    fn two<'a>() -> Element<'a, u8> {
        shell(explore_of(filler(5)))
    }

    #[test]
    fn two_columns_keep_the_full_sidebar_and_give_the_rest_to_the_main_panel() {
        for (width, height) in [(1120.0, 720.0), (1360.0, 860.0), (1900.0, 980.0)] {
            let node = overlay_harness::layout(two(), Size::new(width, height));
            let bounds: Vec<Rectangle> = node.children().iter().map(layout::Node::bounds).collect();
            assert_eq!(
                bounds,
                vec![
                    Rectangle::new(Point::new(12.0, 12.0), Size::new(232.0, height - 24.0)),
                    Rectangle::new(Point::new(256.0, 12.0), Size::new(width - 268.0, height - 24.0)),
                ],
                "at {width}"
            );
        }
        let points = [Point::new(30.0, 30.0), Point::new(1090.0, 30.0)];
        let hits = overlay_harness::click_each(two(), Size::new(1120.0, 720.0), points);
        assert_eq!(hits, vec![0, 5]);
    }

    /// The main column is one glass panel, whatever is in it.
    #[test]
    fn two_columns_make_two_glass_panels() {
        let main = iced::widget::column![
            container(gap()).width(Length::Fill).height(200),
            container(gap()).width(Length::Fill).height(Length::Fill),
        ];
        let size = Size::new(1360.0, 860.0);
        let node = overlay_harness::layout(shell(explore_of(filler(5))), size);
        let expected: Vec<Rectangle> = node.children().iter().map(layout::Node::bounds).collect();
        assert_eq!(panel_bounds(shell(explore_of(main.into())), size), expected);
    }

    /// The steps at rest with nothing on them but `center`.
    fn plain<'a>(center: Element<'a, u8>, surface: SurfaceInput<'a>) -> ShellProps<'a, u8> {
        let props = steps_of(center, gap().into(), surface);
        ShellProps { sidebar: gap().into(), rail: gap().into(), ..props }
    }

    /// A shell whose center panel holds white blocks of 60 px, each seen at one of `opacities`:
    /// the first at (256, 12), the others below it.
    fn fading(opacities: &[f32], surface: SurfaceInput<'static>) -> Element<'static, u8> {
        let blocks = opacities.iter().map(|&opacity| {
            let block = container(gap()).width(Length::Fill).height(60).style(|_| {
                container::Style { background: Some(iced::Color::WHITE.into()), ..Default::default() }
            });
            veil::faded(block, opacity)
        });
        let panel = iced::widget::column(blocks).height(Length::Fill);
        shell(plain(iced::widget::column![panel].into(), surface))
    }

    fn gpu_rig() -> Option<Rig> {
        let rig = Rig::on_gpu(1360.0, 860.0);
        if rig.is_none() {
            eprintln!("SKIPPED: no wgpu adapter on this machine");
        }
        rig
    }

    /// One frame of `view`, and the passes of the glass it took.
    fn passes(rig: &mut Rig, ms: u64, view: Element<'_, u8>) -> (Shot, Vec<Pass>) {
        SUBMITTED.take();
        let shot = rig.frame(ms, view);
        (shot, SUBMITTED.take())
    }

    #[test]
    fn no_veil_no_extra_pass() {
        let Some(mut rig) = gpu_rig() else { return };
        let still = SurfaceInput::STILL;
        let (whole, drawn) = passes(&mut rig, 0, fading(&[1.0; 3], still));
        assert_eq!(drawn, [Pass::Surface], "nothing fades");
        assert_eq!(whole.pixel(500, 45), [255; 3]);
        let (glass, drawn) = passes(&mut rig, 16, fading(&[0.0; 3], still));
        assert_eq!(drawn, [Pass::Surface], "nothing is drawn, so nothing is veiled");
        let (half, drawn) = passes(&mut rig, 32, fading(&[0.5, 1.0, 0.25], still));
        assert_eq!(drawn, [Pass::Surface, Pass::Veils], "one pass for all veils");
        for (y, opacity) in [(45, 0.5), (100, 1.0), (165, 0.25)] {
            let (got, glass) = (half.pixel(500, y), glass.pixel(500, y));
            for i in 0..3 {
                let want = f32::from(glass[i]) + (255.0 - f32::from(glass[i])) * opacity;
                assert!((f32::from(got[i]) - want).abs() <= 1.0, "at {y}: {got:?} over {glass:?}");
            }
        }
        // Under the boot screen the cover comes on top.
        let booting = SurfaceInput { cover: 0.5, ..still };
        let (_, drawn) = passes(&mut rig, 48, fading(&[0.5], booting));
        assert_eq!(drawn, [Pass::Surface, Pass::Veils, Pass::Cover]);
    }

    /// At a fractional display scale the edges of a block fall between pixels, and iced snaps
    /// them. The veil takes the same pixels: none of the block is left, none of the next one
    /// is taken.
    #[test]
    fn a_veil_covers_the_pixels_of_its_block_at_every_scale() {
        let Some(mut rig) = gpu_rig() else { return };
        // White blocks of 101 x 41 with a red border, each 1 px further to the right; every
        // second one is seen at `opacity`, and the bottom of the list cuts the last.
        let view = |opacity: f32| -> Element<'static, u8> {
            let blocks = (0..8_u32).map(|i| {
                let block = container(gap()).width(101).height(41).style(|_| container::Style {
                    background: Some(iced::Color::WHITE.into()),
                    border: iced::Border {
                        color: iced::Color::from_rgb(1.0, 0.0, 0.0),
                        width: 1.0,
                        ..Default::default()
                    },
                    ..Default::default()
                });
                let seen = if i % 2 == 0 { 1.0 } else { opacity };
                container(veil::faded(block, seen)).padding(iced::Padding::ZERO.left(i)).into()
            });
            let list = iced::widget::scrollable(iced::widget::column(blocks)).height(307).width(400);
            let center = iced::widget::column![scroll_tracked(list)];
            shell(plain(center.into(), SurfaceInput::STILL))
        };
        for scale in [1.25, 1.5, 1.75] {
            rig.scale = scale;
            let bare = rig.frame(0, view(0.0));
            // So faint that it adds less than 1 of 255, but drawn and veiled.
            let (veiled, drawn) = passes(&mut rig, 16, view(0.001));
            assert_eq!(drawn, [Pass::Surface, Pass::Veils]);
            let width = (rig.size.width * scale) as usize;
            let off: Vec<(usize, usize)> = bare
                .pixels()
                .chunks(4)
                .zip(veiled.pixels().chunks(4))
                .enumerate()
                .filter(|(_, (a, b))| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 1))
                .map(|(at, _)| (at % width, at / width))
                .collect();
            assert!(off.is_empty(), "at {scale}: {} pixels are off, the first at {:?}", off.len(), off[0]);
        }
    }

    #[test]
    fn veils_do_not_leak_into_the_next_frame() {
        let Some(mut rig) = gpu_rig() else { return };
        let still = SurfaceInput::STILL;
        let (_, drawn) = passes(&mut rig, 0, fading(&[0.5], still));
        assert_eq!(drawn, [Pass::Surface, Pass::Veils]);
        // Something above the shell that thinks it can fade this way: too late for this frame.
        veil::push(Rectangle::new(Point::new(256.0, 12.0), Size::new(760.0, 60.0)), 0.0);
        let (shot, drawn) = passes(&mut rig, 16, fading(&[1.0], still));
        assert_eq!(drawn, [Pass::Surface]);
        assert_eq!(shot.pixel(500, 45), [255; 3]);
        // The software renderer draws no veils, and keeps none either.
        veil::push(Rectangle::new(Point::ORIGIN, Size::new(100.0, 100.0)), 0.0);
        Rig::new(1360.0, 860.0).frame(0, fading(&[0.5], still));
        assert!(veil::take().is_empty());
    }

    #[test]
    fn only_the_visible_side_column_receives_events() {
        for (width, side) in [(1360.0, 0), (1120.0, 1)] {
            let hits = overlay_harness::click_each(
                columns(),
                Size::new(width, 720.0),
                [Point::new(30.0, 30.0), Point::new(width - 30.0, 30.0)],
            );
            assert_eq!(hits, vec![side, 3], "at width {width}");
        }
    }

    // ---- the way to Explore and back ---------------------------------------------------

    const WINDOWS: [Size; 5] = [
        Size::new(1024.0, 700.0),
        Size::new(1279.0, 800.0),
        Size::new(1280.0, 800.0),
        Size::new(1360.0, 860.0),
        Size::new(1900.0, 980.0),
    ];
    /// Stages while the steps are seen, and while the map is.
    const EARLY: [f32; 4] = [0.0, 0.05, 0.15, 0.3];
    const LATE: [f32; 4] = [0.4, 0.6, 0.9, 1.0];

    fn clicks(rig: &mut Rig, stage: f32, exploring: bool, at: Point) -> Vec<u8> {
        let left = mouse::Button::Left;
        let click = [mouse::Event::ButtonPressed(left), mouse::Event::ButtonReleased(left)].map(Event::Mouse);
        rig.send(on_the_way(0.0, false), &[]);
        rig.point(at.x, at.y);
        rig.send(on_the_way(stage, exploring), &click).0
    }

    #[test]
    fn leaving_panels_take_no_click() {
        for size in WINDOWS {
            let mut rig = Rig::new(size.width, size.height);
            let steps = poses(size, HERO_H, 0.0);
            let on_steps = [steps.hero.center(), steps.detail.rect.center(), steps.inspector.rect.center()];
            for (stage, at) in EARLY.into_iter().flat_map(|stage| on_steps.map(|at| (stage, at))) {
                assert_eq!(clicks(&mut rig, stage, true, at), NONE, "{size:?} opening at {stage}, {at:?}");
            }
            for (stage, at) in LATE.into_iter().flat_map(|stage| on_steps.map(|at| (stage, at))) {
                assert_eq!(clicks(&mut rig, stage, false, at), NONE, "{size:?} leaving at {stage}, {at:?}");
            }
        }
    }

    #[test]
    fn what_arrives_takes_clicks_where_it_is_seen() {
        for size in WINDOWS {
            let mut rig = Rig::new(size.width, size.height);
            for stage in LATE {
                let now = poses(size, HERO_H, stage);
                let map = now.hero_or_map.rect;
                assert_eq!(clicks(&mut rig, stage, true, map.center()), [5], "{size:?} at {stage}");
                let corner = Point::new(map.x + map.width - 3.0, map.y + map.height - 3.0);
                assert_eq!(clicks(&mut rig, stage, true, corner), [5], "{size:?} at {stage}");
                // The map is laid out past the growing panel, where it is not seen yet.
                let beyond = Point::new(corner.x + 6.0, corner.y);
                assert_eq!(clicks(&mut rig, stage, true, beyond), NONE, "{size:?} at {stage}");
                let sidebar = Point::new(20.0, 100.0);
                assert_eq!(clicks(&mut rig, stage, true, sidebar), [0], "{size:?} at {stage}");
            }
            for stage in EARLY {
                let now = poses(size, HERO_H, stage);
                let mut hits = |at| clicks(&mut rig, stage, false, at);
                assert_eq!(hits(now.hero.center()), [2], "{size:?} at {stage}");
                let detail = now.detail_seen().expect("some of the detail panel is seen");
                assert_eq!(hits(detail.center()), [3], "{size:?} at {stage}");
                let wide = |part: &Rectangle| part.width > 2.0 && part.height > 2.0;
                for part in now.inspector_seen().into_iter().flatten().filter(wide) {
                    // Off the window there is nothing to click.
                    let x = part.x + (part.width / 2.0).min((size.width - part.x) / 2.0);
                    assert_eq!(hits(Point::new(x, part.center_y())), [4], "{size:?} at {stage}: {part:?}");
                }
                let side = u8::from(size.width < 1280.0);
                assert_eq!(hits(Point::new(20.0, 100.0)), [side], "{size:?} at {stage}");
                // On the hero's panel where it still lies over the detail panel.
                let bottom = now.hero_or_map.rect.y + now.hero_or_map.rect.height;
                let over = Point::new(now.hero.center_x(), bottom - 1.0);
                if !now.hero.contains(over) {
                    assert_eq!(hits(over), NONE, "{size:?} at {stage}");
                }
            }
        }
    }

    #[test]
    fn a_press_under_way_on_what_leaves_ends_without_a_click() {
        let mut rig = Rig::new(1360.0, 860.0);
        rig.point(1200.0, 400.0);
        let left = mouse::Button::Left;
        let press = Event::Mouse(mouse::Event::ButtonPressed(left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(left));
        rig.send(on_the_way(0.0, false), std::slice::from_ref(&press));
        assert_eq!(rig.send(on_the_way(0.1, true), std::slice::from_ref(&release)).0, NONE);
        // Turned round: the button is not still held down.
        assert_eq!(rig.send(on_the_way(0.05, false), std::slice::from_ref(&release)).0, NONE);
        assert_eq!(rig.send(on_the_way(0.0, false), &[press, release]).0, [4]);
    }

    /// What a [`Watcher`] saw.
    #[derive(Default)]
    struct Seen {
        places: Vec<Rectangle>,
        frames: usize,
        releases: usize,
        lost_focus: usize,
        modifiers: Option<keyboard::Modifiers>,
    }

    /// Fills its panel, never rests and writes down what happens to it.
    struct Watcher<'a>(&'a RefCell<Seen>);

    impl Widget<u8, Theme, Renderer> for Watcher<'_> {
        fn size(&self) -> Size<Length> {
            Size::new(Length::Fill, Length::Fill)
        }

        fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
            layout::Node::new(limits.max())
        }

        fn update(
            &mut self,
            _: &mut Tree,
            event: &Event,
            layout: Layout<'_>,
            _: mouse::Cursor,
            _: &Renderer,
            _: &mut dyn Clipboard,
            shell: &mut Shell<'_, u8>,
            _: &Rectangle,
        ) {
            if let Event::Window(window::Event::RedrawRequested(_)) = event {
                let mut seen = self.0.borrow_mut();
                seen.frames += 1;
                seen.places.push(layout.bounds());
                shell.request_redraw();
            }
            let mut seen = self.0.borrow_mut();
            match event {
                Event::Mouse(mouse::Event::ButtonReleased(_)) => seen.releases += 1,
                Event::Window(window::Event::Unfocused) => seen.lost_focus += 1,
                Event::Keyboard(keyboard::Event::ModifiersChanged(keys)) => {
                    seen.modifiers = Some(*keys);
                }
                _ => {}
            }
        }

        fn draw(
            &self,
            _: &Tree,
            _: &mut Renderer,
            _: &Theme,
            _: &renderer::Style,
            _: Layout<'_>,
            _: mouse::Cursor,
            _: &Rectangle,
        ) {
        }
    }

    fn watched<'a>(
        stage: f32,
        exploring: bool,
        detail: &'a RefCell<Seen>,
        map: &'a RefCell<Seen>,
    ) -> Element<'a, u8> {
        let steps = steps_of(center_of(Element::new(Watcher(detail))), filler(4), SurfaceInput::STILL);
        moving(ShellProps {
            steps: steps.steps.filter(|_| !exploring || stage < STEPS_GONE),
            map: (exploring || stage > 0.0).then(|| Element::new(Watcher(map))),
            stage,
            exploring,
            ..steps
        })
    }

    #[test]
    fn the_map_is_laid_out_once() {
        for size in WINDOWS {
            let (detail, map): (RefCell<Seen>, RefCell<Seen>) = Default::default();
            let mut rig = Rig::new(size.width, size.height);
            let there = [0.0, 0.2, 0.4, 0.7, 1.0].map(|stage| (stage, true));
            let back = [0.7, 0.4, 0.2].map(|stage| (stage, false));
            for (stage, exploring) in there.into_iter().chain(back) {
                rig.frame(0, watched(stage, exploring, &detail, &map));
            }
            // At the size and place it has in the end, whatever the panel it is cut to.
            let last = Columns::new(size).map;
            let places = &map.borrow().places;
            assert_eq!(places.len(), 5);
            assert!(places.iter().all(|place| *place == last), "{size:?}: {places:?}");
            // The steps move, at the size they have at rest.
            let rest = poses(size, HERO_H, 0.0).detail.rect;
            let places = &detail.borrow().places;
            assert_eq!(places.len(), 3);
            let same = |place: &Rectangle| place.size() == rest.size() && place.x == rest.x;
            assert!(places.iter().all(same), "{size:?}: {places:?}");
            assert!(places[1].y > rest.y && places[0].y == rest.y);
        }
    }

    /// The map, a field and a dropdown remember the button and the keys that are held down. What
    /// is let go while they are away, or fade, they learn as soon as they are used again.
    #[test]
    fn what_comes_back_knows_what_was_let_go() {
        let (detail, map): (RefCell<Seen>, RefCell<Seen>) = Default::default();
        let mut rig = Rig::new(1360.0, 860.0);
        let ctrl = |held| {
            let keys = if held { keyboard::Modifiers::CTRL } else { keyboard::Modifiers::empty() };
            Event::Keyboard(keyboard::Event::ModifiersChanged(keys))
        };
        let mut send = |stage, exploring, events: &[Event]| {
            rig.send(watched(stage, exploring, &detail, &map), events);
            let told = |seen: &RefCell<Seen>| std::mem::take(&mut *seen.borrow_mut());
            (told(&detail), told(&map))
        };
        let nudge = [Event::Mouse(mouse::Event::CursorMoved { position: Point::ORIGIN })];
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

        let (steps, _) = send(0.0, false, &[ctrl(true)]);
        assert_eq!((steps.releases, steps.modifiers), (0, Some(keyboard::Modifiers::CTRL)));
        // All of it let go where the steps have no place any more.
        send(0.2, true, &nudge);
        let (steps, _) = send(1.0, true, &[ctrl(false), release.clone()]);
        assert_eq!((steps.releases, steps.modifiers), (0, None));
        let (steps, _) = send(0.2, false, &nudge);
        assert_eq!((steps.releases, steps.modifiers), (1, Some(keyboard::Modifiers::empty())));
        let (steps, _) = send(0.1, false, &nudge);
        assert_eq!((steps.releases, steps.modifiers), (0, None), "told once");

        // A release would be a click on the map. A lost focus makes it drop the press.
        send(1.0, true, &nudge);
        let (_, gone) = send(0.9, false, &[release]);
        assert_eq!((gone.releases, gone.lost_focus), (0, 0));
        let (_, back) = send(0.9, true, &nudge);
        assert_eq!((back.releases, back.lost_focus), (0, 1));
        assert_eq!(back.modifiers, Some(keyboard::Modifiers::empty()));
    }

    #[test]
    fn what_is_not_seen_asks_for_no_frames() {
        let (detail, map): (RefCell<Seen>, RefCell<Seen>) = Default::default();
        let mut rig = Rig::new(1360.0, 860.0);
        let mut frames = |stage, exploring| {
            let before = (detail.borrow().frames, map.borrow().frames);
            let asks = rig.frame(0, watched(stage, exploring, &detail, &map)).asks;
            assert!(asks, "a watcher that is seen never rests");
            (detail.borrow().frames - before.0, map.borrow().frames - before.1)
        };
        for (stage, exploring, seen) in [
            (0.0, false, (1, 0)),
            (0.0, true, (1, 0)),
            (0.3, true, (1, 0)),
            (0.4, true, (0, 1)),
            (1.0, true, (0, 1)),
            (0.9, false, (0, 1)),
            (0.3, false, (1, 0)),
            (0.0, false, (1, 0)),
        ] {
            assert_eq!(frames(stage, exploring), seen, "at {stage}, exploring {exploring}");
        }
        // At 0.35 there is only glass.
        let shot = rig.frame(0, watched(0.35, true, &detail, &map));
        assert!(!shot.asks);
    }

    #[test]
    fn the_software_renderer_shows_the_end_at_once() {
        for size in WINDOWS {
            for (exploring, end) in [(true, 1.0), (false, 0.0)] {
                for stage in [0.0, 0.2, 0.7, 1.0] {
                    let steps = steps_of(center_of(filler(3)), filler(4), SurfaceInput::STILL);
                    let map = Some(filler(5));
                    let view = shell(ShellProps { map, stage, exploring, ..steps });
                    let (node, placed) = laid_out(view, size);
                    assert_eq!(placed.poses, poses(size, placed.poses.hero.height, end), "{size:?} {stage}");
                    assert!(placed.resting);
                    assert_eq!(node.children().len(), if exploring { 2 } else { 3 });
                }
            }
        }
    }

    #[test]
    fn glass_panels_never_exceed_max_panels() {
        for size in WINDOWS {
            for exploring in [true, false] {
                for stage in EARLY.into_iter().chain(LATE) {
                    let (_, placed) = laid_out(on_the_way(stage, exploring), size);
                    let count = placed.poses.panels().count();
                    assert!((2..=4).contains(&count) && count <= MAX_PANELS, "{size:?} at {stage}: {count}");
                    assert_eq!(placed.panels().2, count);
                }
            }
        }
    }

    /// Everything an operation can find: where scrollables are and which fields have the focus.
    #[derive(Default)]
    struct Found {
        scrolled: Vec<(Id, f32)>,
        focused: Vec<Id>,
    }

    struct Look(std::sync::Arc<std::sync::Mutex<Found>>);

    impl Operation for Look {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            id: Option<&Id>,
            _: Rectangle,
            _: Rectangle,
            translation: Vector,
            _: &mut dyn Scrollable,
        ) {
            self.0.lock().unwrap().scrolled.extend(id.cloned().map(|id| (id, translation.y)));
        }

        fn focusable(&mut self, id: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
            if state.is_focused() {
                self.0.lock().unwrap().focused.extend(id.cloned());
            }
        }
    }

    fn found(rig: &mut Rig, view: Element<'_, u8>) -> Found {
        let shared = std::sync::Arc::default();
        rig.operate(view, Look(std::sync::Arc::clone(&shared)));
        let found = std::mem::take(&mut *shared.lock().unwrap());
        found
    }

    /// Steps with a long list in the detail panel and a field over one in the inspector, and a
    /// field in the place of the map.
    fn lived_in(stage: f32, exploring: bool) -> Element<'static, u8> {
        let long = |id: &'static str| scrollable(gap().height(3000).width(50)).id(id).height(Length::Fill);
        let input = |id: &'static str| field(text_input("", "nửa chừng").id(id).on_input(|_| 9), true);
        let inspector = column![input("field"), long("inspector")];
        let steps = steps_of(center_of(long("detail").into()), inspector.into(), SurfaceInput::STILL);
        moving(ShellProps {
            steps: steps.steps.filter(|_| !exploring || stage < STEPS_GONE),
            map: (exploring || stage > 0.0).then(|| input("map")),
            stage,
            exploring,
            ..steps
        })
    }

    const VISIT: [(f32, bool); 9] = [
        (0.0, true),
        (0.1, true),
        (0.34, true),
        (0.5, true),
        (1.0, true),
        (1.0, true),
        (0.9, false),
        (0.2, false),
        (0.0, false),
    ];

    #[test]
    fn scroll_positions_survive_explore() {
        let mut rig = Rig::new(1360.0, 860.0);
        for (id, y) in [("detail", 700.0), ("inspector", 450.0)] {
            rig.operate(lived_in(0.0, false), scroll_to(Id::new(id), AbsoluteOffset { x: None, y: Some(y) }));
        }
        let places = vec![(Id::new("detail"), 700.0), (Id::new("inspector"), 450.0)];
        assert_eq!(found(&mut rig, lived_in(0.0, false)).scrolled, places);
        for (stage, exploring) in VISIT {
            rig.frame(0, lived_in(stage, exploring));
        }
        assert_eq!(found(&mut rig, lived_in(0.0, false)).scrolled, places);
    }

    #[test]
    fn a_step_that_opens_as_it_leaves_still_opens_at_its_top() {
        let mut rig = Rig::new(1360.0, 860.0);
        let (down, top) = (
            AbsoluteOffset { x: None, y: Some(700.0) },
            RelativeOffset { x: Some(0.0), y: Some(0.0) },
        );
        rig.operate(lived_in(0.0, false), scroll_to(Id::new("detail"), down));
        rig.operate(lived_in(0.1, true), snap_to(Id::new("detail"), top));
        assert_eq!(found(&mut rig, lived_in(0.0, false)).scrolled[0], (Id::new("detail"), 0.0));
    }

    fn typed(letter: &str) -> Event {
        let key = keyboard::Key::Character(letter.into());
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyA),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: Some(letter.into()),
            repeat: false,
        })
    }

    #[test]
    fn a_half_filled_field_keeps_text_and_focus_state() {
        let mut rig = Rig::new(1360.0, 860.0);
        rig.operate(lived_in(0.0, false), focus(Id::new("field")));
        assert_eq!(rig.send(lived_in(0.0, false), &[typed("a")]).0, [9]);
        for (at, (stage, exploring)) in VISIT.into_iter().enumerate() {
            rig.frame(0, lived_in(stage, exploring));
            if at == 0 {
                // As the app does when Explore opens. The field leaves, so it is left alone.
                rig.operate(lived_in(stage, exploring), focus(Id::new("map")));
            }
            let keys = rig.send(lived_in(stage, exploring), &[typed("a")]).0;
            // One side at most has the keys: the one that comes, once it is seen.
            let wanted = if exploring { stage > 0.35 } else { stage < 0.35 };
            assert_eq!(keys, vec![9; usize::from(wanted)], "at {stage}, exploring {exploring}");
        }
        assert_eq!(found(&mut rig, lived_in(0.0, false)).focused, [Id::new("field")]);
        // The map's widget starts afresh at the next visit.
        assert_eq!(found(&mut rig, lived_in(1.0, true)).focused, []);
    }

    fn white<'a>(height: impl Into<Length>) -> Element<'a, u8> {
        let background = Some(iced::Color::WHITE.into());
        let style = move |_: &Theme| container::Style { background, ..Default::default() };
        container(gap()).width(Length::Fill).height(height).style(style).into()
    }

    /// Panels full of white, or bare, on the way to Explore.
    fn painted<'a>(stage: f32, full: bool) -> Element<'a, u8> {
        let block = |height: Length| {
            if full {
                white(height)
            } else {
                gap().width(Length::Fill).height(height).into()
            }
        };
        let center = column![block(HERO_H.into()), block(Length::Fill)].spacing(space::COLUMN_GAP);
        shell(ShellProps {
            sidebar: block(Length::Fill),
            rail: block(Length::Fill),
            steps: Some((center.into(), block(Length::Fill))),
            map: Some(block(Length::Fill)),
            stage,
            exploring: true,
            scale: 1.0,
            surface: SurfaceInput::STILL,
        })
    }

    #[test]
    fn content_fades_on_its_own_panel_and_never_shows_on_another() {
        for (size, scale) in [(Size::new(1120.0, 720.0), 1.25), (Size::new(1360.0, 860.0), 1.0)] {
            let Some(mut rig) = Rig::on_gpu(size.width, size.height) else {
                eprintln!("SKIPPED: no wgpu adapter on this machine");
                return;
            };
            rig.scale = scale;
            for stage in [0.1, 0.3, 0.45, 0.7] {
                let (node, placed) = laid_out(on_the_way(stage, true), size);
                let bare = rig.frame(0, painted(stage, false));
                let (full, drawn) = passes(&mut rig, 16, painted(stage, true));
                assert_eq!(drawn, [Pass::Surface, Pass::Veils]);
                // Content keeps its size, so it may leave a part of its panel bare.
                let on_part = |slot: usize| {
                    let mut slots = placed.slots(Layout::new(&node));
                    let place = slots.find(|(live, _)| *live == slot);
                    let bounds = place.map(|(_, layout)| layout.bounds());
                    let whole = Rectangle::with_size(size);
                    let bounds = if slot == CENTER { whole } else { bounds.unwrap_or_default() };
                    let parts = placed.parts(slot).into_iter().flatten();
                    parts.filter_map(|part| part.intersection(&bounds)).collect::<Vec<_>>()
                };
                for x in (3..size.width as u32).step_by(23) {
                    for y in (3..size.height as u32).step_by(23) {
                        let at = Point::new(x as f32 / scale, y as f32 / scale);
                        let shown = |slot: usize| {
                            let inside = |part: &Rectangle| part.contains(at);
                            let edge = |part: &Rectangle| {
                                part.expand(2.0).contains(at) && !part.shrink(2.0).contains(at)
                            };
                            let parts = on_part(slot);
                            (parts.iter().any(inside), parts.iter().any(edge))
                        };
                        let slots = (0..SLOTS).filter(|slot| placed.opacity(*slot) > 0.0);
                        let near: Vec<_> = slots.map(|slot| (placed.opacity(slot), shown(slot))).collect();
                        if near.iter().any(|(_, (_, edge))| *edge) {
                            continue;
                        }
                        let on = near.iter().find(|(_, (inside, _))| *inside);
                        let opacity = on.map_or(0.0, |(opacity, _)| *opacity);
                        let (got, glass) = (full.pixel(x, y), bare.pixel(x, y));
                        for i in 0..3 {
                            let want = f32::from(glass[i]) + (255.0 - f32::from(glass[i])) * opacity;
                            assert!(
                                (f32::from(got[i]) - want).abs() <= 1.5,
                                "{size:?} x{scale} {stage} {at:?}: {got:?} on {glass:?}, not {opacity}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The first and the last frame of the way are those of the shell at rest.
    #[test]
    fn the_way_begins_and_ends_on_the_screens_at_rest() {
        let Some(mut rig) = gpu_rig() else { return };
        for stage in [0.0, 1.0] {
            let here = rig.frame(0, painted(stage, true));
            let near = rig.frame(16, painted(if stage > 0.5 { 0.9999 } else { 0.0001 }, true));
            let off = here.pixels().iter().zip(near.pixels()).filter(|(a, b)| a.abs_diff(**b) > 2).count();
            // The rims of the panels, a hundredth of a pixel away.
            assert!(off < 4000, "at {stage}: {off} channels differ");
        }
    }
}
