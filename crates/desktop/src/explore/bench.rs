//! `--explore-bench <csv> --size WxH [--software]`: Explore on made-up data in a window of its
//! own, driven by a script, with its frame times written to a file. No account is read, nothing
//! is asked of GitHub and nothing of the app's storage is touched.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use chrono::FixedOffset;
use iced::widget::space;
use iced::{window, Element, Size, Task};

use super::key::Key;
use super::load::{Reply, Request};
use super::sample::sample;
use super::tree::Tree;
use super::{Explore, ViewProps};
use crate::glass::glass_panel;
use crate::theme;
use crate::views::glass_gpu::SurfaceInput;
use crate::views::shell::two_column;

mod driver;
mod script;

/// Logical px of the window `--size` may ask for.
const DEFAULT_SIZE: (u16, u16) = (1360, 860);
const WIDTHS: std::ops::RangeInclusive<u16> = 800..=3840;
const HEIGHTS: std::ops::RangeInclusive<u16> = 600..=2160;
const NODES: usize = 600;
const LOGIN: &str = "mau";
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
        let args: Vec<String> = args.collect();
        if !args.iter().any(|arg| arg == "--explore-bench") {
            return Ok(None);
        }
        let mut parsed = Args { file: PathBuf::new(), size: DEFAULT_SIZE, software: false };
        let mut rest = args.iter();
        while let Some(flag) = rest.next() {
            let mut value = || rest.next().ok_or(format!("{flag} needs a value"));
            match flag.as_str() {
                "--explore-bench" => parsed.file = PathBuf::from(value()?),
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

/// An Explore with `sample(NODES)` on the map and the text of [`chosen`] at hand. It has the
/// look of an account but no way to one: the tickets of its loader are answered here and no
/// request is ever run.
fn sample_explore() -> Explore {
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
            let reply = Reply::Commit(repo, sha, Ok(detail.clone()));
            let _ = explore.loader.receive(ticket.id, reply, offset, &mut explore.tree);
        }
    }
    explore.loader.hold(&keys);
    explore
}

struct Bench {
    explore: Explore,
    drive: RefCell<driver::Drive>,
    file: PathBuf,
    software: bool,
    resting: bool,
}

impl Bench {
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
        let side = self.explore.chosen(|_| Message::Explore).unwrap_or_else(|| space().into());
        // The glass moves behind the map as in the app, and stands still at rest.
        let drift = !self.software && !self.resting;
        let surface = SurfaceInput { awake: drift, drift, ..SurfaceInput::STILL };
        two_column(glass_panel(side), glass_panel(map), 1.0, surface)
    }
}

/// Runs the bench window until its script is over.
pub fn run(args: Args) -> iced::Result {
    let failed = |err: std::io::Error| iced::Error::WindowCreationFailed(Box::new(err));
    // A path that cannot be written is found before the run, and a run that dies leaves only
    // the header.
    std::fs::write(&args.file, format!("{}\n", script::HEADER)).map_err(failed)?;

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

    let size = Size::new(args.size.0.into(), args.size.1.into());
    let builder = theme::BUNDLED_FONTS.into_iter().fold(
        iced::application(
            move || {
                let app = Bench {
                    explore: sample_explore(),
                    drive: RefCell::new(driver::Drive::new(args.software)),
                    file: args.file.clone(),
                    software: args.software,
                    resting: false,
                };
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
    use super::*;
    use crate::explore::card_source::SectionText;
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
}
