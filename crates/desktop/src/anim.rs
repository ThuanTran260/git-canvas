use std::time::Instant;

use git_canvas_core::workflow::{Direction, StepId};

use crate::motion::{
    Progress, Spring, CLOSE_STIFFNESS, GLIDE_STIFFNESS, GROW_STIFFNESS, OPEN_STIFFNESS,
};
use crate::stage::{BlockPose, StageChange};

const SETTLE_EPSILON: f32 = 0.002;
const PUSH_GLOW_DURATION_SECS: f32 = 1.0;
const SPINNER_PERIOD_NORMAL_SECS: f32 = 1.0;
const SPINNER_PERIOD_REDUCED_SECS: f32 = 6.0;
pub const SHIMMER_PERIOD_SECS: f32 = 1.4;
const BOOT_SPLASH_FADE_SECS: f32 = 0.25;
/// Toasts and the hold button take this long to come in, and less to leave.
pub const OVERLAY_IN_SECS: f32 = 0.25;
pub const OVERLAY_OUT_SECS: f32 = 0.167;
const DRAWER_TAB_SLIDE_SECS: f32 = 0.18;
const DRAWER_TAB_SLIDE_MAX_PX: f32 = 16.0;

#[derive(Debug, Clone)]
pub struct AnimState {
    /// The step change under way.
    pub stage: Option<StageChange>,
    /// The counters of the repository card, on their way to the numbers of the repository.
    pub commits: Spring,
    pub ahead: Spring,
    /// The number on the draft badge, on its way to the draft's total.
    pub draft: Spring,
    /// How far the draft badge is there.
    pub draft_badge: Progress,
    pub push_glow: f32,
    pub spinner_phase: f32,
    pub shimmer_phase: f32,
    pub boot_splash_alpha: f32,
    pub boot_splash_target: f32,
    /// `0.0` closed, `1.0` open; so is `modal`.
    pub drawer: Progress,
    pub drawer_content_slide: f32,
    pub modal: Progress,
    /// The update card, the same way.
    pub update: Progress,
    /// From the steps (`0.0`) to Explore (`1.0`).
    pub explore: Progress,
    pub reduced_motion: bool,
    /// No real GPU: a step change only slides, and Explore is there at once.
    pub software_gpu: bool,
    pub last_tick: Option<Instant>,
}

/// Nothing shown and nothing moving.
impl Default for AnimState {
    fn default() -> Self {
        Self {
            stage: None,
            commits: Spring::new(0.0, GLIDE_STIFFNESS),
            ahead: Spring::new(0.0, GLIDE_STIFFNESS),
            draft: Spring::new(0.0, GLIDE_STIFFNESS),
            draft_badge: Progress::new(0.0, GROW_STIFFNESS),
            push_glow: 0.0,
            spinner_phase: 0.0,
            shimmer_phase: 0.0,
            boot_splash_alpha: 0.0,
            boot_splash_target: 0.0,
            drawer: Progress::new(0.0, OPEN_STIFFNESS),
            drawer_content_slide: 0.0,
            modal: Progress::new(0.0, OPEN_STIFFNESS),
            update: Progress::new(0.0, OPEN_STIFFNESS),
            explore: Progress::new(0.0, GROW_STIFFNESS),
            reduced_motion: false,
            software_gpu: false,
            last_tick: None,
        }
    }
}

/// Sinusoidal ease-in-out (`0.0..=1.0`), used for smooth continuous shimmer sweeps.
pub fn ease_in_out_sine(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    0.5 * (1.0 - (std::f32::consts::PI * x).cos())
}

/// Quintic ease-out (`0.0..=1.0`), fast launch with a soft tail for stage block entrances.
pub fn ease_out_quint(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(5)
}

/// Cubic ease-out (`0.0..=1.0`), no overshoot; used by the refresh veil, cross-fade and count-up.
pub fn ease_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

/// Cubic ease-out in the direction of travel: rising values use `1 - (1 - x)^3`,
/// falling values use `x^3`, so both directions start fast and settle slowly.
fn ease_out_cubic_toward(value: f32, target: f32) -> f32 {
    let x = value.clamp(0.0, 1.0);
    if target >= value {
        1.0 - (1.0 - x).powi(3)
    } else {
        x.powi(3)
    }
}

/// Points the drawer or the modal at open or closed, from where it is and at the speed it has.
fn aim_overlay(overlay: &mut Progress, open: bool, reduced_motion: bool) {
    if open {
        overlay.aim_with(1.0, OPEN_STIFFNESS);
    } else {
        overlay.aim_with(0.0, CLOSE_STIFFNESS);
    }
    if reduced_motion {
        overlay.snap();
    }
}

/// Moves `value` toward `target` by at most `step`, snapping onto `target` once within `SETTLE_EPSILON`.
fn step_toward(value: f32, target: f32, step: f32) -> f32 {
    if (target - value).abs() <= SETTLE_EPSILON {
        return target;
    }
    let next = if target > value {
        (value + step).min(target)
    } else {
        (value - step).max(target)
    };
    if (target - next).abs() <= SETTLE_EPSILON {
        target
    } else {
        next
    }
}

