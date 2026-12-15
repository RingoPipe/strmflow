import { memo, useState } from 'react';
import type { PendingApprovalBatch } from '../../types';
import { tasksApi } from '../../api/tasks';
import { getErrorMessage } from '../../utils/error';
import { notify } from '../../stores/toastStore';
import { Modal, btnDangerCls, btnPrimaryCls, btnSecondaryCls } from '../UiPrimitives';

interface DeleteApprovalsModalProps {
  open: boolean;
  approvals: PendingApprovalBatch[];
  onClose: () => void;
  onRefreshApprovals: () => Promise<void>;
}

export const DeleteApprovalsModal = memo(function DeleteApprovalsModal({
  open,
  approvals,
  onClose,
  onRefreshApprovals,
}: DeleteApprovalsModalProps) {
  const [approvalBusyId, setApprovalBusyId] = useState('');

  return (
    <Modal
      open={open}
      title={`防炸库熔断 · 待确认删除 (${approvals.length})`}
      widthCls="max-w-2xl"
      onClose={() => !approvalBusyId && onClose()}
      footer={
        <div className="flex flex-wrap w-full items-center justify-between gap-2">
          <span className="text-[11px] text-ink-muted">
            仅在净删除量触发保护阈值时挂起；确认无误可放行，误报可直接忽略。
          </span>
          <div className="flex items-center gap-2">
            {approvals.length > 1 && (
              <button
                type="button"
                disabled={Boolean(approvalBusyId)}
                onClick={async () => {
                  setApprovalBusyId('__all__');
                  try {
                    for (const b of approvals) {
                      await tasksApi.rejectBatch(b.id);
                    }
                    notify('info', `已忽略全部 ${approvals.length} 条待确认批次`);
                    onClose();
                    await onRefreshApprovals();
                  } catch (e: unknown) {
                    notify('error', getErrorMessage(e));
                  } finally {
                    setApprovalBusyId('');
                  }
                }}
                className={btnDangerCls}
              >
                全部忽略
              </button>
            )}
            <button
              type="button"
              disabled={Boolean(approvalBusyId)}
              onClick={onClose}
              className={btnSecondaryCls}
            >
              关闭
            </button>
          </div>
        </div>
      }
    >
      {approvals.length === 0 ? (
        <div className="py-8 text-center text-xs text-ink-muted">暂无待确认的删除批次</div>
      ) : (
        <div className="space-y-3 max-h-[60dvh] overflow-y-auto">
          {approvals.map((b) => {
            const allPaths = [
              ...b.delete_folder_paths.map((p) => `[目录] ${p}`),
              ...b.delete_strm_paths.map((p) => `[STRM] ${p}`),
            ];
            return (
              <div
                key={b.id}
                className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-surface-subtle/70 p-3 space-y-2"
              >
                <div className="flex flex-wrap items-start justify-between gap-2">
                  <div>
                    <div className="text-xs font-semibold text-slate-900 dark:text-zinc-100">
                      {b.task_name}
                    </div>
                    <div className="mt-0.5 text-xs text-amber-700 dark:text-amber-300">
                      {b.reason}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      type="button"
                      disabled={Boolean(approvalBusyId)}
                      onClick={async () => {
                        setApprovalBusyId(b.id);
                        try {
                          const rep = await tasksApi.approveBatch(b.id);
                          notify('success', `已放行删除 ${rep.strm_deleted} 个 STRM`);
                          await onRefreshApprovals();
                        } catch (e: unknown) {
                          notify('error', getErrorMessage(e));
                        } finally {
                          setApprovalBusyId('');
                        }
                      }}
                      className={btnPrimaryCls}
                    >
                      {approvalBusyId === b.id ? '执行中...' : '放行执行'}
                    </button>
                    <button
                      type="button"
                      disabled={Boolean(approvalBusyId)}
                      onClick={async () => {
                        setApprovalBusyId(b.id);
                        try {
                          await tasksApi.rejectBatch(b.id);
                          notify('info', '已忽略该批次');
                          await onRefreshApprovals();
                        } catch (e: unknown) {
                          notify('error', getErrorMessage(e));
                        } finally {
                          setApprovalBusyId('');
                        }
                      }}
                      className={btnDangerCls}
                    >
                      忽略
                    </button>
                  </div>
                </div>
                {allPaths.length > 0 && (
                  <details className="text-[11px] text-ink-muted">
                    <summary className="cursor-pointer hover:text-ink-primary">
                      查看拟删除路径明细 ({allPaths.length} 项)
                    </summary>
                    <div className="mt-1.5 max-h-36 overflow-y-auto rounded border border-slate-200 dark:border-zinc-800 bg-white dark:bg-surface-canvas p-2 font-mono text-[11px] space-y-0.5">
                      {allPaths.slice(0, 100).map((p, idx) => (
                        <div key={idx} className="break-all">
                          {p}
                        </div>
                      ))}
                      {allPaths.length > 100 && (
                        <div className="text-ink-muted">
                          ... 其余 {allPaths.length - 100} 项已省略
                        </div>
                      )}
                    </div>
                  </details>
                )}
              </div>
            );
          })}
        </div>
      )}
    </Modal>
  );
});
