use git_canvas_core::{lang, t, tf};
use git_canvas_core::models::CommitEntryInput;
use iced::widget::{column, row, text};
use iced::{Element, Length};

use crate::theme::{self, role};
use crate::views::paint_toolbar::{brush_controls, BrushProps};
use crate::views::steps::{grouped_list, staggered_notice, sub_card_faded, Stagger};
use crate::widgets::moving_list::{moving_list_or, row_key, Cell, Look, Row};
use crate::widgets::notice::{with_notice, Notice};

pub struct StepPaintProps<Message> {
    pub brush: BrushProps<Message>,
    pub planned_commit_total: u32,
    pub planned_day_count: usize,
    /// The largest visible draft count on any one day.
    pub max_cell_count: u32,
    pub lock_unverified: bool,
    /// Commits of an earlier run that are not pushed, while "Empty days only" is on; 0 else.
    pub earlier_run_commits: u32,
    pub stagger: Stagger,
}

/// Step 3's inspector body: the brush, then what the draft holds so far.
pub fn step_paint<'a, Message: Clone + 'a>(props: StepPaintProps<Message>) -> Element<'a, Message> {
    let stagger = props.stagger;
    // Under the switch: only commits made in this run lock their days.
    let count = props.earlier_run_commits;
    let earlier = (count > 0).then(|| {
        Notice::new(
            tf!(
                "Có {count} commit chưa push từ lần chạy trước; 'Chỉ tô ô trống' không khóa các ngày đó.";
                "Not pushed yet from an earlier run: {}. 'Empty days only' does not lock those days.",
                lang::plural(count, "commit")
            ),
            role::WARNING,
        )
    });
    let brush = with_notice(Some(brush_controls(props.brush)), earlier, 8.0);
    let mut blocks = column![stagger.block(0, brush)].spacing(12);

    if props.planned_commit_total > 0 {
        blocks = blocks.push(stagger.block(
            1,
            grouped_list([
                stat_row(props.planned_commit_total.to_string(), t!("commit nháp", "draft commits")),
                stat_row(props.planned_day_count.to_string(), t!("số ngày được tô", "painted days")),
                stat_row(props.max_cell_count.to_string(), t!("ô đậm nhất", "most on one day")),
            ]),
        ));
    }

    let unverified = props.lock_unverified.then(|| {
        Notice::new(
            t!(
                "Đang bật 'Chỉ tô ô trống' nhưng chưa có dữ liệu khớp cho tài khoản/năm đang chọn — hãy Fetch ở Bước 1 trước khi xem trước hoặc Auto-fill.",
                "'Empty days only' is on, but there is no matching data for this account and year — Fetch in Step 1 before previewing or using Auto-fill."
            ),
            role::WARNING,
        )
    });
    let slot = 1 + usize::from(props.planned_commit_total > 0);
    staggered_notice(stagger, slot, blocks.into(), unverified, 12.0)
}

/// Step 3's detail area: every day the draft would commit on, oldest first. The same single
/// block with days and without, so its rows can move.
pub fn draft_list<'a, Message: 'a>(entries: Vec<CommitEntryInput>) -> Vec<Element<'a, Message>> {
    let rows = day_rows(entries);
    vec![moving_list_or(rows, Look::Grouped, |alpha| {
        sub_card_faded(
            text(t!(
                "Chưa có ô nháp nào — tô trên biểu đồ hoặc dùng Auto-fill.",
                "The draft is empty — paint on the graph or use Auto-fill."
            ))
                .size(12)
                .color(role::SECONDARY_LABEL.scale_alpha(alpha)),
            alpha,
        )
    })]
}

/// A row per day, known by its date: a day painted again stays the same row.
fn day_rows(entries: Vec<CommitEntryInput>) -> Vec<Row> {
    entries
        .into_iter()
        .map(|entry| Row {
            key: row_key(&[&entry.date]),
            cells: vec![
                Cell {
                    text: entry.date,
                    font: theme::MONO_FONT,
                    size: 12.0,
                    color: role::LABEL,
                    width: Length::Fill,
                    wrap: false,
                },
                Cell {
                    text: tf!("{} commit", entry.count; "{}", lang::plural(entry.count, "commit")),
                    font: theme::MONO_FONT,
                    size: 12.0,
                    color: role::SECONDARY_LABEL,
                    width: Length::Shrink,
                    wrap: false,
                },
            ],
            ticked: None,
        })
        .collect()
}

/// One draft figure: its caption and, at the right edge, the mono value.
fn stat_row<'a, Message: 'a>(value: String, caption: &'a str) -> Element<'a, Message> {
    row![
        text(caption)
            .size(12)
            .color(role::SECONDARY_LABEL)
            .width(Length::Fill),
        text(value)
            .font(theme::MONO_FONT)
            .size(12)
            .color(role::LABEL),
    ]
    .spacing(8)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(date: &str, count: i64) -> CommitEntryInput {
        CommitEntryInput { date: date.to_string(), count }
    }

    #[test]
    fn a_day_is_known_by_its_date_whatever_it_holds() {
        let rows = day_rows(vec![entry("2026-01-01", 1), entry("2026-01-02", 1)]);
        let painted_again = day_rows(vec![entry("2026-01-01", 4)]);
        assert_ne!(rows[0].key, rows[1].key);
        assert_eq!(painted_again[0].key, rows[0].key);
    }
}
