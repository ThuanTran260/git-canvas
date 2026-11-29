export type TauriInvoker = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

let cachedSessionToken: string | null = null;
let pendingTokenPromise: Promise<string | null> | null = null;

/**
 * Returns true when running inside a Tauri v2 WebView2 shell.
 */
export function isTauriRuntime(): boolean {
  return (
    typeof window !== 'undefined' &&
    '__TAURI_INTERNALS__' in window &&
    window.__TAURI_INTERNALS__ !== undefined
  );
}

/**
 * Returns true when running inside either Tauri or the transitional Electron shell.
 */
export function isDesktopApp(): boolean {
  return isTauriRuntime() || Boolean(typeof window !== 'undefined' && window.desktopApi?.isElectron);
}

async function loadTauriInvoker(): Promise<TauriInvoker> {
  const { invoke } = await import('@tauri-apps/api/core');
  return <T>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args);
}

function toError(err: unknown): Error {
  if (err instanceof Error) return err;
  if (typeof err === 'string') return new Error(err);
  return new Error(String(err));
}

function compactArgs(args: Record<string, unknown>): Record<string, unknown> {
  const result: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(args)) {
    if (value !== undefined) {
      result[key] = value;
    }
  }
  return result;
}

function parseJsonBody(body?: BodyInit | null): Record<string, unknown> {
  if (typeof body !== 'string' || !body.trim()) {
    return {};
  }
  const parsed: unknown = JSON.parse(body);
  if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
    return parsed as Record<string, unknown>;
  }
  return {};
}

function parseRefreshParam(url: URL): boolean {
  const val = url.searchParams.get('refresh');
  return val === '1' || val === 'true';
}

interface MappedTauriCall {
  cmd: string;
  args: Record<string, unknown>;
}

function mapRestToTauriCommand(urlStr: string, options?: RequestInit): MappedTauriCall {
  const parsedUrl = new URL(urlStr, 'http://localhost');
  const pathname = parsedUrl.pathname;
  const method = (options?.method ?? 'GET').toUpperCase();
  const routeKey = `${method} ${pathname}`;

  switch (routeKey) {
    case 'POST /api/commits/preview': {
      const body = parseJsonBody(options?.body);
      return {
        cmd: 'commits_preview',
        args: compactArgs({
          entries: body.entries ?? [],
          startHour: body.startHour,
          endHour: body.endHour,
          messageTemplates: body.messageTemplates,
        }),
      };
    }
    case 'POST /api/commits/execute': {
      const body = parseJsonBody(options?.body);
      return {
        cmd: 'commits_execute',
        args: compactArgs({
          repoPath: body.repoPath,
          commits: body.commits ?? [],
          confirmLargeBatch: body.confirmLargeBatch,
        }),
      };
    }
    case 'POST /api/commits/undo': {
      const body = parseJsonBody(options?.body);
      return {
        cmd: 'commits_undo',
        args: compactArgs({ repoPath: body.repoPath }),
      };
    }
    case 'GET /api/commits/history':
      return { cmd: 'commits_history', args: {} };

    case 'GET /api/github/account':
      return {
        cmd: 'github_account',
        args: { forceRefresh: parseRefreshParam(parsedUrl) },
      };

    case 'GET /api/github/repos': {
      const rawLimit = parsedUrl.searchParams.get('limit');
      const parsedLimit = rawLimit !== null ? Number.parseInt(rawLimit, 10) : undefined;
      const limit =
        parsedLimit !== undefined && Number.isFinite(parsedLimit) ? parsedLimit : undefined;
      return {
        cmd: 'github_repos',
        args: compactArgs({
          limit,
          forceRefresh: parseRefreshParam(parsedUrl),
        }),
      };
    }

    case 'POST /api/github/contributions': {
      const body = parseJsonBody(options?.body);
      const headers = new Headers(options?.headers);
      const headerToken = headers.get('x-github-token')?.trim();
      const bodyToken = typeof body.token === 'string' ? body.token.trim() : '';
      const token = headerToken || bodyToken || undefined;
      return {
        cmd: 'github_contributions',
        args: compactArgs({
          username: typeof body.username === 'string' ? body.username : '',
          year: body.year,
          authMode: body.authMode,
          token,
        }),
      };
    }

    case 'GET /api/repo/config':
      return { cmd: 'repo_get_config', args: {} };

    case 'POST /api/repo/config': {
      const body = parseJsonBody(options?.body);
      return {
        cmd: 'repo_save_config',
        args: compactArgs({
          repoPath: body.repoPath,
          githubUsername: body.githubUsername,
          startHour: body.startHour,
          endHour: body.endHour,
          messageTemplates: body.messageTemplates,
        }),
      };
    }

    case 'GET /api/repo/status': {
      const rawPath = parsedUrl.searchParams.get('path');
      const path = rawPath !== null && rawPath.trim().length > 0 ? rawPath : undefined;
      return {
        cmd: 'repo_status',
        args: compactArgs({ path }),
      };
    }

    case 'POST /api/repo/init': {
      const body = parseJsonBody(options?.body);
      return {
        cmd: 'repo_init',
        args: compactArgs({ repoPath: body.repoPath }),
      };
    }

    case 'POST /api/repo/author': {
      const body = parseJsonBody(options?.body);
      return {
        cmd: 'repo_author',
        args: compactArgs({
          repoPath: body.repoPath,
          name: body.name,
          email: body.email,
        }),
      };
    }

    case 'POST /api/repo/remote': {
      const body = parseJsonBody(options?.body);
      return {
        cmd: 'repo_remote',
        args: compactArgs({
          repoPath: body.repoPath,
          remoteUrl: body.remoteUrl,
        }),
      };
    }

    case 'POST /api/repo/push': {
      const body = parseJsonBody(options?.body);
      return {
        cmd: 'repo_push',
        args: compactArgs({ repoPath: body.repoPath }),
      };
    }

    default:
      throw new Error(`Unsupported Tauri IPC route: ${routeKey}`);
  }
}

