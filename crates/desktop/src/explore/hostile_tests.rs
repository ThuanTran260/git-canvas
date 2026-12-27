//! Texts of strangers on the whole way they take: the reply of `gh`, the loader, the tree, the
//! cards, the sidebar and the shaper with the bundled fonts.

use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use git_canvas_core::browse::patch::{mask_unassigned, parse_patch, unsafe_to_draw};
use git_canvas_core::browse::{FileDiff, FileStatus};
use git_canvas_core::gh_cli::{GhRunError, GhRunner, GhService};
use iced::widget::{column, scrollable};
use iced::{Element, Length};

use super::diff_text::{Columns, DiffText, Wrapped};
use super::shaped::{Cut, ShapedText};
use super::*;
use crate::glass;
use crate::theme::{MONO_FONT as CODE, UI_FONT};
use crate::widgets::test_rig::Rig;

/// What the texts are made of.
const PIECES: &[&str] = &[
    "a", "word ", " ", "/", ".", "(", "\"", "\\", "0", "-", "+", "@@", "@@ -1 +1 @@", "…", "ệ",
    "\t", "\r", "\n", "\r\n", "\0", "\u{1b}[31m", "\u{7f}", "\u{85}", "\u{1c}", "\u{1d}", "\u{1e}",
    "\u{1f}", "\u{2028}", "\u{2029}", "\u{a0}", "\u{3000}", "\u{2003}", "\u{ad}", "\u{34f}",
    "\u{301}", "\u{323}\u{302}", "\u{200d}", "\u{200c}", "\u{200b}", "\u{2060}", "\u{feff}",
    "\u{fe0f}", "\u{fe0e}", "\u{20e3}", "\u{180e}", "👨\u{200d}👩\u{200d}👧", "🇻", "🇻🇳",
    "\u{1f3fb}", "🏴\u{e0067}\u{e0062}\u{e007f}", "🚀", "א", "ש\u{5b0}\u{5bc}", "مرحبا ", "\u{644}\u{627}",
    "\u{600}", "\u{202e}", "\u{202c}", "\u{2066}", "\u{2069}", "\u{200e}", "\u{200f}", "\u{61c}",
    "漢", "한", "\u{1100}", "\u{1161}", "\u{11a8}", "ｱ", "क्षि", "\u{94d}", "ทำ", "\u{e33}", "ᠮᠣ",
    "\u{e000}", "\u{f8ff}", "\u{100000}", "\u{378}", "\u{e0001}", "\u{fffd}", "\u{ffff}",
    "\u{fdfd}", "\u{fdfa}", "𒐫", "𝒳", "\u{110bd}", "\u{1d173}", "ꙮ", "٣", "１",
];

fn text(rng: &mut fastrand::Rng, most: usize) -> String {
    let mut text = String::new();
    for _ in 0..rng.usize(0..=most) {
        let piece = PIECES[rng.usize(..PIECES.len())];
        // Mostly alone, sometimes in a run without end.
        let times = [1, 1, 1, 1, 2, 3, 7, 40][rng.usize(..8)];
        text.extend(std::iter::repeat_n(piece, times));
    }
    text
}

fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

const PAGE: &str = r#""pageInfo":{"hasNextPage":false,"endCursor":null}"#;

/// The replies about one repository of a stranger.
struct Stranger {
    history: String,
    files: String,
    extras: String,
    comments: String,
}

