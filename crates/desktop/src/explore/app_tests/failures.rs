//! What a node says of something that did not load, as it is drawn: an operation is told the whole
//! text, also when the node has no room for it.

use chrono::{DateTime, Local};
use git_canvas_core::browse::{CommentPage, CommitDetail, Gap, PrEntry, PrState};
use git_canvas_core::gh_cli::GhFailure;

use super::walk::{desk_on, rich_desk, Rich, LIMITED, WORKS};
use super::*;
use crate::explore::key::Note;
use crate::explore::scene::Scene;
use crate::explore::tree::Kind;

/// The first repository of the account, and its newest commit.
fn first_repo() -> Key {
    Key::Repo(RepoId::parse("u1/r0").expect("repo"))
}

fn first_commit() -> Key {
    Key::Commit(RepoId::parse("u1/r0").expect("repo"), Sha::parse(&"0".repeat(40)).expect("sha"))
}

/// The time in the answer of [`Rich`], as the app shows it here.
fn reset() -> String {
    let time = DateTime::from_timestamp(1_798_034_700, 0).expect("a time");
    time.with_timezone(Local::now().offset()).format("%H:%M").to_string()
}

/// The words drawn on a node when the map stands at `scale`.
fn drawn(desk: &Desk, key: &Key, scale: f32) -> Vec<String> {
    let explore = &desk.app.explore;
    let at = explore.tree.find(key).unwrap_or_else(|| panic!("{key:?} is not in the tree"));
    let mut state = explore.state.borrow_mut();
    state.command(&explore.tree, Command::ZoomTo(scale));
    state.camera.jump();
    Scene::new(&explore.tree, &state, state.view(), None).drawn_words(at)
}

#[test]
fn a_rate_limit_shows_its_time_on_the_node_wherever_titles_can_be_read() {
    let (mut desk, gh) = rich_desk(2, 3);
    desk.tell(Message::Explore(Explored::Enter));
    gh.mode.store(LIMITED, Ordering::SeqCst);
    desk.tell(explored(MapEvent::Load(first_repo())));
    desk.settle();
    let retry = Key::Failed(Box::new(first_repo()));
    let title = format!("Thử lại sau {}", reset());
    for scale in [0.6, 1.0, 1.2, 3.0] {
        assert_eq!(drawn(&desk, &retry, scale)[0], title, "at {scale}");
    }
    assert_eq!(drawn(&desk, &retry, 1.0)[1], "GitHub tạm giới hạn");

    // It still tries again.
    gh.mode.store(WORKS, Ordering::SeqCst);
    desk.tell(Message::Explore(Explored::Show(retry.clone())));
    desk.settle();
    let at = desk.node(&retry);
    desk.click(at);
    assert!(desk.app.explore.tree.find(&retry).is_none());
    assert!(desk.app.explore.tree.find(&first_commit()).is_some());
}

#[test]
fn a_rate_limit_at_the_start_shows_its_time_too() {
    let (mut desk, gh) = rich_desk(2, 3);
    gh.mode.store(LIMITED, Ordering::SeqCst);
    desk.tell(Message::Explore(Explored::Enter));
    desk.settle();
    let retry = Key::Failed(Box::new(Key::Root));
    assert_eq!(drawn(&desk, &retry, 0.6), [format!("Thử lại sau {}", reset())]);
}

/// A [`Rich`] that fails what `fails` picks, in the way of `error`.
struct Broken {
    rich: Rich,
    error: (&'static str, Option<u16>, GhFailure),
    fails: fn(&str) -> bool,
}

impl GhRunner for Broken {
    fn run<'a>(
        &'a self,
        args: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
        Box::pin(async move {
            if !(self.fails)(&args.join(" ")) {
                return self.rich.answer(args);
            }
            let (message, status, kind) = self.error;
            Err(GhRunError { message: message.into(), not_found: false, status, kind })
        })
    }
}

