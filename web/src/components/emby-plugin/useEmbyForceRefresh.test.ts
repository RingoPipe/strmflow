import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type EmbyForceRefreshInspectResp, integrationsApi } from '../../api/integrations';
import { getToasts, resetToastStore } from '../../stores/toastStore';
import type { EmbyServerConfig } from '../../types/config';
import { useEmbyForceRefresh } from './useEmbyForceRefresh';

function makeServer(overrides: Partial<EmbyServerConfig> = {}): EmbyServerConfig {
  return {
    id: 'emby-1',
    name: '主 Emby',
    enabled: true,
    host: 'http://127.0.0.1:8096',
    public_host: '',
    api_key: 'secret',
    time_delay: 1,
    refresh_on_strm: true,
    refresh_on_metadata: true,
    refresh_on_wash: true,
    path_mappings: [],
    ...overrides,
  };
}

function makeInspectResp(
  overrides: Partial<EmbyForceRefreshInspectResp> = {}
): EmbyForceRefreshInspectResp {
  return {
    resolved_path: '/mnt/strm/Anime',
    matched_task: null,
    cloud_meta_count: 2,
    missing_local_count: 1,
    diff_local_count: 0,
    synced_identical_count: 1,
    oversized_count: 0,
    sample_missing_names: ['poster.jpg'],
    sample_diff_names: [],
    can_pull_cloud_meta: true,
    ...overrides,
  };
}

