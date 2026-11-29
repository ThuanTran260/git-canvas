import { type ChildProcess, execFile, spawn } from 'node:child_process';
import crypto from 'node:crypto';
import { once } from 'node:events';
import fs from 'node:fs/promises';
import path from 'node:path';
import { promisify } from 'node:util';
import { resolveGitBinary } from './gitBinary.js';
import { redactSecrets, repoMutex, validateSafeRepoPath } from './pathGuard.js';
import {
  appendBatch,
  BatchRecord,
  getLatestBatchForRepo,
  popBatchById,
} from './storageService.js';

const execFileAsync = promisify(execFile);

export const MAX_COMMITS_PER_BATCH = 5000;
export const MAX_ENTRIES_PER_PLAN = 400;
const GIT_COMMAND_TIMEOUT_MS = 10_000;
const FAST_IMPORT_TIMEOUT_MS = 30_000;
const PUSH_TIMEOUT_MS = 120_000;

const PUSH_TIMEOUT_MESSAGE =
  'Push quá thời gian chờ (120 giây). Kiểm tra mạng hoặc đăng nhập Git Credential Manager rồi thử lại.';
const PUSH_REFUSED_MESSAGE =
  'Tool chỉ cho phép push repository trống chuyên dụng (không có file tracked, staged hay untracked). Phát hiện có file trong working tree nên đã từ chối push.';
const EXECUTE_REFUSED_MESSAGE =
  'Tool chỉ cho phép tạo commit trên repository chuyên dụng không có file nào được track; đã từ chối tạo commit.';
const HEAD_CHANGED_MESSAGE =
  'HEAD của repository đã thay đổi sau đợt commit gần nhất. Tool từ chối hoàn tác tự động để tránh mất dữ liệu ngoài ý muốn.';
const ALREADY_PUSHED_MESSAGE = 'Đợt commit này đã được push lên remote; không thể hoàn tác.';
const DEFAULT_MESSAGE_TEMPLATE = 'chore: update activity log ({date})';

// A repository's own config must never make the tool execute programs.
const GIT_SAFE_CONFIG_ARGS = [
  '-c',
  'core.fsmonitor=false',
  '-c',
  `core.hooksPath=${process.platform === 'win32' ? 'NUL' : '/dev/null'}`,
];

export interface RepoStatus {
  repoPath: string;
  exists: boolean;
  isGitRepo: boolean;
  branch: string | null;
  isDetachedHead: boolean;
  headSha: string | null;
  authorName: string;
  authorEmail: string;
  remoteUrl: string | null;
  remoteRepoLabel: string | null;
  trackedFileCount: number;
  totalCommitCount: number;
  aheadCount: number;
  behindCount: number;
  hasUpstream: boolean;
  isWorkingTreeClean: boolean;
  latestBatch: BatchRecord | null;
}

export interface ParsedPorcelainBranchStatus {
  headSha: string | null;
  branch: string | null;
  isDetachedHead: boolean;
  hasUpstream: boolean;
  aheadCount: number;
  behindCount: number;
  isWorkingTreeClean: boolean;
}

export interface PushRepoResult {
  pushedBranch: string;
  pushedCommitCount: number;
  remoteRepoLabel: string | null;
  status: RepoStatus;
}

export interface CommitEntryInput {
  date: string;
  count: number;
}

export interface PlannedCommit {
  date: string;
  isoTimestamp: string;
  unixSeconds: number;
  tzOffsetNoColon: string;
  message: string;
}

function withSafeConfig(args: string[]): string[] {
  return [...GIT_SAFE_CONFIG_ARGS, ...args];
}

async function execGit(args: string[], cwd: string): Promise<string> {
  const { stdout } = await execFileAsync(resolveGitBinary(), withSafeConfig(args), {
    cwd,
    windowsHide: true,
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
    timeout: GIT_COMMAND_TIMEOUT_MS,
  });
  return stdout.trim();
}

async function runGit(args: string[], cwd: string): Promise<string> {
  try {
    return await execGit(args, cwd);
  } catch (err) {
    const rawMsg = err instanceof Error ? err.message : String(err);
    throw new Error(redactSecrets(rawMsg));
  }
}

async function tryRunGit(args: string[], cwd: string): Promise<string | null> {
  try {
    return await runGit(args, cwd);
  } catch {
    return null;
  }
}

