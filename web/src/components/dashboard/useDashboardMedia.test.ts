import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../../api/auth';
import type { DashboardMediaResp } from '../../types';
import { useDashboardMedia } from './useDashboardMedia';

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

  it('preserves previous snapshot on transient errors and invokes onUnauthorized on UNAUTHORIZED', async () => {
    const onUnauthorized = vi.fn();
    vi.spyOn(authApi, 'getDashboardMedia')
      .mockResolvedValueOnce(SNAPSHOT_1)
      .mockRejectedValueOnce(new Error('Network timeout'))
      .mockRejectedValueOnce(new Error('UNAUTHORIZED'));

    const { result } = renderHook(() => useDashboardMedia(onUnauthorized));

    await waitFor(() => {
      expect(result.current.mediaData).toEqual(SNAPSHOT_1);
    });

    // Transient error keeps previous mediaData and does not call onUnauthorized
    await act(async () => {
      result.current.triggerMediaPoll();
    });
    await waitFor(() => {
      expect(result.current.loadingMedia).toBe(false);
    });
    expect(result.current.mediaData).toEqual(SNAPSHOT_1);
    expect(onUnauthorized).not.toHaveBeenCalled();

    // UNAUTHORIZED triggers callback while preserving previous snapshot
    await act(async () => {
      result.current.triggerMediaPoll();
    });
    await waitFor(() => {
      expect(onUnauthorized).toHaveBeenCalledTimes(1);
    });
    expect(result.current.mediaData).toEqual(SNAPSHOT_1);
    expect(result.current.loadingMedia).toBe(false);
  });

  it('ignores AbortError without calling onUnauthorized', async () => {
    const onUnauthorized = vi.fn();
    vi.spyOn(authApi, 'getDashboardMedia').mockRejectedValueOnce(
      new DOMException('aborted', 'AbortError')
    );

    const { result } = renderHook(() => useDashboardMedia(onUnauthorized));

    await waitFor(() => {
      expect(result.current.loadingMedia).toBe(false);
    });
    expect(onUnauthorized).not.toHaveBeenCalled();
    expect(result.current.mediaData).toBeNull();
  });
});
