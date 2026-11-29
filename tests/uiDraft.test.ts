import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { CommitPreviewPanel } from '../src/components/CommitPreviewPanel.js';
import { RepoStatusPanel } from '../src/components/RepoStatusPanel.js';
import { SettingsDrawer } from '../src/components/SettingsDrawer.js';
import type {
  BatchRecord,
  DayContribution,
  GitHubAccountStatus,
  PreviewResponse,
  RepoStatus,
} from '../src/types/contribution.js';
import { buildCalendarGrid } from '../src/utils/calendar.js';
import { apiJson } from '../src/utils/api.js';
import {
  applyBrush,
  autoFillChangedNothing,
  bootFetchRequest,
  contributionLockFrom,
  createVersionGuard,
  draftsEqual,
  formValue,
  isAuthorSaveDisabled,
  isBatchPushed,
  isLargeBatchConfirmed,
  isRepoPathUnbound,
  isStatusUnconfirmed,
  keepForRepo,
  matchedSyncFrom,
  paintCell,
  plannedEntriesFrom,
  previewInputKeyFrom,
  recoverFailedMutation,
  settleStartupPart,
  startupIdentity,
  syncMatches,
  validateSchedule,
  visiblePlanFrom,
} from '../src/utils/draft.js';

const noop = () => {};
const asyncNoop = async () => {};

function day(date: string, count: number): DayContribution {
  return { date, count, level: count > 0 ? 1 : 0 };
}

function batch(overrides: Partial<BatchRecord> = {}): BatchRecord {
  return {
    id: 'b1',
    repoPath: 'C:\\Repo',
    branchName: 'main',
    beforeHeadSha: 'aaa',
    afterHeadSha: 'bbb',
    commitCount: 3,
    createdAt: '2026-01-10T10:00:00Z',
    firstDate: '2026-01-10',
    lastDate: '2026-01-10',
    ...overrides,
  };
}

function repoStatus(overrides: Partial<RepoStatus> = {}): RepoStatus {
  return {
    repoPath: 'C:\\Repo',
    exists: true,
    isGitRepo: true,
    branch: 'main',
    isDetachedHead: false,
    headSha: 'bbb',
    authorName: 'Octo',
    authorEmail: 'octo@example.com',
    remoteUrl: 'https://github.com/octo/repo.git',
    remoteRepoLabel: 'octo/repo',
    aheadCount: 3,
    behindCount: 0,
    hasUpstream: true,
    isWorkingTreeClean: true,
    trackedFileCount: 0,
    totalCommitCount: 10,
    latestBatch: batch(),
    ...overrides,
  };
}

/** Return the opening tag of the first <button> whose inner markup contains `label`. */
function buttonTag(html: string, label: string): string {
  const match = [...html.matchAll(/<button\b([^>]*)>([\s\S]*?)<\/button>/g)].find((m) =>
    m[2].includes(label)
  );
  assert.ok(match, `Expected a button labelled "${label}"`);
  return match[1];
}

const isDisabled = (attrs: string) => /\sdisabled=""/.test(attrs);

function previewOf(totalCommits: number): PreviewResponse {
  return { totalCommits, exceedsSafeThreshold: false, threshold: 500, commits: [] };
}

function account(login: string | null): GitHubAccountStatus {
  return {
    ghInstalled: true,
    authenticated: login !== null,
    login,
    name: null,
    avatarUrl: null,
    htmlUrl: null,
    userId: null,
    noreplyEmail: null,
    verifiedEmails: [],
    emailScopeMissing: false,
    error: null,
  };
}

/** Run real `apiJson` against a stubbed fetch and return the error it throws. */
async function apiFailure(reply: () => Promise<Response>): Promise<unknown> {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL) =>
    String(input) === '/api/session'
      ? new Response(JSON.stringify({ token: 'sess_ui' }))
      : reply()) as typeof globalThis.fetch;
  try {
    await apiJson('/api/commits/execute', { method: 'POST', body: '{}' });
  } catch (err) {
    return err;
  } finally {
    globalThis.fetch = originalFetch;
  }
  assert.fail('Expected apiJson to reject');
}

