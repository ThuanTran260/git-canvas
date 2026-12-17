use iced::gradient::Linear;
use iced::overlay::menu;
use iced::widget::canvas;
use iced::widget::{button, container, pick_list, text_editor, text_input};
use iced::{Background, Border, Color, Gradient, Point, Radians, Rectangle, Shadow, Size, Theme};

use crate::theme::{colors, inset_rect_for_stroke, radii, tokens};

/// Builds a vertical top-to-bottom (`Radians::PI`) linear gradient background.
///
/// `iced_core::angle::Radians::PI.to_distance(&bounds)` maps `start` to the top edge
/// (`0.0`) and `end` to the bottom edge (`1.0`), avoiding any offscreen buffer allocation.
pub fn vertical_gradient_bg(stops: &[(f32, Color)]) -> Background {
    let mut linear = Linear::new(Radians::PI);
    for &(offset, color) in stops {
        linear = linear.add_stop(offset, color);
    }
    Background::Gradient(Gradient::Linear(linear))
}

/// Builds a vertical `canvas::gradient::Linear` from `(0, 0)` to `(0, height)`.
pub fn canvas_vertical_gradient(height: f32, stops: &[(f32, Color)]) -> canvas::gradient::Linear {
    let mut linear = canvas::gradient::Linear::new(Point::ORIGIN, Point::new(0.0, height.max(1.0)));
    for &(offset, color) in stops {
        linear = linear.add_stop(offset, color);
    }
    linear
}

/// Linearly interpolates between `a` and `b` in sRGB channel space.
pub fn blend_color(a: Color, b: Color, t: f32) -> Color {
    let k = t.clamp(0.0, 1.0);
    Color {
        r: (a.r + (b.r - a.r) * k).clamp(0.0, 1.0),
        g: (a.g + (b.g - a.g) * k).clamp(0.0, 1.0),
        b: (a.b + (b.b - a.b) * k).clamp(0.0, 1.0),
        a: (a.a + (b.a - a.a) * k).clamp(0.0, 1.0),
    }
}

/// Builds a vertical gradient whose stops are pre-blended over an opaque `backdrop`
/// so every stop has `a = 1.0` and hits `tiny-skia`'s opaque span blitter fast-path.
fn vertical_opaque_gradient_over(backdrop: Color, stops: &[(f32, Color)]) -> Background {
    let mut linear = Linear::new(Radians::PI);
    for &(offset, color) in stops {
        linear = linear.add_stop(offset, composite_over(color, backdrop));
    }
    Background::Gradient(Gradient::Linear(linear))
}

/// Alpha-composites `fg` over opaque `bg`.
pub fn composite_over(fg: Color, bg: Color) -> Color {
    let a = fg.a.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    Color {
        r: (fg.r * a + bg.r * inv).clamp(0.0, 1.0),
        g: (fg.g * a + bg.g * inv).clamp(0.0, 1.0),
        b: (fg.b * a + bg.b * inv).clamp(0.0, 1.0),
        a: 1.0,
    }
}

fn opaque_over_canvas(c: Color) -> Color {
    composite_over(c, colors::BG_CANVAS)
}

fn linearize_channel(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.1 relative luminance for an opaque sRGB color.
pub fn relative_luminance(c: Color) -> f32 {
    0.2126 * linearize_channel(c.r)
        + 0.7152 * linearize_channel(c.g)
        + 0.0722 * linearize_channel(c.b)
}

/// Ensures small semantic accent text on tinted Liquid Glass stays >= 4.5:1 WCAG AA.
pub fn readable_accent_text(accent: Color) -> Color {
    const MIN_ACCENT_LUMINANCE: f32 = 0.315;
    if relative_luminance(accent) >= MIN_ACCENT_LUMINANCE {
        return accent;
    }
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        if relative_luminance(blend_color(accent, Color::WHITE, mid)) >= MIN_ACCENT_LUMINANCE {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    blend_color(accent, Color::WHITE, hi)
}

/// WCAG 2.1 contrast ratio (`1.0..=21.0`) between `fg` (composited over `bg`) and `bg`.
#[cfg(test)]
pub fn contrast_ratio(fg: Color, bg: Color) -> f32 {
    let effective_fg = if fg.a < 1.0 {
        composite_over(fg, bg)
    } else {
        fg
    };
    let l1 = relative_luminance(effective_fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// Evaluates the minimum WCAG contrast of `text_color` across every gradient stop of `bg`
/// composited over `backdrop`.
#[cfg(test)]
fn min_contrast_over_background(text_color: Color, bg: Background, backdrop: Color) -> f32 {
    use iced::gradient::ColorStop;
    match bg {
        Background::Color(c) => contrast_ratio(text_color, composite_over(c, backdrop)),
        Background::Gradient(Gradient::Linear(linear)) => linear
            .stops
            .iter()
            .flatten()
            .map(|ColorStop { color, .. }| {
                contrast_ratio(text_color, composite_over(*color, backdrop))
            })
            .fold(f32::INFINITY, f32::min),
    }
}

fn glass_rim(alpha: f32) -> Color {
    Color::from_rgba(0.84, 0.90, 0.98, alpha.clamp(0.0, 1.0))
}

/// Primary clear Liquid Glass card (`Shadow::default()`, zero offscreen buffers).
pub fn card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x21, 0x29, 0x35, 0.96)),
                (1.0, Color::from_rgba8(0x18, 0x1f, 0x28, 0.97)),
            ],
        )),
        text_color: Some(colors::TEXT_PRIMARY),
        border: Border {
            color: glass_rim(0.22),
            width: 1.0,
            radius: radii::CARD.into(),
        },
        snap: true,
        shadow: Shadow::default(),
    }
}

