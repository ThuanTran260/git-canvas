//! Badge rule of the workflow steps, shared by the sidebar rows and the rail tooltips.

use git_canvas_core::workflow::{NodeVisual, WorkflowStep};
use iced::Color;

use crate::theme::{role, tokens};

pub fn step_badge_display(
    step: &WorkflowStep,
    visual: NodeVisual,
    is_warning: bool,
) -> Option<(String, Color, Color, Color)> {
    if is_warning && !matches!(visual, NodeVisual::Running | NodeVisual::Failed) {
        return Some((
            "Cảnh báo".to_string(),
            role::WARNING.scale_alpha(0.15),
            role::WARNING.scale_alpha(tokens::PILL_BORDER_ALPHA),
            role::WARNING,
        ));
    }
    let badge = step.badge.as_ref()?;
    let (bg, border, text) = match visual {
        NodeVisual::Failed => (
            role::DANGER.scale_alpha(0.15),
            role::DANGER.scale_alpha(tokens::PILL_BORDER_ALPHA),
            role::DANGER,
        ),
        NodeVisual::Done => (
            role::HEAT[2].scale_alpha(0.15),
            role::SUCCESS.scale_alpha(tokens::PILL_BORDER_ALPHA),
            role::SUCCESS,
        ),
        NodeVisual::Current | NodeVisual::Running => (
            role::PRIMARY.scale_alpha(0.15),
            role::PRIMARY.scale_alpha(tokens::PILL_BORDER_ALPHA),
            role::PRIMARY,
        ),
        NodeVisual::Upcoming => (role::BACKDROP_BASE, role::BORDER_SOLID, role::SECONDARY_LABEL),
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
        assert_eq!(text_color, role::WARNING);

        let (normal_label, _, _, _) =
            step_badge_display(&step, NodeVisual::Current, false).expect("normal badge");
        assert_eq!(normal_label, "Preview");

        // Running/Failed still supersede the warning badge.
        let (failed_label, _, _, failed_color) =
            step_badge_display(&step, NodeVisual::Failed, true).expect("failed badge");
        assert_eq!(failed_label, "Preview");
        assert_eq!(failed_color, role::DANGER);
    }
}
