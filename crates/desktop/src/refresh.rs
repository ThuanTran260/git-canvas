//! Timing model for a contributions refresh: when the loading veil shows, how the heatmap
//! dims and un-dims, the status line, the sheen phase and the total count-up.
//!
//! Every query is a pure function of an `Instant`, so the behaviour is testable without a renderer.

use std::time::{Duration, Instant};

use git_canvas_core::calendar::CalendarGrid;

use crate::anim::{ease_out_cubic, SHIMMER_PERIOD_SECS};
use crate::cell_fx::CellKey;

/// Loading visuals appear only if the fetch still runs this long after it started.
pub const SHOW_DELAY: Duration = Duration::from_millis(150);
/// Once shown, loading visuals stay at least this long.
pub const MIN_SHOWN: Duration = Duration::from_millis(300);
/// Heatmap fade toward `DIMMED_OPACITY`.
pub const DIM_IN: Duration = Duration::from_millis(200);
/// Heatmap fade back to full opacity; also the changed-cell cross-fade.
pub const UNDIM: Duration = Duration::from_millis(240);
/// Status line fade-in after it changes.
pub const STATUS_FADE: Duration = Duration::from_millis(200);
/// Headline total count-up.
pub const TOTAL_COUNT: Duration = Duration::from_millis(450);
/// Heatmap opacity while fully dimmed.
pub const DIMMED_OPACITY: f32 = 0.45;

