import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import {
  buildContributionDateRange,
  buildContributionsFromGraphQLPayload,
  CONTRIBUTION_CALENDAR_GRAPHQL_QUERY,
  type ContributionsResponse,
  type GraphQLContributionPayload,
} from './githubService.js';
import { HttpError } from './httpError.js';
import { redactSecrets } from './pathGuard.js';

const execFileAsync = promisify(execFile);

export const ACCOUNT_TTL_MS = 15_000;
export const REPOS_TTL_MS = 30_000;

export type GhRunner = (args: string[]) => Promise<string>;

export interface GitHubAccountStatus {
  ghInstalled: boolean;
  authenticated: boolean;
  login: string | null;
  name: string | null;
  avatarUrl: string | null;
  htmlUrl: string | null;
  userId: number | null;
  noreplyEmail: string | null;
  verifiedEmails: string[];
  emailScopeMissing: boolean;
  error: string | null;
}

export interface GitHubRepoSummary {
  fullName: string;
  name: string;
  private: boolean;
  defaultBranch: string;
  htmlUrl: string;
  cloneUrl: string;
  updatedAt: string;
}

export interface EmailMatchEvaluation {
  status: 'matched' | 'noreply-matched' | 'mismatch' | 'unknown';
  matchedEmail: string | null;
  suggestedNoreply: string | null;
  hint: string;
}

interface CacheEntry<T> {
  value: T;
  expiresAt: number;
}

interface ReposCacheEntry extends CacheEntry<GitHubRepoSummary[]> {
  limit: number;
}

let accountCache: CacheEntry<GitHubAccountStatus> | null = null;
let reposCache: ReposCacheEntry | null = null;

/**
 * Clears in-memory TTL caches for GitHub CLI account status and repository list.
 */
export function clearGhCache(): void {
  accountCache = null;
  reposCache = null;
}

function extractErrorMessage(err: unknown): string {
  if (err && typeof err === 'object') {
    const record = err as { message?: unknown; stderr?: unknown };
    const message = typeof record.message === 'string' ? record.message : '';
    const stderr = typeof record.stderr === 'string' ? record.stderr.trim() : '';
    if (stderr && !message.includes(stderr)) {
      return message ? `${message}\n${stderr}` : stderr;
    }
    if (message) {
      return message;
    }
  }
  return String(err);
}

function isEnoentError(err: unknown): boolean {
  return Boolean(err && typeof err === 'object' && (err as { code?: unknown }).code === 'ENOENT');
}

function isEmailScopeError(message: string): boolean {
  // A bare 403/404 can also be a rate limit, so the message must name the missing scope
  return /HTTP 40[34]/i.test(message) && /scope|user:email/i.test(message);
}

function toGhUpstreamError(err: unknown): HttpError {
  const message = redactSecrets(extractErrorMessage(err));
  // execFile sets `killed` when it terminates the process on timeout
  if ((err as { killed?: unknown } | null)?.killed === true) {
    return new HttpError(504, `GitHub CLI phản hồi quá thời gian chờ.\n${message}`);
  }
  return new HttpError(/Could not resolve to a User/i.test(message) ? 404 : 502, message);
}

function parseGhJson(stdout: string): unknown {
  try {
    return JSON.parse(stdout);
  } catch {
    throw new HttpError(502, 'GitHub CLI trả về dữ liệu không hợp lệ.');
  }
}

function buildUnauthenticatedStatus(
  ghInstalled: boolean,
  error: string
): GitHubAccountStatus {
  return {
    ghInstalled,
    authenticated: false,
    login: null,
    name: null,
    avatarUrl: null,
    htmlUrl: null,
    userId: null,
    noreplyEmail: null,
    verifiedEmails: [],
    emailScopeMissing: false,
    error,
  };
}

/**
 * Executes `gh` directly without a shell so keyring tokens never leave the gh process.
 */
export async function defaultGhRunner(args: string[]): Promise<string> {
  if (args[0] === 'auth' && args[1] === 'token') {
    throw new Error('Không được phép gọi gh auth token.');
  }

  const { stdout } = await execFileAsync('gh', args, {
    shell: false,
    windowsHide: true,
    timeout: 15_000,
    maxBuffer: 8 * 1024 * 1024,
    encoding: 'utf8',
  });
  return stdout;
}

/**
 * Reads the currently authenticated GitHub CLI account and verified emails.
 */