export function getLocalTodayString(): string {
  const now = new Date();
  const y = now.getFullYear();
  const m = String(now.getMonth() + 1).padStart(2, '0');
  const d = String(now.getDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

function formatTimezoneOffset(date: Date): { withColon: string; noColon: string } {
  // getTimezoneOffset() is minutes behind UTC (e.g. -420 for UTC+7)
  const offsetMinutes = -date.getTimezoneOffset();
  const sign = offsetMinutes >= 0 ? '+' : '-';
  const abs = Math.abs(offsetMinutes);
  const hh = String(Math.floor(abs / 60)).padStart(2, '0');
  const mm = String(abs % 60).padStart(2, '0');
  return {
    withColon: `${sign}${hh}:${mm}`,
    noColon: `${sign}${hh}${mm}`,
  };
}

function sanitizeGitIdentity(value: string): string {
  return value.replace(/[<> \r\n\0]+$/g, '').replace(/[<>]/g, '').replace(/[\r\n\0]+/g, ' ').trim();
}

export function isValidCalendarDate(dateStr: unknown): dateStr is string {
  if (typeof dateStr !== 'string' || !/^\d{4}-\d{2}-\d{2}$/.test(dateStr)) {
    return false;
  }
  const [y, m, d] = dateStr.split('-').map((n) => Number.parseInt(n, 10));
  if (m < 1 || m > 12 || d < 1 || d > 31) {
    return false;
  }
  const dt = new Date(y, m - 1, d);
  return dt.getFullYear() === y && dt.getMonth() + 1 === m && dt.getDate() === d;
}

export function isValidGitSha(sha: unknown): sha is string {
  return typeof sha === 'string' && /^[0-9a-f]{40,64}$/i.test(sha);
}

export function isValidBranchName(branch: unknown): branch is string {
  if (typeof branch !== 'string' || branch.length < 1 || branch.length > 120) {
    return false;
  }
  if (
    branch.startsWith('-') ||
    branch.startsWith('/') ||
    branch.endsWith('/') ||
    branch.endsWith('.') ||
    branch.endsWith('.lock') ||
    branch.includes('..') ||
    branch.includes('//') ||
    branch.includes('@{')
  ) {
    return false;
  }
  return /^[A-Za-z0-9._/-]+$/.test(branch);
}

/**
 * Validates and sanitizes a planned commit before feeding it into `git fast-import`.
 */
export function validatePlannedCommit(
  commit: PlannedCommit,
  todayStr: string = getLocalTodayString()
): PlannedCommit {
  if (!commit || typeof commit !== 'object') {
    throw new Error('Dữ liệu commit không hợp lệ.');
  }

  if (!isValidCalendarDate(commit.date)) {
    throw new Error(`Ngày commit không hợp lệ: ${String(commit.date)}`);
  }

  if (commit.date > todayStr) {
    throw new Error(`Ngày commit ở tương lai không hợp lệ: ${commit.date}`);
  }

  if (
    typeof commit.tzOffsetNoColon !== 'string' ||
    !/^[+-]\d{4}$/.test(commit.tzOffsetNoColon)
  ) {
    throw new Error('Múi giờ commit không hợp lệ.');
  }

  const maxAllowedUnix = Math.floor(Date.now() / 1000) + 86_400;
  if (
    typeof commit.unixSeconds !== 'number' ||
    !Number.isSafeInteger(commit.unixSeconds) ||
    commit.unixSeconds <= 0 ||
    commit.unixSeconds > maxAllowedUnix
  ) {
    throw new Error('Timestamp unixSeconds của commit không hợp lệ.');
  }

  if (typeof commit.message !== 'string') {
    throw new Error('Nội dung commit message không hợp lệ.');
  }

  const cleanedMessage = commit.message.replace(/[\r\n\0]+/g, ' ').trim();
  // Counted in code points, like the Rust backend.
  if (!cleanedMessage || Array.from(cleanedMessage).length > 200) {
    throw new Error('Commit message phải có độ dài từ 1 đến 200 ký tự.');
  }

  const tz = commit.tzOffsetNoColon;
  const offsetSeconds =
    (tz.startsWith('-') ? -1 : 1) * (Number(tz.slice(1, 3)) * 3600 + Number(tz.slice(3)) * 60);
  const localDate = new Date((commit.unixSeconds + offsetSeconds) * 1000).toISOString().slice(0, 10);
  if (localDate !== commit.date) {
    throw new Error(
      `Timestamp unixSeconds của commit không hợp lệ: không khớp ngày ${commit.date} theo múi giờ ${tz}.`
    );
  }

  return {
    ...commit,
    message: cleanedMessage,
  };
}

const SAFE_GITHUB_HTTPS_REGEX =
  /^https:\/\/github\.com\/([A-Za-z0-9_.-]+)\/([A-Za-z0-9_.-]+)(?:\.git)?$/;
const SAFE_GITHUB_SSH_REGEX =
  /^git@github\.com:([A-Za-z0-9_.-]+)\/([A-Za-z0-9_.-]+)(?:\.git)?$/;

export function validateSafeRemoteUrl(rawUrl: string): string {
  if (typeof rawUrl !== 'string') {
    throw new Error('Remote URL không hợp lệ.');
  }
  if (/[\x00-\x1f\x7f]/.test(rawUrl)) {
    throw new Error('Remote URL chứa ký tự điều khiển không hợp lệ.');
  }
  const trimmed = rawUrl.trim();
  if (!trimmed) {
    throw new Error('Remote URL không được để trống (không hợp lệ).');
  }
  if (/\s/.test(trimmed)) {
    throw new Error('Remote URL không được chứa khoảng trắng (không hợp lệ).');
  }
  if (trimmed.startsWith('-')) {
    throw new Error('Remote URL bắt đầu bằng "-" không an toàn.');
  }
  if (trimmed.includes('..')) {
    throw new Error('Remote URL chứa ".." không hợp lệ.');
  }
  if (trimmed.startsWith('https://') && trimmed.includes('@')) {
    throw new Error('Remote URL HTTPS không được nhúng thông tin xác thực (@) vì không an toàn.');
  }

  const match = SAFE_GITHUB_HTTPS_REGEX.exec(trimmed) ?? SAFE_GITHUB_SSH_REGEX.exec(trimmed);
  if (!match) {
    throw new Error(
      'Remote URL phải là địa chỉ GitHub hợp lệ (https://github.com/owner/repo.git hoặc git@github.com:owner/repo.git).'
    );
  }

  const owner = match[1];
  const rawRepo = match[2];
  const repoWithoutGit = rawRepo.endsWith('.git') ? rawRepo.slice(0, -4) : rawRepo;
  if (!owner || owner === '.' || !repoWithoutGit || repoWithoutGit === '.') {
    throw new Error('Tên owner hoặc repository trong GitHub Remote URL không hợp lệ.');
  }

  return trimmed;
}

export function extractGitHubRepoLabel(remoteUrl: string | null): string | null {
  if (typeof remoteUrl !== 'string') {
    return null;
  }
  try {
    const safeUrl = validateSafeRemoteUrl(remoteUrl);
    const match = SAFE_GITHUB_HTTPS_REGEX.exec(safeUrl) ?? SAFE_GITHUB_SSH_REGEX.exec(safeUrl);
    if (!match) {
      return null;
    }
    const owner = match[1];
    const rawRepo = match[2];
    const repo = rawRepo.endsWith('.git') ? rawRepo.slice(0, -4) : rawRepo;
    return `${owner}/${repo}`;
  } catch {
    return null;
  }
}

export function parsePorcelainBranchStatus(output: string | null): ParsedPorcelainBranchStatus {
  let headSha: string | null = null;
  let branch: string | null = null;
  let isDetachedHead = false;
  let hasUpstream = false;
  let aheadCount = 0;
  let behindCount = 0;
  let isWorkingTreeClean = true;

  if (!output) {
    return {
      headSha,
      branch,
      isDetachedHead,
      hasUpstream,
      aheadCount,
      behindCount,
      isWorkingTreeClean,
    };
  }

  for (const rawLine of output.split(/\r?\n/)) {
    if (rawLine.trim().length === 0) {
      continue;
    }
    if (!rawLine.startsWith('# ')) {
      isWorkingTreeClean = false;
      continue;
    }

    const header = rawLine.slice(2);
    if (header.startsWith('branch.oid ')) {
      const oid = header.slice('branch.oid '.length).trim();
      headSha = oid && oid !== '(initial)' ? oid : null;
    } else if (header.startsWith('branch.head ')) {
      const headName = header.slice('branch.head '.length).trim();
      if (headName === '(detached)') {
        branch = null;
        isDetachedHead = true;
      } else {
        branch = headName || null;
        isDetachedHead = false;
      }
    } else if (header.startsWith('branch.upstream ')) {
      const upstream = header.slice('branch.upstream '.length).trim();
      if (upstream.length > 0) {
        hasUpstream = true;
      }
    } else if (header.startsWith('branch.ab ')) {
      const ab = header.slice('branch.ab '.length).trim();
      const abMatch = /^\+(\d+)\s+-(\d+)$/.exec(ab);
      if (abMatch) {
        aheadCount = Number.parseInt(abMatch[1], 10) || 0;
        behindCount = Number.parseInt(abMatch[2], 10) || 0;
      }
    }
  }

  return {
    headSha,
    branch,
    isDetachedHead,
    hasUpstream,
    aheadCount,
    behindCount,
    isWorkingTreeClean,
  };
}

function parseGitConfigOutput(output: string | null): {
  authorName: string;
  authorEmail: string;
  remoteUrl: string | null;
} {
  let authorName = '';
  let authorEmail = '';
  let remoteUrl: string | null = null;

  if (!output) {
    return { authorName, authorEmail, remoteUrl };
  }

  for (const line of output.split(/\r?\n/)) {
    const spaceIdx = line.indexOf(' ');
    if (spaceIdx <= 0) {
      continue;
    }
    const key = line.slice(0, spaceIdx).trim();
    const value = line.slice(spaceIdx + 1).trim();
    if (key === 'user.name') {
      authorName = value;
    } else if (key === 'user.email') {
      authorEmail = value;
    } else if (key === 'remote.origin.url') {
      remoteUrl = value ? redactSecrets(value) : null;
    }
  }

  return { authorName, authorEmail, remoteUrl };
}

interface RepoSnapshot {
  status: RepoStatus;
  /** Status queries that failed; the matching status fields hold unreliable defaults. */
  failedQueries: string[];
}

export async function getRepoStatus(rawRepoPath: string): Promise<RepoStatus> {
  return (await readRepoSnapshot(rawRepoPath)).status;
}

async function readRepoSnapshot(rawRepoPath: string): Promise<RepoSnapshot> {
  const repoPath = validateSafeRepoPath(rawRepoPath);
  const latestBatch = await getLatestBatchForRepo(repoPath);

  let exists = false;
  try {
    const stat = await fs.stat(repoPath);
    exists = stat.isDirectory();
  } catch {
    exists = false;
  }

  if (!exists) {
    return withoutQueries({
      repoPath,
      exists: false,
      isGitRepo: false,
      branch: null,
      isDetachedHead: false,
      headSha: null,
      authorName: '',
      authorEmail: '',
      remoteUrl: null,
      remoteRepoLabel: null,
      trackedFileCount: 0,
      totalCommitCount: 0,
      aheadCount: 0,
      behindCount: 0,
      hasUpstream: false,
      isWorkingTreeClean: true,
      latestBatch,
    });
  }

  let hasLocalDotGit = false;
  try {
    await fs.stat(path.join(repoPath, '.git'));
    hasLocalDotGit = true;
  } catch {
    hasLocalDotGit = false;
  }

  if (!hasLocalDotGit) {
    return withoutQueries({
      repoPath,
      exists: true,
      isGitRepo: false,
      branch: null,
      isDetachedHead: false,
      headSha: null,
      authorName: '',
      authorEmail: '',
      remoteUrl: null,
      remoteRepoLabel: null,
      trackedFileCount: 0,
      totalCommitCount: 0,
      aheadCount: 0,
      behindCount: 0,
      hasUpstream: false,
      isWorkingTreeClean: true,
      latestBatch,
    });
  }

  const toplevel = await tryRunGit(['rev-parse', '--show-toplevel'], repoPath);
  if (!toplevel || path.resolve(toplevel).toLowerCase() !== path.resolve(repoPath).toLowerCase()) {
    return withoutQueries({
      repoPath,
      exists: true,
      isGitRepo: false,
      branch: null,
      isDetachedHead: false,
      headSha: null,
      authorName: '',
      authorEmail: '',
      remoteUrl: null,
      remoteRepoLabel: null,
      trackedFileCount: 0,
      totalCommitCount: 0,
      aheadCount: 0,
      behindCount: 0,
      hasUpstream: false,
      isWorkingTreeClean: true,
      latestBatch,
    });
  }

  const [porcelainOut, configOut, trackedOut, countStr] = await Promise.all([
    tryRunGit(['status', '--porcelain=v2', '--branch'], repoPath),
    tryRunGit(['config', '--get-regexp', '^(user\\.(name|email)|remote\\.origin\\.url)$'], repoPath),
    tryRunGit(['ls-files'], repoPath),
    tryRunGit(['rev-list', '--count', 'HEAD'], repoPath),
  ]);

  const parsedStatus = parsePorcelainBranchStatus(porcelainOut);
  const { authorName, authorEmail, remoteUrl } = parseGitConfigOutput(configOut);

  const trackedFileCount = trackedOut
    ? trackedOut.split(/\r?\n/).filter((line) => line.trim().length > 0).length
    : 0;

  const totalCommitCount =
    parsedStatus.headSha !== null && countStr ? Number.parseInt(countStr, 10) || 0 : 0;

  const aheadCount =
    !parsedStatus.hasUpstream && totalCommitCount > 0
      ? totalCommitCount
      : parsedStatus.aheadCount;

  const remoteRepoLabel = extractGitHubRepoLabel(remoteUrl);

  const failedQueries: string[] = [];
  if (porcelainOut === null) {
    failedQueries.push('status');
  }
  if (trackedOut === null) {
    failedQueries.push('ls-files');
  }
  // rev-list legitimately fails on an unborn branch, where there is no HEAD to count.
  if (parsedStatus.headSha !== null && countStr === null) {
    failedQueries.push('rev-list');
  }

  const status: RepoStatus = {
    repoPath,
    exists: true,
    isGitRepo: true,
    branch: parsedStatus.branch,
    isDetachedHead: parsedStatus.isDetachedHead,
    headSha: parsedStatus.headSha,
    authorName,
    authorEmail,
    remoteUrl,
    remoteRepoLabel,
    trackedFileCount,
    totalCommitCount,
    aheadCount,
    behindCount: parsedStatus.behindCount,
    hasUpstream: parsedStatus.hasUpstream,
    isWorkingTreeClean: parsedStatus.isWorkingTreeClean,
    latestBatch,
  };
  return { status, failedQueries };
}

function withoutQueries(status: RepoStatus): RepoSnapshot {
  return { status, failedQueries: [] };
}

/** Write operations fail closed: an unknown repository state is never treated as empty. */
function assertStatusQueriesSucceeded(failedQueries: string[]): void {
  if (failedQueries.length > 0) {
    throw new Error(
      `Không thể kiểm tra trạng thái repository (git ${failedQueries.join(', ')} thất bại). Đã từ chối thao tác để bảo vệ dữ liệu.`
    );
  }
}

function assertDedicatedEmptyRepo(status: RepoStatus, refusalMessage: string): void {
  if (status.trackedFileCount !== 0 || !status.isWorkingTreeClean) {
    throw new Error(refusalMessage);
  }
}

export async function initDedicatedRepo(rawRepoPath: string): Promise<RepoStatus> {
  const repoPath = validateSafeRepoPath(rawRepoPath);
  return repoMutex.runExclusive(async () => {
    await fs.mkdir(repoPath, { recursive: true });

    const current = await getRepoStatus(repoPath);
    if (current.isGitRepo) {
      return current;
    }

    await runGit(['init', '-b', 'main'], repoPath);
    return getRepoStatus(repoPath);
  });
}

export async function updateLocalAuthor(
  rawRepoPath: string,
  name: string,
  email: string
): Promise<RepoStatus> {
  const repoPath = validateSafeRepoPath(rawRepoPath);

  return repoMutex.runExclusive(async () => {
    const status = await getRepoStatus(repoPath);
    if (!status.isGitRepo) {
      throw new Error('Thư mục được chọn chưa phải là một Git repository.');
    }

    const safeName = sanitizeGitIdentity(name);
    const safeEmail = sanitizeGitIdentity(email);
    if (!safeName || !safeEmail) {
      throw new Error('Tên và Email Git không được để trống.');
    }

    await runGit(['config', '--local', 'user.name', safeName], repoPath);
    await runGit(['config', '--local', 'user.email', safeEmail], repoPath);
    return getRepoStatus(repoPath);
  });
}

function isSameRemoteRepo(previousUrl: string | null, nextUrl: string): boolean {
  if (previousUrl === nextUrl) {
    return true;
  }
  const previousLabel = extractGitHubRepoLabel(previousUrl)?.toLowerCase();
  const nextLabel = extractGitHubRepoLabel(nextUrl)?.toLowerCase();
  return previousLabel !== undefined && previousLabel === nextLabel;
}

/** Forgets what the previous remote contained, so ahead counts are not computed against it. */
async function dropOriginTracking(repoPath: string, branch: string): Promise<void> {
  await runGit(['update-ref', '-d', `refs/remotes/origin/${branch}`], repoPath);
  const remoteKey = `branch.${branch}.remote`;
  if ((await tryRunGit(['config', '--local', '--get', remoteKey], repoPath)) === 'origin') {
    // A configured upstream without a tracking ref would report 0 commits ahead.
    await runGit(['config', '--local', '--unset-all', remoteKey], repoPath);
    await tryRunGit(['config', '--local', '--unset-all', `branch.${branch}.merge`], repoPath);
  }
}

export async function setRemoteOrigin(
  rawRepoPath: string,
  rawRemoteUrl: string
): Promise<RepoStatus> {
  const repoPath = validateSafeRepoPath(rawRepoPath);
  const safeUrl = validateSafeRemoteUrl(rawRemoteUrl);

  return repoMutex.runExclusive(async () => {
    const status = await getRepoStatus(repoPath);
    if (!status.isGitRepo) {
      throw new Error('Thư mục được chọn chưa phải là một Git repository.');
    }

    const subcommand = status.remoteUrl !== null ? 'set-url' : 'add';
    await runGit(['remote', subcommand, 'origin', safeUrl], repoPath);
    if (subcommand === 'set-url' && status.branch && !isSameRemoteRepo(status.remoteUrl, safeUrl)) {
      await dropOriginTracking(repoPath, status.branch);
    }
    return getRepoStatus(repoPath);
  });
}

function killProcessTree(child: ChildProcess): void {
  // Surviving descendants may hold the pipes open, which would delay 'close' indefinitely.
  const releasePipes = () => {
    child.stdin?.destroy();
    child.stdout?.destroy();
    child.stderr?.destroy();
  };

  if (process.platform === 'win32') {
    const taskkill = path.join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'taskkill.exe');
    execFile(taskkill, ['/T', '/F', '/PID', String(child.pid)], { windowsHide: true }, (err) => {
      if (err) {
        child.kill();
      }
      releasePipes();
    });
    return;
  }

  try {
    // Negative pid: the whole process group created by `detached`.
    process.kill(-(child.pid as number), 'SIGKILL');
  } catch {
    child.kill('SIGKILL');
  }
  releasePipes();
}

/** Runs `git push` without any interactive prompt, killing the whole process tree on timeout. */
function runGitPush(args: string[], cwd: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const child = spawn(resolveGitBinary(), withSafeConfig(args), {
      cwd,
      shell: false,
      windowsHide: true,
      detached: process.platform !== 'win32',
      stdio: ['ignore', 'ignore', 'pipe'],
      env: {
        ...process.env,
        GIT_TERMINAL_PROMPT: '0',
        GIT_SSH_COMMAND: 'ssh -o BatchMode=yes',
      },
    });

    let stderr = '';
    let timedOut = false;
    const timer = setTimeout(() => {
      timedOut = true;
      killProcessTree(child);
    }, PUSH_TIMEOUT_MS);

    child.stderr.setEncoding('utf8');
    child.stderr.on('data', (chunk: string) => {
      stderr = `${stderr}${chunk}`.slice(-64 * 1024);
    });
    child.on('error', (err) => {
      clearTimeout(timer);
      reject(err);
    });
    child.on('close', (code) => {
      clearTimeout(timer);
      if (timedOut) {
        reject(new Error(PUSH_TIMEOUT_MESSAGE));
      } else if (code === 0) {
        resolve();
      } else {
        reject(new Error(stderr.trim() || `git push thoát với mã lỗi ${code}`));
      }
    });
  });
}

