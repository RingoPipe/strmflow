import type { SaProvisionAuthMode } from '../../../../types/accounts';
import type { SaDriveRoleOption } from '../../SaAuthModeConfigurator';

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

export type SaProjectRiskLevel = 'safe' | 'medium' | 'high';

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

export interface RunButtonLabelParams {
  running: boolean;
  sourceMode: SaProvisionSourceMode;
  saCount: number;
  authMode: SaProvisionAuthMode;
  driveAdminAccountId: string;
  selectedDriveCount: number;
}
