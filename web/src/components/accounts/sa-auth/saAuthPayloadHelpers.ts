import type { DriveAdminCheckItem } from '../../../types/accounts';
import type { SaAuthPayload, SaAuthPayloadInput, SaAuthValidationInput } from './types';

export function buildDriveCheckMap(
  driveChecks: DriveAdminCheckItem[]
): Map<string, DriveAdminCheckItem> {
  const map = new Map<string, DriveAdminCheckItem>();
  driveChecks.forEach((item) => map.set(item.drive_id, item));
  return map;
}

type DriveCheckBadgeTone = 'error' | 'warning' | 'ok';

export function getDriveCheckBadgeTone(check: DriveAdminCheckItem): DriveCheckBadgeTone {
  if (check.error || !check.can_manage_members) return 'error';
  if (check.total_members > 550) return 'warning';
  return 'ok';
}

export function validateOrgGroupLoadAccount(accountId: string): string | null {
  if (!accountId) return '请先选择域名群组管理员账号';
  return null;
}

export function validateDriveCheckAccount(accountId: string): string | null {
  if (!accountId) return '请先选择共享盘管理员 OAuth 账号后再执行水位预检';
  return null;
}

interface DriveCheckRequestPayload {
  drive_admin_account_id: string;
  drive_ids: string[] | undefined;
  pool_id: string | undefined;
}

export function buildDriveCheckPayload(params: {
  driveAdminAccountId: string;
  selectedDriveIds: string[];
  checkPoolId?: string;
}): DriveCheckRequestPayload {
  return {
    drive_admin_account_id: params.driveAdminAccountId,
    drive_ids: params.selectedDriveIds.length > 0 ? params.selectedDriveIds : undefined,
    pool_id: params.checkPoolId || undefined,
  };
}

export function validateSaAuthConfig(input: SaAuthValidationInput): string | null {
  if (input.authMode === 'org_group') {
    if (!input.orgGroupAccountId) {
      return '域名组织群组模式请选择域名群组管理员 OAuth 账号';
    }
    if (!input.groupEmail.trim()) {
      return '请填写目标域名群组邮箱（例如 sa-pool@your-domain.com）';
    }
  }

  if (input.authMode === 'direct_sa') {
    if (!input.driveAdminAccountId) {
      return '管理员直加 SA 模式必须选择共享盘管理员 OAuth 账号';
    }
    if (input.selectedDriveIds.length === 0) {
      return '请至少勾选 1 个目标共享盘';
    }
  }

  return null;
}

export function buildSaAuthPayload(input: SaAuthPayloadInput): SaAuthPayload {
  const isGenerateOnly = input.authMode === 'generate_only';
  const driveAdminAccountId = isGenerateOnly ? '' : input.driveAdminAccountId;
  const driveIds = driveAdminAccountId ? input.selectedDriveIds : [];

  return {
    auth_mode: input.authMode,
    org_group_account_id: input.authMode === 'org_group' ? input.orgGroupAccountId : '',
    group_email: isGenerateOnly || input.authMode === 'direct_sa' ? '' : input.groupEmail.trim(),
    group_name: input.authMode === 'org_group' ? (input.groupName ?? '').trim() : '',
    create_group_if_missing:
      input.authMode === 'org_group' ? (input.createGroupIfMissing ?? true) : false,
    drive_admin_account_id: driveAdminAccountId,
    drive_ids: driveIds,
    drive_role: input.driveRole,
    grant_group_to_drives: Boolean(driveAdminAccountId && driveIds.length > 0),
  };
}
