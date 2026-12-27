//! Long random walks of a user through the real app, the real core and real git: painting,
//! Auto-fill, previews, commits, undo, pushes to bare repositories in a temporary folder, other
//! years, accounts and folders, closing, ending without a close and starting again, with files
//! that are locked, folders that go away and replies that come late.
//!
//! `World` keeps its own account of what was painted, committed, undone and pushed, and after
//! every step it is compared with the app, with what git says and with the note that carries the
//! painted days to the next start:
//!
//! - the note never holds a day that has become a commit and was not painted since;
//! - when the window loses the focus, a while after a change and at a close, a note that can be
//!   written holds what is painted, with the year and the switch;
//! - the next start has what the note held, however the last run ended.
//!
//! Only `gh` is played, in memory. No request leaves the machine: a fetch that is not made through
//! `gh` is answered here, and git takes `https://github.com/` for the temporary folder.
//!
//! `USER_WALK_SEEDS`, `USER_WALK_FIRST` and `USER_WALK_STEPS` make a longer run.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate};
use git_canvas_core::calendar::{get_range_for_year, YearOption};
use git_canvas_core::gh_cli::{GhFailure, GhRunError, GhRunner, GhService};
use git_canvas_core::git::push_dedicated_repo;
use git_canvas_core::github::build_http_client;
use git_canvas_core::models::{
    AuthMode, ContributionsResponse, ContributionsSource, DayContribution, RepoStatus,
};
use git_canvas_core::services::{validate_picked_folder_path, AppServices};
use git_canvas_core::storage::{StoragePaths, StorageService};
use git_canvas_core::update::{try_load_note, SavedDraft};
use git_canvas_core::workflow::{is_repo_ready, ActivityKind, StepId};
use iced::futures::stream::BoxStream;
use iced::futures::StreamExt;
use iced::{window, Size, Task};
use iced_runtime::{task, Action};

use crate::app::{App, Message};
use crate::cell_fx::PaintOrigin;
use crate::views::autofill_modal::AutoFillMode;
use crate::views::steps::step_sync::YearChoice;
use crate::widgets::test_rig::Rig;

const LOGINS: [&str; 2] = ["octo", "hub-user"];
const REPOS: [&str; 3] = ["alpha", "beta", "gamma"];
const APART: &str = "USER_WALK_APART";
/// The note that carries the painted days to the next start.
const NOTE: &str = ".tool-update.json";
/// Every wait for one task ends by then. One task runs several git commands, each with a limit of
/// its own, and on a busy machine all of them can be slow.
const PATIENCE: Duration = Duration::from_secs(300);

type Days = BTreeMap<String, u32>;

// ---- what plays GitHub ---------------------------------------------------------------

#[derive(Default)]
struct Hub {
    login: Option<&'static str>,
    /// Commits per day of all the remotes, as far as GitHub shows them.
    shown: Days,
    fails: bool,
}

struct Gh(Arc<Mutex<Hub>>);

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x1000_0000_01b3)
    })
}

/// What an account had before the walk: something on every fourth day or so.
fn before(login: &str, day: &str) -> u32 {
    let h = hash(&format!("{login}/{day}")) >> 7;
    if h.is_multiple_of(4) { (h / 4 % 5) as u32 + 1 } else { 0 }
}

fn text_of(day: NaiveDate) -> String {
    day.format("%Y-%m-%d").to_string()
}

fn chart(hub: &Hub, login: &str, from: &str, to: &str) -> Vec<(String, u32)> {
    let end: NaiveDate = to.parse().expect("to");
    let mut day: NaiveDate = from.parse().expect("from");
    let mut days = Vec::new();
    while day <= end && days.len() < 400 {
        let text = text_of(day);
        let pushed = if login == "octo" { hub.shown.get(&text).copied().unwrap_or(0) } else { 0 };
        days.push((text.clone(), before(login, &text) + pushed));
        day = day.succ_opt().expect("next day");
    }
    days
}

impl GhRunner for Gh {
    fn run<'a>(
        &'a self,
        args: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
        Box::pin(async move {
            let hub = self.0.lock().expect("hub");
            let failure = |message: &str| GhRunError {
                message: message.into(),
                not_found: false,
                status: None,
                kind: GhFailure::Other,
            };
            if hub.fails {
                return Err(failure("error connecting to api.github.com"));
            }
            let Some(login) = hub.login else { return Err(failure("not logged in")) };
            Ok(match args.get(1).map_or("", String::as_str) {
                "user" => format!(r#"{{"login":"{login}","id":7,"name":"{login}"}}"#),
                "user/emails" => format!(r#"[{{"email":"{login}@example.com","verified":true}}]"#),
                "graphql" => {
                    let part = |name: &str| {
                        args.iter().find_map(|arg| arg.strip_prefix(name)).unwrap_or_default()
                    };
                    let days = chart(&hub, part("login="), &part("from=")[..10], &part("to=")[..10]);
                    let total: u32 = days.iter().map(|(_, count)| count).sum();
                    let days: Vec<String> = days
                        .iter()
                        .map(|(day, count)| {
                            let level = if *count > 0 { "SECOND_QUARTILE" } else { "NONE" };
                            format!(
                                r#"{{"date":"{day}","contributionCount":{count},"contributionLevel":"{level}"}}"#
                            )
                        })
                        .collect();
                    format!(
                        r#"{{"data":{{"user":{{"contributionsCollection":{{"contributionCalendar":{{"totalContributions":{total},"weeks":[{{"contributionDays":[{}]}}]}}}}}}}}}}"#,
                        days.join(",")
                    )
                }
                _ => "[]".to_string(),
            })
        })
    }
}

// ---- git, asked past the app ---------------------------------------------------------

fn git_said(dir: &Path, args: &[&str]) -> Option<String> {
    let done = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        // Never a repository further up.
        .env("GIT_CEILING_DIRECTORIES", dir.parent().expect("a parent"))
        .stdin(Stdio::null())
        .output()
        .expect("git");
    done.status.success().then(|| String::from_utf8_lossy(&done.stdout).trim().to_string())
}

fn git(dir: &Path, args: &[&str]) -> String {
    git_said(dir, args).unwrap_or_else(|| panic!("git {args:?} in {dir:?}"))
}

/// The commits of a branch, newest first, with the day each stands on.
type Log = Vec<(String, String)>;

/// Where `main` is. The files are read as they are: a walk asks this thousands of times.
fn tip_of(git_dir: &Path) -> Option<String> {
    if let Ok(tip) = std::fs::read_to_string(git_dir.join("refs/heads/main")) {
        return Some(tip.trim().to_string());
    }
    let packed = std::fs::read_to_string(git_dir.join("packed-refs")).ok()?;
    let line = packed.lines().find(|line| line.ends_with(" refs/heads/main"))?;
    Some(line[..40].to_string())
}

/// The commits of `main`. What a commit stands on never changes, so git is asked once for each.
fn log_of(git_dir: &Path) -> Log {
    thread_local!(static KNOWN: RefCell<HashMap<String, Log>> = RefCell::default());
    let Some(tip) = tip_of(git_dir) else { return Vec::new() };
    if let Some(log) = KNOWN.with_borrow(|known| known.get(&tip).cloned()) {
        return log;
    }
    let git_dir = git_dir.to_string_lossy();
    let done = Command::new("git")
        .args(["--git-dir", &git_dir, "log", "--format=%H %aI", &tip, "--"])
        .stdin(Stdio::null())
        .output()
        .expect("git");
    // With a broken HEAD git does not take the folder for a repository.
    assert!(done.status.success() || git_dir.ends_with(".git"), "no log of {git_dir}");
    if !done.status.success() {
        return Vec::new();
    }
    let log: Log = String::from_utf8_lossy(&done.stdout)
        .lines()
        .map(|line| (line[..40].to_string(), line[41..51].to_string()))
        .collect();
    KNOWN.with_borrow_mut(|known| known.insert(tip, log.clone()));
    log
}

fn per_day(log: &[(String, String)]) -> Days {
    let mut days = Days::new();
    for (_, day) in log {
        *days.entry(day.clone()).or_insert(0) += 1;
    }
    days
}

fn add(days: &mut Days, more: &Days) {
    for (day, count) in more {
        *days.entry(day.clone()).or_insert(0) += count;
    }
}

struct Batch {
    id: String,
    days: Days,
}

/// One folder and the bare repository it pushes to.
struct Repo {
    path: PathBuf,
    remote: PathBuf,
    /// What the app made here and nobody undid.
    batches: Vec<Batch>,
    /// What was committed past the app.
    others: Days,
    /// Somebody else pushed to the remote, or the folder was made anew.
    meddled: bool,
    /// The folder is renamed away, or something in it is broken.
    trouble: Option<Trouble>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Trouble {
    Away,
    BadHead,
    StrayFile,
    BadConfig,
}

impl Repo {
    fn away(&self) -> PathBuf {
        self.path.with_extension("away")
    }

