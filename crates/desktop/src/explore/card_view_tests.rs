use std::cell::RefCell;
use std::sync::Arc;

use git_canvas_core::browse::FileDiff;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::mouse::{self, ScrollDelta};
use iced::{Element, Event, Length, Theme};

use super::*;
use crate::explore::card_body::tests::{
    details_of, file, key, numbered, open, shared, without_patch, VIEW,
};
use crate::explore::card_above::draw_above;
use crate::explore::card_body::{CardBodies, SectionText, HEAD, INFO, SEC};
use crate::explore::card_zone::scrollbar;
use crate::explore::key::Key;
use crate::explore::card_input::{handle, CardDrag, Outcome};
use crate::explore::card_zone::{hover, stacked};
use crate::explore::cards::Cards;
use crate::explore::shaped::ShapedText;
use crate::glass::{composite_over, contrast_ratio};
use crate::widgets::test_rig::{Rig, Shot};

struct State {
    cards: Cards,
    bodies: CardBodies,
    camera: Camera,
    drag: CardDrag,
    texts: ShapedText,
    /// What the map knows, for the sync after every change.
    files: Vec<Arc<FileDiff>>,
}

/// The part of the map widget the cards need.
struct Host<'a>(&'a RefCell<State>);

impl Widget<Outcome, Theme, Renderer> for Host<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Outcome>,
        _: &Rectangle,
    ) {
        let state = &mut *self.0.borrow_mut();
        let at = cursor.position_from(layout.position());
        let outcome = handle(
            event,
            at,
            std::time::Instant::now(),
            &mut state.cards,
            &mut state.bodies,
            &state.camera,
            layout.bounds().size(),
            &mut state.drag,
        );
        if outcome != Outcome::Ignored {
            // As the map does.
            if matches!(outcome, Outcome::Changed | Outcome::Look(_)) {
                let details = details_of(state.files.clone());
                state.bodies.sync(&mut state.cards, &details);
            }
            state.cards.snap();
            shell.request_redraw();
            shell.publish(outcome);
        }
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
    ) {
        let state = self.0.borrow();
        let State { cards, bodies, camera, drag, texts, .. } = &*state;
        let bounds = layout.bounds();
        let under = cursor
            .position_from(bounds.position())
            .and_then(|at| hover(cards, bodies, camera, bounds.size(), at));
        for card in stacked(cards, drag.lifted()) {
            let Some(body) = bodies.get(card.id) else { continue };
            let zone = under.as_ref().filter(|(id, _)| *id == card.id).map(|(_, zone)| zone);
            let origin = Vector::new(bounds.x, bounds.y);
            let look = Look { camera, texts, origin, clip: bounds, hover: zone, drag };
            draw(renderer, card, body, look);
        }
        draw_above(renderer, drag, texts, Vector::new(bounds.x, bounds.y), bounds);
    }
}

fn state(files: Vec<Arc<FileDiff>>) -> RefCell<State> {
    let (cards, bodies) = open(files.clone());
    let mut camera = Camera::new();
    // The card stands at (650, 0); bring it into a smaller window.
    camera.pan(Vector::new(-630.0, 20.0));
    let (drag, texts) = (CardDrag::default(), ShapedText::new());
    RefCell::new(State { cards, bodies, camera, drag, texts, files })
}

fn view(state: &RefCell<State>) -> Element<'_, Outcome> {
    Element::new(Host(state))
}

fn shot(rig: &mut Rig, state: &RefCell<State>) -> Shot {
    rig.frame(0, view(state))
}

fn shaped(state: &RefCell<State>) -> usize {
    state.borrow().texts.len()
}

