import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { describe, it } from 'node:test';

import {
  MAX_EXE_BYTES,
  PORTABLE_EXE_NAME,
  SETUP_EXE_NAME,
  buildChildEnv,
  findNsisSetupExe,
  formatChecksums,
  isMainModule,
  swapReleaseDir,
  verifyTauriReleaseDir,
} from '../scripts/package-tauri-win.mjs';
import { createApp } from '../server/index.js';
import {
  configureAppRoot,
  getAppRootDir,
  resetAppRoot,
  validateSafeRepoPath,
} from '../server/services/pathGuard.js';
import {
  configureStoragePaths,
  getStoragePaths,
  readConfig,
  resetStoragePaths,
  writeConfig,
} from '../server/services/storageService.js';
import { formatHiDpiAvatarUrl } from '../src/utils/avatar.js';

const ROOT_DIR = process.cwd();

interface HttpResponse {
  status: number;
  headers: http.IncomingHttpHeaders;
  body: Buffer;
}

function sendHttpRequest(options: {
  port: number;
  method: string;
  path: string;
  headers?: Record<string, string>;
}): Promise<HttpResponse> {
  return new Promise((resolve, reject) => {
    const req = http.request(
      {
        hostname: '127.0.0.1',
        port: options.port,
        method: options.method,
        path: options.path,
        headers: options.headers,
      },
      (res) => {
        const chunks: Buffer[] = [];
        res.on('data', (chunk: Buffer) => chunks.push(chunk));
        res.on('end', () => {
          resolve({
            status: res.statusCode ?? 0,
            headers: res.headers,
            body: Buffer.concat(chunks),
          });
        });
      }
    );
    req.on('error', reject);
    req.end();
  });
}

async function withServer(
  appResult: ReturnType<typeof createApp>,
  fn: (port: number) => Promise<void>
): Promise<void> {
  const server = http.createServer(appResult.app);
  await new Promise<void>((resolve) => {
    server.listen(0, '127.0.0.1', () => resolve());
  });
  const address = server.address();
  assert.ok(address && typeof address === 'object');
  appResult.registerPort(address.port);

  try {
    await fn(address.port);
  } finally {
    await new Promise<void>((resolve, reject) => {
      server.close((err) => (err ? reject(err) : resolve()));
    });
  }
}

function assertPngDimensions(filePath: string, expectedSize: number): void {
  assert.ok(fs.existsSync(filePath), `Expected PNG file to exist: ${filePath}`);
  const buf = fs.readFileSync(filePath);
  assert.ok(buf.length >= 24, `PNG file too small: ${filePath}`);

  const pngMagic = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  assert.ok(buf.subarray(0, 8).equals(pngMagic), `Invalid PNG magic bytes in ${filePath}`);
  assert.equal(buf.subarray(12, 16).toString('ascii'), 'IHDR');
  assert.equal(buf.readUInt32BE(16), expectedSize);
  assert.equal(buf.readUInt32BE(20), expectedSize);
}

