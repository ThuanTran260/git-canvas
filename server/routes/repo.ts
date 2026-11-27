import { Router } from 'express';
import {
  getRepoStatus,
  initDedicatedRepo,
  pushDedicatedRepo,
  setRemoteOrigin,
  updateLocalAuthor,
} from '../services/gitService.js';
import { redactSecrets, validateSafeRepoPath } from '../services/pathGuard.js';
import { readConfig, writeConfig } from '../services/storageService.js';

export const repoRouter = Router();

function toSafeError(err: unknown, fallback: string): string {
  const message = err instanceof Error ? err.message : fallback;
  return redactSecrets(message);
}

repoRouter.get('/config', async (_req, res) => {
  try {
    const config = await readConfig();
    const status = await getRepoStatus(config.repoPath);
    res.json({ config, status });
  } catch (err) {
    res.status(500).json({ error: toSafeError(err, 'Không thể đọc cấu hình.') });
  }
});

repoRouter.post('/config', async (req, res) => {
  try {
    const body = (req.body ?? {}) as {
      repoPath?: string;
      githubUsername?: string;
      startHour?: number;
      endHour?: number;
      messageTemplates?: string[];
    };
    const safeRepoPath =
      typeof body.repoPath === 'string' && body.repoPath.trim().length > 0
        ? validateSafeRepoPath(body.repoPath)
        : undefined;

    const config = await writeConfig({
      repoPath: safeRepoPath,
      githubUsername: body.githubUsername,
      startHour: body.startHour,
      endHour: body.endHour,
      messageTemplates: body.messageTemplates,
    });
    const status = await getRepoStatus(config.repoPath);
    res.json({ config, status });
  } catch (err) {
    res.status(400).json({ error: toSafeError(err, 'Không thể lưu cấu hình.') });
  }
});

repoRouter.get('/status', async (req, res) => {
  try {
    const queryPath = typeof req.query.path === 'string' ? req.query.path.trim() : '';
    const config = await readConfig();
    const targetPath = validateSafeRepoPath(queryPath || config.repoPath);
    const status = await getRepoStatus(targetPath);
    res.json({ status });
  } catch (err) {
    res.status(400).json({ error: toSafeError(err, 'Không thể kiểm tra repository.') });
  }
});

repoRouter.post('/init', async (req, res) => {
  try {
    const body = (req.body ?? {}) as { repoPath?: string };
    const config = await readConfig();
    const rawTarget =
      typeof body.repoPath === 'string' && body.repoPath.trim().length > 0
        ? body.repoPath.trim()
        : config.repoPath;
    const targetPath = validateSafeRepoPath(rawTarget);

    const updatedConfig = await writeConfig({ repoPath: targetPath });
    const status = await initDedicatedRepo(updatedConfig.repoPath);
    res.json({ config: updatedConfig, status });
  } catch (err) {
    res.status(400).json({ error: toSafeError(err, 'Không thể khởi tạo repository.') });
  }
});

repoRouter.post('/author', async (req, res) => {
  try {
    const body = (req.body ?? {}) as { repoPath?: string; name?: string; email?: string };
    const config = await readConfig();
    const targetPath = validateSafeRepoPath(body.repoPath?.trim() || config.repoPath);
    const status = await updateLocalAuthor(targetPath, body.name ?? '', body.email ?? '');
    res.json({ status });
  } catch (err) {
    res.status(400).json({ error: toSafeError(err, 'Không thể cập nhật Git author.') });
  }
});

repoRouter.post('/remote', async (req, res) => {
  try {
    const body = (req.body ?? {}) as { repoPath?: unknown; remoteUrl?: unknown };
    const config = await readConfig();
    const rawRepoPath = typeof body.repoPath === 'string' ? body.repoPath.trim() : '';
    const targetPath = validateSafeRepoPath(rawRepoPath || config.repoPath);
    const remoteUrl = typeof body.remoteUrl === 'string' ? body.remoteUrl : '';
    const status = await setRemoteOrigin(targetPath, remoteUrl);
    res.json({ status });
  } catch (err) {
    res.status(400).json({ error: toSafeError(err, 'Không thể cập nhật remote origin.') });
  }
});

repoRouter.post('/push', async (req, res) => {
  try {
    const body = (req.body ?? {}) as { repoPath?: unknown };
    const config = await readConfig();
    const rawRepoPath = typeof body.repoPath === 'string' ? body.repoPath.trim() : '';
    const targetPath = validateSafeRepoPath(rawRepoPath || config.repoPath);
    const result = await pushDedicatedRepo(targetPath);
    res.json(result);
  } catch (err) {
    res.status(400).json({ error: toSafeError(err, 'Không thể push repository lên GitHub.') });
  }
});
