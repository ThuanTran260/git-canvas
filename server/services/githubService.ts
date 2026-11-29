import { fetchContributionsViaGh } from './ghCliService.js';
import { HttpError } from './httpError.js';
import { redactSecrets } from './pathGuard.js';

export interface DayContribution {
  date: string;
  count: number;
  level: 0 | 1 | 2 | 3 | 4;
}

export interface ContributionsResponse {
  username: string;
  year: string;
  source: 'graphql' | 'public-html' | 'gh-cli';
  includesPrivate: boolean;
  isEstimatedCount: boolean;
  totalContributions: number;
  days: Record<string, DayContribution>;
}

export interface GraphQLContributionPayload {
  data?: {
    user?: {
      contributionsCollection?: {
        contributionCalendar?: {
          totalContributions: number;
          weeks: {
            contributionDays: {
              date: string;
              contributionCount: number;
              contributionLevel: string;
            }[];
          }[];
        };
      };
    } | null;
  };
  errors?: { message: string; type?: string }[];
}

export const CONTRIBUTION_CALENDAR_GRAPHQL_QUERY = `
  query($login: String!, $from: DateTime!, $to: DateTime!) {
    user(login: $login) {
      contributionsCollection(from: $from, to: $to) {
        contributionCalendar {
          totalContributions
          weeks {
            contributionDays {
              date
              contributionCount
              contributionLevel
            }
          }
        }
      }
    }
  }
`;

const LEVEL_FALLBACK_COUNTS = [0, 1, 3, 6, 10] as const;
const GITHUB_FETCH_TIMEOUT_MS = 15_000;

function extractAttr(tag: string, attrName: string): string | null {
  const regex = new RegExp(`\\b${attrName}="([^"]*)"`, 'i');
  const match = tag.match(regex);
  return match ? match[1] : null;
}

function clampLevel(raw: number): 0 | 1 | 2 | 3 | 4 {
  if (raw <= 0 || Number.isNaN(raw)) return 0;
  if (raw >= 4) return 4;
  return raw as 1 | 2 | 3;
}

function parseTooltipCount(text: string): number | null {
  const normalized = text.replace(/\s+/g, ' ').trim();
  if (/^No contributions\b/i.test(normalized)) {
    return 0;
  }
  const match = normalized.match(/^([\d,]+)\s+contributions?\b/i);
  if (!match) {
    return null;
  }
  const parsed = Number.parseInt(match[1].replace(/,/g, ''), 10);
  return Number.isFinite(parsed) ? parsed : null;
}

export function mapGraphQLLevel(levelStr: string): 0 | 1 | 2 | 3 | 4 {
  switch (levelStr) {
    case 'FIRST_QUARTILE':
      return 1;
    case 'SECOND_QUARTILE':
      return 2;
    case 'THIRD_QUARTILE':
      return 3;
    case 'FOURTH_QUARTILE':
      return 4;
    default:
      return 0;
  }
}

/**
 * Computes ISO UTC date bounds (`fromIso`, `toIso`) for a contribution calendar query.
 */
export function buildContributionDateRange(year: string): { fromIso: string; toIso: string } {
  if (year === 'last-year') {
    const now = new Date();
    const from = new Date(now.getTime() - 365 * 24 * 60 * 60 * 1000);
    return {
      fromIso: from.toISOString(),
      toIso: now.toISOString(),
    };
  }
  return {
    fromIso: `${year}-01-01T00:00:00Z`,
    toIso: `${year}-12-31T23:59:59Z`,
  };
}

/**
 * Normalizes a GitHub GraphQL contributionCalendar response into `ContributionsResponse`.
 */
export function buildContributionsFromGraphQLPayload(params: {
  payload: GraphQLContributionPayload;
  username: string;
  year: string;
  source: 'graphql' | 'gh-cli';
}): ContributionsResponse {
  const { payload, username, year, source } = params;

  if (payload.errors && payload.errors.length > 0) {
    const message = payload.errors.map((e) => e.message).join('; ');
    const userMissing = payload.errors.some(
      (e) => e.type === 'NOT_FOUND' || /Could not resolve to a User/i.test(e.message)
    );
    throw new HttpError(userMissing ? 404 : 502, message);
  }

  const calendar = payload.data?.user?.contributionsCollection?.contributionCalendar;
  if (!calendar) {
    if (!payload.data) {
      throw new HttpError(502, 'GitHub trả về dữ liệu contribution không hợp lệ.');
    }
    throw new HttpError(404, `Không tìm thấy tài khoản GitHub "${username}".`);
  }

  const days: Record<string, DayContribution> = {};
  for (const week of calendar.weeks) {
    for (const day of week.contributionDays) {
      days[day.date] = {
        date: day.date,
        count: day.contributionCount,
        level: mapGraphQLLevel(day.contributionLevel),
      };
    }
  }

  return {
    username,
    year,
    source,
    includesPrivate: true,
    isEstimatedCount: false,
    totalContributions: calendar.totalContributions,
    days,
  };
}