export async function pushDedicatedRepo(
  rawRepoPath: string,
  options?: { allowLocalRemoteForTest?: boolean }
): Promise<PushRepoResult> {
  const repoPath = validateSafeRepoPath(rawRepoPath);

  return repoMutex.runExclusive(async () => {
    const { status, failedQueries } = await readRepoSnapshot(repoPath);
    if (!status.isGitRepo) {
      throw new Error('Repository đích chưa được khởi tạo Git.');
    }
    assertStatusQueriesSucceeded(failedQueries);
    if (status.isDetachedHead || !status.branch) {
      throw new Error(
        'Repository đang ở trạng thái detached HEAD. Vui lòng checkout một nhánh trước khi push.'
      );
    }
    if (!isValidBranchName(status.branch)) {
      throw new Error('Tên nhánh Git hiện tại không hợp lệ hoặc chứa ký tự không an toàn.');
    }

    assertDedicatedEmptyRepo(status, PUSH_REFUSED_MESSAGE);

    if (!status.remoteUrl) {
      throw new Error(
        'Repository chưa được cấu hình remote origin. Vui lòng gắn GitHub remote URL trước khi push.'
      );
    }

    if (options?.allowLocalRemoteForTest !== true) {
      validateSafeRemoteUrl(status.remoteUrl);
      // `git push` targets pushurl / insteadOf rewrites, possibly several: check every one.
      const pushUrls = await runGit(['remote', 'get-url', '--push', '--all', 'origin'], repoPath);
      for (const pushUrl of pushUrls.split(/\r?\n/)) {
        validateSafeRemoteUrl(pushUrl);
      }
    }

    if (status.totalCommitCount <= 0) {
      throw new Error('Repository chưa có commit nào để push lên remote.');
    }

    const pushedCommitCount =
      status.aheadCount > 0 ? status.aheadCount : !status.hasUpstream ? status.totalCommitCount : 0;

    try {
      await runGitPush(
        ['push', '-u', 'origin', `refs/heads/${status.branch}:refs/heads/${status.branch}`],
        repoPath
      );
    } catch (err) {
      const combined = redactSecrets(err instanceof Error ? err.message : String(err));
      if (/non-fast-forward|fetch first|\[rejected\]/i.test(combined)) {
        throw new Error(
          'Push bị từ chối vì remote đã có commit khác (non-fast-forward). Tool không sử dụng --force để bảo vệ lịch sử remote.'
        );
      }
      throw new Error(combined || 'Không thể push commit lên remote.');
    }

    return {
      pushedBranch: status.branch,
      pushedCommitCount,
      remoteRepoLabel: status.remoteRepoLabel,
      status: await getRepoStatus(repoPath),
    };
  });
}

