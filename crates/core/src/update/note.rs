//! `.tool-update.json`: what one run of the app hands over to the next around an update.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use chrono::NaiveDate;
use serde::Serialize;
use serde_json::Value;

use super::Version;
use crate::calendar::{parse_date, YearOption};
use crate::draft::MAX_PLANNED_COUNT;
use crate::storage::{backup_corrupt_file, write_file_atomic};
use crate::tf;

const FILE_NAME: &str = ".tool-update.json";

/// Where the note is, for a message that names it.
pub fn note_path(storage_dir: &Path) -> std::path::PathBuf {
    storage_dir.join(FILE_NAME)
}
/// A virus scanner or a backup tool can hold the file for a moment.
const MAX_READ_RETRIES: usize = 5;
const READ_RETRY_WAIT: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateNote {
    /// The version whose installer was started.
    pub installing: Option<Version>,
    /// Days painted and not committed when the app closed for it.
    pub draft: Option<SavedDraft>,
    /// The day the card was last shown, and for which version.
    pub shown: Option<(Version, NaiveDate)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedDraft {
    pub year: YearOption,
    pub counts: BTreeMap<String, u32>,
    /// The switch "Empty days only", which decides what of the days is drawn and committed.
    pub only_empty_cells: bool,
}

#[derive(Serialize)]
struct StoredNote {
    installing: Option<String>,
    draft: Option<StoredDraft>,
    shown: Option<(String, String)>,
}

#[derive(Serialize)]
struct StoredDraft {
    year: String,
    counts: BTreeMap<String, u32>,
    only_empty_cells: bool,
}

/// Never fails: a note that is missing, stays locked or cannot be understood is an empty one.
pub fn load_note(storage_dir: &Path) -> UpdateNote {
    try_load_note(storage_dir).unwrap_or_default()
}

/// As `load_note`, but an error when the file is there and could not be read, so that a caller
/// that means to write does not take it for no file. A note that cannot be understood is copied
/// to `.tool-update.json.corrupt-<time>` and is an empty one; an error when the copy fails.
pub fn try_load_note(storage_dir: &Path) -> std::io::Result<UpdateNote> {
    let file = storage_dir.join(FILE_NAME);
    let bytes = match read_past_a_lock(&file) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(UpdateNote::default()),
        Err(err) => return Err(err),
    };
    match serde_json::from_slice(&bytes).ok().and_then(|stored| note_from(&stored)) {
        Some(note) => Ok(note),
        None => backup_corrupt_file(&file, &bytes).map(|()| UpdateNote::default()),
    }
}

/// The bytes of `file`, trying again while something else holds it. A missing file answers at once.
fn read_past_a_lock(file: &Path) -> std::io::Result<Vec<u8>> {
    for _ in 0..MAX_READ_RETRIES {
        match std::fs::read(file) {
            Err(err) if is_locked(&err) => std::thread::sleep(READ_RETRY_WAIT),
            result => return result,
        }
    }
    std::fs::read(file)
}

