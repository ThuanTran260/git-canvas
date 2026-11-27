import { Router } from 'express';
import {
  buildCommitPlan,
  CommitEntryInput,
  executeCommitPlan,
  MAX_COMMITS_PER_BATCH,
  PlannedCommit,
  undoLastBatch,
} from '../services/gitService.js';
import { redactSecrets, validateSafeRepoPath } from '../services/pathGuard.js';
import { readConfig, readHistory } from '../services/storageService.js';

export const commitsRouter = Router();

const SAFE_BATCH_WARNING_THRESHOLD = 500;

function toSafeError(err: unknown, fallback: string): string {
  const message = err instanceof Error ? err.message : fallback;
  return redactSecrets(message);
}

commitsRouter.post('/preview', async (req, res) => {
  try {
    const body = (req.body ?? {}) as {
      entries?: CommitEntryInput[];
      startHour?: number;
      endHour?: number;
      messageTemplates?: string[];
    };
    const config = await readConfig();
    const entries = Array.isArray(body.entries) ? body.entries : [];

    const commits = buildCommitPlan({
      entries,
      startHour: typeof body.startHour === 'number' ? body.startHour : config.startHour,
      endHour: typeof body.endHour === 'number' ? body.endHour : config.endHour,
      messageTemplates: Array.isArray(body.messageTemplates)
        ? body.messageTemplates
        : config.messageTemplates,
    });

    res.json({
      totalCommits: commits.length,
      exceedsSafeThreshold: commits.length > SAFE_BATCH_WARNING_THRESHOLD,
      threshold: SAFE_BATCH_WARNING_THRESHOLD,
      commits,
    });
  } catch (err) {
    res.status(400).json({ error: toSafeError(err, 'Không thể tạo bản xem trước commit.') });
  }
});

commitsRouter.post('/execute', async (req, res) => {
  try {
    const body = (req.body ?? {}) as {
      repoPath?: string;
      commits?: PlannedCommit[];
      confirmLargeBatch?: boolean;
    };
    const config = await readConfig();
    const targetPath = validateSafeRepoPath(body.repoPath?.trim() || config.repoPath);
    const commits = Array.isArray(body.commits) ? body.commits : [];

    if (commits.length === 0) {
      res.status(400).json({ error: 'Danh sách commit trống.' });
      return;
    }

    if (commits.length > MAX_COMMITS_PER_BATCH) {
      res.status(400).json({
        error: `Số lượng commit (${commits.length}) vượt quá giới hạn tối đa ${MAX_COMMITS_PER_BATCH} commit mỗi đợt.`,
      });
      return;
    }

    if (commits.length > SAFE_BATCH_WARNING_THRESHOLD && body.confirmLargeBatch !== true) {
      res.status(400).json({
        error: `Số lượng commit (${commits.length}) vượt ngưỡng an toàn ${SAFE_BATCH_WARNING_THRESHOLD}. Vui lòng xác nhận trước khi tạo.`,
      });
      return;
    }

    const result = await executeCommitPlan({
      repoPath: targetPath,
      commits,
    });
    res.json(result);
  } catch (err) {
    res.status(400).json({ error: toSafeError(err, 'Không thể tạo empty commits.') });
  }
});

commitsRouter.post('/undo', async (req, res) => {
  try {
    const body = (req.body ?? {}) as { repoPath?: string };
    const config = await readConfig();
    const targetPath = validateSafeRepoPath(body.repoPath?.trim() || config.repoPath);
    const result = await undoLastBatch(targetPath);
    res.json(result);
  } catch (err) {
    res.status(400).json({ error: toSafeError(err, 'Không thể hoàn tác đợt commit.') });
  }
});

commitsRouter.get('/history', async (_req, res) => {
  try {
    const history = await readHistory();
    res.json({ history });
  } catch (err) {
    res.status(500).json({ error: toSafeError(err, 'Không thể đọc lịch sử batch.') });
  }
});