/// Recessed clear Liquid Glass sub-card for card-in-card hierarchy (`Shadow::default()`).
pub fn sub_card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x17, 0x1d, 0x26, 0.94)),
                (1.0, Color::from_rgba8(0x0f, 0x13, 0x1a, 0.96)),
            ],
        )),
        text_color: Some(colors::TEXT_PRIMARY),
        border: Border {
            color: glass_rim(0.16),
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        snap: true,
        shadow: Shadow::default(),
    }
}

/// Elevated clear Liquid Glass tray/well (`swatch_tray`, `count_box`, `mode_tabs`, `keycap`).
pub fn elevated_panel_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x21, 0x29, 0x35, 0.95)),
                (1.0, Color::from_rgba8(0x16, 0x1c, 0x24, 0.96)),
            ],
        )),
        text_color: Some(colors::TEXT_PRIMARY),
        border: Border {
            color: glass_rim(0.20),
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        snap: true,
        shadow: Shadow::default(),
    }
}

/// Top header bar Liquid Glass surface (`Shadow::default()`).
pub fn header_bar_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x20, 0x28, 0x34, 0.96)),
                (1.0, Color::from_rgba8(0x15, 0x1a, 0x22, 0.97)),
            ],
        )),
        text_color: Some(colors::TEXT_PRIMARY),
        border: Border::default(),
        snap: true,
        shadow: Shadow::default(),
    }
}

/// Translucent glass hairline divider.
pub fn hairline_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(glass_rim(0.14))),
        ..container::Style::default()
    }
}

/// Floating modal Liquid Glass pane (`AutoFillModal`), zero CPU SDF shadow + crisp rim.
pub fn modal_card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x22, 0x2a, 0x36, 0.97)),
                (1.0, Color::from_rgba8(0x1a, 0x21, 0x2b, 0.98)),
            ],
        )),
        text_color: Some(colors::TEXT_PRIMARY),
        border: Border {
            color: glass_rim(0.32),
            width: 1.0,
            radius: radii::CARD.into(),
        },
        snap: true,
        shadow: Shadow::default(),
    }
}

/// Floating slide-over drawer Liquid Glass panel (`guide_zone.rs`), zero CPU SDF shadow.
pub fn drawer_panel_style(progress: f32) -> impl Fn(&Theme) -> container::Style {
    let p = progress.clamp(0.0, 1.0);
    move |_| container::Style {
        background: Some(vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x1f, 0x26, 0x32, 0.97)),
                (1.0, Color::from_rgba8(0x10, 0x15, 0x1c, 0.98)),
            ],
        )),
        text_color: Some(colors::TEXT_PRIMARY),
        border: Border {
            color: glass_rim(0.30 * p),
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Floating toast Liquid Glass card (`toast.rs`), zero CPU SDF shadow + crisp rim.
pub fn toast_card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x21, 0x29, 0x35, 0.96)),
                (1.0, Color::from_rgba8(0x15, 0x1b, 0x23, 0.98)),
            ],
        )),
        text_color: Some(colors::TEXT_PRIMARY),
        border: Border {
            color: glass_rim(0.30),
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Floating boot/loading pill (`loading.rs`), zero CPU SDF shadow + crisp rim.
pub fn boot_pill_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x22, 0x2a, 0x36, 0.96)),
                (1.0, Color::from_rgba8(0x18, 0x1e, 0x27, 0.98)),
            ],
        )),
        text_color: Some(colors::TEXT_PRIMARY),
        border: Border {
            color: glass_rim(0.30),
            width: 1.0,
            radius: radii::PILL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Tinted green Liquid Glass primary button (`>= 4.5:1` white text contrast across all stops).
pub fn primary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Active => button::Style {
            background: Some(vertical_gradient_bg(&[
                (0.0, Color::from_rgb8(0x21, 0x80, 0x34)),
                (1.0, Color::from_rgb8(0x15, 0x53, 0x21)),
            ])),
            text_color: Color::WHITE,
            border: Border {
                color: Color::from_rgba8(0x46, 0xd8, 0x64, 0.85),
                width: 1.0,
                radius: radii::CONTROL.into(),
            },
            snap: true,
            shadow: Shadow::default(),
        },
        button::Status::Hovered => button::Style {
            background: Some(vertical_gradient_bg(&[
                (0.0, Color::from_rgb8(0x24, 0x88, 0x38)),
                (1.0, Color::from_rgb8(0x18, 0x62, 0x27)),
            ])),
            text_color: Color::WHITE,
            border: Border {
                color: Color::from_rgba8(0x6b, 0xf2, 0x85, 0.96),
                width: 1.0,
                radius: radii::CONTROL.into(),
            },
            snap: true,
            shadow: Shadow::default(),
        },
        button::Status::Pressed => button::Style {
            background: Some(vertical_gradient_bg(&[
                (0.0, Color::from_rgb8(0x18, 0x62, 0x28)),
                (1.0, Color::from_rgb8(0x22, 0x82, 0x36)),
            ])),
            text_color: Color::WHITE,
            border: Border {
                color: colors::ACCENT_GREEN.scale_alpha(0.80),
                width: 1.0,
                radius: radii::CONTROL.into(),
            },
            snap: true,
            shadow: Shadow::default(),
        },
        button::Status::Disabled => button::Style {
            background: Some(vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (0.0, Color::from_rgba8(0x23, 0x29, 0x32, 0.85)),
                    (1.0, Color::from_rgba8(0x1c, 0x21, 0x28, 0.85)),
                ],
            )),
            text_color: colors::TEXT_MUTED,
            border: Border {
                color: glass_rim(0.12),
                width: 1.0,
                radius: radii::CONTROL.into(),
            },
            snap: true,
            shadow: Shadow::default(),
        },
    }
}

