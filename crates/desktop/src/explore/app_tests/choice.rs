//! What the cards say of merge commits, and a choice that is called off before its answer comes.

use super::walk::{rich_desk, Rich};
use super::*;
use crate::explore::shaped::text_id;
use crate::theme::UI_FONT;
use keyboard::key::Named::Escape;

const MERGE: &str = "Commit merge: so với commit cha đầu tiên";

fn rich_repo() -> Key {
    Key::Repo(RepoId::parse("u1/r0").expect("repo"))
}

/// Commit `n` of the first repository of [`Rich`]; only 3 is a merge.
fn rich_commit(n: usize) -> (RepoId, Sha) {
    let sha = Sha::parse(&format!("{n:040}")).expect("sha");
    (RepoId::parse("u1/r0").expect("repo"), sha)
}

fn rich_file(n: usize, at: usize) -> Key {
    let (repo, sha) = rich_commit(n);
    Key::File(repo, sha, format!("u1~/src/f{n}_{at:02}.rs").into())
}

/// With the commits `opened` loaded.
fn opened(commits: &[usize]) -> (Desk, Arc<Rich>) {
    let (mut desk, gh) = rich_desk(1, 3);
    desk.tell(Message::Explore(Explored::Enter));
    desk.tell(explored(MapEvent::Load(rich_repo())));
    for &n in commits {
        let (repo, sha) = rich_commit(n);
        desk.tell(explored(MapEvent::Load(Key::Commit(repo, sha))));
    }
    desk.settle();
    (desk, gh)
}

fn choose(desk: &mut Desk, key: &Key, add: bool) {
    desk.tell(Message::Explore(Explored::Show(key.clone())));
    desk.settle();
    let at = desk.node(key);
    if add {
        desk.ctrl_click(at);
    } else {
        desk.click(at);
    }
    assert!(desk.chosen().contains(key), "{key:?}");
}

/// Whether the header of an item says that it is from a merge.
fn says_merge(desk: &Desk, key: &Key) -> bool {
    let state = desk.app.explore.state.borrow();
    let card = state.cards.holds(key).expect("a card");
    let slot = state.bodies.get(card).and_then(|body| body.slot(key)).expect("a section");
    slot.info.iter().any(|(words, _)| *words == MERGE)
}

#[test]
fn a_file_of_a_merge_says_what_it_is_compared_with() {
    let (mut desk, _gh) = opened(&[3, 0]);
    choose(&mut desk, &rich_file(0, 0), false);
    assert_eq!(desk.find(MERGE), None, "one parent");
    choose(&mut desk, &rich_file(3, 0), false);
    let at = desk.find(MERGE).expect("the line of a merge");
    // It takes nothing from the name and the counts, which stand above it on the card.
    let above: Vec<String> = desk
        .texts()
        .into_iter()
        .filter(|(other, _)| other.x > at.x - 10.0 && other.y > at.y - 75.0 && other.y < at.y)
        .map(|(_, words)| words)
        .collect();
    for (words, times) in [("f3_00.rs", 1), ("u1~/src/f3_00.rs", 1), ("+3", 2), ("−2", 2)] {
        assert_eq!(above.iter().filter(|told| *told == words).count(), times, "{words}: {above:?}");
    }
    // It is read whole on the narrowest card there is.
    let wide = desk.app.explore.state.borrow().texts.width(text_id(MERGE), MERGE, UI_FONT, 11.0);
    assert!(wide > 100.0 && wide < 320.0 - 2.0 * 9.0, "{wide}");
}

#[test]
fn a_card_says_once_for_each_merge_what_it_is_compared_with() {
    let (mut desk, _gh) = opened(&[3, 0]);
    let (first, second, other) = (rich_file(3, 0), rich_file(3, 1), rich_file(0, 0));
    choose(&mut desk, &other, false);
    choose(&mut desk, &first, true);
    choose(&mut desk, &second, true);
    let said = |desk: &Desk| [&other, &first, &second].map(|key| says_merge(desk, key));
    assert_eq!(said(&desk), [false, true, false]);

    // On a card of its own a file says it for itself, and the next one takes over.
    let id = {
        let state = &mut *desk.app.explore.state.borrow_mut();
        let id = state.cards.pull_out(&first, None).expect("pulled out");
        state.bodies.reflow(&mut state.cards);
        id
    };
    assert_eq!(said(&desk), [false, true, true]);
    {
        let state = &mut *desk.app.explore.state.borrow_mut();
        state.cards.put_back(id);
        state.cards.drop_key(&first);
        state.bodies.reflow(&mut state.cards);
    }
    assert!(says_merge(&desk, &second) && !says_merge(&desk, &other));
}

#[test]
fn esc_calls_off_a_choice_whose_answer_has_not_come() {
    let mut desk = exploring(1);
    desk.click_node(&repo(0));
    desk.held = Some(Vec::new());
    let at = desk.node(&commit(0, 1));
    desk.ctrl_click(at);
    let selected = |desk: &Desk| desk.app.explore.state.borrow().selected.clone();
    desk.press(Escape);
    assert_eq!(selected(&desk), Some(repo(0)), "a step of its own");
    desk.press(Escape);
    assert_eq!(selected(&desk), None);

    let tasks = desk.held.take().expect("held back");
    for message in desk.finish(Task::batch(tasks)) {
        desk.tell(message);
    }
    desk.settle();
    assert!(desk.cards().is_empty(), "{:?}", desk.chosen());
    // The answer is there for a click.
    let asked = desk.gh.calls.lock().expect("calls").len();
    choose(&mut desk, &file(1, "src/a.rs"), false);
    assert_eq!(desk.lines(&file(1, "src/a.rs")).len(), 3);
    assert_eq!(desk.gh.calls.lock().expect("calls").len(), asked);
}
