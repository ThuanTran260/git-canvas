import assert from 'node:assert/strict';
import http from 'node:http';
import { beforeEach, describe, it } from 'node:test';

import { createApp } from '../server/index.js';
import {
  ACCOUNT_TTL_MS,
  clearGhCache,
  evaluateEmailMatch,
  fetchContributionsViaGh,
  getGhAccountStatus,
  listGhRepos,
  REPOS_TTL_MS,
  type GhRunner,
  type GitHubAccountStatus,
} from '../server/services/ghCliService.js';

interface HttpResponse {
  status: number;
  body: string;
}

function sendHttpRequest(options: {
  port: number;
  method: string;
  path: string;
  headers?: Record<string, string>;
  body?: string;
}): Promise<HttpResponse> {
  return new Promise((resolve, reject) => {
    const req = http.request(
      {
        hostname: '127.0.0.1',
        port: options.port,
        method: options.method,
        path: options.path,
        headers: options.headers,
      },
      (res) => {
        const chunks: Buffer[] = [];
        res.on('data', (chunk: Buffer) => chunks.push(chunk));
        res.on('end', () => {
          resolve({
            status: res.statusCode ?? 0,
            body: Buffer.concat(chunks).toString('utf8'),
          });
        });
      }
    );
    req.on('error', reject);
    if (options.body !== undefined) {
      req.write(options.body);
    }
    req.end();
  });
}

async function withServer(
  appResult: ReturnType<typeof createApp>,
  fn: (port: number) => Promise<void>
): Promise<void> {
  const server = http.createServer(appResult.app);
  await new Promise<void>((resolve) => {
    server.listen(0, '127.0.0.1', () => resolve());
  });
  const address = server.address();
  assert.ok(address && typeof address === 'object');
  appResult.registerPort(address.port);

  try {
    await fn(address.port);
  } finally {
    await new Promise<void>((resolve, reject) => {
      server.close((err) => (err ? reject(err) : resolve()));
    });
  }
}

