import { useEffect, useId, useRef, useState } from 'react';
import {
  EmailMatchEvaluation,
  GitHubAccountStatus,
  GitHubRepoSummary,
  RepoStatus,
  ToolConfig,
} from '../types/contribution';
import { closeTopLayer } from '../utils/topLayer';
import {
  CheckIcon,
  CloseIcon,
  CopyIcon,
  ErrorIcon,
  FolderIcon,
  SyncIcon,
  WarningIcon,
} from './Icons';

export function evaluateEmailMatch(
  authorEmail: string,
  account: GitHubAccountStatus | null
): EmailMatchEvaluation {
  const trimmed = authorEmail.trim();
  const normalized = trimmed.toLowerCase();
  const suggestedNoreply = account?.noreplyEmail ?? null;

  if (!normalized) {
    return {
      status: 'unknown',
      matchedEmail: null,
      suggestedNoreply,
      hint: 'Chưa cấu hình Git Author Email cục bộ cho repository.',
    };
  }

  if (!account || !account.authenticated) {
    return {
      status: 'unknown',
      matchedEmail: null,
      suggestedNoreply,
      hint: 'Chưa đăng nhập GitHub CLI (gh) nên chưa thể tự động đối chiếu email.',
    };
  }

  const verifiedMatch = account.verifiedEmails.find(
    (email) => email.trim().toLowerCase() === normalized
  );
  if (verifiedMatch) {
    return {
      status: 'matched',
      matchedEmail: verifiedMatch,
      suggestedNoreply,
      hint: `Khớp email đã xác minh trên GitHub (${verifiedMatch}).`,
    };
  }

  if (account.noreplyEmail && account.noreplyEmail.trim().toLowerCase() === normalized) {
    return {
      status: 'noreply-matched',
      matchedEmail: account.noreplyEmail,
      suggestedNoreply,
      hint: `Đang dùng GitHub Noreply Email hợp lệ (${account.noreplyEmail}).`,
    };
  }

  if (account.verifiedEmails.length > 0) {
    return {
      status: 'mismatch',
      matchedEmail: null,
      suggestedNoreply,
      hint: `Email "${trimmed}" không khớp email đã xác minh của @${account.login}. Commit sẽ không hiện ô xanh trên GitHub.`,
    };
  }

  return {
    status: 'unknown',
    matchedEmail: null,
    suggestedNoreply,
    hint: account.emailScopeMissing
      ? 'GitHub CLI thiếu quyền user:email để đọc danh sách email. Bạn có thể áp dụng GitHub Noreply Email hoặc cấp thêm scope.'
      : 'Chưa có danh sách email xác minh để đối chiếu; khuyến nghị dùng GitHub Noreply Email.',
  };
}

export interface SettingsDrawerProps {
  open: boolean;
  onClose: () => void;
  config: ToolConfig;
  status: RepoStatus | null;
  account: GitHubAccountStatus | null;
  repos: GitHubRepoSummary[];
  reposLoading: boolean;
  reposError: string | null;
  busy: boolean;
  onSaveConfig: (next: Partial<ToolConfig>) => Promise<void>;
  onInitRepo: (repoPath: string) => Promise<void>;
  onUpdateAuthor: (name: string, email: string) => Promise<void>;
  onRefreshRepos: () => void;
}

/**
 * Right-side modal drawer housing single-repo configuration, Git Author vs GitHub
 * email verification, quick remote helper, and commit window/template settings.
 */
