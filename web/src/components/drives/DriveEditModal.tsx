import { AlertTriangle } from 'lucide-react';
import { api } from '../../api';
import { formatNodeScale } from '../../utils/formatters';
import {
  formatPerAccountLoad,
  hardTreeStreamCap,
  recommendedTreeStreamCap,
  resolveCarrierSummary,
} from '../../utils/streamCalibration';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Modal,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from '../UiPrimitives';
import type { DriveTreeController } from './useDriveTree';

export function DriveEditModal({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    accounts,
    pools,
    onRefreshAll,
    onTriggerJobPoll,
    notify,
    editDrive,
    setEditDrive,
    savingEdit,
    setSavingEdit,
  } = ctrl;

  if (!editDrive) return null;

  return (
        <Modal
          title={`编辑网盘 - ${editDrive.original.drive_name}`}
          widthCls="max-w-lg"
          onClose={() => !savingEdit && setEditDrive(null)}
          footer={
            <>
              <button
                type="button"
                disabled={savingEdit}
                onClick={() => setEditDrive(null)}
                className={btnSecondaryCls}
              >
                取消
              </button>
              <button
                type="button"
                disabled={savingEdit || !editDrive.drive_name.trim() || !editDrive.account_id}
                onClick={async () => {
                  setSavingEdit(true);
                  try {
                    const res = await api.updateDrive(editDrive.original.drive_id, {
                      account_id: editDrive.account_id,
                      watch_account_id: editDrive.watch_account_id,
                      pool_id: editDrive.pool_id,
                      pull_concurrency_mode: editDrive.pull_concurrency_mode,
                      pull_concurrency:
                        editDrive.pull_concurrency_mode === 'manual'
                          ? Math.max(1, editDrive.pull_concurrency || 1)
                          : editDrive.pull_concurrency,
                      pull_stream_cap: editDrive.pull_stream_cap || 0,
                      drive_name: editDrive.drive_name.trim(),
                      remark: editDrive.remark.trim(),
                    });
                    setEditDrive(null);
                    notify(res.notice ? 'info' : 'success', res.notice || '已保存网盘配置');
                    await onRefreshAll();
                  } catch (e: any) {
                    notify('error', e.message);
                  } finally {
                    setSavingEdit(false);
                  }
                }}
                className={btnPrimaryCls}
              >
                {savingEdit ? '保存中...' : '保存修改'}
              </button>
            </>
          }
        >
          <FormRow label="Drive ID / 类型" tip="唯一标识与盘类型不可直接修改，换盘请删除重加" group>
            <div className="flex items-center gap-2 rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50 dark:bg-zinc-900 px-3 py-2 text-xs">
              <span className="font-mono text-slate-600 dark:text-zinc-300 break-all">
                {editDrive.original.drive_id}
              </span>
              <span className="shrink-0 rounded bg-slate-200/80 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] text-slate-600 dark:text-zinc-300">
                {editDrive.original.is_team_drive ? '共享盘' : '个人盘'}
              </span>
            </div>
          </FormRow>
          <FormRow
            label="所属授权账号"
            required
            tip="切换账号不会清空已拉取的目录树与游标；如需使用「一键整合」写网盘，请绑定关闭只读锁的读写账号"
          >
            <FieldSelect
              value={editDrive.account_id}
              onChange={(e) => setEditDrive({ ...editDrive, account_id: e.target.value })}
              className={selectCls}
            >
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] '}
                  {a.name} ({a.read_only_lock ? '只读锁' : '可读写'})
                </option>
              ))}
            </FieldSelect>
          </FormRow>
          <FormRow
            label="Webhook / 增量通知账号"
            tip="可选：单独指定 Google Push 注册、6 天自动续期与增量变更拉取的专用账号（强烈推荐选永不过期的 SA），与主账号读写解耦；留空默认跟随主账号"
          >
            <FieldSelect
              value={editDrive.watch_account_id}
              onChange={(e) => setEditDrive({ ...editDrive, watch_account_id: e.target.value })}
              className={selectCls}
            >
              <option value="">-- 跟随主账号（默认） --</option>
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] '}
                  {a.name} ({a.read_only_lock ? '只读锁' : '可读写'})
                </option>
              ))}
            </FieldSelect>
            {(() => {
              const oldEff = editDrive.original.watch_account_id || editDrive.original.account_id;
              const newEff = editDrive.watch_account_id || editDrive.account_id;
              if (oldEff !== newEff && Boolean(editDrive.original.watch_channel_id)) {
                return (
                  <p className="mt-1.5 text-[11px] text-amber-600 dark:text-amber-400">
                    提示：实际 Push 通知账号发生变更，保存后会自动停用旧通道，请重新点击「注册Push」以新通知账号开启。
                  </p>
                );
              }
              return null;
            })()}
          </FormRow>
          <FormRow
            label="绑定并发读号池"
            tip="可选：绑定后全量拉树自动按时间分片并发加速，元数据下载与实时浏览自动多号分摊与 429/403 故障切换；号池本身不限制并发，并发数在下方按本盘独立控制"
          >
            <FieldSelect
              value={editDrive.pool_id}
              onChange={(e) => setEditDrive({ ...editDrive, pool_id: e.target.value })}
              className={selectCls}
            >
              <option value="">-- 不绑定（仅使用主账号） --</option>
              {pools.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}（{p.account_ids.length} 个账号）
                </option>
              ))}
            </FieldSelect>
          </FormRow>

          {editDrive.original.is_team_drive && editDrive.original.drive_id !== 'root' && (
            <FormRow
              label="目录树拉取流策略"
              tip="统一以「流」为执行单位，单账号与号池均为承载流的载体（单账号共享盘同样支持多流分片拉树）。先确定流上限（默认实测推荐上限，支持超配），再选择自动探顶或手动指定流数"
              group
            >
              {(() => {
                const totalNodes = editDrive.original.total_nodes || 0;
                const carrier = resolveCarrierSummary(
                  editDrive.pool_id,
                  editDrive.account_id,
                  pools,
                  accounts
                );
                const recCap = recommendedTreeStreamCap(
                  carrier.accountCount,
                  carrier.projectCount
                );
                const hardCap = hardTreeStreamCap(carrier.accountCount);
                const customCap = editDrive.pull_stream_cap || 0;
                const hasCustomCap = customCap > 0;
                const effCap = hasCustomCap
                  ? Math.max(1, Math.min(customCap, hardCap))
                  : recCap;
                const isOverCap = effCap > recCap;
                const isManual = editDrive.pull_concurrency_mode === 'manual';
                const lockedVal = editDrive.pull_concurrency || 0;
                const activeStreamsForLoad = isManual
                  ? Math.max(1, editDrive.pull_concurrency || 1)
                  : lockedVal > 0
                  ? lockedVal
                  : effCap;
                const calAt = editDrive.original.pull_calibrated_at
                  ? new Date(editDrive.original.pull_calibrated_at).toLocaleString()
                  : '';

                return (
                  <div className="space-y-2.5">
                    {/* Layer 1: Carrier & Stream Cap */}
                    <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-2.5 space-y-2">
                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                        <div className="text-slate-700 dark:text-zinc-200">
                          <span className="font-medium">当前载体：</span>
                          {carrier.isPool ? (
                            <span>
                              号池「{carrier.poolName}」（{carrier.accountCount} 号 ·{' '}
                              {carrier.projectCount} 项目）
                            </span>
                          ) : (
                            <span>单账号（1 号 · 1 项目）</span>
                          )}
                        </div>
                        <span className="inline-flex items-center rounded-full bg-indigo-50 dark:bg-indigo-950/60 border border-indigo-200/80 dark:border-indigo-800/70 px-2 py-0.5 font-mono text-[10px] font-medium text-indigo-700 dark:text-indigo-300">
                          推荐上限 {recCap} 流（{formatPerAccountLoad(recCap, carrier.accountCount)}）
                        </span>
                      </div>
                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                        <label className="inline-flex items-center gap-1.5 cursor-pointer select-none text-slate-600 dark:text-zinc-300">
                          <input
                            type="checkbox"
                            checked={hasCustomCap}
                            onChange={(e) =>
                              setEditDrive({
                                ...editDrive,
                                pull_stream_cap: e.target.checked ? recCap : 0,
                              })
                            }
                            className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                          />
                          自定义流上限（可高于或低于推荐值）
                        </label>
                        {hasCustomCap && (
                          <div className="flex items-center gap-1.5">
                            <input
                              type="number"
                              min={1}
                              max={hardCap}
                              value={customCap}
                              onChange={(e) =>
                                setEditDrive({
                                  ...editDrive,
                                  pull_stream_cap: Math.max(
                                    1,
                                    Math.min(hardCap, Number(e.target.value) || 1)
                                  ),
                                })
                              }
                              className={`${inputCls} w-20 h-7 font-mono text-xs`}
                            />
                            <span className="text-slate-400">流（硬上限 {hardCap}）</span>
                          </div>
                        )}
                      </div>
                      {isOverCap && (
                        <div className="text-[11px] text-amber-700 dark:text-amber-300">
                          提示：已超出当前载体实测推荐上限（{recCap} 流）。更高流数可能触发单号 QPS 限制或单 GCP 项目 200 QPS 持续红线，吞吐未必更高且 403 退避增多。
                        </div>
                      )}
                    </div>

                    {/* Layer 2: Auto vs Manual actual streams */}
                    <div className="grid grid-cols-2 gap-2">
                      <button
                        type="button"
                        onClick={() =>
                          setEditDrive({
                            ...editDrive,
                            pull_concurrency_mode: 'auto',
                            pull_concurrency:
                              editDrive.original.pull_concurrency_mode === 'manual'
                                ? 0
                                : editDrive.original.pull_concurrency || 0,
                          })
                        }
                        className={`text-left rounded-lg border px-3 py-2 transition-colors ${
                          !isManual
                            ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/40 text-blue-900 dark:text-blue-100'
                            : 'border-slate-200 dark:border-zinc-800 hover:border-slate-300 text-slate-700 dark:text-zinc-300'
                        }`}
                      >
                        <div className="text-xs font-semibold">自动探顶并锁定（推荐）</div>
                        <div className="mt-0.5 text-[11px] text-slate-500 dark:text-zinc-400">
                          在上限 {effCap} 流内按比例爬坡测速并锁定甜点
                        </div>
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          setEditDrive({
                            ...editDrive,
                            pull_concurrency_mode: 'manual',
                            pull_concurrency:
                              editDrive.pull_concurrency > 0
                                ? Math.min(editDrive.pull_concurrency, effCap)
                                : Math.min(effCap, carrier.accountCount <= 1 ? 8 : Math.max(16, carrier.accountCount * 2)),
                          })
                        }
                        className={`text-left rounded-lg border px-3 py-2 transition-colors ${
                          isManual
                            ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/40 text-blue-900 dark:text-blue-100'
                            : 'border-slate-200 dark:border-zinc-800 hover:border-slate-300 text-slate-700 dark:text-zinc-300'
                        }`}
                      >
                        <div className="text-xs font-semibold">手动指定流数</div>
                        <div className="mt-0.5 text-[11px] text-slate-500 dark:text-zinc-400">
                          固定以指定流数运行（由载体池自动均衡调度）
                        </div>
                      </button>
                    </div>

                    {!isManual ? (
                      <div className="rounded-lg border border-blue-200/70 dark:border-blue-900/60 bg-blue-50/40 dark:bg-blue-950/20 p-2.5 text-[11px] space-y-2">
                        {lockedVal > 0 ? (
                          (() => {
                            const isFinalized = Boolean(calAt) || lockedVal >= effCap;
                            return (
                              <div className="space-y-1.5">
                                <div className="flex flex-wrap items-center justify-between gap-2">
                                  <div className="text-slate-700 dark:text-zinc-200">
                                    {isFinalized ? (
                                      <>
                                        <span className="font-semibold text-blue-700 dark:text-blue-300">
                                          已最终锁定：{lockedVal} 流（均摊 {formatPerAccountLoad(lockedVal, carrier.accountCount)}）
                                        </span>
                                        {calAt && (
                                          <span className="ml-2 text-slate-400 font-mono">
                                            校对于 {calAt}
                                          </span>
                                        )}
                                      </>
                                    ) : (
                                      <span className="font-semibold text-amber-700 dark:text-amber-300">
                                        当前保底生效：{lockedVal} 流（尚未触顶，上限 {effCap} 流 · 均摊{' '}
                                        {formatPerAccountLoad(lockedVal, carrier.accountCount)}）
                                      </span>
                                    )}
                                  </div>
                                  <div className="flex flex-wrap items-center gap-1.5">
                                    {!isFinalized && (
                                      <button
                                        type="button"
                                        disabled={savingEdit}
                                        onClick={async () => {
                                          setSavingEdit(true);
                                          try {
                                            await api.updateDrive(editDrive.original.drive_id, {
                                              account_id: editDrive.account_id,
                                              watch_account_id: editDrive.watch_account_id,
                                              pool_id: editDrive.pool_id,
                                              pull_concurrency_mode: 'auto',
                                              pull_concurrency: lockedVal,
                                              pull_stream_cap: editDrive.pull_stream_cap || 0,
                                              drive_name: editDrive.drive_name.trim(),
                                              remark: editDrive.remark.trim(),
                                            });
                                            const res = await api.pullTree(
                                              editDrive.original.drive_id,
                                              { continueCalibrate: true }
                                            );
                                            setEditDrive(null);
                                            notify('info', res.message);
                                            await onRefreshAll();
                                            setTimeout(onTriggerJobPoll, 200);
                                          } catch (e: any) {
                                            notify('error', e.message);
                                          } finally {
                                            setSavingEdit(false);
                                          }
                                        }}
                                        className="rounded border border-blue-500 bg-blue-600 px-2 py-0.5 text-[11px] font-medium text-white hover:bg-blue-700"
                                      >
                                        继续探顶（从 {lockedVal} 流起步）
                                      </button>
                                    )}
                                    <button
                                      type="button"
                                      onClick={() =>
                                        setEditDrive({
                                          ...editDrive,
                                          pull_concurrency: 0,
                                        })
                                      }
                                      className="rounded border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 py-0.5 text-[11px] text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800"
                                    >
                                      重置锁定
                                    </button>
                                    <button
                                      type="button"
                                      disabled={savingEdit}
                                      onClick={async () => {
                                        setSavingEdit(true);
                                        try {
                                          await api.updateDrive(editDrive.original.drive_id, {
                                            account_id: editDrive.account_id,
                                            watch_account_id: editDrive.watch_account_id,
                                            pool_id: editDrive.pool_id,
                                            pull_concurrency_mode: 'auto',
                                            pull_concurrency: 0,
                                            pull_stream_cap: editDrive.pull_stream_cap || 0,
                                            drive_name: editDrive.drive_name.trim(),
                                            remark: editDrive.remark.trim(),
                                          });
                                          const res = await api.pullTree(
                                            editDrive.original.drive_id,
                                            { recalibrate: true }
                                          );
                                          setEditDrive(null);
                                          notify('info', res.message);
                                          await onRefreshAll();
                                          setTimeout(onTriggerJobPoll, 200);
                                        } catch (e: any) {
                                          notify('error', e.message);
                                        } finally {
                                          setSavingEdit(false);
                                        }
                                      }}
                                      className={`rounded px-2 py-0.5 text-[11px] font-medium ${
                                        isFinalized
                                          ? 'border border-blue-400 dark:border-blue-700 bg-blue-600 text-white hover:bg-blue-700'
                                          : 'border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800'
                                      }`}
                                    >
                                      {isFinalized ? '立即重新校对' : '从头重校'}
                                    </button>
                                  </div>
                                </div>
                                {!isFinalized && (
                                  <div className="text-slate-600 dark:text-zinc-300">
                                    若对当前拉树速度已满意，无需继续测试，后续将稳按 {lockedVal} 流运行；想进一步压榨速度可点击「继续探顶」直接从 {lockedVal} 流开始下一轮。
                                  </div>
                                )}
                              </div>
                            );
                          })()
                        ) : (
                          <div className="text-slate-600 dark:text-zinc-300">
                            <span className="font-medium text-blue-800 dark:text-blue-200">
                              状态：待首次快速探顶
                            </span>
                            ——下次全量拉树将从 {carrier.accountCount <= 1 ? 2 : Math.min(effCap, Math.max(4, Math.min(16, Math.floor(carrier.accountCount / 2))))} 流起步每 4 秒比例翻倍快探（最高 {effCap} 流）：≤8 秒拉完直接止盈锁定，大盘遇平台/限流自动锁定，未触顶则保底生效并支持按需续探。
                          </div>
                        )}
                        <div className="text-slate-500 dark:text-zinc-400">
                          {totalNodes > 0
                            ? `参考：本盘约 ${formatNodeScale(totalNodes)} 节点；小盘（<2万）约 8–16 流、中盘（4–10万）约 16–32 流、超大盘（40万+）可跑满载体上限。`
                            : `参考：冷盘尚未拉库，首次拉树将自动按载体（${carrier.accountCount} 号 / ${carrier.projectCount} 项目）实时探顶。`}
                        </div>
                      </div>
                    ) : (
                      <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-2.5 space-y-2">
                        <div className="flex flex-wrap items-center gap-2">
                          <input
                            type="number"
                            min={1}
                            max={effCap}
                            value={editDrive.pull_concurrency || 1}
                            onChange={(e) =>
                              setEditDrive({
                                ...editDrive,
                                pull_concurrency: Math.max(1, Number(e.target.value) || 1),
                              })
                            }
                            className={`${inputCls} w-28 font-mono`}
                          />
                          <span className="text-xs text-slate-500 dark:text-zinc-400">
                            流（均摊 <span className="font-mono font-medium text-slate-700 dark:text-zinc-200">{formatPerAccountLoad(activeStreamsForLoad, carrier.accountCount)}</span>，当前上限 {effCap} 流）
                          </span>
                        </div>
                        <div className="text-[11px] text-slate-500 dark:text-zinc-400 space-y-0.5">
                          {(editDrive.pull_concurrency || 1) > effCap && (
                            <div className="text-amber-700 dark:text-amber-300">
                              提示：填写值超过当前生效上限（{effCap} 流），实际运行时将被截断至 {effCap} 流；如需超配请勾选上方「自定义流上限」。
                            </div>
                          )}
                          {(editDrive.pull_concurrency || 1) > recCap && (
                            <div className="text-amber-700 dark:text-amber-300">
                              提示：高于实测推荐上限（{recCap} 流），可能因单号 QPS 限制或单项目 200 QPS 墙导致 403 退避增多。
                            </div>
                          )}
                        </div>
                      </div>
                    )}
                  </div>
                );
              })()}
            </FormRow>
          )}
          <FormRow
            label="网盘名称"
            required
            tip="同时作为目录树根节点名（/<网盘名称>/...），修改后请核对依赖旧前缀的任务路径和 Rclone 映射规则"
          >
            <FieldInput
              value={editDrive.drive_name}
              onChange={(e) => setEditDrive({ ...editDrive, drive_name: e.target.value })}
              className={inputCls}
            />
            {editDrive.drive_name.trim() !== editDrive.original.drive_name && (
              <p className="mt-1.5 flex items-center gap-1 text-[11px] text-amber-600 dark:text-amber-400">
                <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                即将更改网盘根节点名：请同步确认同步任务和 Rclone 映射前缀是否受影响。
              </p>
            )}
          </FormRow>
          <FormRow label="备注说明">
            <FieldInput
              value={editDrive.remark}
              onChange={(e) => setEditDrive({ ...editDrive, remark: e.target.value })}
              className={inputCls}
            />
          </FormRow>
        </Modal>
  );
}
