use std::time::{Duration, Instant};

use iced::mouse;
use iced::widget::canvas;
use iced::{Color, Element, Length, Point, Rectangle, Size, Theme};

use crate::theme::{colors, UI_FONT};

#[derive(Debug, Clone)]
pub struct HoldConfirmState {
    pub pressing: bool,
    pub progress: f32,
    pub started_at: Option<Instant>,
    pub duration: Duration,
}

impl HoldConfirmState {
    pub fn new(duration: Duration) -> Self {
        Self {
            pressing: false,
            progress: 0.0,
            started_at: None,
            duration,
        }
    }

    pub fn start(&mut self, now: Instant) {
        self.pressing = true;
        self.progress = 0.0;
        self.started_at = Some(now);
    }

    pub fn cancel(&mut self) {
        self.pressing = false;
        self.progress = 0.0;
        self.started_at = None;
    }

    pub fn advance(&mut self, now: Instant) -> bool {
        if !self.pressing {
            return false;
        }
        let Some(started_at) = self.started_at else {
            self.cancel();
            return false;
        };

        let total_secs = self.duration.as_secs_f32();
        if total_secs <= 0.0 {
            self.cancel();
            return true;
        }

        let elapsed_secs = now.saturating_duration_since(started_at).as_secs_f32();
        let ratio = (elapsed_secs / total_secs).clamp(0.0, 1.0);
        if ratio >= 1.0 {
            self.cancel();
            true
        } else {
            self.progress = ratio;
            false
        }
    }