async function fetchViaGraphQL(params: {
  username: string;
  year: string;
  token: string;
}): Promise<ContributionsResponse> {
  const { username, year, token } = params;
  const { fromIso, toIso } = buildContributionDateRange(year);

  const response = await fetch('https://api.github.com/graphql', {
    method: 'POST',
    signal: AbortSignal.timeout(GITHUB_FETCH_TIMEOUT_MS),
    headers: {
      'Content-Type': 'application/json',
      Authorization: `Bearer ${token}`,
      'User-Agent': 'github-contribution-filler-local',
    },
    body: JSON.stringify({
      query: CONTRIBUTION_CALENDAR_GRAPHQL_QUERY,
      variables: { login: username, from: fromIso, to: toIso },
    }),
  });

  if (!response.ok) {
    if (response.status === 401) {
      throw new HttpError(400, 'GitHub Token không hợp lệ hoặc đã hết hạn (401 Unauthorized).');
    }
    throw new HttpError(502, `GitHub GraphQL trả về lỗi HTTP ${response.status}.`);
  }

  const payload = (await response.json()) as GraphQLContributionPayload;
  return buildContributionsFromGraphQLPayload({
    payload,
    username,
    year,
    source: 'graphql',
  });
}

async function fetchViaPublicHtml(params: {
  username: string;
  year: string;
}): Promise<ContributionsResponse> {
  const { username, year } = params;
  const baseUrl = `https://github.com/users/${encodeURIComponent(username)}/contributions`;
  const url =
    year === 'last-year' ? baseUrl : `${baseUrl}?from=${year}-01-01&to=${year}-12-31`;

  const response = await fetch(url, {
    signal: AbortSignal.timeout(GITHUB_FETCH_TIMEOUT_MS),
    headers: {
      'User-Agent': 'github-contribution-filler-local',
      'X-Requested-With': 'XMLHttpRequest',
      Accept: 'text/html',
    },
  });

  if (response.status === 404) {
    throw new HttpError(404, `Không tìm thấy người dùng GitHub "${username}" (404).`);
  }
  if (!response.ok) {
    throw new HttpError(502, `Không thể tải dữ liệu từ GitHub (HTTP ${response.status}).`);
  }

  const html = await response.text();

  // Map tooltip id ("for" attribute) -> parsed contribution count
  const tooltipCounts = new Map<string, number>();
  const tooltipRegex = /<tool-tip\b([^>]*)>([\s\S]*?)<\/tool-tip>/gi;
  let tipMatch: RegExpExecArray | null;
  while ((tipMatch = tooltipRegex.exec(html)) !== null) {
    const attrs = tipMatch[1];
    const body = tipMatch[2];
    const forId = extractAttr(attrs, 'for');
    if (!forId) continue;
    const count = parseTooltipCount(body);
    if (count !== null) {
      tooltipCounts.set(forId, count);
    }
  }

  const days: Record<string, DayContribution> = {};
  let isEstimatedCount = false;
  let summedCount = 0;

  const tdRegex = /<td\b[^>]*\bdata-date="[^"]+"[^>]*>/gi;
  let tdMatch: RegExpExecArray | null;
  while ((tdMatch = tdRegex.exec(html)) !== null) {
    const tag = tdMatch[0];
    const date = extractAttr(tag, 'data-date');
    const levelAttr = extractAttr(tag, 'data-level');
    if (!date || levelAttr === null) continue;

    const level = clampLevel(Number.parseInt(levelAttr, 10));
    const cellId = extractAttr(tag, 'id');
    const exactCount = cellId ? tooltipCounts.get(cellId) : undefined;

    let count: number;
    if (exactCount !== undefined) {
      count = exactCount;
    } else {
      count = LEVEL_FALLBACK_COUNTS[level];
      if (level > 0) {
        isEstimatedCount = true;
      }
    }

    days[date] = { date, count, level };
    summedCount += count;
  }

  if (Object.keys(days).length === 0) {
    throw new HttpError(502, `Không đọc được bảng contribution cho "${username}".`);
  }

  // Parse header total e.g. "1,315 contributions in the last year"
  let totalContributions = summedCount;
  const headingMatch = html.match(/<h2[^>]*id="js-contribution-activity-description"[^>]*>([\s\S]*?)<\/h2>/i);
  if (headingMatch) {
    const numMatch = headingMatch[1].replace(/\s+/g, ' ').match(/([\d,]+)\s+contributions?/i);
    if (numMatch) {
      const parsedTotal = Number.parseInt(numMatch[1].replace(/,/g, ''), 10);
      if (Number.isFinite(parsedTotal)) {
        totalContributions = parsedTotal;
      }
    }
  }

  return {
    username,
    year,
    source: 'public-html',
    includesPrivate: false,
    isEstimatedCount,
    totalContributions,
    days,
  };
}

export async function fetchContributions(params: {
  username: string;
  year: string;
  token?: string;
  authMode?: 'gh' | 'public' | 'pat';
}): Promise<ContributionsResponse> {
  const username = params.username.trim();
  if (!/^[a-zA-Z0-9-]{1,39}$/.test(username)) {
    throw new Error('GitHub username không hợp lệ.');
  }

  const year = params.year.trim() || 'last-year';
  if (year !== 'last-year' && !/^\d{4}$/.test(year)) {
    throw new Error('Năm được chọn không hợp lệ.');
  }

  const token = params.token?.trim();
  try {
    if (token) {
      return await fetchViaGraphQL({ username, year, token });
    }
    if (params.authMode === 'gh') {
      return await fetchContributionsViaGh({ username, year });
    }
    return await fetchViaPublicHtml({ username, year });
  } catch (err) {
    const message = redactSecrets(err instanceof Error ? err.message : String(err));
    if (err instanceof HttpError) {
      throw new HttpError(err.status, message);
    }
    if (err instanceof Error && err.name === 'TimeoutError') {
      throw new HttpError(504, 'GitHub phản hồi quá thời gian chờ. Vui lòng thử lại.');
    }
    // Network failures and unreadable bodies are upstream faults
    throw new HttpError(502, `Không thể lấy dữ liệu từ GitHub: ${message}`);
  }
}
