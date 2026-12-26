import { CheckCircle2, XCircle } from 'lucide-react';
import type { PoolTestReport } from './poolListHelpers';

interface PoolTestReportBannerProps {
  report: PoolTestReport;
}

export function PoolTestReportBanner({ report }: PoolTestReportBannerProps) {
  return (
    <div
      role="status"
      aria-live="polite"
      className="px-4 py-2.5 bg-surface-subtle/80 border-b border-border-subtle space-y-1.5"
    >
      <div className="text-xs font-medium text-ink-primary">
        最近测活结果：正常 {report.ok_count} / {report.total}
      </div>
      <div className="flex flex-wrap gap-2">
        {report.results.map((r) => (
          <span
            key={r.account_id}
            title={r.message}
            className={`inline-flex items-center gap-1 rounded border px-2 py-0.5 text-[11px] ${
              r.ok
                ? 'border-border-success bg-surface-success/70 text-ink-success'
                : 'border-border-danger bg-surface-danger/70 text-ink-danger'
            }`}
          >
            {r.ok ? (
              <CheckCircle2 className="h-3 w-3" aria-hidden="true" />
            ) : (
              <XCircle className="h-3 w-3" aria-hidden="true" />
            )}
            <span>{r.name}</span>
            <span className="font-mono tabular-nums opacity-75">{r.latency_ms}ms</span>
          </span>
        ))}
      </div>
    </div>
  );
}