describe('draft planning and contribution lock', () => {
  it('locked dates are excluded from planned entries', () => {
    const entries = plannedEntriesFrom(
      { '2026-01-12': 2, '2026-01-10': 3, '2026-01-11': 5, '2026-01-13': 0 },
      new Set(['2026-01-11'])
    );
    assert.deepEqual(entries, [
      { date: '2026-01-10', count: 3 },
      { date: '2026-01-12', count: 2 },
    ]);
  });

  it('syncResult for other year does not match', () => {
    const sync = { username: 'octocat', year: 'last-year' };
    assert.equal(syncMatches(sync, 'octocat', 'last-year'), true);
    assert.equal(syncMatches(sync, 'octocat', '2025'), false);
  });

  it('syncResult for other username does not match', () => {
    const sync = { username: 'octocat', year: '2025' };
    assert.equal(syncMatches(sync, 'hubot', '2025'), false);
    assert.equal(syncMatches(sync, '', '2025'), false);
    assert.equal(syncMatches(null, 'octocat', '2025'), false);
    // GitHub logins are case-insensitive
    assert.equal(syncMatches(sync, ' OctoCat ', '2025'), true);
  });

  it('stale sync data never locks or unlocks cells of the newly selected year', () => {
    const stale = {
      username: 'octocat',
      year: 'last-year',
      days: { '2025-03-03': day('2025-03-03', 4) },
    };
    const draft = { '2025-03-03': 2 };

    // Exactly what App derives after the user switches to 2025 while old data is still held
    const lock = contributionLockFrom(stale, 'octocat', '2025', true);
    assert.equal(lock.matchedSync, null);
    assert.equal(lock.lockUnverified, true);
    assert.equal(lock.lockedDates.size, 0);
    const grid = buildCalendarGrid({
      year: '2025',
      fetchedDays: lock.fetchedDays,
      draftCounts: draft,
      onlyEmptyCells: true,
    });
    const cell = grid.weeks.flat().find((c) => c.date === '2025-03-03');
    assert.equal(cell?.locked, false);
    assert.equal(cell?.existingCount, 0);
    assert.deepEqual(visiblePlanFrom(draft, lock.lockedDates, '2025'), [
      { date: '2025-03-03', count: 2 },
    ]);

    // Once data for the selected year arrives the same draft entry is locked out
    const fresh = contributionLockFrom({ ...stale, year: '2025' }, 'octocat', '2025', true);
    assert.equal(fresh.lockUnverified, false);
    assert.deepEqual(visiblePlanFrom(draft, fresh.lockedDates, '2025'), []);

    // With the toggle off nothing is locked and nothing is blocked
    const off = contributionLockFrom(stale, 'octocat', '2025', false);
    assert.equal(off.lockUnverified, false);
    assert.equal(off.lockedDates.size, 0);
  });

  it('returns fetched data only for the selected username and year', () => {
    const sync = { username: 'octocat', year: '2025' };
    assert.equal(matchedSyncFrom(sync, 'octocat', '2025'), sync);
    assert.equal(matchedSyncFrom(sync, 'hubot', '2025'), null);
    assert.equal(matchedSyncFrom(sync, 'octocat', '2024'), null);
    assert.equal(matchedSyncFrom(null, 'octocat', '2025'), null);
  });

  it('plans only entries inside the selected year', () => {
    assert.deepEqual(
      visiblePlanFrom({ '2024-12-31': 1, '2025-01-01': 2, '2026-01-01': 3 }, new Set(), '2025'),
      [{ date: '2025-01-01', count: 2 }]
    );
  });

  it('ignores paint strokes while a repository operation is running', () => {
    const draft = { '2026-01-10': 3 };
    assert.equal(paintCell(draft, '2026-01-11', 6, true), draft);
    assert.deepEqual(paintCell(draft, '2026-01-11', 6, false), {
      '2026-01-10': 3,
      '2026-01-11': 6,
    });
  });

  it('reports auto-fill as unchanged when no visible cell differs', () => {
    const locked = new Set(['2025-03-03']);
    const current = { '2025-03-01': 2 };
    const unchanged = (next: Record<string, number>) =>
      autoFillChangedNothing(current, next, locked, '2025');
    assert.equal(unchanged({ '2025-03-01': 2 }), true);
    // Only a locked day and a day outside the range differ
    assert.equal(unchanged({ '2025-03-01': 2, '2025-03-03': 5, '2019-01-01': 5 }), true);
    assert.equal(unchanged({ '2025-03-01': 2, '2025-03-02': 1 }), false);
    assert.equal(unchanged({ '2025-03-01': 4 }), false);
  });

  it('a paint stroke that changes nothing keeps the same draft object', () => {
    const draft = { '2026-01-10': 3 };
    assert.equal(applyBrush(draft, '2026-01-10', 3), draft);
    assert.equal(applyBrush(draft, '2026-01-11', 0), draft);
    assert.deepEqual(applyBrush(draft, '2026-01-11', 6), { '2026-01-10': 3, '2026-01-11': 6 });
    assert.deepEqual(applyBrush(draft, '2026-01-10', 0), {});
    assert.deepEqual(draft, { '2026-01-10': 3 });
  });

  it('detects whether two drafts are identical', () => {
    assert.equal(draftsEqual({ a: 1, b: 2 }, { b: 2, a: 1 }), true);
    assert.equal(draftsEqual({ a: 1 }, { a: 2 }), false);
    assert.equal(draftsEqual({ a: 1 }, { a: 1, b: 1 }), false);
    assert.equal(draftsEqual({}, {}), true);
  });
});

