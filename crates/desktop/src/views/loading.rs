//! Loading visuals: the boot sync widgets, the heatmap input blocker,
//! the stage activity strip, the preview skeleton, and the top shimmer bar,
//! all sharing one canvas spinner arc.

use std::f32::consts::{FRAC_PI_2, TAU};

use iced::widget::{
    button, canvas, center, column, container, mouse_area, opaque, row, space, text, Stack,
};
use iced::{
    mouse, Alignment, Background, Border, Color, Element, Length, Padding, Point, Radians,
    Rectangle, Renderer, Size, Theme,
};

use crate::anim;
use crate::glass;
use crate::icons::{self, IconKind};
use crate::theme::{self, radii, role, type_scale};
use crate::views::split_wrap_row;

const SKELETON_WIDTHS: [u16; 4] = [92, 78, 85, 64];
const BOOT_HEATMAP_COLS: usize = 53;
const BOOT_HEATMAP_ROWS: usize = 7;
const BOOT_HEATMAP_CELL_PX: f32 = 13.0;
const BOOT_HEATMAP_GAP_PX: f32 = 3.0;
const BOOT_HEATMAP_LABEL_W: f32 = 28.0;
const BOOT_HEATMAP_MONTH_H: f32 = 18.0;
const BOOT_MONTHS: [(&str, usize); 12] = [
    ("Jan", 0),
    ("Feb", 4),
    ("Mar", 8),
    ("Apr", 13),
    ("May", 17),
    ("Jun", 22),
    ("Jul", 26),
    ("Aug", 30),
    ("Sep", 35),
    ("Oct", 39),
    ("Nov", 44),
    ("Dec", 48),
];

/// State of one row in the Step 1 startup sync checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootStepState {
    Done,
    Active,
    Pending,
}

/// One row of the Step 1 startup sync checklist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootSyncStep {
    pub title: String,
    pub status_text: String,
    pub state: BootStepState,
}

/// Computes the 3 live status rows and overall progress percentage (`0` / `33` / `68` / `100`)
/// for Boot & Initial Sync (Step 1).
pub fn boot_sync_steps(
    config_loading: bool,
    account_loading: bool,
    sync_loading: bool,
    account_login: Option<&str>,
    year_label: &str,
    repo_label: &str,
) -> ([BootSyncStep; 3], u8) {
    let login_trimmed = account_login.map(str::trim).filter(|s| !s.is_empty());
    let step1_title = match login_trimmed {
        Some(login) => format!("1. Xác thực phiên GitHub (@{login})"),
        None => "1. Xác thực phiên GitHub".to_string(),
    };
    let step1 = if account_loading {
        BootSyncStep {
            title: step1_title,
            status_text: "Đang xác thực…".to_string(),
            state: BootStepState::Active,
        }
    } else {
        BootSyncStep {
            title: step1_title,
            status_text: if login_trimmed.is_some() {
                "Hoàn tất".to_string()
            } else {
                "Chế độ Public".to_string()
            },
            state: BootStepState::Done,
        }
    };

    let step2_title = format!("2. Tải biểu đồ đóng góp {year_label}");
    let step2 = if sync_loading {
        BootSyncStep {
            title: step2_title,
            status_text: "Đang đồng bộ…".to_string(),
            state: BootStepState::Active,
        }
    } else if account_loading {
        BootSyncStep {
            title: step2_title,
            status_text: "Đang chờ".to_string(),
            state: BootStepState::Pending,
        }
    } else {
        BootSyncStep {
            title: step2_title,
            status_text: "Hoàn tất".to_string(),
            state: BootStepState::Done,
        }
    };

    let repo_trimmed = repo_label.trim();
    let step3_title = if repo_trimmed.is_empty() {
        "3. Kiểm tra repo cục bộ".to_string()
    } else {
        format!("3. Kiểm tra repo cục bộ ({repo_trimmed})")
    };
    let step3 = if config_loading {
        BootSyncStep {
            title: step3_title,
            status_text: "Đang kiểm tra…".to_string(),
            state: BootStepState::Active,
        }
    } else if account_loading || sync_loading {
        BootSyncStep {
            title: step3_title,
            status_text: "Đang chờ".to_string(),
            state: BootStepState::Pending,
        }
    } else {
        BootSyncStep {
            title: step3_title,
            status_text: "Hoàn tất".to_string(),
            state: BootStepState::Done,
        }
    };

    let progress_pct = if !config_loading && !account_loading && !sync_loading {
        100
    } else if !account_loading && sync_loading {
        68
    } else if !config_loading || !account_loading {
        33
    } else {
        0
    };

    ([step1, step2, step3], progress_pct)
}

