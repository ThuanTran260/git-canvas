use super::super::card_body::tests::{
    without_patch,
    details_of, file, key, numbered, open, shared, VIEW,
};
use super::super::card_body::{SectionText, HEAD, INFO, SEC};
use super::super::cards::Card;
use super::*;
use super::super::card_zone::{
    divider_x, header_buttons, section_buttons, stacked, zone, CORNER,
};

struct Map {
    cards: Cards,
    bodies: CardBodies,
    camera: Camera,
    drag: CardDrag,
    now: Instant,
    /// What the map knows, for the sync after every change.
    files: Vec<std::sync::Arc<git_canvas_core::browse::FileDiff>>,
}

impl Map {
    fn new(files: usize) -> Self {
        let files: Vec<_> = (0..files)
            .map(|n| file(n, &numbered(&format!("t{n}"), 60)))
            .collect();
        let (cards, bodies) = open(files.clone());
        Self { files, ..Self::with(cards, bodies) }
    }

    fn with(cards: Cards, bodies: CardBodies) -> Self {
        let camera = Camera::new();
        let (drag, now, files) = (CardDrag::default(), Instant::now(), Vec::new());
        Self { cards, bodies, camera, drag, now, files }
    }

    fn with_patch(patch: &str) -> Self {
        let (cards, bodies) = open(vec![file(0, patch)]);
        Self::with(cards, bodies)
    }

    fn sync(&mut self) {
        if !self.files.is_empty() {
            self.bodies.sync(&mut self.cards, &details_of(self.files.clone()));
        }
        self.cards.snap();
    }

    /// Brings the shared card to the top-left of the map, as the map does for `Look`.
    fn look(&mut self) {
        let corner = self.camera.to_screen(self.card().rect().position());
        self.camera.pan(Point::new(10.0, 10.0) - corner);
        self.camera.jump();
    }

    fn scaled(mut self, scale: f32) -> Self {
        self.camera.zoom_to(scale, Point::ORIGIN);
        self.camera.jump();
        self
    }

    fn card(&self) -> &Card {
        shared(&self.cards)
    }

    fn id(&self) -> CardId {
        self.card().id
    }

    fn body(&self) -> &CardBody {
        self.bodies.get(self.id()).expect("body")
    }

    /// The screen point of `local`, px from the shared card's corner.
    fn on(&self, local: (f32, f32)) -> Point {
        let corner = self.card().rect().position();
        self.camera.to_screen(corner + Vector::new(local.0, local.1))
    }

    fn zone(&self, x: f32, y: f32) -> Option<Zone> {
        zone(self.card(), self.body(), self.camera.scale(), Point::new(x, y))
    }

    fn send(&mut self, event: Event, at: Option<Point>) -> Outcome {
        let mut input = Input {
            cards: &mut self.cards,
            bodies: &mut self.bodies,
            camera: &self.camera,
            view: VIEW,
            drag: &mut self.drag,
        };
        let outcome = input.take(self.now, &event, at);
        // As the map does.
        if matches!(outcome, Outcome::Changed | Outcome::Look(_)) {
            self.sync();
        }
        self.cards.snap();
        outcome
    }

    fn press(&mut self, at: Point) -> Outcome {
        self.send(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), Some(at))
    }

    fn release(&mut self, at: Point) -> Outcome {
        self.send(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), Some(at))
    }

    fn moved(&mut self, at: Point) -> Outcome {
        self.send(Event::Mouse(mouse::Event::CursorMoved { position: at }), Some(at))
    }

    /// A click long after the one before.
    fn click(&mut self, at: Point) -> Outcome {
        self.now += Duration::from_secs(1);
        self.press(at);
        self.release(at)
    }

    fn double_click(&mut self, at: Point) -> Outcome {
        self.now += Duration::from_secs(1);
        self.press(at);
        self.release(at);
        self.now += Duration::from_millis(200);
        let outcome = self.press(at);
        self.release(at);
        outcome
    }

    fn drag_from(&mut self, from: Point, to: Point) -> Outcome {
        self.now += Duration::from_secs(1);
        self.press(from);
        self.moved(to);
        self.release(to)
    }

    fn wheel(&mut self, notches: f32, at: Point) -> Outcome {
        let delta = ScrollDelta::Lines { x: 0.0, y: notches };
        self.send(Event::Mouse(mouse::Event::WheelScrolled { delta }), Some(at))
    }

    fn modifiers(&mut self, modifiers: Modifiers) -> Outcome {
        self.send(Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)), None)
    }

    fn button(&self, zone: &Zone) -> Point {
        let found = header_buttons(self.card()).into_iter().find(|(z, _)| z == zone);
        let (_, rect) = found.expect("a header button");
        self.on((rect.center_x(), rect.center_y()))
    }

    /// The middle of a button of the first section's header.
    fn section_button(&self, zone: &Zone) -> Point {
        let buttons = section_buttons(&key(0), self.card().rect().width, HEAD);
        let (_, rect) = buttons.into_iter().find(|(z, _)| z == zone).expect("a button");
        self.on((rect.center_x(), rect.center_y()))
    }

    fn label(&self) -> Option<&str> {
        self.drag.label(self.id())
    }
}

