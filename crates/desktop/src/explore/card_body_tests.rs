use git_canvas_core::browse::patch::parse_patch;
use git_canvas_core::browse::{FileDiff, FileStatus, LineKind, RepoId, Sha};
use iced::{Point, Rectangle, Size};

use super::super::cards::Edge;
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

/// A file GitHub sends no patch for.
pub fn without_patch(url: &str) -> SectionText {
    let bare = FileDiff { lines: None, url: url.into(), ..(*file(0, "")).clone() };
    SectionText::Diff(Arc::new(bare))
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
    bodies.sync(&mut cards, &|_| without_patch(&url));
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

/// Less than this of a row or header, in px, does not count as seen. Heights are multiples of
/// 0.2 px, so nothing ends right here, where rounding would decide.
const SLIVER: f32 = 1.1;

/// What shows of `slots` at `scroll`: each header and each row that starts a line, with its y
/// from the top of the body. What the sticky header covers is left out.
fn picture(slots: &[Slot], scroll: f32, view: f32, row: f32) -> Vec<(Key, Option<usize>, f32)> {
    let mut shown = Vec::new();
    for slot in slots {
        let header = slot.header_y(scroll);
        if header + slot.head > SLIVER && header < view - SLIVER {
            shown.push((slot.key.clone(), None, header));
        }
        let Some(wrapped) = &slot.wrapped else { continue };
        for line in wrapped.rows() {
            let y = slot.top + slot.head + line.top as f32 * row - scroll;
            let under = header + slot.head;
            if y + line.height as f32 * row > under + SLIVER && y < view - SLIVER {
                shown.push((slot.key.clone(), line.left.or(line.right), y));
            }
        }
    }
    shown
}

/// What the whole text, wrapped anew for the card as it is now, shows with `anchor` kept in
/// its place, as far as the end of the content lets it.
fn reference(card: &Card, body: &CardBody, anchor: Option<&Anchor>) -> Vec<(Key, Option<usize>, f32)> {
    let mut full = CardBody { text_px: body.text_px, width: body.width, ..CardBody::default() };
    for old in &body.slots {
        let columns = full.columns_for(card, &old.source);
        let wrapped = old.wrapped.is_some().then(|| Arc::new(Wrapped::new(&old.source.text, columns)));
        let tall = wrapped.as_ref().map_or(old.body, |w| w.height() as f32 * body.row_height());
        full.slots.push(Slot {
            key: old.key.clone(),
            folded: old.folded,
            source: Arc::clone(&old.source),
            wrapped,
            columns,
            info: old.info.clone(),
            top: full.height,
            head: old.head,
            body: tall,
        });
        full.height += old.head + tall;
    }
    let view = CardBody::view_height(card.target().height);
    let wanted = anchor.and_then(|anchor| full.scroll_to(anchor)).unwrap_or(0.0);
    let scroll = wanted.min(full.height - view).max(0.0);
    picture(&full.slots, scroll, view, full.row_height())
}

/// Compares what the card shows with the reference; `what` names the step.
fn shows_the_reference(cards: &Cards, bodies: &CardBodies, anchor: Option<&Anchor>, what: &str) {
    let card = shared(cards);
    let wanted = reference(card, bodies.get(card.id).expect("body"), anchor);
    shows(cards, bodies, &wanted, what);
}

/// What the shared card shows now.
fn scene(cards: &Cards, bodies: &CardBodies) -> Vec<(Key, Option<usize>, f32)> {
    let card = shared(cards);
    let body = bodies.get(card.id).expect("body");
    let view = CardBody::view_height(card.target().height);
    let (slots, scroll) = body.shown(card.scroll);
    picture(slots, scroll, view, body.row_height())
}

/// Checks that the card shows `wanted`; `what` names the step.
fn shows(
    cards: &Cards,
    bodies: &CardBodies,
    wanted: &[(Key, Option<usize>, f32)],
    what: &str,
) {
    let shown = scene(cards, bodies);
    let brief = |picture: &[(Key, Option<usize>, f32)]| {
        let name = |key: &Key| match key {
            Key::File(_, _, path) => path.to_string(),
            _ => String::new(),
        };
        let item = |(key, line, y): &(Key, Option<usize>, f32)| (name(key), *line, y.round());
        picture.iter().take(4).map(item).collect::<Vec<_>>()
    };
    let same = shown.len() == wanted.len()
        && shown.iter().zip(wanted).all(|(a, b)| {
            a.0 == b.0 && a.1 == b.1 && (a.2 - b.2).abs() < 0.5
        });
    assert!(same, "{what}: shows {:?}, not {:?}", brief(&shown), brief(wanted));
}

/// The map as large as any frame a test drags.
fn whole_world() -> Rectangle {
    Rectangle::new(Point::new(-9_000.0, -9_000.0), Size::new(20_000.0, 20_000.0))
}

fn drag_to_size(cards: &mut Cards, id: CardId, edge: Edge, width: f32, height: f32) {
    let corner = cards.get(id).expect("card").target().position();
    let to = Point::new(corner.x + width, corner.y + height);
    cards.drag_edge(id, edge, to, whole_world());
}

#[test]
fn an_edge_dragged_while_a_header_is_pushed_out_keeps_the_place() {
    let files = (0..3).map(|n| file(n, &numbered(&format!("f{n}"), 30))).collect();
    let (mut cards, mut bodies) = open(files);
    let id = shared(&cards).id;
    drag_to_size(&mut cards, id, Edge::Corner, 500.0, 300.0);
    bodies.reflow(&mut cards);
    for before in [2.0, 15.0, SEC - 1.0] {
        let next = bodies.get(id).expect("body").slots[1].top;
        let now = cards.get(id).expect("card").scroll;
        bodies.scroll_by(&mut cards, id, next - before - now);
        let anchor = bodies.get(id).expect("body").anchor(cards.get(id).expect("card").scroll);
        let first = scene(&cards, &bodies);
        bodies.hold(&cards, id);
        for width in [520.0, 900.0, 360.0, 500.0] {
            drag_to_size(&mut cards, id, Edge::Right, width, 0.0);
            bodies.reflow(&mut cards);
            let what = format!("{before} px of the file left, {width} wide");
            shows_the_reference(&cards, &bodies, anchor.as_ref(), &what);
        }
        // The reference counts on the anchor itself; this does not.
        shows(&cards, &bodies, &first, "back at the first width");
        bodies.release(&mut cards);
        shows(&cards, &bodies, &first, "released");
        cards.snap();
    }
}

/// A fixed sequence, so that a failure comes again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (self.0 >> 33) as usize % sides
    }
}

