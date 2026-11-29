import { DayContribution, RepoStatus } from '../types/contribution';

/** Dates the "only empty cells" lock protects, based on fetched contribution data. */
export function lockedDatesFrom(
  days: Record<string, DayContribution>,
  onlyEmptyCells: boolean
): Set<string> {
  if (!onlyEmptyCells) return new Set();
  return new Set(
    Object.values(days)
      .filter((day) => day.count > 0)
      .map((day) => day.date)
  );
}

/** Draft entries that will actually be committed, sorted by date. */
export function plannedEntriesFrom(
  draft: Record<string, number>,
  lockedDates: Set<string>
): Array<{ date: string; count: number }> {
  return Object.entries(draft)
    .filter(([date, count]) => count > 0 && !lockedDates.has(date))
    .map(([date, count]) => ({ date, count }))
    .sort((a, b) => a.date.localeCompare(b.date));
}

/** True when fetched contribution data belongs to the selected username and year. */
export function syncMatches(
  sync: { username: string; year: string } | null,
  username: string,
  year: string
): boolean {
  return (
    sync !== null &&
    sync.year === year &&
    sync.username.toLowerCase() === username.trim().toLowerCase()
  );
}

/** Paint one cell. Returns the same object when the stroke changes nothing. */
export function applyBrush(
  draft: Record<string, number>,
  date: string,
  brushCount: number
): Record<string, number> {
  const next = Math.max(0, brushCount);
  if ((draft[date] ?? 0) === next) return draft;
  if (next === 0) {
    const copy = { ...draft };
    delete copy[date];
    return copy;
  }
  return { ...draft, [date]: next };
}

export function draftsEqual(a: Record<string, number>, b: Record<string, number>): boolean {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((key) => a[key] === b[key]);
}

/** True when the latest batch has (at least partly) reached the upstream branch. */
export function isBatchPushed(status: RepoStatus | null): boolean {
  if (!status?.latestBatch || !status.hasUpstream) return false;
  return status.aheadCount < status.latestBatch.commitCount;
}

export type ScheduleValidation =
  | { ok: true; startHour: number; endHour: number; messageTemplates: string[] }
  | { ok: false; error: string };

function parseHour(text: string): number | null {
  if (!/^\d{1,2}$/.test(text.trim())) return null;
  const hour = Number(text);
  return hour <= 23 ? hour : null;
}

/** Validate the commit window and message templates exactly as typed in the settings form. */
export function validateSchedule(
  startText: string,
  endText: string,
  templatesText: string
): ScheduleValidation {
  const startHour = parseHour(startText);
  const endHour = parseHour(endText);
  if (startHour === null || endHour === null) {
    return { ok: false, error: 'Giờ phải là số nguyên từ 0 đến 23.' };
  }
  if (endHour < startHour) {
    return { ok: false, error: 'Giờ kết thúc không được nhỏ hơn giờ bắt đầu.' };
  }
  const messageTemplates = templatesText
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  if (messageTemplates.length === 0) {
    return { ok: false, error: 'Cần nhập ít nhất một mẫu commit message.' };
  }
  return { ok: true, startHour, endHour, messageTemplates };
}
