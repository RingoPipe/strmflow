import { Check, X } from 'lucide-react';
import type { SaProvisionAuthMode, SaProvisionRunReport } from '../../../../types/accounts';
import { CopySaEmailsBox } from '../../CopySaEmailsBox';

export function PoolGrantReportCard({
  report,
  authMode,
}: {
  report: SaProvisionRunReport;
  authMode: SaProvisionAuthMode;
}) {
  return (
    <div className="space-y-3 rounded-lg border border-border-default p-3 bg-surface-subtle/50 text-xs">
      <div className="font-medium text-slate-800 dark:text-zinc-200">
        执行结果：群组 +{report.group_members_added} · 网盘权限 +{report.drive_perms_created} / 更新{' '}
        {report.drive_perms_updated} / 跳过 {report.drive_perms_skipped} · 错误{' '}
        {report.errors.length}
      </div>
      {report.target_sa_emails.length > 0 && authMode === 'free_group' && (
        <CopySaEmailsBox
          emails={report.target_sa_emails}
          groupEmail={report.group_email || undefined}
        />
      )}
      {report.steps.map((s, idx) => (
        <div key={idx} className="flex items-start gap-1.5 text-[11px] text-ink-muted">
          {s.ok ? (
            <Check className="h-3.5 w-3.5 shrink-0 mt-0.5 text-emerald-600 dark:text-emerald-400" />
          ) : (
            <X className="h-3.5 w-3.5 shrink-0 mt-0.5 text-red-600 dark:text-red-400" />
          )}
          <span>{s.message}</span>
        </div>
      ))}
    </div>
  );
}