export async function getGhAccountStatus(options?: {
  forceRefresh?: boolean;
  runner?: GhRunner;
  now?: () => number;
  useCache?: boolean;
}): Promise<GitHubAccountStatus> {
  const getNow = options?.now ?? Date.now;
  const shouldCache = options?.useCache ?? !options?.runner;

  if (shouldCache && !options?.forceRefresh && accountCache && accountCache.expiresAt > getNow()) {
    return accountCache.value;
  }

  if (shouldCache && options?.forceRefresh) {
    reposCache = null;
  }

  const runner = options?.runner ?? defaultGhRunner;
  let result: GitHubAccountStatus;

  try {
    const userRaw = await runner(['api', 'user']);
    const userPayload = JSON.parse(userRaw) as {
      id?: unknown;
      login?: unknown;
      name?: unknown;
      avatar_url?: unknown;
      html_url?: unknown;
    };

    const userId = typeof userPayload.id === 'number' ? userPayload.id : null;
    const login =
      typeof userPayload.login === 'string' && userPayload.login.trim().length > 0
        ? userPayload.login.trim()
        : null;
    const name =
      typeof userPayload.name === 'string' && userPayload.name.trim().length > 0
        ? userPayload.name.trim()
        : null;
    const avatarUrl = typeof userPayload.avatar_url === 'string' ? userPayload.avatar_url : null;
    const htmlUrl = typeof userPayload.html_url === 'string' ? userPayload.html_url : null;
    const noreplyEmail =
      userId !== null && login !== null ? `${userId}+${login}@users.noreply.github.com` : null;

    let verifiedEmails: string[] = [];
    let emailScopeMissing = false;
    let emailError: string | null = null;

    try {
      const emailsRaw = await runner(['api', 'user/emails']);
      const emailsPayload = JSON.parse(emailsRaw) as unknown;
      if (Array.isArray(emailsPayload)) {
        verifiedEmails = emailsPayload
          .filter(
            (entry): entry is { email: string; verified: boolean } =>
              Boolean(entry) &&
              typeof entry === 'object' &&
              (entry as { verified?: unknown }).verified === true &&
              typeof (entry as { email?: unknown }).email === 'string' &&
              (entry as { email: string }).email.trim().length > 0
          )
          .map((entry) => entry.email.trim());
      }
    } catch (err) {
      const redacted = redactSecrets(extractErrorMessage(err));
      if (isEmailScopeError(redacted)) {
        emailScopeMissing = true;
        verifiedEmails = [];
      } else {
        emailError = redacted;
      }
    }

    result = {
      ghInstalled: true,
      authenticated: Boolean(login),
      login,
      name,
      avatarUrl,
      htmlUrl,
      userId,
      noreplyEmail,
      verifiedEmails,
      emailScopeMissing,
      error: emailError,
    };
  } catch (err) {
    if (isEnoentError(err)) {
      result = buildUnauthenticatedStatus(false, 'GitHub CLI (gh) chưa được cài đặt.');
    } else {
      result = buildUnauthenticatedStatus(true, redactSecrets(extractErrorMessage(err)));
    }
  }

  if (shouldCache) {
    accountCache = {
      value: result,
      expiresAt: getNow() + ACCOUNT_TTL_MS,
    };
  }

  return result;
}

/**
 * Lists GitHub repositories accessible to the authenticated `gh` account.
 */
export async function listGhRepos(options?: {
  limit?: number;
  forceRefresh?: boolean;
  runner?: GhRunner;
  now?: () => number;
  useCache?: boolean;
}): Promise<GitHubRepoSummary[]> {
  const rawLimit = options?.limit ?? 50;
  const normalizedLimit = Number.isFinite(rawLimit)
    ? Math.min(100, Math.max(1, Math.trunc(rawLimit)))
    : 50;
  const getNow = options?.now ?? Date.now;
  const shouldCache = options?.useCache ?? !options?.runner;

  if (
    shouldCache &&
    !options?.forceRefresh &&
    reposCache &&
    reposCache.limit === normalizedLimit &&
    reposCache.expiresAt > getNow()
  ) {
    return reposCache.value;
  }

  const runner = options?.runner ?? defaultGhRunner;
  let stdout: string;
  try {
    stdout = await runner(['api', `user/repos?sort=updated&per_page=${normalizedLimit}`]);
  } catch (err) {
    throw toGhUpstreamError(err);
  }

  const parsed = parseGhJson(stdout);
  const repos: GitHubRepoSummary[] = Array.isArray(parsed)
    ? parsed
        .filter((item): item is Record<string, unknown> => Boolean(item) && typeof item === 'object')
        .map((item) => ({
          fullName: typeof item.full_name === 'string' ? item.full_name : '',
          name: typeof item.name === 'string' ? item.name : '',
          private: Boolean(item.private),
          defaultBranch:
            typeof item.default_branch === 'string' && item.default_branch
              ? item.default_branch
              : 'main',
          htmlUrl: typeof item.html_url === 'string' ? item.html_url : '',
          cloneUrl: typeof item.clone_url === 'string' ? item.clone_url : '',
          updatedAt: typeof item.updated_at === 'string' ? item.updated_at : '',
        }))
    : [];

  if (shouldCache) {
    reposCache = {
      limit: normalizedLimit,
      value: repos,
      expiresAt: getNow() + REPOS_TTL_MS,
    };
  }

  return repos;
}

