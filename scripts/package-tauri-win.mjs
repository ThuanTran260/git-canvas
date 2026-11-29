import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, '..');

function readJson(...segments) {
  return JSON.parse(fs.readFileSync(path.join(ROOT_DIR, ...segments), 'utf8'));
}

// package.json is the single source of the version; productName names the Tauri bundle
const VERSION = readJson('package.json').version;
const PRODUCT_NAME = readJson('src-tauri', 'tauri.conf.json').productName;

export const MAX_EXE_BYTES = 25 * 1024 * 1024;
export const SETUP_EXE_NAME = `${PRODUCT_NAME} Setup ${VERSION}.exe`;
export const PORTABLE_EXE_NAME = `${PRODUCT_NAME} Portable ${VERSION}.exe`;
const EXPECTED_RELEASE_FILES = [PORTABLE_EXE_NAME, SETUP_EXE_NAME].sort();

const LOCKED_FILE_CODES = new Set(['EPERM', 'EBUSY', 'EACCES']);

const USAGE = `Usage: node scripts/package-tauri-win.mjs [--help]

Builds the Tauri v2 Windows release and writes the installer and portable exe to release/.
The previous release/ is replaced only after the new build has been verified.`;

/**
 * Returns a copy of baseEnv whose PATH can reach cargo. PATH is left untouched when cargo is
 * already on it, so an existing toolchain is never shadowed.
 */
