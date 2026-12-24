//! Badge rule of the workflow steps, shared by the sidebar rows and the rail tooltips.

use git_canvas_core::t;
use git_canvas_core::workflow::{NodeVisual, WorkflowStep};

/// The badge text a step shows beside its name, if any. A warning replaces it, except
/// while the step runs or has failed: those states say more.
pub fn step_badge_display(
    step: &WorkflowStep,
    visual: NodeVisual,
    is_warning: bool,
) -> Option<String> {
    if is_warning && !matches!(visual, NodeVisual::Running | NodeVisual::Failed) {
        return Some(t!("Cảnh báo", "Warning").to_string());
    }
    step.badge.clone()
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

        let label = step_badge_display(&step, NodeVisual::Current, true).expect("warning badge");
        assert_eq!(label, "Cảnh báo");

        let normal = step_badge_display(&step, NodeVisual::Current, false).expect("normal badge");
        assert_eq!(normal, "Preview");

        // Running/Failed still supersede the warning badge.
        for visual in [NodeVisual::Failed, NodeVisual::Running] {
            assert_eq!(
                step_badge_display(&step, visual, true).as_deref(),
                Some("Preview"),
                "{visual:?}"
            );
        }

        let bare = WorkflowStep {
            badge: None,
            ..step
        };
        assert_eq!(step_badge_display(&bare, NodeVisual::Current, false), None);
    }
}
