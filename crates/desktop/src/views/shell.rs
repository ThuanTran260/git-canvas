//! Window shell of glass columns: sidebar (or icon rail) / center / inspector, or for Explore the
//! full sidebar and one main panel.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::{window, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use crate::theme::space;
use crate::views::glass_gpu::{self, Redraw, SurfaceInput, SurfaceState, Uniforms, MAX_PANELS};
use crate::views::glass_scene::SceneCache;
use crate::widgets::veil;

pub const SIDEBAR_W: f32 = 232.0;
pub const RAIL_W: f32 = 64.0;
pub const INSPECTOR_W: f32 = 320.0;
pub const INSPECTOR_MIN_W: f32 = 300.0;
pub const RAIL_BREAKPOINT: f32 = 1280.0;
/// The inspector narrows before the center gets thinner than this.
const CENTER_MIN_W: f32 = 700.0;

// Child slots of the three columns. Only one of `SIDEBAR` and `RAIL` is live for a given width.
const SIDEBAR: usize = 0;
const RAIL: usize = 1;

/// Which columns the shell has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Columns {
    /// `[sidebar, rail, center, inspector]`; every direct child of the center is a panel.
    Three,
    /// `[sidebar, main]`, each one panel; the sidebar never becomes the rail.
    Two,
}

impl Columns {
    /// Whether the child in `slot` is on screen in a window this wide.
    fn shows(self, slot: usize, window_width: f32) -> bool {
        self == Columns::Two || slot != hidden_slot(window_width)
    }

    /// Widths of the live columns in order; unused entries are zero.
    fn widths(self, window_width: f32) -> [f32; 3] {
        if self == Columns::Two {
            let used = 2.0 * space::WINDOW_PAD + space::COLUMN_GAP + SIDEBAR_W;
            return [SIDEBAR_W, (window_width - used).max(0.0), 0.0];
        }
        let side_w = if sidebar_is_rail(window_width) {
            RAIL_W
        } else {
            SIDEBAR_W
        };
        let inspector_w = inspector_width(window_width, side_w);
        let center_w = (window_width
            - 2.0 * (space::WINDOW_PAD + space::COLUMN_GAP)
            - side_w
            - inspector_w)
            .max(0.0);
        [side_w, center_w, inspector_w]
    }
}

/// Whether the sidebar collapses to the icon rail at this window width.
pub fn sidebar_is_rail(window_width: f32) -> bool {
    window_width < RAIL_BREAKPOINT
}

fn hidden_slot(window_width: f32) -> usize {
    if sidebar_is_rail(window_width) {
        SIDEBAR
    } else {
        RAIL
    }
}

fn inspector_width(window_width: f32, side_width: f32) -> f32 {
    let center =
        window_width - 2.0 * (space::WINDOW_PAD + space::COLUMN_GAP) - side_width - INSPECTOR_W;
    if center < CENTER_MIN_W {
        INSPECTOR_MIN_W
    } else {
        INSPECTOR_W
    }
}

/// Fills the window with three glass columns over the wallpaper, choosing `rail` over
/// `sidebar` from its own width. Every direct child of `center` gets its own panel.
///
/// `scale` is the display scale the CPU glass image is rendered at; the GPU surface takes the
/// renderer's own. `surface` is what the app knows about the moving glass.
pub fn three_column<'a, M: 'a>(
    sidebar: Element<'a, M>,
    rail: Element<'a, M>,
    center: Element<'a, M>,
    inspector: Element<'a, M>,
    scale: f32,
    surface: SurfaceInput<'a>,
) -> Element<'a, M> {
    Element::new(GlassShell {
        columns: Columns::Three,
        children: vec![sidebar, rail, center, inspector],
        scale,
        surface,
    })
}

/// [`three_column`] for a screen with one wide panel: the sidebar keeps its full width at every
/// window width, and `main` takes the rest.
pub fn two_column<'a, M: 'a>(
    sidebar: Element<'a, M>,
    main: Element<'a, M>,
    scale: f32,
    surface: SurfaceInput<'a>,
) -> Element<'a, M> {
    Element::new(GlassShell {
        columns: Columns::Two,
        children: vec![sidebar, main],
        scale,
        surface,
    })
}

