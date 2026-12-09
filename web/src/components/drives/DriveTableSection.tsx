import {
  AlertTriangle,
  Eye,
  Layers,
  Loader2,
  Pause,
  Pencil,
  Play,
  RefreshCw,
  Square,
  Trash2,
} from 'lucide-react';
import { api } from '../../api';
import {
  recommendedTreeStreamCap,
  resolveCarrierSummary,
} from '../../utils/streamCalibration';
import {
  Panel,
  StatusDot,
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  stickyActionTdCls,
  stickyActionThCls,
  tableTdCls,
  tableThCls,
  useConfirm,
} from '../UiPrimitives';
import { DriveJobClock } from './driveHelpers';
import type { DriveTreeController } from './useDriveTree';

export function DriveTableSection({ ctrl }: { ctrl: DriveTreeController }) {
  const confirmDialog = useConfirm();
  const {
    drives,
    accounts,
    pools,
    jobsFetchedAt,
    onRefreshAll,
    onTriggerJobPoll,
    notify,
    setSubTab,
    pendingJobs,
    setPendingJobs,
    setSelectedMap,
    openEditDriveModal,
    browseDrive,
    loadDuplicates,
    controlDriveJob,
    driveActiveJobs,
    driveJobById,
  } = ctrl;

  return (
        <div className="space-y-3">
          {(driveActiveJobs.length > 0 || Object.keys(pendingJobs).length > 0) && (
            <div className="rounded-xl border border-blue-200/85 dark:border-blue-900/70 bg-blue-50/65 dark:bg-blue-950/30 p-3.5 space-y-2.5 animate-tab-enter">
              <div className="flex items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-2 font-semibold text-blue-900 dark:text-blue-200">
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-600 dark:text-blue-400" />
                  <span>
                    网盘同步进行中（
                    {
                      new Set([
                        ...driveActiveJobs.map((j) => j.target_id),
                        ...Object.keys(pendingJobs),
                      ]).size
                    }{' '}
                    个活跃任务）
                  </span>
                </div>
                <span className="text-[11px] text-blue-700/80 dark:text-blue-300/80">
                  每页实时刷新 · 完成后自动更新节点数与游标
                </span>
              </div>

              <div className="grid grid-cols-1 lg:grid-cols-2 gap-2.5">
                {driveActiveJobs.map((job) => {
                  const isPaused = job.state === 'paused';
                  const isCancelling = job.state === 'cancelling';
                  const hasTotal = typeof job.total === 'number' && job.total > 0;
                  const pct = hasTotal
                    ? job.phase.includes('写入 SQLite')
                      ? 99
                      : Math.min(98, Math.round((job.processed / (job.total as number)) * 100))
                    : null;

                  return (
                    <div
                      key={job.id}
                      className={`rounded-lg border surface-card p-3 space-y-2 transition-colors duration-150 ${
                        isPaused
                          ? 'border-amber-300/90 dark:border-amber-700/80'
                          : 'border-blue-200/85 dark:border-blue-800/70'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2 text-xs">
                        <div className="flex items-center gap-1.5 min-w-0">
                          <span className="font-semibold text-slate-900 dark:text-zinc-100 truncate">
                            {job.target_name}
                          </span>
                          <span
                            className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium ${
                              isPaused
                                ? 'bg-amber-100 dark:bg-amber-900/70 text-amber-800 dark:text-amber-200'
                                : 'bg-blue-100 dark:bg-blue-900/70 text-blue-700 dark:text-blue-200'
                            }`}
                          >
                            {isPaused ? '已暂停' : isCancelling ? '停止中' : job.action_label}
                          </span>
                        </div>
                        <div className="flex items-center gap-2 shrink-0">
                          <div className="flex items-center gap-1.5 font-mono text-[11px] text-slate-500 dark:text-zinc-400">
                            <DriveJobClock job={job} fetchedAt={jobsFetchedAt} showSpeed />
                            {pct !== null && (
                              <span
                                className={`font-semibold ${
                                  isPaused
                                    ? 'text-amber-600 dark:text-amber-400'
                                    : 'text-blue-600 dark:text-blue-400'
                                }`}
                              >
                                ~{pct}%
                              </span>
                            )}
                          </div>
                          {!isCancelling && job.can_pause && (
                            <button
                              type="button"
                              onClick={() =>
                                void controlDriveJob(job, isPaused ? 'resume' : 'pause')
                              }
                              className="inline-flex items-center gap-1 rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] font-medium text-slate-700 dark:text-zinc-200 hover:border-blue-400 hover:text-blue-600 transition-colors"
                            >
                              {isPaused ? (
                                <>
                                  <Play className="h-2.5 w-2.5" /> 继续
                                </>
                              ) : (
                                <>
                                  <Pause className="h-2.5 w-2.5" /> 暂停
                                </>
                              )}
                            </button>
                          )}
                          {!isCancelling && job.can_cancel && (
                            <button
                              type="button"
                              onClick={() => void controlDriveJob(job, 'cancel')}
                              className="inline-flex items-center gap-1 rounded border border-red-200 dark:border-red-800/80 bg-red-50/60 dark:bg-red-950/40 px-1.5 py-0.5 text-[11px] font-medium text-red-600 dark:text-red-300 hover:bg-red-100 dark:hover:bg-red-900/60 transition-colors"
                            >
                              <Square className="h-2.5 w-2.5" /> 停止
                            </button>
                          )}
                        </div>
                      </div>
                      <div className="flex items-center justify-between gap-2 text-[11px] text-slate-600 dark:text-zinc-300">
                        <span className="truncate">
                          {isPaused ? `已暂停 · ${job.phase}` : job.phase}
                        </span>
                        {hasTotal && (
                          <span className="shrink-0 font-mono text-[10px] text-slate-400">
                            {job.processed.toLocaleString()} / 预估 {(job.total as number).toLocaleString()}
                          </span>
                        )}
                      </div>
                      <div
                        className={`h-1.5 w-full overflow-hidden rounded-full ${
                          isPaused
                            ? 'bg-amber-100 dark:bg-zinc-800'
                            : 'bg-blue-100 dark:bg-zinc-800'
                        }`}
                      >
                        {pct !== null ? (
                          <div
                            className={`h-full rounded-full transition-all duration-500 ${
                              isPaused
                                ? 'bg-amber-500 dark:bg-amber-400'
                                : 'bg-blue-600 dark:bg-blue-500'
                            }`}
                            style={{ width: `${Math.max(4, pct)}%` }}
                          />
                        ) : (
                          <div
                            className={`h-full w-2/5 rounded-full ${
                              isPaused
                                ? 'bg-amber-500/90'
                                : 'bg-blue-500/90 animate-pulse'
                            }`}
                          />
                        )}
                      </div>
                    </div>
                  );
                })}
                {Object.entries(pendingJobs)
                  .filter(([did]) => !driveJobById.has(did))
                  .map(([did, info]) => {
                    const drv = drives.find((x) => x.drive_id === did);
                    return (
                      <div
                        key={`pending-${did}`}
                        className="rounded-md border border-blue-200/80 dark:border-blue-800/70 bg-white dark:bg-zinc-900/90 p-2.5 space-y-1.5"
                      >
                        <div className="flex items-center justify-between gap-2 text-xs">
                          <div className="flex items-center gap-1.5">
                            <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-600" />
                            <span className="font-semibold text-slate-900 dark:text-zinc-100">
                              {drv?.drive_name || did}
                            </span>
                            <span className="rounded bg-blue-100 dark:bg-blue-900/70 px-1.5 py-0.5 text-[10px] font-medium text-blue-700 dark:text-blue-200">
                              {info.label}
                            </span>
                          </div>
                          <span className="font-mono text-[11px] text-slate-400">启动中...</span>
                        </div>
                        <div className="h-1.5 w-full overflow-hidden rounded-full bg-blue-100 dark:bg-zinc-800">
                          <div className="h-full w-1/4 rounded-full bg-blue-500/80 animate-pulse" />
                        </div>
                      </div>
                    );
                  })}
              </div>
            </div>
          )}

          <Panel noPad>
            <div className="overflow-x-auto">
              <table className="w-full border-collapse">
                <thead>
                  <tr>
                    <th className={tableThCls}>网盘名称 / Drive ID</th>
                    <th className={tableThCls}>所属账号</th>
                    <th className={tableThCls}>索引节点数 / 同步进度</th>
                    <th className={tableThCls}>游标 / Push 状态</th>
                    <th className={tableThCls}>备注</th>
                    <th className={stickyActionThCls}>操作</th>
                  </tr>
                </thead>
                <tbody>
                  {drives.length === 0 ? (
                    <tr>
                      <td colSpan={6} className="py-12 text-center text-xs text-slate-400">
                        暂未添加网盘
                      </td>
                    </tr>
                  ) : (
                    drives.map((d) => {
                      const acc = accounts.find((a) => a.id === d.account_id);
                      const hasWatch = Boolean(d.watch_channel_id);
                      const activeJob = driveJobById.get(d.drive_id);
                      const pendingJob = pendingJobs[d.drive_id];
                      const isDriveBusy = Boolean(activeJob || pendingJob);
                      const rowHasTotal =
                        activeJob && typeof activeJob.total === 'number' && activeJob.total > 0;
                      const rowPct =
                        activeJob && rowHasTotal
                          ? activeJob.phase.includes('写入 SQLite')
                            ? 99
                            : Math.min(
                                98,
                                Math.round((activeJob.processed / (activeJob.total as number)) * 100)
                              )
                          : null;

                      return (
                        <tr
                          key={d.drive_id}
                          className={`group/row transition-colors ${
                            isDriveBusy
                              ? 'bg-blue-50/40 dark:bg-blue-950/20 hover:bg-blue-50/70 dark:hover:bg-blue-950/30'
                              : 'hover:bg-slate-50 dark:hover:bg-zinc-800'
                          }`}
                        >
                          <td className={`${tableTdCls} whitespace-nowrap`}>
                            <div className="flex items-center gap-2">
                              <span className="font-semibold text-slate-900 dark:text-zinc-100">
                                {d.drive_name}
                              </span>
                              <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] text-slate-500">
                                {d.is_team_drive ? '共享盘' : '个人盘'}
                              </span>
                              {isDriveBusy && (
                                <span className="inline-flex items-center gap-1 rounded bg-blue-100 dark:bg-blue-900/70 px-1.5 py-0.5 text-[10px] font-medium text-blue-700 dark:text-blue-200">
                                  <Loader2 className="h-2.5 w-2.5 animate-spin" />
                                  {activeJob?.action_label || pendingJob?.label}
                                </span>
                              )}
                            </div>
                            <div className="mt-0.5 font-mono text-[11px] text-slate-400">
                              {d.drive_id}
                            </div>
                          </td>
                          <td className={`${tableTdCls} text-xs whitespace-nowrap`}>
                            <div>{acc?.name || d.account_id}</div>
                            {(() => {
                              const watchAcc =
                                d.watch_account_id && d.watch_account_id !== d.account_id
                                  ? accounts.find((a) => a.id === d.watch_account_id)
                                  : undefined;
                              const boundPool = d.pool_id
                                ? pools.find((p) => p.id === d.pool_id)
                                : undefined;
                              const carrier = resolveCarrierSummary(
                                d.pool_id,
                                d.account_id,
                                pools,
                                accounts
                              );
                              const recCap = recommendedTreeStreamCap(
                                carrier.accountCount,
                                carrier.projectCount
                              );
                              const effCap =
                                d.pull_stream_cap && d.pull_stream_cap > 0
                                  ? d.pull_stream_cap
                                  : recCap;
                              const isManual = d.pull_concurrency_mode === 'manual';
                              const conc = d.pull_concurrency || 0;
                              const isPendingContinue =
                                !isManual && conc > 0 && !d.pull_calibrated_at && conc < effCap;
                              const concLabel = isManual
                                ? `手动 ${Math.max(1, conc)} 流`
                                : isPendingContinue
                                ? `已测 ${conc} 流（可续探）`
                                : conc > 0
                                ? `锁定 ${conc} 流`
                                : `自动探顶 (上限 ${effCap} 流)`;
                              return (
                                <div className="mt-0.5 flex flex-wrap items-center gap-1">
                                  {watchAcc && (
                                    <span
                                      title="专用 Webhook / 增量通知监听账号"
                                      className="inline-flex items-center gap-1 rounded bg-emerald-50 dark:bg-emerald-950/60 border border-emerald-200/70 dark:border-emerald-800/70 px-1.5 py-0.5 text-[10px] font-medium text-emerald-700 dark:text-emerald-300"
                                    >
                                      Push号：{watchAcc.name}
                                    </span>
                                  )}
                                  {boundPool ? (
                                    <span
                                      title={`读流载体：${boundPool.name}（${carrier.accountCount} 号 · ${carrier.projectCount} 项目 · 推荐上限 ${recCap} 流）`}
                                      className="inline-flex items-center gap-1 rounded bg-indigo-50 dark:bg-indigo-950/60 border border-indigo-200/70 dark:border-indigo-800/70 px-1.5 py-0.5 text-[10px] font-medium text-indigo-700 dark:text-indigo-300"
                                    >
                                      载体：{boundPool.name}（{carrier.accountCount}号）· {concLabel}
                                    </span>
                                  ) : d.is_team_drive && d.drive_id !== 'root' ? (
                                    <span
                                      title={`读流载体：单账号（推荐上限 ${recCap} 流）`}
                                      className="inline-flex items-center gap-1 rounded bg-slate-100 dark:bg-zinc-800 border border-slate-200/70 dark:border-zinc-700 px-1.5 py-0.5 text-[10px] font-medium text-slate-600 dark:text-zinc-300"
                                    >
                                      单号载体 · {concLabel}
                                    </span>
                                  ) : null}
                                </div>
                              );
                            })()}
                          </td>
                          <td className={`${tableTdCls} text-xs min-w-[200px]`}>
                            {activeJob ? (
                              <div className="space-y-1">
                                <div className="flex items-center justify-between gap-2">
                                  <span className="font-mono font-semibold text-blue-700 dark:text-blue-300">
                                    {activeJob.processed.toLocaleString()}
                                    {rowHasTotal && (
                                      <span className="font-normal text-slate-400">
                                        {' '}
                                        / ~{(activeJob.total as number).toLocaleString()}
                                      </span>
                                    )}
                                  </span>
                                  <DriveJobClock
                                    job={activeJob}
                                    fetchedAt={jobsFetchedAt}
                                    className="font-mono text-[10px] text-slate-500"
                                  />
                                </div>
                                <div className="h-1.5 w-full overflow-hidden rounded-full bg-blue-100 dark:bg-zinc-800">
                                  {rowPct !== null ? (
                                    <div
                                      className="h-full rounded-full bg-blue-600 dark:bg-blue-500 transition-all duration-500"
                                      style={{ width: `${Math.max(4, rowPct)}%` }}
                                    />
                                  ) : (
                                    <div className="h-full w-2/5 rounded-full bg-blue-500/90 animate-pulse" />
                                  )}
                                </div>
                                <div
                                  className="text-[11px] text-blue-700/90 dark:text-blue-300/90 truncate max-w-[240px]"
                                  title={activeJob.phase}
                                >
                                  {activeJob.phase}
                                </div>
                              </div>
                            ) : pendingJob ? (
                              <div className="flex items-center gap-1.5 text-blue-600 dark:text-blue-400">
                                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                <span>正在启动{pendingJob.label}...</span>
                              </div>
                            ) : (
                              <span className="font-mono font-semibold whitespace-nowrap">
                                {d.total_nodes.toLocaleString()}
                              </span>
                            )}
                          </td>
                          <td className={tableTdCls}>
                            <div className="flex items-center gap-2">
                              <StatusDot on={hasWatch} label={hasWatch ? 'Push监听' : '轮询/手动'} />
                              <span className="font-mono text-[11px] text-slate-400">
                                #{d.start_page_token || '-'}
                              </span>
                            </div>
                          </td>
                          <td className={`${tableTdCls} text-xs text-slate-500`}>
                            <button
                              type="button"
                              onClick={() => openEditDriveModal(d)}
                              className="hover:text-blue-600 hover:underline"
                            >
                              {d.remark || '添加备注'}
                            </button>
                          </td>
                          <td
                            className={`${stickyActionTdCls} ${
                              isDriveBusy
                                ? '!bg-blue-50 dark:!bg-blue-950/60 group-hover/row:!bg-blue-50 dark:group-hover/row:!bg-blue-950/70'
                                : ''
                            }`}
                          >
                            <div className="inline-flex items-center gap-1.5">
                              <button
                                type="button"
                                onClick={() => {
                                  setSelectedMap({});
                                  browseDrive(d);
                                }}
                                className={btnGhostCls}
                              >
                                浏览目录
                              </button>
                              <button
                                type="button"
                                disabled={isDriveBusy}
                                onClick={async () => {
                                  setPendingJobs((prev) => ({
                                    ...prev,
                                    [d.drive_id]: { label: '增量同步', startedAt: Date.now() },
                                  }));
                                  setTimeout(onTriggerJobPoll, 150);
                                  try {
                                    const res = await api.runDriveIncremental(d.drive_id, false);
                                    notify('success', `增量完成，触发 ${res.length} 个任务`);
                                    await onRefreshAll(['tasks', 'approvals']);
                                  } catch (e: any) {
                                    notify('error', e.message);
                                  } finally {
                                    setPendingJobs((prev) => {
                                      const next = { ...prev };
                                      delete next[d.drive_id];
                                      return next;
                                    });
                                    onTriggerJobPoll();
                                  }
                                }}
                                className={btnGhostCls}
                              >
                                增量
                              </button>
                              {activeJob && (activeJob.can_pause || activeJob.can_cancel) ? (
                                <>
                                  {activeJob.can_pause && activeJob.state !== 'cancelling' && (
                                    <button
                                      type="button"
                                      onClick={() =>
                                        void controlDriveJob(
                                          activeJob,
                                          activeJob.state === 'paused' ? 'resume' : 'pause'
                                        )
                                      }
                                      className={btnGhostCls}
                                    >
                                      {activeJob.state === 'paused' ? (
                                        <>
                                          <Play className="h-3 w-3 text-blue-600" /> 继续
                                        </>
                                      ) : (
                                        <>
                                          <Pause className="h-3 w-3 text-amber-600" /> 暂停
                                        </>
                                      )}
                                    </button>
                                  )}
                                  {activeJob.can_cancel && (
                                    <button
                                      type="button"
                                      disabled={activeJob.state === 'cancelling'}
                                      onClick={() => void controlDriveJob(activeJob, 'cancel')}
                                      className={btnDangerCls}
                                    >
                                      <Square className="h-3 w-3" />{' '}
                                      {activeJob.state === 'cancelling' ? '停止中' : '停止'}
                                    </button>
                                  )}
                                </>
                              ) : (
                                <button
                                  type="button"
                                  disabled={isDriveBusy}
                                  onClick={async () => {
                                    if (
                                      !(await confirmDialog({
                                        title: '全量拉取目录树',
                                        message: `确认全量重新拉取「${d.drive_name}」目录树？`,
                                        confirmLabel: '确认拉取',
                                        danger: false,
                                      }))
                                    ) {
                                      return;
                                    }
                                    setPendingJobs((prev) => ({
                                      ...prev,
                                      [d.drive_id]: { label: '全量拉取目录树', startedAt: Date.now() },
                                    }));
                                    try {
                                      const res = await api.pullTree(d.drive_id);
                                      notify('info', res.message);
                                      setTimeout(onTriggerJobPoll, 150);
                                      setTimeout(onTriggerJobPoll, 800);
                                    } catch (e: any) {
                                      setPendingJobs((prev) => {
                                        const next = { ...prev };
                                        delete next[d.drive_id];
                                        return next;
                                      });
                                      notify('error', e.message);
                                    }
                                  }}
                                  className={btnGhostCls}
                                >
                                  {pendingJob?.label === '全量拉取目录树' ? (
                                    <>
                                      <Loader2 className="h-3 w-3 animate-spin" /> 拉取中
                                    </>
                                  ) : (
                                    '全量拉取'
                                  )}
                                </button>
                              )}
                              <button
                                type="button"
                                onClick={async () => {
                                  try {
                                    if (hasWatch) {
                                      await api.stopWatch(d.drive_id);
                                      notify('info', '已停用 Push');
                                    } else {
                                      await api.registerWatch(d.drive_id);
                                      notify('success', '已注册 Push');
                                    }
                                    await onRefreshAll();
                                  } catch (e: any) {
                                    notify('error', e.message);
                                  }
                                }}
                                className={btnGhostCls}
                              >
                                {hasWatch ? '停用Push' : '注册Push'}
                              </button>
                              <button
                                type="button"
                                onClick={() => loadDuplicates(d.drive_id)}
                                className={btnGhostCls}
                              >
                                重名检测
                              </button>
                              <button
                                type="button"
                                title="编辑网盘（换绑账号 / 改名 / 改备注）"
                                onClick={() => openEditDriveModal(d)}
                                className={btnGhostCls}
                              >
                                <Pencil className="h-3.5 w-3.5" /> 编辑
                              </button>
                              <button
                                type="button"
                                disabled={isDriveBusy}
                                aria-label={`移除网盘 ${d.drive_name}`}
                                title="移除网盘"
                                onClick={async () => {
                                  if (
                                    !(await confirmDialog({
                                      title: '移除网盘',
                                      message: `确认移除网盘「${d.drive_name}」？`,
                                      confirmLabel: '确认移除',
                                    }))
                                  ) {
                                    return;
                                  }
                                  await api.deleteDrive(d.drive_id);
                                  await onRefreshAll(['accounts']);
                                }}
                                className={btnDangerCls}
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
        </div>
  );
}
