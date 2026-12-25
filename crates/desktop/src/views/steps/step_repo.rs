use git_canvas_core::t;
use git_canvas_core::draft::{
    form_value, is_author_save_disabled, is_origin_save_disabled, is_repo_path_unbound,
};
use git_canvas_core::gh_cli::evaluate_email_match;
use git_canvas_core::git::unsafe_repo_config_message;
use git_canvas_core::models::{
    EmailMatchStatus, GitHubAccountStatus, GitHubRepoSummary, RepoStatus,
};
use git_canvas_core::workflow::{RepoFocusTarget, StepId};
use iced::widget::{column, container, pick_list, row, text, text_input};
use iced::{Element, Font, Length, Theme};

use crate::widgets::pressable::{pressable, ButtonKind};
use crate::glass;
use crate::theme::{self, role};
use crate::widgets::wave_link::acted;
use crate::widgets::dropdown::dropdown;
use crate::widgets::field::field;
use crate::views::inspector::ACTION_H;
use crate::views::split_wrap_row;
use crate::widgets::notice::{with_notice, Notice};
use crate::views::steps::{
    grouped_list, input_style, pick_list_menu_style, pick_list_style, status_pill,
    sub_card, Stagger,
};

pub const REPO_PATH_INPUT_ID: &str = "repo-path-input";
pub const ORIGIN_URL_INPUT_ID: &str = "origin-url-input";

fn unbound_repo_hint() -> &'static str {
    t!(
            "Bạn đã thay đổi đường dẫn — hãy bấm 'Gắn Repo này' hoặc 'Khởi tạo Repo mới' trước khi lưu Author / Origin.",
            "You changed the path — press 'Use this repo' or 'Create new repo' before saving the author or origin."
        )
}

pub fn focus_target_id(target: RepoFocusTarget) -> &'static str {
    match target {
        RepoFocusTarget::Repo => REPO_PATH_INPUT_ID,
        RepoFocusTarget::Origin => ORIGIN_URL_INPUT_ID,
    }
}

pub fn should_show_origin_editor(remote_url: Option<&str>, editing_origin: bool) -> bool {
    editing_origin || remote_url.is_none_or(|url| url.trim().is_empty())
}

/// Refusal text shown on Step 2 when the bound repository carries config the tool
/// will not run Git with.
pub fn unsafe_config_refusal(status: Option<&RepoStatus>) -> Option<String> {
    status
        .and_then(|s| s.unsafe_config_key.as_deref())
        .map(unsafe_repo_config_message)
}

fn unauthenticated_account() -> GitHubAccountStatus {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoPickOption {
    pub full_name: String,
    pub private: bool,
    pub clone_url: String,
}

impl std::fmt::Display for RepoPickOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.private {
            write!(f, "{} (Private)", self.full_name)
        } else {
            f.write_str(&self.full_name)
        }
    }
}

pub struct StepRepoProps<'a, Message> {
    pub config_loaded: bool,
    pub config_loading: bool,
    pub config_error: Option<&'a str>,
    pub busy: bool,
    pub bound_repo_path: &'a str,
    pub repo_path_draft: Option<&'a str>,
    pub author_name_draft: Option<&'a str>,
    pub author_email_draft: Option<&'a str>,
    pub remote_url_draft: Option<&'a str>,
    pub editing_origin: bool,
    pub repo_status: Option<&'a RepoStatus>,
    pub account: Option<&'a GitHubAccountStatus>,
    pub repos: &'a [GitHubRepoSummary],
    pub repos_loading: bool,
    pub repos_error: Option<&'a str>,
    pub step2_done: bool,
    pub on_retry_config: Message,
    pub on_repo_path_input: fn(String) -> Message,
    pub on_pick_folder: Message,
    pub on_bind_repo: Message,
    pub on_init_repo: Message,
    pub on_author_name_input: fn(String) -> Message,
    pub on_author_email_input: fn(String) -> Message,
    pub on_use_noreply: fn(String) -> Message,
    pub on_save_author: Message,
    pub on_remote_url_input: fn(String) -> Message,
    pub on_start_edit_origin: Message,
    pub on_cancel_edit_origin: Message,
    pub on_save_origin: Message,
    pub on_select_gh_repo: fn(RepoPickOption) -> Message,
    pub on_refresh_repos: Message,
    pub on_select_step: fn(StepId) -> Message,
    pub stagger: Stagger,
}

