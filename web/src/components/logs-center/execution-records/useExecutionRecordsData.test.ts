import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { authApi } from '../../../api/auth';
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

  it('aborts in-flight enrichment on manual reload and ignores AbortError from enrichment', async () => {
    let firstEnrichSignal: AbortSignal | undefined;
    const getMediaSpy = vi.spyOn(authApi, 'getDashboardMedia');
    installFetchRouter({
      'GET /api/history': () => [],
    });

    getMediaSpy
      .mockResolvedValueOnce(makeUnenrichedMedia(''))
      .mockImplementationOnce((opts) => {
        firstEnrichSignal = opts?.signal;
        return new Promise<DashboardMediaResp>(() => {});
      })
      .mockResolvedValueOnce({
        ...makeUnenrichedMedia('https://emby.local/reloaded.jpg'),
        emby_connected: true,
      });

    try {
      // Starting directly on media tab exercises null mediaData guards before first response arrives
      const { result } = renderHook(() => useExecutionRecordsData('media'));

      await waitFor(() => {
        expect(getMediaSpy).toHaveBeenCalledTimes(2);
      });
      expect(firstEnrichSignal?.aborted).toBe(false);

      // Calling loadRecords while enrichment is in flight aborts the previous enrichment controller
      act(() => {
        result.current.loadRecords(true);
      });
      expect(firstEnrichSignal?.aborted).toBe(true);

      await waitFor(() => {
        expect(result.current.mediaData?.recent_added[0]?.poster_url).toBe(
          'https://emby.local/reloaded.jpg'
        );
      });
    } finally {
      getMediaSpy.mockRestore();
    }
  });

  it('handles AbortError thrown during media enrichment without resetting enriched state', async () => {
    let rejectEnrich!: (err: unknown) => void;
    const enrichPromise = new Promise<DashboardMediaResp>((_resolve, reject) => {
      rejectEnrich = reject;
    });
    const getMediaSpy = vi.spyOn(authApi, 'getDashboardMedia');
    installFetchRouter({
      'GET /api/history': () => [],
    });
    getMediaSpy
      .mockResolvedValueOnce(makeUnenrichedMedia(''))
      .mockReturnValueOnce(enrichPromise)
      .mockResolvedValueOnce({
        ...makeUnenrichedMedia('https://emby.local/unexpected-retry.jpg'),
        emby_connected: true,
      });

    try {
      const { result, rerender } = renderHook(
        ({ tab }: { tab: RecordTabKey }) => useExecutionRecordsData(tab),
        { initialProps: { tab: 'batches' as RecordTabKey } }
      );

      await waitFor(() => {
        expect(result.current.mediaData).not.toBeNull();
      });

      rerender({ tab: 'media' });
      await waitFor(() => {
        expect(getMediaSpy).toHaveBeenCalledTimes(2);
      });

      await act(async () => {
        rejectEnrich(new DOMException('Aborted', 'AbortError'));
        await enrichPromise.catch(() => {});
        await Promise.resolve();
      });

      // Toggling away and back to media must not re-trigger enrichment when AbortError was ignored
      rerender({ tab: 'batches' });
      rerender({ tab: 'media' });
      expect(getMediaSpy).toHaveBeenCalledTimes(2);
    } finally {
      getMediaSpy.mockRestore();
    }
  });

  it('ignores loadRecords calls invoked after unmount without firing network requests', async () => {
    const calls = installFetchRouter({
      'GET /api/history': () => [],
      'GET /api/dashboard/media?include_emby=false&limit=200': () => makeUnenrichedMedia(''),
    });

    const { result, unmount } = renderHook(() => useExecutionRecordsData('batches'));
    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    const callsBeforeUnmount = calls.length;
    unmount();

    act(() => {
      result.current.loadRecords(true);
    });
    expect(calls.length).toBe(callsBeforeUnmount);
  });
});
