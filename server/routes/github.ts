import { Router } from 'express';
import { getGhAccountStatus, listGhRepos } from '../services/ghCliService.js';
import { fetchContributions } from '../services/githubService.js';
import { HttpError, sendError } from '../services/httpError.js';
import { redactSecrets } from '../services/pathGuard.js';
import { writeConfig } from '../services/storageService.js';

export const githubRouter = Router();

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
    sendError(res, err, 'Không thể kiểm tra tài khoản GitHub CLI.', 500);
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
    sendError(res, err, 'Không thể tải danh sách repository từ GitHub CLI.');
  }
});

githubRouter.post('/contributions', async (req, res) => {
  try {
    const body = (req.body ?? {}) as {
      username?: unknown;
      year?: unknown;
      authMode?: unknown;
      persistUsername?: unknown;
    };
    if (body.persistUsername !== undefined && typeof body.persistUsername !== 'boolean') {
      throw new HttpError(400, 'Giá trị persistUsername phải là true hoặc false.');
    }
    const username = typeof body.username === 'string' ? body.username.trim() : '';
    const year = typeof body.year === 'string' ? body.year.trim() : 'last-year';
    const authMode = parseAuthMode(body.authMode);
    const token = req.header('x-github-token') ?? undefined;

    const data = await fetchContributions({ username, year, token, authMode });
    if (body.persistUsername !== false) {
      // Persist only the non-sensitive username, NEVER the token. A failed write must not
      // discard data that was already fetched.
      try {
        await writeConfig({ githubUsername: data.username });
      } catch (err) {
        const reason = err instanceof Error ? err.message : String(err);
        console.warn(`[API] Không thể lưu GitHub username: ${redactSecrets(reason)}`);
      }
    }
    res.json(data);
  } catch (err) {
    sendError(res, err, 'Lỗi không xác định khi fetch GitHub.');
  }
});