fn every_zone(map: &Map) {
    let card = map.card().rect();
    let (w, h) = (card.width, card.height);
    let buttons = [Zone::Columns, Zone::Prev, Zone::Next, Zone::Smaller, Zone::Larger];
    let found: Vec<Zone> = header_buttons(map.card()).iter().map(|(z, _)| z.clone()).collect();
    assert_eq!(found[..5], buttons);
    assert_eq!(found[5..], [Zone::Fill, Zone::Close]);
    for (wanted, rect) in header_buttons(map.card()) {
        assert!(rect.x > 0.0 && rect.x + rect.width < w, "{wanted:?} inside the card");
        assert_eq!(map.zone(rect.center_x(), rect.center_y()), Some(wanted));
    }
    for (wanted, rect) in section_buttons(&key(0), w, HEAD) {
        assert_eq!(map.zone(rect.center_x(), rect.center_y()), Some(wanted));
    }
    assert_eq!(map.zone(20.0, 10.0), Some(Zone::Header));
    assert_eq!(map.zone(20.0, HEAD + 10.0), Some(Zone::Section(key(0))));
    assert_eq!(map.zone(20.0, HEAD + SEC + 10.0), Some(Zone::Body));
    assert_eq!(map.zone(w - 3.0, h / 2.0), Some(Zone::Edge(Edge::Right)));
    assert_eq!(map.zone(w / 2.0, h - 3.0), Some(Zone::Edge(Edge::Bottom)));
    assert_eq!(map.zone(w - 5.0, h - 5.0), Some(Zone::Edge(Edge::Corner)));
    for outside in [(-1.0, 5.0), (5.0, -1.0), (w + 1.0, 5.0), (5.0, h + 1.0)] {
        assert_eq!(map.zone(outside.0, outside.1), None, "{outside:?}");
    }
}

#[test]
fn every_zone_is_at_its_place() {
    let mut map = Map::new(2);
    assert_eq!(map.card().rect().position(), Point::new(650.0, 0.0));
    every_zone(&map);
    assert_eq!(map.zone(map.card().rect().width / 2.0, 100.0), Some(Zone::Body));
    let id = map.id();
    map.cards.get_mut(id).expect("card").two = true;
    map.bodies.reflow(&mut map.cards);
    map.cards.snap();
    let w = map.card().rect().width;
    assert_eq!(map.zone(w / 2.0, 100.0), Some(Zone::Divider));
    assert_eq!(map.zone(w / 2.0, HEAD + 10.0), Some(Zone::Section(key(0))), "headers cover it");
}

#[test]
fn every_zone_is_found_at_50_percent_zoom() {
    let mut map = Map::new(2);
    map.cards.larger();
    map.bodies.reflow(&mut map.cards);
    map.cards.snap();
    // 14 px text shows at 7 px, which is still read.
    let map = map.scaled(0.5);
    every_zone(&map);
    let copy = map.section_button(&Zone::Copy(key(0)));
    assert_eq!(hover(&map.cards, &map.bodies, &map.camera, VIEW, copy), Some((map.id(), Zone::Copy(key(0)))));
}

#[test]
fn a_summary_has_only_the_frame_and_far_off_no_buttons() {
    let map = Map::new(2).scaled(0.5);
    assert_eq!(map.zone(20.0, HEAD + 10.0), Some(Zone::Body), "no section headers");
    let close = header_buttons(map.card()).pop().expect("close").1;
    assert_eq!(map.zone(close.center_x(), close.center_y()), Some(Zone::Close));
    let map = map.scaled(0.2);
    assert_eq!(map.zone(close.center_x(), close.center_y()), Some(Zone::Header));
}

#[test]
fn the_wheel_scrolls_the_card_and_never_zooms_it() {
    let mut map = Map::new(2);
    let at = map.on((100.0, 100.0));
    assert_eq!(map.wheel(-1.0, at), Outcome::Changed);
    assert_eq!(map.card().scroll, 3.0 * map.body().row_height());
    assert_eq!(map.wheel(1.0, at), Outcome::Changed);
    assert_eq!(map.wheel(1.0, at), Outcome::Captured, "already at the top");
    let pixels = ScrollDelta::Pixels { x: 0.0, y: -30.0 };
    let event = Event::Mouse(mouse::Event::WheelScrolled { delta: pixels });
    map.send(event, Some(at));
    assert_eq!(map.card().scroll, 30.0);
    assert_eq!(map.wheel(-1.0, map.on((-20.0, 100.0))), Outcome::Ignored);
}

#[test]
fn ctrl_and_wheel_goes_to_the_map() {
    let mut map = Map::new(1);
    let at = map.on((100.0, 100.0));
    assert_eq!(map.modifiers(Modifiers::CTRL), Outcome::Ignored);
    assert_eq!(map.wheel(-1.0, at), Outcome::Ignored);
    assert_eq!(map.card().scroll, 0.0);
    map.modifiers(Modifiers::empty());
    assert_eq!(map.wheel(-1.0, at), Outcome::Changed);
}

#[test]
fn the_wheel_over_a_summary_goes_to_the_map() {
    let mut map = Map::new(1).scaled(0.55);
    let at = map.on((100.0, 100.0));
    assert_eq!(map.wheel(-1.0, at), Outcome::Ignored);
    assert_eq!(map.card().scroll, 0.0);
}