#[cfg(test)]
const BOOT_SPINNER_PX: f32 = 84.0;
#[cfg(test)]
const BOOT_BRAND_PX: f32 = 52.0;
#[cfg(test)]
const PHASE_ICON_PX: f32 = 14.0;

/// Legacy test-only phase state.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseState {
    Done,
    Active,
    Pending,
}

/// Legacy test-only boot phase row.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootPhase {
    pub label: String,
    pub state: PhaseState,
}

/// Legacy test-only startup phase mapping.
#[cfg(test)]
pub fn boot_phases(
    config_loading: bool,
    account_loading: bool,
    sync_loading: bool,
    year_label: &str,
) -> [BootPhase; 3] {
    let done_unless = |loading: bool| {
        if loading {
            PhaseState::Active
        } else {
            PhaseState::Done
        }
    };
    let graph_state = if sync_loading {
        PhaseState::Active
    } else if config_loading || account_loading {
        PhaseState::Pending
    } else {
        PhaseState::Done
    };
    [
        BootPhase {
            label: "Đọc cấu hình repository".to_string(),
            state: done_unless(config_loading),
        },
        BootPhase {
            label: "Kiểm tra tài khoản GitHub".to_string(),
            state: done_unless(account_loading),
        },
        BootPhase {
            label: format!("Tải biểu đồ contribution {year_label}"),
            state: graph_state,
        },
    ]
}

/// A rotating arc over a faint track ring, driven by `AnimState::spinner_phase`.
struct SpinnerArc {
    phase: f32,
    reduced_motion: bool,
    stroke_width: f32,
    color: Color,
}

impl<Message> canvas::Program<Message> for SpinnerArc {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let radius = (bounds.width.min(bounds.height) - self.stroke_width) / 2.0;
        if radius <= 0.0 {
            return vec![frame.into_geometry()];
        }

        let track = canvas::Path::circle(center, radius);
        frame.stroke(
            &track,
            canvas::Stroke::default()
                .with_color(self.color.scale_alpha(0.18))
                .with_width(self.stroke_width),
        );

        let turn = self.phase.rem_euclid(1.0) * TAU;
        // Reduced Motion keeps a fixed arc; otherwise the arc breathes once per turn.
        let sweep = if self.reduced_motion {
            0.30 * TAU
        } else {
            (0.45 + 0.25 * turn.sin()) * TAU
        };
        let start = turn - FRAC_PI_2;
        let arc = canvas::Path::new(|p| {
            p.arc(canvas::path::Arc {
                center,
                radius,
                start_angle: Radians(start),
                end_angle: Radians(start + sweep),
            });
        });
        frame.stroke(
            &arc,
            canvas::Stroke::default()
                .with_color(self.color)
                .with_width(self.stroke_width)
                .with_line_cap(canvas::LineCap::Round),
        );

        vec![frame.into_geometry()]
    }
}

