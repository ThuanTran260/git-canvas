import assert from 'node:assert/strict';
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
        commits: [{ date: '2026-01-10', timestampIso: '2026-01-10T10:00:00Z', message: 'chore' }],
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
          commits: [{ date: '2026-01-10', timestampIso: '2026-01-10T10:00:00Z', message: 'chore' }],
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

  it('detects runtime and handles pickDesktopFolder + notifyTauriReady across Tauri, Electron, and browser', async () => {
    // 1. Tauri runtime detection
    await withMockGlobals({ window: { __TAURI_INTERNALS__: {} } }, () => {
      assert.equal(apiModule.isTauriRuntime(), true);
      assert.equal(apiModule.isDesktopApp(), true);
    });

    // 2. Electron runtime detection + folder picker fallback
    await withMockGlobals(
      {
        window: {
          desktopApi: {
            isElectron: true,
            pickRepoFolder: async () => ({ path: 'C:\\ElectronRepo' }),
          },
        },
      },
      async () => {
        assert.equal(apiModule.isTauriRuntime(), false);
        assert.equal(apiModule.isDesktopApp(), true);
        const picked = await apiModule.pickDesktopFolder();
        assert.deepEqual(picked, { path: 'C:\\ElectronRepo' });
      }
    );

    // 3. Plain browser mode
    await withMockGlobals({ window: undefined }, async () => {
      assert.equal(apiModule.isTauriRuntime(), false);
      assert.equal(apiModule.isDesktopApp(), false);
      const picked = await apiModule.pickDesktopFolder();
      assert.deepEqual(picked, { path: null });
      await apiModule.notifyTauriReady();
    });

    // 4. Tauri invoker for pickDesktopFolder & notifyTauriReady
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

    // 5. notifyTauriReady swallows non-fatal errors cleanly
    const { invoker: failingInvoker } = createSpyInvoker(async () => {
      throw 'window not ready';
    });
    await assert.doesNotReject(() => apiModule.notifyTauriReady(failingInvoker));
  });
});
