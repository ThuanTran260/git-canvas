//! Per-batch model of commits created locally but not pushed yet.
//!
//! Pending commits are kept per batch so one batch can be undone without
//! touching the others. A batch is moved into `awaiting` on push. An awaiting
//! day keeps its visible count until GitHub's fetched count catches up with
//! `baseline + added`, which is when `reconcile` drops it.
//!
//! Accepted limitation: a pushed day outside the synced year gets baseline 0.

use std::collections::{BTreeMap, BTreeSet};

use git_canvas_core::models::DayContribution;

/// Commits waiting for a push, plus days already pushed but not yet confirmed.
/// Not wired into `app.rs` until Task 7, so dead-code warnings are allowed until then.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendingPush {
    /// Batch id to (date to commits), in creation order.
    batches: Vec<(String, BTreeMap<String, u32>)>,
    /// Date to (baseline_fetched, added).
    awaiting: BTreeMap<String, (u32, u32)>,
}

#[allow(dead_code)]
impl PendingPush {
    /// Records a batch. Zero-count days are dropped; an empty result adds no entry.
    pub fn record_batch(&mut self, batch_id: &str, counts: BTreeMap<String, u32>) {
        let counts: BTreeMap<String, u32> =
            counts.into_iter().filter(|(_, n)| *n > 0).collect();
        if counts.is_empty() {
            return;
        }
        self.batches.push((batch_id.to_string(), counts));
    }

    /// Removes a batch by id. Returns `false` when no batch has that id.
    pub fn undo_batch(&mut self, batch_id: &str) -> bool {
        match self.batches.iter().position(|(id, _)| id == batch_id) {
            Some(index) => {
                self.batches.remove(index);
                true
            }
            None => false,
        }
    }

    /// Drops all pending and awaiting state.
    pub fn clear(&mut self) {
        self.batches.clear();
        self.awaiting.clear();
    }

    /// True when nothing is pending and nothing is awaiting.
    pub fn is_empty(&self) -> bool {
        self.batches.is_empty() && self.awaiting.is_empty()
    }

    /// Pending commits per date, summed over all batches.
    pub fn pending_counts(&self) -> BTreeMap<String, u32> {
        let mut total: BTreeMap<String, u32> = BTreeMap::new();
        for (_, per_day) in &self.batches {
            for (date, count) in per_day {
                *total.entry(date.clone()).or_insert(0) += count;
            }
        }
        total
    }

    /// Dates that have pending commits.
    pub fn pending_dates(&self) -> BTreeSet<String> {
        self.pending_counts().into_keys().collect()
    }

    /// Sum of pending commits on days from `start` to `end`, both inclusive.
    /// Dates are ISO `YYYY-MM-DD`, so string comparison orders them correctly.
    pub fn pending_total_between(&self, start: &str, end: &str) -> u32 {
        self.pending_counts()
            .iter()
            .filter(|(date, _)| date.as_str() >= start && date.as_str() <= end)
            .map(|(_, count)| count)
            .sum()
    }

    /// Dates to shade: pending days union awaiting days.
    pub fn shaded_dates(&self) -> BTreeSet<String> {
        let mut dates = self.pending_dates();
        dates.extend(self.awaiting.keys().cloned());
        dates
    }

    /// Moves every pending day into `awaiting`. The baseline is the raw fetched
    /// count for that day, or 0 if absent. A day already awaiting keeps its
    /// baseline and adds to `added`. Returns the moved dates in ascending order.
    pub fn mark_pushed(&mut self, raw_fetched: &BTreeMap<String, DayContribution>) -> Vec<String> {
        let pending = self.pending_counts();
        for (date, count) in &pending {
            let baseline = raw_fetched.get(date).map_or(0, |day| day.count);
            let entry = self.awaiting.entry(date.clone()).or_insert((baseline, 0));
            entry.1 += count;
        }
        self.batches.clear();
        pending.into_keys().collect()
    }

    /// Drops awaiting days whose raw fetched count reached `baseline + added`.
    pub fn reconcile(&mut self, raw_fetched: &BTreeMap<String, DayContribution>) {
        self.awaiting.retain(|date, (baseline, added)| {
            let fetched = raw_fetched.get(date).map_or(0, |day| day.count);
            fetched < *baseline + *added
        });
    }

