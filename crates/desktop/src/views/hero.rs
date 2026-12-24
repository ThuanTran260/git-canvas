//! Center hero: the year's headline, the year segmented control and the heatmap.

use git_canvas_core::{lang, t, tf};
use iced::widget::{column, container, pick_list, row, space, text};
use iced::{Alignment, Border, Color, Element, Length, Theme};

use git_canvas_core::calendar::YearOption;

use crate::flight::{badge_slot, pill};
use crate::widgets::dropdown::dropdown;
use crate::widgets::pressable::{pressable, ButtonKind};
use crate::glass;
use crate::theme::{radii, role, space as layout, type_scale, TextStyle};
use crate::views::split_wrap_row;
use crate::views::steps::step_sync::YearChoice;
use crate::views::steps::pick_list_menu_style;
use crate::widgets::selection_bar::{Axis, SelectionList};
use crate::widgets::wave_link::acted;

/// Years shown as segments; older ones move to the overflow menu.
pub const MAX_YEAR_SEGMENTS: usize = 4;

/// Height reserved for the badge and legend row.
const BADGE_H: f32 = 20.0;

pub struct HeroProps<'a, Message> {
    /// Fetched contributions of the viewed year; `None` until it is synced.
    pub total: Option<u64>,
    pub year_label: String,
    pub draft_cells: usize,
    /// Newest first.
    pub years: Vec<YearChoice>,
    pub selected_year: YearChoice,
    /// False while the repository is busy, when the year must not change.
    pub years_enabled: bool,
    pub on_select_year: fn(YearChoice) -> Message,
    pub reduced_motion: bool,
    /// The grid with its month and weekday axes.
    pub heatmap: Element<'a, Message>,
    /// The draft counter, left of the legend.
    pub draft: DraftBadge,
    /// The counter of commits waiting for a push, right of the draft's.
    pub pending: Option<Element<'a, Message>>,
}

/// The draft counter, which keeps its place while it is not there.
pub struct DraftBadge {
    pub label: String,
    pub accent: Color,
    /// How far it is there, `0.0..=1.0`.
    pub shown: f32,
    /// Whether it is meant to be.
    pub there: bool,
}

/// Splits the years into the segments on show and the ones left for the overflow menu.
pub fn year_segments(
    years: &[YearChoice],
    max_visible: usize,
) -> (Vec<YearChoice>, Vec<YearChoice>) {
    let (shown, overflow) = years.split_at(max_visible.min(years.len()));
    (shown.to_vec(), overflow.to_vec())
}

/// `1234567` as `1.234.567` in Vietnamese and `1,234,567` in English.
fn group_thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(if lang::current() == lang::Lang::Vi { '.' } else { ',' });
        }
        grouped.push(digit);
    }
    grouped
}

fn headline_text(total: Option<u64>) -> String {
    let total = total.map_or_else(|| "—".to_string(), group_thousands);
    tf!("{total} contribution"; "{}", lang::plural(total, "contribution"))
}

/// Second headline line: the period shown and how many cells the draft paints.
fn period_caption(selected: YearOption, year_label: &str, draft_cells: usize) -> String {
    let period = match selected {
        YearOption::LastYear => t!("trong 12 tháng qua", "in the last 12 months").to_string(),
        YearOption::Specific(_) => tf!("trong năm {year_label}", "in {year_label}"),
    };
    tf!(
        "{period} · {draft_cells} ô đang tô nháp";
        "{period} · {} in draft", lang::plural(draft_cells, "day")
    )
}

fn styled<'a>(content: impl text::IntoFragment<'a>, style: TextStyle) -> iced::widget::Text<'a> {
    text(content).size(style.size).font(style.font)
}

/// Which item of the year control the selection bar rests on: a year on show, or the pick
/// list ("Khác") when it holds the selection. `None` when the year is in neither.
pub fn year_selection(years: &[YearChoice], selected: YearChoice) -> Option<usize> {
    let (shown, overflow) = year_segments(years, MAX_YEAR_SEGMENTS);
    shown
        .iter()
        .position(|year| *year == selected)
        .or_else(|| overflow.contains(&selected).then_some(shown.len()))
}

