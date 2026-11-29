import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { after, before, describe, it } from 'node:test';

import { createApp } from '../server/index.js';
import { createShutdownHandler, startServer } from '../server/launcher.js';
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
import { configureStoragePaths, resetStoragePaths } from '../server/services/storageService.js';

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

describe('Express HTTP layer hardening', () => {
  const sessionToken = 'test-session-token-123456';
  let storageDir = '';

  // Isolated storage: a request that slips past the session guard must never touch a real repo.
  before(() => {
    storageDir = fs.mkdtempSync(path.join(os.tmpdir(), 'http-layer-storage-'));
    configureStoragePaths({
      configFile: path.join(storageDir, '.tool-config.json'),
      historyFile: path.join(storageDir, '.tool-history.json'),
      defaultRepoPath: path.join(storageDir, 'missing-repo'),
    });
  });

  after(() => {
    resetStoragePaths();
    fs.rmSync(storageDir, { recursive: true, force: true });
  });

  function postJson(port: number, requestPath: string, body: string, token?: string): Promise<HttpResponse> {
    const headers: Record<string, string> = {
      Host: `127.0.0.1:${port}`,
      'Content-Type': 'application/json',
      'Content-Length': String(Buffer.byteLength(body)),
    };
    if (token !== undefined) {
      headers['X-App-Session'] = token;
    }
    return sendHttpRequest({ port, method: 'POST', path: requestPath, headers, body });
  }

  function getPath(port: number, requestPath: string): Promise<HttpResponse> {
    return sendHttpRequest({
      port,
      method: 'GET',
      path: requestPath,
      headers: { Host: `127.0.0.1:${port}` },
    });
  }

  function assertJsonError(res: HttpResponse): string {
    assert.match(String(res.headers['content-type']), /^application\/json/);
    assert.ok(!res.body.includes('<html'), 'error body must not be HTML');
    const parsed = JSON.parse(res.body) as Record<string, unknown>;
    assert.deepEqual(Object.keys(parsed), ['error']);
    assert.equal(typeof parsed.error, 'string');
    return parsed.error as string;
  }

  it('rejects uppercase /API path without session', async () => {
    await withServer(createApp({ sessionToken }), async (port) => {
      for (const requestPath of ['/API/repo/push', '/Api/commits/execute']) {
        const res = await postJson(port, requestPath, '{}');
        assert.equal(res.status, 403, `Expected ${requestPath} to require X-App-Session`);
        assert.match(assertJsonError(res), /X-App-Session/);
      }

      const publicHealth = await getPath(port, '/API/Health');
      assert.equal(publicHealth.status, 200);
    });
  });

  it('rejects wrong same-length token', async () => {
    await withServer(createApp({ sessionToken }), async (port) => {
      const wrongToken = `${sessionToken.slice(0, -1)}7`;
      assert.equal(wrongToken.length, sessionToken.length);
      assert.notEqual(wrongToken, sessionToken);

      const res = await postJson(port, '/api/commits/preview', '{}', wrongToken);
      assert.equal(res.status, 403);
    });
  });

  it('malformed JSON returns JSON 400', async () => {
    await withServer(createApp({ sessionToken }), async (port) => {
      for (const requestPath of ['/api/commits/preview', '/api/commits/execute']) {
        const res = await postJson(port, requestPath, '{', sessionToken);
        assert.equal(res.status, 400);
        assert.equal(assertJsonError(res), 'Dữ liệu JSON không hợp lệ.');
      }
    });
  });

  it('execute accepts 3 MB body', async () => {
    await withServer(createApp({ sessionToken }), async (port) => {
      // Empty commit list: the route answers without creating anything.
      const body = JSON.stringify({ commits: [], padding: 'x'.repeat(2.5 * 1024 * 1024) });
      const res = await postJson(port, '/api/commits/execute', body, sessionToken);
      assert.notEqual(res.status, 413);
    });
  });

  it('oversized body returns JSON 413', async () => {
    await withServer(createApp({ sessionToken }), async (port) => {
      const body = JSON.stringify({ padding: 'x'.repeat(2 * 1024 * 1024) });
      const res = await postJson(port, '/api/commits/preview', body, sessionToken);
      assert.equal(res.status, 413);
      assert.equal(assertJsonError(res), 'Dữ liệu gửi lên vượt quá giới hạn kích thước cho phép.');
    });
  });

  it('unknown API route returns JSON 404', async () => {
    await withServer(createApp({ sessionToken }), async (port) => {
      const res = await postJson(port, '/api/does-not-exist', '{}', sessionToken);
      assert.equal(res.status, 404);
      assertJsonError(res);
    });
  });

  it('server failure returns JSON 500 without stack or install path', async (t) => {
    t.mock.method(console, 'error', () => {});
    // No index.html: serving "/" throws ENOENT with the full file path in its message.
    const emptyDist = fs.mkdtempSync(path.join(os.tmpdir(), 'static-dist-missing-'));
    try {
      await withServer(createApp({ sessionToken, staticDistDir: emptyDist }), async (port) => {
        const res = await getPath(port, '/');
        assert.equal(res.status, 500);
        assert.equal(assertJsonError(res), 'Lỗi máy chủ nội bộ.');
        assert.ok(!res.body.includes(path.basename(emptyDist)));
      });
    } finally {
      fs.rmSync(emptyDist, { recursive: true, force: true });
    }
  });

  it('/api/health reports the actual bound port', async () => {
    await withServer(createApp({ sessionToken }), async (port) => {
      const res = await getPath(port, '/api/health');
      assert.deepEqual(JSON.parse(res.body), { ok: true, host: '127.0.0.1', port });
    });
  });

  it('dev server exits with a one-line message when port 3001 is in use', async () => {
    const blocker = http.createServer();
    // If another process already owns the port, the child hits EADDRINUSE all the same.
    await new Promise<void>((resolve) => {
      blocker.once('error', () => resolve());
      blocker.listen(3001, '127.0.0.1', () => resolve());
    });

    try {
      const child = spawn(process.execPath, ['--no-warnings', '--import', 'tsx', 'server/index.ts'], {
        stdio: ['ignore', 'ignore', 'pipe'],
        timeout: 20_000,
      });
      let stderr = '';
      child.stderr.on('data', (chunk: Buffer) => {
        stderr += chunk.toString('utf8');
      });
      const code = await new Promise<number | null>((resolve) => child.once('close', resolve));

      assert.equal(code, 1);
      const lines = stderr.split(/\r?\n/).filter((line) => line.trim().length > 0);
      assert.equal(lines.length, 1, `Expected a single line, got:\n${stderr}`);
      assert.match(lines[0], /3001/);
    } finally {
      if (blocker.listening) {
        await new Promise<void>((resolve) => blocker.close(() => resolve()));
      }
    }
  });
});

