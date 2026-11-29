import { CSSProperties, useCallback, useEffect, useRef, useState } from 'react';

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
 * Handles a click that did not come from a pointer (`detail === 0`), such as a screen reader
 * or switch/voice control activation. Those users cannot press-and-hold, so the action runs
 * only after an explicit confirmation step. Pointer clicks are ignored here: the hold handles them.
 * Returns true when the action was confirmed and run.
 */
export function runAssistiveClickConfirmation(params: {
  detail: number;
  label: string;
  confirm: (message: string) => boolean;
  onConfirm: () => void;
}): boolean {
  const { detail, label, confirm, onConfirm } = params;
  if (detail !== 0) return false;
  if (!confirm(`Xác nhận thao tác "${label}"?`)) return false;
  onConfirm();
  return true;
}

/**
 * Press-and-hold confirmation button for high-impact actions.
 * Supports primary pointer press and Space/Enter keyboard hold, cancelling cleanly
 * if released, blurred, or if the pointer leaves the button before completion.
 * Assistive-tech activations (click without a pointer) go through a native confirm step instead.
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

  useEffect(() => {
    if (disabled) {
      cancelHold();
    }
  }, [disabled, cancelHold]);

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
        if (disabled) return;
        runAssistiveClickConfirmation({
          detail: e.detail,
          label,
          confirm: (message) => window.confirm(message),
          onConfirm: () => onConfirmRef.current(),
        });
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
  );
}
