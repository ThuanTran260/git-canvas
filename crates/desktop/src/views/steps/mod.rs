use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::overlay::menu;
use iced::widget::{
    column, container, pick_list, space, text,
};
use iced::{
    Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector,
};

use crate::anim::AnimState;
use crate::glass;
use crate::motion::{self, ARRIVE_MAX};
use crate::stage::BlockPose;
use crate::theme;
use crate::widgets::notice::{with_strip, Notice};
use crate::widgets::veil;

pub mod step_commits;
pub mod step_paint;
pub mod step_push;
pub mod step_repo;
pub mod step_sync;

/// Per-block poses of a step view, sampled from `AnimState`. Block 0 is the step title; each
/// following top-level block takes the next index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stagger {
    poses: [BlockPose; ARRIVE_MAX],
    /// The content is the old step's, or held: it takes no input.
    leaving: bool,
}

impl Stagger {
    pub fn from_anim(anim: &AnimState) -> Self {
        Self {
            poses: std::array::from_fn(|block| anim.stage_block(block)),
            leaving: anim.is_stage_leaving(),
        }
    }

    pub fn settled() -> Self {
        Self { poses: [BlockPose::REST; ARRIVE_MAX], leaving: false }
    }

    /// The same poses for content that takes no input.
    pub fn inert(self) -> Self {
        Self { leaving: true, ..self }
    }

    fn slot(block: usize) -> usize {
        block.min(ARRIVE_MAX - 1)
    }

    /// Opacity of block `block`.
    pub fn alpha(&self, block: usize) -> f32 {
        self.poses[Self::slot(block)].opacity
    }

    /// Wraps `content` so it is drawn at the block's pose, off its resting place and faded,
    /// without changing its layout.
    pub fn block<'a, M: 'a>(
        &self,
        block: usize,
        content: impl Into<Element<'a, M>>,
    ) -> Element<'a, M> {
        let pose = self.poses[Self::slot(block)];
        Element::new(Posed {
            content: veil::faded(content, pose.opacity),
            pose,
            inert: self.leaving,
        })
    }
}

/// Draws `content` shifted by its pose while keeping its layout in place, so a moving block
/// neither squeezes nor re-wraps. Input is mapped back through the same shift, so clicks land
/// on what is drawn. The widget tree has the same shape at any pose.
struct Posed<'a, Message> {
    content: Element<'a, Message>,
    pose: BlockPose,
    /// Leaving content: it sees no input, only what happens to the window.
    inert: bool,
}

/// The window `y` of the block's resting place when it last saw an event, for the calls that
/// are not told how far the block is scrolled.
#[derive(Default)]
struct RestingY(f32);

