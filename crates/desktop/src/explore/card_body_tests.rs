use git_canvas_core::browse::patch::parse_patch;
use git_canvas_core::browse::{FileDiff, FileStatus, LineKind, RepoId, Sha};
use iced::{Point, Size};

use super::*;

pub const VIEW: Size = Size { width: 1600.0, height: 900.0 };

pub fn key(n: usize) -> Key {
    let repo = RepoId::parse("a/b").expect("valid repo");
    let sha = Sha::parse(&"1".repeat(40)).expect("valid sha");
    Key::File(repo, sha, format!("src/f{n}.rs").into())
}

pub fn file(n: usize, patch: &str) -> Arc<FileDiff> {
    let lines = parse_patch(patch);
    let count = |kind| lines.iter().filter(|line| line.kind == kind).count() as u32;
    Arc::new(FileDiff {
        path: format!("src/f{n}.rs"),
        old_path: None,
        status: FileStatus::Modified,
        added: count(LineKind::Add),
        removed: count(LineKind::Remove),
        lines: Some(lines),
        url: format!("https://github.com/a/b/blob/main/src/f{n}.rs"),
    })
}

/// A patch of `lines` context lines, each naming `tag` and its number.
pub fn numbered(tag: &str, lines: usize) -> String {
    let mut patch = format!("@@ -1,{lines} +1,{lines} @@\n");
    for n in 0..lines {
        patch.push_str(&format!(" {tag} line {n} of the file with enough words to wrap\n"));
    }
    patch
}

pub fn details_of(files: Vec<Arc<FileDiff>>) -> impl Fn(&Key) -> SectionText {
    move |wanted| {
        let found = files.iter().enumerate().find(|(n, _)| key(*n) == *wanted);
        found.map_or(SectionText::Loading, |(_, file)| SectionText::Diff(Arc::clone(file)))
    }
}

/// `files` chosen on the shared card, which stands at (650, 0), laid out and at rest.
pub fn open(files: Vec<Arc<FileDiff>>) -> (Cards, CardBodies) {
    let mut cards = Cards::new();
    for n in 0..files.len() {
        cards.toggle(key(n));
    }
    cards.place(610.0, 0.0, VIEW);
    let mut bodies = CardBodies::default();
    bodies.sync(&mut cards, &details_of(files));
    cards.snap();
    (cards, bodies)
}

pub fn shared(cards: &Cards) -> &Card {
    cards.all().find(|card| card.shared).expect("a shared card")
}

/// The text of the line at the top of the shared card.
fn top_line(cards: &Cards, bodies: &CardBodies) -> String {
    let card = shared(cards);
    let body = bodies.get(card.id).expect("body");
    let (key, line, _) = body.anchor(card.scroll).expect("a section");
    let slot = body.slot(&key).expect("slot");
    slot.source.text.lines()[line.expect("a line")].text.clone()
}

fn two_files() -> (Cards, CardBodies) {
    open(vec![file(0, &numbered("alpha", 40)), file(1, &numbered("beta", 40))])
}

fn scroll_to_line(cards: &mut Cards, bodies: &mut CardBodies, slot: usize, line: usize) {
    let id = shared(cards).id;
    let body = bodies.get(id).expect("body");
    let slot = &body.slots[slot];
    let wrapped = slot.wrapped.as_ref().expect("lines");
    let row = wrapped.rows()[wrapped.row_of_line(line)];
    let to = slot.top + row.top as f32 * body.row_height();
    let by = to - shared(cards).scroll;
    bodies.scroll_by(cards, id, by);
}

#[test]
fn sections_stand_one_under_another_and_fold_to_their_header() {
    let (mut cards, mut bodies) = two_files();
    let id = shared(&cards).id;
    let body = bodies.get(id).expect("body");
    assert_eq!(body.slots[0].top, 0.0);
    assert_eq!(body.slots[1].top, SEC + body.slots[0].body);
    assert_eq!(body.height, 2.0 * SEC + body.slots[0].body + body.slots[1].body);
    cards.get_mut(id).expect("card").sections[0].folded = true;
    bodies.reflow(&mut cards);
    let body = bodies.get(id).expect("body");
    assert_eq!(body.slots[1].top, SEC);
}

#[test]
fn section_headers_stick_until_the_next_one_pushes_them_out() {
    let (cards, bodies) = two_files();
    let body = bodies.get(shared(&cards).id).expect("body");
    let [first, second] = [&body.slots[0], &body.slots[1]];
    assert_eq!(first.header_y(0.0), 0.0);
    assert_eq!(first.header_y(100.0), 0.0, "stuck at the top");
    assert_eq!(second.header_y(100.0), second.top - 100.0, "still below");
    assert_eq!(first.header_y(second.top - 10.0), -(SEC - 10.0), "pushed out");
    assert_eq!(second.header_y(second.top + 50.0), 0.0);
}

#[test]
fn the_top_line_stays_when_width_columns_divider_and_text_change() {
    let (mut cards, mut bodies) = two_files();
    let id = shared(&cards).id;
    scroll_to_line(&mut cards, &mut bodies, 1, 10);
    let top = top_line(&cards, &bodies);
    assert!(top.starts_with("beta line 9 "), "{top}");
    type Change = fn(&mut Cards, CardId);
    let changes: [Change; 6] = [
        |cards, id| {
            let to = Point::new(650.0 + 800.0, 0.0);
            let map = iced::Rectangle::new(Point::ORIGIN, Size::new(9000.0, 9000.0));
            cards.drag_edge(id, super::super::cards::Edge::Right, to, map);
        },
        |cards, id| cards.get_mut(id).expect("card").two = true,
        |cards, id| cards.get_mut(id).expect("card").split = 25.0,
        |cards, _| {
            cards.larger();
        },
        |cards, _| {
            cards.smaller();
            cards.smaller();
        },
        |cards, id| cards.get_mut(id).expect("card").two = false,
    ];
    for (step, change) in changes.iter().enumerate() {
        let before = bodies.get(id).expect("body").height;
        change(&mut cards, id);
        bodies.reflow(&mut cards);
        assert_eq!(top_line(&cards, &bodies), top, "change {step}");
        assert_ne!(bodies.get(id).expect("body").height, before, "change {step} rewrapped");
    }
}

