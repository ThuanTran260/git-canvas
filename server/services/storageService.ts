import fs from 'node:fs/promises';
import path from 'node:path';
import { getAppRootDir, storageMutex, validateSafeRepoPath } from './pathGuard.js';

export interface StoragePathsConfig {
  configFile: string;
  historyFile: string;
  defaultRepoPath: string;
}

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

let customStoragePaths: Partial<StoragePathsConfig> | null = null;

/**
 * Overrides storage file locations and/or default repository path (e.g. for Electron userData).
 */
export function configureStoragePaths(overrides: Partial<StoragePathsConfig>): void {
  customStoragePaths = { ...overrides };
}

/**
 * Resets storage path overrides back to environment variables / `process.cwd()` defaults.
 */
export function resetStoragePaths(): void {
  customStoragePaths = null;
}

/**
 * Dynamically resolves config file, history file, and default repository paths.
 */
export function getStoragePaths(): StoragePathsConfig {
  const dataDir = process.env.TOOL_DATA_DIR?.trim()
    ? path.resolve(process.env.TOOL_DATA_DIR.trim())
    : process.cwd();
  const defaultRepoEnv = process.env.TOOL_DEFAULT_REPO_DIR?.trim();

  return {
    configFile: customStoragePaths?.configFile?.trim()
      ? path.resolve(customStoragePaths.configFile.trim())
      : path.join(dataDir, '.tool-config.json'),
    historyFile: customStoragePaths?.historyFile?.trim()
      ? path.resolve(customStoragePaths.historyFile.trim())
      : path.join(dataDir, '.tool-history.json'),
    defaultRepoPath: customStoragePaths?.defaultRepoPath?.trim()
      ? path.resolve(customStoragePaths.defaultRepoPath.trim())
      : defaultRepoEnv
        ? path.resolve(defaultRepoEnv)
        : path.resolve(process.cwd(), 'contribution-repo'),
  };
}

export const DEFAULT_TEMPLATES = [
  'chore: update activity log ({date})',
  'docs: daily progress notes ({date})',
  'chore: sync contribution entry ({date})',
];

export function getDefaultConfig(): ToolConfig {
  return {
    repoPath: getStoragePaths().defaultRepoPath,
    githubUsername: '',
    startHour: 9,
    endHour: 22,
    messageTemplates: [...DEFAULT_TEMPLATES],
  };
}

async function writeJsonAtomic(filePath: string, data: unknown): Promise<void> {
  await fs.mkdir(path.dirname(filePath), { recursive: true });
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
  const appRootDir = getAppRootDir();
  let repoPath = defaults.repoPath;

  if (typeof raw.repoPath === 'string' && raw.repoPath.trim().length > 0) {
    if (options.strictRepoPath) {
      repoPath = validateSafeRepoPath(raw.repoPath, appRootDir);
    } else {
      try {
        repoPath = validateSafeRepoPath(raw.repoPath, appRootDir);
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

function errorCode(err: unknown): string {
  return (err as NodeJS.ErrnoException | null)?.code ?? 'UNKNOWN';
}

/** Copies an unparsable file aside so the next write cannot destroy the only copy of its data. */
async function backupCorruptFile(filePath: string, content: Buffer): Promise<void> {
  const dir = path.dirname(filePath);
  const prefix = `${path.basename(filePath)}.corrupt-`;
  for (const name of await fs.readdir(dir)) {
    // Display paths re-read the same broken file often; one copy per distinct content is enough.
    if (name.startsWith(prefix) && content.equals(await fs.readFile(path.join(dir, name)))) {
      return;
    }
  }

  for (let stamp = Math.floor(Date.now() / 1000); ; stamp += 1) {
    try {
      // 'wx' never overwrites an earlier backup made within the same second.
      await fs.writeFile(path.join(dir, `${prefix}${stamp}`), content, { flag: 'wx' });
      return;
    } catch (err) {
      if (errorCode(err) !== 'EEXIST') {
        throw err;
      }
    }
  }
}

/**
 * Returns `null` when the file is missing, or corrupt (after backing it up). Any other IO error
 * throws, so callers that are about to write never mistake an unreadable file for an empty one.
 */
async function loadJson<T>(
  filePath: string,
  hasExpectedShape: (value: unknown) => value is T
): Promise<T | null> {
  let content: Buffer;
  try {
    content = await fs.readFile(filePath);
  } catch (err) {
    if (errorCode(err) === 'ENOENT') {
      return null;
    }
    throw new Error(
      `Không thể đọc file ${path.basename(filePath)} (${errorCode(err)}). Đã dừng để tránh ghi đè mất dữ liệu.`
    );
  }

  try {
    const parsed: unknown = JSON.parse(content.toString('utf8'));
    if (hasExpectedShape(parsed)) {
      return parsed;
    }
  } catch {
    // Unparsable JSON is handled the same way as an unexpected shape.
  }
  await backupCorruptFile(filePath, content);
  return null;
}

function isPlainObject(value: unknown): value is Partial<ToolConfig> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

async function loadConfig(): Promise<ToolConfig> {
  const parsed = await loadJson(getStoragePaths().configFile, isPlainObject);
  return parsed ? sanitizeConfig(parsed, { strictRepoPath: false }) : getDefaultConfig();
}

export async function readConfig(): Promise<ToolConfig> {
  try {
    return await loadConfig();
  } catch {
    return getDefaultConfig();
  }
}

export async function writeConfig(partial: Partial<ToolConfig>): Promise<ToolConfig> {
  return storageMutex.runExclusive(async () => {
    const { configFile } = getStoragePaths();
    const current = await loadConfig();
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
    await writeJsonAtomic(configFile, merged);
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

async function loadHistory(): Promise<BatchRecord[]> {
  const parsed = await loadJson<unknown[]>(getStoragePaths().historyFile, Array.isArray);
  return parsed ? parsed.filter(isSafeBatchRecord) : [];
}

export async function readHistory(): Promise<BatchRecord[]> {
  try {
    return await loadHistory();
  } catch {
    return [];
  }
}

export async function appendBatch(record: BatchRecord): Promise<BatchRecord[]> {
  return storageMutex.runExclusive(async () => {
    const { historyFile } = getStoragePaths();
    const history = await loadHistory();
    const next = [...history, record];
    await writeJsonAtomic(historyFile, next);
    return next;
  });
}

export async function popBatchById(batchId: string): Promise<BatchRecord[]> {
  return storageMutex.runExclusive(async () => {
    const { historyFile } = getStoragePaths();
    const history = await loadHistory();
    const next = history.filter((item) => item.id !== batchId);
    await writeJsonAtomic(historyFile, next);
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
