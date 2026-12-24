//! What the map says of something that did not load.

use git_canvas_core::{t, tf};
use chrono::FixedOffset;
use git_canvas_core::browse::{BrowseError, BrowseErrorKind};

/// The title of a node that loads again when it is pressed.
pub fn retry() -> &'static str {
    t!("Thử lại", "Try again")
}
/// What the data layer puts before the words of `gh`. On a node they would leave no room for
/// those words.
fn gh_says() -> &'static str {
    t!("GitHub CLI báo lỗi: ", "GitHub CLI reported: ")
}

/// Why a branch did not load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// In full, for a card.
    pub message: String,
    /// The two lines of the node that tries again, short enough to be read whole on it. The
    /// title shows from far out, so it says when trying again makes sense.
    pub title: String,
    pub short: String,
}

impl Failure {
    /// `offset` is the local time zone.
    pub fn new(error: &BrowseError, offset: FixedOffset) -> Self {
        let mut failure = Self { short: Self::short(error), ..error.message.as_str().into() };
        if let BrowseErrorKind::RateLimited { reset: Some(reset) } = &error.kind {
            let time = reset.with_timezone(&offset).format("%H:%M");
            failure.message = tf!("GitHub tạm giới hạn đến {time}", "Limited by GitHub until {time}");
            failure.title = tf!("Thử lại sau {time}", "Try again at {time}");
        }
        failure
    }

    /// The second line of the node.
    pub fn short(error: &BrowseError) -> String {
        match &error.kind {
            BrowseErrorKind::RateLimited { .. } => t!("GitHub tạm giới hạn", "Limited by GitHub for now").into(),
            BrowseErrorKind::NotInstalled => t!("Chưa cài GitHub CLI", "GitHub CLI not installed").into(),
            BrowseErrorKind::SignedOut => t!("Chưa đăng nhập GitHub", "Not signed in to GitHub").into(),
            BrowseErrorKind::TooLarge => t!("Quá nhiều dữ liệu", "Too much data").into(),
            BrowseErrorKind::NotFound => t!("Không có trên GitHub", "Not on GitHub").into(),
            BrowseErrorKind::Timeout => t!("GitHub trả lời quá lâu", "GitHub took too long").into(),
            BrowseErrorKind::Other => other(&error.message),
        }
    }
}

fn other(message: &str) -> String {
    let said = message.strip_prefix(gh_says()).unwrap_or(message);
    if said.contains("error connecting to") || said.contains("dial tcp") {
        t!("Không nối được GitHub", "Cannot reach GitHub").into()
    } else if said.starts_with(t!("Không đọc được dữ liệu", "Could not read the data")) {
        t!("Dữ liệu không đọc được", "Unreadable data").into()
    } else {
        said.into()
    }
}

/// A message that is short already.
impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self { message: message.into(), title: retry().into(), short: message.into() }
    }
}
