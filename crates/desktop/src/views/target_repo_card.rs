use std::cell::Cell;

use git_canvas_core::gh_cli::evaluate_email_match;
use git_canvas_core::models::{EmailMatchStatus, GitHubAccountStatus, RepoStatus};
use git_canvas_core::services::is_allowed_external_url;
use git_canvas_core::workflow::{RepoFocusTarget, RepoVisibility, TargetRepoMeta};
use iced::widget::{button, canvas, column, container, row, space, text};
use iced::{Alignment, Border, Color, Element, Length, Point, Rectangle, Size, Theme};

use crate::anim::{self, AnimState};
use crate::glass;
use crate::icons::{self, IconKind};
use crate::theme::{self, colors, tokens};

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
        .style(glass::tinted_pill_style(bg_color, border_color))
        .into()
}

fn transfer_shimmer_pill(width: f32, shimmer_phase: f32) -> (f32, f32) {
    let pill_w = (width * 0.36).clamp(18.0, 48.0).min(width.max(18.0));
    let eased = anim::ease_in_out_sine(shimmer_phase.rem_euclid(1.0));
    let x = -pill_w + (width + pill_w) * eased;
    (x, pill_w)
}

#[derive(Debug, Clone, Copy)]
struct TransferRailProgram {
    is_pushing: bool,
    shimmer_phase: f32,
    glow: f32,
    reduced_motion: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TransferRailKey {
    is_pushing: bool,
    shimmer_bits: u32,
    glow_bits: u32,
    reduced_motion: bool,
    width_bits: u32,
    height_bits: u32,
}

#[derive(Default)]
struct TransferRailCacheState {
    cache: canvas::Cache,
    last_key: Cell<Option<TransferRailKey>>,
}

impl<Message> canvas::Program<Message> for TransferRailProgram {
    type State = TransferRailCacheState;

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let shimmer_bits = if self.is_pushing && !self.reduced_motion {
            self.shimmer_phase.to_bits()
        } else {
            0
        };
        let key = TransferRailKey {
            is_pushing: self.is_pushing,
            shimmer_bits,
            glow_bits: self.glow.to_bits(),
            reduced_motion: self.reduced_motion,
            width_bits: bounds.width.to_bits(),
            height_bits: bounds.height.to_bits(),
        };
        if state.last_key.get() != Some(key) {
            state.cache.clear();
            state.last_key.set(Some(key));
        }

        vec![state.cache.draw(renderer, bounds.size(), |frame| {
            if bounds.width <= 0.0 || bounds.height <= 0.0 {
                return;
            }

            let track_h = 3.0_f32.min(bounds.height);
            let track_y = (bounds.height - track_h) * 0.5;
            let track_size = Size::new(bounds.width, track_h);
            let radius = (track_h * 0.5).into();
            let track_path =
                canvas::Path::rounded_rectangle(Point::new(0.0, track_y), track_size, radius);

            if self.is_pushing {
                if self.reduced_motion {
                    frame.fill(&track_path, colors::ACCENT_BLUE.scale_alpha(0.75));
                } else {
                    frame.fill(&track_path, colors::ACCENT_BLUE.scale_alpha(0.24));
                    let (x, pill_w) = transfer_shimmer_pill(bounds.width, self.shimmer_phase);
                    let clip_rect = Rectangle::new(Point::new(0.0, track_y), track_size);
                    frame.with_clip(clip_rect, |clipped| {
                        let pill = canvas::Path::rounded_rectangle(
                            Point::new(x, track_y),
                            Size::new(pill_w, track_h),
                            radius,
                        );
                        clipped.fill(&pill, colors::ACCENT_BLUE);
                    });
                }
            } else if self.glow > 0.05 {
                frame.fill(&track_path, colors::ACCENT_GREEN.scale_alpha(0.45 + 0.55 * self.glow));
            } else {
                frame.fill(&track_path, colors::BORDER);
            }
        })]
    }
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

