//! The cards on the map, through real events.

use git_canvas_core::browse::RepoEntry;

use super::*;
use crate::explore::card_body::HEAD;
use crate::explore::card_zone::{header_buttons, section_buttons, Zone};
use crate::explore::cards::{Card, Edge};
use crate::theme::explore;
use keyboard::key::Named::{ArrowDown, Escape};

/// The files of a commit with three, all with lines to show.
fn three_texts(tree: &Tree) -> Vec<Key> {
    let commits = tree.nodes().iter().filter(|node| node.kind == Kind::Commit);
    let mut all = commits.map(|node| tree.files(&node.key)).filter(|files| files.len() == 3);
    let lines = |key: &Key| tree.get(key).is_some_and(|node| node.added > 0);
    all.find(|files| files.iter().all(lines)).expect("such a commit")
}

impl Drive {
    /// A map that knows what is in its commits.
    fn full(nodes: usize) -> Self {
        let (tree, commits) = sample(nodes);
        let mut map = Self::new(tree);
        map.known = Known { commits, stamp: 1 };
        map.rest();
        map
    }

    /// With the first `count` files of a commit with three chosen; returns the files.
    fn chose(count: usize) -> (Self, Vec<Key>) {
        let mut map = Self::full(60);
        map.focus();
        let files = three_texts(&map.tree);
        for (place, file) in files[..count].iter().enumerate() {
            let at = map.look_at(file);
            if place == 0 {
                map.click(at);
            } else {
                map.ctrl_click(at);
            }
        }
        let card = map.shared();
        map.centre(card.target().center(), 1.0);
        (map, files)
    }

    fn centre(&mut self, world: Point, scale: f32) {
        {
            let state = &mut *self.state.borrow_mut();
            state.camera.fly_to(world, MIDDLE, scale);
            state.camera.jump();
        }
        self.rest();
    }

    fn card(&self, at: usize) -> Card {
        self.state.borrow().cards.all().nth(at).expect("a card").clone()
    }

    fn shared(&self) -> Card {
        self.card(0)
    }

    fn count(&self) -> usize {
        self.state.borrow().cards.all().count()
    }

    /// A point `x`, `y` world px from the corner of a card, on screen.
    fn on_card(&self, card: &Card, x: f32, y: f32) -> Point {
        self.state.borrow().camera.to_screen(card.rect().position() + Vector::new(x, y))
    }

    /// Where a zone of a card is on screen.
    fn zone(&self, card: &Card, zone: &Zone) -> Point {
        let Size { width, height } = card.rect().size();
        let (x, y) = match zone {
            Zone::Header => (100.0, HEAD - 4.0),
            Zone::Body => (width / 2.0, height - 60.0),
            Zone::Edge(Edge::Right) => (width - 3.0, height / 2.0),
            Zone::Edge(_) => (width - 5.0, height - 5.0),
            Zone::Section(key) => (40.0, self.head(card, key) + 14.0),
            button => {
                let sections = card.sections.iter().filter(|_| card.shared).flat_map(|section| {
                    section_buttons(&section.key, width, self.head(card, &section.key))
                });
                let mut all = header_buttons(card).into_iter().chain(sections);
                let (_, rect) = all.find(|(other, _)| other == button).expect("such a button");
                (rect.center_x(), rect.center_y())
            }
        };
        self.on_card(card, x, y)
    }

    /// How far down a card the header of a section is.
    fn head(&self, card: &Card, key: &Key) -> f32 {
        let state = self.state.borrow();
        let body = state.bodies.get(card.id).expect("a body");
        HEAD + body.slot(key).expect("a section").header_y(card.scroll)
    }

    fn press_zone(&mut self, card: &Card, zone: &Zone) -> Vec<MapEvent> {
        let at = self.zone(card, zone);
        self.now += Duration::from_secs(1);
        self.click(at)
    }

    fn double_click(&mut self, at: Point) {
        self.now += Duration::from_secs(1);
        self.click(at);
        self.click(at);
    }

    fn drag(&mut self, from: Point, to: Point) {
        self.now += Duration::from_secs(1);
        self.mouse(mouse::Event::ButtonPressed(LEFT), from);
        self.move_to(from + (to - from) * 0.5);
        self.move_to(to);
    }

    fn drop_at(&mut self, at: Point) -> Vec<MapEvent> {
        self.mouse(mouse::Event::ButtonReleased(LEFT), at)
    }

    /// A refresh at the end of which GitHub no longer lists `gone`.
    fn refresh_without(&mut self, gone: &Key) {
        let repos = self.tree.nodes().iter().filter(|node| node.kind == Kind::Repo);
        let left = repos.filter(|node| node.key != *gone).map(|node| RepoEntry {
            id: node.key.repo().expect("a repository").clone(),
            private: node.private,
            url: node.url.clone(),
        });
        let left = left.collect();
        self.tree.set_repos(left);
        self.state.borrow_mut().prune(&self.tree);
        self.rest();
    }

    /// Whether all of `rect`, in world px, is on the map.
    fn sees(&self, rect: Rectangle) -> bool {
        let camera = self.state.borrow().camera;
        let end = rect.position() + Vector::new(rect.width, rect.height);
        let map = Rectangle::with_size(self.view).expand(0.5);
        [rect.position(), end].into_iter().all(|corner| map.contains(camera.to_screen(corner)))
    }
}

