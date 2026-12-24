//! The card at the top right that offers a new version and follows it to the installer. It draws
//! what `update::Updates` says; what its buttons do is decided there.

use git_canvas_core::{t, tf};
use iced::widget::{column, container, opaque, progress_bar, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};

use crate::glass;
use crate::theme::{radii, role, type_scale, TextStyle};
use crate::update::{Message, Phase, Updates};
use crate::widgets::overlay::{inert, reveal, SWALLOWS_FROM};
use crate::widgets::pressable::{pressable, ButtonKind};

const WIDTH: f32 = 360.0;
/// From the top and the right edge of the window, the same as the toasts.
const EDGE_INSET: f32 = 20.0;
/// Between the card and the toasts beside it.
const TOAST_GAP: f32 = 8.0;

/// The card in its place at the top right. `progress` is how far it is in (`0.0..=1.0`); a
/// `closing` one is only seen. Around the card nothing is taken from what is under this layer.
pub fn update_card<'a>(
    updates: &'a Updates,
    busy: bool,
    progress: f32,
    closing: bool,
) -> Element<'a, Message> {
    // Nothing to say, unless this is the last card leaving.
    if *updates.phase() == Phase::Quiet && !closing {
        return nothing();
    }
    let Some(body) = body(updates, busy) else { return nothing() };
    let card = reveal(
        container(body).width(WIDTH).padding([14, 16]),
        progress,
        glass::toast_card_style,
    );
    // Presses and wheel turns on the card stay on it, also while it leaves.
    let card = inert(opaque(card), closing, progress >= SWALLOWS_FROM);
    container(card)
        .align_right(Length::Fill)
        .height(Length::Fill)
        .padding(EDGE_INSET)
        .into()
}

/// How far the toasts, which stand at the same edge, move aside while the card is drawn. They are
/// out of the way by the time it is half in.
pub fn room_beside(progress: f32) -> f32 {
    (WIDTH + TOAST_GAP) * (2.0 * progress).min(1.0)
}

fn nothing<'a>() -> Element<'a, Message> {
    space::Space::new().width(Length::Fill).height(Length::Fill).into()
}

/// What the card holds in this state; `None` if the state has no card to draw.
fn body(updates: &Updates, busy: bool) -> Option<Element<'_, Message>> {
    let running = updates.running();
    let later = || action(t!("Để sau", "Later"), ButtonKind::Secondary, Some(Message::Later));
    let card = match updates.phase() {
        Phase::Found => {
            let offer = updates.offered()?;
            let version = offer.version;
            let (words, notes) = if busy {
                let words = t!(
                    "Đang có thao tác với repository. Bạn có thể cập nhật khi thao tác xong.",
                    "A repository operation is running. You can update when it finishes."
                );
                (words.to_string(), &[][..])
            } else if offer.notes.lines().is_empty() {
                (tf!("Bạn đang dùng {running}.", "You have {running}."), &[][..])
            } else {
                let words = tf!(
                    "Bạn đang dùng {running}. Bản này có:",
                    "You have {running}. What is new:"
                );
                (words, offer.notes.lines())
            };
            Card {
                tone: tone_of_offer(busy),
                title: tf!("Có bản mới {version}", "Version {version} is available"),
                words,
                notes,
                percent: None,
                buttons: vec![
                    later(),
                    action(
                        t!("Cập nhật", "Update"),
                        ButtonKind::Primary,
                        (!busy).then_some(Message::Start),
                    ),
                ],
            }
        }
        Phase::Downloading { percent } => match updates.offered() {
            Some(offer) => {
                let version = offer.version;
                Card {
                    tone: role::PRIMARY,
                    title: tf!("Đang tải bản {version}", "Downloading {version}"),
                    words: tf!(
                        "{percent}% · Tải xong, app sẽ đóng rồi tự mở lại.",
                        "{percent}% · The app will then close and open again."
                    ),
                    notes: &[],
                    percent: Some(*percent),
                    buttons: vec![cancel()],
                }
            }
            None => looking(),
        },
        // Reached only by a card on its way out: the search it showed was cancelled, or found
        // nothing.
        Phase::Quiet => looking(),
        Phase::Ready => {
            let version = updates.offered()?.version;
            let words = if busy {
                t!(
                    "Đang có thao tác với repository. Bạn có thể cài khi thao tác xong.",
                    "A repository operation is running. You can install when it finishes."
                )
            } else {
                t!(
                    "App sẽ đóng rồi tự mở lại. Các ngày đang vẽ được giữ nguyên.",
                    "The app will close and open again. Your painted days are kept."
                )
            };
            Card {
                tone: tone_of_offer(busy),
                title: tf!("Bản {version} đã tải xong", "Version {version} is ready"),
                words: words.to_string(),
                notes: &[],
                percent: None,
                buttons: vec![
                    later(),
                    action(
                        t!("Cài và mở lại", "Install and restart"),
                        ButtonKind::Primary,
                        (!busy).then_some(Message::Install),
                    ),
                ],
            }
        }
        Phase::Failed(error) => {
            let error = error.text();
            Card {
                tone: role::DANGER,
                title: t!("Chưa cập nhật được", "The update did not finish").to_string(),
                words: tf!(
                    "{error} Bạn vẫn đang dùng bản {running}.",
                    "{error} You still have version {running}."
                ),
                notes: &[],
                percent: None,
                buttons: vec![
                    action(
                        t!("Mở trang tải", "Download page"),
                        ButtonKind::Secondary,
                        Some(Message::OpenPage),
                    ),
                    later(),
                    action(t!("Thử lại", "Try again"), ButtonKind::Primary, Some(Message::Start)),
                ],
            }
        }
    };
    Some(card.view())
}

