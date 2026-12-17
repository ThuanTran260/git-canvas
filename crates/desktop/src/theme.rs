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

/// Colour roles of the dark palette; code refers to these names, never raw hex.
// Some roles are consumed only by the glass styles and shell that build on them.
#[allow(dead_code)]
pub mod role {
    use iced::{color, Color};

    pub const PRIMARY: Color = color!(0x0a84ff);
    pub const PRIMARY_HOVER: Color = color!(0x409cff);
    pub const SUCCESS: Color = color!(0x30d158);
    pub const WARNING: Color = color!(0xffb340);
    pub const DANGER: Color = color!(0xff453a);

    pub const LABEL: Color = color!(0xffffff, 0.95);
    pub const SECONDARY_LABEL: Color = color!(0xebebf5, 0.62);
    // 0.41 is the lowest alpha that keeps 3:1 over a panel on `BACKDROP_BASE` (spec: 0.38).
    pub const TERTIARY_LABEL: Color = color!(0xebebf5, 0.41);
    pub const SEPARATOR: Color = color!(0xffffff, 0.08);

    pub const GLASS_FILL_TOP: Color = color!(0xffffff, 0.12);
    pub const GLASS_FILL_BOTTOM: Color = color!(0xffffff, 0.075);
    pub const GLASS_EDGE: Color = color!(0xffffff, 0.16);
    pub const GLASS_HIGHLIGHT: Color = color!(0xffffff, 0.22);
    /// Darker bottom edge of a column panel.
    pub const GLASS_SHADE: Color = color!(0x000000, 0.25);
    pub const INSET_FILL: Color = color!(0x000000, 0.22);

    pub const BACKDROP_BASE: Color = color!(0x0f1d3a);
    pub const BACKDROP_GLOW_BLUE: Color = color!(0x1f4e8c);
    pub const BACKDROP_GLOW_TEAL: Color = color!(0x2c8a8f);
    pub const BACKDROP_GLOW_GREEN: Color = color!(0x134a3a);
    // Peak strength of each backdrop wash. Stronger washes drop `SECONDARY_LABEL`
    // on a panel below 4.5:1 (limits: blue 0.175, teal 0.089, green 0.248, lower
    // where two washes overlap).
    pub const GLOW_PEAK_ALPHA_BLUE: f32 = 0.11;
    pub const GLOW_PEAK_ALPHA_TEAL: f32 = 0.07;
    pub const GLOW_PEAK_ALPHA_GREEN: f32 = 0.16;

    /// Drop shadow of floating overlays; column panels cast none.
    pub const SHADOW: Color = color!(0x000000, 0.45);

    /// Contribution levels 0..=4; green stays reserved for data.
    pub const HEAT: [Color; 5] = [
        color!(0xffffff, 0.07),
        color!(0x0f5a37),
        color!(0x178a4a),
        color!(0x25b35c),
        color!(0x3ee07a),
    ];
}

/// Legacy names kept as aliases of [`role`] until every view uses roles.
pub mod colors {
    use super::role;
    use iced::{color, Color};

    pub const BG_CANVAS: Color = role::BACKDROP_BASE;
    // Opaque stand-ins for the glass roles composited over `BACKDROP_BASE`.
    pub const BG_SURFACE: Color = color!(0x212e49);
    pub const BG_ELEVATED: Color = color!(0x2c3852);
    pub const BORDER: Color = color!(0x35415a);
    pub const TEXT_PRIMARY: Color = role::LABEL;
    pub const TEXT_MUTED: Color = role::SECONDARY_LABEL;
    pub const ACCENT_GREEN: Color = role::SUCCESS;
    pub const ACCENT_GREEN_DIM: Color = role::HEAT[2];
    #[allow(dead_code)]
    pub const PRIMARY_HOVER: Color = role::PRIMARY_HOVER;
    pub const ACCENT_BLUE: Color = role::PRIMARY;
    pub const WARNING: Color = role::WARNING;
    pub const DANGER: Color = role::DANGER;

    #[allow(dead_code)]
    pub const HEATMAP_L0: Color = role::HEAT[0];
    #[allow(dead_code)]
    pub const HEATMAP_L1: Color = role::HEAT[1];
    #[allow(dead_code)]
    pub const HEATMAP_L2: Color = role::HEAT[2];
    #[allow(dead_code)]
    pub const HEATMAP_L3: Color = role::HEAT[3];
    #[allow(dead_code)]
    pub const HEATMAP_L4: Color = role::HEAT[4];

    pub const HEATMAP_LEVELS: [Color; 5] = role::HEAT;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub font: Font,
}

/// Type scale; hierarchy comes from size and weight only.
#[allow(dead_code)]
pub mod type_scale {
    use super::{TextStyle, UI_FONT, UI_FONT_MEDIUM, UI_FONT_SEMIBOLD};

    const fn style(size: f32, font: iced::Font) -> TextStyle {
        TextStyle { size, font }
    }

    // SemiBold is the heaviest bundled Inter face.
    pub const TITLE: TextStyle = style(28.0, UI_FONT_SEMIBOLD);
    pub const TITLE2: TextStyle = style(20.0, UI_FONT_SEMIBOLD);
    pub const HEADLINE: TextStyle = style(15.0, UI_FONT_SEMIBOLD);
    pub const BODY: TextStyle = style(13.0, UI_FONT);
    pub const CALLOUT: TextStyle = style(13.0, UI_FONT_MEDIUM);
    pub const CAPTION: TextStyle = style(12.0, UI_FONT);
    pub const CAPTION2: TextStyle = style(11.0, UI_FONT_MEDIUM);
}

