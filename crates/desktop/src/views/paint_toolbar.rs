use git_canvas_core::{lang, t, tf};
use iced::widget::{
    button, column, container, mouse_area, opaque, row, slider, space, stack, text,
};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, renderer, Clipboard, Shell};
use iced::{
    window, Alignment, Background, Border, Color, Element, Event, Length, Rectangle, Renderer,
    Size, Theme,
};

use git_canvas_core::draft::MAX_PLANNED_COUNT;
use git_canvas_core::workflow::StepId;

use crate::widgets::pressable::{pressable, ButtonKind, Pressable};
use crate::glass;
use crate::icons::{self, IconKind};
use crate::motion::{self, Fade, FrameClock, FADE_SECS};
use crate::theme::{self, role, type_scale};
use crate::widgets::check::check;
use crate::views::inspector::{action_row, ACTION_H};
use crate::widgets::hold_button::{
    hold_confirm_button, HoldConfirmButton, HoldConfirmState, HoldTone,
};
use crate::widgets::wheel::wheel_notch;

pub const MIN_BRUSH_COUNT: u32 = 0;
pub const MAX_BRUSH_COUNT: u32 = MAX_PLANNED_COUNT;

pub fn step_brush_count(current: u32, delta: i32) -> u32 {
    let clamped = current.clamp(MIN_BRUSH_COUNT, MAX_BRUSH_COUNT) as i64;
    (clamped + i64::from(delta)).clamp(i64::from(MIN_BRUSH_COUNT), i64::from(MAX_BRUSH_COUNT))
        as u32
}

/// Preset index to highlight (0 = clear, 1..=4 = shades), if any.
pub fn active_preset(brush_count: u32, _level_counts: [u32; 4], brush_level: u8) -> Option<usize> {
    if brush_count == 0 {
        Some(0)
    } else if brush_level > 0 {
        Some(usize::from(brush_level))
    } else {
        None
    }
}

pub fn exceeds_max_text(max: u32) -> String {
    tf!(
        "Vượt mức cao nhất ({max}) — các ô khác sẽ nhạt hơn",
        "Above the highest level ({max}) — other days will look lighter"
    )
}

pub fn warning_line(exceeds_max: Option<u32>) -> Option<String> {
    exceeds_max.map(exceeds_max_text)
}

/// Reason the action row cannot execute commits directly yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecuteBlocker {
    NeedLargeBatchConfirm { total: u32, threshold: usize },
    NeedRepoSetup,
    NeedReloadStatus,
    NeedSyncFetch,
}

/// The single next step the action row offers for the draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextAction {
    /// Draft exists with no matching preview yet: jump to Step 4 & preview.
    PreviewDraft(u32),
    /// Matching preview is ready and every safety guard passes: execute in place.
    ExecuteReady(u32),
    /// Draft exists, but a safety or setup guard blocks execution.
    ExecuteBlocked {
        blocker: ExecuteBlocker,
        has_preview: bool,
    },
    /// Commits are waiting locally and can be pushed from Step 5.
    GoToPush(u32),
    /// Nothing to act on yet: show how to paint.
    Hint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NextActionInput {
    pub planned_commit_total: u32,
    pub has_matching_preview: bool,
    pub preview_total: u32,
    pub exceeds_safe_threshold: bool,
    pub safe_threshold: usize,
    pub confirmed_large_batch: bool,
    pub repo_ready: bool,
    pub status_unconfirmed: bool,
    pub lock_unverified: bool,
    pub ahead_count: u32,
    pub can_push: bool,
}

/// Resolves the action row state of Steps 3 and 4 from draft, preview and safety guards.
pub fn resolve_next_action(input: NextActionInput) -> NextAction {
    if input.planned_commit_total > 0 {
        if input.lock_unverified {
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedSyncFetch,
                has_preview: input.has_matching_preview,
            }
        } else if input.has_matching_preview && input.preview_total > 0 {
            if input.status_unconfirmed {
                NextAction::ExecuteBlocked {
                    blocker: ExecuteBlocker::NeedReloadStatus,
                    has_preview: true,
                }
            } else if !input.repo_ready {
                NextAction::ExecuteBlocked {
                    blocker: ExecuteBlocker::NeedRepoSetup,
                    has_preview: true,
                }
            } else if input.exceeds_safe_threshold && !input.confirmed_large_batch {
                NextAction::ExecuteBlocked {
                    blocker: ExecuteBlocker::NeedLargeBatchConfirm {
                        total: input.preview_total,
                        threshold: input.safe_threshold,
                    },
                    has_preview: true,
                }
            } else {
                NextAction::ExecuteReady(input.preview_total)
            }
        } else {
            NextAction::PreviewDraft(input.planned_commit_total)
        }
    } else if input.ahead_count > 0 && input.can_push {
        NextAction::GoToPush(input.ahead_count)
    } else {
        NextAction::Hint
    }
}

