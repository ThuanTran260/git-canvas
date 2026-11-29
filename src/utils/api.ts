export type TauriInvoker = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

let cachedSessionToken: string | null = null;
let pendingTokenPromise: Promise<string | null> | null = null;

const REQUEST_TIMEOUT_MS = 30_000;
// Routes that change the repository must outlast the server's worst case (push alone is 120s):
// giving up early would invite the user to run an operation that is still in progress
const LONG_TIMEOUT_MS = 150_000;
const LONG_RUNNING_PATHS = new Set([
  '/api/repo/push',
  '/api/commits/execute',
  '/api/commits/undo',
]);
const INTEGER_BODY_KEYS = new Set(['startHour', 'endHour', 'count']);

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
 * Returns true when running inside the desktop (Tauri) shell.
 */
export function isDesktopApp(): boolean {
  return isTauriRuntime();
}

async function loadTauriInvoker(): Promise<TauriInvoker> {
  const { invoke } = await import('@tauri-apps/api/core');
  return <T>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args);
}

/** The request timed out or the connection failed, so the server may still have applied it. */
export class TransportError extends Error {
  override name = 'TransportError';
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

/**
 * Truncate fractional hours and commit counts: the Rust commands deserialize them as
 * integers and reject the whole call otherwise.
 */
function withIntegerFields(options?: RequestInit): RequestInit | undefined {
  if (typeof options?.body !== 'string' || !options.body.trim()) {
    return options;
  }
  const parsed: unknown = JSON.parse(options.body, (key, value: unknown) =>
    INTEGER_BODY_KEYS.has(key) && typeof value === 'number' ? Math.trunc(value) : value
  );
  return { ...options, body: JSON.stringify(parsed) };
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
          persistUsername: body.persistUsername,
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
 * Pass a token the server `rejected` to drop it and resolve a fresh one.
 */
async function getSessionToken(rejected?: string | null): Promise<string | null> {
  if (rejected && cachedSessionToken === rejected) {
    cachedSessionToken = null;
  }
  if (cachedSessionToken !== null) {
    return cachedSessionToken;
  }

  if (typeof document !== 'undefined') {
    const meta = document.querySelector<HTMLMetaElement>('meta[name="x-app-session"]');
    const metaToken = meta?.getAttribute('content')?.trim() || '';
    if (metaToken && metaToken !== rejected) {
      cachedSessionToken = metaToken;
      return cachedSessionToken;
    }
  }

  if (!pendingTokenPromise) {
    pendingTokenPromise = fetch('/api/session', {
      method: 'GET',
      credentials: 'same-origin',
      signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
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

interface HttpReply {
  ok: boolean;
  status: number;
  raw: string;
}

async function sendHttp(
  url: string,
  options: RequestInit | undefined,
  token: string | null
): Promise<HttpReply> {
  const headers = new Headers(options?.headers);

  if (!headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json');
  }
  if (token) {
    headers.set('X-App-Session', token);
  }

  const { pathname } = new URL(url, 'http://localhost');
  const timeoutMs = LONG_RUNNING_PATHS.has(pathname) ? LONG_TIMEOUT_MS : REQUEST_TIMEOUT_MS;

  try {
    const res = await fetch(url, {
      credentials: 'same-origin',
      ...options,
      headers,
      signal: AbortSignal.timeout(timeoutMs),
    });
    return { ok: res.ok, status: res.status, raw: await res.text() };
  } catch (err) {
    if (err instanceof Error && err.name === 'TimeoutError') {
      throw new TransportError(
        `Yêu cầu quá thời gian chờ (${timeoutMs / 1000} giây). Thao tác có thể vẫn đang chạy trên máy chủ; hãy kiểm tra trạng thái trước khi thử lại.`
      );
    }
    if (err instanceof TypeError) {
      throw new TransportError(
        'Không kết nối được tới máy chủ cục bộ. Hãy kiểm tra máy chủ đang chạy rồi thử lại.'
      );
    }
    throw toError(err);
  }
}

type ApiPayload<T> = (T & { error?: string }) | null;

function parseReply<T>(reply: HttpReply): ApiPayload<T> {
  if (!reply.raw) return null;
  try {
    return JSON.parse(reply.raw) as ApiPayload<T>;
  } catch {
    throw new Error(reply.ok ? 'Máy chủ trả về JSON không hợp lệ.' : `HTTP ${reply.status}`);
  }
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
  const request = withIntegerFields(options);

  if (invoker || isTauriRuntime()) {
    const { cmd, args } = mapRestToTauriCommand(url, request);
    const fn = invoker ?? (await loadTauriInvoker());
    try {
      return await fn<T>(cmd, args);
    } catch (err) {
      throw toError(err);
    }
  }

  const token = await getSessionToken();
  let reply = await sendHttp(url, request, token);
  let data = parseReply<T>(reply);

  // A restarted server issues a new token: refresh it and retry exactly once.
  // The rejected request never reached a handler, so retrying a mutation is safe.
  if (reply.status === 403 && data?.error?.includes('X-App-Session')) {
    const freshToken = await getSessionToken(token);
    if (freshToken && freshToken !== token) {
      reply = await sendHttp(url, request, freshToken);
      data = parseReply<T>(reply);
    }
  }

  if (!reply.ok) {
    throw new Error(data?.error || `HTTP ${reply.status}`);
  }
  if (data === null) {
    throw new Error('Máy chủ trả về phản hồi rỗng. Hãy thử lại.');
  }

  return data as T;
}

/**
 * Open the native desktop folder picker via Tauri IPC. Resolves to no path in a plain browser.
 */
export async function pickDesktopFolder(
  invoker?: TauriInvoker
): Promise<{ path: string | null; error?: string }> {
  if (!invoker && !isTauriRuntime()) {
    return { path: null };
  }
  const fn = invoker ?? (await loadTauriInvoker());
  try {
    return await fn<{ path: string | null; error?: string }>('pick_repo_folder', {});
  } catch (err) {
    throw toError(err);
  }
}

/**
 * Reveal the hidden Tauri main window after the first frontend paint (anti-flash mount).
 * No-op in a plain browser; swallows non-fatal errors.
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
