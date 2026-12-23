import type { SaAuthFormValue } from '../../SaAuthModeConfigurator';

export type PoolGrantField =
  'orgGroupAccountId' | 'groupEmail' | 'driveAdminAccountId' | 'selectedDriveIds';

export type PoolGrantFieldErrors = Partial<Record<PoolGrantField, string>>;

export function getPoolGrantFieldErrors(form: SaAuthFormValue): PoolGrantFieldErrors {
  return {
    driveAdminAccountId:
      form.authMode === 'direct_sa' && !form.driveAdminAccountId
        ? '直加 SA 模式请选择共享盘管理员 OAuth 账号'
        : undefined,
    selectedDriveIds:
      form.authMode === 'direct_sa' && form.selectedDriveIds.length === 0
        ? '请至少勾选 1 个目标共享盘'
        : undefined,
    orgGroupAccountId:
      form.authMode === 'org_group' && !form.orgGroupAccountId
        ? '请选择域名群组管理员 OAuth 账号'
        : undefined,
    groupEmail:
      form.authMode === 'org_group' && !form.groupEmail.trim() ? '请填写组织群组邮箱' : undefined,
  };
}

export function getPoolGrantValidationToast(form: SaAuthFormValue): string | null {
  if (form.authMode === 'direct_sa' && !form.driveAdminAccountId) {
    return '直加 SA 模式请选择共享盘管理员 OAuth 账号';
  }
  if (form.authMode === 'direct_sa' && form.selectedDriveIds.length === 0) {
    return '请至少勾选 1 个目标共享盘';
  }
  if (form.authMode === 'org_group' && (!form.orgGroupAccountId || !form.groupEmail.trim())) {
    return '域名组织群组模式请选择域名群组管理员并填写群组邮箱';
  }
  return null;
}

export function buildPoolGrantPayload(poolId: string, form: SaAuthFormValue) {
  return {
    generate_sas: false,
    pool_id: poolId,
    auth_mode: form.authMode,
    org_group_account_id: form.authMode === 'org_group' ? form.orgGroupAccountId : '',
    group_email: form.groupEmail.trim(),
    create_group_if_missing: true,
    drive_admin_account_id: form.driveAdminAccountId,
    drive_ids: form.driveAdminAccountId ? form.selectedDriveIds : [],
    drive_role: form.driveRole,
    grant_group_to_drives: Boolean(form.driveAdminAccountId && form.selectedDriveIds.length > 0),
  };
}