pub fn next_action_label(action: &NextAction) -> String {
    match action {
        NextAction::PreviewDraft(count) => tf!("Xem trước {count} commit →"; "Preview {} →", lang::plural(*count, "commit")),
        NextAction::ExecuteReady(count) => tf!("Tạo {count} commit (Local)"; "Create {} (local)", lang::plural(*count, "commit")),
        NextAction::ExecuteBlocked { blocker, .. } => match blocker {
            ExecuteBlocker::NeedLargeBatchConfirm { threshold, .. } => {
                tf!("Xác nhận >{threshold} commit trước", "Confirm >{threshold} commits first")
            }
            ExecuteBlocker::NeedReloadStatus => t!("Cần tải lại trạng thái", "Reload the status first").to_string(),
            ExecuteBlocker::NeedRepoSetup => t!("Kiểm tra Repo (Bước 2)", "Check the repo (Step 2)").to_string(),
            ExecuteBlocker::NeedSyncFetch => t!("Fetch biểu đồ (Bước 1)", "Fetch the graph (Step 1)").to_string(),
        },
        NextAction::GoToPush(count) => tf!(
            "Tiếp tục: Push {count} commit →";
            "Next: push {} →", lang::plural(*count, "commit")
        ),
        NextAction::Hint => t!(
            "Kéo trên biểu đồ để tô · chuột phải để xóa",
            "Drag on the graph to paint · right-click to clear"
        ).to_string(),
    }
}

/// Caption next to the count: erase, the preset it matches, or the nearest one above it.
pub fn brush_caption(brush_count: u32, level_counts: [u32; 4]) -> String {
    let names = [
        t!("Nhạt", "Light"),
        t!("Vừa", "Medium"),
        t!("Đậm", "Dark"),
        t!("Rất đậm", "Darkest"),
    ];
    if brush_count == 0 {
        return t!("commit/ô · Xóa", "commits/day · Clear").to_string();
    }
    if let Some(index) = level_counts.iter().position(|&count| count == brush_count) {
        return tf!("commit/ô · {}", "commits/day · {}", names[index]);
    }
    let index = level_counts
        .iter()
        .position(|&count| brush_count <= count)
        .unwrap_or(3);
    tf!("commit/ô · {} (tùy chỉnh)", "commits/day · {} (custom)", names[index])
}

const SWATCH_SIZE: f32 = 26.0;
const SWATCH_RADIUS: f32 = 4.0;
const RING_WIDTH: f32 = 2.0;
const RING_GAP: f32 = 1.5;

/// What the Paint step's brush controls show and publish.
pub struct BrushProps<Message> {
    pub brush_count: u32,
    pub level_counts: [u32; 4],
    pub brush_level: u8,
    pub exceeds_max: Option<u32>,
    pub only_empty_cells: bool,
    pub busy: bool,
    pub autofill_enabled: bool,
    pub on_select_brush: fn(u32) -> Message,
    pub on_step_brush: fn(i32) -> Message,
    pub on_set_brush: fn(u32) -> Message,
    pub on_toggle_only_empty: Message,
    pub on_open_autofill: Message,
}

/// What the draft's action row slots show and publish.
pub struct DraftActionProps<'a, Message> {
    pub next_action: NextAction,
    /// The step the row is shown on (Paint or Commits).
    pub selected_step: StepId,
    pub busy: bool,
    pub clear_draft_hold: &'a HoldConfirmState,
    pub on_clear_draft_hold_start: Message,
    pub on_clear_draft_hold_cancel: Message,
    pub on_proceed_to_commits: Message,
    pub on_back_to_edit_draft: Message,
    pub on_execute_commits: Message,
    pub on_go_to_push: Message,
    pub on_select_step: fn(StepId) -> Message,
}

/// One preset swatch (0 = erase, 1..=4 = shades); the selected one gets an inner ring.
/// The ring fades in while the face shrinks away from it to leave a canvas-coloured gap.
struct Swatch<'a, Message> {
    index: usize,
    selected: bool,
    mark: Element<'a, Message>,
}

#[derive(Default)]
struct SwatchState {
    /// 0 bare, 1 ringed; `None` before the first redraw.
    ringed: Option<Fade<f32>>,
    clock: FrameClock,
}

fn swatch<'a, Message: 'a>(index: usize, selected: bool) -> Element<'a, Message> {
    let mark: Element<'a, Message> = if index == 0 {
        text("×")
            .font(theme::UI_FONT_MEDIUM)
            .size(11)
            .color(role::SECONDARY_LABEL)
            .into()
    } else {
        space::Space::new().into()
    };
    Element::new(Swatch {
        index,
        selected,
        mark: container(mark)
            .center_x(Length::Fixed(SWATCH_SIZE))
            .center_y(Length::Fixed(SWATCH_SIZE))
            .into(),
    })
}

