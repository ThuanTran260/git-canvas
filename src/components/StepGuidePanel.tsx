import { WorkflowStep, WorkflowStepId } from '../types/contribution';
import { CheckIcon } from './Icons';

export interface StepGuidePanelProps {
  steps: WorkflowStep[];
  activeStepId: WorkflowStepId;
  onStepAction: (stepId: WorkflowStepId) => void;
  onClose: () => void;
}

const STEP_GUIDANCE: Record<WorkflowStepId, { text: string; cta: string }> = {
  1: {
    text: 'Chọn nguồn tài khoản (gh Keyring, Public hoặc PAT) ở thanh trên và bấm Fetch GitHub để tải biểu đồ contribution hiện tại.',
    cta: 'Đồng bộ GitHub ngay',
  },
  2: {
    text: 'Khởi tạo hoặc gắn một repo trống chuyên dụng (0 file theo dõi) và khớp Git Author Email với tài khoản GitHub của bạn.',
    cta: 'Mở Cài đặt Repo',
  },
  3: {
    text: 'Click hoặc kéo trực tiếp trên lưới để tô màu từng ngày, hoặc dùng Auto-fill để điền ngẫu nhiên các ô đang trống.',
    cta: 'Mở Auto-fill ô trống',
  },
  4: {
    text: 'Tạo Dry-run Preview để rà soát danh sách ngày giờ, rồi nhấn Tạo Empty Commits (Local Only) để ghi commit vào repo cục bộ.',
    cta: 'Tới bước Tạo Commits',
  },
  5: {
    text: 'Gắn Remote Origin (nếu chưa có) và nhấn giữ nút Push ở bảng phía trên để đẩy các commit mới lên GitHub. Sau 1–5 phút có thể Fetch lại biểu đồ.',
    cta: 'Kiểm tra & Push / Fetch',
  },
};

/**
 * Collapsible right-column onboarding & contextual checklist card synced to the
 * 5-step workflow state machine.
 */
export function StepGuidePanel(props: StepGuidePanelProps) {
  const { steps, activeStepId, onStepAction, onClose } = props;
  const activeStep = steps.find((s) => s.id === activeStepId) ?? steps[0];
  const guidance = STEP_GUIDANCE[activeStepId];

  return (
    <section className="panel-card step-guide-panel" aria-label="Hướng dẫn từng bước">
      <div className="panel-title-row step-guide-header">
        <div className="step-guide-title-wrap">
          <span className="step-guide-pill">Bước {activeStepId}/5</span>
          <h2 className="panel-title">{activeStep?.title ?? `Bước ${activeStepId}`}</h2>
        </div>
        <button type="button" className="btn btn-sm" onClick={onClose}>
          Thu gọn
        </button>
      </div>

      <p className="step-guide-text">{guidance.text}</p>

      <div className="step-guide-cta-row">
        <button
          type="button"
          className="btn btn-sm btn-primary"
          onClick={() => onStepAction(activeStepId)}
        >
          {guidance.cta}
        </button>
      </div>

      <ol className="step-checklist">
        {steps.map((step) => (
          <li key={step.id} className={`step-check-item is-${step.state}`}>
            <button
              type="button"
              className="step-check-btn"
              onClick={() => onStepAction(step.id)}
            >
              <span className="step-check-mark" aria-hidden="true">
                {step.state === 'done' ? (
                  <CheckIcon size={12} />
                ) : step.state === 'current' ? (
                  <span className="step-current-dot" />
                ) : (
                  step.id
                )}
              </span>
              <span className="step-check-main">
                <span className="step-check-title">{step.title}</span>
                <span className="step-check-sub">{step.subtitle}</span>
              </span>
            </button>
          </li>
        ))}
      </ol>

      {(activeStepId === 4 || activeStepId === 5) && (
        <div className="alert alert-info private-contrib-tip">
          <strong>Mẹo Private Repo:</strong> Nếu repo đích (ví dụ <code>Dump-repo</code>) là{' '}
          <strong>Private</strong>, hãy vào GitHub profile và bật{' '}
          <strong>Contribution settings → Private contributions</strong> để ô xanh hiển thị đầy đủ.
        </div>
      )}
    </section>
  );
}
