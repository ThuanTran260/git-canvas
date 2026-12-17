use iced::font::Weight;
use iced::widget::{button, checkbox, container, slider};
use iced::{color, Background, Border, Color, Font, Theme};

pub const BUNDLED_FONTS: [&[u8]; 5] = [
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf"),
];

pub const UI_FONT: Font = Font::with_name("Inter");
pub const UI_FONT_MEDIUM: Font = Font {
    weight: Weight::Medium,
    ..Font::with_name("Inter")
};
pub const UI_FONT_SEMIBOLD: Font = Font {
    weight: Weight::Semibold,
    ..Font::with_name("Inter")
};
pub const MONO_FONT: Font = Font::with_name("JetBrains Mono");
pub const MONO_FONT_MEDIUM: Font = Font {
    weight: Weight::Medium,
    ..Font::with_name("JetBrains Mono")
};

#[cfg(test)]
pub fn register_bundled_fonts_for_test() {
    use std::borrow::Cow;
    use std::sync::Once;

    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let font_system = iced_tiny_skia::graphics::text::font_system();
        let mut system = font_system.write().expect("font system lock");
        for bytes in BUNDLED_FONTS {
            system.load_font(Cow::Borrowed(bytes));
        }
    });
}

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
    #[allow(dead_code)]
    pub const PRIMARY_HOVER: Color = color!(0x2ea043);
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

pub mod radii {
    pub const CELL: f32 = 3.0;
    pub const CONTROL: f32 = 6.0;
    pub const CARD: f32 = 10.0;
    pub const PILL: f32 = 999.0;
}

pub mod spacing {
    pub const CANVAS_X: f32 = 18.0;
}

pub mod tokens {
    pub const PILL_BORDER_ALPHA: f32 = 0.40;
    #[allow(dead_code)]
    pub const BANNER_BORDER_ALPHA: f32 = 0.45;
    pub const HOVER_BORDER_ALPHA: f32 = 0.60;
    pub const DISABLED_BORDER_ALPHA: f32 = 0.25;
}

/// Insets `rect` by half of `stroke_width` on every side so a centered canvas
/// stroke of `stroke_width` stays strictly inside `rect` without edge clipping.
pub fn inset_rect_for_stroke(
    rect: iced::Rectangle,
    radius: f32,
    stroke_width: f32,
) -> (iced::Point, iced::Size, f32) {
    let sw = stroke_width.max(0.0);
    let half = sw * 0.5;
    let inset_x = half.min(rect.width * 0.5);
    let inset_y = half.min(rect.height * 0.5);
    let pos = iced::Point::new(rect.x + inset_x, rect.y + inset_y);
    let size = iced::Size::new(
        (rect.width - 2.0 * inset_x).max(0.0),
        (rect.height - 2.0 * inset_y).max(0.0),
    );
    let inset_radius = (radius - half.min(radius)).max(0.0);
    (pos, size, inset_radius)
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

#[cfg_attr(not(test), allow(dead_code))]
pub fn card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(colors::BG_SURFACE)),
        text_color: Some(colors::TEXT_PRIMARY),
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: radii::CARD.into(),
        },
        snap: true,
        ..container::Style::default()
    }
}

#[allow(dead_code)]
pub fn primary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(colors::ACCENT_GREEN_DIM)),
        text_color: Color::WHITE,
        border: Border {
            color: colors::ACCENT_GREEN,
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        snap: true,
        ..button::Style::default()
    };

    match status {
        button::Status::Active => base,
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(colors::PRIMARY_HOVER)),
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
                radius: radii::CONTROL.into(),
            },
            ..base
        },
    }
}

#[allow(dead_code)]
pub fn secondary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(colors::BG_ELEVATED)),
        text_color: colors::TEXT_PRIMARY,
        border: Border {
            color: colors::BORDER,
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        snap: true,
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

#[cfg_attr(not(test), allow(dead_code))]
pub fn ghost_danger_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let base_border = Border {
        color: colors::DANGER.scale_alpha(tokens::PILL_BORDER_ALPHA),
        width: 1.0,
        radius: radii::CONTROL.into(),
    };
    match status {
        button::Status::Active => button::Style {
            background: Some(Background::Color(Color::TRANSPARENT)),
            text_color: colors::DANGER,
            border: base_border,
            snap: true,
            ..button::Style::default()
        },
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(colors::DANGER.scale_alpha(0.10))),
            text_color: colors::DANGER,
            border: Border {
                color: colors::DANGER.scale_alpha(tokens::HOVER_BORDER_ALPHA),
                ..base_border
            },
            snap: true,
            ..button::Style::default()
        },
        button::Status::Pressed => button::Style {
            background: Some(Background::Color(colors::DANGER.scale_alpha(0.18))),
            text_color: colors::DANGER,
            border: Border {
                color: colors::DANGER.scale_alpha(0.75),
                ..base_border
            },
            snap: true,
            ..button::Style::default()
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(Color::TRANSPARENT)),
            text_color: colors::DANGER.scale_alpha(0.50),
            border: Border {
                color: colors::DANGER.scale_alpha(tokens::DISABLED_BORDER_ALPHA),
                ..base_border
            },
            snap: true,
            ..button::Style::default()
        },
    }
}

