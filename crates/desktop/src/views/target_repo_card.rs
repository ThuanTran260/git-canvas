use git_canvas_core::gh_cli::evaluate_email_match;
use git_canvas_core::models::{EmailMatchStatus, GitHubAccountStatus, RepoStatus};
use git_canvas_core::services::is_allowed_external_url;
use git_canvas_core::workflow::{RepoFocusTarget, RepoVisibility, TargetRepoMeta};
use iced::widget::{button, column, container, row, space, svg, text};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::anim::AnimState;
use crate::icons;
use crate::theme::{self, colors};

pub fn safe_github_open_url(meta: &TargetRepoMeta) -> Option<&str> {
    meta.github_web_url
        .as_deref()
        .filter(|url| is_allowed_external_url(url))
}

pub struct TargetRepoCardProps<'a, 'b, Message> {
    pub status: Option<&'a RepoStatus>,
    pub meta: &'b TargetRepoMeta,
    pub account: Option<&'a GitHubAccountStatus>,
    pub anim: &'a AnimState,
    pub is_pushing: bool,
    pub on_focus_repo: Box<dyn Fn(RepoFocusTarget) -> Message + 'a>,
    pub on_open_external_url: Box<dyn Fn(String) -> Message + 'a>,
}

fn default_unauthenticated_account() -> GitHubAccountStatus {
    GitHubAccountStatus {
        gh_installed: false,
        authenticated: false,
        login: None,
        name: None,
        avatar_url: None,
        html_url: None,
        user_id: None,
        noreply_email: None,
        verified_emails: Vec::new(),
        email_scope_missing: false,
        error: None,
    }
}