describe('commit window validation', () => {
  it('accepts integer hours and trims non-empty templates', () => {
    assert.deepEqual(validateSchedule('9', '22', ' a \n\n b '), {
      ok: true,
      startHour: 9,
      endHour: 22,
      messageTemplates: ['a', 'b'],
    });
  });

  it('rejects empty, fractional and out-of-range hours', () => {
    for (const [start, end] of [
      ['', '22'],
      ['9', ''],
      ['9.5', '22'],
      ['-1', '22'],
      ['9', '24'],
    ]) {
      const result = validateSchedule(start, end, 'a');
      assert.equal(result.ok, false, `${start}-${end} must be rejected`);
      assert.match(result.ok ? '' : result.error, /số nguyên từ 0 đến 23/);
    }
  });

  it('rejects an end hour before the start hour and blank templates', () => {
    const reversed = validateSchedule('20', '9', 'a');
    assert.match(reversed.ok ? '' : reversed.error, /Giờ kết thúc/);
    const blank = validateSchedule('9', '22', ' \n ');
    assert.match(blank.ok ? '' : blank.error, /ít nhất một mẫu/);
  });
});

describe('push and undo guards', () => {
  it('treats a batch as pushed once fewer commits are ahead than it created', () => {
    assert.equal(isBatchPushed(repoStatus({ aheadCount: 3 })), false);
    assert.equal(isBatchPushed(repoStatus({ aheadCount: 2 })), true);
    assert.equal(isBatchPushed(repoStatus({ aheadCount: 0, hasUpstream: false })), false);
    assert.equal(isBatchPushed(repoStatus({ latestBatch: null })), false);
    assert.equal(isBatchPushed(null), false);
  });

  function renderPreviewPanel(
    status: RepoStatus,
    lastCreatedBatch: BatchRecord | null = null,
    extra: { preview?: PreviewResponse; statusUnconfirmed?: boolean } = {}
  ) {
    return renderToStaticMarkup(
      createElement(CommitPreviewPanel, {
        plannedDayCount: 0,
        plannedCommitTotal: 0,
        preview: extra.preview ?? null,
        statusUnconfirmed: extra.statusUnconfirmed ?? false,
        onReloadStatus: asyncNoop,
        status,
        lastCreatedBatch,
        busy: false,
        onOpenSettings: noop,
        onNotify: noop,
        onGeneratePreview: asyncNoop,
        onExecute: asyncNoop,
        onUndoLastBatch: asyncNoop,
      })
    );
  }

  it('disables hold-to-undo with an explanation when the batch is already pushed', () => {
    const unpushed = buttonTag(renderPreviewPanel(repoStatus()), 'Giữ để Undo');
    assert.equal(isDisabled(unpushed), false);

    const pushed = buttonTag(renderPreviewPanel(repoStatus({ aheadCount: 0 })), 'Giữ để Undo');
    assert.equal(isDisabled(pushed), true);
    assert.match(pushed, /đã được push lên remote; không thể hoàn tác/);
  });

  it('blocks execute and undo until an unconfirmed status is reloaded', () => {
    const preview = previewOf(1);
    const ready = renderPreviewPanel(repoStatus(), null, { preview });
    assert.equal(isDisabled(buttonTag(ready, 'Tạo Empty Commits')), false);
    assert.equal(isDisabled(buttonTag(ready, 'Giữ để Undo')), false);
    assert.doesNotMatch(ready, /Tải lại trạng thái/);

    const blocked = renderPreviewPanel(repoStatus(), null, { preview, statusUnconfirmed: true });
    assert.equal(isDisabled(buttonTag(blocked, 'Tạo Empty Commits')), true);
    assert.equal(isDisabled(buttonTag(blocked, 'Giữ để Undo')), true);
    assert.equal(isDisabled(buttonTag(blocked, 'Tải lại trạng thái')), false);
  });

  it('shows the first-push commands on two lines without &&', () => {
    const html = renderPreviewPanel(repoStatus({ remoteUrl: null }), batch());
    assert.doesNotMatch(html, /&amp;&amp;/);
    assert.match(html, /<div>git remote add origin &lt;URL_REPO_CUA_BAN&gt;<\/div>/);
    assert.match(html, /<div>git push -u origin main<\/div>/);
  });

  function renderRepoPanel(status: RepoStatus) {
    return renderToStaticMarkup(
      createElement(RepoStatusPanel, {
        status,
        account: null,
        repos: [],
        reposLoading: false,
        busy: false,
        pushing: false,
        pushJustSucceeded: false,
        syncLoading: false,
        onSetRemoteOrigin: asyncNoop,
        onPushRepo: asyncNoop,
        onFetchGraph: noop,
        onRefreshRepos: noop,
        onOpenSettings: noop,
      })
    );
  }

  it('disables Push while the local branch is behind the remote', () => {
    assert.equal(isDisabled(buttonTag(renderRepoPanel(repoStatus()), 'Giữ để Push')), false);
    const behind = buttonTag(renderRepoPanel(repoStatus({ behindCount: 2 })), 'Giữ để Push');
    assert.equal(isDisabled(behind), true);
  });
});

