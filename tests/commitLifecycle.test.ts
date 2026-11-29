import assert from 'node:assert/strict';
import { type ChildProcess, execFileSync } from 'node:child_process';
import diagnosticsChannel from 'node:diagnostics_channel';
import fs from 'node:fs';
import fsPromises from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { after, describe, it } from 'node:test';

import {
  buildCommitPlan,
  executeCommitPlan,
  getRepoStatus,
  initDedicatedRepo,
  pushDedicatedRepo,
  undoLastBatch,
  updateLocalAuthor,
  validatePlannedCommit,
} from '../server/services/gitService.js';
import {
  appendBatch,
  configureStoragePaths,
  readHistory,
  resetStoragePaths,
} from '../server/services/storageService.js';

// Space and a Vietnamese character: every git spawn must cope with such paths.
const sandbox = fs.mkdtempSync(path.join(os.tmpdir(), 'gcf lifecycle ữ-'));
const fakeHome = path.join(sandbox, 'home');
const emptyGitConfig = path.join(sandbox, 'empty.gitconfig');
const historyFile = path.join(sandbox, 'history.json');
fs.mkdirSync(fakeHome);
fs.writeFileSync(emptyGitConfig, '', 'utf8');

// os.tmpdir() lives under the real %USERPROFILE%\AppData, which validateSafeRepoPath blocks.
process.env.USERPROFILE = fakeHome;
process.env.HOME = fakeHome;
process.env.GIT_CONFIG_GLOBAL = emptyGitConfig;
process.env.GIT_CONFIG_NOSYSTEM = '1';
// Safety net: a broken guard must never reach the network from a test.
process.env.GIT_ALLOW_PROTOCOL = 'file';
configureStoragePaths({ historyFile, configFile: path.join(sandbox, 'config.json') });

