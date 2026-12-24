//! The update of the installed app: what is offered, how far it got, and whether the card is up.
//! `update_host` does what touches the machine. The card itself is drawn elsewhere.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::NaiveDate;
use git_canvas_core::calendar::YearOption;
use git_canvas_core::tf;
use git_canvas_core::update::{
    Offer, SavedDraft, UpdateClient, UpdateError, UpdateNote, VerifiedSetup, Version, RELEASES_PAGE,
};
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, Stream};
use iced::{task, Task};

use crate::update_host::{self, Host};

/// Percentages on their way to the screen; what finds no room is dropped.
const PERCENT_BUFFER: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Quiet,
    Found,
    Downloading { percent: u8 },
    /// Downloaded and verified while the repository was busy; "Install" starts it.
    Ready,
    Failed(UpdateError),
}

#[derive(Debug, Clone)]
pub enum Message {
    Checked(Result<Option<Offer>, UpdateError>),
    // Task 4 draws the card and the sidebar entry that send these.
    #[cfg_attr(not(test), allow(dead_code))]
    Open,
    #[cfg_attr(not(test), allow(dead_code))]
    Later,
    #[cfg_attr(not(test), allow(dead_code))]
    Start,
    Percent(u8),
    Downloaded(Result<VerifiedSetup, UpdateError>),
    #[cfg_attr(not(test), allow(dead_code))]
    Cancel,
    #[cfg_attr(not(test), allow(dead_code))]
    Install,
    #[cfg_attr(not(test), allow(dead_code))]
    OpenPage,
}

impl Message {
    /// The rest are answers that arrive on their own.
    pub fn is_from_the_person(&self) -> bool {
        !matches!(self, Self::Checked(_) | Self::Percent(_) | Self::Downloaded(_))
    }
}

/// What the app has to do for an update message.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    OpenUrl(&'static str),
}

/// What an update message needs to know about the app, as it is right now.
pub struct Context<'a> {
    pub storage_dir: &'a Path,
    /// A repository operation runs, so the app must not close.
    pub busy: bool,
    pub today: NaiveDate,
    /// The viewed year and the painted days, which are handed over to the next version.
    pub year: YearOption,
    pub draft: &'a BTreeMap<String, u32>,
}

pub struct Updates {
    /// `None` in the builds that send no request.
    host: Option<Host>,
    running: Version,
    phase: Phase,
    offer: Option<Offer>,
    card_open: bool,
    /// The day the card last opened by itself, and for which version.
    shown: Option<(Version, NaiveDate)>,
    /// The start of this run saw painted days or a version in the note.
    note_was_read: bool,
    /// This version was installed by an update, which is still to be said.
    updated: bool,
    /// The check of this run was made.
    started: bool,
    /// A check is on its way.
    checking: bool,
    /// "Start" was pressed with no offer: the answer of the check starts the download.
    wanted: bool,
    /// Ends the download when dropped.
    download: Option<task::Handle>,
    setup: Option<VerifiedSetup>,
    /// The installer is started and the app is closing.
    leaving: bool,
}

impl Updates {
    /// Never sends a request.
    pub fn off() -> Self {
        Self {
            host: None,
            running: update_host::running_version(),
            phase: Phase::Quiet,
            offer: None,
            card_open: false,
            shown: None,
            note_was_read: false,
            updated: false,
            started: false,
            checking: false,
            wanted: false,
            download: None,
            setup: None,
            leaving: false,
        }
    }

    /// `note` is what the last run left.
    pub fn new(host: Host, running: Version, note: &UpdateNote) -> Self {
        let failed = note.installing.is_some_and(|version| version > running);
        Self {
            host: Some(host),
            running,
            phase: if failed { Phase::Failed(UpdateError::NotInstalled) } else { Phase::Quiet },
            card_open: failed,
            shown: note.shown,
            note_was_read: note.draft.is_some() || note.installing.is_some(),
            updated: note.installing == Some(running),
            ..Self::off()
        }
    }