export function buildChildEnv(baseEnv = process.env) {
  const env = { ...baseEnv };
  // Windows environment variable names are case-insensitive, a plain object copy is not
  const findKey = (name) => Object.keys(env).find((key) => key.toLowerCase() === name.toLowerCase());
  const pathKey = findKey('PATH') ?? 'PATH';
  const currentPath = env[pathKey] ?? '';
  const cargoName = process.platform === 'win32' ? 'cargo.exe' : 'cargo';
  const hasCargo = currentPath
    .split(path.delimiter)
    .map((segment) => segment.trim().replace(/^"|"$/g, ''))
    .some((segment) => segment && fs.existsSync(path.join(segment, cargoName)));

  if (hasCargo) {
    return env;
  }

  const cargoHome = env[findKey('CARGO_HOME')];
  const userProfile = env[findKey('USERPROFILE')];
  const cargoBin = cargoHome
    ? path.join(cargoHome, 'bin')
    : userProfile
      ? path.join(userProfile, '.cargo', 'bin')
      : null;

  if (cargoBin) {
    env[pathKey] = currentPath ? `${cargoBin}${path.delimiter}${currentPath}` : cargoBin;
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

  // Throw instead of exiting so swapReleaseDir can clean up its staging directory
  if (result.error) {
    throw new Error(
      `[package-tauri-win] Failed to execute "${commandArgs.join(' ')}": ${result.error.message}`
    );
  }

  if (result.status !== 0) {
    throw new Error(
      `[package-tauri-win] Command "${commandArgs.join(' ')}" exited with status ${result.status ?? 1}.`
    );
  }
}

function assertSafeOutputDir(dir, expectedName) {
  const resolved = path.resolve(dir);
  if (resolved !== path.resolve(ROOT_DIR, expectedName)) {
    throw new Error(`[package-tauri-win] Refusing to modify unexpected release directory: ${resolved}`);
  }
}

/** Returns the installer Tauri produced for exactly this version; stale ones are never picked. */
export function findNsisSetupExe(nsisDir, productName, version) {
  const expectedName = `${productName}_${version}_x64-setup.exe`;
  const setupPath = path.join(nsisDir, expectedName);

  if (!fs.existsSync(setupPath) || !fs.statSync(setupPath).isFile()) {
    throw new Error(`[package-tauri-win] Missing NSIS installer "${expectedName}" in ${nsisDir}`);
  }

  return setupPath;
}

/** Turns a Windows file-lock failure into an actionable message; other errors pass through. */
function explainLockedFile(error, action, targetDir, hint = '') {
  if (!LOCKED_FILE_CODES.has(error.code)) {
    return error;
  }
  return new Error(
    `[package-tauri-win] Không thể ${action} ${targetDir} (${error.code}): ` +
      `${error.path ?? targetDir} có file đang chạy hoặc bị khoá. ` +
      `Hãy đóng ứng dụng rồi chạy lại.${hint}`,
    { cause: error }
  );
}

/**
 * Runs build(stagingDir) and replaces releaseDir with the staging directory only when it succeeds.
 * The old release is renamed aside first, so a locked file can never leave it half deleted.
 */
export function swapReleaseDir(releaseDir, stagingDir, build) {
  const retiredDir = `${releaseDir}.old`;

  try {
    fs.rmSync(stagingDir, { recursive: true, force: true });
  } catch (error) {
    throw explainLockedFile(error, 'xoá', stagingDir);
  }
  fs.mkdirSync(stagingDir, { recursive: true });

  try {
    build(stagingDir);
  } catch (error) {
    fs.rmSync(stagingDir, { recursive: true, force: true });
    throw error;
  }

  try {
    fs.rmSync(retiredDir, { recursive: true, force: true });
    const hadRelease = fs.existsSync(releaseDir);
    if (hadRelease) {
      fs.renameSync(releaseDir, retiredDir);
    }
    try {
      fs.renameSync(stagingDir, releaseDir);
    } catch (error) {
      if (hadRelease) {
        fs.renameSync(retiredDir, releaseDir);
      }
      throw error;
    }
  } catch (error) {
    throw explainLockedFile(error, 'thay thế', releaseDir, ` Bản build mới vẫn nằm trong ${stagingDir}`);
  }

  try {
    fs.rmSync(retiredDir, { recursive: true, force: true });
  } catch (error) {
    // The new release is already in place; leftovers are removed on the next run
    console.warn(`[package-tauri-win] Could not remove ${retiredDir}: ${error.message}`);
  }
}

export function formatChecksums(filePaths) {
  return filePaths.map((filePath) => {
    const digest = createHash('sha256').update(fs.readFileSync(filePath)).digest('hex');
    return `${digest}  ${path.basename(filePath)}`;
  });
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

  const summary = `[package-tauri-win] Setup: ${formatMb(setupStat.size)} MB (${setupStat.size} bytes), Portable: ${formatMb(portableStat.size)} MB (${portableStat.size} bytes) — artifact names/sizes verified`;
  console.log(summary);

  return {
    setupBytes: setupStat.size,
    portableBytes: portableStat.size,
    setupPath,
    portablePath,
  };
}

function buildRelease(stagingDir) {
  console.log('[package-tauri-win] Running Tauri v2 release build...');
  runWinCommand(['npx.cmd', 'tauri', 'build'], buildChildEnv());

  const targetDir = path.join(ROOT_DIR, 'src-tauri', 'target', 'release');
  const portableSrc = path.join(targetDir, 'github-contribution-filler.exe');
  if (!fs.existsSync(portableSrc) || !fs.statSync(portableSrc).isFile()) {
    throw new Error(`[package-tauri-win] Missing compiled Tauri executable: ${portableSrc}`);
  }
  const setupSrc = findNsisSetupExe(path.join(targetDir, 'bundle', 'nsis'), PRODUCT_NAME, VERSION);

  fs.copyFileSync(setupSrc, path.join(stagingDir, SETUP_EXE_NAME));
  fs.copyFileSync(portableSrc, path.join(stagingDir, PORTABLE_EXE_NAME));

  verifyTauriReleaseDir(stagingDir, { exitOnFailure: false });
}

function main(args) {
  if (args.includes('--help') || args.includes('-h')) {
    console.log(USAGE);
    return;
  }

  const releaseDir = path.resolve(ROOT_DIR, 'release');
  const stagingDir = path.resolve(ROOT_DIR, 'release.tmp');
  assertSafeOutputDir(releaseDir, 'release');
  assertSafeOutputDir(stagingDir, 'release.tmp');

  swapReleaseDir(releaseDir, stagingDir, buildRelease);

  console.log('[package-tauri-win] SHA-256:');
  const artifacts = EXPECTED_RELEASE_FILES.map((name) => path.join(releaseDir, name));
  for (const line of formatChecksums(artifacts)) {
    console.log(`  ${line}`);
  }
}

/** Compares real paths so an invocation through a junction or symlink still runs main(). */
export function isMainModule(argvPath, modulePath) {
  if (typeof argvPath !== 'string') {
    return false;
  }
  try {
    return fs.realpathSync(path.resolve(argvPath)) === fs.realpathSync(modulePath);
  } catch {
    return false;
  }
}

if (isMainModule(process.argv[1], __filename)) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
