import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { describe, it } from 'node:test';
import { promisify } from 'node:util';

import { createApp } from '../server/index.js';
import {
  extractGitHubRepoLabel,
  getRepoStatus,
  initDedicatedRepo,
  pushDedicatedRepo,
  setRemoteOrigin,
  updateLocalAuthor,
  validateSafeRemoteUrl,
} from '../server/services/gitService.js';

const execFileAsync = promisify(execFile);

async function runTestGit(args: string[], cwd: string): Promise<string> {
  const { stdout } = await execFileAsync('git', args, {
    cwd,
    windowsHide: true,
    encoding: 'utf8',
  });
  return stdout.trim();
}

interface HttpResponse {
  status: number;
  headers: http.IncomingHttpHeaders;
  body: string;
}

function sendHttpRequest(options: {
  port: number;
  method: string;
  path: string;
  headers?: Record<string, string>;
  body?: string;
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
            body: Buffer.concat(chunks).toString('utf8'),
          });
        });
      }
    );
    req.on('error', reject);
    if (options.body !== undefined) {
      req.write(options.body);
    }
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

describe('validateSafeRemoteUrl & extractGitHubRepoLabel', () => {
  it('accepts valid GitHub HTTPS and SSH remote URLs and extracts owner/repo labels', () => {
    assert.equal(
      validateSafeRemoteUrl('https://github.com/alice/contrib-log'),
      'https://github.com/alice/contrib-log'
    );
    assert.equal(
      validateSafeRemoteUrl('  https://github.com/alice-1/my_repo.v2.git  '),
      'https://github.com/alice-1/my_repo.v2.git'
    );
    assert.equal(
      validateSafeRemoteUrl('git@github.com:alice/contrib-log'),
      'git@github.com:alice/contrib-log'
    );
    assert.equal(
      validateSafeRemoteUrl('git@github.com:alice/contrib-log.git'),
      'git@github.com:alice/contrib-log.git'
    );

    assert.equal(extractGitHubRepoLabel('https://github.com/alice/contrib-log'), 'alice/contrib-log');
    assert.equal(
      extractGitHubRepoLabel('https://github.com/alice-1/my_repo.v2.git'),
      'alice-1/my_repo.v2'
    );
    assert.equal(extractGitHubRepoLabel('git@github.com:alice/contrib-log.git'), 'alice/contrib-log');
    assert.equal(extractGitHubRepoLabel('git@github.com:alice/contrib-log'), 'alice/contrib-log');
  });

  it('rejects empty, flag injection, embedded credentials, non-GitHub hosts, http/file protocols, and traversal', () => {
    const invalidUrls = [
      '',
      '   ',
      '--upload-pack=calc.exe',
      '-u',
      'http://github.com/alice/repo.git',
      'https://user:ghp_secret123456@github.com/alice/repo.git',
      'https://gitlab.com/alice/repo.git',
      'file:///C:/temp/repo',
      'https://github.com/alice/../repo.git',
      'https://github.com/alice/repo.git\n--evil',
      'https://github.com/alice/repo with spaces.git',
    ];

    for (const url of invalidUrls) {
      assert.throws(() => validateSafeRemoteUrl(url), /không hợp lệ|không an toàn|GitHub/i, `Expected rejection for ${url}`);
      assert.equal(extractGitHubRepoLabel(url), null, `Expected null label for ${url}`);
    }
    assert.equal(extractGitHubRepoLabel(null), null);
  });
});