/// The words an operation is told, with the middle of each from the map's corner.
fn words(map: &mut Drive) -> Vec<(Point, String)> {
    let mut audit = Audit::default();
    map.with_ui(|ui, renderer, _| ui.operate(renderer, &mut audit));
    let window = Rectangle::new(Point::ORIGIN + OFFSET, map.view);
    assert!(audit.texts.iter().all(|(at, _)| at.is_within(&window)), "{:?}", audit.texts);
    audit.texts.into_iter().map(|(at, words)| (at.center() - OFFSET, words)).collect()
}

/// The place of the only words that read `wanted`.
fn only(words: &[(Point, String)], wanted: &str) -> Point {
    let mut found = words.iter().filter(|(_, words)| words == wanted);
    let (at, _) = found.next().unwrap_or_else(|| panic!("{wanted:?} is not in {words:?}"));
    assert!(found.next().is_none(), "{wanted:?} is there twice");
    *at
}

#[test]
fn the_words_on_a_card_are_told_where_they_are_seen() {
    let (mut map, files) = Drive::chose(3);
    // The card stands at the file that was chosen last.
    map.state.borrow_mut().command(&map.tree, Command::Show(files[0].clone()));
    map.rest();
    let card = map.shared();
    let told = words(&mut map);
    assert!(card.target().contains(map.state.borrow().camera.to_world(only(&told, "3 file"))));
    for (text, zone) in [
        ("Hai cột", Zone::Columns),
        ("↑", Zone::Prev),
        ("↓", Zone::Next),
        ("A−", Zone::Smaller),
        ("A+", Zone::Larger),
        ("⤢", Zone::Fill),
    ] {
        let place = map.zone(&card, &zone);
        assert!(only(&told, text).distance(place) < 0.5, "{text}");
    }
    // The header of the first section, with its own buttons.
    let on_card = |at: &Point| map.state.borrow().card_at(*at).map(|(_, zone)| zone);
    let title = map.tree.get(&files[0]).unwrap().title.clone();
    let zones: Vec<_> =
        told.iter().filter(|(_, text)| *text == title).filter_map(|(at, _)| on_card(at)).collect();
    assert_eq!(zones, [Zone::Section(files[0].clone())]);
    let copies = told.iter().filter(|(_, text)| text == "Chép");
    let zones: Vec<_> = copies.filter_map(|(at, _)| on_card(at)).collect();
    assert_eq!(zones[0], Zone::Copy(files[0].clone()));
    assert!(told.iter().any(|(at, text)| text.starts_with('+') && on_card(at) == Some(Zone::Header)));

    // The filled card is all there is to read.
    let root = map.tree.nodes()[0].title.clone();
    map.press_zone(&card, &Zone::Fill);
    map.rest();
    let told = words(&mut map);
    only(&told, "Thu lại");
    assert!(told.iter().all(|(_, text)| *text != root && text != "⤢"));

    // Too small for its header, a card still says the names.
    map.named(Escape);
    map.rest();
    map.centre(card.target().center(), 0.3);
    let told = words(&mut map);
    assert!(told.iter().all(|(_, text)| text != "⤢" && text != "Chép"));
    let name = title.rsplit('/').next().unwrap();
    let on_card = |at: &Point| map.state.borrow().card_at(*at).is_some();
    assert!(told.iter().any(|(at, text)| text == name && on_card(at)), "{told:?}");
}

#[test]
fn a_card_that_did_not_load_tells_why_and_how_to_try_again() {
    let mut map = Drive::full(60);
    let pr = map.first(Kind::Pr);
    let at = map.look_at(&pr);
    map.click(at);
    map.rest();
    map.centre(map.shared().target().center(), 1.0);
    let told = words(&mut map);
    only(&told, "GitHub tạm giới hạn đến 14:05");
    assert_eq!(map.click(only(&told, "Thử lại")), vec![MapEvent::Retry(pr)]);
}

/// A filled quad of this colour, in the map's last picture.
fn pixel(map: &mut Drive, at: Point) -> [u8; 3] {
    pixels(map, [at])[0]
}

/// Several from one picture, as each takes long to draw.
fn pixels<const N: usize>(map: &mut Drive, places: [Point; N]) -> [[u8; 3]; N] {
    let shot = map.draw();
    let width = (map.view.width + OFFSET.x) as usize;
    places.map(|at| {
        let at = at + OFFSET;
        let start = (at.y as usize * width + at.x as usize) * 4;
        [shot[start], shot[start + 1], shot[start + 2]]
    })
}

fn near(a: [u8; 3], b: iced::Color) -> bool {
    let b = [b.r, b.g, b.b].map(|part| (part * 255.0).round() as u8);
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3)
}

#[test]
fn a_clicked_file_shows_its_lines_on_a_card_over_the_nodes() {
    let (mut map, files) = Drive::chose(1);
    let card = map.shared();
    {
        let state = map.state.borrow();
        let slot = &state.bodies.get(card.id).expect("a body").slots[0];
        assert_eq!(slot.key, files[0]);
        assert!(slot.source.text.lines().len() > 3);
    }
    let node = map.first(Kind::Root);
    let under = map.state.borrow().layout()[map.tree.find(&node).unwrap()].unwrap();
    map.state.borrow_mut().cards.get_mut(card.id).unwrap().frame.jump_to(under.position() - Vector::new(100.0, 30.0));
    map.centre(under.center(), 1.0);
    let spot = MIDDLE;
    assert!(map.shared().rect().contains(map.state.borrow().camera.to_world(spot)));
    map.pointer = Point::new(-1.0, -1.0);
    let beside = map.on_card(&map.shared(), 60.0, HEAD - 5.0);
    assert!(near(pixel(&mut map, beside), explore::CARD_HEADER));
    // What is under the card cannot be reached through it.
    let selected = map.selected();
    assert_eq!(map.click(spot), vec![]);
    assert_eq!(map.selected(), selected);
}