/// An offer the repository is too busy to take is amber.
fn tone_of_offer(busy: bool) -> Color {
    if busy {
        role::WARNING
    } else {
        role::PRIMARY
    }
}

fn cancel<'a>() -> Element<'a, Message> {
    action(t!("Hủy", "Cancel"), ButtonKind::Secondary, Some(Message::Cancel))
}

/// "Try again" after a failed installation, before the release is found: there is no version yet.
fn looking<'a>() -> Card<'a> {
    Card {
        tone: role::PRIMARY,
        title: t!("Đang tìm bản mới", "Looking for the new version").to_string(),
        words: t!(
            "Tải xong, app sẽ đóng rồi tự mở lại.",
            "The app will then close and open again."
        )
        .to_string(),
        notes: &[],
        percent: None,
        buttons: vec![cancel()],
    }
}

/// The parts of the card, from the top.
struct Card<'a> {
    /// Of the mark before the title and of the bar.
    tone: Color,
    title: String,
    words: String,
    /// What is new; the release text is shown as plain text only.
    notes: &'a [String],
    percent: Option<u8>,
    buttons: Vec<Element<'a, Message>>,
}

impl<'a> Card<'a> {
    fn view(self) -> Element<'a, Message> {
        let tone = self.tone;
        let mark = container(space::Space::new().width(4).height(18)).style(move |_| {
            container::Style {
                background: Some(Background::Color(tone)),
                border: Border { radius: 2.0.into(), ..Border::default() },
                ..container::Style::default()
            }
        });
        let title = row![mark, words(self.title, type_scale::HEADLINE, role::LABEL)]
            .spacing(9)
            .align_y(Alignment::Center);
        let mut body =
            column![title, words(self.words, type_scale::BODY, role::SECONDARY_LABEL)].spacing(7);
        if !self.notes.is_empty() {
            let lines = self.notes.iter().map(|line| {
                let dot = text("•").size(type_scale::BODY.size).color(role::SECONDARY_LABEL);
                row![dot, words(line.as_str(), type_scale::BODY, role::SECONDARY_LABEL)]
                    .spacing(8)
                    .into()
            });
            body = body.push(column(lines).spacing(3).padding(Padding::ZERO.left(4)));
        }
        if let Some(percent) = self.percent {
            let bar = progress_bar(0.0..=100.0, f32::from(percent)).girth(6).style(move |_| {
                progress_bar::Style {
                    background: Background::Color(role::INSET_FILL),
                    bar: Background::Color(tone),
                    border: Border { radius: radii::CELL.into(), ..Border::default() },
                }
            });
            body = body.push(container(bar).padding(Padding::ZERO.top(5)));
        }
        let buttons = container(row(self.buttons).spacing(8)).align_right(Length::Fill);
        body.push(buttons.padding(Padding::ZERO.top(6))).into()
    }
}

/// A text that wraps within the card, inside a word if it has to.
fn words<'a>(
    content: impl text::IntoFragment<'a>,
    style: TextStyle,
    color: Color,
) -> text::Text<'a> {
    text(content)
        .font(style.font)
        .size(style.size)
        .color(color)
        .width(Length::Fill)
        .wrapping(text::Wrapping::WordOrGlyph)
}

fn action<'a>(
    label: &'static str,
    kind: ButtonKind,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let label = text(label)
        .font(type_scale::CALLOUT.font)
        .size(type_scale::CALLOUT.size)
        .wrapping(text::Wrapping::None);
    pressable(label, kind, on_press).padding([7, 14]).into()
}

/// The states of the card, reached by the messages that lead there in the app.
#[cfg(test)]
pub(crate) mod test_support {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::Path;
    use std::sync::{Arc, OnceLock};
    use std::time::{Duration, Instant};

    use git_canvas_core::gh_cli::GhService;
    use git_canvas_core::github::build_http_client;
    use git_canvas_core::services::AppServices;
    use git_canvas_core::storage::{StoragePaths, StorageService};
    use git_canvas_core::update::{
        save_note, Notes, Offer, UpdateClient, UpdateError, UpdateNote, VerifiedSetup, Version,
    };
    use git_canvas_core::workflow::ActivityKind;

