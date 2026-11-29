import {
  CalendarCell,
  CalendarGrid,
  ContributionLevel,
  DayContribution,
  MonthLabel,
  YearOption,
} from '../types/contribution';

const MONTH_SHORT = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

export function formatLocalDate(date: Date): string {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, '0');
  const d = String(date.getDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

export function parseLocalDate(dateStr: string): Date {
  const [y, m, d] = dateStr.split('-').map((n) => Number.parseInt(n, 10));
  return new Date(y, m - 1, d);
}

export function addDays(date: Date, delta: number): Date {
  const copy = new Date(date.getFullYear(), date.getMonth(), date.getDate() + delta);
  return copy;
}

export function getLocalToday(): string {
  return formatLocalDate(new Date());
}

export function getRangeForYear(year: YearOption): { rangeStart: string; rangeEnd: string } {
  const today = new Date();
  const todayLocal = new Date(today.getFullYear(), today.getMonth(), today.getDate());

  if (year === 'last-year') {
    const start = addDays(todayLocal, -364);
    return {
      rangeStart: formatLocalDate(start),
      rangeEnd: formatLocalDate(todayLocal),
    };
  }

  return {
    rangeStart: `${year}-01-01`,
    rangeEnd: `${year}-12-31`,
  };
}

export function getYearOptions(): { value: YearOption; label: string }[] {
  const currentYear = new Date().getFullYear();
  const options: { value: YearOption; label: string }[] = [
    { value: 'last-year', label: 'Last year' },
  ];
  for (let y = currentYear; y >= currentYear - 5; y -= 1) {
    options.push({ value: String(y), label: String(y) });
  }
  return options;
}

// Cells are stored week by week (7 days each, Sunday first), so a flat index is chronological.
const GRID_ARROW_STEPS: Readonly<Record<string, number>> = {
  ArrowUp: -1,
  ArrowDown: 1,
  ArrowLeft: -7,
  ArrowRight: 7,
};

/**
 * Returns the next visible (in-range) cell from `date` for an arrow key, or null at the edge.
 * ArrowUp/ArrowDown move one day; ArrowLeft/ArrowRight move one week.
 */
export function findAdjacentGridCell(
  weeks: readonly (readonly CalendarCell[])[],
  date: string,
  key: string
): CalendarCell | null {
  const step = GRID_ARROW_STEPS[key];
  if (step === undefined) return null;

  const cells = weeks.flat();
  const index = cells.findIndex((cell) => cell.date === date);
  if (index === -1) return null;

  for (let i = index + step; i >= 0 && i < cells.length; i += step) {
    const candidate = cells[i];
    if (candidate.inRange) return candidate;
  }
  return null;
}

function computeQuartileThresholds(counts: number[]): [number, number, number] {
  const nonZero = counts.filter((c) => c > 0);
  if (nonZero.length === 0) {
    return [1, 3, 6];
  }
  const max = Math.max(...nonZero);
  if (max <= 4) {
    return [1, 2, 3];
  }
  // GitHub-style quartile approximation based on max daily count in the window
  const q1 = Math.max(1, Math.ceil(max * 0.25));
  const q2 = Math.max(q1 + 1, Math.ceil(max * 0.5));
  const q3 = Math.max(q2 + 1, Math.ceil(max * 0.75));
  return [q1, q2, q3];
}

function countToLevel(count: number, thresholds: [number, number, number]): ContributionLevel {
  if (count <= 0) return 0;
  if (count <= thresholds[0]) return 1;
  if (count <= thresholds[1]) return 2;
  if (count <= thresholds[2]) return 3;
  return 4;
}

export function buildCalendarGrid(params: {
  year: YearOption;
  fetchedDays: Record<string, DayContribution>;
  draftCounts: Record<string, number>;
  onlyEmptyCells: boolean;
}): CalendarGrid {
  const { year, fetchedDays, draftCounts, onlyEmptyCells } = params;
  const { rangeStart, rangeEnd } = getRangeForYear(year);
  const todayStr = getLocalToday();

  const startDate = parseLocalDate(rangeStart);
  const endDate = parseLocalDate(rangeEnd);

  // Align grid start to Sunday (day 0) like GitHub's contribution calendar
  const gridStart = addDays(startDate, -startDate.getDay());
  const gridEnd = addDays(endDate, 6 - endDate.getDay());

  const rawDays: {
    date: string;
    dayOfWeek: number;
    inRange: boolean;
    isFuture: boolean;
    existingCount: number;
    existingLevel: ContributionLevel;
    plannedCount: number;
  }[] = [];

  for (let cur = gridStart; cur <= gridEnd; cur = addDays(cur, 1)) {
    const dateStr = formatLocalDate(cur);
    const inRange = dateStr >= rangeStart && dateStr <= rangeEnd;
    const isFuture = dateStr > todayStr;
    const fetched = fetchedDays[dateStr];
    const existingCount = fetched?.count ?? 0;
    const existingLevel = fetched?.level ?? 0;
    const plannedCount = inRange && !isFuture ? Math.max(0, draftCounts[dateStr] ?? 0) : 0;

    rawDays.push({
      date: dateStr,
      dayOfWeek: cur.getDay(),
      inRange,
      isFuture,
      existingCount,
      existingLevel,
      plannedCount,
    });
  }

  const combinedCounts = rawDays
    .filter((d) => d.inRange)
    .map((d) => d.existingCount + d.plannedCount);
  const thresholds = computeQuartileThresholds(combinedCounts);
  const hasAnyPlanned = rawDays.some((d) => d.plannedCount > 0);

  const weeks: CalendarCell[][] = [];
  let totalExisting = 0;
  let totalPlanned = 0;

  for (let i = 0; i < rawDays.length; i += 7) {
    const weekSlice = rawDays.slice(i, i + 7).map((item): CalendarCell => {
      const totalCount = item.existingCount + item.plannedCount;
      if (item.inRange) {
        totalExisting += item.existingCount;
        totalPlanned += item.plannedCount;
      }

      // Preserve GitHub's exact level when no draft commits are active and day wasn't modified
      const displayLevel =
        !hasAnyPlanned && item.existingCount > 0
          ? item.existingLevel
          : countToLevel(totalCount, thresholds);

      const locked = !item.inRange || item.isFuture || (onlyEmptyCells && item.existingCount > 0);

      return {
        date: item.date,
        dayOfWeek: item.dayOfWeek,
        inRange: item.inRange,
        isFuture: item.isFuture,
        existingCount: item.existingCount,
        existingLevel: item.existingLevel,
        plannedCount: item.plannedCount,
        totalCount,
        displayLevel,
        locked,
      };
    });
    weeks.push(weekSlice);
  }

  // Compute non-overlapping month labels aligned to the week where month starts (or first visible week)
  const monthLabels: MonthLabel[] = [];
  let lastWeekIdx = -3;
  let prevMonth = -1;

  weeks.forEach((week, weekIndex) => {
    const firstInRange = week.find((c) => c.inRange);
    if (!firstInRange) return;
    const month = parseLocalDate(firstInRange.date).getMonth();
    if (month !== prevMonth) {
      if (weekIndex - lastWeekIdx >= 2) {
        monthLabels.push({ label: MONTH_SHORT[month], weekIndex });
        lastWeekIdx = weekIndex;
      }
      prevMonth = month;
    }
  });

  return {
    weeks,
    monthLabels,
    rangeStart,
    rangeEnd,
    totalExisting,
    totalPlanned,
  };
}