after(() => {
  resetStoragePaths();
  fs.rmSync(sandbox, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
});

const PUSHED_MESSAGE = 'Đợt commit này đã được push lên remote; không thể hoàn tác.';
const DEDICATED_REPO_MESSAGE =
  'Tool chỉ cho phép push repository trống chuyên dụng (không có file tracked, staged hay untracked). Phát hiện có file trong working tree nên đã từ chối push.';
const DEFAULT_TEMPLATE_RENDERED = 'chore: update activity log (2025-03-01)';

function git(cwd: string, ...args: string[]): string {
  return execFileSync('git', args, { cwd, encoding: 'utf8', windowsHide: true }).trim();
}

function headOrNull(cwd: string): string | null {
  try {
    return execFileSync('git', ['rev-parse', '--verify', '--quiet', 'HEAD'], {
      cwd,
      encoding: 'utf8',
      windowsHide: true,
    }).trim();
  } catch {
    return null;
  }
}

async function makeRepo(): Promise<string> {
  const dir = fs.mkdtempSync(path.join(sandbox, 'repo test ữ-'));
  await initDedicatedRepo(dir);
  await updateLocalAuthor(dir, 'Test Author', 'test@example.com');
  return dir;
}

function plan(entries: Array<{ date: string; count: number }>, messageTemplates = ['chore: {date}']) {
  return buildCommitPlan({ entries, startHour: 9, endHour: 17, messageTemplates });
}

const TWO_COMMITS = [{ date: '2025-03-01', count: 2 }];

async function historyFor(repoPath: string) {
  return (await readHistory()).filter((r) => path.resolve(r.repoPath) === path.resolve(repoPath));
}

describe('execute and undo lifecycle', () => {
  it('execute then undo on unborn repo restores unborn branch', async () => {
    const repo = await makeRepo();

    const first = await executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) });
    assert.equal(first.batch.beforeHeadSha, null);
    assert.equal(first.status.totalCommitCount, 2);
    assert.equal(headOrNull(repo), first.batch.afterHeadSha);

    const undone = await undoLastBatch(repo);
    assert.equal(undone.undoneBatch.id, first.batch.id);
    assert.equal(undone.status.headSha, null);
    assert.equal(undone.status.branch, 'main');
    assert.equal(headOrNull(repo), null);
    assert.deepEqual(await historyFor(repo), []);

    const again = await executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) });
    assert.equal(again.batch.beforeHeadSha, null);
    assert.equal(again.status.totalCommitCount, 2);
  });

  it('execute then undo with parent restores before SHA', async () => {
    const repo = await makeRepo();
    git(repo, 'commit', '--allow-empty', '-m', 'base');
    const base = headOrNull(repo);

    const result = await executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) });
    assert.equal(result.batch.beforeHeadSha, base);
    assert.notEqual(headOrNull(repo), base);

    await undoLastBatch(repo);
    assert.equal(headOrNull(repo), base);
    assert.deepEqual(await historyFor(repo), []);
  });

  it('undo refused when HEAD moved', async () => {
    const repo = await makeRepo();
    await executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) });
    git(repo, 'commit', '--allow-empty', '-m', 'manual work');
    const moved = headOrNull(repo);

    await assert.rejects(() => undoLastBatch(repo), /HEAD của repository đã thay đổi/);
    assert.equal(headOrNull(repo), moved);
    assert.equal((await historyFor(repo)).length, 1);
  });

  it('undo keeps a commit created between the HEAD check and the ref update', async (t) => {
    const repo = await makeRepo();
    git(repo, 'commit', '--allow-empty', '-m', 'base');
    await executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) });

    const realReadFile = fsPromises.readFile.bind(fsPromises) as typeof fsPromises.readFile;
    let historyReads = 0;
    let externalHead: string | null = null;
    t.mock.method(fsPromises, 'readFile', (async (...args: Parameters<typeof realReadFile>) => {
      if (String(args[0]) === historyFile) {
        historyReads += 1;
        // The second read happens after undo has already observed HEAD.
        if (historyReads === 2) {
          git(repo, 'commit', '--allow-empty', '-m', 'external commit');
          externalHead = headOrNull(repo);
        }
      }
      return realReadFile(...args);
    }) as typeof fsPromises.readFile);

    await assert.rejects(() => undoLastBatch(repo));
    assert.ok(externalHead, 'external commit should have been injected');
    assert.equal(headOrNull(repo), externalHead);
    assert.equal((await historyFor(repo)).length, 1);
  });

  it('undo refused after push', async () => {
    const repo = await makeRepo();
    const bare = fs.mkdtempSync(path.join(sandbox, 'bare ữ-'));
    git(sandbox, 'init', '--bare', '-b', 'main', bare);
    git(repo, 'remote', 'add', 'origin', bare);

    const result = await executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) });
    await pushDedicatedRepo(repo, { allowLocalRemoteForTest: true });

    await assert.rejects(() => undoLastBatch(repo), { message: PUSHED_MESSAGE });
    assert.equal(headOrNull(repo), result.batch.afterHeadSha);
    assert.equal((await historyFor(repo)).length, 1);
  });

  it('undo is allowed when the upstream does not contain the batch yet', async () => {
    const repo = await makeRepo();
    const bare = fs.mkdtempSync(path.join(sandbox, 'bare ữ-'));
    git(sandbox, 'init', '--bare', '-b', 'main', bare);
    git(repo, 'remote', 'add', 'origin', bare);
    git(repo, 'commit', '--allow-empty', '-m', 'base');
    await pushDedicatedRepo(repo, { allowLocalRemoteForTest: true });
    const base = headOrNull(repo);

    await executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) });
    await undoLastBatch(repo);
    assert.equal(headOrNull(repo), base);
  });

  it('undo is idempotent when HEAD already at before', async () => {
    const repo = await makeRepo();
    git(repo, 'commit', '--allow-empty', '-m', 'base');
    const base = headOrNull(repo) as string;
    const withParent = await executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) });
    git(repo, 'update-ref', 'refs/heads/main', base);

    const first = await undoLastBatch(repo);
    assert.equal(first.undoneBatch.id, withParent.batch.id);
    assert.equal(headOrNull(repo), base);
    assert.deepEqual(await historyFor(repo), []);

    const unbornRepo = await makeRepo();
    const unborn = await executeCommitPlan({ repoPath: unbornRepo, commits: plan(TWO_COMMITS) });
    git(unbornRepo, 'update-ref', '-d', 'refs/heads/main');

    const second = await undoLastBatch(unbornRepo);
    assert.equal(second.undoneBatch.id, unborn.batch.id);
    assert.equal(headOrNull(unbornRepo), null);
    assert.deepEqual(await historyFor(unbornRepo), []);
  });

  it('execute refused when repo has tracked files', async () => {
    const repo = await makeRepo();
    fs.writeFileSync(path.join(repo, 'README.md'), '# real project\n', 'utf8');
    git(repo, 'add', 'README.md');
    git(repo, 'commit', '-m', 'real work');
    const before = headOrNull(repo);

    await assert.rejects(
      () => executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) }),
      { message: DEDICATED_REPO_MESSAGE }
    );
    assert.equal(headOrNull(repo), before);
    assert.deepEqual(await historyFor(repo), []);
  });

  it('execute refused when repo has untracked files', async () => {
    const repo = await makeRepo();
    fs.writeFileSync(path.join(repo, 'notes.txt'), 'wip\n', 'utf8');

    await assert.rejects(
      () => executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) }),
      { message: DEDICATED_REPO_MESSAGE }
    );
    assert.equal(headOrNull(repo), null);
  });

  it('history write failure rolls back ref', async () => {
    const repo = await makeRepo();
    git(repo, 'commit', '--allow-empty', '-m', 'base');
    const base = headOrNull(repo);
    const unbornRepo = await makeRepo();

    // A directory in place of the history file makes persisting the batch fail.
    const brokenHistory = fs.mkdtempSync(path.join(sandbox, 'history-as-dir-'));
    configureStoragePaths({ historyFile: brokenHistory });
    try {
      await assert.rejects(
        () => executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) }),
        /lịch sử/
      );
      assert.equal(headOrNull(repo), base);

      await assert.rejects(
        () => executeCommitPlan({ repoPath: unbornRepo, commits: plan(TWO_COMMITS) }),
        /lịch sử/
      );
      assert.equal(headOrNull(unbornRepo), null);
      assert.equal((await getRepoStatus(unbornRepo)).branch, 'main');
    } finally {
      configureStoragePaths({ historyFile, configFile: path.join(sandbox, 'config.json') });
    }
    assert.deepEqual(await historyFor(repo), []);
    assert.deepEqual(await historyFor(unbornRepo), []);
  });

  it('undo succeeds on retry after popping the history record failed', async (t) => {
    const repo = await makeRepo();
    git(repo, 'commit', '--allow-empty', '-m', 'base');
    const base = headOrNull(repo);
    await appendBatch({
      id: 'stale-batch',
      repoPath: repo,
      branchName: 'main',
      beforeHeadSha: base,
      afterHeadSha: 'a'.repeat(40),
      commitCount: 1,
      createdAt: new Date().toISOString(),
      firstDate: '2025-03-01',
      lastDate: '2025-03-01',
    });
    const rename = t.mock.method(fsPromises, 'rename', async () => {
      throw Object.assign(new Error('EPERM: rename'), { code: 'EPERM' });
    });
    await assert.rejects(() => undoLastBatch(repo), /EPERM/);
    rename.mock.restore();

    await undoLastBatch(repo);
    assert.equal(headOrNull(repo), base);
    assert.deepEqual(await historyFor(repo), []);
  });
});