impl AnimState {
    fn boot_splash_moving(&self) -> bool {
        (self.boot_splash_target - self.boot_splash_alpha).abs() > SETTLE_EPSILON
    }

    fn drawer_tab_moving(&self) -> bool {
        self.drawer_content_slide.abs() > SETTLE_EPSILON
    }

    fn glow_moving(&self) -> bool {
        self.push_glow > SETTLE_EPSILON
    }

    /// Returns `true` only while stagger, counter, one-shot glow, boot splash, or drawer transitions are in flight.
    /// When `false` (and no background spinner/hold is running), no frame subscription is attached.
    pub fn is_active(&self) -> bool {
        self.is_stage_staggering()
            || !self.commits.is_settled()
            || !self.ahead.is_settled()
            || !self.draft.is_settled()
            || !self.draft_badge.is_settled()
            || self.glow_moving()
            || self.boot_splash_moving()
            || !self.drawer.is_settled()
            || self.drawer_tab_moving()
            || !self.modal.is_settled()
            || !self.update.is_settled()
            || !self.explore.is_settled()
    }

    pub fn tick(&mut self, now: Instant, has_running_activity: bool) {
        let dt = self
            .last_tick
            .map_or(0.0, |prev| now.saturating_duration_since(prev).as_secs_f32());

        if dt > 0.0 {
            if self.reduced_motion {
                self.snap_all();
            } else {
                self.step_stage(dt);
                self.commits.step(dt);
                self.ahead.step(dt);
                self.draft.step(dt);
                self.draft_badge.step(dt);
                self.step_glow(dt);
                self.step_boot_splash(dt);
                self.drawer.step(dt);
                self.step_drawer_tab(dt);
                self.modal.step(dt);
                self.update.step(dt);
                self.explore.step(dt);
            }
        }

        if has_running_activity {
            let period = if self.reduced_motion {
                SPINNER_PERIOD_REDUCED_SECS
            } else {
                SPINNER_PERIOD_NORMAL_SECS
            };
            if dt > 0.0 {
                self.spinner_phase = (self.spinner_phase + dt / period).rem_euclid(1.0);
            }
        } else {
            self.spinner_phase = 0.0;
        }

        if has_running_activity && !self.reduced_motion {
            if dt > 0.0 {
                self.shimmer_phase =
                    (self.shimmer_phase + dt / SHIMMER_PERIOD_SECS).rem_euclid(1.0);
            }
        } else {
            self.shimmer_phase = 0.0;
        }

        if self.is_active() || has_running_activity {
            self.last_tick = Some(now);
        } else {
            self.last_tick = None;
        }
    }

    /// Hands the content on screen over from step `from` to the next selected one, after a
    /// click at window height `from_y`.
    pub fn start_stage_transition(
        &mut self,
        from: StepId,
        direction: Direction,
        from_y: Option<f32>,
    ) {
        if self.reduced_motion {
            self.stage = None;
            return;
        }
        let sign = match direction {
            Direction::Forward => 1.0,
            Direction::Backward => -1.0,
        };
        self.stage = Some(if self.software_gpu {
            StageChange::slide(from, sign)
        } else {
            match &self.stage {
                // Mid-way, what is on screen is what leaves, from where it is.
                Some(under_way) => {
                    StageChange::new(under_way.shown(from), sign, from_y).after(under_way)
                }
                None => StageChange::new(from, sign, from_y),
            }
        });
    }

    /// Nothing of the old content is on screen: the new one arrives at once.
    pub fn skip_stage_leave(&mut self) {
        if let Some(change) = &mut self.stage {
            change.skip_leave();
        }
    }

    /// Puts the selected step in place.
    pub fn finish_stage_transition(&mut self) {
        self.stage = None;
        self.rest_clock();
    }

    /// Puts what nobody sees while Explore covers the steps in place: the selected step, and
    /// without the drawer what moves on its card of the repository. The clock goes on, for work
    /// that is still running.
    pub fn settle_steps(&mut self) {
        self.stage = None;
        if !self.is_drawer_visible() {
            self.commits.snap();
            self.ahead.snap();
            self.push_glow = 0.0;
        }
    }

    /// Heads for Explore or for the steps, from where the change is and at the speed it has.
    pub fn set_exploring(&mut self, open: bool) {
        self.explore.aim(if open { 1.0 } else { 0.0 });
        if self.reduced_motion || self.software_gpu {
            self.explore.snap();
        }
    }

    /// 0 at the steps, 1 at Explore.
    pub fn explore_stage(&self) -> f32 {
        self.explore.value()
    }

    /// Puts the panels where they are going: the selected step, and Explore or the steps.
    pub fn land(&mut self) {
        self.explore.snap();
        self.finish_stage_transition();
    }

    /// With nothing left moving, forgets when the last frame was: the time until something moves
    /// again is no part of its first step.
    pub fn rest_clock(&mut self) {
        if !self.is_active() {
            self.last_tick = None;
        }
    }

