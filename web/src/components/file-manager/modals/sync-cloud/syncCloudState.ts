import type {
  CloudLinkType,
  MetaConflictPolicy,
  MetaDownloadSource,
  StrmMode,
} from '../../../../types/config';
import type { FmSyncSelectedResp } from '../../../../types/filemanager';
import type { SyncTask } from '../../../../types/tasks';
import { serializeNormalized } from '../../../../hooks/useConfigDraft';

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

export type SetSyncFieldAction = {
  [K in keyof SyncCloudFormFields]: {
    type: 'SET_FIELD';
    field: K;
    value: SyncCloudFormFields[K];
  };
}[keyof SyncCloudFormFields];

export type SyncCloudAction =
  | SetSyncFieldAction
  | { type: 'TOGGLE_ADVANCED' }
  | { type: 'APPLY_PRESET'; preset: SyncPresetKey; task?: SyncTask }
  | { type: 'SELECT_TASK'; taskId: string; task?: SyncTask }
  | { type: 'SYNC_START' }
  | { type: 'SYNC_SUCCESS'; result: FmSyncSelectedResp }
  | { type: 'SYNC_ERROR' };

export function fieldsFromTask(t: SyncTask): Partial<SyncCloudState> {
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

export function createInitialSyncState({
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

export function serializeSyncEditableFields(state: SyncCloudState): string {
  const { showAdvanced: _showAdvanced, running: _running, result: _result, ...editable } = state;
  return serializeNormalized(editable);
}

export function syncCloudReducer(state: SyncCloudState, action: SyncCloudAction): SyncCloudState {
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