const PATCH: &str = "@@ -10,6 +10,7 @@ impl App {
 fn finish_sync(&mut self, result: SyncResult) -> Task<Message> {
-    self.status = Status::Idle;
+    self.status = Status::from_result(&result, self.last_good_sync);
+    self.toasts.retain(|toast| toast.kind != ToastKind::Progress);
 if let Err(error) = result {
     // Tiếng Việt có dấu, 漢字 và 👨\u{200d}👩 vẫn đứng đúng chỗ trên một dòng rất dài.
-        return self.fail(error);
+        return self.fail_and_keep_view(error, self.selected_day);
\\ No newline at end of file";

#[test]
fn only_the_visible_rows_of_a_large_file_are_shaped() {
    let state = state(vec![file(0, &numbered("big", 20_000))]);
    let mut rig = Rig::new(800.0, 600.0);
    shot(&mut rig, &state);
    let first = shaped(&state);
    // 400 px of card hold under 20 rows of 18.6 px: two numbers and one or two pieces each,
    // and the labels.
    assert!((20..120).contains(&first), "{first}");
    {
        let state = &mut *state.borrow_mut();
        let id = shared(&state.cards).id;
        state.bodies.scroll_by(&mut state.cards, id, 100_000.0);
    }
    shot(&mut rig, &state);
    assert!(shaped(&state) - first < 100, "{}", shaped(&state));
}

#[test]
fn a_new_text_for_a_file_never_shows_the_old_one() {
    let mut rig = Rig::new(800.0, 600.0);
    let reused = state(vec![file(0, "@@ -1 +1 @@\n alpha alpha")]);
    let before = shot(&mut rig, &reused);
    {
        let state = &mut *reused.borrow_mut();
        let newer = details_of(vec![file(0, "@@ -1 +1 @@\n gamma gamma")]);
        state.bodies.sync(&mut state.cards, &newer);
    }
    let after = shot(&mut rig, &reused);
    assert_ne!(before.pixels(), after.pixels());
    let fresh = state(vec![file(0, "@@ -1 +1 @@\n gamma gamma")]);
    let mut other = Rig::new(800.0, 600.0);
    assert!(shot(&mut other, &fresh).pixels() == after.pixels());
}

#[test]
fn the_wheel_and_the_buttons_work_through_a_widget() {
    let state = state(vec![file(0, &numbered("alpha", 80))]);
    let mut rig = Rig::new(800.0, 600.0);
    let before = shot(&mut rig, &state);
    rig.point(200.0, 200.0);
    let delta = ScrollDelta::Lines { x: 0.0, y: -2.0 };
    let wheel = Event::Mouse(mouse::Event::WheelScrolled { delta });
    let (messages, asks) = rig.send(view(&state), &[wheel]);
    assert_eq!((messages, asks), (vec![Outcome::Changed], true));
    let after = shot(&mut rig, &state);
    assert_ne!(before.pixels(), after.pixels());
    assert!(!after.asks, "at rest nothing asks for frames");
}

#[test]
fn a_tiny_or_empty_map_draws_without_a_panic() {
    let state = state(vec![file(0, PATCH)]);
    {
        let state = &mut *state.borrow_mut();
        let id = shared(&state.cards).id;
        state.cards.fill(id, Size::ZERO);
        state.bodies.reflow(&mut state.cards);
        state.cards.snap();
    }
    shot(&mut Rig::new(800.0, 600.0), &state);
    shot(&mut Rig::new(1.0, 1.0), &state);
}

#[test]
fn card_text_can_be_read_on_what_is_behind_it() {
    let tinted = |tint: Color| {
        let line = composite_over(with_alpha(tint, explore::TINT), explore::CARD);
        composite_over(with_alpha(tint, explore::MARK_TINT), line)
    };
    for behind in [explore::CARD, tinted(explore::ADDED), tinted(explore::REMOVED)] {
        let text = composite_over(role::LABEL, behind);
        assert!(contrast_ratio(text, behind) >= 4.5, "{behind:?}");
    }
    for tint in [explore::ADDED, explore::REMOVED] {
        let line = composite_over(with_alpha(tint, explore::TINT), explore::CARD);
        for text in [explore::FAINT, tint] {
            assert!(contrast_ratio(text, line) >= 4.5, "{text:?} on {line:?}");
        }
    }
    assert!(contrast_ratio(explore::FAINT, explore::CARD) >= 4.5);
    let hunk = composite_over(with_alpha(explore::HUNK, explore::TINT), explore::CARD);
    assert!(contrast_ratio(explore::LINK, hunk) >= 4.5);
    assert!(contrast_ratio(explore::BADGE_TEXT, explore::BADGE) >= 4.5);
}

/// The screen point of `(x, y)` from the shared card's corner.
fn on(state: &RefCell<State>, x: f32, y: f32) -> Point {
    let state = state.borrow();
    let corner = shared(&state.cards).rect().position();
    state.camera.to_screen(corner + Vector::new(x, y))
}

fn change(state: &RefCell<State>, change: &dyn Fn(&mut State)) {
    let state = &mut *state.borrow_mut();
    change(state);
    state.bodies.reflow(&mut state.cards);
    state.cards.snap();
}

fn two_columns(state: &RefCell<State>) {
    change(state, &|state| {
        let id = shared(&state.cards).id;
        state.cards.get_mut(id).expect("card").two = true;
    });
}

fn pixel(shot: &Shot, at: Point) -> [u8; 3] {
    shot.pixel(at.x as u32, at.y as u32)
}

/// Whether the pixel at `at` shows `wanted`, give or take rounding.
fn shows(shot: &Shot, at: Point, wanted: Color) -> bool {
    let [r, g, b, _] = wanted.into_rgba8();
    crate::widgets::test_rig::distance(pixel(shot, at), [r, g, b]) <= 3
}

/// Press, move and no release, as the widget gets them.
fn drag(rig: &mut Rig, state: &RefCell<State>, from: Point, to: Point) {
    let events = |event| [Event::Mouse(event)];
    rig.point(from.x, from.y);
    let press = mouse::Event::ButtonPressed(mouse::Button::Left);
    rig.send(view(state), &events(press));
    rig.point(to.x, to.y);
    rig.send(view(state), &events(mouse::Event::CursorMoved { position: to }));
}

/// Rows: hunk, removed, added, added without a partner, context.
const MARKED: &str = "@@ -1,2 +1,3 @@\n-let value = alpha;\n+let value = gamma_ray;\n+extra\n plain";

/// Where a row of the only section starts, from the card's corner.
fn row(state: &RefCell<State>, row: usize) -> f32 {
    let state = state.borrow();
    let body = state.bodies.get(shared(&state.cards).id).expect("body");
    HEAD + SEC + row as f32 * body.row_height()
}

#[test]
fn added_and_removed_lines_are_tinted_and_their_changed_words_marked() {
    let state = state(vec![file(0, MARKED)]);
    let shot = shot(&mut Rig::new(800.0, 600.0), &state);
    let (width, code_x, advance) = {
        let state = state.borrow();
        let body = state.bodies.get(shared(&state.cards).id).expect("body");
        let text = &body.slots[0].source.text;
        (body.width, RIM + body.code_x(text, false, false), body.advance())
    };
    for (line, tint) in [(1, explore::REMOVED), (2, explore::ADDED)] {
        let y = row(&state, line) + 1.0;
        let tinted = composite_over(with_alpha(tint, explore::TINT), explore::CARD);
        assert!(shows(&shot, on(&state, width - 30.0, y), tinted), "row {line} has no tint");
        // Over the changed word, above its letters.
        let marked = composite_over(with_alpha(tint, explore::MARK_TINT), tinted);
        let word = code_x + 14.0 * advance;
        assert!(shows(&shot, on(&state, word, y), marked), "row {line} has no mark");
        let same = code_x + 4.0 * advance;
        assert!(shows(&shot, on(&state, same, y), tinted), "row {line} marks too much");
    }
}

#[test]
fn a_side_with_no_line_is_shaded() {
    let state = state(vec![file(0, MARKED)]);
    two_columns(&state);
    let shot = shot(&mut Rig::new(800.0, 600.0), &state);
    let y = row(&state, 2) + 1.0;
    let empty = composite_over(explore::NO_LINE, explore::CARD);
    assert!(shows(&shot, on(&state, 40.0, y), empty));
}

#[test]
fn the_right_column_shows_the_new_line_numbers() {
    let numbers = |new: u32| {
        let state = state(vec![file(0, &format!("@@ -100 +{new} @@\n kept"))]);
        two_columns(&state);
        let shot = shot(&mut Rig::new(800.0, 600.0), &state);
        // The context row, without the hunk line over it, which names the numbers.
        let y = row(&state, 1);
        let width = state.borrow().bodies.get(shared(&state.borrow().cards).id).map(|b| b.width);
        let half = width.expect("body") / 2.0;
        let crop = |from: f32| {
            let mut pixels = Vec::new();
            for dy in 0..18 {
                for dx in 0..40 {
                    pixels.push(pixel(&shot, on(&state, from + dx as f32, y + dy as f32)));
                }
            }
            pixels
        };
        (crop(RIM + 2.0), crop(RIM + half + 2.0))
    };
    let (left, right) = numbers(200);
    let (other_left, other_right) = numbers(300);
    assert_eq!(left, other_left);
    assert_ne!(right, other_right);
}

#[test]
fn a_card_without_a_patch_counts_nothing_in_its_header() {
    let state = state(vec![file(0, PATCH)]);
    change(&state, &|state| {
        state.bodies.sync(&mut state.cards, &|_| SectionText::Loading);
    });
    let shot = shot(&mut Rig::new(800.0, 600.0), &state);
    for x in 12..300 {
        for y in 8..30 {
            let [r, g, b] = pixel(&shot, on(&state, x as f32, y as f32));
            // Neither the green nor the red of the counts.
            let coloured = r.abs_diff(g) > 60 && g.abs_diff(b) > 20 || g > r.saturating_add(60);
            assert!(!coloured, "a count at {x},{y}: {r} {g} {b}");
        }
    }
}

#[test]
fn a_file_that_scrolls_has_a_thumb() {
    let state = state(vec![file(0, &numbered("long", 200))]);
    // To the middle, where the thumb lies on plain lines and not on the hunk line.
    change(&state, &|state| {
        let id = shared(&state.cards).id;
        let half = state.bodies.get(id).expect("body").height / 2.0;
        state.bodies.scroll_by(&mut state.cards, id, half);
    });
    let shot = shot(&mut Rig::new(800.0, 600.0), &state);
    let thumb = {
        let state = state.borrow();
        let card = shared(&state.cards);
        scrollbar(card, state.bodies.get(card.id).expect("body")).expect("a bar").thumb
    };
    let at = on(&state, thumb.center_x(), thumb.center_y());
    let drawn = composite_over(explore::SCROLL_THUMB, explore::CARD);
    assert!(shows(&shot, at, drawn), "{:?}", pixel(&shot, at));
}

/// A card pulled out 360 px wide, which holds a file of `path`; its pixels in the band from
/// `top` to `top + height` under its corner.
fn pulled_band(path: &str, top: f32, height: f32, width: u32) -> Vec<[u8; 3]> {
    let state = state(vec![file(0, PATCH), file(1, &numbered("second", 30))]);
    let mut moved = (*file(0, PATCH)).clone();
    moved.path = path.to_string();
    let moved = Arc::new(moved);
    let mut card = None;
    {
        let state = &mut *state.borrow_mut();
        let out = state.cards.pull_out(&key(0), Some(Point::new(650.0, 0.0))).expect("pull");
        let to = Point::new(1010.0, 400.0);
        let shown = Rectangle::new(Point::ORIGIN, Size::new(5000.0, 5000.0));
        state.cards.drag_edge(out, Edge::Corner, to, shown);
        state.bodies.sync(&mut state.cards, &|wanted| {
            if *wanted == key(0) {
                SectionText::Diff(Arc::clone(&moved))
            } else {
                SectionText::Loading
            }
        });
        state.cards.snap();
        card = card.or(state.cards.get(out).map(|card| card.rect()));
    }
    let shot = shot(&mut Rig::new(800.0, 600.0), &state);
    let card = card.expect("the pulled-out card");
    assert_eq!(card.width, 360.0);
    let corner = state.borrow().camera.to_screen(card.position());
    let mut pixels = Vec::new();
    for y in 0..height as u32 {
        // For the header, `width` stops left of the buttons.
        for x in 2..width {
            pixels.push(pixel(&shot, corner + Vector::new(x as f32, top + y as f32)));
        }
    }
    pixels
}

#[test]
fn a_pulled_out_header_shows_the_name_whole_or_not_at_all() {
    let header = |name: &str| pulled_band(&format!("src/{name}"), 2.0, HEAD - 4.0, 90);
    // Neither fits, so neither shows, and the counts stand where they stood.
    assert_eq!(header("drawing_of_the_cards.rs"), header("painting_of_the_cards.rs"));
    assert_ne!(header("a.rs"), header("b.rs"), "a name that fits is shown");
}

#[test]
fn the_path_line_is_drawn_and_cut_at_its_start() {
    let line = |path: &str| pulled_band(path, HEAD + 2.0, INFO - 4.0, 358);
    let folder = "crates/desktop/src/explore/very/deeply/nested/and/long/folder";
    assert_ne!(line(&format!("{folder}/drawing.rs")), line(&format!("{folder}/painted.rs")));
    let end = "explore/very/deeply/nested/and/long/folder/name.rs";
    assert_eq!(line(&format!("aaaaaaaa/{end}")), line(&format!("bbbbbbbb/{end}")));
}

#[test]
fn a_held_card_outlines_the_shared_one_and_a_dragged_header_shows_its_name() {
    let state = state(vec![file(0, PATCH), file(1, &numbered("second", 30))]);
    let mut rig = Rig::new(800.0, 600.0);
    let header = on(&state, 30.0, HEAD + 10.0);
    let below = Point::new(header.x + 100.0, 560.0);
    drag(&mut rig, &state, header, below);
    let ghost = rig.frame(0, view(&state));
    // Inside the badge, left of the name.
    assert!(shows(&ghost, below + Vector::new(14.0, 12.0), explore::GHOST));
    // "f0.rs" is on one line: its last letters are right of its first ones.
    let written = (38..56).any(|x| {
        (15..30).any(|y| !shows(&ghost, below + Vector::new(x as f32, y as f32), explore::GHOST))
    });
    assert!(written, "the name is not on one line");
    rig.send(
        view(&state),
        &[Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))],
    );
    assert_eq!(state.borrow().cards.all().count(), 2, "pulled out below the shared card");

    let pulled = {
        let state = state.borrow();
        let card = state.cards.all().find(|card| !card.shared).expect("pulled");
        state.camera.to_screen(card.rect().position() + Vector::new(20.0, 10.0))
    };
    let onto = on(&state, 100.0, 100.0);
    drag(&mut rig, &state, pulled, onto);
    let held = rig.frame(16, view(&state));
    let left = on(&state, -2.0, 200.0);
    assert!(shows(&held, left, explore::DROP_OUTLINE));
}

