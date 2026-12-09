import { act, fireEvent, render, screen, within } from '@testing-library/react';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  TOAST_AUTO_DISMISS_MS,
  TOAST_CLOSE_ANIMATION_MS,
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
});