describe('Task 1 — Crisp App Icons, Static Asset Allowlist & HiDPI Avatar', () => {
  it('verifies generated SVG, PNG (192/256/512), and multi-frame Vista+ ICO icon artifacts', () => {
    const svgPath = path.join(ROOT_DIR, 'public', 'favicon.svg');
    const png192Path = path.join(ROOT_DIR, 'public', 'icon-192.png');
    const png512Path = path.join(ROOT_DIR, 'public', 'icon-512.png');
    const png256Path = path.join(ROOT_DIR, 'build', 'icon.png');
    const icoPath = path.join(ROOT_DIR, 'build', 'icon.ico');

    assert.ok(fs.existsSync(svgPath), 'public/favicon.svg should exist');
    assert.ok(fs.readFileSync(svgPath, 'utf8').includes('<svg'), 'favicon.svg should contain <svg');

    assertPngDimensions(png192Path, 192);
    assertPngDimensions(png256Path, 256);
    assertPngDimensions(png512Path, 512);

    assert.ok(fs.existsSync(icoPath), 'build/icon.ico should exist');
    const ico = fs.readFileSync(icoPath);
    assert.ok(ico.length >= 6 + 7 * 16, 'ICO file too small for 7-frame directory');

    const reserved = ico.readUInt16LE(0);
    const type = ico.readUInt16LE(2);
    const count = ico.readUInt16LE(4);
    assert.equal(reserved, 0);
    assert.equal(type, 1);
    assert.equal(count, 7);

    const expectedWidths = [16, 24, 32, 48, 64, 128, 0];
    const actualWidths: number[] = [];
    const pngMagic = Buffer.from([0x89, 0x50, 0x4e, 0x47]);

    for (let i = 0; i < count; i++) {
      const entryOffset = 6 + i * 16;
      const width = ico[entryOffset];
      const height = ico[entryOffset + 1];
      const bytesInRes = ico.readUInt32LE(entryOffset + 8);
      const imageOffset = ico.readUInt32LE(entryOffset + 12);

      actualWidths.push(width);
      assert.equal(height, width, `Frame ${i} height should match width`);
      assert.ok(bytesInRes > 0, `Frame ${i} payload length should be > 0`);
      assert.ok(imageOffset + bytesInRes <= ico.length, `Frame ${i} payload out of bounds`);

      if (width === 0) {
        assert.ok(
          ico.subarray(imageOffset, imageOffset + 4).equals(pngMagic),
          '256px ICO frame should start with PNG magic bytes'
        );
      } else {
        const biSize = ico.readUInt32LE(imageOffset);
        const biWidth = ico.readInt32LE(imageOffset + 4);
        const biHeight = ico.readInt32LE(imageOffset + 8);
        const biBitCount = ico.readUInt16LE(imageOffset + 14);
        assert.equal(biSize, 40, `Frame ${width}px BITMAPINFOHEADER size should be 40`);
        assert.equal(biWidth, width, `Frame ${width}px BITMAPINFOHEADER width mismatch`);
        assert.equal(biHeight, width * 2, `Frame ${width}px BITMAPINFOHEADER height should be 2*width`);
        assert.equal(biBitCount, 32, `Frame ${width}px BITMAPINFOHEADER bpp should be 32`);
      }
    }

    assert.deepEqual(actualWidths, expectedWidths);
  });

  it('serves allowlisted static assets and injects x-app-session + manifest-src CSP on GET /', async () => {
    const tempDist = fs.mkdtempSync(path.join(os.tmpdir(), 'tool-static-dist-'));
    try {
      fs.writeFileSync(
        path.join(tempDist, 'index.html'),
        '<!doctype html><html><head><title>App</title></head><body><div id="root"></div></body></html>',
        'utf8'
      );
      fs.writeFileSync(path.join(tempDist, 'favicon.svg'), '<svg xmlns="http://www.w3.org/2000/svg"></svg>', 'utf8');
      fs.writeFileSync(path.join(tempDist, 'icon-192.png'), Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]));
      fs.writeFileSync(path.join(tempDist, 'manifest.webmanifest'), '{"name":"Test"}', 'utf8');

      const appResult = createApp({ staticDistDir: tempDist });
      await withServer(appResult, async (port) => {
        const svgRes = await sendHttpRequest({ port, method: 'GET', path: '/favicon.svg' });
        assert.equal(svgRes.status, 200);
        assert.match(String(svgRes.headers['content-type']), /image\/svg\+xml/);

        const pngRes = await sendHttpRequest({ port, method: 'GET', path: '/icon-192.png' });
        assert.equal(pngRes.status, 200);
        assert.match(String(pngRes.headers['content-type']), /image\/png/);

        const manifestRes = await sendHttpRequest({ port, method: 'GET', path: '/manifest.webmanifest' });
        assert.equal(manifestRes.status, 200);
        assert.match(String(manifestRes.headers['content-type']), /application\/manifest\+json/);

        const rootRes = await sendHttpRequest({ port, method: 'GET', path: '/' });
        assert.equal(rootRes.status, 200);
        const html = rootRes.body.toString('utf8');
        assert.ok(
          html.includes(`<meta name="x-app-session" content="${appResult.sessionToken}"`),
          'GET / should inject x-app-session meta tag'
        );
        assert.match(
          String(rootRes.headers['content-security-policy']),
          /manifest-src\s+'self'/
        );
      });
    } finally {
      fs.rmSync(tempDist, { recursive: true, force: true });
    }
  });

  it('formats HiDPI avatar URLs while handling query params, empty strings, and malformed URLs', () => {
    assert.equal(
      formatHiDpiAvatarUrl('https://avatars.githubusercontent.com/u/12345?v=4'),
      'https://avatars.githubusercontent.com/u/12345?v=4&s=64'
    );
    assert.equal(
      formatHiDpiAvatarUrl('https://avatars.githubusercontent.com/u/12345', 128),
      'https://avatars.githubusercontent.com/u/12345?s=128'
    );
    assert.equal(formatHiDpiAvatarUrl(''), '');
    assert.equal(formatHiDpiAvatarUrl(null), '');
    assert.equal(formatHiDpiAvatarUrl(undefined), '');
    assert.equal(formatHiDpiAvatarUrl('not-a-valid-url'), 'not-a-valid-url');
  });
});