describe('git fast-import process handling', () => {
  function captureChildren(): { children: ChildProcess[]; stop: () => void } {
    const children: ChildProcess[] = [];
    const listener = (message: unknown) => {
      children.push((message as { process: ChildProcess }).process);
    };
    diagnosticsChannel.subscribe('child_process', listener);
    return { children, stop: () => diagnosticsChannel.unsubscribe('child_process', listener) };
  }

  const findFastImport = (children: ChildProcess[]) =>
    children.find((child) => child.spawnargs?.includes('fast-import'));

  it('runs fast-import with --done so a truncated stream never moves the branch', async () => {
    const repo = await makeRepo();
    const capture = captureChildren();
    try {
      await executeCommitPlan({ repoPath: repo, commits: plan(TWO_COMMITS) });
    } finally {
      capture.stop();
    }
    assert.ok(findFastImport(capture.children)?.spawnargs.includes('--done'));
  });

  it('rejects a timed out fast-import only after the process has exited', async (t) => {
    const repo = await makeRepo();
    const commits = plan(TWO_COMMITS);
    const realSetTimeout = globalThis.setTimeout;
    // Fire the 30 s fast-import timeout immediately; leave every other timer alone.
    t.mock.method(globalThis, 'setTimeout', ((fn: () => void, ms?: number) =>
      realSetTimeout(fn, ms === 30_000 ? 0 : ms)) as typeof setTimeout);
    const capture = captureChildren();
    try {
      await assert.rejects(
        () => executeCommitPlan({ repoPath: repo, commits }),
        /vượt quá thời gian chờ/
      );
      const child = findFastImport(capture.children);
      assert.ok(child, 'fast-import should have been spawned');
      assert.ok(
        child.exitCode !== null || child.signalCode !== null,
        'fast-import must have exited before the promise rejects'
      );
    } finally {
      capture.stop();
    }
    assert.equal(headOrNull(repo), null);
  });
});

