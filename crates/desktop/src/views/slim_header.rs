use git_canvas_core::models::{AuthMode, GitHubAccountStatus};
use git_canvas_core::workflow::{StepId, TargetRepoMeta};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell};
use iced::widget::{button, column, container, image, row, space, svg, text};
use iced::{
    Alignment, Background, Border, Color, Element, Event, Length, Padding, Point, Rectangle,
    Renderer, Size, Theme, Vector,
};

use crate::icons;
use crate::theme::{self, colors, radii, spacing, tokens};
use crate::views::guide_zone::DrawerTab;
use crate::views::loading;
use crate::views::split_wrap_row;

pub const HEADER_HEIGHT_PX: f32 = 40.0;
const CHIP_HEIGHT_PX: f32 = 28.0;
const CHIP_RADIUS_PX: f32 = radii::PILL;
const AUTH_PILL_HEIGHT_PX: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoChipTone {
    Ready,
    Attention,
    Blocked,
}

pub fn ahead_pill_text(ahead_count: u32) -> Option<String> {
    (ahead_count > 0).then(|| format!("↑{ahead_count}"))
}

pub fn repo_chip_label(meta: &TargetRepoMeta, is_git_repo: bool) -> String {
    if !is_git_repo {
        return "Chưa có repo".to_string();
    }
    meta.display_remote
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            meta.repo_leaf_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("Chưa có repo")
        .to_string()
}

pub struct SlimHeaderProps<'a, Message> {
    pub auth_mode: AuthMode,
    pub account: Option<&'a GitHubAccountStatus>,
    pub avatar_handle: Option<&'a image::Handle>,
    pub target_meta: TargetRepoMeta,
    pub is_git_repo: bool,
    pub repo_chip_tone: RepoChipTone,
    pub ahead_count: u32,
    pub selected_step_id: StepId,
    pub active_drawer: Option<DrawerTab>,
    pub is_syncing: bool,
    pub spinner_phase: f32,
    pub reduced_motion: bool,
    pub interactive_chips: bool,
    pub on_toggle_drawer: fn(DrawerTab) -> Message,
}

/// Chip look shared by the Repo and Guide buttons: 28 px tall, pill radius. An open chip gets a
/// blue border and a faint blue fill; a closed chip uses the elevated surface and subtle border.
fn chip_style(open: bool, status: button::Status) -> button::Style {
    let (background, border_color) = if open {
        (colors::ACCENT_BLUE.scale_alpha(0.12), colors::ACCENT_BLUE)
    } else {
        match status {
            button::Status::Hovered => (colors::BORDER, colors::BORDER),
            button::Status::Pressed => (colors::BG_SURFACE, colors::BORDER),
            button::Status::Active | button::Status::Disabled => {
                (colors::BG_ELEVATED, colors::BORDER)
            }
        }
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: colors::TEXT_PRIMARY,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: CHIP_RADIUS_PX.into(),
        },
        snap: true,
        ..button::Style::default()
    }
}

fn static_chip_container<'a, Message: 'a>(
    content: Element<'a, Message>,
    allow_wrap: bool,
) -> Element<'a, Message> {
    let base = container(content)
        .padding(if allow_wrap {
            Padding::from([4, 10])
        } else {
            Padding::from([0, 10])
        })
        .align_y(Alignment::Center)
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BG_ELEVATED)),
            text_color: Some(colors::TEXT_PRIMARY),
            border: Border {
                color: colors::BORDER,
                width: 1.0,
                radius: CHIP_RADIUS_PX.into(),
            },
            snap: true,
            ..container::Style::default()
        });
    if allow_wrap {
        base.into()
    } else {
        base.height(Length::Fixed(CHIP_HEIGHT_PX)).into()
    }
}

fn status_dot_color(tone: RepoChipTone) -> Color {
    match tone {
        RepoChipTone::Ready => colors::ACCENT_GREEN,
        RepoChipTone::Attention => colors::WARNING,
        RepoChipTone::Blocked => colors::DANGER,
    }
}