#[test]
fn a_new_section_scrolls_into_view() {
    let files =
        vec![file(0, &numbered("alpha", 40)), file(1, &numbered("beta", 40))];
    let details = details_of(files.clone());
    let (mut cards, mut bodies) = open(files[..1].to_vec());
    let id = shared(&cards).id;
    cards.toggle(key(1));
    bodies.sync(&mut cards, &details);
    let body = bodies.get(id).expect("body");
    assert_eq!(shared(&cards).scroll, body.slots[1].top);
}

#[test]
fn scrolling_another_section_to_the_top_makes_it_the_current_one() {
    let (mut cards, mut bodies) = two_files();
    let id = shared(&cards).id;
    assert!(bodies.scroll_by(&mut cards, id, 1.0));
    assert_eq!(bodies.get(id).expect("body").current(), Some(&key(0)));
    scroll_to_line(&mut cards, &mut bodies, 1, 3);
    assert_eq!(bodies.get(id).expect("body").current(), Some(&key(1)));
    // The arrows count from the section at the top: the next of the second is the first.
    assert_eq!(cards.clone().step(&[], 1), Some(key(0)));
    bodies.show(&mut cards, &key(0));
    assert_eq!(shared(&cards).scroll, 0.0);
    assert_eq!(bodies.get(id).expect("body").current(), Some(&key(0)));
}

#[test]
fn scroll_stops_at_both_ends() {
    let (mut cards, mut bodies) = two_files();
    let id = shared(&cards).id;
    assert!(!bodies.scroll_by(&mut cards, id, -50.0));
    assert!(!bodies.scroll_by(&mut cards, id, f32::NAN));
    assert!(bodies.scroll_by(&mut cards, id, 1e9));
    let body = bodies.get(id).expect("body");
    let view = CardBody::view_height(shared(&cards).target().height);
    assert_eq!(shared(&cards).scroll, body.height - view);
}

#[test]
fn two_files_never_show_each_others_text() {
    let (mut cards, mut bodies) = two_files();
    let texts = |bodies: &CardBodies, cards: &Cards| -> Vec<Vec<String>> {
        let body = bodies.get(shared(cards).id).expect("body");
        body.slots
            .iter()
            .map(|slot| slot.source.text.lines().iter().map(|l| l.text.clone()).collect())
            .collect()
    };
    for (slot, tag) in texts(&bodies, &cards).iter().zip(["alpha", "beta"]) {
        assert!(slot[1..].iter().all(|line| line.starts_with(tag)), "{tag}");
    }
    // A newer reply for the same key replaces the old text.
    bodies.sync(
        &mut cards,
        &details_of(vec![file(0, &numbered("gamma", 4)), file(1, &numbered("beta", 40))]),
    );
    let now = texts(&bodies, &cards);
    assert!(now[0][1].starts_with("gamma"));
    assert!(now[1][1].starts_with("beta"));
}

#[test]
fn a_file_without_a_patch_says_so_and_keeps_its_link() {
    let mut cards = Cards::new();
    cards.toggle(key(0));
    let url = "https://github.com/a/b/blob/main/logo.png".to_string();
    let mut bodies = CardBodies::default();
    bodies.sync(&mut cards, &|_| SectionText::NoPatch { url: url.clone() });
    let body = bodies.get(shared(&cards).id).expect("body");
    let note = body.slots[0].source.note();
    assert_eq!(note, Some("GitHub không gửi nội dung thay đổi cho file này"));
    assert_eq!(body.slots[0].body, 2.0 * NOTE_ROW);
    assert_eq!(bodies.url(&key(0)), Some(url.as_str()));
    assert_eq!(bodies.copy_text(&key(0)), None);
}

#[test]
fn copy_gives_the_whole_patch_with_uncut_lines() {
    let long = "x".repeat(5000);
    let patch = format!("@@ -1,2 +1,2 @@ fn a\n \tkept\n-old\n+{long}\n\\ No newline at end of file");
    let (_, bodies) = open(vec![file(0, &patch)]);
    assert_eq!(bodies.copy_text(&key(0)), Some(format!("{patch}\n")));
}

#[test]
fn titles_and_prose_cannot_reorder_the_screen() {
    let mut cards = Cards::new();
    cards.toggle(key(0));
    let mut bodies = CardBodies::default();
    bodies.sync(&mut cards, &|_| SectionText::Prose {
        title: "a\u{202e}b\nc".into(),
        text: "one\u{2066}\u{7}\ttwo 👨\u{200d}👩\r\nthree".into(),
        url: String::new(),
    });
    let body = bodies.get(shared(&cards).id).expect("body");
    let source = &body.slots[0].source;
    assert_eq!(source.title, "a\u{fffd}b c");
    let lines: Vec<&str> = source.text.lines().iter().map(|l| l.text.as_str()).collect();
    assert_eq!(lines, ["one\u{fffd}\u{fffd} two 👨\u{200d}👩", "three"]);
}

#[test]
fn bodies_of_closed_cards_and_dropped_files_go() {
    let (mut cards, mut bodies) = two_files();
    let id = shared(&cards).id;
    cards.close(id);
    bodies.sync(&mut cards, &|_| SectionText::Loading);
    assert!(bodies.get(id).is_none());
    assert_eq!(bodies.url(&key(0)), None);
}
