import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const RESERVED_WINDOWS_NAMES = /^(?:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])$/i;

// Two leading separators in any combination of slash and backslash
const UNC_PREFIX = /^[\\/]{2}/;

const BLOCKED_SYSTEM_DIRS = [
  'Windows',
  'Program Files',
  'Program Files (x86)',
  'ProgramData',
  'Recovery',
  '$Recycle.Bin',
  'System Volume Information',
];

const BLOCKED_HOME_SUBDIRS = [
  '.ssh',
  '.gnupg',
  '.aws',
  '.azure',
  '.kube',
  '.gemini',
  '.config',
  '.docker',
  '.cargo',
  '.rustup',
  '.npm',
  '.git-credentials',
  '.gitconfig',
  'AppData',
];

const BLOCKED_WORKSPACE_SUBDIRS = [
  'src',
  'src-tauri',
  'server',
  'node_modules',
  'dist',
  'tests',
  '.agents',
  'docs',
  '.git',
  'scripts',
  'public',
  'build',
  'release',
];

function normalizeForCompare(targetPath: string): string {
  const resolved = path.resolve(targetPath).replace(/[\\/]+$/, '');
  return process.platform === 'win32' ? resolved.toLowerCase() : resolved;
}

function isSameOrDescendant(candidate: string, target: string): boolean {
  const c = normalizeForCompare(candidate);
  const t = normalizeForCompare(target);
  if (!t) {
    return false;
  }
  return c === t || c.startsWith(`${t}${path.sep}`);
}

function hasReservedDeviceSegment(targetPath: string): boolean {
  const segments = targetPath.split(/[\\/]+/).filter(Boolean);
  for (const segment of segments) {
    // Reject trailing dots or spaces on any segment (Win32 normalization pitfall)
    if (/[. ]$/.test(segment)) {
      return true;
    }
    const baseName = segment.trim().split('.')[0];
    if (RESERVED_WINDOWS_NAMES.test(baseName)) {
      return true;
    }
  }
  return false;
}

/** On Windows, `path.isAbsolute` also accepts `\rooted` paths, which depend on the current drive. */
function isFullyQualifiedPath(targetPath: string): boolean {
  return process.platform === 'win32'
    ? /^[A-Za-z]:[\\/]/.test(targetPath)
    : path.isAbsolute(targetPath);
}

function hasAlternateDataStreamColon(targetPath: string): boolean {
  const withoutDrive = targetPath.replace(/^[A-Za-z]:/, '');
  return withoutDrive.includes(':');
}

function resolveWithRealAncestor(targetPath: string): string {
  const missingSegments: string[] = [];
  let current = path.resolve(targetPath);

  while (true) {
    try {
      const real = fs.realpathSync.native(current);
      return missingSegments.length > 0
        ? path.join(real, ...missingSegments.reverse())
        : real;
    } catch {
      const parent = path.dirname(current);
      if (parent === current) {
        return path.resolve(targetPath);
      }
      missingSegments.push(path.basename(current));
      current = parent;
    }
  }
}

let configuredAppRoot: string = process.env.TOOL_APP_ROOT
  ? path.resolve(process.env.TOOL_APP_ROOT)
  : process.cwd();
let extraBlockedAppRoots: string[] = [];

/**
 * Configures the application root directory (and any extra protected app directories such as
 * the Electron binary directory or resources directory) used by `validateSafeRepoPath`.
 */
export function configureAppRoot(appRootDir: string, extraRoots: string[] = []): void {
  configuredAppRoot = path.resolve(appRootDir);
  extraBlockedAppRoots = extraRoots
    .filter((r) => typeof r === 'string' && r.trim().length > 0)
    .map((r) => path.resolve(r));
}

/**
 * Resets the configured application root and extra protected directories back to defaults.
 */
export function resetAppRoot(): void {
  configuredAppRoot = process.env.TOOL_APP_ROOT
    ? path.resolve(process.env.TOOL_APP_ROOT)
    : process.cwd();
  extraBlockedAppRoots = [];
}

/**
 * Returns the currently configured application root directory.
 */
export function getAppRootDir(): string {
  return configuredAppRoot;
}

/**
 * Validates that a user-supplied repository path is safe for local git operations.
 * Rejects control characters, UNC/device paths, Windows reserved names, system directories,
 * user profile root / sensitive dotfiles, and the tool's own source/build directories.
 */
