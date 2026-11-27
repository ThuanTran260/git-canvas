import { WorkflowStep, WorkflowStepId } from '../types/contribution';
import { CheckIcon, HelpIcon } from './Icons';

export interface WorkflowStepperProps {
  steps: WorkflowStep[];
  activeStepId: WorkflowStepId;
  guideOpen: boolean;
  onStepAction: (stepId: WorkflowStepId) => void;
  onToggleGuide: () => void;
}

/**
 * Compact single-row 5-step studio stepper bar with direct jump actions
 * and collapsible guide panel toggle.
 */
export function WorkflowStepper(props: WorkflowStepperProps) {
  const { steps, activeStepId, guideOpen, onStepAction, onToggleGuide } = props;

  return (
    <nav className="workflow-stepper" aria-label="Quy trình 5 bước">
      <ol className="stepper-track scroller">
        {steps.map((step, index) => {
          const stateClass =
            step.state === 'done'
              ? 'is-done'
              : step.state === 'current'
                ? 'is-current'
                : 'is-upcoming';

          return (
            <li key={step.id} className="stepper-item">
              {index > 0 && (
                <span className="stepper-sep" aria-hidden="true">
                  ›
                </span>
              )}
              <button
                type="button"
                className={`stepper-btn ${stateClass}`}
                aria-current={step.state === 'current' ? 'step' : undefined}
                title={step.subtitle}
                onClick={() => onStepAction(step.id)}
              >
                <span className="stepper-index" aria-hidden="true">
                  {step.state === 'done' ? <CheckIcon size={12} /> : step.id}
                </span>
                <span className="stepper-title">{step.title}</span>
                {step.badge && <span className="stepper-badge">{step.badge}</span>}
              </button>
            </li>
          );
        })}
      </ol>

      <button
        type="button"
        className={`btn btn-sm stepper-guide-toggle ${guideOpen ? 'is-open' : ''}`}
        aria-expanded={guideOpen}
        onClick={onToggleGuide}
      >
        <HelpIcon size={13} />
        <span>{guideOpen ? 'Ẩn hướng dẫn' : `Hướng dẫn (Bước ${activeStepId}/5)`}</span>
      </button>
    </nav>
  );
}
