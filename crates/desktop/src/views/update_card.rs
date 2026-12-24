//! The card at the top right that offers a new version and follows it to the installer. It draws
//! what `update::Updates` says; what its buttons do is decided there.

use std::time::Instant;

use git_canvas_core::{t, tf};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell};
use iced::widget::{column, container, opaque, progress_bar, row, space, text};
use iced::{
    touch, window, Alignment, Background, Border, Color, Element, Event, Length, Padding, Point,
    Rectangle, Renderer, Size, Theme, Vector,
};

use crate::glass;
use crate::motion::{self, FrameClock, Spring, OPEN_STIFFNESS};
use crate::theme::{radii, role, type_scale, TextStyle};
use crate::update::{Message, Phase, Updates};
use crate::widgets::overlay::{inert, reveal, SWALLOWS_FROM};
use crate::widgets::pressable::{pressable, ButtonKind};

const WIDTH: f32 = 360.0;
/// From the top and the right edge of the window, the same as the toasts.
const EDGE_INSET: f32 = 20.0;
/// Between the card and the toasts beside it.
const TOAST_GAP: f32 = 8.0;
/// A card this far in can be seen well enough to be pressed.
const SEEN: f32 = 0.9;

/// Whether a card `progress` of the way in can be seen: its buttons then work, and what it says
/// has been said.
pub fn is_seen(progress: f32) -> bool {
    progress >= SEEN
}

/// What keeps "Update" and "Install and restart" from doing anything, for the card to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// A repository operation runs.
    Repository,
    /// The system's window to choose a folder is open.
    FolderWindow,
}

/// The card in its place at the top right. `progress` is how far it is in (`0.0..=1.0`); a
/// `closing` one is only seen. Around the card nothing is taken from what is under this layer.
pub fn update_card<'a>(
    updates: &'a Updates,
    held: Option<Hold>,
    progress: f32,
    closing: bool,
) -> Element<'a, Message> {
    let Some(body) = body(updates, held) else { return nothing() };
    let card = reveal(panel(body), progress, glass::toast_card_style);
    // Presses and wheel turns on the card stay on it. Before it can be seen and on its way out
    // they do nothing; a leaving card that is nearly gone lets them through.
    let unseen = !closing && !is_seen(progress);
    let card = inert(opaque(card), closing || unseen, unseen || progress >= SWALLOWS_FROM);
    container(card)
        .align_right(Length::Fill)
        .height(Length::Fill)
        .padding(EDGE_INSET)
        .into()
}

/// The card's layer, with a card or without one. It remembers where the card stood: until `shut`
/// a press there goes nowhere, so that the second half of a double click on "Hide" or "Later"
/// does not reach what the card covered. It asks for no frame: the time is read at the press.
pub fn keep_place<'a, M: 'a>(
    card: Option<Element<'a, M>>,
    shut: Option<Instant>,
) -> Element<'a, M> {
    let drawn = card.is_some();
    Element::new(Place { content: card.unwrap_or_else(nothing), drawn, shut })
}

struct Place<'a, M> {
    content: Element<'a, M>,
    /// `content` is a card, whose box is the one to remember.
    drawn: bool,
    shut: Option<Instant>,
}

/// The size of the card that stood here last, nothing if none did.
#[derive(Default)]
struct Stood(Size);