impl<Message> Posed<'_, Message> {
    fn shift(&self, resting_y: f32) -> Vector {
        Vector::new(self.pose.x, self.pose.y.at(resting_y))
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Posed<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<RestingY>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(RestingY::default())
    }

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
        let shift = self.shift(motion::window_point(layout.position()).y);
        let cursor = if self.inert { mouse::Cursor::Unavailable } else { cursor };
        if shift == Vector::ZERO {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                content_layout,
                cursor,
                viewport,
            );
            return;
        }
        let cursor = cursor - shift;
        // A scrollable clips only what overflows it, and a veil ends at the viewport: without
        // the layer a card would stick out beside its list, at full strength. The pixel around
        // the list keeps the edge of a card flush with it whole at a fractional scale.
        let clip = viewport.expand(1.0);
        let seen = clip - shift;
        renderer.with_layer(clip, |renderer| {
            renderer.with_translation(shift, |renderer| {
                // Drawn to the right is scrolled to the left.
                motion::with_scroll(shift * -1.0, || {
                    self.content.as_widget().draw(
                        &tree.children[0],
                        renderer,
                        theme,
                        style,
                        content_layout,
                        cursor,
                        &seen,
                    );
                });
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
        // Leaving content is not to be focused or scrolled.
        if let Some(content_layout) = layout.children().next().filter(|_| !self.inert) {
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
        let resting_y = motion::window_point(layout.position()).y;
        tree.state.downcast_mut::<RestingY>().0 = resting_y;
        if self.inert && !matches!(event, Event::Window(_)) {
            return;
        }
        let shift = self.shift(resting_y);
        let cursor = if self.inert { mouse::Cursor::Unavailable } else { cursor - shift };
        let viewport = *viewport - shift;
        if let Some(content_layout) = layout.children().next() {
            motion::with_scroll(shift * -1.0, || {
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
        let shift = self.shift(tree.state.downcast_ref::<RestingY>().0);
        let content_layout = layout.children().next().filter(|_| !self.inert);
        content_layout.map_or(mouse::Interaction::None, |content_layout| {
            self.content.as_widget().mouse_interaction(
                &tree.children[0],
                content_layout,
                cursor - shift,
                &(*viewport - shift),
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
        let content_layout = layout.children().next().filter(|_| !self.inert)?;
        let shift = self.shift(tree.state.downcast_ref::<RestingY>().0);
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            content_layout,
            renderer,
            viewport,
            translation + shift,
        )
    }
}

// The looks of a text input and editor inside a `field`, which draws their face and rim.
pub(crate) use crate::widgets::field::{editor_style as text_editor_style, input_style};

pub(crate) fn pick_list_style(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    glass::pick_list_style(theme, status)
}

pub(crate) fn pick_list_menu_style(theme: &Theme) -> menu::Style {
    glass::pick_list_menu_style(theme)
}

#[cfg(test)]
pub(crate) fn banner<'a, Message: 'a>(
    message: impl Into<String>,
    accent: Color,
) -> Element<'a, Message> {
    banner_faded(message, accent, 1.0)
}

/// A banner that opens under `content` while `notice` is some, and slides in with the step's
/// block `block`.
#[track_caller]
pub(crate) fn staggered_notice<'a, Message: 'a>(
    stagger: Stagger,
    block: usize,
    content: Element<'a, Message>,
    notice: Option<Notice>,
    gap: f32,
) -> Element<'a, Message> {
    with_strip(content, notice, gap, move |notice, alpha| {
        stagger.block(block, banner_faded(notice.text.clone(), notice.accent, alpha))
    })
    .into()
}

/// [`banner`] with its text, fill and border at `alpha`.
pub(crate) fn banner_faded<'a, Message: 'a>(
    message: impl Into<String>,
    accent: Color,
    alpha: f32,
) -> Element<'a, Message> {
    container(
        text(message.into())
            .size(12)
            .color(glass::readable_accent_text(accent).scale_alpha(alpha))
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(move |theme| glass::faded(glass::banner_style(accent)(theme), alpha))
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
    sub_card_faded(content, 1.0)
}

/// [`sub_card`] with its fill and border at `alpha`; the content fades itself.
pub(crate) fn sub_card_faded<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    alpha: f32,
) -> Element<'a, Message> {
    container(content)
        .padding(12)
        .width(Length::Fill)
        .style(move |theme| glass::faded(glass::sub_card_style(theme), alpha))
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
    use git_canvas_core::workflow::{Direction, StepId};
    use iced::widget::{button, column, row};
    use iced::Point;

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Hit,
    }

    const SIZE: Size = Size::new(400.0, 200.0);

    /// Every block drawn at `pose`, as the old content while `leaving`.
    fn posed(pose: BlockPose, leaving: bool) -> Stagger {
        Stagger { poses: [pose; ARRIVE_MAX], leaving }
    }

    /// Every block shifted by `offset` pixels, fully opaque.
    fn shifted(offset: f32) -> Stagger {
        posed(BlockPose { x: offset, ..BlockPose::REST }, false)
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

    /// A list that fits is not clipped by its scrollable, and texts are cut at its edge anyway:
    /// the rest of a sliding block must not stick out into the panel's padding.
    #[test]
    fn a_shifted_block_stays_inside_its_list() {
        use crate::widgets::test_rig::Rig;
        use iced::widget::{container, scrollable};

        let view = |pose: Option<BlockPose>| -> Element<'static, TestMsg> {
            let card = container(space().width(Length::Fill).height(40))
                .style(|_| container::background(iced::Color::WHITE));
            let block = pose.map(|pose| posed(pose, false).block(0, card));
            let list = scrollable(column![block]).width(200).height(100);
            row![space().width(50), list].into()
        };
        let mut rig = Rig::new(SIZE.width, SIZE.height);
        let empty = rig.frame(0, view(None));
        for (ms, x) in [(16, -24.0), (32, 24.0)] {
            let moved = rig.frame(ms, view(Some(BlockPose { x, ..BlockPose::REST })));
            for beside in [30, 45, 255, 270] {
                assert_eq!(moved.pixel(beside, 20), empty.pixel(beside, 20), "{x} px, at {beside}");
            }
            assert_ne!(moved.pixel(150, 20), empty.pixel(150, 20), "the card is drawn");
        }
    }

    /// A block rises from up to 18 px below: in a panel with room under its last card, that card
    /// is whole all the way.
    #[test]
    fn a_rising_block_is_whole_in_a_panel_it_does_not_fill() {
        use crate::views::inspector::scrolling_body;
        use crate::widgets::test_rig::Rig;
        use iced::widget::container;

        let card = container(space().width(Length::Fill).height(40))
            .style(|_| container::background(iced::Color::WHITE));
        let pose = BlockPose { x: 0.0, opacity: 1.0, ..rising().poses[0] };
        assert!(pose.y.at(0.0) > 10.0, "{pose:?}");
        let block = posed(pose, false).block(0, card);
        let panel: Element<'_, TestMsg> = scrolling_body(block, 0.0, 0.0, None).into();
        let shot = Rig::new(SIZE.width, SIZE.height).frame(0, panel);
        let rows = (0..SIZE.height as u32).filter(|&y| shot.pixel(150, y) == [255; 3]).count();
        assert_eq!(rows, 40, "a part of the card is cut off");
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

    /// The blocks just as they arrive after a click at y = 300.
    fn rising() -> Stagger {
        use std::time::{Duration, Instant};

        let mut anim = AnimState::default();
        anim.start_stage_transition(StepId::Sync, Direction::Forward, Some(300.0));
        let t0 = Instant::now();
        anim.tick(t0, false);
        anim.tick(t0 + Duration::from_secs_f32(crate::stage::LEAVE_SECS), false);
        Stagger::from_anim(&anim)
    }

    #[test]
    fn a_click_on_an_arriving_block_works() {
        // Block 0 lies at y = 0: it starts 24 px to the right and 18 px lower.
        let view = || -> Element<'static, TestMsg> {
            let target = button(space()).width(100).height(40).on_press(TestMsg::Hit);
            row![space().width(50), rising().block(0, target)].into()
        };
        for at in [Point::new(170.0, 55.0), Point::new(76.0, 20.0)] {
            let hit = overlay_harness::click_each(view(), SIZE, [at]);
            assert_eq!(hit, vec![TestMsg::Hit], "{at:?}");
        }
        for at in [Point::new(60.0, 30.0), Point::new(100.0, 10.0)] {
            let miss = overlay_harness::click_each(view(), SIZE, [at]);
            assert!(miss.is_empty(), "{at:?}: {miss:?}");
        }
    }

    #[test]
    fn old_content_takes_no_click() {
        let old = BlockPose { x: -12.0, opacity: 0.5, ..BlockPose::REST };
        let view = |leaving| -> Element<'static, TestMsg> {
            let target = button(space()).width(100).height(40).on_press(TestMsg::Hit);
            posed(old, leaving).block(0, target)
        };
        let at = Point::new(40.0, 20.0);
        assert_eq!(overlay_harness::click_each(view(false), SIZE, [at]), [TestMsg::Hit]);
        assert_eq!(overlay_harness::click_each(view(true), SIZE, [at]), []);
    }

    #[test]
    fn old_content_takes_no_focus() {
        #[derive(Default)]
        struct Focusables(usize);
        impl Operation for Focusables {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }

            fn focusable(
                &mut self,
                _: Option<&iced::advanced::widget::Id>,
                _: Rectangle,
                _: &mut dyn iced::advanced::widget::operation::Focusable,
            ) {
                self.0 += 1;
            }
        }

        let renderer = crate::theme::test_renderer(13.0);
        for (leaving, expected) in [(false, 1), (true, 0)] {
            let field: iced::widget::TextInput<'_, TestMsg> = iced::widget::text_input("", "").width(100);
            let mut view = posed(BlockPose::REST, leaving).block(0, field);
            let mut tree = Tree::new(view.as_widget());
            let limits = layout::Limits::new(Size::ZERO, SIZE);
            let node = view.as_widget_mut().layout(&mut tree, &renderer, &limits);
            let mut found = Focusables::default();
            view.as_widget_mut()
                .operate(&mut tree, Layout::new(&node), &renderer, &mut found);
            assert_eq!(found.0, expected, "leaving {leaving}");
        }
    }

    #[test]
    fn a_fading_block_is_veiled_where_it_is_drawn() {
        use crate::widgets::{test_rig::Rig, veil};

        let Some(mut rig) = Rig::on_gpu(SIZE.width, SIZE.height) else {
            eprintln!("SKIPPED: no wgpu adapter on this machine");
            return;
        };
        let mut veils_at = |ms, pose| {
            let content = space().width(100).height(40);
            let view: Element<'_, TestMsg> =
                row![space().width(50), posed(pose, false).block(0, content)].into();
            veil::take();
            rig.frame(ms, view);
            veil::take()
        };
        for (ms, offset) in [(0, 18.0), (16, -18.0), (32, 0.0)] {
            let pose = BlockPose { x: offset, opacity: 0.25, ..BlockPose::REST };
            let bounds = Rectangle::new(Point::new(50.0 + offset, 0.0), Size::new(100.0, 40.0));
            assert_eq!(veils_at(ms, pose), [veil::Veil { bounds, alpha: 0.75 }], "offset {offset}");
        }
        assert_eq!(veils_at(48, BlockPose::REST), []);
    }
}
