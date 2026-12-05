use git_canvas_core::models::{GitHubAccountStatus, RepoStatus};
use git_canvas_core::workflow::{RepoFocusTarget, StepId, TargetRepoMeta};
use iced::widget::{
    button, column, container, mouse_area, opaque, row, scrollable, space, text, Stack,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Vector};

use crate::anim::AnimState;
use crate::theme::{self, colors};
use crate::views::target_repo_card::{target_repo_card, TargetRepoCardProps};

pub const DRAWER_BREAKPOINT_PX: f32 = 1120.0;
pub const WIDE_SIDEBAR_WIDTH_PX: f32 = 336.0;
pub const DRAWER_WIDTH_PX: f32 = 348.0;

pub fn should_use_drawer(width: f32) -> bool {
    width < DRAWER_BREAKPOINT_PX
}

pub fn apply_window_resize(guide_drawer_open: &mut bool, width: f32) {
    if !should_use_drawer(width) {
        *guide_drawer_open = false;
    }
}

/// Which drawer is open: the repo target card or the step guide. Shared by the header chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerTab {
    Repo,
    Guide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideLayoutMode {
    WideSidebar,
    NarrowDrawer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResponsiveChromeState {
    #[allow(dead_code)] // removed in Task 5
    pub show_drawer_chip: bool,
    pub guide_mode: GuideLayoutMode,
}

pub fn resolve_guide_layout_mode(viewport_width: f32) -> GuideLayoutMode {
    if should_use_drawer(viewport_width) {
        GuideLayoutMode::NarrowDrawer
    } else {
        GuideLayoutMode::WideSidebar
    }
}

pub fn responsive_chrome_state(viewport_width: f32) -> ResponsiveChromeState {
    let guide_mode = resolve_guide_layout_mode(viewport_width);
    ResponsiveChromeState {
        show_drawer_chip: guide_mode == GuideLayoutMode::NarrowDrawer,
        guide_mode,
    }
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
            step_label: "HƯỚNG DẪN BƯỚC 1/5",
            title: "Đồng bộ biểu đồ GitHub",
            explanation: "Tải contribution graph hiện tại từ GitHub để khóa các ô đã có commit thật và tránh tô đè ngoài ý muốn. Bạn có thể dùng GitHub CLI, chế độ Public hoặc PAT chỉ giữ trong RAM.",
            next_tip: "Tiếp theo: kiểm tra hoặc chọn repository đích ở Bước 2.",
        },
        StepId::Repo => StepGuide {
            step_label: "HƯỚNG DẪN BƯỚC 2/5",
            title: "Chọn & kiểm tra Repo đích",
            explanation: "Chọn một git repository riêng biệt chỉ dùng cho contribution để mọi thao tác tạo/hoàn tác commit luôn an toàn. Đối chiếu git user.email trùng với email GitHub để các ô xanh hiển thị đúng.",
            next_tip: "Tiếp theo: tô trực tiếp trên biểu đồ hoặc dùng Auto-fill ở Bước 3.",
        },
        StepId::Paint => StepGuide {
            step_label: "HƯỚNG DẪN BƯỚC 3/5",
            title: "Tô heatmap & Auto-fill",
            explanation: "Nhấp hoặc kéo chuột trái để tô số commit nháp theo mức cọ đang chọn, nhấp chuột phải để xóa ô. Khi focus vào bảng, bạn có thể dùng phím mũi tên và Space/Enter để chỉnh từng ngày.",
            next_tip: "Tiếp theo: xem trước dry-run và tạo commit cục bộ ở Bước 4.",
        },
        StepId::Commits => StepGuide {
            step_label: "HƯỚNG DẪN BƯỚC 4/5",
            title: "Tạo Commit cục bộ",
            explanation: "Thiết lập khung giờ và mẫu message, sau đó chạy dry-run để kiểm tra tổng số commit trước khi ghi vào repo. Mỗi đợt commit đều lưu lịch sử để bạn có thể Undo an toàn nếu chưa push.",
            next_tip: "Tiếp theo: kiểm tra số commit chờ push và đẩy lên GitHub ở Bước 5.",
        },
        StepId::Push => StepGuide {
            step_label: "HƯỚNG DẪN BƯỚC 5/5",
            title: "Push lên GitHub",
            explanation: "Kiểm tra lại remote origin và số commit đang chờ ở thẻ Repo đích bên dưới. Giữ nút xác nhận để push an toàn qua 4 lớp bảo vệ lên GitHub.",
            next_tip: "Sau khi push xong, quay lại Bước 1 để làm mới và xem biểu đồ mới.",
        },
    }
}

