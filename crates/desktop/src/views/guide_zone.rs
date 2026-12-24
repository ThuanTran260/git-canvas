use git_canvas_core::t;
use git_canvas_core::models::{GitHubAccountStatus, RepoStatus};
use git_canvas_core::workflow::{RepoFocusTarget, StepId, TargetRepoMeta};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::widget::{
    button, column, container, mouse_area, opaque, row, scrollable, space, text,
};
use iced::{
    Alignment, Background, Border, Element, Event, Length, Padding, Rectangle, Renderer,
    Size, Theme, Vector,
};

use crate::anim::AnimState;
use crate::glass;
use crate::icons::{self, IconKind};
use crate::theme::{self, radii, role};
use crate::widgets::overlay::{inert, SWALLOWS_FROM};
use crate::widgets::switch::switch;
use crate::widgets::wave_link::scroll_tracked;
use crate::widgets::pressable::{pressable, ButtonKind};
use crate::widgets::selection_bar::{selection_list, Axis};
use crate::views::target_repo_card::{target_repo_card, TargetRepoCardProps};

pub const DRAWER_WIDTH_PX: f32 = 360.0;
/// At or below this eased progress the drawer is not drawn at all.
const DRAWER_HIDDEN_PROGRESS: f32 = 0.002;
const STEP_BADGE_PX: f32 = 20.0;
const KEYCAP_COLUMN_PX: f32 = 112.0;

/// Heatmap interactions listed in the Guide tab: keycap label, then what it does.
fn shortcuts() -> [(&'static str, &'static str); 6] {
    [
        (t!("Chuột trái", "Left button"), t!("Tô nháp, kéo để tô liên tục", "Paint the draft, drag to keep painting")),
        (t!("Chuột phải", "Right button"), t!("Xóa nháp của ô", "Clear the draft of a day")),
        (t!("Shift + cuộn", "Shift + wheel"), t!("Chỉnh số commit của ô", "Change the commits of a day")),
        (t!("Ctrl + cuộn", "Ctrl + wheel"), t!("Đổi cỡ cọ", "Change the brush")),
        ("← ↑ → ↓", t!("Di chuyển giữa các ô", "Move between days")),
        ("Space / Enter", t!("Tô ô đang chọn", "Paint the selected day")),
    ]
}

/// Which drawer is open: the repo target card or the step guide. Shared by the sidebar rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerTab {
    Repo,
    Guide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepGuide {
    pub step_label: &'static str,
    pub title: &'static str,
    pub explanation: &'static str,
    pub next_tip: &'static str,
}

pub fn step_guide(step: StepId) -> StepGuide {
    match step {
        StepId::Sync => StepGuide {
            step_label: t!("Hướng dẫn bước 1/5", "Guide, step 1/5"),
            title: t!("Đồng bộ biểu đồ GitHub", "Sync the GitHub graph"),
            explanation: t!(
                "Tải contribution graph hiện tại từ GitHub để khóa các ô đã có commit thật và tránh tô đè ngoài ý muốn. Bạn có thể dùng GitHub CLI, chế độ Public hoặc PAT chỉ giữ trong RAM.",
                "Load your current contribution graph from GitHub, so days that already have commits are locked and not painted over by accident. You can use GitHub CLI, Public mode, or a PAT that is kept in memory only."
            ),
            next_tip: t!(
                "Tiếp theo: kiểm tra hoặc chọn repository đích ở Bước 2.",
                "Next: check or choose the target repository in Step 2."
            ),
        },
        StepId::Repo => StepGuide {
            step_label: t!("Hướng dẫn bước 2/5", "Guide, step 2/5"),
            title: t!("Chọn & kiểm tra Repo đích", "Choose & check the target repo"),
            explanation: t!(
                "Chọn một git repository riêng biệt chỉ dùng cho contribution để mọi thao tác tạo/hoàn tác commit luôn an toàn. Đối chiếu git user.email trùng với email GitHub để các ô xanh hiển thị đúng.",
                "Choose a separate git repository used only for contributions, so creating and undoing commits is always safe. Make sure git user.email matches your GitHub email, so the days turn green."
            ),
            next_tip: t!(
                "Tiếp theo: tô trực tiếp trên biểu đồ hoặc dùng Auto-fill ở Bước 3.",
                "Next: paint on the graph or use Auto-fill in Step 3."
            ),
        },
        StepId::Paint => StepGuide {
            step_label: t!("Hướng dẫn bước 3/5", "Guide, step 3/5"),
            title: t!("Tô heatmap & Auto-fill", "Paint the graph & Auto-fill"),
            explanation: t!(
                "Nhấp hoặc kéo chuột trái để tô số commit nháp theo mức cọ đang chọn, nhấp chuột phải để xóa ô. Khi focus vào bảng, bạn có thể dùng phím mũi tên và Space/Enter để chỉnh từng ngày.",
                "Click or drag with the left button to paint draft commits at the brush level, and right-click to clear a day. When the graph has focus, use the arrow keys and Space/Enter to change single days."
            ),
            next_tip: t!(
                "Tiếp theo: xem trước dry-run và tạo commit cục bộ ở Bước 4.",
                "Next: preview the dry run and create local commits in Step 4."
            ),
        },
        StepId::Commits => StepGuide {
            step_label: t!("Hướng dẫn bước 4/5", "Guide, step 4/5"),
            title: t!("Tạo Commit cục bộ", "Create local commits"),
            explanation: t!(
                "Thiết lập khung giờ và mẫu message, sau đó chạy dry-run để kiểm tra tổng số commit trước khi ghi vào repo. Mỗi đợt commit đều lưu lịch sử để bạn có thể Undo an toàn nếu chưa push.",
                "Set the hours and message templates, then do a dry run to check the number of commits before they are written. Every batch is recorded, so you can safely undo it as long as it has not been pushed."
            ),
            next_tip: t!(
                "Tiếp theo: kiểm tra số commit chờ push và đẩy lên GitHub ở Bước 5.",
                "Next: check the waiting commits and push them to GitHub in Step 5."
            ),
        },
        StepId::Push => StepGuide {
            step_label: t!("Hướng dẫn bước 5/5", "Guide, step 5/5"),
            title: t!("Push lên GitHub", "Push to GitHub"),
            explanation: t!(
                "Kiểm tra lại remote origin và số commit đang chờ ở tab Repo đích. Giữ nút xác nhận để push an toàn qua 4 lớp bảo vệ lên GitHub.",
                "Check the remote origin and the number of waiting commits in the Target repo tab. Hold the button to push to GitHub safely, behind 4 checks."
            ),
            next_tip: t!(
                "Sau khi push xong, quay lại Bước 1 để làm mới và xem biểu đồ mới.",
                "After the push, go back to Step 1 to refresh and see the new graph."
            ),
        },
    }
}