fn monogram_char(login: &str) -> String {
    login
        .trim()
        .chars()
        .next()
        .map(|ch| ch.to_uppercase().collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "?".to_string())
}

pub fn syncing_auth_label(account: Option<&GitHubAccountStatus>) -> String {
    match account
        .filter(|a| a.authenticated)
        .and_then(|a| a.login.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(login) => format!("Đang kết nối @{login}…"),
        None => "Đang kết nối GitHub…".to_string(),
    }
}

fn pill_container<'a, Message: 'a>(
    content: Element<'a, Message>,
    bg: Color,
    border_color: Color,
    padding: Padding,
    allow_wrap: bool,
) -> Element<'a, Message> {
    let base = container(content)
        .padding(padding)
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: radii::PILL.into(),
            },
            snap: true,
            ..container::Style::default()
        });
    if allow_wrap {
        base.into()
    } else {
        base.height(Length::Fixed(AUTH_PILL_HEIGHT_PX)).into()
    }
}

pub fn slim_header<'a, Message: Clone + 'a>(
    props: SlimHeaderProps<'a, Message>,
) -> Element<'a, Message> {
    let authenticated_login = props
        .account
        .filter(|a| a.authenticated)
        .and_then(|a| a.login.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let auth_chip: Element<'a, Message> = if props.is_syncing {
        let label = syncing_auth_label(props.account);
        let long = label.chars().count() > 48;
        pill_container(
            row![
                loading::spinner_canvas(
                    props.spinner_phase,
                    props.reduced_motion,
                    12.0,
                    1.6,
                    colors::ACCENT_BLUE,
                ),
                text(label)
                    .font(theme::MONO_FONT_MEDIUM)
                    .size(11)
                    .color(colors::ACCENT_BLUE)
                    .wrapping(if long {
                        text::Wrapping::WordOrGlyph
                    } else {
                        text::Wrapping::None
                    }),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into(),
            colors::ACCENT_BLUE.scale_alpha(0.12),
            colors::ACCENT_BLUE.scale_alpha(tokens::PILL_BORDER_ALPHA),
            if long {
                Padding::from([4, 10])
            } else {
                Padding::from([0, 10])
            },
            long,
        )
    } else {
        match props.auth_mode {
            AuthMode::Gh => {
                if let Some(login) = authenticated_login {
                    let long = login.chars().count() > 48;
                    let avatar: Element<'a, Message> = if let Some(handle) = props.avatar_handle {
                        container(image(handle.clone()).width(18).height(18))
                            .width(18)
                            .height(18)
                            .clip(true)
                            .style(|_| container::Style {
                                border: Border {
                                    color: colors::BORDER,
                                    width: 1.0,
                                    radius: 9.0.into(),
                                },
                                ..container::Style::default()
                            })
                            .into()
                    } else {
                        container(
                            text(monogram_char(login))
                                .font(theme::MONO_FONT_MEDIUM)
                                .size(11)
                                .color(colors::ACCENT_GREEN),
                        )
                        .width(18)
                        .height(18)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center)
                        .style(|_| container::Style {
                            background: Some(Background::Color(
                                colors::ACCENT_GREEN_DIM.scale_alpha(0.30),
                            )),
                            border: Border {
                                color: colors::ACCENT_GREEN.scale_alpha(0.60),
                                width: 1.0,
                                radius: 9.0.into(),
                            },
                            ..container::Style::default()
                        })
                        .into()
                    };

                    pill_container(
                        row![
                            avatar,
                            text(format!("@{login}"))
                                .font(theme::MONO_FONT_MEDIUM)
                                .size(11)
                                .color(colors::TEXT_PRIMARY)
                                .wrapping(if long {
                                    text::Wrapping::WordOrGlyph
                                } else {
                                    text::Wrapping::None
                                }),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center)
                        .into(),
                        colors::BG_ELEVATED,
                        colors::BORDER,
                        Padding {
                            top: if long { 3.0 } else { 0.0 },
                            right: 10.0,
                            bottom: if long { 3.0 } else { 0.0 },
                            left: 3.0,
                        },
                        long,
                    )
                } else {
                    pill_container(
                        text("GitHub CLI")
                            .font(theme::MONO_FONT_MEDIUM)
                            .size(11)
                            .color(colors::TEXT_MUTED)
                            .wrapping(text::Wrapping::None)
                            .into(),
                        colors::BG_ELEVATED,
                        colors::BORDER,
                        Padding::from([0, 10]),
                        false,
                    )
                }
            }
            AuthMode::Public => pill_container(
                text("Public")
                    .font(theme::MONO_FONT_MEDIUM)
                    .size(11)
                    .color(colors::ACCENT_BLUE)
                    .wrapping(text::Wrapping::None)
                    .into(),
                colors::BG_ELEVATED,
                colors::ACCENT_BLUE.scale_alpha(tokens::PILL_BORDER_ALPHA),
                Padding::from([0, 10]),
                false,
            ),
            AuthMode::Pat => pill_container(
                text("PAT (RAM)")
                    .font(theme::MONO_FONT_MEDIUM)
                    .size(11)
                    .color(colors::WARNING)
                    .wrapping(text::Wrapping::None)
                    .into(),
                colors::BG_ELEVATED,
                colors::WARNING.scale_alpha(tokens::PILL_BORDER_ALPHA),
                Padding::from([0, 10]),
                false,
            ),
        }
    };

    let repo_open = props.interactive_chips && props.active_drawer == Some(DrawerTab::Repo);
    let guide_open = props.interactive_chips && props.active_drawer == Some(DrawerTab::Guide);

    let repo_dot: Element<'a, Message> = container(space())
        .width(8)
        .height(8)
        .style(move |_| container::Style {
            background: Some(Background::Color(status_dot_color(props.repo_chip_tone))),
            border: Border {
                radius: 4.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into();

    let repo_label = repo_chip_label(&props.target_meta, props.is_git_repo);
    let long_repo_label = repo_label.chars().count() > 48;

    let leading_icons: Element<'a, Message> = row![
        repo_dot,
        svg(icons::folder_handle())
            .width(14)
            .height(14)
            .style(|_, _| svg::Style {
                color: Some(colors::TEXT_MUTED),
            }),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into();

    let repo_text: Element<'a, Message> = text(repo_label)
        .font(theme::MONO_FONT_MEDIUM)
        .size(11)
        .color(colors::TEXT_PRIMARY)
        .wrapping(if long_repo_label {
            text::Wrapping::WordOrGlyph
        } else {
            text::Wrapping::None
        })
        .into();

    let ahead_pill: Option<Element<'a, Message>> =
        ahead_pill_text(props.ahead_count).map(|ahead| {
            container(
                text(ahead)
                    .font(theme::MONO_FONT_MEDIUM)
                    .size(11)
                    .color(colors::ACCENT_BLUE)
                    .wrapping(text::Wrapping::None),
            )
            .padding([1, 6])
            .style(|_| container::Style {
                background: Some(Background::Color(colors::ACCENT_BLUE.scale_alpha(0.14))),
                border: Border {
                    radius: radii::PILL.into(),
                    ..Border::default()
                },
                snap: true,
                ..container::Style::default()
            })
            .into()
        });

    let repo_content: Element<'a, Message> = Element::new(IconLabelTrailingRow {
        leading: leading_icons,
        label: repo_text,
        trailing: ahead_pill,
        spacing: 6.0,
        height: if long_repo_label {
            Length::Shrink
        } else {
            Length::Fill
        },
    });

    let guide_content = row![
        svg(icons::help_handle())
            .width(14)
            .height(14)
            .style(|_, _| svg::Style {
                color: Some(colors::TEXT_MUTED),
            }),
        text(format!("Hướng dẫn · {}/5", props.selected_step_id.as_u8()))
            .font(theme::UI_FONT_MEDIUM)
            .size(11)
            .color(colors::TEXT_PRIMARY)
            .wrapping(text::Wrapping::None),
    ]
    .spacing(6)
    .height(Length::Fill)
    .align_y(Alignment::Center);

    let (repo_chip, guide_chip): (Element<'a, Message>, Element<'a, Message>) =
        if props.interactive_chips {
            let mut repo_btn = button(repo_content)
                .padding(if long_repo_label { [4, 10] } else { [0, 10] })
                .style(move |_, status| chip_style(repo_open, status))
                .on_press((props.on_toggle_drawer)(DrawerTab::Repo));
            if !long_repo_label {
                repo_btn = repo_btn.height(Length::Fixed(CHIP_HEIGHT_PX));
            }
            (
                repo_btn.into(),
                button(guide_content)
                    .padding([0, 10])
                    .height(Length::Fixed(CHIP_HEIGHT_PX))
                    .style(move |_, status| chip_style(guide_open, status))
                    .on_press((props.on_toggle_drawer)(DrawerTab::Guide))
                    .into(),
            )
        } else {
            (
                static_chip_container(repo_content, long_repo_label),
                static_chip_container(guide_content.into(), false),
            )
        };

    let right_row = row![repo_chip, guide_chip]
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(4);

    let divider: Element<'a, Message> = container(space::Space::new().width(1).height(16))
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(16.0))
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BORDER)),
            ..container::Style::default()
        })
        .into();

    let left_group = row![
        row![
            svg(icons::brand_handle()).width(22).height(22),
            text("Contribution Filler")
                .font(theme::UI_FONT_SEMIBOLD)
                .size(15)
                .color(colors::TEXT_PRIMARY)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        divider,
        auth_chip,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(4);

    let header_row = container(split_wrap_row(left_group, right_row, 8.0, 4.0))
        .padding(Padding {
            top: 5.5,
            right: spacing::CANVAS_X,
            bottom: 5.5,
            left: spacing::CANVAS_X,
        })
        .width(Length::Fill)
        .align_y(Alignment::Center);

    let bottom_hairline = container(space::Space::new().width(Length::Fill).height(1))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(|_| container::Style {
            background: Some(Background::Color(colors::BORDER)),
            ..container::Style::default()
        });

    container(
        column![header_row, bottom_hairline]
            .spacing(0)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(colors::BG_SURFACE)),
        ..container::Style::default()
    })
    .into()
}

