import { act, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  TOAST_AUTO_DISMISS_MS,
  TOAST_CLOSE_ANIMATION_MS,
  clearAllToasts,
  dismissToast,
  getPendingToastTimerCount,
  notify,
  resetToastStore,
} from './toastStore';
import { ToastViewport } from '../components/shell/ToastViewport';

describe('toastStore timer tracking and cleanup', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    resetToastStore();
  });

  afterEach(() => {
    resetToastStore();
    vi.useRealTimers();
  });

  it('auto-dismisses toasts and leaves zero pending timers after close animation', () => {
    render(<ToastViewport />);

    act(() => {
      notify('success', '保存成功');
    });

    expect(screen.getByText('保存成功')).toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(1);
    expect(vi.getTimerCount()).toBe(1);

    act(() => {
      vi.advanceTimersByTime(TOAST_AUTO_DISMISS_MS);
    });
    // Auto-dismiss timer cleared, close-animation timer scheduled
    expect(getPendingToastTimerCount()).toBe(1);
    expect(vi.getTimerCount()).toBe(1);

    act(() => {
      vi.advanceTimersByTime(TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.queryByText('保存成功')).not.toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('clears auto-dismiss timer on manual dismiss and leaves zero timers after animation', () => {
    render(<ToastViewport />);

    let id = 0;
    act(() => {
      id = notify('info', '正在同步');
    });

    expect(screen.getByText('正在同步')).toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(1);
    expect(vi.getTimerCount()).toBe(1);

    // Manually dismiss before auto-dismiss fires
    act(() => {
      dismissToast(id);
    });
    // Only the 200ms close animation timer remains; the 3400ms timer was cleared
    expect(getPendingToastTimerCount()).toBe(1);
    expect(vi.getTimerCount()).toBe(1);

    // Calling dismissToast twice is idempotent and does not schedule extra timers
    act(() => {
      dismissToast(id);
    });
    expect(getPendingToastTimerCount()).toBe(1);
    expect(vi.getTimerCount()).toBe(1);

    act(() => {
      vi.advanceTimersByTime(TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.queryByText('正在同步')).not.toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('clears all pending timers when ToastViewport unmounts', () => {
    const { unmount } = render(<ToastViewport />);

    let id1 = 0;
    act(() => {
      id1 = notify('info', '提示 A');
      notify('error', '错误 B');
      dismissToast(id1); // leaves 1 close timer + 1 auto-dismiss timer
    });

    expect(getPendingToastTimerCount()).toBe(2);
    expect(vi.getTimerCount()).toBe(2);

    unmount();

    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('clears timers for evicted toasts when exceeding max capacity', () => {
    render(<ToastViewport />);

    act(() => {
      for (let i = 1; i <= 6; i++) {
        notify('info', `消息 ${i}`);
      }
    });

    // At most 4 toasts are retained, so only 4 timers should remain
    expect(getPendingToastTimerCount()).toBe(4);
    expect(vi.getTimerCount()).toBe(4);
    expect(screen.queryByText('消息 1')).not.toBeInTheDocument();
    expect(screen.queryByText('消息 2')).not.toBeInTheDocument();
    expect(screen.getByText('消息 6')).toBeInTheDocument();

    act(() => {
      clearAllToasts();
    });
    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });
});