#[derive(Clone)]
pub struct DrawerOverlayProps<'a, Message> {
    pub active_tab: DrawerTab,
    pub selected_step_id: StepId,
    pub status: Option<&'a RepoStatus>,
    pub meta: TargetRepoMeta,
    pub account: Option<&'a GitHubAccountStatus>,
    pub anim: &'a AnimState,
    pub is_pushing: bool,
    pub on_select_tab: fn(DrawerTab) -> Message,
    pub on_close: Message,
    pub on_toggle_reduced_motion: Message,
    /// "Nền chuyển động": whether the glass drifts.
    pub motion_background: bool,
    /// False without a real GPU: the glass stands still and the switch is locked.
    pub motion_background_available: bool,
    pub on_toggle_motion_background: Message,
    pub on_focus_repo: fn(RepoFocusTarget) -> Message,
    pub on_open_external_url: fn(String) -> Message,
    pub on_show_licenses: Message,
}

/// The slide-over drawer layer, laid out over the whole window.
///
/// The dimmed backdrop and drawer panel swallow every mouse and wheel event. Returns `None` while
/// the drawer is fully closed.
pub fn drawer_overlay<'a, Message: Clone + 'a>(
    props: DrawerOverlayProps<'a, Message>,
) -> Option<Element<'a, Message>> {
    if !props.anim.is_drawer_visible() {
        return None;
    }
    let progress = props.anim.drawer_eased().clamp(0.0, 1.0);
    if progress <= DRAWER_HIDDEN_PROGRESS {
        return None;
    }

    let backdrop = mouse_area(
        container(space().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(role::SCRIM.scale_alpha(
                    0.56 * progress,
                ))),
                ..container::Style::default()
            }),
    )
    .on_press(props.on_close.clone());

    // A tab switch glides the content sideways while the drawer header stays put.
    let offset = props.anim.drawer_content_offset_px();
    let tab_body = match props.active_tab {
        DrawerTab::Repo => repo_tab(&props),
        DrawerTab::Guide => guide_tab(&props),
    };
    let content_slot = container(tab_body)
        .padding(Padding {
            left: offset.max(0.0),
            right: (-offset).max(0.0),
            ..Padding::ZERO
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true);

    let left_border = container(space().width(Length::Fixed(1.0)).height(Length::Fill))
        .height(Length::Fill)
        .style(glass::hairline_style);
    let panel_body = container(column![drawer_header(&props), content_slot].spacing(12))
        .padding(14)
        .width(Length::Fill)
        .height(Length::Fill);
    let drawer_inner = container(row![left_border, panel_body])
        .width(Length::Fixed(DRAWER_WIDTH_PX))
        .height(Length::Fill)
        .style(glass::drawer_panel_style(progress));

    let clipped_slot = Element::new(PanelSlot {
        panel: drawer_inner.into(),
        panel_width: DRAWER_WIDTH_PX,
        visible_width: (DRAWER_WIDTH_PX * progress).max(1.0),
    });

    // No mouse button or wheel event may reach the layout underneath the drawer.
    let blocking = opaque(
        row![backdrop, clipped_slot]
            .width(Length::Fill)
            .height(Length::Fill),
    );

    // On its way out it is still drawn and does nothing: clicks on it are swallowed, so the
    // second press of a double click cannot land on the workspace, until it is nearly gone.
    let closing = props.anim.drawer.target() == 0.0;
    Some(inert(blocking, closing, progress >= SWALLOWS_FROM))
}

