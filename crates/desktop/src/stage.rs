//! The hand-over from one step to the next: the old blocks leave and fade, then the new ones
//! come from the side of the new step. Pure: time is passed in, nothing is drawn.

use git_canvas_core::workflow::StepId;

use crate::anim::ease_out_quint;
use crate::motion::{
    arrival_secs, arrived, ARRIVE_MAX, ARRIVE_STEP_SECS, ARRIVE_X, ARRIVE_Y, GLIDE_STIFFNESS,
};

/// Seconds the old content takes to leave.
pub const LEAVE_SECS: f32 = 0.08;
/// Seconds an arriving block takes to fade in.
const FADE_IN_SECS: f32 = 0.2;
/// Share of the height between the click and a block by which the block starts off its place.
const FROM_ROW: f32 = 0.1;
/// The software renderer's slide: its way, the time of one block and the wait between blocks.
const SLIDE_PX: f32 = 16.0;
const SLIDE_SECS: f32 = 0.24;
const SLIDE_STEP_SECS: f32 = 0.036;

/// The vertical way of an arriving block, in pixels only once the block knows where it lies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rise {
    /// Window `y` of the click that changed the step.
    from_y: Option<f32>,
    /// Share of the way still to go.
    left: f32,
}

impl Rise {
    pub const NONE: Self = Self { from_y: None, left: 0.0 };

    /// The offset of a block whose layout puts it at window `block_y`.
    pub fn at(self, block_y: f32) -> f32 {
        self.from_y.map_or(0.0, |from_y| {
            ((from_y - block_y) * FROM_ROW).clamp(-ARRIVE_Y, ARRIVE_Y) * self.left
        })
    }
}

/// Where one block of the step is drawn, from its place, and how much of it is seen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockPose {
    pub x: f32,
    pub y: Rise,
    pub opacity: f32,
}

impl BlockPose {
    pub const REST: Self = Self { x: 0.0, y: Rise::NONE, opacity: 1.0 };
}

/// One step change under way.
#[derive(Debug, Clone, PartialEq)]
pub struct StageChange {
    from: StepId,
    /// `+1.0` when the new step is further on: its blocks come from the right.
    sign: f32,
    from_y: Option<f32>,
    /// Where each block of the old content was when this change began.
    old: [BlockPose; ARRIVE_MAX],
    elapsed: f32,
    /// The software renderer's slide, with nothing leaving.
    slides: bool,
}

impl StageChange {
    /// Away from `from`, at rest, towards the side `sign` says, after a click at window height
    /// `from_y`.
    pub fn new(from: StepId, sign: f32, from_y: Option<f32>) -> Self {
        Self {
            from,
            sign,
            from_y,
            old: [BlockPose::REST; ARRIVE_MAX],
            elapsed: 0.0,
            slides: false,
        }
    }

    /// The software renderer's change: the new blocks slide, nothing leaves.
    pub fn slide(from: StepId, sign: f32) -> Self {
        Self { slides: true, ..Self::new(from, sign, None) }
    }

    /// Takes over from a change under way: the old blocks leave from where they are seen.
    pub fn after(mut self, previous: &Self) -> Self {
        self.old = std::array::from_fn(|index| previous.block(index));
        self
    }

    /// Nothing of the old content is on screen: the new one arrives at once.
    pub fn skip_leave(&mut self) {
        if self.leaving() {
            self.elapsed = LEAVE_SECS;
        }
    }

    pub fn leaving(&self) -> bool {
        !self.slides && self.elapsed < LEAVE_SECS
    }

    /// The step whose content is on screen while `target` is the selected one.
    pub fn shown(&self, target: StepId) -> StepId {
        if self.leaving() {
            self.from
        } else {
            target
        }
    }

    pub fn block(&self, index: usize) -> BlockPose {
        let slot = index.min(ARRIVE_MAX - 1);
        if self.slides {
            let since = self.elapsed - SLIDE_STEP_SECS * slot as f32;
            BlockPose {
                x: self.sign * SLIDE_PX * (1.0 - ease_out_quint(since / SLIDE_SECS)),
                y: Rise::NONE,
                // A block still waiting takes clicks, so it is seen.
                opacity: 1.0,
            }
        } else if self.leaving() {
            let gone = self.elapsed / LEAVE_SECS;
            let old = self.old[slot];
            BlockPose {
                x: (old.x - self.sign * ARRIVE_X * gone).clamp(-ARRIVE_X, ARRIVE_X),
                y: old.y,
                opacity: old.opacity * (1.0 - gone),
            }
        } else {
            let since = self.elapsed - LEAVE_SECS;
            let left = 1.0 - arrived(since, slot, GLIDE_STIFFNESS);
            BlockPose {
                x: self.sign * ARRIVE_X * left,
                y: Rise { from_y: self.from_y, left },
                opacity: ((since - ARRIVE_STEP_SECS * slot as f32) / FADE_IN_SECS).clamp(0.0, 1.0),
            }
        }
    }

