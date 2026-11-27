import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { AccountBar } from './components/AccountBar';
import { AutoFillModal } from './components/AutoFillModal';
import { CommitPreviewPanel } from './components/CommitPreviewPanel';
import { ContributionGraph } from './components/ContributionGraph';
import { PaintToolbar } from './components/PaintToolbar';
import { RepoStatusPanel } from './components/RepoStatusPanel';
import { evaluateEmailMatch, SettingsDrawer } from './components/SettingsDrawer';
import { StepGuidePanel } from './components/StepGuidePanel';
import { ToastContainer } from './components/ToastContainer';
import { WorkflowStepper } from './components/WorkflowStepper';
import {
  AuthMode,
  AutoFillConfig,
  BatchRecord,
  ContributionsResponse,
  GitHubAccountStatus,
  GitHubRepoSummary,
  PreviewResponse,
  PushRepoResponse,
  RepoStatus,
  ToastItem,
  ToolConfig,
  WorkflowStep,
  WorkflowStepId,
  YearOption,
} from './types/contribution';
import { apiJson } from './utils/api';
import { generateAutoFillDraft } from './utils/autofill';
import { buildCalendarGrid, getLocalToday } from './utils/calendar';

const DEFAULT_CONFIG: ToolConfig = {
  repoPath: '',
  githubUsername: '',
  startHour: 9,
  endHour: 22,
  messageTemplates: [
    'chore: update activity log ({date})',
    'docs: daily progress notes ({date})',
    'chore: sync contribution entry ({date})',
  ],
};

