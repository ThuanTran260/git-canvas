use iced::gradient::Linear;
use iced::overlay::menu;
use iced::widget::canvas;
use iced::widget::{
    button, column, container, pick_list, scrollable, space, text_editor, text_input, Stack,
};
use iced::{
    Background, Border, Color, Element, Gradient, Length, Padding, Point, Radians, Rectangle,
    Shadow, Size, Theme,
};

use crate::theme::{inset_rect_for_stroke, radii, role, tokens};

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

/// Mid colour of a column panel over the backdrop base: what nested surfaces sit on.
fn panel_mid() -> Color {
    composite_over(
        blend_color(role::GLASS_FILL_TOP, role::GLASS_FILL_BOTTOM, 0.5),
        role::BACKDROP_BASE,
    )
}

/// A recessed well inside a panel.
fn inset_mid() -> Color {
    composite_over(role::INSET_FILL, panel_mid())
}

/// Opaque two-stop fill for a surface nested in a panel.
fn over_panel(top: Color, bottom: Color) -> Background {
    vertical_opaque_gradient_over(panel_mid(), &[(0.0, top), (1.0, bottom)])
}

/// Opaque two-stop fill matching a panel that sits directly on the backdrop.
fn over_backdrop() -> Background {
    vertical_opaque_gradient_over(
        role::BACKDROP_BASE,
        &[
            (0.0, role::GLASS_FILL_TOP),
            (1.0, role::GLASS_FILL_BOTTOM),
        ],
    )
}

/// Single-colour fill, kept as a gradient so tiny-skia uses one code path.
fn solid(color: Color) -> Background {
    vertical_gradient_bg(&[(0.0, color), (1.0, color)])
}

fn edge(color: Color, radius: f32) -> Border {
    Border {
        color,
        width: 1.0,
        radius: radius.into(),
    }
}

fn surface(background: Background, border: Border) -> container::Style {
    container::Style {
        background: Some(background),
        text_color: Some(role::LABEL),
        border,
        snap: true,
        shadow: Shadow::default(),
    }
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
    const MIN_ACCENT_LUMINANCE: f32 = 0.38;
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

/// Accent blue for small text: `role::PRIMARY` itself sits below 4.5:1 on glass.
pub fn accent_text() -> Color {
    readable_accent_text(role::PRIMARY)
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

/// Column panel: true-alpha glass over the window backdrop, depth from fill and edge.
pub fn column_panel_style(_theme: &Theme) -> container::Style {
    surface(
        vertical_gradient_bg(&[
            (0.0, role::GLASS_FILL_TOP),
            (1.0, role::GLASS_FILL_BOTTOM),
        ]),
        edge(role::GLASS_EDGE, radii::PANEL),
    )
}

/// A column panel: [`column_panel_style`] plus a 1 px inner top highlight and a 1 px darker
/// bottom edge, which a container border cannot draw per side. Both lines stop short of the
/// rounded corners.
pub fn glass_panel<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    panel(content.into(), Length::Fill)
}

/// [`glass_panel`] as tall as its content, for a panel stacked above another.
pub fn glass_panel_fit<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    panel(content.into(), Length::Shrink)
}