describe('ghCliService', () => {
  beforeEach(() => {
    clearGhCache();
  });

  describe('getGhAccountStatus', () => {
    it('parses user profile, verified emails, and computes noreplyEmail', async () => {
      const calls: string[][] = [];
      const runner: GhRunner = async (args) => {
        calls.push(args);
        assert.notEqual(args.slice(0, 2).join(' '), 'auth token');
        if (args[0] === 'api' && args[1] === 'user') {
          return JSON.stringify({
            id: 241057594,
            login: 'ThuanTran260',
            name: 'Thuan Tran',
            avatar_url: 'https://avatars.githubusercontent.com/u/241057594?v=4',
            html_url: 'https://github.com/ThuanTran260',
          });
        }
        if (args[0] === 'api' && args[1] === 'user/emails') {
          return JSON.stringify([
            { email: 'thuan@example.com', verified: true, primary: true },
            { email: 'unverified@example.com', verified: false, primary: false },
          ]);
        }
        throw new Error(`Unexpected args: ${args.join(' ')}`);
      };

      const status = await getGhAccountStatus({ runner });
      assert.deepEqual(calls, [
        ['api', 'user'],
        ['api', 'user/emails'],
      ]);
      assert.equal(status.ghInstalled, true);
      assert.equal(status.authenticated, true);
      assert.equal(status.login, 'ThuanTran260');
      assert.equal(status.name, 'Thuan Tran');
      assert.equal(status.userId, 241057594);
      assert.equal(status.noreplyEmail, '241057594+ThuanTran260@users.noreply.github.com');
      assert.deepEqual(status.verifiedEmails, ['thuan@example.com']);
      assert.equal(status.emailScopeMissing, false);
      assert.equal(status.error, null);
    });

    it('keeps authenticated=true and sets emailScopeMissing=true when user/emails returns 404 scope error', async () => {
      const runner: GhRunner = async (args) => {
        if (args[1] === 'user') {
          return JSON.stringify({
            id: 241057594,
            login: 'ThuanTran260',
            name: null,
            avatar_url: 'https://avatars.githubusercontent.com/u/241057594',
            html_url: 'https://github.com/ThuanTran260',
          });
        }
        if (args[1] === 'user/emails') {
          const err = new Error(
            'gh: Resource not accessible by integration (HTTP 404) - needs "user" scope'
          );
          throw err;
        }
        throw new Error(`Unexpected args: ${args.join(' ')}`);
      };

      const status = await getGhAccountStatus({ runner });
      assert.equal(status.ghInstalled, true);
      assert.equal(status.authenticated, true);
      assert.equal(status.login, 'ThuanTran260');
      assert.equal(status.noreplyEmail, '241057594+ThuanTran260@users.noreply.github.com');
      assert.deepEqual(status.verifiedEmails, []);
      assert.equal(status.emailScopeMissing, true);
      assert.equal(status.error, null);
    });

    it('403 rate limit is not reported as missing scope', async () => {
      const runner: GhRunner = async (args) => {
        if (args[1] === 'user') {
          return JSON.stringify({ id: 1, login: 'alice' });
        }
        throw new Error('gh: API rate limit exceeded for user ID 1. (HTTP 403)');
      };

      const status = await getGhAccountStatus({ runner });
      assert.equal(status.authenticated, true);
      assert.equal(status.emailScopeMissing, false);
      assert.match(status.error ?? '', /rate limit exceeded/);
    });

    it('force refresh of the account clears the repos cache', async () => {
      let repoCalls = 0;
      const runner: GhRunner = async (args) => {
        if (args[1] === 'user') {
          return JSON.stringify({ id: 1, login: 'alice' });
        }
        if (args[1] !== 'user/emails') repoCalls++;
        return JSON.stringify([]);
      };

      await listGhRepos({ runner, useCache: true });
      await getGhAccountStatus({ runner, useCache: true, forceRefresh: true });
      await listGhRepos({ runner, useCache: true });
      assert.equal(repoCalls, 2);
    });

    it('returns ghInstalled=false without throwing when gh binary is missing (ENOENT)', async () => {
      const runner: GhRunner = async () => {
        const err = new Error('spawn gh ENOENT') as NodeJS.ErrnoException;
        err.code = 'ENOENT';
        throw err;
      };

      const status = await getGhAccountStatus({ runner });
      assert.equal(status.ghInstalled, false);
      assert.equal(status.authenticated, false);
      assert.equal(status.login, null);
      assert.equal(status.noreplyEmail, null);
      assert.deepEqual(status.verifiedEmails, []);
      assert.match(status.error ?? '', /chưa được cài đặt/i);
    });

    it('redacts GitHub secrets from runner error messages', async () => {
      const runner: GhRunner = async () => {
        throw new Error(
          'gh auth failed with token gho_secret1234567890abcdef and Bearer secret_bearer_token'
        );
      };

      const status = await getGhAccountStatus({ runner });
      assert.equal(status.ghInstalled, true);
      assert.equal(status.authenticated, false);
      assert.ok(status.error);
      assert.ok(!status.error.includes('gho_secret1234567890abcdef'));
      assert.ok(!status.error.includes('secret_bearer_token'));
      assert.ok(status.error.includes('<REDACTED>'));
    });

    it('bypasses global cache when custom runner is passed without useCache', async () => {
      let count1 = 0;
      let count2 = 0;
      const runner1: GhRunner = async (args) => {
        count1++;
        return args[1] === 'user'
          ? JSON.stringify({ id: 1, login: 'alice' })
          : JSON.stringify([]);
      };
      const runner2: GhRunner = async (args) => {
        count2++;
        return args[1] === 'user'
          ? JSON.stringify({ id: 2, login: 'bob' })
          : JSON.stringify([]);
      };

      const s1 = await getGhAccountStatus({ runner: runner1 });
      const s2 = await getGhAccountStatus({ runner: runner2 });
      assert.equal(s1.login, 'alice');
      assert.equal(s2.login, 'bob');
      assert.equal(count1, 2);
      assert.equal(count2, 2);
    });

    it('uses 15s TTL cache and supports forceRefresh and clearGhCache', async () => {
      let nowMs = 1_000_000;
      let apiCalls = 0;
      const runner: GhRunner = async (args) => {
        if (args[1] === 'user') {
          apiCalls++;
          return JSON.stringify({ id: 241057594, login: `user-${apiCalls}` });
        }
        return JSON.stringify([]);
      };

      const first = await getGhAccountStatus({
        runner,
        useCache: true,
        now: () => nowMs,
      });
      assert.equal(first.login, 'user-1');
      assert.equal(apiCalls, 1);

      nowMs += ACCOUNT_TTL_MS - 1;
      const cached = await getGhAccountStatus({
        runner,
        useCache: true,
        now: () => nowMs,
      });
      assert.equal(cached.login, 'user-1');
      assert.equal(apiCalls, 1);

      const forced = await getGhAccountStatus({
        runner,
        useCache: true,
        forceRefresh: true,
        now: () => nowMs,
      });
      assert.equal(forced.login, 'user-2');
      assert.equal(apiCalls, 2);

      nowMs += ACCOUNT_TTL_MS + 1;
      const expired = await getGhAccountStatus({
        runner,
        useCache: true,
        now: () => nowMs,
      });
      assert.equal(expired.login, 'user-3');
      assert.equal(apiCalls, 3);

      clearGhCache();
      const cleared = await getGhAccountStatus({
        runner,
        useCache: true,
        now: () => nowMs,
      });
      assert.equal(cleared.login, 'user-4');
      assert.equal(apiCalls, 4);
    });
  });

  describe('listGhRepos', () => {
    it('maps repo list, respects 30s TTL cache, and redacts errors', async () => {
      let nowMs = 2_000_000;
      let calls = 0;
      const runner: GhRunner = async (args) => {
        calls++;
        assert.equal(args[0], 'api');
        assert.equal(args[1], 'user/repos?sort=updated&per_page=25');
        return JSON.stringify([
          {
            full_name: 'ThuanTran260/demo-repo',
            name: 'demo-repo',
            private: true,
            default_branch: 'main',
            html_url: 'https://github.com/ThuanTran260/demo-repo',
            clone_url: 'https://github.com/ThuanTran260/demo-repo.git',
            updated_at: '2026-11-20T10:00:00Z',
          },
        ]);
      };

      const repos1 = await listGhRepos({
        limit: 25,
        runner,
        useCache: true,
        now: () => nowMs,
      });
      assert.equal(repos1.length, 1);
      assert.deepEqual(repos1[0], {
        fullName: 'ThuanTran260/demo-repo',
        name: 'demo-repo',
        private: true,
        defaultBranch: 'main',
        htmlUrl: 'https://github.com/ThuanTran260/demo-repo',
        cloneUrl: 'https://github.com/ThuanTran260/demo-repo.git',
        updatedAt: '2026-11-20T10:00:00Z',
      });

      nowMs += REPOS_TTL_MS - 1;
      await listGhRepos({ limit: 25, runner, useCache: true, now: () => nowMs });
      assert.equal(calls, 1);

      nowMs += 2;
      await listGhRepos({ limit: 25, runner, useCache: true, now: () => nowMs });
      assert.equal(calls, 2);

      const badRunner: GhRunner = async () => {
        throw new Error('HTTP 500 with ghp_abc1234567890xyz');
      };
      await assert.rejects(
        () => listGhRepos({ runner: badRunner }),
        (err: Error) => !err.message.includes('ghp_abc1234567890xyz') && err.message.includes('<REDACTED>')
      );
    });
  });

  describe('evaluateEmailMatch', () => {
    const baseAccount: GitHubAccountStatus = {
      ghInstalled: true,
      authenticated: true,
      login: 'ThuanTran260',
      name: 'Thuan',
      avatarUrl: null,
      htmlUrl: null,
      userId: 241057594,
      noreplyEmail: '241057594+ThuanTran260@users.noreply.github.com',
      verifiedEmails: ['Thuan@Example.com'],
      emailScopeMissing: false,
      error: null,
    };

    it('returns matched when authorEmail matches a verified email (case-insensitive)', () => {
      const res = evaluateEmailMatch('  thuan@example.com ', baseAccount);
      assert.equal(res.status, 'matched');
      assert.equal(res.matchedEmail, 'Thuan@Example.com');
      assert.equal(res.suggestedNoreply, baseAccount.noreplyEmail);
    });

    it('returns noreply-matched when authorEmail matches noreplyEmail even if emailScopeMissing=true', () => {
      const scopedMissingAccount: GitHubAccountStatus = {
        ...baseAccount,
        verifiedEmails: [],
        emailScopeMissing: true,
      };
      const res = evaluateEmailMatch(
        '241057594+thuantran260@users.noreply.github.com',
        scopedMissingAccount
      );
      assert.equal(res.status, 'noreply-matched');
      assert.equal(res.matchedEmail, baseAccount.noreplyEmail);
    });

    it('returns mismatch when verifiedEmails are known and authorEmail does not match', () => {
      const res = evaluateEmailMatch('other@local.dev', baseAccount);
      assert.equal(res.status, 'mismatch');
      assert.equal(res.matchedEmail, null);
      assert.equal(res.suggestedNoreply, baseAccount.noreplyEmail);
    });

    it('returns unknown when authorEmail is empty or account is unauthenticated', () => {
      const emptyEmailRes = evaluateEmailMatch('  ', baseAccount);
      assert.equal(emptyEmailRes.status, 'unknown');
      assert.equal(emptyEmailRes.suggestedNoreply, baseAccount.noreplyEmail);

      const unauthRes = evaluateEmailMatch('thuan@example.com', {
        ...baseAccount,
        authenticated: false,
        noreplyEmail: null,
        verifiedEmails: [],
      });
      assert.equal(unauthRes.status, 'unknown');
      assert.equal(unauthRes.suggestedNoreply, null);
    });

    it('returns unknown with refresh scope and noreply hint when emailScopeMissing=true and email is not noreply', () => {
      const res = evaluateEmailMatch('custom@work.com', {
        ...baseAccount,
        verifiedEmails: [],
        emailScopeMissing: true,
      });
      assert.equal(res.status, 'unknown');
      assert.ok(res.hint.includes('gh auth refresh -h github.com -s read:user,user:email'));
      assert.ok(res.hint.includes(baseAccount.noreplyEmail!));
    });
  });

  describe('fetchContributionsViaGh', () => {
    it('parses GraphQL contributionCalendar with source=gh-cli and includesPrivate=true', async () => {
      const runner: GhRunner = async (args) => {
        assert.equal(args[0], 'api');
        assert.equal(args[1], 'graphql');
        assert.ok(args.includes('login=ThuanTran260'));
        assert.ok(args.includes('from=2025-01-01T00:00:00Z'));
        assert.ok(args.includes('to=2025-12-31T23:59:59Z'));
        return JSON.stringify({
          data: {
            user: {
              contributionsCollection: {
                contributionCalendar: {
                  totalContributions: 15,
                  weeks: [
                    {
                      contributionDays: [
                        { date: '2025-01-01', contributionCount: 0, contributionLevel: 'NONE' },
                        { date: '2025-01-02', contributionCount: 1, contributionLevel: 'FIRST_QUARTILE' },
                        { date: '2025-01-03', contributionCount: 3, contributionLevel: 'SECOND_QUARTILE' },
                        { date: '2025-01-04', contributionCount: 5, contributionLevel: 'THIRD_QUARTILE' },
                        { date: '2025-01-05', contributionCount: 6, contributionLevel: 'FOURTH_QUARTILE' },
                      ],
                    },
                  ],
                },
              },
            },
          },
        });
      };

      const result = await fetchContributionsViaGh({
        username: 'ThuanTran260',
        year: '2025',
        runner,
      });

      assert.equal(result.username, 'ThuanTran260');
      assert.equal(result.year, '2025');
      assert.equal(result.source, 'gh-cli');
      assert.equal(result.includesPrivate, true);
      assert.equal(result.isEstimatedCount, false);
      assert.equal(result.totalContributions, 15);
      assert.equal(result.days['2025-01-01']?.level, 0);
      assert.equal(result.days['2025-01-02']?.level, 1);
      assert.equal(result.days['2025-01-03']?.level, 2);
      assert.equal(result.days['2025-01-04']?.level, 3);
      assert.equal(result.days['2025-01-05']?.level, 4);
    });
  });

  describe('github routes', () => {
    it('redacts tokens in POST /api/github/contributions error responses', async (t) => {
      const token = 'ghp_secretRouteToken1234567890';
      t.mock.method(globalThis, 'fetch', async () => {
        throw new Error(`upstream rejected header Authorization: Bearer ${token} (${token})`);
      });
      const appResult = createApp({ sessionToken: 'test-session-token-123456' });
      await withServer(appResult, async (port) => {
        const res = await sendHttpRequest({
          port,
          method: 'POST',
          path: '/api/github/contributions',
          headers: {
            'Content-Type': 'application/json',
            'X-App-Session': 'test-session-token-123456',
            'X-GitHub-Token': token,
          },
          body: JSON.stringify({ username: 'octocat', year: '2025', authMode: 'pat' }),
        });
        assert.equal(res.status, 502);
        assert.ok(!res.body.includes(token));
        assert.ok(res.body.includes('<REDACTED>'));
      });
    });

    it('blocks GET /api/github/account without X-App-Session', async () => {
      const appResult = createApp({ sessionToken: 'test-session-token-123456' });
      await withServer(appResult, async (port) => {
        const res = await sendHttpRequest({ port, method: 'GET', path: '/api/github/account' });
        assert.equal(res.status, 403);
      });
    });

    // Calls the real gh CLI with the developer's account and network, so it is opt-in
    it(
      'exposes GET /api/github/account with X-App-Session without leaking tokens',
      { skip: process.env.RUN_GH_E2E !== '1' && 'set RUN_GH_E2E=1 to run against the real gh CLI' },
      async () => {
        const appResult = createApp({ sessionToken: 'test-session-token-123456' });
        await withServer(appResult, async (port) => {
          const res = await sendHttpRequest({
            port,
            method: 'GET',
            path: '/api/github/account',
            headers: {
              'X-App-Session': 'test-session-token-123456',
            },
          });
          assert.equal(res.status, 200);
          const parsed = JSON.parse(res.body) as GitHubAccountStatus;
          assert.equal(typeof parsed.ghInstalled, 'boolean');
          assert.equal(typeof parsed.authenticated, 'boolean');
          assert.ok(!/(?:gh[pousr]_|github_pat_)/i.test(res.body));
        });
      }
    );
  });
});
