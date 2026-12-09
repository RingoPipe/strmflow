import { act, renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { makeOverview } from '../test/fixtures';
import {
  getOverviewSnapshot,
  resetOverviewStore,
  setOverviewSnapshot,
  useOverview,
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
});
