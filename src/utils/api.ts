let cachedSessionToken: string | null = null;
let pendingTokenPromise: Promise<string | null> | null = null;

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
 * Fetch JSON from local API routes with automatic `Content-Type` and `X-App-Session` headers.
 */
export async function apiJson<T>(url: string, options?: RequestInit): Promise<T> {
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