    /// Where the repository is right now.
    fn place(&self) -> PathBuf {
        if self.trouble == Some(Trouble::Away) { self.away() } else { self.path.clone() }
    }

    fn log(&self) -> Log {
        log_of(&self.place().join(".git"))
    }

    fn remote_log(&self) -> Log {
        let away = self.remote.with_extension("away");
        log_of(if away.exists() { &away } else { &self.remote })
    }

    fn expected(&self) -> Days {
        let mut days = self.others.clone();
        for batch in &self.batches {
            add(&mut days, &batch.days);
        }
        days
    }
}

// ---- the walk ------------------------------------------------------------------------

enum Work {
    Runs(BoxStream<'static, Action<Message>>),
    Said(Box<Message>),
}

/// Something the app waits for.
struct Flight {
    work: Work,
    /// The repository operation it is, and the folder it was started for.
    of: Option<(ActivityKind, String)>,
}

#[derive(Default, Debug)]
struct Tally {
    steps: usize,
    painted: usize,
    filled: usize,
    created: usize,
    not_created: BTreeMap<&'static str, usize>,
    undone: usize,
    given_back: usize,
    pushed: usize,
    closed: usize,
    killed: usize,
    refused_close: usize,
    /// A close that could not write the note, and had to be pressed again.
    held_close: usize,
    /// Starts that could not read the note.
    blind_starts: usize,
    /// Times the whole note was compared with what is painted.
    note_compared: usize,
    failed: BTreeMap<String, usize>,
    drawn: usize,
    /// Painted days that a killed app lost.
    lost_when_killed: usize,
    /// An operation said it failed and had done its work.
    failed_after_all: usize,
}

struct World {
    seed: u64,
    rng: fastrand::Rng,
    root: PathBuf,
    runtime: tokio::runtime::Runtime,
    hub: Arc<Mutex<Hub>>,
    app: App,
    rig: Rig,
    flights: Vec<Flight>,
    repos: Vec<Repo>,
    /// What the user has painted and not committed.
    draft: Days,
    /// What undoing put on days of the draft that have not been painted since.
    restored: Days,
    /// The counts each day has had since it last became a commit: all the note may hold.
    may_hold: BTreeMap<String, BTreeSet<u32>>,
    /// Days of a note the running app could not read, until it paints them.
    unseen: Days,
    /// Commits of this run that wait for a push in the bound folder.
    pending: Vec<Batch>,
    /// Held files: the name, the sharing, the handle and for how many more steps.
    locks: Vec<(&'static str, u32, std::fs::File, usize)>,
    read_only: Vec<(PathBuf, usize)>,
    remote_away: Option<(usize, usize)>,
    said: Vec<String>,
    tally: Tally,
}

fn services(root: &Path, hub: &Arc<Mutex<Hub>>) -> Arc<AppServices> {
    let storage_dir = root.join("app-data");
    let storage = StorageService::new(
        StoragePaths {
            config_file: storage_dir.join(".tool-config.json"),
            history_file: storage_dir.join(".tool-history.json"),
            default_repo_path: root.join("repos").join(REPOS[0]),
        },
        root.join("app-root"),
        vec![storage_dir],
    );
    Arc::new(AppServices {
        storage,
        gh: GhService::with_runner(Arc::new(Gh(Arc::clone(hub)))),
        http_client: build_http_client().expect("http client"),
        repo_mutex: Arc::new(tokio::sync::Mutex::new(())),
    })
}

impl World {
    fn new(seed: u64, root: &Path) -> Self {
        for folder in ["app-data", "app-root", "repos", "remotes"] {
            std::fs::create_dir_all(root.join(folder)).expect("folder");
        }
        let repos = REPOS
            .iter()
            .map(|name| {
                let remote = root.join("remotes").join(format!("{name}.git"));
                git(root, &["init", "-q", "--bare", "-b", "main", &remote.to_string_lossy()]);
                Repo {
                    path: root.join("repos").join(name),
                    remote,
                    batches: Vec::new(),
                    others: Days::new(),
                    meddled: false,
                    trouble: None,
                }
            })
            .collect();
        let hub = Arc::new(Mutex::new(Hub { login: Some("octo"), ..Hub::default() }));
        let runtime =
            tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        let (app, startup) = App::boot(services(root, &hub));
        let mut world = Self {
            seed,
            rng: fastrand::Rng::with_seed(seed),
            root: root.to_path_buf(),
            runtime,
            hub,
            app,
            rig: Rig::new(1120.0, 720.0),
            flights: Vec::new(),
            repos,
            draft: Days::new(),
            restored: Days::new(),
            may_hold: BTreeMap::new(),
            unseen: Days::new(),
            pending: Vec::new(),
            locks: Vec::new(),
            read_only: Vec::new(),
            remote_away: None,
            said: Vec::new(),
            tally: Tally::default(),
        };
        world.take_off(startup, None);
        world.arrive();
        // An ordinary start: the first folder is made ready with the app's own buttons.
        world.make_ready(0);
        world.check("the start");
        world
    }

    fn fail(&self, why: &str) -> ! {
        let from = self.said.len().saturating_sub(60);
        panic!("seed {}: {why}\n{}", self.seed, self.said[from..].join("\n"));
    }

    fn note(&mut self, what: String) {
        self.said.push(format!("{:5} {what}", self.tally.steps));
    }

    fn storage_dir(&self) -> PathBuf {
        self.root.join("app-data")
    }

    fn bound(&self) -> String {
        self.app.saved_config.as_ref().map_or(String::new(), |config| config.repo_path.clone())
    }

    fn index_of(&self, path: &str) -> Option<usize> {
        self.repos.iter().position(|repo| {
            repo.path.to_string_lossy().eq_ignore_ascii_case(path.trim_end_matches('\\'))
        })
    }

    // ---- messages and tasks ------------------------------------------------------------

    fn take_off(&mut self, task: Task<Message>, of: Option<(ActivityKind, String)>) {
        if let Some(stream) = task::into_stream(task) {
            self.flights.push(Flight { work: Work::Runs(stream), of });
        }
    }

    /// Sends one message, as the view or a finished task would.
    fn say(&mut self, message: Message) {
        let saves = matches!(
            message,
            Message::WindowUnfocused | Message::SaveDays(_) | Message::ExecuteCommits
        );
        self.send(message);
        self.follow(saves);
    }

