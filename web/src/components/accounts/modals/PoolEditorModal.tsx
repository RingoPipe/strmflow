import type { GoogleAccount, PoolScheduleStrategy } from '../../../types';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Modal,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from '../../UiPrimitives';
import { CopySaEmailsBox } from '../CopySaEmailsBox';
import { isServiceAccount } from '../accountFilters';

export interface EditingPoolDraft {
  id?: string;
  name: string;
  description: string;
  account_ids: string[];
  strategy: PoolScheduleStrategy;
  cooldown_base_secs: number;
}

export function PoolEditorModal({
  editingPool,
  accounts,
  saving,
  onChange,
  onToggleMember,
  onSave,
  onClose,
}: {
  editingPool: EditingPoolDraft;
  accounts: GoogleAccount[];
  saving: boolean;
  onChange: (next: EditingPoolDraft) => void;
  onToggleMember: (aid: string) => void;
  onSave: () => Promise<void>;
  onClose: () => void;
}) {
  return (
    <Modal
      title={editingPool.id ? `编辑号池 - ${editingPool.name}` : '新建 Google 号池'}
      widthCls="max-w-2xl"
      onClose={() => !saving && onClose()}
      footer={
        <>
          <button
            type="button"
            disabled={saving}
            onClick={onClose}
            className={btnSecondaryCls}
          >
            取消
          </button>
          <button
            type="button"
            disabled={saving || !editingPool.name.trim()}
            onClick={() => void onSave()}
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
            onChange={(e) => onChange({ ...editingPool, name: e.target.value })}
            placeholder="例如：动漫只读并发池"
            className={inputCls}
          />
        </FormRow>
        <FormRow label="备注说明">
          <FieldInput
            value={editingPool.description}
            onChange={(e) => onChange({ ...editingPool, description: e.target.value })}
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
              onChange({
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
              onChange({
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
                const isSa = isServiceAccount(a);
                return (
                  <label
                    key={a.id}
                    className="flex items-center justify-between gap-2 px-3 py-2 text-xs hover:bg-slate-50 dark:hover:bg-zinc-800/50 cursor-pointer"
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => onToggleMember(a.id)}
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
  );
}

export function PoolCopySaEmailsModal({
  poolName,
  emails,
  onClose,
  notify,
}: {
  poolName: string;
  emails: string[];
  onClose: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  return (
    <Modal
      title={`复制 SA 邮箱（每批 10 个） - ${poolName}`}
      widthCls="max-w-3xl"
      onClose={onClose}
      footer={
        <button type="button" onClick={onClose} className={btnSecondaryCls}>
          关闭
        </button>
      }
    >
      <CopySaEmailsBox emails={emails} notify={notify} />
    </Modal>
  );
}