impl<Message> Widget<Message, Theme, Renderer> for Swatch<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SwatchState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(SwatchState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.mark)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.mark));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(SWATCH_SIZE), Length::Fixed(SWATCH_SIZE))
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.mark
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return;
        };
        let state = tree.state.downcast_mut::<SwatchState>();
        let target = f32::from(u8::from(self.selected));
        let ringed = state.ringed.get_or_insert_with(|| Fade::new(target));
        ringed.aim(target);
        if motion::reduced_motion() {
            ringed.snap();
        } else {
            ringed.step(state.clock.dt(*now), FADE_SECS);
        }
        let moving = !ringed.is_settled();
        state.clock.mark(*now, moving);
        if moving {
            shell.request_redraw();
        }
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
        use iced::advanced::Renderer as _;

        let bounds = layout.bounds();
        let t = tree
            .state
            .downcast_ref::<SwatchState>()
            .ringed
            .map_or_else(|| f32::from(u8::from(self.selected)), |fade| fade.value());
        let quad = |bounds, color: Color, width, radius: f32| renderer::Quad {
            bounds,
            border: Border {
                color,
                width,
                radius: radius.into(),
            },
            ..renderer::Quad::default()
        };
        if t > 0.0 {
            let ring = if self.index == 0 {
                role::PRIMARY
            } else {
                role::LABEL
            };
            renderer.fill_quad(
                quad(bounds, ring.scale_alpha(t), RING_WIDTH, SWATCH_RADIUS),
                Background::Color(role::BACKDROP_BASE.scale_alpha(t)),
            );
        }
        let ringed_radius = (SWATCH_RADIUS - 1.5).max(1.5);
        let (rim, rim_width) = if self.index == 0 && t < 1.0 {
            (role::BORDER_SOLID.scale_alpha(1.0 - t), 1.0)
        } else {
            (Color::TRANSPARENT, 0.0)
        };
        renderer.fill_quad(
            quad(
                bounds.shrink((RING_WIDTH + RING_GAP) * t),
                rim,
                rim_width,
                SWATCH_RADIUS + (ringed_radius - SWATCH_RADIUS) * t,
            ),
            Background::Color(role::HEAT[self.index]),
        );
        self.mark.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }
}

/// A button label centred on a full-width action row slot.
fn slot_button<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    kind: ButtonKind,
) -> Pressable<'a, Message> {
    pressable(
        container(content)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        kind,
        None,
    )
    .padding([0, 4])
    .width(Length::Fill)
    .height(Length::Fixed(ACTION_H))
}

fn slot_label<'a>(label: impl text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(label)
        .font(theme::UI_FONT_SEMIBOLD)
        .size(12)
        .wrapping(text::Wrapping::None)
}

/// The primary call-to-action of the draft flow.
fn next_cta<'a, Message: Clone + 'a>(
    label: String,
    with_check: bool,
    on_press: Message,
    busy: bool,
) -> Element<'a, Message> {
    let inner: Element<'a, Message> = if with_check {
        row![
            icons::icon(IconKind::Check, 14.0, Color::WHITE),
            slot_label(label),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    } else {
        slot_label(label).into()
    };

    let mut btn = slot_button(inner, ButtonKind::Primary);
    if !busy {
        btn = btn.on_press(on_press);
    }
    btn.into()
}

fn clear_draft_button<'a, Message: Clone + 'a>(
    hold: &'a HoldConfirmState,
    on_start: Message,
    on_cancel: Message,
    busy: bool,
) -> Element<'a, Message> {
    hold_confirm_button(
        HoldConfirmButton::new(hold, t!("Xóa draft", "Clear draft"), t!("Đang xóa…", "Clearing…"), on_start, on_cancel)
            .tone(HoldTone::Danger)
            .height(ACTION_H)
            .ghost(true)
            .disabled(busy),
        Length::Fill,
    )
}

fn back_to_edit_button<'a, Message: Clone + 'a>(
    on_press: Message,
    busy: bool,
) -> Element<'a, Message> {
    let mut btn = slot_button(slot_label(t!("← Sửa nháp", "← Edit draft")), ButtonKind::Secondary);
    if !busy {
        btn = btn.on_press(on_press);
    }
    btn.into()
}

