use iced::overlay::menu;
use iced::widget::{button, container, pick_list, text, text_editor, text_input};
use iced::{Background, Border, Color, Element, Length, Shadow, Theme, Vector};

use crate::theme::colors;

pub mod step_commits;
pub mod step_paint;
pub mod step_push;
pub mod step_repo;
pub mod step_sync;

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