#[derive(Clone)]
pub struct GuideZoneProps<'a, Message> {
    pub selected_step_id: StepId,
    pub status: Option<&'a RepoStatus>,
    pub meta: TargetRepoMeta,
    pub account: Option<&'a GitHubAccountStatus>,
    pub anim: &'a AnimState,
    pub is_pushing: bool,
    pub guide_drawer_open: bool,
    pub on_close_drawer: Message,
    pub on_focus_repo: fn(RepoFocusTarget) -> Message,
    pub on_open_external_url: fn(String) -> Message,
}

fn step_guide_card<'a, Message: Clone + 'a>(
    step: StepId,
    show_close: bool,
    on_close: Message,
) -> Element<'a, Message> {
    let guide = step_guide(step);

    let mut header = row![
        text(guide.step_label).size(11).color(colors::ACCENT_BLUE),
        space::horizontal(),
    ]
    .align_y(Alignment::Center);

    if show_close {
        header = header.push(
            button(text("Đóng").size(11))
                .padding([4, 9])
                .style(theme::secondary_button_style)
                .on_press(on_close),
        );
    }

    let tip_box = container(
        text(guide.next_tip)
            .size(11)
            .color(colors::ACCENT_BLUE),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(colors::ACCENT_BLUE.scale_alpha(0.08))),
        border: Border {
            color: colors::ACCENT_BLUE.scale_alpha(0.35),
            width: 1.0,
            radius: 6.0.into(),
        },
        ..container::Style::default()
    });

    container(
        column![
            header,
            text(guide.title).size(15).color(colors::TEXT_PRIMARY),
            text(guide.explanation)
                .size(12)
                .color(colors::TEXT_MUTED),
            tip_box,
        ]
        .spacing(8),
    )
    .padding(14)
    .width(Length::Fill)
    .style(theme::card_style)
    .into()
}

fn guide_sidebar_content<'a, Message: Clone + 'a>(
    props: &GuideZoneProps<'a, Message>,
    show_close: bool,
) -> Element<'a, Message> {
    let guide_card = step_guide_card(
        props.selected_step_id,
        show_close,
        props.on_close_drawer.clone(),
    );

    let repo_card = target_repo_card(TargetRepoCardProps {
        status: props.status,
        meta: &props.meta,
        account: props.account,
        anim: props.anim,
        is_pushing: props.is_pushing,
        on_focus_repo: Box::new(props.on_focus_repo),
        on_open_external_url: Box::new(props.on_open_external_url),
    });

    scrollable(
        column![guide_card, repo_card]
            .spacing(14)
            .width(Length::Fill),
    )
    .height(Length::Fill)
    .into()
}

pub fn guide_zone_layout<'a, Message: Clone + 'a>(
    left_view: Element<'a, Message>,
    mode: GuideLayoutMode,
    props: GuideZoneProps<'a, Message>,
) -> Element<'a, Message> {
    let left_column = container(left_view)
        .width(Length::Fill)
        .height(Length::Fill);

    match mode {
        GuideLayoutMode::WideSidebar => {
            let right_column = container(guide_sidebar_content(&props, false))
                .width(Length::Fixed(WIDE_SIDEBAR_WIDTH_PX))
                .height(Length::Fill);

            row![left_column, right_column]
                .spacing(16)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        }
        GuideLayoutMode::NarrowDrawer => {
            let mut stack = Stack::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .push(left_column);

            if props.guide_drawer_open {
                let backdrop = mouse_area(
                    container(space::Space::new().width(Length::Fill).height(Length::Fill))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(|_| container::Style {
                            background: Some(Background::Color(Color::from_rgba8(0, 0, 0, 0.58))),
                            ..container::Style::default()
                        }),
                )
                .on_press(props.on_close_drawer.clone());

                let drawer_panel = container(guide_sidebar_content(&props, true))
                    .padding(14)
                    .width(Length::Fixed(DRAWER_WIDTH_PX))
                    .height(Length::Fill)
                    .style(|_| container::Style {
                        background: Some(Background::Color(colors::BG_CANVAS)),
                        border: Border {
                            color: colors::BORDER,
                            width: 1.0,
                            radius: 10.0.into(),
                        },
                        shadow: Shadow {
                            color: Color::from_rgba8(0, 0, 0, 0.55),
                            offset: Vector::new(-4.0, 0.0),
                            blur_radius: 20.0,
                        },
                        ..container::Style::default()
                    });

                let overlay = row![backdrop, drawer_panel]
                    .width(Length::Fill)
                    .height(Length::Fill);

                // No mouse button or wheel event may reach the column underneath.
                stack = stack.push(opaque(overlay));
            }

            stack.into()
        }
    }
}

