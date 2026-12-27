//! The update of the installed app: what is offered, how far it got, and whether the card is up.
//! `update_host` does what touches the machine. The card itself is drawn elsewhere.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use git_canvas_core::calendar::YearOption;
use git_canvas_core::tf;
use git_canvas_core::update::{
    remove_note, try_load_note, Offer, SavedDraft, UpdateClient, UpdateError, UpdateNote,
    VerifiedSetup, Version, RELEASES_PAGE,
};
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, Stream};
use iced::{task, Task};

use crate::update_host::{self, Host, Left};

/// Percentages on their way to the screen; what finds no room is dropped.
const PERCENT_BUFFER: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Quiet,
    Found,
    Downloading { percent: u8 },
    /// Downloaded and verified while the repository was busy, or while the card could not be
    /// read; "Install" starts it.
    Ready,
    Failed(UpdateError),
}

#[derive(Debug, Clone)]
pub enum Message {
    Checked(Result<Option<Offer>, UpdateError>),
    Open,
    Later,
    Start,
    Percent(u8),
    Downloaded(Result<VerifiedSetup, UpdateError>),
    Cancel,
    Install,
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

/// Painted days that differ from the note are written this long after the last change,
const SETTLE: Duration = Duration::from_secs(2);
/// and, while the changes go on, at the latest this long after the first. A write that failed is
/// tried again after this long.
const AT_LATEST: Duration = Duration::from_secs(10);

/// When the painted days are next written.
#[derive(Debug, Clone, Copy)]
struct Due {
    first: Instant,
    last: Instant,
    failed: Option<Instant>,
}

impl Due {
    /// After a change at `now`, with `before` already waiting.
    fn changed(before: Option<Due>, now: Instant) -> Due {
        Due {
            first: before.map_or(now, |due| due.first),
            last: now,
            failed: before.and_then(|due| due.failed),
        }
    }