/// Layout sizes on an 8 px grid with 4 px subdivisions.
#[allow(dead_code)]
pub mod space {
    pub const WINDOW_PAD: f32 = 12.0;
    pub const COLUMN_GAP: f32 = 12.0;
    pub const PANEL_PAD: f32 = 16.0;
    pub const ROW_MIN_H: f32 = 36.0;
    pub const CONTROL_H: f32 = 30.0;
    pub const SEGMENT_H: f32 = 28.0;
}

#[allow(dead_code)]
pub mod radii {
    pub const CELL: f32 = 3.0;
    pub const CONTROL: f32 = 9.0;
    pub const GROUP: f32 = 11.0;
    pub const PANEL: f32 = 14.0;
    pub const CARD: f32 = PANEL;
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
        "Glass Dark",
        iced::theme::Palette {
            background: role::BACKDROP_BASE,
            text: role::LABEL,
            primary: role::PRIMARY,
            success: role::SUCCESS,
            warning: role::WARNING,
            danger: role::DANGER,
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
    use crate::glass;

    #[test]
    fn dark_theme_is_glass_dark_built_from_roles() {
        let theme = dark_theme();
        assert_eq!(theme.to_string(), "Glass Dark");
        let palette = theme.palette();
        assert_eq!(palette.background, role::BACKDROP_BASE);
        assert_eq!(palette.text, role::LABEL);
        assert_eq!(palette.primary, role::PRIMARY);
        assert_eq!(palette.success, role::SUCCESS);
        assert_eq!(palette.warning, role::WARNING);
        assert_eq!(palette.danger, role::DANGER);
    }

    #[test]
    fn role_tokens_match_spec_values() {
        assert_eq!(role::PRIMARY, color!(0x0a84ff));
        assert_eq!(role::DANGER, color!(0xff453a));
        assert!((role::SECONDARY_LABEL.a - 0.62).abs() < 1e-3);
        assert_eq!(role::HEAT[4], color!(0x3ee07a));
    }

    #[test]
    fn labels_meet_contrast_floor_over_darkest_panel() {
        // The spec sets the floor over the darkest backdrop point; the glow washes are
        // guarded where their peak strength is chosen.
        let panel = glass::composite_over(role::GLASS_FILL_TOP, role::BACKDROP_BASE);
        for (fg, floor) in [
            (role::LABEL, 4.5),
            (role::SECONDARY_LABEL, 4.5),
            (role::TERTIARY_LABEL, 3.0),
        ] {
            let text = glass::composite_over(fg, panel);
            let ratio = glass::contrast_ratio(text, panel);
            assert!(ratio >= floor, "{fg:?}: {ratio:.2} < {floor}");
        }
    }

    #[test]
    fn type_scale_matches_spec() {
        for (style, size, font) in [
            (type_scale::TITLE, 28.0, UI_FONT_SEMIBOLD),
            (type_scale::TITLE2, 20.0, UI_FONT_SEMIBOLD),
            (type_scale::HEADLINE, 15.0, UI_FONT_SEMIBOLD),
            (type_scale::BODY, 13.0, UI_FONT),
            (type_scale::CALLOUT, 13.0, UI_FONT_MEDIUM),
            (type_scale::CAPTION, 12.0, UI_FONT),
            (type_scale::CAPTION2, 11.0, UI_FONT_MEDIUM),
        ] {
            assert_eq!(style.size, size);
            assert_eq!(style.font, font);
        }
    }

    #[test]
    fn spacing_and_radii_match_spec() {
        assert_eq!(
            [
                space::WINDOW_PAD,
                space::COLUMN_GAP,
                space::PANEL_PAD,
                space::ROW_MIN_H,
                space::CONTROL_H,
                space::SEGMENT_H,
            ],
            [12.0, 12.0, 16.0, 36.0, 30.0, 28.0]
        );
        assert_eq!(
            [
                radii::CELL,
                radii::CONTROL,
                radii::GROUP,
                radii::PANEL,
                radii::PILL,
                radii::CARD,
            ],
            [3.0, 9.0, 11.0, 14.0, 999.0, radii::PANEL]
        );
    }

    #[test]
    fn legacy_color_names_alias_roles() {
        assert_eq!(colors::BG_CANVAS, role::BACKDROP_BASE);
        assert_eq!(colors::TEXT_PRIMARY, role::LABEL);
        assert_eq!(colors::TEXT_MUTED, role::SECONDARY_LABEL);
        assert_eq!(colors::ACCENT_BLUE, role::PRIMARY);
        assert_eq!(colors::ACCENT_GREEN, role::SUCCESS);
        assert_eq!(colors::WARNING, role::WARNING);
        assert_eq!(colors::DANGER, role::DANGER);
        assert_eq!(colors::HEATMAP_LEVELS, role::HEAT);
    }

    #[test]
    fn opaque_surface_aliases_equal_glass_roles_over_backdrop() {
        for (name, alias, glass_role) in [
            ("BG_SURFACE", colors::BG_SURFACE, role::GLASS_FILL_BOTTOM),
            ("BG_ELEVATED", colors::BG_ELEVATED, role::GLASS_FILL_TOP),
            ("BORDER", colors::BORDER, role::GLASS_EDGE),
        ] {
            let exact = glass::composite_over(glass_role, role::BACKDROP_BASE);
            assert_eq!(
                alias.into_rgba8(),
                exact.into_rgba8(),
                "{name} drifted from its role composite"
            );
        }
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
        assert_eq!(radius, 8.5);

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