#[test]
fn a_press_on_a_card_neither_pans_nor_hovers_the_map() {
    let (mut map, _) = Drive::chose(1);
    let before = map.state.borrow().camera.state();
    let from = map.zone(&map.shared(), &Zone::Body);
    map.drag(from, from + Vector::new(80.0, 40.0));
    map.drop_at(from + Vector::new(80.0, 40.0));
    map.rest();
    assert_eq!(map.state.borrow().camera.state(), before);
}

#[test]
fn the_wheel_scrolls_a_card_and_with_ctrl_zooms_the_map() {
    let (mut map, _) = Drive::chose(3);
    let at = map.zone(&map.shared(), &Zone::Body);
    let scale = map.scale();
    map.wheel(-1.0, at);
    map.rest();
    assert!(map.shared().scroll > 0.0);
    assert_eq!(map.scale(), scale);
    map.hold(keyboard::Modifiers::CTRL);
    map.wheel(1.0, at);
    map.rest();
    assert!(map.scale() > scale);
}

#[test]
fn the_fill_button_covers_the_map_and_gives_everything_back() {
    let (mut map, _) = Drive::chose(1);
    let camera = map.state.borrow().camera.state();
    let rect = map.shared().target();
    for by_key in [false, true] {
        map.press_zone(&map.shared(), &Zone::Fill);
        map.rest();
        let card = map.shared();
        let at = map.on_card(&card, 0.0, 0.0);
        assert!(card.frame.is_filled() && at.distance(Point::new(10.0, 10.0)) < 0.2, "{at:?}");
        assert!((map.scale() - 1.0).abs() < 1e-3);
        if by_key {
            map.named(Escape);
        } else {
            map.press_zone(&card, &Zone::Fill);
        }
        map.rest();
        assert!(!map.shared().frame.is_filled());
        assert_eq!(map.shared().target(), rect);
        assert_eq!(map.state.borrow().camera.state(), camera);
    }
}

#[test]
fn a_filled_card_that_closes_gives_the_camera_back() {
    let (mut map, _) = Drive::chose(1);
    let camera = map.state.borrow().camera.state();
    map.double_click(map.zone(&map.shared(), &Zone::Header));
    map.rest();
    assert!(map.shared().frame.is_filled());
    assert_ne!(map.state.borrow().camera.state(), camera);
    map.press_zone(&map.shared(), &Zone::Close);
    map.rest();
    assert_eq!(map.count(), 0);
    assert_eq!(map.state.borrow().camera.state(), camera);
}

#[test]
fn a_filled_card_that_a_refresh_closes_gives_the_camera_back() {
    // As the shared card, and as one that was pulled out of it.
    for pulled in [false, true] {
        let (mut map, files) = Drive::chose(2);
        if pulled {
            map.press_zone(&map.shared(), &Zone::PullOut(files[1].clone()));
            map.rest();
        }
        let camera = map.state.borrow().camera.state();
        let card = map.card(usize::from(pulled));
        map.press_zone(&card, &Zone::Fill);
        map.rest();
        assert_eq!(map.state.borrow().cards.filled(), Some(card.id));
        assert_ne!(map.state.borrow().camera.state(), camera);
        map.refresh_without(&Key::Repo(files[0].repo().unwrap().clone()));
        assert_eq!(map.count(), 0);
        assert_eq!(map.state.borrow().camera.state(), camera, "pulled out: {pulled}");
    }
}

#[test]
fn a_refresh_that_closes_only_the_filled_card_gives_the_camera_back_to_the_others() {
    let mut map = Drive::full(400);
    map.focus();
    // A file of the first repository, and one of the last.
    let mut files = map.tree.nodes().iter().filter(|node| node.kind == Kind::File);
    let stays = files.next().unwrap().key.clone();
    let goes = files.next_back().unwrap().key.clone();
    assert_ne!(stays.repo(), goes.repo());
    let at = map.look_at(&stays);
    map.click(at);
    let at = map.look_at(&goes);
    map.ctrl_click(at);
    map.centre(map.shared().target().center(), 1.0);
    map.press_zone(&map.shared(), &Zone::PullOut(goes.clone()));
    map.rest();
    let camera = map.state.borrow().camera.state();
    map.press_zone(&map.card(1), &Zone::Fill);
    map.rest();
    assert!(map.card(1).frame.is_filled());
    map.refresh_without(&Key::Repo(goes.repo().unwrap().clone()));
    assert_eq!(map.chosen(), [stays]);
    assert_eq!(map.state.borrow().camera.state(), camera);
}

#[test]
fn a_refresh_leaves_a_filled_card_that_stays_filled() {
    let (mut map, files) = Drive::chose(2);
    let at = map.on_card(&map.shared(), 0.0, 0.0);
    map.press_zone(&map.shared(), &Zone::Fill);
    map.rest();
    let other = map.tree.nodes().iter().filter(|node| node.kind == Kind::Repo);
    let other = other.map(|node| node.key.clone()).find(|key| key.repo() != files[0].repo());
    map.refresh_without(&other.expect("another repository"));
    assert!(map.shared().frame.is_filled());
    map.named(Escape);
    map.rest();
    assert!(map.on_card(&map.shared(), 0.0, 0.0).distance(at) < 0.5);
    assert_eq!(map.scale(), 1.0);
}

