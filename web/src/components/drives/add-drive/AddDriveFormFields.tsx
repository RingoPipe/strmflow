import type { GoogleAccount } from '../../../types/accounts';
import type { CloudProviderType } from '../../../types/drives';
import { FieldInput, FieldSelect, FormRow, Switch } from '../../ui/FormControls';
import { inputCls, selectCls } from '../../ui/styles';
import { OpenListConfigFields } from '../OpenListConfigFields';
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
  onClearErrors?: () => void;
}

export function AddDriveFormFields({
  accounts,
  newDrive,
  fieldErrors,
  onChange,
  onValidatedFieldChange,
  onClearErrors,
}: AddDriveFormFieldsProps) {
  const isOpenList = newDrive.provider_type === 'open_list';

  return (
    <>
      <FormRow label="网盘来源" required tip="支持 Google Drive 与 OpenList / Alist 服务">
        <FieldSelect
          value={newDrive.provider_type}
          onChange={(e) => {
            const nextProvider: CloudProviderType =
              e.target.value === 'open_list' ? 'open_list' : 'google_drive';
            onClearErrors?.();
            onChange({
              ...newDrive,
              provider_type: nextProvider,
              is_team_drive: nextProvider === 'google_drive' ? newDrive.is_team_drive : false,
            });
          }}
          className={selectCls}
        >
          <option value="google_drive">Google Drive</option>
          <option value="open_list">OpenList / Alist</option>
        </FieldSelect>
      </FormRow>
      {isOpenList ? (
        <>
          <OpenListConfigFields
            config={newDrive.openlist_config}
            hostError={fieldErrors.openlist_host}
            onChange={(nextCfg) =>
              onValidatedFieldChange('openlist_host', {
                ...newDrive,
                openlist_config: nextCfg,
              })
            }
          />
          <FormRow label="显示名称" required error={fieldErrors.drive_name}>
            <FieldInput
              value={newDrive.drive_name}
              onChange={(e) =>
                onValidatedFieldChange('drive_name', { ...newDrive, drive_name: e.target.value })
              }
              placeholder="例如 115-OpenList"
              className={inputCls}
            />
          </FormRow>
          <FormRow
            label="自定义 Drive ID"
            error={fieldErrors.drive_id}
            tip="可选，留空时由系统自动生成唯一 ID"
          >
            <FieldInput
              value={newDrive.drive_id}
              onChange={(e) =>
                onValidatedFieldChange('drive_id', { ...newDrive, drive_id: e.target.value })
              }
              placeholder="留空自动生成"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="备注">
            <FieldInput
              value={newDrive.remark}
              onChange={(e) => onChange({ ...newDrive, remark: e.target.value })}
              className={inputCls}
            />
          </FormRow>
        </>
      ) : (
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
      )}
    </>
  );
}