/// A `size`×`size` spinner arc. Frozen shared signature used by `sidebar.rs` and others.
pub fn spinner_canvas<'a, Message: 'a>(
    phase: f32,
    reduced_motion: bool,
    size: f32,
    stroke_width: f32,
    color: Color,
) -> Element<'a, Message> {
    canvas(SpinnerArc {
        phase,
        reduced_motion,
        stroke_width,
        color,
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .into()
}

#[cfg(test)]
fn phase_row<'a, Message: 'a>(
    phase: BootPhase,
    spinner_phase: f32,
    reduced_motion: bool,
    alpha: f32,
) -> Element<'a, Message> {
    let fade = |c: Color| c.scale_alpha(alpha);
    let (indicator, label_color): (Element<'a, Message>, Color) = match phase.state {
        PhaseState::Done => (
            icons::icon(
                IconKind::Check,
                PHASE_ICON_PX,
                role::SUCCESS.scale_alpha(alpha),
            ),
            role::SECONDARY_LABEL,
        ),
        PhaseState::Active => (
            spinner_canvas(
                spinner_phase,
                reduced_motion,
                PHASE_ICON_PX,
                1.8,
                fade(role::PRIMARY),
            ),
            role::LABEL,
        ),
        PhaseState::Pending => (
            container(space::Space::new())
                .width(PHASE_ICON_PX)
                .height(PHASE_ICON_PX)
                .style(move |_| container::Style {
                    border: Border {
                        color: role::BORDER_SOLID.scale_alpha(alpha),
                        width: 1.5,
                        radius: (PHASE_ICON_PX / 2.0).into(),
                    },
                    ..container::Style::default()
                })
                .into(),
            role::SECONDARY_LABEL,
        ),
    };
    row![indicator, text(phase.label).size(12).color(fade(label_color))]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
}

#[cfg(test)]
pub fn boot_splash_overlay<'a, Message: Clone + 'a>(
    alpha: f32,
    spinner_phase: f32,
    reduced_motion: bool,
    phases: [BootPhase; 3],
) -> Element<'a, Message> {
    let fade = |c: Color| c.scale_alpha(alpha);

    let mark = Stack::new()
        .width(Length::Fixed(BOOT_SPINNER_PX))
        .height(Length::Fixed(BOOT_SPINNER_PX))
        .push(spinner_canvas(
            spinner_phase,
            reduced_motion,
            BOOT_SPINNER_PX,
            2.6,
            fade(role::PRIMARY),
        ))
        .push(center(icons::brand_icon(BOOT_BRAND_PX)));

    let rows = phases.into_iter().fold(column![].spacing(8), |rows, phase| {
        rows.push(phase_row(phase, spinner_phase, reduced_motion, alpha))
    });

    let content = column![
        mark,
        column![
            text("Contribution Filler")
                .size(18)
                .color(fade(role::LABEL)),
            text("Đang chuẩn bị không gian làm việc…")
                .size(12)
                .color(fade(role::SECONDARY_LABEL)),
        ]
        .spacing(4)
        .align_x(Alignment::Center),
        rows,
        text(format!("v{}", env!("CARGO_PKG_VERSION")))
            .size(11)
            .color(fade(role::SECONDARY_LABEL)),
    ]
    .spacing(18)
    .align_x(Alignment::Center);

    let backdrop = container(center(content))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(role::BACKDROP_BASE.scale_alpha(alpha))),
            ..container::Style::default()
        });

    opaque(backdrop)
}

struct BootHeatmapSkeletonProgram;

