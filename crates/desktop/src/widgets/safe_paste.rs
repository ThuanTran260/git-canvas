//! What a paste may bring into the app. The text shaper ends the process on a paragraph
//! separator between letters of two directions, and a field shapes a paste before the app hears
//! of it, so the clipboard is cleaned on its way to the fields.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{clipboard, mouse, overlay, renderer, Clipboard, Shell};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

/// `content`, whose fields read a cleaned clipboard. It goes around a whole view. An overlay is
/// handed the clipboard past it, and none of the app's holds a field.
pub fn safe_paste<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(SafePaste { content: content.into() })
}

/// The clipboard as the fields may read it.
struct Safe<'a>(&'a mut dyn Clipboard);

impl Clipboard for Safe<'_> {
    fn read(&self, kind: clipboard::Kind) -> Option<String> {
        self.0.read(kind).map(|text| clean(&text))
    }

    fn write(&mut self, kind: clipboard::Kind, contents: String) {
        self.0.write(kind, contents);
    }
}

/// Every way to end a line becomes "\n", and the other controls but the tab go. Direction marks
/// stay: they can be part of a path.
fn clean(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter_map(|c| match c {
            '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => Some('\n'),
            '\n' | '\t' => Some(c),
            c => (!c.is_control()).then_some(c),
        })
        .collect()
}

/// Takes no place of its own: tree and layout are the content's.
struct SafePaste<'a, Message> {
    content: Element<'a, Message>,
}

