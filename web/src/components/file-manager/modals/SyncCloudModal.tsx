import { useMemo, useReducer } from 'react';
import {
  ChevronDown,
  ChevronRight,
  FolderSync,
  Loader2,
  Play,
  SlidersHorizontal,
} from 'lucide-react';
import type {
  CloudLinkType,
  FmEntry,
  FmSyncSelectedResp,
  MetaConflictPolicy,
  MetaDownloadSource,
  StrmMode,
  SyncTask,
} from '../../../types';
import { api } from '../../../api';
import { Modal, btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../../UiPrimitives';
import { getErrorMessage } from '../../../utils/error';

type SyncPresetKey = 'task' | 'standard' | 'strm_only' | 'force_overwrite';

interface SyncCloudFormFields {
  outputDir: string;
  localMountRoot: string;
  strmMode: StrmMode;
  cloudLinkType: CloudLinkType;
  cloudBaseUrl: string;
  cloudUrlSuffix: string;
  strmStripPrefix: string;
  strmExts: string;
  minVideoSizeMb: number;
  excludeKeywords: string;
  skipBdmv: boolean;
  forceOverwriteStrm: boolean;
  downloadMeta: boolean;
  metaSource: MetaDownloadSource;
  metaExts: string;
  conflictPolicy: MetaConflictPolicy;
  uploadWhitelist: string;
  concurrency: number;
  notifyEmby: boolean;
  notifyRclone: boolean;
}

interface SyncCloudState extends SyncCloudFormFields {
  preset: SyncPresetKey;
  taskId: string;
  showAdvanced: boolean;
  running: boolean;
  result: FmSyncSelectedResp | null;
}

type SetSyncFieldAction = {
  [K in keyof SyncCloudFormFields]: {
    type: 'SET_FIELD';
    field: K;
    value: SyncCloudFormFields[K];
  };
}[keyof SyncCloudFormFields];

type SyncCloudAction =
  | SetSyncFieldAction
  | { type: 'TOGGLE_ADVANCED' }
  | { type: 'APPLY_PRESET'; preset: SyncPresetKey; task?: SyncTask }
  | { type: 'SELECT_TASK'; taskId: string; task?: SyncTask }
  | { type: 'SYNC_START' }
  | { type: 'SYNC_SUCCESS'; result: FmSyncSelectedResp }
  | { type: 'SYNC_ERROR' };

function fieldsFromTask(t: SyncTask): Partial<SyncCloudState> {
  return {
    localMountRoot: '',
    strmMode: t.strm_mode,
    cloudLinkType: t.cloud_link_type,
    cloudBaseUrl: t.cloud_base_url || '',
    cloudUrlSuffix: t.cloud_url_suffix || '',
    strmStripPrefix: t.strm_strip_prefix || '',
    strmExts: t.strm_exts || '',
    minVideoSizeMb: t.min_video_size_mb ?? 0,
    excludeKeywords: t.exclude_keywords || '',
    skipBdmv: Boolean(t.skip_bdmv_fragments),
    forceOverwriteStrm: Boolean(t.force_overwrite_strm),
    downloadMeta: Boolean(t.download_missing_meta),
    metaSource: t.meta_download_source,
    metaExts: t.meta_exts || '',
    conflictPolicy: t.conflict_policy,
    uploadWhitelist: t.upload_meta_whitelist || '',
    concurrency: t.num_threads ?? 0,
  };
}

function createInitialSyncState({
  initialTask,
  defaultOutputDir,
}: {
  initialTask: SyncTask | null;
  defaultOutputDir?: string;
}): SyncCloudState {
  return {
    preset: initialTask ? 'task' : 'standard',
    taskId: initialTask?.id || '',
    outputDir: initialTask ? '' : defaultOutputDir || '/Media/strm',
    // Leave blank when bound to a sync task so backend resolves the exact mapping mount root
    localMountRoot: '',
    strmMode: initialTask?.strm_mode || 'local',
    cloudLinkType: initialTask?.cloud_link_type || 'cd2',
    cloudBaseUrl: initialTask?.cloud_base_url || '',
    cloudUrlSuffix: initialTask?.cloud_url_suffix || '',
    strmStripPrefix: initialTask?.strm_strip_prefix || '',
    strmExts: initialTask?.strm_exts || '.mkv,.mp4,.avi,.ts,.m2ts,.iso,.mov,.wmv,.flv,.rmvb,.webm',
    minVideoSizeMb: initialTask?.min_video_size_mb ?? 5,
    excludeKeywords: initialTask?.exclude_keywords || '',
    skipBdmv: initialTask?.skip_bdmv_fragments ?? true,
    forceOverwriteStrm: initialTask?.force_overwrite_strm ?? false,
    downloadMeta: initialTask ? initialTask.download_missing_meta : true,
    metaSource: initialTask?.meta_download_source || 'drive_api',
    metaExts:
      initialTask?.meta_exts || '.nfo,.jpg,.jpeg,.png,.webp,.tbn,.ass,.srt,.ssa,.sup,.sub,.vtt',
    conflictPolicy: initialTask?.conflict_policy || 'keep_local',
    uploadWhitelist: initialTask?.upload_meta_whitelist || '.nfo,.jpg,.jpeg,.png,.ass,.srt',
    concurrency: initialTask?.num_threads ?? 0,
    notifyEmby: true,
    notifyRclone: false,
    showAdvanced: false,
    running: false,
    result: null,
  };
}

function syncCloudReducer(state: SyncCloudState, action: SyncCloudAction): SyncCloudState {
  switch (action.type) {
    case 'SET_FIELD':
      return { ...state, [action.field]: action.value };
    case 'TOGGLE_ADVANCED':
      return { ...state, showAdvanced: !state.showAdvanced };
    case 'APPLY_PRESET': {
      const base: SyncCloudState = { ...state, preset: action.preset, result: null };
      if (action.preset === 'task') {
        if (!action.task) return base;
        return {
          ...base,
          taskId: action.task.id,
          ...fieldsFromTask(action.task),
          notifyEmby: true,
          notifyRclone: false,
        };
      }
      if (action.preset === 'standard') {
        return {
          ...base,
          downloadMeta: true,
          conflictPolicy: 'keep_local',
          forceOverwriteStrm: false,
          notifyEmby: true,
          notifyRclone: false,
        };
      }
      if (action.preset === 'strm_only') {
        return {
          ...base,
          downloadMeta: false,
          forceOverwriteStrm: false,
          notifyEmby: true,
          notifyRclone: false,
        };
      }
      return {
        ...base,
        downloadMeta: true,
        conflictPolicy: 'cloud_overwrite',
        forceOverwriteStrm: true,
        notifyEmby: true,
        notifyRclone: true,
      };
    }
    case 'SELECT_TASK': {
      const base: SyncCloudState = { ...state, taskId: action.taskId, result: null };
      if (!action.task) return base;
      return {
        ...base,
        ...fieldsFromTask(action.task),
        preset: 'task',
      };
    }
    case 'SYNC_START':
      return { ...state, running: true };
    case 'SYNC_SUCCESS':
      return { ...state, result: action.result, running: false };
    case 'SYNC_ERROR':
      return { ...state, running: false };
  }
}

export function SyncCloudModal({
  driveId,
  selectedItems,
  tasks,
  defaultOutputDir,
  onClose,
  onDone,
  notify,
}: {
  driveId: string;
  selectedItems: FmEntry[];
  tasks: SyncTask[];
  defaultOutputDir?: string;
  onClose: () => void;
  onDone?: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const driveTasks = useMemo(() => tasks.filter((t) => t.drive_id === driveId), [tasks, driveId]);
  const initialTask = driveTasks[0] || null;

  const [state, dispatch] = useReducer(
    syncCloudReducer,
    { initialTask, defaultOutputDir },
    createInitialSyncState
  );

  const setField = <K extends keyof SyncCloudFormFields>(
    field: K,
    value: SyncCloudFormFields[K]
  ) => {
    dispatch({ type: 'SET_FIELD', field, value } as SetSyncFieldAction);
  };

  const applyPreset = (key: SyncPresetKey) => {
    const task =
      key === 'task' ? driveTasks.find((x) => x.id === state.taskId) || driveTasks[0] : undefined;
    dispatch({ type: 'APPLY_PRESET', preset: key, task });
  };

  const handleTaskSelect = (nextId: string) => {
    const found = driveTasks.find((t) => t.id === nextId);
    dispatch({ type: 'SELECT_TASK', taskId: nextId, task: found });
  };

  const runSync = async (dryRun: boolean) => {
    dispatch({ type: 'SYNC_START' });
    try {
      const res = await api.fmSync({
        drive_id: driveId,
        item_ids: selectedItems.map((i) => i.id),
        task_id: state.taskId,
        output_dir: state.outputDir.trim(),
        local_mount_root: state.localMountRoot.trim() || undefined,
        dry_run: dryRun,
        strm_mode: state.strmMode,
        cloud_link_type: state.cloudLinkType,
        cloud_base_url: state.cloudBaseUrl.trim(),
        cloud_url_suffix: state.cloudUrlSuffix.trim(),
        strm_strip_prefix: state.strmStripPrefix.trim(),
        strm_exts: state.strmExts.trim(),
        min_video_size_mb: Number(state.minVideoSizeMb) || 0,
        exclude_keywords: state.excludeKeywords.trim(),
        skip_bdmv_fragments: state.skipBdmv,
        force_overwrite_strm: state.forceOverwriteStrm,
        download_missing_meta: state.downloadMeta,
        meta_download_source: state.metaSource,
        meta_exts: state.metaExts.trim(),
        conflict_policy: state.conflictPolicy,
        upload_meta_whitelist: state.uploadWhitelist.trim(),
        notify_emby: state.notifyEmby,
        notify_rclone: state.notifyRclone,
        concurrency: Math.max(1, Number(state.concurrency) || 1),
      });
      dispatch({ type: 'SYNC_SUCCESS', result: res });
      if (dryRun) {
        notify(
          'info',
          `预演完成：预计 STRM +${res.strm_created}/~${res.strm_updated}，元数据 ↓${res.meta_downloaded}/↑${res.meta_uploaded}`
        );
      } else {
        if (res.failed > 0) {
          notify('error', `同步完成（存在失败）：成功 ${res.succeeded}，失败 ${res.failed}`);
        } else {
          notify(
            'success',
            `同步完成：STRM +${res.strm_created}/~${res.strm_updated}，元数据 ↓${res.meta_downloaded}/↑${res.meta_uploaded}`
          );
        }
        onDone?.();
      }
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '同步失败'));
      dispatch({ type: 'SYNC_ERROR' });
    }
  };

  const presetCards: { key: SyncPresetKey; title: string; desc: string; disabled?: boolean }[] = [
    {
      key: 'task',
      title: '复用任务配置',
      desc: driveTasks.length > 0 ? '加载所选同步任务的完整参数' : '当前网盘暂无同步任务',
      disabled: driveTasks.length === 0,
    },
    {
      key: 'standard',
      title: '标准媒体库',
      desc: 'STRM + 补全缺失元数据（冲突保留本地）',
    },
    {
      key: 'strm_only',
      title: '仅同步 STRM',
      desc: '跳过元数据，极速生成/更新 STRM',
    },
    {
      key: 'force_overwrite',
      title: '云端覆盖强刷',
      desc: '覆盖 STRM 与本地元数据，并刷 Rclone/Emby',
    },
  ];

  return (
    <Modal
      title={`同步到本地（已选 ${selectedItems.length} 项）`}
      widthCls="max-w-3xl"
      onClose={onClose}
      footer={
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] text-ink-muted">
            可先点「预演」核对将生成的 STRM 与元数据变动，再执行落盘。
          </span>
          <div className="flex items-center gap-2 shrink-0">
            <button type="button" onClick={onClose} className={btnSecondaryCls}>
              {state.running ? '后台运行并关闭' : '关闭'}
            </button>
            <button
              type="button"
              disabled={state.running || (!state.taskId && !state.outputDir.trim())}
              onClick={() => void runSync(true)}
              className={btnSecondaryCls}
            >
              {state.running ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Play className="h-3.5 w-3.5" />
              )}
              先预演 (Dry-Run)
            </button>
            <button
              type="button"
              disabled={state.running || (!state.taskId && !state.outputDir.trim())}
              onClick={() => void runSync(false)}
              className={btnPrimaryCls}
            >
              {state.running ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <FolderSync className="h-3.5 w-3.5" />
              )}
              开始同步
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-4">
        {/* Preset Selector */}
        <div>
          <div className="text-xs font-medium text-slate-600 dark:text-zinc-400 mb-2">
            快速选择同步预设（下方所有参数均可继续微调）
          </div>
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-2">
            {presetCards.map((p) => {
              const active = state.preset === p.key;
              return (
                <button
                  key={p.key}
                  type="button"
                  disabled={p.disabled}
                  onClick={() => applyPreset(p.key)}
                  className={`rounded-lg border p-2.5 text-left transition-all disabled:opacity-40 disabled:cursor-not-allowed ${
                    active
                      ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/35 ring-1 ring-blue-500/30'
                      : 'border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 hover:border-slate-300 dark:hover:border-zinc-700'
                  }`}
                >
                  <div
                    className={`text-xs font-semibold ${
                      active
                        ? 'text-blue-700 dark:text-blue-300'
                        : 'text-slate-800 dark:text-zinc-200'
                    }`}
                  >
                    {p.title}
                  </div>
                  <div className="text-[11px] text-ink-muted mt-0.5 leading-snug">{p.desc}</div>
                </button>
              );
            })}
          </div>
        </div>

        {/* Target & Task Scope */}
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 p-3.5">
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
              关联同步任务
            </label>
            <select
              value={state.taskId}
              onChange={(e) => handleTaskSelect(e.target.value)}
              className={selectCls}
            >
              <option value="">-- 不关联任务，使用自定义参数 --</option>
              {driveTasks.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name} → {t.strm_output_dir}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
              生成到哪个本地目录{state.taskId ? '（留空沿用任务输出目录）' : '（必填）'}
            </label>
            <input
              value={state.outputDir}
              onChange={(e) => setField('outputDir', e.target.value)}
              placeholder={
                state.taskId
                  ? '留空自动写入任务输出目录，填路径则改输出到该处'
                  : '/Media/strm/自定义目录'
              }
              className={`${inputCls} font-mono`}
            />
          </div>
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
              写入 .strm 内的挂载路径前缀{state.taskId ? '（留空自动按任务映射计算）' : ''}
            </label>
            <input
              value={state.localMountRoot}
              onChange={(e) => setField('localMountRoot', e.target.value)}
              placeholder={
                state.taskId
                  ? '留空沿用任务映射路径（如 /Media/cloud/my-drive/动漫）'
                  : '/Media/cloud/my-drive'
              }
              className={`${inputCls} font-mono`}
            />
          </div>
          <div className="flex flex-wrap items-end gap-4 pb-1.5">
            <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={state.notifyEmby}
                onChange={(e) => setField('notifyEmby', e.target.checked)}
                className="rounded border-slate-300 text-blue-600"
              />
              同步后刷 Emby
            </label>
            <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={state.notifyRclone}
                onChange={(e) => setField('notifyRclone', e.target.checked)}
                className="rounded border-slate-300 text-blue-600"
              />
              同步后刷 Rclone
            </label>
          </div>
        </div>

        {/* Metadata Handling Strategy */}
        <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 p-3.5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="text-xs font-semibold text-slate-800 dark:text-zinc-200">
              元数据处理策略（NFO / 海报 / 字幕）
            </div>
            <label className="inline-flex items-center gap-2 text-xs font-medium text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={state.downloadMeta}
                onChange={(e) => setField('downloadMeta', e.target.checked)}
                className="rounded border-slate-300 text-blue-600"
              />
              启用元数据同步
            </label>
          </div>

          {state.downloadMeta && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  本地与云端冲突策略
                </label>
                <select
                  value={state.conflictPolicy}
                  onChange={(e) => setField('conflictPolicy', e.target.value as MetaConflictPolicy)}
                  className={selectCls}
                >
                  <option value="keep_local">保留本地（仅补全本地缺失项）</option>
                  <option value="cloud_overwrite">云端覆盖本地（以网盘最新版本为准）</option>
                  <option value="newer_wins">按修改时间较新者胜出</option>
                  <option value="local_upload">本地覆盖回传云端（需账号非只读）</option>
                </select>
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  元数据下载来源
                </label>
                <select
                  value={state.metaSource}
                  onChange={(e) => setField('metaSource', e.target.value as MetaDownloadSource)}
                  className={selectCls}
                >
                  <option value="drive_api">Google Drive API 直下（支持多 SA 并发）</option>
                  <option value="local_mount">本地挂载目录拷贝（省 API 配额）</option>
                </select>
              </div>
              {state.metaSource === 'drive_api' && (
                <div className="sm:col-span-2">
                  <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                    元数据 API 并发数
                  </label>
                  <div className="flex flex-wrap items-center gap-2.5">
                    <input
                      type="number"
                      min={1}
                      value={state.concurrency}
                      onChange={(e) =>
                        setField('concurrency', Math.max(1, Number(e.target.value) || 1))
                      }
                      className={`${inputCls} w-28 font-mono text-xs`}
                    />
                    <span className="text-[11px] text-ink-muted">自动调度绑定 SA 号池并发拉取</span>
                  </div>
                </div>
              )}
              <div
                className={
                  state.conflictPolicy === 'local_upload' || state.conflictPolicy === 'newer_wins'
                    ? ''
                    : 'sm:col-span-2'
                }
              >
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  元数据扩展名
                </label>
                <input
                  value={state.metaExts}
                  onChange={(e) => setField('metaExts', e.target.value)}
                  className={`${inputCls} font-mono text-xs`}
                />
              </div>
              {(state.conflictPolicy === 'local_upload' ||
                state.conflictPolicy === 'newer_wins') && (
                <div>
                  <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                    允许回传云端白名单
                  </label>
                  <input
                    value={state.uploadWhitelist}
                    onChange={(e) => setField('uploadWhitelist', e.target.value)}
                    className={`${inputCls} font-mono text-xs`}
                  />
                </div>
              )}
            </div>
          )}
        </div>

        {/* Collapsible Advanced STRM & Filter Options */}
        <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 overflow-hidden">
          <button
            type="button"
            onClick={() => dispatch({ type: 'TOGGLE_ADVANCED' })}
            className="w-full flex items-center justify-between px-3.5 py-2.5 bg-slate-50/70 dark:bg-zinc-900/70 text-xs font-medium text-slate-700 dark:text-zinc-300 hover:bg-slate-100/70 dark:hover:bg-zinc-800/70 transition-colors"
          >
            <span className="inline-flex items-center gap-1.5">
              <SlidersHorizontal className="h-3.5 w-3.5 text-ink-muted" />
              高级 STRM 与过滤参数（模式、链接格式、扩展名、最小体积、排除词）
            </span>
            {state.showAdvanced ? (
              <ChevronDown className="h-4 w-4" />
            ) : (
              <ChevronRight className="h-4 w-4" />
            )}
          </button>

          {state.showAdvanced && (
            <div className="p-3.5 grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3 border-t border-slate-200/80 dark:border-zinc-800">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  STRM 模式
                </label>
                <select
                  value={state.strmMode}
                  onChange={(e) => setField('strmMode', e.target.value as StrmMode)}
                  className={selectCls}
                >
                  <option value="local">本地挂载路径 (local)</option>
                  <option value="cloud">云端直链 URL (cloud)</option>
                </select>
              </div>
              {state.strmMode === 'cloud' && (
                <>
                  <div>
                    <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                      直链格式
                    </label>
                    <select
                      value={state.cloudLinkType}
                      onChange={(e) => setField('cloudLinkType', e.target.value as CloudLinkType)}
                      className={selectCls}
                    >
                      <option value="cd2">CloudDrive2</option>
                      <option value="alist">AList</option>
                      <option value="fastemby_redia">FastEmby / Redia</option>
                      <option value="custom">自定义</option>
                    </select>
                  </div>
                  <div>
                    <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                      直链基础 URL
                    </label>
                    <input
                      value={state.cloudBaseUrl}
                      onChange={(e) => setField('cloudBaseUrl', e.target.value)}
                      placeholder="http://127.0.0.1:19798/static/..."
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </div>
                  <div>
                    <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                      URL 后缀参数
                    </label>
                    <input
                      value={state.cloudUrlSuffix}
                      onChange={(e) => setField('cloudUrlSuffix', e.target.value)}
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </div>
                </>
              )}
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  最小视频体积 (MB)
                </label>
                <input
                  type="number"
                  min={0}
                  value={state.minVideoSizeMb}
                  onChange={(e) => setField('minVideoSizeMb', Number(e.target.value))}
                  className={inputCls}
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  路径剥离前缀
                </label>
                <input
                  value={state.strmStripPrefix}
                  onChange={(e) => setField('strmStripPrefix', e.target.value)}
                  placeholder="选填"
                  className={`${inputCls} font-mono text-xs`}
                />
              </div>
              <div className="sm:col-span-2">
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  视频扩展名
                </label>
                <input
                  value={state.strmExts}
                  onChange={(e) => setField('strmExts', e.target.value)}
                  className={`${inputCls} font-mono text-xs`}
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  排除关键词（逗号分隔）
                </label>
                <input
                  value={state.excludeKeywords}
                  onChange={(e) => setField('excludeKeywords', e.target.value)}
                  placeholder="sample,trailer"
                  className={inputCls}
                />
              </div>
              <div className="sm:col-span-2 lg:col-span-3 flex flex-wrap items-center gap-5 pt-1">
                <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={state.forceOverwriteStrm}
                    onChange={(e) => setField('forceOverwriteStrm', e.target.checked)}
                    className="rounded border-slate-300 text-blue-600"
                  />
                  强制覆盖已存在的同名 STRM
                </label>
                <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={state.skipBdmv}
                    onChange={(e) => setField('skipBdmv', e.target.checked)}
                    className="rounded border-slate-300 text-blue-600"
                  />
                  跳过 BDMV / DVD 碎片文件
                </label>
              </div>
            </div>
          )}
        </div>

        {/* Dry-Run / Execution Result Report */}
        {state.result && (
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 overflow-hidden">
            <div
              className={`flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 text-xs font-medium border-b border-slate-200 dark:border-zinc-800 ${
                state.result.dry_run
                  ? 'bg-blue-50/70 dark:bg-blue-950/30 text-blue-700 dark:text-blue-300'
                  : 'bg-emerald-50/70 dark:bg-emerald-950/30 text-emerald-700 dark:text-emerald-300'
              }`}
            >
              <span>
                {state.result.dry_run ? '预演结果（未写入磁盘）' : '同步执行完成'} · 目标：
                {state.result.output_dir}
              </span>
              <span className="font-mono">
                STRM +{state.result.strm_created}/~{state.result.strm_updated} · 元数据 ↓
                {state.result.meta_downloaded}/↑
                {state.result.meta_uploaded} · 跳过 {state.result.skipped}
                {state.result.failed > 0 ? ` · 失败 ${state.result.failed}` : ''}
              </span>
            </div>
            {(state.result.messages.length > 0 || state.result.errors.length > 0) && (
              <div className="max-h-40 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/70 text-[11px] font-mono">
                {state.result.errors.map((err, i) => (
                  <div
                    key={`e-${i}`}
                    className="px-3.5 py-1.5 text-red-600 dark:text-red-400 bg-red-50/40 dark:bg-red-950/20"
                  >
                    [失败] {err}
                  </div>
                ))}
                {state.result.messages.map((m, i) => {
                  const [line1, line2] = m.split('\n');
                  return (
                    <div key={`m-${i}`} className="px-3.5 py-1.5 space-y-0.5">
                      <div className="text-slate-700 dark:text-zinc-200 break-all">{line1}</div>
                      {line2 && (
                        <div className="text-emerald-600/90 dark:text-emerald-400/85 pl-3 break-all">
                          {line2}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </div>
    </Modal>
  );
}
