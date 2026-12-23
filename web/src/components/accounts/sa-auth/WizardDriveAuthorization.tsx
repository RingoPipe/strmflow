import { Loader2, ShieldCheck } from 'lucide-react';
import { FieldSelect, FormRow } from '../../ui/FormControls';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnSecondaryCls, selectCls } from '../../ui/styles';
import { ManualDriveGrantNotice } from './ManualDriveGrantNotice';
import { WizardDriveTargetList } from './WizardDriveTargetList';
import { useSaAuthContext } from './saAuthContext';
import { WIZARD_DRIVE_ROLE_OPTIONS, formatOAuthAccountOptionLabel } from './saAuthHelpers';

export function WizardDriveAuthorization() {
  const { oauthAccounts, value, onChange, fieldErrors, state } = useSaAuthContext();
  const { authMode, driveAdminAccountId, driveRole } = value;
  const {
    checkingDrives,
    handleCheckDrives: onCheckDrives,
    clearDriveChecks: onClearDriveChecks,
  } = state;
  const isDirectSa = authMode === 'direct_sa';
  const showDriveRoleAndTargets = isDirectSa || Boolean(driveAdminAccountId);

  return (
    <div className="rounded-lg border border-border-subtle p-3.5 space-y-2 bg-surface-card">
      <FormRow
        label={isDirectSa ? '共享盘管理员账号 (B)' : '共享盘管理员 (B · 选填)'}
        required={isDirectSa}
        error={fieldErrors.driveAdminAccountId}
        tip={
          isDirectSa
            ? '需具备目标共享盘管理员权限及读写 OAuth 授权'
            : '留空则跳过自动加盘，选管理员后将自动授权勾选的共享盘'
        }
      >
        <div className="flex flex-wrap gap-2">
          <FieldSelect
            value={driveAdminAccountId}
            onChange={(e) => {
              onChange({ driveAdminAccountId: e.target.value });
              onClearDriveChecks();
            }}
            className={`${selectCls} flex-1 min-w-[240px]`}
          >
            <option value="">
              {isDirectSa
                ? '-- 请选择共享盘管理员 OAuth 账号 --'
                : '不填写（手动将群组加入共享盘）'}
            </option>
            {oauthAccounts.map((a) => (
              <option key={a.id} value={a.id}>
                {formatOAuthAccountOptionLabel(a, true)}
              </option>
            ))}
          </FieldSelect>
          {driveAdminAccountId && (
            <button
              type="button"
              disabled={checkingDrives}
              onClick={() => void onCheckDrives()}
              className={btnSecondaryCls}
            >
              {checkingDrives ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <ShieldCheck className="h-3.5 w-3.5 text-ink-success" />
              )}
              预检共享盘成员水位
            </button>
          )}
        </div>
      </FormRow>

      {showDriveRoleAndTargets && (
        <>
          <FormRow label="授予共享盘角色" tip="只读拉树选查看者，去重回传选内容管理员" group>
            <ToggleButtonGroup ariaLabel="授予共享盘角色" className="flex flex-wrap gap-2">
              {WIZARD_DRIVE_ROLE_OPTIONS.map((r) => (
                <ToggleButton
                  key={r.key}
                  pressed={driveRole === r.key}
                  onClick={() => onChange({ driveRole: r.key })}
                  className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                    driveRole === r.key
                      ? 'border-ink-primary bg-surface-subtle text-ink-primary font-semibold'
                      : 'border-border-default bg-surface-card text-slate-600 dark:text-zinc-300'
                  }`}
                >
                  {r.label}
                </ToggleButton>
              ))}
            </ToggleButtonGroup>
          </FormRow>

          <WizardDriveTargetList />
        </>
      )}

      {!driveAdminAccountId && !isDirectSa && <ManualDriveGrantNotice />}
    </div>
  );
}
