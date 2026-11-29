import { useEffect, useId, useRef, useState } from 'react';
import { AutoFillConfig } from '../types/contribution';
import { closeTopLayer } from '../utils/topLayer';

export interface AutoFillModalProps {
  open: boolean;
  defaultFromDate: string;
  defaultToDate: string;
  /** Visible grid range; bounds both dates. Falls back to the default from/to dates. */
  rangeStart?: string;
  rangeEnd?: string;
  onlyEmptyCells: boolean;
  onClose: () => void;
  onApply: (config: AutoFillConfig) => void;
}

/**
 * Top-layer modal dialog for configuring natural-looking empty-cell auto-fill drafts.
 */
export function AutoFillModal(props: AutoFillModalProps) {
  const {
    open,
    defaultFromDate,
    defaultToDate,
    rangeStart,
    rangeEnd,
    onlyEmptyCells,
    onClose,
    onApply,
  } = props;
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const titleId = useId();
  const fromId = useId();
  const toId = useId();
  const densityId = useId();
  const minId = useId();
  const maxId = useId();
  const weekendId = useId();

  const minDate = rangeStart ?? defaultFromDate;
  const maxDate = rangeEnd ?? defaultToDate;
  const clampDate = (date: string) => (date < minDate ? minDate : date > maxDate ? maxDate : date);

  const [fromDate, setFromDate] = useState(defaultFromDate);
  const [toDate, setToDate] = useState(defaultToDate);
  const [densityPercent, setDensityPercent] = useState(65);
  const [reduceWeekends, setReduceWeekends] = useState(true);
  const [minCommits, setMinCommits] = useState(1);
  const [maxCommits, setMaxCommits] = useState(5);

  useEffect(() => {
    setFromDate(defaultFromDate);
    setToDate(defaultToDate);
  }, [defaultFromDate, defaultToDate]);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;

    if (open && !dialog.open) {
      dialog.showModal();
    } else if (!open && dialog.open) {
      void closeTopLayer(dialog);
    }
  }, [open]);

  // Fallback light-dismiss for browsers lacking native <dialog closedby="any">
  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog || 'closedBy' in HTMLDialogElement.prototype) return;

    const isOutside = (e: PointerEvent) => {
      const r = dialog.getBoundingClientRect();
      return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
    };

    let pressedOutside = false;
    const onDown = (e: PointerEvent) => {
      pressedOutside = e.button === 0 && isOutside(e);
    };
    const onUp = (e: PointerEvent) => {
      if (pressedOutside && isOutside(e)) {
        void closeTopLayer(dialog);
      }
      pressedOutside = false;
    };

    dialog.addEventListener('pointerdown', onDown);
    dialog.addEventListener('pointerup', onUp);
    return () => {
      dialog.removeEventListener('pointerdown', onDown);
      dialog.removeEventListener('pointerup', onUp);
    };
  }, []);

  const requestClose = () => {
    const dialog = dialogRef.current;
    if (dialog?.open) {
      void closeTopLayer(dialog);
    } else {
      onClose();
    }
  };

  return (
    <dialog
      ref={dialogRef}
      className="app-dialog"
      aria-labelledby={titleId}
      onCancel={(e) => {
        if (e.cancelable) {
          e.preventDefault();
          void closeTopLayer(e.currentTarget);
        }
      }}
      onClose={() => {
        if (dialogRef.current) {
          dialogRef.current.returnValue = '';
        }
        onClose();
      }}
      {...({ closedby: 'any' } as Record<string, string>)}
    >
      <div className="dialog-header">
        <h1 id={titleId}>Auto-fill thông minh cho các ô trống</h1>
        <button
          type="button"
          className="btn btn-sm"
          onClick={requestClose}
          aria-label="Đóng hộp thoại"
        >
          Đóng
        </button>
      </div>

      <form
        onSubmit={(e) => {
          e.preventDefault();
          onApply({
            fromDate: clampDate(fromDate),
            toDate: clampDate(toDate),
            densityPercent,
            reduceWeekends,
            minCommits,
            maxCommits,
          });
          requestClose();
        }}
      >
        <div className="dialog-body">
          <div className="alert alert-info" style={{ marginTop: 0 }}>
            {onlyEmptyCells
              ? 'Đang bật chế độ bảo vệ: chỉ điền vào những ngày chưa có contribution trên GitHub.'
              : 'Đang tắt khóa ô cũ: Auto-fill sẽ áp dụng cho cả ngày đã có contribution.'}
          </div>

          <div className="form-row">
            <div className="field grow">
              <label htmlFor={fromId}>Từ ngày</label>
              <input
                id={fromId}
                type="date"
                min={minDate}
                max={maxDate}
                value={fromDate}
                onChange={(e) => setFromDate(e.target.value)}
                required
              />
            </div>
            <div className="field grow">
              <label htmlFor={toId}>Đến ngày</label>
              <input
                id={toId}
                type="date"
                min={minDate}
                max={maxDate}
                value={toDate}
                onChange={(e) => setToDate(e.target.value)}
                required
              />
            </div>
          </div>

          <div className="field">
            <label htmlFor={densityId}>
              Mật độ ngày được fill: <strong>{densityPercent}%</strong>
            </label>
            <input
              id={densityId}
              type="range"
              min={10}
              max={100}
              step={5}
              value={densityPercent}
              onChange={(e) => setDensityPercent(Number.parseInt(e.target.value, 10))}
            />
          </div>

          <div className="form-row">
            <div className="field grow">
              <label htmlFor={minId}>Số commit tối thiểu / ngày</label>
              <input
                id={minId}
                type="number"
                min={1}
                max={30}
                value={minCommits}
                onChange={(e) =>
                  setMinCommits(Math.max(1, Number.parseInt(e.target.value, 10) || 1))
                }
              />
            </div>
            <div className="field grow">
              <label htmlFor={maxId}>Số commit tối đa / ngày</label>
              <input
                id={maxId}
                type="number"
                min={1}
                max={30}
                value={maxCommits}
                onChange={(e) =>
                  setMaxCommits(Math.max(1, Number.parseInt(e.target.value, 10) || 1))
                }
              />
            </div>
          </div>

          <label htmlFor={weekendId} className="checkbox-label">
            <input
              id={weekendId}
              type="checkbox"
              checked={reduceWeekends}
              onChange={(e) => setReduceWeekends(e.target.checked)}
            />
            <span>Giảm tần suất vào Thứ 7 & Chủ nhật (trông tự nhiên hơn)</span>
          </label>
        </div>

        <div className="dialog-footer">
          <button type="button" className="btn" onClick={requestClose} autoFocus>
            Hủy
          </button>
          <button type="submit" className="btn btn-primary">
            Áp dụng lên bản nháp
          </button>
        </div>
      </form>
    </dialog>
  );
}
