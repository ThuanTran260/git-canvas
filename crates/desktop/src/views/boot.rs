//! The boot screen: the app mark, the name and one status line, alone on the moving
//! wallpaper. The shell draws the wallpaper (and covers the main view with it); this module
//! draws the middle and keeps the screen's clock.

use git_canvas_core::{t, tf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use git_canvas_core::models::GitHubAccountStatus;
use iced::widget::{button, canvas, center, column, container, image, row, space, text, Stack};
use iced::{
    keyboard, mouse, Alignment, Background, Border, Color, Element, Event, Length, Point,
    Rectangle, Renderer, Size, Theme,
};

use crate::app::Message;
use crate::theme::{self, role};
use crate::widgets::pressable::{pressable, ButtonKind};

/// A start faster than this goes straight to the app: the boot screen never flashes.
pub const GRACE: Duration = Duration::from_millis(300);
/// A wait this long offers the way into the app: a network that swallows packets must not
/// hold the owner here.
pub const ENTRY_AFTER: Duration = Duration::from_secs(5);
/// Time between two quiet waves from the mark while the app waits.
pub const PULSE_EVERY: Duration = Duration::from_millis(1500);
pub const PULSE_STRENGTH: f32 = 0.3;
/// The one wave from the window's centre as the app arrives.
pub const ARRIVAL_STRENGTH: f32 = 0.5;

/// The soft shade behind the middle, so that its text reads at every drift phase.
pub const SHADE: Color = role::BOOT_SHADE;
/// Half the width and height of the shade, and its alpha at the centre, at `SHADE_KNEE` of the
/// way out, and (nothing) at the edge.
const SHADE_RADIUS: Size = Size::new(260.0, 210.0);
const SHADE_KNEE: f32 = 0.55;
const SHADE_AT_CENTRE: f32 = 0.82;
const SHADE_AT_KNEE: f32 = 0.6;

pub const TITLE_INK: Color = role::LABEL;
pub const STATUS_INK: Color = role::SECONDARY_LABEL;
pub const RETRY_INK: Color = role::BOOT_LINK;
pub const ENTER_INK: Color = role::SECONDARY_LABEL;

const MARK_PX: f32 = 52.0;
const TITLE_H: f32 = 26.0;
const STATUS_H: f32 = 18.0;
const BUTTON_H: f32 = 32.0;
const GAP: f32 = 14.0;
const BUTTON_GAP: f32 = 10.0;
/// Mark, name and status: centred in the window, with or without buttons under them.
const MIDDLE_H: f32 = MARK_PX + GAP + TITLE_H + GAP + STATUS_H;

/// What the status line says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum BootStatus {
    #[default]
    Connecting,
    /// Only the saved config is still being read.
    Config,
    /// The boot fetch of this year (or range) is running.
    Loading(String),
    Offline,
    FetchFailed(String),
}

impl BootStatus {
    pub fn line(&self) -> String {
        match self {
            Self::Connecting => t!("Đang kết nối GitHub…", "Connecting to GitHub…").to_string(),
            Self::Config => t!("Đang đọc cấu hình…", "Reading settings…").to_string(),
            Self::Loading(year) => tf!("Đang tải biểu đồ {year}…", "Loading the {year} graph…"),
            Self::Offline => t!("Không kết nối được GitHub.", "Could not connect to GitHub.").to_string(),
            Self::FetchFailed(year) => tf!("Không tải được biểu đồ {year}.", "Could not load the {year} graph."),
        }
    }

    pub fn failed(&self) -> bool {
        matches!(self, Self::Offline | Self::FetchFailed(_))
    }

    /// `Offline` when the account could not be checked for want of a connection. A missing or
    /// signed-out `gh` is no failure: Public and PAT work without it.
    pub fn of_account(account: &GitHubAccountStatus) -> Option<Self> {
        let lost = account.error.as_deref().is_some_and(is_connection_failure);
        (!account.authenticated && lost).then_some(Self::Offline)
    }
}

/// True when `error` is one `gh` (or its Go network stack) gives for a lost connection. In
/// doubt it is not one, and the app opens.
pub fn is_connection_failure(error: &str) -> bool {
    let error = error.to_lowercase();
    [
        "error connecting to",
        "check your internet connection",
        "dial tcp",
        "read tcp",
        "proxyconnect",
        "tls handshake timeout",
        "no such host",
        "network is unreachable",
        "i/o timeout",
    ]
    .iter()
    .any(|sign| error.contains(sign))
}

/// The boot screen's own state. Whether it is up, and how far it has faded, is
/// `AnimState::boot_splash_*`.
#[derive(Debug, Default)]
pub struct BootScreen {
    pub status: BootStatus,
    first_frame: Option<Instant>,
    /// The middle is on screen: the start took longer than `GRACE`, or it failed.
    shown: bool,
    /// Something failed once or the wait dragged on; the way into the app then stays
    /// offered, retries included.
    offers_entry: bool,
    last_pulse: Option<Instant>,
    /// The toast of a failed boot fetch, held while the status line says the same.
    pub held_toast: Option<String>,
}

