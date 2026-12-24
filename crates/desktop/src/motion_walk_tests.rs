//! A bounded random walk through the whole app with fixed seeds: steps, Explore, drawer, modal,
//! painting, erasing, clearing, Auto-fill, preview, good and bad replies, sizes, minimising and
//! reduced motion, 0 to 400 ms apart. It goes through the app's messages and its view only, so
//! that it holds whatever the shell is made of.
//!
//! Most sessions count their own time and take the CPU; four sleep through the real one, and
//! meet mid-way what the app times by the time of day.
//!
//! The view is drawn in software, by tiny-skia: the veils of the glass are drawn by the GPU only
//! and are not seen here, nor is any shader of it.
//!
//! No task of the app is run but those of Explore, which reach a `gh` in memory.
//!
//! `MOTION_WALK_SEEDS` and `MOTION_WALK_STEPS` make a longer run.

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Datelike as _;
use git_canvas_core::calendar::YearOption;
use git_canvas_core::gh_cli::{GhRunError, GhRunner, GhService};
use git_canvas_core::models::{
    AuthMode, BatchRecord, ContributionsResponse, ExecuteResponse, PlannedCommit, PreviewResponse,
    PushRepoResponse, RepoStatus, UndoResponse,
};
use git_canvas_core::workflow::{ActivityKind, RepoFocusTarget, StepId};
use iced::advanced::widget::operation::{focusable, Operation};
use iced::futures::StreamExt;
use iced::widget::Id;
use iced::{mouse, window, Event, Point, Rectangle, Size, Task};
use iced_runtime::{task, Action};

use crate::app::tests::{
    gh_account, pin_mid_year, sample_config_and_status, sample_repo_status_for_app, sample_sync,
    test_services,
};
use crate::app::{commit_ticks_event, App, Message};
use crate::cell_fx::PaintOrigin;
use crate::explore;
use crate::motion::{self, Place};
use crate::views::autofill_modal::AutoFillMode;
use crate::views::guide_zone::DrawerTab;
use crate::views::steps::step_sync::YearChoice;
use crate::widgets::test_rig::{Rig, Shot};

const REPO: &str = r"C:\ContribFillerTests\default-repo";
/// Both sides of the 1280 px where the sidebar turns into a rail.
const SIZES: [(f32, f32); 5] =
    [(1120.0, 720.0), (1279.0, 800.0), (1280.0, 800.0), (1360.0, 860.0), (1900.0, 980.0)];
const FRAME_MS: u64 = 16;
/// The longest wait between two actions.
const GAP_MS: u64 = 400;
/// How long every session is left alone before it is checked.
const REST_MS: u64 = 3000;
const TOAST_FADE_MS: u64 = 500;
/// How far apart the app's ticks are when only a toast waits for them.
const TOAST_TICK_MS: u64 = 250;
/// Every how many actions a frame is drawn while things move.
const DRAWN_EVERY: usize = 8;
/// The most commits a made-up preview lists.
const MOST_COMMITS: usize = 300;
/// The most messages and answers any one thing leads to.
const MOST: usize = 100;
/// What a session on the real clock meets mid-way: the app times each by the time of day.
const HOLD_LET_GO: &str = "a hold let go early";
const SQUARE_CUT_OFF: &str = "a resize or minimise while a square flies";
const WAVE_STILLED: &str = "reduced motion on while a wave lives";
const CELLS_COVERED: &str = "Explore opened while cell effects run";
const MIDWAY: [&str; 4] = [HOLD_LET_GO, SQUARE_CUT_OFF, WAVE_STILLED, CELLS_COVERED];

/// What a message ends there and then.
#[derive(Clone, Copy)]
enum Ends {
    Holds,
    /// Nothing travels through a resize or off screen.
    Travel,
    Motion,
}

/// A `gh` with one repository and nothing in it.
struct Gh;

impl GhRunner for Gh {
    fn run<'a>(
        &'a self,
        args: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
        Box::pin(async move {
            let path = args.get(1).map_or("", String::as_str);
            Ok(if !path.starts_with("user/repos") {
                "{}".into()
            } else if path.ends_with("&page=1") {
                r#"[{"full_name":"me/r0","private":true,"html_url":"https://github.com/me/r0"}]"#
                    .into()
            } else {
                "[]".into()
            })
        })
    }
}

/// Runs a task of Explore to its end and returns what it answers.
fn answers_of(task: Task<Message>) -> Vec<Message> {
    let Some(stream) = task::into_stream(task) else { return Vec::new() };
    let runtime = tokio::runtime::Builder::new_current_thread().build().expect("runtime");
    let actions: Vec<Action<Message>> = runtime.block_on(stream.take(MOST).collect());
    actions
        .into_iter()
        .filter_map(|action| match action {
            Action::Output(message @ Message::Explore(_)) => Some(message),
            _ => None,
        })
        .collect()
}

/// Every box, text and field of a view with the place its layout gives it.
struct Places(Arc<Mutex<Vec<(Rectangle, String)>>>);

impl Places {
    fn of(rig: &mut Rig, app: &App) -> Vec<(Rectangle, String)> {
        let found = Arc::default();
        rig.operate(app.view(), Places(Arc::clone(&found)));
        let found = std::mem::take(&mut *found.lock().expect("places"));
        found
    }

    fn note(&self, bounds: Rectangle, what: &str) {
        self.0.lock().expect("places").push((bounds, what.to_string()));
    }
}

impl Operation for Places {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn container(&mut self, _: Option<&Id>, bounds: Rectangle) {
        self.note(bounds, "");
    }

    fn text(&mut self, _: Option<&Id>, bounds: Rectangle, text: &str) {
        self.note(bounds, text);
    }

    fn focusable(&mut self, _: Option<&Id>, bounds: Rectangle, _: &mut dyn focusable::Focusable) {
        self.note(bounds, "field");
    }
}