export function buildCommitPlan(params: {
  entries: CommitEntryInput[];
  startHour: number;
  endHour: number;
  messageTemplates: string[];
}): PlannedCommit[] {
  const { entries, startHour, endHour, messageTemplates } = params;
  if (!Array.isArray(entries)) {
    throw new Error('Danh sách ngày commit không hợp lệ.');
  }
  if (entries.length > MAX_ENTRIES_PER_PLAN) {
    throw new Error(`Số lượng ngày (${entries.length}) vượt quá giới hạn tối đa ${MAX_ENTRIES_PER_PLAN} ngày mỗi đợt.`);
  }

  const todayStr = getLocalTodayString();
  const minH = Math.max(0, Math.min(23, Math.floor(startHour)));
  const maxH = Math.max(minH, Math.min(23, Math.floor(endHour)));
  const usableTemplates = messageTemplates
    .filter((t): t is string => typeof t === 'string')
    .map((t) => t.replace(/[\r\n]+/g, ' ').trim())
    .filter(Boolean);
  const templates = usableTemplates.length > 0 ? usableTemplates : [DEFAULT_MESSAGE_TEMPLATE];

  const planned: PlannedCommit[] = [];

  for (const entry of entries) {
    if (!entry || typeof entry !== 'object' || !isValidCalendarDate(entry.date)) {
      throw new Error(`Ngày không hợp lệ: ${String(entry?.date)}`);
    }
    if (entry.date > todayStr) {
      throw new Error(`Không thể tạo commit cho ngày trong tương lai: ${entry.date}`);
    }
    const count = Math.floor(entry.count);
    if (!Number.isFinite(count) || count <= 0) {
      continue;
    }
    if (count > MAX_COMMITS_PER_BATCH || planned.length + count > MAX_COMMITS_PER_BATCH) {
      throw new Error(
        `Tổng số lượng commit vượt quá giới hạn tối đa ${MAX_COMMITS_PER_BATCH} commit mỗi đợt.`
      );
    }

    const [y, m, d] = entry.date.split('-').map((n) => Number.parseInt(n, 10));
    const minSecOfDay = minH * 3600;
    const maxSecOfDay = maxH * 3600 + 3599;
    const span = Math.max(1, maxSecOfDay - minSecOfDay + 1);

    const secondsList: number[] = [];
    for (let i = 0; i < count; i += 1) {
      secondsList.push(minSecOfDay + Math.floor(Math.random() * span));
    }
    secondsList.sort((a, b) => a - b);

    for (let i = 0; i < secondsList.length; i += 1) {
      const secOfDay = secondsList[i];
      const hh = Math.floor(secOfDay / 3600);
      const mm = Math.floor((secOfDay % 3600) / 60);
      const ss = secOfDay % 60;

      const localDate = new Date(y, m - 1, d, hh, mm, ss);
      const unixSeconds = Math.floor(localDate.getTime() / 1000);
      const tz = formatTimezoneOffset(localDate);
      const isoTimestamp = `${entry.date}T${String(hh).padStart(2, '0')}:${String(mm).padStart(2, '0')}:${String(ss).padStart(2, '0')}${tz.withColon}`;

      // planned.length is the 0-based position of this commit in the whole plan.
      const tpl = templates[planned.length % templates.length];
      const cleaned = tpl
        .replaceAll('{date}', entry.date)
        .replaceAll('{index}', String(i + 1))
        .replace(/[\r\n\0]+/g, ' ')
        .trim();
      // Cut by code points so a surrogate pair is never split.
      const message = Array.from(cleaned).slice(0, 200).join('');

      planned.push({
        date: entry.date,
        isoTimestamp,
        unixSeconds,
        tzOffsetNoColon: tz.noColon,
        message: message || `chore: update activity log (${entry.date})`,
      });
    }
  }

  planned.sort((a, b) => a.unixSeconds - b.unixSeconds);
  return planned;
}