describe('commit planning', () => {
  it('two templates alternate across days', () => {
    const planned = plan(
      [
        { date: '2025-03-01', count: 2 },
        { date: '2025-03-02', count: 1 },
        { date: '2025-03-03', count: 3 },
      ],
      ['alpha', 'beta']
    );
    assert.deepEqual(
      planned.map((c) => c.message),
      ['alpha', 'beta', 'alpha', 'beta', 'alpha', 'beta']
    );
  });

  it('blank templates fall back to default', () => {
    for (const templates of [['   '], ['', '\r\n'], []]) {
      const planned = plan([{ date: '2025-03-01', count: 2 }], templates);
      assert.deepEqual(
        planned.map((c) => c.message),
        [DEFAULT_TEMPLATE_RENDERED, DEFAULT_TEMPLATE_RENDERED]
      );
    }
  });

  it('skips blank templates before choosing by index', () => {
    const planned = plan([{ date: '2025-03-01', count: 3 }], ['  ', 'alpha', '', 'beta']);
    assert.deepEqual(
      planned.map((c) => c.message),
      ['alpha', 'beta', 'alpha']
    );
  });

  it('rejects unixSeconds that fall on another day than date under the commit offset', () => {
    const base = {
      date: '2025-01-10',
      isoTimestamp: '2025-01-10T10:00:00+07:00',
      tzOffsetNoColon: '+0700',
      message: 'chore: x',
    };
    // 2025-01-09T17:00:00Z .. 2025-01-10T16:59:59Z is 2025-01-10 at +07:00.
    for (const unixSeconds of [1736442000, 1736528399]) {
      assert.doesNotThrow(() => validatePlannedCommit({ ...base, unixSeconds }, '2025-12-31'));
    }
    for (const unixSeconds of [1736441999, 1736528400]) {
      assert.throws(
        () => validatePlannedCommit({ ...base, unixSeconds }, '2025-12-31'),
        /unixSeconds.*không hợp lệ/
      );
    }
    assert.throws(
      () =>
        validatePlannedCommit(
          { ...base, unixSeconds: 1736528399, tzOffsetNoColon: '-0700' },
          '2025-01-09'
        ),
      /không hợp lệ/
    );
  });

  it('accepts every commit produced by buildCommitPlan, including both ends of a day', () => {
    const planned = buildCommitPlan({
      entries: [
        { date: '2024-12-31', count: 50 },
        { date: '2025-03-30', count: 50 },
      ],
      startHour: 0,
      endHour: 23,
      messageTemplates: ['x'],
    });
    for (const commit of planned) {
      assert.doesNotThrow(() => validatePlannedCommit(commit));
    }
  });
});