    // The card of Task 4 reads these four.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn running(&self) -> Version {
        self.running
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn offered(&self) -> Option<&Offer> {
        self.offer.as_ref()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn card_open(&self) -> bool {
        self.card_open
    }

    pub fn is_leaving(&self) -> bool {
        self.leaving
    }

    /// Called once the app is on screen. The first time: what to say about the last update, and
    /// the one check of this run.
    pub fn app_shown(&mut self) -> Option<(Option<String>, Task<Message>)> {
        if self.host.is_none() || self.started {
            return None;
        }
        self.started = true;
        let version = self.running;
        let words = std::mem::take(&mut self.updated)
            .then(|| tf!("Đã cập nhật lên {version}", "Updated to {version}"));
        Some((words, self.check()))
    }

    pub fn update(
        &mut self,
        message: Message,
        context: Context<'_>,
    ) -> (Task<Message>, Option<Effect>) {
        if self.host.is_none() || self.leaving {
            return (Task::none(), None);
        }
        let task = match message {
            Message::Checked(answer) => self.checked(answer, &context),
            Message::Open => {
                self.card_open = self.phase != Phase::Quiet;
                Task::none()
            }
            Message::Later => {
                self.card_open = false;
                Task::none()
            }
            Message::Start => self.start(),
            Message::Percent(heard) => {
                if let Phase::Downloading { percent } = &mut self.phase {
                    *percent = heard;
                }
                Task::none()
            }
            Message::Downloaded(result) => self.downloaded(result, &context),
            Message::Cancel => {
                self.cancel();
                Task::none()
            }
            Message::Install if self.phase == Phase::Ready => self.install(&context),
            Message::Install => Task::none(),
            Message::OpenPage => return (Task::none(), Some(Effect::OpenUrl(RELEASES_PAGE))),
        };
        (task, None)
    }

    /// Asks for the newest release, unless that is being done.
    fn check(&mut self) -> Task<Message> {
        let Some(host) = &self.host else { return Task::none() };
        if self.checking {
            return Task::none();
        }
        self.checking = true;
        let (client, running) = (host.client.clone(), self.running);
        Task::perform(async move { client.find(running).await }, Message::Checked)
    }

    /// A failed check is silent, unless "Start" asked for it.
    fn checked(
        &mut self,
        answer: Result<Option<Offer>, UpdateError>,
        context: &Context<'_>,
    ) -> Task<Message> {
        self.checking = false;
        let wanted = std::mem::take(&mut self.wanted);
        match answer {
            Ok(Some(offer)) => {
                self.offer = Some(offer.clone());
                if wanted {
                    return self.fetch(offer);
                }
                // During a failure the offer is only kept, for "Try again".
                if self.phase == Phase::Quiet {
                    self.phase = Phase::Found;
                    self.open_once_a_day(offer.version, context);
                }
            }
            Ok(None) if wanted => {
                self.phase = Phase::Quiet;
                self.card_open = false;
            }
            Err(error) if wanted => self.fail(error),
            Ok(None) | Err(_) => {}
        }
        Task::none()
    }

    fn open_once_a_day(&mut self, version: Version, context: &Context<'_>) {
        let now = (version, context.today);
        if self.shown != Some(now) {
            self.card_open = true;
            self.shown = Some(now);
            update_host::remember_shown(context.storage_dir, now);
        }
    }

    /// "Cập nhật" and "Thử lại". After a failed installation no offer is known yet.
    fn start(&mut self) -> Task<Message> {
        if !matches!(self.phase, Phase::Found | Phase::Failed(_)) {
            return Task::none();
        }
        if let Some(offer) = self.offer.clone() {
            return self.fetch(offer);
        }
        self.wanted = true;
        self.phase = Phase::Downloading { percent: 0 };
        self.check()
    }

    fn fetch(&mut self, offer: Offer) -> Task<Message> {
        let Some(host) = &self.host else { return Task::none() };
        let client = host.client.clone();
        self.phase = Phase::Downloading { percent: 0 };
        self.card_open = true;
        let (task, handle) = Task::run(download(client, offer), |message| message).abortable();
        self.download = Some(handle.abort_on_drop());
        task
    }

    fn downloaded(
        &mut self,
        result: Result<VerifiedSetup, UpdateError>,
        context: &Context<'_>,
    ) -> Task<Message> {
        // A cancelled download is not heard.
        if self.download.take().is_none() {
            return Task::none();
        }
        match result {
            Ok(setup) => {
                self.setup = Some(setup);
                self.install(context)
            }
            Err(error) => {
                self.fail(error);
                Task::none()
            }
        }
    }

    fn cancel(&mut self) {
        if !matches!(self.phase, Phase::Downloading { .. }) {
            return;
        }
        self.download = None;
        self.wanted = false;
        if self.offer.is_some() {
            self.phase = Phase::Found;
        } else {
            self.phase = Phase::Quiet;
            self.card_open = false;
        }
    }

    /// Hands over to the installer and asks the app to close, all in one message, so that no
    /// repository operation can begin in between.
    fn install(&mut self, context: &Context<'_>) -> Task<Message> {
        if context.busy {
            self.phase = Phase::Ready;
            self.card_open = true;
            return Task::none();
        }
        let (Some(host), Some(setup)) = (&self.host, &self.setup) else {
            return Task::none();
        };
        let draft = (!context.draft.is_empty())
            .then(|| SavedDraft { year: context.year, counts: context.draft.clone() });
        let handed = update_host::hand_over(
            host,
            context.storage_dir,
            setup,
            draft,
            self.shown,
            self.note_was_read,
        );
        match handed {
            Ok(()) => {
                self.leaving = true;
                iced::exit()
            }
            Err(error) => {
                self.fail(error);
                Task::none()
            }
        }
    }

    fn fail(&mut self, error: UpdateError) {
        self.phase = Phase::Failed(error);
        self.card_open = true;
        self.setup = None;
    }
}

/// The percentages of a download and then its result.
fn download(client: UpdateClient, offer: Offer) -> impl Stream<Item = Message> {
    iced::stream::channel(PERCENT_BUFFER, async move |sender| {
        report_download(client, offer, sender).await
    })
}

async fn report_download(client: UpdateClient, offer: Offer, mut sender: mpsc::Sender<Message>) {
    let mut percents = sender.clone();
    let result = client
        .download(&offer, move |percent| {
            // Lost when there is no room: the next one says more.
            let _ = percents.try_send(Message::Percent(percent));
        })
        .await;
    // The result must arrive, and after the percentages: it waits for room.
    let _ = sender.send(Message::Downloaded(result)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use chrono::{Datelike, NaiveDate};
    use git_canvas_core::calendar::YearOption;
    use git_canvas_core::gh_cli::GhService;
    use git_canvas_core::github::build_http_client;
    use git_canvas_core::lang::{with_lang, Lang};
    use git_canvas_core::models::{ContributionsResponse, ContributionsSource};
    use git_canvas_core::services::{is_allowed_external_url, AppServices};
    use git_canvas_core::storage::{StoragePaths, StorageService};
    use git_canvas_core::update::{
        load_note, save_note, Notes, Offer, SavedDraft, UpdateClient, UpdateError, UpdateNote,
        Version, RELEASES_PAGE,
    };
    use git_canvas_core::workflow::ActivityKind;
    use iced::futures::StreamExt;
    use iced_runtime::Action;

    use crate::app::tests::gh_account;
    use crate::app::{App, Message as AppMessage};
    use crate::update_host::{is_installed_copy, running_version, Host};
    use crate::widgets::toast::ToastKind;

    const SETUP: &[u8] = include_bytes!("../../core/src/update/testdata/setup.bin");
    const SIGNATURE: &str = include_str!("../../core/src/update/testdata/setup.bin.minisig");
    const PUBLIC_KEY: &str = include_str!("../../core/src/update/testdata/test.pub");
    const SETUP_PATH: &str = "/files/v9.9.9/GitHub-Contribution-Filler-Setup-9.9.9.exe";
    const NOTE_FILE: &str = ".tool-update.json";
    const SETUP_FILE: &str = "update-setup.exe";
    /// Every wait of these tests ends by then.
    const PATIENCE: Duration = Duration::from_secs(10);

    fn version(text: &str) -> Version {
        Version::parse(text).expect(text)
    }

    fn offer(text: &str) -> Offer {
        Offer { version: version(text), notes: Notes::default(), size: SETUP.len() as u64 }
    }

    fn found() -> Message {
        Message::Checked(Ok(Some(offer("9.9.9"))))
    }

    fn day(text: &str) -> NaiveDate {
        text.parse().expect(text)
    }

    // ---- a server on this machine --------------------------------------------------

    type Seen = Arc<Mutex<Vec<String>>>;

    fn release_json() -> Vec<u8> {
        let asset = |name: &str| {
            format!(r#"{{"name":"{name}","state":"uploaded","size":{}}}"#, SETUP.len())
        };
        let name = "GitHub-Contribution-Filler-Setup-9.9.9.exe";
        format!(
            r#"{{"tag_name":"v9.9.9","body":"","assets":[{},{}]}}"#,
            asset(name),
            asset(&format!("{name}.minisig"))
        )
        .into_bytes()
    }

    fn request_path(stream: &mut TcpStream) -> String {
        stream.set_nonblocking(false).expect("blocking stream");
        stream.set_read_timeout(Some(Duration::from_secs(5))).expect("timeout");
        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];
        while !request.windows(4).any(|end| end == b"\r\n\r\n") && request.len() < 16 * 1024 {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => request.extend_from_slice(&buffer[..read]),
            }
        }
        let request = String::from_utf8_lossy(&request);
        request.split_whitespace().nth(1).unwrap_or_default().to_string()
    }

    fn head(length: usize) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")
    }

