//! `--motion-bench <csv> [--software] [--size WxH]`: the whole app on made-up data in a window of
//! its own, driven by a script, with its frame times written to a file. No account is read, `gh`
//! is never started, nothing is asked of the network and none of the owner's files are touched:
//! the app is told what it would have been answered, and nothing it asks to run is run.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use chrono::{Datelike as _, NaiveDate};
use git_canvas_core::calendar::YearOption;
use git_canvas_core::gh_cli::{GhFailure, GhRunError, GhRunner, GhService};
use git_canvas_core::github::build_http_client;
use git_canvas_core::models::{
    BatchRecord, ConfigAndStatusResponse, ContributionsResponse, ContributionsSource,
    DayContribution, ExecuteResponse, PlannedCommit, PreviewResponse, RepoStatus, ToolConfig,
};
use git_canvas_core::services::AppServices;
use git_canvas_core::storage::{StoragePaths, StorageService};
use git_canvas_core::workflow::StepId;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, renderer, Clipboard, Shell};
use iced::window::{self, RedrawRequest};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Subscription, Task, Theme};

use crate::app::{self, App};
use crate::cell_fx::PaintOrigin;
use crate::explore;
use crate::explore::bench::driver::{pace, rest_pace};
use crate::explore::bench::script::{csv, Bench, Phases, Run, REST_GRACE_SECS};
use crate::explore::bench::Args;
use crate::motion::{self, Place};
use crate::theme;
use crate::views::guide_zone::DrawerTab;
use crate::views::steps::step_sync::YearChoice;

/// Days drafted before the drag, and days the drag adds: the list ends a whole year long, 365
/// rows.
const SEEDED: u32 = 325;
const STROKE: u32 = 40;
/// Days in each batch that is created: more than the list shows at once.
const BATCH: u32 = 40;
/// What the runner in place of `gh` answers.
const NO_GH: &str = "bench: gh không được chạy";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Settle,
    Explore,
    Steps,
    /// Drafts most of a year, so that the drag works on a long list.
    Fill,
    Paint,
    Clear,
    /// Batches made from step 4, whose replies are ticked before step 5 arrives.
    Commits,
    Drawer,
    Modal,
    Rest,
    Done,
}

impl Phases for Phase {
    const SCRIPT: &'static [(Phase, f32)] = &[
        (Phase::Settle, 2.0),
        (Phase::Explore, 8.0),
        (Phase::Steps, 6.0),
        (Phase::Fill, 1.5),
        (Phase::Paint, 6.0),
        (Phase::Clear, 3.0),
        (Phase::Commits, 6.0),
        (Phase::Drawer, 5.0),
        (Phase::Modal, 5.0),
        (Phase::Rest, 4.0),
    ];
    const MEASURED: &'static [(Phase, &'static str)] = &[
        (Phase::Explore, "explore"),
        (Phase::Steps, "steps"),
        (Phase::Paint, "paint"),
        (Phase::Clear, "clear"),
        (Phase::Commits, "commits"),
        (Phase::Drawer, "drawer"),
        (Phase::Modal, "modal"),
        (Phase::Rest, "rest"),
    ];
    const REST: Phase = Phase::Rest;
    const DONE: Phase = Phase::Done;
}

/// What the script does to the app.
#[derive(Debug, Clone)]
enum Act {
    Say(Box<app::Message>),
    /// A cell painted by the pointer, as the heatmap reports it.
    Paint(String, PaintOrigin),
    /// Days drafted in one go, each as from the keyboard.
    Draft(Vec<String>),
    /// The answer to the dry run asked for: the draft, listed.
    DryRun,
    /// The answer to the batch sent off: all of it created.
    Created,
}