describe('getRepoStatus (--porcelain=v2 --branch) & pushDedicatedRepo', () => {
  it('tracks aheadCount before push, clears aheadCount and sets hasUpstream after push, and rejects non-fast-forward without --force', async () => {
    const localDir = fs.mkdtempSync(path.join(process.cwd(), '_temp-push-test-'));
    const bareDir = fs.mkdtempSync(path.join(process.cwd(), '_temp-push-bare-'));
    const otherDir = fs.mkdtempSync(path.join(process.cwd(), '_temp-push-other-'));

    try {
      await runTestGit(['init', '--bare', '-b', 'main', bareDir], process.cwd());
      await initDedicatedRepo(localDir);
      await updateLocalAuthor(localDir, 'Test Author', 'test@example.com');
      await runTestGit(['remote', 'add', 'origin', bareDir], localDir);

      // Create 3 empty commits
      for (let i = 1; i <= 3; i += 1) {
        await runTestGit(['commit', '--allow-empty', '-m', `chore: empty ${i}`], localDir);
      }

      const beforePush = await getRepoStatus(localDir);
      assert.equal(beforePush.isGitRepo, true);
      assert.equal(beforePush.branch, 'main');
      assert.equal(beforePush.hasUpstream, false);
      assert.equal(beforePush.aheadCount, 3);
      assert.equal(beforePush.behindCount, 0);
      assert.equal(beforePush.totalCommitCount, 3);
      assert.equal(beforePush.trackedFileCount, 0);
      assert.equal(beforePush.isWorkingTreeClean, true);

      const pushResult = await pushDedicatedRepo(localDir, { allowLocalRemoteForTest: true });
      assert.equal(pushResult.pushedBranch, 'main');
      assert.equal(pushResult.pushedCommitCount, 3);
      assert.equal(pushResult.status.hasUpstream, true);
      assert.equal(pushResult.status.aheadCount, 0);
      assert.equal(pushResult.status.behindCount, 0);
      assert.equal(pushResult.status.isWorkingTreeClean, true);

      // Diverge remote via second clone, then create conflicting local commit
      await runTestGit(['clone', bareDir, otherDir], process.cwd());
      await runTestGit(['config', '--local', 'user.name', 'Other Author'], otherDir);
      await runTestGit(['config', '--local', 'user.email', 'other@example.com'], otherDir);
      await runTestGit(['commit', '--allow-empty', '-m', 'remote advance'], otherDir);
      await runTestGit(['push', 'origin', 'main'], otherDir);
      const remoteHeadBefore = await runTestGit(['rev-parse', 'refs/heads/main'], bareDir);

      await runTestGit(['commit', '--allow-empty', '-m', 'local diverge'], localDir);

      await assert.rejects(
        () => pushDedicatedRepo(localDir, { allowLocalRemoteForTest: true }),
        /non-fast-forward|--force/i
      );

      // Remote HEAD must remain untouched (no --force!)
      const remoteHeadAfter = await runTestGit(['rev-parse', 'refs/heads/main'], bareDir);
      assert.equal(remoteHeadAfter, remoteHeadBefore);
    } finally {
      fs.rmSync(localDir, { recursive: true, force: true });
      fs.rmSync(bareDir, { recursive: true, force: true });
      fs.rmSync(otherDir, { recursive: true, force: true });
    }
  });

  it('rejects push when repo has untracked files OR tracked files', async () => {
    const localDir = fs.mkdtempSync(path.join(process.cwd(), '_temp-push-test-'));
    const bareDir = fs.mkdtempSync(path.join(process.cwd(), '_temp-push-bare-'));

    try {
      await runTestGit(['init', '--bare', '-b', 'main', bareDir], process.cwd());
      await initDedicatedRepo(localDir);
      await updateLocalAuthor(localDir, 'Test Author', 'test@example.com');
      await runTestGit(['remote', 'add', 'origin', bareDir], localDir);
      await runTestGit(['commit', '--allow-empty', '-m', 'initial empty'], localDir);

      // Case 1: untracked file present
      const untrackedFile = path.join(localDir, 'README.md');
      fs.writeFileSync(untrackedFile, '# hello\n', 'utf8');

      const statusWithUntracked = await getRepoStatus(localDir);
      assert.equal(statusWithUntracked.trackedFileCount, 0);
      assert.equal(statusWithUntracked.isWorkingTreeClean, false);

      await assert.rejects(
        () => pushDedicatedRepo(localDir, { allowLocalRemoteForTest: true }),
        /trống|untracked|file/i
      );

      // Case 2: tracked file committed
      await runTestGit(['add', 'README.md'], localDir);
      await runTestGit(['commit', '-m', 'track file'], localDir);

      const statusWithTracked = await getRepoStatus(localDir);
      assert.equal(statusWithTracked.trackedFileCount, 1);

      await assert.rejects(
        () => pushDedicatedRepo(localDir, { allowLocalRemoteForTest: true }),
        /trống|tracked|file/i
      );
    } finally {
      fs.rmSync(localDir, { recursive: true, force: true });
      fs.rmSync(bareDir, { recursive: true, force: true });
    }
  });

  it('setRemoteOrigin validates safe GitHub URL and updates remote.origin.url', async () => {
    const localDir = fs.mkdtempSync(path.join(process.cwd(), '_temp-push-test-'));
    try {
      await initDedicatedRepo(localDir);
      const s1 = await setRemoteOrigin(localDir, 'https://github.com/alice/repo-one.git');
      assert.equal(s1.remoteUrl, 'https://github.com/alice/repo-one.git');
      assert.equal(s1.remoteRepoLabel, 'alice/repo-one');

      const s2 = await setRemoteOrigin(localDir, 'git@github.com:alice/repo-two.git');
      assert.equal(s2.remoteUrl, 'git@github.com:alice/repo-two.git');
      assert.equal(s2.remoteRepoLabel, 'alice/repo-two');

      await assert.rejects(() => setRemoteOrigin(localDir, 'http://github.com/alice/bad.git'));
    } finally {
      fs.rmSync(localDir, { recursive: true, force: true });
    }
  });
});

