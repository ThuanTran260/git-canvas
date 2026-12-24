use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_2, PI};
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{mouse as adv_mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::alignment::{Horizontal, Vertical};
use iced::mouse;
use iced::widget::{canvas, container, row, text};
use iced::{
    window, Alignment, Border, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme,
    Vector,
};

use crate::anim::OVERLAY_OUT_SECS;
use crate::glass;
use crate::icons::{self, IconKind};
use crate::motion::{self, Fade, FrameClock, Mix, FADE_SECS};
use crate::widgets::pressable::{dipped_bounds, mix_color, Dip, Lift};
use crate::widgets::wave_link;
use crate::theme::{role, radii, tokens, UI_FONT, UI_FONT_MEDIUM, UI_FONT_SEMIBOLD};

/// The most one frame adds to a hold. After a stall the release may still be waiting in line, so
/// the time in which nothing was drawn does not count.
const LONGEST_HOLD_FRAME: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
pub struct HoldConfirmState {
    pub pressing: bool,
    pub progress: f32,
    pub started_at: Option<Instant>,
    pub duration: Duration,
    /// The frame that last moved the hold on.
    seen_at: Option<Instant>,
}

impl HoldConfirmState {
    pub fn new(duration: Duration) -> Self {
        Self {
            pressing: false,
            progress: 0.0,
            started_at: None,
            duration,
            seen_at: None,
        }
    }

    pub fn start(&mut self, now: Instant) {
        self.pressing = true;
        self.progress = 0.0;
        self.started_at = Some(now);
        self.seen_at = Some(now);
    }

    pub fn cancel(&mut self) {
        self.pressing = false;
        self.progress = 0.0;
        self.started_at = None;
        self.seen_at = None;
    }

    pub fn advance(&mut self, now: Instant) -> bool {
        if !self.pressing {
            return false;
        }
        let Some(mut started_at) = self.started_at else {
            self.cancel();
            return false;
        };
        let seen_at = self.seen_at.unwrap_or(started_at);
        let frame = now.saturating_duration_since(seen_at);
        started_at += frame.saturating_sub(LONGEST_HOLD_FRAME);
        self.started_at = Some(started_at);
        self.seen_at = Some(now.max(seen_at));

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
    pub height: f32,
    pub ghost: bool,
    pub icon: Option<IconKind>,
    pub draw_label: bool,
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
            height: 36.0,
            ghost: false,
            icon: None,
            draw_label: true,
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

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn ghost(mut self, ghost: bool) -> Self {
        self.ghost = ghost;
        self
    }

    pub fn icon(mut self, icon: Option<IconKind>) -> Self {
        self.icon = icon;
        self
    }

    fn label_style(&self) -> (f32, iced::Font, Color) {
        let size = if self.height <= 28.0 {
            11.0
        } else if self.height <= 32.0 {
            12.0
        } else {
            13.0
        };
        let font = if self.height <= 28.0 {
            UI_FONT_MEDIUM
        } else if self.height <= 32.0 {
            UI_FONT_SEMIBOLD
        } else {
            UI_FONT
        };
        let color = if self.disabled {
            if self.ghost {
                match self.tone {
                    HoldTone::Danger => role::DANGER.scale_alpha(0.50),
                    HoldTone::Secondary | HoldTone::Primary => role::SECONDARY_LABEL,
                }
            } else {
                role::SECONDARY_LABEL
            }
        } else if self.ghost {
            match self.tone {
                HoldTone::Danger => glass::readable_accent_text(role::DANGER),
                HoldTone::Secondary => role::LABEL,
                HoldTone::Primary => glass::accent_text(),
            }
        } else {
            match self.tone {
                HoldTone::Danger | HoldTone::Primary => Color::WHITE,
                HoldTone::Secondary => role::LABEL,
            }
        };
        (size, font, color)
    }

    fn palette(&self, hovered: bool) -> (Color, Color, Color, Color) {
        let (_, _, text_color) = self.label_style();
        if self.ghost {
            if self.disabled {
                let border = match self.tone {
                    HoldTone::Danger => role::DANGER.scale_alpha(tokens::DISABLED_BORDER_ALPHA),
                    HoldTone::Primary => {
                        role::PRIMARY.scale_alpha(tokens::DISABLED_BORDER_ALPHA)
                    }
                    HoldTone::Secondary => role::BORDER_SOLID,
                };
                return (Color::TRANSPARENT, border, role::CONTROL_SOLID, text_color);
            }
            return match self.tone {
                HoldTone::Danger => (
                    if hovered {
                        role::DANGER.scale_alpha(0.10)
                    } else {
                        Color::TRANSPARENT
                    },
                    if hovered || self.pressing {
                        role::DANGER.scale_alpha(tokens::HOVER_BORDER_ALPHA)
                    } else {
                        role::DANGER.scale_alpha(tokens::PILL_BORDER_ALPHA)
                    },
                    role::DANGER.scale_alpha(0.35),
                    text_color,
                ),
                HoldTone::Secondary => (
                    if hovered {
                        role::CONTROL_SOLID.scale_alpha(0.50)
                    } else {
                        Color::TRANSPARENT
                    },
                    if self.pressing {
                        role::PRIMARY
                    } else {
                        role::BORDER_SOLID
                    },
                    role::PRIMARY.scale_alpha(0.30),
                    text_color,
                ),
                HoldTone::Primary => (
                    if hovered {
                        role::PRIMARY.scale_alpha(0.18)
                    } else {
                        Color::TRANSPARENT
                    },
                    role::PRIMARY.scale_alpha(if hovered || self.pressing {
                        tokens::HOVER_BORDER_ALPHA
                    } else {
                        tokens::PILL_BORDER_ALPHA
                    }),
                    role::PRIMARY.scale_alpha(0.45),
                    text_color,
                ),
            };
        }

        if self.disabled {
            (
                role::SURFACE_SOLID,
                role::BORDER_SOLID,
                role::CONTROL_SOLID,
                text_color,
            )
        } else {
            match self.tone {
                HoldTone::Danger => (
                    if hovered {
                        role::HOLD_DANGER_HOVER
                    } else {
                        role::CONTROL_SOLID
                    },
                    role::DANGER,
                    role::DANGER.scale_alpha(0.45),
                    text_color,
                ),
                HoldTone::Secondary => (
                    if hovered {
                        role::HOLD_SECONDARY_HOVER
                    } else {
                        role::CONTROL_SOLID
                    },
                    if self.pressing {
                        role::PRIMARY
                    } else {
                        role::BORDER_SOLID
                    },
                    role::PRIMARY.scale_alpha(0.35),
                    text_color,
                ),
                // Solid accent at rest, darker on hover; while held the face drops to
                // the dark track so that the fill sweeping back over it can be seen.
                // The fill carries the white label, so it is no lighter than the rest face.
                HoldTone::Primary => (
                    if self.pressing {
                        role::HOLD_PRIMARY_TRACK
                    } else if hovered {
                        role::PRIMARY_FILL_HOVER
                    } else {
                        role::PRIMARY
                    },
                    if hovered || self.pressing {
                        role::PRIMARY_HOVER
                    } else {
                        role::PRIMARY
                    },
                    role::PRIMARY,
                    text_color,
                ),
            }
        }
    }
}

fn make_overlay<'a, Message: 'a>(
    icon: Option<IconKind>,
    icon_size: f32,
    caption: String,
    font_size: f32,
    font: iced::Font,
    text_color: Color,
    height: f32,
) -> Element<'a, Message> {
    let label: Element<'a, Message> = text(caption)
        .size(font_size)
        .font(font)
        .wrapping(text::Wrapping::None)
        .into();

    let content: Element<'a, Message> = match icon {
        Some(icon_kind) => row![
            icons::icon(icon_kind, icon_size, text_color),
            label,
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into(),
        None => label,
    };

    container(content)
        .padding([0, 8])
        .width(Length::Shrink)
        .height(Length::Fixed(height))
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center)
        .into()
}