#[test]
fn dragging_an_edge_changes_the_size_and_says_how_many_lines_show() {
    let mut map = Map::new(1).scaled(0.8);
    let start = map.card().rect();
    let right = map.on((start.width - 3.0, 100.0));
    map.press(right);
    assert_eq!(map.moved(right + Vector::new(80.0, 40.0)), Outcome::Changed);
    assert_eq!(map.card().rect().width, start.width + 100.0);
    assert_eq!(map.card().rect().height, start.height, "the right edge is width only");
    map.release(right + Vector::new(80.0, 40.0));
    assert_eq!(map.label(), None);

    let size = map.card().rect();
    let corner = map.on((size.width - 5.0, size.height - 5.0));
    map.now += Duration::from_secs(1);
    map.press(corner);
    map.moved(corner + Vector::new(0.0, -100.0 * 0.8));
    assert_eq!(map.card().rect().height, 300.0);
    // 300 - 38 header - 6 - 29 section header is 227 px, rows of 18.6 px.
    assert_eq!(map.label(), Some("Thấy 12 dòng"));
    map.moved(corner + Vector::new(0.0, 100.0 * 0.8));
    assert_eq!(map.label(), Some("Thấy 22 dòng"));
    map.release(corner);
}

#[test]
fn dragging_the_divider_splits_between_20_and_80_and_catches_the_middle() {
    let mut map = Map::new(1);
    let id = map.id();
    map.cards.get_mut(id).expect("card").two = true;
    map.bodies.reflow(&mut map.cards);
    map.cards.snap();
    let width = map.card().rect().width - 2.0 * RIM;
    let at = |map: &Map, percent: f32| map.on((RIM + width * percent / 100.0, 150.0));
    let from = at(&map, 50.0);
    map.press(from);
    assert_eq!(map.moved(at(&map, 30.0)), Outcome::Changed);
    assert!((map.card().split - 30.0).abs() < 0.01);
    assert_eq!(map.label(), Some("30 / 70"));
    map.moved(at(&map, 51.0));
    assert_eq!(map.card().split, 50.0);
    map.moved(at(&map, 3.0));
    assert_eq!(map.card().split, 20.0);
    map.moved(at(&map, 99.0));
    assert_eq!(map.card().split, 80.0);
    map.release(at(&map, 99.0));
    assert_eq!(map.label(), None);

    let split = at(&map, 80.0);
    assert_eq!(map.double_click(split), Outcome::Changed);
    assert_eq!(map.card().split, 50.0);
}

#[test]
fn a_click_that_trembles_changes_no_size_and_no_split() {
    let mut map = Map::new(1);
    let id = map.id();
    map.cards.get_mut(id).expect("card").two = true;
    map.bodies.reflow(&mut map.cards);
    map.cards.snap();
    let start = map.card().rect();
    let edge = map.on((start.width - 3.0, 100.0));
    map.drag_from(edge, edge + Vector::new(2.0, 1.0));
    assert_eq!(map.card().rect(), start);
    let divider = map.on((start.width / 2.0 + 5.0, 150.0));
    map.drag_from(divider, divider + Vector::new(2.0, 1.0));
    assert_eq!(map.card().split, 50.0);
}

#[test]
fn a_card_without_a_diff_has_no_divider() {
    let mut map = Map::new(1);
    let id = map.id();
    map.cards.get_mut(id).expect("card").two = true;
    map.bodies.sync(&mut map.cards, &|_| SectionText::Prose {
        title: "a comment".into(),
        text: "text".into(),
        url: String::new(),
    });
    map.cards.snap();
    let middle = map.card().rect().width / 2.0;
    assert_eq!(map.zone(middle, HEAD + SEC + 5.0), Some(Zone::Body));
}

#[test]
fn a_double_click_on_an_edge_returns_to_the_automatic_size() {
    let mut map = Map::new(1);
    let start = map.card().rect();
    let right = map.on((start.width - 3.0, 100.0));
    map.drag_from(right, right + Vector::new(200.0, 0.0));
    let edge = map.on((map.card().rect().width - 3.0, 100.0));
    assert_eq!(map.double_click(edge), Outcome::Look(map.id()));
    assert_eq!(map.card().rect().width, start.width);
}

#[test]
fn a_double_click_on_the_header_fills_and_restores() {
    let mut map = Map::new(1);
    let start = map.card().rect();
    assert_eq!(map.double_click(map.on((20.0, 10.0))), Outcome::Look(map.id()));
    assert_eq!(map.cards.filled(), Some(map.id()));
    assert_eq!(map.card().rect().size(), Size::new(VIEW.width - 20.0, VIEW.height - 20.0));
    // No grips while filled, and the rest of the map is out of reach.
    assert_eq!(map.zone(map.card().rect().width - 3.0, 100.0), Some(Zone::Body));
    let outside = map.on((-30.0, 100.0));
    assert_eq!(map.press(outside), Outcome::Captured);
    map.release(outside);
    assert_eq!(map.wheel(-1.0, outside), Outcome::Captured);
    assert_eq!(map.double_click(map.on((20.0, 10.0))), Outcome::Look(map.id()));
    assert_eq!(map.cards.filled(), None);
    assert_eq!(map.card().rect(), start);
}

#[test]
fn two_presses_far_apart_in_time_or_place_are_not_a_double_click() {
    for (wait, shift) in [(401, 0.0), (100, 5.0)] {
        let mut map = Map::new(1);
        let at = map.on((20.0, 10.0));
        map.click(at);
        map.now += Duration::from_millis(wait);
        map.press(at + Vector::new(shift, 0.0));
        assert_eq!(map.cards.filled(), None, "{wait} {shift}");
    }
    let mut map = Map::new(1);
    let at = map.on((20.0, 10.0));
    map.click(at);
    map.now += Duration::from_millis(400);
    map.press(at + Vector::new(4.0, 0.0));
    assert!(map.cards.filled().is_some());
}

