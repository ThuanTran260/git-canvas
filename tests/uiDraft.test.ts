import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { CommitPreviewPanel } from '../src/components/CommitPreviewPanel.js';
import { RepoStatusPanel } from '../src/components/RepoStatusPanel.js';
import { SettingsDrawer } from '../src/components/SettingsDrawer.js';
import type { BatchRecord, DayContribution, RepoStatus } from '../src/types/contribution.js';
import { buildCalendarGrid } from '../src/utils/calendar.js';
import {
  applyBrush,
  draftsEqual,
  isBatchPushed,
  lockedDatesFrom,
  plannedEntriesFrom,
  syncMatches,
  validateSchedule,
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
    const planFor = (days: Record<string, DayContribution>) =>
      plannedEntriesFrom(draft, lockedDatesFrom(days, true));

    const staleDays = syncMatches(stale, 'octocat', '2025') ? stale.days : {};
    const grid = buildCalendarGrid({
      year: '2025',
      fetchedDays: staleDays,
      draftCounts: draft,
      onlyEmptyCells: true,
    });
    const cell = grid.weeks.flat().find((c) => c.date === '2025-03-03');
    assert.equal(cell?.locked, false);
    assert.equal(cell?.existingCount, 0);
    assert.deepEqual(planFor(staleDays), [{ date: '2025-03-03', count: 2 }]);

    // Once matching data arrives the same draft entry is locked out
    assert.deepEqual(planFor(stale.days), []);
    // With the toggle off nothing is locked
    assert.equal(lockedDatesFrom(stale.days, false).size, 0);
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

  function renderPreviewPanel(status: RepoStatus, lastCreatedBatch: BatchRecord | null = null) {
    return renderToStaticMarkup(
      createElement(CommitPreviewPanel, {
        plannedDayCount: 0,
        plannedCommitTotal: 0,
        preview: null,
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
