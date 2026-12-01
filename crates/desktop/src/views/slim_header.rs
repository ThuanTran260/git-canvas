use git_canvas_core::models::{AuthMode, GitHubAccountStatus};
use git_canvas_core::workflow::{StepId, TargetRepoMeta};
use iced::widget::{button, container, image, row, space, svg, text};
use iced::{Alignment, Background, Border, Element, Length};

use crate::icons;
use crate::theme::{self, colors};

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

pub struct SlimHeaderProps<'a, 'b, Message> {
    pub auth_mode: AuthMode,
    pub account: Option<&'a GitHubAccountStatus>,
    pub avatar_handle: Option<&'a image::Handle>,
    pub reduced_motion: bool,
    pub is_narrow: bool,
    pub target_meta: &'b TargetRepoMeta,
    pub is_git_repo: bool,
    pub ahead_count: u32,
    pub selected_step_id: StepId,
    pub guide_drawer_open: bool,
    pub on_toggle_reduced_motion: Message,
    pub on_toggle_guide_drawer: Message,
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

pub fn slim_header<'a, 'b, Message: Clone + 'a>(
    props: SlimHeaderProps<'a, 'b, Message>,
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

    let motion_label = if props.reduced_motion {
        "Reduced Motion: ON"
    } else {
        "Reduced Motion"
    };

    let motion_btn = button(
        row![
            svg(icons::reduced_motion_handle())
                .width(13)
                .height(13)
                .style(move |_, _| svg::Style {
                    color: Some(if props.reduced_motion {
                        colors::ACCENT_BLUE
                    } else {
                        colors::TEXT_MUTED
                    }),
                }),
            text(motion_label).size(12).color(if props.reduced_motion {
                colors::TEXT_PRIMARY
            } else {
                colors::TEXT_MUTED
            }),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([5, 10])
    .style(theme::secondary_button_style)
    .on_press(props.on_toggle_reduced_motion);

    let mut right_row = row![].spacing(8).align_y(Alignment::Center);

    if props.is_narrow {
        let chip_repo = repo_chip_label(props.target_meta, props.is_git_repo);
        let drawer_text = format!(
            "{chip_repo} · ↑{} · Hướng dẫn {}/5",
            props.ahead_count,
            props.selected_step_id.as_u8()
        );
        let drawer_btn = button(
            row![
                svg(icons::folder_handle())
                    .width(13)
                    .height(13)
                    .style(|_, _| svg::Style {
                        color: Some(colors::ACCENT_BLUE),
                    }),
                text(drawer_text).size(12).color(colors::TEXT_PRIMARY),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([5, 10])
        .style(move |theme, status| {
            let mut style = theme::secondary_button_style(theme, status);
            if props.guide_drawer_open {
                style.border.color = colors::ACCENT_BLUE;
            }
            style
        })
        .on_press(props.on_toggle_guide_drawer);

        right_row = right_row.push(drawer_btn);
    }

    right_row = right_row.push(motion_btn);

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
    .height(Length::Fixed(40.0))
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
}