    /// Returns a copy of `raw_fetched` with awaiting days raised to
    /// `max(fetched, baseline + added)` and pending counts added on top.
    /// Days missing from `raw_fetched` are inserted with `level: 0`.
    /// The second value is the set of dates whose count changed, so the caller
    /// can recompute their levels.
    pub fn merge_into(
        &self,
        raw_fetched: &BTreeMap<String, DayContribution>,
    ) -> (BTreeMap<String, DayContribution>, BTreeSet<String>) {
        let mut merged = raw_fetched.clone();
        let mut changed = BTreeSet::new();

        for (date, (baseline, added)) in &self.awaiting {
            let fetched = raw_fetched.get(date).map_or(0, |day| day.count);
            let raised = fetched.max(baseline + added);
            if raised != fetched {
                let day = merged.entry(date.clone()).or_insert_with(|| DayContribution {
                    date: date.clone(),
                    count: 0,
                    level: 0,
                });
                day.count = raised;
                changed.insert(date.clone());
            }
        }

        for (date, count) in self.pending_counts() {
            let day = merged.entry(date.clone()).or_insert_with(|| DayContribution {
                date: date.clone(),
                count: 0,
                level: 0,
            });
            day.count += count;
            changed.insert(date);
        }

        (merged, changed)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use git_canvas_core::models::DayContribution;

    use super::PendingPush;

    fn days(entries: &[(&str, u32)]) -> BTreeMap<String, DayContribution> {
        entries
            .iter()
            .map(|(date, count)| {
                (
                    date.to_string(),
                    DayContribution {
                        date: date.to_string(),
                        count: *count,
                        level: 1,
                    },
                )
            })
            .collect()
    }

    fn counts(entries: &[(&str, u32)]) -> BTreeMap<String, u32> {
        entries
            .iter()
            .map(|(date, count)| (date.to_string(), *count))
            .collect()
    }

    #[test]
    fn record_and_undo_are_per_batch() {
        let mut pending = PendingPush::default();
        pending.record_batch("b1", counts(&[("d1", 3)]));
        pending.record_batch("b2", counts(&[("d1", 2), ("d2", 5)]));

        assert_eq!(
            pending.pending_counts(),
            counts(&[("d1", 5), ("d2", 5)])
        );

        assert!(pending.undo_batch("b2"));
        assert_eq!(pending.pending_counts(), counts(&[("d1", 3)]));

        assert!(!pending.undo_batch("zzz"));
        assert_eq!(pending.pending_counts(), counts(&[("d1", 3)]));
    }

    #[test]
    fn merge_adds_pending_and_reports_changed() {
        let mut pending = PendingPush::default();
        pending.record_batch("b1", counts(&[("d1", 3), ("d3", 2)]));
        let fetched = days(&[("d1", 4), ("d2", 9)]);

        let (merged, changed) = pending.merge_into(&fetched);

        assert_eq!(merged["d1"].count, 7);
        assert_eq!(merged["d3"].count, 2);
        assert_eq!(merged["d3"].level, 0);
        assert_eq!(
            changed,
            BTreeSet::from(["d1".to_string(), "d3".to_string()])
        );
        // An untouched fetched day keeps its level and count.
        assert_eq!(merged["d2"], fetched["d2"]);
    }

    #[test]
    fn push_moves_pending_to_awaiting_and_keeps_counts() {
        let mut pending = PendingPush::default();
        pending.record_batch("b1", counts(&[("d1", 3)]));
        let fetched = days(&[("d1", 4)]);

        let moved = pending.mark_pushed(&fetched);

        assert_eq!(moved, vec!["d1".to_string()]);
        assert!(pending.pending_counts().is_empty());
        let (merged, _) = pending.merge_into(&fetched);
        assert_eq!(merged["d1"].count, 7);
        assert_eq!(
            pending.shaded_dates(),
            BTreeSet::from(["d1".to_string()])
        );
    }

    #[test]
    fn reconcile_drops_when_github_catches_up() {
        let mut pending = PendingPush::default();
        pending.record_batch("b1", counts(&[("d1", 3)]));
        let fetched = days(&[("d1", 4)]);
        pending.mark_pushed(&fetched);

        // GitHub has not caught up yet: the awaiting day stays visible at 7.
        let lagging = days(&[("d1", 6)]);
        pending.reconcile(&lagging);
        let (merged, _) = pending.merge_into(&lagging);
        assert_eq!(merged["d1"].count, 7);
        assert!(!pending.is_empty());

        // GitHub now shows the pushed commits: the awaiting entry is dropped.
        let caught_up = days(&[("d1", 7)]);
        pending.reconcile(&caught_up);
        assert!(pending.is_empty());
        let (merged, _) = pending.merge_into(&caught_up);
        assert_eq!(merged, caught_up);
    }

    #[test]
    fn pending_total_between_is_inclusive() {
        let mut pending = PendingPush::default();
        pending.record_batch(
            "b1",
            counts(&[
                ("2025-12-31", 1),
                ("2026-01-01", 2),
                ("2026-12-31", 4),
            ]),
        );

        assert_eq!(
            pending.pending_total_between("2026-01-01", "2026-12-31"),
            6
        );
    }
}