/**
 * Fetches contribution calendar via `gh api graphql` using the CLI keyring session.
 */
export async function fetchContributionsViaGh(params: {
  username: string;
  year: string;
  runner?: GhRunner;
}): Promise<ContributionsResponse> {
  const { username, year } = params;
  const runner = params.runner ?? defaultGhRunner;
  const { fromIso, toIso } = buildContributionDateRange(year);

  let stdout: string;
  try {
    stdout = await runner([
      'api',
      'graphql',
      '-f',
      `query=${CONTRIBUTION_CALENDAR_GRAPHQL_QUERY}`,
      '-f',
      `login=${username}`,
      '-f',
      `from=${fromIso}`,
      '-f',
      `to=${toIso}`,
    ]);
  } catch (err) {
    throw toGhUpstreamError(err);
  }

  const payload = parseGhJson(stdout) as GraphQLContributionPayload;
  return buildContributionsFromGraphQLPayload({
    payload,
    username,
    year,
    source: 'gh-cli',
  });
}

/**
 * Evaluates whether a local git `user.email` matches the authenticated GitHub account.
 */
export function evaluateEmailMatch(
  authorEmail: string,
  account: GitHubAccountStatus
): EmailMatchEvaluation {
  const normalizedAuthor = authorEmail.trim().toLowerCase();
  const suggestedNoreply = account.noreplyEmail;

  if (!normalizedAuthor) {
    return {
      status: 'unknown',
      matchedEmail: null,
      suggestedNoreply,
      hint: suggestedNoreply
        ? `Chưa cấu hình git user.email. Nên áp dụng GitHub noreply email (${suggestedNoreply}) để commit lên màu.`
        : 'Chưa cấu hình git user.email trong repository.',
    };
  }

  if (!account.authenticated) {
    return {
      status: 'unknown',
      matchedEmail: null,
      suggestedNoreply,
      hint: 'Chưa đăng nhập GitHub CLI nên không thể đối chiếu email tác giả.',
    };
  }

  const matchedVerified = account.verifiedEmails.find(
    (email) => email.trim().toLowerCase() === normalizedAuthor
  );
  if (matchedVerified) {
    return {
      status: 'matched',
      matchedEmail: matchedVerified,
      suggestedNoreply,
      hint: `Email tác giả (${matchedVerified}) khớp với email đã xác minh trên GitHub.`,
    };
  }

  if (suggestedNoreply && suggestedNoreply.trim().toLowerCase() === normalizedAuthor) {
    return {
      status: 'noreply-matched',
      matchedEmail: suggestedNoreply,
      suggestedNoreply,
      hint: `Email tác giả khớp với GitHub noreply email (${suggestedNoreply}).`,
    };
  }

  if (account.verifiedEmails.length > 0) {
    return {
      status: 'mismatch',
      matchedEmail: null,
      suggestedNoreply,
      hint: suggestedNoreply
        ? `Email tác giả (${authorEmail.trim()}) chưa được xác minh trên tài khoản GitHub — commit sẽ không lên màu. Nên chuyển sang ${suggestedNoreply}.`
        : `Email tác giả (${authorEmail.trim()}) không khớp với các email đã xác minh trên GitHub.`,
    };
  }

  return {
    status: 'unknown',
    matchedEmail: null,
    suggestedNoreply,
    hint: `Thiếu quyền đọc email GitHub CLI. Hãy chạy "gh auth refresh -h github.com -s read:user,user:email" hoặc áp dụng ${suggestedNoreply ?? 'GitHub noreply email'}.`,
  };
}
