use git_canvas_core::{lang, tf};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::time::Instant;

use git_canvas_core::calendar::{find_adjacent_grid_cell, CalendarCell, CalendarGrid, GridDirection};
use iced::mouse;
use iced::widget::canvas;
use iced::{keyboard, Color, Element, Length, Point, Rectangle, Size, Theme, Vector};

use crate::cell_fx::{CellFx, CellKey, CellModifier, FxGeometry, FxShape, PaintOrigin};
use crate::motion;
use crate::refresh::DIMMED_OPACITY;
use crate::theme::{role, inset_rect_for_stroke, type_scale, UI_FONT};
use crate::widgets::wheel::wheel_notch;

pub const LEFT_LABEL_WIDTH: f32 = 34.0;
pub const TOP_LABEL_HEIGHT: f32 = 20.0;
pub const CELL_GAP: f32 = 3.0;

const CELL_RADIUS: f32 = crate::theme::radii::CELL;
const MARKER_INSET: f32 = 2.8;
/// The largest a cell grows as the front of a wave passes it, and the white it gains there.
pub const WAVE_CELL_SCALE: f32 = 1.22;
const WAVE_CELL_GLOW: f32 = 0.22;
const GLINT_WIDTH_RATIO: f32 = 0.45;
/// Sheen band width as a share of the canvas width.
const SHEEN_WIDTH_RATIO: f32 = 0.25;
const SHEEN_ALPHA: f32 = 0.06;
/// How far past the outer cells the veil's damage reaches; see `draw_veil_layer`.
const VEIL_BLEED: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatmapLayout {
    pub origin_x: f32,
    pub origin_y: f32,
    pub cell_size: f32,
    pub gap: f32,
}

impl HeatmapLayout {
    pub fn pitch(self) -> f32 {
        self.cell_size + self.gap
    }

    pub fn cell_top_left(self, week_idx: usize, day_idx: usize) -> Point {
        let pitch = self.pitch();
        Point::new(
            self.origin_x + (week_idx as f32) * pitch,
            self.origin_y + (day_idx as f32) * pitch,
        )
    }
}

pub fn compute_heatmap_layout(bounds_size: Size, week_count: usize) -> HeatmapLayout {
    let cols = week_count.max(1) as f32;
    let avail_w = (bounds_size.width - LEFT_LABEL_WIDTH - 4.0).max(cols);
    let avail_h = (bounds_size.height - TOP_LABEL_HEIGHT - 4.0).max(7.0);
    let gap = CELL_GAP;
    let max_cell_w = ((avail_w - (cols - 1.0) * gap) / cols).max(2.0);
    let max_cell_h = ((avail_h - 6.0 * gap) / 7.0).max(2.0);
    let cell_size = max_cell_w.min(max_cell_h).floor().clamp(4.0, 18.0);

    HeatmapLayout {
        origin_x: LEFT_LABEL_WIDTH.round(),
        origin_y: TOP_LABEL_HEIGHT.round(),
        cell_size,
        gap,
    }
}

/// Canvas height that holds the grid laid out at `width` with nothing left below it.
pub fn heatmap_fitted_height(width: f32, week_count: usize) -> f32 {
    // Any height beyond the largest cell lets the width alone decide the cell size.
    let cell = compute_heatmap_layout(Size::new(width, 1000.0), week_count).cell_size;
    TOP_LABEL_HEIGHT + 4.0 + 7.0 * cell + 6.0 * CELL_GAP
}

pub fn hit_test_cell(
    point: Point,
    layout: HeatmapLayout,
    week_count: usize,
) -> Option<(usize, usize)> {
    if week_count == 0 || layout.cell_size <= 0.0 || layout.gap < 0.0 {
        return None;
    }
    let rel_x = point.x - layout.origin_x;
    let rel_y = point.y - layout.origin_y;
    if rel_x < 0.0 || rel_y < 0.0 {
        return None;
    }

    let pitch = layout.pitch();
    if pitch <= 0.0 {
        return None;
    }

    let col = (rel_x / pitch).floor() as usize;
    let row = (rel_y / pitch).floor() as usize;
    if col >= week_count || row >= 7 {
        return None;
    }

    let in_cell_x = rel_x - (col as f32) * pitch;
    let in_cell_y = rel_y - (row as f32) * pitch;
    if in_cell_x < layout.cell_size && in_cell_y < layout.cell_size {
        Some((col, row))
    } else {
        None
    }
}

