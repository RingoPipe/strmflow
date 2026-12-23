import { describe, expect, it } from 'vitest';
import { makeFmEntry, makeTask } from '../../../../test/fixtures';
import type { FmSyncSelectedResp } from '../../../../types/filemanager';
import { buildSyncCloudPayload, formatSyncCloudResultNotification } from './syncCloudPayload';
import {
  createInitialSyncState,
  fieldsFromTask,
  serializeSyncEditableFields,
  syncCloudReducer,
} from './syncCloudState';

function makeSyncResp(overrides: Partial<FmSyncSelectedResp> = {}): FmSyncSelectedResp {
  return {
    dry_run: false,
    output_dir: '/data/strm/Movies',
    succeeded: 2,
    failed: 0,
    strm_created: 2,
    strm_updated: 1,
    meta_downloaded: 3,
    meta_uploaded: 1,
    skipped: 0,
    messages: [],
    errors: [],
    ...overrides,
  };
}

describe('syncCloudState', () => {
  it('maps optional task fields with safe fallbacks via fieldsFromTask', () => {
    const task = makeTask({
      id: 'task-sparse',
      strm_mode: 'cloud',
      cloud_link_type: 'alist',
      cloud_base_url: '',
      cloud_url_suffix: '',
      strm_strip_prefix: '',
      strm_exts: '',
      min_video_size_mb: 0,
      exclude_keywords: '',
      skip_bdmv_fragments: false,
      force_overwrite_strm: true,
      download_missing_meta: false,
      meta_download_source: 'drive_api',
      meta_exts: '',
      conflict_policy: 'newer_wins',
      upload_meta_whitelist: '',
      num_threads: 0,
    });

    expect(fieldsFromTask(task)).toEqual({
      localMountRoot: '',
      strmMode: 'cloud',
      cloudLinkType: 'alist',
      cloudBaseUrl: '',
      cloudUrlSuffix: '',
      strmStripPrefix: '',
      strmExts: '',
      minVideoSizeMb: 0,
      excludeKeywords: '',
      skipBdmv: false,
      forceOverwriteStrm: true,
      downloadMeta: false,
      metaSource: 'drive_api',
      metaExts: '',
      conflictPolicy: 'newer_wins',
      uploadWhitelist: '',
      concurrency: 0,
    });
  });

  it('ignores view and runtime fields when serializing editable snapshot', () => {
    const base = createInitialSyncState({ initialTask: null, defaultOutputDir: '/data/strm' });
    const withRuntimeChanges = {
      ...base,
      showAdvanced: true,
      running: true,
      result: makeSyncResp(),
    };

    expect(serializeSyncEditableFields(base)).toBe(serializeSyncEditableFields(withRuntimeChanges));

    const withEditableChange = { ...base, outputDir: '/data/strm/other' };
    expect(serializeSyncEditableFields(base)).not.toBe(
      serializeSyncEditableFields(withEditableChange)
    );
  });

  it('keeps existing fields when APPLY_PRESET task or SELECT_TASK has no task payload', () => {
    const initial = createInitialSyncState({ initialTask: null, defaultOutputDir: '/data/strm' });
    const withResult = { ...initial, result: makeSyncResp() };

    const afterTaskPresetWithoutTask = syncCloudReducer(withResult, {
      type: 'APPLY_PRESET',
      preset: 'task',
      task: undefined,
    });
    expect(afterTaskPresetWithoutTask).toMatchObject({
      preset: 'task',
      result: null,
      outputDir: '/data/strm',
      downloadMeta: true,
    });

    const afterSelectMissingTask = syncCloudReducer(withResult, {
      type: 'SELECT_TASK',
      taskId: 'unknown-id',
      task: undefined,
    });
    expect(afterSelectMissingTask).toMatchObject({
      taskId: 'unknown-id',
      result: null,
      preset: 'standard',
    });
  });

  it('transitions running and result flags across SYNC_START, SYNC_SUCCESS, and SYNC_ERROR', () => {
    const initial = createInitialSyncState({ initialTask: null });
    const started = syncCloudReducer(initial, { type: 'SYNC_START' });
    expect(started.running).toBe(true);

    const resp = makeSyncResp({ strm_created: 5 });
    const succeeded = syncCloudReducer(started, { type: 'SYNC_SUCCESS', result: resp });
    expect(succeeded.running).toBe(false);
    expect(succeeded.result).toBe(resp);

    const errored = syncCloudReducer(started, { type: 'SYNC_ERROR' });
    expect(errored.running).toBe(false);
    expect(errored.result).toBeNull();
  });
});

describe('syncCloudPayload', () => {
  it('trims string fields, omits blank local_mount_root, and clamps concurrency to >= 1', () => {
    const state = {
      ...createInitialSyncState({ initialTask: null }),
      taskId: 'task-1',
      outputDir: '  /Media/strm  ',
      localMountRoot: '   ',
      cloudBaseUrl: '  https://cd2.local  ',
      cloudUrlSuffix: '  ?raw=1  ',
      strmStripPrefix: '  /cloud  ',
      strmExts: '  .mkv,.mp4  ',
      minVideoSizeMb: Number.NaN,
      excludeKeywords: '  sample,trailer  ',
      metaExts: '  .nfo,.jpg  ',
      uploadWhitelist: '  .nfo  ',
      concurrency: 0,
    };

    const payload = buildSyncCloudPayload({
      driveId: 'drv-1',
      selectedItems: [makeFmEntry({ id: 'a' }), makeFmEntry({ id: 'b' })],
      state,
      dryRun: true,
    });

    expect(payload).toMatchObject({
      drive_id: 'drv-1',
      item_ids: ['a', 'b'],
      task_id: 'task-1',
      output_dir: '/Media/strm',
      local_mount_root: undefined,
      dry_run: true,
      cloud_base_url: 'https://cd2.local',
      cloud_url_suffix: '?raw=1',
      strm_strip_prefix: '/cloud',
      strm_exts: '.mkv,.mp4',
      min_video_size_mb: 0,
      exclude_keywords: 'sample,trailer',
      meta_exts: '.nfo,.jpg',
      upload_meta_whitelist: '.nfo',
      concurrency: 1,
    });
  });

  it('formats notifications for dry-run, clean success, and partial failure', () => {
    const dryRunRes = makeSyncResp({
      dry_run: true,
      strm_created: 4,
      strm_updated: 2,
      meta_downloaded: 1,
      meta_uploaded: 0,
    });
    expect(formatSyncCloudResultNotification(dryRunRes, true)).toEqual({
      type: 'info',
      message: '预演完成：预计 STRM +4/~2，元数据下载 1/上传 0',
      shouldResetBaseline: false,
    });

    const partialFailRes = makeSyncResp({ succeeded: 3, failed: 2 });
    expect(formatSyncCloudResultNotification(partialFailRes, false)).toEqual({
      type: 'error',
      message: '同步完成（存在失败）：成功 3，失败 2',
      shouldResetBaseline: false,
    });

    const cleanRes = makeSyncResp({
      failed: 0,
      strm_created: 5,
      strm_updated: 1,
      meta_downloaded: 2,
      meta_uploaded: 3,
    });
    expect(formatSyncCloudResultNotification(cleanRes, false)).toEqual({
      type: 'success',
      message: '同步完成：STRM +5/~1，元数据下载 2/上传 3',
      shouldResetBaseline: true,
    });
  });
});
