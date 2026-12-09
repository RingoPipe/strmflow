import { memo, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  ChevronRight,
  ExternalLink,
  Eye,
  File,
  Folder,
  FolderPlus,
  Layers,
  Loader2,
  Pause,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  Square,
  Trash2,
  Upload,
} from 'lucide-react';
import type {
  AccountDriveRole,
  AccountPool,
  ActiveJob,
  CloudNode,
  DriveDedupeOptions,
  DriveDedupeReport,
  DriveDuplicatesSummary,
  DriveRecord,
  DuplicateSiblingGroup,
  GoogleAccount,
  SizeMismatchPolicy,
  TaskFolderMapping,
} from '../types';
import { api } from '../api';
import { formatNodeScale } from './AccountPoolTab';
import {
  autoCloudWriteStreams,
  formatPerAccountLoad,
  hardCloudWriteStreamCap,
  hardTreeStreamCap,
  recommendedCloudWriteStreamCap,
  recommendedTreeStreamCap,
  resolveCarrierSummary,
} from '../utils/streamCalibration';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Modal,
  Panel,
  StatusDot,
  Switch,
  Toolbar,
  UnderlineTabs,
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  selectInlineCls,
  stickyActionTdCls,
  stickyActionThCls,
  tableTdCls,
  tableThCls,
} from './UiPrimitives';

function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let val = bytes;
  let i = 0;
  while (val >= 1024 && i < units.length - 1) {
    val /= 1024;
    i++;
  }
  return `${val.toFixed(i >= 2 ? 2 : 0)} ${units[i]}`;
}

function formatEpoch(ts: number): string {
  if (!ts || ts <= 0) return '-';
  const d = new Date(ts * 1000);
  if (Number.isNaN(d.getTime())) return '-';
  return d.toISOString().slice(0, 10);
}

const DEFAULT_DEDUPE_OPTS: DriveDedupeOptions = {
  dry_run: true,
  path_prefix: '',
  merge_duplicate_dirs: true,
  dedupe_identical_files: true,
  size_mismatch_policy: 'smart_by_type',
  clean_zero_byte_files: true,
  clean_empty_dirs: true,
  write_pool_id: '',
  concurrency: 0,
};

function formatElapsed(sec: number): string {
  const s = Math.max(0, Math.floor(sec));
  const mins = Math.floor(s / 60);
  const rem = s % 60;
  return `${String(mins).padStart(2, '0')}:${String(rem).padStart(2, '0')}`;
}

function jobElapsedSec(job: ActiveJob, nowTick: number, jobsFetchedAt: number): number {
  const delta =
    job.state === 'paused' ? 0 : Math.max(0, Math.floor((nowTick - jobsFetchedAt) / 1000));
  if (typeof job.elapsed_seconds === 'number') {
    return job.elapsed_seconds + delta;
  }
  return Math.max(0, Math.floor((nowTick - new Date(job.started_at).getTime()) / 1000));
}

function DriveJobClock({
  job,
  fetchedAt,
  showSpeed = false,
  className = '',
}: {
  job: ActiveJob;
  fetchedAt: number;
  showSpeed?: boolean;
  className?: string;
}) {
  const [tick, setTick] = useState(() => Date.now());
  const isPaused = job.state === 'paused';
  useEffect(() => {
    if (isPaused) return;
    const t = setInterval(() => setTick(Date.now()), 1000);
    return () => clearInterval(t);
  }, [isPaused]);

  const elapsedSec = jobElapsedSec(job, tick, fetchedAt);
  const speed =
    showSpeed && !isPaused && job.processed > 0 && elapsedSec >= 2
      ? Math.round(job.processed / elapsedSec)
      : 0;
  return (
    <>
      {speed > 0 && (
        <span>
          {speed.toLocaleString()} {job.kind === 'drive_dedupe' ? '项/秒' : '节点/秒'}
        </span>
      )}
      <span className={className}>{formatElapsed(elapsedSec)}</span>
    </>
  );
}