    use crate::app::tests::{gh_account, pin_mid_year, tick_frames};
    use crate::app::{App, Message as AppMessage};
    use crate::update::Message;
    use crate::update_host::Host;

    const SETUP: &[u8] = include_bytes!("../../../core/src/update/testdata/setup.bin");
    const SIGNATURE: &str = include_str!("../../../core/src/update/testdata/setup.bin.minisig");
    const PUBLIC_KEY: &str = include_str!("../../../core/src/update/testdata/test.pub");

    /// The longest of the errors: the words of Windows are part of it.
    pub const LONG_ERROR: &str = "The operation did not complete successfully because the file \
        contains a virus or potentially unwanted software. (os error 225)";

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Case {
        Found,
        FoundWithoutNotes,
        FoundWithLongNotes,
        FoundBusy,
        Downloading,
        /// "Try again" after a failed installation, before the release is found.
        Looking,
        Ready,
        ReadyBusy,
        Failed,
        NotInstalled,
    }

    pub const CASES: [Case; 10] = [
        Case::Found,
        Case::FoundWithoutNotes,
        Case::FoundWithLongNotes,
        Case::FoundBusy,
        Case::Downloading,
        Case::Looking,
        Case::Ready,
        Case::ReadyBusy,
        Case::Failed,
        Case::NotInstalled,
    ];

    pub fn offer(notes: Notes) -> Offer {
        let version = Version::parse("9.9.9").expect("version");
        Offer { version, notes, size: SETUP.len() as u64 }
    }

    pub fn notes() -> Notes {
        Notes {
            vi: vec!["Sửa lỗi khi đổi năm".to_string(), "Thêm trang Khám phá".to_string()],
            en: vec!["Fixes changing the year".to_string(), "Adds the Explore page".to_string()],
        }
    }

    /// Five notes of the most letters a note may have.
    pub fn long_notes() -> Notes {
        let longest = |start: &str, words: &str| -> Vec<String> {
            (1..=5)
                .map(|n| {
                    let line = format!("{start} {n}: {}", words.repeat(8));
                    line.chars().take(119).chain(['…']).collect()
                })
                .collect()
        };
        Notes {
            vi: longest("Thay đổi", "biểu đồ vẽ nhanh hơn, "),
            en: longest("Change", "the graph paints faster, "),
        }
    }

    impl Case {
        /// The note the last run left.
        pub fn note(self) -> UpdateNote {
            let installing = matches!(self, Self::Looking | Self::NotInstalled)
                .then(|| Version::parse("999.0.0").expect("version"));
            UpdateNote { installing, ..UpdateNote::default() }
        }

        /// Hands `send` the messages that lead here, each with whether the repository is busy.
        pub fn drive(self, send: &mut dyn FnMut(Message, bool)) {
            let found = |notes| Message::Checked(Ok(Some(offer(notes))));
            match self {
                Self::Found => send(found(notes()), false),
                Self::FoundWithoutNotes => send(found(Notes::default()), false),
                Self::FoundWithLongNotes => send(found(long_notes()), false),
                Self::FoundBusy => send(found(notes()), true),
                Self::Downloading => {
                    send(found(notes()), false);
                    send(Message::Start, false);
                    send(Message::Percent(42), false);
                }
                Self::Looking => send(Message::Start, false),
                Self::Ready | Self::ReadyBusy => {
                    send(found(notes()), false);
                    send(Message::Start, true);
                    send(Message::Downloaded(Ok(verified())), true);
                }
                Self::Failed => {
                    send(found(notes()), false);
                    send(Message::Start, false);
                    let error = UpdateError::Start(LONG_ERROR.to_string());
                    send(Message::Downloaded(Err(error)), false);
                }
                Self::NotInstalled => {}
            }
        }

        /// Whether the repository is busy while the card is looked at.
        pub fn busy(self) -> bool {
            matches!(self, Self::FoundBusy | Self::ReadyBusy)
        }
    }

    /// A host that reaches no server of anyone and runs nothing.
    pub fn host() -> Host {
        Host {
            client: client("http://127.0.0.1:9"),
            start: Arc::new(|_| Err(std::io::Error::other("a test starts no installer"))),
        }
    }