pub fn find_cell_coords(grid: &CalendarGrid, date: &str) -> Option<(usize, usize)> {
    for (week_idx, week) in grid.weeks.iter().enumerate() {
        for (day_idx, cell) in week.iter().enumerate() {
            if cell.date == date {
                return Some((week_idx, day_idx));
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellMarker {
    None,
    Draft,
    Pending,
}

/// A draft marker wins over a pending one; out-of-range cells carry neither.
pub fn cell_marker(cell: &CalendarCell, pending: bool) -> CellMarker {
    if !cell.in_range {
        CellMarker::None
    } else if cell.planned_count > 0 {
        CellMarker::Draft
    } else if pending {
        CellMarker::Pending
    } else {
        CellMarker::None
    }
}

/// Applies a modifier to a cell's base colour and rect (scale about the rect centre).
pub fn apply_modifier(base: Color, rect: Rectangle, m: CellModifier) -> (Color, Rectangle) {
    let fill = m.fill.unwrap_or(base);
    let w = m.white_mix.clamp(0.0, 1.0);
    let color = Color {
        r: fill.r + (1.0 - fill.r) * w,
        g: fill.g + (1.0 - fill.g) * w,
        b: fill.b + (1.0 - fill.b) * w,
        a: fill.a * m.alpha,
    };
    if m.scale == 1.0 {
        return (color, rect);
    }
    let center = rect.center();
    let size = Size::new(rect.width * m.scale, rect.height * m.scale);
    let top_left = Point::new(center.x - size.width / 2.0, center.y - size.height / 2.0);
    (color, Rectangle::new(top_left, size))
}

/// `m` for a cell the waves touch by `hit` (`WaveField::hit`): it swells and brightens on top
/// of its own effects, never past `WAVE_CELL_SCALE` because of the wave.
pub fn swell(m: CellModifier, hit: f32) -> CellModifier {
    if hit <= 0.0 {
        return m;
    }
    let scale = m.scale * (1.0 + (WAVE_CELL_SCALE - 1.0) * hit);
    CellModifier {
        scale: scale.min(m.scale.max(WAVE_CELL_SCALE)),
        glow: WAVE_CELL_GLOW * hit,
        ..m
    }
}

/// Says where the person acted, and how big what they acted on is: `cell` of the canvas at
/// `bounds`.
fn note_cell(bounds: Rectangle, layout: HeatmapLayout, cell: CellKey) {
    let corner = layout.cell_top_left(cell.0, cell.1);
    let drawn = Rectangle::new(
        motion::window_point(Point::new(bounds.x + corner.x, bounds.y + corner.y)),
        Size::new(layout.cell_size, layout.cell_size),
    );
    motion::note_place(motion::Place::PaintedCell, drawn);
    motion::note_action(drawn.center());
}

/// A running effect pool and the instant to sample it at.
#[derive(Clone, Copy)]
pub struct FxView<'a> {
    pub fx: &'a CellFx,
    pub now: Instant,
}

/// `true` while effects run, so the grid must be redrawn live every frame.
pub fn grid_is_live(fx: Option<FxView<'_>>) -> bool {
    fx.is_some_and(|view| view.fx.is_active(view.now))
}

pub fn format_cell_tooltip(cell: &CalendarCell) -> String {
    let base = tf!(
            "{}: {} có sẵn + {} nháp = {} commit", cell.date, cell.existing_count, cell.planned_count, cell.total_count;
            "{}: {} existing + {} draft = {}", cell.date, cell.existing_count, cell.planned_count, lang::plural(cell.total_count, "commit")
        );
    if !cell.in_range {
        tf!("{base} (Ngoài phạm vi)", "{base} (Out of range)")
    } else if cell.is_future {
        tf!("{base} (Tương lai)", "{base} (Future)")
    } else if cell.locked {
        tf!("{base} (Đã khóa)", "{base} (Locked)")
    } else {
        base
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OverlayCacheKey {
    hovered_cell: Option<(usize, usize)>,
    focus_active: bool,
    focused_date: Option<String>,
}

#[derive(Debug, Default)]
pub struct HeatmapCaches {
    pub grid_cache: canvas::Cache,
    pub overlay_cache: canvas::Cache,
    last_grid_key: Cell<Option<(u64, bool)>>,
    last_overlay_key: RefCell<Option<OverlayCacheKey>>,
}

impl HeatmapCaches {
    pub fn new() -> Self {
        Self::default()
    }

    fn prepare_grid(&self, grid_revision: u64, only_empty_cells: bool) {
        let next = (grid_revision, only_empty_cells);
        if self.last_grid_key.get() != Some(next) {
            self.grid_cache.clear();
            self.overlay_cache.clear();
            self.last_grid_key.set(Some(next));
        }
    }

    fn prepare_overlay(
        &self,
        hovered_cell: Option<(usize, usize)>,
        focus_active: bool,
        focused_date: Option<&str>,
    ) {
        let next = OverlayCacheKey {
            hovered_cell,
            focus_active,
            focused_date: focused_date.map(str::to_string),
        };
        let mut guard = self.last_overlay_key.borrow_mut();
        if guard.as_ref() != Some(&next) {
            self.overlay_cache.clear();
            *guard = Some(next);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragMode {
    Paint,
    Erase,
}

#[derive(Debug, Default)]
pub struct HeatmapState {
    pub drag_mode: Option<DragMode>,
    pub last_painted_date: Option<String>,
    pub hovered_cell: Option<(usize, usize)>,
    pub modifiers: keyboard::Modifiers,
}

/// Loading veil of the in-range cells while contributions are refreshed: they fade toward the
/// glass behind them, and a sheen sweeps across them under the overlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatmapVeil {
    /// `0.0` leaves the grid untouched, `1.0` dims cells to `DIMMED_OPACITY`.
    pub dim: f32,
    /// Position of the sheen band in `0..1`; `None` paints no sheen.
    pub sheen_phase: Option<f32>,
}

impl HeatmapVeil {
    pub const NONE: Self = Self {
        dim: 0.0,
        sheen_phase: None,
    };
}

pub struct HeatmapCanvas<'a, Message> {
    pub grid: &'a CalendarGrid,
    pub grid_revision: u64,
    pub only_empty_cells: bool,
    pub busy: bool,
    pub focus_active: bool,
    pub focused_date: Option<&'a str>,
    pub caches: &'a HeatmapCaches,
    /// Drawn live only while the pool is active; `None` keeps the cached grid.
    pub fx: Option<FxView<'a>>,
    /// Drawn live under the overlay; it never invalidates the grid cache.
    pub veil: HeatmapVeil,
    /// Changes always come with a `grid_revision` bump, which clears the grid cache.
    pub pending_dates: &'a BTreeSet<String>,
    pub on_paint: Box<dyn Fn(String, PaintOrigin) -> Message + 'a>,
    pub on_erase: Box<dyn Fn(String) -> Message + 'a>,
    pub on_focus_date: Box<dyn Fn(String) -> Message + 'a>,
    pub on_blur: Box<dyn Fn() -> Message + 'a>,
    pub on_adjust_cell: Box<dyn Fn(String, i32) -> Message + 'a>,
    pub on_step_brush: Box<dyn Fn(i32) -> Message + 'a>,
}

impl<'a, Message> HeatmapCanvas<'a, Message> {
    fn cell_at(&self, week_idx: usize, day_idx: usize) -> Option<&'a CalendarCell> {
        self.grid.weeks.get(week_idx).and_then(|w| w.get(day_idx))
    }

    fn find_cell_by_date(&self, date: &str) -> Option<&'a CalendarCell> {
        let (w, d) = find_cell_coords(self.grid, date)?;
        self.cell_at(w, d)
    }

    fn first_in_range_date(&self) -> Option<&'a str> {
        self.grid
            .weeks
            .iter()
            .flatten()
            .find(|c| c.in_range)
            .map(|c| c.date.as_str())
    }

    fn effective_focused_date(&self) -> Option<&'a str> {
        self.focused_date
            .filter(|date| self.find_cell_by_date(date).is_some_and(|c| c.in_range))
            .or_else(|| self.first_in_range_date())
    }
}

pub fn heatmap_canvas<'a, Message: 'a>(
    program: HeatmapCanvas<'a, Message>,
    height: f32,
) -> Element<'a, Message> {
    canvas(program)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .into()
}

impl<Message> canvas::Program<Message> for HeatmapCanvas<'_, Message> {
    type State = HeatmapState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let layout = compute_heatmap_layout(bounds.size(), self.grid.weeks.len());

        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let Some(rel_pos) = cursor.position_in(bounds) else {
                    if self.focus_active {
                        return Some(canvas::Action::publish((self.on_blur)()));
                    }
                    return None;
                };
                let Some((col, row)) = hit_test_cell(rel_pos, layout, self.grid.weeks.len()) else {
                    if self.focus_active {
                        return Some(canvas::Action::publish((self.on_blur)()));
                    }
                    return None;
                };
                let Some(cell) = self.cell_at(col, row) else {
                    if self.focus_active {
                        return Some(canvas::Action::publish((self.on_blur)()));
                    }
                    return None;
                };

                if !cell.in_range {
                    if self.focus_active {
                        return Some(canvas::Action::publish((self.on_blur)()));
                    }
                    return None;
                }

                if self.busy {
                    return Some(
                        canvas::Action::publish((self.on_focus_date)(cell.date.clone()))
                            .and_capture(),
                    );
                }

                match button {
                    mouse::Button::Left => {
                        state.drag_mode = Some(DragMode::Paint);
                        if !cell.locked {
                            state.last_painted_date = Some(cell.date.clone());
                            self.caches.overlay_cache.clear();
                            note_cell(bounds, layout, (col, row));
                            Some(
                                canvas::Action::publish((self.on_paint)(
                                    cell.date.clone(),
                                    PaintOrigin::Press,
                                ))
                                    .and_capture(),
                            )
                        } else {
                            Some(
                                canvas::Action::publish((self.on_focus_date)(cell.date.clone()))
                                    .and_capture(),
                            )
                        }
                    }
                    mouse::Button::Right => {
                        state.drag_mode = Some(DragMode::Erase);
                        if !cell.locked {
                            state.last_painted_date = Some(cell.date.clone());
                            self.caches.overlay_cache.clear();
                            Some(
                                canvas::Action::publish((self.on_erase)(cell.date.clone()))
                                    .and_capture(),
                            )
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left | mouse::Button::Right,
            )) => {
                state.drag_mode = None;
                state.last_painted_date = None;
                None
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let new_hover = cursor
                    .position_in(bounds)
                    .and_then(|pos| hit_test_cell(pos, layout, self.grid.weeks.len()));
                let hover_changed = new_hover != state.hovered_cell;
                if hover_changed {
                    state.hovered_cell = new_hover;
                    self.caches.overlay_cache.clear();
                }

                if !self.busy {
                    if let (Some(drag_mode), Some((col, row))) = (state.drag_mode, new_hover) {
                        if let Some(cell) = self.cell_at(col, row) {
                            if cell.in_range
                                && !cell.locked
                                && state.last_painted_date.as_deref() != Some(cell.date.as_str())
                            {
                                state.last_painted_date = Some(cell.date.clone());
                                let msg = match drag_mode {
                                    DragMode::Paint => {
                                        note_cell(bounds, layout, (col, row));
                                        (self.on_paint)(cell.date.clone(), PaintOrigin::Drag)
                                    }
                                    DragMode::Erase => (self.on_erase)(cell.date.clone()),
                                };
                                return Some(canvas::Action::publish(msg).and_capture());
                            }
                        }
                    }
                }

                if hover_changed {
                    Some(canvas::Action::request_redraw())
                } else {
                    None
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorLeft) => {
                state.drag_mode = None;
                state.last_painted_date = None;
                if state.hovered_cell.take().is_some() {
                    self.caches.overlay_cache.clear();
                    Some(canvas::Action::request_redraw())
                } else {
                    None
                }
            }
            canvas::Event::Window(iced::window::Event::Unfocused) => {
                state.drag_mode = None;
                state.last_painted_date = None;
                // A modifier released while another window had focus is never reported.
                state.modifiers = keyboard::Modifiers::default();
                if self.focus_active {
                    Some(canvas::Action::publish((self.on_blur)()))
                } else {
                    None
                }
            }
            canvas::Event::Keyboard(keyboard::Event::KeyPressed { key, .. })
                if self.focus_active =>
            {
                if matches!(key, keyboard::Key::Named(keyboard::key::Named::Escape)) {
                    return Some(canvas::Action::publish((self.on_blur)()).and_capture());
                }
                if matches!(key, keyboard::Key::Named(keyboard::key::Named::Tab)) {
                    return Some(canvas::Action::publish((self.on_blur)()));
                }

                let direction = match key {
                    keyboard::Key::Named(keyboard::key::Named::ArrowUp) => {
                        Some(GridDirection::Up)
                    }
                    keyboard::Key::Named(keyboard::key::Named::ArrowDown) => {
                        Some(GridDirection::Down)
                    }
                    keyboard::Key::Named(keyboard::key::Named::ArrowLeft) => {
                        Some(GridDirection::Left)
                    }
                    keyboard::Key::Named(keyboard::key::Named::ArrowRight) => {
                        Some(GridDirection::Right)
                    }
                    _ => None,
                };

                if let Some(dir) = direction {
                    if let Some(anchor) = self.effective_focused_date() {
                        if let Some(next) = find_adjacent_grid_cell(&self.grid.weeks, anchor, dir) {
                            return Some(
                                canvas::Action::publish((self.on_focus_date)(next.date.clone()))
                                    .and_capture(),
                            );
                        }
                    }
                    return Some(canvas::Action::capture());
                }

                let is_activate = matches!(
                    key,
                    keyboard::Key::Named(
                        keyboard::key::Named::Space | keyboard::key::Named::Enter
                    )
                ) || matches!(key, keyboard::Key::Character(c) if c.as_str() == " ");

                if is_activate {
                    if !self.busy {
                        if let Some(date) = self.effective_focused_date() {
                            if self
                                .find_cell_by_date(date)
                                .is_some_and(|c| c.in_range && !c.locked)
                            {
                                if let Some(cell) = find_cell_coords(self.grid, date) {
                                    note_cell(bounds, layout, cell);
                                }
                                return Some(
                                    canvas::Action::publish((self.on_paint)(
                                        date.to_string(),
                                        PaintOrigin::Keyboard,
                                    ))
                                        .and_capture(),
                                );
                            }
                        }
                    }
                    return Some(canvas::Action::capture());
                }

                None
            }
            canvas::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                None
            }
            canvas::Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let shift = state.modifiers.shift();
                if !shift && !state.modifiers.control() {
                    return None;
                }
                let rel_pos = cursor.position_in(bounds)?;
                // A held modifier claims the wheel over the canvas, so the page does not
                // scroll when there is nothing to adjust (busy, locked cell, tiny pixel scroll).
                let notch = wheel_notch(*delta);
                if self.busy || notch == 0 {
                    return Some(canvas::Action::capture());
                }

                if shift {
                    let target = hit_test_cell(rel_pos, layout, self.grid.weeks.len())
                        .and_then(|at| Some((at, self.cell_at(at.0, at.1)?)))
                        .filter(|(_, cell)| cell.in_range && !cell.is_future && !cell.locked);
                    return Some(match target {
                        Some((at, cell)) => {
                            note_cell(bounds, layout, at);
                            canvas::Action::publish((self.on_adjust_cell)(cell.date.clone(), notch))
                                .and_capture()
                        }
                        None => canvas::Action::capture(),
                    });
                }

                Some(canvas::Action::publish((self.on_step_brush)(notch)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        self.caches
            .prepare_grid(self.grid_revision, self.only_empty_cells);
        self.caches
            .prepare_overlay(state.hovered_cell, self.focus_active, self.focused_date);

        let layout = compute_heatmap_layout(bounds.size(), self.grid.weeks.len());
        let live = self.fx.filter(|view| grid_is_live(Some(*view)));
        let geo = FxGeometry {
            weeks: self.grid.weeks.len(),
            pitch_px: layout.pitch(),
            cell_px: layout.cell_size,
        };

        let affected_cells = live.and_then(|view| view.fx.modified_cells(view.now, self.grid.weeks.len()));
        // A wave reaches any cell, so the whole grid is drawn live while one is in the frame.
        // The veil fades every cell's own alpha, which the cached grid cannot do.
        let waving = motion::frame_waves_alive();
        let full_grid_live =
            waving || self.veil.dim > 0.0 || (live.is_some() && affected_cells.is_none());
        let veil_alpha = 1.0 - (1.0 - DIMMED_OPACITY) * self.veil.dim;

        let grid_geometry = if full_grid_live {
            let mut frame = canvas::Frame::new(renderer, bounds.size());
            draw_grid_layer(&mut frame, self.grid, self.pending_dates, layout, |cell| {
                let mut m = live.map_or(CellModifier::IDENTITY, |view| {
                    view.fx.modifier(view.now, cell, geo)
                });
                m.alpha *= veil_alpha;
                if !waving {
                    return m;
                }
                let centre = cell_center_point(layout, cell);
                let at = Point::new(bounds.x + centre.x, bounds.y + centre.y);
                swell(m, motion::frame_hit(motion::window_point(at)))
            });
            frame.into_geometry()
        } else {
            self.caches.grid_cache.draw(renderer, bounds.size(), |frame| {
                draw_grid_layer(frame, self.grid, self.pending_dates, layout, |_| {
                    CellModifier::IDENTITY
                });
            })
        };

        let overlay_geometry =
            self.caches
                .overlay_cache
                .draw(renderer, bounds.size(), |frame| {
                    draw_overlay_layer(
                        frame,
                        self,
                        state.hovered_cell,
                        layout,
                        bounds.size(),
                    );
                });

        let fx_geometry = live.map(|view| {
            let mut frame = canvas::Frame::new(renderer, bounds.size());
            if let Some(cells) = affected_cells.filter(|_| !full_grid_live) {
                for (week_idx, day_idx) in cells {
                    let Some(cell) = self
                        .grid
                        .weeks
                        .get(week_idx)
                        .and_then(|w| w.get(day_idx))
                    else {
                        continue;
                    };
                    if !cell.in_range {
                        continue;
                    }
                    let m = view.fx.modifier(view.now, (week_idx, day_idx), geo);
                    if m == CellModifier::IDENTITY {
                        continue;
                    }
                    let top_left = layout.cell_top_left(week_idx, day_idx);
                    if m.scale < 1.0 || m.alpha < 1.0 || m.fill.is_some() {
                        frame.fill_rectangle(
                            Point::new(top_left.x - 0.5, top_left.y - 0.5),
                            Size::new(layout.cell_size + 1.0, layout.cell_size + 1.0),
                            role::SURFACE_SOLID,
                        );
                    }
                    draw_in_range_cell(
                        &mut frame,
                        top_left,
                        layout.cell_size,
                        cell,
                        self.pending_dates.contains(&cell.date),
                        m,
                    );
                }
            }
            for shape in view.fx.shapes(view.now, geo) {
                draw_fx_shape(&mut frame, shape, layout);
            }
            frame.into_geometry()
        });

        let mut layers = vec![grid_geometry];
        if self.veil.dim > 0.0 {
            // The sheen crosses the live effects too, but never the tooltip or focus/hover rings.
            let mut frame = canvas::Frame::new(renderer, bounds.size());
            draw_veil_layer(&mut frame, self.grid, layout, bounds.size(), self.veil);
            layers.extend(fx_geometry);
            layers.push(frame.into_geometry());
            layers.push(overlay_geometry);
        } else {
            layers.push(overlay_geometry);
            layers.extend(fx_geometry);
        }
        layers
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        let Some((col, row)) = state.hovered_cell.or_else(|| {
            let layout = compute_heatmap_layout(bounds.size(), self.grid.weeks.len());
            cursor
                .position_in(bounds)
                .and_then(|pos| hit_test_cell(pos, layout, self.grid.weeks.len()))
        }) else {
            return mouse::Interaction::default();
        };

        let Some(cell) = self.cell_at(col, row) else {
            return mouse::Interaction::default();
        };

        if !cell.in_range || cell.locked || self.busy {
            mouse::Interaction::NotAllowed
        } else {
            mouse::Interaction::Pointer
        }
    }
}

fn draw_grid_layer(
    frame: &mut canvas::Frame,
    grid: &CalendarGrid,
    pending_dates: &BTreeSet<String>,
    layout: HeatmapLayout,
    modifier: impl Fn(CellKey) -> CellModifier,
) {
    for month in &grid.month_labels {
        let x = layout.origin_x + (month.week_index as f32) * layout.pitch();
        frame.fill_text(canvas::Text {
            content: month.label.clone(),
            position: Point::new(x, 3.0),
            color: role::SECONDARY_LABEL,
            size: type_scale::CAPTION2.size.into(),
            font: type_scale::CAPTION2.font,
            ..Default::default()
        });
    }

    for (day_idx, label) in [(1usize, "Mon"), (3usize, "Wed"), (5usize, "Fri")] {
        let y = layout.origin_y + (day_idx as f32) * layout.pitch() + layout.cell_size * 0.5;
        frame.fill_text(canvas::Text {
            content: label.to_string(),
            position: Point::new(2.0, y),
            color: role::SECONDARY_LABEL,
            size: type_scale::CAPTION2.size.into(),
            font: type_scale::CAPTION2.font,
            align_y: iced::alignment::Vertical::Center,
            ..Default::default()
        });
    }

    let cell_size = Size::new(layout.cell_size, layout.cell_size);
    for (week_idx, week) in grid.weeks.iter().enumerate() {
        for (day_idx, cell) in week.iter().enumerate() {
            let top_left = layout.cell_top_left(week_idx, day_idx);

            if !cell.in_range {
                let cell_rect = Rectangle::new(top_left, cell_size);
                let fill_path =
                    canvas::Path::rounded_rectangle(top_left, cell_size, CELL_RADIUS.into());
                frame.fill(&fill_path, role::BACKDROP_BASE.scale_alpha(0.4));
                let (stroke_pos, stroke_size, stroke_radius) =
                    inset_rect_for_stroke(cell_rect, CELL_RADIUS, 1.0);
                let stroke_path = canvas::Path::rounded_rectangle(
                    stroke_pos,
                    stroke_size,
                    stroke_radius.into(),
                );
                frame.stroke(
                    &stroke_path,
                    canvas::Stroke::default()
                        .with_color(role::BORDER_SOLID.scale_alpha(0.22))
                        .with_width(1.0),
                );
                continue;
            }

            let m = modifier((week_idx, day_idx));
            draw_in_range_cell(
                frame,
                top_left,
                layout.cell_size,
                cell,
                pending_dates.contains(&cell.date),
                m,
            );
        }
    }
}

fn draw_in_range_cell(
    frame: &mut canvas::Frame,
    top_left: Point,
    cell_size_px: f32,
    cell: &CalendarCell,
    is_pending: bool,
    m: CellModifier,
) {
    if m.alpha <= 0.0 {
        return;
    }
    let cell_size = Size::new(cell_size_px, cell_size_px);
    let base = role::HEAT[cell.display_level.min(4) as usize];
    let (fill_color, rect) = apply_modifier(base, Rectangle::new(top_left, cell_size), m);
    let side = rect.width;
    let cell_radius = CELL_RADIUS * m.scale.min(1.0);
    let rect_path = canvas::Path::rounded_rectangle(rect.position(), rect.size(), cell_radius.into());
    frame.fill(&rect_path, fill_color);
    // Over the fill, so that the see-through cells of an empty day brighten too.
    if m.glow > 0.0 {
        frame.fill(&rect_path, Color::WHITE.scale_alpha(m.glow * m.alpha));
    }

    let (stroke_pos, stroke_size, stroke_radius) = inset_rect_for_stroke(rect, cell_radius, 1.0);
    let stroke_path =
        canvas::Path::rounded_rectangle(stroke_pos, stroke_size, stroke_radius.into());

    let marker_at = Point::new(rect.x + side - MARKER_INSET, rect.y + MARKER_INSET);
    match cell_marker(cell, is_pending) {
        CellMarker::Draft => {
            frame.stroke(
                &stroke_path,
                canvas::Stroke::default()
                    .with_color(role::PRIMARY.scale_alpha(0.8 * m.alpha))
                    .with_width(1.0),
            );
            let dot = canvas::Path::circle(marker_at, 1.6);
            frame.fill(&dot, role::PRIMARY.scale_alpha(m.alpha));
        }
        CellMarker::Pending => {
            let stroke = canvas::Stroke::default()
                .with_color(role::SUCCESS.scale_alpha(m.alpha))
                .with_width(1.0);
            frame.stroke(&stroke_path, stroke);
            frame.stroke(&canvas::Path::circle(marker_at, 1.8), stroke);
        }
        CellMarker::None => {
            frame.stroke(
                &stroke_path,
                canvas::Stroke::default()
                    .with_color(role::BORDER_SOLID.scale_alpha(0.45 * m.alpha))
                    .with_width(1.0),
            );
        }
    }
}

/// Sweeps the sheen across the in-range cells; gaps, labels and out-of-range cells stay as
/// they are. The dim itself is the cells' alpha, so no paint covers the glass behind them.
fn draw_veil_layer(
    frame: &mut canvas::Frame,
    grid: &CalendarGrid,
    layout: HeatmapLayout,
    bounds_size: Size,
    veil: HeatmapVeil,
) {
    let cell_size = Size::new(layout.cell_size, layout.cell_size);
    // iced_tiny_skia damages a path by its exact bounds, so the anti-aliased rim of the outer
    // cells would be blended again every frame without being cleared first, and creep lighter.
    // This invisible rectangle stretches the damage past the rim.
    let first = layout.cell_top_left(0, 0);
    let last = layout.cell_top_left(grid.weeks.len().saturating_sub(1), 6);
    let from = Point::new(
        (first.x - VEIL_BLEED).max(0.0),
        (first.y - VEIL_BLEED).max(0.0),
    );
    let to = Point::new(
        (last.x + layout.cell_size + VEIL_BLEED).min(bounds_size.width),
        (last.y + layout.cell_size + VEIL_BLEED).min(bounds_size.height),
    );
    frame.fill_rectangle(
        from,
        Size::new(to.x - from.x, to.y - from.y),
        Color::TRANSPARENT,
    );
    let cells = canvas::Path::new(|path| {
        for (week_idx, week) in grid.weeks.iter().enumerate() {
            for (day_idx, cell) in week.iter().enumerate() {
                if cell.in_range {
                    let top_left = layout.cell_top_left(week_idx, day_idx);
                    path.rounded_rectangle(top_left, cell_size, CELL_RADIUS.into());
                }
            }
        }
    });
    if let Some(phase) = veil.sheen_phase {
        frame.fill(&cells, sheen_gradient(bounds_size, phase, veil.dim));
    }
}

/// A 45-degree band whose centre travels from `-0.25w` to `1.25w` as `phase` goes `0..1`.
fn sheen_gradient(size: Size, phase: f32, dim: f32) -> canvas::gradient::Linear {
    let center = Point::new(size.width * (-0.25 + 1.5 * phase), size.height / 2.0);
    // Half the gradient line, per axis, for a band this wide measured horizontally.
    let reach = size.width * SHEEN_WIDTH_RATIO / 4.0;
    let clear = Color::WHITE.scale_alpha(0.0);
    canvas::gradient::Linear::new(
        Point::new(center.x - reach, center.y - reach),
        Point::new(center.x + reach, center.y + reach),
    )
    .add_stop(0.0, clear)
    .add_stop(0.5, Color::WHITE.scale_alpha(SHEEN_ALPHA * dim))
    .add_stop(1.0, clear)
}

fn cell_center_point(layout: HeatmapLayout, cell: CellKey) -> Point {
    let top_left = layout.cell_top_left(cell.0, cell.1);
    let half = layout.cell_size / 2.0;
    Point::new(top_left.x + half, top_left.y + half)
}

fn draw_fx_shape(frame: &mut canvas::Frame, shape: FxShape, layout: HeatmapLayout) {
    match shape {
        FxShape::Ink {
            cell,
            side_px,
            radius_px,
            color,
        } => {
            let c = cell_center_point(layout, cell);
            let half = side_px / 2.0;
            let path = canvas::Path::rounded_rectangle(
                Point::new(c.x - half, c.y - half),
                Size::new(side_px, side_px),
                (radius_px).into(),
            );
            frame.fill(&path, color);
        }
        FxShape::Glint { cell, pos, alpha } => {
            let top_left = layout.cell_top_left(cell.0, cell.1);
            let band = glint_band(layout.cell_size, pos);
            if band.len() >= 3 {
                let path = canvas::Path::new(|b| {
                    b.move_to(top_left + Vector::new(band[0].x, band[0].y));
                    for p in &band[1..] {
                        b.line_to(top_left + Vector::new(p.x, p.y));
                    }
                    b.close();
                });
                frame.fill(&path, Color::WHITE.scale_alpha(alpha));
            }
        }
        FxShape::Ring {
            cell,
            outset_px,
            stroke_px,
            radius_px,
            color,
        } => {
            let top_left = layout.cell_top_left(cell.0, cell.1);
            let side = layout.cell_size + 2.0 * outset_px;
            let path = canvas::Path::rounded_rectangle(
                Point::new(top_left.x - outset_px, top_left.y - outset_px),
                Size::new(side, side),
                (radius_px).into(),
            );
            frame.stroke(
                &path,
                canvas::Stroke::default()
                    .with_color(color)
                    .with_width(stroke_px),
            );
        }
        FxShape::Particle {
            cell,
            dx,
            dy,
            size_px,
            angle_rad,
            color,
        } => {
            let c = cell_center_point(layout, cell);
            frame.with_save(|frame| {
                frame.translate(Vector::new(c.x + dx, c.y + dy));
                frame.rotate(angle_rad);
                let half = size_px / 2.0;
                frame.fill_rectangle(
                    Point::new(-half, -half),
                    Size::new(size_px, size_px),
                    color,
                );
            });
        }
        FxShape::Label {
            cell,
            text,
            dy_px,
            color,
        } => {
            let c = cell_center_point(layout, cell);
            frame.fill_text(canvas::Text {
                content: text,
                position: Point::new(c.x, c.y + dy_px),
                color,
                size: 11.0.into(),
                font: UI_FONT,
                align_x: iced::widget::text::Alignment::Center,
                align_y: iced::alignment::Vertical::Center,
                ..Default::default()
            });
        }
    }
}

/// The 135° glint band for `pos` in `0..1`, clipped analytically to the
/// `side`-px cell square (cell-local coordinates), so no renderer clip is needed.
fn glint_band(side: f32, pos: f32) -> Vec<Point> {
    let width = side * GLINT_WIDTH_RATIO;
    // The band is `lo <= x + y <= hi`, sweeping from the top-left corner to the bottom-right.
    let mid = -width / 2.0 + (2.0 * side + width) * pos;
    let (lo, hi) = (mid - width / 2.0, mid + width / 2.0);
    let square = vec![
        Point::new(0.0, 0.0),
        Point::new(side, 0.0),
        Point::new(side, side),
        Point::new(0.0, side),
    ];
    let above_lo = clip_half_plane(&square, |p| p.x + p.y - lo);
    clip_half_plane(&above_lo, |p| hi - (p.x + p.y))
}

/// Sutherland–Hodgman step: keeps the part of `poly` where `dist(p) >= 0`.
fn clip_half_plane(poly: &[Point], dist: impl Fn(Point) -> f32) -> Vec<Point> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, &a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        let (da, db) = (dist(a), dist(b));
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            let t = da / (da - db);
            out.push(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        }
    }
    out
}

