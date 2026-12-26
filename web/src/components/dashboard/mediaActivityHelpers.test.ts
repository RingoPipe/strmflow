import { describe, expect, it } from 'vitest';
import type { MediaActivityRecord } from '../../types/dashboard';
import { formatActivityTimestamp, getActivityRowPresentation } from './mediaActivityHelpers';

function makeRecord(overrides: Partial<MediaActivityRecord> = {}): MediaActivityRecord {
  return {
    id: 1,
    created_at: '2026-05-01T10:30:00Z',
    task_id: 'task-1',
    task_name: 'Anime Sync',
    action: 'added',
    media_title: 'Frieren',
    episode_label: 'S01E01',
    file_name: 'Frieren.S01E01.mkv',
    rel_path: '/Anime/Frieren/S01E01.mkv',
    file_size: 1024,
    meta_gc_count: 0,
    poster_url: null,
    emby_web_url: null,
    ...overrides,
  };
}

describe('getActivityRowPresentation', () => {
  it('computes added and updated presentation metadata', () => {
    const added = getActivityRowPresentation(makeRecord({ action: 'added' }), 'added');
    expect(added.tone).toBe('add');
    expect(added.statusLabel).toBe('新增入库');
    expect(added.dotClassName).toBe('bg-surface-success-solid');
    expect(added.fullPathLabel).toBe('/Anime/Frieren/S01E01.mkv');
    expect(added.canExpandPath).toBe(true);

    const updated = getActivityRowPresentation(makeRecord({ action: 'updated' }), 'added');
    expect(updated.tone).toBe('add');
    expect(updated.statusLabel).toBe('洗版更新');
    expect(updated.dotClassName).toBe('bg-ink-muted');
  });

  it('computes deleted, folder_deleted, and spared presentation metadata', () => {
    const deleted = getActivityRowPresentation(makeRecord({ action: 'deleted' }), 'deleted');
    expect(deleted.tone).toBe('del');
    expect(deleted.statusLabel).toBe('单集移除');
    expect(deleted.dotClassName).toBe('bg-surface-danger-solid');

    const folderDeleted = getActivityRowPresentation(
      makeRecord({ action: 'folder_deleted' }),
      'deleted'
    );
    expect(folderDeleted.tone).toBe('del');
    expect(folderDeleted.statusLabel).toBe('整目录合并移除');
    expect(folderDeleted.dotClassName).toBe('bg-surface-danger-solid');

    const spared = getActivityRowPresentation(makeRecord({ action: 'spared' }), 'deleted');
    expect(spared.tone).toBe('warn');
    expect(spared.statusLabel).toBe('同名保护');
    expect(spared.dotClassName).toBe('bg-surface-warning-solid');
  });

  it('disables path expansion when secondary label equals full path or path is empty', () => {
    const sameLabel = getActivityRowPresentation(
      makeRecord({
        action: 'folder_deleted',
        file_name: 'ShortDir',
        rel_path: 'ShortDir',
      }),
      'deleted'
    );
    expect(sameLabel.canExpandPath).toBe(false);

    const emptyPath = getActivityRowPresentation(
      makeRecord({ file_name: '', rel_path: '' }),
      'added'
    );
    expect(emptyPath.fullPathLabel).toBe('');
    expect(emptyPath.canExpandPath).toBe(false);

    const fileNameFallback = getActivityRowPresentation(
      makeRecord({
        rel_path: '',
        file_name: 'Frieren.S01E01.1080p.mkv',
        release_summary: '1080p',
      }),
      'added'
    );
    expect(fileNameFallback.fullPathLabel).toBe('Frieren.S01E01.1080p.mkv');
    expect(fileNameFallback.canExpandPath).toBe(true);

    const matchingReleaseSummary = getActivityRowPresentation(
      makeRecord({
        rel_path: 'Anime/Ep01.mkv',
        release_summary: 'Anime/Ep01.mkv',
      }),
      'added'
    );
    expect(matchingReleaseSummary.canExpandPath).toBe(false);
  });

  it('formats valid timestamps and falls back to dash for missing or invalid timestamps', () => {
    const nowMs = Date.parse('2026-05-01T10:35:00Z');
    expect(formatActivityTimestamp('2026-05-01T10:30:00Z', nowMs)).toBe('5 分钟前');
    expect(formatActivityTimestamp('', nowMs)).toBe('-');
    expect(formatActivityTimestamp('   ', nowMs)).toBe('-');
    expect(formatActivityTimestamp(null, nowMs)).toBe('-');
    expect(formatActivityTimestamp(undefined, nowMs)).toBe('-');
    expect(formatActivityTimestamp('not-a-timestamp', nowMs)).toBe('-');
  });
});