pub fn github_slider_style(_theme: &Theme, status: slider::Status) -> slider::Style {
    let radius = match status {
        slider::Status::Hovered | slider::Status::Dragged => 7.5,
        slider::Status::Active => 7.0,
    };

    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                Background::Color(colors::ACCENT_BLUE),
                Background::Color(colors::BORDER),
            ),
            width: 4.0,
            border: Border {
                radius: radii::PILL.into(),
                width: 0.0,
                color: Color::TRANSPARENT,
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius },
            background: Background::Color(colors::ACCENT_BLUE),
            border_width: 2.0,
            border_color: colors::BG_CANVAS,
        },
    }
}

pub fn github_checkbox_style(_theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let (bg, border_color, icon_color, text_color) = match status {
        checkbox::Status::Active { is_checked: false } => (
            colors::BG_CANVAS,
            colors::BORDER,
            colors::BG_CANVAS,
            colors::TEXT_PRIMARY,
        ),
        checkbox::Status::Hovered { is_checked: false } => (
            colors::BG_CANVAS,
            colors::TEXT_MUTED,
            colors::BG_CANVAS,
            colors::TEXT_PRIMARY,
        ),
        checkbox::Status::Active { is_checked: true }
        | checkbox::Status::Hovered { is_checked: true } => (
            colors::ACCENT_BLUE,
            colors::ACCENT_BLUE,
            colors::BG_CANVAS,
            colors::TEXT_PRIMARY,
        ),
        checkbox::Status::Disabled { is_checked: false } => (
            colors::BG_SURFACE,
            colors::BORDER,
            colors::TEXT_MUTED,
            colors::TEXT_MUTED,
        ),
        checkbox::Status::Disabled { is_checked: true } => (
            colors::ACCENT_BLUE.scale_alpha(0.45),
            colors::ACCENT_BLUE.scale_alpha(0.45),
            colors::BG_CANVAS,
            colors::TEXT_MUTED,
        ),
    };

    checkbox::Style {
        background: Background::Color(bg),
        icon_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 4.0.into(),
        },
        text_color: Some(text_color),
    }
}

