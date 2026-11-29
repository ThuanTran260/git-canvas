import fs from 'node:fs';
import path from 'node:path';

const GIT_FILE_NAME = process.platform === 'win32' ? 'git.exe' : 'git';

// Drive-letter or UNC only: `\dir` counts as absolute for Node but still depends on the current drive.
const WINDOWS_FULLY_QUALIFIED = /^(?:[A-Za-z]:[\\/]|\\\\)/;

function isFullyQualified(dir: string): boolean {
  return process.platform === 'win32' ? WINDOWS_FULLY_QUALIFIED.test(dir) : path.isAbsolute(dir);
}

/**
 * Searches only the absolute entries of a PATH value for a real git executable (`git.exe` on
 * Windows). Relative entries are skipped so the current directory is never consulted.
 */
export function findGitInPath(pathValue: string | undefined): string | null {
  for (const rawEntry of (pathValue ?? '').split(path.delimiter)) {
    const dir = rawEntry.trim().replace(/^"(.*)"$/, '$1');
    if (!isFullyQualified(dir)) {
      continue;
    }
    const candidate = path.join(dir, GIT_FILE_NAME);
    try {
      if (!fs.statSync(candidate).isFile()) {
        continue;
      }
      if (process.platform !== 'win32') {
        fs.accessSync(candidate, fs.constants.X_OK);
      }
      return candidate;
    } catch {
      // Not in this directory; keep looking.
    }
  }
  return null;
}

let cachedGitBinary: string | null = null;

/**
 * Returns the absolute path of git, resolved once. Spawning by name would let Windows pick up a
 * `git.exe` planted in the user-selected repository used as the working directory.
 */
export function resolveGitBinary(): string {
  cachedGitBinary ??= findGitInPath(process.env.PATH);
  if (!cachedGitBinary) {
    throw new Error('Không tìm thấy git.exe trong PATH.');
  }
  return cachedGitBinary;
}
