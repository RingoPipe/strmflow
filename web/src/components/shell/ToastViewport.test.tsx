import { act, fireEvent, render, screen, within } from '@testing-library/react';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  TOAST_AUTO_DISMISS_MS,
  TOAST_CLOSE_ANIMATION_MS,
  TOAST_ERROR_AUTO_DISMISS_MS,
  TOAST_RESUME_MIN_MS,
  clearAllToasts,
  getPendingToastTimerCount,
  notify,
} from '../../stores/toastStore';
import { ToastViewport } from './ToastViewport';

describe('ToastViewport', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('pre-mounts assertive alert and polite status live regions even when empty', () => {
    render(<ToastViewport />);

    const alertRegion = screen.getByTestId('toast-alert-region');
    expect(alertRegion).toHaveAttribute('role', 'alert');
    expect(alertRegion).toHaveAttribute('aria-live', 'assertive');
    expect(alertRegion).toHaveAttribute('aria-atomic', 'false');

    const statusRegion = screen.getByTestId('toast-status-region');
    expect(statusRegion).toHaveAttribute('role', 'status');
    expect(statusRegion).toHaveAttribute('aria-live', 'polite');
    expect(statusRegion).toHaveAttribute('aria-atomic', 'false');
  });

  it('routes error toasts to alert region and success/info toasts to status region with accessible markup', async () => {
    const { container } = render(<ToastViewport />);

    act(() => {
      notify('error', '保存配置失败');
      notify('success', '配置已保存');
      notify('info', '正在刷新目录树');
    });

    const alertRegion = screen.getByTestId('toast-alert-region');
    const statusRegion = screen.getByTestId('toast-status-region');

    expect(within(alertRegion).getByText('保存配置失败')).toBeInTheDocument();
    expect(within(alertRegion).queryByText('配置已保存')).not.toBeInTheDocument();

    expect(within(statusRegion).getByText('配置已保存')).toBeInTheDocument();
    expect(within(statusRegion).getByText('正在刷新目录树')).toBeInTheDocument();
    expect(within(statusRegion).queryByText('保存配置失败')).not.toBeInTheDocument();

    // All close buttons have accessible labels and decorative SVG icons are hidden
    expect(screen.getAllByRole('button', { name: '关闭通知' })).toHaveLength(3);
    for (const svg of container.querySelectorAll('svg')) {
      expect(svg).toHaveAttribute('aria-hidden', 'true');
    }

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('enforces maximum queue length of 4 by evicting the oldest toast', () => {
    render(<ToastViewport />);

    act(() => {
      notify('info', '消息 1');
      notify('info', '消息 2');
      notify('success', '消息 3');
      notify('error', '消息 4');
      notify('info', '消息 5');
    });

    expect(screen.queryByText('消息 1')).not.toBeInTheDocument();
    expect(screen.getByText('消息 2')).toBeInTheDocument();
    expect(screen.getByText('消息 3')).toBeInTheDocument();
    expect(screen.getByText('消息 4')).toBeInTheDocument();
    expect(screen.getByText('消息 5')).toBeInTheDocument();
  });

  it('supports manual dismissal and auto-dismissal lifecycle with exit animation', () => {
    vi.useFakeTimers();
    render(<ToastViewport />);

    act(() => {
      notify('info', '手动关闭测试');
      notify('success', '自动关闭测试');
    });

    // Click close button on first toast -> transitions to animate-toast-out then unmounts
    const closeButtons = screen.getAllByRole('button', { name: '关闭通知' });
    fireEvent.click(closeButtons[0]);

    const manualToastText = screen.getByText('手动关闭测试');
    expect(manualToastText.parentElement?.className).toContain('animate-toast-out');

    act(() => {
      vi.advanceTimersByTime(TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.queryByText('手动关闭测试')).not.toBeInTheDocument();
    expect(screen.getByText('自动关闭测试')).toBeInTheDocument();

    // Advance remaining auto-dismiss duration (TOAST_CLOSE_ANIMATION_MS already elapsed above)
    act(() => {
      vi.advanceTimersByTime(TOAST_AUTO_DISMISS_MS - TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.getByText('自动关闭测试').parentElement?.className).toContain(
      'animate-toast-out'
    );

    act(() => {
      vi.advanceTimersByTime(TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.queryByText('自动关闭测试')).not.toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(0);
  });

  it('clears all toasts and pending timers on unmount', () => {
    vi.useFakeTimers();
    const { unmount } = render(<ToastViewport />);

    act(() => {
      notify('info', '待清理消息');
    });
    expect(getPendingToastTimerCount()).toBeGreaterThan(0);

    unmount();
    expect(getPendingToastTimerCount()).toBe(0);
  });

  it('pauses countdown on hover and resumes on leave with visual indicator', () => {
    vi.useFakeTimers();
    render(<ToastViewport />);

    act(() => {
      notify('error', '生成重新授权链接失败', { persistent: false });
    });

    const toastEl = screen.getByText('生成重新授权链接失败').parentElement as HTMLElement;
    const bar = within(toastEl).getByTestId('toast-countdown-bar');
    const track = within(toastEl).getByTestId('toast-countdown-track');

    expect(track.className).toContain('motion-reduce:hidden');
    expect(bar.style.animationDuration).toBe(`${TOAST_ERROR_AUTO_DISMISS_MS}ms`);
    expect(bar.style.animationPlayState).toBe('running');
    expect(screen.queryByText('已暂停')).not.toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(7500);
    });

    fireEvent.mouseEnter(toastEl);
    expect(toastEl).toHaveAttribute('data-toast-paused', 'true');
    expect(screen.getByText('已暂停')).toBeInTheDocument();
    expect(bar.style.animationPlayState).toBe('paused');
    expect(getPendingToastTimerCount()).toBe(0);

    act(() => {
      vi.advanceTimersByTime(15000);
    });
    expect(screen.getByText('生成重新授权链接失败')).toBeInTheDocument();

    fireEvent.mouseLeave(toastEl);
    expect(toastEl).toHaveAttribute('data-toast-paused', 'false');
    expect(screen.queryByText('已暂停')).not.toBeInTheDocument();

    const resumedBar = within(toastEl).getByTestId('toast-countdown-bar');
    expect(resumedBar.style.animationPlayState).toBe('running');
    expect(resumedBar.style.animationDuration).toBe(`${TOAST_RESUME_MIN_MS}ms`);

    act(() => {
      vi.advanceTimersByTime(TOAST_RESUME_MIN_MS - 1);
    });
    expect(toastEl.className).not.toContain('animate-toast-out');

    act(() => {
      vi.advanceTimersByTime(1 + TOAST_CLOSE_ANIMATION_MS);
    });
    expect(screen.queryByText('生成重新授权链接失败')).not.toBeInTheDocument();
    expect(getPendingToastTimerCount()).toBe(0);
  });

  it('hides countdown bar and paused badge on persistent error toasts and renders repeatCount badge', () => {
    vi.useFakeTimers();
    render(<ToastViewport />);

    act(() => {
      notify('error', '同步接口返回 500');
      notify('error', '同步接口返回 500');
    });

    const toastEl = screen.getByText('同步接口返回 500').parentElement as HTMLElement;
    expect(toastEl).toHaveAttribute('data-toast-persistent', 'true');
    expect(within(toastEl).queryByTestId('toast-countdown-track')).not.toBeInTheDocument();
    expect(within(toastEl).getByText('×2')).toBeInTheDocument();

    fireEvent.mouseEnter(toastEl);
    expect(within(toastEl).queryByText('已暂停')).not.toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(30000);
    });
    expect(screen.getByText('同步接口返回 500')).toBeInTheDocument();

    act(() => {
      clearAllToasts();
    });
  });

  it('pauses on keyboard focus inside toast and ignores internal blur transitions', () => {
    vi.useFakeTimers();
    render(<ToastViewport />);

    act(() => {
      notify('info', '正在刷新目录树');
    });

    const toastEl = screen.getByText('正在刷新目录树').parentElement as HTMLElement;
    const closeBtn = within(toastEl).getByRole('button', { name: '关闭通知' });

    fireEvent.focus(closeBtn);
    expect(toastEl).toHaveAttribute('data-toast-paused', 'true');
    expect(getPendingToastTimerCount()).toBe(0);

    // Moving focus to another element within the same toast must not resume the timer
    fireEvent.blur(closeBtn, { relatedTarget: toastEl });
    expect(toastEl).toHaveAttribute('data-toast-paused', 'true');
    expect(getPendingToastTimerCount()).toBe(0);

    // Hovering while focused and then leaving pointer must keep toast paused until blur
    fireEvent.mouseEnter(toastEl);
    fireEvent.mouseLeave(toastEl);
    expect(toastEl).toHaveAttribute('data-toast-paused', 'true');
    expect(getPendingToastTimerCount()).toBe(0);

    // Blurring outside the toast resumes the timer
    fireEvent.blur(closeBtn, { relatedTarget: document.body });
    expect(toastEl).toHaveAttribute('data-toast-paused', 'false');
    expect(getPendingToastTimerCount()).toBe(1);

    act(() => {
      clearAllToasts();
    });
    expect(getPendingToastTimerCount()).toBe(0);
  });

  it('avoids phantom top offset on status region when no error toasts exist and passes axe-core', async () => {
    const { container } = render(<ToastViewport />);

    act(() => {
      notify('success', '已读取 12 个域名群组');
    });

    const viewport = screen.getByTestId('toast-viewport');
    const alertRegion = screen.getByTestId('toast-alert-region');
    const statusRegion = screen.getByTestId('toast-status-region');

    expect(viewport.className).not.toContain('gap-2');
    expect(alertRegion).toBeInTheDocument();
    expect(statusRegion.className).not.toContain('mt-2');

    act(() => {
      notify('error', 'Google OAuth 客户端凭证已过期');
    });
    expect(statusRegion.className).toContain('mt-2');

    // Pause success toast and run axe-core across both active regions
    const successToast = screen.getByText('已读取 12 个域名群组').parentElement as HTMLElement;
    fireEvent.mouseEnter(successToast);
    expect(screen.getByText('已暂停')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
