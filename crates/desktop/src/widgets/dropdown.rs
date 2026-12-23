//! iced's pick list with its menu opening out of its field and closing with its rows drawn.
//!
//! The field looks and answers as `iced::widget::pick_list` does. The menu is our own, in iced's
//! scrollable: iced's `Menu` gives its scrollbar a fixed style, which cannot fade with the rest.
//! Unlike iced's it also closes on Escape, and it keeps every click outside it to itself.

use std::cell::Cell;

use iced::advanced::layout::{self, Layout};
use iced::advanced::text::{self, paragraph, Renderer as _};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::keyboard::{self, key};
use iced::overlay::menu;
use iced::widget::{pick_list, scrollable, Scrollable};
use iced::{
    alignment, border, touch, window, Border, Element, Event, Font, Length, Padding, Pixels,
    Point, Rectangle, Renderer, Shadow, Size, Theme, Transformation, Vector,
};

use crate::motion::{self, FrameClock, Progress, CLOSE_STIFFNESS, OPEN_STIFFNESS};

/// Share of its size the menu starts from.
const GROW_FROM: f32 = 0.94;
/// How far the menu travels away from its field as it opens, in px.
const WAY: f32 = 8.0;

type Paragraph = <Renderer as text::Renderer>::Paragraph;
type FieldStyle<'a> = Box<dyn Fn(&Theme, pick_list::Status) -> pick_list::Style + 'a>;
type MenuStyle<'a> = Box<dyn Fn(&Theme) -> menu::Style + 'a>;

pub struct Dropdown<'a, T, M> {
    options: Vec<T>,
    selected: Option<T>,
    on_select: Box<dyn Fn(T) -> M + 'a>,
    placeholder: Option<String>,
    padding: Padding,
    text_size: Option<Pixels>,
    font: Option<Font>,
    width: Length,
    style: FieldStyle<'a>,
    menu_style: MenuStyle<'a>,
}

/// A field showing `selected`, with a menu of `options` that publishes `on_select`.
pub fn dropdown<'a, T, M>(
    options: Vec<T>,
    selected: Option<T>,
    on_select: impl Fn(T) -> M + 'a,
) -> Dropdown<'a, T, M>
where
    T: ToString + PartialEq + Clone + 'a,
    M: Clone + 'a,
{
    Dropdown {
        options,
        selected,
        on_select: Box::new(on_select),
        placeholder: None,
        padding: iced::widget::button::DEFAULT_PADDING,
        text_size: None,
        font: None,
        width: Length::Shrink,
        style: Box::new(pick_list::default),
        menu_style: Box::new(menu::default),
    }
}

impl<'a, T, M> Dropdown<'a, T, M> {
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }

    pub fn text_size(mut self, text_size: impl Into<Pixels>) -> Self {
        self.text_size = Some(text_size.into());
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = Some(font);
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn style(
        mut self,
        style: impl Fn(&Theme, pick_list::Status) -> pick_list::Style + 'a,
    ) -> Self {
        self.style = Box::new(style);
        self
    }

    pub fn menu_style(mut self, style: impl Fn(&Theme) -> menu::Style + 'a) -> Self {
        self.menu_style = Box::new(style);
        self
    }
}

/// Whether the menu is wanted, and how far it is on its way out of the field.
struct Swing {
    open: bool,
    shown: Progress,
}

impl Swing {
    /// Opens or closes, from where the menu is and at the speed it has.
    fn set(&mut self, open: bool) {
        self.open = open;
        let stiffness = if open { OPEN_STIFFNESS } else { CLOSE_STIFFNESS };
        self.shown.aim_with(f32::from(u8::from(open)), stiffness);
        if motion::reduced_motion() {
            self.shown.snap();
        }
    }

    /// Neither open nor still on its way out.
    fn is_gone(&self) -> bool {
        !self.open && self.shown.is_settled()
    }
}

struct State {
    swing: Swing,
    clock: FrameClock,
    /// The row lit in the menu.
    hovered: Option<usize>,
    /// Set by a row as it is chosen, for the menu to close on.
    chosen: Cell<bool>,
    modifiers: keyboard::Modifiers,
    /// What the last redraw showed.
    status: Option<pick_list::Status>,
    /// The labels and the placeholder as measured for a field that shrinks to them.
    labels: Vec<paragraph::Plain<Paragraph>>,
    placeholder: paragraph::Plain<Paragraph>,
    /// The menu's scrollable, which keeps how far it is scrolled.
    menu: Tree,
}

/// The press that opens a menu, chooses in it or closes it.
fn is_press(event: &Event) -> bool {
    matches!(
        event,
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
    )
}

impl<T: ToString + PartialEq + Clone, M> Dropdown<'_, T, M> {
    /// The choice one turn of the wheel away: downwards is the next one.
    fn stepped(&self, turn: f32) -> Option<&T> {
        fn after<'a, T: PartialEq>(
            selected: &T,
            mut options: impl Iterator<Item = &'a T>,
        ) -> Option<&'a T> {
            options.find(|option| *option == selected);
            options.next()
        }
        let selected = self.selected.as_ref();
        if turn < 0.0 {
            match selected {
                Some(selected) => after(selected, self.options.iter()),
                None => self.options.first(),
            }
        } else if turn > 0.0 {
            match selected {
                Some(selected) => after(selected, self.options.iter().rev()),
                None => self.options.last(),
            }
        } else {
            None
        }
    }
}

