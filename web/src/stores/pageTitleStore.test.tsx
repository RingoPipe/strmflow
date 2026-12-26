import { act, render, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import {
  getPageSubTitle,
  resetPageSubTitleForTest,
  setPageSubTitle,
  usePageSubTitle,
  useSubPageTitle,
} from './pageTitleStore';
import { runSessionResetHandlers } from './sessionResetRegistry';

function SubPageOwner({ title }: { title?: string | null }) {
  useSubPageTitle(title);
  return null;
}

describe('pageTitleStore', () => {
  beforeEach(() => {
    resetPageSubTitleForTest();
  });

  afterEach(() => {
    act(() => {
      resetPageSubTitleForTest();
    });
  });

  it('normalizes whitespace, ignores redundant updates, and notifies subscribers', () => {
    let renders = 0;
    const { result } = renderHook(() => {
      renders += 1;
      return usePageSubTitle();
    });

    expect(result.current).toBeNull();
    expect(getPageSubTitle()).toBeNull();
    const initialRenders = renders;

    act(() => {
      setPageSubTitle('   ');
    });
    expect(result.current).toBeNull();
    expect(renders).toBe(initialRenders);

    act(() => {
      setPageSubTitle('  账号池管理  ');
    });
    expect(result.current).toBe('账号池管理');
    expect(getPageSubTitle()).toBe('账号池管理');
    expect(renders).toBe(initialRenders + 1);

    act(() => {
      setPageSubTitle('账号池管理');
    });
    expect(renders).toBe(initialRenders + 1);

    act(() => {
      setPageSubTitle(null);
    });
    expect(result.current).toBeNull();
    expect(renders).toBe(initialRenders + 2);
  });

  it('tracks subtitle ownership in useSubPageTitle so stale unmounts do not clobber newer owners', () => {
    const { result } = renderHook(() => usePageSubTitle());

    const first = render(<SubPageOwner title="  驱动器配置  " />);
    expect(result.current).toBe('驱动器配置');

    first.rerender(<SubPageOwner title="驱动器配置" />);
    expect(result.current).toBe('驱动器配置');

    const second = render(<SubPageOwner title="同步任务" />);
    expect(result.current).toBe('同步任务');

    // Unmounting the previous owner must preserve the active owner's subtitle
    first.unmount();
    expect(result.current).toBe('同步任务');

    // Clearing via undefined and unmounting the active owner is a safe no-op when already null
    second.rerender(<SubPageOwner title={undefined} />);
    expect(result.current).toBeNull();
    second.unmount();
    expect(result.current).toBeNull();
  });

  it('clears owned subtitle on unmount when still active and respects manual override', () => {
    const { result } = renderHook(() => usePageSubTitle());

    const owned = render(<SubPageOwner title="运行日志" />);
    expect(result.current).toBe('运行日志');

    owned.unmount();
    expect(result.current).toBeNull();

    const ownedAgain = render(<SubPageOwner title="通知渠道" />);
    expect(result.current).toBe('通知渠道');

    act(() => {
      setPageSubTitle('手动覆盖标题');
    });
    expect(result.current).toBe('手动覆盖标题');

    // Manual setPageSubTitle clears owner, so unmounting old owner must not wipe it
    ownedAgain.unmount();
    expect(result.current).toBe('手动覆盖标题');
  });

  it('resets subtitle when session reset handlers run', () => {
    setPageSubTitle('系统设置');
    expect(getPageSubTitle()).toBe('系统设置');

    runSessionResetHandlers();
    expect(getPageSubTitle()).toBeNull();
  });
});
