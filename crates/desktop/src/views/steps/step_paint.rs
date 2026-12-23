use git_canvas_core::models::CommitEntryInput;
use iced::widget::{column, row, text};
use iced::{Element, Length};

use crate::theme::{self, role};
use crate::views::paint_toolbar::{brush_controls, BrushProps};
use crate::views::steps::{grouped_list, staggered_notice, sub_card, Stagger};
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

/// Step 3's detail area: every day the draft would commit on, oldest first.
pub fn draft_list<'a, Message: 'a>(entries: Vec<CommitEntryInput>) -> Vec<Element<'a, Message>> {
    if entries.is_empty() {
        return vec![sub_card(
            text("Chưa có ô nháp nào — tô trên biểu đồ hoặc dùng Auto-fill.")
                .size(12)
                .color(role::SECONDARY_LABEL),
        )];
    }
    let rows = entries.into_iter().map(|entry| {
        row![
            text(entry.date)
                .font(theme::MONO_FONT)
                .size(12)
                .color(role::LABEL)
                .width(Length::Fill),
            text(format!("{} commit", entry.count))
                .font(theme::MONO_FONT)
                .size(12)
                .color(role::SECONDARY_LABEL),
        ]
        .spacing(8)
        .into()
    });
    vec![grouped_list(rows)]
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