/// How the walk's time goes by.
#[derive(Clone, Copy, PartialEq)]
enum Clock {
    /// By the walk's own count.
    Virtual,
    /// Slept through: what reads the time of day for itself, such as a flying square, is then
    /// met in mid-way.
    Real,
}

struct Walk {
    app: App,
    rig: Rig,
    /// The walk's time, in ms after the rig's start.
    ms: u64,
    clock: Clock,
    seed: u64,
    rng: fastrand::Rng,
    /// Answers of `gh` on their way to the app.
    late: Vec<Message>,
    /// What the made-up repository holds: commits ahead, and the batch that can be undone.
    ahead: u32,
    batch: Option<BatchRecord>,
    log: Vec<String>,
    /// What the session got to, so that a walk that no longer reaches it is noticed.
    reached: BTreeSet<&'static str>,
    /// Batches whose ticks ran: what happens to them is taken in turn.
    ticked: u64,
    /// The walk's time of the last `AnimationTick`.
    ticked_at: u64,
}

impl Drop for Walk {
    fn drop(&mut self) {
        // With one test thread the next test runs on this one.
        motion::set_moving_in_software(false);
        if std::thread::panicking() {
            let from = self.log.len().saturating_sub(40);
            eprintln!("seed {}, the last steps:\n{}", self.seed, self.log[from..].join("\n"));
        }
    }
}

fn step_of(at: usize) -> StepId {
    StepId::all()[at]
}