/// Headless event dispatch used to verify that overlays block the layers below.
#[cfg(test)]
pub(crate) mod overlay_harness {
    use iced::{mouse, Element, Event, Point, Size};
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

    fn dispatch<Message>(
        view: Element<'_, Message>,
        size: Size,
        points: impl IntoIterator<Item = Point>,
        events: &[Event],
    ) -> Vec<Message> {
        let mut renderer: iced::Renderer = iced_renderer::fallback::Renderer::Secondary(
            iced_tiny_skia::Renderer::new(crate::theme::UI_FONT, iced::Pixels(16.0)),
        );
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
    use iced::{Element, Point, Size};

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Under,
        Close,
        Focus,
        Url,
    }

    const SIZE: Size = Size::new(1000.0, 800.0);

    /// An open drawer over a layer that reports every press as `Under`.
    fn open_drawer(anim: &AnimState) -> Element<'_, TestMsg> {
        let under = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(TestMsg::Under)
            .on_right_press(TestMsg::Under)
            .on_middle_press(TestMsg::Under);
        guide_zone_layout(
            under.into(),
            GuideLayoutMode::NarrowDrawer,
            GuideZoneProps {
                selected_step_id: StepId::Push,
                status: None,
                meta: git_canvas_core::workflow::resolve_target_repo_meta(None, &[]),
                account: None,
                anim,
                is_pushing: false,
                guide_drawer_open: true,
                on_close_drawer: TestMsg::Close,
                on_focus_repo: |_| TestMsg::Focus,
                on_open_external_url: |_| TestMsg::Url,
            },
        )
    }

    #[test]
    fn drawer_swallows_clicks() {
        let anim = AnimState::default();
        // Blank spots: the drawer padding (panel) and the dimmed backdrop.
        let panel = Point::new(SIZE.width - DRAWER_WIDTH_PX + 6.0, 400.0);
        let backdrop = Point::new(100.0, 400.0);

        for button in overlay_harness::BUTTONS {
            for at in [panel, backdrop] {
                let messages = overlay_harness::press(open_drawer(&anim), SIZE, at, button);
                assert!(
                    !messages.contains(&TestMsg::Under),
                    "{button:?} at {at:?} reached the layer below: {messages:?}"
                );
            }
        }
    }

    #[test]
    fn drawer_backdrop_click_closes() {
        let anim = AnimState::default();
        let backdrop = Point::new(100.0, 400.0);
        let messages = overlay_harness::click_each(open_drawer(&anim), SIZE, [backdrop]);
        assert_eq!(messages, vec![TestMsg::Close]);
    }

    #[test]
    fn drawer_close_button_still_works() {
        let anim = AnimState::default();
        // Only the top of the panel: the backdrop ends left of this area.
        let header = overlay_harness::grid(660..1000, 0..120);
        let messages = overlay_harness::click_each(open_drawer(&anim), SIZE, header);
        assert!(messages.contains(&TestMsg::Close), "got {messages:?}");
        assert!(!messages.contains(&TestMsg::Under), "got {messages:?}");
    }

    #[test]
    fn drawer_breakpoint_and_resize_auto_close() {
        assert!(should_use_drawer(1119.0));
        assert!(!should_use_drawer(1120.0));
        assert!(!should_use_drawer(1360.0));

        let mut open = true;
        apply_window_resize(&mut open, 1024.0);
        assert!(open);

        apply_window_resize(&mut open, 1200.0);
        assert!(!open);

        let mut open_at_edge = true;
        apply_window_resize(&mut open_at_edge, 1120.0);
        assert!(!open_at_edge);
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

    #[test]
    fn responsive_chrome_state_has_zero_dead_zone_across_breakpoint() {
        let narrow = responsive_chrome_state(1119.0);
        assert!(narrow.show_drawer_chip);
        assert_eq!(narrow.guide_mode, GuideLayoutMode::NarrowDrawer);

        // Previously [1120.0, 1156.0) had a 36px dead zone where SlimHeader hid the drawer
        // chip while inner padded responsive(< 1120.0) hid the sidebar.
        for width in [1120.0_f32, 1138.0, 1155.0, 1156.0] {
            let wide = responsive_chrome_state(width);
            assert!(!wide.show_drawer_chip, "width={width}");
            assert_eq!(wide.guide_mode, GuideLayoutMode::WideSidebar, "width={width}");
        }
    }
}
