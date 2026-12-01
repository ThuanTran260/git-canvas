use git_canvas_core::workflow::StepId;
use iced::widget::{button, column, row, space, text};
use iced::{Alignment, Element};

use crate::theme::{self, colors};
use crate::views::steps::{banner, sub_card};

pub struct StepPaintProps<Message> {
    pub planned_commit_total: u32,
    pub planned_day_count: usize,
    pub lock_unverified: bool,
    pub busy: bool,
    pub on_open_autofill: Message,
    pub on_select_step: fn(StepId) -> Message,
}

pub fn step_paint<'a, Message: Clone + 'a>(props: StepPaintProps<Message>) -> Element<'a, Message> {
    let summary_view: Element<'a, Message> = if props.planned_commit_total > 0 {
        sub_card(
            row![
                text(format!(
                    "{} commit trên {} ngày",
                    props.planned_commit_total, props.planned_day_count
                ))
                .size(13)
                .color(colors::TEXT_PRIMARY),
                space::horizontal(),
                text("Sẵn sàng tạo commit nháp")
                    .size(11)
                    .color(colors::ACCENT_GREEN),
            ]
            .align_y(Alignment::Center),
        )
    } else {
        sub_card(
            text("Kéo chuột trên biểu đồ ở trên hoặc dùng Auto-fill để lên kế hoạch commit.")
                .size(12)
                .color(colors::TEXT_MUTED),
        )
    };

    let mut content = column![
        text("Bước 3 — Tô & Auto-fill")
            .size(16)
            .color(colors::TEXT_PRIMARY),
        summary_view,
    ]
    .spacing(10);

    if props.lock_unverified {
        content = content.push(banner(
            "Đang bật 'Chỉ tô ô trống' nhưng chưa có dữ liệu khớp cho tài khoản/năm đang chọn — hãy Fetch ở Bước 1 trước khi xem trước hoặc Auto-fill.",
            colors::WARNING,
        ));
    }

    let mut autofill_btn = button(text("Auto-fill ô trống…").size(12))
        .padding([7, 13])
        .style(theme::secondary_button_style);
    if !(props.busy || props.lock_unverified) {
        autofill_btn = autofill_btn.on_press(props.on_open_autofill);
    }

    let next_btn = button(text("Tới Bước 4: Xem trước & Tạo commit →").size(12))
        .padding([7, 13])
        .style(theme::primary_button_style)
        .on_press((props.on_select_step)(StepId::Commits));

    content = content.push(
        row![autofill_btn, space::horizontal(), next_btn]
            .spacing(10)
            .align_y(Alignment::Center),
    );

    content.into()
}
