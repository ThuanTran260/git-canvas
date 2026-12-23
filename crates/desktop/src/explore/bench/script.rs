//! The script of a run and the frame times it leaves behind. Pure: the time is passed in. The
//! Explore bench and the motion bench each have their own [`Phases`].

use std::fmt::Debug;
use std::time::{Duration, Instant};

/// The parts of one bench's script, in order. Only those of [`Phases::MEASURED`] are timed; the
/// rest set the scene.
pub trait Phases: Copy + Default + PartialEq + Debug + 'static {
    /// Every phase with its seconds.
    const SCRIPT: &'static [(Self, f32)];
    /// The phases that get a row, with their names in the file.
    const MEASURED: &'static [(Self, &'static str)];
    /// The phase in which nothing is timed and only the frames asked for count.
    const REST: Self;
    /// The run is over.
    const DONE: Self;

    /// Seconds into the script at which it begins.
    fn start(self) -> f32 {
        Self::SCRIPT.iter().take_while(|(phase, _)| *phase != self).map(|(_, secs)| secs).sum()
    }

    fn secs(self) -> f32 {
        Self::SCRIPT.iter().find(|(phase, _)| *phase == self).map_or(0.0, |&(_, secs)| secs)
    }

    fn timed(self) -> bool {
        self != Self::REST && Self::MEASURED.iter().any(|(phase, _)| *phase == self)
    }

    /// Its place in the script; after the last one for `DONE`.
    fn at(self) -> usize {
        let found = Self::SCRIPT.iter().position(|(phase, _)| *phase == self);
        found.unwrap_or(Self::SCRIPT.len())
    }
}

/// The parts of the Explore bench; `Done` ends the run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Settle,
    ZoomCold,
    ZoomWarm,
    Pan,
    OpenCards,
    CardZoom,
    OpenFill,
    CardScroll,
    OpenFrame,
    FrameDrag,
    OpenDivider,
    DividerDrag,
    Rest,
    Done,
}

impl Phases for Phase {
    const SCRIPT: &'static [(Phase, f32)] = &[
        (Phase::Settle, 2.0),
        (Phase::ZoomCold, 4.0),
        (Phase::ZoomWarm, 4.0),
        (Phase::Pan, 4.0),
        (Phase::OpenCards, 1.0),
        (Phase::CardZoom, 4.0),
        (Phase::OpenFill, 1.0),
        (Phase::CardScroll, 4.0),
        (Phase::OpenFrame, 1.0),
        (Phase::FrameDrag, 4.0),
        (Phase::OpenDivider, 1.0),
        (Phase::DividerDrag, 4.0),
        (Phase::Rest, 4.0),
    ];
    const MEASURED: &'static [(Phase, &'static str)] = &[
        (Phase::ZoomCold, "zoom_cold"),
        (Phase::ZoomWarm, "zoom_warm"),
        (Phase::Pan, "pan"),
        (Phase::CardZoom, "card_zoom"),
        (Phase::CardScroll, "card_scroll"),
        (Phase::FrameDrag, "frame_drag"),
        (Phase::DividerDrag, "divider_drag"),
        (Phase::Rest, "rest"),
    ];
    const REST: Phase = Phase::Rest;
    const DONE: Phase = Phase::Done;
}

/// What is asked for in the first seconds of the rest is the way to a standstill.
pub const REST_GRACE_SECS: f32 = 1.5;

/// The phase `t` seconds after the first frame.
pub fn script<P: Phases>(t: f32) -> P {
    let mut end = 0.0;
    for &(phase, secs) in P::SCRIPT {
        end += secs;
        if t < end {
            return phase;
        }
    }
    P::DONE
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stats {
    pub frames: usize,
    pub p50_ms: f32,
    pub p95_ms: f32,
    pub max_ms: f32,
    pub draw_p95_ms: f32,
    /// How far what the phase drives went; a phase that did nothing shows 0.
    pub moved: f32,
    /// The intervals of the frames that left something other than it was, and theirs alone.
    pub changed: usize,
    pub changed_p95_ms: f32,
    pub changed_max_ms: f32,
}

/// Nearest rank: the smallest of `sorted` that `percent` of them do not exceed; 0 when empty.
fn percentile(sorted: &[f32], percent: usize) -> f32 {
    let rank = (sorted.len() * percent).div_ceil(100);
    rank.checked_sub(1).map_or(0.0, |at| sorted[at])
}

fn sorted(values: &[f32]) -> Vec<f32> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted
}

