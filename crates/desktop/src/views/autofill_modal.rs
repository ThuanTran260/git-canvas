use std::collections::{BTreeMap, BTreeSet};

use chrono::{Datelike, Duration, NaiveDate};
use git_canvas_core::autofill::AutoFillConfig;
use git_canvas_core::calendar::{get_range_for_year, YearOption};
use git_canvas_core::models::DayContribution;
use iced::widget::{
    button, canvas, center, checkbox, column, container, mouse_area, opaque, row, slider, space,
    svg, text, text_input, Stack,
};
use iced::{
    mouse, Alignment, Background, Border, Color, Element, Length, Point, Rectangle, Renderer,
    Shadow, Size, Theme, Vector,
};

use crate::icons;
use crate::theme::{self, colors, radii};
use crate::views::steps::{banner, input_style};

pub const MODAL_WIDTH_PX: f32 = 576.0;
const PREVIEW_COLS: usize = 20;
const PREVIEW_ROWS: usize = 7;
const PREVIEW_CELL_PX: f32 = 13.0;
const PREVIEW_GAP_PX: f32 = 4.0;
const DEFAULT_PREVIEW_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoFillMode {
    #[default]
    NaturalRandom,
    TextPixel,
    Streak,
}

impl AutoFillMode {
    pub const ALL: [Self; 3] = [Self::NaturalRandom, Self::TextPixel, Self::Streak];

