use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, renderer, Clipboard, Renderer as _, Shell};
use iced::widget::{button, container, opaque, row, space, text};
use iced::{
    window, Alignment, Background, Border, Color, Element, Event, Length, Point, Rectangle,
    Renderer, Shadow, Size, Theme, Vector,
};

use crate::anim::{OVERLAY_IN_SECS, OVERLAY_OUT_SECS};
use crate::glass;
use crate::motion::{self, Fade, FrameClock, Spring};
use crate::widgets::pressable::{mix_background, pressable, ButtonKind};
use crate::theme::{role, space as space_tokens, UI_FONT};
use crate::views::inspector::ACTION_AREA_H;

pub const DEFAULT_TOAST_LIFETIME: Duration = Duration::from_millis(3500);
pub const MAX_VISIBLE_TOASTS: usize = 4;
/// Gap between the toasts and the window's top and right edges.
const EDGE_INSET: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastKind {
    fn accent_color(self) -> Color {
        match self {
            Self::Info => role::PRIMARY,
            Self::Success => role::SUCCESS,
            Self::Warning => role::WARNING,
            Self::Error => role::DANGER,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastItem {
    pub id: u64,
    pub kind: ToastKind,
    pub message: String,
    pub created_at: Instant,
    /// `None` keeps the toast until the user dismisses it.
    pub lifetime: Option<Duration>,
}

#[derive(Debug, Default, Clone)]
pub struct ToastStack {
    items: Vec<ToastItem>,
    next_id: u64,
}

impl ToastStack {
    pub fn push(&mut self, kind: ToastKind, message: impl Into<String>, now: Instant) -> u64 {
        // Many hold what git or gh said.
        let message = git_canvas_core::browse::patch::drawable(&message.into());

        if let Some(pos) = self
            .items
            .iter()
            .position(|item| item.kind == kind && item.message == message)
        {
            let mut existing = self.items.remove(pos);
            existing.created_at = now;
            let id = existing.id;
            self.items.push(existing);
            return id;
        }

        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        self.items.push(ToastItem {
            id,
            kind,
            message,
            created_at: now,
            lifetime: (kind != ToastKind::Error).then_some(DEFAULT_TOAST_LIFETIME),
        });

        while self.items.len() > MAX_VISIBLE_TOASTS {
            // Older non-errors go first, then the oldest error, so the toast
            // being pushed always stays visible.
            let oldest = self
                .items
                .iter()
                .position(|item| item.kind != ToastKind::Error && item.id != id)
                .unwrap_or(0);
            self.items.remove(oldest);
        }

        id
    }

    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        self.items.len() != before
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        let before = self.items.len();
        self.items.retain(|item| {
            item.lifetime
                .is_none_or(|lifetime| now.saturating_duration_since(item.created_at) < lifetime)
        });
        self.items.len() != before
    }

    pub fn has_active(&self) -> bool {
        !self.items.is_empty()
    }

    /// True when some toast will expire on its own, so ticks are still needed.
    pub fn has_expiring(&self) -> bool {
        self.items.iter().any(|item| item.lifetime.is_some())
    }

    pub fn items(&self) -> &[ToastItem] {
        &self.items
    }
}

/// How far to the right a toast starts from, and leaves towards, px.
const SLIDE_PX: f32 = 32.0;
const GAP: f32 = 8.0;
const MAX_WIDTH: f32 = 360.0;
/// Critically damped spring that carries a toast to its new place in the stack.
const MOVE_STIFFNESS: f32 = 500.0;
const MOVE_LAND_DISTANCE: f32 = 0.4;
const MOVE_LAND_SPEED: f32 = 20.0;

fn dismiss_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => role::LABEL,
        button::Status::Active | button::Status::Disabled => role::SECONDARY_LABEL,
    };
    let background = match status {
        button::Status::Hovered => Some(Background::Color(role::CONTROL_SOLID)),
        button::Status::Pressed => Some(Background::Color(role::BORDER_SOLID)),
        button::Status::Active | button::Status::Disabled => None,
    };
    button::Style {
        background,
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 4.0.into(),
        },
        ..button::Style::default()
    }
}