describe('settings drawer save guards', () => {
  function renderDrawer(configLoaded: boolean) {
    return renderToStaticMarkup(
      createElement(SettingsDrawer, {
        open: true,
        onClose: noop,
        config: {
          repoPath: 'C:\\Repo',
          githubUsername: '',
          startHour: 9,
          endHour: 22,
          messageTemplates: ['a'],
        },
        configLoaded,
        onRetryLoad: noop,
        status: repoStatus(),
        account: null,
        repos: [],
        reposLoading: false,
        reposError: null,
        busy: false,
        onSaveConfig: asyncNoop,
        onInitRepo: asyncNoop,
        onUpdateAuthor: asyncNoop,
        onRefreshRepos: noop,
      })
    );
  }

  it('disables every config save until the config has loaded', () => {
    const labels = ['Gắn Repo này', 'Khởi tạo Repo mới', 'Lưu khung giờ'];
    const unloaded = renderDrawer(false);
    for (const label of labels) {
      assert.equal(isDisabled(buttonTag(unloaded, label)), true, `${label} must be disabled`);
    }
    assert.match(unloaded, /Thử lại/);

    const loaded = renderDrawer(true);
    for (const label of labels) {
      assert.equal(isDisabled(buttonTag(loaded, label)), false, `${label} must be enabled`);
    }
  });
});

