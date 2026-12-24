//! Where the shell's panels are between the steps and Explore. Pure: nothing is drawn here.
//!
//! `stage` runs from 0, the steps, to 1, Explore. The hero panel grows until it is the map's,
//! the detail and inspector panels move away and fade, and in a narrow window the rail widens
//! to the sidebar.

use iced::{Point, Rectangle, Size, Vector};

use crate::theme::space;

pub const SIDEBAR_W: f32 = 232.0;
pub const RAIL_W: f32 = 64.0;
pub const INSPECTOR_W: f32 = 320.0;
pub const INSPECTOR_MIN_W: f32 = 300.0;
pub const RAIL_BREAKPOINT: f32 = 1280.0;
/// The inspector narrows before the center gets thinner than this.
const CENTER_MIN_W: f32 = 700.0;

/// The stage at which nothing of the steps is left to see, and what takes their place begins to
/// show; and the one at which that is there in full.
pub const STEPS_GONE: f32 = 0.35;
const MAP_IN: f32 = 0.8;
/// How far the detail and inspector panels move as they fade, px.
const AWAY: f32 = 60.0;

/// Whether the sidebar collapses to the icon rail at this window width.
pub fn sidebar_is_rail(window_width: f32) -> bool {
    window_width < RAIL_BREAKPOINT
}

/// The shell's columns at rest in a window of one size: those of the steps, and Explore's two.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Columns {
    /// Of the rail or the sidebar, whichever the steps have.
    pub side: Rectangle,
    pub center: Rectangle,
    pub inspector: Rectangle,
    /// The sidebar, which Explore shows at every width.
    pub sidebar: Rectangle,
    pub map: Rectangle,
}

impl Columns {
    pub fn new(window: Size) -> Self {
        let side_w = if sidebar_is_rail(window.width) { RAIL_W } else { SIDEBAR_W };
        let room = window.width - 2.0 * (space::WINDOW_PAD + space::COLUMN_GAP) - side_w;
        let inspector_w = if room - INSPECTOR_W < CENTER_MIN_W { INSPECTOR_MIN_W } else { INSPECTOR_W };
        let center_w = (room - inspector_w).max(0.0);
        let height = (window.height - 2.0 * space::WINDOW_PAD).max(0.0);
        let column = |x, width| Rectangle::new(Point::new(x, space::WINDOW_PAD), Size::new(width, height));

        let center_x = space::WINDOW_PAD + side_w + space::COLUMN_GAP;
        let map_x = space::WINDOW_PAD + SIDEBAR_W + space::COLUMN_GAP;
        Self {
            side: column(space::WINDOW_PAD, side_w),
            center: column(center_x, center_w),
            inspector: column(center_x + center_w + space::COLUMN_GAP, inspector_w),
            sidebar: column(space::WINDOW_PAD, SIDEBAR_W),
            map: column(map_x, (window.width - map_x - space::WINDOW_PAD).max(0.0)),
        }
    }
}

/// Where one panel is, and how much is seen of its glass and of what is on it, `0.0..=1.0`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pose {
    pub rect: Rectangle,
    pub glass: f32,
    pub content: f32,
}

/// The shell's panels at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StagePoses {
    pub side: Pose,
    /// The panel that is the hero's at 0 and the map's at 1.
    pub hero_or_map: Pose,
    pub detail: Pose,
    pub inspector: Pose,
    /// Where the hero's content is on its growing panel, at the size it has at rest.
    pub hero: Rectangle,
    /// How far the detail and inspector panels are from their places.
    pub away: f32,
    /// The growing panel shows the map; the steps are gone.
    pub shows_map: bool,
    /// The side column shows the rail and not the sidebar.
    pub shows_rail: bool,
}

