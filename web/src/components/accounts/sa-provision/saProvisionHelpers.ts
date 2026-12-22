import type {
  SaProvisionAuthMode,
  SaProvisionRunReport,
  SaProvisionRunReq,
} from '../../../types/accounts';
import type { SaDriveRoleOption } from '../SaAuthModeConfigurator';

export type SaProvisionSourceMode = 'generate' | 'existing_pool';
export type SaProvisionFieldKey =
  | 'gcpAccountId'
  | 'projectId'
  | 'saCount'
  | 'existingPoolId'
  | 'orgGroupAccountId'
  | 'groupEmail'
  | 'driveAdminAccountId'
  | 'selectedDriveIds';
type SaProjectRiskLevel = 'safe' | 'medium' | 'high';

export const SA_COUNT_PRESETS = [10, 15, 20, 25, 30] as const;

export interface SaProvisionValidationInput {
  sourceMode: SaProvisionSourceMode;
  gcpAccountId: string;
  createNewProject: boolean;
  projectId: string;
  existingPoolId: string;
  authMode: SaProvisionAuthMode;
  orgGroupAccountId: string;
  groupEmail: string;
  driveAdminAccountId: string;
  selectedDriveIds: string[];
}

export interface SaProvisionFieldValidationInput extends SaProvisionValidationInput {
  saCount: number;
}

export interface SaProvisionRequestInput extends SaProvisionValidationInput {
  newProjectName: string;
  saCount: number;
  saPrefix: string;
  readOnlyLock: boolean;
  targetPoolId: string;
  newPoolName: string;
  groupName: string;
  createGroupIfMissing: boolean;
  driveRole: SaDriveRoleOption;
}

interface RunButtonLabelParams {
  running: boolean;
  sourceMode: SaProvisionSourceMode;
  saCount: number;
  authMode: SaProvisionAuthMode;
  driveAdminAccountId: string;
  selectedDriveCount: number;
}

export function clampSaCount(value: number | string): number {
  const numeric = Number(value) || 1;
  return Math.max(1, Math.min(100, numeric));
}

export function estimateProvisionSeconds(saCount: number): number {
  return Math.ceil(saCount * 1.6);
}

export function getProjectedProjectSaCount(
  createNewProject: boolean,
  existingSaInProject: number,
  saCount: number
): number {
  return createNewProject ? saCount : existingSaInProject + saCount;
}

export function getProjectSaRiskLevel(projectedProjectSas: number): SaProjectRiskLevel {
  if (projectedProjectSas > 50) return 'high';
  if (projectedProjectSas > 30) return 'medium';
  return 'safe';
}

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

export function buildSaProvisionRequest(input: SaProvisionRequestInput): SaProvisionRunReq {
  const isGenerate = input.sourceMode === 'generate';
  return {
    generate_sas: isGenerate,
    gcp_account_id: isGenerate ? input.gcpAccountId : '',
    project_id: isGenerate ? input.projectId.trim() : '',
    create_new_project: isGenerate ? input.createNewProject : false,
    new_project_name: input.newProjectName.trim(),
    sa_count: input.saCount,
    sa_name_prefix: input.saPrefix.trim() || 'sf-sa',
    read_only_lock: input.readOnlyLock,
    pool_id: isGenerate ? input.targetPoolId : input.existingPoolId,
    new_pool_name: isGenerate && !input.targetPoolId ? input.newPoolName.trim() : '',
    auth_mode: input.authMode,
    org_group_account_id: input.authMode === 'org_group' ? input.orgGroupAccountId : '',
    group_email: input.groupEmail.trim(),
    group_name: input.groupName.trim(),
    create_group_if_missing: input.createGroupIfMissing,
    drive_admin_account_id: input.driveAdminAccountId,
    drive_ids: input.driveAdminAccountId ? input.selectedDriveIds : [],
    drive_role: input.driveRole,
    grant_group_to_drives: Boolean(input.driveAdminAccountId && input.selectedDriveIds.length > 0),
  };
}

export function formatRunButtonLabel({
  running,
  sourceMode,
  saCount,
  authMode,
  driveAdminAccountId,
  selectedDriveCount,
}: RunButtonLabelParams): string {
  if (running) return '正在温和执行中（可在右上角任务抽屉暂停/停止）...';
  const prefix = sourceMode === 'generate' ? `签发 ${saCount} 个 SA` : '读取所选号池 SA';
  if (authMode === 'generate_only') return `开始${prefix}（仅入池不授权）`;
  if (authMode === 'org_group') {
    return driveAdminAccountId
      ? `${prefix} + 自动拉入域名群组 + 授权 ${selectedDriveCount} 个网盘`
      : `${prefix} + 自动拉入域名群组（网盘加群留待手动）`;
  }
  if (authMode === 'free_group') {
    return driveAdminAccountId
      ? `${prefix} + 生成分批复制 + 自动加免费群组到 ${selectedDriveCount} 个网盘`
      : `${prefix} + 生成 10 个一批复制清单（手动加群）`;
  }
  return `${prefix} + 管理员直加到 ${selectedDriveCount} 个共享盘`;
}

export function formatSaProvisionReceiptSummary(report: SaProvisionRunReport | null): string {
  if (!report) return '';
  const parts: string[] = [
    report.cancelled ? '执行回执：已手动停止' : '执行回执已完成',
    `耗时 ${(report.duration_ms / 1000).toFixed(1)}s`,
  ];
  if (report.created_sa_count > 0) {
    parts.push(`新签发 SA ${report.created_sa_count} 个`);
  }
  parts.push(`目标 SA 共 ${report.target_sa_emails.length} 个`);
  if (report.group_members_added > 0 || report.group_members_skipped > 0) {
    parts.push(`群组拉人新增 ${report.group_members_added}、跳过 ${report.group_members_skipped}`);
  }
  if (
    report.drive_perms_created > 0 ||
    report.drive_perms_updated > 0 ||
    report.drive_perms_skipped > 0
  ) {
    parts.push(
      `网盘权限新增 ${report.drive_perms_created}、更新 ${report.drive_perms_updated}、跳过 ${report.drive_perms_skipped}`
    );
  }
  return parts.join('，');
}
