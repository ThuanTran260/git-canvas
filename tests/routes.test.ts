import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { after, afterEach, before, beforeEach, describe, it, mock } from 'node:test';

import { createApp } from '../server/index.js';
import { fetchContributionsViaGh, listGhRepos, type GhRunner } from '../server/services/ghCliService.js';
import { fetchContributions } from '../server/services/githubService.js';
import { HttpError } from '../server/services/httpError.js';
import { configureAppRoot, resetAppRoot, validateSafeRepoPath } from '../server/services/pathGuard.js';
import {
  configureStoragePaths,
  readConfig,
  resetStoragePaths,
  writeConfig,
} from '../server/services/storageService.js';

const SESSION = 'test-session-token-123456';

function send(
  port: number,
  method: string,
  requestPath: string,
  body?: unknown,
  headers: Record<string, string> = {}
): Promise<{ status: number; body: string; json: Record<string, any> }> {
  return new Promise((resolve, reject) => {
    const req = http.request(
      {
        hostname: '127.0.0.1',
        port,
        method,
        path: requestPath,
        headers: { 'Content-Type': 'application/json', 'X-App-Session': SESSION, ...headers },
      },
      (res) => {
        const chunks: Buffer[] = [];
        res.on('data', (chunk: Buffer) => chunks.push(chunk));
        res.on('end', () => {
          const text = Buffer.concat(chunks).toString('utf8');
          resolve({ status: res.statusCode ?? 0, body: text, json: JSON.parse(text) });
        });
      }
    );
    req.on('error', reject);
    if (body !== undefined) {
      req.write(JSON.stringify(body));
    }
    req.end();
  });
}

function mockFetch(impl: () => Promise<Response>): void {
  mock.method(globalThis, 'fetch', impl);
}

const htmlResponse = (html: string, status = 200) => async () => new Response(html, { status });
const jsonResponse = (payload: unknown, status = 200) => async () =>
  new Response(JSON.stringify(payload), { status });

const PUBLIC_HTML = `
<h2 id="js-contribution-activity-description" class="f4">
  1,315
  contributions in the last year
</h2>
<table>
  <tr>
    <td class="ContributionCalendar-day" data-date="2025-01-01" id="day-a" data-level="0"></td>
    <td class="ContributionCalendar-day" data-date="2025-01-02" id="day-b" data-level="2"></td>
    <td class="ContributionCalendar-day" data-date="2025-01-03" id="day-c" data-level="3"></td>
  </tr>
</table>
<tool-tip for="day-a" class="sr-only">No contributions on January 1st.</tool-tip>
<tool-tip for="day-b" class="sr-only">1,002 contributions on January 2nd.</tool-tip>
`;

const GRAPHQL_PAYLOAD = {
  data: {
    user: {
      contributionsCollection: {
        contributionCalendar: {
          totalContributions: 7,
          weeks: [
            {
              contributionDays: [
                { date: '2025-01-01', contributionCount: 0, contributionLevel: 'NONE' },
                { date: '2025-01-02', contributionCount: 7, contributionLevel: 'FOURTH_QUARTILE' },
              ],
            },
          ],
        },
      },
    },
  },
};

