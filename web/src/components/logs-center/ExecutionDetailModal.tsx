import { formatDuration } from '../../utils/format';
import { Modal, ScrollableRegion } from '../UiPrimitives';
import { ExecutionModeBadge } from './ExecutionModeBadge';
import type { ExecutionDetailItem } from './logsCenterTypes';

export function ExecutionDetailModal({
  open = true,
  detail,
  onClose,
}: {
  open?: boolean;
  detail: ExecutionDetailItem;
  onClose: () => void;
}) {
  const oversizedItems = detail.st.oversized_meta_items || [];
  const oversizedCount = detail.st.meta_oversize_skipped ?? oversizedItems.length;
  const formatMetaSize = (bytes: number) => {
    const mb = Math.max(0, bytes) / (1024 * 1024);
    return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb.toFixed(1)} MB`;
  };
  return (
    <Modal
      open={open}
      title={`执行明细 · ${detail.st.task_name}`}
      widthCls="max-w-3xl"
      onClose={onClose}
    >
      <div className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-muted">
          <div className="flex items-center gap-2">
            <ExecutionModeBadge mode={detail.st.mode} dryRun={detail.st.dry_run} />
            <span className="font-mono">{new Date(detail.ts).toLocaleString()}</span>
          </div>
          <span className="font-mono">耗时 {formatDuration(detail.st.duration_ms)}</span>
        </div>

        <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5 text-center font-mono">
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5">
            <div className="text-[11px] text-ink-muted">新增 STRM</div>
            <div className="mt-1 text-base font-bold text-ink-success">
              +{detail.st.strm_created}
            </div>
          </div>
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5">
            <div className="text-[11px] text-ink-muted">改写 STRM</div>
            <div className="mt-1 text-base font-bold text-ink-info">~{detail.st.strm_updated}</div>
          </div>
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5">
            <div className="text-[11px] text-ink-muted">删除 STRM</div>
            <div className="mt-1 text-base font-bold text-ink-danger">
              -{detail.st.strm_deleted}
            </div>
          </div>
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5">
            <div className="text-[11px] text-ink-muted">元数据 下/传/GC</div>
            <div className="mt-1 text-base font-bold text-slate-700 dark:text-zinc-200">
              {detail.st.meta_downloaded} / {detail.st.meta_uploaded} /{' '}
              {detail.st.meta_deleted_or_gc}
            </div>
          </div>
        </div>

        {detail.st.errors?.length > 0 && (
          <div className="rounded-lg border border-border-danger bg-surface-danger p-3 text-xs text-ink-danger space-y-1">
            {detail.st.errors.map((err, i) => (
              <div key={i}>{err}</div>
            ))}
          </div>
        )}

        {oversizedCount > 0 && (
          <div className="rounded-lg border border-border-warning bg-surface-warning/50 overflow-hidden">
            <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-border-warning text-xs font-medium text-ink-warning">
              <span>已跳过 {oversizedCount} 个超大元数据</span>
              <span className="font-mono text-[11px]">{oversizedItems.length} 项明细</span>
            </div>
            {oversizedItems.length > 0 && (
              <ScrollableRegion
                label="已跳过超大元数据明细"
                className="max-h-44 overflow-y-auto divide-y divide-border-subtle bg-surface-card"
              >
                {oversizedItems.map((item, i) => (
                  <div
                    key={`${item.rel_path}-${i}`}
                    className="flex items-center justify-between gap-2 px-3 py-1.5 text-[11px] font-mono"
                  >
                    <span className="truncate text-ink-primary" title={item.rel_path}>
                      {item.rel_path}
                    </span>
                    <span className="shrink-0 text-ink-warning tabular-nums">
                      {formatMetaSize(item.file_size)} &gt; {item.limit_mb} MB
                    </span>
                  </div>
                ))}
              </ScrollableRegion>
            )}
          </div>
        )}

        <ScrollableRegion
          label="文件变更样本"
          className="max-h-80 overflow-y-auto rounded-lg border border-border-default bg-surface-terminal p-3.5 font-mono text-xs space-y-1.5"
        >
          {detail.st.sample_actions?.length ? (
            detail.st.sample_actions.map((line, idx) => (
              <div
                key={idx}
                className={
                  line.startsWith('[+STRM]')
                    ? 'text-emerald-700 dark:text-emerald-400'
                    : line.startsWith('[-')
                      ? 'text-rose-700 dark:text-rose-400'
                      : line.startsWith('[同名保护]') || line.startsWith('[跳过超大元数据]')
                        ? 'text-amber-700 dark:text-amber-300'
                        : 'text-slate-700 dark:text-slate-200'
                }
              >
                {line}
              </div>
            ))
          ) : (
            <div className="py-6 text-center text-ink-muted">该批次无文件变更样本</div>
          )}
        </ScrollableRegion>
      </div>
    </Modal>
  );
}
