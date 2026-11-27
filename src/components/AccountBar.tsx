import { useEffect, useId, useRef } from 'react';
import {
  AuthMode,
  EmailMatchEvaluation,
  GitHubAccountStatus,
  RepoStatus,
  YearOption,
} from '../types/contribution';
import { getYearOptions } from '../utils/calendar';
import { closeTopLayer } from '../utils/topLayer';

export interface AccountBarProps {
  authMode: AuthMode;
  onAuthModeChange: (mode: AuthMode) => void;
  account: GitHubAccountStatus | null;
  accountLoading: boolean;
  onRefreshAccount: () => void;
  username: string;
  onUsernameChange: (val: string) => void;
  token: string;
  onTokenChange: (val: string) => void;
  year: YearOption;
  onYearChange: (val: YearOption) => void;
  syncLoading: boolean;
  onSync: () => void;
  repoStatus: RepoStatus | null;
  emailMatch: EmailMatchEvaluation;
  onOpenSettings: () => void;
}

const AUTH_MODE_LABELS: Record<AuthMode, string> = {
  gh: 'gh Keyring',
  public: 'Public',
  pat: 'PAT (RAM)',
};

/**
 * Single-row compact top bar keeping GitHub identity/source, year selector,
 * and Repo Settings status accessible without pushing the contribution graph down.
 */
