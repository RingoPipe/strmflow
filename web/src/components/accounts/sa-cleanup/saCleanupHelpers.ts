import type {
  AccountPool,
  GoogleAccount,
  SaCleanupReport,
  SaCleanupReq,
} from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';
import type {
  DirectCleanupRequestInput,
  PoolCleanupRequestInput,
  PoolCleanupStageFlags,
  PoolCleanupValidationInput,
  SaCleanupFieldKey,
} from './types';

const FREE_GOOGLE_GROUPS_SUFFIX = '@googlegroups.com';
const DEFAULT_FREE_GROUP_MANAGE_URL = 'https://groups.google.com/my-groups';

export function isFreeGoogleGroupEmail(groupEmail: string): boolean {
  return groupEmail.trim().toLowerCase().endsWith(FREE_GOOGLE_GROUPS_SUFFIX);
}

export function getFreeGroupManageUrl(groupEmail: string): string {
  const low = groupEmail.trim().toLowerCase();
  if (low.endsWith(FREE_GOOGLE_GROUPS_SUFFIX)) {
    const prefix = low.slice(0, -FREE_GOOGLE_GROUPS_SUFFIX.length);
    if (prefix) return `https://groups.google.com/g/${prefix}/members`;
  }
  return DEFAULT_FREE_GROUP_MANAGE_URL;
}

export function computeAffectedPools(
  isPoolMode: boolean,
  selectedSas: GoogleAccount[],
  pools: AccountPool[]
): AccountPool[] {
  if (isPoolMode) return [];
  const idSet = new Set(selectedSas.map((s) => s.id));
  return pools.filter((p) => p.account_ids.some((id) => idSet.has(id)));
}

export function computeInitialDriveIds(
  isPoolMode: boolean,
  pool: AccountPool | undefined,
  sharedDrives: DriveRecord[]
): string[] {
  if (isPoolMode && pool) {
    const bound = sharedDrives.filter((d) => d.pool_id === pool.id).map((d) => d.drive_id);
    return bound.length > 0 ? bound : sharedDrives.map((d) => d.drive_id);
  }
  return sharedDrives.map((d) => d.drive_id);
}

export function reconcileAccountSelection(
  prev: string,
  validIds: Set<string>,
  defaultId: string,
  transitionedFromEmpty: boolean
): string {
  if (prev) return validIds.has(prev) ? prev : defaultId;
  return transitionedFromEmpty ? defaultId : prev;
}

export function reconcileDriveSelection(
  prev: string[],
  validDriveIds: Set<string>,
  initialDriveIds: string[],
  transitionedFromEmpty: boolean
): string[] {
  if (prev.length === 0) {
    return transitionedFromEmpty ? initialDriveIds : prev;
  }
  const next = prev.filter((id) => validDriveIds.has(id));
  if (next.length === 0) {
    return initialDriveIds;
  }
  if (next.length === prev.length) {
    return prev;
  }
  return next;
}

export function hasAnyPoolCleanupStage(stages: PoolCleanupStageFlags): boolean {
  return (
    stages.revokeDrive ||
    stages.removeOrgMembers ||
    stages.deleteOrgGroup ||
    stages.deleteGcpSas ||
    stages.deleteLocalSas ||
    stages.deletePool
  );
}

export function buildPoolCleanupFieldErrors(
  input: PoolCleanupValidationInput
): Partial<Record<SaCleanupFieldKey, string | undefined>> {
  const needsOrgGroup =
    (input.removeOrgMembers || input.deleteOrgGroup) && !input.isFreeGroupEmailInput;
  return {
    driveAdminId:
      input.revokeDrive && !input.driveAdminId ? '共享盘收回：请选择共享盘管理员账号' : undefined,
    selectedDriveIds:
      input.revokeDrive && input.selectedDriveIds.length === 0
        ? '共享盘收回：请至少勾选 1 个目标共享盘'
        : undefined,
    orgGroupAdminId:
      needsOrgGroup && !input.orgGroupAdminId ? '请选择域名群组管理员账号' : undefined,
    groupEmail: needsOrgGroup && !input.groupEmail.trim() ? '请填写群组邮箱' : undefined,
    gcpAccountId:
      input.deleteGcpSas && !input.gcpAccountId
        ? 'GCP 云端 SA 清理：请选择 GCP 建号账号'
        : undefined,
  };
}

