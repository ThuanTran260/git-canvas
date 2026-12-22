use std::time::Instant;

use git_canvas_core::workflow::Direction;

const SETTLE_EPSILON: f32 = 0.002;
const COUNTER_LERP_RATE: f32 = 26.0;
const PUSH_GLOW_DURATION_SECS: f32 = 1.0;
const SPINNER_PERIOD_NORMAL_SECS: f32 = 1.0;
const SPINNER_PERIOD_REDUCED_SECS: f32 = 6.0;
pub const SHIMMER_PERIOD_SECS: f32 = 1.4;
const BOOT_SPLASH_FADE_SECS: f32 = 0.25;
/// The drawer and the modal take this long to come in, and less to leave.
pub const OVERLAY_IN_SECS: f32 = 0.25;
pub const OVERLAY_OUT_SECS: f32 = 0.167;
const DRAWER_TAB_SLIDE_SECS: f32 = 0.18;
const DRAWER_TAB_SLIDE_MAX_PX: f32 = 16.0;

/// Horizontal distance each step block travels while entering.
pub const STAGE_BLOCK_SLIDE_PX: f32 = 16.0;
/// Duration of one block's entrance.
pub const STAGE_BLOCK_SECS: f32 = 0.24;
/// Delay added per block index.
pub const STAGE_BLOCK_STAGGER_SECS: f32 = 0.036;
/// Number of distinct stagger slots; blocks past the last slot share its delay.
pub const STAGE_MAX_BLOCKS: usize = 8;

