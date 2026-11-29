import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { describe, it } from 'node:test';

import { createApp } from '../server/index.js';
import {
  evaluateEmailMatch,
  type GitHubAccountStatus,
} from '../server/services/ghCliService.js';
import {
  buildCommitPlan,
  type CommitEntryInput,
  extractGitHubRepoLabel,
  isValidBranchName,
  isValidGitSha,
  parsePorcelainBranchStatus,
  type PlannedCommit,
  validatePlannedCommit,
  validateSafeRemoteUrl,
} from '../server/services/gitService.js';
import { redactSecrets, validateSafeRepoPath } from '../server/services/pathGuard.js';
import {
  configureStoragePaths,
  readConfig,
  readHistory,
  resetStoragePaths,
  type ToolConfig,
} from '../server/services/storageService.js';

interface ContractVectors {
  referenceToday: string;
  referenceUnixNow: number;
  remoteUrlValid: Array<{ url: string; expectedLabel: string }>;
  remoteUrlInvalid: Array<{ url: string; expectedError: string }>;
  redactSecrets: Array<{ input: string; expected: string }>;
  plannedCommitValid: Array<PlannedCommit & { expectedMessage: string }>;
  plannedCommitInvalid: Array<PlannedCommit & { expectedError: string }>;
  porcelainCases: Array<{
    name: string;
    raw: string | null;
    expected: {
      headSha: string | null;
      branch: string | null;
      isDetachedHead: boolean;
      hasUpstream: boolean;
      aheadCount: number;
      behindCount: number;
      isWorkingTreeClean: boolean;
    };
  }>;
  safeRepoPaths: string[];
  unsafeRepoPaths: Array<{ path: string; expectedError: string }>;
  safeWorkspaceSubdirs: string[];
  unsafeWorkspaceSubdirs: Array<{ subdir: string; expectedError: string }>;
  branchNameCases: Array<{ value: string; valid: boolean }>;
  gitShaCases: Array<{ value: string; valid: boolean }>;
  plannedCommitKeys: string[];
  buildCommitPlanCases: Array<
    PlanInput & {
      name: string;
      expectedHourRange: [number, number];
      expectedCommits: Array<{ date: string; message: string }>;
    }
  >;
  buildCommitPlanInvalid: Array<
    PlanInput & { name: string; entryRepeat?: number; expectedError: string }
  >;
  configReadCases: Array<{
    name: string;
    stored: Record<string, unknown>;
    expected: Omit<ToolConfig, 'repoPath'>;
  }>;
  configSaveCases: Array<{
    name: string;
    patch: { startHour?: number; endHour?: number };
    expected?: { startHour: number; endHour: number };
    expectedError?: string;
  }>;
  emailMatchCases: Array<{
    authorEmail: string;
    account: GitHubAccountStatus;
    expectedStatus: 'matched' | 'noreply-matched' | 'mismatch' | 'unknown';
    expectedMatchedEmail: string | null;
    expectedSuggestedNoreply: string | null;
  }>;
  batchRecordCases: Array<{
    name: string;
    record: Record<string, unknown>;
    valid: boolean;
  }>;
}

interface PlanInput {
  entries: CommitEntryInput[];
  startHour: number;
  endHour: number;
  messageTemplates: string[];
}

const vectorsPath = path.resolve(process.cwd(), 'tests', 'fixtures', 'contract-vectors.json');
const vectors = JSON.parse(fs.readFileSync(vectorsPath, 'utf8')) as ContractVectors;

/** Asserts the rejection reason, so a vector cannot pass by failing for an unrelated one. */
function assertRejects(fn: () => unknown, expectedError: string, label: string): void {
  assert.ok(expectedError, `${label}: vector has no expectedError`);
  assert.throws(
    fn,
    (err: unknown) => err instanceof Error && err.message.includes(expectedError),
    `Expected ${label} to be rejected with "${expectedError}"`
  );
}

