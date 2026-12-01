use chrono::NaiveDate;
use git_canvas_core::autofill::AutoFillConfig;
use git_canvas_core::calendar::{get_range_for_year, YearOption};
use iced::widget::{
    button, center, checkbox, column, container, mouse_area, opaque, row, space, text, text_input,
    Stack,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Vector};

use crate::theme::{self, colors};
use crate::views::steps::{banner, input_style};

const MODAL_WIDTH_PX: f32 = 460.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoFillModalState {
    pub open: bool,
    pub from_date: String,
    pub to_date: String,
    pub min_commits: String,
    pub max_commits: String,
    pub density_percent: String,
    pub reduce_weekends: bool,
    pub validation_error: Option<String>,
}

impl Default for AutoFillModalState {
    fn default() -> Self {
        Self {
            open: false,
            from_date: String::new(),
            to_date: String::new(),
            min_commits: "1".to_string(),
            max_commits: "5".to_string(),
            density_percent: "65".to_string(),
            reduce_weekends: true,
            validation_error: None,
        }
    }
}

pub fn default_modal_state(year_option: YearOption, today: NaiveDate) -> AutoFillModalState {
    let (range_start, range_end) = get_range_for_year(year_option, today);
    let today_str = today.format("%Y-%m-%d").to_string();
    let clamped_to = if range_end > today_str {
        today_str.clone()
    } else {
        range_end
    };
    let clamped_from = if range_start > clamped_to {
        clamped_to.clone()
    } else {
        range_start
    };

    AutoFillModalState {
        open: true,
        from_date: clamped_from,
        to_date: clamped_to,
        min_commits: "1".to_string(),
        max_commits: "5".to_string(),
        density_percent: "65".to_string(),
        reduce_weekends: true,
        validation_error: None,
    }
}

fn parse_strict_ymd(raw: &str) -> Option<NaiveDate> {
    let trimmed = raw.trim();
    if trimmed.len() != 10 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").ok()
}

pub fn parse_autofill_form(state: &AutoFillModalState) -> Result<AutoFillConfig, String> {
    let from = parse_strict_ymd(&state.from_date)
        .ok_or_else(|| "Ngày bắt đầu phải đúng định dạng YYYY-MM-DD.".to_string())?;
    let to = parse_strict_ymd(&state.to_date)
        .ok_or_else(|| "Ngày kết thúc phải đúng định dạng YYYY-MM-DD.".to_string())?;
    if from > to {
        return Err("Ngày bắt đầu không được lớn hơn ngày kết thúc.".to_string());
    }

    let min_commits = state
        .min_commits
        .trim()
        .parse::<u32>()
        .map_err(|_| "Số commit tối thiểu phải là số nguyên dương.".to_string())?;
    let max_commits = state
        .max_commits
        .trim()
        .parse::<u32>()
        .map_err(|_| "Số commit tối đa phải là số nguyên dương.".to_string())?;
    if min_commits == 0 || max_commits == 0 {
        return Err("Số commit tối thiểu và tối đa phải >= 1.".to_string());
    }
    if min_commits > 50 || max_commits > 50 {
        return Err("Số commit mỗi ngày không được vượt quá 50.".to_string());
    }
    if min_commits > max_commits {
        return Err("Số commit tối thiểu không được lớn hơn tối đa.".to_string());
    }

    let density_percent = state
        .density_percent
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|&d| d <= 100)
        .ok_or_else(|| "Mật độ phải là số nguyên từ 0 đến 100%.".to_string())?;

    Ok(AutoFillConfig {
        from_date: from.format("%Y-%m-%d").to_string(),
        to_date: to.format("%Y-%m-%d").to_string(),
        min_commits,
        max_commits,
        density_percent,
        reduce_weekends: state.reduce_weekends,
    })
}

pub struct AutoFillModalProps<'a, Message> {
    pub state: &'a AutoFillModalState,
    pub busy: bool,
    pub on_close: Message,
    pub on_absorb_click: Message,
    pub on_from_date_change: fn(String) -> Message,
    pub on_to_date_change: fn(String) -> Message,
    pub on_min_commits_change: fn(String) -> Message,
    pub on_max_commits_change: fn(String) -> Message,
    pub on_density_change: fn(String) -> Message,
    pub on_toggle_reduce_weekends: fn(bool) -> Message,
    pub on_apply: Message,
}

fn labeled_input<'a, Message: Clone + 'a>(
    label: &'static str,
    placeholder: &'static str,
    value: &'a str,
    on_input: fn(String) -> Message,
) -> Element<'a, Message> {
    column![
        text(label).size(11).color(colors::TEXT_MUTED),
        text_input(placeholder, value)
            .on_input(on_input)
            .padding([7, 10])
            .size(13)
            .font(theme::MONO_FONT)
            .style(input_style),
    ]
    .spacing(4)
    .width(Length::Fill)
    .into()
}