#[test]
fn header_buttons_act_when_released_on_them() {
    let mut map = Map::new(2);
    let id = map.id();
    assert_eq!(map.click(map.button(&Zone::Columns)), Outcome::Look(id));
    assert!(map.card().two);
    assert_eq!(map.click(map.button(&Zone::Larger)), Outcome::Look(id));
    assert_eq!(map.cards.text_px(), 14.0);
    assert_eq!(map.body().text_px, 14.0);
    assert_eq!(map.click(map.button(&Zone::Smaller)), Outcome::Changed);
    map.click(map.button(&Zone::Smaller));
    assert_eq!(map.click(map.button(&Zone::Smaller)), Outcome::Captured, "at 10 px");
    assert_eq!(map.click(map.button(&Zone::Prev)), Outcome::Step(-1));
    assert_eq!(map.click(map.button(&Zone::Next)), Outcome::Step(1));
    map.cards.set_steps(false);
    for off in [Zone::Prev, Zone::Next] {
        assert_eq!(map.click(map.button(&off)), Outcome::Captured, "{off:?} leads nowhere");
    }
    map.cards.set_steps(true);
    assert_eq!(map.click(map.button(&Zone::Fill)), Outcome::Look(id));
    assert_eq!(map.cards.filled(), Some(id));
    map.look();
    map.click(map.button(&Zone::Fill));
    assert_eq!(map.cards.filled(), None);
    // Released somewhere else, nothing happens.
    map.press(map.button(&Zone::Close));
    map.release(map.on((100.0, 100.0)));
    assert!(map.cards.get(id).is_some());
    assert_eq!(map.click(map.button(&Zone::Close)), Outcome::Changed);
    assert!(map.cards.get(id).is_none());
    assert!(map.bodies.get(id).is_none());
}

#[test]
fn section_buttons_copy_open_drop_and_pull_out() {
    let mut map = Map::new(2);
    let copy = map.section_button(&Zone::Copy(key(0)));
    assert_eq!(map.click(copy), Outcome::Copy(key(0)));
    let open_it = map.section_button(&Zone::Open(key(0)));
    assert_eq!(map.click(open_it), Outcome::Open(key(0)));
    let pull = map.section_button(&Zone::PullOut(key(0)));
    let Outcome::Look(out) = map.click(pull) else { panic!("pulled out") };
    assert_eq!(map.cards.holds(&key(0)), Some(out));
    assert!(map.bodies.get(out).is_some(), "laid out at once");
    // The map lines the new card up, out of the way.
    map.cards.place(610.0, 0.0, VIEW);
    map.cards.snap();
    let drop = map.section_button(&Zone::Drop(key(0)));
    let last = map.section_button(&Zone::PullOut(key(0)));
    // The first section is now the other file, the last one.
    assert_eq!(map.click(last), Outcome::Notice(last_section()));
    assert_eq!(map.click(drop), Outcome::Changed);
    assert_eq!(map.cards.holds(&key(1)), None);
}

#[test]
fn a_click_on_a_section_header_folds_it() {
    let mut map = Map::new(2);
    let header = map.on((20.0, HEAD + 10.0));
    assert_eq!(map.click(header), Outcome::Changed);
    assert!(map.card().sections[0].folded);
    assert_eq!(map.body().slots[1].top, SEC);
    map.click(header);
    assert!(!map.card().sections[0].folded);
}

#[test]
fn dragging_a_section_header_out_of_the_card_pulls_it_out() {
    let mut map = Map::new(2);
    let header = map.on((20.0, HEAD + 10.0));
    let inside = map.on((200.0, 200.0));
    assert_eq!(map.drag_from(header, inside), Outcome::Changed, "the ghost goes");
    assert_eq!(map.cards.all().count(), 1);
    assert!(!map.card().sections[0].folded, "a drag folds nothing");

    let outside = map.on((-300.0, 200.0));
    let Outcome::Look(out) = map.drag_from(header, outside) else { panic!("pulled out") };
    let card = map.cards.get(out).expect("card");
    assert_eq!(card.rect().position(), Point::new(650.0 - 300.0 - 60.0, 200.0 - 16.0));
    assert!(card.moved);
}

#[test]
fn a_fourth_card_is_refused_with_a_word() {
    let mut map = Map::new(5);
    for n in 0..3 {
        map.cards.pull_out(&key(n), None).expect("pull out");
    }
    map.cards.place(610.0, 0.0, VIEW);
    map.bodies.reflow(&mut map.cards);
    map.cards.snap();
    let header = map.on((20.0, HEAD + 10.0));
    let outside = map.on((-300.0, 200.0));
    assert_eq!(map.drag_from(header, outside), Outcome::Notice(too_many()));
}

#[test]
fn a_pulled_out_card_moves_by_its_header_and_returns_when_dropped_on_the_shared_one() {
    let mut map = Map::new(2);
    let out = map.cards.pull_out(&key(1), Some(Point::new(0.0, 500.0))).expect("pull out");
    map.bodies.reflow(&mut map.cards);
    map.cards.snap();
    let held = Point::new(10.0, 510.0);
    map.drag_from(held, held + Vector::new(30.0, 40.0));
    assert_eq!(map.cards.get(out).expect("card").rect().position(), Point::new(30.0, 540.0));
    let held = Point::new(40.0, 550.0);
    let onto = map.on((100.0, 100.0));
    assert_eq!(map.drag_from(held, onto), Outcome::Look(map.id()));
    assert!(map.cards.get(out).is_none());
    assert_eq!(map.cards.holds(&key(1)), Some(map.id()));
}

