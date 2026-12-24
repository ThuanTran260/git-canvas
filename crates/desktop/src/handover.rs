//! A finished step hands over to the next one: its tick is drawn and one point of light runs
//! down to the next row. Pure: time is passed in, nothing is drawn.

use git_canvas_core::workflow::StepId;

use crate::motion::{Progress, LIGHT_STIFFNESS, MARK_STIFFNESS};
use crate::views::sidebar::StepGlyph;

/// The longest the point of light is under way.
const LIGHT_MOST_SECS: f32 = 0.6;

#[derive(Debug, Clone, Copy)]
struct Light {
    from: StepId,
    to: StepId,
    way: Progress,
    secs: f32,
}

#[derive(Debug, Clone)]
pub struct HandOver {
    /// The person did something that may finish the step.
    armed: [bool; 5],
    /// The finished mark has been on screen and the step not undone since.
    seen: [bool; 5],
    ticks: [Progress; 5],
    light: Option<Light>,
}

impl Default for HandOver {
    fn default() -> Self {
        Self {
            armed: [false; 5],
            seen: [false; 5],
            ticks: [Progress::new(1.0, MARK_STIFFNESS); 5],
            light: None,
        }
    }
}

impl HandOver {
    /// The person did something that may finish `step`.
    pub fn arm(&mut self, step: StepId) {
        self.armed[step.index()] = true;
    }

    /// What was to finish `step` did not: a later `Done` that comes by itself only shows.
    pub fn disarm(&mut self, step: StepId) {
        self.armed[step.index()] = false;
    }

    #[cfg(test)]
    pub fn is_armed(&self, step: StepId) -> bool {
        self.armed[step.index()]
    }

    /// Takes the marks of the five steps as they are now. A `Number` is a step still to do; the
    /// other marks that are not `Done` say nothing about whether the step is finished.
    pub fn observe(&mut self, marks: [StepGlyph; 5]) {
        for (step, mark) in StepId::all().into_iter().zip(marks) {
            let index = step.index();
            match mark {
                StepGlyph::Done => {
                    if !self.seen[index] && self.armed[index] {
                        self.hand_over(step);
                    }
                    self.seen[index] = true;
                    self.armed[index] = false;
                }
                StepGlyph::Number(_) => self.seen[index] = false,
                StepGlyph::Active | StepGlyph::Warning => {}
            }
        }
    }

    /// Draws the tick of `step` and sends the light on to the next step, if there is one.
    fn hand_over(&mut self, step: StepId) {
        let mut tick = Progress::new(0.0, MARK_STIFFNESS);
        tick.aim(1.0);
        self.ticks[step.index()] = tick;
        if let Some(to) = StepId::all().get(step.index() + 1).copied() {
            let mut way = Progress::new(0.0, LIGHT_STIFFNESS);
            way.aim(1.0);
            self.light = Some(Light { from: step, to, way, secs: 0.0 });
        }
    }

    pub fn step(&mut self, dt: f32) {
        self.ticks.iter_mut().for_each(|tick| tick.step(dt));
        if let Some(light) = &mut self.light {
            light.way.step(dt);
            light.secs += dt;
            if light.secs >= LIGHT_MOST_SECS || light.way.is_settled() {
                self.light = None;
            }
        }
    }

    /// How much of the tick of `step` is drawn.
    pub fn tick(&self, step: StepId) -> f32 {
        self.ticks[step.index()].value()
    }

    /// The point of light under way: its two rows and the share of the way.
    pub fn light(&self) -> Option<(StepId, StepId, f32)> {
        self.light.map(|light| (light.from, light.to, light.way.value()))
    }

    pub fn is_active(&self) -> bool {
        self.light.is_some() || self.ticks.iter().any(|tick| !tick.is_settled())
    }

    /// Puts every tick in place and takes the light away.
    pub fn snap(&mut self) {
        self.ticks.iter_mut().for_each(Progress::snap);
        self.light = None;
    }

