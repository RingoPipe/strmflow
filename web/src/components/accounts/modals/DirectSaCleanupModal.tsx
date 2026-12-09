import { Loader2, Trash2 } from 'lucide-react';
import type { AccountPool, ActiveJob, DriveRecord, GoogleAccount } from '../../../types';
import { Modal, btnDangerCls, btnPrimaryCls, btnSecondaryCls } from '../../UiPrimitives';
import { SaCleanupFlow } from '../SaCleanupFlow';

export function DirectSaCleanupModal({
  selectedSas,
  accounts,
  pools,
  drives,
  activeJobs = [],
  onTriggerJobPoll,
  onClose,
  onCleaned,
  notify,
}: {
  selectedSas: GoogleAccount[];
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  activeJobs?: ActiveJob[];
  onTriggerJobPoll?: () => void;
  onClose: () => void;
  onCleaned: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  return (
    <SaCleanupFlow
      targetMode="direct_sas"
      selectedSas={selectedSas}
      accounts={accounts}
      pools={pools}
      drives={drives}
      activeJobs={activeJobs}
      onTriggerJobPoll={onTriggerJobPoll}
      onCleaned={onCleaned}
      notify={notify}
      renderLayout={({ content, busy, report, handlePreview, handleExecute }) => (
        <Modal
          title={`SA 单/多选联动清理流（已选 ${selectedSas.length} 个 SA · 无需建号池）`}
          widthCls="max-w-4xl"
          onClose={() => !busy && onClose()}
          footer={
            <div className="flex flex-wrap items-center justify-between gap-2 w-full">
              <span className="text-[11px] text-ink-muted">
                安全保护：本模式仅针对所选 SA 执行清理，绝不删除整个号池或将整个群组踢出共享盘
              </span>
              <div className="inline-flex items-center gap-2">
                <button
                  type="button"
                  disabled={Boolean(busy)}
                  onClick={onClose}
                  className={btnSecondaryCls}
                >
                  关闭
                </button>
                <button
                  type="button"
                  disabled={Boolean(busy)}
                  onClick={() => void handlePreview()}
                  className={btnPrimaryCls}
                >
                  {busy === 'preview' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  第一步：演练预览 (Dry-Run)
                </button>
                {report && report.dry_run && (
                  <button
                    type="button"
                    disabled={Boolean(busy)}
                    onClick={() => void handleExecute()}
                    className={btnDangerCls}
                  >
                    {busy === 'execute' ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Trash2 className="h-3.5 w-3.5" />
                    )}
                    第二步：确认执行清理
                  </button>
                )}
              </div>
            </div>
          }
        >
          {content}
        </Modal>
      )}
    />
  );
}
