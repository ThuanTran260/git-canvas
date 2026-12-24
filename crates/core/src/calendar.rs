use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate};

use crate::models::DayContribution;

const MONTH_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YearOption {
    LastYear,
    Specific(i32),
}

impl YearOption {
    pub fn as_api_string(&self) -> String {
        match self {
            Self::LastYear => "last-year".to_string(),
            Self::Specific(year) => year.to_string(),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::LastYear => "Last year".to_string(),
            Self::Specific(year) => year.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarCell {
    pub date: String,
    pub day_of_week: u8,
    pub in_range: bool,
    pub is_future: bool,
    pub existing_count: u32,
    pub existing_level: u8,
    pub planned_count: u32,
    pub total_count: u32,
    pub display_level: u8,
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthLabel {
    pub label: String,
    pub week_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarGrid {
    pub weeks: Vec<Vec<CalendarCell>>,
    pub month_labels: Vec<MonthLabel>,
    pub range_start: String,
    pub range_end: String,
    pub total_existing: u32,
    pub total_planned: u32,
}

fn format_date(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

pub(crate) fn parse_date(date_str: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(date_str, "%Y-%m-%d").ok()
}

pub fn get_range_for_year(year: YearOption, today: NaiveDate) -> (String, String) {
    match year {
        YearOption::LastYear => {
            let start = today - Duration::days(364);
            (format_date(start), format_date(today))
        }
        YearOption::Specific(y) => (format!("{y:04}-01-01"), format!("{y:04}-12-31")),
    }
}

pub fn get_year_options(current_year: i32) -> Vec<(YearOption, String)> {
    (current_year - 5..=current_year)
        .rev()
        .map(|y| (YearOption::Specific(y), y.to_string()))
        .collect()
}

pub fn find_adjacent_grid_cell<'a>(
    weeks: &'a [Vec<CalendarCell>],
    date: &str,
    dir: GridDirection,
) -> Option<&'a CalendarCell> {
    let step: isize = match dir {
        GridDirection::Up => -1,
        GridDirection::Down => 1,
        GridDirection::Left => -7,
        GridDirection::Right => 7,
    };

    let cells: Vec<&CalendarCell> = weeks.iter().flat_map(|w| w.iter()).collect();
    let index = cells.iter().position(|cell| cell.date == date)?;

    let mut i = index as isize + step;
    while i >= 0 && (i as usize) < cells.len() {
        let candidate = cells[i as usize];
        if candidate.in_range {
            return Some(candidate);
        }
        i += step;
    }
    None
}

fn compute_quartile_thresholds(counts: &[u32]) -> [u32; 3] {
    thresholds_for_max(counts.iter().copied().max().unwrap_or(0))
}

/// Level boundaries for a grid whose largest in-range total is `max` (0 = no data).
fn thresholds_for_max(max: u32) -> [u32; 3] {
    if max == 0 {
        return [1, 3, 6];
    }
    if max <= 4 {
        return [1, 2, 3];
    }
    let max_f = f64::from(max);
    let q1 = (max_f * 0.25).ceil().max(1.0) as u32;
    let q2 = ((max_f * 0.5).ceil() as u32).max(q1 + 1);
    let q3 = ((max_f * 0.75).ceil() as u32).max(q2 + 1);
    [q1, q2, q3]
}

fn count_to_level(count: u32, thresholds: [u32; 3]) -> u8 {
    if count == 0 {
        0
    } else if count <= thresholds[0] {
        1
    } else if count <= thresholds[1] {
        2
    } else if count <= thresholds[2] {
        3
    } else {
        4
    }
}

/// Level boundaries derived from the in-range totals of a grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelScale {
    pub thresholds: [u32; 3],
    pub max_total: u32,
}

impl LevelScale {
    pub fn from_grid(grid: &CalendarGrid) -> Self {
        let totals: Vec<u32> = grid
            .weeks
            .iter()
            .flatten()
            .filter(|cell| cell.in_range)
            .map(|cell| cell.total_count)
            .collect();
        Self {
            thresholds: compute_quartile_thresholds(&totals),
            max_total: totals.iter().copied().max().unwrap_or(0),
        }
    }

    pub fn preset_counts(&self) -> [u32; 4] {
        let [q1, q2, q3] = self.thresholds;
        [q1, q2, q3, self.max_total.max(q3 + 1)]
    }

    pub fn level_for(&self, count: u32) -> u8 {
        if count == 0 {
            0
        } else if self.exceeds_max(count) {
            4
        } else {
            count_to_level(count, self.thresholds)
        }
    }

    /// True when painting `count` would raise the max enough to move the thresholds,
    /// i.e. make other cells look lighter.
    pub fn exceeds_max(&self, count: u32) -> bool {
        self.max_total > 0
            && count > self.max_total
            && thresholds_for_max(count) != self.thresholds
    }
}

struct RawDay {
    date: String,
    day_of_week: u8,
    month0: usize,
    in_range: bool,
    is_future: bool,
    existing_count: u32,
    existing_level: u8,
    planned_count: u32,
}

pub fn build_calendar_grid(
    year: YearOption,
    today: NaiveDate,
    fetched_days: &BTreeMap<String, DayContribution>,
    draft_counts: &BTreeMap<String, u32>,
    only_empty_cells: bool,
) -> CalendarGrid {
    let (range_start, range_end) = get_range_for_year(year, today);
    let (Some(start_date), Some(end_date)) = (parse_date(&range_start), parse_date(&range_end))
    else {
        return CalendarGrid {
            weeks: Vec::new(),
            month_labels: Vec::new(),
            range_start,
            range_end,
            total_existing: 0,
            total_planned: 0,
        };
    };

    let grid_start = start_date - Duration::days(i64::from(start_date.weekday().num_days_from_sunday()));
    let grid_end = end_date + Duration::days(i64::from(6 - end_date.weekday().num_days_from_sunday()));

    let mut raw_days = Vec::new();
    let mut cur = grid_start;
    while cur <= grid_end {
        let date_str = format_date(cur);
        let in_range = cur >= start_date && cur <= end_date;
        let is_future = cur > today;
        let fetched = fetched_days.get(&date_str);
        let existing_count = fetched.map_or(0, |d| d.count);
        let existing_level = fetched.map_or(0, |d| d.level);
        let planned_count = if in_range && !is_future {
            draft_counts.get(&date_str).copied().unwrap_or(0)
        } else {
            0
        };

        raw_days.push(RawDay {
            date: date_str,
            day_of_week: cur.weekday().num_days_from_sunday() as u8,
            month0: cur.month0() as usize,
            in_range,
            is_future,
            existing_count,
            existing_level,
            planned_count,
        });

        let Some(next) = cur.succ_opt() else {
            break;
        };
        cur = next;
    }

    let combined_counts: Vec<u32> = raw_days
        .iter()
        .filter(|d| d.in_range)
        .map(|d| d.existing_count.saturating_add(d.planned_count))
        .collect();
    let thresholds = compute_quartile_thresholds(&combined_counts);
    let has_any_planned = raw_days.iter().any(|d| d.planned_count > 0);

    let mut weeks = Vec::with_capacity(raw_days.len().div_ceil(7));
    let mut month_labels = Vec::new();
    let mut last_week_idx: isize = -3;
    let mut prev_month: Option<usize> = None;
    let mut total_existing: u32 = 0;
    let mut total_planned: u32 = 0;

    for (week_index, chunk) in raw_days.chunks(7).enumerate() {
        let mut first_in_range_month: Option<usize> = None;
        let mut week_cells = Vec::with_capacity(chunk.len());

        for item in chunk {
            let total_count = item.existing_count.saturating_add(item.planned_count);
            if item.in_range {
                if first_in_range_month.is_none() {
                    first_in_range_month = Some(item.month0);
                }
                total_existing = total_existing.saturating_add(item.existing_count);
                total_planned = total_planned.saturating_add(item.planned_count);
            }

            let display_level = if !has_any_planned && item.existing_count > 0 {
                item.existing_level
            } else {
                count_to_level(total_count, thresholds)
            };

            let locked =
                !item.in_range || item.is_future || (only_empty_cells && item.existing_count > 0);

            week_cells.push(CalendarCell {
                date: item.date.clone(),
                day_of_week: item.day_of_week,
                in_range: item.in_range,
                is_future: item.is_future,
                existing_count: item.existing_count,
                existing_level: item.existing_level,
                planned_count: item.planned_count,
                total_count,
                display_level,
                locked,
            });
        }

        if let Some(month) = first_in_range_month {
            if prev_month != Some(month) {
                if (week_index as isize) - last_week_idx >= 2 {
                    if let Some(&label) = MONTH_SHORT.get(month) {
                        month_labels.push(MonthLabel {
                            label: label.to_string(),
                            week_index,
                        });
                    }
                    last_week_idx = week_index as isize;
                }
                prev_month = Some(month);
            }
        }

        weeks.push(week_cells);
    }

    CalendarGrid {
        weeks,
        month_labels,
        range_start,
        range_end,
        total_existing,
        total_planned,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).expect("valid test date")
    }

    fn contrib(date: &str, count: u32, level: u8) -> DayContribution {
        DayContribution {
            date: date.to_string(),
            count,
            level,
        }
    }

    #[test]
    fn year_option_api_strings_and_labels() {
        assert_eq!(YearOption::LastYear.as_api_string(), "last-year");
        assert_eq!(YearOption::LastYear.label(), "Last year");
        assert_eq!(YearOption::Specific(2025).as_api_string(), "2025");
        assert_eq!(YearOption::Specific(2025).label(), "2025");
    }

    #[test]
    fn get_range_for_year_last_year_and_specific() {
        let today = d(2025, 3, 15);
        assert_eq!(
            get_range_for_year(YearOption::LastYear, today),
            ("2024-03-16".to_string(), "2025-03-15".to_string())
        );
        assert_eq!(
            get_range_for_year(YearOption::Specific(2024), today),
            ("2024-01-01".to_string(), "2024-12-31".to_string())
        );
    }

    #[test]
    fn get_year_options_returns_six_calendar_years() {
        let options = get_year_options(2026);
        assert_eq!(options[0].0, YearOption::Specific(2026));
        assert_eq!(
            options,
            vec![
                (YearOption::Specific(2026), "2026".to_string()),
                (YearOption::Specific(2025), "2025".to_string()),
                (YearOption::Specific(2024), "2024".to_string()),
                (YearOption::Specific(2023), "2023".to_string()),
                (YearOption::Specific(2022), "2022".to_string()),
                (YearOption::Specific(2021), "2021".to_string()),
            ]
        );
    }

    #[test]
    fn find_adjacent_grid_cell_arrow_navigation_and_skips_out_of_range() {
        let grid = build_calendar_grid(
            YearOption::Specific(2024),
            d(2026, 1, 1),
            &BTreeMap::new(),
            &BTreeMap::new(),
            false,
        );

        // 2024-01-01 is Monday (week 0 starts Sunday 2023-12-31 which is out of range)
        assert_eq!(
            find_adjacent_grid_cell(&grid.weeks, "2024-01-01", GridDirection::Down)
                .map(|c| c.date.as_str()),
            Some("2024-01-02")
        );
        assert_eq!(
            find_adjacent_grid_cell(&grid.weeks, "2024-01-01", GridDirection::Right)
                .map(|c| c.date.as_str()),
            Some("2024-01-08")
        );
        // Crosses Saturday -> Sunday boundary chronologically
        assert_eq!(
            find_adjacent_grid_cell(&grid.weeks, "2024-01-06", GridDirection::Down)
                .map(|c| c.date.as_str()),
            Some("2024-01-07")
        );
        // First visible day cannot move up or left into out-of-range 2023-12-31
        assert_eq!(
            find_adjacent_grid_cell(&grid.weeks, "2024-01-01", GridDirection::Up),
            None
        );
        assert_eq!(
            find_adjacent_grid_cell(&grid.weeks, "2024-01-01", GridDirection::Left),
            None
        );
        // Last visible day cannot move down into out-of-range 2025-01-01
        assert_eq!(
            find_adjacent_grid_cell(&grid.weeks, "2024-12-31", GridDirection::Down),
            None
        );
        // Left from 2024-01-07 (Sunday of week 1) skips out-of-range 2023-12-31 and lands on None
        assert_eq!(
            find_adjacent_grid_cell(&grid.weeks, "2024-01-07", GridDirection::Left),
            None
        );
        // Unknown date
        assert_eq!(
            find_adjacent_grid_cell(&grid.weeks, "1999-01-01", GridDirection::Down),
            None
        );
    }

    #[test]
    fn build_calendar_grid_preserves_existing_levels_when_no_draft() {
        let mut fetched = BTreeMap::new();
        fetched.insert("2024-03-05".to_string(), contrib("2024-03-05", 10, 2));
        fetched.insert("2024-03-06".to_string(), contrib("2024-03-06", 20, 4));

        let grid = build_calendar_grid(
            YearOption::Specific(2024),
            d(2024, 12, 31),
            &fetched,
            &BTreeMap::new(),
            true,
        );

        let all_cells: Vec<&CalendarCell> = grid.weeks.iter().flatten().collect();
        let c1 = all_cells.iter().find(|c| c.date == "2024-03-05").unwrap();
        assert_eq!(c1.display_level, 2);
        assert!(c1.locked);
        assert_eq!(grid.total_existing, 30);
        assert_eq!(grid.total_planned, 0);

        let empty = all_cells.iter().find(|c| c.date == "2024-03-07").unwrap();
        assert_eq!(empty.display_level, 0);
        assert!(!empty.locked);
    }

    #[test]
    fn build_calendar_grid_computes_quartile_levels_and_locks_future_and_existing() {
        let mut fetched = BTreeMap::new();
        fetched.insert("2025-01-02".to_string(), contrib("2025-01-02", 4, 2));
        let mut draft = BTreeMap::new();
        draft.insert("2025-01-03".to_string(), 8);
        draft.insert("2025-06-01".to_string(), 5); // future relative to today 2025-03-01

        let grid = build_calendar_grid(
            YearOption::Specific(2025),
            d(2025, 3, 1),
            &fetched,
            &draft,
            true,
        );

        let all_cells: Vec<&CalendarCell> = grid.weeks.iter().flatten().collect();
        let existing = all_cells.iter().find(|c| c.date == "2025-01-02").unwrap();
        assert!(existing.locked);
        // max = 8 -> quartiles ceil(2)=2, max(3,4)=4, max(5,6)=6 -> 4 is level 2
        assert_eq!(existing.display_level, 2);

        let planned = all_cells.iter().find(|c| c.date == "2025-01-03").unwrap();
        assert!(!planned.locked);
        assert_eq!(planned.planned_count, 8);
        assert_eq!(planned.display_level, 4);

        let future = all_cells.iter().find(|c| c.date == "2025-06-01").unwrap();
        assert!(future.is_future);
        assert!(future.locked);
        assert_eq!(future.planned_count, 0);

        assert_eq!(grid.total_existing, 4);
        assert_eq!(grid.total_planned, 8);
    }

    #[test]
    fn build_calendar_grid_month_labels_spacing_at_least_two_weeks() {
        let grid = build_calendar_grid(
            YearOption::Specific(2024),
            d(2024, 12, 31),
            &BTreeMap::new(),
            &BTreeMap::new(),
            false,
        );
        assert!(!grid.month_labels.is_empty());
        assert_eq!(grid.month_labels[0].label, "Jan");
        for pair in grid.month_labels.windows(2) {
            assert!(pair[1].week_index - pair[0].week_index >= 2);
        }
        // Check day_of_week aligns 0..=6 in every week
        for week in &grid.weeks {
            assert_eq!(week.len(), 7);
            for (idx, cell) in week.iter().enumerate() {
                assert_eq!(cell.day_of_week as usize, idx);
            }
        }
    }

    fn grid_with_totals(totals: &[(&str, u32)]) -> CalendarGrid {
        let cell = |date: &str, total: u32, in_range: bool| CalendarCell {
            date: date.to_string(),
            day_of_week: 0,
            in_range,
            is_future: false,
            existing_count: 0,
            existing_level: 0,
            planned_count: 0,
            total_count: total,
            display_level: 0,
            locked: false,
        };
        CalendarGrid {
            weeks: vec![totals
                .iter()
                .map(|(date, total)| cell(date, *total, !date.starts_with("out")))
                .collect()],
            month_labels: Vec::new(),
            range_start: String::new(),
            range_end: String::new(),
            total_existing: 0,
            total_planned: 0,
        }
    }

    #[test]
    fn level_scale_from_max_20() {
        let scale = LevelScale::from_grid(&grid_with_totals(&[("2026-01-01", 20)]));
        assert_eq!(scale.thresholds, [5, 10, 15]);
        assert_eq!(scale.max_total, 20);
        assert_eq!(scale.preset_counts(), [5, 10, 15, 20]);
        assert_eq!(scale.level_for(0), 0);
        assert_eq!(scale.level_for(8), 2);
        assert_eq!(scale.level_for(21), 4);
        assert!(scale.exceeds_max(21));
        assert!(!scale.exceeds_max(20));
    }

    #[test]
    fn level_scale_small_max_uses_1_2_3() {
        let scale = LevelScale::from_grid(&grid_with_totals(&[("2026-01-01", 3)]));
        assert_eq!(scale.preset_counts(), [1, 2, 3, 4]);
    }

    #[test]
    fn level_scale_empty_grid_uses_default_thresholds() {
        let scale = LevelScale::from_grid(&grid_with_totals(&[("2026-01-01", 0)]));
        assert_eq!(scale.thresholds, [1, 3, 6]);
        assert_eq!(scale.max_total, 0);
        assert_eq!(scale.preset_counts(), [1, 3, 6, 7]);
        assert!(!scale.exceeds_max(50));
        assert_eq!(scale.level_for(50), 4);
    }

    #[test]
    fn level_scale_ignores_out_of_range_cells() {
        let scale = LevelScale::from_grid(&grid_with_totals(&[
            ("out-2025-12-31", 100),
            ("2026-01-01", 4),
        ]));
        assert_eq!(scale.max_total, 4);
        assert_eq!(scale.thresholds, [1, 2, 3]);
    }

    #[test]
    fn exceeds_max_ignores_steps_that_keep_the_thresholds() {
        // Max 3 -> 4 keeps thresholds [1, 2, 3]: painting 4 dims nothing.
        let small = LevelScale::from_grid(&grid_with_totals(&[("2026-01-01", 3)]));
        assert!(!small.exceeds_max(4));
        assert_eq!(small.level_for(4), 4);
        assert!(small.exceeds_max(5));
        // Max 7 -> 8 keeps thresholds [2, 4, 6]; 9 moves them to [3, 5, 7].
        let seven = LevelScale::from_grid(&grid_with_totals(&[("2026-01-01", 7)]));
        assert!(!seven.exceeds_max(8));
        assert!(seven.exceeds_max(9));
        // Max 20 -> 21 moves the thresholds, so it still warns.
        let twenty = LevelScale::from_grid(&grid_with_totals(&[("2026-01-01", 20)]));
        assert!(twenty.exceeds_max(21));
    }
}