    pub fn label(self) -> &'static str {
        match self {
            Self::NaturalRandom => "Ngẫu nhiên tự nhiên",
            Self::TextPixel => "Vẽ chữ / Pixel",
            Self::Streak => "Chuỗi liên tục",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoFillPlan {
    pub preview_grid: [[u8; PREVIEW_ROWS]; PREVIEW_COLS],
    pub projected_added_commits: u32,
    pub next_draft: BTreeMap<String, u32>,
}

impl Default for AutoFillPlan {
    fn default() -> Self {
        Self {
            preview_grid: [[0; PREVIEW_ROWS]; PREVIEW_COLS],
            projected_added_commits: 0,
            next_draft: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoFillModalState {
    pub open: bool,
    pub mode: AutoFillMode,
    pub pixel_text: String,
    pub from_date: String,
    pub to_date: String,
    pub min_commits: String,
    pub max_commits: String,
    pub density_percent: String,
    pub only_empty_cells: bool,
    pub reduce_weekends: bool,
    pub preview_seed: u64,
    pub validation_error: Option<String>,
}

impl Default for AutoFillModalState {
    fn default() -> Self {
        Self {
            open: false,
            mode: AutoFillMode::NaturalRandom,
            pixel_text: "HELLO".to_string(),
            from_date: String::new(),
            to_date: String::new(),
            min_commits: "1".to_string(),
            max_commits: "5".to_string(),
            density_percent: "65".to_string(),
            only_empty_cells: true,
            reduce_weekends: true,
            preview_seed: DEFAULT_PREVIEW_SEED,
            validation_error: None,
        }
    }
}

pub fn default_modal_state(year_option: YearOption, today: NaiveDate) -> AutoFillModalState {
    let (range_start, range_end) = get_range_for_year(year_option, today);
    let today_str = today.format("%Y-%m-%d").to_string();
    let clamped_to = if range_end > today_str {
        today_str.clone()
    } else {
        range_end
    };
    let clamped_from = if range_start > clamped_to {
        clamped_to.clone()
    } else {
        range_start
    };

    AutoFillModalState {
        open: true,
        mode: AutoFillMode::NaturalRandom,
        pixel_text: "HELLO".to_string(),
        from_date: clamped_from,
        to_date: clamped_to,
        min_commits: "1".to_string(),
        max_commits: "5".to_string(),
        density_percent: "65".to_string(),
        only_empty_cells: true,
        reduce_weekends: true,
        preview_seed: DEFAULT_PREVIEW_SEED,
        validation_error: None,
    }
}

fn parse_strict_ymd(raw: &str) -> Option<NaiveDate> {
    let trimmed = raw.trim();
    if trimmed.len() != 10 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").ok()
}

pub fn parse_autofill_form(state: &AutoFillModalState) -> Result<AutoFillConfig, String> {
    let from = parse_strict_ymd(&state.from_date)
        .ok_or_else(|| "Ngày bắt đầu phải đúng định dạng YYYY-MM-DD.".to_string())?;
    let to = parse_strict_ymd(&state.to_date)
        .ok_or_else(|| "Ngày kết thúc phải đúng định dạng YYYY-MM-DD.".to_string())?;
    if from > to {
        return Err("Ngày bắt đầu không được lớn hơn ngày kết thúc.".to_string());
    }

    let min_commits = state
        .min_commits
        .trim()
        .parse::<u32>()
        .map_err(|_| "Số commit tối thiểu phải là số nguyên dương.".to_string())?;
    let max_commits = state
        .max_commits
        .trim()
        .parse::<u32>()
        .map_err(|_| "Số commit tối đa phải là số nguyên dương.".to_string())?;
    if min_commits == 0 || max_commits == 0 {
        return Err("Số commit tối thiểu và tối đa phải >= 1.".to_string());
    }
    if min_commits > 50 || max_commits > 50 {
        return Err("Số commit mỗi ngày không được vượt quá 50.".to_string());
    }
    if min_commits > max_commits {
        return Err("Số commit tối thiểu không được lớn hơn tối đa.".to_string());
    }

    let density_percent = state
        .density_percent
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|&d| d <= 100)
        .ok_or_else(|| "Mật độ phải là số nguyên từ 0 đến 100%.".to_string())?;

    Ok(AutoFillConfig {
        from_date: from.format("%Y-%m-%d").to_string(),
        to_date: to.format("%Y-%m-%d").to_string(),
        min_commits,
        max_commits,
        density_percent,
        reduce_weekends: state.reduce_weekends,
    })
}

fn fnv1a_mix(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

fn derive_seed(seed: u64, state: &AutoFillModalState, config: &AutoFillConfig) -> u64 {
    let mut h = seed ^ 0xcbf2_9ce4_8422_2325;
    let mode_byte = match state.mode {
        AutoFillMode::NaturalRandom => 1u8,
        AutoFillMode::TextPixel => 2u8,
        AutoFillMode::Streak => 3u8,
    };
    h = fnv1a_mix(h, &[mode_byte]);
    h = fnv1a_mix(h, config.from_date.as_bytes());
    h = fnv1a_mix(h, config.to_date.as_bytes());
    h = fnv1a_mix(h, &config.min_commits.to_le_bytes());
    h = fnv1a_mix(h, &config.max_commits.to_le_bytes());
    h = fnv1a_mix(h, &[config.density_percent]);
    h = fnv1a_mix(
        h,
        &[
            u8::from(state.only_empty_cells),
            u8::from(config.reduce_weekends),
        ],
    );
    if h == 0 {
        DEFAULT_PREVIEW_SEED
    } else {
        h
    }
}

fn count_to_preview_level(count: u32, min_c: u32, max_c: u32) -> u8 {
    if count == 0 {
        return 0;
    }
    if max_c <= min_c {
        return 4;
    }
    let ratio = (count.saturating_sub(min_c) as f32) / ((max_c - min_c) as f32);
    (1.0 + ratio * 3.0).round().clamp(1.0, 4.0) as u8
}

/// 3×5 glyph bitmaps (rows 0..5, 3 bits per row MSB->LSB) for `A–Z`, `0–9`, `-`, `+`, `!`.
fn glyph_3x5(ch: char) -> Option<[u8; 5]> {
    match ch {
        'A' => Some([0b010, 0b101, 0b111, 0b101, 0b101]),
        'B' => Some([0b110, 0b101, 0b110, 0b101, 0b110]),
        'C' => Some([0b011, 0b100, 0b100, 0b100, 0b011]),
        'D' => Some([0b110, 0b101, 0b101, 0b101, 0b110]),
        'E' => Some([0b111, 0b100, 0b110, 0b100, 0b111]),
        'F' => Some([0b111, 0b100, 0b110, 0b100, 0b100]),
        'G' => Some([0b011, 0b100, 0b101, 0b101, 0b011]),
        'H' => Some([0b101, 0b101, 0b111, 0b101, 0b101]),
        'I' => Some([0b111, 0b010, 0b010, 0b010, 0b111]),
        'J' => Some([0b001, 0b001, 0b001, 0b101, 0b010]),
        'K' => Some([0b101, 0b101, 0b110, 0b101, 0b101]),
        'L' => Some([0b100, 0b100, 0b100, 0b100, 0b111]),
        'M' => Some([0b101, 0b111, 0b101, 0b101, 0b101]),
        'N' => Some([0b101, 0b110, 0b101, 0b011, 0b101]),
        'O' => Some([0b010, 0b101, 0b101, 0b101, 0b010]),
        'P' => Some([0b110, 0b101, 0b110, 0b100, 0b100]),
        'Q' => Some([0b010, 0b101, 0b101, 0b011, 0b001]),
        'R' => Some([0b110, 0b101, 0b110, 0b101, 0b101]),
        'S' => Some([0b011, 0b100, 0b010, 0b001, 0b110]),
        'T' => Some([0b111, 0b010, 0b010, 0b010, 0b010]),
        'U' => Some([0b101, 0b101, 0b101, 0b101, 0b111]),
        'V' => Some([0b101, 0b101, 0b101, 0b101, 0b010]),
        'W' => Some([0b101, 0b101, 0b101, 0b111, 0b101]),
        'X' => Some([0b101, 0b101, 0b010, 0b101, 0b101]),
        'Y' => Some([0b101, 0b101, 0b010, 0b010, 0b010]),
        'Z' => Some([0b111, 0b001, 0b010, 0b100, 0b111]),
        '0' => Some([0b111, 0b101, 0b101, 0b101, 0b111]),
        '1' => Some([0b010, 0b110, 0b010, 0b010, 0b111]),
        '2' => Some([0b110, 0b001, 0b010, 0b100, 0b111]),
        '3' => Some([0b110, 0b001, 0b110, 0b001, 0b110]),
        '4' => Some([0b101, 0b101, 0b111, 0b001, 0b001]),
        '5' => Some([0b111, 0b100, 0b110, 0b001, 0b110]),
        '6' => Some([0b011, 0b100, 0b111, 0b101, 0b111]),
        '7' => Some([0b111, 0b001, 0b001, 0b010, 0b010]),
        '8' => Some([0b111, 0b101, 0b111, 0b101, 0b111]),
        '9' => Some([0b111, 0b101, 0b111, 0b001, 0b110]),
        '-' => Some([0b000, 0b000, 0b111, 0b000, 0b000]),
        '+' => Some([0b000, 0b010, 0b111, 0b010, 0b000]),
        '!' => Some([0b010, 0b010, 0b010, 0b000, 0b010]),
        _ => None,
    }
}

/// Renders text into 7-row pixel columns (3×5 glyphs padded vertically to rows `1..=5`).
fn render_pixel_columns(raw_text: &str) -> Vec<[bool; PREVIEW_ROWS]> {
    let normalized = raw_text.trim().to_ascii_uppercase();
    if normalized.is_empty() {
        return Vec::new();
    }

    let mut cols: Vec<[bool; PREVIEW_ROWS]> = Vec::new();
    let mut first = true;
    for ch in normalized.chars() {
        if !first {
            cols.push([false; PREVIEW_ROWS]);
        }
        first = false;
        match glyph_3x5(ch) {
            Some(bitmap) => {
                for bit_col in 0..3u8 {
                    let mask = 1u8 << (2 - bit_col);
                    let mut column = [false; PREVIEW_ROWS];
                    for (r_idx, row_bits) in bitmap.iter().enumerate() {
                        column[r_idx + 1] = (row_bits & mask) != 0;
                    }
                    cols.push(column);
                }
            }
            None => {
                // Space and unsupported/non-ASCII characters map to blank space columns.
                cols.push([false; PREVIEW_ROWS]);
                cols.push([false; PREVIEW_ROWS]);
            }
        }
    }

    if cols.iter().all(|c| c.iter().all(|&b| !b)) {
        Vec::new()
    } else {
        cols
    }
}

fn map_draft_to_preview_window(
    clamped_start: NaiveDate,
    clamped_end: NaiveDate,
    next_draft: &BTreeMap<String, u32>,
    min_c: u32,
    max_c: u32,
) -> [[u8; PREVIEW_ROWS]; PREVIEW_COLS] {
    let mut grid = [[0u8; PREVIEW_ROWS]; PREVIEW_COLS];
    let week0_sunday =
        clamped_start - Duration::days(i64::from(clamped_start.weekday().num_days_from_sunday()));
    let last_sunday =
        clamped_end - Duration::days(i64::from(clamped_end.weekday().num_days_from_sunday()));
    let total_weeks = ((last_sunday - week0_sunday).num_days() / 7 + 1).max(1) as usize;
    let start_week = total_weeks.saturating_sub(PREVIEW_COLS);
    let shown_weeks = total_weeks.min(PREVIEW_COLS);

    for (col, grid_col) in grid.iter_mut().take(shown_weeks).enumerate() {
        let col_sunday = week0_sunday + Duration::days(((start_week + col) * 7) as i64);
        for (row, cell) in grid_col.iter_mut().enumerate() {
            let date = col_sunday + Duration::days(row as i64);
            if date >= clamped_start && date <= clamped_end {
                let key = date.format("%Y-%m-%d").to_string();
                if let Some(&count) = next_draft.get(&key) {
                    *cell = count_to_preview_level(count, min_c, max_c);
                }
            }
        }
    }

    grid
}

/// Computes the deterministic 20×7 preview grid, net projected commit delta, and next draft map
/// entirely within `crates/desktop` across all 3 Auto-fill modes.
#[allow(clippy::too_many_arguments)]
pub fn compute_autofill_preview_and_draft(
    state: &AutoFillModalState,
    fetched_days: &BTreeMap<String, DayContribution>,
    current_draft: &BTreeMap<String, u32>,
    locked_dates: &BTreeSet<String>,
    range_start: Option<&str>,
    range_end: Option<&str>,
    today: NaiveDate,
    seed: u64,
) -> Result<AutoFillPlan, String> {
    let config = parse_autofill_form(state)?;

    let req_from = parse_strict_ymd(&config.from_date).expect("validated from_date");
    let req_to = parse_strict_ymd(&config.to_date).expect("validated to_date");
    let mut clamped_start = req_from;
    let mut clamped_end = req_to.min(today);

    if let Some(rs) = range_start.and_then(parse_strict_ymd) {
        if clamped_start < rs {
            clamped_start = rs;
        }
    }
    if let Some(re) = range_end.and_then(parse_strict_ymd) {
        if clamped_end > re {
            clamped_end = re;
        }
    }

    if clamped_start > clamped_end || config.density_percent == 0 {
        return Ok(AutoFillPlan {
            preview_grid: [[0; PREVIEW_ROWS]; PREVIEW_COLS],
            projected_added_commits: 0,
            next_draft: current_draft.clone(),
        });
    }

    let min_c = config.min_commits.min(config.max_commits).max(1);
    let max_c = config.min_commits.max(config.max_commits).max(min_c);
    let is_locked = |date_str: &str| -> bool {
        state.only_empty_cells
            && (locked_dates.contains(date_str)
                || fetched_days.get(date_str).is_some_and(|d| d.count > 0))
    };

    let mut next_draft = current_draft.clone();
    let preview_grid = match state.mode {
        AutoFillMode::NaturalRandom => {
            let mixed = derive_seed(seed, state, &config);
            let mut rng = fastrand::Rng::with_seed(mixed);
            let base_prob = f64::from(config.density_percent) / 100.0;

            let mut cur = clamped_start;
            while cur <= clamped_end {
                let date_str = cur.format("%Y-%m-%d").to_string();
                if !is_locked(&date_str) {
                    let dow = cur.weekday().num_days_from_sunday();
                    let is_weekend = dow == 0 || dow == 6;
                    let fill_prob = if config.reduce_weekends && is_weekend {
                        base_prob * 0.45
                    } else {
                        base_prob
                    };
                    if rng.f64() <= fill_prob {
                        let sample = rng.f64().clamp(0.0, 1.0);
                        let r = sample.powf(1.35);
                        let span = f64::from(max_c.saturating_sub(min_c)) + 1.0;
                        let count = min_c.saturating_add((r * span).floor() as u32).min(max_c);
                        next_draft.insert(date_str, count);
                    }
                }
                let Some(next) = cur.succ_opt() else {
                    break;
                };
                cur = next;
            }
            map_draft_to_preview_window(clamped_start, clamped_end, &next_draft, min_c, max_c)
        }
        AutoFillMode::TextPixel => {
            let cols = render_pixel_columns(&state.pixel_text);
            if cols.is_empty() {
                return Ok(AutoFillPlan {
                    preview_grid: [[0; PREVIEW_ROWS]; PREVIEW_COLS],
                    projected_added_commits: 0,
                    next_draft: current_draft.clone(),
                });
            }

            let ratio = f64::from(config.density_percent.clamp(1, 100)) / 100.0;
            let scaled_count = min_c
                .saturating_add((f64::from(max_c.saturating_sub(min_c)) * ratio).round() as u32)
                .min(max_c);

            let week0_sunday = clamped_start
                - Duration::days(i64::from(clamped_start.weekday().num_days_from_sunday()));
            let last_sunday = clamped_end
                - Duration::days(i64::from(clamped_end.weekday().num_days_from_sunday()));
            let total_weeks = ((last_sunday - week0_sunday).num_days() / 7 + 1).max(1) as usize;
            let start_week_offset =
                usize::from(total_weeks > cols.len() && week0_sunday + Duration::days(1) < clamped_start);

            let mut grid = [[0u8; PREVIEW_ROWS]; PREVIEW_COLS];
            for (col_idx, col_bits) in cols.iter().enumerate() {
                let target_week = start_week_offset + col_idx;
                if target_week >= total_weeks {
                    break;
                }
                let col_sunday = week0_sunday + Duration::days((target_week * 7) as i64);
                for (row_idx, &lit) in col_bits.iter().enumerate() {
                    if !lit {
                        continue;
                    }
                    let date = col_sunday + Duration::days(row_idx as i64);
                    if date < clamped_start || date > clamped_end {
                        continue;
                    }
                    let date_str = date.format("%Y-%m-%d").to_string();
                    if is_locked(&date_str) {
                        continue;
                    }
                    let count = if config.reduce_weekends && (row_idx == 0 || row_idx == 6) {
                        min_c
                    } else {
                        scaled_count
                    };
                    next_draft.insert(date_str, count);
                    if col_idx < PREVIEW_COLS {
                        grid[col_idx][row_idx] = count_to_preview_level(count, min_c, max_c);
                    }
                }
            }
            grid
        }
        AutoFillMode::Streak => {
            let mut eligible = Vec::new();
            let mut cur = clamped_start;
            while cur <= clamped_end {
                let date_str = cur.format("%Y-%m-%d").to_string();
                if !is_locked(&date_str) {
                    eligible.push((cur, date_str));
                }
                let Some(next) = cur.succ_opt() else {
                    break;
                };
                cur = next;
            }

            if !eligible.is_empty() {
                let target_days =
                    ((eligible.len() as f64) * f64::from(config.density_percent) / 100.0).ceil()
                        as usize;
                let start_idx = eligible.len().saturating_sub(target_days);
                for (date, date_str) in &eligible[start_idx..] {
                    let dow = date.weekday().num_days_from_sunday();
                    let is_weekend = dow == 0 || dow == 6;
                    let count = if config.reduce_weekends && is_weekend {
                        min_c
                    } else {
                        max_c
                    };
                    next_draft.insert(date_str.clone(), count);
                }
            }
            map_draft_to_preview_window(clamped_start, clamped_end, &next_draft, min_c, max_c)
        }
    };

    let prev_total: u32 = current_draft
        .values()
        .copied()
        .fold(0u32, u32::saturating_add);
    let next_total: u32 = next_draft
        .values()
        .copied()
        .fold(0u32, u32::saturating_add);
    let projected_added_commits = next_total.saturating_sub(prev_total);

    Ok(AutoFillPlan {
        preview_grid,
        projected_added_commits,
        next_draft,
    })
}

pub struct AutoFillModalProps<'a, Message> {
    pub state: &'a AutoFillModalState,
    pub busy: bool,
    pub year_label: &'a str,
    pub preview_plan: Option<&'a AutoFillPlan>,
    pub on_close: Message,
    pub on_absorb_click: Message,
    pub on_select_mode: fn(AutoFillMode) -> Message,
    pub on_pixel_text_change: fn(String) -> Message,
    pub on_from_date_change: fn(String) -> Message,
    pub on_to_date_change: fn(String) -> Message,
    pub on_min_commits_change: fn(String) -> Message,
    pub on_max_commits_change: fn(String) -> Message,
    pub on_density_slider_change: fn(u8) -> Message,
    pub on_toggle_only_empty_cells: fn(bool) -> Message,
    pub on_toggle_reduce_weekends: fn(bool) -> Message,
    pub on_apply: Message,
}

struct MiniHeatmapPreview {
    grid: [[u8; PREVIEW_ROWS]; PREVIEW_COLS],
}

impl<Message> canvas::Program<Message> for MiniHeatmapPreview {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let step = PREVIEW_CELL_PX + PREVIEW_GAP_PX;
        let cell_size = Size::new(PREVIEW_CELL_PX, PREVIEW_CELL_PX);

        for (c, col) in self.grid.iter().enumerate() {
            for (r, &level) in col.iter().enumerate() {
                let x = c as f32 * step;
                let y = r as f32 * step;
                let rect = Rectangle::new(Point::new(x, y), cell_size);
                let fill_path = canvas::Path::rounded_rectangle(
                    rect.position(),
                    rect.size(),
                    radii::CELL.into(),
                );
                let fill = colors::HEATMAP_LEVELS[usize::from(level.min(4))];
                frame.fill(&fill_path, fill);
                if level == 0 {
                    let (stroke_pos, stroke_size, stroke_radius) =
                        theme::inset_rect_for_stroke(rect, radii::CELL, 1.0);
                    let stroke_path = canvas::Path::rounded_rectangle(
                        stroke_pos,
                        stroke_size,
                        stroke_radius.into(),
                    );
                    frame.stroke(
                        &stroke_path,
                        canvas::Stroke::default()
                            .with_color(colors::BORDER.scale_alpha(0.40))
                            .with_width(1.0),
                    );
                }
            }
        }

        vec![frame.into_geometry()]
    }
}

fn mode_tab_button<'a, Message: Clone + 'a>(
    mode: AutoFillMode,
    active: bool,
    on_select: fn(AutoFillMode) -> Message,
) -> Element<'a, Message> {
    button(
        container(
            text(mode.label())
                .font(if active {
                    theme::UI_FONT_SEMIBOLD
                } else {
                    theme::UI_FONT_MEDIUM
                })
                .size(12),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(30.0))
    .padding([0, 8])
    .style(move |_theme, status| {
        if active {
            button::Style {
                background: Some(Background::Color(colors::BG_ELEVATED)),
                text_color: colors::ACCENT_BLUE,
                border: Border {
                    color: colors::ACCENT_BLUE,
                    width: 1.0,
                    radius: radii::CONTROL.into(),
                },
                ..button::Style::default()
            }
        } else {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(Color::TRANSPARENT)),
                text_color: if hovered {
                    colors::TEXT_PRIMARY
                } else {
                    colors::TEXT_MUTED
                },
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 1.0,
                    radius: radii::CONTROL.into(),
                },
                ..button::Style::default()
            }
        }
    })
    .on_press(on_select(mode))
    .into()
}