describe('execute and undo failure recovery', () => {
  function recordingEffects(reload: () => Promise<void> = asyncNoop) {
    const calls: string[] = [];
    return {
      calls,
      effects: {
        clearPreview: () => calls.push('clearPreview'),
        markStatusUnconfirmed: () => calls.push('markStatusUnconfirmed'),
        reloadStatus: () => {
          calls.push('reloadStatus');
          return reload();
        },
      },
    };
  }

  for (const [label, failure] of [
    ['timeout', () => new DOMException('timed out', 'TimeoutError')],
    ['network error', () => new TypeError('Failed to fetch')],
  ] as const) {
    it(`clears the preview and reloads status after a ${label}`, async () => {
      const error = await apiFailure(async () => {
        throw failure();
      });
      const { calls, effects } = recordingEffects();
      await recoverFailedMutation(error, effects);
      assert.deepEqual(calls, ['clearPreview', 'markStatusUnconfirmed', 'reloadStatus']);
    });
  }

  it('leaves the preview alone when the server answered with an error', async () => {
    const error = await apiFailure(
      async () => new Response(JSON.stringify({ error: 'Repo bẩn' }), { status: 400 })
    );
    const { calls, effects } = recordingEffects();
    await recoverFailedMutation(error, effects);
    assert.deepEqual(calls, []);
  });

  it('does not settle before the status reload does, and tolerates a failed reload', async () => {
    const error = await apiFailure(async () => {
      throw new TypeError('Failed to fetch');
    });
    let failReload: (err: Error) => void = noop;
    const { effects } = recordingEffects(
      () => new Promise<void>((_resolve, reject) => (failReload = reject))
    );
    let settled = false;
    const recovery = recoverFailedMutation(error, effects).then(() => {
      settled = true;
    });
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(settled, false);

    failReload(new Error('server down'));
    await recovery; // the original failure is what gets reported, not the reload one
    assert.equal(settled, true);
  });

  it('keeps the status unconfirmed until a new status object replaces the stale one', () => {
    const stale = repoStatus();
    assert.equal(isStatusUnconfirmed(null, stale), false);
    assert.equal(isStatusUnconfirmed(stale, stale), true);
    assert.equal(isStatusUnconfirmed(stale, { ...stale }), false);
  });
});

describe('stale state decisions', () => {
  it('changes the preview key whenever an input of the preview changes', () => {
    const base = {
      entries: [{ date: '2026-01-10', count: 1 }],
      startHour: 9,
      endHour: 22,
      messageTemplates: ['a'],
      repoPath: 'C:\\Repo',
      lockUnverified: false,
    };
    const key = previewInputKeyFrom(base);
    assert.equal(previewInputKeyFrom({ ...base, entries: [...base.entries] }), key);
    for (const change of [
      { entries: [{ date: '2026-01-10', count: 2 }] },
      { startHour: 10 },
      { endHour: 21 },
      { messageTemplates: ['b'] },
      { repoPath: 'C:\\Other' },
      { lockUnverified: true },
    ]) {
      assert.notEqual(previewInputKeyFrom({ ...base, ...change }), key, JSON.stringify(change));
    }
  });

  it('drops replies captured before the latest invalidation', () => {
    const guard = createVersionGuard();
    const first = guard.capture();
    assert.equal(first(), true);
    guard.invalidate();
    const second = guard.capture();
    assert.equal(first(), false);
    assert.equal(second(), true);
  });

  it('forgets the created batch once another repository is bound', () => {
    const created = { repoPath: 'C:\\Repo', batch: batch() };
    assert.equal(keepForRepo(created, 'C:\\Repo'), created);
    assert.equal(keepForRepo(created, 'C:\\Other'), null);
    assert.equal(keepForRepo(null, 'C:\\Repo'), null);
  });

  it('ties the large-batch confirmation to one preview', () => {
    const confirmed = previewOf(600);
    assert.equal(isLargeBatchConfirmed(confirmed, confirmed), true);
    assert.equal(isLargeBatchConfirmed(confirmed, previewOf(600)), false);
    assert.equal(isLargeBatchConfirmed(null, null), false);
    assert.equal(isLargeBatchConfirmed(confirmed, null), false);
  });
});