fn panel<'a, M: 'a>(content: Element<'a, M>, height: Length) -> Element<'a, M> {
    fn line<'a, M: 'a>(color: Color) -> Element<'a, M> {
        container(space::Space::new().width(Length::Fill).height(1))
            .style(move |_| container::Style {
                background: Some(Background::Color(color)),
                snap: true,
                ..container::Style::default()
            })
            .into()
    }

    let body = container(content)
        .width(Length::Fill)
        .height(height)
        .clip(true)
        .style(column_panel_style);
    let rim = column![
        line(role::GLASS_HIGHLIGHT),
        space::Space::new().height(Length::Fill),
        line(role::GLASS_SHADE),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(Padding {
        // Just inside the 1 px border.
        top: 1.0,
        right: radii::PANEL,
        bottom: 0.0,
        left: radii::PANEL,
    });

    Stack::new()
        .width(Length::Fill)
        .height(height)
        .push(body)
        .push(rim)
        .into()
}

/// Inset list of rows inside a panel.
pub fn grouped_list_style(_theme: &Theme) -> container::Style {
    surface(solid(inset_mid()), edge(role::SEPARATOR, radii::GROUP))
}

/// Track behind a segmented control.
pub fn segmented_track_style(_theme: &Theme) -> container::Style {
    surface(solid(inset_mid()), edge(role::SEPARATOR, radii::CONTROL))
}

/// The elevation shared by everything that floats over the columns.
fn floating_shadow() -> Shadow {
    Shadow {
        color: role::SHADOW,
        offset: iced::Vector::new(0.0, 8.0),
        blur_radius: 16.0,
    }
}

/// Floating overlay glass (drawer, modal): opaque, brighter rim, soft shadow.
pub fn floating_panel_style(_theme: &Theme) -> container::Style {
    container::Style {
        shadow: floating_shadow(),
        ..surface(over_backdrop(), edge(role::GLASS_HIGHLIGHT, radii::PANEL))
    }
}

/// Opaque glass card standing directly on the backdrop.
pub fn card_style(_theme: &Theme) -> container::Style {
    surface(over_backdrop(), edge(role::GLASS_EDGE, radii::PANEL))
}

/// Recessed sub-card for card-in-card hierarchy.
pub fn sub_card_style(_theme: &Theme) -> container::Style {
    surface(
        over_panel(role::INSET_FILL, role::INSET_FILL.scale_alpha(0.8)),
        edge(role::SEPARATOR, radii::CONTROL),
    )
}

/// Shallow tray/well (`swatch_tray`, `count_box`, `mode_tabs`, `keycap`).
pub fn elevated_panel_style(_theme: &Theme) -> container::Style {
    surface(
        over_panel(
            role::INSET_FILL.scale_alpha(0.3),
            role::INSET_FILL.scale_alpha(0.6),
        ),
        edge(role::GLASS_EDGE, radii::CONTROL),
    )
}

/// Table header bar surface.
pub fn header_bar_style(_theme: &Theme) -> container::Style {
    surface(over_backdrop(), Border::default())
}

/// Translucent glass hairline divider.
pub fn hairline_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(role::SEPARATOR)),
        ..container::Style::default()
    }
}

/// Floating modal pane (`AutoFillModal`).
pub fn modal_card_style(theme: &Theme) -> container::Style {
    floating_panel_style(theme)
}

/// Floating slide-over drawer (`guide_zone.rs`); rim and shadow follow the slide.
pub fn drawer_panel_style(progress: f32) -> impl Fn(&Theme) -> container::Style {
    let p = progress.clamp(0.0, 1.0);
    move |theme| {
        let base = floating_panel_style(theme);
        container::Style {
            border: edge(base.border.color.scale_alpha(p), 0.0),
            shadow: Shadow {
                color: base.shadow.color.scale_alpha(p),
                ..base.shadow
            },
            ..base
        }
    }
}

/// Scrollbar of every scrollable: no rail, a neutral white thumb that brightens on
/// hover and drag. iced's default derives both from the navy backdrop and paints a
/// saturated blue bar that competes with the accent.
pub fn scrollable_style(_theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let (vertical, horizontal) = match status {
        scrollable::Status::Active { .. } => (tokens::SCROLLER_ALPHA, tokens::SCROLLER_ALPHA),
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered,
            is_horizontal_scrollbar_hovered,
            ..
        } => (
            if is_vertical_scrollbar_hovered {
                tokens::SCROLLER_HOVER_ALPHA
            } else {
                tokens::SCROLLER_ALPHA
            },
            if is_horizontal_scrollbar_hovered {
                tokens::SCROLLER_HOVER_ALPHA
            } else {
                tokens::SCROLLER_ALPHA
            },
        ),
        scrollable::Status::Dragged {
            is_vertical_scrollbar_dragged,
            is_horizontal_scrollbar_dragged,
            ..
        } => (
            if is_vertical_scrollbar_dragged {
                tokens::SCROLLER_DRAG_ALPHA
            } else {
                tokens::SCROLLER_ALPHA
            },
            if is_horizontal_scrollbar_dragged {
                tokens::SCROLLER_DRAG_ALPHA
            } else {
                tokens::SCROLLER_ALPHA
            },
        ),
    };
    let rail = |alpha: f32| scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: solid(Color::WHITE.scale_alpha(alpha)),
            border: Border {
                radius: radii::PILL.into(),
                ..Border::default()
            },
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail(vertical),
        horizontal_rail: rail(horizontal),
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: solid(role::SURFACE_SOLID),
            border: edge(role::GLASS_HIGHLIGHT, radii::PILL),
            shadow: Shadow::default(),
            icon: role::LABEL,
        },
    }
}

/// Floating toast card (`toast.rs`).
pub fn toast_card_style(theme: &Theme) -> container::Style {
    container::Style {
        shadow: floating_shadow(),
        ..tooltip_style(theme)
    }
}

