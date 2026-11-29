import { FormEvent, RefObject, useEffect, useId, useState } from 'react';
import { GitHubAccountStatus, GitHubRepoSummary, RepoStatus } from '../types/contribution';
import { HoldConfirmButton } from './HoldConfirmButton';
import {
  ArrowRightIcon,
  CheckIcon,
  PushIcon,
  ShieldCheckIcon,
  SyncIcon,
  WarningIcon,
} from './Icons';

export interface RepoStatusPanelProps {
  status: RepoStatus | null;
  account: GitHubAccountStatus | null;
  repos: GitHubRepoSummary[];
  reposLoading: boolean;
  busy: boolean;
  pushing: boolean;
  pushJustSucceeded: boolean;
  syncLoading: boolean;
  onSetRemoteOrigin: (remoteUrl: string) => Promise<void>;
  onPushRepo: () => Promise<void>;
  onFetchGraph: () => void;
  onRefreshRepos: () => void;
  onOpenSettings: () => void;
  panelRef?: RefObject<HTMLElement | null>;
}

/**
 * Sticky right-column card displaying Local <-> GitHub connection status,
 * safety checks, inline Origin editor, and Hold-to-Push control.
 */
export function RepoStatusPanel(props: RepoStatusPanelProps) {
  const {
    status,
    account,
    repos,
    reposLoading,
    busy,
    pushing,
    pushJustSucceeded,
    syncLoading,
    onSetRemoteOrigin,
    onPushRepo,
    onFetchGraph,
    onRefreshRepos,
    onOpenSettings,
    panelRef,
  } = props;

  const remoteInputId = useId();
  const repoPickId = useId();

  const [editingOrigin, setEditingOrigin] = useState(false);
  const [remoteInput, setRemoteInput] = useState(status?.remoteUrl ?? '');
  const [selectedQuickRepo, setSelectedQuickRepo] = useState('');
  const [originError, setOriginError] = useState<string | null>(null);

  useEffect(() => {
    setRemoteInput(status?.remoteUrl ?? '');
    setSelectedQuickRepo('');
  }, [status?.remoteUrl]);

  const branchLabel = !status
    ? '...'
    : status.isDetachedHead
      ? 'DETACHED'
      : status.branch || 'unborn';
  const remoteLabel = status?.remoteRepoLabel || (status?.remoteUrl ? 'Đã gắn Origin' : 'Chưa gắn');

  const aheadCount = status?.aheadCount ?? 0;
  const behindCount = status?.behindCount ?? 0;
  const totalCommitCount = status?.totalCommitCount ?? 0;

  let syncMetricText = 'Chưa push';
  let syncMetricTone = '';
  let syncMetricIcon = null;
  if (aheadCount > 0) {
    syncMetricText = `${aheadCount} chờ push`;
    syncMetricTone = 'is-blue';
    syncMetricIcon = <PushIcon size={13} />;
  } else if (status?.hasUpstream && aheadCount === 0 && totalCommitCount > 0) {
    syncMetricText = 'Đã đồng bộ';
    syncMetricTone = 'is-green';
    syncMetricIcon = <CheckIcon size={13} />;
  }

  let guardMetricText = 'Chưa kiểm tra';
  let guardMetricTone = '';
  let guardMetricIcon = null;
  if (status) {
    if (!status.isGitRepo) {
      guardMetricText = 'Chưa git init';
      guardMetricTone = 'is-warn';
      guardMetricIcon = <WarningIcon size={13} />;
    } else if (status.trackedFileCount > 0) {
      guardMetricText = `${status.trackedFileCount} files tracked`;
      guardMetricTone = 'is-warn';
      guardMetricIcon = <WarningIcon size={13} />;
    } else if (!status.isWorkingTreeClean) {
      guardMetricText = 'Working tree bẩn';
      guardMetricTone = 'is-warn';
      guardMetricIcon = <WarningIcon size={13} />;
    } else {
      guardMetricText = '0 files · Repo rỗng';
      guardMetricTone = 'is-green';
      guardMetricIcon = <ShieldCheckIcon size={13} />;
    }
  }

  const pushDisabled =
    busy ||
    pushing ||
    !status?.isGitRepo ||
    status.isDetachedHead ||
    status.trackedFileCount > 0 ||
    !status.isWorkingTreeClean ||
    !status.remoteUrl ||
    status.behindCount > 0 ||
    status.aheadCount === 0;

  let blockedNotice: string | null = null;
  if (status) {
    if (!status.isGitRepo) {
      blockedNotice = 'Chưa khởi tạo Git repository cục bộ. Hãy mở Cài đặt Repo để khởi tạo.';
    } else if (status.isDetachedHead) {
      blockedNotice = 'Repo đang ở trạng thái DETACHED HEAD — hãy checkout về nhánh chính trước khi Push.';
    } else if (status.trackedFileCount > 0) {
      blockedNotice = `Phát hiện ${status.trackedFileCount} file được theo dõi. Vì an toàn, chỉ cho phép Push từ repo rỗng (0 tracked files).`;
    } else if (!status.isWorkingTreeClean) {
      blockedNotice = 'Working tree đang có thay đổi chưa commit. Hãy giữ repo chuyên dụng sạch trước khi Push.';
    } else if (!status.remoteUrl) {
      blockedNotice = 'Chưa gắn Remote Origin GitHub. Hãy dán URL repo đích bên trên rồi bấm Lưu Origin.';
    } else if (behindCount > 0) {
      blockedNotice = `Nhánh local đang chậm hơn remote ${behindCount} commit. Hãy kiểm tra lại remote trước khi push.`;
    }
  }

  const showOriginEditor = Boolean(status?.isGitRepo && (editingOrigin || !status.remoteUrl));

  const handleOriginSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = remoteInput.trim();
    if (!trimmed) {
      setOriginError('Vui lòng nhập URL GitHub repository (HTTPS hoặc SSH).');
      return;
    }
    setOriginError(null);
    try {
      await onSetRemoteOrigin(trimmed);
      setEditingOrigin(false);
    } catch (err) {
      setOriginError(err instanceof Error ? err.message : 'Không thể lưu Remote Origin.');
    }
  };

  const pushLabel = aheadCount > 0 ? `Giữ để Push (${aheadCount})` : 'Không có commit mới để Push';
  const morphState = pushing ? 'pushing' : pushJustSucceeded ? 'success' : 'idle';

  return (
    <section
      ref={panelRef}
      tabIndex={-1}
      className="panel-card repo-status-panel"
      aria-label="Trạng thái Repo & Push"
    >
      <div className="panel-title-row repo-panel-header">
        <h2 className="panel-title">Trạng thái Repo &amp; Push</h2>
        {status?.isGitRepo && (
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy || pushing}
            onClick={() => {
              setOriginError(null);
              if (!editingOrigin) {
                setRemoteInput(status.remoteUrl ?? '');
              }
              setEditingOrigin((prev) => !prev);
            }}
          >
            {editingOrigin && status.remoteUrl
              ? 'Đóng'
              : status.remoteUrl
                ? 'Đổi Origin'
                : 'Gắn Origin'}
          </button>
        )}
      </div>

      <div className="repo-conn-diagram" aria-label="Kết nối Local và GitHub">
        <span className="conn-node conn-node-local" title={status?.repoPath || undefined}>
          Local: <strong>{branchLabel}</strong>
        </span>
        <span className="conn-arrow" aria-hidden="true">
          <ArrowRightIcon size={13} />
        </span>
        <span
          className={`conn-node ${status?.remoteUrl ? 'conn-node-remote' : 'conn-node-missing'}`}
          title={status?.remoteUrl ?? 'Chưa cấu hình remote origin'}
        >
          GitHub: <strong>{remoteLabel}</strong>
        </span>
      </div>

      <div className="repo-metrics-grid">
        <div className="repo-metric-box">
          <span className="repo-metric-label">Commits</span>
          <strong className="repo-metric-value">{totalCommitCount}</strong>
        </div>
        <div className={`repo-metric-box ${syncMetricTone}`}>
          <span className="repo-metric-label">Remote Sync</span>
          <strong className="repo-metric-value">
            {syncMetricIcon}
            {syncMetricText}
          </strong>
        </div>
        <div className={`repo-metric-box ${guardMetricTone}`}>
          <span className="repo-metric-label">Bảo vệ</span>
          <strong className="repo-metric-value">
            {guardMetricIcon}
            {guardMetricText}
          </strong>
        </div>
      </div>

      {showOriginEditor && (
        <form className="origin-editor" onSubmit={(e) => void handleOriginSubmit(e)}>
          <div className="origin-editor-header">
            <label htmlFor={remoteInputId} className="origin-editor-label">
              Remote Origin URL (HTTPS / SSH)
            </label>
            {account?.authenticated && (
              <button
                type="button"
                className="btn-link-inline"
                disabled={reposLoading}
                onClick={onRefreshRepos}
              >
                <SyncIcon size={12} className={reposLoading ? 'ui-icon-spin' : undefined} />
                <span>{reposLoading ? 'Đang tải repo...' : 'Tải lại DS repo'}</span>
              </button>
            )}
          </div>

          {account?.authenticated && repos.length > 0 && (
            <div className="origin-quick-pick">
              <label htmlFor={repoPickId} className="visually-hidden">
                Chọn nhanh repository từ GitHub CLI
              </label>
              <select
                id={repoPickId}
                className="compact-select origin-repo-select"
                value={selectedQuickRepo}
                onChange={(e) => {
                  const url = e.target.value;
                  setSelectedQuickRepo(url);
                  if (url) {
                    setRemoteInput(url);
                    setOriginError(null);
                  }
                }}
              >
                <option value="">-- Chọn nhanh repo của @{account.login} --</option>
                {repos.map((repo) => (
                  <option key={repo.fullName} value={repo.cloneUrl}>
                    {repo.fullName} ({repo.private ? 'Private' : 'Public'})
                  </option>
                ))}
              </select>
            </div>
          )}

          <div className="origin-input-row">
            <input
              id={remoteInputId}
              type="text"
              className="mono origin-url-input"
              placeholder="https://github.com/user/Dump-repo.git"
              value={remoteInput}
              onChange={(e) => {
                setRemoteInput(e.target.value);
                if (selectedQuickRepo) setSelectedQuickRepo('');
                if (originError) setOriginError(null);
              }}
            />
            <button
              type="submit"
              className="btn btn-sm btn-primary"
              disabled={busy || pushing || !remoteInput.trim()}
            >
              Lưu Origin
            </button>
          </div>

          {originError && (
            <div className="alert alert-error origin-error" role="alert">
              {originError}
            </div>
          )}
        </form>
      )}

      {blockedNotice && (
        <div className="alert alert-warning repo-blocked-notice">
          <div className="alert-icon-row">
            <WarningIcon size={14} />
            <span>{blockedNotice}</span>
          </div>
          {!status?.isGitRepo && (
            <button
              type="button"
              className="btn btn-sm"
              style={{ marginTop: 6 }}
              onClick={onOpenSettings}
            >
              Mở Cài đặt Repo
            </button>
          )}
        </div>
      )}

      <div className="push-action-area">
        <HoldConfirmButton
          label={pushLabel}
          holdingLabel="Đang giữ để Push..."
          className="btn-primary repo-push-hold-btn"
          disabled={pushDisabled}
          title={
            pushDisabled
              ? blockedNotice || 'Chưa có commit mới để push lên GitHub'
              : `Nhấn giữ để push ${aheadCount} commit lên ${remoteLabel}`
          }
          onConfirm={() => void onPushRepo()}
        />

        <div className="push-state-morph" data-state={morphState} aria-live="polite">
          {pushing && (
            <div key="pushing" className="push-state-morph-inner push-feedback is-pushing">
              <span className="inline-spinner" aria-hidden="true" />
              <span>Đang push lên GitHub...</span>
            </div>
          )}
          {!pushing && pushJustSucceeded && (
            <div key="success" className="push-state-morph-inner push-feedback is-success">
              <div className="alert-icon-row">
                <CheckIcon size={14} />
                <span>Đã push thành công (chờ 1–5 phút để GitHub cập nhật)</span>
              </div>
              <button
                type="button"
                className="btn btn-sm"
                disabled={syncLoading}
                onClick={onFetchGraph}
              >
                <SyncIcon size={13} className={syncLoading ? 'ui-icon-spin' : undefined} />
                <span>{syncLoading ? 'Đang tải...' : 'Fetch lại biểu đồ GitHub'}</span>
              </button>
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
