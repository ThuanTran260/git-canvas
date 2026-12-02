use std::cell::{Cell, RefCell};

use git_canvas_core::calendar::{find_adjacent_grid_cell, CalendarCell, CalendarGrid, GridDirection};
use iced::mouse;
use iced::widget::canvas;
use iced::{keyboard, Color, Element, Length, Point, Rectangle, Size, Theme};

use crate::theme::{colors, UI_FONT};
use crate::widgets::wheel::wheel_notch;

pub const LEFT_LABEL_WIDTH: f32 = 34.0;
pub const TOP_LABEL_HEIGHT: f32 = 20.0;
pub const CELL_GAP: f32 = 3.0;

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
    let cell_size = max_cell_w.min(max_cell_h).clamp(4.0, 18.0);

    HeatmapLayout {
        origin_x: LEFT_LABEL_WIDTH,
        origin_y: TOP_LABEL_HEIGHT,
        cell_size,
        gap,
    }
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

pub fn format_cell_tooltip(cell: &CalendarCell) -> String {
    let base = format!(
        "{}: {} có sẵn + {} nháp = {} commit",
        cell.date, cell.existing_count, cell.planned_count, cell.total_count
    );
    if !cell.in_range {
        format!("{base} (Ngoài phạm vi)")
    } else if cell.is_future {
        format!("{base} (Tương lai)")
    } else if cell.locked {
        format!("{base} (Đã khóa)")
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

pub struct HeatmapCanvas<'a, Message> {
    pub grid: &'a CalendarGrid,
    pub grid_revision: u64,
    pub only_empty_cells: bool,
    pub busy: bool,
    pub focus_active: bool,
    pub focused_date: Option<&'a str>,
    pub caches: &'a HeatmapCaches,
    pub on_paint: Box<dyn Fn(String) -> Message + 'a>,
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

    fn find_cell_coords(&self, date: &str) -> Option<(usize, usize)> {
        for (week_idx, week) in self.grid.weeks.iter().enumerate() {
            for (day_idx, cell) in week.iter().enumerate() {
                if cell.date == date {
                    return Some((week_idx, day_idx));
                }
            }
        }
        None
    }

    fn find_cell_by_date(&self, date: &str) -> Option<&'a CalendarCell> {
        let (w, d) = self.find_cell_coords(date)?;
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
                            Some(
                                canvas::Action::publish((self.on_paint)(cell.date.clone()))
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
                                    DragMode::Paint => (self.on_paint)(cell.date.clone()),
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
                                return Some(
                                    canvas::Action::publish((self.on_paint)(date.to_string()))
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
                        .and_then(|(col, row)| self.cell_at(col, row))
                        .filter(|cell| cell.in_range && !cell.is_future && !cell.locked);
                    return Some(match target {
                        Some(cell) => canvas::Action::publish((self.on_adjust_cell)(
                            cell.date.clone(),
                            notch,
                        ))
                        .and_capture(),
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

        let grid_geometry = self.caches.grid_cache.draw(renderer, bounds.size(), |frame| {
            draw_grid_layer(frame, self.grid, layout);
        });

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

        vec![grid_geometry, overlay_geometry]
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

fn draw_grid_layer(frame: &mut canvas::Frame, grid: &CalendarGrid, layout: HeatmapLayout) {
    for month in &grid.month_labels {
        let x = layout.origin_x + (month.week_index as f32) * layout.pitch();
        frame.fill_text(canvas::Text {
            content: month.label.clone(),
            position: Point::new(x, 3.0),
            color: colors::TEXT_MUTED,
            size: 11.0.into(),
            font: UI_FONT,
            ..Default::default()
        });
    }

    for (day_idx, label) in [(1usize, "Mon"), (3usize, "Wed"), (5usize, "Fri")] {
        let y = layout.origin_y + (day_idx as f32) * layout.pitch() + layout.cell_size * 0.5;
        frame.fill_text(canvas::Text {
            content: label.to_string(),
            position: Point::new(2.0, y),
            color: colors::TEXT_MUTED,
            size: 10.5.into(),
            font: UI_FONT,
            align_y: iced::alignment::Vertical::Center,
            ..Default::default()
        });
    }

    let cell_size = Size::new(layout.cell_size, layout.cell_size);
    for (week_idx, week) in grid.weeks.iter().enumerate() {
        for (day_idx, cell) in week.iter().enumerate() {
            let top_left = layout.cell_top_left(week_idx, day_idx);
            let rect_path = canvas::Path::rounded_rectangle(top_left, cell_size, 2.5.into());

            if !cell.in_range {
                frame.fill(&rect_path, colors::BG_CANVAS.scale_alpha(0.4));
                frame.stroke(
                    &rect_path,
                    canvas::Stroke::default()
                        .with_color(colors::BORDER.scale_alpha(0.22))
                        .with_width(1.0),
                );
                continue;
            }

            let fill_color = colors::HEATMAP_LEVELS[cell.display_level.min(4) as usize];
            frame.fill(&rect_path, fill_color);

            if cell.planned_count > 0 {
                frame.stroke(
                    &rect_path,
                    canvas::Stroke::default()
                        .with_color(colors::ACCENT_BLUE.scale_alpha(0.8))
                        .with_width(1.2),
                );
                let dot = canvas::Path::circle(
                    Point::new(
                        top_left.x + layout.cell_size - 2.8,
                        top_left.y + 2.8,
                    ),
                    1.6,
                );
                frame.fill(&dot, colors::ACCENT_BLUE);
            } else {
                let border_alpha = if cell.locked { 0.5 } else { 0.45 };
                frame.stroke(
                    &rect_path,
                    canvas::Stroke::default()
                        .with_color(colors::BORDER.scale_alpha(border_alpha))
                        .with_width(1.0),
                );
            }

            if cell.locked {
                let inset = 2.5_f32.min(layout.cell_size * 0.25);
                let hatch = canvas::Path::line(
                    Point::new(top_left.x + inset, top_left.y + layout.cell_size - inset),
                    Point::new(top_left.x + layout.cell_size - inset, top_left.y + inset),
                );
                frame.stroke(
                    &hatch,
                    canvas::Stroke::default()
                        .with_color(colors::TEXT_MUTED.scale_alpha(0.28))
                        .with_width(1.0),
                );
            }
        }
    }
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
            if let Some((col, row)) = program.find_cell_coords(date) {
                let top_left = layout.cell_top_left(col, row);
                let focus_rect = canvas::Path::rounded_rectangle(
                    Point::new(top_left.x - 1.5, top_left.y - 1.5),
                    Size::new(layout.cell_size + 3.0, layout.cell_size + 3.0),
                    3.5.into(),
                );
                frame.stroke(
                    &focus_rect,
                    canvas::Stroke::default()
                        .with_color(colors::ACCENT_BLUE)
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

    let tooltip_pos = Point::new(tooltip_x, tooltip_y);
    let tooltip_size = Size::new(tooltip_w, tooltip_h);
    let tooltip_path = canvas::Path::rounded_rectangle(tooltip_pos, tooltip_size, 5.0.into());
    frame.fill(&tooltip_path, colors::BG_CANVAS.scale_alpha(0.96));
    frame.stroke(
        &tooltip_path,
        canvas::Stroke::default()
            .with_color(colors::BORDER)
            .with_width(1.0),
    );
    frame.fill_text(canvas::Text {
        content: tooltip,
        position: Point::new(tooltip_x + 10.0, tooltip_y + tooltip_h * 0.5),
        color: colors::TEXT_PRIMARY,
        size: 11.5.into(),
        font: UI_FONT,
        align_y: iced::alignment::Vertical::Center,
        ..Default::default()
    });
}

#[cfg(test)]
mod tests {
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
        Paint(String),
        Erase(String),
        Focus(String),
        Blur,
        AdjustCell(String, i32),
        StepBrush(i32),
    }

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
}