    /// What a message did that the model cannot know before it: with a write, the days of a note
    /// the app has only now read are painted; and the days of a batch may no longer be in the
    /// note.
    fn follow(&mut self, saves: bool) {
        let seen = saves
            && self.unseen.keys().any(|day| {
                !self.draft.contains_key(day) && self.app.draft_counts.contains_key(day)
            });
        if seen {
            for (day, count) in std::mem::take(&mut self.unseen) {
                self.draft.entry(day).or_insert(count);
            }
        }
        if self.creating() {
            for day in self.app.executing_counts.keys() {
                self.may_hold.remove(day);
            }
        } else {
            for (day, count) in &self.draft {
                self.may_hold.entry(day.clone()).or_default().insert(*count);
            }
        }
    }

    fn creating(&self) -> bool {
        self.app.session.running_activity() == Some(ActivityKind::Execute)
    }

    fn send(&mut self, message: Message) {
        let busy = self.app.session.is_repo_busy();
        let syncing = self.app.sync_loading;
        let task = self.app.update(message);
        let started = (!busy).then(|| self.app.session.running_activity()).flatten();
        let started = started.filter(|kind| *kind != ActivityKind::Sync);
        if started == Some(ActivityKind::Push) {
            // The same push, but for the check that the address is really GitHub's.
            let services = Arc::clone(&self.app.services);
            let path = self.bound();
            let of = Some((ActivityKind::Push, path.clone()));
            let push = async move {
                push_dedicated_repo(&services.storage, &services.repo_mutex, &path, true).await
            };
            return self.take_off(Task::perform(push, Message::PushCompleted), of);
        }
        if !syncing && self.app.sync_loading && self.app.auth_mode != AuthMode::Gh {
            let reply = self.public_chart();
            let work = Work::Said(Box::new(Message::SyncCompleted(reply)));
            self.flights.push(Flight { work, of: None });
            return;
        }
        let of = started.map(|kind| (kind, self.bound()));
        self.take_off(task, of);
    }

    /// A chart that is not fetched through `gh`.
    fn public_chart(&self) -> Result<ContributionsResponse, String> {
        let hub = self.hub.lock().expect("hub");
        let username = self.app.sync_username_input.trim().to_string();
        if hub.fails || !LOGINS.contains(&username.as_str()) {
            return Err("error sending request".into());
        }
        let (from, to) = get_range_for_year(self.app.year_option, self.app.today);
        let days = chart(&hub, &username, &from, &to);
        Ok(ContributionsResponse {
            username,
            year: self.app.year_option.as_api_string(),
            source: ContributionsSource::PublicHtml,
            includes_private: false,
            is_estimated_count: false,
            total_contributions: days.iter().map(|(_, count)| count).sum(),
            days: days
                .into_iter()
                .map(|(date, count)| {
                    let level = u8::from(count > 0);
                    (date.clone(), DayContribution { date, count, level })
                })
                .collect(),
        })
    }

    /// The frames of the next `ms`.
    fn frames(&mut self, ms: u64) {
        // The app's clock may be behind the real one, or ahead of it after frames of before.
        let from = self.app.fx_now.max(Instant::now());
        for frame in 1..=ms.div_ceil(50) {
            self.say(Message::AnimationTick(from + Duration::from_millis(50 * frame)));
        }
    }

    /// Runs one waiting task to its end, or hands over one reply.
    fn land(&mut self, at: usize) {
        let flight = self.flights.swap_remove(at);
        match flight.work {
            Work::Said(message) => self.hear(*message),
            Work::Runs(stream) => {
                let bound = flight.of.as_ref().and_then(|(_, path)| self.index_of(path));
                let before: Vec<_> = self.repos.iter().map(|r| (r.log(), r.remote_log())).collect();
                let messages = self.runtime.block_on(async move {
                    let mut stream = stream;
                    let mut messages = Vec::new();
                    while messages.len() < 100 {
                        // What is no message is dropped at once: a question to the window waits
                        // for its answer until then.
                        match tokio::time::timeout(PATIENCE, stream.next()).await {
                            Ok(Some(Action::Output(message))) => messages.push(message),
                            Ok(Some(_)) => {}
                            Ok(None) => break,
                            Err(_) => return Err(()),
                        }
                    }
                    Ok(messages)
                });
                let Ok(messages) = messages else { self.fail("a task never ended") };
                for message in &messages {
                    self.weigh(message, flight.of.as_ref().map(|(kind, _)| *kind), bound, &before);
                }
                if flight.of.is_none() {
                    self.compare_git(&before, None, "a task that is no repository operation");
                }
                for message in messages {
                    let work = Work::Said(Box::new(message));
                    self.flights.push(Flight { work, of: flight.of.clone() });
                }
            }
        }
    }

    /// No repository changed but `except`.
    fn compare_git(
        &self,
        before: &[(Log, Log)],
        except: Option<usize>,
        what: &str,
    ) {
        for (at, repo) in self.repos.iter().enumerate() {
            if Some(at) == except {
                continue;
            }
            if repo.log() != before[at].0 {
                self.fail(&format!("{what} changed the commits of {}", REPOS[at]));
            }
            if repo.remote_log() != before[at].1 {
                self.fail(&format!("{what} changed the remote of {}", REPOS[at]));
            }
        }
    }

    /// Holds what a repository operation says against what git has now.
    fn weigh(
        &mut self,
        message: &Message,
        kind: Option<ActivityKind>,
        bound: Option<usize>,
        before: &[(Log, Log)],
    ) {
        let Some(kind) = kind else { return };
        let label = format!("{kind:?}");
        self.compare_git(before, bound, &label);
        let Some(at) = bound else { return };
        let now = (self.repos[at].log(), self.repos[at].remote_log());
        if kind != ActivityKind::Push && now.1 != before[at].1 {
            self.fail(&format!("{label} changed the remote"));
        }
        if kind == ActivityKind::Push && now.0 != before[at].0 {
            self.fail("a push changed the local commits");
        }
        let failed = match message {
            Message::ExecuteCommitsCompleted(Ok(resp)) => {
                let days = self.app.executing_counts.clone();
                let made = now.0.len() - before[at].0.len();
                if made != resp.batch.commit_count as usize || !now.0.ends_with(&before[at].0) {
                    self.fail("the batch is not what was added to the branch");
                }
                if per_day(&now.0[..made]) != days {
                    self.fail("the commits are not on the painted days");
                }
                self.note(format!("  made {made} commits in {}", REPOS[at]));
                self.repos[at].batches.push(Batch { id: resp.batch.id.clone(), days });
                self.fresh(at, &resp.status);
                None
            }
            Message::UndoCommitsCompleted(Ok(resp)) => {
                let id = &resp.undone_batch.id;
                let there = self.repos[at].batches.iter().position(|batch| batch.id == *id);
                match there {
                    Some(place) if now.0 != before[at].0 => {
                        if place + 1 != self.repos[at].batches.len() {
                            self.fail("an older batch was undone");
                        }
                        self.repos[at].batches.pop();
                        let gone = &before[at].0[..before[at].0.len() - now.0.len()];
                        let origin = self.repos[at].remote_log();
                        if gone.iter().any(|commit| origin.contains(commit)) {
                            self.fail("undo removed a commit that the remote has");
                        }
                    }
                    // Only the record of a batch that is gone was removed.
                    _ if now.0 == before[at].0 => {}
                    _ => self.fail("undo removed commits that the app had not made"),
                }
                self.fresh(at, &resp.status);
                None
            }
            Message::PushCompleted(Ok(resp)) => {
                if now.1.first() != now.0.first() {
                    self.fail("pushed, and the remote is elsewhere");
                }
                self.note(format!("  pushed to {}", REPOS[at]));
                self.fresh(at, &resp.status);
                None
            }
            Message::RepoConfigUpdated(Ok(resp)) | Message::ScheduleSaved(Ok(resp)) => {
                if now.0 != before[at].0 {
                    self.fail("saving settings changed commits");
                }
                if let Some(at) = self.index_of(&resp.status.repo_path) {
                    self.fresh(at, &resp.status);
                }
                None
            }
            Message::RepoStatusUpdated(Ok(status)) => {
                self.fresh(at, status);
                None
            }
            Message::PreviewCompleted(Ok(_)) => None,
            Message::ExecuteCommitsCompleted(Err(err)) => Some((err, now.0 != before[at].0)),
            Message::UndoCommitsCompleted(Err(err)) => Some((err, now.0 != before[at].0)),
            Message::PushCompleted(Err(err)) => Some((err, now.1 != before[at].1)),
            Message::RepoConfigUpdated(Err(err))
            | Message::ScheduleSaved(Err(err))
            | Message::PreviewCompleted(Err(err))
            | Message::RepoStatusUpdated(Err(err)) => Some((err, now.0 != before[at].0)),
            other => self.fail(&format!("{label} answered {other:?}")),
        };
        let Some((err, changed)) = failed else { return };
        let short: String = err.chars().take(70).collect();
        self.note(format!("  {label} failed: {short}"));
        *self.tally.failed.entry(format!("{label}: {short}")).or_insert(0) += 1;
        if changed && kind != ActivityKind::Push {
            // The work was done all the same. Known: a file that stays locked after an undo.
            self.tally.failed_after_all += 1;
            self.note("  ... and git has changed".into());
            if kind != ActivityKind::Undo {
                self.fail("it failed and left commits behind");
            }
            self.repos[at].batches.pop();
        }
    }