/// The Paint step's brush: shades, count, the empty-cells lock and Auto-fill.
pub fn brush_controls<'a, Message: Clone + 'a>(props: BrushProps<Message>) -> Element<'a, Message> {
    let preset_values = [
        0,
        props.level_counts[0],
        props.level_counts[1],
        props.level_counts[2],
        props.level_counts[3],
    ];
    let active = active_preset(props.brush_count, props.level_counts, props.brush_level);

    let mut swatches = row![].spacing(4).align_y(Alignment::Center);
    for (index, value) in preset_values.into_iter().enumerate() {
        let mut btn = pressable(swatch(index, active == Some(index)), ButtonKind::Secondary, None)
            .padding(0)
            .style(|_, _| button::Style::default());
        if !props.busy {
            btn = btn.on_press((props.on_select_brush)(value));
        }
        swatches = swatches.push(btn);
    }
    let swatch_tray = container(swatches)
        .padding(3)
        .style(glass::sub_card_style);

    let on_step_brush = props.on_step_brush;
    let brush_slider: Element<'a, Message> = slider(
        MIN_BRUSH_COUNT..=MAX_BRUSH_COUNT,
        props.brush_count.clamp(MIN_BRUSH_COUNT, MAX_BRUSH_COUNT),
        props.on_set_brush,
    )
    .width(Length::Fill)
    .style(theme::github_slider_style)
    .into();
    let slider_control: Element<'a, Message> = if props.busy {
        // iced's slider has no disabled state: block input with an opaque overlay.
        stack![
            brush_slider,
            opaque(space::Space::new().width(Length::Fill).height(Length::Fill))
        ]
        .width(Length::Fill)
        .into()
    } else {
        mouse_area(brush_slider)
            .on_scroll(move |delta| on_step_brush(wheel_notch(delta)))
            .into()
    };

    let count_box = container(
        text(format!("{}", props.brush_count))
            .font(theme::UI_FONT_MEDIUM)
            .size(11)
            .color(role::LABEL)
            .wrapping(text::Wrapping::None),
    )
    .padding([0, 8])
    .height(Length::Fixed(24.0))
    .align_y(Alignment::Center)
    .style(glass::sub_card_style);

    let only_empty_toggle = check(
        props.only_empty_cells,
        t!("Chỉ tô ô trống", "Empty days only"),
        (!props.busy).then_some(props.on_toggle_only_empty),
    )
    .size(15.0)
    .text_size(12.0)
    .font(theme::UI_FONT);

    let mut autofill_btn = slot_button(slot_label("Auto-fill…"), ButtonKind::Secondary);
    if props.autofill_enabled {
        autofill_btn = autofill_btn.on_press(props.on_open_autofill);
    }

    let caption = |content: String| {
        text(content)
            .font(type_scale::CAPTION.font)
            .size(type_scale::CAPTION.size)
            .color(role::SECONDARY_LABEL)
            .wrapping(text::Wrapping::WordOrGlyph)
    };
    let mut controls = column![
        swatch_tray,
        row![slider_control, count_box]
            .spacing(8)
            .align_y(Alignment::Center),
        caption(brush_caption(props.brush_count, props.level_counts)),
    ]
    .spacing(8)
    .width(Length::Fill);
    if let Some(warning) = warning_line(props.exceeds_max) {
        controls = controls.push(caption(warning));
    }
    controls
        .push(only_empty_toggle)
        .push(autofill_btn)
        .into()
}

/// The draft state machine's action row slots: `(secondary, primary)`.
fn draft_action_slots<'a, Message: Clone + 'a>(
    props: DraftActionProps<'a, Message>,
) -> (Option<Element<'a, Message>>, Element<'a, Message>) {
    let label = next_action_label(&props.next_action);
    match &props.next_action {
        NextAction::PreviewDraft(_) => (
            Some(clear_draft_button(
                props.clear_draft_hold,
                props.on_clear_draft_hold_start,
                props.on_clear_draft_hold_cancel,
                props.busy,
            )),
            next_cta(label, false, props.on_proceed_to_commits, props.busy),
        ),
        NextAction::ExecuteReady(_) => (
            Some(back_to_edit_button(props.on_back_to_edit_draft, props.busy)),
            next_cta(label, true, props.on_execute_commits, props.busy),
        ),
        NextAction::ExecuteBlocked {
            blocker,
            has_preview,
        } => {
            // On Paint the "back to edit" button would lead nowhere, and the large
            // batch confirmation and status reload live on Step 4: point there.
            let on_paint = props.selected_step == StepId::Paint;
            let secondary = if *has_preview && !on_paint {
                back_to_edit_button(props.on_back_to_edit_draft, props.busy)
            } else {
                clear_draft_button(
                    props.clear_draft_hold,
                    props.on_clear_draft_hold_start,
                    props.on_clear_draft_hold_cancel,
                    props.busy,
                )
            };
            let target_step = match blocker {
                ExecuteBlocker::NeedRepoSetup => Some(StepId::Repo),
                ExecuteBlocker::NeedSyncFetch => Some(StepId::Sync),
                ExecuteBlocker::NeedLargeBatchConfirm { .. }
                | ExecuteBlocker::NeedReloadStatus => on_paint.then_some(StepId::Commits),
            };
            let mut guard_btn = slot_button(slot_label(label), ButtonKind::Guard);
            if !props.busy {
                if let Some(step) = target_step {
                    guard_btn = guard_btn.on_press((props.on_select_step)(step));
                }
            }
            (Some(secondary), guard_btn.into())
        }
        NextAction::GoToPush(_) => (
            None,
            next_cta(label, false, props.on_go_to_push, props.busy),
        ),
        NextAction::Hint => (
            None,
            container(
                text(label)
                    .font(type_scale::CAPTION.font)
                    .size(type_scale::CAPTION.size)
                    .color(role::SECONDARY_LABEL)
                    .align_x(Alignment::Center)
                    .wrapping(text::Wrapping::Word),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fixed(ACTION_H))
            .into(),
        ),
    }
}

