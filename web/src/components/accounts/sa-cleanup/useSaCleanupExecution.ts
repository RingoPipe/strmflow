import { useCallback, useEffect, useRef, useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import { notify } from '../../../stores/toastStore';
import type { AccountPool, GoogleAccount, SaCleanupReport } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import { getErrorMessage } from '../../../utils/error';
import { prefersReducedMotion } from '../../../utils/motion';
import { useConfirm } from '../../ui/confirmContext';
import { useActiveJobPolling } from '../useActiveJobPolling';
import {
  buildDirectCleanupRequest,
  buildPoolCleanupFieldErrors,
  buildPoolCleanupRequest,
  buildPoolExecuteConfirmMessage,
  getPoolCleanupValidationToast,
  hasAnyPoolCleanupStage,
  matchCleanupActiveJob,
} from './saCleanupHelpers';
import type { SaCleanupBusyMode, SaCleanupFieldKey } from './types';

interface UseSaCleanupExecutionOptions {
  isPoolMode: boolean;
  pool?: AccountPool;
  selectedSas: GoogleAccount[];
  activeJobs: ActiveJob[];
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
  validateFields: (
    builder: () => Partial<Record<SaCleanupFieldKey, string | undefined | null | false>>
  ) => boolean;
  onCleaned: () => Promise<void>;
  onPoolDeleted?: () => void;
  onBusyChange?: (busy: boolean) => void;
}

export function useSaCleanupExecution({
  isPoolMode,
  pool,
  selectedSas,
  activeJobs,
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
  onCleaned,
  onPoolDeleted,
  onBusyChange,
}: UseSaCleanupExecutionOptions) {
  const confirmDialog = useConfirm();
  const [busy, setBusy] = useState<SaCleanupBusyMode>('');
  const [report, setReport] = useState<SaCleanupReport | null>(null);
  const resultRef = useRef<HTMLDivElement | null>(null);
  const scrollTimerRef = useRef<number | null>(null);

  const clearScrollTimer = useCallback(() => {
    if (scrollTimerRef.current !== null) {
      window.clearTimeout(scrollTimerRef.current);
      scrollTimerRef.current = null;
    }
  }, []);

  useEffect(() => clearScrollTimer, [clearScrollTimer]);

  useEffect(() => {
    onBusyChange?.(Boolean(busy));
  }, [busy, onBusyChange]);

  useEffect(() => () => onBusyChange?.(false), [onBusyChange]);

  const { activeJob, elapsedSec } = useActiveJobPolling({
    enabled: isPoolMode ? Boolean(busy) : busy === 'execute',
    activeJobs,
    trackElapsed: isPoolMode,
    pollImmediately: true,
    preserveLastHit: !isPoolMode,
    matchJob: (jobs: ActiveJob[]) => matchCleanupActiveJob(jobs, isPoolMode),
  });

  const runPoolCleanup = async (dryRun: boolean) => {
    if (!pool) return;
    if (
      !hasAnyPoolCleanupStage({
        revokeDrive,
        removeOrgMembers,
        deleteOrgGroup,
        deleteGcpSas,
        deleteLocalSas,
        deletePool,
      })
    ) {
      notify('error', '请至少勾选 1 个清理阶段');
      return;
    }

    const validationInput = {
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
    };
    const ok = validateFields(() => buildPoolCleanupFieldErrors(validationInput));
    if (!ok) {
      const toastMsg = getPoolCleanupValidationToast(validationInput);
      if (toastMsg) notify('error', toastMsg);
      return;
    }
    if (!dryRun && (!report || !report.dry_run || report.total_matched === 0)) {
      notify('error', '请先执行 Dry-Run 预览并核对匹配清单');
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
      clearScrollTimer();
      scrollTimerRef.current = window.setTimeout(() => {
        scrollTimerRef.current = null;
        if (typeof resultRef.current?.scrollIntoView === 'function') {
          resultRef.current.scrollIntoView({
            behavior: prefersReducedMotion() ? 'auto' : 'smooth',
            block: 'nearest',
          });
        }
      }, 60);
      if (dryRun) {
        notify(
          'info',
          `Dry-Run 预览完成：共匹配 ${res.total_matched} 项待清理（尚未改动任何数据）`
        );
      } else {
        await onCleaned();
        notify(
          res.errors.length === 0 ? 'success' : 'info',
          res.errors.length === 0
            ? `清理完成：共执行 ${res.total_executed} / ${res.total_matched} 项`
            : `清理结束：已执行 ${res.total_executed} 项，含 ${res.errors.length} 条告警或错误`
        );
        if (res.pool_deleted) {
          onPoolDeleted?.();
        }
      }
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '清理执行失败'));
    } finally {
      setBusy('');
    }
  };

  const directRequestBase = {
    selectedSas,
    revokeDrive,
    driveAdminId,
    selectedDriveIds,
    groupEmail,
    removeOrgMembers,
    orgGroupAdminId,
    deleteGcpSas,
    gcpAccountId,
    deleteLocalSas,
  };

  const handlePreview = async () => {
    if (isPoolMode) {
      await runPoolCleanup(true);
      return;
    }
    setBusy('preview');
    try {
      const rep = await accountsApi.cleanupSaProvision(
        buildDirectCleanupRequest({ ...directRequestBase, dryRun: true })
      );
      setReport(rep);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '清理预览失败'));
    } finally {
      setBusy('');
    }
  };

  const handleExecute = async () => {
    if (isPoolMode) {
      await runPoolCleanup(false);
      return;
    }
    if (
      !(await confirmDialog({
        title: '执行 SA 联动清理',
        message: `确认对所选 ${selectedSas.length} 个 SA 执行联动清理？\n仅清理所选 SA，不会移除整个群组或删除号池。`,
        confirmLabel: '确认清理',
      }))
    ) {
      return;
    }
    setBusy('execute');
    try {
      const rep = await accountsApi.cleanupSaProvision(
        buildDirectCleanupRequest({ ...directRequestBase, dryRun: false })
      );
      setReport(rep);
      notify(
        'success',
        `联动清理完成：收回共享盘 ${rep.drive_revoked}、移出群组 ${rep.org_group_members_removed}、删 GCP SA ${rep.gcp_sas_deleted}、删本地 SA ${rep.local_sas_deleted}`
      );
      await onCleaned();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '执行联动清理失败'));
    } finally {
      setBusy('');
    }
  };

  const handleConfirmPoolExecute = async () => {
    if (!report || !pool) return;
    if (
      !(await confirmDialog({
        title: '执行号池清理',
        message: buildPoolExecuteConfirmMessage(report, pool.name),
        confirmLabel: '确认清理',
      }))
    ) {
      return;
    }
    await handleExecute();
  };

  return {
    busy,
    report,
    setReport,
    resultRef,
    activeJob,
    elapsedSec,
    handlePreview,
    handleExecute,
    handleConfirmPoolExecute,
  };
}