/// The glass panels of a laid out shell: the side columns, and each child of the center or the
/// whole main column.
fn panel_rects(columns: Columns, layout: Layout<'_>) -> impl Iterator<Item = Rectangle> + '_ {
    let mut parts = layout.children();
    let (side, center, inspector) = (parts.next(), parts.next(), parts.next());
    side.into_iter()
        .map(|side| side.bounds())
        .chain(center.into_iter().flat_map(move |center| {
            let whole = (columns == Columns::Two).then(|| center.bounds());
            let split = (columns == Columns::Three).then(|| center.children().map(|panel| panel.bounds()));
            whole.into_iter().chain(split.into_iter().flatten())
        }))
        .chain(inspector.into_iter().map(|inspector| inspector.bounds()))
}

fn panel_bounds(columns: Columns, layout: Layout<'_>) -> Vec<Rectangle> {
    panel_rects(columns, layout).collect()
}

/// The same panels without a heap allocation, for the GPU frame; extra ones are dropped.
fn panel_array(columns: Columns, layout: Layout<'_>) -> ([Rectangle; MAX_PANELS], usize) {
    let mut panels = [Rectangle::default(); MAX_PANELS];
    let mut count = 0;
    for (slot, panel) in panels.iter_mut().zip(panel_rects(columns, layout)) {
        *slot = panel;
        count += 1;
    }
    (panels, count)
}

/// What the shell keeps in its tree: the static glass for the CPU renderer, and the clock,
/// light and waves of the moving glass for the GPU one.
#[derive(Default)]
struct ShellState {
    cache: SceneCache,
    /// The wallpaper without panels, held only while it covers them.
    bare: SceneCache,
    surface: SurfaceState,
}

struct GlassShell<'a, M> {
    columns: Columns,
    /// In the slots of `columns`; the layout node has one child per live slot.
    children: Vec<Element<'a, M>>,
    scale: f32,
    surface: SurfaceInput<'a>,
}

