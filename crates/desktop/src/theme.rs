use iced::font::Weight;
use iced::widget::{checkbox, slider};
use iced::{Background, Border, Color, Font, Theme};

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

/// A tiny-skia renderer in the shape of the app's renderer (a fallback enum once the GPU
/// renderer is compiled in), for tests that draw without a window.
#[cfg(test)]
pub fn test_renderer(font_size: f32) -> iced::Renderer {
    register_bundled_fonts_for_test();
    iced::Renderer::Secondary(iced_tiny_skia::Renderer::new(UI_FONT, iced::Pixels(font_size)))
}

/// The tiny-skia renderer inside a [`test_renderer`], for what only it can do (screenshots,
/// layers, drawing into a pixmap).
#[cfg(test)]
pub fn skia(renderer: &mut iced::Renderer) -> &mut iced_tiny_skia::Renderer {
    match renderer {
        iced::Renderer::Secondary(renderer) => renderer,
        iced::Renderer::Primary(_) => panic!("tests draw with tiny-skia"),
    }
}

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
pub mod role {
    use iced::{color, Color};

    pub const PRIMARY: Color = color!(0x0a84ff);
    /// The point of light from a finished step to the next.
    pub const HANDOVER_LIGHT: Color = color!(0x8fc4ff);
    /// Lighter tint of the accent for text, rims and marks on dark surfaces. A fill
    /// that carries a white label uses `PRIMARY_FILL_HOVER` instead.
    pub const PRIMARY_HOVER: Color = color!(0x409cff);
    /// Hover/pressed fill of the primary button and the selected segment: darker than
    /// `PRIMARY`, so the white label never loses contrast as the pointer arrives.
    pub const PRIMARY_FILL_HOVER: Color = color!(0x0071e3);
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
    pub const INSET_FILL: Color = color!(0x000000, 0.22);

    pub const BACKDROP_BASE: Color = color!(0x0f1d3a);
    /// The soft shade behind the middle of the boot screen.
    pub const BOOT_SHADE: Color = color!(0x050e26);
    /// A word to press that stands on the bare wallpaper.
    pub const BOOT_LINK: Color = color!(0x8cc4ff);

    /// Drop shadow of floating overlays; column panels cast none.
    pub const SHADOW: Color = color!(0x000000, 0.45);
    /// Dim layer under the drawer and the modal; the alpha is set where it is drawn.
    pub const SCRIM: Color = color!(0x000000);

    // Opaque stand-ins for the glass roles composited over `BACKDROP_BASE`, for
    // surfaces that must not let what is under them show through.
    pub const SURFACE_SOLID: Color = color!(0x212e49);
    pub const CONTROL_SOLID: Color = color!(0x2c3852);
    pub const BORDER_SOLID: Color = color!(0x35415a);

    /// Hover washes of the filled hold buttons.
    pub const HOLD_DANGER_HOVER: Color = color!(0x493a4f);
    pub const HOLD_SECONDARY_HOVER: Color = color!(0x39445c);
    /// Face of the filled primary hold while it is held, under the progress fill.
    pub const HOLD_PRIMARY_TRACK: Color = color!(0x0b4b92);

    /// Highlight of each contribution level in the cell effects.
    pub const FX_LIGHT: [Color; 5] = [
        color!(0x8b949e),
        color!(0x2ea043),
        color!(0x3fb950),
        color!(0x56d364),
        color!(0x7ee787),
    ];
    pub const FX_PLUS: Color = color!(0x7ee787);
    pub const FX_MINUS: Color = color!(0xff7b72);

    /// The app mark drawn on the boot splash.
    pub const LOGO_TILE: Color = color!(0x0d1117);
    pub const LOGO_EDGE: Color = color!(0x30363d);
    pub const LOGO_CELLS: [Color; 5] = [
        color!(0x161b22),
        color!(0x216e39),
        color!(0x30a14e),
        color!(0x40c463),
        color!(0x56d364),
    ];

    /// Contribution levels 0..=4; green stays reserved for data.
    pub const HEAT: [Color; 5] = [
        color!(0xffffff, 0.07),
        color!(0x0f5a37),
        color!(0x178a4a),
        color!(0x25b35c),
        color!(0x3ee07a),
    ];
}

/// Colours of the "Khám phá" map and its cards.
pub mod explore {
    use iced::{color, Color};

