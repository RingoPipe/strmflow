import { act, render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  LiveStatus,
  SkeletonKpiCard,
  SkeletonListRows,
  SkeletonTableRows,
  SkeletonTextBlock,
  StatusDot,
} from './Status';

describe('LiveStatus', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('pre-mounts a polite status region with mount suppression and visuallyHidden support', async () => {
    const { container, rerender } = render(
      <LiveStatus visuallyHidden message="当前显示 5 条记录" />
    );

    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveAttribute('aria-atomic', 'true');
    expect(status).toHaveClass('sr-only');
    expect(status).toHaveTextContent('');

    rerender(<LiveStatus visuallyHidden message="当前显示 2 条记录" />);
    expect(screen.getByRole('status')).toBe(status);
    expect(status).toHaveTextContent('当前显示 2 条记录');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('suppresses announcements while ready is false and captures the first ready baseline silently', () => {
    const { rerender } = render(<LiveStatus ready={false} message="" />);
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent('');

    rerender(<LiveStatus ready={true} message="当前显示 10 条记录" />);
    expect(status).toHaveTextContent('');

    rerender(<LiveStatus ready={true} message="当前显示 3 条记录" />);
    expect(status).toHaveTextContent('当前显示 3 条记录');
  });

  it('debounces rapid message updates and cancels pending timers when reverting to baseline', () => {
    vi.useFakeTimers();
    const { rerender } = render(<LiveStatus debounceMs={250} message="当前显示 10 条记录" />);
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent('');

    rerender(<LiveStatus debounceMs={250} message="当前显示 4 条记录" />);
    rerender(<LiveStatus debounceMs={250} message="暂无匹配记录" />);

    act(() => {
      vi.advanceTimersByTime(249);
    });
    expect(status).toHaveTextContent('');

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(status).toHaveTextContent('暂无匹配记录');

    rerender(<LiveStatus debounceMs={250} message="当前显示 1 条记录" />);
    rerender(<LiveStatus debounceMs={250} message="暂无匹配记录" />);
    act(() => {
      vi.advanceTimersByTime(300);
    });
    expect(status).toHaveTextContent('暂无匹配记录');
  });

  it('supports role=log with aria-atomic=false for sequential container output', async () => {
    const { container, rerender } = render(
      <LiveStatus role="log">
        <div>第一条日志</div>
      </LiveStatus>
    );

    const logRegion = screen.getByRole('log');
    expect(logRegion).toHaveAttribute('aria-live', 'polite');
    expect(logRegion).toHaveAttribute('aria-atomic', 'false');
    expect(logRegion).toHaveTextContent('第一条日志');

    rerender(
      <LiveStatus role="log">
        <div>第一条日志</div>
        <div>第二条日志</div>
      </LiveStatus>
    );
    expect(screen.getByRole('log')).toBe(logRegion);
    expect(logRegion).toHaveTextContent('第二条日志');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('announces immediately when debounceMs is non-finite and clears pending timers on unmount', () => {
    vi.useFakeTimers();
    const clearTimeoutSpy = vi.spyOn(window, 'clearTimeout');

    const { rerender, unmount } = render(
      <LiveStatus debounceMs={Number.NaN} message="初始 1 条" />
    );
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent('');

    rerender(<LiveStatus debounceMs={Number.NaN} message="更新为 2 条" />);
    expect(status).toHaveTextContent('更新为 2 条');

    rerender(<LiveStatus debounceMs={300} message="待防抖 3 条" />);
    unmount();
    expect(clearTimeoutSpy).toHaveBeenCalled();
    clearTimeoutSpy.mockRestore();
  });
});

describe('StatusDot', () => {
  it('renders distinct non-color icons for active and inactive states and optional statusText', async () => {
    const { container, rerender } = render(
      <StatusDot on={true} label="Emby 1" statusText="在线" />
    );

    const onIcon = container.querySelector('[data-status-icon="on"]');
    expect(onIcon).toHaveAttribute('aria-hidden', 'true');
    expect(onIcon).toHaveClass('text-indicator-good');
    expect(container.querySelector('[data-status-icon="off"]')).toBeNull();
    expect(screen.getByText('Emby 1')).toBeInTheDocument();
    expect(screen.getByText('· 在线')).toBeInTheDocument();

    rerender(<StatusDot on={true} pulse label="Emby 1" />);
    const pulseRing = container.querySelector('.status-pulse-ring');
    expect(pulseRing).toHaveClass('bg-indicator-good/40');
    expect(pulseRing).toHaveAttribute('aria-hidden', 'true');

    rerender(<StatusDot on={false} label="Emby 0" statusText="未连接" />);
    const offIcon = container.querySelector('[data-status-icon="off"]');
    expect(offIcon).toHaveAttribute('aria-hidden', 'true');
    expect(offIcon).toHaveClass('text-indicator-neutral');
    expect(container.querySelector('[data-status-icon="on"]')).toBeNull();
    expect(screen.getByText('Emby 0')).toBeInTheDocument();
    expect(screen.getByText('· 未连接')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports sr-only statusText via statusTextHidden', () => {
    render(<StatusDot on={false} statusText="已停用" statusTextHidden />);
    const hiddenText = screen.getByText('已停用');
    expect(hiddenText).toHaveClass('sr-only');
  });

  it('exposes polite role=status when live is enabled and omits live attributes by default', () => {
    const { rerender } = render(<StatusDot on={false} label="连接中" />);
    expect(screen.queryByRole('status')).not.toBeInTheDocument();

    rerender(<StatusDot on={false} label="连接中" live />);
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveAttribute('aria-atomic', 'true');
    expect(status).toHaveTextContent('连接中');

    rerender(<StatusDot on={true} label="SSE 实时流在线" live />);
    expect(screen.getByRole('status')).toHaveTextContent('SSE 实时流在线');
  });
});

describe('Skeleton presets', () => {
  it('renders SkeletonTableRows with role=status, aria-busy, sr-only label, and shimmer cells', async () => {
    const { container } = render(
      <table>
        <thead>
          <tr>
            <th>Col 1</th>
            <th>Col 2</th>
            <th>Col 3</th>
          </tr>
        </thead>
        <tbody>
          <SkeletonTableRows cols={3} rows={4} label="加载表格..." />
        </tbody>
      </table>
    );

    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-busy', 'true');
    expect(status).toHaveTextContent('加载表格...');
    expect(status).toHaveAttribute('colspan', '3');
    expect(container.querySelectorAll('.skeleton-shimmer')).toHaveLength(12);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders SkeletonListRows in row and card variants with optional avatar', async () => {
    const { container, rerender } = render(
      <SkeletonListRows rows={3} withAvatar label="加载列表..." />
    );

    expect(screen.getByRole('status')).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByText('加载列表...')).toHaveClass('sr-only');
    expect(container.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThanOrEqual(9);

    rerender(<SkeletonListRows rows={2} variant="card" withAvatar label="加载卡片..." />);
    expect(screen.getByText('加载卡片...')).toHaveClass('sr-only');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders SkeletonKpiCard and SkeletonTextBlock with accessible status attributes', async () => {
    const { container } = render(
      <div>
        <SkeletonKpiCard showIcon label="加载指标..." />
        <SkeletonTextBlock lines={6} label="加载文档..." />
      </div>
    );

    const statuses = screen.getAllByRole('status');
    expect(statuses).toHaveLength(2);
    statuses.forEach((el) => expect(el).toHaveAttribute('aria-busy', 'true'));
    expect(screen.getByText('加载指标...')).toHaveClass('sr-only');
    expect(screen.getByText('加载文档...')).toHaveClass('sr-only');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
