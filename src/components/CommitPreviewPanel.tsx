import { RefObject, useId, useState } from 'react';
import { BatchRecord, PreviewResponse, RepoStatus, ToastItem } from '../types/contribution';
import { isBatchPushed, isLargeBatchConfirmed } from '../utils/draft';
import { HoldConfirmButton } from './HoldConfirmButton';

export interface CommitPreviewPanelProps {
  plannedDayCount: number;
  plannedCommitTotal: number;
  preview: PreviewResponse | null;
  status: RepoStatus | null;
  lastCreatedBatch: BatchRecord | null;
  busy: boolean;
  emailWarning?: string | null;
  onOpenSettings: () => void;
  onNotify: (toast: Omit<ToastItem, 'id'>) => void;
  onGeneratePreview: () => Promise<void>;
  onExecute: (confirmLargeBatch: boolean) => Promise<void>;
  onUndoLastBatch: () => Promise<void>;
  /** An execute or undo was lost in transit and the repo status could not be reloaded yet */
  statusUnconfirmed: boolean;
  onReloadStatus: () => Promise<void>;
  panelRef?: RefObject<HTMLElement | null>;
}

/**
 * Dry-run commit planner, local-only execution panel, and hold-to-undo control.
 * Reports transient operation feedback via non-blocking toast notifications.
 */