    pub fn set_repo_counters(&mut self, total_commits: u32, ahead_count: u32) {
        self.commits.set_target(total_commits as f32);
        self.ahead.set_target(ahead_count as f32);
        if self.reduced_motion {
            self.commits.snap();
            self.ahead.snap();
        }
    }

    /// Heads the draft badge for the draft's `total`. While squares are `in_air` its number
    /// only goes down: what they carry is counted as they land.
    pub fn aim_draft(&mut self, total: u32, in_air: bool) {
        let rested = !self.is_active();
        let total = total as f32;
        let target = if in_air { self.draft.target.min(total) } else { total };
        self.draft.set_target(target);
        if target > 0.0 {
            self.draft_badge.aim_with(1.0, GROW_STIFFNESS);
        } else {
            self.draft_badge.aim_with(0.0, CLOSE_STIFFNESS);
        }
        if self.reduced_motion {
            self.snap_draft();
        }
        if rested && self.is_active() {
            // The clock may be from before a long rest, which is no part of this count.
            self.last_tick = None;
        }
    }

    /// Puts the draft badge where it is heading.
    pub fn snap_draft(&mut self) {
        self.draft.snap();
        self.draft_badge.snap();
    }

    pub fn draft_display(&self) -> u32 {
        self.draft.value.round().max(0.0) as u32
    }

    pub fn trigger_push_glow(&mut self) {
        if !self.reduced_motion {
            self.push_glow = 1.0;
        }
    }

    pub fn set_reduced_motion(&mut self, enabled: bool) {
        self.reduced_motion = enabled;
        if enabled {
            self.snap_all();
        }
    }

    pub fn is_stage_staggering(&self) -> bool {
        self.stage.is_some()
    }

    pub fn is_stage_leaving(&self) -> bool {
        self.stage.as_ref().is_some_and(StageChange::leaving)
    }

    /// The step whose content is on screen while `target` is the selected one.
    pub fn shown_step(&self, target: StepId) -> StepId {
        self.stage.as_ref().map_or(target, |change| change.shown(target))
    }

    pub fn stage_block(&self, index: usize) -> BlockPose {
        self.stage.as_ref().map_or(BlockPose::REST, |change| change.block(index))
    }

    pub fn commits_display(&self) -> u32 {
        self.commits.value.round().max(0.0) as u32
    }

    pub fn ahead_display(&self) -> u32 {
        self.ahead.value.round().max(0.0) as u32
    }

    /// Creates the state for app startup, with the boot splash fully visible.
    pub fn for_boot() -> Self {
        Self {
            boot_splash_alpha: 1.0,
            boot_splash_target: 1.0,
            ..Self::default()
        }
    }

    /// Starts the boot splash fade-out. Snaps immediately when reduced motion is enabled.
    /// The splash only ever fades out, so its progress is not remapped on reversal (there is no reverse path).
    pub fn dismiss_boot_splash(&mut self) {
        self.boot_splash_target = 0.0;
        // The screen may have rested for minutes on an error: that time is not part of the fade.
        self.last_tick = None;
        if self.reduced_motion {
            self.boot_splash_alpha = self.boot_splash_target;
        }
    }

    /// Takes the boot screen away with no fade, for a start too quick to have shown it.
    pub fn skip_boot_splash(&mut self) {
        self.dismiss_boot_splash();
        self.boot_splash_alpha = 0.0;
    }

    /// Animates the drawer open or closed. Snaps immediately when reduced motion is enabled.
    pub fn set_drawer_open(&mut self, open: bool) {
        aim_overlay(&mut self.drawer, open, self.reduced_motion);
    }

    /// Animates the modal open or closed, with the drawer's reversal rule.
    pub fn set_modal_open(&mut self, open: bool) {
        aim_overlay(&mut self.modal, open, self.reduced_motion);
    }

    pub fn is_modal_visible(&self) -> bool {
        self.modal.value() > SETTLE_EPSILON
    }

    /// How far the modal is open (`0.0..=1.0`).
    pub fn modal_eased(&self) -> f32 {
        self.modal.value()
    }

    /// Animates the update card in or out, as the modal.
    pub fn set_update_open(&mut self, open: bool) {
        aim_overlay(&mut self.update, open, self.reduced_motion);
    }

    pub fn is_update_visible(&self) -> bool {
        self.update.value() > SETTLE_EPSILON
    }

    /// How far the update card is in (`0.0..=1.0`).
    pub fn update_eased(&self) -> f32 {
        self.update.value()
    }

    /// Starts the drawer content slide for a tab switch. Reduced motion skips the slide.
    pub fn start_drawer_tab_switch(&mut self, direction: Direction) {
        if self.reduced_motion {
            self.drawer_content_slide = 0.0;
        } else {
            self.drawer_content_slide = match direction {
                Direction::Forward => 1.0,
                Direction::Backward => -1.0,
            };
        }
    }