/// What `storage.rs` retries its rename on: access denied, sharing and lock violations.
fn is_locked(err: &std::io::Error) -> bool {
    matches!(err.kind(), ErrorKind::PermissionDenied | ErrorKind::WouldBlock)
        || matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

/// Each field stands for itself: a bad `installing` or `shown` is left out alone. Only a draft
/// whose year cannot be read makes the whole note unreadable.
fn note_from(stored: &Value) -> Option<UpdateNote> {
    let stored = stored.as_object()?;
    let draft = match stored.get("draft") {
        None | Some(Value::Null) => None,
        Some(draft) => Some(draft_from(draft)?),
    };
    Some(UpdateNote {
        installing: stored.get("installing").and_then(Value::as_str).and_then(Version::parse),
        draft,
        shown: stored.get("shown").and_then(shown_from),
    })
}

fn shown_from(shown: &Value) -> Option<(Version, NaiveDate)> {
    match shown.as_array()?.as_slice() {
        [version, day] => Some((Version::parse(version.as_str()?)?, parse_date(day.as_str()?)?)),
        _ => None,
    }
}

/// `None` when the year cannot be read. A day that cannot be painted is left out on its own: the
/// painted days are the person's work, so one damaged entry does not cost the others.
fn draft_from(draft: &Value) -> Option<SavedDraft> {
    let year = year_from(draft.get("year")?.as_str()?)?;
    let counts = draft
        .get("counts")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(day, count)| {
            // The same limits as painting: a real day and 1 to 50 commits.
            let count = u32::try_from(count.as_u64()?)
                .ok()
                .filter(|count| (1..=MAX_PLANNED_COUNT).contains(count))?;
            let real = parse_date(day)
                .is_some_and(|date| date.format("%Y-%m-%d").to_string() == *day);
            real.then(|| (day.clone(), count))
        })
        .collect();
    // A note without the switch means on, as the app starts with it.
    let only_empty_cells = draft.get("only_empty_cells").and_then(Value::as_bool).unwrap_or(true);
    Some(SavedDraft { year, counts, only_empty_cells })
}

/// The reverse of `YearOption::as_api_string`.
fn year_from(text: &str) -> Option<YearOption> {
    if text == YearOption::LastYear.as_api_string() {
        return Some(YearOption::LastYear);
    }
    let digits = text.len() == 4 && text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok().map(YearOption::Specific)).flatten()
}

pub fn save_note(storage_dir: &Path, note: &UpdateNote) -> Result<(), String> {
    let stored = StoredNote {
        installing: note.installing.map(|version| version.to_string()),
        draft: note.draft.as_ref().map(|draft| StoredDraft {
            year: draft.year.as_api_string(),
            counts: draft.counts.clone(),
            only_empty_cells: draft.only_empty_cells,
        }),
        shown: note.shown.map(|(version, day)| (version.to_string(), day.to_string())),
    };
    let json = serde_json::to_string_pretty(&stored)
        .map_err(|e| tf!("Không thể tuần tự hóa JSON: {e}", "Could not serialise the JSON: {e}"))?;
    write_file_atomic(&storage_dir.join(FILE_NAME), &json)
}

