import { AutoFillConfig, DayContribution } from '../types/contribution';
import { addDays, formatLocalDate, getLocalToday, parseLocalDate } from './calendar';

/**
 * Generates natural-looking planned commit counts across a date range.
 * Respects `onlyEmptyCells` so days with existing GitHub contributions stay untouched by default.
 * When `rangeStart`/`rangeEnd` (the visible grid range) are given, the range is clamped to them,
 * so dates outside the grid never produce draft entries.
 */
export function generateAutoFillDraft(params: {
  config: AutoFillConfig;
  fetchedDays: Record<string, DayContribution>;
  currentDraft: Record<string, number>;
  onlyEmptyCells: boolean;
  rangeStart?: string;
  rangeEnd?: string;
}): Record<string, number> {
  const { config, fetchedDays, currentDraft, onlyEmptyCells, rangeStart, rangeEnd } = params;
  const todayStr = getLocalToday();

  const requestedStart = config.fromDate <= config.toDate ? config.fromDate : config.toDate;
  const requestedEnd = config.fromDate <= config.toDate ? config.toDate : config.fromDate;
  const clampedStart =
    rangeStart !== undefined && requestedStart < rangeStart ? rangeStart : requestedStart;
  const clampedEnd = rangeEnd !== undefined && requestedEnd > rangeEnd ? rangeEnd : requestedEnd;
  const startStr = clampedStart;
  const endStr = clampedEnd > todayStr ? todayStr : clampedEnd;

  if (startStr > endStr) {
    return currentDraft;
  }

  const minC = Math.max(1, Math.min(config.minCommits, config.maxCommits));
  const maxC = Math.max(minC, Math.max(config.minCommits, config.maxCommits));
  const baseProbability = Math.max(0, Math.min(100, config.densityPercent)) / 100;

  const nextDraft: Record<string, number> = { ...currentDraft };
  const start = parseLocalDate(startStr);
  const end = parseLocalDate(endStr);

  for (let cur = start; cur <= end; cur = addDays(cur, 1)) {
    const dateStr = formatLocalDate(cur);
    const existingCount = fetchedDays[dateStr]?.count ?? 0;

    if (onlyEmptyCells && existingCount > 0) {
      continue;
    }

    const dow = cur.getDay();
    const isWeekend = dow === 0 || dow === 6;
    const fillProb =
      config.reduceWeekends && isWeekend ? baseProbability * 0.45 : baseProbability;

    if (Math.random() <= fillProb) {
      // Bias slightly toward smaller counts (power 1.35) so green shades vary naturally
      const r = Math.pow(Math.random(), 1.35);
      const count = minC + Math.floor(r * (maxC - minC + 1));
      nextDraft[dateStr] = Math.min(maxC, count);
    }
  }

  return nextDraft;
}
