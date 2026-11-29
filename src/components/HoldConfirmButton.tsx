import { CSSProperties, useCallback, useEffect, useId, useRef, useState } from 'react';
import { closeTopLayer } from '../utils/topLayer';

const DEFAULT_HOLD_DURATION_MS = 900;

export interface HoldConfirmButtonProps {
  label: string;
  holdingLabel?: string;
  durationMs?: number;
  className?: string;
  disabled?: boolean;
  title?: string;
  onConfirm: () => void;
}

/**
 * Press-and-hold confirmation button for high-impact actions.
 * Supports primary pointer press and Space/Enter keyboard hold, cancelling cleanly
 * if released, blurred, or if the pointer leaves the button before completion.
 * Assistive-tech activations (click without a pointer, `detail === 0`) cannot press-and-hold, so
 * they open an in-app confirm dialog. `window.confirm` is unusable here: Tauri's dialog plugin
 * replaces it with an async function.
 */
export function HoldConfirmButton(props: HoldConfirmButtonProps) {
  const {
    label,
    holdingLabel,
    durationMs = DEFAULT_HOLD_DURATION_MS,
    className,
    disabled = false,
    title,
    onConfirm,
  } = props;

  const [isHolding, setIsHolding] = useState(false);
  const timerRef = useRef<number | null>(null);
  const onConfirmRef = useRef(onConfirm);
  onConfirmRef.current = onConfirm;
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  // True only between opening the dialog and the first answer, so one request runs at most once.
  const confirmPendingRef = useRef(false);
  const titleId = useId();

  const cancelHold = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    setIsHolding(false);
  }, []);

  const startHold = useCallback(() => {
    if (disabled || timerRef.current !== null) {
      return;
    }

    setIsHolding(true);
    timerRef.current = window.setTimeout(() => {
      timerRef.current = null;
      setIsHolding(false);
      onConfirmRef.current();
    }, durationMs);
  }, [disabled, durationMs]);

  const openConfirm = () => {
    confirmPendingRef.current = true;
    const dialog = dialogRef.current;
    if (!dialog) return;
    // Aborts an exit transition that is still running from a previous answer.
    dialog.removeAttribute('data-closing');
    if (!dialog.open) dialog.showModal();
  };

  const dismissConfirm = useCallback(() => {
    confirmPendingRef.current = false;
    const dialog = dialogRef.current;
    if (dialog?.open) void closeTopLayer(dialog);
  }, []);

  const acceptConfirm = () => {
    if (disabled || !confirmPendingRef.current) return;
    dismissConfirm();
    onConfirmRef.current();
  };

  useEffect(() => {
    if (disabled) {
      cancelHold();
      dismissConfirm();
    }
  }, [disabled, cancelHold, dismissConfirm]);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, []);

  const buttonClassName = ['btn', 'hold-btn', isHolding ? 'is-holding' : '', className ?? '']
    .filter(Boolean)
    .join(' ');

  return (
    <>
      <button
        type="button"
        className={buttonClassName}
        style={{ '--hold-duration': `${durationMs}ms` } as CSSProperties}
        disabled={disabled}
        title={title}
        onPointerDown={(e) => {
          if (disabled || e.button !== 0) return;
          startHold();
        }}
        onPointerUp={cancelHold}
        onPointerLeave={cancelHold}
        onPointerCancel={cancelHold}
        onBlur={cancelHold}
        onClick={(e) => {
          // Pointer clicks are ignored: the hold handles them.
          if (disabled || e.detail !== 0) return;
          openConfirm();
        }}
        onKeyDown={(e) => {
          if (disabled || e.repeat) return;
          if (e.key === ' ' || e.key === 'Enter') {
            e.preventDefault();
            startHold();
          }
        }}
        onKeyUp={(e) => {
          if (e.key === ' ' || e.key === 'Enter') {
            // Keyboard activation must stay a hold, so suppress the click it would otherwise synthesize.
            e.preventDefault();
            cancelHold();
          }
        }}
      >
        <span className="hold-fill-overlay" aria-hidden="true" />
        <span className="hold-btn-label">{isHolding && holdingLabel ? holdingLabel : label}</span>
      </button>
      <dialog
        ref={dialogRef}
        className="app-dialog"
        aria-labelledby={titleId}
        onCancel={(e) => {
          confirmPendingRef.current = false;
          if (e.cancelable) {
            e.preventDefault();
            dismissConfirm();
          }
        }}
        onClose={() => {
          confirmPendingRef.current = false;
        }}
      >
        <div className="dialog-header">
          <h1 id={titleId}>Xác nhận thao tác</h1>
        </div>
        <div className="dialog-body">
          <p>
            Bạn có chắc muốn thực hiện <strong>{label}</strong>?
          </p>
        </div>
        <div className="dialog-footer">
          {/* First focusable element, so showModal() focuses the safe choice. */}
          <button type="button" className="btn" onClick={dismissConfirm}>
            Hủy
          </button>
          <button type="button" className="btn btn-primary" onClick={acceptConfirm}>
            Xác nhận
          </button>
        </div>
      </dialog>
    </>
  );
}
