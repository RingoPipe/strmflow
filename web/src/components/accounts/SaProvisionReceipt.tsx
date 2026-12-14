import { CheckCircle2, XCircle } from 'lucide-react';
import type { SaProvisionRunReport } from '../../types';
import { Panel } from '../UiPrimitives';
import { CopySaEmailsBox } from './CopySaEmailsBox';

export function SaProvisionReceipt({
  report,
  notify,
}: {
  report: SaProvisionRunReport;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  return (
    <Panel
      title={
        <span className="inline-flex flex-wrap items-center gap-2">
          <span>执行回执</span>
          <span className="rounded-full bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] font-mono text-slate-600 dark:text-zinc-300">
            耗时 {(report.duration_ms / 1000).toFixed(1)}s
          </span>
          {report.cancelled && (
            <span className="rounded-full bg-amber-100 text-amber-800 px-2 py-0.5 text-[11px]">
              已手动停止
            </span>
          )}
        </span>
      }
    >
      <div className="space-y-4">
        <div className="flex flex-wrap gap-2 text-xs">
          {report.created_sa_count > 0 && (
            <span className="rounded-full border border-emerald-200 bg-emerald-50 dark:border-emerald-800 dark:bg-emerald-950/40 px-2.5 py-1 text-emerald-700 dark:text-emerald-300 font-medium">
              新签发 SA：{report.created_sa_count}
            </span>
          )}
          <span className="rounded-full border border-indigo-200 bg-indigo-50 dark:border-indigo-800 dark:bg-indigo-950/40 px-2.5 py-1 text-indigo-700 dark:text-indigo-300 font-medium">
            目标 SA 总数：{report.target_sa_emails.length}
          </span>
          {(report.group_members_added > 0 || report.group_members_skipped > 0) && (
            <span className="rounded-full border border-sky-200 bg-sky-50 dark:border-sky-800 dark:bg-sky-950/40 px-2.5 py-1 text-sky-700 dark:text-sky-300 font-medium">
              群组拉人：+{report.group_members_added}（跳过 {report.group_members_skipped}）
            </span>
          )}
          {(report.drive_perms_created > 0 ||
            report.drive_perms_updated > 0 ||
            report.drive_perms_skipped > 0) && (
            <span className="rounded-full border border-purple-200 bg-purple-50 dark:border-purple-800 dark:bg-purple-950/40 px-2.5 py-1 text-purple-700 dark:text-purple-300 font-medium">
              网盘权限：+{report.drive_perms_created} / 更新 {report.drive_perms_updated} / 跳过{' '}
              {report.drive_perms_skipped}
            </span>
          )}
          {report.errors.length > 0 && (
            <span className="rounded-full border border-red-200 bg-red-50 dark:border-red-800 dark:bg-red-950/40 px-2.5 py-1 text-red-700 dark:text-red-300 font-medium">
              告警/错误：{report.errors.length}
            </span>
          )}
        </div>

        {report.target_sa_emails.length > 0 && (
          <div className="rounded-xl border border-slate-200 dark:border-zinc-800 p-3.5 bg-white dark:bg-surface-canvas/40">
            <CopySaEmailsBox
              emails={report.target_sa_emails}
              groupEmail={report.group_email || undefined}
              notify={notify}
            />
          </div>
        )}

        {report.steps.length > 0 && (
          <div className="space-y-1.5">
            <div className="text-xs font-semibold text-slate-700 dark:text-zinc-300">
              执行步骤明细
            </div>
            <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 divide-y divide-slate-100 dark:divide-zinc-800/70">
              {report.steps.map((st, idx) => (
                <div
                  key={idx}
                  className="px-3 py-2 text-xs flex items-start gap-2 text-slate-700 dark:text-zinc-300"
                >
                  {st.ok ? (
                    <CheckCircle2 className="h-3.5 w-3.5 text-emerald-500 shrink-0 mt-0.5" />
                  ) : (
                    <XCircle className="h-3.5 w-3.5 text-red-500 shrink-0 mt-0.5" />
                  )}
                  <span>{st.message}</span>
                </div>
              ))}
            </div>
          </div>
        )}

        {report.errors.length > 0 && (
          <div className="rounded-lg border border-red-200/80 dark:border-red-800/70 bg-red-50/50 dark:bg-red-950/30 p-3 space-y-1">
            <div className="text-xs font-semibold text-red-700 dark:text-red-300">
              错误与跳过的条目
            </div>
            <ul className="list-disc pl-4 space-y-0.5 text-xs text-red-700 dark:text-red-300">
              {report.errors.map((err, i) => (
                <li key={i}>{err}</li>
              ))}
            </ul>
          </div>
        )}
      </div>
    </Panel>
  );
}