/// A file of up to 30 lines, short and long, added, removed and kept.
fn any_file(n: usize, dice: &mut Dice) -> Arc<FileDiff> {
    let mut patch = String::from("@@ -1,30 +1,30 @@\n");
    for line in 0..3 + dice.roll(28) {
        let sign = [" ", "+", "-"][dice.roll(3)];
        let words = "word ".repeat(dice.roll(30));
        patch.push_str(&format!("{sign}line {line} {words}\n"));
    }
    let mut made = (*file(n, &patch)).clone();
    match dice.roll(8) {
        0 => made.lines = None,
        1 => made.old_path = Some("src/old.rs".into()),
        _ => {}
    }
    Arc::new(made)
}

#[test]
fn every_step_of_any_drag_shows_what_a_full_layout_would() {
    for case in 0..250 {
        let dice = &mut Dice(case);
        let files = (0..1 + dice.roll(3)).map(|n| any_file(n, dice)).collect();
        let (mut cards, mut bodies) = open(files);
        let id = shared(&cards).id;
        let card = cards.get_mut(id).expect("card");
        card.two = dice.roll(3) == 0;
        if card.sections.len() > 1 && dice.roll(4) == 0 {
            card.sections[0].folded = true;
        }
        let (width, height) = (320 + dice.roll(600), 150 + dice.roll(450));
        drag_to_size(&mut cards, id, Edge::Corner, width as f32, height as f32);
        bodies.reflow(&mut cards);
        // Half the time near the end of a section, where its header is pushed out.
        let body = bodies.get(id).expect("body");
        let slot = &body.slots[dice.roll(body.slots.len())];
        let scroll = if dice.roll(2) == 0 {
            slot.top + slot.head + slot.body - dice.roll(60) as f32
        } else {
            dice.roll(body.height as usize + 1) as f32
        };
        let now = cards.get(id).expect("card").scroll;
        bodies.scroll_by(&mut cards, id, scroll - now);
        let at = cards.get(id).expect("card").scroll;
        let anchor = bodies.get(id).expect("body").anchor(at).filter(|_| at > 0.0);
        let first = scene(&cards, &bodies);
        let card = cards.get(id).expect("card");
        let (size, split) = (card.target().size(), card.split);
        bodies.hold(&cards, id);
        for step in 0..3 {
            let edge = [Edge::Right, Edge::Bottom, Edge::Corner];
            if cards.get(id).expect("card").two && dice.roll(4) == 0 {
                cards.get_mut(id).expect("card").split = (20 + dice.roll(61)) as f32;
            } else {
                let (width, height) = (320 + dice.roll(600), 150 + dice.roll(450));
                drag_to_size(&mut cards, id, edge[dice.roll(3)], width as f32, height as f32);
            }
            bodies.reflow(&mut cards);
            let what = format!("case {case}, step {step}");
            shows_the_reference(&cards, &bodies, anchor.as_ref(), &what);
        }
        // Half of the drags end where they began. The reference counts on the anchor itself;
        // what was there before the drag does not.
        let back = case % 2 == 0;
        if back {
            cards.get_mut(id).expect("card").split = split;
            drag_to_size(&mut cards, id, Edge::Corner, size.width, size.height);
            bodies.reflow(&mut cards);
            shows(&cards, &bodies, &first, &format!("case {case}, back"));
        }
        bodies.release(&mut cards);
        shows_the_reference(&cards, &bodies, anchor.as_ref(), &format!("case {case}, released"));
        if back {
            shows(&cards, &bodies, &first, &format!("case {case}, back and released"));
        }
    }
}