impl<Message> canvas::Program<Message> for BootHeatmapSkeletonProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let cols = BOOT_HEATMAP_COLS as f32;
        let rows = BOOT_HEATMAP_ROWS as f32;
        let origin_x = BOOT_HEATMAP_LABEL_W.round();
        let origin_y = BOOT_HEATMAP_MONTH_H.round();
        let avail_w = (bounds.width - origin_x - 2.0).max(cols);
        let avail_h = (bounds.height - origin_y - 2.0).max(rows);
        let max_cell_w = ((avail_w - (cols - 1.0) * BOOT_HEATMAP_GAP_PX) / cols).max(2.0);
        let max_cell_h = ((avail_h - (rows - 1.0) * BOOT_HEATMAP_GAP_PX) / rows).max(2.0);
        let cell_px = max_cell_w
            .min(max_cell_h)
            .floor()
            .clamp(4.0, BOOT_HEATMAP_CELL_PX);
        let step = cell_px + BOOT_HEATMAP_GAP_PX;

        for (month, col) in BOOT_MONTHS {
            frame.fill_text(canvas::Text {
                content: month.to_string(),
                position: Point::new(origin_x + col as f32 * step, 2.0),
                color: role::SECONDARY_LABEL.scale_alpha(0.75),
                size: type_scale::CAPTION2.size.into(),
                font: type_scale::CAPTION2.font,
                ..Default::default()
            });
        }

        for (label, row_idx) in [("Mon", 1usize), ("Wed", 3), ("Fri", 5)] {
            frame.fill_text(canvas::Text {
                content: label.to_string(),
                position: Point::new(0.0, origin_y + row_idx as f32 * step + cell_px * 0.5),
                color: role::SECONDARY_LABEL.scale_alpha(0.75),
                size: type_scale::CAPTION2.size.into(),
                font: type_scale::CAPTION2.font,
                align_y: iced::alignment::Vertical::Center,
                ..Default::default()
            });
        }

        let cell_size = Size::new(cell_px, cell_px);
        for c in 0..BOOT_HEATMAP_COLS {
            for r in 0..BOOT_HEATMAP_ROWS {
                let x = origin_x + c as f32 * step;
                let y = origin_y + r as f32 * step;
                let rect = Rectangle::new(Point::new(x, y), cell_size);
                let fill_path = canvas::Path::rounded_rectangle(
                    rect.position(),
                    rect.size(),
                    radii::CELL.into(),
                );
                frame.fill(&fill_path, role::BACKDROP_BASE.scale_alpha(0.75));
                let (stroke_pos, stroke_size, stroke_radius) =
                    theme::inset_rect_for_stroke(rect, radii::CELL, 1.0);
                let stroke_path = canvas::Path::rounded_rectangle(
                    stroke_pos,
                    stroke_size,
                    stroke_radius.into(),
                );
                frame.stroke(
                    &stroke_path,
                    canvas::Stroke::default()
                        .with_color(role::BORDER_SOLID.scale_alpha(0.35))
                        .with_width(1.0),
                );
            }
        }

        vec![frame.into_geometry()]
    }
}

/// Dim 53×7 skeleton heatmap grid with month/weekday labels and centered spinner pill
/// shown during Boot & Initial Sync (Step 1).
pub fn boot_heatmap_overlay<'a, Message: Clone + 'a>(
    spinner_phase: f32,
    reduced_motion: bool,
    message: String,
) -> Element<'a, Message> {
    let grid = canvas(BootHeatmapSkeletonProgram)
        .width(Length::Fill)
        .height(Length::Fixed(168.0));

    let pill = container(
        row![
            spinner_canvas(spinner_phase, reduced_motion, 14.0, 2.0, role::PRIMARY),
            text(message)
                .font(theme::UI_FONT_MEDIUM)
                .size(12)
                .color(role::LABEL),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([8, 16])
    .style(glass::boot_pill_style);

    let layered = Stack::new()
        .width(Length::Fill)
        .height(Length::Fixed(168.0))
        .push(container(grid).padding([6, 12]))
        .push(center(pill).width(Length::Fill).height(Length::Fill));

    opaque(layered)
}

/// Vertical column of `72x26px` rounded skeleton buttons for the Boot year selector.
pub fn boot_year_skeletons<'a, Message: 'a>(count: usize) -> Element<'a, Message> {
    let mut col = column![space::Space::new().height(18.0)]
        .spacing(5)
        .width(Length::Fixed(72.0));
    for _ in 0..count {
        col = col.push(
            container(space::Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(26.0))
                .style(glass::sub_card_style),
        );
    }
    col.into()
}