    /// A status read just now says what git says.
    fn fresh(&self, at: usize, status: &RepoStatus) {
        let repo = &self.repos[at];
        if repo.trouble.is_some() || repo.meddled || !status.is_git_repo {
            return;
        }
        let log = repo.log();
        let remote = repo.remote_log();
        if status.total_commit_count as usize != log.len() {
            self.fail(&format!("{} commits, and the app says {status:?}", log.len()));
        }
        if status.remote_url.is_some() {
            let waiting = log.iter().filter(|commit| !remote.contains(commit)).count();
            if status.ahead_count as usize != waiting {
                let said = format!("{waiting} commits wait for a push, and the app says {status:?}");
                self.fail(&said);
            }
        }
    }

    /// A reply reaches the app. The account of the user follows what it says.
    fn hear(&mut self, message: Message) {
        let was_bound = self.bound();
        match &message {
            Message::ExecuteCommitsCompleted(Ok(resp)) => {
                let days = self.app.executing_counts.clone();
                self.draft.retain(|day, _| !days.contains_key(day));
                self.restored.retain(|day, _| self.draft.contains_key(day));
                self.pending.push(Batch { id: resp.batch.id.clone(), days });
                self.tally.created += 1;
            }
            Message::UndoCommitsCompleted(Ok(resp)) => {
                self.tally.undone += 1;
                let id = &resp.undone_batch.id;
                if let Some(place) = self.pending.iter().position(|batch| batch.id == *id) {
                    for (day, count) in self.pending.remove(place).days {
                        // Onto a day that holds what the last undo put there, the sum.
                        let count = match self.draft.get(&day) {
                            None => count,
                            Some(now) if self.restored.get(&day) == Some(now) => {
                                (now + count).min(50)
                            }
                            Some(_) => continue,
                        };
                        self.draft.insert(day.clone(), count);
                        self.restored.insert(day, count);
                    }
                    self.tally.given_back += 1;
                }
            }
            Message::PushCompleted(Ok(_)) => {
                self.pending.clear();
                self.tally.pushed += 1;
            }
            _ => {}
        }
        let name: String = format!("{message:?}").chars().take(60).collect();
        self.note(format!("  <- {}", name.replace('\n', " ")));
        self.say(message);
        if !self.bound().eq_ignore_ascii_case(&was_bound) && !was_bound.is_empty() {
            self.pending.clear();
        }
    }

    /// Everything that is on its way arrives.
    fn arrive(&mut self) {
        for _ in 0..500 {
            if self.flights.is_empty() {
                break;
            }
            let at = self.rng.usize(..self.flights.len());
            self.land(at);
        }
        if !self.flights.is_empty() {
            self.fail("the replies never end");
        }
        self.frames(200);
        for _ in 0..4 {
            // A start that failed says so, and is left by hand.
            if !self.app.boot_takes_enter() {
                break;
            }
            self.say(Message::BootEnter);
            self.frames(200);
        }
    }

    // ---- what is always true -----------------------------------------------------------

    fn check(&mut self, what: &str) {
        if self.app.draft_counts != self.draft {
            let differs: Vec<_> = self
                .app
                .draft_counts
                .iter()
                .filter(|(day, count)| self.draft.get(*day) != Some(count))
                .map(|(day, count)| format!("+{day}:{count}"))
                .chain(
                    self.draft
                        .iter()
                        .filter(|(day, _)| !self.app.draft_counts.contains_key(*day))
                        .map(|(day, count)| format!("-{day}:{count}")),
                )
                .take(8)
                .collect();
            self.fail(&format!("after {what} other days are painted: {differs:?}"));
        }
        let mut waiting = Days::new();
        for batch in &self.pending {
            add(&mut waiting, &batch.days);
        }
        if self.app.pending_push.pending_counts() != waiting {
            self.fail(&format!("after {what} other days wait for a push"));
        }
        // On screen: the plan and what waits.
        let plan = self.plan();
        let shown: Days = self
            .app
            .heatmap_grid
            .weeks
            .iter()
            .flatten()
            .filter(|cell| cell.in_range && cell.planned_count > 0)
            .map(|cell| (cell.date.clone(), cell.planned_count))
            .collect();
        if shown != plan {
            self.fail(&format!("after {what} the chart shows {shown:?}, not {plan:?}"));
        }
        for cell in self.app.heatmap_grid.weeks.iter().flatten().filter(|cell| cell.in_range) {
            let marked = self.app.pending_dates.contains(&cell.date);
            if marked != waiting.contains_key(&cell.date) {
                self.fail(&format!("after {what} {} is marked wrongly", cell.date));
            }
        }
    }

    /// Whether nothing keeps the app from writing the note.
    fn note_is_free(&self) -> bool {
        let held = self.locks.iter().any(|(name, ..)| *name == NOTE);
        let path = self.storage_dir().join(NOTE);
        !held && !std::fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly())
    }

    fn note_is_unreadable(&self) -> bool {
        self.locks.iter().any(|&(name, share, ..)| name == NOTE && share == 0)
    }

    /// The painted days of the note as it is on disk.
    fn noted(&self) -> Option<SavedDraft> {
        let note = try_load_note(&self.storage_dir());
        let note = note.unwrap_or_else(|err| self.fail(&format!("the note: {err}")));
        note.draft.filter(|draft| !draft.counts.is_empty())
    }

    /// No day of the note has become a commit since it was painted.
    fn check_note(&self, what: &str) {
        if self.note_is_unreadable() {
            return;
        }
        for (day, count) in self.noted().into_iter().flat_map(|draft| draft.counts) {
            if !self.may_hold.get(&day).is_some_and(|counts| counts.contains(&count)) {
                self.fail(&format!("after {what} the note holds {day}:{count}, not painted since"));
            }
        }
    }

    /// The note has just had its chance: it holds what is painted, if it can be written.
    fn check_note_is_painted(&mut self, what: &str) {
        // Days not read yet stay in the file while nothing is painted.
        let unread = !self.unseen.is_empty() && self.draft.is_empty();
        if !self.note_is_free() || self.creating() || unread {
            return;
        }
        let painted = (!self.draft.is_empty()).then(|| SavedDraft {
            year: self.app.year_option,
            counts: self.draft.clone(),
            only_empty_cells: self.app.only_empty_cells,
        });
        let noted = self.noted();
        if noted != painted {
            self.fail(&format!("after {what} the note holds {noted:?}, not {painted:?}"));
        }
        self.unseen.clear();
        self.tally.note_compared += 1;
    }