#[test]
fn ctrl_and_plus_or_minus_size_the_text_of_a_focused_card() {
    let mut map = Map::new(1);
    let plus = |text: &str| {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Character(text.into()),
            modified_key: keyboard::Key::Character(text.into()),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::CTRL,
            text: None,
            repeat: false,
        })
    };
    assert_eq!(map.send(plus("+"), None), Outcome::Ignored, "no card focused");
    map.click(map.on((100.0, 100.0)));
    assert_eq!(map.send(plus("="), None), Outcome::Changed);
    assert_eq!(map.cards.text_px(), 14.0);
    assert_eq!(map.send(plus("-"), None), Outcome::Changed);
    assert_eq!(map.cards.text_px(), 12.0);
    map.click(map.on((-50.0, 100.0)));
    assert_eq!(map.send(plus("+"), None), Outcome::Ignored);
}

#[test]
fn nothing_breaks_on_a_map_without_size() {
    let mut map = Map::new(1);
    let id = map.id();
    map.cards.fill(id, Size::ZERO);
    map.bodies.reflow(&mut map.cards);
    map.cards.snap();
    let at = map.on((0.0, 0.0));
    map.wheel(-1.0, at);
    map.press(at);
    map.moved(at + Vector::new(f32::NAN, 5.0));
    map.release(at);
    assert!(map.card().scroll.is_finite());
}

fn vietnamese(n: usize, lines: usize) -> std::sync::Arc<git_canvas_core::browse::FileDiff> {
    let mut patch = format!("@@ -1,{lines} +1,{lines} @@\n");
    for at in 0..lines {
        patch.push_str(&format!(
            " // Dòng {at}: đồng bộ trạng thái của kho mã nguồn khi mạng chập chờn, thử lại sau\n"
        ));
    }
    file(n, &patch)
}

/// The review's measurement: one move of an edge over a very long file.
#[test]
fn a_move_of_an_edge_over_a_very_long_file_is_quick() {
    let (cards, bodies) = open(vec![vietnamese(0, 20_000)]);
    let mut map = Map::with(cards, bodies);
    let width = map.card().rect().width;
    let edge = map.on((width - 3.0, 100.0));
    map.press(edge);
    let mut worst = Duration::ZERO;
    for step in 1..=5 {
        let start = Instant::now();
        map.moved(edge + Vector::new(40.0 * step as f32, 0.0));
        worst = worst.max(start.elapsed());
    }
    let limit = if cfg!(debug_assertions) { 150 } else { 4 };
    assert!(worst < Duration::from_millis(limit), "{worst:?}");
}

#[test]
fn the_line_count_stays_through_the_sync_after_every_change() {
    let mut map = Map::new(1);
    let start = map.card().rect();
    let right = map.on((start.width - 3.0, 100.0));
    map.press(right);
    map.moved(right + Vector::new(80.0, 0.0));
    map.sync();
    assert!(map.label().is_some(), "the sync after Changed lost it");
}

#[test]
fn nothing_outside_the_map_can_be_pressed_scrolled_or_hovered() {
    let mut map = Map::new(1);
    // The close button, 100 px right of the map.
    let close = map.button(&Zone::Close);
    let by = VIEW.width + 100.0 - close.x;
    map.camera.pan(Vector::new(by, 0.0));
    map.camera.jump();
    let close = map.button(&Zone::Close);
    assert!(close.x > VIEW.width);
    assert_eq!(map.press(close), Outcome::Ignored);
    assert_eq!(map.release(close), Outcome::Ignored);
    let inside = close + Vector::new(0.0, 100.0);
    assert_eq!(map.wheel(-1.0, inside), Outcome::Ignored);
    assert_eq!(map.cards.all().count(), 1);
}

#[test]
fn a_window_that_loses_focus_ends_the_drag() {
    let mut map = Map::new(2);
    let start = map.card().rect();
    let right = map.on((start.width - 3.0, 100.0));
    map.press(right);
    map.moved(right + Vector::new(20.0, 0.0));
    let width = map.card().rect().width;
    map.send(Event::Window(iced::window::Event::Unfocused), None);
    assert!(!map.drag.is_dragging());
    assert_eq!(map.label(), None);
    map.moved(right + Vector::new(120.0, 0.0));
    assert_eq!(map.card().rect().width, width);
    // Nor is a section that was being dragged pulled out.
    let header = map.on((20.0, HEAD + 10.0));
    map.now += Duration::from_secs(1);
    map.press(header);
    map.moved(map.on((-300.0, 200.0)));
    map.send(Event::Window(iced::window::Event::Unfocused), None);
    map.release(map.on((-300.0, 200.0)));
    assert_eq!(map.cards.all().count(), 1);
    assert!(!map.card().sections[0].folded);
}

#[test]
fn a_resize_is_no_first_half_of_a_double_click() {
    let mut map = Map::new(1);
    let start = map.card().rect();
    let right = map.on((start.width - 3.0, 100.0));
    map.drag_from(right, right + Vector::new(5.0, 0.0));
    let width = map.card().rect().width;
    assert_ne!(width, start.width);
    map.now += Duration::from_millis(100);
    // Within a double click of the first press, and on the edge where it now is.
    map.press(right + Vector::new(3.0, 0.0));
    assert_eq!(map.card().rect().width, width);
}