    /// Advances by `dt` seconds; `false` when the change is over.
    pub fn step(&mut self, dt: f32) -> bool {
        self.elapsed += dt;
        let total = if self.slides {
            SLIDE_SECS + SLIDE_STEP_SECS * (ARRIVE_MAX - 1) as f32
        } else {
            LEAVE_SECS + arrival_secs(GLIDE_STIFFNESS)
        };
        self.elapsed < total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{arrival_secs, arrived, ARRIVE_MAX, ARRIVE_X, GLIDE_STIFFNESS};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn forward(from_y: Option<f32>) -> StageChange {
        StageChange::new(StepId::Sync, 1.0, from_y)
    }

    #[test]
    fn old_content_leaves_then_new_arrives() {
        let mut change = forward(None);
        assert_eq!(change.shown(StepId::Repo), StepId::Sync);
        assert_eq!(change.block(0), BlockPose::REST);

        assert!(change.step(0.04));
        assert_eq!(change.shown(StepId::Repo), StepId::Sync);
        for index in [0, 3, 11] {
            let pose = change.block(index);
            assert!(close(pose.x, -12.0) && close(pose.opacity, 0.5), "{index}: {pose:?}");
        }

        assert!(change.step(LEAVE_SECS - 0.04));
        assert_eq!(change.shown(StepId::Repo), StepId::Repo);
        assert_eq!((change.block(0).x, change.block(0).opacity), (ARRIVE_X, 0.0));

        assert!(change.step(0.1));
        let (first, second) = (change.block(0), change.block(1));
        assert!(close(first.x, ARRIVE_X * (1.0 - arrived(0.1, 0, GLIDE_STIFFNESS))), "{first:?}");
        assert!(close(second.x, ARRIVE_X * (1.0 - arrived(0.1, 1, GLIDE_STIFFNESS))), "{second:?}");
        assert!(close(first.opacity, 0.5) && second.opacity < first.opacity, "{second:?}");
        assert_eq!(change.block(ARRIVE_MAX), change.block(ARRIVE_MAX - 1));

        assert!(change.step(0.1));
        assert!(close(change.block(0).opacity, 1.0), "in within 200 ms");

        assert!(change.step(arrival_secs(GLIDE_STIFFNESS) - 0.2 - 0.01));
        assert!(!change.step(0.02), "over once the last block is in place");
        for index in 0..ARRIVE_MAX {
            let pose = change.block(index);
            assert!(pose.x.abs() < 0.02 && pose.opacity == 1.0, "{index}: {pose:?}");
        }
    }

    #[test]
    fn blocks_come_from_the_side_of_the_new_step() {
        for sign in [1.0, -1.0] {
            let mut change = StageChange::new(StepId::Paint, sign, None);
            let mut seen_leaving = 0.0_f32;
            while change.shown(StepId::Push) == StepId::Paint {
                let x = change.block(0).x * sign;
                assert!((-ARRIVE_X..=0.0).contains(&x), "the old leave the other way: {x}");
                seen_leaving = seen_leaving.min(x);
                assert!(change.step(0.01));
            }
            assert!(seen_leaving < -18.0, "{seen_leaving}");
            assert!(change.block(0).x * sign > 23.0, "from this side");
            while change.step(0.016) {
                let x = change.block(0).x * sign;
                assert!((0.0..=ARRIVE_X).contains(&x), "{x}");
            }
        }
    }

    #[test]
    fn the_clicked_row_sets_the_height_they_come_from() {
        let mut change = forward(Some(300.0));
        assert!(change.step(0.04));
        assert_eq!(change.block(0).y.at(100.0), 0.0, "the old content does not rise");

        assert!(change.step(LEAVE_SECS - 0.04));
        let rise = change.block(0).y;
        assert!(close(rise.at(250.0), 5.0), "{}", rise.at(250.0));
        assert!(close(rise.at(350.0), -5.0), "{}", rise.at(350.0));
        assert_eq!((rise.at(0.0), rise.at(900.0)), (18.0, -18.0), "never further");

        assert!(change.step(0.1));
        let left = 1.0 - arrived(0.1, 0, GLIDE_STIFFNESS);
        assert!(close(change.block(0).y.at(250.0), 5.0 * left));

        let mut unclicked = forward(None);
        assert!(unclicked.step(LEAVE_SECS));
        assert_eq!(unclicked.block(0).y.at(250.0), 0.0);
    }

    /// A block not yet on its way still takes clicks, so it must be there to see.
    #[test]
    fn the_software_slide_hides_nothing() {
        let mut change = StageChange::slide(StepId::Sync, 1.0);
        for _ in 0..100 {
            for index in 0..ARRIVE_MAX {
                assert_eq!(change.block(index).opacity, 1.0, "{index}");
            }
            if !change.step(0.016) {
                return;
            }
        }
        panic!("the slide never ended");
    }

    #[test]
    fn a_change_mid_way_starts_from_what_is_seen() {
        let mut first = forward(Some(300.0));
        assert!(first.step(LEAVE_SECS + 0.1));
        let seen: Vec<_> = (0..ARRIVE_MAX).map(|i| first.block(i)).collect();
        assert!(seen[0].x > 0.0 && seen[0].opacity < 1.0, "{:?}", seen[0]);

        let mut second = StageChange::new(StepId::Repo, -1.0, None).after(&first);
        for (index, pose) in seen.iter().enumerate() {
            assert_eq!(second.block(index), *pose, "{index}");
        }
        assert_eq!(second.shown(StepId::Sync), StepId::Repo);

        assert!(second.step(0.04));
        for (index, pose) in seen.iter().enumerate() {
            let now = second.block(index);
            assert!(close(now.opacity, pose.opacity * 0.5), "{index}: {now:?}");
            assert_eq!(now.y, pose.y, "{index}: the height stays");
            assert!(close(now.x, (pose.x + 12.0).min(ARRIVE_X)), "{index}: {pose:?} -> {now:?}");
        }
    }
}