    pub fn is_holding(&self) -> bool {
        self.pressing
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldTone {
    Danger,
    Secondary,
    Primary,
}

pub struct HoldConfirmButton<Message> {
    pub pressing: bool,
    pub progress: f32,
    pub label: String,
    pub holding_label: String,
    pub disabled: bool,
    pub tone: HoldTone,
    pub on_start: Message,
    pub on_cancel: Message,
}

impl<Message> HoldConfirmButton<Message> {
    pub fn new(
        state: &HoldConfirmState,
        label: impl Into<String>,
        holding_label: impl Into<String>,
        on_start: Message,
        on_cancel: Message,
    ) -> Self {
        Self {
            pressing: state.is_holding(),
            progress: state.progress,
            label: label.into(),
            holding_label: holding_label.into(),
            disabled: false,
            tone: HoldTone::Danger,
            on_start,
            on_cancel,
        }
    }

    pub fn tone(mut self, tone: HoldTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

pub fn hold_confirm_button<'a, Message: Clone + 'a>(
    button: HoldConfirmButton<Message>,
    width: Length,
) -> Element<'a, Message> {
    canvas(button)
        .width(width)
        .height(Length::Fixed(36.0))
        .into()
}

impl<Message: Clone> canvas::Program<Message> for HoldConfirmButton<Message> {
    /// Whether a press on this button is still awaiting its release. `pressing`
    /// only reflects it after a view rebuild, which can come after the release.
    type State = bool;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if !self.disabled && cursor.is_over(bounds) {
                    *state = true;
                    Some(canvas::Action::publish(self.on_start.clone()).and_capture())
                } else {
                    None
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if std::mem::take(state) || self.pressing {
                    Some(canvas::Action::publish(self.on_cancel.clone()).and_capture())
                } else {
                    None
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if !cursor.is_over(bounds) && (std::mem::take(state) || self.pressing) {
                    Some(canvas::Action::publish(self.on_cancel.clone()))
                } else {
                    None
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorLeft) => {
                if std::mem::take(state) || self.pressing {
                    Some(canvas::Action::publish(self.on_cancel.clone()))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let hovered = !self.disabled && cursor.is_over(bounds);

        let (bg_color, border_color, fill_color, text_color) = if self.disabled {
            (
                colors::BG_SURFACE,
                colors::BORDER,
                colors::BG_ELEVATED,
                colors::TEXT_MUTED,
            )
        } else {
            match self.tone {
                HoldTone::Danger => (
                    if hovered {
                        Color::from_rgb8(0x2d, 0x16, 0x19)
                    } else {
                        colors::BG_ELEVATED
                    },
                    colors::DANGER,
                    colors::DANGER.scale_alpha(0.45),
                    Color::WHITE,
                ),
                HoldTone::Secondary => (
                    if hovered {
                        Color::from_rgb8(0x29, 0x2f, 0x38)
                    } else {
                        colors::BG_ELEVATED
                    },
                    if self.pressing {
                        colors::ACCENT_BLUE
                    } else {
                        colors::BORDER
                    },
                    colors::ACCENT_BLUE.scale_alpha(0.35),
                    colors::TEXT_PRIMARY,
                ),
                HoldTone::Primary => (
                    if hovered {
                        Color::from_rgb8(0x1b, 0x35, 0x24)
                    } else {
                        colors::BG_ELEVATED
                    },
                    colors::ACCENT_GREEN,
                    colors::ACCENT_GREEN_DIM.scale_alpha(0.65),
                    Color::WHITE,
                ),
            }
        };

        let radius = 6.0.into();
        let outer = canvas::Path::rounded_rectangle(Point::ORIGIN, bounds.size(), radius);
        frame.fill(&outer, bg_color);

        let clamped = self.progress.clamp(0.0, 1.0);
        if self.pressing && clamped > 0.0 {
            let fill_w = (bounds.width * clamped).max(2.0);
            let fill_rect = canvas::Path::rounded_rectangle(
                Point::new(1.0, 1.0),
                Size::new((fill_w - 2.0).max(1.0), (bounds.height - 2.0).max(1.0)),
                5.0.into(),
            );
            frame.fill(&fill_rect, fill_color);
        }

        frame.stroke(
            &outer,
            canvas::Stroke::default()
                .with_color(border_color)
                .with_width(1.0),
        );

        let caption = if self.pressing {
            self.holding_label.clone()
        } else {
            self.label.clone()
        };

        frame.fill_text(canvas::Text {
            content: caption,
            position: frame.center(),
            color: text_color,
            size: 13.0.into(),
            font: UI_FONT,
            align_x: iced::widget::text::Alignment::Center,
            align_y: iced::alignment::Vertical::Center,
            ..Default::default()
        });

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if !cursor.is_over(bounds) {
            mouse::Interaction::default()
        } else if self.disabled {
            mouse::Interaction::NotAllowed
        } else {
            mouse::Interaction::Pointer
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Start,
        Cancel,
    }

    fn idle_button() -> HoldConfirmButton<TestMsg> {
        HoldConfirmButton::new(
            &HoldConfirmState::new(Duration::from_millis(1000)),
            "Push",
            "Holding",
            TestMsg::Start,
            TestMsg::Cancel,
        )
    }

    /// Feeds events to one idle widget instance, as iced does for a single event batch.
    fn publish_batch(events: &[(mouse::Event, mouse::Cursor)]) -> Vec<TestMsg> {
        publish(&idle_button(), &mut false, events)
    }

    /// Feeds events to `button`, keeping `state` across view rebuilds.
    fn publish(
        button: &HoldConfirmButton<TestMsg>,
        state: &mut bool,
        events: &[(mouse::Event, mouse::Cursor)],
    ) -> Vec<TestMsg> {
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(100.0, 36.0));
        events
            .iter()
            .filter_map(|(event, cursor)| {
                canvas::Program::update(
                    button,
                    state,
                    &canvas::Event::Mouse(*event),
                    bounds,
                    *cursor,
                )
                .and_then(|action| action.into_inner().0)
            })
            .collect()
    }

    const PRESS: mouse::Event = mouse::Event::ButtonPressed(mouse::Button::Left);
    const RELEASE: mouse::Event = mouse::Event::ButtonReleased(mouse::Button::Left);

    fn inside() -> mouse::Cursor {
        mouse::Cursor::Available(Point::new(10.0, 10.0))
    }

    fn outside() -> mouse::Cursor {
        mouse::Cursor::Available(Point::new(500.0, 500.0))
    }

    #[test]
    fn press_and_release_in_one_batch_cancels() {
        let messages = publish_batch(&[(PRESS, inside()), (RELEASE, inside())]);
        assert_eq!(messages, vec![TestMsg::Start, TestMsg::Cancel]);
    }

    #[test]
    fn release_without_press_publishes_nothing() {
        let messages = publish_batch(&[(RELEASE, inside())]);
        assert!(messages.is_empty(), "got {messages:?}");
    }

    #[test]
    fn release_after_completion_cancels_once() {
        let mut state = false;
        let pressed = publish(&idle_button(), &mut state, &[(PRESS, inside())]);
        assert_eq!(pressed, vec![TestMsg::Start]);

        // The hold completed, so the rebuilt view is idle while the mouse is still down.
        let released = publish(
            &idle_button(),
            &mut state,
            &[(RELEASE, inside()), (RELEASE, inside())],
        );
        assert_eq!(released, vec![TestMsg::Cancel]);
    }

    #[test]
    fn press_while_disabled_starts_nothing() {
        let button = idle_button().disabled(true);
        let messages = publish(&button, &mut false, &[(PRESS, inside()), (RELEASE, inside())]);
        assert!(messages.is_empty(), "got {messages:?}");
    }

    #[test]
    fn leaving_the_button_in_the_press_batch_cancels_once() {
        let moved = mouse::Event::CursorMoved {
            position: Point::new(500.0, 500.0),
        };
        for leave in [moved, mouse::Event::CursorLeft] {
            let messages =
                publish_batch(&[(PRESS, inside()), (leave, outside()), (RELEASE, outside())]);
            assert_eq!(messages, vec![TestMsg::Start, TestMsg::Cancel], "{leave:?}");
        }
    }

    #[test]
    fn hold_confirm_advances_halfway_and_completes_once() {
        let t0 = Instant::now();
        let mut hold = HoldConfirmState::new(Duration::from_millis(1000));
        assert!(!hold.is_holding());

        hold.start(t0);
        assert!(hold.is_holding());
        assert_eq!(hold.progress, 0.0);

        let completed_half = hold.advance(t0 + Duration::from_millis(500));
        assert!(!completed_half);
        assert!(hold.is_holding());
        assert!(
            (hold.progress - 0.5).abs() < 0.01,
            "expected ~0.5 progress, got {}",
            hold.progress
        );

        let completed_full = hold.advance(t0 + Duration::from_millis(1000));
        assert!(completed_full);
        assert!(!hold.is_holding());
        assert_eq!(hold.progress, 0.0);

        // Must NOT fire a second time on subsequent ticks
        assert!(!hold.advance(t0 + Duration::from_millis(1200)));
    }

    #[test]
    fn hold_confirm_cancel_resets_progress_and_prevents_firing() {
        let t0 = Instant::now();
        let mut hold = HoldConfirmState::new(Duration::from_millis(1000));
        hold.start(t0);

        assert!(!hold.advance(t0 + Duration::from_millis(700)));
        assert!((hold.progress - 0.7).abs() < 0.01);

        hold.cancel();
        assert!(!hold.is_holding());
        assert_eq!(hold.progress, 0.0);
        assert!(hold.started_at.is_none());

        assert!(!hold.advance(t0 + Duration::from_millis(2000)));
        assert!(!hold.is_holding());
        assert_eq!(hold.progress, 0.0);
    }
}
