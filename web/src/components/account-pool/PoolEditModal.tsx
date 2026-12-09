import { ArrowRight, Loader2, Trash2 } from 'lucide-react';
import type { PoolScheduleStrategy } from '../../types';
import { CopySaEmailsBox } from '../SaAutoProvisionTab';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Modal,
  btnDangerCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from '../UiPrimitives';
import type { AccountPoolsController } from './useAccountPools';

export function PoolEditModals({ ctrl }: { ctrl: AccountPoolsController }) {
  const {
    accounts,
    notify,
    editingPool,
    setEditingPool,
    saving,
    handleSavePool,
    toggleMember,
    copyEmailsModal,
    setCopyEmailsModal,
    deletingPool,
    setDeletingPool,
    deletePoolIncludeLocalSas,
    setDeletePoolIncludeLocalSas,
    deletingPoolBusy,
    handleConfirmDeletePool,
    handleOpenAuthModal,
  } = ctrl;

  return (
    <>
      {editingPool && (
        <Modal
          title={editingPool.id ? `编辑号池 - ${editingPool.name}` : '新建 Google 号池'}
          widthCls="max-w-2xl"
          onClose={() => !saving && setEditingPool(null)}
          footer={
            <>
              <button
                type="button"
                disabled={saving}
                onClick={() => setEditingPool(null)}
                className={btnSecondaryCls}
              >
                取消
              </button>
              <button
                type="button"
                disabled={saving || !editingPool.name.trim()}
                onClick={() => void handleSavePool()}
                className={btnPrimaryCls}
              >
                {saving ? '保存中...' : '保存号池'}
              </button>
            </>
          }
        >
          <div className="space-y-2">
            <FormRow label="号池名称" required>
              <FieldInput
                value={editingPool.name}
                onChange={(e) => setEditingPool({ ...editingPool, name: e.target.value })}
                placeholder="例如：动漫只读并发池"
                className={inputCls}
              />
            </FormRow>
            <FormRow label="备注说明">
              <FieldInput
                value={editingPool.description}
                onChange={(e) => setEditingPool({ ...editingPool, description: e.target.value })}
                placeholder="选填，说明适用共享盘或项目来源"
                className={inputCls}
              />
            </FormRow>
            <FormRow
              label="API 调度策略"
              tip="最小并发+健康优先会自动避开繁忙和慢响应账号；轮询均匀分发；主备故障转移平时只用首个健康号，撞限流才切备用号"
            >
              <FieldSelect
                value={editingPool.strategy}
                onChange={(e) =>
                  setEditingPool({
                    ...editingPool,
                    strategy: e.target.value as PoolScheduleStrategy,
                  })
                }
                className={selectCls}
              >
                <option value="least_inflight">最小并发 + 健康度优先（推荐）</option>
                <option value="round_robin">轮询分发（Round-Robin）</option>
                <option value="failover">主备故障转移（撞限流自动切备用）</option>
              </FieldSelect>
            </FormRow>
            <FormRow
              label="429 冷却基准（秒）"
              tip="触发 429 限流后的首次冷却秒数，连续触发将指数退避拉长"
            >
              <FieldInput
                type="number"
                min={5}
                max={600}
                value={editingPool.cooldown_base_secs}
                onChange={(e) =>
                  setEditingPool({
                    ...editingPool,
                    cooldown_base_secs: Number(e.target.value) || 15,
                  })
                }
                className={inputCls}
              />
            </FormRow>
            <FormRow
              label={`成员账号 (${editingPool.account_ids.length})`}
              tip="请确保勾选的账号或 SA 组均已被加入目标共享盘的成员列表"
              group
            >
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 max-h-56 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
                {accounts.length === 0 ? (
                  <div className="py-6 text-center text-xs text-slate-400">
                    暂无可选账号，请先添加 OAuth 或批量导入 SA
                  </div>
                ) : (
                  accounts.map((a) => {
                    const checked = editingPool.account_ids.includes(a.id);
                    const isSa = a.auth_type === 'service_account';
                    return (
                      <label
                        key={a.id}
                        className="flex items-center justify-between gap-2 px-3 py-2 text-xs hover:bg-slate-50 dark:hover:bg-zinc-800/50 cursor-pointer"
                      >
                        <span className="flex items-center gap-2 min-w-0">
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={() => toggleMember(a.id)}
                            className="rounded border-slate-300 text-blue-600"
                          />
                          <span className="font-medium text-slate-800 dark:text-zinc-200 truncate">
                            {a.name}
                          </span>
                          <span className="font-mono text-[11px] text-slate-400 truncate">
                            {a.email}
                          </span>
                        </span>
                        <span className="flex items-center gap-1.5 shrink-0">
                          <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px]">
                            {isSa ? 'SA' : 'OAuth'}
                          </span>
                          <span className="text-[10px] text-slate-400">
                            {a.read_only_lock ? '只读' : '读写'}
                          </span>
                        </span>
                      </label>
                    );
                  })
                )}
              </div>
            </FormRow>
          </div>
        </Modal>
      )}

      {/* 10-per-batch SA Email Copy Modal */}
      {copyEmailsModal && (
        <Modal
          title={`复制 SA 邮箱（每批 10 个） - ${copyEmailsModal.poolName}`}
          widthCls="max-w-3xl"
          onClose={() => setCopyEmailsModal(null)}
          footer={
            <button
              type="button"
              onClick={() => setCopyEmailsModal(null)}
              className={btnSecondaryCls}
            >
              关闭
            </button>
          }
        >
          <CopySaEmailsBox emails={copyEmailsModal.emails} notify={notify} />
        </Modal>
      )}

      {deletingPool && (
        <Modal
          title={`删除号池 · ${deletingPool.name}`}
          widthCls="max-w-lg"
          onClose={() => !deletingPoolBusy && setDeletingPool(null)}
          footer={
            <div className="flex items-center justify-end gap-2">
              <button
                type="button"
                disabled={deletingPoolBusy}
                onClick={() => setDeletingPool(null)}
                className={btnSecondaryCls}
              >
                取消
              </button>
              <button
                type="button"
                disabled={deletingPoolBusy}
                onClick={() => void handleConfirmDeletePool()}
                className={btnDangerCls}
              >
                {deletingPoolBusy ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Trash2 className="h-3.5 w-3.5" />
                )}
                确认删除号池
              </button>
            </div>
          }
        >
          <div className="space-y-3 text-xs">
            <p className="text-slate-600 dark:text-zinc-300">
              删除号池后，已绑定此号池的共享盘会自动回落到网盘主账号，不会影响任何云端文件。请选择对池内本地账号的处理方式：
            </p>
            <div className="space-y-2">
              <label className="flex items-start gap-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5 cursor-pointer">
                <input
                  type="radio"
                  name="deletePoolScope"
                  checked={!deletePoolIncludeLocalSas}
                  onChange={() => setDeletePoolIncludeLocalSas(false)}
                  className="mt-0.5"
                />
                <div>
                  <div className="font-medium text-slate-800 dark:text-zinc-100">
                    仅删除号池分组（保留池内账号记录）
                  </div>
                  <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                    账号仍保留在「Google 账号」列表里，后续可编入其他号池。
                  </div>
                </div>
              </label>
              <label className="flex items-start gap-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-2.5 cursor-pointer">
                <input
                  type="radio"
                  name="deletePoolScope"
                  checked={deletePoolIncludeLocalSas}
                  onChange={() => setDeletePoolIncludeLocalSas(true)}
                  className="mt-0.5"
                />
                <div>
                  <div className="font-medium text-slate-800 dark:text-zinc-100">
                    删除号池 + 同步删除池内本地 SA 记录（仅删本地，不动云端）
                  </div>
                  <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                    仅删除本池独享的 Service Account 本地记录（绝不删个人 OAuth 账号或被其他号池/网盘引用的账号）。
                  </div>
                </div>
              </label>
            </div>
            <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-2.5 flex flex-wrap items-center justify-between gap-2">
              <span className="text-[11px] text-slate-600 dark:text-zinc-400">
                需要连同共享盘权限、域名群组或 GCP 云端 SA 一起彻底清理？
              </span>
              <button
                type="button"
                onClick={() => {
                  const target = deletingPool;
                  setDeletingPool(null);
                  handleOpenAuthModal(target, 'cleanup');
                }}
                className="inline-flex items-center gap-1 rounded border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 py-1 text-[11px] font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800"
              >
                <span>打开全链路清理</span>
                <ArrowRight className="h-3.5 w-3.5 shrink-0" />
              </button>
            </div>
          </div>
        </Modal>
      )}
    </>
  );
}
