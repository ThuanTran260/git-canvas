//! The small overview of the whole map.

use iced::widget::canvas::{self, Canvas};
use iced::{mouse, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use super::layout::bounds;
use crate::theme::{explore as palette, radii, role};

const SIZE: Size = Size { width: 150.0, height: 92.0 };
/// Room between the map and the edge of the minimap.
const PAD: f32 = 4.0;

/// How the minimap maps the world: all of it, centred, at one scale.
#[derive(Debug, Clone, Copy)]
struct Projection {
    scale: f32,
    /// Where the world's origin lands on the minimap.
    origin: Vector,
}

impl Projection {
    /// `None` when there is no world to show: no node, or none with a size.
    fn new(rects: &[Option<Rectangle>]) -> Option<Self> {
        let world = bounds(rects);
        let scale = ((SIZE.width - 2.0 * PAD) / world.width).min((SIZE.height - 2.0 * PAD) / world.height);
        let origin = Vector::new(
            SIZE.width / 2.0 - world.center_x() * scale,
            SIZE.height / 2.0 - world.center_y() * scale,
        );
        let usable = scale.is_finite() && scale > 0.0 && origin.x.is_finite() && origin.y.is_finite();
        usable.then_some(Self { scale, origin })
    }

    fn to_map(self, world: Point) -> Point {
        Point::new(world.x * self.scale, world.y * self.scale) + self.origin
    }

    fn to_world(self, map: Point) -> Point {
        let at = map - self.origin;
        Point::new(at.x / self.scale, at.y / self.scale)
    }

    /// `world` on the minimap, cut to it; `None` when nothing of it is there.
    fn place(self, world: Rectangle) -> Option<Rectangle> {
        let from = self.to_map(world.position());
        let size = Size::new(world.width * self.scale, world.height * self.scale);
        Rectangle::new(from, size).intersection(&Rectangle::with_size(SIZE))
    }
}

struct Minimap<W, M> {
    world: W,
    on_centre: fn(Point) -> M,
}

impl<W, M> canvas::Program<M> for Minimap<W, M>
where
    W: Fn() -> (Vec<Option<Rectangle>>, Rectangle),
{
    /// Whether a drag that started here is going on.
    type State = bool;

    fn update(
        &self,
        dragging: &mut bool,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        let at = match event {
            // What happens over the minimap is not for the map under it.
            Event::Mouse(mouse::Event::WheelScrolled { .. }) => {
                return cursor.is_over(bounds).then(canvas::Action::capture);
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                if Projection::new(&(self.world)().0).is_none() {
                    return Some(canvas::Action::capture());
                }
                *dragging = true;
                at
            }
            // The drag goes on outside the minimap.
            Event::Mouse(mouse::Event::CursorMoved { .. }) if *dragging => {
                cursor.position()? - Vector::new(bounds.x, bounds.y)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                *dragging = false;
                return None;
            }
            _ => return None,
        };
        let world = Projection::new(&(self.world)().0)?.to_world(at);
        Some(canvas::Action::publish((self.on_centre)(world)).and_capture())
    }

    fn draw(
        &self,
        _dragging: &bool,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let chip = canvas::Path::rounded_rectangle(Point::ORIGIN, bounds.size(), radii::CONTROL.into());
        frame.fill(&chip, palette::CHIP);
        frame.stroke(&chip, canvas::Stroke::default().with_color(role::GLASS_EDGE).with_width(1.0));
        let (rects, seen) = (self.world)();
        if let Some(projection) = Projection::new(&rects) {
            for node in rects.iter().flatten().filter_map(|&rect| projection.place(rect)) {
                // A node is never too small to be seen.
                let size = Size::new(node.width.max(1.0), node.height.max(1.0));
                frame.fill_rectangle(node.position(), size, palette::EDGE);
            }
            let finite =
                [seen.x, seen.y, seen.width, seen.height].iter().all(|side| side.is_finite());
            if let Some(seen) = projection.place(seen).filter(|_| finite) {
                let outline = canvas::Path::rectangle(seen.position(), seen.size());
                frame.stroke(&outline, canvas::Stroke::default().with_color(palette::PATH).with_width(1.0));
            }
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        dragging: &bool,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if *dragging || cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

/// The whole map at 150x92 with the part on screen outlined. `world` gives the places of the
/// nodes and that part, in world px; it is asked at every frame, so the outline goes along with
/// a map that moves without a new view. A click or a drag sends the world point to centre on.
pub fn minimap<'a, M: 'a>(
    world: impl Fn() -> (Vec<Option<Rectangle>>, Rectangle) + 'a,
    on_centre: fn(Point) -> M,
) -> Element<'a, M> {
    Canvas::new(Minimap { world, on_centre })
        .width(Length::Fixed(SIZE.width))
        .height(Length::Fixed(SIZE.height))
        .into()
}

#[cfg(test)]
mod tests {
    use iced::advanced::clipboard::Null;
    use iced::{mouse, Element, Event, Point, Rectangle, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Option<Rectangle> {
        Some(Rectangle::new(Point::new(x, y), Size::new(width, height)))
    }

    /// Two nodes spanning (-100, -200) to (1500, 800) in the world.
    fn world() -> Vec<Option<Rectangle>> {
        vec![rect(-100.0, -200.0, 100.0, 40.0), None, rect(1400.0, 760.0, 100.0, 40.0)]
    }

    const SEEN: Rectangle = Rectangle { x: 0.0, y: 0.0, width: 600.0, height: 400.0 };

    fn moved(x: f32, y: f32) -> (Point, Event) {
        let position = Point::new(x, y);
        (position, Event::Mouse(mouse::Event::CursorMoved { position }))
    }

    fn button(at: (f32, f32), down: bool) -> (Point, Event) {
        let button = mouse::Button::Left;
        let event = if down {
            mouse::Event::ButtonPressed(button)
        } else {
            mouse::Event::ButtonReleased(button)
        };
        (Point::new(at.0, at.1), Event::Mouse(event))
    }

    /// The world points published while `events` happen over one minimap.
    fn run(rects: &[Option<Rectangle>], seen: Rectangle, events: &[(Point, Event)]) -> Vec<Point> {
        let view: Element<'_, Point> = minimap(move || (rects.to_vec(), seen), |point| point);
        let mut renderer = crate::theme::test_renderer(13.0);
        let mut ui = UserInterface::build(view, Size::new(400.0, 300.0), Cache::new(), &mut renderer);
        let mut messages = Vec::new();
        for (at, event) in events {
            let _ = ui.update(
                std::slice::from_ref(event),
                mouse::Cursor::Available(*at),
                &mut renderer,
                &mut Null,
                &mut messages,
            );
        }
        ui.draw(
            &mut renderer,
            &crate::theme::dark_theme(),
            &iced::advanced::renderer::Style { text_color: crate::theme::role::LABEL },
            mouse::Cursor::Unavailable,
        );
        messages
    }

    fn near(a: Point, b: Point) -> bool {
        a.distance(b) < 0.5
    }

    #[test]
    fn it_is_150_by_92() {
        let rects = world();
        let view: Element<'_, Point> = minimap(|| (rects.clone(), SEEN), |point| point);
        let node = crate::views::guide_zone::overlay_harness::layout(view, Size::new(400.0, 300.0));
        assert_eq!(node.bounds().size(), Size::new(150.0, 92.0));
    }

    #[test]
    fn a_click_gives_the_world_point_under_it() {
        // The middle of the minimap is the middle of the world.
        let hits = run(&world(), SEEN, &[button((75.0, 46.0), true), button((75.0, 46.0), false)]);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(near(hits[0], Point::new(700.0, 300.0)), "{hits:?}");
    }

    #[test]
    fn dragging_follows_the_pointer_until_the_button_is_let_go_anywhere() {
        let projection = Projection::new(&world()).expect("a world");
        let at = |x, y| projection.to_world(Point::new(x, y));
        let hits = run(
            &world(),
            SEEN,
            &[
                moved(40.0, 40.0),
                button((40.0, 40.0), true),
                moved(60.0, 50.0),
                moved(300.0, 200.0),
                button((300.0, 200.0), false),
                moved(70.0, 40.0),
            ],
        );
        assert_eq!(hits, [at(40.0, 40.0), at(60.0, 50.0), at(300.0, 200.0)]);
    }

    #[test]
    fn a_press_outside_is_not_its_own() {
        assert!(run(&world(), SEEN, &[button((200.0, 40.0), true)]).is_empty());
    }

    /// Whether the minimap kept `event`, with the pointer at `at`, to itself.
    fn captures(rects: &[Option<Rectangle>], at: (f32, f32), event: mouse::Event) -> bool {
        let view: Element<'_, Point> = minimap(move || (rects.to_vec(), SEEN), |point| point);
        let mut renderer = crate::theme::test_renderer(13.0);
        let mut ui = UserInterface::build(view, Size::new(400.0, 300.0), Cache::new(), &mut renderer);
        let (_, statuses) = ui.update(
            &[Event::Mouse(event)],
            mouse::Cursor::Available(Point::new(at.0, at.1)),
            &mut renderer,
            &mut Null,
            &mut Vec::new(),
        );
        statuses == [iced::event::Status::Captured]
    }

    #[test]
    fn nothing_over_it_reaches_the_map_below() {
        let press = mouse::Event::ButtonPressed(mouse::Button::Left);
        let wheel = mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 } };
        for rects in [world(), vec![]] {
            for event in [press, wheel] {
                assert!(captures(&rects, (75.0, 46.0), event), "{event:?} {rects:?}");
                assert!(!captures(&rects, (200.0, 46.0), event), "outside: {event:?}");
            }
        }
    }

    #[test]
    fn a_press_with_no_world_starts_no_drag() {
        use iced::widget::canvas::Program as _;

        let program = Minimap { world: || (Vec::new(), SEEN), on_centre: |point: Point| point };
        let mut dragging = false;
        let at = Point::new(75.0, 46.0);
        let _ = program.update(
            &mut dragging,
            &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Rectangle::new(Point::ORIGIN, SIZE),
            mouse::Cursor::Available(at),
        );
        assert!(!dragging);
    }

    #[test]
    fn the_whole_world_stays_inside() {
        let projection = Projection::new(&world()).expect("a world");
        for corner in [Point::new(-100.0, -200.0), Point::new(1500.0, 800.0)] {
            let on_map = projection.to_map(corner);
            assert!((0.0..=150.0).contains(&on_map.x) && (0.0..=92.0).contains(&on_map.y), "{on_map:?}");
            assert!(near(projection.to_world(on_map), corner));
        }
    }

    #[test]
    fn an_empty_tree_and_a_broken_view_are_harmless() {
        let press = [button((75.0, 46.0), true), moved(80.0, 46.0), button((80.0, 46.0), false)];
        for rects in [vec![], vec![None, None], vec![rect(f32::NAN, 0.0, 10.0, 10.0)], vec![rect(3.0, 4.0, 0.0, 0.0)]] {
            assert!(run(&rects, SEEN, &press).is_empty(), "{rects:?}");
        }
        for seen in [
            Rectangle::new(Point::ORIGIN, Size::ZERO),
            Rectangle { x: f32::NAN, y: 0.0, width: f32::INFINITY, height: -1.0 },
        ] {
            let hits = run(&world(), seen, &press);
            assert!(!hits.is_empty(), "a broken view does not stop a click: {seen:?}");
            assert!(hits.iter().all(|hit| hit.x.is_finite() && hit.y.is_finite()), "{hits:?}");
        }
    }
}