    pub fn is_boot_splash_visible(&self) -> bool {
        self.boot_splash_alpha > SETTLE_EPSILON
    }

    pub fn is_drawer_visible(&self) -> bool {
        self.drawer.value() > SETTLE_EPSILON
    }

    /// Returns the cubic ease-out boot splash opacity (`0.0..=1.0`).
    pub fn boot_splash_eased(&self) -> f32 {
        ease_out_cubic_toward(self.boot_splash_alpha, self.boot_splash_target)
    }

    /// How far the drawer is open (`0.0..=1.0`).
    pub fn drawer_eased(&self) -> f32 {
        self.drawer.value()
    }

    /// Returns the cubic ease-out drawer content offset in logical pixels (`±16px -> 0`).
    pub fn drawer_content_offset_px(&self) -> f32 {
        if self.drawer_content_slide == 0.0 {
            return 0.0;
        }
        let mag = self.drawer_content_slide.abs().clamp(0.0, 1.0);
        self.drawer_content_slide.signum() * mag * mag * mag * DRAWER_TAB_SLIDE_MAX_PX
    }

    fn snap_all(&mut self) {
        self.stage = None;
        self.commits.snap();
        self.ahead.snap();
        self.snap_draft();
        self.push_glow = 0.0;
        self.shimmer_phase = 0.0;
        self.boot_splash_alpha = self.boot_splash_target;
        self.drawer.snap();
        self.drawer_content_slide = 0.0;
        self.modal.snap();
        self.update.snap();
        self.explore.snap();
        self.last_tick = None;
    }

    fn step_stage(&mut self, dt: f32) {
        if self.stage.as_mut().is_some_and(|change| !change.step(dt)) {
            self.stage = None;
        }
    }

    fn step_glow(&mut self, dt: f32) {
        if !self.glow_moving() {
            self.push_glow = 0.0;
            return;
        }
        self.push_glow = (self.push_glow - dt / PUSH_GLOW_DURATION_SECS).max(0.0);
        if !self.glow_moving() {
            self.push_glow = 0.0;
        }
    }

    fn step_boot_splash(&mut self, dt: f32) {
        self.boot_splash_alpha = step_toward(
            self.boot_splash_alpha,
            self.boot_splash_target,
            dt / BOOT_SPLASH_FADE_SECS,
        );
    }

