import { FieldInput, FieldTextarea, FormRow, Switch } from '../../../ui/FormControls';
import { SecretInput } from '../../../ui/SecretInput';
import { inputCls, textareaCls } from '../../../ui/styles';
import type { EditingAccountState } from './editAccountTypes';

interface AccountCredentialsSectionProps {
  editingAcc: EditingAccountState;
  fieldErrors?: Partial<Record<'name', string>>;
  onPatch: (patch: Partial<EditingAccountState>) => void;
}

export function AccountCredentialsSection({
  editingAcc,
  fieldErrors = {},
  onPatch,
}: AccountCredentialsSectionProps) {
  return (
    <>
      <FormRow label="备注名称" required error={fieldErrors.name}>
        <FieldInput
          value={editingAcc.name}
          onChange={(e) => onPatch({ name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      {editingAcc.auth_type === 'service_account' ? (
        <FormRow label="替换 SA 私钥">
          <FieldTextarea
            rows={4}
            value={editingAcc.sa_private_key}
            onChange={(e) => onPatch({ sa_private_key: e.target.value })}
            placeholder="留空保持原私钥不变"
            className={`${textareaCls} font-mono text-xs`}
          />
        </FormRow>
      ) : (
        <>
          <FormRow label="Client ID">
            <FieldInput
              value={editingAcc.client_id}
              onChange={(e) => onPatch({ client_id: e.target.value, reauthUrl: '' })}
              placeholder="留空保持不变"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="Client Secret">
            <SecretInput
              value={editingAcc.client_secret}
              onChange={(v) => onPatch({ client_secret: v, reauthUrl: '' })}
              placeholder="留空保持不变"
            />
          </FormRow>
          <FormRow label="Refresh Token">
            <SecretInput
              value={editingAcc.refresh_token}
              onChange={(v) => onPatch({ refresh_token: v })}
              placeholder="留空保持不变"
            />
          </FormRow>
        </>
      )}
      <FormRow label="单号 QPS 上限" tip="留空继承系统设置全局 QPS">
        <FieldInput
          type="number"
          step="0.5"
          min="0.5"
          max="50"
          value={editingAcc.qps_limit}
          onChange={(e) => onPatch({ qps_limit: e.target.value })}
          placeholder="留空继承全局默认"
          className={inputCls}
        />
      </FormRow>
      <FormRow label="账号启用">
        <div className="pt-1">
          <Switch
            checked={editingAcc.enabled}
            onChange={(v) => onPatch({ enabled: v })}
            label={editingAcc.enabled ? '参与号池与同步调度' : '已禁用（不参与调度）'}
          />
        </div>
      </FormRow>
      <FormRow
        label="只读保护"
        tip="开启后仅允许读取，禁止修改删除"
        extra="关闭后需确保凭证本身具备网盘读写权限。"
      >
        <div className="pt-1">
          <Switch
            checked={editingAcc.read_only_lock}
            onChange={(v) => onPatch({ read_only_lock: v })}
            label={editingAcc.read_only_lock ? '仅只读' : '允许读写'}
          />
        </div>
      </FormRow>
      {editingAcc.auth_type === 'service_account' && (
        <div className="mt-2 rounded-md border border-border-default bg-surface-subtle/70 px-3 py-2 text-[11px] text-ink-muted">
          Service Account 通过本地私钥实时签发 JWT，令牌 Scope 直接联动上方「只读保护」开关（开启 ={' '}
          <code>drive.readonly</code>，关闭 = <code>drive</code>），无需网页重新授权。
        </div>
      )}
    </>
  );
}
