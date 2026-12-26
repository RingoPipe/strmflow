import { accountsApi } from '../../../api/accounts';
import { notify } from '../../../stores/toastStore';
import type { AccountPool, SaCleanupReport } from '../../../types/accounts';
import { getErrorMessage } from '../../../utils/error';
import {
  getPoolCleanupResultNotification,
  type SaCleanupValidateFields,
  validatePoolCleanupExecution,
} from './saCleanupExecutionHelpers';
import { buildPoolCleanupRequest } from './saCleanupHelpers';
import type { SaCleanupBusyMode } from './types';

export interface ExecutePoolCleanupParams {
  dryRun: boolean;
  pool?: AccountPool;
  report: SaCleanupReport | null;
  revokeDrive: boolean;
  driveAdminId: string;
  selectedDriveIds: string[];
  removeOrgMembers: boolean;
  deleteOrgGroup: boolean;
  groupEmail: string;
  isFreeGroupEmailInput: boolean;
  orgGroupAdminId: string;
  deleteGcpSas: boolean;
  gcpAccountId: string;
  deleteLocalSas: boolean;
  deletePool: boolean;
  validateFields: SaCleanupValidateFields;
  setBusy: (mode: SaCleanupBusyMode) => void;
  setReport: (report: SaCleanupReport | null) => void;
  scheduleResultScroll: () => void;
  onCleaned: () => Promise<void>;
  onPoolDeleted?: () => void;
}

export async function executePoolCleanup({
  dryRun,
  pool,
  report,
  revokeDrive,
  driveAdminId,
  selectedDriveIds,
  removeOrgMembers,
  deleteOrgGroup,
  groupEmail,
  isFreeGroupEmailInput,
  orgGroupAdminId,
  deleteGcpSas,
  gcpAccountId,
  deleteLocalSas,
  deletePool,
  validateFields,
  setBusy,
  setReport,
  scheduleResultScroll,
  onCleaned,
  onPoolDeleted,
}: ExecutePoolCleanupParams): Promise<void> {
  if (!pool) return;

  const preflight = validatePoolCleanupExecution({
    dryRun,
    report,
    stages: {
      revokeDrive,
      removeOrgMembers,
      deleteOrgGroup,
      deleteGcpSas,
      deleteLocalSas,
      deletePool,
    },
    validationInput: {
      revokeDrive,
      driveAdminId,
      selectedDriveIds,
      removeOrgMembers,
      deleteOrgGroup,
      isFreeGroupEmailInput,
      orgGroupAdminId,
      groupEmail,
      deleteGcpSas,
      gcpAccountId,
    },
    validateFields,
  });

  if (!preflight.ok) {
    if (preflight.errorToast) notify('error', preflight.errorToast);
    return;
  }

  setBusy(dryRun ? 'preview' : 'execute');
  try {
    const res = await accountsApi.cleanupSaProvision(
      buildPoolCleanupRequest({
        dryRun,
        poolId: pool.id,
        revokeDrive,
        driveAdminId,
        selectedDriveIds,
        groupEmail,
        isFreeGroupEmailInput,
        removeOrgMembers,
        deleteOrgGroup,
        orgGroupAdminId,
        deleteGcpSas,
        gcpAccountId,
        deleteLocalSas,
        deletePool,
      })
    );
    setReport(res);
    scheduleResultScroll();
    const toast = getPoolCleanupResultNotification(res, dryRun);
    if (dryRun) {
      notify(toast.type, toast.message);
    } else {
      await onCleaned();
      notify(toast.type, toast.message);
      if (res.pool_deleted) {
        onPoolDeleted?.();
      }
    }
  } catch (e: unknown) {
    notify('error', getErrorMessage(e, '清理执行失败'));
  } finally {
    setBusy('');
  }
}