impl<M> Widget<M, Theme, Renderer> for Place<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Stood>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Stood::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let content = self.content.as_widget_mut();
        let node = content.layout(&mut tree.children[0], renderer, limits);
        // The card is the one child of the box that holds it in its corner.
        if let Some(card) = node.children().first().filter(|_| self.drawn) {
            tree.state.downcast_mut::<Stood>().0 = card.size();
        }
        node
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let content = self.content.as_widget_mut();
        content.operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let press = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_))
                | Event::Touch(touch::Event::FingerPressed { .. })
        );
        if press && self.shut.is_some_and(|until| Instant::now() < until) {
            let card = tree.state.downcast_ref::<Stood>().0;
            let window = layout.bounds();
            let corner = Point::new(
                window.x + window.width - EDGE_INSET - card.width,
                window.y + EDGE_INSET,
            );
            if cursor.is_over(Rectangle::new(corner, card)) {
                shell.capture_event();
                return;
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let content = self.content.as_widget();
        content.draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let content = self.content.as_widget();
        content.mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let content = self.content.as_widget_mut();
        content.overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

/// The card as it is drawn, for [`make_room`] to measure.
pub fn measured(updates: &Updates, held: Option<Hold>) -> Option<Element<'_, Message>> {
    body(updates, held).map(|body| panel(body).into())
}

/// The toasts stand at the same edge as the card. This is their layer, moved aside while they and
/// the card would meet. `card` is [`measured`], `None` while no card is drawn; it is only laid
/// out, so that its height is known here. The toasts glide, so they do not jump when the card
/// comes or goes.
pub fn make_room<'a, M: 'a>(
    toasts: Element<'a, M>,
    card: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let card = card.unwrap_or_else(|| space::Space::new().into());
    Element::new(Room { layers: [toasts, card] })
}

struct Room<'a, M> {
    /// The toast layer, and the copy of the card.
    layers: [Element<'a, M>; 2],
}

/// Where the toasts are on their way aside and back.
struct Aside {
    /// How far left of their own edge they stand.
    by: Spring,
    clock: FrameClock,
    /// A toast rested there at the last layout.
    shown: bool,
}

impl<M> Widget<M, Theme, Renderer> for Room<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Aside>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Aside {
            by: Spring::new(0.0, OPEN_STIFFNESS),
            clock: FrameClock::default(),
            shown: false,
        })
    }

    fn children(&self) -> Vec<Tree> {
        self.layers.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.layers);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.max();
        let [toasts, card] = &mut self.layers;
        let whole = layout::Limits::new(Size::ZERO, size);
        let card = card.as_widget_mut().layout(&mut tree.children[1], renderer, &whole);
        let card = card.size().height;
        let state = tree.state.downcast_mut::<Aside>();
        let tree = &mut tree.children[0];
        let mut lay = |by: f32| {
            let narrower = Size::new((size.width - by).max(0.0), size.height);
            let limits = layout::Limits::new(Size::ZERO, narrower);
            toasts.as_widget_mut().layout(tree, renderer, &limits)
        };
        let mut node = lay(state.by.value);
        // The first node of the toast layer is the list of the toasts at rest.
        let list = node.children().first().map_or(Rectangle::default(), layout::Node::bounds);
        let shown = list.height > 0.0;
        let meet = card > 0.0 && shown && list.y < EDGE_INSET + card + TOAST_GAP;
        state.by.set_target(if meet { WIDTH + TOAST_GAP } else { 0.0 });
        // With no toast to be seen there is nothing to glide: the next one comes in its place.
        if !std::mem::replace(&mut state.shown, shown) && !state.by.is_settled() {
            state.by.snap();
            node = lay(state.by.value);
        }
        layout::Node::with_children(size, vec![node])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(layout) = layout.children().next() {
            let toasts = self.layers[0].as_widget_mut();
            toasts.operate(&mut tree.children[0], layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Some(layout) = layout.children().next() {
            self.layers[0].as_widget_mut().update(
                &mut tree.children[0],
                event,
                layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        let Event::Window(window::Event::RedrawRequested(now)) = event else { return };
        let state = tree.state.downcast_mut::<Aside>();
        let before = state.by.value;
        if motion::reduced_motion() {
            state.by.snap();
        } else {
            state.by.step(state.clock.dt(*now));
        }
        let moving = !state.by.is_settled();
        state.clock.mark(*now, moving);
        if state.by.value != before {
            shell.invalidate_layout();
        }
        if moving {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Some(layout) = layout.children().next() {
            let toasts = self.layers[0].as_widget();
            toasts.draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        layout.children().next().map_or_else(mouse::Interaction::default, |layout| {
            let toasts = self.layers[0].as_widget();
            toasts.mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
        })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let layout = layout.children().next()?;
        let toasts = self.layers[0].as_widget_mut();
        toasts.overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

/// The card's own box around what it holds.
fn panel<'a>(body: Element<'a, Message>) -> container::Container<'a, Message> {
    container(body).width(WIDTH).padding([14, 16])
}

fn nothing<'a, M: 'a>() -> Element<'a, M> {
    space::Space::new().width(Length::Fill).height(Length::Fill).into()
}

/// What the card holds in this state; `None` if the state has no card to draw.
fn body(updates: &Updates, held: Option<Hold>) -> Option<Element<'_, Message>> {
    let busy = held.is_some();
    let running = updates.running();
    let later = || action(t!("Để sau", "Later"), ButtonKind::Secondary, Some(Message::Later));
    let card = match updates.phase() {
        Phase::Found => {
            let offer = updates.offered()?;
            let version = offer.version;
            let reason = held.map(|held| match held {
                Hold::Repository => t!(
                    "Đang có thao tác với repository. Bạn có thể cập nhật khi thao tác xong.",
                    "A repository operation is running. You can update when it finishes."
                ),
                Hold::FolderWindow => t!(
                    "Cửa sổ chọn thư mục đang mở. Đóng cửa sổ đó rồi hãy cập nhật.",
                    "The folder window is open. Close it to update."
                ),
            });
            let (words, notes) = if let Some(reason) = reason {
                (reason.to_string(), &[][..])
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
                    buttons: vec![
                        action(t!("Ẩn", "Hide"), ButtonKind::Secondary, Some(Message::Later)),
                        cancel(),
                    ],
                }
            }
            None => looking(),
        },
        // No path leads from an open card back to this.
        Phase::Quiet => return None,
        Phase::Ready => {
            let version = updates.offered()?.version;
            let words = match held {
                Some(Hold::Repository) => t!(
                    "Đang có thao tác với repository. Bạn có thể cài khi thao tác xong.",
                    "A repository operation is running. You can install when it finishes."
                ),
                Some(Hold::FolderWindow) => t!(
                    "Cửa sổ chọn thư mục đang mở. Đóng cửa sổ đó rồi hãy cài.",
                    "The folder window is open. Close it to install."
                ),
                None => t!(
                    "App sẽ đóng rồi tự mở lại. Các ngày đang vẽ được giữ nguyên.",
                    "The app will close and open again. Your painted days are kept."
                ),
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
            let error = if updates.last_installer_runs() {
                // Windows' own words for this say nothing of what to do.
                t!(
                    "Bộ cài của lần trước vẫn đang chạy. Hãy đợi nửa phút rồi thử lại.",
                    "The installer from the last try is still running. Wait half a minute, then \
                     try again."
                )
                .to_string()
            } else {
                sentence(&error.text())
            };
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

/// `words` with a full stop, unless they end a sentence already; those of Windows do not.
fn sentence(words: &str) -> String {
    let words = words.trim_end();
    if words.ends_with(['.', '!', '?', '…', '。']) {
        words.to_string()
    } else {
        format!("{words}.")
    }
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

    use super::Hold;
    use crate::app::tests::{gh_account, pin_mid_year, sample_config_and_status, tick_frames};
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
        /// Found, with the folder window open.
        FoundFolder,
        Downloading,
        /// "Try again" after a failed installation, before the release is found.
        Looking,
        Ready,
        ReadyBusy,
        ReadyFolder,
        Failed,
        NotInstalled,
        /// "Try again" while the installer of the last try still runs.
        #[cfg_attr(not(windows), allow(dead_code))]
        StillRunning,
    }

    pub const CASES: &[Case] = &[
        Case::Found,
        Case::FoundWithoutNotes,
        Case::FoundWithLongNotes,
        Case::FoundBusy,
        Case::FoundFolder,
        Case::Downloading,
        Case::Looking,
        Case::Ready,
        Case::ReadyBusy,
        Case::ReadyFolder,
        Case::Failed,
        Case::NotInstalled,
        #[cfg(windows)]
        Case::StillRunning,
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
            let installing =
                matches!(self, Self::Looking | Self::NotInstalled | Self::StillRunning)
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
                Self::FoundBusy | Self::FoundFolder => send(found(notes()), true),
                Self::Downloading => {
                    send(found(notes()), false);
                    send(Message::Start, false);
                    send(Message::Percent(42), false);
                }
                Self::Looking => send(Message::Start, false),
                Self::Ready | Self::ReadyBusy | Self::ReadyFolder => {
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
                Self::StillRunning => {
                    send(found(notes()), false);
                    send(Message::Start, false);
                    send(Message::Downloaded(Ok(verified())), false);
                }
            }
        }

        /// What holds the card back while it is looked at.
        pub fn held(self) -> Option<Hold> {
            match self {
                Self::FoundBusy | Self::ReadyBusy => Some(Hold::Repository),
                Self::FoundFolder | Self::ReadyFolder => Some(Hold::FolderWindow),
                _ => None,
            }
        }
    }

    /// The installer of the last try, still running from its file: nobody else can write it.
    #[cfg(windows)]
    pub fn running_installer(dir: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        const OTHERS_MAY_READ: u32 = 1;
        let file = dir.join("update-setup.exe");
        std::fs::write(&file, "the running installer").expect("write");
        let mut options = std::fs::OpenOptions::new();
        options.read(true).share_mode(OTHERS_MAY_READ).open(file).expect("hold")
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
        // The start removes the installer's file, so it comes after that.
        #[cfg(windows)]
        let _installer = (case == Case::StillRunning).then(|| running_installer(dir));
        lead(&mut app, case);
        app
    }

    /// The longest version number and percentage the sidebar entry is asked to hold.
    pub const LONG_VERSION: &str = "100.200.300";

    /// The app while a download of [`LONG_VERSION`] that was put aside is at `percent`.
    pub fn hidden_download(dir: &Path, percent: u8) -> App {
        let mut app = booting(dir, Case::Found);
        pin_mid_year(&mut app);
        settle(&mut app);
        let version = Version::parse(LONG_VERSION).expect("version");
        let offer = Offer { version, ..offer(notes()) };
        let _ = app.update(AppMessage::Update(Message::Checked(Ok(Some(offer)))));
        let _ = app.update(AppMessage::Update(Message::Start));
        // Longer than a double click: "Hide" then counts.
        tick_frames(&mut app, 45);
        let _ = app.update(AppMessage::Update(Message::Later));
        let _ = app.update(AppMessage::Update(Message::Percent(percent)));
        tick_frames(&mut app, 45);
        app
    }

    /// Opens the folder window over a repository whose config is loaded. Its task is dropped:
    /// nothing opens.
    fn open_folder_window(app: &mut App) {
        let loaded = Ok(sample_config_and_status("repo", 0));
        let _ = app.update(AppMessage::RepoConfigLoaded(loaded));
        let _ = app.update(AppMessage::PickRepoFolder);
    }

    pub fn lead(app: &mut App, case: Case) {
        let folder = case.held() == Some(Hold::FolderWindow);
        if folder {
            open_folder_window(app);
        }
        case.drive(&mut |message, busy| {
            let repository = busy && !folder;
            if repository {
                app.session.activity_start(ActivityKind::Execute);
            }
            let _ = app.update(AppMessage::Update(message));
            if repository {
                app.session.activity_end(ActivityKind::Execute, true);
            }
        });
        if case.held() == Some(Hold::Repository) {
            app.session.activity_start(ActivityKind::Execute);
        }
        tick_frames(app, 45);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use chrono::NaiveDate;
    use git_canvas_core::calendar::YearOption;
    use git_canvas_core::lang::{with_lang, Lang};
    use git_canvas_core::update::UpdateError;
    use git_canvas_core::workflow::{ActivityKind, StepId};
    use iced::widget::{mouse_area, Stack};
    use iced::{mouse, touch, Event, Point, Rectangle, Size};

    #[cfg(windows)]
    use super::test_support::running_installer;
    use super::test_support::{
        app_in, booting, hidden_download, host, lead, settle, verified, Case, CASES, LONG_ERROR,
    };
    use super::*;
    use crate::app::tests::{sample_config_and_status, tick_frames};
    use crate::app::{App, Message as AppMessage};
    use crate::explore;
    use git_canvas_core::models::PickFolderResponse;
    use crate::views::guide_zone::DrawerTab;
    use crate::theme::register_bundled_fonts_for_test;
    use crate::ui_audit_tests::{DEFAULT_VIEWPORT, MIN_VIEWPORT};
    use crate::update::{Context, Phase};
    use crate::update_host::running_version;
    use crate::views::guide_zone::overlay_harness;
    use crate::widgets::test_rig::{distance, Rig, Shot};
    use crate::widgets::toast::{toast_stack, ToastKind, ToastStack};

    const SIZE: Size = MIN_VIEWPORT;

    /// The update alone, led to `case`; `dir` is where it remembers that the card was shown.
    fn updates_in(dir: &Path, case: Case) -> Updates {
        let mut updates = Updates::new(host(), running_version(), &case.note());
        #[cfg(windows)]
        let _installer = (case == Case::StillRunning).then(|| running_installer(dir));
        case.drive(&mut |message, busy| {
            let draft = BTreeMap::new();
            let context = Context {
                storage_dir: dir,
                busy,
                unseen: false,
                today: NaiveDate::from_ymd_opt(2026, 6, 15).expect("date"),
                year: YearOption::Specific(2026),
                draft: &draft,
                only_empty_cells: true,
            };
            let _ = updates.update(message, context);
        });
        updates
    }

    fn card(updates: &Updates, held: Option<Hold>) -> Element<'_, Message> {
        update_card(updates, held, 1.0, false)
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
    fn pressing(updates: &Updates, held: Option<Hold>, label: &str) -> Vec<String> {
        let at = texts(card(updates, held))
            .into_iter()
            .find(|(_, text)| text == label)
            .unwrap_or_else(|| panic!("no {label:?}: {:?}", words(card(updates, held))))
            .0
            .center();
        click(card(updates, held), at).iter().map(|message| format!("{message:?}")).collect()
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
        let folder_found = (
            "Cửa sổ chọn thư mục đang mở. Đóng cửa sổ đó rồi hãy cập nhật.",
            "The folder window is open. Close it to update.",
        );
        let folder_ready = (
            "Cửa sổ chọn thư mục đang mở. Đóng cửa sổ đó rồi hãy cài.",
            "The folder window is open. Close it to install.",
        );
        let still_running = (
            "Bộ cài của lần trước vẫn đang chạy. Hãy đợi nửa phút rồi thử lại.",
            "The installer from the last try is still running. Wait half a minute, then try again.",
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
                for &case in CASES {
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
                        Case::FoundFolder => {
                            vec![found.clone(), pick(folder_found.0, folder_found.1)]
                        }
                        Case::Downloading => vec![
                            pick("Đang tải bản 9.9.9", "Downloading 9.9.9"),
                            pick(
                                "42% · Tải xong, app sẽ đóng rồi tự mở lại.",
                                "42% · The app will then close and open again.",
                            ),
                            pick("Ẩn", "Hide"),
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
                        Case::ReadyFolder => {
                            vec![ready.clone(), pick(folder_ready.0, folder_ready.1)]
                        }
                        // The words of Windows end without a full stop.
                        Case::Failed => {
                            vec![failed.clone(), format!("{}. {still}", error.text())]
                        }
                        Case::NotInstalled => vec![
                            failed.clone(),
                            format!("{} {still}", UpdateError::NotInstalled.text()),
                        ],
                        Case::StillRunning => vec![
                            failed.clone(),
                            format!("{} {still}", pick(still_running.0, still_running.1)),
                        ],
                    };
                    match case {
                        Case::Found
                        | Case::FoundWithoutNotes
                        | Case::FoundBusy
                        | Case::FoundFolder => wanted.extend(found_buttons.clone()),
                        Case::Ready | Case::ReadyBusy | Case::ReadyFolder => {
                            wanted.extend(ready_buttons.clone());
                        }
                        Case::Failed | Case::NotInstalled | Case::StillRunning => {
                            wanted.extend(failed_buttons.clone());
                        }
                        _ => {}
                    }
                    let updates = updates_in(dir.path(), case);
                    assert_eq!(words(card(&updates, case.held())), wanted, "{case:?} {lang:?}");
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
                (Case::Downloading, "Hide", "Later"),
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
                assert_eq!(pressing(&updates, None, label), [message], "{case:?} {label}");
            }
        });
    }

    #[test]
    fn update_and_install_do_nothing_while_busy() {
        let dir = tempfile::tempdir().expect("temp dir");
        with_lang(Lang::En, || {
            for (case, label) in [(Case::Found, "Update"), (Case::Ready, "Install and restart")] {
                let updates = updates_in(dir.path(), case);
                for held in [Some(Hold::Repository), Some(Hold::FolderWindow)] {
                    let heard = pressing(&updates, held, label);
                    assert_eq!(heard, Vec::<String>::new(), "{case:?} {held:?}");
                    // "Later" still works.
                    assert_eq!(pressing(&updates, held, "Later"), ["Later"], "{case:?} {held:?}");
                }
            }
            // Downloading again is harmless: the installer then waits.
            let updates = updates_in(dir.path(), Case::Failed);
            assert_eq!(pressing(&updates, Some(Hold::Repository), "Try again"), ["Start"]);
        });
    }

    fn pixels(view: Element<'_, Message>) -> Vec<u8> {
        register_bundled_fonts_for_test();
        Rig::new(SIZE.width, SIZE.height).frame(0, view).pixels().to_vec()
    }

    /// A card on its way out.
    fn leaving(updates: &Updates, progress: f32) -> Element<'_, Message> {
        update_card(updates, None, progress, true)
    }

    #[test]
    fn a_leaving_card_takes_no_press_and_shows_no_other_state() {
        let dir = tempfile::tempdir().expect("temp dir");
        with_lang(Lang::En, || {
            let updates = updates_in(dir.path(), Case::Found);
            let at = texts(card(&updates, None))
                .into_iter()
                .find(|(_, text)| text == "Update")
                .expect("Update")
                .0
                .center();
            let heard = click(leaving(&updates, 0.6), at);
            assert!(heard.is_empty(), "{heard:?}");

            // "Cancel" while looking, with no offer, brings back the card of the failure that
            // "Try again" was pressed on.
            let mut updates = updates_in(dir.path(), Case::Looking);
            let draft = BTreeMap::new();
            let context = Context {
                storage_dir: dir.path(),
                busy: false,
                unseen: false,
                today: NaiveDate::from_ymd_opt(2026, 6, 15).expect("date"),
                year: YearOption::Specific(2026),
                draft: &draft,
                only_empty_cells: true,
            };
            let _ = updates.update(Message::Cancel, context);
            let failed = Phase::Failed(UpdateError::NotInstalled);
            assert_eq!((updates.phase(), updates.card_open()), (&failed, true));
            let never_retried = updates_in(dir.path(), Case::NotInstalled);
            assert!(!words(card(&updates, None)).is_empty());
            assert_eq!(words(card(&updates, None)), words(card(&never_retried, None)));
            assert!(pixels(card(&updates, None)) == pixels(card(&never_retried, None)));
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
        over_an_app_at(updates, 1.0)
    }

    /// The card, `progress` of the way in, over an app that hears everything.
    fn over_an_app_at<'a>(updates: &'a Updates, progress: f32) -> Element<'a, Under> {
        over_everything(update_card(updates, None, progress, false).map(|_| Under::Card))
    }

    /// `layer` over an app that hears everything.
    fn over_everything<'a>(layer: Element<'a, Under>) -> Element<'a, Under> {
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
            .push(layer)
            .into()
    }

    /// The card's layer as the app keeps it, shut until `shut`, with the card of `updates` or
    /// without one.
    fn place<'a>(updates: Option<&'a Updates>, shut: Option<Instant>) -> Element<'a, Under> {
        let card = updates.map(|updates| {
            update_card(updates, None, 1.0, false).map(|_| Under::Card)
        });
        over_everything(keep_place(card, shut))
    }

    #[test]
    fn the_place_of_a_card_just_closed_takes_no_press() {
        let dir = tempfile::tempdir().expect("temp dir");
        register_bundled_fonts_for_test();
        with_lang(Lang::En, || {
            let updates = updates_in(dir.path(), Case::Found);
            let on = texts(card(&updates, None))[0].0.center();
            let soon = || Some(Instant::now() + Duration::from_secs(60));
            let pressed = |button| Event::Mouse(mouse::Event::ButtonPressed(button));
            let mut rig = Rig::new(SIZE.width, SIZE.height);
            rig.frame(0, place(Some(&updates), None));

            // The card has gone. A press where it stood goes nowhere.
            rig.point(on.x, on.y);
            let finger = Event::Touch(touch::Event::FingerPressed {
                id: touch::Finger(1),
                position: on,
            });
            for event in overlay_harness::BUTTONS.map(pressed).into_iter().chain([finger]) {
                let (heard, _) = rig.send(place(None, soon()), std::slice::from_ref(&event));
                assert_eq!(heard, [], "{event:?}");
            }
            // Nothing else is taken.
            let delta = mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 };
            let others = [
                Event::Mouse(mouse::Event::CursorMoved { position: on }),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                Event::Mouse(mouse::Event::WheelScrolled { delta }),
            ];
            let (heard, _) = rig.send(place(None, soon()), &others);
            assert_eq!(heard, [Under::Move, Under::Release, Under::Wheel]);
            assert!(!rig.frame(16, place(None, soon())).asks, "it waits for nothing");

            // The press, without the pointer's arrival that may come with it.
            let pressing = |rig: &mut Rig, shut| {
                let (mut heard, _) =
                    rig.send(place(None, shut), &[pressed(mouse::Button::Left)]);
                heard.retain(|message| *message != Under::Move);
                heard
            };
            for beside in [(100.0, 100.0), (700.0, 10.0), (950.0, 100.0), (700.0, 600.0)] {
                rig.point(beside.0, beside.1);
                assert_eq!(pressing(&mut rig, soon()), [Under::Press], "beside it: {beside:?}");
            }
            rig.point(on.x, on.y);
            for shut in [None, Instant::now().checked_sub(Duration::from_millis(1))] {
                assert_eq!(pressing(&mut rig, shut), [Under::Press], "open again: {shut:?}");
            }
            // Where no card ever stood, nothing is kept.
            let mut rig = Rig::new(SIZE.width, SIZE.height);
            rig.point(on.x, on.y);
            assert_eq!(pressing(&mut rig, soon()), [Under::Press]);
        });
    }

    /// One click on the window as it stands, in a rig that keeps the widgets' state as the real
    /// window does; the messages go to the app.
    fn click_window(rig: &mut Rig, app: &mut App, at: Point) -> Vec<String> {
        rig.point(at.x, at.y);
        let events = [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ];
        let (messages, _) = rig.send(app.view(), &events);
        let names = messages.iter().map(|message| format!("{message:?}")).collect();
        for message in messages {
            let _ = app.update(message);
        }
        names
    }

    /// Step 3 with the card up, and the rig that has shown it.
    fn painting(dir: &Path, case: Case, reduced: bool) -> (App, Rig) {
        let mut app = app_in(dir, case);
        if reduced {
            let _ = app.update(AppMessage::ToggleReducedMotion);
        }
        let _ = app.update(AppMessage::SelectStep(StepId::Paint));
        tick_frames(&mut app, 90);
        register_bundled_fonts_for_test();
        let mut rig = Rig::new(DEFAULT_VIEWPORT.width, DEFAULT_VIEWPORT.height);
        rig.frame(0, app.view());
        (app, rig)
    }

    /// What kind each message is: what it carries follows the days painted until then. The graph
    /// giving up the focus it got from being painted is left out.
    fn kinds(heard: &[String]) -> Vec<&str> {
        let kinds = heard.iter().map(|message| message.split('(').next().unwrap_or(message));
        kinds.filter(|&kind| kind != "HeatmapBlur").collect()
    }

    /// The first point from `from` downwards where a click says something `wanted`, and what it
    /// says.
    fn first_below(
        rig: &mut Rig,
        app: &mut App,
        from: Point,
        wanted: &str,
    ) -> (Point, Vec<String>) {
        for step in 0..80u16 {
            let at = Point::new(from.x, from.y + 6.0 * f32::from(step));
            let heard = click_window(rig, app, at);
            if heard.iter().any(|message| message.starts_with(wanted)) {
                return (at, heard);
            }
        }
        panic!("nothing says {wanted:?} below {from:?}");
    }

    /// "Ẩn" and "Để sau" are pressed to go on working where the card was: the second half of a
    /// double click must not reach the brush controls of step 3, and a later click must.
    #[test]
    fn the_second_half_of_a_double_click_on_hide_or_later_reaches_nothing() {
        for (lang, case, label) in [
            (Lang::Vi, Case::Downloading, "Ẩn"),
            (Lang::En, Case::Downloading, "Hide"),
            (Lang::Vi, Case::Found, "Để sau"),
            (Lang::En, Case::Found, "Later"),
        ] {
            for reduced in [false, true] {
                with_lang(lang, || {
                    let at_once = format!("{label}, reduced motion {reduced}");
                    let dir = tempfile::tempdir().expect("temp dir");
                    let (mut app, mut rig) = painting(dir.path(), case, reduced);
                    let card = overlay_harness::layout(app.view(), DEFAULT_VIEWPORT).children()[2]
                        .children()[0]
                        .bounds();
                    let at = button(&app, label).center();

                    // What a click says where the card was and under it, long after it went.
                    let (mut later, mut later_rig) = painting(tempfile::tempdir()
                        .expect("temp dir")
                        .path(), case, reduced);
                    click_window(&mut later_rig, &mut later, at);
                    tick_frames(&mut later, 45);
                    later.card_put_away_for_test(Duration::from_secs(5));
                    let top = Point::new(card.center_x(), card.y + 4.0);
                    let (brush, _) =
                        first_below(&mut later_rig, &mut later, top, "SetBrushCount");
                    assert!(card.contains(brush), "the brush lies under the card: {brush:?}");
                    // Left of the card: the graph.
                    let left = Point::new(card.x - 420.0, card.y + 100.0);
                    let (graph, _) =
                        first_below(&mut later_rig, &mut later, left, "HeatmapPaint");
                    let mut say = |point| click_window(&mut later_rig, &mut later, point);
                    let wanted = [(at, say(at)), (brush, say(brush))];
                    let beside = [(graph, say(graph))];

                    let first = click_window(&mut rig, &mut app, at);
                    assert_eq!(first, ["Update(Later)"], "{at_once}");
                    // Milliseconds since the first click, and frames drawn before the second:
                    // the card may still be leaving, or be gone.
                    for (gap, frames) in [(0, 0), (96, 6), (240, 45), (320, 0)] {
                        tick_frames(&mut app, frames);
                        for (point, _) in &wanted {
                            app.card_put_away_for_test(Duration::from_millis(gap));
                            let heard = click_window(&mut rig, &mut app, *point);
                            assert_eq!(heard, [""; 0], "{at_once}, {gap} ms at {point:?}");
                        }
                    }
                    assert!(!app.anim.is_update_visible() && !app.needs_animation_frames());
                    for (point, heard) in &beside {
                        app.card_put_away_for_test(Duration::ZERO);
                        let now = click_window(&mut rig, &mut app, *point);
                        assert_eq!(kinds(&now), kinds(heard), "{at_once}, beside at {point:?}");
                    }
                    for gap in [520, 900] {
                        for (point, heard) in &wanted {
                            app.card_put_away_for_test(Duration::from_millis(gap));
                            let now = click_window(&mut rig, &mut app, *point);
                            assert_eq!(kinds(&now), kinds(heard), "{at_once}, {gap} ms {point:?}");
                        }
                    }

                    // The card brought back takes its presses at once, and so does the autofill
                    // window where the card was.
                    let _ = app.update(AppMessage::Update(Message::Open));
                    tick_frames(&mut app, 45);
                    app.card_put_away_for_test(Duration::ZERO);
                    let again = click_window(&mut rig, &mut app, at);
                    assert_eq!(again, ["Update(Later)"], "{at_once}, brought back");
                    // The window stays shut on an unfetched year while only empty days are
                    // painted.
                    let _ = app.update(AppMessage::ToggleOnlyEmptyCells);
                    let _ = app.update(AppMessage::OpenAutoFillModal);
                    tick_frames(&mut app, 45);
                    app.card_put_away_for_test(Duration::ZERO);
                    let over = click_window(&mut rig, &mut app, at);
                    assert!(!over.is_empty(), "{at_once}, on the autofill window");
                });
            }
        }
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
            let title = texts(card(&updates, None))[0].0.center();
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

    /// Nothing closes the app under an open folder window, so "Update" and "Install and
    /// restart" do nothing then: they must look it, and say why.
    #[test]
    fn an_open_folder_window_greys_what_a_press_would_not_do() {
        with_lang(Lang::En, || {
            for (case, label, message, reason, operation) in [
                (
                    Case::Found,
                    "Update",
                    "Update(Start)",
                    "The folder window is open. Close it to update.",
                    "A repository operation is running. You can update when it finishes.",
                ),
                (
                    Case::Ready,
                    "Install and restart",
                    "Update(Install)",
                    "The folder window is open. Close it to install.",
                    "A repository operation is running. You can install when it finishes.",
                ),
            ] {
                let dir = tempfile::tempdir().expect("temp dir");
                let mut app = app_in(dir.path(), case);
                let repo = dir.path().join("repo").to_string_lossy().into_owned();
                let loaded = Ok(sample_config_and_status(&repo, 0));
                let _ = app.update(AppMessage::RepoConfigLoaded(loaded));
                // The folder window's task is dropped: nothing opens.
                let _ = app.update(AppMessage::PickRepoFolder);
                tick_frames(&mut app, 45);
                assert!(shows(&app, reason), "{case:?}: {:?}", view_words(&app));
                let at = button(&app, label).center();
                let heard = click_app(&mut app, DEFAULT_VIEWPORT, at);
                assert_eq!(heard, [""; 0], "{case:?}");
                // An operation that runs at the same time is the one that is named.
                app.session.activity_start(ActivityKind::Push);
                assert!(shows(&app, operation) && !shows(&app, reason), "{case:?}");
                app.session.activity_end(ActivityKind::Push, true);
                assert!(shows(&app, reason), "{case:?}");

                let closed = PickFolderResponse { path: None, error: None };
                let _ = app.update(AppMessage::FolderPicked(closed));
                tick_frames(&mut app, 45);
                assert!(!shows(&app, reason), "{case:?}");
                let at = button(&app, label).center();
                assert_eq!(click_app(&mut app, DEFAULT_VIEWPORT, at), [message], "{case:?}");
            }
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
            let failure = "The update did not finish";
            let entry = view_texts(&app, DEFAULT_VIEWPORT)
                .into_iter()
                .find(|(_, text)| text == failure)
                .expect("the way back to the failure");
            assert!(entry.0.x < 300.0, "in the sidebar: {entry:?}");
            click_app(&mut app, DEFAULT_VIEWPORT, entry.0.center());
            assert!(app.updates.card_open(), "it opens the card again");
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
                    rig.frame(0, card(&app.updates, None));
                    assert!(!rig.frame(16, card(&app.updates, None)).asks, "{at}");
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

    fn view_texts(app: &App, size: Size) -> Vec<(Rectangle, String)> {
        register_bundled_fonts_for_test();
        overlay_harness::layout_with_texts(app.view(), size).1
    }

    /// The box of the card's button that says `label`: its words and the padding around them.
    fn button(app: &App, label: &str) -> Rectangle {
        let left = DEFAULT_VIEWPORT.width - EDGE_INSET - WIDTH;
        let (words, _) = view_texts(app, DEFAULT_VIEWPORT)
            .into_iter()
            .find(|(at, text)| text == label && at.x > left && at.y < 500.0)
            .unwrap_or_else(|| panic!("no button {label:?}"));
        Rectangle {
            x: words.x - 14.0,
            y: words.y - 7.0,
            width: words.width + 28.0,
            height: words.height + 14.0,
        }
    }

    /// One click on the window, its messages handed to the app as the runtime would.
    fn click_app(app: &mut App, size: Size, at: Point) -> Vec<String> {
        register_bundled_fonts_for_test();
        let messages = overlay_harness::click_each(app.view(), size, [at]);
        let names = messages.iter().map(|message| format!("{message:?}")).collect();
        for message in messages {
            let _ = app.update(message);
        }
        names
    }

    fn state(app: &App) -> (Phase, bool) {
        (app.updates.phase().clone(), app.updates.card_open())
    }

    /// A failed download whose words take few lines: "Try again" then stands where "Cancel"
    /// comes up.
    fn failed_briefly(dir: &Path) -> App {
        let mut app = app_in(dir, Case::Found);
        let _ = app.update(AppMessage::Update(Message::Start));
        let failure = Message::Downloaded(Err(UpdateError::Network));
        let _ = app.update(AppMessage::Update(failure));
        tick_frames(&mut app, 45);
        app
    }

    /// A download without notes on its way, the card all the way in.
    fn downloading_without_notes(dir: &Path) -> App {
        let mut app = app_in(dir, Case::FoundWithoutNotes);
        let _ = app.update(AppMessage::Update(Message::Start));
        tick_frames(&mut app, 45);
        app
    }

    /// Clicks where `first` and then `second` stand, twice at once: only the first click counts.
    fn double_click(name: &str, make: &dyn Fn(&Path) -> App, first: &str, second: &str) {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut probe = make(dir.path());
        let one = button(&probe, first);
        click_app(&mut probe, DEFAULT_VIEWPORT, one.center());
        let two = button(&probe, second);
        let both = one.intersection(&two);
        let at = both.unwrap_or_else(|| panic!("{name}: {one:?} and {two:?} apart")).center();

        let dir = tempfile::tempdir().expect("temp dir");
        let mut app = make(dir.path());
        assert_eq!(click_app(&mut app, DEFAULT_VIEWPORT, at).len(), 1, "{name}");
        let after = state(&app);
        click_app(&mut app, DEFAULT_VIEWPORT, at);
        assert_eq!(state(&app), after, "{name}: the second half of the double click acted");
        // A click made a moment later is meant. The clock of the frames may have run ahead of
        // the real one, so many frames pass.
        tick_frames(&mut app, 200);
        click_app(&mut app, DEFAULT_VIEWPORT, at);
        assert_ne!(state(&app), after, "{name}: a later click did nothing");
    }

    #[test]
    fn a_double_click_does_not_press_the_button_that_took_the_place() {
        let failed = failed_briefly;
        let found = |dir: &Path| app_in(dir, Case::FoundWithoutNotes);
        let ready = |dir: &Path| app_in(dir, Case::Ready);
        with_lang(Lang::En, || {
            double_click("try again, cancel", &failed, "Try again", "Cancel");
            double_click("try again, hide", &failed, "Try again", "Hide");
            double_click("update, cancel", &found, "Update", "Cancel");
            double_click("cancel, update", &downloading_without_notes, "Cancel", "Update");
            double_click("install, try again", &ready, "Install and restart", "Try again");
            double_click("install, later", &ready, "Install and restart", "Later");
        });
        // "Ẩn" reaches under "Cập nhật"; "Hide" ends before "Update" begins.
        with_lang(Lang::Vi, || {
            double_click("thử lại, hủy", &failed, "Thử lại", "Hủy");
            double_click("thử lại, ẩn", &failed, "Thử lại", "Ẩn");
            double_click("cập nhật, hủy", &found, "Cập nhật", "Hủy");
            double_click("cập nhật, ẩn", &found, "Cập nhật", "Ẩn");
            double_click("hủy, cập nhật", &downloading_without_notes, "Hủy", "Cập nhật");
        });
    }

    #[test]
    fn a_double_click_on_the_sidebar_entry_does_not_change_the_language() {
        // The full sidebar, then the rail.
        for size in [DEFAULT_VIEWPORT, MIN_VIEWPORT] {
            with_lang(Lang::Vi, || {
                let closed = |dir: &Path| {
                    let mut app = app_in(dir, Case::Found);
                    let _ = app.update(AppMessage::Update(Message::Later));
                    tick_frames(&mut app, 45);
                    app
                };
                // Where "EN" (the sidebar) or "VI" (the rail) stands once the entry has gone.
                let dir = tempfile::tempdir().expect("temp dir");
                let mut probe = closed(dir.path());
                let _ = probe.update(AppMessage::Update(Message::Open));
                let language = if size == MIN_VIEWPORT { "VI" } else { "EN" };
                let at = view_texts(&probe, size)
                    .into_iter()
                    .find(|(at, text)| text == language && at.x < 300.0)
                    .expect("the language switch")
                    .0
                    .center();

                let dir = tempfile::tempdir().expect("temp dir");
                let mut app = closed(dir.path());
                let first = click_app(&mut app, size, at);
                assert_eq!(first, ["Update(Open)"], "{size:?}");
                let second = click_app(&mut app, size, at);
                assert_eq!(second.len(), 1, "the switch moved under the pointer: {second:?}");
                assert!(second[0].starts_with("SetLanguage"), "{second:?}");
                assert_eq!(git_canvas_core::lang::current(), Lang::Vi, "{size:?}");
                tick_frames(&mut app, 200);
                let third = click_app(&mut app, size, at);
                assert!(third[0].starts_with("SetLanguage"), "{third:?}");
                if size == DEFAULT_VIEWPORT {
                    assert_eq!(git_canvas_core::lang::current(), Lang::En);
                } else {
                    assert_ne!(git_canvas_core::lang::current(), Lang::Vi);
                }
            });
        }
    }

    /// A hidden download that ends or fails between the two clicks on "Ẩn" brings the card back
    /// under the pointer: the second click must hit neither it nor what lies beside its buttons.
    #[test]
    fn a_card_that_comes_back_by_itself_takes_no_second_click() {
        for (lang, hide, ready, failed) in [
            (Lang::Vi, "Ẩn", "Cài và mở lại", "Thử lại"),
            (Lang::En, "Hide", "Install and restart", "Try again"),
        ] {
            for (reduced, fails) in [(false, false), (false, true), (true, false), (true, true)] {
                with_lang(lang, || {
                    let at_once = format!("{hide}, reduced motion {reduced}, fails {fails}");
                    let dir = tempfile::tempdir().expect("temp dir");
                    let (mut app, mut rig) = painting(dir.path(), Case::Downloading, reduced);
                    let old = button(&app, hide);
                    let (mid, end) = (old.center(), old.position() + iced::Vector::new(
                        old.width - 2.0,
                        old.height - 2.0,
                    ));
                    // The middle of the button and each of its edges.
                    let points = [
                        mid,
                        Point::new(old.x + 2.0, mid.y),
                        Point::new(end.x, mid.y),
                        Point::new(mid.x, old.y + 2.0),
                        Point::new(mid.x, end.y),
                    ];
                    let first = click_window(&mut rig, &mut app, mid);
                    assert_eq!(first, ["Update(Later)"], "{at_once}");
                    let result = if fails {
                        Err(UpdateError::Network)
                    } else {
                        Ok(verified())
                    };
                    let _ = app.update(AppMessage::Update(Message::Downloaded(result)));
                    assert!(app.updates.card_open(), "{at_once}: the card comes back");

                    for (gap, frames) in [(0, 0), (96, 6), (240, 45), (320, 0)] {
                        tick_frames(&mut app, frames);
                        for point in points {
                            app.card_put_away_for_test(Duration::from_millis(gap));
                            let heard = click_window(&mut rig, &mut app, point);
                            assert_eq!(heard, [""; 0], "{at_once}, {gap} ms at {point:?}");
                        }
                    }
                    // A click made a moment later is meant.
                    app.card_put_away_for_test(Duration::from_millis(600));
                    let (label, message) = if fails {
                        (failed, "Update(Start)")
                    } else {
                        (ready, "Update(Install)")
                    };
                    let at = button(&app, label).center();
                    assert_eq!(click_window(&mut rig, &mut app, at), [message], "{at_once}");
                });
            }
        }
    }

    #[test]
    fn a_download_put_aside_is_followed_in_the_sidebar() {
        for (lang, at_42, at_100, title) in [
            (
                Lang::Vi,
                "Đang tải 100.200.300 · 42%",
                "Đang tải 100.200.300 · 100%",
                "Đang tải bản 100.200.300",
            ),
            (
                Lang::En,
                "Downloading 100.200.300 · 42%",
                "Downloading 100.200.300 · 100%",
                "Downloading 100.200.300",
            ),
        ] {
            with_lang(lang, || {
                let dir = tempfile::tempdir().expect("temp dir");
                let mut app = hidden_download(dir.path(), 42);
                assert!(!app.updates.card_open() && !card_drawn(&app));
                assert!(shows(&app, at_42), "{:?}", view_words(&app));
                assert!(!app.needs_animation_frames());
                let _ = app.update(AppMessage::Update(Message::Percent(100)));
                assert!(shows(&app, at_100) && !shows(&app, at_42));
                assert!(!app.needs_animation_frames(), "only the words change");

                let (entry, _) = view_texts(&app, DEFAULT_VIEWPORT)
                    .into_iter()
                    .find(|(_, text)| text == at_100)
                    .expect("entry");
                assert!(entry.height < 20.0, "one line: {entry:?}");
                click_app(&mut app, DEFAULT_VIEWPORT, entry.center());
                tick_frames(&mut app, 45);
                assert!(app.updates.card_open() && shows(&app, title));
                assert!(!shows(&app, at_100), "the card says it now");
            });
        }
    }

    #[test]
    fn a_card_takes_no_press_before_it_can_be_seen() {
        let dir = tempfile::tempdir().expect("temp dir");
        register_bundled_fonts_for_test();
        with_lang(Lang::En, || {
            let updates = updates_in(dir.path(), Case::Found);
            let at = texts(card(&updates, None))
                .into_iter()
                .find(|(_, text)| text == "Update")
                .expect("Update")
                .0
                .center();
            for progress in [0.0, 0.05, 0.3, 0.6, 0.89] {
                let clicked =
                    overlay_harness::click_each(over_an_app_at(&updates, progress), SIZE, [at]);
                assert_eq!(clicked, [], "at {progress}");
                for button in overlay_harness::BUTTONS {
                    let view = over_an_app_at(&updates, progress);
                    assert_eq!(overlay_harness::press(view, SIZE, at, button), [], "at {progress}");
                }
                let view = over_an_app_at(&updates, progress);
                assert_eq!(overlay_harness::scroll(view, SIZE, at), [], "at {progress}");
            }
            let clicked = overlay_harness::click_each(over_an_app_at(&updates, 0.95), SIZE, [at]);
            assert_eq!(clicked, [Under::Card]);
        });
    }

    fn rgb(colour: Color) -> [u8; 3] {
        [colour.r, colour.g, colour.b].map(|v| (v * 255.0).round() as u8)
    }

    #[test]
    fn the_mark_says_how_things_stand() {
        let dir = tempfile::tempdir().expect("temp dir");
        with_lang(Lang::En, || {
            for (case, colour) in [
                (Case::Found, role::PRIMARY),
                (Case::FoundBusy, role::WARNING),
                (Case::FoundFolder, role::WARNING),
                (Case::Downloading, role::PRIMARY),
                (Case::Looking, role::PRIMARY),
                (Case::Ready, role::PRIMARY),
                (Case::ReadyBusy, role::WARNING),
                (Case::ReadyFolder, role::WARNING),
                (Case::Failed, role::DANGER),
                (Case::NotInstalled, role::DANGER),
                #[cfg(windows)]
                (Case::StillRunning, role::DANGER),
            ] {
                let updates = updates_in(dir.path(), case);
                let title = texts(card(&updates, case.held()))[0].0;
                let shot = Rig::new(SIZE.width, SIZE.height).frame(0, card(&updates, case.held()));
                // The mark is 4 wide and 9 before the title.
                let mark = shot.pixel((title.x - 11.0) as u32, title.center_y() as u32);
                assert!(distance(mark, rgb(colour)) <= 8, "{case:?}: {mark:?}");
            }
        });
    }

    /// The most `PRIMARY` pixels in one row between the card's words and its buttons.
    fn bar_length(updates: &Updates, last_button: &str) -> usize {
        let found = texts(card(updates, None));
        let words = found[1].0;
        let buttons = found.iter().find(|(_, text)| text == last_button).expect("button").0;
        let shot = Rig::new(SIZE.width, SIZE.height).frame(0, card(updates, None));
        let left = (SIZE.width - EDGE_INSET - WIDTH + 16.0) as u32;
        ((words.y + words.height) as u32..(buttons.y - 7.0) as u32)
            .map(|y| {
                (left..left + (WIDTH - 32.0) as u32)
                    .filter(|&x| distance(shot.pixel(x, y), rgb(role::PRIMARY)) <= 8)
                    .count()
            })
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn the_bar_shows_how_far_the_download_is() {
        let dir = tempfile::tempdir().expect("temp dir");
        with_lang(Lang::En, || {
            let whole = WIDTH - 32.0;
            let mut updates = updates_in(dir.path(), Case::Downloading);
            for percent in [42, 80] {
                let draft = BTreeMap::new();
                let context = Context {
                    storage_dir: dir.path(),
                    busy: false,
                    unseen: false,
                    today: NaiveDate::from_ymd_opt(2026, 6, 15).expect("date"),
                    year: YearOption::Specific(2026),
                    draft: &draft,
                    only_empty_cells: true,
                };
                let _ = updates.update(Message::Percent(percent), context);
                let want = whole * f32::from(percent) / 100.0;
                let length = bar_length(&updates, "Cancel") as f32;
                assert!((length - want).abs() <= 6.0, "{percent}%: {length} of {whole}");
            }
            // No bar where there is nothing to measure.
            for (case, button) in [(Case::Looking, "Cancel"), (Case::Found, "Update")] {
                assert_eq!(bar_length(&updates_in(dir.path(), case), button), 0, "{case:?}");
            }
        });
    }

    #[test]
    fn the_sidebar_entry_is_there_in_explore_and_beside_an_open_drawer() {
        with_lang(Lang::En, || {
            let dir = tempfile::tempdir().expect("temp dir");
            let entry = "Version 9.9.9 available";
            let mut app = app_in(dir.path(), Case::Found);
            let _ = app.update(AppMessage::Update(Message::Later));
            tick_frames(&mut app, 45);

            let _ = app.update(AppMessage::ToggleDrawer(DrawerTab::Repo));
            tick_frames(&mut app, 45);
            assert!(app.active_drawer.is_some() && shows(&app, entry));
            let _ = app.update(AppMessage::CloseDrawer);
            tick_frames(&mut app, 45);

            let _ = app.update(AppMessage::Explore(explore::Message::Enter));
            tick_frames(&mut app, 90);
            assert!(app.explore.is_open());
            let (at, _) = view_texts(&app, DEFAULT_VIEWPORT)
                .into_iter()
                .find(|(_, text)| text == entry)
                .expect("entry in Explore");
            assert_eq!(click_app(&mut app, DEFAULT_VIEWPORT, at.center()), ["Update(Open)"]);
            tick_frames(&mut app, 45);
            assert!(card_drawn(&app) && shows(&app, "Version 9.9.9 is available"));
        });
    }

    #[test]
    fn a_click_beside_the_card_reaches_the_window_under_it() {
        with_lang(Lang::En, || {
            let dir = tempfile::tempdir().expect("temp dir");
            let mut app = app_in(dir.path(), Case::Found);
            app.toasts.push(ToastKind::Error, "A message", Instant::now());
            let found = view_texts(&app, DEFAULT_VIEWPORT);
            let at = |word: &str| {
                let found = found.iter().find(|(_, text)| text == word);
                found.unwrap_or_else(|| panic!("no {word:?}")).0.center()
            };
            let (step, year) = (at("Target repo"), at("2025"));
            let (_, list) = card_and_toasts(&app, DEFAULT_VIEWPORT);
            let dismiss = Point::new(list.x + list.width - 24.0, list.center_y());
            assert!(card_drawn(&app));
            let clicked = click_app(&mut app, DEFAULT_VIEWPORT, step);
            assert!(clicked.iter().any(|m| m.starts_with("SelectStep")), "{clicked:?}");
            let clicked = click_app(&mut app, DEFAULT_VIEWPORT, year);
            assert!(!clicked.is_empty(), "the year chip left of the card: {year:?}");
            let clicked = click_app(&mut app, DEFAULT_VIEWPORT, dismiss);
            assert!(clicked.iter().any(|m| m.starts_with("DismissToast")), "{clicked:?}");
            assert!(app.updates.card_open(), "the card stays");
        });
    }

    fn four_toasts() -> ToastStack {
        let mut toasts = ToastStack::default();
        for n in 0..4 {
            let words = format!(
                "Could not open the link {n}: https://github.com/a-long-organization-name/a-very-long-repository-path/issues/1234567890"
            );
            toasts.push(ToastKind::Error, words, Instant::now());
        }
        toasts
    }

    /// Where the leftmost drawn pixel of a frame is, when only the toasts are drawn; the right
    /// edge while nothing is drawn yet.
    fn toasts_left(shot: &Shot) -> u32 {
        let backdrop = shot.pixel(0, 0);
        (0..SIZE.width as u32)
            .find(|&x| (0..SIZE.height as u32).any(|y| distance(shot.pixel(x, y), backdrop) > 12))
            .unwrap_or(SIZE.width as u32)
    }

    #[test]
    fn the_toasts_glide_aside_and_back_and_then_rest() {
        let dir = tempfile::tempdir().expect("temp dir");
        register_bundled_fonts_for_test();
        with_lang(Lang::En, || {
            let updates = updates_in(dir.path(), Case::FoundWithLongNotes);
            let toasts = four_toasts();
            let view = |card: bool| -> Element<'_, Message> {
                let card = card.then(|| measured(&updates, None)).flatten();
                make_room(toast_stack(&toasts, |_| Message::Later), card)
            };
            let home = SIZE.width - 20.0 - 360.0;
            let aside = home - WIDTH - 8.0;
            let near = |left: u32, x: f32| (left as f32 - x).abs() <= 16.0;
            for reduced in [false, true] {
                crate::motion::set_reduced_motion(reduced);
                let mut rig = Rig::new(SIZE.width, SIZE.height);
                let mut ms = 0;
                let mut frames = |rig: &mut Rig, card: bool, count: u32| {
                    let mut lefts = Vec::new();
                    let mut asks = false;
                    for _ in 0..count {
                        let shot = rig.frame(ms, view(card));
                        ms += 16;
                        asks = shot.asks;
                        lefts.push(toasts_left(&shot));
                    }
                    (lefts, asks)
                };
                let (lefts, asks) = frames(&mut rig, false, 40);
                assert!(near(lefts[39], home) && !asks, "{lefts:?}");
                for (card, from, to) in [(true, home, aside), (false, aside, home)] {
                    let (lefts, asks) = frames(&mut rig, card, 60);
                    if reduced {
                        assert!(near(lefts[0], to), "{card}: {lefts:?}");
                    } else {
                        assert!(near(lefts[0], from), "{card}: no jump: {lefts:?}");
                        let way = |left: &u32| {
                            (*left as f32 - from).abs() / (to - from).abs() > 0.2
                                && (*left as f32 - to).abs() / (to - from).abs() > 0.2
                        };
                        assert!(lefts.iter().any(way), "{card}: it glides: {lefts:?}");
                    }
                    assert!(near(lefts[59], to) && !asks, "{card}: {lefts:?}");
                }
            }
            crate::motion::set_reduced_motion(false);
        });
    }

    #[test]
    fn a_short_card_leaves_the_toasts_where_they_are() {
        with_lang(Lang::En, || {
            for case in [Case::Found, Case::Downloading, Case::Ready, Case::Failed] {
                let dir = tempfile::tempdir().expect("temp dir");
                let mut app = app_in(dir.path(), case);
                app.toasts.push(ToastKind::Error, "A message", Instant::now());
                app.toasts.push(ToastKind::Error, "Another message", Instant::now());
                for size in [MIN_VIEWPORT, DEFAULT_VIEWPORT] {
                    let (card, toasts) = card_and_toasts(&app, size);
                    assert!(card.height > 50.0, "{card:?}");
                    assert_eq!(toasts.x + toasts.width, size.width - 20.0, "{case:?} {size:?}");
                }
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
                    toasts.intersection(&card).is_none(),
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