    // Each node kind as (fill, rim).
    pub const KIND_ROOT: (Color, Color) = (color!(0x0071e3), color!(0x5fb0ff));
    pub const KIND_REPO: (Color, Color) = (color!(0x2b4a92), color!(0x6f9bff));
    pub const KIND_DAY: (Color, Color) = (color!(0x17506a), color!(0x37b4d3));
    pub const KIND_COMMIT: (Color, Color) = (color!(0x22345f), color!(0x7088bd));
    pub const KIND_PR: (Color, Color) = (color!(0x43367f), color!(0xa08bf0));
    pub const KIND_COMMENT: (Color, Color) = (color!(0x5a4320), color!(0xffb340));
    pub const KIND_FILE: (Color, Color) = (color!(0x17503f), color!(0x35d08f));
    pub const KIND_HELPER: (Color, Color) = (color!(0x1c2a4e), color!(0x5a6b95));

    pub const EDGE: Color = color!(0x8faff0, 0.40);
    /// Edges from the root to the selection.
    pub const PATH: Color = color!(0x8fc4ff);
    pub const DOT: Color = color!(0xaac8ff, 0.30);
    pub const LIGHT: Color = color!(0x5496ff, 0.38);
    /// Behind the controls that float over the map.
    pub const CHIP: Color = color!(0x0e1a46, 0.88);

    pub const CARD: Color = color!(0x101d45);
    pub const CARD_HEADER: Color = color!(0x1a2b5f);
    pub const CARD_SECTION: Color = color!(0x152450);
    pub const CARD_RIM: Color = color!(0xaac8ff, 0.38);

    pub const ADDED: Color = color!(0x4fd67c);
    pub const REMOVED: Color = color!(0xff7b72);
    pub const HUNK: Color = color!(0x3c82ff);
    /// Alpha of the line tint behind added, removed and hunk lines.
    pub const TINT: f32 = 0.16;
    /// Alpha of the tint behind a changed word.
    pub const MARK_TINT: f32 = 0.35;

    /// Line numbers and other quiet text on a card.
    pub const FAINT: Color = color!(0x98a6ca);
    /// Links, hunk headers and whatever is being pointed at.
    pub const LINK: Color = color!(0x8fc4ff);
    pub const BUTTON: Color = color!(0xffffff, 0.10);
    pub const BUTTON_HOVER: Color = color!(0xffffff, 0.24);
    pub const BUTTON_OFF: Color = color!(0xffffff, 0.04);
    /// The empty side of a two-column row.
    pub const NO_LINE: Color = color!(0xaac3ff, 0.06);
    pub const DIVIDER: Color = color!(0xaac3ff, 0.35);
    pub const DIVIDER_HANDLE: Color = color!(0xc9dcff);
    pub const GRIP: Color = color!(0xc9dcff, 0.75);
    pub const GRIP_HOVER: Color = color!(0x8fc4ff, 0.45);
    /// The size label shown while a frame or divider is dragged.
    pub const BADGE: Color = color!(0xffffff);
    pub const BADGE_TEXT: Color = color!(0x11214f);
    /// Under a card held by its header.
    pub const HELD_SHADOW: Color = color!(0x02061a, 0.7);
    /// The name that follows the pointer while a section header is dragged.
    pub const GHOST: Color = color!(0x24397c);
    pub const GHOST_SHADOW: Color = color!(0x02061a, 0.6);
    /// Around the shared card while a pulled-out card is held over it.
    pub const DROP_OUTLINE: Color = color!(0x8fc4ff);
    pub const SCROLL_THUMB: Color = color!(0xaac3ff, 0.4);
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub font: Font,
}

/// Type scale; hierarchy comes from size and weight only.
pub mod type_scale {
    use super::{TextStyle, UI_FONT, UI_FONT_MEDIUM, UI_FONT_SEMIBOLD};

    const fn style(size: f32, font: iced::Font) -> TextStyle {
        TextStyle { size, font }
    }

