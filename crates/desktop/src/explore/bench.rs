//! `--explore-bench <csv> --size WxH [--software]`: Explore on made-up data in a window of its
//! own, driven by a script, with its frame times written to a file. No account is read, nothing
//! is asked of GitHub and nothing of the app's storage is touched.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use std::sync::Arc;

use chrono::FixedOffset;
use git_canvas_core::browse::CommitDetail;
use git_canvas_core::models::{AuthMode, GitHubAccountStatus};
use git_canvas_core::workflow::{RepoVisibility, StepId, TargetRepoMeta};
use iced::{window, Element, Size, Task};

use super::key::Key;
use super::load::{Reply, Request};
use super::sample::sample;
use super::tree::Tree;
use super::{Explore, ViewProps};
use crate::glass::glass_panel;
use crate::theme;
use crate::views::glass_gpu::SurfaceInput;
use crate::views::shell::{shell, ShellProps};
use crate::views::sidebar::{
    sidebar, ExploreEntry, RepoChipTone, SidebarProps, StepGlyph, StepRow,
};

mod data;
pub(crate) mod driver;
pub(crate) mod script;

/// Logical px of the window `--size` may ask for.
const DEFAULT_SIZE: (u16, u16) = (1360, 860);
const WIDTHS: std::ops::RangeInclusive<u16> = 800..=3840;
const HEIGHTS: std::ops::RangeInclusive<u16> = 600..=2160;
const NODES: usize = 600;
/// Lines of the long file the scroll and the drags work on, and of the other cards.
const LONG_LINES: usize = 2000;
const OTHER_LINES: usize = 80;
pub(crate) const LOGIN: &str = "mau";
const BACKEND_VAR: &str = "ICED_BACKEND";
const SOFTWARE_BACKEND: &str = "tiny-skia";
/// The window is closed by force this long after the start, whatever it is doing.
const HARD_STOP: Duration = Duration::from_secs(60);

/// What follows `--explore-bench`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub file: PathBuf,
    /// The window asked for, logical px; the system may give another.
    pub size: (u16, u16),
    pub software: bool,
}

impl Args {
    /// `None` when the command line does not ask for the bench.
    pub fn parse(args: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
        Self::parse_for("--explore-bench", args)
    }

    /// The same for a bench that `bench` asks for.
    pub(crate) fn parse_for(
        bench: &str,
        args: impl Iterator<Item = String>,
    ) -> Result<Option<Args>, String> {
        let args: Vec<String> = args.collect();
        if !args.iter().any(|arg| arg == bench) {
            return Ok(None);
        }
        let mut parsed = Args { file: PathBuf::new(), size: DEFAULT_SIZE, software: false };
        let mut rest = args.iter();
        while let Some(flag) = rest.next() {
            let mut value = || rest.next().ok_or(format!("{flag} needs a value"));
            match flag.as_str() {
                _ if flag == bench => parsed.file = PathBuf::from(value()?),
                "--software" => parsed.software = true,
                "--size" => {
                    let text = value()?;
                    parsed.size = text
                        .split_once('x')
                        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                        .filter(|(w, h)| WIDTHS.contains(w) && HEIGHTS.contains(h))
                        .ok_or(format!("--size takes 800x600 to 3840x2160, not {text}"))?;
                }
                other => return Err(format!("unknown argument {other}")),
            }
        }
        Ok(Some(parsed))
    }
}

#[derive(Debug, Clone)]
enum Message {
    /// What Explore publishes; the bench answers none of it, so nothing is ever asked for.
    Explore,
    /// The scene was changed by hand: build the view anew.
    Rebuild,
    /// The bench is at rest: the glass stops drifting.
    Rest,
    /// The bench is over; this is its file.
    Benched(String),
}

/// The file of `sample` that has 2,000 lines.
const LONG_FILE: &str = "src/generated/bảng_màu.rs";

