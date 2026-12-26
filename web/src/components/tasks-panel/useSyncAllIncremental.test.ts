import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../api/integrations';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';
import { useSyncAllIncremental } from './useSyncAllIncremental';

describe('useSyncAllIncremental', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('toggles syncingAll, notifies success, triggers job poll, and refreshes tasks domain', async () => {
    let resolveSync!: (value: { triggered_drives: number; message: string }) => void;
    const syncSpy = vi.spyOn(integrationsApi, 'actionSyncAllIncremental').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveSync = resolve;
        })
    );
    const pollSpy = vi.spyOn(appDomainsStore, 'triggerJobPoll').mockImplementation(() => {});
    const refreshSpy = vi.spyOn(appDomainsStore, 'refreshTasksDomain').mockResolvedValue(undefined);

    const { result } = renderHook(() => useSyncAllIncremental());
    expect(result.current.syncingAll).toBe(false);

    let pendingPromise!: Promise<void>;
    act(() => {
      pendingPromise = result.current.handleSyncAllIncremental();
    });
    expect(result.current.syncingAll).toBe(true);
    expect(syncSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveSync({ triggered_drives: 3, message: '已触发 3 个任务增量同步' });
      await pendingPromise;
    });

    expect(result.current.syncingAll).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已触发 3 个任务增量同步' })
    );
    expect(pollSpy).toHaveBeenCalledTimes(1);
    expect(refreshSpy).toHaveBeenCalledTimes(1);
  });

  it('reports error toast and resets syncingAll when the API call fails', async () => {
    vi.spyOn(integrationsApi, 'actionSyncAllIncremental').mockRejectedValue(
      new Error('同步调度服务不可用')
    );
    const pollSpy = vi.spyOn(appDomainsStore, 'triggerJobPoll').mockImplementation(() => {});

    const { result } = renderHook(() => useSyncAllIncremental());

    await act(async () => {
      await result.current.handleSyncAllIncremental();
    });

    expect(result.current.syncingAll).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '同步调度服务不可用' })
    );
    expect(pollSpy).not.toHaveBeenCalled();
  });
});
