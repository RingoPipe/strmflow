import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { getToasts } from '../../../stores/toastStore';
import { useRestartPolling } from './useRestartPolling';

describe('useRestartPolling', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('reloads when /healthz returns a new boot_id after capturing initial boot_id', async () => {
    vi.useFakeTimers();

    const reloadSpy = vi.fn();
    const originalLocation = window.location;
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, reload: reloadSpy },
    });

    try {
      let calls = 0;
      vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
        if (String(input) === '/healthz') {
          calls += 1;
          const bootId = calls === 1 ? 'boot-1' : 'boot-2';
          return Promise.resolve(
            new Response(JSON.stringify({ status: 'ok', boot_id: bootId }), {
              status: 200,
              headers: { 'Content-Type': 'application/json' },
            })
          );
        }
        return Promise.reject(new Error(`Unexpected fetch: ${String(input)}`));
      });

      const { result } = renderHook(() => useRestartPolling());
      expect(result.current.restarting).toBe(false);

      act(() => {
        result.current.startRestartPolling(null);
      });
      expect(result.current.restarting).toBe(true);

      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(reloadSpy).not.toHaveBeenCalled();

      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(reloadSpy).toHaveBeenCalledTimes(1);
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: originalLocation,
      });
    }
  });

  it('aborts active poll and resets timer when stopRestartPolling or unmount runs', async () => {
    vi.useFakeTimers();
    const signals: Array<AbortSignal | undefined> = [];
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation((_input, init) => {
      signals.push(init?.signal ?? undefined);
      return new Promise<Response>(() => {});
    });

    const { result, unmount } = renderHook(() => useRestartPolling());

    act(() => {
      result.current.startRestartPolling('boot-old');
    });

    await act(async () => {
      vi.advanceTimersByTime(2000);
    });
    expect(fetchSpy).toHaveBeenCalledTimes(1);
    expect(signals[0]?.aborted).toBe(false);

    unmount();
    expect(signals[0]?.aborted).toBe(true);

    await act(async () => {
      vi.advanceTimersByTime(6000);
    });
    expect(fetchSpy).toHaveBeenCalledTimes(1);
  });

  it('notifies and resets restarting after max attempts timeout', async () => {
    vi.useFakeTimers();

    vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response('not-json', { status: 200 }));

    const { result } = renderHook(() => useRestartPolling());

    act(() => {
      result.current.startRestartPolling('boot-old');
    });

    for (let i = 0; i < 45; i += 1) {
      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
        await Promise.resolve();
      });
    }

    expect(result.current.restarting).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '等待重启超时，请手动刷新页面确认新版本状态',
      })
    );
  });

  it('retries when /readyz is not ok after offline 503 and reloads once /readyz recovers', async () => {
    vi.useFakeTimers();

    const reloadSpy = vi.fn();
    const originalLocation = window.location;
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, reload: reloadSpy },
    });

    try {
      let healthzCalls = 0;
      let readyzCalls = 0;
      vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
        const url = String(input);
        if (url === '/healthz') {
          healthzCalls += 1;
          if (healthzCalls === 1) {
            return Promise.resolve(new Response('', { status: 503 }));
          }
          return Promise.resolve(
            new Response(JSON.stringify({ status: 'ok' }), {
              status: 200,
              headers: { 'Content-Type': 'application/json' },
            })
          );
        }
        if (url === '/readyz') {
          readyzCalls += 1;
          return Promise.resolve(new Response('', { status: readyzCalls === 1 ? 503 : 200 }));
        }
        return Promise.reject(new Error(`Unexpected fetch: ${url}`));
      });

      const { result } = renderHook(() => useRestartPolling());
      act(() => {
        result.current.startRestartPolling(null);
      });

      // Poll 1: /healthz 503 sets sawOffline
      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
      });
      expect(reloadSpy).not.toHaveBeenCalled();

      // Poll 2: /healthz 200 without boot_id checks /readyz -> 503 (keeps polling)
      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(readyzCalls).toBe(1);
      expect(reloadSpy).not.toHaveBeenCalled();

      // Poll 3: /healthz 200 checks /readyz -> 200 (reloads)
      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(readyzCalls).toBe(2);
      expect(reloadSpy).toHaveBeenCalledTimes(1);
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: originalLocation,
      });
    }
  });

  it('ignores startRestartPolling calls after unmount without scheduling timers', async () => {
    vi.useFakeTimers();
    const fetchSpy = vi.spyOn(globalThis, 'fetch');
    const { result, unmount } = renderHook(() => useRestartPolling());
    const start = result.current.startRestartPolling;

    unmount();
    act(() => {
      start('boot-1');
    });

    await act(async () => {
      vi.advanceTimersByTime(6000);
    });
    expect(fetchSpy).not.toHaveBeenCalled();
  });
});
