import React from 'react';
import { Check, CheckCircle2 } from 'lucide-react';
import type { SaCleanupReport } from '../../../types';
import { CleanupStepRows } from '../../CleanupStageList';
import { ScrollableTable } from '../../UiPrimitives';
import { stickyHeaderScrollCls } from '../../ui/styles';

export function PoolCleanupDetailedReport({
  report,
  resultRef,
}: {
  report: SaCleanupReport;
  resultRef: React.RefObject<HTMLDivElement>;
}) {
  const isDone = !report.dry_run;
  const allCleanOk = isDone && report.errors.length === 0;
  const cleanupThCls =
    'sticky top-0 z-10 px-3 py-2 text-left text-[11px] font-semibold text-slate-600 dark:text-zinc-300 bg-slate-100 dark:bg-zinc-900 border-b border-slate-200 dark:border-zinc-800 whitespace-nowrap';
  const cleanupTdCls =
    'px-3 py-2 text-xs text-slate-800 dark:text-zinc-200 border-b border-slate-100 dark:border-zinc-800/70 align-middle';
  const summaryBadgeCls = allCleanOk
    ? 'rounded-full border border-emerald-200 dark:border-emerald-800/80 bg-emerald-100/90 dark:bg-emerald-950/60 px-2.5 py-0.5 font-medium text-emerald-800 dark:text-emerald-200'
    : 'rounded-full border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-800 px-2.5 py-0.5 font-medium text-slate-700 dark:text-zinc-200';
  const okPillCls =
    'inline-flex items-center gap-1 whitespace-nowrap rounded-full bg-emerald-100 dark:bg-emerald-950/70 border border-emerald-200 dark:border-emerald-800 px-2 py-0.5 text-[11px] font-semibold text-emerald-700 dark:text-emerald-300';
  const waitPillCls =
    'inline-flex items-center whitespace-nowrap rounded-full bg-amber-50 dark:bg-amber-950/50 border border-amber-200 dark:border-amber-800/70 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:text-amber-300';
  const errPillCls =
    'inline-flex items-center whitespace-nowrap rounded-full bg-red-100 dark:bg-red-950/70 border border-red-200 dark:border-red-800 px-2 py-0.5 text-[11px] font-medium text-red-700 dark:text-red-300';

  return (
    <div
      ref={resultRef}
      className={`rounded-lg border overflow-hidden space-y-3 p-3.5 text-xs ${
        allCleanOk
          ? 'border-emerald-300 dark:border-emerald-700/80 bg-emerald-50/70 dark:bg-emerald-950/20'
          : isDone
            ? 'border-amber-300 dark:border-amber-700/80 bg-amber-50/60 dark:bg-amber-950/20'
            : 'border-slate-200 dark:border-zinc-800 bg-slate-50/60 dark:bg-zinc-900/40'
      }`}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 font-semibold text-sm">
          {allCleanOk ? (
            <CheckCircle2 className="h-5 w-5 text-emerald-600 dark:text-emerald-400 shrink-0" />
          ) : null}
          <span
            className={
              allCleanOk
                ? 'text-emerald-800 dark:text-emerald-200'
                : 'text-slate-800 dark:text-zinc-100'
            }
          >
            {report.dry_run
              ? `预览结果：共匹配 ${report.total_matched} 项待清理（尚未改动任何云端或本地数据）`
              : `全链路清理完成！共执行 ${report.total_executed} / ${report.total_matched} 项 · 耗时 ${(report.duration_ms / 1000).toFixed(1)}s`}
          </span>
        </div>
      </div>

      <div className="flex flex-wrap gap-2 text-[11px]">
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
          <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 text-[11px] text-slate-600 dark:text-zinc-400 leading-relaxed">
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

      {report.drive_items.length > 0 && (
        <ScrollableTable
          label="共享盘权限回收清单"
          tableClassName="w-full border-collapse text-xs"
          className={`rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-y-auto ${stickyHeaderScrollCls}`}
        >
          <thead>
            <tr>
              <th scope="col" className={cleanupThCls}>
                共享盘
              </th>
              <th scope="col" className={cleanupThCls}>
                类型
              </th>
              <th scope="col" className={cleanupThCls}>
                匹配邮箱
              </th>
              <th scope="col" className={cleanupThCls}>
                角色 / 状态
              </th>
            </tr>
          </thead>
          <tbody>
            {report.drive_items.map((it, i) => (
              <tr
                key={`${it.drive_id}-${it.permission_id}-${i}`}
                className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60"
              >
                <td className={`${cleanupTdCls} whitespace-nowrap font-medium`}>{it.drive_name}</td>
                <td className={`${cleanupTdCls} whitespace-nowrap text-ink-muted`}>
                  {it.perm_type}
                </td>
                <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>{it.email}</td>
                <td className={`${cleanupTdCls} whitespace-nowrap`}>
                  {it.revoked ? (
                    <span className={okPillCls}>
                      <Check className="h-3.5 w-3.5 shrink-0" />
                      <span>{it.role} · 已收回</span>
                    </span>
                  ) : it.error ? (
                    <span className={errPillCls}>{it.error}</span>
                  ) : (
                    <span className={waitPillCls}>{it.role} · 待收回</span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </ScrollableTable>
      )}

      {report.org_group_members.length > 0 && (
        <ScrollableTable
          label="域名群组待移出成员清单"
          tableClassName="w-full border-collapse text-xs"
          className={`rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-y-auto ${stickyHeaderScrollCls}`}
        >
          <thead>
            <tr>
              <th scope="col" className={cleanupThCls}>
                域名群组
              </th>
              <th scope="col" className={cleanupThCls}>
                待移出 SA
              </th>
              <th scope="col" className={cleanupThCls}>
                状态
              </th>
            </tr>
          </thead>
          <tbody>
            {report.org_group_members.map((m, i) => (
              <tr
                key={`${m.member_email}-${i}`}
                className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60"
              >
                <td className={`${cleanupTdCls} font-mono text-[11px] whitespace-nowrap`}>
                  {m.group_email}
                </td>
                <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>
                  {m.member_email}
                </td>
                <td className={`${cleanupTdCls} whitespace-nowrap`}>
                  {m.removed ? (
                    <span className={okPillCls}>
                      <Check className="h-3.5 w-3.5 shrink-0" />
                      <span>已移出</span>
                    </span>
                  ) : m.error ? (
                    <span className={errPillCls}>{m.error}</span>
                  ) : (
                    <span className={waitPillCls}>待移出</span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </ScrollableTable>
      )}

      {report.gcp_sas.length > 0 && (
        <ScrollableTable
          label="GCP 云端 SA 清理清单"
          tableClassName="w-full border-collapse text-xs"
          className={`rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-y-auto ${stickyHeaderScrollCls}`}
        >
          <thead>
            <tr>
              <th scope="col" className={cleanupThCls}>
                GCP 项目
              </th>
              <th scope="col" className={cleanupThCls}>
                云端 SA 邮箱
              </th>
              <th scope="col" className={cleanupThCls}>
                云端状态
              </th>
            </tr>
          </thead>
          <tbody>
            {report.gcp_sas.map((g, i) => (
              <tr
                key={`${g.project_id}-${g.sa_email}-${i}`}
                className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60"
              >
                <td className={`${cleanupTdCls} font-mono text-[11px] whitespace-nowrap`}>
                  {g.project_id}
                </td>
                <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>{g.sa_email}</td>
                <td className={`${cleanupTdCls} whitespace-nowrap`}>
                  {g.deleted ? (
                    <span className={okPillCls}>
                      <Check className="h-3.5 w-3.5 shrink-0" />
                      <span>已删除</span>
                    </span>
                  ) : !g.exists_in_gcp ? (
                    <span className="inline-flex items-center whitespace-nowrap rounded-full bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] text-ink-muted">
                      云端已不存在
                    </span>
                  ) : g.error ? (
                    <span className={errPillCls}>{g.error}</span>
                  ) : (
                    <span className={waitPillCls}>云端存在 · 待删除</span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </ScrollableTable>
      )}

      {report.local_sas.length > 0 && (
        <ScrollableTable
          label="本地 SA 清理清单"
          tableClassName="w-full border-collapse text-xs"
          className={`rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-y-auto ${stickyHeaderScrollCls}`}
        >
          <thead>
            <tr>
              <th scope="col" className={cleanupThCls}>
                本地 SA
              </th>
              <th scope="col" className={cleanupThCls}>
                邮箱
              </th>
              <th scope="col" className={cleanupThCls}>
                处理
              </th>
            </tr>
          </thead>
          <tbody>
            {report.local_sas.map((ls) => (
              <tr key={ls.account_id} className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60">
                <td className={`${cleanupTdCls} whitespace-nowrap`}>{ls.name}</td>
                <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>{ls.email}</td>
                <td className={`${cleanupTdCls} whitespace-nowrap`}>
                  {ls.deleted ? (
                    <span className={okPillCls}>
                      <Check className="h-3.5 w-3.5 shrink-0" />
                      <span>已删除</span>
                    </span>
                  ) : ls.will_delete ? (
                    <span className={waitPillCls}>待删除</span>
                  ) : ls.used_as_drive_primary ? (
                    <span className="inline-flex items-center whitespace-nowrap rounded-full bg-blue-50 dark:bg-blue-950/60 px-2 py-0.5 text-[11px] text-blue-700 dark:text-blue-300">
                      保护跳过（网盘主号/Push号）
                    </span>
                  ) : (
                    <span className="inline-flex items-center whitespace-nowrap rounded-full bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] text-slate-600 dark:text-zinc-300">
                      保护跳过（其他号池仍引用）
                    </span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </ScrollableTable>
      )}

      <CleanupStepRows steps={report.steps} errors={report.errors} />
    </div>
  );
}