    /// The next connection, or `None` once `deadline` has passed.
    fn accept(listener: &TcpListener, deadline: Instant) -> Option<TcpStream> {
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => return Some(stream),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        None
    }

    fn listen() -> (TcpListener, String) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        (listener, url)
    }

    /// The release, its signature and `setup`, for at most 8 requests and 30 s.
    fn serve(setup: &'static [u8]) -> (String, Seen) {
        let (listener, url) = listen();
        let seen: Seen = Arc::default();
        let log = seen.clone();
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(30);
            for _ in 0..8 {
                let Some(mut stream) = accept(&listener, deadline) else { return };
                let path = request_path(&mut stream);
                log.lock().expect("seen").push(path.clone());
                let body = match path.as_str() {
                    "/feed" => release_json(),
                    SETUP_PATH => setup.to_vec(),
                    _ if path == format!("{SETUP_PATH}.minisig") => SIGNATURE.as_bytes().to_vec(),
                    _ => Vec::new(),
                };
                // The client may hang up early; that is part of some tests.
                let _ = stream.write_all(head(body.len()).as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (url, seen)
    }

    fn client(url: &str) -> UpdateClient {
        let key = PUBLIC_KEY.lines().nth(1).expect("key line").trim().to_string();
        UpdateClient::new(
            format!("{url}/feed"),
            format!("{url}/files"),
            vec![key],
            // Far longer than any test waits, so that the client gives nothing up by itself.
            Duration::from_secs(60),
            false,
        )
        .expect("client")
    }

    // ---- the app ---------------------------------------------------------------------

    type Started = Arc<Mutex<Vec<PathBuf>>>;

    /// A host whose installer only notes what it was asked to run, or refuses with `refusal`.
    fn host_that(url: &str, refusal: Option<&'static str>) -> (Host, Started) {
        let started: Started = Arc::default();
        let log = started.clone();
        let start = move |file: &Path| {
            log.lock().expect("started").push(file.to_path_buf());
            refusal.map_or(Ok(()), |words| Err(std::io::Error::other(words)))
        };
        (Host { client: client(url), start: Arc::new(start) }, started)
    }

    fn host(url: &str) -> (Host, Started) {
        host_that(url, None)
    }

    fn services_in(dir: &Path) -> Arc<AppServices> {
        let storage = StorageService::new(
            StoragePaths {
                config_file: dir.join(".tool-config.json"),
                history_file: dir.join(".tool-history.json"),
                default_repo_path: dir.join("repo"),
            },
            dir.join("app-root"),
            vec![dir.to_path_buf()],
        );
        Arc::new(AppServices {
            storage,
            gh: GhService::new(),
            http_client: build_http_client().expect("http client"),
            repo_mutex: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    /// Ends the start-up (no config, no `gh` login), which takes the boot screen down. The tasks
    /// are dropped: they would run `gh`.
    fn settle(app: &mut App) {
        let _ = app.update(AppMessage::RepoConfigLoaded(Err("io err".to_string())));
        let _ = app.update(AppMessage::AccountStatusLoaded(gh_account(None)));
    }

    fn booted(dir: &Path, host: Host) -> App {
        let (mut app, _) = App::boot_with(services_in(dir), Some(host));
        settle(&mut app);
        app
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("runtime")
    }

    fn actions<T>(task: Task<T>) -> Vec<Action<T>> {
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return Vec::new();
        };
        runtime().block_on(async {
            let mut all = Vec::new();
            while all.len() < 1000 {
                match tokio::time::timeout(PATIENCE, stream.next()).await.expect("the task ends") {
                    Some(action) => all.push(action),
                    None => break,
                }
            }
            all
        })
    }

    /// Runs an update task to its end and hands what it says back to the app. Only update messages
    /// are followed: others could open a browser or run `gh`. Returns how often exit was asked.
    fn drive(app: &mut App, task: Task<AppMessage>) -> usize {
        let mut exits = 0;
        let mut waiting = vec![task];
        for _ in 0..50 {
            let Some(task) = waiting.pop() else { return exits };
            for action in actions(task) {
                match action {
                    Action::Exit => exits += 1,
                    Action::Output(message @ AppMessage::Update(_)) => {
                        waiting.push(app.update(message));
                    }
                    _ => {}
                }
            }
        }
        panic!("the update never settled");
    }

    fn send(app: &mut App, message: Message) -> usize {
        let task = app.update(AppMessage::Update(message));
        drive(app, task)
    }

    /// Offers 9.9.9 and downloads it from the server of the host.
    fn download(app: &mut App) -> usize {
        send(app, found()) + send(app, Message::Start)
    }

    /// Downloaded while the repository was busy, which has ended since.
    fn ready(dir: &Path, host: Host) -> App {
        let mut app = booted(dir, host);
        app.session.activity_start(ActivityKind::Execute);
        assert_eq!(download(&mut app), 0);
        app.session.activity_end(ActivityKind::Execute, true);
        assert_eq!(app.updates.phase(), &Phase::Ready);
        app
    }

    /// Two painted days of last year, which the app shows.
    fn paint(app: &mut App) -> (YearOption, BTreeMap<String, u32>) {
        let year = app.today.year() - 1;
        app.year_option = YearOption::Specific(year);
        app.draft_counts =
            BTreeMap::from([(format!("{year}-03-02"), 3), (format!("{year}-07-09"), 50)]);
        app.rebuild_heatmap_grid_for_test();
        (app.year_option, app.draft_counts.clone())
    }

    fn toasts(app: &App) -> Vec<(ToastKind, String)> {
        app.toasts.items().iter().map(|toast| (toast.kind, toast.message.clone())).collect()
    }

    fn context<'a>(dir: &'a Path, draft: &'a BTreeMap<String, u32>) -> Context<'a> {
        Context {
            storage_dir: dir,
            busy: false,
            today: day("2026-12-24"),
            year: YearOption::Specific(2026),
            draft,
        }
    }

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    // ---- who asks, and when ----------------------------------------------------------

    #[test]
    fn portable_and_debug_builds_never_ask() {
        let dir = folder();
        let exe = dir.path().join("Installed App");
        std::fs::create_dir(&exe).expect("folder");
        assert!(is_installed_copy(&exe, Some(&exe)));
        if cfg!(windows) {
            let other_case = PathBuf::from(exe.to_string_lossy().to_uppercase());
            assert!(is_installed_copy(&exe, Some(&other_case)));
            let verbatim = PathBuf::from(format!(r"\\?\{}", exe.display()));
            assert!(is_installed_copy(&verbatim, Some(&exe)));
        }
        assert!(!is_installed_copy(&exe, Some(dir.path())));
        assert!(!is_installed_copy(&exe, None));
        // A test build is a debug build. Asked only there, so that no test reads the registry.
        if cfg!(debug_assertions) {
            assert!(crate::update_host::detect().is_none());
        }

        let setup = runtime()
            .block_on(client(&serve(SETUP).0).download(&offer("9.9.9"), |_| {}))
            .expect("verified");
        let mut off = Updates::off();
        assert!(off.app_shown().is_none());
        let none = BTreeMap::new();
        for message in [
            found(),
            Message::Checked(Err(UpdateError::Network)),
            Message::Open,
            Message::Later,
            Message::Start,
            Message::Percent(50),
            Message::Downloaded(Ok(setup)),
            Message::Cancel,
            Message::Install,
            Message::OpenPage,
        ] {
            let (task, effect) = off.update(message.clone(), context(dir.path(), &none));
            assert_eq!(task.units(), 0, "{message:?}");
            assert_eq!(effect, None, "{message:?}");
            assert_eq!(off.phase(), &Phase::Quiet, "{message:?}");
            assert!(!off.card_open() && off.offered().is_none(), "{message:?}");
        }
        assert!(!dir.path().join(NOTE_FILE).exists() && !dir.path().join(SETUP_FILE).exists());
    }

    #[test]
    fn the_check_waits_for_the_boot_screen_and_runs_once() {
        let dir = folder();
        let (url, seen) = serve(SETUP);
        let (mut app, _) = App::boot_with(services_in(dir.path()), Some(host(&url).0));
        let _ = app.update(AppMessage::RepoConfigLoaded(Err("io err".to_string())));
        assert!(!app.updates.started, "the boot screen is still up");
        let _ = app.update(AppMessage::AccountStatusLoaded(gh_account(None)));
        assert!(app.updates.started);
        assert!(app.updates.app_shown().is_none(), "once");

        let mut updates = Updates::new(host(&url).0, running_version(), &UpdateNote::default());
        assert_eq!(updates.running(), running_version());
        let (words, task) = updates.app_shown().expect("first time");
        assert_eq!(words, None);
        assert!(updates.app_shown().is_none());
        let said = actions(task);
        assert!(
            matches!(
                said.as_slice(),
                [Action::Output(Message::Checked(Ok(Some(offer))))] if offer.version == version("9.9.9")
            ),
            "{said:?}"
        );
        assert_eq!(*seen.lock().expect("seen"), ["/feed"]);
    }

    #[test]
    fn the_card_opens_by_itself_once_a_day_for_each_version() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let shown = |dir: &Path| load_note(dir).shown;

        let mut app = booted(dir.path(), host(&url).0);
        assert_eq!(shown(dir.path()), None);
        send(&mut app, found());
        assert_eq!(app.updates.phase(), &Phase::Found);
        assert!(app.updates.card_open());
        assert_eq!(shown(dir.path()), Some((version("9.9.9"), app.today)));

        let mut again = booted(dir.path(), host(&url).0);
        send(&mut again, found());
        assert_eq!(again.updates.phase(), &Phase::Found);
        assert!(!again.updates.card_open(), "already shown today");
        send(&mut again, Message::Open);
        assert!(again.updates.card_open());

        let mut newer = booted(dir.path(), host(&url).0);
        send(&mut newer, Message::Checked(Ok(Some(offer("9.9.10")))));
        assert!(newer.updates.card_open(), "another version");

        let yesterday = app.today.pred_opt().expect("yesterday");
        let note = UpdateNote { shown: Some((version("9.9.9"), yesterday)), ..Default::default() };
        save_note(dir.path(), &note).expect("save");
        let mut later = booted(dir.path(), host(&url).0);
        send(&mut later, found());
        assert!(later.updates.card_open(), "another day");
        assert_eq!(shown(dir.path()), Some((version("9.9.9"), later.today)));
    }

    #[test]
    fn later_keeps_the_offer() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = booted(dir.path(), host(&url).0);
        send(&mut app, found());
        send(&mut app, Message::Later);
        assert!(!app.updates.card_open());
        assert_eq!(app.updates.phase(), &Phase::Found);
        assert_eq!(app.updates.offered(), Some(&offer("9.9.9")));
        send(&mut app, Message::Open);
        assert!(app.updates.card_open());
    }

    #[test]
    fn cancel_goes_back_to_found() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let (host, started) = host(&url);
        let mut app = booted(dir.path(), host);
        send(&mut app, found());
        let download = app.update(AppMessage::Update(Message::Start));
        assert_eq!(app.updates.phase(), &Phase::Downloading { percent: 0 });
        send(&mut app, Message::Percent(40));
        assert_eq!(app.updates.phase(), &Phase::Downloading { percent: 40 });

        send(&mut app, Message::Cancel);
        assert_eq!(app.updates.phase(), &Phase::Found);
        assert!(app.updates.card_open());
        // What the cancelled download still had to say is not heard.
        assert_eq!(drive(&mut app, download), 0);
        send(&mut app, Message::Percent(90));
        send(&mut app, Message::Downloaded(Err(UpdateError::Network)));
        assert_eq!(app.updates.phase(), &Phase::Found);
        assert!(started.lock().expect("started").is_empty());
    }

    #[test]
    fn dropping_the_handle_ends_the_request() {
        let (listener, url) = listen();
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut signature = accept(&listener, deadline).expect("signature request");
            request_path(&mut signature);
            let _ = signature.write_all(head(SIGNATURE.len()).as_bytes());
            let _ = signature.write_all(SIGNATURE.as_bytes());
            drop(signature);
            let mut setup = accept(&listener, deadline).expect("setup request");
            request_path(&mut setup);
            let _ = setup.write_all(head(SETUP.len()).as_bytes());
            let _ = setup.write_all(&SETUP[..SETUP.len() / 2]);
            // Half the file is sent. The read ends when the client closes, or gives up after 5 s.
            let closed = match setup.read(&mut [0u8; 64]) {
                Ok(read) => read == 0,
                Err(e) => !matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ),
            };
            let _ = tell.send(closed);
        });

        let dir = folder();
        let none = BTreeMap::new();
        let mut updates = Updates::new(host(&url).0, running_version(), &UpdateNote::default());
        let _ = updates.update(found(), context(dir.path(), &none));
        let (task, _) = updates.update(Message::Start, context(dir.path(), &none));
        let mut stream = iced_runtime::task::into_stream(task).expect("a download");
        let runtime = runtime();
        runtime.block_on(async {
            let first = tokio::time::timeout(PATIENCE, stream.next()).await.expect("a percentage");
            assert!(matches!(first, Some(Action::Output(Message::Percent(_)))), "{first:?}");
        });

        let _ = updates.update(Message::Cancel, context(dir.path(), &none));
        // The iced runtime sees the stream end and drops it.
        runtime.block_on(async {
            let end = tokio::time::timeout(PATIENCE, stream.next()).await.expect("aborted");
            assert!(end.is_none(), "{end:?}");
        });
        drop(stream);
        assert!(told.recv_timeout(PATIENCE).expect("the server's answer"), "the request went on");
    }

    #[test]
    fn the_result_arrives_when_no_percentage_was_read() {
        let (url, seen) = serve(SETUP);
        let client = client(&url);
        runtime().block_on(async move {
            // No room at all, and the sender of the result has used its one slot already: the
            // result has to wait until it is read, and `try_send` would lose it.
            let (mut sender, mut receiver) = iced::futures::channel::mpsc::channel(0);
            sender.try_send(Message::Percent(0)).expect("the one slot");
            let download = tokio::spawn(report_download(client, offer("9.9.9"), sender));
            let deadline = Instant::now() + PATIENCE;
            while seen.lock().expect("seen").len() < 2 && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;

            let mut heard = Vec::new();
            while heard.len() < 200 {
                match tokio::time::timeout(PATIENCE, receiver.next()).await.expect("the channel") {
                    Some(message) => heard.push(message),
                    None => break,
                }
            }
            tokio::time::timeout(PATIENCE, download).await.expect("ends").expect("no panic");

            let last = heard.pop();
            assert!(matches!(last, Some(Message::Downloaded(Ok(_)))), "{last:?}");
            let percents: Vec<u8> = heard
                .iter()
                .map(|message| match message {
                    Message::Percent(percent) => *percent,
                    other => panic!("only percentages before the result: {other:?}"),
                })
                .collect();
            assert!(percents.windows(2).all(|pair| pair[0] < pair[1]), "{percents:?}");
        });
    }

    // ---- failures ----------------------------------------------------------------------

    #[test]
    fn a_silent_check_failure_shows_nothing() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = booted(dir.path(), host(&url).0);
        let before = toasts(&app);
        for answer in [Err(UpdateError::Network), Ok(None)] {
            send(&mut app, Message::Checked(answer));
            assert_eq!(app.updates.phase(), &Phase::Quiet);
            assert!(!app.updates.card_open());
        }
        send(&mut app, Message::Open);
        send(&mut app, Message::Start);
        assert_eq!(app.updates.phase(), &Phase::Quiet);
        assert!(!app.updates.card_open());
        assert_eq!(toasts(&app), before);
    }

    #[test]
    fn a_download_that_fails_says_why() {
        let dir = folder();
        // Not the file that was signed, at the same length.
        let tampered: &'static [u8] = Box::leak(vec![b'x'; SETUP.len()].into_boxed_slice());
        let (url, _) = serve(tampered);
        let (host, started) = host(&url);
        let mut app = booted(dir.path(), host);
        send(&mut app, found());
        send(&mut app, Message::Later);
        assert_eq!(send(&mut app, Message::Start), 0);
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::BadSignature));
        assert!(app.updates.card_open());
        assert!(started.lock().expect("started").is_empty());
        assert!(!dir.path().join(SETUP_FILE).exists());
        // "Try again".
        let _ = app.update(AppMessage::Update(Message::Start));
        assert_eq!(app.updates.phase(), &Phase::Downloading { percent: 0 });
    }

    /// An app whose last update did not take: the card says so, and no offer is known.
    fn after_a_failed_installation(dir: &Path, host: Host) -> App {
        let note = UpdateNote { installing: Some(version("999.0.0")), ..Default::default() };
        save_note(dir, &note).expect("save");
        let app = booted(dir, host);
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::NotInstalled));
        assert!(app.updates.card_open());
        assert_eq!(app.updates.offered(), None);
        app
    }

    #[test]
    fn start_after_a_failed_installation_checks_first() {
        let dir = folder();
        let (url, seen) = serve(SETUP);
        let (host, started) = host(&url);
        let mut app = after_a_failed_installation(dir.path(), host);
        // The check made at the start answers, so that "Start" asks again itself.
        send(&mut app, Message::Checked(Ok(None)));
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::NotInstalled));

        assert_eq!(send(&mut app, Message::Start), 1, "found, downloaded and installed");
        assert_eq!(started.lock().expect("started").len(), 1);
        assert_eq!(seen.lock().expect("seen").first().map(String::as_str), Some("/feed"));
    }

    #[test]
    fn a_check_made_for_start_shows_its_failure() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = after_a_failed_installation(dir.path(), host(&url).0);
        send(&mut app, Message::Checked(Ok(None)));
        // The task is dropped: the answer is given by hand.
        let task = app.update(AppMessage::Update(Message::Start));
        assert_eq!(task.units(), 1, "one check");
        assert_eq!(app.updates.phase(), &Phase::Downloading { percent: 0 });
        send(&mut app, Message::Checked(Err(UpdateError::Network)));
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::Network));
        assert!(app.updates.card_open());
    }

    #[test]
    fn a_check_that_finds_nothing_ends_the_retry() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = after_a_failed_installation(dir.path(), host(&url).0);
        // The check made at the start is still on its way: no second one is sent.
        let task = app.update(AppMessage::Update(Message::Start));
        assert_eq!(task.units(), 0);
        send(&mut app, Message::Checked(Ok(None)));
        assert_eq!(app.updates.phase(), &Phase::Quiet);
        assert!(!app.updates.card_open());
    }

    #[test]
    fn a_retry_can_be_cancelled_before_the_check_answers() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = after_a_failed_installation(dir.path(), host(&url).0);
        send(&mut app, Message::Start);
        send(&mut app, Message::Cancel);
        assert_eq!(app.updates.phase(), &Phase::Quiet);
        assert!(!app.updates.card_open());
        let task = app.update(AppMessage::Update(found()));
        assert_eq!(task.units(), 0, "nothing is downloaded");
        assert_eq!(app.updates.phase(), &Phase::Found);
    }

    #[test]
    fn an_offer_during_a_failure_is_stored() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = after_a_failed_installation(dir.path(), host(&url).0);
        send(&mut app, found());
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::NotInstalled));
        assert_eq!(app.updates.offered(), Some(&offer("9.9.9")));
        send(&mut app, Message::Later);
        assert!(!app.updates.card_open());
        send(&mut app, Message::Open);
        assert!(app.updates.card_open());
        let _ = app.update(AppMessage::Update(Message::Start));
        assert_eq!(app.updates.phase(), &Phase::Downloading { percent: 0 });
    }

    #[test]
    fn the_release_page_is_opened_in_the_browser() {
        assert!(is_allowed_external_url(RELEASES_PAGE));
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut updates = Updates::new(host(&url).0, running_version(), &UpdateNote::default());
        let none = BTreeMap::new();
        let (_, effect) = updates.update(Message::OpenPage, context(dir.path(), &none));
        assert_eq!(effect, Some(Effect::OpenUrl(RELEASES_PAGE)));

        // The app passes it on as any other link. The message is not followed here.
        let mut app = booted(dir.path(), host(&url).0);
        let said = actions(app.update(AppMessage::Update(Message::OpenPage)));
        assert!(
            said.iter().any(|action| matches!(
                action,
                Action::Output(AppMessage::OpenExternalUrl(url)) if url == RELEASES_PAGE
            )),
            "{said:?}"
        );
    }

    #[test]
    fn only_what_the_person_did_counts_as_theirs() {
        for message in [found(), Message::Percent(1), Message::Downloaded(Err(UpdateError::Stalled))]
        {
            assert!(!message.is_from_the_person(), "{message:?}");
        }
        for message in [
            Message::Open,
            Message::Later,
            Message::Start,
            Message::Cancel,
            Message::Install,
            Message::OpenPage,
        ] {
            assert!(message.is_from_the_person(), "{message:?}");
        }
    }

    // ---- installing ------------------------------------------------------------------

    #[test]
    fn a_finished_download_installs_at_once_when_idle() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let (host, started) = host(&url);
        let mut app = booted(dir.path(), host);
        let (year, painted) = paint(&mut app);

        assert_eq!(download(&mut app), 1, "one exit");
        let file = dir.path().join(SETUP_FILE);
        assert_eq!(*started.lock().expect("started"), std::slice::from_ref(&file));
        assert_eq!(std::fs::read(&file).expect("the installer"), SETUP);
        let note = load_note(dir.path());
        assert_eq!(note.installing, Some(version("9.9.9")));
        assert_eq!(note.draft, Some(SavedDraft { year, counts: painted }));
        assert_eq!(note.shown, Some((version("9.9.9"), app.today)));

        // The app is leaving: nothing starts any more.
        for message in [
            AppMessage::SubmitFetch,
            AppMessage::Update(Message::Install),
            AppMessage::Update(Message::Start),
        ] {
            assert_eq!(app.update(message).units(), 0);
        }
        assert_eq!(started.lock().expect("started").len(), 1);
    }

    #[test]
    fn a_finished_download_waits_while_the_repository_is_busy() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let (host, started) = host(&url);
        let mut app = booted(dir.path(), host);
        send(&mut app, found());
        send(&mut app, Message::Later);
        app.session.activity_start(ActivityKind::Push);
        assert_eq!(send(&mut app, Message::Start), 0);
        assert_eq!(app.updates.phase(), &Phase::Ready);
        assert!(app.updates.card_open());
        assert!(started.lock().expect("started").is_empty());

        app.session.activity_end(ActivityKind::Push, true);
        let _ = app.update(AppMessage::WindowFocused);
        assert_eq!(app.updates.phase(), &Phase::Ready, "it waits to be asked");
        assert!(started.lock().expect("started").is_empty());

        assert_eq!(send(&mut app, Message::Install), 1);
        assert_eq!(started.lock().expect("started").len(), 1);
    }

    #[test]
    fn install_is_refused_while_busy() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let (host, started) = host(&url);
        let mut app = ready(dir.path(), host);
        for kind in [
            ActivityKind::Repo,
            ActivityKind::Schedule,
            ActivityKind::Preview,
            ActivityKind::Execute,
            ActivityKind::Undo,
            ActivityKind::Push,
        ] {
            app.session.activity_start(kind);
            assert_eq!(send(&mut app, Message::Install), 0, "{kind:?}");
            assert_eq!(app.updates.phase(), &Phase::Ready, "{kind:?}");
            assert!(started.lock().expect("started").is_empty(), "{kind:?}");
            assert!(!dir.path().join(SETUP_FILE).exists(), "{kind:?}");
            assert_eq!(load_note(dir.path()).installing, None, "{kind:?}");
            app.session.activity_end(kind, true);
        }
    }

    #[test]
    fn a_note_that_cannot_be_written_stops_the_update() {
        // A folder stands where a file goes: first the note's, then the installer's.
        for taken in [NOTE_FILE, SETUP_FILE] {
            let dir = folder();
            std::fs::create_dir(dir.path().join(taken)).expect("folder");
            let (url, _) = serve(SETUP);
            let (host, started) = host(&url);
            let mut app = booted(dir.path(), host);
            let (_, painted) = paint(&mut app);

            assert_eq!(download(&mut app), 0, "{taken}: the app stays open");
            assert!(
                matches!(app.updates.phase(), Phase::Failed(UpdateError::Write(_))),
                "{taken}: {:?}",
                app.updates.phase()
            );
            assert!(app.updates.card_open(), "{taken}");
            assert_eq!(app.draft_counts, painted, "{taken}");
            assert!(started.lock().expect("started").is_empty(), "{taken}");
            assert!(!dir.path().join(SETUP_FILE).is_file(), "{taken}");
            assert_eq!(load_note(dir.path()).installing, None, "{taken}");
            // Not leaving: the app still answers.
            let _ = app.update(AppMessage::Update(Message::Start));
            assert_eq!(app.updates.phase(), &Phase::Downloading { percent: 0 }, "{taken}");
        }
    }

    /// The installer of an earlier "Update" still runs: Windows lets nobody write or delete it.
    #[cfg(windows)]
    #[test]
    fn a_running_installer_is_left_alone() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;

        let dir = folder();
        let file = dir.path().join(SETUP_FILE);
        std::fs::write(&file, "the running installer").expect("write");
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&file)
            .expect("hold");
        let (url, _) = serve(SETUP);
        let (host, started) = host(&url);
        let mut app = booted(dir.path(), host);
        let (_, painted) = paint(&mut app);

        assert_eq!(download(&mut app), 0, "the app stays open");
        assert!(
            matches!(app.updates.phase(), Phase::Failed(UpdateError::Write(_))),
            "{:?}",
            app.updates.phase()
        );
        assert!(started.lock().expect("started").is_empty());
        assert_eq!(app.draft_counts, painted);
        assert_eq!(std::fs::read(&file).expect("read"), b"the running installer");
        let note = load_note(dir.path());
        assert_eq!((note.installing, note.draft), (None, None));
        // Under no other name either.
        let mut names: Vec<_> = std::fs::read_dir(dir.path())
            .expect("folder")
            .map(|entry| entry.expect("entry").file_name().into_string().expect("name"))
            .collect();
        names.sort();
        assert_eq!(names, [NOTE_FILE, SETUP_FILE]);
        drop(held);
    }

    #[test]
    fn an_installer_that_does_not_start_stops_the_update() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let (host, started) = host_that(&url, Some("blocked by policy"));
        let mut app = booted(dir.path(), host);
        let (_, painted) = paint(&mut app);

        assert_eq!(download(&mut app), 0, "the app stays open");
        assert_eq!(
            app.updates.phase(),
            &Phase::Failed(UpdateError::Start("blocked by policy".to_string()))
        );
        assert_eq!(started.lock().expect("started").len(), 1);
        assert_eq!(app.draft_counts, painted);
        assert!(!dir.path().join(SETUP_FILE).exists());
        let note = load_note(dir.path());
        assert_eq!((note.installing, note.draft), (None, None));
        assert_eq!(note.shown, Some((version("9.9.9"), app.today)));
    }

    // ---- the next start ------------------------------------------------------------------

    #[test]
    fn painted_days_survive_the_restart() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = booted(dir.path(), host(&url).0);
        let (year, painted) = paint(&mut app);
        assert_eq!(download(&mut app), 1);

        let (mut next, _) = App::boot_with(services_in(dir.path()), Some(host(&url).0));
        assert_eq!((next.year_option, &next.draft_counts), (year, &painted));
        assert_eq!(next.heatmap_grid.total_planned, 53, "the first grid has them");
        settle(&mut next);
        let _ = next.update(AppMessage::SyncCompleted(Ok(ContributionsResponse {
            username: "octocat".to_string(),
            year: year.as_api_string(),
            source: ContributionsSource::Graphql,
            includes_private: false,
            is_estimated_count: false,
            total_contributions: 0,
            days: BTreeMap::new(),
        })));
        assert_eq!((next.year_option, &next.draft_counts), (year, &painted));
        assert_eq!(next.heatmap_grid.total_planned, 53);
        let note = load_note(dir.path());
        assert_eq!((note.installing, note.draft), (None, None));
        assert!(note.shown.is_some());

        let (third, _) = App::boot_with(services_in(dir.path()), Some(host(&url).0));
        assert!(third.draft_counts.is_empty());
        assert_eq!(third.year_option, YearOption::Specific(third.today.year()));
    }

    #[test]
    fn days_that_cannot_have_been_painted_are_left_out() {
        let dir = folder();
        let today = chrono::Local::now().date_naive();
        let tomorrow = today.succ_opt().expect("tomorrow").to_string();
        let long_ago = format!("{}-05-05", today.year() - 8);
        let note = UpdateNote {
            draft: Some(SavedDraft {
                year: YearOption::Specific(today.year() + 1),
                counts: BTreeMap::from([
                    (long_ago.clone(), 2),
                    (today.to_string(), 4),
                    (tomorrow, 6),
                    (format!("{}-01-01", today.year() + 1), 8),
                ]),
            }),
            ..Default::default()
        };
        save_note(dir.path(), &note).expect("save");
        let (app, _) = App::boot_with(services_in(dir.path()), None);
        assert_eq!(app.year_option, YearOption::Specific(today.year()));
        // Another year's days are kept: a draft holds every year that was painted.
        assert_eq!(app.draft_counts, BTreeMap::from([(long_ago, 2), (today.to_string(), 4)]));
    }

    #[test]
    fn the_next_start_tells_how_it_went() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let start = |installing: Version| {
            let note = UpdateNote { installing: Some(installing), ..Default::default() };
            save_note(dir.path(), &note).expect("save");
            std::fs::write(dir.path().join(SETUP_FILE), "left by the update").expect("write");
            let app = booted(dir.path(), host(&url).0);
            assert!(!dir.path().join(SETUP_FILE).exists());
            assert_eq!(load_note(dir.path()).installing, None, "told once");
            app
        };
        let succeeded = |app: &App| {
            toasts(app)
                .into_iter()
                .filter(|(kind, _)| *kind == ToastKind::Success)
                .map(|(_, words)| words)
                .collect::<Vec<_>>()
        };
        let running = running_version();

        let app = with_lang(Lang::En, || start(running));
        assert_eq!(succeeded(&app), [format!("Updated to {running}")]);
        assert_eq!(app.updates.phase(), &Phase::Quiet);
        let app = with_lang(Lang::Vi, || start(running));
        assert_eq!(succeeded(&app), [format!("Đã cập nhật lên {running}")]);

        let app = start(version("999.0.0"));
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::NotInstalled));
        assert!(app.updates.card_open());
        assert!(succeeded(&app).is_empty());

        // Something newer was installed by hand since: nothing is said.
        let app = start(version("0.0.1"));
        assert_eq!(app.updates.phase(), &Phase::Quiet);
        assert!(!app.updates.card_open() && succeeded(&app).is_empty());

        std::fs::write(dir.path().join(NOTE_FILE), "{ broken").expect("write");
        let app = booted(dir.path(), host(&url).0);
        assert_eq!(app.updates.phase(), &Phase::Quiet);
        assert!(!app.updates.card_open() && succeeded(&app).is_empty());
    }

    // ---- never write over what may not have been read ------------------------------------

    #[test]
    fn a_note_with_nothing_to_hand_over_is_not_saved_at_start() {
        let dir = folder();
        let file = dir.path().join(NOTE_FILE);
        let _ = App::boot_with(services_in(dir.path()), None);
        assert!(!file.exists());
        // `load_note` answers an empty note for these too, so they stay as they are.
        for text in ["{ broken", r#"{"shown":["9.9.9","2026-01-01"]}"#] {
            std::fs::write(&file, text).expect("write");
            let _ = App::boot_with(services_in(dir.path()), None);
            assert_eq!(std::fs::read_to_string(&file).expect("read"), text);
        }
    }

    /// A note that holds painted days this run has not seen, as after a locked file.
    fn unseen_days(dir: &Path) -> SavedDraft {
        let draft = SavedDraft {
            year: YearOption::Specific(2025),
            counts: BTreeMap::from([("2025-02-02".to_string(), 7)]),
        };
        save_note(dir, &UpdateNote { draft: Some(draft.clone()), ..Default::default() })
            .expect("save");
        draft
    }

    #[test]
    fn saving_the_day_the_card_was_shown_keeps_the_rest_of_the_note() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = booted(dir.path(), host(&url).0);
        let draft = unseen_days(dir.path());
        send(&mut app, found());
        let note = load_note(dir.path());
        assert_eq!(note.shown, Some((version("9.9.9"), app.today)));
        assert_eq!(note.draft, Some(draft));
    }

    #[test]
    fn installing_keeps_painted_days_that_were_never_read() {
        for refusal in [None, Some("blocked")] {
            let dir = folder();
            let (url, _) = serve(SETUP);
            let mut app = booted(dir.path(), host_that(&url, refusal).0);
            let unseen = unseen_days(dir.path());
            let (year, painted) = paint(&mut app);
            download(&mut app);

            let kept = load_note(dir.path()).draft.expect("the days are still there");
            if refusal.is_none() {
                let mut both = painted;
                both.extend(unseen.counts);
                assert_eq!(kept, SavedDraft { year, counts: both });
            } else {
                assert_eq!(kept, unseen, "as it was before the attempt");
            }
        }
    }
}
