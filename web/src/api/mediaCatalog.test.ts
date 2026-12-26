import { describe, expect, it, vi, beforeEach } from 'vitest';
import type { MediaMigrationRule } from '../types/mediaCatalog';
import { mediaCatalogApi } from './mediaCatalog';
import * as client from './client';

function makeRule(overrides: Partial<MediaMigrationRule> = {}): MediaMigrationRule {
  return {
    id: 'r1',
    name: 'R1',
    enabled: true,
    src_task_id: 't1',
    dst_task_id: 't2',
    dst_subpath: '',
    granularity: 'season',
    completion_scope: 'season_ended',
    version_policy: 'all_versions',
    preferred_groups: [],
    quiet_days: 0,
    conflict_policy: 'skip_existing',
    refresh_emby: true,
    refresh_rclone: true,
    execution_mode: 'approval',
    cron_expr: '0 4 * * *',
    last_summary: '',
    ...overrides,
  };
}

describe('mediaCatalogApi', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it('calls all catalog and rule endpoints with encoded params and forwards AbortSignal', async () => {
    const reqSpy = vi.spyOn(client, 'req').mockResolvedValue({});
    const controller = new AbortController();

    await mediaCatalogApi.listEntries('task/1', true, { signal: controller.signal });
    expect(reqSpy).toHaveBeenLastCalledWith(
      '/api/media-catalog/entries?task_id=task%2F1&refresh=true',
      { signal: controller.signal }
    );

    await mediaCatalogApi.listEntries('t1');
    expect(reqSpy).toHaveBeenLastCalledWith('/api/media-catalog/entries?task_id=t1', {
      signal: undefined,
    });

    await mediaCatalogApi.getEntryDetail('t1', 'f/1', true, { signal: controller.signal });
    expect(reqSpy).toHaveBeenLastCalledWith('/api/media-catalog/entry/t1/f%2F1?refresh=true', {
      signal: controller.signal,
    });

    await mediaCatalogApi.getEntryDetail('t1', 'f1');
    expect(reqSpy).toHaveBeenLastCalledWith('/api/media-catalog/entry/t1/f1', {
      signal: undefined,
    });

    await mediaCatalogApi.saveOverride({
      task_id: 't1',
      folder_id: 'f1',
      grouping_mode: 'tmdb_default',
    });
    expect(reqSpy).toHaveBeenLastCalledWith(
      '/api/media-catalog/override',
      expect.objectContaining({ method: 'PUT' })
    );

    await mediaCatalogApi.migrate({
      src_task_id: 't1',
      dst_task_id: 't2',
      conflict_policy: 'skip_existing',
      shared_meta_mode: 'copy',
      refresh_emby: true,
      refresh_rclone: true,
      items: [{ folder_id: 'f1', granularity: 'series' }],
    });
    expect(reqSpy).toHaveBeenLastCalledWith(
      '/api/media-catalog/migrate',
      expect.objectContaining({ method: 'POST' })
    );

    await mediaCatalogApi.mergeVersions({
      task_id: 't1',
      file_ids: ['f1', 'f2'],
      source_release_groups: ['A&B', 'A@B'],
      target_release_group: 'A&B',
      refresh_emby: true,
    });
    expect(reqSpy).toHaveBeenLastCalledWith(
      '/api/media-catalog/merge-versions',
      expect.objectContaining({ method: 'POST' })
    );

    await mediaCatalogApi.listRules({ signal: controller.signal });
    expect(reqSpy).toHaveBeenLastCalledWith('/api/media-catalog/rules', {
      signal: controller.signal,
    });

    await mediaCatalogApi.createRule({ name: 'R1' });
    expect(reqSpy).toHaveBeenLastCalledWith(
      '/api/media-catalog/rules',
      expect.objectContaining({ method: 'POST' })
    );

    await mediaCatalogApi.updateRule('r/1', makeRule({ id: 'r/1' }));
    expect(reqSpy).toHaveBeenLastCalledWith(
      '/api/media-catalog/rules/r%2F1',
      expect.objectContaining({ method: 'PUT' })
    );

    await mediaCatalogApi.deleteRule('r/1');
    expect(reqSpy).toHaveBeenLastCalledWith('/api/media-catalog/rules/r%2F1', { method: 'DELETE' });

    await mediaCatalogApi.runRule('r1');
    expect(reqSpy).toHaveBeenLastCalledWith(
      '/api/media-catalog/rules/r1/run',
      expect.objectContaining({ method: 'POST', body: JSON.stringify({ dry_run: false }) })
    );

    await mediaCatalogApi.runRule('r1', true);
    expect(reqSpy).toHaveBeenLastCalledWith(
      '/api/media-catalog/rules/r1/run',
      expect.objectContaining({ method: 'POST', body: JSON.stringify({ dry_run: true }) })
    );
  });
});