/// Takes the file away altogether, which works where a new one cannot be written.
pub fn remove_note(storage_dir: &Path) -> std::io::Result<()> {
    std::fs::remove_file(storage_dir.join(FILE_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn version(text: &str) -> Version {
        Version::parse(text).expect(text)
    }

    fn day(text: &str) -> NaiveDate {
        text.parse().expect(text)
    }

    #[test]
    fn a_saved_note_comes_back() {
        let dir = tempfile::tempdir().expect("temp dir");
        // The storage folder may not exist yet.
        let storage = dir.path().join("storage");
        for (year, only_empty_cells) in
            [(YearOption::LastYear, true), (YearOption::Specific(2025), false)]
        {
            let note = UpdateNote {
                installing: Some(version("1.1.0")),
                draft: Some(SavedDraft {
                    year,
                    counts: BTreeMap::from([("2025-01-02".into(), 1), ("2025-03-04".into(), 50)]),
                    only_empty_cells,
                }),
                shown: Some((version("1.1.0"), day("2026-12-24"))),
            };
            save_note(&storage, &note).expect("save");
            assert!(storage.join(".tool-update.json").is_file());
            assert_eq!(load_note(&storage), note);
        }
        save_note(&storage, &UpdateNote::default()).expect("save");
        assert_eq!(load_note(&storage), UpdateNote::default());
    }

    #[test]
    fn a_note_that_cannot_be_read_is_empty() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(load_note(dir.path()), UpdateNote::default());
        for junk in [
            &b"{"[..],
            b"[]",
            b"\xff\xfe",
            br#"{"installing":"1.1.0","draft":{"year":"soon","counts":{}}}"#,
            br#"{"installing":"1.1.0","draft":{"year":"+2025","counts":{}}}"#,
            br#"{"installing":"1.1.0","draft":{"year":2025,"counts":{}}}"#,
            br#"{"installing":"next"}"#,
            br#"{"shown":["1.1.0","yesterday"]}"#,
        ] {
            std::fs::write(dir.path().join(".tool-update.json"), junk).expect("write");
            assert_eq!(
                load_note(dir.path()),
                UpdateNote::default(),
                "{}",
                String::from_utf8_lossy(junk)
            );
        }
    }

    /// As with the settings and the history: what cannot be understood is kept beside the file,
    /// not lost to the next write.
    #[test]
    fn a_damaged_note_is_kept_aside() {
        let dir = tempfile::tempdir().expect("temp dir");
        let copies = || -> Vec<Vec<u8>> {
            std::fs::read_dir(dir.path())
                .expect("folder")
                .flatten()
                .filter(|entry| {
                    let name = entry.file_name();
                    name.to_string_lossy().starts_with(".tool-update.json.corrupt-")
                })
                .map(|entry| std::fs::read(entry.path()).expect("copy"))
                .collect()
        };
        assert_eq!(load_note(dir.path()), UpdateNote::default());
        assert!(copies().is_empty(), "there is no note");

        let half = br#"{"draft":{"year":"2026","counts":{"2026-01-01":3"#;
        std::fs::write(dir.path().join(".tool-update.json"), half).expect("write");
        assert_eq!(try_load_note(dir.path()).expect("damaged"), UpdateNote::default());
        load_note(dir.path());
        assert_eq!(copies(), [half.to_vec()], "one copy, however often it is read");

        save_note(dir.path(), &UpdateNote::default()).expect("save");
        load_note(dir.path());
        assert_eq!(copies().len(), 1);
    }

    #[test]
    fn days_that_cannot_be_painted_are_dropped() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(
            dir.path().join(".tool-update.json"),
            r#"{"draft":{"year":"2026","counts":{
                "2026-01-01":1,"2026-01-02":0,"2026-01-03":51,"2026-01-04":50,
                "2026-02-30":2,"2026-1-5":2,"soon":2}}}"#,
        )
        .expect("write");
        assert_eq!(
            load_note(dir.path()).draft,
            Some(SavedDraft {
                year: YearOption::Specific(2026),
                counts: BTreeMap::from([("2026-01-01".into(), 1), ("2026-01-04".into(), 50)]),
                only_empty_cells: true,
            })
        );
    }

    #[test]
    fn a_bad_field_does_not_take_the_painted_days_with_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let draft = Some(SavedDraft {
            year: YearOption::Specific(2026),
            counts: BTreeMap::from([("2026-01-01".into(), 3)]),
            only_empty_cells: true,
        });
        let installing = Some(version("1.1.0"));
        let shown = Some((version("1.1.0"), day("2026-12-24")));
        let good = r#""draft":{"year":"2026","counts":{"2026-01-01":3}}"#;
        for (fields, installing, shown) in [
            (r#""installing":"next","shown":["1.1.0","2026-12-24"]"#, None, shown),
            (r#""installing":"1.1.0","shown":["1.1.0","x"]"#, installing, None),
            (r#""installing":"1.1.0","shown":["1.1.0"]"#, installing, None),
            (r#""installing":5,"shown":"yesterday""#, None, None),
        ] {
            let json = format!("{{{good},{fields}}}");
            std::fs::write(dir.path().join(".tool-update.json"), &json).expect("write");
            let expected = UpdateNote { installing, draft: draft.clone(), shown };
            assert_eq!(load_note(dir.path()), expected, "{json}");
        }

        // One damaged day does not cost the others.
        std::fs::write(
            dir.path().join(".tool-update.json"),
            r#"{"draft":{"year":"2026","counts":{
                "2026-01-01":3,"2026-01-02":-1,"2026-01-03":1.5,"2026-01-04":"2",
                "2026-01-05":null,"2026-01-06":4294967297,"2026-01-07":[1]}}}"#,
        )
        .expect("write");
        assert_eq!(load_note(dir.path()).draft, draft);
    }

    #[test]
    fn a_note_without_the_switch_means_empty_days_only() {
        let dir = tempfile::tempdir().expect("temp dir");
        for (field, expected) in [
            ("", true),
            (r#","only_empty_cells":false"#, false),
            (r#","only_empty_cells":true"#, true),
            (r#","only_empty_cells":"no""#, true),
        ] {
            let json = format!(r#"{{"draft":{{"year":"2026","counts":{{}}{field}}}}}"#);
            std::fs::write(dir.path().join(".tool-update.json"), &json).expect("write");
            let draft = load_note(dir.path()).draft.expect("a draft");
            assert_eq!(draft.only_empty_cells, expected, "{json}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_stays_locked_is_not_taken_for_no_file() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join(".tool-update.json");
        assert_eq!(try_load_note(dir.path()).expect("missing"), UpdateNote::default());
        std::fs::write(&file, "{ broken").expect("write");
        assert_eq!(try_load_note(dir.path()).expect("junk"), UpdateNote::default());
        let note = UpdateNote { installing: Some(version("1.1.0")), ..UpdateNote::default() };
        save_note(dir.path(), &note).expect("save");
        assert_eq!(try_load_note(dir.path()).expect("readable"), note);

        let held =
            std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).expect("lock");
        assert!(try_load_note(dir.path()).is_err());
        drop(held);
    }

    #[test]
    fn a_missing_note_answers_at_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let started = std::time::Instant::now();
        assert_eq!(load_note(dir.path()), UpdateNote::default());
        assert!(started.elapsed() < Duration::from_millis(200));
    }

    /// A virus scanner or a backup tool can hold the file just when the app starts.
    #[cfg(windows)]
    #[test]
    fn a_note_locked_for_a_moment_is_still_read() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().expect("temp dir");
        let note = UpdateNote { installing: Some(version("1.1.0")), ..UpdateNote::default() };
        save_note(dir.path(), &note).expect("save");
        let file = dir.path().join(".tool-update.json");
        // No sharing: every other open fails while this handle lives.
        let lock = || {
            std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).expect("lock")
        };

        let held = lock();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            drop(held);
        });
        assert_eq!(load_note(dir.path()), note);
        release.join().expect("release");

        // A lock that stays is given up on, soon.
        let _held = lock();
        let started = std::time::Instant::now();
        assert_eq!(load_note(dir.path()), UpdateNote::default());
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    /// Not a check: how long one write of the note takes, with more days than a year has. The app
    /// writes it on the thread that draws.
    #[test]
    #[ignore = "a measurement"]
    fn how_long_one_write_of_the_note_takes() {
        let dir = tempfile::tempdir().expect("temp dir");
        let first = day("2025-01-01");
        let counts = (0..400)
            .map(|n| ((first + chrono::Duration::days(n)).to_string(), 50))
            .collect();
        let draft = SavedDraft { year: YearOption::LastYear, counts, only_empty_cells: true };
        let note = UpdateNote { draft: Some(draft), ..UpdateNote::default() };
        let mut took: Vec<Duration> = (0..200)
            .map(|_| {
                let started = std::time::Instant::now();
                save_note(dir.path(), &note).expect("save");
                started.elapsed()
            })
            .collect();
        took.sort();
        println!("median {:?}, 95% {:?}, worst {:?}", took[100], took[190], took[199]);
    }

    #[test]
    fn a_note_that_cannot_be_saved_is_an_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("taken");
        std::fs::write(&file, "a file where the folder should be").expect("write");
        assert!(save_note(&file, &UpdateNote::default()).is_err());
    }
}