    fn step_drawer_tab(&mut self, dt: f32) {
        self.drawer_content_slide = step_toward(
            self.drawer_content_slide,
            0.0,
            dt / DRAWER_TAB_SLIDE_SECS,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::ARRIVE_MAX;
    use std::time::Duration;

    #[test]
    fn default_anim_state_is_idle() {
        let anim = AnimState::default();
        assert!(!anim.is_active());
        assert!(anim.last_tick.is_none());
    }

    /// Ticks every 4 ms from `from_ms` to `to_ms` after `t0`.
    fn run(anim: &mut AnimState, t0: Instant, from_ms: u64, to_ms: u64) {
        for ms in (from_ms..=to_ms).step_by(4) {
            anim.tick(t0 + Duration::from_millis(ms), false);
        }
    }

    #[test]
    fn three_quick_changes_end_on_the_last_step() {
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.start_stage_transition(StepId::Sync, Direction::Forward, None);
        run(&mut anim, t0, 0, 40);
        let half = anim.stage_block(0).opacity;
        assert!(half > 0.3 && half < 0.7, "{half}");

        anim.start_stage_transition(StepId::Repo, Direction::Forward, None);
        assert_eq!(anim.shown_step(StepId::Paint), StepId::Sync, "still the first on screen");
        assert_eq!(anim.stage_block(0).opacity, half, "from what is seen");
        run(&mut anim, t0, 44, 80);
        anim.start_stage_transition(StepId::Paint, Direction::Backward, None);
        assert_eq!(anim.shown_step(StepId::Repo), StepId::Sync);
        assert!(anim.stage_block(0).opacity < half);

        run(&mut anim, t0, 84, 172);
        assert_eq!(anim.shown_step(StepId::Repo), StepId::Repo);
        assert!(anim.stage_block(0).x < 0.0, "from the side of the last one");
        assert!(!anim.is_stage_leaving());

        run(&mut anim, t0, 176, 1400);
        assert!(!anim.is_stage_staggering() && !anim.is_active());
        assert_eq!(anim.shown_step(StepId::Repo), StepId::Repo);
        assert_eq!(anim.stage_block(0), BlockPose::REST);
        assert!(anim.last_tick.is_none());
    }

    #[test]
    fn a_change_under_way_can_be_skipped_to_arrival_or_put_in_place() {
        let mut anim = AnimState::default();
        anim.start_stage_transition(StepId::Sync, Direction::Forward, None);
        assert!(anim.is_stage_leaving());
        anim.skip_stage_leave();
        assert!(!anim.is_stage_leaving() && anim.is_stage_staggering());
        assert_eq!(anim.shown_step(StepId::Repo), StepId::Repo);
        assert_eq!(anim.stage_block(0).opacity, 0.0);

        anim.finish_stage_transition();
        assert!(!anim.is_stage_staggering() && !anim.is_active());
        assert_eq!(anim.stage_block(0), BlockPose::REST);
    }

    #[test]
    fn a_change_put_in_place_leaves_no_clock_unless_something_else_moves() {
        let t0 = Instant::now();
        let mut anim = AnimState::default();
        anim.start_stage_transition(StepId::Sync, Direction::Forward, None);
        run(&mut anim, t0, 0, 32);
        anim.finish_stage_transition();
        assert!(anim.last_tick.is_none());

        anim.start_stage_transition(StepId::Sync, Direction::Forward, None);
        anim.set_drawer_open(true);
        run(&mut anim, t0, 40, 72);
        anim.finish_stage_transition();
        assert!(anim.last_tick.is_some(), "the drawer is still on its way");
    }

    #[test]
    fn reduced_motion_has_no_change() {
        let mut anim = AnimState::default();
        anim.set_reduced_motion(true);
        anim.start_stage_transition(StepId::Sync, Direction::Forward, Some(200.0));
        assert!(!anim.is_stage_staggering() && !anim.is_stage_leaving() && !anim.is_active());
        assert_eq!(anim.shown_step(StepId::Repo), StepId::Repo);
        assert_eq!(anim.stage_block(3), BlockPose::REST);

        // Switched on in the middle of the way.
        anim.set_reduced_motion(false);
        anim.start_stage_transition(StepId::Repo, Direction::Forward, None);
        assert!(anim.is_stage_leaving());
        anim.set_reduced_motion(true);
        assert_eq!(anim.shown_step(StepId::Paint), StepId::Paint);
        assert_eq!(anim.stage_block(0), BlockPose::REST);
        assert!(!anim.is_active());
    }

    #[test]
    fn software_renderer_only_slides() {
        for (direction, sign) in [(Direction::Forward, 1.0), (Direction::Backward, -1.0)] {
            let mut anim = AnimState { software_gpu: true, ..AnimState::default() };
            let t0 = Instant::now();
            anim.start_stage_transition(StepId::Sync, direction, Some(200.0));
            assert!(anim.is_stage_staggering() && !anim.is_stage_leaving());
            assert_eq!(anim.shown_step(StepId::Repo), StepId::Repo, "nothing leaves");
            let (first, second) = (anim.stage_block(0), anim.stage_block(1));
            assert_eq!((first.x, first.opacity, second.opacity), (sign * 16.0, 1.0, 1.0));
            assert_eq!(first.y.at(100.0), 0.0);

            anim.tick(t0, false);
            run(&mut anim, t0, 4, 120);
            let (first, second) = (anim.stage_block(0), anim.stage_block(1));
            assert!(first.x * sign > 0.0 && first.x * sign < second.x * sign, "{first:?} {second:?}");
            for index in 0..ARRIVE_MAX {
                assert_eq!(anim.stage_block(index).opacity, 1.0, "no veil: {index}");
            }

            run(&mut anim, t0, 124, 480);
            assert!(anim.is_stage_staggering(), "the eighth block is still coming");
            run(&mut anim, t0, 484, 500);
            assert!(!anim.is_stage_staggering() && !anim.is_active());
        }
    }

    #[test]
    fn explore_opens_on_a_spring_and_turns_round_without_a_jump() {
        reverses_without_a_jump((AnimState::set_exploring, AnimState::explore_stage));

        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.set_exploring(true);
        assert_eq!(anim.explore_stage(), 0.0, "it starts where the steps are");
        assert!(anim.is_active());
        run(&mut anim, t0, 0, 1200);
        assert_eq!(anim.explore_stage(), 1.0);
        assert!(!anim.is_active() && anim.last_tick.is_none());
        anim.set_exploring(true);
        assert!(!anim.is_active(), "told again, it stays");
    }

    #[test]
    fn covered_steps_have_nothing_moving() {
        let mut anim = AnimState::default();
        anim.start_stage_transition(StepId::Sync, Direction::Forward, None);
        anim.set_repo_counters(40, 3);
        anim.trigger_push_glow();
        run(&mut anim, Instant::now(), 0, 32);
        assert!(anim.is_active());
        anim.settle_steps();
        assert!(!anim.is_active() && anim.last_tick.is_some());
        assert_eq!((anim.commits_display(), anim.ahead_display()), (40, 3));
    }

    #[test]
    fn explore_is_there_at_once_without_motion_or_gpu() {
        let still = AnimState { reduced_motion: true, ..AnimState::default() };
        let software = AnimState { software_gpu: true, ..AnimState::default() };
        for mut anim in [still, software] {
            for (open, stage) in [(true, 1.0), (false, 0.0)] {
                anim.set_exploring(open);
                assert_eq!(anim.explore_stage(), stage);
                assert!(!anim.is_active());
            }
        }
        // Reduced motion switched on, or the window resized, in the middle of the way.
        let ends: [fn(&mut AnimState); 2] = [|anim| anim.set_reduced_motion(true), AnimState::land];
        for end in ends {
            let mut anim = AnimState::default();
            anim.set_exploring(true);
            run(&mut anim, Instant::now(), 0, 100);
            assert!(anim.explore_stage() > 0.0 && anim.explore_stage() < 1.0);
            end(&mut anim);
            assert_eq!(anim.explore_stage(), 1.0);
            assert!(!anim.is_active() && anim.last_tick.is_none());
        }
    }

    #[test]
    fn repo_counters_and_push_glow_converge_to_idle() {
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.set_repo_counters(120, 4);
        anim.trigger_push_glow();
        assert!(anim.is_active());

        for i in 0..=70 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
        }

        assert_eq!(anim.commits_display(), 120);
        assert_eq!(anim.ahead_display(), 4);
        assert_eq!(anim.push_glow, 0.0);
        assert!(!anim.is_active());
        assert!(anim.last_tick.is_none());
    }

    #[test]
    fn reduced_motion_snaps_transitions_suppresses_glow_and_slows_spinner() {
        let mut anim = AnimState::default();
        anim.set_reduced_motion(true);

        anim.set_repo_counters(42, 7);
        assert_eq!(anim.commits.value, 42.0);
        assert_eq!(anim.ahead.value, 7.0);
        assert!(!anim.is_active());

        anim.trigger_push_glow();
        assert_eq!(anim.push_glow, 0.0);
        assert!(!anim.is_active());

        let t0 = Instant::now();
        anim.tick(t0, true);
        anim.tick(t0 + Duration::from_secs(3), true);
        assert!(
            (anim.spinner_phase - 0.5).abs() <= 0.01,
            "expected 6.0s period at 3s -> 0.5, got {}",
            anim.spinner_phase
        );

        anim.tick(t0 + Duration::from_secs(4), false);
        assert_eq!(anim.spinner_phase, 0.0);
        assert!(!anim.is_active());
        assert!(anim.last_tick.is_none());
    }

    #[test]
    fn boot_splash_fades_out_and_settles_to_idle() {
        let mut anim = AnimState::for_boot();
        assert!(anim.is_boot_splash_visible());
        assert!(!anim.is_active());

        anim.dismiss_boot_splash();
        assert!(anim.is_active());

        let t0 = Instant::now();
        for i in 0..25 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
        }

        assert_eq!(anim.boot_splash_alpha, 0.0);
        assert!(!anim.is_boot_splash_visible());
        assert!(!anim.is_active());
    }

