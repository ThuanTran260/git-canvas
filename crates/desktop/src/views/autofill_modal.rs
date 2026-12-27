use git_canvas_core::{lang, t, tf};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use chrono::{Datelike, Duration, NaiveDate};
use git_canvas_core::autofill::AutoFillConfig;
use git_canvas_core::calendar::{get_range_for_year, YearOption};
use git_canvas_core::models::DayContribution;
use iced::widget::{
    canvas, center, column, container, mouse_area, opaque, row, slider, space, text,
    text_input, Stack,
};
use iced::{
    mouse, Alignment, Background, Color, Element, Length, Point, Rectangle, Renderer,
    Size, Theme,
};

use crate::glass;
use crate::icons::{self, IconKind};
use crate::theme::{self, role, radii};
use crate::views::steps::input_style;
use crate::widgets::check::check;
use crate::widgets::field::field;
use crate::widgets::notice::{with_notice, Notice};
use crate::widgets::overlay::{inert, reveal, SWALLOWS_FROM};
use crate::widgets::pressable::{pressable, ButtonKind};
use crate::widgets::selection_bar::{selection_list, Axis};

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
            Self::NaturalRandom => t!("Ngẫu nhiên tự nhiên", "Natural random"),
            Self::TextPixel => t!("Vẽ chữ / Pixel", "Text / Pixel"),
            Self::Streak => t!("Chuỗi liên tục", "Streak"),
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
        .ok_or_else(|| t!(
            "Ngày bắt đầu phải đúng định dạng YYYY-MM-DD.",
            "The start date must be in the form YYYY-MM-DD."
        ).to_string())?;
    let to = parse_strict_ymd(&state.to_date)
        .ok_or_else(|| t!(
            "Ngày kết thúc phải đúng định dạng YYYY-MM-DD.",
            "The end date must be in the form YYYY-MM-DD."
        ).to_string())?;
    if from > to {
        return Err(t!(
            "Ngày bắt đầu không được lớn hơn ngày kết thúc.",
            "The start date cannot be after the end date."
        ).to_string());
    }

    let min_commits = state
        .min_commits
        .trim()
        .parse::<u32>()
        .map_err(|_| t!(
            "Số commit tối thiểu phải là số nguyên dương.",
            "The minimum number of commits must be a positive whole number."
        ).to_string())?;
    let max_commits = state
        .max_commits
        .trim()
        .parse::<u32>()
        .map_err(|_| t!(
            "Số commit tối đa phải là số nguyên dương.",
            "The maximum number of commits must be a positive whole number."
        ).to_string())?;
    if min_commits == 0 || max_commits == 0 {
        return Err(t!(
            "Số commit tối thiểu và tối đa phải >= 1.",
            "The minimum and maximum number of commits must be at least 1."
        ).to_string());
    }
    if min_commits > 50 || max_commits > 50 {
        return Err(t!(
            "Số commit mỗi ngày không được vượt quá 50.",
            "A day cannot have more than 50 commits."
        ).to_string());
    }
    if min_commits > max_commits {
        return Err(t!(
            "Số commit tối thiểu không được lớn hơn tối đa.",
            "The minimum number of commits cannot be above the maximum."
        ).to_string());
    }

    let density_percent = state
        .density_percent
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|&d| d <= 100)
        .ok_or_else(|| t!(
            "Mật độ phải là số nguyên từ 0 đến 100%.",
            "The density must be a whole number from 0 to 100%."
        ).to_string())?;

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
                || fetched_days.get(date_str).is_some_and(|d| d.count > 0)
                || current_draft.get(date_str).is_some_and(|&count| count > 0))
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
    /// How far the modal has come in, `0.0..=1.0`.
    pub progress: f32,
    /// On its way out: still drawn, but it takes no input.
    pub closing: bool,
}

struct MiniHeatmapPreview {
    grid: [[u8; PREVIEW_ROWS]; PREVIEW_COLS],
}

