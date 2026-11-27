import fs from 'node:fs';
import path from 'node:path';
import { validateSafeRepoPath } from '../server/services/pathGuard.js';

const ALLOWED_EXTERNAL_HOSTS = new Set([
  'github.com',
  'www.github.com',
  'docs.github.com',
]);

/**
 * Allows in-app navigation strictly to the ephemeral loopback origin `http://127.0.0.1:<boundPort>`.
 */
export function isAllowedAppNavigation(rawUrl: string, boundPort: number): boolean {
  if (
    typeof rawUrl !== 'string' ||
    !rawUrl ||
    !Number.isInteger(boundPort) ||
    boundPort <= 0 ||
    boundPort > 65535
  ) {
    return false;
  }

  try {
    const parsed = new URL(rawUrl);
    return (
      parsed.protocol === 'http:' &&
      parsed.hostname === '127.0.0.1' &&
      (parsed.port || '80') === String(boundPort) &&
      !parsed.username &&
      !parsed.password
    );
  } catch {
    return false;
  }
}

/**
 * Allows opening external browser URLs strictly for HTTPS GitHub and GitHub Docs hosts.
 */
export function isAllowedExternalUrl(rawUrl: string): boolean {
  if (typeof rawUrl !== 'string' || !rawUrl) {
    return false;
  }

  try {
    const parsed = new URL(rawUrl);
    if (parsed.port) {
      return false;
    }
    return (
      parsed.protocol === 'https:' &&
      ALLOWED_EXTERNAL_HOSTS.has(parsed.hostname.toLowerCase()) &&
      !parsed.username &&
      !parsed.password
    );
  } catch {
    return false;
  }
}

/**
 * Validates both the IPC sender frame origin and the selected repository folder path.
 */
export function validatePickedRepoFolder(
  senderFrameUrl: string,
  boundPort: number,
  chosenPath: string | null
): { path: string | null; error?: string } {
  if (!isAllowedAppNavigation(senderFrameUrl, boundPort)) {
    throw new Error('Untrusted IPC sender frame');
  }

  if (!chosenPath) {
    return { path: null };
  }

  try {
    const safePath = validateSafeRepoPath(chosenPath);
    return { path: safePath };
  } catch (err) {
    return {
      path: null,
      error: err instanceof Error ? err.message : 'Đường dẫn thư mục không hợp lệ.',
    };
  }
}

/**
 * Ensures standard Windows Git and GitHub CLI directories exist on `process.env.PATH`
 * when the Electron app is launched from Explorer or a Start Menu shortcut.
 */
export function ensureWindowsCliPath(): void {
  if (process.platform !== 'win32') {
    return;
  }

  const programFiles = process.env['ProgramFiles'] || 'C:\\Program Files';
  const programFilesX86 = process.env['ProgramFiles(x86)'] || 'C:\\Program Files (x86)';
  const localAppData = process.env['LOCALAPPDATA'] || '';

  const candidates = [
    path.join(programFiles, 'Git', 'cmd'),
    path.join(programFiles, 'GitHub CLI'),
    path.join(programFilesX86, 'Git', 'cmd'),
    path.join(programFilesX86, 'GitHub CLI'),
    localAppData ? path.join(localAppData, 'Programs', 'Git', 'cmd') : '',
    localAppData ? path.join(localAppData, 'Programs', 'GitHub CLI') : '',
  ].filter(Boolean);

  const normalizeEntry = (entry: string) => entry.replace(/[\\/]+$/, '').toLowerCase();
  const currentPath = process.env.PATH || '';
  const existingEntries = new Set(
    currentPath
      .split(path.delimiter)
      .map((entry) => entry.trim())
      .filter(Boolean)
      .map(normalizeEntry)
  );

  const additions: string[] = [];
  for (const candidate of candidates) {
    const normalized = normalizeEntry(candidate);
    if (!existingEntries.has(normalized) && fs.existsSync(candidate)) {
      additions.push(candidate);
      existingEntries.add(normalized);
    }
  }

  if (additions.length > 0) {
    process.env.PATH = currentPath
      ? `${currentPath}${path.delimiter}${additions.join(path.delimiter)}`
      : additions.join(path.delimiter);
  }
}
