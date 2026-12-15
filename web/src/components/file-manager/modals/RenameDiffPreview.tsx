import { useMemo, useState } from 'react';
import { Loader2 } from 'lucide-react';
import type { FmBatchRenamePreviewRow } from '../../../types';
import { computeEdgeDiff } from './renameTemplateHelpers';

export function RenameDiffPreview({
  rows,
  loading,
}: {
  rows: FmBatchRenamePreviewRow[];
  loading: boolean;
}) {
  const [onlyChanged, setOnlyChanged] = useState(false);

  const changedCount = useMemo(
    () => rows.filter((r) => r.changed || Boolean(r.conflict)).length,
    [rows]
  );

  const visibleRows = useMemo(
    () => (onlyChanged ? rows.filter((r) => r.changed || Boolean(r.conflict)) : rows),
    [onlyChanged, rows]
  );

  return (
    <div className="rounded-lg border border-slate-200 dark:border-zinc-800 overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 bg-surface-subtle/90 px-3.5 py-2 border-b border-slate-200 dark:border-zinc-800 text-xs font-medium text-ink-muted">
        <div className="flex items-center gap-2">
          <span>重命名预览</span>
          <span className="text-[11px] font-normal text-ink-muted">
            全宽差异对比（自动换行，不截断末尾）
          </span>
        </div>
        <div className="flex items-center gap-3">
          {((rows.length > changedCount && changedCount > 0) || onlyChanged) && (
            <label className="inline-flex items-center gap-1.5 text-[11px] font-normal text-slate-600 dark:text-zinc-300 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={onlyChanged}
                onChange={(e) => setOnlyChanged(e.target.checked)}
                className="rounded border-slate-300 dark:border-zinc-700 text-blue-600"
              />
              仅看变更 ({changedCount})
            </label>
          )}
          {loading && (
            <span role="status" aria-live="polite" className="inline-flex items-center">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-500" aria-hidden="true" />
              <span className="sr-only">正在生成重命名预览</span>
            </span>
          )}
        </div>
      </div>

      <div className="max-h-72 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
        {visibleRows.length === 0 ? (
          <div className="px-3.5 py-6 text-center text-xs text-ink-muted space-y-2">
            <div>{rows.length === 0 ? '暂无预览项' : '当前过滤条件下没有发生名称变更的项目'}</div>
            {rows.length > 0 && onlyChanged && (
              <button
                type="button"
                onClick={() => setOnlyChanged(false)}
                className="inline-flex items-center justify-center rounded-md border border-slate-300 dark:border-zinc-700 bg-surface-base px-2.5 py-1 text-xs font-medium text-slate-700 dark:text-zinc-200 hover:border-blue-400 hover:text-blue-600 dark:hover:text-blue-300 transition-colors max-lg:min-h-[44px] max-lg:min-w-[44px]"
              >
                显示全部项目 ({rows.length})
              </button>
            )}
          </div>
        ) : (
          visibleRows.map((r) => {
            const diff = r.changed ? computeEdgeDiff(r.old_name, r.new_name) : null;
            return (
              <div
                key={r.id}
                className={`px-3.5 py-2.5 text-xs space-y-1 ${
                  r.conflict ? 'bg-surface-danger' : r.changed ? 'bg-surface-info/60' : ''
                }`}
              >
                <div className="flex items-start gap-2 min-w-0">
                  <span className="shrink-0 mt-0.5 inline-flex items-center justify-center rounded px-1.5 py-0.5 text-[10px] font-semibold leading-none bg-slate-200/80 dark:bg-zinc-800 text-ink-muted">
                    原
                  </span>
                  <div className="min-w-0 flex-1 font-mono break-all leading-relaxed text-ink-muted">
                    {diff ? (
                      <>
                        <span className="sr-only">{r.old_name}</span>
                        <span aria-hidden="true">
                          <span>{diff.prefix}</span>
                          {diff.oldMid && (
                            <span className="rounded px-0.5 bg-rose-500/15 text-rose-700 dark:bg-rose-500/20 dark:text-rose-300 line-through decoration-rose-500/70">
                              {diff.oldMid}
                            </span>
                          )}
                          <span>{diff.suffix}</span>
                        </span>
                      </>
                    ) : (
                      r.old_name
                    )}
                  </div>
                </div>

                <div className="flex items-start gap-2 min-w-0">
                  <span
                    className={`shrink-0 mt-0.5 inline-flex items-center justify-center rounded px-1.5 py-0.5 text-[10px] font-semibold leading-none ${
                      r.conflict
                        ? 'bg-rose-500/15 text-rose-700 dark:text-rose-300'
                        : r.changed
                          ? 'bg-blue-500/15 text-blue-700 dark:text-blue-300'
                          : 'bg-slate-200/80 dark:bg-zinc-800 text-ink-muted'
                    }`}
                  >
                    新
                  </span>
                  <div className="min-w-0 flex-1">
                    <div
                      className={`font-mono break-all leading-relaxed ${
                        r.conflict
                          ? 'text-ink-danger font-semibold'
                          : r.changed
                            ? 'text-slate-800 dark:text-zinc-100'
                            : 'text-ink-muted'
                      }`}
                    >
                      {diff ? (
                        <>
                          <span className="sr-only">{r.new_name}</span>
                          <span aria-hidden="true">
                            <span className="text-ink-muted">{diff.prefix}</span>
                            {diff.newMid && (
                              <span
                                className={`rounded px-0.5 font-semibold ${
                                  r.conflict
                                    ? 'bg-rose-500/20 text-rose-700 dark:text-rose-300'
                                    : 'bg-emerald-500/15 text-emerald-700 dark:bg-emerald-500/20 dark:text-emerald-300'
                                }`}
                              >
                                {diff.newMid}
                              </span>
                            )}
                            <span className="text-ink-muted">{diff.suffix}</span>
                          </span>
                        </>
                      ) : (
                        r.new_name
                      )}
                    </div>
                    {r.conflict && (
                      <div className="text-[11px] text-ink-danger mt-0.5">{r.conflict}</div>
                    )}
                  </div>
                </div>
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