/// Clear slate Liquid Glass secondary button (`Shadow::default()`).
pub fn secondary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Active => button::Style {
            background: Some(vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (0.0, Color::from_rgba8(0x2f, 0x38, 0x46, 0.90)),
                    (1.0, Color::from_rgba8(0x1d, 0x23, 0x2c, 0.94)),
                ],
            )),
            text_color: colors::TEXT_PRIMARY,
            border: Border {
                color: glass_rim(0.18),
                width: 1.0,
                radius: radii::CONTROL.into(),
            },
            snap: true,
            shadow: Shadow::default(),
        },
        button::Status::Hovered => button::Style {
            background: Some(vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (0.0, Color::from_rgba8(0x39, 0x44, 0x54, 0.94)),
                    (1.0, Color::from_rgba8(0x24, 0x2b, 0x36, 0.96)),
                ],
            )),
            text_color: colors::TEXT_PRIMARY,
            border: Border {
                color: glass_rim(0.30),
                width: 1.0,
                radius: radii::CONTROL.into(),
            },
            snap: true,
            shadow: Shadow::default(),
        },
        button::Status::Pressed => button::Style {
            background: Some(vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (0.0, Color::from_rgba8(0x1a, 0x20, 0x28, 0.96)),
                    (1.0, Color::from_rgba8(0x24, 0x2c, 0x37, 0.94)),
                ],
            )),
            text_color: colors::TEXT_PRIMARY,
            border: Border {
                color: glass_rim(0.22),
                width: 1.0,
                radius: radii::CONTROL.into(),
            },
            snap: true,
            shadow: Shadow::default(),
        },
        button::Status::Disabled => button::Style {
            background: Some(vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (0.0, Color::from_rgba8(0x1a, 0x20, 0x28, 0.80)),
                    (1.0, Color::from_rgba8(0x15, 0x1a, 0x21, 0.80)),
                ],
            )),
            text_color: colors::TEXT_MUTED,
            border: Border {
                color: glass_rim(0.10),
                width: 1.0,
                radius: radii::CONTROL.into(),
            },
            snap: true,
            shadow: Shadow::default(),
        },
    }
}

/// Header Repo / Guide pill button Liquid Glass style (`Shadow::default()`).
pub fn chip_button_style(open: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if open {
            button::Style {
                background: Some(vertical_opaque_gradient_over(
                    colors::BG_CANVAS,
                    &[
                        (0.0, Color::from_rgba8(0x1b, 0x34, 0x52, 0.94)),
                        (1.0, Color::from_rgba8(0x11, 0x1f, 0x32, 0.96)),
                    ],
                )),
                text_color: colors::TEXT_PRIMARY,
                border: Border {
                    color: colors::ACCENT_BLUE,
                    width: 1.0,
                    radius: radii::PILL.into(),
                },
                snap: true,
                shadow: Shadow::default(),
            }
        } else {
            let base = secondary_button_style(theme, status);
            button::Style {
                border: Border {
                    radius: radii::PILL.into(),
                    ..base.border
                },
                ..base
            }
        }
    }
}