    // SemiBold is the heaviest bundled Inter face.
    pub const TITLE: TextStyle = style(28.0, UI_FONT_SEMIBOLD);
    #[allow(dead_code)] // Spec token without a user yet.
    pub const TITLE2: TextStyle = style(20.0, UI_FONT_SEMIBOLD);
    pub const HEADLINE: TextStyle = style(15.0, UI_FONT_SEMIBOLD);
    pub const BODY: TextStyle = style(13.0, UI_FONT);
    pub const CALLOUT: TextStyle = style(13.0, UI_FONT_MEDIUM);
    pub const CAPTION: TextStyle = style(12.0, UI_FONT);
    pub const CAPTION2: TextStyle = style(11.0, UI_FONT_MEDIUM);
}

/// Layout sizes on an 8 px grid with 4 px subdivisions.
pub mod space {
    pub const WINDOW_PAD: f32 = 12.0;
    pub const COLUMN_GAP: f32 = 12.0;
    pub const PANEL_PAD: f32 = 16.0;
    pub const ROW_MIN_H: f32 = 36.0;
    #[allow(dead_code)] // Spec token without a user yet.
    pub const CONTROL_H: f32 = 30.0;
    pub const SEGMENT_H: f32 = 28.0;
}

pub mod radii {
    pub const CELL: f32 = 3.0;
    pub const CONTROL: f32 = 9.0;
    pub const GROUP: f32 = 11.0;
    pub const PANEL: f32 = 18.0;
    pub const PILL: f32 = 999.0;
}

pub mod tokens {
    pub const PILL_BORDER_ALPHA: f32 = 0.40;
    pub const BANNER_BORDER_ALPHA: f32 = 0.45;
    pub const HOVER_BORDER_ALPHA: f32 = 0.60;
    pub const DISABLED_BORDER_ALPHA: f32 = 0.25;
    /// White thumb of a scrollbar at rest, hovered and dragged.
    pub const SCROLLER_ALPHA: f32 = 0.20;
    pub const SCROLLER_HOVER_ALPHA: f32 = 0.34;
    pub const SCROLLER_DRAG_ALPHA: f32 = 0.46;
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

pub fn github_slider_style(_theme: &Theme, status: slider::Status) -> slider::Style {
    let radius = match status {
        slider::Status::Hovered | slider::Status::Dragged => 7.5,
        slider::Status::Active => 7.0,
    };

    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                Background::Color(role::PRIMARY),
                Background::Color(role::BORDER_SOLID),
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
            background: Background::Color(role::PRIMARY),
            border_width: 2.0,
            border_color: role::BACKDROP_BASE,
        },
    }
}

