use iced::gradient::Linear;
use iced::overlay::menu;
use iced::widget::canvas;
use iced::widget::{
    button, container, pick_list, scrollable, text_editor, text_input,
};
use iced::{
    Background, Border, Color, Element, Gradient, Length, Point, Radians, Rectangle,
    Shadow, Size, Theme,
};

use crate::theme::{inset_rect_for_stroke, radii, role, tokens};
use crate::widgets::selection_bar::BarPaint;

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

/// Two-stop fill that lets the glass under it show through.
fn clear(top: Color, bottom: Color) -> Background {
    vertical_gradient_bg(&[(0.0, top), (1.0, bottom)])
}

/// Recessed well that lets the glass under it show through.
fn well() -> Background {
    solid(role::INSET_FILL)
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

/// Content of a glass panel. The glass itself belongs to the window scene
/// (`views::glass_scene`), which finds the panel by its layout bounds.
pub fn glass_panel<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    panel(content.into(), Length::Fill)
}

/// [`glass_panel`] as tall as its content, for a panel stacked above another.
pub fn glass_panel_fit<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    panel(content.into(), Length::Shrink)
}

fn panel<'a, M: 'a>(content: Element<'a, M>, height: Length) -> Element<'a, M> {
    container(content)
        .width(Length::Fill)
        .height(height)
        .clip(true)
        .into()
}

/// Inset list of rows inside a panel.
pub fn grouped_list_style(_theme: &Theme) -> container::Style {
    surface(well(), edge(role::SEPARATOR, radii::GROUP))
}

/// Track behind a segmented control.
pub fn segmented_track_style(_theme: &Theme) -> container::Style {
    surface(well(), edge(role::SEPARATOR, radii::CONTROL))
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
        clear(role::INSET_FILL, role::INSET_FILL.scale_alpha(0.8)),
        edge(role::SEPARATOR, radii::CONTROL),
    )
}

/// Shallow tray/well (`swatch_tray`, `count_box`, `mode_tabs`, `keycap`).
pub fn elevated_panel_style(_theme: &Theme) -> container::Style {
    surface(
        clear(
            role::INSET_FILL.scale_alpha(0.3),
            role::INSET_FILL.scale_alpha(0.6),
        ),
        edge(role::GLASS_EDGE, radii::CONTROL),
    )
}

/// Table header bar surface.
pub fn header_bar_style(_theme: &Theme) -> container::Style {
    surface(clear(role::SEPARATOR, role::SEPARATOR.scale_alpha(0.5)), Border::default())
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
            // Flat: a full-height gradient would be repainted on every frame of the slide.
            background: Some(solid(role::SURFACE_SOLID)),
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
        button::Status::Hovered | button::Status::Pressed => role::PRIMARY_FILL_HOVER,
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
            clear(role::SEPARATOR, role::SEPARATOR.scale_alpha(0.5)),
            role::LABEL,
            role::GLASS_EDGE,
        ),
        button::Status::Hovered => (
            clear(role::GLASS_EDGE, role::SEPARATOR),
            role::LABEL,
            role::GLASS_HIGHLIGHT,
        ),
        button::Status::Pressed => (
            clear(role::SEPARATOR.scale_alpha(0.25), role::SEPARATOR),
            role::LABEL,
            role::GLASS_HIGHLIGHT,
        ),
        button::Status::Disabled => (
            clear(
                role::SEPARATOR.scale_alpha(0.25),
                role::SEPARATOR.scale_alpha(0.25),
            ),
            role::SECONDARY_LABEL,
            role::SEPARATOR,
        ),
    };
    button_surface(background, text_color, edge(rim, radii::CONTROL))
}

/// Step numbers, trailing counters and unselected labels of sidebar rows. `SECONDARY_LABEL`
/// is 5.14:1 on the bare panel but only 3.99:1 on the blue bar, which slides under any row,
/// so these use the lighter `LABEL`.
pub const ROW_DETAIL_LABEL: Color = role::LABEL;

/// Row of the sidebar source list and button of the icon rail. The selected one has no fill
/// of its own, whatever the pointer does: the sliding bar under the list (`source_row_bar`)
/// is its blue tint. The others tint under the pointer with a see-through fill, so the bar
/// stays visible when it passes under a hovered row.
pub fn source_row_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let tint = match status {
            _ if selected => None,
            button::Status::Hovered => Some(role::SEPARATOR),
            button::Status::Pressed => Some(role::GLASS_EDGE),
            button::Status::Active | button::Status::Disabled => None,
        };
        button::Style {
            background: tint.map(solid),
            text_color: role::LABEL,
            border: control_shape(),
            snap: true,
            shadow: Shadow::default(),
        }
    }
}

