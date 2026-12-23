//! Tests where the Explore modules meet: patch to rows, tree to camera, refresh to cards.

use std::sync::Arc;
use std::time::Instant;

use chrono::{Duration, FixedOffset, TimeZone, Utc};
use git_canvas_core::browse::patch::{parse_patch, LINE_LIMIT};
use git_canvas_core::browse::{
    Ci, CommitDetail, CommitEntry, FileDiff, FileStatus, History, RepoEntry, RepoId, Sha,
};
use iced::widget::{column, container, scrollable};
use iced::{Element, Length, Point, Rectangle, Size, Vector};

use super::camera::{Camera, MAX_SCALE};
use super::cards::{Cards, Edge};
use super::chrome::breadcrumb;
use super::diff_text::{Columns, DiffText, Wrapped};
use super::key::Key;
use super::layout::{bounds, layout};
use super::side::{chosen_list, ChosenGroup, ChosenRow};
use super::tree::{Branch, Tree};
use crate::glass::{self, glass_panel};
use crate::ui_audit_tests::measure_and_audit;
use crate::views::glass_gpu::SurfaceInput;
use crate::views::shell::{shell, ShellProps};

fn file(path: &str, patch: &str) -> FileDiff {
    FileDiff {
        path: path.into(),
        old_path: None,
        status: FileStatus::Modified,
        added: 1,
        removed: 1,
        lines: Some(parse_patch(patch)),
        url: String::new(),
    }
}

/// Every line is in a row, `row_of_line` agrees, the pieces give the text back and marks cut at
/// characters.
fn check_wrapping(patch: &str) {
    let text = DiffText::new(&file("a.rs", patch));
    for two in [false, true] {
        for room in [0.0, 1.0, 7.5, 40.0, 1e9] {
            let wrapped = Wrapped::new(&text, Columns { two, left: room, right: room });
            let mut seen = vec![false; text.lines().len()];
            let mut top = 0;
            for row in wrapped.rows() {
                assert_eq!(row.top, top);
                assert!(row.height >= 1, "{row:?}");
                top += row.height;
                for line in [row.left, row.right].into_iter().flatten() {
                    seen[line] = true;
                }
            }
            assert!(seen.iter().all(|&seen| seen), "a line is in no row: two={two}");
            assert_eq!(wrapped.height(), top);
            for (at, line) in text.lines().iter().enumerate() {
                let row = wrapped.rows()[wrapped.row_of_line(at)];
                assert!(row.left == Some(at) || row.right == Some(at));
                for right in [false, true] {
                    let joined: String = wrapped
                        .pieces(&text, at, right)
                        .iter()
                        .map(|piece| &line.text[piece.bytes.clone()])
                        .collect();
                    assert_eq!(joined, line.text);
                }
                if let Some(mark) = text.mark(at) {
                    assert!(!line.text[mark].is_empty());
                }
            }
        }
    }
}

#[test]
fn hostile_patches_reach_rows_without_losing_or_reordering_anything() {
    let patches = [
        "",
        "@@",
        "@@ -a +b @@\n+x\n",
        "@@ -1 +1 @@\r\n-a\tb\r\n+a\tc\r\n\\ No newline at end of file\r\n",
        "@@ -1 +1 @@\n-x\n\\ No newline at end of file\n+x\n\\ No newline at end of file",
        "@@ -1 +1 @@\n-let a = \"\u{202e}} \u{2066}// x\u{2069}\";\n+let a = \"\u{200f}\u{61c}\u{0}\u{1b}[31m\";\n",
        "@@ -1 +1 @@\n-e\u{302}\u{301}\u{323} 👨\u{200d}👩\u{200d}👧 🇻🇳\n+e\u{302}\u{301} 👨\u{200d}👩 🇻🇳🇯\n",
        "@@ -1 +1 @@\n-\u{301}\u{301}\u{200d}\u{fe0f}\n+\u{200b}\u{feff}\u{2060}\n",
        "@@ -4294967295,2 +4294967295,2 @@\n a\n-b\n+c\n",
        "@@ -1,9 +1,9 @@\n\n \n+\n-\n",
    ];
    for patch in patches {
        check_wrapping(patch);
        let lines = parse_patch(patch);
        assert!(
            lines.iter().all(|line| !line.text.chars().any(git_canvas_core::browse::patch::unsafe_to_draw)),
            "{patch:?}"
        );
    }
}

