import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { ActiveJob } from '../../types/common';
import type {
  DriveDedupeOptions,
  DriveDedupeReport,
  DriveDuplicatesSummary,
} from '../../types/drives';
import { isAbortError } from '../../api/client';
import { drivesApi } from '../../api/drives';
import { refreshDrivesDomain, triggerJobPoll } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { DEFAULT_DEDUPE_OPTS, toSafeNonNegativeInt } from './driveHelpers';
import { getErrorMessage } from '../../utils/error';

function normalizeDuplicatesSummary(
  raw: Partial<DriveDuplicatesSummary> | null | undefined
): DriveDuplicatesSummary {
  const groups = Array.isArray(raw?.groups) ? raw.groups : [];
  return {
    groups,
    total_duplicate_groups: toSafeNonNegativeInt(raw?.total_duplicate_groups, groups.length),
    duplicate_dir_groups: toSafeNonNegativeInt(raw?.duplicate_dir_groups),
    duplicate_file_identical_groups: toSafeNonNegativeInt(raw?.duplicate_file_identical_groups),
    duplicate_file_mismatch_groups: toSafeNonNegativeInt(raw?.duplicate_file_mismatch_groups),
    duplicate_file_zero_groups: toSafeNonNegativeInt(raw?.duplicate_file_zero_groups),
    standalone_zero_byte_files: toSafeNonNegativeInt(raw?.standalone_zero_byte_files),
    empty_dirs: toSafeNonNegativeInt(raw?.empty_dirs),
    account_read_only: Boolean(raw?.account_read_only),
  };
}

function normalizeDedupeReport(
  raw: Partial<DriveDedupeReport> | null | undefined,
  fallbackDriveId: string
): DriveDedupeReport {
  return {
    drive_id: typeof raw?.drive_id === 'string' ? raw.drive_id : fallbackDriveId,
    drive_name: typeof raw?.drive_name === 'string' ? raw.drive_name : '',
    dry_run: Boolean(raw?.dry_run),
    duration_ms: toSafeNonNegativeInt(raw?.duration_ms),
    dirs_merged: toSafeNonNegativeInt(raw?.dirs_merged),
    children_moved: toSafeNonNegativeInt(raw?.children_moved),
    duplicate_dirs_trashed: toSafeNonNegativeInt(raw?.duplicate_dirs_trashed),
    identical_files_trashed: toSafeNonNegativeInt(raw?.identical_files_trashed),
    mismatch_files_trashed: toSafeNonNegativeInt(raw?.mismatch_files_trashed),
    mismatch_files_renamed: toSafeNonNegativeInt(raw?.mismatch_files_renamed),
    mismatch_groups_skipped: toSafeNonNegativeInt(raw?.mismatch_groups_skipped),
    zero_byte_files_trashed: toSafeNonNegativeInt(raw?.zero_byte_files_trashed),
    empty_dirs_trashed: toSafeNonNegativeInt(raw?.empty_dirs_trashed),
    remaining_duplicate_groups: toSafeNonNegativeInt(raw?.remaining_duplicate_groups),
    actions: Array.isArray(raw?.actions) ? raw.actions : [],
    errors: Array.isArray(raw?.errors) ? raw.errors : [],
  };
}

