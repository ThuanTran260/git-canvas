//! The painted square that flies to the draft badge: the squares in the air, the layer that
//! draws them and the place the badge keeps for them.

use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{mouse, renderer, Clipboard, Renderer as _, Shell};
use iced::widget::{container, text};
use iced::{
    window, Background, Border, Color, Element, Event, Length, Point, Rectangle, Renderer, Size,
    Theme, Transformation,
};

use crate::glass;
use crate::motion::{self, Place, FLIGHT_STIFFNESS};
use crate::theme::{self, radii};

/// Most squares in the air at once.
pub const MAX_FLIGHTS: usize = 4;
/// While dragging, a square starts no sooner than this after the one before it.
pub const DRAG_GAP: Duration = Duration::from_millis(300);

/// What is left of a square's size and opacity as it lands.
const SIZE_AT_END: f32 = 0.5;
const ALPHA_AT_END: f32 = 0.2;
/// A square with no more than this share of its way left has landed.
const LANDED: f32 = 0.0005;
/// The size the draft badge grows from.
const GROW_FROM: f32 = 0.94;

#[derive(Debug, Clone, Copy)]
struct Flight {
    from: Rectangle,
    to: Point,
    color: Color,
    born: Instant,
    /// Share of the way behind it.
    way: f32,
}

/// The squares in the air.
#[derive(Debug, Default)]
pub struct Flights {
    live: Vec<Flight>,
    /// When the last one started.
    launched: Option<Instant>,
}

impl Flights {
    /// Sends a square of `color` from the cell at `from` to the badge at `to`; false when
    /// `MAX_FLIGHTS` are in the air, or a `drag` comes within `DRAG_GAP` of the last one.
    pub fn launch(
        &mut self,
        now: Instant,
        from: Rectangle,
        to: Rectangle,
        color: Color,
        drag: bool,
    ) -> bool {
        let too_soon = drag
            && self
                .launched
                .is_some_and(|last| now.saturating_duration_since(last) < DRAG_GAP);
        if too_soon || self.live.len() >= MAX_FLIGHTS {
            return false;
        }
        self.launched = Some(now);
        self.live.push(Flight { from, to: to.center(), color, born: now, way: 0.0 });
        true
    }

    /// Moves every square to where it is at `now`; how many landed.
    pub fn step(&mut self, now: Instant) -> usize {
        let before = self.live.len();
        self.live.retain_mut(|flight| {
            let secs = now.saturating_duration_since(flight.born).as_secs_f32();
            flight.way = motion::arrived(secs, 0, FLIGHT_STIFFNESS);
            1.0 - flight.way > LANDED
        });
        before - self.live.len()
    }

    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    pub fn clear(&mut self) {
        self.live.clear();
        self.launched = None;
    }

    /// The squares as they are drawn now, oldest first.
    pub fn squares(&self) -> impl Iterator<Item = (Rectangle, Color)> + '_ {
        self.live.iter().map(|flight| {
            let scale = 1.0 - (1.0 - SIZE_AT_END) * flight.way;
            let size = Size::new(flight.from.width * scale, flight.from.height * scale);
            let start = flight.from.center();
            let centre = start + (flight.to - start) * flight.way;
            let corner = Point::new(centre.x - size.width / 2.0, centre.y - size.height / 2.0);
            let color = flight.color.scale_alpha(1.0 - (1.0 - ALPHA_AT_END) * flight.way);
            (Rectangle::new(corner, size), color)
        })
    }
}

/// The squares over everything under it. It takes no input.
pub fn flight_layer<'a, M: 'a>(flights: &'a Flights) -> Element<'a, M> {
    Element::new(Layer(flights))
}

struct Layer<'a>(&'a Flights);

impl<M> Widget<M, Theme, Renderer> for Layer<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        for (bounds, color) in self.0.squares() {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: Border { radius: radii::CELL.into(), ..Border::default() },
                    // Snapped to whole pixels it would jitter as it slows down.
                    snap: false,
                    ..renderer::Quad::default()
                },
                Background::Color(color),
            );
        }
    }
}