export function validateSafeRepoPath(
  rawPath: string,
  workspaceRoot: string = getAppRootDir()
): string {
  if (typeof rawPath !== 'string') {
    throw new Error('Đường dẫn repository không hợp lệ.');
  }

  if (/[\x00-\x1f]/.test(rawPath)) {
    throw new Error('Đường dẫn repository chứa ký tự điều khiển không hợp lệ.');
  }

  const trimmed = rawPath.trim();
  if (!trimmed) {
    throw new Error('Đường dẫn repository không được để trống (không hợp lệ).');
  }

  // Must run before any realpath call: touching a UNC path can leak NTLM credentials
  if (UNC_PREFIX.test(trimmed)) {
    throw new Error('Đường dẫn UNC hoặc thiết bị mạng bị chặn vì không an toàn.');
  }

  // A relative path would resolve against whatever the process working directory happens to be.
  if (!isFullyQualifiedPath(trimmed)) {
    throw new Error('Đường dẫn repository không hợp lệ: cần nhập đường dẫn tuyệt đối.');
  }

  if (hasAlternateDataStreamColon(trimmed)) {
    throw new Error('Đường dẫn chứa NTFS Alternate Data Stream (:) bị chặn vì không an toàn.');
  }

  if (hasReservedDeviceSegment(trimmed)) {
    throw new Error('Tên thiết bị dành riêng hoặc dấu chấm cuối của Windows bị chặn vì không hợp lệ.');
  }

  const resolved = resolveWithRealAncestor(trimmed);

  if (
    UNC_PREFIX.test(resolved) ||
    hasAlternateDataStreamColon(resolved) ||
    hasReservedDeviceSegment(resolved)
  ) {
    throw new Error('Đường dẫn đích sau khi phân giải không an toàn.');
  }

  const parsedRoot = path.parse(resolved).root;
  if (parsedRoot && normalizeForCompare(resolved) === normalizeForCompare(parsedRoot)) {
    throw new Error('Không được chọn thư mục gốc ổ đĩa làm repository vì không an toàn.');
  }

  if (parsedRoot) {
    for (const systemDir of BLOCKED_SYSTEM_DIRS) {
      if (isSameOrDescendant(resolved, path.join(parsedRoot, systemDir))) {
        throw new Error(`Thư mục hệ thống (${systemDir}) bị chặn vì không an toàn.`);
      }
    }

    if (normalizeForCompare(resolved) === normalizeForCompare(path.join(parsedRoot, 'Users'))) {
      throw new Error('Thư mục Users gốc bị chặn vì không an toàn.');
    }
  }

  const realHome = resolveWithRealAncestor(os.homedir());
  if (normalizeForCompare(resolved) === normalizeForCompare(realHome)) {
    throw new Error('Không được chọn trực tiếp thư mục người dùng gốc vì không an toàn.');
  }

  for (const sensitiveDir of BLOCKED_HOME_SUBDIRS) {
    if (isSameOrDescendant(resolved, path.join(realHome, sensitiveDir))) {
      throw new Error(`Thư mục nhạy cảm (${sensitiveDir}) bị chặn vì không an toàn.`);
    }
  }

  const realWorkspace = resolveWithRealAncestor(workspaceRoot);
  if (normalizeForCompare(resolved) === normalizeForCompare(realWorkspace)) {
    throw new Error('Không được chọn trực tiếp thư mục gốc của công cụ vì không an toàn.');
  }

  for (const toolSubdir of BLOCKED_WORKSPACE_SUBDIRS) {
    if (isSameOrDescendant(resolved, path.join(realWorkspace, toolSubdir))) {
      throw new Error(`Thư mục nội bộ của công cụ (${toolSubdir}) bị chặn vì không an toàn.`);
    }
  }

  for (const extraRoot of extraBlockedAppRoots) {
    const realExtra = resolveWithRealAncestor(extraRoot);
    if (isSameOrDescendant(resolved, realExtra)) {
      throw new Error('Thư mục ứng dụng được bảo vệ bị chặn vì không an toàn.');
    }
  }

  return resolved;
}

const SECRET_PATTERN =
  /(?:gh[pousr]_[A-Za-z0-9_]{8,}|github_pat_[A-Za-z0-9_]{8,}|Bearer\s+[^\s"']+)/gi;

const URL_CREDENTIALS_PATTERN = /(https?:\/\/)([^/\s:@]+:[^/\s@]+@)/gi;

/**
 * Replaces GitHub tokens, Bearer credentials, and URL basic-auth credentials with `<REDACTED>`.
 */
export function redactSecrets(text: string): string {
  return String(text)
    .replace(URL_CREDENTIALS_PATTERN, '$1<REDACTED>@')
    .replace(SECRET_PATTERN, '<REDACTED>');
}

/**
 * Strict FIFO async mutex ensuring exclusive execution even when tasks reject.
 */
export class AsyncMutex {
  private tail: Promise<void> = Promise.resolve();

  async runExclusive<T>(fn: () => Promise<T>): Promise<T> {
    const previous = this.tail;
    let release!: () => void;
    this.tail = new Promise<void>((resolve) => {
      release = resolve;
    });

    await previous;
    try {
      return await fn();
    } finally {
      release();
    }
  }
}

export const repoMutex = new AsyncMutex();
export const storageMutex = new AsyncMutex();
