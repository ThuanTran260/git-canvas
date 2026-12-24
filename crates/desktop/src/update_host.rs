//! What the update takes from this machine: the installed copy, the note handed from one run to
//! the next, and the installer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use chrono::{Datelike, NaiveDate};
use git_canvas_core::calendar::YearOption;
use git_canvas_core::services::is_same_dir;
use git_canvas_core::update::{
    load_note, save_note, SavedDraft, UpdateClient, UpdateError, UpdateNote, VerifiedSetup,
    Version,
};

/// Ends the storage folder, the mutex and the registry key of a rehearsal build, so that it never
/// meets a real installation.
pub const NAME_SUFFIX: &str =
    if cfg!(feature = "update-rehearsal") { "-rehearsal" } else { "" };

/// The downloaded installer, in the storage folder.
const SETUP_FILE: &str = "update-setup.exe";

/// The version a rehearsal says it is, so that the same source can play the old and the new one.
#[cfg(feature = "update-rehearsal")]
const REHEARSAL_VERSION: Option<&str> = option_env!("UPDATE_REHEARSAL_VERSION");
#[cfg(not(feature = "update-rehearsal"))]
const REHEARSAL_VERSION: Option<&str> = None;

/// Starts the verified installer, which replaces the app once it has closed.
pub type Start = dyn Fn(&Path) -> std::io::Result<()> + Send + Sync;

/// What an update needs that a test replaces.
#[derive(Clone)]
pub struct Host {
    pub client: UpdateClient,
    pub start: Arc<Start>,
}

/// `None` in portable and debug builds, which send no request.
pub fn detect() -> Option<Host> {
    if cfg!(debug_assertions) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    if !is_installed_copy(exe.parent()?, install_dir().as_deref()) {
        return None;
    }
    Some(Host { client: client()?, start: Arc::new(|setup| setup_command(setup).spawn().map(drop)) })
}

pub fn running_version() -> Version {
    Version::parse(REHEARSAL_VERSION.unwrap_or(env!("CARGO_PKG_VERSION")))
        .expect("the version is three numbers")
}

/// Whether this exe is the one the installer put in place.
pub fn is_installed_copy(exe_dir: &Path, install_dir: Option<&Path>) -> bool {
    install_dir.is_some_and(|dir| is_same_dir(exe_dir, dir))
}

#[cfg(windows)]
fn install_dir() -> Option<PathBuf> {
    // The key `packaging/installer.nsi` writes.
    windows_registry::CURRENT_USER
        .open(format!(r"Software\GitHubContributionFiller{NAME_SUFFIX}"))
        .and_then(|key| key.get_string("InstallDir"))
        .ok()
        .map(PathBuf::from)
}

#[cfg(not(windows))]
fn install_dir() -> Option<PathBuf> {
    None
}

#[cfg(not(feature = "update-rehearsal"))]
fn client() -> Option<UpdateClient> {
    UpdateClient::github().ok().flatten()
}

/// A server on this machine and a test key, from the environment.
#[cfg(feature = "update-rehearsal")]
fn client() -> Option<UpdateClient> {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    UpdateClient::new(
        var("UPDATE_REHEARSAL_FEED")?,
        var("UPDATE_REHEARSAL_FILES")?,
        vec![var("UPDATE_REHEARSAL_KEY")?],
        std::time::Duration::from_secs(30),
        false,
    )
    .ok()
}

fn setup_command(setup: &Path) -> Command {
    let mut command = Command::new(setup);
    command.args(["/S", "/UPDATE"]);
    command
}

/// What the last run left, read once at start. The painted days and the version being installed
/// are taken out of the file, so that they are used once.
pub fn take_note(storage_dir: &Path, today: NaiveDate) -> UpdateNote {
    let mut note = load_note(storage_dir);
    // Left by an update. While the installer that started the app still runs, this fails.
    let _ = std::fs::remove_file(storage_dir.join(SETUP_FILE));
    // `load_note` answers an empty note also for a file it could not read: never write over that.
    if note.draft.is_some() || note.installing.is_some() {
        let _ = save_note(storage_dir, &UpdateNote { shown: note.shown, ..Default::default() });
    }
    note.draft = note.draft.map(|draft| paintable(draft, today));
    note
}

/// The file says nothing about today. A year that has not come becomes this one, and days after
/// today are dropped, as neither can be painted. Days of other years stay: a draft holds every year
/// that was painted, and only the viewed one is drawn and committed.
fn paintable(mut draft: SavedDraft, today: NaiveDate) -> SavedDraft {
    if matches!(draft.year, YearOption::Specific(year) if year > today.year()) {
        draft.year = YearOption::Specific(today.year());
    }
    let last = today.format("%Y-%m-%d").to_string();
    draft.counts.retain(|day, _| *day <= last);
    draft
}

/// Saves when the card was shown, and leaves the rest of the note as it is now.
pub fn remember_shown(storage_dir: &Path, shown: (Version, NaiveDate)) {
    let mut note = load_note(storage_dir);
    note.shown = Some(shown);
    // Not saved, the card opens once more at the next start.
    let _ = save_note(storage_dir, &note);
}

/// Writes the installer and the note, then starts the installer. A step that fails undoes the ones
/// before it. `note_was_read` says whether the start of this run saw painted days or a version in
/// the file; if not, the file may hold days nobody has seen, and they go along.
pub fn hand_over(
    host: &Host,
    storage_dir: &Path,
    setup: &VerifiedSetup,
    draft: Option<SavedDraft>,
    shown: Option<(Version, NaiveDate)>,
    note_was_read: bool,
) -> Result<(), UpdateError> {
    let file = storage_dir.join(SETUP_FILE);
    let failed = |error: UpdateError| {
        // A full disk leaves half a file.
        let _ = std::fs::remove_file(&file);
        Err(error)
    };
    if let Err(err) = std::fs::create_dir_all(storage_dir).and_then(|()| setup.write_to(&file)) {
        return failed(UpdateError::Write(err.to_string()));
    }
    let unseen = if note_was_read { None } else { load_note(storage_dir).draft };
    let note = UpdateNote {
        installing: Some(setup.version()),
        draft: together(unseen.clone(), draft),
        shown,
    };
    if let Err(err) = save_note(storage_dir, &note) {
        return failed(UpdateError::Write(err));
    }
    if let Err(err) = (host.start)(&file) {
        let _ = save_note(storage_dir, &UpdateNote { installing: None, draft: unseen, shown });
        return failed(UpdateError::Start(err.to_string()));
    }
    Ok(())
}

/// The days of both, those of `now` winning, under the year of `now`.
fn together(before: Option<SavedDraft>, now: Option<SavedDraft>) -> Option<SavedDraft> {
    let (Some(before), Some(now)) = (&before, &now) else {
        return now.or(before);
    };
    let mut counts: BTreeMap<String, u32> = before.counts.clone();
    counts.extend(now.counts.clone());
    Some(SavedDraft { year: now.year, counts })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_is_told_to_update_without_windows() {
        let command = setup_command(Path::new("update-setup.exe"));
        assert_eq!(command.get_program(), "update-setup.exe");
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["/S", "/UPDATE"]);
    }

    #[test]
    fn a_build_runs_as_the_version_of_its_crate() {
        assert_eq!(running_version().to_string(), env!("CARGO_PKG_VERSION"));
    }
}