/// Segmented control button Liquid Glass style (`Shadow::default()`).
pub fn segmented_button_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if selected {
            button::Style {
                background: Some(vertical_opaque_gradient_over(
                    colors::BG_CANVAS,
                    &[
                        (0.0, Color::from_rgba8(0x1b, 0x34, 0x52, 0.94)),
                        (1.0, Color::from_rgba8(0x11, 0x1f, 0x32, 0.96)),
                    ],
                )),
                text_color: blend_color(colors::ACCENT_BLUE, Color::WHITE, 0.22),
                border: Border {
                    color: colors::ACCENT_BLUE,
                    width: 1.0,
                    radius: radii::CONTROL.into(),
                },
                snap: true,
                shadow: Shadow::default(),
            }
        } else {
            secondary_button_style(theme, status)
        }
    }
}

/// Year selector pill Liquid Glass style (`Shadow::default()`).
pub fn year_button_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        if active {
            button::Style {
                background: Some(vertical_opaque_gradient_over(
                    colors::BG_CANVAS,
                    &[
                        (0.0, Color::from_rgba8(0x28, 0x37, 0x4d, 0.94)),
                        (1.0, Color::from_rgba8(0x1a, 0x23, 0x31, 0.96)),
                    ],
                )),
                text_color: blend_color(colors::ACCENT_BLUE, Color::WHITE, 0.30),
                border: Border {
                    color: colors::ACCENT_BLUE,
                    width: 1.0,
                    radius: radii::CONTROL.into(),
                },
                snap: true,
                shadow: Shadow::default(),
            }
        } else {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(if hovered {
                    vertical_opaque_gradient_over(
                        colors::BG_CANVAS,
                        &[
                            (0.0, Color::from_rgba8(0x2c, 0x35, 0x43, 0.92)),
                            (1.0, Color::from_rgba8(0x1f, 0x26, 0x31, 0.94)),
                        ],
                    )
                } else {
                    vertical_opaque_gradient_over(
                        colors::BG_CANVAS,
                        &[
                            (0.0, Color::from_rgba8(0x18, 0x1e, 0x27, 0.88)),
                            (1.0, Color::from_rgba8(0x11, 0x16, 0x1d, 0.92)),
                        ],
                    )
                }),
                text_color: if hovered {
                    colors::TEXT_PRIMARY
                } else {
                    colors::TEXT_MUTED
                },
                border: Border {
                    color: if hovered {
                        glass_rim(0.26)
                    } else {
                        glass_rim(0.14)
                    },
                    width: 1.0,
                    radius: radii::CONTROL.into(),
                },
                snap: true,
                shadow: Shadow::default(),
            }
        }
    }
}

/// Warning guard CTA button Liquid Glass style (`Shadow::default()`).
pub fn guard_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let base_border = Border {
        color: colors::WARNING.scale_alpha(tokens::PILL_BORDER_ALPHA),
        width: 1.0,
        radius: radii::CONTROL.into(),
    };
    match status {
        button::Status::Active => button::Style {
            background: Some(vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (0.0, Color::from_rgba8(0x2d, 0x28, 0x1f, 0.92)),
                    (1.0, Color::from_rgba8(0x1a, 0x1c, 0x1f, 0.96)),
                ],
            )),
            text_color: colors::WARNING,
            border: base_border,
            snap: true,
            shadow: Shadow::default(),
        },
        button::Status::Hovered => button::Style {
            background: Some(vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (
                        0.0,
                        blend_color(Color::from_rgb8(0x21, 0x1e, 0x16), colors::WARNING, 0.16)
                            .scale_alpha(0.95),
                    ),
                    (
                        1.0,
                        blend_color(Color::from_rgb8(0x18, 0x16, 0x12), colors::WARNING, 0.10)
                            .scale_alpha(0.96),
                    ),
                ],
            )),
            text_color: colors::WARNING,
            border: Border {
                color: colors::WARNING,
                ..base_border
            },
            snap: true,
            shadow: Shadow::default(),
        },
        button::Status::Pressed => button::Style {
            background: Some(vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (
                        0.0,
                        blend_color(Color::from_rgb8(0x17, 0x15, 0x11), colors::WARNING, 0.10)
                            .scale_alpha(0.96),
                    ),
                    (
                        1.0,
                        blend_color(Color::from_rgb8(0x22, 0x1e, 0x16), colors::WARNING, 0.18)
                            .scale_alpha(0.96),
                    ),
                ],
            )),
            text_color: colors::WARNING,
            border: base_border,
            snap: true,
            shadow: Shadow::default(),
        },
        button::Status::Disabled => button::Style {
            background: Some(vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (0.0, Color::from_rgba8(0x1b, 0x20, 0x27, 0.88)),
                    (1.0, Color::from_rgba8(0x15, 0x19, 0x1f, 0.90)),
                ],
            )),
            text_color: colors::WARNING.scale_alpha(0.80),
            border: base_border,
            snap: true,
            shadow: Shadow::default(),
        },
    }
}