#[test]
fn a_button_of_a_short_section_wins_over_the_corner_grip() {
    let mut map = Map::new(1);
    map.click(map.on((20.0, HEAD + 10.0)));
    let card = map.card().rect();
    let drop = section_buttons(&key(0), card.width, HEAD).pop().expect("drop").1;
    let low = (drop.x + drop.width - 1.0, drop.y + drop.height - 1.0);
    assert!(low.0 >= card.width - CORNER && low.1 >= card.height - CORNER, "{card:?}");
    assert_eq!(map.zone(low.0, low.1), Some(Zone::Drop(key(0))));
}

#[test]
fn widening_and_narrowing_in_one_drag_keeps_the_place_at_the_end_of_a_file() {
    let mut map = Map::new(1);
    let at = map.on((100.0, 100.0));
    map.wheel(-10_000.0, at);
    let scroll = map.card().scroll;
    let width = map.card().rect().width;
    let right = map.on((width - 3.0, 100.0));
    map.press(right);
    map.moved(right + Vector::new(600.0, 0.0));
    map.moved(right);
    map.release(right);
    assert_eq!(map.card().rect().width, width);
    assert!((map.card().scroll - scroll).abs() < 1.0, "{} {scroll}", map.card().scroll);
}

#[test]
fn a_new_file_is_the_one_the_arrows_step_from() {
    let mut map = Map::new(2);
    map.cards.toggle(key(2));
    map.sync();
    let files = [key(0), key(1), key(2)];
    assert_eq!(map.cards.step(&files, -1), Some(key(1)));
}

#[test]
fn a_new_section_still_at_the_top_when_its_text_arrives() {
    let mut map = Map::new(2);
    map.cards.toggle(key(2));
    map.sync();
    map.files.push(file(2, &numbered("late", 60)));
    map.sync();
    let top = map.body().slot(&key(2)).expect("slot").top;
    assert_eq!(map.card().scroll, top);
}

#[test]
fn a_pointer_moving_over_a_filled_card_is_kept_from_the_map() {
    let mut map = Map::new(1);
    map.double_click(map.on((20.0, 10.0)));
    assert_eq!(map.moved(map.on((100.0, 100.0))), Outcome::Captured);
}

#[test]
fn a_file_gone_while_dragged_is_dropped_without_a_word() {
    let mut map = Map::new(2);
    map.press(map.on((20.0, HEAD + 10.0)));
    map.moved(map.on((-300.0, 200.0)));
    map.cards.drop_key(&key(0));
    map.sync();
    assert_eq!(map.release(map.on((-300.0, 200.0))), Outcome::Changed);
}

#[test]
fn long_prose_ends_in_an_ellipsis_and_loading_items_have_a_name() {
    let mut map = Map::new(1);
    let Key::File(repo, sha, _) = key(0) else { panic!("a file") };
    let pr = Key::Pr(repo, sha, 7);
    map.cards.toggle(pr.clone());
    map.sync();
    assert_eq!(map.body().slot(&pr).expect("slot").source.title, "PR #7");
    map.bodies.sync(&mut map.cards, &|_| SectionText::Prose {
        title: "a comment".into(),
        text: "word ".repeat(1000).into(),
        url: String::new(),
    });
    let line = &map.body().slot(&pr).expect("slot").source.text.lines()[0].text;
    assert!(line.ends_with('…'), "cut without a sign");
}

#[test]
fn no_private_text_in_debug_output() {
    let map = Map::new(1);
    let shown = format!("{:?}", map.bodies);
    assert!(!shown.contains("t0 line"), "private code in Debug");
}

#[test]
fn a_move_of_a_held_edge_wraps_only_what_shows_whatever_the_step() {
    for two in [false, true] {
        let (cards, bodies) = open(vec![vietnamese(0, 20_000)]);
        let mut map = Map::with(cards, bodies);
        let id = map.id();
        map.cards.get_mut(id).expect("card").two = two;
        map.bodies.reflow(&mut map.cards);
        map.cards.snap();
        // Somewhere in the middle of the file.
        let by = 5_000.0 * map.body().row_height();
        map.bodies.scroll_by(&mut map.cards, id, by);
        let width = map.card().rect().width;
        let edge = map.on((width - 3.0, 100.0));
        map.bodies.take_wrapped_rows();
        map.press(edge);
        let scroll = map.card().scroll;
        let height = map.body().height;
        for step in [8.0, -8.0, 40.0, 40.0, -200.0, 400.0, -150.0] {
            let to = edge + Vector::new(step, 0.0);
            map.moved(to);
            let wrapped = map.bodies.take_wrapped_rows();
            assert!(wrapped > 0 && wrapped < 300, "{two} {step}: {wrapped} rows");
            assert_eq!((map.card().scroll, map.body().height), (scroll, height));
        }
        map.release(edge);
        assert!(map.bodies.take_wrapped_rows() >= 10_000, "the whole file, once");
    }
}

