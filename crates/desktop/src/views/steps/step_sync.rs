use git_canvas_core::{lang, t, tf};
use git_canvas_core::calendar::{get_year_options, YearOption};
use git_canvas_core::models::{
    AuthMode, ContributionsResponse, ContributionsSource, GitHubAccountStatus,
};
use git_canvas_core::workflow::StepId;
use iced::widget::{column, container, pick_list, row, text, text_input};
use iced::{Alignment, Color, Element, Length, Theme};

use crate::widgets::notice::{with_notice, Notice};
use crate::widgets::pressable::{pressable, ButtonKind};
use crate::glass;
use crate::refresh::RefreshStatus;
use crate::theme::{self, role};
use crate::widgets::wave_link::acted;
use crate::widgets::dropdown::dropdown;
use crate::widgets::field::field;
use crate::views::inspector::ACTION_H;
use crate::views::loading::spinner_canvas;
use crate::views::split_wrap_row;
use crate::widgets::selection_bar::{selection_list, Axis};
use crate::views::steps::{
    input_style, pick_list_menu_style, pick_list_style, staggered_notice,
    status_pill, sub_card, Stagger,
};

pub const SYNC_USERNAME_INPUT_ID: &str = "sync-username-input";

/// Height of Step 1's status line; it holds its place while empty so nothing below moves.
const STATUS_LINE_H: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YearChoice {
    pub option: YearOption,
}

impl std::fmt::Display for YearChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.option.label())
    }
}

pub struct StepSyncProps<'a, Message> {
    pub auth_mode: AuthMode,
    pub username_input: &'a str,
    /// True while the `gh` login supplies the username, so the field is read-only.
    pub username_locked: bool,
    pub pat_input: &'a str,
    pub year_option: YearOption,
    pub current_year: i32,
    /// True while a fetch is in flight.
    pub sync_loading: bool,
    /// True while the refresh veil shows loading: late to appear, held a moment past the reply.
    pub loading_label: bool,
    /// True while another year is being fetched, so its missing readout needs no card.
    pub year_loading: bool,
    pub status: RefreshStatus,
    pub status_alpha: f32,
    /// Local time of the last successful fetch, `HH:MM:SS`.
    pub synced_at: Option<String>,
    pub account_loading: bool,
    pub spinner_phase: f32,
    pub reduced_motion: bool,
    pub account: Option<&'a GitHubAccountStatus>,
    pub matched_sync: Option<&'a ContributionsResponse>,
    pub sync_error: Option<&'a str>,
    pub on_set_auth_mode: fn(AuthMode) -> Message,
    pub on_refresh_gh: Message,
    pub on_username_input: fn(String) -> Message,
    pub on_pat_input: fn(String) -> Message,
    pub on_select_year: fn(YearChoice) -> Message,
    pub on_submit_fetch: Message,
    pub on_select_step: fn(StepId) -> Message,
    pub stagger: Stagger,
}

fn source_label(source: ContributionsSource) -> &'static str {
    match source {
        ContributionsSource::GhCli => "gh-cli",
        ContributionsSource::Graphql => "graphql",
        ContributionsSource::PublicHtml => "public-html",
    }
}

