import type { SaCleanupReport, SaCleanupReq } from '../../../../types/accounts';
import type { ActiveJob } from '../../../../types/common';
import type { DirectCleanupRequestInput, PoolCleanupRequestInput } from '../types';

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
