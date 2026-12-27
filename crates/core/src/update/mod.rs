//! Finding, downloading and verifying a new release. No UI.

mod client;
mod note;

use std::fmt;

pub use client::UpdateClient;
pub use note::{
    load_note, note_path, remove_note, save_note, try_load_note, SavedDraft, UpdateNote,
};
pub use verified::VerifiedSetup;

use crate::browse::patch::unsafe_to_draw;
use crate::lang::{self, Lang};
use crate::{t, tf};

/// Where a person can get a new version by hand.
pub const RELEASES_PAGE: &str = "https://github.com/ThuanTran260/git-canvas/releases/latest";

/// The most lines of notes the app shows, and the longest one of them.
const MAX_NOTES: usize = 5;
const MAX_NOTE_CHARS: usize = 120;

/// "## Tiếng Việt", spelled with escapes: it is matched against the release text and never shown,
/// and the language audit takes a bare Vietnamese literal for a text without a translation.
const VIETNAMESE_HEADING: &str = "## Ti\u{1ebf}ng Vi\u{1ec7}t";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// Exactly `major.minor.patch`: digits only, without leading zeros.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| {
            let plain = part.bytes().all(|byte| byte.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'));
            plain.then(|| part.parse::<u32>().ok()).flatten()
        });
        let version = Self {
            major: parts.next()??,
            minor: parts.next()??,
            patch: parts.next()??,
        };
        parts.next().is_none().then_some(version)
    }

    /// A release tag, `vX.Y.Z`.
    pub fn from_tag(tag: &str) -> Option<Self> {
        Self::parse(tag.strip_prefix('v')?)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The name of the installer among the files of a release. Its signature adds `.minisig`.
pub fn setup_file_name(version: Version) -> String {
    format!("GitHub-Contribution-Filler-Setup-{version}.exe")
}

/// What is new, taken from the release text. It is not signed: show it as plain text only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notes {
    pub vi: Vec<String>,
    pub en: Vec<String>,
}

impl Notes {
    /// Reads the `## Tiếng Việt` and `## English` parts; a missing one is replaced by the other.
    pub fn parse(body: &str) -> Self {
        let mut vi = notes_under(body, VIETNAMESE_HEADING);
        let mut en = notes_under(body, "## English");
        if vi.is_empty() {
            vi.clone_from(&en);
        }
        if en.is_empty() {
            en.clone_from(&vi);
        }
        Self { vi, en }
    }

    /// The lines of the current language.
    pub fn lines(&self) -> &[String] {
        match lang::current() {
            Lang::Vi => &self.vi,
            Lang::En => &self.en,
        }
    }
}

fn notes_under(body: &str, heading: &str) -> Vec<String> {
    body.lines()
        .skip_while(|line| line.trim() != heading)
        .skip(1)
        .take_while(|line| !line.starts_with("# ") && !line.starts_with("## "))
        .filter_map(note_line)
        .take(MAX_NOTES)
        .collect()
}

fn note_line(line: &str) -> Option<String> {
    // The text is not signed: a line separator becomes a space, and whatever else could break or
    // reorder the screen goes.
    let line: String = line
        .chars()
        .map(|c| if matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c })
        .filter(|&c| !unsafe_to_draw(c))
        .collect();
    let line = line.trim_start();
    let line = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .unwrap_or(line)
        .trim();
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= MAX_NOTE_CHARS {
        return Some(line.to_string());
    }
    Some(line.chars().take(MAX_NOTE_CHARS - 1).chain(['…']).collect())
}

/// A newer release that has its installer and signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    pub notes: Notes,
    /// Of the installer, in bytes.
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    Network,
    Stalled,
    TooLarge,
    BadSignature,
    Write(String),
    Start(String),
    NotInstalled,
}

impl UpdateError {
    pub fn text(&self) -> String {
        match self {
            Self::Network => t!(
                "Không tải được bản mới. Hãy kiểm tra kết nối mạng.",
                "Could not download the new version. Check your connection."
            )
            .to_string(),
            Self::Stalled => {
                t!("Quá trình tải bị ngắt giữa chừng.", "The download stopped halfway.").to_string()
            }
            Self::TooLarge => t!(
                "File tải về không đúng kích thước.",
                "The downloaded file has the wrong size."
            )
            .to_string(),
            Self::BadSignature => t!(
                "Chữ ký của bộ cài không hợp lệ, nên app không chạy file này.",
                "The installer's signature is not valid, so it was not run."
            )
            .to_string(),
            Self::Write(e) => tf!("Không lưu được bộ cài: {e}", "Could not save the installer: {e}"),
            Self::Start(e) => tf!(
                "Windows không cho chạy bộ cài: {e}",
                "Windows did not run the installer: {e}"
            ),
            Self::NotInstalled => t!(
                "Bộ cài chưa thay được bản cũ.",
                "The installer could not replace the old version."
            )
            .to_string(),
        }
    }
}

