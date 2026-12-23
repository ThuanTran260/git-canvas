use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::overlay::menu;
use iced::widget::{
    column, container, pick_list, space, text, text_editor, text_input,
};
use iced::{
    Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector,
};

use crate::anim::{AnimState, STAGE_MAX_BLOCKS};
use crate::glass;
use crate::motion;
use crate::theme;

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
            // Drawn to the right is scrolled to the left.
            motion::with_scroll(self.shift() * -1.0, || {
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
            motion::with_scroll(self.shift() * -1.0, || {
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
            });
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

pub(crate) fn input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    glass::input_style(theme, status)
}

pub(crate) fn text_editor_style(
    theme: &Theme,
    status: text_editor::Status,
) -> text_editor::Style {
    glass::text_editor_style(theme, status)
}

pub(crate) fn pick_list_style(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    glass::pick_list_style(theme, status)
}

pub(crate) fn pick_list_menu_style(theme: &Theme) -> menu::Style {
    glass::pick_list_menu_style(theme)
}

pub(crate) fn banner<'a, Message: 'a>(
    message: impl Into<String>,
    accent: Color,
) -> Element<'a, Message> {
    container(
        text(message.into())
            .size(12)
            .color(glass::readable_accent_text(accent))
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(glass::banner_style(accent))
    .into()
}

pub(crate) fn status_pill<'a, Message: 'a>(
    label: impl Into<String>,
    accent: Color,
) -> Element<'a, Message> {
    container(
        text(label.into())
            .font(theme::UI_FONT_MEDIUM)
            .size(11)
            .color(glass::readable_accent_text(accent))
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .padding([2, 8])
    .style(glass::pill_style(accent))
    .into()
}

pub(crate) fn sub_card<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .padding(12)
        .width(Length::Fill)
        .style(glass::sub_card_style)
        .into()
}

/// Rows of a detail list on one inset surface, separated by hairlines.
pub(crate) fn grouped_list<'a, Message: 'a>(
    rows: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut list = column![].width(Length::Fill);
    for (index, content) in rows.into_iter().enumerate() {
        if index > 0 {
            list = list.push(
                container(space::Space::new().width(Length::Fill).height(1))
                    .width(Length::Fill)
                    .style(glass::hairline_style),
            );
        }
        list = list.push(
            container(content)
                // 10 px above and below a 16 px line keeps rows at the 36 px minimum.
                .padding([10, 12])
                .width(Length::Fill),
        );
    }
    container(list)
        .width(Length::Fill)
        .style(glass::grouped_list_style)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::guide_zone::overlay_harness;
    use git_canvas_core::workflow::Direction;
    use iced::widget::{button, column, row};
    use iced::Point;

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

    /// The wave of a press starts where the button is drawn.
    #[test]
    fn a_press_in_a_shifted_block_is_noted_where_it_is_drawn() {
        use crate::widgets::{pressable::{pressable, ButtonKind}, test_rig::Rig};

        for offset in [18.0, -18.0] {
            let view = || -> Element<'static, TestMsg> {
                let button = pressable(space(), ButtonKind::Primary, Some(TestMsg::Hit)).width(100).height(40);
                row![space().width(50), shifted(offset).block(0, button)].into()
            };
            let mut rig = Rig::new(SIZE.width, SIZE.height);
            rig.point(100.0 + offset, 20.0);
            motion::take_action();
            let left = mouse::Button::Left;
            rig.send(view(), &[Event::Mouse(mouse::Event::ButtonPressed(left))]);
            let (messages, _) = rig.send(view(), &[Event::Mouse(mouse::Event::ButtonReleased(left))]);
            assert_eq!(messages, [TestMsg::Hit]);
            assert_eq!(motion::take_action(), Some(Point::new(100.0 + offset, 20.0)));
        }
    }

    /// Content that fades in a sliding block is veiled where it is drawn.
    #[test]
    fn a_shifted_block_is_veiled_where_it_is_drawn() {
        use crate::widgets::{test_rig::Rig, veil};

        let Some(mut rig) = Rig::on_gpu(SIZE.width, SIZE.height) else {
            eprintln!("SKIPPED: no wgpu adapter on this machine");
            return;
        };
        for (ms, offset) in [(0, 18.0), (16, -18.0), (32, 0.0)] {
            let content = veil::faded(space().width(100).height(40), 0.5);
            let view: Element<'_, TestMsg> = row![space().width(50), shifted(offset).block(0, content)].into();
            veil::take();
            rig.frame(ms, view);
            let bounds = Rectangle::new(Point::new(50.0 + offset, 0.0), Size::new(100.0, 40.0));
            assert_eq!(veil::take(), [veil::Veil { bounds, alpha: 0.5 }], "offset {offset}");
        }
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
        anim.start_stage_transition(Direction::Forward);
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
        anim.start_stage_transition(Direction::Forward);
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