#[test]
fn the_card_is_in_view_after_a_fill_during_which_the_tree_changed() {
    let (mut map, files) = Drive::chose(1);
    let at = map.on_card(&map.shared(), 0.0, 0.0);
    map.press_zone(&map.shared(), &Zone::Fill);
    map.rest();
    // Closing what is above moves the file far up.
    let above: Vec<Key> = map
        .tree
        .nodes()
        .iter()
        .take_while(|node| node.key != files[0].commit().unwrap())
        .filter(|node| matches!(node.kind, Kind::Commit))
        .map(|node| node.key.clone())
        .collect();
    assert!(!above.is_empty());
    let before = map.shared().target();
    for key in &above {
        map.tree.set_open(key, false);
    }
    map.rest();
    assert_ne!(map.shared().target().position(), before.position());
    map.named(Escape);
    map.rest();
    assert!(map.on_card(&map.shared(), 0.0, 0.0).distance(at) < 0.5);
}

#[test]
fn a_section_is_pulled_out_by_hand_put_back_and_seen() {
    let (mut map, files) = Drive::chose(2);
    let shared = map.shared();
    let from = map.zone(&shared, &Zone::Section(files[1].clone()));
    let to = map.on_card(&shared, -200.0, 60.0);
    map.drag(from, to);
    let events = map.drop_at(to);
    assert!(events.contains(&MapEvent::Changed), "the sidebar marks it: {events:?}");
    map.rest();
    assert_eq!(map.count(), 2);
    let pulled = map.card(1);
    assert_eq!(pulled.sections[0].key, files[1]);
    assert!(map.sees(pulled.target()));
    map.press_zone(&pulled, &Zone::PutBack);
    map.rest();
    assert_eq!((map.count(), map.shared().sections.len()), (1, 2));

    // The button does the same, beside the shared card.
    map.press_zone(&map.shared(), &Zone::PullOut(files[1].clone()));
    map.rest();
    assert_eq!(map.count(), 2);
    assert!(map.sees(map.card(1).target()) && map.sees(map.shared().target()));
}

#[test]
fn pulling_out_ends_a_fill() {
    let (mut map, files) = Drive::chose(2);
    map.press_zone(&map.shared(), &Zone::Fill);
    map.rest();
    map.press_zone(&map.shared(), &Zone::PullOut(files[0].clone()));
    map.rest();
    assert_eq!(map.state.borrow().cards.filled(), None);
    assert!(map.sees(map.card(1).target()));
}

#[test]
fn escape_ends_a_drag_before_anything_else() {
    let (mut map, files) = Drive::chose(2);
    let shared = map.shared();
    // A section on its way out.
    let from = map.zone(&shared, &Zone::Section(files[1].clone()));
    let to = map.on_card(&shared, -200.0, 60.0);
    map.drag(from, to);
    map.named(Escape);
    map.drop_at(to);
    map.rest();
    assert_eq!((map.count(), map.chosen().len()), (1, 2));

    // An edge.
    let size = map.shared().target();
    let from = map.zone(&map.shared(), &Zone::Edge(Edge::Corner));
    map.drag(from, from - Vector::new(60.0, 40.0));
    assert_ne!(map.shared().target(), size);
    map.named(Escape);
    map.drop_at(from);
    map.rest();
    assert_eq!(map.shared().target(), size);

    // A card.
    map.press_zone(&map.shared(), &Zone::PullOut(files[1].clone()));
    map.rest();
    let place = map.card(1).target();
    let from = map.zone(&map.card(1), &Zone::Header);
    map.drag(from, from + Vector::new(30.0, 90.0));
    assert_ne!(map.card(1).target(), place);
    map.named(Escape);
    map.drop_at(from);
    map.rest();
    assert_eq!((map.card(1).target(), map.card(1).moved), (place, false));

    // The map.
    let root = map.at(&Key::Root);
    map.drag(Point::new(5.0, 695.0), Point::new(45.0, 660.0));
    assert!(map.at(&Key::Root).distance(root) > 20.0);
    map.named(Escape);
    map.drop_at(Point::new(45.0, 660.0));
    map.rest();
    assert!(map.at(&Key::Root).distance(root) < 0.5);
    assert_eq!(map.chosen().len(), 2);
}

#[test]
fn up_and_down_pressed_twice_quickly_move_two_files_and_the_card_stays() {
    let (mut map, files) = Drive::chose(1);
    let next = map.zone(&map.shared(), &Zone::Next);
    let at = map.on_card(&map.shared(), 0.0, 0.0);
    map.now += Duration::from_secs(1);
    let mut events = Vec::new();
    for _ in 0..2 {
        events.extend(map.mouse(mouse::Event::ButtonPressed(LEFT), next));
        events.extend(map.mouse(mouse::Event::ButtonReleased(LEFT), next));
        assert!(map.on_card(&map.shared(), 0.0, 0.0).distance(at) < 0.05);
    }
    assert!(events.contains(&MapEvent::Changed));
    map.rest();
    assert_eq!(map.chosen(), [files[2].clone()]);
    assert_eq!(map.selected(), Some(files[2].clone()));
    assert!(map.on_card(&map.shared(), 0.0, 0.0).distance(at) < 0.05);
    let state = map.state.borrow();
    let slot = &state.bodies.get(state.cards.all().next().unwrap().id).unwrap().slots[0];
    assert!(slot.key == files[2] && !slot.source.is_loading());
}

