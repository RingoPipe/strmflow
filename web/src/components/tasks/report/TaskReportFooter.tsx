import { useEffect, useRef, useState } from 'react';
import { ExternalLink } from 'lucide-react';
import type { SyncTriggerMode } from '../../../types/config';
import type { DuplicateStrmPolicy, SyncTask } from '../../../types/tasks';
import { useConfirm } from '../../ui/confirmContext';
import { btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';

interface TaskReportFooterProps {
  taskForReport: SyncTask | null;
  dupSkippedCount: number;
  onClose: () => void;
  onOpenDriveDuplicates: (driveId: string) => void;
  onRunTask: (
    task: SyncTask,
    mode: SyncTriggerMode,
    dryRun: boolean,
    duplicatePolicy?: DuplicateStrmPolicy
  ) => Promise<void>;
}

export function TaskReportFooter({
  taskForReport,
  dupSkippedCount,
  onClose,
  onOpenDriveDuplicates,
  onRunTask,
}: TaskReportFooterProps) {
  const confirmDialog = useConfirm();
  const [confirming, setConfirming] = useState(false);
  const confirmingRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 w-full">
      <div className="flex flex-wrap items-center gap-2">
        {taskForReport?.drive_id && (
          <button
            type="button"
            onClick={() => {
              onClose();
              onOpenDriveDuplicates(taskForReport.drive_id);
            }}
            className={btnPrimaryCls}
          >
            <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" /> 去合并同名文件夹（推荐）
          </button>
        )}
        {dupSkippedCount > 0 && taskForReport && (
          <button
            type="button"
            disabled={confirming}
            aria-busy={confirming || undefined}
            onClick={async () => {
              if (confirmingRef.current) return;
              confirmingRef.current = true;
              if (mountedRef.current) setConfirming(true);
              try {
                if (
                  !(await confirmDialog({
                    title: '强制生成 STRM',
                    message: `确认跳过重名警告，强制生成这 ${dupSkippedCount} 个 STRM？\n同级存在重名项时，本地挂载路径可能无法正常播放。`,
                    confirmLabel: '强制生成',
                  }))
                ) {
                  return;
                }
                if (!mountedRef.current) return;
                onClose();
                void onRunTask(taskForReport, 'full_tree', false, 'force_generate');
              } finally {
                confirmingRef.current = false;
                if (mountedRef.current) setConfirming(false);
              }
            }}
            className="inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-md border border-border-warning bg-surface-warning px-3 text-xs font-medium text-ink-warning hover:bg-surface-warning-hover transition-colors disabled:opacity-50"
          >
            忽视警告，强制生成 ({dupSkippedCount})
          </button>
        )}
      </div>
      <button type="button" onClick={onClose} className={btnSecondaryCls}>
        {dupSkippedCount > 0 ? '保持忽略这部分 STRM' : '关闭'}
      </button>
    </div>
  );
}