async function withTempStorage(fn: (configFile: string) => Promise<void>): Promise<void> {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'contract-vectors-config-'));
  const configFile = path.join(tmpDir, 'config.json');
  try {
    configureStoragePaths({ configFile, historyFile: path.join(tmpDir, 'history.json') });
    await fn(configFile);
  } finally {
    resetStoragePaths();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

describe('shared contract vectors', () => {
  it('validates remoteUrlValid and extracts expected labels', () => {
    for (const tc of vectors.remoteUrlValid) {
      assert.equal(validateSafeRemoteUrl(tc.url), tc.url);
      assert.equal(extractGitHubRepoLabel(tc.url), tc.expectedLabel);
    }
  });

  it('rejects all remoteUrlInvalid entries', () => {
    for (const { url, expectedError } of vectors.remoteUrlInvalid) {
      assertRejects(() => validateSafeRemoteUrl(url), expectedError, JSON.stringify(url));
      assert.equal(extractGitHubRepoLabel(url), null);
    }
  });

  it('redacts secrets consistently across all redactSecrets vectors', () => {
    for (const tc of vectors.redactSecrets) {
      assert.equal(redactSecrets(tc.input), tc.expected);
    }
  });

  it('judges all plannedCommit vectors at referenceToday / referenceUnixNow', (t) => {
    // The validator reads the clock itself, so "now" is injected through Date.now.
    t.mock.method(Date, 'now', () => vectors.referenceUnixNow * 1000);

    for (const { expectedMessage, ...commit } of vectors.plannedCommitValid) {
      const actual = validatePlannedCommit(commit, vectors.referenceToday);
      assert.deepEqual(actual, { ...commit, message: expectedMessage });
    }

    for (const { expectedError, ...commit } of vectors.plannedCommitInvalid) {
      assertRejects(
        () => validatePlannedCommit(commit, vectors.referenceToday),
        expectedError,
        JSON.stringify(commit)
      );
    }
  });

  it('builds identical plans for all buildCommitPlanCases', () => {
    for (const tc of vectors.buildCommitPlanCases) {
      const plan = buildCommitPlan(tc);
      assert.deepEqual(
        plan.map(({ date, message }) => ({ date, message })),
        tc.expectedCommits,
        tc.name
      );
      const [minHour, maxHour] = tc.expectedHourRange;
      for (const commit of plan) {
        assert.deepEqual(Object.keys(commit).sort(), vectors.plannedCommitKeys, tc.name);
        const hour = Number(commit.isoTimestamp.slice(11, 13));
        assert.ok(hour >= minHour && hour <= maxHour, `${tc.name}: hour ${hour}`);
      }
    }
  });

  it('rejects all buildCommitPlanInvalid vectors', () => {
    for (const tc of vectors.buildCommitPlanInvalid) {
      const entries = Array.from({ length: tc.entryRepeat ?? 1 }, () => tc.entries).flat();
      assertRejects(() => buildCommitPlan({ ...tc, entries }), tc.expectedError, tc.name);
    }
  });

  it('agrees on all branchNameCases and gitShaCases', () => {
    for (const tc of vectors.branchNameCases) {
      assert.equal(isValidBranchName(tc.value), tc.valid, `branch ${JSON.stringify(tc.value)}`);
    }
    for (const tc of vectors.gitShaCases) {
      assert.equal(isValidGitSha(tc.value), tc.valid, `sha ${JSON.stringify(tc.value)}`);
    }
  });

  it('sanitizes stored config like configReadCases', async () => {
    await withTempStorage(async (configFile) => {
      for (const tc of vectors.configReadCases) {
        fs.writeFileSync(configFile, JSON.stringify(tc.stored), 'utf8');
        const { repoPath, ...actual } = await readConfig();
        assert.ok(repoPath, tc.name);
        assert.deepEqual(actual, tc.expected, tc.name);
      }
    });
  });

  it('saves or rejects hours over POST /api/repo/config like configSaveCases', async () => {
    await withTempStorage(async () => {
      const sessionToken = 'contract-vectors-session';
      const { app, registerPort } = createApp({ sessionToken });
      const server = http.createServer(app);
      await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', () => resolve()));
      try {
        const { port } = server.address() as { port: number };
        registerPort(port);
        for (const tc of vectors.configSaveCases) {
          const res = await fetch(`http://127.0.0.1:${port}/api/repo/config`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json', 'X-App-Session': sessionToken },
            body: JSON.stringify(tc.patch),
          });
          const payload = (await res.json()) as { config?: ToolConfig; error?: string };
          if (tc.expectedError !== undefined) {
            assert.equal(res.status, 400, tc.name);
            assert.ok(payload.error?.includes(tc.expectedError), `${tc.name}: ${payload.error}`);
          } else {
            assert.equal(res.status, 200, `${tc.name}: ${payload.error}`);
            const { startHour, endHour } = payload.config as ToolConfig;
            assert.deepEqual({ startHour, endHour }, tc.expected, tc.name);
          }
        }
      } finally {
        server.closeAllConnections();
        await new Promise((resolve) => server.close(resolve));
      }
    });
  });

  it('parses all porcelainCases accurately', () => {
    for (const tc of vectors.porcelainCases) {
      const actual = parsePorcelainBranchStatus(tc.raw);
      assert.deepEqual(actual, tc.expected, `Failed porcelain case: ${tc.name}`);
    }
  });

  it('allows safe repo paths and blocks unsafe ones with the expected reason', () => {
    const workspaceRoot = process.cwd();
    for (const rawPath of vectors.safeRepoPaths) {
      assert.doesNotThrow(() => validateSafeRepoPath(rawPath, workspaceRoot), rawPath);
    }
    for (const subdir of vectors.safeWorkspaceSubdirs) {
      const candidate = path.join(workspaceRoot, subdir);
      assert.doesNotThrow(() => validateSafeRepoPath(candidate, workspaceRoot), subdir);
    }

    for (const tc of vectors.unsafeRepoPaths) {
      assertRejects(
        () => validateSafeRepoPath(tc.path, workspaceRoot),
        tc.expectedError,
        JSON.stringify(tc.path)
      );
    }
    for (const tc of vectors.unsafeWorkspaceSubdirs) {
      assertRejects(
        () => validateSafeRepoPath(path.join(workspaceRoot, tc.subdir), workspaceRoot),
        tc.expectedError,
        tc.subdir
      );
    }
  });

  it('evaluates all emailMatchCases consistently', () => {
    for (const tc of vectors.emailMatchCases) {
      const evaluation = evaluateEmailMatch(tc.authorEmail, tc.account);
      assert.equal(evaluation.status, tc.expectedStatus);
      assert.equal(evaluation.matchedEmail, tc.expectedMatchedEmail);
      assert.equal(evaluation.suggestedNoreply, tc.expectedSuggestedNoreply);
    }
  });

  it('filters batchRecordCases via readHistory()', async () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'contract-vectors-history-'));
    const historyFile = path.join(tmpDir, 'history.json');
    try {
      for (const tc of vectors.batchRecordCases) {
        fs.writeFileSync(historyFile, JSON.stringify([tc.record]), 'utf8');
        configureStoragePaths({ historyFile });
        const loaded = await readHistory();
        assert.equal(
          loaded.length,
          tc.valid ? 1 : 0,
          `Batch case "${tc.name}" expected valid=${tc.valid}, got ${loaded.length} records`
        );
      }
    } finally {
      resetStoragePaths();
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });
});
