import { useCallback, useEffect, useRef, useState } from 'react';
import type { AccountPool, GoogleAccount, SaCleanupReport } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import { useConfirm } from '../../ui/confirmContext';
import { useActiveJobPolling } from '../useActiveJobPolling';
import { buildPoolExecuteConfirmOptions, scrollElementIntoView } from './saCleanupExecutionHelpers';
import {
  executeDirectCleanup,
  executeDirectPreview,
  executePoolCleanup,
} from './saCleanupExecutionRunners';
import { matchCleanupActiveJob } from './saCleanupHelpers';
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
  const mountedRef = useRef(true);
  const actionInFlightRef = useRef(false);

  const clearScrollTimer = useCallback(() => {
    if (scrollTimerRef.current !== null) {
      window.clearTimeout(scrollTimerRef.current);
      scrollTimerRef.current = null;
    }
  }, []);

  const scheduleResultScroll = useCallback(() => {
    if (!mountedRef.current) return;
    clearScrollTimer();
    scrollTimerRef.current = window.setTimeout(() => {
      scrollTimerRef.current = null;
      if (mountedRef.current) {
        scrollElementIntoView(resultRef.current);
      }
    }, 60);
  }, [clearScrollTimer]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      clearScrollTimer();
    };
  }, [clearScrollTimer]);

  useEffect(() => {
    onBusyChange?.(Boolean(busy));
  }, [busy, onBusyChange]);

  useEffect(() => () => onBusyChange?.(false), [onBusyChange]);

  const setBusySafe = useCallback((mode: SaCleanupBusyMode) => {
    if (mountedRef.current) {
      setBusy(mode);
    }
  }, []);

  const setReportSafe = useCallback((nextReport: SaCleanupReport | null) => {
    if (mountedRef.current) {
      setReport(nextReport);
    }
  }, []);

  const { activeJob, elapsedSec } = useActiveJobPolling({
    enabled: isPoolMode ? Boolean(busy) : busy === 'execute',
    activeJobs,
    trackElapsed: isPoolMode,
    pollImmediately: true,
    preserveLastHit: !isPoolMode,
    matchJob: (jobs: ActiveJob[]) => matchCleanupActiveJob(jobs, isPoolMode),
  });

  const runPoolCleanup = (dryRun: boolean) =>
    executePoolCleanup({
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
      setBusy: setBusySafe,
      setReport: setReportSafe,
      scheduleResultScroll,
      onCleaned,
      onPoolDeleted: () => {
        if (mountedRef.current) {
          onPoolDeleted?.();
        }
      },
    });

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
    if (actionInFlightRef.current) return;
    actionInFlightRef.current = true;
    try {
      if (isPoolMode) {
        await runPoolCleanup(true);
        return;
      }
      await executeDirectPreview({
        requestBase: directRequestBase,
        setBusy: setBusySafe,
        setReport: setReportSafe,
      });
    } finally {
      actionInFlightRef.current = false;
    }
  };

  const handleExecute = async () => {
    if (actionInFlightRef.current) return;
    actionInFlightRef.current = true;
    try {
      if (isPoolMode) {
        await runPoolCleanup(false);
        return;
      }
      await executeDirectCleanup({
        requestBase: directRequestBase,
        confirmDialog,
        setBusy: setBusySafe,
        setReport: setReportSafe,
        onCleaned,
      });
    } finally {
      actionInFlightRef.current = false;
    }
  };

  const handleConfirmPoolExecute = async () => {
    if (!report || !pool || actionInFlightRef.current) return;
    actionInFlightRef.current = true;
    try {
      if (!(await confirmDialog(buildPoolExecuteConfirmOptions(report, pool.name)))) {
        return;
      }
      if (!mountedRef.current) return;
      await runPoolCleanup(false);
    } finally {
      actionInFlightRef.current = false;
    }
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