/// How far `at` is from `from` to `to`, `0.0..=1.0`, easing in and out.
fn eased(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `a` at 0 and `b` at 1, to the bit, and at any stage when they are the same.
fn between(a: f32, b: f32, stage: f32) -> f32 {
    if stage < 1.0 {
        a + (b - a) * stage
    } else {
        b
    }
}

/// `rect` with its edges given, or `None` when nothing is left.
fn cut(left: f32, top: f32, right: f32, bottom: f32) -> Option<Rectangle> {
    (right > left && bottom > top)
        .then(|| Rectangle::new(Point::new(left, top), Size::new(right - left, bottom - top)))
}

/// The panels in a window of `size` whose hero is `hero_h` tall, at `stage`.
pub fn poses(size: Size, hero_h: f32, stage: f32) -> StagePoses {
    let stage = stage.clamp(0.0, 1.0);
    let Columns { side, center, inspector, map, .. } = Columns::new(size);
    let shows_map = stage >= STEPS_GONE;
    let shows_rail = sidebar_is_rail(size.width) && !shows_map;
    let leaving = 1.0 - eased(0.0, STEPS_GONE, stage);
    let arriving = eased(STEPS_GONE, MAP_IN, stage);
    let swapped = if shows_map { arriving } else { leaving };
    let away = AWAY * (stage / STEPS_GONE).min(1.0);

    let left = between(center.x, map.x, stage);
    let right = between(center.x + center.width, map.x + map.width, stage);
    let grown = Rectangle {
        x: left,
        width: right - left,
        height: between(hero_h, map.height, stage),
        ..map
    };
    let below = hero_h + space::COLUMN_GAP;
    let detail = Rectangle {
        y: center.y + below,
        height: (center.height - below).max(0.0),
        ..center
    };
    let goes = |rect: Rectangle, by: Vector| Pose { rect: rect + by, glass: leaving, content: leaving };
    StagePoses {
        side: Pose {
            rect: Rectangle { width: between(side.width, SIDEBAR_W, stage), ..side },
            glass: 1.0,
            content: if sidebar_is_rail(size.width) { swapped } else { 1.0 },
        },
        hero_or_map: Pose { rect: grown, glass: 1.0, content: swapped },
        detail: goes(detail, Vector::new(0.0, away)),
        inspector: goes(inspector, Vector::new(away, 0.0)),
        hero: Rectangle { width: center.width, height: hero_h, ..grown },
        away,
        shows_map,
        shows_rail,
    }
}

impl StagePoses {
    /// The glass panels and how much of each is seen. Later ones lie on top, so the one that
    /// grows over the others is the last.
    pub fn panels(&self) -> impl Iterator<Item = (Rectangle, f32)> {
        [self.detail, self.inspector, self.side, self.hero_or_map]
            .into_iter()
            .filter(|pose| pose.glass > 0.0 && pose.rect.width > 0.0 && pose.rect.height > 0.0)
            .map(|pose| (pose.rect, pose.glass))
    }

    /// The part of the detail panel below the growing one. In a narrow window it leaves out two
    /// strips a few px wide, beside the growing panel and below the side column.
    pub fn detail_seen(&self) -> Option<Rectangle> {
        let Rectangle { x, y, width, height } = self.detail.rect;
        let (side, over) = (self.side.rect, self.hero_or_map.rect);
        cut(x.max(side.x + side.width), y.max(over.y + over.height), x + width, y + height)
    }

    /// The parts of the inspector panel no other panel lies over: beside the growing one, and
    /// below it.
    pub fn inspector_seen(&self) -> [Option<Rectangle>; 2] {
        let Rectangle { x, y, width, height } = self.inspector.rect;
        let over = self.hero_or_map.rect;
        let (right, bottom) = (x + width, y + height);
        let beside = x.max(over.x + over.width);
        [
            cut(beside, y, right, bottom),
            cut(x, y.max(over.y + over.height), beside.min(right), bottom),
        ]
    }
}

#[cfg(test)]
mod tests {
    use iced::{Color, Point, Rectangle, Size};

    use super::*;
    use crate::glass::{contrast_ratio, relative_luminance};
    use crate::motion::{Progress, GROW_STIFFNESS};
    use crate::theme::role;
    use crate::views::glass_scene::MAX_BODY_LUMINANCE;

    const HERO_H: f32 = 330.0;
    const WINDOWS: [Size; 5] = [
        Size::new(1024.0, 700.0),
        Size::new(1279.0, 800.0),
        Size::new(1280.0, 800.0),
        Size::new(1360.0, 860.0),
        Size::new(1900.0, 980.0),
    ];

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        Rectangle::new(Point::new(x, y), Size::new(width, height))
    }

    #[test]
    fn rail_below_1280() {
        assert!(sidebar_is_rail(1279.0));
        assert!(!sidebar_is_rail(1280.0));
    }

    #[test]
    fn poses_at_0_and_1_equal_the_old_columns() {
        // Side, center and inspector as they were at each width.
        let old = [
            (64.0, 612.0, 300.0),
            (64.0, 847.0, 320.0),
            (232.0, 700.0, 300.0),
            (232.0, 760.0, 320.0),
            (232.0, 1300.0, 320.0),
        ];
        for (size, (side, center, inspector)) in WINDOWS.into_iter().zip(old) {
            let h = size.height - 24.0;
            let steps = poses(size, HERO_H, 0.0);
            let left = 12.0 + side + 12.0;
            assert_eq!(steps.side.rect, rect(12.0, 12.0, side, h), "{size:?}");
            assert_eq!(steps.hero_or_map.rect, rect(left, 12.0, center, HERO_H), "{size:?}");
            let detail = rect(left, 12.0 + HERO_H + 12.0, center, h - HERO_H - 12.0);
            assert_eq!(steps.detail.rect, detail, "{size:?}");
            assert_eq!(steps.inspector.rect, rect(left + center + 12.0, 12.0, inspector, h), "{size:?}");
            assert_eq!(steps.inspector.rect.x + inspector, size.width - 12.0, "{size:?}");
            for pose in [steps.side, steps.hero_or_map, steps.detail, steps.inspector] {
                assert_eq!((pose.glass, pose.content), (1.0, 1.0), "{size:?}");
            }
            assert_eq!((steps.shows_map, steps.shows_rail), (false, size.width < 1280.0));
            assert_eq!(steps.hero, steps.hero_or_map.rect);

            let explore = poses(size, HERO_H, 1.0);
            assert_eq!(explore.side.rect, rect(12.0, 12.0, 232.0, h), "{size:?}");
            assert_eq!(explore.hero_or_map.rect, rect(256.0, 12.0, size.width - 268.0, h), "{size:?}");
            for pose in [explore.side, explore.hero_or_map] {
                assert_eq!((pose.glass, pose.content), (1.0, 1.0), "{size:?}");
            }
            for pose in [explore.detail, explore.inspector] {
                assert_eq!((pose.glass, pose.content), (0.0, 0.0), "{size:?}");
            }
            assert_eq!((explore.shows_map, explore.shows_rail), (true, false));
            assert_eq!(explore.panels().count(), 2);
        }
    }

    /// Left, top, right and bottom.
    fn edges(rect: Rectangle) -> [f32; 4] {
        [rect.x, rect.y, rect.x + rect.width, rect.y + rect.height]
    }

    /// The stage at every frame at 60 Hz on the way from `from` to `to`.
    fn way(from: f32, to: f32) -> Vec<f32> {
        let mut progress = Progress::new(from, GROW_STIFFNESS);
        progress.aim(to);
        let mut stages = vec![progress.value()];
        while !progress.is_settled() {
            progress.step(1.0 / 60.0);
            stages.push(progress.value());
            assert!(stages.len() < 120, "never gets there");
        }
        stages
    }

    #[test]
    fn the_hero_grows_without_a_step() {
        for size in WINDOWS {
            for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
                let grows = to > from;
                let grown = |&stage: &f32| edges(poses(size, HERO_H, stage).hero_or_map.rect);
                let rects: Vec<_> = way(from, to).iter().map(grown).collect();
                for pair in rects.windows(2) {
                    for (edge, (a, b)) in pair[0].into_iter().zip(pair[1]).enumerate() {
                        // The left edge makes room for the sidebar, the others grow outwards.
                        assert!(if grows { b >= a } else { b <= a }, "{size:?} edge {edge}: {a} -> {b}");
                        assert!((b - a).abs() <= 60.0, "{size:?} edge {edge}: {a} -> {b}");
                    }
                }
                assert_eq!(rects[0][1], 12.0, "the top stays");
            }
        }
    }

    #[test]
    fn turned_round_mid_way_no_edge_jumps() {
        for size in WINDOWS {
            for turn_after in [2, 6, 12, 25] {
                let mut progress = Progress::new(0.0, GROW_STIFFNESS);
                progress.aim(1.0);
                let mut before = poses(size, HERO_H, 0.0);
                for frame in 0..90 {
                    if frame == turn_after {
                        progress.aim(0.0);
                        assert_eq!(poses(size, HERO_H, progress.value()), before, "turning moves nothing");
                    }
                    progress.step(1.0 / 60.0);
                    let now = poses(size, HERO_H, progress.value());
                    for (a, b) in [
                        (before.side, now.side),
                        (before.hero_or_map, now.hero_or_map),
                        (before.detail, now.detail),
                        (before.inspector, now.inspector),
                    ] {
                        for (a, b) in edges(a.rect).into_iter().zip(edges(b.rect)) {
                            assert!((a - b).abs() <= 60.0, "{size:?} turned after {turn_after}: {a} -> {b}");
                        }
                        assert!((a.glass - b.glass).abs() < 0.35, "{} -> {}", a.glass, b.glass);
                    }
                    before = now;
                }
                assert_eq!(before, poses(size, HERO_H, 0.0), "back in place, nothing left half faded");
            }
        }
    }

    #[test]
    fn what_leaves_is_gone_at_035_after_at_most_60_px_and_the_map_is_in_at_08() {
        for size in WINDOWS {
            let rest = poses(size, HERO_H, 0.0);
            let mut last = rest;
            for i in 0..=100 {
                let s = i as f32 / 100.0;
                let now = poses(size, HERO_H, s);
                let down = now.detail.rect.y - rest.detail.rect.y;
                let right = now.inspector.rect.x - rest.inspector.rect.x;
                assert!((0.0..=60.0).contains(&down) && (0.0..=60.0).contains(&right), "{s}: {down} {right}");
                // Only their place moves: a list shapes its rows again at another width.
                assert_eq!(now.detail.rect.size(), rest.detail.rect.size(), "{s}");
                assert_eq!(now.inspector.rect.size(), rest.inspector.rect.size(), "{s}");
                assert_eq!(now.hero.size(), rest.hero.size(), "{s}");
                assert_eq!(now.hero.position(), now.hero_or_map.rect.position(), "{s}");
                let (detail, inspector) = (now.detail, now.inspector);
                let leaving = [detail.glass, detail.content, inspector.glass, inspector.content];
                assert_eq!(leaving, [now.detail.glass; 4], "{s}: together");
                assert_eq!(now.shows_map, s >= STEPS_GONE, "{s}");
                assert_eq!(now.hero_or_map.glass, 1.0);
                if s >= STEPS_GONE {
                    assert_eq!(leaving, [0.0; 4], "{s}");
                } else {
                    assert_eq!(now.hero_or_map.content, now.detail.content, "{s}");
                    assert!(now.detail.content <= last.detail.content && now.detail.content > 0.0, "{s}");
                }
                if s >= 0.8 {
                    assert_eq!(now.hero_or_map.content, 1.0, "{s}");
                }
                last = now;
            }
            let between = poses(size, HERO_H, STEPS_GONE);
            assert_eq!(between.hero_or_map.content, 0.0, "one is gone before the other comes");
        }
    }

    /// Text that fades is under its contrast floor for a while: at most 250 ms in one fade that
    /// is not turned round.
    #[test]
    fn no_text_is_under_its_contrast_floor_for_longer_than_250_ms() {
        const FRAME: f32 = 0.001;
        // The brightest glass there is.
        let grey = |v: f32| Color::from_rgb(v, v, v);
        let mut brightest = 0.0;
        while relative_luminance(grey(brightest)) < MAX_BODY_LUMINANCE {
            brightest += 0.0005;
        }
        let glass = grey(brightest);
        // The dimmest text is that of an empty field, which has the floor of large text.
        let texts = [(role::LABEL, 4.5), (role::SECONDARY_LABEL, 4.5), (role::TERTIARY_LABEL, 3.0)];
        let mut longest: f32 = 0.0;
        for (text, floor) in texts {
            let under = |opacity: f32| {
                contrast_ratio(Color { a: text.a * opacity, ..text }, glass) < floor
            };
            assert!(!under(1.0), "{text:?} is readable at rest");
            for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
                let mut progress = Progress::new(from, GROW_STIFFNESS);
                progress.aim(to);
                // Of the steps and of the map.
                let mut times = [0.0; 2];
                for _ in 0..3000 {
                    progress.step(FRAME);
                    let now = poses(WINDOWS[3], HERO_H, progress.value());
                    let seen = now.hero_or_map.content;
                    if seen > 0.0 && under(seen) {
                        times[usize::from(now.shows_map)] += FRAME;
                    }
                }
                assert!(progress.is_settled());
                longest = times.into_iter().fold(longest, f32::max);
            }
        }
        assert!(longest <= 0.25, "{longest} s");
        assert!(longest > 0.1, "{longest} s: the fades were not measured");
    }

    #[test]
    fn a_narrow_side_column_widens_and_swaps_rail_and_sidebar_through_a_fade() {
        let wide = poses(WINDOWS[3], HERO_H, 0.4);
        assert_eq!((wide.side.rect.width, wide.side.content, wide.shows_rail), (232.0, 1.0, false));

        let narrow = |s| poses(WINDOWS[0], HERO_H, s);
        assert!(narrow(0.2).shows_rail && !narrow(0.4).shows_rail);
        assert!(narrow(0.2).side.content < 1.0 && narrow(0.2).side.content > 0.0);
        assert_eq!(narrow(STEPS_GONE).side.content, 0.0);
        assert_eq!(narrow(0.8).side.content, 1.0);
        for s in [0.0, 0.3, 0.6, 1.0] {
            let now = narrow(s);
            assert!((now.side.rect.width - (64.0 + 168.0 * s)).abs() < 0.01);
            let gap = now.hero_or_map.rect.x - (now.side.rect.x + now.side.rect.width);
            assert!((gap - 12.0).abs() < 0.01, "the gap stays: {gap}");
        }
    }

    #[test]
    fn the_growing_panel_is_the_last_and_so_on_top() {
        for size in WINDOWS {
            for s in [0.0, 0.1, 0.3, 0.6, 1.0] {
                let now = poses(size, HERO_H, s);
                let panels: Vec<_> = now.panels().collect();
                assert!(panels.len() <= 4, "{s}: {panels:?}");
                assert_eq!(panels.last(), Some(&(now.hero_or_map.rect, 1.0)), "{s}");
            }
        }
    }

    /// What is seen of the fading panels is all that no other panel covers, each spot once.
    #[test]
    fn what_other_panels_cover_is_not_seen() {
        for size in WINDOWS {
            for s in [0.0, 0.05, 0.1, 0.2, 0.3, 0.34] {
                let now = poses(size, HERO_H, s);
                let inspector: Vec<_> = now.inspector_seen().into_iter().flatten().collect();
                for x in (0..size.width as u32).step_by(7) {
                    for y in (0..size.height as u32).step_by(7) {
                        // Off the whole pixels edges may fall on.
                        let at = Point::new(x as f32 + 0.37, y as f32 + 0.41);
                        let under = now.hero_or_map.rect.contains(at) || now.side.rect.contains(at);
                        let wanted = now.inspector.rect.contains(at) && !under;
                        let times = inspector.iter().filter(|part| part.contains(at)).count();
                        assert_eq!(times, usize::from(wanted), "{size:?} {s} inspector at {at:?}");
                        let wanted = now.detail.rect.contains(at) && !under;
                        let seen = now.detail_seen().is_some_and(|part| part.contains(at));
                        assert!(wanted || !seen, "{size:?} {s} detail at {at:?}");
                        if at.x > now.hero_or_map.rect.x {
                            assert_eq!(seen, wanted, "{size:?} {s} detail at {at:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn odd_windows_and_stages_give_finite_places() {
        for size in [Size::ZERO, Size::new(5.0, 5.0), Size::new(300.0, 100.0)] {
            for s in [-1.0, 0.0, 0.5, 2.0] {
                let now = poses(size, HERO_H, s);
                for (panel, _) in now.panels() {
                    assert!(panel.width > 0.0 && panel.height > 0.0 && panel.x.is_finite(), "{panel:?}");
                }
            }
        }
    }
}
