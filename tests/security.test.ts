import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { describe, it } from 'node:test';

import { createApp } from '../server/index.js';
import {
  buildCommitPlan,
  getRepoStatus,
  initDedicatedRepo,
  isValidBranchName,
  isValidCalendarDate,
  isValidGitSha,
  MAX_COMMITS_PER_BATCH,
  validatePlannedCommit,
} from '../server/services/gitService.js';
import { AsyncMutex, redactSecrets, validateSafeRepoPath } from '../server/services/pathGuard.js';

interface HttpResponse {
  status: number;
  headers: http.IncomingHttpHeaders;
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
            headers: res.headers,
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

describe('validateSafeRepoPath', () => {
  const workspaceRoot = process.cwd();

  it('rejects empty, control characters, UNC/device paths, and Windows reserved names', () => {
    const badInputs = [
      '',
      '   ',
      'C:\\temp\\bad\0repo',
      'C:\\temp\\bad\nrepo',
      '\\\\server\\share\\repo',
      '//server/share/repo',
      '\\\\?\\C:\\temp\\repo',
      'C:\\temp\\CON',
      'C:\\temp\\PRN',
      'C:\\temp\\AUX',
      'C:\\temp\\NUL',
      'C:\\temp\\aux.txt',
      'C:\\temp\\COM1',
      'C:\\temp\\LPT9',
      'C:\\temp\\repo:ads_stream',
      'C:\\temp\\trailing-dot.',
    ];

    for (const input of badInputs) {
      assert.throws(() => validateSafeRepoPath(input, workspaceRoot), /không an toàn|không hợp lệ|bị chặn/);
    }
  });

  it('blocks drive roots, OS system directories, Users root, homedir, and sensitive dotfiles', () => {
    const home = os.homedir();
    const blocked = [
      'C:\\',
      'D:\\',
      'C:\\Windows',
      'c:\\windows\\System32',
      'C:\\Windows\\SysWOW64',
      'C:\\Program Files',
      'C:\\Program Files (x86)',
      'D:\\ProgramData',
      'C:\\Recovery',
      'C:\\$Recycle.Bin',
      'C:\\System Volume Information',
      'C:\\Users',
      home,
      path.join(home, '.ssh'),
      path.join(home, '.ssh', 'keys'),
      path.join(home, '.gnupg'),
      path.join(home, '.aws'),
      path.join(home, '.azure'),
      path.join(home, '.kube'),
      path.join(home, '.gemini'),
      path.join(home, '.config'),
      path.join(home, '.docker'),
      path.join(home, '.cargo'),
      path.join(home, '.git-credentials'),
      path.join(home, 'AppData'),
      path.join(home, 'AppData', 'Local'),
    ];

    for (const input of blocked) {
      assert.throws(
        () => validateSafeRepoPath(input, workspaceRoot),
        /không an toàn|không hợp lệ|bị chặn/,
        `Expected ${input} to be blocked`
      );
    }
  });

  it('blocks workspaceRoot itself and its source/build subdirectories, while allowing contribution-repo', () => {
    const blockedWorkspacePaths = [
      workspaceRoot,
      path.join(workspaceRoot, 'src'),
      path.join(workspaceRoot, 'src', 'components'),
      path.join(workspaceRoot, 'server'),
      path.join(workspaceRoot, 'server', 'routes'),
      path.join(workspaceRoot, 'node_modules'),
      path.join(workspaceRoot, 'dist'),
      path.join(workspaceRoot, 'tests'),
      path.join(workspaceRoot, '.agents'),
      path.join(workspaceRoot, 'docs'),
    ];

    for (const input of blockedWorkspacePaths) {
      assert.throws(
        () => validateSafeRepoPath(input, workspaceRoot),
        /không an toàn|không hợp lệ|bị chặn/,
        `Expected ${input} to be blocked`
      );
    }

    const allowedContrib = path.join(workspaceRoot, 'contribution-repo');
    const allowedTemp = path.join(workspaceRoot, '_verify-temp-repo');
    assert.equal(
      validateSafeRepoPath(allowedContrib, workspaceRoot).toLowerCase(),
      path.resolve(allowedContrib).toLowerCase()
    );
    assert.equal(
      validateSafeRepoPath(allowedTemp, workspaceRoot).toLowerCase(),
      path.resolve(allowedTemp).toLowerCase()
    );
  });

  it('resolves junctions/symlinks before applying path blocks', () => {
    const tempBase = fs.mkdtempSync(path.join(os.tmpdir(), 'pathguard-junction-'));
    const junctionPath = path.join(tempBase, 'win-link');
    try {
      fs.symlinkSync('C:\\Windows', junctionPath, 'junction');
      assert.throws(
        () => validateSafeRepoPath(path.join(junctionPath, 'System32'), workspaceRoot),
        /không an toàn|không hợp lệ|bị chặn/
      );
    } finally {
      fs.rmSync(tempBase, { recursive: true, force: true });
    }
  });
});

describe('validatePlannedCommit', () => {
  it('rejects tzOffset injection, invalid unixSeconds, future dates, and empty/overlong messages', () => {
    assert.ok(MAX_COMMITS_PER_BATCH === 5000);
    const nowSec = Math.floor(Date.now() / 1000);

    assert.throws(() =>
      validatePlannedCommit(
        {
          date: '2025-01-10',
          isoTimestamp: '2025-01-10T10:00:00+07:00',
          unixSeconds: 1736478000,
          tzOffsetNoColon: '+0700\ndeleteall',
          message: 'chore: valid',
        },
        '2025-12-31'
      )
    );

    assert.throws(() =>
      validatePlannedCommit(
        {
          date: '2025-01-10',
          isoTimestamp: '2025-01-10T10:00:00+07:00',
          unixSeconds: -10,
          tzOffsetNoColon: '+0700',
          message: 'chore: valid',
        },
        '2025-12-31'
      )
    );

    assert.throws(() =>
      validatePlannedCommit(
        {
          date: '2025-01-10',
          isoTimestamp: '2025-01-10T10:00:00+07:00',
          unixSeconds: nowSec + 200000,
          tzOffsetNoColon: '+0700',
          message: 'chore: future timestamp',
        },
        '2099-12-31'
      )
    );

    assert.throws(() =>
      validatePlannedCommit(
        {
          date: '2025-01-10',
          isoTimestamp: '2025-01-10T10:00:00+07:00',
          unixSeconds: 1736478000,
          tzOffsetNoColon: '+0700',
          message: '   \r\n\0   ',
        },
        '2025-12-31'
      )
    );

    assert.throws(() =>
      validatePlannedCommit(
        {
          date: '2025-01-10',
          isoTimestamp: '2025-01-10T10:00:00+07:00',
          unixSeconds: 1736478000,
          tzOffsetNoColon: '+0700',
          message: 'a'.repeat(201),
        },
        '2025-12-31'
      )
    );
  });

  it('sanitizes CR/LF/NUL in valid commit messages and returns valid commit', () => {
    const sanitized = validatePlannedCommit(
      {
        date: '2025-01-10',
        isoTimestamp: '2025-01-10T10:00:00+07:00',
        unixSeconds: 1736478000,
        tzOffsetNoColon: '+0700',
        message: '  chore: update\r\nlog\0entry  ',
      },
      '2025-12-31'
    );
    assert.equal(sanitized.message, 'chore: update log entry');
    assert.equal(sanitized.tzOffsetNoColon, '+0700');
  });
});

describe('redactSecrets', () => {
  it('redacts GitHub tokens, Bearer headers, and URL basic-auth credentials', () => {
    const input =
      'Auth failed with ghp_1234567890abcdef and gho_abcdef12345678 and github_pat_1234567890_XYZ and Bearer my.secret.jwt and https://oauth2:super_secret_pw@github.com/org/repo.git';
    const output = redactSecrets(input);
    assert.ok(!output.includes('ghp_1234567890abcdef'));
    assert.ok(!output.includes('gho_abcdef12345678'));
    assert.ok(!output.includes('github_pat_1234567890_XYZ'));
    assert.ok(!output.includes('my.secret.jwt'));
    assert.ok(!output.includes('super_secret_pw'));
    assert.equal(
      output,
      'Auth failed with <REDACTED> and <REDACTED> and <REDACTED> and <REDACTED> and https://<REDACTED>@github.com/org/repo.git'
    );
  });
});

describe('security audit regressions (SA-01..SA-05)', () => {
  it('SA-01: prevents ancestor Git repository escape when target directory is a child of a parent git repo', async () => {
    const parentRepo = fs.mkdtempSync(path.join(process.cwd(), '_sa01-parent-git-'));
    const childRepo = path.join(parentRepo, 'nested-contribution-repo');
    try {
      await initDedicatedRepo(parentRepo);
      const parentStatus = await getRepoStatus(parentRepo);
      assert.equal(parentStatus.isGitRepo, true);

      // Child directory exists inside parent git worktree but has NOT been git-inited itself
      fs.mkdirSync(childRepo, { recursive: true });
      const childBeforeInit = await getRepoStatus(childRepo);
      assert.equal(childBeforeInit.exists, true);
      assert.equal(childBeforeInit.isGitRepo, false, 'Child subfolder must NOT inherit parent .git status');

      // Initializing childRepo must create its own .git and never mutate parentRepo
      const childAfterInit = await initDedicatedRepo(childRepo);
      assert.equal(childAfterInit.isGitRepo, true);
      assert.equal(fs.existsSync(path.join(childRepo, '.git')), true);
    } finally {
      fs.rmSync(parentRepo, { recursive: true, force: true });
    }
  });

  it('SA-03: enforces MAX_COMMITS_PER_BATCH and real calendar dates in buildCommitPlan', () => {
    assert.equal(isValidCalendarDate('2025-02-28'), true);
    assert.equal(isValidCalendarDate('2025-02-29'), false);
    assert.equal(isValidCalendarDate('2025-99-99'), false);

    assert.throws(
      () =>
        buildCommitPlan({
          entries: [{ date: '2025-02-31', count: 2 }],
          startHour: 9,
          endHour: 18,
          messageTemplates: ['chore: test ({date})'],
        }),
      /không hợp lệ/i
    );

    assert.throws(
      () =>
        buildCommitPlan({
          entries: [{ date: '2025-01-10', count: MAX_COMMITS_PER_BATCH + 1 }],
          startHour: 9,
          endHour: 18,
          messageTemplates: ['chore: test ({date})'],
        }),
      /vượt quá giới hạn tối đa/i
    );
  });

  it('SA-04: validates Git SHAs and branch names against flag/ref/shell injection', () => {
    assert.equal(isValidGitSha('a'.repeat(40)), true);
    assert.equal(isValidGitSha('--hard'), false);
    assert.equal(isValidGitSha('-f'), false);
    assert.equal(isValidGitSha('12345'), false);

    assert.equal(isValidBranchName('main'), true);
    assert.equal(isValidBranchName('feature/gh-graph_1'), true);
    assert.equal(isValidBranchName('--hard'), false);
    assert.equal(isValidBranchName('main;calc.exe'), false);
    assert.equal(isValidBranchName('main..evil'), false);
    assert.equal(isValidBranchName('refs/heads/main.lock'), false);
  });
});

describe('AsyncMutex', () => {
  it('runs tasks in strict FIFO order even when the first rejects', async () => {
    const mutex = new AsyncMutex();
    const order: string[] = [];

    const p1 = mutex
      .runExclusive(async () => {
        order.push('start-1');
        await new Promise((r) => setTimeout(r, 20));
        order.push('fail-1');
        throw new Error('boom');
      })
      .catch(() => 'caught-1');

    const p2 = mutex.runExclusive(async () => {
      order.push('start-2');
      await new Promise((r) => setTimeout(r, 5));
      order.push('end-2');
      return 2;
    });

    const p3 = mutex.runExclusive(async () => {
      order.push('start-3');
      order.push('end-3');
      return 3;
    });

    const results = await Promise.all([p1, p2, p3]);
    assert.deepEqual(results, ['caught-1', 2, 3]);
    assert.deepEqual(order, ['start-1', 'fail-1', 'start-2', 'end-2', 'start-3', 'end-3']);
  });
});

describe('createApp security middleware and modes', () => {
  it('enforces Host, Sec-Fetch-Site, Origin, X-App-Session, security headers, and dev /api/session', async () => {
    const appResult = createApp({ sessionToken: 'test-session-token-123456' });

    await withServer(appResult, async (port) => {
      // 1. Host check
      const badHost = await sendHttpRequest({
        port,
        method: 'GET',
        path: '/api/health',
        headers: { Host: 'evil.example:3001' },
      });
      assert.equal(badHost.status, 403);

      // 2. Sec-Fetch-Site cross-site and same-site on /api/*
      for (const site of ['cross-site', 'same-site']) {
        const resExec = await sendHttpRequest({
          port,
          method: 'POST',
          path: '/api/commits/execute',
          headers: {
            Host: `127.0.0.1:${port}`,
            'Sec-Fetch-Site': site,
            'X-App-Session': 'test-session-token-123456',
            'Content-Type': 'application/json',
          },
          body: '{}',
        });
        assert.equal(resExec.status, 403);
        assert.ok(resExec.headers.vary);

        const resSession = await sendHttpRequest({
          port,
          method: 'GET',
          path: '/api/session',
          headers: {
            Host: `127.0.0.1:${port}`,
            'Sec-Fetch-Site': site,
          },
        });
        assert.equal(resSession.status, 403);
        assert.ok(resSession.headers.vary);
      }

      // 3. Origin check
      const badOrigin = await sendHttpRequest({
        port,
        method: 'GET',
        path: '/api/health',
        headers: {
          Host: `127.0.0.1:${port}`,
          Origin: 'http://localhost:8080',
        },
      });
      assert.equal(badOrigin.status, 403);

      // 4. Missing or mismatched-length X-App-Session -> 403 (never 500)
      const missingSession = await sendHttpRequest({
        port,
        method: 'POST',
        path: '/api/repo/config',
        headers: {
          Host: `127.0.0.1:${port}`,
          'Content-Type': 'application/json',
        },
        body: '{}',
      });
      assert.equal(missingSession.status, 403);

      const wrongLenSession = await sendHttpRequest({
        port,
        method: 'POST',
        path: '/api/repo/config',
        headers: {
          Host: `127.0.0.1:${port}`,
          'X-App-Session': 'short',
          'Content-Type': 'application/json',
        },
        body: '{}',
      });
      assert.equal(wrongLenSession.status, 403);

      // 5. GET /api/health returns all security headers
      const health = await sendHttpRequest({
        port,
        method: 'GET',
        path: '/api/health',
        headers: { Host: `127.0.0.1:${port}` },
      });
      assert.equal(health.status, 200);
      assert.equal(health.headers['x-frame-options'], 'DENY');
      assert.equal(health.headers['x-content-type-options'], 'nosniff');
      assert.equal(health.headers['cross-origin-resource-policy'], 'same-origin');
      assert.equal(health.headers['cross-origin-opener-policy'], 'same-origin');
      assert.ok(health.headers['permissions-policy']);
      const csp = String(health.headers['content-security-policy'] ?? '');
      assert.ok(csp.includes("frame-ancestors 'none'"));
      assert.ok(csp.includes("form-action 'self'"));

      // 5b. Protected GET /api/* routes reject requests without X-App-Session (SA-02)
      for (const protectedGetPath of [
        '/api/repo/config',
        '/api/repo/status',
        '/api/github/account',
        '/api/github/repos',
        '/api/commits/history',
      ]) {
        const unauthGet = await sendHttpRequest({
          port,
          method: 'GET',
          path: protectedGetPath,
          headers: { Host: `127.0.0.1:${port}` },
        });
        assert.equal(unauthGet.status, 403, `Expected ${protectedGetPath} to require X-App-Session`);
      }

      // 6. Dev mode /api/session returns 200 { sessionToken } with Cache-Control: no-store
      const sessionRes = await sendHttpRequest({
        port,
        method: 'GET',
        path: '/api/session',
        headers: { Host: `127.0.0.1:${port}` },
      });
      assert.equal(sessionRes.status, 200);
      assert.equal(sessionRes.headers['cache-control'], 'no-store');
      assert.deepEqual(JSON.parse(sessionRes.body), { sessionToken: 'test-session-token-123456' });
    });
  });

  it('serves staticDistDir with injected meta session token, immutable assets, and disables /api/session', async () => {
    const tempDist = fs.mkdtempSync(path.join(os.tmpdir(), 'static-dist-test-'));
    try {
      fs.mkdirSync(path.join(tempDist, 'assets'), { recursive: true });
      fs.writeFileSync(
        path.join(tempDist, 'index.html'),
        '<!doctype html><html><head><title>App</title></head><body><div id="root"></div></body></html>',
        'utf8'
      );
      fs.writeFileSync(path.join(tempDist, 'assets', 'app.js'), 'console.log("ok");', 'utf8');

      const appResult = createApp({
        sessionToken: 'static-mode-token-xyz',
        staticDistDir: tempDist,
      });

      await withServer(appResult, async (port) => {
        const rootRes = await sendHttpRequest({
          port,
          method: 'GET',
          path: '/',
          headers: {
            Host: `127.0.0.1:${port}`,
            'Sec-Fetch-Site': 'cross-site',
            'Sec-Fetch-Mode': 'navigate',
          },
        });
        assert.equal(rootRes.status, 200);
        assert.equal(rootRes.headers['cache-control'], 'no-cache, private');
        assert.ok(rootRes.body.includes('<meta name="x-app-session" content="static-mode-token-xyz" />'));

        const assetRes = await sendHttpRequest({
          port,
          method: 'GET',
          path: '/assets/app.js',
          headers: { Host: `127.0.0.1:${port}` },
        });
        assert.equal(assetRes.status, 200);
        assert.equal(assetRes.headers['cache-control'], 'public, max-age=31536000, immutable');

        const sessionRes = await sendHttpRequest({
          port,
          method: 'GET',
          path: '/api/session',
          headers: { Host: `127.0.0.1:${port}` },
        });
        assert.equal(sessionRes.status, 404);
      });
    } finally {
      fs.rmSync(tempDist, { recursive: true, force: true });
    }
  });
});