    fn is_due(&self, now: Instant) -> bool {
        match self.failed {
            Some(failed) => now >= failed + AT_LATEST,
            None => now >= self.last + SETTLE || now >= self.first + AT_LATEST,
        }
    }
}

/// The painted days as the note holds them: none when nothing is painted.
pub fn as_saved(
    year: YearOption,
    counts: &BTreeMap<String, u32>,
    only_empty_cells: bool,
) -> Option<SavedDraft> {
    (!counts.is_empty())
        .then(|| SavedDraft { year, counts: counts.clone(), only_empty_cells })
}

/// What the update needs to know about the app, as it is right now.
pub struct Context<'a> {
    pub storage_dir: &'a Path,
    /// A repository operation runs or a folder window is open, so the app must not close.
    pub busy: bool,
    /// The person cannot read the card: something is over its place, or it has not come in yet.
    pub unseen: bool,
    pub today: NaiveDate,
    /// The viewed year and the painted days, which are handed over to the next version.
    pub year: YearOption,
    pub draft: &'a BTreeMap<String, u32>,
    /// The switch "Empty days only", which goes with the painted days.
    pub only_empty_cells: bool,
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
    /// This run has seen the painted days of the note: its start read them, or it has read or
    /// written the file since. Until then what the file holds is not to be written over.
    note_was_read: bool,
    /// The painted days the note holds; `None` when that is not known.
    saved: Option<Option<SavedDraft>>,
    /// The painted days as the last change left them.
    seen: Option<SavedDraft>,
    /// The version being installed, as the note has it.
    installing_saved: Option<Version>,
    /// Painted days wait to be written.
    due: Option<Due>,
    /// A write has failed since the last one that worked, which has been said.
    failing: bool,
    /// The window stayed open once because the painted days could not be written.
    close_held: bool,
    /// The version an installer started by another run waits to put here.
    installer: Option<Version>,
    /// The failure shown is that this installer still holds the file of the new one.
    last_installer_runs: bool,
    /// This version was installed by an update, which is still to be said.
    updated: bool,
    /// The app has been on screen.
    started: bool,
    /// A check is on its way.
    checking: bool,
    /// "Try again" was pressed with no offer, on this failure: the answer of the check starts the
    /// download.
    wanted: Option<UpdateError>,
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
            saved: Some(None),
            seen: None,
            installing_saved: None,
            due: None,
            failing: false,
            close_held: false,
            installer: None,
            last_installer_runs: false,
            updated: false,
            started: false,
            checking: false,
            wanted: None,
            download: None,
            setup: None,
            leaving: false,
        }
    }

    /// `note` is what the last run left.
    pub fn new(host: Host, running: Version, note: &UpdateNote) -> Self {
        let base = Self::off().with_note(running, note);
        let failed = base.installer.is_some();
        Self {
            host: Some(host),
            phase: if failed { Phase::Failed(UpdateError::NotInstalled) } else { Phase::Quiet },
            card_open: failed,
            updated: note.installing == Some(running),
            ..base
        }
    }

    /// What every build takes from the note, one that looks for no update too.
    pub fn with_note(self, running: Version, note: &UpdateNote) -> Self {
        let draft = note.draft.clone().filter(|draft| !draft.counts.is_empty());
        Self {
            running,
            shown: note.shown,
            note_was_read: note.draft.is_some() || note.installing.is_some(),
            saved: Some(draft.clone()),
            seen: draft,
            installing_saved: note.installing,
            installer: note.installing.filter(|&version| version > running),
            ..self
        }
    }

    /// Whether painted days wait to be written into the note.
    pub fn days_wait(&self) -> bool {
        self.due.is_some()
    }

    pub fn save_is_due(&self, now: Instant) -> bool {
        self.due.is_some_and(|due| due.is_due(now))
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn running(&self) -> Version {
        self.running
    }

    pub fn offered(&self) -> Option<&Offer> {
        self.offer.as_ref()
    }

    /// Whether the failure shown is that the installer of the last try still runs.
    pub fn last_installer_runs(&self) -> bool {
        self.last_installer_runs
    }

    pub fn card_open(&self) -> bool {
        self.card_open
    }

    pub fn is_leaving(&self) -> bool {
        self.leaving
    }

    /// Called whenever the app is on screen. The first time: the version being installed leaves
    /// the note, while the painted days stay in it, and, in a build that looks for updates, what
    /// to say about the last one and the one check of this run.
    pub fn app_shown(&mut self, storage_dir: &Path) -> Option<(Option<String>, Task<Message>)> {
        if std::mem::replace(&mut self.started, true) {
            return None;
        }
        if self.note_was_read {
            // Used once, unless its installer still waits for this app to close.
            let waiting = self.waiting_installer(storage_dir);
            if waiting != self.installing_saved
                && update_host::set_installing(storage_dir, waiting)
            {
                self.installing_saved = waiting;
            }
        }
        // The installer that opened the app has ended by now.
        update_host::remove_setup(storage_dir);
        self.host.as_ref()?;
        let version = self.running;
        let words = std::mem::take(&mut self.updated)
            .then(|| tf!("Đã cập nhật lên {version}", "Updated to {version}"));
        Some((words, self.check()))
    }

    /// The version of another run's installer that still waits. One that has gone updates nothing.
    fn waiting_installer(&self, storage_dir: &Path) -> Option<Version> {
        self.installer.filter(|_| !update_host::remove_setup(storage_dir))
    }

    /// Whether the note may hold other painted days than `draft`. A note not seen yet is left
    /// alone while nothing is painted.
    fn differs(&self, draft: &Option<SavedDraft>) -> bool {
        if self.note_was_read {
            self.saved.as_ref() != Some(draft)
        } else {
            draft.is_some()
        }
    }

    /// Notes what is painted now, after a message that may have changed it.
    pub fn watch(&mut self, draft: Option<SavedDraft>, now: Instant) {
        if !self.differs(&draft) {
            self.due = None;
        } else if self.due.is_none() || draft != self.seen {
            self.due = Some(Due::changed(self.due, now));
        }
        if draft != self.seen {
            // What the held close said was about other days.
            self.close_held = false;
        }
        self.seen = draft;
    }

    /// The painted days of a note this run has not seen, for the app to paint them before it
    /// writes over the file. `Err` when the file cannot be read, with `true` if no failed write
    /// has been said yet.
    pub fn read_unseen(
        &mut self,
        storage_dir: &Path,
        today: NaiveDate,
        now: Instant,
    ) -> Result<Option<SavedDraft>, bool> {
        if self.note_was_read {
            return Ok(None);
        }
        let Ok(note) = try_load_note(storage_dir) else { return Err(self.failed(now)) };
        self.note_was_read = true;
        self.installer = note.installing.filter(|&version| version > self.running);
        self.installing_saved = note.installing;
        self.saved = Some(note.draft.clone().filter(|draft| !draft.counts.is_empty()));
        Ok(note.draft.map(|draft| update_host::paintable(draft, today)))
    }

    /// Writes the painted days, year and switch into the note, unless it holds them already.
    /// `Err` when they are not in it, with `true` if no failed write has been said yet.
    pub fn save(
        &mut self,
        storage_dir: &Path,
        draft: Option<SavedDraft>,
        now: Instant,
    ) -> Result<(), bool> {
        // Before the app is on screen the file is as the last run left it; once the installer
        // is started it is the installer's.
        if !self.started || self.leaving {
            return Ok(());
        }
        if !self.note_was_read && draft.is_some() {
            return Err(self.failed(now));
        }
        let waiting = self.waiting_installer(storage_dir);
        if !self.differs(&draft) && waiting == self.installing_saved {
            self.due = None;
            return Ok(());
        }
        if update_host::keep_days(storage_dir, waiting, draft.clone(), self.shown) {
            self.holds(draft, waiting);
            return Ok(());
        }
        // Only the version being installed could not be changed.
        if !self.differs(&draft) {
            self.due = None;
            return Ok(());
        }
        Err(self.failed(now))
    }

    /// The note has just been written.
    fn holds(&mut self, draft: Option<SavedDraft>, installing: Option<Version>) {
        self.note_was_read = true;
        self.saved = Some(draft.clone());
        self.seen = draft;
        self.installing_saved = installing;
        self.due = None;
        self.failing = false;
        self.close_held = false;
    }

    /// A write did not work. `true` the first time since one did.
    fn failed(&mut self, now: Instant) -> bool {
        self.due.get_or_insert(Due::changed(None, now)).failed = Some(now);
        !std::mem::replace(&mut self.failing, true)
    }

    /// `true` once: the window stays open for a close that could not save the painted days.
    pub fn hold_close(&mut self) -> bool {
        !std::mem::replace(&mut self.close_held, true)
    }

    /// Takes the days of a batch out of the note before their commits are made, so that no later
    /// start paints them again. `false` when they may still be in it: then the commits are not to
    /// be made.
    pub fn before_commits(
        &mut self,
        storage_dir: &Path,
        draft: Option<SavedDraft>,
        batch: &BTreeMap<String, u32>,
        now: Instant,
    ) -> bool {
        // What a note that was never read holds is not known.
        if !self.note_was_read {
            return false;
        }
        let mut kept = draft;
        if let Some(draft) = &mut kept {
            draft.counts.retain(|day, _| !batch.contains_key(day));
        }
        let kept = kept.filter(|draft| !draft.counts.is_empty());
        if self.saved.as_ref() != Some(&kept) {
            let waiting = self.waiting_installer(storage_dir);
            if update_host::keep_days(storage_dir, waiting, kept.clone(), self.shown) {
                self.holds(kept, waiting);
            } else {
                // The file cannot be written. That does no harm while it holds none of these
                // days, and a file that is gone holds none.
                let holds_none = try_load_note(storage_dir).is_ok_and(|note| {
                    let days = note.draft.iter().flat_map(|draft| draft.counts.keys());
                    !days.into_iter().any(|day| batch.contains_key(day))
                });
                if !holds_none {
                    if remove_note(storage_dir).is_err() {
                        return false;
                    }
                    self.holds(None, None);
                }
            }
        }
        // Written again after the reply, whatever is painted by then.
        self.due = Some(Due::changed(None, now));
        true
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
        let wanted = self.wanted.take().is_some();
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
            // The card of this failure has the link to the release page.
            Ok(None) if wanted => self.fail(UpdateError::NotInstalled),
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
        let failure = match &self.phase {
            Phase::Found => None,
            Phase::Failed(error) => Some(error.clone()),
            _ => return Task::none(),
        };
        if let Some(offer) = self.offer.clone() {
            return self.fetch(offer);
        }
        self.wanted = failure;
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
                // The app never closes by itself unless the card that says so can be seen: a
                // download put aside, covered or not yet shown ends by asking.
                if !self.card_open || context.unseen {
                    self.phase = Phase::Ready;
                    self.card_open = true;
                    return Task::none();
                }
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
        // A retry that was still looking goes back to what it was pressed on.
        self.phase = self.wanted.take().map_or(Phase::Found, Phase::Failed);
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
        let draft = as_saved(context.year, context.draft, context.only_empty_cells);
        let waiting = self.waiting_installer(context.storage_dir);
        let mut left = Left::default();
        let handed = update_host::hand_over(
            host,
            context.storage_dir,
            setup,
            draft,
            self.shown,
            self.note_was_read,
            waiting,
            &mut left,
        );
        match handed {
            Ok(()) => {
                self.leaving = true;
                iced::exit()
            }
            Err(error) => {
                // What the file holds now decides whether a write is due.
                let note = try_load_note(context.storage_dir).ok();
                if let Some(note) = &note {
                    self.installing_saved = note.installing;
                }
                self.saved =
                    note.map(|note| note.draft.filter(|draft| !draft.counts.is_empty()));
                self.fail(error);
                // The installer another run started waits for this app to close, and it runs
                // from the file that was to be written.
                self.last_installer_runs = left.setup_in_use && self.installer.is_some();
                Task::none()
            }
        }
    }

    fn fail(&mut self, error: UpdateError) {
        self.phase = Phase::Failed(error);
        self.last_installer_runs = false;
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

    use std::collections::{BTreeMap, BTreeSet};
    use std::future::Future;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use chrono::{Datelike, NaiveDate};
    use git_canvas_core::calendar::YearOption;
    use git_canvas_core::models::{PlannedCommit, PreviewResponse};
    use git_canvas_core::gh_cli::{GhFailure, GhRunError, GhRunner, GhService};
    use git_canvas_core::github::build_http_client;
    use git_canvas_core::lang::{with_lang, Lang};
    use git_canvas_core::models::{
        ContributionsResponse, ContributionsSource, DayContribution, PickFolderResponse,
    };
    use git_canvas_core::services::{is_allowed_external_url, AppServices};
    use git_canvas_core::storage::{StoragePaths, StorageService};
    use git_canvas_core::update::{
        load_note, save_note, Notes, Offer, SavedDraft, UpdateClient, UpdateError, UpdateNote,
        Version, RELEASES_PAGE,
    };
    use git_canvas_core::workflow::ActivityKind;
    use iced::futures::StreamExt;
    use iced_runtime::Action;

    use crate::app::tests::{
        app_with_ready_repo_and_draft, execute_through_preview, gh_account,
        sample_config_and_status, sample_preview_with_commit, synced_ready_app, tick_frames,
    };
    use crate::cell_fx::PaintOrigin;
    use crate::app::{App, Message as AppMessage};
    use crate::update_host::{is_installed_copy, running_version, Host};
    use crate::views::guide_zone::overlay_harness;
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

    /// Offers 9.9.9, lets the card come in and downloads it from the server of the host.
    fn download(app: &mut App) -> usize {
        let offered = send(app, found());
        tick_frames(app, 45);
        offered + send(app, Message::Start)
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
            unseen: false,
            today: day("2026-12-24"),
            year: YearOption::Specific(2026),
            draft,
            only_empty_cells: true,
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
        assert!(off.app_shown(dir.path()).is_none());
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
        assert!(app.updates.app_shown(dir.path()).is_none(), "once");

        let mut updates = Updates::new(host(&url).0, running_version(), &UpdateNote::default());
        assert_eq!(updates.running(), running_version());
        let (words, task) = updates.app_shown(dir.path()).expect("first time");
        assert_eq!(words, None);
        assert!(updates.app_shown(dir.path()).is_none());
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

        // Longer than a double click: "Cancel" then counts.
        tick_frames(&mut app, 45);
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

        // The card has come in, so the download may end by closing the app.
        tick_frames(&mut app, 45);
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
    fn a_retry_that_finds_no_release_says_so() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = after_a_failed_installation(dir.path(), host(&url).0);
        // The check made at the start is still on its way: no second one is sent.
        let task = app.update(AppMessage::Update(Message::Start));
        assert_eq!(task.units(), 0);
        send(&mut app, Message::Checked(Ok(None)));
        // The card of this failure has the link to the release page.
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::NotInstalled));
        assert!(app.updates.card_open());
    }

    #[test]
    fn cancelling_a_retry_brings_the_earlier_failure_back() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = after_a_failed_installation(dir.path(), host(&url).0);
        send(&mut app, Message::Checked(Ok(None)));
        // A retry whose check fails, and then one that is cancelled: that failure comes back.
        let _ = app.update(AppMessage::Update(Message::Start));
        send(&mut app, Message::Checked(Err(UpdateError::Network)));
        let _ = app.update(AppMessage::Update(Message::Start));
        assert_eq!(app.updates.phase(), &Phase::Downloading { percent: 0 });
        // Longer than a double click: "Cancel" then counts.
        tick_frames(&mut app, 45);
        send(&mut app, Message::Cancel);
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::Network));
        assert!(app.updates.card_open());
    }

    #[test]
    fn a_retry_can_be_cancelled_before_the_check_answers() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = after_a_failed_installation(dir.path(), host(&url).0);
        send(&mut app, Message::Start);
        // Longer than a double click: "Cancel" then counts.
        tick_frames(&mut app, 45);
        send(&mut app, Message::Cancel);
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::NotInstalled));
        assert!(app.updates.card_open());
        let task = app.update(AppMessage::Update(found()));
        assert_eq!(task.units(), 0, "nothing is downloaded");
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::NotInstalled));
        assert_eq!(app.updates.offered(), Some(&offer("9.9.9")));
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

    // ---- a download put aside --------------------------------------------------------

    /// Offers, starts the download and hides the card before anything of it is heard.
    fn put_aside(app: &mut App) -> Task<AppMessage> {
        send(app, found());
        let download = app.update(AppMessage::Update(Message::Start));
        // Longer than a double click: "Hide" then counts.
        tick_frames(app, 45);
        send(app, Message::Later);
        assert_eq!(app.updates.phase(), &Phase::Downloading { percent: 0 });
        assert!(!app.updates.card_open());
        download
    }

    #[test]
    fn a_download_put_aside_never_closes_the_app() {
        let dir = folder();
        let (host, started) = host(&serve(SETUP).0);
        let mut app = booted(dir.path(), host);
        let download = put_aside(&mut app);
        assert_eq!(drive(&mut app, download), 0, "no exit");
        assert_eq!((app.updates.phase(), app.updates.card_open()), (&Phase::Ready, true));
        assert!(started.lock().expect("started").is_empty());
        // The person decides.
        assert_eq!(send(&mut app, Message::Install), 1);
        assert_eq!(started.lock().expect("started").len(), 1);
    }

    #[test]
    fn a_download_brought_back_installs_at_once() {
        let dir = folder();
        let (host, started) = host(&serve(SETUP).0);
        let mut app = booted(dir.path(), host);
        let download = put_aside(&mut app);
        tick_frames(&mut app, 45);
        send(&mut app, Message::Open);
        tick_frames(&mut app, 45);
        assert_eq!(drive(&mut app, download), 1);
        assert_eq!(started.lock().expect("started").len(), 1);
    }

    /// The download ends now, with the card not yet far enough in to be pressed.
    fn ends_by_asking(app: &mut App, download: Task<AppMessage>, at: &str) {
        assert!(app.anim.update_eased() < 0.9, "{at}: {}", app.anim.update_eased());
        assert_eq!(drive(app, download), 0, "{at}: no exit");
        let asked = (app.updates.phase(), app.updates.card_open());
        assert_eq!(asked, (&Phase::Ready, true), "{at}");
    }

    /// A card that has not come in has not said that the app will close: the download ends by
    /// asking.
    #[test]
    fn a_download_that_ends_before_the_card_can_be_pressed_never_closes_the_app() {
        // The sidebar's entry is pressed: at once, 48 ms later and 128 ms later.
        for frames in [None, Some(3), Some(8)] {
            let dir = folder();
            let (host, started) = host(&serve(SETUP).0);
            let mut app = booted(dir.path(), host);
            let download = put_aside(&mut app);
            tick_frames(&mut app, 45);
            send(&mut app, Message::Open);
            if let Some(frames) = frames {
                tick_frames(&mut app, frames);
            }
            ends_by_asking(&mut app, download, &format!("frames after the entry: {frames:?}"));
            assert!(started.lock().expect("started").is_empty());
        }

        // The autofill window has just gone, and the card has not started to come in.
        let dir = folder();
        let (host, started) = host(&serve(SETUP).0);
        let mut app = booted(dir.path(), host);
        send(&mut app, found());
        tick_frames(&mut app, 45);
        let download = app.update(AppMessage::Update(Message::Start));
        // The window stays shut on an unfetched year while only empty days are painted.
        let _ = app.update(AppMessage::ToggleOnlyEmptyCells);
        let _ = app.update(AppMessage::OpenAutoFillModal);
        tick_frames(&mut app, 45);
        let _ = app.update(AppMessage::CloseAutoFillModal);
        for _ in 0..200 {
            if !app.anim.is_modal_visible() {
                break;
            }
            tick_frames(&mut app, 1);
        }
        assert!(!app.anim.is_modal_visible() && app.anim.update_eased() == 0.0);
        ends_by_asking(&mut app, download, "the autofill window just gone");
        assert!(started.lock().expect("started").is_empty());
    }

    /// Without motion the card is in view as soon as it is opened.
    #[test]
    fn without_motion_a_card_just_opened_installs_at_once() {
        let dir = folder();
        let (host, started) = host(&serve(SETUP).0);
        let mut app = booted(dir.path(), host);
        let _ = app.update(AppMessage::ToggleReducedMotion);
        let download = put_aside(&mut app);
        send(&mut app, Message::Open);
        assert_eq!(drive(&mut app, download), 1);
        assert_eq!(started.lock().expect("started").len(), 1);
    }

    #[test]
    fn a_download_put_aside_that_fails_opens_the_card() {
        let dir = folder();
        let (host, _) = host(&serve(SETUP).0);
        let mut app = booted(dir.path(), host);
        let _download = put_aside(&mut app);
        send(&mut app, Message::Downloaded(Err(UpdateError::Stalled)));
        let failed = Phase::Failed(UpdateError::Stalled);
        assert_eq!((app.updates.phase(), app.updates.card_open()), (&failed, true));
    }

    /// The card's words on the window.
    fn on_the_window(app: &App, word: &str) -> bool {
        crate::theme::register_bundled_fonts_for_test();
        let size = crate::ui_audit_tests::DEFAULT_VIEWPORT;
        let (_, found) = overlay_harness::layout_with_texts(app.view(), size);
        found.iter().any(|(_, text)| text == word)
    }

    /// A card that cannot be seen has not said that the app will close: the autofill window
    /// covers it, while it is open and while it is on its way out.
    #[test]
    fn a_download_that_ends_under_the_autofill_window_never_closes_the_app() {
        for leaving in [false, true] {
            with_lang(Lang::En, || {
                let dir = folder();
                let (host, started) = host(&serve(SETUP).0);
                let mut app = booted(dir.path(), host);
                send(&mut app, found());
                tick_frames(&mut app, 45);
                let download = app.update(AppMessage::Update(Message::Start));
                // The window stays shut on an unfetched year while only empty days are painted.
                let _ = app.update(AppMessage::ToggleOnlyEmptyCells);
                let _ = app.update(AppMessage::OpenAutoFillModal);
                assert!(app.autofill_modal.open);
                tick_frames(&mut app, 45);
                if leaving {
                    let _ = app.update(AppMessage::CloseAutoFillModal);
                }
                assert_eq!(drive(&mut app, download), 0, "no exit, leaving: {leaving}");
                assert!(started.lock().expect("started").is_empty());
                assert_eq!((app.updates.phase(), app.updates.card_open()), (&Phase::Ready, true));

                let _ = app.update(AppMessage::CloseAutoFillModal);
                tick_frames(&mut app, 90);
                assert!(on_the_window(&app, "Install and restart"), "the card is there to ask");
                assert_eq!(send(&mut app, Message::Install), 1);
            });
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
        let saved = SavedDraft { year, counts: painted, only_empty_cells: true };
        assert_eq!(note.draft, Some(saved));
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
        tick_frames(&mut app, 45);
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
        // No installer is known to wait.
        assert!(!app.updates.last_installer_runs());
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
        assert_eq!(note.installing, None);
        assert_eq!(note.draft.expect("the painted days stay").counts, painted);
        assert_eq!(note.shown, Some((version("9.9.9"), app.today)));
    }

    /// The installer of the last try, still running from its file: nobody else can write it.
    #[cfg(windows)]
    fn running_installer(dir: &Path) -> std::fs::File {
        let file = dir.join(SETUP_FILE);
        std::fs::write(&file, "the running installer").expect("write");
        hold(&file, READ_ONLY_SHARE)
    }

    /// An app whose installer of the last try still waits for it to close, at "Try again".
    #[cfg(windows)]
    fn waited_for(dir: &Path, host: Host) -> App {
        let mut app = after_a_failed_installation(dir, host);
        // The check made at the start answers, so that "Start" asks again itself.
        send(&mut app, Message::Checked(Ok(None)));
        tick_frames(&mut app, 45);
        app
    }

    #[cfg(windows)]
    #[test]
    fn try_again_while_the_last_installer_runs_says_to_wait() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let (host, started) = host(&url);
        let mut app = waited_for(dir.path(), host);
        // The start of the app removed the file, if it could.
        let held = running_installer(dir.path());

        assert_eq!(send(&mut app, Message::Start), 0, "the app stays open");
        assert!(matches!(app.updates.phase(), Phase::Failed(UpdateError::Write(_))));
        assert!(app.updates.last_installer_runs());
        assert!(started.lock().expect("started").is_empty());

        // Half a minute later it has given up.
        drop(held);
        tick_frames(&mut app, 45);
        assert_eq!(send(&mut app, Message::Start), 1);
        assert_eq!(started.lock().expect("started").len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_failure_after_the_last_installer_has_gone_keeps_its_own_words() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = waited_for(dir.path(), host_that(&url, Some("blocked by policy")).0);
        let held = running_installer(dir.path());
        assert_eq!(send(&mut app, Message::Start), 0);
        assert!(app.updates.last_installer_runs());

        drop(held);
        tick_frames(&mut app, 45);
        assert_eq!(send(&mut app, Message::Start), 0);
        assert!(matches!(app.updates.phase(), Phase::Failed(UpdateError::Start(_))));
        assert!(!app.updates.last_installer_runs());
    }

    #[cfg(windows)]
    #[test]
    fn a_later_download_that_fails_is_not_blamed_on_the_last_installer() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = waited_for(dir.path(), host(&url).0);
        let _held = running_installer(dir.path());
        assert_eq!(send(&mut app, Message::Start), 0);
        assert!(app.updates.last_installer_runs());

        // "Try again", and this time the network is gone.
        tick_frames(&mut app, 45);
        let _ = app.update(AppMessage::Update(Message::Start));
        let _ = app.update(AppMessage::Update(Message::Downloaded(Err(UpdateError::Network))));
        assert_eq!(app.updates.phase(), &Phase::Failed(UpdateError::Network));
        assert!(!app.updates.last_installer_runs());
    }

    /// Only a file another program holds says that the installer runs.
    #[cfg(windows)]
    #[test]
    fn another_failure_to_write_the_installer_keeps_its_own_words() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = waited_for(dir.path(), host(&url).0);
        std::fs::create_dir(dir.path().join(SETUP_FILE)).expect("a folder in the way");
        assert_eq!(send(&mut app, Message::Start), 0);
        assert!(matches!(app.updates.phase(), Phase::Failed(UpdateError::Write(_))));
        assert!(!app.updates.last_installer_runs());
    }

    /// A host whose installer refuses the first time and starts after that. As it refuses,
    /// `meanwhile` happens to the note, which the hand-over has yet to put back.
    #[cfg(windows)]
    fn host_refusing_once(url: &str, meanwhile: impl Fn(&Path) + Send + Sync + 'static) -> Host {
        let refused = std::sync::atomic::AtomicBool::new(false);
        let start = move |setup: &Path| {
            if refused.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return Ok(());
            }
            meanwhile(&setup.with_file_name(NOTE_FILE));
            Err(std::io::Error::other("blocked by policy"))
        };
        Host { client: client(url), start: Arc::new(start) }
    }

    /// An installed app whose installer is refused while the note is held by another program,
    /// which lets go of it right after; `before` runs ahead of the download.
    #[cfg(windows)]
    fn refused_while_held(dir: &Path, before: impl Fn(&Path)) -> App {
        let held: Arc<Mutex<Option<std::fs::File>>> = Arc::default();
        let holding = held.clone();
        let (url, _) = serve(SETUP);
        let host = host_refusing_once(&url, move |note| {
            *holding.lock().expect("held") = Some(hold(note, READ_ONLY_SHARE));
        });
        let mut app = booted(dir, host);
        before(dir);
        paint(&mut app);
        assert_eq!(download(&mut app), 0, "the app stays open");
        assert!(matches!(app.updates.phase(), Phase::Failed(UpdateError::Start(_))));
        assert!(load_note(dir).draft.is_some(), "neither written over nor deleted");
        drop(held.lock().expect("held").take());
        app
    }

    /// Clears what is painted, as the person would, and paints one other day.
    #[cfg(windows)]
    fn paint_anew(app: &mut App) -> BTreeMap<String, u32> {
        let year = app.today.year() - 1;
        app.draft_counts = BTreeMap::from([(format!("{year}-05-05"), 1)]);
        app.rebuild_heatmap_grid_for_test();
        app.draft_counts.clone()
    }

    #[cfg(windows)]
    #[test]
    fn days_left_by_a_refused_installer_do_not_come_back_with_try_again() {
        let dir = folder();
        let mut app = refused_while_held(dir.path(), |_| {});
        let now = paint_anew(&mut app);
        tick_frames(&mut app, 45);
        assert_eq!(send(&mut app, Message::Start), 1, "tried again, it installs");
        let kept = load_note(dir.path()).draft.expect("handed over").counts;
        assert_eq!(kept, now, "the cleared days came back");
    }

    #[cfg(windows)]
    #[test]
    fn days_left_by_a_refused_installer_are_taken_out_when_the_app_closes() {
        let dir = folder();
        let mut app = refused_while_held(dir.path(), |_| {});
        app.draft_counts.clear();
        close(&mut app);
        let note = load_note(dir.path());
        assert_eq!((note.installing, note.draft), (None, None), "the next start has them");
    }

    #[cfg(windows)]
    #[test]
    fn a_note_that_cannot_be_put_back_after_a_refused_installer_keeps_the_days() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        // Such a file is read and deleted, but not replaced.
        let host = host_refusing_once(&url, |note| {
            let mut permissions = std::fs::metadata(note).expect("note").permissions();
            permissions.set_readonly(true);
            std::fs::set_permissions(note, permissions).expect("read only");
        });
        let mut app = booted(dir.path(), host);
        let (_, painted) = paint(&mut app);
        assert_eq!(download(&mut app), 0, "the app stays open");
        assert_eq!(load_note(dir.path()).draft.expect("the days").counts, painted);
    }

    /// Days nobody has seen are painted before the hand-over: they stay, whatever becomes of the
    /// installer.
    #[cfg(windows)]
    #[test]
    fn days_nobody_has_seen_are_painted_and_stay_after_a_refused_installer() {
        let dir = folder();
        let unseen = |dir: &Path| {
            unseen_days(dir);
        };
        let mut app = refused_while_held(dir.path(), unseen);
        assert_eq!(app.draft_counts.get("2025-02-02"), Some(&7));
        close(&mut app);
        let kept = load_note(dir.path()).draft.expect("still in the file").counts;
        assert_eq!(kept.get("2025-02-02"), Some(&7), "{kept:?}");
    }

    /// The hand-over wrote the note and nothing could read it afterwards: what it holds is not
    /// known, so what is painted is written again.
    #[cfg(windows)]
    #[test]
    fn a_note_held_after_a_refused_installer_is_written_again() {
        let dir = folder();
        let held: Arc<Mutex<Option<std::fs::File>>> = Arc::default();
        let holding = held.clone();
        let (url, _) = serve(SETUP);
        let host = host_refusing_once(&url, move |note| {
            *holding.lock().expect("held") = Some(hold(note, 0));
        });
        let mut app = booted(dir.path(), host);
        let (one, two) = (date(1), date(2));
        click(&mut app, &one);
        leave(&mut app);
        click(&mut app, &two);
        assert_eq!(download(&mut app), 0, "the app stays open");
        drop(held.lock().expect("held").take());
        assert!(in_file(dir.path()).contains_key(&two), "handed over");

        erase(&mut app, &two);
        leave(&mut app);
        assert_eq!(in_file(dir.path()), BTreeMap::from([(one, 4)]));
    }

    #[test]
    fn the_switch_goes_with_the_days_as_the_context_says() {
        for only_empty_cells in [true, false] {
            let dir = folder();
            let draft = BTreeMap::from([("2026-03-02".to_string(), 3)]);
            let with_switch = || Context { only_empty_cells, ..context(dir.path(), &draft) };
            let (url, _) = serve(SETUP);
            let (host, _) = host(&url);
            let mut updates = Updates::new(host, running_version(), &UpdateNote::default());
            let _ = updates.update(found(), with_switch());
            let (download, _) = updates.update(Message::Start, with_switch());
            for action in actions(download) {
                if let Action::Output(message) = action {
                    let _ = updates.update(message, with_switch());
                }
            }
            assert!(updates.is_leaving(), "installed");
            let saved = load_note(dir.path()).draft.expect("handed over");
            assert_eq!(saved.only_empty_cells, only_empty_cells);
        }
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
        assert_eq!(note.installing, None);
        assert_eq!(note.draft.expect("they stay in the file").counts, painted);
        assert!(note.shown.is_some());

        let (third, _) = App::boot_with(services_in(dir.path()), Some(host(&url).0));
        assert_eq!((third.year_option, &third.draft_counts), (year, &painted));
    }

    #[test]
    fn days_that_cannot_have_been_painted_are_left_out() {
        let dir = folder();
        let today = chrono::Local::now().date_naive();
        // West of where it was painted, "today" can still be tomorrow.
        let tomorrow = today.succ_opt().expect("tomorrow");
        let later = tomorrow.succ_opt().expect("the day after").to_string();
        let tomorrow = tomorrow.to_string();
        let long_ago = format!("{}-05-05", today.year() - 8);
        let note = UpdateNote {
            draft: Some(SavedDraft {
                year: YearOption::Specific(today.year() + 1),
                counts: BTreeMap::from([
                    (long_ago.clone(), 2),
                    (today.to_string(), 4),
                    (tomorrow.clone(), 6),
                    (later, 7),
                    (format!("{}-01-01", today.year() + 2), 8),
                ]),
                only_empty_cells: true,
            }),
            ..Default::default()
        };
        save_note(dir.path(), &note).expect("save");
        let (app, _) = App::boot_with(services_in(dir.path()), None);
        assert_eq!(app.year_option, YearOption::Specific(today.year()));
        // Another year's days are kept: a draft holds every year that was painted.
        let kept = BTreeMap::from([(long_ago, 2), (today.to_string(), 4), (tomorrow, 6)]);
        assert_eq!(app.draft_counts, kept);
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

    // ---- the days come back as they were, once ------------------------------------------

    fn last_year() -> i32 {
        chrono::Local::now().date_naive().year() - 1
    }

    /// What an update to `installing` left: two days of last year.
    fn handed_over(dir: &Path, installing: &str) -> SavedDraft {
        let year = last_year();
        let draft = SavedDraft {
            year: YearOption::Specific(year),
            counts: BTreeMap::from([(format!("{year}-03-02"), 3), (format!("{year}-07-09"), 50)]),
            only_empty_cells: true,
        };
        let note = UpdateNote {
            installing: Some(version(installing)),
            draft: Some(draft.clone()),
            shown: None,
        };
        save_note(dir, &note).expect("save");
        draft
    }

    /// GitHub shows two contributions on `date` and nothing else.
    fn contributions_on(app: &mut App, year: YearOption, date: &str) {
        let day = DayContribution { date: date.to_string(), count: 2, level: 1 };
        let _ = app.update(AppMessage::SyncCompleted(Ok(ContributionsResponse {
            username: "octocat".to_string(),
            year: year.as_api_string(),
            source: ContributionsSource::Graphql,
            includes_private: false,
            is_estimated_count: false,
            total_contributions: 2,
            days: BTreeMap::from([(date.to_string(), day)]),
        })));
    }

    #[test]
    fn days_painted_on_contributions_come_back_as_they_were_seen() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = booted(dir.path(), host(&url).0);
        let (year, painted) = paint(&mut app);
        app.sync_username_input = "octocat".to_string();
        let _ = app.update(AppMessage::ToggleOnlyEmptyCells);
        let taken = painted.keys().next().expect("a day").clone();
        contributions_on(&mut app, year, &taken);
        assert_eq!(app.heatmap_grid.total_planned, 53, "as the person sees it");
        assert_eq!(download(&mut app), 1);

        let (mut next, _) = App::boot_with(services_in(dir.path()), Some(host(&url).0));
        assert!(!next.only_empty_cells);
        settle(&mut next);
        next.sync_username_input = "octocat".to_string();
        contributions_on(&mut next, year, &taken);
        assert_eq!(next.draft_counts, painted);
        assert_eq!(next.heatmap_grid.total_planned, 53);
    }

    #[test]
    fn the_start_loads_the_year_of_the_restored_days() {
        let dir = folder();
        let draft = handed_over(dir.path(), "999.0.0");
        let (app, _) = App::boot_with(services_in(dir.path()), None);
        let asked = app.boot_fetch(&gh_account(Some("octocat"))).expect("a fetch");
        assert_eq!(asked.target_year, draft.year);

        // With nothing handed over it is this year, as before.
        let (app, _) = App::boot_with(services_in(folder().path()), None);
        let asked = app.boot_fetch(&gh_account(Some("octocat"))).expect("a fetch");
        assert_eq!(asked.target_year, YearOption::Specific(app.today.year()));
    }

    #[test]
    fn the_version_being_installed_leaves_the_note_once_the_boot_screen_is_down() {
        for with_host in [true, false] {
            let dir = folder();
            let draft = handed_over(dir.path(), "999.0.0");
            let (url, _) = serve(SETUP);
            let host = with_host.then(|| host(&url).0);
            let (mut app, _) = App::boot_with(services_in(dir.path()), host);
            let _ = app.update(AppMessage::RepoConfigLoaded(Err("io err".to_string())));
            // A version that does not get this far says the same at its next start.
            let note = load_note(dir.path());
            assert_eq!(note.draft, Some(draft.clone()), "host: {with_host}");
            assert_eq!(note.installing, Some(version("999.0.0")), "host: {with_host}");
            assert_eq!(app.draft_counts, draft.counts, "host: {with_host}");

            let _ = app.update(AppMessage::AccountStatusLoaded(gh_account(None)));
            let note = load_note(dir.path());
            assert_eq!(note.installing, None, "host: {with_host}");
            assert_eq!(note.draft, Some(draft.clone()), "host: {with_host}");
            assert_eq!(app.draft_counts, draft.counts, "host: {with_host}");
        }
    }

    /// Holds the file as another program would, letting others do what `share` says.
    #[cfg(windows)]
    fn hold(file: &Path, share: u32) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(share).open(file).expect("hold")
    }

    /// Others may read the file, and neither replace nor delete it.
    #[cfg(windows)]
    const READ_ONLY_SHARE: u32 = 1;
    /// Others may replace or delete the file, but not read it: as a lock that ends between a
    /// read and the write that follows it.
    #[cfg(windows)]
    const NO_READ_SHARE: u32 = 4;

    #[cfg(windows)]
    #[test]
    fn a_note_that_cannot_be_saved_once_the_app_is_shown_keeps_its_days() {
        let dir = folder();
        let draft = handed_over(dir.path(), "999.0.0");
        let file = dir.path().join(NOTE_FILE);
        // Such a file is read and deleted, but not replaced.
        let mut permissions = std::fs::metadata(&file).expect("note").permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions).expect("read only");

        let (mut app, _) = App::boot_with(services_in(dir.path()), None);
        settle(&mut app);
        assert_eq!(load_note(dir.path()).draft, Some(draft));
        assert_eq!(app.draft_counts.len(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn the_day_the_card_was_shown_is_saved_beside_the_painted_days() {
        let dir = folder();
        let draft = handed_over(dir.path(), "0.0.1");
        let file = dir.path().join(NOTE_FILE);
        let (url, _) = serve(SETUP);
        let held = hold(&file, READ_ONLY_SHARE);
        let mut app = booted(dir.path(), host(&url).0);
        drop(held);

        send(&mut app, found());
        let note = load_note(dir.path());
        assert_eq!(note.draft, Some(draft));
        assert_eq!(note.shown, Some((version("9.9.9"), app.today)));
    }

    #[cfg(windows)]
    #[test]
    fn installing_does_not_bring_taken_days_back() {
        let dir = folder();
        handed_over(dir.path(), "0.0.1");
        let file = dir.path().join(NOTE_FILE);
        let (url, _) = serve(SETUP);
        let held = hold(&file, READ_ONLY_SHARE);
        let mut app = booted(dir.path(), host(&url).0);
        // Still held when the card opens, so that only the hand-over can leave the days out.
        send(&mut app, found());
        drop(held);
        assert!(load_note(dir.path()).draft.is_some(), "the file still has them");

        // Committed or cleared by now.
        app.draft_counts.clear();
        tick_frames(&mut app, 45);
        assert_eq!(send(&mut app, Message::Start), 1);
        let note = load_note(dir.path());
        assert_eq!((note.installing, note.draft), (Some(version("9.9.9")), None));
    }

    // ---- a copy opened while the installer waits ----------------------------------------

    fn close(app: &mut App) {
        let _ = app.update(AppMessage::CloseRequested(iced::window::Id::unique()));
    }

    #[cfg(windows)]
    #[test]
    fn a_copy_closed_while_the_installer_waits_keeps_its_days_for_it() {
        for with_host in [true, false] {
            let dir = folder();
            let mut draft = handed_over(dir.path(), "999.0.0");
            let setup = dir.path().join(SETUP_FILE);
            std::fs::write(&setup, "the waiting installer").expect("write");
            // A running exe can be read, and neither written nor deleted.
            let held = hold(&setup, READ_ONLY_SHARE);
            let (url, _) = serve(SETUP);
            let host = with_host.then(|| host(&url).0);
            let (mut app, _) = App::boot_with(services_in(dir.path()), host);

            // Closed under the boot screen: the file still has them.
            close(&mut app);
            assert_eq!(load_note(dir.path()).draft, Some(draft.clone()), "host: {with_host}");

            settle(&mut app);
            let note = load_note(dir.path());
            assert_eq!(note.draft, Some(draft.clone()), "they stay, host: {with_host}");
            assert_eq!(note.installing, Some(version("999.0.0")), "host: {with_host}");
            let at_start = draft.clone();
            let extra = format!("{}-08-08", last_year());
            app.draft_counts.insert(extra.clone(), 9);
            draft.counts.insert(extra, 9);
            app.only_empty_cells = false;
            draft.only_empty_cells = false;

            app.session.activity_start(ActivityKind::Push);
            close(&mut app);
            let stays = load_note(dir.path()).draft;
            assert_eq!(stays, Some(at_start), "the app stays, host: {with_host}");
            app.session.activity_end(ActivityKind::Push, true);

            close(&mut app);
            let note = load_note(dir.path());
            assert_eq!(note.installing, Some(version("999.0.0")), "host: {with_host}");
            assert_eq!(note.draft, Some(draft), "host: {with_host}");
            drop(held);
        }
    }

    #[test]
    fn closing_without_a_waiting_installer_keeps_the_paint_for_the_next_start() {
        let dir = folder();
        handed_over(dir.path(), "999.0.0");
        let (url, _) = serve(SETUP);
        let mut app = booted(dir.path(), host(&url).0);
        // The installer has given up and gone: its file can be deleted.
        std::fs::write(dir.path().join(SETUP_FILE), "left behind").expect("write");
        close(&mut app);
        let note = load_note(dir.path());
        assert_eq!(note.installing, None, "nothing is waited for any more");
        assert_eq!(note.draft.expect("kept").counts, app.draft_counts);

        // No update under way at all.
        let dir = folder();
        let mut app = booted(dir.path(), host(&url).0);
        let (_, painted) = paint(&mut app);
        close(&mut app);
        let note = load_note(dir.path());
        assert_eq!(note.installing, None);
        assert_eq!(note.draft.expect("kept").counts, painted);
    }

    /// What held the note when the app came up has let go by the time it closes: what was
    /// cleared since must not come back.
    #[cfg(windows)]
    #[test]
    fn days_that_could_not_be_taken_out_are_taken_out_when_the_app_closes() {
        for with_host in [true, false] {
            let dir = folder();
            handed_over(dir.path(), "0.0.1");
            let file = dir.path().join(NOTE_FILE);
            let (url, _) = serve(SETUP);
            let host = with_host.then(|| host(&url).0);
            let held = hold(&file, READ_ONLY_SHARE);
            let (mut app, _) = App::boot_with(services_in(dir.path()), host);
            settle(&mut app);
            drop(held);
            assert!(load_note(dir.path()).draft.is_some(), "neither saved nor deleted");

            app.draft_counts.clear();
            close(&mut app);
            let note = load_note(dir.path());
            assert_eq!((note.installing, note.draft), (None, None), "host: {with_host}");
        }
    }

    /// The same, while an installer waits for this app to close: the days are then written as
    /// they are now, and that stays.
    #[cfg(windows)]
    #[test]
    fn days_written_for_a_waiting_installer_are_not_taken_out_again() {
        let dir = folder();
        let mut draft = handed_over(dir.path(), "999.0.0");
        let setup = dir.path().join(SETUP_FILE);
        std::fs::write(&setup, "the waiting installer").expect("write");
        let installer = hold(&setup, READ_ONLY_SHARE);
        let held = hold(&dir.path().join(NOTE_FILE), READ_ONLY_SHARE);
        let (mut app, _) = App::boot_with(services_in(dir.path()), None);
        settle(&mut app);
        drop(held);

        let cleared = format!("{}-03-02", last_year());
        app.draft_counts.remove(&cleared);
        draft.counts.remove(&cleared);
        close(&mut app);
        let note = load_note(dir.path());
        assert_eq!(note.installing, Some(version("999.0.0")));
        assert_eq!(note.draft, Some(draft));
        drop(installer);
    }

    /// Nor can they be written for it: the note goes, so that the old ones do not come back.
    #[cfg(windows)]
    #[test]
    fn old_days_that_cannot_be_written_over_for_a_waiting_installer_are_deleted() {
        let dir = folder();
        handed_over(dir.path(), "999.0.0");
        let setup = dir.path().join(SETUP_FILE);
        std::fs::write(&setup, "the waiting installer").expect("write");
        let installer = hold(&setup, READ_ONLY_SHARE);
        let file = dir.path().join(NOTE_FILE);
        let held = hold(&file, READ_ONLY_SHARE);
        let (mut app, _) = App::boot_with(services_in(dir.path()), None);
        settle(&mut app);
        drop(held);
        // Such a file is deleted, but not replaced.
        let mut permissions = std::fs::metadata(&file).expect("note").permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions).expect("read only");

        app.draft_counts.clear();
        close(&mut app);
        assert!(!file.exists(), "the days would come back: {:?}", load_note(dir.path()));
        drop(installer);
    }

    // ---- a kept day that has not come ------------------------------------------------------

    /// Asks the app for a preview and hands it the answer. The days of the preview, or why it
    /// was refused.
    fn preview(app: &mut App) -> Result<BTreeSet<String>, String> {
        for action in actions(app.update(AppMessage::GeneratePreview)) {
            let Action::Output(AppMessage::PreviewCompleted(answer)) = action else { continue };
            let days = answer
                .clone()
                .map(|preview| preview.commits.into_iter().map(|commit| commit.date).collect());
            let _ = app.update(AppMessage::PreviewCompleted(answer));
            return days;
        }
        panic!("no preview was made");
    }

    fn set_of(days: &[&str]) -> BTreeSet<String> {
        days.iter().map(|day| day.to_string()).collect()
    }

    /// The app at its start, with `days` handed over to it.
    fn started_with(dir: &Path, year: i32, days: &[(&str, u32)]) -> App {
        let draft = SavedDraft {
            year: YearOption::Specific(year),
            counts: days.iter().map(|&(day, count)| (day.to_string(), count)).collect(),
            only_empty_cells: false,
        };
        save_note(dir, &UpdateNote { draft: Some(draft), ..Default::default() }).expect("save");
        let (mut app, _) = App::boot_with(services_in(dir), None);
        settle(&mut app);
        app
    }

    /// Painted further east, a day can still be tomorrow here. It waits for that day.
    #[test]
    fn a_kept_day_of_tomorrow_is_planned_only_once_that_day_comes() {
        // The real dates: a preview refuses a day after today.
        let today = chrono::Local::now().date_naive();
        let tomorrow = today.succ_opt().expect("tomorrow").to_string();
        let today_text = today.to_string();
        let dir = folder();
        let mut app =
            started_with(dir.path(), today.year(), &[(&today_text, 4), (&tomorrow, 6)]);
        // The app read the clock for itself, and midnight may have passed since.
        app.apply_today_for_test(today);
        assert_eq!(app.draft_counts.len(), 2, "both are kept");
        assert_eq!(app.heatmap_grid.total_planned, 4);
        assert_eq!(preview(&mut app), Ok(set_of(&[&today_text])));

        // Days that have passed by the real clock, so that the preview of the second one is made.
        let dir = folder();
        let mut app = started_with(dir.path(), 2025, &[("2025-06-14", 4), ("2025-06-15", 6)]);
        app.apply_today_for_test(day("2025-06-14"));
        assert_eq!(app.heatmap_grid.total_planned, 4);
        assert_eq!(preview(&mut app), Ok(set_of(&["2025-06-14"])));
        app.apply_today_for_test(day("2025-06-15"));
        assert_eq!(app.heatmap_grid.total_planned, 10);
        assert_eq!(preview(&mut app), Ok(set_of(&["2025-06-14", "2025-06-15"])));
    }

    // ---- what the start asks GitHub for ------------------------------------------------------

    /// `gh` that only notes what it was asked, and runs nothing.
    struct Asked(Seen);

    impl GhRunner for Asked {
        fn run<'a>(
            &'a self,
            args: &'a [String],
        ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
            self.0.lock().expect("asked").push(args.join(" "));
            let (message, not_found, status) = ("not run".to_string(), false, None);
            Box::pin(async move {
                Err(GhRunError { message, not_found, status, kind: GhFailure::Other })
            })
        }
    }

    #[test]
    fn the_app_asks_for_the_year_of_the_restored_days_at_start() {
        let dir = folder();
        // The year as the note has it: the new year may begin while the test runs.
        let year = handed_over(dir.path(), "999.0.0").year.as_api_string();
        let asked: Seen = Arc::default();
        let mut services = services_in(dir.path());
        Arc::get_mut(&mut services).expect("not shared yet").gh =
            GhService::with_runner(Arc::new(Asked(asked.clone())));
        let (mut app, _) = App::boot_with(services, None);
        actions(app.update(AppMessage::AccountStatusLoaded(gh_account(Some("octocat")))));

        let asked = asked.lock().expect("asked").clone();
        let first_day = format!("from={year}-01-01");
        assert!(asked.iter().any(|args| args.contains(&first_day)), "{asked:?}");
    }

    // ---- a note that stays locked --------------------------------------------------------

    #[cfg(windows)]
    #[test]
    fn a_locked_note_is_not_written_over_with_the_day_the_card_was_shown() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let mut app = booted(dir.path(), host(&url).0);
        let draft = unseen_days(dir.path());
        let held = hold(&dir.path().join(NOTE_FILE), NO_READ_SHARE);
        send(&mut app, found());
        drop(held);
        assert!(app.updates.card_open());
        assert_eq!(load_note(dir.path()).draft, Some(draft));
    }

    #[cfg(windows)]
    #[test]
    fn installing_stops_when_the_note_stays_locked() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let (host, started) = host(&url);
        let mut app = booted(dir.path(), host);
        send(&mut app, found());
        let draft = unseen_days(dir.path());
        let (_, painted) = paint(&mut app);
        let held = hold(&dir.path().join(NOTE_FILE), NO_READ_SHARE);
        tick_frames(&mut app, 45);

        assert_eq!(send(&mut app, Message::Start), 0, "the app stays open");
        drop(held);
        assert!(
            matches!(app.updates.phase(), Phase::Failed(UpdateError::Write(_))),
            "{:?}",
            app.updates.phase()
        );
        assert!(started.lock().expect("started").is_empty());
        assert!(!dir.path().join(SETUP_FILE).exists());
        assert_eq!(app.draft_counts, painted);
        let note = load_note(dir.path());
        assert_eq!((note.installing, note.draft), (None, Some(draft)));
    }

    // ---- what holds the installation, and the leaving app ---------------------------------

    #[test]
    fn an_open_folder_window_holds_the_installation() {
        let dir = folder();
        let (url, _) = serve(SETUP);
        let (host, started) = host(&url);
        let mut app = booted(dir.path(), host);
        let repo = dir.path().join("repo").to_string_lossy().into_owned();
        let _ = app.update(AppMessage::RepoConfigLoaded(Ok(sample_config_and_status(&repo, 0))));
        // The folder window's task is dropped: nothing opens.
        let _ = app.update(AppMessage::PickRepoFolder);

        assert_eq!(download(&mut app), 0);
        assert_eq!(app.updates.phase(), &Phase::Ready);
        assert!(started.lock().expect("started").is_empty());

        let closed = PickFolderResponse { path: None, error: None };
        let _ = app.update(AppMessage::FolderPicked(closed));
        assert_eq!(send(&mut app, Message::Install), 1);
    }

    #[test]
    fn nothing_starts_while_the_app_is_leaving() {
        let ready = || {
            let (mut app, _) = app_with_ready_repo_and_draft();
            app.only_empty_cells = false;
            app
        };
        let mut staying = ready();
        let _ = staying.update(AppMessage::GeneratePreview);
        assert!(staying.session.is_repo_busy(), "the message starts an operation");

        let mut leaving = ready();
        leaving.updates.leaving = true;
        let task = leaving.update(AppMessage::GeneratePreview);
        assert!(!leaving.session.is_repo_busy());
        assert_eq!(task.units(), 0);
    }

    #[test]
    fn the_app_sends_the_check_once_the_boot_screen_is_down() {
        let dir = folder();
        let (url, seen) = serve(SETUP);
        let (mut app, _) = App::boot_with(services_in(dir.path()), Some(host(&url).0));
        let _ = app.update(AppMessage::RepoConfigLoaded(Err("io err".to_string())));
        let task = app.update(AppMessage::AccountStatusLoaded(gh_account(None)));
        let said = actions(task);
        assert!(
            said.iter().any(|action| matches!(
                action,
                Action::Output(AppMessage::Update(Message::Checked(Ok(Some(_)))))
            )),
            "{said:?}"
        );
        assert_eq!(*seen.lock().expect("seen"), ["/feed"]);
    }

    #[cfg(windows)]
    #[test]
    fn an_installer_file_held_at_start_is_removed_once_the_app_is_shown() {
        for with_host in [true, false] {
            let dir = folder();
            let setup = dir.path().join(SETUP_FILE);
            std::fs::write(&setup, "ending installer").expect("write");
            let held = hold(&setup, READ_ONLY_SHARE);
            let (url, _) = serve(SETUP);
            let host = with_host.then(|| host(&url).0);
            let (mut app, _) = App::boot_with(services_in(dir.path()), host);
            drop(held);
            assert!(setup.exists(), "it could not be deleted then, host: {with_host}");
            settle(&mut app);
            assert!(!setup.exists(), "host: {with_host}");
        }
    }

    // ---- the painted days are in the file while the app runs -----------------------------

    /// The app on screen, without a host.
    fn on_screen(dir: &Path) -> App {
        let (mut app, _) = App::boot_with(services_in(dir), None);
        settle(&mut app);
        app
    }

    fn date(days_back: i64) -> String {
        let day = chrono::Local::now().date_naive() - chrono::Duration::days(days_back);
        day.format("%Y-%m-%d").to_string()
    }

    fn click(app: &mut App, day: &str) {
        let _ = app.update(AppMessage::HeatmapPaint(day.to_string(), PaintOrigin::Press));
    }

    fn erase(app: &mut App, day: &str) {
        let _ = app.update(AppMessage::HeatmapErase(day.to_string()));
    }

    fn in_file(dir: &Path) -> BTreeMap<String, u32> {
        load_note(dir).draft.map(|draft| draft.counts).unwrap_or_default()
    }

    /// The focus goes elsewhere, as to the Start menu before a shutdown.
    fn leave(app: &mut App) {
        let _ = app.update(AppMessage::WindowUnfocused);
    }

    /// The timer of unsaved days fires `seconds` from now.
    fn later(app: &mut App, seconds: u64) {
        let at = Instant::now() + Duration::from_secs(seconds);
        let _ = app.update(AppMessage::SaveDays(at));
    }

    fn errors(app: &App) -> Vec<String> {
        let all = app.toasts.items().iter();
        let errors = all.filter(|toast| toast.kind == ToastKind::Error);
        errors.map(|toast| toast.message.clone()).collect()
    }

    #[test]
    fn saved_days_outlive_a_run_that_ends_without_a_close() {
        let dir = folder();
        let draft = handed_over(dir.path(), "0.0.1");
        let app = on_screen(dir.path());
        assert_eq!(app.draft_counts, draft.counts);
        drop(app);

        let note = load_note(dir.path());
        assert_eq!((note.installing, note.draft), (None, Some(draft.clone())));
        assert_eq!(on_screen(dir.path()).draft_counts, draft.counts);
    }

    #[test]
    fn painted_days_are_saved_when_the_window_loses_the_focus() {
        let dir = folder();
        let mut app = on_screen(dir.path());
        let (one, two) = (date(1), date(2));
        click(&mut app, &one);
        click(&mut app, &two);
        assert!(!dir.path().join(NOTE_FILE).exists(), "not at once");

        leave(&mut app);
        let draft = load_note(dir.path()).draft.expect("written");
        assert_eq!(draft.counts, app.draft_counts);
        assert_eq!(draft.year, app.year_option);
        assert!(draft.only_empty_cells);

        let _ = app.update(AppMessage::ToggleOnlyEmptyCells);
        leave(&mut app);
        assert!(!load_note(dir.path()).draft.expect("written").only_empty_cells);

        erase(&mut app, &one);
        erase(&mut app, &two);
        leave(&mut app);
        assert_eq!(load_note(dir.path()).draft, None);
    }

    #[test]
    fn painted_days_are_saved_a_moment_after_the_last_change() {
        let dir = folder();
        let mut app = on_screen(dir.path());
        assert!(!app.updates.days_wait(), "nothing is painted");
        // Today: on 1 January, yesterday is not in the year on screen, which is what is cleared.
        let day = date(0);
        click(&mut app, &day);
        assert!(app.updates.days_wait());
        later(&mut app, 1);
        assert_eq!(in_file(dir.path()), BTreeMap::new());
        later(&mut app, 3);
        assert_eq!(in_file(dir.path()), app.draft_counts);
        assert!(!app.updates.days_wait());

        // Held to clear: the days go with a frame, not with a press.
        let _ = app.update(AppMessage::ClearDraftHoldStart);
        tick_frames(&mut app, 200);
        assert!(app.draft_counts.is_empty());
        assert!(app.updates.days_wait());
        later(&mut app, 60);
        assert_eq!(load_note(dir.path()).draft, None);
    }

    #[test]
    fn the_save_waits_for_a_pause_in_the_painting_but_not_for_long() {
        let start = Instant::now();
        let at = |millis: u64| start + Duration::from_millis(millis);
        let mut due = Due::changed(None, at(0));
        assert!(!due.is_due(at(1_900)));
        assert!(due.is_due(at(2_000)));
        // A change every second and a half.
        for change in 1..=6 {
            due = Due::changed(Some(due), at(change * 1_500));
            assert!(!due.is_due(at(change * 1_500 + 900)), "{change}");
        }
        assert!(due.is_due(at(10_000)), "ten seconds after the first");

        due.failed = Some(at(10_000));
        assert!(!due.is_due(at(19_900)));
        assert!(due.is_due(at(20_000)));
        let due = Due::changed(Some(due), at(12_000));
        assert!(!due.is_due(at(14_500)), "a change does not bring the next try forward");
    }

    /// The app with two painted days that the note holds, and a preview of the first.
    fn about_to_commit(dir: &Path) -> (App, String, String) {
        let mut app = synced_ready_app();
        app.services = services_in(dir);
        app.only_empty_cells = false;
        let year = app.today.year();
        let (made, left) = (format!("{year}-03-02"), format!("{year}-03-09"));
        click(&mut app, &left);
        click(&mut app, &made);
        preview_of(&mut app, &made);
        (app, made, left)
    }

    /// The preview that would commit the painted day `made` alone.
    fn preview_of(app: &mut App, made: &str) {
        let _ = app.update(AppMessage::GeneratePreview);
        let commit = PlannedCommit {
            date: made.to_string(),
            ..sample_preview_with_commit().commits[0].clone()
        };
        let preview = PreviewResponse {
            total_commits: 1,
            commits: vec![commit],
            ..sample_preview_with_commit()
        };
        let _ = app.update(AppMessage::PreviewCompleted(Ok(preview)));
    }

    fn creating(app: &App) -> bool {
        app.session.running_activity() == Some(ActivityKind::Execute)
    }

    #[test]
    fn the_days_of_a_batch_leave_the_note_before_its_commits_are_made() {
        let dir = folder();
        let (mut app, made, left) = about_to_commit(dir.path());
        leave(&mut app);
        assert_eq!(in_file(dir.path()).len(), 2);

        let _ = app.update(AppMessage::ExecuteCommits);
        assert!(creating(&app));
        assert_eq!(in_file(dir.path()), BTreeMap::from([(left.clone(), 4)]));

        // Nothing is written while they are made, though the day is still painted.
        leave(&mut app);
        later(&mut app, 60);
        assert_eq!(in_file(dir.path()), BTreeMap::from([(left.clone(), 4)]));

        // They were not made: what is painted is written again.
        let _ = app.update(AppMessage::ExecuteCommitsCompleted(Err("no".to_string())));
        later(&mut app, 60);
        assert_eq!(in_file(dir.path()), BTreeMap::from([(left, 4), (made, 4)]));
    }

    #[cfg(windows)]
    #[test]
    fn commits_wait_while_the_note_holds_their_days_and_cannot_be_changed() {
        let dir = folder();
        let (mut app, made, _) = about_to_commit(dir.path());
        leave(&mut app);
        let held = hold(&dir.path().join(NOTE_FILE), READ_ONLY_SHARE);
        let _ = app.update(AppMessage::ExecuteCommits);
        assert!(!creating(&app));
        assert!(app.draft_counts.contains_key(&made));
        let said = errors(&app);
        assert!(said.iter().any(|words| words.contains(NOTE_FILE)), "{said:?}");
        drop(held);

        let _ = app.update(AppMessage::ExecuteCommits);
        assert!(creating(&app), "the file is free again");
        assert!(!in_file(dir.path()).contains_key(&made));
    }

    #[cfg(windows)]
    #[test]
    fn a_held_note_without_days_of_the_batch_does_not_stop_the_commits() {
        let dir = folder();
        let mut app = synced_ready_app();
        app.services = services_in(dir.path());
        app.only_empty_cells = false;
        let year = app.today.year();
        let (made, left) = (format!("{year}-03-02"), format!("{year}-03-09"));
        click(&mut app, &left);
        leave(&mut app);
        click(&mut app, &made);
        preview_of(&mut app, &made);
        let held = hold(&dir.path().join(NOTE_FILE), READ_ONLY_SHARE);
        let _ = app.update(AppMessage::ExecuteCommits);
        assert!(creating(&app));
        drop(held);
    }

    #[cfg(windows)]
    #[test]
    fn days_of_a_note_that_was_locked_at_the_start_are_painted_before_it_is_written() {
        let dir = folder();
        let old = handed_over(dir.path(), "0.0.1");
        let held = hold(&dir.path().join(NOTE_FILE), NO_READ_SHARE);
        let mut app = on_screen(dir.path());
        assert!(app.draft_counts.is_empty());
        let new = date(1);
        click(&mut app, &new);

        later(&mut app, 3);
        later(&mut app, 30);
        leave(&mut app);
        assert_eq!(errors(&app).len(), 1, "said once: {:?}", errors(&app));
        drop(held);
        assert_eq!(load_note(dir.path()).draft, Some(old.clone()), "not written over");

        leave(&mut app);
        let mut both = old.counts.clone();
        both.insert(new, 4);
        assert_eq!(app.draft_counts, both);
        assert_eq!(in_file(dir.path()), both);
    }

    #[test]
    fn a_save_that_fails_is_said_once_until_one_works_again() {
        let dir = folder();
        let mut app = on_screen(dir.path());
        let file = dir.path().join(NOTE_FILE);
        // A folder in its place: it can be neither read nor written.
        std::fs::create_dir(&file).expect("folder");
        let dismiss = |app: &mut App| {
            let shown: Vec<u64> = app.toasts.items().iter().map(|toast| toast.id).collect();
            shown.into_iter().for_each(|id| assert!(app.toasts.dismiss(id)));
        };
        click(&mut app, &date(1));
        leave(&mut app);
        assert_eq!(errors(&app).len(), 1, "{:?}", errors(&app));
        dismiss(&mut app);
        click(&mut app, &date(2));
        leave(&mut app);
        later(&mut app, 30);
        assert_eq!(errors(&app), Vec::<String>::new(), "said already");
        assert!(app.updates.days_wait(), "tried again later");

        std::fs::remove_dir(&file).expect("free");
        later(&mut app, 60);
        assert_eq!(in_file(dir.path()), app.draft_counts);
        std::fs::remove_file(&file).expect("free");
        std::fs::create_dir(&file).expect("folder");
        click(&mut app, &date(3));
        leave(&mut app);
        assert_eq!(errors(&app).len(), 1, "a new failure: {:?}", errors(&app));
    }

    #[test]
    fn a_close_that_cannot_save_the_days_keeps_the_window_once() {
        let dir = folder();
        let mut app = on_screen(dir.path());
        std::fs::create_dir(dir.path().join(NOTE_FILE)).expect("folder");
        click(&mut app, &date(1));
        let id = iced::window::Id::unique();
        let task = app.update(AppMessage::CloseRequested(id));
        assert_eq!(task.units(), 0, "the window stays");
        let said = errors(&app);
        assert!(said.len() == 1 && said[0].contains(NOTE_FILE), "{said:?}");
        let task = app.update(AppMessage::CloseRequested(id));
        assert_eq!(task.units(), 1, "the second press leaves");
    }

    /// What the first press said was about the days painted by then.
    #[test]
    fn a_close_after_more_painting_is_held_again() {
        let dir = folder();
        let mut app = on_screen(dir.path());
        std::fs::create_dir(dir.path().join(NOTE_FILE)).expect("folder");
        click(&mut app, &date(1));
        let id = iced::window::Id::unique();
        assert_eq!(app.update(AppMessage::CloseRequested(id)).units(), 0, "held");
        click(&mut app, &date(2));
        later(&mut app, 60);
        assert_eq!(app.update(AppMessage::CloseRequested(id)).units(), 0, "held for the new day");
        assert_eq!(app.update(AppMessage::CloseRequested(id)).units(), 1, "the next press leaves");
    }

    // ---- never write over what may not have been read ------------------------------------

    #[test]
    fn a_note_with_nothing_to_hand_over_is_not_saved_at_start() {
        let dir = folder();
        let file = dir.path().join(NOTE_FILE);
        let start = || settle(&mut App::boot_with(services_in(dir.path()), None).0);
        start();
        assert!(!file.exists());
        // `load_note` answers an empty note for these too, so they stay as they are.
        for text in ["{ broken", r#"{"shown":["9.9.9","2026-01-01"]}"#] {
            std::fs::write(&file, text).expect("write");
            start();
            assert_eq!(std::fs::read_to_string(&file).expect("read"), text);
        }
    }

    /// A note that holds painted days this run has not seen, as after a locked file.
    fn unseen_days(dir: &Path) -> SavedDraft {
        let draft = SavedDraft {
            year: YearOption::Specific(2025),
            counts: BTreeMap::from([("2025-02-02".to_string(), 7)]),
            only_empty_cells: true,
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
            let mut both = painted;
            both.extend(unseen.counts);
            let both = SavedDraft { year, counts: both, only_empty_cells: true };
            assert_eq!(kept, both, "refused: {refusal:?}");
        }
    }

    #[test]
    fn painted_days_survive_an_ordinary_close() {
        for with_host in [true, false] {
            let dir = folder();
            let (url, _) = serve(SETUP);
            let start = || {
                let (mut app, _) =
                    App::boot_with(services_in(dir.path()), with_host.then(|| host(&url).0));
                settle(&mut app);
                app
            };
            let mut app = start();
            let (year, painted) = paint(&mut app);
            close(&mut app);
            let mut next = start();
            let found = (next.year_option, &next.draft_counts);
            assert_eq!(found, (year, &painted), "host: {with_host}");

            // Cleared and closed again: no file may still hold the old days.
            next.draft_counts.clear();
            close(&mut next);
            assert!(start().draft_counts.is_empty(), "host: {with_host}");
        }
    }

    /// The note could not be emptied when the app came up. It is tried again before the days
    /// become commits: an app that ends without closing would else paint them again.
    #[cfg(windows)]
    #[test]
    fn days_about_to_become_commits_are_taken_out_of_the_note_first() {
        let dir = folder();
        let draft = handed_over(dir.path(), "0.0.1");
        let held = hold(&dir.path().join(NOTE_FILE), READ_ONLY_SHARE);
        let (mut app, _) = App::boot_with(services_in(dir.path()), None);
        let ready = sample_config_and_status(r"C:\ContribFillerTests\default-repo", 0);
        let _ = app.update(AppMessage::RepoConfigLoaded(Ok(ready)));
        let _ = app.update(AppMessage::AccountStatusLoaded(gh_account(None)));
        tick_frames(&mut app, 45);
        drop(held);
        assert!(load_note(dir.path()).draft.is_some(), "neither saved nor deleted");

        app.only_empty_cells = false;
        let (day, count) = draft.counts.into_iter().next().expect("a day");
        app.draft_counts.clear();
        execute_through_preview(&mut app, "b1", &day, count);
        assert_eq!(load_note(dir.path()).draft, None);
    }

    /// Two days of last year in the note, the app started while another program kept it from
    /// being read, and one more day painted since.
    #[cfg(windows)]
    fn started_past_a_locked_note(dir: &Path) -> (App, SavedDraft, String) {
        let old = handed_over(dir, "0.0.1");
        let held = hold(&dir.join(NOTE_FILE), NO_READ_SHARE);
        let (mut app, _) = App::boot_with(services_in(dir), None);
        settle(&mut app);
        drop(held);
        assert!(app.draft_counts.is_empty(), "the days were not read");
        assert_eq!(load_note(dir).draft.as_ref(), Some(&old), "still in the file");
        let new = format!("{}-07-09", last_year());
        app.draft_counts.insert(new.clone(), 5);
        (app, old, new)
    }

    #[cfg(windows)]
    #[test]
    fn a_close_keeps_days_that_could_not_be_read_at_the_start() {
        let dir = folder();
        let (mut app, old, new) = started_past_a_locked_note(dir.path());
        close(&mut app);
        let mut both = old.counts.clone();
        both.insert(new, 5);
        assert_eq!(load_note(dir.path()).draft.map(|draft| draft.counts), Some(both));
    }

    #[cfg(windows)]
    #[test]
    fn a_close_leaves_a_note_that_still_cannot_be_read() {
        let dir = folder();
        let (mut app, old, _) = started_past_a_locked_note(dir.path());
        let held = hold(&dir.path().join(NOTE_FILE), NO_READ_SHARE);
        close(&mut app);
        drop(held);
        assert_eq!(load_note(dir.path()).draft, Some(old));
    }
}