impl Stranger {
    fn new(rng: &mut fastrand::Rng) -> Self {
        let commits: Vec<String> = (0..12)
            .map(|n| {
                let years = ["0001-01-01", "2026-12-26", "2026-12-27", "9999-12-31"];
                format!(
                    r#"{{"oid":"{n:040x}","messageHeadline":{},"committedDate":"{}T23:59:59Z","additions":{},"deletions":0,"url":"u","parents":{{"totalCount":1}},"statusCheckRollup":null,"author":{{"name":{},"user":null}}}}"#,
                    json(&text(rng, 14)),
                    years[n % 4],
                    u32::MAX,
                    json(&text(rng, 6)),
                )
            })
            .collect();
        let files: Vec<String> = (0..10)
            .map(|n| {
                let mut patch = ["@@ -1 +1 @@\n", "@@ -4294967295,9 +0,0 @@\n", "@@ -0 +999999999999 @@\n", "@@"][n % 4].to_string();
                for _ in 0..14 {
                    patch.push_str(["-", "+", " ", "\\", ""][rng.usize(..5)]);
                    patch.push_str(&text(rng, 10));
                    patch.push('\n');
                }
                // Two files may have the same name, or none.
                let name = if n < 2 { String::new() } else { text(rng, 8) };
                format!(
                    r#"{{"filename":{},"previous_filename":{},"status":"renamed","additions":{},"deletions":{},"patch":{},"blob_url":null}}"#,
                    json(&name), json(&text(rng, 8)), u32::MAX, u32::MAX, json(&patch),
                )
            })
            .collect();
        let comment = |rng: &mut fastrand::Rng, n: usize| {
            format!(
                r#"{{"__typename":"IssueComment","id":"c{n}","author":{{"login":{}}},"body":{},"createdAt":"2026-12-01T12:00:00Z","url":"u"}}"#,
                json("some-login"), json(&text(rng, 60)),
            )
        };
        let own: Vec<String> = (0..6).map(|n| comment(rng, n)).collect();
        let on_pr: Vec<String> = (10..16).map(|n| comment(rng, n)).collect();
        let prs: Vec<String> = (0..4)
            .map(|n| {
                format!(
                    r#"{{"number":{},"title":{},"body":{},"state":"OPEN","isDraft":false,"url":"u","author":null,"comments":{{"totalCount":0}}}}"#,
                    if n == 0 { u64::MAX } else { n }, json(&text(rng, 14)), json(&text(rng, 60)),
                )
            })
            .collect();
        Self {
            history: format!(
                r#"{{"data":{{"repository":{{"defaultBranchRef":{{"target":{{"history":{{{PAGE},"nodes":[{}]}}}}}}}}}}}}"#,
                commits.join(",")
            ),
            files: format!(r#"{{"html_url":"u","parents":[1,2],"files":[{}]}}"#, files.join(",")),
            extras: format!(
                r#"{{"data":{{"repository":{{"object":{{"associatedPullRequests":{{{PAGE},"nodes":[{}]}},"comments":{{{PAGE},"nodes":[{}]}}}}}}}}}}"#,
                prs.join(","), own.join(",")
            ),
            comments: format!(
                r#"{{"data":{{"repository":{{"pullRequest":{{"timelineItems":{{{PAGE},"nodes":[{}]}}}}}}}}}}"#,
                on_pr.join(",")
            ),
        }
    }
}

impl GhRunner for Stranger {
    fn run<'a>(
        &'a self,
        args: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
        Box::pin(async move {
            let asked = args.join(" ");
            Ok(if asked.starts_with("api user/repos") {
                r#"[{"full_name":"me/r","private":true,"html_url":"u"}]"#.to_string()
            } else if asked.starts_with("api repos/") {
                self.files.clone()
            } else if asked.contains("history(") {
                self.history.clone()
            } else if asked.contains("associatedPullRequests") {
                self.extras.clone()
            } else {
                self.comments.clone()
            })
        })
    }
}

/// Runs what the loader asks for until it asks for nothing.
fn answer(explore: &mut Explore, gh: &GhService, tickets: Vec<Ticket>) {
    let runtime = tokio::runtime::Builder::new_current_thread().build().expect("runtime");
    let mut line = tickets;
    for _ in 0..200 {
        let Some(ticket) = line.pop() else { return };
        let reply = runtime.block_on(load::run(gh, ticket.request));
        line.extend(explore.receive(ticket.id, reply));
        line.extend(explore.follow_choice());
    }
    panic!("the loader never comes to rest");
}

fn screen(explore: &Explore) -> Element<'_, Message> {
    let props = ViewProps {
        still: true,
        awake: true,
        has_account: true,
        on_sign_in: Message::Refresh,
        wrap: |message| message,
    };
    let list = explore.chosen(|message| message).expect("an account");
    iced::widget::row![
        scrollable(column![list]).width(232).style(glass::scrollable_style),
        iced::widget::container(explore.view(props)).width(Length::Fill),
    ]
    .into()
}

