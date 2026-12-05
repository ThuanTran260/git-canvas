use git_canvas_core::models::{AuthMode, GitHubAccountStatus};
use git_canvas_core::workflow::{StepId, TargetRepoMeta};
use iced::widget::{button, container, image, row, space, svg, text};
use iced::{Alignment, Background, Border, Element, Length};

use crate::icons;
use crate::theme::{self, colors};
use crate::views::guide_zone::DrawerTab;

pub const HEADER_HEIGHT_PX: f32 = 44.0;
const CHIP_HEIGHT_PX: f32 = 30.0;
const CHIP_RADIUS_PX: f32 = 8.0;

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
    pub on_toggle_drawer: fn(DrawerTab) -> Message,
}

/// Chip look shared by the Repo and Guide buttons: 30 px tall, radius 8. An open chip gets a
/// blue border and a faint blue fill; a closed chip uses the neutral border and surface.
fn chip_style(open: bool) -> button::Style {
    let (background, border_color) = if open {
        (colors::ACCENT_BLUE.scale_alpha(0.12), colors::ACCENT_BLUE)
    } else {
        (colors::BG_SURFACE, colors::BORDER)
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: colors::TEXT_PRIMARY,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: CHIP_RADIUS_PX.into(),
        },
        ..button::Style::default()
    }
}

fn status_dot_color(tone: RepoChipTone) -> iced::Color {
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

fn pill_container<'a, Message: 'a>(
    content: Element<'a, Message>,
    bg: iced::Color,
    border_color: iced::Color,
) -> Element<'a, Message> {
    container(content)
        .padding([3, 9])
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 999.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

pub fn slim_header<'a, Message: Clone + 'a>(
    props: SlimHeaderProps<'a, Message>,
) -> Element<'a, Message> {
    let auth_chip: Element<'a, Message> = match props.auth_mode {
        AuthMode::Gh => {
            if let Some(login) = props
                .account
                .filter(|a| a.authenticated)
                .and_then(|a| a.login.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let avatar: Element<'a, Message> = if let Some(handle) = props.avatar_handle {
                    container(image(handle.clone()).width(22).height(22))
                        .width(22)
                        .height(22)
                        .style(|_| container::Style {
                            border: Border {
                                color: colors::BORDER,
                                width: 1.0,
                                radius: 11.0.into(),
                            },
                            ..container::Style::default()
                        })
                        .into()
                } else {
                    container(
                        text(monogram_char(login))
                            .size(11)
                            .color(colors::TEXT_PRIMARY),
                    )
                    .width(22)
                    .height(22)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .style(|_| container::Style {
                        background: Some(Background::Color(colors::ACCENT_GREEN_DIM)),
                        border: Border {
                            color: colors::ACCENT_GREEN,
                            width: 1.0,
                            radius: 11.0.into(),
                        },
                        ..container::Style::default()
                    })
                    .into()
                };

                row![
                    avatar,
                    pill_container(
                        text(format!("@{login}"))
                            .size(12)
                            .color(colors::TEXT_PRIMARY)
                            .into(),
                        colors::BG_ELEVATED,
                        colors::BORDER,
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .into()
            } else {
                pill_container(
                    text("GitHub CLI")
                        .size(12)
                        .color(colors::TEXT_MUTED)
                        .into(),
                    colors::BG_SURFACE,
                    colors::BORDER,
                )
            }
        }
        AuthMode::Public => pill_container(
            text("Public")
                .size(12)
                .color(colors::ACCENT_BLUE)
                .into(),
            colors::BG_ELEVATED,
            colors::ACCENT_BLUE.scale_alpha(0.45),
        ),
        AuthMode::Pat => pill_container(
            text("PAT (RAM)")
                .size(12)
                .color(colors::WARNING)
                .into(),
            colors::BG_ELEVATED,
            colors::WARNING.scale_alpha(0.55),
        ),
    };

    let repo_open = props.active_drawer == Some(DrawerTab::Repo);
    let guide_open = props.active_drawer == Some(DrawerTab::Guide);

    let repo_dot: Element<'a, Message> = container(space())
        .width(7)
        .height(7)
        .style(move |_| container::Style {
            background: Some(Background::Color(status_dot_color(props.repo_chip_tone))),
            border: Border {
                radius: 3.5.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into();

    let mut repo_content = row![
        repo_dot,
        svg(icons::folder_handle())
            .width(13)
            .height(13)
            .style(|_, _| svg::Style {
                color: Some(colors::TEXT_MUTED),
            }),
        text(repo_chip_label(&props.target_meta, props.is_git_repo))
            .size(12)
            .color(colors::TEXT_PRIMARY),
    ]
    .spacing(6)
    .height(Length::Fill)
    .align_y(Alignment::Center);

    if let Some(ahead) = ahead_pill_text(props.ahead_count) {
        repo_content = repo_content.push(
            container(
                text(ahead)
                    .font(theme::MONO_FONT)
                    .size(11)
                    .color(colors::ACCENT_BLUE),
            )
            .padding([1, 6])
            .style(|_| container::Style {
                background: Some(Background::Color(colors::ACCENT_BLUE.scale_alpha(0.14))),
                border: Border {
                    radius: 6.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }),
        );
    }

    let repo_btn = button(repo_content)
        .padding([0, 10])
        .height(Length::Fixed(CHIP_HEIGHT_PX))
        .style(move |_, _| chip_style(repo_open))
        .on_press((props.on_toggle_drawer)(DrawerTab::Repo));

    let guide_btn = button(
        row![
            svg(icons::help_handle())
                .width(13)
                .height(13)
                .style(|_, _| svg::Style {
                    color: Some(colors::TEXT_MUTED),
                }),
            text(format!("Hướng dẫn · {}/5", props.selected_step_id.as_u8()))
                .size(12)
                .color(colors::TEXT_PRIMARY),
        ]
        .spacing(6)
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .padding([0, 10])
    .height(Length::Fixed(CHIP_HEIGHT_PX))
    .style(move |_, _| chip_style(guide_open))
    .on_press((props.on_toggle_drawer)(DrawerTab::Guide));

    let right_row = row![repo_btn, guide_btn]
        .spacing(8)
        .align_y(Alignment::Center);

    container(
        row![
            svg(icons::brand_handle()).width(22).height(22),
            text("Contribution Filler")
                .size(15)
                .color(colors::TEXT_PRIMARY),
            auth_chip,
            space::horizontal(),
            right_row,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(HEADER_HEIGHT_PX))
    .align_y(Alignment::Center)
    .into()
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
}
