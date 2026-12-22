import { act, renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { makeOverview } from '../test/fixtures';
import {
  getOverviewSnapshot,
  resetOverviewStore,
  setOverviewSnapshot,
  useOverview,
  useOverviewSelector,
} from './overviewStore';

describe('overviewStore', () => {
  it('starts null and updates subscribers on snapshot changes', () => {
    expect(getOverviewSnapshot()).toBeNull();

    let renders = 0;
    const { result, unmount } = renderHook(() => {
      renders += 1;
      return useOverview();
    });

    expect(result.current).toBeNull();
    expect(renders).toBe(1);

    const first = makeOverview({ total_drives: 3, total_indexed_nodes: 250 });
    act(() => {
      setOverviewSnapshot(first);
    });

    expect(getOverviewSnapshot()).toBe(first);
    expect(result.current).toBe(first);
    expect(renders).toBe(2);

    // Structurally identical snapshot must NOT re-render subscribers or replace reference
    const duplicate = makeOverview({ total_drives: 3, total_indexed_nodes: 250 });
    act(() => {
      setOverviewSnapshot(duplicate);
    });

    expect(getOverviewSnapshot()).toBe(first);
    expect(result.current).toBe(first);
    expect(renders).toBe(2);

    // Mutating any field triggers a new snapshot and re-render
    const updated = makeOverview({ total_drives: 4, total_indexed_nodes: 250 });
    act(() => {
      setOverviewSnapshot(updated);
    });

    expect(getOverviewSnapshot()).toBe(updated);
    expect(result.current).toBe(updated);
    expect(renders).toBe(3);

    // Clearing to null notifies once, and repeated null/reset is a no-op
    act(() => {
      setOverviewSnapshot(null);
    });
    expect(getOverviewSnapshot()).toBeNull();
    expect(result.current).toBeNull();
    expect(renders).toBe(4);

    act(() => {
      setOverviewSnapshot(null);
      resetOverviewStore();
    });
    expect(renders).toBe(4);

    unmount();
  });

  it('notifies subscribers on resetOverviewStore when non-empty', () => {
    const { result } = renderHook(() => useOverview());

    act(() => {
      setOverviewSnapshot(makeOverview({ active_watches: 2 }));
    });
    expect(result.current?.active_watches).toBe(2);

    act(() => {
      resetOverviewStore();
    });
    expect(result.current).toBeNull();
    expect(getOverviewSnapshot()).toBeNull();
  });

  it('skips notifications when only uptime_seconds increments across idle polls', () => {
    let renders = 0;
    const { result, unmount } = renderHook(() => {
      renders += 1;
      return useOverview();
    });

    const initial = makeOverview({
      total_indexed_nodes: 1200,
      uptime_seconds: 3600,
      uptime_display: '1h 0m',
    });
    act(() => {
      setOverviewSnapshot(initial);
    });

    expect(result.current).toBe(initial);
    expect(getOverviewSnapshot()?.uptime_seconds).toBe(3600);
    const baselineRenders = renders;

    for (let i = 1; i <= 10; i += 1) {
      act(() => {
        setOverviewSnapshot(
          makeOverview({
            total_indexed_nodes: 1200,
            uptime_seconds: 3600 + i * 8,
            uptime_display: '1h 0m',
          })
        );
      });
    }

    expect(renders).toBe(baselineRenders);
    expect(getOverviewSnapshot()).toBe(initial);

    // Real field changes still publish the full snapshot including uptime_seconds
    const nextReal = makeOverview({
      total_indexed_nodes: 1205,
      uptime_seconds: 3688,
      uptime_display: '1h 1m',
    });
    act(() => {
      setOverviewSnapshot(nextReal);
    });

    expect(renders).toBe(baselineRenders + 1);
    expect(getOverviewSnapshot()).toBe(nextReal);
    expect(getOverviewSnapshot()?.uptime_seconds).toBe(3688);

    unmount();
  });

  it('re-renders useOverviewSelector subscribers only when the selected slice changes', () => {
    let nodeRenders = 0;
    let uptimeRenders = 0;

    const nodesHook = renderHook(() => {
      nodeRenders += 1;
      return useOverviewSelector((ov) => ov?.total_indexed_nodes ?? 0);
    });
    const uptimeHook = renderHook(() => {
      uptimeRenders += 1;
      return useOverviewSelector((ov) => ov?.uptime_display || '-');
    });

    act(() => {
      setOverviewSnapshot(
        makeOverview({
          total_indexed_nodes: 500,
          uptime_seconds: 60,
          uptime_display: '1m 0s',
          active_watches: 1,
        })
      );
    });

    expect(nodesHook.result.current).toBe(500);
    expect(uptimeHook.result.current).toBe('1m 0s');
    const nodesBaseline = nodeRenders;
    const uptimeBaseline = uptimeRenders;

    // Unselected uptime_display ticks must not re-render the indexed-nodes selector
    for (let i = 1; i <= 5; i += 1) {
      act(() => {
        setOverviewSnapshot(
          makeOverview({
            total_indexed_nodes: 500,
            uptime_seconds: 60 + i * 8,
            uptime_display: `1m ${i * 8}s`,
            active_watches: 1,
          })
        );
      });
    }

    expect(nodeRenders).toBe(nodesBaseline);
    expect(uptimeRenders).toBe(uptimeBaseline + 5);
    expect(uptimeHook.result.current).toBe('1m 40s');

    // Unselected active_watches change must not re-render either selector
    act(() => {
      setOverviewSnapshot(
        makeOverview({
          total_indexed_nodes: 500,
          uptime_seconds: 108,
          uptime_display: '1m 40s',
          active_watches: 3,
        })
      );
    });

    expect(nodeRenders).toBe(nodesBaseline);
    expect(uptimeRenders).toBe(uptimeBaseline + 5);

    // Selected field change triggers only the matching selector
    act(() => {
      setOverviewSnapshot(
        makeOverview({
          total_indexed_nodes: 750,
          uptime_seconds: 116,
          uptime_display: '1m 40s',
          active_watches: 3,
        })
      );
    });

    expect(nodesHook.result.current).toBe(750);
    expect(nodeRenders).toBe(nodesBaseline + 1);
    expect(uptimeRenders).toBe(uptimeBaseline + 5);

    nodesHook.unmount();
    uptimeHook.unmount();
  });
});