/// The selection bar of the sidebar and the icon rail: the tinted blue the selected row had.
pub fn source_row_bar() -> BarPaint {
    let tint = role::PRIMARY.scale_alpha(0.28);
    BarPaint {
        background: over_panel(tint, tint),
        hover: over_panel(tint, tint),
        border: control_shape(),
    }
}

/// The selection bar of the segmented controls: the solid accent the selected segment had,
/// darker under the pointer so the white label never loses contrast.
pub fn segment_bar() -> BarPaint {
    BarPaint {
        background: solid(role::PRIMARY),
        hover: solid(role::PRIMARY_FILL_HOVER),
        border: control_shape(),
    }
}

/// The selection bar of the drawer tabs: the raised panel the selected tab had.
pub fn drawer_tab_bar() -> BarPaint {
    let raised = elevated_panel_style(&Theme::Dark);
    let background = raised.background.unwrap_or_else(|| solid(Color::TRANSPARENT));
    BarPaint {
        background,
        hover: background,
        border: raised.border,
    }
}

/// A segment in a list with a sliding bar (`segment_bar`). The bar is the selected fill, so a
/// segment has none; an unselected one shows only a rim under the pointer. Every label is
/// white, which keeps its contrast whether the bar rests under it or is passing by.
pub fn bar_segment_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let text_color = match status {
            // An inactive control is exempt from the contrast floor (WCAG 1.4.3).
            button::Status::Disabled if !selected => role::SECONDARY_LABEL,
            _ => Color::WHITE,
        };
        let border = match status {
            button::Status::Hovered | button::Status::Pressed if !selected => {
                edge(role::GLASS_HIGHLIGHT, radii::CONTROL)
            }
            _ => control_shape(),
        };
        button::Style {
            background: None,
            text_color,
            border,
            snap: true,
            shadow: Shadow::default(),
        }
    }
}

