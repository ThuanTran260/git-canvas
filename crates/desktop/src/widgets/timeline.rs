//! Badge rule of the workflow steps, shared by the sidebar rows and the rail tooltips.

use git_canvas_core::workflow::{NodeVisual, WorkflowStep};
use iced::Color;

use crate::theme::{colors, tokens};

pub fn step_badge_display(
    step: &WorkflowStep,
    visual: NodeVisual,
    is_warning: bool,
) -> Option<(String, Color, Color, Color)> {
    if is_warning && !matches!(visual, NodeVisual::Running | NodeVisual::Failed) {
        return Some((
            "Cảnh báo".to_string(),
            colors::WARNING.scale_alpha(0.15),
            colors::WARNING.scale_alpha(tokens::PILL_BORDER_ALPHA),
            colors::WARNING,
        ));
    }
    let badge = step.badge.as_ref()?;
    let (bg, border, text) = match visual {
        NodeVisual::Failed => (
            colors::DANGER.scale_alpha(0.15),
            colors::DANGER.scale_alpha(tokens::PILL_BORDER_ALPHA),
            colors::DANGER,
        ),
        NodeVisual::Done => (
            colors::ACCENT_GREEN_DIM.scale_alpha(0.15),
            colors::ACCENT_GREEN.scale_alpha(tokens::PILL_BORDER_ALPHA),
            colors::ACCENT_GREEN,
        ),
        NodeVisual::Current | NodeVisual::Running => (
            colors::ACCENT_BLUE.scale_alpha(0.15),
            colors::ACCENT_BLUE.scale_alpha(tokens::PILL_BORDER_ALPHA),
            colors::ACCENT_BLUE,
        ),
        NodeVisual::Upcoming => (colors::BG_CANVAS, colors::BORDER, colors::TEXT_MUTED),
    };
    Some((badge.clone(), bg, border, text))
}

#[cfg(test)]
mod tests {
    use git_canvas_core::workflow::StepId;

    use super::*;

    #[test]
    fn warning_step_overrides_badge_to_canh_bao() {
        let step = WorkflowStep {
            id: StepId::Commits,
            title: "Tạo Commits",
            subtitle: "Preview 540 commits".to_string(),
            state: git_canvas_core::workflow::StepState::Current,
            badge: Some("Preview".to_string()),
        };

        let (label, _bg, _border, text_color) =
            step_badge_display(&step, NodeVisual::Current, true).expect("warning badge");
        assert_eq!(label, "Cảnh báo");
        assert_eq!(text_color, colors::WARNING);

        let (normal_label, _, _, _) =
            step_badge_display(&step, NodeVisual::Current, false).expect("normal badge");
        assert_eq!(normal_label, "Preview");

        // Running/Failed still supersede the warning badge.
        let (failed_label, _, _, failed_color) =
            step_badge_display(&step, NodeVisual::Failed, true).expect("failed badge");
        assert_eq!(failed_label, "Preview");
        assert_eq!(failed_color, colors::DANGER);
    }
}
