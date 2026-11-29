import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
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
import {
  applyBrush,
  autoFillChangedNothing,
  bootFetchRequest,
  contributionLockFrom,
  createVersionGuard,
  draftFrom,
  draftsEqual,
  isStatusUnconfirmed,
  keepForRepo,
  paintCell,
  previewInputKeyFrom,
  recoverFailedMutation,
  settleStartupPart,
  startupIdentity,
  visiblePlanFrom,
} from './utils/draft';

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

interface ConfigResponse {
  config: ToolConfig;
  status: RepoStatus;
}

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : 'Thao tác thất bại.';
}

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
  const [reposGuard] = useState(createVersionGuard);

  const [configLoaded, setConfigLoaded] = useState(false);
  const [loadErrors, setLoadErrors] = useState<{ config: string | null; account: string | null }>({
    config: null,
    account: null,
  });
  const loadedConfigRef = useRef<ConfigResponse | null>(null);
  const loadedAccountRef = useRef<GitHubAccountStatus | null>(null);
  // Set once the user picks an auth mode, username or token
  const identityTouchedRef = useRef(false);
  // Set once the user touches anything that selects which contributions to show
  const userInteractedRef = useRef(false);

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
  const strokeSnapshotRef = useRef<Record<string, number> | null>(null);
  const [previewGuard] = useState(createVersionGuard);

  const [autoFillOpen, setAutoFillOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [guideOpen, setGuideOpen] = useState(true);
  const [preview, setPreview] = useState<PreviewResponse | null>(null);
  const [createdBatch, setCreatedBatch] = useState<{
    repoPath: string;
    batch: BatchRecord;
  } | null>(null);
  const lastCreatedBatch = createdBatch?.batch ?? null;
  // Status that was on screen when an execute or undo got lost in transit
  const [staleStatus, setStaleStatus] = useState<RepoStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [pushing, setPushing] = useState(false);
  const [pushJustSucceeded, setPushJustSucceeded] = useState(false);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const busyRef = useRef(busy);
  busyRef.current = busy;
  const pushingRef = useRef(pushing);
  pushingRef.current = pushing;
  const repoStatusRef = useRef(repoStatus);
  repoStatusRef.current = repoStatus;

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
      persistUsername?: boolean;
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
            persistUsername: params.persistUsername,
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

  // Boot and "Thử lại": load whatever is still missing, then auto-fetch the contribution graph
  const loadStartupData = useCallback(
    async (isCancelled: () => boolean = () => false) => {
      setAccountLoading(true);
      setLoadErrors({ config: null, account: null });
      const [configResult, accountResult] = await Promise.allSettled([
        loadedConfigRef.current
          ? Promise.resolve(null)
          : apiJson<ConfigResponse>('/api/repo/config'),
        loadedAccountRef.current
          ? Promise.resolve(null)
          : apiJson<GitHubAccountStatus>('/api/github/account'),
      ]);
      if (isCancelled()) return;

      // A slower overlapping load must neither overwrite nor report on already loaded data
      const configPart = settleStartupPart(configResult, loadedConfigRef.current !== null);
      const accountPart = settleStartupPart(accountResult, loadedAccountRef.current !== null);
      const configRes = configPart.value;
      const accountRes = accountPart.value;

      if (configRes) {
        loadedConfigRef.current = configRes;
        setConfig(configRes.config);
        setRepoStatus(configRes.status);
        setConfigLoaded(true);
      }
      if (accountRes) {
        loadedAccountRef.current = accountRes;
        setAccount(accountRes);
      }
      setAccountLoading(false);

      const errors = {
        config: configPart.failure
          ? `Không tải được cấu hình repo: ${errorText(configPart.failure.reason)}`
          : null,
        account: accountPart.failure
          ? `Không kiểm tra được tài khoản gh: ${errorText(accountPart.failure.reason)}`
          : null,
      };
      setLoadErrors(errors);
      for (const description of [errors.config, errors.account]) {
        if (description) {
          pushToast({ tone: 'error', title: 'Lỗi tải dữ liệu khởi động', description });
        }
      }

      const identity = startupIdentity({
        identityTouched: identityTouchedRef.current,
        savedUsername: loadedConfigRef.current?.config.githubUsername ?? '',
        freshAccount: accountRes,
        knownAccount: loadedAccountRef.current,
      });
      if (identity.authMode) setAuthMode(identity.authMode);
      if (identity.username) setUsername(identity.username);

      // Never overwrite a choice the user made while we were still loading
      const bootFetch = bootFetchRequest(accountRes, userInteractedRef.current);
      if (bootFetch) {
        await fetchAndSetContributions(bootFetch);
      }
    },
    [fetchAndSetContributions, pushToast]
  );

  useEffect(() => {
    let cancelled = false;
    void loadStartupData(() => cancelled);
    return () => {
      cancelled = true;
    };
  }, [loadStartupData]);

  // Commits or file edits made outside the app show up when the window regains focus
  useEffect(() => {
    const isIdle = () => !busyRef.current && !pushingRef.current;
    const refreshStatus = async () => {
      const before = repoStatusRef.current;
      if (!before || !isIdle()) return;
      try {
        const res = await apiJson<{ status: RepoStatus }>('/api/repo/status');
        // Drop the reply if an operation replaced the status in the meantime
        if (repoStatusRef.current === before && isIdle()) {
          setRepoStatus(res.status);
        }
      } catch {
        // Background refresh only: the next user action reports real errors
      }
    };
    const onFocus = () => void refreshStatus();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, []);

  const loadRepos = useCallback(async (forceRefresh = false) => {
    reposGuard.invalidate();
    const isCurrent = reposGuard.capture();
    setReposLoading(true);
    setReposError(null);
    try {
      const url = forceRefresh ? '/api/github/repos?refresh=1' : '/api/github/repos';
      const data = await apiJson<{ repos: GitHubRepoSummary[] }>(url);
      if (!isCurrent()) return;
      setRepos(Array.isArray(data.repos) ? data.repos : []);
    } catch (err) {
      if (!isCurrent()) return;
      setReposError(
        err instanceof Error ? err.message : 'Không thể tải danh sách repository từ gh CLI.'
      );
    } finally {
      if (isCurrent()) {
        setReposLoading(false);
      }
    }
  }, [reposGuard]);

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
    userInteractedRef.current = true;
    setAccountLoading(true);
    try {
      const nextAccount = await apiJson<GitHubAccountStatus>('/api/github/account?refresh=1');
      loadedAccountRef.current = nextAccount;
      setAccount(nextAccount);
      setLoadErrors((prev) => ({ ...prev, account: null }));
      // Repositories of the previous account must not survive or arrive late
      reposGuard.invalidate();
      setRepos([]);
      setReposError(null);
      setReposLoading(false);
      reposLoadedRef.current = nextAccount.authenticated;
      if (nextAccount.authenticated) {
        void loadRepos(true);
      }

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
  }, [authMode, loadRepos, pushToast, reposGuard, username]);

  const handleAuthModeChange = useCallback(
    (nextMode: AuthMode) => {
      identityTouchedRef.current = true;
      userInteractedRef.current = true;
      setAuthMode(nextMode);
      if (nextMode === 'gh' && account?.authenticated && account.login && !username.trim()) {
        setUsername(account.login);
      }
    },
    [account?.authenticated, account?.login, username]
  );

  const effectiveAuthMode: AuthMode =
    authMode === 'gh' && !(account?.authenticated && account.login) ? 'public' : authMode;

  const effectiveUsername =
    effectiveAuthMode === 'gh' && account?.login
      ? account.login
      : username.trim();

  // Contribution data only counts when it belongs to the selected username and year
  const { matchedSync, lockUnverified, fetchedDays, lockedDates } = useMemo(
    () => contributionLockFrom(syncResult, effectiveUsername, year, onlyEmptyCells),
    [syncResult, effectiveUsername, year, onlyEmptyCells]
  );

  const plannedEntries = useMemo(
    () => visiblePlanFrom(draftCounts, lockedDates, year),
    [draftCounts, lockedDates, year]
  );

  const grid = useMemo(
    () =>
      buildCalendarGrid({
        year,
        fetchedDays,
        draftCounts: draftFrom(plannedEntries),
        onlyEmptyCells,
      }),
    [year, fetchedDays, plannedEntries, onlyEmptyCells]
  );

  const plannedCommitTotal = useMemo(
    () => plannedEntries.reduce((sum, item) => sum + item.count, 0),
    [plannedEntries]
  );

  // Any change to what a preview was built from discards it, including one still in flight
  const previewInputKey = previewInputKeyFrom({
    entries: plannedEntries,
    startHour: config.startHour,
    endHour: config.endHour,
    messageTemplates: config.messageTemplates,
    repoPath: config.repoPath,
    lockUnverified,
  });

  useLayoutEffect(() => {
    previewGuard.invalidate();
    setPreview(null);
  }, [previewGuard, previewInputKey]);

  useLayoutEffect(() => {
    setCreatedBatch((current) => keepForRepo(current, config.repoPath));
  }, [config.repoPath]);

  const warnLockUnverified = useCallback(() => {
    pushToast({
      tone: 'warning',
      title: 'Chưa có dữ liệu GitHub để khóa ô đã có contribution',
      description: `Hãy bấm Fetch GitHub cho đúng username và năm đang chọn (${
        year === 'last-year' ? 'Last year' : year
      }), hoặc tắt "Chỉ tô ô trống" nếu chấp nhận tô cả ngày đã có contribution.`,
    });
  }, [pushToast, year]);

  const pushDraftSnapshot = useCallback((next: Record<string, number>) => {
    const previous = draftCountsRef.current;
    if (draftsEqual(previous, next)) return;
    setDraftHistory((prev) => [...prev.slice(-24), previous]);
    draftCountsRef.current = next;
    setDraftCounts(next);
  }, []);

  // Stroke-batched undo: snapshot taken at stroke start, saved once the stroke changes a cell
  const handlePaintStrokeStart = useCallback(() => {
    strokeSnapshotRef.current = draftCountsRef.current;
  }, []);

  const handlePaintCell = useCallback(
    (date: string) => {
      const current = draftCountsRef.current;
      const next = paintCell(current, date, brushCount, busyRef.current);
      if (next === current) return;

      const snapshot = strokeSnapshotRef.current;
      if (snapshot) {
        strokeSnapshotRef.current = null;
        setDraftHistory((prev) => [...prev.slice(-24), snapshot]);
      }
      draftCountsRef.current = next;
      setDraftCounts((prev) => applyBrush(prev, date, brushCount));
    },
    [brushCount]
  );

  const handleUsernameChange = useCallback((value: string) => {
    identityTouchedRef.current = true;
    userInteractedRef.current = true;
    setUsername(value);
  }, []);

  const handleTokenChange = useCallback((value: string) => {
    identityTouchedRef.current = true;
    userInteractedRef.current = true;
    setToken(value);
  }, []);

  const handleSyncGitHub = useCallback(
    (targetYear: YearOption = year) => {
      userInteractedRef.current = true;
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
      userInteractedRef.current = true;
      setYear(nextYear);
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
      if (busyRef.current) return;
      if (lockUnverified) {
        warnLockUnverified();
        return;
      }
      const current = draftCountsRef.current;
      const next = generateAutoFillDraft({
        config: afConfig,
        fetchedDays,
        currentDraft: current,
        onlyEmptyCells,
      });
      if (autoFillChangedNothing(current, next, lockedDates, year)) {
        pushToast({ tone: 'info', title: 'Không có ô nào thay đổi.' });
        return;
      }
      pushDraftSnapshot(next);
      pushToast({
        tone: 'info',
        title: 'Đã áp dụng Auto-fill lên bản nháp',
        description: 'Bạn có thể chỉnh sửa thêm hoặc nhấn Hoàn tác nét vẽ.',
      });
    },
    [
      fetchedDays,
      lockUnverified,
      lockedDates,
      onlyEmptyCells,
      pushDraftSnapshot,
      pushToast,
      warnLockUnverified,
      year,
    ]
  );

  const handleOpenAutoFill = useCallback(() => {
    if (busyRef.current) return;
    if (lockUnverified) {
      warnLockUnverified();
      return;
    }
    setAutoFillOpen(true);
  }, [lockUnverified, warnLockUnverified]);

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
    if (lockUnverified) {
      warnLockUnverified();
      return;
    }
    const isCurrent = previewGuard.capture();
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
      if (!isCurrent()) {
        pushToast({
          tone: 'info',
          title: 'Bản nháp đã thay đổi',
          description: 'Preview vừa tính đã cũ nên bị bỏ qua. Hãy tạo lại Dry-run Preview.',
        });
        return;
      }
      setPreview(res);
    } finally {
      setBusy(false);
    }
  }, [
    config.endHour,
    config.messageTemplates,
    config.startHour,
    lockUnverified,
    plannedEntries,
    previewGuard,
    pushToast,
    warnLockUnverified,
  ]);

  const reloadStatus = useCallback(async () => {
    const res = await apiJson<{ status: RepoStatus }>('/api/repo/status');
    setRepoStatus(res.status);
  }, []);

  const recoverMutation = useCallback(
    (error: unknown) =>
      recoverFailedMutation(error, {
        clearPreview: () => setPreview(null),
        markStatusUnconfirmed: () => setStaleStatus(repoStatusRef.current),
        reloadStatus,
      }),
    [reloadStatus]
  );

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
        setCreatedBatch({ repoPath: config.repoPath, batch: res.batch });
        setPushJustSucceeded(false);
        setDraftCounts({});
        setDraftHistory([]);
        setPreview(null);
      } catch (err) {
        // Stays busy until the status is reloaded, so the action cannot be repeated blindly
        await recoverMutation(err);
        throw err;
      } finally {
        setBusy(false);
      }
    },
    [config.repoPath, preview, recoverMutation]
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
      setCreatedBatch(null);
      setPushJustSucceeded(false);
    } catch (err) {
      await recoverMutation(err);
      throw err;
    } finally {
      setBusy(false);
    }
  }, [config.repoPath, recoverMutation]);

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

    const step1Done = Boolean(matchedSync);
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
        subtitle: matchedSync
          ? `@${matchedSync.username} (${matchedSync.totalContributions.toLocaleString()})`
          : 'Fetch biểu đồ hiện tại',
        state: stateOf(1),
        badge: matchedSync ? `@${matchedSync.username}` : undefined,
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
    matchedSync,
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
          handleOpenAutoFill();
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
      handleOpenAutoFill,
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
          onUsernameChange={handleUsernameChange}
          token={token}
          onTokenChange={handleTokenChange}
          year={year}
          onYearChange={handleYearChange}
          syncLoading={syncLoading}
          onSync={() => handleSyncGitHub()}
          repoStatus={repoStatus}
          emailMatch={emailMatch}
          onOpenSettings={() => setSettingsOpen(true)}
        />

        {(loadErrors.config || loadErrors.account) && (
          <div className="alert alert-error alert-with-action" role="alert">
            <span>{[loadErrors.config, loadErrors.account].filter(Boolean).join(' · ')}</span>
            <button
              type="button"
              className="btn btn-sm"
              disabled={accountLoading}
              onClick={() => void loadStartupData()}
            >
              Thử lại
            </button>
          </div>
        )}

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
              syncedTotalContributions={matchedSync?.totalContributions ?? null}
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
              disabled={busy}
              onUndoDraft={() => {
                const prev = draftHistory[draftHistory.length - 1];
                if (!prev) return;
                setDraftHistory((h) => h.slice(0, -1));
                setDraftCounts(prev);
              }}
              onClearDraft={() => {
                pushDraftSnapshot({});
                pushToast({
                  tone: 'info',
                  title: 'Đã xóa toàn bộ bản nháp',
                });
              }}
              onOpenAutoFill={handleOpenAutoFill}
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
              statusUnconfirmed={isStatusUnconfirmed(staleStatus, repoStatus)}
              onReloadStatus={reloadStatus}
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
          configLoaded={configLoaded}
          onRetryLoad={() => void loadStartupData()}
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
