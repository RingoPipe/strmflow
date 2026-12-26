import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DisplayLogEvent } from '../../stores/sseLogStore';
import { useLiveLogsVirtualScroll } from './useLiveLogsVirtualScroll';

function makeLog(id: number): DisplayLogEvent {
  return {
    id,
    timestamp: `2026-01-02T10:00:0${id}Z`,
    formattedTime: `10:00:0${id}`,
    level: 'INFO',
    scope: 'sync',
    message: `line-${id}`,
  };
}

function createScrollElement(scrollHeight: number, clientHeight: number, scrollTop: number) {
  const el = document.createElement('div');
  Object.defineProperty(el, 'scrollHeight', { configurable: true, value: scrollHeight });
  Object.defineProperty(el, 'clientHeight', { configurable: true, value: clientHeight });
  Object.defineProperty(el, 'scrollTop', {
    configurable: true,
    writable: true,
    value: scrollTop,
  });
  return el;
}

describe('useLiveLogsVirtualScroll', () => {
  const origRaf = globalThis.requestAnimationFrame;
  const origCancelRaf = globalThis.cancelAnimationFrame;

  afterEach(() => {
    globalThis.requestAnimationFrame = origRaf;
    globalThis.cancelAnimationFrame = origCancelRaf;
  });

  it('cancels pending animation frame on repeated scrollToBottom and unmount', () => {
    const queued: FrameRequestCallback[] = [];
    const rafSpy = vi.fn((cb: FrameRequestCallback) => {
      queued.push(cb);
      return queued.length;
    });
    const cancelSpy = vi.fn();
    globalThis.requestAnimationFrame = rafSpy;
    globalThis.cancelAnimationFrame = cancelSpy;

    const onUnlockAutoScroll = vi.fn();
    const logs = [makeLog(1), makeLog(2)];

    const { result, unmount } = renderHook(() =>
      useLiveLogsVirtualScroll({
        filteredLogs: logs,
        newestFirst: true,
        autoScrollLock: true,
        paused: false,
        onUnlockAutoScroll,
      })
    );

    // Early return when scrollContainerRef is null
    act(() => {
      result.current.scrollToBottom();
    });
    expect(rafSpy).not.toHaveBeenCalled();

    const el = createScrollElement(1000, 300, 0);
    result.current.scrollContainerRef.current = el;

    // First call schedules rAF #1, second call cancels rAF #1 and schedules rAF #2
    act(() => {
      result.current.scrollToBottom();
      result.current.scrollToBottom();
    });
    expect(cancelSpy).toHaveBeenCalledWith(1);
    expect(rafSpy).toHaveBeenCalledTimes(2);
    expect(el.scrollTop).toBe(1000);

    // Unmounting while rAF #2 is pending cancels it
    unmount();
    expect(cancelSpy).toHaveBeenCalledWith(2);
  });

  it('falls back synchronously when requestAnimationFrame is unavailable and handles scroll thresholds', () => {
    // Simulate environment without requestAnimationFrame
    Object.defineProperty(globalThis, 'requestAnimationFrame', {
      configurable: true,
      writable: true,
      value: undefined,
    });

    const onUnlockAutoScroll = vi.fn();
    const logs = [makeLog(1), makeLog(2)];

    const { result, rerender } = renderHook(
      ({
        newestFirst,
        autoScrollLock,
        paused,
      }: {
        newestFirst: boolean;
        autoScrollLock: boolean;
        paused: boolean;
      }) =>
        useLiveLogsVirtualScroll({
          filteredLogs: logs,
          newestFirst,
          autoScrollLock,
          paused,
          onUnlockAutoScroll,
        }),
      {
        initialProps: {
          newestFirst: false,
          autoScrollLock: true,
          paused: true,
        },
      }
    );

    const el = createScrollElement(1000, 300, 680);
    result.current.scrollContainerRef.current = el;

    // Without rAF, programmaticScrollRef resets synchronously so subsequent user scroll unlocks
    act(() => {
      result.current.scrollToBottom();
    });
    expect(el.scrollTop).toBe(1000);

    // Within 32px of bottom -> stays locked
    el.scrollTop = 680;
    act(() => {
      result.current.handleScroll();
    });
    expect(onUnlockAutoScroll).not.toHaveBeenCalled();

    // More than 32px from bottom -> unlocks auto-scroll
    el.scrollTop = 200;
    act(() => {
      result.current.handleScroll();
    });
    expect(onUnlockAutoScroll).toHaveBeenCalledTimes(1);

    // When newestFirst is true or autoScrollLock is false, handleScroll is a no-op
    rerender({ newestFirst: true, autoScrollLock: true, paused: true });
    act(() => {
      result.current.handleScroll();
    });
    rerender({ newestFirst: false, autoScrollLock: false, paused: true });
    act(() => {
      result.current.handleScroll();
    });
    expect(onUnlockAutoScroll).toHaveBeenCalledTimes(1);

    // When scroll container ref is null, handleScroll returns safely
    rerender({ newestFirst: false, autoScrollLock: true, paused: true });
    result.current.scrollContainerRef.current = null;
    act(() => {
      result.current.handleScroll();
    });
    expect(onUnlockAutoScroll).toHaveBeenCalledTimes(1);

    // getItemKey uses composite key for valid entries and falls back to numeric index out of bounds
    expect(result.current.rowVirtualizer.options.getItemKey(0)).toBe('1:2026-01-02T10:00:01Z:sync');
    expect(result.current.rowVirtualizer.options.getItemKey(99)).toBe(99);
  });

  it('cancels pending programmatic scroll rAF when paused or switching to newestFirst', () => {
    const queued: FrameRequestCallback[] = [];
    const rafSpy = vi.fn((cb: FrameRequestCallback) => {
      queued.push(cb);
      return queued.length;
    });
    const cancelSpy = vi.fn();
    globalThis.requestAnimationFrame = rafSpy;
    globalThis.cancelAnimationFrame = cancelSpy;

    const logs = [makeLog(1), makeLog(2)];
    const { result, rerender } = renderHook(
      ({ newestFirst, paused }: { newestFirst: boolean; paused: boolean }) =>
        useLiveLogsVirtualScroll({
          filteredLogs: logs,
          newestFirst,
          autoScrollLock: true,
          paused,
          onUnlockAutoScroll: vi.fn(),
        }),
      { initialProps: { newestFirst: false, paused: false } }
    );

    const el = createScrollElement(1000, 300, 0);
    result.current.scrollContainerRef.current = el;

    act(() => {
      result.current.scrollToBottom();
    });
    expect(rafSpy).toHaveBeenCalledTimes(1);

    rerender({ newestFirst: false, paused: true });
    expect(cancelSpy).toHaveBeenCalledWith(1);

    rerender({ newestFirst: false, paused: false });
    cancelSpy.mockClear();
    const rafCallsBefore = rafSpy.mock.calls.length;
    act(() => {
      result.current.scrollToBottom();
    });
    expect(rafSpy).toHaveBeenCalledTimes(rafCallsBefore + 1);
    const pendingRafId = queued.length;

    rerender({ newestFirst: true, paused: false });
    expect(cancelSpy).toHaveBeenCalledWith(pendingRafId);
  });
});