/// A counter pill beside the legend, `shown` of the way there.
pub fn pill<'a, M: 'a>(label: String, accent: Color, shown: f32) -> Element<'a, M> {
    container(
        text(label)
            .font(theme::UI_FONT_MEDIUM)
            .size(11)
            .color(glass::readable_accent_text(accent).scale_alpha(shown)),
    )
    .padding([2, 8])
    .style(move |theme| {
        let mut style = glass::pill_style(accent)(theme);
        style.background = style.background.map(|fill| fill.scale_alpha(shown));
        style.border.color = style.border.color.scale_alpha(shown);
        style
    })
    .into()
}

/// The draft badge's place in its row. It is there while the badge is not, so that the first
/// square has somewhere to go: with no badge it takes no width. `gap` is the room to what
/// follows, taken with the badge. `shown` is how far the badge is there, `there` whether it
/// is meant to be. `badge` draws it with a given share of its opacity.
pub fn badge_slot<'a, M: 'a>(
    badge: impl Fn(f32) -> Element<'a, M>,
    shown: f32,
    there: bool,
    gap: f32,
) -> Element<'a, M> {
    // Which of the two is used is known only with the renderer, at layout.
    Element::new(Slot { faces: [badge(shown), badge(1.0)], shown, there, gap })
}

struct Slot<'a, M> {
    /// The badge as far as it is there, and the badge all there for a renderer that is still.
    faces: [Element<'a, M>; 2],
    shown: f32,
    there: bool,
    gap: f32,
}

/// The size the badge has when it is there, known also while it is not.
#[derive(Default)]
struct Measured(Size);

/// Whether `renderer` shows a badge's end state at once: it draws on the CPU.
fn still(renderer: &Renderer) -> bool {
    matches!(renderer, Renderer::Secondary(_)) && !moving_in_software()
}

#[cfg(not(test))]
fn moving_in_software() -> bool {
    false
}

#[cfg(test)]
fn moving_in_software() -> bool {
    MOVING_IN_SOFTWARE.with(std::cell::Cell::get)
}

/// Which of a slot's two badges `renderer` uses.
fn face(renderer: &Renderer) -> usize {
    usize::from(still(renderer))
}

impl<M> Slot<'_, M> {
    fn shown(&self, renderer: &Renderer) -> f32 {
        if !still(renderer) {
            self.shown
        } else if self.there {
            1.0
        } else {
            0.0
        }
    }

    /// The badge is on screen, or about to be.
    fn occupied(&self, renderer: &Renderer) -> bool {
        self.there || self.shown(renderer) > 0.0
    }
}

impl<M> Widget<M, Theme, Renderer> for Slot<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Measured>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Measured::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.faces.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.faces);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let face = face(renderer);
        let badge = self.faces[face]
            .as_widget_mut()
            .layout(&mut tree.children[face], renderer, &limits.loose());
        let size = badge.size();
        tree.state.downcast_mut::<Measured>().0 = size;
        // Its height stays either way, so that the row centres it where the badge will be.
        if self.occupied(renderer) {
            layout::Node::with_children(Size::new(size.width + self.gap, size.height), vec![badge])
        } else {
            layout::Node::new(Size::new(0.0, size.height))
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(badge) = layout.children().next() {
            let face = face(renderer);
            self.faces[face]
                .as_widget_mut()
                .operate(&mut tree.children[face], badge, renderer, operation);
        }
    }

    /// The place is told here, on each redraw, and not in `draw`: a row draws nothing of no
    /// width, and the badge that is not there has none.
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        _shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        if !matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            return;
        }
        // Where no square is to fly, none is told where to.
        if still(renderer) {
            return;
        }
        let at = motion::window_point(layout.position());
        let size = tree.state.downcast_ref::<Measured>().0;
        motion::note_place(Place::DraftBadge, Rectangle::new(at, size));
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(badge) = layout.children().next() else {
            return;
        };
        let bounds = badge.bounds();
        let shown = self.shown(renderer);
        if shown <= 0.0 {
            return;
        }
        let face = face(renderer);
        let draw = |renderer: &mut Renderer| {
            self.faces[face].as_widget().draw(
                &tree.children[face],
                renderer,
                theme,
                style,
                badge,
                cursor,
                viewport,
            );
        };
        if shown >= 1.0 {
            draw(renderer);
        } else {
            let scale = 1.0 - (1.0 - GROW_FROM) * (1.0 - shown);
            let centre = bounds.center();
            renderer.with_transformation(
                Transformation::translate(centre.x, centre.y)
                    * Transformation::scale(scale)
                    * Transformation::translate(-centre.x, -centre.y),
                draw,
            );
        }
    }
}

