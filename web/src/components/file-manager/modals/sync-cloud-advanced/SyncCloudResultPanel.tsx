import { ArrowDown, ArrowUp } from 'lucide-react';
import type { SyncCloudResultPanelProps } from './types';

export function SyncCloudResultPanel({ result }: SyncCloudResultPanelProps) {
  return (
    <div className="rounded-lg border border-border-default overflow-hidden">
      <div
        role="status"
        aria-live="polite"
        className={`flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 text-xs font-medium border-b border-border-default ${
          result.dry_run
            ? 'bg-surface-subtle text-ink-primary font-medium'
            : 'bg-surface-success/70 text-ink-success'
        }`}
      >
        <span>
          {result.dry_run ? '预演结果（未写入磁盘）' : '同步执行完成'} · 目标：{result.output_dir}
        </span>
        <span className="inline-flex items-center gap-1 font-mono tabular-nums">
          <span>
            STRM +{result.strm_created}/~{result.strm_updated} · 元数据
          </span>
          <span className="inline-flex items-center gap-0.5">
            <ArrowDown className="h-3 w-3 shrink-0" aria-hidden="true" />
            {result.meta_downloaded}
          </span>
          <span>/</span>
          <span className="inline-flex items-center gap-0.5">
            <ArrowUp className="h-3 w-3 shrink-0" aria-hidden="true" />
            {result.meta_uploaded}
          </span>
          <span>
            · 跳过 {result.skipped}
            {result.failed > 0 ? ` · 失败 ${result.failed}` : ''}
          </span>
        </span>
      </div>
      {(result.messages.length > 0 || result.errors.length > 0) && (
        <div className="max-h-40 overflow-y-auto divide-y divide-border-subtle text-[11px] font-mono">
          {result.errors.map((err, i) => (
            <div
              key={`e-${i}`}
              role="alert"
              className="px-3.5 py-1.5 text-ink-danger bg-surface-danger"
            >
              [失败] {err}
            </div>
          ))}
          {result.messages.map((m, i) => {
            const [line1, line2] = m.split('\n');
            return (
              <div key={`m-${i}`} className="px-3.5 py-1.5 space-y-0.5">
                <div className="text-slate-700 dark:text-zinc-200 break-all">{line1}</div>
                {line2 && <div className="text-ink-success pl-3 break-all">{line2}</div>}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