#[derive(Clone, PartialEq, Eq)]
struct MiniHeatmapKey {
    grid: [[u8; PREVIEW_ROWS]; PREVIEW_COLS],
    width_bits: u32,
    height_bits: u32,
}

#[derive(Default)]
struct MiniHeatmapCacheState {
    cache: canvas::Cache,
    last_key: RefCell<Option<MiniHeatmapKey>>,
}

impl<Message> canvas::Program<Message> for MiniHeatmapPreview {
    type State = MiniHeatmapCacheState;

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let key = MiniHeatmapKey {
            grid: self.grid,
            width_bits: bounds.width.to_bits(),
            height_bits: bounds.height.to_bits(),
        };
        {
            let mut last = state.last_key.borrow_mut();
            if last.as_ref() != Some(&key) {
                state.cache.clear();
                *last = Some(key);
            }
        }

        vec![state.cache.draw(renderer, bounds.size(), |frame| {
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
                    let fill = role::HEAT[usize::from(level.min(4))];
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
                                .with_color(role::BORDER_SOLID.scale_alpha(0.40))
                                .with_width(1.0),
                        );
                    }
                }
            }
        })]
    }
}

fn mode_tab_button<'a, Message: Clone + 'a>(
    mode: AutoFillMode,
    active: bool,
    on_select: fn(AutoFillMode) -> Message,
) -> Element<'a, Message> {
    pressable(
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
        ButtonKind::Segment,
        Some(on_select(mode)),
    )
    .selected(active)
    .width(Length::Fill)
    .height(Length::Fixed(30.0))
    .padding([0, 8])
    .into()
}

