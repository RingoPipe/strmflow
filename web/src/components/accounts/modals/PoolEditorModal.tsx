import { useState } from 'react';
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
  open = true,
  editingPool,
  accounts,
  dirty = false,
  saving,
  fieldErrors = {},
  onChange,
  onToggleMember,
  onSave,
  onClose,
}: {
  open?: boolean;
  editingPool: EditingPoolDraft;
  accounts: GoogleAccount[];
  dirty?: boolean;
  saving: boolean;
  fieldErrors?: Record<string, string>;
  onChange: (next: EditingPoolDraft) => void;
  onToggleMember: (aid: string) => void;
  onSave: () => Promise<void>;
  onClose: () => void;
}) {
  const [nameTouched, setNameTouched] = useState(false);
  const nameError =
    fieldErrors.name ?? (nameTouched && !editingPool.name.trim() ? '请填写号池名称' : undefined);

  return (
    <Modal
      open={open}
      title={editingPool.id ? `编辑号池 - ${editingPool.name}` : '新建 Google 号池'}
      widthCls="max-w-2xl"
      dirty={dirty}
      busy={saving}
      onClose={() => !saving && onClose()}
      footer={({ requestClose }) => (
        <>
          <button
            type="button"
            disabled={saving}
            onClick={requestClose}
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
      )}
    >
      <div className="space-y-2">
        <FormRow label="号池名称" required error={nameError}>
          <FieldInput
            value={editingPool.name}
            onChange={(e) => {
              setNameTouched(true);
              onChange({ ...editingPool, name: e.target.value });
            }}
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
          tip="选择号池内账号的请求分发方式"
          extra="最小并发优先避开繁忙账号；轮询均匀分发；主备仅在限流时切换。"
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
          tip="触发 429 后的首次冷却秒数"
          extra="连续触发 429 限流时将指数退避拉长冷却时间。"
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
          tip="所选账号需已加入目标共享盘"
          group
        >
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 max-h-56 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
            {accounts.length === 0 ? (
              <div className="py-6 text-center text-xs text-ink-muted">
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
                        className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
                      />
                      <span className="font-medium text-slate-800 dark:text-zinc-200 truncate">
                        {a.name}
                      </span>
                      <span className="font-mono text-[11px] text-ink-muted truncate">
                        {a.email}
                      </span>
                    </span>
                    <span className="flex items-center gap-1.5 shrink-0">
                      <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px]">
                        {isSa ? 'SA' : 'OAuth'}
                      </span>
                      <span className="text-[10px] text-ink-muted">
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
  open = true,
  poolName,
  emails,
  onClose,
  notify,
}: {
  open?: boolean;
  poolName: string;
  emails: string[];
  onClose: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  return (
    <Modal
      open={open}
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
