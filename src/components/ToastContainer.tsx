import { useEffect, useMemo, useRef, useState } from 'react';
import { ToastItem } from '../types/contribution';
import { CheckIcon, CloseIcon, ErrorIcon, InfoIcon, WarningIcon } from './Icons';

const AUTO_DISMISS_MS = 4200;
const MAX_VISIBLE_TOASTS = 4;

interface ToastTimerEntry {
  remainingMs: number;
  startedAt: number | null;
  timerId: number | null;
}

export interface ToastContainerProps {
  toasts: ToastItem[];
  onDismiss: (id: string) => void;
}

/**
 * Error toasts often carry long git stderr that takes time to read, so they stay until dismissed.
 */
export function isAutoDismissTone(tone: ToastItem['tone']): boolean {
  return tone !== 'error';
}

function renderToneIcon(tone: ToastItem['tone']) {
  switch (tone) {
    case 'success':
      return <CheckIcon size={15} />;
    case 'warning':
      return <WarningIcon size={15} />;
    case 'error':
      return <ErrorIcon size={15} />;
    default:
      return <InfoIcon size={15} />;
  }
}

/**
 * Accessible stacked toast container with Sonner-style timer hygiene:
 * auto-dismisses after 4.2s (error toasts stay until dismissed), pausing while hovered,
 * focused within, or when the tab is hidden.
 */
export function ToastContainer(props: ToastContainerProps) {
  const { toasts, onDismiss } = props;
  const visibleToasts = useMemo(() => toasts.slice(-MAX_VISIBLE_TOASTS), [toasts]);

  const [isHovered, setIsHovered] = useState(false);
  const [isFocusWithin, setIsFocusWithin] = useState(false);
  const [isPageHidden, setIsPageHidden] = useState(() =>
    typeof document !== 'undefined' ? document.hidden : false
  );

  const stackRef = useRef<HTMLDivElement | null>(null);
  const timersRef = useRef<Map<string, ToastTimerEntry>>(new Map());
  const onDismissRef = useRef(onDismiss);
  onDismissRef.current = onDismiss;

  useEffect(() => {
    if (typeof document !== 'undefined') {
      setIsFocusWithin(Boolean(stackRef.current?.contains(document.activeElement)));
    }
    if (visibleToasts.length === 0) {
      setIsHovered(false);
    }
  }, [visibleToasts]);

  useEffect(() => {
    if (typeof document === 'undefined') return;

    const handleVisibilityChange = () => {
      setIsPageHidden(document.hidden);
    };

    document.addEventListener('visibilitychange', handleVisibilityChange);
    return () => {
      document.removeEventListener('visibilitychange', handleVisibilityChange);
    };
  }, []);

  const isPaused = isHovered || isFocusWithin || isPageHidden;

  useEffect(() => {
    const timers = timersRef.current;
    const activeIds = new Set(visibleToasts.map((toast) => toast.id));

    for (const [id, entry] of timers.entries()) {
      if (!activeIds.has(id)) {
        if (entry.timerId !== null) {
          window.clearTimeout(entry.timerId);
        }
        timers.delete(id);
      }
    }

    for (const toast of visibleToasts) {
      if (!isAutoDismissTone(toast.tone)) continue;

      let entry = timers.get(toast.id);
      if (!entry) {
        entry = {
          remainingMs: AUTO_DISMISS_MS,
          startedAt: null,
          timerId: null,
        };
        timers.set(toast.id, entry);
      }

      if (isPaused) {
        if (entry.timerId !== null) {
          window.clearTimeout(entry.timerId);
          entry.timerId = null;
        }
        if (entry.startedAt !== null) {
          const elapsed = Date.now() - entry.startedAt;
          entry.remainingMs = Math.max(0, entry.remainingMs - elapsed);
          entry.startedAt = null;
        }
      } else if (entry.timerId === null) {
        const delay = Math.max(0, entry.remainingMs);
        entry.startedAt = Date.now();
        entry.timerId = window.setTimeout(() => {
          timers.delete(toast.id);
          onDismissRef.current(toast.id);
        }, delay);
      }
    }
  }, [visibleToasts, isPaused]);

  useEffect(() => {
    const timers = timersRef.current;
    return () => {
      for (const entry of timers.values()) {
        if (entry.timerId !== null) {
          window.clearTimeout(entry.timerId);
        }
      }
      timers.clear();
    };
  }, []);

  return (
    <div
      ref={stackRef}
      className="toast-stack"
      role="status"
      aria-live="polite"
      aria-atomic="false"
      onPointerEnter={(e) => {
        if (e.pointerType !== 'touch') {
          setIsHovered(true);
        }
      }}
      onPointerLeave={() => setIsHovered(false)}
      onFocusCapture={() => setIsFocusWithin(true)}
      onBlurCapture={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
          setIsFocusWithin(false);
        }
      }}
    >
      {visibleToasts.map((toast) => (
        <div
          key={toast.id}
          className={`toast toast-${toast.tone}`}
          data-tone={toast.tone}
          role={toast.tone === 'error' ? 'alert' : undefined}
        >
          <span className="toast-icon" aria-hidden="true">
            {renderToneIcon(toast.tone)}
          </span>
          <div className="toast-body">
            <div className="toast-title">{toast.title}</div>
            {toast.description && <div className="toast-description">{toast.description}</div>}
          </div>
          <button
            type="button"
            className="toast-close"
            aria-label="Đóng thông báo"
            onClick={() => onDismiss(toast.id)}
          >
            <CloseIcon size={13} />
          </button>
        </div>
      ))}
    </div>
  );
}