/// The acts of `phase`, each at its seconds into it, in order.
fn acts(phase: Phase, today: NaiveDate) -> Vec<(f32, Act)> {
    use app::Message as Say;
    // Last year: all of its days are over, so all can be painted.
    let year = today.year() - 1;
    let day = |n: u32| {
        let date = NaiveDate::from_yo_opt(year, n + 1).expect("a day of the year");
        date.format("%Y-%m-%d").to_string()
    };
    let say = |message| Act::Say(Box::new(message));
    let select = |step| say(Say::SelectStep(step));
    let five_times = |open: Say, close: Say, every: f32| {
        (0..5)
            .flat_map(|n| {
                let at = 0.1 + n as f32 * every;
                [(at, say(open.clone())), (at + every / 2.0, say(close.clone()))]
            })
            .collect()
    };
    match phase {
        Phase::Settle => vec![(0.0, select(StepId::Paint))],
        Phase::Explore => five_times(
            Say::Explore(explore::Message::Enter),
            Say::SelectStep(StepId::Paint),
            1.6,
        ),
        Phase::Steps => {
            use StepId::*;
            [Sync, Repo, Paint, Commits, Push, Commits, Paint, Repo, Sync]
                .into_iter()
                .enumerate()
                .map(|(n, step)| (0.1 + n as f32 * 0.65, select(step)))
                .collect()
        }
        Phase::Fill => vec![
            (0.0, select(StepId::Paint)),
            (0.1, say(Say::SelectYear(YearChoice { option: YearOption::Specific(year) }))),
            (0.2, say(Say::SyncCompleted(Ok(chart(year))))),
            (0.3, Act::Draft((0..SEEDED).map(day).collect())),
        ],
        Phase::Paint => (0..STROKE)
            .map(|n| {
                let origin = if n == 0 { PaintOrigin::Press } else { PaintOrigin::Drag };
                (n as f32 * 0.12, Act::Paint(day(SEEDED + n), origin))
            })
            .collect(),
        Phase::Clear => vec![(0.0, say(Say::ClearDraftHoldStart))],
        Phase::Commits => (0..3)
            .flat_map(|batch| {
                let at = batch as f32 * 2.0;
                let days = (0..BATCH).map(|n| day(batch * BATCH + n)).collect();
                [
                    (at, Act::Draft(days)),
                    (at + 0.1, select(StepId::Commits)),
                    (at + 0.5, say(Say::GeneratePreview)),
                    (at + 0.6, Act::DryRun),
                    (at + 1.0, say(Say::ExecuteCommits)),
                    (at + 1.1, Act::Created),
                ]
            })
            .collect(),
        Phase::Drawer => five_times(Say::ToggleDrawer(DrawerTab::Guide), Say::CloseDrawer, 1.0),
        Phase::Modal => five_times(Say::OpenAutoFillModal, Say::CloseAutoFillModal, 1.0),
        Phase::Rest | Phase::Done => Vec::new(),
    }
}

/// A made-up year of contributions: something on every third day.
fn chart(year: i32) -> ContributionsResponse {
    let days = (1..=365).step_by(3).filter_map(|n| NaiveDate::from_yo_opt(year, n));
    let days: Vec<(String, u32)> =
        days.map(|date| (date.format("%Y-%m-%d").to_string(), date.day() % 5 + 1)).collect();
    ContributionsResponse {
        username: explore::bench::LOGIN.into(),
        year: year.to_string(),
        source: ContributionsSource::Graphql,
        includes_private: true,
        is_estimated_count: false,
        total_contributions: days.iter().map(|(_, count)| count).sum(),
        days: days
            .into_iter()
            .map(|(date, count)| {
                let level = count.min(4) as u8;
                (date.clone(), DayContribution { date, count, level })
            })
            .collect(),
    }
}

/// A made-up repository that is ready to be filled.
fn repository(dir: &Path) -> ConfigAndStatusResponse {
    let repo_path = dir.join("repo").display().to_string();
    ConfigAndStatusResponse {
        config: ToolConfig {
            repo_path: repo_path.clone(),
            github_username: explore::bench::LOGIN.into(),
            start_hour: 9,
            end_hour: 22,
            message_templates: vec!["chore: log ({date})".into()],
        },
        status: RepoStatus {
            repo_path,
            exists: true,
            is_git_repo: true,
            branch: Some("main".into()),
            is_detached_head: false,
            head_sha: Some("bbb".into()),
            author_name: "Người dùng mẫu".into(),
            author_email: "mau@example.com".into(),
            remote_url: Some("https://github.com/mau/contribution-repo.git".into()),
            remote_repo_label: Some("mau/contribution-repo".into()),
            ahead_count: 0,
            behind_count: 0,
            has_upstream: true,
            is_working_tree_clean: true,
            tracked_file_count: 0,
            total_commit_count: 0,
            unsafe_config_key: None,
            latest_batch: None,
        },
    }
}

