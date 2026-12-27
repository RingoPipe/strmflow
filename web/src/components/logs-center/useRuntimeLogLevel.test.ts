import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { logsApi } from '../../api/logs';
import { getToasts } from '../../stores/toastStore';
import { useRuntimeLogLevel } from './useRuntimeLogLevel';

describe('useRuntimeLogLevel', () => {
  it('fetches initial log level and switches between debug and info with toast feedback', async () => {
    const getSpy = vi.spyOn(logsApi, 'getLogLevel').mockResolvedValueOnce({
      effective_level: 'info',
      configured_level: 'info',
      overridden: false,
    });
    const setSpy = vi
      .spyOn(logsApi, 'setLogLevel')
      .mockResolvedValueOnce({
        effective_level: 'debug',
        configured_level: 'debug',
        overridden: false,
      })
      .mockResolvedValueOnce({
        effective_level: 'info',
        configured_level: 'info',
        overridden: false,
      });

    const { result } = renderHook(() => useRuntimeLogLevel());

    await waitFor(() => {
      expect(result.current.logLevelStatus?.effective_level).toBe('info');
    });
    expect(getSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      await result.current.changeRuntimeLogLevel('debug');
    });
    expect(setSpy).toHaveBeenCalledWith('debug');
    expect(result.current.logLevelStatus?.effective_level).toBe('debug');
    expect(result.current.logLevelBusy).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已开启 Debug 调试日志模式' })
    );

    await act(async () => {
      await result.current.changeRuntimeLogLevel('info');
    });
    expect(setSpy).toHaveBeenCalledWith('info');
    expect(result.current.logLevelStatus?.effective_level).toBe('info');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已切换为标准 info 日志模式' })
    );
  });

  it('notifies when log level is overridden by CLI and surfaces API errors', async () => {
    vi.spyOn(logsApi, 'getLogLevel').mockRejectedValueOnce(new Error('network down'));
    vi.spyOn(logsApi, 'setLogLevel')
      .mockResolvedValueOnce({
        effective_level: 'warn',
        configured_level: 'debug',
        overridden: true,
      })
      .mockRejectedValueOnce(new Error('permission denied'));

    const { result } = renderHook(() => useRuntimeLogLevel());

    await act(async () => {
      await result.current.changeRuntimeLogLevel('debug');
    });
    expect(result.current.logLevelStatus?.overridden).toBe(true);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '当前日志级别由启动参数锁定 (warn)，已保存配置但暂未生效',
      })
    );

    await act(async () => {
      await result.current.changeRuntimeLogLevel('info');
    });
    expect(result.current.logLevelBusy).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'permission denied' })
    );
  });

  it('ignores concurrent calls while busy and skips state/toast updates after unmount', async () => {
    vi.spyOn(logsApi, 'getLogLevel').mockResolvedValueOnce({
      effective_level: 'info',
      configured_level: 'info',
      overridden: false,
    });

    let resolveFirst!: (val: {
      effective_level: string;
      configured_level: string;
      overridden: boolean;
    }) => void;
    const setSpy = vi.spyOn(logsApi, 'setLogLevel').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveFirst = resolve;
        })
    );

    const { result, unmount } = renderHook(() => useRuntimeLogLevel());
    await waitFor(() => {
      expect(result.current.logLevelStatus?.effective_level).toBe('info');
    });

    let firstPromise: Promise<void>;
    act(() => {
      firstPromise = result.current.changeRuntimeLogLevel('debug');
    });
    expect(result.current.logLevelBusy).toBe(true);

    // Concurrent call while busy should be ignored
    await act(async () => {
      await result.current.changeRuntimeLogLevel('info');
    });
    expect(setSpy).toHaveBeenCalledTimes(1);

    // Unmount before first request resolves -> no toast emitted
    const toastCountBefore = getToasts().length;
    unmount();
    resolveFirst({
      effective_level: 'debug',
      configured_level: 'debug',
      overridden: false,
    });
    await firstPromise!;
    expect(getToasts()).toHaveLength(toastCountBefore);

    // Calling changeRuntimeLogLevel after unmount should be a no-op
    await act(async () => {
      await result.current.changeRuntimeLogLevel('info');
    });
    expect(setSpy).toHaveBeenCalledTimes(1);
  });
});
