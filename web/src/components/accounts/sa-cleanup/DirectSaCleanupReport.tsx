import { CheckCircle2, ExternalLink, ShieldAlert } from 'lucide-react';
import type { SaCleanupReport } from '../../../types/accounts';
import { CleanupStepRows } from '../../CleanupStageList';
import { toSafeHttpUrl } from '../gcpApiHelpers';

interface DirectSaCleanupReportProps {
  report: SaCleanupReport;
}

export function DirectSaCleanupReport({ report }: DirectSaCleanupReportProps) {
  const safeManageUrl = toSafeHttpUrl(report.free_group_manage_url);
  return (
    <div className="rounded-lg border border-border-default bg-surface-subtle/70 p-3 space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2 font-semibold text-slate-800 dark:text-zinc-100">
        <span className="inline-flex items-center gap-1.5">
          {report.dry_run ? (
            <ShieldAlert
              className="h-4 w-4 text-amber-600 dark:text-amber-400"
              aria-hidden="true"
            />
          ) : (
            <CheckCircle2
              className="h-4 w-4 text-emerald-600 dark:text-emerald-400"
              aria-hidden="true"
            />
          )}
          {report.dry_run
            ? '演练预览 (Dry-Run) 结果（尚未改动任何云端或本地数据）'
            : '联动清理已执行完成'}
        </span>
        <span className="font-mono text-[11px] text-ink-muted">耗时 {report.duration_ms} ms</span>
      </div>

      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-[11px]">
        <div className="rounded bg-surface-card px-2.5 py-1.5 border border-border-subtle">
          共享盘直加：
          <b>
            {report.dry_run
              ? report.drive_matched
              : `${report.drive_revoked}/${report.drive_matched}`}
          </b>
        </div>
        <div className="rounded bg-surface-card px-2.5 py-1.5 border border-border-subtle">
          域名群成员：
          <b>
            {report.dry_run
              ? report.org_group_members_matched
              : `${report.org_group_members_removed}/${report.org_group_members_matched}`}
          </b>
        </div>
        <div className="rounded bg-surface-card px-2.5 py-1.5 border border-border-subtle">
          GCP 云端 SA：
          <b>
            {report.dry_run
              ? report.gcp_sas_matched
              : `${report.gcp_sas_deleted}/${report.gcp_sas_matched}`}
          </b>
        </div>
        <div className="rounded bg-surface-card px-2.5 py-1.5 border border-border-subtle">
          本地 SA + 号池移出：
          <b>
            {report.dry_run
              ? report.local_sas_matched
              : `${report.local_sas_deleted}/${report.local_sas_matched}`}
          </b>
        </div>
      </div>

      {report.is_free_google_group && safeManageUrl && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border-default bg-surface-card px-2.5 py-2 text-[11px] text-slate-700 dark:text-zinc-300">
          <span>
            免费群组 <b>{report.org_group_email}</b> 需在 Google Groups 网页手动移出所选
            SA（已自动保留群组本身不动）：
          </span>
          <a
            href={safeManageUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex items-center gap-1 rounded bg-surface-accent px-2 py-1 text-ink-accent hover:opacity-90"
          >
            <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" /> 打开该群成员页
          </a>
        </div>
      )}

      <CleanupStepRows steps={report.steps} errors={report.errors} />
    </div>
  );
}