    /// The same for the light alone, which the software renderer does not show.
    pub fn drop_light(&mut self) {
        self.light = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use StepGlyph::{Active, Done, Warning};

    const TODO: StepGlyph = StepGlyph::Number(0);

    /// The marks with `mark` on `step` and every other step still to do.
    fn with(step: StepId, mark: StepGlyph) -> [StepGlyph; 5] {
        let mut marks = [TODO; 5];
        marks[step.index()] = mark;
        marks
    }

    fn run(hand: &mut HandOver, secs: f32) {
        for _ in 0..(secs / 0.016).ceil() as u32 {
            hand.step(0.016);
        }
    }

    #[test]
    fn a_mark_that_turns_done_by_the_person_draws_and_hands_over() {
        let mut hand = HandOver::default();
        hand.observe(with(StepId::Sync, Active));
        hand.arm(StepId::Sync);
        hand.observe(with(StepId::Sync, Active));
        assert!(!hand.is_active(), "the mark has not turned yet");

        hand.observe(with(StepId::Sync, Done));
        assert_eq!(hand.tick(StepId::Sync), 0.0);
        assert_eq!(hand.light(), Some((StepId::Sync, StepId::Repo, 0.0)));
        assert!(hand.is_active());

        run(&mut hand, 0.1);
        let (tick, share) = (hand.tick(StepId::Sync), hand.light().expect("on its way").2);
        assert!(tick > 0.3 && tick < 0.9, "{tick}");
        assert!(share > 0.0 && share < tick, "the light is the slower one: {share} {tick}");

        run(&mut hand, 0.45);
        assert!(hand.light().is_some(), "still under way just before 0.6 s");
        run(&mut hand, 0.1);
        assert_eq!(hand.light(), None, "never longer than 0.6 s");
        assert_eq!(hand.tick(StepId::Sync), 1.0);
        assert!(!hand.is_active());
    }

    #[test]
    fn boot_and_reload_only_show_ticks() {
        let mut hand = HandOver::default();
        hand.observe([Done, Done, Active, TODO, TODO]);
        hand.observe([Done, Done, Done, Active, TODO]);
        for step in [StepId::Sync, StepId::Repo, StepId::Paint] {
            assert_eq!(hand.tick(step), 1.0, "{step:?}");
        }
        assert_eq!(hand.light(), None);
        assert!(!hand.is_active());
    }

    #[test]
    fn a_disarmed_step_only_shows() {
        let mut hand = HandOver::default();
        hand.arm(StepId::Sync);
        hand.arm(StepId::Commits);
        hand.disarm(StepId::Commits);
        assert!(hand.is_armed(StepId::Sync), "the others stay armed");
        hand.observe(with(StepId::Commits, Done));
        assert_eq!(hand.tick(StepId::Commits), 1.0);
        assert!(!hand.is_active());
    }

    #[test]
    fn step_3_waits_until_it_is_left() {
        let mut hand = HandOver::default();
        hand.observe(with(StepId::Paint, Active));
        hand.arm(StepId::Paint);
        for _ in 0..3 {
            hand.observe(with(StepId::Paint, Active));
        }
        assert!(!hand.is_active());
        hand.observe(with(StepId::Paint, Done));
        assert_eq!(hand.light(), Some((StepId::Paint, StepId::Commits, 0.0)));
    }

    #[test]
    fn undone_and_done_again_plays_again() {
        let mut hand = HandOver::default();
        hand.arm(StepId::Paint);
        hand.observe(with(StepId::Paint, Done));
        run(&mut hand, 1.0);

        // Visited, or failed for a moment: it was never undone.
        for between in [Active, Warning] {
            hand.observe(with(StepId::Paint, between));
            hand.arm(StepId::Paint);
            hand.observe(with(StepId::Paint, Done));
            assert!(!hand.is_active(), "{between:?}");
        }

        hand.observe(with(StepId::Paint, TODO));
        hand.arm(StepId::Paint);
        hand.observe(with(StepId::Paint, Done));
        assert_eq!(hand.tick(StepId::Paint), 0.0);
        assert!(hand.light().is_some());
        run(&mut hand, 1.0);

        // Undone, and done again by no one's action: it just shows.
        hand.observe(with(StepId::Paint, TODO));
        hand.observe(with(StepId::Paint, Done));
        assert!(!hand.is_active());
    }

    #[test]
    fn step_5_has_no_light() {
        let mut hand = HandOver::default();
        hand.arm(StepId::Push);
        hand.observe(with(StepId::Push, Done));
        assert_eq!(hand.tick(StepId::Push), 0.0);
        assert_eq!(hand.light(), None);
        assert!(hand.is_active());
        run(&mut hand, 0.6);
        assert_eq!(hand.tick(StepId::Push), 1.0);
        assert!(!hand.is_active());
    }

    #[test]
    fn snapping_lands_and_the_light_can_go_alone() {
        let mut hand = HandOver::default();
        hand.arm(StepId::Sync);
        hand.observe(with(StepId::Sync, Done));
        hand.drop_light();
        assert_eq!(hand.light(), None);
        assert_eq!(hand.tick(StepId::Sync), 0.0, "the tick still moves");
        hand.snap();
        assert_eq!(hand.tick(StepId::Sync), 1.0);
        assert!(!hand.is_active());
    }
}