struct HoldConfirmWidget<'a, Message> {
    width: Length,
    height: f32,
    /// The label's colour before the canvas has a fade of its own.
    text_color: Color,
    bg_canvas: Element<'a, Message>,
    active_overlay: Element<'a, Message>,
    inactive_overlay: Element<'a, Message>,
}

impl<Message> Widget<Message, Theme, Renderer> for HoldConfirmWidget<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.bg_canvas), Tree::new(&self.active_overlay)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[
            self.bg_canvas.as_widget(),
            self.active_overlay.as_widget(),
        ]);
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Fixed(self.height))
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let mut intrinsic_width = 0.0_f32;
        if matches!(self.width, Length::Shrink) {
            let measure_limits =
                layout::Limits::new(Size::ZERO, Size::new(limits.max().width, self.height));
            let active_measured = self.active_overlay.as_widget_mut().layout(
                &mut tree.children[1],
                renderer,
                &measure_limits,
            );
            let mut inactive_tree = Tree::new(&self.inactive_overlay);
            let inactive_measured = self.inactive_overlay.as_widget_mut().layout(
                &mut inactive_tree,
                renderer,
                &measure_limits,
            );
            intrinsic_width = active_measured
                .size()
                .width
                .max(inactive_measured.size().width)
                .ceil();
        }

        let size = limits.resolve(
            self.width,
            Length::Fixed(self.height),
            Size::new(intrinsic_width, self.height),
        );
        let exact_limits = layout::Limits::new(size, size);
        let bg_node =
            self.bg_canvas
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &exact_limits);
        let active_node = self.active_overlay.as_widget_mut().layout(
            &mut tree.children[1],
            renderer,
            &exact_limits,
        );
        layout::Node::with_children(size, vec![bg_node, active_node])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: adv_mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let mut children = layout.children();
        // Under the pointer the face is drawn higher; the label and the click area stay.
        let lift = Vector::new(
            0.0,
            -tree.children[0]
                .state
                .downcast_ref::<HoldCanvasState>()
                .lift
                .height(),
        );
        if let Some(bg_layout) = children.next() {
            renderer.with_translation(lift, |renderer| {
                self.bg_canvas.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    bg_layout,
                    cursor,
                    viewport,
                );
            });
        }
        if let Some(overlay_layout) = children.next() {
            // The label fades with the face the canvas draws.
            let text_color = tree.children[0]
                .state
                .downcast_ref::<HoldCanvasState>()
                .look
                .map_or(self.text_color, |look| look.value().text);
            let style = &renderer::Style { text_color };
            self.active_overlay.as_widget().draw(
                &tree.children[1],
                renderer,
                theme,
                style,
                overlay_layout,
                cursor,
                viewport,
            );
        }
        let border = tree.children[0]
            .state
            .downcast_ref::<HoldCanvasState>()
            .look
            .map_or(role::BORDER_SOLID, |look| look.value().border);
        let frame = Border {
            color: border,
            width: 1.0,
            radius: radii::CONTROL.into(),
        };
        // Canvas geometry is drawn over the quads of its own layer, so the rim takes a new one.
        let surface = layout.bounds() + lift;
        if let Some(clip) = surface.intersection(viewport) {
            if motion::frame_waves_alive() {
                renderer.with_layer(clip, |renderer| {
                    wave_link::rim(renderer, surface, frame);
                });
            }
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let mut children = layout.children();
        if let Some(bg_layout) = children.next() {
            self.bg_canvas.as_widget_mut().operate(
                &mut tree.children[0],
                bg_layout,
                renderer,
                operation,
            );
        }
        if let Some(overlay_layout) = children.next() {
            self.active_overlay.as_widget_mut().operate(
                &mut tree.children[1],
                overlay_layout,
                renderer,
                operation,
            );
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: adv_mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Some(bg_layout) = layout.children().next() {
            self.bg_canvas.as_widget_mut().update(
                &mut tree.children[0],
                event,
                bg_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: adv_mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> adv_mouse::Interaction {
        layout
            .children()
            .next()
            .map_or(adv_mouse::Interaction::None, |bg_layout| {
                self.bg_canvas.as_widget().mouse_interaction(
                    &tree.children[0],
                    bg_layout,
                    cursor,
                    viewport,
                    renderer,
                )
            })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let bg_layout = layout.children().next()?;
        self.bg_canvas.as_widget_mut().overlay(
            &mut tree.children[0],
            bg_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

pub fn hold_confirm_button<'a, Message: Clone + 'a>(
    mut button: HoldConfirmButton<Message>,
    width: Length,
) -> Element<'a, Message> {
    let height = button.height;
    let icon_handle = button.icon.take();
    let pressing = button.pressing;
    let (active_caption, inactive_caption) = if pressing {
        (button.holding_label.clone(), button.label.clone())
    } else {
        (button.label.clone(), button.holding_label.clone())
    };
    let (font_size, font, text_color) = button.label_style();
    let icon_size = if height <= 28.0 { 13.0 } else { 14.0 };

    button.draw_label = false;
    let bg_canvas: Element<'a, Message> = canvas(button)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .into();

    let active_overlay = make_overlay(
        icon_handle,
        icon_size,
        active_caption,
        font_size,
        font,
        text_color,
        height,
    );
    let inactive_overlay = make_overlay(
        icon_handle,
        icon_size,
        inactive_caption,
        font_size,
        font,
        text_color,
        height,
    );

    Element::new(HoldConfirmWidget {
        width,
        height,
        text_color,
        bg_canvas,
        active_overlay,
        inactive_overlay,
    })
}

fn append_arc(
    b: &mut canvas::path::Builder,
    center: Point,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
) {
    let delta = end_angle - start_angle;
    if delta.abs() <= 1e-4 {
        return;
    }
    let k = (4.0 / 3.0) * (delta * 0.25).tan();
    let (s0, c0) = start_angle.sin_cos();
    let (s1, c1) = end_angle.sin_cos();
    let p0 = Point::new(center.x + radius * c0, center.y + radius * s0);
    let p3 = Point::new(center.x + radius * c1, center.y + radius * s1);
    let ctrl1 = Point::new(p0.x - k * radius * s0, p0.y + k * radius * c0);
    let ctrl2 = Point::new(p3.x + k * radius * s1, p3.y - k * radius * c1);
    b.bezier_curve_to(ctrl1, ctrl2, p3);
}

fn rounded_progress_path(inner_rect: Rectangle, fill_w: f32, radius: f32) -> canvas::Path {
    let x0 = inner_rect.x;
    let y0 = inner_rect.y;
    let w = inner_rect.width;
    let h = inner_rect.height;
    let r = radius.max(0.0).min(w * 0.5).min(h * 0.5);

    if fill_w >= w - 0.01 {
        return canvas::Path::rounded_rectangle(
            inner_rect.position(),
            inner_rect.size(),
            r.into(),
        );
    }
    if r <= 0.01 {
        return canvas::Path::rectangle(inner_rect.position(), Size::new(fill_w, h));
    }

    let x1 = x0 + fill_w;
    let y1 = y0 + h;

    canvas::Path::new(|b| {
        if fill_w <= r {
            let dx = (r - fill_w).clamp(0.0, r);
            let dy = (r * r - dx * dx).max(0.0).sqrt();
            let angle_offset = (dx / r).clamp(-1.0, 1.0).acos();

            b.move_to(Point::new(x1, y1 - r + dy));
            append_arc(b, Point::new(x0 + r, y1 - r), r, PI - angle_offset, PI);
            b.line_to(Point::new(x0, y0 + r));
            append_arc(b, Point::new(x0 + r, y0 + r), r, PI, PI + angle_offset);
            b.close();
        } else if fill_w <= w - r {
            b.move_to(Point::new(x0 + r, y0));
            b.line_to(Point::new(x1, y0));
            b.line_to(Point::new(x1, y1));
            b.line_to(Point::new(x0 + r, y1));
            append_arc(b, Point::new(x0 + r, y1 - r), r, FRAC_PI_2, PI);
            b.line_to(Point::new(x0, y0 + r));
            append_arc(b, Point::new(x0 + r, y0 + r), r, PI, PI + FRAC_PI_2);
            b.close();
        } else {
            let dx = (fill_w - (w - r)).clamp(0.0, r);
            let dy = (r * r - dx * dx).max(0.0).sqrt();
            let angle_offset = (dx / r).clamp(-1.0, 1.0).asin();

            b.move_to(Point::new(x0 + r, y0));
            b.line_to(Point::new(x0 + w - r, y0));
            append_arc(
                b,
                Point::new(x0 + w - r, y0 + r),
                r,
                PI + FRAC_PI_2,
                PI + FRAC_PI_2 + angle_offset,
            );
            b.line_to(Point::new(x1, y1 - r + dy));
            append_arc(
                b,
                Point::new(x0 + w - r, y1 - r),
                r,
                FRAC_PI_2 - angle_offset,
                FRAC_PI_2,
            );
            b.line_to(Point::new(x0 + r, y1));
            append_arc(b, Point::new(x0 + r, y1 - r), r, FRAC_PI_2, PI);
            b.line_to(Point::new(x0, y0 + r));
            append_arc(b, Point::new(x0 + r, y0 + r), r, PI, PI + FRAC_PI_2);
            b.close();
        }
    })
}

#[derive(PartialEq, Eq)]
struct HoldDrawKey {
    hovered: bool,
    disabled: bool,
    ghost: bool,
    tone: HoldTone,
    pressing: bool,
    progress_bits: u32,
    draw_label: bool,
    label: String,
    holding_label: String,
    width_bits: u32,
    height_bits: u32,
}

impl HoldDrawKey {
    fn from_button<M>(btn: &HoldConfirmButton<M>, hovered: bool, bounds: Size) -> Self {
        Self {
            hovered,
            disabled: btn.disabled,
            ghost: btn.ghost,
            tone: btn.tone,
            pressing: btn.pressing,
            progress_bits: if btn.pressing { btn.progress.to_bits() } else { 0 },
            draw_label: btn.draw_label,
            label: btn.label.clone(),
            holding_label: btn.holding_label.clone(),
            width_bits: bounds.width.to_bits(),
            height_bits: bounds.height.to_bits(),
        }
    }

    fn matches<M>(&self, btn: &HoldConfirmButton<M>, hovered: bool, bounds: Size) -> bool {
        self.hovered == hovered
            && self.disabled == btn.disabled
            && self.ghost == btn.ghost
            && self.tone == btn.tone
            && self.pressing == btn.pressing
            && self.progress_bits == if btn.pressing { btn.progress.to_bits() } else { 0 }
            && self.draw_label == btn.draw_label
            && self.width_bits == bounds.width.to_bits()
            && self.height_bits == bounds.height.to_bits()
            && self.label == btn.label
            && self.holding_label == btn.holding_label
    }
}

#[derive(Default)]
pub struct HoldCanvasState {
    pressing: bool,
    cache: canvas::Cache,
    last_key: RefCell<Option<HoldDrawKey>>,
    /// The colours on their way to the palette's; `None` before the first redraw.
    look: Option<Fade<HoldLook>>,
    /// Whether the last redraw was under the pointer.
    hovered: bool,
    dip: Dip,
    lift: Lift,
    /// The fill a release or a finished hold leaves behind: how far it was, and how much of it
    /// is still seen. Only the look: the hold itself is over.
    trail: Option<(f32, Fade<f32>)>,
    clock: FrameClock,
}

/// The colours of a hold button at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
struct HoldLook {
    background: Color,
    border: Color,
    fill: Color,
    text: Color,
    /// 1 for a raised glass face, 0 for a flat one.
    sheen: f32,
}

impl Mix for HoldLook {
    fn mix(a: Self, b: Self, t: f32) -> Self {
        Self {
            background: mix_color(a.background, b.background, t),
            border: mix_color(a.border, b.border, t),
            fill: mix_color(a.fill, b.fill, t),
            text: mix_color(a.text, b.text, t),
            sheen: f32::mix(a.sheen, b.sheen, t),
        }
    }
}

impl<Message> HoldConfirmButton<Message> {
    fn look(&self, hovered: bool) -> HoldLook {
        let (background, border, fill, text) = self.palette(hovered);
        HoldLook {
            background,
            border,
            fill,
            text,
            sheen: if self.ghost || self.disabled { 0.0 } else { 1.0 },
        }
    }

    /// One redraw: moves the colours, the dip, the lift and a left-over fill; true while any
    /// still moves.
    fn animate(&self, state: &mut HoldCanvasState, now: Instant, over: bool) -> bool {
        state.hovered = over && !self.disabled;
        let target = self.look(state.hovered);
        let shown = |state: &HoldCanvasState| {
            (
                state.look.map(|look| look.value()),
                state.dip.amount(),
                state.trail.map(|(_, alpha)| alpha.value()),
            )
        };
        let before = shown(state);
        let reduced = motion::reduced_motion();
        let dt = state.clock.dt(now);

        let look = state.look.get_or_insert_with(|| Fade::new(target));
        look.aim(target);
        if reduced {
            look.snap();
        } else {
            look.step(dt, FADE_SECS);
        }
        let mut moving = !look.is_settled();

        state.dip.advance(self.pressing && !self.disabled, dt);
        moving |= !state.dip.is_settled();
        state
            .lift
            .advance(state.hovered && !self.pressing, dt);
        moving |= !state.lift.is_settled();

        if reduced {
            state.trail = None;
        } else if self.pressing && self.progress > 0.0 {
            state.trail = Some((self.progress, Fade::new(1.0)));
        } else if let Some((_, alpha)) = &mut state.trail {
            alpha.aim(0.0);
            alpha.step(dt, OVERLAY_OUT_SECS);
            if alpha.is_settled() {
                state.trail = None;
            } else {
                moving = true;
            }
        }

        if shown(state) != before {
            state.cache.clear();
        }
        state.clock.mark(now, moving);
        moving
    }
}

impl<Message: Clone> canvas::Program<Message> for HoldConfirmButton<Message> {
    /// Holds local press tracking plus cached canvas geometry for zero idle redraw damage.
    type State = HoldCanvasState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let over = cursor.is_over(bounds);
        if let canvas::Event::Window(window::Event::RedrawRequested(now)) = event {
            return self
                .animate(state, *now, over)
                .then(canvas::Action::request_redraw);
        }
        if state.look.is_some()
            && matches!(event, canvas::Event::Mouse(mouse::Event::CursorMoved { .. }))
            && state.hovered != (over && !self.disabled)
            && (over || !(state.pressing || self.pressing))
        {
            return Some(canvas::Action::request_redraw());
        }
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if !self.disabled && cursor.is_over(bounds) {
                    state.pressing = true;
                    motion::note_action(motion::window_point(bounds.center()));
                    Some(canvas::Action::publish(self.on_start.clone()).and_capture())
                } else {
                    None
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if std::mem::take(&mut state.pressing) || self.pressing {
                    Some(canvas::Action::publish(self.on_cancel.clone()).and_capture())
                } else {
                    None
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if !cursor.is_over(bounds) && (std::mem::take(&mut state.pressing) || self.pressing) {
                    Some(canvas::Action::publish(self.on_cancel.clone()))
                } else {
                    None
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorLeft) => {
                if std::mem::take(&mut state.pressing) || self.pressing {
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
        state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let hovered = !self.disabled && cursor.is_over(bounds);
        {
            let mut last = state.last_key.borrow_mut();
            if !last.as_ref().is_some_and(|k| k.matches(self, hovered, bounds.size())) {
                state.cache.clear();
                *last = Some(HoldDrawKey::from_button(self, hovered, bounds.size()));
            }
        }

        vec![state.cache.draw(renderer, bounds.size(), |frame| {
            let look = state
                .look
                .map_or_else(|| self.look(hovered), |fade| fade.value());
            let text_color = look.text;

            let radius = radii::CONTROL;
            // Held, the surface dips; the label below keeps its place.
            let surface = dipped_bounds(Rectangle::with_size(bounds.size()), state.dip.amount());
            let filled = if self.pressing && self.progress > 0.0 {
                Some((self.progress, look.fill))
            } else {
                state
                    .trail
                    .map(|(progress, alpha)| (progress, look.fill.scale_alpha(alpha.value())))
            };
            let progress_fill = filled.and_then(|(progress, color)| {
                let inner_rect = Rectangle::new(
                    Point::new(1.0, 1.0),
                    Size::new(
                        (surface.width - 2.0).max(0.0),
                        (surface.height - 2.0).max(0.0),
                    ),
                );
                (inner_rect.width > 0.0 && inner_rect.height > 0.0).then(|| {
                    let fill_w = (inner_rect.width * progress.clamp(0.0, 1.0))
                        .max(1.0)
                        .min(inner_rect.width);
                    let inner_radius = (radius - 1.0).max(0.0);
                    (rounded_progress_path(inner_rect, fill_w, inner_radius), color)
                })
            });

            frame.with_save(|frame| {
                frame.translate(Vector::new(surface.x, surface.y));
                glass::paint_hold_glass_frame(
                    frame,
                    surface.size(),
                    radius,
                    look.sheen,
                    look.background,
                    look.border,
                    progress_fill,
                );
            });

            if self.draw_label {
                let caption = if self.pressing {
                    self.holding_label.clone()
                } else {
                    self.label.clone()
                };
                let (font_size, font, _) = self.label_style();

                frame.fill_text(canvas::Text {
                    content: caption,
                    position: frame.center(),
                    color: text_color,
                    size: font_size.into(),
                    font,
                    align_x: iced::widget::text::Alignment::Center,
                    align_y: iced::alignment::Vertical::Center,
                    ..Default::default()
                });
            }
        })]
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
        publish(&idle_button(), &mut HoldCanvasState::default(), events)
    }

    /// Feeds events to `button`, keeping `state` across view rebuilds.
    fn publish(
        button: &HoldConfirmButton<TestMsg>,
        state: &mut HoldCanvasState,
        events: &[(mouse::Event, mouse::Cursor)],
    ) -> Vec<TestMsg> {
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(100.0, button.height));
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
        let mut state = HoldCanvasState::default();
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
        let messages = publish(
            &button,
            &mut HoldCanvasState::default(),
            &[(PRESS, inside()), (RELEASE, inside())],
        );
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

    /// The frames of a hold after `t0`, from `from` to `to` ms; true when it completes in one.
    fn frames(hold: &mut HoldConfirmState, t0: Instant, from: u64, to: u64) -> bool {
        (from + 50..=to).step_by(50).any(|at| hold.advance(t0 + Duration::from_millis(at)))
    }

    #[test]
    fn hold_confirm_advances_halfway_and_completes_once() {
        let t0 = Instant::now();
        let mut hold = HoldConfirmState::new(Duration::from_millis(1000));
        assert!(!hold.is_holding());

        hold.start(t0);
        assert!(hold.is_holding());
        assert_eq!(hold.progress, 0.0);

        let completed_half = frames(&mut hold, t0, 0, 500);
        assert!(!completed_half);
        assert!(hold.is_holding());
        assert!(
            (hold.progress - 0.5).abs() < 0.01,
            "expected ~0.5 progress, got {}",
            hold.progress
        );

        assert!(!frames(&mut hold, t0, 500, 950));
        let completed_full = hold.advance(t0 + Duration::from_millis(1000));
        assert!(completed_full);
        assert!(!hold.is_holding());
        assert_eq!(hold.progress, 0.0);

        // Must NOT fire a second time on subsequent ticks
        assert!(!hold.advance(t0 + Duration::from_millis(1200)));
    }

    #[test]
    fn a_stall_does_not_complete_a_hold() {
        let t0 = Instant::now();
        let mut hold = HoldConfirmState::new(Duration::from_millis(1100));
        hold.start(t0);
        // Pressed, then nothing is drawn for five seconds: the release may still be waiting.
        let mut now = t0 + Duration::from_millis(5000);
        assert!(!hold.advance(now), "the stall completed the hold");
        assert!(hold.progress < 0.1, "{}", hold.progress);

        // Still held when the window is alive again: it completes from there.
        let mut held = 0;
        while !hold.advance(now) {
            now += Duration::from_millis(16);
            held += 16;
            assert!(held < 2000, "never completed");
        }
        assert!((950..=1100).contains(&held), "{held} ms after the stall");
    }

    #[test]
    fn hold_confirm_cancel_resets_progress_and_prevents_firing() {
        let t0 = Instant::now();
        let mut hold = HoldConfirmState::new(Duration::from_millis(1000));
        hold.start(t0);

        assert!(!frames(&mut hold, t0, 0, 700));
        assert!((hold.progress - 0.7).abs() < 0.01);

        hold.cancel();
        assert!(!hold.is_holding());
        assert_eq!(hold.progress, 0.0);
        assert!(hold.started_at.is_none());

        assert!(!frames(&mut hold, t0, 700, 2000));
        assert!(!hold.is_holding());
        assert_eq!(hold.progress, 0.0);
    }

    #[test]
    fn compact_ghost_danger_palette_and_builders_match_spec() {
        let btn = idle_button()
            .height(28.0)
            .ghost(true)
            .icon(Some(IconKind::Undo));
        assert_eq!(btn.height, 28.0);
        assert!(btn.ghost);
        assert!(btn.icon.is_some());

        let (bg, border, _fill, text) = btn.palette(false);
        assert_eq!(bg, Color::TRANSPARENT);
        assert_eq!(border, role::DANGER.scale_alpha(0.40));
        // Small text takes the readable tint; border and fill keep the role colour.
        assert_eq!(text, glass::readable_accent_text(role::DANGER));

        let disabled_btn = idle_button().height(28.0).ghost(true).disabled(true);
        let (dbg, dborder, _dfill, dtext) = disabled_btn.palette(false);
        assert_eq!(dbg, Color::TRANSPARENT);
        assert_eq!(dborder, role::DANGER.scale_alpha(0.25));
        assert_eq!(dtext, role::DANGER.scale_alpha(0.50));
    }

    #[test]
    fn icon_overlay_renders_and_preserves_canvas_press_events() {
        crate::theme::register_bundled_fonts_for_test();
        let viewport = Size::new(200.0, 60.0);
        let mut renderer: iced::Renderer =
            crate::theme::test_renderer(13.0);
        let mut cache = iced_runtime::user_interface::Cache::new();
        let theme = crate::theme::dark_theme();
        let button = idle_button()
            .height(28.0)
            .ghost(true)
            .icon(Some(IconKind::Undo));
        let element = hold_confirm_button(button, Length::Fixed(140.0));
        let mut ui = iced_runtime::UserInterface::build(element, viewport, cache, &mut renderer);

        let mut messages = Vec::new();
        let (_state, _) = ui.update(
            &[
                iced::Event::Mouse(PRESS),
                iced::Event::Mouse(RELEASE),
            ],
            inside(),
            &mut renderer,
            &mut iced_runtime::core::clipboard::Null,
            &mut messages,
        );
        assert_eq!(messages, vec![TestMsg::Start, TestMsg::Cancel]);

        ui.draw(
            &mut renderer,
            &theme,
            &iced_runtime::core::renderer::Style {
                text_color: role::LABEL,
            },
            mouse::Cursor::Unavailable,
        );
        cache = ui.into_cache();
        drop(cache);
    }

    #[test]
    fn shrink_width_uses_max_label_and_holding_label_with_and_without_icon() {
        crate::theme::register_bundled_fonts_for_test();
        let viewport = Size::new(600.0, 80.0);
        let mut renderer: iced::Renderer =
            crate::theme::test_renderer(13.0);

        for with_icon in [false, true] {
            let mut widths = Vec::new();
            for pressing in [false, true] {
                let mut state = HoldConfirmState::new(Duration::from_millis(1000));
                if pressing {
                    state.start(Instant::now());
                    state.progress = 0.4;
                }
                let mut btn = HoldConfirmButton::new(
                    &state,
                    "Xóa draft",
                    "Đang xác nhận xóa toàn bộ draft…",
                    TestMsg::Start,
                    TestMsg::Cancel,
                )
                .height(28.0);
                if with_icon {
                    btn = btn.icon(Some(IconKind::Undo));
                }
                let element = hold_confirm_button(btn, Length::Shrink);
                let bounds = crate::views::guide_zone::overlay_harness::layout(element, viewport)
                    .bounds();
                widths.push(bounds.width);

                let mut state_btn = HoldConfirmButton::new(
                    &state,
                    "Xóa draft",
                    "Đang xác nhận xóa toàn bộ draft…",
                    TestMsg::Start,
                    TestMsg::Cancel,
                )
                .height(28.0);
                if with_icon {
                    state_btn = state_btn.icon(Some(IconKind::Undo));
                }
                let cache = iced_runtime::user_interface::Cache::new();
                let mut ui = iced_runtime::UserInterface::build(
                    hold_confirm_button(state_btn, Length::Shrink),
                    viewport,
                    cache,
                    &mut renderer,
                );
                let mut messages = Vec::new();
                let _ = ui.update(
                    &[iced::Event::Mouse(PRESS), iced::Event::Mouse(RELEASE)],
                    mouse::Cursor::Available(Point::new(40.0, 14.0)),
                    &mut renderer,
                    &mut iced_runtime::core::clipboard::Null,
                    &mut messages,
                );
                assert_eq!(messages, vec![TestMsg::Start, TestMsg::Cancel]);
            }
            assert!(
                widths[0] > 120.0 && widths[0] < 500.0,
                "Shrink width must reflect holding_label (with_icon={with_icon}): {widths:?}"
            );
            assert_eq!(
                widths[0], widths[1],
                "Shrink width must remain stable between idle and holding (with_icon={with_icon})"
            );
        }
    }

    #[test]
    fn ghost_primary_palette_aligns_with_ghost_danger_alphas() {
        let idle = idle_button().tone(HoldTone::Primary).ghost(true);
        assert_eq!(idle.palette(false).1, role::PRIMARY.scale_alpha(0.40));
        assert_eq!(idle.palette(true).1, role::PRIMARY.scale_alpha(0.60));

        let pressing = pressing_button().tone(HoldTone::Primary).ghost(true);
        assert_eq!(pressing.palette(false).1, role::PRIMARY.scale_alpha(0.60));

        let disabled = idle_button()
            .tone(HoldTone::Primary)
            .ghost(true)
            .disabled(true);
        assert_eq!(disabled.palette(false).1, role::PRIMARY.scale_alpha(0.25));
    }

    #[test]
    fn filled_primary_hold_is_accent_blue_with_a_visible_progress_fill() {
        let idle = idle_button().tone(HoldTone::Primary);
        let (bg, border, _, text) = idle.palette(false);
        assert_eq!((bg, border, text), (role::PRIMARY, role::PRIMARY, Color::WHITE));
        // Hovering darkens the face, so the white label keeps its contrast.
        let (bg, border, _, text) = idle.palette(true);
        assert_eq!((bg, border), (role::PRIMARY_FILL_HOVER, role::PRIMARY_HOVER));
        assert!(glass::contrast_ratio(text, bg) >= 3.6, "hovered label too faint");

        // The pointer rests on the button while it is held, so the track under the
        // fill must differ from it in both pointer states.
        let pressing = pressing_button().tone(HoldTone::Primary);
        for hovered in [false, true] {
            let (bg, border, fill, text) = pressing.palette(hovered);
            assert_eq!(bg, role::HOLD_PRIMARY_TRACK);
            // The fill carries the white label, so it is no lighter than the resting face.
            assert_eq!(fill, role::PRIMARY);
            assert_eq!(border, role::PRIMARY_HOVER);
            assert_eq!(text, Color::WHITE);
            for (name, under) in [("fill", fill), ("track", bg)] {
                let ratio = glass::contrast_ratio(text, under);
                assert!(ratio >= 3.6, "white label on the {name}: {ratio:.2} < 3.6");
            }
            assert!(glass::contrast_ratio(fill, bg) >= 2.3, "progress fill is faint");
        }
    }

    #[test]
    fn hovering_a_filled_hold_never_dims_its_face() {
        for tone in [HoldTone::Danger, HoldTone::Secondary, HoldTone::Primary] {
            let button = idle_button().tone(tone);
            let (rest, _, _, text) = button.palette(false);
            let (hover, _, _, _) = button.palette(true);
            let luminance = glass::relative_luminance;
            match tone {
                // Filled with a white label: darker on hover keeps the label readable.
                HoldTone::Primary => assert!(luminance(hover) < luminance(rest), "{tone:?}"),
                // Neutral faces light up, like the glass secondary button.
                HoldTone::Danger | HoldTone::Secondary => {
                    assert!(luminance(hover) >= luminance(rest), "{tone:?}: hover dims the face");
                }
            }
            for (state, face) in [("rest", rest), ("hover", hover)] {
                let ratio = glass::contrast_ratio(text, face);
                let floor = if tone == HoldTone::Primary { 3.6 } else { 4.5 };
                assert!(ratio >= floor, "{tone:?} {state}: label {ratio:.2} < {floor}");
            }
        }
    }

    use crate::widgets::test_rig::{distance, Rig};

    fn hold_view<'a>(state: &HoldConfirmState, tone: HoldTone, disabled: bool) -> Element<'a, TestMsg> {
        let button = HoldConfirmButton::new(state, "", "", TestMsg::Start, TestMsg::Cancel)
            .tone(tone)
            .disabled(disabled);
        container(hold_confirm_button(button, Length::Fixed(200.0)))
            .padding(10)
            .into()
    }

    fn hold_rig() -> Rig {
        crate::motion::set_reduced_motion(false);
        Rig::new(220.0, 56.0)
    }

    fn rgb(c: Color) -> [u8; 3] {
        let [r, g, b, _] = c.into_rgba8();
        [r, g, b]
    }

    #[test]
    fn a_hold_button_fades_on_hover_and_from_disabled_to_enabled() {
        let idle = HoldConfirmState::new(Duration::from_millis(1100));
        let mut rig = hold_rig();
        let view = || hold_view(&idle, HoldTone::Primary, false);
        let rest = rig.frame(0, view());
        assert!(!rest.asks);
        rig.point(100.0, 28.0);
        rig.frame(1000, view());
        let half = rig.frame(1032, view());
        assert!(half.asks);
        assert!(distance(half.pixel(20, 28), rgb(role::PRIMARY)) > 4);
        assert!(distance(half.pixel(20, 28), rgb(role::PRIMARY_FILL_HOVER)) > 2);
        let faded = rig.frame(1120, view());
        assert!(distance(faded.pixel(20, 28), rgb(role::PRIMARY_FILL_HOVER)) <= 2);
        // The frames go on until the lift has landed too.
        let end = rig.frame(1700, view());
        assert!(!end.asks);
        assert!(distance(end.pixel(20, 28), rgb(role::PRIMARY_FILL_HOVER)) <= 2);

        let mut rig = hold_rig();
        let off = rig.frame(0, hold_view(&idle, HoldTone::Primary, true)).pixel(20, 28);
        rig.frame(1000, view());
        let half = rig.frame(1032, view()).pixel(20, 28);
        let on = rig.frame(1200, view()).pixel(20, 28);
        assert!(distance(half, off) > 4 && distance(half, on) > 4, "{off:?} {half:?} {on:?}");
    }

    #[test]
    fn a_released_hold_fades_its_fill_instead_of_dropping_it() {
        let mut holding = HoldConfirmState::new(Duration::from_millis(1100));
        holding.start(Instant::now());
        holding.progress = 0.6;
        let idle = HoldConfirmState::new(Duration::from_millis(1100));
        let mut rig = hold_rig();
        let held = rig.frame(0, hold_view(&holding, HoldTone::Danger, false)).pixel(40, 28);
        let first = rig.frame(16, hold_view(&idle, HoldTone::Danger, false));
        assert!(first.asks);
        let first = first.pixel(40, 28);
        let half = rig.frame(64, hold_view(&idle, HoldTone::Danger, false)).pixel(40, 28);
        let end = rig.frame(600, hold_view(&idle, HoldTone::Danger, false));
        assert!(!end.asks);
        let face = end.pixel(40, 28);
        assert!(
            distance(first, held) < distance(first, face),
            "the fill does not vanish at once: {held:?} {first:?} {face:?}"
        );
        assert!(distance(half, face) > 4 && distance(half, held) > 4, "{held:?} {half:?} {face:?}");
    }

    #[test]
    fn a_hold_button_jumps_under_reduced_motion() {
        let idle = HoldConfirmState::new(Duration::from_millis(1100));
        let mut rig = hold_rig();
        rig.frame(0, hold_view(&idle, HoldTone::Primary, false));
        crate::motion::set_reduced_motion(true);
        rig.point(100.0, 28.0);
        let now = rig.frame(1000, hold_view(&idle, HoldTone::Primary, false));
        assert!(!now.asks);
        assert!(distance(now.pixel(20, 28), rgb(role::PRIMARY_FILL_HOVER)) <= 2);
        crate::motion::set_reduced_motion(false);
    }

    fn pressing_button() -> HoldConfirmButton<TestMsg> {
        let mut state = HoldConfirmState::new(Duration::from_millis(1000));
        state.start(Instant::now());
        HoldConfirmButton::new(&state, "Push", "Holding", TestMsg::Start, TestMsg::Cancel)
    }

    #[test]
    fn analytic_progress_fill_respects_progress_fraction_and_border_in_tiny_skia() {
        use iced_runtime::core::renderer::Headless as _;

        crate::theme::register_bundled_fonts_for_test();
        let width: u32 = 220;
        let height: u32 = 56;
        let viewport = Size::new(width as f32, height as f32);
        let theme = crate::theme::dark_theme();
        let rgb = |c: iced::Color| -> [u8; 3] {
            let [r, g, b, _] = c.into_rgba8();
            [r, g, b]
        };
        let track = rgb(role::HOLD_PRIMARY_TRACK);
        let progress_rgb = rgb(role::PRIMARY);
        let border_rgb = rgb(role::PRIMARY_HOVER);
        let bg_canvas = rgb(role::BACKDROP_BASE);

        let pixel_rgb = |rgba: &[u8], x: u32, y: u32| -> [u8; 3] {
            let idx = ((y * width + x) * 4) as usize;
            [rgba[idx], rgba[idx + 1], rgba[idx + 2]]
        };
        let near_rgb = |a: [u8; 3], b: [u8; 3]| -> bool {
            a[0].abs_diff(b[0]) <= 2 && a[1].abs_diff(b[1]) <= 2 && a[2].abs_diff(b[2]) <= 2
        };

        for (progress, filled_x, unfilled_x) in [
            (0.015_f32, 12_u32, 18_u32),
            (0.08_f32, 14_u32, 35_u32),
            (0.55_f32, 114_u32, 126_u32),
            (0.95_f32, 194_u32, 205_u32),
            (0.99_f32, 204_u32, 208_u32),
        ] {
            let mut state = HoldConfirmState::new(Duration::from_millis(1000));
            state.start(Instant::now());
            state.progress = progress;

            let btn = HoldConfirmButton::new(&state, "", "", TestMsg::Start, TestMsg::Cancel)
                .tone(HoldTone::Primary)
                .height(36.0);
            let element = container(hold_confirm_button(btn, Length::Fixed(200.0))).padding(10);

            let mut renderer: iced::Renderer =
                crate::theme::test_renderer(13.0);
            let mut ui = iced_runtime::UserInterface::build(
                element,
                viewport,
                iced_runtime::user_interface::Cache::new(),
                &mut renderer,
            );
            ui.draw(
                &mut renderer,
                &theme,
                &iced_runtime::core::renderer::Style {
                    text_color: role::LABEL,
                },
                mouse::Cursor::Unavailable,
            );
            let rgba = renderer.screenshot(
                iced::Size::new(width, height),
                1.0,
                role::BACKDROP_BASE,
            );

            let left_px = pixel_rgb(&rgba, filled_x, 28);
            let right_px = pixel_rgb(&rgba, unfilled_x, 28);
            assert!(
                near_rgb(left_px, progress_rgb),
                "progress={progress}: expected the progress fill at x={filled_x}, got {left_px:?}"
            );
            assert!(
                near_rgb(right_px, track),
                "progress={progress}: expected the bare track at x={unfilled_x}, got {right_px:?}"
            );

            // Verify zero pixel bleed outside the 200x36 button placed at (10..210, 10..46).
            for (ox, oy) in [(5, 28), (215, 28), (110, 5), (110, 50)] {
                let out_px = pixel_rgb(&rgba, ox, oy);
                assert!(
                    near_rgb(out_px, bg_canvas),
                    "progress={progress}: pixel bleed at ({ox}, {oy}) = {out_px:?}"
                );
            }

            // Verify all 4 border edges (top/bottom/left/right) render uniformly.
            for (bx, by) in [(110, 10), (110, 45), (10, 28), (209, 28)] {
                let border_px = pixel_rgb(&rgba, bx, by);
                assert!(
                    near_rgb(border_px, border_rgb),
                    "progress={progress}: expected border pixel at ({bx}, {by}), got {border_px:?}"
                );
            }
        }
    }

    #[test]
    fn hover_lifts_the_surface_by_one_pixel_and_a_disabled_one_stays() {
        use crate::widgets::test_rig::{distance, Rig};

        for disabled in [false, true] {
            let view = move || -> Element<'static, TestMsg> {
                let button = idle_button().disabled(disabled);
                container(hold_confirm_button(button, Length::Fixed(100.0)))
                    .padding(20)
                    .into()
            };
            motion::set_reduced_motion(false);
            let mut rig = Rig::new(140.0, 80.0);
            let rest = rig.frame(0, view());
            rig.point(30.0, 30.0);
            let mut shot = rig.frame(1000, view());
            let mut ms = 1000;
            while shot.asks {
                ms += 16;
                assert!(ms < 2000, "never settles");
                shot = rig.frame(ms, view());
            }
            // The surface was y 20..56: lifted, its top edge is on row 19.
            let backdrop = rest.pixel(70, 19);
            if disabled {
                assert_eq!(shot.pixels(), rest.pixels());
            } else {
                assert!(distance(shot.pixel(70, 19), backdrop) > 8, "{:?}", shot.pixel(70, 19));
                assert!(distance(shot.pixel(70, 55), backdrop) <= 4, "{:?}", shot.pixel(70, 55));
                // Held, it is down again, pointer and all.
                let mut held = HoldConfirmState::new(Duration::from_millis(1000));
                held.start(Instant::now());
                let held = move || -> Element<'static, TestMsg> {
                    let button = HoldConfirmButton::new(
                        &held,
                        "Push",
                        "Holding",
                        TestMsg::Start,
                        TestMsg::Cancel,
                    );
                    container(hold_confirm_button(button, Length::Fixed(100.0)))
                        .padding(20)
                        .into()
                };
                rig.frame(3000, held());
                let mut shot = rig.frame(3016, held());
                let mut ms = 3016;
                while shot.asks {
                    ms += 16;
                    assert!(ms < 4000, "never settles");
                    shot = rig.frame(ms, held());
                }
                assert_eq!(shot.pixel(70, 19), backdrop);
            }
        }
    }

    /// A 100x36 hold button at (20, 20), at rest and then hovered until it has landed.
    fn rest_and_lifted(rig: &mut crate::widgets::test_rig::Rig) -> [crate::widgets::test_rig::Shot; 2] {
        motion::set_reduced_motion(false);
        let rest = rig.frame(0, lift_view());
        rig.point(30.0, 30.0);
        let mut shot = rig.frame(1000, lift_view());
        let mut ms = 1000;
        while shot.asks {
            ms += 16;
            assert!(ms < 2000, "never settles");
            shot = rig.frame(ms, lift_view());
        }
        [rest, shot]
    }

    fn lift_view() -> Element<'static, TestMsg> {
        container(hold_confirm_button(idle_button(), Length::Fixed(100.0)))
            .padding(20)
            .into()
    }

    #[test]
    fn the_label_keeps_its_place_while_lifted() {
        let mut rig = crate::widgets::test_rig::Rig::new(140.0, 80.0);
        let [rest, lifted] = rest_and_lifted(&mut rig);
        // The box around the label's white pixels: single soft edge pixels change with the fill.
        let label = |shot: &crate::widgets::test_rig::Shot| {
            let white: Vec<(u32, u32)> = (23..53)
                .flat_map(|y| (30..110).map(move |x| (x, y)))
                .filter(|(x, y)| shot.pixel(*x, *y).iter().all(|c| *c > 180))
                .collect();
            let xs = white.iter().map(|p| p.0);
            let ys = white.iter().map(|p| p.1);
            (xs.clone().min(), xs.max(), ys.clone().min(), ys.max())
        };
        assert!(label(&rest).0.is_some());
        assert_eq!(label(&lifted), label(&rest));
    }

    #[test]
    fn a_wave_lights_the_whole_rim_of_a_lifted_hold_button() {
        let t0 = Instant::now();
        let at = Point::new(70.0, 37.0);
        let mut field = motion::WaveField::new();
        assert!(field.spawn(t0, Point::new(700.0, 37.0), 1.0, Size::new(800.0, 220.0)));
        let peak = (0..950)
            .map(|ms| t0 + Duration::from_millis(ms))
            .max_by(|a, b| field.hit(*a, at).total_cmp(&field.hit(*b, at)))
            .expect("a moment");
        let mut rig = crate::widgets::test_rig::Rig::new(140.0, 80.0);
        let [_, dark] = rest_and_lifted(&mut rig);
        motion::set_frame_waves(Some((&field, peak)));
        let lit = rig.frame(3000, lift_view());
        motion::set_frame_waves(None);
        // The lifted surface is y 19..55: both of its rim rows are lit.
        for row in [19, 54] {
            assert_ne!(lit.pixel(70, row), dark.pixel(70, row), "row {row}");
        }
    }
}
