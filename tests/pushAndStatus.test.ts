import assert from 'node:assert/strict';
import { execFile, execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { after, describe, it } from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';

import { createApp } from '../server/index.js';
import { findGitInPath, resolveGitBinary } from '../server/services/gitBinary.js';
import {
  buildCommitPlan,
  executeCommitPlan,
  extractGitHubRepoLabel,
  getRepoStatus,
  initDedicatedRepo,
  pushDedicatedRepo,
  setRemoteOrigin,
  undoLastBatch,
  updateLocalAuthor,
  validateSafeRemoteUrl,
} from '../server/services/gitService.js';
import { repoMutex } from '../server/services/pathGuard.js';
import { configureStoragePaths, resetStoragePaths } from '../server/services/storageService.js';

const execFileAsync = promisify(execFile);

// Space and a Vietnamese character: every git spawn must cope with such paths.
const sandbox = fs.mkdtempSync(path.join(os.tmpdir(), 'gcf push ữ-'));
const fakeHome = path.join(sandbox, 'home');
const emptyGitConfig = path.join(sandbox, 'empty.gitconfig');
fs.mkdirSync(fakeHome);
fs.writeFileSync(emptyGitConfig, '', 'utf8');

// os.tmpdir() lives under the real %USERPROFILE%\AppData, which validateSafeRepoPath blocks.
process.env.USERPROFILE = fakeHome;
process.env.HOME = fakeHome;
process.env.GIT_CONFIG_GLOBAL = emptyGitConfig;
process.env.GIT_CONFIG_NOSYSTEM = '1';
// Safety net: a broken guard must never reach the network from a test.
process.env.GIT_ALLOW_PROTOCOL = 'file';
configureStoragePaths({
  historyFile: path.join(sandbox, 'history.json'),
  configFile: path.join(sandbox, 'config.json'),
});

after(() => {
  resetStoragePaths();
  fs.rmSync(sandbox, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
});

function tempDir(label: string): string {
  return fs.mkdtempSync(path.join(sandbox, `${label} ữ-`));
}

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
    const localDir = tempDir('repo test');
    const bareDir = tempDir('bare');
    const otherDir = tempDir('other');

    try {
      await runTestGit(['init', '--bare', '-b', 'main', bareDir], sandbox);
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
      await runTestGit(['clone', bareDir, otherDir], sandbox);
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
    const localDir = tempDir('repo test');
    const bareDir = tempDir('bare');

    try {
      await runTestGit(['init', '--bare', '-b', 'main', bareDir], sandbox);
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
    const localDir = tempDir('repo test');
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
    const localDir = tempDir('repo test');
    const bareDir = tempDir('bare');
    const sessionToken = 'test-session-push-token-1234';
    const appResult = createApp({ sessionToken });

    try {
      await runTestGit(['init', '--bare', '-b', 'main', bareDir], sandbox);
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

const queryFailed = (command: string) =>
  new RegExp(`Không thể kiểm tra trạng thái repository \\(git [^)]*${command}[^)]*thất bại\\)`);

function gitSync(cwd: string, args: string[], input?: string): string {
  return execFileSync('git', args, {
    cwd,
    input,
    encoding: 'utf8',
    windowsHide: true,
    maxBuffer: 64 * 1024 * 1024,
    // Keep git's stderr (e.g. fsmonitor warnings from the control run) out of the test output.
    stdio: 'pipe',
  }).trim();
}

/** Dedicated repo with one empty commit whose origin is a fresh local bare repo. */
async function repoWithBareOrigin(): Promise<{ repo: string; bare: string }> {
  const repo = tempDir('repo test');
  const bare = tempDir('bare');
  gitSync(sandbox, ['init', '--bare', '-b', 'main', bare]);
  await initDedicatedRepo(repo);
  await updateLocalAuthor(repo, 'Test Author', 'test@example.com');
  gitSync(repo, ['remote', 'add', 'origin', bare]);
  gitSync(repo, ['commit', '--allow-empty', '-m', 'empty 1']);
  return { repo, bare };
}

function bareHasMain(bare: string): boolean {
  return gitSync(bare, ['for-each-ref', 'refs/heads/main']) !== '';
}

const oneCommit = () =>
  buildCommitPlan({
    entries: [{ date: '2025-03-01', count: 1 }],
    startHour: 9,
    endHour: 17,
    messageTemplates: ['chore: {date}'],
  });

describe('push guard validates every push URL', () => {
  const GITHUB_URL = 'https://github.com/alice/contrib-log.git';

  it('push refused when pushurl is not github', async () => {
    const { repo, bare } = await repoWithBareOrigin();
    gitSync(repo, ['remote', 'set-url', 'origin', GITHUB_URL]);
    gitSync(repo, ['remote', 'set-url', '--push', 'origin', bare]);

    await assert.rejects(() => pushDedicatedRepo(repo), /Remote URL/);
    assert.equal(bareHasMain(bare), false);
  });

  it('push refused when only a later pushurl is not github', async () => {
    const { repo, bare } = await repoWithBareOrigin();
    gitSync(repo, ['remote', 'set-url', 'origin', GITHUB_URL]);
    gitSync(repo, ['config', '--add', 'remote.origin.pushurl', GITHUB_URL]);
    gitSync(repo, ['config', '--add', 'remote.origin.pushurl', bare]);

    await assert.rejects(() => pushDedicatedRepo(repo), /Remote URL/);
    assert.equal(bareHasMain(bare), false);
  });

  it('push refused when pushInsteadOf rewrites the GitHub URL elsewhere', async () => {
    const { repo, bare } = await repoWithBareOrigin();
    gitSync(repo, ['remote', 'set-url', 'origin', GITHUB_URL]);
    gitSync(repo, ['config', `url.${bare}.pushInsteadOf`, GITHUB_URL]);

    await assert.rejects(() => pushDedicatedRepo(repo), /Remote URL/);
    assert.equal(bareHasMain(bare), false);
  });
});

describe('status queries fail closed', () => {
  it('push refused when ls-files fails', async () => {
    const { repo, bare } = await repoWithBareOrigin();
    // A clean tree whose `ls-files` output exceeds the 16 MB buffer, so only that query fails.
    const blob = gitSync(repo, ['hash-object', '-w', '--stdin'], '');
    const longDir = `${'d'.repeat(200)}/`.repeat(18);
    const files = Array.from({ length: 5000 }, (_, i) => `${longDir}f${i}`);
    gitSync(
      repo,
      ['update-index', '--add', '--index-info'],
      files.map((file) => `100644 ${blob}\t${file}\n`).join('')
    );
    gitSync(repo, ['commit', '-q', '-m', 'large tree']);
    gitSync(repo, ['update-index', '--skip-worktree', '--stdin'], `${files.join('\n')}\n`);
    assert.equal(gitSync(repo, ['status', '--porcelain']), '');

    await assert.rejects(
      () => pushDedicatedRepo(repo, { allowLocalRemoteForTest: true }),
      queryFailed('ls-files')
    );
    assert.equal(bareHasMain(bare), false);
    await assert.rejects(
      () => executeCommitPlan({ repoPath: repo, commits: oneCommit() }),
      queryFailed('ls-files')
    );
  });

  it('push, execute and undo refused when the index is corrupt', async () => {
    const { repo, bare } = await repoWithBareOrigin();
    await executeCommitPlan({ repoPath: repo, commits: oneCommit() });
    fs.writeFileSync(path.join(repo, '.git', 'index'), 'not an index', 'utf8');

    await assert.rejects(
      () => pushDedicatedRepo(repo, { allowLocalRemoteForTest: true }),
      queryFailed('status')
    );
    assert.equal(bareHasMain(bare), false);
    await assert.rejects(
      () => executeCommitPlan({ repoPath: repo, commits: oneCommit() }),
      queryFailed('status')
    );
    await assert.rejects(() => undoLastBatch(repo), queryFailed('status'));
  });

  it('push refused when rev-list fails', async () => {
    const { repo, bare } = await repoWithBareOrigin();
    const parent = gitSync(repo, ['rev-parse', 'HEAD']);
    gitSync(repo, ['commit', '--allow-empty', '-m', 'empty 2']);
    fs.rmSync(path.join(repo, '.git', 'objects', parent.slice(0, 2), parent.slice(2)), {
      force: true,
    });

    await assert.rejects(
      () => pushDedicatedRepo(repo, { allowLocalRemoteForTest: true }),
      queryFailed('rev-list')
    );
    assert.equal(bareHasMain(bare), false);
  });
});

describe('git execution hardening', () => {
  it('resolves git only from absolute PATH entries and only as a real executable', () => {
    const exeName = process.platform === 'win32' ? 'git.exe' : 'git';
    const root = tempDir('path lookup');
    for (const [dir, file] of [
      ['relative', exeName],
      ['script-only', 'git.cmd'],
      ['real', exeName],
    ]) {
      fs.mkdirSync(path.join(root, dir));
      fs.writeFileSync(path.join(root, dir, file), 'x', { mode: 0o755 });
    }
    fs.writeFileSync(path.join(root, exeName), 'x', { mode: 0o755 });
    const previousCwd = process.cwd();
    process.chdir(root);
    try {
      const entries = ['', '.', 'relative', path.join(root, 'script-only')];
      assert.equal(findGitInPath(entries.join(path.delimiter)), null);
      assert.equal(
        findGitInPath([...entries, `"${path.join(root, 'real')}"`].join(path.delimiter)),
        path.join(root, 'real', exeName)
      );
      assert.equal(findGitInPath(undefined), null);
    } finally {
      process.chdir(previousCwd);
    }
    assert.ok(path.isAbsolute(resolveGitBinary()));
  });

  it(
    'never runs a git.exe planted inside the repository',
    { skip: process.platform !== 'win32' },
    async () => {
      const { repo } = await repoWithBareOrigin();
      fs.copyFileSync(
        path.join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'whoami.exe'),
        path.join(repo, 'git.exe')
      );
      // Some shells set this opt-out, which would hide the cwd-first executable lookup.
      const optOut = process.env.NoDefaultCurrentDirectoryInExePath;
      delete process.env.NoDefaultCurrentDirectoryInExePath;
      try {
        const status = await getRepoStatus(repo);
        assert.equal(status.isGitRepo, true);
        assert.equal(status.branch, 'main');
      } finally {
        if (optOut !== undefined) {
          process.env.NoDefaultCurrentDirectoryInExePath = optOut;
        }
      }
    }
  );

  it('does not run repository fsmonitor or hooks', async () => {
    const { repo } = await repoWithBareOrigin();
    const fsmonitorMarker = path.join(sandbox, 'fsmonitor-ran');
    const hookMarker = path.join(sandbox, 'hook-ran');
    for (const hook of ['pre-push', 'reference-transaction']) {
      fs.writeFileSync(
        path.join(repo, '.git', 'hooks', hook),
        '#!/bin/sh\ntouch ../hook-ran\n',
        { mode: 0o755 }
      );
    }
    gitSync(repo, ['config', 'core.fsmonitor', 'touch ../fsmonitor-ran #']);

    // Control: plain git does execute both, so the assertions below are meaningful.
    gitSync(repo, ['status']);
    gitSync(repo, ['update-ref', 'refs/tags/control', 'HEAD']);
    assert.ok(fs.existsSync(fsmonitorMarker));
    assert.ok(fs.existsSync(hookMarker));
    fs.rmSync(fsmonitorMarker);
    fs.rmSync(hookMarker);

    await getRepoStatus(repo);
    await executeCommitPlan({ repoPath: repo, commits: oneCommit() });
    await undoLastBatch(repo);
    await pushDedicatedRepo(repo, { allowLocalRemoteForTest: true });

    assert.equal(fs.existsSync(fsmonitorMarker), false);
    assert.equal(fs.existsSync(hookMarker), false);
  });

  it('pushes with terminal and SSH prompts disabled', async () => {
    const { repo, bare } = await repoWithBareOrigin();
    gitSync(repo, [
      'config',
      'remote.origin.receivepack',
      'printf "%s|%s" "$GIT_TERMINAL_PROMPT" "$GIT_SSH_COMMAND" > ../push-env; git receive-pack',
    ]);

    await pushDedicatedRepo(repo, { allowLocalRemoteForTest: true });
    assert.equal(
      fs.readFileSync(path.join(sandbox, 'push-env'), 'utf8'),
      '0|ssh -o BatchMode=yes'
    );
    assert.equal(bareHasMain(bare), true);
  });

  it('kills the whole process tree and explains a push timeout', async (t) => {
    const { repo } = await repoWithBareOrigin();
    gitSync(repo, [
      'config',
      'remote.origin.receivepack',
      'sleep 6; touch ../push-survivor; true',
    ]);
    const realSetTimeout = globalThis.setTimeout;
    // Shrink the 120 s push timeout; leave every other timer alone.
    t.mock.method(globalThis, 'setTimeout', ((fn: () => void, ms?: number) =>
      realSetTimeout(fn, ms === 120_000 ? 2_000 : ms)) as typeof setTimeout);

    await assert.rejects(() => pushDedicatedRepo(repo, { allowLocalRemoteForTest: true }), {
      message:
        'Push quá thời gian chờ (120 giây). Kiểm tra mạng hoặc đăng nhập Git Credential Manager rồi thử lại.',
    });
    await delay(7_000);
    assert.equal(fs.existsSync(path.join(sandbox, 'push-survivor')), false);
  });
});

describe('remote changes and repository mutex', () => {
  it('set-url to another repository drops stale tracking so every commit counts as unpushed', async () => {
    const { repo } = await repoWithBareOrigin();
    gitSync(repo, ['commit', '--allow-empty', '-m', 'empty 2']);
    await pushDedicatedRepo(repo, { allowLocalRemoteForTest: true });

    const status = await setRemoteOrigin(repo, 'https://github.com/alice/new-repo.git');
    assert.equal(gitSync(repo, ['for-each-ref', 'refs/remotes/origin/main']), '');
    assert.equal(status.hasUpstream, false);
    assert.equal(status.aheadCount, 2);
  });

  it('set-url to the same repository keeps tracking information', async () => {
    const { repo } = await repoWithBareOrigin();
    await pushDedicatedRepo(repo, { allowLocalRemoteForTest: true });
    gitSync(repo, ['remote', 'set-url', 'origin', 'https://github.com/alice/same.git']);

    const status = await setRemoteOrigin(repo, 'git@github.com:Alice/same.git');
    assert.notEqual(gitSync(repo, ['for-each-ref', 'refs/remotes/origin/main']), '');
    assert.equal(status.hasUpstream, true);
    assert.equal(status.aheadCount, 0);
  });

  it('init and author wait for the repository mutex', async () => {
    const { repo } = await repoWithBareOrigin();
    const fresh = tempDir('fresh');
    let release!: () => void;
    const held = repoMutex.runExclusive(
      () => new Promise<void>((resolve) => (release = resolve))
    );

    const init = initDedicatedRepo(fresh);
    const author = updateLocalAuthor(repo, 'Changed Author', 'changed@example.com');
    try {
      await delay(1_500);
      assert.equal(fs.existsSync(path.join(fresh, '.git')), false);
      assert.equal(gitSync(repo, ['config', 'user.name']), 'Test Author');
    } finally {
      release();
      await Promise.all([held, init, author]);
    }
    assert.equal(fs.existsSync(path.join(fresh, '.git')), true);
    assert.equal(gitSync(repo, ['config', 'user.name']), 'Changed Author');
  });
});
