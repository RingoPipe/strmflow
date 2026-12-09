import { CheckCircle2, XCircle } from 'lucide-react';
import type { PoolTestReport } from './poolListHelpers';

export interface PoolTestReportBannerProps {
  report: PoolTestReport;
}

export function PoolTestReportBanner({ report }: PoolTestReportBannerProps) {
  return (
    <div className="px-4 py-2.5 bg-slate-50/80 dark:bg-zinc-900/70 border-b border-slate-200/80 dark:border-zinc-800 space-y-1.5">
      <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
        最近测活结果：正常 {report.ok_count} / {report.total}
      </div>
      <div className="flex flex-wrap gap-2">
        {report.results.map((r) => (
          <span
            key={r.account_id}
            title={r.message}
            className={`inline-flex items-center gap-1 rounded border px-2 py-0.5 text-[11px] ${
              r.ok
                ? 'border-emerald-200 dark:border-emerald-800/70 bg-emerald-50/60 dark:bg-emerald-950/30 text-emerald-700 dark:text-emerald-300'
                : 'border-red-200 dark:border-red-800/70 bg-red-50/60 dark:bg-red-950/30 text-red-700 dark:text-red-300'
            }`}
          >
            {r.ok ? <CheckCircle2 className="h-3 w-3" /> : <XCircle className="h-3 w-3" />}
            <span>{r.name}</span>
            <span className="font-mono opacity-75">{r.latency_ms}ms</span>
          </span>
        ))}
      </div>
    </div>
  );
}
