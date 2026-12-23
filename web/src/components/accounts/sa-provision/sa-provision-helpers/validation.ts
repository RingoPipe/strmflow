import type {
  SaProvisionFieldKey,
  SaProvisionFieldValidationInput,
  SaProvisionValidationInput,
} from './types';

export function getSaProvisionFieldErrors(
  input: SaProvisionFieldValidationInput
): Partial<Record<SaProvisionFieldKey, string | undefined>> {
  return {
    gcpAccountId:
      input.sourceMode === 'generate' && !input.gcpAccountId
        ? '请选择用于创建 SA 的 GCP OAuth 账号'
        : undefined,
    projectId:
      input.sourceMode === 'generate' && !input.createNewProject && !input.projectId.trim()
        ? '请先读取并选择一个 GCP 项目，或勾选「新建 GCP 项目」'
        : undefined,
    saCount:
      input.sourceMode === 'generate' && (input.saCount < 1 || input.saCount > 100)
        ? '签发数量需在 1～100 之间'
        : undefined,
    existingPoolId:
      input.sourceMode === 'existing_pool' && !input.existingPoolId
        ? '请选择一个已有 SA 号池'
        : undefined,
    orgGroupAccountId:
      input.authMode === 'org_group' && !input.orgGroupAccountId
        ? '域名组织群组模式请选择域名群组管理员 OAuth 账号'
        : undefined,
    groupEmail:
      input.authMode === 'org_group' && !input.groupEmail.trim()
        ? '请填写目标域名群组邮箱（例如 sa-pool@your-domain.com）'
        : undefined,
    driveAdminAccountId:
      input.authMode === 'direct_sa' && !input.driveAdminAccountId
        ? '管理员直加 SA 模式必须选择共享盘管理员 OAuth 账号'
        : undefined,
    selectedDriveIds:
      input.authMode === 'direct_sa' && input.selectedDriveIds.length === 0
        ? '请至少勾选 1 个目标共享盘'
        : undefined,
  };
}

export function validateSaProvisionInput(input: SaProvisionValidationInput): string | null {
  if (input.sourceMode === 'generate') {
    if (!input.gcpAccountId) {
      return '请选择用于创建 SA 的 GCP OAuth 账号';
    }
    if (!input.createNewProject && !input.projectId.trim()) {
      return '请先读取并选择一个 GCP 项目，或勾选「新建 GCP 项目」';
    }
  } else if (!input.existingPoolId) {
    return '请选择一个已有 SA 号池';
  }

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
