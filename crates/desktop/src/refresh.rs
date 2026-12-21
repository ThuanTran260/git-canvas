//! Timing model for a contributions refresh: when the loading veil shows, how the heatmap
//! dims and un-dims, the status line, the sheen phase and the total count-up.
//!
//! Every query is a pure function of an `Instant`, so the behaviour is testable without a renderer.
// Wired up by the refresh motion plan; Task 4 removes this allow.
#![allow(dead_code)]

use std::time::Duration;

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