impl<Message> Widget<Message, Theme, Renderer> for SafePaste<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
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
        self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            tree,
            event,
            layout,
            cursor,
            renderer,
            &mut Safe(clipboard),
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use git_canvas_core::workflow::StepId;
    use iced::advanced::widget::operation::{Focusable, TextInput};
    use iced::advanced::widget::Id;
    use iced::keyboard::{self, key};
    use iced::{window, Point};
    use iced_runtime::user_interface::{Cache, UserInterface};

    use super::*;
    use crate::app::tests::{synced_ready_app, tick_frames};
    use crate::app::{App, Message};
    use crate::theme;
    use crate::views::steps::step_repo::REPO_PATH_INPUT_ID;

    /// Two paragraphs of different direction that iced takes for one line.
    const HOSTILE: &str = "ab\u{2029}\u{5d0}\u{5d1}";

    #[test]
    fn line_ends_become_newlines_and_controls_go() {
        assert_eq!(clean("a\r\nb\rc\u{85}d\u{2028}e\u{2029}f\ng"), "a\nb\nc\nd\ne\nf\ng");
        assert_eq!(clean("a\0\u{b}\u{c}\u{1b}\u{1c}\u{1f}\u{7f}\u{9f}b\tc"), "ab\tc");
        // Direction marks can be part of a path, and joiners of an emoji.
        let kept = "C:\\\u{200f}\u{5d0}\u{5d1}\\\u{202b}x\u{202c} \u{2066}y\u{2069} 👨\u{200d}👩";
        assert_eq!(clean(kept), kept);
    }

    struct Held {
        text: String,
        written: Vec<String>,
    }

    impl Clipboard for Held {
        fn read(&self, _kind: clipboard::Kind) -> Option<String> {
            Some(self.text.clone())
        }

        fn write(&mut self, _kind: clipboard::Kind, contents: String) {
            self.written.push(contents);
        }
    }

    /// Where the fields of a view are.
    #[derive(Default)]
    struct Fields {
        inputs: Vec<(Option<Id>, Rectangle)>,
        focusables: Vec<Rectangle>,
    }

    impl Operation for Fields {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn text_input(&mut self, id: Option<&Id>, bounds: Rectangle, _state: &mut dyn TextInput) {
            self.inputs.push((id.cloned(), bounds));
        }

        fn focusable(&mut self, _id: Option<&Id>, bounds: Rectangle, _state: &mut dyn Focusable) {
            self.focusables.push(bounds);
        }
    }

    #[derive(Clone, Copy)]
    enum Field {
        RepoPath,
        /// The only field that takes the focus and is no `text_input`.
        Templates,
    }

    impl Field {
        fn place(self, fields: &Fields) -> Rectangle {
            match self {
                Self::RepoPath => {
                    let id = Some(Id::new(REPO_PATH_INPUT_ID));
                    fields.inputs.iter().find(|(at, _)| *at == id).expect("the repo path").1
                }
                Self::Templates => {
                    let is_input = |at: &Rectangle| fields.inputs.iter().any(|(_, of)| of == at);
                    let mut others = fields.focusables.iter().filter(|at| !is_input(at));
                    let editor = *others.next().expect("the template editor");
                    assert_eq!(others.next(), None, "{:?}", fields.focusables);
                    editor
                }
            }
        }

        fn step(self) -> StepId {
            match self {
                Self::RepoPath => StepId::Repo,
                Self::Templates => StepId::Commits,
            }
        }
    }

    fn app_at(field: Field) -> App {
        let mut app = synced_ready_app();
        let _ = app.update(Message::ToggleScheduleSettings);
        let _ = app.update(Message::SelectStep(field.step()));
        tick_frames(&mut app, 200);
        app
    }

    fn ctrl(letter: &'static str, code: key::Code) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Character(letter.into()),
            modified_key: keyboard::Key::Character(letter.into()),
            physical_key: key::Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::CTRL,
            text: None,
            repeat: false,
        })
    }

    /// Clicks into `field` of the app's view and presses `keys` with Ctrl held; what the view
    /// publishes reaches the app, which is then drawn again.
    fn press_in(app: &mut App, field: Field, keys: &[Event], clipboard: &mut Held) {
        // High enough that no field is scrolled away.
        let size = Size::new(1360.0, 2000.0);
        let mut renderer = theme::test_renderer(13.0);
        let redraw = Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
        let mut published = Vec::new();
        let mut ui = UserInterface::build(app.view(), size, Cache::new(), &mut renderer);
        let away = mouse::Cursor::Unavailable;
        let first = std::slice::from_ref(&redraw);
        let _ = ui.update(first, away, &mut renderer, clipboard, &mut published);
        let mut fields = Fields::default();
        ui.operate(&renderer, &mut fields);
        let bounds = field.place(&fields);
        let cursor = mouse::Cursor::Available(Point::new(bounds.center_x(), bounds.center_y()));
        let mut events = vec![
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::CTRL)),
        ];
        events.extend_from_slice(keys);
        let _ = ui.update(&events, cursor, &mut renderer, clipboard, &mut published);
        let cache = ui.into_cache();
        for message in published {
            let _ = app.update(message);
        }
        let mut ui = UserInterface::build(app.view(), size, cache, &mut renderer);
        let _ = ui.update(&[redraw], away, &mut renderer, clipboard, &mut Vec::new());
    }

    /// Pastes `text` over what `field` holds and answers with the app.
    fn paste(field: Field, text: &str) -> App {
        let mut app = app_at(field);
        let mut clipboard = Held { text: text.into(), written: Vec::new() };
        let keys = [ctrl("a", key::Code::KeyA), ctrl("v", key::Code::KeyV)];
        press_in(&mut app, field, &keys, &mut clipboard);
        app
    }

    /// A shaper that ends on a text also poisons the fonts of its process, so such a case runs
    /// in a process of its own: this test program again, with only the test `name`. `true` when
    /// that is done, `false` in that process.
    fn apart(name: &str) -> bool {
        if std::env::var_os("SAFE_PASTE_APART").is_some() {
            return false;
        }
        let test = format!("widgets::safe_paste::tests::{name}");
        let done = Command::new(std::env::current_exe().expect("this program"))
            .args(["--exact", &test, "--nocapture"])
            .env("SAFE_PASTE_APART", "1")
            .stdin(Stdio::null())
            .output()
            .expect("start the case");
        let said = String::from_utf8_lossy(&done.stdout);
        let why = String::from_utf8_lossy(&done.stderr);
        assert!(done.status.success() && said.contains("1 passed"), "{said}\n{why}");
        true
    }

    #[test]
    fn a_paragraph_separator_pasted_into_a_text_field_does_not_end_the_app() {
        if apart("a_paragraph_separator_pasted_into_a_text_field_does_not_end_the_app") {
            return;
        }
        let app = paste(Field::RepoPath, HOSTILE);
        assert_eq!(app.repo_path_draft.as_deref(), Some("ab\u{5d0}\u{5d1}"));
    }

    #[test]
    fn a_paragraph_separator_pasted_into_the_templates_makes_a_line() {
        if apart("a_paragraph_separator_pasted_into_the_templates_makes_a_line") {
            return;
        }
        let app = paste(Field::Templates, HOSTILE);
        assert_eq!(app.schedule_templates_editor.text().trim_end(), "ab\n\u{5d0}\u{5d1}");
    }

    #[test]
    fn a_harmless_paste_is_unchanged() {
        let path = "C:\\Thư mục\\\u{200f}\u{5d0}\u{5d1} 中 🚀";
        assert_eq!(paste(Field::RepoPath, path).repo_path_draft.as_deref(), Some(path));
        let app = paste(Field::Templates, "một {date}\r\nhai\nba");
        assert_eq!(app.schedule_templates_editor.text().trim_end(), "một {date}\nhai\nba");
    }

    #[test]
    fn copy_writes_the_text_as_it_is() {
        let held = "a\u{200f}\u{5d0}\u{202b}b";
        let mut app = app_at(Field::RepoPath);
        let _ = app.update(Message::RepoPathInput(held.into()));
        let mut clipboard = Held { text: String::new(), written: Vec::new() };
        let keys = [ctrl("a", key::Code::KeyA), ctrl("c", key::Code::KeyC)];
        press_in(&mut app, Field::RepoPath, &keys, &mut clipboard);
        assert_eq!(clipboard.written, [held]);
    }
}
