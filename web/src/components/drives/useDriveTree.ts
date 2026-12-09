import { useEffect, useMemo, useRef, useState } from 'react';
import type {
  AccountDriveRole,
  AccountPool,
  ActiveJob,
  CloudNode,
  DriveDedupeOptions,
  DriveDedupeReport,
  DriveDuplicatesSummary,
  DriveRecord,
  GoogleAccount,
  TaskFolderMapping,
} from '../../types';
import { api, isAbortError } from '../../api';
import type { AppDomainKey } from '../../hooks/useAppDomains';
import { useJobPollTrigger } from '../../hooks/useJobPollTrigger';
import { useConfirm } from '../UiPrimitives';
import { useCloudTreeBrowser } from '../shared/useCloudTreeBrowser';
import { DEFAULT_DEDUPE_OPTS } from './driveHelpers';
import { getErrorMessage } from '../../utils/error';

export interface UseDriveTreeParams {
  drives: DriveRecord[];
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountDriveRoles: AccountDriveRole[];
  activeJobs: ActiveJob[];
  jobsFetchedAt: number;
  presetDupDriveId?: string;
  onClearPresetDupDriveId?: () => void;
  onRefreshAll: (extraDomains?: AppDomainKey[]) => Promise<void>;
  onTriggerJobPoll: () => void;
  onCreateTaskFromFolders: (driveId: string, selectedFolders: TaskFolderMapping[]) => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function useDriveTree({
  drives,
  accounts,
  pools,
  accountDriveRoles,
  activeJobs,
  jobsFetchedAt,
  presetDupDriveId,
  onClearPresetDupDriveId,
  onRefreshAll,
  onTriggerJobPoll,
  onCreateTaskFromFolders,
  notify,
}: UseDriveTreeParams) {
  const confirmDialog = useConfirm();
  const [subTab, setSubTab] = useState<'list' | 'tree' | 'duplicates'>('list');
  const [pendingJobs, setPendingJobs] = useState<Record<string, { label: string; startedAt: number }>>({});

  const [showAddModal, setShowAddModal] = useState(false);
  const [showImportModal, setShowImportModal] = useState(false);
  const [editDrive, setEditDrive] = useState<{
    original: DriveRecord;
    account_id: string;
    watch_account_id: string;
    pool_id: string;
    pull_concurrency_mode: 'auto' | 'manual';
    pull_concurrency: number;
    pull_stream_cap: number;
    drive_name: string;
    remark: string;
  } | null>(null);
  const [savingEdit, setSavingEdit] = useState(false);

  const [newDrive, setNewDrive] = useState({
    drive_id: '',
    account_id: accounts[0]?.id || '',
    watch_account_id: '',
    drive_name: '',
    remark: '',
    is_team_drive: true,
  });
  const [importForm, setImportForm] = useState({
    sqlite_path: '',
    account_id: accounts[0]?.id || '',
  });

  const { triggerNow: triggerJobPoll, schedulePoll: scheduleJobPoll } =
    useJobPollTrigger(onTriggerJobPoll);

  const {
    rootId: browserDriveId,
    setRootId: setBrowserDriveId,
    currentPath,
    breadcrumbs,
    items: treeItems,
    loading: loadingTree,
    browse: browseCloudTree,
  } = useCloudTreeBrowser<CloudNode>({
    initialRootId: drives[0]?.drive_id || '',
    onError: (err) => notify('error', err.message),
  });
  const [selectedMap, setSelectedMap] = useState<Record<string, TaskFolderMapping>>({});

  const [dupDriveId, setDupDriveId] = useState<string>(drives[0]?.drive_id || '');
  const [dupSummary, setDupSummary] = useState<DriveDuplicatesSummary | null>(null);
  const [dupFilter, setDupFilter] = useState<
    'all' | 'dir_duplicate' | 'file_size_mismatch' | 'file_has_zero_byte' | 'file_identical'
  >('all');
  const [loadingDup, setLoadingDup] = useState(false);
  const dupAbortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    return () => {
      dupAbortRef.current?.abort();
    };
  }, []);

  const [showDedupeModal, setShowDedupeModal] = useState(false);
  const [dedupeOpts, setDedupeOpts] = useState<DriveDedupeOptions>(DEFAULT_DEDUPE_OPTS);
  const [runningDedupe, setRunningDedupe] = useState(false);
  const [dedupeReport, setDedupeReport] = useState<DriveDedupeReport | null>(null);

  const openEditDriveModal = (d: DriveRecord) => {
    setEditDrive({
      original: d,
      account_id: d.account_id,
      watch_account_id: d.watch_account_id || '',
      pool_id: d.pool_id || '',
      pull_concurrency_mode: d.pull_concurrency_mode === 'manual' ? 'manual' : 'auto',
      pull_concurrency: d.pull_concurrency || 0,
      pull_stream_cap: d.pull_stream_cap || 0,
      drive_name: d.drive_name,
      remark: d.remark,
    });
  };

  const browseDrive = async (drive: DriveRecord, folderId = '', folderLabel = '') => {
    setSubTab('tree');
    await browseCloudTree(drive.drive_id, drive.drive_name, folderId, folderLabel);
  };

  const toggleSelectFolder = (item: CloudNode) => {
    const fullPath = currentPath === '/' ? `/${item.name}` : `${currentPath}/${item.name}`;
    setSelectedMap((prev) => {
      const next = { ...prev };
      if (next[item.id]) {
        delete next[item.id];
      } else {
        next[item.id] = {
          cloud_path: fullPath,
          cloud_folder_id: item.id,
          strm_sub_dir: item.name,
          local_mount_path: '',
        };
      }
      return next;
    });
  };

  const loadDuplicates = async (did: string) => {
    if (!did) return;
    dupAbortRef.current?.abort();
    const ctrl = new AbortController();
    dupAbortRef.current = ctrl;
    setLoadingDup(true);
    setDupDriveId(did);
    setSubTab('duplicates');
    try {
      const summary = await api.inspectDuplicates(did, { signal: ctrl.signal });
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
  };

  const controlDriveJob = async (job: ActiveJob, action: 'pause' | 'resume' | 'cancel') => {
    if (action === 'cancel') {
      if (
        !(await confirmDialog({
          title: '停止网盘任务',
          message: `确认停止「${job.target_name}」的${job.action_label}吗？\n\n停止后原有目录树与游标保持不变。`,
          confirmLabel: '确认停止',
        }))
      ) {
        return;
      }
    }
    try {
      if (action === 'pause') {
        await api.pauseJob(job.id);
        notify('info', `已暂停「${job.target_name}」`);
      } else if (action === 'resume') {
        await api.resumeJob(job.id);
        notify('info', `已继续「${job.target_name}」`);
      } else {
        await api.cancelJob(job.id);
        notify('info', `正在安全停止「${job.target_name}」...`);
      }
      triggerJobPoll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    }
  };

  useEffect(() => {
    if (presetDupDriveId) {
      void loadDuplicates(presetDupDriveId);
      onClearPresetDupDriveId?.();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [presetDupDriveId]);

  const driveActiveJobs = activeJobs.filter(
    (j) => j.kind === 'tree_pull' || j.kind === 'drive_inc' || j.kind === 'drive_dedupe'
  );
  const jobPriority = (kind: string) =>
    kind === 'tree_pull' ? 3 : kind === 'drive_dedupe' ? 2 : 1;
  const driveJobById = new Map<string, ActiveJob>();
  for (const j of driveActiveJobs) {
    const existing = driveJobById.get(j.target_id);
    if (!existing || jobPriority(j.kind) >= jobPriority(existing.kind)) {
      driveJobById.set(j.target_id, j);
    }
  }

  useEffect(() => {
    setPendingJobs((prev) => {
      const keys = Object.keys(prev);
      if (keys.length === 0) return prev;
      let changed = false;
      const next = { ...prev };
      for (const did of keys) {
        if (driveJobById.has(did) || Date.now() - prev[did].startedAt > 15000) {
          delete next[did];
          changed = true;
        }
      }
      return changed ? next : prev;
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeJobs]);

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
      void onRefreshAll();
      if (dupDriveId && finished.includes(dupDriveId)) {
        void loadDuplicates(dupDriveId);
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeJobs, dupDriveId]);

  const runDedupeAction = async (dryRun: boolean) => {
    if (!dupDriveId) return;
    if (!dryRun) {
      const scopeDesc = dedupeOpts.path_prefix.trim()
        ? `目录「${dedupeOpts.path_prefix.trim()}」`
        : '整个网盘';
      if (
        !(await confirmDialog({
          title: '执行云端整合',
          message: `确认对${scopeDesc}执行真实云端整合吗？\n\n• 同名目录将合并子节点后把空壳移入回收站\n• 被去重/清理的文件均进入 Google Drive 回收站（30 天内可恢复，不会物理删除）\n• 清理空目录前会实时校验云端无残留文件\n• 任务将在后台异步运行，可随时关闭弹窗并在顶部进度条查看或停止`,
          confirmLabel: '开始整合',
        }))
      ) {
        return;
      }
    }
    setRunningDedupe(true);
    try {
      if (dryRun) {
        const rep = await api.runDriveDedupe(dupDriveId, {
          ...dedupeOpts,
          dry_run: true,
        });
        setDedupeReport(rep);
        notify('info', `预览完成，预计剩余重名组：${rep.remaining_duplicate_groups}`);
      } else {
        const res = await api.startDriveDedupe(dupDriveId, {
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

  const selectedList = Object.values(selectedMap);
  const duplicates = dupSummary?.groups ?? [];
  const filteredDuplicates = useMemo(
    () =>
      dupFilter === 'all'
        ? duplicates
        : duplicates.filter((g) => g.conflict_kind === dupFilter),
    [duplicates, dupFilter]
  );

  return {
    drives,
    accounts,
    pools,
    accountDriveRoles,
    activeJobs,
    jobsFetchedAt,
    onRefreshAll,
    triggerJobPoll,
    scheduleJobPoll,
    onCreateTaskFromFolders,
    notify,
    subTab,
    setSubTab,
    pendingJobs,
    setPendingJobs,
    showAddModal,
    setShowAddModal,
    showImportModal,
    setShowImportModal,
    editDrive,
    setEditDrive,
    savingEdit,
    setSavingEdit,
    newDrive,
    setNewDrive,
    importForm,
    setImportForm,
    browserDriveId,
    setBrowserDriveId,
    currentPath,
    breadcrumbs,
    treeItems,
    loadingTree,
    selectedMap,
    setSelectedMap,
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
    openEditDriveModal,
    browseDrive,
    toggleSelectFolder,
    loadDuplicates,
    controlDriveJob,
    driveActiveJobs,
    driveJobById,
    runDedupeAction,
    selectedList,
    duplicates,
    filteredDuplicates,
  };
}

export type DriveTreeController = ReturnType<typeof useDriveTree>;
