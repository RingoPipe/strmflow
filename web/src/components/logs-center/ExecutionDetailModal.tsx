import { formatDuration } from '../../utils/format';
import { Modal } from '../UiPrimitives';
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

        <div className="max-h-80 overflow-y-auto rounded-lg bg-surface-terminal p-3.5 font-mono text-xs space-y-1.5">
          {detail.st.sample_actions?.length ? (
            detail.st.sample_actions.map((line, idx) => (
              <div
                key={idx}
                className={
                  line.startsWith('[+STRM]')
                    ? 'text-emerald-400'
                    : line.startsWith('[-')
                      ? 'text-rose-400'
                      : line.startsWith('[同名保护]')
                        ? 'text-amber-300'
                        : 'text-slate-200'
                }
              >
                {line}
              </div>
            ))
          ) : (
            <div className="py-6 text-center text-zinc-400">该批次无文件变更样本</div>
          )}
        </div>
      </div>
    </Modal>
  );
}
