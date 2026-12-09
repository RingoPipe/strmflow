import {
  Loader2,
  Pause,
  Pencil,
  Play,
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
  stickyActionTdCls,
  stickyActionThCls,
  tableTdCls,
  tableThCls,
  useConfirm,
} from '../UiPrimitives';
import { DriveActiveJobsBanner } from './DriveActiveJobsBanner';
import { DriveJobClock } from './driveHelpers';
import type { DriveTreeController } from './useDriveTree';
import { getErrorMessage } from '../../utils/error';

export function DrivesListTab({ ctrl }: { ctrl: DriveTreeController }) {
  const confirmDialog = useConfirm();
  const {
    drives,
    accounts,
    pools,
    jobsFetchedAt,
    onRefreshAll,
    triggerJobPoll,
    scheduleJobPoll,
    notify,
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
          <DriveActiveJobsBanner
            drives={drives}
            driveActiveJobs={driveActiveJobs}
            driveJobById={driveJobById}
            pendingJobs={pendingJobs}
            jobsFetchedAt={jobsFetchedAt}
            controlDriveJob={controlDriveJob}
          />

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
                      <td colSpan={6} className="py-12 text-center text-xs text-ink-muted">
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
                              <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] text-ink-muted">
                                {d.is_team_drive ? '共享盘' : '个人盘'}
                              </span>
                              {isDriveBusy && (
                                <span className="inline-flex items-center gap-1 rounded bg-blue-100 dark:bg-blue-900/70 px-1.5 py-0.5 text-[10px] font-medium text-blue-700 dark:text-blue-200">
                                  <Loader2 className="h-2.5 w-2.5 animate-spin" />
                                  {activeJob?.action_label || pendingJob?.label}
                                </span>
                              )}
                            </div>
                            <div className="mt-0.5 font-mono text-[11px] text-ink-muted">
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
                                      <span className="font-normal text-ink-muted">
                                        {' '}
                                        / ~{(activeJob.total as number).toLocaleString()}
                                      </span>
                                    )}
                                  </span>
                                  <DriveJobClock
                                    job={activeJob}
                                    fetchedAt={jobsFetchedAt}
                                    className="font-mono text-[10px] text-ink-muted"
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
                              <span className="font-mono text-[11px] text-ink-muted">
                                #{d.start_page_token || '-'}
                              </span>
                            </div>
                          </td>
                          <td className={`${tableTdCls} text-xs text-ink-muted`}>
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
                                  scheduleJobPoll(150);
                                  try {
                                    const res = await api.runDriveIncremental(d.drive_id, false);
                                    notify('success', `增量完成，触发 ${res.length} 个任务`);
                                    await onRefreshAll(['tasks', 'approvals']);
                                  } catch (e: unknown) {
                                    notify('error', getErrorMessage(e));
                                  } finally {
                                    setPendingJobs((prev) => {
                                      const next = { ...prev };
                                      delete next[d.drive_id];
                                      return next;
                                    });
                                    triggerJobPoll();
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
                                      scheduleJobPoll(150, 800);
                                    } catch (e: unknown) {
                                      setPendingJobs((prev) => {
                                        const next = { ...prev };
                                        delete next[d.drive_id];
                                        return next;
                                      });
                                      notify('error', getErrorMessage(e));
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
                                  } catch (e: unknown) {
                                    notify('error', getErrorMessage(e));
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