#[test]
fn with_several_files_up_and_down_go_from_section_to_section() {
    let (mut map, files) = Drive::chose(3);
    let id = map.shared().id;
    // Low enough that every section can be scrolled to the top.
    let from = map.zone(&map.shared(), &Zone::Edge(Edge::Corner));
    let low = map.on_card(&map.shared(), 560.0, 130.0);
    map.drag(from, low);
    map.drop_at(low);
    map.state.borrow_mut().command(&map.tree, Command::Show(files[0].clone()));
    map.rest();
    let camera = map.state.borrow().camera.state();
    // The section that is current, the one at the top, and how far it is from there.
    let seen = |map: &Drive| {
        let state = map.state.borrow();
        let card = state.cards.get(id).expect("the card");
        let body = state.bodies.get(id).expect("a body");
        let current = body.current().expect("a current section").clone();

        let top = body.top_slot(card.scroll).expect("a section").key.clone();
        (current.clone(), top, card.scroll - body.slot(&current).expect("a section").top)
    };
    let place = |at: usize| (files[at].clone(), files[at].clone(), 0.0);
    assert_eq!(seen(&map), place(0));
    for (zone, at) in [
        (Zone::Next, 1),
        (Zone::Next, 2),
        (Zone::Next, 0),
        (Zone::Prev, 2),
        (Zone::Prev, 1),
    ] {
        let events = map.press_zone(&map.shared(), &zone);
        assert_eq!(events, vec![], "nothing for the app but the change");
        map.rest();
        assert_eq!(seen(&map), place(at), "{zone:?} to {at}");
    }
    assert_eq!(map.chosen(), files, "all are still chosen");
    assert_eq!(map.state.borrow().camera.state(), camera, "the map stays");
}

#[test]
fn up_and_down_look_disabled_where_they_lead_nowhere() {
    /// Whether ↑ and ↓ look like the button that cannot make the text smaller still.
    fn off(map: &mut Drive, what: &str) -> bool {
        map.centre(map.shared().target().center(), 1.0);
        map.press_zone(&map.shared(), &Zone::Smaller);
        map.rest();
        map.pointer = Point::new(-1.0, -1.0);
        let card = map.shared();
        // The colour of each button, beside its label.
        let places = [Zone::Smaller, Zone::Larger, Zone::Prev, Zone::Next]
            .map(|zone| map.zone(&card, &zone) - Vector::new(8.0, 0.0));
        let [off, on, up, down] = pixels(map, places);
        assert_ne!(off, on, "{what}");
        assert_eq!(up, down, "{what}");
        assert!(up == off || up == on, "{what}: {up:?}");
        up == off
    }

    let mut map = Drive::full(60);
    let pr = map.first(Kind::Pr);
    let at = map.look_at(&pr);
    map.click(at);
    assert!(off(&mut map, "a pull request"));

    // One of three files, two of them, and one of two while the other has a card of its own.
    assert!(!off(&mut Drive::chose(1).0, "one of three"));
    let (mut map, files) = Drive::chose(2);
    assert!(!off(&mut map, "two of three"));
    map.press_zone(&map.shared(), &Zone::PullOut(files[1].clone()));
    map.rest();
    assert_eq!(map.count(), 2);
    assert!(off(&mut map, "the last one on the shared card"));

    // The only file of its commit.
    let mut map = Drive::full(60);
    let file = three_texts(&map.tree)[0].clone();
    let commit = file.commit().expect("a commit");
    let at = map.known.commits.iter().position(|(repo, sha, _)| {
        Key::Commit(repo.clone(), sha.clone()) == commit
    });
    let (repo, sha, detail) = map.known.commits[at.expect("known")].clone();
    let mut alone = (*detail).clone();
    alone.files.truncate(1);
    map.tree.set_detail(&repo, &sha, &alone);
    let at = map.look_at(&file);
    map.click(at);
    assert!(off(&mut map, "the only file"));
    let next = map.press_zone(&map.shared(), &Zone::Next);
    assert_eq!((next, map.selected()), (vec![], Some(file)));
}

#[test]
fn a_press_of_any_button_stops_a_map_that_glides_also_on_a_card() {
    use mouse::Button::{Back, Middle, Other, Right};
    for on_card in [false, true] {
        for button in [LEFT, Right, Middle, Back, Other(9)] {
            let (mut map, _) = Drive::chose(1);
            let root = |map: &Drive| map.at(&Key::Root);
            let from = Point::new(60.0, 640.0);
            map.drag(from, from + Vector::new(80.0, 0.0));
            map.frame();
            map.move_to(from + Vector::new(120.0, 0.0));
            map.drop_at(from + Vector::new(120.0, 0.0));
            let before = root(&map);
            map.frames(2);
            assert!(root(&map).distance(before) > 1.0, "it glides");
            let at = if on_card { map.zone(&map.shared(), &Zone::Body) } else { from };
            map.mouse(mouse::Event::ButtonPressed(button), at);
            let before = root(&map);
            map.frames(10);
            let moved = root(&map).distance(before);
            assert!(moved < 0.01, "{button:?}, on a card: {on_card}: {moved}");
        }
    }
}