/// The draft as the dry run lists it.
fn dry_run(app: &App) -> PreviewResponse {
    let commits: Vec<PlannedCommit> = app
        .draft_counts
        .iter()
        .flat_map(|(date, &count)| std::iter::repeat_n(date, count as usize))
        .map(|date| PlannedCommit {
            date: date.clone(),
            iso_timestamp: format!("{date}T10:00:00+07:00"),
            unix_seconds: 0,
            tz_offset_no_colon: "+0700".into(),
            message: format!("chore: log ({date})"),
        })
        .collect();
    PreviewResponse {
        total_commits: commits.len(),
        exceeds_safe_threshold: false,
        threshold: 500,
        commits,
    }
}

/// The reply to the batch `app` has sent off, with every commit of it made.
fn created(app: &App) -> ExecuteResponse {
    let commit_count = app.executing_counts.values().sum();
    let mut status = repository(&storage_dir()).status;
    let before = app.repo_status.as_ref().map_or(0, |status| status.total_commit_count);
    status.ahead_count = before + commit_count;
    status.total_commit_count = before + commit_count;
    ExecuteResponse {
        batch: BatchRecord {
            id: format!("batch-{}", status.total_commit_count),
            repo_path: status.repo_path.clone(),
            branch_name: "main".into(),
            before_head_sha: Some("aaa".into()),
            after_head_sha: "bbb".into(),
            commit_count,
            created_at: "2026-01-10T10:00:00Z".into(),
            first_date: "2026-01-10".into(),
            last_date: "2026-01-10".into(),
        },
        status,
    }
}

/// Where the bench's app thinks its files are. Nothing is ever written there.
fn storage_dir() -> PathBuf {
    std::env::temp_dir().join(format!("git-canvas-motion-bench-{}", std::process::id()))
}

fn storage_paths(dir: &Path) -> StoragePaths {
    StoragePaths {
        config_file: dir.join(".tool-config.json"),
        history_file: dir.join(".tool-history.json"),
        default_repo_path: dir.join("repo"),
    }
}

/// In place of `gh`: it starts nothing.
struct NoGh;

impl GhRunner for NoGh {
    fn run<'a>(
        &'a self,
        _: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
        Box::pin(async {
            Err(GhRunError {
                message: NO_GH.into(),
                not_found: false,
                status: None,
                kind: GhFailure::Other,
            })
        })
    }
}

fn services(dir: &Path) -> Result<Arc<AppServices>, String> {
    Ok(Arc::new(AppServices {
        storage: StorageService::new(storage_paths(dir), dir.join("app"), Vec::new()),
        gh: GhService::with_runner(Arc::new(NoGh)),
        http_client: build_http_client()?,
        repo_mutex: Arc::new(tokio::sync::Mutex::new(())),
    }))
}

#[derive(Debug, Clone)]
enum Message {
    /// What the app's view and subscription publish.
    App(Box<app::Message>),
    Act(Act),
    /// The bench is over; this is its file.
    Benched(String),
}

impl Message {
    fn of_app(message: app::Message) -> Self {
        Message::App(Box::new(message))
    }
}

/// What the driver keeps between frames.
struct Drive {
    bench: Bench<Phase>,
    software: bool,
    /// The acts of the phase on, and how many of them are done.
    acts: Vec<(f32, Act)>,
    done: usize,
    drew_ms: Cell<f32>,
    /// What the frame before left on screen, as far as the app tells.
    scene: String,
    /// What the view asked for in the frame before.
    asked: RedrawRequest,
}

struct MotionBench {
    app: App,
    drive: RefCell<Drive>,
    file: PathBuf,
    software: bool,
}