#[test]
fn a_one_megabyte_line_and_twenty_thousand_lines_open_quickly() {
    let one = format!("@@ -1 +1 @@\n-{}\n+{}\n", "a;".repeat(512 * 1024), "a,".repeat(512 * 1024));
    let many: String = std::iter::once("@@ -1,10000 +1,10000 @@\n".to_string())
        .chain((0..10_000).map(|at| format!("-\tlet wait_{at} = delay({at});\r\n+\tlet wait_{at} = pause({at}); // đợi 中 🚀\r\n")))
        .collect();
    for (name, patch, lines) in [("1 MB line", one, 3), ("20,000 lines", many, 20_001)] {
        // Fonts load once in the app's life.
        super::diff_text::width("中🚀");
        let start = Instant::now();
        let text = DiffText::new(&file("min.js", &patch));
        let wrapped = Wrapped::new(&text, Columns { two: true, left: 40.0, right: 40.0 });
        let taken = start.elapsed();
        println!("{name}: parsed, paired and wrapped in {taken:?}, {} text rows", wrapped.height());
        assert_eq!(text.lines().len(), lines);
        assert!(text.lines().iter().all(|line| line.text.chars().count() <= LINE_LIMIT));
        assert!(taken < std::time::Duration::from_secs(if cfg!(debug_assertions) { 6 } else { 1 }), "{name}: {taken:?}");
    }
}

fn repo(at: usize) -> RepoId {
    RepoId::parse(&format!("o/r{at}")).expect("repo")
}

fn sha(at: usize) -> Sha {
    Sha::parse(&format!("{at:040x}")).expect("sha")
}

fn entry(id: RepoId) -> RepoEntry {
    RepoEntry { id, private: true, url: String::new() }
}

fn history(from: usize, count: usize, title: &str, next: bool) -> History {
    let start = Utc.with_ymd_and_hms(2026, 12, 23, 12, 0, 0).single().expect("date");
    let commits = (from..from + count)
        .map(|at| CommitEntry {
            sha: sha(at),
            title: title.to_string(),
            author: "a".into(),
            at: start - Duration::hours(at as i64 * 5),
            added: u32::MAX,
            removed: u32::MAX,
            ci: Ci::Failed,
            parents: 1,
            url: String::new(),
        })
        .collect();
    History { commits, next: next.then(|| "cursor".to_string()) }
}

fn utc7() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).expect("offset")
}

fn detail(paths: &[String]) -> CommitDetail {
    CommitDetail {
        files: paths.iter().map(|path| Arc::new(file(path, "@@ -1 +1 @@\n-a\n+b\n"))).collect(),
        next_files: None,
        prs: Vec::new(),
        comments: Vec::new(),
        merge: false,
        gaps: Vec::new(),
    }
}

/// Every open day and every commit with its files.
fn big_tree() -> Tree {
    let mut tree = Tree::new();
    tree.set_repos((0..4).map(|at| entry(repo(at))).collect());
    tree.add_history(&repo(0), history(0, 600, "t", true), true, utc7());
    tree.add_history(&repo(1), history(0, 0, "t", false), true, utc7());
    tree.add_history(&repo(2), history(0, 1, "t", false), true, utc7());
    tree.set_branch(&Key::Repo(repo(3)), Branch::Failed("x".repeat(100_000).as_str().into()));
    for at in 0..600 {
        let files: Vec<String> = (0..at % 4).map(|f| format!("src/{f}.rs")).collect();
        tree.set_detail(&repo(0), &sha(at), &detail(&files));
    }
    tree
}

fn open_all(tree: &mut Tree, open: bool) {
    let keys: Vec<Key> = tree.nodes().iter().skip(1).map(|node| node.key.clone()).collect();
    for key in keys {
        tree.set_open(&key, open);
    }
}

fn check_camera(camera: &Camera) {
    let scale = camera.scale();
    assert!(scale.is_finite() && scale > 0.0 && scale <= MAX_SCALE, "scale {scale}");
    let at = camera.to_screen(Point::new(10.0, -20.0));
    assert!(at.x.is_finite() && at.y.is_finite(), "{at:?}");
    let back = camera.to_world(at);
    assert!(back.x.is_finite() && back.y.is_finite(), "{back:?}");
}

