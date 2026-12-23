import { Check, CheckCircle2 } from 'lucide-react';
import type { SaCleanupReport } from '../../../types/accounts';

interface PoolCleanupReportHeaderProps {
  report: SaCleanupReport;
  isDone: boolean;
  allCleanOk: boolean;
}

export function PoolCleanupReportHeader({
  report,
  isDone,
  allCleanOk,
}: PoolCleanupReportHeaderProps) {
  const summaryBadgeCls = allCleanOk
    ? 'rounded-full border border-border-success bg-surface-success px-2.5 py-0.5 font-medium text-ink-success'
    : 'rounded-full border border-border-default bg-surface-subtle px-2.5 py-0.5 font-medium text-slate-700 dark:text-zinc-200';

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 font-semibold text-sm">
          {allCleanOk ? (
            <CheckCircle2 className="h-5 w-5 text-emerald-600 dark:text-emerald-400 shrink-0" />
          ) : null}
          <span
            className={`tabular-nums ${
              allCleanOk
                ? 'text-emerald-800 dark:text-emerald-200'
                : 'text-slate-800 dark:text-zinc-100'
            }`}
          >
            {report.dry_run
              ? `预览结果：共匹配 ${report.total_matched} 项待清理（尚未改动任何云端或本地数据）`
              : `清理完成，共执行 ${report.total_executed} / ${report.total_matched} 项 · 耗时 ${(report.duration_ms / 1000).toFixed(1)}s`}
          </span>
        </div>
      </div>

      <div className="flex flex-wrap gap-2 text-[11px] tabular-nums">
        <span className={summaryBadgeCls}>
          共享盘收回{' '}
          {report.dry_run
            ? report.drive_matched
            : `${report.drive_revoked}/${report.drive_matched}`}
        </span>
        <span className={`${summaryBadgeCls} inline-flex items-center gap-1`}>
          <span>
            群组移出{' '}
            {report.dry_run
              ? report.org_group_members_matched
              : `${report.org_group_members_removed}/${report.org_group_members_matched}`}
          </span>
          {report.org_group_will_delete &&
            (report.dry_run ? (
              <span>+ 删群</span>
            ) : report.org_group_deleted ? (
              <span className="inline-flex items-center gap-0.5">
                + 已删群 <Check className="h-3.5 w-3.5 shrink-0" />
              </span>
            ) : (
              <span>+ 删群失败</span>
            ))}
        </span>
        <span className={summaryBadgeCls}>
          GCP SA{' '}
          {report.dry_run
            ? report.gcp_sas_matched
            : `${report.gcp_sas_deleted}/${report.gcp_sas_matched}`}
        </span>
        <span className={`${summaryBadgeCls} inline-flex items-center gap-1`}>
          <span>
            本地 SA{' '}
            {report.dry_run
              ? report.local_sas_matched
              : `${report.local_sas_deleted}/${report.local_sas_matched}`}
          </span>
          {report.pool_will_delete &&
            (report.dry_run ? (
              <span>+ 删池</span>
            ) : report.pool_deleted ? (
              <span className="inline-flex items-center gap-0.5">
                + 已删池 <Check className="h-3.5 w-3.5 shrink-0" />
              </span>
            ) : null)}
        </span>
      </div>

      {isDone &&
        report.gcp_sas_deleted > 0 &&
        report.local_sas_deleted === 0 &&
        !report.pool_deleted && (
          <div className="rounded-md border border-border-default bg-surface-card px-3 py-2 text-[11px] text-ink-muted leading-relaxed">
            云端 SA 已删除，本地记录尚未清理；可勾选上方「StrmFlow 本地记录清理」
            继续清理，或在号池删除弹窗中同步清理本地 SA。
          </div>
        )}

      {report.unbound_drives.length > 0 && (
        <div className="text-[11px] text-amber-700 dark:text-amber-300">
          删池后将自动解绑网盘（仅清除号池绑定，不影响网盘本身）：
          {report.unbound_drives.join('、')}
        </div>
      )}
    </>
  );
}