describe('useEmbyForceRefresh', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    resetToastStore();
  });

  it('debounces inspectEmbyForceRefresh, resets cloudMetaSync when pull is unavailable, and handles inspect errors', async () => {
    vi.useFakeTimers();
    const inspectSpy = vi
      .spyOn(integrationsApi, 'inspectEmbyForceRefresh')
      .mockResolvedValueOnce(
        makeInspectResp({
          can_pull_cloud_meta: false,
          reason: '无关联任务',
        })
      )
      .mockRejectedValueOnce(new Error('探测超时'));

    const { result } = renderHook(() => useEmbyForceRefresh([makeServer()]));

    act(() => {
      result.current.setCloudMetaSync('missing_only');
      result.current.setForcePath('/mnt/strm/Anime');
    });
    expect(result.current.inspectLoading).toBe(true);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });

    expect(inspectSpy).toHaveBeenCalledTimes(1);
    expect(result.current.inspectLoading).toBe(false);
    expect(result.current.inspectResult?.can_pull_cloud_meta).toBe(false);
    expect(result.current.cloudMetaSync).toBe('none');

    // Re-triggering with another path surfaces inspect error
    act(() => {
      result.current.setForcePath('/mnt/strm/Movies');
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });
    expect(result.current.inspectLoading).toBe(false);
    expect(result.current.inspectResult).toBeNull();
    expect(result.current.inspectError).toBe('探测超时');

    // Clearing path resets inspect state and cloudMetaSync
    act(() => {
      result.current.setCloudMetaSync('overwrite');
      result.current.setForcePath('   ');
    });
    expect(result.current.inspectResult).toBeNull();
    expect(result.current.inspectError).toBe('');
    expect(result.current.inspectLoading).toBe(false);
    expect(result.current.cloudMetaSync).toBe('none');
  });

  it('ignores late inspect resolutions and rejections after abort on path change or unmount', async () => {
    vi.useFakeTimers();
    let resolveFirst!: (val: EmbyForceRefreshInspectResp) => void;
    let rejectSecond!: (err: unknown) => void;
    const signals: Array<AbortSignal | undefined> = [];

    vi.spyOn(integrationsApi, 'inspectEmbyForceRefresh')
      .mockImplementationOnce((_path, opts) => {
        signals.push(opts?.signal);
        return new Promise<EmbyForceRefreshInspectResp>((resolve) => {
          resolveFirst = resolve;
        });
      })
      .mockImplementationOnce((_path, opts) => {
        signals.push(opts?.signal);
        return new Promise<EmbyForceRefreshInspectResp>((_resolve, reject) => {
          rejectSecond = reject;
        });
      });

    const { result, unmount } = renderHook(() => useEmbyForceRefresh([makeServer()]));

    act(() => {
      result.current.setForcePath('/mnt/strm/First');
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });

    // Changing path aborts first request
    act(() => {
      result.current.setForcePath('/mnt/strm/Second');
    });
    expect(signals[0]?.aborted).toBe(true);

    await act(async () => {
      resolveFirst(makeInspectResp({ resolved_path: '/mnt/strm/First' }));
    });
    expect(result.current.inspectResult).toBeNull();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });

    unmount();
    expect(signals[1]?.aborted).toBe(true);
    await act(async () => {
      rejectSecond(new Error('late error'));
    });
  });

  it('blocks submission when cloudMetaSync is requested for a path where pull is unavailable', async () => {
    vi.useFakeTimers();
    vi.spyOn(integrationsApi, 'inspectEmbyForceRefresh').mockResolvedValue(
      makeInspectResp({ can_pull_cloud_meta: false, reason: '未匹配到网盘任务' })
    );
    const forceSpy = vi.spyOn(integrationsApi, 'embyForceRefresh');

    const { result } = renderHook(() => useEmbyForceRefresh([makeServer()]));

    act(() => {
      result.current.setForcePath('/mnt/strm/Unmapped');
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });

    // Explicitly re-set cloudMetaSync to exercise the defensive submit guard
    act(() => {
      result.current.setCloudMetaSync('missing_only');
    });

    await act(async () => {
      await result.current.runForceRefresh();
    });

    expect(forceSpy).not.toHaveBeenCalled();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '未匹配到网盘任务' })
    );
  });

  it('falls back to default error message when inspect reason is absent and handles partial_failure without failed_count', async () => {
    vi.useFakeTimers();
    vi.spyOn(integrationsApi, 'inspectEmbyForceRefresh')
      .mockResolvedValueOnce(makeInspectResp({ can_pull_cloud_meta: false, reason: undefined }))
      .mockResolvedValueOnce(makeInspectResp({ can_pull_cloud_meta: true }));

    const forceSpy = vi.spyOn(integrationsApi, 'embyForceRefresh').mockResolvedValue({
      results: ['Emby [主 Emby] 刷新失败: timeout'],
      partial_failure: true,
    });

    const { result } = renderHook(() => useEmbyForceRefresh([makeServer()]));

    act(() => {
      result.current.setForcePath('/mnt/strm/NoReason');
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });
    act(() => {
      result.current.setCloudMetaSync('overwrite');
    });
    await act(async () => {
      await result.current.runForceRefresh();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '当前路径无可拉取的网盘元数据' })
    );

    // Trigger valid run with cloudMetaSync to verify partial_failure default count (1) and inspectNonce increment
    resetToastStore();
    act(() => {
      result.current.setForcePath('/mnt/strm/Valid');
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });
    act(() => {
      result.current.setCloudMetaSync('missing_only');
    });
    await act(async () => {
      await result.current.runForceRefresh();
    });

    expect(forceSpy).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: '部分服务器刷新失败（1 台失败），请查看下方日志',
      })
    );
  });

  it('resets selected server when removed from servers list', () => {
    const serverA = makeServer({ id: 'emby-a', name: 'Emby A' });
    const serverB = makeServer({ id: 'emby-b', name: 'Emby B' });
    const { result, rerender } = renderHook(({ servers }) => useEmbyForceRefresh(servers), {
      initialProps: { servers: [serverA, serverB] },
    });

    act(() => {
      result.current.setForceServerId('emby-b');
    });
    expect(result.current.forceServerId).toBe('emby-b');

    rerender({ servers: [serverA] });
    expect(result.current.forceServerId).toBe('');
  });

  it('guards runForceRefresh against double submission and skips post-unmount updates', async () => {
    let resolveRefresh!: (val: { results: string[] }) => void;
    const forceSpy = vi.spyOn(integrationsApi, 'embyForceRefresh').mockImplementation(
      () =>
        new Promise<{ results: string[] }>((resolve) => {
          resolveRefresh = resolve;
        })
    );

    const { result, unmount } = renderHook(() => useEmbyForceRefresh([makeServer()]));

    act(() => {
      result.current.setForcePath('/mnt/strm/Anime');
    });

    let p1: Promise<void> | undefined;
    let p2: Promise<void> | undefined;
    act(() => {
      p1 = result.current.runForceRefresh();
      p2 = result.current.runForceRefresh();
    });
    expect(result.current.forcing).toBe(true);
    expect(forceSpy).toHaveBeenCalledTimes(1);

    unmount();
    resolveRefresh({ results: ['[OK] late'] });
    await act(async () => {
      await Promise.all([p1, p2]);
    });
    expect(getToasts()).toEqual([]);
  });

  it('aborts in-flight runForceRefresh on unmount and tolerates malformed results payloads', async () => {
    const signals: Array<AbortSignal | undefined> = [];
    let rejectRefresh!: (err: unknown) => void;
    vi.spyOn(integrationsApi, 'embyForceRefresh')
      .mockImplementationOnce((_payload, opts) => {
        signals.push(opts?.signal);
        return new Promise((_resolve, reject) => {
          rejectRefresh = reject;
        });
      })
      .mockResolvedValueOnce({ results: null as unknown as string[] });

    const { result, unmount } = renderHook(() => useEmbyForceRefresh([makeServer()]));
    act(() => {
      result.current.setForcePath('/mnt/strm/Anime');
    });

    let pending: Promise<void> | undefined;
    act(() => {
      pending = result.current.runForceRefresh();
    });
    expect(signals[0]?.aborted).toBe(false);

    unmount();
    expect(signals[0]?.aborted).toBe(true);
    const abortErr = new DOMException('Aborted', 'AbortError');
    rejectRefresh(abortErr);
    await act(async () => {
      await pending;
    });
    expect(getToasts()).toEqual([]);

    const { result: second } = renderHook(() => useEmbyForceRefresh([makeServer()]));
    act(() => {
      second.current.setForcePath('/mnt/strm/Anime');
    });
    await act(async () => {
      await second.current.runForceRefresh();
    });
    expect(second.current.forceLogs).toEqual([]);
  });
});