pub fn warning_confirm_checkbox_style(_theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let (bg, border_color, icon_color, text_color) = match status {
        checkbox::Status::Active { is_checked: false } => (
            colors::BG_SURFACE,
            colors::WARNING,
            Color::WHITE,
            colors::TEXT_PRIMARY,
        ),
        checkbox::Status::Hovered { is_checked: false } => (
            colors::BG_ELEVATED,
            colors::WARNING,
            Color::WHITE,
            colors::TEXT_PRIMARY,
        ),
        checkbox::Status::Active { is_checked: true }
        | checkbox::Status::Hovered { is_checked: true } => (
            colors::ACCENT_GREEN_DIM,
            colors::ACCENT_GREEN,
            Color::WHITE,
            colors::TEXT_PRIMARY,
        ),
        checkbox::Status::Disabled { is_checked: false } => (
            colors::BG_SURFACE,
            colors::WARNING.scale_alpha(0.40),
            colors::TEXT_MUTED,
            colors::TEXT_MUTED,
        ),
        checkbox::Status::Disabled { is_checked: true } => (
            colors::ACCENT_GREEN_DIM.scale_alpha(0.45),
            colors::ACCENT_GREEN.scale_alpha(0.45),
            Color::WHITE,
            colors::TEXT_MUTED,
        ),
    };

    checkbox::Style {
        background: Background::Color(bg),
        icon_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 4.0.into(),
        },
        text_color: Some(text_color),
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

    #[test]
    fn bundled_fonts_have_valid_ttf_headers_and_register_cleanly() {
        assert_eq!(BUNDLED_FONTS.len(), 5);
        let mut total_bytes = 0usize;
        for bytes in BUNDLED_FONTS {
            assert!(
                bytes.len() > 10_000 && bytes.len() < 150_000,
                "unexpected subsetted font asset size: {} bytes",
                bytes.len()
            );
            assert_eq!(&bytes[..4], &[0x00, 0x01, 0x00, 0x00]);
            total_bytes += bytes.len();
        }
        assert!(
            total_bytes < 400_000,
            "total bundled font size {total_bytes} exceeded 400,000 byte budget"
        );
        register_bundled_fonts_for_test();
        assert_eq!(UI_FONT_MEDIUM.weight, Weight::Medium);
        assert_eq!(UI_FONT_SEMIBOLD.weight, Weight::Semibold);
        assert_eq!(MONO_FONT_MEDIUM.weight, Weight::Medium);
    }

    #[test]
    fn bundled_fonts_cover_ascii_vietnamese_and_ui_symbols() {
        use iced_tiny_skia::graphics::text::cosmic_text::{
            self, Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Weight as CosmicWeight,
        };

        // Build a strictly isolated FontSystem containing ONLY the 5 bundled fonts so no
        // OS system font fallback can hide a missing glyph.
        let mut db = cosmic_text::fontdb::Database::new();
        for bytes in BUNDLED_FONTS {
            db.load_font_data(bytes.to_vec());
        }
        assert_eq!(
            db.faces().count(),
            BUNDLED_FONTS.len(),
            "isolated db must contain only the 5 bundled font faces"
        );
        let mut system = FontSystem::new_with_locale_and_db("en-US".to_string(), db);

        let inter_weights: Vec<u16> = system
            .db()
            .faces()
            .filter(|face| {
                face.families
                    .iter()
                    .any(|(name, _)| name == "Inter")
            })
            .map(|face| face.weight.0)
            .collect();
        assert!(inter_weights.contains(&400), "missing Inter Regular: {inter_weights:?}");
        assert!(inter_weights.contains(&500), "missing Inter Medium: {inter_weights:?}");
        assert!(inter_weights.contains(&600), "missing Inter SemiBold: {inter_weights:?}");

        let mono_weights: Vec<u16> = system
            .db()
            .faces()
            .filter(|face| {
                face.families
                    .iter()
                    .any(|(name, _)| name == "JetBrains Mono")
            })
            .map(|face| face.weight.0)
            .collect();
        assert!(mono_weights.contains(&400), "missing JetBrains Mono Regular: {mono_weights:?}");
        assert!(
            mono_weights.iter().any(|&w| w > 400),
            "missing JetBrains Mono Medium: {mono_weights:?}"
        );

        let ascii: String = (0x21u8..=0x7Eu8).map(char::from).collect();
        let vn_nfc = "Tiếng Việt: Ăă Ââ Đđ Êê Ôô Ơơ Ưư àáảãạ ằắẳẵặ ầấẩẫậ èéẻẽẹ ềếểễệ ìíỉĩị òóỏõọ ồốổỗộ ờớởỡợ ùúủũụ ừứửữự ỳýỷỹỵ ₫";
        let vn_nfd = "Tie\u{0302}\u{0301}ng Vie\u{0323}\u{0302}t: A\u{0306}a\u{0306} A\u{0302}a\u{0302} Đđ E\u{0302}e\u{0302} O\u{0302}o\u{0302} O\u{031B}o\u{031B} U\u{031B}u\u{031B} a\u{0300}a\u{0301}a\u{0309}a\u{0303}a\u{0323} o\u{031B}\u{0300}o\u{031B}\u{0301}u\u{031B}\u{0309}u\u{031B}\u{0303}y\u{0323}";
        let ui_symbols = "°±·×–—…←↑→↓↗✓";

        let samples = [
            ("ascii", ascii.as_str()),
            ("vn_nfc", vn_nfc),
            ("vn_nfd", vn_nfd),
            ("ui_symbols", ui_symbols),
        ];

        let variants = [
            ("Inter", CosmicWeight::NORMAL),
            ("Inter", CosmicWeight::MEDIUM),
            ("Inter", CosmicWeight::SEMIBOLD),
            ("JetBrains Mono", CosmicWeight::NORMAL),
            ("JetBrains Mono", CosmicWeight::MEDIUM),
        ];

        for (family, weight) in variants {
            for (label, text) in samples {
                let mut buffer = Buffer::new(&mut system, Metrics::new(14.0, 20.0));
                buffer.set_text(
                    &mut system,
                    text,
                    &Attrs::new().family(Family::Name(family)).weight(weight),
                    Shaping::Advanced,
                    None,
                );
                buffer.shape_until_scroll(&mut system, false);

                let mut glyph_count = 0usize;
                for run in buffer.layout_runs() {
                    for glyph in run.glyphs {
                        glyph_count += 1;
                        assert_ne!(
                            glyph.glyph_id, 0,
                            "missing glyph (.notdef) for {family} ({weight:?}) in {label} at byte {:?}",
                            text.get(glyph.start..glyph.end)
                        );
                    }
                }
                assert!(
                    glyph_count > 0,
                    "expected shaped glyphs for {family} ({weight:?}) in {label}"
                );
            }
        }
    }

    #[test]
    fn custom_widget_styles_match_stitch_tokens() {
        let theme = dark_theme();

        let slider_idle = github_slider_style(&theme, slider::Status::Active);
        assert_eq!(slider_idle.rail.width, 4.0);
        assert_eq!(
            slider_idle.handle.shape,
            slider::HandleShape::Circle { radius: 7.0 }
        );
        let slider_hover = github_slider_style(&theme, slider::Status::Hovered);
        assert_eq!(
            slider_hover.handle.shape,
            slider::HandleShape::Circle { radius: 7.5 }
        );

        let cb_unchecked = github_checkbox_style(&theme, checkbox::Status::Active { is_checked: false });
        assert_eq!(cb_unchecked.background, Background::Color(colors::BG_CANVAS));
        assert_eq!(cb_unchecked.border.color, colors::BORDER);
        let cb_checked = github_checkbox_style(&theme, checkbox::Status::Active { is_checked: true });
        assert_eq!(cb_checked.background, Background::Color(colors::ACCENT_BLUE));
        assert_eq!(cb_checked.icon_color, colors::BG_CANVAS);

        let warn_unchecked =
            warning_confirm_checkbox_style(&theme, checkbox::Status::Active { is_checked: false });
        assert_eq!(warn_unchecked.background, Background::Color(colors::BG_SURFACE));
        assert_eq!(warn_unchecked.border.color, colors::WARNING);
        let warn_checked =
            warning_confirm_checkbox_style(&theme, checkbox::Status::Active { is_checked: true });
        assert_eq!(
            warn_checked.background,
            Background::Color(colors::ACCENT_GREEN_DIM)
        );
        assert_eq!(warn_checked.border.color, colors::ACCENT_GREEN);

        let ghost_idle = ghost_danger_button_style(&theme, button::Status::Active);
        assert_eq!(ghost_idle.background, Some(Background::Color(Color::TRANSPARENT)));
        assert_eq!(ghost_idle.text_color, colors::DANGER);
        assert_eq!(ghost_idle.border.color, colors::DANGER.scale_alpha(0.40));
        let ghost_hover = ghost_danger_button_style(&theme, button::Status::Hovered);
        assert_eq!(ghost_hover.background, Some(Background::Color(colors::DANGER.scale_alpha(0.10))));
        assert_eq!(ghost_hover.border.color, colors::DANGER.scale_alpha(0.60));
        let ghost_pressed = ghost_danger_button_style(&theme, button::Status::Pressed);
        assert_eq!(ghost_pressed.background, Some(Background::Color(colors::DANGER.scale_alpha(0.18))));
        assert_eq!(ghost_pressed.border.color, colors::DANGER.scale_alpha(0.75));
        let ghost_disabled = ghost_danger_button_style(&theme, button::Status::Disabled);
        assert_eq!(ghost_disabled.background, Some(Background::Color(Color::TRANSPARENT)));
        assert_eq!(ghost_disabled.text_color, colors::DANGER.scale_alpha(0.50));
        assert_eq!(ghost_disabled.border.color, colors::DANGER.scale_alpha(0.25));
    }

    #[test]
    fn inset_rect_for_stroke_keeps_stroke_inside_bounds() {
        let rect = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(140.0, 28.0));
        let (pos, size, radius) = inset_rect_for_stroke(rect, radii::CONTROL, 1.0);
        assert_eq!(pos, iced::Point::new(0.5, 0.5));
        assert_eq!(size, iced::Size::new(139.0, 27.0));
        assert_eq!(radius, 5.5);

        let tiny = iced::Rectangle::new(iced::Point::new(4.0, 6.0), iced::Size::new(0.5, 0.5));
        let (t_pos, t_size, t_rad) = inset_rect_for_stroke(tiny, 0.2, 2.0);
        assert_eq!(t_pos, iced::Point::new(4.25, 6.25));
        assert_eq!(t_size, iced::Size::ZERO);
        assert_eq!(t_rad, 0.0);

        assert!(card_style(&dark_theme()).snap);
        assert_eq!(tokens::PILL_BORDER_ALPHA, 0.40);
        assert_eq!(tokens::BANNER_BORDER_ALPHA, 0.45);
    }
}