describe('HTTP /api/repo/remote & /api/repo/push', () => {
  it('enforces X-App-Session, validates remoteUrl, rejects dirty repos and local remotes on push', async () => {
    const localDir = fs.mkdtempSync(path.join(process.cwd(), '_temp-push-test-'));
    const bareDir = fs.mkdtempSync(path.join(process.cwd(), '_temp-push-bare-'));
    const sessionToken = 'test-session-push-token-1234';
    const appResult = createApp({ sessionToken });

    try {
      await runTestGit(['init', '--bare', '-b', 'main', bareDir], process.cwd());
      await initDedicatedRepo(localDir);
      await updateLocalAuthor(localDir, 'Test Author', 'test@example.com');
      await runTestGit(['commit', '--allow-empty', '-m', 'empty 1'], localDir);

      await withServer(appResult, async (port) => {
        // 1. Missing X-App-Session -> 403
        const unauthRemote = await sendHttpRequest({
          port,
          method: 'POST',
          path: '/api/repo/remote',
          headers: {
            Host: `127.0.0.1:${port}`,
            'Content-Type': 'application/json',
          },
          body: JSON.stringify({ repoPath: localDir, remoteUrl: 'https://github.com/alice/test.git' }),
        });
        assert.equal(unauthRemote.status, 403);

        const unauthPush = await sendHttpRequest({
          port,
          method: 'POST',
          path: '/api/repo/push',
          headers: {
            Host: `127.0.0.1:${port}`,
            'Content-Type': 'application/json',
          },
          body: JSON.stringify({ repoPath: localDir }),
        });
        assert.equal(unauthPush.status, 403);

        // 2. Invalid remoteUrl with embedded secret -> 400 and secret redacted
        const badRemote = await sendHttpRequest({
          port,
          method: 'POST',
          path: '/api/repo/remote',
          headers: {
            Host: `127.0.0.1:${port}`,
            'X-App-Session': sessionToken,
            'Content-Type': 'application/json',
          },
          body: JSON.stringify({
            repoPath: localDir,
            remoteUrl: 'https://user:ghp_secretToken9999@github.com/alice/test.git',
          }),
        });
        assert.equal(badRemote.status, 400);
        assert.ok(!badRemote.body.includes('ghp_secretToken9999'));

        // 3. Valid remoteUrl -> 200
        const okRemote = await sendHttpRequest({
          port,
          method: 'POST',
          path: '/api/repo/remote',
          headers: {
            Host: `127.0.0.1:${port}`,
            'X-App-Session': sessionToken,
            'Content-Type': 'application/json',
          },
          body: JSON.stringify({
            repoPath: localDir,
            remoteUrl: 'https://github.com/alice/contrib-log.git',
          }),
        });
        assert.equal(okRemote.status, 200);
        const okRemoteJson = JSON.parse(okRemote.body) as { status: { remoteRepoLabel: string | null } };
        assert.equal(okRemoteJson.status.remoteRepoLabel, 'alice/contrib-log');

        // 4. Push with file in repo -> 400
        fs.writeFileSync(path.join(localDir, 'dirty.txt'), 'nope', 'utf8');
        const dirtyPush = await sendHttpRequest({
          port,
          method: 'POST',
          path: '/api/repo/push',
          headers: {
            Host: `127.0.0.1:${port}`,
            'X-App-Session': sessionToken,
            'Content-Type': 'application/json',
          },
          body: JSON.stringify({ repoPath: localDir }),
        });
        assert.equal(dirtyPush.status, 400);

        // 5. Clean repo with local bare remote -> HTTP must NEVER allowLocalRemoteForTest -> 400
        fs.unlinkSync(path.join(localDir, 'dirty.txt'));
        await runTestGit(['remote', 'set-url', 'origin', bareDir], localDir);
        const localRemotePush = await sendHttpRequest({
          port,
          method: 'POST',
          path: '/api/repo/push',
          headers: {
            Host: `127.0.0.1:${port}`,
            'X-App-Session': sessionToken,
            'Content-Type': 'application/json',
          },
          body: JSON.stringify({ repoPath: localDir, allowLocalRemoteForTest: true }),
        });
        assert.equal(localRemotePush.status, 400);
      });
    } finally {
      fs.rmSync(localDir, { recursive: true, force: true });
      fs.rmSync(bareDir, { recursive: true, force: true });
    }
  });
});
