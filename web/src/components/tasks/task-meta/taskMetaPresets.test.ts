import { describe, expect, it } from 'vitest';
import { makeTask } from '../../../test/fixtures';
import {
  applyMetaDownloadSourceChange,
  canDownloadTaskMeta,
  normalizeMaxMetaSizeMb,
  TASK_META_PRESETS,
} from './taskMetaPresets';

describe('taskMetaPresets', () => {
  it('defines all four metadata quick presets', () => {
    expect(TASK_META_PRESETS.map((p) => p.label)).toEqual([
      '本地优先 (默认)',
      '对齐网盘',
      '双向回传',
      '仅 STRM (不拉元数据)',
    ]);
  });

  it('computes canDownloadTaskMeta from download_missing_meta and conflict_policy', () => {
    expect(
      canDownloadTaskMeta({ download_missing_meta: true, conflict_policy: 'keep_local' })
    ).toBe(true);
    expect(
      canDownloadTaskMeta({ download_missing_meta: false, conflict_policy: 'cloud_overwrite' })
    ).toBe(true);
    expect(
      canDownloadTaskMeta({ download_missing_meta: false, conflict_policy: 'newer_wins' })
    ).toBe(true);
    expect(
      canDownloadTaskMeta({ download_missing_meta: false, conflict_policy: 'keep_local' })
    ).toBe(false);
    expect(
      canDownloadTaskMeta({ download_missing_meta: false, conflict_policy: 'local_upload' })
    ).toBe(false);
  });

  it('updates meta download source and toggles download_missing_meta', () => {
    const base = makeTask({ download_missing_meta: true, meta_download_source: 'drive_api' });

    expect(applyMetaDownloadSourceChange(base, 'off')).toEqual(
      expect.objectContaining({
        download_missing_meta: false,
        meta_download_source: 'drive_api',
      })
    );

    expect(
      applyMetaDownloadSourceChange({ ...base, download_missing_meta: false }, 'local_mount')
    ).toEqual(
      expect.objectContaining({
        download_missing_meta: true,
        meta_download_source: 'local_mount',
      })
    );
  });

  it('clamps max_meta_size_mb to non-negative integers', () => {
    expect(normalizeMaxMetaSizeMb('250')).toBe(250);
    expect(normalizeMaxMetaSizeMb('-10')).toBe(0);
    expect(normalizeMaxMetaSizeMb('')).toBe(0);
    expect(normalizeMaxMetaSizeMb('not-a-number')).toBe(0);
  });
});