export function getPoolCleanupValidationToast(input: PoolCleanupValidationInput): string | null {
  if (input.revokeDrive && !input.driveAdminId) {
    return '共享盘收回：请选择共享盘管理员账号';
  }
  if (input.revokeDrive && input.selectedDriveIds.length === 0) {
    return '共享盘收回：请至少勾选 1 个目标共享盘';
  }
  if (
    (input.removeOrgMembers || input.deleteOrgGroup) &&
    !input.isFreeGroupEmailInput &&
    (!input.orgGroupAdminId || !input.groupEmail.trim())
  ) {
    return '域名群组清理：请选择域名群组管理员账号并填写群组邮箱';
  }
  if (input.deleteGcpSas && !input.gcpAccountId) {
    return 'GCP 云端 SA 清理：请选择 GCP 建号账号';
  }
  return null;
}

export function buildPoolCleanupRequest(input: PoolCleanupRequestInput): SaCleanupReq {
  return {
    dry_run: input.dryRun,
    pool_id: input.poolId,
    revoke_drive_permissions: input.revokeDrive,
    drive_admin_account_id: input.revokeDrive ? input.driveAdminId : '',
    drive_ids: input.revokeDrive ? input.selectedDriveIds : [],
    group_email: input.groupEmail.trim(),
    remove_from_org_group: !input.isFreeGroupEmailInput && input.removeOrgMembers,
    delete_org_group: !input.isFreeGroupEmailInput && input.deleteOrgGroup,
    org_group_account_id:
      !input.isFreeGroupEmailInput && (input.removeOrgMembers || input.deleteOrgGroup)
        ? input.orgGroupAdminId
        : '',
    delete_gcp_sas: input.deleteGcpSas,
    gcp_account_id: input.deleteGcpSas ? input.gcpAccountId : '',
    delete_local_sas: input.deleteLocalSas,
    delete_pool: input.deletePool,
  };
}

export function buildDirectCleanupRequest(input: DirectCleanupRequestInput): SaCleanupReq {
  return {
    dry_run: input.dryRun,
    pool_id: '',
    account_ids: input.selectedSas.map((s) => s.id),
    revoke_drive_permissions: input.revokeDrive,
    drive_admin_account_id: input.driveAdminId,
    drive_ids: input.selectedDriveIds,
    group_email: input.groupEmail.trim(),
    remove_from_org_group: input.removeOrgMembers,
    delete_org_group: false,
    org_group_account_id: input.orgGroupAdminId,
    delete_gcp_sas: input.deleteGcpSas,
    gcp_account_id: input.gcpAccountId,
    delete_local_sas: input.deleteLocalSas,
    delete_pool: false,
  };
}

export function buildPoolExecuteConfirmMessage(report: SaCleanupReport, poolName: string): string {
  const parts: string[] = [];
  if (report.drive_matched > 0) parts.push(`收回共享盘权限 ${report.drive_matched} 条`);
  if (report.org_group_members_matched > 0) {
    parts.push(`域名群组移出 SA ${report.org_group_members_matched} 个`);
  }
  if (report.org_group_will_delete) parts.push(`永久删除域名群组 ${report.org_group_email}`);
  if (report.gcp_sas_matched > 0) parts.push(`删除 GCP 云端 SA ${report.gcp_sas_matched} 个`);
  if (report.local_sas_matched > 0) parts.push(`删除本地 SA 记录 ${report.local_sas_matched} 个`);
  if (report.pool_will_delete) parts.push(`删除号池「${poolName}」`);
  return `确认执行号池清理操作？\n将依次执行：${parts.join('、')}。`;
}

export function matchCleanupActiveJob(
  jobs: ActiveJob[],
  isPoolMode: boolean
): ActiveJob | null | undefined {
  if (isPoolMode) {
    return (
      jobs.find((j) => j.kind === 'sa_provision' && j.action_label.includes('清理')) ||
      jobs.find((j) => j.kind === 'sa_provision') ||
      null
    );
  }
  return jobs.find((j) => j.kind === 'sa_cleanup');
}
