import assert from 'node:assert/strict';
import fs from 'node:fs';
import { describe, it } from 'node:test';

import * as apiModule from '../src/utils/api.js';

interface SpyCall {
  cmd: string;
  args: Record<string, unknown> | undefined;
}

function createSpyInvoker(
  impl?: (cmd: string, args?: Record<string, unknown>) => unknown | Promise<unknown>
) {
  const calls: SpyCall[] = [];
  const invoker = async <T>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
    calls.push({ cmd, args });
    if (impl) {
      return (await impl(cmd, args)) as T;
    }
    return {} as T;
  };
  return { invoker, calls };
}

async function withMockGlobals(
  overrides: {
    window?: unknown;
    fetch?: typeof globalThis.fetch;
  },
  fn: () => Promise<void> | void
): Promise<void> {
  const g = globalThis as Record<string, unknown>;
  const hadWindow = Object.prototype.hasOwnProperty.call(g, 'window');
  const prevWindow = g.window;
  const hadFetch = Object.prototype.hasOwnProperty.call(g, 'fetch');
  const prevFetch = g.fetch;

  if ('window' in overrides) {
    if (overrides.window === undefined) {
      delete g.window;
    } else {
      g.window = overrides.window;
    }
  }
  if ('fetch' in overrides) {
    if (overrides.fetch === undefined) {
      delete g.fetch;
    } else {
      g.fetch = overrides.fetch;
    }
  }

  try {
    await fn();
  } finally {
    if (hadWindow) {
      g.window = prevWindow;
    } else {
      delete g.window;
    }
    if (hadFetch) {
      g.fetch = prevFetch;
    } else {
      delete g.fetch;
    }
  }
}

const SESSION_ERROR = 'Thiếu hoặc sai mã phiên làm việc X-App-Session.';