describe('Task 2 — Packaged-Safe Express Storage & App-Root Guard', () => {
  it('configureAppRoot blocks install/exec directories and resetAppRoot restores defaults', () => {
    const originalRoot = getAppRootDir();
    // Place fake install/exec dirs under Documents (not AppData/tmpdir) so only appRoot rules block them
    const fakeInstallDir = path.join(os.homedir(), 'Documents', `FakeDesktopInstall-${process.pid}`);
    const fakeExecDir = path.join(os.homedir(), 'Documents', `FakeDesktopExec-${process.pid}`);

    try {
      configureAppRoot(fakeInstallDir, [fakeExecDir]);
      assert.equal(getAppRootDir(), path.resolve(fakeInstallDir));

      assert.throws(
        () => validateSafeRepoPath(fakeInstallDir),
        /không an toàn|bị chặn|không hợp lệ/
      );
      assert.throws(
        () => validateSafeRepoPath(fakeExecDir),
        /không an toàn|bị chặn|không hợp lệ/
      );
      assert.throws(
        () => validateSafeRepoPath(path.join(fakeExecDir, 'resources')),
        /không an toàn|bị chặn|không hợp lệ/
      );
    } finally {
      resetAppRoot();
    }

    assert.equal(getAppRootDir(), originalRoot);
    assert.equal(
      validateSafeRepoPath(fakeInstallDir).toLowerCase(),
      path.resolve(fakeInstallDir).toLowerCase()
    );
  });

  it('configureStoragePaths isolates config/history/defaultRepoPath from cwd and resetStoragePaths restores', async () => {
    const tempUserData = fs.mkdtempSync(path.join(os.tmpdir(), 'tool-userdata-'));
    const nestedDir = path.join(tempUserData, 'nested', 'userData');
    const configFile = path.join(nestedDir, '.tool-config.json');
    const historyFile = path.join(nestedDir, '.tool-history.json');
    const customDefaultRepo = path.join(os.homedir(), 'Documents', `ContributionFiller-TestRepo-${process.pid}`);
    const cwdConfigPath = path.join(process.cwd(), '.tool-config.json');
    const cwdConfigExistedBefore = fs.existsSync(cwdConfigPath);

    try {
      configureStoragePaths({
        configFile,
        historyFile,
        defaultRepoPath: customDefaultRepo,
      });

      const initialConfig = await readConfig();
      assert.equal(initialConfig.repoPath.toLowerCase(), path.resolve(customDefaultRepo).toLowerCase());

      const written = await writeConfig({ githubUsername: 'octocat' });
      assert.equal(written.githubUsername, 'octocat');
      assert.equal(written.repoPath.toLowerCase(), path.resolve(customDefaultRepo).toLowerCase());
      assert.ok(fs.existsSync(configFile), 'writeConfig should create nested userData config file');
      assert.equal(
        fs.existsSync(cwdConfigPath),
        cwdConfigExistedBefore,
        'writeConfig should not create .tool-config.json in process.cwd()'
      );
    } finally {
      resetStoragePaths();
      fs.rmSync(tempUserData, { recursive: true, force: true });
    }

    const restoredPaths = getStoragePaths();
    assert.notEqual(restoredPaths.configFile, path.resolve(configFile));
  });
});