export function CommitPreviewPanel(props: CommitPreviewPanelProps) {
  const {
    plannedDayCount,
    plannedCommitTotal,
    preview,
    status,
    lastCreatedBatch,
    busy,
    emailWarning = null,
    onOpenSettings,
    onNotify,
    onGeneratePreview,
    onExecute,
    onUndoLastBatch,
    statusUnconfirmed,
    onReloadStatus,
    panelRef,
  } = props;

  // The confirmation belongs to one preview object, so any new preview starts unticked
  const [confirmedPreview, setConfirmedPreview] = useState<PreviewResponse | null>(null);
  const confirmLargeBatch = isLargeBatchConfirmed(confirmedPreview, preview);
  const [copiedPushCmd, setCopiedPushCmd] = useState(false);
  const largeBatchId = useId();

  const batchPushed = isBatchPushed(status);
  const canUndoBatch =
    Boolean(status?.latestBatch) &&
    status?.branch === status?.latestBatch?.branchName &&
    status?.headSha === status?.latestBatch?.afterHeadSha &&
    !batchPushed;

  const handlePreview = async () => {
    try {
      await onGeneratePreview();
    } catch (err) {
      onNotify({
        tone: 'error',
        title: 'Không thể tạo Dry-run preview',
        description: err instanceof Error ? err.message : 'Thao tác thất bại.',
      });
    }
  };

  const handleExecute = async () => {
    try {
      await onExecute(confirmLargeBatch);
      onNotify({
        tone: 'success',
        title: 'Đã tạo empty commits cục bộ',
        description: 'Bạn có thể bấm Giữ để Push ở bảng Trạng thái Repo bên phải hoặc kiểm tra bằng git log.',
      });
    } catch (err) {
      onNotify({
        tone: 'error',
        title: 'Không thể tạo empty commits',
        description: err instanceof Error ? err.message : 'Thao tác thất bại.',
      });
    }
  };

  const handleUndo = async () => {
    try {
      await onUndoLastBatch();
      onNotify({
        tone: 'success',
        title: 'Đã hoàn tác đợt commit gần nhất',
        description: 'Repository cục bộ đã quay về trạng thái trước đợt tạo vừa rồi.',
      });
    } catch (err) {
      onNotify({
        tone: 'error',
        title: 'Không thể hoàn tác',
        description: err instanceof Error ? err.message : 'Thao tác thất bại.',
      });
    }
  };

  const handleReloadStatus = async () => {
    try {
      await onReloadStatus();
    } catch (err) {
      onNotify({
        tone: 'error',
        title: 'Không thể tải lại trạng thái repo',
        description: err instanceof Error ? err.message : 'Thao tác thất bại.',
      });
    }
  };

  const repoReady =
    Boolean(status?.isGitRepo) &&
    !status?.isDetachedHead &&
    Boolean(status?.authorName) &&
    Boolean(status?.authorEmail);

  const needsConfirm = Boolean(preview?.exceedsSafeThreshold) && !confirmLargeBatch;

  const undoLabel = status?.latestBatch
    ? `Giữ để Undo (${status.latestBatch.commitCount})`
    : 'Giữ để Undo';

  const undoTitle = batchPushed
    ? 'Đợt commit này đã được push lên remote; không thể hoàn tác.'
    : status?.latestBatch
      ? `Nhấn giữ để hoàn tác ${status.latestBatch.commitCount} commit tạo lúc ${status.latestBatch.createdAt}`
      : 'Chưa có batch nào để hoàn tác';

  // One command per line: `&&` is a parser error in Windows PowerShell 5.1
  const manualPushCmds = !lastCreatedBatch
    ? []
    : status?.remoteUrl
      ? [`git push origin ${lastCreatedBatch.branchName}`]
      : [
          'git remote add origin <URL_REPO_CUA_BAN>',
          `git push -u origin ${lastCreatedBatch.branchName}`,
        ];

  const manualCmdBox = lastCreatedBatch ? (
    <div className="cmd-box">
      <div className="cmd-box-header">
        <span>
          # Đã tạo {lastCreatedBatch.commitCount} empty commits trên nhánh{' '}
          {lastCreatedBatch.branchName}. Có thể đẩy bằng nút Push ở cột phải hoặc chạy tay:
        </span>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => {
            void navigator.clipboard
              .writeText(manualPushCmds.join('\n'))
              .then(() => {
                setCopiedPushCmd(true);
                window.setTimeout(() => setCopiedPushCmd(false), 1800);
              })
              .catch(() => {
                onNotify({
                  tone: 'warning',
                  title: 'Không thể sao chép tự động',
                  description: 'Vui lòng copy lệnh thủ công từ khung lệnh.',
                });
              });
          }}
        >
          {copiedPushCmd ? 'Đã copy' : 'Copy lệnh push'}
        </button>
      </div>
      <div>cd &quot;{lastCreatedBatch.repoPath}&quot;</div>
      <div>git log -n 5 --stat</div>
      {manualPushCmds.map((cmd) => (
        <div key={cmd}>{cmd}</div>
      ))}
    </div>
  ) : null;

  return (
    <section
      ref={panelRef}
      tabIndex={-1}
      className="panel-card"
      aria-label="Dry-run và tạo Empty Commit"
    >
      <div className="panel-title-row">
        <h2 className="panel-title">Dry-run Preview & Thực thi cục bộ</h2>
        <span className="muted-text">
          Đang chọn: <strong>{plannedCommitTotal}</strong> commits trên{' '}
          <strong>{plannedDayCount}</strong> ngày
        </span>
      </div>

      <div className="form-row">
        <button
          type="button"
          className="btn"
          disabled={busy || plannedCommitTotal === 0}
          onClick={() => void handlePreview()}
        >
          Tạo Dry-run Preview ({plannedCommitTotal})
        </button>

        <button
          type="button"
          className="btn btn-primary"
          disabled={
            busy ||
            statusUnconfirmed ||
            !preview ||
            preview.totalCommits === 0 ||
            !repoReady ||
            needsConfirm
          }
          onClick={() => void handleExecute()}
        >
          Tạo Empty Commits (Local Only)
        </button>

        <HoldConfirmButton
          label={undoLabel}
          holdingLabel="Đang hoàn tác..."
          className="btn-danger"
          disabled={busy || statusUnconfirmed || !canUndoBatch}
          title={undoTitle}
          onConfirm={() => void handleUndo()}
        />
      </div>

      {statusUnconfirmed && (
        <div className="alert alert-warning alert-with-action" role="alert">
          <span>
            Chưa xác nhận được trạng thái repo sau lỗi kết nối. Tạm khóa tạo commit và Undo cho đến
            khi tải lại được trạng thái.
          </span>
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy}
            onClick={() => void handleReloadStatus()}
          >
            Tải lại trạng thái
          </button>
        </div>
      )}

      {!repoReady && (
        <div className="alert alert-info alert-with-action">
          <span>
            Cần khởi tạo Git repo hợp lệ và điền đủ Git Author Name / Email trước khi tạo commit.
          </span>
          <button type="button" className="btn btn-sm" onClick={onOpenSettings}>
            Mở Cài đặt Repo
          </button>
        </div>
      )}

      {emailWarning && (
        <div className="alert alert-warning alert-with-action">
          <span>{emailWarning}</span>
          <button type="button" className="btn btn-sm" onClick={onOpenSettings}>
            Cài đặt Repo
          </button>
        </div>
      )}

      {preview?.exceedsSafeThreshold && (
        <div className="alert alert-warning">
          <strong>
            Cảnh báo chống spam ({preview.totalCommits} commits &gt; ngưỡng {preview.threshold}):
          </strong>{' '}
          Push quá nhiều commit rỗng cùng lúc có thể khiến GitHub từ chối index lại graph hoặc gắn
          cờ spam.
          <div style={{ marginTop: 8 }}>
            <label htmlFor={largeBatchId} className="checkbox-label">
              <input
                id={largeBatchId}
                type="checkbox"
                checked={confirmLargeBatch}
                onChange={(e) => setConfirmedPreview(e.target.checked ? preview : null)}
              />
              <span>Tôi hiểu rủi ro và vẫn muốn tạo {preview.totalCommits} commit cục bộ</span>
            </label>
          </div>
        </div>
      )}

      {preview && preview.commits.length > 0 && (
        <div className="preview-table-wrap scroller">
          <table className="preview-table">
            <thead>
              <tr>
                <th scope="col">#</th>
                <th scope="col">Ngày</th>
                <th scope="col">Thời gian local (kèm múi giờ)</th>
                <th scope="col">Commit message</th>
              </tr>
            </thead>
            <tbody>
              {preview.commits.slice(0, 250).map((c, idx) => (
                <tr key={`${c.isoTimestamp}-${idx}`}>
                  <td>{idx + 1}</td>
                  <td className="mono">{c.date}</td>
                  <td className="mono">{c.isoTimestamp}</td>
                  <td>{c.message}</td>
                </tr>
              ))}
              {preview.commits.length > 250 && (
                <tr>
                  <td colSpan={4} className="muted-text">
                    ... và còn {preview.commits.length - 250} commit nữa (hiển thị tối đa 250 dòng
                    đầu để giữ UI mượt).
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      )}

      {lastCreatedBatch &&
        (status?.remoteUrl ? (
          <details className="manual-cmd-details">
            <summary>Xem lệnh Git terminal tương đương</summary>
            {manualCmdBox}
          </details>
        ) : (
          manualCmdBox
        ))}
    </section>
  );
}
