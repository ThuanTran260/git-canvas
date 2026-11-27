import { useEffect, useId, useRef } from 'react';
import {
  AuthMode,
  EmailMatchEvaluation,
  GitHubAccountStatus,
  RepoStatus,
  YearOption,
} from '../types/contribution';
import { getYearOptions } from '../utils/calendar';
import { formatHiDpiAvatarUrl } from '../utils/avatar';
import { closeTopLayer } from '../utils/topLayer';
import { CheckIcon, ChevronDownIcon, GearIcon, SyncIcon } from './Icons';

export { formatHiDpiAvatarUrl } from '../utils/avatar';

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

  const avatarSrc = formatHiDpiAvatarUrl(account?.avatarUrl, 64);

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
              width="20"
              height="20"
              viewBox="0 0 20 20"
              fill="none"
              aria-hidden="true"
              focusable="false"
            >
              <rect
                x="0.75"
                y="0.75"
                width="18.5"
                height="18.5"
                rx="4.5"
                fill="#0d1117"
                stroke="#30363d"
                strokeWidth="1.25"
              />
              <rect x="3" y="3" width="4" height="4" rx="1" fill="#161b22" />
              <rect x="8" y="3" width="4" height="4" rx="1" fill="#216e39" />
              <rect x="13" y="3" width="4" height="4" rx="1" fill="#30a14e" />
              <rect x="3" y="8" width="4" height="4" rx="1" fill="#216e39" />
              <rect x="8" y="8" width="4" height="4" rx="1" fill="#40c463" />
              <rect x="13" y="8" width="4" height="4" rx="1" fill="#56d364" />
              <rect x="3" y="13" width="4" height="4" rx="1" fill="#30a14e" />
              <rect x="8" y="13" width="4" height="4" rx="1" fill="#56d364" />
              <rect x="13" y="13" width="4" height="4" rx="1" fill="#40c463" />
            </svg>
            <h1 className="app-brand-title">Contribution Filler</h1>
          </div>

          {effectiveMode === 'gh' && ghAuthenticated ? (
            <div className="account-identity" title="Đang xác thực qua GitHub CLI Keyring (local)">
              {avatarSrc ? (
                <img
                  src={avatarSrc}
                  width={24}
                  height={24}
                  alt=""
                  className="avatar-24"
                  decoding="async"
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
            <ChevronDownIcon size={12} className="caret-glyph" />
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
                {effectiveMode === 'gh' && (
                  <span className="popover-check">
                    <CheckIcon size={12} /> Đang dùng
                  </span>
                )}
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
                {effectiveMode === 'public' && (
                  <span className="popover-check">
                    <CheckIcon size={12} /> Đang dùng
                  </span>
                )}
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
                {effectiveMode === 'pat' && (
                  <span className="popover-check">
                    <CheckIcon size={12} /> Đang dùng
                  </span>
                )}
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
              <SyncIcon size={14} className={accountLoading ? 'ui-icon-spin' : undefined} />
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
            <SyncIcon size={14} className={syncLoading ? 'ui-icon-spin' : undefined} />
            <span>{syncLoading ? 'Đang tải...' : 'Fetch GitHub'}</span>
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
            <GearIcon size={14} />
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
