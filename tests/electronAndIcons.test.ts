import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { describe, it } from 'node:test';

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

async function loadSecurityHelpers() {
  return import('../electron/securityHelpers.js');
}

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
  it('verifies generated SVG, PNG (192/512), and multi-frame Vista+ ICO icon artifacts', () => {
    const svgPath = path.join(ROOT_DIR, 'public', 'favicon.svg');
    const png192Path = path.join(ROOT_DIR, 'public', 'icon-192.png');
    const png512Path = path.join(ROOT_DIR, 'public', 'icon-512.png');
    const icoPath = path.join(ROOT_DIR, 'build', 'icon.ico');

    assert.ok(fs.existsSync(svgPath), 'public/favicon.svg should exist');
    assert.ok(fs.readFileSync(svgPath, 'utf8').includes('<svg'), 'favicon.svg should contain <svg');

    assertPngDimensions(png192Path, 192);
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

describe('Task 2 — Packaged-Safe Storage & App-Root Guard', () => {
  it('configureAppRoot blocks install/exec directories and resetAppRoot restores defaults', () => {
    const originalRoot = getAppRootDir();
    // Place fake install/exec dirs under Documents (not AppData/tmpdir) so only appRoot rules block them
    const fakeInstallDir = path.join(os.homedir(), 'Documents', `FakeElectronInstall-${process.pid}`);
    const fakeExecDir = path.join(os.homedir(), 'Documents', `FakeElectronExec-${process.pid}`);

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

describe('Task 3 — Electron Navigation, External URL & IPC Dialog Guards', () => {
  it('isAllowedAppNavigation strictly allows 127.0.0.1 on the bound port', async () => {
    const { isAllowedAppNavigation } = await loadSecurityHelpers();
    assert.equal(isAllowedAppNavigation('http://127.0.0.1:54321/', 54321), true);
    assert.equal(isAllowedAppNavigation('http://127.0.0.1:54321/index.html', 54321), true);

    assert.equal(isAllowedAppNavigation('http://localhost:54321/', 54321), false);
    assert.equal(isAllowedAppNavigation('http://127.0.0.1:3001/', 54321), false);
    assert.equal(isAllowedAppNavigation('https://github.com/', 54321), false);
    assert.equal(isAllowedAppNavigation('file:///C:/index.html', 54321), false);
  });

  it('isAllowedExternalUrl strictly allows HTTPS GitHub documentation/repo URLs', async () => {
    const { isAllowedExternalUrl } = await loadSecurityHelpers();
    assert.equal(isAllowedExternalUrl('https://github.com/octocat/Hello-World'), true);
    assert.equal(isAllowedExternalUrl('https://docs.github.com/en/get-started'), true);

    assert.equal(isAllowedExternalUrl('http://github.com/octocat'), false);
    assert.equal(isAllowedExternalUrl('https://evil.example.com'), false);
    assert.equal(isAllowedExternalUrl('javascript:alert(1)'), false);
    assert.equal(isAllowedExternalUrl('file:///C:/Windows/System32'), false);
  });

  it('validatePickedRepoFolder checks IPC sender frame and validates chosen folder safely', async () => {
    const { validatePickedRepoFolder } = await loadSecurityHelpers();
    const safeRepo = path.join(os.homedir(), 'Documents', `ElectronPickedRepo-${process.pid}`);

    assert.throws(
      () => validatePickedRepoFolder('https://evil.com', 54321, safeRepo),
      /Untrusted IPC sender frame/
    );

    const blockedResult = validatePickedRepoFolder('http://127.0.0.1:54321/', 54321, 'C:\\Windows\\System32');
    assert.equal(blockedResult.path, null);
    assert.ok(typeof blockedResult.error === 'string' && blockedResult.error.length > 0);

    const allowedResult = validatePickedRepoFolder('http://127.0.0.1:54321/', 54321, safeRepo);
    assert.ok(allowedResult.path !== null);
    assert.equal(allowedResult.path.toLowerCase(), path.resolve(safeRepo).toLowerCase());
    assert.equal(allowedResult.error, undefined);
  });
});

describe('Task 4 — Supply-Chain & Packaging Config Guard', () => {
  it('electron-builder.yml exists and enforces exclusions, asarUnpack, and non-admin per-user NSIS settings', () => {
    const ymlPath = path.join(ROOT_DIR, 'electron-builder.yml');
    assert.ok(fs.existsSync(ymlPath), 'electron-builder.yml should exist');

    const content = fs.readFileSync(ymlPath, 'utf8');
    assert.match(content, /!\.tool-config\.json/);
    assert.match(content, /!\.tool-history\.json/);
    assert.match(content, /!contribution-repo/);
    assert.match(content, /!tests/);
    assert.match(content, /asarUnpack:/);
    assert.match(content, /requestedExecutionLevel:\s*asInvoker/);
    assert.match(content, /perMachine:\s*false/);
  });
});