/// One card, `alpha` of the way in: every colour of it is scaled by that.
fn card<'a, Message: Clone + 'a>(
    item: &ToastItem,
    alpha: f32,
    on_dismiss: Message,
) -> Element<'a, Message> {
    let accent = item.kind.accent_color().scale_alpha(alpha);
    let accent_bar = container(space::Space::new().width(4).height(20)).style(move |_| {
        container::Style {
            background: Some(Background::Color(accent)),
            border: Border {
                radius: 2.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        }
    });
    let close = pressable(text("×").size(15), ButtonKind::Secondary, Some(on_dismiss))
        .padding([2, 7])
        .style(dismiss_button_style)
        .opacity(alpha);

    let card = container(
        row![
            accent_bar,
            text(item.message.clone())
                .font(UI_FONT)
                .size(13)
                .color(role::LABEL.scale_alpha(alpha))
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
            close,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([10, 12])
    .width(Length::Fill)
    .style(move |theme| {
        let style = glass::toast_card_style(theme);
        container::Style {
            background: mix_background(style.background, None, 1.0 - alpha),
            text_color: style.text_color.map(|color| color.scale_alpha(alpha)),
            border: Border {
                color: style.border.color.scale_alpha(alpha),
                ..style.border
            },
            shadow: Shadow {
                color: style.shadow.color.scale_alpha(alpha),
                ..style.shadow
            },
            ..style
        }
    });

    // Only the card blocks the pointer; the area around it stays click-through.
    opaque(card)
}

/// What the tree keeps of one toast, also after it has left the stack.
struct Entry {
    item: ToastItem,
    tree: Tree,
    /// `None` until the first redraw; then 0 is out and 1 is in.
    presence: Option<Fade<f32>>,
    /// How far above its resting place it still is, px; runs to 0.
    moved: Spring,
    /// Distance of its bottom edge from the bottom of the window.
    from_bottom: Option<f32>,
    size: Size,
    leaving: bool,
}

impl Entry {
    fn new(item: ToastItem) -> Self {
        Self {
            item,
            tree: Tree::empty(),
            presence: None,
            moved: Spring::new(0.0, MOVE_STIFFNESS),
            from_bottom: None,
            size: Size::ZERO,
            leaving: false,
        }
    }

    fn alpha(&self) -> f32 {
        self.presence.map_or(1.0, |presence| presence.value())
    }

    /// Where it is drawn, relative to where it rests.
    fn offset(&self) -> Vector {
        Vector::new((1.0 - self.alpha()) * SLIDE_PX, self.moved.value)
    }
}

#[derive(Default)]
struct LayerState {
    /// Oldest first, as the stack; leaving ones keep their place among them.
    entries: Vec<Entry>,
    clock: FrameClock,
}

impl LayerState {
    /// Takes over the stack's items; ones that are gone stay as leaving.
    fn follow(&mut self, items: &[ToastItem]) {
        for entry in &mut self.entries {
            match items.iter().find(|item| item.id == entry.item.id) {
                Some(item) => {
                    entry.item = item.clone();
                    entry.leaving = false;
                }
                None => entry.leaving = true,
            }
        }
        // Put the ones present into the stack's order, without moving the leaving ones.
        for (place, item) in items.iter().enumerate() {
            let at = self
                .entries
                .iter()
                .position(|entry| entry.item.id == item.id);
            let entry = match at {
                Some(at) => self.entries.remove(at),
                None => Entry::new(item.clone()),
            };
            let present = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, other)| !other.leaving)
                .nth(place)
                .map_or(self.entries.len(), |(index, _)| index);
            self.entries.insert(present, entry);
        }
    }
}

/// The toasts in the window's lower right corner. They fade and slide in and out, and move
/// smoothly to make room; all of that lives in the widget tree.
struct ToastLayer<'a, Message> {
    items: &'a [ToastItem],
    on_dismiss: Box<dyn Fn(u64) -> Message + 'a>,
    /// One per entry of the state, as of the last layout or frame.
    cards: Vec<Element<'a, Message>>,
}