/// The files put on the cards, the long one first, each of another commit.
fn chosen(tree: &Tree) -> Vec<Key> {
    let files = || {
        tree.nodes().iter().filter_map(|node| match &node.key {
            Key::File(repo, sha, path) => Some((&node.key, (repo, sha), &**path)),
            _ => None,
        })
    };
    let long = files().find(|(.., path)| *path == LONG_FILE);
    let mut commits: Vec<_> = long.iter().map(|long| long.1).collect();
    let mut keys: Vec<Key> = long.iter().map(|long| long.0.clone()).collect();
    // The picture has no lines to show.
    for (key, commit, _) in files().filter(|(.., path)| !path.ends_with(".png")) {
        if keys.len() < 4 && !commits.contains(&commit) {
            commits.push(commit);
            keys.push(key.clone());
        }
    }
    keys
}

/// An Explore with `sample(NODES)` on the map and, for the files of [`chosen`], the text of
/// `data::modified`. It has the look of an account but no way to one: the tickets of its loader
/// are answered here and no request is ever run.
pub(crate) fn sample_explore() -> Explore {
    let mut explore = Explore::new();
    explore.open = true;
    explore.login = Some(LOGIN.into());
    // Before the sample: a new account empties the tree.
    let _ = explore.loader.set_account(Some(LOGIN), &mut explore.tree);
    let (tree, details) = sample(NODES);
    explore.tree = tree;
    let offset = FixedOffset::east_opt(0).expect("UTC");
    let keys = chosen(&explore.tree);
    for key in &keys {
        for ticket in explore.loader.need(key, &mut explore.tree) {
            let Request::Commit(repo, sha) = ticket.request else { continue };
            let found = details.iter().find(|(r, s, _)| (r, s) == (&repo, &sha));
            let Some((.., detail)) = found else { continue };
            let mut detail = CommitDetail::clone(detail);
            for file in &mut detail.files {
                let is = |key: &Key| {
                    matches!(key, Key::File(r, s, path)
                        if (r, s) == (&repo, &sha) && **path == *file.path)
                };
                if let Some(at) = keys.iter().position(is) {
                    let lines = if at == 0 { LONG_LINES } else { OTHER_LINES };
                    *file = Arc::new(data::modified(file, lines));
                }
            }
            let reply = Reply::Commit(repo, sha, Ok(Arc::new(detail)));
            let _ = explore.loader.receive(ticket.id, reply, offset, &mut explore.tree);
        }
    }
    explore.loader.hold(&keys);
    explore
}

/// [`sample_explore`] not yet on screen: the app opens it.
pub(crate) fn sample_explore_closed() -> Explore {
    let mut explore = sample_explore();
    explore.open = false;
    explore
}

/// The made-up account the sidebar names.
pub(crate) fn account() -> GitHubAccountStatus {
    GitHubAccountStatus {
        gh_installed: true,
        authenticated: true,
        login: Some(LOGIN.into()),
        name: Some("Người dùng mẫu".into()),
        avatar_url: None,
        html_url: None,
        user_id: None,
        noreply_email: None,
        verified_emails: Vec::new(),
        email_scope_missing: false,
        error: None,
    }
}

/// The sidebar as the app shows it beside Explore, of made-up facts.
fn sidebar_props<'a>(
    account: &'a GitHubAccountStatus,
    below: Option<Element<'a, Message>>,
) -> SidebarProps<'a, Message> {
    let labels = ["Đồng bộ GitHub", "Repo đích", "Tô biểu đồ", "Tạo commit", "Push lên GitHub"];
    let steps = StepId::all().map(|id| StepRow {
        id,
        label: labels[id.index()],
        glyph: StepGlyph::Number(id.as_u8()),
        trailing: None,
    });
    SidebarProps {
        auth_mode: AuthMode::Gh,
        account: Some(account),
        synced_user: Some(LOGIN),
        avatar_handle: None,
        target_meta: TargetRepoMeta {
            visibility: RepoVisibility::Private,
            github_web_url: None,
            display_remote: Some("mau/contribution-repo".into()),
            repo_parent_path: None,
            repo_leaf_name: Some("contribution-repo".into()),
        },
        is_git_repo: true,
        repo_chip_tone: RepoChipTone::Ready,
        ahead_count: 2,
        branch: Some("main"),
        selected_step_id: StepId::Sync,
        active_drawer: None,
        is_syncing: false,
        spinner_phase: 0.0,
        reduced_motion: false,
        interactive_chips: true,
        on_toggle_drawer: |_| Message::Explore,
        on_select_step: |_| Message::Explore,
        steps,
        handover: None,
        explore: ExploreEntry { selected: true, on_select: Message::Explore, below },
        on_set_language: |_| Message::Explore,
        update: None,
    }
}