#[derive(Debug, Clone, Default)]
pub struct AnimState {
    /// Seconds since the current step transition started; `None` once every block has settled.
    pub stage_elapsed: Option<f32>,
    /// `+1.0` when blocks enter from the right (forward), `-1.0` from the left (backward).
    pub stage_sign: f32,
    pub commits_anim: f32,
    pub commits_target: f32,
    pub ahead_anim: f32,
    pub ahead_target: f32,
    pub push_glow: f32,
    pub spinner_phase: f32,
    pub shimmer_phase: f32,
    pub boot_splash_alpha: f32,
    pub boot_splash_target: f32,
    pub drawer_progress: f32,
    pub drawer_target: f32,
    pub drawer_content_slide: f32,
    pub modal_progress: f32,
    pub modal_target: f32,
    pub reduced_motion: bool,
    pub last_tick: Option<Instant>,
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

/// Remaps `progress` when the target flips mid-flight, so that the new curve starts from the
/// eased value the old curve had just produced. Without this the drawer jumps on reversal.
fn remap_progress_on_flip(progress: f32, old_target: f32, new_target: f32) -> f32 {
    let eased = ease_out_cubic_toward(progress, old_target);
    if new_target >= 1.0 {
        // Inverse of the rising curve `1 - (1 - p)^3`.
        1.0 - (1.0 - eased).cbrt()
    } else {
        // Inverse of the falling curve `p^3`.
        eased.cbrt()
    }
}

/// Points an overlay (drawer or modal) at open or closed, keeping what is on screen.
fn aim_overlay(progress: &mut f32, target: &mut f32, open: bool, reduced_motion: bool) {
    let new_target = if open { 1.0 } else { 0.0 };
    if new_target != *target {
        *progress = remap_progress_on_flip(*progress, *target, new_target);
        *target = new_target;
    }
    if reduced_motion {
        *progress = *target;
    }
}

/// One step of an overlay: slower on the way in than on the way out.
fn step_overlay(progress: f32, target: f32, dt: f32) -> f32 {
    let secs = if target > 0.0 {
        OVERLAY_IN_SECS
    } else {
        OVERLAY_OUT_SECS
    };
    step_toward(progress, target, dt / secs)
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

    fn drawer_moving(&self) -> bool {
        (self.drawer_target - self.drawer_progress).abs() > SETTLE_EPSILON
    }

    fn modal_moving(&self) -> bool {
        (self.modal_target - self.modal_progress).abs() > SETTLE_EPSILON
    }

    fn drawer_tab_moving(&self) -> bool {
        self.drawer_content_slide.abs() > SETTLE_EPSILON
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

    /// Returns `true` only while stagger, counter, one-shot glow, boot splash, or drawer transitions are in flight.
    /// When `false` (and no background spinner/hold is running), no frame subscription is attached.
    pub fn is_active(&self) -> bool {
        self.is_stage_staggering()
            || self.commits_moving()
            || self.ahead_moving()
            || self.glow_moving()
            || self.boot_splash_moving()
            || self.drawer_moving()
            || self.drawer_tab_moving()
            || self.modal_moving()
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
                self.step_counters(dt);
                self.step_glow(dt);
                self.step_boot_splash(dt);
                self.step_drawer(dt);
                self.step_drawer_tab(dt);
                self.modal_progress = step_overlay(self.modal_progress, self.modal_target, dt);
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

    pub fn start_stage_transition(&mut self, direction: Direction) {
        if self.reduced_motion {
            self.stage_elapsed = None;
        } else {
            self.stage_elapsed = Some(0.0);
            self.stage_sign = match direction {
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

    pub fn is_stage_staggering(&self) -> bool {
        self.stage_elapsed.is_some()
    }

    /// Eased entrance progress (`0.0..=1.0`) of step block `block`; `1.0` when settled.
    fn stage_block_eased(&self, block: usize) -> f32 {
        let Some(elapsed) = self.stage_elapsed else {
            return 1.0;
        };
        let slot = block.min(STAGE_MAX_BLOCKS - 1) as f32;
        let p = ((elapsed - STAGE_BLOCK_STAGGER_SECS * slot) / STAGE_BLOCK_SECS).clamp(0.0, 1.0);
        ease_out_quint(p)
    }

    /// Returns the horizontal offset of step block `block` in logical pixels (`±16px -> 0`).
    pub fn stage_block_offset_px(&self, block: usize) -> f32 {
        if self.stage_elapsed.is_none() {
            return 0.0;
        }
        self.stage_sign * STAGE_BLOCK_SLIDE_PX * (1.0 - self.stage_block_eased(block))
    }

    /// Returns the opacity of step block `block` (`0.0..=1.0`); `1.0` when settled.
    pub fn stage_block_alpha(&self, block: usize) -> f32 {
        self.stage_block_eased(block)
    }

    pub fn commits_display(&self) -> u32 {
        self.commits_anim.round().max(0.0) as u32
    }

    pub fn ahead_display(&self) -> u32 {
        self.ahead_anim.round().max(0.0) as u32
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
        aim_overlay(
            &mut self.drawer_progress,
            &mut self.drawer_target,
            open,
            self.reduced_motion,
        );
    }

    /// Animates the modal open or closed, with the drawer's reversal rule.
    pub fn set_modal_open(&mut self, open: bool) {
        aim_overlay(
            &mut self.modal_progress,
            &mut self.modal_target,
            open,
            self.reduced_motion,
        );
    }

    pub fn is_modal_visible(&self) -> bool {
        self.modal_progress > SETTLE_EPSILON
    }

    /// Returns the cubic ease-out modal progress (`0.0..=1.0`).
    pub fn modal_eased(&self) -> f32 {
        ease_out_cubic_toward(self.modal_progress, self.modal_target)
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
        self.drawer_progress > SETTLE_EPSILON
    }

    /// Returns the cubic ease-out boot splash opacity (`0.0..=1.0`).
    pub fn boot_splash_eased(&self) -> f32 {
        ease_out_cubic_toward(self.boot_splash_alpha, self.boot_splash_target)
    }

    /// Returns the cubic ease-out drawer progress (`0.0..=1.0`).
    pub fn drawer_eased(&self) -> f32 {
        ease_out_cubic_toward(self.drawer_progress, self.drawer_target)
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
        self.stage_elapsed = None;
        self.commits_anim = self.commits_target;
        self.ahead_anim = self.ahead_target;
        self.push_glow = 0.0;
        self.shimmer_phase = 0.0;
        self.boot_splash_alpha = self.boot_splash_target;
        self.drawer_progress = self.drawer_target;
        self.drawer_content_slide = 0.0;
        self.modal_progress = self.modal_target;
        self.last_tick = None;
    }

    fn step_stage(&mut self, dt: f32) {
        let Some(elapsed) = self.stage_elapsed else {
            return;
        };
        let elapsed = elapsed + dt;
        let total = STAGE_BLOCK_SECS + STAGE_BLOCK_STAGGER_SECS * (STAGE_MAX_BLOCKS - 1) as f32;
        self.stage_elapsed = (elapsed < total).then_some(elapsed);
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

    fn step_boot_splash(&mut self, dt: f32) {
        self.boot_splash_alpha = step_toward(
            self.boot_splash_alpha,
            self.boot_splash_target,
            dt / BOOT_SPLASH_FADE_SECS,
        );
    }

    fn step_drawer(&mut self, dt: f32) {
        self.drawer_progress = step_overlay(self.drawer_progress, self.drawer_target, dt);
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
    use std::time::Duration;

    #[test]
    fn default_anim_state_is_idle() {
        let anim = AnimState::default();
        assert!(!anim.is_active());
        assert!(anim.last_tick.is_none());
    }

    #[test]
    fn stage_blocks_stagger_then_settle() {
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.start_stage_transition(Direction::Forward);
        assert!(anim.is_active());
        assert!(anim.is_stage_staggering());

        anim.tick(t0, false);
        anim.tick(t0 + Duration::from_millis(16), false);
        let first = anim.stage_block_offset_px(0);
        let second = anim.stage_block_offset_px(1);
        assert!(first > 0.0, "offset(0)={first}");
        assert!(first < second, "offset(0)={first} offset(1)={second}");
        assert!(second <= STAGE_BLOCK_SLIDE_PX, "offset(1)={second}");
        assert!(anim.stage_block_alpha(0) > 0.0 && anim.stage_block_alpha(0) < 1.0);

        for i in 2..=38 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
        }

        for block in 0..STAGE_MAX_BLOCKS + 2 {
            assert_eq!(anim.stage_block_offset_px(block), 0.0, "block {block}");
            assert_eq!(anim.stage_block_alpha(block), 1.0, "block {block}");
        }
        assert!(!anim.is_stage_staggering());
        assert!(!anim.is_active());
        assert!(anim.last_tick.is_none());
    }

    #[test]
    fn stage_blocks_backward_are_negative_then_settle() {
        let mut anim = AnimState::default();
        anim.start_stage_transition(Direction::Backward);
        assert!(anim.is_stage_staggering());
        assert!(anim.stage_block_offset_px(0) < 0.0);

        let t0 = Instant::now();
        anim.tick(t0, false);
        anim.tick(t0 + Duration::from_millis(16), false);
        let first = anim.stage_block_offset_px(0);
        let second = anim.stage_block_offset_px(1);
        assert!(second < first && first < 0.0, "offset(0)={first} offset(1)={second}");
        assert!(second >= -STAGE_BLOCK_SLIDE_PX, "offset(1)={second}");

        for i in 2..=38 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
        }

        for block in 0..STAGE_MAX_BLOCKS + 2 {
            assert_eq!(anim.stage_block_offset_px(block), 0.0, "block {block}");
            assert_eq!(anim.stage_block_alpha(block), 1.0, "block {block}");
        }
        assert!(!anim.is_stage_staggering());
        assert!(!anim.is_active());
        assert!(anim.last_tick.is_none());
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

        anim.start_stage_transition(Direction::Backward);
        assert!(!anim.is_stage_staggering());
        assert_eq!(anim.stage_block_offset_px(0), 0.0);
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
        for i in 0..=40 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
        }
        assert_eq!(anim.drawer_progress, 1.0);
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
        assert_eq!(anim.drawer_progress, 0.0);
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
        assert_eq!(anim.drawer_progress, 1.0);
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

    #[test]
    fn drawer_reversal_keeps_eased_value_continuous() {
        // Opening, then closing mid-flight.
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.set_drawer_open(true);
        for i in 0..=4 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
        }
        let before = anim.drawer_eased();
        assert!(before > 0.0 && before < 1.0, "before={before}");

        anim.set_drawer_open(false);
        assert!(
            (anim.drawer_eased() - before).abs() <= 1e-4,
            "eased jumped from {before} to {}",
            anim.drawer_eased()
        );

        let t1 = t0 + Duration::from_millis(4 * 16);
        let mut prev = anim.drawer_eased();
        for i in 1..=5 {
            anim.tick(t1 + Duration::from_millis(i * 16), false);
            let cur = anim.drawer_eased();
            assert!(cur < prev, "frame {i}: {cur} not below {prev}");
            prev = cur;
        }
    }

    #[test]
    fn drawer_reversal_reopen_keeps_eased_value_continuous() {
        // Fully open, then closing and reopening mid-flight.
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.set_drawer_open(true);
        for i in 0..=40 {
            anim.tick(t0 + Duration::from_millis(i * 16), false);
        }
        assert_eq!(anim.drawer_progress, 1.0);

        let t1 = t0 + Duration::from_secs(1);
        anim.set_drawer_open(false);
        for i in 0..=4 {
            anim.tick(t1 + Duration::from_millis(i * 16), false);
        }
        let before = anim.drawer_eased();
        assert!(before > 0.0 && before < 1.0, "before={before}");

        anim.set_drawer_open(true);
        assert!(
            (anim.drawer_eased() - before).abs() <= 1e-4,
            "eased jumped from {before} to {}",
            anim.drawer_eased()
        );

        let t2 = t1 + Duration::from_millis(4 * 16);
        let mut prev = anim.drawer_eased();
        for i in 1..=5 {
            anim.tick(t2 + Duration::from_millis(i * 16), false);
            let cur = anim.drawer_eased();
            assert!(cur > prev, "frame {i}: {cur} not above {prev}");
            prev = cur;
        }
    }

    /// Ticks every millisecond and returns how many it took to stop moving.
    fn millis_to_settle(anim: &mut AnimState, from: Instant) -> u64 {
        anim.tick(from, false);
        for ms in 1..2000 {
            anim.tick(from + Duration::from_millis(ms), false);
            if !anim.is_active() {
                return ms;
            }
        }
        panic!("never settles");
    }

    #[test]
    fn drawer_and_modal_come_in_over_250ms_and_leave_over_167ms() {
        let opens: [fn(&mut AnimState, bool); 2] =
            [AnimState::set_drawer_open, AnimState::set_modal_open];
        for set_open in opens {
            let mut anim = AnimState::default();
            let t0 = Instant::now();
            set_open(&mut anim, true);
            let into = millis_to_settle(&mut anim, t0);
            assert!((245..=252).contains(&into), "in took {into} ms");
            set_open(&mut anim, false);
            let out = millis_to_settle(&mut anim, t0 + Duration::from_secs(1));
            assert!((162..=169).contains(&out), "out took {out} ms");
        }
    }

    #[test]
    fn modal_reversal_keeps_the_eased_value_and_long_gaps_land_on_the_target() {
        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.set_modal_open(true);
        anim.tick(t0, false);
        anim.tick(t0 + Duration::from_millis(64), false);
        let before = anim.modal_eased();
        assert!(before > 0.0 && before < 1.0, "before={before}");
        anim.set_modal_open(false);
        assert!((anim.modal_eased() - before).abs() <= 1e-4);
        anim.tick(t0 + Duration::from_millis(80), false);
        let after = anim.modal_eased();
        assert!(after < before && after > 0.0, "{before} -> {after}");
        anim.set_modal_open(true);
        assert!((anim.modal_eased() - after).abs() <= 1e-4);
        anim.tick(t0 + Duration::from_secs(60), false);
        assert_eq!(anim.modal_eased(), 1.0);
        assert!(!anim.is_active());

        anim.set_reduced_motion(true);
        anim.set_modal_open(false);
        assert!(!anim.is_modal_visible() && !anim.is_active());
        anim.set_modal_open(true);
        assert_eq!(anim.modal_eased(), 1.0);
        assert!(!anim.is_active());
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
