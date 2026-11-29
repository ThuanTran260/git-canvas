import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { describe, it } from 'node:test';

import {
  evaluateEmailMatch,
  type GitHubAccountStatus,
} from '../server/services/ghCliService.js';
import {
  extractGitHubRepoLabel,
  parsePorcelainBranchStatus,
  type PlannedCommit,
  validatePlannedCommit,
  validateSafeRemoteUrl,
} from '../server/services/gitService.js';
import { redactSecrets, validateSafeRepoPath } from '../server/services/pathGuard.js';
import {
  configureStoragePaths,
  readHistory,
  resetStoragePaths,
} from '../server/services/storageService.js';

interface ContractVectors {
  referenceToday: string;
  referenceUnixNow: number;
  remoteUrlValid: Array<{ url: string; expectedLabel: string }>;
  remoteUrlInvalid: string[];
  redactSecrets: Array<{ input: string; expected: string }>;
  plannedCommitInvalid: PlannedCommit[];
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
  unsafeRepoPaths: string[];
  unsafeWorkspaceSubdirs: string[];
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

const vectorsPath = path.resolve(process.cwd(), 'tests', 'fixtures', 'contract-vectors.json');
const vectors = JSON.parse(fs.readFileSync(vectorsPath, 'utf8')) as ContractVectors;

describe('shared contract vectors', () => {
  it('validates remoteUrlValid and extracts expected labels', () => {
    for (const tc of vectors.remoteUrlValid) {
      assert.equal(validateSafeRemoteUrl(tc.url), tc.url);
      assert.equal(extractGitHubRepoLabel(tc.url), tc.expectedLabel);
    }
  });

  it('rejects all remoteUrlInvalid entries', () => {
    for (const url of vectors.remoteUrlInvalid) {
      assert.throws(() => validateSafeRemoteUrl(url), /hợp lệ|không an toàn|không được/i, `Expected ${JSON.stringify(url)} to be rejected`);
      assert.equal(extractGitHubRepoLabel(url), null);
    }
  });

  it('redacts secrets consistently across all redactSecrets vectors', () => {
    for (const tc of vectors.redactSecrets) {
      assert.equal(redactSecrets(tc.input), tc.expected);
    }
  });

  it('rejects all plannedCommitInvalid vectors relative to referenceToday', () => {
    for (const commit of vectors.plannedCommitInvalid) {
      assert.throws(
        () => validatePlannedCommit(commit, vectors.referenceToday),
        /không hợp lệ|từ 1 đến 200/i,
        `Expected planned commit ${JSON.stringify(commit)} to be rejected`
      );
    }
  });

  it('parses all porcelainCases accurately', () => {
    for (const tc of vectors.porcelainCases) {
      const actual = parsePorcelainBranchStatus(tc.raw);
      assert.deepEqual(actual, tc.expected, `Failed porcelain case: ${tc.name}`);
    }
  });

  it('blocks all unsafeRepoPaths and unsafeWorkspaceSubdirs', () => {
    const workspaceRoot = process.cwd();
    for (const rawPath of vectors.unsafeRepoPaths) {
      assert.throws(
        () => validateSafeRepoPath(rawPath, workspaceRoot),
        /không an toàn|không hợp lệ|bị chặn/,
        `Expected unsafeRepoPath ${JSON.stringify(rawPath)} to be rejected`
      );
    }

    for (const subdir of vectors.unsafeWorkspaceSubdirs) {
      const candidate = path.join(workspaceRoot, subdir);
      assert.throws(
        () => validateSafeRepoPath(candidate, workspaceRoot),
        /không an toàn|không hợp lệ|bị chặn/,
        `Expected workspace subdir ${subdir} to be blocked`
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