/// Step 2's detail area: what Git reports about the bound repository.
pub fn repo_detail<'a, Message: 'a>(status: Option<&'a RepoStatus>) -> Vec<Element<'a, Message>> {
    // A refused or missing repository has no facts worth trusting.
    let Some(status) = status.filter(|s| s.is_git_repo && s.unsafe_config_key.is_none()) else {
        return vec![sub_card(
            text(t!(
                "Chưa có git repository hợp lệ để hiển thị chi tiết.",
                "There is no valid git repository to show."
            ))
                .size(12)
                .color(role::SECONDARY_LABEL),
        )];
    };

    let fact = |label: &'static str, value: String, font: Font| -> Element<'a, Message> {
        row![
            text(label)
                .size(12)
                .color(role::SECONDARY_LABEL)
                .width(Length::Fixed(FACT_LABEL_W)),
            text(value)
                .font(font)
                .size(12)
                .color(role::LABEL)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(12)
        .into()
    };
    let branch = match (&status.branch, status.is_detached_head) {
        (_, true) => t!("HEAD rời", "Detached HEAD").to_string(),
        (Some(branch), false) => branch.clone(),
        (None, false) => "—".to_string(),
    };
    let head = status
        .head_sha
        .as_deref()
        .map_or("—", |sha| sha.get(..7).unwrap_or(sha));
    let tree = if status.is_working_tree_clean {
        t!("Sạch", "Clean")
    } else {
        t!("Không rỗng / có thay đổi", "Not empty / has changes")
    };

    vec![grouped_list([
        fact(t!("Đường dẫn", "Path"), status.repo_path.clone(), theme::MONO_FONT),
        fact(t!("Nhánh", "Branch"), branch, theme::UI_FONT),
        fact("HEAD", head.to_string(), theme::MONO_FONT),
        fact(
            "Remote origin",
            status.remote_url.clone().unwrap_or_else(|| "—".to_string()),
            theme::MONO_FONT,
        ),
        fact(t!("Chờ push", "To push"), status.ahead_count.to_string(), theme::MONO_FONT),
        fact(t!("Phía sau remote", "Behind remote"), status.behind_count.to_string(), theme::MONO_FONT),
        fact(t!("Tổng commit", "Total commits"), status.total_commit_count.to_string(), theme::MONO_FONT),
        fact(t!("Tệp được theo dõi", "Tracked files"), status.tracked_file_count.to_string(), theme::MONO_FONT),
        fact("Working tree", tree.to_string(), theme::UI_FONT),
    ])]
}

const FACT_LABEL_W: f32 = 132.0;

/// The button Step 2 promotes to the action row. Every other button stays in the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RepoAction {
    Init,
    SaveAuthor,
    SaveOrigin,
    NextStep,
}

/// What Step 2's fields hold and which of its buttons may be pressed.
struct RepoForm<'a> {
    repo_path: &'a str,
    author_name: &'a str,
    author_email: &'a str,
    remote_url: &'a str,
    existing_remote: Option<&'a str>,
    repo_unbound: bool,
    can_modify_repo_path: bool,
    author_disabled: bool,
    origin_disabled: bool,
    show_origin_editor: bool,
    action: RepoAction,
}

