import type {
  PoolCleanupStageFlags,
  PoolCleanupValidationInput,
  SaCleanupFieldKey,
} from '../types';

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