/// Segmented `Repo đích` / `Hướng dẫn` tabs and the close button.
fn drawer_header<'a, Message: Clone + 'a>(
    props: &DrawerOverlayProps<'a, Message>,
) -> Element<'a, Message> {
    let tabs = container(selection_list(
        vec![
            drawer_tab_button(t!("Repo đích", "Target repo"), DrawerTab::Repo, props),
            drawer_tab_button(t!("Hướng dẫn", "Guide"), DrawerTab::Guide, props),
        ],
        tab_selection(props.active_tab),
        Axis::Horizontal,
        2.0,
        props.anim.reduced_motion,
        glass::drawer_tab_bar(),
    ))
    .padding(2)
    .style(|theme| {
        let s = glass::sub_card_style(theme);
        container::Style {
            border: Border {
                radius: 8.0.into(),
                ..s.border
            },
            ..s
        }
    });

    let close = pressable(
        row![
            icons::icon(IconKind::Close, 12.0, role::SECONDARY_LABEL),
            text(t!("Đóng", "Close")).size(12),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
        ButtonKind::Secondary,
        Some(props.on_close.clone()),
    )
    .padding([5, 10]);

    row![tabs, space::horizontal(), close]
        .align_y(Alignment::Center)
        .into()
}

/// Index of the tab the selection bar rests on.
fn tab_selection(active: DrawerTab) -> Option<usize> {
    [DrawerTab::Repo, DrawerTab::Guide]
        .iter()
        .position(|tab| *tab == active)
}

fn drawer_tab_button<'a, Message: Clone + 'a>(
    label: &'a str,
    tab: DrawerTab,
    props: &DrawerOverlayProps<'a, Message>,
) -> Element<'a, Message> {
    let selected = props.active_tab == tab;
    pressable(
        text(label).size(12),
        ButtonKind::Segment,
        Some((props.on_select_tab)(tab)),
    )
        .padding([5, 12])
        .style(move |_theme, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            if selected {
                // The sliding bar under the tabs is the raised fill.
                button::Style {
                    background: None,
                    text_color: role::LABEL,
                    border: Border {
                        radius: radii::CONTROL.into(),
                        ..Border::default()
                    },
                    snap: true,
                    ..button::Style::default()
                }
            } else {
                button::Style {
                    background: None,
                    text_color: if hovered {
                        role::LABEL
                    } else {
                        role::SECONDARY_LABEL
                    },
                    border: Border {
                        radius: 6.0.into(),
                        ..Border::default()
                    },
                    ..button::Style::default()
                }
            }
        })
        .into()
}

fn repo_tab<'a, Message: Clone + 'a>(props: &DrawerOverlayProps<'a, Message>) -> Element<'a, Message> {
    let card = target_repo_card(TargetRepoCardProps {
        status: props.status,
        meta: &props.meta,
        account: props.account,
        anim: props.anim,
        is_pushing: props.is_pushing,
        on_focus_repo: Box::new(props.on_focus_repo),
        on_open_external_url: Box::new(props.on_open_external_url),
    });
    scroll_tracked(
        scrollable(
            container(card)
                .padding(Padding {
                    right: 8.0,
                    ..Padding::ZERO
                })
                .width(Length::Fill),
        )
        .height(Length::Fill)
        .style(glass::scrollable_style),
    )
}

/// Step guide, shortcuts and the licenses line scroll; the switches stay pinned at the bottom.
fn guide_tab<'a, Message: Clone + 'a>(props: &DrawerOverlayProps<'a, Message>) -> Element<'a, Message> {
    let body = scrollable(
        container(
            column![
                step_stepper(props.selected_step_id),
                shortcuts_card(),
                licenses_line(props.on_show_licenses.clone()),
            ]
            .spacing(14)
            .width(Length::Fill),
        )
        .padding(Padding {
            right: 8.0,
            ..Padding::ZERO
        })
        .width(Length::Fill),
    )
    .height(Length::Fill)
    .style(glass::scrollable_style);

    column![
        scroll_tracked(body),
        column![
            switch_row(
                IconKind::MagicWand,
                t!("Nền chuyển động", "Moving background"),
                if props.motion_background_available {
                    t!(
                        "Cho kính trôi chậm; tắt để nền đứng yên",
                        "Lets the glass drift slowly; off keeps it still"
                    )
                } else {
                    t!(
                        "Cần card đồ họa; máy này dùng nền tĩnh",
                        "Needs a graphics card; this PC uses a still one"
                    )
                },
                props.motion_background && props.motion_background_available,
                props
                    .motion_background_available
                    .then(|| props.on_toggle_motion_background.clone()),
            ),
            switch_row(
                IconKind::ReducedMotion,
                t!("Giảm chuyển động", "Reduce motion"),
                t!(
                    "Tắt hiệu ứng trượt, mờ dần và đếm số",
                    "Turns off slides, fades and counting numbers"
                ),
                props.anim.reduced_motion,
                Some(props.on_toggle_reduced_motion.clone()),
            ),
        ]
        .spacing(8),
    ]
    .spacing(12)
    .height(Length::Fill)
    .into()
}

/// The five steps as a vertical stepper: the current step is expanded, the others show
/// their title only.
fn step_stepper<'a, Message: 'a>(selected: StepId) -> Element<'a, Message> {
    let steps = StepId::all();
    let last = steps.len() - 1;
    let mut list = column![text(step_guide(selected).step_label)
        .size(11)
        .color(glass::accent_text())]
    .spacing(10);

    for (index, step) in steps.into_iter().enumerate() {
        let current = step == selected;
        let guide = step_guide(step);

        let mut rail = column![step_badge(step, current)]
            .spacing(4)
            .width(Length::Fixed(STEP_BADGE_PX))
            .height(Length::Fill)
            .align_x(Alignment::Center);
        if index < last {
            rail = rail.push(
                container(space().width(Length::Fixed(1.0)).height(Length::Fill))
                    .height(Length::Fill)
                    .style(glass::hairline_style),
            );
        }

        let body: Element<'a, Message> = if current {
            column![
                text(guide.title).size(13).color(role::LABEL),
                text(guide.explanation).size(12).color(role::SECONDARY_LABEL),
                next_tip_box(guide.next_tip),
            ]
            .spacing(6)
            .into()
        } else {
            text(guide.title).size(12).color(role::SECONDARY_LABEL).into()
        };

        list = list.push(
            row![
                rail,
                container(body)
                    .padding(Padding {
                        top: 1.0,
                        bottom: if index < last { 6.0 } else { 0.0 },
                        ..Padding::ZERO
                    })
                    .width(Length::Fill),
            ]
            .spacing(10),
        );
    }

    container(list)
        .padding(14)
        .width(Length::Fill)
        .style(glass::card_style)
        .into()
}