/// Writes the pictures looked at by eye into the folder `EXPLORE_SHOTS` names.
#[test]
#[ignore = "writes files; set EXPLORE_SHOTS"]
fn render_the_cards_to_png() {
    let Some(folder) = std::env::var_os("EXPLORE_SHOTS") else { return };
    let folder = std::path::PathBuf::from(folder);
    let write = |name: &str, shot: &Shot| {
        let path = folder.join(name);
        image::save_buffer(path, shot.pixels(), 1100, 620, image::ColorType::Rgba8)
            .expect("write png");
    };
    let save = |name: &str, state: &RefCell<State>, cursor: Option<(f32, f32)>| {
        let mut rig = Rig::new(1100.0, 620.0);
        if let Some((x, y)) = cursor {
            rig.point(x, y);
        }
        write(name, &shot(&mut rig, state));
    };
    let long = format!("{PATCH}\n@@ -90,2 +91,2 @@\n let a = 1;\n+let b = 2;");
    let files = || vec![file(0, &long), file(1, &numbered("second", 30))];
    let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

    let one = state(files());
    save("one-column.png", &one, Some((200.0, 80.0)));
    two_columns(&one);
    save("two-columns.png", &one, None);

    // Marked words, a long file with its scrollbar.
    let marked = state(vec![file(0, &format!("{long}\n{}", numbered("tail", 40)))]);
    save("marked-words.png", &marked, None);
    change(&marked, &|state| {
        let id = shared(&state.cards).id;
        state.bodies.scroll_by(&mut state.cards, id, 500.0);
    });
    save("scrollbar.png", &marked, Some((421.0, 200.0)));

    // A long path, renamed, on the shared card and on a pulled-out card 360 px wide.
    let path = "crates/desktop/src/explore/very/deeply/nested/folder/card_drawing.rs";
    let renamed = |wanted: &Key| {
        let mut moved = (*file(0, &long)).clone();
        moved.path = path.to_string();
        moved.old_path = Some(path.replace("card_drawing", "card_painting"));
        match wanted == &key(0) {
            true => SectionText::Diff(Arc::new(moved)),
            false => SectionText::Diff(file(1, &numbered("second", 30))),
        }
    };
    let names = state(files());
    change(&names, &|state| state.bodies.sync(&mut state.cards, &renamed));
    save("renamed-shared.png", &names, None);
    change(&names, &|state| {
        let out = state.cards.pull_out(&key(0), Some(Point::new(1070.0, 20.0))).expect("pull");
        let to = Point::new(1070.0 + 360.0, 440.0);
        let shown = Rectangle::new(Point::ORIGIN, Size::new(5000.0, 5000.0));
        state.cards.drag_edge(out, Edge::Corner, to, shown);
        state.camera.pan(Vector::new(-200.0, 0.0));
        state.camera.jump();
    });
    save("pulled-renamed-360.png", &names, None);

    // The ghost of a dragged header, then a card held over the shared one.
    let dragged = state(files());
    let mut rig = Rig::new(1100.0, 620.0);
    let header = on(&dragged, 30.0, HEAD + 10.0);
    drag(&mut rig, &dragged, header, Point::new(700.0, 500.0));
    write("ghost.png", &rig.frame(0, view(&dragged)));
    rig.send(view(&dragged), std::slice::from_ref(&release));
    change(&dragged, &|state| {
        state.cards.place(610.0, 0.0, VIEW);
    });
    let pulled = {
        let state = dragged.borrow();
        let card = state.cards.all().find(|card| !card.shared).expect("pulled");
        state.camera.to_screen(card.rect().position() + Vector::new(20.0, 10.0))
    };
    let onto = on(&dragged, 200.0, 150.0);
    drag(&mut rig, &dragged, pulled, onto);
    write("outline.png", &rig.frame(16, view(&dragged)));

    // The divider while it is dragged.
    let split = state(files());
    two_columns(&split);
    let middle = {
        let state = split.borrow();
        let card = shared(&state.cards);
        card.rect().width / 2.0
    };
    let mut rig = Rig::new(1100.0, 620.0);
    drag(&mut rig, &split, on(&split, middle, 200.0), on(&split, middle - 90.0, 200.0));
    write("divider.png", &rig.frame(0, view(&split)));

    let pulled = state(files());
    change(&pulled, &|state| {
        state.cards.pull_out(&key(1), None).expect("pull out");
        state.cards.place(610.0, 0.0, VIEW);
        state.camera.zoom_to(0.72, Point::ORIGIN);
        state.camera.jump();
    });
    save("pulled-out.png", &pulled, None);
    change(&pulled, &|state| {
        state.camera.zoom_to(0.45, Point::ORIGIN);
        state.camera.jump();
    });
    save("summary.png", &pulled, None);
    let note = state(vec![file(0, PATCH)]);
    change(&note, &|state| {
        state.bodies.sync(&mut state.cards, &|_| without_patch("https://github.com/a/b"));
    });
    save("no-patch.png", &note, None);
}

/// The words are drawn on the canvas, where the audits of the widgets do not look.
#[test]
fn the_words_on_the_buttons_fit_them() {
    use super::super::card_zone::{COLUMNS_WIDTH, COPY_WIDTH, SHRINK_WIDTH};
    use git_canvas_core::lang::{with_lang, Lang};
    use iced::advanced::text::{self, Paragraph as _};

    crate::theme::register_bundled_fonts_for_test();
    let wide = |content: &str| {
        <iced::Renderer as text::Renderer>::Paragraph::with_text(text::Text {
            content,
            bounds: Size::INFINITE,
            size: iced::Pixels(LABEL_PX),
            line_height: text::LineHeight::default(),
            font: UI_FONT,
            align_x: text::Alignment::Left,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        })
        .min_width()
    };
    for lang in [Lang::Vi, Lang::En] {
        with_lang(lang, || {
            for (word, room) in [
                (columns_word(false), COLUMNS_WIDTH),
                (columns_word(true), COLUMNS_WIDTH),
                (copy_word(), COPY_WIDTH),
                (shrink_word(), SHRINK_WIDTH),
            ] {
                assert!(wide(word) + 4.0 <= room, "{word:?} is {} px in {room}", wide(word));
            }
        });
    }
}
