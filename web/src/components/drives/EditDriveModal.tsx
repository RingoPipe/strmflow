import { AlertTriangle } from 'lucide-react';
import { api } from '../../api';
import { formatNodeScale } from '../../utils/formatters';
import { resolveCarrierSummary } from '../../utils/streamCalibration';
import { StreamPolicyField } from '../StreamPolicyField';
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
import { getErrorMessage } from '../../utils/error';

export function EditDriveModal({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    accounts,
    pools,
    onRefreshAll,
    scheduleJobPoll,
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
                  } catch (e: unknown) {
                    notify('error', getErrorMessage(e));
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
            tip="切换账号保留目录树；写入操作需可写账号"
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
            tip="可选，指定推送监听与增量拉取专用账号"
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
            tip="可选，绑定号池用于并发拉树与多号分摊"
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
            <StreamPolicyField
              mode="tree_pull"
              label="目录树拉取流策略"
              tip="按载体设定流上限，支持自动探顶或手动流数"
              carrier={resolveCarrierSummary(
                editDrive.pool_id,
                editDrive.account_id,
                pools,
                accounts
              )}
              concurrencyMode={editDrive.pull_concurrency_mode}
              concurrency={editDrive.pull_concurrency || 0}
              streamCap={editDrive.pull_stream_cap || 0}
              calibratedAt={editDrive.original.pull_calibrated_at}
              totalNodesLabel={
                editDrive.original.total_nodes
                  ? formatNodeScale(editDrive.original.total_nodes)
                  : undefined
              }
              busy={savingEdit}
              onModeChange={(nextMode, recommendedManual) => {
                if (nextMode === 'auto') {
                  setEditDrive({
                    ...editDrive,
                    pull_concurrency_mode: 'auto',
                    pull_concurrency:
                      editDrive.original.pull_concurrency_mode === 'manual'
                        ? 0
                        : editDrive.original.pull_concurrency || 0,
                  });
                } else {
                  setEditDrive({
                    ...editDrive,
                    pull_concurrency_mode: 'manual',
                    pull_concurrency: recommendedManual,
                  });
                }
              }}
              onConcurrencyChange={(next) =>
                setEditDrive({
                  ...editDrive,
                  pull_concurrency: next,
                })
              }
              onStreamCapChange={(next) =>
                setEditDrive({
                  ...editDrive,
                  pull_stream_cap: next,
                })
              }
              onResetLock={() =>
                setEditDrive({
                  ...editDrive,
                  pull_concurrency: 0,
                })
              }
              onContinueCalibrate={async () => {
                setSavingEdit(true);
                try {
                  await api.updateDrive(editDrive.original.drive_id, {
                    account_id: editDrive.account_id,
                    watch_account_id: editDrive.watch_account_id,
                    pool_id: editDrive.pool_id,
                    pull_concurrency_mode: 'auto',
                    pull_concurrency: editDrive.pull_concurrency || 0,
                    pull_stream_cap: editDrive.pull_stream_cap || 0,
                    drive_name: editDrive.drive_name.trim(),
                    remark: editDrive.remark.trim(),
                  });
                  const res = await api.pullTree(editDrive.original.drive_id, {
                    continueCalibrate: true,
                  });
                  setEditDrive(null);
                  notify('info', res.message);
                  await onRefreshAll();
                  scheduleJobPoll(200);
                } catch (e: unknown) {
                  notify('error', getErrorMessage(e));
                } finally {
                  setSavingEdit(false);
                }
              }}
              onRecalibrate={async () => {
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
                  const res = await api.pullTree(editDrive.original.drive_id, {
                    recalibrate: true,
                  });
                  setEditDrive(null);
                  notify('info', res.message);
                  await onRefreshAll();
                  scheduleJobPoll(200);
                } catch (e: unknown) {
                  notify('error', getErrorMessage(e));
                } finally {
                  setSavingEdit(false);
                }
              }}
            />
          )}
          <FormRow
            label="网盘名称"
            required
            tip="作目录树根节点名，修改后请核对任务路径"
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