function jsonResponse(payload: unknown, status = 200): Response {
  return new Response(JSON.stringify(payload), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function createRecordingFetch() {
  const sent: Array<{ url: string; body: Record<string, unknown>; signal?: AbortSignal | null }> =
    [];
  const fetch = (async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const url = String(input);
    if (url === '/api/session') return jsonResponse({ token: 'sess_recording' });
    sent.push({
      url,
      body: typeof init?.body === 'string' ? JSON.parse(init.body) : {},
      signal: init?.signal,
    });
    return jsonResponse({ ok: true });
  }) as typeof globalThis.fetch;
  return { sent, fetch };
}

describe('Task 6 — Dual-Transport Adapter (Tauri IPC + Express HTTP)', () => {
  it('maps all 14 REST routes to exact Tauri commands with flat camelCase args', async () => {
    const { apiJson } = apiModule as unknown as {
      apiJson: <T>(
        url: string,
        options?: RequestInit,
        invoker?: <R>(cmd: string, args?: Record<string, unknown>) => Promise<R>
      ) => Promise<T>;
    };

    const { invoker, calls } = createSpyInvoker();

    await apiJson('/api/commits/preview', {
      method: 'POST',
      body: JSON.stringify({
        entries: [{ date: '2026-01-10', count: 2 }],
        startHour: 9,
        endHour: 18,
        messageTemplates: ['chore: update {date}'],
      }),
    }, invoker);

    await apiJson('/api/commits/execute', {
      method: 'POST',
      body: JSON.stringify({
        repoPath: 'C:\\Repo',
        commits: [{ date: '2026-01-10', isoTimestamp: '2026-01-10T10:00:00Z', message: 'chore' }],
        confirmLargeBatch: true,
      }),
    }, invoker);

    await apiJson('/api/commits/undo', {
      method: 'POST',
      body: JSON.stringify({ repoPath: 'C:\\Repo' }),
    }, invoker);

    await apiJson('/api/commits/history', undefined, invoker);

    await apiJson('/api/github/account', undefined, invoker);
    await apiJson('/api/github/account?refresh=1', undefined, invoker);

    await apiJson('/api/github/repos', undefined, invoker);
    await apiJson('/api/github/repos?limit=25&refresh=1', undefined, invoker);

    await apiJson('/api/github/contributions', {
      method: 'POST',
      headers: { 'X-GitHub-Token': 'ghp_abc' },
      body: JSON.stringify({ username: 'octocat', year: '2025', authMode: 'pat' }),
    }, invoker);

    await apiJson('/api/github/contributions', {
      method: 'POST',
      headers: new Headers({ 'x-github-token': 'ghp_headers' }),
      body: JSON.stringify({ username: 'hubot', year: 'last-year', authMode: 'pat' }),
    }, invoker);

    await apiJson('/api/repo/config', undefined, invoker);

    await apiJson('/api/repo/config', {
      method: 'POST',
      body: JSON.stringify({
        repoPath: 'C:\\Repo',
        githubUsername: 'octocat',
        startHour: 10,
        endHour: 20,
        messageTemplates: ['feat: {date}'],
      }),
    }, invoker);

    await apiJson('/api/repo/status?path=C%3A%5CRepo', undefined, invoker);
    await apiJson('/api/repo/status', undefined, invoker);

    await apiJson('/api/repo/init', {
      method: 'POST',
      body: JSON.stringify({ repoPath: 'C:\\Repo' }),
    }, invoker);

    await apiJson('/api/repo/author', {
      method: 'POST',
      body: JSON.stringify({ repoPath: 'C:\\Repo', name: 'Octo', email: 'octo@example.com' }),
    }, invoker);

    await apiJson('/api/repo/remote', {
      method: 'POST',
      body: JSON.stringify({ repoPath: 'C:\\Repo', remoteUrl: 'https://github.com/octo/repo.git' }),
    }, invoker);

    await apiJson('/api/repo/push', {
      method: 'POST',
      body: JSON.stringify({ repoPath: 'C:\\Repo' }),
    }, invoker);

    assert.deepEqual(calls, [
      {
        cmd: 'commits_preview',
        args: {
          entries: [{ date: '2026-01-10', count: 2 }],
          startHour: 9,
          endHour: 18,
          messageTemplates: ['chore: update {date}'],
        },
      },
      {
        cmd: 'commits_execute',
        args: {
          repoPath: 'C:\\Repo',
          commits: [{ date: '2026-01-10', isoTimestamp: '2026-01-10T10:00:00Z', message: 'chore' }],
          confirmLargeBatch: true,
        },
      },
      {
        cmd: 'commits_undo',
        args: { repoPath: 'C:\\Repo' },
      },
      {
        cmd: 'commits_history',
        args: {},
      },
      {
        cmd: 'github_account',
        args: { forceRefresh: false },
      },
      {
        cmd: 'github_account',
        args: { forceRefresh: true },
      },
      {
        cmd: 'github_repos',
        args: { forceRefresh: false },
      },
      {
        cmd: 'github_repos',
        args: { limit: 25, forceRefresh: true },
      },
      {
        cmd: 'github_contributions',
        args: { username: 'octocat', year: '2025', authMode: 'pat', token: 'ghp_abc' },
      },
      {
        cmd: 'github_contributions',
        args: { username: 'hubot', year: 'last-year', authMode: 'pat', token: 'ghp_headers' },
      },
      {
        cmd: 'repo_get_config',
        args: {},
      },
      {
        cmd: 'repo_save_config',
        args: {
          repoPath: 'C:\\Repo',
          githubUsername: 'octocat',
          startHour: 10,
          endHour: 20,
          messageTemplates: ['feat: {date}'],
        },
      },
      {
        cmd: 'repo_status',
        args: { path: 'C:\\Repo' },
      },
      {
        cmd: 'repo_status',
        args: {},
      },
      {
        cmd: 'repo_init',
        args: { repoPath: 'C:\\Repo' },
      },
      {
        cmd: 'repo_author',
        args: { repoPath: 'C:\\Repo', name: 'Octo', email: 'octo@example.com' },
      },
      {
        cmd: 'repo_remote',
        args: { repoPath: 'C:\\Repo', remoteUrl: 'https://github.com/octo/repo.git' },
      },
      {
        cmd: 'repo_push',
        args: { repoPath: 'C:\\Repo' },
      },
    ]);
  });

  it('wraps Tauri string rejections in Error and rejects unknown routes cleanly', async () => {
    const { apiJson } = apiModule as unknown as {
      apiJson: <T>(
        url: string,
        options?: RequestInit,
        invoker?: <R>(cmd: string, args?: Record<string, unknown>) => Promise<R>
      ) => Promise<T>;
    };

    const { invoker } = createSpyInvoker(async () => {
      throw 'Repo không tồn tại hoặc bị từ chối';
    });

    await assert.rejects(
      () => apiJson('/api/repo/config', undefined, invoker),
      (err: unknown) => err instanceof Error && err.message === 'Repo không tồn tại hoặc bị từ chối'
    );

    await assert.rejects(
      () => apiJson('/api/unknown', undefined, invoker),
      (err: unknown) => err instanceof Error && /unknown/i.test(err.message)
    );
  });

  it('falls back to fetch with X-App-Session header in browser mode', async () => {
    const fetchCalls: Array<{ url: string; headers: Record<string, string> }> = [];
    const mockFetch = (async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
      const url = typeof input === 'string' ? input : input.toString();
      const hdrs = new Headers(init?.headers);
      const headerObj: Record<string, string> = {};
      hdrs.forEach((value, key) => {
        headerObj[key] = value;
      });
      fetchCalls.push({ url, headers: headerObj });

      if (url === '/api/session') {
        return new Response(JSON.stringify({ sessionToken: 'sess_test_token' }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      return new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    }) as typeof globalThis.fetch;

    await withMockGlobals({ window: undefined, fetch: mockFetch }, async () => {
      assert.equal(apiModule.isTauriRuntime(), false);
      const res = await apiModule.apiJson<{ ok: boolean }>('/api/repo/config');
      assert.deepEqual(res, { ok: true });
    });

    const apiCall = fetchCalls.find((c) => c.url === '/api/repo/config');
    assert.ok(apiCall, 'Expected fetch call to /api/repo/config');
    assert.equal(apiCall.headers['x-app-session'], 'sess_test_token');
    assert.equal(apiCall.headers['content-type'], 'application/json');
  });

  it('detects runtime and handles pickDesktopFolder + notifyTauriReady across Tauri and browser', async () => {
    // 1. Tauri runtime detection
    await withMockGlobals({ window: { __TAURI_INTERNALS__: {} } }, () => {
      assert.equal(apiModule.isTauriRuntime(), true);
      assert.equal(apiModule.isDesktopApp(), true);
    });

    // 2. Plain browser mode
    await withMockGlobals({ window: undefined }, async () => {
      assert.equal(apiModule.isTauriRuntime(), false);
      assert.equal(apiModule.isDesktopApp(), false);
      const picked = await apiModule.pickDesktopFolder();
      assert.deepEqual(picked, { path: null });
      await apiModule.notifyTauriReady();
    });

    // 3. Tauri invoker for pickDesktopFolder & notifyTauriReady
    const { invoker, calls } = createSpyInvoker((cmd) => {
      if (cmd === 'pick_repo_folder') {
        return { path: 'C:\\TauriRepo', error: undefined };
      }
      return undefined;
    });

    const tauriPicked = await apiModule.pickDesktopFolder(invoker);
    assert.deepEqual(tauriPicked, { path: 'C:\\TauriRepo', error: undefined });

    await apiModule.notifyTauriReady(invoker);
    assert.deepEqual(calls, [
      { cmd: 'pick_repo_folder', args: {} },
      { cmd: 'show_main_window', args: {} },
    ]);

    // 4. notifyTauriReady swallows non-fatal errors cleanly
    const { invoker: failingInvoker } = createSpyInvoker(async () => {
      throw 'window not ready';
    });
    await assert.doesNotReject(() => apiModule.notifyTauriReady(failingInvoker));
  });

  it('retries once after 403 session error with refreshed token', async () => {
    let validToken: string | null = null; // null = accept any token (warm the cache)
    const apiTokens: Array<string | null> = [];
    let sessionFetches = 0;
    const mockFetch = (async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
      if (String(input) === '/api/session') {
        sessionFetches += 1;
        return jsonResponse({ token: validToken ?? 'sess_before_restart' });
      }
      const sent = new Headers(init?.headers).get('x-app-session');
      apiTokens.push(sent);
      if (validToken !== null && sent !== validToken) {
        return jsonResponse({ error: SESSION_ERROR }, 403);
      }
      return jsonResponse({ ok: true });
    }) as typeof globalThis.fetch;

    await withMockGlobals({ window: undefined, fetch: mockFetch }, async () => {
      await apiModule.apiJson('/api/repo/config');
      const staleToken = apiTokens[0];
      apiTokens.length = 0;
      sessionFetches = 0;

      // Server restarted: new session token
      validToken = 'sess_after_restart';
      const results = await Promise.all([
        apiModule.apiJson('/api/repo/config'),
        apiModule.apiJson('/api/repo/status'),
      ]);
      assert.deepEqual(results, [{ ok: true }, { ok: true }]);
      assert.deepEqual(apiTokens, [
        staleToken,
        staleToken,
        'sess_after_restart',
        'sess_after_restart',
      ]);
      assert.equal(sessionFetches, 1);
    });
  });

  it('gives up after one session retry and never retries other 403 errors', async () => {
    let apiCalls = 0;
    let sessionCount = 0;
    let errorMessage = SESSION_ERROR;
    const mockFetch = (async (input: RequestInfo | URL): Promise<Response> => {
      if (String(input) === '/api/session') {
        sessionCount += 1;
        return jsonResponse({ token: `sess_rotating_${sessionCount}` });
      }
      apiCalls += 1;
      return jsonResponse({ error: errorMessage }, 403);
    }) as typeof globalThis.fetch;

    await withMockGlobals({ window: undefined, fetch: mockFetch }, async () => {
      await assert.rejects(() => apiModule.apiJson('/api/repo/config'), { message: SESSION_ERROR });
      assert.equal(apiCalls, 2);

      apiCalls = 0;
      errorMessage = 'Origin không được phép truy cập.';
      await assert.rejects(() => apiModule.apiJson('/api/repo/config'), { message: errorMessage });
      assert.equal(apiCalls, 1);
    });
  });

  it('persistUsername forwarded to tauri and express', async () => {
    const body = JSON.stringify({
      username: 'octocat',
      year: 'last-year',
      authMode: 'gh',
      persistUsername: false,
    });

    const { invoker, calls } = createSpyInvoker();
    await apiModule.apiJson('/api/github/contributions', { method: 'POST', body }, invoker);
    assert.deepEqual(calls, [
      {
        cmd: 'github_contributions',
        args: { username: 'octocat', year: 'last-year', authMode: 'gh', persistUsername: false },
      },
    ]);

    const { sent, fetch: mockFetch } = createRecordingFetch();
    await withMockGlobals({ window: undefined, fetch: mockFetch }, async () => {
      await apiModule.apiJson('/api/github/contributions', { method: 'POST', body });
    });
    assert.equal(sent.at(-1)?.body.persistUsername, false);
  });

  it('fractional hour is truncated', async () => {
    const body = JSON.stringify({
      entries: [{ date: '2026-01-10', count: 2.9 }],
      startHour: 9.7,
      endHour: 18.2,
      messageTemplates: ['chore'],
    });
    const expected = {
      entries: [{ date: '2026-01-10', count: 2 }],
      startHour: 9,
      endHour: 18,
      messageTemplates: ['chore'],
    };

    const { invoker, calls } = createSpyInvoker();
    await apiModule.apiJson('/api/commits/preview', { method: 'POST', body }, invoker);
    await apiModule.apiJson(
      '/api/repo/config',
      { method: 'POST', body: JSON.stringify({ startHour: 10.5, endHour: 20.99 }) },
      invoker
    );
    assert.deepEqual(calls[0].args, expected);
    assert.deepEqual(calls[1].args, { startHour: 10, endHour: 20 });

    const { sent, fetch: mockFetch } = createRecordingFetch();
    await withMockGlobals({ window: undefined, fetch: mockFetch }, async () => {
      await apiModule.apiJson('/api/commits/preview', { method: 'POST', body });
    });
    assert.deepEqual(sent.at(-1)?.body, expected);
  });

  for (const [route, method, expectedMs] of [
    ['/api/repo/push', 'POST', 150000],
    ['/api/commits/execute', 'POST', 150000],
    ['/api/commits/undo', 'POST', 150000],
    ['/api/commits/preview', 'POST', 30000],
    ['/api/repo/status', 'GET', 30000],
  ] as const) {
    it(`uses a ${expectedMs} ms client timeout for ${method} ${route}`, async () => {
      const requested: number[] = [];
      const originalTimeout = AbortSignal.timeout;
      const { sent, fetch: mockFetch } = createRecordingFetch();
      try {
        await withMockGlobals({ window: undefined, fetch: mockFetch }, async () => {
          await apiModule.apiJson('/api/repo/config'); // resolve the session token first
          AbortSignal.timeout = (ms: number) => {
            requested.push(ms);
            return originalTimeout.call(AbortSignal, ms);
          };
          await apiModule.apiJson(route, method === 'POST' ? { method, body: '{}' } : undefined);
        });
      } finally {
        AbortSignal.timeout = originalTimeout;
      }
      assert.deepEqual(requested, [expectedMs]);
      assert.equal(sent.at(-1)?.url, route);
      assert.ok(sent.at(-1)?.signal instanceof AbortSignal);
    });
  }

  it('reports timeouts and unreachable servers in Vietnamese', async () => {
    let failure: Error = new DOMException('timed out', 'TimeoutError');
    const mockFetch = (async (input: RequestInfo | URL): Promise<Response> => {
      if (String(input) === '/api/session') return jsonResponse({ token: 'sess_any' });
      throw failure;
    }) as typeof globalThis.fetch;

    await withMockGlobals({ window: undefined, fetch: mockFetch }, async () => {
      await assert.rejects(() => apiModule.apiJson('/api/repo/config'), {
        message: /quá thời gian chờ \(30 giây\)/,
      });
      failure = new TypeError('Failed to fetch');
      await assert.rejects(() => apiModule.apiJson('/api/repo/config'), {
        message: /Không kết nối được/,
      });
    });
  });

  it('throws on an empty 2xx body instead of returning an empty object', async () => {
    const mockFetch = (async (input: RequestInfo | URL): Promise<Response> => {
      if (String(input) === '/api/session') return jsonResponse({ token: 'sess_any' });
      return new Response('', { status: 200 });
    }) as typeof globalThis.fetch;

    await withMockGlobals({ window: undefined, fetch: mockFetch }, async () => {
      await assert.rejects(() => apiModule.apiJson('/api/repo/config'), {
        message: /phản hồi rỗng/,
      });
    });
  });
});

interface RouteCommandRow {
  route: string;
  command: string;
  args: string[];
  query?: string;
  body?: Record<string, unknown>;
  headers?: Record<string, string>;
}

interface RouteContract {
  routeCommandMap: RouteCommandRow[];
  commandsWithoutRoute: string[];
}

const readSource = (file: string): string => fs.readFileSync(file, 'utf8');

/** Command name -> sorted IPC argument names, as the frontend must spell them (camelCase). */
function parseTauriCommands(): Map<string, string[]> {
  const source = readSource('src-tauri/src/commands.rs');
  const pattern = /#\[tauri::command\]\s*pub\s+(?:async\s+)?fn\s+(\w+)\s*\(([^)]*)\)/g;
  const commands = new Map<string, string[]>();
  for (const [, name, params] of source.matchAll(pattern)) {
    const args = params
      // Commas inside generics such as State<'_, AppState> do not separate parameters
      .split(/,(?![^<]*>)/)
      .map((param) => param.trim())
      .filter(Boolean)
      .map((param) => param.split(/:\s+/))
      // Injected by Tauri itself, never sent by the caller
      .filter(([, type]) => !/^(?:State<|AppHandle|WebviewWindow)/.test(type))
      .map(([param]) => param.replace(/_(\w)/g, (_, c: string) => c.toUpperCase()));
    commands.set(name, args.sort());
  }
  // A command this parser cannot read must fail the test instead of silently dropping out.
  assert.equal(commands.size, source.match(/#\[tauri::command/g)?.length);
  return commands;
}

/** "METHOD /full/path" of every route in server/routes, prefixed as server/index.ts mounts it. */
function parseExpressRoutes(): string[] {
  const mounts = new Map(
    [...readSource('server/index.ts').matchAll(/app\.use\('([^']+)',\s*(\w+Router)\)/g)].map(
      ([, prefix, router]) => [router, prefix]
    )
  );
  const pattern = /(\w+Router)\.(get|post|put|patch|delete|all)\(\s*['"`]([^'"`]+)/g;
  const routes: string[] = [];
  for (const file of fs.readdirSync('server/routes')) {
    for (const [, router, method, route] of readSource(`server/routes/${file}`).matchAll(pattern)) {
      const prefix = mounts.get(router);
      assert.ok(prefix, `${router} is not mounted in server/index.ts`);
      routes.push(`${method.toUpperCase()} ${prefix}${route}`);
    }
  }
  return routes;
}

describe('Express route <-> Tauri command contract', () => {
  const contract = JSON.parse(
    readSource('tests/fixtures/contract-vectors.json')
  ) as RouteContract;

  it('maps every route registered in server/routes exactly once', () => {
    const mapped = contract.routeCommandMap.map((row) => row.route);
    assert.deepEqual([...mapped].sort(), parseExpressRoutes().sort());
  });

  it('maps every #[tauri::command] with its exact argument names', () => {
    const commands = parseTauriCommands();
    const mapped = contract.routeCommandMap.map((row) => row.command);
    assert.deepEqual(
      [...mapped, ...contract.commandsWithoutRoute].sort(),
      [...commands.keys()].sort()
    );
    for (const row of contract.routeCommandMap) {
      assert.deepEqual([...row.args].sort(), commands.get(row.command), row.command);
    }
  });

  it('sends each mapped route to its command with every argument', async () => {
    for (const row of contract.routeCommandMap) {
      const [method, pathname] = row.route.split(' ');
      const { invoker, calls } = createSpyInvoker();
      await apiModule.apiJson(
        `${pathname}${row.query ?? ''}`,
        {
          method,
          headers: row.headers,
          body: row.body ? JSON.stringify(row.body) : undefined,
        },
        invoker
      );
      assert.equal(calls[0].cmd, row.command, row.route);
      assert.deepEqual(Object.keys(calls[0].args ?? {}).sort(), [...row.args].sort(), row.route);
    }
  });
});