#[test]
fn automatic_size_brings_the_card_back_into_view() {
    let (mut map, _) = Drive::chose(3);
    let from = map.zone(&map.shared(), &Zone::Edge(Edge::Corner));
    map.drag(from, Point::new(995.0, 695.0));
    map.drop_at(Point::new(995.0, 695.0));
    let card = map.shared();
    let grown = card.target();
    // Only its lower right corner is left on the map.
    let corner = grown.position() + Vector::new(grown.width, grown.height);
    map.centre(corner + Vector::new(300.0, 250.0), 1.0);
    let at = map.zone(&map.shared(), &Zone::Edge(Edge::Corner));
    map.double_click(at);
    map.rest();
    let small = map.shared().target();
    assert!(small.width < grown.width);
    assert!(map.sees(small));
}

#[test]
fn a_card_that_gets_its_text_later_is_brought_into_view_whole() {
    let mut map = Drive::full(60);
    let known = std::mem::take(&mut map.known);
    let files = three_texts(&map.tree);
    let at = map.look_at(&files[0]);
    map.click(at);
    map.rest();
    let small = map.shared().target();
    map.known = Known { stamp: 2, ..known };
    map.rest();
    let card = map.shared().target();
    assert!(card.height > small.height);
    let node = map.state.borrow().layout()[map.tree.find(&files[0]).unwrap()].unwrap();
    assert!(map.sees(card) && map.sees(node));

    // Not once the person has moved the map.
    let mut map = Drive::full(60);
    let known = std::mem::take(&mut map.known);
    let at = map.look_at(&files[0]);
    map.click(at);
    map.rest();
    map.drag(Point::new(5.0, 695.0), Point::new(200.0, 500.0));
    map.drop_at(Point::new(200.0, 500.0));
    map.rest();
    let camera = map.state.borrow().camera.state();
    map.known = Known { stamp: 2, ..known };
    map.rest();
    assert_eq!(map.state.borrow().camera.state(), camera);
}

#[test]
fn every_chosen_file_is_joined_to_its_card_from_the_node_that_shows_it() {
    let (mut map, files) = Drive::chose(2);
    let ends = |map: &Drive| -> Vec<[Point; 2]> {
        let state = map.state.borrow();
        Scene::new(&map.tree, &state, map.view, None).links()
    };
    let right = |map: &Drive, key: &Key| {
        let node = map.state.borrow().layout()[map.tree.find(key).unwrap()].unwrap();
        let at = Point::new(node.x + node.width, node.center_y());
        map.state.borrow().camera.to_screen(at)
    };
    let links = ends(&map);
    assert_eq!(links.len(), 2);
    let card = map.shared().rect();
    let camera = map.state.borrow().camera;
    for (link, file) in links.iter().zip(&files) {
        assert!(link[0].distance(right(&map, file)) < 0.05);
        let end = camera.to_world(link[1]);
        assert!((end.x - card.x).abs() < 0.05);
        assert!(end.y >= card.y + 17.9 && end.y <= card.y + card.height - 15.9);
    }
    // Both now come from the closed commit, as one line.
    let commit = files[0].commit().unwrap();
    map.tree.set_open(&commit, false);
    map.rest();
    assert_eq!(map.chosen().len(), 2);
    let links = ends(&map);
    assert_eq!(links.len(), 1);
    assert!(links[0][0].distance(right(&map, &commit)) < 0.05);

    // A card of its own has a line of its own.
    map.tree.set_open(&commit, true);
    map.rest();
    map.centre(map.shared().target().center(), 1.0);
    map.press_zone(&map.shared(), &Zone::PullOut(files[0].clone()));
    map.rest();
    let links = ends(&map);
    assert_eq!(links.len(), 2);
    assert!((links[0][1].x - links[1][1].x).abs() > 20.0);
    let with = map.draw();
    map.state.borrow_mut().cards.retain(|_| false);
    assert_ne!(with, map.draw());
}

#[test]
fn copy_open_and_retry_are_told_to_the_app() {
    let (mut map, files) = Drive::chose(1);
    map.state.borrow_mut().cards.toggle(files[1].clone());
    map.known.stamp += 1;
    map.rest();
    map.centre(map.shared().target().center(), 1.0);
    let events = map.press_zone(&map.shared(), &Zone::Copy(files[0].clone()));
    assert_eq!(events, vec![MapEvent::Copy(files[0].clone())]);
    let text = map.state.borrow().copy_text(&files[0]).expect("a patch");
    assert!(text.lines().count() > 3);
    let events = map.press_zone(&map.shared(), &Zone::Open(files[0].clone()));
    let [MapEvent::OpenUrl(url)] = &events[..] else { panic!("{events:?}") };
    assert!(url.starts_with("https://github.com/"));

    // The text of a pull request that did not come.
    let mut map = Drive::full(60);
    let pr = map.first(Kind::Pr);
    let at = map.look_at(&pr);
    map.click(at);
    map.rest();
    map.centre(map.shared().target().center(), 1.0);
    let card = map.shared();
    {
        let state = map.state.borrow();
        let slot = &state.bodies.get(card.id).unwrap().slots[0];
        assert_eq!(slot.source.note(), Some("GitHub tạm giới hạn đến 14:05"));
    }
    let retry = map.on_card(&card, 30.0, map.head(&card, &pr) + 29.0 + 30.0);
    assert_eq!(map.click(retry), vec![MapEvent::Retry(pr)]);
}

#[test]
fn a_refusal_is_told() {
    let (mut map, files) = Drive::chose(1);
    let from = map.zone(&map.shared(), &Zone::Section(files[0].clone()));
    let to = map.on_card(&map.shared(), -100.0, 40.0);
    map.drag(from, to);
    let events = map.drop_at(to);
    assert!(matches!(events[..], [MapEvent::Notice(_), ..]), "{events:?}");
}

