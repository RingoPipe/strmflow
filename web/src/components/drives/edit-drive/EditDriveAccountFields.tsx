import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import { FieldSelect, FormRow } from '../../ui/FormControls';
import { selectCls } from '../../ui/styles';
import {
  formatAccountOptionLabel,
  hasEffectiveWatchAccountChanged,
  type EditDriveDraft,
} from './editDriveForm';

interface EditDriveAccountFieldsProps {
  editDrive: EditDriveDraft;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountError?: string;
  onChange: (next: EditDriveDraft) => void;
}

export function EditDriveAccountFields({
  editDrive,
  accounts,
  pools,
  accountError,
  onChange,
}: EditDriveAccountFieldsProps) {
  return (
    <>
      <FormRow label="Drive ID / 类型" tip="唯一标识与盘类型不可直接修改，换盘请删除重加" group>
        <div className="flex items-center gap-2 rounded-md border border-border-default bg-surface-subtle px-3 py-2 text-xs">
          <span className="font-mono text-ink-secondary break-all">
            {editDrive.original.drive_id}
          </span>
          <span className="shrink-0 rounded bg-surface-subtle px-1.5 py-0.5 text-[11px] text-ink-secondary">
            {editDrive.original.is_team_drive ? '共享盘' : '个人盘'}
          </span>
        </div>
      </FormRow>
      <FormRow
        label="所属授权账号"
        required
        error={accountError}
        tip="切换账号保留目录树；写入操作需可写账号"
      >
        <FieldSelect
          value={editDrive.account_id}
          onChange={(e) => onChange({ ...editDrive, account_id: e.target.value })}
          className={selectCls}
        >
          {(accounts.length === 0 || !editDrive.account_id) && <option value="">请选择</option>}
          {accounts.map((account) => (
            <option key={account.id} value={account.id}>
              {formatAccountOptionLabel(account)}
            </option>
          ))}
        </FieldSelect>
      </FormRow>
      <FormRow label="Webhook / 增量通知账号" tip="可选，指定推送监听与增量拉取专用账号">
        <FieldSelect
          value={editDrive.watch_account_id}
          onChange={(e) => onChange({ ...editDrive, watch_account_id: e.target.value })}
          className={selectCls}
        >
          <option value="">-- 跟随主账号（默认） --</option>
          {accounts.map((account) => (
            <option key={account.id} value={account.id}>
              {formatAccountOptionLabel(account)}
            </option>
          ))}
        </FieldSelect>
        {hasEffectiveWatchAccountChanged(editDrive) && (
          <p role="status" className="mt-1.5 text-[11px] text-ink-warning">
            提示：实际 Push
            通知账号发生变更，保存后会自动停用旧通道，请重新点击「注册Push」以新通知账号开启。
          </p>
        )}
      </FormRow>
      <FormRow label="绑定并发读号池" tip="可选，绑定号池用于并发拉树与多号分摊">
        <FieldSelect
          value={editDrive.pool_id}
          onChange={(e) => onChange({ ...editDrive, pool_id: e.target.value })}
          className={selectCls}
        >
          <option value="">-- 不绑定（仅使用主账号） --</option>
          {pools.map((pool) => (
            <option key={pool.id} value={pool.id}>
              {pool.name}（{pool.account_ids.length} 个账号）
            </option>
          ))}
        </FieldSelect>
      </FormRow>
    </>
  );
}
