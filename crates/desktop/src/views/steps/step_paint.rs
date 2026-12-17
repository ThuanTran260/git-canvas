use git_canvas_core::models::CommitEntryInput;
use git_canvas_core::workflow::StepId;
use iced::widget::{button, column, container, row, text};
use iced::{Border, Element, Length};

use crate::glass;
use crate::theme::{self, colors};
use crate::views::split_wrap_row;
use crate::views::steps::{banner, grouped_list, sub_card, Stagger};

pub struct StepPaintProps<Message> {
    pub planned_commit_total: u32,
    pub planned_day_count: usize,
    /// The largest visible draft count on any one day.
    pub max_cell_count: u32,
    pub lock_unverified: bool,
    pub busy: bool,
    pub on_open_autofill: Message,
    pub on_select_step: fn(StepId) -> Message,
    pub stagger: Stagger,
}

pub fn step_paint<'a, Message: Clone + 'a>(props: StepPaintProps<Message>) -> Element<'a, Message> {
    let summary_view: Element<'a, Message> = if props.planned_commit_total > 0 {
        row![
            stat_tile(props.planned_commit_total.to_string(), "commit nháp"),
            stat_tile(props.planned_day_count.to_string(), "số ngày được tô"),
            stat_tile(props.max_cell_count.to_string(), "ô đậm nhất"),
        ]
        .spacing(10)
        .into()
    } else {
        sub_card(
            text("Kéo chuột trên biểu đồ ở trên hoặc dùng Auto-fill để lên kế hoạch commit.")
                .size(12)
                .color(colors::TEXT_MUTED),
        )
    };

    let stagger = props.stagger;
    let mut blocks: Vec<Element<'a, Message>> = vec![
        text("Bước 3 — Tô & Auto-fill")
            .size(16)
            .color(colors::TEXT_PRIMARY.scale_alpha(stagger.alpha(0)))
            .into(),
        summary_view,
    ];

    if props.lock_unverified {
        blocks.push(banner(
            "Đang bật 'Chỉ tô ô trống' nhưng chưa có dữ liệu khớp cho tài khoản/năm đang chọn — hãy Fetch ở Bước 1 trước khi xem trước hoặc Auto-fill.",
            colors::WARNING,
        ));
    }

    let mut autofill_btn = button(text("Auto-fill ô trống…").size(12))
        .padding([7, 13])
        .style(glass::secondary_button_style);
    if !(props.busy || props.lock_unverified) {
        autofill_btn = autofill_btn.on_press(props.on_open_autofill);
    }

    let next_btn = button(text("Tới Bước 4: Xem trước & Tạo commit →").size(12))
        .padding([7, 13])
        .style(glass::primary_button_style)
        .on_press((props.on_select_step)(StepId::Commits));

    blocks.push(split_wrap_row(autofill_btn, next_btn, 10.0, 8.0));

    column(
        blocks
            .into_iter()
            .enumerate()
            .map(|(block, content)| stagger.block(block, content)),
    )
    .spacing(10)
    .into()
}

/// Step 3's detail area: every day the draft would commit on, oldest first.
pub fn draft_list<'a, Message: 'a>(entries: Vec<CommitEntryInput>) -> Vec<Element<'a, Message>> {
    if entries.is_empty() {
        return vec![sub_card(
            text("Chưa có ô nháp nào — tô trên biểu đồ hoặc dùng Auto-fill.")
                .size(12)
                .color(colors::TEXT_MUTED),
        )];
    }
    let rows = entries.into_iter().map(|entry| {
        row![
            text(entry.date)
                .font(theme::MONO_FONT)
                .size(12)
                .color(colors::TEXT_PRIMARY)
                .width(Length::Fill),
            text(format!("{} commit", entry.count))
                .font(theme::MONO_FONT)
                .size(12)
                .color(colors::TEXT_MUTED),
        ]
        .spacing(8)
        .into()
    });
    vec![grouped_list(rows)]
}

/// One draft figure: a large mono value over a small muted caption.
fn stat_tile<'a, Message: 'a>(value: String, caption: &'a str) -> Element<'a, Message> {
    container(
        column![
            text(value)
                .font(theme::MONO_FONT)
                .size(18)
                .color(colors::TEXT_PRIMARY),
            text(caption).size(11).color(colors::TEXT_MUTED),
        ]
        .spacing(2),
    )
    .padding(10)
    .width(Length::FillPortion(1))
    .style(|theme| {
        let s = glass::sub_card_style(theme);
        container::Style {
            border: Border {
                radius: 8.0.into(),
                ..s.border
            },
            ..s
        }
    })
    .into()
}
