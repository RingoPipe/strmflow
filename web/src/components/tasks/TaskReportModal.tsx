import { AlertTriangle, ExternalLink } from 'lucide-react';
import type {
  DuplicateStrmConflict,
  DuplicateStrmPolicy,
  SyncExecutionStats,
  SyncTask,
  SyncTriggerMode,
} from '../../types';
import {
  Modal,
  PathDisplay,
  ScrollableRegion,
  btnPrimaryCls,
  btnSecondaryCls,
  useConfirm,
} from '../UiPrimitives';

export function TaskReportModal({
  open = true,
  report,
  taskForReport,
  onClose,
  onOpenDriveDuplicates,
  onRunTask,
}: {
  open?: boolean;
  report: SyncExecutionStats;
  taskForReport: SyncTask | null;
  onClose: () => void;
  onOpenDriveDuplicates: (driveId: string) => void;
  onRunTask: (
    task: SyncTask,
    mode: SyncTriggerMode,
    dryRun: boolean,
    duplicatePolicy?: DuplicateStrmPolicy
  ) => Promise<void>;
}) {
  const confirmDialog = useConfirm();
  const dupConflicts: DuplicateStrmConflict[] = report.duplicate_conflicts || [];
  const dupSkippedCount = report.duplicate_conflicts_skipped ?? 0;
  const oversizedItems = report.oversized_meta_items || [];
  const oversizedSkippedCount = report.meta_oversize_skipped ?? oversizedItems.length;
  const formatMetaSize = (bytes: number) => {
    const mb = Math.max(0, bytes) / (1024 * 1024);
    return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb.toFixed(1)} MB`;
  };
  const groupedConflicts = Object.values(
    dupConflicts.reduce<
      Record<
        string,
        {
          key: string;
          conflict_kind: string;
          conflict_target: string;
          duplicate_count: number;
          items: DuplicateStrmConflict[];
        }
      >
    >((acc, item) => {
      const key = `${item.conflict_kind}::${item.conflict_target}::${item.duplicate_count}`;
      if (!acc[key]) {
        acc[key] = {
          key,
          conflict_kind: item.conflict_kind,
          conflict_target: item.conflict_target,
          duplicate_count: item.duplicate_count,
          items: [],
        };
      }
      acc[key].items.push(item);
      return acc;
    }, {})
  );

  return (
    <Modal
      open={open}
      title={`运行结果 - ${report.task_name} (${report.dry_run ? '演练' : report.mode})`}
      widthCls={dupConflicts.length > 0 || oversizedItems.length > 0 ? 'max-w-3xl' : 'max-w-2xl'}
      onClose={onClose}
      footer={
        dupConflicts.length > 0 ? (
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
                  <ExternalLink className="h-3.5 w-3.5" /> 去合并同名文件夹（推荐）
                </button>
              )}
              {dupSkippedCount > 0 && taskForReport && (
                <button
                  type="button"
                  onClick={async () => {
                    if (
                      !(await confirmDialog({
                        title: '强制生成 STRM',
                        message: `确认跳过重名警告，强制生成这 ${dupSkippedCount} 个 STRM？\n同级存在重名项时，本地挂载路径可能无法正常播放。`,
                        confirmLabel: '强制生成',
                      }))
                    ) {
                      return;
                    }
                    onClose();
                    void onRunTask(taskForReport, 'full_tree', false, 'force_generate');
                  }}
                  className="inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-md border border-border-warning bg-surface-warning px-3 text-xs font-medium text-ink-warning hover:bg-surface-warning-hover transition-colors"
                >
                  忽视警告，强制生成 ({dupSkippedCount})
                </button>
              )}
            </div>
            <button type="button" onClick={onClose} className={btnSecondaryCls}>
              {dupSkippedCount > 0 ? '保持忽略这部分 STRM' : '关闭'}
            </button>
          </div>
        ) : undefined
      }
    >
      <div className="space-y-3">
        <div
          className={`grid grid-cols-2 sm:grid-cols-4 ${
            dupSkippedCount > 0 || oversizedSkippedCount > 0 ? 'lg:grid-cols-8' : 'lg:grid-cols-7'
          } gap-2 text-center`}
        >
          {[
            { k: '新建', v: report.strm_created, warn: false },
            { k: '更新', v: report.strm_updated, warn: false },
            { k: '删除', v: report.strm_deleted, warn: false },
            { k: '目录合并删', v: report.folders_fast_deleted, warn: false },
            { k: '下载元数据', v: report.meta_downloaded, warn: false },
            { k: '上传元数据', v: report.meta_uploaded, warn: false },
            { k: '清理元数据', v: report.meta_deleted_or_gc, warn: false },
            ...(dupSkippedCount > 0 ? [{ k: '跳过重名', v: dupSkippedCount, warn: true }] : []),
            ...(oversizedSkippedCount > 0
              ? [{ k: '跳过超大元数据', v: oversizedSkippedCount, warn: true }]
              : []),
          ].map((x, idx) => (
            <div
              key={idx}
              className={`rounded border p-2 ${
                x.warn
                  ? 'border-border-warning bg-surface-warning/70'
                  : 'border-slate-200 dark:border-zinc-800'
              }`}
            >
              <div
                className={`text-[11px] ${
                  x.warn ? 'text-amber-700 dark:text-amber-300 font-medium' : 'text-ink-muted'
                }`}
              >
                {x.k}
              </div>
              <div
                className={`font-mono text-sm font-semibold mt-0.5 ${
                  x.warn ? 'text-amber-800 dark:text-amber-200' : ''
                }`}
              >
                {x.v}
              </div>
            </div>
          ))}
        </div>

        {dupConflicts.length > 0 && (
          <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-surface-card overflow-hidden">
            <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-slate-200 dark:border-zinc-800 bg-surface-subtle text-xs">
              <div className="flex items-center gap-1.5 min-w-0 font-medium text-amber-700 dark:text-amber-400">
                <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                <span className="truncate">
                  {dupSkippedCount > 0
                    ? `发现 ${dupSkippedCount} 个重名冲突 STRM，已跳过生成（建议先合并同名目录）`
                    : `已强制生成 ${dupConflicts.length} 个存在重名冲突的 STRM`}
                </span>
              </div>
              <span className="text-[11px] text-ink-muted shrink-0 font-mono">
                {groupedConflicts.length} 组
              </span>
            </div>

            <ScrollableRegion
              label="重名冲突明细"
              className="max-h-56 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800"
            >
              {groupedConflicts.map((g) => (
                <div key={g.key} className="px-3 py-2 space-y-1">
                  <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                    <div className="flex items-center gap-1.5 min-w-0">
                      <span className="shrink-0 rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] font-medium text-slate-600 dark:text-zinc-300">
                        {g.conflict_kind === 'duplicate_dir'
                          ? `同名文件夹 ×${g.duplicate_count}`
                          : `同名文件 ×${g.duplicate_count}`}
                      </span>
                      <div className="min-w-0 flex-1">
                        <PathDisplay
                          value={g.conflict_target}
                          className="text-[11px] font-medium text-ink-primary"
                        />
                      </div>
                    </div>
                    <span className="text-[11px] text-ink-muted shrink-0">
                      影响 {g.items.length} 个 STRM
                    </span>
                  </div>
                  <div className="pl-2 border-l border-slate-200 dark:border-zinc-700 space-y-0.5">
                    {g.items.map((item, idx) => (
                      <div
                        key={`${item.rel_path}-${idx}`}
                        className="flex items-center justify-between gap-2 text-[11px] font-mono text-ink-secondary"
                      >
                        <div className="min-w-0 flex-1">
                          <PathDisplay
                            value={item.rel_path}
                            className="text-[11px] text-ink-secondary"
                          />
                        </div>
                        <span className="shrink-0 text-[10px] font-sans text-ink-muted">
                          {item.skipped ? '已跳过' : '已强制生成'}
                        </span>
                      </div>
                    ))}
                  </div>
                </div>
              ))}
            </ScrollableRegion>
          </div>
        )}

        {oversizedItems.length > 0 && (
          <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-surface-card overflow-hidden">
            <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-slate-200 dark:border-zinc-800 bg-surface-subtle text-xs">
              <div className="flex items-center gap-1.5 min-w-0 font-medium text-amber-700 dark:text-amber-400">
                <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                <span className="truncate">
                  已跳过 {oversizedSkippedCount}{' '}
                  个超过单文件体积上限的元数据（可在仪表盘「需要处理」中按需勾选拉取）
                </span>
              </div>
              <span className="text-[11px] text-ink-muted shrink-0 font-mono">
                {oversizedItems.length} 项明细
              </span>
            </div>
            <ScrollableRegion
              label="已跳过超大元数据明细"
              className="max-h-48 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800"
            >
              {oversizedItems.map((item, idx) => (
                <div
                  key={`${item.rel_path}-${idx}`}
                  className="flex items-center justify-between gap-2 px-3 py-1.5 text-[11px] font-mono"
                >
                  <div className="min-w-0 flex-1">
                    <PathDisplay value={item.rel_path} className="text-[11px] text-ink-primary" />
                  </div>
                  <span className="shrink-0 text-amber-700 dark:text-amber-300 tabular-nums">
                    {formatMetaSize(item.file_size)} / 上限 {item.limit_mb} MB
                  </span>
                </div>
              ))}
            </ScrollableRegion>
          </div>
        )}

        <ScrollableRegion
          label="任务变更样本"
          className="max-h-56 overflow-y-auto rounded-lg border border-border-default bg-surface-terminal p-3 font-mono text-xs text-slate-700 dark:text-zinc-200 space-y-1"
        >
          {report.sample_actions.length ? (
            report.sample_actions.map((s, i) => (
              <div
                key={i}
                className={
                  s.startsWith('[+STRM]')
                    ? 'text-emerald-700 dark:text-emerald-400'
                    : s.startsWith('[-')
                      ? 'text-rose-700 dark:text-rose-400'
                      : s.startsWith('[跳过') || s.startsWith('[同名保护]')
                        ? 'text-amber-700 dark:text-amber-300'
                        : undefined
                }
              >
                {s}
              </div>
            ))
          ) : (
            <div className="text-ink-muted">无变更</div>
          )}
        </ScrollableRegion>
      </div>
    </Modal>
  );
}