const DuplicatesTable = memo(function DuplicatesTable({
  groups,
  totalLoaded,
  loading,
}: {
  groups: DuplicateSiblingGroup[];
  totalLoaded: number;
  loading: boolean;
}) {
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);

  useEffect(() => {
    setPage(1);
  }, [groups, pageSize]);

  const totalPages = Math.max(1, Math.ceil(groups.length / pageSize));
  const safePage = Math.min(page, totalPages);
  const startIdx = (safePage - 1) * pageSize;
  const pageItems = useMemo(
    () => groups.slice(startIdx, startIdx + pageSize),
    [groups, startIdx, pageSize]
  );

  return (
    <Panel noPad>
      <div className="h-[calc(100vh-335px)] min-h-[340px] overflow-y-auto">
        <table className="w-full border-collapse">
          <thead>
            <tr>
              <th className={tableThCls}>父目录路径</th>
              <th className={tableThCls}>重名文件/目录名</th>
              <th className={`${tableThCls} whitespace-nowrap`}>诊断状态</th>
              <th className={`${tableThCls} w-16`}>份数</th>
              <th className={tableThCls}>各副本详情（大小 / 子项 / 直达链接）</th>
            </tr>
          </thead>
          <tbody>
            {loading ? (
              <tr>
                <td colSpan={5} className="py-12 text-center text-xs text-slate-400">
                  检测中...
                </td>
              </tr>
            ) : pageItems.length === 0 ? (
              <tr>
                <td colSpan={5} className="py-12 text-center text-xs text-slate-400">
                  {totalLoaded === 0
                    ? '未发现同目录重名项（如仍有 0B 空文件或空目录，也可点右上角一键整合清理）'
                    : '当前筛选条件下无匹配项'}
                </td>
              </tr>
            ) : (
              pageItems.map((g, i) => {
                const badge =
                  g.conflict_kind === 'dir_duplicate'
                    ? {
                        label: '同名目录',
                        cls: 'bg-blue-50 text-blue-700 dark:bg-blue-950/60 dark:text-blue-300',
                      }
                    : g.conflict_kind === 'file_size_mismatch'
                    ? {
                        label: '大小不同',
                        cls: 'bg-rose-50 text-rose-700 dark:bg-rose-950/60 dark:text-rose-300',
                      }
                    : g.conflict_kind === 'file_has_zero_byte'
                    ? {
                        label: '含0B空文件',
                        cls: 'bg-amber-50 text-amber-700 dark:bg-amber-950/60 dark:text-amber-300',
                      }
                    : {
                        label: '内容一致',
                        cls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300',
                      };
                const nodes =
                  g.nodes && g.nodes.length > 0
                    ? g.nodes
                    : g.node_ids.map((id) => ({
                        id,
                        size: 0,
                        md5_checksum: '',
                        modified_time: 0,
                        mime_type: '',
                        child_count: 0,
                      }));
                return (
                  <tr
                    key={`${g.parent_id}-${g.name}-${startIdx + i}`}
                    className="hover:bg-slate-50 dark:hover:bg-zinc-800/60"
                  >
                    <td className={`${tableTdCls} font-mono text-xs`}>{g.parent_path}</td>
                    <td className={`${tableTdCls} font-medium text-xs`}>{g.name}</td>
                    <td className={`${tableTdCls} whitespace-nowrap`}>
                      <span
                        className={`inline-flex items-center rounded px-1.5 py-0.5 text-[11px] font-medium ${badge.cls}`}
                      >
                        {badge.label}
                      </span>
                    </td>
                    <td className={`${tableTdCls} font-mono text-xs text-amber-600 font-semibold`}>
                      {g.count}
                    </td>
                    <td className={`${tableTdCls} text-xs`}>
                      <div className="flex flex-wrap gap-1.5">
                        {nodes.map((nd) => {
                          const href = g.is_dir
                            ? `https://drive.google.com/drive/folders/${nd.id}`
                            : `https://drive.google.com/file/d/${nd.id}/view`;
                          return (
                            <a
                              key={nd.id}
                              href={href}
                              target="_blank"
                              rel="noreferrer"
                              title={`在 Google Drive 打开 (${nd.id})`}
                              className="inline-flex items-center gap-1 rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800/80 px-1.5 py-0.5 text-[11px] text-slate-700 dark:text-zinc-200 hover:border-blue-400 hover:text-blue-600"
                            >
                              <span className="font-semibold">
                                {g.is_dir
                                  ? `${nd.child_count} 子项`
                                  : formatBytes(nd.size)}
                              </span>
                              <span className="text-slate-400">
                                {formatEpoch(nd.modified_time)}
                              </span>
                              <span className="font-mono text-slate-400">
                                {nd.id.slice(0, 8)}…
                              </span>
                              <ExternalLink className="h-2.5 w-2.5 text-slate-400" />
                            </a>
                          );
                        })}
                      </div>
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>
      {groups.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-slate-200 dark:border-zinc-800 px-4 py-2 text-xs text-slate-500 dark:text-zinc-400">
          <div className="flex items-center gap-2">
            <span>
              显示第 <strong className="font-mono text-slate-700 dark:text-zinc-200">{startIdx + 1}–{Math.min(startIdx + pageSize, groups.length)}</strong> 组，共{' '}
              <strong className="font-mono text-slate-700 dark:text-zinc-200">{groups.length}</strong> 组
            </span>
            <select
              value={pageSize}
              onChange={(e) => setPageSize(Number(e.target.value) || 50)}
              className="rounded border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-1.5 py-0.5 text-xs text-slate-700 dark:text-zinc-200"
            >
              <option value={50}>50 组/页</option>
              <option value={100}>100 组/页</option>
              <option value={200}>200 组/页</option>
            </select>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              disabled={safePage <= 1}
              onClick={() => setPage((p) => Math.max(1, p - 1))}
              className="rounded border border-slate-200 dark:border-zinc-700 px-2 py-0.5 text-xs hover:bg-slate-100 dark:hover:bg-zinc-800 disabled:opacity-40"
            >
              上一页
            </button>
            <span className="font-mono px-1.5">
              {safePage} / {totalPages}
            </span>
            <button
              type="button"
              disabled={safePage >= totalPages}
              onClick={() => setPage((p) => Math.min(totalPages, p + 1))}
              className="rounded border border-slate-200 dark:border-zinc-700 px-2 py-0.5 text-xs hover:bg-slate-100 dark:hover:bg-zinc-800 disabled:opacity-40"
            >
              下一页
            </button>
          </div>
        </div>
      )}
    </Panel>
  );
});

export function DrivesPanel({
  drives,
  accounts,
  pools,
  accountDriveRoles = [],
  activeJobs,
  jobsFetchedAt,
  presetDupDriveId,
  onClearPresetDupDriveId,
  onRefreshAll,
  onTriggerJobPoll,
  onCreateTaskFromFolders,
  notify,
}: {
  drives: DriveRecord[];
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountDriveRoles?: AccountDriveRole[];
  activeJobs: ActiveJob[];
  jobsFetchedAt: number;
  presetDupDriveId?: string;
  onClearPresetDupDriveId?: () => void;
  onRefreshAll: () => Promise<void>;
  onTriggerJobPoll: () => void;
  onCreateTaskFromFolders: (driveId: string, selectedFolders: TaskFolderMapping[]) => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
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

  const [browserDriveId, setBrowserDriveId] = useState<string>(drives[0]?.drive_id || '');
  const [currentPath, setCurrentPath] = useState('/');
  const [breadcrumbs, setBreadcrumbs] = useState<{ id: string; name: string }[]>([]);
  const [treeItems, setTreeItems] = useState<CloudNode[]>([]);
  const [loadingTree, setLoadingTree] = useState(false);
  const [selectedMap, setSelectedMap] = useState<Record<string, TaskFolderMapping>>({});

  const [dupDriveId, setDupDriveId] = useState<string>(drives[0]?.drive_id || '');
  const [dupSummary, setDupSummary] = useState<DriveDuplicatesSummary | null>(null);
  const [dupFilter, setDupFilter] = useState<
    'all' | 'dir_duplicate' | 'file_size_mismatch' | 'file_has_zero_byte' | 'file_identical'
  >('all');
  const [loadingDup, setLoadingDup] = useState(false);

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
    setLoadingTree(true);
    setBrowserDriveId(drive.drive_id);
    setSubTab('tree');
    try {
      const targetPid = folderId || drive.drive_id;
      const res = await api.browseTree(drive.drive_id, targetPid);
      setCurrentPath(res.current_path);
      setTreeItems(res.items);

      if (!folderId || folderId === drive.drive_id) {
        setBreadcrumbs([{ id: drive.drive_id, name: drive.drive_name }]);
      } else if (folderLabel) {
        setBreadcrumbs((prev) => {
          const idx = prev.findIndex((b) => b.id === folderId);
          if (idx >= 0) return prev.slice(0, idx + 1);
          return [...prev, { id: folderId, name: folderLabel }];
        });
      }
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setLoadingTree(false);
    }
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
    setLoadingDup(true);
    setDupDriveId(did);
    setSubTab('duplicates');
    try {
      const summary = await api.inspectDuplicates(did);
      setDupSummary(summary);
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setLoadingDup(false);
    }
  };

  const controlDriveJob = async (job: ActiveJob, action: 'pause' | 'resume' | 'cancel') => {
    if (action === 'cancel') {
      if (
        !confirm(
          `确认停止「${job.target_name}」的${job.action_label}吗？\n\n停止后原有目录树与游标保持不变。`
        )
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
      onTriggerJobPoll();
    } catch (e: any) {
      notify('error', e.message);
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
        !confirm(
          `确认对${scopeDesc}执行真实云端整合吗？\n\n• 同名目录将合并子节点后把空壳移入回收站\n• 被去重/清理的文件均进入 Google Drive 回收站（30 天内可恢复，不会物理删除）\n• 清理空目录前会实时校验云端无残留文件\n• 任务将在后台异步运行，可随时关闭弹窗并在顶部进度条查看或停止`
        )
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
        onTriggerJobPoll();
        setShowDedupeModal(false);
      }
    } catch (e: any) {
      notify('error', e.message);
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

  return (
    <div className="space-y-4">
      <UnderlineTabs
        tabs={[
          { key: 'list', label: '网盘列表', count: drives.length },
          { key: 'tree', label: '目录树浏览与选目录' },
          { key: 'duplicates', label: '重名检测与整合', count: dupSummary?.total_duplicate_groups },
        ]}
        active={subTab}
        onChange={(k) => {
          setSubTab(k);
          if (k === 'tree' && treeItems.length === 0 && drives[0]) {
            browseDrive(drives[0]);
          }
          if (k === 'duplicates' && !dupSummary && drives[0]) {
            loadDuplicates(drives[0].drive_id);
          }
        }}
        right={
          subTab === 'list' ? (
            <>
              <button
                type="button"
                onClick={() => {
                  setImportForm((f) => ({
                    ...f,
                    account_id: f.account_id || accounts[0]?.id || '',
                  }));
                  setShowImportModal(true);
                }}
                className={btnSecondaryCls}
              >
                <Upload className="h-3.5 w-3.5" /> 导入快照
              </button>
              <button
                type="button"
                onClick={() => {
                  setNewDrive((d) => ({
                    ...d,
                    account_id: d.account_id || accounts[0]?.id || '',
                  }));
                  setShowAddModal(true);
                }}
                className={btnPrimaryCls}
              >
                <Plus className="h-3.5 w-3.5" /> 添加网盘
              </button>
            </>
          ) : undefined
        }
      />

      {subTab === 'list' && (
        <div className="space-y-3">
          {(driveActiveJobs.length > 0 || Object.keys(pendingJobs).length > 0) && (
            <div className="rounded-lg border border-blue-200 dark:border-blue-900/70 bg-blue-50/70 dark:bg-blue-950/30 p-3.5 space-y-2.5">
              <div className="flex items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-2 font-semibold text-blue-900 dark:text-blue-200">
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-600 dark:text-blue-400" />
                  <span>
                    网盘同步进行中（
                    {
                      new Set([
                        ...driveActiveJobs.map((j) => j.target_id),
                        ...Object.keys(pendingJobs),
                      ]).size
                    }{' '}
                    个活跃任务）
                  </span>
                </div>
                <span className="text-[11px] text-blue-700/80 dark:text-blue-300/80">
                  每页实时刷新 · 完成后自动更新节点数与游标
                </span>
              </div>

              <div className="grid grid-cols-1 lg:grid-cols-2 gap-2.5">
                {driveActiveJobs.map((job) => {
                  const isPaused = job.state === 'paused';
                  const isCancelling = job.state === 'cancelling';
                  const hasTotal = typeof job.total === 'number' && job.total > 0;
                  const pct = hasTotal
                    ? job.phase.includes('写入 SQLite')
                      ? 99
                      : Math.min(98, Math.round((job.processed / (job.total as number)) * 100))
                    : null;

                  return (
                    <div
                      key={job.id}
                      className={`rounded-md border bg-white dark:bg-zinc-900/90 p-2.5 space-y-1.5 ${
                        isPaused
                          ? 'border-amber-300/90 dark:border-amber-700/80'
                          : 'border-blue-200/80 dark:border-blue-800/70'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2 text-xs">
                        <div className="flex items-center gap-1.5 min-w-0">
                          <span className="font-semibold text-slate-900 dark:text-zinc-100 truncate">
                            {job.target_name}
                          </span>
                          <span
                            className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium ${
                              isPaused
                                ? 'bg-amber-100 dark:bg-amber-900/70 text-amber-800 dark:text-amber-200'
                                : 'bg-blue-100 dark:bg-blue-900/70 text-blue-700 dark:text-blue-200'
                            }`}
                          >
                            {isPaused ? '已暂停' : isCancelling ? '停止中' : job.action_label}
                          </span>
                        </div>
                        <div className="flex items-center gap-2 shrink-0">
                          <div className="flex items-center gap-1.5 font-mono text-[11px] text-slate-500 dark:text-zinc-400">
                            <DriveJobClock job={job} fetchedAt={jobsFetchedAt} showSpeed />
                            {pct !== null && (
                              <span
                                className={`font-semibold ${
                                  isPaused
                                    ? 'text-amber-600 dark:text-amber-400'
                                    : 'text-blue-600 dark:text-blue-400'
                                }`}
                              >
                                ~{pct}%
                              </span>
                            )}
                          </div>
                          {!isCancelling && job.can_pause && (
                            <button
                              type="button"
                              onClick={() =>
                                void controlDriveJob(job, isPaused ? 'resume' : 'pause')
                              }
                              className="inline-flex items-center gap-1 rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] font-medium text-slate-700 dark:text-zinc-200 hover:border-blue-400 hover:text-blue-600 transition-colors"
                            >
                              {isPaused ? (
                                <>
                                  <Play className="h-2.5 w-2.5" /> 继续
                                </>
                              ) : (
                                <>
                                  <Pause className="h-2.5 w-2.5" /> 暂停
                                </>
                              )}
                            </button>
                          )}
                          {!isCancelling && job.can_cancel && (
                            <button
                              type="button"
                              onClick={() => void controlDriveJob(job, 'cancel')}
                              className="inline-flex items-center gap-1 rounded border border-red-200 dark:border-red-800/80 bg-red-50/60 dark:bg-red-950/40 px-1.5 py-0.5 text-[11px] font-medium text-red-600 dark:text-red-300 hover:bg-red-100 dark:hover:bg-red-900/60 transition-colors"
                            >
                              <Square className="h-2.5 w-2.5" /> 停止
                            </button>
                          )}
                        </div>
                      </div>
                      <div className="flex items-center justify-between gap-2 text-[11px] text-slate-600 dark:text-zinc-300">
                        <span className="truncate">
                          {isPaused ? `已暂停 · ${job.phase}` : job.phase}
                        </span>
                        {hasTotal && (
                          <span className="shrink-0 font-mono text-[10px] text-slate-400">
                            {job.processed.toLocaleString()} / 预估 {(job.total as number).toLocaleString()}
                          </span>
                        )}
                      </div>
                      <div
                        className={`h-1.5 w-full overflow-hidden rounded-full ${
                          isPaused
                            ? 'bg-amber-100 dark:bg-zinc-800'
                            : 'bg-blue-100 dark:bg-zinc-800'
                        }`}
                      >
                        {pct !== null ? (
                          <div
                            className={`h-full rounded-full transition-all duration-500 ${
                              isPaused
                                ? 'bg-amber-500 dark:bg-amber-400'
                                : 'bg-blue-600 dark:bg-blue-500'
                            }`}
                            style={{ width: `${Math.max(4, pct)}%` }}
                          />
                        ) : (
                          <div
                            className={`h-full w-2/5 rounded-full ${
                              isPaused
                                ? 'bg-amber-500/90'
                                : 'bg-blue-500/90 animate-pulse'
                            }`}
                          />
                        )}
                      </div>
                    </div>
                  );
                })}
                {Object.entries(pendingJobs)
                  .filter(([did]) => !driveJobById.has(did))
                  .map(([did, info]) => {
                    const drv = drives.find((x) => x.drive_id === did);
                    return (
                      <div
                        key={`pending-${did}`}
                        className="rounded-md border border-blue-200/80 dark:border-blue-800/70 bg-white dark:bg-zinc-900/90 p-2.5 space-y-1.5"
                      >
                        <div className="flex items-center justify-between gap-2 text-xs">
                          <div className="flex items-center gap-1.5">
                            <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-600" />
                            <span className="font-semibold text-slate-900 dark:text-zinc-100">
                              {drv?.drive_name || did}
                            </span>
                            <span className="rounded bg-blue-100 dark:bg-blue-900/70 px-1.5 py-0.5 text-[10px] font-medium text-blue-700 dark:text-blue-200">
                              {info.label}
                            </span>
                          </div>
                          <span className="font-mono text-[11px] text-slate-400">启动中...</span>
                        </div>
                        <div className="h-1.5 w-full overflow-hidden rounded-full bg-blue-100 dark:bg-zinc-800">
                          <div className="h-full w-1/4 rounded-full bg-blue-500/80 animate-pulse" />
                        </div>
                      </div>
                    );
                  })}
              </div>
            </div>
          )}

          <Panel noPad>
            <div className="overflow-x-auto">
              <table className="w-full border-collapse">
                <thead>
                  <tr>
                    <th className={tableThCls}>网盘名称 / Drive ID</th>
                    <th className={tableThCls}>所属账号</th>
                    <th className={tableThCls}>索引节点数 / 同步进度</th>
                    <th className={tableThCls}>游标 / Push 状态</th>
                    <th className={tableThCls}>备注</th>
                    <th className={stickyActionThCls}>操作</th>
                  </tr>
                </thead>
                <tbody>
                  {drives.length === 0 ? (
                    <tr>
                      <td colSpan={6} className="py-12 text-center text-xs text-slate-400">
                        暂未添加网盘
                      </td>
                    </tr>
                  ) : (
                    drives.map((d) => {
                      const acc = accounts.find((a) => a.id === d.account_id);
                      const hasWatch = Boolean(d.watch_channel_id);
                      const activeJob = driveJobById.get(d.drive_id);
                      const pendingJob = pendingJobs[d.drive_id];
                      const isDriveBusy = Boolean(activeJob || pendingJob);
                      const rowHasTotal =
                        activeJob && typeof activeJob.total === 'number' && activeJob.total > 0;
                      const rowPct =
                        activeJob && rowHasTotal
                          ? activeJob.phase.includes('写入 SQLite')
                            ? 99
                            : Math.min(
                                98,
                                Math.round((activeJob.processed / (activeJob.total as number)) * 100)
                              )
                          : null;

                      return (
                        <tr
                          key={d.drive_id}
                          className={`group/row transition-colors ${
                            isDriveBusy
                              ? 'bg-blue-50/40 dark:bg-blue-950/20 hover:bg-blue-50/70 dark:hover:bg-blue-950/30'
                              : 'hover:bg-slate-50 dark:hover:bg-zinc-800'
                          }`}
                        >
                          <td className={`${tableTdCls} whitespace-nowrap`}>
                            <div className="flex items-center gap-2">
                              <span className="font-semibold text-slate-900 dark:text-zinc-100">
                                {d.drive_name}
                              </span>
                              <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] text-slate-500">
                                {d.is_team_drive ? '共享盘' : '个人盘'}
                              </span>
                              {isDriveBusy && (
                                <span className="inline-flex items-center gap-1 rounded bg-blue-100 dark:bg-blue-900/70 px-1.5 py-0.5 text-[10px] font-medium text-blue-700 dark:text-blue-200">
                                  <Loader2 className="h-2.5 w-2.5 animate-spin" />
                                  {activeJob?.action_label || pendingJob?.label}
                                </span>
                              )}
                            </div>
                            <div className="mt-0.5 font-mono text-[11px] text-slate-400">
                              {d.drive_id}
                            </div>
                          </td>
                          <td className={`${tableTdCls} text-xs whitespace-nowrap`}>
                            <div>{acc?.name || d.account_id}</div>
                            {(() => {
                              const watchAcc =
                                d.watch_account_id && d.watch_account_id !== d.account_id
                                  ? accounts.find((a) => a.id === d.watch_account_id)
                                  : undefined;
                              const boundPool = d.pool_id
                                ? pools.find((p) => p.id === d.pool_id)
                                : undefined;
                              const carrier = resolveCarrierSummary(
                                d.pool_id,
                                d.account_id,
                                pools,
                                accounts
                              );
                              const recCap = recommendedTreeStreamCap(
                                carrier.accountCount,
                                carrier.projectCount
                              );
                              const effCap =
                                d.pull_stream_cap && d.pull_stream_cap > 0
                                  ? d.pull_stream_cap
                                  : recCap;
                              const isManual = d.pull_concurrency_mode === 'manual';
                              const conc = d.pull_concurrency || 0;
                              const isPendingContinue =
                                !isManual && conc > 0 && !d.pull_calibrated_at && conc < effCap;
                              const concLabel = isManual
                                ? `手动 ${Math.max(1, conc)} 流`
                                : isPendingContinue
                                ? `已测 ${conc} 流（可续探）`
                                : conc > 0
                                ? `锁定 ${conc} 流`
                                : `自动探顶 (上限 ${effCap} 流)`;
                              return (
                                <div className="mt-0.5 flex flex-wrap items-center gap-1">
                                  {watchAcc && (
                                    <span
                                      title="专用 Webhook / 增量通知监听账号"
                                      className="inline-flex items-center gap-1 rounded bg-emerald-50 dark:bg-emerald-950/60 border border-emerald-200/70 dark:border-emerald-800/70 px-1.5 py-0.5 text-[10px] font-medium text-emerald-700 dark:text-emerald-300"
                                    >
                                      Push号：{watchAcc.name}
                                    </span>
                                  )}
                                  {boundPool ? (
                                    <span
                                      title={`读流载体：${boundPool.name}（${carrier.accountCount} 号 · ${carrier.projectCount} 项目 · 推荐上限 ${recCap} 流）`}
                                      className="inline-flex items-center gap-1 rounded bg-indigo-50 dark:bg-indigo-950/60 border border-indigo-200/70 dark:border-indigo-800/70 px-1.5 py-0.5 text-[10px] font-medium text-indigo-700 dark:text-indigo-300"
                                    >
                                      载体：{boundPool.name}（{carrier.accountCount}号）· {concLabel}
                                    </span>
                                  ) : d.is_team_drive && d.drive_id !== 'root' ? (
                                    <span
                                      title={`读流载体：单账号（推荐上限 ${recCap} 流）`}
                                      className="inline-flex items-center gap-1 rounded bg-slate-100 dark:bg-zinc-800 border border-slate-200/70 dark:border-zinc-700 px-1.5 py-0.5 text-[10px] font-medium text-slate-600 dark:text-zinc-300"
                                    >
                                      单号载体 · {concLabel}
                                    </span>
                                  ) : null}
                                </div>
                              );
                            })()}
                          </td>
                          <td className={`${tableTdCls} text-xs min-w-[200px]`}>
                            {activeJob ? (
                              <div className="space-y-1">
                                <div className="flex items-center justify-between gap-2">
                                  <span className="font-mono font-semibold text-blue-700 dark:text-blue-300">
                                    {activeJob.processed.toLocaleString()}
                                    {rowHasTotal && (
                                      <span className="font-normal text-slate-400">
                                        {' '}
                                        / ~{(activeJob.total as number).toLocaleString()}
                                      </span>
                                    )}
                                  </span>
                                  <DriveJobClock
                                    job={activeJob}
                                    fetchedAt={jobsFetchedAt}
                                    className="font-mono text-[10px] text-slate-500"
                                  />
                                </div>
                                <div className="h-1.5 w-full overflow-hidden rounded-full bg-blue-100 dark:bg-zinc-800">
                                  {rowPct !== null ? (
                                    <div
                                      className="h-full rounded-full bg-blue-600 dark:bg-blue-500 transition-all duration-500"
                                      style={{ width: `${Math.max(4, rowPct)}%` }}
                                    />
                                  ) : (
                                    <div className="h-full w-2/5 rounded-full bg-blue-500/90 animate-pulse" />
                                  )}
                                </div>
                                <div
                                  className="text-[11px] text-blue-700/90 dark:text-blue-300/90 truncate max-w-[240px]"
                                  title={activeJob.phase}
                                >
                                  {activeJob.phase}
                                </div>
                              </div>
                            ) : pendingJob ? (
                              <div className="flex items-center gap-1.5 text-blue-600 dark:text-blue-400">
                                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                <span>正在启动{pendingJob.label}...</span>
                              </div>
                            ) : (
                              <span className="font-mono font-semibold whitespace-nowrap">
                                {d.total_nodes.toLocaleString()}
                              </span>
                            )}
                          </td>
                          <td className={tableTdCls}>
                            <div className="flex items-center gap-2">
                              <StatusDot on={hasWatch} label={hasWatch ? 'Push监听' : '轮询/手动'} />
                              <span className="font-mono text-[11px] text-slate-400">
                                #{d.start_page_token || '-'}
                              </span>
                            </div>
                          </td>
                          <td className={`${tableTdCls} text-xs text-slate-500`}>
                            <button
                              type="button"
                              onClick={() => openEditDriveModal(d)}
                              className="hover:text-blue-600 hover:underline"
                            >
                              {d.remark || '添加备注'}
                            </button>
                          </td>
                          <td
                            className={`${stickyActionTdCls} ${
                              isDriveBusy
                                ? '!bg-blue-50 dark:!bg-blue-950/60 group-hover/row:!bg-blue-50 dark:group-hover/row:!bg-blue-950/70'
                                : ''
                            }`}
                          >
                            <div className="inline-flex items-center gap-1.5">
                              <button
                                type="button"
                                onClick={() => {
                                  setSelectedMap({});
                                  browseDrive(d);
                                }}
                                className={btnGhostCls}
                              >
                                浏览目录
                              </button>
                              <button
                                type="button"
                                disabled={isDriveBusy}
                                onClick={async () => {
                                  setPendingJobs((prev) => ({
                                    ...prev,
                                    [d.drive_id]: { label: '增量同步', startedAt: Date.now() },
                                  }));
                                  setTimeout(onTriggerJobPoll, 150);
                                  try {
                                    const res = await api.runDriveIncremental(d.drive_id, false);
                                    notify('success', `增量完成，触发 ${res.length} 个任务`);
                                    await onRefreshAll();
                                  } catch (e: any) {
                                    notify('error', e.message);
                                  } finally {
                                    setPendingJobs((prev) => {
                                      const next = { ...prev };
                                      delete next[d.drive_id];
                                      return next;
                                    });
                                    onTriggerJobPoll();
                                  }
                                }}
                                className={btnGhostCls}
                              >
                                增量
                              </button>
                              {activeJob && (activeJob.can_pause || activeJob.can_cancel) ? (
                                <>
                                  {activeJob.can_pause && activeJob.state !== 'cancelling' && (
                                    <button
                                      type="button"
                                      onClick={() =>
                                        void controlDriveJob(
                                          activeJob,
                                          activeJob.state === 'paused' ? 'resume' : 'pause'
                                        )
                                      }
                                      className={btnGhostCls}
                                    >
                                      {activeJob.state === 'paused' ? (
                                        <>
                                          <Play className="h-3 w-3 text-blue-600" /> 继续
                                        </>
                                      ) : (
                                        <>
                                          <Pause className="h-3 w-3 text-amber-600" /> 暂停
                                        </>
                                      )}
                                    </button>
                                  )}
                                  {activeJob.can_cancel && (
                                    <button
                                      type="button"
                                      disabled={activeJob.state === 'cancelling'}
                                      onClick={() => void controlDriveJob(activeJob, 'cancel')}
                                      className={btnDangerCls}
                                    >
                                      <Square className="h-3 w-3" />{' '}
                                      {activeJob.state === 'cancelling' ? '停止中' : '停止'}
                                    </button>
                                  )}
                                </>
                              ) : (
                                <button
                                  type="button"
                                  disabled={isDriveBusy}
                                  onClick={async () => {
                                    if (!confirm(`确认全量重新拉取「${d.drive_name}」目录树？`)) return;
                                    setPendingJobs((prev) => ({
                                      ...prev,
                                      [d.drive_id]: { label: '全量拉取目录树', startedAt: Date.now() },
                                    }));
                                    try {
                                      const res = await api.pullTree(d.drive_id);
                                      notify('info', res.message);
                                      setTimeout(onTriggerJobPoll, 150);
                                      setTimeout(onTriggerJobPoll, 800);
                                    } catch (e: any) {
                                      setPendingJobs((prev) => {
                                        const next = { ...prev };
                                        delete next[d.drive_id];
                                        return next;
                                      });
                                      notify('error', e.message);
                                    }
                                  }}
                                  className={btnGhostCls}
                                >
                                  {pendingJob?.label === '全量拉取目录树' ? (
                                    <>
                                      <Loader2 className="h-3 w-3 animate-spin" /> 拉取中
                                    </>
                                  ) : (
                                    '全量拉取'
                                  )}
                                </button>
                              )}
                              <button
                                type="button"
                                onClick={async () => {
                                  try {
                                    if (hasWatch) {
                                      await api.stopWatch(d.drive_id);
                                      notify('info', '已停用 Push');
                                    } else {
                                      await api.registerWatch(d.drive_id);
                                      notify('success', '已注册 Push');
                                    }
                                    await onRefreshAll();
                                  } catch (e: any) {
                                    notify('error', e.message);
                                  }
                                }}
                                className={btnGhostCls}
                              >
                                {hasWatch ? '停用Push' : '注册Push'}
                              </button>
                              <button
                                type="button"
                                onClick={() => loadDuplicates(d.drive_id)}
                                className={btnGhostCls}
                              >
                                重名检测
                              </button>
                              <button
                                type="button"
                                title="编辑网盘（换绑账号 / 改名 / 改备注）"
                                onClick={() => openEditDriveModal(d)}
                                className={btnGhostCls}
                              >
                                <Pencil className="h-3.5 w-3.5" /> 编辑
                              </button>
                              <button
                                type="button"
                                disabled={isDriveBusy}
                                title="移除网盘"
                                onClick={async () => {
                                  if (!confirm(`确认移除网盘「${d.drive_name}」？`)) return;
                                  await api.deleteDrive(d.drive_id);
                                  await onRefreshAll();
                                }}
                                className={btnDangerCls}
                              >
                                <Trash2 className="h-3.5 w-3.5" />
                              </button>
                            </div>
                          </td>
                        </tr>
                      );
                    })
                  )}
                </tbody>
              </table>
            </div>
          </Panel>
        </div>
      )}

      {subTab === 'tree' && (
        <div className="space-y-3">
          <Toolbar
            left={
              <div className="flex flex-wrap items-center gap-2">
                <select
                  value={browserDriveId}
                  onChange={(e) => {
                    const drv = drives.find((x) => x.drive_id === e.target.value);
                    setSelectedMap({});
                    if (drv) browseDrive(drv);
                  }}
                  className={`${selectInlineCls} w-52`}
                >
                  {drives.map((d) => (
                    <option key={d.drive_id} value={d.drive_id}>
                      {d.drive_name} ({d.total_nodes.toLocaleString()})
                    </option>
                  ))}
                </select>

                <div className="flex flex-wrap items-center gap-1 text-xs bg-white dark:bg-zinc-900 border border-slate-200 dark:border-zinc-800 rounded-md px-3 h-8">
                  {breadcrumbs.map((b, idx) => {
                    const drv = drives.find((d) => d.drive_id === browserDriveId);
                    return (
                      <span key={b.id} className="inline-flex items-center gap-1">
                        {idx > 0 && <ChevronRight className="h-3.5 w-3.5 text-slate-400" />}
                        <button
                          type="button"
                          onClick={() => drv && browseDrive(drv, b.id, b.name)}
                          className="text-blue-600 dark:text-blue-400 hover:underline font-medium"
                        >
                          {b.name}
                        </button>
                      </span>
                    );
                  })}
                </div>
              </div>
            }
            right={
              <button
                type="button"
                disabled={selectedList.length === 0}
                onClick={() => onCreateTaskFromFolders(browserDriveId, selectedList)}
                className={btnPrimaryCls}
              >
                <FolderPlus className="h-3.5 w-3.5" />
                以勾选的 {selectedList.length} 个文件夹新建任务
              </button>
            }
          />

          <Panel noPad>
            <div className="h-[calc(100vh-210px)] min-h-[420px] overflow-y-auto">
              <table className="w-full border-collapse">
                <thead>
                  <tr>
                    <th className={`${tableThCls} w-12`}>选择</th>
                    <th className={tableThCls}>名称</th>
                    <th className={`${tableThCls} w-32`}>大小</th>
                    <th className={`${tableThCls} w-64`}>Node ID</th>
                    <th className={stickyActionThCls}>操作</th>
                  </tr>
                </thead>
                <tbody>
                  {loadingTree ? (
                    <tr>
                      <td colSpan={5} className="py-12 text-center text-xs text-slate-400">
                        加载中...
                      </td>
                    </tr>
                  ) : treeItems.length === 0 ? (
                    <tr>
                      <td colSpan={5} className="py-12 text-center text-xs text-slate-400">
                        空目录
                      </td>
                    </tr>
                  ) : (
                    treeItems.map((item) => {
                      const drv = drives.find((d) => d.drive_id === browserDriveId);
                      const checked = Boolean(selectedMap[item.id]);
                      const fullPath =
                        currentPath === '/' ? `/${item.name}` : `${currentPath}/${item.name}`;
                      return (
                        <tr
                          key={item.id}
                          className="group/row hover:bg-slate-50 dark:hover:bg-zinc-800/60"
                        >
                          <td className={tableTdCls}>
                            {item.is_dir && (
                              <input
                                type="checkbox"
                                checked={checked}
                                onChange={() => toggleSelectFolder(item)}
                                className="h-3.5 w-3.5 rounded border-slate-300 text-blue-600 cursor-pointer"
                              />
                            )}
                          </td>
                          <td className={tableTdCls}>
                            <div
                              onClick={() =>
                                item.is_dir && drv && browseDrive(drv, item.id, item.name)
                              }
                              className={`inline-flex items-center gap-2 ${
                                item.is_dir ? 'cursor-pointer hover:text-blue-600 font-medium' : ''
                              }`}
                            >
                              {item.is_dir ? (
                                <Folder className="h-4 w-4 text-amber-500 shrink-0" />
                              ) : (
                                <File className="h-4 w-4 text-slate-400 shrink-0" />
                              )}
                              <span>{item.name}</span>
                            </div>
                          </td>
                          <td className={`${tableTdCls} font-mono text-xs text-slate-500`}>
                            {item.is_dir ? '-' : formatBytes(item.size)}
                          </td>
                          <td className={`${tableTdCls} font-mono text-xs text-slate-400`}>
                            {item.id}
                          </td>
                          <td className={stickyActionTdCls}>
                            {item.is_dir && (
                              <button
                                type="button"
                                onClick={() =>
                                  onCreateTaskFromFolders(browserDriveId, [
                                    {
                                      cloud_path: fullPath,
                                      cloud_folder_id: item.id,
                                      strm_sub_dir: item.name,
                                      local_mount_path: '',
                                    },
                                  ])
                                }
                                className={btnGhostCls}
                              >
                                创建任务
                              </button>
                            )}
                          </td>
                        </tr>
                      );
                    })
                  )}
                </tbody>
              </table>
            </div>
          </Panel>
        </div>
      )}

      {subTab === 'duplicates' && (
        <div className="space-y-3">
          <Toolbar
            left={
              <div className="flex flex-wrap items-center gap-2">
                <select
                  value={dupDriveId}
                  onChange={(e) => {
                    setDedupeReport(null);
                    loadDuplicates(e.target.value);
                  }}
                  className={`${selectInlineCls} w-52`}
                >
                  {drives.map((d) => (
                    <option key={d.drive_id} value={d.drive_id}>
                      {d.drive_name}
                    </option>
                  ))}
                </select>
                <select
                  value={dupFilter}
                  onChange={(e) => setDupFilter(e.target.value as any)}
                  className={`${selectInlineCls} w-44`}
                >
                  <option value="all">全部重名项 ({duplicates.length})</option>
                  <option value="dir_duplicate">
                    仅看同名目录 ({dupSummary?.duplicate_dir_groups ?? 0})
                  </option>
                  <option value="file_size_mismatch">
                    同名但大小不同 ({dupSummary?.duplicate_file_mismatch_groups ?? 0})
                  </option>
                  <option value="file_has_zero_byte">
                    含 0B 空文件 ({dupSummary?.duplicate_file_zero_groups ?? 0})
                  </option>
                  <option value="file_identical">
                    内容完全一致 ({dupSummary?.duplicate_file_identical_groups ?? 0})
                  </option>
                </select>
              </div>
            }
            right={
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => loadDuplicates(dupDriveId)}
                  className={btnSecondaryCls}
                >
                  <RefreshCw className="h-3.5 w-3.5" /> 重新扫描
                </button>
                <button
                  type="button"
                  disabled={!dupDriveId}
                  onClick={() => {
                    setDedupeReport(null);
                    setShowDedupeModal(true);
                  }}
                  className={btnPrimaryCls}
                >
                  <Layers className="h-3.5 w-3.5" /> 一键整合（合并与去重）
                </button>
              </div>
            }
          />

          {dupSummary && (
            <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-6 gap-2.5">
              <button
                type="button"
                onClick={() => setDupFilter('dir_duplicate')}
                className="text-left rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 hover:border-blue-400 transition-colors"
              >
                <div className="text-[11px] text-slate-500">同名目录（优先合并）</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-blue-600 dark:text-blue-400">
                  {dupSummary.duplicate_dir_groups}
                </div>
              </button>
              <button
                type="button"
                onClick={() => setDupFilter('file_identical')}
                className="text-left rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 hover:border-emerald-400 transition-colors"
              >
                <div className="text-[11px] text-slate-500">同名同大小文件</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-emerald-600 dark:text-emerald-400">
                  {dupSummary.duplicate_file_identical_groups}
                </div>
              </button>
              <button
                type="button"
                onClick={() => setDupFilter('file_size_mismatch')}
                className="text-left rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 hover:border-rose-400 transition-colors"
              >
                <div className="text-[11px] text-slate-500">同名但大小不同</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-rose-600 dark:text-rose-400">
                  {dupSummary.duplicate_file_mismatch_groups}
                </div>
              </button>
              <button
                type="button"
                onClick={() => setDupFilter('file_has_zero_byte')}
                className="text-left rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 hover:border-amber-400 transition-colors"
              >
                <div className="text-[11px] text-slate-500">重名含 0B 空文件</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-amber-600 dark:text-amber-400">
                  {dupSummary.duplicate_file_zero_groups}
                </div>
              </button>
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2">
                <div className="text-[11px] text-slate-500">全盘 0B 空文件</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-slate-700 dark:text-zinc-200">
                  {dupSummary.standalone_zero_byte_files}
                </div>
              </div>
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2">
                <div className="text-[11px] text-slate-500">全盘空目录</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-slate-700 dark:text-zinc-200">
                  {dupSummary.empty_dirs}
                </div>
              </div>
            </div>
          )}

          <DuplicatesTable
            groups={filteredDuplicates}
            totalLoaded={duplicates.length}
            loading={loadingDup}
          />
        </div>
      )}

      {showAddModal && (
        <Modal
          title="手动添加网盘"
          widthCls="max-w-lg"
          onClose={() => setShowAddModal(false)}
          footer={
            <>
              <button
                type="button"
                onClick={() => setShowAddModal(false)}
                className={btnSecondaryCls}
              >
                取消
              </button>
              <button
                type="button"
                onClick={async () => {
                  try {
                    await api.saveDrive(newDrive);
                    setShowAddModal(false);
                    notify('success', '已添加网盘');
                    await onRefreshAll();
                  } catch (e: any) {
                    notify('error', e.message);
                  }
                }}
                className={btnPrimaryCls}
              >
                确定
              </button>
            </>
          }
        >
          <FormRow label="授权账号" required>
            <FieldSelect
              value={newDrive.account_id}
              onChange={(e) => setNewDrive({ ...newDrive, account_id: e.target.value })}
              className={selectCls}
            >
              <option value="">请选择</option>
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] '}
                  {a.name}
                </option>
              ))}
            </FieldSelect>
          </FormRow>
          <FormRow
            label="Webhook / 增量通知账号"
            tip="可选：单独指定用于 Google Push 监听、6 天自动续期与增量拉取的账号（强烈推荐选永不过期的 SA），留空默认跟随主账号"
          >
            <FieldSelect
              value={newDrive.watch_account_id}
              onChange={(e) => setNewDrive({ ...newDrive, watch_account_id: e.target.value })}
              className={selectCls}
            >
              <option value="">-- 跟随主账号（默认） --</option>
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] '}
                  {a.name}
                </option>
              ))}
            </FieldSelect>
          </FormRow>
          <FormRow label="Drive ID" required tip="团队共享盘 ID 或个人盘填 root">
            <FieldInput
              value={newDrive.drive_id}
              onChange={(e) =>
                setNewDrive({
                  ...newDrive,
                  drive_id: e.target.value,
                  is_team_drive: e.target.value.trim() !== 'root',
                })
              }
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="显示名称" required>
            <FieldInput
              value={newDrive.drive_name}
              onChange={(e) => setNewDrive({ ...newDrive, drive_name: e.target.value })}
              className={inputCls}
            />
          </FormRow>
          <FormRow label="备注">
            <FieldInput
              value={newDrive.remark}
              onChange={(e) => setNewDrive({ ...newDrive, remark: e.target.value })}
              className={inputCls}
            />
          </FormRow>
          <FormRow label="团队共享盘">
            <Switch
              checked={newDrive.is_team_drive}
              onChange={(v) => setNewDrive({ ...newDrive, is_team_drive: v })}
            />
          </FormRow>
        </Modal>
      )}

      {showImportModal && (
        <Modal
          title="导入外部 SQLite 目录树快照"
          widthCls="max-w-lg"
          onClose={() => setShowImportModal(false)}
          footer={
            <button
              type="button"
              onClick={async () => {
                try {
                  const res = await api.importBenchDb(
                    importForm.sqlite_path,
                    importForm.account_id
                  );
                  setShowImportModal(false);
                  notify('success', `导入 ${res.drives_imported} 个盘，${res.nodes_imported} 节点`);
                  await onRefreshAll();
                } catch (e: any) {
                  notify('error', e.message);
                }
              }}
              className={btnPrimaryCls}
            >
              开始导入
            </button>
          }
        >
          <FormRow label="SQLite 路径" required>
            <FieldInput
              value={importForm.sqlite_path}
              onChange={(e) => setImportForm({ ...importForm, sqlite_path: e.target.value })}
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="绑定账号" required>
            <FieldSelect
              value={importForm.account_id}
              onChange={(e) => setImportForm({ ...importForm, account_id: e.target.value })}
              className={selectCls}
            >
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.name}
                </option>
              ))}
            </FieldSelect>
          </FormRow>
        </Modal>
      )}

      {editDrive && (
        <Modal
          title={`编辑网盘 - ${editDrive.original.drive_name}`}
          widthCls="max-w-lg"
          onClose={() => !savingEdit && setEditDrive(null)}
          footer={
            <>
              <button
                type="button"
                disabled={savingEdit}
                onClick={() => setEditDrive(null)}
                className={btnSecondaryCls}
              >
                取消
              </button>
              <button
                type="button"
                disabled={savingEdit || !editDrive.drive_name.trim() || !editDrive.account_id}
                onClick={async () => {
                  setSavingEdit(true);
                  try {
                    const res = await api.updateDrive(editDrive.original.drive_id, {
                      account_id: editDrive.account_id,
                      watch_account_id: editDrive.watch_account_id,
                      pool_id: editDrive.pool_id,
                      pull_concurrency_mode: editDrive.pull_concurrency_mode,
                      pull_concurrency:
                        editDrive.pull_concurrency_mode === 'manual'
                          ? Math.max(1, editDrive.pull_concurrency || 1)
                          : editDrive.pull_concurrency,
                      pull_stream_cap: editDrive.pull_stream_cap || 0,
                      drive_name: editDrive.drive_name.trim(),
                      remark: editDrive.remark.trim(),
                    });
                    setEditDrive(null);
                    notify(res.notice ? 'info' : 'success', res.notice || '已保存网盘配置');
                    await onRefreshAll();
                  } catch (e: any) {
                    notify('error', e.message);
                  } finally {
                    setSavingEdit(false);
                  }
                }}
                className={btnPrimaryCls}
              >
                {savingEdit ? '保存中...' : '保存修改'}
              </button>
            </>
          }
        >
          <FormRow label="Drive ID / 类型" tip="唯一标识与盘类型不可直接修改，换盘请删除重加" group>
            <div className="flex items-center gap-2 rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50 dark:bg-zinc-900 px-3 py-2 text-xs">
              <span className="font-mono text-slate-600 dark:text-zinc-300 break-all">
                {editDrive.original.drive_id}
              </span>
              <span className="shrink-0 rounded bg-slate-200/80 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] text-slate-600 dark:text-zinc-300">
                {editDrive.original.is_team_drive ? '共享盘' : '个人盘'}
              </span>
            </div>
          </FormRow>
          <FormRow
            label="所属授权账号"
            required
            tip="切换账号不会清空已拉取的目录树与游标；如需使用「一键整合」写网盘，请绑定关闭只读锁的读写账号"
          >
            <FieldSelect
              value={editDrive.account_id}
              onChange={(e) => setEditDrive({ ...editDrive, account_id: e.target.value })}
              className={selectCls}
            >
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] '}
                  {a.name} ({a.read_only_lock ? '只读锁' : '可读写'})
                </option>
              ))}
            </FieldSelect>
          </FormRow>
          <FormRow
            label="Webhook / 增量通知账号"
            tip="可选：单独指定 Google Push 注册、6 天自动续期与增量变更拉取的专用账号（强烈推荐选永不过期的 SA），与主账号读写解耦；留空默认跟随主账号"
          >
            <FieldSelect
              value={editDrive.watch_account_id}
              onChange={(e) => setEditDrive({ ...editDrive, watch_account_id: e.target.value })}
              className={selectCls}
            >
              <option value="">-- 跟随主账号（默认） --</option>
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] '}
                  {a.name} ({a.read_only_lock ? '只读锁' : '可读写'})
                </option>
              ))}
            </FieldSelect>
            {(() => {
              const oldEff = editDrive.original.watch_account_id || editDrive.original.account_id;
              const newEff = editDrive.watch_account_id || editDrive.account_id;
              if (oldEff !== newEff && Boolean(editDrive.original.watch_channel_id)) {
                return (
                  <p className="mt-1.5 text-[11px] text-amber-600 dark:text-amber-400">
                    提示：实际 Push 通知账号发生变更，保存后会自动停用旧通道，请重新点击「注册Push」以新通知账号开启。
                  </p>
                );
              }
              return null;
            })()}
          </FormRow>
          <FormRow
            label="绑定并发读号池"
            tip="可选：绑定后全量拉树自动按时间分片并发加速，元数据下载与实时浏览自动多号分摊与 429/403 故障切换；号池本身不限制并发，并发数在下方按本盘独立控制"
          >
            <FieldSelect
              value={editDrive.pool_id}
              onChange={(e) => setEditDrive({ ...editDrive, pool_id: e.target.value })}
              className={selectCls}
            >
              <option value="">-- 不绑定（仅使用主账号） --</option>
              {pools.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}（{p.account_ids.length} 个账号）
                </option>
              ))}
            </FieldSelect>
          </FormRow>

          {editDrive.original.is_team_drive && editDrive.original.drive_id !== 'root' && (
            <FormRow
              label="目录树拉取流策略"
              tip="统一以「流」为执行单位，单账号与号池均为承载流的载体（单账号共享盘同样支持多流分片拉树）。先确定流上限（默认实测推荐上限，支持超配），再选择自动探顶或手动指定流数"
             group>
              {(() => {
                const totalNodes = editDrive.original.total_nodes || 0;
                const carrier = resolveCarrierSummary(
                  editDrive.pool_id,
                  editDrive.account_id,
                  pools,
                  accounts
                );
                const recCap = recommendedTreeStreamCap(
                  carrier.accountCount,
                  carrier.projectCount
                );
                const hardCap = hardTreeStreamCap(carrier.accountCount);
                const customCap = editDrive.pull_stream_cap || 0;
                const hasCustomCap = customCap > 0;
                const effCap = hasCustomCap
                  ? Math.max(1, Math.min(customCap, hardCap))
                  : recCap;
                const isOverCap = effCap > recCap;
                const isManual = editDrive.pull_concurrency_mode === 'manual';
                const lockedVal = editDrive.pull_concurrency || 0;
                const activeStreamsForLoad = isManual
                  ? Math.max(1, editDrive.pull_concurrency || 1)
                  : lockedVal > 0
                  ? lockedVal
                  : effCap;
                const calAt = editDrive.original.pull_calibrated_at
                  ? new Date(editDrive.original.pull_calibrated_at).toLocaleString()
                  : '';

                return (
                  <div className="space-y-2.5">
                    {/* Layer 1: Carrier & Stream Cap */}
                    <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-2.5 space-y-2">
                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                        <div className="text-slate-700 dark:text-zinc-200">
                          <span className="font-medium">当前载体：</span>
                          {carrier.isPool ? (
                            <span>
                              号池「{carrier.poolName}」（{carrier.accountCount} 号 ·{' '}
                              {carrier.projectCount} 项目）
                            </span>
                          ) : (
                            <span>单账号（1 号 · 1 项目）</span>
                          )}
                        </div>
                        <span className="inline-flex items-center rounded-full bg-indigo-50 dark:bg-indigo-950/60 border border-indigo-200/80 dark:border-indigo-800/70 px-2 py-0.5 font-mono text-[10px] font-medium text-indigo-700 dark:text-indigo-300">
                          推荐上限 {recCap} 流（{formatPerAccountLoad(recCap, carrier.accountCount)}）
                        </span>
                      </div>
                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                        <label className="inline-flex items-center gap-1.5 cursor-pointer select-none text-slate-600 dark:text-zinc-300">
                          <input
                            type="checkbox"
                            checked={hasCustomCap}
                            onChange={(e) =>
                              setEditDrive({
                                ...editDrive,
                                pull_stream_cap: e.target.checked ? recCap : 0,
                              })
                            }
                            className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                          />
                          自定义流上限（可高于或低于推荐值）
                        </label>
                        {hasCustomCap && (
                          <div className="flex items-center gap-1.5">
                            <input
                              type="number"
                              min={1}
                              max={hardCap}
                              value={customCap}
                              onChange={(e) =>
                                setEditDrive({
                                  ...editDrive,
                                  pull_stream_cap: Math.max(
                                    1,
                                    Math.min(hardCap, Number(e.target.value) || 1)
                                  ),
                                })
                              }
                              className={`${inputCls} w-20 h-7 font-mono text-xs`}
                            />
                            <span className="text-slate-400">流（硬上限 {hardCap}）</span>
                          </div>
                        )}
                      </div>
                      {isOverCap && (
                        <div className="text-[11px] text-amber-700 dark:text-amber-300">
                          提示：已超出当前载体实测推荐上限（{recCap} 流）。更高流数可能触发单号 QPS 限制或单 GCP 项目 200 QPS 持续红线，吞吐未必更高且 403 退避增多。
                        </div>
                      )}
                    </div>

                    {/* Layer 2: Auto vs Manual actual streams */}
                    <div className="grid grid-cols-2 gap-2">
                      <button
                        type="button"
                        onClick={() =>
                          setEditDrive({
                            ...editDrive,
                            pull_concurrency_mode: 'auto',
                            pull_concurrency:
                              editDrive.original.pull_concurrency_mode === 'manual'
                                ? 0
                                : editDrive.original.pull_concurrency || 0,
                          })
                        }
                        className={`text-left rounded-lg border px-3 py-2 transition-colors ${
                          !isManual
                            ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/40 text-blue-900 dark:text-blue-100'
                            : 'border-slate-200 dark:border-zinc-800 hover:border-slate-300 text-slate-700 dark:text-zinc-300'
                        }`}
                      >
                        <div className="text-xs font-semibold">自动探顶并锁定（推荐）</div>
                        <div className="mt-0.5 text-[11px] text-slate-500 dark:text-zinc-400">
                          在上限 {effCap} 流内按比例爬坡测速并锁定甜点
                        </div>
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          setEditDrive({
                            ...editDrive,
                            pull_concurrency_mode: 'manual',
                            pull_concurrency:
                              editDrive.pull_concurrency > 0
                                ? Math.min(editDrive.pull_concurrency, effCap)
                                : Math.min(effCap, carrier.accountCount <= 1 ? 8 : Math.max(16, carrier.accountCount * 2)),
                          })
                        }
                        className={`text-left rounded-lg border px-3 py-2 transition-colors ${
                          isManual
                            ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/40 text-blue-900 dark:text-blue-100'
                            : 'border-slate-200 dark:border-zinc-800 hover:border-slate-300 text-slate-700 dark:text-zinc-300'
                        }`}
                      >
                        <div className="text-xs font-semibold">手动指定流数</div>
                        <div className="mt-0.5 text-[11px] text-slate-500 dark:text-zinc-400">
                          固定以指定流数运行（由载体池自动均衡调度）
                        </div>
                      </button>
                    </div>

                    {!isManual ? (
                      <div className="rounded-lg border border-blue-200/70 dark:border-blue-900/60 bg-blue-50/40 dark:bg-blue-950/20 p-2.5 text-[11px] space-y-2">
                        {lockedVal > 0 ? (
                          (() => {
                            const isFinalized = Boolean(calAt) || lockedVal >= effCap;
                            return (
                              <div className="space-y-1.5">
                                <div className="flex flex-wrap items-center justify-between gap-2">
                                  <div className="text-slate-700 dark:text-zinc-200">
                                    {isFinalized ? (
                                      <>
                                        <span className="font-semibold text-blue-700 dark:text-blue-300">
                                          已最终锁定：{lockedVal} 流（均摊 {formatPerAccountLoad(lockedVal, carrier.accountCount)}）
                                        </span>
                                        {calAt && (
                                          <span className="ml-2 text-slate-400 font-mono">
                                            校对于 {calAt}
                                          </span>
                                        )}
                                      </>
                                    ) : (
                                      <span className="font-semibold text-amber-700 dark:text-amber-300">
                                        当前保底生效：{lockedVal} 流（尚未触顶，上限 {effCap} 流 · 均摊{' '}
                                        {formatPerAccountLoad(lockedVal, carrier.accountCount)}）
                                      </span>
                                    )}
                                  </div>
                                  <div className="flex flex-wrap items-center gap-1.5">
                                    {!isFinalized && (
                                      <button
                                        type="button"
                                        disabled={savingEdit}
                                        onClick={async () => {
                                          setSavingEdit(true);
                                          try {
                                            await api.updateDrive(editDrive.original.drive_id, {
                                              account_id: editDrive.account_id,
                                              watch_account_id: editDrive.watch_account_id,
                                              pool_id: editDrive.pool_id,
                                              pull_concurrency_mode: 'auto',
                                              pull_concurrency: lockedVal,
                                              pull_stream_cap: editDrive.pull_stream_cap || 0,
                                              drive_name: editDrive.drive_name.trim(),
                                              remark: editDrive.remark.trim(),
                                            });
                                            const res = await api.pullTree(
                                              editDrive.original.drive_id,
                                              { continueCalibrate: true }
                                            );
                                            setEditDrive(null);
                                            notify('info', res.message);
                                            await onRefreshAll();
                                            setTimeout(onTriggerJobPoll, 200);
                                          } catch (e: any) {
                                            notify('error', e.message);
                                          } finally {
                                            setSavingEdit(false);
                                          }
                                        }}
                                        className="rounded border border-blue-500 bg-blue-600 px-2 py-0.5 text-[11px] font-medium text-white hover:bg-blue-700"
                                      >
                                        继续探顶（从 {lockedVal} 流起步）
                                      </button>
                                    )}
                                    <button
                                      type="button"
                                      onClick={() =>
                                        setEditDrive({
                                          ...editDrive,
                                          pull_concurrency: 0,
                                        })
                                      }
                                      className="rounded border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 py-0.5 text-[11px] text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800"
                                    >
                                      重置锁定
                                    </button>
                                    <button
                                      type="button"
                                      disabled={savingEdit}
                                      onClick={async () => {
                                        setSavingEdit(true);
                                        try {
                                          await api.updateDrive(editDrive.original.drive_id, {
                                            account_id: editDrive.account_id,
                                            watch_account_id: editDrive.watch_account_id,
                                            pool_id: editDrive.pool_id,
                                            pull_concurrency_mode: 'auto',
                                            pull_concurrency: 0,
                                            pull_stream_cap: editDrive.pull_stream_cap || 0,
                                            drive_name: editDrive.drive_name.trim(),
                                            remark: editDrive.remark.trim(),
                                          });
                                          const res = await api.pullTree(
                                            editDrive.original.drive_id,
                                            { recalibrate: true }
                                          );
                                          setEditDrive(null);
                                          notify('info', res.message);
                                          await onRefreshAll();
                                          setTimeout(onTriggerJobPoll, 200);
                                        } catch (e: any) {
                                          notify('error', e.message);
                                        } finally {
                                          setSavingEdit(false);
                                        }
                                      }}
                                      className={`rounded px-2 py-0.5 text-[11px] font-medium ${
                                        isFinalized
                                          ? 'border border-blue-400 dark:border-blue-700 bg-blue-600 text-white hover:bg-blue-700'
                                          : 'border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800'
                                      }`}
                                    >
                                      {isFinalized ? '立即重新校对' : '从头重校'}
                                    </button>
                                  </div>
                                </div>
                                {!isFinalized && (
                                  <div className="text-slate-600 dark:text-zinc-300">
                                    若对当前拉树速度已满意，无需继续测试，后续将稳按 {lockedVal} 流运行；想进一步压榨速度可点击「继续探顶」直接从 {lockedVal} 流开始下一轮。
                                  </div>
                                )}
                              </div>
                            );
                          })()
                        ) : (
                          <div className="text-slate-600 dark:text-zinc-300">
                            <span className="font-medium text-blue-800 dark:text-blue-200">
                              状态：待首次快速探顶
                            </span>
                            ——下次全量拉树将从 {carrier.accountCount <= 1 ? 2 : Math.min(effCap, Math.max(4, Math.min(16, Math.floor(carrier.accountCount / 2))))} 流起步每 4 秒比例翻倍快探（最高 {effCap} 流）：≤8 秒拉完直接止盈锁定，大盘遇平台/限流自动锁定，未触顶则保底生效并支持按需续探。
                          </div>
                        )}
                        <div className="text-slate-500 dark:text-zinc-400">
                          {totalNodes > 0
                            ? `参考：本盘约 ${formatNodeScale(totalNodes)} 节点；小盘（<2万）约 8–16 流、中盘（4–10万）约 16–32 流、超大盘（40万+）可跑满载体上限。`
                            : `参考：冷盘尚未拉库，首次拉树将自动按载体（${carrier.accountCount} 号 / ${carrier.projectCount} 项目）实时探顶。`}
                        </div>
                      </div>
                    ) : (
                      <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-2.5 space-y-2">
                        <div className="flex flex-wrap items-center gap-2">
                          <input
                            type="number"
                            min={1}
                            max={effCap}
                            value={editDrive.pull_concurrency || 1}
                            onChange={(e) =>
                              setEditDrive({
                                ...editDrive,
                                pull_concurrency: Math.max(1, Number(e.target.value) || 1),
                              })
                            }
                            className={`${inputCls} w-28 font-mono`}
                          />
                          <span className="text-xs text-slate-500 dark:text-zinc-400">
                            流（均摊 <span className="font-mono font-medium text-slate-700 dark:text-zinc-200">{formatPerAccountLoad(activeStreamsForLoad, carrier.accountCount)}</span>，当前上限 {effCap} 流）
                          </span>
                        </div>
                        <div className="text-[11px] text-slate-500 dark:text-zinc-400 space-y-0.5">
                          {(editDrive.pull_concurrency || 1) > effCap && (
                            <div className="text-amber-700 dark:text-amber-300">
                              提示：填写值超过当前生效上限（{effCap} 流），实际运行时将被截断至 {effCap} 流；如需超配请勾选上方「自定义流上限」。
                            </div>
                          )}
                          {(editDrive.pull_concurrency || 1) > recCap && (
                            <div className="text-amber-700 dark:text-amber-300">
                              提示：高于实测推荐上限（{recCap} 流），可能因单号 QPS 限制或单项目 200 QPS 墙导致 403 退避增多。
                            </div>
                          )}
                        </div>
                      </div>
                    )}
                  </div>
                );
              })()}
            </FormRow>
          )}
          <FormRow
            label="网盘名称"
            required
            tip="同时作为目录树根节点名（/<网盘名称>/...），修改后请核对依赖旧前缀的任务路径和 Rclone 映射规则"
          >
            <FieldInput
              value={editDrive.drive_name}
              onChange={(e) => setEditDrive({ ...editDrive, drive_name: e.target.value })}
              className={inputCls}
            />
            {editDrive.drive_name.trim() !== editDrive.original.drive_name && (
              <p className="mt-1.5 flex items-center gap-1 text-[11px] text-amber-600 dark:text-amber-400">
                <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                即将更改网盘根节点名：请同步确认同步任务和 Rclone 映射前缀是否受影响。
              </p>
            )}
          </FormRow>
          <FormRow label="备注说明">
            <FieldInput
              value={editDrive.remark}
              onChange={(e) => setEditDrive({ ...editDrive, remark: e.target.value })}
              className={inputCls}
            />
          </FormRow>
        </Modal>
      )}

      {showDedupeModal && (() => {
        const dupDrv = drives.find((d) => d.drive_id === dupDriveId);
        const primaryAcc = dupDrv
          ? accounts.find((a) => a.id === dupDrv.account_id)
          : undefined;
        const roleKey = (aid: string) =>
          accountDriveRoles.find((r) => r.account_id === aid && r.drive_id === dupDriveId);

        const isAccWritable = (acc?: GoogleAccount) => {
          if (!acc || acc.enabled === false || acc.read_only_lock) return false;
          const r = roleKey(acc.id);
          if (r && r.role !== 'error') return r.can_trash_move;
          return true;
        };

        const summarizePool = (pool: AccountPool) => {
          let writableReady = 0;
          let contentMgrs = 0;
          let viewers = 0;
          for (const aid of pool.account_ids) {
            const acc = accounts.find((a) => a.id === aid);
            const r = roleKey(aid);
            if (isAccWritable(acc)) writableReady++;
            if (r && (r.role === 'manager' || r.role === 'content_manager')) contentMgrs++;
            else if (r && (r.role === 'viewer' || r.role === 'commenter')) viewers++;
          }
          return { writableReady, contentMgrs, viewers, total: pool.account_ids.length };
        };

        const chosenWritePool = dedupeOpts.write_pool_id
          ? pools.find((p) => p.id === dedupeOpts.write_pool_id)
          : undefined;
        const boundPool = dupDrv?.pool_id
          ? pools.find((p) => p.id === dupDrv.pool_id)
          : undefined;

        let effectiveWritableCount = 0;
        let writeSourceDesc = '';
        if (chosenWritePool) {
          const s = summarizePool(chosenWritePool);
          effectiveWritableCount = s.writableReady;
          writeSourceDesc = `指定号池「${chosenWritePool.name}」：${s.writableReady} 个可写账号（内容管理员 ${s.contentMgrs} / 查看者 ${s.viewers}）`;
        } else {
          const boundSum = boundPool ? summarizePool(boundPool) : null;
          if (boundPool && boundSum && boundSum.writableReady > 0) {
            effectiveWritableCount = boundSum.writableReady;
            writeSourceDesc = `自动使用绑定号池「${boundPool.name}」内的 ${boundSum.writableReady} 个可写账号`;
          } else if (isAccWritable(primaryAcc)) {
            effectiveWritableCount = 1;
            writeSourceDesc = `自动回落网盘主账号「${primaryAcc?.name || dupDrv?.account_id || ''}」（单可写号）`;
          } else {
            effectiveWritableCount = 0;
            writeSourceDesc = primaryAcc?.read_only_lock
              ? `主账号「${primaryAcc.name}」已开只读锁，且绑定号池内无可用内容管理员`
              : '当前所选通道无可用内容管理员/读写账号';
          }
        }
        const dedupeWriteBlocked = effectiveWritableCount === 0;
        const activeDedupeJob = activeJobs.find(
          (j) => j.kind === 'drive_dedupe' && j.target_id === dupDriveId
        );
        const dedupeJobPct =
          activeDedupeJob && typeof activeDedupeJob.total === 'number' && activeDedupeJob.total > 0
            ? Math.min(99, Math.round((activeDedupeJob.processed / activeDedupeJob.total) * 100))
            : null;

        return (
        <Modal
          title="一键整合（合并同名目录 / 去重 / 清理空项）"
          widthCls="max-w-3xl"
          onClose={() => setShowDedupeModal(false)}
          footer={
            <div className="flex w-full flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-[11px] text-slate-500 dark:text-zinc-400">
                {activeDedupeJob ? (
                  <span className="inline-flex items-center gap-1.5 text-blue-600 dark:text-blue-400 font-medium">
                    <Loader2 className="h-3 w-3 animate-spin shrink-0" />
                    后台整合执行中{dedupeJobPct !== null ? `（${dedupeJobPct}%）` : ''}，可随时关闭本弹窗
                  </span>
                ) : dedupeWriteBlocked ? (
                  <>
                    <span
                      title={writeSourceDesc}
                      className="inline-flex items-center gap-1 rounded-full border border-amber-200/80 dark:border-amber-800/70 bg-amber-50/70 dark:bg-amber-950/40 px-2 py-0.5 text-amber-700 dark:text-amber-300 font-medium"
                    >
                      <AlertTriangle className="h-3 w-3 shrink-0" />
                      无可用可写账号 · 仅预览
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        setShowDedupeModal(false);
                        if (dupDrv) openEditDriveModal(dupDrv);
                      }}
                      className="text-blue-600 dark:text-blue-400 hover:underline font-medium"
                    >
                      换绑读写账号
                    </button>
                  </>
                ) : !dedupeReport || !dedupeReport.dry_run ? (
                  <span className="text-blue-600 dark:text-blue-400">
                    请先点击「生成预览 (Dry-Run)」确认方案后再执行整合（移入回收站 30 天可恢复）
                  </span>
                ) : (
                  <span>所有移除项均移入 Google Drive 回收站（30 天可恢复）</span>
                )}
              </div>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setShowDedupeModal(false)}
                  className={btnSecondaryCls}
                >
                  {runningDedupe || activeDedupeJob ? '后台运行并关闭' : '关闭'}
                </button>
                <button
                  type="button"
                  disabled={runningDedupe}
                  onClick={() => runDedupeAction(true)}
                  className={btnSecondaryCls}
                >
                  <Eye className="h-3.5 w-3.5" />
                  {runningDedupe ? '计算中...' : '生成预览 (Dry-Run)'}
                </button>
                <button
                  type="button"
                  disabled={
                    runningDedupe ||
                    Boolean(activeDedupeJob) ||
                    dedupeWriteBlocked ||
                    !dedupeReport ||
                    !dedupeReport.dry_run
                  }
                  title={
                    activeDedupeJob
                      ? '当前网盘已有正在运行的一键整合任务，请在顶部进度条查看或停止'
                      : dedupeWriteBlocked
                      ? writeSourceDesc
                      : !dedupeReport || !dedupeReport.dry_run
                      ? '请先点击「生成预览 (Dry-Run)」确认方案后再执行'
                      : '在后台异步执行真实云端整合'
                  }
                  onClick={() => runDedupeAction(false)}
                  className={btnPrimaryCls}
                >
                  <Play className="h-3.5 w-3.5" />
                  {activeDedupeJob
                    ? '后台执行中'
                    : runningDedupe
                    ? '启动中...'
                    : '确认执行整合'}
                </button>
              </div>
            </div>
          }
        >
          <div className="space-y-3">
            {activeDedupeJob && (
              <div className="rounded-lg border border-blue-200 dark:border-blue-900/70 bg-blue-50/70 dark:bg-blue-950/30 p-3 flex flex-wrap items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-2 min-w-0">
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-600 dark:text-blue-400 shrink-0" />
                  <div className="min-w-0">
                    <div className="font-medium text-blue-900 dark:text-blue-200 truncate">
                      {activeDedupeJob.phase || '正在后台执行一键整合去重...'}
                    </div>
                    <div className="text-[11px] text-blue-700/80 dark:text-blue-300/80">
                      任务在后台独立运行，关闭本弹窗不会中断任务（
                      {dedupeJobPct !== null
                        ? `进度 ${dedupeJobPct}% · ${activeDedupeJob.processed}/${activeDedupeJob.total}`
                        : `已处理 ${activeDedupeJob.processed}`}
                      ）
                    </div>
                  </div>
                </div>
                {activeDedupeJob.state !== 'cancelling' && (
                  <button
                    type="button"
                    onClick={() => void controlDriveJob(activeDedupeJob, 'cancel')}
                    className="inline-flex items-center gap-1 rounded border border-rose-200 dark:border-rose-900/70 bg-white dark:bg-zinc-900 px-2 py-1 text-[11px] font-medium text-rose-600 dark:text-rose-400 hover:bg-rose-50 dark:hover:bg-rose-950/50 transition-colors shrink-0"
                  >
                    <Square className="h-2.5 w-2.5" /> 停止任务
                  </button>
                )}
              </div>
            )}
            <FormRow
              label="限定目录前缀（可选）"
              tip="留空整理整盘；可填子目录如 /pilipili/动漫 或 /_strmflow_e2e_test，仅整理该目录及内部文件"
            >
              <FieldInput
                value={dedupeOpts.path_prefix}
                onChange={(e) => {
                  setDedupeReport(null);
                  setDedupeOpts({ ...dedupeOpts, path_prefix: e.target.value });
                }}
                placeholder="留空 = 整理整个网盘"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/60 dark:bg-zinc-900/50 p-3">
              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-xs font-medium text-slate-800 dark:text-zinc-200">
                    合并同名文件夹
                  </div>
                  <div className="text-[11px] text-slate-500">
                    将同名目录内容合并到同一文件夹，多余空目录移入回收站
                  </div>
                </div>
                <Switch
                  checked={dedupeOpts.merge_duplicate_dirs}
                  ariaLabel="合并同名文件夹"
                  onChange={(v) => {
                    setDedupeReport(null);
                    setDedupeOpts({ ...dedupeOpts, merge_duplicate_dirs: v });
                  }}
                />
              </div>

              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-xs font-medium text-slate-800 dark:text-zinc-200">
                    清理重复文件
                  </div>
                  <div className="text-[11px] text-slate-500">
                    大小与 MD5 一致时保留最新一份，其余移入回收站
                  </div>
                </div>
                <Switch
                  checked={dedupeOpts.dedupe_identical_files}
                  ariaLabel="清理重复文件"
                  onChange={(v) => {
                    setDedupeReport(null);
                    setDedupeOpts({ ...dedupeOpts, dedupe_identical_files: v });
                  }}
                />
              </div>

              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-xs font-medium text-slate-800 dark:text-zinc-200">
                    清理 0 字节文件
                  </div>
                  <div className="text-[11px] text-slate-500">
                    自动跳过 Google Docs 和快捷方式
                  </div>
                </div>
                <Switch
                  checked={dedupeOpts.clean_zero_byte_files}
                  ariaLabel="清理 0 字节文件"
                  onChange={(v) => {
                    setDedupeReport(null);
                    setDedupeOpts({ ...dedupeOpts, clean_zero_byte_files: v });
                  }}
                />
              </div>

              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-xs font-medium text-slate-800 dark:text-zinc-200">
                    清理空文件夹
                  </div>
                  <div className="text-[11px] text-slate-500">
                    移入回收站前会通过只读 SA 池再次确认云端目录为空
                  </div>
                </div>
                <Switch
                  checked={dedupeOpts.clean_empty_dirs}
                  ariaLabel="清理空文件夹"
                  onChange={(v) => {
                    setDedupeReport(null);
                    setDedupeOpts({ ...dedupeOpts, clean_empty_dirs: v });
                  }}
                />
              </div>
            </div>

            <FormRow
              label="同名但内容/大小不同文件的处理方式"
              tip="所有策略均会先排除 0B 残缺空文件，再对正常非空文件执行保留规则"
             group>
              <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
                {(
                  [
                    {
                      value: 'smart_by_type' as SizeMismatchPolicy,
                      title: '按类型智能保留（推荐）',
                      desc: 'NFO/海报/字幕留最新且正常(非0B)，视频留体积最大',
                    },
                    {
                      value: 'keep_newest_valid' as SizeMismatchPolicy,
                      title: '保留最新且正常（非 0B）',
                      desc: '排除 0B 后按修改时间最新保留，同时间取体积较大',
                    },
                    {
                      value: 'keep_largest' as SizeMismatchPolicy,
                      title: '保留最大份',
                      desc: '保留体积最大的一份，其余移入回收站',
                    },
                    {
                      value: 'rename_keep_all' as SizeMismatchPolicy,
                      title: '改名全部保留',
                      desc: '最大份保持原名，其余自动重命名共存',
                    },
                    {
                      value: 'skip' as SizeMismatchPolicy,
                      title: '跳过，暂不处理',
                      desc: '不做修改，仅在结果中列出时间与体积差异',
                    },
                  ] as const
                ).map((opt) => {
                  const active = dedupeOpts.size_mismatch_policy === opt.value;
                  return (
                    <button
                      key={opt.value}
                      type="button"
                      onClick={() => {
                        setDedupeReport(null);
                        setDedupeOpts({ ...dedupeOpts, size_mismatch_policy: opt.value });
                      }}
                      className={`text-left rounded-lg border px-3 py-2 transition-colors ${
                        active
                          ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/40'
                          : 'border-slate-200 dark:border-zinc-800 hover:border-slate-300'
                      }`}
                    >
                      <div className="text-xs font-semibold text-slate-900 dark:text-zinc-100">
                        {opt.title}
                      </div>
                      <div className="mt-0.5 text-[11px] text-slate-500">{opt.desc}</div>
                    </button>
                  );
                })}
              </div>
            </FormRow>

            <FormRow
              label="写入流载体与流数"
              tip="云端回收/搬移/改名需要共享盘「内容管理员」或「管理员」权限且未开启本地只读锁；单可写号推荐上限 6 流（自动 4 流），多可写号池推荐上限 12 流（自动 6～8 流）"
             group>
              {(() => {
                const effN = Math.max(1, effectiveWritableCount);
                const recWriteCap = recommendedCloudWriteStreamCap(effN);
                const hardWriteCap = hardCloudWriteStreamCap(effN);
                const autoWrite = autoCloudWriteStreams(effN);
                const allowOver = Boolean(dedupeOpts.allow_over_cap);
                const effWriteCap = allowOver ? hardWriteCap : recWriteCap;
                const manualVal = dedupeOpts.concurrency ?? 0;
                return (
                  <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/60 dark:bg-zinc-900/50 p-2.5 space-y-2">
                    <div className="grid grid-cols-1 sm:grid-cols-[1fr_auto] gap-2 items-center">
                      <select
                        value={dedupeOpts.write_pool_id || ''}
                        onChange={(e) => {
                          setDedupeReport(null);
                          setDedupeOpts({ ...dedupeOpts, write_pool_id: e.target.value });
                        }}
                        className={selectCls}
                      >
                        <option value="">
                          自动选择（优先绑定池内可写内容管理员，否则主账号）
                        </option>
                        {pools.map((p) => {
                          const s = summarizePool(p);
                          return (
                            <option key={p.id} value={p.id}>
                              {p.name}（可写 {s.writableReady} / 内容管理员 {s.contentMgrs} / 查看者{' '}
                              {s.viewers} / 共 {s.total} 号）
                            </option>
                          );
                        })}
                      </select>
                      <div className="flex items-center gap-1.5">
                        <span className="text-[11px] text-slate-500 whitespace-nowrap">写入流</span>
                        <input
                          type="number"
                          min={0}
                          max={effWriteCap}
                          value={manualVal}
                          onChange={(e) =>
                            setDedupeOpts({
                              ...dedupeOpts,
                              concurrency: Math.max(0, Number(e.target.value) || 0),
                            })
                          }
                          title={`0 = 自动（当前自动 ${autoWrite} 流）；推荐上限 ${recWriteCap} 流`}
                          className={`${inputCls} w-20 font-mono text-xs`}
                        />
                      </div>
                    </div>
                    <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                      <span
                        className={
                          dedupeWriteBlocked
                            ? 'text-amber-700 dark:text-amber-300 font-medium'
                            : 'text-emerald-700 dark:text-emerald-300'
                        }
                      >
                        {writeSourceDesc}
                      </span>
                      <span className="text-slate-400">
                        填 0 = 自动 {autoWrite} 流 · 推荐上限 {recWriteCap} 流（{formatPerAccountLoad(manualVal > 0 ? Math.min(manualVal, effWriteCap) : autoWrite, effN)}）
                      </span>
                    </div>
                    <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                      <label className="inline-flex items-center gap-1.5 cursor-pointer select-none text-slate-600 dark:text-zinc-300">
                        <input
                          type="checkbox"
                          checked={allowOver}
                          onChange={(e) =>
                            setDedupeOpts({ ...dedupeOpts, allow_over_cap: e.target.checked })
                          }
                          className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                        />
                        允许超过推荐上限（最高 {hardWriteCap} 流）
                      </label>
                    </div>
                    {(allowOver || manualVal > recWriteCap) && (
                      <div className="text-[11px] text-amber-700 dark:text-amber-300">
                        提示：实测 Google 共享盘写锁上限约 7.5 次/s（对应约 12 写入流），高于推荐上限 {recWriteCap} 流后收益极小且更易触发写冲突或退避。
                      </div>
                    )}
                  </div>
                );
              })()}
            </FormRow>

            {dedupeReport && (
              <div className="space-y-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-3">
                <div className="flex items-center justify-between text-xs">
                  <span className="font-semibold text-slate-900 dark:text-zinc-100">
                    {dedupeReport.dry_run ? '预览演练报告 (Dry-Run)' : '真实执行结果报告'}
                  </span>
                  <span className="font-mono text-[11px] text-slate-400">
                    耗时 {dedupeReport.duration_ms}ms · 剩余重名组 {dedupeReport.remaining_duplicate_groups}
                  </span>
                </div>

                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
                  <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
                    <div className="text-[11px] text-slate-500">合并目录 / 移子项</div>
                    <div className="font-mono font-semibold text-blue-600">
                      {dedupeReport.dirs_merged} / {dedupeReport.children_moved}
                    </div>
                  </div>
                  <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
                    <div className="text-[11px] text-slate-500">回收重复目录 / 一致文件</div>
                    <div className="font-mono font-semibold text-emerald-600">
                      {dedupeReport.duplicate_dirs_trashed} / {dedupeReport.identical_files_trashed}
                    </div>
                  </div>
                  <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
                    <div className="text-[11px] text-slate-500">差异冲突 (回收/改名/跳过)</div>
                    <div className="font-mono font-semibold text-rose-600">
                      {dedupeReport.mismatch_files_trashed} / {dedupeReport.mismatch_files_renamed} /{' '}
                      {dedupeReport.mismatch_groups_skipped}
                    </div>
                  </div>
                  <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
                    <div className="text-[11px] text-slate-500">回收 0B文件 / 空目录</div>
                    <div className="font-mono font-semibold text-amber-600">
                      {dedupeReport.zero_byte_files_trashed} / {dedupeReport.empty_dirs_trashed}
                    </div>
                  </div>
                </div>

                {dedupeReport.errors.length > 0 && (
                  <div className="rounded border border-rose-200 dark:border-rose-900 bg-rose-50 dark:bg-rose-950/40 p-2 text-[11px] text-rose-700 dark:text-rose-300 space-y-1 max-h-28 overflow-y-auto">
                    {dedupeReport.errors.map((err, idx) => (
                      <div key={idx}>• {err}</div>
                    ))}
                  </div>
                )}

                <div className="max-h-56 overflow-y-auto rounded border border-slate-200 dark:border-zinc-800">
                  {dedupeReport.actions.length === 0 ? (
                    <div className="py-6 text-center text-xs text-slate-400">
                      当前范围和选项下无需执行任何整合操作
                    </div>
                  ) : (
                    <table className="w-full border-collapse text-xs">
                      <tbody>
                        {dedupeReport.actions.map((act, idx) => {
                          const tagMap: Record<string, { label: string; cls: string }> = {
                            merge_dir: { label: '合并目录', cls: 'bg-blue-50 text-blue-700' },
                            move_child: { label: '移动子项', cls: 'bg-sky-50 text-sky-700' },
                            trash_dup_dir: { label: '回收空壳', cls: 'bg-indigo-50 text-indigo-700' },
                            trash_identical_file: {
                              label: '去重文件',
                              cls: 'bg-emerald-50 text-emerald-700',
                            },
                            trash_older_file: {
                              label: '回收旧份',
                              cls: 'bg-rose-50 text-rose-700',
                            },
                            trash_smaller_file: {
                              label: '回收小份',
                              cls: 'bg-rose-50 text-rose-700',
                            },
                            rename_conflict_file: {
                              label: '改名共存',
                              cls: 'bg-purple-50 text-purple-700',
                            },
                            skip_mismatch: {
                              label: '冲突跳过',
                              cls: 'bg-amber-50 text-amber-700',
                            },
                            trash_zero_file: {
                              label: '清理0B',
                              cls: 'bg-orange-50 text-orange-700',
                            },
                            trash_empty_dir: {
                              label: '清理空目录',
                              cls: 'bg-slate-100 text-slate-700',
                            },
                          };
                          const t = tagMap[act.kind] || {
                            label: act.kind,
                            cls: 'bg-slate-100 text-slate-700',
                          };
                          return (
                            <tr
                              key={idx}
                              className="border-b border-slate-100 dark:border-zinc-800 last:border-b-0"
                            >
                              <td className="px-2 py-1.5 whitespace-nowrap">
                                <span className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${t.cls}`}>
                                  {t.label}
                                </span>
                              </td>
                              <td className="px-2 py-1.5 font-mono text-[11px] text-slate-700 dark:text-zinc-200 break-all">
                                {act.path}
                              </td>
                              <td className="px-2 py-1.5 text-[11px] text-slate-500">
                                {act.detail}
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  )}
                </div>
              </div>
            )}
          </div>
        </Modal>
        );
      })()}
    </div>
  );
}