describe('launcher startup and shutdown', () => {
  it('runs main() when executed directly', async () => {
    // An empty cwd has no dist/, so a launcher that starts reports the missing build and exits 1.
    const emptyCwd = fs.mkdtempSync(path.join(os.tmpdir(), 'launcher-cwd-'));
    try {
      const child = spawn(
        process.execPath,
        ['--no-warnings', '--import', import.meta.resolve('tsx'), path.resolve('server', 'launcher.ts')],
        { cwd: emptyCwd, stdio: ['ignore', 'ignore', 'pipe'], timeout: 20_000 }
      );
      let stderr = '';
      child.stderr.on('data', (chunk: Buffer) => {
        stderr += chunk.toString('utf8');
      });
      const code = await new Promise<number | null>((resolve) => child.once('close', resolve));

      assert.equal(code, 1);
      assert.match(stderr, /Missing build output/);
    } finally {
      fs.rmSync(emptyCwd, { recursive: true, force: true });
    }
  });

  /** Real server whose OS refuses every fixed port with `code`; port 0 still binds. */
  function serverRefusingFixedPort(code: string): http.Server {
    const server = http.createServer();
    const realListen = server.listen.bind(server);
    server.listen = ((port: number, host: string) => {
      if (port === 0) {
        return realListen(port, host);
      }
      process.nextTick(() => server.emit('error', Object.assign(new Error(`listen ${code}`), { code })));
      return server;
    }) as typeof server.listen;
    return server;
  }

  for (const code of ['EADDRINUSE', 'EACCES']) {
    it(`falls back to an ephemeral port on ${code}`, async () => {
      const server = serverRefusingFixedPort(code);
      try {
        const boundPort = await startServer(server, 3001);
        assert.ok(boundPort > 0 && boundPort !== 3001);
        assert.equal(server.listening, true);
      } finally {
        server.close();
      }
    });
  }

  it('rejects other listen errors', async () => {
    await assert.rejects(startServer(serverRefusingFixedPort('EADDRNOTAVAIL'), 3001), /EADDRNOTAVAIL/);
  });

  /** Server holding one request that is never answered, so a plain close() cannot finish. */
  async function startHangingServer(): Promise<{ server: http.Server; client: http.ClientRequest }> {
    let onRequest = () => {};
    const requestReceived = new Promise<void>((resolve) => {
      onRequest = resolve;
    });
    const server = http.createServer(() => onRequest());
    const port = await startServer(server, 0);
    const client = http.request({ hostname: '127.0.0.1', port, path: '/' });
    client.on('error', () => {});
    client.end();
    await requestReceived;
    return { server, client };
  }

  it('exits with code 130 on a second Ctrl+C', async (t) => {
    t.mock.method(console, 'log', () => {});
    const { server, client } = await startHangingServer();
    const exitCodes: number[] = [];
    const shutdown = createShutdownHandler(server, (code) => exitCodes.push(code));
    try {
      shutdown('SIGINT');
      assert.deepEqual(exitCodes, []);
      shutdown('SIGINT');
      assert.deepEqual(exitCodes, [130]);
    } finally {
      client.destroy();
      server.closeAllConnections();
    }
  });

  it('force-closes lingering connections 2 seconds after shutdown', async (t) => {
    t.mock.method(console, 'log', () => {});
    const { server, client } = await startHangingServer();
    let deadline: NodeJS.Timeout | undefined;
    try {
      const startedAt = Date.now();
      const exitCode = await new Promise<number>((resolve, reject) => {
        deadline = setTimeout(() => reject(new Error('server did not close')), 5000);
        createShutdownHandler(server, resolve)('SIGINT');
      });
      assert.equal(exitCode, 0);
      assert.ok(Date.now() - startedAt >= 1900, 'in-flight requests get a 2 s grace period');
    } finally {
      clearTimeout(deadline);
      client.destroy();
      server.closeAllConnections();
    }
  });
});