impl<'a, T, M> Widget<M, Theme, Renderer> for Dropdown<'a, T, M>
where
    T: ToString + PartialEq + Clone + 'a,
    M: Clone + 'a,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            swing: Swing {
                open: false,
                shown: Progress::new(0.0, OPEN_STIFFNESS),
            },
            clock: FrameClock::default(),
            hovered: None,
            chosen: Cell::new(false),
            modifiers: keyboard::Modifiers::default(),
            status: None,
            labels: Vec::new(),
            placeholder: paragraph::Plain::default(),
            menu: Tree::empty(),
        })
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let text_size = self.text_size.unwrap_or_else(|| renderer.default_size());
        let line = text::LineHeight::default().to_absolute(text_size);
        let mut widest = 0.0f32;
        if self.width == Length::Shrink {
            let font = self.font.unwrap_or_else(|| renderer.default_font());
            let measured = text::Text {
                content: "",
                bounds: Size::new(f32::INFINITY, line.into()),
                size: text_size,
                line_height: text::LineHeight::default(),
                font,
                align_x: text::Alignment::Default,
                align_y: alignment::Vertical::Center,
                shaping: text::Shaping::default(),
                wrapping: text::Wrapping::default(),
            };
            state.labels.resize_with(self.options.len(), Default::default);
            for (option, label) in self.options.iter().zip(&mut state.labels) {
                let content = option.to_string();
                let _ = label.update(text::Text {
                    content: &content,
                    ..measured
                });
                widest = widest.max(label.min_width());
            }
            if let Some(content) = &self.placeholder {
                let _ = state.placeholder.update(text::Text {
                    content,
                    ..measured
                });
                widest = widest.max(state.placeholder.min_width());
            }
        }
        let intrinsic = Size::new(widest + text_size.0 + self.padding.left, f32::from(line));
        layout::Node::new(
            limits
                .width(self.width)
                .shrink(self.padding)
                .resolve(self.width, Length::Shrink, intrinsic)
                .expand(self.padding),
        )
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let over = cursor.is_over(layout.bounds());
        match event {
            _ if is_press(event) => {
                if state.swing.open || over {
                    if !state.swing.open {
                        state.hovered = self
                            .options
                            .iter()
                            .position(|option| Some(option) == self.selected.as_ref());
                    }
                    state.swing.set(!state.swing.open);
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { y, .. },
            }) => {
                if state.modifiers.command() && over && !state.swing.open {
                    if let Some(next) = self.stepped(*y) {
                        shell.publish((self.on_select)(next.clone()));
                    }
                    shell.capture_event();
                }
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
            }
            _ => {}
        }

        let status = if state.swing.open {
            pick_list::Status::Opened { is_hovered: over }
        } else if over {
            pick_list::Status::Hovered
        } else {
            pick_list::Status::Active
        };
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            state.status = Some(status);
            let dt = state.clock.dt(*now);
            if motion::reduced_motion() {
                state.swing.shown.snap();
            } else {
                state.swing.shown.step(dt);
            }
            let moving = !state.swing.shown.is_settled();
            state.clock.mark(*now, moving);
            if moving {
                shell.request_redraw();
            }
        } else if state.status.is_some_and(|shown| shown != status) {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _defaults: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let style = (self.style)(theme, state.status.unwrap_or(pick_list::Status::Active));
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: style.border,
                ..renderer::Quad::default()
            },
            style.background,
        );

        let arrow = renderer.default_size();
        renderer.fill_text(
            text::Text {
                content: Renderer::ARROW_DOWN_ICON.to_string(),
                size: arrow,
                line_height: text::LineHeight::default(),
                font: Renderer::ICON_FONT,
                bounds: Size::new(
                    bounds.width,
                    f32::from(text::LineHeight::default().to_absolute(arrow)),
                ),
                align_x: text::Alignment::Right,
                align_y: alignment::Vertical::Center,
                shaping: text::Shaping::Basic,
                wrapping: text::Wrapping::default(),
            },
            Point::new(bounds.x + bounds.width - self.padding.right, bounds.center_y()),
            style.handle_color,
            *viewport,
        );

        let label = self.selected.as_ref().map(ToString::to_string);
        if let Some(label) = label.or_else(|| self.placeholder.clone()) {
            let text_size = self.text_size.unwrap_or_else(|| renderer.default_size());
            renderer.fill_text(
                text::Text {
                    content: label,
                    size: text_size,
                    line_height: text::LineHeight::default(),
                    font: self.font.unwrap_or_else(|| renderer.default_font()),
                    bounds: Size::new(
                        bounds.width - self.padding.x(),
                        f32::from(text::LineHeight::default().to_absolute(text_size)),
                    ),
                    align_x: text::Alignment::Default,
                    align_y: alignment::Vertical::Center,
                    shaping: text::Shaping::default(),
                    wrapping: text::Wrapping::default(),
                },
                Point::new(bounds.x + self.padding.left, bounds.center_y()),
                if self.selected.is_some() {
                    style.text_color
                } else {
                    style.placeholder_color
                },
                *viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        _viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let State {
            swing,
            hovered,
            chosen,
            menu,
            ..
        } = tree.state.downcast_mut::<State>();
        if swing.is_gone() {
            return None;
        }
        let share = swing.shown.value();
        let rows = Rows {
            options: &self.options,
            on_select: &*self.on_select,
            hovered,
            chosen,
            padding: self.padding,
            text_size: self.text_size,
            font: self.font.unwrap_or_else(|| renderer.default_font()),
            style: &*self.menu_style,
            share,
        };
        let list = Scrollable::new(Element::new(rows))
            .width(Length::Fill)
            .style(move |theme, status| faded_scrollbar(scrollable::default(theme, status), share));
        menu.diff(&list as &dyn Widget<M, Theme, Renderer>);
        let field = layout.bounds() + translation;
        Some(overlay::Element::new(Box::new(Menu {
            list,
            tree: menu,
            swing,
            chosen,
            style: &*self.menu_style,
            field,
        })))
    }
}

impl<'a, T, M> From<Dropdown<'a, T, M>> for Element<'a, M>
where
    T: ToString + PartialEq + Clone + 'a,
    M: Clone + 'a,
{
    fn from(dropdown: Dropdown<'a, T, M>) -> Self {
        Element::new(dropdown)
    }
}