fn repo_form<'a, Message>(props: &StepRepoProps<'a, Message>) -> RepoForm<'a> {
    let is_git_repo = props.repo_status.is_some_and(|s| s.is_git_repo);
    let repo_path = form_value(props.repo_path_draft, props.bound_repo_path);
    let repo_unbound = is_repo_path_unbound(repo_path, props.bound_repo_path);

    let saved_name = props.repo_status.map_or("", |s| s.author_name.as_str());
    let saved_email = props.repo_status.map_or("", |s| s.author_email.as_str());
    let author_name = form_value(props.author_name_draft, saved_name);
    let author_email = form_value(props.author_email_draft, saved_email);
    let author_pending = author_name != saved_name
        || author_email != saved_email
        || saved_name.trim().is_empty()
        || saved_email.trim().is_empty();

    let saved_remote = props.repo_status.and_then(|s| s.remote_url.as_deref());
    let remote_url = form_value(props.remote_url_draft, saved_remote.unwrap_or(""));
    let existing_remote = saved_remote.filter(|s| !s.trim().is_empty());
    let show_origin_editor = should_show_origin_editor(existing_remote, props.editing_origin);

    let action = if repo_unbound || !is_git_repo {
        RepoAction::Init
    } else if author_pending {
        RepoAction::SaveAuthor
    } else if show_origin_editor && !(props.step2_done && remote_url.trim().is_empty()) {
        RepoAction::SaveOrigin
    } else if props.step2_done {
        RepoAction::NextStep
    } else {
        RepoAction::SaveAuthor
    };

    RepoForm {
        repo_path,
        author_name,
        author_email,
        remote_url,
        existing_remote,
        repo_unbound,
        can_modify_repo_path: props.config_loaded && !props.busy && !repo_path.trim().is_empty(),
        author_disabled: is_author_save_disabled(
            props.config_loaded,
            props.busy,
            is_git_repo,
            repo_path,
            props.bound_repo_path,
        ),
        origin_disabled: is_origin_save_disabled(
            props.config_loaded,
            props.busy,
            is_git_repo,
            repo_path,
            props.bound_repo_path,
            remote_url,
        ),
        show_origin_editor,
        action,
    }
}

/// Step 2's action row primary: the one thing the repository needs next.
pub fn repo_primary<'a, Message: Clone + 'a>(
    props: StepRepoProps<'a, Message>,
) -> Element<'a, Message> {
    let form = repo_form(&props);
    let (label, on_press) = match form.action {
        RepoAction::Init => (
            t!("Khởi tạo Repo mới", "Create new repo"),
            form.can_modify_repo_path.then_some(props.on_init_repo),
        ),
        RepoAction::SaveAuthor => (
            t!("Lưu Author Local", "Save local author"),
            (!form.author_disabled).then_some(props.on_save_author),
        ),
        RepoAction::SaveOrigin => (
            t!("Lưu Origin", "Save origin"),
            (!form.origin_disabled).then_some(props.on_save_origin),
        ),
        RepoAction::NextStep => (
            t!("Tiếp sang Bước 3 →", "Go to Step 3 →"),
            Some((props.on_select_step)(StepId::Paint)),
        ),
    };
    let mut btn = pressable(
        container(text(label).font(theme::UI_FONT_SEMIBOLD).size(12))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        ButtonKind::Primary,
        None,
    )
    .padding([0, 8])
    .width(Length::Fill)
    .height(Length::Fixed(ACTION_H));
    if let Some(message) = on_press {
        btn = btn.on_press(message);
    }
    btn.into()
}

/// A secondary button spanning the inspector, inert without `on_press`.
fn wide_button<'a, Message: Clone + 'a>(
    label: &'a str,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let mut btn = pressable(text(label).size(12).width(Length::Fill).center(), ButtonKind::Secondary, None)
        .padding([6, 11])
        .width(Length::Fill);
    if let Some(message) = on_press {
        btn = btn.on_press(message);
    }
    btn.into()
}

