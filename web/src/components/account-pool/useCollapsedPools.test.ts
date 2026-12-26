import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { makePool } from '../../test/fixtures';
import { COLLAPSED_POOLS_STORAGE_KEY } from './accountPoolHelpers';
import { useCollapsedPools } from './useCollapsedPools';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useCollapsedPools', () => {
  it('hydrates from localStorage and computes allCollapsed safely for empty and non-empty pools', () => {
    localStorage.setItem(COLLAPSED_POOLS_STORAGE_KEY, JSON.stringify({ 'pool-1': true }));

    const emptyHook = renderHook(() => useCollapsedPools([]));
    expect(emptyHook.result.current.allCollapsed).toBe(false);

    const p1 = makePool({ id: 'pool-1' });
    const p2 = makePool({ id: 'pool-2' });
    const { result } = renderHook(() => useCollapsedPools([p1, p2]));

    expect(result.current.collapsedPools).toEqual({ 'pool-1': true });
    expect(result.current.allCollapsed).toBe(false);

    act(() => {
      result.current.togglePoolCollapsed('pool-2');
    });
    expect(result.current.allCollapsed).toBe(true);
    expect(JSON.parse(localStorage.getItem(COLLAPSED_POOLS_STORAGE_KEY) || '{}')).toEqual({
      'pool-1': true,
      'pool-2': true,
    });
  });

  it('expands a collapsed pool and avoids unnecessary updates when already expanded', () => {
    const p1 = makePool({ id: 'pool-1' });
    const { result } = renderHook(() => useCollapsedPools([p1]));
    const setItemSpy = vi.spyOn(localStorage, 'setItem');

    act(() => {
      result.current.expandPool('pool-1');
    });
    expect(result.current.collapsedPools).toEqual({});
    expect(setItemSpy).not.toHaveBeenCalled();

    act(() => {
      result.current.togglePoolCollapsed('pool-1');
    });
    expect(result.current.collapsedPools['pool-1']).toBe(true);

    act(() => {
      result.current.expandPool('pool-1');
    });
    expect(result.current.collapsedPools['pool-1']).toBe(false);
    expect(setItemSpy).toHaveBeenCalledTimes(2);
  });

  it('treats toggleAllPoolsCollapsed as a no-op when pools list is empty', () => {
    const setItemSpy = vi.spyOn(localStorage, 'setItem');
    const { result } = renderHook(() => useCollapsedPools([]));

    act(() => {
      result.current.toggleAllPoolsCollapsed();
    });
    expect(result.current.collapsedPools).toEqual({});
    expect(result.current.allCollapsed).toBe(false);
    expect(setItemSpy).not.toHaveBeenCalled();
  });

  it('toggles all pools collapsed and expanded and tolerates storage write failures', () => {
    const p1 = makePool({ id: 'pool-1' });
    const p2 = makePool({ id: 'pool-2' });
    const { result } = renderHook(() => useCollapsedPools([p1, p2]));

    act(() => {
      result.current.toggleAllPoolsCollapsed();
    });
    expect(result.current.allCollapsed).toBe(true);
    expect(result.current.collapsedPools).toEqual({ 'pool-1': true, 'pool-2': true });

    vi.spyOn(localStorage, 'setItem').mockImplementationOnce(() => {
      throw new Error('QuotaExceededError');
    });
    expect(() => {
      act(() => {
        result.current.toggleAllPoolsCollapsed();
      });
    }).not.toThrow();
    expect(result.current.allCollapsed).toBe(false);
    expect(result.current.collapsedPools).toEqual({ 'pool-1': false, 'pool-2': false });
  });
});
