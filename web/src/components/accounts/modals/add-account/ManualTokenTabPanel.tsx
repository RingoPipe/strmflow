import { FieldInput, FormRow, Switch } from '../../../ui/FormControls';
import { SecretInput } from '../../../ui/SecretInput';
import { btnPrimaryCls, inputCls } from '../../../ui/styles';
import type { ManualAccountForm } from './types';

interface ManualTokenTabPanelProps {
  manualAcc: ManualAccountForm;
  onChange: (next: ManualAccountForm) => void;
  fieldErrors?: Partial<Record<'name' | 'client_id' | 'client_secret' | 'refresh_token', string>>;
  isBusy: boolean;
  onSubmit: () => void;
}

export function ManualTokenTabPanel({
  manualAcc,
  onChange,
  fieldErrors = {},
  isBusy,
  onSubmit,
}: ManualTokenTabPanelProps) {
  return (
    <form
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        onSubmit();
      }}
      className="space-y-1"
    >
      <FormRow label="备注名称" required error={fieldErrors.name}>
        <FieldInput
          value={manualAcc.name}
          onChange={(e) => onChange({ ...manualAcc, name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="Client ID" required error={fieldErrors.client_id}>
        <FieldInput
          value={manualAcc.client_id}
          onChange={(e) => onChange({ ...manualAcc, client_id: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="Client Secret" required error={fieldErrors.client_secret}>
        <SecretInput
          value={manualAcc.client_secret}
          onChange={(v) => onChange({ ...manualAcc, client_secret: v })}
        />
      </FormRow>
      <FormRow label="Refresh Token" required error={fieldErrors.refresh_token}>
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
        <button
          type="submit"
          disabled={isBusy}
          aria-busy={isBusy || undefined}
          className={btnPrimaryCls}
        >
          保存账号
        </button>
      </div>
    </form>
  );
}
