//! The ticks that run down the dry run once its commits exist, while step 4 is still shown.
//! Pure: time is passed in, nothing is drawn.

use git_canvas_core::models::PreviewResponse;

use crate::motion::{arrived, MARK_STIFFNESS};

/// The longest step 4 stays for its ticks.
pub const MOST_SECS: f32 = 0.6;
/// How long after the row above it a row's tick starts.
const ROW_STEP_SECS: f32 = 0.028;
/// Seconds after which a tick looks drawn.
const DRAWN_SECS: f32 = 0.4;

#[derive(Debug, Clone)]
pub struct CommitTicks {
    preview: PreviewResponse,
    elapsed: f32,
    over: bool,
}

impl CommitTicks {
    pub fn new(preview: PreviewResponse) -> Self {
        Self { preview, elapsed: 0.0, over: false }
    }

    /// The preview step 4 is drawn from.
    pub fn preview(&self) -> &PreviewResponse {
        &self.preview
    }

    /// How much of the tick of the `index`-th row on screen is drawn.
    pub fn row(&self, index: usize) -> f32 {
        arrived(self.elapsed - ROW_STEP_SECS * index as f32, 0, MARK_STIFFNESS)
    }

    /// Advances by `dt` seconds; `false` when the ticks are over.
    pub fn step(&mut self, dt: f32) -> bool {
        self.elapsed += dt;
        let last_row = self.preview.commits.len().saturating_sub(1) as f32;
        self.elapsed < (ROW_STEP_SECS * last_row + DRAWN_SECS).min(MOST_SECS)
    }

    /// Ends the ticks: what they have drawn stays while step 4 leaves.
    pub fn finish(&mut self) {
        self.over = true;
    }

    pub fn is_over(&self) -> bool {
        self.over
    }
}

#[cfg(test)]
mod tests {
    use git_canvas_core::models::PlannedCommit;

    use super::*;

    fn ticks(rows: usize) -> CommitTicks {
        let commit = PlannedCommit {
            date: "2026-01-10".to_string(),
            iso_timestamp: "2026-01-10T10:00:00+07:00".to_string(),
            unix_seconds: 0,
            tz_offset_no_colon: "+0700".to_string(),
            message: "chore: log".to_string(),
        };
        CommitTicks::new(PreviewResponse {
            total_commits: rows,
            exceeds_safe_threshold: false,
            threshold: 500,
            commits: vec![commit; rows],
        })
    }

    /// Seconds until `step` says the ticks are over, in 4 ms steps.
    fn lasts(ticks: &mut CommitTicks) -> f32 {
        for count in 1..=1000 {
            if !ticks.step(0.004) {
                return count as f32 * 0.004;
            }
        }
        panic!("the ticks never end");
    }

    #[test]
    fn rows_are_ticked_28_ms_apart() {
        let mut ticks = ticks(100);
        assert_eq!(ticks.row(0), 0.0);
        assert!(ticks.step(0.028));
        assert!(ticks.row(0) > 0.0 && ticks.row(1) == 0.0, "{} {}", ticks.row(0), ticks.row(1));
        assert!(ticks.step(0.028));
        assert!(ticks.row(0) > ticks.row(1) && ticks.row(1) > 0.0 && ticks.row(2) == 0.0);
    }

    #[test]
    fn at_most_600_ms_for_100_rows() {
        let mut many = ticks(100);
        let secs = lasts(&mut many);
        assert!((secs - MOST_SECS).abs() < 0.005, "{secs}");
        assert!(many.row(0) > 0.99);
    }

    #[test]
    fn few_rows_end_once_their_ticks_are_drawn() {
        let mut one = ticks(1);
        let secs = lasts(&mut one);
        assert!(secs > 0.3 && secs < 0.45, "{secs}");
        assert!(one.row(0) > 0.99, "{}", one.row(0));
    }

    #[test]
    fn finishing_keeps_what_is_drawn() {
        let mut ticks = ticks(20);
        assert!(ticks.step(0.1));
        let drawn = (ticks.row(0), ticks.row(2));
        assert!(!ticks.is_over());
        ticks.finish();
        assert!(ticks.is_over());
        assert_eq!((ticks.row(0), ticks.row(2)), drawn);
    }
}