/// Tooltip bubble (`sidebar.rs` rail): the toast surface without the elevation.
pub fn tooltip_style(_theme: &Theme) -> container::Style {
    surface(over_backdrop(), edge(role::GLASS_HIGHLIGHT, radii::GROUP))
}

/// Floating boot/loading pill (`loading.rs`).
pub fn boot_pill_style(_theme: &Theme) -> container::Style {
    container::Style {
        shadow: floating_shadow(),
        ..surface(over_backdrop(), edge(role::GLASS_HIGHLIGHT, radii::PILL))
    }
}

fn button_surface(background: Background, text_color: Color, border: Border) -> button::Style {
    button::Style {
        background: Some(background),
        text_color,
        border,
        snap: true,
        shadow: Shadow::default(),
    }
}

/// Borderless control shape for solid fills.
fn control_shape() -> Border {
    Border {
        radius: radii::CONTROL.into(),
        ..Border::default()
    }
}

/// Solid accent fill shared by the primary button and the selected segment.
fn accent_button(status: button::Status) -> button::Style {
    // Hover and press go darker: the white label must not lose contrast.
    let fill = match status {
        button::Status::Active | button::Status::Disabled => role::PRIMARY,
        button::Status::Hovered => role::PRIMARY_FILL_HOVER,
        button::Status::Pressed => role::PRIMARY_FILL_PRESSED,
    };
    button_surface(solid(fill), readable_accent_text(Color::WHITE), control_shape())
}

/// Primary button: solid accent, no glow.
pub fn primary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Disabled => button_surface(
            over_panel(role::SEPARATOR, role::SEPARATOR),
            role::SECONDARY_LABEL,
            control_shape(),
        ),
        _ => accent_button(status),
    }
}

/// Primary button while its own fetch runs: it keeps the resting accent, so it does not grey out.
pub fn primary_button_busy_style(_theme: &Theme, _status: button::Status) -> button::Style {
    accent_button(button::Status::Active)
}

/// Neutral glass secondary button.
pub fn secondary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let (background, text_color, rim) = match status {
        button::Status::Active => (
            over_panel(role::SEPARATOR, role::SEPARATOR.scale_alpha(0.5)),
            role::LABEL,
            role::GLASS_EDGE,
        ),
        button::Status::Hovered => (
            over_panel(role::GLASS_EDGE, role::SEPARATOR),
            role::LABEL,
            role::GLASS_HIGHLIGHT,
        ),
        button::Status::Pressed => (
            over_panel(role::SEPARATOR.scale_alpha(0.25), role::SEPARATOR),
            role::LABEL,
            role::GLASS_HIGHLIGHT,
        ),
        button::Status::Disabled => (
            over_panel(
                role::SEPARATOR.scale_alpha(0.25),
                role::SEPARATOR.scale_alpha(0.25),
            ),
            role::SECONDARY_LABEL,
            role::SEPARATOR,
        ),
    };
    button_surface(background, text_color, edge(rim, radii::CONTROL))
}

/// Row of the sidebar source list and button of the icon rail; the selected one is tinted blue.
pub fn source_row_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let tint = match (selected, status) {
            (true, _) => Some(role::PRIMARY.scale_alpha(0.28)),
            (false, button::Status::Hovered) => Some(role::SEPARATOR),
            (false, button::Status::Pressed) => Some(role::GLASS_EDGE),
            (false, button::Status::Active | button::Status::Disabled) => None,
        };
        button::Style {
            background: tint.map(|tint| over_panel(tint, tint)),
            text_color: role::LABEL,
            border: control_shape(),
            snap: true,
            shadow: Shadow::default(),
        }
    }
}

/// Target repo card at the foot of the sidebar; rimmed blue while its drawer is open.
pub fn repo_card_style(open: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (background, rim) = if open {
            let tint = role::PRIMARY.scale_alpha(0.22);
            (over_panel(tint, tint), role::PRIMARY)
        } else if hovered {
            (
                over_panel(role::SEPARATOR, role::SEPARATOR),
                role::GLASS_HIGHLIGHT,
            )
        } else {
            (solid(inset_mid()), role::SEPARATOR)
        };
        button_surface(background, role::LABEL, edge(rim, radii::GROUP))
    }
}

/// Segmented control button: the selected segment carries the accent.
pub fn segmented_button_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| match (selected, status) {
        (true, button::Status::Disabled) => accent_button(button::Status::Active),
        (true, _) => accent_button(status),
        (false, _) => secondary_button_style(theme, status),
    }
}