pub fn autofill_modal_overlay<'a, Message: Clone + 'a>(
    props: AutoFillModalProps<'a, Message>,
) -> Element<'a, Message> {
    let backdrop = mouse_area(
        container(space::Space::new().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba8(0, 0, 0, 0.62))),
                ..container::Style::default()
            }),
    )
    .on_press(props.on_close.clone());

    let header = row![
        column![
            text("Auto-fill ô trống")
                .size(16)
                .color(colors::TEXT_PRIMARY),
            text("Sinh commit nháp ngẫu nhiên có kiểm soát theo khoảng ngày.")
                .size(12)
                .color(colors::TEXT_MUTED),
        ]
        .spacing(2),
        space::horizontal(),
        button(text("Đóng").size(12))
            .padding([5, 10])
            .style(theme::secondary_button_style)
            .on_press(props.on_close.clone()),
    ]
    .align_y(Alignment::Center);

    let date_row = row![
        labeled_input(
            "Từ ngày (YYYY-MM-DD)",
            "2026-01-01",
            &props.state.from_date,
            props.on_from_date_change,
        ),
        labeled_input(
            "Đến ngày (YYYY-MM-DD)",
            "2026-12-31",
            &props.state.to_date,
            props.on_to_date_change,
        ),
    ]
    .spacing(10);

    let range_row = row![
        labeled_input(
            "Tối thiểu / ngày",
            "1",
            &props.state.min_commits,
            props.on_min_commits_change,
        ),
        labeled_input(
            "Tối đa / ngày",
            "5",
            &props.state.max_commits,
            props.on_max_commits_change,
        ),
        labeled_input(
            "Mật độ (%)",
            "65",
            &props.state.density_percent,
            props.on_density_change,
        ),
    ]
    .spacing(10);

    let weekend_toggle = checkbox(props.state.reduce_weekends)
        .label("Giảm tần suất cuối tuần (Thứ 7 / Chủ nhật)")
        .size(16)
        .text_size(12)
        .on_toggle(props.on_toggle_reduce_weekends);

    let mut apply_btn = button(text("Áp dụng Auto-fill").size(13))
        .padding([8, 14])
        .style(theme::primary_button_style);
    if !props.busy {
        apply_btn = apply_btn.on_press(props.on_apply);
    }

    let actions = row![
        space::horizontal(),
        button(text("Đóng").size(13))
            .padding([8, 14])
            .style(theme::secondary_button_style)
            .on_press(props.on_close),
        apply_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut body = column![header, date_row, range_row, weekend_toggle].spacing(12);
    if let Some(err) = props.state.validation_error.as_deref() {
        body = body.push(banner(err, colors::DANGER));
    }
    body = body.push(actions);

    let modal_card = mouse_area(
        container(body)
            .padding(18)
            .width(Length::Fixed(MODAL_WIDTH_PX))
            .style(|_| container::Style {
                background: Some(Background::Color(colors::BG_SURFACE)),
                text_color: Some(colors::TEXT_PRIMARY),
                border: Border {
                    color: colors::BORDER,
                    width: 1.0,
                    radius: 12.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba8(0, 0, 0, 0.65),
                    offset: Vector::new(0.0, 12.0),
                    blur_radius: 28.0,
                },
                ..container::Style::default()
            }),
    )
    .on_press(props.on_absorb_click);

    let overlay = Stack::new()
        .width(Length::Fill)
        .height(Length::Fill)
        .push(backdrop)
        .push(center(modal_card).width(Length::Fill).height(Length::Fill));

    // No mouse button or wheel event may reach the workspace underneath.
    opaque(overlay)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::guide_zone::overlay_harness;
    use iced::{Element, Point, Size};

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Under,
        Close,
        Absorb,
        Input,
        Toggle,
        Apply,
    }

    const SIZE: Size = Size::new(1000.0, 800.0);

    /// The open modal over a layer that reports every press as `Under`.
    fn open_modal(state: &AutoFillModalState) -> Element<'_, TestMsg> {
        let under = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(TestMsg::Under)
            .on_right_press(TestMsg::Under)
            .on_middle_press(TestMsg::Under);
        Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(under)
            .push(autofill_modal_overlay(AutoFillModalProps {
                state,
                busy: false,
                on_close: TestMsg::Close,
                on_absorb_click: TestMsg::Absorb,
                on_from_date_change: |_| TestMsg::Input,
                on_to_date_change: |_| TestMsg::Input,
                on_min_commits_change: |_| TestMsg::Input,
                on_max_commits_change: |_| TestMsg::Input,
                on_density_change: |_| TestMsg::Input,
                on_toggle_reduce_weekends: |_| TestMsg::Toggle,
                on_apply: TestMsg::Apply,
            }))
            .into()
    }

    fn test_state() -> AutoFillModalState {
        default_modal_state(YearOption::Specific(2026), d(2026, 6, 15))
    }

    /// Backdrop corner and the blank padding at the left edge of the card.
    fn backdrop_and_card() -> [Point; 2] {
        [
            Point::new(20.0, 20.0),
            Point::new((SIZE.width - MODAL_WIDTH_PX) / 2.0 + 6.0, 400.0),
        ]
    }

    #[test]
    fn autofill_overlay_swallows_every_mouse_button() {
        let state = test_state();
        for button in overlay_harness::BUTTONS {
            for at in backdrop_and_card() {
                let messages = overlay_harness::press(open_modal(&state), SIZE, at, button);
                assert!(
                    !messages.contains(&TestMsg::Under),
                    "{button:?} at {at:?} reached the layer below: {messages:?}"
                );
            }
        }
    }

    #[test]
    fn autofill_backdrop_closes_and_card_absorbs_clicks() {
        let state = test_state();
        let [backdrop, card] = backdrop_and_card();
        let on_backdrop = overlay_harness::click_each(open_modal(&state), SIZE, [backdrop]);
        assert_eq!(on_backdrop, vec![TestMsg::Close]);
        let on_card = overlay_harness::click_each(open_modal(&state), SIZE, [card]);
        assert_eq!(on_card, vec![TestMsg::Absorb]);
    }

    #[test]
    fn autofill_card_buttons_still_work() {
        let state = test_state();
        let card = overlay_harness::grid(280..720, 150..650);
        let messages = overlay_harness::click_each(open_modal(&state), SIZE, card);
        assert!(messages.contains(&TestMsg::Apply), "got {messages:?}");
        assert!(!messages.contains(&TestMsg::Under), "got {messages:?}");
    }

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).expect("valid date")
    }

    #[test]
    fn default_modal_state_clamps_to_date_to_today_and_uses_valid_defaults() {
        let state = default_modal_state(YearOption::Specific(2026), d(2026, 6, 15));
        assert!(state.open);
        assert_eq!(state.from_date, "2026-01-01");
        assert_eq!(state.to_date, "2026-06-15");
        assert_eq!(state.min_commits, "1");
        assert_eq!(state.max_commits, "5");
        assert_eq!(state.density_percent, "65");
        assert!(state.reduce_weekends);
        assert!(state.validation_error.is_none());

        let parsed = parse_autofill_form(&state).expect("default state must parse cleanly");
        assert_eq!(parsed.from_date, "2026-01-01");
        assert_eq!(parsed.to_date, "2026-06-15");
        assert_eq!(parsed.min_commits, 1);
        assert_eq!(parsed.max_commits, 5);
        assert_eq!(parsed.density_percent, 65);
        assert!(parsed.reduce_weekends);
    }

    #[test]
    fn parse_autofill_form_rejects_invalid_dates_reversed_ranges_and_bad_density() {
        let valid = default_modal_state(YearOption::Specific(2025), d(2026, 6, 15));
        assert!(parse_autofill_form(&valid).is_ok());

        for bad_date in ["2025-13-01", "2025-1-1", "2025/01/01", "2025-02-29", ""] {
            let mut s = valid.clone();
            s.from_date = bad_date.to_string();
            assert!(
                parse_autofill_form(&s).is_err(),
                "expected invalid from_date '{bad_date}' to fail"
            );

            let mut s2 = valid.clone();
            s2.to_date = bad_date.to_string();
            assert!(
                parse_autofill_form(&s2).is_err(),
                "expected invalid to_date '{bad_date}' to fail"
            );
        }

        let mut reversed_dates = valid.clone();
        reversed_dates.from_date = "2025-08-01".to_string();
        reversed_dates.to_date = "2025-07-01".to_string();
        assert!(parse_autofill_form(&reversed_dates).is_err());

        let mut reversed_commits = valid.clone();
        reversed_commits.min_commits = "6".to_string();
        reversed_commits.max_commits = "3".to_string();
        assert!(parse_autofill_form(&reversed_commits).is_err());

        let mut zero_min = valid.clone();
        zero_min.min_commits = "0".to_string();
        assert!(parse_autofill_form(&zero_min).is_err());

        for bad_density in ["", "-1", "101", "abc", "50.5"] {
            let mut s = valid.clone();
            s.density_percent = bad_density.to_string();
            assert!(
                parse_autofill_form(&s).is_err(),
                "expected invalid density '{bad_density}' to fail"
            );
        }
    }
}
