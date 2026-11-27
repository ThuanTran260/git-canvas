import { Router } from 'express';
import { getGhAccountStatus, listGhRepos } from '../services/ghCliService.js';
import { fetchContributions } from '../services/githubService.js';
import { redactSecrets } from '../services/pathGuard.js';
import { writeConfig } from '../services/storageService.js';

export const githubRouter = Router();

function toSafeError(err: unknown, fallback: string): string {
  const message = err instanceof Error ? err.message : fallback;
  return redactSecrets(message);
}

function parseAuthMode(raw: unknown): 'gh' | 'public' | 'pat' | undefined {
  if (raw === 'gh' || raw === 'public' || raw === 'pat') {
    return raw;
  }
  return undefined;
}

githubRouter.get('/account', async (req, res) => {
  try {
    const forceRefresh = req.query.refresh === '1';
    const account = await getGhAccountStatus({ forceRefresh });
    res.json(account);
  } catch (err) {
    res.status(500).json({ error: toSafeError(err, 'Không thể kiểm tra tài khoản GitHub CLI.') });
  }
});

githubRouter.get('/repos', async (req, res) => {
  try {
    const forceRefresh = req.query.refresh === '1';
    const rawLimit = typeof req.query.limit === 'string' ? Number.parseInt(req.query.limit, 10) : undefined;
    const repos = await listGhRepos({
      limit: Number.isFinite(rawLimit) ? rawLimit : undefined,
      forceRefresh,
    });
    res.json({ repos });
  } catch (err) {
    res.status(400).json({ error: toSafeError(err, 'Không thể tải danh sách repository từ GitHub CLI.') });
  }
});

githubRouter.post('/contributions', async (req, res) => {
  try {
    const body = (req.body ?? {}) as {
      username?: unknown;
      year?: unknown;
      authMode?: unknown;
    };
    const username = typeof body.username === 'string' ? body.username.trim() : '';
    const year = typeof body.year === 'string' ? body.year.trim() : 'last-year';
    const authMode = parseAuthMode(body.authMode);
    const token = req.header('x-github-token') ?? undefined;

    const data = await fetchContributions({ username, year, token, authMode });
    // Persist only the non-sensitive username, NEVER the token
    await writeConfig({ githubUsername: data.username });
    res.json(data);
  } catch (err) {
    const message = toSafeError(err, 'Lỗi không xác định khi fetch GitHub.');
    const status = message.includes('404') || message.includes('Không tìm thấy') ? 404 : 400;
    res.status(status).json({ error: message });
  }
});