pub fn autofill_modal_overlay<'a, Message: Clone + 'a>(
    props: AutoFillModalProps<'a, Message>,
) -> Element<'a, Message> {
    let progress = props.progress.clamp(0.0, 1.0);
    let backdrop = mouse_area(
        container(space::Space::new().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(role::SCRIM.scale_alpha(0.62 * progress))),
                ..container::Style::default()
            }),
    )
    .on_press(props.on_close.clone());

    let close_btn = pressable(
        container(icons::icon(IconKind::Close, 14.0, role::SECONDARY_LABEL))
            .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center),
        ButtonKind::Secondary,
        Some(props.on_close.clone()),
    )
    .width(Length::Fixed(28.0))
    .height(Length::Fixed(28.0))
    .padding(0);

    let header = row![
        row![
            icons::icon(IconKind::MagicWand, 16.0, role::PRIMARY),
            text(t!("Auto-fill biểu đồ đóng góp", "Auto-fill the contribution graph"))
                .font(theme::UI_FONT_SEMIBOLD)
                .size(15)
                .color(role::LABEL),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        space::horizontal(),
        close_btn,
    ]
    .align_y(Alignment::Center);

    let mode_tabs = container(selection_list(
        AutoFillMode::ALL
            .into_iter()
            .map(|mode| {
                mode_tab_button(
                    mode,
                    props.state.mode == mode,
                    props.on_select_mode,
                )
            })
            .collect(),
        AutoFillMode::ALL
            .iter()
            .position(|mode| *mode == props.state.mode),
        Axis::Horizontal,
        4.0,
        crate::motion::reduced_motion(),
        glass::segment_bar(),
    ))
    .padding(3)
    .width(Length::Fill)
    .style(glass::sub_card_style);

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
                text(t!("Xem trước mẫu tô (20 tuần mẫu)", "Pattern preview (20 sample weeks)"))
                    .size(12)
                    .color(role::SECONDARY_LABEL),
                space::horizontal(),
                text(tf!(
                    "Dự kiến: +{projected_added} commits";
                    "Expected: +{}", lang::plural(projected_added, "commit")
                ))
                    .font(theme::UI_FONT_MEDIUM)
                    .size(11)
                    .color(glass::accent_text()),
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
    .style(glass::sub_card_style);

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
                text(t!("Mật độ phủ ô", "Density"))
                    .font(theme::UI_FONT_MEDIUM)
                    .size(12)
                    .color(role::LABEL),
                space::horizontal(),
                text(format!("{density_val}%"))
                    .font(theme::UI_FONT_MEDIUM)
                    .size(11)
                    .color(glass::accent_text()),
            ]
            .align_y(Alignment::Center),
            slider(0..=100u8, density_val, props.on_density_slider_change)
                .width(Length::Fill)
                .style(theme::github_slider_style),
            row![
                text(t!("Cường độ:", "Range:")).size(12).color(role::SECONDARY_LABEL),
                field(
                    text_input("1", &props.state.min_commits)
                        .on_input(props.on_min_commits_change)
                        .padding([4, 6])
                        .size(11)
                        .font(theme::UI_FONT)
                        .width(Length::Fixed(40.0))
                        .style(input_style),
                    true,
                ),
                text("–").size(12).color(role::SECONDARY_LABEL),
                field(
                    text_input("5", &props.state.max_commits)
                        .on_input(props.on_max_commits_change)
                        .padding([4, 6])
                        .size(11)
                        .font(theme::UI_FONT)
                        .width(Length::Fixed(40.0))
                        .style(input_style),
                    true,
                ),
                text(t!("commit/ô", "commits/day"))
                    .size(12)
                    .color(role::SECONDARY_LABEL)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        ]
        .spacing(10),
    )
    .padding(12)
    .width(Length::FillPortion(1))
    .style(glass::sub_card_style);

    let right_card = container(
        column![
            text(t!("Khoảng ngày áp dụng", "Date range"))
                .font(theme::UI_FONT_MEDIUM)
                .size(12)
                .color(role::LABEL),
            row![
                field(
                    text_input("2026-01-01", &props.state.from_date)
                        .on_input(props.on_from_date_change)
                        .padding([5, 8])
                        .size(11)
                        .font(theme::MONO_FONT_MEDIUM)
                        .width(Length::Fill)
                        .style(input_style),
                    true,
                ),
                text("→").size(12).color(role::SECONDARY_LABEL),
                field(
                    text_input("2026-12-31", &props.state.to_date)
                        .on_input(props.on_to_date_change)
                        .padding([5, 8])
                        .size(11)
                        .font(theme::MONO_FONT_MEDIUM)
                        .width(Length::Fill)
                        .style(input_style),
                    true,
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            text(tf!("Năm đang chọn: {}", "Selected year: {}", props.year_label))
                .size(12)
                .color(role::SECONDARY_LABEL),
        ]
        .spacing(10),
    )
    .padding(12)
    .width(Length::FillPortion(1))
    .style(glass::sub_card_style);

    let cards_row = row![left_card, right_card].spacing(10).width(Length::Fill);

    let only_empty_toggle = check(
        props.state.only_empty_cells,
        t!(
            "Chỉ tô ô trống (giữ commit cũ và ngày đã tô)",
            "Empty days only (keeps commits and painted days)"
        ),
        Some((props.on_toggle_only_empty_cells)(!props.state.only_empty_cells)),
    )
    .size(15.0)
    .text_size(12.0);

    let weekend_toggle = check(
        props.state.reduce_weekends,
        t!("Giảm mật độ cuối tuần", "Fewer on weekends"),
        Some((props.on_toggle_reduce_weekends)(!props.state.reduce_weekends)),
    )
    .size(15.0)
    .text_size(12.0);

    let checkboxes_row = row![only_empty_toggle, space::horizontal(), weekend_toggle]
        .spacing(12)
        .align_y(Alignment::Center);

    let cancel_btn = pressable(
        container(
            text(t!("Hủy", "Cancel"))
                .font(theme::UI_FONT_SEMIBOLD)
                .size(12),
        )
        .height(Length::Fill)
        .align_y(Alignment::Center),
        ButtonKind::Secondary,
        Some(props.on_close),
    )
    .height(Length::Fixed(32.0))
    .padding([0, 14]);

    let apply_btn = pressable(
        row![
            icons::icon(IconKind::Check, 14.0, Color::WHITE),
            text(t!("Áp dụng vào nháp", "Apply to draft"))
                .font(theme::UI_FONT_SEMIBOLD)
                .size(12),
        ]
        .spacing(6)
        .height(Length::Fill)
        .align_y(Alignment::Center),
        ButtonKind::Primary,
        (!props.busy).then_some(props.on_apply),
    )
    .height(Length::Fixed(32.0))
    .padding([0, 14]);

    let footer = row![
        text(t!("Chỉ lưu vào nháp, chưa tạo commit", "Changes the draft only, creates no commits"))
            .size(12)
            .color(role::SECONDARY_LABEL),
        space::horizontal(),
        cancel_btn,
        apply_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut body = column![header, mode_tabs].spacing(12);
    if props.state.mode == AutoFillMode::TextPixel {
        body = body.push(
            field(
                text_input(
                    t!(
                        "Chữ hiển thị trên biểu đồ (A–Z, 0–9)",
                        "Text to draw on the graph (A–Z, 0–9)"
                    ),
                    &props.state.pixel_text,
                )
                .on_input(props.on_pixel_text_change)
                .padding([7, 10])
                .size(12)
                .font(theme::UI_FONT)
                .style(input_style),
                true,
            ),
        );
    }
    let invalid = props.state.validation_error.as_deref();
    body = body.push(preview_card).push(cards_row).push(with_notice(
        Some(checkboxes_row.into()),
        invalid.map(|err| Notice::new(err, role::DANGER)),
        12.0,
    ));
    body = body.push(footer);

    let modal_card = mouse_area(reveal(
        container(body)
            .padding(18)
            .width(Length::Fixed(MODAL_WIDTH_PX)),
        progress,
        glass::modal_card_style,
    ))
    .on_press(props.on_absorb_click);

    let overlay = Stack::new()
        .width(Length::Fill)
        .height(Length::Fill)
        .push(backdrop)
        .push(
            center(modal_card)
                .width(Length::Fill)
                .height(Length::Fill),
        );

    // No mouse button or wheel event may reach the workspace underneath. On its way out the
    // modal does nothing with them either, but still swallows them until it is nearly gone.
    inert(opaque(overlay), props.closing, progress >= SWALLOWS_FROM)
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
        modal_at(state, 1.0, false)
    }

    fn modal_at(state: &AutoFillModalState, progress: f32, closing: bool) -> Element<'_, TestMsg> {
        let under = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(TestMsg::Under)
            .on_right_press(TestMsg::Under)
            .on_middle_press(TestMsg::Under)
            .on_scroll(|_| TestMsg::Under);
        Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(under)
            .push(modal_layer(state, progress, closing))
            .into()
    }

    fn modal_layer(state: &AutoFillModalState, progress: f32, closing: bool) -> Element<'_, TestMsg> {
        autofill_modal_overlay(AutoFillModalProps {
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
            progress,
            closing,
        })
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

    /// The two switches: a node with a box of 15 px beside the node of its label.
    fn switch_labels(node: &iced::advanced::layout::Node, found: &mut Vec<Size>) {
        if let [mark, label] = node.children() {
            if mark.size() == Size::new(15.0, 15.0) {
                found.push(label.size());
            }
        }
        node.children().iter().for_each(|child| switch_labels(child, found));
    }

    #[test]
    fn the_switches_stand_on_one_line_in_both_languages() {
        use git_canvas_core::lang::{with_lang, Lang};
        for lang in [Lang::Vi, Lang::En] {
            with_lang(lang, || {
                let state = test_state();
                let view = modal_at(&state, 1.0, false);
                let (node, _, _) = crate::ui_audit_tests::measure_and_audit(view, SIZE, "autofill");
                let mut labels = Vec::new();
                switch_labels(&node, &mut labels);
                assert_eq!(labels.len(), 2, "{lang:?}: {labels:?}");
                for label in &labels {
                    assert!(label.height < 20.0, "{lang:?}: a label wraps: {labels:?}");
                }
            });
        }
    }

    #[test]
    fn a_closing_modal_swallows_clicks_and_the_wheel() {
        let state = test_state();
        for at in backdrop_and_card() {
            for button in overlay_harness::BUTTONS {
                let messages =
                    overlay_harness::press(modal_at(&state, 0.9, true), SIZE, at, button);
                assert_eq!(messages, vec![], "{button:?} at {at:?}");
            }
            let wheel = overlay_harness::scroll(modal_at(&state, 0.9, true), SIZE, at);
            assert_eq!(wheel, vec![], "wheel at {at:?}");
        }
        let everywhere = overlay_harness::grid(220..780, 150..650);
        let messages = overlay_harness::click_each(modal_at(&state, 0.9, true), SIZE, everywhere);
        assert_eq!(messages, vec![]);
    }

    /// A modal on its way out with `left` of the way still to go, over one button that fills
    /// the window.
    fn closing_over_a_button(state: &AutoFillModalState, left: f32) -> Element<'_, TestMsg> {
        let below = iced::widget::button(space::Space::new().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press(TestMsg::Under);
        Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(mouse_area(below).on_release(TestMsg::Under).on_scroll(|_| TestMsg::Under))
            .push(modal_layer(state, left, true))
            .into()
    }

    #[test]
    fn a_nearly_gone_modal_lets_clicks_through_but_keeps_what_it_swallowed() {
        use crate::widgets::test_rig::Rig;
        use iced::mouse::{Button, Event as Mouse, ScrollDelta};
        use iced::Event;

        let down = Event::Mouse(Mouse::ButtonPressed(Button::Left));
        let up = Event::Mouse(Mouse::ButtonReleased(Button::Left));
        let wheel = Event::Mouse(Mouse::WheelScrolled {
            delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
        });
        let state = test_state();
        for at in backdrop_and_card() {
            let mut rig = Rig::new(SIZE.width, SIZE.height);
            rig.point(at.x, at.y);
            let click = [down.clone(), up.clone()];
            let (held, _) = rig.send(closing_over_a_button(&state, 0.12), &click);
            assert_eq!(held, vec![], "click at {at:?}, 0.12");
            let (held, _) =
                rig.send(closing_over_a_button(&state, 0.12), std::slice::from_ref(&wheel));
            assert_eq!(held, vec![], "wheel at {at:?}, 0.12");

            let (through, _) = rig.send(closing_over_a_button(&state, 0.08), &click);
            assert_eq!(through, vec![TestMsg::Under], "click at {at:?}, 0.08");
            let (through, _) =
                rig.send(closing_over_a_button(&state, 0.08), std::slice::from_ref(&wheel));
            assert_eq!(through, vec![TestMsg::Under], "wheel at {at:?}, 0.08");

            let (held, _) =
                rig.send(closing_over_a_button(&state, 0.12), std::slice::from_ref(&down));
            assert_eq!(held, vec![]);
            let (held, _) =
                rig.send(closing_over_a_button(&state, 0.08), std::slice::from_ref(&up));
            assert_eq!(held, vec![], "the release of a swallowed press, at {at:?}");
        }
    }

    #[test]
    fn a_half_open_modal_is_a_whole_panel_over_a_half_dark_scrim() {
        use crate::widgets::test_rig::{distance, Rig};

        crate::motion::set_reduced_motion(false);
        let state = test_state();
        let shot = |progress: f32| {
            let mut rig = Rig::new(SIZE.width, SIZE.height);
            rig.frame(0, modal_at(&state, progress, false))
        };
        let (closed, half, open) = (shot(0.001), shot(0.5), shot(1.0));
        let root = overlay_harness::layout(open_modal(&state), SIZE);
        let card = root.children()[1].children()[1].children()[0].bounds();
        let middle = card.center_y() as u32;
        // The blank padding inside the left edge is panel half way; the edge itself is not yet.
        let (edge, inside) = (card.x as u32 + 2, card.x as u32 + 12);
        assert!(distance(half.pixel(inside, middle), closed.pixel(inside, middle)) > 6);
        assert!(distance(open.pixel(edge, middle), half.pixel(edge, middle)) > 6, "still growing");
        // The top of the panel is there too: nothing unfolds from the middle.
        let top = card.y as u32 + 12;
        assert!(distance(half.pixel(card.center_x() as u32, top), closed.pixel(card.center_x() as u32, top)) > 6);
        let scrim = |shot: &crate::widgets::test_rig::Shot| shot.pixel(20, 20)[2];
        assert!(scrim(&open) < scrim(&half) && scrim(&half) < scrim(&closed));
    }

    #[test]
    fn the_mode_segments_share_one_sliding_bar() {
        use crate::widgets::test_rig::Rig;

        crate::motion::set_reduced_motion(false);
        let mut state = test_state();
        let mut rig = Rig::new(SIZE.width, SIZE.height);
        let root = overlay_harness::layout(open_modal(&state), SIZE);
        let body = &root.children()[1].children()[1].children()[0].children()[0];
        let tabs = &body.children()[1];
        let card = root.children()[1].children()[1].children()[0].bounds();
        let row = tabs.children()[0].bounds();
        let y = (card.y + body.bounds().y + tabs.bounds().y + row.y + 4.0) as u32;
        // The accent along the top of the segment row: where the bar is.
        let accent = |shot: &crate::widgets::test_rig::Shot| -> Vec<u32> {
            (0..SIZE.width as u32)
                .filter(|x| {
                    let [r, g, b] = shot.pixel(*x, y);
                    b > 180 && r < 80 && g < 160
                })
                .collect()
        };
        let before = accent(&rig.frame(0, open_modal(&state)));
        assert!(!before.is_empty());
        state.mode = AutoFillMode::Streak;
        rig.frame(1000, open_modal(&state));
        rig.frame(1016, open_modal(&state));
        let mid = accent(&rig.frame(1080, open_modal(&state)));
        rig.frame(3000, open_modal(&state));
        let after = accent(&rig.frame(3016, open_modal(&state)));
        let start = |xs: &[u32]| xs.first().copied().expect("a bar");
        assert!(
            start(&before) < start(&mid) && start(&mid) < start(&after),
            "{} {} {}",
            start(&before),
            start(&mid),
            start(&after)
        );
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
    fn autofill_modal_swallows_the_wheel() {
        let state = test_state();
        // The card, then the dimmed backdrop beside it.
        for at in [Point::new(500.0, 400.0), Point::new(40.0, 400.0)] {
            let messages = overlay_harness::scroll(open_modal(&state), SIZE, at);
            assert!(!messages.contains(&TestMsg::Under), "at {at:?}: {messages:?}");
        }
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

    #[test]
    fn empty_days_only_keeps_painted_days() {
        for mode in [AutoFillMode::NaturalRandom, AutoFillMode::TextPixel, AutoFillMode::Streak] {
            let mut state = default_modal_state(YearOption::Specific(2026), d(2026, 6, 15));
            state.mode = mode;
            state.pixel_text = "HI".to_string();
            state.density_percent = "100".to_string();
            state.reduce_weekends = false;
            state.min_commits = "1".to_string();
            state.max_commits = "1".to_string();
            let fill = |state: &AutoFillModalState, painted: &BTreeMap<String, u32>| {
                compute_autofill_preview_and_draft(
                    state,
                    &BTreeMap::new(),
                    painted,
                    &BTreeSet::new(),
                    Some("2026-01-01"),
                    Some("2026-12-31"),
                    d(2026, 6, 15),
                    1,
                )
                .expect("plan")
            };
            // A day that this mode fills.
            let empty = fill(&state, &BTreeMap::new()).next_draft;
            let day = empty.keys().next().expect("a filled day").clone();
            let painted = BTreeMap::from([(day.clone(), 9)]);

            let kept = fill(&state, &painted);
            assert_eq!(kept.next_draft.get(&day).copied(), Some(9), "{mode:?}");
            // Control: with the switch off it is filled over, as before.
            state.only_empty_cells = false;
            assert_eq!(fill(&state, &painted).next_draft.get(&day).copied(), Some(1), "{mode:?}");
        }
    }
}
