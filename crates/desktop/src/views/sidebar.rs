//! Left column: macOS-style source list, or the 64 px icon rail on narrow windows.

use git_canvas_core::lang::{self, Lang};
use git_canvas_core::{t, tf};
use git_canvas_core::models::{AuthMode, GitHubAccountStatus};
use git_canvas_core::workflow::{StepId, TargetRepoMeta};
use iced::widget::{button, column, container, image, row, scrollable, space, stack, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Theme};

use crate::handover::HandOver;
use crate::widgets::pressable::{pressable, ButtonKind};
use crate::glass;
use crate::icons::{self, IconKind};
use crate::theme::{radii, role, space as layout_space, type_scale, TextStyle};
use crate::views::guide_zone::DrawerTab;
use crate::views::loading;
use crate::widgets::selection_bar::{selection_list, Axis};
use crate::widgets::step_light::step_light;
use crate::widgets::tick::tick_mark;
use crate::widgets::check_mark::TICK_WIDTH;
use crate::widgets::wave_link::scroll_tracked;

const APP_NAME: &str = "Contribution Filler";
/// Label and rail tooltip of the Explore entry, which is not one of the steps.
fn explore_label() -> &'static str {
    t!("Khám phá", "Explore")
}
const SIDE_PAD: f32 = 10.0;
const GLYPH_SIZE: f32 = 18.0;
const STEP_SPACING: f32 = 2.0;
const ROW_SIDE_PAD: f32 = 8.0;
const AVATAR_SIZE: f32 = 28.0;
const STATUS_DOT_SIZE: f32 = 8.0;
/// Languages of the switch, as every reader finds them.
const LANGUAGES: [(Lang, &str); 2] = [(Lang::Vi, "VI"), (Lang::En, "EN")];
const LANGUAGE_SEGMENT_W: f32 = 36.0;
const RAIL_BUTTON_W: f32 = 40.0;
const RAIL_BUTTON_H: f32 = 32.0;
const TOOLTIP_MAX_W: f32 = 360.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoChipTone {
    Ready,
    Attention,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepGlyph {
    Number(u8),
    Done,
    /// Amber: the >500 commit guard, or a failed step.
    Warning,
    Active,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRow {
    pub id: StepId,
    pub label: &'static str,
    pub glyph: StepGlyph,
    pub trailing: Option<String>,
}

/// The "Khám phá" entry, and what it shows under itself while it is open.
pub struct ExploreEntry<'a, M> {
    /// Explore is on screen: its row is marked and no step row is.
    pub selected: bool,
    pub on_select: M,
    /// Stands under the row in the sidebar; the rail has no room for it.
    pub below: Option<Element<'a, M>>,
}

pub fn ahead_pill_text(ahead_count: u32) -> Option<String> {
    (ahead_count > 0).then(|| format!("↑{ahead_count}"))
}

pub fn repo_chip_label(meta: &TargetRepoMeta, is_git_repo: bool) -> String {
    if !is_git_repo {
        return t!("Chưa có repo", "No repo yet").to_string();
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
        .unwrap_or(t!("Chưa có repo", "No repo yet"))
        .to_string()
}

/// Login of the signed-in gh account, if it has a usable one.
pub fn authenticated_login(account: Option<&GitHubAccountStatus>) -> Option<&str> {
    account
        .filter(|a| a.authenticated)
        .and_then(|a| a.login.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn syncing_auth_label(account: Option<&GitHubAccountStatus>) -> String {
    match authenticated_login(account) {
        Some(login) => tf!("Đang kết nối @{login}…", "Connecting to @{login}…"),
        None => t!("Đang kết nối GitHub…", "Connecting to GitHub…").to_string(),
    }
}

pub struct SidebarProps<'a, M> {
    pub auth_mode: AuthMode,
    pub account: Option<&'a GitHubAccountStatus>,
    /// Username of the contributions on screen, once a sync has matched.
    pub synced_user: Option<&'a str>,
    pub avatar_handle: Option<&'a image::Handle>,
    pub target_meta: TargetRepoMeta,
    pub is_git_repo: bool,
    pub repo_chip_tone: RepoChipTone,
    pub ahead_count: u32,
    pub branch: Option<&'a str>,
    pub selected_step_id: StepId,
    pub active_drawer: Option<DrawerTab>,
    pub is_syncing: bool,
    pub spinner_phase: f32,
    pub reduced_motion: bool,
    /// Off under the boot splash: rows render but emit nothing.
    pub interactive_chips: bool,
    pub on_toggle_drawer: fn(DrawerTab) -> M,
    pub on_select_step: fn(StepId) -> M,
    pub steps: [StepRow; 5],
    /// The ticks of finished steps and the light between them; `None` shows them done.
    pub handover: Option<&'a HandOver>,
    pub explore: ExploreEntry<'a, M>,
    pub on_set_language: fn(Lang) -> M,
    /// The entry that opens the update card again: its label and what a press sends.
    pub update: Option<(String, M)>,
}

impl<M> SidebarProps<'_, M> {
    /// How much of the done mark of `step` is drawn.
    fn tick(&self, step: StepId) -> f32 {
        self.handover.map_or(1.0, |handover| handover.tick(step))
    }

    fn drawer_open(&self, tab: DrawerTab) -> bool {
        self.interactive_chips && self.active_drawer == Some(tab)
    }

    fn toggle(&self, tab: DrawerTab) -> Option<M> {
        self.interactive_chips
            .then(|| (self.on_toggle_drawer)(tab))
    }

    fn select(&self, step: StepId) -> Option<M> {
        self.interactive_chips
            .then(|| (self.on_select_step)(step))
    }

    fn select_explore(&self) -> Option<M>
    where
        M: Clone,
    {
        self.interactive_chips.then(|| self.explore.on_select.clone())
    }

    fn guide_progress(&self) -> String {
        format!("{}/5", self.selected_step_id.as_u8())
    }
}

/// Rail tooltip of a step dot: the label and count its sidebar row would show.
pub fn step_tip(row: &StepRow) -> String {
    match &row.trailing {
        Some(trailing) => format!("{} · {trailing}", row.label),
        None => row.label.to_string(),
    }
}

/// Rail tooltip of the repo dot: `owner/repo`, branch and ahead count.
pub fn repo_tip(label: &str, branch: Option<&str>, ahead_count: u32) -> String {
    let ahead = ahead_pill_text(ahead_count);
    [Some(label), branch, ahead.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

fn status_dot_color(tone: RepoChipTone) -> Color {
    match tone {
        RepoChipTone::Ready => role::SUCCESS,
        RepoChipTone::Attention => role::WARNING,
        RepoChipTone::Blocked => role::DANGER,
    }
}

fn styled<'a>(content: impl text::IntoFragment<'a>, style: TextStyle, color: Color) -> text::Text<'a> {
    text(content)
        .font(style.font)
        .size(style.size)
        .color(color)
}

fn circle<'a, M: 'a>(
    size: f32,
    content: Element<'a, M>,
    fill: Option<Color>,
    rim: Color,
) -> Element<'a, M> {
    container(content)
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .clip(true)
        .style(move |_| container::Style {
            background: fill.map(Background::Color),
            border: Border {
                color: rim,
                width: 1.0,
                radius: radii::PILL.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn dot<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    circle(size, space().into(), Some(color), Color::TRANSPARENT)
}

fn hairline<'a, M: 'a>(width: Length) -> Element<'a, M> {
    container(space().width(Length::Fill).height(1))
        .width(width)
        .style(glass::hairline_style)
        .into()
}

/// The mark of a step; `tick` is how much of a done step's tick is drawn.
fn glyph<'a, M: 'a>(glyph: StepGlyph, tick: f32) -> Element<'a, M> {
    let boxed = |content: Element<'a, M>| -> Element<'a, M> {
        container(content)
            .center_x(Length::Fixed(GLYPH_SIZE))
            .center_y(Length::Fixed(GLYPH_SIZE))
            .into()
    };
    match glyph {
        StepGlyph::Number(n) => circle(
            GLYPH_SIZE,
            styled(n.to_string(), type_scale::CAPTION2, glass::ROW_DETAIL_LABEL).into(),
            None,
            role::TERTIARY_LABEL,
        ),
        StepGlyph::Done if tick < 1.0 => boxed(tick_mark(tick, role::SUCCESS, 14.0, TICK_WIDTH)),
        StepGlyph::Done => boxed(icons::icon(IconKind::Check, 14.0, role::SUCCESS)),
        StepGlyph::Warning => boxed(icons::icon(IconKind::WarningTriangle, 15.0, role::WARNING)),
        StepGlyph::Active => boxed(dot(10.0, role::PRIMARY)),
    }
}

/// Image of the signed-in gh account, else a letter for whichever source is in use.
fn avatar<'a, M: 'a>(p: &SidebarProps<'a, M>) -> Element<'a, M> {
    let login = match p.auth_mode {
        AuthMode::Gh => authenticated_login(p.account),
        AuthMode::Public | AuthMode::Pat => None,
    };
    if let (Some(_), Some(handle)) = (login, p.avatar_handle) {
        return circle(
            AVATAR_SIZE,
            image(handle.clone())
                .width(AVATAR_SIZE)
                .height(AVATAR_SIZE)
                .into(),
            None,
            role::GLASS_EDGE,
        );
    }
    let (letter, color) = avatar_letter(p.auth_mode, login);
    circle(
        AVATAR_SIZE,
        styled(letter, type_scale::CALLOUT, glass::readable_accent_text(color)).into(),
        Some(color.scale_alpha(0.18)),
        color.scale_alpha(0.60),
    )
}

/// Stand-in mark and its colour when there is no account image.
fn avatar_letter(auth_mode: AuthMode, login: Option<&str>) -> (String, Color) {
    match auth_mode {
        AuthMode::Gh => match login.and_then(|l| l.chars().next()) {
            Some(initial) => (initial.to_uppercase().collect(), role::SUCCESS),
            None => ("?".to_string(), role::SECONDARY_LABEL),
        },
        AuthMode::Public => ("P".to_string(), role::PRIMARY),
        AuthMode::Pat => ("P".to_string(), role::WARNING),
    }
}

/// Rail tooltip of the avatar.
fn account_tip<M>(p: &SidebarProps<'_, M>) -> String {
    let (name, detail) = account_lines(p);
    match detail {
        Some(detail) => format!("{name} · {detail}"),
        None => name,
    }
}

/// Rail tooltip of one step dot.
fn rail_step_tip<M>(p: &SidebarProps<'_, M>, step: &StepRow) -> String {
    let tip = step_tip(step);
    match p.synced_user {
        Some(user) if step.id == StepId::Sync => format!("{tip} · @{user}"),
        _ => tip,
    }
}

/// `(name, detail)` of the account row: the username with its source below, or the
/// source alone. A synced username other than the gh login takes the name line.
fn account_lines<M>(p: &SidebarProps<'_, M>) -> (String, Option<&'static str>) {
    let (source, login) = match p.auth_mode {
        AuthMode::Gh => ("GitHub CLI", authenticated_login(p.account)),
        AuthMode::Public => ("Public", None),
        AuthMode::Pat => ("PAT (RAM)", None),
    };
    // GitHub logins ignore case.
    let other = p
        .synced_user
        .filter(|user| !login.is_some_and(|login| login.eq_ignore_ascii_case(user)));
    match other.or(login) {
        Some(user) => (format!("@{user}"), Some(source)),
        None => (source.to_string(), None),
    }
}

fn spinner<'a, M: 'a>(phase: f32, reduced_motion: bool, size: f32) -> Element<'a, M> {
    loading::spinner_canvas(phase, reduced_motion, size, 1.6, role::PRIMARY)
}

fn account_row<'a, M: 'a>(p: &SidebarProps<'a, M>) -> Element<'a, M> {
    let content = if p.is_syncing {
        row![
            container(spinner(p.spinner_phase, p.reduced_motion, 16.0))
                .center_x(Length::Fixed(AVATAR_SIZE))
                .center_y(Length::Fixed(AVATAR_SIZE)),
            styled(
                syncing_auth_label(p.account),
                type_scale::CAPTION,
                role::PRIMARY_HOVER
            )
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph),
        ]
    } else {
        let (name, detail) = account_lines(p);
        // The amber PAT cue follows the line that says "PAT (RAM)".
        let (name_color, detail_color) = match (p.auth_mode, detail) {
            (AuthMode::Pat, None) => (role::WARNING, role::SECONDARY_LABEL),
            (AuthMode::Pat, Some(_)) => (role::LABEL, role::WARNING),
            _ => (role::LABEL, role::SECONDARY_LABEL),
        };
        let mut lines = column![styled(name, type_scale::CALLOUT, name_color)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph)];
        if let Some(detail) = detail {
            lines = lines.push(styled(detail, type_scale::CAPTION, detail_color));
        }
        row![avatar(p), lines.width(Length::Fill)]
    };
    content
        .spacing(8)
        .align_y(Alignment::Center)
        .padding([0.0, 4.0])
        .into()
}

/// One source-list row: 18 px leading mark, label, optional trailing text.
fn source_row<'a, M: Clone + 'a>(
    leading: Element<'a, M>,
    label: &'static str,
    label_color: Color,
    trailing: Option<(String, Color)>,
    selected: bool,
    on_press: Option<M>,
) -> Element<'a, M> {
    let mut content = row![
        leading,
        styled(label, type_scale::BODY, label_color).width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if let Some((trailing, color)) = trailing {
        content = content.push(
            styled(trailing, type_scale::CAPTION2, color).wrapping(text::Wrapping::None),
        );
    }
    pressable(content, ButtonKind::Row, None)
        .width(Length::Fill)
        .padding([(layout_space::ROW_MIN_H - GLYPH_SIZE) / 2.0, ROW_SIDE_PAD])
        .selected(selected)
        .on_press_maybe(on_press)
        .into()
}

/// Whether `id` is the step on screen.
fn step_marked<M>(p: &SidebarProps<'_, M>, id: StepId) -> bool {
    !p.explore.selected && id == p.selected_step_id
}

/// Index of the step row the bar rests on.
fn step_selection<M>(p: &SidebarProps<'_, M>) -> Option<usize> {
    p.steps.iter().position(|step| step_marked(p, step.id))
}

fn step_list<'a, M: Clone + 'a>(p: &SidebarProps<'a, M>) -> Element<'a, M> {
    let mut rows = Vec::new();
    for step in &p.steps {
        let selected = step_marked(p, step.id);
        let (label_color, trailing_color) = match step.glyph {
            StepGlyph::Warning => (role::WARNING, role::WARNING),
            StepGlyph::Number(_) if !selected => (glass::ROW_DETAIL_LABEL, glass::ROW_DETAIL_LABEL),
            _ => (role::LABEL, glass::ROW_DETAIL_LABEL),
        };
        rows.push(source_row(
            glyph(step.glyph, p.tick(step.id)),
            step.label,
            label_color,
            step.trailing.clone().map(|t| (t, trailing_color)),
            selected,
            p.select(step.id),
        ));
    }
    // The guide row has its own bar: the drawer can be open while a step is selected.
    let guide = source_row(
        container(icons::icon(IconKind::Help, 14.0, role::SECONDARY_LABEL))
            .center_x(Length::Fixed(GLYPH_SIZE))
            .into(),
        t!("Hướng dẫn", "Guide"),
        role::LABEL,
        Some((p.guide_progress(), glass::ROW_DETAIL_LABEL)),
        p.drawer_open(DrawerTab::Guide),
        p.toggle(DrawerTab::Guide),
    );
    let explore = source_row(
        container(icons::icon(IconKind::Explore, 14.0, role::SECONDARY_LABEL))
            .center_x(Length::Fixed(GLYPH_SIZE))
            .into(),
        explore_label(),
        role::LABEL,
        None,
        p.explore.selected,
        p.select_explore(),
    );
    let steps = selection_list(
        rows,
        step_selection(p),
        Axis::Vertical,
        STEP_SPACING,
        p.reduced_motion,
        glass::source_row_bar(),
    );
    // Always laid over when there is a hand-over, so the list keeps its state.
    let steps = match p.handover {
        Some(handover) => {
            let way = handover
                .light()
                .map(|(from, to, share)| (from.index(), to.index(), share));
            let mark_x = ROW_SIDE_PAD + GLYPH_SIZE / 2.0;
            stack![steps, step_light(way, p.steps.len(), STEP_SPACING, mark_x)].into()
        }
        None => steps,
    };
    column![
        steps,
        selection_list(
            vec![guide],
            p.drawer_open(DrawerTab::Guide).then_some(0),
            Axis::Vertical,
            2.0,
            p.reduced_motion,
            glass::source_row_bar(),
        ),
        selection_list(
            vec![explore],
            p.explore.selected.then_some(0),
            Axis::Vertical,
            2.0,
            p.reduced_motion,
            glass::source_row_bar(),
        ),
    ]
    .spacing(2)
    .into()
}

fn ahead_pill<'a, M: 'a>(label: String) -> Element<'a, M> {
    container(
        styled(
            label,
            type_scale::CAPTION2,
            glass::readable_accent_text(role::PRIMARY),
        )
        .wrapping(text::Wrapping::None),
    )
    .padding([1, 6])
    .style(glass::pill_style(role::PRIMARY))
    .into()
}

/// Repo name on its own line, so the ahead pill below can never overlap it.
fn repo_card<'a, M: Clone + 'a>(p: &SidebarProps<'a, M>) -> Element<'a, M> {
    let name = row![
        container(dot(STATUS_DOT_SIZE, status_dot_color(p.repo_chip_tone))).padding(Padding {
            top: 4.0,
            ..Padding::ZERO
        }),
        styled(
            repo_chip_label(&p.target_meta, p.is_git_repo),
            type_scale::CALLOUT,
            role::LABEL
        )
        .width(Length::Fill)
        .wrapping(text::Wrapping::WordOrGlyph),
    ]
    .spacing(8);
    let mut card = column![name].spacing(4);

    let pill = ahead_pill_text(p.ahead_count);
    if p.branch.is_some() || pill.is_some() {
        // The branch fills what the pill leaves, so a long branch wraps instead of starving it.
        let branch = styled(
            p.branch.unwrap_or_default(),
            type_scale::CAPTION,
            role::SECONDARY_LABEL,
        )
        .width(Length::Fill)
        .wrapping(text::Wrapping::WordOrGlyph);
        let mut detail = row![branch].spacing(6).align_y(Alignment::Center);
        if let Some(pill) = pill {
            detail = detail.push(ahead_pill(pill));
        }
        card = card.push(detail.padding(Padding {
            left: STATUS_DOT_SIZE + 8.0,
            ..Padding::ZERO
        }));
    }

    pressable(card, ButtonKind::Secondary, None)
        .width(Length::Fill)
        .padding(10)
        .style(glass::repo_card_style(p.drawer_open(DrawerTab::Repo)))
        .on_press_maybe(p.toggle(DrawerTab::Repo))
        .into()
}

/// The pill of the update entry: the accent as a see-through fill and rim.
fn update_entry_style(_theme: &Theme, status: button::Status) -> button::Style {
    let fill = match status {
        button::Status::Hovered => 0.24,
        button::Status::Pressed => 0.12,
        button::Status::Active | button::Status::Disabled => 0.16,
    };
    button::Style {
        background: Some(Background::Color(role::PRIMARY.scale_alpha(fill))),
        text_color: glass::readable_accent_text(role::PRIMARY),
        border: Border {
            color: role::PRIMARY_HOVER.scale_alpha(0.4),
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        ..button::Style::default()
    }
}

/// "Có bản mới", over the repo card while the update card is closed. Under the boot splash it
/// emits nothing.
fn update_entry<'a, M: Clone + 'a>(label: String, on_press: Option<M>) -> Element<'a, M> {
    let label = text(label)
        .font(type_scale::CALLOUT.font)
        .size(type_scale::CAPTION.size)
        .width(Length::Fill);
    pressable(label, ButtonKind::Secondary, on_press)
        .width(Length::Fill)
        .padding([7, 8])
        .style(update_entry_style)
        .into()
}

/// `slot` over `below`, `gap` apart, and only `below` while there is nothing for the slot. The
/// slot keeps its place either way, so `below` keeps its state as the slot fills and empties.
fn with_slot<'a, M: 'a>(
    slot: Option<Element<'a, M>>,
    below: Element<'a, M>,
    gap: f32,
) -> iced::widget::Column<'a, M> {
    let slot = match slot {
        Some(content) => container(content).padding(Padding::ZERO.bottom(gap)).into(),
        None => Element::from(space()),
    };
    column![slot, below]
}

/// `VI | EN`. Like the rest of the sidebar it does nothing under the boot splash.
fn language_switch<'a, M: Clone + 'a>(p: &SidebarProps<'a, M>) -> Element<'a, M> {
    let current = lang::current();
    let segments = LANGUAGES
        .iter()
        .map(|&(language, code)| {
            pressable(
                container(styled(code, type_scale::CAPTION, role::LABEL)).center(Length::Fill),
                ButtonKind::Segment,
                None,
            )
            .padding(0)
            .width(Length::Fixed(LANGUAGE_SEGMENT_W))
            .height(Length::Fixed(layout_space::SEGMENT_H - 4.0))
            .selected(language == current)
            .on_press_maybe(p.interactive_chips.then(|| (p.on_set_language)(language)))
            .into()
        })
        .collect();
    let bar = selection_list(
        segments,
        LANGUAGES.iter().position(|(language, _)| *language == current),
        Axis::Horizontal,
        2.0,
        p.reduced_motion,
        glass::segment_bar(),
    );
    row![
        styled(t!("Ngôn ngữ", "Language"), type_scale::CAPTION, role::SECONDARY_LABEL)
            .width(Length::Fill),
        container(bar).padding(2).style(glass::segmented_track_style),
    ]
    .align_y(Alignment::Center)
    .padding([0.0, 4.0])
    .into()
}

pub fn sidebar<'a, M: Clone + 'a>(mut p: SidebarProps<'a, M>) -> Element<'a, M> {
    let below = p.explore.below.take();
    let brand = row![
        icons::brand_icon(22.0),
        styled(APP_NAME, type_scale::HEADLINE, role::LABEL),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .padding([0.0, 4.0]);
    // Scrolls only on screens too short for the whole list; the repo card stays pinned.
    let mut list = column![account_row(&p), hairline(Length::Fill), step_list(&p)].spacing(12);
    if let Some(below) = below {
        list = list.push(below);
    }
    let body = scrollable(list)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(glass::scrollable_style);

    let language = language_switch(&p);
    let entry = p.update.take().map(|(label, open)| {
        update_entry(label, p.interactive_chips.then_some(open))
    });
    let repo = with_slot(entry, repo_card(&p), 12.0);
    column![brand, scroll_tracked(body), language, repo]
        .spacing(12)
        .padding([layout_space::PANEL_PAD, SIDE_PAD])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn with_tip<'a, M: 'a>(content: impl Into<Element<'a, M>>, tip: String) -> Element<'a, M> {
    tooltip(
        content,
        container(
            styled(tip, type_scale::CAPTION, role::LABEL).wrapping(text::Wrapping::WordOrGlyph),
        )
        .max_width(TOOLTIP_MAX_W)
        .padding([6, 10])
        .style(glass::tooltip_style),
        tooltip::Position::Right,
    )
    .padding(0)
    .gap(8)
    .into()
}

fn rail_button<'a, M: Clone + 'a>(
    mark: Element<'a, M>,
    tip: String,
    selected: bool,
    on_press: Option<M>,
) -> Element<'a, M> {
    with_tip(
        pressable(container(mark).center(Length::Fill), ButtonKind::Row, None)
            .width(Length::Fixed(RAIL_BUTTON_W))
            .height(Length::Fixed(RAIL_BUTTON_H))
            .padding(0)
            .selected(selected)
            .on_press_maybe(on_press),
        tip,
    )
}

fn rail_account<'a, M: 'a>(p: &SidebarProps<'a, M>) -> Element<'a, M> {
    if p.is_syncing {
        let spinning = container(spinner(p.spinner_phase, p.reduced_motion, 18.0))
            .center_x(Length::Fixed(AVATAR_SIZE))
            .center_y(Length::Fixed(AVATAR_SIZE));
        return with_tip(spinning, syncing_auth_label(p.account));
    }
    with_tip(avatar(p), account_tip(p))
}

pub fn icon_rail<'a, M: Clone + 'a>(p: SidebarProps<'a, M>) -> Element<'a, M> {
    let mut rail = column![
        icons::brand_icon(22.0),
        rail_account(&p),
        hairline(Length::Fixed(RAIL_BUTTON_W)),
    ]
    .spacing(6)
    .align_x(Alignment::Center);
    // One bar per group: a step, the guide drawer and the repo drawer can each be marked at once.
    let bar = |items: Vec<Element<'a, M>>, selected: Option<usize>| {
        selection_list(items, selected, Axis::Vertical, 6.0, p.reduced_motion, glass::source_row_bar())
    };
    let steps = p
        .steps
        .iter()
        .map(|step| {
            rail_button(
                glyph(step.glyph, p.tick(step.id)),
                rail_step_tip(&p, step),
                step_marked(&p, step.id),
                p.select(step.id),
            )
        })
        .collect();
    rail = rail.push(bar(steps, step_selection(&p)));
    rail = rail.push(bar(
        vec![rail_button(
            icons::icon(IconKind::Help, 14.0, role::SECONDARY_LABEL),
            tf!("Hướng dẫn · {}", "Guide · {}", p.guide_progress()),
            p.drawer_open(DrawerTab::Guide),
            p.toggle(DrawerTab::Guide),
        )],
        p.drawer_open(DrawerTab::Guide).then_some(0),
    ));
    rail = rail.push(bar(
        vec![rail_button(
            icons::icon(IconKind::Explore, 14.0, role::SECONDARY_LABEL),
            explore_label().to_string(),
            p.explore.selected,
            p.select_explore(),
        )],
        p.explore.selected.then_some(0),
    ));
    rail = rail.push(space().height(Length::Fill));
    // The rail has room for one word: the language in use, which goes to the other when pressed.
    let current = lang::current();
    if let (Some((_, code)), Some((other, _))) = (
        LANGUAGES.iter().find(|(language, _)| *language == current),
        LANGUAGES.iter().find(|(language, _)| *language != current),
    ) {
        rail = rail.push(rail_button(
            styled(*code, type_scale::CAPTION, role::SECONDARY_LABEL).into(),
            t!("Ngôn ngữ: Tiếng Việt · bấm để đổi", "Language: English · click to change").to_string(),
            false,
            p.interactive_chips.then(|| (p.on_set_language)(*other)),
        ));
    }
    let repo = bar(
        vec![rail_button(
            dot(STATUS_DOT_SIZE + 2.0, status_dot_color(p.repo_chip_tone)),
            repo_tip(
                &repo_chip_label(&p.target_meta, p.is_git_repo),
                p.branch,
                p.ahead_count,
            ),
            p.drawer_open(DrawerTab::Repo),
            p.toggle(DrawerTab::Repo),
        )],
        p.drawer_open(DrawerTab::Repo).then_some(0),
    );
    let entry = p.update.as_ref().map(|(label, open)| {
        let open = p.interactive_chips.then(|| open.clone());
        rail_button(dot(STATUS_DOT_SIZE + 2.0, role::PRIMARY), label.clone(), false, open)
    });
    rail = rail.push(with_slot(entry, repo, 6.0).align_x(Alignment::Center));

    rail.padding([layout_space::PANEL_PAD, 0.0])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use git_canvas_core::workflow::RepoVisibility;
    use iced::advanced::layout::{Limits, Node};
    use iced::advanced::widget::{Operation, Tree};
    use iced::advanced::Layout;
    use iced::{mouse, Event, Point, Rectangle, Size};

    use super::*;
    use crate::views::guide_zone::overlay_harness;
    use crate::views::shell_stage::{RAIL_W, SIDEBAR_W};

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Msg {
        Drawer(DrawerTab),
        Step(StepId),
        Explore,
        Language(Lang),
        Update,
    }

    fn account(login: &str) -> GitHubAccountStatus {
        GitHubAccountStatus {
            gh_installed: true,
            authenticated: true,
            login: Some(login.to_string()),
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

    fn rows() -> [StepRow; 5] {
        let row = |id, label, glyph, trailing: Option<&str>| StepRow {
            id,
            label,
            glyph,
            trailing: trailing.map(str::to_string),
        };
        [
            row(StepId::Sync, "Đồng bộ GitHub", StepGlyph::Done, None),
            row(StepId::Repo, "Repo đích", StepGlyph::Done, None),
            row(StepId::Paint, "Tô biểu đồ", StepGlyph::Active, Some("+12")),
            row(StepId::Commits, "Tạo commit", StepGlyph::Warning, Some("Cảnh báo")),
            row(StepId::Push, "Push lên GitHub", StepGlyph::Number(5), None),
        ]
    }

    fn meta(remote: &str) -> TargetRepoMeta {
        TargetRepoMeta {
            visibility: RepoVisibility::Public,
            github_web_url: None,
            display_remote: Some(remote.to_string()),
            repo_parent_path: None,
            repo_leaf_name: None,
        }
    }

    fn props<'a>(remote: &str, ahead_count: u32) -> SidebarProps<'a, Msg> {
        SidebarProps {
            auth_mode: AuthMode::Gh,
            account: None,
            synced_user: None,
            avatar_handle: None,
            target_meta: meta(remote),
            is_git_repo: true,
            repo_chip_tone: RepoChipTone::Ready,
            ahead_count,
            branch: Some("main"),
            selected_step_id: StepId::Paint,
            active_drawer: None,
            is_syncing: false,
            spinner_phase: 0.0,
            reduced_motion: true,
            interactive_chips: true,
            on_toggle_drawer: Msg::Drawer,
            on_select_step: Msg::Step,
            steps: rows(),
            handover: None,
            explore: ExploreEntry { selected: false, on_select: Msg::Explore, below: None },
            on_set_language: Msg::Language,
            update: None,
        }
    }

    #[test]
    fn the_update_entry_holds_the_longest_words_on_one_line() {
        for label in
            ["Đang tải 100.200.300 · 100%", "Downloading 100.200.300 · 100%"]
        {
            let props = SidebarProps {
                update: Some((label.to_string(), Msg::Update)),
                ..props("o/r", 0)
            };
            let (_, found) = texts(sidebar(props), SIDEBAR_SIZE);
            let entry = bounds_of(&found, label);
            assert!(entry.height < 20.0, "one line: {entry:?}");
            assert!(entry.x + entry.width <= SIDEBAR_SIZE.width - SIDE_PAD - 8.0, "{entry:?}");
        }
    }

    #[test]
    fn the_update_entry_opens_the_card_from_the_sidebar_and_the_rail() {
        let label = "Có bản mới 9.9.9";
        let offered = || SidebarProps {
            update: Some((label.to_string(), Msg::Update)),
            ..props("o/r", 0)
        };

        let (_, found) = texts(sidebar(offered()), SIDEBAR_SIZE);
        let entry = bounds_of(&found, label);
        assert!(entry.y > bounds_of(&found, "Ngôn ngữ").y, "under the language switch");
        assert!(entry.y + entry.height < bounds_of(&found, "o/r").y, "over the repo card");
        assert!(entry.height < 20.0, "one line: {entry:?}");
        let hits = overlay_harness::click_each(sidebar(offered()), SIDEBAR_SIZE, [entry.center()]);
        assert_eq!(hits, vec![Msg::Update]);

        // A dot on the rail, with the label as its tooltip.
        let at = overlay_harness::grid(0..64, 0..836)
            .into_iter()
            .find(|&at| {
                overlay_harness::click_each(icon_rail(offered()), RAIL_SIZE, [at]) == [Msg::Update]
            })
            .expect("an update dot");
        assert!(hover_raises_overlay(icon_rail(offered()), RAIL_SIZE, at));
        let (_, found) = texts(icon_rail(offered()), RAIL_SIZE);
        assert!(found.iter().all(|(_, t)| t != label), "{found:?}");
        // In `PRIMARY`: the dot's colour is in the pixels the entry brought.
        let blue = |view: Element<'_, Msg>| {
            crate::theme::register_bundled_fonts_for_test();
            let shot = crate::widgets::test_rig::Rig::new(RAIL_SIZE.width, RAIL_SIZE.height)
                .frame(0, view);
            let primary = [role::PRIMARY.r, role::PRIMARY.g, role::PRIMARY.b]
                .map(|v| (v * 255.0).round() as u8);
            let (pixels, _) = shot.pixels().as_chunks::<4>();
            pixels.iter().filter(|p| near_rgb([p[0], p[1], p[2]], primary)).count()
        };
        assert!(blue(icon_rail(offered())) > blue(icon_rail(props("o/r", 0))) + 30);

        // Under the boot screen it sends nothing.
        for (view, size) in [
            (sidebar(SidebarProps { interactive_chips: false, ..offered() }), SIDEBAR_SIZE),
            (icon_rail(SidebarProps { interactive_chips: false, ..offered() }), RAIL_SIZE),
        ] {
            let everywhere = overlay_harness::grid(0..size.width as u16, 0..836);
            let hits = overlay_harness::click_each(view, size, everywhere);
            assert!(hits.is_empty(), "got {hits:?}");
        }
    }

    /// The step list and the rail as drawn, with what `handover` shows of its ticks.
    fn step_shots(handover: Option<&HandOver>) -> [Vec<u8>; 2] {
        use crate::widgets::test_rig::Rig;
        crate::theme::register_bundled_fonts_for_test();
        let mut p = props("owner/repo", 0);
        p.handover = handover;
        let list = Rig::new(220.0, 200.0).frame(0, step_list(&p)).pixels().to_vec();
        let rail = Rig::new(64.0, 600.0).frame(0, icon_rail(p)).pixels().to_vec();
        [list, rail]
    }

    #[test]
    fn a_tick_under_way_stands_where_the_done_mark_goes() {
        let mut handover = HandOver::default();
        handover.arm(StepId::Sync);
        let mut marks = [StepGlyph::Number(0); 5];
        marks[0] = StepGlyph::Done;
        handover.observe(marks);
        let [list, rail] = step_shots(None);
        let [drawing_list, drawing_rail] = step_shots(Some(&handover));
        assert_ne!(drawing_list, list, "nothing of the tick is drawn yet");
        assert_ne!(drawing_rail, rail);

        handover.snap();
        assert_eq!(step_shots(Some(&handover)), [list, rail]);
    }

    #[test]
    fn the_bar_rests_on_the_selected_step_and_on_the_open_drawer() {
        let mut p = props("owner/repo", 0);
        assert_eq!(step_selection(&p), Some(2), "Paint is the third row");
        for (index, id) in [StepId::Sync, StepId::Repo, StepId::Paint, StepId::Commits, StepId::Push]
            .into_iter()
            .enumerate()
        {
            p.selected_step_id = id;
            assert_eq!(step_selection(&p), Some(index));
        }
        // The guide and repo drawers have their own bars, so a step stays marked beside them.
        p.active_drawer = Some(DrawerTab::Guide);
        assert!(p.drawer_open(DrawerTab::Guide) && !p.drawer_open(DrawerTab::Repo));
        assert_eq!(step_selection(&p), Some(4));
    }

    #[derive(Default)]
    struct Texts(Vec<(Rectangle, String)>);

    impl Operation<()> for Texts {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<()>)) {
            operate(self);
        }

        fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle, text: &str) {
            self.0.push((bounds, text.to_string()));
        }
    }

    fn renderer() -> iced::Renderer {
        crate::theme::register_bundled_fonts_for_test();
        crate::theme::test_renderer(13.0)
    }

    /// Every text the view draws, with its bounds, when laid out at `size`.
    fn texts(mut view: Element<'_, Msg>, size: Size) -> (Node, Vec<(Rectangle, String)>) {
        let renderer = renderer();
        let mut tree = Tree::new(view.as_widget());
        let node =
            view.as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        let mut op = Texts::default();
        view.as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut op);
        (node, op.0)
    }

    fn bounds_of(texts: &[(Rectangle, String)], needle: &str) -> Rectangle {
        texts
            .iter()
            .find(|(_, t)| t == needle)
            .map(|(b, _)| *b)
            .unwrap_or_else(|| panic!("missing text {needle:?} in {texts:?}"))
    }

    /// Whether resting the cursor at `at` raises an overlay (a tooltip).
    fn hover_raises_overlay(mut view: Element<'_, Msg>, size: Size, at: Point) -> bool {
        let renderer = renderer();
        let mut tree = Tree::new(view.as_widget());
        let node =
            view.as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(size, size));
        let mut messages = Vec::new();
        let mut shell = iced::advanced::Shell::new(&mut messages);
        view.as_widget_mut().update(
            &mut tree,
            &Event::Mouse(mouse::Event::CursorMoved { position: at }),
            Layout::new(&node),
            mouse::Cursor::Available(at),
            &renderer,
            &mut iced::advanced::clipboard::Null,
            &mut shell,
            &Rectangle::with_size(size),
        );
        let raised = view
            .as_widget_mut()
            .overlay(
                &mut tree,
                Layout::new(&node),
                &renderer,
                &Rectangle::with_size(size),
                iced::Vector::ZERO,
            )
            .is_some();
        raised
    }

    const SIDEBAR_SIZE: Size = Size::new(SIDEBAR_W, 836.0);
    const RAIL_SIZE: Size = Size::new(RAIL_W, 836.0);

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
        assert_eq!(repo_chip_label(&local_only, false), "Chưa có repo");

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
        assert_eq!(
            syncing_auth_label(Some(&account("ThuanTran260"))),
            "Đang kết nối @ThuanTran260…"
        );
    }

    #[test]
    fn sidebar_row_click_selects_step() {
        let (_, found) = texts(sidebar(props("o/r", 0)), SIDEBAR_SIZE);
        let third = bounds_of(&found, "Tô biểu đồ").center();
        let hits = overlay_harness::click_each(sidebar(props("o/r", 0)), SIDEBAR_SIZE, [third]);
        assert_eq!(hits, vec![Msg::Step(StepId::Paint)]);
    }

    #[test]
    fn sidebar_reaches_both_drawers_and_stays_silent_when_not_interactive() {
        let (_, found) = texts(sidebar(props("o/r", 2)), SIDEBAR_SIZE);
        let points = [
            bounds_of(&found, "Hướng dẫn").center(),
            bounds_of(&found, "o/r").center(),
        ];
        let hits = overlay_harness::click_each(sidebar(props("o/r", 2)), SIDEBAR_SIZE, points);
        assert_eq!(
            hits,
            vec![Msg::Drawer(DrawerTab::Guide), Msg::Drawer(DrawerTab::Repo)]
        );

        let silent = SidebarProps {
            interactive_chips: false,
            ..props("o/r", 2)
        };
        let everywhere = overlay_harness::grid(0..232, 0..836);
        let hits = overlay_harness::click_each(sidebar(silent), SIDEBAR_SIZE, everywhere);
        assert!(hits.is_empty(), "got {hits:?}");

    }

    #[test]
    fn repo_card_wraps_long_names_without_touching_the_ahead_pill() {
        let long = format!(
            "very-long-organization-name-exceeding-limit/{}",
            "super-long-repository-name-segment-".repeat(3)
        );
        // 22 characters: short, but already too wide for one line of the column.
        for remote in ["ThuanTran260/Dump-repo", long.as_str()] {
            let (node, found) = texts(sidebar(props(remote, 12)), SIDEBAR_SIZE);
            assert!(node.bounds().width <= SIDEBAR_W);
            let name = bounds_of(&found, remote);
            let pill = bounds_of(&found, "↑12");
            assert!(name.intersection(&pill).is_none(), "{name:?} over {pill:?}");
            assert!(pill.width >= 16.0, "pill starved: {pill:?}");
            assert!(pill.height <= 18.0, "pill wrapped: {pill:?}");
            for bounds in [name, pill] {
                assert!(
                    bounds.x >= 0.0 && bounds.x + bounds.width <= SIDEBAR_W,
                    "{bounds:?} leaves the column"
                );
                assert!(bounds.y + bounds.height <= SIDEBAR_SIZE.height);
            }
        }
    }

    #[test]
    fn usernames_and_repo_names_stay_in_the_column_when_very_long() {
        let login = account("very-long-github-organization-contributor-handle-2026");
        let with_account = SidebarProps {
            account: Some(&login),
            ..props("o/r", 0)
        };
        let (_, found) = texts(sidebar(with_account), SIDEBAR_SIZE);
        let name = bounds_of(&found, "@very-long-github-organization-contributor-handle-2026");
        assert!(name.x + name.width <= SIDEBAR_W, "{name:?}");
    }

    fn exploring<'a>(below: Option<Element<'a, Msg>>) -> SidebarProps<'a, Msg> {
        SidebarProps {
            explore: ExploreEntry { selected: true, on_select: Msg::Explore, below },
            ..props("o/r", 0)
        }
    }

    #[test]
    fn explore_is_under_the_guide_and_opens_with_a_click() {
        let (_, found) = texts(sidebar(props("o/r", 0)), SIDEBAR_SIZE);
        let entry = bounds_of(&found, "Khám phá");
        assert!(entry.y > bounds_of(&found, "Hướng dẫn").y);
        let hits = overlay_harness::click_each(sidebar(props("o/r", 0)), SIDEBAR_SIZE, [entry.center()]);
        assert_eq!(hits, vec![Msg::Explore]);
    }

    #[test]
    fn while_exploring_no_step_row_is_marked() {
        let p = exploring(None);
        assert_eq!(step_selection(&p), None);
        for step in &p.steps {
            assert!(!step_marked(&p, step.id), "{step:?}");
        }

    }

    #[test]
    fn what_explore_brings_stands_below_its_row() {
        let below = || Some(text("danh sách file").into());
        let (_, found) = texts(sidebar(exploring(below())), SIDEBAR_SIZE);
        assert!(bounds_of(&found, "danh sách file").y > bounds_of(&found, "Khám phá").y);
        // The rail has no room for it.
        let (_, found) = texts(icon_rail(exploring(below())), RAIL_SIZE);
        assert!(found.iter().all(|(_, t)| t != "danh sách file"), "{found:?}");
    }

    #[test]
    fn the_rail_has_explore_with_a_tooltip() {
        let at = overlay_harness::grid(0..64, 0..836)
            .into_iter()
            .find(|&at| {
                overlay_harness::click_each(icon_rail(props("o/r", 0)), RAIL_SIZE, [at]) == [Msg::Explore]
            })
            .expect("an explore button");
        assert!(hover_raises_overlay(icon_rail(props("o/r", 0)), RAIL_SIZE, at));
        let silent = SidebarProps { interactive_chips: false, ..props("o/r", 0) };
        let everywhere = overlay_harness::grid(0..64, 0..836);
        assert!(overlay_harness::click_each(icon_rail(silent), RAIL_SIZE, everywhere).is_empty());
    }

    #[test]
    fn rail_shows_tooltips_not_labels() {
        let (node, found) = texts(icon_rail(props("o/r", 2)), RAIL_SIZE);
        assert_eq!(node.bounds().width, RAIL_W);
        for label in ["Đồng bộ GitHub", "Tô biểu đồ", "Hướng dẫn", "o/r"] {
            assert!(
                found.iter().all(|(_, t)| t != label),
                "rail draws {label:?}"
            );
        }

        // The last step still shows its number; hovering it raises its tooltip.
        let fifth = bounds_of(&found, "5").center();
        assert!(hover_raises_overlay(
            icon_rail(props("o/r", 2)),
            RAIL_SIZE,
            fifth
        ));
        assert!(!hover_raises_overlay(
            icon_rail(props("o/r", 2)),
            RAIL_SIZE,
            Point::new(2.0, 830.0)
        ));
    }

    #[test]
    fn rail_tooltips_carry_what_the_labels_said() {
        let all = rows();
        assert_eq!(step_tip(&all[2]), "Tô biểu đồ · +12");
        assert_eq!(step_tip(&all[0]), "Đồng bộ GitHub");
        assert_eq!(
            repo_tip("owner/repo", Some("main"), 2),
            "owner/repo · main · ↑2"
        );
        assert_eq!(repo_tip("Chưa có repo", None, 0), "Chưa có repo");
    }

    fn lines(auth_mode: AuthMode, login: Option<&str>, synced: Option<&str>) -> (String, String) {
        let gh = login.map(account);
        let p = SidebarProps {
            auth_mode,
            account: gh.as_ref(),
            synced_user: synced,
            ..props("o/r", 0)
        };
        let (name, detail) = account_lines(&p);
        (name, detail.unwrap_or_default().to_string())
    }

    #[test]
    fn account_row_names_the_synced_user_when_it_is_not_the_gh_login() {
        let pair = |name: &str, detail: &str| (name.to_string(), detail.to_string());
        assert_eq!(
            lines(AuthMode::Public, Some("me"), Some("octocat")),
            pair("@octocat", "Public")
        );
        assert_eq!(
            lines(AuthMode::Pat, None, Some("octocat")),
            pair("@octocat", "PAT (RAM)")
        );
        assert_eq!(
            lines(AuthMode::Gh, None, Some("octocat")),
            pair("@octocat", "GitHub CLI")
        );
        // GitHub logins ignore case, so this is the signed-in account.
        assert_eq!(
            lines(AuthMode::Gh, Some("Me"), Some("me")),
            pair("@Me", "GitHub CLI")
        );
        assert_eq!(lines(AuthMode::Public, None, None), pair("Public", ""));
    }

    #[test]
    fn rail_tooltips_carry_the_full_username() {
        let user = "very-long-public-contributor-handle-39c";
        let p = SidebarProps {
            auth_mode: AuthMode::Public,
            synced_user: Some(user),
            ..props("o/r", 0)
        };
        assert_eq!(account_tip(&p), format!("@{user} · Public"));

        let mut sync_row = rows()[0].clone();
        sync_row.trailing = None;
        assert_eq!(
            rail_step_tip(&p, &sync_row),
            format!("Đồng bộ GitHub · @{user}")
        );
        assert_eq!(rail_step_tip(&p, &rows()[2]), "Tô biểu đồ · +12");
    }

    #[test]
    fn signed_out_avatar_is_neutral() {
        assert_eq!(
            avatar_letter(AuthMode::Gh, None),
            ("?".to_string(), role::SECONDARY_LABEL)
        );
        assert_eq!(
            avatar_letter(AuthMode::Gh, Some("octocat")),
            ("O".to_string(), role::SUCCESS)
        );
    }

    #[test]
    fn rail_reaches_steps_and_both_drawers() {
        let points = overlay_harness::grid(0..64, 0..836);
        let hits = overlay_harness::click_each(icon_rail(props("o/r", 0)), RAIL_SIZE, points);
        for wanted in StepId::all()
            .map(Msg::Step)
            .into_iter()
            .chain([DrawerTab::Repo, DrawerTab::Guide].map(Msg::Drawer))
        {
            assert!(hits.contains(&wanted), "{wanted:?} unreachable: {hits:?}");
        }
    }

    /// Draws `view` with the pointer at `at` (so the row under it is hovered) and returns the
    /// RGB of the pixel at `at`.
    fn pixel_under_pointer(view: Element<'_, Msg>, size: Size, at: Point) -> [u8; 3] {
        use iced::advanced::clipboard::Null;
        use iced_runtime::core::renderer::Headless as _;
        use iced_runtime::user_interface::{Cache, UserInterface};

        crate::theme::register_bundled_fonts_for_test();
        let mut renderer = crate::theme::test_renderer(13.0);
        let cursor = mouse::Cursor::Available(at);
        let mut ui = UserInterface::build(view, size, Cache::new(), &mut renderer);
        // A button learns it is hovered from the redraw event.
        let mut messages = Vec::new();
        let _ = ui.update(
            &[Event::Window(iced::window::Event::RedrawRequested(std::time::Instant::now()))],
            cursor,
            &mut renderer,
            &mut Null,
            &mut messages,
        );
        ui.draw(
            &mut renderer,
            &crate::theme::dark_theme(),
            &iced::advanced::renderer::Style { text_color: role::LABEL },
            cursor,
        );
        let rgba = renderer.screenshot(Size::new(size.width as u32, size.height as u32), 1.0, iced::Color::BLACK);
        let i = ((at.y as u32 * size.width as u32 + at.x as u32) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    }

    /// The colour of the bar at rest, as drawn.
    fn bar_rgb() -> [u8; 3] {
        let Background::Gradient(iced::Gradient::Linear(linear)) = glass::source_row_bar().background
        else {
            panic!("the bar is a gradient");
        };
        let c = linear.stops.iter().flatten().next().expect("a stop").color;
        assert_eq!(c.a, 1.0, "the bar is opaque");
        [c.r, c.g, c.b].map(|v| (v * 255.0).round() as u8)
    }

    fn near_rgb(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2)
    }

    /// The bar must show through the real, styled rows: a fill on the selected button, even a
    /// hover or pressed one, would hide it (the pointer rests on the row after a click).
    #[test]
    fn the_bar_stays_visible_under_the_pointer_on_real_sidebar_and_rail_rows() {
        let size = Size::new(220.0, 260.0);
        let p = props("o/r", 0);
        let node = overlay_harness::layout(step_list(&p), size);
        let selected = Layout::new(&node).children().next().expect("steps").children().nth(2).expect("row 3").bounds();
        // Left of the glyph, inside the row's rounded corners: no text or icon there.
        let at = Point::new(selected.x + 3.0, selected.center_y());
        assert!(
            near_rgb(pixel_under_pointer(step_list(&p), size, at), bar_rgb()),
            "sidebar row hidden under the pointer"
        );

        let rail = || {
            let buttons = (0..5)
                .map(|i| rail_button(space().width(1).height(1).into(), String::new(), i == 2, None))
                .collect();
            selection_list(buttons, Some(2), Axis::Vertical, 6.0, true, glass::source_row_bar())
        };
        let rail_size = Size::new(64.0, 260.0);
        let node = overlay_harness::layout(rail(), rail_size);
        let button = Layout::new(&node).children().nth(2).expect("button 3").bounds();
        let at = Point::new(button.x + 3.0, button.center_y());
        assert!(
            near_rgb(pixel_under_pointer(rail(), rail_size, at), bar_rgb()),
            "rail button hidden under the pointer"
        );
    }
}