function createToastId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return `toast-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

export default function App() {
  const [config, setConfig] = useState<ToolConfig>(DEFAULT_CONFIG);
  const [repoStatus, setRepoStatus] = useState<RepoStatus | null>(null);

  const [authMode, setAuthMode] = useState<AuthMode>('public');
  const [account, setAccount] = useState<GitHubAccountStatus | null>(null);
  const [accountLoading, setAccountLoading] = useState(false);

  const [repos, setRepos] = useState<GitHubRepoSummary[]>([]);
  const [reposLoading, setReposLoading] = useState(false);
  const [reposError, setReposError] = useState<string | null>(null);
  const reposLoadedRef = useRef(false);

  const [username, setUsername] = useState('');
  const [year, setYear] = useState<YearOption>('last-year');
  // Session-only PAT kept strictly in React state RAM (never persisted)
  const [token, setToken] = useState('');

  const [syncLoading, setSyncLoading] = useState(false);
  const [syncResult, setSyncResult] = useState<ContributionsResponse | null>(null);
  const syncSeqRef = useRef(0);

  const [brushCount, setBrushCount] = useState<number>(3);
  const [onlyEmptyCells, setOnlyEmptyCells] = useState<boolean>(true);
  const [draftCounts, setDraftCounts] = useState<Record<string, number>>({});
  const [draftHistory, setDraftHistory] = useState<Record<string, number>[]>([]);
  const draftCountsRef = useRef(draftCounts);
  draftCountsRef.current = draftCounts;

  const [autoFillOpen, setAutoFillOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [guideOpen, setGuideOpen] = useState(true);
  const [preview, setPreview] = useState<PreviewResponse | null>(null);
  const [lastCreatedBatch, setLastCreatedBatch] = useState<BatchRecord | null>(null);
  const [busy, setBusy] = useState(false);
  const [pushing, setPushing] = useState(false);
  const [pushJustSucceeded, setPushJustSucceeded] = useState(false);
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const commitPanelRef = useRef<HTMLElement | null>(null);
  const repoPanelRef = useRef<HTMLElement | null>(null);

  const pushToast = useCallback((toast: Omit<ToastItem, 'id'>) => {
    const id = createToastId();
    setToasts((prev) => [...prev.slice(-7), { ...toast, id }]);
  }, []);

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const fetchAndSetContributions = useCallback(
    async (params: {
      targetUsername: string;
      targetYear: YearOption;
      targetAuthMode: AuthMode;
      targetToken: string;
      notifySuccess: boolean;
    }) => {
      const trimmedUser = params.targetUsername.trim();
      if (!trimmedUser) return;

      const seq = ++syncSeqRef.current;
      setSyncLoading(true);
      try {
        const headers: Record<string, string> = {};
        if (params.targetAuthMode === 'pat' && params.targetToken.trim()) {
          headers['X-GitHub-Token'] = params.targetToken.trim();
        }
        const data = await apiJson<ContributionsResponse>('/api/github/contributions', {
          method: 'POST',
          headers,
          body: JSON.stringify({
            username: trimmedUser,
            year: params.targetYear,
            authMode: params.targetAuthMode,
          }),
        });
        if (seq !== syncSeqRef.current) return;
        setSyncResult(data);

        if (params.notifySuccess) {
          const sourceLabel =
            data.source === 'gh-cli'
              ? 'gh Keyring'
              : data.source === 'graphql'
                ? 'PAT GraphQL'
                : 'Public HTML';
          pushToast({
            tone: 'success',
            title: `Đã đồng bộ @${data.username}`,
            description: `${data.totalContributions.toLocaleString()} contributions · Nguồn: ${sourceLabel}${
              data.isEstimatedCount ? ' (ước lượng theo mức màu)' : ''
            }`,
          });
        }
      } catch (err) {
        if (seq !== syncSeqRef.current) return;
        pushToast({
          tone: 'error',
          title: 'Không thể fetch dữ liệu GitHub',
          description: err instanceof Error ? err.message : 'Thao tác thất bại.',
        });
      } finally {
        if (seq === syncSeqRef.current) {
          setSyncLoading(false);
        }
      }
    },
    [pushToast]
  );

  // Initial parallel boot: repo config + GitHub CLI account detection
  useEffect(() => {
    let cancelled = false;

    const boot = async () => {
      setAccountLoading(true);
      try {
        const [configRes, accountRes] = await Promise.all([
          apiJson<{ config: ToolConfig; status: RepoStatus }>('/api/repo/config').catch(
            () => null
          ),
          apiJson<GitHubAccountStatus>('/api/github/account').catch(() => null),
        ]);
        if (cancelled) return;

        if (configRes) {
          setConfig(configRes.config);
          setRepoStatus(configRes.status);
        }
        if (accountRes) {
          setAccount(accountRes);
        }

        const savedUsername = configRes?.config.githubUsername?.trim() ?? '';
        if (accountRes?.authenticated && accountRes.login) {
          setAuthMode('gh');
          setUsername(savedUsername || accountRes.login);
          await fetchAndSetContributions({
            targetUsername: accountRes.login,
            targetYear: 'last-year',
            targetAuthMode: 'gh',
            targetToken: '',
            notifySuccess: false,
          });
        } else {
          setAuthMode('public');
          if (savedUsername) {
            setUsername(savedUsername);
          }
        }
      } finally {
        if (!cancelled) {
          setAccountLoading(false);
        }
      }
    };

    void boot();
    return () => {
      cancelled = true;
    };
  }, [fetchAndSetContributions]);

  const loadRepos = useCallback(async (forceRefresh = false) => {
    setReposLoading(true);
    setReposError(null);
    try {
      const url = forceRefresh ? '/api/github/repos?refresh=1' : '/api/github/repos';
      const data = await apiJson<{ repos: GitHubRepoSummary[] }>(url);
      setRepos(Array.isArray(data.repos) ? data.repos : []);
    } catch (err) {
      setReposError(
        err instanceof Error ? err.message : 'Không thể tải danh sách repository từ gh CLI.'
      );
    } finally {
      setReposLoading(false);
    }
  }, []);

  // Lazy-fetch user repositories when SettingsDrawer opens or a valid repo may pick/change Origin
  useEffect(() => {
    const needsOriginRepos = Boolean(repoStatus?.isGitRepo);
    if (
      (settingsOpen || needsOriginRepos) &&
      account?.authenticated &&
      !reposLoadedRef.current &&
      !reposLoading
    ) {
      reposLoadedRef.current = true;
      void loadRepos(false);
    }
  }, [
    settingsOpen,
    repoStatus?.isGitRepo,
    account?.authenticated,
    reposLoading,
    loadRepos,
  ]);

  const handleRefreshAccount = useCallback(async () => {
    setAccountLoading(true);
    try {
      const nextAccount = await apiJson<GitHubAccountStatus>('/api/github/account?refresh=1');
      setAccount(nextAccount);
      reposLoadedRef.current = false;
      setRepos([]);

      if (nextAccount.authenticated && nextAccount.login) {
        if (authMode !== 'pat') {
          setAuthMode('gh');
        }
        if (!username.trim()) {
          setUsername(nextAccount.login);
        }
        pushToast({
          tone: 'success',
          title: `Đã kết nối @${nextAccount.login}`,
          description: 'Đang sử dụng xác thực qua GitHub CLI Keyring cục bộ.',
        });
      } else {
        if (authMode === 'gh') {
          setAuthMode('public');
        }
        pushToast({
          tone: 'info',
          title: 'GitHub CLI chưa đăng nhập',
          description: nextAccount.error || 'Chuyển sang chế độ Public Calendar.',
        });
      }
    } catch (err) {
      pushToast({
        tone: 'error',
        title: 'Không thể kiểm tra trạng thái gh',
        description: err instanceof Error ? err.message : 'Thao tác thất bại.',
      });
    } finally {
      setAccountLoading(false);
    }
  }, [authMode, pushToast, username]);

  const handleAuthModeChange = useCallback(
    (nextMode: AuthMode) => {
      setAuthMode(nextMode);
      if (nextMode === 'gh' && account?.authenticated && account.login && !username.trim()) {
        setUsername(account.login);
      }
    },
    [account?.authenticated, account?.login, username]
  );

  const fetchedDays = useMemo(() => syncResult?.days ?? {}, [syncResult]);

  const grid = useMemo(
    () =>
      buildCalendarGrid({
        year,
        fetchedDays,
        draftCounts,
        onlyEmptyCells,
      }),
    [year, fetchedDays, draftCounts, onlyEmptyCells]
  );

  const plannedEntries = useMemo(() => {
    return Object.entries(draftCounts)
      .filter(([date, count]) => count > 0 && date >= grid.rangeStart && date <= grid.rangeEnd)
      .map(([date, count]) => ({ date, count }))
      .sort((a, b) => a.date.localeCompare(b.date));
  }, [draftCounts, grid.rangeStart, grid.rangeEnd]);

  const plannedCommitTotal = useMemo(
    () => plannedEntries.reduce((sum, item) => sum + item.count, 0),
    [plannedEntries]
  );

  const pushDraftSnapshot = useCallback((next: Record<string, number>) => {
    setDraftHistory((prev) => [...prev.slice(-24), draftCountsRef.current]);
    setDraftCounts(next);
    setPreview(null);
  }, []);

  // Stroke-batched undo: snapshot taken once on pointerdown / keyboard activation
  const handlePaintStrokeStart = useCallback(() => {
    setDraftHistory((prev) => [...prev.slice(-24), draftCountsRef.current]);
  }, []);

  const handlePaintCell = useCallback(
    (date: string) => {
      setPreview(null);
      setDraftCounts((prev) => {
        const current = prev[date] ?? 0;
        if (current === brushCount) return prev;
        if (brushCount <= 0) {
          const copy = { ...prev };
          delete copy[date];
          return copy;
        }
        return { ...prev, [date]: brushCount };
      });
    },
    [brushCount]
  );

  const effectiveAuthMode: AuthMode =
    authMode === 'gh' && !(account?.authenticated && account.login) ? 'public' : authMode;

  const effectiveUsername =
    effectiveAuthMode === 'gh' && account?.login
      ? account.login
      : username.trim();

  const handleSyncGitHub = useCallback(
    (targetYear: YearOption = year) => {
      if (!effectiveUsername) return;
      void fetchAndSetContributions({
        targetUsername: effectiveUsername,
        targetYear,
        targetAuthMode: effectiveAuthMode,
        targetToken: token,
        notifySuccess: true,
      });
    },
    [effectiveAuthMode, effectiveUsername, fetchAndSetContributions, token, year]
  );

  const handleYearChange = useCallback(
    (nextYear: YearOption) => {
      setYear(nextYear);
      setPreview(null);
      if (syncResult && effectiveUsername) {
        void fetchAndSetContributions({
          targetUsername: effectiveUsername,
          targetYear: nextYear,
          targetAuthMode: effectiveAuthMode,
          targetToken: token,
          notifySuccess: false,
        });
      }
    },
    [effectiveAuthMode, effectiveUsername, fetchAndSetContributions, syncResult, token]
  );

  const handleApplyAutoFill = useCallback(
    (afConfig: AutoFillConfig) => {
      const next = generateAutoFillDraft({
        config: afConfig,
        fetchedDays,
        currentDraft: draftCountsRef.current,
        onlyEmptyCells,
      });
      pushDraftSnapshot(next);
      pushToast({
        tone: 'info',
        title: 'Đã áp dụng Auto-fill lên bản nháp',
        description: 'Bạn có thể chỉnh sửa thêm hoặc nhấn Hoàn tác nét vẽ.',
      });
    },
    [fetchedDays, onlyEmptyCells, pushDraftSnapshot, pushToast]
  );

  const handleSaveConfig = useCallback(async (nextPartial: Partial<ToolConfig>) => {
    setBusy(true);
    try {
      const res = await apiJson<{ config: ToolConfig; status: RepoStatus }>('/api/repo/config', {
        method: 'POST',
        body: JSON.stringify(nextPartial),
      });
      setConfig(res.config);
      setRepoStatus(res.status);
      if (nextPartial.repoPath !== undefined) {
        setPushJustSucceeded(false);
      }
    } finally {
      setBusy(false);
    }
  }, []);

  const handleInitRepo = useCallback(async (repoPath: string) => {
    setBusy(true);
    try {
      const res = await apiJson<{ config: ToolConfig; status: RepoStatus }>('/api/repo/init', {
        method: 'POST',
        body: JSON.stringify({ repoPath }),
      });
      setConfig(res.config);
      setRepoStatus(res.status);
      setPushJustSucceeded(false);
    } finally {
      setBusy(false);
    }
  }, []);

  const handleUpdateAuthor = useCallback(
    async (name: string, email: string) => {
      setBusy(true);
      try {
        const res = await apiJson<{ status: RepoStatus }>('/api/repo/author', {
          method: 'POST',
          body: JSON.stringify({ repoPath: config.repoPath, name, email }),
        });
        setRepoStatus(res.status);
      } finally {
        setBusy(false);
      }
    },
    [config.repoPath]
  );

  const handleGeneratePreview = useCallback(async () => {
    setBusy(true);
    try {
      const res = await apiJson<PreviewResponse>('/api/commits/preview', {
        method: 'POST',
        body: JSON.stringify({
          entries: plannedEntries,
          startHour: config.startHour,
          endHour: config.endHour,
          messageTemplates: config.messageTemplates,
        }),
      });
      setPreview(res);
    } finally {
      setBusy(false);
    }
  }, [config.endHour, config.messageTemplates, config.startHour, plannedEntries]);

  const handleExecute = useCallback(
    async (confirmLargeBatch: boolean) => {
      if (!preview || preview.commits.length === 0) return;
      setBusy(true);
      try {
        const res = await apiJson<{ batch: BatchRecord; status: RepoStatus }>(
          '/api/commits/execute',
          {
            method: 'POST',
            body: JSON.stringify({
              repoPath: config.repoPath,
              commits: preview.commits,
              confirmLargeBatch,
            }),
          }
        );
        setRepoStatus(res.status);
        setLastCreatedBatch(res.batch);
        setPushJustSucceeded(false);
        setDraftCounts({});
        setDraftHistory([]);
        setPreview(null);
      } finally {
        setBusy(false);
      }
    },
    [config.repoPath, preview]
  );

  const handleUndoLastBatch = useCallback(async () => {
    setBusy(true);
    try {
      const res = await apiJson<{ undoneBatch: BatchRecord; status: RepoStatus }>(
        '/api/commits/undo',
        {
          method: 'POST',
          body: JSON.stringify({ repoPath: config.repoPath }),
        }
      );
      setRepoStatus(res.status);
      setLastCreatedBatch(null);
      setPushJustSucceeded(false);
    } finally {
      setBusy(false);
    }
  }, [config.repoPath]);

  const handleSetRemoteOrigin = useCallback(
    async (remoteUrl: string) => {
      setBusy(true);
      try {
        const res = await apiJson<{ status: RepoStatus }>('/api/repo/remote', {
          method: 'POST',
          body: JSON.stringify({
            repoPath: config.repoPath,
            remoteUrl,
          }),
        });
        setRepoStatus(res.status);
        setPushJustSucceeded(false);
        pushToast({
          tone: 'success',
          title: 'Đã lưu Remote Origin',
          description: res.status.remoteRepoLabel || remoteUrl,
        });
      } catch (err) {
        pushToast({
          tone: 'error',
          title: 'Không thể lưu Remote Origin',
          description: err instanceof Error ? err.message : 'Thao tác thất bại.',
        });
        throw err;
      } finally {
        setBusy(false);
      }
    },
    [config.repoPath, pushToast]
  );

  const handlePushRepo = useCallback(async () => {
    setPushing(true);
    setPushJustSucceeded(false);
    try {
      const res = await apiJson<PushRepoResponse>('/api/repo/push', {
        method: 'POST',
        body: JSON.stringify({ repoPath: config.repoPath }),
      });
      setRepoStatus(res.status);
      setPushJustSucceeded(true);
      pushToast({
        tone: 'success',
        title: `Đã push ${res.pushedCommitCount} commits lên GitHub`,
        description: `Nhánh ${res.pushedBranch}${
          res.remoteRepoLabel ? ` (${res.remoteRepoLabel})` : ''
        } · Chờ 1–5 phút để biểu đồ GitHub cập nhật.`,
      });
    } catch (err) {
      pushToast({
        tone: 'error',
        title: 'Push lên GitHub thất bại',
        description: err instanceof Error ? err.message : 'Thao tác thất bại.',
      });
    } finally {
      setPushing(false);
    }
  }, [config.repoPath, pushToast]);

  const emailMatch = useMemo(
    () => evaluateEmailMatch(repoStatus?.authorEmail ?? '', account),
    [repoStatus?.authorEmail, account]
  );

  const emailWarning = emailMatch.status === 'mismatch' ? emailMatch.hint : null;

  const repoReady = Boolean(
    repoStatus?.isGitRepo &&
      !repoStatus?.isDetachedHead &&
      repoStatus?.authorName &&
      repoStatus?.authorEmail
  );
  const isRepoHealthy =
    repoReady && (emailMatch.status === 'matched' || emailMatch.status === 'noreply-matched');

  const { workflowSteps, activeStepId } = useMemo(() => {
    const aheadCount = repoStatus?.aheadCount ?? 0;
    const hasUpstream = Boolean(repoStatus?.hasUpstream);
    const totalCommitCount = repoStatus?.totalCommitCount ?? 0;

    const step1Done = Boolean(syncResult);
    const step2Done = Boolean(repoReady && (isRepoHealthy || !account?.authenticated));
    const hasCreatedCommits = aheadCount > 0 || (hasUpstream && totalCommitCount > 0);
    const step3Done = plannedCommitTotal > 0 || hasCreatedCommits;
    const step4Done = plannedCommitTotal === 0 && hasCreatedCommits;
    const step5Done =
      plannedCommitTotal === 0 && hasUpstream && aheadCount === 0 && totalCommitCount > 0;

    const doneFlags: Record<WorkflowStepId, boolean> = {
      1: step1Done,
      2: step2Done,
      3: step3Done,
      4: step4Done,
      5: step5Done,
    };

    const firstIncomplete = ([1, 2, 3, 4, 5] as WorkflowStepId[]).find((id) => !doneFlags[id]);
    const currentId: WorkflowStepId = firstIncomplete ?? 5;

    const stateOf = (id: WorkflowStepId): WorkflowStep['state'] => {
      if (doneFlags[id]) return 'done';
      return id === currentId ? 'current' : 'upcoming';
    };

    const steps: WorkflowStep[] = [
      {
        id: 1,
        title: 'Đồng bộ GitHub',
        subtitle: syncResult
          ? `@${syncResult.username} (${syncResult.totalContributions.toLocaleString()})`
          : 'Fetch biểu đồ hiện tại',
        state: stateOf(1),
        badge: syncResult ? `@${syncResult.username}` : undefined,
      },
      {
        id: 2,
        title: 'Repo & Email',
        subtitle: step2Done
          ? repoStatus?.remoteRepoLabel || repoStatus?.branch || 'Đã sẵn sàng'
          : 'Gắn repo rỗng & khớp email',
        state: stateOf(2),
        badge: step2Done ? 'OK' : undefined,
      },
      {
        id: 3,
        title: 'Tô / Auto-fill',
        subtitle:
          plannedCommitTotal > 0
            ? `${plannedCommitTotal} commits nháp`
            : 'Click/kéo ô hoặc Auto-fill',
        state: stateOf(3),
        badge: plannedCommitTotal > 0 ? `+${plannedCommitTotal}` : undefined,
      },
      {
        id: 4,
        title: 'Tạo Commits',
        subtitle: preview
          ? `Preview ${preview.totalCommits} commits`
          : lastCreatedBatch
            ? `Đã tạo +${lastCreatedBatch.commitCount} local`
            : 'Dry-run & tạo commit cục bộ',
        state: stateOf(4),
        badge: preview ? `Preview` : undefined,
      },
      {
        id: 5,
        title: 'Push GitHub',
        subtitle:
          aheadCount > 0
            ? `Còn ${aheadCount} commit chờ push`
            : step5Done
              ? 'Đã đồng bộ lên GitHub'
              : 'Gắn Origin & Giữ để Push',
        state: stateOf(5),
        badge: aheadCount > 0 ? `↑${aheadCount}` : step5Done ? '✓' : undefined,
      },
    ];

    return { workflowSteps: steps, activeStepId: currentId };
  }, [
    account?.authenticated,
    isRepoHealthy,
    lastCreatedBatch,
    plannedCommitTotal,
    preview,
    repoReady,
    repoStatus?.aheadCount,
    repoStatus?.branch,
    repoStatus?.hasUpstream,
    repoStatus?.remoteRepoLabel,
    repoStatus?.totalCommitCount,
    syncResult,
  ]);

  const handleStepAction = useCallback(
    (stepId: WorkflowStepId) => {
      const scrollBehavior: ScrollBehavior =
        typeof window !== 'undefined' &&
        window.matchMedia('(prefers-reduced-motion: reduce)').matches
          ? 'auto'
          : 'smooth';

      switch (stepId) {
        case 1: {
          if (!effectiveUsername) {
            pushToast({
              tone: 'info',
              title: 'Chưa có GitHub username',
              description: 'Hãy nhập username hoặc đăng nhập gh CLI ở thanh trên cùng.',
            });
            document.querySelector<HTMLInputElement>('.compact-input')?.focus();
            return;
          }
          if (effectiveAuthMode === 'pat' && !token.trim()) {
            pushToast({
              tone: 'info',
              title: 'Chưa nhập PAT',
              description: 'Hãy nhập Personal Access Token (RAM) hoặc chuyển sang Public / gh.',
            });
            document.querySelector<HTMLInputElement>('.compact-input-pat')?.focus();
            return;
          }
          handleSyncGitHub();
          return;
        }
        case 2:
          setSettingsOpen(true);
          return;
        case 3:
          setAutoFillOpen(true);
          return;
        case 4: {
          commitPanelRef.current?.scrollIntoView({ behavior: scrollBehavior, block: 'nearest' });
          commitPanelRef.current?.focus({ preventScroll: true });
          if (plannedCommitTotal > 0 && !preview && !busy && !pushing) {
            void handleGeneratePreview().catch((err) => {
              pushToast({
                tone: 'error',
                title: 'Không thể tạo Dry-run preview',
                description: err instanceof Error ? err.message : 'Thao tác thất bại.',
              });
            });
          }
          return;
        }
        case 5: {
          if (
            (pushJustSucceeded ||
              (repoStatus?.hasUpstream &&
                repoStatus.aheadCount === 0 &&
                repoStatus.totalCommitCount > 0)) &&
            effectiveUsername
          ) {
            handleSyncGitHub();
            return;
          }
          repoPanelRef.current?.scrollIntoView({ behavior: scrollBehavior, block: 'nearest' });
          repoPanelRef.current?.focus({ preventScroll: true });
        }
      }
    },
    [
      busy,
      effectiveAuthMode,
      effectiveUsername,
      handleGeneratePreview,
      handleSyncGitHub,
      plannedCommitTotal,
      preview,
      pushing,
      pushJustSucceeded,
      pushToast,
      repoStatus?.aheadCount,
      repoStatus?.hasUpstream,
      repoStatus?.totalCommitCount,
      token,
    ]
  );

  const today = getLocalToday();
  const defaultAutoFillEnd = grid.rangeEnd > today ? today : grid.rangeEnd;

  return (
    <>
      <main className="app-shell">
        <AccountBar
          authMode={effectiveAuthMode}
          onAuthModeChange={handleAuthModeChange}
          account={account}
          accountLoading={accountLoading}
          onRefreshAccount={() => void handleRefreshAccount()}
          username={username}
          onUsernameChange={setUsername}
          token={token}
          onTokenChange={setToken}
          year={year}
          onYearChange={handleYearChange}
          syncLoading={syncLoading}
          onSync={() => handleSyncGitHub()}
          repoStatus={repoStatus}
          emailMatch={emailMatch}
          onOpenSettings={() => setSettingsOpen(true)}
        />

        <WorkflowStepper
          steps={workflowSteps}
          activeStepId={activeStepId}
          guideOpen={guideOpen}
          onStepAction={handleStepAction}
          onToggleGuide={() => setGuideOpen((prev) => !prev)}
        />

        <div className="studio-grid">
          <div className="studio-main-col">
            <ContributionGraph
              grid={grid}
              year={year}
              syncedTotalContributions={syncResult?.totalContributions ?? null}
              brushCount={brushCount}
              onPaintStrokeStart={handlePaintStrokeStart}
              onPaintCell={handlePaintCell}
            />

            <PaintToolbar
              brushCount={brushCount}
              onBrushChange={setBrushCount}
              onlyEmptyCells={onlyEmptyCells}
              onOnlyEmptyCellsChange={setOnlyEmptyCells}
              canUndoDraft={draftHistory.length > 0}
              hasDraft={Object.keys(draftCounts).length > 0}
              onUndoDraft={() => {
                const prev = draftHistory[draftHistory.length - 1];
                if (!prev) return;
                setDraftHistory((h) => h.slice(0, -1));
                setDraftCounts(prev);
                setPreview(null);
              }}
              onClearDraft={() => {
                pushDraftSnapshot({});
                pushToast({
                  tone: 'info',
                  title: 'Đã xóa toàn bộ bản nháp',
                });
              }}
              onOpenAutoFill={() => setAutoFillOpen(true)}
            />

            <CommitPreviewPanel
              panelRef={commitPanelRef}
              plannedDayCount={plannedEntries.length}
              plannedCommitTotal={plannedCommitTotal}
              preview={preview}
              status={repoStatus}
              lastCreatedBatch={lastCreatedBatch}
              busy={busy || pushing}
              emailWarning={emailWarning}
              onOpenSettings={() => setSettingsOpen(true)}
              onNotify={pushToast}
              onGeneratePreview={handleGeneratePreview}
              onExecute={handleExecute}
              onUndoLastBatch={handleUndoLastBatch}
            />
          </div>

          <aside className="studio-side-col" aria-label="Bảng điều khiển Repo và Hướng dẫn">
            <RepoStatusPanel
              panelRef={repoPanelRef}
              status={repoStatus}
              account={account}
              repos={repos}
              reposLoading={reposLoading}
              busy={busy}
              pushing={pushing}
              pushJustSucceeded={pushJustSucceeded}
              syncLoading={syncLoading}
              onSetRemoteOrigin={handleSetRemoteOrigin}
              onPushRepo={handlePushRepo}
              onFetchGraph={() => handleSyncGitHub()}
              onRefreshRepos={() => void loadRepos(true)}
              onOpenSettings={() => setSettingsOpen(true)}
            />

            {guideOpen && (
              <StepGuidePanel
                steps={workflowSteps}
                activeStepId={activeStepId}
                onStepAction={handleStepAction}
                onClose={() => setGuideOpen(false)}
              />
            )}
          </aside>
        </div>

        <AutoFillModal
          open={autoFillOpen}
          defaultFromDate={grid.rangeStart}
          defaultToDate={defaultAutoFillEnd}
          onlyEmptyCells={onlyEmptyCells}
          onClose={() => setAutoFillOpen(false)}
          onApply={handleApplyAutoFill}
        />

        <SettingsDrawer
          open={settingsOpen}
          onClose={() => setSettingsOpen(false)}
          config={config}
          status={repoStatus}
          account={account}
          repos={repos}
          reposLoading={reposLoading}
          reposError={reposError}
          busy={busy || pushing}
          onSaveConfig={handleSaveConfig}
          onInitRepo={handleInitRepo}
          onUpdateAuthor={handleUpdateAuthor}
          onRefreshRepos={() => void loadRepos(true)}
        />
      </main>

      <ToastContainer toasts={toasts} onDismiss={dismissToast} />
    </>
  );
}