fn step_badge<'a, Message: 'a>(step: StepId, current: bool) -> Element<'a, Message> {
    let (fill, edge, label) = if current {
        (role::PRIMARY, role::PRIMARY, role::BACKDROP_BASE)
    } else {
        (role::CONTROL_SOLID, role::BORDER_SOLID, role::SECONDARY_LABEL)
    };
    container(text(step.as_u8().to_string()).size(11).color(label))
        .width(Length::Fixed(STEP_BADGE_PX))
        .height(Length::Fixed(STEP_BADGE_PX))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                color: edge,
                width: 1.0,
                radius: (STEP_BADGE_PX / 2.0).into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn next_tip_box<'a, Message: 'a>(tip: &'a str) -> Element<'a, Message> {
    container(
        text(tip)
            .size(11)
            .color(glass::accent_text())
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(glass::banner_style(role::PRIMARY))
    .into()
}

fn keycap<'a, Message: 'a>(label: &'a str) -> Element<'a, Message> {
    container(
        text(label)
            .font(theme::UI_FONT_MEDIUM)
            .size(11)
            .color(role::LABEL),
    )
    .padding([1, 6])
    .style(|theme| {
        let s = glass::elevated_panel_style(theme);
        container::Style {
            border: Border {
                radius: 4.0.into(),
                ..s.border
            },
            ..s
        }
    })
    .into()
}

fn shortcuts_card<'a, Message: 'a>() -> Element<'a, Message> {
    let mut list = column![text(t!("Phím tắt trên biểu đồ", "Shortcuts on the graph"))
        .size(11)
        .color(role::SECONDARY_LABEL)]
    .spacing(8);
    for (keys, action) in shortcuts() {
        list = list.push(
            row![
                container(keycap(keys)).width(Length::Fixed(KEYCAP_COLUMN_PX)),
                text(action)
                    .size(12)
                    .color(role::SECONDARY_LABEL)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }
    container(list)
        .padding(14)
        .width(Length::Fill)
        .style(glass::card_style)
        .into()
}

/// Opens the license texts of the app and of everything in it.
fn licenses_line<'a, Message: Clone + 'a>(on_press: Message) -> Element<'a, Message> {
    pressable(
        text(t!("Giấy phép ↗", "Licenses ↗")).size(11).color(role::SECONDARY_LABEL),
        ButtonKind::Row,
        Some(on_press),
    )
    .padding([6, 14])
    .width(Length::Fill)
    .into()
}

/// A card with an icon, a title and a line under it, and a switch.
fn switch_row<'a, Message: Clone + 'a>(
    icon: IconKind,
    title: &'static str,
    detail: &'static str,
    enabled: bool,
    // `None` locks the switch.
    on_toggle: Option<Message>,
) -> Element<'a, Message> {
    let labels = column![
        text(title).size(13).color(role::LABEL),
        text(detail).size(11).color(role::SECONDARY_LABEL),
    ]
    .spacing(2)
    .width(Length::Fill);

    container(
        row![
            icons::icon(icon, 16.0, role::SECONDARY_LABEL),
            labels,
            switch(enabled, on_toggle).size(18.0),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([10, 12])
    .width(Length::Fill)
    .style(glass::card_style)
    .into()
}

/// Shows the left `visible_width` of a panel that is always laid out `panel_width` wide.
///
/// iced clamps a child's fixed width to its parent's limits, so a narrow clipped container
/// would squeeze the panel and re-wrap its text on every frame of the slide. The panel is
/// clipped at the slot's right edge only, so its shadow still falls on the backdrop.
struct PanelSlot<'a, Message> {
    panel: Element<'a, Message>,
    panel_width: f32,
    visible_width: f32,
}

/// The cursor as the panel sees it: gone over the part of the panel that is clipped away.
fn clipped_cursor(slot: Rectangle, cursor: mouse::Cursor) -> mouse::Cursor {
    match cursor {
        mouse::Cursor::Available(at) | mouse::Cursor::Levitating(at)
            if at.x > slot.x + slot.width =>
        {
            mouse::Cursor::Unavailable
        }
        _ => cursor,
    }
}

/// Everything left of the slot's right edge inside `viewport`.
fn clip_right_of(slot: Rectangle, viewport: &Rectangle) -> Rectangle {
    Rectangle {
        width: (slot.x + slot.width - viewport.x).clamp(0.0, viewport.width),
        ..*viewport
    }
}

impl<Message> Widget<Message, Theme, Renderer> for PanelSlot<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.panel)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.panel));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.visible_width), Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let limits = limits
            .width(Length::Fixed(self.visible_width))
            .height(Length::Fill);
        let height = limits.max().height;
        let panel_limits = layout::Limits::new(
            Size::new(self.panel_width, 0.0),
            Size::new(self.panel_width, height),
        );
        let panel = self
            .panel
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &panel_limits);
        let size = limits.resolve(Length::Fixed(self.visible_width), Length::Fill, panel.size());
        layout::Node::with_children(size, vec![panel])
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
        let slot = layout.bounds();
        let clip = clip_right_of(slot, viewport);
        let Some(panel_layout) = layout.children().next() else {
            return;
        };
        renderer.with_layer(clip, |renderer| {
            self.panel.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                panel_layout,
                clipped_cursor(slot, cursor),
                &clip,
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
        if let Some(panel_layout) = layout.children().next() {
            self.panel
                .as_widget_mut()
                .operate(&mut tree.children[0], panel_layout, renderer, operation);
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
        let slot = layout.bounds();
        if let Some(panel_layout) = layout.children().next() {
            self.panel.as_widget_mut().update(
                &mut tree.children[0],
                event,
                panel_layout,
                clipped_cursor(slot, cursor),
                renderer,
                clipboard,
                shell,
                &clip_right_of(slot, viewport),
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
        let slot = layout.bounds();
        layout.children().next().map_or(mouse::Interaction::None, |panel_layout| {
            self.panel.as_widget().mouse_interaction(
                &tree.children[0],
                panel_layout,
                clipped_cursor(slot, cursor),
                &clip_right_of(slot, viewport),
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
        let panel_layout = layout.children().next()?;
        self.panel.as_widget_mut().overlay(
            &mut tree.children[0],
            panel_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Headless event dispatch used to verify that overlays block the layers below.
#[cfg(test)]
pub(crate) mod overlay_harness {
    use iced::{mouse, Element, Event, Point, Size};
    use iced_runtime::core::layout::{Limits, Node};
    use iced_runtime::core::widget::Tree;
    use iced_runtime::user_interface::{Cache, UserInterface};

    pub(crate) const BUTTONS: [mouse::Button; 3] = [
        mouse::Button::Left,
        mouse::Button::Right,
        mouse::Button::Middle,
    ];

    /// Messages published when `button` is pressed at `at`.
    pub(crate) fn press<Message>(
        view: Element<'_, Message>,
        size: Size,
        at: Point,
        button: mouse::Button,
    ) -> Vec<Message> {
        let events = [Event::Mouse(mouse::Event::ButtonPressed(button))];
        dispatch(view, size, [at], &events)
    }

    /// Messages published by a full left click at each of `points`, in order.
    pub(crate) fn click_each<Message>(
        view: Element<'_, Message>,
        size: Size,
        points: impl IntoIterator<Item = Point>,
    ) -> Vec<Message> {
        let events = [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ];
        dispatch(view, size, points, &events)
    }

    /// Points covering the given area, dense enough to hit any button in it.
    pub(crate) fn grid(x: std::ops::Range<u16>, y: std::ops::Range<u16>) -> Vec<Point> {
        y.step_by(8)
            .flat_map(|py| {
                x.clone()
                    .step_by(8)
                    .map(move |px| Point::new(f32::from(px), f32::from(py)))
            })
            .collect()
    }

    /// The layout tree of `view` laid out at `size`.
    pub(crate) fn layout<Message>(mut view: Element<'_, Message>, size: Size) -> Node {
        let renderer = renderer();
        let mut tree = Tree::new(view.as_widget());
        view.as_widget_mut()
            .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size))
    }

    /// Every text the view shows, with its laid-out bounds.
    #[derive(Default)]
    struct Texts(Vec<(iced::Rectangle, String)>);

    impl iced::advanced::widget::Operation for Texts {
        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
        ) {
            operate(self);
        }

        fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: iced::Rectangle, text: &str) {
            self.0.push((bounds, text.to_string()));
        }
    }

    /// The layout tree of `view` at `size` and each text in it, measured by the real
    /// text engine. Fonts must be registered first (`register_bundled_fonts_for_test`).
    pub(crate) fn layout_with_texts<Message>(
        mut view: Element<'_, Message>,
        size: Size,
    ) -> (Node, Vec<(iced::Rectangle, String)>) {
        let renderer = renderer();
        let mut tree = Tree::new(view.as_widget());
        let node = view
            .as_widget_mut()
            .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        let mut texts = Texts::default();
        view.as_widget_mut().operate(
            &mut tree,
            iced::advanced::Layout::new(&node),
            &renderer,
            &mut texts,
        );
        (node, texts.0)
    }

    /// Messages published by one wheel notch over `at`.
    pub(crate) fn scroll<Message>(
        view: Element<'_, Message>,
        size: Size,
        at: Point,
    ) -> Vec<Message> {
        let delta = mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 };
        let events = [Event::Mouse(mouse::Event::WheelScrolled { delta })];
        dispatch(view, size, [at], &events)
    }

    fn renderer() -> iced::Renderer {
        crate::theme::test_renderer(16.0)
    }

    fn dispatch<Message>(
        view: Element<'_, Message>,
        size: Size,
        points: impl IntoIterator<Item = Point>,
        events: &[Event],
    ) -> Vec<Message> {
        let mut renderer = renderer();
        let mut ui = UserInterface::build(view, size, Cache::new(), &mut renderer);
        let mut clipboard = iced_runtime::core::clipboard::Null;
        let mut messages = Vec::new();
        for at in points {
            let _ = ui.update(
                events,
                mouse::Cursor::Available(at),
                &mut renderer,
                &mut clipboard,
                &mut messages,
            );
        }
        messages
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{Progress, OPEN_STIFFNESS};
    use iced::widget::Stack;
    use iced::{Element, Point, Size};

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Under,
        Close,
        SelectTab(DrawerTab),
        ToggleReducedMotion,
        ToggleMotionBackground,
        Focus,
        Url,
        Licenses,
    }

    const SIZE: Size = Size::new(1000.0, 800.0);

    /// A drawer opening toward fully open, frozen at `progress`.
    fn anim_at(progress: f32) -> AnimState {
        let mut drawer = Progress::new(progress, OPEN_STIFFNESS);
        drawer.aim(1.0);
        AnimState {
            drawer,
            ..AnimState::default()
        }
    }

    fn props(anim: &AnimState, tab: DrawerTab) -> DrawerOverlayProps<'_, TestMsg> {
        DrawerOverlayProps {
            active_tab: tab,
            selected_step_id: StepId::Push,
            status: None,
            meta: git_canvas_core::workflow::resolve_target_repo_meta(None, &[]),
            account: None,
            anim,
            is_pushing: false,
            on_select_tab: TestMsg::SelectTab,
            on_close: TestMsg::Close,
            on_toggle_reduced_motion: TestMsg::ToggleReducedMotion,
            motion_background: true,
            motion_background_available: true,
            on_toggle_motion_background: TestMsg::ToggleMotionBackground,
            on_focus_repo: |_| TestMsg::Focus,
            on_open_external_url: |_| TestMsg::Url,
            on_show_licenses: TestMsg::Licenses,
        }
    }

    /// The drawer layer stacked over a layer that reports every press as `Under`.
    fn drawer_over_under(anim: &AnimState, tab: DrawerTab) -> Element<'_, TestMsg> {
        let under = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(TestMsg::Under)
            .on_right_press(TestMsg::Under)
            .on_middle_press(TestMsg::Under)
            .on_scroll(|_| TestMsg::Under);
        let drawer = drawer_overlay(props(anim, tab)).expect("an open drawer renders");
        Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(under)
            .push(drawer)
            .into()
    }

    /// A drawer on its way out with `left` of the way still to go, over one button that fills
    /// the window.
    fn closing_over_a_button<'a>(anim: &'a AnimState) -> Element<'a, TestMsg> {
        let below = iced::widget::button(space::Space::new().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press(TestMsg::Under);
        Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(mouse_area(below).on_release(TestMsg::Under).on_scroll(|_| TestMsg::Under))
            .push(drawer_overlay(props(anim, DrawerTab::Repo)).expect("still drawn"))
            .into()
    }

    fn closing_at(left: f32) -> AnimState {
        let mut drawer = Progress::new(left, OPEN_STIFFNESS);
        drawer.aim(0.0);
        AnimState {
            drawer,
            ..AnimState::default()
        }
    }

    #[test]
    fn a_nearly_gone_drawer_lets_clicks_through_but_keeps_what_it_swallowed() {
        use crate::widgets::test_rig::Rig;
        use iced::mouse::{Button, Event as Mouse, ScrollDelta};
        use iced::{touch, Event};

        let down = Event::Mouse(Mouse::ButtonPressed(Button::Left));
        let up = Event::Mouse(Mouse::ButtonReleased(Button::Left));
        let wheel = Event::Mouse(Mouse::WheelScrolled {
            delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
        });
        let (much, little) = (closing_at(0.12), closing_at(0.08));
        // The dimmed backdrop, and the sliver of the panel that is still on screen.
        for x in [100.0, SIZE.width - 10.0] {
            let mut rig = Rig::new(SIZE.width, SIZE.height);
            rig.point(x, 400.0);
            let click = [down.clone(), up.clone()];
            let (held, _) = rig.send(closing_over_a_button(&much), &click);
            assert_eq!(held, vec![], "click at {x}, 0.12");
            let (held, _) = rig.send(closing_over_a_button(&much), std::slice::from_ref(&wheel));
            assert_eq!(held, vec![], "wheel at {x}, 0.12");
            let finger = touch::Finger(1);
            let position = Point::new(x, 400.0);
            let tap = [
                Event::Touch(touch::Event::FingerPressed { id: finger, position }),
                Event::Touch(touch::Event::FingerLifted { id: finger, position }),
            ];
            let (held, _) = rig.send(closing_over_a_button(&much), &tap);
            assert_eq!(held, vec![], "tap at {x}, 0.12");

            let (through, _) = rig.send(closing_over_a_button(&little), &click);
            assert_eq!(through, vec![TestMsg::Under], "click at {x}, 0.08");
            let (through, _) = rig.send(closing_over_a_button(&little), std::slice::from_ref(&wheel));
            assert_eq!(through, vec![TestMsg::Under], "wheel at {x}, 0.08");

            let (held, _) = rig.send(closing_over_a_button(&much), std::slice::from_ref(&down));
            assert_eq!(held, vec![]);
            let (held, _) = rig.send(closing_over_a_button(&little), std::slice::from_ref(&up));
            assert_eq!(held, vec![], "the release of a swallowed press, at {x}");
        }
    }

    #[test]
    fn drawer_returns_none_when_closed() {
        let anim = AnimState::default();
        assert!(drawer_overlay(props(&anim, DrawerTab::Repo)).is_none());
    }

    #[test]
    fn drawer_swallows_clicks() {
        let anim = anim_at(1.0);
        // Blank spots: the drawer padding (panel) and the dimmed backdrop.
        let panel = Point::new(SIZE.width - DRAWER_WIDTH_PX + 6.0, 400.0);
        let backdrop = Point::new(100.0, 400.0);

        for button in overlay_harness::BUTTONS {
            for at in [panel, backdrop] {
                let messages = overlay_harness::press(
                    drawer_over_under(&anim, DrawerTab::Repo),
                    SIZE,
                    at,
                    button,
                );
                assert!(
                    !messages.contains(&TestMsg::Under),
                    "{button:?} at {at:?} reached the layer below: {messages:?}"
                );
            }
        }
    }

    #[test]
    fn drawer_backdrop_click_closes() {
        let anim = anim_at(1.0);
        let backdrop = Point::new(100.0, 400.0);
        let messages = overlay_harness::click_each(
            drawer_over_under(&anim, DrawerTab::Repo),
            SIZE,
            [backdrop],
        );
        assert_eq!(messages, vec![TestMsg::Close]);
    }

    #[test]
    fn drawer_close_button_and_tab_switch_work() {
        let anim = anim_at(1.0);
        // Only the drawer's own header row: the backdrop ends left of this area.
        let header = overlay_harness::grid(650..1000, 4..70);
        let messages = overlay_harness::click_each(
            drawer_over_under(&anim, DrawerTab::Repo),
            SIZE,
            header,
        );
        assert!(messages.contains(&TestMsg::SelectTab(DrawerTab::Repo)), "got {messages:?}");
        assert!(messages.contains(&TestMsg::SelectTab(DrawerTab::Guide)), "got {messages:?}");
        assert!(messages.contains(&TestMsg::Close), "got {messages:?}");
        assert!(!messages.contains(&TestMsg::Under), "got {messages:?}");
    }

    #[test]
    fn guide_tab_exposes_reduced_motion_toggle() {
        let anim = anim_at(1.0);
        // The switch row is pinned to the bottom of the Guide tab.
        let footer = overlay_harness::grid(650..1000, 700..800);
        let messages = overlay_harness::click_each(
            drawer_over_under(&anim, DrawerTab::Guide),
            SIZE,
            footer,
        );
        assert!(messages.contains(&TestMsg::ToggleReducedMotion), "got {messages:?}");
        assert!(!messages.contains(&TestMsg::Under), "got {messages:?}");
    }

    #[test]
    fn without_a_real_gpu_the_motion_background_switch_does_not_toggle() {
        let anim = anim_at(1.0);
        let footer = overlay_harness::grid(650..1000, 640..800);
        let unavailable = DrawerOverlayProps {
            motion_background_available: false,
            ..props(&anim, DrawerTab::Guide)
        };
        let under = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(TestMsg::Under);
        let layers = Stack::new()
            .push(under)
            .push(drawer_overlay(unavailable).expect("the drawer is open"));
        let messages = overlay_harness::click_each(layers.into(), SIZE, footer);
        assert!(!messages.contains(&TestMsg::ToggleMotionBackground), "got {messages:?}");
        assert!(messages.contains(&TestMsg::ToggleReducedMotion), "got {messages:?}");
    }

    #[test]
    fn guide_tab_exposes_the_motion_background_switch_beside_reduced_motion() {
        let anim = anim_at(1.0);
        let footer = overlay_harness::grid(650..1000, 640..800);
        let messages = overlay_harness::click_each(
            drawer_over_under(&anim, DrawerTab::Guide),
            SIZE,
            footer,
        );
        assert!(messages.contains(&TestMsg::ToggleMotionBackground), "got {messages:?}");
        assert!(messages.contains(&TestMsg::ToggleReducedMotion), "got {messages:?}");
        assert!(!messages.contains(&TestMsg::Under), "got {messages:?}");
    }

    #[test]
    fn drawer_covers_the_window_from_the_top() {
        let anim = anim_at(1.0);
        let top = overlay_harness::click_each(
            drawer_over_under(&anim, DrawerTab::Repo),
            SIZE,
            [Point::new(500.0, 4.0)],
        );
        assert_eq!(top, vec![TestMsg::Close]);
    }

    #[test]
    fn drawer_panel_hugs_right_edge_full_height() {
        let anim = anim_at(1.0);
        let root = overlay_harness::layout(drawer_over_under(&anim, DrawerTab::Repo), SIZE);

        // Stack -> opaque drawer row -> slot.
        let slot = root.children()[1].children()[1].bounds();

        assert_eq!(slot.x + slot.width, SIZE.width);
        assert_eq!(slot.width, DRAWER_WIDTH_PX);
        assert_eq!((slot.y, slot.height), (0.0, SIZE.height));
    }

    #[test]
    fn drawer_swallows_the_wheel() {
        let anim = anim_at(1.0);
        let panel = Point::new(SIZE.width - DRAWER_WIDTH_PX + 6.0, 400.0);
        let backdrop = Point::new(100.0, 400.0);

        for at in [panel, backdrop] {
            let messages =
                overlay_harness::scroll(drawer_over_under(&anim, DrawerTab::Repo), SIZE, at);
            assert!(!messages.contains(&TestMsg::Under), "at {at:?}: {messages:?}");
        }
    }

    #[test]
    fn half_open_drawer_keeps_full_panel_width() {
        let anim = anim_at(0.5);
        let visible = DRAWER_WIDTH_PX * anim.drawer_eased();
        let root = overlay_harness::layout(drawer_over_under(&anim, DrawerTab::Guide), SIZE);

        // Stack -> opaque drawer row -> slot -> panel.
        let row = &root.children()[1];
        let slot = &row.children()[1];
        let panel = &slot.children()[0];

        assert!(
            (slot.size().width - visible).abs() < 0.5,
            "slot {} vs visible {visible}",
            slot.size().width
        );
        assert!(slot.size().width < DRAWER_WIDTH_PX - 1.0);
        assert_eq!(panel.size().width, DRAWER_WIDTH_PX);
    }

    #[test]
    fn half_open_drawer_routes_clicks_to_visible_panel() {
        let anim = anim_at(0.5);
        let slot_left = (SIZE.width - DRAWER_WIDTH_PX * anim.drawer_eased()) as u16;
        let header = overlay_harness::grid(slot_left..1000, 4..70);
        let messages = overlay_harness::click_each(
            drawer_over_under(&anim, DrawerTab::Repo),
            SIZE,
            header,
        );
        assert!(messages.contains(&TestMsg::SelectTab(DrawerTab::Repo)), "got {messages:?}");
        assert!(!messages.contains(&TestMsg::Under), "got {messages:?}");
    }

    #[test]
    fn a_closing_drawer_is_still_drawn_and_swallows_clicks() {
        let mut drawer = Progress::new(0.9, OPEN_STIFFNESS);
        drawer.aim(0.0);
        let anim = AnimState {
            drawer,
            ..AnimState::default()
        };
        assert!(drawer_overlay(props(&anim, DrawerTab::Repo)).is_some());
        let panel = Point::new(SIZE.width - 40.0, 400.0);
        let backdrop = Point::new(100.0, 400.0);
        for at in [panel, backdrop] {
            for button in overlay_harness::BUTTONS {
                let view = drawer_over_under(&anim, DrawerTab::Repo);
                let messages = overlay_harness::press(view, SIZE, at, button);
                assert_eq!(messages, vec![], "{button:?} at {at:?}");
            }
            let wheel =
                overlay_harness::scroll(drawer_over_under(&anim, DrawerTab::Repo), SIZE, at);
            assert_eq!(wheel, vec![], "wheel at {at:?}");
        }
        // Nothing on the header row is pressed either.
        let header = overlay_harness::grid(700..1000, 4..70);
        let messages = overlay_harness::click_each(
            drawer_over_under(&anim, DrawerTab::Repo),
            SIZE,
            header,
        );
        assert_eq!(messages, vec![]);
    }

    #[test]
    fn the_guide_tab_ends_with_a_line_that_opens_the_licenses() {
        use git_canvas_core::lang::{with_lang, Lang};

        theme::register_bundled_fonts_for_test();
        // Tall enough to show the tab without scrolling.
        let size = Size::new(1000.0, 1400.0);
        let anim = anim_at(1.0);
        for (lang, label) in [(Lang::Vi, "Giấy phép ↗"), (Lang::En, "Licenses ↗")] {
            with_lang(lang, || {
                let (_, texts) =
                    overlay_harness::layout_with_texts(drawer_over_under(&anim, DrawerTab::Guide), size);
                let (line, _) = texts.iter().find(|(_, text)| text == label).expect(label);
                let shortcuts = texts.iter().find(|(_, text)| text == "Space / Enter").expect("shortcuts");
                assert!(line.y > shortcuts.0.y, "{label} comes after the shortcuts");

                let messages = overlay_harness::click_each(
                    drawer_over_under(&anim, DrawerTab::Guide),
                    size,
                    [line.center()],
                );
                assert_eq!(messages, vec![TestMsg::Licenses]);
            });
        }
    }

    #[test]
    fn step_guide_covers_all_five_steps() {
        for step in StepId::all() {
            let guide = step_guide(step);
            assert!(guide.step_label.contains(&format!("{}/5", step.as_u8())));
            assert!(!guide.title.is_empty());
            assert!(!guide.explanation.is_empty());
            assert!(!guide.next_tip.is_empty());
        }
    }
}
