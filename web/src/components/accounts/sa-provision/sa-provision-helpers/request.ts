import type { SaProvisionRunReq } from '../../../../types/accounts';
import type { SaProvisionRequestInput } from './types';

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