impl<M> GlassShell<'_, M> {
    /// The pointer as the panels see it: nowhere while they are blocked.
    fn cursor_under(&self, cursor: mouse::Cursor) -> mouse::Cursor {
        if self.surface.blocked {
            mouse::Cursor::Unavailable
        } else {
            cursor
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

impl<M> Widget<M, Theme, Renderer> for GlassShell<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<ShellState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(ShellState::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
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
        let columns = self.columns;
        let height = (size.height - 2.0 * space::WINDOW_PAD).max(0.0);

        let mut x = space::WINDOW_PAD;
        let nodes = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .enumerate()
            .filter(|(slot, _)| columns.shows(*slot, size.width))
            .zip(columns.widths(size.width))
            .map(|((_, (child, state)), width)| {
                let exact = Size::new(width, height);
                let node = child
                    .as_widget_mut()
                    .layout(state, renderer, &layout::Limits::new(exact, exact))
                    .move_to(Point::new(x, space::WINDOW_PAD));
                x += width + space::COLUMN_GAP;
                node
            })
            .collect();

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
        let cover = self.surface.cover.clamp(0.0, 1.0);
        let gpu = matches!(renderer, Renderer::Primary(_));
        // Fully covered, the panels and what is on them are not drawn at all.
        if cover < 1.0 {
            let glass = gpu.then(|| {
                let (panels, count) = panel_array(self.columns, layout);
                Uniforms::new(state.surface.frame(), &panels[..count])
            });
            if let Some(uniforms) = glass {
                // The moving glass is one shader. A layer of its own keeps it under the content.
                renderer.with_layer(bounds, |renderer| {
                    glass_gpu::draw(renderer, bounds, uniforms, false);
                });
            } else {
                // Tiny-skia draws nothing for a shader: the static image stays its fallback.
                state
                    .cache
                    .draw(renderer, bounds, self.scale, panel_bounds(self.columns, layout), 1.0);
            }

            // Veils pushed above the shell since its last frame have no glass to show.
            veil::take();
            let cursor = self.cursor_under(cursor);
            // A layer of its own: the scene image would otherwise cover the content.
            renderer.with_layer(bounds, |renderer| {
                self.children
                    .iter()
                    .zip(&tree.children)
                    .enumerate()
                    .filter(|(slot, _)| self.columns.shows(*slot, bounds.width))
                    .zip(layout.children())
                    .for_each(|((_, (child, state)), layout)| {
                        child
                            .as_widget()
                            .draw(state, renderer, theme, style, layout, cursor, viewport);
                    });
            });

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
        let (columns, width) = (self.columns, layout.bounds().width);
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.children
                .iter_mut()
                .zip(&mut tree.children)
                .enumerate()
                .filter(|(slot, _)| columns.shows(*slot, width))
                .zip(layout.children())
                .for_each(|((_, (child, state)), layout)| {
                    child
                        .as_widget_mut()
                        .operate(state, layout, renderer, operation);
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
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if matches!(renderer, Renderer::Primary(_)) && layout.bounds().width > 0.0 {
            let state = tree.state.downcast_mut::<ShellState>();
            self.drive_surface(&mut state.surface, event, cursor, shell);
        }
        // Under the boot screen the widgets still keep their own time, and nothing else.
        if self.surface.blocked && !matches!(event, Event::Window(_)) {
            return;
        }
        let cursor = self.cursor_under(cursor);
        let (columns, width) = (self.columns, layout.bounds().width);
        self.children
            .iter_mut()
            .zip(&mut tree.children)
            .enumerate()
            .filter(|(slot, _)| columns.shows(*slot, width))
            .zip(layout.children())
            .for_each(|((_, (child, state)), layout)| {
                child.as_widget_mut().update(
                    state, event, layout, cursor, renderer, clipboard, shell, viewport,
                );
            });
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
        self.children
            .iter()
            .zip(&tree.children)
            .enumerate()
            .filter(|(slot, _)| self.columns.shows(*slot, layout.bounds().width))
            .zip(layout.children())
            .map(|((_, (child, state)), layout)| {
                child
                    .as_widget()
                    .mouse_interaction(state, layout, cursor, viewport, renderer)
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
        let (columns, width) = (self.columns, layout.bounds().width);
        let overlays: Vec<_> = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .enumerate()
            .filter(|(slot, _)| columns.shows(*slot, width))
            .zip(layout.children())
            .filter_map(|((_, (child, state)), layout)| {
                child
                    .as_widget_mut()
                    .overlay(state, layout, renderer, viewport, translation)
            })
            .collect();

        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use iced::widget::{button, container, space as gap};

    use super::*;
    use crate::views::glass_gpu::{tests::SUBMITTED, Pass};
    use crate::views::guide_zone::overlay_harness;
    use crate::widgets::test_rig::{Rig, Shot};
    use crate::widgets::wave_link::scroll_tracked;

    /// What `drive_surface` asks of the shell for one `RedrawRequested` at `now`.
    fn redraw_asked_after(surface: SurfaceInput<'_>, now: Instant) -> window::RedrawRequest {
        let column = GlassShell {
            columns: Columns::Three,
            children: vec![filler(0), filler(1), filler(2), filler(3)],
            scale: 1.0,
            surface,
        };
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

    fn columns<'a>() -> Element<'a, u8> {
        three_column(filler(0), filler(1), filler(2), filler(3), 1.0, SurfaceInput::STILL)
    }

    fn layout_three_column(size: Size) -> layout::Node {
        overlay_harness::layout(columns(), size)
    }

    #[test]
    fn rail_below_1280() {
        assert!(sidebar_is_rail(1279.0));
        assert!(!sidebar_is_rail(1280.0));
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
        let shell = three_column(filler(0), filler(1), center.into(), filler(3), 1.0, SurfaceInput::STILL);
        let node = overlay_harness::layout(shell, Size::new(1360.0, 860.0));
        let heights: Vec<f32> = panel_bounds(Columns::Three, Layout::new(&node))
            .iter()
            .map(|panel| panel.height)
            .collect();
        assert_eq!(heights, [836.0, 200.0, 624.0, 836.0]);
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
        let shell = three_column(filler(0), filler(1), center.into(), filler(3), 1.0, SurfaceInput::STILL);
        let node = overlay_harness::layout(shell, Size::new(1360.0, 860.0));
        let layout = Layout::new(&node);
        let (panels, count) = panel_array(Columns::Three, layout);
        let widgets = panel_bounds(Columns::Three, layout);
        assert_eq!(widgets.len(), 4);
        assert_eq!(&panels[..count], &widgets[..], "same panels, no allocation");
        for scale in [1.0_f32, 1.25, 1.5] {
            let physical = Size::new((1360.0 * scale).round(), (860.0 * scale).round());
            let bytes = Uniforms::new(&SurfaceFrame::default(), &panels[..count])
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
        two_column(filler(0), filler(1), 1.0, SurfaceInput::STILL)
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
        assert_eq!(hits, vec![0, 1]);
    }

    /// The main column is one glass panel, whatever is in it.
    #[test]
    fn two_columns_make_two_glass_panels() {
        let main = iced::widget::column![
            container(gap()).width(Length::Fill).height(200),
            container(gap()).width(Length::Fill).height(Length::Fill),
        ];
        let shell = two_column(filler(0), main.into(), 1.0, SurfaceInput::STILL);
        let node = overlay_harness::layout(shell, Size::new(1360.0, 860.0));
        let panels = panel_bounds(Columns::Two, Layout::new(&node));
        let expected: Vec<Rectangle> = node.children().iter().map(layout::Node::bounds).collect();
        assert_eq!(panels, expected);
        let (array, count) = panel_array(Columns::Two, Layout::new(&node));
        assert_eq!(&array[..count], &expected[..]);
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
        three_column(gap().into(), gap().into(), iced::widget::column![panel].into(), gap().into(), 1.0, surface)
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
                    border: iced::Border { color: iced::Color::from_rgb(1.0, 0.0, 0.0), width: 1.0, ..Default::default() },
                    ..Default::default()
                });
                let seen = if i % 2 == 0 { 1.0 } else { opacity };
                container(veil::faded(block, seen)).padding(iced::Padding::ZERO.left(i)).into()
            });
            let list = iced::widget::scrollable(iced::widget::column(blocks)).height(307).width(400);
            let center = iced::widget::column![scroll_tracked(list)];
            three_column(gap().into(), gap().into(), center.into(), gap().into(), 1.0, SurfaceInput::STILL)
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
}
