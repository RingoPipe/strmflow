import type React from 'react';
import type { AccountPool, GoogleAccount, SaCleanupReport } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';

export interface FreeGroupItem {
  email: string;
  drive_names: string[];
  source: string;
  manage_url: string;
}

export type SaCleanupFieldKey =
  'driveAdminId' | 'selectedDriveIds' | 'orgGroupAdminId' | 'groupEmail' | 'gcpAccountId';

export type SaCleanupBusyMode = '' | 'preview' | 'execute';

export interface SaCleanupFlowLayoutParts {
  content: React.ReactNode;
  busy: SaCleanupBusyMode;
  report: SaCleanupReport | null;
  handlePreview: () => Promise<void>;
  handleExecute: () => Promise<void>;
}

export interface SaCleanupFlowProps {
  targetMode: 'pool' | 'direct_sas';
  pool?: AccountPool;
  selectedSas?: GoogleAccount[];
  accounts: GoogleAccount[];
  pools?: AccountPool[];
  drives: DriveRecord[];
  activeJobs?: ActiveJob[];
  onCleaned: () => Promise<void>;
  onPoolDeleted?: () => void;
  onBusyChange?: (busy: boolean) => void;
  renderLayout?: (parts: SaCleanupFlowLayoutParts) => React.ReactNode;
}

export interface PoolCleanupStageFlags {
  revokeDrive: boolean;
  removeOrgMembers: boolean;
  deleteOrgGroup: boolean;
  deleteGcpSas: boolean;
  deleteLocalSas: boolean;
  deletePool: boolean;
}

export interface PoolCleanupValidationInput {
  revokeDrive: boolean;
  driveAdminId: string;
  selectedDriveIds: string[];
  removeOrgMembers: boolean;
  deleteOrgGroup: boolean;
  isFreeGroupEmailInput: boolean;
  orgGroupAdminId: string;
  groupEmail: string;
  deleteGcpSas: boolean;
  gcpAccountId: string;
}

export interface PoolCleanupRequestInput extends PoolCleanupStageFlags {
  dryRun: boolean;
  poolId: string;
  driveAdminId: string;
  selectedDriveIds: string[];
  groupEmail: string;
  isFreeGroupEmailInput: boolean;
  orgGroupAdminId: string;
  gcpAccountId: string;
}

export interface DirectCleanupRequestInput {
  dryRun: boolean;
  selectedSas: GoogleAccount[];
  revokeDrive: boolean;
  driveAdminId: string;
  selectedDriveIds: string[];
  groupEmail: string;
  removeOrgMembers: boolean;
  orgGroupAdminId: string;
  deleteGcpSas: boolean;
  gcpAccountId: string;
  deleteLocalSas: boolean;
}
