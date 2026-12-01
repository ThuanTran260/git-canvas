use std::time::Instant;

use git_canvas_core::workflow::Direction;

const SETTLE_EPSILON: f32 = 0.002;
const SPRING_OMEGA: f32 = 28.0;
const COUNTER_LERP_RATE: f32 = 26.0;
const STAGE_SLIDE_DURATION_SECS: f32 = 0.22;
const STAGE_SLIDE_MAX_PX: f32 = 24.0;
const PUSH_GLOW_DURATION_SECS: f32 = 1.0;
const SPINNER_PERIOD_NORMAL_SECS: f32 = 1.0;
const SPINNER_PERIOD_REDUCED_SECS: f32 = 6.0;

#[derive(Debug, Clone, Default)]
pub struct AnimState {
    pub ring_pos: f32,
    pub ring_target: f32,
    pub ring_vel: f32,
    pub stage_slide: f32,
    pub commits_anim: f32,
    pub commits_target: f32,
    pub ahead_anim: f32,
    pub ahead_target: f32,
    pub push_glow: f32,
    pub spinner_phase: f32,
    pub reduced_motion: bool,
    pub last_tick: Option<Instant>,
}

impl AnimState {
    fn ring_moving(&self) -> bool {
        (self.ring_target - self.ring_pos).abs() > SETTLE_EPSILON
            || self.ring_vel.abs() > SETTLE_EPSILON
    }

    fn slide_moving(&self) -> bool {
        self.stage_slide.abs() > SETTLE_EPSILON
    }

    fn commits_moving(&self) -> bool {
        (self.commits_target - self.commits_anim).abs() > SETTLE_EPSILON
    }

    fn ahead_moving(&self) -> bool {
        (self.ahead_target - self.ahead_anim).abs() > SETTLE_EPSILON
    }

    fn glow_moving(&self) -> bool {
        self.push_glow > SETTLE_EPSILON
    }

    /// Returns `true` only while spring, slide, counter, or one-shot glow transitions are in flight.
    /// When `false` (and no background spinner/hold is running), no frame subscription is attached.
    pub fn is_active(&self) -> bool {
        self.ring_moving()
            || self.slide_moving()
            || self.commits_moving()
            || self.ahead_moving()
            || self.glow_moving()
    }