#[test]
fn a_held_edge_keeps_the_line_at_the_top_in_view() {
    let mut map = Map::new(1);
    let at = map.on((100.0, 100.0));
    map.wheel(-7.0, at);
    let shown = |map: &Map| {
        let (slots, scroll) = map.body().shown(map.card().scroll);
        let wrapped = slots[0].wrapped.clone().expect("lines");
        let top = wrapped.visible(scroll / map.body().row_height() + 1e-3, 1e6).start;
        wrapped.rows()[top].left.expect("a line")
    };
    let line = shown(&map);
    let width = map.card().rect().width;
    let edge = map.on((width - 3.0, 100.0));
    map.press(edge);
    map.moved(edge + Vector::new(300.0, 0.0));
    assert_eq!(shown(&map), line);
    map.moved(edge + Vector::new(-60.0, 0.0));
    assert_eq!(shown(&map), line);
    map.release(edge);
    assert_eq!(shown(&map), line);
}

#[test]
fn what_is_held_is_told_to_whoever_draws() {
    let mut map = Map::new(3);
    let header = map.on((20.0, HEAD + 10.0));
    map.press(header);
    assert_eq!(map.drag.ghost(), None, "a press alone shows nothing");
    let to = map.on((-300.0, 200.0));
    assert_eq!(map.moved(to), Outcome::Changed);
    assert_eq!(map.drag.ghost(), Some(("f0.rs", to)));
    let Outcome::Look(out) = map.release(to) else { panic!("pulled out") };
    assert_eq!(map.drag.ghost(), None);

    // A second card pulled out, which lies over the first until that one is held.
    let above = map.cards.pull_out(&key(1), Some(Point::new(0.0, 700.0))).expect("pull out");
    map.sync();
    assert_eq!(stacked(&map.cards, None).last().map(|card| card.id), Some(above));

    let held = map.camera.to_screen(map.cards.get(out).expect("card").rect().position());
    map.now += Duration::from_secs(1);
    map.press(held + Vector::new(20.0, 10.0));
    assert_eq!(map.drag.lifted(), None);
    map.moved(held + Vector::new(20.0, 60.0));
    assert_eq!((map.drag.lifted(), map.drag.drop_target()), (Some(out), None));
    // Held over the others, it is drawn last, and the shared card shows it can take it.
    let last = stacked(&map.cards, map.drag.lifted()).last().map(|card| card.id);
    assert_eq!(last, Some(out));
    let over = map.on((100.0, 100.0));
    map.moved(over);
    assert_eq!(map.drag.drop_target(), Some(map.id()));
    map.release(over);
    assert_eq!((map.drag.lifted(), map.drag.drop_target()), (None, None));
}

#[test]
fn the_scrollbar_shows_the_place_and_can_be_dragged() {
    let mut map = Map::new(1);
    let bar = |map: &Map| scrollbar(map.card(), map.body()).expect("a bar");
    let at = |map: &Map, y: f32| {
        let bar = scrollbar(map.card(), map.body()).expect("a bar");
        map.on((bar.thumb.center_x(), y))
    };
    let first = bar(&map);
    assert_eq!(first.thumb.y, first.track.y);
    assert_eq!(map.zone(first.thumb.center_x(), first.thumb.y + 2.0), Some(Zone::Scrollbar));
    let width = map.card().rect().width;
    assert_eq!(map.zone(width - 3.0, 200.0), Some(Zone::Edge(Edge::Right)), "its own zone");

    let from = at(&map, first.thumb.y + 4.0);
    map.press(from);
    assert_eq!(map.card().scroll, 0.0, "taking the thumb moves nothing");
    assert_eq!(map.moved(at(&map, first.track.y + first.track.height + 500.0)), Outcome::Changed);
    assert_eq!(map.card().scroll, bar(&map).end);
    let thumb = bar(&map).thumb;
    assert!((thumb.y + thumb.height - first.track.y - first.track.height).abs() < 0.5);
    map.release(from);

    // A press beside the thumb brings it there.
    map.now += Duration::from_secs(1);
    map.press(at(&map, first.track.y + 1.0));
    assert_eq!(map.card().scroll, 0.0);

    let short = Map::with_patch("@@ -1 +1 @@\n one");
    assert_eq!(scrollbar(short.card(), short.body()), None);
}

#[test]
fn a_patch_that_is_not_there_cannot_be_copied() {
    let mut map = Map::new(1);
    map.bodies.sync(&mut map.cards, &|_| without_patch("u"));
    map.cards.snap();
    let copy = map.section_button(&Zone::Copy(key(0)));
    assert_eq!(map.click(copy), Outcome::Captured);
}

#[test]
fn a_pulled_out_card_says_the_path_and_a_renamed_file_its_old_one() {
    let mut map = Map::new(2);
    let mut renamed = (*map.files[1]).clone();
    renamed.old_path = Some("src/old.rs".into());
    map.files[1] = std::sync::Arc::new(renamed);
    map.sync();
    let info = |map: &Map, id: CardId, n: usize| {
        let slot = map.bodies.get(id).expect("body").slot(&key(n)).expect("slot");
        (slot.source.title.clone(), slot.info.clone())
    };
    let id = map.id();
    assert_eq!(info(&map, id, 0), ("src/f0.rs".into(), vec![]));
    let renamed_line = ("Đổi tên từ ", "src/old.rs".to_string());
    assert_eq!(info(&map, id, 1), ("src/f1.rs".into(), vec![renamed_line.clone()]));
    let out = map.cards.pull_out(&key(1), None).expect("pull out");
    map.sync();
    let path = ("", "src/f1.rs".to_string());
    assert_eq!(info(&map, out, 1).1, [path, renamed_line]);
    let slot = &map.bodies.get(out).expect("body").slots[0];
    assert_eq!(slot.head, 2.0 * INFO);
}

