//! Real widgets with their real styles, drawn frame after frame by tiny-skia (or offscreen by
//! the GPU), so a test can read the pixels a transition produced.

use std::time::{Duration, Instant};

use iced::advanced::renderer::{Headless as _, Style};
use iced::advanced::widget::operation::{Operation, Outcome};
use iced::{mouse, window, Color, Element, Event, Point, Rectangle, Size};
use iced_runtime::user_interface::{Cache, State, UserInterface};

use crate::theme::{self, role};

pub struct Shot {
    rgba: Vec<u8>,
    width: u32,
    /// Whether this frame asked for another one.
    pub asks: bool,
    /// When that one is wanted.
    pub wake: window::RedrawRequest,
}

impl Shot {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * self.width + x) * 4) as usize;
        [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2]]
    }

    pub fn pixels(&self) -> &[u8] {
        &self.rgba
    }
}

/// How far two colours are apart, as the largest channel difference.
pub fn distance(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0)
}

pub struct Rig {
    renderer: iced::Renderer,
    cache: Cache,
    t0: Instant,
    pub size: Size,
    pub cursor: mouse::Cursor,
    /// Display scale the frames are drawn at; a shot has its physical pixels.
    pub scale: f32,
}

impl Rig {
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            renderer: theme::test_renderer(13.0),
            cache: Cache::new(),
            t0: Instant::now(),
            size: Size::new(width, height),
            cursor: mouse::Cursor::Unavailable,
            scale: 1.0,
        }
    }

    /// The same with the GPU renderer, drawing offscreen; `None` on a machine without an
    /// adapter.
    pub fn on_gpu(width: f32, height: f32) -> Option<Self> {
        theme::register_bundled_fonts_for_test();
        let renderer = tokio::runtime::Builder::new_current_thread()
            .build()
            .ok()?
            .block_on(iced::Renderer::new(theme::UI_FONT, iced::Pixels(13.0), Some("wgpu")))?;
        Some(Self { renderer, ..Self::new(width, height) })
    }

    /// The time of the frame drawn at `ms`.
    pub fn at(&self, ms: u64) -> Instant {
        self.t0 + Duration::from_millis(ms)
    }

    pub fn point(&mut self, x: f32, y: f32) {
        self.cursor = mouse::Cursor::Available(Point::new(x, y));
    }

    pub fn leave(&mut self) {
        self.cursor = mouse::Cursor::Unavailable;
    }

    /// Runs a widget operation on the view, following a chained one, as the runtime would.
    pub fn operate<M>(&mut self, view: Element<'_, M>, operation: impl Operation<()> + 'static) {
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(view, self.size, cache, &mut self.renderer);
        let mut next: Option<Box<dyn Operation<()>>> = Some(Box::new(operation));
        // No operation of iced chains more than once.
        for _ in 0..4 {
            let Some(mut current) = next.take() else { break };
            ui.operate(&self.renderer, current.as_mut());
            if let Outcome::Chain(chained) = current.finish() {
                next = Some(chained);
            }
        }
        self.cache = ui.into_cache();
    }

    /// Sends `events` to the view, as the runtime would; returns what was published and
    /// whether a redraw was asked for.
    pub fn send<M>(&mut self, view: Element<'_, M>, events: &[Event]) -> (Vec<M>, bool) {
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(view, self.size, cache, &mut self.renderer);
        let mut messages = Vec::new();
        let (state, _) = ui.update(
            events,
            self.cursor,
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        self.cache = ui.into_cache();
        let asks = match state {
            State::Outdated => true,
            State::Updated { redraw_request, .. } => redraw_request != window::RedrawRequest::Wait,
        };
        (messages, asks)
    }

    /// One redraw at `ms` after the start: the view is built anew, updated and drawn.
    pub fn frame<M>(&mut self, ms: u64, view: Element<'_, M>) -> Shot {
        let (_, wake) = self.draw(ms, view);
        let asks = wake != window::RedrawRequest::Wait;
        let width = (self.size.width * self.scale).round() as u32;
        let rgba = self.renderer.screenshot(
            Size::new(width, (self.size.height * self.scale).round() as u32),
            self.scale,
            Color { a: 1.0, ..role::BACKDROP_BASE },
        );
        Shot { rgba, width, asks, wake }
    }

    /// [`frame`](Self::frame) without turning what the widgets drew into pixels, which is most
    /// of its time. Returns what was published and when a redraw was asked for.
    pub fn draw<M>(&mut self, ms: u64, view: Element<'_, M>) -> (Vec<M>, window::RedrawRequest) {
        let now = self.at(ms);
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(view, self.size, cache, &mut self.renderer);
        let mut messages = Vec::new();
        let (state, _) = ui.update(
            &[Event::Window(window::Event::RedrawRequested(now))],
            self.cursor,
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        let wake = match state {
            State::Outdated => window::RedrawRequest::NextFrame,
            State::Updated { redraw_request, .. } => redraw_request,
        };
        iced::advanced::Renderer::reset(&mut self.renderer, Rectangle::with_size(self.size));
        ui.draw(
            &mut self.renderer,
            &theme::dark_theme(),
            &Style { text_color: role::LABEL },
            self.cursor,
        );
        self.cache = ui.into_cache();
        (messages, wake)
    }
}