    pub fn tick(&mut self, now: Instant, has_running_activity: bool) {
        let dt = self
            .last_tick
            .map_or(0.0, |prev| now.saturating_duration_since(prev).as_secs_f32());

        if dt > 0.0 {
            if self.reduced_motion {
                self.snap_all();
            } else {
                self.step_spring(dt);
                self.step_slide(dt);
                self.step_counters(dt);
                self.step_glow(dt);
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

        if self.is_active() || has_running_activity {
            self.last_tick = Some(now);
        } else {
            self.last_tick = None;
        }
    }

    pub fn start_stage_transition(&mut self, target_step_idx: usize, direction: Direction) {
        let target = target_step_idx.min(4) as f32;
        self.ring_target = target;
        if self.reduced_motion {
            self.ring_pos = target;
            self.ring_vel = 0.0;
            self.stage_slide = 0.0;
        } else {
            self.stage_slide = match direction {
                Direction::Forward => 1.0,
                Direction::Backward => -1.0,
            };
        }
    }

    pub fn set_repo_counters(&mut self, total_commits: u32, ahead_count: u32) {
        self.commits_target = total_commits as f32;
        self.ahead_target = ahead_count as f32;
        if self.reduced_motion {
            self.commits_anim = self.commits_target;
            self.ahead_anim = self.ahead_target;
        }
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

    /// Returns the cubic ease-out horizontal stage slide offset in logical pixels (`±24px -> 0`).
    pub fn stage_slide_offset_px(&self) -> f32 {
        if self.stage_slide == 0.0 {
            return 0.0;
        }
        let mag = self.stage_slide.abs().clamp(0.0, 1.0);
        self.stage_slide.signum() * mag * mag * mag * STAGE_SLIDE_MAX_PX
    }

    pub fn commits_display(&self) -> u32 {
        self.commits_anim.round().max(0.0) as u32
    }

    pub fn ahead_display(&self) -> u32 {
        self.ahead_anim.round().max(0.0) as u32
    }

    fn snap_all(&mut self) {
        self.ring_pos = self.ring_target;
        self.ring_vel = 0.0;
        self.stage_slide = 0.0;
        self.commits_anim = self.commits_target;
        self.ahead_anim = self.ahead_target;
        self.push_glow = 0.0;
        self.last_tick = None;
    }

    fn step_spring(&mut self, dt: f32) {
        if !self.ring_moving() {
            self.ring_pos = self.ring_target;
            self.ring_vel = 0.0;
            return;
        }

        // Closed-form critically damped spring integration (unconditionally stable for any dt).
        let delta = self.ring_pos - self.ring_target;
        let coeff = self.ring_vel + SPRING_OMEGA * delta;
        let exp = (-SPRING_OMEGA * dt).exp();
        let next_delta = (delta + coeff * dt) * exp;
        let next_vel = (self.ring_vel - coeff * SPRING_OMEGA * dt) * exp;

        self.ring_pos = self.ring_target + next_delta;
        self.ring_vel = next_vel;

        if !self.ring_moving() {
            self.ring_pos = self.ring_target;
            self.ring_vel = 0.0;
        }
    }

    fn step_slide(&mut self, dt: f32) {
        if !self.slide_moving() {
            self.stage_slide = 0.0;
            return;
        }
        let delta = dt / STAGE_SLIDE_DURATION_SECS;
        if self.stage_slide > 0.0 {
            self.stage_slide = (self.stage_slide - delta).max(0.0);
        } else {
            self.stage_slide = (self.stage_slide + delta).min(0.0);
        }
        if !self.slide_moving() {
            self.stage_slide = 0.0;
        }
    }

    fn step_counters(&mut self, dt: f32) {
        let factor = 1.0 - (-COUNTER_LERP_RATE * dt).exp();
        if self.commits_moving() {
            self.commits_anim += (self.commits_target - self.commits_anim) * factor;
        }
        if !self.commits_moving() {
            self.commits_anim = self.commits_target;
        }

        if self.ahead_moving() {
            self.ahead_anim += (self.ahead_target - self.ahead_anim) * factor;
        }
        if !self.ahead_moving() {
            self.ahead_anim = self.ahead_target;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn default_anim_state_is_idle() {
        let anim = AnimState::default();
        assert!(!anim.is_active());
        assert!(anim.last_tick.is_none());
    }

    #[test]
    fn stage_transition_converges_and_settles_to_idle() {
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.start_stage_transition(2, Direction::Forward);
        assert!(anim.is_active());
        assert!(anim.stage_slide_offset_px() > 0.0);

        for i in 1..=50 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
        }

        assert!(
            (anim.ring_pos - 2.0).abs() <= SETTLE_EPSILON,
            "ring_pos={}",
            anim.ring_pos
        );
        assert_eq!(anim.stage_slide, 0.0);
        assert_eq!(anim.stage_slide_offset_px(), 0.0);
        assert!(!anim.is_active());
        assert!(anim.last_tick.is_none());

        // Backward direction offsets negatively before settling back to 0.
        anim.start_stage_transition(0, Direction::Backward);
        assert!(anim.is_active());
        assert!(anim.stage_slide_offset_px() < 0.0);
        let t1 = t0 + Duration::from_secs(1);
        anim.tick(t1, false);
        anim.tick(t1 + Duration::from_millis(800), false);
        assert_eq!(anim.ring_pos, 0.0);
        assert!(!anim.is_active());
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

        anim.start_stage_transition(3, Direction::Backward);
        assert!((anim.ring_pos - 3.0).abs() <= f32::EPSILON);
        assert_eq!(anim.stage_slide, 0.0);
        assert!(!anim.is_active());

        anim.set_repo_counters(42, 7);
        assert!((anim.commits_anim - 42.0).abs() <= f32::EPSILON);
        assert!((anim.ahead_anim - 7.0).abs() <= f32::EPSILON);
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
}
