use std::time::{Duration, Instant};

use iced::widget::{button, column, container, opaque, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Theme};

use crate::glass;
use crate::theme::{colors, space as space_tokens, UI_FONT};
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
            Self::Info => colors::ACCENT_BLUE,
            Self::Success => colors::ACCENT_GREEN,
            Self::Warning => colors::WARNING,
            Self::Error => colors::DANGER,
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
        let message = message.into();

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

fn dismiss_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => colors::TEXT_PRIMARY,
        button::Status::Active | button::Status::Disabled => colors::TEXT_MUTED,
    };
    let background = match status {
        button::Status::Hovered => Some(Background::Color(colors::BG_ELEVATED)),
        button::Status::Pressed => Some(Background::Color(colors::BORDER)),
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

pub fn toast_stack<'a, Message: Clone + 'a>(
    stack: &'a ToastStack,
    on_dismiss: impl Fn(u64) -> Message + 'a,
) -> Element<'a, Message> {
    if !stack.has_active() {
        return space::Space::new().width(0).height(0).into();
    }

    let mut list = column![].spacing(8).align_x(Alignment::End);
    for item in stack.items() {
        let accent = item.kind.accent_color();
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

        let card = container(
            row![
                accent_bar,
                text(&item.message)
                    .font(UI_FONT)
                    .size(13)
                    .color(colors::TEXT_PRIMARY)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
                button(text("×").size(15))
                    .padding([2, 7])
                    .style(dismiss_button_style)
                    .on_press(on_dismiss(item.id)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([10, 12])
        .width(Length::Fill)
        .max_width(360.0)
        .style(glass::toast_card_style);

        // Only the card blocks the pointer; the area around it stays click-through.
        list = list.push(opaque(card));
    }

    container(list)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_right(Length::Fill)
        .align_bottom(Length::Fill)
        // The bottom inset clears the inspector's action row, whose buttons a toast
        // (an error one never expires) must not cover.
        .padding(Padding {
            top: EDGE_INSET,
            right: EDGE_INSET,
            bottom: space_tokens::WINDOW_PAD + ACTION_AREA_H + 8.0,
            left: EDGE_INSET,
        })
        .into()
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