#[test]
fn a_divider_is_offered_only_beside_lines_that_show() {
    let mut map = Map::new(3);
    let id = map.id();
    map.cards.get_mut(id).expect("card").two = true;
    // Two files without a patch fill the frame; the diff of the third is below it.
    for file in &mut map.files[..2] {
        let mut without = (**file).clone();
        without.lines = None;
        *file = std::sync::Arc::new(without);
    }
    map.sync();
    let top = map.card().rect().y;
    map.cards.drag_edge(id, Edge::Bottom, Point::new(0.0, top + 150.0), view_of_the_world());
    map.bodies.reflow(&mut map.cards);
    map.cards.snap();
    assert!(map.body().slot(&key(2)).expect("slot").wrapped.is_some());
    let height = map.card().rect().height;
    assert!(!map.body().shows_columns(0.0, height), "{height}");
    let middle = map.card().rect().width / 2.0;
    assert_eq!(map.zone(middle, HEAD + SEC + 5.0), Some(Zone::Body));
}

fn view_of_the_world() -> Rectangle {
    Rectangle::new(Point::new(-5_000.0, -5_000.0), Size::new(10_000.0, 10_000.0))
}

/// The room the shown sections leave empty at the bottom of the card.
fn empty_below(map: &Map) -> f32 {
    let (slots, scroll) = map.body().shown(map.card().scroll);
    let end = slots.last().map_or(0.0, |slot| slot.top + slot.head + slot.body);
    (CardBody::view_height(map.card().rect().height) - (end - scroll)).max(0.0)
}

#[test]
fn a_frame_that_grows_at_the_end_shows_the_lines_above_not_empty_space() {
    for files in [1, 3] {
        let mut map = Map::new(1);
        if files == 3 {
            // Short files, so that the sections above are needed too.
            map = Map::new(3);
            map.files = (0..3).map(|n| file(n, &numbered("short", 6))).collect();
            map.sync();
        }
        let id = map.id();
        let top = map.card().rect().y;
        map.cards.drag_edge(id, Edge::Bottom, Point::new(0.0, top + 250.0), view_of_the_world());
        map.bodies.reflow(&mut map.cards);
        map.cards.snap();
        let at = map.on((100.0, 100.0));
        map.wheel(-10_000.0, at);
        let scroll = map.card().scroll;
        assert!(scroll > 0.0 && empty_below(&map) < 0.5, "{files}: {scroll}");
        let rect = map.card().rect();
        let edge = map.on((rect.width / 2.0, rect.height - 3.0));
        map.press(edge);
        map.moved(edge + Vector::new(0.0, 200.0));
        assert!(empty_below(&map) < 0.5, "{files}: {} px empty", empty_below(&map));
        // The place from the start of the drag is kept.
        map.moved(edge);
        map.release(edge);
        assert!((map.card().scroll - scroll).abs() < 1.0, "{} {scroll}", map.card().scroll);
    }
}

#[test]
fn the_label_counts_only_lines_that_are_there() {
    let mut map = Map::with_patch("@@ -1,2 +1,2 @@\n a\n b");
    let rect = map.card().rect();
    let edge = map.on((rect.width / 2.0, rect.height - 3.0));
    map.press(edge);
    map.moved(edge + Vector::new(0.0, 300.0));
    assert_eq!(map.label(), Some("Thấy 3 dòng"));
}

#[test]
fn the_label_takes_off_the_header_of_the_section_in_view() {
    let mut map = Map::new(2);
    let mut renamed = (*map.files[1]).clone();
    renamed.old_path = Some("src/old.rs".into());
    map.files[1] = std::sync::Arc::new(renamed);
    map.sync();
    let id = map.id();
    map.bodies.show(&mut map.cards, &key(1));
    map.cards.snap();
    let width = map.card().rect().width;
    let edge = map.on((width - 3.0, 100.0));
    map.press(edge);
    let body = map.bodies.get(id).expect("body");
    let room = CardBody::view_height(map.card().rect().height) - SEC - INFO;
    let lines = (room / body.row_height()).floor() as usize;
    assert_eq!(map.label(), Some(format!("Thấy {lines} dòng").as_str()));
}

#[test]
fn the_path_line_is_not_the_divider_it_covers() {
    let mut map = Map::new(2);
    let out = map.cards.pull_out(&key(1), None).expect("pull out");
    map.cards.get_mut(out).expect("card").two = true;
    map.sync();
    let card = map.cards.get(out).expect("card");
    let body = map.bodies.get(out).expect("body");
    let x = divider_x(card, body);
    assert_eq!(zone(card, body, 1.0, Point::new(x, HEAD + INFO / 2.0)), Some(Zone::Body));
    assert_eq!(zone(card, body, 1.0, Point::new(x, HEAD + INFO + 20.0)), Some(Zone::Divider));
}

#[test]
fn the_ghost_of_a_pull_request_shows_its_whole_title() {
    let mut map = Map::new(1);
    let Key::File(repo, sha, _) = key(0) else { panic!("a file") };
    map.cards.toggle(Key::Pr(repo, sha, 7));
    map.bodies.sync(&mut map.cards, &|_| SectionText::Prose {
        title: "Fix input/output errors".into(),
        text: "text".into(),
        url: String::new(),
    });
    map.cards.snap();
    map.files.clear();
    map.press(map.on((20.0, HEAD + 10.0)));
    map.moved(map.on((-300.0, 200.0)));
    assert_eq!(map.drag.ghost().map(|(name, _)| name), Some("Fix input/output errors"));
}
