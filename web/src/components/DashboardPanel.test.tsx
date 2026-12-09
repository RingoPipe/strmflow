import { act, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DashboardPanel } from './DashboardPanel';
import { fetchMock } from '../test/setup';
import { jsonResponse, makeConfig, makeDrive, makeOverview, makeTask } from '../test/fixtures';

function setVisibilityState(state: 'visible' | 'hidden') {
  Object.defineProperty(document, 'visibilityState', {
    value: state,
    configurable: true,
    writable: true,
  });
  document.dispatchEvent(new Event('visibilitychange'));
}

function makeMediaResp() {
  return {
    emby_summaries: [],
    recent_added: [],
    recent_deleted: [],
    latest_items: [],
    generated_at: '2026-01-01T00:00:00Z',
  };
}

describe('DashboardPanel visibility-aware media polling', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    setVisibilityState('visible');
  });

  afterEach(() => {
    setVisibilityState('visible');
    vi.useRealTimers();
  });

  it('aborts in-flight getDashboardMedia requests on unmount', () => {
    const signals: (AbortSignal | null | undefined)[] = [];
    fetchMock.mockImplementation((_input, init) => {
      signals.push(init?.signal);
      return new Promise<Response>(() => {});
    });

    const { unmount } = render(
      <DashboardPanel
        overview={makeOverview()}
        config={makeConfig()}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        onNavigate={vi.fn()}
        onRefreshAll={vi.fn().mockResolvedValue(undefined)}
        onUnauthorized={vi.fn()}
        notify={vi.fn()}
      />
    );

    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(signals[0]).toBeInstanceOf(AbortSignal);
    expect(signals[0]?.aborted).toBe(false);

    unmount();

    expect(signals[0]?.aborted).toBe(true);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('aborts in-flight requests on tab hide, skips 30s ticks while hidden, and refreshes on restore', async () => {
    const signals: (AbortSignal | null | undefined)[] = [];
    let callCount = 0;

    fetchMock.mockImplementation((_input, init) => {
      callCount++;
      signals.push(init?.signal);
      if (callCount === 1) {
        return new Promise<Response>(() => {});
      }
      return Promise.resolve(jsonResponse(makeMediaResp()));
    });

    render(
      <DashboardPanel
        overview={makeOverview()}
        config={makeConfig()}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        onNavigate={vi.fn()}
        onRefreshAll={vi.fn().mockResolvedValue(undefined)}
        onUnauthorized={vi.fn()}
        notify={vi.fn()}
      />
    );

    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(signals[0]?.aborted).toBe(false);

    // Tab hides: abort in-flight request and skip 30s ticks
    act(() => {
      setVisibilityState('hidden');
    });
    expect(signals[0]?.aborted).toBe(true);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(90000);
    });
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // Tab becomes visible again: refreshes immediately once
    await act(async () => {
      setVisibilityState('visible');
      await Promise.resolve();
    });
    expect(fetchMock).toHaveBeenCalledTimes(2);

    // Next 30s tick fires normally while visible
    await act(async () => {
      await vi.advanceTimersByTimeAsync(30000);
    });
    expect(fetchMock).toHaveBeenCalledTimes(3);
  });

  it('routes HTTP 401 UNAUTHORIZED from getDashboardMedia to onUnauthorized', async () => {
    const onUnauthorized = vi.fn();
    fetchMock.mockResolvedValue(jsonResponse({ error: 'unauthorized' }, 401));

    render(
      <DashboardPanel
        overview={makeOverview()}
        config={makeConfig()}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        onNavigate={vi.fn()}
        onRefreshAll={vi.fn().mockResolvedValue(undefined)}
        onUnauthorized={onUnauthorized}
        notify={vi.fn()}
      />
    );

    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(onUnauthorized).toHaveBeenCalledTimes(1);
  });
});