impl MotionBench {
    /// A booted app with an account and a ready repository. What it asks to run at its start,
    /// and ever after, is dropped.
    fn new(services: Arc<AppServices>, file: PathBuf, software: bool) -> Self {
        let (mut app, _) = App::boot(services);
        let today = app.today;
        for message in [
            app::Message::RepoConfigLoaded(Ok(repository(&storage_dir()))),
            app::Message::AccountStatusLoaded(explore::bench::account()),
            app::Message::SyncCompleted(Ok(chart(today.year()))),
        ] {
            let _ = app.update(message);
        }
        // After the account, which empties a map that was another's.
        app.explore = explore::bench::sample_explore_closed();
        let drive = Drive {
            bench: Bench::default(),
            software,
            acts: acts(Phase::default(), today),
            done: 0,
            drew_ms: Cell::new(0.0),
            scene: String::new(),
            asked: RedrawRequest::Wait,
        };
        Self { app, drive: RefCell::new(drive), file, software }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::App(message) => self.tell(*message),
            Message::Act(Act::Say(message)) => self.tell(*message),
            Message::Act(Act::Paint(date, origin)) => {
                // As a pointer on the heatmap would leave it: the square flies from there.
                let at = Point::new(self.app.window_size.width / 2.0, 150.0);
                motion::note_action(at);
                motion::note_place(Place::PaintedCell, Rectangle::new(at, Size::new(11.0, 11.0)));
                self.tell(app::Message::HeatmapPaint(date, origin));
            }
            Message::Act(Act::Draft(dates)) => {
                for date in dates {
                    self.tell(app::Message::HeatmapPaint(date, PaintOrigin::Keyboard));
                }
            }
            Message::Act(Act::DryRun) => {
                let preview = dry_run(&self.app);
                self.tell(app::Message::PreviewCompleted(Ok(preview)));
            }
            Message::Act(Act::Created) => {
                let created = created(&self.app);
                self.tell(app::Message::ExecuteCommitsCompleted(Ok(created)));
            }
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

    /// The app takes `message`; whatever it would then run is left out.
    fn tell(&mut self, message: app::Message) {
        // The person at the PC is no part of the script, and neither is their browser. The app
        // hears their press or key beside the view; the ticks' own end is not this message.
        let person = matches!(
            message,
            app::Message::CancelAllHolds
                | app::Message::EscapePressed
                | app::Message::EndCommitTicks
                | app::Message::OpenExternalUrl(_)
        );
        if !person {
            let _ = self.app.update(message);
        }
    }

    fn view(&self) -> Element<'_, Message> {
        Element::new(Driver {
            view: self.app.view().map(Message::of_app),
            app: &self.app,
            drive: &self.drive,
            backend: if self.software { "tiny-skia" } else { "wgpu" },
        })
    }

    fn subscription(&self) -> Subscription<Message> {
        self.app.subscription().map(Message::of_app)
    }
}

/// What `phase` drives, as it is now.
fn probe(app: &App, phase: Phase) -> Option<f32> {
    match phase {
        Phase::Explore => Some(app.anim.explore_stage()),
        Phase::Steps => Some(app.session.selected_step_id.index() as f32),
        Phase::Paint | Phase::Clear => Some(app.draft_counts.len() as f32),
        // Where the CPU draws there are no ticks, and a reply takes step 4 on to step 5.
        Phase::Commits if app.software_gpu => Some(app.session.selected_step_id.index() as f32),
        // How much of the first row's tick is drawn.
        Phase::Commits => Some(app.commit_ticks.as_ref().map_or(0.0, |ticks| ticks.row(0))),
        Phase::Drawer => Some(app.anim.drawer.value()),
        Phase::Modal => Some(app.anim.modal.value()),
        Phase::Settle | Phase::Fill | Phase::Rest | Phase::Done => None,
    }
}

/// What a frame of the app can show otherwise than the one before.
fn scene(app: &App) -> String {
    // The tick of a row, and of one further down that starts later.
    let ticks = app.commit_ticks.as_ref().map(|ticks| (ticks.row(0), ticks.row(12)));
    format!(
        "{} {} {:?} {} {} {} {} {:?} {} {ticks:?} {:?}",
        app.explore.is_open(),
        app.anim.explore_stage(),
        app.session.selected_step_id,
        app.draft_counts.len(),
        app.anim.drawer.value(),
        app.anim.modal.value(),
        app.anim.draft.value,
        app.anim.stage,
        app.flights.is_empty(),
        app.handover.light(),
    )
}

/// The app's view with the script played on it. The real mouse and keys do not reach the view.
struct Driver<'a> {
    view: Element<'a, Message, Theme, Renderer>,
    app: &'a App,
    drive: &'a RefCell<Drive>,
    backend: &'static str,
}

/// What an event is handed on with.
struct Onward<'a, 'b> {
    tree: &'a mut Tree,
    layout: Layout<'a>,
    renderer: &'a Renderer,
    clipboard: &'a mut dyn Clipboard,
    shell: &'a mut Shell<'b, Message>,
    viewport: &'a Rectangle,
}

