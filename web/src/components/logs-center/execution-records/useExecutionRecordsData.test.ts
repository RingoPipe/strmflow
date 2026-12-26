import { renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { DashboardMediaResp } from '../../../types/dashboard';
import { installFetchRouter, jsonResponse } from '../../../test/fixtures';
import type { RecordTabKey } from '../logsCenterTypes';
import { useExecutionRecordsData } from './useExecutionRecordsData';

function makeUnenrichedMedia(posterUrl = ''): DashboardMediaResp {
  return {
    emby_connected: false,
    emby_summaries: [],
    latest_items: [],
    recent_added: [
      {
        id: 1,
        created_at: '2026-01-02T12:00:00Z',
        task_id: 'task-1',
        task_name: 'Movies Sync',
        action: 'added',
        media_title: 'Dune',
        episode_label: '',
        file_name: 'Dune.mkv',
        rel_path: 'Movies/Dune.strm',
        file_size: 2048,
        meta_gc_count: 0,
        poster_url: posterUrl,
        emby_web_url: '',
      },
    ],
    recent_deleted: [],
    today_added_count: 1,
    today_deleted_count: 0,
  };
}

describe('useExecutionRecordsData', () => {
  it('lazily enriches media with Emby posters when switching to media tab', async () => {
    const calls = installFetchRouter({
      'GET /api/history': () => [],
      'GET /api/dashboard/media?include_emby=false&limit=200': () => makeUnenrichedMedia(''),
      'GET /api/dashboard/media?limit=200': () => ({
        ...makeUnenrichedMedia('https://emby.local/poster.jpg'),
        emby_connected: true,
      }),
    });

    const { result, rerender } = renderHook(
      ({ tab }: { tab: RecordTabKey }) => useExecutionRecordsData(tab),
      { initialProps: { tab: 'batches' as RecordTabKey } }
    );

    await waitFor(() => {
      expect(result.current.mediaData?.recent_added[0]?.poster_url).toBe('');
    });
    expect(calls.some((c) => c.url === '/api/dashboard/media?limit=200')).toBe(false);

    rerender({ tab: 'media' });

    await waitFor(() => {
      expect(result.current.mediaData?.recent_added[0]?.poster_url).toBe(
        'https://emby.local/poster.jpg'
      );
    });
    expect(result.current.mediaData?.emby_connected).toBe(true);
  });

  it('allows retrying Emby enrichment if the enrichment request fails', async () => {
    let failEnrich = true;
    const calls = installFetchRouter({
      'GET /api/history': () => [],
      'GET /api/dashboard/media?include_emby=false&limit=200': () => makeUnenrichedMedia(''),
      'GET /api/dashboard/media?limit=200': () => {
        if (failEnrich) {
          return jsonResponse({ error: 'emby timeout' }, 504);
        }
        return {
          ...makeUnenrichedMedia('https://emby.local/retry.jpg'),
          emby_connected: true,
        };
      },
    });

    const { result, rerender } = renderHook(
      ({ tab }: { tab: RecordTabKey }) => useExecutionRecordsData(tab),
      { initialProps: { tab: 'batches' as RecordTabKey } }
    );

    await waitFor(() => {
      expect(result.current.mediaData).not.toBeNull();
    });

    rerender({ tab: 'media' });
    await waitFor(() => {
      expect(calls.filter((c) => c.url === '/api/dashboard/media?limit=200')).toHaveLength(1);
    });

    failEnrich = false;
    rerender({ tab: 'batches' });
    rerender({ tab: 'media' });

    await waitFor(() => {
      expect(result.current.mediaData?.recent_added[0]?.poster_url).toBe(
        'https://emby.local/retry.jpg'
      );
    });
  });

  it('skips Emby enrichment when media records are empty or already have posters', async () => {
    const calls = installFetchRouter({
      'GET /api/history': () => [],
      'GET /api/dashboard/media?include_emby=false&limit=200': () =>
        makeUnenrichedMedia('https://emby.local/existing.jpg'),
      'GET /api/dashboard/media?limit=200': () => ({
        ...makeUnenrichedMedia('https://emby.local/should-not-fetch.jpg'),
        emby_connected: true,
      }),
    });

    const { result, rerender } = renderHook(
      ({ tab }: { tab: RecordTabKey }) => useExecutionRecordsData(tab),
      { initialProps: { tab: 'batches' as RecordTabKey } }
    );

    await waitFor(() => {
      expect(result.current.mediaData?.recent_added[0]?.poster_url).toBe(
        'https://emby.local/existing.jpg'
      );
    });

    rerender({ tab: 'media' });
    expect(calls.some((c) => c.url === '/api/dashboard/media?limit=200')).toBe(false);
  });

  it('resets mediaEnrichedRef when switching away before in-flight enrichment settles', async () => {
    let resolveFirstEnrich!: (resp: Response) => void;
    let enrichCount = 0;
    const calls = installFetchRouter({
      'GET /api/history': () => [],
      'GET /api/dashboard/media?include_emby=false&limit=200': () => makeUnenrichedMedia(''),
      'GET /api/dashboard/media?limit=200': () => {
        enrichCount += 1;
        if (enrichCount === 1) {
          return new Promise<Response>((resolve) => {
            resolveFirstEnrich = resolve;
          });
        }
        return {
          ...makeUnenrichedMedia('https://emby.local/after-cancel.jpg'),
          emby_connected: true,
        };
      },
    });

    const { result, rerender } = renderHook(
      ({ tab }: { tab: RecordTabKey }) => useExecutionRecordsData(tab),
      { initialProps: { tab: 'batches' as RecordTabKey } }
    );

    await waitFor(() => {
      expect(result.current.mediaData).not.toBeNull();
    });

    // Trigger enrichment, then switch back to batches before it settles
    rerender({ tab: 'media' });
    await waitFor(() => {
      expect(calls.filter((c) => c.url === '/api/dashboard/media?limit=200')).toHaveLength(1);
    });
    rerender({ tab: 'batches' });

    // Resolve stale aborted request safely
    resolveFirstEnrich(
      jsonResponse({
        ...makeUnenrichedMedia('https://emby.local/stale.jpg'),
        emby_connected: true,
      })
    );

    // Switching back to media retries enrichment cleanly
    rerender({ tab: 'media' });
    await waitFor(() => {
      expect(result.current.mediaData?.recent_added[0]?.poster_url).toBe(
        'https://emby.local/after-cancel.jpg'
      );
    });
    expect(calls.filter((c) => c.url === '/api/dashboard/media?limit=200')).toHaveLength(2);
  });
});