impl Walk {
    /// A booted app with an account, a ready repository and the year's chart, at rest.
    fn new(seed: u64, clock: Clock) -> Self {
        motion::set_moving_in_software(true);
        let mut services = test_services();
        Arc::get_mut(&mut services).expect("not shared yet").gh =
            GhService::with_runner(Arc::new(Gh));
        let (mut app, _) = App::boot(services);
        pin_mid_year(&mut app);
        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(REPO, 0))));
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("me"))));
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[]))));
        let mut walk = Walk {
            app,
            rig: Rig::new(SIZES[3].0, SIZES[3].1),
            ms: 0,
            clock,
            seed,
            rng: fastrand::Rng::with_seed(seed),
            late: Vec::new(),
            ahead: 0,
            batch: None,
            log: Vec::new(),
            reached: BTreeSet::new(),
            ticked: 0,
            ticked_at: 0,
        };
        walk.answer_all();
        match clock {
            Clock::Virtual => walk.run_for(REST_MS),
            Clock::Real => walk.rest_frames(),
        }
        assert!(!walk.app.needs_animation_frames(), "boot settled");
        walk
    }

    /// Frames a display's apart for [`REST_MS`]; on the real clock only as long as anything is
    /// waited for, since a frame beyond that is only a sleep.
    fn rest_frames(&mut self) {
        for _ in 0..REST_MS / FRAME_MS {
            if self.clock == Clock::Real
                && !self.app.needs_animation_frames()
                && !self.app.needs_toast_expiry_ticks()
                && !self.app.surface_needs_frames_at(Instant::now())
            {
                return;
            }
            self.frame(FRAME_MS);
        }
    }

    fn now(&self) -> std::time::Instant {
        self.rig.at(self.ms)
    }

    fn tell(&mut self, message: Message) {
        // A link clicked in the view must never open a browser.
        if matches!(message, Message::OpenExternalUrl(_)) {
            return;
        }
        let explore = matches!(message, Message::Explore(_));
        let ends = self.meets(&message);
        let was_shown = self.app.shown_step();
        let task = self.app.update(message);
        if explore {
            self.late.extend(answers_of(task));
        }
        self.check(was_shown);
        match ends {
            Some(Ends::Holds) => assert!(!self.holding(), "a hold goes on after its release"),
            Some(Ends::Travel) => assert!(self.app.flights.is_empty(), "a square still flies"),
            Some(Ends::Motion) => assert!(
                self.app.flights.is_empty() && !self.a_wave_lives(),
                "something still travels in reduced motion"
            ),
            None => {}
        }
    }

    fn holding(&self) -> bool {
        self.app.clear_draft_hold.is_holding()
            || self.app.undo_hold.is_holding()
            || self.app.action_hold.is_holding()
    }

    fn a_wave_lives(&self) -> bool {
        self.app.waves.waves(Instant::now()).next().is_some()
    }

    /// What `message` is about to end, noting what it finds mid-way.
    fn meets(&mut self, message: &Message) -> Option<Ends> {
        let ends = match message {
            Message::CancelAllHolds => Some(Ends::Holds),
            Message::WindowResized(size)
                if *size == Size::ZERO || *size != self.app.window_size =>
            {
                Some(Ends::Travel)
            }
            Message::ToggleReducedMotion if !self.app.anim.reduced_motion => Some(Ends::Motion),
            _ => None,
        };
        let covers = matches!(message, Message::Explore(explore::Message::Enter))
            && !self.app.explore.is_open();
        let met = match ends {
            Some(Ends::Holds) if self.holding() => Some(HOLD_LET_GO),
            Some(Ends::Travel) if !self.app.flights.is_empty() => Some(SQUARE_CUT_OFF),
            Some(Ends::Motion) if self.a_wave_lives() => Some(WAVE_STILLED),
            None if covers && self.app.cell_fx.is_active(Instant::now()) => Some(CELLS_COVERED),
            _ => None,
        };
        self.reached.extend(met);
        ends
    }

    /// Whether new commits are being ticked on step 4.
    fn ticking(&self) -> bool {
        self.app.commit_ticks.as_ref().is_some_and(|ticks| !ticks.is_over())
    }

    /// Hands events to the view as the window would, and to what the app listens for beside it
    /// while commits are ticked.
    fn send(&mut self, event: &[Event]) -> (usize, bool) {
        let heard: Vec<Message> = if self.ticking() {
            let window = window::Id::unique();
            event
                .iter()
                .filter_map(|event| {
                    commit_ticks_event(event.clone(), iced::event::Status::Ignored, window)
                })
                .collect()
        } else {
            Vec::new()
        };
        let (messages, asks) = self.rig.send(self.app.view(), event);
        let said = messages.len();
        for message in messages.into_iter().chain(heard) {
            self.tell(message);
        }
        (said, asks)
    }

    /// One frame `dt` ms on: the app's tick when it subscribes to one, then the redraw.
    fn frame(&mut self, dt: u64) -> (usize, bool) {
        if self.clock == Clock::Real {
            std::thread::sleep(Duration::from_millis(dt));
        }
        // Never behind the time of day, which the app reads for itself to stamp what it starts:
        // on a busy machine those would otherwise lie ahead of every frame and never end.
        let real = self.rig.at(0).elapsed().as_millis() as u64 + 1;
        self.ms = match self.clock {
            Clock::Virtual => (self.ms + dt).max(real),
            Clock::Real => real,
        };
        // As the app subscribes: every frame while something moves, else every
        // [`TOAST_TICK_MS`] while a toast is to go.
        let toasts = self.app.needs_toast_expiry_ticks() && self.ms >= self.ticked_at + TOAST_TICK_MS;
        if self.app.needs_animation_frames() || toasts {
            self.ticked_at = self.ms;
            self.tell(Message::AnimationTick(self.now()));
        }
        // A minimised window is not redrawn.
        if self.app.window_minimized {
            return (0, false);
        }
        self.send(&[Event::Window(window::Event::RedrawRequested(self.now()))])
    }

    /// Frames until `ms` after `since` by the real clock. A busy machine oversleeps each wait,
    /// so that a sum of waits falls behind what the app has timed.
    fn run_until(&mut self, since: Instant, ms: u64) {
        while since.elapsed() < Duration::from_millis(ms) {
            self.frame(FRAME_MS);
        }
    }

    /// Frames for `ms`: the first ones a display's apart, later ones also as far apart as a
    /// busy machine's.
    fn run_for(&mut self, ms: u64) {
        let mut left = ms;
        let mut count = 0;
        while left > 0 {
            let slow = if count < 2 { FRAME_MS } else { self.rng.u64(FRAME_MS..100) };
            let dt = slow.min(left);
            left -= dt;
            count += 1;
            self.frame(dt);
        }
    }

    fn mouse(&mut self, event: mouse::Event) {
        self.send(&[Event::Mouse(event)]);
    }

    fn click_at(&mut self, at: Point) {
        self.rig.point(at.x, at.y);
        self.mouse(mouse::Event::CursorMoved { position: at });
        self.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let held = self.rng.u64(0..50);
        self.run_for(held);
        self.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    }

    /// The status of the made-up repository.
    fn status(&self) -> RepoStatus {
        RepoStatus {
            latest_batch: self.batch.clone(),
            ..sample_repo_status_for_app(self.ahead)
        }
    }

    fn chart(&mut self) -> ContributionsResponse {
        let mut sync = sample_sync("me", &[]);
        sync.year = self.app.year_option.as_api_string();
        sync
    }

    /// Answers one thing the app waits for, well or with an error; false when it waits for
    /// nothing.
    fn answer(&mut self, well: bool) -> bool {
        let failure = || "lỗi mạng".to_string();
        let message = if self.app.config_loading {
            let config = sample_config_and_status(REPO, self.ahead);
            Message::RepoConfigLoaded(if well { Ok(config) } else { Err(failure()) })
        } else if self.app.account_loading {
            Message::AccountStatusLoaded(gh_account(Some("me")))
        } else if self.app.sync_loading {
            let chart = self.chart();
            Message::SyncCompleted(if well { Ok(chart) } else { Err(failure()) })
        } else if self.app.repos_loading {
            let repos = if well { Ok(Vec::new()) } else { Err(failure()) };
            Message::ReposLoaded(self.app.repos_seq, repos)
        } else if self.app.reloading_status {
            let status = self.status();
            Message::ReloadRepoStatusCompleted {
                seq: self.app.reload_seq,
                target_repo: self.app.reload_target_repo.clone().unwrap_or_default(),
                result: if well { Ok(status) } else { Err(failure()) },
            }
        } else {
            let Some(activity) = self.app.session.running_activity() else {
                return false;
            };
            match activity {
                ActivityKind::Preview => {
                    Message::PreviewCompleted(if well { Ok(self.preview()) } else { Err(failure()) })
                }
                ActivityKind::Execute => Message::ExecuteCommitsCompleted(if well {
                    Ok(self.executed())
                } else {
                    Err(failure())
                }),
                ActivityKind::Undo => Message::UndoCommitsCompleted(match self.batch.clone() {
                    Some(undone_batch) if well => {
                        self.ahead = self.ahead.saturating_sub(undone_batch.commit_count);
                        self.batch = None;
                        Ok(UndoResponse { undone_batch, status: self.status() })
                    }
                    _ => Err(failure()),
                }),
                ActivityKind::Push => Message::PushCompleted(if well {
                    let pushed_commit_count = self.ahead;
                    self.ahead = 0;
                    self.batch = None;
                    Ok(PushRepoResponse {
                        pushed_branch: "main".into(),
                        pushed_commit_count,
                        remote_repo_label: Some("octo/repo".into()),
                        status: self.status(),
                    })
                } else {
                    Err(failure())
                }),
                ActivityKind::Repo => Message::RepoStatusUpdated(if well {
                    Ok(self.status())
                } else {
                    Err(failure())
                }),
                ActivityKind::Schedule => Message::ScheduleSaved(if well {
                    Ok(sample_config_and_status(REPO, self.ahead))
                } else {
                    Err(failure())
                }),
                ActivityKind::Sync => unreachable!("a sync is answered while `sync_loading`"),
            }
        };
        self.log.push(format!("answer well={well}"));
        self.tell(message);
        true
    }

    fn answer_all(&mut self) {
        for _ in 0..MOST {
            if !self.answer(true) {
                return;
            }
        }
        panic!("the app waits without end: {:?}", self.app.session.running_activity());
    }

    /// A preview of the draft, as far as it is listed.
    fn preview(&mut self) -> PreviewResponse {
        let commits: Vec<PlannedCommit> = self
            .app
            .draft_counts
            .iter()
            .flat_map(|(date, &count)| {
                std::iter::repeat_n(date, count as usize).enumerate().map(|(n, date)| {
                    PlannedCommit {
                        date: date.clone(),
                        iso_timestamp: format!("{date}T10:{:02}:00+07:00", n % 60),
                        unix_seconds: 1_770_000_000 + n as i64 * 60,
                        tz_offset_no_colon: "+0700".into(),
                        message: format!("chore: log ({date})"),
                    }
                })
            })
            .take(MOST_COMMITS)
            .collect();
        PreviewResponse {
            total_commits: commits.len(),
            exceeds_safe_threshold: self.rng.bool(),
            threshold: 500,
            commits,
        }
    }

    fn executed(&mut self) -> ExecuteResponse {
        let commit_count = self.app.executing_counts.values().sum();
        self.ahead += commit_count;
        let batch = BatchRecord {
            id: format!("b{}", self.ms),
            repo_path: REPO.into(),
            branch_name: "main".into(),
            before_head_sha: Some("aaa".into()),
            after_head_sha: "bbb".into(),
            commit_count,
            created_at: "2026-01-10T10:00:00Z".into(),
            first_date: "2026-01-10".into(),
            last_date: "2026-01-10".into(),
        };
        self.batch = Some(batch.clone());
        ExecuteResponse { batch, status: self.status() }
    }

    /// A day the chart lets one paint.
    fn day(&mut self) -> Option<String> {
        let days: Vec<&String> = self
            .app
            .heatmap_grid
            .weeks
            .iter()
            .flatten()
            .filter(|cell| cell.in_range && !cell.locked)
            .map(|cell| &cell.date)
            .collect();
        (!days.is_empty()).then(|| days[self.rng.usize(0..days.len())].clone())
    }

    /// Paints as the heatmap does it: with the place of the pointer and of the cell.
    fn paint(&mut self, origin: PaintOrigin) {
        let Some(date) = self.day() else { return };
        let at = Point::new(300.0 + self.rng.f32() * 600.0, 100.0 + self.rng.f32() * 100.0);
        motion::note_action(at);
        motion::note_place(Place::PaintedCell, Rectangle::new(at, Size::new(12.0, 12.0)));
        self.tell(Message::HeatmapPaint(date, origin));
    }

    fn resize(&mut self, (width, height): (f32, f32)) {
        self.log.push(format!("resize {width}x{height}"));
        let size = Size::new(width, height);
        if size != self.app.window_size || self.app.window_minimized {
            self.rig.size = size;
            self.tell(Message::WindowResized(size));
            assert!(!self.app.anim.is_stage_staggering(), "a step change travels through a resize");
        }
    }

    /// Words of the view that can be clicked at.
    fn click_a_text(&mut self) {
        let texts: Vec<(Rectangle, String)> = Places::of(&mut self.rig, &self.app)
            .into_iter()
            .filter(|(_, text)| !text.is_empty())
            .collect();
        if !texts.is_empty() {
            let (at, text) = texts[self.rng.usize(0..texts.len())].clone();
            self.log.push(format!("click text {text:?}"));
            self.click_at(at.center());
        }
    }

    fn hold(&mut self, start: Message) {
        let at = Point::new(self.rng.f32() * 1000.0, self.rng.f32() * 700.0);
        motion::note_action(at);
        self.log.push(format!("{start:?}"));
        self.tell(start);
        let held = self.rng.u64(0..1600);
        self.run_for(held);
        self.tell(Message::CancelAllHolds);
    }

    fn say(&mut self, message: Message) {
        self.log.push(format!("{message:?}"));
        // Where the widget that says it would have noted the person's pointer.
        if self.rng.bool() {
            let at = Point::new(self.rng.f32() * 1000.0, self.rng.f32() * 700.0);
            motion::note_action(at);
        }
        self.tell(message);
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> T {
        from[self.rng.usize(0..from.len())].clone()
    }

    /// Waits, now and then not at all, so that what comes next often finds things mid-way.
    fn pause(&mut self) {
        // Closer together on the real clock, where a wait is slept through.
        let gap = if self.clock == Clock::Real { GAP_MS / 2 } else { GAP_MS };
        let longest = if self.rng.u8(0..100) < 40 { 50 } else { gap };
        let wait = self.rng.u64(0..=longest);
        self.run_for(wait);
    }

    /// Nothing over the steps and motion on, so that what comes next is seen.
    fn clear_the_way(&mut self) {
        if self.app.window_minimized {
            let size = self.app.window_size;
            self.resize((size.width, size.height));
        }
        if self.app.anim.reduced_motion {
            self.say(Message::ToggleReducedMotion);
        }
        if self.app.explore.is_open() {
            let back = self.app.session.selected_step_id;
            self.say(Message::SelectStep(back));
        }
        if self.app.autofill_modal.open {
            self.say(Message::CloseAutoFillModal);
        }
        if self.app.active_drawer.is_some() {
            self.say(Message::CloseDrawer);
        }
    }

    /// Sets up and interrupts, one in turn, what only the real clock lets a session meet
    /// mid-way.
    fn midway(&mut self, turn: usize) {
        self.log.push(format!("midway {}", turn % MIDWAY.len()));
        self.clear_the_way();
        self.answer_all();
        self.say(Message::SelectStep(StepId::Paint));
        // A frame between the two, in which the badge of the draft tells where it is.
        self.paint(PaintOrigin::Press);
        self.run_for(50);
        self.paint(PaintOrigin::Press);
        let wait = self.rng.u64(0..=100);
        match MIDWAY[turn % MIDWAY.len()] {
            HOLD_LET_GO => {
                let draft = self.app.draft_counts.clone();
                let pressed = Instant::now();
                self.say(Message::ClearDraftHoldStart);
                self.run_until(pressed, 100 + 4 * wait);
                self.say(Message::CancelAllHolds);
                // A machine that stalled may have held it its 900 ms: then it acts by right.
                let early = pressed.elapsed() < Duration::from_millis(900);
                // Past the time the hold would have taken.
                self.run_until(pressed, 950);
                if early {
                    assert_eq!(self.app.draft_counts, draft, "a hold let go acted all the same");
                }
            }
            SQUARE_CUT_OFF => {
                self.run_for(wait);
                let size = self.app.window_size;
                if turn % 8 < 4 {
                    let other = SIZES.into_iter().find(|&(w, h)| Size::new(w, h) != size);
                    self.resize(other.expect("two sizes"));
                } else {
                    self.log.push("minimise".into());
                    self.tell(Message::WindowResized(Size::ZERO));
                }
            }
            WAVE_STILLED => {
                self.run_for(wait);
                self.say(Message::ToggleReducedMotion);
                self.run_for(wait);
                self.say(Message::ToggleReducedMotion);
            }
            _ => {
                self.run_for(wait / 2);
                self.say(Message::Explore(explore::Message::Enter));
            }
        }
    }

    /// Asks for the dry run of a few painted days.
    fn ask_for_dry_run(&mut self) {
        // With nothing outstanding and a healthy repository, so that the way is open.
        self.answer_all();
        self.say(Message::RepoStatusUpdated(Ok(self.status())));
        if self.app.status_unconfirmed {
            self.say(Message::ReloadRepoStatus);
        }
        let option = YearOption::Specific(self.app.today.year());
        self.say(Message::SelectYear(YearChoice { option }));
        self.answer_all();
        for _ in 0..self.rng.usize(1..4) {
            self.paint(PaintOrigin::Press);
        }
        self.say(Message::ProceedToCommitsFromDraft);
    }

    /// From a painted day to the push, each answer mostly a good one.
    fn journey(&mut self) {
        self.log.push("journey".into());
        self.ask_for_dry_run();
        self.pause();
        self.reply();
        self.pause();
        self.execute();
        self.pause();
        self.reply();
        self.pause();
        if self.rng.u8(0..100) < 20 {
            self.hold(Message::UndoHoldStart);
        } else {
            self.hold(Message::ActionHoldStart);
        }
        self.reply();
    }

    fn reply(&mut self) {
        let well = self.rng.u8(0..100) < 75;
        self.answer(well);
    }

    fn execute(&mut self) {
        if self.app.preview.as_ref().is_some_and(|p| p.exceeds_safe_threshold) {
            self.say(Message::ToggleLargeBatchConfirm(true));
        }
        self.say(Message::ExecuteCommits);
    }

    /// Where the view says "Tạo N commit (Local)".
    fn create_button(&mut self) -> Option<Point> {
        Places::of(&mut self.rig, &self.app)
            .into_iter()
            .find(|(_, text)| text.starts_with("Tạo ") && text.ends_with("commit (Local)"))
            .map(|(at, _)| at.center())
    }

    /// A batch sent by a click on step 4's button. When its reply finds step 4 on screen the
    /// ticks run, and then in turn: they are let be, Explore opens over them, the button's place
    /// is pressed again, or the world says something.
    fn ticked_batch(&mut self) {
        self.log.push("ticked batch".into());
        // Nothing over step 4, so that the batch is one that is seen.
        self.clear_the_way();
        self.ask_for_dry_run();
        self.answer_all();
        self.pause();
        self.run_for(REST_MS / 6);
        if self.app.preview.as_ref().is_some_and(|p| p.exceeds_safe_threshold) {
            self.say(Message::ToggleLargeBatchConfirm(true));
        }
        let Some(button) = self.create_button() else { return };
        self.click_at(button);
        if self.app.session.running_activity() != Some(ActivityKind::Execute) {
            return;
        }
        self.pause();
        let seen = self.app.session.selected_step_id == StepId::Commits
            && !self.app.explore.is_open()
            && !self.app.anim.is_stage_leaving()
            && !self.app.software_gpu;
        assert!(self.answer(true), "the batch waits for its reply");
        assert_eq!(self.ticking(), seen, "ticks for a batch that was seen, and only then");
        if !seen {
            return;
        }
        self.reached.insert("ticks");
        self.ticked += 1;
        // The second press comes with no frame in between: on the busiest machine too it finds
        // the ticks running.
        if self.ticked % 4 != 2 {
            let wait = self.rng.u64(0..=200);
            self.run_for(wait);
        }
        match self.ticked % 4 {
            0 => {}
            1 => {
                self.say(Message::Explore(explore::Message::Enter));
                assert!(!self.ticking(), "ticks under Explore");
                self.reached.insert("Explore over ticks");
            }
            2 => {
                assert!(self.ticking(), "no time has passed since the reply");
                self.click_at(button);
                self.say(Message::ExecuteCommits);
                self.reached.insert("second press in ticks");
            }
            _ => {
                let size = self.pick(&SIZES);
                let message = self.pick(&[
                    Message::RepoStatusUpdated(Ok(self.status())),
                    Message::WindowUnfocused,
                    Message::WindowResized(Size::new(size.0, size.1)),
                ]);
                if let Message::WindowResized(_) = message {
                    self.resize(size);
                } else {
                    self.say(message);
                }
            }
        }
        assert_ne!(
            self.app.session.running_activity(),
            Some(ActivityKind::Execute),
            "a second batch"
        );
        assert!(self.app.executing_counts.is_empty(), "a second batch");
    }

    /// The drawer over Explore while the repository's counters change under it.
    fn drawer_over_explore(&mut self) {
        self.log.push("drawer over Explore".into());
        if !self.app.explore.is_open() {
            self.say(Message::Explore(explore::Message::Enter));
            self.pause();
        }
        let tab = self.pick(&[DrawerTab::Repo, DrawerTab::Guide]);
        if self.app.active_drawer.is_none() {
            self.say(Message::ToggleDrawer(tab));
        }
        for _ in 0..self.rng.usize(1..4) {
            self.ahead = self.rng.u32(0..40);
            self.batch = None;
            self.say(Message::RepoStatusUpdated(Ok(self.status())));
            self.reached.insert("counters under the drawer over Explore");
            let wait = self.rng.u64(0..=200);
            self.run_for(wait);
        }
        if self.rng.bool() {
            self.say(Message::CloseDrawer);
        }
        if self.rng.bool() {
            let back = self.app.session.selected_step_id;
            let wait = self.rng.u64(0..=200);
            self.run_for(wait);
            self.say(Message::SelectStep(back));
        }
    }

    /// Into Explore and out of it, each time before or after the last change has arrived.
    fn in_and_out(&mut self) {
        self.log.push("in and out".into());
        for _ in 0..self.rng.usize(3..8) {
            let back = self.app.session.selected_step_id;
            let open = self.app.explore.is_open();
            self.say(if open {
                Message::SelectStep(back)
            } else {
                Message::Explore(explore::Message::Enter)
            });
            let wait = self.rng.u64(0..=200);
            self.run_for(wait);
        }
    }

    /// Gets the walk out of what would else hold for the rest of a session.
    fn come_back(&mut self) {
        if self.app.window_minimized && self.rng.bool() {
            let size = self.app.window_size;
            self.resize((size.width, size.height));
        }
        if self.app.anim.reduced_motion && self.rng.u8(0..100) < 25 {
            self.say(Message::ToggleReducedMotion);
        }
        if self.app.config_error.is_some() && self.rng.u8(0..100) < 25 {
            self.say(Message::RetryLoadConfig);
        }
        let refused = self.app.repo_status.as_ref().is_some_and(|s| s.unsafe_config_key.is_some());
        if refused && self.rng.u8(0..100) < 25 {
            self.say(Message::RepoStatusUpdated(Ok(self.status())));
        }
    }

    /// One thing a person or the world does.
    fn act(&mut self) {
        self.come_back();
        if !self.late.is_empty() && self.rng.u8(0..100) < 40 {
            let message = self.late.remove(self.rng.usize(0..self.late.len()));
            self.log.push("answer of gh".into());
            self.tell(message);
        }
        match self.rng.u8(0..100) {
            0..=5 => {
                let step = step_of(self.rng.usize(0..5));
                self.say(Message::SelectStep(step));
            }
            6..=7 => self.drawer_over_explore(),
            8..=12 => self.ticked_batch(),
            13..=14 => {
                let back = self.app.session.selected_step_id;
                let open = self.app.explore.is_open();
                let explored = Message::Explore(explore::Message::Enter);
                self.say(if open { Message::SelectStep(back) } else { explored });
            }
            15..=17 => self.in_and_out(),
            18..=23 => {
                let tab = self.pick(&[DrawerTab::Repo, DrawerTab::Guide]);
                let message = self.pick(&[
                    Message::ToggleDrawer(tab),
                    Message::SelectDrawerTab(tab),
                    Message::CloseDrawer,
                    Message::EscapePressed,
                ]);
                self.say(message);
            }
            24..=29 => {
                let mode = self.pick(&AutoFillMode::ALL);
                let message = if self.app.autofill_modal.open {
                    self.pick(&[
                        Message::CloseAutoFillModal,
                        Message::ApplyAutoFill,
                        Message::AutoFillSelectMode(mode),
                        Message::AutoFillPixelTextInput("HELLO".into()),
                        Message::AutoFillDensitySlider(90),
                        Message::EscapePressed,
                    ])
                } else {
                    Message::OpenAutoFillModal
                };
                self.say(message);
            }
            30..=37 => {
                let origin = self.pick(&[PaintOrigin::Press, PaintOrigin::Keyboard]);
                self.log.push("paint".into());
                self.paint(origin);
            }
            38..=41 => {
                self.log.push("paint by drag".into());
                for _ in 0..self.rng.usize(3..12) {
                    self.paint(PaintOrigin::Drag);
                    let wait = self.rng.u64(0..60);
                    self.run_for(wait);
                }
            }
            42..=45 => {
                if let Some(date) = self.day() {
                    let delta = self.pick(&[-3, 3]);
                    let message = self.pick(&[
                        Message::HeatmapErase(date.clone()),
                        Message::HeatmapAdjustCell(date, delta),
                    ]);
                    self.say(message);
                }
            }
            46..=48 => self.hold(Message::ClearDraftHoldStart),
            49..=55 => {
                let message = self.pick(&[
                    Message::ProceedToCommitsFromDraft,
                    Message::ProceedToCommitsFromDraft,
                    Message::GeneratePreview,
                    Message::BackToEditDraft,
                ]);
                self.say(message);
            }
            56..=58 => self.execute(),
            59..=60 => self.journey(),
            61..=63 => self.hold(Message::ActionHoldStart),
            64 => self.hold(Message::UndoHoldStart),
            65..=73 => self.reply(),
            // What opens a banner.
            74..=76 => {
                let mut unsafe_status = self.status();
                unsafe_status.unsafe_config_key = Some("core.hooksPath".into());
                let message = self.pick(&[
                    Message::RepoConfigLoaded(Err("không đọc được cấu hình".into())),
                    Message::RepoStatusUpdated(Ok(unsafe_status)),
                    Message::RepoStatusUpdated(Ok(self.status())),
                    Message::RetryLoadConfig,
                    Message::SubmitFetch,
                ]);
                self.say(message);
            }
            77..=80 => {
                let size = self.pick(&SIZES);
                self.resize(size);
            }
            81..=82 => {
                if self.app.window_minimized {
                    let size = self.app.window_size;
                    self.resize((size.width, size.height));
                } else {
                    self.log.push("minimise".into());
                    self.tell(Message::WindowResized(Size::ZERO));
                    assert!(!self.app.anim.is_stage_staggering(), "a step change off screen");
                }
            }
            83..=84 => self.say(Message::ToggleReducedMotion),
            85..=86 => {
                let message = self.pick(&[
                    Message::ToggleMotionBackground,
                    Message::WindowUnfocused,
                    Message::WindowFocused,
                ]);
                self.say(message);
            }
            87..=91 => {
                if !self.app.window_minimized {
                    self.click_a_text();
                }
            }
            92..=94 => {
                if !self.app.window_minimized {
                    let size = self.rig.size;
                    let at =
                        Point::new(self.rng.f32() * size.width, self.rng.f32() * size.height);
                    self.log.push(format!("click {at:?}"));
                    self.click_at(at);
                }
            }
            _ => {
                let option = YearOption::Specific(self.app.today.year());
                let target = self.pick(&[RepoFocusTarget::Repo, RepoFocusTarget::Origin]);
                let message = self.pick(&[
                    Message::FocusRepoStep(target),
                    Message::ToggleScheduleSettings,
                    Message::SaveSchedule,
                    Message::SaveLocalAuthor,
                    Message::SelectYear(YearChoice { option }),
                    Message::SelectYear(YearChoice { option: YearOption::LastYear }),
                    Message::SetBrushCount(9),
                    Message::ToggleOnlyEmptyCells,
                    Message::RefetchAfterPush,
                    Message::SetAuthMode(AuthMode::Gh),
                ]);
                self.say(message);
            }
        }
    }

    /// The step on screen is the selected one, the one that was there and is still leaving, or
    /// step 4 while its commits are ticked in a window that shows it; with reduced motion nothing
    /// of the app's own is under way.
    fn check(&self, was_shown: StepId) {
        let selected = self.app.session.selected_step_id;
        let shown = self.app.shown_step();
        if self.ticking() {
            assert_eq!(shown, StepId::Commits, "ticks run over another step");
            assert!(
                !(self.app.explore.is_open()
                    || self.app.window_minimized
                    || self.app.anim.reduced_motion
                    || self.app.software_gpu),
                "ticks run where nobody sees them"
            );
        } else if shown != selected {
            assert!(self.app.anim.is_stage_leaving(), "{shown:?} is shown for {selected:?}");
            assert_eq!(shown, was_shown, "what leaves was not on screen");
        }
        if self.app.anim.reduced_motion {
            assert!(!self.app.anim.is_active(), "something moves in reduced motion");
        }
        // Whatever asks for no frames is where it was going.
        if !self.app.needs_animation_frames() {
            self.assert_arrived();
        }
    }

    /// The counters, the drawer, the modal, the way to Explore and the step change stand
    /// exactly where they were going.
    fn assert_arrived(&self) {
        if let Some(status) = &self.app.repo_status {
            assert_eq!(
                (self.app.anim.commits_display(), self.app.anim.ahead_display()),
                (status.total_commit_count, status.ahead_count),
                "the counters stopped short"
            );
        }
        let all_the_way = |open: bool| if open { 1.0 } else { 0.0 };
        let anim = &self.app.anim;
        let drawer = all_the_way(self.app.active_drawer.is_some());
        assert_eq!(anim.drawer.value(), drawer, "the drawer stopped short");
        let modal = all_the_way(self.app.autofill_modal.open);
        assert_eq!(anim.modal.value(), modal, "the modal stopped short");
        let explore = all_the_way(self.app.explore.is_open());
        assert_eq!(anim.explore_stage(), explore, "the way to Explore stopped short");
        assert!(!anim.is_stage_staggering(), "the step change stopped short");
    }

    /// Lets everything go, answers all work, waits [`REST_MS`] and checks that the app is still
    /// and looks like one that was never anywhere else.
    fn rest(&mut self) {
        self.log.push("rest".into());
        if self.app.window_minimized {
            let size = self.app.window_size;
            self.resize((size.width, size.height));
        }
        self.tell(Message::CancelAllHolds);
        if self.app.motion_background {
            self.tell(Message::ToggleMotionBackground);
        }
        // The pointer goes, and a press beside everything closes what is open and unfocuses.
        self.rig.leave();
        self.mouse(mouse::Event::CursorLeft);
        self.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        self.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        self.rig.operate(self.app.view(), focusable::unfocus::<()>());
        for _ in 0..MOST {
            self.answer_all();
            if self.late.is_empty() {
                break;
            }
            let message = self.late.remove(0);
            self.tell(message);
        }
        assert!(self.late.is_empty(), "answers without end");

        self.rest_frames();
        // A toast that goes by itself lives longer than that: let the last one fade out.
        for _ in 0..REST_MS / FRAME_MS {
            if !self.app.needs_toast_expiry_ticks() {
                break;
            }
            self.frame(FRAME_MS);
        }
        for _ in 0..TOAST_FADE_MS / FRAME_MS {
            self.frame(FRAME_MS);
        }
        // Before the tick below, which would bring anything a step further.
        self.assert_arrived();
        // A wave ages by the time it is asked at; this drops those over by the walk's clock.
        self.tell(Message::AnimationTick(self.now()));
        self.frame(FRAME_MS);

        assert!(!self.app.needs_animation_frames(), "the app still asks for frames");
        assert!(!self.app.surface_needs_frames_at(self.now()), "the glass still asks for frames");
        assert_eq!(self.frame(FRAME_MS), (0, false), "a redraw asks for more");
        self.check(self.app.shown_step());
        assert!(self.app.commit_ticks.is_none(), "the ticks' preview is still kept");
        self.looks_fresh();
    }

    /// The pixels and the layout are those of a view built now for the first time.
    fn looks_fresh(&mut self) {
        let size = self.rig.size;
        let seen = self.rig.frame(self.ms, self.app.view());
        let mut fresh = Rig::new(size.width, size.height);
        // Until it asks for no more, without painting what nobody compares: that is most of
        // the walk's time.
        let mut drawn_at = 0;
        for frame in 0..200 {
            drawn_at = (frame + 1) * FRAME_MS;
            let redraw = Event::Window(window::Event::RedrawRequested(fresh.at(frame * FRAME_MS)));
            if !fresh.send(self.app.view(), &[redraw]).1 {
                break;
            }
        }
        let twin: Shot = fresh.frame(drawn_at, self.app.view());
        let (old, new) = (Places::of(&mut self.rig, &self.app), Places::of(&mut fresh, &self.app));
        let moved = old.iter().zip(&new).find(|(a, b)| a != b);
        assert!(
            moved.is_none() && old.len() == new.len(),
            "the layout differs from a fresh one: {moved:?}, {} and {} places",
            old.len(),
            new.len()
        );
        let differing: Vec<usize> = seen
            .pixels()
            .chunks(4)
            .zip(twin.pixels().chunks(4))
            .enumerate()
            .filter_map(|(at, (a, b))| (a != b).then_some(at))
            .collect();
        if let Some(&first) = differing.first() {
            let width = size.width as usize;
            let last = differing[differing.len() - 1];
            panic!(
                "{} pixels differ from a fresh view, from {:?} to {:?}",
                differing.len(),
                (first % width, first / width),
                (last % width, last / width),
            );
        }
    }

    /// Draws a frame a little way into what the last action set moving, so that `draw` of
    /// what moves runs too: a panic or an assertion in it is met.
    fn draw_moving(&mut self) {
        self.run_for(48);
        if self.app.window_minimized {
            return;
        }
        let (said, _) = self.rig.draw(self.ms, self.app.view());
        for message in said {
            self.tell(message);
        }
    }

    fn run(&mut self, steps: usize) {
        for step in 0..steps {
            self.log.push(format!("-- {step} at {} ms", self.ms));
            // Every message the action leads to is checked as it lands, in `tell`.
            if self.clock == Clock::Real && step % 8 == 3 {
                self.midway(step / 8);
            } else {
                self.act();
            }
            self.check(self.app.shown_step());
            if step % DRAWN_EVERY == 0 {
                self.draw_moving();
            }
            // The view builds and lays out, whatever the wait.
            self.send(&[]);
            let shown = self.app.shown_step();
            self.pause();
            self.check(shown);
        }
        self.rest();
    }
}

