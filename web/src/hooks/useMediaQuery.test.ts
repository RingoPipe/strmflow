import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useIsMobile, useMediaQuery } from './useMediaQuery';

describe('useMediaQuery', () => {
  const originalMatchMedia = window.matchMedia;

  afterEach(() => {
    window.matchMedia = originalMatchMedia;
  });

  it('tracks modern MediaQueryList change events', () => {
    let matches = true;
    const listeners = new Set<() => void>();
    const mql = {
      get matches() {
        return matches;
      },
      media: '(max-width: 767px)',
      addEventListener: vi.fn((_ev: string, cb: () => void) => listeners.add(cb)),
      removeEventListener: vi.fn((_ev: string, cb: () => void) => listeners.delete(cb)),
    };
    window.matchMedia = vi.fn().mockReturnValue(mql);

    const { result, unmount } = renderHook(() => useIsMobile());
    expect(result.current).toBe(true);

    act(() => {
      matches = false;
      listeners.forEach((cb) => cb());
    });
    expect(result.current).toBe(false);

    unmount();
    expect(mql.removeEventListener).toHaveBeenCalledTimes(1);
  });

  it('falls back to legacy addListener / removeListener for older WebViews', () => {
    let matches = false;
    const listeners = new Set<() => void>();
    const mql = {
      get matches() {
        return matches;
      },
      media: '(max-width: 767px)',
      addListener: vi.fn((cb: () => void) => listeners.add(cb)),
      removeListener: vi.fn((cb: () => void) => listeners.delete(cb)),
    };
    window.matchMedia = vi.fn().mockReturnValue(mql);

    const { result, unmount } = renderHook(() => useMediaQuery('(max-width: 767px)'));
    expect(result.current).toBe(false);

    act(() => {
      matches = true;
      listeners.forEach((cb) => cb());
    });
    expect(result.current).toBe(true);

    unmount();
    expect(mql.removeListener).toHaveBeenCalledTimes(1);
  });

  it('returns false safely when matchMedia is unavailable', () => {
    window.matchMedia = undefined as unknown as typeof window.matchMedia;
    const { result } = renderHook(() => useIsMobile());
    expect(result.current).toBe(false);
  });

  it('handles MediaQueryList objects without event listener methods', () => {
    window.matchMedia = vi.fn().mockReturnValue({
      matches: true,
      media: '(min-width: 1024px)',
    });
    const { result, unmount } = renderHook(() => useMediaQuery('(min-width: 1024px)'));
    expect(result.current).toBe(true);
    expect(() => unmount()).not.toThrow();
  });

  it('returns false safely when matchMedia throws and cleans up previous listeners on query changes', () => {
    window.matchMedia = vi.fn(() => {
      throw new Error('matchMedia unavailable');
    });
    const { result: errorResult } = renderHook(() => useMediaQuery('(max-width: 767px)'));
    expect(errorResult.current).toBe(false);

    const removeA = vi.fn();
    const removeB = vi.fn();
    window.matchMedia = vi.fn((query: string) => ({
      matches: query.includes('1024'),
      media: query,
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: query.includes('1024') ? removeB : removeA,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })) as unknown as typeof window.matchMedia;

    const { result, rerender, unmount } = renderHook(({ q }) => useMediaQuery(q), {
      initialProps: { q: '(max-width: 767px)' },
    });
    expect(result.current).toBe(false);

    rerender({ q: '(min-width: 1024px)' });
    expect(result.current).toBe(true);
    expect(removeA).toHaveBeenCalledTimes(1);

    unmount();
    expect(removeB).toHaveBeenCalledTimes(1);
  });
});