/// Lays out `[leading, label, trailing?]` while reserving full intrinsic width for
/// `leading` and `trailing` first, so a long wrapping `label` never starves `trailing`.
struct IconLabelTrailingRow<'a, Message> {
    leading: Element<'a, Message>,
    label: Element<'a, Message>,
    trailing: Option<Element<'a, Message>>,
    spacing: f32,
    height: Length,
}

impl<Message> Widget<Message, Theme, Renderer> for IconLabelTrailingRow<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.leading), Tree::new(&self.label)];
        if let Some(trailing) = &self.trailing {
            children.push(Tree::new(trailing));
        }
        children
    }

    fn diff(&self, tree: &mut Tree) {
        if let Some(trailing) = &self.trailing {
            tree.diff_children(&[&self.leading, &self.label, trailing]);
        } else {
            tree.diff_children(&[&self.leading, &self.label]);
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, self.height)
    }

    fn size_hint(&self) -> Size<Length> {
        Size::new(Length::Shrink, self.height)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let loose = limits.loose();
        let (leading_tree, rest) = tree.children.split_at_mut(1);
        let (label_tree, trailing_tree) = rest.split_at_mut(1);

        let leading_node = self
            .leading
            .as_widget_mut()
            .layout(&mut leading_tree[0], renderer, &loose);
        let trailing_node = self.trailing.as_mut().map(|trailing| {
            trailing
                .as_widget_mut()
                .layout(&mut trailing_tree[0], renderer, &loose)
        });

        let leading_size = leading_node.size();
        let trailing_size = trailing_node.as_ref().map_or(Size::ZERO, layout::Node::size);
        let spacing_total = if trailing_node.is_some() {
            self.spacing * 2.0
        } else {
            self.spacing
        };
        let label_max_w = if limits.max().width.is_finite() {
            (limits.max().width - leading_size.width - trailing_size.width - spacing_total)
                .max(40.0)
        } else {
            f32::INFINITY
        };
        let label_limits =
            layout::Limits::new(Size::ZERO, Size::new(label_max_w, loose.max().height));
        let label_node =
            self.label
                .as_widget_mut()
                .layout(&mut label_tree[0], renderer, &label_limits);
        let label_size = label_node.size();

        let content_w = leading_size.width
            + self.spacing
            + label_size.width
            + if trailing_node.is_some() {
                self.spacing + trailing_size.width
            } else {
                0.0
            };
        let content_h = leading_size
            .height
            .max(label_size.height)
            .max(trailing_size.height);
        let size = limits.resolve(Length::Shrink, self.height, Size::new(content_w, content_h));

        let leading_y = ((size.height - leading_size.height) * 0.5).max(0.0);
        let label_x = leading_size.width + self.spacing;
        let label_y = ((size.height - label_size.height) * 0.5).max(0.0);
        let mut nodes = vec![
            leading_node.move_to(Point::new(0.0, leading_y)),
            label_node.move_to(Point::new(label_x, label_y)),
        ];
        if let Some(trailing_node) = trailing_node {
            let trailing_x = label_x + label_size.width + self.spacing;
            let trailing_y = ((size.height - trailing_size.height) * 0.5).max(0.0);
            nodes.push(trailing_node.move_to(Point::new(trailing_x, trailing_y)));
        }
        layout::Node::with_children(size, nodes)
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
        let mut children_layouts = layout.children();
        if let Some(l) = children_layouts.next() {
            self.leading.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                l,
                cursor,
                viewport,
            );
        }
        if let Some(l) = children_layouts.next() {
            self.label.as_widget().draw(
                &tree.children[1],
                renderer,
                theme,
                style,
                l,
                cursor,
                viewport,
            );
        }
        if let (Some(trailing), Some(l)) = (&self.trailing, children_layouts.next()) {
            trailing.as_widget().draw(
                &tree.children[2],
                renderer,
                theme,
                style,
                l,
                cursor,
                viewport,
            );
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let mut children_layouts = layout.children();
        if let Some(l) = children_layouts.next() {
            self.leading
                .as_widget_mut()
                .operate(&mut tree.children[0], l, renderer, operation);
        }
        if let Some(l) = children_layouts.next() {
            self.label
                .as_widget_mut()
                .operate(&mut tree.children[1], l, renderer, operation);
        }
        if let (Some(trailing), Some(l)) = (self.trailing.as_mut(), children_layouts.next()) {
            trailing
                .as_widget_mut()
                .operate(&mut tree.children[2], l, renderer, operation);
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
        let mut children_layouts = layout.children();
        if let Some(l) = children_layouts.next() {
            self.leading.as_widget_mut().update(
                &mut tree.children[0],
                event,
                l,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        if let Some(l) = children_layouts.next() {
            self.label.as_widget_mut().update(
                &mut tree.children[1],
                event,
                l,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        if let (Some(trailing), Some(l)) = (self.trailing.as_mut(), children_layouts.next()) {
            trailing.as_widget_mut().update(
                &mut tree.children[2],
                event,
                l,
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
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let mut children_layouts = layout.children();
        let lead = children_layouts
            .next()
            .map_or(mouse::Interaction::None, |l| {
                self.leading
                    .as_widget()
                    .mouse_interaction(&tree.children[0], l, cursor, viewport, renderer)
            });
        let lbl = children_layouts
            .next()
            .map_or(mouse::Interaction::None, |l| {
                self.label
                    .as_widget()
                    .mouse_interaction(&tree.children[1], l, cursor, viewport, renderer)
            });
        let trl = match (&self.trailing, children_layouts.next()) {
            (Some(trailing), Some(l)) => trailing
                .as_widget()
                .mouse_interaction(&tree.children[2], l, cursor, viewport, renderer),
            _ => mouse::Interaction::None,
        };
        lead.max(lbl).max(trl)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let mut overlays = Vec::new();
        let mut children_layouts = layout.children();
        let (leading_tree, rest) = tree.children.split_at_mut(1);
        let (label_tree, trailing_tree) = rest.split_at_mut(1);
        if let Some(l) = children_layouts.next() {
            if let Some(ov) = self.leading.as_widget_mut().overlay(
                &mut leading_tree[0],
                l,
                renderer,
                viewport,
                translation,
            ) {
                overlays.push(ov);
            }
        }
        if let Some(l) = children_layouts.next() {
            if let Some(ov) = self.label.as_widget_mut().overlay(
                &mut label_tree[0],
                l,
                renderer,
                viewport,
                translation,
            ) {
                overlays.push(ov);
            }
        }
        if let (Some(trailing), Some(l)) = (self.trailing.as_mut(), children_layouts.next()) {
            if let Some(ov) = trailing.as_widget_mut().overlay(
                &mut trailing_tree[0],
                l,
                renderer,
                viewport,
                translation,
            ) {
                overlays.push(ov);
            }
        }
        if overlays.is_empty() {
            None
        } else {
            Some(overlay::Group::with_children(overlays).overlay())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_canvas_core::workflow::RepoVisibility;

    #[test]
    fn repo_chip_label_prefers_remote_then_leaf_then_fallback() {
        let with_remote = TargetRepoMeta {
            visibility: RepoVisibility::Public,
            github_web_url: Some("https://github.com/octocat/hello-world".to_string()),
            display_remote: Some("octocat/hello-world".to_string()),
            repo_parent_path: Some("E:\\Work\\".to_string()),
            repo_leaf_name: Some("hello-world".to_string()),
        };
        assert_eq!(repo_chip_label(&with_remote, true), "octocat/hello-world");

        let local_only = TargetRepoMeta {
            visibility: RepoVisibility::Unknown,
            github_web_url: None,
            display_remote: None,
            repo_parent_path: Some("E:\\Work\\".to_string()),
            repo_leaf_name: Some("contribution-repo".to_string()),
        };
        assert_eq!(repo_chip_label(&local_only, true), "contribution-repo");

        let uninitialized = TargetRepoMeta {
            visibility: RepoVisibility::Unknown,
            github_web_url: None,
            display_remote: None,
            repo_parent_path: Some("E:\\Work\\".to_string()),
            repo_leaf_name: Some("contribution-repo".to_string()),
        };
        assert_eq!(repo_chip_label(&uninitialized, false), "Chưa có repo");

        let empty_git_repo = TargetRepoMeta {
            visibility: RepoVisibility::Unknown,
            github_web_url: None,
            display_remote: None,
            repo_parent_path: None,
            repo_leaf_name: None,
        };
        assert_eq!(repo_chip_label(&empty_git_repo, true), "Chưa có repo");
    }

    #[test]
    fn ahead_pill_only_when_ahead() {
        assert_eq!(ahead_pill_text(0), None);
        assert_eq!(ahead_pill_text(4), Some("↑4".to_string()));
    }

    #[test]
    fn syncing_auth_label_mentions_login_when_authenticated() {
        assert_eq!(syncing_auth_label(None), "Đang kết nối GitHub…");

        let authed = GitHubAccountStatus {
            gh_installed: true,
            authenticated: true,
            login: Some("ThuanTran260".to_string()),
            name: None,
            avatar_url: None,
            html_url: None,
            user_id: None,
            noreply_email: None,
            verified_emails: Vec::new(),
            email_scope_missing: false,
            error: None,
        };
        assert_eq!(
            syncing_auth_label(Some(&authed)),
            "Đang kết nối @ThuanTran260…"
        );
    }

    #[test]
    fn header_chips_emit_only_when_interactive_and_render_cleanly() {
        use crate::views::guide_zone::overlay_harness;
        use iced::Size;

        crate::theme::register_bundled_fonts_for_test();
        let meta = TargetRepoMeta {
            visibility: RepoVisibility::Public,
            github_web_url: None,
            display_remote: Some("ThuanTran260/Dump-repo".to_string()),
            repo_parent_path: None,
            repo_leaf_name: Some("Dump-repo".to_string()),
        };

        let make_header = |interactive_chips: bool, is_syncing: bool| {
            slim_header(SlimHeaderProps {
                auth_mode: AuthMode::Gh,
                account: None,
                avatar_handle: None,
                target_meta: meta.clone(),
                is_git_repo: true,
                repo_chip_tone: RepoChipTone::Ready,
                ahead_count: 2,
                selected_step_id: StepId::Paint,
                active_drawer: None,
                is_syncing,
                spinner_phase: 0.25,
                reduced_motion: false,
                interactive_chips,
                on_toggle_drawer: |tab| tab,
            })
        };

        let size = Size::new(1360.0, HEADER_HEIGHT_PX);
        let right_points = overlay_harness::grid(800..1360, 0..40);

        let interactive_hits =
            overlay_harness::click_each(make_header(true, false), size, right_points.clone());
        assert!(interactive_hits.contains(&DrawerTab::Repo));
        assert!(interactive_hits.contains(&DrawerTab::Guide));

        let boot_hits =
            overlay_harness::click_each(make_header(false, true), size, right_points);
        assert!(
            boot_hits.is_empty(),
            "non-interactive boot chips must not emit clicks: {boot_hits:?}"
        );
    }

    #[test]
    fn very_long_repo_label_keeps_ahead_pill_single_line_and_unclipped_at_960px() {
        use crate::views::guide_zone::overlay_harness;
        use iced::Size;

        crate::theme::register_bundled_fonts_for_test();
        let long_remote = format!(
            "very-long-organization-name-exceeding-limit/{}",
            "super-long-repository-name-segment-".repeat(3)
        );
        assert!(long_remote.chars().count() >= 140);

        let meta = TargetRepoMeta {
            visibility: RepoVisibility::Public,
            github_web_url: None,
            display_remote: Some(long_remote),
            repo_parent_path: None,
            repo_leaf_name: None,
        };
        let header = slim_header(SlimHeaderProps {
            auth_mode: AuthMode::Gh,
            account: None,
            avatar_handle: None,
            target_meta: meta,
            is_git_repo: true,
            repo_chip_tone: RepoChipTone::Ready,
            ahead_count: 12,
            selected_step_id: StepId::Push,
            active_drawer: None,
            is_syncing: false,
            spinner_phase: 0.0,
            reduced_motion: true,
            interactive_chips: true,
            on_toggle_drawer: |tab| tab,
        });

        let root = overlay_harness::layout(header, Size::new(960.0, 200.0));
        assert!(root.bounds().width <= 960.5);

        // Find the `↑12` pill container node (`IconLabelTrailingRow` child[2]) inside `repo_chip`.
        // root(header container) -> column -> [header_row container, bottom_hairline]
        // header_row -> split_wrap_row -> [left_group, right_row]
        // right_row -> [repo_chip button, guide_chip button]
        // repo_chip -> IconLabelTrailingRow -> [leading, label, ahead_pill]
        let col = &root.children()[0];
        let header_row = &col.children()[0];
        let split_row = &header_row.children()[0];
        let right_row = &split_row.children()[1];
        let repo_chip = &right_row.children()[0];
        assert!(
            repo_chip.bounds().x + repo_chip.bounds().width <= 960.5,
            "repo_chip overflowed 960px: {:?}",
            repo_chip.bounds()
        );
        let icon_label_trailing = &repo_chip.children()[0];
        let ahead_pill = &icon_label_trailing.children()[2];
        let pill_bounds = ahead_pill.bounds();
        assert!(
            pill_bounds.width >= 26.0,
            "ahead_pill starved: width={}",
            pill_bounds.width
        );
        assert!(
            pill_bounds.height <= 22.0,
            "ahead_pill wrapped vertically: height={}",
            pill_bounds.height
        );
    }
}
