//! `.tool-update.json`: what one run of the app hands over to the next around an update.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::Version;
use crate::calendar::{parse_date, YearOption};
use crate::draft::MAX_PLANNED_COUNT;
use crate::storage::write_file_atomic;
use crate::tf;

const FILE_NAME: &str = ".tool-update.json";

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
}

#[derive(Serialize, Deserialize)]
struct StoredNote {
    installing: Option<String>,
    draft: Option<StoredDraft>,
    shown: Option<(String, String)>,
}

#[derive(Serialize, Deserialize)]
struct StoredDraft {
    year: String,
    counts: BTreeMap<String, u32>,
}

/// Never fails: a note that is missing or cannot be understood is an empty one.
pub fn load_note(storage_dir: &Path) -> UpdateNote {
    std::fs::read(storage_dir.join(FILE_NAME))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .and_then(note_from)
        .unwrap_or_default()
}

fn note_from(stored: StoredNote) -> Option<UpdateNote> {
    let installing = match stored.installing {
        Some(version) => Some(Version::parse(&version)?),
        None => None,
    };
    let shown = match stored.shown {
        Some((version, day)) => Some((Version::parse(&version)?, parse_date(&day)?)),
        None => None,
    };
    let draft = match stored.draft {
        Some(draft) => Some(SavedDraft {
            year: year_from(&draft.year)?,
            // The same limits as painting: a real day and 1 to 50 commits.
            counts: draft
                .counts
                .into_iter()
                .filter(|(day, count)| {
                    (1..=MAX_PLANNED_COUNT).contains(count)
                        && parse_date(day)
                            .is_some_and(|date| date.format("%Y-%m-%d").to_string() == *day)
                })
                .collect(),
        }),
        None => None,
    };
    Some(UpdateNote { installing, draft, shown })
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
        }),
        shown: note.shown.map(|(version, day)| (version.to_string(), day.to_string())),
    };
    let json = serde_json::to_string_pretty(&stored)
        .map_err(|e| tf!("Không thể tuần tự hóa JSON: {e}", "Could not serialise the JSON: {e}"))?;
    write_file_atomic(&storage_dir.join(FILE_NAME), &json)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for year in [YearOption::LastYear, YearOption::Specific(2025)] {
            let note = UpdateNote {
                installing: Some(version("1.1.0")),
                draft: Some(SavedDraft {
                    year,
                    counts: BTreeMap::from([("2025-01-02".into(), 1), ("2025-03-04".into(), 50)]),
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
            })
        );
    }

    #[test]
    fn a_note_that_cannot_be_saved_is_an_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("taken");
        std::fs::write(&file, "a file where the folder should be").expect("write");
        assert!(save_note(&file, &UpdateNote::default()).is_err());
    }
}
