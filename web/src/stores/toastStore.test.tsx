import { act, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  TOAST_AUTO_DISMISS_MS,
  TOAST_CLOSE_ANIMATION_MS,
  TOAST_ERROR_AUTO_DISMISS_MS,
  TOAST_RESUME_MIN_MS,
  clearAllToasts,
  dismissToast,
  getPendingToastTimerCount,
  notify,
  pauseToast,
  resetToastStore,
  resumeToast,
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
      notify('success', '成功 B');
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

  it('persists error toasts by default and honors explicit durationMs or persistent: false opt-outs', () => {
    render(<ToastViewport />);

    act(() => {
      notify('error', '授权链接生成失败');
      notify('info', '常规提示');
      notify('error', '自定义短错误', { durationMs: 2000 });
      notify('error', '非持久错误', { persistent: false });
    });

    // Only info, durationMs error, and persistent: false error schedule auto-dismiss timers
    expect(getPendingToastTimerCount()).toBe(3);

    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(screen.getByText('自定义短错误').parentElement?.className).toContain(
      'animate-toast-out'
    );
    expect(screen.getByText('授权链接生成失败').parentElement?.className).not.toContain(
      'animate-toast-out'
    );

    act(() => {
      vi.advanceTimersByTime(TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.queryByText('自定义短错误')).not.toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(TOAST_AUTO_DISMISS_MS - 2000 - TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.getByText('常规提示').parentElement?.className).toContain('animate-toast-out');

    act(() => {
      vi.advanceTimersByTime(TOAST_ERROR_AUTO_DISMISS_MS - TOAST_AUTO_DISMISS_MS);
    });
    expect(screen.getByText('非持久错误').parentElement?.className).toContain('animate-toast-out');

    act(() => {
      vi.advanceTimersByTime(TOAST_CLOSE_ANIMATION_MS + 60000);
    });
    expect(screen.queryByText('非持久错误')).not.toBeInTheDocument();
    // Persistent error toast remains until manually dismissed
    expect(screen.getByText('授权链接生成失败')).toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);

    act(() => {
      clearAllToasts();
    });
  });

  it('deduplicates identical active error toasts in place and increments repeatCount', () => {
    render(<ToastViewport />);

    let id1 = 0;
    let id2 = 0;
    let id3 = 0;
    act(() => {
      id1 = notify('error', '网络连接失败');
      id2 = notify('error', '网络连接失败');
      id3 = notify('error', '网络连接失败');
    });

    expect(id2).toBe(id1);
    expect(id3).toBe(id1);
    expect(screen.getAllByText('网络连接失败')).toHaveLength(1);
    expect(screen.getByText('×3')).toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(0);

    act(() => {
      clearAllToasts();
    });
  });

  it('pauses and resumes countdown with remaining time and enforces 1200ms minimum floor', () => {
    render(<ToastViewport />);

    let id = 0;
    act(() => {
      id = notify('error', 'OAuth 凭证已过期', { persistent: false });
    });

    act(() => {
      vi.advanceTimersByTime(3000);
      pauseToast(id);
    });

    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);

    // Calling pauseToast twice is idempotent and keeps toast alive indefinitely
    act(() => {
      pauseToast(id);
      vi.advanceTimersByTime(20000);
    });
    expect(screen.getByText('OAuth 凭证已过期')).toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(0);

    // Resuming with 5000ms remaining schedules the remaining 5000ms
    act(() => {
      resumeToast(id);
      resumeToast(id);
    });
    expect(getPendingToastTimerCount()).toBe(1);

    // Advance 4600ms so only 400ms remains, then pause and resume to trigger the 1200ms floor
    act(() => {
      vi.advanceTimersByTime(4600);
      pauseToast(id);
    });
    expect(getPendingToastTimerCount()).toBe(0);

    act(() => {
      resumeToast(id);
    });
    expect(getPendingToastTimerCount()).toBe(1);

    act(() => {
      vi.advanceTimersByTime(TOAST_RESUME_MIN_MS - 1);
    });
    expect(screen.getByText('OAuth 凭证已过期').parentElement?.className).not.toContain(
      'animate-toast-out'
    );

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(screen.getByText('OAuth 凭证已过期').parentElement?.className).toContain(
      'animate-toast-out'
    );

    act(() => {
      vi.advanceTimersByTime(TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.queryByText('OAuth 凭证已过期')).not.toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('cleans up cleanly when manually dismissing a paused toast', () => {
    render(<ToastViewport />);

    let id = 0;
    act(() => {
      id = notify('info', '暂停后关闭');
      pauseToast(id);
    });
    expect(getPendingToastTimerCount()).toBe(0);

    act(() => {
      dismissToast(id);
      resumeToast(id);
    });
    expect(getPendingToastTimerCount()).toBe(1);

    act(() => {
      vi.advanceTimersByTime(TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.queryByText('暂停后关闭')).not.toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('evicts oldest non-error toasts before falling back to FIFO error eviction', () => {
    render(<ToastViewport />);

    act(() => {
      notify('error', '关键错误 1');
      notify('info', '常规消息 1');
      notify('success', '常规消息 2');
      notify('info', '常规消息 3');
      notify('success', '常规消息 4');
    });

    expect(screen.getByText('关键错误 1')).toBeInTheDocument();
    expect(screen.queryByText('常规消息 1')).not.toBeInTheDocument();
    expect(screen.getByText('常规消息 2')).toBeInTheDocument();
    expect(screen.getByText('常规消息 3')).toBeInTheDocument();
    expect(screen.getByText('常规消息 4')).toBeInTheDocument();
    // Persistent error toast has no timer; 3 non-error toasts have timers
    expect(getPendingToastTimerCount()).toBe(3);
    expect(vi.getTimerCount()).toBe(3);

    // Fill all 4 slots with errors and emit a 5th error to trigger FIFO error eviction
    act(() => {
      clearAllToasts();
      notify('error', '错误 A');
      notify('error', '错误 B');
      notify('error', '错误 C');
      notify('error', '错误 D');
      notify('error', '错误 E');
    });

    expect(screen.queryByText('错误 A')).not.toBeInTheDocument();
    expect(screen.getByText('错误 B')).toBeInTheDocument();
    expect(screen.getByText('错误 C')).toBeInTheDocument();
    expect(screen.getByText('错误 D')).toBeInTheDocument();
    expect(screen.getByText('错误 E')).toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);

    act(() => {
      clearAllToasts();
    });
    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('removes dismissed toasts synchronously with zero close timers when prefers-reduced-motion: reduce is active', () => {
    const originalMatchMedia = window.matchMedia;
    Object.defineProperty(window, 'matchMedia', {
      writable: true,
      configurable: true,
      value: vi.fn().mockReturnValue({ matches: true }),
    });

    try {
      render(<ToastViewport />);

      let id = 0;
      act(() => {
        id = notify('info', '立即关闭提示');
      });
      expect(screen.getByText('立即关闭提示')).toBeInTheDocument();
      expect(getPendingToastTimerCount()).toBe(1);

      act(() => {
        dismissToast(id);
      });

      expect(screen.queryByText('立即关闭提示')).not.toBeInTheDocument();
      expect(getPendingToastTimerCount()).toBe(0);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      Object.defineProperty(window, 'matchMedia', {
        writable: true,
        configurable: true,
        value: originalMatchMedia,
      });
    }
  });

  it('upgrades a duplicate non-persistent error toast to persistent and preserves unrelated toasts', () => {
    render(<ToastViewport />);

    let infoId = 0;
    let errId = 0;
    act(() => {
      infoId = notify('info', '后台任务已启动');
      errId = notify('error', '同步超时', { persistent: false });
    });
    expect(getPendingToastTimerCount()).toBe(2);

    // Duplicate persistent error upgrades existing error in place and clears its auto-dismiss timer
    let dupId = 0;
    act(() => {
      dupId = notify('error', '同步超时', { persistent: true });
    });
    expect(dupId).toBe(errId);
    expect(infoId).not.toBe(errId);
    expect(getPendingToastTimerCount()).toBe(1);
    expect(screen.getByText('后台任务已启动')).toBeInTheDocument();
    expect(screen.getByText('×2')).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(TOAST_ERROR_AUTO_DISMISS_MS + TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.queryByText('后台任务已启动')).not.toBeInTheDocument();
    expect(screen.getByText('同步超时')).toBeInTheDocument();

    act(() => {
      clearAllToasts();
    });
  });

  it('creates a fresh error toast when an identical previous error toast is already closing and ignores pause/resume on persistent or unknown ids', () => {
    render(<ToastViewport />);

    let firstId = 0;
    act(() => {
      firstId = notify('error', '重复关闭测试');
      pauseToast(firstId);
      resumeToast(firstId);
      pauseToast(99999);
      resumeToast(99999);
      dismissToast(firstId);
    });

    let secondId = 0;
    act(() => {
      secondId = notify('error', '重复关闭测试');
    });
    expect(secondId).not.toBe(firstId);

    act(() => {
      vi.advanceTimersByTime(TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.getAllByText('重复关闭测试')).toHaveLength(1);
    expect(getPendingToastTimerCount()).toBe(0);

    act(() => {
      clearAllToasts();
    });
  });
});