fn number(name: &str, or: u64) -> u64 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(or)
}

/// Test functions the seeds are shared out to, so that they run beside each other.
const PARTS: u64 = 4;

/// Every [`PARTS`]th seed from `part` on. The last of each four has no real GPU.
fn walk(part: u64) {
    let steps = number("MOTION_WALK_STEPS", 120) as usize;
    let seeds = number("MOTION_WALK_SEEDS", 12);
    let mut reached = BTreeSet::new();
    for seed in (part..seeds).step_by(PARTS as usize) {
        let mut walk = Walk::new(seed, Clock::Virtual);
        if seed % 4 == 3 {
            walk.tell(Message::AdaptersProbed { software_only: true });
        }
        walk.run(steps);
        reached.extend(walk.reached.iter().copied());
    }
    // The last part has no real GPU, and so no ticks. A shorter run may miss some.
    if part != 3 && steps >= 120 && seeds >= 12 {
        for what in [
            "ticks",
            "Explore over ticks",
            "second press in ticks",
            "counters under the drawer over Explore",
        ] {
            assert!(reached.contains(what), "no session of part {part} got to: {what}");
        }
    }
}

#[test]
fn long_sessions_leave_the_app_still_and_fresh_1() {
    walk(0);
}

#[test]
fn long_sessions_leave_the_app_still_and_fresh_2() {
    walk(1);
}

#[test]
fn long_sessions_leave_the_app_still_and_fresh_3() {
    walk(2);
}

#[test]
fn long_sessions_leave_the_app_still_and_fresh_4() {
    walk(3);
}

/// A session on the real clock, which is asleep most of its time: it runs beside the others.
fn real_walk(seed: u64) {
    let mut walk = Walk::new(seed, Clock::Real);
    // Enough for eight turns mid-way, each situation twice.
    let steps = number("MOTION_WALK_STEPS", 64) as usize;
    walk.run(steps);
    // The four turns come every eight steps: a shorter run has not had them all.
    if steps >= 32 {
        for what in MIDWAY {
            assert!(walk.reached.contains(what), "seed {seed} never met: {what}");
        }
    }
}

#[test]
fn real_clock_sessions_leave_the_app_still_and_fresh_1() {
    real_walk(99);
}

#[test]
fn real_clock_sessions_leave_the_app_still_and_fresh_2() {
    real_walk(100);
}

#[test]
fn real_clock_sessions_leave_the_app_still_and_fresh_3() {
    real_walk(101);
}

#[test]
fn real_clock_sessions_leave_the_app_still_and_fresh_4() {
    real_walk(102);
}