    /// What git has is what the app made, without what was undone.
    fn check_git(&self, what: &str) {
        for (at, repo) in self.repos.iter().enumerate() {
            if repo.trouble == Some(Trouble::BadHead) {
                continue;
            }
            let (has, expected) = (per_day(&repo.log()), repo.expected());
            if has != expected {
                let name = REPOS[at];
                self.fail(&format!("after {what} {name} has {has:?}, not {expected:?}"));
            }
        }
    }

    /// The painted days that would be committed now, worked out here.
    fn plan(&self) -> Days {
        let (from, to) = get_range_for_year(self.app.year_option, self.app.today);
        let to = to.min(text_of(self.app.today));
        let mut shut: BTreeSet<String> = BTreeSet::new();
        if self.app.only_empty_cells {
            let login = match (self.app.auth_mode, self.app.account_status.as_ref()) {
                (AuthMode::Gh, Some(account)) if account.authenticated => account.login.clone(),
                _ => None,
            };
            let login = login.unwrap_or_else(|| self.app.sync_username_input.trim().to_string());
            let year = self.app.year_option.as_api_string();
            let chart = self.app.sync_result.as_ref().filter(|chart| {
                chart.year == year && chart.username.eq_ignore_ascii_case(&login)
            });
            for day in chart.into_iter().flat_map(|chart| chart.days.values()) {
                if day.count > 0 {
                    shut.insert(day.date.clone());
                }
            }
            shut.extend(self.app.pending_push.shaded_dates());
        }
        self.draft
            .iter()
            .filter(|(day, _)| **day >= from && **day <= to && !shut.contains(*day))
            .map(|(day, count)| (day.clone(), *count))
            .collect()
    }

    // ---- what the user does ------------------------------------------------------------

    /// Points the app at a folder and makes it ready with the app's own buttons.
    fn make_ready(&mut self, at: usize) {
        let path = self.repos[at].path.to_string_lossy().into_owned();
        let steps = [
            Message::RepoPathInput(path),
            Message::InitDedicatedRepo,
            Message::AuthorNameInput("Octo".into()),
            Message::AuthorEmailInput("octo@example.com".into()),
            Message::SaveLocalAuthor,
            Message::RemoteUrlInput(format!("https://github.com/me/{}.git", REPOS[at])),
            Message::SaveOrigin,
        ];
        for message in steps {
            self.say(message);
            self.arrive();
        }
    }

    fn day(&mut self) -> String {
        // A few days again and again, so that they meet batches and commits of before.
        let back = match self.rng.u8(..10) {
            0 => 0,
            1..=6 => self.rng.i64(1..25),
            7 | 8 => self.rng.i64(25..360),
            _ => self.rng.i64(360..800),
        };
        text_of(self.app.today - chrono::Duration::days(back))
    }

    fn paint(&mut self) {
        for _ in 0..self.rng.usize(1..6) {
            let day = self.day();
            let busy = self.app.session.is_repo_busy();
            let before = self.draft.get(&day).copied();
            let kind = self.rng.u8(..10);
            if !busy && kind < 2 && before.is_some()
                || !busy && kind >= 4 && before != Some(self.app.brush_count)
            {
                self.restored.remove(&day);
            }
            match kind {
                0 | 1 => {
                    if !busy {
                        self.draft.remove(&day);
                    }
                    self.note(format!("erase {day}"));
                    self.say(Message::HeatmapErase(day));
                }
                2 | 3 => {
                    let by = self.rng.i32(-3..5);
                    if !busy {
                        let now = self.draft.get(&day).copied().unwrap_or(0) as i32;
                        let next = (now + by).clamp(0, 50) as u32;
                        if next != now as u32 {
                            self.restored.remove(&day);
                        }
                        self.draft.remove(&day);
                        if next > 0 {
                            self.draft.insert(day.clone(), next);
                        }
                    }
                    self.note(format!("wheel {day} by {by}"));
                    self.say(Message::HeatmapAdjustCell(day, by));
                }
                _ => {
                    let brush = self.app.brush_count;
                    if !busy {
                        self.draft.insert(day.clone(), brush);
                    }
                    self.note(format!("paint {day} with {brush}"));
                    let origin =
                        if self.rng.bool() { PaintOrigin::Press } else { PaintOrigin::Drag };
                    self.say(Message::HeatmapPaint(day, origin));
                }
            }
            self.tally.painted += 1;
        }
    }

    fn auto_fill(&mut self) {
        self.say(Message::OpenAutoFillModal);
        if !self.app.autofill_modal.open {
            return;
        }
        let modes = [AutoFillMode::NaturalRandom, AutoFillMode::TextPixel, AutoFillMode::Streak];
        let mode = modes[self.rng.usize(..3)];
        self.say(Message::AutoFillSelectMode(mode));
        if self.rng.bool() {
            let from = self.app.today - chrono::Duration::days(self.rng.i64(3..60));
            self.say(Message::AutoFillFromDateInput(text_of(from)));
        }
        let most = self.rng.u32(1..8);
        self.say(Message::AutoFillMaxCommitsInput(most.to_string()));
        let density = self.rng.u8(..=100);
        self.say(Message::AutoFillDensitySlider(density));
        if self.rng.u8(..4) == 0 {
            let on = self.rng.bool();
            self.say(Message::AutoFillToggleOnlyEmptyCells(on));
        }
        let before = self.draft.clone();
        self.say(Message::ApplyAutoFill);
        let after = self.app.draft_counts.clone();
        for (day, count) in &before {
            let kept = after.get(day);
            if kept.is_none() || (self.app.only_empty_cells && kept != Some(count)) {
                self.fail(&format!("Auto-fill took {day}:{count}"));
            }
        }
        if self.app.session.is_repo_busy() && after != before {
            self.fail("Auto-fill painted while the repository was busy");
        }
        self.note(format!("auto-fill {mode:?}: {} -> {} days", before.len(), after.len()));
        self.restored.retain(|day, _| after.get(day) == before.get(day));
        self.draft = after;
        self.follow(false);
        self.tally.filled += 1;
        self.say(Message::CloseAutoFillModal);
    }

    /// The operation under way ends and is heard of.
    fn land_operation(&mut self) {
        for _ in 0..4 {
            let at = self.flights.iter().position(|flight| flight.of.is_some());
            let Some(at) = at else { return };
            self.land(at);
        }
    }

    fn create(&mut self) {
        if self.plan().is_empty() && self.rng.u8(..4) > 0 {
            self.paint();
        }
        if self.rng.u8(..6) > 0 && !(self.app.preview.is_some() && self.app.repo_status.is_some()) {
            self.say(Message::ProceedToCommitsFromDraft);
            self.land_operation();
            self.frames(600);
        }
        if self.app.preview.as_ref().is_some_and(|p| p.exceeds_safe_threshold) {
            self.say(Message::ToggleLargeBatchConfirm(true));
        }
        let plan = self.plan();
        let free = !self.app.session.is_repo_busy();
        self.say(Message::ExecuteCommits);
        if free && self.app.session.running_activity() == Some(ActivityKind::Execute) {
            self.note(format!("create {} days in {}", plan.len(), self.bound()));
            if self.app.executing_counts != plan {
                self.fail(&format!("{:?} is made, not {plan:?}", self.app.executing_counts));
            }
        } else {
            let why = if !free {
                "busy"
            } else if self.app.status_unconfirmed {
                "the status is not sure"
            } else if !self.app.repo_status.as_ref().is_some_and(is_repo_ready) {
                "the folder is not ready"
            } else if plan.is_empty() {
                "nothing painted"
            } else if self.app.preview.is_none() {
                "no preview"
            } else {
                "other"
            };
            *self.tally.not_created.entry(why).or_insert(0) += 1;
        }
    }