impl Driver<'_> {
    /// Hands an event to the view and passes on what it published. What it asks of the frames
    /// is returned instead: the driver sets the pace.
    fn forward(&mut self, on: &mut Onward<'_, '_>, event: &Event) -> RedrawRequest {
        let mut messages = Vec::new();
        let mut own = Shell::new(&mut messages);
        self.view.as_widget_mut().update(
            &mut on.tree.children[0],
            event,
            on.layout,
            mouse::Cursor::Unavailable,
            on.renderer,
            on.clipboard,
            &mut own,
            on.viewport,
        );
        let asks = own.redraw_request();
        let (layout, widgets) = (own.is_layout_invalid(), own.are_widgets_invalid());
        if layout {
            on.shell.invalidate_layout();
        }
        if widgets {
            on.shell.invalidate_widgets();
        }
        for message in messages {
            on.shell.publish(message);
        }
        asks
    }

    fn frame(&mut self, on: &mut Onward<'_, '_>, event: &Event, now: Instant) {
        let size = on.layout.bounds().size();
        let mut drive = self.drive.borrow_mut();
        let drew = drive.drew_ms.get();
        // `None` when iced hands the same frame out again after a message.
        let step = drive.bench.frame(now, drew);
        if let Some(step) = step {
            // The system may give another size than the one asked for.
            if size != self.app.window_size {
                on.shell.publish(Message::of_app(app::Message::WindowResized(size)));
            }
            if step.left.is_some() {
                // A frame that came late must not lose an act of the phase it ran past.
                for (_, act) in drive.acts.iter().skip(drive.done) {
                    on.shell.publish(Message::Act(act.clone()));
                }
                drive.acts = acts(step.phase, self.app.today);
                drive.done = 0;
            }
            if step.phase == Phase::Done {
                if step.left.is_some() {
                    let run = Run {
                        backend: self.backend,
                        width: on.viewport.width,
                        height: on.viewport.height,
                    };
                    on.shell.publish(Message::Benched(csv(&run, &drive.bench.rows())));
                }
                return;
            }
            while let Some((at, act)) = drive.acts.get(drive.done) {
                if *at > step.t {
                    break;
                }
                on.shell.publish(Message::Act(act.clone()));
                drive.done += 1;
            }
        }
        let (software, phase, ends) = (drive.software, drive.bench.phase, drive.bench.ends());
        drop(drive);
        let asks = self.forward(on, event);
        if let Some(step) = step {
            let mut drive = self.drive.borrow_mut();
            drive.bench.note(probe(self.app, step.phase));
            // A frame the view had asked for shows something, also when the app does not tell
            // of it: a spring in a widget's own tree, or the bar of a hold.
            let asked_for = match std::mem::replace(&mut drive.asked, asks) {
                RedrawRequest::NextFrame => true,
                RedrawRequest::At(at) => at <= now,
                RedrawRequest::Wait => false,
            };
            let scene = scene(self.app);
            if drive.scene != scene || asked_for {
                drive.scene = scene;
                drive.bench.changed();
            }
            let wanted = asks != RedrawRequest::Wait || self.app.needs_animation_frames();
            if step.phase == Phase::Rest && step.t >= REST_GRACE_SECS && wanted {
                drive.bench.rest_requests += 1;
            }
        }
        if let Some(ends) = ends {
            on.shell.request_redraw_at(match phase {
                Phase::Rest => rest_pace(software, asks, now, ends),
                _ => pace(software, phase, now, ends),
            });
        }
    }
}

impl Widget<Message, Theme, Renderer> for Driver<'_> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.view)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.view));
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let view = self.view.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(view.size(), vec![view])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let Some(layout) = layout.children().next() else { return };
        let mut on = Onward { tree, layout, renderer, clipboard, shell, viewport };
        match event {
            // The person's own pointer and keys are not part of the script.
            Event::Mouse(_) | Event::Keyboard(_) | Event::Touch(_) => {}
            Event::Window(window::Event::Focused) => self.drive.borrow_mut().bench.focus(true),
            Event::Window(window::Event::Unfocused) => self.drive.borrow_mut().bench.focus(false),
            Event::Window(window::Event::RedrawRequested(now)) => self.frame(&mut on, event, *now),
            _ => {
                let asks = self.forward(&mut on, event);
                on.shell.request_redraw_at(asks);
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(layout) = layout.children().next() else { return };
        let from = Instant::now();
        self.view.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            mouse::Cursor::Unavailable,
            viewport,
        );
        self.drive.borrow().drew_ms.set(from.elapsed().as_secs_f32() * 1000.0);
    }
}

/// `None` when the command line does not ask for the motion bench.
pub fn parse(args: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    Args::parse_for("--motion-bench", args)
}