    fn client(url: &str) -> UpdateClient {
        let key = PUBLIC_KEY.lines().nth(1).expect("key line").trim().to_string();
        UpdateClient::new(
            format!("{url}/feed"),
            format!("{url}/files"),
            vec![key],
            Duration::from_secs(10),
            false,
        )
        .expect("client")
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

    /// The signature and then the installer, from this machine, for at most 10 s.
    fn serve(listener: TcpListener) {
        let deadline = Instant::now() + Duration::from_secs(10);
        for _ in 0..2 {
            let Some(mut stream) = accept(&listener, deadline) else { return };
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
            let signature = String::from_utf8_lossy(&request).contains(".minisig");
            let body = if signature { SIGNATURE.as_bytes() } else { SETUP };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
        }
    }

    /// A verified installer: only a download makes one.
    pub fn verified() -> VerifiedSetup {
        static SETUP_ONCE: OnceLock<VerifiedSetup> = OnceLock::new();
        SETUP_ONCE
            .get_or_init(|| {
                let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
                listener.set_nonblocking(true).expect("nonblocking");
                let url = format!("http://{}", listener.local_addr().expect("address"));
                let server = std::thread::spawn(move || serve(listener));
                let setup = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("runtime")
                    .block_on(async {
                        let offer = offer(Notes::default());
                        let download = client(&url);
                        let download = download.download(&offer, |_| {});
                        tokio::time::timeout(Duration::from_secs(10), download).await
                    })
                    .expect("in time")
                    .expect("verified");
                server.join().expect("server");
                setup
            })
            .clone()
    }

    pub fn services_in(dir: &Path) -> Arc<AppServices> {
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

    /// An installed app with the boot screen still up, its storage in `dir`.
    pub fn booting(dir: &Path, case: Case) -> App {
        save_note(dir, &case.note()).expect("note");
        App::boot_with(services_in(dir), Some(host())).0
    }

    /// Ends the start-up and lets the boot screen fade.
    pub fn settle(app: &mut App) {
        let _ = app.update(AppMessage::RepoConfigLoaded(Err("io err".to_string())));
        let _ = app.update(AppMessage::AccountStatusLoaded(gh_account(None)));
        tick_frames(app, 45);
    }

    /// The settled app in the state of `case`, the card all the way in. The tasks of the update
    /// are dropped: nothing is sent.
    pub fn app_in(dir: &Path, case: Case) -> App {
        let mut app = booting(dir, case);
        pin_mid_year(&mut app);
        settle(&mut app);
        lead(&mut app, case);
        app
    }

    pub fn lead(app: &mut App, case: Case) {
        case.drive(&mut |message, busy| {
            if busy {
                app.session.activity_start(ActivityKind::Execute);
            }
            let _ = app.update(AppMessage::Update(message));
            if busy {
                app.session.activity_end(ActivityKind::Execute, true);
            }
        });
        if case.busy() {
            app.session.activity_start(ActivityKind::Execute);
        }
        tick_frames(app, 45);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::time::Instant;

    use chrono::NaiveDate;
    use git_canvas_core::calendar::YearOption;
    use git_canvas_core::lang::{with_lang, Lang};
    use git_canvas_core::update::UpdateError;
    use git_canvas_core::workflow::ActivityKind;
    use iced::widget::{mouse_area, Stack};
    use iced::{mouse, Event, Point, Rectangle, Size};

    use super::test_support::{app_in, booting, host, lead, settle, Case, CASES, LONG_ERROR};
    use super::*;
    use crate::app::tests::tick_frames;
    use crate::app::{App, Message as AppMessage};
    use crate::theme::register_bundled_fonts_for_test;
    use crate::ui_audit_tests::{DEFAULT_VIEWPORT, MIN_VIEWPORT};
    use crate::update::{Context, Phase};
    use crate::update_host::running_version;
    use crate::views::guide_zone::overlay_harness;
    use crate::widgets::test_rig::Rig;
    use crate::widgets::toast::ToastKind;

    const SIZE: Size = MIN_VIEWPORT;

    /// The update alone, led to `case`; `dir` is where it remembers that the card was shown.
    fn updates_in(dir: &Path, case: Case) -> Updates {
        let mut updates = Updates::new(host(), running_version(), &case.note());
        case.drive(&mut |message, busy| {
            let draft = BTreeMap::new();
            let context = Context {
                storage_dir: dir,
                busy,
                today: NaiveDate::from_ymd_opt(2026, 6, 15).expect("date"),
                year: YearOption::Specific(2026),
                draft: &draft,
            };
            let _ = updates.update(message, context);
        });
        updates
    }

    fn card(updates: &Updates, busy: bool) -> Element<'_, Message> {
        update_card(updates, busy, 1.0, false)
    }

    fn texts(view: Element<'_, Message>) -> Vec<(Rectangle, String)> {
        register_bundled_fonts_for_test();
        overlay_harness::layout_with_texts(view, SIZE).1
    }

    fn words(view: Element<'_, Message>) -> Vec<String> {
        texts(view).into_iter().map(|(_, text)| text).collect()
    }

    fn click(view: Element<'_, Message>, at: Point) -> Vec<Message> {
        overlay_harness::click_each(view, SIZE, [at])
    }

    /// The names of what a press on the word `label` publishes.
    fn pressing(updates: &Updates, busy: bool, label: &str) -> Vec<String> {
        let at = texts(card(updates, busy))
            .into_iter()
            .find(|(_, text)| text == label)
            .unwrap_or_else(|| panic!("no {label:?}: {:?}", words(card(updates, busy))))
            .0
            .center();
        click(card(updates, busy), at).iter().map(|message| format!("{message:?}")).collect()
    }

    #[test]
    fn every_state_says_what_the_copy_says() {
        let dir = tempfile::tempdir().expect("temp dir");
        let r = running_version();
        let error = UpdateError::Start(LONG_ERROR.to_string());
        let busy_found = (
            "Đang có thao tác với repository. Bạn có thể cập nhật khi thao tác xong.",
            "A repository operation is running. You can update when it finishes.",
        );
        let busy_ready = (
            "Đang có thao tác với repository. Bạn có thể cài khi thao tác xong.",
            "A repository operation is running. You can install when it finishes.",
        );
        for (lang, en) in [(Lang::Vi, false), (Lang::En, true)] {
            with_lang(lang, || {
                let pick = |vi: &str, english: &str| {
                    if en { english.to_string() } else { vi.to_string() }
                };
                let found = pick("Có bản mới 9.9.9", "Version 9.9.9 is available");
                let found_buttons = [pick("Để sau", "Later"), pick("Cập nhật", "Update")];
                let ready = pick("Bản 9.9.9 đã tải xong", "Version 9.9.9 is ready");
                let ready_buttons =
                    [pick("Để sau", "Later"), pick("Cài và mở lại", "Install and restart")];
                let failed_buttons = [
                    pick("Mở trang tải", "Download page"),
                    pick("Để sau", "Later"),
                    pick("Thử lại", "Try again"),
                ];
                let failed = pick("Chưa cập nhật được", "The update did not finish");
                let still = pick(
                    &format!("Bạn vẫn đang dùng bản {r}."),
                    &format!("You still have version {r}."),
                );
                for case in CASES {
                    let mut wanted = match case {
                        Case::Found => vec![
                            found.clone(),
                            pick(
                                &format!("Bạn đang dùng {r}. Bản này có:"),
                                &format!("You have {r}. What is new:"),
                            ),
                            "•".to_string(),
                            pick("Sửa lỗi khi đổi năm", "Fixes changing the year"),
                            "•".to_string(),
                            pick("Thêm trang Khám phá", "Adds the Explore page"),
                        ],
                        Case::FoundWithoutNotes => vec![
                            found.clone(),
                            pick(&format!("Bạn đang dùng {r}."), &format!("You have {r}.")),
                        ],
                        Case::FoundWithLongNotes => continue,
                        Case::FoundBusy => vec![found.clone(), pick(busy_found.0, busy_found.1)],
                        Case::Downloading => vec![
                            pick("Đang tải bản 9.9.9", "Downloading 9.9.9"),
                            pick(
                                "42% · Tải xong, app sẽ đóng rồi tự mở lại.",
                                "42% · The app will then close and open again.",
                            ),
                            pick("Hủy", "Cancel"),
                        ],
                        Case::Looking => vec![
                            pick("Đang tìm bản mới", "Looking for the new version"),
                            pick(
                                "Tải xong, app sẽ đóng rồi tự mở lại.",
                                "The app will then close and open again.",
                            ),
                            pick("Hủy", "Cancel"),
                        ],
                        Case::Ready => vec![
                            ready.clone(),
                            pick(
                                "App sẽ đóng rồi tự mở lại. Các ngày đang vẽ được giữ nguyên.",
                                "The app will close and open again. Your painted days are kept.",
                            ),
                        ],
                        Case::ReadyBusy => vec![ready.clone(), pick(busy_ready.0, busy_ready.1)],
                        Case::Failed => {
                            vec![failed.clone(), format!("{} {still}", error.text())]
                        }
                        Case::NotInstalled => vec![
                            failed.clone(),
                            format!("{} {still}", UpdateError::NotInstalled.text()),
                        ],
                    };
                    match case {
                        Case::Found | Case::FoundWithoutNotes | Case::FoundBusy => {
                            wanted.extend(found_buttons.clone());
                        }
                        Case::Ready | Case::ReadyBusy => wanted.extend(ready_buttons.clone()),
                        Case::Failed | Case::NotInstalled => wanted.extend(failed_buttons.clone()),
                        _ => {}
                    }
                    let updates = updates_in(dir.path(), case);
                    assert_eq!(words(card(&updates, case.busy())), wanted, "{case:?} {lang:?}");
                }
            });
        }
    }

    #[test]
    fn each_button_sends_its_message() {
        let dir = tempfile::tempdir().expect("temp dir");
        with_lang(Lang::En, || {
            for (case, label, message) in [
                (Case::Found, "Later", "Later"),
                (Case::Found, "Update", "Start"),
                (Case::Downloading, "Cancel", "Cancel"),
                (Case::Looking, "Cancel", "Cancel"),
                (Case::Ready, "Later", "Later"),
                (Case::Ready, "Install and restart", "Install"),
                (Case::Failed, "Download page", "OpenPage"),
                (Case::Failed, "Later", "Later"),
                (Case::Failed, "Try again", "Start"),
                (Case::NotInstalled, "Try again", "Start"),
            ] {
                let updates = updates_in(dir.path(), case);
                assert_eq!(pressing(&updates, false, label), [message], "{case:?} {label}");
            }
        });
    }

    #[test]
    fn update_and_install_do_nothing_while_busy() {
        let dir = tempfile::tempdir().expect("temp dir");
        with_lang(Lang::En, || {
            for (case, label) in [(Case::Found, "Update"), (Case::Ready, "Install and restart")] {
                let updates = updates_in(dir.path(), case);
                assert_eq!(pressing(&updates, true, label), Vec::<String>::new(), "{case:?}");
                // "Later" still works.
                assert_eq!(pressing(&updates, true, "Later"), ["Later"], "{case:?}");
            }
            // Downloading again is harmless: the installer then waits.
            let updates = updates_in(dir.path(), Case::Failed);
            assert_eq!(pressing(&updates, true, "Try again"), ["Start"]);
        });
    }

    fn pixels(view: Element<'_, Message>) -> Vec<u8> {
        register_bundled_fonts_for_test();
        Rig::new(SIZE.width, SIZE.height).frame(0, view).pixels().to_vec()
    }

    /// A card on its way out.
    fn leaving(updates: &Updates, progress: f32) -> Element<'_, Message> {
        update_card(updates, false, progress, true)
    }

    #[test]
    fn a_leaving_card_takes_no_press_and_shows_no_other_state() {
        let dir = tempfile::tempdir().expect("temp dir");
        with_lang(Lang::En, || {
            let updates = updates_in(dir.path(), Case::Found);
            let at = texts(card(&updates, false))
                .into_iter()
                .find(|(_, text)| text == "Update")
                .expect("Update")
                .0
                .center();
            let heard = click(leaving(&updates, 0.6), at);
            assert!(heard.is_empty(), "{heard:?}");

            // "Cancel" while looking, with no offer, goes back to nothing. What leaves is the
            // card that was there.
            let mut updates = updates_in(dir.path(), Case::Looking);
            let before = words(card(&updates, false));
            let there = pixels(card(&updates, false));
            let draft = BTreeMap::new();
            let context = Context {
                storage_dir: dir.path(),
                busy: false,
                today: NaiveDate::from_ymd_opt(2026, 6, 15).expect("date"),
                year: YearOption::Specific(2026),
                draft: &draft,
            };
            let _ = updates.update(Message::Cancel, context);
            assert_eq!((updates.phase(), updates.card_open()), (&Phase::Quiet, false));
            // Nothing can be read from a leaving card, so its pixels are compared.
            assert!(!before.is_empty());
            assert!(pixels(leaving(&updates, 1.0)) == there, "not the card that was there");
            // A card that was never up shows nothing.
            assert_eq!(words(card(&updates, false)), Vec::<String>::new());
        });
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Under {
        Card,
        Press,
        Release,
        Wheel,
        Move,
    }

    fn over_an_app<'a>(updates: &'a Updates) -> Element<'a, Under> {
        let app = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(Under::Press)
            .on_release(Under::Release)
            .on_right_press(Under::Press)
            .on_middle_press(Under::Press)
            .on_scroll(|_| Under::Wheel)
            .on_move(|_| Under::Move);
        Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(app)
            .push(card(updates, false).map(|_| Under::Card))
            .into()
    }

