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
    load_note, remove_note, save_note, try_load_note, SavedDraft, UpdateClient, UpdateError,
    UpdateNote, VerifiedSetup, Version,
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
    // /NCRC: NSIS's own check can show a window despite /S, and minisign has checked every byte.
    command.args(["/S", "/NCRC", "/UPDATE"]);
    command
}

/// What the last run left, read once at start. The file stays as it is until the app is on
/// screen, so that a version that does not get that far loses nothing.
pub fn read_note(storage_dir: &Path, today: NaiveDate) -> UpdateNote {
    let mut note = load_note(storage_dir);
    remove_setup(storage_dir);
    note.draft = note.draft.map(|draft| paintable(draft, today));
    note
}

/// Takes the painted days and the version being installed out of the file, so that they are used
/// once. When it cannot be saved it goes altogether: deleting works on a full disk too. `false`
/// when neither worked, and they are still in it.
pub fn take_days(storage_dir: &Path, shown: Option<(Version, NaiveDate)>) -> bool {
    save_note(storage_dir, &UpdateNote { shown, ..Default::default() }).is_ok()
        || remove_note(storage_dir).is_ok()
}

/// Deletes the downloaded installer. `false` when it is there and stays, as while it runs.
pub fn remove_setup(storage_dir: &Path) -> bool {
    match std::fs::remove_file(storage_dir.join(SETUP_FILE)) {
        Ok(()) => true,
        Err(err) => err.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Writes the painted days back for an installer that waits for this app to close. `false` when
/// the file cannot be written.
pub fn keep_for_installer(
    storage_dir: &Path,
    installing: Version,
    draft: Option<SavedDraft>,
    shown: Option<(Version, NaiveDate)>,
) -> bool {
    save_note(storage_dir, &UpdateNote { installing: Some(installing), draft, shown }).is_ok()
}

/// The file says nothing about today. A year that has not come becomes this one, and days that
/// cannot have been painted are dropped. One day after today stays, as "today" may have been
/// painted further east. Days of other years stay: a draft holds every year that was painted, and
/// only the viewed one is drawn and committed.
fn paintable(mut draft: SavedDraft, today: NaiveDate) -> SavedDraft {
    if matches!(draft.year, YearOption::Specific(year) if year > today.year()) {
        draft.year = YearOption::Specific(today.year());
    }
    let last = today.succ_opt().unwrap_or(today).format("%Y-%m-%d").to_string();
    draft.counts.retain(|day, _| *day <= last);
    draft
}

/// Saves when the card was shown, and leaves the rest of the note as it is now. `taken` says that
/// this run holds the painted days: they are not written back, even if the file still has them.
pub fn remember_shown(storage_dir: &Path, shown: (Version, NaiveDate), taken: bool) {
    // Written over a file that could not be read, this would lose what it holds.
    let Ok(mut note) = try_load_note(storage_dir) else { return };
    if taken {
        note.draft = None;
        note.installing = None;
    }
    note.shown = Some(shown);
    // Not saved, the card opens once more at the next start.
    let _ = save_note(storage_dir, &note);
}

/// What a hand-over that failed leaves to be known besides its error.
#[derive(Debug, Default)]
pub struct Left {
    /// The days of this run, written for an installer that did not start, could not be taken out
    /// again.
    pub days_in_file: bool,
    /// Another program holds the installer's file, so it could not be written.
    pub setup_in_use: bool,
}

/// `ERROR_SHARING_VIOLATION` of Windows.
const SHARING_VIOLATION: i32 = 32;

/// Writes the installer and the note, then starts the installer. A step that fails undoes the ones
/// before it. `note_was_read` says whether this run holds the painted days or the version in the
/// file; if not, the file may hold days nobody has seen, and they go along.
pub fn hand_over(
    host: &Host,
    storage_dir: &Path,
    setup: &VerifiedSetup,
    draft: Option<SavedDraft>,
    shown: Option<(Version, NaiveDate)>,
    note_was_read: bool,
    left: &mut Left,
) -> Result<(), UpdateError> {
    let file = storage_dir.join(SETUP_FILE);
    let failed = |error: UpdateError| {
        // A full disk leaves half a file.
        let _ = std::fs::remove_file(&file);
        Err(error)
    };
    if let Err(err) = std::fs::create_dir_all(storage_dir).and_then(|()| setup.write_to(&file)) {
        left.setup_in_use = cfg!(windows) && err.raw_os_error() == Some(SHARING_VIOLATION);
        return failed(UpdateError::Write(err.to_string()));
    }
    let unseen = if note_was_read {
        None
    } else {
        match try_load_note(storage_dir) {
            Ok(note) => note.draft,
            // Days nobody has seen may be in it, and would be written over.
            Err(err) => return failed(UpdateError::Write(err.to_string())),
        }
    };
    let note = UpdateNote {
        installing: Some(setup.version()),
        draft: together(unseen.clone(), draft),
        shown,
    };
    if let Err(err) = save_note(storage_dir, &note) {
        return failed(UpdateError::Write(err));
    }
    if let Err(err) = (host.start)(&file) {
        match unseen {
            // Never on screen: they stay, whether or not this is written.
            Some(draft) => {
                let note = UpdateNote { installing: None, draft: Some(draft), shown };
                let _ = save_note(storage_dir, &note);
            }
            None => left.days_in_file = !take_days(storage_dir, shown),
        }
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
    Some(SavedDraft { counts, ..now.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_is_told_to_update_without_windows() {
        let command = setup_command(Path::new("update-setup.exe"));
        assert_eq!(command.get_program(), "update-setup.exe");
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["/S", "/NCRC", "/UPDATE"]);
    }

    #[test]
    fn a_build_runs_as_the_version_of_its_crate() {
        assert_eq!(running_version().to_string(), env!("CARGO_PKG_VERSION"));
    }
}
