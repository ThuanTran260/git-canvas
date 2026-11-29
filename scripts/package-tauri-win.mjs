import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, '..');

export const MAX_EXE_BYTES = 25 * 1024 * 1024;
export const SETUP_EXE_NAME = 'GitHub Contribution Filler Setup 1.0.0.exe';
export const PORTABLE_EXE_NAME = 'GitHub Contribution Filler Portable 1.0.0.exe';
const EXPECTED_RELEASE_FILES = [PORTABLE_EXE_NAME, SETUP_EXE_NAME].sort();

const CARGO_BIN_DIR = 'E:\\Rust\\.cargo\\bin';

function buildChildEnv() {
  const env = { ...process.env };
  const pathKey = Object.keys(env).find((key) => key.toLowerCase() === 'path') ?? 'PATH';
  const currentPath = env[pathKey] ?? '';
  const hasCargoBin = currentPath
    .split(path.delimiter)
    .some((segment) => segment.trim().toLowerCase() === CARGO_BIN_DIR.toLowerCase());

  if (!hasCargoBin) {
    env[pathKey] = currentPath ? `${CARGO_BIN_DIR}${path.delimiter}${currentPath}` : CARGO_BIN_DIR;
  }

  return env;
}

function runWinCommand(commandArgs, env) {
  const comSpec = process.env.ComSpec || 'cmd.exe';
  const result = spawnSync(comSpec, ['/d', '/c', ...commandArgs], {
    cwd: ROOT_DIR,
    stdio: 'inherit',
    shell: false,
    windowsHide: true,
    env,
  });

  if (result.error) {
    console.error(`[package-tauri-win] Failed to execute "${commandArgs.join(' ')}":`, result.error);
    process.exit(1);
  }

  if (result.status !== 0) {
    console.error(
      `[package-tauri-win] Command "${commandArgs.join(' ')}" exited with status ${result.status ?? 1}.`
    );
    process.exit(result.status ?? 1);
  }
}

function assertSafeReleaseDir(releaseDir) {
  const resolved = path.resolve(releaseDir);
  const expected = path.resolve(ROOT_DIR, 'release');
  if (resolved !== expected || path.basename(resolved) !== 'release' || path.dirname(resolved) !== ROOT_DIR) {
    console.error(`[package-tauri-win] Refusing to modify unexpected release directory: ${resolved}`);
    process.exit(1);
  }
}