export function SettingsDrawer(props: SettingsDrawerProps) {
  const {
    open,
    onClose,
    config,
    status,
    account,
    repos,
    reposLoading,
    reposError,
    busy,
    onSaveConfig,
    onInitRepo,
    onUpdateAuthor,
    onRefreshRepos,
  } = props;

  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const titleId = useId();
  const repoPathId = useId();
  const gitNameId = useId();
  const gitEmailId = useId();
  const startHourId = useId();
  const endHourId = useId();
  const templatesId = useId();

  const [repoPath, setRepoPath] = useState(config.repoPath);
  const [authorName, setAuthorName] = useState(status?.authorName ?? '');
  const [authorEmail, setAuthorEmail] = useState(status?.authorEmail ?? '');
  const [startHour, setStartHour] = useState(config.startHour);
  const [endHour, setEndHour] = useState(config.endHour);
  const [templatesText, setTemplatesText] = useState(config.messageTemplates.join('\n'));
  const [feedback, setFeedback] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [pickingFolder, setPickingFolder] = useState(false);

  useEffect(() => {
    setRepoPath(config.repoPath);
    setStartHour(config.startHour);
    setEndHour(config.endHour);
    setTemplatesText(config.messageTemplates.join('\n'));
  }, [config]);

  useEffect(() => {
    if (status) {
      setAuthorName(status.authorName);
      setAuthorEmail(status.authorEmail);
    }
  }, [status]);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;

    if (open && !dialog.open) {
      setFeedback(null);
      setError(null);
      dialog.showModal();
    } else if (!open && dialog.open) {
      void closeTopLayer(dialog);
    }
  }, [open]);

  // Fallback light-dismiss for browsers lacking native <dialog closedby="any">
  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog || 'closedBy' in HTMLDialogElement.prototype) return;

    const isOutside = (e: PointerEvent) => {
      const r = dialog.getBoundingClientRect();
      return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
    };

    let pressedOutside = false;
    const onDown = (e: PointerEvent) => {
      pressedOutside = e.button === 0 && isOutside(e);
    };
    const onUp = (e: PointerEvent) => {
      if (pressedOutside && isOutside(e)) {
        void closeTopLayer(dialog);
      }
      pressedOutside = false;
    };

    dialog.addEventListener('pointerdown', onDown);
    dialog.addEventListener('pointerup', onUp);
    return () => {
      dialog.removeEventListener('pointerdown', onDown);
      dialog.removeEventListener('pointerup', onUp);
    };
  }, []);

  const requestClose = () => {
    const dialog = dialogRef.current;
    if (dialog?.open) {
      void closeTopLayer(dialog);
    } else {
      onClose();
    }
  };

  const runAction = async (fn: () => Promise<void>, successMsg: string) => {
    setError(null);
    setFeedback(null);
    try {
      await fn();
      setFeedback(successMsg);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Thao tác thất bại.');
    }
  };

  const copyCommand = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      window.setTimeout(() => {
        setCopiedKey((current) => (current === key ? null : current));
      }, 1800);
    } catch {
      setError('Không thể truy cập clipboard tự động. Vui lòng copy thủ công.');
    }
  };

  const emailEval = evaluateEmailMatch(authorEmail, account);
  const emailBannerTone =
    emailEval.status === 'matched' || emailEval.status === 'noreply-matched'
      ? 'alert-success'
      : emailEval.status === 'mismatch'
        ? 'alert-error'
        : 'alert-warning';
  const emailStatusIcon =
    emailEval.status === 'matched' || emailEval.status === 'noreply-matched' ? (
      <CheckIcon size={14} />
    ) : emailEval.status === 'mismatch' ? (
      <ErrorIcon size={14} />
    ) : (
      <WarningIcon size={14} />
    );

  const isElectronDesktop =
    typeof window !== 'undefined' && Boolean(window.desktopApi?.isElectron);

  const handlePickFolder = async () => {
    if (pickingFolder || typeof window === 'undefined' || !window.desktopApi?.pickRepoFolder) return;
    setPickingFolder(true);
    setError(null);
    setFeedback(null);
    try {
      const res = await window.desktopApi.pickRepoFolder();
      if (res.error) {
        setError(res.error);
        return;
      }
      if (res.path) {
        setRepoPath(res.path);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Không thể mở hộp thoại chọn thư mục.');
    } finally {
      setPickingFolder(false);
    }
  };

  const canApplyNoreply = Boolean(
    account?.noreplyEmail &&
      emailEval.status !== 'matched' &&
      emailEval.status !== 'noreply-matched'
  );

  const handleApplyNoreply = () => {
    if (!account?.noreplyEmail) return;
    const nextName = authorName.trim() || account.name || account.login || 'GitHub User';
    const nextEmail = account.noreplyEmail;
    setAuthorName(nextName);
    setAuthorEmail(nextEmail);
    void runAction(
      () => onUpdateAuthor(nextName, nextEmail),
      'Đã áp dụng GitHub Noreply Email cho repository cục bộ.'
    );
  };

  return (
    <dialog
      ref={dialogRef}
      className="app-dialog settings-drawer"
      aria-labelledby={titleId}
      onCancel={(e) => {
        if (e.cancelable) {
          e.preventDefault();
          void closeTopLayer(e.currentTarget);
        }
      }}
      onClose={() => {
        if (dialogRef.current) {
          dialogRef.current.returnValue = '';
        }
        onClose();
      }}
      {...({ closedby: 'any' } as Record<string, string>)}
    >
      <div className="dialog-header">
        <div>
          <h1 id={titleId}>Cài đặt Repository & Tài khoản</h1>
          <p className="drawer-subtitle">Local-only · Không tự git push · Không lưu Token</p>
        </div>
        <button
          type="button"
          className="btn btn-sm"
          onClick={requestClose}
          aria-label="Đóng cài đặt"
          autoFocus
        >
          <CloseIcon size={13} />
          <span>Đóng</span>
        </button>
      </div>

      <div className="dialog-body drawer-body scroller">
        {feedback && (
          <div className="alert alert-success alert-icon-row" role="status" style={{ marginTop: 0 }}>
            <CheckIcon size={14} />
            <span>{feedback}</span>
          </div>
        )}
        {error && (
          <div className="alert alert-error alert-icon-row" role="alert" style={{ marginTop: 0 }}>
            <ErrorIcon size={14} />
            <span>{error}</span>
          </div>
        )}

        <section className="drawer-section">
          <div className="drawer-section-header">
            <h2 className="drawer-section-title">Single-Repo Target (1 repo duy nhất)</h2>
            <span className="muted-text">Chỉ ghi empty commit cục bộ</span>
          </div>

          <div className="field">
            <label htmlFor={repoPathId}>Đường dẫn thư mục Repo cục bộ</label>
            <div className="repo-path-input-row">
              <input
                id={repoPathId}
                type="text"
                className="mono"
                value={repoPath}
                onChange={(e) => setRepoPath(e.target.value)}
              />
              {isElectronDesktop && (
                <button
                  type="button"
                  className="btn btn-sm btn-pick-folder"
                  disabled={busy || pickingFolder}
                  onClick={() => void handlePickFolder()}
                >
                  <FolderIcon size={14} />
                  <span>Chọn thư mục…</span>
                </button>
              )}
            </div>
          </div>

          <div className="form-row">
            <button
              type="button"
              className="btn btn-sm"
              disabled={busy || !repoPath.trim()}
              onClick={() =>
                void runAction(() => onSaveConfig({ repoPath }), 'Đã gắn đường dẫn repository.')
              }
            >
              Gắn Repo này
            </button>
            <button
              type="button"
              className="btn btn-sm btn-primary"
              disabled={busy || !repoPath.trim()}
              onClick={() =>
                void runAction(
                  () => onInitRepo(repoPath),
                  'Đã khởi tạo / xác nhận Git repository chuyên dụng.'
                )
              }
            >
              Khởi tạo Repo mới
            </button>
          </div>

          {status && (
            <div className="repo-meta-grid">
              <div>
                <span className="meta-item-label">Trạng thái Git</span>
                <span className="meta-item-val">
                  {status.isGitRepo
                    ? 'Hợp lệ'
                    : status.exists
                      ? 'Chưa git init'
                      : 'Thư mục chưa tồn tại'}
                </span>
              </div>
              <div>
                <span className="meta-item-label">Nhánh hiện tại</span>
                <span className="meta-item-val">
                  {status.isDetachedHead ? 'DETACHED HEAD' : status.branch ?? '(chưa có)'}
                </span>
              </div>
              <div>
                <span className="meta-item-label">Commit / File theo dõi</span>
                <span className="meta-item-val">
                  {status.totalCommitCount} commits · {status.trackedFileCount} files
                </span>
              </div>
              <div>
                <span className="meta-item-label">HEAD SHA</span>
                <span className="meta-item-val">
                  {status.headSha ? status.headSha.slice(0, 10) : '(unborn branch)'}
                </span>
              </div>
            </div>
          )}

          {status?.isGitRepo && status.trackedFileCount > 0 && (
            <div className="alert alert-warning alert-icon-row">
              <WarningIcon size={14} />
              <span>
                Cảnh báo: Repository đang có {status.trackedFileCount} file được theo dõi. Nên dùng
                1 repo trống chuyên dụng để tránh làm rối lịch sử commit dự án thật.
              </span>
            </div>
          )}
        </section>

        <section className="drawer-section">
          <div className="drawer-section-header">
            <h2 className="drawer-section-title">Email Verification Match (Git Author vs GitHub)</h2>
          </div>

          <div className={`alert ${emailBannerTone}`} style={{ marginTop: 0 }}>
            <div className="email-match-row">
              <span className="email-match-glyph" aria-hidden="true">
                {emailStatusIcon}
              </span>
              <span>{emailEval.hint}</span>
            </div>
            {canApplyNoreply && account?.noreplyEmail && (
              <div style={{ marginTop: 8 }}>
                <button
                  type="button"
                  className="btn btn-sm btn-primary"
                  disabled={busy || !status?.isGitRepo}
                  onClick={handleApplyNoreply}
                >
                  Áp dụng {account.noreplyEmail}
                </button>
              </div>
            )}
          </div>

          {account?.emailScopeMissing && (
            <div className="alert alert-info" style={{ marginTop: 0 }}>
              <div>Thiếu scope đọc email từ GitHub CLI. Chạy lệnh sau trong terminal rồi làm mới:</div>
              <div className="cmd-inline-row">
                <code>gh auth refresh -h github.com -s read:user,user:email</code>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() =>
                    void copyCommand(
                      'scope-cmd',
                      'gh auth refresh -h github.com -s read:user,user:email'
                    )
                  }
                >
                  {copiedKey === 'scope-cmd' ? <CheckIcon size={13} /> : <CopyIcon size={13} />}
                  <span>{copiedKey === 'scope-cmd' ? 'Đã copy' : 'Copy'}</span>
                </button>
              </div>
            </div>
          )}

          <div className="form-row">
            <div className="field grow">
              <label htmlFor={gitNameId}>Git Author Name (local)</label>
              <input
                id={gitNameId}
                type="text"
                placeholder="Tên hiển thị"
                value={authorName}
                onChange={(e) => setAuthorName(e.target.value)}
                autoComplete="name"
              />
            </div>
            <div className="field grow">
              <label htmlFor={gitEmailId}>Git Author Email (phải khớp GitHub)</label>
              <input
                id={gitEmailId}
                type="email"
                placeholder="email@example.com"
                value={authorEmail}
                onChange={(e) => setAuthorEmail(e.target.value)}
                autoComplete="email"
              />
            </div>
          </div>

          <div>
            <button
              type="button"
              className="btn btn-sm"
              disabled={busy || !status?.isGitRepo}
              onClick={() =>
                void runAction(
                  () => onUpdateAuthor(authorName, authorEmail),
                  'Đã cập nhật user.name và user.email cục bộ cho repo này.'
                )
              }
            >
              Lưu Author Local
            </button>
          </div>
        </section>

        {account?.authenticated && (
          <details className="drawer-details">
            <summary className="drawer-summary">
              Quick Repo Remote Helper (@{account.login})
            </summary>
            <div className="drawer-details-body">
              <div className="drawer-details-toolbar">
                <span className="muted-text">
                  {status?.remoteUrl
                    ? `Origin hiện tại: ${status.remoteUrl}`
                    : 'Chưa gắn remote origin cho repo cục bộ.'}
                </span>
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={reposLoading}
                  onClick={onRefreshRepos}
                >
                  <SyncIcon size={13} className={reposLoading ? 'ui-icon-spin' : undefined} />
                  <span>{reposLoading ? 'Đang tải...' : 'Tải lại'}</span>
                </button>
              </div>

              {reposError && (
                <div className="alert alert-error alert-icon-row" style={{ marginTop: 0 }}>
                  <ErrorIcon size={14} />
                  <span>{reposError}</span>
                </div>
              )}

              {!reposLoading && !reposError && repos.length === 0 && (
                <p className="muted-text" style={{ margin: 0 }}>
                  Chưa có repository nào được trả về từ tài khoản gh.
                </p>
              )}

              {repos.length > 0 && (
                <ul className="repo-helper-list">
                  {repos.map((repo) => {
                    const cmd = `git remote add origin ${repo.cloneUrl}`;
                    return (
                      <li key={repo.fullName} className="repo-helper-item">
                        <div className="repo-helper-meta">
                          <span className="mono repo-helper-name">{repo.fullName}</span>
                          <span className="muted-text">
                            {repo.private ? 'Private' : 'Public'} · {repo.defaultBranch}
                          </span>
                        </div>
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => void copyCommand(repo.fullName, cmd)}
                        >
                          {copiedKey === repo.fullName ? (
                            <CheckIcon size={13} />
                          ) : (
                            <CopyIcon size={13} />
                          )}
                          <span>{copiedKey === repo.fullName ? 'Đã copy' : 'Copy remote cmd'}</span>
                        </button>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>
          </details>
        )}

        <details className="drawer-details">
          <summary className="drawer-summary">Khung giờ Commit & Mẫu Message</summary>
          <div className="drawer-details-body">
            <div className="form-row">
              <div className="field grow">
                <label htmlFor={startHourId}>Giờ bắt đầu (0–23)</label>
                <input
                  id={startHourId}
                  type="number"
                  min={0}
                  max={23}
                  value={startHour}
                  onChange={(e) =>
                    setStartHour(Math.max(0, Math.min(23, Number(e.target.value) || 0)))
                  }
                />
              </div>
              <div className="field grow">
                <label htmlFor={endHourId}>Giờ kết thúc (0–23)</label>
                <input
                  id={endHourId}
                  type="number"
                  min={0}
                  max={23}
                  value={endHour}
                  onChange={(e) =>
                    setEndHour(Math.max(0, Math.min(23, Number(e.target.value) || 0)))
                  }
                />
              </div>
            </div>

            <div className="field">
              <label htmlFor={templatesId}>
                Mẫu Commit Message (mỗi dòng 1 mẫu, hỗ trợ {'{date}'} và {'{index}'})
              </label>
              <textarea
                id={templatesId}
                value={templatesText}
                onChange={(e) => setTemplatesText(e.target.value)}
              />
            </div>

            <div>
              <button
                type="button"
                className="btn btn-sm"
                disabled={busy}
                onClick={() =>
                  void runAction(
                    () =>
                      onSaveConfig({
                        startHour,
                        endHour: Math.max(startHour, endHour),
                        messageTemplates: templatesText
                          .split(/\r?\n/)
                          .map((s) => s.trim())
                          .filter(Boolean),
                      }),
                    'Đã lưu khung giờ & mẫu commit message.'
                  )
                }
              >
                Lưu khung giờ & message
              </button>
            </div>
          </div>
        </details>
      </div>
    </dialog>
  );
}