describe('Task E — Versioned packaging, safe release swap & script entrypoint', () => {
  const withTempDir = (fn: (dir: string) => void): void => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'tool-pack-'));
    try {
      fn(dir);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  };
  const setupName = (version: string) => `GitHub Contribution Filler_${version}_x64-setup.exe`;

  it('picks installer matching tauri.conf version', () => {
    withTempDir((dir) => {
      fs.writeFileSync(path.join(dir, setupName('1.0.0')), 'old');
      fs.writeFileSync(path.join(dir, setupName('1.0.1')), 'new');
      // The stale installer is newer on disk: selection must not depend on mtime
      const future = new Date(Date.now() + 60_000);
      fs.utimesSync(path.join(dir, setupName('1.0.0')), future, future);

      const picked = findNsisSetupExe(dir, 'GitHub Contribution Filler', '1.0.1');
      assert.equal(picked, path.join(dir, setupName('1.0.1')));
    });
  });

  it('fails when no installer matches version', () => {
    withTempDir((dir) => {
      fs.writeFileSync(path.join(dir, setupName('1.0.0')), 'old');
      assert.throws(
        () => findNsisSetupExe(dir, 'GitHub Contribution Filler', '1.0.1'),
        /GitHub Contribution Filler_1\.0\.1_x64-setup\.exe/
      );
    });
  });

  it('names release artifacts after the package.json version', () => {
    const { version } = JSON.parse(fs.readFileSync(path.join(ROOT_DIR, 'package.json'), 'utf8'));
    assert.equal(SETUP_EXE_NAME, `GitHub Contribution Filler Setup ${version}.exe`);
    assert.equal(PORTABLE_EXE_NAME, `GitHub Contribution Filler Portable ${version}.exe`);
  });

  it('release dir kept when build fails', () => {
    withTempDir((dir) => {
      const releaseDir = path.join(dir, 'release');
      const stagingDir = path.join(dir, 'release.tmp');
      fs.mkdirSync(releaseDir);
      fs.writeFileSync(path.join(releaseDir, 'good.exe'), 'last good build');

      assert.throws(
        () =>
          swapReleaseDir(releaseDir, stagingDir, (staging: string) => {
            fs.writeFileSync(path.join(staging, 'partial.exe'), 'half');
            throw new Error('cargo build failed');
          }),
        /cargo build failed/
      );

      assert.deepEqual(fs.readdirSync(releaseDir), ['good.exe']);
      assert.equal(fs.readFileSync(path.join(releaseDir, 'good.exe'), 'utf8'), 'last good build');
      assert.equal(fs.existsSync(stagingDir), false, 'staging dir must be cleaned up');
    });
  });

  it('replaces release dir and discards stale staging only after a successful build', () => {
    withTempDir((dir) => {
      const releaseDir = path.join(dir, 'release');
      const stagingDir = path.join(dir, 'release.tmp');
      fs.mkdirSync(releaseDir);
      fs.writeFileSync(path.join(releaseDir, 'old.exe'), 'old');
      fs.mkdirSync(stagingDir);
      fs.writeFileSync(path.join(stagingDir, 'leftover.exe'), 'from a killed run');

      swapReleaseDir(releaseDir, stagingDir, (staging: string) => {
        assert.deepEqual(fs.readdirSync(releaseDir), ['old.exe'], 'release untouched during build');
        fs.writeFileSync(path.join(staging, 'new.exe'), 'new');
      });

      assert.deepEqual(fs.readdirSync(releaseDir), ['new.exe']);
      assert.deepEqual(fs.readdirSync(dir), ['release']);
    });
  });

  for (const code of ['EPERM', 'EBUSY']) {
    it(`reports a locked release file (${code}) clearly and keeps both builds`, (t) => {
      withTempDir((dir) => {
        const releaseDir = path.join(dir, 'release');
        const stagingDir = path.join(dir, 'release.tmp');
        fs.mkdirSync(releaseDir);
        fs.writeFileSync(path.join(releaseDir, 'old.exe'), 'old');

        const realRename = fs.renameSync;
        t.mock.method(fs, 'renameSync', (from: fs.PathLike, to: fs.PathLike) => {
          if (String(from) === releaseDir) {
            throw Object.assign(new Error('operation not permitted'), { code });
          }
          realRename(from, to);
        });

        assert.throws(
          () =>
            swapReleaseDir(releaseDir, stagingDir, (staging: string) => {
              fs.writeFileSync(path.join(staging, 'new.exe'), 'new');
            }),
          new RegExp(`${code}.*đang chạy.*release\\.tmp`, 's')
        );

        assert.deepEqual(fs.readdirSync(releaseDir), ['old.exe']);
        assert.deepEqual(fs.readdirSync(stagingDir), ['new.exe'], 'new build must not be thrown away');
      });
    });
  }

  it('restores the previous release when moving the new build into place fails', (t) => {
    withTempDir((dir) => {
      const releaseDir = path.join(dir, 'release');
      const stagingDir = path.join(dir, 'release.tmp');
      fs.mkdirSync(releaseDir);
      fs.writeFileSync(path.join(releaseDir, 'old.exe'), 'old');

      const realRename = fs.renameSync;
      t.mock.method(fs, 'renameSync', (from: fs.PathLike, to: fs.PathLike) => {
        if (String(from) === stagingDir) {
          throw Object.assign(new Error('operation not permitted'), { code: 'EPERM' });
        }
        realRename(from, to);
      });

      assert.throws(
        () =>
          swapReleaseDir(releaseDir, stagingDir, (staging: string) => {
            fs.writeFileSync(path.join(staging, 'new.exe'), 'new');
          }),
        /EPERM/
      );

      assert.deepEqual(fs.readdirSync(releaseDir), ['old.exe']);
      assert.deepEqual(fs.readdirSync(dir).sort(), ['release', 'release.tmp']);
    });
  });

  it('names the locked leftover when an earlier release.old is still running', (t) => {
    withTempDir((dir) => {
      const releaseDir = path.join(dir, 'release');
      const stagingDir = path.join(dir, 'release.tmp');
      const retiredDir = path.join(dir, 'release.old');
      fs.mkdirSync(releaseDir);
      fs.writeFileSync(path.join(releaseDir, 'current.exe'), 'current');

      const realRm = fs.rmSync;
      t.mock.method(fs, 'rmSync', (target: fs.PathLike, options?: fs.RmOptions) => {
        if (String(target) === retiredDir) {
          throw Object.assign(new Error('operation not permitted'), { code: 'EPERM', path: retiredDir });
        }
        realRm(target, options);
      });

      assert.throws(
        () =>
          swapReleaseDir(releaseDir, stagingDir, (staging: string) => {
            fs.writeFileSync(path.join(staging, 'new.exe'), 'new');
          }),
        (error: Error) => error.message.includes(`${retiredDir} có file đang chạy`)
      );
      t.mock.restoreAll();

      assert.deepEqual(fs.readdirSync(releaseDir), ['current.exe']);
    });
  });

  it('explains a locked release.tmp instead of surfacing a raw EPERM, without building', (t) => {
    withTempDir((dir) => {
      const releaseDir = path.join(dir, 'release');
      const stagingDir = path.join(dir, 'release.tmp');

      const realRm = fs.rmSync;
      t.mock.method(fs, 'rmSync', (target: fs.PathLike, options?: fs.RmOptions) => {
        if (String(target) === stagingDir) {
          throw Object.assign(new Error('operation not permitted'), { code: 'EPERM', path: stagingDir });
        }
        realRm(target, options);
      });

      let built = false;
      assert.throws(
        () =>
          swapReleaseDir(releaseDir, stagingDir, () => {
            built = true;
          }),
        (error: Error) => error.message.includes(`${stagingDir} có file đang chạy`)
      );
      t.mock.restoreAll();

      assert.equal(built, false);
    });
  });

  it('leaves PATH untouched when cargo is already reachable', () => {
    withTempDir((dir) => {
      const existing = path.join(dir, 'existing');
      const cargoHome = path.join(dir, 'cargo-home');
      fs.mkdirSync(existing);
      fs.mkdirSync(path.join(cargoHome, 'bin'), { recursive: true });
      fs.writeFileSync(path.join(existing, 'cargo.exe'), '');

      const env = buildChildEnv({ Path: existing, CARGO_HOME: cargoHome });
      assert.equal(env.Path, existing);
    });
  });

  it('adds CARGO_HOME/bin, else USERPROFILE/.cargo/bin, only when cargo is missing', () => {
    withTempDir((dir) => {
      const empty = path.join(dir, 'empty');
      const cargoHome = path.join(dir, 'cargo-home');
      const profile = path.join(dir, 'profile');
      fs.mkdirSync(empty);

      const viaHome = buildChildEnv({ Path: empty, CARGO_HOME: cargoHome, USERPROFILE: profile });
      assert.equal(viaHome.Path, `${path.join(cargoHome, 'bin')}${path.delimiter}${empty}`);

      const viaProfile = buildChildEnv({ Path: empty, USERPROFILE: profile });
      assert.equal(viaProfile.Path, `${path.join(profile, '.cargo', 'bin')}${path.delimiter}${empty}`);

      const noHints = buildChildEnv({ Path: empty });
      assert.equal(noHints.Path, empty);
    });
  });

  it('prints the SHA-256 of each artifact', () => {
    withTempDir((dir) => {
      const first = path.join(dir, 'a.exe');
      const second = path.join(dir, 'b.exe');
      fs.writeFileSync(first, 'abc');
      fs.writeFileSync(second, '');

      assert.deepEqual(formatChecksums([first, second]), [
        'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  a.exe',
        'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  b.exe',
      ]);
    });
  });

  it('reports verified names/sizes instead of claiming a leak scan', (t) => {
    withTempDir((dir) => {
      fs.writeFileSync(path.join(dir, SETUP_EXE_NAME), 'x');
      fs.writeFileSync(path.join(dir, PORTABLE_EXE_NAME), 'y');
      const log = t.mock.method(console, 'log', () => {});

      verifyTauriReleaseDir(dir, { exitOnFailure: false });

      const printed = log.mock.calls.map((call) => String(call.arguments[0])).join('\n');
      log.mock.restore();
      assert.match(printed, /artifact names\/sizes verified/);
      assert.doesNotMatch(printed, /0 leaks/);
    });
  });

  it('detects the main module through a junction (realpath on both sides)', () => {
    withTempDir((dir) => {
      const realDir = path.join(dir, 'real');
      const linkDir = path.join(dir, 'link');
      fs.mkdirSync(realDir);
      fs.writeFileSync(path.join(realDir, 'tool.mjs'), '');
      fs.writeFileSync(path.join(realDir, 'other.mjs'), '');
      fs.symlinkSync(realDir, linkDir, 'junction');

      const modulePath = path.join(realDir, 'tool.mjs');
      assert.equal(isMainModule(path.join(linkDir, 'tool.mjs'), modulePath), true);
      assert.equal(isMainModule(path.join(realDir, 'other.mjs'), modulePath), false);
      assert.equal(isMainModule(path.join(dir, 'missing.mjs'), modulePath), false);
      assert.equal(isMainModule(undefined, modulePath), false);
    });
  });

  it('builds icons only once per Tauri build (beforeBuildCommand owns it)', () => {
    const pkg = JSON.parse(fs.readFileSync(path.join(ROOT_DIR, 'package.json'), 'utf8'));
    assert.equal(pkg.scripts['tauri:build'], 'tauri build');
    assert.match(pkg.scripts['build:client'], /icons:build/);
    const script = fs.readFileSync(path.join(ROOT_DIR, 'scripts', 'package-tauri-win.mjs'), 'utf8');
    assert.doesNotMatch(script, /icons:build/);
  });

  it('--help exits 0 without building or touching release/', () => {
    const scriptPath = path.join(ROOT_DIR, 'scripts', 'package-tauri-win.mjs');
    const result = spawnSync(process.execPath, [scriptPath, '--help'], {
      cwd: ROOT_DIR,
      encoding: 'utf8',
      timeout: 30_000,
    });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /Usage:/);
  });
});

