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
  const onSwitchToDuplicatesTabRef = useRef(onSwitchToDuplicatesTab);
  const onClearPresetDupDriveIdRef = useRef(onClearPresetDupDriveId);

  useEffect(() => {
    onSwitchToDuplicatesTabRef.current = onSwitchToDuplicatesTab;
  }, [onSwitchToDuplicatesTab]);

  useEffect(() => {
    onClearPresetDupDriveIdRef.current = onClearPresetDupDriveId;
  }, [onClearPresetDupDriveId]);

  useEffect(() => {
    return () => {
      dupAbortRef.current?.abort();
    };
  }, []);

  const [showDedupeModal, setShowDedupeModal] = useState(false);
  const [dedupeOpts, setDedupeOpts] = useState<DriveDedupeOptions>(DEFAULT_DEDUPE_OPTS);
  const [runningDedupe, setRunningDedupe] = useState(false);
  const [dedupeReport, setDedupeReport] = useState<DriveDedupeReport | null>(null);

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
      if (dupAbortRef.current !== ctrl) return;
      setDupSummary(summary);
    } catch (e: unknown) {
      if (isAbortError(e)) return;
      notify('error', getErrorMessage(e));
    } finally {
      if (dupAbortRef.current === ctrl) {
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

  const runDedupeAction = async (dryRun: boolean) => {
    if (!dupDriveId) return;
    if (!dryRun) {
      const scopeDesc = dedupeOpts.path_prefix.trim()
        ? `目录「${dedupeOpts.path_prefix.trim()}」`
        : '整个网盘';
      if (
        !(await confirmDialog({
          title: '执行云端整合',
          message: `确认对${scopeDesc}执行云端整合？\n同名目录将合并，被清理项均移入 Google Drive 回收站（30 天内可恢复），任务在后台运行。`,
          confirmLabel: '开始整合',
        }))
      ) {
        return;
      }
    }
    setRunningDedupe(true);
    try {
      if (dryRun) {
        const rep = await drivesApi.runDriveDedupe(dupDriveId, {
          ...dedupeOpts,
          dry_run: true,
        });
        setDedupeReport(rep);
        notify('info', `预览完成，预计剩余重名组：${rep.remaining_duplicate_groups}`);
      } else {
        const res = await drivesApi.startDriveDedupe(dupDriveId, {
          ...dedupeOpts,
          dry_run: false,
        });
        notify(res.started ? 'success' : 'info', res.message);
        triggerJobPoll();
        setShowDedupeModal(false);
      }
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setRunningDedupe(false);
    }
  };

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