/// Tinted Liquid Glass banner container (`Shadow::default()`).
pub fn banner_style(accent: Color) -> impl Fn(&Theme) -> container::Style {
    let top = opaque_over_canvas(
        blend_color(Color::from_rgb8(0x14, 0x19, 0x22), accent, 0.14).scale_alpha(0.95),
    );
    let bot = opaque_over_canvas(
        blend_color(Color::from_rgb8(0x0d, 0x11, 0x17), accent, 0.06).scale_alpha(0.97),
    );
    move |_| container::Style {
        background: Some(vertical_gradient_bg(&[(0.0, top), (1.0, bot)])),
        border: Border {
            color: accent.scale_alpha(tokens::BANNER_BORDER_ALPHA),
            width: 1.0,
            radius: 6.0.into(),
        },
        snap: true,
        shadow: Shadow::default(),
        ..container::Style::default()
    }
}

/// Tinted Liquid Glass status pill (`Shadow::default()`).
pub fn pill_style(accent: Color) -> impl Fn(&Theme) -> container::Style {
    let top = opaque_over_canvas(
        blend_color(Color::from_rgb8(0x15, 0x1b, 0x24), accent, 0.18).scale_alpha(0.95),
    );
    let bot = opaque_over_canvas(
        blend_color(Color::from_rgb8(0x0e, 0x13, 0x1a), accent, 0.08).scale_alpha(0.97),
    );
    move |_| container::Style {
        background: Some(vertical_gradient_bg(&[(0.0, top), (1.0, bot)])),
        border: Border {
            color: accent.scale_alpha(tokens::PILL_BORDER_ALPHA),
            width: 1.0,
            radius: radii::PILL.into(),
        },
        snap: true,
        shadow: Shadow::default(),
        ..container::Style::default()
    }
}

/// Custom-bordered translucent pill (header auth pills, repo pills, `Shadow::default()`).
pub fn tinted_pill_style(
    bg_accent: Color,
    border_color: Color,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, blend_color(bg_accent, Color::WHITE, 0.06)),
                (1.0, blend_color(bg_accent, Color::BLACK, 0.08)),
            ],
        )),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: radii::PILL.into(),
        },
        snap: true,
        shadow: Shadow::default(),
        ..container::Style::default()
    }
}

/// Green-tinted Liquid Glass success card (`step_push.rs`, `step_commits.rs`, `Shadow::default()`).
pub fn success_card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_opaque_gradient_over(
            colors::BG_SURFACE,
            &[
                (0.0, Color::from_rgba8(0x29, 0x98, 0x40, 0.21)),
                (1.0, Color::from_rgba8(0x1a, 0x69, 0x2b, 0.11)),
            ],
        )),
        border: Border {
            color: colors::ACCENT_GREEN.scale_alpha(tokens::BANNER_BORDER_ALPHA),
            width: 1.0,
            radius: 8.0.into(),
        },
        snap: true,
        shadow: Shadow::default(),
        ..container::Style::default()
    }
}

/// Recessed Liquid Glass text input style.
pub fn input_style(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => colors::ACCENT_BLUE,
        text_input::Status::Hovered => glass_rim(0.32),
        text_input::Status::Active => glass_rim(0.16),
        text_input::Status::Disabled => glass_rim(0.10),
    };
    let background = match status {
        text_input::Status::Disabled => vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x16, 0x1b, 0x22, 0.85)),
                (1.0, Color::from_rgba8(0x12, 0x16, 0x1c, 0.85)),
            ],
        ),
        text_input::Status::Focused { .. } | text_input::Status::Hovered => {
            vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (0.0, Color::from_rgba8(0x15, 0x1b, 0x24, 0.96)),
                    (1.0, Color::from_rgba8(0x0d, 0x11, 0x17, 0.98)),
                ],
            )
        }
        text_input::Status::Active => vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x12, 0x17, 0x1f, 0.95)),
                (1.0, Color::from_rgba8(0x0d, 0x11, 0x17, 0.97)),
            ],
        ),
    };
    let value_color = match status {
        text_input::Status::Disabled => colors::TEXT_MUTED,
        _ => colors::TEXT_PRIMARY,
    };

    text_input::Style {
        background,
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

/// Recessed Liquid Glass text editor style.
pub fn text_editor_style(_theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let border_color = match status {
        text_editor::Status::Focused { .. } => colors::ACCENT_BLUE,
        text_editor::Status::Hovered => glass_rim(0.32),
        text_editor::Status::Active => glass_rim(0.16),
        text_editor::Status::Disabled => glass_rim(0.10),
    };
    let background = match status {
        text_editor::Status::Disabled => vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x16, 0x1b, 0x22, 0.85)),
                (1.0, Color::from_rgba8(0x12, 0x16, 0x1c, 0.85)),
            ],
        ),
        _ => vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x13, 0x18, 0x20, 0.96)),
                (1.0, Color::from_rgba8(0x0d, 0x11, 0x17, 0.98)),
            ],
        ),
    };
    let value_color = match status {
        text_editor::Status::Disabled => colors::TEXT_MUTED,
        _ => colors::TEXT_PRIMARY,
    };

    text_editor::Style {
        background,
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

/// Clear Liquid Glass pick-list trigger style.
pub fn pick_list_style(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let border_color = match status {
        pick_list::Status::Opened { .. } => colors::ACCENT_BLUE,
        pick_list::Status::Hovered => glass_rim(0.30),
        pick_list::Status::Active => glass_rim(0.18),
    };
    let background = match status {
        pick_list::Status::Opened { .. } | pick_list::Status::Hovered => {
            vertical_opaque_gradient_over(
                colors::BG_CANVAS,
                &[
                    (0.0, Color::from_rgba8(0x27, 0x30, 0x3d, 0.94)),
                    (1.0, Color::from_rgba8(0x15, 0x1a, 0x22, 0.97)),
                ],
            )
        }
        pick_list::Status::Active => vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x21, 0x28, 0x33, 0.94)),
                (1.0, Color::from_rgba8(0x12, 0x17, 0x1e, 0.97)),
            ],
        ),
    };

    pick_list::Style {
        text_color: colors::TEXT_PRIMARY,
        placeholder_color: colors::TEXT_MUTED,
        handle_color: colors::TEXT_MUTED,
        background,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
    }
}

