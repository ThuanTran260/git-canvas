import {
  AuthMode,
  DayContribution,
  GitHubAccountStatus,
  PreviewResponse,
  RepoStatus,
  YearOption,
} from '../types/contribution';
import { TransportError } from './api';
import { getRangeForYear } from './calendar';

const NO_DAYS: Record<string, DayContribution> = {};

/** Dates the "only empty cells" lock protects, based on fetched contribution data. */
function lockedDatesFrom(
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

/** Fetched contribution data, but only if it belongs to the selected username and year. */
export function matchedSyncFrom<T extends { username: string; year: string }>(
  sync: T | null,
  username: string,
  year: string
): T | null {
  return syncMatches(sync, username, year) ? sync : null;
}

/**
 * Everything the "only empty cells" lock derives from fetched data. `lockUnverified` means the
 * lock is on but has no matching data, so preview and auto-fill must be blocked.
 */
export function contributionLockFrom<
  T extends { username: string; year: string; days: Record<string, DayContribution> },
>(sync: T | null, username: string, year: string, onlyEmptyCells: boolean) {
  const matchedSync = matchedSyncFrom(sync, username, year);
  const fetchedDays = matchedSync?.days ?? NO_DAYS;
  return {
    matchedSync,
    lockUnverified: onlyEmptyCells && matchedSync === null,
    fetchedDays,
    lockedDates: lockedDatesFrom(fetchedDays, onlyEmptyCells),
  };
}

/** The part of a draft that is inside the selected range and not locked. */
export function visiblePlanFrom(
  draft: Record<string, number>,
  lockedDates: Set<string>,
  year: YearOption
): Array<{ date: string; count: number }> {
  const { rangeStart, rangeEnd } = getRangeForYear(year);
  return plannedEntriesFrom(draft, lockedDates).filter(
    (entry) => entry.date >= rangeStart && entry.date <= rangeEnd
  );
}

export function draftFrom(
  entries: Array<{ date: string; count: number }>
): Record<string, number> {
  return Object.fromEntries(entries.map((entry) => [entry.date, entry.count]));
}

/** Paint one cell while idle. Returns the same object when the stroke changes nothing. */
export function paintCell(
  draft: Record<string, number>,
  date: string,
  brushCount: number,
  busy: boolean
): Record<string, number> {
  return busy ? draft : applyBrush(draft, date, brushCount);
}

/** Set one cell to the brush count. Returns the same object when nothing changes. */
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

/** True when auto-fill would not change any cell the user can see. */
export function autoFillChangedNothing(
  current: Record<string, number>,
  next: Record<string, number>,
  lockedDates: Set<string>,
  year: YearOption
): boolean {
  const visible = (draft: Record<string, number>) =>
    draftFrom(visiblePlanFrom(draft, lockedDates, year));
  return draftsEqual(visible(current), visible(next));
}

/** Identity of everything a dry-run preview was built from. */
export function previewInputKeyFrom(inputs: {
  entries: Array<{ date: string; count: number }>;
  startHour: number;
  endHour: number;
  messageTemplates: string[];
  repoPath: string;
  lockUnverified: boolean;
}): string {
  return JSON.stringify([
    inputs.entries,
    inputs.startHour,
    inputs.endHour,
    inputs.messageTemplates,
    inputs.repoPath,
    inputs.lockUnverified,
  ]);
}

/** Lets an async reply detect that it was superseded while in flight. */
export function createVersionGuard() {
  let version = 0;
  return {
    invalidate(): void {
      version += 1;
    },
    /** Returns a check that turns false after the next `invalidate`. */
    capture(): () => boolean {
      const captured = version;
      return () => captured === version;
    },
  };
}

/** Drop a value that belongs to a repository other than the bound one. */
export function keepForRepo<T extends { repoPath: string }>(
  value: T | null,
  repoPath: string
): T | null {
  return value?.repoPath === repoPath ? value : null;
}

/** A large-batch confirmation only counts for the exact preview that was ticked. */
export function isLargeBatchConfirmed(
  confirmed: PreviewResponse | null,
  preview: PreviewResponse | null
): boolean {
  return preview !== null && confirmed === preview;
}

function loginOf(account: GitHubAccountStatus | null): string | null {
  return account?.authenticated ? account.login : null;
}

/** The boot-time contribution fetch, or null when it must not run. */
export function bootFetchRequest(account: GitHubAccountStatus | null, userInteracted: boolean) {
  const login = loginOf(account);
  if (!login || userInteracted) return null;
  return {
    targetUsername: login,
    targetYear: 'last-year',
    targetAuthMode: 'gh' as const,
    targetToken: '',
    notifySuccess: false,
    // An automatic fetch must not overwrite the username the user saved
    persistUsername: false,
  };
}

/** Auth mode and username defaults to apply after a startup load. */
export function startupIdentity(params: {
  identityTouched: boolean;
  savedUsername: string;
  /** Account returned by this load, null if this load did not fetch one */
  freshAccount: GitHubAccountStatus | null;
  knownAccount: GitHubAccountStatus | null;
}): { authMode?: AuthMode; username?: string } {
  const result: { authMode?: AuthMode; username?: string } = {};
  if (params.identityTouched) return result;
  if (params.freshAccount) {
    result.authMode = loginOf(params.freshAccount) ? 'gh' : 'public';
  }
  const username = params.savedUsername.trim() || loginOf(params.knownAccount);
  if (username) {
    result.username = username;
  }
  return result;
}

/** Ignore the outcome of a load whose data another load has already applied. */
export function settleStartupPart<T>(
  result: PromiseSettledResult<T>,
  alreadyLoaded: boolean
): { value: T | null; failure: { reason: unknown } | null } {
  if (alreadyLoaded) return { value: null, failure: null };
  return result.status === 'fulfilled'
    ? { value: result.value, failure: null }
    : { value: null, failure: { reason: result.reason } };
}

/** A form field shows the user's unsaved edit, otherwise the latest saved value. */
export function formValue(draft: string | null, saved: string): string {
  return draft ?? saved;
}

export function isRepoPathUnbound(repoPath: string, boundRepoPath: string): boolean {
  return repoPath.trim() !== boundRepoPath.trim();
}

/** Author saves write to the bound repository, so an unbound path must block them. */
export function isAuthorSaveDisabled(params: {
  busy: boolean;
  isGitRepo: boolean;
  repoPath: string;
  boundRepoPath: string;
}): boolean {
  return (
    params.busy ||
    !params.isGitRepo ||
    isRepoPathUnbound(params.repoPath, params.boundRepoPath)
  );
}

/** True while the status that was on screen when an operation was lost is still shown. */
export function isStatusUnconfirmed(
  staleStatus: RepoStatus | null,
  currentStatus: RepoStatus | null
): boolean {
  return staleStatus !== null && staleStatus === currentStatus;
}

/**
 * After a failed execute or undo: if the outcome is unknown, drop the preview and reload the
 * repository status before the caller releases the action again. A failed reload leaves the
 * status marked unconfirmed, which keeps both actions blocked.
 */
export async function recoverFailedMutation(
  error: unknown,
  effects: {
    clearPreview: () => void;
    markStatusUnconfirmed: () => void;
    reloadStatus: () => Promise<void>;
  }
): Promise<void> {
  if (!(error instanceof TransportError)) return;
  effects.clearPreview();
  effects.markStatusUnconfirmed();
  // The caller reports the original error; a reload failure shows up as the blocked state
  await effects.reloadStatus().catch(() => {});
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