impl<'a, Message: Clone + 'a> ToastLayer<'a, Message> {
    fn card_of(&self, entry: &Entry) -> Element<'a, Message> {
        card_of_parts(entry, &self.on_dismiss)
    }

    /// One redraw: steps every fade and move, drops the toasts that have left and rebuilds
    /// the cards in their new colours. True when a card was dropped.
    fn step(&mut self, state: &mut LayerState, now: Instant, shell: &mut Shell<'_, Message>) -> bool {
        let dt = state.clock.dt(now);
        let reduced = motion::reduced_motion();
        let mut moving = false;
        for entry in &mut state.entries {
            let target = if entry.leaving { 0.0 } else { 1.0 };
            let presence = entry
                .presence
                .get_or_insert_with(|| Fade::new(if reduced { target } else { 0.0 }));
            presence.aim(target);
            if reduced {
                presence.snap();
                entry.moved.snap();
            } else {
                let secs = if entry.leaving {
                    OVERLAY_OUT_SECS
                } else {
                    OVERLAY_IN_SECS
                };
                presence.step(dt, secs);
                entry.moved.step(dt);
                if entry.moved.value.abs() < MOVE_LAND_DISTANCE
                    && entry.moved.velocity.abs() < MOVE_LAND_SPEED
                {
                    entry.moved.snap();
                }
            }
            moving |= !presence.is_settled() || !entry.moved.is_settled();
        }
        state.clock.mark(now, moving);

        let gone = |entry: &Entry| {
            entry.leaving && entry.presence.is_some_and(|p| p.is_settled())
        };
        let removed = state.entries.iter().any(gone);
        if removed {
            let mut keep = state.entries.iter().map(|entry| !gone(entry));
            self.cards.retain(|_| keep.next().unwrap_or(true));
            state.entries.retain(|entry| !gone(entry));
            shell.invalidate_layout();
        }
        // The same cards in their new colours: their size does not depend on them.
        for (entry, card) in state.entries.iter().zip(&mut self.cards) {
            *card = card_of_parts(entry, &self.on_dismiss);
        }
        if moving {
            shell.request_redraw();
        }
        removed
    }
}

/// The nodes of the live cards and of the leaving ones, in entry order within each.
fn card_layouts<'b>(
    layout: Layout<'b>,
    entries: &[Entry],
) -> impl Iterator<Item = Layout<'b>> + use<'b> {
    let mut groups = layout.children();
    let mut live = groups.next().into_iter().flat_map(Layout::children);
    let mut leaving = groups.next().into_iter().flat_map(Layout::children);
    entries
        .iter()
        .filter_map(|entry| if entry.leaving { leaving.next() } else { live.next() })
        .collect::<Vec<_>>()
        .into_iter()
}

