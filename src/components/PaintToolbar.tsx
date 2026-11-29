import { useId } from 'react';
import { HoldConfirmButton } from './HoldConfirmButton';
import { SparklesIcon, UndoIcon } from './Icons';

export interface PaintToolbarProps {
  brushCount: number;
  onBrushChange: (count: number) => void;
  onlyEmptyCells: boolean;
  onOnlyEmptyCellsChange: (val: boolean) => void;
  canUndoDraft: boolean;
  hasDraft: boolean;
  /** Draft editing is frozen while a repository operation is running */
  disabled: boolean;
  onUndoDraft: () => void;
  onClearDraft: () => void;
  onOpenAutoFill: () => void;
}

const BRUSH_PRESETS = [
  { label: 'Xóa (0)', count: 0, color: 'var(--level-0)' },
  { label: 'Nhạt (1)', count: 1, color: 'var(--level-1)' },
  { label: 'Vừa (3)', count: 3, color: 'var(--level-2)' },
  { label: 'Khá (6)', count: 6, color: 'var(--level-3)' },
  { label: 'Đậm (10)', count: 10, color: 'var(--level-4)' },
];

/**
 * Compact paint & auto-fill toolbar attached directly beneath the contribution graph.
 */
export function PaintToolbar(props: PaintToolbarProps) {
  const {
    brushCount,
    onBrushChange,
    onlyEmptyCells,
    onOnlyEmptyCellsChange,
    canUndoDraft,
    hasDraft,
    disabled,
    onUndoDraft,
    onClearDraft,
    onOpenAutoFill,
  } = props;

  const customBrushId = useId();
  const lockExistingId = useId();

  return (
    <section className="panel-card paint-toolbar" aria-label="Công cụ tô và điền ô trống">
      <div className="paint-toolbar-top">
        <div className="brush-group" role="group" aria-label="Cọ tô số lượng commit">
          {BRUSH_PRESETS.map((preset) => (
            <button
              key={preset.count}
              type="button"
              aria-pressed={brushCount === preset.count}
              className={`brush-btn ${brushCount === preset.count ? 'is-active' : ''}`}
              onClick={() => onBrushChange(preset.count)}
            >
              <span
                className="legend-swatch"
                style={{ backgroundColor: preset.color }}
                aria-hidden="true"
              />
              <span>{preset.label}</span>
            </button>
          ))}

          <label htmlFor={customBrushId} className="brush-custom-label muted-text">
            <span>Tùy chỉnh:</span>
            <input
              id={customBrushId}
              type="number"
              min={0}
              max={100}
              value={brushCount}
              onChange={(e) => {
                const n = Number.parseInt(e.target.value, 10);
                onBrushChange(Number.isFinite(n) ? Math.max(0, Math.min(100, n)) : 0);
              }}
              className="brush-custom-input"
            />
          </label>
        </div>

        <label htmlFor={lockExistingId} className="checkbox-label">
          <input
            id={lockExistingId}
            type="checkbox"
            checked={onlyEmptyCells}
            onChange={(e) => onOnlyEmptyCellsChange(e.target.checked)}
          />
          <span>Chỉ tô ô trống (khóa ô đã có contribution)</span>
        </label>
      </div>

      <div className="paint-toolbar-actions">
        <button
          type="button"
          className="btn btn-sm btn-primary"
          disabled={disabled}
          onClick={onOpenAutoFill}
        >
          <SparklesIcon size={14} />
          <span>Auto-fill ô trống...</span>
        </button>
        <button
          type="button"
          className="btn btn-sm"
          disabled={disabled || !canUndoDraft}
          onClick={onUndoDraft}
        >
          <UndoIcon size={14} />
          <span>Hoàn tác nét vẽ</span>
        </button>
        <HoldConfirmButton
          label="Giữ để xóa draft"
          holdingLabel="Đang xóa..."
          className="btn-sm btn-danger"
          disabled={disabled || !hasDraft}
          title="Nhấn giữ để xóa toàn bộ các ô đang vẽ nháp"
          onConfirm={onClearDraft}
        />
      </div>
    </section>
  );
}
