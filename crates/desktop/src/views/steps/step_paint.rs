use git_canvas_core::models::CommitEntryInput;
use iced::widget::{column, row, text};
use iced::{Element, Length};

use crate::theme::{self, role};
use crate::views::paint_toolbar::{brush_controls, BrushProps};
use crate::views::steps::{grouped_list, staggered_notice, sub_card_faded, Stagger};
use crate::widgets::moving_list::{moving_list_or, row_key, Cell, Look, Row};
use crate::widgets::notice::Notice;

pub struct StepPaintProps<Message> {
    pub brush: BrushProps<Message>,
    pub planned_commit_total: u32,
    pub planned_day_count: usize,
    /// The largest visible draft count on any one day.
    pub max_cell_count: u32,
    pub lock_unverified: bool,
    pub stagger: Stagger,
}

/// Step 3's inspector body: the brush, then what the draft holds so far.
pub fn step_paint<'a, Message: Clone + 'a>(props: StepPaintProps<Message>) -> Element<'a, Message> {
    let stagger = props.stagger;
    let mut blocks = column![stagger.block(0, brush_controls(props.brush))].spacing(12);

    if props.planned_commit_total > 0 {
        blocks = blocks.push(stagger.block(
            1,
            grouped_list([
                stat_row(props.planned_commit_total.to_string(), "commit nháp"),
                stat_row(props.planned_day_count.to_string(), "số ngày được tô"),
                stat_row(props.max_cell_count.to_string(), "ô đậm nhất"),
            ]),
        ));
    }

    let unverified = props.lock_unverified.then(|| {
        Notice::new(
            "Đang bật 'Chỉ tô ô trống' nhưng chưa có dữ liệu khớp cho tài khoản/năm đang chọn — hãy Fetch ở Bước 1 trước khi xem trước hoặc Auto-fill.",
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
            text("Chưa có ô nháp nào — tô trên biểu đồ hoặc dùng Auto-fill.")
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
                    text: format!("{} commit", entry.count),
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
