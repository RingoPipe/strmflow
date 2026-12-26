import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../../api/auth';
import type { DashboardMediaResp } from '../../types/dashboard';
import { resetDashboardMediaCache, useDashboardMedia } from './useDashboardMedia';

const SNAPSHOT_1: DashboardMediaResp = {
  emby_connected: true,
  emby_summaries: [],
  latest_items: [],
  recent_added: [],
  recent_deleted: [],
  today_added_count: 5,
  today_deleted_count: 1,
};

const SNAPSHOT_2: DashboardMediaResp = {
  ...SNAPSHOT_1,
  today_added_count: 9,
};

describe('useDashboardMedia', () => {
  afterEach(() => {
    resetDashboardMediaCache();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('fetches dashboard media immediately on mount and supports manual triggerMediaPoll', async () => {
    const getMediaSpy = vi
      .spyOn(authApi, 'getDashboardMedia')
      .mockResolvedValueOnce(SNAPSHOT_1)
      .mockResolvedValueOnce(SNAPSHOT_2);

    const { result } = renderHook(() => useDashboardMedia());

    await waitFor(() => {
      expect(result.current.loadingMedia).toBe(false);
    });
    expect(result.current.mediaData).toEqual(SNAPSHOT_1);
    expect(getMediaSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      result.current.triggerMediaPoll();
    });

    await waitFor(() => {
      expect(result.current.mediaData).toEqual(SNAPSHOT_2);
    });
    expect(result.current.loadingMedia).toBe(false);
    expect(getMediaSpy).toHaveBeenCalledTimes(2);
  });

  it('preserves previous snapshot on transient and UNAUTHORIZED errors', async () => {
    vi.spyOn(authApi, 'getDashboardMedia')
      .mockResolvedValueOnce(SNAPSHOT_1)
      .mockRejectedValueOnce(new Error('Network timeout'))
      .mockRejectedValueOnce(new Error('UNAUTHORIZED'));

    const { result } = renderHook(() => useDashboardMedia());

    await waitFor(() => {
      expect(result.current.mediaData).toEqual(SNAPSHOT_1);
    });

    // Transient error keeps previous mediaData
    await act(async () => {
      result.current.triggerMediaPoll();
    });
    await waitFor(() => {
      expect(result.current.loadingMedia).toBe(false);
    });
    expect(result.current.mediaData).toEqual(SNAPSHOT_1);

    // UNAUTHORIZED preserves previous snapshot and clears loading flag
    await act(async () => {
      result.current.triggerMediaPoll();
    });
    await waitFor(() => {
      expect(result.current.loadingMedia).toBe(false);
    });
    expect(result.current.mediaData).toEqual(SNAPSHOT_1);
  });

  it('ignores AbortError cleanly without throwing', async () => {
    vi.spyOn(authApi, 'getDashboardMedia').mockRejectedValueOnce(
      new DOMException('aborted', 'AbortError')
    );

    const { result } = renderHook(() => useDashboardMedia());

    await waitFor(() => {
      expect(result.current.loadingMedia).toBe(false);
    });
    expect(result.current.mediaData).toBeNull();
  });

  it('hydrates immediately from module SWR cache across remounts and supports force refresh', async () => {
    const getMediaSpy = vi
      .spyOn(authApi, 'getDashboardMedia')
      .mockResolvedValueOnce(SNAPSHOT_1)
      .mockResolvedValueOnce(SNAPSHOT_2)
      .mockResolvedValueOnce(SNAPSHOT_2);

    const first = renderHook(() => useDashboardMedia());
    await waitFor(() => {
      expect(first.result.current.mediaData).toEqual(SNAPSHOT_1);
    });
    first.unmount();

    // Remount shows cached SNAPSHOT_1 immediately without skeleton loading state
    const second = renderHook(() => useDashboardMedia());
    expect(second.result.current.mediaData).toEqual(SNAPSHOT_1);
    expect(second.result.current.loadingMedia).toBe(false);

    await waitFor(() => {
      expect(second.result.current.mediaData).toEqual(SNAPSHOT_2);
    });

    await act(async () => {
      second.result.current.triggerMediaPoll(true);
    });
    await waitFor(() => {
      expect(getMediaSpy).toHaveBeenCalledWith(expect.objectContaining({ force: true }));
    });
  });

  it('aborts in-flight response resolution after unmount and clears SWR cache on resetDashboardMediaCache', async () => {
    let resolvePending: ((value: DashboardMediaResp) => void) | undefined;
    const pendingPromise = new Promise<DashboardMediaResp>((resolve) => {
      resolvePending = resolve;
    });
    const getMediaSpy = vi
      .spyOn(authApi, 'getDashboardMedia')
      .mockReturnValueOnce(pendingPromise)
      .mockResolvedValueOnce(SNAPSHOT_2);

    const first = renderHook(() => useDashboardMedia());
    expect(first.result.current.loadingMedia).toBe(true);
    first.unmount();

    // Resolving after unmount (signal already aborted) must not populate the module cache
    await act(async () => {
      resolvePending?.(SNAPSHOT_1);
      await Promise.resolve();
    });

    const second = renderHook(() => useDashboardMedia());
    expect(second.result.current.mediaData).toBeNull();
    expect(second.result.current.loadingMedia).toBe(true);
    await waitFor(() => {
      expect(second.result.current.mediaData).toEqual(SNAPSHOT_2);
    });
    second.unmount();

    // Explicit cache reset starts next mount from loading state
    resetDashboardMediaCache();
    getMediaSpy.mockResolvedValueOnce(SNAPSHOT_1);
    const third = renderHook(() => useDashboardMedia());
    expect(third.result.current.mediaData).toBeNull();
    expect(third.result.current.loadingMedia).toBe(true);
    await waitFor(() => {
      expect(third.result.current.mediaData).toEqual(SNAPSHOT_1);
    });
  });

  it('ignores out-of-order stale responses when a newer poll finishes first', async () => {
    let resolveFirst: ((value: DashboardMediaResp) => void) | undefined;
    const firstPromise = new Promise<DashboardMediaResp>((resolve) => {
      resolveFirst = resolve;
    });

    vi.spyOn(authApi, 'getDashboardMedia')
      .mockReturnValueOnce(firstPromise)
      .mockResolvedValueOnce(SNAPSHOT_2);

    const { result } = renderHook(() => useDashboardMedia());
    expect(result.current.loadingMedia).toBe(true);

    await act(async () => {
      result.current.triggerMediaPoll();
    });

    await waitFor(() => {
      expect(result.current.mediaData).toEqual(SNAPSHOT_2);
      expect(result.current.loadingMedia).toBe(false);
    });

    await act(async () => {
      resolveFirst?.(SNAPSHOT_1);
      await Promise.resolve();
    });

    expect(result.current.mediaData).toEqual(SNAPSHOT_2);
    expect(result.current.loadingMedia).toBe(false);
  });

  it('prevents pre-reset in-flight responses from repopulating state or cache after resetDashboardMediaCache', async () => {
    let resolveInFlight: ((value: DashboardMediaResp) => void) | undefined;
    const inFlightPromise = new Promise<DashboardMediaResp>((resolve) => {
      resolveInFlight = resolve;
    });

    vi.spyOn(authApi, 'getDashboardMedia').mockReturnValueOnce(inFlightPromise);

    const { result, unmount } = renderHook(() => useDashboardMedia());
    expect(result.current.loadingMedia).toBe(true);

    resetDashboardMediaCache();

    await act(async () => {
      resolveInFlight?.(SNAPSHOT_1);
      await Promise.resolve();
    });

    expect(result.current.mediaData).toBeNull();
    expect(result.current.loadingMedia).toBe(false);
    unmount();

    vi.spyOn(authApi, 'getDashboardMedia').mockResolvedValueOnce(SNAPSHOT_2);
    const remount = renderHook(() => useDashboardMedia());
    expect(remount.result.current.mediaData).toBeNull();
    await waitFor(() => {
      expect(remount.result.current.mediaData).toEqual(SNAPSHOT_2);
    });
  });

  it('tracks mediaError on transient failures, clears on recovery, and ignores unmount rejections', async () => {
    let rejectInFlight: ((reason: unknown) => void) | undefined;
    const pendingReject = new Promise<DashboardMediaResp>((_resolve, reject) => {
      rejectInFlight = reject;
    });

    vi.spyOn(authApi, 'getDashboardMedia')
      .mockRejectedValueOnce(new Error('Emby unreachable'))
      .mockRejectedValueOnce('raw failure')
      .mockResolvedValueOnce(SNAPSHOT_1)
      .mockReturnValueOnce(pendingReject);

    const { result, unmount } = renderHook(() => useDashboardMedia());

    await waitFor(() => {
      expect(result.current.loadingMedia).toBe(false);
      expect(result.current.mediaError).toBe('Emby unreachable');
    });

    await act(async () => {
      result.current.triggerMediaPoll();
    });
    await waitFor(() => {
      expect(result.current.mediaError).toBe('加载媒体数据失败');
    });

    await act(async () => {
      result.current.triggerMediaPoll();
    });
    await waitFor(() => {
      expect(result.current.mediaData).toEqual(SNAPSHOT_1);
      expect(result.current.mediaError).toBeNull();
    });

    await act(async () => {
      result.current.triggerMediaPoll();
    });
    unmount();

    await act(async () => {
      rejectInFlight?.(new Error('late rejection after unmount'));
      await Promise.resolve();
    });
  });

  it('ignores stale rejections when a newer poll succeeds and guards against malformed payloads', async () => {
    let rejectFirst: ((reason: unknown) => void) | undefined;
    const firstPromise = new Promise<DashboardMediaResp>((_resolve, reject) => {
      rejectFirst = reject;
    });

    vi.spyOn(authApi, 'getDashboardMedia')
      .mockReturnValueOnce(firstPromise)
      .mockResolvedValueOnce(SNAPSHOT_1)
      .mockResolvedValueOnce(null as unknown as DashboardMediaResp);

    const { result } = renderHook(() => useDashboardMedia());

    await act(async () => {
      result.current.triggerMediaPoll();
    });
    await waitFor(() => {
      expect(result.current.mediaData).toEqual(SNAPSHOT_1);
      expect(result.current.mediaError).toBeNull();
    });

    await act(async () => {
      rejectFirst?.(new Error('stale timeout'));
      await Promise.resolve();
    });
    expect(result.current.mediaData).toEqual(SNAPSHOT_1);
    expect(result.current.mediaError).toBeNull();

    await act(async () => {
      result.current.triggerMediaPoll();
    });
    await waitFor(() => {
      expect(result.current.mediaError).toBe('媒体数据格式异常');
    });
    expect(result.current.mediaData).toEqual(SNAPSHOT_1);
  });

  it('does not leak force flag when triggerMediaPoll(true) is called while document is hidden', async () => {
    const getMediaSpy = vi
      .spyOn(authApi, 'getDashboardMedia')
      .mockResolvedValueOnce(SNAPSHOT_1)
      .mockResolvedValueOnce(SNAPSHOT_2);

    const { result } = renderHook(() => useDashboardMedia());
    await waitFor(() => {
      expect(result.current.mediaData).toEqual(SNAPSHOT_1);
    });

    try {
      Object.defineProperty(document, 'visibilityState', {
        value: 'hidden',
        configurable: true,
        writable: true,
      });
      document.dispatchEvent(new Event('visibilitychange'));

      act(() => {
        result.current.triggerMediaPoll(true);
      });
      expect(getMediaSpy).toHaveBeenCalledTimes(1);

      Object.defineProperty(document, 'visibilityState', {
        value: 'visible',
        configurable: true,
        writable: true,
      });
      await act(async () => {
        document.dispatchEvent(new Event('visibilitychange'));
        await Promise.resolve();
      });

      await waitFor(() => {
        expect(getMediaSpy).toHaveBeenCalledTimes(2);
      });
      expect(getMediaSpy.mock.calls[1]?.[0]).not.toHaveProperty('force');
    } finally {
      Object.defineProperty(document, 'visibilityState', {
        value: 'visible',
        configurable: true,
        writable: true,
      });
      document.dispatchEvent(new Event('visibilitychange'));
    }
  });
});
