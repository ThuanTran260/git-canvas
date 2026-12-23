//! What the map says of something that did not load.

use chrono::FixedOffset;
use git_canvas_core::browse::{BrowseError, BrowseErrorKind};

/// The title of a node that loads again when it is pressed.
pub const RETRY: &str = "Thử lại";
/// What the data layer puts before the words of `gh`. On a node they would leave no room for
/// those words.
const GH_SAYS: &str = "GitHub CLI báo lỗi: ";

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
            failure.message = format!("GitHub tạm giới hạn đến {time}");
            failure.title = format!("{RETRY} sau {time}");
        }
        failure
    }

    /// The second line of the node.
    pub fn short(error: &BrowseError) -> String {
        match &error.kind {
            BrowseErrorKind::RateLimited { .. } => "GitHub tạm giới hạn".into(),
            BrowseErrorKind::NotInstalled => "Chưa cài GitHub CLI".into(),
            BrowseErrorKind::SignedOut => "Chưa đăng nhập GitHub".into(),
            BrowseErrorKind::TooLarge => "Quá nhiều dữ liệu".into(),
            BrowseErrorKind::NotFound => "Không có trên GitHub".into(),
            BrowseErrorKind::Timeout => "GitHub trả lời quá lâu".into(),
            BrowseErrorKind::Other => other(&error.message),
        }
    }
}

fn other(message: &str) -> String {
    let said = message.strip_prefix(GH_SAYS).unwrap_or(message);
    if said.contains("error connecting to") || said.contains("dial tcp") {
        "Không nối được GitHub".into()
    } else if said.starts_with("Không đọc được dữ liệu") {
        "Dữ liệu không đọc được".into()
    } else {
        said.into()
    }
}

/// A message that is short already.
impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self { message: message.into(), title: RETRY.into(), short: message.into() }
    }
}
