use iced::widget::{button, container};
use iced::{color, Background, Border, Color, Font, Theme};

pub const UI_FONT: Font = Font::with_name("Segoe UI");
pub const MONO_FONT: Font = Font::with_name("Consolas");

pub mod colors {
    use iced::{color, Color};

    pub const BG_CANVAS: Color = color!(0x0d1117);
    pub const BG_SURFACE: Color = color!(0x161b22);
    pub const BG_ELEVATED: Color = color!(0x21262d);
    pub const BORDER: Color = color!(0x30363d);
    pub const TEXT_PRIMARY: Color = color!(0xe6edf3);
    pub const TEXT_MUTED: Color = color!(0x8b949e);
    pub const ACCENT_GREEN: Color = color!(0x39d353);
    pub const ACCENT_GREEN_DIM: Color = color!(0x238636);
    pub const ACCENT_BLUE: Color = color!(0x58a6ff);
    pub const WARNING: Color = color!(0xd29922);
    pub const DANGER: Color = color!(0xf85149);

    pub const HEATMAP_L0: Color = color!(0x161b22);
    pub const HEATMAP_L1: Color = color!(0x0e4429);
    pub const HEATMAP_L2: Color = color!(0x006d32);
    pub const HEATMAP_L3: Color = color!(0x26a641);
    pub const HEATMAP_L4: Color = color!(0x39d353);

    pub const HEATMAP_LEVELS: [Color; 5] = [
        HEATMAP_L0,
        HEATMAP_L1,
        HEATMAP_L2,
        HEATMAP_L3,
        HEATMAP_L4,
    ];
}

pub fn dark_theme() -> Theme {
    Theme::custom(
        "GitHub Dark",
        iced::theme::Palette {
            background: colors::BG_CANVAS,
            text: colors::TEXT_PRIMARY,
            primary: colors::ACCENT_BLUE,
            success: colors::ACCENT_GREEN_DIM,
            warning: colors::WARNING,
            danger: colors::DANGER,
        },
    )
}

pub fn card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(colors::BG_SURFACE)),
        text_color: Some(colors::TEXT_PRIMARY),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn primary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(colors::ACCENT_GREEN_DIM)),
        text_color: Color::WHITE,
        border: Border {
            color: colors::ACCENT_GREEN,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..button::Style::default()
    };

    match status {
        button::Status::Active => base,
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(color!(0x2ea043))),
            ..base
        },
        button::Status::Pressed => button::Style {
            background: Some(Background::Color(color!(0x1f6f30))),
            ..base
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(colors::BG_ELEVATED)),
            text_color: colors::TEXT_MUTED,
            border: Border {
                color: colors::BORDER,
                width: 1.0,
                radius: 6.0.into(),
            },
            ..base
        },
    }
}

pub fn secondary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(colors::BG_ELEVATED)),
        text_color: colors::TEXT_PRIMARY,
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..button::Style::default()
    };

    match status {
        button::Status::Active => base,
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(color!(0x30363d))),
            border: Border {
                color: colors::TEXT_MUTED,
                ..base.border
            },
            ..base
        },
        button::Status::Pressed => button::Style {
            background: Some(Background::Color(colors::BG_SURFACE)),
            ..base
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(colors::BG_SURFACE)),
            text_color: colors::TEXT_MUTED,
            ..base
        },
    }
}

#[allow(dead_code)] // Used by Task 7 destructive actions (Undo/Reset)
pub fn danger_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(colors::BG_ELEVATED)),
        text_color: colors::DANGER,
        border: Border {
            color: colors::DANGER,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..button::Style::default()
    };

    match status {
        button::Status::Active => base,
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(colors::DANGER)),
            text_color: Color::WHITE,
            ..base
        },
        button::Status::Pressed => button::Style {
            background: Some(Background::Color(color!(0xda3633))),
            text_color: Color::WHITE,
            ..base
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(colors::BG_SURFACE)),
            text_color: colors::TEXT_MUTED,
            border: Border {
                color: colors::BORDER,
                width: 1.0,
                radius: 6.0.into(),
            },
            ..base
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_theme_uses_github_dark_tokens() {
        let theme = dark_theme();
        let palette = theme.palette();
        assert_eq!(palette.background, colors::BG_CANVAS);
        assert_eq!(palette.text, colors::TEXT_PRIMARY);
        assert_eq!(palette.primary, colors::ACCENT_BLUE);
        assert_eq!(palette.danger, colors::DANGER);
    }
}
