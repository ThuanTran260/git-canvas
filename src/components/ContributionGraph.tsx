import {
  CSSProperties,
  FocusEvent,
  KeyboardEvent,
  memo,
  MouseEvent,
  PointerEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { CalendarCell, CalendarGrid, YearOption } from '../types/contribution';
import { findAdjacentGridCell } from '../utils/calendar';

function triggerCellMicroPop(el: HTMLElement): void {
  if (
    typeof window !== 'undefined' &&
    typeof el.animate === 'function' &&
    !window.matchMedia('(prefers-reduced-motion: reduce)').matches
  ) {
    el.animate(
      [{ transform: 'scale(1)' }, { transform: 'scale(1.24)' }, { transform: 'scale(1)' }],
      { duration: 180, easing: 'cubic-bezier(0.23, 1, 0.32, 1)' }
    );
  }
}

export interface ContributionGraphProps {
  grid: CalendarGrid;
  year: YearOption;
  syncedTotalContributions: number | null;
  brushCount: number;
  onPaintStrokeStart: () => void;
  onPaintCell: (date: string) => void;
}

const TOOLTIP_INITIAL_DELAY_MS = 110;
const TOOLTIP_GRACE_WINDOW_MS = 350;

interface GridCellProps {
  cell: CalendarCell;
  /** Roving tabindex: exactly one visible cell is in the Tab order at a time. */
  isTabStop: boolean;
  onCellPointerDown: (e: PointerEvent<HTMLButtonElement>) => void;
  onCellKeyDown: (e: KeyboardEvent<HTMLButtonElement>) => void;
  onCellClick: (e: MouseEvent<HTMLButtonElement>) => void;
}

function areCellPropsEqual(prev: GridCellProps, next: GridCellProps): boolean {
  const a = prev.cell;
  const b = next.cell;
  return (
    a.date === b.date &&
    a.displayLevel === b.displayLevel &&
    a.plannedCount === b.plannedCount &&
    a.existingCount === b.existingCount &&
    a.locked === b.locked &&
    a.inRange === b.inRange &&
    a.isFuture === b.isFuture &&
    prev.isTabStop === next.isTabStop
  );
}

const GridCell = memo(function GridCell(props: GridCellProps) {
  const { cell, isTabStop, onCellPointerDown, onCellKeyDown, onCellClick } = props;

  const classes = ['contrib-cell'];
  if (!cell.inRange) classes.push('is-out-of-range');
  if (cell.locked && cell.inRange) classes.push('is-locked');
  if (cell.plannedCount > 0) classes.push('is-planned');

  const labelParts = [
    cell.date,
    `${cell.existingCount} có sẵn`,
    cell.plannedCount > 0 ? `+${cell.plannedCount} dự kiến` : null,
    cell.locked ? 'đang khóa' : null,
  ].filter(Boolean);

  return (
    <button
      type="button"
      role="gridcell"
      data-date={cell.date}
      tabIndex={cell.inRange && isTabStop ? 0 : -1}
      aria-hidden={!cell.inRange}
      aria-disabled={cell.inRange && cell.locked ? 'true' : undefined}
      aria-label={labelParts.join(' — ')}
      data-level={cell.displayLevel}
      className={classes.join(' ')}
      onPointerDown={onCellPointerDown}
      onKeyDown={onCellKeyDown}
      onClick={onCellClick}
    />
  );
}, areCellPropsEqual);

/**
 * Memoized 53-week GitHub contribution calendar with zero-re-render event-delegated
 * instant tooltips and stroke-batched painting.
 */
export function ContributionGraph(props: ContributionGraphProps) {
  const {
    grid,
    year,
    syncedTotalContributions,
    brushCount,
    onPaintStrokeStart,
    onPaintCell,
  } = props;

  const cellMap = useMemo(() => {
    const map = new Map<string, CalendarCell>();
    for (const week of grid.weeks) {
      for (const cell of week) {
        map.set(cell.date, cell);
      }
    }
    return map;
  }, [grid.weeks]);

  const cellMapRef = useRef(cellMap);
  cellMapRef.current = cellMap;

  const weeksRef = useRef(grid.weeks);
  weeksRef.current = grid.weeks;

  // Rows are weekdays (Sun..Sat), columns are weeks, matching the ARIA grid structure.
  const weekdayRows = useMemo(() => {
    const rows: CalendarCell[][] = Array.from({ length: 7 }, () => []);
    for (const week of grid.weeks) {
      for (const cell of week) {
        rows[cell.dayOfWeek]?.push(cell);
      }
    }
    return rows;
  }, [grid.weeks]);

  const gridElRef = useRef<HTMLDivElement | null>(null);

  // Roving tabindex state: the last focused visible cell, or the first visible cell by default.
  const [focusedDate, setFocusedDate] = useState<string | null>(null);
  const tabStopDate = useMemo(() => {
    if (focusedDate !== null && cellMap.get(focusedDate)?.inRange) {
      return focusedDate;
    }
    for (const week of grid.weeks) {
      const first = week.find((cell) => cell.inRange);
      if (first) return first.date;
    }
    return null;
  }, [focusedDate, cellMap, grid.weeks]);

  // Touch pointer captured on press, released on pointerup/pointercancel.
  const capturedTouchRef = useRef<{ el: HTMLButtonElement; pointerId: number } | null>(null);

  const onPaintStrokeStartRef = useRef(onPaintStrokeStart);
  onPaintStrokeStartRef.current = onPaintStrokeStart;

  const onPaintCellRef = useRef(onPaintCell);
  onPaintCellRef.current = onPaintCell;

  const isPaintingRef = useRef(false);
  const lastPaintedDateRef = useRef<string | null>(null);
  const paintedByPointerRef = useRef(false);
  const handledByKeyDownRef = useRef(false);

  const tooltipRef = useRef<HTMLDivElement | null>(null);
  const tooltipDateRef = useRef<HTMLElement | null>(null);
  const tooltipMetaRef = useRef<HTMLSpanElement | null>(null);

  const showDelayTimerRef = useRef<number | null>(null);
  const graceTimerRef = useRef<number | null>(null);
  const isTooltipOpenRef = useRef(false);
  const withinGraceRef = useRef(false);
  const activeDateRef = useRef<string | null>(null);

  const writeTooltipContent = useCallback((cell: CalendarCell) => {
    if (tooltipDateRef.current) {
      tooltipDateRef.current.textContent = cell.date;
    }
    if (tooltipMetaRef.current) {
      const planned = cell.plannedCount > 0 ? ` + ${cell.plannedCount} dự kiến` : '';
      const suffix = cell.isFuture
        ? ' (tương lai - khóa)'
        : cell.locked
          ? ' (đã có contribution - khóa)'
          : '';
      tooltipMetaRef.current.textContent = ` · ${cell.existingCount} có sẵn${planned}${suffix}`;
    }
  }, []);

  const hideTooltip = useCallback(() => {
    if (showDelayTimerRef.current !== null) {
      window.clearTimeout(showDelayTimerRef.current);
      showDelayTimerRef.current = null;
    }
    activeDateRef.current = null;
    const tipEl = tooltipRef.current;
    if (tipEl) {
      delete tipEl.dataset.visible;
      delete tipEl.dataset.instant;
    }
    if (isTooltipOpenRef.current) {
      isTooltipOpenRef.current = false;
      withinGraceRef.current = true;
      if (graceTimerRef.current !== null) {
        window.clearTimeout(graceTimerRef.current);
      }
      graceTimerRef.current = window.setTimeout(() => {
        graceTimerRef.current = null;
        withinGraceRef.current = false;
      }, TOOLTIP_GRACE_WINDOW_MS);
    }
  }, []);

  const showTooltipForCell = useCallback(
    (cell: CalendarCell, anchor: HTMLButtonElement, immediateForFocus = false) => {
      const tipEl = tooltipRef.current;
      if (!tipEl) return;

      if (graceTimerRef.current !== null) {
        window.clearTimeout(graceTimerRef.current);
        graceTimerRef.current = null;
      }

      activeDateRef.current = cell.date;
      const rect = anchor.getBoundingClientRect();
      const rawX = rect.left + rect.width / 2;
      const clampedX = Math.min(Math.max(120, rawX), Math.max(120, window.innerWidth - 120));
      tipEl.style.left = `${clampedX}px`;
      tipEl.style.top = `${Math.max(44, rect.top - 8)}px`;
      writeTooltipContent(cell);

      if (isTooltipOpenRef.current || withinGraceRef.current || immediateForFocus) {
        if (showDelayTimerRef.current !== null) {
          window.clearTimeout(showDelayTimerRef.current);
          showDelayTimerRef.current = null;
        }
        tipEl.dataset.instant = 'true';
        tipEl.dataset.visible = 'true';
        isTooltipOpenRef.current = true;
        withinGraceRef.current = false;
        return;
      }

      if (showDelayTimerRef.current !== null) {
        window.clearTimeout(showDelayTimerRef.current);
      }
      delete tipEl.dataset.instant;

      const targetDate = cell.date;
      showDelayTimerRef.current = window.setTimeout(() => {
        showDelayTimerRef.current = null;
        const currentTip = tooltipRef.current;
        if (!currentTip || activeDateRef.current !== targetDate) return;
        delete currentTip.dataset.instant;
        currentTip.dataset.visible = 'true';
        isTooltipOpenRef.current = true;
      }, TOOLTIP_INITIAL_DELAY_MS);
    },
    [writeTooltipContent]
  );

  // Sync live cell count updates into active tooltip without React tooltip state
  useEffect(() => {
    if (!activeDateRef.current || !isTooltipOpenRef.current) return;
    const updated = cellMap.get(activeDateRef.current);
    if (updated) {
      writeTooltipContent(updated);
    }
  }, [cellMap, writeTooltipContent]);

  useEffect(() => {
    const stopPainting = (e: globalThis.PointerEvent) => {
      isPaintingRef.current = false;
      lastPaintedDateRef.current = null;
      const captured = capturedTouchRef.current;
      if (captured && captured.pointerId === e.pointerId) {
        if (captured.el.hasPointerCapture(e.pointerId)) {
          captured.el.releasePointerCapture(e.pointerId);
        }
        capturedTouchRef.current = null;
      }
      queueMicrotask(() => {
        paintedByPointerRef.current = false;
      });
    };
    window.addEventListener('pointerup', stopPainting);
    window.addEventListener('pointercancel', stopPainting);
    return () => {
      window.removeEventListener('pointerup', stopPainting);
      window.removeEventListener('pointercancel', stopPainting);
      if (showDelayTimerRef.current !== null) {
        window.clearTimeout(showDelayTimerRef.current);
      }
      if (graceTimerRef.current !== null) {
        window.clearTimeout(graceTimerRef.current);
      }
    };
  }, []);

  const handleCellPointerDown = useCallback((e: PointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0) return;
    const date = e.currentTarget.dataset.date;
    if (!date) return;
    const cell = cellMapRef.current.get(date);
    if (!cell || !cell.inRange || cell.locked) return;

    e.preventDefault();
    paintedByPointerRef.current = true;
    isPaintingRef.current = true;
    lastPaintedDateRef.current = cell.date;
    onPaintStrokeStartRef.current();
    onPaintCellRef.current(cell.date);
    triggerCellMicroPop(e.currentTarget);

    if (e.pointerType === 'touch') {
      // Touch drags are delivered to the pressed cell, so keep the stroke bound to it explicitly.
      e.currentTarget.setPointerCapture(e.pointerId);
      capturedTouchRef.current = { el: e.currentTarget, pointerId: e.pointerId };
    }
  }, []);

  // Touch drags do not fire pointerover on neighbouring cells, so resolve the cell under the pointer.
  const handleGridPointerMove = useCallback((e: PointerEvent<HTMLDivElement>) => {
    if (e.pointerType !== 'touch' || !isPaintingRef.current) return;
    const under = document.elementFromPoint(e.clientX, e.clientY);
    const btn = under?.closest<HTMLButtonElement>('[data-date]') ?? null;
    const date = btn?.dataset.date;
    if (!btn || !date) return;

    const cell = cellMapRef.current.get(date);
    if (!cell || !cell.inRange || cell.locked || lastPaintedDateRef.current === cell.date) return;

    lastPaintedDateRef.current = cell.date;
    onPaintCellRef.current(cell.date);
    triggerCellMicroPop(btn);
  }, []);

  const handleCellKeyDown = useCallback((e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key.startsWith('Arrow')) {
      const from = e.currentTarget.dataset.date;
      if (!from) return;
      e.preventDefault();
      const target = findAdjacentGridCell(weeksRef.current, from, e.key);
      if (target) {
        setFocusedDate(target.date);
        gridElRef.current
          ?.querySelector<HTMLButtonElement>(`[data-date="${target.date}"]`)
          ?.focus();
      }
      return;
    }

    if (e.key !== 'Enter' && e.key !== ' ') return;
    if (e.repeat) {
      e.preventDefault();
      return;
    }
    const date = e.currentTarget.dataset.date;
    if (!date) return;
    const cell = cellMapRef.current.get(date);
    if (!cell || !cell.inRange || cell.locked) return;

    e.preventDefault();
    handledByKeyDownRef.current = true;
    onPaintStrokeStartRef.current();
    onPaintCellRef.current(cell.date);
    triggerCellMicroPop(e.currentTarget);
    queueMicrotask(() => {
      handledByKeyDownRef.current = false;
    });
  }, []);

  const handleCellClick = useCallback((e: MouseEvent<HTMLButtonElement>) => {
    if (paintedByPointerRef.current) {
      paintedByPointerRef.current = false;
      return;
    }
    if (handledByKeyDownRef.current) {
      handledByKeyDownRef.current = false;
      return;
    }
    if (e.detail !== 0) return;

    const date = e.currentTarget.dataset.date;
    if (!date) return;
    const cell = cellMapRef.current.get(date);
    if (!cell || !cell.inRange || cell.locked) return;

    onPaintStrokeStartRef.current();
    onPaintCellRef.current(cell.date);
    triggerCellMicroPop(e.currentTarget);
  }, []);

  const handleGridPointerOver = useCallback(
    (e: PointerEvent<HTMLDivElement>) => {
      const btn = (e.target as HTMLElement | null)?.closest<HTMLButtonElement>('[data-date]');
      const date = btn?.dataset.date;
      if (!btn || !date) return;

      const cell = cellMapRef.current.get(date);
      if (!cell || !cell.inRange) {
        hideTooltip();
        return;
      }

      showTooltipForCell(cell, btn, false);

      if (isPaintingRef.current && !cell.locked && lastPaintedDateRef.current !== cell.date) {
        lastPaintedDateRef.current = cell.date;
        onPaintCellRef.current(cell.date);
        triggerCellMicroPop(btn);
      }
    },
    [hideTooltip, showTooltipForCell]
  );

  const handleGridFocusCapture = useCallback(
    (e: FocusEvent<HTMLDivElement>) => {
      const btn = (e.target as HTMLElement | null)?.closest<HTMLButtonElement>('[data-date]');
      const date = btn?.dataset.date;
      if (!btn || !date) return;

      const cell = cellMapRef.current.get(date);
      if (!cell || !cell.inRange) return;

      setFocusedDate(cell.date);
      showTooltipForCell(cell, btn, true);
    },
    [showTooltipForCell]
  );

  const handleGridBlurCapture = useCallback(
    (e: FocusEvent<HTMLDivElement>) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
        hideTooltip();
      }
    },
    [hideTooltip]
  );

  const displayExistingTotal =
    syncedTotalContributions !== null ? syncedTotalContributions : grid.totalExisting;
  const afterPushTotal = displayExistingTotal + grid.totalPlanned;
  const yearHeading =
    year === 'last-year'
      ? `${displayExistingTotal.toLocaleString()} contributions in the last year`
      : `${displayExistingTotal.toLocaleString()} contributions in ${year}`;

  return (
    <section className="graph-section" aria-label="Biểu đồ Contribution">
      <div className="graph-header-row">
        <div className="graph-header-main">
          <h2 className="graph-heading">{yearHeading}</h2>
          <div className="summary-pills" aria-label="Tóm tắt số lượng contribution">
            <span className="summary-pill">
              Đã có: <strong>{displayExistingTotal.toLocaleString()}</strong>
            </span>
            {grid.totalPlanned > 0 && (
              <span className="summary-pill is-planned">
                +{grid.totalPlanned.toLocaleString()} dự kiến
              </span>
            )}
            <span className="summary-pill is-total">
              Sau khi push: <strong>{afterPushTotal.toLocaleString()}</strong>
            </span>
          </div>
        </div>
        <span className="muted-text">
          Click hoặc kéo trên lưới để tô (
          {brushCount === 0 ? 'Xóa draft' : `+${brushCount} commit/ô`})
        </span>
      </div>

      <div
        className="graph-card"
        style={{ '--week-cols': grid.weeks.length } as CSSProperties}
      >
        <div className="graph-scroll-wrap scroller" onScroll={hideTooltip}>
          <div className="graph-grid-outer">
            <div className="graph-months" aria-hidden="true">
              {grid.monthLabels.map((m) => {
                const colSpan = Math.max(1, Math.min(4, grid.weeks.length - m.weekIndex));
                return (
                  <span
                    key={`${m.label}-${m.weekIndex}`}
                    className="graph-month-label"
                    style={{ gridColumn: `${m.weekIndex + 1} / span ${colSpan}` }}
                  >
                    {m.label}
                  </span>
                );
              })}
            </div>

            <div className="graph-weekdays" aria-hidden="true">
              <span className="graph-weekday-label" />
              <span className="graph-weekday-label">Mon</span>
              <span className="graph-weekday-label" />
              <span className="graph-weekday-label">Wed</span>
              <span className="graph-weekday-label" />
              <span className="graph-weekday-label">Fri</span>
              <span className="graph-weekday-label" />
            </div>

            <div
              ref={gridElRef}
              className="graph-weeks"
              role="grid"
              aria-label="Lưới contribution theo ngày"
              onPointerOver={handleGridPointerOver}
              onPointerMove={handleGridPointerMove}
              onPointerLeave={hideTooltip}
              onFocusCapture={handleGridFocusCapture}
              onBlurCapture={handleGridBlurCapture}
            >
              {weekdayRows.map((row, dayIdx) => (
                <div key={dayIdx} className="graph-week-row" role="row">
                  {row.map((cell) => (
                    <GridCell
                      key={cell.date}
                      cell={cell}
                      isTabStop={cell.date === tabStopDate}
                      onCellPointerDown={handleCellPointerDown}
                      onCellKeyDown={handleCellKeyDown}
                      onCellClick={handleCellClick}
                    />
                  ))}
                </div>
              ))}
            </div>
          </div>
        </div>

        <div className="graph-footer">
          <span>Ô viền xanh dương là ngày đang lên lịch tạo empty commit cục bộ.</span>
          <div className="legend-row" aria-label="Chú thích mức độ contribution">
            <span>Less</span>
            <span className="legend-swatch" style={{ backgroundColor: 'var(--level-0)' }} />
            <span className="legend-swatch" style={{ backgroundColor: 'var(--level-1)' }} />
            <span className="legend-swatch" style={{ backgroundColor: 'var(--level-2)' }} />
            <span className="legend-swatch" style={{ backgroundColor: 'var(--level-3)' }} />
            <span className="legend-swatch" style={{ backgroundColor: 'var(--level-4)' }} />
            <span>More</span>
          </div>
        </div>
      </div>

      <div ref={tooltipRef} className="cell-tooltip" aria-hidden="true">
        <strong ref={tooltipDateRef} />
        <span ref={tooltipMetaRef} />
      </div>
    </section>
  );
}
