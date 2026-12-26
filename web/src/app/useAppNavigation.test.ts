import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ModuleTabKey } from '../types/common';
import { useAppNavigation } from './useAppNavigation';

const routerMocks = vi.hoisted(() => ({
  getInitialTab: vi.fn<() => ModuleTabKey>(() => 'dashboard'),
  navigateToTab: vi.fn<(tab: ModuleTabKey) => void>(),
  subscribeToNavigation: vi.fn<(listener: (tab: ModuleTabKey) => void) => () => void>(),
  commitHistoryNavigation: vi.fn<(tab?: ModuleTabKey) => void>(),
  rollbackHistoryNavigation:
    vi.fn<
      (
        tab: ModuleTabKey,
        opts?: { targetHistoryIdx?: number | null; preserveCommittedIdx?: boolean }
      ) => void
    >(),
  getCurrentHistoryIdx: vi.fn<() => number | null>(() => 3),
}));

const mediaQueryMock = vi.hoisted(() => ({
  matches: false,
}));

vi.mock('../utils/router', () => routerMocks);
vi.mock('../hooks/useMediaQuery', () => ({
  useMediaQuery: () => mediaQueryMock.matches,
}));

describe('useAppNavigation', () => {
  let navListener: ((tab: ModuleTabKey) => void) | null = null;
  let unsubscribeSpy: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    navListener = null;
    unsubscribeSpy = vi.fn();
    mediaQueryMock.matches = false;
    routerMocks.getInitialTab.mockReset().mockReturnValue('dashboard');
    routerMocks.navigateToTab.mockReset();
    routerMocks.commitHistoryNavigation.mockReset();
    routerMocks.rollbackHistoryNavigation.mockReset();
    routerMocks.getCurrentHistoryIdx.mockReset().mockReturnValue(3);
    routerMocks.subscribeToNavigation.mockReset().mockImplementation((listener) => {
      navListener = listener;
      return unsubscribeSpy;
    });
  });

  it('navigates between tabs with confirmLeave guard, prevents duplicate in-flight transitions, and resets scrollTop', async () => {
    let resolveConfirm!: (allowed: boolean) => void;
    const confirmLeave = vi
      .fn<() => Promise<boolean>>()
      .mockResolvedValueOnce(false)
      .mockImplementationOnce(
        () =>
          new Promise<boolean>((resolve) => {
            resolveConfirm = resolve;
          })
      );

    const mainEl = document.createElement('main');
    mainEl.scrollTop = 240;
    const mainRef = { current: mainEl };

    const { result, unmount } = renderHook(() => useAppNavigation({ confirmLeave, mainRef }));

    expect(result.current.activeTab).toBe('dashboard');
    expect(mainEl.scrollTop).toBe(0);

    // Same-tab navigation is a no-op.
    await act(async () => {
      await result.current.navigateTab('dashboard');
    });
    expect(confirmLeave).not.toHaveBeenCalled();

    // Rejected confirmLeave blocks tab switch.
    await act(async () => {
      await result.current.navigateTab('tasks');
    });
    expect(confirmLeave).toHaveBeenCalledTimes(1);
    expect(result.current.activeTab).toBe('dashboard');
    expect(routerMocks.navigateToTab).not.toHaveBeenCalled();

    // Concurrent navigateTab while confirmLeave is pending is ignored.
    mainEl.scrollTop = 180;
    let firstNav!: Promise<void>;
    act(() => {
      firstNav = result.current.navigateTab('tasks');
      void result.current.navigateTab('logs');
    });
    expect(confirmLeave).toHaveBeenCalledTimes(2);

    // Popstate arriving while programmatic navigateTab is pending rolls back to current tab.
    act(() => {
      navListener?.('drives');
    });
    expect(routerMocks.rollbackHistoryNavigation).toHaveBeenCalledWith('dashboard');

    await act(async () => {
      resolveConfirm(true);
      await firstNav;
    });
    expect(result.current.activeTab).toBe('tasks');
    expect(routerMocks.navigateToTab).toHaveBeenCalledWith('tasks');
    expect(mainEl.scrollTop).toBe(0);

    unmount();
    expect(unsubscribeSpy).toHaveBeenCalledTimes(1);
  });

  it('handles browser history popstate commits, rollbacks, and overlapping popstate guards', async () => {
    let resolveConfirm!: (allowed: boolean) => void;
    const confirmLeave = vi
      .fn<() => Promise<boolean>>()
      .mockResolvedValueOnce(false)
      .mockImplementationOnce(
        () =>
          new Promise<boolean>((resolve) => {
            resolveConfirm = resolve;
          })
      );
    const mainRef = { current: null };

    const { result } = renderHook(() => useAppNavigation({ confirmLeave, mainRef }));

    // Popstate to the already-active tab commits without prompting.
    act(() => {
      navListener?.('dashboard');
    });
    expect(routerMocks.commitHistoryNavigation).toHaveBeenCalledTimes(1);
    expect(confirmLeave).not.toHaveBeenCalled();

    // Popstate rejected by confirmLeave rolls back to current tab.
    await act(async () => {
      navListener?.('drives');
      await Promise.resolve();
    });
    expect(routerMocks.rollbackHistoryNavigation).toHaveBeenCalledWith('dashboard');
    expect(result.current.activeTab).toBe('dashboard');

    // Overlapping popstate while confirmLeave is pending rolls back to the pending history target.
    routerMocks.getCurrentHistoryIdx.mockReturnValue(7);
    act(() => {
      navListener?.('workflows');
    });
    act(() => {
      navListener?.('logs');
    });
    expect(routerMocks.rollbackHistoryNavigation).toHaveBeenLastCalledWith('workflows', {
      targetHistoryIdx: 7,
      preserveCommittedIdx: true,
    });

    await act(async () => {
      resolveConfirm(true);
      await Promise.resolve();
    });
    expect(routerMocks.commitHistoryNavigation).toHaveBeenLastCalledWith('workflows');
    expect(result.current.activeTab).toBe('workflows');
  });

  it('manages mobileNavOpen and closes it automatically on desktop layout', () => {
    const confirmLeave = vi.fn<() => Promise<boolean>>().mockResolvedValue(true);
    const mainRef = { current: null };

    const { result, rerender } = renderHook(() => useAppNavigation({ confirmLeave, mainRef }));

    expect(result.current.mobileNavOpen).toBe(false);
    act(() => {
      result.current.handleOpenMobileNav();
    });
    expect(result.current.mobileNavOpen).toBe(true);

    mediaQueryMock.matches = true;
    rerender();
    expect(result.current.mobileNavOpen).toBe(false);
  });
});