fn draw_overlay_layer<Message>(
    frame: &mut canvas::Frame,
    program: &HeatmapCanvas<'_, Message>,
    hovered_cell: Option<(usize, usize)>,
    layout: HeatmapLayout,
    bounds_size: Size,
) {
    if program.focus_active {
        if let Some(date) = program.effective_focused_date() {
            if let Some((col, row)) = find_cell_coords(program.grid, date) {
                let top_left = layout.cell_top_left(col, row);
                let focus_rect = canvas::Path::rounded_rectangle(
                    Point::new(top_left.x - 1.5, top_left.y - 1.5),
                    Size::new(layout.cell_size + 3.0, layout.cell_size + 3.0),
                    3.5.into(),
                );
                frame.stroke(
                    &focus_rect,
                    canvas::Stroke::default()
                        .with_color(role::PRIMARY)
                        .with_width(2.0),
                );
            }
        }
    }

    let Some((col, row)) = hovered_cell else {
        return;
    };
    let Some(cell) = program.cell_at(col, row) else {
        return;
    };

    let top_left = layout.cell_top_left(col, row);
    let hover_rect = canvas::Path::rounded_rectangle(
        Point::new(top_left.x - 1.0, top_left.y - 1.0),
        Size::new(layout.cell_size + 2.0, layout.cell_size + 2.0),
        3.0.into(),
    );
    frame.stroke(
        &hover_rect,
        canvas::Stroke::default()
            .with_color(Color::WHITE.scale_alpha(0.9))
            .with_width(1.5),
    );

    let tooltip = format_cell_tooltip(cell);
    let max_tooltip_w = (bounds_size.width - layout.origin_x - 4.0).max(160.0);
    let tooltip_w = (tooltip.chars().count() as f32 * 6.5 + 20.0).clamp(160.0, max_tooltip_w);
    let tooltip_h = 24.0;

    let cell_center_x = top_left.x + layout.cell_size * 0.5;
    let max_x = (bounds_size.width - tooltip_w - 4.0).max(layout.origin_x);
    let tooltip_x = (cell_center_x - tooltip_w * 0.5).clamp(layout.origin_x, max_x);

    // Keep tooltip clear of the top month-label strip by placing rows 0..=2 below the cell.
    let below_y = top_left.y + layout.cell_size + 6.0;
    let above_y = top_left.y - tooltip_h - 6.0;
    let tooltip_y = if row <= 2 || above_y < layout.origin_y {
        below_y.min((bounds_size.height - tooltip_h - 2.0).max(layout.origin_y))
    } else {
        above_y
    };

    let tooltip_pos = Point::new(tooltip_x.round(), tooltip_y.round());
    let tooltip_size = Size::new(tooltip_w.round(), tooltip_h);
    let tooltip_rect = Rectangle::new(tooltip_pos, tooltip_size);
    let tooltip_path = canvas::Path::rounded_rectangle(tooltip_pos, tooltip_size, 5.0.into());
    frame.fill(&tooltip_path, role::BACKDROP_BASE.scale_alpha(0.96));
    let (tt_stroke_pos, tt_stroke_size, tt_stroke_radius) =
        inset_rect_for_stroke(tooltip_rect, 5.0, 1.0);
    let tooltip_stroke_path =
        canvas::Path::rounded_rectangle(tt_stroke_pos, tt_stroke_size, tt_stroke_radius.into());
    frame.stroke(
        &tooltip_stroke_path,
        canvas::Stroke::default()
            .with_color(role::BORDER_SOLID)
            .with_width(1.0),
    );
    frame.fill_text(canvas::Text {
        content: tooltip,
        position: Point::new(tooltip_pos.x + 10.0, tooltip_pos.y + tooltip_h * 0.5),
        color: role::LABEL,
        size: 11.5.into(),
        font: UI_FONT,
        align_y: iced::alignment::Vertical::Center,
        ..Default::default()
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn sample_layout() -> HeatmapLayout {
        HeatmapLayout {
            origin_x: 34.0,
            origin_y: 20.0,
            cell_size: 12.0,
            gap: 3.0,
        }
    }

    #[test]
    fn hit_test_cell_detects_cell_centers() {
        let layout = sample_layout();
        // Cell (0, 0) center: (34 + 6, 20 + 6) = (40, 26)
        assert_eq!(hit_test_cell(Point::new(40.0, 26.0), layout, 53), Some((0, 0)));

        // Cell (12, 4) center: pitch = 15
        let x12 = 34.0 + 12.0 * 15.0 + 6.0;
        let y4 = 20.0 + 4.0 * 15.0 + 6.0;
        assert_eq!(hit_test_cell(Point::new(x12, y4), layout, 53), Some((12, 4)));

        // Last cell (52, 6) center
        let x52 = 34.0 + 52.0 * 15.0 + 6.0;
        let y6 = 20.0 + 6.0 * 15.0 + 6.0;
        assert_eq!(hit_test_cell(Point::new(x52, y6), layout, 53), Some((52, 6)));
    }

    #[test]
    fn hit_test_cell_misses_in_gaps_and_axis_labels_and_out_of_bounds() {
        let layout = sample_layout();
        // Left axis labels (weekday Mon/Wed/Fri)
        assert_eq!(hit_test_cell(Point::new(15.0, 26.0), layout, 53), None);
        // Top axis labels (month Jan/Feb)
        assert_eq!(hit_test_cell(Point::new(40.0, 10.0), layout, 53), None);
        // Negative coordinates
        assert_eq!(hit_test_cell(Point::new(-5.0, -5.0), layout, 53), None);

        // Horizontal gap between col 0 [34..46) and col 1 [49..61)
        assert_eq!(hit_test_cell(Point::new(47.0, 26.0), layout, 53), None);
        // Vertical gap between row 2 [50..62) and row 3 [65..77)
        assert_eq!(hit_test_cell(Point::new(40.0, 63.0), layout, 53), None);

        // Beyond week_count
        let x53 = 34.0 + 53.0 * 15.0 + 6.0;
        assert_eq!(hit_test_cell(Point::new(x53, 26.0), layout, 53), None);
        // Beyond 7 rows
        let y7 = 20.0 + 7.0 * 15.0 + 6.0;
        assert_eq!(hit_test_cell(Point::new(40.0, y7), layout, 53), None);
        // Zero week_count
        assert_eq!(hit_test_cell(Point::new(40.0, 26.0), layout, 0), None);
    }

    #[test]
    fn format_cell_tooltip_includes_vietnamese_counts_and_lock_reasons() {
        let editable = CalendarCell {
            date: "2026-05-10".to_string(),
            day_of_week: 0,
            in_range: true,
            is_future: false,
            existing_count: 2,
            existing_level: 1,
            planned_count: 3,
            total_count: 5,
            display_level: 3,
            locked: false,
        };
        assert_eq!(
            format_cell_tooltip(&editable),
            "2026-05-10: 2 có sẵn + 3 nháp = 5 commit"
        );

        let locked = CalendarCell {
            locked: true,
            ..editable.clone()
        };
        assert!(format_cell_tooltip(&locked).ends_with("(Đã khóa)"));

        let future = CalendarCell {
            is_future: true,
            locked: true,
            ..editable.clone()
        };
        assert!(format_cell_tooltip(&future).ends_with("(Tương lai)"));

        let out_of_range = CalendarCell {
            in_range: false,
            locked: true,
            ..editable
        };
        assert!(format_cell_tooltip(&out_of_range).ends_with("(Ngoài phạm vi)"));
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum TestMsg {
        Paint(String, PaintOrigin),
        Erase(String),
        Focus(String),
        Blur,
        AdjustCell(String, i32),
        StepBrush(i32),
    }

    static NO_PENDING: BTreeSet<String> = BTreeSet::new();

    fn test_grid_2025() -> CalendarGrid {
        use std::collections::BTreeMap;
        use chrono::NaiveDate;
        use git_canvas_core::calendar::{build_calendar_grid, YearOption};

        build_calendar_grid(
            YearOption::Specific(2025),
            NaiveDate::from_ymd_opt(2026, 1, 1).expect("valid test date"),
            &BTreeMap::new(),
            &BTreeMap::new(),
            false,
        )
    }

    fn key_pressed_event(named: keyboard::key::Named) -> canvas::Event {
        let code = match named {
            keyboard::key::Named::Tab => keyboard::key::Code::Tab,
            keyboard::key::Named::Escape => keyboard::key::Code::Escape,
            keyboard::key::Named::ArrowDown => keyboard::key::Code::ArrowDown,
            _ => keyboard::key::Code::Space,
        };
        canvas::Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(named),
            modified_key: keyboard::Key::Named(named),
            physical_key: keyboard::key::Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn outside_click_unfocused_tab_and_escape_clear_focus_without_swallowing_clicks() {
        use iced::widget::canvas::Program;

        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(860.0, 168.0));

        let make_program = |focus_active: bool, focused_date: Option<&'static str>| HeatmapCanvas {
            grid: &grid,
            grid_revision: 1,
            only_empty_cells: false,
            busy: false,
            focus_active,
            focused_date,
            caches: &caches,
            fx: None,
            veil: HeatmapVeil::NONE,
            pending_dates: &NO_PENDING,
            on_paint: Box::new(TestMsg::Paint),
            on_erase: Box::new(TestMsg::Erase),
            on_focus_date: Box::new(TestMsg::Focus),
            on_blur: Box::new(|| TestMsg::Blur),
            on_adjust_cell: Box::new(TestMsg::AdjustCell),
            on_step_brush: Box::new(TestMsg::StepBrush),
        };

        let mut state = HeatmapState::default();

        // Outside click while unfocused does nothing
        assert!(make_program(false, Some("2025-01-01"))
            .update(
                &mut state,
                &canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                bounds,
                mouse::Cursor::Available(Point::new(900.0, 220.0)),
            )
            .is_none());

        // Outside click while focused publishes Blur WITHOUT capturing so sibling widgets receive click
        let action = make_program(true, Some("2025-01-01"))
            .update(
                &mut state,
                &canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                bounds,
                mouse::Cursor::Available(Point::new(900.0, 220.0)),
            )
            .expect("outside click must emit blur");
        let (msg, _, status) = action.into_inner();
        assert_eq!(msg, Some(TestMsg::Blur));
        assert_eq!(status, iced::event::Status::Ignored);

        // Tab blurs without capturing so focus traversal advances
        let tab_action = make_program(true, Some("2025-01-01"))
            .update(
                &mut state,
                &key_pressed_event(keyboard::key::Named::Tab),
                bounds,
                mouse::Cursor::Unavailable,
            )
            .expect("tab must emit blur");
        let (tab_msg, _, tab_status) = tab_action.into_inner();
        assert_eq!(tab_msg, Some(TestMsg::Blur));
        assert_eq!(tab_status, iced::event::Status::Ignored);

        // Escape blurs and captures
        let esc_action = make_program(true, Some("2025-01-01"))
            .update(
                &mut state,
                &key_pressed_event(keyboard::key::Named::Escape),
                bounds,
                mouse::Cursor::Unavailable,
            )
            .expect("escape must emit blur");
        let (esc_msg, _, esc_status) = esc_action.into_inner();
        assert_eq!(esc_msg, Some(TestMsg::Blur));
        assert_eq!(esc_status, iced::event::Status::Captured);

        // Window unfocused resets drag state and emits blur
        state.drag_mode = Some(DragMode::Paint);
        state.last_painted_date = Some("2025-01-01".to_string());
        let blur_action = make_program(true, Some("2025-01-01"))
            .update(
                &mut state,
                &canvas::Event::Window(iced::window::Event::Unfocused),
                bounds,
                mouse::Cursor::Unavailable,
            )
            .expect("window unfocused must emit blur");
        let (blur_msg, _, _) = blur_action.into_inner();
        assert_eq!(blur_msg, Some(TestMsg::Blur));
        assert!(state.drag_mode.is_none());
        assert!(state.last_painted_date.is_none());
    }

    #[test]
    fn stale_focused_date_from_other_year_falls_back_to_first_in_range_on_arrow_nav() {
        use iced::widget::canvas::Program;

        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(860.0, 168.0));
        let mut state = HeatmapState::default();

        let program = HeatmapCanvas {
            grid: &grid,
            grid_revision: 1,
            only_empty_cells: false,
            busy: false,
            focus_active: true,
            focused_date: Some("2024-06-15"),
            caches: &caches,
            fx: None,
            veil: HeatmapVeil::NONE,
            pending_dates: &NO_PENDING,
            on_paint: Box::new(TestMsg::Paint),
            on_erase: Box::new(TestMsg::Erase),
            on_focus_date: Box::new(TestMsg::Focus),
            on_blur: Box::new(|| TestMsg::Blur),
            on_adjust_cell: Box::new(TestMsg::AdjustCell),
            on_step_brush: Box::new(TestMsg::StepBrush),
        };

        // 2025-01-01 is the first in-range cell; ArrowDown moves to 2025-01-02
        let action = program
            .update(
                &mut state,
                &key_pressed_event(keyboard::key::Named::ArrowDown),
                bounds,
                mouse::Cursor::Unavailable,
            )
            .expect("arrow down should navigate from fallback first_in_range_date");
        let (msg, _, status) = action.into_inner();
        assert_eq!(msg, Some(TestMsg::Focus("2025-01-02".to_string())));
        assert_eq!(status, iced::event::Status::Captured);
    }

    const WHEEL_BOUNDS: Rectangle = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 860.0,
        height: 168.0,
    };

    fn wheel_program<'a>(
        grid: &'a CalendarGrid,
        caches: &'a HeatmapCaches,
        busy: bool,
    ) -> HeatmapCanvas<'a, TestMsg> {
        HeatmapCanvas {
            grid,
            grid_revision: 1,
            only_empty_cells: false,
            busy,
            focus_active: false,
            focused_date: None,
            caches,
            fx: None,
            veil: HeatmapVeil::NONE,
            pending_dates: &NO_PENDING,
            on_paint: Box::new(TestMsg::Paint),
            on_erase: Box::new(TestMsg::Erase),
            on_focus_date: Box::new(TestMsg::Focus),
            on_blur: Box::new(|| TestMsg::Blur),
            on_adjust_cell: Box::new(TestMsg::AdjustCell),
            on_step_brush: Box::new(TestMsg::StepBrush),
        }
    }

    fn cell_center(grid: &CalendarGrid, week: usize, day: usize) -> Point {
        let layout = compute_heatmap_layout(WHEEL_BOUNDS.size(), grid.weeks.len());
        let tl = layout.cell_top_left(week, day);
        Point::new(tl.x + layout.cell_size / 2.0, tl.y + layout.cell_size / 2.0)
    }

    fn first_editable(grid: &CalendarGrid) -> (usize, usize) {
        for (w, week) in grid.weeks.iter().enumerate() {
            for (d, c) in week.iter().enumerate() {
                if c.in_range && !c.locked && !c.is_future {
                    return (w, d);
                }
            }
        }
        panic!("grid has no editable cell");
    }

    fn lines_wheel(x: f32, y: f32) -> canvas::Event {
        canvas::Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x, y },
        })
    }

    fn run_wheel(
        program: &HeatmapCanvas<'_, TestMsg>,
        state: &mut HeatmapState,
        event: &canvas::Event,
        at: Point,
    ) -> Option<(TestMsg, iced::event::Status)> {
        use iced::widget::canvas::Program;
        program
            .update(state, event, WHEEL_BOUNDS, mouse::Cursor::Available(at))
            .and_then(|a| {
                let (msg, _, status) = a.into_inner();
                msg.map(|msg| (msg, status))
            })
    }

    /// Capture status of whatever action the wheel produced, published or not.
    fn wheel_status(
        program: &HeatmapCanvas<'_, TestMsg>,
        state: &mut HeatmapState,
        event: &canvas::Event,
        at: Point,
    ) -> Option<iced::event::Status> {
        use iced::widget::canvas::Program;
        program
            .update(state, event, WHEEL_BOUNDS, mouse::Cursor::Available(at))
            .map(|a| a.into_inner().2)
    }

    #[test]
    fn held_modifier_wheel_is_captured_even_when_nothing_changes() {
        use iced::event::Status::Captured;

        let mut grid = test_grid_2025();
        let (w, d) = first_editable(&grid);
        assert!(w + 1 < grid.weeks.len());
        grid.weeks[w + 1][d].locked = true;
        let caches = HeatmapCaches::new();
        let editable = cell_center(&grid, w, d);
        let locked = cell_center(&grid, w + 1, d);
        let layout = compute_heatmap_layout(WHEEL_BOUNDS.size(), grid.weeks.len());
        let tl = layout.cell_top_left(w, d);
        let gap = Point::new(tl.x + layout.cell_size + layout.gap / 2.0, tl.y + 1.0);
        let small_pixels = canvas::Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 5.0 },
        });
        let both = keyboard::Modifiers::SHIFT | keyboard::Modifiers::CTRL;
        let free = wheel_program(&grid, &caches, false);
        let busy = wheel_program(&grid, &caches, true);

        let cases: [(&HeatmapCanvas<'_, TestMsg>, _, &canvas::Event, Point); 7] = [
            (&free, keyboard::Modifiers::SHIFT, &lines_wheel(0.0, 1.0), locked),
            (&free, keyboard::Modifiers::SHIFT, &lines_wheel(0.0, 1.0), gap),
            (&free, keyboard::Modifiers::SHIFT, &small_pixels, editable),
            (&free, keyboard::Modifiers::CTRL, &small_pixels, editable),
            (&free, both, &lines_wheel(0.0, 1.0), locked),
            (&busy, keyboard::Modifiers::SHIFT, &lines_wheel(0.0, 1.0), editable),
            (&busy, keyboard::Modifiers::CTRL, &lines_wheel(0.0, 1.0), editable),
        ];
        for (index, (program, modifiers, event, at)) in cases.into_iter().enumerate() {
            let mut state = HeatmapState {
                modifiers,
                ..HeatmapState::default()
            };
            assert_eq!(
                wheel_status(program, &mut state, event, at),
                Some(Captured),
                "case {index} must keep the page from scrolling"
            );
            assert!(
                run_wheel(program, &mut state, event, at).is_none(),
                "case {index} must not publish"
            );
        }

        // Outside the canvas, or with no modifier held, the wheel still scrolls the page.
        let mut shift = HeatmapState {
            modifiers: keyboard::Modifiers::SHIFT,
            ..HeatmapState::default()
        };
        let outside = Point::new(WHEEL_BOUNDS.width + 50.0, 5.0);
        assert_eq!(
            wheel_status(&free, &mut shift, &lines_wheel(0.0, 1.0), outside),
            None
        );
        let mut plain = HeatmapState::default();
        assert_eq!(
            wheel_status(&busy, &mut plain, &lines_wheel(0.0, 1.0), editable),
            None
        );
    }

    #[test]
    fn shift_wheel_adjusts_hovered_cell() {
        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let (w, d) = first_editable(&grid);
        let date = grid.weeks[w][d].date.clone();
        let at = cell_center(&grid, w, d);
        let program = wheel_program(&grid, &caches, false);
        let mut state = HeatmapState {
            modifiers: keyboard::Modifiers::SHIFT,
            ..HeatmapState::default()
        };

        let up = run_wheel(&program, &mut state, &lines_wheel(0.0, 1.0), at);
        assert_eq!(
            up,
            Some((TestMsg::AdjustCell(date.clone(), 1), iced::event::Status::Captured))
        );
        let down = run_wheel(&program, &mut state, &lines_wheel(0.0, -3.0), at);
        assert_eq!(
            down,
            Some((TestMsg::AdjustCell(date.clone(), -1), iced::event::Status::Captured))
        );
        let pixels = canvas::Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 45.0 },
        });
        let px = run_wheel(&program, &mut state, &pixels, at);
        assert_eq!(
            px,
            Some((TestMsg::AdjustCell(date, 1), iced::event::Status::Captured))
        );
    }

    #[test]
    fn small_pixel_scroll_is_ignored_like_the_toolbar() {
        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let (w, d) = first_editable(&grid);
        let at = cell_center(&grid, w, d);
        let program = wheel_program(&grid, &caches, false);
        let small = canvas::Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 24.0 },
        });
        for modifiers in [keyboard::Modifiers::SHIFT, keyboard::Modifiers::CTRL] {
            let mut state = HeatmapState {
                modifiers,
                ..HeatmapState::default()
            };
            assert!(run_wheel(&program, &mut state, &small, at).is_none());
        }
    }

    #[test]
    fn window_unfocused_resets_modifiers() {
        use iced::widget::canvas::Program;
        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let (w, d) = first_editable(&grid);
        let at = cell_center(&grid, w, d);
        let program = wheel_program(&grid, &caches, false);
        let mut state = HeatmapState {
            modifiers: keyboard::Modifiers::SHIFT,
            ..HeatmapState::default()
        };

        let action = program.update(
            &mut state,
            &canvas::Event::Window(iced::window::Event::Unfocused),
            WHEEL_BOUNDS,
            mouse::Cursor::Unavailable,
        );
        assert!(action.is_none());
        assert_eq!(state.modifiers, keyboard::Modifiers::empty());
        // A Shift released outside the app must not keep adjusting cells.
        assert!(program
            .update(
                &mut state,
                &lines_wheel(0.0, 1.0),
                WHEEL_BOUNDS,
                mouse::Cursor::Available(at),
            )
            .is_none());
    }

    #[test]
    fn shift_wheel_uses_horizontal_delta_when_vertical_is_zero() {
        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let (w, d) = first_editable(&grid);
        let date = grid.weeks[w][d].date.clone();
        let at = cell_center(&grid, w, d);
        let program = wheel_program(&grid, &caches, false);
        let mut state = HeatmapState {
            modifiers: keyboard::Modifiers::SHIFT,
            ..HeatmapState::default()
        };

        let right = run_wheel(&program, &mut state, &lines_wheel(2.0, 0.0), at);
        assert_eq!(
            right,
            Some((TestMsg::AdjustCell(date.clone(), 1), iced::event::Status::Captured))
        );
        let left = run_wheel(&program, &mut state, &lines_wheel(-2.0, 0.0), at);
        assert_eq!(
            left,
            Some((TestMsg::AdjustCell(date, -1), iced::event::Status::Captured))
        );
        assert!(run_wheel(&program, &mut state, &lines_wheel(0.0, 0.0), at).is_none());
    }

    #[test]
    fn shift_wheel_ignores_locked_future_and_out_of_range_cells() {
        let mut grid = test_grid_2025();
        let (w, d) = first_editable(&grid);
        assert!(w + 2 < grid.weeks.len(), "grid too short for the test cells");
        let (w2, d2) = (w + 1, d);
        let (w3, d3) = (w + 2, d);
        grid.weeks[w][d].locked = true;
        grid.weeks[w2][d2].is_future = true;
        grid.weeks[w3][d3].in_range = false;
        let caches = HeatmapCaches::new();
        let program = wheel_program(&grid, &caches, false);
        let mut state = HeatmapState {
            modifiers: keyboard::Modifiers::SHIFT,
            ..HeatmapState::default()
        };

        for (cw, cd) in [(w, d), (w2, d2), (w3, d3)] {
            let at = cell_center(&grid, cw, cd);
            assert!(run_wheel(&program, &mut state, &lines_wheel(0.0, 1.0), at).is_none());
        }
        // Cursor in the gap between cells hits no cell at all.
        let layout = compute_heatmap_layout(WHEEL_BOUNDS.size(), grid.weeks.len());
        let tl = layout.cell_top_left(w, d);
        let gap = Point::new(tl.x + layout.cell_size + layout.gap / 2.0, tl.y + 1.0);
        assert!(run_wheel(&program, &mut state, &lines_wheel(0.0, 1.0), gap).is_none());
    }

    #[test]
    fn ctrl_wheel_steps_brush() {
        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let (w, d) = first_editable(&grid);
        let at = cell_center(&grid, w, d);
        let program = wheel_program(&grid, &caches, false);
        let mut state = HeatmapState {
            modifiers: keyboard::Modifiers::CTRL,
            ..HeatmapState::default()
        };

        let up = run_wheel(&program, &mut state, &lines_wheel(0.0, 2.0), at);
        assert_eq!(
            up,
            Some((TestMsg::StepBrush(1), iced::event::Status::Captured))
        );
        let down = run_wheel(&program, &mut state, &lines_wheel(0.0, -1.0), at);
        assert_eq!(
            down,
            Some((TestMsg::StepBrush(-1), iced::event::Status::Captured))
        );
    }

    #[test]
    fn plain_wheel_is_not_captured() {
        use iced::widget::canvas::Program;
        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let (w, d) = first_editable(&grid);
        let at = cell_center(&grid, w, d);
        let program = wheel_program(&grid, &caches, false);
        let mut state = HeatmapState::default();

        assert!(program
            .update(
                &mut state,
                &lines_wheel(0.0, 1.0),
                WHEEL_BOUNDS,
                mouse::Cursor::Available(at),
            )
            .is_none());
    }

    #[test]
    fn wheel_ignored_while_busy() {
        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let (w, d) = first_editable(&grid);
        let at = cell_center(&grid, w, d);
        let program = wheel_program(&grid, &caches, true);

        for modifiers in [keyboard::Modifiers::SHIFT, keyboard::Modifiers::CTRL] {
            let mut state = HeatmapState {
                modifiers,
                ..HeatmapState::default()
            };
            assert!(run_wheel(&program, &mut state, &lines_wheel(0.0, 1.0), at).is_none());
        }
    }

    #[test]
    fn modifiers_changed_updates_state() {
        use iced::widget::canvas::Program;
        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let program = wheel_program(&grid, &caches, false);
        let mut state = HeatmapState::default();

        let _ = program.update(
            &mut state,
            &canvas::Event::Keyboard(keyboard::Event::ModifiersChanged(
                keyboard::Modifiers::SHIFT,
            )),
            WHEEL_BOUNDS,
            mouse::Cursor::Unavailable,
        );
        assert_eq!(state.modifiers, keyboard::Modifiers::SHIFT);
    }

    fn published(action: Option<canvas::Action<TestMsg>>) -> Option<TestMsg> {
        action.and_then(|a| a.into_inner().0)
    }

    #[test]
    fn press_drag_and_keyboard_report_paint_origin() {
        use iced::widget::canvas::Program;

        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let (w, d) = first_editable(&grid);
        assert!(w + 1 < grid.weeks.len());
        let date = grid.weeks[w][d].date.clone();
        let next = grid.weeks[w + 1][d].date.clone();
        let program = wheel_program(&grid, &caches, false);
        let mut state = HeatmapState::default();

        let press = program.update(
            &mut state,
            &canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            WHEEL_BOUNDS,
            mouse::Cursor::Available(cell_center(&grid, w, d)),
        );
        assert_eq!(
            published(press),
            Some(TestMsg::Paint(date.clone(), PaintOrigin::Press))
        );

        let at = cell_center(&grid, w + 1, d);
        let drag = program.update(
            &mut state,
            &canvas::Event::Mouse(mouse::Event::CursorMoved { position: at }),
            WHEEL_BOUNDS,
            mouse::Cursor::Available(at),
        );
        assert_eq!(published(drag), Some(TestMsg::Paint(next, PaintOrigin::Drag)));

        let focused = HeatmapCanvas {
            focus_active: true,
            focused_date: Some(date.as_str()),
            ..wheel_program(&grid, &caches, false)
        };
        let key = focused.update(
            &mut HeatmapState::default(),
            &key_pressed_event(keyboard::key::Named::Space),
            WHEEL_BOUNDS,
            mouse::Cursor::Unavailable,
        );
        assert_eq!(
            published(key),
            Some(TestMsg::Paint(date.clone(), PaintOrigin::Keyboard))
        );
    }

    #[test]
    fn cell_marker_prefers_draft_and_needs_range() {
        let grid = test_grid_2025();
        let (w, d) = first_editable(&grid);
        let base = grid.weeks[w][d].clone();
        let draft = CalendarCell {
            planned_count: 2,
            ..base.clone()
        };
        assert_eq!(cell_marker(&draft, true), CellMarker::Draft);
        assert_eq!(cell_marker(&base, true), CellMarker::Pending);
        assert_eq!(cell_marker(&base, false), CellMarker::None);
        let out_of_range = CalendarCell {
            in_range: false,
            ..base
        };
        assert_eq!(cell_marker(&out_of_range, true), CellMarker::None);
    }

    #[test]
    fn apply_modifier_scales_whitens_and_overrides() {
        let rect = Rectangle::new(Point::new(10.0, 10.0), Size::new(12.0, 12.0));
        let black = Color::BLACK;

        let (color, scaled) = apply_modifier(
            black,
            rect,
            CellModifier {
                scale: 1.5,
                ..CellModifier::IDENTITY
            },
        );
        assert_eq!(color, black);
        assert_eq!(
            scaled,
            Rectangle::new(Point::new(7.0, 7.0), Size::new(18.0, 18.0))
        );

        let (whitened, same) = apply_modifier(
            black,
            rect,
            CellModifier {
                white_mix: 0.5,
                ..CellModifier::IDENTITY
            },
        );
        assert_eq!(whitened, Color::from_rgb(0.5, 0.5, 0.5));
        assert_eq!(same, rect);

        let override_color = Color::from_rgb(0.2, 0.4, 0.6);
        let (filled, _) = apply_modifier(
            black,
            rect,
            CellModifier {
                fill: Some(override_color),
                ..CellModifier::IDENTITY
            },
        );
        assert_eq!(filled, override_color);

        let (faded, _) = apply_modifier(
            black,
            rect,
            CellModifier {
                alpha: 0.5,
                ..CellModifier::IDENTITY
            },
        );
        assert_eq!(faded, Color { a: 0.5, ..black });

        assert_eq!(
            apply_modifier(black, rect, CellModifier::IDENTITY),
            (black, rect)
        );
    }

    #[test]
    fn grid_live_only_while_effects_run() {
        let now = Instant::now();
        assert!(!grid_is_live(None));

        let mut fx = CellFx::new(7);
        assert!(!grid_is_live(Some(FxView { fx: &fx, now })));

        fx.spawn_paint(now, (0, 3), 0, 2, PaintOrigin::Press);
        assert!(grid_is_live(Some(FxView { fx: &fx, now })));
        let later = now + Duration::from_millis(700);
        assert!(!grid_is_live(Some(FxView { fx: &fx, now: later })));
    }

    #[test]
    fn glint_band_stays_inside_the_cell() {
        let side = 12.0;
        let mid = glint_band(side, 0.5);
        assert!(mid.len() >= 3, "a mid-sweep glint must cover part of the cell");
        for p in &mid {
            assert!((0.0..=side).contains(&p.x) && (0.0..=side).contains(&p.y));
        }
        assert!(polygon_area(&mid) > 1.0);
        // At the ends of the sweep the band only touches a corner: nothing visible.
        assert!(polygon_area(&glint_band(side, 0.0)) < 1e-4);
        assert!(polygon_area(&glint_band(side, 1.0)) < 1e-4);
    }

    fn polygon_area(poly: &[Point]) -> f32 {
        let n = poly.len();
        let twice: f32 = (0..n)
            .map(|i| {
                let (a, b) = (poly[i], poly[(i + 1) % n]);
                a.x * b.y - b.x * a.y
            })
            .sum();
        twice.abs() / 2.0
    }

    #[test]
    fn compute_heatmap_layout_snaps_cell_size_and_origin_to_integer_pixels() {
        for size in [
            Size::new(860.0, 168.0),
            Size::new(911.3, 185.7),
            Size::new(1243.8, 211.2),
        ] {
            let layout = compute_heatmap_layout(size, 53);
            assert_eq!(layout.cell_size, layout.cell_size.floor());
            assert_eq!(layout.origin_x, layout.origin_x.round());
            assert_eq!(layout.origin_y, layout.origin_y.round());
        }
    }

    #[test]
    fn every_way_of_painting_says_which_cell_it_acted_on() {
        use iced::widget::canvas::Program;

        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let (w, d) = first_editable(&grid);
        // A canvas that does not start at the window's corner.
        let bounds = Rectangle { x: 40.0, y: 70.0, ..WHEEL_BOUNDS };
        let on_screen = |week| cell_center(&grid, week, d) + Vector::new(bounds.x, bounds.y);
        let program = wheel_program(&grid, &caches, false);
        let mut state = HeatmapState::default();
        let run = |program: &HeatmapCanvas<'_, TestMsg>,
                       state: &mut HeatmapState,
                       event: canvas::Event,
                       at: Point| {
            motion::take_action();
            let _ = program.update(state, &event, bounds, mouse::Cursor::Available(at));
            motion::take_action()
        };
        let press = |button| canvas::Event::Mouse(mouse::Event::ButtonPressed(button));
        let moved = |at| canvas::Event::Mouse(mouse::Event::CursorMoved { position: at });

        // And how big it is, for the square that flies off it.
        let side = compute_heatmap_layout(bounds.size(), grid.weeks.len()).cell_size;
        let painted = |week| {
            let at = on_screen(week) - Vector::new(side / 2.0, side / 2.0);
            Some(Rectangle::new(at, Size::new(side, side)))
        };

        let got = run(&program, &mut state, press(mouse::Button::Left), on_screen(w));
        assert_eq!(got, Some(on_screen(w)), "press");
        assert_eq!(motion::place(motion::Place::PaintedCell), painted(w), "press");
        let got = run(&program, &mut state, moved(on_screen(w + 1)), on_screen(w + 1));
        assert_eq!(got, Some(on_screen(w + 1)), "drag");
        assert_eq!(motion::place(motion::Place::PaintedCell), painted(w + 1), "drag");

        let date = grid.weeks[w][d].date.clone();
        let focused = HeatmapCanvas {
            focus_active: true,
            focused_date: Some(date.as_str()),
            ..wheel_program(&grid, &caches, false)
        };
        let space = key_pressed_event(keyboard::key::Named::Space);
        let got = run(&focused, &mut HeatmapState::default(), space, Point::ORIGIN);
        assert_eq!(got, Some(on_screen(w)), "keyboard");
        assert_eq!(motion::place(motion::Place::PaintedCell), painted(w), "keyboard");

        let mut shift = HeatmapState { modifiers: keyboard::Modifiers::SHIFT, ..HeatmapState::default() };
        let got = run(&program, &mut shift, lines_wheel(0.0, 1.0), on_screen(w + 1));
        assert_eq!(got, Some(on_screen(w + 1)), "wheel");

        // Erasing, and pressing what cannot be painted, say nothing.
        let mut fresh = HeatmapState::default();
        assert_eq!(run(&program, &mut fresh, press(mouse::Button::Right), on_screen(w)), None);
        assert_eq!(run(&program, &mut fresh, moved(on_screen(w + 1)), on_screen(w + 1)), None);
        let busy = wheel_program(&grid, &caches, true);
        assert_eq!(run(&busy, &mut HeatmapState::default(), press(mouse::Button::Left), on_screen(w)), None);
    }

    #[test]
    fn a_wave_scales_a_cell_by_at_most_122_and_leaves_its_own_effects() {
        let rest = CellModifier::IDENTITY;
        assert_eq!(swell(rest, 0.0), rest);
        let full = swell(rest, 1.0);
        assert!((full.scale - 1.22).abs() < 1e-6 && full.glow > 0.1, "{full:?}");
        let half = swell(rest, 0.5);
        assert!(half.scale > 1.0 && half.scale < full.scale && half.glow < full.glow);
        let bumped = CellModifier { scale: 1.16, fill: Some(Color::BLACK), ..rest };
        let both = swell(bumped, 1.0);
        assert_eq!((both.scale, both.fill), (1.22, bumped.fill));
        assert_eq!(swell(CellModifier { scale: 1.3, ..rest }, 1.0).scale, 1.3);
    }

    #[test]
    fn cells_swell_and_brighten_as_a_front_passes_and_return_exactly_to_their_base() {
        use crate::motion::WaveField;
        use crate::widgets::test_rig::Rig;

        let grid = test_grid_2025();
        let caches = HeatmapCaches::new();
        let size = Size::new(860.0, 168.0);
        let (w, d) = first_editable(&grid);
        let target = cell_center(&grid, w + 10, d);
        let t0 = Instant::now();
        let mut field = WaveField::new();
        assert!(field.spawn(t0, cell_center(&grid, w + 30, d), 1.0, size));
        let peak = (0..950)
            .map(|ms| t0 + Duration::from_millis(ms))
            .max_by(|a, b| field.hit(*a, target).total_cmp(&field.hit(*b, target)))
            .expect("a moment");
        assert!(field.hit(peak, target) > 0.6);

        let mut rig = Rig::new(size.width, size.height);
        let mut shot = |waves: Option<Instant>| {
            motion::set_frame_waves(waves.map(|now| (&field, now)));
            let view = heatmap_canvas(wheel_program(&grid, &caches, false), size.height);
            let shot = rig.frame(0, view);
            motion::set_frame_waves(None);
            shot
        };
        let base = shot(None);
        let passing = shot(Some(peak));
        let after = shot(Some(t0 + Duration::from_secs(2)));

        let layout = compute_heatmap_layout(size, grid.weeks.len());
        // Just outside the cell's left side: gap at rest, cell while the front is on it.
        let (x, y) = ((target.x - layout.cell_size / 2.0 - 1.0) as u32, target.y as u32);
        assert_ne!(passing.pixel(x, y), base.pixel(x, y), "swollen");
        let bright = |p: [u8; 3]| p.iter().map(|c| u32::from(*c)).sum::<u32>();
        assert!(bright(passing.pixel(target.x as u32, y)) > bright(base.pixel(target.x as u32, y)));
        assert_eq!(after.pixels(), base.pixels(), "back to the base");
    }
}