/// The only place that can build a `VerifiedSetup`: its fields are private to this module, so the
/// compiler rules out any path from downloaded bytes that skips [`VerifiedSetup::verify`].
mod verified {
    use std::fmt;
    use std::path::Path;
    use std::sync::Arc;

    use minisign_verify::{PublicKey, Signature};

    use super::{UpdateError, Version};

    /// An installer whose signature and version have been checked.
    #[derive(Clone)]
    pub struct VerifiedSetup {
        version: Version,
        bytes: Arc<Vec<u8>>,
    }

    impl VerifiedSetup {
        /// Accepts `bytes` only if one of `keys` signed them (pre-hashed Ed25519) and the signed
        /// comment names exactly `version`, so no older or other signed file passes for it.
        pub(super) fn verify(
            bytes: Vec<u8>,
            signature: &str,
            keys: &[String],
            version: Version,
        ) -> Result<Self, UpdateError> {
            let signature = Signature::decode(signature).map_err(|_| UpdateError::BadSignature)?;
            // `verify` checks the signature over the file and the one over the trusted comment.
            let signed = keys.iter().any(|key| {
                PublicKey::from_base64(key)
                    .is_ok_and(|key| key.verify(&bytes, &signature, false).is_ok())
            });
            if !signed || signature.trusted_comment() != format!("git-canvas setup {version}") {
                return Err(UpdateError::BadSignature);
            }
            Ok(Self { version, bytes: Arc::new(bytes) })
        }

        pub fn version(&self) -> Version {
            self.version
        }

        pub fn write_to(&self, file: &Path) -> std::io::Result<()> {
            std::fs::write(file, self.bytes.as_slice())
        }
    }

    impl fmt::Debug for VerifiedSetup {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("VerifiedSetup")
                .field("version", &self.version)
                .field("len", &self.bytes.len())
                .finish()
        }
    }
}

#[cfg(test)]
mod fixtures {
    pub const SETUP: &[u8] = include_bytes!("testdata/setup.bin");
    pub const SIGNATURE: &str = include_str!("testdata/setup.bin.minisig");

    /// The base64 line of a minisign `.pub` file.
    fn key_line(file: &str) -> String {
        file.lines().nth(1).expect("key line").trim().to_string()
    }

    pub fn test_key() -> String {
        key_line(include_str!("testdata/test.pub"))
    }

