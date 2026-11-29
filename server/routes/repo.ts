import { Router } from 'express';
import {
  getRepoStatus,
  initDedicatedRepo,
  pushDedicatedRepo,
  setRemoteOrigin,
  updateLocalAuthor,
} from '../services/gitService.js';
import { HttpError, sendError } from '../services/httpError.js';
import { validateSafeRepoPath } from '../services/pathGuard.js';
import { readConfig, writeConfig } from '../services/storageService.js';
import { optionalRepoPath, optionalString } from './requestFields.js';

export const repoRouter = Router();

function optionalHour(value: unknown, field: string): number | undefined {
  if (value === undefined || value === null) {
    return undefined;
  }
  if (typeof value !== 'number' || !Number.isInteger(value)) {
    throw new HttpError(400, `Giá trị ${field} phải là số nguyên.`);
  }
  return value;
}

function optionalTemplates(value: unknown): string[] | undefined {
  if (value === undefined || value === null) {
    return undefined;
  }
  if (!Array.isArray(value) || !value.every((item) => typeof item === 'string')) {
    throw new HttpError(400, 'Giá trị messageTemplates phải là danh sách chuỗi.');
  }
  return value;
}

repoRouter.get('/config', async (_req, res) => {
  try {
    const config = await readConfig();
    const status = await getRepoStatus(config.repoPath);
    res.json({ config, status });
  } catch (err) {
    sendError(res, err, 'Không thể đọc cấu hình.', 500);
  }
});

repoRouter.post('/config', async (req, res) => {
  try {
    const body = (req.body ?? {}) as {
      repoPath?: unknown;
      githubUsername?: unknown;
      startHour?: unknown;
      endHour?: unknown;
      messageTemplates?: unknown;
    };
    const rawRepoPath = optionalRepoPath(body.repoPath);

    const config = await writeConfig({
      repoPath: rawRepoPath ? validateSafeRepoPath(rawRepoPath) : undefined,
      githubUsername: optionalString(body.githubUsername, 'Giá trị githubUsername phải là chuỗi.'),
      startHour: optionalHour(body.startHour, 'startHour'),
      endHour: optionalHour(body.endHour, 'endHour'),
      messageTemplates: optionalTemplates(body.messageTemplates),
    });
    const status = await getRepoStatus(config.repoPath);
    res.json({ config, status });
  } catch (err) {
    sendError(res, err, 'Không thể lưu cấu hình.');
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
    sendError(res, err, 'Không thể kiểm tra repository.');
  }
});

repoRouter.post('/init', async (req, res) => {
  try {
    const body = (req.body ?? {}) as { repoPath?: unknown };
    const config = await readConfig();
    const targetPath = validateSafeRepoPath(optionalRepoPath(body.repoPath) || config.repoPath);

    const status = await initDedicatedRepo(targetPath);
    const updatedConfig = await writeConfig({ repoPath: targetPath });
    res.json({ config: updatedConfig, status });
  } catch (err) {
    sendError(res, err, 'Không thể khởi tạo repository.');
  }
});

repoRouter.post('/author', async (req, res) => {
  try {
    const body = (req.body ?? {}) as { repoPath?: unknown; name?: unknown; email?: unknown };
    const config = await readConfig();
    const targetPath = validateSafeRepoPath(optionalRepoPath(body.repoPath) || config.repoPath);
    const identityError = 'Tên hoặc Email Git không hợp lệ.';
    const name = optionalString(body.name, identityError) ?? '';
    const email = optionalString(body.email, identityError) ?? '';
    const status = await updateLocalAuthor(targetPath, name, email);
    res.json({ status });
  } catch (err) {
    sendError(res, err, 'Không thể cập nhật Git author.');
  }
});

repoRouter.post('/remote', async (req, res) => {
  try {
    const body = (req.body ?? {}) as { repoPath?: unknown; remoteUrl?: unknown };
    const config = await readConfig();
    const targetPath = validateSafeRepoPath(optionalRepoPath(body.repoPath) || config.repoPath);
    const remoteUrl = typeof body.remoteUrl === 'string' ? body.remoteUrl : '';
    const status = await setRemoteOrigin(targetPath, remoteUrl);
    res.json({ status });
  } catch (err) {
    sendError(res, err, 'Không thể cập nhật remote origin.');
  }
});

repoRouter.post('/push', async (req, res) => {
  try {
    const body = (req.body ?? {}) as { repoPath?: unknown };
    const config = await readConfig();
    const targetPath = validateSafeRepoPath(optionalRepoPath(body.repoPath) || config.repoPath);
    const result = await pushDedicatedRepo(targetPath);
    res.json(result);
  } catch (err) {
    sendError(res, err, 'Không thể push repository lên GitHub.');
  }
});
