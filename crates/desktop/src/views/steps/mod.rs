use iced::overlay::menu;
use iced::widget::{button, container, pick_list, text, text_editor, text_input};
use iced::{Background, Border, Color, Element, Length, Padding, Shadow, Theme, Vector};

use crate::anim::{AnimState, STAGE_MAX_BLOCKS};
use crate::theme::colors;

pub mod step_commits;
pub mod step_paint;
pub mod step_push;
pub mod step_repo;
pub mod step_sync;

/// Per-block entrance offsets and opacities for a step view, sampled from `AnimState`.
/// Block 0 is the step title; each following top-level block takes the next index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stagger {
    offsets: [f32; STAGE_MAX_BLOCKS],
    alphas: [f32; STAGE_MAX_BLOCKS],
}

impl Stagger {
    pub fn from_anim(anim: &AnimState) -> Self {
        Self {
            offsets: std::array::from_fn(|block| anim.stage_block_offset_px(block)),
            alphas: std::array::from_fn(|block| anim.stage_block_alpha(block)),
        }
    }

    pub fn settled() -> Self {
        Self {
            offsets: [0.0; STAGE_MAX_BLOCKS],
            alphas: [1.0; STAGE_MAX_BLOCKS],
        }
    }

    fn slot(block: usize) -> usize {
        block.min(STAGE_MAX_BLOCKS - 1)
    }

    pub fn alpha(&self, block: usize) -> f32 {
        self.alphas[Self::slot(block)]
    }

    /// Wraps `content` so it sits `offset` pixels right of (or left of, when negative) its resting place.
    pub fn block<'a, M: 'a>(
        &self,
        block: usize,
        content: impl Into<Element<'a, M>>,
    ) -> Element<'a, M> {
        let offset = self.offsets[Self::slot(block)];
        let padding = if offset >= 0.0 {
            Padding::ZERO.left(offset)
        } else {
            Padding::ZERO.right(-offset)
        };
        container(content).padding(padding).into()
    }
}

pub(crate) fn input_style(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => colors::ACCENT_BLUE,
        text_input::Status::Hovered => colors::TEXT_MUTED,
        text_input::Status::Active | text_input::Status::Disabled => colors::BORDER,
    };
    let background = match status {
        text_input::Status::Disabled => colors::BG_SURFACE,
        _ => colors::BG_CANVAS,
    };
    let value_color = match status {
        text_input::Status::Disabled => colors::TEXT_MUTED,
        _ => colors::TEXT_PRIMARY,
    };

    text_input::Style {
        background: Background::Color(background),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
        icon: colors::TEXT_MUTED,
        placeholder: colors::TEXT_MUTED,
        value: value_color,
        selection: colors::ACCENT_BLUE.scale_alpha(0.35),
    }
}

pub(crate) fn text_editor_style(_theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let border_color = match status {
        text_editor::Status::Focused { .. } => colors::ACCENT_BLUE,
        text_editor::Status::Hovered => colors::TEXT_MUTED,
        text_editor::Status::Active | text_editor::Status::Disabled => colors::BORDER,
    };
    let background = match status {
        text_editor::Status::Disabled => colors::BG_SURFACE,
        _ => colors::BG_CANVAS,
    };
    let value_color = match status {
        text_editor::Status::Disabled => colors::TEXT_MUTED,
        _ => colors::TEXT_PRIMARY,
    };

    text_editor::Style {
        background: Background::Color(background),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
        placeholder: colors::TEXT_MUTED,
        value: value_color,
        selection: colors::ACCENT_BLUE.scale_alpha(0.35),
    }
}

pub(crate) fn pick_list_style(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let border_color = match status {
        pick_list::Status::Opened { .. } => colors::ACCENT_BLUE,
        pick_list::Status::Hovered => colors::TEXT_MUTED,
        pick_list::Status::Active => colors::BORDER,
    };

    pick_list::Style {
        text_color: colors::TEXT_PRIMARY,
        placeholder_color: colors::TEXT_MUTED,
        handle_color: colors::TEXT_MUTED,
        background: Background::Color(colors::BG_CANVAS),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
    }
}

pub(crate) fn pick_list_menu_style(_theme: &Theme) -> menu::Style {
    menu::Style {
        background: Background::Color(colors::BG_SURFACE),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: 6.0.into(),
        },
        text_color: colors::TEXT_PRIMARY,
        selected_text_color: Color::WHITE,
        selected_background: Background::Color(colors::ACCENT_BLUE.scale_alpha(0.35)),
        shadow: Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.45),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
    }
}

pub(crate) fn segmented_button_style(
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if selected {
            button::Style {
                background: Some(Background::Color(colors::ACCENT_BLUE.scale_alpha(0.20))),
                text_color: colors::ACCENT_BLUE,
                border: Border {
                    color: colors::ACCENT_BLUE,
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..button::Style::default()
            }
        } else {
            crate::theme::secondary_button_style(theme, status)
        }
    }
}

pub(crate) fn banner<'a, Message: 'a>(
    message: impl Into<String>,
    accent: Color,
) -> Element<'a, Message> {
    container(text(message.into()).size(12).color(accent))
        .padding([8, 10])
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(accent.scale_alpha(0.10))),
            border: Border {
                color: accent.scale_alpha(0.45),
                width: 1.0,
                radius: 6.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

pub(crate) fn status_pill<'a, Message: 'a>(
    label: impl Into<String>,
    accent: Color,
) -> Element<'a, Message> {
    container(text(label.into()).size(11).color(accent))
        .padding([2, 8])
        .style(move |_| container::Style {
            background: Some(Background::Color(colors::BG_ELEVATED)),
            border: Border {
                color: accent.scale_alpha(0.5),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

pub(crate) fn sub_card<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .padding(12)
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BG_CANVAS)),
            border: Border {
                color: colors::BORDER,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_canvas_core::workflow::Direction;

    #[test]
    fn stagger_from_idle_anim_is_settled() {
        let stagger = Stagger::from_anim(&AnimState::default());
        assert_eq!(stagger, Stagger::settled());
        assert_eq!(stagger.alpha(0), 1.0);
    }

    #[test]
    fn stagger_blocks_past_the_last_slot_share_its_values() {
        let mut anim = AnimState::default();
        anim.start_stage_transition(1, Direction::Forward);
        let stagger = Stagger::from_anim(&anim);
        let last = STAGE_MAX_BLOCKS - 1;
        assert_eq!(stagger.alpha(0), 0.0);
        assert_eq!(stagger.alpha(last + 3), stagger.alpha(last));
        assert_eq!(stagger.offsets[last], anim.stage_block_offset_px(last + 3));
    }
}
