import { AlertTriangle, Eye, Loader2, Play } from 'lucide-react';
import type { ActiveJob } from '../../../types/common';
import type { DriveDedupeReport } from '../../../types/drives';
import { btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';

interface DriveDedupeModalFooterProps {
  activeDedupeJob: ActiveJob | undefined;
  dedupeJobPct: number | null;
  dedupeWriteBlocked: boolean;
  writeSourceDesc: string;
  dedupeReport: DriveDedupeReport | null;
  runningDedupe: boolean;
  onClose: () => void;
  onRebindWriteAccount: () => void;
  onRunDryRun: () => void;
  onRunExecute: () => void;
}

export function DriveDedupeModalFooter({
  activeDedupeJob,
  dedupeJobPct,
  dedupeWriteBlocked,
  writeSourceDesc,
  dedupeReport,
  runningDedupe,
  onClose,
  onRebindWriteAccount,
  onRunDryRun,
  onRunExecute,
}: DriveDedupeModalFooterProps) {
  return (
    <div className="flex w-full flex-wrap items-center justify-between gap-2">
      <div
        role="status"
        aria-live="polite"
        className="flex items-center gap-2 text-[11px] text-ink-muted"
      >
        {activeDedupeJob ? (
          <span className="inline-flex items-center gap-1.5 text-ink-info font-medium">
            <Loader2 className="h-3 w-3 animate-spin shrink-0" aria-hidden="true" />
            后台整合执行中{dedupeJobPct !== null ? `（${dedupeJobPct}%）` : ''}
            ，可随时关闭本弹窗
          </span>
        ) : dedupeWriteBlocked ? (
          <>
            <span
              title={writeSourceDesc}
              className="inline-flex items-center gap-1 rounded-full border border-border-warning bg-surface-warning/80 px-2 py-0.5 text-ink-warning font-medium"
            >
              <AlertTriangle className="h-3 w-3 shrink-0" aria-hidden="true" />
              无可用可写账号 · 仅预览
            </span>
            <button
              type="button"
              onClick={onRebindWriteAccount}
              className="text-ink-info hover:underline font-medium"
            >
              换绑读写账号
            </button>
          </>
        ) : !dedupeReport || !dedupeReport.dry_run ? (
          <span className="text-ink-info">
            请先点击「生成预览 (Dry-Run)」确认方案后再执行整合（移入回收站 30 天可恢复）
          </span>
        ) : (
          <span>所有移除项均移入 Google Drive 回收站（30 天可恢复）</span>
        )}
      </div>
      <div className="flex items-center gap-2">
        <button type="button" onClick={onClose} className={btnSecondaryCls}>
          {runningDedupe || activeDedupeJob ? '后台运行并关闭' : '关闭'}
        </button>
        <button
          type="button"
          disabled={runningDedupe}
          aria-busy={runningDedupe || undefined}
          onClick={onRunDryRun}
          className={btnSecondaryCls}
        >
          <Eye className="h-3.5 w-3.5" aria-hidden="true" />
          {runningDedupe ? '计算中...' : '生成预览 (Dry-Run)'}
        </button>
        <button
          type="button"
          disabled={
            runningDedupe ||
            Boolean(activeDedupeJob) ||
            dedupeWriteBlocked ||
            !dedupeReport ||
            !dedupeReport.dry_run
          }
          aria-busy={runningDedupe || undefined}
          title={
            activeDedupeJob
              ? '当前网盘已有正在运行的一键整合任务，请在顶部进度条查看或停止'
              : dedupeWriteBlocked
                ? writeSourceDesc
                : !dedupeReport || !dedupeReport.dry_run
                  ? '请先点击「生成预览 (Dry-Run)」确认方案后再执行'
                  : '在后台异步执行真实云端整合'
          }
          onClick={onRunExecute}
          className={btnPrimaryCls}
        >
          <Play className="h-3.5 w-3.5" aria-hidden="true" />
          {activeDedupeJob ? '后台执行中' : runningDedupe ? '启动中...' : '确认执行整合'}
        </button>
      </div>
    </div>
  );
}