async function runFastImportStream(
  repoPath: string,
  branchRef: string,
  beforeHeadSha: string | null,
  safeName: string,
  safeEmail: string,
  commits: PlannedCommit[]
): Promise<void> {
  // --done: a stream cut short (e.g. the server being stopped) must not update any ref.
  const child = spawn(resolveGitBinary(), withSafeConfig(['fast-import', '--quiet', '--done']), {
    cwd: repoPath,
    shell: false,
    windowsHide: true,
    detached: process.platform !== 'win32',
    stdio: ['pipe', 'pipe', 'pipe'],
  });

  let stderr = '';
  let settled = false;
  let timedOut = false;
  let stdinError: Error | null = null;

  const completion = new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => {
      // Reject from 'close', once the process is gone and can no longer touch the repository.
      // The whole tree: on Windows `git.exe` may be a wrapper around the process doing the work.
      timedOut = true;
      killProcessTree(child);
    }, FAST_IMPORT_TIMEOUT_MS);

    child.stderr.on('data', (chunk) => {
      stderr += String(chunk);
    });

    // A broken pipe means the process is exiting; 'close' reports why.
    child.stdin.on('error', (err) => {
      stdinError = err;
    });

    child.on('error', (err) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(new Error(redactSecrets(err.message)));
      }
    });

    child.on('close', (code) => {
      if (settled) {
        return;
      }
      settled = true;
      clearTimeout(timer);
      if (code === 0) {
        // The import completed, even if the timer fired while the process was exiting.
        resolve();
      } else if (timedOut) {
        reject(new Error('git fast-import vượt quá thời gian chờ (30 giây).'));
      } else {
        const cleaned = redactSecrets(stderr.trim() || stdinError?.message || '');
        reject(new Error(cleaned || `git fast-import thoát với mã lỗi ${code}`));
      }
    });
  });

  const waitDrainOrComplete = () => Promise.race([once(child.stdin, 'drain'), completion]);

  try {
    for (let i = 0; i < commits.length; i += 1) {
      if (settled || timedOut) {
        break;
      }
      const c = commits[i];
      const msgBytes = Buffer.byteLength(c.message, 'utf8');
      const chunkLines = [
        `commit ${branchRef}`,
        `mark :${i + 1}`,
        `author ${safeName} <${safeEmail}> ${c.unixSeconds} ${c.tzOffsetNoColon}`,
        `committer ${safeName} <${safeEmail}> ${c.unixSeconds} ${c.tzOffsetNoColon}`,
        `data ${msgBytes}`,
        c.message,
      ];
      if (i === 0 && beforeHeadSha !== null) {
        chunkLines.push(`from ${beforeHeadSha}`);
      }

      const canContinue = child.stdin.write(`${chunkLines.join('\n')}\n`, 'utf8');
      if (!canContinue && !settled) {
        await waitDrainOrComplete();
      }
    }

    if (!settled && !timedOut) {
      const canContinue = child.stdin.write('done\n', 'utf8');
      if (!canContinue && !settled) {
        await waitDrainOrComplete();
      }
      child.stdin.end();
    }
  } finally {
    await completion;
  }
}