    #[test]
    fn a_click_beside_the_card_reaches_the_app() {
        let dir = tempfile::tempdir().expect("temp dir");
        register_bundled_fonts_for_test();
        with_lang(Lang::En, || {
            let updates = updates_in(dir.path(), Case::Found);
            // Beside it: left of it, above it, to its right and under it.
            for at in [(100.0, 100.0), (700.0, 10.0), (950.0, 100.0), (700.0, 600.0)] {
                let at = Point::new(at.0, at.1);
                // The app sees the pointer arrive, too.
                let pressed =
                    overlay_harness::press(over_an_app(&updates), SIZE, at, mouse::Button::Left);
                assert_eq!(pressed, [Under::Move, Under::Press], "{at:?}");
                let turned = overlay_harness::scroll(over_an_app(&updates), SIZE, at);
                assert_eq!(turned, [Under::Move, Under::Wheel], "{at:?}");
            }
        });
    }

    #[test]
    fn nothing_on_the_card_reaches_the_app_under_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        register_bundled_fonts_for_test();
        with_lang(Lang::En, || {
            let updates = updates_in(dir.path(), Case::Found);
            // Its title, its empty corner and its notes: none of them a button.
            let title = texts(card(&updates, false))[0].0.center();
            for at in [title, Point::new(584.0, 24.0), Point::new(936.0, 90.0)] {
                for button in overlay_harness::BUTTONS {
                    let pressed = overlay_harness::press(over_an_app(&updates), SIZE, at, button);
                    assert_eq!(pressed, [], "{button:?} at {at:?}");
                }
                let turned = overlay_harness::scroll(over_an_app(&updates), SIZE, at);
                assert_eq!(turned, [], "{at:?}");
                // A drag that began outside paints nothing on its way across.
                let mut rig = Rig::new(SIZE.width, SIZE.height);
                rig.point(at.x, at.y);
                let moved = Event::Mouse(mouse::Event::CursorMoved { position: at });
                let (heard, _) = rig.send(over_an_app(&updates), &[moved]);
                assert_eq!(heard, [], "{at:?}");
            }
        });
    }

    fn view_words(app: &App) -> Vec<String> {
        register_bundled_fonts_for_test();
        let (_, texts) = overlay_harness::layout_with_texts(app.view(), DEFAULT_VIEWPORT);
        texts.into_iter().map(|(_, text)| text).collect()
    }

    fn shows(app: &App, word: &str) -> bool {
        view_words(app).iter().any(|text| text == word)
    }

    /// Whether the card's layer holds a card, a leaving one included: no words of that one can be
    /// read.
    fn card_drawn(app: &App) -> bool {
        register_bundled_fonts_for_test();
        // The window's layers: workspace, autofill, card, boot, toasts.
        !overlay_harness::layout(app.view(), DEFAULT_VIEWPORT).children()[2].children().is_empty()
    }

    #[test]
    fn the_card_follows_the_language_while_it_is_open() {
        with_lang(Lang::Vi, || {
            let dir = tempfile::tempdir().expect("temp dir");
            let mut app = app_in(dir.path(), Case::Found);
            assert!(shows(&app, "Có bản mới 9.9.9") && shows(&app, "Sửa lỗi khi đổi năm"));
            let _ = app.update(AppMessage::SetLanguage(Lang::En));
            assert!(shows(&app, "Version 9.9.9 is available"));
            assert!(shows(&app, "Fixes changing the year") && shows(&app, "Update"));
            assert!(!shows(&app, "Có bản mới 9.9.9") && !shows(&app, "Sửa lỗi khi đổi năm"));
        });
    }

    #[test]
    fn the_card_follows_the_repository_while_it_is_open() {
        with_lang(Lang::En, || {
            let dir = tempfile::tempdir().expect("temp dir");
            let mut app = app_in(dir.path(), Case::Found);
            let busy = "A repository operation is running. You can update when it finishes.";
            assert!(!shows(&app, busy));
            app.session.activity_start(ActivityKind::Push);
            assert!(shows(&app, busy));
            app.session.activity_end(ActivityKind::Push, true);
            assert!(!shows(&app, busy));
        });
    }

    #[test]
    fn the_card_stays_away_from_the_boot_screen_and_the_autofill_window() {
        with_lang(Lang::En, || {
            let dir = tempfile::tempdir().expect("temp dir");
            let title = "The update did not finish";
            let mut app = booting(dir.path(), Case::NotInstalled);
            assert!(app.updates.card_open());
            assert!(!card_drawn(&app), "under the boot screen");
            settle(&mut app);
            assert!(shows(&app, title));
            assert_eq!(app.anim.update_eased(), 1.0);

            let _ = app.update(AppMessage::EscapePressed);
            assert!(app.updates.card_open(), "Escape is not for the card");

            let _ = app.update(AppMessage::ToggleOnlyEmptyCells);
            let _ = app.update(AppMessage::OpenAutoFillModal);
            assert!(app.autofill_modal.open);
            assert!(!card_drawn(&app), "over the autofill window");
            tick_frames(&mut app, 45);
            assert!(!card_drawn(&app));
            assert!(app.updates.card_open(), "it comes back");

            let _ = app.update(AppMessage::CloseAutoFillModal);
            assert!(!card_drawn(&app), "the window is still on its way out");
            tick_frames(&mut app, 90);
            assert!(shows(&app, title));
            assert_eq!(app.anim.update_eased(), 1.0);
        });
    }

    #[test]
    fn a_card_closed_leaves_and_one_opened_arrives() {
        with_lang(Lang::En, || {
            let dir = tempfile::tempdir().expect("temp dir");
            let title = "Version 9.9.9 is available";
            let mut app = app_in(dir.path(), Case::Found);
            let _ = app.update(AppMessage::Update(Message::Later));
            assert!(card_drawn(&app), "it is still on its way out");
            assert!(app.needs_animation_frames());
            tick_frames(&mut app, 45);
            assert!(!card_drawn(&app) && !app.anim.is_update_visible());
            let _ = app.update(AppMessage::Update(Message::Open));
            assert!(app.needs_animation_frames());
            tick_frames(&mut app, 45);
            assert!(card_drawn(&app) && shows(&app, title));
        });
    }

    #[test]
    fn the_sidebar_entry_is_there_while_an_offer_is_known_and_the_card_is_closed() {
        with_lang(Lang::En, || {
            let dir = tempfile::tempdir().expect("temp dir");
            let entry = "Version 9.9.9 available";
            let mut app = app_in(dir.path(), Case::Found);
            assert!(!shows(&app, entry), "the card is up");
            let _ = app.update(AppMessage::Update(Message::Later));
            assert!(shows(&app, entry));
            let _ = app.update(AppMessage::Update(Message::Open));
            assert!(!shows(&app, entry) && app.updates.card_open());
            // A failure with no release found yet has no version to name.
            let other = tempfile::tempdir().expect("temp dir");
            let mut app = app_in(other.path(), Case::NotInstalled);
            let _ = app.update(AppMessage::Update(Message::Later));
            assert!(!view_words(&app).iter().any(|word| word.contains("available")));
        });
    }

    #[test]
    fn a_card_at_rest_asks_for_no_frames() {
        with_lang(Lang::En, || {
            for reduced in [false, true] {
                for case in [Case::Found, Case::Downloading, Case::Failed] {
                    let dir = tempfile::tempdir().expect("temp dir");
                    let mut app = booting(dir.path(), case);
                    settle(&mut app);
                    if reduced {
                        let _ = app.update(AppMessage::ToggleReducedMotion);
                    }
                    assert!(!app.needs_animation_frames());
                    lead(&mut app, case);
                    let at = format!("{case:?}, reduced motion {reduced}");
                    assert_eq!(app.anim.update_eased(), 1.0, "{at}");
                    assert!(!app.needs_animation_frames(), "{at}");

                    // The card itself asks for none either.
                    crate::motion::set_reduced_motion(reduced);
                    register_bundled_fonts_for_test();
                    let mut rig = Rig::new(SIZE.width, SIZE.height);
                    rig.frame(0, card(&app.updates, false));
                    assert!(!rig.frame(16, card(&app.updates, false)).asks, "{at}");
                    crate::motion::set_reduced_motion(false);
                }
                // Opening it asks for frames only with motion.
                let dir = tempfile::tempdir().expect("temp dir");
                let mut app = app_in(dir.path(), Case::Found);
                let _ = app.update(AppMessage::Update(Message::Later));
                tick_frames(&mut app, 45);
                if reduced {
                    let _ = app.update(AppMessage::ToggleReducedMotion);
                }
                let _ = app.update(AppMessage::Update(Message::Open));
                assert_eq!(app.needs_animation_frames(), !reduced);
            }
        });
    }

    /// The card's box and the box of the toasts, in the window.
    fn card_and_toasts(app: &App, size: Size) -> (Rectangle, Rectangle) {
        register_bundled_fonts_for_test();
        let node = overlay_harness::layout(app.view(), size);
        // The window's layers: workspace, autofill, card, boot, toasts.
        let card = node.children()[2].children()[0].bounds();
        // Container -> the toast layer -> its list.
        let layer = &node.children()[4].children()[0];
        let list = layer.children()[0].bounds();
        let at = layer.bounds().position();
        (card, list + iced::Vector::new(at.x, at.y))
    }

    #[test]
    fn a_toast_and_the_card_do_not_cover_each_other() {
        with_lang(Lang::En, || {
            let dir = tempfile::tempdir().expect("temp dir");
            let mut app = app_in(dir.path(), Case::FoundWithLongNotes);
            for n in 0..4 {
                let words = format!(
                    "Could not open the link {n}: https://github.com/a-long-organization-name/a-very-long-repository-path/issues/1234567890"
                );
                app.toasts.push(ToastKind::Error, words, Instant::now());
            }
            for size in [MIN_VIEWPORT, Size::new(1120.0, 720.0), DEFAULT_VIEWPORT] {
                let (card, toasts) = card_and_toasts(&app, size);
                assert!(card.width == 360.0 && card.height > 100.0, "{card:?}");
                assert_eq!((card.y, card.x + card.width), (20.0, size.width - 20.0));
                assert!(card.y + card.height <= size.height - 20.0, "{card:?} at {size:?}");
                assert!(toasts.width > 300.0 && toasts.height > 100.0, "{toasts:?}");
                assert!(toasts.x >= 0.0, "{toasts:?}");
                assert!(
                    toasts.x + toasts.width <= card.x,
                    "{toasts:?} covers {card:?} at {size:?}"
                );
            }
            // Without the card they stand where they always did.
            let _ = app.update(AppMessage::Update(Message::Later));
            tick_frames(&mut app, 45);
            let node = overlay_harness::layout(app.view(), MIN_VIEWPORT);
            let list = node.children()[4].children()[0].children()[0].bounds();
            assert_eq!(list.x + list.width, MIN_VIEWPORT.width - 20.0);
        });
    }
}
