use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};

use crate::models::DayContribution;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoFillConfig {
    pub from_date: String,
    pub to_date: String,
    pub min_commits: u32,
    pub max_commits: u32,
    pub density_percent: u8,
    pub reduce_weekends: bool,
}

pub struct AutoFillParams<'a> {
    pub config: &'a AutoFillConfig,
    pub fetched_days: &'a BTreeMap<String, DayContribution>,
    pub current_draft: &'a BTreeMap<String, u32>,
    pub only_empty_cells: bool,
    pub range_start: Option<&'a str>,
    pub range_end: Option<&'a str>,
    pub today: NaiveDate,
}

pub fn generate_auto_fill_draft(
    params: AutoFillParams<'_>,
    rng: &mut impl FnMut() -> f64,
) -> BTreeMap<String, u32> {
    let config = params.config;
    let today_str = params.today.format("%Y-%m-%d").to_string();

    let (requested_start, requested_end) = if config.from_date <= config.to_date {
        (config.from_date.as_str(), config.to_date.as_str())
    } else {
        (config.to_date.as_str(), config.from_date.as_str())
    };

    let start_str = match params.range_start {
        Some(rs) if requested_start < rs => rs,
        _ => requested_start,
    };
    let clamped_end = match params.range_end {
        Some(re) if requested_end > re => re,
        _ => requested_end,
    };
    let end_str = if clamped_end > today_str.as_str() {
        today_str.as_str()
    } else {
        clamped_end
    };

    if start_str > end_str {
        return params.current_draft.clone();
    }

    let (Ok(start), Ok(end)) = (
        NaiveDate::parse_from_str(start_str, "%Y-%m-%d"),
        NaiveDate::parse_from_str(end_str, "%Y-%m-%d"),
    ) else {
        return params.current_draft.clone();
    };

    let min_c = config.min_commits.min(config.max_commits).max(1);
    let max_c = config.min_commits.max(config.max_commits).max(min_c);
    let base_probability = f64::from(config.density_percent.min(100)) / 100.0;

    let mut next_draft = params.current_draft.clone();
    let mut cur = start;
    while cur <= end {
        let date_str = cur.format("%Y-%m-%d").to_string();
        let existing_count = params.fetched_days.get(&date_str).map_or(0, |d| d.count);

        if !(params.only_empty_cells && existing_count > 0) {
            let dow = cur.weekday().num_days_from_sunday();
            let is_weekend = dow == 0 || dow == 6;
            let fill_prob = if config.reduce_weekends && is_weekend {
                base_probability * 0.45
            } else {
                base_probability
            };

            if rng() <= fill_prob {
                let sample = rng().clamp(0.0, 1.0);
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

    next_draft
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).expect("valid test date")
    }

    fn base_config(from_date: &str, to_date: &str) -> AutoFillConfig {
        AutoFillConfig {
            from_date: from_date.to_string(),
            to_date: to_date.to_string(),
            min_commits: 1,
            max_commits: 1,
            density_percent: 100,
            reduce_weekends: false,
        }
    }

    #[test]
    fn generate_auto_fill_draft_clamps_to_grid_range_and_today() {
        let mut rng = || 0.0;
        let draft = generate_auto_fill_draft(
            AutoFillParams {
                config: &base_config("2023-12-20", "2024-01-10"),
                fetched_days: &BTreeMap::new(),
                current_draft: &BTreeMap::new(),
                only_empty_cells: false,
                range_start: Some("2024-01-03"),
                range_end: Some("2024-01-06"),
                today: d(2024, 1, 4),
            },
            &mut rng,
        );
        assert_eq!(
            draft,
            BTreeMap::from([
                ("2024-01-03".to_string(), 1),
                ("2024-01-04".to_string(), 1),
            ])
        );

        let existing_draft = BTreeMap::from([("2024-05-05".to_string(), 2)]);
        let unchanged = generate_auto_fill_draft(
            AutoFillParams {
                config: &base_config("2019-03-01", "2019-03-10"),
                fetched_days: &BTreeMap::new(),
                current_draft: &existing_draft,
                only_empty_cells: false,
                range_start: Some("2024-01-01"),
                range_end: Some("2024-12-31"),
                today: d(2025, 1, 1),
            },
            &mut rng,
        );
        assert_eq!(unchanged, existing_draft);
    }

    #[test]
    fn generate_auto_fill_draft_skips_existing_when_only_empty_cells() {
        let fetched = BTreeMap::from([(
            "2024-01-02".to_string(),
            DayContribution {
                date: "2024-01-02".to_string(),
                count: 3,
                level: 2,
            },
        )]);
        let mut rng = || 0.0;
        let locked = generate_auto_fill_draft(
            AutoFillParams {
                config: &base_config("2024-01-01", "2024-01-03"),
                fetched_days: &fetched,
                current_draft: &BTreeMap::new(),
                only_empty_cells: true,
                range_start: None,
                range_end: None,
                today: d(2024, 12, 31),
            },
            &mut rng,
        );
        assert_eq!(
            locked,
            BTreeMap::from([
                ("2024-01-01".to_string(), 1),
                ("2024-01-03".to_string(), 1),
            ])
        );
    }

    #[test]
    fn generate_auto_fill_draft_applies_weekend_0_45_reduction_deterministically() {
        // 2024-01-05 = Fri, 2024-01-06 = Sat, 2024-01-07 = Sun, 2024-01-08 = Mon
        // density = 100% -> weekday prob = 1.0, weekend prob = 0.45.
        // With rng returning 0.46 on probability checks (and 0.0 on count checks),
        // weekdays pass (0.46 <= 1.0) while weekends fail (0.46 > 0.45).
        let mut seq = [0.46, 0.0, 0.46, 0.46, 0.46, 0.0].into_iter();
        let mut rng = || seq.next().unwrap_or(0.0);
        let cfg = AutoFillConfig {
            from_date: "2024-01-05".to_string(),
            to_date: "2024-01-08".to_string(),
            min_commits: 2,
            max_commits: 2,
            density_percent: 100,
            reduce_weekends: true,
        };
        let draft = generate_auto_fill_draft(
            AutoFillParams {
                config: &cfg,
                fetched_days: &BTreeMap::new(),
                current_draft: &BTreeMap::new(),
                only_empty_cells: false,
                range_start: None,
                range_end: None,
                today: d(2024, 12, 31),
            },
            &mut rng,
        );
        assert_eq!(
            draft,
            BTreeMap::from([
                ("2024-01-05".to_string(), 2),
                ("2024-01-08".to_string(), 2),
            ])
        );
    }

    #[test]
    fn generate_auto_fill_draft_power_bias_and_swapped_dates_and_min_max() {
        // Swapped from/to dates + swapped min/max + power(1.35) bias
        // For count rng = 0.5: 0.5_f64.powf(1.35) ~= 0.3923; span = 5 - 1 + 1 = 5 -> floor(1.96) = 1 -> 1 + 1 = 2
        let mut seq = [0.1, 0.5, 0.1, 0.99].into_iter();
        let mut rng = || seq.next().unwrap_or(0.0);
        let cfg = AutoFillConfig {
            from_date: "2024-01-02".to_string(),
            to_date: "2024-01-01".to_string(),
            min_commits: 5,
            max_commits: 1,
            density_percent: 80,
            reduce_weekends: false,
        };
        let draft = generate_auto_fill_draft(
            AutoFillParams {
                config: &cfg,
                fetched_days: &BTreeMap::new(),
                current_draft: &BTreeMap::new(),
                only_empty_cells: false,
                range_start: None,
                range_end: None,
                today: d(2024, 12, 31),
            },
            &mut rng,
        );
        assert_eq!(
            draft,
            BTreeMap::from([
                ("2024-01-01".to_string(), 2),
                ("2024-01-02".to_string(), 5),
            ])
        );
    }
}