pub fn github_checkbox_style(_theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let (bg, border_color, icon_color, text_color) = match status {
        checkbox::Status::Active { is_checked: false } => (
            role::BACKDROP_BASE,
            role::BORDER_SOLID,
            role::BACKDROP_BASE,
            role::LABEL,
        ),
        checkbox::Status::Hovered { is_checked: false } => (
            role::BACKDROP_BASE,
            role::SECONDARY_LABEL,
            role::BACKDROP_BASE,
            role::LABEL,
        ),
        checkbox::Status::Active { is_checked: true }
        | checkbox::Status::Hovered { is_checked: true } => (
            role::PRIMARY,
            role::PRIMARY,
            role::BACKDROP_BASE,
            role::LABEL,
        ),
        checkbox::Status::Disabled { is_checked: false } => (
            role::SURFACE_SOLID,
            role::BORDER_SOLID,
            role::SECONDARY_LABEL,
            role::SECONDARY_LABEL,
        ),
        checkbox::Status::Disabled { is_checked: true } => (
            role::PRIMARY.scale_alpha(0.45),
            role::PRIMARY.scale_alpha(0.45),
            role::BACKDROP_BASE,
            role::SECONDARY_LABEL,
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
            role::SURFACE_SOLID,
            role::WARNING,
            Color::WHITE,
            role::LABEL,
        ),
        checkbox::Status::Hovered { is_checked: false } => (
            role::CONTROL_SOLID,
            role::WARNING,
            Color::WHITE,
            role::LABEL,
        ),
        checkbox::Status::Active { is_checked: true }
        | checkbox::Status::Hovered { is_checked: true } => (
            role::WARNING,
            role::WARNING,
            role::BACKDROP_BASE,
            role::LABEL,
        ),
        checkbox::Status::Disabled { is_checked: false } => (
            role::SURFACE_SOLID,
            role::WARNING.scale_alpha(0.40),
            role::SECONDARY_LABEL,
            role::SECONDARY_LABEL,
        ),
        checkbox::Status::Disabled { is_checked: true } => (
            role::WARNING.scale_alpha(0.45),
            role::WARNING.scale_alpha(0.45),
            Color::WHITE,
            role::SECONDARY_LABEL,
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
    use iced::color;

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
        for (name, token, spec) in [
            ("primary", role::PRIMARY, color!(0x0a84ff)),
            ("primary_hover", role::PRIMARY_HOVER, color!(0x409cff)),
            ("primary_fill_hover", role::PRIMARY_FILL_HOVER, color!(0x0071e3)),
            ("success", role::SUCCESS, color!(0x30d158)),
            ("warning", role::WARNING, color!(0xffb340)),
            ("danger", role::DANGER, color!(0xff453a)),
            ("label", role::LABEL, color!(0xffffff, 0.95)),
            ("secondary_label", role::SECONDARY_LABEL, color!(0xebebf5, 0.62)),
            // 0.41, not the spec's 0.38: see the token.
            ("tertiary_label", role::TERTIARY_LABEL, color!(0xebebf5, 0.41)),
            ("separator", role::SEPARATOR, color!(0xffffff, 0.08)),
            ("glass_fill_top", role::GLASS_FILL_TOP, color!(0xffffff, 0.12)),
            ("glass_fill_bottom", role::GLASS_FILL_BOTTOM, color!(0xffffff, 0.075)),
            ("glass_edge", role::GLASS_EDGE, color!(0xffffff, 0.16)),
            ("glass_highlight", role::GLASS_HIGHLIGHT, color!(0xffffff, 0.22)),
            ("inset_fill", role::INSET_FILL, color!(0x000000, 0.22)),
            ("backdrop_base", role::BACKDROP_BASE, color!(0x0f1d3a)),
            ("heat_0", role::HEAT[0], color!(0xffffff, 0.07)),
            ("heat_1", role::HEAT[1], color!(0x0f5a37)),
            ("heat_2", role::HEAT[2], color!(0x178a4a)),
            ("heat_3", role::HEAT[3], color!(0x25b35c)),
            ("heat_4", role::HEAT[4], color!(0x3ee07a)),
        ] {
            assert_eq!(token, spec, "{name}");
        }
    }

    #[test]
    fn solid_surfaces_equal_glass_roles_over_backdrop() {
        for (name, solid, glass_role) in [
            ("SURFACE_SOLID", role::SURFACE_SOLID, role::GLASS_FILL_BOTTOM),
            ("CONTROL_SOLID", role::CONTROL_SOLID, role::GLASS_FILL_TOP),
            ("BORDER_SOLID", role::BORDER_SOLID, role::GLASS_EDGE),
        ] {
            let exact = glass::composite_over(glass_role, role::BACKDROP_BASE);
            assert_eq!(
                solid.into_rgba8(),
                exact.into_rgba8(),
                "{name} drifted from its role composite"
            );
        }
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
            ],
            [3.0, 9.0, 11.0, 18.0, 999.0]
        );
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
        assert_eq!(cb_unchecked.background, Background::Color(role::BACKDROP_BASE));
        assert_eq!(cb_unchecked.border.color, role::BORDER_SOLID);
        let cb_checked = github_checkbox_style(&theme, checkbox::Status::Active { is_checked: true });
        assert_eq!(cb_checked.background, Background::Color(role::PRIMARY));
        assert_eq!(cb_checked.icon_color, role::BACKDROP_BASE);

        let warn_unchecked =
            warning_confirm_checkbox_style(&theme, checkbox::Status::Active { is_checked: false });
        assert_eq!(warn_unchecked.background, Background::Color(role::SURFACE_SOLID));
        assert_eq!(warn_unchecked.border.color, role::WARNING);
        let warn_checked =
            warning_confirm_checkbox_style(&theme, checkbox::Status::Active { is_checked: true });
        assert_eq!(warn_checked.background, Background::Color(role::WARNING));
        assert_eq!(warn_checked.border.color, role::WARNING);
        // A white check is unreadable on amber.
        assert!(glass::contrast_ratio(warn_checked.icon_color, role::WARNING) >= 4.5);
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

        assert_eq!(tokens::PILL_BORDER_ALPHA, 0.40);
        assert_eq!(tokens::BANNER_BORDER_ALPHA, 0.45);
    }
}