    fn hold(&mut self, start: Message, ms: u64) {
        self.note(format!("hold {start:?} for {ms}"));
        self.say(start);
        self.frames(ms);
        self.say(Message::CancelAllHolds);
    }

    /// Presses close, and says whether the window goes.
    fn press_close(&mut self) -> bool {
        let task = self.app.update(Message::CloseRequested(window::Id::unique()));
        self.follow(true);
        let mut closes = false;
        if let Some(mut stream) = task::into_stream(task) {
            self.runtime.block_on(async {
                while let Some(action) = stream.next().await {
                    closes |= matches!(action, Action::Window(window_action)
                        if matches!(window_action, iced_runtime::window::Action::Close(_)));
                }
            });
        }
        closes
    }

    /// Closes the app. `false` when it is busy and stays.
    fn close(&mut self) -> bool {
        let busy = self.app.session.is_repo_busy();
        let closes = self.press_close();
        self.check("a close");
        if busy {
            if closes {
                self.fail("the app closed while it was busy");
            }
            self.note("close: refused".into());
            self.tally.refused_close += 1;
            return false;
        }
        if closes {
            self.check_note_is_painted("a close");
        } else {
            // Only a note that cannot be written keeps the window, and only once.
            if self.note_is_free() {
                self.fail("the window stayed, and the note can be written");
            }
            self.tally.held_close += 1;
            if !self.press_close() {
                self.fail("the second press did not close the app");
            }
        }
        self.note(format!("close with {} painted days", self.draft.len()));
        self.tally.closed += 1;
        true
    }

    fn close_and_start(&mut self) {
        if self.close() {
            self.start(false);
        }
    }

    /// Starts the app anew; with `blind` while another program keeps the note from being read.
    /// What the note held is there again.
    fn start(&mut self, blind: bool) {
        // The replies on their way go with the process.
        self.flights.clear();
        self.pending.clear();
        self.restored.clear();
        self.unseen.clear();
        let blind = blind || self.note_is_unreadable();
        self.locks.retain(|(name, ..)| *name != NOTE);
        let held = self.noted();
        if blind && self.hold_file(NOTE, 0) {
            self.tally.blind_starts += 1;
        }
        let blind = self.note_is_unreadable();
        let (app, startup) = App::boot(services(&self.root, &self.hub));
        self.app = app;
        self.draft = Days::new();
        self.take_off(startup, None);
        self.arrive();
        let counts = held.as_ref().map(|draft| draft.counts.clone()).unwrap_or_default();
        let painted = self.app.draft_counts.clone();
        if blind {
            if !painted.is_empty() {
                self.fail(&format!("days of a note that cannot be read are painted: {painted:?}"));
            }
            self.unseen = counts;
        } else {
            if painted != counts {
                self.fail(&format!("the note held {counts:?}, and the start has {painted:?}"));
            }
            for (day, count) in &painted {
                if !self.may_hold.get(day).is_some_and(|counts| counts.contains(count)) {
                    self.fail(&format!("{day}:{count} came back, and was not painted since"));
                }
            }
            if let Some(held) = held {
                let has = (self.app.year_option, self.app.only_empty_cells);
                if has != (held.year, held.only_empty_cells) {
                    self.fail(&format!("the start has {has:?}, not as {held:?}"));
                }
            }
            self.draft = painted;
        }
    }

    /// The process ends without a close, as when Windows shuts down.
    fn kill(&mut self) {
        self.note(format!("killed with {} painted days", self.draft.len()));
        self.tally.killed += 1;
        // The operation under way may have been done, and nobody heard of it.
        if self.rng.bool() {
            while let Some(at) = self.flights.iter().position(|flight| {
                flight.of.is_some() && matches!(flight.work, Work::Runs(_))
            }) {
                self.land(at);
            }
        }
    }

    fn kill_and_start(&mut self, blind: bool) {
        self.kill();
        let had = self.draft.len();
        self.start(blind);
        self.tally.lost_when_killed += had.saturating_sub(self.app.draft_counts.len());
    }

    /// Commits are asked for, and the process ends before or right after the reply.
    fn create_and_die(&mut self) {
        self.create();
        if self.creating() && self.rng.bool() {
            self.land_operation();
            self.check("the reply");
            self.check_note("the reply");
        }
        self.kill_and_start(false);
    }

    // ---- what goes wrong around the app ------------------------------------------------

    fn lock(&mut self, file: &'static str) {
        let share = [0, 1][self.rng.usize(..2)];
        self.hold_file(file, share);
    }

    /// Holds the file as another program would, letting others do what `share` says.
    #[cfg(windows)]
    fn hold_file(&mut self, file: &'static str, share: u32) -> bool {
        use std::os::windows::fs::OpenOptionsExt;
        let path = self.storage_dir().join(file);
        let held = std::fs::OpenOptions::new().read(true).share_mode(share).open(path);
        let Ok(held) = held else { return false };
        self.note(format!("{file} is locked (share {share})"));
        self.locks.push((file, share, held, self.rng.usize(2..8)));
        true
    }

    #[cfg(not(windows))]
    fn hold_file(&mut self, _: &'static str, _: u32) -> bool {
        false
    }

    fn make_read_only(&mut self, file: &str) {
        let path = self.storage_dir().join(file);
        if let Ok(meta) = std::fs::metadata(&path) {
            let mut rights = meta.permissions();
            rights.set_readonly(true);
            let _ = std::fs::set_permissions(&path, rights);
            self.note(format!("{file} is read-only"));
            self.read_only.push((path, self.rng.usize(2..8)));
        }
    }

    #[allow(clippy::permissions_set_readonly_false)]
    fn free_files(&mut self, all: bool) {
        self.locks.retain_mut(|(.., left)| {
            *left = left.saturating_sub(1);
            *left > 0 && !all
        });
        self.read_only.retain_mut(|(path, left)| {
            *left = left.saturating_sub(1);
            let stays = *left > 0 && !all;
            if !stays {
                if let Ok(meta) = std::fs::metadata(&*path) {
                    let mut rights = meta.permissions();
                    rights.set_readonly(false);
                    let _ = std::fs::set_permissions(&*path, rights);
                }
            }
            stays
        });
        if let Some((at, left)) = self.remote_away {
            if left <= 1 || all {
                let remote = &self.repos[at].remote;
                std::fs::rename(remote.with_extension("away"), remote).expect("remote back");
                self.remote_away = None;
                self.note("the remote is back".into());
            } else {
                self.remote_away = Some((at, left - 1));
            }
        }
    }

    fn make_trouble(&mut self) {
        // One folder at a time, and not for long.
        let troubled = self.repos.iter().position(|repo| repo.trouble.is_some());
        let at = troubled.unwrap_or_else(|| self.rng.usize(..self.repos.len()));
        let operating = self.flights.iter().any(|flight| flight.of.is_some());
        if !self.repos[at].path.join(".git").exists() && self.repos[at].trouble.is_none() {
            return;
        }
        let path = self.repos[at].path.clone();
        if let Some(trouble) = self.repos[at].trouble {
            self.note(format!("{} is well again after {trouble:?}", REPOS[at]));
            match trouble {
                Trouble::Away => {
                    if path.exists() {
                        // The app has made a folder of that name since: that one goes.
                        std::fs::remove_dir_all(&path).expect("the new folder");
                    }
                    std::fs::rename(self.repos[at].away(), &path).expect("folder back");
                }
                Trouble::BadHead => {
                    std::fs::write(path.join(".git/HEAD"), "ref: refs/heads/main\n").expect("HEAD");
                }
                Trouble::StrayFile => {
                    std::fs::remove_file(path.join("notes.txt")).expect("stray file");
                }
                Trouble::BadConfig => {
                    let config = path.join(".git/config");
                    let text = std::fs::read_to_string(&config).expect("config");
                    let text = text.replace("[alias]\n\tx = y\n", "");
                    std::fs::write(&config, text).expect("config");
                }
            }
            self.repos[at].trouble = None;
            return;
        }
        if operating {
            return;
        }
        let kinds = [Trouble::Away, Trouble::BadHead, Trouble::StrayFile, Trouble::BadConfig];
        let trouble = kinds[self.rng.usize(..4)];
        self.note(format!("{} is in trouble: {trouble:?}", REPOS[at]));
        match trouble {
            Trouble::Away => {
                if std::fs::rename(&path, self.repos[at].away()).is_err() {
                    return;
                }
            }
            Trouble::BadHead => std::fs::write(path.join(".git/HEAD"), "junk\n").expect("HEAD"),
            Trouble::StrayFile => std::fs::write(path.join("notes.txt"), "mine").expect("file"),
            Trouble::BadConfig => {
                let config = path.join(".git/config");
                let mut text = std::fs::read_to_string(&config).expect("config");
                text.push_str("[alias]\n\tx = y\n");
                std::fs::write(&config, text).expect("config");
            }
        }
        self.repos[at].trouble = Some(trouble);
    }