pub fn autofill_modal_overlay<'a, Message: Clone + 'a>(
    props: AutoFillModalProps<'a, Message>,
) -> Element<'a, Message> {
    let backdrop = mouse_area(
        container(space::Space::new().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba8(0, 0, 0, 0.62))),
                ..container::Style::default()
            }),
    )
    .on_press(props.on_close.clone());

    let close_btn = button(
        container(
            svg(icons::close_handle())
                .width(14)
                .height(14)
                .style(|_, _| svg::Style {
                    color: Some(colors::TEXT_MUTED),
                }),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center),
    )
    .width(Length::Fixed(28.0))
    .height(Length::Fixed(28.0))
    .padding(0)
    .style(theme::secondary_button_style)
    .on_press(props.on_close.clone());

    let header = row![
        row![
            svg(icons::magic_wand_handle())
                .width(16)
                .height(16)
                .style(|_, _| svg::Style {
                    color: Some(colors::ACCENT_BLUE),
                }),
            text("Auto-fill biểu đồ đóng góp")
                .font(theme::UI_FONT_SEMIBOLD)
                .size(15)
                .color(colors::TEXT_PRIMARY),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        space::horizontal(),
        close_btn,
    ]
    .align_y(Alignment::Center);

    let mode_tabs = container(
        row(AutoFillMode::ALL
            .into_iter()
            .map(|mode| {
                mode_tab_button(
                    mode,
                    props.state.mode == mode,
                    props.on_select_mode,
                )
            })
            .collect::<Vec<_>>())
        .spacing(4)
        .width(Length::Fill),
    )
    .padding(3)
    .width(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(colors::BG_CANVAS)),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        snap: true,
        ..container::Style::default()
    });

    let (preview_grid, projected_added) = match props.preview_plan {
        Some(plan) => (plan.preview_grid, plan.projected_added_commits),
        None => ([[0; PREVIEW_ROWS]; PREVIEW_COLS], 0),
    };

    let canvas_w =
        PREVIEW_COLS as f32 * PREVIEW_CELL_PX + (PREVIEW_COLS - 1) as f32 * PREVIEW_GAP_PX;
    let canvas_h =
        PREVIEW_ROWS as f32 * PREVIEW_CELL_PX + (PREVIEW_ROWS - 1) as f32 * PREVIEW_GAP_PX;

    let preview_card = container(
        column![
            row![
                text("Xem trước mẫu tô (20 tuần mẫu)")
                    .size(12)
                    .color(colors::TEXT_MUTED),
                space::horizontal(),
                text(format!("Dự kiến: +{projected_added} commits"))
                    .font(theme::MONO_FONT_MEDIUM)
                    .size(11)
                    .color(colors::ACCENT_BLUE),
            ]
            .align_y(Alignment::Center),
            container(
                canvas(MiniHeatmapPreview { grid: preview_grid })
                    .width(Length::Fixed(canvas_w))
                    .height(Length::Fixed(canvas_h)),
            )
            .width(Length::Fill)
            .align_x(Alignment::Center),
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding(12)
    .width(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(colors::BG_CANVAS)),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        snap: true,
        ..container::Style::default()
    });

    let density_val = props
        .state
        .density_percent
        .trim()
        .parse::<u8>()
        .unwrap_or(65)
        .min(100);

    let left_card = container(
        column![
            row![
                text("Mật độ phủ ô")
                    .font(theme::UI_FONT_MEDIUM)
                    .size(12)
                    .color(colors::TEXT_PRIMARY),
                space::horizontal(),
                text(format!("{density_val}%"))
                    .font(theme::MONO_FONT_MEDIUM)
                    .size(11)
                    .color(colors::ACCENT_BLUE),
            ]
            .align_y(Alignment::Center),
            slider(0..=100u8, density_val, props.on_density_slider_change)
                .width(Length::Fill)
                .style(theme::github_slider_style),
            row![
                text("Cường độ:").size(12).color(colors::TEXT_MUTED),
                text_input("1", &props.state.min_commits)
                    .on_input(props.on_min_commits_change)
                    .padding([4, 6])
                    .size(11)
                    .font(theme::MONO_FONT)
                    .width(Length::Fixed(40.0))
                    .style(input_style),
                text("–").size(12).color(colors::TEXT_MUTED),
                text_input("5", &props.state.max_commits)
                    .on_input(props.on_max_commits_change)
                    .padding([4, 6])
                    .size(11)
                    .font(theme::MONO_FONT)
                    .width(Length::Fixed(40.0))
                    .style(input_style),
                text("commit/ô")
                    .size(12)
                    .color(colors::TEXT_MUTED)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        ]
        .spacing(10),
    )
    .padding(12)
    .width(Length::FillPortion(1))
    .style(|_| container::Style {
        background: Some(Background::Color(colors::BG_CANVAS)),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        snap: true,
        ..container::Style::default()
    });

    let right_card = container(
        column![
            text("Khoảng ngày áp dụng")
                .font(theme::UI_FONT_MEDIUM)
                .size(12)
                .color(colors::TEXT_PRIMARY),
            row![
                text_input("2026-01-01", &props.state.from_date)
                    .on_input(props.on_from_date_change)
                    .padding([5, 8])
                    .size(11)
                    .font(theme::MONO_FONT_MEDIUM)
                    .width(Length::Fill)
                    .style(input_style),
                text("→").size(12).color(colors::TEXT_MUTED),
                text_input("2026-12-31", &props.state.to_date)
                    .on_input(props.on_to_date_change)
                    .padding([5, 8])
                    .size(11)
                    .font(theme::MONO_FONT_MEDIUM)
                    .width(Length::Fill)
                    .style(input_style),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            text(format!("Năm đang chọn: {}", props.year_label))
                .size(12)
                .color(colors::TEXT_MUTED),
        ]
        .spacing(10),
    )
    .padding(12)
    .width(Length::FillPortion(1))
    .style(|_| container::Style {
        background: Some(Background::Color(colors::BG_CANVAS)),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        snap: true,
        ..container::Style::default()
    });

    let cards_row = row![left_card, right_card].spacing(10).width(Length::Fill);

    let only_empty_toggle = checkbox(props.state.only_empty_cells)
        .label("Chỉ tô ô trống (giữ nguyên commit cũ)")
        .size(15)
        .text_size(12)
        .style(theme::github_checkbox_style)
        .on_toggle(props.on_toggle_only_empty_cells);

    let weekend_toggle = checkbox(props.state.reduce_weekends)
        .label("Giảm mật độ cuối tuần")
        .size(15)
        .text_size(12)
        .style(theme::github_checkbox_style)
        .on_toggle(props.on_toggle_reduce_weekends);

    let checkboxes_row = row![only_empty_toggle, space::horizontal(), weekend_toggle]
        .spacing(12)
        .align_y(Alignment::Center);

    let cancel_btn = button(
        container(
            text("Hủy")
                .font(theme::UI_FONT_SEMIBOLD)
                .size(12),
        )
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(32.0))
    .padding([0, 14])
    .style(theme::secondary_button_style)
    .on_press(props.on_close);

    let mut apply_btn = button(
        row![
            svg(icons::check_handle())
                .width(14)
                .height(14)
                .style(|_, _| svg::Style {
                    color: Some(Color::WHITE),
                }),
            text("Áp dụng vào nháp")
                .font(theme::UI_FONT_SEMIBOLD)
                .size(12),
        ]
        .spacing(6)
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(32.0))
    .padding([0, 14])
    .style(theme::primary_button_style);
    if !props.busy {
        apply_btn = apply_btn.on_press(props.on_apply);
    }

    let footer = row![
        text("Chỉ lưu vào nháp, chưa tạo commit")
            .size(12)
            .color(colors::TEXT_MUTED),
        space::horizontal(),
        cancel_btn,
        apply_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut body = column![header, mode_tabs].spacing(12);
    if props.state.mode == AutoFillMode::TextPixel {
        body = body.push(
            text_input(
                "Chữ hiển thị trên biểu đồ (A–Z, 0–9)",
                &props.state.pixel_text,
            )
            .on_input(props.on_pixel_text_change)
            .padding([7, 10])
            .size(12)
            .font(theme::MONO_FONT)
            .style(input_style),
        );
    }
    body = body.push(preview_card).push(cards_row).push(checkboxes_row);
    if let Some(err) = props.state.validation_error.as_deref() {
        body = body.push(banner(err, colors::DANGER));
    }
    body = body.push(footer);

    let modal_card = mouse_area(
        container(body)
            .padding(18)
            .width(Length::Fixed(MODAL_WIDTH_PX))
            .style(|_| container::Style {
                background: Some(Background::Color(colors::BG_SURFACE)),
                text_color: Some(colors::TEXT_PRIMARY),
                border: Border {
                    color: colors::BORDER,
                    width: 1.0,
                    radius: radii::CARD.into(),
                },
                snap: true,
                shadow: Shadow {
                    color: Color::from_rgba8(0, 0, 0, 0.65),
                    offset: Vector::new(0.0, 12.0),
                    blur_radius: 28.0,
                },
            }),
    )
    .on_press(props.on_absorb_click);

    let overlay = Stack::new()
        .width(Length::Fill)
        .height(Length::Fill)
        .push(backdrop)
        .push(center(modal_card).width(Length::Fill).height(Length::Fill));

    // No mouse button or wheel event may reach the workspace underneath.
    opaque(overlay)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::guide_zone::overlay_harness;
    use iced::{Element, Point, Size};

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Under,
        Close,
        Absorb,
        SelectMode(AutoFillMode),
        Input,
        DensitySlider(u8),
        ToggleOnlyEmpty(bool),
        ToggleWeekend(bool),
        Apply,
    }

    const SIZE: Size = Size::new(1000.0, 800.0);

    /// The open modal over a layer that reports every press as `Under`.
    fn open_modal(state: &AutoFillModalState) -> Element<'_, TestMsg> {
        let under = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(TestMsg::Under)
            .on_right_press(TestMsg::Under)
            .on_middle_press(TestMsg::Under);
        Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(under)
            .push(autofill_modal_overlay(AutoFillModalProps {
                state,
                busy: false,
                year_label: "2026",
                preview_plan: None,
                on_close: TestMsg::Close,
                on_absorb_click: TestMsg::Absorb,
                on_select_mode: TestMsg::SelectMode,
                on_pixel_text_change: |_| TestMsg::Input,
                on_from_date_change: |_| TestMsg::Input,
                on_to_date_change: |_| TestMsg::Input,
                on_min_commits_change: |_| TestMsg::Input,
                on_max_commits_change: |_| TestMsg::Input,
                on_density_slider_change: TestMsg::DensitySlider,
                on_toggle_only_empty_cells: TestMsg::ToggleOnlyEmpty,
                on_toggle_reduce_weekends: TestMsg::ToggleWeekend,
                on_apply: TestMsg::Apply,
            }))
            .into()
    }

    fn test_state() -> AutoFillModalState {
        default_modal_state(YearOption::Specific(2026), d(2026, 6, 15))
    }

    /// Backdrop corner and the blank padding at the left edge of the card.
    fn backdrop_and_card() -> [Point; 2] {
        [
            Point::new(20.0, 20.0),
            Point::new((SIZE.width - MODAL_WIDTH_PX) / 2.0 + 6.0, 400.0),
        ]
    }

    #[test]
    fn autofill_overlay_swallows_every_mouse_button() {
        let state = test_state();
        for button in overlay_harness::BUTTONS {
            for at in backdrop_and_card() {
                let messages = overlay_harness::press(open_modal(&state), SIZE, at, button);
                assert!(
                    !messages.contains(&TestMsg::Under),
                    "{button:?} at {at:?} reached the layer below: {messages:?}"
                );
            }
        }
    }

    #[test]
    fn autofill_backdrop_closes_and_card_absorbs_clicks() {
        let state = test_state();
        let [backdrop, card] = backdrop_and_card();
        let on_backdrop = overlay_harness::click_each(open_modal(&state), SIZE, [backdrop]);
        assert_eq!(on_backdrop, vec![TestMsg::Close]);
        let on_card = overlay_harness::click_each(open_modal(&state), SIZE, [card]);
        assert_eq!(on_card, vec![TestMsg::Absorb]);
    }

    #[test]
    fn autofill_card_buttons_still_work() {
        let state = test_state();
        let card = overlay_harness::grid(230..770, 100..700);
        let messages = overlay_harness::click_each(open_modal(&state), SIZE, card);
        assert!(messages.contains(&TestMsg::Apply), "got {messages:?}");
        assert!(
            messages.contains(&TestMsg::SelectMode(AutoFillMode::TextPixel)),
            "got {messages:?}"
        );
        assert!(!messages.contains(&TestMsg::Under), "got {messages:?}");
    }

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).expect("valid date")
    }

    #[test]
    fn default_modal_state_clamps_to_date_to_today_and_uses_valid_defaults() {
        let state = default_modal_state(YearOption::Specific(2026), d(2026, 6, 15));
        assert!(state.open);
        assert_eq!(state.mode, AutoFillMode::NaturalRandom);
        assert_eq!(state.pixel_text, "HELLO");
        assert_eq!(state.from_date, "2026-01-01");
        assert_eq!(state.to_date, "2026-06-15");
        assert_eq!(state.min_commits, "1");
        assert_eq!(state.max_commits, "5");
        assert_eq!(state.density_percent, "65");
        assert!(state.only_empty_cells);
        assert!(state.reduce_weekends);
        assert!(state.validation_error.is_none());

        let parsed = parse_autofill_form(&state).expect("default state must parse cleanly");
        assert_eq!(parsed.from_date, "2026-01-01");
        assert_eq!(parsed.to_date, "2026-06-15");
        assert_eq!(parsed.min_commits, 1);
        assert_eq!(parsed.max_commits, 5);
        assert_eq!(parsed.density_percent, 65);
        assert!(parsed.reduce_weekends);
    }

    #[test]
    fn parse_autofill_form_rejects_invalid_dates_reversed_ranges_and_bad_density() {
        let valid = default_modal_state(YearOption::Specific(2025), d(2026, 6, 15));
        assert!(parse_autofill_form(&valid).is_ok());

        for bad_date in ["2025-13-01", "2025-1-1", "2025/01/01", "2025-02-29", ""] {
            let mut s = valid.clone();
            s.from_date = bad_date.to_string();
            assert!(
                parse_autofill_form(&s).is_err(),
                "expected invalid from_date '{bad_date}' to fail"
            );

            let mut s2 = valid.clone();
            s2.to_date = bad_date.to_string();
            assert!(
                parse_autofill_form(&s2).is_err(),
                "expected invalid to_date '{bad_date}' to fail"
            );
        }

        let mut reversed_dates = valid.clone();
        reversed_dates.from_date = "2025-08-01".to_string();
        reversed_dates.to_date = "2025-07-01".to_string();
        assert!(parse_autofill_form(&reversed_dates).is_err());

        let mut reversed_commits = valid.clone();
        reversed_commits.min_commits = "6".to_string();
        reversed_commits.max_commits = "3".to_string();
        assert!(parse_autofill_form(&reversed_commits).is_err());

        let mut zero_min = valid.clone();
        zero_min.min_commits = "0".to_string();
        assert!(parse_autofill_form(&zero_min).is_err());

        for bad_density in ["", "-1", "101", "abc", "50.5"] {
            let mut s = valid.clone();
            s.density_percent = bad_density.to_string();
            assert!(
                parse_autofill_form(&s).is_err(),
                "expected invalid density '{bad_density}' to fail"
            );
        }
    }

    #[test]
    fn natural_random_is_deterministic_respects_only_empty_and_matches_projected_delta() {
        let mut state = default_modal_state(YearOption::Specific(2026), d(2026, 6, 15));
        state.from_date = "2026-01-05".to_string();
        state.to_date = "2026-03-15".to_string();
        state.only_empty_cells = true;

        let locked = BTreeSet::from(["2026-01-12".to_string(), "2026-02-02".to_string()]);
        let current_draft = BTreeMap::from([("2026-05-01".to_string(), 3)]);
        let plan_a = compute_autofill_preview_and_draft(
            &state,
            &BTreeMap::new(),
            &current_draft,
            &locked,
            Some("2026-01-01"),
            Some("2026-12-31"),
            d(2026, 6, 15),
            42,
        )
        .expect("plan a");
        let plan_b = compute_autofill_preview_and_draft(
            &state,
            &BTreeMap::new(),
            &current_draft,
            &locked,
            Some("2026-01-01"),
            Some("2026-12-31"),
            d(2026, 6, 15),
            42,
        )
        .expect("plan b");

        assert_eq!(plan_a, plan_b);
        assert!(!plan_a.next_draft.contains_key("2026-01-12"));
        assert!(!plan_a.next_draft.contains_key("2026-02-02"));
        assert!(plan_a.projected_added_commits > 0);
        let net_delta = plan_a
            .next_draft
            .values()
            .sum::<u32>()
            .saturating_sub(current_draft.values().sum::<u32>());
        assert_eq!(plan_a.projected_added_commits, net_delta);
        assert!(plan_a
            .preview_grid
            .iter()
            .flatten()
            .any(|&lvl| lvl > 0));

        // 0% density is an empty no-op
        state.density_percent = "0".to_string();
        let zero = compute_autofill_preview_and_draft(
            &state,
            &BTreeMap::new(),
            &current_draft,
            &locked,
            Some("2026-01-01"),
            Some("2026-12-31"),
            d(2026, 6, 15),
            42,
        )
        .expect("zero density");
        assert_eq!(zero.projected_added_commits, 0);
        assert_eq!(zero.next_draft, current_draft);
        assert_eq!(zero.preview_grid, [[0; 7]; 20]);
    }

    #[test]
    fn text_pixel_mode_uppercases_skips_locked_and_handles_empty_or_non_ascii() {
        let mut state = default_modal_state(YearOption::Specific(2026), d(2026, 12, 31));
        state.mode = AutoFillMode::TextPixel;
        state.pixel_text = "hi!".to_string();
        state.density_percent = "100".to_string();
        state.min_commits = "1".to_string();
        state.max_commits = "4".to_string();

        let locked = BTreeSet::from(["2026-01-05".to_string()]);
        let plan_lower = compute_autofill_preview_and_draft(
            &state,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &locked,
            Some("2026-01-01"),
            Some("2026-12-31"),
            d(2026, 12, 31),
            1,
        )
        .expect("lowercase text");
        state.pixel_text = "HI!".to_string();
        let plan_upper = compute_autofill_preview_and_draft(
            &state,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &locked,
            Some("2026-01-01"),
            Some("2026-12-31"),
            d(2026, 12, 31),
            1,
        )
        .expect("uppercase text");

        assert_eq!(plan_lower, plan_upper);
        assert!(plan_upper.projected_added_commits > 0);
        assert!(!plan_upper.next_draft.contains_key("2026-01-05"));
        assert_eq!(
            plan_upper.projected_added_commits,
            plan_upper.next_draft.values().sum::<u32>()
        );

        // Non-ASCII / whitespace-only maps to space -> zero lit pixels -> +0 commits
        for blank in ["", "   ", "🎉✨"] {
            state.pixel_text = blank.to_string();
            let empty_plan = compute_autofill_preview_and_draft(
                &state,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &locked,
                Some("2026-01-01"),
                Some("2026-12-31"),
                d(2026, 12, 31),
                1,
            )
            .expect("empty/non-ascii text");
            assert_eq!(empty_plan.projected_added_commits, 0);
            assert!(empty_plan.next_draft.is_empty());
            assert_eq!(empty_plan.preview_grid, [[0; 7]; 20]);
        }
    }

    #[test]
    fn streak_mode_covers_trailing_consecutive_days_and_reduces_weekends() {
        let mut state = default_modal_state(YearOption::Specific(2026), d(2026, 6, 14));
        state.mode = AutoFillMode::Streak;
        state.from_date = "2026-06-01".to_string(); // Mon
        state.to_date = "2026-06-14".to_string(); // Sun (14 days)
        state.min_commits = "1".to_string();
        state.max_commits = "5".to_string();
        state.density_percent = "50".to_string(); // ceil(14 * 0.5) = 7 days: June 8..=14
        state.reduce_weekends = true;
        state.only_empty_cells = true;

        let plan = compute_autofill_preview_and_draft(
            &state,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeSet::new(),
            Some("2026-01-01"),
            Some("2026-12-31"),
            d(2026, 6, 14),
            99,
        )
        .expect("streak plan");

        assert_eq!(plan.next_draft.len(), 7);
        // Weekdays Jun 8..=12 get max_c (5); Sat Jun 13 & Sun Jun 14 get min_c (1)
        assert_eq!(plan.next_draft.get("2026-06-08").copied(), Some(5));
        assert_eq!(plan.next_draft.get("2026-06-12").copied(), Some(5));
        assert_eq!(plan.next_draft.get("2026-06-13").copied(), Some(1));
        assert_eq!(plan.next_draft.get("2026-06-14").copied(), Some(1));
        assert_eq!(plan.projected_added_commits, 5 * 5 + 2);
    }

    #[test]
    fn invalid_mid_typing_returns_err_and_modal_falls_back_to_zero_preview() {
        let mut state = test_state();
        state.from_date = "2026-0".to_string();
        assert!(compute_autofill_preview_and_draft(
            &state,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeSet::new(),
            Some("2026-01-01"),
            Some("2026-12-31"),
            d(2026, 6, 15),
            1,
        )
        .is_err());

        // Passing `preview_plan: None` renders cleanly without panicking.
        let card = overlay_harness::grid(230..770, 100..700);
        let messages = overlay_harness::click_each(open_modal(&state), SIZE, card);
        assert!(messages.contains(&TestMsg::Apply));
    }

    #[test]
    fn buttons_vertically_center_their_inner_content() {
        fn assert_vertically_centered(
            button_node: &iced_runtime::core::layout::Node,
            expected_height: f32,
            name: &str,
        ) {
            let btn_h = button_node.bounds().height;
            assert!(
                (btn_h - expected_height).abs() < 0.5,
                "{name}: expected button height {expected_height}, got {btn_h}"
            );
            let content = button_node
                .children()
                .first()
                .unwrap_or_else(|| panic!("{name}: button must have inner content node"));
            let content_bounds = content.bounds();
            assert!(
                (content_bounds.height - expected_height).abs() < 0.5,
                "{name}: inner content height ({}) must fill button ({expected_height})",
                content_bounds.height
            );
            assert!(
                !content.children().is_empty(),
                "{name}: inner content must have child items"
            );
            let expected_mid = expected_height / 2.0;
            for (idx, child) in content.children().iter().enumerate() {
                let b = child.bounds();
                assert!(
                    b.y > 1.0,
                    "{name} child {idx}: expected vertical centering offset (y > 1.0), got y={}",
                    b.y
                );
                let child_mid = b.y + b.height / 2.0;
                assert!(
                    (child_mid - expected_mid).abs() <= 1.0,
                    "{name} child {idx}: expected center near {expected_mid}, got {child_mid} (bounds={b:?})"
                );
            }
        }

        let state = test_state();
        let root = overlay_harness::layout(open_modal(&state), SIZE);
        // Stack -> [under, opaque(overlay)] (opaque and mouse_area pass layout through directly)
        // overlay Stack -> [backdrop, center] -> container(body) -> body column
        let overlay = &root.children()[1];
        let center_node = &overlay.children()[1];
        let card_container = &center_node.children()[0];
        let body = &card_container.children()[0];

        // mode_tabs is body child[1]: container -> row -> 3 mode_tab_button nodes
        let mode_tabs_container = &body.children()[1];
        let mode_tabs_row = &mode_tabs_container.children()[0];
        assert_eq!(mode_tabs_row.children().len(), 3);
        for (idx, tab_btn) in mode_tabs_row.children().iter().enumerate() {
            assert_vertically_centered(tab_btn, 30.0, &format!("mode_tab_button[{idx}]"));
        }

        // footer is the last child of body: row -> [note, space, cancel_btn, apply_btn]
        let footer = body.children().last().expect("footer row");
        assert_eq!(footer.children().len(), 4);
        assert_vertically_centered(&footer.children()[2], 32.0, "cancel_btn");
        assert_vertically_centered(&footer.children()[3], 32.0, "apply_btn");
    }
}