/// Warning guard CTA button.
pub fn guard_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let base_border = edge(
        role::WARNING.scale_alpha(tokens::PILL_BORDER_ALPHA),
        radii::CONTROL,
    );
    let tinted = |top: f32, bottom: f32| {
        over_panel(
            role::WARNING.scale_alpha(top),
            role::WARNING.scale_alpha(bottom),
        )
    };
    match status {
        button::Status::Active => {
            button_surface(tinted(0.16, 0.10), role::WARNING, base_border)
        }
        button::Status::Hovered => button_surface(
            tinted(0.20, 0.13),
            role::WARNING,
            Border {
                color: role::WARNING,
                ..base_border
            },
        ),
        button::Status::Pressed => {
            button_surface(tinted(0.10, 0.18), role::WARNING, base_border)
        }
        button::Status::Disabled => button_surface(
            solid(inset_mid()),
            role::WARNING.scale_alpha(0.80),
            base_border,
        ),
    }
}

/// Accent tint over a recessed well, so accent text on it stays readable.
fn tinted_well(accent: Color, top: f32, bottom: f32) -> Background {
    vertical_opaque_gradient_over(
        inset_mid(),
        &[
            (0.0, accent.scale_alpha(top)),
            (1.0, accent.scale_alpha(bottom)),
        ],
    )
}

/// Tinted banner container.
pub fn banner_style(accent: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(tinted_well(accent, 0.14, 0.06)),
        border: edge(
            accent.scale_alpha(tokens::BANNER_BORDER_ALPHA),
            radii::CONTROL,
        ),
        snap: true,
        shadow: Shadow::default(),
        ..container::Style::default()
    }
}

/// Tinted status pill.
pub fn pill_style(accent: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(tinted_well(accent, 0.16, 0.08)),
        border: edge(accent.scale_alpha(tokens::PILL_BORDER_ALPHA), radii::PILL),
        snap: true,
        shadow: Shadow::default(),
        ..container::Style::default()
    }
}

/// Custom-bordered pill (header auth pills, repo pills).
pub fn tinted_pill_style(
    bg_accent: Color,
    border_color: Color,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(over_panel(
            blend_color(bg_accent, Color::WHITE, 0.06),
            blend_color(bg_accent, Color::BLACK, 0.08),
        )),
        border: edge(border_color, radii::PILL),
        snap: true,
        shadow: Shadow::default(),
        ..container::Style::default()
    }
}

/// Green-tinted success card (`step_push.rs`, `step_commits.rs`).
pub fn success_card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(tinted_well(role::SUCCESS, 0.14, 0.07)),
        border: edge(
            role::SUCCESS.scale_alpha(tokens::BANNER_BORDER_ALPHA),
            radii::GROUP,
        ),
        snap: true,
        shadow: Shadow::default(),
        ..container::Style::default()
    }
}

fn field_border(focused: bool, hovered: bool, disabled: bool) -> Border {
    let color = if focused {
        role::PRIMARY
    } else if hovered {
        role::GLASS_HIGHLIGHT
    } else if disabled {
        role::SEPARATOR
    } else {
        role::GLASS_EDGE
    };
    edge(color, radii::CONTROL)
}

fn field_background(disabled: bool) -> Background {
    if disabled {
        solid(panel_mid())
    } else {
        solid(inset_mid())
    }
}

/// Recessed text input.
pub fn input_style(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let disabled = matches!(status, text_input::Status::Disabled);
    text_input::Style {
        background: field_background(disabled),
        border: field_border(
            matches!(status, text_input::Status::Focused { .. }),
            matches!(status, text_input::Status::Hovered),
            disabled,
        ),
        icon: role::SECONDARY_LABEL,
        placeholder: role::TERTIARY_LABEL,
        value: if disabled {
            role::SECONDARY_LABEL
        } else {
            role::LABEL
        },
        selection: role::PRIMARY.scale_alpha(0.35),
    }
}

/// Recessed text editor.
pub fn text_editor_style(_theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let disabled = matches!(status, text_editor::Status::Disabled);
    text_editor::Style {
        background: field_background(disabled),
        border: field_border(
            matches!(status, text_editor::Status::Focused { .. }),
            matches!(status, text_editor::Status::Hovered),
            disabled,
        ),
        placeholder: role::TERTIARY_LABEL,
        value: if disabled {
            role::SECONDARY_LABEL
        } else {
            role::LABEL
        },
        selection: role::PRIMARY.scale_alpha(0.35),
    }
}

