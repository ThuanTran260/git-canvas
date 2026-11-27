import fs from 'node:fs/promises';
import path from 'node:path';
import { storageMutex, validateSafeRepoPath } from './pathGuard.js';

export interface ToolConfig {
  repoPath: string;
  githubUsername: string;
  startHour: number;
  endHour: number;
  messageTemplates: string[];
}

export interface BatchRecord {
  id: string;
  repoPath: string;
  branchName: string;
  beforeHeadSha: string | null;
  afterHeadSha: string;
  commitCount: number;
  createdAt: string;
  firstDate: string;
  lastDate: string;
}

const WORKSPACE_ROOT = process.cwd();
const CONFIG_FILE = path.join(WORKSPACE_ROOT, '.tool-config.json');
const HISTORY_FILE = path.join(WORKSPACE_ROOT, '.tool-history.json');

export const DEFAULT_TEMPLATES = [
  'chore: update activity log ({date})',
  'docs: daily progress notes ({date})',
  'chore: sync contribution entry ({date})',
];

export function getDefaultConfig(): ToolConfig {
  return {
    repoPath: path.resolve(WORKSPACE_ROOT, 'contribution-repo'),
    githubUsername: '',
    startHour: 9,
    endHour: 22,
    messageTemplates: [...DEFAULT_TEMPLATES],
  };
}

async function writeJsonAtomic(filePath: string, data: unknown): Promise<void> {
  const tmpPath = `${filePath}.tmp-${process.pid}-${Date.now()}`;
  try {
    await fs.writeFile(tmpPath, JSON.stringify(data, null, 2), 'utf8');
    await fs.rename(tmpPath, filePath);
  } catch (err) {
    await fs.unlink(tmpPath).catch(() => undefined);
    throw err;
  }
}

function sanitizeConfig(
  raw: Partial<ToolConfig>,
  options: { strictRepoPath?: boolean } = {}
): ToolConfig {
  const defaults = getDefaultConfig();
  let repoPath = defaults.repoPath;

  if (typeof raw.repoPath === 'string' && raw.repoPath.trim().length > 0) {
    if (options.strictRepoPath) {
      repoPath = validateSafeRepoPath(raw.repoPath, WORKSPACE_ROOT);
    } else {
      try {
        repoPath = validateSafeRepoPath(raw.repoPath, WORKSPACE_ROOT);
      } catch {
        repoPath = defaults.repoPath;
      }
    }
  }

  const githubUsername =
    typeof raw.githubUsername === 'string' ? raw.githubUsername.trim() : defaults.githubUsername;
  const startHour =
    typeof raw.startHour === 'number' && Number.isInteger(raw.startHour)
      ? Math.max(0, Math.min(23, raw.startHour))
      : defaults.startHour;
  const endHour =
    typeof raw.endHour === 'number' && Number.isInteger(raw.endHour)
      ? Math.max(startHour, Math.min(23, raw.endHour))
      : Math.max(startHour, defaults.endHour);

  const templates = Array.isArray(raw.messageTemplates)
    ? raw.messageTemplates
        .filter((item): item is string => typeof item === 'string')
        .map((item) => item.replace(/[\r\n]+/g, ' ').trim())
        .filter((item) => item.length > 0)
    : [];

  return {
    repoPath,
    githubUsername,
    startHour,
    endHour,
    messageTemplates: templates.length > 0 ? templates : [...DEFAULT_TEMPLATES],
  };
}

export async function readConfig(): Promise<ToolConfig> {
  try {
    const raw = await fs.readFile(CONFIG_FILE, 'utf8');
    const parsed = JSON.parse(raw) as Partial<ToolConfig>;
    return sanitizeConfig(parsed, { strictRepoPath: false });
  } catch {
    return getDefaultConfig();
  }
}

export async function writeConfig(partial: Partial<ToolConfig>): Promise<ToolConfig> {
  return storageMutex.runExclusive(async () => {
    const current = await readConfig();
    // Never persist tokens or unexpected fields to disk
    const merged = sanitizeConfig(
      {
        repoPath: partial.repoPath ?? current.repoPath,
        githubUsername: partial.githubUsername ?? current.githubUsername,
        startHour: partial.startHour ?? current.startHour,
        endHour: partial.endHour ?? current.endHour,
        messageTemplates: partial.messageTemplates ?? current.messageTemplates,
      },
      { strictRepoPath: true }
    );
    await writeJsonAtomic(CONFIG_FILE, merged);
    return merged;
  });
}

const VALID_SHA_RE = /^[0-9a-f]{40,64}$/i;
const VALID_BRANCH_RE = /^[A-Za-z0-9._/-]{1,120}$/;

function isSafeBatchRecord(item: unknown): item is BatchRecord {
  if (!item || typeof item !== 'object') {
    return false;
  }
  const rec = item as Record<string, unknown>;
  if (typeof rec.id !== 'string' || !rec.id.trim()) return false;
  if (typeof rec.repoPath !== 'string' || !rec.repoPath.trim()) return false;
  if (
    typeof rec.branchName !== 'string' ||
    !VALID_BRANCH_RE.test(rec.branchName) ||
    rec.branchName.startsWith('-') ||
    rec.branchName.startsWith('/') ||
    rec.branchName.endsWith('/') ||
    rec.branchName.endsWith('.') ||
    rec.branchName.endsWith('.lock') ||
    rec.branchName.includes('..') ||
    rec.branchName.includes('//') ||
    rec.branchName.includes('@{')
  ) {
    return false;
  }
  if (rec.beforeHeadSha !== null && (typeof rec.beforeHeadSha !== 'string' || !VALID_SHA_RE.test(rec.beforeHeadSha))) {
    return false;
  }
  if (typeof rec.afterHeadSha !== 'string' || !VALID_SHA_RE.test(rec.afterHeadSha)) {
    return false;
  }
  if (typeof rec.commitCount !== 'number' || !Number.isInteger(rec.commitCount) || rec.commitCount <= 0) {
    return false;
  }
  return true;
}

export async function readHistory(): Promise<BatchRecord[]> {
  try {
    const raw = await fs.readFile(HISTORY_FILE, 'utf8');
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter(isSafeBatchRecord) : [];
  } catch {
    return [];
  }
}

export async function appendBatch(record: BatchRecord): Promise<BatchRecord[]> {
  return storageMutex.runExclusive(async () => {
    const history = await readHistory();
    const next = [...history, record];
    await writeJsonAtomic(HISTORY_FILE, next);
    return next;
  });
}

export async function popBatchById(batchId: string): Promise<BatchRecord[]> {
  return storageMutex.runExclusive(async () => {
    const history = await readHistory();
    const next = history.filter((item) => item.id !== batchId);
    await writeJsonAtomic(HISTORY_FILE, next);
    return next;
  });
}

export async function getLatestBatchForRepo(repoPath: string): Promise<BatchRecord | null> {
  const normalizedTarget = path.resolve(repoPath).toLowerCase();
  const history = await readHistory();
  for (let i = history.length - 1; i >= 0; i -= 1) {
    if (path.resolve(history[i].repoPath).toLowerCase() === normalizedTarget) {
      return history[i];
    }
  }
  return null;
}
