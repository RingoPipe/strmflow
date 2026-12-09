import {
  Check,
  CheckCircle2,
  Loader2,
} from 'lucide-react';
import { CleanupStepRows } from '../CleanupStageList';
import type { AccountPoolsController } from './useAccountPools';

export function PoolAuthCleanupReport({ ctrl }: { ctrl: AccountPoolsController }) {
  const {
    authBusy,
    cleanupRunMode,
    cleanupElapsedSec,
    cleanupLiveJob,
    cleanupReport,
    cleanupResultRef,
  } = ctrl;

  return (
    <>
                {authBusy && cleanupRunMode && (
                  <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3.5 space-y-2">
                    <div className="flex items-center justify-between gap-3">
                      <div className="flex items-center gap-2 text-xs font-semibold text-slate-800 dark:text-zinc-100">
                        <Loader2 className="h-4 w-4 animate-spin shrink-0 text-blue-600 dark:text-blue-400" />
                        <span>
                          {cleanupRunMode === 'execute'
                            ? '正在执行全链路云端与本地清理，请勿关闭窗口…'
                            : '正在扫描云端与本地待清理清单（只读 Dry-Run）…'}
                        </span>
                      </div>
                      <span className="font-mono text-xs font-semibold text-slate-600 dark:text-zinc-300 whitespace-nowrap">
                        已耗时 {cleanupElapsedSec}s
                      </span>
                    </div>
                    <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                      {cleanupLiveJob?.phase
                        ? `当前进度：${cleanupLiveJob.phase}`
                        : cleanupRunMode === 'execute'
                          ? '正在按顺序调用 Google Drive / 域名群组 / GCP IAM 接口逐项清理（通常耗时 20–60 秒）…'
                          : '正在查询共享盘权限、域名群组成员与 GCP 云端 SA 状态…'}
                    </div>
                    {cleanupLiveJob && typeof cleanupLiveJob.total === 'number' && cleanupLiveJob.total > 0 ? (
                      <div className="space-y-1">
                        <div className="h-2 w-full overflow-hidden rounded-full bg-slate-200 dark:bg-zinc-800">
                          <div
                            className="h-full rounded-full bg-blue-600 dark:bg-blue-400 transition-all duration-300"
                            style={{
                              width: `${Math.min(100, Math.round((cleanupLiveJob.processed / cleanupLiveJob.total) * 100))}%`,
                            }}
                          />
                        </div>
                        <div className="flex justify-between font-mono text-[10px] text-slate-500 dark:text-zinc-400">
                          <span>已完成 {cleanupLiveJob.processed} / {cleanupLiveJob.total}</span>
                          <span>{Math.min(100, Math.round((cleanupLiveJob.processed / cleanupLiveJob.total) * 100))}%</span>
                        </div>
                      </div>
                    ) : (
                      <div className="h-1.5 w-full overflow-hidden rounded-full bg-slate-200 dark:bg-zinc-800">
                        <div className="h-full w-1/3 rounded-full bg-blue-500 animate-pulse" />
                      </div>
                    )}
                  </div>
                )}

                {cleanupReport && (() => {
                  const isDone = !cleanupReport.dry_run;
                  const allCleanOk = isDone && cleanupReport.errors.length === 0;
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
                      ref={cleanupResultRef}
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
                            {cleanupReport.dry_run
                              ? `预览结果：共匹配 ${cleanupReport.total_matched} 项待清理（尚未改动任何云端或本地数据）`
                              : `全链路清理完成！共执行 ${cleanupReport.total_executed} / ${cleanupReport.total_matched} 项 · 耗时 ${(cleanupReport.duration_ms / 1000).toFixed(1)}s`}
                          </span>
                        </div>
                      </div>

                      <div className="flex flex-wrap gap-2 text-[11px]">
                        <span className={summaryBadgeCls}>
                          共享盘收回 {cleanupReport.dry_run ? cleanupReport.drive_matched : `${cleanupReport.drive_revoked}/${cleanupReport.drive_matched}`}
                        </span>
                        <span className={`${summaryBadgeCls} inline-flex items-center gap-1`}>
                          <span>
                            群组移出 {cleanupReport.dry_run ? cleanupReport.org_group_members_matched : `${cleanupReport.org_group_members_removed}/${cleanupReport.org_group_members_matched}`}
                          </span>
                          {cleanupReport.org_group_will_delete &&
                            (cleanupReport.dry_run ? (
                              <span>+ 删群</span>
                            ) : cleanupReport.org_group_deleted ? (
                              <span className="inline-flex items-center gap-0.5">
                                + 已删群 <Check className="h-3.5 w-3.5 shrink-0" />
                              </span>
                            ) : (
                              <span>+ 删群失败</span>
                            ))}
                        </span>
                        <span className={summaryBadgeCls}>
                          GCP SA {cleanupReport.dry_run ? cleanupReport.gcp_sas_matched : `${cleanupReport.gcp_sas_deleted}/${cleanupReport.gcp_sas_matched}`}
                        </span>
                        <span className={`${summaryBadgeCls} inline-flex items-center gap-1`}>
                          <span>
                            本地 SA {cleanupReport.dry_run ? cleanupReport.local_sas_matched : `${cleanupReport.local_sas_deleted}/${cleanupReport.local_sas_matched}`}
                          </span>
                          {cleanupReport.pool_will_delete &&
                            (cleanupReport.dry_run ? (
                              <span>+ 删池</span>
                            ) : cleanupReport.pool_deleted ? (
                              <span className="inline-flex items-center gap-0.5">
                                + 已删池 <Check className="h-3.5 w-3.5 shrink-0" />
                              </span>
                            ) : null)}
                        </span>
                      </div>

                      {isDone && cleanupReport.gcp_sas_deleted > 0 && cleanupReport.local_sas_deleted === 0 && !cleanupReport.pool_deleted && (
                        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 text-[11px] text-slate-600 dark:text-zinc-400 leading-relaxed">
                          云端 SA 已删除，本地记录尚未清理；可勾选上方阶段 4 继续清理，或在号池删除弹窗中同步清理本地 SA。
                        </div>
                      )}

                      {cleanupReport.unbound_drives.length > 0 && (
                        <div className="text-[11px] text-amber-700 dark:text-amber-300">
                          删池后将自动解绑网盘（仅清除号池绑定，不影响网盘本身）：
                          {cleanupReport.unbound_drives.join('、')}
                        </div>
                      )}

                      {cleanupReport.drive_items.length > 0 && (
                        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-auto">
                          <table className="w-full border-collapse text-xs">
                            <thead>
                              <tr>
                                <th className={cleanupThCls}>共享盘</th>
                                <th className={cleanupThCls}>类型</th>
                                <th className={cleanupThCls}>匹配邮箱</th>
                                <th className={cleanupThCls}>角色 / 状态</th>
                              </tr>
                            </thead>
                            <tbody>
                              {cleanupReport.drive_items.map((it, i) => (
                                <tr key={`${it.drive_id}-${it.permission_id}-${i}`} className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60">
                                  <td className={`${cleanupTdCls} whitespace-nowrap font-medium`}>{it.drive_name}</td>
                                  <td className={`${cleanupTdCls} whitespace-nowrap text-slate-500`}>{it.perm_type}</td>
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
                          </table>
                        </div>
                      )}

                      {cleanupReport.org_group_members.length > 0 && (
                        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-auto">
                          <table className="w-full border-collapse text-xs">
                            <thead>
                              <tr>
                                <th className={cleanupThCls}>域名群组</th>
                                <th className={cleanupThCls}>待移出 SA</th>
                                <th className={cleanupThCls}>状态</th>
                              </tr>
                            </thead>
                            <tbody>
                              {cleanupReport.org_group_members.map((m, i) => (
                                <tr key={`${m.member_email}-${i}`} className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60">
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
                          </table>
                        </div>
                      )}

                      {cleanupReport.gcp_sas.length > 0 && (
                        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-auto">
                          <table className="w-full border-collapse text-xs">
                            <thead>
                              <tr>
                                <th className={cleanupThCls}>GCP 项目</th>
                                <th className={cleanupThCls}>云端 SA 邮箱</th>
                                <th className={cleanupThCls}>云端状态</th>
                              </tr>
                            </thead>
                            <tbody>
                              {cleanupReport.gcp_sas.map((g, i) => (
                                <tr key={`${g.project_id}-${g.sa_email}-${i}`} className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60">
                                  <td className={`${cleanupTdCls} font-mono text-[11px] whitespace-nowrap`}>
                                    {g.project_id}
                                  </td>
                                  <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>
                                    {g.sa_email}
                                  </td>
                                  <td className={`${cleanupTdCls} whitespace-nowrap`}>
                                    {g.deleted ? (
                                      <span className={okPillCls}>
                                        <Check className="h-3.5 w-3.5 shrink-0" />
                                        <span>已删除</span>
                                      </span>
                                    ) : !g.exists_in_gcp ? (
                                      <span className="inline-flex items-center whitespace-nowrap rounded-full bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] text-slate-500">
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
                          </table>
                        </div>
                      )}

                      {cleanupReport.local_sas.length > 0 && (
                        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-auto">
                          <table className="w-full border-collapse text-xs">
                            <thead>
                              <tr>
                                <th className={cleanupThCls}>本地 SA</th>
                                <th className={cleanupThCls}>邮箱</th>
                                <th className={cleanupThCls}>处理</th>
                              </tr>
                            </thead>
                            <tbody>
                              {cleanupReport.local_sas.map((ls) => (
                                <tr key={ls.account_id} className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60">
                                  <td className={`${cleanupTdCls} whitespace-nowrap`}>{ls.name}</td>
                                  <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>
                                    {ls.email}
                                  </td>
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
                          </table>
                        </div>
                      )}

                      <CleanupStepRows steps={cleanupReport.steps} errors={cleanupReport.errors} />
                    </div>
                  );
                })()}
    </>
  );
}