/// What every row of the file says about the run.
#[derive(Debug, Clone, Copy)]
pub struct Run {
    pub backend: &'static str,
    /// The window, logical px.
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Row<P = Phase> {
    pub phase: P,
    pub unfocused: bool,
    pub stats: Stats,
}

/// The file's first line.
pub const HEADER: &str = "phase,backend,width,height,frames,p50_ms,p95_ms,max_ms,draw_p95_ms,moved,changed,\
    changed_p95_ms,changed_max_ms";

pub fn csv<P: Phases>(run: &Run, rows: &[Row<P>]) -> String {
    let mut out = format!("{HEADER}\n");
    for row in rows {
        let name = P::MEASURED.iter().find(|(phase, _)| *phase == row.phase).map_or("", |m| m.1);
        // A row that timed nothing, or a phase in which nothing happened, is no measurement.
        let empty = row.stats.frames == 0 || row.stats.moved == 0.0 || row.stats.changed == 0;
        let invalid = if row.phase != P::REST && empty { "!invalid" } else { "" };
        let mark = if row.unfocused { "!unfocused" } else { "" };
        let Run { backend, width, height } = *run;
        let Stats { frames, p50_ms, p95_ms, max_ms, draw_p95_ms, moved, .. } = row.stats;
        let Stats { changed, changed_p95_ms, changed_max_ms, .. } = row.stats;
        out += &format!(
            "{name}{invalid}{mark},{backend},{width:.0},{height:.0},{frames},{p50_ms:.2},{p95_ms:.2},\
             {max_ms:.2},{draw_p95_ms:.2},{moved:.2},{changed},{changed_p95_ms:.2},\
             {changed_max_ms:.2}\n"
        );
    }
    out
}

/// What a new frame asks of the driver.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step<P = Phase> {
    pub phase: P,
    /// The phase of the frame before, when this is the first of its own.
    pub left: Option<P>,
    /// Seconds into the phase, and since the frame before.
    pub t: f32,
    pub dt: f32,
}

/// What the frames of one phase left.
#[derive(Debug, Default, Clone)]
struct Tally {
    intervals: Vec<f32>,
    draws: Vec<f32>,
    /// The intervals of the frames that changed something.
    changes: Vec<f32>,
    /// The least and the most of what was noted.
    span: Option<(f32, f32)>,
    unfocused: bool,
}

/// The run so far.
#[derive(Debug)]
pub struct Bench<P = Phase> {
    /// The times of the first frame and of the last one.
    start: Option<Instant>,
    last: Option<Instant>,
    pub phase: P,
    /// In the order of the script.
    tallies: Vec<Tally>,
    focused: bool,
    /// The focus was lost since the frame before.
    lost: bool,
    /// The frame seen last left something other than it was.
    changed: bool,
    /// The frames the view itself asked for while at rest.
    pub rest_requests: usize,
}

impl<P: Phases> Default for Bench<P> {
    fn default() -> Self {
        Self {
            start: None,
            last: None,
            phase: P::default(),
            tallies: vec![Tally::default(); P::SCRIPT.len()],
            focused: false,
            lost: false,
            changed: false,
            rest_requests: 0,
        }
    }
}

impl<P: Phases> Bench<P> {
    /// A frame at `now`; `drew_ms` is what the frame before it took to draw. `None` when this
    /// frame has been seen already.
    pub fn frame(&mut self, now: Instant, drew_ms: f32) -> Option<Step<P>> {
        // iced hands a frame out again, with the same time, after a message was published in it.
        if self.last == Some(now) {
            return None;
        }
        let start = *self.start.get_or_insert(now);
        let dt = self.last.map_or(0.0, |last| now.duration_since(last).as_secs_f32());
        // The interval up to this frame is the work of the one before, and so is the drawing.
        if let Some(last) = self.last {
            if self.phase.timed() {
                let tally = &mut self.tallies[self.phase.at()];
                let interval = (now.duration_since(last).as_secs_f64() * 1000.0) as f32;
                tally.intervals.push(interval);
                if self.changed {
                    tally.changes.push(interval);
                }
                tally.draws.push(drew_ms);
            }
        }
        let t = now.duration_since(start).as_secs_f32();
        let (before, phase) = (self.phase, script::<P>(t));
        if !self.focused || self.lost {
            // Also every phase the script ran past while no frame came.
            let ran = self.tallies.iter_mut().take(phase.at() + 1).skip(before.at());
            ran.for_each(|tally| tally.unfocused = true);
        }
        self.lost = false;
        self.changed = false;
        self.last = Some(now);
        self.phase = phase;
        let left = (before != phase).then_some(before);
        Some(Step { phase, left, t: t - phase.start(), dt })
    }