#[test]
fn a_file_shown_on_the_filled_card_scrolls_there_and_another_card_ends_the_fill() {
    let (mut map, files) = Drive::chose(3);
    map.press_zone(&map.shared(), &Zone::PullOut(files[2].clone()));
    map.rest();
    map.centre(map.shared().target().center(), 1.0);
    // Enough text that the second file starts below the first page.
    map.view = Size::new(1000.0, 200.0);
    map.rest();
    map.press_zone(&map.shared(), &Zone::Fill);
    map.rest();
    let id = map.shared().id;
    map.state.borrow_mut().command(&map.tree, Command::Show(files[1].clone()));
    map.rest();
    assert_eq!(map.state.borrow().cards.filled(), Some(id));
    assert!(map.shared().scroll > 0.0);
    map.view = VIEW;
    map.state.borrow_mut().command(&map.tree, Command::Show(files[2].clone()));
    map.rest();
    assert_eq!(map.state.borrow().cards.filled(), None);
    assert!(map.sees(map.card(1).target()));
}

#[test]
fn a_filled_card_leaves_what_is_beside_the_map_alone() {
    let (mut map, _) = Drive::chose(1);
    map.press_zone(&map.shared(), &Zone::Fill);
    map.rest();
    let beside = Point::new(-100.0, 200.0);
    map.click(beside);
    map.wheel(3.0, beside);
    assert!(map.shared().frame.is_filled());
    // The press took the focus along.
    map.named(Escape);
    assert!(map.shared().frame.is_filled());
}

#[test]
fn keys_wait_while_something_lies_over_the_map() {
    let (mut map, files) = Drive::chose(1);
    map.awake = false;
    map.named(Escape);
    map.named(ArrowDown);
    assert_eq!((map.chosen(), map.selected()), (vec![files[0].clone()], Some(files[0].clone())));
    map.awake = true;
    map.named(Escape);
    assert_eq!(map.chosen(), vec![]);
}

#[test]
fn ctrl_plus_grows_the_text_only_with_the_focus_on_a_card() {
    let (mut map, _) = Drive::chose(1);
    let size = |map: &Drive| map.state.borrow().cards.text_px();
    let start = size(&map);
    map.hold(keyboard::Modifiers::CTRL);
    map.letter("+");
    assert_eq!(size(&map), start, "the last press was on the map");
    map.hold(keyboard::Modifiers::empty());
    map.press_zone(&map.shared(), &Zone::Body);
    map.hold(keyboard::Modifiers::CTRL);
    map.letter("+");
    assert!(size(&map) > start);
    map.with_ui(|ui, renderer, _| {
        ui.operate(renderer, &mut operation::focusable::unfocus::<()>());
    });
    let now = size(&map);
    map.letter("+");
    assert_eq!(size(&map), now);
}

#[test]
fn a_held_card_keeps_the_map_from_being_told_at_rest() {
    let (mut map, files) = Drive::chose(2);
    map.press_zone(&map.shared(), &Zone::PullOut(files[1].clone()));
    map.rest();
    let from = map.zone(&map.card(1), &Zone::Header);
    map.drag(from, from + Vector::new(20.0, 60.0));
    for _ in 0..60 {
        assert_eq!(map.frame(), vec![]);
    }
    map.drop_at(from + Vector::new(20.0, 60.0));
    let mut told = false;
    for _ in 0..60 {
        told |= map.frame().contains(&MapEvent::Changed);
    }
    assert!(told);
}

#[test]
fn the_card_is_in_view_after_a_fill_during_which_the_map_became_smaller() {
    let (mut map, _) = Drive::chose(1);
    // The card is in the lower right corner of the map.
    let card = map.shared().target();
    map.centre(card.center() - Vector::new(280.0, 150.0), 1.0);
    assert!(map.sees(card));
    map.press_zone(&map.shared(), &Zone::Fill);
    map.rest();
    map.view = Size::new(620.0, 460.0);
    map.rest();
    map.named(Escape);
    map.rest();
    assert!(map.sees(map.shared().target()));
}

#[test]
fn what_a_reload_took_from_the_tree_is_still_found_on_its_card() {
    let (mut map, files) = Drive::chose(2);
    let repo = Key::Repo(files[0].repo().unwrap().clone());
    map.tree.set_open(&repo, false);
    map.tree.set_branch(&repo, Branch::NotLoaded);
    map.rest();
    assert!(map.tree.find(&files[1]).is_none());
    map.centre(Point::new(-3000.0, -3000.0), 1.0);
    map.state.borrow_mut().command(&map.tree, Command::Show(files[1].clone()));
    map.rest();
    assert!(map.sees(map.shared().target()));
    // The lights and the arrow keys take no harm.
    map.named(ArrowDown);
    map.draw();
}

#[test]
fn a_file_shown_from_the_list_scrolls_into_view_on_its_card() {
    let (mut map, files) = Drive::chose(3);
    let id = map.shared().id;
    // Larger text, so that there is enough below the second file to scroll it to the top.
    map.press_zone(&map.shared(), &Zone::Larger);
    map.rest();
    map.press_zone(&map.shared(), &Zone::Larger);
    map.rest();
    map.state.borrow_mut().command(&map.tree, Command::Show(files[0].clone()));
    map.rest();
    assert_eq!(map.shared().scroll, 0.0);
    map.state.borrow_mut().command(&map.tree, Command::Show(files[1].clone()));
    map.rest();
    let state = map.state.borrow();
    let card = state.cards.get(id).unwrap();
    assert!(card.scroll > 0.0);
    assert_eq!(state.bodies.get(id).unwrap().top_slot(card.scroll).unwrap().key, files[1]);
}