impl BootScreen {
    pub fn say(&mut self, status: BootStatus) {
        if status.failed() {
            self.shown = true;
            self.offers_entry = true;
        }
        self.status = status;
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    pub fn offers_entry(&self) -> bool {
        self.offers_entry
    }

    /// One frame of waiting at `now`; true when a quiet wave is due.
    pub fn wait(&mut self, now: Instant) -> bool {
        let first = *self.first_frame.get_or_insert(now);
        let waited = now.saturating_duration_since(first);
        self.shown |= waited >= GRACE;
        self.offers_entry |= waited >= ENTRY_AFTER;
        let due = self.shown
            && self
                .last_pulse
                .is_none_or(|last| now.saturating_duration_since(last) >= PULSE_EVERY);
        if due {
            self.last_pulse = Some(now);
        }
        due
    }

    #[cfg(test)]
    pub fn last_pulse(&self) -> Option<Instant> {
        self.last_pulse
    }
}

/// Where the mark sits, which the waiting waves start from.
pub fn mark_center(window: Size) -> Point {
    Point::new(
        window.width / 2.0,
        (window.height - MIDDLE_H + MARK_PX) / 2.0,
    )
}

/// How much of the shade is at `(dx, dy)` from the window's centre.
pub fn shade_alpha(dx: f32, dy: f32) -> f32 {
    let r = (dx / SHADE_RADIUS.width).hypot(dy / SHADE_RADIUS.height);
    if r < SHADE_KNEE {
        SHADE_AT_CENTRE + (SHADE_AT_KNEE - SHADE_AT_CENTRE) * r / SHADE_KNEE
    } else {
        SHADE_AT_KNEE * ((1.0 - r) / (1.0 - SHADE_KNEE)).max(0.0)
    }
}

/// The shade as a picture, made once: iced has no radial gradient.
fn shade_image() -> image::Handle {
    static SHADE_IMAGE: OnceLock<image::Handle> = OnceLock::new();
    SHADE_IMAGE
        .get_or_init(|| {
            let (w, h) = (
                SHADE_RADIUS.width as u32 * 2,
                SHADE_RADIUS.height as u32 * 2,
            );
            let [r, g, b, _] = SHADE.into_rgba8();
            let pixels = (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .flat_map(|(x, y)| {
                    let alpha = shade_alpha(
                        x as f32 + 0.5 - SHADE_RADIUS.width,
                        y as f32 + 0.5 - SHADE_RADIUS.height,
                    );
                    [r, g, b, (alpha * 255.0).round() as u8]
                })
                .collect::<Vec<u8>>();
            image::Handle::from_rgba(w, h, pixels)
        })
        .clone()
}

/// The app mark: 3 x 3 squares in the colours of the brand icon.
struct Mark {
    alpha: f32,
}

impl<M> canvas::Program<M> for Mark {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        const LEVELS: [usize; 9] = [0, 1, 2, 1, 3, 4, 2, 4, 3];
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        for (i, level) in LEVELS.into_iter().enumerate() {
            let at = Point::new(2.0 + (i % 3) as f32 * 17.0, 2.0 + (i / 3) as f32 * 17.0);
            let square = canvas::Path::rounded_rectangle(at, Size::new(14.0, 14.0), 4.0.into());
            frame.fill(&square, role::LOGO_CELLS[level].scale_alpha(self.alpha));
        }
        vec![frame.into_geometry()]
    }
}

/// A word to press: no fill until the pointer is on it. Disabled looks the same, so that
/// nothing turns grey while the screen leaves.
fn link_style(ink: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then(|| Background::Color(Color::WHITE.scale_alpha(0.10))),
        text_color: ink,
        border: Border {
            radius: 9.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

fn link<'a>(label: &'a str, ink: Color, alpha: f32, message: Option<Message>) -> Element<'a, Message> {
    pressable(
        text(label)
            .font(theme::UI_FONT_SEMIBOLD)
            .size(13)
            .height(Length::Fill)
            .align_y(Alignment::Center),
        ButtonKind::Secondary,
        message,
    )
    .height(BUTTON_H)
    .padding([0, 12])
    .style(link_style(ink))
    .opacity(alpha)
    .into()
}

/// Enter on an error tries again.
pub fn key_event(
    event: Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Enter),
            repeat: false,
            ..
        }) => Some(Message::BootRetry),
        _ => None,
    }
}

/// The middle of the boot screen at `alpha`. Only a `held` screen takes presses; while it
/// fades out, the app under it already does.
pub fn boot_screen<'a>(state: &'a BootScreen, alpha: f32, held: bool) -> Element<'a, Message> {
    if !state.shown {
        return space::Space::new().into();
    }
    let line = |content: String, size: u32, font: iced::Font, ink: Color, height: f32| {
        container(
            text(content)
                .size(size)
                .font(font)
                .color(ink.scale_alpha(alpha)),
        )
        .center_y(height)
    };

    let failed = state.status.failed();
    let live = |message: Message| held.then_some(message);
    let mut buttons = row![].spacing(8);
    if failed {
        buttons = buttons.push(link(t!("Thử lại", "Try again"), RETRY_INK, alpha, live(Message::BootRetry)));
    }
    if state.offers_entry {
        buttons = buttons.push(link(t!("Vào app", "Enter app"), ENTER_INK, alpha, live(Message::BootEnter)));
    }

    let middle = column![
        // As tall as the buttons under the status line, so that they do not move the rest.
        space::Space::new().height(BUTTON_GAP + BUTTON_H),
        canvas(Mark { alpha }).width(MARK_PX).height(MARK_PX),
        space::Space::new().height(GAP),
        line(
            "Contribution Filler".to_string(),
            20,
            theme::UI_FONT_SEMIBOLD,
            TITLE_INK,
            TITLE_H,
        ),
        space::Space::new().height(GAP),
        line(state.status.line(), 13, theme::UI_FONT, STATUS_INK, STATUS_H),
        space::Space::new().height(BUTTON_GAP),
        container(buttons).center_y(BUTTON_H),
    ]
    .align_x(Alignment::Center);

    let shade = image(shade_image())
        .width(SHADE_RADIUS.width * 2.0)
        .height(SHADE_RADIUS.height * 2.0)
        .opacity(alpha);

    Stack::new()
        .width(Length::Fill)
        .height(Length::Fill)
        .push(center(shade))
        .push(center(middle))
        .into()
}