/// The year segmented control with its overflow menu and one sliding selection bar.
pub fn year_control<'a, Message: Clone + 'a>(
    years: &[YearChoice],
    selected: YearChoice,
    enabled: bool,
    reduced_motion: bool,
    on_select: fn(YearChoice) -> Message,
) -> Element<'a, Message> {
    let (shown, overflow) = year_segments(years, MAX_YEAR_SEGMENTS);
    let segment = |label: String, active: bool| {
        pressable(
            container(styled(label, type_scale::CALLOUT))
                .center_y(Length::Fill),
            ButtonKind::Segment,
            None,
        )
        .padding([0, 10])
        .height(Length::Fixed(layout::SEGMENT_H - 4.0))
        .selected(active)
    };

    let mut items: Vec<Element<'a, Message>> = Vec::new();
    for year in shown {
        let mut btn = segment(year.to_string(), year == selected);
        if enabled {
            btn = btn.on_press(on_select(year));
        }
        items.push(btn.into());
    }
    if !overflow.is_empty() {
        let hidden_selection = overflow.contains(&selected).then_some(selected);
        items.push(if enabled {
            acted(
                dropdown(overflow, hidden_selection, on_select)
                    .placeholder(t!("Khác", "Other"))
                    .padding([3, 8])
                    .text_size(type_scale::CALLOUT.size)
                    .font(type_scale::CALLOUT.font)
                    .style(glass::bar_pick_list_style(hidden_selection.is_some()))
                    .menu_style(pick_list_menu_style),
                glass::bar_pick_list_style(hidden_selection.is_some())(
                    &Theme::Dark,
                    pick_list::Status::Active,
                )
                .border,
            )
        } else {
            // A dropdown cannot be disabled; an inert segment stands in while busy.
            let label = hidden_selection.map_or_else(|| t!("Khác", "Other").to_string(), |y| y.to_string());
            segment(label, hidden_selection.is_some()).into()
        });
    }

    let segments = SelectionList::new(
        items,
        year_selection(years, selected),
        Axis::Horizontal,
        2.0,
        reduced_motion,
        glass::segment_bar(),
    )
    .align(Alignment::Center);

    container(segments)
        .padding(2)
        .style(glass::segmented_track_style)
        .into()
}

fn legend<'a, Message: 'a>() -> Element<'a, Message> {
    let caption = |label: &'a str| {
        styled(label, type_scale::CAPTION2).color(role::SECONDARY_LABEL)
    };
    let mut legend = row![caption(t!("Ít", "Less"))].spacing(4).align_y(Alignment::Center);
    for level in role::HEAT {
        legend = legend.push(
            container(space::Space::new().width(11).height(11)).style(move |_| container::Style {
                background: Some(iced::Background::Color(level)),
                border: Border {
                    color: role::SEPARATOR,
                    width: 1.0,
                    radius: radii::CELL.into(),
                },
                snap: true,
                ..container::Style::default()
            }),
        );
    }
    // As tall as the badges beside it: the panel, and so the rendered glass, keeps its
    // size when the first draft cell brings a badge in.
    container(legend.push(caption(t!("Nhiều", "More")))).center_y(Length::Fixed(BADGE_H)).into()
}