/// One stranger's repository, opened, chosen and looked at from near and far.
fn look_at(seed: u64) {
    let mut rng = fastrand::Rng::with_seed(seed);
    let gh = GhService::with_runner(Arc::new(Stranger::new(&mut rng)));
    let mut explore = Explore::new();
    explore.open = true;
    explore.login = Some("me".into());
    let tickets = explore.connect();
    answer(&mut explore, &gh, tickets);
    for kind in [Kind::Repo, Kind::Commit, Kind::Pr] {
        let nodes = explore.tree.nodes().iter().filter(|node| node.kind == kind);
        let keys: Vec<Key> = nodes.take(3).map(|node| node.key.clone()).collect();
        for key in keys {
            explore.tree.set_open(&key, true);
            let tickets = explore.loader.open(&key, &mut explore.tree);
            answer(&mut explore, &gh, tickets);
        }
    }
    for node in explore.tree.nodes() {
        assert!(!node.title.chars().any(unsafe_to_draw), "title {:?}", node.title);
        assert!(!node.detail.chars().any(unsafe_to_draw), "detail {:?}", node.detail);
        for shown in [&node.title, &node.detail] {
            assert_eq!(*mask_unassigned(shown), **shown, "a character no font can be counted on to have");
        }
    }
    let days: Vec<Key> = explore.tree.nodes().iter().map(|node| node.key.clone()).collect();
    days.iter().for_each(|key| explore.tree.set_open(key, true));
    let items: Vec<Key> = days.into_iter().filter(Key::is_item).collect();
    assert!(items.len() > 20, "{}", items.len());

    let mut rig = Rig::new(1100.0, 700.0);
    rig.frame(0, screen(&explore));
    for (round, some) in items.chunks(12).enumerate() {
        explore.state.borrow_mut().cards.toggle_all(some);
        let tickets = explore.follow_choice();
        answer(&mut explore, &gh, tickets);
        explore.state.borrow_mut().command(&explore.tree, Command::Show(some[0].clone()));
        for (step, scale) in [1.0, 0.3, 2.5].into_iter().enumerate() {
            explore.state.borrow_mut().command(&explore.tree, Command::ZoomTo(scale));
            {
                let state = &mut *explore.state.borrow_mut();
                let id = state.cards.all().next().map(|card| card.id);
                if let Some(id) = id {
                    if let Some(card) = state.cards.get_mut(id) {
                        card.two = step % 2 == 1;
                    }
                    state.bodies.reflow(&mut state.cards);
                    state.bodies.scroll_by(&mut state.cards, id, rng.f32() * 3000.0);
                }
            }
            rig.point(300.0 + rng.f32() * 700.0, rng.f32() * 700.0);
            rig.frame((round * 3 + step) as u64 * 500 + 500, screen(&explore));
        }
    }
}