#[test]
fn hundreds_of_commits_lay_out_without_overlap_and_the_camera_takes_any_view() {
    let mut tree = big_tree();
    for open in [true, false] {
        open_all(&mut tree, open);
        let rects = layout(&tree);
        let mut shown: Vec<Rectangle> = rects.iter().flatten().copied().collect();
        shown.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        for pair in shown.windows(2) {
            if pair[0].x == pair[1].x {
                assert!(pair[1].y >= pair[0].y + pair[0].height - 0.01, "overlap: {pair:?}");
            }
        }
        let world = bounds(&rects);
        let views = [
            Size::new(0.0, 0.0),
            Size::new(1.0, 1.0),
            Size::new(0.0, 700.0),
            Size::new(f32::NAN, 700.0),
            Size::new(f32::INFINITY, 700.0),
            Size::new(-5.0, -5.0),
            Size::new(852.0, 696.0),
        ];
        let mut camera = Camera::new();
        for (at, view) in views.into_iter().cycle().take(200).enumerate() {
            match at % 8 {
                0 => camera.fit_all(world, view),
                1 => camera.fit(world, view, 1.0),
                2 => camera.zoom_at(f32::NAN, Point::new(view.width, view.height)),
                3 => camera.zoom_at(1.25, Point::new(view.width / 2.0, view.height / 2.0)),
                4 => camera.pan(Vector::new(view.width, f32::NAN)),
                5 => camera.zoom_to(f32::MIN_POSITIVE, Point::ORIGIN),
                6 => {
                    let state = camera.state();
                    camera.restore(state);
                }
                _ => camera.release(Vector::new(1e6, -1e6)),
            }
            camera.tick([0.0, 0.008, f32::NAN, 10.0][at % 4]);
            check_camera(&camera);
        }
        for _ in 0..1000 {
            if !camera.tick(0.016) {
                break;
            }
        }
        assert!(!camera.tick(0.016), "the camera comes to rest");
    }
}

#[test]
fn files_still_there_after_a_refresh_keep_their_cards_even_while_filled() {
    let mut tree = Tree::new();
    tree.set_repos(vec![entry(repo(0))]);
    tree.add_history(&repo(0), history(0, 3, "t", false), true, utc7());
    let paths: Vec<String> = ["a", "b", "c"].map(String::from).into();
    tree.set_detail(&repo(0), &sha(0), &detail(&paths));
    let files = tree.files(&Key::Commit(repo(0), sha(0)));
    let mut cards = Cards::new();
    cards.toggle_all(&files);
    let pulled = cards.pull_out(&files[1], None).expect("pulled");
    let shared = cards.all().find(|card| card.shared).expect("shared").id;
    for filled in [pulled, shared] {
        cards.fill(filled, Size::new(900.0, 600.0));
        tree.add_history(&repo(0), history(0, 3, "t", false), true, utc7());
        cards.retain(|key| tree.find(key).is_some());
        assert_eq!(cards.chosen().count(), 3);
        assert_eq!(cards.filled(), Some(filled));
        for view in [Size::ZERO, Size::new(1.0, 1.0), Size::new(f32::NAN, f32::NAN)] {
            cards.refit(view);
            cards.drag_edge(filled, Edge::Corner, Point::new(f32::NAN, 0.0), Rectangle::with_size(view));
            cards.place(f32::NAN, f32::NAN, view);
            cards.snap();
            let rect = cards.get(filled).expect("card").rect();
            assert!(rect.width >= 0.0 && rect.height >= 0.0 && rect.x.is_finite(), "{rect:?}");
        }
        cards.unfill();
    }
    // The commit is gone from the new first page: its cards close, a fill with them.
    cards.fill(pulled, Size::new(900.0, 600.0));
    tree.add_history(&repo(0), history(1, 2, "t", false), true, utc7());
    cards.retain(|key| tree.find(key).is_some());
    assert_eq!((cards.all().count(), cards.filled()), (0, None));
}

/// A screen with the chosen list in the sidebar and the breadcrumb over the map.
fn screen<'a>(groups: &[ChosenGroup], tree: &Tree, selected: &Key) -> Element<'a, Key> {
    let list = scrollable(container(chosen_list(groups, |key| key)).padding([0, 10]))
        .height(Length::Fill)
        .style(glass::scrollable_style);
    let main = column![breadcrumb(tree, Some(selected), |key| key)].width(Length::Fill);
    shell(ShellProps {
        sidebar: glass_panel(list),
        rail: iced::widget::space().into(),
        steps: None,
        map: Some(glass_panel(main)),
        stage: 1.0,
        exploring: true,
        scale: 1.0,
        surface: SurfaceInput::STILL,
    })
}

