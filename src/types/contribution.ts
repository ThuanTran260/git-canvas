export type ContributionLevel = 0 | 1 | 2 | 3 | 4;

export type YearOption = 'last-year' | string;

export interface DayContribution {
  date: string;
  count: number;
  level: ContributionLevel;
}

export interface ContributionsResponse {
  username: string;
  year: YearOption;
  source: 'graphql' | 'public-html' | 'gh-cli';
  includesPrivate: boolean;
  isEstimatedCount: boolean;
  totalContributions: number;
  days: Record<string, DayContribution>;
}

export interface CalendarCell {
  date: string;
  dayOfWeek: number; // 0 (Sun) .. 6 (Sat)
  inRange: boolean;
  isFuture: boolean;
  existingCount: number;
  existingLevel: ContributionLevel;
  plannedCount: number;
  totalCount: number;
  displayLevel: ContributionLevel;
  locked: boolean;
}

export interface MonthLabel {
  label: string;
  weekIndex: number;
}

export interface CalendarGrid {
  weeks: CalendarCell[][];
  monthLabels: MonthLabel[];
  rangeStart: string;
  rangeEnd: string;
  totalExisting: number;
  totalPlanned: number;
}

export interface AutoFillConfig {
  fromDate: string;
  toDate: string;
  densityPercent: number; // 10 .. 100
  reduceWeekends: boolean;
  minCommits: number;
  maxCommits: number;
}

export interface ToolConfig {
  repoPath: string;
  githubUsername: string;
  startHour: number;
  endHour: number;
  messageTemplates: string[];
}

export interface BatchRecord {
  id: string;
  repoPath: string;
  branchName: string;
  beforeHeadSha: string | null;
  afterHeadSha: string;
  commitCount: number;
  createdAt: string;
  firstDate: string;
  lastDate: string;
}

export interface RepoStatus {
  repoPath: string;
  exists: boolean;
  isGitRepo: boolean;
  branch: string | null;
  isDetachedHead: boolean;
  headSha: string | null;
  authorName: string;
  authorEmail: string;
  remoteUrl: string | null;
  remoteRepoLabel: string | null;
  aheadCount: number;
  behindCount: number;
  hasUpstream: boolean;
  isWorkingTreeClean: boolean;
  trackedFileCount: number;
  totalCommitCount: number;
  latestBatch: BatchRecord | null;
}

export interface PushRepoResponse {
  pushedBranch: string;
  pushedCommitCount: number;
  remoteRepoLabel: string | null;
  status: RepoStatus;
}

export type WorkflowStepId = 1 | 2 | 3 | 4 | 5;

export interface WorkflowStep {
  id: WorkflowStepId;
  title: string;
  subtitle: string;
  state: 'done' | 'current' | 'upcoming';
  badge?: string;
}

export interface PlannedCommit {
  date: string;
  isoTimestamp: string;
  unixSeconds: number;
  tzOffsetNoColon: string;
  message: string;
}

export interface PreviewResponse {
  totalCommits: number;
  exceedsSafeThreshold: boolean;
  threshold: number;
  commits: PlannedCommit[];
}

export type AuthMode = 'gh' | 'public' | 'pat';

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

export interface ToastItem {
  id: string;
  tone: 'success' | 'error' | 'info' | 'warning';
  title: string;
  description?: string;
}

export interface DesktopApi {
  isElectron: boolean;
  pickRepoFolder: () => Promise<{ path: string | null; error?: string }>;
}

declare global {
  interface Window {
    desktopApi?: DesktopApi;
    __TAURI_INTERNALS__?: unknown;
  }
}