/// Says where the latest refresh stands; empty before the first one.
fn status_line<'a, Message: 'a>(props: &StepSyncProps<'_, Message>) -> Element<'a, Message> {
    let (label, color) = match (props.status, &props.synced_at) {
        (RefreshStatus::Loading, _) => (
            tf!("Đang tải {}…", "Loading {}…", props.year_option.label()),
            role::SECONDARY_LABEL,
        ),
        // Only while the readout matches the selection: the time belongs to that data.
        (RefreshStatus::Updated, Some(at)) if props.matched_sync.is_some() => {
            (tf!("Đã cập nhật lúc {at}", "Updated at {at}"), role::TERTIARY_LABEL)
        }
        (RefreshStatus::Failed, _) => (
            t!("Không tải được — thử lại", "Could not load — try again").to_string(),
            glass::readable_accent_text(role::DANGER),
        ),
        (RefreshStatus::Idle, _) | (RefreshStatus::Updated, _) => {
            (String::new(), role::TERTIARY_LABEL)
        }
    };
    text(label)
        .size(11)
        .height(Length::Fixed(STATUS_LINE_H))
        .color(color.scale_alpha(props.status_alpha))
        .into()
}

/// Step 1's detail area: the refresh status line and the fetched readout.
pub fn sync_detail<'a, Message: Clone + 'a>(
    props: StepSyncProps<'a, Message>,
) -> Vec<Element<'a, Message>> {
    let mut blocks = vec![status_line(&props)];

    if let Some(sync) = props.matched_sync {
        let private_label = if sync.includes_private {
            t!("Bao gồm private: Có", "Includes private: Yes")
        } else {
            t!("Bao gồm private: Không", "Includes private: No")
        };
        let estimate_label = if sync.is_estimated_count {
            t!("Số liệu ước lượng (HTML)", "Estimated counts (HTML)")
        } else {
            t!("Số liệu chính xác", "Exact counts")
        };

        blocks.push(sub_card(
            column![
                row![
                    text(tf!(
                        "@{} · {} contributions", sync.username, sync.total_contributions;
                        "@{} · {}", sync.username, lang::plural(sync.total_contributions, "contribution")
                    ))
                    .size(13)
                    .color(role::LABEL)
                    .wrapping(text::Wrapping::WordOrGlyph),
                    status_pill(source_label(sync.source), role::PRIMARY),
                    status_pill(
                        estimate_label,
                        if sync.is_estimated_count {
                            role::WARNING
                        } else {
                            role::SUCCESS
                        },
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(6),
                text(tf!("Khoảng: {} · {private_label}", "Range: {} · {private_label}", sync.year))
                    .size(11)
                    .color(role::SECONDARY_LABEL)
                    .wrapping(text::Wrapping::WordOrGlyph),
            ]
            .spacing(4),
        ));
    }

    // While the status line says loading, it speaks for the missing readout. A year fetch
    // counts from the press, as its own status line is still 150 ms away.
    if props.matched_sync.is_none() && !(props.loading_label || props.year_loading) {
        blocks.push(sub_card(
            text(t!(
                "Chưa có dữ liệu đóng góp — hãy bấm 'Tải lại biểu đồ' ở cột bên phải.",
                "No contribution data yet — press 'Reload graph' on the right."
            ))
                .size(12)
                .color(role::SECONDARY_LABEL),
        ));
    }
    blocks
}

/// A fetch is in flight, or its loading is still being held on screen.
fn is_busy<Message>(props: &StepSyncProps<'_, Message>) -> bool {
    props.sync_loading || props.loading_label
}

/// Whether the chart can be fetched with what is typed.
fn can_submit<Message>(props: &StepSyncProps<'_, Message>) -> bool {
    !is_busy(props)
        && !props.username_input.trim().is_empty()
        && (props.auth_mode != AuthMode::Pat || !props.pat_input.trim().is_empty())
}

/// Step 1's action row primary: fetch the chart.
pub fn sync_primary<'a, Message: Clone + 'a>(
    props: StepSyncProps<'a, Message>,
) -> Element<'a, Message> {
    let caption = |label| text(label).font(theme::UI_FONT_SEMIBOLD).size(12);
    let label: Element<'a, Message> = if props.loading_label {
        row![
            spinner_canvas(
                props.spinner_phase,
                props.reduced_motion,
                10.0,
                1.5,
                Color::WHITE,
            ),
            caption(t!("Đang tải…", "Loading…")),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    } else {
        caption(t!("Tải lại biểu đồ", "Reload graph")).into()
    };
    let can_submit = can_submit(&props);
    let mut fetch_btn = pressable(
        container(label)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        ButtonKind::Primary,
        None,
    )
    .padding([0, 8])
    .width(Length::Fill)
    .height(Length::Fixed(ACTION_H));
    // With no `on_press` it takes no press, dip or wave; this keeps it from greying out too.
    if is_busy(&props) {
        fetch_btn = fetch_btn.style(glass::primary_button_busy_style);
    }
    if can_submit {
        fetch_btn = fetch_btn.on_press(props.on_submit_fetch);
    }
    fetch_btn.into()
}

/// Index of the source segment the selection bar rests on.
fn source_selection(mode: AuthMode) -> Option<usize> {
    [AuthMode::Gh, AuthMode::Public, AuthMode::Pat]
        .iter()
        .position(|candidate| *candidate == mode)
}

/// Step 1's inspector body: the source, the account and the year to read.
pub fn step_sync<'a, Message: Clone + 'a>(props: StepSyncProps<'a, Message>) -> Element<'a, Message> {
    let can_submit = can_submit(&props);
    let modes = [
        (AuthMode::Gh, "gh Keyring"),
        (AuthMode::Public, "Public"),
        (AuthMode::Pat, "PAT (RAM)"),
    ];

    let mut mode_buttons: Vec<Element<'a, Message>> = Vec::new();
    for (mode, label) in modes {
        let active = props.auth_mode == mode;
        let mut btn = pressable(text(label).size(12), ButtonKind::Segment, None)
            .padding([6, 11])
            .selected(active);
        if !props.sync_loading {
            btn = btn.on_press((props.on_set_auth_mode)(mode));
        }
        mode_buttons.push(btn.into());
    }
    let mode_track = container(selection_list(
        mode_buttons,
        source_selection(props.auth_mode),
        Axis::Horizontal,
        2.0,
        props.reduced_motion,
        glass::segment_bar(),
    ))
    .padding(2)
    .style(glass::segmented_track_style);
    let mode_row = row![text(t!("Nguồn:", "Source:")).size(12).color(role::SECONDARY_LABEL), mode_track]
        .spacing(6)
        .align_y(Alignment::Center);

    let refresh_label = if props.account_loading {
        t!("Đang kiểm tra gh…", "Checking gh…")
    } else {
        t!("Làm mới gh", "Refresh gh")
    };
    let mut refresh_btn = pressable(text(refresh_label).size(12), ButtonKind::Secondary, None)
        .padding([6, 11]);
    if !(props.sync_loading || props.account_loading) {
        refresh_btn = refresh_btn.on_press(props.on_refresh_gh);
    }

    let gh_pill: Element<'a, Message> = match props.account {
        Some(acc) if acc.authenticated => status_pill(
            format!("gh: @{}", acc.login.as_deref().unwrap_or("user")),
            role::SUCCESS,
        ),
        Some(acc) if !acc.gh_installed => status_pill(t!("Chưa cài gh", "gh not installed"), role::WARNING),
        Some(_) => status_pill(t!("gh chưa đăng nhập", "gh not signed in"), role::SECONDARY_LABEL),
        None => status_pill(t!("Đang kiểm tra gh", "Checking gh"), role::SECONDARY_LABEL),
    };

    let source_bar = split_wrap_row(
        mode_row.wrap().vertical_spacing(6),
        row![gh_pill, refresh_btn]
            .spacing(8)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(6),
        8.0,
        8.0,
    );

    let year_choices: Vec<YearChoice> = get_year_options(props.current_year)
        .into_iter()
        .map(|(option, _label)| YearChoice { option })
        .collect();

    let mut username_field = text_input(t!("GitHub username (vd: octocat)", "GitHub username (e.g. octocat)"), props.username_input)
        .id(SYNC_USERNAME_INPUT_ID)
        .on_input_maybe((!props.username_locked).then_some(props.on_username_input))
        .padding([8, 10])
        .size(13)
        .font(theme::UI_FONT)
        .width(Length::Fill)
        .style(input_style);
    if can_submit {
        username_field = username_field.on_submit(props.on_submit_fetch.clone());
    }

    let year_picker = acted(
        dropdown(
            year_choices,
            Some(YearChoice {
                option: props.year_option,
            }),
            props.on_select_year,
        )
        .padding([8, 10])
        .text_size(13)
        .font(theme::UI_FONT_MEDIUM)
        .width(Length::Fill)
        .style(pick_list_style)
        .menu_style(pick_list_menu_style),
        pick_list_style(&Theme::Dark, pick_list::Status::Active).border,
    );

    let stagger = props.stagger;
    let mut blocks: Vec<Element<'a, Message>> = vec![
        stagger.block(0, source_bar),
        stagger.block(1, field(username_field, !props.username_locked)),
    ];
    let mut account = column![stagger.block(2, year_picker)].spacing(10);

    // The blocks below the fixed ones take the next free entrance slot.
    let mut slot = 3;
    if props.auth_mode == AuthMode::Pat {
        let mut pat_field = text_input("ghp_...", props.pat_input)
            .secure(true)
            .on_input(props.on_pat_input)
            .padding([8, 10])
            .size(13)
            .font(theme::UI_FONT)
            .width(Length::Fill)
            .style(input_style);
        if can_submit {
            pat_field = pat_field.on_submit(props.on_submit_fetch);
        }

        let pat_box = sub_card(
            column![
                text(t!(
                    "Personal Access Token (chỉ đọc contribution)",
                    "Personal Access Token (read contributions only)"
                ))
                    .size(12)
                    .color(role::LABEL),
                with_notice(
                    Some(field(pat_field, true)),
                    Some(Notice::new(
                        t!(
                            "PAT chỉ giữ tạm trong RAM, tự xóa khi đổi chế độ hoặc hoàn tất tải dữ liệu và không bao giờ ghi ra đĩa.",
                            "The PAT is kept in memory only. It is cleared when you change the source or the data has loaded, and is never written to disk."
                        ),
                        role::WARNING,
                    )),
                    8.0,
                ),
            ]
            .spacing(8),
        );
        account = account.push(stagger.block(slot, pat_box));
        slot += 1;
    }

    blocks.push(staggered_notice(
        stagger,
        slot,
        account.into(),
        props.sync_error.map(|err| Notice::new(err, role::DANGER)),
        10.0,
    ));

    slot += usize::from(props.sync_error.is_some());

    if props.matched_sync.is_some() {
        blocks.push(stagger.block(
            slot,
            pressable(text(t!("Tiếp sang Bước 2 →", "Go to Step 2 →")).size(12), ButtonKind::Secondary, None)
                .padding([7, 12])
                .width(Length::Fill)
                .on_press((props.on_select_step)(StepId::Repo)),
        ));
    }

    column(blocks).spacing(10).into()
}