/// Step 2's inspector body: the folder, the author and the origin.
pub fn step_repo<'a, Message: Clone + 'a>(props: StepRepoProps<'a, Message>) -> Element<'a, Message> {
    let form = repo_form(&props);
    let stagger = props.stagger;
    let mut blocks: Vec<Element<'a, Message>> = Vec::new();

    if !props.config_loaded {
        let error_msg = props
            .config_error
            .unwrap_or(t!(
                "Không thể tải cấu hình repository cục bộ.",
                "Could not load the local repository settings."
            ));
        let retry_label = if props.config_loading {
            t!("Đang tải…", "Loading…")
        } else {
            t!("Thử lại", "Try again")
        };

        blocks.push(sub_card(
            column![
                text(error_msg)
                    .size(12)
                    .color(glass::readable_accent_text(role::DANGER))
                    .wrapping(text::Wrapping::WordOrGlyph),
                wide_button(
                    retry_label,
                    (!props.config_loading).then_some(props.on_retry_config),
                ),
            ]
            .spacing(8),
        ));
    }

    // Block 1: Repo Path
    let refusal = unsafe_config_refusal(props.repo_status);
    let path_badge = match props.repo_status {
        Some(_) if refusal.is_some() => status_pill(t!("Repo bị từ chối", "Repo refused"), role::DANGER),
        Some(s) if s.is_git_repo => status_pill(t!("Git repo hợp lệ", "Valid git repo"), role::SUCCESS),
        Some(s) if s.exists => status_pill(t!("Thư mục chưa init git", "Not a git repo yet"), role::WARNING),
        Some(_) => status_pill(t!("Chưa tồn tại (sẽ tạo khi init)", "Does not exist (will be created)"), role::SECONDARY_LABEL),
        None => status_pill(t!("Chưa kiểm tra", "Not checked"), role::SECONDARY_LABEL),
    };

    let mut repo_block = column![
        split_wrap_row(
            text(t!("Thư mục Repository riêng", "Separate repository folder"))
                .size(13)
                .color(role::LABEL),
            path_badge,
            8.0,
            6.0,
        ),
        field(
            text_input(t!("Đường dẫn thư mục git repo riêng…", "Path of a separate git repo folder…"), form.repo_path)
                .id(REPO_PATH_INPUT_ID)
                .on_input(props.on_repo_path_input)
                .padding([8, 10])
                .size(12)
                .font(theme::MONO_FONT)
                .style(input_style),
            true,
        ),
        wide_button(
            t!("Chọn thư mục…", "Choose folder…"),
            (props.config_loaded && !props.busy).then_some(props.on_pick_folder),
        ),
        wide_button(
            t!("Gắn Repo này", "Use this repo"),
            form.can_modify_repo_path.then_some(props.on_bind_repo),
        ),
    ]
    .spacing(8);
    if form.action != RepoAction::Init {
        repo_block = repo_block.push(wide_button(
            t!("Khởi tạo Repo mới", "Create new repo"),
            form.can_modify_repo_path.then_some(props.on_init_repo),
        ));
    }

    let repo_block = with_notice(
        Some(repo_block.into()),
        refusal.map(|message| Notice::new(message, role::DANGER)),
        8.0,
    );
    let unbound = || form.repo_unbound.then(|| Notice::new(unbound_repo_hint(), role::WARNING));
    blocks.push(sub_card(with_notice(Some(repo_block), unbound(), 8.0)));

    // Block 2: Author & Email
    let fallback_acc = unauthenticated_account();
    let acc_ref = props.account.unwrap_or(&fallback_acc);
    let eval = evaluate_email_match(form.author_email, acc_ref);
    let (badge_label, badge_color) = match eval.status {
        EmailMatchStatus::Matched => ("Matched", role::SUCCESS),
        EmailMatchStatus::NoreplyMatched => ("NoreplyMatched", role::SUCCESS),
        EmailMatchStatus::Mismatch => ("Mismatch", role::WARNING),
        EmailMatchStatus::Unknown => ("Unknown", role::SECONDARY_LABEL),
    };

    let mut author_block = column![
        split_wrap_row(
            text(t!("Author & Email cục bộ", "Local author & email"))
                .size(13)
                .color(role::LABEL),
            status_pill(badge_label, badge_color),
            8.0,
            6.0,
        ),
        field(
            text_input("git user.name", form.author_name)
                .on_input(props.on_author_name_input)
                .padding([8, 10])
                .size(12)
                .width(Length::Fill)
                .style(input_style),
            true,
        ),
        with_notice(
            Some(field(
                text_input("git user.email", form.author_email)
                    .on_input(props.on_author_email_input)
                    .padding([8, 10])
                    .size(12)
                    .font(theme::UI_FONT)
                    .width(Length::Fill)
                    .style(input_style),
                true,
            )),
            Some(Notice::new(eval.hint, badge_color)),
            8.0,
        ),
    ]
    .spacing(8);
    if form.action != RepoAction::SaveAuthor {
        author_block = author_block.push(wide_button(
            t!("Lưu Author Local", "Save local author"),
            (!form.author_disabled).then_some(props.on_save_author),
        ));
    }
    if let Some(noreply) = eval.suggested_noreply {
        if !form.author_disabled {
            author_block = author_block.push(wide_button(
                t!("Dùng GitHub noreply", "Use GitHub noreply"),
                Some((props.on_use_noreply)(noreply)),
            ));
        }
    }

    blocks.push(sub_card(with_notice(Some(author_block.into()), unbound(), 8.0)));

    // Block 3: Integrated GitHub Origin
    let origin_badge = if let Some(remote) = form.existing_remote {
        status_pill(
            props
                .repo_status
                .and_then(|s| s.remote_repo_label.as_deref())
                .unwrap_or(remote),
            role::PRIMARY,
        )
    } else {
        status_pill(t!("Chưa gắn origin", "No origin"), role::WARNING)
    };
    let origin_header = split_wrap_row(
        text("GitHub Remote (origin)")
            .size(13)
            .color(role::LABEL),
        origin_badge,
        8.0,
        6.0,
    );

    let mut origin_block = column![origin_header].spacing(8);

    if form.show_origin_editor {
        let repo_options: Vec<RepoPickOption> = props
            .repos
            .iter()
            .map(|r| RepoPickOption {
                full_name: r.full_name.clone(),
                private: r.private,
                clone_url: r.clone_url.clone(),
            })
            .collect();
        let selected_option = repo_options
            .iter()
            .find(|opt| opt.clone_url == form.remote_url.trim())
            .cloned();

        origin_block = origin_block
            .push(
                field(
                    text_input("https://github.com/<user>/<repo>.git", form.remote_url)
                        .id(ORIGIN_URL_INPUT_ID)
                        .on_input(props.on_remote_url_input)
                        .padding([8, 10])
                        .size(12)
                        .font(theme::MONO_FONT)
                        .style(input_style),
                    true,
                ),
            )
            .push(text(t!("Chọn nhanh từ gh:", "Pick from gh:")).size(12).color(role::SECONDARY_LABEL));

        if repo_options.is_empty() {
            origin_block = origin_block.push(
                text(if props.repos_loading {
                    t!("Đang tải danh sách repo…", "Loading the repo list…")
                } else {
                    t!("Chưa có repo nào từ gh", "No repos from gh")
                })
                .size(12)
                .color(role::SECONDARY_LABEL),
            );
        } else {
            origin_block = origin_block.push(acted(
                dropdown(repo_options, selected_option, props.on_select_gh_repo)
                    .placeholder(t!("Chọn repository GitHub…", "Choose a GitHub repository…"))
                    .padding([6, 10])
                    .text_size(12)
                    .width(Length::Fill)
                    .style(pick_list_style)
                    .menu_style(pick_list_menu_style),
                pick_list_style(&Theme::Dark, pick_list::Status::Active).border,
            ));
        }
        let refresh_repos_label = if props.repos_loading {
            t!("Đang tải DS…", "Loading list…")
        } else {
            t!("Tải lại DS repo", "Reload repo list")
        };
        origin_block = origin_block.push(with_notice(
            Some(wide_button(
                refresh_repos_label,
                (!props.repos_loading).then_some(props.on_refresh_repos),
            )),
            props.repos_error.map(|err| Notice::new(err, role::DANGER)),
            8.0,
        ));

        if form.action != RepoAction::SaveOrigin {
            origin_block = origin_block.push(wide_button(
                t!("Lưu Origin", "Save origin"),
                (!form.origin_disabled).then_some(props.on_save_origin),
            ));
        }
        if form.existing_remote.is_some() {
            origin_block = origin_block.push(wide_button(t!("Hủy", "Cancel"), Some(props.on_cancel_edit_origin)));
        }
    } else if let Some(remote) = form.existing_remote {
        origin_block = origin_block
            .push(
                text(remote.to_string())
                    .font(theme::MONO_FONT)
                    .size(12)
                    .color(role::LABEL)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
            )
            .push(wide_button(t!("Đổi Origin", "Change origin"), Some(props.on_start_edit_origin)));
    }

    blocks.push(sub_card(with_notice(Some(origin_block.into()), unbound(), 8.0)));

    if props.step2_done && form.action != RepoAction::NextStep {
        blocks.push(wide_button(
            t!("Tiếp sang Bước 3: Tô biểu đồ →", "Go to Step 3: Paint graph →"),
            Some((props.on_select_step)(StepId::Paint)),
        ));
    }

    column(
        blocks
            .into_iter()
            .enumerate()
            .map(|(block, content)| stagger.block(block, content)),
    )
    .spacing(12)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every container and text of a view, as laid out.
    #[derive(Default)]
    struct Boxes {
        containers: Vec<iced::Rectangle>,
        texts: Vec<(iced::Rectangle, String)>,
    }

    impl iced::advanced::widget::Operation for Boxes {
        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
        ) {
            operate(self);
        }

        fn container(&mut self, _: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
            self.containers.push(bounds);
        }

        fn text(&mut self, _: Option<&iced::widget::Id>, bounds: iced::Rectangle, text: &str) {
            self.texts.push((bounds, text.to_string()));
        }
    }

    impl Boxes {
        fn of(mut view: Element<'_, ()>) -> Self {
            use iced::advanced::{layout::Limits, widget::Tree};

            let renderer = crate::theme::test_renderer(13.0);
            let mut tree = Tree::new(view.as_widget());
            let limits = Limits::new(iced::Size::ZERO, iced::Size::new(360.0, 4000.0));
            let node = view.as_widget_mut().layout(&mut tree, &renderer, &limits);
            let mut boxes = Self::default();
            view.as_widget_mut().operate(
                &mut tree,
                iced::advanced::Layout::new(&node),
                &renderer,
                &mut boxes,
            );
            boxes
        }

        /// The first text that starts with `words`.
        fn text(&self, words: &str) -> iced::Rectangle {
            self.texts.iter().find(|(_, text)| text.starts_with(words)).expect(words).0
        }

        /// The card around the text that starts with `words`: cards span the whole width.
        fn card(&self, words: &str) -> iced::Rectangle {
            let inside = self.text(words).center();
            *self
                .containers
                .iter()
                .filter(|bounds| bounds.x == 0.0 && bounds.contains(inside))
                .min_by(|a, b| a.height.total_cmp(&b.height))
                .expect(words)
        }

        /// The innermost container around the text that starts with `words`.
        fn around(&self, words: &str) -> iced::Rectangle {
            let inside = self.text(words).center();
            *self
                .containers
                .iter()
                .filter(|bounds| bounds.contains(inside))
                .min_by(|a, b| a.height.total_cmp(&b.height))
                .expect(words)
        }
    }

    fn props<'a>(status: &'a RepoStatus, path_draft: Option<&'a str>) -> StepRepoProps<'a, ()> {
        StepRepoProps {
            config_loaded: true,
            config_loading: false,
            config_error: None,
            busy: false,
            bound_repo_path: r"E:\Repo",
            repo_path_draft: path_draft,
            author_name_draft: None,
            author_email_draft: None,
            remote_url_draft: None,
            editing_origin: false,
            repo_status: Some(status),
            account: None,
            repos: &[],
            repos_loading: false,
            repos_error: None,
            step2_done: false,
            on_retry_config: (),
            on_repo_path_input: |_| (),
            on_pick_folder: (),
            on_bind_repo: (),
            on_init_repo: (),
            on_author_name_input: |_| (),
            on_author_email_input: |_| (),
            on_use_noreply: |_| (),
            on_save_author: (),
            on_remote_url_input: |_| (),
            on_start_edit_origin: (),
            on_cancel_edit_origin: (),
            on_save_origin: (),
            on_select_gh_repo: |_| (),
            on_refresh_repos: (),
            on_select_step: |_| (),
            stagger: Stagger::settled(),
        }
    }

    #[test]
    fn the_folder_card_is_spaced_as_one_column_with_and_without_banners() {
        // The old column: 8 px between a button and each banner, 12 px of card below the
        // last thing in it.
        let close = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} != {b}");
        let plain = RepoStatus {
            repo_path: r"E:\Repo".to_string(),
            exists: true,
            is_git_repo: false,
            branch: None,
            is_detached_head: false,
            head_sha: None,
            author_name: String::new(),
            author_email: String::new(),
            remote_url: None,
            remote_repo_label: None,
            ahead_count: 0,
            behind_count: 0,
            has_upstream: false,
            is_working_tree_clean: true,
            tracked_file_count: 0,
            total_commit_count: 0,
            unsafe_config_key: None,
            latest_batch: None,
        };

        let none = Boxes::of(step_repo(props(&plain, None)));
        let bottom = |bounds: iced::Rectangle| bounds.y + bounds.height;
        let button = none.around("Gắn Repo này");
        close(bottom(none.card("Gắn Repo này")), bottom(button) + 12.0);

        let refused = RepoStatus {
            unsafe_config_key: Some("filter.x.clean".to_string()),
            ..plain
        };
        let refusal = unsafe_config_refusal(Some(&refused)).expect("refused");
        let both = Boxes::of(step_repo(props(&refused, Some(r"E:\Other"))));
        let button = both.around("Gắn Repo này");
        let first = both.around(&refusal);
        let second = both.around(unbound_repo_hint());
        close(first.y, bottom(button) + 8.0);
        close(second.y, bottom(first) + 8.0);
        close(bottom(both.card("Gắn Repo này")), bottom(second) + 12.0);
    }

    #[test]
    fn focus_target_id_maps_repo_and_origin_inputs() {
        assert_eq!(focus_target_id(RepoFocusTarget::Repo), "repo-path-input");
        assert_eq!(focus_target_id(RepoFocusTarget::Origin), "origin-url-input");
    }

    #[test]
    fn should_show_origin_editor_expands_when_missing_or_editing() {
        assert!(should_show_origin_editor(None, false));
        assert!(should_show_origin_editor(Some("   "), false));
        assert!(!should_show_origin_editor(
            Some("https://github.com/octo/repo.git"),
            false
        ));
        assert!(should_show_origin_editor(
            Some("https://github.com/octo/repo.git"),
            true
        ));
    }

    #[test]
    fn step_repo_guards_lock_author_and_origin_when_repo_path_unbound() {
        assert!(is_repo_path_unbound("C:\\Other", "C:\\Bound"));
        assert!(is_author_save_disabled(
            true,
            false,
            true,
            "C:\\Other",
            "C:\\Bound"
        ));
        assert!(is_origin_save_disabled(
            true,
            false,
            true,
            "C:\\Other",
            "C:\\Bound",
            "https://github.com/octo/repo.git"
        ));
        assert!(!is_author_save_disabled(
            true,
            false,
            true,
            "C:\\Bound",
            "C:\\Bound"
        ));
        assert!(!is_origin_save_disabled(
            true,
            false,
            true,
            "C:\\Bound",
            "C:\\Bound",
            "https://github.com/octo/repo.git"
        ));
    }
}