/// The year pick list as a segment of a list with a sliding bar: transparent, white label.
pub fn bar_pick_list_style(
    selected: bool,
) -> impl Fn(&Theme, pick_list::Status) -> pick_list::Style {
    move |_theme, status| {
        let lit = !selected
            && matches!(status, pick_list::Status::Hovered | pick_list::Status::Opened { .. });
        pick_list::Style {
            text_color: Color::WHITE,
            placeholder_color: Color::WHITE,
            handle_color: Color::WHITE,
            background: Background::Color(Color::TRANSPARENT),
            border: if lit {
                edge(role::GLASS_HIGHLIGHT, radii::CONTROL)
            } else {
                control_shape()
            },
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
#[cfg(test)]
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

/// `style` with its fill and border at `alpha`, for a surface that fades as one.
pub fn faded(style: container::Style, alpha: f32) -> container::Style {
    container::Style {
        background: style.background.map(|fill| fill.scale_alpha(alpha)),
        border: Border {
            color: style.border.color.scale_alpha(alpha),
            ..style.border
        },
        ..style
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
        solid(role::INSET_FILL.scale_alpha(0.5))
    } else {
        well()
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
            clear(role::GLASS_EDGE, role::SEPARATOR)
        } else {
            clear(role::SEPARATOR, role::SEPARATOR.scale_alpha(0.5))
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
    sheen: f32,
    bg_color: Color,
    border_color: Color,
    progress_fill: Option<(canvas::Path, Color)>,
) {
    let outer = canvas::Path::rounded_rectangle(Point::ORIGIN, bounds_size, radius.into());
    if bg_color.a > 0.0 {
        if sheen <= 0.0 {
            frame.fill(&outer, bg_color);
        } else {
            let top_sheen = blend_color(bg_color, Color::WHITE, 0.10 * sheen);
            let bottom_shade = blend_color(bg_color, Color::BLACK, 0.08 * sheen);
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
        if sheen <= 0.0 {
            frame.fill(&fill_path, fill_color);
        } else {
            let top_sheen = blend_color(fill_color, Color::WHITE, 0.14 * sheen);
            let progress_grad = canvas_vertical_gradient(
                bounds_size.height,
                &[
                    (0.0, top_sheen),
                    (0.28, fill_color),
                    (0.65, fill_color),
                    (1.0, blend_color(fill_color, Color::BLACK, 0.08 * sheen)),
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
            (button::Status::Pressed, role::PRIMARY_FILL_HOVER),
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


    /// Each place keeps the selected colour it had before the bar, and its corner radius.
    #[test]
    fn bars_keep_the_selected_colours_and_the_control_radius() {
        let tint = role::PRIMARY.scale_alpha(0.28);
        assert_eq!(source_row_bar().background, over_panel(tint, tint));
        assert_eq!(segment_bar().background, solid(role::PRIMARY));
        assert_eq!(segment_bar().hover, solid(role::PRIMARY_FILL_HOVER));
        let raised = elevated_panel_style(&Theme::Dark);
        assert_eq!(Some(drawer_tab_bar().background), raised.background);
        assert_eq!(drawer_tab_bar().border, raised.border);
        for bar in [source_row_bar(), segment_bar(), drawer_tab_bar()] {
            assert_eq!(bar.border.radius, radii::CONTROL.into());
        }
    }

    #[test]
    fn rows_and_segments_in_a_bar_list_have_no_selected_fill_of_their_own() {
        let theme = Theme::Dark;
        for status in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
            button::Status::Disabled,
        ] {
            for selected in [true, false] {
                assert!(
                    bar_segment_style(selected)(&theme, status).background.is_none(),
                    "segment selected={selected} {status:?}"
                );
            }
            // The selected row is the bar's: whatever the pointer does, it paints nothing over it.
            let selected_row = source_row_style(true)(&theme, status);
            assert!(selected_row.background.is_none(), "selected row {status:?}");
            // Any other row may tint under the pointer, but only with a see-through fill:
            // the bar can pass under it.
            let row = source_row_style(false)(&theme, status);
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            assert_eq!(row.background.is_some(), hovered, "{status:?}");
            for stop in row.background.map(raw_stops).unwrap_or_default() {
                assert!(stop.a < 1.0, "opaque {status:?} fill {stop:?} would hide the bar");
            }
            assert_safe_border_radius(bar_segment_style(false)(&theme, status).border, "segment");
        }
    }

    /// The stop colours of a fill, as written (not composited).
    fn raw_stops(bg: Background) -> Vec<Color> {
        match bg {
            Background::Color(c) => vec![c],
            Background::Gradient(Gradient::Linear(linear)) => {
                linear.stops.iter().flatten().map(|stop| stop.color).collect()
            }
        }
    }

    /// What a sidebar or rail row can show under its label: the panel, the bar, each with the
    /// hover or pressed tint on top.
    fn row_backdrops() -> Vec<(&'static str, Color)> {
        let theme = Theme::Dark;
        let panel = panel_mid();
        let bar = stops_over(source_row_bar().background, panel)[0];
        let mut out = vec![("panel", panel), ("bar", bar)];
        for status in [button::Status::Hovered, button::Status::Pressed] {
            let fill = raw_stops(source_row_style(false)(&theme, status).background.expect("tint"))[0];
            out.push(("panel + tint", composite_over(fill, panel)));
            out.push(("bar + tint", composite_over(fill, bar)));
        }
        out
    }

    #[test]
    fn row_labels_hold_their_floors_over_panel_bar_and_hover_tints() {
        for (name, backdrop) in row_backdrops() {
            let label = contrast_ratio(role::LABEL, backdrop);
            let secondary = contrast_ratio(ROW_DETAIL_LABEL, backdrop);
            let old = contrast_ratio(role::SECONDARY_LABEL, backdrop);
            eprintln!("row backdrop {name}: LABEL {label:.2}, ROW_DETAIL_LABEL {secondary:.2} (SECONDARY_LABEL {old:.2})");
            assert!(label >= 4.5, "LABEL over {name}: {label:.2}");
            assert!(secondary >= 4.5, "row secondary label over {name}: {secondary:.2}");
        }
    }

    /// Brightest backdrop the bar and its labels can meet: `base` composited under each stop.
    fn stops_over(bg: Background, base: Color) -> Vec<Color> {
        match bg {
            Background::Color(c) => vec![composite_over(c, base)],
            Background::Gradient(Gradient::Linear(linear)) => linear
                .stops
                .iter()
                .flatten()
                .map(|stop| composite_over(stop.color, base))
                .collect(),
        }
    }

    #[test]
    fn labels_hold_their_floors_under_the_bar_and_while_it_passes() {
        let canvas = role::BACKDROP_BASE;
        let track = segmented_track_style(&Theme::Dark).background.expect("track");
        let hover_rest = ACCENT_FILL_FLOOR;
        // Segments: white on the bar in every state, white on the bare track.
        for (bar, name) in [(segment_bar().background, "rest"), (segment_bar().hover, "hover")] {
            let cr = min_contrast_over_background(Color::WHITE, bar, canvas);
            assert!(cr >= hover_rest, "segment label on the bar ({name}): {cr:.2}");
        }
        for base in stops_over(track, panel_mid()) {
            assert!(contrast_ratio(Color::WHITE, base) >= 4.5, "segment label on the track");
        }
        // The unselected segment draws no fill over the bar, so those two are all there is;
        // the pick list is transparent too.
        let theme = Theme::Dark;
        for status in [
            pick_list::Status::Active,
            pick_list::Status::Hovered,
            pick_list::Status::Opened { is_hovered: false },
        ] {
            for selected in [true, false] {
                let style = bar_pick_list_style(selected)(&theme, status);
                assert_eq!(style.background, Background::Color(Color::TRANSPARENT));
                assert_eq!((style.text_color, style.placeholder_color), (Color::WHITE, Color::WHITE));
            }
        }
        // Sidebar and rail rows: label over the tint, resting or hovered.
        for bar in [source_row_bar().background, source_row_bar().hover] {
            let cr = min_contrast_over_background(role::LABEL, bar, canvas);
            assert!(cr >= 4.5, "row label on the bar: {cr:.2}");
        }
        // Drawer tabs: both labels over the raised bar on the tab track.
        let tabs = sub_card_style(&Theme::Dark).background.expect("tab track");
        for base in stops_over(tabs, canvas) {
            for bar in stops_over(drawer_tab_bar().background, base) {
                for (label, name) in [(role::LABEL, "selected"), (role::SECONDARY_LABEL, "passing")] {
                    let cr = contrast_ratio(label, bar);
                    assert!(cr >= 4.5, "drawer tab label ({name}) on the bar: {cr:.2}");
                }
            }
        }
    }

    #[test]
    fn inactive_segments_dim_their_label_but_active_ones_stay_white() {
        let theme = Theme::Dark;
        assert_eq!(bar_segment_style(true)(&theme, button::Status::Disabled).text_color, Color::WHITE);
        assert_eq!(bar_segment_style(false)(&theme, button::Status::Disabled).text_color, role::SECONDARY_LABEL);
        for status in [button::Status::Active, button::Status::Hovered, button::Status::Pressed] {
            assert_eq!(bar_segment_style(false)(&theme, status).text_color, Color::WHITE);
        }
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
    fn toast_and_menu_share_the_floating_elevation() {
        let theme = Theme::Dark;
        let floating = floating_panel_style(&theme).shadow;
        assert_eq!(toast_card_style(&theme).shadow, floating);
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
    fn danger_text_meets_aa_on_a_sub_card() {
        let theme = Theme::Dark;
        let canvas = role::BACKDROP_BASE;
        let text = readable_accent_text(role::DANGER);
        assert_ne!(text, role::DANGER, "the raw danger red is below AA as small text");

        let sub_card = sub_card_style(&theme).background.expect("bg");
        let ratio = min_contrast_over_background(text, sub_card, canvas);
        assert!(ratio >= 4.5, "sub card: danger text contrast {ratio:.2} < 4.5");
        // The panels themselves are covered by the tests of `views::glass_scene`.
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
    fn glass_gradients_have_two_stops_and_only_nested_surfaces_are_see_through() {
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
            // Wells and clear controls show the glass they sit on; the rest is opaque.
            let see_through = matches!(
                name,
                "header_bar_style"
                    | "sub_card_style"
                    | "grouped_list_style"
                    | "segmented_track_style"
                    | "elevated_panel_style"
                    | "secondary_button_style(Active)"
            );
            for stop in &stops {
                assert_eq!(stop.color.a < 1.0, see_through, "{name}: alpha {}", stop.color.a);
            }
        }
    }
}