export function useDriveDedupe({
  initialDriveId,
  activeJobs,
  presetDupDriveId,
  onClearPresetDupDriveId,
  onSwitchToDuplicatesTab,
}: {
  initialDriveId: string;
  activeJobs: ActiveJob[];
  presetDupDriveId?: string;
  onClearPresetDupDriveId?: () => void;
  onSwitchToDuplicatesTab: () => void;
}) {
  const confirmDialog = useConfirm();
  const [dupDriveId, setDupDriveId] = useState<string>(initialDriveId);
  const [dupSummary, setDupSummary] = useState<DriveDuplicatesSummary | null>(null);
  const [dupFilter, setDupFilter] = useState<
    'all' | 'dir_duplicate' | 'file_size_mismatch' | 'file_has_zero_byte' | 'file_identical'
  >('all');
  const [loadingDup, setLoadingDup] = useState(false);
  const dupAbortRef = useRef<AbortController | null>(null);
  const isMountedRef = useRef(true);
  const runningDedupeRef = useRef(false);
  const dedupeRunSeqRef = useRef(0);
  const onSwitchToDuplicatesTabRef = useRef(onSwitchToDuplicatesTab);
  const onClearPresetDupDriveIdRef = useRef(onClearPresetDupDriveId);

  useEffect(() => {
    onSwitchToDuplicatesTabRef.current = onSwitchToDuplicatesTab;
  }, [onSwitchToDuplicatesTab]);

  useEffect(() => {
    onClearPresetDupDriveIdRef.current = onClearPresetDupDriveId;
  }, [onClearPresetDupDriveId]);

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
      dupAbortRef.current?.abort();
      dedupeRunSeqRef.current += 1;
      runningDedupeRef.current = false;
    };
  }, []);

  const [showDedupeModal, setShowDedupeModal] = useState(false);
  const [dedupeOpts, setDedupeOpts] = useState<DriveDedupeOptions>(DEFAULT_DEDUPE_OPTS);
  const [runningDedupe, setRunningDedupe] = useState(false);
  const [dedupeReport, setDedupeReport] = useState<DriveDedupeReport | null>(null);

  const dupDriveIdRef = useRef(dupDriveId);
  useEffect(() => {
    dupDriveIdRef.current = dupDriveId;
    dedupeRunSeqRef.current += 1;
    runningDedupeRef.current = false;
    setRunningDedupe(false);
  }, [dupDriveId]);

  const loadDuplicates = useCallback(async (did: string) => {
    const normalizedId = typeof did === 'string' ? did.trim() : '';
    if (!normalizedId) return;
    dupAbortRef.current?.abort();
    const ctrl = new AbortController();
    dupAbortRef.current = ctrl;
    setLoadingDup(true);
    if (dupDriveIdRef.current !== normalizedId) {
      setDupSummary(null);
    }
    dupDriveIdRef.current = normalizedId;
    setDupDriveId(normalizedId);
    onSwitchToDuplicatesTabRef.current();
    try {
      const summary = await drivesApi.inspectDuplicates(normalizedId, { signal: ctrl.signal });
      if (!isMountedRef.current || dupAbortRef.current !== ctrl) return;
      setDupSummary(normalizeDuplicatesSummary(summary));
    } catch (e: unknown) {
      if (!isMountedRef.current || dupAbortRef.current !== ctrl || isAbortError(e)) return;
      notify('error', getErrorMessage(e));
    } finally {
      if (isMountedRef.current && dupAbortRef.current === ctrl) {
        setLoadingDup(false);
      }
    }
  }, []);

  useEffect(() => {
    if (presetDupDriveId) {
      void loadDuplicates(presetDupDriveId);
      onClearPresetDupDriveIdRef.current?.();
    }
  }, [presetDupDriveId, loadDuplicates]);

  const prevDedupeTargetsRef = useRef<Set<string>>(new Set());
  useEffect(() => {
    const curr = new Set(
      (Array.isArray(activeJobs) ? activeJobs : [])
        .filter((j) => Boolean(j) && j.kind === 'drive_dedupe')
        .map((j) => j.target_id)
    );
    const finished: string[] = [];
    for (const prevId of prevDedupeTargetsRef.current) {
      if (!curr.has(prevId)) finished.push(prevId);
    }
    prevDedupeTargetsRef.current = curr;
    if (finished.length > 0) {
      void refreshDrivesDomain();
      if (dupDriveId && finished.includes(dupDriveId)) {
        void loadDuplicates(dupDriveId);
      }
    }
  }, [activeJobs, dupDriveId, loadDuplicates]);

  const runDedupeAction = useCallback(
    async (dryRun: boolean) => {
      const targetDriveId = dupDriveId.trim();
      if (!targetDriveId || runningDedupeRef.current) return;
      runningDedupeRef.current = true;
      const runSeq = ++dedupeRunSeqRef.current;
      const safeConcurrency = toSafeNonNegativeInt(dedupeOpts.concurrency);
      const optsSnapshot: DriveDedupeOptions = {
        ...dedupeOpts,
        path_prefix: typeof dedupeOpts.path_prefix === 'string' ? dedupeOpts.path_prefix : '',
        concurrency: safeConcurrency,
      };

      if (!dryRun) {
        const trimmedScope = optsSnapshot.path_prefix.trim();
        const scopeDesc = trimmedScope ? `目录「${trimmedScope}」` : '整个网盘';
        const confirmed = await confirmDialog({
          title: '执行云端整合',
          message: `确认对${scopeDesc}执行云端整合？\n同名目录将合并，被清理项均移入 Google Drive 回收站（30 天内可恢复），任务在后台运行。`,
          confirmLabel: '开始整合',
        });
        if (!confirmed || !isMountedRef.current || dedupeRunSeqRef.current !== runSeq) {
          if (dedupeRunSeqRef.current === runSeq) {
            runningDedupeRef.current = false;
          }
          return;
        }
      }

      setRunningDedupe(true);
      try {
        if (dryRun) {
          const rep = await drivesApi.runDriveDedupe(targetDriveId, {
            ...optsSnapshot,
            dry_run: true,
          });
          if (!isMountedRef.current || dedupeRunSeqRef.current !== runSeq) return;
          const normalizedReport = normalizeDedupeReport(rep, targetDriveId);
          setDedupeReport(normalizedReport);
          notify(
            'info',
            `预览完成，预计剩余重名组：${normalizedReport.remaining_duplicate_groups}`
          );
        } else {
          const res = await drivesApi.startDriveDedupe(targetDriveId, {
            ...optsSnapshot,
            dry_run: false,
          });
          if (!isMountedRef.current || dedupeRunSeqRef.current !== runSeq) return;
          notify(res?.started ? 'success' : 'info', res?.message || '已提交后台整合任务');
          triggerJobPoll();
          setShowDedupeModal(false);
        }
      } catch (e: unknown) {
        if (!isMountedRef.current || dedupeRunSeqRef.current !== runSeq) return;
        notify('error', getErrorMessage(e));
      } finally {
        if (dedupeRunSeqRef.current === runSeq) {
          runningDedupeRef.current = false;
          if (isMountedRef.current) {
            setRunningDedupe(false);
          }
        }
      }
    },
    [confirmDialog, dedupeOpts, dupDriveId]
  );

  const duplicates = useMemo(() => dupSummary?.groups ?? [], [dupSummary]);
  const filteredDuplicates = useMemo(
    () =>
      dupFilter === 'all' ? duplicates : duplicates.filter((g) => g.conflict_kind === dupFilter),
    [duplicates, dupFilter]
  );

  return {
    dupDriveId,
    setDupDriveId,
    dupSummary,
    setDupSummary,
    dupFilter,
    setDupFilter,
    loadingDup,
    showDedupeModal,
    setShowDedupeModal,
    dedupeOpts,
    setDedupeOpts,
    runningDedupe,
    dedupeReport,
    setDedupeReport,
    loadDuplicates,
    runDedupeAction,
    duplicates,
    filteredDuplicates,
  };
}