/** Compare-and-swap: moves the branch back only while it still points at `afterSha`. */
async function restoreBranch(
  repoPath: string,
  branchRef: string,
  beforeSha: string | null,
  afterSha: string
): Promise<void> {
  await runGit(
    beforeSha === null
      ? ['update-ref', '-d', branchRef, afterSha]
      : ['update-ref', branchRef, beforeSha, afterSha],
    repoPath
  );
}

async function readBranchSha(repoPath: string, branchRef: string): Promise<string | null> {
  try {
    return await execGit(['rev-parse', '--verify', '--quiet', branchRef], repoPath);
  } catch (err) {
    // 1: the ref does not exist (unborn branch).
    if ((err as { code?: unknown }).code === 1) {
      return null;
    }
    throw new Error(redactSecrets(err instanceof Error ? err.message : String(err)));
  }
}

/**
 * A failed import may still have moved the branch (git can finish just as it is being stopped).
 * Those commits have no history record, so they are removed. A tip written by anyone else stays.
 */
async function discardFailedImport(
  repoPath: string,
  branchRef: string,
  beforeSha: string | null,
  safeName: string,
  safeEmail: string,
  commits: PlannedCommit[]
): Promise<void> {
  const tip = await readBranchSha(repoPath, branchRef);
  if (tip === null || tip === beforeSha) {
    return;
  }

  const last = commits[commits.length - 1];
  const range = beforeSha === null ? tip : `${beforeSha}..${tip}`;
  const addedCount = Number(await runGit(['rev-list', '--count', range], repoPath));
  const rawTip = await runGit(['cat-file', 'commit', tip], repoPath);
  const expectedEnd = `\ncommitter ${safeName} <${safeEmail}> ${last.unixSeconds} ${last.tzOffsetNoColon}\n\n${last.message}`;
  if (addedCount === commits.length && rawTip.endsWith(expectedEnd)) {
    await restoreBranch(repoPath, branchRef, beforeSha, tip);
  }
}