describe('githubService parsers and error statuses', () => {
  afterEach(() => mock.restoreAll());

  const publicFetch = () => fetchContributions({ username: 'octocat', year: '2025', authMode: 'public' });
  const patFetch = () =>
    fetchContributions({ username: 'octocat', year: '2025', token: 'ghp_inlineToken1234567890' });
  const hasStatus = (status: number) => (err: unknown) =>
    err instanceof HttpError && err.status === status;

  it('parses public HTML cells, tooltip counts, estimated counts and heading total', async () => {
    mockFetch(htmlResponse(PUBLIC_HTML));
    const result = await publicFetch();
    assert.equal(result.source, 'public-html');
    assert.equal(result.includesPrivate, false);
    assert.equal(result.isEstimatedCount, true);
    assert.equal(result.totalContributions, 1315);
    assert.deepEqual(result.days, {
      '2025-01-01': { date: '2025-01-01', count: 0, level: 0 },
      '2025-01-02': { date: '2025-01-02', count: 1002, level: 2 },
      '2025-01-03': { date: '2025-01-03', count: 6, level: 3 },
    });
  });

  it('parses a GraphQL response fetched with a token', async () => {
    mockFetch(jsonResponse(GRAPHQL_PAYLOAD));
    const result = await patFetch();
    assert.equal(result.source, 'graphql');
    assert.equal(result.includesPrivate, true);
    assert.equal(result.isEstimatedCount, false);
    assert.equal(result.totalContributions, 7);
    assert.deepEqual(result.days['2025-01-02'], { date: '2025-01-02', count: 7, level: 4 });
  });

  it('throws 404 for an unknown user (public HTML and GraphQL)', async () => {
    mockFetch(htmlResponse('', 404));
    await assert.rejects(publicFetch, hasStatus(404));

    mock.restoreAll();
    mockFetch(
      jsonResponse({
        data: { user: null },
        errors: [{ type: 'NOT_FOUND', message: "Could not resolve to a User with the login of 'octocat'." }],
      })
    );
    await assert.rejects(patFetch, hasStatus(404));
  });

  it('throws 502 for bad upstream responses', async () => {
    const cases: [() => Promise<Response>, () => Promise<unknown>][] = [
      [htmlResponse('', 500), publicFetch],
      [htmlResponse('<html>no table</html>'), publicFetch],
      [htmlResponse('', 503), patFetch],
      [htmlResponse('not json'), patFetch],
      [jsonResponse({ errors: [{ message: 'Something went wrong' }] }), patFetch],
      [jsonResponse({}), patFetch],
      [async () => Promise.reject(new TypeError('fetch failed')), publicFetch],
    ];
    for (const [response, run] of cases) {
      mock.restoreAll();
      mockFetch(response);
      await assert.rejects(run, hasStatus(502));
    }
  });

  it('throws 504 when the upstream request times out', async () => {
    mockFetch(async () => Promise.reject(new DOMException('aborted due to timeout', 'TimeoutError')));
    await assert.rejects(publicFetch, hasStatus(504));
    await assert.rejects(patFetch, hasStatus(504));
  });

  it('maps gh CLI failures to 404, 502 and 504', async () => {
    const failing =
      (error: Error): GhRunner =>
      async () => {
        throw error;
      };
    const viaGh = (runner: GhRunner) =>
      fetchContributionsViaGh({ username: 'octocat', year: '2025', runner });

    await assert.rejects(
      viaGh(failing(new Error("gh: Could not resolve to a User with the login of 'octocat'."))),
      hasStatus(404)
    );
    await assert.rejects(viaGh(failing(new Error('gh: HTTP 502'))), hasStatus(502));
    await assert.rejects(viaGh(async () => 'not json'), hasStatus(502));
    const timedOut = Object.assign(new Error('Command failed: gh api graphql'), { killed: true });
    await assert.rejects(viaGh(failing(timedOut)), hasStatus(504));
    await assert.rejects(listGhRepos({ runner: failing(timedOut) }), hasStatus(504));
    await assert.rejects(listGhRepos({ runner: async () => 'not json' }), hasStatus(502));
  });
});

describe('pathGuard hardening', () => {
  it('rejects /\\\\host\\share mixed-slash UNC before touching the filesystem', () => {
    const realpath = mock.method(fs.realpathSync, 'native');
    try {
      for (const input of ['/\\host\\share', '\\/host\\share']) {
        assert.throws(() => validateSafeRepoPath(input), /UNC/);
      }
      assert.equal(realpath.mock.callCount(), 0);
    } finally {
      mock.restoreAll();
    }
  });

  it('rejects tool .git/scripts/public/build/release', () => {
    const root = process.cwd();
    for (const dir of ['.git', 'scripts', 'public', 'build', 'release']) {
      for (const candidate of [path.join(root, dir), path.join(root, dir, 'nested')]) {
        assert.throws(() => validateSafeRepoPath(candidate, root), /bị chặn/, candidate);
      }
    }
  });
});

