import { useEffect, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  AlertTriangle,
  ChevronDown,
  ChevronRight,
  Copy,
  Edit3,
  ExternalLink,
  Folder,
  FolderPlus,
  Loader2,
  Plus,
  Square,
  Trash2,
} from 'lucide-react';
import type {
  AccountPool,
  ActiveJob,
  AppConfig,
  CloudLinkType,
  CloudNode,
  DriveRecord,
  DuplicateStrmConflict,
  DuplicateStrmPolicy,
  GoogleAccount,
  MetaConflictPolicy,
  MetaDownloadSource,
  MetaLocalOnlyPolicy,
  StrmMode,
  SyncExecutionStats,
  SyncTask,
  SyncTriggerMode,
  TaskFolderMapping,
} from '../types';
import { api } from '../api';
import {
  autoCloudWriteStreams,
  autoMetaDownloadStreams,
  formatPerAccountLoad,
  hardCloudWriteStreamCap,
  hardMetaDownloadStreamCap,
  recommendedCloudWriteStreamCap,
  recommendedMetaDownloadStreamCap,
  resolveCarrierSummary,
} from '../utils/streamCalibration';
import {
  FieldInput,
  FieldSelect,
  FilterSelect,
  FormRow,
  Modal,
  Panel,
  SearchField,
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

export function createEmptyTask(
  config: AppConfig,
  driveId = '',
  presetMappings: TaskFolderMapping[] = []
): SyncTask {
  const defs = config.strm_defaults;
  const firstPath = presetMappings[0]?.cloud_path || '/';
  return {
    id: '',
    name:
      presetMappings.length === 1
        ? presetMappings[0].strm_sub_dir || '同步任务'
        : presetMappings.length > 1
        ? `多目录同步 (${presetMappings.length})`
        : '新建同步任务',
    enabled: true,
    drive_id: driveId,
    cloud_monitor_path: firstPath,
    cloud_monitor_folder_id: presetMappings[0]?.cloud_folder_id || '',
    local_mount_root: '',
    strm_output_dir: defs?.default_strm_output_root || './strm_output',
    folder_mappings: presetMappings,
    mount_check_group_id: '',
    realtime_webhook_enabled: true,
    poll_interval_seconds: 300,
    full_sync_interval_hours: 0,
    num_threads: 0, // 0 = 自动适配（按载体规模与项目数计算元数据下载流）
    meta_download_cap: 0,
    meta_upload_streams: 0, // 0 = 自动适配（按可写载体计算元数据上传流）
    meta_upload_cap: 0,
    strm_mode: defs?.default_strm_mode || 'cloud',
    cloud_link_type: defs?.default_cloud_link_type || 'cd2',
    cloud_base_url: defs?.default_cloud_base_url || 'http://127.0.0.1:19798',
    cloud_url_suffix: defs?.default_cloud_url_suffix || '',
    strm_strip_prefix: '',
    strm_exts:
      defs?.default_strm_exts ||
      '.mkv;.mp4;.avi;.ts;.m2ts;.iso;.mov;.wmv;.flv;.rmvb;.webm',
    min_video_size_mb: defs?.default_min_video_size_mb ?? 10,
    exclude_keywords: defs?.default_exclude_keywords ?? 'sample;预告;@eaDir',
    skip_bdmv_fragments: true,
    force_overwrite_strm: false,
    download_missing_meta: true,
    meta_download_source: 'drive_api',
    meta_exts:
      defs?.default_meta_exts ||
      '.nfo;.jpg;.jpeg;.png;.webp;.tbn;.svg;.ass;.srt;.ssa;.sup',
    conflict_policy: 'keep_local',
    local_only_policy: 'keep_local',
    upload_meta_whitelist:
      defs?.default_upload_whitelist || '.nfo;.jpg;.jpeg;.png;.svg;.ass;.srt;.sup',
    enable_paired_orphan_gc: true,
    protect_subtitles_on_delete: false,
    clean_empty_folders: true,
    direct_folder_delete_fastpath: true,
    circuit_breaker_enabled: true,
    max_delete_count: 200,
    max_delete_ratio: 0.15,
    last_run_at: null,
    last_status: '未运行',
  };
}

function countWritableAccountsForDrive(
  drv: DriveRecord | undefined,
  pools: AccountPool[],
  accounts: GoogleAccount[]
): number {
  if (!drv) return 1;
  const boundPool = drv.pool_id ? pools.find((p) => p.id === drv.pool_id) : undefined;
  if (boundPool) {
    const writableInPool = boundPool.account_ids
      .map((id) => accounts.find((a) => a.id === id))
      .filter((a): a is GoogleAccount => Boolean(a && a.enabled && !a.read_only_lock)).length;
    if (writableInPool > 0) return writableInPool;
  }
  const primary = accounts.find((a) => a.id === drv.account_id);
  return primary && primary.enabled && !primary.read_only_lock ? 1 : 0;
}

function previewStrmLine(task: SyncTask): string {
  const sample = 'Show/Season 1/S01E01.mkv';
  const m0 = task.folder_mappings?.[0];
  const cloudDir = m0?.cloud_path || task.cloud_monitor_path || '/';
  if (task.strm_mode === 'local') {
    const root = (m0?.local_mount_path || task.local_mount_root || '/mnt/rclone/gd').replace(
      /\/+$/,
      ''
    );
    return `${root}/${sample}`;
  }
  const base = (task.cloud_base_url || 'http://127.0.0.1:19798').replace(/\/+$/, '');
  const full = `${cloudDir === '/' ? '' : cloudDir.replace(/\/+$/, '')}/${sample}`;
  const enc = full
    .split('/')
    .map((s) => encodeURIComponent(s))
    .join('/');
  if (task.cloud_link_type === 'cd2') {
    return `${base}/static/${base.replace('://', '/')}/False/${encodeURIComponent(full)}`;
  }
  if (task.cloud_link_type === 'alist') {
    return `${base}/d${enc}${task.cloud_url_suffix}`;
  }
  return `${base}${enc}${task.cloud_url_suffix}`;
}

type TaskEditTab = 'dirs' | 'schedule' | 'strm' | 'filter' | 'meta' | 'clean';

export function TasksPanel({
  tasks,
  drives,
  pools = [],
  accounts = [],
  config,
  activeJobs,
  presetDraft,
  onClearPresetDraft,
  onOpenDriveDuplicates,
  onRefreshAll,
  onTriggerJobPoll,
  notify,
}: {
  tasks: SyncTask[];
  drives: DriveRecord[];
  pools?: AccountPool[];
  accounts?: GoogleAccount[];
  config: AppConfig;
  activeJobs: ActiveJob[];
  presetDraft: SyncTask | null;
  onClearPresetDraft: () => void;
  onOpenDriveDuplicates: (driveId: string) => void;
  onRefreshAll: () => Promise<void>;
  onTriggerJobPoll: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [kw, setKw] = useState('');
  const [statusFilter, setStatusFilter] = useState<'all' | 'on' | 'off'>('all');
  const [driveFilter, setDriveFilter] = useState('');
  const [editing, setEditing] = useState<SyncTask | null>(null);
  const [editTab, setEditTab] = useState<TaskEditTab>('dirs');
  const [runningTaskId, setRunningTaskId] = useState('');
  const [runningLabel, setRunningLabel] = useState('');
  const [dryRunMenu, setDryRunMenu] = useState<{
    task: SyncTask;
    top: number;
    left: number;
  } | null>(null);
  const [report, setReport] = useState<SyncExecutionStats | null>(null);
  const [reportCtx, setReportCtx] = useState<{
    task: SyncTask;
    mode: SyncTriggerMode;
    dryRun: boolean;
  } | null>(null);

  const [showPicker, setShowPicker] = useState(false);
  const [pickerPath, setPickerPath] = useState('/');
  const [pickerCrumbs, setPickerCrumbs] = useState<{ id: string; name: string }[]>([]);
  const [pickerDirs, setPickerDirs] = useState<CloudNode[]>([]);
  const [checkedDirs, setCheckedDirs] = useState<Record<string, TaskFolderMapping>>({});

  useEffect(() => {
    if (presetDraft) {
      setEditing(presetDraft);
      setEditTab('dirs');
      onClearPresetDraft();
    }
  }, [presetDraft, onClearPresetDraft]);

  const openDirPicker = async (driveId: string, parentId = '', label = '') => {
    if (!driveId) return;
    const drv = drives.find((d) => d.drive_id === driveId);
    try {
      const pid = parentId || driveId;
      const res = await api.browseTree(driveId, pid);
      setPickerPath(res.current_path);
      setPickerDirs(res.items.filter((i) => i.is_dir));
      if (!parentId || parentId === driveId) {
        setPickerCrumbs([{ id: driveId, name: drv?.drive_name || driveId }]);
      } else if (label) {
        setPickerCrumbs((prev) => {
          const idx = prev.findIndex((b) => b.id === parentId);
          return idx >= 0 ? prev.slice(0, idx + 1) : [...prev, { id: parentId, name: label }];
        });
      }
      setShowPicker(true);
    } catch (e: any) {
      notify('error', e.message);
    }
  };

  const getEffectiveMappings = (t: SyncTask): TaskFolderMapping[] => {
    if (t.folder_mappings && t.folder_mappings.length > 0) {
      return t.folder_mappings;
    }
    return [
      {
        cloud_path: t.cloud_monitor_path || '/',
        cloud_folder_id: t.cloud_monitor_folder_id || '',
        strm_sub_dir: '',
        local_mount_path: t.local_mount_root || '',
      },
    ];
  };

  const setMappingsOnEditing = (next: TaskFolderMapping[]) => {
    if (!editing) return;
    setEditing({
      ...editing,
      folder_mappings: next,
      cloud_monitor_path: next[0]?.cloud_path || '/',
      cloud_monitor_folder_id: next[0]?.cloud_folder_id || '',
    });
  };

  const runTask = async (
    task: SyncTask,
    mode: SyncTriggerMode,
    dryRun: boolean,
    duplicatePolicy: DuplicateStrmPolicy = 'skip'
  ) => {
    const modeName =
      mode === 'full_local'
        ? '本地挂载扫描'
        : mode === 'incremental_api'
        ? '增量同步'
        : duplicatePolicy === 'force_generate'
        ? '树同步（强制生成重名项）'
        : '按目录树同步';
    const label = dryRun ? `演练 · ${modeName}` : modeName;
    setDryRunMenu(null);
    setRunningTaskId(task.id);
    setRunningLabel(label);
    notify('info', `已启动「${task.name}」${label}，可在顶部状态栏或日志中心查看实时进度`);
    setTimeout(onTriggerJobPoll, 250);
    try {
      const rep = await api.runTask(task.id, mode, false, dryRun, duplicatePolicy);
      setReport(rep);
      setReportCtx({ task, mode, dryRun });
      const skipSuffix =
        (rep.duplicate_conflicts_skipped ?? 0) > 0
          ? `，跳过重名冲突 ${rep.duplicate_conflicts_skipped}`
          : '';
      notify(
        (rep.duplicate_conflicts_skipped ?? 0) > 0 ? 'info' : 'success',
        `${task.name}: +${rep.strm_created} / -${rep.strm_deleted}${skipSuffix} (${rep.duration_ms}ms)`
      );
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setRunningTaskId('');
      setRunningLabel('');
      onTriggerJobPoll();
    }
  };

  const saveEditing = async () => {
    if (!editing) return;
    if (!editing.name.trim() || !editing.strm_output_dir.trim()) {
      notify('error', '请填写任务名称与输出根目录');
      return;
    }
    try {
      if (editing.id) await api.updateTask(editing.id, editing);
      else await api.createTask(editing);
      setEditing(null);
      notify('success', '同步任务已保存');
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message);
    }
  };

  const filtered = tasks.filter((t) => {
    if (statusFilter === 'on' && !t.enabled) return false;
    if (statusFilter === 'off' && t.enabled) return false;
    if (driveFilter && t.drive_id !== driveFilter) return false;
    if (
      kw.trim() &&
      !t.name.toLowerCase().includes(kw.toLowerCase()) &&
      !t.strm_output_dir.toLowerCase().includes(kw.toLowerCase())
    ) {
      return false;
    }
    return true;
  });

  return (
    <div className="space-y-4">
      <Toolbar
        left={
          <>
            <div className="inline-flex rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-0.5 text-xs">
              {[
                { k: 'all' as const, label: `全部 (${tasks.length})` },
                {
                  k: 'on' as const,
                  label: `启用 (${tasks.filter((x) => x.enabled).length})`,
                },
                {
                  k: 'off' as const,
                  label: `停用 (${tasks.filter((x) => !x.enabled).length})`,
                },
              ].map((s) => (
                <button
                  key={s.k}
                  type="button"
                  onClick={() => setStatusFilter(s.k)}
                  className={`rounded px-2.5 py-1 font-medium transition-colors ${
                    statusFilter === s.k
                      ? 'bg-blue-600 text-white'
                      : 'text-slate-600 dark:text-zinc-400 hover:text-slate-900'
                  }`}
                >
                  {s.label}
                </button>
              ))}
            </div>

            <FilterSelect
              label="按网盘筛选"
              value={driveFilter}
              onChange={(e) => setDriveFilter(e.target.value)}
              className={`${selectInlineCls} w-40`}
            >
              <option value="">全部网盘</option>
              {drives.map((d) => (
                <option key={d.drive_id} value={d.drive_id}>
                  {d.drive_name}
                </option>
              ))}
            </FilterSelect>

            <SearchField
              value={kw}
              onChange={setKw}
              label="搜索任务名或输出路径"
              placeholder="搜索任务名或输出路径..."
              className="w-56"
            />
          </>
        }
        right={
          <button
            type="button"
            onClick={() => {
              setEditing(createEmptyTask(config, drives[0]?.drive_id || ''));
              setEditTab('dirs');
            }}
            className={btnPrimaryCls}
          >
            <Plus className="h-3.5 w-3.5" /> 新建任务
          </button>
        }
      />

      <Panel noPad>
        <div className="overflow-x-auto">
          <table className="w-full border-collapse">
            <thead>
              <tr>
                <th className={`${tableThCls} w-14`}>启用</th>
                <th className={tableThCls}>任务 / 源网盘</th>
                <th className={tableThCls}>目录映射 (源目录 ➔ 本地输出)</th>
                <th className={tableThCls}>模式 / 调度</th>
                <th className={tableThCls}>最近状态</th>
                <th className={stickyActionThCls}>操作</th>
              </tr>
            </thead>
            <tbody>
              {filtered.length === 0 ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-xs text-slate-400">
                    暂无匹配的同步任务
                  </td>
                </tr>
              ) : (
                filtered.map((t) => {
                  const drv = drives.find((d) => d.drive_id === t.drive_id);
                  const boundPool = drv?.pool_id
                    ? pools.find((p) => p.id === drv.pool_id)
                    : undefined;
                  const carrier = resolveCarrierSummary(
                    drv?.pool_id,
                    drv?.account_id,
                    pools,
                    accounts
                  );
                  const poolSize = carrier.accountCount;
                  const isLocalMeta = t.meta_download_source === 'local_mount';
                  const isAutoConc = !t.num_threads || t.num_threads <= 0;
                  const dlRecCap = recommendedMetaDownloadStreamCap(
                    carrier.accountCount,
                    carrier.projectCount
                  );
                  const effMetaConc = isAutoConc
                    ? autoMetaDownloadStreams(
                        carrier.accountCount,
                        carrier.projectCount,
                        isLocalMeta,
                        t.meta_download_cap || 0
                      )
                    : t.num_threads;
                  const mappings = getEffectiveMappings(t);
                  const shortStatus =
                    !t.last_status || t.last_status.includes('可点击')
                      ? '未运行'
                      : t.last_status;
                  const activeJob = activeJobs.find(
                    (j) =>
                      (j.kind === 'task_sync' && j.target_id === t.id) ||
                      (j.kind === 'drive_incremental' && t.drive_id && j.target_id === t.drive_id)
                  );
                  const isTaskBusy = Boolean(activeJob) || runningTaskId === t.id;
                  return (
                    <tr
                      key={t.id}
                      className="group/row hover:bg-slate-50 dark:hover:bg-zinc-800 transition-colors"
                    >
                      <td className={tableTdCls}>
                        <Switch
                          checked={t.enabled}
                          ariaLabel={`启用任务 ${t.name}`}
                          onChange={async (v) => {
                            await api.updateTask(t.id, { ...t, enabled: v });
                            await onRefreshAll();
                          }}
                        />
                      </td>
                      <td className={`${tableTdCls} whitespace-nowrap`}>
                        <div className="font-semibold text-slate-900 dark:text-zinc-100">
                          {t.name}
                        </div>
                        <div className="mt-0.5 text-xs text-slate-500 dark:text-zinc-400">
                          {drv?.drive_name || (t.drive_id ? t.drive_id : '纯本地挂载目录')}
                        </div>
                        {t.drive_id && (
                          <div className="mt-1 flex flex-wrap items-center gap-1">
                            {boundPool ? (
                              <span
                                title={`已自动继承网盘绑定的号池「${boundPool.name}」（${poolSize} 账号）`}
                                className="inline-flex items-center rounded bg-indigo-50 dark:bg-indigo-950/60 border border-indigo-200/80 dark:border-indigo-800/70 px-1.5 py-0.5 text-[10px] font-medium text-indigo-700 dark:text-indigo-300"
                              >
                                {boundPool.name} ({poolSize})
                              </span>
                            ) : (
                              <span className="inline-flex items-center rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-slate-500 dark:text-zinc-400">
                                单主账号
                              </span>
                            )}
                            {t.download_missing_meta ? (
                              <span
                                title={
                                  isAutoConc
                                    ? `元数据下载流自动适配：${
                                        isLocalMeta
                                          ? '本地挂载模式温和 4 流'
                                          : `Drive API 当前自动 ${effMetaConc} 流（推荐上限 ${dlRecCap} 流 · 均摊 ${formatPerAccountLoad(effMetaConc, carrier.accountCount)}）`
                                      }`
                                    : `元数据下载流手动指定为 ${effMetaConc} 流（推荐上限 ${dlRecCap} 流）`
                                }
                                className={`inline-flex items-center rounded border px-1.5 py-0.5 text-[10px] font-medium ${
                                  isAutoConc
                                    ? 'bg-emerald-50 dark:bg-emerald-950/50 border-emerald-200/80 dark:border-emerald-800/70 text-emerald-700 dark:text-emerald-300'
                                    : 'bg-slate-50 dark:bg-zinc-900 border-slate-200 dark:border-zinc-700 text-slate-600 dark:text-zinc-300'
                                }`}
                              >
                                下载 {isAutoConc ? `自动 ${effMetaConc}流` : `手动 ${effMetaConc}流`}
                              </span>
                            ) : (
                              <span className="inline-flex items-center rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-slate-400">
                                仅 STRM
                              </span>
                            )}
                          </div>
                        )}
                      </td>
                      <td className={`${tableTdCls} max-w-md`}>
                        <div className="flex flex-wrap gap-1">
                          {mappings.slice(0, 2).map((m, idx) => (
                            <span
                              key={idx}
                              className="inline-flex items-center rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 px-1.5 py-0.5 font-mono text-xs text-slate-700 dark:text-zinc-300 max-w-xs truncate"
                            >
                              {m.cloud_path || '/'}
                              {m.strm_sub_dir ? ` ➔ ${m.strm_sub_dir}` : ''}
                            </span>
                          ))}
                          {mappings.length > 2 && (
                            <span className="rounded bg-blue-50 dark:bg-blue-950/60 px-1.5 py-0.5 text-xs text-blue-600 dark:text-blue-400">
                              +{mappings.length - 2}
                            </span>
                          )}
                        </div>
                        <div
                          title={t.strm_output_dir}
                          className="mt-1 font-mono text-[11px] text-slate-400 dark:text-zinc-500 truncate max-w-sm"
                        >
                          输出: {t.strm_output_dir}
                        </div>
                      </td>
                      <td className={`${tableTdCls} whitespace-nowrap`}>
                        <div className="text-xs font-medium text-slate-700 dark:text-zinc-200">
                          {t.strm_mode === 'local'
                            ? '本地路径'
                            : `${t.cloud_link_type.toUpperCase()} 直链`}
                        </div>
                        <div className="mt-0.5 text-[11px] text-slate-400">
                          {[
                            t.realtime_webhook_enabled && 'Webhook',
                            t.poll_interval_seconds > 0 && `${t.poll_interval_seconds}s轮询`,
                          ]
                            .filter(Boolean)
                            .join(' + ') || '手动触发'}
                        </div>
                      </td>
                      <td className={`${tableTdCls} whitespace-nowrap`}>
                        {isTaskBusy ? (
                          <div className="inline-flex items-center gap-1.5">
                            <div className="inline-flex items-center gap-1.5 rounded-md border border-blue-200 dark:border-blue-800 bg-blue-50 dark:bg-blue-950/50 px-2 py-1 text-xs text-blue-700 dark:text-blue-300">
                              <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />
                              <div className="max-w-[180px] truncate">
                                <span className="font-semibold">
                                  {activeJob?.state === 'cancelling'
                                    ? '停止中'
                                    : activeJob?.action_label || runningLabel || '执行中'}
                                </span>
                                {activeJob?.phase ? ` · ${activeJob.phase}` : '...'}
                              </div>
                            </div>
                            {activeJob?.can_cancel && activeJob.state !== 'cancelling' && (
                              <button
                                type="button"
                                onClick={async () => {
                                  if (
                                    !confirm(
                                      `确认停止任务「${t.name}」吗？\n\n已生成的 STRM 会保留，并跳过孤儿清理。`
                                    )
                                  ) {
                                    return;
                                  }
                                  try {
                                    await api.cancelJob(activeJob.id);
                                    notify('info', `正在安全停止「${t.name}」...`);
                                    onTriggerJobPoll();
                                  } catch (e: any) {
                                    notify('error', e.message);
                                  }
                                }}
                                className="inline-flex items-center gap-1 rounded border border-red-200 dark:border-red-800 bg-white dark:bg-zinc-900 px-2 py-1 text-xs font-medium text-red-600 dark:text-red-300 hover:bg-red-50 dark:hover:bg-red-950/50 transition-colors"
                              >
                                <Square className="h-3 w-3" /> 停止
                              </button>
                            )}
                          </div>
                        ) : (
                          <>
                            <div className="font-mono text-xs text-slate-600 dark:text-zinc-300 max-w-[180px] truncate">
                              {shortStatus}
                            </div>
                            {t.last_run_at && (
                              <div className="mt-0.5 font-mono text-[11px] text-slate-400">
                                {new Date(t.last_run_at).toLocaleString()}
                              </div>
                            )}
                          </>
                        )}
                      </td>
                      <td className={stickyActionTdCls}>
                        <div className="inline-flex items-center gap-1.5">
                          {t.drive_id && (
                            <>
                              <button
                                type="button"
                                title="按本地 SQLite 目录树快照对账同步，不重新拉取 Google Drive"
                                disabled={isTaskBusy}
                                onClick={() => runTask(t, 'full_tree', false)}
                                className={btnGhostCls}
                              >
                                树同步
                              </button>
                              <button
                                type="button"
                                title="仅拉取网盘最新变更并增量同步"
                                disabled={isTaskBusy}
                                onClick={() => runTask(t, 'incremental_api', false)}
                                className={btnGhostCls}
                              >
                                增量
                              </button>
                            </>
                          )}
                          {t.local_mount_root && (
                            <button
                              type="button"
                              title="直接遍历本地 Rclone 挂载目录执行对账"
                              disabled={isTaskBusy}
                              onClick={() => runTask(t, 'full_local', false)}
                              className={btnGhostCls}
                            >
                              扫本地
                            </button>
                          )}
                          <button
                            type="button"
                            disabled={isTaskBusy}
                            onClick={(e) => {
                              if (dryRunMenu?.task.id === t.id) {
                                setDryRunMenu(null);
                                return;
                              }
                              const rect = e.currentTarget.getBoundingClientRect();
                              const menuW = 164;
                              const left = Math.max(8, Math.min(window.innerWidth - menuW - 8, rect.right - menuW));
                              const top = Math.min(window.innerHeight - 130, rect.bottom + 4);
                              setDryRunMenu({ task: t, top, left });
                            }}
                            className={btnGhostCls}
                          >
                            演练 <ChevronDown className="h-3 w-3" />
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              const cloned = structuredClone(t);
                              if (!cloned.folder_mappings || cloned.folder_mappings.length === 0) {
                                cloned.folder_mappings = getEffectiveMappings(cloned);
                              }
                              setEditing(cloned);
                              setEditTab('dirs');
                            }}
                            className={btnGhostCls}
                          >
                            <Edit3 className="h-3 w-3" /> 编辑
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              const cloned = structuredClone(t);
                              cloned.id = '';
                              cloned.name = `${t.name}_copy`;
                              setEditing(cloned);
                              setEditTab('dirs');
                            }}
                            className={btnGhostCls}
                            title="克隆任务"
                          >
                            <Copy className="h-3 w-3" />
                          </button>
                          <button
                            type="button"
                            onClick={async () => {
                              if (!confirm(`确认删除任务「${t.name}」？`)) return;
                              await api.deleteTask(t.id);
                              await onRefreshAll();
                            }}
                            className={btnDangerCls}
                            title="删除任务"
                            aria-label={`删除任务 ${t.name}`}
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

      {/* 运行结果弹窗 */}
      {report && (() => {
        const dupConflicts: DuplicateStrmConflict[] = report.duplicate_conflicts || [];
        const dupSkippedCount = report.duplicate_conflicts_skipped ?? 0;
        const groupedConflicts = Object.values(
          dupConflicts.reduce<
            Record<
              string,
              {
                key: string;
                conflict_kind: string;
                conflict_target: string;
                duplicate_count: number;
                items: DuplicateStrmConflict[];
              }
            >
          >((acc, item) => {
            const key = `${item.conflict_kind}::${item.conflict_target}::${item.duplicate_count}`;
            if (!acc[key]) {
              acc[key] = {
                key,
                conflict_kind: item.conflict_kind,
                conflict_target: item.conflict_target,
                duplicate_count: item.duplicate_count,
                items: [],
              };
            }
            acc[key].items.push(item);
            return acc;
          }, {})
        );
        const taskForReport = reportCtx?.task || tasks.find((x) => x.id === report.task_id) || null;

        return (
          <Modal
            title={`运行结果 - ${report.task_name} (${report.dry_run ? '演练' : report.mode})`}
            widthCls={dupConflicts.length > 0 ? 'max-w-3xl' : 'max-w-2xl'}
            onClose={() => setReport(null)}
            footer={
              dupConflicts.length > 0 ? (
                <div className="flex flex-wrap items-center justify-between gap-2 w-full">
                  <div className="flex flex-wrap items-center gap-2">
                    {taskForReport?.drive_id && (
                      <button
                        type="button"
                        onClick={() => {
                          setReport(null);
                          onOpenDriveDuplicates(taskForReport.drive_id);
                        }}
                        className={btnPrimaryCls}
                      >
                        <ExternalLink className="h-3.5 w-3.5" /> 去合并同名文件夹（推荐）
                      </button>
                    )}
                    {dupSkippedCount > 0 && taskForReport && (
                      <button
                        type="button"
                        onClick={() => {
                          if (
                            !confirm(
                              `确认跳过警告，直接生成这 ${dupSkippedCount} 个 STRM 吗？\n\n同级存在重名文件夹或文件时，Rclone 本地挂载可能指向空目录，导致 Emby 无法播放。`
                            )
                          ) {
                            return;
                          }
                          setReport(null);
                          void runTask(taskForReport, 'full_tree', false, 'force_generate');
                        }}
                        className="inline-flex items-center justify-center gap-1.5 h-8 rounded-md border border-amber-300 dark:border-amber-700 bg-amber-50 dark:bg-amber-950/50 px-3 text-xs font-medium text-amber-800 dark:text-amber-200 hover:bg-amber-100 dark:hover:bg-amber-900/60 transition-colors"
                      >
                        忽视警告，强制生成 ({dupSkippedCount})
                      </button>
                    )}
                  </div>
                  <button
                    type="button"
                    onClick={() => setReport(null)}
                    className={btnSecondaryCls}
                  >
                    {dupSkippedCount > 0 ? '保持忽略这部分 STRM' : '关闭'}
                  </button>
                </div>
              ) : undefined
            }
          >
            <div className="space-y-3">
              <div
                className={`grid grid-cols-4 ${
                  dupSkippedCount > 0 ? 'sm:grid-cols-8' : 'sm:grid-cols-7'
                } gap-2 text-center`}
              >
                {[
                  { k: '新建', v: report.strm_created, warn: false },
                  { k: '更新', v: report.strm_updated, warn: false },
                  { k: '删除', v: report.strm_deleted, warn: false },
                  { k: '目录合并删', v: report.folders_fast_deleted, warn: false },
                  { k: '下载元数据', v: report.meta_downloaded, warn: false },
                  { k: '上传元数据', v: report.meta_uploaded, warn: false },
                  { k: '清理元数据', v: report.meta_deleted_or_gc, warn: false },
                  ...(dupSkippedCount > 0
                    ? [{ k: '跳过重名', v: dupSkippedCount, warn: true }]
                    : []),
                ].map((x, idx) => (
                  <div
                    key={idx}
                    className={`rounded border p-2 ${
                      x.warn
                        ? 'border-amber-300 dark:border-amber-700 bg-amber-50/70 dark:bg-amber-950/30'
                        : 'border-slate-200 dark:border-zinc-800'
                    }`}
                  >
                    <div
                      className={`text-[11px] ${
                        x.warn
                          ? 'text-amber-700 dark:text-amber-300 font-medium'
                          : 'text-slate-500'
                      }`}
                    >
                      {x.k}
                    </div>
                    <div
                      className={`font-mono text-sm font-semibold mt-0.5 ${
                        x.warn ? 'text-amber-800 dark:text-amber-200' : ''
                      }`}
                    >
                      {x.v}
                    </div>
                  </div>
                ))}
              </div>

              {dupConflicts.length > 0 && (
                <div className="rounded-lg border border-amber-300 dark:border-amber-800 bg-amber-50/80 dark:bg-amber-950/25 p-3.5 space-y-2.5">
                  <div className="flex items-start gap-2.5">
                    <AlertTriangle className="h-4 w-4 text-amber-600 dark:text-amber-400 shrink-0 mt-0.5" />
                    <div className="space-y-1 text-xs">
                      <div className="font-semibold text-amber-900 dark:text-amber-200">
                        {dupSkippedCount > 0
                          ? `发现 ${dupSkippedCount} 个 STRM 存在同名文件夹或同名文件冲突，已跳过生成`
                          : `已强制生成 ${dupConflicts.length} 个存在重名冲突的 STRM`}
                      </div>
                      <p className="text-amber-800/90 dark:text-amber-300/90 leading-relaxed">
                        网盘同级存在同名文件夹或同名文件时，Rclone 本地挂载只会显示其中一份，可能挂载到空目录导致 Emby 无法播放。建议先合并同名文件夹后再重新同步。
                      </p>
                    </div>
                  </div>

                  <div className="max-h-56 overflow-y-auto space-y-2 pr-0.5">
                    {groupedConflicts.map((g) => (
                      <div
                        key={g.key}
                        className="rounded-md border border-amber-200/90 dark:border-amber-800/70 bg-white dark:bg-zinc-900/90 p-2.5 space-y-1.5"
                      >
                        <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                          <div className="flex items-center gap-1.5 min-w-0">
                            <span
                              className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-semibold ${
                                g.conflict_kind === 'duplicate_dir'
                                  ? 'bg-amber-100 dark:bg-amber-900/60 text-amber-800 dark:text-amber-200'
                                  : 'bg-orange-100 dark:bg-orange-900/60 text-orange-800 dark:text-orange-200'
                              }`}
                            >
                              {g.conflict_kind === 'duplicate_dir'
                                ? `同名文件夹 ×${g.duplicate_count}`
                                : `同名文件 ×${g.duplicate_count}`}
                            </span>
                            <span
                              className="font-mono text-[11px] font-medium text-slate-800 dark:text-zinc-200 truncate"
                              title={g.conflict_target}
                            >
                              {g.conflict_target}
                            </span>
                          </div>
                          <span className="text-[11px] text-slate-500 shrink-0">
                            影响 {g.items.length} 个 STRM
                          </span>
                        </div>
                        <div className="pl-2 border-l-2 border-amber-200 dark:border-amber-800/80 space-y-0.5">
                          {g.items.map((item, idx) => (
                            <div
                              key={`${item.rel_path}-${idx}`}
                              className="flex items-center justify-between gap-2 text-[11px] font-mono text-slate-600 dark:text-zinc-300"
                            >
                              <span className="truncate" title={item.rel_path}>
                                {item.rel_path}
                              </span>
                              <span
                                className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-sans ${
                                  item.skipped
                                    ? 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300'
                                    : 'bg-amber-100 dark:bg-amber-900/50 text-amber-800 dark:text-amber-200'
                                }`}
                              >
                                {item.skipped ? '已跳过' : '已强制生成'}
                              </span>
                            </div>
                          ))}
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              )}

              <div className="max-h-56 overflow-y-auto rounded bg-zinc-950 p-3 font-mono text-xs text-zinc-200 space-y-1">
                {report.sample_actions.length ? (
                  report.sample_actions.map((s, i) => <div key={i}>{s}</div>)
                ) : (
                  <div className="text-zinc-500">无变更</div>
                )}
              </div>
            </div>
          </Modal>
        );
      })()}

      {/* 6页签结构化任务配置器 */}
      {editing && (
        <Modal
          title={editing.id ? `编辑任务 - ${editing.name}` : '新建同步任务'}
          widthCls="max-w-4xl"
          onClose={() => setEditing(null)}
          footer={
            <>
              <button
                type="button"
                onClick={() => setEditing(null)}
                className={btnSecondaryCls}
              >
                取消
              </button>
              <button type="button" onClick={saveEditing} className={btnPrimaryCls}>
                保存任务
              </button>
            </>
          }
        >
          <div className="mb-4">
            <UnderlineTabs
              tabs={[
                { key: 'dirs', label: '目录映射', count: getEffectiveMappings(editing).length },
                { key: 'schedule', label: '调度触发' },
                { key: 'strm', label: 'STRM 规则' },
                { key: 'filter', label: '过滤条件' },
                { key: 'meta', label: '元数据同步' },
                { key: 'clean', label: '清理与保护' },
              ]}
              active={editTab}
              onChange={setEditTab}
            />
          </div>

          {editTab === 'dirs' && (
            <div className="space-y-1">
              <FormRow label="任务名称" required>
                <FieldInput
                  value={editing.name}
                  onChange={(e) => setEditing({ ...editing, name: e.target.value })}
                  className={inputCls}
                />
              </FormRow>
              <FormRow label="目标网盘" tip="留空则作为纯本地挂载盘目录扫描任务">
                <FieldSelect
                  value={editing.drive_id}
                  onChange={(e) =>
                    setEditing({
                      ...editing,
                      drive_id: e.target.value,
                      folder_mappings: [],
                      cloud_monitor_path: '/',
                      cloud_monitor_folder_id: '',
                    })
                  }
                  className={selectCls}
                >
                  <option value="">纯本地目录扫描 (不绑定网盘)</option>
                  {drives.map((d) => (
                    <option key={d.drive_id} value={d.drive_id}>
                      {d.drive_name} ({d.total_nodes.toLocaleString()} 节点)
                    </option>
                  ))}
                </FieldSelect>
              </FormRow>
              <FormRow
                label="STRM 输出根目录"
                required
                tip="本地存放生成的 .strm 与元数据的主目录"
              >
                <FieldInput
                  value={editing.strm_output_dir}
                  onChange={(e) => setEditing({ ...editing, strm_output_dir: e.target.value })}
                  placeholder="/Media/strm/Anime"
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow
                label="本地挂载根目录"
                tip="仅在使用本地路径模式或本地目录扫描时填写（如 /mnt/rclone/pilipili2）"
              >
                <FieldInput
                  value={editing.local_mount_root}
                  onChange={(e) => setEditing({ ...editing, local_mount_root: e.target.value })}
                  placeholder="可选，如 /mnt/rclone/gd"
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="掉盘检测组">
                <FieldSelect
                  value={editing.mount_check_group_id || ''}
                  onChange={(e) =>
                    setEditing({ ...editing, mount_check_group_id: e.target.value })
                  }
                  className={selectCls}
                >
                  <option value="">不启用</option>
                  {config.mount_checks.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.name}
                    </option>
                  ))}
                </FieldSelect>
              </FormRow>

              <FormRow
                label="监控目录列表"
                required
                fullWidth
                tip="支持从已扫描的网盘中勾选一个或多个具体文件夹；输出子目录留空则直接输出至输出根目录"
               group>
                <div className="space-y-2.5">
                  <div className="rounded-md border border-slate-200 dark:border-zinc-800 overflow-hidden">
                    <table className="w-full border-collapse">
                      <thead>
                        <tr>
                          <th className={tableThCls}>网盘源目录路径</th>
                          <th className={tableThCls}>输出子目录 (相对或绝对路径)</th>
                          <th className={`${tableThCls} w-14 text-right`}>删除</th>
                        </tr>
                      </thead>
                      <tbody>
                        {getEffectiveMappings(editing).map((m, idx) => (
                          <tr key={idx}>
                            <td className="p-2 border-b border-slate-100 dark:border-zinc-800">
                              <input
                                value={m.cloud_path}
                                onChange={(e) => {
                                  const list = [...getEffectiveMappings(editing)];
                                  list[idx] = {
                                    ...list[idx],
                                    cloud_path: e.target.value,
                                    cloud_folder_id: '',
                                  };
                                  setMappingsOnEditing(list);
                                }}
                                placeholder="/动漫/2026新番 (填 / 代表整盘)"
                                className={`${inputCls} font-mono text-xs`}
                              />
                            </td>
                            <td className="p-2 border-b border-slate-100 dark:border-zinc-800">
                              <input
                                value={m.strm_sub_dir}
                                onChange={(e) => {
                                  const list = [...getEffectiveMappings(editing)];
                                  list[idx] = { ...list[idx], strm_sub_dir: e.target.value };
                                  setMappingsOnEditing(list);
                                }}
                                placeholder="留空直出根目录，或填子目录名如 2026新番"
                                className={`${inputCls} font-mono text-xs`}
                              />
                            </td>
                            <td className="p-2 border-b border-slate-100 dark:border-zinc-800 text-right">
                              <button
                                type="button"
                                disabled={getEffectiveMappings(editing).length <= 1}
                                onClick={() => {
                                  const list = getEffectiveMappings(editing).filter(
                                    (_, i) => i !== idx
                                  );
                                  setMappingsOnEditing(list);
                                }}
                                aria-label={`删除第 ${idx + 1} 条目录映射`}
                                title="删除目录映射"
                                className={btnDangerCls}
                              >
                                <Trash2 className="h-3.5 w-3.5" />
                              </button>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>

                  <div className="flex flex-wrap gap-2">
                    {editing.drive_id && (
                      <button
                        type="button"
                        onClick={() => {
                          setCheckedDirs({});
                          openDirPicker(editing.drive_id);
                        }}
                        className={btnPrimaryCls}
                      >
                        <FolderPlus className="h-3.5 w-3.5" /> 从网盘目录树勾选文件夹
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() =>
                        setMappingsOnEditing([
                          ...getEffectiveMappings(editing),
                          {
                            cloud_path: '',
                            cloud_folder_id: '',
                            strm_sub_dir: '',
                            local_mount_path: '',
                          },
                        ])
                      }
                      className={btnSecondaryCls}
                    >
                      <Plus className="h-3.5 w-3.5" /> 手动添加行
                    </button>
                  </div>
                </div>
              </FormRow>
            </div>
          )}

          {editTab === 'schedule' && (
            <div className="space-y-1">
              <FormRow
                label="实时 Webhook 触发"
                tip="收到该网盘 Google Push 变更推送时自动匹配上述目录范围增量处理"
              >
                <div className="pt-1">
                  <Switch
                    checked={editing.realtime_webhook_enabled}
                    onChange={(v) => setEditing({ ...editing, realtime_webhook_enabled: v })}
                  />
                </div>
              </FormRow>
              <FormRow label="增量轮询间隔 (秒)" tip="填 0 停用定时轮询；推荐 180 ~ 600">
                <FieldInput
                  type="number"
                  min={0}
                  value={editing.poll_interval_seconds}
                  onChange={(e) =>
                    setEditing({
                      ...editing,
                      poll_interval_seconds: Number(e.target.value) || 0,
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-44`}
                />
              </FormRow>
              <FormRow label="定期全量对账 (小时)" tip="填 0 停用定期全量比对">
                <FieldInput
                  type="number"
                  min={0}
                  value={editing.full_sync_interval_hours}
                  onChange={(e) =>
                    setEditing({
                      ...editing,
                      full_sync_interval_hours: Number(e.target.value) || 0,
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-44`}
                />
              </FormRow>
              <FormRow
                label="元数据下载流"
                tip="以「流」为单位调度下载（对象存储通道对并发极宽容，默认兼顾本地小文件落盘 IOPS）；可自定义流上限或手动指定流数，与上传流完全分开"
               group>
                {(() => {
                  const drv = drives.find((d) => d.drive_id === editing.drive_id);
                  const carrier = resolveCarrierSummary(
                    drv?.pool_id,
                    drv?.account_id,
                    pools,
                    accounts
                  );
                  const isLocalMeta = editing.meta_download_source === 'local_mount';
                  const recCap = recommendedMetaDownloadStreamCap(
                    carrier.accountCount,
                    carrier.projectCount
                  );
                  const hardCap = hardMetaDownloadStreamCap(carrier.accountCount);
                  const customCap = editing.meta_download_cap || 0;
                  const hasCustomCap = customCap > 0;
                  const effCap = isLocalMeta
                    ? 16
                    : hasCustomCap
                    ? Math.max(1, Math.min(customCap, hardCap))
                    : recCap;
                  const isAuto = !editing.num_threads || editing.num_threads <= 0;
                  const autoEff = autoMetaDownloadStreams(
                    carrier.accountCount,
                    carrier.projectCount,
                    isLocalMeta,
                    customCap
                  );
                  const activeStreams = isAuto ? autoEff : Math.min(editing.num_threads, effCap);
                  return (
                    <div className="space-y-2 rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/50 dark:bg-zinc-900/40 p-2.5">
                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                        <span className="text-slate-600 dark:text-zinc-300">
                          读载体：
                          {carrier.isPool
                            ? `号池「${carrier.poolName}」(${carrier.accountCount}号 · ${carrier.projectCount}项目)`
                            : '单主账号 (1号 · 1项目)'}
                        </span>
                        {!isLocalMeta && (
                          <span className="rounded-full bg-indigo-50 dark:bg-indigo-950/60 border border-indigo-200/80 dark:border-indigo-800/70 px-2 py-0.5 font-mono text-[10px] text-indigo-700 dark:text-indigo-300">
                            推荐上限 {recCap} 流 · 均摊 {formatPerAccountLoad(activeStreams, carrier.accountCount)}
                          </span>
                        )}
                      </div>
                      <div className="flex flex-wrap items-center gap-2">
                        <button
                          type="button"
                          onClick={() => setEditing({ ...editing, num_threads: 0 })}
                          className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                            isAuto
                              ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                              : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300'
                          }`}
                        >
                          自动适配（推荐 · {autoEff} 流）
                        </button>
                        <button
                          type="button"
                          onClick={() =>
                            setEditing({
                              ...editing,
                              num_threads: isAuto ? autoEff : editing.num_threads,
                            })
                          }
                          className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                            !isAuto
                              ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                              : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300'
                          }`}
                        >
                          手动指定流数
                        </button>
                        {!isAuto && (
                          <input
                            type="number"
                            min={1}
                            max={effCap}
                            value={editing.num_threads}
                            onChange={(e) =>
                              setEditing({
                                ...editing,
                                num_threads: Math.max(1, Number(e.target.value) || 1),
                              })
                            }
                            className={`${inputCls} font-mono text-xs w-24 h-7`}
                          />
                        )}
                      </div>
                      {!isLocalMeta && (
                        <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                          <label className="inline-flex items-center gap-1.5 cursor-pointer select-none text-slate-600 dark:text-zinc-300">
                            <input
                              type="checkbox"
                              checked={hasCustomCap}
                              onChange={(e) =>
                                setEditing({
                                  ...editing,
                                  meta_download_cap: e.target.checked ? recCap : 0,
                                })
                              }
                              className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                            />
                            自定义下载流上限（硬上限 {hardCap} 流）
                          </label>
                          {hasCustomCap && (
                            <input
                              type="number"
                              min={1}
                              max={hardCap}
                              value={customCap}
                              onChange={(e) =>
                                setEditing({
                                  ...editing,
                                  meta_download_cap: Math.max(
                                    1,
                                    Math.min(hardCap, Number(e.target.value) || 1)
                                  ),
                                })
                              }
                              className={`${inputCls} font-mono text-xs w-20 h-7`}
                            />
                          )}
                        </div>
                      )}
                      {!isLocalMeta && (effCap > recCap || (!isAuto && editing.num_threads > recCap)) && (
                        <div className="text-[11px] text-amber-700 dark:text-amber-300">
                          提示：高于推荐上限（{recCap} 流）后，可能受到本地小文件写盘 IOPS 或单项目 200 QPS 限制，增益明显递减。
                        </div>
                      )}
                      {isLocalMeta && (
                        <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                          当前为本地挂载复制模式：自动适配保持温和 4 流以免挤占 Rclone 播放流（切换为 Google Drive API 下载可跑满载体流数）。
                        </div>
                      )}
                    </div>
                  );
                })()}
              </FormRow>
              <FormRow
                label="元数据上传流"
                tip="独立于下载流：控制本地元数据回传/覆盖至云端的写入流数（实测单可写号推荐上限 6 流、多可写号池推荐上限 12 流）"
               group>
                {(() => {
                  const drv = drives.find((d) => d.drive_id === editing.drive_id);
                  const writableN = Math.max(
                    1,
                    countWritableAccountsForDrive(drv, pools, accounts)
                  );
                  const recUpCap = recommendedCloudWriteStreamCap(writableN);
                  const hardUpCap = hardCloudWriteStreamCap(writableN);
                  const customUpCap = editing.meta_upload_cap || 0;
                  const hasCustomUpCap = customUpCap > 0;
                  const effUpCap = hasCustomUpCap
                    ? Math.max(1, Math.min(customUpCap, hardUpCap))
                    : recUpCap;
                  const upStreams = editing.meta_upload_streams || 0;
                  const isAutoUp = upStreams <= 0;
                  const autoUp = autoCloudWriteStreams(writableN, customUpCap);
                  const activeUp = isAutoUp ? autoUp : Math.min(upStreams, effUpCap);
                  return (
                    <div className="space-y-2 rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/50 dark:bg-zinc-900/40 p-2.5">
                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                        <span className="text-slate-600 dark:text-zinc-300">
                          可写载体：约 {writableN} 个可写账号
                        </span>
                        <span className="rounded-full bg-emerald-50 dark:bg-emerald-950/50 border border-emerald-200/80 dark:border-emerald-800/70 px-2 py-0.5 font-mono text-[10px] text-emerald-700 dark:text-emerald-300">
                          推荐上限 {recUpCap} 流 · 均摊 {formatPerAccountLoad(activeUp, writableN)}
                        </span>
                      </div>
                      <div className="flex flex-wrap items-center gap-2">
                        <button
                          type="button"
                          onClick={() => setEditing({ ...editing, meta_upload_streams: 0 })}
                          className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                            isAutoUp
                              ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                              : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300'
                          }`}
                        >
                          自动适配（推荐 · {autoUp} 流）
                        </button>
                        <button
                          type="button"
                          onClick={() =>
                            setEditing({
                              ...editing,
                              meta_upload_streams: isAutoUp ? autoUp : upStreams,
                            })
                          }
                          className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                            !isAutoUp
                              ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                              : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300'
                          }`}
                        >
                          手动指定流数
                        </button>
                        {!isAutoUp && (
                          <input
                            type="number"
                            min={1}
                            max={effUpCap}
                            value={upStreams}
                            onChange={(e) =>
                              setEditing({
                                ...editing,
                                meta_upload_streams: Math.max(1, Number(e.target.value) || 1),
                              })
                            }
                            className={`${inputCls} font-mono text-xs w-24 h-7`}
                          />
                        )}
                      </div>
                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                        <label className="inline-flex items-center gap-1.5 cursor-pointer select-none text-slate-600 dark:text-zinc-300">
                          <input
                            type="checkbox"
                            checked={hasCustomUpCap}
                            onChange={(e) =>
                              setEditing({
                                ...editing,
                                meta_upload_cap: e.target.checked ? recUpCap : 0,
                              })
                            }
                            className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                          />
                          自定义上传流上限（硬上限 {hardUpCap} 流）
                        </label>
                        {hasCustomUpCap && (
                          <input
                            type="number"
                            min={1}
                            max={hardUpCap}
                            value={customUpCap}
                            onChange={(e) =>
                              setEditing({
                                ...editing,
                                meta_upload_cap: Math.max(
                                  1,
                                  Math.min(hardUpCap, Number(e.target.value) || 1)
                                ),
                              })
                            }
                            className={`${inputCls} font-mono text-xs w-20 h-7`}
                          />
                        )}
                      </div>
                      {(effUpCap > recUpCap || (!isAutoUp && upStreams > recUpCap)) && (
                        <div className="text-[11px] text-amber-700 dark:text-amber-300">
                          提示：高于推荐上限（{recUpCap} 流）可能逼近 Google 共享盘写锁天花板（~7.5 次/s），收益有限。
                        </div>
                      )}
                    </div>
                  );
                })()}
              </FormRow>
            </div>
          )}

          {editTab === 'strm' && (
            <div className="space-y-1">
              <FormRow label="内容生成模式" required>
                <FieldSelect
                  value={editing.strm_mode}
                  onChange={(e) =>
                    setEditing({ ...editing, strm_mode: e.target.value as StrmMode })
                  }
                  className={selectCls}
                >
                  <option value="local">本地挂载路径</option>
                  <option value="cloud">远程直链 URL</option>
                </FieldSelect>
              </FormRow>
              {editing.strm_mode === 'cloud' && (
                <>
                  <FormRow label="直链协议类型">
                    <FieldSelect
                      value={editing.cloud_link_type}
                      onChange={(e) =>
                        setEditing({
                          ...editing,
                          cloud_link_type: e.target.value as CloudLinkType,
                        })
                      }
                      className={selectCls}
                    >
                      <option value="cd2">CloudDrive2</option>
                      <option value="alist">Alist / OpenList (/d/...)</option>
                      <option value="fastemby_redia">FastEmby / Redia</option>
                      <option value="custom">自定义前缀拼接</option>
                    </FieldSelect>
                  </FormRow>
                  <FormRow label="服务地址 (Base URL)" required>
                    <FieldInput
                      value={editing.cloud_base_url}
                      onChange={(e) =>
                        setEditing({ ...editing, cloud_base_url: e.target.value })
                      }
                      placeholder="http://192.168.1.10:5244"
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </FormRow>
                  <FormRow label="附加路径或参数">
                    <FieldInput
                      value={editing.cloud_url_suffix}
                      onChange={(e) =>
                        setEditing({ ...editing, cloud_url_suffix: e.target.value })
                      }
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </FormRow>
                  <FormRow label="剥离网盘前缀" tip="拼接 URL 前从云端路径开头剥离的字符串">
                    <FieldInput
                      value={editing.strm_strip_prefix}
                      onChange={(e) =>
                        setEditing({ ...editing, strm_strip_prefix: e.target.value })
                      }
                      placeholder="可选，如 /pilipili2"
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </FormRow>
                </>
              )}
              <FormRow label="输出示例" fullWidth group>
                <div className="rounded-md bg-slate-100 dark:bg-zinc-950 border border-slate-200 dark:border-zinc-800 px-3 py-2 font-mono text-xs text-slate-700 dark:text-emerald-400 break-all">
                  {previewStrmLine(editing)}
                </div>
              </FormRow>
            </div>
          )}

          {editTab === 'filter' && (
            <div className="space-y-1">
              <FormRow label="视频扩展名" fullWidth tip="分号分隔">
                <FieldInput
                  value={editing.strm_exts}
                  onChange={(e) => setEditing({ ...editing, strm_exts: e.target.value })}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="最小文件体积 (MB)" tip="小于该值的视频文件将跳过">
                <FieldInput
                  type="number"
                  min={0}
                  value={editing.min_video_size_mb}
                  onChange={(e) =>
                    setEditing({
                      ...editing,
                      min_video_size_mb: Number(e.target.value) || 0,
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-44`}
                />
              </FormRow>
              <FormRow label="排除关键词" fullWidth tip="路径包含任一关键词则跳过生成，分号分隔">
                <FieldInput
                  value={editing.exclude_keywords}
                  onChange={(e) =>
                    setEditing({ ...editing, exclude_keywords: e.target.value })
                  }
                  placeholder="sample;预告;@eaDir"
                  className={inputCls}
                />
              </FormRow>
              <FormRow label="过滤选项" fullWidth group>
                <div className="flex flex-wrap gap-6 pt-1">
                  <Switch
                    checked={editing.skip_bdmv_fragments}
                    onChange={(v) => setEditing({ ...editing, skip_bdmv_fragments: v })}
                    label="跳过 BDMV/VIDEO_TS 原盘碎片"
                  />
                  <Switch
                    checked={editing.force_overwrite_strm}
                    onChange={(v) => setEditing({ ...editing, force_overwrite_strm: v })}
                    label="强制重写已有 STRM"
                  />
                </div>
              </FormRow>
            </div>
          )}

          {editTab === 'meta' && (
            <div className="space-y-1">
              <FormRow label="快速预设" fullWidth group>
                <div className="flex flex-wrap gap-2">
                  <button
                    type="button"
                    onClick={() =>
                      setEditing({
                        ...editing,
                        download_missing_meta: true,
                        conflict_policy: 'keep_local',
                        local_only_policy: 'keep_local',
                      })
                    }
                    className={btnSecondaryCls}
                  >
                    本地优先 (默认)
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      setEditing({
                        ...editing,
                        download_missing_meta: true,
                        conflict_policy: 'cloud_overwrite',
                        local_only_policy: 'delete_local',
                      })
                    }
                    className={btnSecondaryCls}
                  >
                    对齐网盘
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      setEditing({
                        ...editing,
                        download_missing_meta: true,
                        conflict_policy: 'local_upload',
                        local_only_policy: 'upload_to_cloud',
                      })
                    }
                    className={btnSecondaryCls}
                  >
                    双向回传
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      setEditing({
                        ...editing,
                        download_missing_meta: false,
                        conflict_policy: 'keep_local',
                        local_only_policy: 'keep_local',
                      })
                    }
                    className={btnSecondaryCls}
                  >
                    仅 STRM (不拉元数据)
                  </button>
                </div>
              </FormRow>
              <FormRow label="缺失补齐方式" tip="网盘有元数据而本地没有时的获取方式">
                <FieldSelect
                  value={editing.download_missing_meta ? editing.meta_download_source : 'off'}
                  onChange={(e) => {
                    if (e.target.value === 'off') {
                      setEditing({ ...editing, download_missing_meta: false });
                    } else {
                      setEditing({
                        ...editing,
                        download_missing_meta: true,
                        meta_download_source: e.target.value as MetaDownloadSource,
                      });
                    }
                  }}
                  className={selectCls}
                >
                  <option value="drive_api">Google Drive API 下载</option>
                  <option value="local_mount">从本地挂载目录复制</option>
                  <option value="off">关闭</option>
                </FieldSelect>
              </FormRow>
              {editing.download_missing_meta && (
                <FormRow
                  label="下载流快捷配置"
                  tip="与「触发与流控」页签同步：按网盘载体规模给出实测推荐流上限；如需调整上限或独立设置上传流，可在「触发与流控」页签中微调"
                >
                  {(() => {
                    const drv = drives.find((d) => d.drive_id === editing.drive_id);
                    const carrier = resolveCarrierSummary(
                      drv?.pool_id,
                      drv?.account_id,
                      pools,
                      accounts
                    );
                    const isLocalMeta = editing.meta_download_source === 'local_mount';
                    const recCap = recommendedMetaDownloadStreamCap(
                      carrier.accountCount,
                      carrier.projectCount
                    );
                    const isAuto = !editing.num_threads || editing.num_threads <= 0;
                    const autoEff = autoMetaDownloadStreams(
                      carrier.accountCount,
                      carrier.projectCount,
                      isLocalMeta,
                      editing.meta_download_cap || 0
                    );
                    return (
                      <div className="space-y-1.5">
                        <div className="flex flex-wrap items-center gap-2">
                          <button
                            type="button"
                            onClick={() => setEditing({ ...editing, num_threads: 0 })}
                            className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                              isAuto
                                ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                                : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300'
                            }`}
                          >
                            自动适配（推荐 · {autoEff} 流）
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              setEditing({
                                ...editing,
                                num_threads: isAuto ? autoEff : editing.num_threads,
                              })
                            }
                            className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                              !isAuto
                                ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                                : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300'
                            }`}
                          >
                            手动指定流数
                          </button>
                          {!isAuto && (
                            <FieldInput
                              type="number"
                              min={1}
                              value={editing.num_threads}
                              onChange={(e) =>
                                setEditing({
                                  ...editing,
                                  num_threads: Math.max(1, Number(e.target.value) || 1),
                                })
                              }
                              className={`${inputCls} font-mono text-xs w-24 h-7`}
                            />
                          )}
                        </div>
                        <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                          {carrier.isPool
                            ? isLocalMeta
                              ? `本地挂载复制默认 4 流；改选「Google Drive API 下载」即可按号池「${carrier.poolName}」(${carrier.accountCount}号 · ${carrier.projectCount}项目) 自动跑 ${autoMetaDownloadStreams(carrier.accountCount, carrier.projectCount, false)} 流（推荐上限 ${recCap} 流）。`
                              : `已继承载体「${carrier.poolName}」(${carrier.accountCount}号 · ${carrier.projectCount}项目)，推荐上限 ${recCap} 流，自动跑 ${autoEff} 流（均摊 ${formatPerAccountLoad(isAuto ? autoEff : editing.num_threads, carrier.accountCount)}）。`
                            : `当前为单主账号载体（推荐上限 ${recCap} 流，自动 ${autoEff} 流）；绑定号池后将自动扩展流上限。`}
                        </div>
                      </div>
                    );
                  })()}
                </FormRow>
              )}
              <FormRow label="差异冲突处理" tip="本地与网盘同名元数据内容不一致时的策略">
                <FieldSelect
                  value={editing.conflict_policy}
                  onChange={(e) =>
                    setEditing({
                      ...editing,
                      conflict_policy: e.target.value as MetaConflictPolicy,
                    })
                  }
                  className={selectCls}
                >
                  <option value="keep_local">保留本地文件</option>
                  <option value="cloud_overwrite">以网盘覆盖本地</option>
                  <option value="newer_wins">保留修改时间较新者</option>
                  <option value="local_upload">保留本地并上传覆盖网盘</option>
                </FieldSelect>
              </FormRow>
              <FormRow
                label="本地独有元数据"
                tip="视频存在但元数据仅在本地生成（如服务端刮削）时的策略"
              >
                <FieldSelect
                  value={editing.local_only_policy}
                  onChange={(e) =>
                    setEditing({
                      ...editing,
                      local_only_policy: e.target.value as MetaLocalOnlyPolicy,
                    })
                  }
                  className={selectCls}
                >
                  <option value="keep_local">保留本地</option>
                  <option value="keep_unless_cloud_deleted">仅网盘显式删除时跟随清理</option>
                  <option value="delete_local">删除本地</option>
                  <option value="upload_to_cloud">上传至网盘</option>
                </FieldSelect>
              </FormRow>
              <FormRow label="元数据扩展名" fullWidth>
                <FieldInput
                  value={editing.meta_exts}
                  onChange={(e) => setEditing({ ...editing, meta_exts: e.target.value })}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="允许上传后缀" fullWidth>
                <FieldInput
                  value={editing.upload_meta_whitelist}
                  onChange={(e) =>
                    setEditing({ ...editing, upload_meta_whitelist: e.target.value })
                  }
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
            </div>
          )}

          {editTab === 'clean' && (
            <div className="space-y-1">
              <FormRow
                label="关联元数据回收"
                tip="STRM 被删除时，自动按文件名前缀清理配对的孤儿 NFO/缩略图，不影响同目录多版本文件"
              >
                <div className="pt-1">
                  <Switch
                    checked={editing.enable_paired_orphan_gc}
                    onChange={(v) => setEditing({ ...editing, enable_paired_orphan_gc: v })}
                  />
                </div>
              </FormRow>
              <FormRow
                label="整目录合并删除"
                tip="网盘删除整个文件夹时合并执行目录删除并只触发一次父目录刷新"
              >
                <div className="pt-1">
                  <Switch
                    checked={editing.direct_folder_delete_fastpath}
                    onChange={(v) =>
                      setEditing({ ...editing, direct_folder_delete_fastpath: v })
                    }
                  />
                </div>
              </FormRow>
              <FormRow label="保留外挂字幕" tip="删除视频时保留 .ass/.srt/.sup 字幕文件">
                <div className="pt-1">
                  <Switch
                    checked={editing.protect_subtitles_on_delete}
                    onChange={(v) =>
                      setEditing({ ...editing, protect_subtitles_on_delete: v })
                    }
                  />
                </div>
              </FormRow>
              <FormRow label="清理空目录">
                <div className="pt-1">
                  <Switch
                    checked={editing.clean_empty_folders}
                    onChange={(v) => setEditing({ ...editing, clean_empty_folders: v })}
                  />
                </div>
              </FormRow>
              <FormRow
                label="删除阈值拦截"
                tip="单次删除超过下方数量或比例时挂起删除动作，需人工确认后执行"
              >
                <div className="pt-1">
                  <Switch
                    checked={editing.circuit_breaker_enabled}
                    onChange={(v) =>
                      setEditing({ ...editing, circuit_breaker_enabled: v })
                    }
                  />
                </div>
              </FormRow>
              {editing.circuit_breaker_enabled && (
                <>
                  <FormRow label="单次删除数量上限">
                    <FieldInput
                      type="number"
                      min={1}
                      value={editing.max_delete_count}
                      onChange={(e) =>
                        setEditing({
                          ...editing,
                          max_delete_count: Number(e.target.value) || 200,
                        })
                      }
                      className={`${inputCls} font-mono text-xs w-44`}
                    />
                  </FormRow>
                  <FormRow label="单次删除比例上限" tip="0.01 ~ 1.0，如 0.15 表示 15%">
                    <FieldInput
                      type="number"
                      step="0.01"
                      min={0.01}
                      max={1}
                      value={editing.max_delete_ratio}
                      onChange={(e) =>
                        setEditing({
                          ...editing,
                          max_delete_ratio: Number(e.target.value) || 0.15,
                        })
                      }
                      className={`${inputCls} font-mono text-xs w-44`}
                    />
                  </FormRow>
                </>
              )}
            </div>
          )}
        </Modal>
      )}

      {/* 网盘多目录勾选选择器 Modal */}
      {showPicker && editing && (
        <Modal
          title="选择网盘监控文件夹 (支持多选)"
          widthCls="max-w-xl"
          onClose={() => setShowPicker(false)}
          footer={
            <>
              <span className="text-xs text-slate-500 mr-auto">
                已勾选 {Object.keys(checkedDirs).length} 个文件夹
              </span>
              <button
                type="button"
                onClick={() => setShowPicker(false)}
                className={btnSecondaryCls}
              >
                取消
              </button>
              <button
                type="button"
                disabled={Object.keys(checkedDirs).length === 0}
                onClick={() => {
                  const picked = Object.values(checkedDirs);
                  const current = getEffectiveMappings(editing).filter(
                    (m) => m.cloud_path && m.cloud_path !== '/'
                  );
                  const existingPaths = new Set(current.map((m) => m.cloud_path));
                  const merged = [
                    ...current,
                    ...picked.filter((p) => !existingPaths.has(p.cloud_path)),
                  ];
                  setMappingsOnEditing(merged);
                  setShowPicker(false);
                }}
                className={btnPrimaryCls}
              >
                添加所选目录
              </button>
            </>
          }
        >
          <div className="space-y-2">
            <div className="flex flex-wrap items-center gap-1 text-xs pb-2 border-b border-slate-200 dark:border-zinc-800">
              {pickerCrumbs.map((b, idx) => (
                <span key={b.id} className="inline-flex items-center gap-1">
                  {idx > 0 && <ChevronRight className="h-3.5 w-3.5 text-slate-400" />}
                  <button
                    type="button"
                    onClick={() => openDirPicker(editing.drive_id, b.id, b.name)}
                    className="text-blue-600 dark:text-blue-400 hover:underline font-medium"
                  >
                    {b.name}
                  </button>
                </span>
              ))}
            </div>
            <div className="max-h-80 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800">
              {pickerDirs.length === 0 ? (
                <div className="py-8 text-center text-xs text-slate-400">当前目录无子文件夹</div>
              ) : (
                pickerDirs.map((dir) => {
                  const full = pickerPath === '/' ? `/${dir.name}` : `${pickerPath}/${dir.name}`;
                  const isChecked = Boolean(checkedDirs[dir.id]);
                  return (
                    <div
                      key={dir.id}
                      className="flex items-center justify-between py-2 px-1 hover:bg-slate-50 dark:hover:bg-zinc-800/50"
                    >
                      <label className="flex items-center gap-2.5 cursor-pointer min-w-0">
                        <input
                          type="checkbox"
                          checked={isChecked}
                          onChange={() =>
                            setCheckedDirs((prev) => {
                              const next = { ...prev };
                              if (next[dir.id]) delete next[dir.id];
                              else {
                                next[dir.id] = {
                                  cloud_path: full,
                                  cloud_folder_id: dir.id,
                                  strm_sub_dir: dir.name,
                                  local_mount_path: '',
                                };
                              }
                              return next;
                            })
                          }
                          className="h-3.5 w-3.5 rounded border-slate-300 text-blue-600"
                        />
                        <Folder className="h-4 w-4 text-amber-500 shrink-0" />
                        <span className="text-[13px] truncate">{dir.name}</span>
                      </label>
                      <button
                        type="button"
                        onClick={() => openDirPicker(editing.drive_id, dir.id, dir.name)}
                        className={btnGhostCls}
                      >
                        进入下级 <ChevronRight className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  );
                })
              )}
            </div>
          </div>
        </Modal>
      )}

      {dryRunMenu &&
        createPortal(
          <>
            <div className="fixed inset-0 z-[75]" onClick={() => setDryRunMenu(null)} />
            <div
              style={{ top: dryRunMenu.top, left: dryRunMenu.left }}
              className="fixed z-[80] w-44 rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 py-1.5 shadow-xl text-xs"
            >
              {dryRunMenu.task.drive_id && (
                <>
                  <button
                    type="button"
                    onClick={() => runTask(dryRunMenu.task, 'full_tree', true)}
                    className="w-full text-left px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-700 dark:text-zinc-200"
                  >
                    演练 · 树同步
                  </button>
                  <button
                    type="button"
                    onClick={() => runTask(dryRunMenu.task, 'incremental_api', true)}
                    className="w-full text-left px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-700 dark:text-zinc-200"
                  >
                    演练 · 增量变更
                  </button>
                </>
              )}
              {dryRunMenu.task.local_mount_root && (
                <button
                  type="button"
                  onClick={() => runTask(dryRunMenu.task, 'full_local', true)}
                  className="w-full text-left px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-700 dark:text-zinc-200"
                >
                  演练 · 扫本地挂载
                </button>
              )}
            </div>
          </>,
          document.body
        )}
    </div>
  );
}