struct Bench {
    account: GitHubAccountStatus,
    explore: Explore,
    drive: RefCell<driver::Drive>,
    file: PathBuf,
    software: bool,
    resting: bool,
}

impl Bench {
    fn new(file: PathBuf, software: bool) -> Self {
        let drive = RefCell::new(driver::Drive::new(software));
        let explore = sample_explore();
        Self { account: account(), explore, drive, file, software, resting: false }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // Every message builds the view anew, which is all these two ask for.
            Message::Explore | Message::Rebuild => {}
            Message::Rest => self.resting = true,
            Message::Benched(csv) => {
                // No console and nobody waiting at it: the exit code is the report.
                if std::fs::write(&self.file, csv).is_err() {
                    std::process::exit(1);
                }
                return iced::exit();
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let map = self.explore.view(ViewProps {
            still: false,
            awake: true,
            has_account: true,
            on_sign_in: Message::Rebuild,
            wrap: |_| Message::Explore,
        });
        let backend = if self.software { SOFTWARE_BACKEND } else { "wgpu" };
        let map = driver::driver(map, &self.explore, &self.drive, backend);
        let below = self.explore.chosen(|_| Message::Explore);
        let side = sidebar(sidebar_props(&self.account, below));
        // The glass moves behind the map as in the app, and stands still at rest.
        let drift = !self.software && !self.resting;
        let surface = SurfaceInput { awake: drift, drift, ..SurfaceInput::STILL };
        shell(ShellProps {
            sidebar: glass_panel(side),
            rail: iced::widget::space().into(),
            steps: None,
            map: Some(glass_panel(map)),
            stage: 1.0,
            exploring: true,
            scale: 1.0,
            surface,
        })
    }
}

/// What every bench does before its window opens: the file is started, the process is given
/// [`HARD_STOP`] to live, and for `--software` the exe is run again with tiny-skia asked for,
/// this one ending with it.
pub(crate) fn prepare(args: &Args) -> iced::Result {
    let failed = |err: std::io::Error| iced::Error::WindowCreationFailed(Box::new(err));
    // A path that cannot be written is found before the run, and a run that dies leaves only
    // the header.
    std::fs::write(&args.file, format!("{}\n", script::HEADER)).map_err(failed)?;
    crate::views::glass_gpu::log_gpu_loss_beside(&args.file);

    // A window that hangs, or is minimised and gets no frames, is ended all the same.
    std::thread::spawn(|| {
        std::thread::sleep(HARD_STOP);
        std::process::exit(2);
    });

    // iced picks the renderer from the environment, and setting it here would need unsafe code:
    // the same exe is started again with the variable set.
    if args.software && std::env::var_os(BACKEND_VAR).is_none_or(|v| v != SOFTWARE_BACKEND) {
        let status = std::env::current_exe()
            .and_then(|exe| {
                std::process::Command::new(exe)
                    .args(std::env::args_os().skip(1))
                    .env(BACKEND_VAR, SOFTWARE_BACKEND)
                    .status()
            })
            .map_err(failed)?;
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

/// Runs the bench window until its script is over.
pub fn run(args: Args) -> iced::Result {
    prepare(&args)?;
    let size = Size::new(args.size.0.into(), args.size.1.into());
    let builder = theme::BUNDLED_FONTS.into_iter().fold(
        iced::application(
            move || {
                let app = Bench::new(args.file.clone(), args.software);
                // Asked for once: rows measured without the focus say so.
                let focus = window::latest().and_then(window::gain_focus);
                (app, focus)
            },
            Bench::update,
            Bench::view,
        )
        .title("Explore bench")
        .theme(|_: &Bench| theme::dark_theme())
        .default_font(theme::UI_FONT),
        |app, bytes| app.font(bytes),
    );
    builder
        .executor::<crate::SingleWorkerTokioExecutor>()
        .window(window::Settings { size, icon: crate::load_window_icon(), ..Default::default() })
        .run()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use git_canvas_core::browse::{FileStatus, LineKind};
    use iced::advanced::widget::Operation;
    use iced::{Event, Rectangle};
    use iced_runtime::user_interface::{Cache, UserInterface};

    use super::*;
    use crate::explore::card_source::SectionText;
    use crate::explore::diff_text::DiffText;
    use crate::widgets::test_rig::Rig;
    use crate::explore::map::Details;
    use crate::explore::tree::Branch;

    fn parse(line: &str) -> Result<Option<Args>, String> {
        Args::parse(line.split_whitespace().map(String::from))
    }

    #[test]
    fn the_flags_parse_and_default() {
        assert_eq!(parse(""), Ok(None));
        assert_eq!(parse("--software"), Ok(None));
        let plain = Args { file: "out/run.csv".into(), size: (1360, 860), software: false };
        assert_eq!(parse("--explore-bench out/run.csv"), Ok(Some(plain.clone())));
        assert_eq!(
            parse("--software --size 1900x980 --explore-bench out/run.csv"),
            Ok(Some(Args { size: (1900, 980), software: true, ..plain }))
        );
    }

    #[test]
    fn bad_flags_are_rejected() {
        for bad in [
            "--explore-bench",
            "--explore-bench a.csv --what",
            "--explore-bench a.csv --size",
            "--explore-bench a.csv --size 799x860",
            "--explore-bench a.csv --size 3841x860",
            "--explore-bench a.csv --size 1200x2161",
            "--explore-bench a.csv --size 1200",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_sample_has_600_nodes_and_the_text_of_its_chosen_files() {
        let explore = sample_explore();
        assert_eq!(explore.tree.nodes().len(), 600);
        assert!(explore.tree.nodes().iter().all(|node| node.branch != Branch::Loading));
        let keys = chosen(&explore.tree);
        assert_eq!(keys.len(), 4);
        for (at, key) in keys.iter().enumerate() {
            let SectionText::Diff(file) = explore.section(key) else { panic!("{at}: no text") };
            let lines = file.lines.as_ref().map_or(0, Vec::len);
            assert_eq!(at == 0, lines > 2000, "{at}: {lines}");
            assert!(lines > 0);
        }
        // The map is on screen without a login to read with.
        assert!(explore.is_open() && explore.login().is_some());
    }

    /// A bench played with the whole window until `phase` begins.
    fn played_to(phase: script::Phase, size: (f32, f32)) -> Bench {
        let bench = Bench::new("unused.csv".into(), true);
        let mut rig = Rig::new(size.0, size.1);
        let start = Instant::now();
        for frame in 0..2000 {
            let now = start + Duration::from_millis(frame * 25);
            let redraw = Event::Window(window::Event::RedrawRequested(now));
            rig.send(bench.view(), &[redraw]);
            if bench.drive.borrow().bench.phase == phase {
                return bench;
            }
        }
        panic!("{phase:?} never came");
    }

    #[test]
    fn the_long_file_is_a_modification_of_2000_lines() {
        let explore = sample_explore();
        let keys = chosen(&explore.tree);
        for (at, key) in keys.iter().enumerate() {
            let SectionText::Diff(file) = explore.section(key) else { panic!("{at}: no text") };
            assert_eq!(file.status, FileStatus::Modified);
            let lines = file.lines.as_ref().unwrap();
            let count = |kind| lines.iter().filter(|line| line.kind == kind).count();
            assert_eq!(count(LineKind::Add) as u32, file.added);
            assert_eq!(count(LineKind::Remove) as u32, file.removed);
            assert!(file.added > 0 && file.removed > 0, "{at}");
            if at > 0 {
                continue;
            }
            let body = lines.len() - count(LineKind::Hunk);
            let share = |n: usize| n as f32 / body as f32;
            assert_eq!(body, 2000);
            assert!(count(LineKind::Hunk) >= 5);
            assert!(share(count(LineKind::Context)) >= 0.3);
            // Removed lines that stand beside an added one with a changed word marked.
            let text = DiffText::new(&file);
            let text = &text;
            let marked = |kind| {
                lines.iter().enumerate().filter(move |(i, l)| l.kind == kind && text.mark(*i).is_some())
            };
            let pairs = marked(LineKind::Remove).count().min(marked(LineKind::Add).count());
            assert!(share(2 * pairs) >= 0.3, "{pairs}");
            // Some adds and removes have no partner.
            let lone = |kind, beside| {
                lines.windows(3).any(|w| {
                    w[1].kind == kind && w[0].kind != beside && w[0].kind != kind
                        && w[2].kind != beside && w[2].kind != kind
                })
            };
            assert!(lone(LineKind::Add, LineKind::Remove));
            assert!(lone(LineKind::Remove, LineKind::Add));
            assert!(lines.iter().any(|line| line.text.contains("giữ")));
            assert!(lines.iter().any(|line| line.text.contains("let ")));
            let (mut old, mut new) = (0, 0);
            for line in lines {
                assert!(line.old.is_none_or(|n| n > old) && line.new.is_none_or(|n| n > new));
                (old, new) = (line.old.unwrap_or(old), line.new.unwrap_or(new));
            }
        }
    }

    #[test]
    fn the_filled_frame_wraps_and_fills_both_columns_all_the_way_down() {
        for size in [(1360.0, 860.0), (1900.0, 980.0)] {
            let bench = played_to(script::Phase::CardScroll, size);
            let long = chosen(&bench.explore.tree).swap_remove(0);
            let state = bench.explore.state.borrow();
            let id = state.cards.filled().expect("a filled card");
            assert_eq!(state.cards.holds(&long), Some(id));
            let slot = state.bodies.get(id).and_then(|body| body.slot(&long)).expect("a slot");
            let (wrapped, text) = (slot.wrapped.as_ref().expect("lines"), &slot.source.text);
            // What a frame of this window shows at once, at the least.
            let view = ((size.1 - 150.0) / (12.0 * 1.55)) as usize;
            for rows in wrapped.rows().windows(view) {
                assert!(rows.iter().any(|row| row.height > 1), "{size:?} {}", rows[0].top);
                assert!(rows.iter().any(|row| row.left.is_some()), "{size:?} {}", rows[0].top);
                assert!(rows.iter().any(|row| row.right.is_some()), "{size:?} {}", rows[0].top);
            }
            if size.0 > 1500.0 {
                let mut wraps = 0;
                for row in wrapped.rows() {
                    for (line, right) in [(row.left, false), (row.right, true)] {
                        // A context line is in both columns, and one line.
                        let Some(line) = line.filter(|_| !(right && row.left == row.right)) else {
                            continue;
                        };
                        wraps += usize::from(wrapped.pieces(text, line, right).len() > 1);
                    }
                }
                let share = wraps as f32 / 2000.0;
                assert!((0.25..=0.42).contains(&share), "{share}");
            }
        }
    }

    #[test]
    fn the_sidebar_of_the_app_stands_beside_the_map() {
        #[derive(Default)]
        struct Words(Vec<String>);
        impl Operation for Words {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn text(&mut self, _: Option<&iced::widget::Id>, _: Rectangle, text: &str) {
                self.0.push(text.to_string());
            }
        }
        let bench = Bench::new("unused.csv".into(), true);
        let mut renderer = theme::test_renderer(13.0);
        let size = Size::new(1360.0, 860.0);
        let mut ui = UserInterface::build(bench.view(), size, Cache::new(), &mut renderer);
        let mut words = Words::default();
        ui.operate(&renderer, &mut words);
        for word in ["Contribution Filler", "Khám phá", "Đồng bộ GitHub", "Push lên GitHub", "@mau"] {
            assert!(words.0.iter().any(|w| w.contains(word)), "{word}: {:?}", words.0);
        }
    }
}