impl<'a, Message: Clone + 'a> Widget<Message, Theme, Renderer> for ToastLayer<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<LayerState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(LayerState::default())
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
        let state = tree.state.downcast_mut::<LayerState>();
        state.follow(self.items);
        self.cards = state.entries.iter().map(|entry| self.card_of(entry)).collect();

        // The bottom inset clears the inspector's action row, whose buttons a toast (an
        // error one never expires) must not cover.
        let bottom = space_tokens::WINDOW_PAD + ACTION_AREA_H + 8.0;
        let width = (size.width - 2.0 * EDGE_INSET).clamp(0.0, MAX_WIDTH);
        let room = (size.height - EDGE_INSET - bottom).max(0.0);
        let card_limits = layout::Limits::new(Size::ZERO, Size::new(width, room));
        let left = size.width - EDGE_INSET - width;

        let mut above = bottom;
        let mut live = Vec::new();
        let mut leaving = Vec::new();
        // Newest at the bottom: from the end of the stack upwards.
        for (entry, card) in state.entries.iter_mut().zip(&mut self.cards).rev() {
            entry.tree.diff(&*card);
            let node = card
                .as_widget_mut()
                .layout(&mut entry.tree, renderer, &card_limits);
            if entry.leaving {
                // It stays where it was and takes no room.
                let from_bottom = entry.from_bottom.unwrap_or(bottom);
                let y = size.height - from_bottom - entry.size.height;
                leaving.push(node.move_to(Point::new(left, y)));
            } else {
                entry.size = node.size();
                if let Some(before) = entry.from_bottom {
                    entry.moved.value += above - before;
                }
                entry.from_bottom = Some(above);
                let y = size.height - above - entry.size.height;
                live.push(node.move_to(Point::new(left, y)));
                above += entry.size.height + GAP;
            }
        }
        live.reverse();
        leaving.reverse();

        let top = live.first().map_or(size.height - bottom, |node| node.bounds().y);
        let list_height = (size.height - bottom - top).max(0.0);
        let live = live
            .into_iter()
            .map(|node| {
                let at = node.bounds().position();
                node.move_to(Point::new(at.x - left, at.y - top))
            })
            .collect();
        let list = layout::Node::with_children(Size::new(width, list_height), live)
            .move_to(Point::new(left, top));
        let leaving = layout::Node::with_children(size, leaving);
        layout::Node::with_children(size, vec![list, leaving])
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
        let state = tree.state.downcast_mut::<LayerState>();
        let redraw = match event {
            Event::Window(window::Event::RedrawRequested(now)) => Some(*now),
            _ => None,
        };
        let removed = redraw.is_some_and(|now| self.step(state, now, shell));
        // The nodes of a layout with a card gone no longer match; the next one will.
        if removed {
            return;
        }
        let layouts = card_layouts(layout, &state.entries);
        for ((entry, card), layout) in state.entries.iter_mut().zip(&mut self.cards).zip(layouts) {
            // A leaving card is only seen.
            if entry.leaving && redraw.is_none() {
                continue;
            }
            let offset = entry.offset();
            let cursor = match cursor.position() {
                Some(at) if !entry.leaving => mouse::Cursor::Available(at - offset),
                _ => mouse::Cursor::Unavailable,
            };
            card.as_widget_mut().update(
                &mut entry.tree,
                event,
                layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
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
        let state = tree.state.downcast_ref::<LayerState>();
        let layouts = card_layouts(layout, &state.entries);
        for ((entry, card), layout) in state.entries.iter().zip(&self.cards).zip(layouts) {
            let offset = entry.offset();
            let cursor = match cursor.position() {
                Some(at) if !entry.leaving => mouse::Cursor::Available(at - offset),
                _ => mouse::Cursor::Unavailable,
            };
            // A layer per card: the text of one must not lie on top of another.
            renderer.with_layer(*viewport, |renderer| {
                renderer.with_translation(offset, |renderer| {
                    card.as_widget().draw(
                        &entry.tree,
                        renderer,
                        theme,
                        style,
                        layout,
                        cursor,
                        viewport,
                    );
                });
            });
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
        let state = tree.state.downcast_ref::<LayerState>();
        let layouts = card_layouts(layout, &state.entries);
        state
            .entries
            .iter()
            .zip(&self.cards)
            .zip(layouts)
            .filter(|((entry, _), _)| !entry.leaving)
            .map(|((entry, card), layout)| {
                let cursor = cursor.position().map_or(mouse::Cursor::Unavailable, |at| {
                    mouse::Cursor::Available(at - entry.offset())
                });
                card.as_widget().mouse_interaction(
                    &entry.tree,
                    layout,
                    cursor,
                    viewport,
                    renderer,
                )
            })
            .max()
            .unwrap_or_default()
    }
}

fn card_of_parts<'a, Message: Clone + 'a>(
    entry: &Entry,
    on_dismiss: &(dyn Fn(u64) -> Message + 'a),
) -> Element<'a, Message> {
    card(&entry.item, entry.alpha(), on_dismiss(entry.item.id))
}

pub fn toast_stack<'a, Message: Clone + 'a>(
    stack: &'a ToastStack,
    on_dismiss: impl Fn(u64) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(ToastLayer {
        items: stack.items(),
        on_dismiss: Box::new(on_dismiss),
        cards: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::guide_zone::overlay_harness;
    use iced::widget::{mouse_area, Stack};
    use iced::{Point, Size};

    #[test]
    fn toasts_stay_above_the_inspector_action_row() {
        let size = Size::new(1360.0, 860.0);
        let mut stack = ToastStack::default();
        stack.push(ToastKind::Error, "Push failed", Instant::now());
        let node = overlay_harness::layout(toast_stack(&stack, |id| id), size);

        // Container -> list -> the one card.
        let list = &node.children()[0];
        let card_bottom = list.bounds().y + list.bounds().height;
        let row_top = size.height - space_tokens::WINDOW_PAD - ACTION_AREA_H;
        assert!(card_bottom <= row_top, "{card_bottom} > {row_top}");
    }

    #[test]
    fn toast_stack_auto_expires_after_3500ms() {
        let t0 = Instant::now();
        let mut stack = ToastStack::default();
        assert!(!stack.has_active());

        stack.push(ToastKind::Success, "Đã push xong", t0);
        assert!(stack.has_active());
        assert_eq!(stack.items().len(), 1);

        // Still active before 3.5s
        assert!(!stack.tick(t0 + Duration::from_millis(3499)));
        assert!(stack.has_active());

        // Expired at 3.5s
        assert!(stack.tick(t0 + Duration::from_millis(3500)));
        assert!(!stack.has_active());
        assert!(stack.items().is_empty());
    }

    #[test]
    fn toast_stack_explicit_dismiss_and_cap_four() {
        let t0 = Instant::now();
        let mut stack = ToastStack::default();
        let id1 = stack.push(ToastKind::Info, "Msg 1", t0);
        let id2 = stack.push(ToastKind::Success, "Msg 2", t0 + Duration::from_millis(10));
        let _id3 = stack.push(ToastKind::Error, "Msg 3", t0 + Duration::from_millis(20));
        let _id4 = stack.push(ToastKind::Info, "Msg 4", t0 + Duration::from_millis(30));
        let _id5 = stack.push(ToastKind::Success, "Msg 5", t0 + Duration::from_millis(40));

        // Capped at 4 visible (oldest id1 dropped)
        assert_eq!(stack.items().len(), 4);
        assert!(stack.items().iter().all(|item| item.id != id1));

        // Explicit dismissal works
        assert!(stack.dismiss(id2));
        assert_eq!(stack.items().len(), 3);
        assert!(stack.items().iter().all(|item| item.id != id2));
        assert!(!stack.dismiss(999_999));
    }

    #[test]
    fn error_toasts_do_not_expire_and_survive_eviction() {
        let t0 = Instant::now();
        let mut stack = ToastStack::default();
        let error_id = stack.push(ToastKind::Error, "Push failed", t0);
        for i in 0..5 {
            stack.push(ToastKind::Info, format!("Info {i}"), t0);
        }
        assert!(stack.items().len() <= MAX_VISIBLE_TOASTS);
        assert!(stack.items().iter().any(|item| item.id == error_id));

        stack.tick(t0 + Duration::from_secs(10));
        assert_eq!(stack.items().len(), 1);
        assert_eq!(stack.items()[0].id, error_id);

        assert!(stack.dismiss(error_id));
        assert!(!stack.has_active());
    }

    #[test]
    fn has_expiring_ignores_sticky_errors() {
        let t0 = Instant::now();
        let mut stack = ToastStack::default();
        assert!(!stack.has_expiring());

        stack.push(ToastKind::Error, "Push failed", t0);
        assert!(!stack.has_expiring());

        stack.push(ToastKind::Info, "Info", t0);
        assert!(stack.has_expiring());

        stack.tick(t0 + Duration::from_secs(10));
        assert!(stack.has_active());
        assert!(!stack.has_expiring());
    }

    #[test]
    fn info_toasts_still_expire() {
        let t0 = Instant::now();
        let mut stack = ToastStack::default();
        stack.push(ToastKind::Info, "Info", t0);
        stack.push(ToastKind::Success, "Success", t0);
        stack.push(ToastKind::Warning, "Warning", t0);
        assert!(stack.tick(t0 + Duration::from_secs(10)));
        assert!(!stack.has_active());
    }

    #[test]
    fn oldest_error_is_evicted_only_when_all_items_are_errors() {
        let t0 = Instant::now();
        let mut stack = ToastStack::default();
        let ids: Vec<u64> = (0..=MAX_VISIBLE_TOASTS)
            .map(|i| stack.push(ToastKind::Error, format!("Error {i}"), t0))
            .collect();
        let visible: Vec<u64> = stack.items().iter().map(|item| item.id).collect();
        assert_eq!(visible, ids[1..]);
    }

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Under,
        Dismiss(u64),
    }

    const SIZE: Size = Size::new(1000.0, 800.0);
    // One short toast occupies x 620..980 and ends at y 728, above the action row.
    const TOAST_BODY: Point = Point::new(760.0, 706.0);
    const DISMISS_BUTTON: Point = Point::new(958.0, 706.0);

    /// The toast stack over a layer that reports every press as `Under`.
    fn toasts_over_workspace(stack: &ToastStack) -> Element<'_, TestMsg> {
        let under = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(TestMsg::Under)
            .on_right_press(TestMsg::Under)
            .on_middle_press(TestMsg::Under);
        Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(under)
            .push(toast_stack(stack, TestMsg::Dismiss))
            .into()
    }

    #[test]
    fn toast_body_swallows_clicks_and_dismiss_still_works() {
        let mut stack = ToastStack::default();
        let id = stack.push(ToastKind::Error, "Push failed", Instant::now());

        for button in overlay_harness::BUTTONS {
            let messages = overlay_harness::press(
                toasts_over_workspace(&stack),
                SIZE,
                TOAST_BODY,
                button,
            );
            assert!(messages.is_empty(), "{button:?} on the toast: {messages:?}");
        }

        let dismissed = overlay_harness::click_each(
            toasts_over_workspace(&stack),
            SIZE,
            [DISMISS_BUTTON],
        );
        assert_eq!(dismissed, vec![TestMsg::Dismiss(id)]);

        // The area around the cards stays click-through.
        let outside = overlay_harness::click_each(
            toasts_over_workspace(&stack),
            SIZE,
            [Point::new(100.0, 100.0)],
        );
        assert_eq!(outside, vec![TestMsg::Under]);
    }

    #[test]
    fn new_toast_replaces_oldest_error_when_stack_is_full_of_errors() {
        let t0 = Instant::now();
        for kind in [ToastKind::Info, ToastKind::Success, ToastKind::Warning] {
            let mut stack = ToastStack::default();
            let errors: Vec<u64> = (0..MAX_VISIBLE_TOASTS)
                .map(|i| stack.push(ToastKind::Error, format!("Error {i}"), t0))
                .collect();
            let new_id = stack.push(kind, "Done", t0);
            let visible: Vec<u64> = stack.items().iter().map(|item| item.id).collect();
            assert_eq!(visible, [&errors[1..], &[new_id]].concat(), "{kind:?}");
        }
    }

    use crate::widgets::test_rig::{distance, Rig, Shot};

    fn toast_rig() -> Rig {
        crate::motion::set_reduced_motion(false);
        Rig::new(SIZE.width, SIZE.height)
    }

    fn view(stack: &ToastStack) -> Element<'_, TestMsg> {
        toast_stack(stack, TestMsg::Dismiss)
    }

    /// How much is drawn over the backdrop around the toasts.
    fn ink(shot: &Shot) -> u64 {
        let backdrop = shot.pixel(5, 5);
        (560..740)
            .flat_map(|y| (600..1000).map(move |x| (x, y)))
            .map(|(x, y)| u64::from(distance(shot.pixel(x, y), backdrop)))
            .sum()
    }

    /// The first row, from the top, of the card's own left rim.
    fn top_of_cards(shot: &Shot) -> u32 {
        let backdrop = shot.pixel(5, 5);
        (400..740)
            .find(|y| distance(shot.pixel(800, *y), backdrop) > 12)
            .expect("a card")
    }

    /// Frames every 16 ms from `from` until the toasts stop asking.
    fn settle(rig: &mut Rig, from: u64, stack: &ToastStack) -> (Shot, u64) {
        let mut ms = from;
        let mut shot = rig.frame(ms, view(stack));
        while shot.asks {
            ms += 16;
            assert!(ms < from + 1500, "never settles");
            shot = rig.frame(ms, view(stack));
        }
        (shot, ms)
    }

    #[test]
    fn a_new_toast_fades_and_slides_in() {
        let mut rig = toast_rig();
        let mut stack = ToastStack::default();
        let empty = ink(&rig.frame(0, view(&stack)));
        stack.push(ToastKind::Error, "Push failed", Instant::now());
        let first = rig.frame(1000, view(&stack));
        assert!(first.asks);
        assert!(ink(&first) <= empty + 50, "it starts unseen: {}", ink(&first));
        rig.frame(1016, view(&stack));
        let half = rig.frame(1064, view(&stack));
        let (end, ms) = settle(&mut rig, 1080, &stack);
        assert!(ink(&half) > ink(&end) / 20 && ink(&half) < ink(&end) * 9 / 10);
        // The left edge of the card is still on its way in from the right.
        let backdrop = end.pixel(5, 5);
        assert!(distance(half.pixel(621, 706), backdrop) < distance(end.pixel(621, 706), backdrop));
        assert!((1200..=1300).contains(&ms), "settled at {ms}");
    }

    #[test]
    fn a_dismissed_toast_fades_out_takes_no_clicks_and_is_gone() {
        let mut rig = toast_rig();
        let mut stack = ToastStack::default();
        let empty = ink(&rig.frame(0, view(&stack)));
        let id = stack.push(ToastKind::Error, "Push failed", Instant::now());
        let (full, _) = settle(&mut rig, 16, &stack);
        stack.dismiss(id);
        let first = rig.frame(2000, view(&stack));
        assert!(first.asks);
        assert_eq!(first.pixels(), full.pixels(), "nothing jumps when it is dismissed");
        rig.frame(2016, view(&stack));
        let half = ink(&rig.frame(2064, view(&stack)));
        assert!(half > empty && half < ink(&full) * 9 / 10, "{half} of {}", ink(&full));
        rig.point(DISMISS_BUTTON.x, DISMISS_BUTTON.y);
        let click = [
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
        ];
        let (messages, _) = rig.send(view(&stack), &click);
        assert!(messages.is_empty(), "{messages:?}");
        rig.leave();
        let (gone, ms) = settle(&mut rig, 2080, &stack);
        assert_eq!(ink(&gone), empty);
        assert!(ms <= 2220, "left at {ms}");
    }

    #[test]
    fn the_other_toasts_move_up_without_a_jump() {
        let mut rig = toast_rig();
        let mut stack = ToastStack::default();
        stack.push(ToastKind::Error, "First", Instant::now());
        let (one, _) = settle(&mut rig, 0, &stack);
        let start = top_of_cards(&one);
        stack.push(ToastKind::Error, "Second", Instant::now());
        let mut tops = Vec::new();
        for n in 0..40 {
            tops.push(top_of_cards(&rig.frame(1000 + n * 16, view(&stack))));
        }
        let end = *tops.last().expect("frames");
        assert!(end + 30 < start, "it moved up a card: {start} -> {end}");
        assert_eq!(tops[0], start, "no jump on the first frame: {tops:?}");
        assert!(tops.windows(2).all(|w| w[1] <= w[0]), "{tops:?}");
        assert!(tops.windows(2).all(|w| w[0] - w[1] <= (start - end) / 3), "{tops:?}");
    }

    #[test]
    fn a_toast_after_a_long_gap_is_in_place_and_reduced_motion_jumps() {
        let mut rig = toast_rig();
        let mut stack = ToastStack::default();
        rig.frame(0, view(&stack));
        let id = stack.push(ToastKind::Error, "Push failed", Instant::now());
        rig.frame(1000, view(&stack));
        rig.frame(1016, view(&stack));
        let late = rig.frame(60_000, view(&stack));
        assert!(!late.asks);

        let mut reduced = toast_rig();
        crate::motion::set_reduced_motion(true);
        let at_once = reduced.frame(0, view(&stack));
        assert!(!at_once.asks);
        assert_eq!(at_once.pixels(), late.pixels());
        stack.dismiss(id);
        let gone = reduced.frame(16, view(&stack));
        assert!(!gone.asks);
        assert_eq!(ink(&gone), 0);
        crate::motion::set_reduced_motion(false);
    }

    #[test]
    fn toast_stack_deduplicates_matching_kind_and_message() {
        let t0 = Instant::now();
        let mut stack = ToastStack::default();
        let id_a = stack.push(ToastKind::Info, "Đang đồng bộ", t0);
        let id_b = stack.push(
            ToastKind::Info,
            "Đang đồng bộ",
            t0 + Duration::from_millis(2000),
        );
        assert_eq!(id_a, id_b);
        assert_eq!(stack.items().len(), 1);
        // Should still be alive 1500ms after the refreshed timestamp
        assert!(!stack.tick(t0 + Duration::from_millis(3600)));
        assert!(stack.has_active());
        // Expires 3500ms after the refreshed push (2000 + 3500 = 5500ms)
        assert!(stack.tick(t0 + Duration::from_millis(5500)));
        assert!(!stack.has_active());
    }

    #[test]
    fn long_unbroken_toast_wraps_within_360px_card_at_narrow_viewport() {
        crate::theme::register_bundled_fonts_for_test();
        let mut stack = ToastStack::default();
        stack.push(
            ToastKind::Error,
            "C:\\Users\\Developer\\Workspace\\very_long_unbroken_repository_name\\objects\\pack\\failed_to_push",
            Instant::now(),
        );
        let viewport = Size::new(960.0, 680.0);
        let root = overlay_harness::layout(toast_stack(&stack, TestMsg::Dismiss), viewport);
        let card_bounds = root.children()[0].children()[0].children()[0].bounds();
        assert!(
            card_bounds.width <= 360.0 + 0.5,
            "toast card width {} exceeded 360px",
            card_bounds.width
        );
        assert!(
            card_bounds.x >= 0.0 && card_bounds.x + card_bounds.width <= viewport.width + 0.5,
            "toast card {card_bounds:?} overflowed viewport {viewport:?}"
        );
    }
}