    pub fn other_key() -> String {
        key_line(include_str!("testdata/other.pub"))
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{other_key, test_key, SETUP, SIGNATURE};
    use super::*;
    use crate::lang::{with_lang, Lang};

    fn version(text: &str) -> Version {
        Version::parse(text).expect(text)
    }

    fn lines_in(notes: &Notes, lang: Lang) -> Vec<String> {
        with_lang(lang, || notes.lines().to_vec())
    }

    #[test]
    fn versions_are_three_plain_numbers() {
        assert!(Version::parse("1.10.0") > Version::parse("1.9.9"));
        assert!(Version::parse("2.0.0") > Version::parse("1.99.99"));
        assert_eq!(version("0.10.3"), Version { major: 0, minor: 10, patch: 3 });
        assert_eq!(version("1.2.3").to_string(), "1.2.3");
        for bad in [
            "", "1.2", "1.2.3.4", "1.2.x", "01.2.3", "+1.2.3", "1.2.3-beta", "99999999999.0.0",
            "1..3", "1.2.03", " 1.2.3", "v1.2.3",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert_eq!(Version::from_tag("v1.2.3"), Version::parse("1.2.3"));
        for bad in ["1.2.3", "vv1.2.3", "V1.2.3", "v1.2"] {
            assert_eq!(Version::from_tag(bad), None, "{bad}");
        }
        assert_eq!(
            setup_file_name(version("1.2.3")),
            "GitHub-Contribution-Filler-Setup-1.2.3.exe"
        );
    }

    #[test]
    fn the_signature_is_bound_to_the_version() {
        let keys = [test_key()];
        let check = |bytes: &[u8], signature: &str, keys: &[String], wanted: &str| {
            VerifiedSetup::verify(bytes.to_vec(), signature, keys, version(wanted))
                .map(|setup| setup.version())
        };
        assert_eq!(check(SETUP, SIGNATURE, &keys, "9.9.9"), Ok(version("9.9.9")));
        // Any listed key may match, so a key can be replaced over two releases.
        let both = ["not a key".to_string(), other_key(), test_key()];
        assert_eq!(check(SETUP, SIGNATURE, &both, "9.9.9"), Ok(version("9.9.9")));

        let mut changed = SETUP.to_vec();
        changed[10] ^= 1;
        let edited = SIGNATURE.replace("git-canvas setup 9.9.9", "git-canvas setup 9.9.8");
        assert_ne!(edited, SIGNATURE);
        for (what, result) in [
            ("another version", check(SETUP, SIGNATURE, &keys, "9.9.8")),
            ("a changed byte", check(&changed, SIGNATURE, &keys, "9.9.9")),
            ("an edited comment", check(SETUP, &edited, &keys, "9.9.8")),
            ("another key", check(SETUP, SIGNATURE, &[other_key()], "9.9.9")),
            ("no key", check(SETUP, SIGNATURE, &[], "9.9.9")),
            ("a web page", check(SETUP, "<html>", &keys, "9.9.9")),
        ] {
            assert_eq!(result, Err(UpdateError::BadSignature), "{what}");
        }
    }

    #[test]
    fn notes_follow_the_language() {
        let body = "Intro\r\n\r\n## Tiếng Việt\r\n- Một\r\n* Hai\r\n\r\n## English\r\n- One\r\nTwo\r\n\
                    \r\n## Checksums\r\nabc\r\n";
        let notes = Notes::parse(body);
        assert_eq!(lines_in(&notes, Lang::Vi), ["Một", "Hai"]);
        assert_eq!(lines_in(&notes, Lang::En), ["One", "Two"]);
    }

    #[test]
    fn notes_are_plain_short_lines() {
        let long = "x".repeat(300);
        let exact = "é".repeat(120);
        let body = format!(
            "## English\n- a\u{1b}[31mred\u{7}\n- {long}\n- {exact}\n-  \n\u{1b}\n- four\n- five\n- six\n"
        );
        let lines = lines_in(&Notes::parse(&body), Lang::En);
        assert_eq!(
            lines,
            [
                "a[31mred".to_string(),
                format!("{}…", "x".repeat(119)),
                exact,
                "four".to_string(),
                "five".to_string(),
            ]
        );
    }

    /// U+2029 beside text of another direction crashes the text shaper, and the direction marks
    /// show a line in another order than it was written.
    #[test]
    fn notes_cannot_break_or_reorder_the_shown_text() {
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
        let marks = "\u{200e}\u{200f}\u{61c}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}";
        let body = format!(
            "## English\n- a\u{2029}\u{5d0}\n- b\u{2028}c\n- {marks}\n- \u{2029}\n- safe\u{202e}gpj.exe\n- {family}\n"
        );
        assert_eq!(
            lines_in(&Notes::parse(&body), Lang::En),
            ["a \u{5d0}", "b c", "safegpj.exe", family]
        );
        // What is taken out does not count towards the 120 characters.
        let marked = format!("## English\n- {marks}{}\n", "y".repeat(120));
        assert_eq!(lines_in(&Notes::parse(&marked), Lang::En), ["y".repeat(120)]);
    }

    #[test]
    fn a_missing_language_part_uses_the_other() {
        for heading in ["## English", "## Tiếng Việt"] {
            let notes = Notes::parse(&format!("{heading}\n- only\n"));
            assert_eq!(lines_in(&notes, Lang::Vi), ["only"], "{heading}");
            assert_eq!(lines_in(&notes, Lang::En), ["only"], "{heading}");
        }
        assert_eq!(Notes::parse("- loose line\n## Other\n- more\n"), Notes::default());
    }

    #[test]
    fn every_error_has_its_text() {
        let e = || "disk".to_string();
        for (error, vi, en) in [
            (
                UpdateError::Network,
                "Không tải được bản mới. Hãy kiểm tra kết nối mạng.",
                "Could not download the new version. Check your connection.",
            ),
            (
                UpdateError::Stalled,
                "Quá trình tải bị ngắt giữa chừng.",
                "The download stopped halfway.",
            ),
            (
                UpdateError::TooLarge,
                "File tải về không đúng kích thước.",
                "The downloaded file has the wrong size.",
            ),
            (
                UpdateError::BadSignature,
                "Chữ ký của bộ cài không hợp lệ, nên app không chạy file này.",
                "The installer's signature is not valid, so it was not run.",
            ),
            (
                UpdateError::Write(e()),
                "Không lưu được bộ cài: disk",
                "Could not save the installer: disk",
            ),
            (
                UpdateError::Start(e()),
                "Windows không cho chạy bộ cài: disk",
                "Windows did not run the installer: disk",
            ),
            (
                UpdateError::NotInstalled,
                "Bộ cài chưa thay được bản cũ.",
                "The installer could not replace the old version.",
            ),
        ] {
            assert_eq!(with_lang(Lang::Vi, || error.text()), vi);
            assert_eq!(with_lang(Lang::En, || error.text()), en);
        }
    }
}