/// Floating Liquid Glass pick-list dropdown menu (zero CPU SDF shadow + crisp rim).
pub fn pick_list_menu_style(_theme: &Theme) -> menu::Style {
    menu::Style {
        background: vertical_opaque_gradient_over(
            colors::BG_CANVAS,
            &[
                (0.0, Color::from_rgba8(0x25, 0x2e, 0x3b, 0.98)),
                (1.0, Color::from_rgba8(0x14, 0x19, 0x21, 0.99)),
            ],
        ),
        border: Border {
            color: glass_rim(0.30),
            width: 1.0,
            radius: 6.0.into(),
        },
        text_color: colors::TEXT_PRIMARY,
        selected_text_color: Color::WHITE,
        selected_background: Background::Color(colors::ACCENT_BLUE.scale_alpha(0.35)),
        shadow: Shadow::default(),
    }
}

/// Renders the Liquid Glass background, optional progress fill, and symmetric 1px outer border
/// for `HoldConfirmButton`.
///
/// For non-ghost buttons, the vertical linear gradient confines its top specular reflection
/// strictly to `0.0..0.28` and passes through exact `bg_color` across `0.28..=0.58` so the
/// vertical midpoint remains pixel-accurate to `bg_color`.
#[allow(clippy::too_many_arguments)]
pub fn paint_hold_glass_frame(
    frame: &mut canvas::Frame,
    bounds_size: Size,
    radius: f32,
    ghost: bool,
    disabled: bool,
    bg_color: Color,
    border_color: Color,
    progress_fill: Option<(canvas::Path, Color)>,
) {
    let outer = canvas::Path::rounded_rectangle(Point::ORIGIN, bounds_size, radius.into());
    if bg_color.a > 0.0 {
        if ghost || disabled {
            frame.fill(&outer, bg_color);
        } else {
            let top_sheen = blend_color(bg_color, Color::WHITE, 0.10);
            let bottom_shade = blend_color(bg_color, Color::BLACK, 0.08);
            let glass_fill = canvas_vertical_gradient(
                bounds_size.height,
                &[
                    (0.0, top_sheen),
                    (0.28, bg_color),
                    (0.58, bg_color),
                    (1.0, bottom_shade),
                ],
            );
            frame.fill(&outer, glass_fill);
        }
    }

    if let Some((fill_path, fill_color)) = progress_fill {
        if ghost || disabled {
            frame.fill(&fill_path, fill_color);
        } else {
            let top_sheen = blend_color(fill_color, Color::WHITE, 0.14);
            let progress_grad = canvas_vertical_gradient(
                bounds_size.height,
                &[
                    (0.0, top_sheen),
                    (0.28, fill_color),
                    (0.65, fill_color),
                    (1.0, blend_color(fill_color, Color::BLACK, 0.08)),
                ],
            );
            frame.fill(&fill_path, progress_grad);
        }
    }

    let full_rect = Rectangle::new(Point::ORIGIN, bounds_size);
    let (border_pos, border_size, border_radius) = inset_rect_for_stroke(full_rect, radius, 1.0);
    let border_path =
        canvas::Path::rounded_rectangle(border_pos, border_size, border_radius.into());
    frame.stroke(
        &border_path,
        canvas::Stroke::default()
            .with_color(border_color)
            .with_width(1.0),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_zero_shadow(shadow: Shadow, name: &str) {
        assert_eq!(
            shadow.color.a, 0.0,
            "{name}: non-floating surface must have zero shadow alpha"
        );
        assert_eq!(
            shadow.blur_radius, 0.0,
            "{name}: non-floating surface must have zero shadow blur_radius"
        );
    }

    fn assert_safe_border_radius(border: Border, name: &str) {
        if border.width == 1.0 {
            let radii = <[f32; 4]>::from(border.radius);
            for r in radii {
                assert!(
                    r == 0.0 || r >= 1.5,
                    "{name}: border radius {r} with 1px width would trigger temp mask in tiny-skia"
                );
            }
        }
    }

    #[test]
    fn non_floating_surfaces_have_zero_shadow_and_safe_border_radii() {
        let theme = Theme::Dark;
        for (name, style) in [
            ("card_style", card_style(&theme)),
            ("sub_card_style", sub_card_style(&theme)),
            ("elevated_panel_style", elevated_panel_style(&theme)),
            ("header_bar_style", header_bar_style(&theme)),
            ("banner_style", banner_style(colors::ACCENT_BLUE)(&theme)),
            ("pill_style", pill_style(colors::ACCENT_GREEN)(&theme)),
            ("success_card_style", success_card_style(&theme)),
        ] {
            assert_zero_shadow(style.shadow, name);
            assert_safe_border_radius(style.border, name);
            assert!(
                matches!(style.background, Some(Background::Gradient(_))),
                "{name}: expected Liquid Glass Linear gradient background"
            );
        }

        for status in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
            button::Status::Disabled,
        ] {
            for (name, style) in [
                ("primary_button_style", primary_button_style(&theme, status)),
                ("secondary_button_style", secondary_button_style(&theme, status)),
                ("chip_button_open", chip_button_style(true)(&theme, status)),
                ("chip_button_closed", chip_button_style(false)(&theme, status)),
                ("segmented_selected", segmented_button_style(true)(&theme, status)),
                ("year_active", year_button_style(true)(&theme, status)),
                ("year_inactive", year_button_style(false)(&theme, status)),
                ("guard_button_style", guard_button_style(&theme, status)),
            ] {
                assert_zero_shadow(style.shadow, name);
                assert_safe_border_radius(style.border, name);
                assert!(
                    matches!(style.background, Some(Background::Gradient(_))),
                    "{name} ({status:?}): expected Liquid Glass Linear gradient background"
                );
            }
        }
    }

    #[test]
    fn floating_overlays_enforce_shadow_blur_budget_le_16() {
        let theme = Theme::Dark;
        for (name, style) in [
            ("modal_card_style", modal_card_style(&theme)),
            ("drawer_panel_style(1.0)", drawer_panel_style(1.0)(&theme)),
            ("drawer_panel_style(0.5)", drawer_panel_style(0.5)(&theme)),
            ("toast_card_style", toast_card_style(&theme)),
            ("boot_pill_style", boot_pill_style(&theme)),
        ] {
            assert_zero_shadow(style.shadow, name);
            assert_safe_border_radius(style.border, name);
            assert!(
                matches!(style.background, Some(Background::Gradient(_))),
                "{name}: expected Liquid Glass Linear gradient background"
            );
        }

        let menu_style = pick_list_menu_style(&theme);
        assert_zero_shadow(menu_style.shadow, "pick_list_menu_style");
        assert_safe_border_radius(menu_style.border, "pick_list_menu_style");
    }

    #[test]
    fn liquid_glass_surfaces_meet_wcag_aa_contrast() {
        let theme = Theme::Dark;
        let canvas = colors::BG_CANVAS;
        let card_top = match card_style(&theme).background {
            Some(Background::Gradient(Gradient::Linear(linear))) => linear
                .stops
                .iter()
                .flatten()
                .map(|stop| composite_over(stop.color, canvas))
                .max_by(|a, b| relative_luminance(*a).total_cmp(&relative_luminance(*b)))
                .unwrap_or(canvas),
            _ => canvas,
        };

        // Primary & muted text on clear/elevated/recessed/floating glass containers (>= 4.5:1 AA)
        for (name, style) in [
            ("card_style", card_style(&theme)),
            ("sub_card_style", sub_card_style(&theme)),
            ("elevated_panel_style", elevated_panel_style(&theme)),
            ("header_bar_style", header_bar_style(&theme)),
            ("modal_card_style", modal_card_style(&theme)),
            ("drawer_panel_style", drawer_panel_style(1.0)(&theme)),
            ("toast_card_style", toast_card_style(&theme)),
            ("boot_pill_style", boot_pill_style(&theme)),
        ] {
            let bg = style.background.expect("bg");
            let primary_cr = min_contrast_over_background(colors::TEXT_PRIMARY, bg, canvas);
            let muted_cr = min_contrast_over_background(colors::TEXT_MUTED, bg, canvas);
            assert!(
                primary_cr >= 4.5,
                "{name}: TEXT_PRIMARY contrast {primary_cr:.2} < 4.5"
            );
            assert!(
                muted_cr >= 4.5,
                "{name}: TEXT_MUTED contrast {muted_cr:.2} < 4.5"
            );
        }

        // Primary CTA white text >= 4.5:1 across Active/Hovered/Pressed
        for status in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
        ] {
            let btn = primary_button_style(&theme, status);
            let cr = min_contrast_over_background(btn.text_color, btn.background.unwrap(), canvas);
            assert!(
                cr >= 4.5,
                "primary_button_style ({status:?}) contrast {cr:.2} < 4.5"
            );
        }

        // Secondary & chip & year & guard buttons (evaluated over brightest card_top backdrop too)
        for status in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
            button::Status::Disabled,
        ] {
            for (name, btn, min_ratio) in [
                ("secondary", secondary_button_style(&theme, status), if status == button::Status::Disabled { 3.0 } else { 4.5 }),
                ("chip_open", chip_button_style(true)(&theme, status), 4.5),
                ("chip_closed", chip_button_style(false)(&theme, status), if status == button::Status::Disabled { 3.0 } else { 4.5 }),
                ("segmented_selected", segmented_button_style(true)(&theme, status), 4.5),
                ("year_active", year_button_style(true)(&theme, status), 4.5),
                ("year_inactive", year_button_style(false)(&theme, status), 3.0),
                ("guard", guard_button_style(&theme, status), 4.5),
            ] {
                let cr = min_contrast_over_background(btn.text_color, btn.background.unwrap(), card_top);
                assert!(
                    cr >= min_ratio,
                    "{name} ({status:?}) contrast {cr:.2} < {min_ratio}"
                );
            }
        }

        // Tinted banners & pills over brightest card_top stop (>= 4.5:1 AA small text)
        for (label, accent) in [
            ("blue", colors::ACCENT_BLUE),
            ("green", colors::ACCENT_GREEN),
            ("warning", colors::WARNING),
            ("danger", colors::DANGER),
            ("muted", colors::TEXT_MUTED),
        ] {
            let fg = readable_accent_text(accent);
            let b = banner_style(accent)(&theme);
            let b_cr = min_contrast_over_background(fg, b.background.unwrap(), card_top);
            assert!(b_cr >= 4.5, "banner({label}) contrast {b_cr:.2} < 4.5");

            let p = pill_style(accent)(&theme);
            let p_cr = min_contrast_over_background(fg, p.background.unwrap(), card_top);
            assert!(p_cr >= 4.5, "pill({label}) contrast {p_cr:.2} < 4.5");
        }
    }

    #[test]
    fn glass_gradients_use_opaque_two_stop_fast_path() {
        let theme = Theme::Dark;
        for (name, bg) in [
            ("card_style", card_style(&theme).background.expect("bg")),
            ("sub_card_style", sub_card_style(&theme).background.expect("bg")),
            (
                "elevated_panel_style",
                elevated_panel_style(&theme).background.expect("bg"),
            ),
            (
                "header_bar_style",
                header_bar_style(&theme).background.expect("bg"),
            ),
            ("modal_card_style", modal_card_style(&theme).background.expect("bg")),
            (
                "drawer_panel_style(1.0)",
                drawer_panel_style(1.0)(&theme).background.expect("bg"),
            ),
            ("toast_card_style", toast_card_style(&theme).background.expect("bg")),
            ("boot_pill_style", boot_pill_style(&theme).background.expect("bg")),
            (
                "primary_button_style(Active)",
                primary_button_style(&theme, button::Status::Active)
                    .background
                    .expect("bg"),
            ),
            (
                "secondary_button_style(Active)",
                secondary_button_style(&theme, button::Status::Active)
                    .background
                    .expect("bg"),
            ),
            (
                "pick_list_menu_style",
                pick_list_menu_style(&theme).background,
            ),
            (
                "banner_style(ACCENT_BLUE)",
                banner_style(colors::ACCENT_BLUE)(&theme)
                    .background
                    .expect("bg"),
            ),
            (
                "pill_style(ACCENT_GREEN)",
                pill_style(colors::ACCENT_GREEN)(&theme)
                    .background
                    .expect("bg"),
            ),
            (
                "success_card_style",
                success_card_style(&theme).background.expect("bg"),
            ),
        ] {
            let Background::Gradient(Gradient::Linear(linear)) = bg else {
                panic!("{name}: expected linear gradient background");
            };
            let stops: Vec<_> = linear.stops.into_iter().flatten().collect();
            assert_eq!(
                stops.len(),
                2,
                "{name}: expected 2-stop gradient for EvenlySpaced2StopGradient fast-path, got {}",
                stops.len()
            );
            assert_eq!(stops[0].offset, 0.0, "{name}: first stop offset must be 0.0");
            assert_eq!(stops[1].offset, 1.0, "{name}: second stop offset must be 1.0");
            assert_eq!(stops[0].color.a, 1.0, "{name}: first stop must be opaque");
            assert_eq!(stops[1].color.a, 1.0, "{name}: second stop must be opaque");
        }
    }
}