#[test]
fn hostile_names_stay_inside_the_sidebar_and_the_breadcrumb_at_every_size() {
    crate::theme::register_bundled_fonts_for_test();
    let names = [
        "\u{fdfd}".repeat(60),
        "W".repeat(300),
        "漢".repeat(300),
        "👨\u{200d}👩\u{200d}👧".repeat(60),
        format!("a{}", "\u{301}".repeat(500)),
        "שלום עולם مرحبا ".repeat(20),
        format!("x\u{202e}{}\u{0}\n\ty", "\u{2066}".repeat(50)),
        String::new(),
    ];
    let mut failures = Vec::new();
    for name in &names {
        let mut tree = Tree::new();
        let long = RepoId::parse(&format!("{}/{}", "o".repeat(100), "W".repeat(100))).expect("repo");
        tree.set_repos(vec![entry(long.clone())]);
        tree.add_history(&long, history(0, 1, name, false), true, utc7());
        tree.set_detail(&long, &sha(0), &detail(&[format!("src/{name}.rs")]));
        let selected = tree.files(&Key::Commit(long.clone(), sha(0)))[0].clone();
        // As the panel does: titles cleaned by the tree.
        let shown = tree.get(&selected).expect("file").title.clone();
        let commit = tree.get(&Key::Commit(long, sha(0))).expect("commit").title.clone();
        let rows = vec![ChosenRow { key: selected.clone(), name: shown, added: u32::MAX, removed: u32::MAX, pulled: true }];
        let groups = [ChosenGroup { title: commit, meta: "abc1234 · 23/12/2026".into(), ci: Ci::Running, rows }];
        for size in [Size::new(1120.0, 720.0), Size::new(1360.0, 860.0), Size::new(1900.0, 980.0)] {
            let (_, found, violations) =
                measure_and_audit(screen(&groups, &tree, &selected), size, "hostile");
            let sample: String = name.chars().take(6).collect();
            failures.extend(violations.iter().map(|v| format!("{sample:?} {}", v.chars().take(200).collect::<String>())));
            for (at, text) in &found.texts {
                let in_sidebar = at.x < 244.0;
                let right = if in_sidebar { 244.0 } else { size.width - 12.0 };
                if at.x + at.width > right + 0.5 {
                    let text: String = text.chars().take(12).collect();
                    failures.push(format!("{sample:?} at {size:?}: {text:?} ends at {} past {right}", at.x + at.width));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Branches with pull request comments under them, which stand indented in their column.
#[test]
fn no_two_nodes_overlap_when_everything_in_a_large_sample_is_open() {
    let mut tree = super::sample::sample(600).0;
    open_all(&mut tree, true);
    let rects: Vec<Rectangle> = layout(&tree).into_iter().flatten().collect();
    assert_eq!(rects.len(), tree.nodes().len());
    for (at, a) in rects.iter().enumerate() {
        for b in &rects[at + 1..] {
            let apart = a.x + a.width <= b.x + 0.01
                || b.x + b.width <= a.x + 0.01
                || a.y + a.height <= b.y + 0.01
                || b.y + b.height <= a.y + 0.01;
            assert!(apart, "{a:?} overlaps {b:?}");
        }
    }
}

#[test]
fn a_commit_whose_extras_failed_does_not_say_there_is_nothing() {
    use git_canvas_core::browse::{BrowseError, BrowseErrorKind, Gap};
    let mut tree = Tree::new();
    tree.set_repos(vec![entry(repo(0))]);
    tree.add_history(&repo(0), history(0, 1, "t", false), true, utc7());
    let mut got = detail(&[]);
    let error = BrowseError { kind: BrowseErrorKind::Timeout, message: "Quá hạn".into() };
    got.gaps = vec![Gap::Extras(error)];
    tree.set_detail(&repo(0), &sha(0), &got);
    let commit = Key::Commit(repo(0), sha(0));
    assert_ne!(tree.get(&commit).expect("commit").branch, Branch::Empty);
}