/// The shell grows a panel over the map, which is laid out once at its size in the end.
#[test]
fn a_map_seen_in_part_draws_that_part_and_nothing_outside() {
    use iced::advanced::renderer::Headless as _;
    let (map, _) = Drive::chose(2);
    let view = MapView {
        tree: &map.tree,
        state: &map.state,
        details: &map.known,
        still: false,
        awake: true,
        still_in_software: false,
        now: Some(map.now),
    };
    let mut view: Element<'_, MapEvent> = Element::new(view);
    let mut renderer = theme::test_renderer(13.0);
    let mut tree = WidgetTree::new(view.as_widget());
    let limits = layout::Limits::new(Size::ZERO, VIEW);
    let node = view.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let mut shot = |seen: &Rectangle| {
        iced::advanced::Renderer::reset(&mut renderer, Rectangle::with_size(VIEW));
        let style = renderer::Style { text_color: theme::role::LABEL };
        let (theme, none) = (theme::dark_theme(), mouse::Cursor::Unavailable);
        view.as_widget().draw(&tree, &mut renderer, &theme, &style, Layout::new(&node), none, seen);
        let size = Size::new(VIEW.width as u32, VIEW.height as u32);
        theme::skia(&mut renderer).screenshot(size, 1.0, iced::Color::BLACK)
    };
    let part = Rectangle::new(Point::new(0.0, 0.0), Size::new(520.0, 380.0));
    let (whole, cut) = (shot(&Rectangle::with_size(VIEW)), shot(&part));
    let (mut inside, mut outside) = (0, 0);
    for (at, (whole, cut)) in whole.chunks(4).zip(cut.chunks(4)).enumerate() {
        let (x, y) = (at % VIEW.width as usize, at / VIEW.width as usize);
        if x < 520 && y < 380 {
            let off = whole.iter().zip(cut).map(|(a, b)| a.abs_diff(*b)).max();
            // Under a mask the edges of slanted lines are rounded another way.
            assert!(off <= Some(8), "at {x}, {y}: {whole:?} {cut:?}");
            inside += usize::from(cut[..3] != [0, 0, 0]);
        } else {
            assert_eq!(cut[..3], [0, 0, 0], "at {x}, {y}");
            outside += usize::from(whole[..3] != [0, 0, 0]);
        }
    }
    assert!(inside > 1000 && outside > 1000, "there was something to cut: {inside}, {outside}");
}

/// Writes pictures for the eye to the folder named by `EXPLORE_PNG_DIR`.
#[test]
#[ignore = "checks nothing by itself; run it with EXPLORE_PNG_DIR set"]
fn pictures_of_the_cards() {
    let folder = std::env::var_os("EXPLORE_PNG_DIR").expect("EXPLORE_PNG_DIR");
    let folder = std::path::PathBuf::from(folder);
    let save = |map: &mut Drive, name: &str| {
        let rgba = map.draw();
        let size = (map.view.width + OFFSET.x, map.view.height + OFFSET.y);
        let picture = image::RgbaImage::from_raw(size.0 as u32, size.1 as u32, rgba);
        picture.expect("a whole picture").save(folder.join(name)).expect("saved");
    };
    let mut map = Drive::full(60);
    map.view = Size::new(1360.0, 860.0);
    map.focus();
    let files = three_texts(&map.tree);
    for (place, file) in files.iter().enumerate() {
        let at = map.look_at(file);
        if place == 0 {
            map.click(at);
        } else {
            map.ctrl_click(at);
        }
    }
    map.state.borrow_mut().command(&map.tree, Command::Show(files[0].clone()));
    map.rest();
    save(&mut map, "cards-shared.png");
    map.press_zone(&map.shared(), &Zone::PullOut(files[1].clone()));
    map.rest();
    save(&mut map, "cards-pulled.png");
    let from = map.zone(&map.shared(), &Zone::Section(files[2].clone()));
    map.drag(from, from + Vector::new(-140.0, 60.0));
    save(&mut map, "cards-ghost.png");
    map.named(Escape);
    map.drop_at(from);
    map.press_zone(&map.shared(), &Zone::Fill);
    map.rest();
    save(&mut map, "cards-filled.png");
}

#[test]
fn strange_sizes_of_the_map_do_no_harm_to_a_filled_card() {
    let (mut map, _) = Drive::chose(2);
    map.press_zone(&map.shared(), &Zone::Fill);
    for (width, height) in [(0.0, 0.0), (1.0, 1.0), (15.0, 400.0), (400.0, 15.0), (30.0, 60.0)] {
        map.view = Size::new(width, height);
        map.rest();
        if width >= 1.0 {
            map.draw();
        }
        map.click(Point::new(width / 2.0, height / 2.0));
        map.wheel(-1.0, Point::new(width / 2.0, height / 2.0));
    }
    let (mut map, _) = Drive::chose(2);
    map.press_zone(&map.shared(), &Zone::Fill);
    map.view = Size::ZERO;
    map.rest();
    map.view = Size::new(820.0, 610.0);
    map.rest();
    let rect = map.shared().rect();
    assert!((rect.width - 800.0).abs() < 0.1 && (rect.height - 590.0).abs() < 0.1, "{rect:?}");
    assert!(map.on_card(&map.shared(), 0.0, 0.0).distance(Point::new(10.0, 10.0)) < 0.2);
}