fn set(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// How long a random test may run; set `HOSTILE_SECS` for longer.
fn allowed() -> Duration {
    Duration::from_secs(set("HOSTILE_SECS").unwrap_or(2))
}

/// The first seed; set `HOSTILE_FROM` to run other texts at the same time.
fn first_seed() -> u64 {
    set("HOSTILE_FROM").unwrap_or(0)
}

#[test]
fn texts_of_a_stranger_never_end_or_hang_the_map() {
    crate::theme::register_bundled_fonts_for_test();
    let start = Instant::now();
    let mut slowest = (Duration::ZERO, 0);
    let mut done = 0;
    for seed in (first_seed()..).take(10_000) {
        if start.elapsed() > allowed() {
            break;
        }
        println!("seed {seed}");
        let one = Instant::now();
        look_at(seed);
        slowest = slowest.max((one.elapsed(), seed));
        done += 1;
    }
    // 12 titles and names, 10 files with 2 names and 14 lines, 4 pull requests, 12 comments.
    println!("{done} repositories, about {} texts, slowest {slowest:?}", done * 240);
}

/// The cuts and the wrapping alone, on many more texts.
#[test]
fn cuts_and_rows_take_any_text() {
    crate::theme::register_bundled_fonts_for_test();
    let start = Instant::now();
    let texts = ShapedText::new();
    let mut slowest = (Duration::ZERO, 0);
    let mut done = 0;
    for seed in (first_seed()..).take(1_000_000) {
        if start.elapsed() > allowed() {
            break;
        }
        println!("seed {seed}");
        let mut rng = fastrand::Rng::with_seed(seed);
        let one = Instant::now();
        let shown = super::tree::one_line(&text(&mut rng, 20));
        for cut in [Cut::End, Cut::Start] {
            for font in [UI_FONT, CODE] {
                texts.fit(&shown, font, 12.0, rng.f32() * 300.0, cut);
            }
        }
        let mut patch = String::from("@@ -1 +1 @@\n");
        for sign in ["-", "+", " "] {
            patch.push_str(sign);
            patch.push_str(&text(&mut rng, 20).replace('\n', ""));
            patch.push('\n');
        }
        let diff = DiffText::new(&diff_of(&patch));
        for two in [false, true] {
            let room = rng.f32() * 60.0;
            let wrapped = Wrapped::new(&diff, Columns { two, left: room, right: room / 2.0 });
            for (at, line) in diff.lines().iter().enumerate() {
                let pieces = wrapped.pieces(&diff, at, two);
                let joined: String = pieces.iter().map(|p| &line.text[p.bytes.clone()]).collect();
                assert_eq!(joined, line.text);
                assert!(diff.mark(at).is_none_or(|mark| line.text.get(mark).is_some()));
            }
        }
        slowest = slowest.max((one.elapsed(), seed));
        done += 1;
    }
    println!("{done} texts, slowest {slowest:?}");
}

fn diff_of(patch: &str) -> FileDiff {
    FileDiff {
        path: "a".into(),
        old_path: None,
        status: FileStatus::Modified,
        added: 1,
        removed: 1,
        lines: Some(parse_patch(patch)),
        url: String::new(),
    }
}

/// `count` different characters from `from` on, 60 to a line.
fn distinct(from: u32, count: u32) -> String {
    let mut patch = String::from("@@ -1 +1 @@\n");
    let all: Vec<char> = (from..).filter_map(char::from_u32).take(count as usize).collect();
    for line in all.chunks(60) {
        patch.push('+');
        patch.extend(line);
        patch.push('\n');
    }
    patch
}

/// How long the window stands still when a card opens on a file of `patch`, and when it is laid
/// out again.
fn opening(patch: &str) -> (Duration, Duration) {
    let columns = |left| Columns { two: false, left, right: left };
    let start = Instant::now();
    let text = DiffText::new(&diff_of(patch));
    Wrapped::new(&text, columns(60.0));
    let first = start.elapsed();
    let start = Instant::now();
    Wrapped::new(&text, columns(50.0));
    (first, start.elapsed())
}

/// Not a check: prints how long files take whose characters are in no bundled font.
#[test]
#[ignore = "a measurement"]
fn how_long_characters_without_a_glyph_take() {
    super::diff_text::width("中🚀");
    let kinds = [
        ("private use (icon fonts)", 0xe000),
        ("no font has them", 0xf0000),
        ("Yi", 0xa000),
        ("cuneiform", 0x12000),
        ("Hebrew and Arabic", 0x5d0),
    ];
    for (name, from) in kinds {
        for count in [100, 400] {
            println!("{name}, {count} different characters: {:?}", opening(&distinct(from, count)));
        }
    }
    for marks in [200, 2000] {
        let zalgo = format!("@@ -1 +1 @@\n+a{}\n", "\u{301}".repeat(marks));
        println!("{marks} marks on one letter: {:?}", opening(&zalgo));
    }
}

/// A line of a megabyte and a file of 100 000 lines are read, wrapped, and wrapped again. The
/// limit is wide, as a debug build is slow.
#[test]
fn a_megabyte_line_and_a_hundred_thousand_lines_end_soon() {
    crate::theme::register_bundled_fonts_for_test();
    let start = Instant::now();
    let head = "@@ -1 +1 @@\n+";
    let cases = [
        ("a megabyte of a", format!("{head}{}\n", "a".repeat(1 << 20))),
        ("a megabyte of tabs", format!("{head}{}\n", "\t".repeat(1 << 20))),
        ("a megabyte of marks on one letter", format!("{head}a{}\n", "\u{301}".repeat(1 << 19))),
        ("a megabyte of joined emoji", format!("{head}{}\n", "👩\u{200d}".repeat(150_000))),
        ("a megabyte of CR alone", format!("{head}{}\n", "\r".repeat(1 << 20))),
        ("100 000 lines", format!("{head}{}", "x\u{2029}א\n+".repeat(100_000))),
        ("100 000 empty lines", format!("{head}{}", "\n+".repeat(100_000))),
    ];
    for (name, patch) in cases {
        let (first, second) = opening(&patch);
        println!("{name}: {first:?}, again {second:?}");
    }
    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
}

/// The `n`th word of a text that makes the shaper search all fonts, though each of its characters
/// has one: a Devanagari letter with a Hebrew point, and a space.
fn mixed_word(n: usize) -> [char; 3] {
    let at = |first: u32, n: usize| char::from_u32(first + n as u32).expect("a character");
    [at(0x915, n % 37), at(0x5b0, n / 37 % 10), ' ']
}

/// `count` different clusters, 100 to a line. `HOSTILE_TEXT` picks them: characters from
/// `HOSTILE_FROM` on (the default), `marks` for a letter with two marks, `emoji` for the common
/// emoji and flags, `chinese` for the harmless control, `mixed` for [`mixed_word`]s. `pairs` is a letter with two marks that
/// no usual font has, and `stack` one such letter with 1990 of them to a line: both start at the
/// `first`th such cluster, so that no two files or comments share one.
fn hostile_body(count: usize, first: usize) -> String {
    let rare = |m: usize| char::from_u32(0x1da00 + (m % 0x37) as u32).expect("a mark");
    let head = |n: usize| [char::from(b'a' + (n % 26) as u8), rare(n / 26), rare(n / 26 / 0x37)];
    let numbers = first..first + count;
    if std::env::var("HOSTILE_TEXT").is_ok_and(|text| text == "pairs") {
        let all: Vec<String> = numbers.map(|n| head(n).into_iter().collect()).collect();
        return all.chunks(32).map(|line| line.concat()).collect::<Vec<_>>().join("\n");
    }
    if std::env::var("HOSTILE_TEXT").is_ok_and(|text| text == "stack") {
        let line = |n| head(n).into_iter().chain((0..1988).map(rare)).collect::<String>();
        return numbers.map(line).collect::<Vec<_>>().join("\n");
    }
    let clusters: Vec<String> = match std::env::var("HOSTILE_TEXT").unwrap_or_default().as_str() {
        "marks" => (0..count)
            .map(|n| {
                let letter = char::from(b'a' + (n % 26) as u8);
                let mark = |n: usize| char::from_u32(0x300 + (n % 112) as u32).expect("a mark");
                format!("{letter}{}{}", mark(n / 26), mark(n / 26 / 112))
            })
            .collect(),
        "mixed" => numbers.map(|n| mixed_word(n).iter().collect()).collect(),
        "emoji" => {
            let blocks = [0x2600..0x27c0, 0x1f300..0x1f650, 0x1f680..0x1f700, 0x1f900..0x1fa00, 0x1fa70..0x1fb00];
            let flag = |n: u32| char::from_u32(0x1f1e6 + n).expect("a letter");
            let flags = (0..26 * 26).map(|n| format!("{}{}", flag(n / 26), flag(n % 26)));
            let singles = blocks.into_iter().flatten().filter_map(char::from_u32).map(String::from);
            singles.chain(flags).collect()
        }
        kind => {
            let (from, block) = if kind == "chinese" {
                (0x4e00, 20_000)
            } else {
                (set("HOSTILE_FROM").unwrap_or(0xf0000) as u32, 65_000)
            };
            (0..count).filter_map(|n| char::from_u32(from + (n % block) as u32)).map(String::from).collect()
        }
    };
    clusters.chunks(100).map(|line| line.concat()).collect::<Vec<_>>().join("\n")
}

/// Not a check: how long a file takes whose lines are one long cluster each, a letter with many
/// marks.
#[test]
#[ignore = "a measurement"]
fn how_long_clusters_of_many_marks_take() {
    crate::theme::register_bundled_fonts_for_test();
    super::diff_text::width("中🚀");
    // The control: one missing character at a time.
    println!("control, Tangut 100: {:?}", opening(&distinct(0x17000, 100)));
    for (name, from, block) in [("U+0300", 0x300, 100), ("SignWriting", 0x1da00, 0x37)] {
        for marks in [1, 50, 500, 1990] {
            let mut patch = String::from("@@ -1 +1 @@\n");
            for n in 0..8_u32 {
                patch.push('+');
                patch.push(char::from(b'a' + n as u8));
                let mark = |m: u32| char::from_u32(from + m % block).expect("a mark");
                patch.extend((0..marks).map(|m| mark(if m == 0 { n } else { m })));
                patch.push('\n');
            }
            let (first, second) = opening(&patch);
            println!("{name}: 8 clusters of {marks} marks: {first:?}, again {second:?}");
        }
    }
}

/// Not a check: how long the window stands still when a comment of a stranger, or with
/// `HOSTILE_FILE` a changed file, is opened that is made of `HOSTILE_CHARS` different clusters,
/// and then when its card is laid out again. A comment on GitHub can have 65536.
/// `HOSTILE_FILES` changed files or `HOSTILE_COMMENTS` comments are chosen together, each with
/// that many clusters.
#[test]
#[ignore = "a measurement"]
fn how_long_one_comment_stops_the_window() {
    crate::theme::register_bundled_fonts_for_test();
    let count = set("HOSTILE_CHARS").unwrap_or(8000) as usize;
    let body = hostile_body(count, 0);
    let file = std::env::var("HOSTILE_FILE").is_ok();
    let mut stranger = Stranger::new(&mut fastrand::Rng::with_seed(1));
    let mut comments = String::new();
    if file {
        let patch = format!("@@ -1 +1 @@\n+{}\n", body.replace('\n', "\n+"));
        let one = |n: usize, patch: &str| {
            format!(
                r#"{{"filename":"a{n}.txt","status":"modified","additions":1,"deletions":0,"patch":{},"blob_url":null}}"#,
                json(patch)
            )
        };
        let mut files = vec![one(0, &patch)];
        for more in 1..set("HOSTILE_FILES").unwrap_or(1) as usize {
            let body = hostile_body(count, more * count).replace('\n', "\n+");
            files.push(one(more, &format!("@@ -1 +1 @@\n+{body}\n")));
        }
        stranger.files = format!(r#"{{"html_url":"u","parents":[1],"files":[{}]}}"#, files.join(","));
    } else {
        comments = format!(
            r#"{{"__typename":"CommitComment","id":"c1","author":{{"login":"a"}},"body":{},"createdAt":"2026-12-01T12:00:00Z","url":"u"}}"#,
            json(&body)
        );
        for more in 1..set("HOSTILE_COMMENTS").unwrap_or(1) as usize {
            comments.push_str(&format!(
                r#",{{"__typename":"CommitComment","id":"c{more}x","author":{{"login":"a"}},"body":{},"createdAt":"2026-12-01T12:00:00Z","url":"u"}}"#,
                json(&hostile_body(count, more * count))
            ));
        }
    }
    stranger.extras = format!(
        r#"{{"data":{{"repository":{{"object":{{"associatedPullRequests":{{{PAGE},"nodes":[]}},"comments":{{{PAGE},"nodes":[{comments}]}}}}}}}}}}"#
    );
    let gh = GhService::with_runner(Arc::new(stranger));
    let mut explore = Explore::new();
    explore.open = true;
    explore.login = Some("me".into());
    let tickets = explore.connect();
    answer(&mut explore, &gh, tickets);
    for kind in [Kind::Repo, Kind::Commit] {
        let keys: Vec<Key> =
            explore.tree.nodes().iter().filter(|n| n.kind == kind).take(1).map(|n| n.key.clone()).collect();
        for key in keys {
            explore.tree.set_open(&key, true);
            let tickets = explore.loader.open(&key, &mut explore.tree);
            answer(&mut explore, &gh, tickets);
        }
    }
    let keys: Vec<Key> = explore.tree.nodes().iter().map(|n| n.key.clone()).collect();
    keys.iter().for_each(|key| explore.tree.set_open(key, true));
    let kind = if file { Kind::File } else { Kind::Comment };
    let items = explore.tree.nodes().iter().filter(|n| n.kind == kind);
    let chosen: Vec<Key> = items.map(|n| n.key.clone()).collect();
    println!("items: {}", chosen.len());
    let mut rig = Rig::new(1100.0, 700.0);
    rig.draw(0, screen(&explore));
    let start = Instant::now();
    explore.state.borrow_mut().cards.toggle_all(&chosen);
    let tickets = explore.follow_choice();
    answer(&mut explore, &gh, tickets);
    println!("{} bytes, chosen: {:?}", body.len(), start.elapsed());
    for frame in 1..4 {
        let start = Instant::now();
        rig.draw(frame * 1000, screen(&explore));
        println!("frame {frame}: {:?}", start.elapsed());
    }
    let start = Instant::now();
    {
        let state = &mut *explore.state.borrow_mut();
        let id = state.cards.all().next().expect("a card").id;
        let hand = super::frame::HandSize { width: Some(700.0), height: None };
        state.cards.get_mut(id).expect("the card").frame.set_hand(hand);
        state.bodies.reflow(&mut state.cards);
    }
    // What is left of the time below is shaping the lines that show.
    println!("rows cut again: {:?}", start.elapsed());
    rig.draw(5000, screen(&explore));
    println!("after the card is made wider: {:?}", start.elapsed());
}

/// The list beside the map is drawn by widgets, whose shaping no limit reaches, so its words go
/// through the limit before.
#[test]
fn the_list_of_chosen_files_shows_strange_words_only_while_there_is_time() {
    crate::theme::register_bundled_fonts_for_test();
    let mut stranger = Stranger::new(&mut fastrand::Rng::with_seed(1));
    stranger.history = format!(
        r#"{{"data":{{"repository":{{"defaultBranchRef":{{"target":{{"history":{{{PAGE},"nodes":[{{"oid":"{}","messageHeadline":{},"committedDate":"2026-12-01T12:00:00Z","additions":1,"deletions":0,"url":"u","parents":{{"totalCount":1}},"statusCheckRollup":null,"author":{{"name":"a","user":null}}}}]}}}}}}}}}}}}"#,
        "0".repeat(40),
        json("c\u{5d0}")
    );
    let path = "a\u{5d0}.rs";
    stranger.files = format!(
        r#"{{"html_url":"u","parents":[1],"files":[{{"filename":{},"status":"modified","additions":1,"deletions":0,"patch":"@@ -1 +1 @@\n+a","blob_url":null}}]}}"#,
        json(path)
    );
    stranger.extras = format!(
        r#"{{"data":{{"repository":{{"object":{{"associatedPullRequests":{{{PAGE},"nodes":[]}},"comments":{{{PAGE},"nodes":[]}}}}}}}}}}"#
    );
    let gh = GhService::with_runner(Arc::new(stranger));
    let mut explore = Explore::new();
    explore.state.borrow().texts.stop_clock();
    explore.open = true;
    explore.login = Some("me".into());
    let tickets = explore.connect();
    answer(&mut explore, &gh, tickets);
    for kind in [Kind::Repo, Kind::Commit] {
        let first = explore.tree.nodes().iter().find(|n| n.kind == kind).expect("one").key.clone();
        explore.tree.set_open(&first, true);
        let tickets = explore.loader.open(&first, &mut explore.tree);
        answer(&mut explore, &gh, tickets);
    }
    let file = explore.tree.nodes().iter().find(|n| n.kind == Kind::File).expect("the file");
    let file = file.key.clone();
    explore.state.borrow_mut().cards.toggle_all(std::slice::from_ref(&file));
    let tickets = explore.follow_choice();
    answer(&mut explore, &gh, tickets);
    let shown = |explore: &Explore| {
        let group = &explore.chosen_groups()[0];
        assert_eq!(group.rows[0].key, file, "what is asked for stays as it came");
        (group.title.clone(), group.rows[0].name.clone())
    };
    assert_eq!(shown(&explore), ("c\u{5d0}".to_string(), path.to_string()));
    explore.state.borrow_mut().texts = ShapedText::new();
    explore.state.borrow().texts.use_up();
    assert_eq!(shown(&explore), ("c\u{fffd}".to_string(), "a\u{fffd}.rs".to_string()));
}

/// The first covered character of some pages that Windows has a font for only in part, and the
/// characters of those pages that no font has.
fn partly_covered() -> (String, Vec<char>) {
    let (mut firsts, mut missing) = (String::new(), Vec::new());
    for page in [0x1b0_u32, 0xfd, 0x134, 0xfc, 0x101, 0x124, 0x113, 0x105] {
        let mut first = true;
        for c in (page << 8..(page + 1) << 8).filter_map(char::from_u32) {
            let alone = c.to_string();
            if mask_unassigned(&alone) != alone || unsafe_to_draw(c) {
                continue;
            }
            let text = super::shaped::shape(&alone, UI_FONT);
            let mut glyphs = text.buffer().layout_runs().flat_map(|run| run.glyphs.iter());
            if glyphs.any(|glyph| glyph.glyph_id == 0) {
                missing.push(c);
            } else if std::mem::take(&mut first) {
                firsts.push(c);
            }
        }
    }
    (firsts, missing)
}

/// Not a check: how long the window stands still for titles made of 200 different characters no
/// installed font has, as many as one commit shows at once: 50 comments, 10 pull requests and
/// `HOSTILE_FILES` files, in a window `HOSTILE_WIDTH` wide. `HOSTILE_FROM=19968` (Chinese) is the
/// harmless control. `HOSTILE_KIND` picks other titles: `mixed` for [`mixed_word`]s, `one` for one
/// character of a usual script that no font has, `partly` for characters of pages that a font has
/// only in part, `arabic` for a second control.
#[test]
#[ignore = "a measurement"]
fn how_long_titles_stop_the_window() {
    crate::theme::register_bundled_fonts_for_test();
    let files = set("HOSTILE_FILES").unwrap_or(100) as usize;
    let from = set("HOSTILE_FROM").unwrap_or(0x17000) as u32;
    let kind = std::env::var("HOSTILE_KIND").unwrap_or_default();
    let (firsts, missing) = if kind == "partly" { partly_covered() } else { Default::default() };
    let title = |n: usize| -> String {
        let text: String = match kind.as_str() {
            "mixed" => (0..67).flat_map(|w| mixed_word(n * 67 + w)).collect(),
            // Thaana.
            "one" => format!("{n} {}", "\u{780} ".repeat(100)),
            "partly" => {
                let more = (0..192).map(|c| missing[(n * 192 + c) % missing.len()]);
                firsts.chars().chain(more).collect()
            }
            "arabic" => (0..200)
                .map(|c| match c % 6 {
                    5 => ' ',
                    _ => char::from_u32(0x627 + ((n * 7 + c) % 28) as u32).expect("a letter"),
                })
                .collect(),
            _ => (0..200)
                .filter_map(|c| char::from_u32(from + ((n * 200 + c) % 6000) as u32))
                .collect(),
        };
        text.chars().take(200).collect()
    };
    let mut stranger = Stranger::new(&mut fastrand::Rng::with_seed(1));
    let named: Vec<String> = (0..files)
        .map(|n| {
            format!(
                r#"{{"filename":{},"status":"modified","additions":1,"deletions":0,"patch":"@@ -1 +1 @@\n+a","blob_url":null}}"#,
                json(&format!("{n}{}", title(n)))
            )
        })
        .collect();
    stranger.files = format!(r#"{{"html_url":"u","parents":[1],"files":[{}]}}"#, named.join(","));
    let prs: Vec<String> = (0..10)
        .map(|n| {
            format!(
                r#"{{"number":{n},"title":{},"body":"b","state":"OPEN","isDraft":false,"url":"u","author":null,"comments":{{"totalCount":0}}}}"#,
                json(&title(1000 + n))
            )
        })
        .collect();
    let comments: Vec<String> = (0..50)
        .map(|n| {
            format!(
                r#"{{"__typename":"CommitComment","id":"c{n}","author":{{"login":"a"}},"body":{},"createdAt":"2026-12-01T12:00:00Z","url":"u"}}"#,
                json(&title(2000 + n))
            )
        })
        .collect();
    stranger.extras = format!(
        r#"{{"data":{{"repository":{{"object":{{"associatedPullRequests":{{{PAGE},"nodes":[{}]}},"comments":{{{PAGE},"nodes":[{}]}}}}}}}}}}"#,
        prs.join(","),
        comments.join(",")
    );
    let gh = GhService::with_runner(Arc::new(stranger));
    let mut explore = Explore::new();
    explore.open = true;
    explore.login = Some("me".into());
    let tickets = explore.connect();
    answer(&mut explore, &gh, tickets);
    for kind in [Kind::Repo, Kind::Commit] {
        let first = explore.tree.nodes().iter().find(|n| n.kind == kind).expect("one").key.clone();
        explore.tree.set_open(&first, true);
        let tickets = explore.loader.open(&first, &mut explore.tree);
        let start = Instant::now();
        answer(&mut explore, &gh, tickets);
        println!("{kind:?} read into the map: {:.2?}", start.elapsed());
    }
    let keys: Vec<Key> = explore.tree.nodes().iter().map(|n| n.key.clone()).collect();
    keys.iter().for_each(|key| explore.tree.set_open(key, true));
    let items: Vec<Key> =
        explore.tree.nodes().iter().filter(|n| n.key.is_item()).map(|n| n.key.clone()).collect();
    let size = set("HOSTILE_WIDTH").unwrap_or(1900) as f32;
    let mut rig = Rig::new(size, size * 0.55);
    let mut ms = 0;
    let mut frames = |explore: &Explore, what: &str| {
        let all = Instant::now();
        let mut taken = [Duration::ZERO; 8];
        for frame in &mut taken {
            ms += 200;
            let one = Instant::now();
            rig.draw(ms, screen(explore));
            *frame = one.elapsed();
        }
        taken.sort_unstable_by(|a, b| b.cmp(a));
        let all = all.elapsed();
        println!("{what}: slowest frame {:.2?}, next {:.2?}, eight frames {all:.2?}", taken[0], taken[1]);
    };
    println!("{} items", items.len());
    frames(&explore, "opened");
    let show = |explore: &Explore, command: Command| {
        explore.state.borrow_mut().command(&explore.tree, command);
    };
    show(&explore, Command::Show(items[0].clone()));
    frames(&explore, "the first item");
    for scale in [0.45, 1.0, 0.45, 0.6] {
        show(&explore, Command::ZoomTo(scale));
        frames(&explore, &format!("zoom {scale}"));
    }
    for at in [items.len() / 3, items.len() * 2 / 3, items.len() - 1, 0] {
        show(&explore, Command::Show(items[at].clone()));
        frames(&explore, &format!("item {at}"));
    }
    show(&explore, Command::ZoomTo(0.45));
    frames(&explore, "zoom 0.45 again");
    explore.state.borrow_mut().cards.toggle_all(&items);
    let tickets = explore.follow_choice();
    answer(&mut explore, &gh, tickets);
    frames(&explore, "all chosen");
    show(&explore, Command::Fit);
    frames(&explore, "fit");
}
