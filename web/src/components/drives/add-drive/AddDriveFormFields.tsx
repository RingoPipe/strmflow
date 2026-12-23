import type { GoogleAccount } from '../../../types/accounts';
import { FieldInput, FieldSelect, FormRow, Switch } from '../../ui/FormControls';
import { inputCls, selectCls } from '../../ui/styles';
import {
  formatAddDriveAccountLabel,
  type AddDriveDraft,
  type AddDriveField,
  type AddDriveFieldErrors,
} from './addDriveForm';

interface AddDriveFormFieldsProps {
  accounts: GoogleAccount[];
  newDrive: AddDriveDraft;
  fieldErrors: AddDriveFieldErrors;
  onChange: (next: AddDriveDraft) => void;
  onValidatedFieldChange: (field: AddDriveField, next: AddDriveDraft) => void;
}

export function AddDriveFormFields({
  accounts,
  newDrive,
  fieldErrors,
  onChange,
  onValidatedFieldChange,
}: AddDriveFormFieldsProps) {
  return (
    <>
      <FormRow label="授权账号" required error={fieldErrors.account_id}>
        <FieldSelect
          value={newDrive.account_id}
          onChange={(e) =>
            onValidatedFieldChange('account_id', { ...newDrive, account_id: e.target.value })
          }
          className={selectCls}
        >
          <option value="">请选择</option>
          {accounts.map((a) => (
            <option key={a.id} value={a.id}>
              {formatAddDriveAccountLabel(a)}
            </option>
          ))}
        </FieldSelect>
      </FormRow>
      <FormRow label="Webhook / 增量通知账号" tip="可选，指定推送监听与增量拉取专用账号">
        <FieldSelect
          value={newDrive.watch_account_id}
          onChange={(e) => onChange({ ...newDrive, watch_account_id: e.target.value })}
          className={selectCls}
        >
          <option value="">-- 跟随主账号（默认） --</option>
          {accounts.map((a) => (
            <option key={a.id} value={a.id}>
              {formatAddDriveAccountLabel(a)}
            </option>
          ))}
        </FieldSelect>
      </FormRow>
      <FormRow
        label="Drive ID"
        required
        error={fieldErrors.drive_id}
        tip="团队共享盘 ID 或个人盘填 root"
      >
        <FieldInput
          value={newDrive.drive_id}
          onChange={(e) =>
            onValidatedFieldChange('drive_id', {
              ...newDrive,
              drive_id: e.target.value,
              is_team_drive: e.target.value.trim() !== 'root',
            })
          }
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="显示名称" required error={fieldErrors.drive_name}>
        <FieldInput
          value={newDrive.drive_name}
          onChange={(e) =>
            onValidatedFieldChange('drive_name', { ...newDrive, drive_name: e.target.value })
          }
          className={inputCls}
        />
      </FormRow>
      <FormRow label="备注">
        <FieldInput
          value={newDrive.remark}
          onChange={(e) => onChange({ ...newDrive, remark: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="团队共享盘">
        <Switch
          checked={newDrive.is_team_drive}
          onChange={(v) => onChange({ ...newDrive, is_team_drive: v })}
        />
      </FormRow>
    </>
  );
}