    /// When the phase of the last frame is over.
    pub fn ends(&self) -> Option<Instant> {
        let secs = self.phase.start() + self.phase.secs();
        Some(self.start? + Duration::from_secs_f32(secs))
    }

    /// The quantity the current phase drives, as it is now.
    pub fn note(&mut self, value: Option<f32>) {
        let Some(value) = value else { return };
        if let Some(tally) = self.tallies.get_mut(self.phase.at()) {
            let (low, high) = tally.span.unwrap_or((value, value));
            tally.span = Some((low.min(value), high.max(value)));
        }
    }

    /// The frame just seen left the scene other than it was.
    pub fn changed(&mut self) {
        self.changed = true;
    }

    /// The window gained or lost the focus.
    pub fn focus(&mut self, focused: bool) {
        self.focused = focused;
        self.lost |= !focused;
        if !focused {
            if let Some(tally) = self.tallies.get_mut(self.phase.at()) {
                tally.unfocused = true;
            }
        }
    }

    /// One row per measured phase.
    pub fn rows(&self) -> Vec<Row<P>> {
        P::MEASURED
            .iter()
            .map(|&(phase, _)| {
                let tally = &self.tallies[phase.at()];
                let stats = if phase == P::REST {
                    Stats { frames: self.rest_requests, ..Stats::default() }
                } else {
                    let intervals = sorted(&tally.intervals);
                    let changes = sorted(&tally.changes);
                    Stats {
                        frames: intervals.len(),
                        p50_ms: percentile(&intervals, 50),
                        p95_ms: percentile(&intervals, 95),
                        max_ms: percentile(&intervals, 100),
                        draw_p95_ms: percentile(&sorted(&tally.draws), 95),
                        moved: tally.span.map_or(0.0, |(low, high)| high - low),
                        changed: changes.len(),
                        changed_p95_ms: percentile(&changes, 95),
                        changed_max_ms: percentile(&changes, 100),
                    }
                };
                Row { phase, unfocused: tally.unfocused, stats }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn percentiles_on_known_data() {
        let data: Vec<f32> = (1..=100).rev().map(|n| n as f32).collect();
        let data = sorted(&data);
        assert_eq!(
            (percentile(&data, 50), percentile(&data, 95), percentile(&data, 100)),
            (50.0, 95.0, 100.0)
        );
        assert_eq!(percentile(&[7.0], 95), 7.0);
        assert_eq!(percentile(&[], 95), 0.0);
    }

    #[test]
    fn the_script_visits_every_phase_in_order_and_stays_under_45_seconds() {
        use Phase::*;
        let mut seen: Vec<Phase> = Vec::new();
        for tick in 0..5000 {
            let phase: Phase = script(tick as f32 * 0.01);
            if seen.last() != Some(&phase) {
                seen.push(phase);
            }
        }
        assert_eq!(
            seen,
            [
                Settle, ZoomCold, ZoomWarm, Pan, OpenCards, CardZoom, OpenFill, CardScroll,
                OpenFrame, FrameDrag, OpenDivider, DividerDrag, Rest, Done
            ]
        );
        // The window may stay open 45 s at most, and needs some of them to open.
        let total = Phase::DONE.start();
        assert!((35.0..=40.0).contains(&total), "{total}");
    }

    #[test]
    fn the_csv_has_one_row_per_measured_phase() {
        let mut bench = Bench::<Phase>::default();
        bench.focus(true);
        let start = Instant::now();
        for tick in 0..3900 {
            bench.frame(at(start, tick * 10), 1.0);
            // How far the phase's quantity went; without a number nothing is noted.
            bench.note(bench.phase.timed().then_some(if tick % 2 == 0 { 2.0 } else { 3.5 }));
            if tick % 4 == 0 {
                bench.changed();
            }
        }
        bench.rest_requests = 2;
        let run = Run { backend: "wgpu", width: 1360.0, height: 860.0 };
        let text = csv(&run, &bench.rows());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], HEADER);
        let names: Vec<&str> = lines[1..].iter().map(|l| l.split(',').next().unwrap()).collect();
        assert_eq!(
            names,
            [
                "zoom_cold",
                "zoom_warm",
                "pan",
                "card_zoom",
                "card_scroll",
                "frame_drag",
                "divider_drag",
                "rest"
            ]
        );
        assert_eq!(lines[1], "zoom_cold,wgpu,1360,860,400,10.00,10.00,10.00,1.00,1.50,100,10.00,10.00");
        // At rest only the frames the map asked for count, and nothing is timed.
        assert_eq!(lines[8], "rest,wgpu,1360,860,2,0.00,0.00,0.00,0.00,0.00,0,0.00,0.00");
    }

    #[test]
    fn an_interval_belongs_to_the_frame_before_it_and_a_replay_to_none() {
        let mut bench = Bench::<Phase>::default();
        bench.focus(true);
        let start = Instant::now();
        bench.frame(at(start, 0), 0.0);
        bench.frame(at(start, 5990), 0.0);
        let step = bench.frame(at(start, 6030), 2.0).expect("a new frame");
        assert_eq!((step.phase, step.left), (Phase::ZoomWarm, Some(Phase::ZoomCold)));
        assert!((step.t - 0.03).abs() < 1e-3 && (step.dt - 0.04).abs() < 1e-3, "{step:?}");
        assert_eq!(bench.frame(at(start, 6030), 9.0), None);
        let cold = bench.rows()[0].stats;
        assert_eq!((cold.frames, cold.max_ms, cold.draw_p95_ms), (1, 40.0, 2.0));
    }

    #[test]
    fn only_the_frames_that_changed_something_are_counted_apart() {
        let mut bench = Bench::<Phase>::default();
        bench.focus(true);
        let start = Instant::now();
        bench.frame(at(start, 2000), 0.0);
        bench.frame(at(start, 2000 + 2000), 0.0);
        // The frame at 4000 changes something; its interval is the one up to 4030.
        bench.changed();
        bench.frame(at(start, 4030), 0.0);
        bench.frame(at(start, 4035), 0.0);
        let cold = bench.rows()[0].stats;
        assert_eq!((cold.changed, cold.changed_p95_ms, cold.changed_max_ms), (1, 30.0, 30.0));
    }

    #[test]
    fn a_row_that_measured_nothing_is_marked_invalid() {
        let run = Run { backend: "wgpu", width: 10.0, height: 10.0 };
        let good = Stats { frames: 5, moved: 1.0, changed: 2, ..Stats::default() };
        let row = |phase, stats| Row { phase, unfocused: false, stats };
        let names = |rows: &[Row]| -> Vec<String> {
            let text = csv(&run, rows);
            text.lines().skip(1).map(|l| l.split(',').next().unwrap().to_string()).collect()
        };
        let rows = [
            row(Phase::Pan, good),
            row(Phase::Pan, Stats { frames: 0, ..good }),
            row(Phase::Pan, Stats { moved: 0.0, ..good }),
            row(Phase::Pan, Stats { changed: 0, ..good }),
            row(Phase::Rest, Stats::default()),
        ];
        assert_eq!(names(&rows), ["pan", "pan!invalid", "pan!invalid", "pan!invalid", "rest"]);
    }

    #[test]
    fn a_phase_without_the_focus_says_so() {
        let mut bench = Bench::<Phase>::default();
        let start = Instant::now();
        // A window that never got the focus.
        bench.frame(at(start, 0), 0.0);
        bench.frame(at(start, 3000), 0.0);
        bench.focus(true);
        bench.frame(at(start, 7000), 0.0);
        bench.frame(at(start, 11_000), 0.0);
        // Lost and regained between two frames, while the script ran past the pan.
        bench.focus(false);
        bench.focus(true);
        bench.frame(at(start, 19_500), 0.0);
        bench.frame(at(start, 21_000), 0.0);
        let marked: Vec<Phase> =
            bench.rows().iter().filter(|row| row.unfocused).map(|row| row.phase).collect();
        assert_eq!(marked, [Phase::ZoomCold, Phase::Pan, Phase::CardZoom]);
        let run = Run { backend: "tiny-skia", width: 10.0, height: 10.0 };
        assert!(csv(&run, &bench.rows()).contains("\nzoom_cold!invalid!unfocused,tiny-skia,10,10,"));
    }
}
