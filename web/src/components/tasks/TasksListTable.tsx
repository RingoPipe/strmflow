import { ChevronDown, Copy, Edit3, Loader2, Plus, Square, Trash2 } from 'lucide-react';
import type {
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
  SyncTask,
  SyncTriggerMode,
} from '../../types';
import { api } from '../../api';
import {
  autoMetaDownloadStreams,
  formatPerAccountLoad,
  recommendedMetaDownloadStreamCap,
  resolveCarrierSummary,
} from '../../utils/streamCalibration';
import {
  FilterSelect,
  Panel,
  SearchField,
  Switch,
  Toolbar,
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  selectInlineCls,
  stickyActionTdCls,
  stickyActionThCls,
  tableTdCls,
  tableThCls,
  useConfirm,
} from '../UiPrimitives';
import type { DryRunMenuState } from './DryRunMenu';
import { getEffectiveMappings } from './taskFormHelpers';
import { getErrorMessage } from '../../utils/error';

export function TasksListTable({
  tasks,
  filtered,
  drives,
  pools,
  accounts,
  activeJobs,
  kw,
  statusFilter,
  driveFilter,
  runningTaskId,
  runningLabel,
  dryRunMenu,
  onKwChange,
  onStatusFilterChange,
  onDriveFilterChange,
  onCreateNew,
  onEditTask,
  onCloneTask,
  onRunTask,
  onToggleDryRunMenu,
  onRefreshAll,
  onTriggerJobPoll,
  notify,
}: {
  tasks: SyncTask[];
  filtered: SyncTask[];
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  activeJobs: ActiveJob[];
  kw: string;
  statusFilter: 'all' | 'on' | 'off';
  driveFilter: string;
  runningTaskId: string;
  runningLabel: string;
  dryRunMenu: DryRunMenuState | null;
  onKwChange: (value: string) => void;
  onStatusFilterChange: (value: 'all' | 'on' | 'off') => void;
  onDriveFilterChange: (value: string) => void;
  onCreateNew: () => void;
  onEditTask: (task: SyncTask) => void;
  onCloneTask: (task: SyncTask) => void;
  onRunTask: (task: SyncTask, mode: SyncTriggerMode, dryRun: boolean) => void;
  onToggleDryRunMenu: (next: DryRunMenuState | null) => void;
  onRefreshAll: () => Promise<void>;
  onTriggerJobPoll: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const confirmDialog = useConfirm();
  return (
    <>
      <Toolbar
        left={
          <>
            <div className="inline-flex rounded-lg border border-slate-200/90 dark:border-zinc-800 surface-card p-0.5 text-xs shadow-card">
              {[
                { k: 'all' as const, label: `全部 (${tasks.length})` },
                {
                  k: 'on' as const,
                  label: `启用 (${tasks.filter((x) => x.enabled).length})`,
                },
                {
                  k: 'off' as const,
                  label: `停用 (${tasks.filter((x) => !x.enabled).length})`,
                },
              ].map((s) => (
                <button
                  key={s.k}
                  type="button"
                  onClick={() => onStatusFilterChange(s.k)}
                  className={`rounded-md px-2.5 py-2.5 lg:py-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 font-medium transition-all duration-150 active:scale-[0.98] tabular-nums ${
                    statusFilter === s.k
                      ? 'bg-blue-600 text-white shadow-sm shadow-blue-600/20'
                      : 'text-slate-600 dark:text-zinc-400 hover:text-slate-900 dark:hover:text-zinc-100 hover:bg-slate-100/75 dark:hover:bg-zinc-800/75'
                  }`}
                >
                  {s.label}
                </button>
              ))}
            </div>

            <FilterSelect
              label="按网盘筛选"
              value={driveFilter}
              onChange={(e) => onDriveFilterChange(e.target.value)}
              className={`${selectInlineCls} w-40`}
            >
              <option value="">全部网盘</option>
              {drives.map((d) => (
                <option key={d.drive_id} value={d.drive_id}>
                  {d.drive_name}
                </option>
              ))}
            </FilterSelect>

            <SearchField
              value={kw}
              onChange={onKwChange}
              label="搜索任务名或输出路径"
              placeholder="搜索任务名或输出路径..."
              className="w-56"
            />
          </>
        }
        right={
          <button type="button" onClick={onCreateNew} className={btnPrimaryCls}>
            <Plus className="h-3.5 w-3.5" /> 新建任务
          </button>
        }
      />

      <Panel noPad>
        <div className="overflow-x-auto">
          <table className="w-full border-collapse">
            <thead>
              <tr>
                <th className={`${tableThCls} w-14`}>启用</th>
                <th className={tableThCls}>任务 / 源网盘</th>
                <th className={tableThCls}>目录映射 (源目录 → 本地输出)</th>
                <th className={tableThCls}>模式 / 调度</th>
                <th className={tableThCls}>最近状态</th>
                <th className={stickyActionThCls}>操作</th>
              </tr>
            </thead>
            <tbody>
              {filtered.length === 0 ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-xs text-ink-muted">
                    暂无匹配的同步任务
                  </td>
                </tr>
              ) : (
                filtered.map((t) => {
                  const drv = drives.find((d) => d.drive_id === t.drive_id);
                  const boundPool = drv?.pool_id
                    ? pools.find((p) => p.id === drv.pool_id)
                    : undefined;
                  const carrier = resolveCarrierSummary(
                    drv?.pool_id,
                    drv?.account_id,
                    pools,
                    accounts
                  );
                  const poolSize = carrier.accountCount;
                  const isLocalMeta = t.meta_download_source === 'local_mount';
                  const isAutoConc = !t.num_threads || t.num_threads <= 0;
                  const dlRecCap = recommendedMetaDownloadStreamCap(
                    carrier.accountCount,
                    carrier.projectCount
                  );
                  const effMetaConc = isAutoConc
                    ? autoMetaDownloadStreams(
                        carrier.accountCount,
                        carrier.projectCount,
                        isLocalMeta,
                        t.meta_download_cap || 0
                      )
                    : t.num_threads;
                  const mappings = getEffectiveMappings(t);
                  const shortStatus =
                    !t.last_status || t.last_status.includes('可点击') ? '未运行' : t.last_status;
                  const activeJob = activeJobs.find(
                    (j) =>
                      (j.kind === 'task_sync' && j.target_id === t.id) ||
                      (j.kind === 'drive_incremental' && t.drive_id && j.target_id === t.drive_id)
                  );
                  const isTaskBusy = Boolean(activeJob) || runningTaskId === t.id;
                  return (
                    <tr
                      key={t.id}
                      className="group/row hover:bg-slate-50/90 dark:hover:bg-zinc-800/55 transition-colors duration-150"
                    >
                      <td className={tableTdCls}>
                        <Switch
                          checked={t.enabled}
                          ariaLabel={`启用任务 ${t.name}`}
                          onChange={async (v) => {
                            await api.updateTask(t.id, { ...t, enabled: v });
                            await onRefreshAll();
                          }}
                        />
                      </td>
                      <td className={`${tableTdCls} whitespace-nowrap`}>
                        <div className="font-semibold text-slate-900 dark:text-zinc-100">
                          {t.name}
                        </div>
                        <div className="mt-0.5 text-xs text-ink-muted">
                          {drv?.drive_name || (t.drive_id ? t.drive_id : '纯本地挂载目录')}
                        </div>
                        {t.drive_id && (
                          <div className="mt-1 flex flex-wrap items-center gap-1">
                            {boundPool ? (
                              <span
                                title={`已自动继承网盘绑定的号池「${boundPool.name}」（${poolSize} 账号）`}
                                className="inline-flex items-center rounded bg-indigo-50 dark:bg-indigo-950/60 border border-indigo-200/80 dark:border-indigo-800/70 px-1.5 py-0.5 text-[10px] font-medium text-indigo-700 dark:text-indigo-300"
                              >
                                {boundPool.name} ({poolSize})
                              </span>
                            ) : (
                              <span className="inline-flex items-center rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-ink-muted">
                                单主账号
                              </span>
                            )}
                            {t.download_missing_meta ? (
                              <span
                                title={
                                  isAutoConc
                                    ? `元数据下载流自动适配：${
                                        isLocalMeta
                                          ? '本地挂载模式温和 4 流'
                                          : `Drive API 当前自动 ${effMetaConc} 流（推荐上限 ${dlRecCap} 流 · 均摊 ${formatPerAccountLoad(effMetaConc, carrier.accountCount)}）`
                                      }`
                                    : `元数据下载流手动指定为 ${effMetaConc} 流（推荐上限 ${dlRecCap} 流）`
                                }
                                className={`inline-flex items-center rounded border px-1.5 py-0.5 text-[10px] font-medium ${
                                  isAutoConc
                                    ? 'bg-emerald-50 dark:bg-emerald-950/50 border-emerald-200/80 dark:border-emerald-800/70 text-emerald-700 dark:text-emerald-300'
                                    : 'bg-slate-50 dark:bg-zinc-900 border-slate-200 dark:border-zinc-700 text-slate-600 dark:text-zinc-300'
                                }`}
                              >
                                下载{' '}
                                {isAutoConc ? `自动 ${effMetaConc}流` : `手动 ${effMetaConc}流`}
                              </span>
                            ) : (
                              <span className="inline-flex items-center rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-ink-muted">
                                仅 STRM
                              </span>
                            )}
                          </div>
                        )}
                      </td>
                      <td className={`${tableTdCls} max-w-md`}>
                        <div className="flex flex-wrap gap-1">
                          {mappings.slice(0, 2).map((m, idx) => (
                            <span
                              key={idx}
                              className="inline-flex items-center rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 px-1.5 py-0.5 font-mono text-xs text-slate-700 dark:text-zinc-300 max-w-xs truncate"
                            >
                              {m.cloud_path || '/'}
                              {m.strm_sub_dir ? ` → ${m.strm_sub_dir}` : ''}
                            </span>
                          ))}
                          {mappings.length > 2 && (
                            <span className="rounded bg-blue-50 dark:bg-blue-950/60 px-1.5 py-0.5 text-xs text-blue-600 dark:text-blue-400">
                              +{mappings.length - 2}
                            </span>
                          )}
                        </div>
                        <div
                          title={t.strm_output_dir}
                          className="mt-1 font-mono text-[11px] text-ink-muted truncate max-w-sm"
                        >
                          输出: {t.strm_output_dir}
                        </div>
                      </td>
                      <td className={`${tableTdCls} whitespace-nowrap`}>
                        <div className="text-xs font-medium text-slate-700 dark:text-zinc-200">
                          {t.strm_mode === 'local'
                            ? '本地路径'
                            : `${t.cloud_link_type.toUpperCase()} 直链`}
                        </div>
                        <div className="mt-0.5 text-[11px] text-ink-muted">
                          {[
                            t.realtime_webhook_enabled && 'Webhook',
                            t.poll_interval_seconds > 0 && `${t.poll_interval_seconds}s轮询`,
                          ]
                            .filter(Boolean)
                            .join(' + ') || '手动触发'}
                        </div>
                      </td>
                      <td className={`${tableTdCls} whitespace-nowrap`}>
                        {isTaskBusy ? (
                          <div className="inline-flex items-center gap-1.5">
                            <div className="inline-flex items-center gap-1.5 rounded-md border border-blue-200 dark:border-blue-800 bg-blue-50 dark:bg-blue-950/50 px-2 py-1 text-xs text-blue-700 dark:text-blue-300">
                              <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />
                              <div className="max-w-[180px] truncate">
                                <span className="font-semibold">
                                  {activeJob?.state === 'cancelling'
                                    ? '停止中'
                                    : activeJob?.action_label || runningLabel || '执行中'}
                                </span>
                                {activeJob?.phase ? ` · ${activeJob.phase}` : '...'}
                              </div>
                            </div>
                            {activeJob?.can_cancel && activeJob.state !== 'cancelling' && (
                              <button
                                type="button"
                                onClick={async () => {
                                  if (
                                    !(await confirmDialog({
                                      title: '停止同步任务',
                                      message: `确认停止任务「${t.name}」？\n已生成的 STRM 会保留，并跳过孤儿清理。`,
                                      confirmLabel: '确认停止',
                                    }))
                                  ) {
                                    return;
                                  }
                                  try {
                                    await api.cancelJob(activeJob.id);
                                    notify('info', `正在安全停止「${t.name}」...`);
                                    onTriggerJobPoll();
                                  } catch (e: unknown) {
                                    notify('error', getErrorMessage(e));
                                  }
                                }}
                                className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded border border-red-200 dark:border-red-800 bg-white dark:bg-zinc-900 px-2 py-1 text-xs font-medium text-red-600 dark:text-red-300 hover:bg-red-50 dark:hover:bg-red-950/50 transition-colors"
                              >
                                <Square className="h-3 w-3" /> 停止
                              </button>
                            )}
                          </div>
                        ) : (
                          <>
                            <div className="font-mono text-xs text-slate-600 dark:text-zinc-300 max-w-[180px] truncate">
                              {shortStatus}
                            </div>
                            {t.last_run_at && (
                              <div className="mt-0.5 font-mono text-[11px] text-ink-muted">
                                {new Date(t.last_run_at).toLocaleString()}
                              </div>
                            )}
                          </>
                        )}
                      </td>
                      <td className={stickyActionTdCls}>
                        <div className="inline-flex items-center gap-1.5">
                          {t.drive_id && (
                            <>
                              <button
                                type="button"
                                title="按本地 SQLite 目录树快照对账同步，不重新拉取 Google Drive"
                                disabled={isTaskBusy}
                                onClick={() => onRunTask(t, 'full_tree', false)}
                                className={btnGhostCls}
                              >
                                树同步
                              </button>
                              <button
                                type="button"
                                title="仅拉取网盘最新变更并增量同步"
                                disabled={isTaskBusy}
                                onClick={() => onRunTask(t, 'incremental_api', false)}
                                className={btnGhostCls}
                              >
                                增量
                              </button>
                            </>
                          )}
                          {t.local_mount_root && (
                            <button
                              type="button"
                              title="直接遍历本地 Rclone 挂载目录执行对账"
                              disabled={isTaskBusy}
                              onClick={() => onRunTask(t, 'full_local', false)}
                              className={btnGhostCls}
                            >
                              扫本地
                            </button>
                          )}
                          <button
                            type="button"
                            disabled={isTaskBusy}
                            aria-haspopup="menu"
                            aria-expanded={dryRunMenu?.task.id === t.id}
                            onClick={(e) => {
                              if (dryRunMenu?.task.id === t.id) {
                                onToggleDryRunMenu(null);
                                return;
                              }
                              const triggerEl = e.currentTarget;
                              const rect = triggerEl.getBoundingClientRect();
                              const menuW = 164;
                              const left = Math.max(
                                8,
                                Math.min(window.innerWidth - menuW - 8, rect.right - menuW)
                              );
                              const top = Math.min(window.innerHeight - 130, rect.bottom + 4);
                              onToggleDryRunMenu({ task: t, top, left, triggerEl });
                            }}
                            className={btnGhostCls}
                          >
                            演练 <ChevronDown className="h-3 w-3" aria-hidden="true" />
                          </button>
                          <button
                            type="button"
                            onClick={() => onEditTask(t)}
                            className={btnGhostCls}
                          >
                            <Edit3 className="h-3 w-3" /> 编辑
                          </button>
                          <button
                            type="button"
                            onClick={() => onCloneTask(t)}
                            className={btnGhostCls}
                            title="克隆任务"
                          >
                            <Copy className="h-3 w-3" />
                          </button>
                          <button
                            type="button"
                            onClick={async () => {
                              if (
                                !(await confirmDialog({
                                  title: '删除同步任务',
                                  message: `确认删除任务「${t.name}」？`,
                                  confirmLabel: '确认删除',
                                }))
                              ) {
                                return;
                              }
                              await api.deleteTask(t.id);
                              await onRefreshAll();
                            }}
                            className={btnDangerCls}
                            title="删除任务"
                            aria-label={`删除任务 ${t.name}`}
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>
      </Panel>
    </>
  );
}