    let rail: Element<'a, Message> = canvas(TransferRailProgram {
        is_pushing,
        shimmer_phase: anim.shimmer_phase,
        glow,
        reduced_motion: anim.reduced_motion,
    })
    .width(Length::Fill)
    .height(Length::Fixed(10.0))
    .into();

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

    let github_icon_color = if glow > 0.05 {
        colors::ACCENT_GREEN
    } else if has_remote {
        colors::TEXT_PRIMARY
    } else {
        colors::TEXT_MUTED
    };

    container(
        row![
            text("Local")
                .font(theme::MONO_FONT_MEDIUM)
                .size(11)
                .color(colors::TEXT_PRIMARY),
            rail,
            icons::icon(IconKind::GitHub, 12.0, github_icon_color),
            text(target_label)
                .font(theme::MONO_FONT_MEDIUM)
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
    .style(move |theme| {
        if glow > 0.05 {
            container::Style {
                background: Some(glass::vertical_gradient_bg(&[
                    (0.0, glass::blend_color(bg_color, Color::WHITE, 0.06)),
                    (0.50, bg_color),
                    (1.0, glass::blend_color(bg_color, Color::BLACK, 0.06)),
                ])),
                border: Border {
                    color: border_color,
                    width: 1.0,
                    radius: 6.0.into(),
                },
                snap: true,
                ..container::Style::default()
            }
        } else {
            glass::sub_card_style(theme)
        }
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
                    .style(glass::primary_button_style)
                    .on_press(focus_repo_msg),
            ]
            .spacing(8),
        )
        .padding(14)
        .width(Length::Fill)
        .style(glass::card_style)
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
                .color(colors::TEXT_PRIMARY)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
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
        icons::icon(IconKind::Folder, 15.0, colors::ACCENT_BLUE),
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
                .style(glass::secondary_button_style)
                .on_press((props.on_focus_repo)(RepoFocusTarget::Origin)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if let Some(web_url) = safe_github_open_url(props.meta) {
            remote_actions = remote_actions.push(
                button(text("Mở trên GitHub ↗").size(11))
                    .padding([4, 9])
                    .style(glass::secondary_button_style)
                    .on_press((props.on_open_external_url)(web_url.to_string())),
            );
        }

        column![
            row![
                text(remote_label.to_string())
                    .font(theme::MONO_FONT)
                    .size(12)
                    .color(colors::TEXT_PRIMARY)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
                pill(
                    vis_label,
                    vis_color,
                    colors::BG_ELEVATED,
                    vis_color.scale_alpha(tokens::PILL_BORDER_ALPHA),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            remote_actions.wrap().vertical_spacing(6),
        ]
        .spacing(6)
        .into()
    } else {
        row![
            text("Chưa gắn Origin")
                .size(12)
                .color(colors::WARNING)
                .width(Length::Fill),
            button(text("Gắn Origin").size(11))
                .padding([4, 9])
                .style(glass::primary_button_style)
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
            email_color.scale_alpha(tokens::PILL_BORDER_ALPHA),
        ),
        pill(
            clean_label,
            clean_color,
            colors::BG_ELEVATED,
            clean_color.scale_alpha(tokens::PILL_BORDER_ALPHA),
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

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
        .style(glass::banner_style(colors::WARNING));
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
            let mut style = glass::card_style(theme);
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

    #[test]
    fn transfer_shimmer_pill_sweeps_across_clipped_track_bounds() {
        let width = 120.0;
        let (x0, pill_w) = transfer_shimmer_pill(width, 0.0);
        assert!((x0 + pill_w).abs() < 0.01, "starts off left edge: x0={x0}, w={pill_w}");

        let (x_mid, _) = transfer_shimmer_pill(width, 0.5);
        assert!(x_mid > 0.0 && x_mid + pill_w < width, "centered mid-sweep: x_mid={x_mid}");

        let (x1, _) = transfer_shimmer_pill(width, 0.99);
        assert!(
            x1 + pill_w > width && x1 > width - pill_w * 0.1,
            "near-exit past right edge at phase 0.99: x1={x1}, pill_w={pill_w}"
        );

        let (x_wrap, w_wrap) = transfer_shimmer_pill(width, 1.0);
        assert!(
            (x_wrap - x0).abs() < 0.01 && (w_wrap - pill_w).abs() < 0.01,
            "phase 1.0 wraps back to phase 0.0: x_wrap={x_wrap}, x0={x0}"
        );
    }

    #[test]
    fn transfer_rail_and_card_draw_cleanly_for_idle_push_glow_and_reduced_motion() {
        crate::theme::register_bundled_fonts_for_test();
        let mut renderer: iced::Renderer =
            iced_tiny_skia::Renderer::new(theme::UI_FONT, iced::Pixels(13.0));
        let theme = crate::theme::dark_theme();
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(140.0, 10.0));

        let programs = [
            TransferRailProgram {
                is_pushing: false,
                shimmer_phase: 0.0,
                glow: 0.0,
                reduced_motion: false,
            },
            TransferRailProgram {
                is_pushing: true,
                shimmer_phase: 0.4,
                glow: 0.0,
                reduced_motion: false,
            },
            TransferRailProgram {
                is_pushing: true,
                shimmer_phase: 0.4,
                glow: 0.0,
                reduced_motion: true,
            },
            TransferRailProgram {
                is_pushing: false,
                shimmer_phase: 0.0,
                glow: 0.8,
                reduced_motion: false,
            },
        ];

        for prog in programs {
            let state = TransferRailCacheState::default();
            let geoms = <TransferRailProgram as canvas::Program<()>>::draw(
                &prog,
                &state,
                &renderer,
                &theme,
                bounds,
                iced::mouse::Cursor::Unavailable,
            );
            assert_eq!(geoms.len(), 1);
        }

        let status = sample_status(Some("https://github.com/octocat/hello-world.git"));
        let meta = resolve_target_repo_meta(Some(&status), &[]);
        let anim = AnimState {
            shimmer_phase: 0.5,
            ..AnimState::default()
        };
        let card: Element<'_, ()> = target_repo_card(TargetRepoCardProps {
            status: Some(&status),
            meta: &meta,
            account: None,
            anim: &anim,
            is_pushing: true,
            on_focus_repo: Box::new(|_| ()),
            on_open_external_url: Box::new(|_| ()),
        });
        let mut ui = iced_runtime::UserInterface::build(
            card,
            Size::new(340.0, 320.0),
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
        ui.draw(
            &mut renderer,
            &theme,
            &iced_runtime::core::renderer::Style {
                text_color: colors::TEXT_PRIMARY,
            },
            iced::mouse::Cursor::Unavailable,
        );
    }
}
