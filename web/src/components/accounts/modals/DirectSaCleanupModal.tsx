import { Loader2, Trash2 } from 'lucide-react';
import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';
import { Modal } from '../../ui/Modal';
import { btnDangerToolbarCls, btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';
import { SaCleanupFlow } from '../SaCleanupFlow';

export function DirectSaCleanupModal({
  open = true,
  selectedSas,
  accounts,
  pools,
  drives,
  activeJobs = [],
  onClose,
  onCleaned,
}: {
  open?: boolean;
  selectedSas: GoogleAccount[];
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  activeJobs?: ActiveJob[];
  onClose: () => void;
  onCleaned: () => Promise<void>;
}) {
  return (
    <SaCleanupFlow
      targetMode="direct_sas"
      selectedSas={selectedSas}
      accounts={accounts}
      pools={pools}
      drives={drives}
      activeJobs={activeJobs}
      onCleaned={onCleaned}
      renderLayout={({ content, busy, report, handlePreview, handleExecute }) => (
        <Modal
          open={open}
          title={`SA 单/多选联动清理流（已选 ${selectedSas.length} 个 SA · 无需建号池）`}
          widthCls="max-w-4xl"
          busy={Boolean(busy)}
          onClose={() => !busy && onClose()}
          footer={
            <div className="flex flex-wrap items-center justify-between gap-2 w-full">
              <span className="text-xs text-ink-muted">
                仅清理所选 SA，不删号池或将群组移出共享盘。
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
                  aria-busy={busy === 'preview' || undefined}
                  onClick={() => void handlePreview()}
                  className={btnPrimaryCls}
                >
                  {busy === 'preview' && (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                  )}
                  演练预览 (Dry-Run)
                </button>
                {report && report.dry_run && (
                  <button
                    type="button"
                    disabled={Boolean(busy)}
                    aria-busy={busy === 'execute' || undefined}
                    onClick={() => void handleExecute()}
                    className={btnDangerToolbarCls}
                  >
                    {busy === 'execute' ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                    ) : (
                      <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                    )}
                    确认执行清理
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
