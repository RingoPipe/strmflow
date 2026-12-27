import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  clearSseLogs,
  formatLogTimestamp,
  getSseLogArrivalCount,
  reconnectSse,
  seedSseLogs,
  syncSseConnection,
  useSseConnected,
  useSseLogArrivalCount,
  useSseLogs,
  useSseStatus,
} from './sseLogStore';
import { installFetchRouter } from '../test/fixtures';
import { fetchMock, MockEventSource } from '../test/setup';

describe('sseLogStore batching, pre-formatted timestamps, and monotonic arrival counter', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('pre-formats timestamps on seed and SSE ingestion without invalid-date crashes', () => {
    seedSseLogs([
      {
        id: 1,
        timestamp: '2026-01-01T14:22:08Z',
        level: 'INFO',
        scope: 'sync',
        message: 'seeded',
      },
      {
        id: 2,
        timestamp: 'not-a-date',
        level: 'WARN',
        scope: 'sync',
        message: 'fallback timestamp',
      },
    ]);

    const { result } = renderHook(() => useSseLogs());
    expect(result.current).toHaveLength(2);
    expect(result.current[0].formattedTime).toMatch(/^\d{2}:\d{2}:\d{2}$/);
    expect(result.current[1].formattedTime).toBe('not-a-date');
    expect(formatLogTimestamp('2026-01-01T00:05:09Z')).toMatch(/^\d{2}:05:09$/);
  });

  it('batches rapid SSE messages per animation frame and keeps arrival counter monotonic past 2000 entries', () => {
    const rafCallbacks: FrameRequestCallback[] = [];
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });
    vi.spyOn(globalThis, 'cancelAnimationFrame').mockImplementation(() => {});

    let renderCount = 0;
    const { result } = renderHook(() => {
      renderCount += 1;
      return {
        logs: useSseLogs(),
        arrivalCount: useSseLogArrivalCount(),
      };
    });

    const initialArrivals = result.current.arrivalCount;
    const initialRenders = renderCount;

    syncSseConnection(true);
    const es = MockEventSource.instances[MockEventSource.instances.length - 1];

    // Emit 2020 rapid messages within a single animation frame
    act(() => {
      for (let i = 1; i <= 2020; i++) {
        es.emitMessage({
          id: i,
          timestamp: '2026-01-01T12:00:00Z',
          level: 'INFO',
          scope: 'strm_sync',
          message: `event-${i}`,
        });
      }
    });

    // Only a single rAF should be scheduled and no commit before flush
    expect(rafCallbacks).toHaveLength(1);
    expect(result.current.logs).toHaveLength(0);

    // Flush the single animation frame
    act(() => {
      const cb = rafCallbacks.shift();
      cb?.(16);
    });

    // Buffer is capped at 2000 while arrival counter incremented by all 2020 events
    expect(result.current.logs).toHaveLength(2000);
    expect(result.current.logs[0].message).toBe('event-21');
    expect(result.current.logs[1999].message).toBe('event-2020');
    expect(result.current.logs[1999].formattedTime).toMatch(/^\d{2}:\d{2}:\d{2}$/);
    expect(result.current.arrivalCount - initialArrivals).toBe(2020);
    // Batched into a single React re-render instead of 2020
    expect(renderCount - initialRenders).toBe(1);

    act(() => {
      clearSseLogs();
    });
    expect(result.current.logs).toHaveLength(0);
  });

  it('closes active EventSource, cancels pending rAF flush, and resets connected state on syncSseConnection(false)', () => {
    const rafCallbacks: FrameRequestCallback[] = [];
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return 42;
    });
    const cancelRafSpy = vi.spyOn(globalThis, 'cancelAnimationFrame').mockImplementation(() => {});

    const { result } = renderHook(() => ({
      logs: useSseLogs(),
      connected: useSseConnected(),
    }));

    expect(result.current.connected).toBe(false);

    act(() => {
      syncSseConnection(true);
    });
    const es = MockEventSource.instances[MockEventSource.instances.length - 1];

    act(() => {
      es.emitOpen();
    });
    expect(result.current.connected).toBe(true);

    // Queue a pending log before teardown
    act(() => {
      es.emitMessage({
        id: 101,
        timestamp: '2026-01-01T12:00:01Z',
        level: 'INFO',
        scope: 'sync',
        message: 'pending-before-close',
      });
    });
    expect(rafCallbacks).toHaveLength(1);
    expect(result.current.logs).toHaveLength(0);

    // Tear down SSE connection
    act(() => {
      syncSseConnection(false);
    });

    expect(es.closed).toBe(true);
    expect(cancelRafSpy).toHaveBeenCalledWith(42);
    expect(result.current.connected).toBe(false);

    // Even if the cancelled callback were invoked, pending logs were cleared
    act(() => {
      rafCallbacks[0]?.(16);
    });
    expect(result.current.logs).toHaveLength(0);
  });

  it('tracks onopen/onerror transitions and ignores callbacks from stale EventSource instances', () => {
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      cb(16);
      return 1;
    });

    const { result } = renderHook(() => ({
      logs: useSseLogs(),
      connected: useSseConnected(),
    }));

    act(() => {
      syncSseConnection(true);
    });
    const firstEs = MockEventSource.instances[MockEventSource.instances.length - 1];

    // Calling syncSseConnection(true) while open/connecting reuses the active instance
    act(() => {
      syncSseConnection(true);
    });
    expect(MockEventSource.instances).toHaveLength(1);

    act(() => {
      firstEs.emitOpen();
    });
    expect(result.current.connected).toBe(true);

    act(() => {
      firstEs.emitError();
    });
    expect(result.current.connected).toBe(false);

    // Simulate closed socket and reconnect to create a fresh EventSource
    firstEs.close();
    act(() => {
      syncSseConnection(true);
    });
    expect(MockEventSource.instances).toHaveLength(2);
    const secondEs = MockEventSource.instances[1];

    // Stale callbacks from firstEs must be ignored
    act(() => {
      firstEs.emitOpen();
      firstEs.emitMessage({
        id: 999,
        timestamp: '2026-01-01T12:00:00Z',
        level: 'WARN',
        scope: 'stale',
        message: 'should-be-ignored',
      });
    });
    expect(result.current.connected).toBe(false);
    expect(result.current.logs).toHaveLength(0);

    // Active secondEs callbacks work normally, and stale firstEs.emitError does not disconnect secondEs
    act(() => {
      secondEs.emitOpen();
    });
    expect(result.current.connected).toBe(true);

    act(() => {
      firstEs.emitError();
    });
    expect(result.current.connected).toBe(true);

    act(() => {
      secondEs.emitMessage({
        id: 1000,
        timestamp: '2026-01-01T12:00:05Z',
        level: 'INFO',
        scope: 'active',
        message: 'active-event',
      });
    });
    expect(result.current.logs).toHaveLength(1);
    expect(result.current.logs[0].message).toBe('active-event');
  });

  it('ignores malformed JSON payloads and heartbeat comments without dropping subsequent valid events', () => {
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      cb(16);
      return 1;
    });

    const { result } = renderHook(() => useSseLogs());

    act(() => {
      syncSseConnection(true);
    });
    const es = MockEventSource.instances[MockEventSource.instances.length - 1];

    expect(() => {
      act(() => {
        es.emitMessage(': keepalive');
        es.emitMessage('{not-valid-json');
        es.emitMessage('');
        es.emitMessage({
          id: 7,
          timestamp: '2026-01-01T12:01:00Z',
          level: 'INFO',
          scope: 'sync',
          message: 'valid-after-malformed',
        });
      });
    }).not.toThrow();

    expect(result.current).toHaveLength(1);
    expect(result.current[0].message).toBe('valid-after-malformed');
  });

  it('retries closed EventSource with capped exponential backoff and resets retry count on open or manual reconnect', () => {
    vi.useFakeTimers();
    vi.spyOn(Math, 'random').mockReturnValue(0);

    const { result } = renderHook(() => ({
      status: useSseStatus(),
      connected: useSseConnected(),
    }));

    expect(result.current.status).toBe('disconnected');

    act(() => {
      syncSseConnection(true);
    });
    expect(result.current.status).toBe('reconnecting');
    expect(MockEventSource.instances).toHaveLength(1);

    act(() => {
      MockEventSource.instances[0].close();
      MockEventSource.instances[0].emitError();
    });
    expect(result.current.status).toBe('disconnected');
    expect(result.current.connected).toBe(false);

    act(() => {
      vi.advanceTimersByTime(999);
    });
    expect(MockEventSource.instances).toHaveLength(1);

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(MockEventSource.instances).toHaveLength(2);
    expect(result.current.status).toBe('reconnecting');

    act(() => {
      MockEventSource.instances[1].close();
      MockEventSource.instances[1].emitError();
    });
    expect(result.current.status).toBe('disconnected');

    act(() => {
      vi.advanceTimersByTime(1999);
    });
    expect(MockEventSource.instances).toHaveLength(2);

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(MockEventSource.instances).toHaveLength(3);

    act(() => {
      MockEventSource.instances[2].close();
      MockEventSource.instances[2].emitError();
    });

    act(() => {
      reconnectSse();
    });
    expect(MockEventSource.instances).toHaveLength(4);
    expect(result.current.status).toBe('reconnecting');

    act(() => {
      vi.advanceTimersByTime(4000);
    });
    expect(MockEventSource.instances).toHaveLength(4);

    act(() => {
      MockEventSource.instances[3].close();
      MockEventSource.instances[3].emitError();
    });
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(MockEventSource.instances).toHaveLength(5);
  });

  it('cancels pending backoff timers and aborts in-flight backfill on syncSseConnection(false)', async () => {
    vi.useFakeTimers();
    vi.spyOn(Math, 'random').mockReturnValue(0);

    let capturedSignal: AbortSignal | undefined;
    fetchMock.mockImplementation((_input, init) => {
      capturedSignal = init?.signal ?? undefined;
      return new Promise(() => {});
    });

    const { result } = renderHook(() => useSseStatus());

    act(() => {
      syncSseConnection(true);
      MockEventSource.instances[0].emitOpen();
    });
    expect(result.current).toBe('connected');

    act(() => {
      MockEventSource.instances[0].close();
      MockEventSource.instances[0].emitError();
    });
    expect(result.current).toBe('disconnected');

    act(() => {
      syncSseConnection(false);
    });
    act(() => {
      vi.advanceTimersByTime(60000);
    });
    expect(MockEventSource.instances).toHaveLength(1);
    expect(result.current).toBe('disconnected');

    act(() => {
      syncSseConnection(true);
      MockEventSource.instances[1].emitOpen();
      MockEventSource.instances[1].emitError();
      MockEventSource.instances[1].emitOpen();
    });
    expect(capturedSignal).toBeDefined();
    expect(capturedSignal?.aborted).toBe(false);

    act(() => {
      syncSseConnection(false);
    });
    expect(capturedSignal?.aborted).toBe(true);
  });

  it('backfills missed logs on reconnect with composite deduplication across server restarts', async () => {
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      cb(16);
      return 1;
    });

    const backfillPayload = [
      {
        id: 1,
        timestamp: '2026-01-01T12:00:00Z',
        level: 'INFO',
        scope: 'sync',
        message: 'before-drop',
      },
      {
        id: 2,
        timestamp: '2026-01-01T12:00:02Z',
        level: 'WARN',
        scope: 'sync',
        message: 'missed-during-drop',
      },
      {
        id: 1,
        timestamp: '2026-01-01T12:00:05Z',
        level: 'INFO',
        scope: 'sync',
        message: 'after-server-restart-same-id',
      },
    ];

    const calls = installFetchRouter({
      'GET /api/logs': () => backfillPayload,
    });

    seedSseLogs([
      {
        id: 1,
        timestamp: '2026-01-01T12:00:00Z',
        level: 'INFO',
        scope: 'sync',
        message: 'before-drop',
      },
    ]);

    const { result } = renderHook(() => ({
      logs: useSseLogs(),
      arrivalCount: useSseLogArrivalCount(),
    }));
    const initialArrivals = result.current.arrivalCount;

    act(() => {
      syncSseConnection(true);
      MockEventSource.instances[0].emitOpen();
    });
    expect(calls.filter((c) => c.url === '/api/logs')).toHaveLength(0);

    act(() => {
      MockEventSource.instances[0].close();
      MockEventSource.instances[0].emitError();
      reconnectSse();
    });

    await act(async () => {
      MockEventSource.instances[1].emitOpen();
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(calls.filter((c) => c.url === '/api/logs')).toHaveLength(1);
    expect(result.current.logs).toHaveLength(3);
    expect(result.current.logs.map((entry) => entry.message)).toEqual([
      'before-drop',
      'missed-during-drop',
      'after-server-restart-same-id',
    ]);
    expect(result.current.arrivalCount - initialArrivals).toBe(2);
  });

  it('deduplicates SSE frames that arrive after backfill already merged them and within a batch', async () => {
    const rafCallbacks: FrameRequestCallback[] = [];
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });

    const raceEvent = {
      id: 10,
      timestamp: '2026-01-01T12:00:10Z',
      level: 'INFO',
      scope: 'sync',
      message: 'emitted-during-reconnect',
    };
    const nextEvent = {
      id: 11,
      timestamp: '2026-01-01T12:00:11Z',
      level: 'INFO',
      scope: 'sync',
      message: 'subsequent-live-event',
    };

    installFetchRouter({
      'GET /api/logs': () => [raceEvent],
    });

    const { result } = renderHook(() => ({
      logs: useSseLogs(),
      arrivalCount: useSseLogArrivalCount(),
    }));
    const initialArrivals = result.current.arrivalCount;

    act(() => {
      syncSseConnection(true);
      MockEventSource.instances[0].emitOpen();
      MockEventSource.instances[0].close();
      MockEventSource.instances[0].emitError();
      reconnectSse();
    });

    // Backfill resolves with raceEvent before the SSE frame for raceEvent arrives
    await act(async () => {
      MockEventSource.instances[1].emitOpen();
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(result.current.logs).toHaveLength(1);
    expect(result.current.arrivalCount - initialArrivals).toBe(1);

    // Live SSE delivers duplicate raceEvent plus duplicate nextEvent in one rAF batch
    act(() => {
      MockEventSource.instances[1].emitMessage(raceEvent);
      MockEventSource.instances[1].emitMessage(nextEvent);
      MockEventSource.instances[1].emitMessage(nextEvent);
    });
    act(() => {
      const cb = rafCallbacks.shift();
      cb?.(16);
    });

    expect(result.current.logs.map((entry) => entry.message)).toEqual([
      'emitted-during-reconnect',
      'subsequent-live-event',
    ]);
    expect(result.current.arrivalCount - initialArrivals).toBe(2);
  });

  it('counts only surviving backfill entries at the 2000-entry cap and tie-breaks same-ms timestamps', async () => {
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      cb(16);
      return 1;
    });

    const baseMs = Date.parse('2026-01-01T12:01:00.000Z');
    const seeded = Array.from({ length: 2000 }, (_, idx) => ({
      id: idx + 100,
      timestamp: new Date(baseMs + idx * 1000).toISOString(),
      level: 'INFO',
      scope: 'sync',
      message: `seeded-${idx}`,
    }));
    seedSseLogs(seeded);

    const newerIso = '2026-01-01T13:20:00.123456000Z';
    const newerIsoLaterNs = '2026-01-01T13:20:00.123999000Z';
    installFetchRouter({
      'GET /api/logs': () => [
        {
          id: 1,
          timestamp: '2026-01-01T11:00:00.000000000Z',
          level: 'INFO',
          scope: 'sync',
          message: 'evicted-older-backfill',
        },
        {
          id: 2702,
          timestamp: newerIsoLaterNs,
          level: 'INFO',
          scope: 'sync',
          message: 'later-nanosecond',
        },
        {
          id: 2701,
          timestamp: newerIso,
          level: 'INFO',
          scope: 'sync',
          message: 'same-ns-higher-id',
        },
        {
          id: 2700,
          timestamp: newerIso,
          level: 'INFO',
          scope: 'sync',
          message: 'same-ns-lower-id',
        },
      ],
    });

    const { result } = renderHook(() => ({
      logs: useSseLogs(),
      arrivalCount: useSseLogArrivalCount(),
    }));
    const initialArrivals = result.current.arrivalCount;

    act(() => {
      syncSseConnection(true);
      MockEventSource.instances[0].emitOpen();
      MockEventSource.instances[0].close();
      MockEventSource.instances[0].emitError();
      reconnectSse();
    });

    await act(async () => {
      MockEventSource.instances[1].emitOpen();
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(result.current.logs).toHaveLength(2000);
    // Only the 3 newer entries survived the 2000-entry slice (evicted-older-backfill was dropped)
    expect(result.current.arrivalCount - initialArrivals).toBe(3);
    expect(result.current.logs.slice(-3).map((entry) => entry.message)).toEqual([
      'same-ns-lower-id',
      'same-ns-higher-id',
      'later-nanosecond',
    ]);
  });

  it('flushes synchronously when requestAnimationFrame is unavailable and ignores clearSseLogs when empty', () => {
    const originalRaf = globalThis.requestAnimationFrame;
    const beforeCount = getSseLogArrivalCount();

    // Clear when empty is a no-op
    clearSseLogs();

    Object.defineProperty(globalThis, 'requestAnimationFrame', {
      value: undefined,
      configurable: true,
      writable: true,
    });

    try {
      const { result } = renderHook(() => useSseLogs());
      act(() => {
        syncSseConnection(true);
        MockEventSource.instances[0].emitOpen();
        MockEventSource.instances[0].emitMessage({
          id: 50,
          timestamp: '2026-01-01T12:05:00Z',
          level: 'INFO',
          scope: 'sync',
          message: 'sync-fallback-event',
        });
      });

      expect(result.current.some((e) => e.message === 'sync-fallback-event')).toBe(true);
      expect(getSseLogArrivalCount()).toBe(beforeCount + 1);
    } finally {
      Object.defineProperty(globalThis, 'requestAnimationFrame', {
        value: originalRaf,
        configurable: true,
        writable: true,
      });
    }
  });

  it('deduplicates backfilled entries against unflushed pending logs while connected', async () => {
    const rafCallbacks: FrameRequestCallback[] = [];
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });

    let resolveBackfill!: (resp: Response) => void;
    fetchMock.mockImplementationOnce(
      () =>
        new Promise<Response>((resolve) => {
          resolveBackfill = resolve;
        })
    );

    const backfillOnlyEvent = {
      id: 50,
      timestamp: '2026-01-01T12:05:30Z',
      level: 'INFO',
      scope: 'sync',
      message: 'backfill-only-event',
    };
    const pendingEvent = {
      id: 51,
      timestamp: '2026-01-01T12:06:00Z',
      level: 'INFO',
      scope: 'sync',
      message: 'pending-before-backfill',
    };

    const { result } = renderHook(() => useSseLogs());
    const beforeCount = getSseLogArrivalCount();

    act(() => {
      syncSseConnection(true);
      MockEventSource.instances[0].emitOpen();
      reconnectSse();
      MockEventSource.instances[1].emitOpen();
      MockEventSource.instances[1].emitMessage(pendingEvent);
    });

    // Pending event has not flushed yet because rAF is deferred
    expect(result.current).toEqual([]);
    expect(rafCallbacks).toHaveLength(1);

    // Resolve backfill while still connected: pendingEvent should be deduplicated against pendingLogs
    await act(async () => {
      resolveBackfill(
        new Response(JSON.stringify([backfillOnlyEvent, pendingEvent]), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      );
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(result.current.map((e) => e.message)).toEqual(['backfill-only-event']);
    expect(getSseLogArrivalCount()).toBe(beforeCount + 1);

    // Flushing the queued rAF delivers pendingEvent once without duplicating it
    act(() => {
      rafCallbacks.shift()?.(16);
    });

    expect(result.current.map((e) => e.message)).toEqual([
      'backfill-only-event',
      'pending-before-backfill',
    ]);
    expect(getSseLogArrivalCount()).toBe(beforeCount + 2);
  });

  it('discards late backfill responses after disconnecting mid-flight', async () => {
    const rafCallbacks: FrameRequestCallback[] = [];
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });

    let resolveBackfill!: (resp: Response) => void;
    fetchMock.mockImplementationOnce(
      () =>
        new Promise<Response>((resolve) => {
          resolveBackfill = resolve;
        })
    );

    const lateEvent = {
      id: 52,
      timestamp: '2026-01-01T12:07:00Z',
      level: 'INFO',
      scope: 'sync',
      message: 'late-after-disconnect',
    };

    const { result } = renderHook(() => useSseLogs());
    const beforeCount = getSseLogArrivalCount();

    act(() => {
      syncSseConnection(true);
      MockEventSource.instances[0].emitOpen();
      reconnectSse();
      MockEventSource.instances[1].emitOpen();
      MockEventSource.instances[1].emitMessage(lateEvent);
    });

    // Disconnect before backfill resolves so the late response and pending flush are discarded
    act(() => {
      syncSseConnection(false);
    });

    await act(async () => {
      resolveBackfill(
        new Response(JSON.stringify([lateEvent]), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      );
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(result.current).toEqual([]);
    expect(getSseLogArrivalCount()).toBe(beforeCount);
  });

  it('aborts in-flight backfill and detaches EventSource handlers on manual reconnectSse', async () => {
    let capturedSignal: AbortSignal | undefined;
    let resolveBackfill!: (resp: Response) => void;
    fetchMock.mockImplementationOnce((_input, init) => {
      capturedSignal = init?.signal ?? undefined;
      return new Promise<Response>((resolve) => {
        resolveBackfill = resolve;
      });
    });

    act(() => {
      syncSseConnection(true);
      MockEventSource.instances[0].emitOpen();
      reconnectSse();
      MockEventSource.instances[1].emitOpen();
    });

    expect(MockEventSource.instances[0].onopen).toBeNull();
    expect(MockEventSource.instances[0].onerror).toBeNull();
    expect(MockEventSource.instances[0].onmessage).toBeNull();
    expect(capturedSignal?.aborted).toBe(false);

    // Second manual reconnect aborts the in-flight backfill from the previous connection
    act(() => {
      reconnectSse();
    });
    expect(capturedSignal?.aborted).toBe(true);
    expect(MockEventSource.instances[1].onopen).toBeNull();
    expect(MockEventSource.instances[1].onerror).toBeNull();
    expect(MockEventSource.instances[1].onmessage).toBeNull();

    await act(async () => {
      resolveBackfill(
        new Response(JSON.stringify([]), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      );
      await Promise.resolve();
    });

    act(() => {
      syncSseConnection(false);
    });
  });

  it('bounds pendingLogs under paused rAF while preserving monotonic arrivalCount and ignores non-object JSON payloads', () => {
    const rafCallbacks: FrameRequestCallback[] = [];
    vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });
    vi.spyOn(globalThis, 'cancelAnimationFrame').mockImplementation(() => {});

    const { result } = renderHook(() => ({
      logs: useSseLogs(),
      arrivalCount: useSseLogArrivalCount(),
    }));
    const initialArrivals = result.current.arrivalCount;

    act(() => {
      syncSseConnection(true);
    });
    const es = MockEventSource.instances[MockEventSource.instances.length - 1];

    // Valid JSON primitives/objects missing required log fields must be ignored
    act(() => {
      es.onmessage?.(new MessageEvent('message', { data: '"heartbeat"' }));
      es.onmessage?.(new MessageEvent('message', { data: 'null' }));
      es.onmessage?.(new MessageEvent('message', { data: '{}' }));
    });
    expect(rafCallbacks).toHaveLength(0);

    // Emit 4250 messages while rAF is paused (exceeds MAX_PENDING_LOGS = 4000)
    act(() => {
      for (let i = 1; i <= 4250; i += 1) {
        es.emitMessage({
          id: i,
          timestamp: '2026-01-01T12:00:00Z',
          level: 'INFO',
          scope: 'bg_sync',
          message: `bg-event-${i}`,
        });
      }
    });
    expect(rafCallbacks).toHaveLength(1);

    act(() => {
      rafCallbacks.shift()?.(16);
    });

    expect(result.current.logs).toHaveLength(2000);
    expect(result.current.logs[0].message).toBe('bg-event-2251');
    expect(result.current.logs[1999].message).toBe('bg-event-4250');
    expect(result.current.arrivalCount - initialArrivals).toBe(4250);

    act(() => {
      syncSseConnection(false);
      clearSseLogs();
    });
  });

  it('recovers cleanly via scheduled reconnect when EventSource constructor throws', () => {
    vi.useFakeTimers();
    const OriginalEventSource = globalThis.EventSource;
    let shouldThrow = true;

    class FlakyEventSource extends MockEventSource {
      constructor(url: string) {
        if (shouldThrow) {
          shouldThrow = false;
          throw new Error('EventSource init failed');
        }
        super(url);
      }
    }

    globalThis.EventSource = FlakyEventSource as unknown as typeof EventSource;
    try {
      const { result } = renderHook(() => useSseStatus());

      act(() => {
        syncSseConnection(true);
      });
      expect(result.current).toBe('disconnected');

      act(() => {
        vi.advanceTimersByTime(2000);
      });
      expect(result.current).toBe('reconnecting');
      expect(MockEventSource.instances).toHaveLength(1);

      act(() => {
        MockEventSource.instances[0].emitOpen();
      });
      expect(result.current).toBe('connected');
    } finally {
      act(() => {
        syncSseConnection(false);
      });
      globalThis.EventSource = OriginalEventSource;
    }
  });
});