    /// Somebody commits in the folder, or pushes to the remote, past the app.
    fn meddle(&mut self) {
        let at = self.rng.usize(..self.repos.len());
        let repo = &self.repos[at];
        let operating = self.flights.iter().any(|flight| flight.of.is_some());
        if operating || repo.trouble.is_some() || !repo.path.join(".git").exists() {
            return;
        }
        let who = ["-c", "user.name=Else", "-c", "user.email=else@example.com"];
        if self.rng.bool() {
            let path = repo.path.clone();
            let args = [&who[..], &["commit", "-q", "--allow-empty", "-m", "by hand"]].concat();
            if git_said(&path, &args).is_some() {
                let day = log_of(&path.join(".git"))[0].1.clone();
                *self.repos[at].others.entry(day).or_insert(0) += 1;
                self.note(format!("a commit by hand in {}", REPOS[at]));
            }
        } else if self.remote_away.is_none() {
            let remote = repo.remote.clone();
            let args = [&who[..], &["commit-tree", "4b825dc642cb6eb9a060e54bf8d69288fbee4904"]];
            let mut args = args.concat();
            let tip = git_said(&remote, &["rev-parse", "--verify", "-q", "refs/heads/main"]);
            if let Some(tip) = &tip {
                args.extend(["-p", tip]);
            }
            args.extend(["-m", "by somebody else"]);
            git(&remote, &["hash-object", "-t", "tree", "-w", "--stdin"]);
            let commit = git(&remote, &args);
            git(&remote, &["update-ref", "refs/heads/main", &commit]);
            self.repos[at].meddled = true;
            self.note(format!("a push by somebody else to {}", REPOS[at]));
        }
    }

    // ---- one step ----------------------------------------------------------------------

    fn step(&mut self) {
        self.tally.steps += 1;
        self.free_files(false);
        if self.rng.u8(..12) == 0 {
            self.hub.lock().expect("hub").fails = false;
        }
        let what = match self.rng.u32(..230) {
            _ if !self.flights.is_empty() && self.rng.u8(..5) < 3 => {
                let at = self.rng.usize(..self.flights.len());
                self.land(at);
                "a reply"
            }
            0..=29 => {
                self.paint();
                "painting"
            }
            30..=36 => {
                self.auto_fill();
                "auto-fill"
            }
            37..=40 => {
                let count = self.rng.u32(1..7);
                self.say(Message::SetBrushCount(count));
                "the brush"
            }
            41..=47 => {
                self.say(Message::ToggleOnlyEmptyCells);
                self.note(format!("only empty days: {}", self.app.only_empty_cells));
                "the switch"
            }
            48..=56 => {
                self.say(Message::ProceedToCommitsFromDraft);
                self.note("preview".into());
                if self.rng.bool() {
                    self.frames(600);
                }
                "a preview"
            }
            57..=88 => {
                self.create();
                "creating"
            }
            89..=109 => {
                let ms = if self.rng.u8(..6) == 0 { 500 } else { 1000 };
                self.hold(Message::UndoHoldStart, ms);
                "undo"
            }
            110..=128 => {
                let ms = if self.rng.u8(..6) == 0 { 700 } else { 1300 };
                self.hold(Message::ActionHoldStart, ms);
                "the push"
            }
            129..=138 => {
                self.say(Message::ReloadRepoStatus);
                self.note("reload the status".into());
                "a reload"
            }
            139..=146 => {
                self.say(Message::SubmitFetch);
                self.note("fetch".into());
                "a fetch"
            }
            147..=152 => {
                let year = self.app.today.year();
                let options = [
                    YearOption::Specific(year),
                    YearOption::Specific(year),
                    YearOption::Specific(year - 1),
                    YearOption::LastYear,
                ];
                let option = options[self.rng.usize(..4)];
                // The control is off while the repository is busy.
                if !self.app.session.is_repo_busy() {
                    self.note(format!("year {option:?}"));
                    self.say(Message::SelectYear(YearChoice { option }));
                }
                "another year"
            }
            153..=156 => {
                match self.rng.u8(..5) {
                    0 => self.say(Message::SetAuthMode(AuthMode::Public)),
                    1 | 2 => self.say(Message::SetAuthMode(AuthMode::Gh)),
                    3 => {
                        let name = ["octo", "hub-user", "nobody-here"][self.rng.usize(..3)];
                        self.say(Message::SyncUsernameInput(name.into()));
                    }
                    _ => {
                        let login = [Some("octo"), Some("octo"), Some("hub-user"), None];
                        self.hub.lock().expect("hub").login = login[self.rng.usize(..4)];
                        self.say(Message::RefreshGhAccount);
                    }
                }
                self.note(format!("account: {:?}", self.app.auth_mode));
                "another account"
            }
            157..=161 => {
                let mut shown = Days::new();
                for repo in &self.repos {
                    add(&mut shown, &per_day(&repo.remote_log()));
                }
                self.hub.lock().expect("hub").shown = shown;
                self.note("GitHub shows what was pushed".into());
                "GitHub"
            }
            162..=167 => {
                let mut at = self.rng.usize(..self.repos.len());
                // A new folder made where one is away would take commits the model cannot see.
                // Only one folder is in trouble at a time, so the next one is there.
                if self.repos[at].trouble == Some(Trouble::Away) {
                    at = (at + 1) % self.repos.len();
                }
                let path = self.repos[at].path.clone();
                let picked = validate_picked_folder_path(&self.app.services.storage, Some(path));
                self.say(Message::FolderPicked(picked));
                let bind = self.repos[at].path.join(".git").exists() && self.rng.u8(..5) > 0;
                self.note(format!("folder {} ({})", REPOS[at], if bind { "bind" } else { "init" }));
                self.say(if bind { Message::BindRepoPath } else { Message::InitDedicatedRepo });
                if self.rng.u8(..3) > 0 && !self.app.session.is_repo_busy() {
                    self.make_ready(at);
                } else if self.rng.u8(..3) > 0 {
                    self.land_operation();
                    self.make_ready(at);
                }
                "another folder"
            }
            168..=170 => {
                self.say(Message::AuthorNameInput("Octo Cat".into()));
                self.say(Message::AuthorEmailInput("octo@example.com".into()));
                self.say(Message::SaveLocalAuthor);
                "the author"
            }
            171..=173 => {
                if let Some(at) = self.index_of(&self.bound()) {
                    let url = format!("https://github.com/me/{}.git", REPOS[at]);
                    self.say(Message::RemoteUrlInput(url));
                    self.say(Message::SaveOrigin);
                }
                "the remote"
            }
            174 | 175 => {
                let hour = self.rng.u8(..10);
                self.say(Message::ScheduleStartInput(hour.to_string()));
                self.say(Message::SaveSchedule);
                "the hours"
            }
            176 | 177 => {
                let (from, to) = get_range_for_year(self.app.year_option, self.app.today);
                let any = self.draft.keys().any(|day| *day >= from && *day <= to);
                let busy = self.app.session.is_repo_busy();
                if any && !busy {
                    self.draft.retain(|day, _| *day < from || *day > to);
                    self.restored.retain(|day, _| self.draft.contains_key(day));
                }
                self.hold(Message::ClearDraftHoldStart, 1000);
                "clearing"
            }
            178..=183 => {
                // Now and then with the note held, so that the close cannot write it.
                self.free_files(true);
                match self.rng.u8(..5) {
                    0 => self.lock(NOTE),
                    1 => self.make_read_only(NOTE),
                    _ => {}
                }
                self.close_and_start();
                "a new start"
            }
            184 | 185 => {
                self.free_files(true);
                self.kill_and_start(false);
                "a kill"
            }
            186..=188 => {
                let file = [".tool-history.json", ".tool-config.json"][self.rng.usize(..2)];
                if self.rng.bool() { self.lock(file) } else { self.make_read_only(file) }
                "a lock"
            }
            189 | 190 => {
                let operating = self.flights.iter().any(|flight| flight.of.is_some());
                if self.remote_away.is_none() && !operating {
                    let at = self.rng.usize(..self.repos.len());
                    let remote = &self.repos[at].remote;
                    // Without its remote a push fails, as with no network.
                    if std::fs::rename(remote, remote.with_extension("away")).is_ok() {
                        self.remote_away = Some((at, self.rng.usize(3..12)));
                        self.note(format!("the remote of {} is away", REPOS[at]));
                    }
                }
                "the network"
            }
            191..=194 => {
                self.make_trouble();
                "trouble"
            }
            195 => {
                self.meddle();
                "meddling"
            }
            196 => {
                let mut hub = self.hub.lock().expect("hub");
                hub.fails = !hub.fails;
                "the connection"
            }
            197 => {
                self.say(Message::WindowUnfocused);
                self.say(Message::WindowResized(Size::ZERO));
                self.say(Message::WindowResized(Size::new(1120.0, 720.0)));
                self.say(Message::WindowFocused);
                "the window"
            }
            198..=211 => {
                self.say(Message::WindowUnfocused);
                self.check("the focus goes");
                self.check_note_is_painted("the focus goes");
                if self.rng.bool() {
                    self.say(Message::WindowFocused);
                }
                "the focus"
            }
            212..=217 => {
                let seconds = if self.rng.bool() { 60 } else { self.rng.u64(0..12) };
                self.say(Message::SaveDays(Instant::now() + Duration::from_secs(seconds)));
                if seconds == 60 {
                    self.check("the timer");
                    self.check_note_is_painted("the timer");
                }
                "the timer"
            }
            218..=221 => {
                self.create_and_die();
                "a kill around a create"
            }
            222..=224 => {
                if self.rng.bool() { self.lock(NOTE) } else { self.make_read_only(NOTE) }
                "a lock on the note"
            }
            225..=227 => {
                self.free_files(true);
                if self.rng.bool() {
                    self.kill_and_start(true);
                } else if self.close() {
                    self.start(true);
                }
                "a start that cannot read the note"
            }
            _ => {
                let step = StepId::all()[self.rng.usize(..5)];
                self.say(Message::SelectStep(step));
                self.frames(100);
                let _ = self.rig.draw(self.tally.steps as u64 * 1000, self.app.view());
                self.tally.drawn += 1;
                "drawing"
            }
        };
        if self.repos.iter().any(|repo| repo.trouble.is_some()) && self.rng.u8(..15) == 0 {
            self.make_trouble();
        }
        self.check(what);
        self.check_note(what);
        if self.tally.steps.is_multiple_of(25) {
            self.check_git(what);
        }
        if self.tally.steps.is_multiple_of(5) {
            self.frames(100);
        }
        if self.said.len() > 4000 {
            self.said.drain(..2000);
        }
    }

