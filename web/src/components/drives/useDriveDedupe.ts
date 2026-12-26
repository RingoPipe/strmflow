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
import { DEFAULT_DEDUPE_OPTS } from './driveHelpers';
import { getErrorMessage } from '../../utils/error';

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

  useEffect(() => {
    dedupeRunSeqRef.current += 1;
    runningDedupeRef.current = false;
    setRunningDedupe(false);
  }, [dupDriveId]);

  const loadDuplicates = useCallback(async (did: string) => {
    if (!did) return;
    dupAbortRef.current?.abort();
    const ctrl = new AbortController();
    dupAbortRef.current = ctrl;
    setLoadingDup(true);
    setDupDriveId(did);
    onSwitchToDuplicatesTabRef.current();
    try {
      const summary = await drivesApi.inspectDuplicates(did, { signal: ctrl.signal });
      if (!isMountedRef.current || dupAbortRef.current !== ctrl) return;
      setDupSummary(summary);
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
      activeJobs.filter((j) => j.kind === 'drive_dedupe').map((j) => j.target_id)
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
      if (!dupDriveId || runningDedupeRef.current) return;
      runningDedupeRef.current = true;
      const runSeq = ++dedupeRunSeqRef.current;
      const targetDriveId = dupDriveId;
      const optsSnapshot = dedupeOpts;

      if (!dryRun) {
        const scopeDesc = optsSnapshot.path_prefix.trim()
          ? `目录「${optsSnapshot.path_prefix.trim()}」`
          : '整个网盘';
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
          setDedupeReport(rep);
          notify('info', `预览完成，预计剩余重名组：${rep.remaining_duplicate_groups}`);
        } else {
          const res = await drivesApi.startDriveDedupe(targetDriveId, {
            ...optsSnapshot,
            dry_run: false,
          });
          if (!isMountedRef.current || dedupeRunSeqRef.current !== runSeq) return;
          notify(res.started ? 'success' : 'info', res.message);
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