export async function executeCommitPlan(params: {
  repoPath: string;
  commits: PlannedCommit[];
}): Promise<{ batch: BatchRecord; status: RepoStatus }> {
  const repoPath = validateSafeRepoPath(params.repoPath);
  const { commits } = params;

  if (!Array.isArray(commits) || commits.length === 0) {
    throw new Error('Không có commit nào để tạo.');
  }

  if (commits.length > MAX_COMMITS_PER_BATCH) {
    throw new Error(
      `Số lượng commit (${commits.length}) vượt quá giới hạn tối đa ${MAX_COMMITS_PER_BATCH} commit mỗi đợt.`
    );
  }

  const todayStr = getLocalTodayString();
  const validatedCommits = commits.map((c) => validatePlannedCommit(c, todayStr));
  validatedCommits.sort((a, b) => a.unixSeconds - b.unixSeconds);

  return repoMutex.runExclusive(async () => {
    const { status, failedQueries } = await readRepoSnapshot(repoPath);
    if (!status.isGitRepo) {
      throw new Error('Repository đích chưa được khởi tạo Git.');
    }
    assertStatusQueriesSucceeded(failedQueries);
    if (status.isDetachedHead || !status.branch) {
      throw new Error('Repository đang ở trạng thái detached HEAD. Vui lòng checkout một nhánh trước.');
    }
    if (!isValidBranchName(status.branch)) {
      throw new Error('Tên nhánh Git hiện tại không hợp lệ hoặc chứa ký tự không an toàn.');
    }
    assertDedicatedEmptyRepo(status, EXECUTE_REFUSED_MESSAGE);

    const safeName = sanitizeGitIdentity(status.authorName);
    const safeEmail = sanitizeGitIdentity(status.authorEmail);
    if (!safeName || !safeEmail) {
      throw new Error('Chưa cấu hình git user.name hoặc user.email cho repository.');
    }

    const beforeHeadSha = status.headSha;
    if (beforeHeadSha !== null && !isValidGitSha(beforeHeadSha)) {
      throw new Error('HEAD SHA hiện tại của repository không hợp lệ.');
    }
    const branchRef = `refs/heads/${status.branch}`;

    try {
      await runFastImportStream(
        repoPath,
        branchRef,
        beforeHeadSha,
        safeName,
        safeEmail,
        validatedCommits
      );
    } catch (importError) {
      try {
        await discardFailedImport(
          repoPath,
          branchRef,
          beforeHeadSha,
          safeName,
          safeEmail,
          validatedCommits
        );
      } catch (rollbackErr) {
        const cause = importError instanceof Error ? importError.message : String(importError);
        const rollbackCause =
          rollbackErr instanceof Error ? rollbackErr.message : String(rollbackErr);
        throw new Error(
          redactSecrets(
            `Tạo commit thất bại và không thể tự rollback nhánh ${status.branch}. Lỗi tạo commit: ${cause}. Lỗi rollback: ${rollbackCause}`
          )
        );
      }
      throw importError;
    }

    let afterHeadSha: string | null = null;
    let batch: BatchRecord;
    try {
      afterHeadSha = await runGit(['rev-parse', '--verify', branchRef], repoPath);
      batch = {
        id: crypto.randomUUID(),
        repoPath,
        branchName: status.branch,
        beforeHeadSha,
        afterHeadSha,
        commitCount: validatedCommits.length,
        createdAt: new Date().toISOString(),
        firstDate: validatedCommits[0].date,
        lastDate: validatedCommits[validatedCommits.length - 1].date,
      };
      await appendBatch(batch);
    } catch (err) {
      // Commits without a history record could neither be undone nor safely retried.
      const cause = redactSecrets(err instanceof Error ? err.message : String(err));
      try {
        const createdSha =
          afterHeadSha ?? (await runGit(['rev-parse', '--verify', branchRef], repoPath));
        await restoreBranch(repoPath, branchRef, beforeHeadSha, createdSha);
      } catch (rollbackErr) {
        const rollbackCause =
          rollbackErr instanceof Error ? rollbackErr.message : String(rollbackErr);
        throw new Error(
          `Đã tạo commit nhưng không ghi được lịch sử và không thể tự rollback nhánh ${status.branch}. Lỗi ghi: ${cause}. Lỗi rollback: ${redactSecrets(rollbackCause)}`
        );
      }
      throw new Error(
        `Không ghi được lịch sử đợt commit nên đã rollback các commit vừa tạo. Chi tiết: ${cause}`
      );
    }

    const nextStatus = await getRepoStatus(repoPath);
    return { batch, status: nextStatus };
  });
}

