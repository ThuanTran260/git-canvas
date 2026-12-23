//! A mark that draws its tick when it turns good while on screen, and is the icon it is given
//! at every other time.

use iced::advanced::{layout, renderer, widget::tree, widget::Tree, Clipboard, Layout, Shell, Widget};
use iced::{mouse, window, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme};

use crate::motion::{FrameClock, Progress, MARK_STIFFNESS};
use crate::widgets::tick::draw_tick;

/// Stroke of the tick while it is drawn.
pub const TICK_WIDTH: f32 = 1.4;

struct CheckMark<'a, M> {
    icon: Element<'a, M>,
    good: bool,
    color: Color,
    still: bool,
}

/// `icon` for a check that is `good` or not; `still` keeps it from ever moving.
pub fn check_mark_over<'a, M: 'a>(
    icon: Element<'a, M>,
    good: bool,
    color: Color,
    still: bool,
) -> Element<'a, M> {
    Element::new(CheckMark { icon, good, color, still })
}

struct State {
    /// What the last frame showed.
    was: Option<bool>,
    tick: Progress,
    clock: FrameClock,
}

impl<M> Widget<M, Theme, Renderer> for CheckMark<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            was: None,
            tick: Progress::new(1.0, MARK_STIFFNESS),
            clock: FrameClock::default(),
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.icon)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.icon]);
    }

    fn size(&self) -> Size<Length> {
        self.icon.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.icon
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return;
        };
        let state = tree.state.downcast_mut::<State>();
        let dt = state.clock.dt(*now);
        state.tick.step(dt);
        if !self.good {
            state.tick.snap();
        } else if state.was == Some(false) {
            state.tick = Progress::new(0.0, MARK_STIFFNESS);
            state.tick.aim(1.0);
        }
        state.was = Some(self.good);
        if self.still || !viewport.intersects(&layout.bounds()) {
            state.tick.snap();
        }
        let moving = !state.tick.is_settled();
        state.clock.mark(*now, moving);
        if moving {
            shell.request_redraw();
        }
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
        let tick = tree.state.downcast_ref::<State>().tick;
        if tick.is_settled() {
            self.icon.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        } else {
            draw_tick(renderer, layout.bounds(), tick.value(), self.color, TICK_WIDTH);
        }
    }
}