/// The pinned row of the Paint and Commits steps. The hint is no button, so it spans the
/// row instead of squeezing into the primary slot on the right.
pub fn draft_action_row<'a, Message: Clone + 'a>(
    props: DraftActionProps<'a, Message>,
) -> Element<'a, Message> {
    let is_hint = matches!(props.next_action, NextAction::Hint);
    let (secondary, primary) = draft_action_slots(props);
    if is_hint {
        primary
    } else {
        action_row(secondary, primary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::guide_zone::overlay_harness;
    use crate::views::inspector::{inspector, ACTION_SPACING, PRIMARY_W};
    use crate::views::shell_stage::INSPECTOR_MIN_W;
    use iced::Size;

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        HoldStart,
        HoldCancel,
        Proceed,
        BackToEdit,
        Execute,
        GoToPush,
        SelectStep(StepId),
        Brush(u32),
        Step(i32),
        ToggleOnlyEmpty,
        OpenAutofill,
    }

    /// Close to the action row's content width in the inspector.
    const SIZE: Size = Size::new(300.0, ACTION_H);

    fn row_for(hold: &HoldConfirmState, next_action: NextAction) -> Element<'_, TestMsg> {
        row_on(hold, next_action, StepId::Commits)
    }

    fn row_on(
        hold: &HoldConfirmState,
        next_action: NextAction,
        selected_step: StepId,
    ) -> Element<'_, TestMsg> {
        draft_action_row(DraftActionProps {
            next_action,
            selected_step,
            busy: false,
            clear_draft_hold: hold,
            on_clear_draft_hold_start: TestMsg::HoldStart,
            on_clear_draft_hold_cancel: TestMsg::HoldCancel,
            on_proceed_to_commits: TestMsg::Proceed,
            on_back_to_edit_draft: TestMsg::BackToEdit,
            on_execute_commits: TestMsg::Execute,
            on_go_to_push: TestMsg::GoToPush,
            on_select_step: TestMsg::SelectStep,
        })
    }

    fn brush<'a>(busy: bool) -> Element<'a, TestMsg> {
        brush_controls(BrushProps {
            brush_count: 16,
            level_counts: [16, 32, 48, 63],
            brush_level: 1,
            exceeds_max: Some(63),
            only_empty_cells: false,
            busy,
            autofill_enabled: !busy,
            on_select_brush: TestMsg::Brush,
            on_step_brush: TestMsg::Step,
            on_set_brush: TestMsg::Brush,
            on_toggle_only_empty: TestMsg::ToggleOnlyEmpty,
            on_open_autofill: TestMsg::OpenAutofill,
        })
    }

    fn clicks(action: NextAction) -> Vec<TestMsg> {
        clicks_on(action, StepId::Commits)
    }

    fn clicks_on(action: NextAction, step: StepId) -> Vec<TestMsg> {
        let hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        overlay_harness::click_each(
            row_on(&hold, action, step),
            SIZE,
            overlay_harness::grid(0..300, 0..32),
        )
    }

    fn blocked(blocker: ExecuteBlocker) -> NextAction {
        NextAction::ExecuteBlocked {
            blocker,
            has_preview: true,
        }
    }

    fn large_batch() -> ExecuteBlocker {
        ExecuteBlocker::NeedLargeBatchConfirm {
            total: 540,
            threshold: 500,
        }
    }

    fn base_input() -> NextActionInput {
        NextActionInput {
            planned_commit_total: 0,
            has_matching_preview: false,
            preview_total: 0,
            exceeds_safe_threshold: false,
            safe_threshold: 500,
            confirmed_large_batch: false,
            repo_ready: true,
            status_unconfirmed: false,
            lock_unverified: false,
            ahead_count: 0,
            can_push: false,
        }
    }

    #[test]
    fn resolve_next_action_covers_all_states_and_guards() {
        assert_eq!(resolve_next_action(base_input()), NextAction::Hint);
        assert_eq!(
            next_action_label(&NextAction::Hint),
            "Kéo trên biểu đồ để tô · chuột phải để xóa"
        );

        let editing = NextActionInput {
            planned_commit_total: 4,
            ..base_input()
        };
        assert_eq!(resolve_next_action(editing), NextAction::PreviewDraft(4));
        assert_eq!(
            next_action_label(&NextAction::PreviewDraft(4)),
            "Xem trước 4 commit →"
        );

        let preview_ready = NextActionInput {
            planned_commit_total: 4,
            has_matching_preview: true,
            preview_total: 4,
            ..base_input()
        };
        assert_eq!(
            resolve_next_action(preview_ready),
            NextAction::ExecuteReady(4)
        );
        assert_eq!(
            next_action_label(&NextAction::ExecuteReady(4)),
            "Tạo 4 commit (Local)"
        );

        let need_sync = NextActionInput {
            planned_commit_total: 4,
            lock_unverified: true,
            ..base_input()
        };
        assert_eq!(
            resolve_next_action(need_sync),
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedSyncFetch,
                has_preview: false,
            }
        );
        assert_eq!(
            next_action_label(&NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedSyncFetch,
                has_preview: false,
            }),
            "Fetch biểu đồ (Bước 1)"
        );

        let need_reload = NextActionInput {
            status_unconfirmed: true,
            ..preview_ready
        };
        assert_eq!(
            resolve_next_action(need_reload),
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedReloadStatus,
                has_preview: true,
            }
        );

        let need_repo = NextActionInput {
            repo_ready: false,
            ..preview_ready
        };
        assert_eq!(
            resolve_next_action(need_repo),
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedRepoSetup,
                has_preview: true,
            }
        );

        let large_unconfirmed = NextActionInput {
            planned_commit_total: 540,
            has_matching_preview: true,
            preview_total: 540,
            exceeds_safe_threshold: true,
            confirmed_large_batch: false,
            ..base_input()
        };
        assert_eq!(
            resolve_next_action(large_unconfirmed),
            NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedLargeBatchConfirm {
                    total: 540,
                    threshold: 500,
                },
                has_preview: true,
            }
        );
        assert_eq!(
            next_action_label(&NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedLargeBatchConfirm {
                    total: 540,
                    threshold: 500,
                },
                has_preview: true,
            }),
            "Xác nhận >500 commit trước"
        );
        assert_eq!(
            next_action_label(&NextAction::ExecuteBlocked {
                blocker: ExecuteBlocker::NeedReloadStatus,
                has_preview: true,
            }),
            "Cần tải lại trạng thái"
        );

        let large_confirmed = NextActionInput {
            confirmed_large_batch: true,
            ..large_unconfirmed
        };
        assert_eq!(
            resolve_next_action(large_confirmed),
            NextAction::ExecuteReady(540)
        );

        let push_from_step4 = NextActionInput {
            ahead_count: 2,
            can_push: true,
            ..base_input()
        };
        assert_eq!(
            resolve_next_action(push_from_step4),
            NextAction::GoToPush(2)
        );
        assert_eq!(
            next_action_label(&NextAction::GoToPush(2)),
            "Tiếp tục: Push 2 commit →"
        );
    }

    #[test]
    fn row_emits_proceed_only_for_preview_draft() {
        let with_draft = clicks(NextAction::PreviewDraft(4));
        assert!(with_draft.contains(&TestMsg::Proceed), "got {with_draft:?}");
        assert!(with_draft.contains(&TestMsg::HoldStart), "got {with_draft:?}");

        let hint = clicks(NextAction::Hint);
        assert!(hint.is_empty(), "got {hint:?}");
    }

    #[test]
    fn row_emits_back_and_execute_in_preview_ready_state() {
        let hits = clicks(NextAction::ExecuteReady(1));
        assert!(hits.contains(&TestMsg::BackToEdit), "got {hits:?}");
        assert!(hits.contains(&TestMsg::Execute), "got {hits:?}");
        assert!(!hits.contains(&TestMsg::HoldStart), "Xóa draft must be hidden: {hits:?}");
    }

    #[test]
    fn row_blocks_large_batch_until_confirmed() {
        let hits = clicks(NextAction::ExecuteBlocked {
            blocker: ExecuteBlocker::NeedLargeBatchConfirm {
                total: 540,
                threshold: 500,
            },
            has_preview: true,
        });
        assert!(hits.contains(&TestMsg::BackToEdit), "got {hits:?}");
        assert!(!hits.contains(&TestMsg::Execute), "got {hits:?}");
    }

    #[test]
    fn paint_step_blockers_lead_to_the_commits_step() {
        for blocker in [large_batch(), ExecuteBlocker::NeedReloadStatus] {
            let hits = clicks_on(blocked(blocker.clone()), StepId::Paint);
            assert!(
                hits.contains(&TestMsg::SelectStep(StepId::Commits)),
                "{blocker:?} must lead to Step 4: {hits:?}"
            );
            assert!(
                hits.contains(&TestMsg::HoldStart),
                "{blocker:?} keeps Xóa draft on Paint: {hits:?}"
            );
            assert!(
                !hits.contains(&TestMsg::BackToEdit),
                "{blocker:?}: already on Paint, so no back button: {hits:?}"
            );
        }
    }

    #[test]
    fn commits_step_blockers_stay_inert_and_offer_back_to_edit() {
        for blocker in [large_batch(), ExecuteBlocker::NeedReloadStatus] {
            let hits = clicks_on(blocked(blocker.clone()), StepId::Commits);
            assert!(hits.contains(&TestMsg::BackToEdit), "{blocker:?}: {hits:?}");
            assert!(
                !hits.iter().any(|m| matches!(m, TestMsg::SelectStep(_))),
                "{blocker:?} acts in Step 4 itself: {hits:?}"
            );
            assert!(!hits.contains(&TestMsg::HoldStart), "{blocker:?}: {hits:?}");
        }
    }

    #[test]
    fn row_emits_go_to_push() {
        let pushes = clicks(NextAction::GoToPush(3));
        assert!(pushes.contains(&TestMsg::GoToPush), "got {pushes:?}");
        assert!(!pushes.contains(&TestMsg::Proceed), "got {pushes:?}");
    }

    #[test]
    fn brush_caption_names_presets_and_custom() {
        let levels = [16, 32, 48, 63];
        assert_eq!(brush_caption(0, levels), "commit/ô · Xóa");
        assert_eq!(brush_caption(16, levels), "commit/ô · Nhạt");
        assert_eq!(brush_caption(20, levels), "commit/ô · Vừa (tùy chỉnh)");
        assert_eq!(brush_caption(63, levels), "commit/ô · Rất đậm");
        assert_eq!(brush_caption(70, levels), "commit/ô · Rất đậm (tùy chỉnh)");
    }

    #[test]
    fn step_brush_count_clamps_to_zero_through_fifty() {
        assert_eq!(step_brush_count(0, -1), 0);
        assert_eq!(step_brush_count(4, -1), 3);
        assert_eq!(step_brush_count(4, 1), 5);
        assert_eq!(step_brush_count(50, 1), 50);
        assert_eq!(step_brush_count(99, 0), 50);
    }

    #[test]
    fn active_preset_follows_level() {
        assert_eq!(active_preset(0, [1, 2, 3, 4], 0), Some(0));
        assert_eq!(active_preset(2, [1, 2, 3, 4], 2), Some(2));
        assert_eq!(active_preset(7, [1, 2, 3, 4], 0), None);
    }

    #[test]
    fn exceeds_max_warning_only_above_max() {
        assert_eq!(
            exceeds_max_text(12),
            "Vượt mức cao nhất (12) — các ô khác sẽ nhạt hơn"
        );
        assert_eq!(warning_line(None), None);
        assert_eq!(
            warning_line(Some(12)),
            Some("Vượt mức cao nhất (12) — các ô khác sẽ nhạt hơn".to_string())
        );
    }

    /// The action row's content width in the 320 px and 300 px inspectors: the inspector
    /// minus the panel padding on both sides.
    const ROW_WIDTHS: [f32; 2] = [288.0, 268.0];
    /// Room a label keeps on each side inside its slot, at least the button's padding.
    const LABEL_MARGIN: f32 = 4.0;

    /// Commit counts a label can carry: a typical batch and the widest one (the cap is 5000).
    const COUNTS: [u32; 2] = [540, 5000];

    /// Both steps that show the row, with each count.
    fn step_counts() -> Vec<(StepId, u32)> {
        [StepId::Paint, StepId::Commits]
            .into_iter()
            .flat_map(|step| COUNTS.map(|count| (step, count)))
            .collect()
    }

    /// Every draft state that puts a button in the row, on both steps that show it.
    fn button_states() -> Vec<(NextAction, StepId)> {
        let blockers = [
            large_batch(),
            ExecuteBlocker::NeedRepoSetup,
            ExecuteBlocker::NeedSyncFetch,
            ExecuteBlocker::NeedReloadStatus,
        ];
        let mut states = Vec::new();
        for (step, count) in step_counts() {
            states.push((NextAction::PreviewDraft(count), step));
            states.push((NextAction::ExecuteReady(count), step));
            states.push((NextAction::GoToPush(count), step));
            for blocker in blockers.clone() {
                for has_preview in [true, false] {
                    states.push((
                        NextAction::ExecuteBlocked {
                            blocker: blocker.clone(),
                            has_preview,
                        },
                        step,
                    ));
                }
            }
        }
        states
    }

    fn holding() -> HoldConfirmState {
        let mut hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        hold.start(std::time::Instant::now());
        hold
    }

    #[test]
    fn action_row_keeps_one_height_and_primary_width_across_states() {
        crate::theme::register_bundled_fonts_for_test();
        let hold = HoldConfirmState::new(std::time::Duration::from_secs(1));
        for width in ROW_WIDTHS {
            for (action, step) in button_states() {
                let node = overlay_harness::layout(
                    row_on(&hold, action.clone(), step),
                    Size::new(width, 200.0),
                );
                let state = format!("{action:?} on {step:?} at {width}");
                assert_eq!(node.bounds().height, ACTION_H, "{state}");
                if matches!(action, NextAction::GoToPush(_)) {
                    // A lone button spans the whole row.
                    assert_eq!(node.children().len(), 1, "{state}");
                    let lone = node.children()[0].bounds();
                    assert_eq!((lone.x, lone.width), (0.0, width), "{state}");
                    continue;
                }
                // With two buttons the primary is the same slot in every state.
                let primary = node.children()[1].bounds();
                assert_eq!(primary.width, PRIMARY_W, "{state}");
                assert_eq!(primary.x, width - PRIMARY_W, "{state}");
                let secondary = node.children()[0].bounds();
                assert_eq!(secondary.x, 0.0, "{state}");
                assert_eq!(secondary.width, width - PRIMARY_W - ACTION_SPACING, "{state}");
            }
            let hint = overlay_harness::layout(
                row_for(&hold, NextAction::Hint),
                Size::new(width, 200.0),
            );
            assert_eq!(hint.bounds().height, ACTION_H);
            // One centred line across the whole row, not a wrapped one at its right.
            let line = hint.children()[0].bounds();
            assert!(line.height < 20.0, "the hint wraps at {width}: {line:?}");
            let (left, right) = (line.x, width - line.x - line.width);
            assert!((left - right).abs() <= 1.0, "off centre: {left} / {right}");
        }
    }

    /// Prints every measured label so a report can quote the widths (`--nocapture`).
    #[test]
    fn every_draft_label_fits_its_slot_in_both_inspectors() {
        crate::theme::register_bundled_fonts_for_test();
        for width in ROW_WIDTHS {
            for hold in [
                HoldConfirmState::new(std::time::Duration::from_secs(1)),
                holding(),
            ] {
                for (action, step) in button_states() {
                    let state = format!("{action:?} on {step:?} at {width}");
                    let (node, texts) = overlay_harness::layout_with_texts(
                        row_on(&hold, action.clone(), step),
                        Size::new(width, 200.0),
                    );
                    let slots: Vec<_> = node.children().iter().map(|n| n.bounds()).collect();
                    let primary_slot = *slots.last().expect("a slot");
                    let find = |label: &str| {
                        texts
                            .iter()
                            .find(|(_, text)| text == label)
                            .map(|(bounds, _)| *bounds)
                    };

                    let label = next_action_label(&action);
                    let text = find(&label).unwrap_or_else(|| panic!("{state}: no {label:?}"));
                    assert!(text.height < 20.0, "{state}: {label:?} wraps: {text:?}");
                    // The check icon and its gap sit left of the text.
                    let icon = if matches!(action, NextAction::ExecuteReady(_)) {
                        14.0 + 6.0
                    } else {
                        0.0
                    };
                    let (left, right) = (
                        text.x - icon - primary_slot.x,
                        primary_slot.x + primary_slot.width - text.x - text.width,
                    );
                    eprintln!(
                        "width {width}: {label:?} text {:.1} px in slot {:.1} px (margins {left:.1}/{right:.1})",
                        text.width + icon,
                        primary_slot.width
                    );
                    assert!(
                        left >= LABEL_MARGIN && right >= LABEL_MARGIN,
                        "{state}: {label:?} is cramped or clipped in its slot: {left:.1}/{right:.1}"
                    );

                    if slots.len() == 1 {
                        continue;
                    }
                    let secondary_slot = slots[0];
                    if let Some(text) = find("← Sửa nháp") {
                        assert!(text.height < 20.0, "{state}: wraps: {text:?}");
                        let (left, right) = (
                            text.x - secondary_slot.x,
                            secondary_slot.x + secondary_slot.width - text.x - text.width,
                        );
                        eprintln!(
                            "width {width}: \"← Sửa nháp\" text {:.1} px in slot {:.1} px",
                            text.width, secondary_slot.width
                        );
                        assert!(
                            left >= LABEL_MARGIN && right >= LABEL_MARGIN,
                            "{state}: back label cramped: {left:.1}/{right:.1}"
                        );
                    } else {
                        // The hold button: what it needs to show either label in full.
                        let shrunk = hold_confirm_button(
                            HoldConfirmButton::new(
                                &hold,
                                "Xóa draft",
                                "Đang xóa…",
                                TestMsg::HoldStart,
                                TestMsg::HoldCancel,
                            )
                            .height(ACTION_H),
                            Length::Shrink,
                        );
                        let needed = overlay_harness::layout(shrunk, Size::new(300.0, ACTION_H))
                            .bounds()
                            .width;
                        eprintln!(
                            "width {width}: hold \"Xóa draft\"/\"Đang xóa…\" needs {needed:.1} px in slot {:.1} px",
                            secondary_slot.width
                        );
                        assert!(
                            secondary_slot.width >= needed,
                            "{state}: hold needs {needed}, slot is {}",
                            secondary_slot.width
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn holding_clear_draft_fits_the_secondary_slot_in_the_narrow_inspector() {
        crate::theme::register_bundled_fonts_for_test();
        let hold = holding();

        // What the button needs to show either of its labels in full.
        let shrunk = hold_confirm_button(
            HoldConfirmButton::new(
                &hold,
                "Xóa draft",
                "Đang xóa…",
                TestMsg::HoldStart,
                TestMsg::HoldCancel,
            )
            .height(ACTION_H),
            Length::Shrink,
        );
        let needed = overlay_harness::layout(shrunk, Size::new(300.0, ACTION_H))
            .bounds()
            .width;

        let view = inspector(
            "Title",
            "Help",
            1.0,
            space::Space::new().into(),
            row_for(&hold, NextAction::PreviewDraft(540)),
        );
        let node = overlay_harness::layout(view, Size::new(INSPECTOR_MIN_W, 600.0));
        // Inspector column -> actions container -> row -> the two slots.
        let row = &node.children()[3].children()[0];
        let secondary = row.children()[0].bounds();
        let primary = row.children()[1].bounds();
        assert!(secondary.width >= needed, "{} < {needed}", secondary.width);
        assert_eq!(primary.width, PRIMARY_W);
    }

    #[test]
    fn brush_controls_fit_the_inspector_and_publish_unless_busy() {
        crate::theme::register_bundled_fonts_for_test();
        // The inspector body at its 300 px size.
        let size = Size::new(268.0, 400.0);
        let node = overlay_harness::layout(brush(false), size);
        assert!(node.bounds().width <= size.width, "{:?}", node.bounds());

        let area = overlay_harness::grid(0..268, 0..400);
        let hits = overlay_harness::click_each(brush(false), size, area.clone());
        for expected in [TestMsg::ToggleOnlyEmpty, TestMsg::OpenAutofill, TestMsg::Brush(16)] {
            assert!(hits.contains(&expected), "missing {expected:?}");
        }
        let busy = overlay_harness::click_each(brush(true), size, area);
        assert!(busy.is_empty(), "got {busy:?}");
    }
}