describe('Task E — start-app.bat launcher', { skip: process.platform !== 'win32' }, () => {
  /** Runs a copy of start-app.bat in a throwaway project, echoing instead of launching. */
  function runLauncher(setup: (projectDir: string, localAppData: string) => void) {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'tool-bat-'));
    try {
      const projectDir = path.join(root, 'Dữ liệu dự án');
      const localAppData = path.join(root, 'local app data');
      fs.mkdirSync(projectDir);
      fs.mkdirSync(localAppData);
      const script = fs.readFileSync(path.join(ROOT_DIR, 'start-app.bat'), 'utf8');
      fs.writeFileSync(
        path.join(projectDir, 'start-app.bat'),
        script.replace(/^(\s*)start "" /gm, '$1echo LAUNCH ').replace(/\r?\n/g, '\r\n')
      );
      setup(projectDir, localAppData);

      return spawnSync(process.env.ComSpec || 'cmd.exe', ['/d', '/c', '.\\start-app.bat'], {
        cwd: projectDir,
        env: { ...process.env, LOCALAPPDATA: localAppData },
        encoding: 'utf8',
        input: '\r\n',
        timeout: 30_000,
      });
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  }

  const touch = (filePath: string) => {
    fs.mkdirSync(path.dirname(filePath), { recursive: true });
    fs.writeFileSync(filePath, '');
  };

  it('launches a portable exe from release/ whatever its version', () => {
    const result = runLauncher((projectDir) => {
      touch(path.join(projectDir, 'release', 'GitHub Contribution Filler Portable 9.8.7.exe'));
    });
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.match(result.stdout, /LAUNCH ".*Portable 9\.8\.7\.exe"/);
  });

  it('launches the NSIS install under %LOCALAPPDATA%\\GitHub Contribution Filler', () => {
    const result = runLauncher((_projectDir, localAppData) => {
      touch(path.join(localAppData, 'GitHub Contribution Filler', 'github-contribution-filler.exe'));
    });
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.match(
      result.stdout,
      /LAUNCH ".*local app data\\GitHub Contribution Filler\\github-contribution-filler\.exe"/
    );
  });

  it('asks for npm ci when there is no executable and no node_modules', () => {
    const result = runLauncher(() => {});
    assert.equal(result.status, 1, result.stdout + result.stderr);
    assert.match(result.stdout, /Chạy npm ci trước\./);
    assert.doesNotMatch(result.stdout, /LAUNCH|Starting|Launch failed|launch failed/);
  });
});

