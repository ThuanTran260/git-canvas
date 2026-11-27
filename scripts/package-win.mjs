import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = path.resolve(__dirname, '..');

const REQUIRED_UNPACKED_FILES = [
  'GitHub Contribution Filler.exe',
  'resources/app.asar',
  'resources/app.asar.unpacked/dist/index.html',
  'resources/app.asar.unpacked/build/icon.ico',
  'resources/app.asar.unpacked/build/icon.png',
];

const FORBIDDEN_TOP_OR_UNPACKED_DIRS = new Set([
  'tests',
  'server',
  'src',
  'electron',
  'scripts',
  '.agents',
  'docs',
]);

const FORBIDDEN_ANYWHERE_NAMES = new Set([
  '.tool-config.json',
  '.tool-history.json',
  'contribution-repo',
]);

function isForbiddenRelPath(relPosix) {
  const segments = relPosix.split('/');
  const baseName = segments[segments.length - 1];

  if (
    FORBIDDEN_ANYWHERE_NAMES.has(baseName) ||
    baseName === '.env' ||
    baseName.startsWith('.env.') ||
    baseName.endsWith('.map')
  ) {
    return true;
  }

  if (FORBIDDEN_TOP_OR_UNPACKED_DIRS.has(segments[0])) {
    return true;
  }

  if (segments[0] === 'resources' && segments.length >= 2) {
    if (FORBIDDEN_TOP_OR_UNPACKED_DIRS.has(segments[1])) {
      return true;
    }
    if (
      (segments[1] === 'app.asar.unpacked' || segments[1] === 'app') &&
      segments.length >= 3 &&
      FORBIDDEN_TOP_OR_UNPACKED_DIRS.has(segments[2])
    ) {
      return true;
    }
  }

  return false;
}

function collectForbiddenLeaks(unpackedDir) {
  const leaks = [];

  function walk(currentDir) {
    const entries = fs.readdirSync(currentDir, { withFileTypes: true });
    for (const entry of entries) {
      const fullPath = path.join(currentDir, entry.name);
      const relPosix = path.relative(unpackedDir, fullPath).replace(/\\/g, '/');

      if (isForbiddenRelPath(relPosix)) {
        leaks.push(relPosix);
      }

      if (entry.isDirectory()) {
        walk(fullPath);
      }
    }
  }

  walk(unpackedDir);
  return leaks;
}

function verifyPackagedOutput() {
  const unpackedDir = path.join(ROOT_DIR, 'release', 'win-unpacked');
  if (!fs.existsSync(unpackedDir) || !fs.statSync(unpackedDir).isDirectory()) {
    console.error(`[package-win] Missing expected unpacked directory: ${unpackedDir}`);
    process.exit(1);
  }

  const missing = [];
  for (const relFile of REQUIRED_UNPACKED_FILES) {
    const fullPath = path.join(unpackedDir, ...relFile.split('/'));
    if (!fs.existsSync(fullPath) || !fs.statSync(fullPath).isFile()) {
      missing.push(relFile);
    }
  }

  const leaks = collectForbiddenLeaks(unpackedDir);

  if (missing.length > 0 || leaks.length > 0) {
    if (missing.length > 0) {
      console.error(
        `[package-win] Missing required packaged files in release/win-unpacked:\n  - ${missing.join('\n  - ')}`
      );
    }
    if (leaks.length > 0) {
      console.error(
        `[package-win] Forbidden files/directories leaked into release/win-unpacked:\n  - ${leaks.join('\n  - ')}`
      );
    }
    process.exit(1);
  }

  console.log(
    `[package-win] Verified release/win-unpacked: all ${REQUIRED_UNPACKED_FILES.length} required artifacts present, 0 leaks.`
  );
}

const args = process.argv.slice(2);
const builderCli = path.join(ROOT_DIR, 'node_modules', 'electron-builder', 'cli.js');

const env = {
  ...process.env,
  CSC_IDENTITY_AUTO_DISCOVERY: 'false',
};

let result;
if (fs.existsSync(builderCli)) {
  result = spawnSync(process.execPath, [builderCli, '--win', ...args], {
    cwd: ROOT_DIR,
    stdio: 'inherit',
    shell: false,
    windowsHide: true,
    env,
  });
} else {
  const comSpec = process.env.ComSpec || 'cmd.exe';
  result = spawnSync(
    comSpec,
    ['/d', '/c', 'npx.cmd', 'electron-builder', '--win', ...args],
    {
      cwd: ROOT_DIR,
      stdio: 'inherit',
      shell: false,
      windowsHide: true,
      env,
    }
  );
}

if (result.error) {
  console.error('[package-win] Failed to execute electron-builder:', result.error);
  process.exit(1);
}

if (result.status !== 0) {
  process.exit(result.status ?? 1);
}

verifyPackagedOutput();