fn pill<'a, Message: 'a>(
    label: impl Into<String>,
    text_color: Color,
    bg_color: Color,
    border_color: Color,
) -> Element<'a, Message> {
    container(text(label.into()).size(11).color(text_color))
        .padding([2, 8])
        .style(move |_| container::Style {
            background: Some(Background::Color(bg_color)),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 999.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn transfer_indicator<'a, Message: 'a>(
    remote_label: Option<&str>,
    is_pushing: bool,
    anim: &AnimState,
) -> Element<'a, Message> {
    let glow = if anim.reduced_motion {
        0.0
    } else {
        anim.push_glow.clamp(0.0, 1.0)
    };

    let active_idx = if is_pushing && !anim.reduced_motion {
        Some(((anim.spinner_phase * 3.0).floor() as usize) % 3)
    } else {
        None
    };

    let mut chevrons = row![].spacing(1).align_y(Alignment::Center);
    for idx in 0..3 {
        let color = if glow > 0.05 || active_idx == Some(idx) {
            colors::ACCENT_GREEN
        } else if is_pushing {
            colors::ACCENT_BLUE
        } else {
            colors::TEXT_MUTED
        };
        chevrons = chevrons.push(
            svg(icons::chevron_right_handle())
                .width(12)
                .height(12)
                .style(move |_, _| svg::Style { color: Some(color) }),
        );
    }

    let has_remote = remote_label.is_some();
    let target_label = if has_remote {
        "GitHub"
    } else {
        "Chưa có remote"
    };

    let border_color = if glow > 0.05 {
        Color {
            a: 0.45 + 0.55 * glow,
            ..colors::ACCENT_GREEN
        }
    } else if is_pushing {
        colors::ACCENT_BLUE.scale_alpha(0.7)
    } else {
        colors::BORDER
    };

    let bg_color = if glow > 0.05 {
        colors::ACCENT_GREEN_DIM.scale_alpha(0.25 * glow)
    } else {
        colors::BG_CANVAS
    };

    container(
        row![
            text("Local")
                .font(theme::MONO_FONT)
                .size(11)
                .color(colors::TEXT_PRIMARY),
            space::horizontal(),
            chevrons,
            space::horizontal(),
            svg(icons::github_handle())
                .width(12)
                .height(12)
                .style(move |_, _| svg::Style {
                    color: Some(if glow > 0.05 {
                        colors::ACCENT_GREEN
                    } else if has_remote {
                        colors::TEXT_PRIMARY
                    } else {
                        colors::TEXT_MUTED
                    }),
                }),
            text(target_label)
                .font(theme::MONO_FONT)
                .size(11)
                .color(if glow > 0.05 {
                    colors::ACCENT_GREEN
                } else if has_remote {
                    colors::TEXT_PRIMARY
                } else {
                    colors::TEXT_MUTED
                }),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(bg_color)),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

/// A refused repo reports no branch, so the refusal is named instead of a detached HEAD.
fn branch_label(status: &RepoStatus) -> String {
    if status.unsafe_config_key.is_some() {
        "Repo bị từ chối".to_string()
    } else if status.is_detached_head {
        "HEAD rời".to_string()
    } else {
        status
            .branch
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("HEAD rời")
            .to_string()
    }
}

pub fn target_repo_card<'a, 'b, Message: Clone + 'a>(
    props: TargetRepoCardProps<'a, 'b, Message>,
) -> Element<'a, Message> {
    let header_row = row![
        text("REPO ĐÍCH").size(11).color(colors::TEXT_MUTED),
        space::horizontal(),
    ]
    .align_y(Alignment::Center);

    let Some(status) = props.status.filter(|s| s.is_git_repo) else {
        let focus_repo_msg = (props.on_focus_repo)(RepoFocusTarget::Repo);
        return container(
            column![
                header_row,
                text("Chưa chọn repo đích")
                    .size(13)
                    .color(colors::TEXT_PRIMARY),
                text("Chọn hoặc khởi tạo một git repository riêng để chứa commit đóng góp.")
                    .size(12)
                    .color(colors::TEXT_MUTED),
                button(text("Chọn ở Bước 2 →").size(12))
                    .padding([6, 11])
                    .style(theme::primary_button_style)
                    .on_press(focus_repo_msg),
            ]
            .spacing(8),
        )
        .padding(14)
        .width(Length::Fill)
        .style(theme::card_style)
        .into();
    };

    let branch_label = branch_label(status);

    let leaf_name = props
        .meta
        .repo_leaf_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(status.repo_path.as_str())
        .to_string();

    let mut path_details = column![].spacing(2).width(Length::Fill);
    if let Some(parent) = props
        .meta
        .repo_parent_path
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        path_details = path_details.push(
            text(parent.to_string())
                .font(theme::MONO_FONT)
                .size(11)
                .color(colors::TEXT_MUTED)
                .wrapping(text::Wrapping::Glyph),
        );
    }
    path_details = path_details.push(
        row![
            text(leaf_name)
                .font(theme::MONO_FONT)
                .size(13)
                .color(colors::TEXT_PRIMARY),
            space::horizontal(),
            pill(
                branch_label,
                colors::ACCENT_BLUE,
                colors::BG_ELEVATED,
                colors::BORDER,
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    );

    let local_path_row = row![
        svg(icons::folder_handle())
            .width(15)
            .height(15)
            .style(|_, _| svg::Style {
                color: Some(colors::ACCENT_BLUE),
            }),
        path_details,
    ]
    .spacing(8)
    .align_y(Alignment::Start);

    let transfer_row = transfer_indicator(
        props.meta.display_remote.as_deref(),
        props.is_pushing,
        props.anim,
    );

    let remote_row: Element<'a, Message> = if let Some(remote_label) = props
        .meta
        .display_remote
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        let (vis_label, vis_color) = match props.meta.visibility {
            RepoVisibility::Private => ("Private", colors::WARNING),
            RepoVisibility::Public => ("Public", colors::ACCENT_GREEN),
            RepoVisibility::Unknown => ("Remote", colors::TEXT_MUTED),
        };

        let mut remote_actions = row![
            button(text("Đổi").size(11))
                .padding([4, 8])
                .style(theme::secondary_button_style)
                .on_press((props.on_focus_repo)(RepoFocusTarget::Origin)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if let Some(web_url) = safe_github_open_url(props.meta) {
            remote_actions = remote_actions.push(
                button(text("Mở trên GitHub ↗").size(11))
                    .padding([4, 9])
                    .style(theme::secondary_button_style)
                    .on_press((props.on_open_external_url)(web_url.to_string())),
            );
        }

        column![
            row![
                text(remote_label.to_string())
                    .font(theme::MONO_FONT)
                    .size(12)
                    .color(colors::TEXT_PRIMARY)
                    .wrapping(text::Wrapping::Glyph),
                space::horizontal(),
                pill(
                    vis_label,
                    vis_color,
                    colors::BG_ELEVATED,
                    vis_color.scale_alpha(0.5),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            remote_actions,
        ]
        .spacing(6)
        .into()
    } else {
        row![
            text("Chưa gắn Origin")
                .size(12)
                .color(colors::WARNING),
            space::horizontal(),
            button(text("Gắn Origin").size(11))
                .padding([4, 9])
                .style(theme::primary_button_style)
                .on_press((props.on_focus_repo)(RepoFocusTarget::Origin)),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    };

    let commits_count = props.anim.commits_display();
    let ahead_count = props.anim.ahead_display();
    let counters_row = row![
        text(format!("{commits_count} commit"))
            .font(theme::MONO_FONT)
            .size(12)
            .color(colors::TEXT_PRIMARY),
        space::horizontal(),
        text(format!("↑ {ahead_count} chờ push"))
            .font(theme::MONO_FONT)
            .size(12)
            .color(if ahead_count > 0 {
                colors::ACCENT_BLUE
            } else {
                colors::TEXT_MUTED
            }),
    ]
    .align_y(Alignment::Center);

    let fallback_account = default_unauthenticated_account();
    let account_ref = props.account.unwrap_or(&fallback_account);
    let email_eval = evaluate_email_match(&status.author_email, account_ref);
    let (email_label, email_color) = match email_eval.status {
        EmailMatchStatus::Matched => ("Email khớp", colors::ACCENT_GREEN),
        EmailMatchStatus::NoreplyMatched => ("Noreply khớp", colors::ACCENT_GREEN),
        EmailMatchStatus::Mismatch => ("Email lệch", colors::WARNING),
        EmailMatchStatus::Unknown => ("Chưa đối chiếu email", colors::TEXT_MUTED),
    };

    let (clean_label, clean_color) = if status.is_working_tree_clean {
        ("Repo rỗng / sạch", colors::ACCENT_GREEN)
    } else {
        ("Working tree có thay đổi", colors::WARNING)
    };

    let pills_row = row![
        pill(
            email_label,
            email_color,
            colors::BG_ELEVATED,
            email_color.scale_alpha(0.45),
        ),
        pill(
            clean_label,
            clean_color,
            colors::BG_ELEVATED,
            clean_color.scale_alpha(0.45),
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut content = column![
        header_row,
        local_path_row,
        transfer_row,
        remote_row,
        counters_row,
        pills_row,
    ]
    .spacing(10);

    if props.meta.visibility == RepoVisibility::Private {
        let reminder = container(
            text(
                "Repo Private: nhớ bật \"Include private contributions\" trên trang cá nhân GitHub để các ô xanh hiển thị công khai.",
            )
            .size(11)
            .color(colors::WARNING),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(colors::WARNING.scale_alpha(0.10))),
            border: Border {
                color: colors::WARNING.scale_alpha(0.45),
                width: 1.0,
                radius: 6.0.into(),
            },
            ..container::Style::default()
        });
        content = content.push(reminder);
    }

    let glow = if props.anim.reduced_motion {
        0.0
    } else {
        props.anim.push_glow.clamp(0.0, 1.0)
    };

    container(content)
        .padding(14)
        .width(Length::Fill)
        .style(move |theme| {
            let mut style = theme::card_style(theme);
            if glow > 0.05 {
                style.border.color = Color {
                    a: 0.45 + 0.55 * glow,
                    ..colors::ACCENT_GREEN
                };
            }
            style
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_canvas_core::models::{GitHubRepoSummary, RepoStatus};
    use git_canvas_core::services::is_allowed_external_url;
    use git_canvas_core::workflow::resolve_target_repo_meta;

    fn sample_status(remote_url: Option<&str>) -> RepoStatus {
        RepoStatus {
            repo_path: r"E:\Work\contribution-repo".to_string(),
            exists: true,
            is_git_repo: true,
            branch: Some("main".to_string()),
            is_detached_head: false,
            head_sha: Some("abc".to_string()),
            author_name: "Octo".to_string(),
            author_email: "octo@users.noreply.github.com".to_string(),
            remote_url: remote_url.map(str::to_string),
            remote_repo_label: None,
            ahead_count: 2,
            behind_count: 0,
            has_upstream: true,
            is_working_tree_clean: true,
            tracked_file_count: 0,
            total_commit_count: 5,
            unsafe_config_key: None,
            latest_batch: None,
        }
    }

    #[test]
    fn branch_label_shows_the_refusal_instead_of_detached_head() {
        let mut refused = sample_status(None);
        refused.branch = None;
        refused.unsafe_config_key = Some("include.path".to_string());
        assert_eq!(branch_label(&refused), "Repo bị từ chối");

        let mut detached = sample_status(None);
        detached.branch = None;
        detached.is_detached_head = true;
        assert_eq!(branch_label(&detached), "HEAD rời");

        assert_eq!(branch_label(&sample_status(None)), "main");
    }

    #[test]
    fn github_open_button_url_is_strictly_filtered() {
        let repos: Vec<GitHubRepoSummary> = Vec::new();

        let gh_status = sample_status(Some("https://github.com/octocat/hello-world.git"));
        let gh_meta = resolve_target_repo_meta(Some(&gh_status), &repos);
        assert_eq!(
            safe_github_open_url(&gh_meta),
            Some("https://github.com/octocat/hello-world")
        );

        let gitlab_status = sample_status(Some("https://gitlab.com/octocat/hello-world.git"));
        let gitlab_meta = resolve_target_repo_meta(Some(&gitlab_status), &repos);
        assert_eq!(gitlab_meta.github_web_url, None);
        assert_eq!(safe_github_open_url(&gitlab_meta), None);

        // Even if a TargetRepoMeta somehow held a dangerous URL, safe_github_open_url blocks it.
        let mut tampered = gh_meta.clone();
        tampered.github_web_url = Some("https://user:pass@github.com/octocat/hello".to_string());
        assert_eq!(safe_github_open_url(&tampered), None);

        tampered.github_web_url = Some("http://github.com/octocat/hello".to_string());
        assert_eq!(safe_github_open_url(&tampered), None);

        tampered.github_web_url = Some("https://evil.com/octocat/hello".to_string());
        assert_eq!(safe_github_open_url(&tampered), None);

        assert!(is_allowed_external_url("https://github.com/octocat/hello"));
        assert!(is_allowed_external_url("https://docs.github.com/en/get-started"));
        assert!(!is_allowed_external_url("https://user@github.com/octocat/hello"));
    }
}