describe('Task 7 — Tauri v2 Security Config, Capabilities, Packaging Guard & Zero Electron Leftovers', () => {
  it('enforces src-tauri/tauri.conf.json anti-flash dark window, strict CSP, and currentUser NSIS settings', () => {
    const confPath = path.join(ROOT_DIR, 'src-tauri', 'tauri.conf.json');
    assert.ok(fs.existsSync(confPath), 'src-tauri/tauri.conf.json should exist');
    const conf = JSON.parse(fs.readFileSync(confPath, 'utf8'));

    assert.equal(conf.app?.withGlobalTauri, false);
    const mainWin = conf.app?.windows?.[0];
    assert.ok(mainWin, 'main window entry should exist');
    assert.equal(mainWin.create, false);
    assert.equal(mainWin.visible, false);
    assert.equal(mainWin.theme, 'Dark');
    assert.equal(mainWin.backgroundColor, '#0d1117');

    const csp = String(conf.app?.security?.csp ?? '');
    assert.match(csp, /script-src\s+'self'/);
    assert.match(csp, /object-src\s+'none'/);
    assert.match(csp, /frame-ancestors\s+'none'/);

    assert.equal(conf.bundle?.windows?.nsis?.installMode, 'currentUser');
    assert.equal(conf.bundle?.windows?.webviewInstallMode?.type, 'downloadBootstrapper');
    assert.ok(Array.isArray(conf.bundle?.icon));
    assert.ok(conf.bundle.icon.includes('../build/icon.ico'));
    assert.ok(conf.bundle.icon.includes('../build/icon.png'));
  });

  it('grants src-tauri/capabilities/default.json only the explicit app-command permissions (R-L9)', () => {
    const capPath = path.join(ROOT_DIR, 'src-tauri', 'capabilities', 'default.json');
    assert.ok(fs.existsSync(capPath), 'src-tauri/capabilities/default.json should exist');
    const cap = JSON.parse(fs.readFileSync(capPath, 'utf8'));
    const expected = [
      'allow-commits-preview',
      'allow-commits-execute',
      'allow-commits-undo',
      'allow-commits-history',
      'allow-github-account',
      'allow-github-repos',
      'allow-github-contributions',
      'allow-repo-get-config',
      'allow-repo-save-config',
      'allow-repo-status',
      'allow-repo-init',
      'allow-repo-author',
      'allow-repo-remote',
      'allow-repo-push',
      'allow-pick-repo-folder',
      'allow-show-main-window',
    ];
    assert.ok(Array.isArray(cap.permissions), 'permissions should be an array');
    assert.equal(cap.permissions.includes('core:default'), false, 'core:default must not be granted');
    assert.deepEqual([...cap.permissions].sort(), [...expected].sort());
  });

  it('verifyTauriReleaseDir accepts valid dual exes under 25 MB and rejects leaks or oversized files', () => {
    const tempRelease = fs.mkdtempSync(path.join(os.tmpdir(), 'tool-tauri-release-'));
    try {
      const setupFile = path.join(tempRelease, SETUP_EXE_NAME);
      const portableFile = path.join(tempRelease, PORTABLE_EXE_NAME);
      fs.writeFileSync(setupFile, Buffer.alloc(1024, 1));
      fs.writeFileSync(portableFile, Buffer.alloc(2048, 2));

      const verified = verifyTauriReleaseDir(tempRelease, { exitOnFailure: false });
      assert.equal(verified.setupBytes, 1024);
      assert.equal(verified.portableBytes, 2048);

      // Extra leaked file must fail
      const leakFile = path.join(tempRelease, '.tool-config.json');
      fs.writeFileSync(leakFile, '{}', 'utf8');
      assert.throws(
        () => verifyTauriReleaseDir(tempRelease, { exitOnFailure: false }),
        /Forbidden extra entries/
      );
      fs.rmSync(leakFile);

      // Oversized >= 25 MB exe must fail
      const bigHandle = fs.openSync(portableFile, 'w');
      try {
        fs.ftruncateSync(bigHandle, MAX_EXE_BYTES);
      } finally {
        fs.closeSync(bigHandle);
      }
      assert.throws(
        () => verifyTauriReleaseDir(tempRelease, { exitOnFailure: false }),
        /size out of bounds/
      );
    } finally {
      fs.rmSync(tempRelease, { recursive: true, force: true });
    }
  });

  it('confirms zero Electron leftovers in workspace files and package.json', () => {
    assert.equal(fs.existsSync(path.join(ROOT_DIR, 'electron')), false, 'electron/ must be removed');
    assert.equal(
      fs.existsSync(path.join(ROOT_DIR, 'electron-builder.yml')),
      false,
      'electron-builder.yml must be removed'
    );
    assert.equal(
      fs.existsSync(path.join(ROOT_DIR, 'scripts', 'build-electron.mjs')),
      false,
      'scripts/build-electron.mjs must be removed'
    );
    assert.equal(
      fs.existsSync(path.join(ROOT_DIR, 'scripts', 'package-win.mjs')),
      false,
      'scripts/package-win.mjs must be removed'
    );
    assert.equal(fs.existsSync(path.join(ROOT_DIR, 'dist-electron')), false, 'dist-electron/ must be removed');
    assert.equal(
      fs.existsSync(path.join(ROOT_DIR, 'tests', 'electronAndIcons.test.ts')),
      false,
      'tests/electronAndIcons.test.ts must be removed'
    );

    const pkg = JSON.parse(fs.readFileSync(path.join(ROOT_DIR, 'package.json'), 'utf8'));
    assert.equal(pkg.main, undefined, 'package.json must not define main');
    assert.equal(pkg.scripts?.['dist:win'], 'node scripts/package-tauri-win.mjs');
    assert.equal(pkg.scripts?.['build:electron'], undefined);
    assert.equal(pkg.scripts?.electron, undefined);
    assert.equal(pkg.scripts?.['dist:win:dir'], undefined);

    for (const removedPkg of ['electron', 'electron-builder', 'esbuild']) {
      assert.equal(pkg.dependencies?.[removedPkg], undefined, `${removedPkg} must not be in dependencies`);
      assert.equal(pkg.devDependencies?.[removedPkg], undefined, `${removedPkg} must not be in devDependencies`);
    }
  });
});