/// Runs the bench window until its script is over.
pub fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    explore::bench::prepare(&args)?;
    let services = services(&storage_dir())?;
    let size = Size::new(args.size.0.into(), args.size.1.into());
    let builder = theme::BUNDLED_FONTS.into_iter().fold(
        iced::application(
            move || {
                let bench =
                    MotionBench::new(Arc::clone(&services), args.file.clone(), args.software);
                // Asked for once: rows measured without the focus say so.
                let focus = window::latest().and_then(window::gain_focus);
                (bench, focus)
            },
            MotionBench::update,
            MotionBench::view,
        )
        .title("Motion bench")
        .theme(|_: &MotionBench| theme::dark_theme())
        .default_font(theme::UI_FONT),
        |app, bytes| app.font(bytes),
    );
    builder
        .executor::<crate::SingleWorkerTokioExecutor>()
        .subscription(MotionBench::subscription)
        .window(window::Settings { size, icon: crate::load_window_icon(), ..Default::default() })
        .run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;
    use std::time::Duration;

    use super::*;
    use crate::commit_ticks::CommitTicks;
    use crate::explore::bench::script::{script, HEADER};
    use crate::widgets::test_rig::Rig;

    #[test]
    fn the_script_visits_every_phase_in_order_and_stays_under_a_minute() {
        use Phase::*;
        let mut seen: Vec<Phase> = Vec::new();
        for tick in 0..7000 {
            let phase: Phase = script(tick as f32 * 0.01);
            if seen.last() != Some(&phase) {
                seen.push(phase);
            }
        }
        assert_eq!(
            seen,
            [Settle, Explore, Steps, Fill, Paint, Clear, Commits, Drawer, Modal, Rest, Done]
        );
        // The window is closed by force at 60 s, and needs some of them to open.
        let total = Phase::DONE.start();
        assert!((30.0..50.0).contains(&total), "{total}");
        // Every act falls inside its phase, in order.
        for &(phase, secs) in Phase::SCRIPT {
            let at: Vec<f32> = acts(phase, today()).iter().map(|(at, _)| *at).collect();
            assert!(at.windows(2).all(|pair| pair[0] <= pair[1]), "{phase:?}: {at:?}");
            assert!(at.iter().all(|at| (0.0..secs).contains(at)), "{phase:?}: {at:?}");
        }
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 6, 15).expect("a date")
    }

    #[test]
    fn the_flag_is_its_own() {
        let parse = |line: &str| parse(line.split_whitespace().map(String::from));
        assert_eq!(parse(""), Ok(None));
        assert_eq!(parse("--explore-bench a.csv"), Ok(None));
        let args = parse("--motion-bench a.csv --software --size 1120x720").expect("good");
        let args = args.expect("asked for");
        assert_eq!((args.file.to_str(), args.size, args.software), (Some("a.csv"), (1120, 720), true));
        assert!(parse("--motion-bench").is_err());
    }

    #[test]
    fn the_bench_never_touches_the_owners_folders() {
        let dir = storage_dir();
        let paths = storage_paths(&dir);
        let owners = [
            crate::resolve_app_storage_dir(),
            crate::resolve_default_repo_path(),
            dirs::data_dir().expect("data"),
            dirs::document_dir().expect("documents"),
        ];
        assert!(dir.starts_with(std::env::temp_dir()));
        for path in [&paths.config_file, &paths.history_file, &paths.default_repo_path] {
            assert!(path.starts_with(&dir), "{path:?}");
            for owner in &owners {
                assert!(!path.starts_with(owner), "{path:?} is inside {owner:?}");
            }
        }
        // And no `gh` is ever started.
        let services = services(&dir).expect("services");
        let runtime = tokio::runtime::Builder::new_current_thread().build().expect("runtime");
        let account = runtime.block_on(services.gh.get_account_status(true));
        assert!(account.error.as_deref().is_some_and(|error| error.contains(NO_GH)), "{account:?}");
    }

    /// What one frame of the played script left.
    #[derive(Debug, Clone, Copy)]
    struct Seen {
        phase: Phase,
        exploring: bool,
        step: StepId,
        drafted: usize,
        drawer: f32,
        modal: f32,
        nodes: usize,
        ticking: bool,
    }

    struct Played {
        seen: Vec<Seen>,
        csv: String,
        rest_requests: usize,
    }

    /// The run with the glass's renderer, played once for all the tests.
    fn played() -> &'static Played {
        static PLAYED: OnceLock<Played> = OnceLock::new();
        PLAYED.get_or_init(|| play(false))
    }

    /// The whole script, a frame every 25 ms; with `software_only` the app is told that the CPU
    /// draws, as it finds for itself under `--software`.
    fn play(software_only: bool) -> Played {
        let services = services(&storage_dir()).expect("services");
        let mut bench = MotionBench::new(services, "unused.csv".into(), true);
        if software_only {
            bench.tell(app::Message::AdaptersProbed { software_only });
        }
        let mut rig = Rig::new(1360.0, 860.0);
        // The app keeps the time of day for itself, so the frames do too.
        let start = Instant::now();
        rig.send(bench.view(), &[Event::Window(window::Event::Focused)]);
        let mut seen = Vec::new();
        let frames = (Phase::DONE.start() / 0.025) as u64 + 40;
        for frame in 0..frames {
            let now = start + Duration::from_millis(frame * 25);
            if bench.app.needs_animation_frames() || bench.app.needs_toast_expiry_ticks() {
                let tick = app::Message::AnimationTick(now);
                let _ = bench.update(Message::of_app(tick));
            }
            let redraw = Event::Window(window::Event::RedrawRequested(now));
            let (messages, _) = rig.send(bench.view(), &[redraw]);
            for message in messages {
                if let Message::Benched(csv) = message {
                    let rest_requests = bench.drive.borrow().bench.rest_requests;
                    return Played { seen, csv, rest_requests };
                }
                let _ = bench.update(message);
            }
            let app = &bench.app;
            seen.push(Seen {
                phase: bench.drive.borrow().bench.phase,
                exploring: app.explore.is_open(),
                step: app.session.selected_step_id,
                drafted: app.draft_counts.len(),
                drawer: app.anim.drawer.value(),
                modal: app.anim.modal.value(),
                nodes: app.explore.node_count(),
                ticking: app.commit_ticks.as_ref().is_some_and(|ticks| !ticks.is_over()),
            });
        }
        panic!("the script never ended");
    }

    /// No ticks run where the CPU draws: what the commit replies change there is the step.
    #[test]
    fn a_good_run_on_the_software_renderer_is_not_marked() {
        let played = play(true);
        assert!(!played.csv.contains('!'), "{}", played.csv);
        assert_eq!(played.rest_requests, 0);
    }

    fn of(phase: Phase) -> Vec<Seen> {
        let seen: Vec<Seen> =
            played().seen.iter().copied().filter(|seen| seen.phase == phase).collect();
        assert!(!seen.is_empty(), "{phase:?} never ran");
        seen
    }

    /// How often `what` turns from false to true.
    fn times(seen: &[Seen], what: impl Fn(&Seen) -> bool) -> usize {
        seen.windows(2).filter(|pair| !what(&pair[0]) && what(&pair[1])).count()
    }

    #[test]
    fn explore_is_entered_and_left_five_times_with_its_map_whole() {
        let seen = of(Phase::Explore);
        assert_eq!(times(&seen, |seen| seen.exploring), 5);
        assert_eq!(times(&seen, |seen| !seen.exploring), 5);
        assert!(seen.iter().all(|seen| seen.nodes == 600), "{}", seen[0].nodes);
    }

    #[test]
    fn every_step_is_visited_forth_and_back() {
        let mut steps: Vec<StepId> = of(Phase::Steps).iter().map(|seen| seen.step).collect();
        steps.dedup();
        use StepId::*;
        assert_eq!(steps, [Paint, Sync, Repo, Paint, Commits, Push, Commits, Paint, Repo, Sync]);
    }

    #[test]
    fn painting_adds_to_a_long_list_and_clearing_empties_it() {
        let paint = of(Phase::Paint);
        let (first, last) = (paint[0].drafted, paint[paint.len() - 1].drafted);
        assert!(first >= 320 && last >= 365 && last - first >= 35, "{first} to {last}");
        assert!(paint.iter().all(|seen| seen.step == StepId::Paint && !seen.exploring));
        let clear = of(Phase::Clear);
        assert!(clear[0].drafted >= 300 && clear[clear.len() - 1].drafted == 0);
    }

    #[test]
    fn the_drawer_and_the_modal_open_and_close_five_times() {
        assert_eq!(times(&of(Phase::Drawer), |seen| seen.drawer > 0.9), 5);
        assert_eq!(times(&of(Phase::Drawer), |seen| seen.drawer < 0.1), 5);
        assert_eq!(times(&of(Phase::Modal), |seen| seen.modal > 0.9), 5);
        assert_eq!(times(&of(Phase::Modal), |seen| seen.modal < 0.1), 5);
    }

    /// A click or a key in the window ends the ticks in the app. The ticks end themselves on the
    /// app's `AnimationTick`, not with this message.
    #[test]
    fn the_persons_touch_does_not_end_the_benchs_ticks() {
        let services = services(&storage_dir()).expect("services");
        let mut bench = MotionBench::new(services, "unused.csv".into(), true);
        bench.app.commit_ticks = Some(CommitTicks::new(dry_run(&bench.app)));
        bench.tell(app::Message::EndCommitTicks);
        assert!(bench.app.commit_ticks.as_ref().is_some_and(|ticks| !ticks.is_over()));
    }

    /// A view that leaves the scene as it is and asks for frames: a spring in a widget's own
    /// tree, or the bar of a hold.
    struct Asking(bool);

    impl Widget<Message, Theme, Renderer> for Asking {
        fn size(&self) -> Size<Length> {
            Size::new(Length::Fill, Length::Fill)
        }

        fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
            layout::Node::new(limits.max())
        }

        fn update(
            &mut self,
            _: &mut Tree,
            _: &Event,
            _: Layout<'_>,
            _: mouse::Cursor,
            _: &Renderer,
            _: &mut dyn Clipboard,
            shell: &mut Shell<'_, Message>,
            _: &Rectangle,
        ) {
            if self.0 {
                shell.request_redraw();
            }
        }

        fn draw(
            &self,
            _: &Tree,
            _: &mut Renderer,
            _: &Theme,
            _: &renderer::Style,
            _: Layout<'_>,
            _: mouse::Cursor,
            _: &Rectangle,
        ) {
        }
    }

    #[test]
    fn a_frame_the_view_asked_for_counts_as_changed() {
        let counted = |asks: bool| {
            let services = services(&storage_dir()).expect("services");
            let bench = MotionBench::new(services, "unused.csv".into(), true);
            let mut rig = Rig::new(1360.0, 860.0);
            let start = Instant::now();
            // Into the first measured phase, with nothing of the app moving: what the script
            // publishes is dropped.
            for ms in [0, 2100, 2125, 2150, 2175] {
                let view = Element::new(Driver {
                    view: Element::new(Asking(asks)),
                    app: &bench.app,
                    drive: &bench.drive,
                    backend: "tiny-skia",
                });
                let now = start + Duration::from_millis(ms);
                rig.send(view, &[Event::Window(window::Event::RedrawRequested(now))]);
            }
            let rows = bench.drive.borrow().bench.rows();
            rows[0].stats.changed
        };
        assert_eq!(counted(false), 0);
        assert_eq!(counted(true), 3);
    }

    #[test]
    fn three_commit_replies_are_ticked_before_step_5() {
        let seen = of(Phase::Commits);
        assert_eq!(times(&seen, |seen| seen.ticking), 3);
        // Each batch goes on to the push, and takes its days out of the draft.
        assert_eq!(times(&seen, |seen| seen.step == StepId::Push), 3);
        assert!(seen.iter().all(|seen| !seen.exploring));
        assert_eq!(seen[seen.len() - 1].drafted, 0);
    }

    #[test]
    fn at_rest_nothing_asks_for_a_frame_and_the_file_has_every_row() {
        let played = played();
        assert_eq!(played.rest_requests, 0);
        let lines: Vec<&str> = played.csv.lines().collect();
        assert_eq!(lines[0], HEADER);
        let names: Vec<&str> =
            lines[1..].iter().map(|line| line.split(',').next().expect("a name")).collect();
        assert_eq!(
            names,
            ["explore", "steps", "paint", "clear", "commits", "drawer", "modal", "rest"],
            "{}",
            played.csv
        );
        for line in &lines[1..8] {
            let cells: Vec<&str> = line.split(',').collect();
            assert_eq!(cells[1..4], ["tiny-skia", "1360", "860"], "{line}");
            assert!(cells[4].parse::<usize>().expect("frames") > 50, "{line}");
        }
        assert!(lines[8].starts_with("rest,tiny-skia,1360,860,0,"), "{}", lines[8]);
    }
}