pub fn hero<'a, Message: Clone + 'a>(props: HeroProps<'a, Message>) -> Element<'a, Message> {
    let headline = column![
        styled(headline_text(props.total), type_scale::TITLE).color(role::LABEL),
        styled(
            period_caption(props.selected_year.option, &props.year_label, props.draft_cells),
            type_scale::BODY
        )
        .color(role::SECONDARY_LABEL),
    ]
    .spacing(2);
    let years = year_control(
        &props.years,
        props.selected_year,
        props.years_enabled,
        props.reduced_motion,
        props.on_select_year,
    );

    // The gap between the two counters is the draft's, which may take no room.
    let gap = if props.pending.is_some() { 8.0 } else { 0.0 };
    let DraftBadge { label, accent, shown, there } = props.draft;
    let draft = |share| pill(label.clone(), accent, share);
    let mut badges = row![badge_slot(draft, shown, there, gap)].align_y(Alignment::Center);
    if let Some(pending) = props.pending {
        badges = badges.push(pending);
    }

    let body = column![
        split_wrap_row(headline, years, 12.0, 8.0),
        props.heatmap,
        split_wrap_row(badges.wrap().vertical_spacing(6), legend(), 10.0, 6.0),
    ]
    .spacing(12)
    .width(Length::Fill);

    container(body)
        .padding(layout::PANEL_PAD)
        .width(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use iced::{Point, Size};

    use super::*;
    use crate::views::guide_zone::overlay_harness;

    fn years(count: i32) -> Vec<YearChoice> {
        (0..count)
            .map(|back| YearChoice {
                option: YearOption::Specific(2026 - back),
            })
            .collect()
    }

    #[test]
    fn year_segments_overflow_after_four() {
        let all = years(6);
        let (shown, overflow) = year_segments(&all, MAX_YEAR_SEGMENTS);
        assert_eq!((shown.len(), overflow.len()), (4, 2));
        assert_eq!(shown, all[..4]);
        assert_eq!(overflow, all[4..]);

        let few = years(3);
        assert_eq!(year_segments(&few, 4), (few.clone(), Vec::new()));
    }

    #[test]
    fn headline_groups_thousands_and_dashes_when_unsynced() {
        assert_eq!(headline_text(Some(0)), "0 contribution");
        assert_eq!(headline_text(Some(999)), "999 contribution");
        assert_eq!(headline_text(Some(1234)), "1.234 contribution");
        assert_eq!(headline_text(Some(1_234_567)), "1.234.567 contribution");
        assert_eq!(headline_text(None), "— contribution");
    }

    #[test]
    fn caption_names_the_period_without_the_english_year_label() {
        assert_eq!(
            period_caption(YearOption::Specific(2025), "2025", 3),
            "trong năm 2025 · 3 ô đang tô nháp"
        );
        let trailing = period_caption(YearOption::LastYear, "Last year", 0);
        assert_eq!(trailing, "trong 12 tháng qua · 0 ô đang tô nháp");
        assert!(!trailing.contains("Last year"));
    }

    #[test]
    fn the_bar_rests_on_a_year_on_show_or_on_the_pick_list_that_holds_the_selection() {
        let all = years(6);
        for (index, year) in all.iter().take(4).enumerate() {
            assert_eq!(year_selection(&all, *year), Some(index));
        }
        // The two older years live in the pick list, which is the item after the four.
        assert_eq!(year_selection(&all, all[4]), Some(4));
        assert_eq!(year_selection(&all, all[5]), Some(4));
        let unknown = YearChoice { option: YearOption::Specific(1999) };
        assert_eq!(year_selection(&all, unknown), None);
        // Without overflow there is no pick list to hold anything.
        let few = years(3);
        assert_eq!(year_selection(&few, all[4]), None);
        assert_eq!(year_selection(&few, few[2]), Some(2));
    }

    /// Years published by clicking across the control, in first-hit order.
    fn clicked(enabled: bool) -> Vec<YearChoice> {
        let all = years(6);
        let control = year_control(&all, all[0], enabled, true, |year| year);
        let points = (0..400u16)
            .step_by(4)
            .map(|x| Point::new(f32::from(x), layout::SEGMENT_H / 2.0));
        let mut hits = overlay_harness::click_each(control, Size::new(400.0, 40.0), points);
        hits.dedup();
        hits
    }

    #[test]
    fn year_segments_select_their_year_and_disabled_ones_do_nothing() {
        assert_eq!(clicked(true), years(4));
        assert_eq!(clicked(false), Vec::new());
    }
}