#[cfg(test)]
mod tests {
    use chrono::Datelike as _;
    use git_canvas_core::workflow::StepId;
    use git_canvas_core::models::AuthMode;
    use iced::{keyboard, mouse, Rectangle};

    use super::*;
    use crate::app::tests::{
        gh_account, pin_mid_year, sample_config_and_status, sample_sync, test_services,
    };
    use crate::app::App;
    use crate::cell_fx::FxKind;
    use crate::glass::{composite_over, contrast_ratio};
    use crate::views::guide_zone::overlay_harness;

    const WINDOW: Size = Size::new(1360.0, 860.0);
    const OFFLINE: &str = "error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com";
    const SIGNED_OUT: &str = "To get started with GitHub CLI, please run:  gh auth login";

    fn booting() -> App {
        let (mut app, _) = App::boot(test_services());
        pin_mid_year(&mut app);
        app
    }

    fn config_loaded(app: &mut App) {
        let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
            r"C:\ContribFillerTests\default-repo",
            0,
        ))));
    }

    fn signed_in(app: &mut App) {
        let _ = app.update(Message::AccountStatusLoaded(gh_account(Some("me"))));
    }

    fn account_error(app: &mut App, error: &str) {
        let account = GitHubAccountStatus {
            error: Some(error.to_string()),
            ..gh_account(None)
        };
        let _ = app.update(Message::AccountStatusLoaded(account));
    }

    fn fetched(app: &mut App) {
        let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[]))));
    }

    fn fetch_fails_with(app: &mut App, error: &str) {
        let _ = app.update(Message::SyncCompleted(Err(error.to_string())));
    }

    /// The boot fetch lost its connection.
    fn fetch_failed(app: &mut App) {
        fetch_fails_with(app, OFFLINE);
    }

    /// A frame every 16 ms from `t0 + from` to `t0 + to`.
    fn frames(app: &mut App, t0: Instant, from: u64, to: u64) {
        for ms in (from..to).step_by(16).chain([to]) {
            let _ = app.update(Message::AnimationTick(t0 + Duration::from_millis(ms)));
        }
    }

    /// An app that has waited long enough for the middle to show.
    fn waiting() -> (App, Instant) {
        let mut app = booting();
        let t0 = Instant::now();
        frames(&mut app, t0, 0, 320);
        (app, t0)
    }

    fn offline() -> (App, Instant) {
        let (mut app, t0) = waiting();
        config_loaded(&mut app);
        account_error(&mut app, OFFLINE);
        (app, t0)
    }

    fn texts(app: &App) -> Vec<(Rectangle, String)> {
        overlay_harness::layout_with_texts(app.view(), WINDOW).1
    }

    /// The boot screen's own text `wanted`, in the middle of the window: the app under it has
    /// some of the same words elsewhere.
    fn find(app: &App, wanted: &str) -> Option<Rectangle> {
        texts(app).into_iter().find_map(|(bounds, text)| {
            let at = bounds.center();
            let middle = (at.x - WINDOW.width / 2.0).abs() < 150.0
                && (at.y - WINDOW.height / 2.0).abs() < 120.0;
            (middle && text == wanted).then_some(bounds)
        })
    }

    fn says(app: &App, wanted: &str) -> bool {
        find(app, wanted).is_some()
    }

    fn middle_of(app: &App, wanted: &str) -> Point {
        find(app, wanted)
            .unwrap_or_else(|| panic!("no text {wanted:?}"))
            .center()
    }

    /// Where the app under the screen puts its text `wanted`.
    fn app_text(app: &App, wanted: &str) -> Rectangle {
        texts(app)
            .into_iter()
            .find(|(_, text)| text == wanted)
            .unwrap_or_else(|| panic!("no text {wanted:?}"))
            .0
    }

    fn click(app: &App, at: Point) -> Vec<Message> {
        overlay_harness::click_each(app.view(), WINDOW, [at])
    }

    /// Every 24 px over the whole window.
    fn everywhere() -> Vec<Point> {
        (4..860)
            .step_by(24)
            .flat_map(|y| (4..1360).step_by(24).map(move |x| Point::new(x as f32, y as f32)))
            .collect()
    }

    // ---- the status line -------------------------------------------------------------

    #[test]
    fn the_line_says_the_account_is_being_checked() {
        let (app, _) = waiting();
        assert_eq!(app.boot_screen.status.line(), "Đang kết nối GitHub…");
        assert!(says(&app, "Đang kết nối GitHub…"));
        assert!(says(&app, "Contribution Filler"));
        assert!(!says(&app, "Thử lại") && !says(&app, "Vào app"), "nothing to press yet");
    }

    #[test]
    fn the_line_names_the_year_being_fetched() {
        let (mut app, _) = waiting();
        signed_in(&mut app);
        let expected = format!("Đang tải biểu đồ {}…", app.today.year());
        assert!(says(&app, &expected), "{:?}", app.boot_screen.status);
    }

    #[test]
    fn the_line_says_the_config_is_read_when_only_that_is_left() {
        let (mut app, _) = waiting();
        account_error(&mut app, SIGNED_OUT);
        assert!(says(&app, "Đang đọc cấu hình…"), "{:?}", app.boot_screen.status);
        assert!(!says(&app, "Thử lại"), "startup has not settled");
    }

    #[test]
    fn a_lost_connection_holds_the_screen_and_is_named() {
        for error in [
            OFFLINE,
            "Get \"https://api.github.com/user\": dial tcp 140.82.112.6:443: connectex: timed out",
            "Get \"https://api.github.com/user\": proxyconnect tcp: dial tcp [::1]:8080: refused",
            "Get \"https://api.github.com/user\": net/http: TLS handshake timeout",
        ] {
            let (mut app, _) = waiting();
            config_loaded(&mut app);
            account_error(&mut app, error);
            assert!(says(&app, "Không kết nối được GitHub."), "{error:?}");
            assert!(says(&app, "Thử lại") && says(&app, "Vào app"), "{error:?}");
        }
        let (mut app, _) = waiting();
        config_loaded(&mut app);
        signed_in(&mut app);
        fetch_failed(&mut app);
        let line = format!("Không tải được biểu đồ {}.", app.today.year());
        assert!(says(&app, &line), "{:?}", app.boot_screen.status);
    }

    /// Public and PAT work without `gh`, and an answer that may not be about the connection
    /// is not treated as one.
    #[test]
    fn without_a_clear_connection_failure_the_app_opens_by_itself() {
        for (error, installed) in [
            (Some(SIGNED_OUT), true),
            (Some("gh: Bad credentials (HTTP 401)"), true),
            (Some("GitHub CLI (gh) chưa được cài đặt."), false),
            (Some("Lệnh gh vượt quá thời gian chờ (15 giây)."), true),
            (Some("gh: API rate limit exceeded (HTTP 403)"), true),
            (None, true),
        ] {
            let account = GitHubAccountStatus {
                gh_installed: installed,
                error: error.map(str::to_string),
                ..gh_account(None)
            };
            let (mut app, t0) = waiting();
            config_loaded(&mut app);
            let _ = app.update(Message::AccountStatusLoaded(account.clone()));
            assert_eq!(app.anim.boot_splash_target, 0.0, "{error:?}: fading out");
            assert!(app.anim.is_boot_splash_visible(), "{error:?}");
            frames(&mut app, t0, 336, 700);
            assert!(!app.anim.is_boot_splash_visible(), "{error:?}");

            let mut app = booting();
            config_loaded(&mut app);
            let _ = app.update(Message::AccountStatusLoaded(account));
            assert!(!app.anim.is_boot_splash_visible(), "{error:?}: at once when quick");
        }
    }

    #[test]
    fn a_boot_fetch_that_fails_for_another_reason_goes_in_and_says_so_there() {
        let (mut app, _) = waiting();
        config_loaded(&mut app);
        signed_in(&mut app);
        fetch_fails_with(&mut app, "gh: HTTP 502");
        assert_eq!(app.anim.boot_splash_target, 0.0);
        assert_eq!(messages(&app), ["gh: HTTP 502"]);
    }

    fn messages(app: &App) -> Vec<&str> {
        app.toasts.items().iter().map(|toast| toast.message.as_str()).collect()
    }

    #[test]
    fn the_failed_fetch_is_not_said_twice_its_toast_waits_for_the_app() {
        // Failing before the config is read: the screen is up all along.
        for config_first in [true, false] {
            let (mut app, _) = waiting();
            if config_first {
                config_loaded(&mut app);
            }
            signed_in(&mut app);
            fetch_failed(&mut app);
            assert!(messages(&app).is_empty(), "held back: {:?}", messages(&app));
            if !config_first {
                config_loaded(&mut app);
            }
            let _ = app.update(Message::BootEnter);
            assert_eq!(messages(&app), [OFFLINE], "shown in the app");
        }

        // A retry that succeeds leaves nothing to say about the old failure.
        let (mut app, _) = waiting();
        config_loaded(&mut app);
        signed_in(&mut app);
        fetch_failed(&mut app);
        let _ = app.update(Message::BootRetry);
        fetched(&mut app);
        assert!(!messages(&app).contains(&OFFLINE), "{:?}", messages(&app));
    }

    // ---- a wait that drags on ---------------------------------------------------------

    #[test]
    fn a_long_wait_offers_the_way_in_after_five_seconds() {
        let (mut app, t0) = waiting();
        frames(&mut app, t0, 336, 4900);
        assert!(!says(&app, "Vào app"), "not yet at 4.9 s");
        assert!(app.needs_animation_frames(), "the offer is still to come");
        frames(&mut app, t0, 5000, 5000);
        assert!(says(&app, "Vào app"));
        assert!(says(&app, "Đang kết nối GitHub…"), "the line stays");
        assert!(!says(&app, "Thử lại") && !app.boot_takes_enter(), "nothing has failed");
        let messages = click(&app, middle_of(&app, "Vào app"));
        assert!(matches!(messages[..], [Message::BootEnter]), "{messages:?}");
    }

    /// Into the app from a wait that has dragged on, the account still being checked.
    fn gone_in_while_loading() -> App {
        let (mut app, t0) = waiting();
        config_loaded(&mut app);
        frames(&mut app, t0, 336, 5000);
        let _ = app.update(Message::BootEnter);
        assert_eq!(app.anim.boot_splash_target, 0.0);
        app
    }

    #[test]
    fn a_late_good_result_after_going_in_is_applied() {
        let mut app = gone_in_while_loading();
        signed_in(&mut app);
        assert!(app.sync_loading, "the boot fetch still starts");
        fetched(&mut app);
        assert!(!app.sync_loading && app.sync_result.is_some());
        assert_eq!(app.anim.boot_splash_target, 0.0);
        assert!(
            messages(&app).iter().any(|message| {
                let said = message.strip_prefix("Đã đồng bộ ").unwrap_or_default();
                let count = said.trim_start_matches(|c: char| c.is_ascii_digit());
                count.len() < said.len() && count.starts_with(" contributions cho @")
            }),
            "{:?}",
            messages(&app)
        );
    }

    #[test]
    fn a_late_failure_after_going_in_shows_its_toast() {
        let mut app = gone_in_while_loading();
        signed_in(&mut app);
        fetch_failed(&mut app);
        assert_eq!(messages(&app), [OFFLINE]);
        assert_eq!(app.anim.boot_splash_target, 0.0, "the screen does not come back");
    }

    /// The fetch outlived the boot screen, so the app says it is loading: the button label,
    /// no card asking to press that button, and a heatmap that takes no paint.
    fn assert_shows_loading(app: &mut App, path: &str) {
        assert!(app.sync_loading, "{path}");
        let later = app.fx_now + Duration::from_millis(200);
        let _ = app.update(Message::AnimationTick(later));
        assert!(app.refresh_veil.shows_loading(app.fx_now), "{path}");
        let texts = texts(app);
        assert!(texts.iter().any(|(_, text)| text == "Đang tải…"), "{path}");
        assert!(
            !texts.iter().any(|(_, text)| text.contains("hãy bấm")),
            "{path}: asks for a press the busy button ignores"
        );
        let painted = overlay_harness::click_each(app.view(), WINDOW, everywhere())
            .into_iter()
            .any(|message| matches!(message, Message::HeatmapPaint(..)));
        assert!(!painted, "{path}: painted under a fetch");
    }

    #[test]
    fn going_in_during_the_boot_fetch_shows_loading() {
        let (mut app, t0) = waiting();
        config_loaded(&mut app);
        signed_in(&mut app);
        frames(&mut app, t0, 336, 5000);
        let _ = app.update(Message::BootEnter);
        assert_shows_loading(&mut app, "enter during the fetch");
    }

    #[test]
    fn going_in_before_the_account_reply_shows_loading() {
        let mut app = gone_in_while_loading();
        signed_in(&mut app);
        assert_shows_loading(&mut app, "enter before the account reply");
    }

    #[test]
    fn going_in_after_a_retry_shows_loading() {
        let (mut app, _) = waiting();
        config_loaded(&mut app);
        signed_in(&mut app);
        fetch_failed(&mut app);
        let _ = app.update(Message::BootRetry);
        let _ = app.update(Message::BootEnter);
        assert_eq!(app.anim.boot_splash_target, 0.0);
        assert_shows_loading(&mut app, "retry then enter");
    }

    // ---- errors: retry and a way in ---------------------------------------------------

    #[test]
    fn a_failure_holds_the_screen_with_retry_and_a_way_in_and_no_frames() {
        let (mut app, t0) = offline();
        assert!(app.boot_splash_dismissed, "startup itself has settled");
        assert!(!app.is_boot_pending());
        assert_eq!(app.anim.boot_splash_target, 1.0, "the screen stays");
        assert!(says(&app, "Thử lại") && says(&app, "Vào app"));
        frames(&mut app, t0, 336, 2000);
        assert!(!app.needs_animation_frames(), "nothing is waited for");
    }

    #[test]
    fn a_failure_within_the_grace_time_still_shows_the_screen() {
        let mut app = booting();
        config_loaded(&mut app);
        account_error(&mut app, OFFLINE);
        assert!(says(&app, "Không kết nối được GitHub."));
        assert!(says(&app, "Thử lại"));
    }

    #[test]
    fn a_failed_config_load_alone_does_not_hold_the_screen() {
        let mut app = booting();
        let _ = app.update(Message::RepoConfigLoaded(Err("io err".to_string())));
        signed_in(&mut app);
        fetched(&mut app);
        assert!(!app.anim.is_boot_splash_visible(), "its banner is in the app");
    }

    #[test]
    fn retry_by_mouse_checks_the_account_again_and_leads_into_the_app() {
        let (mut app, _) = offline();
        let messages = click(&app, middle_of(&app, "Thử lại"));
        assert!(matches!(messages[..], [Message::BootRetry]), "{messages:?}");

        let _ = app.update(Message::BootRetry);
        assert!(app.account_loading);
        assert!(says(&app, "Đang kết nối GitHub…"));
        assert!(!says(&app, "Thử lại"), "one retry at a time");
        assert!(says(&app, "Vào app"), "a slow retry never traps the owner");
        assert!(app.needs_animation_frames(), "waiting again");

        signed_in(&mut app);
        assert!(app.sync_loading, "the boot fetch starts");
        fetched(&mut app);
        assert_eq!(app.anim.boot_splash_target, 0.0);
    }

    #[test]
    fn retry_after_a_failed_fetch_fetches_again() {
        let (mut app, _) = waiting();
        config_loaded(&mut app);
        signed_in(&mut app);
        fetch_failed(&mut app);
        let _ = app.update(Message::BootRetry);
        assert!(app.sync_loading && !app.account_loading);
        fetched(&mut app);
        assert_eq!(app.anim.boot_splash_target, 0.0);
    }

    /// A fetch started from the boot screen is still the boot fetch: no veil behind the screen,
    /// and its data does not cross-fade under the arrival.
    #[test]
    fn a_retried_fetch_under_the_screen_runs_no_veil_and_no_crossfade() {
        // Retrying the account, then retrying the fetch itself.
        for account_failed in [true, false] {
            let (mut app, _) = if account_failed { offline() } else { waiting() };
            if !account_failed {
                config_loaded(&mut app);
                signed_in(&mut app);
                fetch_failed(&mut app);
            }
            let _ = app.update(Message::BootRetry);
            if account_failed {
                signed_in(&mut app);
            }
            assert!(app.sync_loading && app.boot_splash_dismissed);
            let later = app.fx_now + Duration::from_millis(200);
            assert!(!app.refresh_veil.shows_loading(later), "account {account_failed}");

            let today = app.today.format("%Y-%m-%d").to_string();
            let reply = sample_sync("me", &[(&today, 3)]);
            let _ = app.update(Message::SyncCompleted(Ok(reply)));
            assert!(
                !app.cell_fx.live_kinds().contains(&FxKind::Refresh),
                "account {account_failed}"
            );
            assert!(app.total_tween.is_none(), "account {account_failed}");
        }
    }

    fn key(named: keyboard::key::Named, repeat: bool) -> Option<Message> {
        let event = Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(named),
            modified_key: keyboard::Key::Named(named),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat,
        });
        key_event(event, iced::event::Status::Ignored, iced::window::Id::unique())
    }

    #[test]
    fn enter_retries_and_only_on_an_error() {
        assert!(matches!(key(keyboard::key::Named::Enter, false), Some(Message::BootRetry)));
        assert!(key(keyboard::key::Named::Enter, true).is_none(), "a held key is one press");
        assert!(key(keyboard::key::Named::Space, false).is_none());

        let (app, _) = waiting();
        assert!(!app.boot_takes_enter());
        let (app, _) = offline();
        assert!(app.boot_takes_enter());
    }

    #[test]
    fn a_retry_with_nothing_wrong_does_nothing() {
        let (mut app, _) = waiting();
        signed_in(&mut app);
        let _ = app.update(Message::BootRetry);
        let _ = app.update(Message::BootEnter);
        assert_eq!(app.anim.boot_splash_target, 1.0);
        assert!(app.sync_loading);
    }

    #[test]
    fn enter_app_goes_on_with_what_works_offline() {
        let (mut app, _) = offline();
        let messages = click(&app, middle_of(&app, "Vào app"));
        assert!(matches!(messages[..], [Message::BootEnter]), "{messages:?}");

        let _ = app.update(Message::BootEnter);
        assert_eq!(app.anim.boot_splash_target, 0.0);
        let _ = app.update(Message::SelectStep(StepId::Paint));
        let date = app.today.format("%Y-%m-%d").to_string();
        let _ = app.update(Message::SetAuthMode(AuthMode::Public));
        assert_eq!(app.session.selected_step_id, StepId::Paint);
        assert!(app.heatmap_grid.weeks.iter().flatten().any(|cell| cell.date == date));
    }

    #[test]
    fn the_fade_after_a_long_stay_on_the_error_still_plays() {
        let (mut app, t0) = offline();
        let _ = app.update(Message::BootEnter);
        frames(&mut app, t0, 60_000, 60_000);
        frames(&mut app, t0, 60_100, 60_100);
        assert!(app.anim.is_boot_splash_visible(), "not cut by the idle time");
        assert!(app.anim.boot_splash_alpha < 1.0);
    }

    // ---- clicks and keys --------------------------------------------------------------

    #[test]
    fn nothing_under_the_screen_takes_a_click_while_it_shows() {
        let (mut app, _) = waiting();
        let hits = overlay_harness::click_each(app.view(), WINDOW, everywhere());
        assert!(hits.is_empty(), "while waiting: {hits:?}");

        config_loaded(&mut app);
        account_error(&mut app, OFFLINE);
        let hits = overlay_harness::click_each(app.view(), WINDOW, everywhere());
        assert!(
            hits.iter().all(|m| matches!(m, Message::BootRetry | Message::BootEnter)),
            "on the error: {hits:?}"
        );
    }

    #[test]
    fn everything_takes_clicks_as_soon_as_the_screen_starts_to_fade() {
        let (mut app, _) = offline();
        let _ = app.update(Message::BootEnter);
        assert!(app.anim.is_boot_splash_visible(), "still on screen");
        let hits = overlay_harness::click_each(app.view(), WINDOW, everywhere());
        assert!(hits.iter().any(|m| matches!(m, Message::SelectStep(_))), "{hits:?}");
        assert!(
            !hits.iter().any(|m| matches!(m, Message::BootRetry | Message::BootEnter)),
            "the leaving buttons are dead: {hits:?}"
        );
    }

    #[test]
    fn the_wheel_reaches_nothing_under_the_screen() {
        let (app, _) = waiting();
        for at in everywhere().into_iter().step_by(17) {
            let messages = overlay_harness::scroll(app.view(), WINDOW, at);
            assert!(messages.is_empty(), "{at:?}: {messages:?}");
        }
    }

    // ---- 300 ms, the arrival, reduced motion ------------------------------------------

    #[test]
    fn a_start_within_300_ms_shows_no_boot_screen() {
        let mut app = booting();
        let t0 = Instant::now();
        frames(&mut app, t0, 0, 288);
        assert!(!says(&app, "Contribution Filler"), "only the wallpaper so far");
        assert!(!says(&app, "Đang kết nối GitHub…"));

        config_loaded(&mut app);
        signed_in(&mut app);
        fetched(&mut app);
        assert!(!app.anim.is_boot_splash_visible(), "the app is there at once");
        assert!(app.waves.is_empty(), "and no wave");
    }

    #[test]
    fn the_middle_shows_once_300_ms_have_passed() {
        let mut app = booting();
        let t0 = Instant::now();
        frames(&mut app, t0, 0, 299);
        assert!(!says(&app, "Đang kết nối GitHub…"));
        frames(&mut app, t0, 300, 300);
        assert!(says(&app, "Đang kết nối GitHub…"));
    }

    #[test]
    fn a_slower_start_fades_into_the_app_with_one_wave_from_the_centre_and_then_rests() {
        let (mut app, t0) = waiting();
        app.waves.clear();
        config_loaded(&mut app);
        signed_in(&mut app);
        fetched(&mut app);
        // As the fade begins; what the data moves, it moves under the cover.
        let places = |app: &App| ["Hướng dẫn", "Chi tiết repository"].map(|text| app_text(app, text));
        let before = places(&app);
        assert_eq!(app.anim.boot_splash_target, 0.0);
        let waves: Vec<_> = app.waves.waves(app.fx_now + Duration::from_millis(200)).collect();
        assert_eq!(waves.len(), 1);
        assert_eq!(waves[0].origin, Point::new(680.0, 430.0));
        assert!(waves[0].amplitude > 0.35 && waves[0].amplitude <= ARRIVAL_STRENGTH);
        assert_eq!(app.cell_fx.live_kinds(), vec![FxKind::Cascade]);

        frames(&mut app, t0, 336, 336);
        frames(&mut app, t0, 400, 432);
        assert!(app.anim.is_boot_splash_visible(), "half way");
        frames(&mut app, t0, 448, 600);
        assert!(!app.anim.is_boot_splash_visible(), "gone in about 250 ms");
        assert!(!says(&app, "Contribution Filler"));
        assert_eq!(places(&app), before, "no jump");
        frames(&mut app, t0, 616, 4000);
        assert!(!app.needs_animation_frames(), "booted: frames stop");
    }

    #[test]
    fn quiet_waves_leave_the_mark_every_one_and_a_half_seconds_while_waiting() {
        let mut app = booting();
        let t0 = Instant::now();
        let mut pulses = Vec::new();
        for ms in (0..3600).step_by(20) {
            let before = app.boot_screen.last_pulse();
            frames(&mut app, t0, ms, ms);
            if app.boot_screen.last_pulse() != before {
                pulses.push(ms);
            }
        }
        assert_eq!(pulses, [300, 1800, 3300]);

        let (app, _) = waiting();
        let waves: Vec<_> = app.waves.waves(app.fx_now + Duration::from_millis(200)).collect();
        assert_eq!(waves.len(), 1);
        assert_eq!(waves[0].origin, mark_center(WINDOW));
        assert!(waves[0].amplitude <= PULSE_STRENGTH);
    }

    #[test]
    fn no_waves_on_an_error_without_a_gpu_minimised_or_in_reduced_motion() {
        let (mut app, t0) = offline();
        app.waves.clear();
        frames(&mut app, t0, 336, 4000);
        assert!(app.waves.is_empty(), "nothing is waited for");

        for message in [
            Message::AdaptersProbed { software_only: true },
            Message::WindowResized(Size::new(0.0, 0.0)),
            Message::ToggleReducedMotion,
        ] {
            let mut app = booting();
            let _ = app.update(message.clone());
            let t0 = Instant::now();
            frames(&mut app, t0, 0, 2000);
            assert!(app.waves.is_empty(), "{message:?}");
        }
    }

    #[test]
    fn reduced_motion_changes_over_directly() {
        let mut app = booting();
        let _ = app.update(Message::ToggleReducedMotion);
        let t0 = Instant::now();
        frames(&mut app, t0, 0, 400);
        config_loaded(&mut app);
        signed_in(&mut app);
        fetched(&mut app);
        assert!(!app.anim.is_boot_splash_visible(), "no fade");
        assert!(app.waves.is_empty(), "no wave");
        assert!(app.cell_fx.is_empty(), "no cascade");
    }

    // ---- what is seen ------------------------------------------------------------------

    fn rgba(px: [u8; 4]) -> iced::Color {
        iced::Color::from_rgb8(px[0], px[1], px[2])
    }

    /// The three texts and the two buttons on the real wallpaper shader, at many drift
    /// phases, at rest and as a waiting wave passes under them.
    #[test]
    fn every_text_keeps_4_5_to_1_at_every_drift_phase() {
        use crate::motion::WaveField;
        use crate::views::glass_gpu::tests::render::Offscreen;
        use crate::views::glass_gpu::{SurfaceFrame, Uniforms};

        let Some(gpu) = Offscreen::new() else {
            eprintln!("skipped: no adapter");
            return;
        };
        let (app, _) = offline();
        let inks = [
            ("Contribution Filler", TITLE_INK),
            ("Không kết nối được GitHub.", STATUS_INK),
            ("Thử lại", RETRY_INK),
            ("Vào app", ENTER_INK),
        ];
        let rects: Vec<Rectangle> = inks
            .iter()
            .map(|(wanted, _)| find(&app, wanted).unwrap_or_else(|| panic!("no {wanted}")))
            .collect();

        let born = Instant::now();
        let mut waves = WaveField::new();
        assert!(waves.spawn(born, mark_center(WINDOW), PULSE_STRENGTH, WINDOW));
        let mut worst = [f32::MAX; 4];
        for drift in [0.0, 4.0, 9.0, 17.0, 29.0, 44.0, 71.0, 113.0] {
            for age in [None, Some(60), Some(120), Some(200), Some(300), Some(450)] {
                let frame = SurfaceFrame {
                    drift,
                    waves: age.map_or_else(Vec::new, |ms| {
                        waves.waves(born + Duration::from_millis(ms)).collect()
                    }),
                    ..SurfaceFrame::default()
                };
                let image = gpu.render(&Uniforms::new(&frame, &[]));
                for (slot, ((_, ink), rect)) in inks.iter().zip(&rects).enumerate() {
                    for y in (rect.y as u32..(rect.y + rect.height) as u32).step_by(2) {
                        for x in (rect.x as u32..(rect.x + rect.width) as u32).step_by(2) {
                            let alpha = shade_alpha(
                                x as f32 - WINDOW.width / 2.0,
                                y as f32 - WINDOW.height / 2.0,
                            );
                            let under = composite_over(
                                SHADE.scale_alpha(alpha),
                                rgba(image.at(x, y)),
                            );
                            let ratio = contrast_ratio(composite_over(*ink, under), under);
                            worst[slot] = worst[slot].min(ratio);
                        }
                    }
                }
            }
        }
        for ((text, _), ratio) in inks.iter().zip(worst) {
            assert!(ratio >= 4.5, "{text}: {ratio:.2}:1 (all: {worst:?})");
        }
    }

    // ---- the shell under it -------------------------------------------------------------

    /// The window as tiny-skia draws it.
    fn screenshot(app: &App) -> Vec<u8> {
        use iced_runtime::core::renderer::Headless as _;
        use iced_runtime::user_interface::{Cache, UserInterface};

        let mut renderer = crate::theme::test_renderer(13.0);
        let mut ui = UserInterface::build(app.view(), WINDOW, Cache::new(), &mut renderer);
        ui.draw(
            &mut renderer,
            &crate::theme::dark_theme(),
            &iced_runtime::core::renderer::Style {
                text_color: crate::theme::role::LABEL,
            },
            mouse::Cursor::Unavailable,
        );
        renderer.screenshot(Size::new(1360, 860), 1.0, crate::theme::role::BACKDROP_BASE)
    }

    fn pixel(shot: &[u8], x: usize, y: usize) -> [u8; 3] {
        let at = (y * 1360 + x) * 4;
        [shot[at], shot[at + 1], shot[at + 2]]
    }

    #[test]
    fn the_screen_is_bare_wallpaper_and_the_app_fades_in_over_it() {
        let mut app = booting();
        let bare = screenshot(&app);
        let wallpaper = crate::views::glass_scene::render(iced::Size::new(1360, 860), 1.0, &[]);
        // Inside the inspector panel, the sidebar and the hero panel: nothing but wallpaper.
        let probes = [(1200, 700), (120, 800), (600, 200)];
        for (x, y) in probes {
            let at = (y * 1360 + x) * 4;
            assert_eq!(pixel(&bare, x, y), [wallpaper[at], wallpaper[at + 1], wallpaper[at + 2]]);
        }

        let t0 = Instant::now();
        frames(&mut app, t0, 0, 320);
        config_loaded(&mut app);
        signed_in(&mut app);
        fetched(&mut app);
        frames(&mut app, t0, 336, 336);
        frames(&mut app, t0, 352, 368);
        let half = screenshot(&app);
        frames(&mut app, t0, 384, 4000);
        let done = screenshot(&app);
        for (x, y) in probes {
            let (bare, half, done) = (pixel(&bare, x, y), pixel(&half, x, y), pixel(&done, x, y));
            assert_ne!(bare, done, "the panel shows in the end at {x},{y}");
            for channel in 0..3 {
                let (low, high) = (bare[channel].min(done[channel]), bare[channel].max(done[channel]));
                assert!(
                    (low.saturating_sub(1)..=high.saturating_add(1)).contains(&half[channel]),
                    "{x},{y}: {bare:?} {half:?} {done:?}"
                );
            }
            assert_ne!(half, done, "half way at {x},{y}");
        }
    }
}
