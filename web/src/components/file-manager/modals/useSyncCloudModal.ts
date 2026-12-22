import { useMemo, useReducer, useState } from 'react';
import type {
  CloudLinkType,
  MetaConflictPolicy,
  MetaDownloadSource,
  StrmMode,
} from '../../../types/config';
import type { FmEntry, FmSyncSelectedResp } from '../../../types/filemanager';
import type { SyncTask } from '../../../types/tasks';
import { fileManagerApi } from '../../../api/filemanager';
import { serializeNormalized } from '../../../hooks/useConfigDraft';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';

export type SyncPresetKey = 'task' | 'standard' | 'strm_only' | 'force_overwrite';

export interface SyncCloudFormFields {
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

export interface SyncCloudState extends SyncCloudFormFields {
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

function serializeSyncEditableFields(state: SyncCloudState): string {
  const { showAdvanced: _showAdvanced, running: _running, result: _result, ...editable } = state;
  return serializeNormalized(editable);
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

export function useSyncCloudModal({
  driveId,
  selectedItems,
  tasks,
  defaultOutputDir,
  onDone,
}: {
  driveId: string;
  selectedItems: FmEntry[];
  tasks: SyncTask[];
  defaultOutputDir?: string;
  onDone?: () => void;
}) {
  const driveTasks = useMemo(() => tasks.filter((t) => t.drive_id === driveId), [tasks, driveId]);
  const initialTask = driveTasks[0] || null;

  const [state, dispatch] = useReducer(
    syncCloudReducer,
    { initialTask, defaultOutputDir },
    createInitialSyncState
  );
  const [baselineSnapshot, setBaselineSnapshot] = useState(() =>
    serializeSyncEditableFields(state)
  );
  const currentSnapshot = useMemo(() => serializeSyncEditableFields(state), [state]);
  const isDirty = currentSnapshot !== baselineSnapshot;

  const setField = <K extends keyof SyncCloudFormFields>(
    field: K,
    value: SyncCloudFormFields[K]
  ) => {
    dispatch({ type: 'SET_FIELD', field, value } as SetSyncFieldAction);
  };

  const toggleAdvanced = () => {
    dispatch({ type: 'TOGGLE_ADVANCED' });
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
    const submittedSnapshot = currentSnapshot;
    dispatch({ type: 'SYNC_START' });
    try {
      const res = await fileManagerApi.fmSync({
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
          `预演完成：预计 STRM +${res.strm_created}/~${res.strm_updated}，元数据下载 ${res.meta_downloaded}/上传 ${res.meta_uploaded}`
        );
      } else {
        if (res.failed > 0) {
          notify('error', `同步完成（存在失败）：成功 ${res.succeeded}，失败 ${res.failed}`);
        } else {
          setBaselineSnapshot(submittedSnapshot);
          notify(
            'success',
            `同步完成：STRM +${res.strm_created}/~${res.strm_updated}，元数据下载 ${res.meta_downloaded}/上传 ${res.meta_uploaded}`
          );
        }
        onDone?.();
      }
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '同步失败'));
      dispatch({ type: 'SYNC_ERROR' });
    }
  };

  return {
    driveTasks,
    state,
    isDirty,
    setField,
    toggleAdvanced,
    applyPreset,
    handleTaskSelect,
    runSync,
  };
}