function findNsisSetupExe(nsisDir) {
  if (!fs.existsSync(nsisDir) || !fs.statSync(nsisDir).isDirectory()) {
    console.error(`[package-tauri-win] Missing NSIS bundle directory: ${nsisDir}`);
    process.exit(1);
  }

  const candidates = fs
    .readdirSync(nsisDir, { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.toLowerCase().endsWith('-setup.exe'))
    .map((entry) => {
      const fullPath = path.join(nsisDir, entry.name);
      return {
        name: entry.name,
        fullPath,
        mtimeMs: fs.statSync(fullPath).mtimeMs,
      };
    });

  if (candidates.length === 0) {
    console.error(`[package-tauri-win] No *-setup.exe found inside ${nsisDir}`);
    process.exit(1);
  }

  if (candidates.length === 1) {
    return candidates[0].fullPath;
  }

  // If stale setup files exist alongside current version, prefer current version then newest mtime
  candidates.sort((a, b) => {
    const aHasVersion = a.name.includes('1.0.0') ? 1 : 0;
    const bHasVersion = b.name.includes('1.0.0') ? 1 : 0;
    if (aHasVersion !== bHasVersion) {
      return bHasVersion - aHasVersion;
    }
    return b.mtimeMs - a.mtimeMs;
  });

  return candidates[0].fullPath;
}

function formatMb(bytes) {
  return (bytes / (1024 * 1024)).toFixed(2);
}

export function verifyTauriReleaseDir(releaseDir, options = {}) {
  const exitOnFailure = options.exitOnFailure ?? true;
  const fail = (message) => {
    if (exitOnFailure) {
      console.error(message);
      process.exit(1);
    }
    throw new Error(message);
  };

  if (!fs.existsSync(releaseDir) || !fs.statSync(releaseDir).isDirectory()) {
    fail(`[package-tauri-win] Release directory missing: ${releaseDir}`);
  }

  const entries = fs.readdirSync(releaseDir, { withFileTypes: true });
  const unexpected = entries.filter(
    (entry) => !entry.isFile() || !EXPECTED_RELEASE_FILES.includes(entry.name)
  );
  if (unexpected.length > 0) {
    fail(
      `[package-tauri-win] Forbidden extra entries in release/: ${unexpected
        .map((e) => (e.isDirectory() ? `${e.name}/` : e.name))
        .join(', ')}`
    );
  }

  const actualNames = entries.map((entry) => entry.name).sort();
  if (
    actualNames.length !== EXPECTED_RELEASE_FILES.length ||
    actualNames.some((name, index) => name !== EXPECTED_RELEASE_FILES[index])
  ) {
    fail(
      `[package-tauri-win] Expected exactly [${EXPECTED_RELEASE_FILES.join(', ')}] in release/, found [${actualNames.join(', ')}]`
    );
  }

  const setupPath = path.join(releaseDir, SETUP_EXE_NAME);
  const portablePath = path.join(releaseDir, PORTABLE_EXE_NAME);
  const setupStat = fs.statSync(setupPath);
  const portableStat = fs.statSync(portablePath);

  if (setupStat.size <= 0 || setupStat.size >= MAX_EXE_BYTES) {
    fail(
      `[package-tauri-win] Setup installer size out of bounds (0 < size < ${MAX_EXE_BYTES}): ${setupStat.size} bytes`
    );
  }

  if (portableStat.size <= 0 || portableStat.size >= MAX_EXE_BYTES) {
    fail(
      `[package-tauri-win] Portable executable size out of bounds (0 < size < ${MAX_EXE_BYTES}): ${portableStat.size} bytes`
    );
  }

  const summary = `[package-tauri-win] Setup: ${formatMb(setupStat.size)} MB (${setupStat.size} bytes), Portable: ${formatMb(portableStat.size)} MB (${portableStat.size} bytes) — 0 leaks`;
  console.log(summary);

  return {
    setupBytes: setupStat.size,
    portableBytes: portableStat.size,
    setupPath,
    portablePath,
  };
}

function main() {
  const releaseDir = path.resolve(ROOT_DIR, 'release');
  assertSafeReleaseDir(releaseDir);

  fs.rmSync(releaseDir, { recursive: true, force: true });
  fs.mkdirSync(releaseDir, { recursive: true });

  const env = buildChildEnv();

  console.log('[package-tauri-win] Building crisp multi-DPI icons...');
  runWinCommand(['npm.cmd', 'run', 'icons:build'], env);

  console.log('[package-tauri-win] Running Tauri v2 release build...');
  runWinCommand(['npx.cmd', 'tauri', 'build'], env);

  const portableSrc = path.join(
    ROOT_DIR,
    'src-tauri',
    'target',
    'release',
    'github-contribution-filler.exe'
  );
  if (!fs.existsSync(portableSrc) || !fs.statSync(portableSrc).isFile()) {
    console.error(`[package-tauri-win] Missing compiled Tauri executable: ${portableSrc}`);
    process.exit(1);
  }

  const nsisDir = path.join(ROOT_DIR, 'src-tauri', 'target', 'release', 'bundle', 'nsis');
  const setupSrc = findNsisSetupExe(nsisDir);

  const setupDest = path.join(releaseDir, SETUP_EXE_NAME);
  const portableDest = path.join(releaseDir, PORTABLE_EXE_NAME);

  fs.copyFileSync(setupSrc, setupDest);
  fs.copyFileSync(portableSrc, portableDest);

  verifyTauriReleaseDir(releaseDir);
}

const isEntrypoint =
  typeof process.argv[1] === 'string' &&
  path.resolve(process.argv[1]) === path.resolve(__filename);

if (isEntrypoint) {
  main();
}