describe('API routes', () => {
  let storageDir: string;
  let repoBase: string;
  let defaultRepo: string;
  let server: http.Server;
  let port: number;

  before(async () => {
    const appResult = createApp({ sessionToken: SESSION });
    server = http.createServer(appResult.app);
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', () => resolve()));
    const address = server.address();
    assert.ok(address && typeof address === 'object');
    port = address.port;
    appResult.registerPort(port);
  });

  after(async () => {
    await new Promise<void>((resolve) => server.close(() => resolve()));
  });

  beforeEach(() => {
    storageDir = fs.mkdtempSync(path.join(os.tmpdir(), 'routes-storage-'));
    // Repos cannot live in os.tmpdir() (AppData is blocked), so use a scratch dir with its own app root.
    repoBase = fs.mkdtempSync(path.join(process.cwd(), '_temp-routes-'));
    configureAppRoot(path.join(repoBase, 'app-root'));
    defaultRepo = path.join(repoBase, 'default-repo');
    configureStoragePaths({
      configFile: path.join(storageDir, 'config.json'),
      historyFile: path.join(storageDir, 'history.json'),
      defaultRepoPath: defaultRepo,
    });
  });

  afterEach(() => {
    mock.restoreAll();
    resetStoragePaths();
    resetAppRoot();
    fs.rmSync(storageDir, { recursive: true, force: true });
    fs.rmSync(repoBase, { recursive: true, force: true });
  });

  it('config rejects non-numeric startHour with 400', async () => {
    await writeConfig({ startHour: 5 });
    const res = await send(port, 'POST', '/api/repo/config', { startHour: 'abc' });
    assert.equal(res.status, 400);
    assert.match(res.json.error, /startHour/);
    assert.equal((await readConfig()).startHour, 5);
  });

  it('config rejects every other wrongly typed field with 400', async () => {
    for (const body of [
      { endHour: 1.5 },
      { githubUsername: 5 },
      { repoPath: 5 },
      { messageTemplates: 'chore' },
      { messageTemplates: [1] },
    ]) {
      const res = await send(port, 'POST', '/api/repo/config', body);
      assert.equal(res.status, 400, JSON.stringify(body));
    }
  });

  it('preview rejects wrongly typed messageTemplates with 400', async () => {
    for (const messageTemplates of [[1], 'chore']) {
      const res = await send(port, 'POST', '/api/commits/preview', {
        entries: [{ date: '2025-01-02', count: 1 }],
        messageTemplates,
      });
      assert.equal(res.status, 400, JSON.stringify(messageTemplates));
      assert.equal(res.json.error, 'Giá trị messageTemplates phải là danh sách chuỗi.');
    }
  });

  it('config saves valid fields and ignores null ones', async () => {
    await writeConfig({ githubUsername: 'octocat' });
    const res = await send(port, 'POST', '/api/repo/config', {
      githubUsername: null,
      startHour: 7,
      endHour: 20,
      messageTemplates: ['chore: x'],
    });
    assert.equal(res.status, 200);
    const config = await readConfig();
    assert.deepEqual(
      [config.githubUsername, config.startHour, config.endHour, config.messageTemplates],
      ['octocat', 7, 20, ['chore: x']]
    );
  });

  it('repoPath non-string returns 400 json', async () => {
    for (const route of [
      '/api/commits/execute',
      '/api/commits/undo',
      '/api/repo/init',
      '/api/repo/author',
      '/api/repo/remote',
      '/api/repo/push',
    ]) {
      const res = await send(port, 'POST', route, { repoPath: 5 });
      assert.equal(res.status, 400, route);
      assert.equal(res.json.error, 'Đường dẫn repository không hợp lệ.', route);
    }
  });

  it('author rejects non-string name or email with 400 json', async () => {
    for (const body of [{ name: 5, email: 'a@b.c' }, { name: 'a', email: {} }]) {
      const res = await send(port, 'POST', '/api/repo/author', body);
      assert.equal(res.status, 400);
      assert.equal(res.json.error, 'Tên hoặc Email Git không hợp lệ.');
    }
  });

  it('init failure does not persist config', async () => {
    const notADirectory = path.join(repoBase, 'a-file');
    fs.writeFileSync(notADirectory, 'x');
    const res = await send(port, 'POST', '/api/repo/init', { repoPath: notADirectory });
    // A filesystem failure is not a validation error
    assert.equal(res.status, 500);
    assert.equal((await readConfig()).repoPath.toLowerCase(), defaultRepo.toLowerCase());
  });

  it('init then author succeed and persist the initialized path', async () => {
    const target = path.join(repoBase, 'new-repo');
    const init = await send(port, 'POST', '/api/repo/init', { repoPath: target });
    assert.equal(init.status, 200);
    assert.equal(init.json.status.isGitRepo, true);
    assert.equal((await readConfig()).repoPath.toLowerCase(), target.toLowerCase());

    const author = await send(port, 'POST', '/api/repo/author', {
      name: 'Tester',
      email: 'tester@example.com',
    });
    assert.equal(author.status, 200);
    assert.match(fs.readFileSync(path.join(target, '.git', 'config'), 'utf8'), /tester@example\.com/);
  });

  const contributions = (body: Record<string, unknown>, headers?: Record<string, string>) =>
    send(port, 'POST', '/api/github/contributions', { year: '2025', authMode: 'public', ...body }, headers);

  it('username containing 404 is not mapped to 404', async () => {
    mockFetch(htmlResponse('<html>no table</html>'));
    const res = await contributions({ username: 'user404' });
    assert.equal(res.status, 502);
    assert.match(res.json.error, /user404/);
  });

  it('missing user is mapped to 404', async () => {
    mockFetch(htmlResponse('', 404));
    assert.equal((await contributions({ username: 'ghost' })).status, 404);
  });

  it('contributions persist the username by default', async () => {
    mockFetch(htmlResponse(PUBLIC_HTML));
    assert.equal((await contributions({ username: 'octocat' })).status, 200);
    assert.equal((await readConfig()).githubUsername, 'octocat');
  });

  it('contributions with persistUsername false does not change stored githubUsername', async () => {
    await writeConfig({ githubUsername: 'original' });
    mockFetch(htmlResponse(PUBLIC_HTML));
    const res = await contributions({ username: 'octocat', persistUsername: false });
    assert.equal(res.status, 200);
    assert.equal((await readConfig()).githubUsername, 'original');
  });

  it('contributions rejects a non-boolean persistUsername with 400', async () => {
    mockFetch(htmlResponse(PUBLIC_HTML));
    const res = await contributions({ username: 'octocat', persistUsername: 'false' });
    assert.equal(res.status, 400);
  });

  it('contributions still succeed when persisting the username fails', async () => {
    // A directory in place of the config file makes the write fail
    fs.mkdirSync(path.join(storageDir, 'config.json'));
    const warn = mock.method(console, 'warn', () => undefined);
    mockFetch(htmlResponse(PUBLIC_HTML));
    const res = await contributions({ username: 'octocat' });
    assert.equal(res.status, 200);
    assert.equal(res.json.username, 'octocat');
    assert.equal(warn.mock.callCount(), 1);
  });
});