// The dim is always complete by the reveal, so the un-dim starts from fully dimmed.
const _: () = assert!(MIN_SHOWN.as_millis() >= DIM_IN.as_millis());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshOutcome {
    Success,
    Failure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshStatus {
    Idle,
    Loading,
    Updated,
    Failed,
}

impl From<RefreshOutcome> for RefreshStatus {
    fn from(outcome: RefreshOutcome) -> Self {
        match outcome {
            RefreshOutcome::Success => Self::Updated,
            RefreshOutcome::Failure => Self::Failed,
        }
    }
}

/// Eased progress (`0.0..=1.0`) of a transition that began at `since`.
fn eased(now: Instant, since: Instant, over: Duration) -> f32 {
    let elapsed = now.saturating_duration_since(since);
    ease_out_cubic(elapsed.as_secs_f32() / over.as_secs_f32())
}

/// The un-dim of an earlier cycle, carried into the next one so a restart never jumps.
#[derive(Debug, Clone, Copy)]
struct CarriedFade {
    reveal: Instant,
    sheen_anchor: Instant,
}

impl CarriedFade {
    fn dim(&self, now: Instant) -> f32 {
        1.0 - eased(now, self.reveal, UNDIM)
    }
}

/// Loading veil and status line of the latest refresh.
#[derive(Debug, Clone, Default)]
pub struct RefreshVeil {
    started: Option<Instant>,
    /// Reveal instant and outcome of the current cycle, once the reply is in.
    reply: Option<(Instant, RefreshOutcome)>,
    /// Status from before the current cycle, and when it appeared.
    settled: Option<(RefreshOutcome, Instant)>,
    carried: Option<CarriedFade>,
}

impl RefreshVeil {
    /// Begins a cycle. While the previous one has not revealed yet, its loading simply continues.
    pub fn start(&mut self, now: Instant) {
        if let Some((reveal, outcome)) = self.reply {
            if now < reveal {
                self.reply = None;
                return;
            }
            if self.shown_at().is_some() {
                self.carried = self
                    .sheen_anchor(reveal)
                    .map(|sheen_anchor| CarriedFade {
                        reveal,
                        sheen_anchor,
                    });
            }
            self.settled = Some((outcome, reveal));
            self.reply = None;
        } else if self.started.is_some() {
            return;
        }
        self.started = Some(now);
    }

    /// Records the reply and returns the instant at which the new data should be revealed.
    pub fn finish(&mut self, now: Instant, outcome: RefreshOutcome) -> Instant {
        if self.started.is_none() || self.reply.is_some() {
            self.start(now);
        }
        let reveal = match self.shown_at() {
            Some(shown) if now >= shown => now.max(shown + MIN_SHOWN),
            _ => now,
        };
        self.reply = Some((reveal, outcome));
        reveal
    }

    /// When the current cycle's loading appears; `None` if its reply came too early to show it.
    fn shown_at(&self) -> Option<Instant> {
        let shown = self.started? + SHOW_DELAY;
        match self.reply {
            Some((reveal, _)) if reveal < shown => None,
            _ => Some(shown),
        }
    }

    pub fn shows_loading(&self, now: Instant) -> bool {
        self.shown_at().is_some_and(|shown| now >= shown)
            && self.reply.is_none_or(|(reveal, _)| now < reveal)
    }

    /// `0.0` clear to `1.0` fully dimmed.
    pub fn dim(&self, now: Instant, reduced_motion: bool) -> f32 {
        if reduced_motion {
            return if self.shows_loading(now) { 1.0 } else { 0.0 };
        }
        let own = match (self.shown_at(), self.reply) {
            (None, _) => 0.0,
            (Some(_), Some((reveal, _))) if now >= reveal => 1.0 - eased(now, reveal, UNDIM),
            (Some(shown), _) => eased(now, shown, DIM_IN),
        };
        own.max(self.carried.map_or(0.0, |fade| fade.dim(now)))
    }

    pub fn status(&self, now: Instant) -> RefreshStatus {
        match self.reply {
            Some((reveal, outcome)) if now >= reveal => outcome.into(),
            _ if self.shows_loading(now) => RefreshStatus::Loading,
            _ => self
                .settled
                .map_or(RefreshStatus::Idle, |(outcome, _)| outcome.into()),
        }
    }

    fn status_changed_at(&self, now: Instant) -> Option<Instant> {
        match self.reply {
            Some((reveal, _)) if now >= reveal => Some(reveal),
            _ if self.shows_loading(now) => self.shown_at(),
            _ => self.settled.map(|(_, at)| at),
        }
    }

    /// Opacity of the status line while it fades in after a change.
    pub fn status_alpha(&self, now: Instant, reduced_motion: bool) -> f32 {
        match self.status_changed_at(now) {
            Some(at) if !reduced_motion => eased(now, at, STATUS_FADE),
            _ => 1.0,
        }
    }

    /// The instant the sheen sweep counts from. A carried fade that is still running, or that
    /// overlaps the new loading, keeps its own anchor so the sweep never resets mid-fade.
    fn sheen_anchor(&self, now: Instant) -> Option<Instant> {
        let shown = self.shown_at();
        match self.carried {
            Some(fade)
                if fade.dim(now) > 0.0 || shown.is_some_and(|shown| fade.dim(shown) > 0.0) =>
            {
                Some(fade.sheen_anchor)
            }
            _ => shown,
        }
    }

    /// Position of the sheen sweep (`0.0..1.0`), or `None` when no sheen is drawn.
    pub fn sheen_phase(&self, now: Instant, reduced_motion: bool) -> Option<f32> {
        if reduced_motion || self.dim(now, false) <= 0.0 {
            return None;
        }
        let elapsed = now.saturating_duration_since(self.sheen_anchor(now)?);
        Some((elapsed.as_secs_f32() / SHIMMER_PERIOD_SECS).fract())
    }

    /// True while frames are needed: waiting on the reveal, un-dimming or fading the status.
    pub fn is_animating(&self, now: Instant, reduced_motion: bool) -> bool {
        let pending = self.started.is_some() && self.reply.is_none_or(|(reveal, _)| now < reveal);
        // Under Reduce Motion there is no un-dim or status fade to draw.
        pending
            || (!reduced_motion
                && (self.dim(now, false) > 0.0
                    || self
                        .status_changed_at(now)
                        .is_some_and(|at| now.saturating_duration_since(at) < STATUS_FADE)))
    }
}

/// Count-up (or down) of the headline total.
#[derive(Debug, Clone, Copy)]
pub struct TotalTween {
    from: u64,
    to: u64,
    start: Instant,
}

impl TotalTween {
    pub fn new(from: u64, to: u64, start: Instant) -> Self {
        Self { from, to, start }
    }

    pub fn value(&self, now: Instant) -> u64 {
        let progress = f64::from(eased(now, self.start, TOTAL_COUNT));
        let from = self.from as f64;
        (from + (self.to as f64 - from) * progress).round() as u64
    }

    pub fn is_done(&self, now: Instant) -> bool {
        now >= self.start + TOTAL_COUNT
    }
}

/// `(cell, old level, new level)` for every in-range cell whose level differs, or `None` when
/// the grids cover different ranges and are not comparable.
pub fn level_changes(
    before: &CalendarGrid,
    after: &CalendarGrid,
) -> Option<Vec<(CellKey, u8, u8)>> {
    if before.range_start != after.range_start
        || before.range_end != after.range_end
        || before.weeks.len() != after.weeks.len()
    {
        return None;
    }
    let mut changes = Vec::new();
    for (week, (old_week, new_week)) in before.weeks.iter().zip(&after.weeks).enumerate() {
        for (day, (old, new)) in old_week.iter().zip(new_week).enumerate() {
            if new.in_range && old.display_level != new.display_level {
                changes.push(((week, day), old.display_level, new.display_level));
            }
        }
    }
    Some(changes)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Instant;

    use chrono::NaiveDate;
    use git_canvas_core::calendar::{build_calendar_grid, CalendarGrid, YearOption};
    use git_canvas_core::models::DayContribution;

    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Reply at 200 ms: loading shows at 150 ms and the reveal waits until 450 ms.
    fn slow_cycle(t0: Instant) -> (RefreshVeil, Instant) {
        let mut veil = RefreshVeil::default();
        veil.start(t0);
        let reveal = veil.finish(t0 + ms(200), RefreshOutcome::Success);
        (veil, reveal)
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-3, "{actual} != {expected}");
    }

    #[test]
    fn fast_reply_never_shows_loading() {
        let t0 = Instant::now();
        let mut veil = RefreshVeil::default();
        veil.start(t0);
        assert_eq!(veil.finish(t0 + ms(120), RefreshOutcome::Success), t0 + ms(120));
        for at in (0..=120).step_by(10).chain([150, 200, 450]) {
            assert!(!veil.shows_loading(t0 + ms(at)), "loading at {at} ms");
            assert_eq!(veil.dim(t0 + ms(at), false), 0.0, "dim at {at} ms");
        }
    }

    #[test]
    fn slow_reply_dims_after_delay_and_holds_min() {
        let t0 = Instant::now();
        let (veil, reveal) = slow_cycle(t0);
        assert_eq!(reveal, t0 + ms(450));
        assert_eq!(veil.dim(t0 + ms(150), false), 0.0);
        assert_eq!(veil.dim(t0 + ms(350), false), 1.0);
        assert!(veil.shows_loading(t0 + ms(449)));
        assert!(!veil.shows_loading(t0 + ms(450)));
        assert_eq!(veil.dim(t0 + ms(690), false), 0.0);
    }

    #[test]
    fn long_reply_reveals_at_reply_time() {
        let t0 = Instant::now();
        let mut veil = RefreshVeil::default();
        veil.start(t0);
        assert!(veil.shows_loading(t0 + ms(1999)));
        assert_eq!(veil.finish(t0 + ms(2000), RefreshOutcome::Success), t0 + ms(2000));
    }

    #[test]
    fn dim_is_bounded_and_monotonic_per_phase() {
        let t0 = Instant::now();
        let (veil, reveal) = slow_cycle(t0);
        let mut previous = 0.0;
        for at in (0..=900).step_by(5) {
            let now = t0 + ms(at);
            let dim = veil.dim(now, false);
            assert!((0.0..=1.0).contains(&dim), "{dim} at {at} ms");
            if now <= reveal {
                assert!(dim >= previous, "dim fell before reveal at {at} ms");
            } else {
                assert!(dim <= previous, "dim rose after reveal at {at} ms");
            }
            previous = dim;
        }
    }

    #[test]
    fn reduced_motion_dim_is_instant() {
        let t0 = Instant::now();
        let (veil, reveal) = slow_cycle(t0);
        assert_eq!(veil.dim(t0 + ms(149), true), 0.0);
        assert_eq!(veil.dim(t0 + ms(151), true), 1.0);
        assert_eq!(veil.dim(reveal + ms(1), true), 0.0);
        assert_eq!(veil.sheen_phase(t0 + ms(300), true), None);
    }

    #[test]
    fn status_keeps_previous_until_loading_shows() {
        let t0 = Instant::now();
        assert_eq!(RefreshVeil::default().status(t0), RefreshStatus::Idle);
        let (mut veil, reveal) = slow_cycle(t0);
        assert_eq!(veil.status(t0 + ms(100)), RefreshStatus::Idle);
        assert_eq!(veil.status(t0 + ms(300)), RefreshStatus::Loading);
        assert_eq!(veil.status(reveal), RefreshStatus::Updated);

        let t1 = t0 + ms(2000);
        veil.start(t1);
        assert_eq!(veil.status(t1 + ms(100)), RefreshStatus::Updated);
        assert_eq!(veil.status(t1 + ms(160)), RefreshStatus::Loading);
        let reveal = veil.finish(t1 + ms(200), RefreshOutcome::Failure);
        assert_eq!(veil.status(reveal - ms(1)), RefreshStatus::Loading);
        assert_eq!(veil.status(reveal), RefreshStatus::Failed);
    }

    #[test]
    fn status_alpha_fades_in() {
        let t0 = Instant::now();
        assert_eq!(RefreshVeil::default().status_alpha(t0, false), 1.0);
        let (veil, reveal) = slow_cycle(t0);
        for change in [t0 + ms(150), reveal] {
            assert_eq!(veil.status_alpha(change, false), 0.0);
            let halfway = veil.status_alpha(change + ms(100), false);
            assert!(halfway > 0.0 && halfway < 1.0, "{halfway}");
            assert_eq!(veil.status_alpha(change + ms(200), false), 1.0);
            assert_eq!(veil.status_alpha(change, true), 1.0);
        }
    }

    #[test]
    fn restart_during_undim_is_continuous() {
        let t0 = Instant::now();
        let (mut veil, reveal) = slow_cycle(t0);
        let restart = reveal + ms(100);
        let before = veil.dim(restart, false);
        assert!(before > 0.0 && before < 1.0, "{before}");
        veil.start(restart);
        assert_close(veil.dim(restart, false), before);

        let mut previous = before;
        for at in (5..=400).step_by(5) {
            let dim = veil.dim(restart + ms(at), false);
            assert!((dim - previous).abs() <= 0.1, "{previous} -> {dim} at {at} ms");
            previous = dim;
        }
    }

    #[test]
    fn early_restart_keeps_dim_and_sheen_continuous() {
        let t0 = Instant::now();
        let (mut veil, reveal) = slow_cycle(t0);
        // Early enough that the old fade is still running when the new loading shows.
        let restart = reveal + ms(10);
        veil.start(restart);
        let shown_at = t0 + ms(150);
        for at in [0, 149, 150, 151, 300, 500] {
            let now = restart + ms(at);
            if let Some(phase) = veil.sheen_phase(now, false) {
                let elapsed = now.duration_since(shown_at).as_secs_f32();
                assert_close(phase, (elapsed / SHIMMER_PERIOD_SECS).fract());
            }
        }
        let new_shown = restart + SHOW_DELAY;
        // The old fade moves about 0.0014 per millisecond here; a reset would move 0.037.
        let step = veil.dim(new_shown, false) - veil.dim(new_shown - ms(1), false);
        assert!(step.abs() < 0.005, "{step}");
    }

    #[test]
    fn restart_before_reveal_keeps_loading() {
        let t0 = Instant::now();
        let (mut veil, _) = slow_cycle(t0);
        veil.start(t0 + ms(400));
        assert!(veil.shows_loading(t0 + ms(400)));
        assert!(veil.shows_loading(t0 + ms(600)));
        assert_eq!(veil.dim(t0 + ms(400), false), 1.0);
    }

    #[test]
    fn finish_without_start_reports_at_once() {
        let t0 = Instant::now();
        let mut veil = RefreshVeil::default();
        assert_eq!(veil.finish(t0, RefreshOutcome::Failure), t0);
        assert_eq!(veil.status(t0), RefreshStatus::Failed);
        assert_eq!(veil.dim(t0 + ms(200), false), 0.0);
    }

    #[test]
    fn is_animating_settles() {
        let t0 = Instant::now();
        let mut veil = RefreshVeil::default();
        assert!(!veil.is_animating(t0, false));
        veil.start(t0);
        // Frames must keep coming through the delay, or the veil would never appear.
        assert!(veil.is_animating(t0 + ms(50), false));
        let reveal = veil.finish(t0 + ms(120), RefreshOutcome::Success);
        assert!(veil.is_animating(reveal, false));
        assert!(!veil.is_animating(reveal + ms(241), false));

        let (slow, reveal) = slow_cycle(t0);
        assert!(slow.is_animating(reveal + ms(220), false));
        assert!(!slow.is_animating(reveal + ms(241), false));
    }

    #[test]
    fn reduced_motion_needs_no_frames_after_the_reveal() {
        let t0 = Instant::now();
        let (veil, reveal) = slow_cycle(t0);
        // Still needed up to the reveal, so the status can change there.
        assert!(veil.is_animating(reveal - ms(1), true));
        for at in [0, 1, 100, 220, 241] {
            assert!(!veil.is_animating(reveal + ms(at), true), "{at} ms after");
        }
    }

    #[test]
    fn sheen_phase_runs_through_undim() {
        let t0 = Instant::now();
        let (veil, reveal) = slow_cycle(t0);
        let shown_at = t0 + SHOW_DELAY;
        let now = reveal + ms(100);
        let phase = veil.sheen_phase(now, false).expect("sheen during un-dim");
        let elapsed = now.duration_since(shown_at).as_secs_f32();
        assert_close(phase, (elapsed / SHIMMER_PERIOD_SECS).fract());
        assert_eq!(veil.sheen_phase(reveal + ms(240), false), None);
    }

    #[test]
    fn total_tween_eases_without_overshoot() {
        let t0 = Instant::now() + ms(1000);
        let up = TotalTween::new(1780, 1800, t0);
        assert_eq!(up.value(t0 - ms(500)), 1780);
        assert_eq!(up.value(t0), 1780);
        assert_eq!(up.value(t0 + ms(450)), 1800);
        let halfway = up.value(t0 + ms(225));
        assert!(halfway > 1790 && halfway < 1800, "{halfway}");
        assert!(!up.is_done(t0 + ms(449)));
        assert!(up.is_done(t0 + ms(450)));

        let down = TotalTween::new(1800, 1780, t0);
        let (mut last_up, mut last_down) = (1780, 1800);
        for at in (0..=600).step_by(5) {
            let (u, d) = (up.value(t0 + ms(at)), down.value(t0 + ms(at)));
            assert!(u >= last_up && u <= 1800, "up {u} at {at} ms");
            assert!(d <= last_down && d >= 1780, "down {d} at {at} ms");
            (last_up, last_down) = (u, d);
        }
        assert_eq!((last_up, last_down), (1800, 1780));
    }

    fn grid(year: i32, days: &[(&str, u8)]) -> CalendarGrid {
        let fetched: BTreeMap<String, DayContribution> = days
            .iter()
            .map(|&(date, level)| {
                let day = DayContribution {
                    date: date.to_string(),
                    count: u32::from(level),
                    level,
                };
                (date.to_string(), day)
            })
            .collect();
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        build_calendar_grid(
            YearOption::Specific(year),
            today,
            &fetched,
            &BTreeMap::new(),
            true,
        )
    }

    #[test]
    fn level_changes_finds_changed_cells() {
        let before = grid(2026, &[("2026-02-02", 1), ("2026-02-10", 2)]);
        assert_eq!(level_changes(&before, &before), Some(vec![]));

        let after = grid(2026, &[("2026-02-02", 3), ("2026-02-10", 2)]);
        let week = after
            .weeks
            .iter()
            .position(|week| week.iter().any(|cell| cell.date == "2026-02-02"))
            .unwrap();
        // 2026-02-02 is a Monday, the second row of a Sunday-first week.
        assert_eq!(level_changes(&before, &after), Some(vec![((week, 1), 1, 3)]));
    }

    #[test]
    fn level_changes_rejects_different_ranges() {
        assert_eq!(level_changes(&grid(2025, &[]), &grid(2026, &[])), None);
    }
}
