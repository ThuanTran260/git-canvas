use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::overlay::menu;
use iced::widget::{button, container, pick_list, text, text_editor, text_input};
use iced::{
    Background, Border, Color, Element, Event, Length, Rectangle, Renderer, Shadow, Size, Theme,
    Vector,
};

use crate::anim::{AnimState, STAGE_MAX_BLOCKS};
use crate::theme::{self, colors, radii, tokens};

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

    /// Wraps `content` so it is drawn `offset` pixels right of (or left of, when negative) its
    /// resting place, without changing its layout, while carrying its entrance opacity.
    pub fn block<'a, M: 'a>(
        &self,
        block: usize,
        content: impl Into<Element<'a, M>>,
    ) -> Element<'a, M> {
        let slot = Self::slot(block);
        Element::new(SlideX {
            content: content.into(),
            offset: self.offsets[slot],
            alpha: self.alphas[slot].clamp(0.0, 1.0),
        })
    }
}

/// Draws `content` shifted horizontally by `offset` pixels while keeping its layout in place,
/// so a sliding block neither squeezes nor re-wraps. Input is mapped back through the same
/// shift, so clicks land on what is drawn. The widget tree has the same shape at any offset.
struct SlideX<'a, Message> {
    content: Element<'a, Message>,
    offset: f32,
    alpha: f32,
}

impl<Message> SlideX<'_, Message> {
    fn shift(&self) -> Vector {
        Vector::new(self.offset, 0.0)
    }

    /// The cursor in the content's unshifted coordinates.
    fn content_cursor(&self, cursor: mouse::Cursor) -> mouse::Cursor {
        cursor - self.shift()
    }

    /// The viewport in the content's unshifted coordinates.
    fn content_viewport(&self, viewport: &Rectangle) -> Rectangle {
        Rectangle {
            x: viewport.x - self.offset,
            ..*viewport
        }
    }
}

impl<Message> Widget<Message, Theme, Renderer> for SlideX<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let content = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(content.size(), vec![content])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(content_layout) = layout.children().next() else {
            return;
        };
        let faded_style = renderer::Style {
            text_color: style.text_color.scale_alpha(self.alpha),
        };
        if self.offset == 0.0 {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                &faded_style,
                content_layout,
                cursor,
                viewport,
            );
            return;
        }
        let cursor = self.content_cursor(cursor);
        let viewport = self.content_viewport(viewport);
        renderer.with_translation(self.shift(), |renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                &faded_style,
                content_layout,
                cursor,
                &viewport,
            );
        });
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(content_layout) = layout.children().next() {
            self.content
                .as_widget_mut()
                .operate(&mut tree.children[0], content_layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let cursor = self.content_cursor(cursor);
        let viewport = self.content_viewport(viewport);
        if let Some(content_layout) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                content_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                &viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        layout.children().next().map_or(mouse::Interaction::None, |content_layout| {
            self.content.as_widget().mouse_interaction(
                &tree.children[0],
                content_layout,
                self.content_cursor(cursor),
                &self.content_viewport(viewport),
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
        let content_layout = layout.children().next()?;
        let shift = self.shift();
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            content_layout,
            renderer,
            viewport,
            translation + shift,
        )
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
                snap: true,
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
    container(
        text(message.into())
            .size(12)
            .color(accent)
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(accent.scale_alpha(0.10))),
        border: Border {
            color: accent.scale_alpha(tokens::BANNER_BORDER_ALPHA),
            width: 1.0,
            radius: 6.0.into(),
        },
        snap: true,
        ..container::Style::default()
    })
    .into()
}

pub(crate) fn status_pill<'a, Message: 'a>(
    label: impl Into<String>,
    accent: Color,
) -> Element<'a, Message> {
    container(
        text(label.into())
            .font(theme::MONO_FONT_MEDIUM)
            .size(11)
            .color(accent)
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .padding([2, 8])
    .style(move |_| container::Style {
        background: Some(Background::Color(accent.scale_alpha(0.15))),
        border: Border {
            color: accent.scale_alpha(tokens::PILL_BORDER_ALPHA),
            width: 1.0,
            radius: radii::PILL.into(),
        },
        snap: true,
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
                radius: radii::CONTROL.into(),
            },
            snap: true,
            ..container::Style::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::guide_zone::overlay_harness;
    use git_canvas_core::workflow::Direction;
    use iced::widget::{column, row, space};
    use iced::{Point, Size};

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Hit,
    }

    const SIZE: Size = Size::new(400.0, 200.0);

    /// Every block shifted by `offset` pixels, fully opaque.
    fn shifted(offset: f32) -> Stagger {
        Stagger {
            offsets: [offset; STAGE_MAX_BLOCKS],
            alphas: [1.0; STAGE_MAX_BLOCKS],
        }
    }

    /// A 100x40 button laid out at x = 50..150 inside a block shifted by `offset`.
    fn shifted_button(offset: f32) -> Element<'static, TestMsg> {
        let target = button(space())
            .width(100)
            .height(40)
            .on_press(TestMsg::Hit);
        row![space().width(50), shifted(offset).block(0, target)].into()
    }

    #[test]
    fn shifted_block_is_clicked_where_it_is_drawn() {
        // Backward: drawn at x = 32..132.
        let hit = overlay_harness::click_each(shifted_button(-18.0), SIZE, [Point::new(40.0, 20.0)]);
        assert_eq!(hit, vec![TestMsg::Hit]);
        let miss =
            overlay_harness::click_each(shifted_button(-18.0), SIZE, [Point::new(140.0, 20.0)]);
        assert!(miss.is_empty(), "{miss:?}");

        // Forward: drawn at x = 68..168.
        let hit =
            overlay_harness::click_each(shifted_button(18.0), SIZE, [Point::new(160.0, 20.0)]);
        assert_eq!(hit, vec![TestMsg::Hit]);
        let miss = overlay_harness::click_each(shifted_button(18.0), SIZE, [Point::new(60.0, 20.0)]);
        assert!(miss.is_empty(), "{miss:?}");
    }

    #[test]
    fn shifted_fill_block_keeps_its_laid_out_width() {
        for offset in [18.0, -18.0] {
            let fill: Element<'static, TestMsg> = shifted(offset).block(
                0,
                column![space().width(Length::Fill).height(20)].width(Length::Fill),
            );
            let root = overlay_harness::layout(fill, SIZE);
            assert_eq!(root.size().width, SIZE.width, "offset {offset}");
            let content = &root.children()[0];
            assert_eq!(content.bounds().x, 0.0, "offset {offset}");
            assert_eq!(content.bounds().width, SIZE.width, "offset {offset}");
        }
    }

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

    #[test]
    fn stagger_fade_advances_monotonically_with_ease_out_quint() {
        use std::time::{Duration, Instant};

        let mut anim = AnimState::default();
        let t0 = Instant::now();
        anim.start_stage_transition(2, Direction::Forward);
        anim.tick(t0, false);

        let mut prev_alpha = anim.stage_block_alpha(0);
        for frame in 1..=16 {
            anim.tick(t0 + Duration::from_millis(frame * 16), false);
            let stagger = Stagger::from_anim(&anim);
            let cur = stagger.alpha(0);
            assert!(
                cur >= prev_alpha,
                "alpha regressed at frame {frame}: {cur} < {prev_alpha}"
            );
            prev_alpha = cur;
        }
        assert!(prev_alpha > 0.95);
    }
}
