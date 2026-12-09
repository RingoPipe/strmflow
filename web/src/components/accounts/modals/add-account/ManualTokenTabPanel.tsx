import {
  FieldInput,
  FormRow,
  SecretInput,
  Switch,
  btnPrimaryCls,
  inputCls,
} from '../../../UiPrimitives';
import type { ManualAccountForm } from './types';

interface ManualTokenTabPanelProps {
  manualAcc: ManualAccountForm;
  onChange: (next: ManualAccountForm) => void;
  isBusy: boolean;
  onSubmit: () => void;
}

export function ManualTokenTabPanel({
  manualAcc,
  onChange,
  isBusy,
  onSubmit,
}: ManualTokenTabPanelProps) {
  return (
    <div className="space-y-1">
      <FormRow label="备注名称" required>
        <FieldInput
          value={manualAcc.name}
          onChange={(e) => onChange({ ...manualAcc, name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="Client ID" required>
        <FieldInput
          value={manualAcc.client_id}
          onChange={(e) => onChange({ ...manualAcc, client_id: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="Client Secret" required>
        <SecretInput
          value={manualAcc.client_secret}
          onChange={(v) => onChange({ ...manualAcc, client_secret: v })}
        />
      </FormRow>
      <FormRow label="Refresh Token" required>
        <SecretInput
          value={manualAcc.refresh_token}
          onChange={(v) => onChange({ ...manualAcc, refresh_token: v })}
        />
      </FormRow>
      <FormRow label="只读安全锁">
        <div className="pt-1">
          <Switch
            checked={manualAcc.read_only_lock}
            onChange={(v) => onChange({ ...manualAcc, read_only_lock: v })}
          />
        </div>
      </FormRow>
      <div className="flex justify-end pt-3">
        <button type="button" disabled={isBusy} onClick={onSubmit} className={btnPrimaryCls}>
          保存账号
        </button>
      </div>
    </div>
  );
}