/// Pick-list trigger.
pub fn pick_list_style(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let opened = matches!(status, pick_list::Status::Opened { .. });
    let hovered = matches!(status, pick_list::Status::Hovered);
    pick_list::Style {
        text_color: role::LABEL,
        placeholder_color: role::SECONDARY_LABEL,
        handle_color: role::SECONDARY_LABEL,
        background: if opened || hovered {
            over_panel(role::GLASS_EDGE, role::SEPARATOR)
        } else {
            over_panel(role::SEPARATOR, role::SEPARATOR.scale_alpha(0.5))
        },
        border: field_border(opened, hovered, false),
    }
}

/// Floating pick-list dropdown menu.
pub fn pick_list_menu_style(_theme: &Theme) -> menu::Style {
    menu::Style {
        background: over_backdrop(),
        border: edge(role::GLASS_HIGHLIGHT, radii::CONTROL),
        text_color: role::LABEL,
        selected_text_color: role::LABEL,
        selected_background: Background::Color(role::PRIMARY.scale_alpha(0.35)),
        shadow: floating_shadow(),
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
    use crate::theme::role;

    fn status_active() -> scrollable::Status {
        scrollable::Status::Active {
            is_horizontal_scrollbar_disabled: false,
            is_vertical_scrollbar_disabled: false,
        }
    }

    fn status_hovered(vertical: bool) -> scrollable::Status {
        scrollable::Status::Hovered {
            is_horizontal_scrollbar_hovered: false,
            is_vertical_scrollbar_hovered: vertical,
            is_horizontal_scrollbar_disabled: false,
            is_vertical_scrollbar_disabled: false,
        }
    }

    fn status_dragged() -> scrollable::Status {
        scrollable::Status::Dragged {
            is_horizontal_scrollbar_dragged: false,
            is_vertical_scrollbar_dragged: true,
            is_horizontal_scrollbar_disabled: false,
            is_vertical_scrollbar_disabled: false,
        }
    }

    /// The colour of a flat fill, however `solid` encodes it.
    fn flat_color(background: Background) -> Color {
        match background {
            Background::Color(color) => color,
            Background::Gradient(Gradient::Linear(linear)) => {
                let stops: Vec<_> = linear.stops.iter().flatten().collect();
                assert!(stops.windows(2).all(|pair| pair[0].color == pair[1].color));
                stops[0].color
            }
        }
    }

    fn thumb(style: &scrollable::Style) -> Color {
        flat_color(style.vertical_rail.scroller.background)
    }

    #[test]
    fn scrollbar_is_a_neutral_white_thumb_without_a_rail() {
        let theme = crate::theme::dark_theme();
        for status in [
            status_active(),
            status_hovered(true),
            status_hovered(false),
            status_dragged(),
        ] {
            let style = scrollable_style(&theme, status);
            for rail in [style.vertical_rail, style.horizontal_rail] {
                assert_eq!(rail.background, None, "{status:?}: no rail");
                let color = flat_color(rail.scroller.background);
                assert_eq!((color.r, color.g, color.b), (1.0, 1.0, 1.0), "{status:?}: not white");
            }
        }
        let rest = thumb(&scrollable_style(&theme, status_active())).a;
        assert!((rest - 0.2).abs() < 0.01, "resting thumb alpha {rest}");
    }

    #[test]
    fn scrollbar_thumb_brightens_on_hover_and_drag_but_never_dims() {
        let theme = crate::theme::dark_theme();
        let rest = thumb(&scrollable_style(&theme, status_active())).a;
        let hover = thumb(&scrollable_style(&theme, status_hovered(true))).a;
        let drag = thumb(&scrollable_style(&theme, status_dragged())).a;
        assert!(rest < hover && hover < drag, "{rest} {hover} {drag}");
        // Pointing at the panel, not at the bar, leaves the thumb as it is.
        assert_eq!(thumb(&scrollable_style(&theme, status_hovered(false))).a, rest);
    }

    #[test]
    fn scrollbar_thumb_stays_visible_over_a_panel() {
        let theme = crate::theme::dark_theme();
        let panel = composite_over(role::GLASS_FILL_TOP, role::BACKDROP_BASE);
        let thumb_color = thumb(&scrollable_style(&theme, status_active()));
        let ratio = contrast_ratio(thumb_color, panel);
        assert!(ratio >= 1.5, "thumb is lost on the panel: {ratio:.2}");
    }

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
    fn glass_panel_draws_a_top_highlight_and_bottom_shade_inside_the_corners() {
        use iced_runtime::core::layout::Limits;
        use iced_runtime::core::renderer::Headless as _;
        use iced_runtime::core::widget::Tree;
        use iced_runtime::user_interface::{Cache, UserInterface};

        const W: u32 = 100;
        const H: u32 = 60;
        let size = Size::new(W as f32, H as f32);
        let panel = || glass_panel::<()>(space::Space::new());
        let mut renderer: iced::Renderer =
            iced_tiny_skia::Renderer::new(crate::theme::UI_FONT, iced::Pixels(13.0));

        let mut element = panel();
        let mut tree = Tree::new(element.as_widget());
        let node = element.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &Limits::new(Size::ZERO, size),
        );
        // [body, rim] and, in the rim, [top line, gap, bottom line].
        let rim = node.children()[1].children();
        let line = |y| {
            Rectangle::new(
                Point::new(radii::PANEL, y),
                Size::new(size.width - 2.0 * radii::PANEL, 1.0),
            )
        };
        assert_eq!(rim[0].bounds(), line(1.0));
        assert_eq!(rim[2].bounds(), line(size.height - 1.0));

        let mut ui = UserInterface::build(panel(), size, Cache::new(), &mut renderer);
        ui.draw(
            &mut renderer,
            &crate::theme::dark_theme(),
            &iced_runtime::core::renderer::Style {
                text_color: role::LABEL,
            },
            iced::mouse::Cursor::Unavailable,
        );
        let rgba = renderer.screenshot(iced::Size::new(W, H), 1.0, role::BACKDROP_BASE);
        let brightness = |x: u32, y: u32| {
            let i = ((y * W + x) * 4) as usize;
            rgba[i..i + 3].iter().map(|&c| u32::from(c)).sum::<u32>()
        };
        let middle = W / 2;
        assert!(
            brightness(middle, 1) > brightness(middle, 3) + 60,
            "no highlight under the top edge"
        );
        // The side border is the bare `GLASS_EDGE`; the bottom row is that, shaded.
        assert!(
            brightness(middle, H - 1) + 20 < brightness(0, H / 2),
            "bottom edge is not darker than the side edge"
        );
    }

    #[test]
    fn column_panel_is_translucent_and_shadowless() {
        let s = column_panel_style(&Theme::Dark);
        assert_eq!(s.shadow, Shadow::default());
        assert_eq!(s.border.radius, radii::PANEL.into());
        assert_eq!(s.border.width, 1.0);
        assert_eq!(s.border.color, role::GLASS_EDGE);
        let Some(Background::Gradient(Gradient::Linear(linear))) = s.background else {
            panic!("column panel: expected linear gradient background");
        };
        let stops: Vec<_> = linear.stops.into_iter().flatten().map(|s| s.color).collect();
        assert_eq!(stops, [role::GLASS_FILL_TOP, role::GLASS_FILL_BOTTOM]);
    }

    #[test]
    fn floating_shadow_stays_in_budget() {
        let theme = Theme::Dark;
        let floating = floating_panel_style(&theme);
        assert_eq!(floating.shadow.blur_radius, 16.0);
        assert!(floating.shadow.color.a > 0.0);
        assert_eq!(modal_card_style(&theme), floating);
        assert_eq!(drawer_panel_style(1.0)(&theme).shadow, floating.shadow);
        assert_eq!(drawer_panel_style(0.0)(&theme).shadow.color.a, 0.0);
    }

    #[test]
    fn nested_list_and_track_use_group_and_control_radii() {
        let theme = Theme::Dark;
        let list = grouped_list_style(&theme);
        let track = segmented_track_style(&theme);
        assert_eq!(list.border.radius, radii::GROUP.into());
        assert_eq!(track.border.radius, radii::CONTROL.into());
        assert_eq!(list.shadow, Shadow::default());
        assert_eq!(track.shadow, Shadow::default());
    }

    #[test]
    fn primary_button_and_selected_segment_are_solid_primary() {
        let theme = Theme::Dark;
        let solid = |c: Color| Some(vertical_gradient_bg(&[(0.0, c), (1.0, c)]));
        for (status, fill) in [
            (button::Status::Active, role::PRIMARY),
            (button::Status::Hovered, role::PRIMARY_FILL_HOVER),
            (button::Status::Pressed, role::PRIMARY_FILL_PRESSED),
        ] {
            for btn in [
                primary_button_style(&theme, status),
                segmented_button_style(true)(&theme, status),
            ] {
                assert_eq!(btn.background, solid(fill), "{status:?}");
                assert_eq!(btn.shadow, Shadow::default());
                assert_eq!(btn.border.width, 0.0);
            }
        }
    }

    #[test]
    fn pressed_primary_differs_from_hover_and_keeps_aa() {
        let theme = Theme::Dark;
        let hovered = primary_button_style(&theme, button::Status::Hovered);
        let pressed = primary_button_style(&theme, button::Status::Pressed);
        assert_ne!(pressed.background, hovered.background);
        let ratio = min_contrast_over_background(
            pressed.text_color,
            pressed.background.expect("fill"),
            role::BACKDROP_BASE,
        );
        assert!(ratio >= 4.5, "pressed label contrast {ratio:.2} < 4.5");
    }

    #[test]
    fn busy_primary_looks_active() {
        let theme = Theme::Dark;
        let active = primary_button_style(&theme, button::Status::Active);
        for status in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
            button::Status::Disabled,
        ] {
            assert_eq!(primary_button_busy_style(&theme, status), active, "{status:?}");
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
            ("banner_style", banner_style(role::PRIMARY)(&theme)),
            ("pill_style", pill_style(role::SUCCESS)(&theme)),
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
                ("source_row_selected", source_row_style(true)(&theme, status)),
                ("repo_card_open", repo_card_style(true)(&theme, status)),
                ("repo_card_closed", repo_card_style(false)(&theme, status)),
                ("segmented_selected", segmented_button_style(true)(&theme, status)),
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
            assert!(
                style.shadow.blur_radius <= 16.0,
                "{name}: shadow blur over budget"
            );
            assert_safe_border_radius(style.border, name);
            assert!(
                matches!(style.background, Some(Background::Gradient(_))),
                "{name}: expected Liquid Glass Linear gradient background"
            );
        }

        let menu_style = pick_list_menu_style(&theme);
        assert_safe_border_radius(menu_style.border, "pick_list_menu_style");
    }

    #[test]
    fn toast_boot_pill_and_menu_share_the_floating_elevation() {
        let theme = Theme::Dark;
        let floating = floating_panel_style(&theme).shadow;
        assert_eq!(toast_card_style(&theme).shadow, floating);
        assert_eq!(boot_pill_style(&theme).shadow, floating);
        assert_eq!(pick_list_menu_style(&theme).shadow, floating);
        // A tooltip is not one of the elevated overlays.
        assert_zero_shadow(tooltip_style(&theme).shadow, "tooltip_style");
    }

    #[test]
    fn accent_text_meets_aa_on_the_surfaces_that_carry_it() {
        let theme = Theme::Dark;
        let canvas = role::BACKDROP_BASE;
        let card = card_style(&theme).background.expect("bg");
        // The next-tip banner sits on a card: measure it over the card's lighter stop.
        let Background::Gradient(Gradient::Linear(linear)) = card else {
            panic!("card: expected linear gradient background");
        };
        let card_top = linear.stops.into_iter().flatten().next().expect("stop").color;
        for (name, style, backdrop) in [
            ("guide stepper card", card_style(&theme), canvas),
            ("autofill sub card", sub_card_style(&theme), canvas),
            ("next tip banner", banner_style(role::PRIMARY)(&theme), card_top),
        ] {
            let bg = style.background.expect("bg");
            let cr = min_contrast_over_background(accent_text(), bg, backdrop);
            assert!(cr >= 4.5, "{name}: accent text contrast {cr:.2} < 4.5");
        }
    }

    /// Small destructive text (`Xóa draft`, `Giữ để Undo`, a config error) is set in
    /// the readable tint, not in `role::DANGER` itself.
    #[test]
    fn danger_text_meets_aa_on_the_inspector_panel_and_sub_card() {
        let theme = Theme::Dark;
        let canvas = role::BACKDROP_BASE;
        let text = readable_accent_text(role::DANGER);
        assert_ne!(text, role::DANGER, "the raw danger red is below AA as small text");

        let panel = column_panel_style(&theme).background.expect("bg");
        for (name, background) in [
            ("inspector panel", panel),
            ("sub card", sub_card_style(&theme).background.expect("bg")),
        ] {
            let ratio = min_contrast_over_background(text, background, canvas);
            assert!(ratio >= 4.5, "{name}: danger text contrast {ratio:.2} < 4.5");
        }

        // A hovered ghost danger button tints the panel with the danger wash. The panel
        // fades from its top stop to its bottom one; the title and help text fill the
        // first tenth, so no control sits at the very top edge.
        let Background::Gradient(Gradient::Linear(linear)) = panel else {
            panic!("panel: expected linear gradient background");
        };
        let [Some(top), Some(bottom), ..] = linear.stops else {
            panic!("panel: expected a two-stop gradient");
        };
        for t in [0.1, 0.5, 1.0] {
            let fill = blend_color(top.color, bottom.color, t);
            let hovered = composite_over(role::DANGER.scale_alpha(0.10), composite_over(fill, canvas));
            let ratio = contrast_ratio(text, hovered);
            assert!(ratio >= 4.5, "hovered danger button at {t}: contrast {ratio:.2} < 4.5");
        }
    }

    /// White on solid `role::PRIMARY` matches the owner-approved preview and macOS but
    /// sits below AA (3.65:1). Ruling on Task 3 (2026-12-17): lower the floor for the
    /// primary button and the selected segment only; every other surface keeps 4.5:1.
    /// Final review ruling: hover and press fill darker, so the floor is the same in
    /// every state and the label never loses contrast as the pointer arrives.
    const ACCENT_FILL_FLOOR: f32 = 3.6;

    fn accent_fill_floor(_status: button::Status) -> f32 {
        ACCENT_FILL_FLOOR
    }

    #[test]
    fn white_label_never_loses_contrast_when_a_filled_control_is_hovered() {
        let theme = Theme::Dark;
        let white = readable_accent_text(Color::WHITE);
        let ratio = |fill: Color| contrast_ratio(white, fill);
        let rest = ratio(role::PRIMARY);
        assert!(rest >= ACCENT_FILL_FLOOR, "resting white on primary {rest:.2}");
        for status in [button::Status::Hovered, button::Status::Pressed] {
            for (name, style) in [
                ("primary_button_style", primary_button_style(&theme, status)),
                ("segmented_selected", segmented_button_style(true)(&theme, status)),
            ] {
                let fill = flat_color(style.background.expect("fill"));
                assert!(
                    luminance_of(fill) < luminance_of(role::PRIMARY),
                    "{name} ({status:?}) is lighter than rest"
                );
                assert!(
                    ratio(fill) >= rest,
                    "{name} ({status:?}): {:.2} < resting {rest:.2}",
                    ratio(fill)
                );
            }
        }
    }

    fn luminance_of(color: Color) -> f32 {
        relative_luminance(color)
    }

    #[test]
    fn liquid_glass_surfaces_meet_wcag_aa_contrast() {
        let theme = Theme::Dark;
        let canvas = role::BACKDROP_BASE;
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
            let primary_cr = min_contrast_over_background(role::LABEL, bg, canvas);
            let muted_cr = min_contrast_over_background(role::SECONDARY_LABEL, bg, canvas);
            assert!(
                primary_cr >= 4.5,
                "{name}: TEXT_PRIMARY contrast {primary_cr:.2} < 4.5"
            );
            assert!(
                muted_cr >= 4.5,
                "{name}: TEXT_MUTED contrast {muted_cr:.2} < 4.5"
            );
        }

        // Primary CTA white text across Active/Hovered/Pressed
        for status in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
        ] {
            let btn = primary_button_style(&theme, status);
            let cr = min_contrast_over_background(btn.text_color, btn.background.unwrap(), canvas);
            let floor = accent_fill_floor(status);
            assert!(
                cr >= floor,
                "primary_button_style ({status:?}) contrast {cr:.2} < {floor}"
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
                ("source_row_selected", source_row_style(true)(&theme, status), 4.5),
                ("repo_card_open", repo_card_style(true)(&theme, status), 4.5),
                ("repo_card_closed", repo_card_style(false)(&theme, status), 4.5),
                ("segmented_selected", segmented_button_style(true)(&theme, status), accent_fill_floor(status)),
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
            ("blue", role::PRIMARY),
            ("green", role::SUCCESS),
            ("warning", role::WARNING),
            ("danger", role::DANGER),
            ("muted", role::SECONDARY_LABEL),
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
                "grouped_list_style",
                grouped_list_style(&theme).background.expect("bg"),
            ),
            (
                "segmented_track_style",
                segmented_track_style(&theme).background.expect("bg"),
            ),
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
                banner_style(role::PRIMARY)(&theme)
                    .background
                    .expect("bg"),
            ),
            (
                "pill_style(ACCENT_GREEN)",
                pill_style(role::SUCCESS)(&theme)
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