async function isReachableFromUpstream(
  repoPath: string,
  sha: string,
  branch: string
): Promise<boolean> {
  try {
    await execGit(['merge-base', '--is-ancestor', sha, `${branch}@{u}`], repoPath);
    return true;
  } catch (err) {
    // 1: not an ancestor. 128: no upstream, or its tracking ref does not exist yet.
    const code = (err as { code?: unknown }).code;
    if (code === 1 || code === 128) {
      return false;
    }
    throw new Error(redactSecrets(err instanceof Error ? err.message : String(err)));
  }
}

export async function undoLastBatch(rawRepoPath: string): Promise<{
  undoneBatch: BatchRecord;
  status: RepoStatus;
}> {
  const repoPath = validateSafeRepoPath(rawRepoPath);

  return repoMutex.runExclusive(async () => {
    try {
      const { status, failedQueries } = await readRepoSnapshot(repoPath);
      if (!status.isGitRepo) {
        throw new Error('Thư mục hiện tại không phải là Git repository.');
      }
      assertStatusQueriesSucceeded(failedQueries);

      const latest = await getLatestBatchForRepo(repoPath);
      if (!latest) {
        throw new Error('Không có đợt commit nào do tool tạo để hoàn tác cho repository này.');
      }

      if (!isValidBranchName(latest.branchName) || !isValidGitSha(latest.afterHeadSha)) {
        throw new Error('Dữ liệu lịch sử batch bị hỏng hoặc không hợp lệ.');
      }

      if (latest.beforeHeadSha !== null && !isValidGitSha(latest.beforeHeadSha)) {
        throw new Error('Mã beforeHeadSha trong lịch sử batch không hợp lệ.');
      }

      if (status.branch !== latest.branchName) {
        throw new Error(
          `Nhánh hiện tại (${status.branch ?? 'detached'}) không khớp nhánh của đợt commit (${latest.branchName}).`
        );
      }

      // HEAD already at the pre-batch state (e.g. an earlier undo could not save history):
      // only the record is left to remove.
      if (status.headSha !== latest.beforeHeadSha) {
        if (status.headSha !== latest.afterHeadSha) {
          throw new Error(HEAD_CHANGED_MESSAGE);
        }
        if (await isReachableFromUpstream(repoPath, latest.afterHeadSha, latest.branchName)) {
          throw new Error(ALREADY_PUSHED_MESSAGE);
        }
        // Only the ref moves; working tree and index are left untouched.
        await restoreBranch(
          repoPath,
          `refs/heads/${latest.branchName}`,
          latest.beforeHeadSha,
          latest.afterHeadSha
        );
      }

      await popBatchById(latest.id);
      const nextStatus = await getRepoStatus(repoPath);
      return { undoneBatch: latest, status: nextStatus };
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      throw new Error(redactSecrets(msg));
    }
  });
}