#[cfg(test)]
thread_local! {
    static MOVING_IN_SOFTWARE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests draw with tiny-skia: this lets a badge slot act there as it does on the GPU.
#[cfg(test)]
fn set_moving_in_software(moving: bool) {
    MOVING_IN_SOFTWARE.with(|flag| flag.set(moving));
}

#[cfg(test)]
mod tests {
    use iced::widget::{button, container, row, text, Stack};
    use iced::{Length, Point, Size};

    use super::*;
    use crate::app::tests::{
        sample_repo_status_for_app, settled_boot_app, synced_ready_app, tick_frames,
    };
    use crate::app::{App, Message};
    use crate::cell_fx::PaintOrigin;
    use crate::explore;
    use crate::motion::{self, Place};
    use crate::theme::role;
    use crate::views::guide_zone::{overlay_harness, DrawerTab};
    use crate::widgets::test_rig::{distance, Rig};

    const CELL: Rectangle = Rectangle { x: 400.0, y: 200.0, width: 12.0, height: 12.0 };
    const BADGE: Rectangle = Rectangle { x: 300.0, y: 340.0, width: 96.0, height: 18.0 };
    const GREEN: Color = Color::from_rgb(0.0, 1.0, 0.0);

    /// `message` as the heatmap would send it from `CELL`, with the badge drawn at `BADGE`.
    fn act(app: &mut App, message: Message) {
        motion::note_place(Place::DraftBadge, BADGE);
        motion::note_place(Place::PaintedCell, CELL);
        motion::note_action(CELL.center());
        let _ = app.update(message);
    }

    fn paint(app: &mut App, date: &str, origin: PaintOrigin) {
        act(app, Message::HeatmapPaint(date.to_string(), origin));
    }

    fn editable(app: &App, count: usize) -> Vec<String> {
        let dates: Vec<String> = app
            .heatmap_grid
            .weeks
            .iter()
            .flatten()
            .filter(|cell| cell.in_range && !cell.locked && !cell.is_future)
            .take(count)
            .map(|cell| cell.date.clone())
            .collect();
        assert_eq!(dates.len(), count);
        dates
    }

    /// A settled app on the Paint step with a brush of `brush`.
    fn painting(brush: u32) -> App {
        let mut app = settled_boot_app();
        let _ = app.update(Message::SelectStep(git_canvas_core::workflow::StepId::Paint));
        let _ = app.update(Message::SetBrushCount(brush));
        tick_frames(&mut app, 100);
        assert!(!app.needs_animation_frames());
        app
    }

    fn in_air(app: &App) -> usize {
        app.flights.squares().count()
    }

    /// The number the badge shows, and how far it is there.
    fn badge(app: &App) -> (u32, f32) {
        (app.anim.draft_display(), app.anim.draft_badge.value())
    }

    #[test]
    fn a_click_launches_one_square() {
        let mut app = painting(5);
        let date = editable(&app, 2).remove(1);
        paint(&mut app, &date, PaintOrigin::Press);

        let level = app
            .heatmap_grid
            .weeks
            .iter()
            .flatten()
            .find(|cell| cell.date == date)
            .expect("the cell")
            .display_level;
        assert!(level > 0);
        let squares: Vec<_> = app.flights.squares().collect();
        assert_eq!(squares, vec![(CELL, role::HEAT[usize::from(level)])], "at the cell, its colour");

        // Nothing was in the person's hand: nothing flies.
        app.flights.clear();
        let other = editable(&app, 3).remove(2);
        let _ = app.update(Message::HeatmapPaint(other, PaintOrigin::Press));
        assert_eq!(in_air(&app), 0);
    }

    #[test]
    fn a_square_shrinks_to_half_and_fades_as_it_lands_on_the_badge() {
        let t0 = Instant::now();
        let ms = |ms| t0 + Duration::from_millis(ms);
        let mut flights = Flights::default();
        assert!(flights.launch(t0, CELL, BADGE, GREEN, false));

        let mut last = CELL;
        let mut alpha = 1.0;
        let mut landed_at = None;
        for at in (16..1500).step_by(16) {
            if flights.step(ms(at)) == 1 {
                landed_at = Some(at);
                break;
            }
            let (bounds, color) = flights.squares().next().expect("in the air");
            assert!(bounds.center().x <= last.center().x && bounds.center().y >= last.center().y);
            assert!(bounds.width <= last.width && color.a <= alpha);
            (last, alpha) = (bounds, color.a);
        }
        // A spring of 110 is there after about a second.
        assert!((900..1000).contains(&landed_at.expect("landed")), "{landed_at:?}");
        assert!(last.center().distance(BADGE.center()) < 1.0, "{last:?}");
        assert!((last.width - 6.0).abs() < 0.1 && (alpha - 0.2).abs() < 0.01, "{last:?} {alpha}");
        assert!(flights.is_empty());
    }

    #[test]
    fn a_drag_launches_at_most_one_in_300_ms_and_four_at_once() {
        let t0 = Instant::now();
        let ms = |ms| t0 + Duration::from_millis(ms);
        let mut flights = Flights::default();
        let drag = |flights: &mut Flights, at| flights.launch(ms(at), CELL, BADGE, GREEN, true);
        assert!(drag(&mut flights, 0));
        assert!(!drag(&mut flights, 100) && !drag(&mut flights, 299));
        assert!(drag(&mut flights, 300));
        assert!(drag(&mut flights, 600) && drag(&mut flights, 900));
        assert_eq!(flights.squares().count(), MAX_FLIGHTS);
        assert!(!drag(&mut flights, 1200), "four are in the air");
        assert!(!flights.launch(ms(1200), CELL, BADGE, GREEN, false), "for a click too");
        assert_eq!(flights.step(ms(1200)), 1);
        assert!(drag(&mut flights, 1200), "one landed, one may start");

        // The first press of a drag counts: the cells it runs over next wait their turn.
        flights.clear();
        assert!(flights.launch(ms(5000), CELL, BADGE, GREEN, false));
        assert!(!drag(&mut flights, 5100));
        assert!(flights.launch(ms(5100), CELL, BADGE, GREEN, false), "clicks are not held back");

        let mut app = painting(2);
        let started = Instant::now();
        for date in editable(&app, 20) {
            paint(&mut app, &date, PaintOrigin::Drag);
        }
        // One, unless a slow machine took longer than the gap over the twenty.
        let allowed = 1 + (started.elapsed().as_millis() / DRAG_GAP.as_millis()) as usize;
        assert!((1..=allowed).contains(&in_air(&app)), "{}", in_air(&app));
        assert_eq!(app.heatmap_grid.total_planned, 40);
    }

    #[test]
    fn erase_wheel_autofill_launch_none() {
        let mut app = synced_ready_app();
        tick_frames(&mut app, 100);
        let dates = editable(&app, 2);
        paint(&mut app, &dates[0], PaintOrigin::Keyboard);
        assert_eq!(in_air(&app), 1, "the keyboard paints too");
        app.flights.clear();

        // The same brush on the same day changes nothing.
        paint(&mut app, &dates[0], PaintOrigin::Press);
        assert_eq!(in_air(&app), 0);
        act(&mut app, Message::HeatmapAdjustCell(dates[1].clone(), 1));
        assert!(app.draft_counts.contains_key(&dates[1]));
        assert_eq!(in_air(&app), 0);
        act(&mut app, Message::HeatmapErase(dates[1].clone()));
        assert!(!app.draft_counts.contains_key(&dates[1]));
        assert_eq!(in_air(&app), 0);
        let before = app.draft_counts.clone();
        act(&mut app, Message::OpenAutoFillModal);
        act(&mut app, Message::ApplyAutoFill);
        assert_ne!(app.draft_counts, before, "Auto-fill filled the draft");
        assert_eq!(in_air(&app), 0);
    }

    #[test]
    fn the_number_counts_when_the_square_lands() {
        let mut app = painting(8);
        let date = editable(&app, 1).remove(0);
        paint(&mut app, &date, PaintOrigin::Press);

        tick_frames(&mut app, 30);
        assert_eq!(in_air(&app), 1);
        assert_eq!(badge(&app), (0, 0.0), "the badge grows in where the square lands");

        tick_frames(&mut app, 40);
        assert_eq!(in_air(&app), 0);
        let (number, there) = badge(&app);
        assert!(number < 8 && there > 0.0, "counting up: {number} {there}");

        tick_frames(&mut app, 80);
        assert_eq!(badge(&app), (8, 1.0));
    }

    #[test]
    fn the_true_total_is_right_at_once() {
        let mut app = painting(8);
        let date = editable(&app, 1).remove(0);
        paint(&mut app, &date, PaintOrigin::Press);
        assert_eq!(in_air(&app), 1);
        assert_eq!(app.heatmap_grid.total_planned, 8, "all logic reads this");
        assert_eq!(app.anim.draft.target, 0.0, "only the badge waits");
    }

    #[test]
    fn erasing_counts_down_at_once() {
        let mut app = painting(5);
        let dates = editable(&app, 2);
        paint(&mut app, &dates[0], PaintOrigin::Press);
        tick_frames(&mut app, 200);
        assert_eq!(badge(&app), (5, 1.0));

        let _ = app.update(Message::SetBrushCount(2));
        paint(&mut app, &dates[1], PaintOrigin::Press);
        assert_eq!(app.anim.draft.target, 5.0, "the new 2 are still in the air");
        act(&mut app, Message::HeatmapErase(dates[0].clone()));
        assert_eq!(in_air(&app), 1);
        assert_eq!(app.anim.draft.target, 2.0, "down to what is left, at once");

        act(&mut app, Message::HeatmapErase(dates[1].clone()));
        assert_eq!(app.anim.draft.target, 0.0);
        assert_eq!(app.anim.draft_badge.target(), 0.0, "an empty draft: the badge leaves");
        assert_eq!(in_air(&app), 0, "no square flies to a badge that is leaving");
        tick_frames(&mut app, 100);
        assert_eq!(badge(&app), (0, 0.0));
    }

    #[test]
    fn a_landing_counts_while_others_are_still_in_the_air() {
        let mut app = painting(3);
        let date = editable(&app, 1).remove(0);
        paint(&mut app, &date, PaintOrigin::Press);
        // A second square, well on its way already: it lands long before the painted one.
        let earlier = Instant::now().checked_sub(Duration::from_millis(800)).expect("uptime");
        assert!(app.flights.launch(earlier, CELL, BADGE, GREEN, false));
        tick_frames(&mut app, 15);
        assert_eq!(in_air(&app), 1, "one has landed, one has not");
        assert_eq!(app.anim.draft.target, 3.0, "the whole draft, the flying square's too");
    }

    #[test]
    fn the_number_ends_on_the_total_after_auto_fill_in_mid_flight() {
        let mut app = synced_ready_app();
        tick_frames(&mut app, 100);
        let date = editable(&app, 1).remove(0);
        paint(&mut app, &date, PaintOrigin::Press);
        act(&mut app, Message::OpenAutoFillModal);
        act(&mut app, Message::ApplyAutoFill);
        assert_eq!(in_air(&app), 1);
        let total = app.heatmap_grid.total_planned;
        assert!(total > app.anim.draft.target as u32, "counted when the square lands");
        tick_frames(&mut app, 200);
        assert_eq!(badge(&app), (total, 1.0));
    }

    #[test]
    fn a_commit_in_mid_flight_takes_the_squares_and_the_badge_away() {
        let mut app = painting(4);
        let date = editable(&app, 1).remove(0);
        paint(&mut app, &date, PaintOrigin::Press);
        assert_eq!(in_air(&app), 1);

        app.executing_counts = app.draft_counts.clone();
        app.session.activity_start(git_canvas_core::workflow::ActivityKind::Execute);
        let _ = app.update(Message::ExecuteCommitsCompleted(Ok(
            git_canvas_core::models::ExecuteResponse {
                batch: git_canvas_core::models::BatchRecord {
                    id: "b1".to_string(),
                    repo_path: r"C:\ContribFillerTests\default-repo".to_string(),
                    branch_name: "main".to_string(),
                    before_head_sha: None,
                    after_head_sha: "bbb".to_string(),
                    commit_count: 4,
                    created_at: "2026-01-10T10:00:00Z".to_string(),
                    first_date: date.clone(),
                    last_date: date,
                },
                status: sample_repo_status_for_app(4),
            },
        )));
        assert_eq!(app.heatmap_grid.total_planned, 0);
        assert_eq!(in_air(&app), 0);
        tick_frames(&mut app, 200);
        assert_eq!(badge(&app), (0, 0.0));
    }

    #[test]
    fn the_drawer_covers_a_square_on_its_way() {
        let mut app = painting(5);
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        tick_frames(&mut app, 100);
        // A square that starts where the drawer now is.
        let cell = Rectangle { x: 1200.0, y: 400.0, width: 12.0, height: 12.0 };
        let date = editable(&app, 1).remove(0);
        motion::note_place(Place::DraftBadge, BADGE);
        motion::note_place(Place::PaintedCell, cell);
        motion::note_action(cell.center());
        let _ = app.update(Message::HeatmapPaint(date, PaintOrigin::Press));
        let (_, color) = app.flights.squares().next().expect("in the air");
        let painted = color.into_rgba8();
        let painted = [painted[0], painted[1], painted[2]];

        let mut rig = Rig::new(1360.0, 860.0);
        let (x, y) = (cell.center().x as u32, cell.center().y as u32);
        let covered = rig.frame(0, app.view()).pixel(x, y);
        assert!(distance(covered, painted) > 60, "{covered:?} over {painted:?}");

        // Without the drawer the square is what is seen there.
        app.active_drawer = None;
        app.anim.set_drawer_open(false);
        app.anim.drawer.snap();
        assert_eq!(in_air(&app), 1);
        let open = rig.frame(16, app.view()).pixel(x, y);
        assert!(distance(open, painted) < 8, "{open:?} against {painted:?}");
    }

    #[test]
    fn on_tiny_skia_the_badge_is_not_faded_on_its_way_in() {
        let mut app = painting(5);
        let mut rig = Rig::new(1360.0, 860.0);
        set_moving_in_software(true);
        let _ = rig.frame(0, app.view());
        let place = motion::place(Place::DraftBadge).expect("noted");
        set_moving_in_software(false);
        // Inside the pill, left of its text.
        let (x, y) = (place.x as u32 + 5, place.center().y as u32);
        let empty = rig.frame(16, app.view()).pixel(x, y);

        // A wheel step sends no square: the badge starts to grow at once.
        let date = editable(&app, 1).remove(0);
        act(&mut app, Message::HeatmapAdjustCell(date, 1));
        tick_frames(&mut app, 4);
        let there = app.anim.draft_badge.value();
        assert!(there > 0.0 && there < 0.9, "on its way in: {there}");
        let early = rig.frame(32, app.view()).pixel(x, y);
        tick_frames(&mut app, 100);
        let rest = rig.frame(48, app.view()).pixel(x, y);
        assert_ne!(rest, empty, "the pill is under that pixel");
        assert_eq!(early, rest);
    }

    #[test]
    fn the_first_square_has_a_place_to_go() {
        set_moving_in_software(true);
        let mut app = painting(3);
        let mut rig = Rig::new(1360.0, 860.0);
        let _ = rig.frame(0, app.view());
        let place = motion::place(Place::DraftBadge).expect("noted while the draft is empty");
        assert!(place.width > 60.0 && place.height > 14.0, "{place:?}");

        let date = editable(&app, 1).remove(0);
        motion::note_place(Place::PaintedCell, CELL);
        motion::note_action(CELL.center());
        let _ = app.update(Message::HeatmapPaint(date, PaintOrigin::Press));
        assert_eq!(in_air(&app), 1);

        tick_frames(&mut app, 200);
        let _ = rig.frame(16, app.view());
        let drawn = motion::place(Place::DraftBadge).expect("drawn");
        assert_eq!(drawn.position(), place.position(), "the badge came where the square went");
        set_moving_in_software(false);
    }

    #[test]
    fn leaving_for_explore_clears_flights() {
        let mut app = painting(6);
        let date = editable(&app, 1).remove(0);
        paint(&mut app, &date, PaintOrigin::Press);
        assert_eq!(in_air(&app), 1);
        let _ = app.update(Message::Explore(explore::Message::Enter));
        assert_eq!(in_air(&app), 0);
        assert_eq!(badge(&app), (6, 1.0), "nobody sees it count: it is put in place");
        assert!(app.anim.draft.is_settled());
    }

    #[test]
    fn a_resize_minimising_or_a_year_change_drops_the_squares() {
        let mut app = painting(6);
        let dates = editable(&app, 3);
        let year = crate::views::steps::step_sync::YearChoice {
            option: git_canvas_core::calendar::YearOption::Specific(chrono::Datelike::year(&app.today) - 1),
        };
        for (date, message) in dates.iter().zip([
            Message::WindowResized(Size::new(1100.0, 800.0)),
            Message::WindowResized(Size::new(0.0, 0.0)),
            Message::SelectYear(year),
        ]) {
            let _ = app.update(Message::WindowResized(Size::new(1360.0, 860.0)));
            paint(&mut app, date, PaintOrigin::Press);
            assert_eq!(in_air(&app), 1, "{message:?}");
            let _ = app.update(message);
            assert_eq!(in_air(&app), 0);
        }
    }

    #[test]
    fn none_on_the_software_renderer() {
        let mut app = painting(4);
        let dates = editable(&app, 2);
        paint(&mut app, &dates[0], PaintOrigin::Press);
        assert_eq!(in_air(&app), 1);
        let _ = app.update(Message::AdaptersProbed { software_only: true });
        assert_eq!(in_air(&app), 0, "the one in the air goes");
        assert_eq!(app.anim.draft_badge.value(), 1.0, "the badge is there at once");
        assert_eq!(app.anim.draft.target, 4.0);

        paint(&mut app, &dates[1], PaintOrigin::Press);
        assert_eq!(in_air(&app), 0);
        assert_eq!(app.anim.draft.target, 8.0, "counting starts at once");
        tick_frames(&mut app, 100);
        assert_eq!(badge(&app), (8, 1.0));
    }

    #[test]
    fn none_with_reduced_motion() {
        let mut app = painting(4);
        let dates = editable(&app, 2);
        paint(&mut app, &dates[0], PaintOrigin::Press);
        assert_eq!(in_air(&app), 1);
        let _ = app.update(Message::ToggleReducedMotion);
        assert_eq!(in_air(&app), 0);
        assert_eq!(badge(&app), (4, 1.0));

        paint(&mut app, &dates[1], PaintOrigin::Press);
        assert_eq!(in_air(&app), 0);
        assert_eq!(badge(&app), (8, 1.0));
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn after_landing_no_frames() {
        let mut app = painting(7);
        let date = editable(&app, 1).remove(0);
        paint(&mut app, &date, PaintOrigin::Press);
        // Long after the cell's own effect is over, the square alone keeps the frames coming.
        tick_frames(&mut app, 45);
        assert!(app.cell_fx.is_empty() && in_air(&app) == 1);
        assert!(app.needs_animation_frames());

        tick_frames(&mut app, 100);
        assert_eq!(in_air(&app), 0);
        assert_eq!(badge(&app), (7, 1.0));
        assert!(!app.needs_animation_frames());
    }

    #[test]
    fn the_empty_badge_takes_no_room_and_a_badge_carries_the_gap_to_the_next() {
        let row_of = |shown: f32, there: bool, gap: f32| {
            let badge = |_| -> Element<'_, ()> { container(text("x")).width(60).height(18).into() };
            let next = container(text("y")).width(40).height(18);
            row![badge_slot(badge, shown, there, gap), next]
        };
        let at = |shown, there, gap| {
            set_moving_in_software(true);
            let node = overlay_harness::layout(row_of(shown, there, gap).into(), Size::new(400.0, 40.0));
            let slot = node.children()[0].size();
            (slot.width, slot.height, node.children()[1].bounds().x)
        };
        assert_eq!(at(0.0, false, 0.0), (0.0, 18.0, 0.0), "no room, but the badge's height");
        assert_eq!(at(1.0, true, 8.0), (68.0, 18.0, 68.0));
        assert_eq!(at(0.5, false, 8.0), (68.0, 18.0, 68.0), "it keeps its room while it leaves");
        set_moving_in_software(false);
    }

    #[test]
    fn the_badge_fades_in_smaller_and_on_tiny_skia_it_is_there_at_once() {
        let view = |shown: f32, there: bool| -> Element<'static, ()> {
            let badge = |share: f32| -> Element<'static, ()> {
                container(text(""))
                    .width(100)
                    .height(20)
                    .style(move |_| container::Style {
                        background: Some(GREEN.scale_alpha(share).into()),
                        ..container::Style::default()
                    })
                    .into()
            };
            badge_slot(badge, shown, there, 0.0)
        };
        let green = |shot: &crate::widgets::test_rig::Shot, x| {
            distance(shot.pixel(x, 10), [0, 255, 0]) < 8
        };
        let mut rig = Rig::new(200.0, 40.0);
        let nothing: Element<'_, ()> = iced::widget::space::Space::new().into();
        let blank = rig.frame(0, nothing);
        let blank = blank.pixel(50, 10);
        set_moving_in_software(true);
        let half = rig.frame(0, view(0.5, true));
        assert!(!green(&half, 50) && half.pixel(50, 10) != blank, "half faded");
        assert_eq!(half.pixel(0, 10), blank, "drawn at 0.97 about its middle");
        assert!(green(&rig.frame(16, view(1.0, true)), 1), "at rest it fills its place");
        assert_eq!(motion::place(Place::DraftBadge), Some(Rectangle::new(Point::ORIGIN, Size::new(100.0, 20.0))));

        // Without motion on tiny-skia: the end state, and no place for a square to fly to.
        set_moving_in_software(false);
        motion::note_place(Place::DraftBadge, BADGE);
        assert!(green(&rig.frame(32, view(0.5, true)), 1));
        assert!(!green(&rig.frame(48, view(0.5, false)), 50));
        assert_eq!(motion::place(Place::DraftBadge), Some(BADGE), "left as it was");
    }

    #[test]
    fn a_pill_fades_with_its_share() {
        let mut rig = Rig::new(200.0, 40.0);
        let mut shot = |view: Element<'_, ()>| rig.frame(0, view).pixels().to_vec();
        let blank = shot(iced::widget::space::Space::new().into());
        let at = |shown| pill("Nh\u{e1}p: 8 commit".to_string(), role::PRIMARY, shown);
        assert_eq!(shot(at(0.0)), blank, "nothing of it is left");
        let (half, full) = (shot(at(0.5)), shot(at(1.0)));
        assert!(half != blank && half != full);
    }

    #[test]
    fn the_layer_draws_the_squares_and_takes_no_input() {
        let t0 = Instant::now();
        let mut flights = Flights::default();
        assert!(flights.launch(t0, CELL, BADGE, GREEN, false));
        let mut rig = Rig::new(600.0, 400.0);
        let layer: Element<'_, ()> = flight_layer(&flights);
        let shot = rig.frame(0, layer);
        let middle = CELL.center();
        assert!(distance(shot.pixel(middle.x as u32, middle.y as u32), [0, 255, 0]) < 8);
        assert!(!shot.asks, "the app's ticks move it");

        let under = button(text("under")).width(Length::Fill).height(Length::Fill).on_press(());
        let view = Stack::new().push(under).push(flight_layer(&flights));
        let hits = overlay_harness::click_each(view.into(), Size::new(600.0, 400.0), [middle]);
        assert_eq!(hits, vec![()]);
    }
}
