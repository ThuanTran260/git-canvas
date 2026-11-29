import assert from 'node:assert/strict';
import fs from 'node:fs';
import fsPromises from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, it, type TestContext } from 'node:test';

import {
  appendBatch,
  type BatchRecord,
  configureStoragePaths,
  getDefaultConfig,
  popBatchById,
  readConfig,
  readHistory,
  resetStoragePaths,
  writeConfig,
} from '../server/services/storageService.js';

let dir: string;
let historyFile: string;
let configFile: string;

beforeEach(() => {
  dir = fs.mkdtempSync(path.join(os.tmpdir(), 'gcf storage ữ-'));
  historyFile = path.join(dir, 'history.json');
  configFile = path.join(dir, 'config.json');
  configureStoragePaths({
    historyFile,
    configFile,
    defaultRepoPath: path.join(process.cwd(), 'contribution-repo'),
  });
});

afterEach(() => {
  resetStoragePaths();
  fs.rmSync(dir, { recursive: true, force: true });
});

function record(id: string): BatchRecord {
  return {
    id,
    repoPath: path.join(dir, 'repo'),
    branchName: 'main',
    beforeHeadSha: null,
    afterHeadSha: 'a'.repeat(40),
    commitCount: 1,
    createdAt: '2026-11-29T10:00:00.000Z',
    firstDate: '2026-11-28',
    lastDate: '2026-11-28',
  };
}

function backupsOf(filePath: string): string[] {
  const prefix = `${path.basename(filePath)}.corrupt-`;
  return fs
    .readdirSync(path.dirname(filePath))
    .filter((name) => name.startsWith(prefix))
    .map((name) => {
      assert.match(name.slice(prefix.length), /^\d+$/, 'backup suffix should be unix seconds');
      return path.join(path.dirname(filePath), name);
    });
}

function failReads(t: TestContext, target: string, code: string): void {
  const realReadFile = fsPromises.readFile.bind(fsPromises) as typeof fsPromises.readFile;
  t.mock.method(fsPromises, 'readFile', (async (...args: Parameters<typeof realReadFile>) => {
    if (String(args[0]) === target) {
      throw Object.assign(new Error(`${code}: simulated read failure`), { code });
    }
    return realReadFile(...args);
  }) as typeof fsPromises.readFile);
}

describe('corrupt storage recovery', () => {
  it('corrupt history is backed up and treated empty', async () => {
    const broken = `${JSON.stringify([record('old')])}x`;
    fs.writeFileSync(historyFile, broken, 'utf8');

    assert.deepEqual(await readHistory(), []);
    const backups = backupsOf(historyFile);
    assert.equal(backups.length, 1);
    assert.equal(fs.readFileSync(backups[0], 'utf8'), broken);

    // Repeated display reads must not pile up identical backups.
    await readHistory();
    await readHistory();
    assert.equal(backupsOf(historyFile).length, 1);

    const next = await appendBatch(record('new'));
    assert.deepEqual(
      next.map((r) => r.id),
      ['new']
    );
    assert.equal(fs.readFileSync(backups[0], 'utf8'), broken);
  });

  it('keeps every distinct corrupt version, even within the same second', async () => {
    fs.writeFileSync(historyFile, 'first{', 'utf8');
    await readHistory();
    fs.writeFileSync(historyFile, 'second{', 'utf8');
    await readHistory();

    const contents = backupsOf(historyFile).map((file) => fs.readFileSync(file, 'utf8'));
    assert.deepEqual(contents.sort(), ['first{', 'second{']);
  });

  it('treats valid JSON of the wrong shape as corrupt before overwriting it', async () => {
    fs.writeFileSync(historyFile, '{"id":"not-a-list"}', 'utf8');
    await appendBatch(record('new'));
    assert.equal(backupsOf(historyFile).length, 1);

    fs.writeFileSync(configFile, 'null', 'utf8');
    assert.deepEqual(await readConfig(), getDefaultConfig());
    assert.equal(backupsOf(configFile).length, 1);
  });

  it('corrupt config is backed up before the next write replaces it', async () => {
    fs.writeFileSync(configFile, '{"githubUsername": "alice",', 'utf8');

    const saved = await writeConfig({ startHour: 10 });
    assert.equal(saved.startHour, 10);
    const backups = backupsOf(configFile);
    assert.equal(backups.length, 1);
    assert.equal(fs.readFileSync(backups[0], 'utf8'), '{"githubUsername": "alice",');
  });

  it('missing files read as empty without creating backups', async () => {
    assert.deepEqual(await readHistory(), []);
    assert.deepEqual(await readConfig(), getDefaultConfig());
    assert.deepEqual(fs.readdirSync(dir), []);
  });
});

describe('unreadable storage', () => {
  it('non-ENOENT read error blocks write', async (t) => {
    await appendBatch(record('kept'));
    await writeConfig({ githubUsername: 'alice' });
    const historyBefore = fs.readFileSync(historyFile, 'utf8');
    const configBefore = fs.readFileSync(configFile, 'utf8');

    failReads(t, historyFile, 'EACCES');
    await assert.rejects(() => appendBatch(record('new')), /Không thể đọc.*EACCES/);
    await assert.rejects(() => popBatchById('kept'), /Không thể đọc.*EACCES/);
    assert.deepEqual(await readHistory(), [], 'display reads fall back');
    t.mock.restoreAll();
    assert.equal(fs.readFileSync(historyFile, 'utf8'), historyBefore);

    failReads(t, configFile, 'EBUSY');
    await assert.rejects(() => writeConfig({ startHour: 3 }), /Không thể đọc.*EBUSY/);
    assert.deepEqual(await readConfig(), getDefaultConfig(), 'display reads fall back');
    t.mock.restoreAll();
    assert.equal(fs.readFileSync(configFile, 'utf8'), configBefore);
  });
});