describe('startup decisions', () => {
  it('auto-fetches at boot without persisting the username', () => {
    assert.deepEqual(bootFetchRequest(account('octocat'), false), {
      targetUsername: 'octocat',
      targetYear: 'last-year',
      targetAuthMode: 'gh',
      targetToken: '',
      notifySuccess: false,
      persistUsername: false,
    });
  });

  it('skips the boot auto-fetch after user interaction or without a gh login', () => {
    assert.equal(bootFetchRequest(account('octocat'), true), null);
    assert.equal(bootFetchRequest(account(null), false), null);
    assert.equal(bootFetchRequest(null, false), null);
  });

  it('applies identity defaults only while the user has not chosen one', () => {
    const base = {
      identityTouched: false,
      savedUsername: ' saved ',
      freshAccount: account('octocat'),
      knownAccount: account('octocat'),
    };
    assert.deepEqual(startupIdentity(base), { authMode: 'gh', username: 'saved' });
    assert.deepEqual(startupIdentity({ ...base, savedUsername: '' }), {
      authMode: 'gh',
      username: 'octocat',
    });
    assert.deepEqual(
      startupIdentity({ ...base, freshAccount: account(null), knownAccount: account(null) }),
      { authMode: 'public', username: 'saved' }
    );
    // A retry that only reloaded the config must not touch the auth mode
    assert.deepEqual(startupIdentity({ ...base, freshAccount: null }), { username: 'saved' });
    assert.deepEqual(startupIdentity({ ...base, identityTouched: true }), {});
  });

  it('never lets a slower load overwrite or report on data that is already loaded', () => {
    const ok: PromiseSettledResult<string> = { status: 'fulfilled', value: 'new' };
    const failed: PromiseSettledResult<string> = { status: 'rejected', reason: 'boom' };
    assert.deepEqual(settleStartupPart(ok, false), { value: 'new', failure: null });
    assert.deepEqual(settleStartupPart(ok, true), { value: null, failure: null });
    assert.deepEqual(settleStartupPart(failed, false), { value: null, failure: { reason: 'boom' } });
    assert.deepEqual(settleStartupPart(failed, true), { value: null, failure: null });
  });
});

describe('settings form decisions', () => {
  it('follows the saved value until the user edits a field', () => {
    assert.equal(formValue(null, 'saved'), 'saved');
    assert.equal(formValue('typing', 'refreshed'), 'typing');
    assert.equal(formValue('', 'refreshed'), '');
  });

  it('blocks author saves while the edited path is not the bound repository', () => {
    const base = {
      busy: false,
      isGitRepo: true,
      repoPath: 'C:\\Repo',
      boundRepoPath: 'C:\\Repo',
    };
    assert.equal(isAuthorSaveDisabled(base), false);
    assert.equal(isAuthorSaveDisabled({ ...base, repoPath: ' C:\\Repo ' }), false);
    assert.equal(isAuthorSaveDisabled({ ...base, repoPath: 'C:\\Other' }), true);
    assert.equal(isAuthorSaveDisabled({ ...base, busy: true }), true);
    assert.equal(isAuthorSaveDisabled({ ...base, isGitRepo: false }), true);
    assert.equal(isRepoPathUnbound('C:\\Other', 'C:\\Repo'), true);
  });
});
