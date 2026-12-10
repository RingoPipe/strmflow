import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  clearSseLogs,
  formatLogTimestamp,
  seedSseLogs,
  syncSseConnection,
  useSseConnected,
  useSseLogArrivalCount,
  useSseLogs,
} from './sseLogStore';
import { MockEventSource } from '../test/setup';

describe('sseLogStore batching, pre-formatted timestamps, and monotonic arrival counter', () => {
  afterEach(() => {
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

  it('batches rapid SSE messages per animation frame and keeps arrival counter monotonic past 500 entries', () => {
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

    // Emit 520 rapid messages within a single animation frame
    act(() => {
      for (let i = 1; i <= 520; i++) {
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

    // Buffer is capped at 500 while arrival counter incremented by all 520 events
    expect(result.current.logs).toHaveLength(500);
    expect(result.current.logs[0].message).toBe('event-21');
    expect(result.current.logs[499].message).toBe('event-520');
    expect(result.current.logs[499].formattedTime).toMatch(/^\d{2}:\d{2}:\d{2}$/);
    expect(result.current.arrivalCount - initialArrivals).toBe(520);
    // Batched into a single React re-render instead of 520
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
});