fn broken(error: (&'static str, Option<u16>, GhFailure), fails: fn(&str) -> bool) -> Desk {
    let rich = Rich { user: AtomicUsize::new(1), mode: AtomicUsize::new(WORKS), repos: 2, many: 3 };
    let mut desk = desk_on(Arc::new(Broken { rich, error, fails }));
    desk.tell(Message::Explore(Explored::Enter));
    desk.settle();
    desk
}

#[test]
fn every_reason_on_a_retry_can_be_read_whole() {
    use GhFailure::{Http, NotFound, Other, Timeout, TooLarge};
    let reasons = [
        (("GitHub CLI (gh) chưa được cài đặt.", None, NotFound), "Chưa cài GitHub CLI"),
        (("Lệnh gh vượt quá thời gian chờ (15 giây).", None, Timeout), "GitHub trả lời quá lâu"),
        (("Dữ liệu quá lớn: gh trả về hơn 8388608 byte.", None, TooLarge), "Quá nhiều dữ liệu"),
        (("gh: Bad credentials (HTTP 401)", Some(401), Http), "Chưa đăng nhập GitHub"),
        (("gh: Not Found (HTTP 404)", Some(404), Http), "Không có trên GitHub"),
        (("gh: You have exceeded a secondary rate limit (HTTP 403)", Some(403), Http), "GitHub tạm giới hạn"),
        (("error connecting to api.github.com", None, Other), "Không nối được GitHub"),
    ];
    for (error, said) in reasons {
        let mut desk = broken(error, |asked| asked.contains("history("));
        desk.tell(explored(MapEvent::Load(first_repo())));
        desk.settle();
        let retry = Key::Failed(Box::new(first_repo()));
        assert_eq!(drawn(&desk, &retry, 1.0), ["Thử lại", said], "{error:?}");
    }
    // What only `gh` can say starts with its own words, not with whose they are.
    let error = ("gh: Server Error, try again later (HTTP 502)", Some(502), Http);
    let mut desk = broken(error, |asked| asked.contains("history("));
    desk.tell(explored(MapEvent::Load(first_repo())));
    desk.settle();
    let words = drawn(&desk, &Key::Failed(Box::new(first_repo())), 1.0);
    assert!(words[1].starts_with("gh: Server Error"), "{words:?}");
}

#[test]
fn the_retry_beside_the_files_of_a_commit_can_be_read_whole_too() {
    let slow = ("Lệnh gh vượt quá thời gian chờ (15 giây).", None, GhFailure::Timeout);
    let mut desk = broken(slow, |asked| asked.contains("associatedPullRequests"));
    desk.tell(explored(MapEvent::Load(first_repo())));
    desk.tell(explored(MapEvent::Load(first_commit())));
    desk.settle();
    let retry = Key::Note(Box::new(first_commit()), Note::Extras);
    assert_eq!(drawn(&desk, &retry, 1.0), ["Thử lại", "GitHub trả lời quá lâu"]);
}

#[test]
fn every_fixed_wording_fits_its_node() {
    let (mut desk, _gh) = rich_desk(2, 3);
    desk.tell(Message::Explore(Explored::Enter));
    desk.tell(explored(MapEvent::Load(first_repo())));
    desk.settle();
    let mut seen = std::collections::BTreeSet::new();
    let mut check = |desk: &Desk| {
        let nodes = desk.app.explore.tree.nodes().iter();
        let helpers: Vec<_> = nodes.filter(|node| node.kind == Kind::Helper).cloned().collect();
        for node in helpers {
            let words = drawn(desk, &node.key, 1.0);
            assert_eq!(words, [node.title.clone(), node.detail.clone()], "{:?}", node.key);
            seen.insert(node.title);
        }
    };
    let Key::Commit(repo, sha) = first_commit() else { unreachable!() };
    let pr = PrEntry {
        number: 1,
        title: "pr".into(),
        body: String::new(),
        state: PrState::Open,
        author: "me".into(),
        url: "u".into(),
        comments: 1,
    };
    let detail = CommitDetail {
        files: Vec::new(),
        next_files: Some(2),
        prs: vec![pr],
        comments: Vec::new(),
        merge: false,
        gaps: vec![Gap::MorePrs, Gap::MoreComments],
    };
    let pr = Key::Pr(repo.clone(), sha.clone(), 1);
    let tree = &mut desk.app.explore.tree;
    tree.set_detail(&repo, &sha, &detail);
    tree.add_file_limit(&repo, &sha);
    tree.add_comments(&pr, &CommentPage { comments: Vec::new(), next: Some("c".into()) }, true);
    check(&desk);
    // From the leaves up, as an empty branch has nothing under it.
    for key in [pr, first_commit(), first_repo(), Key::Root] {
        for branch in [Branch::Loading, Branch::Empty] {
            desk.app.explore.tree.set_branch(&key, branch);
            check(&desk);
        }
    }
    assert!(seen.len() >= 10, "{seen:?}");
}