export function AccountBar(props: AccountBarProps) {
  const {
    authMode,
    onAuthModeChange,
    account,
    accountLoading,
    onRefreshAccount,
    username,
    onUsernameChange,
    token,
    onTokenChange,
    year,
    onYearChange,
    syncLoading,
    onSync,
    repoStatus,
    emailMatch,
    onOpenSettings,
  } = props;

  const popoverId = useId();
  const usernameId = useId();
  const patId = useId();
  const yearId = useId();
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);

  const yearOptions = getYearOptions();
  const ghAuthenticated = Boolean(account?.authenticated && account?.login);
  const effectiveMode: AuthMode = authMode === 'gh' && !ghAuthenticated ? 'public' : authMode;

  const repoReady = Boolean(
    repoStatus?.isGitRepo &&
      !repoStatus?.isDetachedHead &&
      repoStatus?.authorName &&
      repoStatus?.authorEmail
  );
  const isRepoHealthy =
    repoReady && (emailMatch.status === 'matched' || emailMatch.status === 'noreply-matched');

  const effectiveUsername =
    effectiveMode === 'gh' && ghAuthenticated
      ? account?.login || ''
      : username.trim();

  const canFetch =
    !syncLoading &&
    Boolean(effectiveUsername) &&
    (effectiveMode !== 'pat' || Boolean(token.trim()));

  // Fallback anchor positioning for browsers without CSS Anchor Positioning (`position-area`)
  useEffect(() => {
    const popoverEl = popoverRef.current;
    if (!popoverEl) return;

    const handleBeforeToggle = (event: Event) => {
      const toggleEvent = event as Event & { newState?: string };
      if (toggleEvent.newState !== 'open') return;
      if (typeof CSS !== 'undefined' && CSS.supports?.('position-area: block-end')) return;

      const triggerEl = triggerRef.current;
      if (!triggerEl) return;

      const rect = triggerEl.getBoundingClientRect();
      const maxLeft = Math.max(12, window.innerWidth - 270);
      const left = Math.min(Math.max(12, rect.left), maxLeft);
      const top = Math.min(rect.bottom + 6, Math.max(12, window.innerHeight - 220));

      popoverEl.style.inset = 'auto';
      popoverEl.style.margin = '0';
      popoverEl.style.top = `${top}px`;
      popoverEl.style.left = `${left}px`;
    };

    popoverEl.addEventListener('beforetoggle', handleBeforeToggle);
    return () => {
      popoverEl.removeEventListener('beforetoggle', handleBeforeToggle);
    };
  }, []);

  const handleSelectMode = (mode: AuthMode) => {
    onAuthModeChange(mode);
    if (popoverRef.current) {
      void closeTopLayer(popoverRef.current);
    }
  };

  return (
    <header className="account-bar-wrap">
      <form
        className="account-bar"
        aria-label="Thanh tài khoản và đồng bộ GitHub"
        onSubmit={(e) => {
          e.preventDefault();
          if (canFetch) {
            onSync();
          }
        }}
      >
        <div className="account-bar-left">
          <div className="brand-badge">
            <svg
              className="brand-icon"
              width="16"
              height="16"
              viewBox="0 0 16 16"
              aria-hidden="true"
            >
              <rect x="1" y="1" width="6" height="6" rx="1.5" fill="var(--level-2)" />
              <rect x="9" y="1" width="6" height="6" rx="1.5" fill="var(--level-4)" />
              <rect x="1" y="9" width="6" height="6" rx="1.5" fill="var(--level-1)" />
              <rect x="9" y="9" width="6" height="6" rx="1.5" fill="var(--level-3)" />
            </svg>
            <h1 className="app-brand-title">Contribution Filler</h1>
          </div>

          {effectiveMode === 'gh' && ghAuthenticated ? (
            <div className="account-identity" title="Đang xác thực qua GitHub CLI Keyring (local)">
              {account?.avatarUrl ? (
                <img
                  src={account.avatarUrl}
                  width={24}
                  height={24}
                  alt=""
                  className="avatar-24"
                />
              ) : (
                <span className="avatar-24 avatar-fallback" aria-hidden="true">
                  {(account?.login?.[0] ?? 'G').toUpperCase()}
                </span>
              )}
              <span className="account-login">@{account?.login}</span>
              <span className="source-badge">gh Keyring</span>
            </div>
          ) : (
            <div className="account-inline-inputs">
              <label htmlFor={usernameId} className="visually-hidden">
                GitHub username
              </label>
              <input
                id={usernameId}
                type="text"
                className="compact-input"
                placeholder="GitHub username"
                value={username}
                onChange={(e) => onUsernameChange(e.target.value)}
                autoComplete="username"
              />

              {effectiveMode === 'pat' && (
                <>
                  <label htmlFor={patId} className="visually-hidden">
                    PAT (session RAM)
                  </label>
                  <input
                    id={patId}
                    type="password"
                    className="compact-input compact-input-pat"
                    placeholder="PAT (session RAM)"
                    value={token}
                    onChange={(e) => onTokenChange(e.target.value)}
                    autoComplete="off"
                  />
                </>
              )}
            </div>
          )}
        </div>

        <div className="account-bar-right">
          <button
            ref={triggerRef}
            type="button"
            popoverTarget={popoverId}
            className="btn btn-sm source-trigger-btn"
          >
            <span>Nguồn: {AUTH_MODE_LABELS[effectiveMode]}</span>
            <span className="caret-glyph" aria-hidden="true">
              ▾
            </span>
          </button>

          <div ref={popoverRef} id={popoverId} popover="auto" className="anchored-popover">
            <div className="popover-section-title">Nguồn dữ liệu GitHub</div>

            <button
              type="button"
              className={`popover-option ${effectiveMode === 'gh' ? 'is-selected' : ''}`}
              disabled={!ghAuthenticated}
              onClick={() => handleSelectMode('gh')}
            >
              <span className="popover-option-main">
                <span>gh Keyring</span>
                {effectiveMode === 'gh' && <span className="popover-check">Đang dùng</span>}
              </span>
              <span className="popover-option-sub">
                {ghAuthenticated
                  ? `Đã đăng nhập @${account?.login} (gồm Private)`
                  : account?.ghInstalled === false
                    ? 'Chưa cài GitHub CLI (gh)'
                    : 'Chưa đăng nhập gh auth login'}
              </span>
            </button>

            <button
              type="button"
              className={`popover-option ${effectiveMode === 'public' ? 'is-selected' : ''}`}
              onClick={() => handleSelectMode('public')}
            >
              <span className="popover-option-main">
                <span>Public Calendar</span>
                {effectiveMode === 'public' && <span className="popover-check">Đang dùng</span>}
              </span>
              <span className="popover-option-sub">Đọc trang public không cần token</span>
            </button>

            <button
              type="button"
              className={`popover-option ${effectiveMode === 'pat' ? 'is-selected' : ''}`}
              onClick={() => handleSelectMode('pat')}
            >
              <span className="popover-option-main">
                <span>PAT (Session RAM)</span>
                {effectiveMode === 'pat' && <span className="popover-check">Đang dùng</span>}
              </span>
              <span className="popover-option-sub">Chỉ giữ token trong RAM phiên hiện tại</span>
            </button>

            <div className="popover-divider" />

            <button
              type="button"
              className="popover-option popover-refresh-btn"
              disabled={accountLoading}
              onClick={onRefreshAccount}
            >
              <span>{accountLoading ? 'Đang kiểm tra gh...' : 'Làm mới trạng thái gh'}</span>
            </button>
          </div>

          <label htmlFor={yearId} className="visually-hidden">
            Phạm vi năm
          </label>
          <select
            id={yearId}
            className="compact-select"
            value={year}
            onChange={(e) => onYearChange(e.target.value)}
          >
            {yearOptions.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>

          <button type="submit" className="btn btn-sm btn-primary" disabled={!canFetch}>
            {syncLoading ? 'Đang tải...' : 'Fetch GitHub'}
          </button>

          <button
            type="button"
            className="btn btn-sm settings-trigger-btn"
            onClick={onOpenSettings}
            title={
              isRepoHealthy
                ? 'Repository & email đã sẵn sàng'
                : !repoReady
                  ? 'Cần gắn/khởi tạo Git repo hoặc cấu hình Author'
                  : emailMatch.hint
            }
          >
            <span
              className={`status-dot ${isRepoHealthy ? 'is-ok' : 'is-warn'}`}
              aria-hidden="true"
            />
            <span>Cài đặt Repo</span>
            <span className="visually-hidden">
              ({isRepoHealthy ? 'Sẵn sàng' : 'Cần kiểm tra cấu hình'})
            </span>
          </button>
        </div>
      </form>
    </header>
  );
}