/// Boot Step 1 placeholder toolbar: `"Cọ:"` + skeleton bar + waiting label + disabled sync button.
pub fn boot_toolbar_skeleton<'a, Message: 'a>(
    spinner_phase: f32,
    reduced_motion: bool,
) -> Element<'a, Message> {
    let swatch_skeleton = container(space::Space::new())
        .width(Length::Fixed(132.0))
        .height(Length::Fixed(26.0))
        .style(glass::sub_card_style);

    let divider = container(space::Space::new().width(1).height(20))
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(20.0))
        .style(glass::hairline_style);

    let sync_btn = container(
        row![
            spinner_canvas(spinner_phase, reduced_motion, 13.0, 1.8, role::PRIMARY),
            text("Đang đồng bộ…")
                .font(theme::UI_FONT_SEMIBOLD)
                .size(12)
                .color(role::SECONDARY_LABEL)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([0, 14])
    .width(Length::Shrink)
    .height(Length::Fixed(32.0))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(glass::elevated_panel_style);

    let left_group = row![
        text("Cọ:").size(12).color(role::SECONDARY_LABEL),
        swatch_skeleton,
        text("Đang chờ dữ liệu biểu đồ…")
            .size(12)
            .color(role::SECONDARY_LABEL),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let right_group = row![divider, sync_btn]
        .spacing(10)
        .align_y(Alignment::Center);

    let row_content = split_wrap_row(left_group, right_group, 10.0, 8.0);

    container(
        column![
            container(space::Space::new().width(Length::Fill).height(1))
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(glass::hairline_style),
            container(row_content)
                .padding(Padding {
                    top: 9.5,
                    right: 16.0,
                    bottom: 9.5,
                    left: 16.0,
                })
                .width(Length::Fill)
                .align_y(Alignment::Center),
        ]
        .spacing(0)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .into()
}

/// Step 1 startup checklist card with progress pill, retry button, 3px blue progress bar,
/// and 3-row live status list.
pub fn boot_sync_checklist_card<'a, Message: Clone + 'a>(
    progress_pct: u8,
    steps: [BootSyncStep; 3],
    spinner_phase: f32,
    reduced_motion: bool,
    can_retry: bool,
    on_retry: Message,
) -> Element<'a, Message> {
    let clamped_pct = progress_pct.min(100);
    let progress_pill = container(
        text(format!("Tiến độ: {clamped_pct}%"))
            .font(theme::UI_FONT_MEDIUM)
            .size(11)
            .color(glass::accent_text()),
    )
    .padding([2, 8])
    .style(glass::pill_style(role::PRIMARY));

    let mut retry_btn = button(
        row![
            icons::icon(IconKind::Refresh, 13.0, role::SECONDARY_LABEL),
            text("Thử lại kết nối")
                .font(theme::UI_FONT_MEDIUM)
                .size(11),
        ]
        .spacing(6)
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(28.0))
    .padding([0, 12])
    .style(glass::secondary_button_style);
    if can_retry {
        retry_btn = retry_btn.on_press(on_retry);
    }

    let header = split_wrap_row(
        row![
            text("Bước 1 — Đồng bộ dữ liệu khởi động")
                .font(theme::UI_FONT_SEMIBOLD)
                .size(15)
                .color(role::LABEL),
            progress_pill,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6),
        retry_btn,
        10.0,
        8.0,
    );

    let progress_bar: Element<'a, Message> = {
        let filled = u16::from(clamped_pct);
        let remaining = u16::from(100 - clamped_pct);
        let mut bar_row = row![].width(Length::Fill).height(Length::Fixed(3.0));
        if filled > 0 {
            bar_row = bar_row.push(
                container(space::Space::new())
                    .width(Length::FillPortion(filled))
                    .height(Length::Fill)
                    .style(|_| container::Style {
                        background: Some(Background::Color(role::PRIMARY)),
                        border: Border {
                            radius: radii::PILL.into(),
                            ..Border::default()
                        },
                        ..container::Style::default()
                    }),
            );
        }
        if remaining > 0 {
            bar_row = bar_row.push(space::Space::new().width(Length::FillPortion(remaining)));
        }
        container(bar_row)
            .width(Length::Fill)
            .height(Length::Fixed(3.0))
            .style(|_| container::Style {
                background: Some(Background::Color(role::CONTROL_SOLID)),
                border: Border {
                    radius: radii::PILL.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            })
            .into()
    };

    let mut rows = column![].spacing(8).width(Length::Fill);
    for step in steps {
        let (icon_el, title_color, title_font, status_color): (
            Element<'a, Message>,
            Color,
            iced::Font,
            Color,
        ) = match step.state {
            BootStepState::Done => (
                icons::icon(IconKind::Check, 14.0, role::SUCCESS),
                role::LABEL,
                theme::UI_FONT,
                role::SUCCESS,
            ),
            BootStepState::Active => (
                spinner_canvas(
                    spinner_phase,
                    reduced_motion,
                    14.0,
                    1.8,
                    role::PRIMARY,
                ),
                role::LABEL,
                theme::UI_FONT_MEDIUM,
                glass::accent_text(),
            ),
            BootStepState::Pending => (
                icons::icon(IconKind::Schedule, 14.0, role::SECONDARY_LABEL),
                role::SECONDARY_LABEL,
                theme::UI_FONT,
                role::SECONDARY_LABEL,
            ),
        };

        let row_card = container(
            row![
                icon_el,
                text(step.title)
                    .font(title_font)
                    .size(12)
                    .color(title_color)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
                text(step.status_text)
                    .font(theme::UI_FONT_MEDIUM)
                    .size(11)
                    .color(status_color),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(glass::elevated_panel_style);

        rows = rows.push(row_card);
    }

    let checklist_box = container(rows)
        .padding(12)
        .width(Length::Fill)
        .style(glass::sub_card_style);

    column![header, progress_bar, checklist_box]
        .spacing(10)
        .width(Length::Fill)
        .into()
}

/// Invisible layer over the heatmap while a fetch is in flight, so stale cells are not
/// painted. The canvas draws the loading veil itself.
pub fn heatmap_input_blocker<'a, Message: Clone + 'a>() -> Element<'a, Message> {
    opaque(
        mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .interaction(mouse::Interaction::Progress),
    )
}

/// Slim status strip shown at the top of the stage card while an activity runs.
pub fn activity_status_strip<'a, Message: Clone + 'a>(
    label: &'a str,
    spinner_phase: f32,
    reduced_motion: bool,
) -> Element<'a, Message> {
    container(
        row![
            spinner_canvas(spinner_phase, reduced_motion, 14.0, 1.8, role::PRIMARY),
            text(label)
                .size(12)
                .color(role::LABEL)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .width(Length::Fill)
    .style(|theme| {
        let s = glass::banner_style(role::PRIMARY)(theme);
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

/// Four grey placeholder bars shown while a preview is generating.
pub fn preview_skeleton<'a, Message: 'a>() -> Element<'a, Message> {
    let bar = |percent: u16| {
        row![
            container(space::Space::new())
                .width(Length::FillPortion(percent))
                .height(Length::Fixed(10.0))
                .style(|_| container::Style {
                    background: Some(Background::Color(role::CONTROL_SOLID)),
                    border: Border {
                        radius: 4.0.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
            space::Space::new().width(Length::FillPortion(100 - percent)),
        ]
    };
    SKELETON_WIDTHS
        .into_iter()
        .fold(column![].spacing(8).width(Length::Fill), |bars, percent| {
            bars.push(bar(percent))
        })
        .into()
}

struct TopShimmerProgram {
    phase: f32,
    reduced_motion: bool,
    accent: Color,
}

impl<Message> canvas::Program<Message> for TopShimmerProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let track = canvas::Path::rectangle(Point::ORIGIN, bounds.size());
        frame.fill(&track, role::CONTROL_SOLID);

        if self.reduced_motion {
            let static_bar = canvas::Path::rectangle(Point::ORIGIN, bounds.size());
            frame.fill(&static_bar, self.accent.scale_alpha(0.55));
        } else if bounds.width > 0.0 && bounds.height > 0.0 {
            let eased = anim::ease_in_out_sine(self.phase.rem_euclid(1.0));
            let pill_w = (bounds.width * 0.42).max(24.0).min(bounds.width);
            let travel = bounds.width + pill_w;
            let x = -pill_w + travel * eased;
            let clip_rect = Rectangle::new(Point::ORIGIN, bounds.size());

            frame.with_clip(clip_rect, |clipped| {
                let aura_pad = 8.0;
                let aura = canvas::Path::rounded_rectangle(
                    Point::new(x - aura_pad, 0.0),
                    Size::new(pill_w + aura_pad * 2.0, bounds.height),
                    1.5.into(),
                );
                clipped.fill(&aura, self.accent.scale_alpha(0.30));

                let pill = canvas::Path::rounded_rectangle(
                    Point::new(x, 0.0),
                    Size::new(pill_w, bounds.height),
                    1.5.into(),
                );
                clipped.fill(&pill, self.accent);
            });
        }

        vec![frame.into_geometry()]
    }
}

/// 3px indeterminate progress bar pinned to the top edge of the active stage card.
pub fn top_shimmer_bar<'a, Message: 'a>(
    phase: f32,
    reduced_motion: bool,
    accent: Color,
) -> Element<'a, Message> {
    canvas(TopShimmerProgram {
        phase,
        reduced_motion,
        accent,
    })
    .width(Length::Fill)
    .height(Length::Fixed(3.0))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::guide_zone::overlay_harness;
    use iced::widget::{mouse_area, space, Stack};
    use iced::{mouse, Element, Length, Point, Size};
    use iced_runtime::core::widget::Tree;
    use iced_runtime::core::Layout;

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Under,
        Retry,
    }

    const SIZE: Size = Size::new(1000.0, 800.0);

    /// `overlay` stacked over a layer that reports every press as `Under`.
    fn over_under(overlay: Element<'_, TestMsg>) -> Element<'_, TestMsg> {
        let under = mouse_area(space::Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(TestMsg::Under)
            .on_right_press(TestMsg::Under)
            .on_middle_press(TestMsg::Under);
        Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(under)
            .push(overlay)
            .into()
    }

    /// A corner, the centre and a point near the bottom edge.
    fn probe_points() -> [Point; 3] {
        [
            Point::new(12.0, 12.0),
            Point::new(SIZE.width / 2.0, SIZE.height / 2.0),
            Point::new(SIZE.width - 30.0, SIZE.height - 20.0),
        ]
    }

    #[test]
    fn boot_phases_follow_startup_flags() {
        use PhaseState::{Active, Done, Pending};
        let states = |flags: (bool, bool, bool)| {
            boot_phases(flags.0, flags.1, flags.2, "2025").map(|phase| phase.state)
        };
        assert_eq!(states((true, true, false)), [Active, Active, Pending]);
        assert_eq!(states((false, true, false)), [Done, Active, Pending]);
        assert_eq!(states((false, false, true)), [Done, Done, Active]);
        assert_eq!(states((false, false, false)), [Done, Done, Done]);

        let phases = boot_phases(false, false, false, "2025");
        assert_eq!(phases[0].label, "Đọc cấu hình repository");
        assert_eq!(phases[1].label, "Kiểm tra tài khoản GitHub");
        assert_eq!(phases[2].label, "Tải biểu đồ contribution 2025");
    }

    #[test]
    fn boot_sync_steps_compute_progress_and_states() {
        use BootStepState::{Active, Done, Pending};

        let (steps0, pct0) = boot_sync_steps(true, true, false, None, "2026", "octo/repo");
        assert_eq!(pct0, 0);
        assert_eq!(steps0.each_ref().map(|s| s.state), [Active, Pending, Active]);

        let (steps1, pct1) =
            boot_sync_steps(false, true, false, None, "2026", "octo/repo");
        assert_eq!(pct1, 33);
        assert_eq!(steps1.each_ref().map(|s| s.state), [Active, Pending, Pending]);

        let (steps2, pct2) =
            boot_sync_steps(false, false, true, Some("ThuanTran260"), "2021-2026", "ThuanTran260/Dump-repo");
        assert_eq!(pct2, 68);
        assert_eq!(steps2.each_ref().map(|s| s.state), [Done, Active, Pending]);
        assert!(steps2[0].title.contains("@ThuanTran260"));
        assert!(steps2[1].title.contains("2021-2026"));
        assert!(steps2[2].title.contains("ThuanTran260/Dump-repo"));

        let (steps3, pct3) =
            boot_sync_steps(false, false, false, Some("ThuanTran260"), "2026", "octo/repo");
        assert_eq!(pct3, 100);
        assert_eq!(steps3.each_ref().map(|s| s.state), [Done, Done, Done]);
    }

    #[test]
    fn boot_splash_swallows_clicks_underneath() {
        for button in overlay_harness::BUTTONS {
            for at in probe_points() {
                let phases = boot_phases(true, true, false, "2025");
                let splash = boot_splash_overlay(1.0, 0.25, false, phases);
                let messages = overlay_harness::press(over_under(splash), SIZE, at, button);
                assert!(
                    !messages.contains(&TestMsg::Under),
                    "{button:?} at {at:?} reached the layer below: {messages:?}"
                );
            }
        }
    }

    #[test]
    fn boot_heatmap_overlay_swallows_clicks_underneath() {
        for button in overlay_harness::BUTTONS {
            for at in [
                Point::new(12.0, 12.0),
                Point::new(300.0, 84.0),
                Point::new(800.0, 140.0),
            ] {
                let overlay = boot_heatmap_overlay(
                    0.5,
                    false,
                    "Đang tải 1,683 contributions từ GitHub…".to_string(),
                );
                let messages = overlay_harness::press(
                    over_under(overlay),
                    Size::new(900.0, 168.0),
                    at,
                    button,
                );
                assert!(
                    !messages.contains(&TestMsg::Under),
                    "{button:?} at {at:?} reached the layer below: {messages:?}"
                );
            }
        }
    }

    #[test]
    fn boot_sync_checklist_card_triggers_retry_only_when_enabled() {
        let (steps, pct) = boot_sync_steps(false, false, true, Some("octocat"), "2026", "octo/repo");
        let disabled = boot_sync_checklist_card(pct, steps.clone(), 0.2, false, false, TestMsg::Retry);
        let hits_disabled = overlay_harness::click_each(
            disabled,
            Size::new(1200.0, 300.0),
            overlay_harness::grid(800..1195, 0..50),
        );
        assert!(hits_disabled.is_empty(), "disabled retry clicked: {hits_disabled:?}");

        let enabled = boot_sync_checklist_card(pct, steps, 0.2, false, true, TestMsg::Retry);
        let hits_enabled = overlay_harness::click_each(
            enabled,
            Size::new(1200.0, 300.0),
            overlay_harness::grid(800..1195, 0..50),
        );
        assert!(hits_enabled.contains(&TestMsg::Retry), "got {hits_enabled:?}");
    }

    #[test]
    fn heatmap_input_blocker_swallows_clicks_underneath() {
        for button in overlay_harness::BUTTONS {
            for at in probe_points() {
                let overlay = heatmap_input_blocker();
                let messages = overlay_harness::press(over_under(overlay), SIZE, at, button);
                assert!(
                    !messages.contains(&TestMsg::Under),
                    "{button:?} at {at:?} reached the layer below: {messages:?}"
                );
            }
        }
    }

    #[test]
    fn heatmap_input_blocker_shows_the_progress_cursor() {
        let renderer: iced::Renderer =
            iced_tiny_skia::Renderer::new(theme::UI_FONT, iced::Pixels(16.0));
        let blocker: Element<'_, TestMsg> = heatmap_input_blocker();
        let node = overlay_harness::layout(heatmap_input_blocker::<TestMsg>(), SIZE);
        let tree = Tree::new(blocker.as_widget());
        let viewport = iced::Rectangle::with_size(SIZE);
        for at in probe_points() {
            let interaction = blocker.as_widget().mouse_interaction(
                &tree,
                Layout::new(&node),
                mouse::Cursor::Available(at),
                &viewport,
                &renderer,
            );
            assert_eq!(interaction, mouse::Interaction::Progress, "at {at:?}");
        }
    }

    #[test]
    fn top_shimmer_bar_builds_for_normal_and_reduced_motion() {
        let normal: Element<'_, TestMsg> = top_shimmer_bar(0.35, false, role::PRIMARY);
        let reduced: Element<'_, TestMsg> = top_shimmer_bar(0.35, true, role::SUCCESS);
        let size = Size::new(600.0, 20.0);
        assert!(
            overlay_harness::press(normal, size, Point::new(100.0, 1.5), iced::mouse::Button::Left)
                .is_empty()
        );
        assert!(
            overlay_harness::press(reduced, size, Point::new(100.0, 1.5), iced::mouse::Button::Left)
                .is_empty()
        );
    }
}
