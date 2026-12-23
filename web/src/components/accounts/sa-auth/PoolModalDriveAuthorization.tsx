import { FieldSelect, FormRow } from '../../ui/FormControls';
import { selectCls } from '../../ui/styles';
import { useSaAuthContext } from './saAuthContext';
import { POOL_MODAL_DRIVE_ROLE_OPTIONS, formatOAuthAccountOptionLabel } from './saAuthHelpers';
import type { SaDriveRoleOption } from './types';

export function PoolModalDriveAuthorization() {
  const { oauthAccounts, teamDrives, value, onChange, fieldErrors, state } = useSaAuthContext();
  const { authMode, driveAdminAccountId, driveRole, selectedDriveIds } = value;
  const { toggleDrive: onToggleDrive } = state;
  const isDirectSa = authMode === 'direct_sa';
  const showDriveRoleAndTargets = isDirectSa || Boolean(driveAdminAccountId);

  return (
    <>
      <FormRow
        label={isDirectSa ? '共享盘管理员账号' : '共享盘管理员 (选填)'}
        required={isDirectSa}
        error={fieldErrors.driveAdminAccountId}
        tip={
          isDirectSa
            ? '需要目标共享盘的管理员权限'
            : '留空则不操作共享盘，由你手动将群组添加到目标共享盘'
        }
      >
        <FieldSelect
          value={driveAdminAccountId}
          onChange={(e) => onChange({ driveAdminAccountId: e.target.value })}
          className={selectCls}
        >
          <option value="">
            {isDirectSa ? '-- 请选择共享盘管理员 OAuth 账号 --' : '不填写（手动将群组加入共享盘）'}
          </option>
          {oauthAccounts.map((a) => (
            <option key={a.id} value={a.id}>
              {formatOAuthAccountOptionLabel(a, false)}
            </option>
          ))}
        </FieldSelect>
      </FormRow>

      {showDriveRoleAndTargets && (
        <>
          <FormRow label="授予角色">
            <FieldSelect
              value={driveRole}
              onChange={(e) => onChange({ driveRole: e.target.value as SaDriveRoleOption })}
              className={selectCls}
            >
              {POOL_MODAL_DRIVE_ROLE_OPTIONS.map((opt) => (
                <option key={opt.key} value={opt.key}>
                  {opt.label}
                </option>
              ))}
            </FieldSelect>
          </FormRow>
          <FormRow label="目标共享盘" error={fieldErrors.selectedDriveIds} group>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
              {teamDrives.map((d) => {
                const checked = selectedDriveIds.includes(d.drive_id);
                return (
                  <label
                    key={d.drive_id}
                    className="flex items-center gap-2 rounded border border-border-default px-2.5 py-1.5 text-xs cursor-pointer"
                  >
                    <input
                      type="checkbox"
                      checked={checked}
                      onChange={() => onToggleDrive(d.drive_id)}
                    />
                    <span className="truncate">{d.drive_name}</span>
                  </label>
                );
              })}
            </div>
          </FormRow>
        </>
      )}
    </>
  );
}