/**
 * Resolve the per-server-boot session token purely in RAM.
 * Reads the server-injected `<meta name="x-app-session">` first and falls back
 * to a deduplicated `GET /api/session` call in Vite dev mode.
 */
async function getSessionToken(): Promise<string | null> {
  if (cachedSessionToken !== null) {
    return cachedSessionToken;
  }

  if (typeof document !== 'undefined') {
    const meta = document.querySelector<HTMLMetaElement>('meta[name="x-app-session"]');
    const metaToken = meta?.getAttribute('content')?.trim() || '';
    if (metaToken) {
      cachedSessionToken = metaToken;
      return cachedSessionToken;
    }
  }

  if (!pendingTokenPromise) {
    pendingTokenPromise = fetch('/api/session', {
      method: 'GET',
      credentials: 'same-origin',
    })
      .then(async (res) => {
        if (!res.ok) return null;
        const payload = (await res.json()) as { token?: string; sessionToken?: string };
        const token = payload.token?.trim() || payload.sessionToken?.trim() || null;
        if (token) {
          cachedSessionToken = token;
        }
        return token;
      })
      .catch(() => null)
      .finally(() => {
        pendingTokenPromise = null;
      });
  }

  return pendingTokenPromise;
}

/**
 * Execute an API call via Tauri IPC when running in Tauri (or when a test `invoker` is provided),
 * or fall back to Express HTTP `fetch` with `Content-Type` and `X-App-Session` headers.
 */
export async function apiJson<T>(
  url: string,
  options?: RequestInit,
  invoker?: TauriInvoker
): Promise<T> {
  if (invoker || isTauriRuntime()) {
    const { cmd, args } = mapRestToTauriCommand(url, options);
    const fn = invoker ?? (await loadTauriInvoker());
    try {
      return await fn<T>(cmd, args);
    } catch (err) {
      throw toError(err);
    }
  }

  const token = await getSessionToken();
  const headers = new Headers(options?.headers);

  if (!headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json');
  }
  if (token) {
    headers.set('X-App-Session', token);
  }

  const res = await fetch(url, {
    credentials: 'same-origin',
    ...options,
    headers,
  });

  const raw = await res.text();
  let data: (T & { error?: string }) | null = null;

  if (raw) {
    try {
      data = JSON.parse(raw) as T & { error?: string };
    } catch {
      if (!res.ok) {
        throw new Error(`HTTP ${res.status}`);
      }
      throw new Error('Invalid JSON response');
    }
  }

  if (!res.ok) {
    throw new Error(data?.error || `HTTP ${res.status}`);
  }

  return (data ?? {}) as T;
}

/**
 * Open the native desktop folder picker via Tauri IPC or transitional Electron preload bridge.
 */
export async function pickDesktopFolder(
  invoker?: TauriInvoker
): Promise<{ path: string | null; error?: string }> {
  if (invoker || isTauriRuntime()) {
    const fn = invoker ?? (await loadTauriInvoker());
    try {
      return await fn<{ path: string | null; error?: string }>('pick_repo_folder', {});
    } catch (err) {
      throw toError(err);
    }
  }

  if (typeof window !== 'undefined' && window.desktopApi?.pickRepoFolder) {
    return window.desktopApi.pickRepoFolder();
  }

  return { path: null };
}

/**
 * Reveal the hidden Tauri main window after the first frontend paint (anti-flash mount).
 * No-op in browser or Electron dev mode; swallows non-fatal errors.
 */
export async function notifyTauriReady(invoker?: TauriInvoker): Promise<void> {
  if (!invoker && !isTauriRuntime()) {
    return;
  }
  try {
    const fn = invoker ?? (await loadTauriInvoker());
    await fn<void>('show_main_window', {});
  } catch {
    // Non-fatal: window may already be visible or running outside Tauri
  }
}