fn faded(style: menu::Style, share: f32) -> menu::Style {
    menu::Style {
        background: style.background.scale_alpha(share),
        border: Border {
            color: style.border.color.scale_alpha(share),
            ..style.border
        },
        text_color: style.text_color.scale_alpha(share),
        selected_text_color: style.selected_text_color.scale_alpha(share),
        selected_background: style.selected_background.scale_alpha(share),
        shadow: Shadow {
            color: style.shadow.color.scale_alpha(share),
            ..style.shadow
        },
    }
}

fn faded_scrollbar(mut style: scrollable::Style, share: f32) -> scrollable::Style {
    let rail = &mut style.vertical_rail;
    rail.background = rail.background.map(|fill| fill.scale_alpha(share));
    rail.border.color = rail.border.color.scale_alpha(share);
    rail.scroller.background = rail.scroller.background.scale_alpha(share);
    rail.scroller.border.color = rail.scroller.border.color.scale_alpha(share);
    style
}

/// Where the menu resting at `menu` is drawn while a share `shown` of its way out of the field:
/// smaller about the middle of its edge next to the field, and nearer the field.
fn placed(menu: Rectangle, down: bool, shown: f32) -> Transformation {
    let left = 1.0 - shown;
    let (edge, way) = if down {
        (menu.y, -WAY * left)
    } else {
        (menu.y + menu.height, WAY * left)
    };
    Transformation::translate(menu.center_x(), edge + way)
        * Transformation::scale(1.0 - (1.0 - GROW_FROM) * left)
        * Transformation::translate(-menu.center_x(), -edge)
}

/// The open menu, or the one on its way out, which is drawn and nothing else.
struct Menu<'b, M> {
    list: Scrollable<'b, M, Theme, Renderer>,
    tree: &'b mut Tree,
    swing: &'b mut Swing,
    chosen: &'b Cell<bool>,
    style: &'b dyn Fn(&Theme) -> menu::Style,
    /// Where the field is in the window.
    field: Rectangle,
}

impl<M> Menu<'_, M> {
    /// Whether `menu` rests under its field rather than over it.
    fn is_below(&self, menu: Rectangle) -> bool {
        menu.y >= self.field.y
    }

    /// `cursor` as the resting menu would see it, so that a row is hit where it is drawn.
    /// On its way the menu lies over an edge of the field: the pointer there stays the field's,
    /// so that a second click on it closes the menu and picks nothing.
    fn at_rest(&self, menu: Rectangle, cursor: mouse::Cursor) -> mouse::Cursor {
        let shown = self.swing.shown.value();
        match cursor {
            mouse::Cursor::Available(at) if shown < 1.0 && self.field.contains(at) => {
                mouse::Cursor::Unavailable
            }
            mouse::Cursor::Available(at) if shown < 1.0 => {
                let drawn = placed(menu, self.is_below(menu), shown);
                mouse::Cursor::Available(at * drawn.inverse())
            }
            other => other,
        }
    }
}

impl<M> overlay::Overlay<M, Theme, Renderer> for Menu<'_, M> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let below = bounds.height - (self.field.y + self.field.height);
        let above = self.field.y;
        let down = below > above;
        let limits = layout::Limits::new(
            Size::ZERO,
            Size::new(bounds.width - self.field.x, if down { below } else { above }),
        )
        .width(self.field.width);
        let list = Widget::layout(&mut self.list, self.tree, renderer, &limits);
        let size = list.size();
        // The node has room for the menu's way on the side of its field; the menu rests in it.
        let (top, inset) = if down {
            (self.field.y + self.field.height - WAY, WAY)
        } else {
            (self.field.y - size.height, 0.0)
        };
        layout::Node::with_children(
            Size::new(size.width, size.height + WAY),
            vec![list.move_to(Point::new(0.0, inset))],
        )
        .move_to(Point::new(self.field.x, top))
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let Some(menu) = layout.children().next() else {
            return;
        };
        if !self.swing.open {
            return;
        }
        let bounds = menu.bounds();
        let cursor = self.at_rest(bounds, cursor);
        let outside = is_press(event) && !cursor.is_over(bounds);
        let escape = matches!(
            event,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Escape),
                ..
            })
        );
        if outside || escape {
            self.swing.set(false);
            shell.capture_event();
            shell.request_redraw();
            return;
        }
        Widget::update(
            &mut self.list,
            self.tree,
            event,
            menu,
            cursor,
            renderer,
            clipboard,
            shell,
            &bounds,
        );
        if self.chosen.take() {
            self.swing.set(false);
            shell.request_redraw();
        }
        // A press on the menu is the menu's, also between its rows.
        if is_press(event) {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let Some(menu) = layout.children().next() else {
            return mouse::Interaction::None;
        };
        let bounds = menu.bounds();
        let cursor = self.at_rest(bounds, cursor);
        // `None` hands the pointer to what is under.
        if !self.swing.open || !cursor.is_over(bounds) {
            return mouse::Interaction::None;
        }
        let list =
            Widget::mouse_interaction(&self.list, self.tree, menu, cursor, &bounds, renderer);
        if list == mouse::Interaction::None {
            mouse::Interaction::Idle
        } else {
            list
        }
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        defaults: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let Some(menu) = layout.children().next() else {
            return;
        };
        let shown = self.swing.shown.value();
        if shown <= 0.0 {
            return;
        }
        let bounds = menu.bounds();
        let cursor = if self.swing.open {
            self.at_rest(bounds, cursor)
        } else {
            mouse::Cursor::Unavailable
        };
        let style = faded((self.style)(theme), shown);
        let panel = |renderer: &mut Renderer| {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: style.border,
                    shadow: style.shadow,
                    ..renderer::Quad::default()
                },
                style.background,
            );
            Widget::draw(
                &self.list, self.tree, renderer, theme, defaults, menu, cursor, &bounds,
            );
        };
        if shown >= 1.0 {
            renderer.with_layer(bounds, panel);
        } else {
            let drawn = placed(bounds, self.is_below(bounds), shown);
            renderer.with_layer(layout.bounds(), |renderer| {
                renderer.with_transformation(drawn, panel);
            });
        }
    }
}