    #[test]
    fn drawer_opens_closes_and_tab_switches_smoothly() {
        let mut anim = AnimState::default();
        let t0 = Instant::now();

        anim.set_drawer_open(true);
        assert!(anim.is_active());
        for i in 0..=45 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
        }
        assert_eq!(anim.drawer_eased(), 1.0);
        assert!(anim.is_drawer_visible());
        assert!(!anim.is_active());

        let t1 = t0 + Duration::from_secs(1);
        anim.start_drawer_tab_switch(Direction::Forward);
        assert!(anim.is_active());
        assert_eq!(anim.drawer_content_offset_px(), 16.0);
        anim.tick(t1, false);
        anim.tick(t1 + Duration::from_millis(16), false);
        let mid = anim.drawer_content_offset_px();
        assert!(mid > 0.0 && mid < 16.0, "mid offset={mid}");
        for i in 2..=30 {
            anim.tick(t1 + Duration::from_millis(i * 16), false);
        }
        assert_eq!(anim.drawer_content_offset_px(), 0.0);
        assert!(!anim.is_active());

        let t2 = t1 + Duration::from_secs(1);
        anim.set_drawer_open(false);
        assert!(anim.is_active());
        for i in 0..=40 {
            anim.tick(t2 + Duration::from_millis(i * 16), false);
        }
        assert_eq!(anim.drawer_eased(), 0.0);
        assert!(!anim.is_drawer_visible());
        assert!(!anim.is_active());
        assert!(anim.last_tick.is_none());
    }

    #[test]
    fn reduced_motion_snaps_boot_splash_and_drawer() {
        let mut anim = AnimState::for_boot();
        anim.set_reduced_motion(true);

        anim.dismiss_boot_splash();
        assert_eq!(anim.boot_splash_alpha, 0.0);
        assert!(!anim.is_boot_splash_visible());
        assert!(!anim.is_active());

        anim.set_drawer_open(true);
        assert_eq!(anim.drawer_eased(), 1.0);
        assert!(anim.is_drawer_visible());
        assert!(!anim.is_active());

        anim.start_drawer_tab_switch(Direction::Backward);
        assert_eq!(anim.drawer_content_offset_px(), 0.0);
        assert!(!anim.is_active());
    }

    #[test]
    fn drawer_eased_endpoints_and_midflight_are_strictly_between() {
        let mut anim = AnimState::default();
        assert_eq!(anim.drawer_eased(), 0.0);

        let t0 = Instant::now();
        anim.set_drawer_open(true);
        let mut mid = None;
        for i in 0..=40 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
            if i == 4 {
                mid = Some(anim.drawer_eased());
            }
        }

        let mid = mid.expect("mid-flight sample taken");
        assert!(mid > 0.0 && mid < 1.0, "mid eased={mid}");
        assert_eq!(anim.drawer_eased(), 1.0);
    }

    type Overlay = (fn(&mut AnimState, bool), fn(&AnimState) -> f32);
    const DRAWER: Overlay = (AnimState::set_drawer_open, AnimState::drawer_eased);
    const MODAL: Overlay = (AnimState::set_modal_open, AnimState::modal_eased);
    const UPDATE: Overlay = (AnimState::set_update_open, AnimState::update_eased);

    /// Opens, turns round half way and turns round again: each turn keeps the place and the
    /// speed, and no frame is a jump.
    fn reverses_without_a_jump((set_open, value): Overlay) {
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        let frame = |ms: u64| t0 + Duration::from_millis(ms);
        set_open(&mut anim, true);
        for ms in (0..=64).step_by(4) {
            anim.tick(frame(ms), false);
        }
        let mut from = 64;
        for open in [false, true] {
            let before = value(&anim);
            assert!(before > 0.0 && before < 1.0, "before={before}");
            set_open(&mut anim, open);
            assert_eq!(value(&anim), before, "turning moves nothing");
            anim.tick(frame(from + 4), false);
            let carried = value(&anim);
            assert_eq!(carried > before, !open, "the speed carries on: {before} -> {carried}");
            assert!((carried - before).abs() < 0.04, "{before} -> {carried}");
            let mut previous = carried;
            for ms in (from + 8..=from + 64).step_by(4) {
                anim.tick(frame(ms), false);
                let now = value(&anim);
                assert!((now - previous).abs() < 0.04, "{previous} -> {now}");
                previous = now;
            }
            from += 64;
        }
        anim.tick(t0 + Duration::from_secs(60), false);
        assert_eq!(value(&anim), 1.0);
        assert!(!anim.is_active(), "a long gap lands on the target");
    }

    #[test]
    fn drawer_opens_and_closes_on_a_spring_without_a_jump_when_reversed() {
        reverses_without_a_jump(DRAWER);
    }

    #[test]
    fn modal_opens_and_closes_on_a_spring_without_a_jump_when_reversed() {
        reverses_without_a_jump(MODAL);
    }

    #[test]
    fn the_update_card_opens_and_closes_like_the_modal() {
        reverses_without_a_jump(UPDATE);

        let mut anim = AnimState::default();
        assert!(!anim.is_update_visible());
        anim.set_update_open(true);
        assert!(anim.is_active());
        anim.set_reduced_motion(true);
        assert_eq!(anim.update_eased(), 1.0);
        assert!(anim.is_update_visible() && !anim.is_active());
        anim.set_update_open(false);
        assert!(!anim.is_update_visible() && !anim.is_active());
    }

    #[test]
    fn closing_is_quicker_than_opening() {
        /// Ticks every millisecond until the value is within 0.05 of `end`.
        fn millis_to(anim: &mut AnimState, value: fn(&AnimState) -> f32, end: f32, from: Instant) -> u64 {
            anim.tick(from, false);
            for ms in 1..2000 {
                anim.tick(from + Duration::from_millis(ms), false);
                if (value(anim) - end).abs() <= 0.05 {
                    return ms;
                }
            }
            panic!("never gets there");
        }
        for (set_open, value) in [DRAWER, MODAL, UPDATE] {
            let mut anim = AnimState::default();
            let t0 = Instant::now();
            set_open(&mut anim, true);
            let into = millis_to(&mut anim, value, 1.0, t0);
            assert!((270..=278).contains(&into), "in took {into} ms");
            anim.tick(t0 + Duration::from_secs(5), false);
            set_open(&mut anim, false);
            let out = millis_to(&mut anim, value, 0.0, t0 + Duration::from_secs(10));
            assert!((209..=216).contains(&out), "out took {out} ms");
        }
    }

    #[test]
    fn counters_run_on_a_spring_and_land_on_the_number() {
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.set_repo_counters(100, 4);
        anim.tick(t0, false);
        let mut previous = 0;
        for i in 1..=80 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
            let now = anim.commits_display();
            assert!((previous..=100).contains(&now), "{previous} -> {now}");
            if i == 1 {
                // A spring starts from rest; the old exponential jumped a third of the way.
                assert!(now <= 3, "first frame: {now}");
            }
            previous = now;
        }
        assert_eq!((anim.commits.value, anim.ahead.value), (100.0, 4.0));
        assert!(!anim.is_active());
    }

    #[test]
    fn reduced_motion_snaps_drawer_modal_and_counters() {
        // Switched on in the middle of the way, and then for new targets.
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.set_drawer_open(true);
        anim.set_modal_open(true);
        anim.set_repo_counters(50, 3);
        anim.tick(t0, false);
        anim.tick(t0 + Duration::from_millis(48), false);
        assert!(anim.drawer_eased() < 1.0 && anim.commits_display() < 50);
        anim.set_reduced_motion(true);
        assert_eq!((anim.drawer_eased(), anim.modal_eased()), (1.0, 1.0));
        assert_eq!((anim.commits_display(), anim.ahead_display()), (50, 3));
        assert!(!anim.is_active());

        anim.set_drawer_open(false);
        anim.set_modal_open(false);
        anim.set_repo_counters(70, 1);
        assert!(!anim.is_drawer_visible() && !anim.is_modal_visible());
        assert_eq!((anim.commits_display(), anim.ahead_display()), (70, 1));
        assert!(!anim.is_active());
    }

    #[test]
    fn the_draft_badge_waits_for_squares_in_the_air_and_leaves_quicker_than_it_grows() {
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        let mut frame = 0;
        let mut run = |anim: &mut AnimState, frames: u32| {
            for _ in 0..frames {
                anim.tick(t0 + Duration::from_millis(16 * frame), false);
                frame += 1;
            }
        };
        anim.aim_draft(10, false);
        assert!(anim.is_active());
        run(&mut anim, 13);
        let grown = anim.draft_badge.value();
        assert!(grown > 0.6 && grown < 0.95, "{grown}");
        run(&mut anim, 100);
        assert_eq!((anim.draft_display(), anim.draft_badge.value()), (10, 1.0));
        assert!(!anim.is_active());

        // With a square in the air the number only goes down.
        anim.aim_draft(14, true);
        assert_eq!(anim.draft.target, 10.0);
        anim.aim_draft(6, true);
        assert_eq!(anim.draft.target, 6.0);
        anim.aim_draft(14, false);
        assert_eq!(anim.draft.target, 14.0);

        anim.aim_draft(0, false);
        run(&mut anim, 14);
        let left = anim.draft_badge.value();
        assert!(left < 0.07, "gone sooner than it came: {left}");
        run(&mut anim, 100);
        assert_eq!((anim.draft_display(), anim.draft_badge.value()), (0, 0.0));
        assert!(!anim.is_active());

        anim.set_reduced_motion(true);
        anim.aim_draft(3, false);
        assert_eq!((anim.draft_display(), anim.draft_badge.value()), (3, 1.0));
        assert!(!anim.is_active());
    }

    #[test]
    fn a_count_that_starts_after_a_long_rest_does_not_jump() {
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.aim_draft(10, false);
        anim.tick(t0, false);
        anim.tick(t0 + Duration::from_millis(16), false);
        // Put in place between two frames: no further frame comes to forget the clock.
        anim.snap_draft();
        anim.aim_draft(50, false);
        anim.tick(t0 + Duration::from_secs(60), false);
        anim.tick(t0 + Duration::from_secs(60) + Duration::from_millis(16), false);
        assert!(anim.draft_display() < 20, "{}", anim.draft_display());
    }

    #[test]
    fn easing_curves_hit_endpoints_and_monotonicity() {
        assert_eq!(ease_in_out_sine(-0.5), 0.0);
        assert_eq!(ease_in_out_sine(0.0), 0.0);
        assert!((ease_in_out_sine(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(ease_in_out_sine(1.0), 1.0);
        assert_eq!(ease_in_out_sine(1.5), 1.0);
        assert!(ease_in_out_sine(0.25) < 0.25);
        assert!(ease_in_out_sine(0.75) > 0.75);

        assert_eq!(ease_out_quint(-0.5), 0.0);
        assert_eq!(ease_out_quint(0.0), 0.0);
        assert_eq!(ease_out_quint(1.0), 1.0);
        assert_eq!(ease_out_quint(1.5), 1.0);
        assert!(ease_out_quint(0.5) > 0.95);
    }

    #[test]
    fn shimmer_phase_advances_during_activity_and_pauses_at_zero_when_idle_or_reduced() {
        let mut anim = AnimState::default();
        let t0 = Instant::now();

        anim.tick(t0, true);
        assert_eq!(anim.shimmer_phase, 0.0);

        anim.tick(t0 + Duration::from_millis(700), true);
        assert!(
            (anim.shimmer_phase - 0.5).abs() < 1e-3,
            "expected ~0.5 shimmer_phase at half of 1.4s period, got {}",
            anim.shimmer_phase
        );

        anim.tick(t0 + Duration::from_millis(1400), true);
        assert!(
            anim.shimmer_phase < 1e-3 || (anim.shimmer_phase - 1.0).abs() < 1e-3,
            "expected wrap around 1.4s, got {}",
            anim.shimmer_phase
        );

        // Pausing activity resets shimmer_phase to 0.0
        anim.tick(t0 + Duration::from_millis(1600), false);
        assert_eq!(anim.shimmer_phase, 0.0);

        // Reduced motion keeps shimmer_phase paused at 0.0 even with activity running
        anim.set_reduced_motion(true);
        anim.tick(t0 + Duration::from_millis(2000), true);
        anim.tick(t0 + Duration::from_millis(2700), true);
        assert_eq!(anim.shimmer_phase, 0.0);
    }
}