    /// Everything is put right, and the last painted days are made, pushed and counted.
    fn end(&mut self) {
        self.free_files(true);
        self.hub.lock().expect("hub").fails = false;
        for _ in 0..100 {
            if self.repos.iter().all(|repo| repo.trouble.is_none()) {
                break;
            }
            if !self.flights.is_empty() {
                self.arrive();
            }
            self.make_trouble_end();
        }
        self.arrive();
        self.check("the end");
        self.check_note("the end");
        self.check_git("the end");
        self.say(Message::WindowUnfocused);
        self.check("the end");
        self.check_note_is_painted("the end");
    }

    fn make_trouble_end(&mut self) {
        // `make_trouble` ends the trouble of a folder that has one.
        for _ in 0..200 {
            let before = self.repos.iter().filter(|repo| repo.trouble.is_some()).count();
            if before == 0 {
                return;
            }
            self.make_trouble();
            let after = self.repos.iter().filter(|repo| repo.trouble.is_some()).count();
            if after < before {
                return;
            }
        }
    }
}

fn number(name: &str, or: u64) -> u64 {
    std::env::var(name).ok().and_then(|text| text.parse().ok()).unwrap_or(or)
}

/// The walks need settings of git of their own, so they run in a process of their own.
fn apart(name: &str) -> bool {
    if std::env::var_os(APART).is_some() {
        return true;
    }
    // Not in the user's own temporary folder: the app takes no repository below `AppData`.
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp-user-walk");
    std::fs::create_dir_all(&target).expect("target");
    let target = target.canonicalize().expect("target").to_string_lossy().into_owned();
    let root = tempfile::tempdir_in(target.trim_start_matches(r"\\?\")).expect("temp dir");
    // `https://github.com/me/` is a folder on this machine; nobody else's settings are read.
    let config = root.path().join("gitconfig");
    std::fs::write(&config, "").expect("gitconfig");
    let done = Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", &format!("user_walk_tests::{name}"), "--nocapture", "--include-ignored"])
        .env(APART, root.path())
        .env("GIT_CONFIG_GLOBAL", &config)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("ICED_BACKEND", "tiny-skia")
        // Should anything ask past `gh` after all, it reaches nobody.
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .stdin(Stdio::null())
        .output()
        .expect("start the walks");
    let said = String::from_utf8_lossy(&done.stdout);
    let why = String::from_utf8_lossy(&done.stderr);
    println!("{said}");
    eprintln!("{why}");
    assert!(done.status.success() && said.contains("1 passed"), "the walk failed, see above");
    false
}

fn walk(seed: u64, steps: usize) {
    let all = PathBuf::from(std::env::var_os(APART).expect("a folder"));
    let root = tempfile::tempdir_in(&all).expect("temp dir");
    let config = std::env::var_os("GIT_CONFIG_GLOBAL").expect("git's settings");
    let remotes = root.path().join("remotes").to_string_lossy().replace('\\', "/");
    std::fs::write(
        config,
        format!("[url \"{remotes}/\"]\n\tinsteadOf = https://github.com/me/\n"),
    )
    .expect("gitconfig");
    let started = Instant::now();
    let mut world = World::new(seed, root.path());
    for _ in 0..steps {
        world.step();
    }
    world.end();
    println!("seed {seed}: {:.0?} {:?}", started.elapsed(), world.tally);
}

#[test]
fn a_user_never_loses_or_doubles_a_day() {
    if !apart("a_user_never_loses_or_doubles_a_day") {
        return;
    }
    let first = number("USER_WALK_FIRST", 1);
    let steps = number("USER_WALK_STEPS", 35) as usize;
    for seed in first..first + number("USER_WALK_SEEDS", 3) {
        walk(seed, steps);
    }
}