/// The menu's rows, as iced's `Menu` lays them out, lights and draws them.
struct Rows<'b, T, M> {
    options: &'b [T],
    on_select: &'b dyn Fn(T) -> M,
    hovered: &'b mut Option<usize>,
    chosen: &'b Cell<bool>,
    padding: Padding,
    text_size: Option<Pixels>,
    font: Font,
    style: &'b dyn Fn(&Theme) -> menu::Style,
    share: f32,
}

impl<T, M> Rows<'_, T, M> {
    fn row_height(&self, renderer: &Renderer) -> f32 {
        let text_size = self.text_size.unwrap_or_else(|| renderer.default_size());
        f32::from(text::LineHeight::default().to_absolute(text_size)) + self.padding.y()
    }

    /// The row under `cursor`.
    fn row_at(
        &self,
        renderer: &Renderer,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<usize> {
        let at = cursor.position_in(bounds)?;
        let row = (at.y / self.row_height(renderer)) as usize;
        (row < self.options.len()).then_some(row)
    }
}

impl<T: ToString + Clone, M> Widget<M, Theme, Renderer> for Rows<'_, T, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<bool>>()
    }

    fn state(&self) -> tree::State {
        // Whether the last redraw had the pointer over the rows.
        tree::State::new(None::<bool>)
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let height = self.row_height(renderer) * self.options.len() as f32;
        layout::Node::new(limits.resolve(Length::Fill, Length::Shrink, Size::new(0.0, height)))
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let row = self.row_at(renderer, bounds, cursor);
        if is_press(event) {
            if let Some((index, option)) = row.and_then(|row| Some((row, self.options.get(row)?))) {
                *self.hovered = Some(index);
                shell.publish((self.on_select)(option.clone()));
                shell.capture_event();
                self.chosen.set(true);
            }
        } else if matches!(
            event,
            // A redraw too: a wheel turn brings another row under a pointer that did not move.
            Event::Mouse(mouse::Event::CursorMoved { .. })
                | Event::Window(window::Event::RedrawRequested(_))
        ) && row.is_some()
            && *self.hovered != row
        {
            *self.hovered = row;
            shell.request_redraw();
        }

        let over = cursor.is_over(bounds);
        let shown = tree.state.downcast_mut::<Option<bool>>();
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            *shown = Some(over);
        } else if shown.is_some_and(|was| was != over) {
            shell.request_redraw();
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _defaults: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let style = faded((self.style)(theme), self.share);
        let bounds = layout.bounds();
        let text_size = self.text_size.unwrap_or_else(|| renderer.default_size());
        let height = self.row_height(renderer);
        // Only the rows on show: a list of hundreds costs no more than a short one.
        let offset = viewport.y - bounds.y;
        let first = (offset / height) as usize;
        let end = (((offset + viewport.height) / height).ceil() as usize).min(self.options.len());
        for (index, option) in self.options.iter().enumerate().take(end).skip(first) {
            let row = Rectangle {
                y: bounds.y + height * index as f32,
                height,
                ..bounds
            };
            let lit = *self.hovered == Some(index);
            if lit {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle {
                            x: row.x + style.border.width,
                            width: row.width - style.border.width * 2.0,
                            ..row
                        },
                        border: border::rounded(style.border.radius),
                        ..renderer::Quad::default()
                    },
                    style.selected_background,
                );
            }
            renderer.fill_text(
                text::Text {
                    content: option.to_string(),
                    bounds: Size::new(f32::INFINITY, row.height),
                    size: text_size,
                    line_height: text::LineHeight::default(),
                    font: self.font,
                    align_x: text::Alignment::Default,
                    align_y: alignment::Vertical::Center,
                    shaping: text::Shaping::default(),
                    wrapping: text::Wrapping::default(),
                },
                Point::new(row.x + self.padding.left, row.center_y()),
                if lit {
                    style.selected_text_color
                } else {
                    style.text_color
                },
                *viewport,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::keyboard::{self, key, Key, Location, Modifiers};
    use iced::overlay::menu;
    use iced::widget::{column, container, pick_list};
    use iced::{mouse, touch, Background, Border, Color, Element, Event, Length, Point, Theme};

    use super::*;
    use crate::glass;
    use crate::motion;
    use crate::theme;
    use crate::widgets::pressable::{pressable, ButtonKind};
    use crate::widgets::test_rig::{Rig, Shot};
    use crate::widgets::wave_link::acted;

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Chose(String),
        Under,
    }

    const OPTIONS: [&str; 3] = ["Một", "Hai", "Ba"];
    const WINDOW: (f32, f32) = (240.0, 300.0);

    // The field of `plain` is 160 x 27.6 at (20, 20); its menu rests at y 47.6..130.4.
    const FIELD: (f32, f32) = (100.0, 33.0);
    const REST_TOP: u32 = 49;
    const REST_BOTTOM: u32 = 129;
    /// A column of the menu without text, inside it at every size.
    const CLEAR: u32 = 150;
    const OUTSIDE: (f32, f32) = (220.0, 280.0);

    /// A menu all in red, so its share of the way shows as its share of red.
    fn red_menu(_theme: &Theme) -> menu::Style {
        let red = Color::from_rgb(1.0, 0.0, 0.0);
        menu::Style {
            background: Background::Color(red),
            border: Border { width: 1.0, color: red, radius: 0.0.into() },
            text_color: Color::BLACK,
            selected_text_color: Color::BLACK,
            selected_background: Background::Color(red),
            shadow: iced::Shadow::default(),
        }
    }

    fn options() -> Vec<String> {
        OPTIONS.iter().map(ToString::to_string).collect()
    }

    fn choice<'a>(names: Vec<String>, selected: Option<String>) -> Dropdown<'a, String, Msg> {
        dropdown(names, selected, Msg::Chose)
            .placeholder("Chọn")
            .padding([6, 10])
            .text_size(12)
            .width(160)
            .style(glass::pick_list_style)
            .menu_style(red_menu)
    }

    fn plain() -> Element<'static, Msg> {
        container(choice(options(), None)).padding(20).into()
    }

    fn rig() -> Rig {
        motion::set_reduced_motion(false);
        motion::take_action();
        Rig::new(WINDOW.0, WINDOW.1)
    }

    fn press() -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
    }

    fn release() -> Event {
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
    }

    fn moved(x: f32, y: f32) -> Event {
        Event::Mouse(mouse::Event::CursorMoved { position: Point::new(x, y) })
    }

    fn escape() -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(key::Named::Escape),
            modified_key: Key::Named(key::Named::Escape),
            physical_key: key::Physical::Code(key::Code::Escape),
            location: Location::Standard,
            modifiers: Modifiers::default(),
            text: None,
            repeat: false,
        })
    }

    /// Moves to `at` and clicks there; what was published.
    fn click(rig: &mut Rig, view: fn() -> Element<'static, Msg>, at: (f32, f32)) -> Vec<Msg> {
        rig.point(at.0, at.1);
        let mut published = rig.send(view(), &[moved(at.0, at.1)]).0;
        published.extend(rig.send(view(), &[press()]).0);
        published.extend(rig.send(view(), &[release()]).0);
        published
    }

    /// Opens the menu of `view` at `FIELD`'s place `at` and returns once it rests.
    fn open(rig: &mut Rig, view: fn() -> Element<'static, Msg>, at: (f32, f32)) -> Shot {
        assert_eq!(click(rig, view, at), vec![]);
        settle(rig, view, 1000)
    }

    fn settle(rig: &mut Rig, view: fn() -> Element<'static, Msg>, from: u64) -> Shot {
        let mut ms = from;
        let mut shot = rig.frame(ms, view());
        while shot.asks {
            ms += 16;
            assert!(ms < from + 2000, "never settles");
            shot = rig.frame(ms, view());
        }
        shot
    }

    /// The red menu's share of opacity at a pixel over the backdrop.
    fn alpha(shot: &Shot, x: u32, y: u32) -> f32 {
        let under = f32::from(Rig::new(8.0, 8.0).frame(0, Element::<Msg>::from(container(
            iced::widget::space(),
        ))).pixel(1, 1)[0]);
        (f32::from(shot.pixel(x, y)[0]) - under) / (255.0 - under)
    }

    /// The lowest row of the window the menu reaches.
    fn bottom(shot: &Shot) -> Option<u32> {
        (48..WINDOW.1 as u32).rev().find(|y| alpha(shot, CLEAR, *y) > 0.02)
    }

    fn worst(a: &[u8], b: &[u8]) -> u8 {
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
    }

    #[test]
    fn opens_from_the_edge_of_its_field() {
        let mut rig = rig();
        click(&mut rig, plain, FIELD);
        rig.frame(1000, plain());
        let mid = rig.frame(1096, plain());
        assert!(mid.asks, "on its way");
        let share = alpha(&mid, CLEAR, REST_TOP + 10);
        assert!(share > 0.2 && share < 0.85, "faded half way: {share}");
        // Smaller and nearer its field: the far end has not arrived, the near end is there.
        assert!(bottom(&mid).expect("drawn") < REST_BOTTOM - 2, "{:?}", bottom(&mid));
        assert!(alpha(&mid, CLEAR, REST_TOP) > 0.2, "it starts at the field");
        // Its sides close in towards the field's middle.
        assert!(alpha(&mid, 21, REST_TOP + 30) < 0.02);
        let done = settle(&mut rig, plain, 1112);
        assert_eq!(bottom(&done), Some(REST_BOTTOM + 1));
        assert!(alpha(&done, 21, REST_TOP + 30) > 0.98);
        assert!(alpha(&done, CLEAR, REST_TOP + 10) > 0.98);
    }

    #[test]
    fn turned_round_mid_way_it_does_not_jump() {
        let mut rig = rig();
        click(&mut rig, plain, FIELD);
        rig.frame(1000, plain());
        let share = |shot: &Shot| alpha(shot, CLEAR, REST_TOP + 10);
        let going = share(&rig.frame(1096, plain()));
        click(&mut rig, plain, OUTSIDE);
        let turned = rig.frame(1112, plain());
        let back = share(&turned);
        assert!(turned.asks);
        assert!(back > 0.15 && (back - going).abs() < 0.3, "{going} then {back}");
        // The field opens it again from where it is.
        click(&mut rig, plain, FIELD);
        let again = share(&rig.frame(1128, plain()));
        assert!(again > 0.1 && (again - back).abs() < 0.3, "{back} then {again}");
        assert!(share(&settle(&mut rig, plain, 1144)) > 0.98);
    }

    #[test]
    fn a_choice_on_the_first_frame_is_published() {
        let mut rig = rig();
        click(&mut rig, plain, FIELD);
        rig.frame(1000, plain());
        // Drawn at 0.94 and 8 px nearer the field, the second row is under y 70; at rest the
        // first one would be.
        let published = click(&mut rig, plain, (100.0, 70.0));
        assert_eq!(published, vec![Msg::Chose("Hai".into())]);
    }

    fn with_a_button_under() -> Element<'static, Msg> {
        let under = pressable(iced::widget::space(), ButtonKind::Secondary, Some(Msg::Under))
            .width(160)
            .height(100);
        container(column![choice(options(), None), under]).padding(20).into()
    }

    #[test]
    fn a_closing_menu_takes_no_click() {
        let mut rig = rig();
        open(&mut rig, with_a_button_under, FIELD);
        // Open, the menu takes the click and the button under it hears nothing.
        let chose = click(&mut rig, with_a_button_under, (100.0, 90.0));
        assert_eq!(chose, vec![Msg::Chose("Hai".into())]);
        // On its way out it is still drawn, and the click goes to the button.
        let closing = rig.frame(3000, with_a_button_under());
        assert!(closing.asks && alpha(&closing, CLEAR, REST_TOP + 10) > 0.5);
        assert_eq!(click(&mut rig, with_a_button_under, (100.0, 90.0)), vec![Msg::Under]);
        let gone = settle(&mut rig, with_a_button_under, 3016);
        assert!(alpha(&gone, CLEAR, REST_TOP + 10) < 0.3);
    }

    fn at_the_bottom() -> Element<'static, Msg> {
        container(choice(options(), None))
            .padding(20)
            .height(Length::Fill)
            .align_bottom(Length::Fill)
            .into()
    }

    #[test]
    fn opens_upwards_at_the_bottom_of_the_window() {
        // The field is at y 252.4..280; the menu rests above it at 169.6..252.4.
        let mut rig = rig();
        click(&mut rig, at_the_bottom, (100.0, 266.0));
        rig.frame(1000, at_the_bottom());
        let mid = rig.frame(1096, at_the_bottom());
        assert!(alpha(&mid, CLEAR, 250) > 0.2, "it starts at the field");
        assert!(alpha(&mid, CLEAR, 171) < 0.02, "the far end has not arrived");
        let done = settle(&mut rig, at_the_bottom, 1112);
        assert!(alpha(&done, CLEAR, 171) > 0.98);
        let published = click(&mut rig, at_the_bottom, (100.0, 183.0));
        assert_eq!(published, vec![Msg::Chose("Một".into())]);
    }

    fn under_a_button() -> Element<'static, Msg> {
        let above = pressable(iced::widget::space(), ButtonKind::Secondary, Some(Msg::Under))
            .width(160)
            .height(20);
        container(column![above, choice(options(), None)]).padding(20).into()
    }

    #[test]
    fn escape_and_a_click_outside_close_it() {
        let closed = rig().frame(0, plain()).pixels().to_vec();
        let mut first = rig();
        open(&mut first, plain, FIELD);
        assert_eq!(first.send(plain(), &[escape()]).0, vec![]);
        first.leave();
        let gone = settle(&mut first, plain, 3000);
        assert!(worst(gone.pixels(), &closed) <= 8);

        // A button before the dropdown in the tree, outside the menu.
        let mut second = rig();
        open(&mut second, under_a_button, (100.0, 53.0));
        assert_eq!(click(&mut second, under_a_button, (100.0, 30.0)), vec![]);
        let gone = settle(&mut second, under_a_button, 3000);
        assert!(alpha(&gone, CLEAR, 90) < 0.02);
        // Closed, the button is a button again.
        assert_eq!(click(&mut second, under_a_button, (100.0, 30.0)), vec![Msg::Under]);
    }

    fn hundreds() -> Element<'static, Msg> {
        let names = (0..300).map(|n| format!("Mục {n}")).collect();
        container(choice(names, None)).padding(20).into()
    }

    #[test]
    fn hundreds_of_options_scroll() {
        let mut rig = rig();
        let shot = open(&mut rig, hundreds, FIELD);
        // It fills the room under its field and no more.
        assert!(alpha(&shot, CLEAR, WINDOW.1 as u32 - 3) > 0.98);
        rig.point(100.0, 100.0);
        let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -2760.0 };
        rig.send(hundreds(), &[Event::Mouse(mouse::Event::WheelScrolled { delta })]);
        rig.frame(3000, hundreds());
        // 2760 px are 100 rows: y 100 shows row (100 - 47.6 + 2760) / 27.6.
        assert_eq!(click(&mut rig, hundreds, (100.0, 100.0)), vec![Msg::Chose("Mục 101".into())]);
    }

    /// `hundreds` with a lit row in blue, so that it can be told from the others.
    fn hundreds_lit_blue() -> Element<'static, Msg> {
        let names = (0..300).map(|n| format!("Mục {n}")).collect();
        let lit_blue = |theme: &Theme| menu::Style {
            selected_background: Background::Color(Color::from_rgb(0.0, 0.0, 1.0)),
            ..red_menu(theme)
        };
        container(choice(names, None).menu_style(lit_blue)).padding(20).into()
    }

    #[test]
    fn after_a_wheel_turn_the_lit_row_is_the_one_under_the_pointer() {
        let lit = |shot: &Shot, y: u32| shot.pixel(CLEAR, y)[2] > 200;
        let mut rig = rig();
        open(&mut rig, hundreds_lit_blue, FIELD);
        rig.point(100.0, 100.0);
        rig.send(hundreds_lit_blue(), &[moved(100.0, 100.0)]);
        // The second row, y 75.2..102.8.
        let before = rig.frame(3000, hundreds_lit_blue());
        assert!(lit(&before, 80) && !lit(&before, 115));
        // 100 rows down with the pointer still: another row is in that place now.
        let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -2760.0 };
        rig.send(hundreds_lit_blue(), &[Event::Mouse(mouse::Event::WheelScrolled { delta })]);
        let after = rig.frame(3016, hundreds_lit_blue());
        assert!(lit(&after, 80) && !lit(&after, 115), "lit under the pointer");
        let published = rig.send(hundreds_lit_blue(), &[press()]).0;
        assert_eq!(published, vec![Msg::Chose("Mục 101".into())]);
    }

    #[test]
    fn a_double_click_on_the_edge_of_the_field_closes_and_picks_nothing() {
        type View = fn() -> Element<'static, Msg>;
        // The menu starts 8 px nearer its field, so at first it lies over the field's edge.
        let cases: [(View, (f32, f32)); 2] =
            [(plain, (100.0, 46.0)), (at_the_bottom, (100.0, 254.0))];
        for (view, edge) in cases {
            for wait in [0, 32] {
                let mut rig = rig();
                assert_eq!(click(&mut rig, view, edge), vec![]);
                rig.frame(1000, view());
                rig.frame(1000 + wait, view());
                assert_eq!(click(&mut rig, view, edge), vec![], "after {wait} ms");
                settle(&mut rig, view, 1100);
                rig.leave();
                let gone = rig.frame(4000, view());
                let closed = self::rig().frame(0, view());
                assert!(worst(gone.pixels(), closed.pixels()) <= 8, "left closed: {edge:?}");
            }
        }
    }

    fn named(count: usize) -> Element<'static, Msg> {
        let names = (0..count).map(|n| format!("Mục {n}")).collect();
        container(choice(names, None)).padding(20).into()
    }

    #[test]
    fn options_that_shrink_under_an_open_menu_leave_no_row_behind() {
        for left in [2, 0] {
            let mut rig = rig();
            open(&mut rig, hundreds, FIELD);
            rig.point(100.0, 100.0);
            rig.send(hundreds(), &[moved(100.0, 100.0)]);
            let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -2760.0 };
            rig.send(hundreds(), &[Event::Mouse(mouse::Event::WheelScrolled { delta })]);
            rig.frame(3000, hundreds());
            // Scrolled and lit a hundred rows down, the list is then cut short.
            let shot = rig.frame(3016, named(left));
            assert!(alpha(&shot, CLEAR, 200) < 0.02, "the menu shrinks with its {left} rows");
            if left == 2 {
                assert!(alpha(&shot, CLEAR, 90) > 0.98);
                rig.point(100.0, 90.0);
                let published = rig.send(named(left), &[moved(100.0, 90.0), press()]).0;
                assert_eq!(published, vec![Msg::Chose("Mục 1".into())]);
            } else {
                rig.point(100.0, 90.0);
                assert_eq!(rig.send(named(left), &[press()]).0, vec![]);
            }
        }
    }

    /// What can stand where the dropdown of `with_a_button_under` stood.
    fn a_button_in_its_place() -> Element<'static, Msg> {
        let button = pressable(iced::widget::space(), ButtonKind::Secondary, Some(Msg::Under))
            .width(160)
            .height(120);
        container(column![button]).padding(20).into()
    }

    #[test]
    fn a_dropdown_that_goes_away_takes_its_menu_with_it() {
        for closing in [false, true] {
            let mut rig = rig();
            open(&mut rig, with_a_button_under, FIELD);
            if closing {
                click(&mut rig, with_a_button_under, OUTSIDE);
                assert!(rig.frame(3000, with_a_button_under()).asks, "on its way out");
            }
            rig.leave();
            let shot = rig.frame(3016, a_button_in_its_place());
            let bare = self::rig().frame(0, a_button_in_its_place());
            assert!(worst(shot.pixels(), bare.pixels()) <= 8, "closing {closing}");
            assert!(!shot.asks, "closing {closing}");
            let published = click(&mut rig, a_button_in_its_place, (100.0, 90.0));
            assert_eq!(published, vec![Msg::Under]);
            // Back again, it is a closed dropdown.
            rig.leave();
            let back = rig.frame(6000, with_a_button_under());
            let fresh = self::rig().frame(0, with_a_button_under());
            assert!(worst(back.pixels(), fresh.pixels()) <= 8, "closing {closing}");
        }
    }

    fn in_a_panel() -> Element<'static, Msg> {
        let content = column![
            iced::widget::space().height(100),
            choice(options(), None),
            iced::widget::space().height(400),
        ];
        container(iced::widget::scrollable(content).height(200)).padding(20).into()
    }

    #[test]
    fn a_menu_in_a_scrolled_panel_opens_at_its_field_on_screen() {
        let mut rig = rig();
        rig.frame(0, in_a_panel());
        rig.point(100.0, 100.0);
        let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -80.0 };
        rig.send(in_a_panel(), &[Event::Mouse(mouse::Event::WheelScrolled { delta })]);
        rig.frame(16, in_a_panel());
        // The field, at y 120 in the panel, now shows at 40..67.6, and its menu under it.
        let shot = open(&mut rig, in_a_panel, (100.0, 53.0));
        assert!(alpha(&shot, CLEAR, 70) > 0.98 && alpha(&shot, CLEAR, 149) > 0.98);
        assert!(alpha(&shot, CLEAR, 153) < 0.02);
        let published = click(&mut rig, in_a_panel, (100.0, 105.0));
        assert_eq!(published, vec![Msg::Chose("Hai".into())]);
    }

    fn at_the_right_edge() -> Element<'static, Msg> {
        container(choice(options(), None))
            .width(Length::Fill)
            .align_right(Length::Fill)
            .padding(iced::Padding { top: 20.0, ..iced::Padding::ZERO })
            .into()
    }

    #[test]
    fn a_field_at_the_right_edge_opens_a_whole_menu() {
        // The field is at x 80..240, the window's edge.
        let mut rig = rig();
        let shot = open(&mut rig, at_the_right_edge, (200.0, 33.0));
        for x in [81, 238] {
            assert!(alpha(&shot, x, 100) > 0.98, "x {x}");
        }
        assert!(alpha(&shot, 78, 100) < 0.02);
        let published = click(&mut rig, at_the_right_edge, (232.0, 90.0));
        assert_eq!(published, vec![Msg::Chose("Hai".into())]);
    }

    #[test]
    fn ctrl_wheel_over_the_field_steps_the_choice() {
        let view = || -> Element<'static, Msg> {
            container(choice(options(), Some("Hai".into()))).padding(20).into()
        };
        let mut rig = rig();
        rig.frame(0, view());
        rig.point(FIELD.0, FIELD.1);
        let held = Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::COMMAND));
        rig.send(view(), &[held]);
        for (turn, next) in [(-1.0, "Ba"), (1.0, "Một")] {
            let delta = mouse::ScrollDelta::Lines { x: 0.0, y: turn };
            let wheel = Event::Mouse(mouse::Event::WheelScrolled { delta });
            assert_eq!(rig.send(view(), &[wheel]).0, vec![Msg::Chose(next.into())]);
        }
    }

    #[test]
    fn a_touch_opens_and_chooses() {
        let touch = |x, y| {
            Event::Touch(touch::Event::FingerPressed {
                id: touch::Finger(1),
                position: Point::new(x, y),
            })
        };
        let mut rig = rig();
        rig.point(FIELD.0, FIELD.1);
        assert_eq!(rig.send(plain(), &[touch(FIELD.0, FIELD.1)]).0, vec![]);
        settle(&mut rig, plain, 1000);
        rig.point(100.0, 90.0);
        let published = rig.send(plain(), &[touch(100.0, 90.0)]).0;
        assert_eq!(published, vec![Msg::Chose("Hai".into())]);
    }

    #[test]
    fn a_choice_says_where_its_field_is() {
        let view = || -> Element<'static, Msg> {
            let list = choice(options(), None);
            container(acted(list, Border::default())).padding(20).into()
        };
        let mut rig = rig();
        rig.frame(0, view());
        assert_eq!(click(&mut rig, view, FIELD), vec![]);
        assert_eq!(motion::take_action(), None, "opening does nothing yet");
        settle(&mut rig, view, 1000);
        assert_eq!(click(&mut rig, view, (100.0, 62.0)), vec![Msg::Chose("Một".into())]);
        let at = motion::take_action().expect("noted");
        assert!((at.x - 100.0).abs() < 1.0 && (at.y - 33.8).abs() < 1.0, "{at:?}");
    }

    #[test]
    fn rest_asks_for_no_frame() {
        let mut rig = rig();
        assert!(!rig.frame(0, plain()).asks);
        assert!(!rig.frame(500, plain()).asks);
        open(&mut rig, plain, FIELD);
        assert!(!rig.frame(3000, plain()).asks, "open and still");
        click(&mut rig, plain, OUTSIDE);
        settle(&mut rig, plain, 4000);
        assert!(!rig.frame(7000, plain()).asks, "closed and still");
    }

    #[test]
    fn reduced_motion_jumps() {
        let mut rig = rig();
        rig.frame(0, plain());
        motion::set_reduced_motion(true);
        click(&mut rig, plain, FIELD);
        let open = rig.frame(16, plain());
        assert!(!open.asks && alpha(&open, CLEAR, REST_TOP + 10) > 0.98);
        assert_eq!(bottom(&open), Some(REST_BOTTOM + 1));
        click(&mut rig, plain, OUTSIDE);
        let gone = rig.frame(32, plain());
        assert!(!gone.asks && bottom(&gone).is_none());
        motion::set_reduced_motion(false);
    }

    type Styles = (
        fn(&Theme, pick_list::Status) -> pick_list::Style,
        &'static str,
    );

    fn real<'a>(selected: Option<String>, width: Length, style: Styles) -> Element<'a, Msg> {
        let list = dropdown(options(), selected, Msg::Chose)
            .placeholder("Khác")
            .padding([6, 10])
            .text_size(12)
            .font(theme::UI_FONT_MEDIUM)
            .width(width)
            .style(style.0)
            .menu_style(glass::pick_list_menu_style);
        container(list).padding(20).into()
    }

    /// The control iced draws, as the app used it.
    fn old<'a>(selected: Option<String>, width: Length, style: Styles) -> Element<'a, Msg> {
        let list = pick_list(options(), selected, Msg::Chose)
            .placeholder("Khác")
            .padding([6, 10])
            .text_size(12)
            .font(theme::UI_FONT_MEDIUM)
            .width(width)
            .style(style.0)
            .menu_style(glass::pick_list_menu_style);
        container(list).padding(20).into()
    }

    fn bar_plain(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
        glass::bar_pick_list_style(false)(theme, status)
    }

    fn bar_selected(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
        glass::bar_pick_list_style(true)(theme, status)
    }

    #[test]
    fn at_rest_the_pixels_equal_the_old_control() {
        let styles: [Styles; 3] = [
            (glass::pick_list_style, "field"),
            (bar_plain, "bar"),
            (bar_selected, "bar, selected"),
        ];
        for style in styles {
            for selected in [None, Some("Hai".to_string())] {
                for width in [Length::Shrink, Length::Fill] {
                    for over in [false, true] {
                        let case = format!("{} {selected:?} {width:?} over {over}", style.1);
                        let (mut new_rig, mut old_rig) = (rig(), rig());
                        if over {
                            new_rig.point(30.0, 33.0);
                            old_rig.point(30.0, 33.0);
                        }
                        let new = new_rig.frame(0, real(selected.clone(), width, style));
                        let was = old_rig.frame(0, old(selected.clone(), width, style));
                        assert!(!new.asks, "{case}");
                        assert!(worst(new.pixels(), was.pixels()) <= 8, "closed: {case}");
                        // And open, once it has arrived.
                        new_rig.point(30.0, 33.0);
                        old_rig.point(30.0, 33.0);
                        new_rig.send(real(selected.clone(), width, style), &[press()]);
                        old_rig.send(old(selected.clone(), width, style), &[press()]);
                        let mut ms = 1000;
                        let mut new = new_rig.frame(ms, real(selected.clone(), width, style));
                        while new.asks {
                            ms += 16;
                            assert!(ms < 3000, "never settles: {case}");
                            new = new_rig.frame(ms, real(selected.clone(), width, style));
                        }
                        let was = old_rig.frame(ms, old(selected.clone(), width, style));
                        assert!(worst(new.pixels(), was.pixels()) <= 8, "open: {case}");
                    }
                }
            }
        }
    }
}
