import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MODAL_EXIT_DURATION_MS } from '../../hooks/useAnimatedPresence';
import { ActivityPulseStrip } from './ActivityPulseStrip';
import { CapsuleBar } from './CapsuleBar';
import { DeliveryDotMatrix } from './DeliveryDotMatrix';
import { MicroSparkline } from './MicroSparkline';
import {
  FloatingActionDock,
  FormattedPath,
  MetaTag,
  MetricStrip,
  MetricStripCell,
  RowActionMenu,
  StatusDotLabel,
} from './PrecisionPrimitives';
import { RingGauge } from './RingGauge';
import { SegmentedControl } from './SegmentedControl';

describe('PrecisionPrimitives', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('renders MetaTag, StatusDotLabel, MetricStrip, CapsuleBar, RingGauge, MicroSparkline, DeliveryDotMatrix, ActivityPulseStrip, and FormattedPath with zero axe violations', async () => {
    const user = userEvent.setup();
    const onCellClick = vi.fn();

    const { container } = render(
      <div>
        <MetaTag title="协议标签">OAuth</MetaTag>
        <StatusDotLabel tone="good" label="运行中" pulse />
        <StatusDotLabel tone="warn" label="冷却" />
        <StatusDotLabel tone="bad" label="异常" />
        <StatusDotLabel tone="neutral" label="空闲" />

        <MetricStrip columns={2}>
          <MetricStripCell
            label="可点击指标"
            value="96%"
            sub="稳定"
            topRight={<span>实时</span>}
            right={<RingGauge percent={96} tone="good" title="健康率 96%" />}
            onClick={onCellClick}
          />
          <MetricStripCell
            label="静态指标"
            value="50"
            right={
              <CapsuleBar
                title="健康分布"
                segments={[
                  { key: 'g', percent: 70, tone: 'good' },
                  { key: 'w', percent: 20, tone: 'warn' },
                  { key: 'b', percent: 10, tone: 'bad' },
                  { key: 'z', percent: 0, tone: 'neutral' },
                ]}
              />
            }
          />
        </MetricStrip>

        <RingGauge percent={50} tone="warn" />
        <RingGauge percent={10} tone="bad" />
        <RingGauge percent={Number.NaN} tone="neutral" />

        <MicroSparkline values={[1, 4, 2, 8, 5]} active label="活跃趋势" />
        <MicroSparkline values={[1]} active={false} label="空闲趋势" />
        <MicroSparkline values={[]} active />

        <DeliveryDotMatrix states={['ok', 'fail', 'idle']} label="投递状态" />
        <ActivityPulseStrip
          buckets={[{ count: 0 }, { count: 3 }, { count: 5, hasError: true }]}
          label="活动节拍"
        />

        <FormattedPath path="/Media/Anime/Frieren" />
        <FormattedPath path="/" />
        <FormattedPath path="" />
      </div>
    );

    await user.click(screen.getByRole('button', { name: /可点击指标/ }));
    expect(onCellClick).toHaveBeenCalledTimes(1);
    expect(screen.getByText('Frieren')).toBeInTheDocument();
    expect(screen.getByTestId('delivery-dot-matrix')).toBeInTheDocument();
    expect(screen.getByTestId('activity-pulse-strip')).toBeInTheDocument();

    const capsule = screen.getByRole('img', { name: '健康分布' });
    const segmentClasses = Array.from(capsule.children).map((el) => el.className);
    expect(segmentClasses).toEqual([
      expect.stringContaining('bg-indicator-good'),
      expect.stringContaining('bg-indicator-warn'),
      expect.stringContaining('bg-indicator-bad'),
    ]);

    const statusDots = Array.from(container.querySelectorAll('span.h-1\\.5.w-1\\.5.rounded-full'));
    expect(statusDots.map((el) => el.className)).toEqual([
      expect.stringContaining('bg-indicator-good'),
      expect.stringContaining('bg-indicator-warn'),
      expect.stringContaining('bg-indicator-bad'),
      expect.stringContaining('bg-indicator-neutral'),
    ]);

    const matrix = screen.getByTestId('delivery-dot-matrix');
    expect(matrix).toHaveAttribute('role', 'img');
    expect(matrix).toHaveAttribute('aria-label', '投递状态：正常 1，异常 1，空闲 1');
    const matrixItems = Array.from(matrix.children);
    expect(matrixItems[0]).toHaveAttribute('data-state', 'ok');
    expect(matrixItems[0].className).toContain('rounded-full');
    expect(matrixItems[0].className).toContain('bg-indicator-good');
    expect(matrixItems[1]).toHaveAttribute('data-state', 'fail');
    expect(matrixItems[1].className).toContain('rotate-45');
    expect(matrixItems[1].className).toContain('bg-indicator-bad');
    expect(matrixItems[2]).toHaveAttribute('data-state', 'idle');
    expect(matrixItems[2].className).toContain('border-indicator-neutral');

    const pulseStrip = screen.getByTestId('activity-pulse-strip');
    expect(pulseStrip).toHaveAttribute('role', 'img');
    expect(pulseStrip).toHaveAttribute('aria-label', '活动节拍：共 3 个时段，活跃 2，异常 1');
    const emptyBucket = pulseStrip.querySelector('[data-bucket-state="empty"]') as HTMLElement;
    const errorBucket = pulseStrip.querySelector('[data-bucket-state="error"]') as HTMLElement;
    expect(emptyBucket.querySelector('.bg-indicator-neutral')).not.toBeNull();
    expect(errorBucket.querySelector('.bg-indicator-bad')).not.toBeNull();
    expect(errorBucket.querySelector('[data-error-cue="true"]')).not.toBeNull();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('generates default accessible summary labels for DeliveryDotMatrix and ActivityPulseStrip when label is omitted', () => {
    render(
      <div>
        <DeliveryDotMatrix states={['ok', 'ok', 'fail', 'idle']} />
        <ActivityPulseStrip buckets={[{ count: 0 }, { count: 2 }, { count: 4, hasError: true }]} />
      </div>
    );

    const matrix = screen.getByRole('img', { name: '投递状态：正常 2，异常 1，空闲 1' });
    expect(matrix).toBeInTheDocument();

    const strip = screen.getByRole('img', { name: '同步活动节拍：共 3 个时段，活跃 2，异常 1' });
    expect(strip).toBeInTheDocument();
  });

  it('applies column-aware responsive divider classes for columns={2}, columns={3}, and columns={4}', () => {
    const { container } = render(
      <div>
        <MetricStrip columns={2}>
          <MetricStripCell label="C2-1" value="1" />
          <MetricStripCell label="C2-2" value="2" />
        </MetricStrip>
        <MetricStrip columns={3}>
          <MetricStripCell label="C3-1" value="1" />
          <MetricStripCell label="C3-2" value="2" />
          <MetricStripCell label="C3-3" value="3" />
        </MetricStrip>
        <MetricStrip columns={4}>
          <MetricStripCell label="C4-1" value="1" />
          <MetricStripCell label="C4-2" value="2" />
          <MetricStripCell label="C4-3" value="3" />
          <MetricStripCell label="C4-4" value="4" />
        </MetricStrip>
      </div>
    );

    const strip2 = container.querySelector('[data-columns="2"]') as HTMLElement;
    const strip3 = container.querySelector('[data-columns="3"]') as HTMLElement;
    const strip4 = container.querySelector('[data-columns="4"]') as HTMLElement;

    expect(strip2.className).toContain('grid-cols-1 sm:grid-cols-2');
    expect(strip3.className).toContain('grid-cols-1 sm:grid-cols-3');
    expect(strip4.className).toContain('grid-cols-2 lg:grid-cols-4');

    const strip2Cell = strip2.firstElementChild as HTMLElement;
    expect(strip2Cell.className).toContain('max-sm:[&:not(:first-child)]:border-t');
    expect(strip2Cell.className).toContain('sm:[&:nth-child(even)]:before:content-[""]');
    expect(strip2Cell.className).not.toContain('max-lg:[&:nth-child(even)]');

    const strip3Cell = strip3.firstElementChild as HTMLElement;
    expect(strip3Cell.className).toContain('max-sm:[&:not(:first-child)]:border-t');
    expect(strip3Cell.className).toContain('sm:[&:not(:nth-child(3n+1))]:before:content-[""]');
    expect(strip3Cell.className).not.toContain('max-lg:[&:nth-child(n+3)]');
    expect(strip3Cell.className).not.toContain('max-lg:[&:nth-child(even)]');

    const strip4Cell = strip4.firstElementChild as HTMLElement;
    expect(strip4Cell.className).toContain('max-lg:[&:nth-child(n+3)]:border-t');
    expect(strip4Cell.className).toContain('max-lg:[&:nth-child(even)]:before:content-[""]');
    expect(strip4Cell.className).toContain('lg:[&:not(:nth-child(4n+1))]:before:content-[""]');
  });

  it('handles SegmentedControl, FloatingActionDock, and RowActionMenu interactions', async () => {
    const user = userEvent.setup();
    const onSegmentChange = vi.fn();
    const onRun = vi.fn();
    const onDelete = vi.fn();

    const { rerender } = render(
      <div>
        <SegmentedControl
          ariaLabel="筛选视图"
          size="xs"
          value="all"
          onChange={onSegmentChange}
          options={[
            { value: 'all', label: '全部', badge: 10 },
            { value: 'active', label: '活跃', badge: 4 },
          ]}
        />
        <FloatingActionDock visible={false} label="批量操作">
          <span>隐藏内容</span>
        </FloatingActionDock>
        <RowActionMenu ariaLabel="空菜单" items={[]} />
        <RowActionMenu
          ariaLabel="行操作"
          items={[
            {
              key: 'run',
              label: '立即执行',
              icon: <span aria-hidden="true">R</span>,
              onSelect: onRun,
            },
            {
              key: 'del',
              label: '删除',
              danger: true,
              separatorBefore: true,
              onSelect: onDelete,
            },
          ]}
        />
      </div>
    );

    expect(screen.queryByText('隐藏内容')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '空菜单' })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /活跃/ }));
    expect(onSegmentChange).toHaveBeenCalledWith('active');

    await user.click(screen.getByRole('button', { name: '行操作' }));
    const runItem = await screen.findByRole('menuitem', { name: '立即执行' });
    const deleteItem = screen.getByRole('menuitem', { name: '删除' });

    expect(runItem).toHaveClass('focus-visible:outline-offset-[-2px]');
    expect(runItem).not.toHaveClass('outline-none');
    expect(runItem).not.toHaveClass('focus:outline-none');
    expect(runItem).not.toHaveClass('focus-visible:outline-focus-ring-danger');

    expect(deleteItem).toHaveClass(
      'focus-visible:outline-offset-[-2px]',
      'focus-visible:outline-focus-ring-danger'
    );
    expect(deleteItem).not.toHaveClass('outline-none');
    expect(deleteItem).not.toHaveClass('focus:outline-none');

    await user.click(runItem);
    expect(onRun).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '行操作' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除' }));
    expect(onDelete).toHaveBeenCalledTimes(1);

    rerender(
      <FloatingActionDock visible label="批量操作">
        <span>已选 2 项</span>
      </FloatingActionDock>
    );
    const dock = screen.getByRole('region', { name: '批量操作' });
    expect(dock).toHaveTextContent('已选 2 项');
    expect(dock).toHaveAttribute('data-state', 'open');
    expect(dock.className).toContain('data-[state=open]:animate-bar-in');
    expect(dock.className).toContain('data-[state=closed]:animate-bar-out');
    expect(dock.className).toContain('pointer-events-auto');
    expect(dock.className).not.toContain('-translate-x-1/2');
    expect(dock.className).not.toContain('left-1/2');
    expect(dock.parentElement?.className).toContain('fixed');
    expect(dock.parentElement?.className).toContain('flex');
    expect(dock.parentElement?.className).toContain('justify-center');
    expect(dock.parentElement?.className).toContain('pointer-events-none');
    expect(dock.parentElement?.parentElement).toBe(document.body);
  });

  it('animates FloatingActionDock exit with cached content, blocks clicks while closing, and unmounts on animationEnd or fallback timer', () => {
    vi.useFakeTimers();
    const onAction = vi.fn();

    const { rerender } = render(
      <FloatingActionDock visible label="批量操作">
        <span>已选 3 项</span>
        <button type="button" onClick={onAction}>
          删除所选
        </button>
      </FloatingActionDock>
    );

    const openDock = screen.getByRole('region', { name: '批量操作' });
    expect(openDock).toHaveAttribute('data-state', 'open');

    rerender(
      <FloatingActionDock visible={false} label="批量操作">
        <span>已选 0 项</span>
        <button type="button" onClick={onAction}>
          删除所选
        </button>
      </FloatingActionDock>
    );

    const closingDock = document.body.querySelector('[data-state="closed"]') as HTMLElement | null;
    expect(closingDock).not.toBeNull();
    expect(closingDock).toHaveTextContent('已选 3 项');
    expect(closingDock?.className).toContain('pointer-events-none');
    expect(closingDock?.parentElement).toHaveAttribute('aria-hidden', 'true');

    fireEvent.click(screen.getByRole('button', { name: '删除所选', hidden: true }));
    expect(onAction).not.toHaveBeenCalled();

    fireEvent.animationEnd(closingDock!);
    expect(document.body.querySelector('[role="region"][aria-label="批量操作"]')).toBeNull();

    rerender(
      <FloatingActionDock visible label="批量操作">
        <span>已选 1 项</span>
      </FloatingActionDock>
    );
    rerender(
      <FloatingActionDock visible={false} label="批量操作">
        <span>已选 0 项</span>
      </FloatingActionDock>
    );
    expect(document.body.querySelector('[data-state="closed"]')).toHaveTextContent('已选 1 项');

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS);
    });
    expect(document.body.querySelector('[role="region"][aria-label="批量操作"]')).toBeNull();
  });

  it('sets inert, blurs focused descendants, and has zero axe violations while FloatingActionDock is closing', async () => {
    const { rerender } = render(
      <FloatingActionDock visible label="批量操作">
        <span>已选 2 项</span>
        <button type="button">清空选择</button>
      </FloatingActionDock>
    );

    const clearButton = screen.getByRole('button', { name: '清空选择' });
    clearButton.focus();
    expect(document.activeElement).toBe(clearButton);

    const openWrapper = screen.getByRole('region', { name: '批量操作' })
      .parentElement as HTMLElement;
    expect(openWrapper.inert).toBe(false);
    expect(openWrapper).not.toHaveAttribute('inert');

    rerender(
      <FloatingActionDock visible={false} label="批量操作">
        <span>已选 0 项</span>
        <button type="button">清空选择</button>
      </FloatingActionDock>
    );

    const closingDock = document.body.querySelector('[data-state="closed"]') as HTMLElement | null;
    expect(closingDock).not.toBeNull();
    const closingWrapper = closingDock!.parentElement as HTMLElement;
    expect(closingWrapper).toHaveAttribute('aria-hidden', 'true');
    expect(closingWrapper.inert).toBe(true);
    expect(closingWrapper).toHaveAttribute('inert');
    expect(closingWrapper.contains(document.activeElement)).toBe(false);

    const results = await axe.run(closingWrapper, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(
      <FloatingActionDock visible label="批量操作">
        <span>已选 1 项</span>
        <button type="button">清空选择</button>
      </FloatingActionDock>
    );
    const reopenedWrapper = screen.getByRole('region', { name: '批量操作' })
      .parentElement as HTMLElement;
    expect(reopenedWrapper.inert).toBe(false);
    expect(reopenedWrapper).not.toHaveAttribute('inert');
  });

  it('unmounts FloatingActionDock immediately when prefers-reduced-motion: reduce matches', () => {
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockReturnValue({
      matches: true,
      media: '(prefers-reduced-motion: reduce)',
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    });

    try {
      const { rerender } = render(
        <FloatingActionDock visible label="批量操作">
          <span>已选 2 项</span>
        </FloatingActionDock>
      );
      expect(screen.getByRole('region', { name: '批量操作' })).toBeInTheDocument();

      rerender(
        <FloatingActionDock visible={false} label="批量操作">
          <span>已选 0 项</span>
        </FloatingActionDock>
      );
      expect(document.body.querySelector('[role="region"][aria-label="批量操作"]')).toBeNull();
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });

  it('publishes measured --scroll-pad-floating-dock via ResizeObserver, tracks max across docks, and resets to 0px when hidden', async () => {
    const origResizeObserver = globalThis.ResizeObserver;
    const observers = new Map<Element, ResizeObserverCallback>();

    class MockResizeObserver {
      private cb: ResizeObserverCallback;
      private targets = new Set<Element>();

      constructor(cb: ResizeObserverCallback) {
        this.cb = cb;
      }

      observe(target: Element) {
        this.targets.add(target);
        observers.set(target, this.cb);
      }

      unobserve(target: Element) {
        this.targets.delete(target);
        observers.delete(target);
      }

      disconnect() {
        for (const target of this.targets) {
          observers.delete(target);
        }
        this.targets.clear();
      }
    }

    globalThis.ResizeObserver = MockResizeObserver as unknown as typeof ResizeObserver;
    document.documentElement.style.removeProperty('--scroll-pad-floating-dock');

    try {
      const { rerender, unmount } = render(
        <>
          <FloatingActionDock visible label="文件批量操作">
            <button type="button">下载</button>
          </FloatingActionDock>
          <FloatingActionDock visible={false} label="账号批量操作">
            <button type="button">清理</button>
          </FloatingActionDock>
        </>
      );

      const fileDock = screen.getByRole('region', { name: '文件批量操作' });
      const fileCb = observers.get(fileDock);
      expect(fileCb).toBeDefined();

      act(() => {
        fileCb!(
          [
            {
              target: fileDock,
              borderBoxSize: [{ blockSize: 64, inlineSize: 320 }],
              contentRect: { height: 64 } as DOMRectReadOnly,
            } as unknown as ResizeObserverEntry,
          ],
          {} as ResizeObserver
        );
      });
      expect(document.documentElement.style.getPropertyValue('--scroll-pad-floating-dock')).toBe(
        'calc(64px + 2rem + env(safe-area-inset-bottom, 0px))'
      );

      rerender(
        <>
          <FloatingActionDock visible label="文件批量操作">
            <button type="button">下载</button>
          </FloatingActionDock>
          <FloatingActionDock visible label="账号批量操作">
            <button type="button">清理</button>
          </FloatingActionDock>
        </>
      );

      const accountDock = screen.getByRole('region', { name: '账号批量操作' });
      const accountCb = observers.get(accountDock);
      expect(accountCb).toBeDefined();

      act(() => {
        accountCb!(
          [
            {
              target: accountDock,
              borderBoxSize: [{ blockSize: 136, inlineSize: 351 }],
              contentRect: { height: 136 } as DOMRectReadOnly,
            } as unknown as ResizeObserverEntry,
          ],
          {} as ResizeObserver
        );
      });
      expect(document.documentElement.style.getPropertyValue('--scroll-pad-floating-dock')).toBe(
        'calc(136px + 2rem + env(safe-area-inset-bottom, 0px))'
      );

      const results = await axe.run(document.body, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);

      rerender(
        <>
          <FloatingActionDock visible label="文件批量操作">
            <button type="button">下载</button>
          </FloatingActionDock>
          <FloatingActionDock visible={false} label="账号批量操作">
            <button type="button">清理</button>
          </FloatingActionDock>
        </>
      );
      expect(document.documentElement.style.getPropertyValue('--scroll-pad-floating-dock')).toBe(
        'calc(64px + 2rem + env(safe-area-inset-bottom, 0px))'
      );

      unmount();
      expect(document.documentElement.style.getPropertyValue('--scroll-pad-floating-dock')).toBe(
        '0px'
      );
    } finally {
      globalThis.ResizeObserver = origResizeObserver;
      document.documentElement.style.removeProperty('--scroll-pad-floating-dock');
    }
  });

  it('uses viewport-aware static fallback for --scroll-pad-floating-dock when ResizeObserver is unavailable', () => {
    const origResizeObserver = globalThis.ResizeObserver;
    const origInnerWidth = window.innerWidth;
    vi.stubGlobal('ResizeObserver', undefined);
    document.documentElement.style.removeProperty('--scroll-pad-floating-dock');

    try {
      Object.defineProperty(window, 'innerWidth', { configurable: true, value: 375 });
      const { rerender } = render(
        <FloatingActionDock visible label="移动端批量操作">
          <button type="button">删除</button>
        </FloatingActionDock>
      );
      expect(document.documentElement.style.getPropertyValue('--scroll-pad-floating-dock')).toBe(
        'calc(10.5rem + env(safe-area-inset-bottom, 0px))'
      );

      Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1280 });
      act(() => {
        window.dispatchEvent(new Event('resize'));
      });
      expect(document.documentElement.style.getPropertyValue('--scroll-pad-floating-dock')).toBe(
        'calc(7rem + env(safe-area-inset-bottom, 0px))'
      );

      rerender(
        <FloatingActionDock visible={false} label="移动端批量操作">
          <button type="button">删除</button>
        </FloatingActionDock>
      );
      expect(document.documentElement.style.getPropertyValue('--scroll-pad-floating-dock')).toBe(
        '0px'
      );
    } finally {
      Object.defineProperty(window, 'innerWidth', { configurable: true, value: origInnerWidth });
      globalThis.ResizeObserver = origResizeObserver;
      document.documentElement.style.removeProperty('--scroll-pad-floating-dock');
    }
  });

  it('renders RowActionMenu direct menu children without wrapper divs and passes axe when open', async () => {
    const user = userEvent.setup();
    render(
      <RowActionMenu
        ariaLabel="任务行操作"
        items={[
          { key: 'edit', label: '编辑', icon: <span>E</span>, onSelect: vi.fn() },
          {
            key: 'remove',
            label: '移除',
            danger: true,
            separatorBefore: true,
            onSelect: vi.fn(),
          },
        ]}
      />
    );

    await user.click(screen.getByRole('button', { name: '任务行操作' }));
    const menu = await screen.findByRole('menu', { name: '任务行操作' });
    const directChildRoles = Array.from(menu.children).map((el) => el.getAttribute('role'));
    expect(directChildRoles).toEqual(['menuitem', 'separator', 'menuitem']);

    const iconWrapper = screen.getByText('E').parentElement;
    expect(iconWrapper).toHaveAttribute('aria-hidden', 'true');

    const results = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports ArrowRight, ArrowLeft, Home, and End keyboard navigation on SegmentedControl', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();

    render(
      <SegmentedControl
        ariaLabel="时间范围"
        value="day"
        onChange={onChange}
        options={[
          { value: 'day', label: '按天' },
          { value: 'week', label: '按周' },
          { value: 'month', label: '按月' },
        ]}
      />
    );

    const dayBtn = screen.getByRole('button', { name: '按天' });
    const weekBtn = screen.getByRole('button', { name: '按周' });
    const monthBtn = screen.getByRole('button', { name: '按月' });

    dayBtn.focus();
    await user.keyboard('{ArrowRight}');
    expect(weekBtn).toHaveFocus();
    expect(onChange).toHaveBeenLastCalledWith('week');

    await user.keyboard('{End}');
    expect(monthBtn).toHaveFocus();
    expect(onChange).toHaveBeenLastCalledWith('month');

    await user.keyboard('{ArrowRight}');
    expect(dayBtn).toHaveFocus();

    await user.keyboard('{ArrowLeft}');
    expect(monthBtn).toHaveFocus();

    await user.keyboard('{Home}');
    expect(dayBtn).toHaveFocus();
  });

  it('ignores modifier-key shortcuts on SegmentedControl, prevents focus clipping on clickable MetricStripCell, and skips leading RowActionMenu separators', async () => {
    const user = userEvent.setup();
    const onSegmentChange = vi.fn();

    render(
      <div>
        <SegmentedControl
          ariaLabel="筛选周期"
          value="day"
          onChange={onSegmentChange}
          options={[
            { value: 'day', label: '按天' },
            { value: 'week', label: '按周' },
          ]}
        />
        <MetricStrip columns={2}>
          <MetricStripCell label="健康任务" value="12" onClick={vi.fn()} />
        </MetricStrip>
        <RowActionMenu
          ariaLabel="首项分隔测试"
          items={[
            { key: 'first', label: '首项', separatorBefore: true, onSelect: vi.fn() },
            { key: 'second', label: '次项', separatorBefore: true, onSelect: vi.fn() },
          ]}
        />
      </div>
    );

    const dayBtn = screen.getByRole('button', { name: '按天' });
    dayBtn.focus();
    fireEvent.keyDown(dayBtn, { key: 'ArrowRight', altKey: true });
    fireEvent.keyDown(dayBtn, { key: 'End', ctrlKey: true });
    fireEvent.keyDown(dayBtn, { key: 'ArrowLeft', metaKey: true });
    expect(dayBtn).toHaveFocus();
    expect(onSegmentChange).not.toHaveBeenCalled();

    const metricBtn = screen.getByRole('button', { name: /健康任务/ });
    expect(metricBtn).toHaveClass('focus-visible:outline-offset-[-2px]');

    await user.click(screen.getByRole('button', { name: '首项分隔测试' }));
    const menu = await screen.findByRole('menu', { name: '首项分隔测试' });
    const directChildRoles = Array.from(menu.children).map((el) => el.getAttribute('role'));
    expect(directChildRoles).toEqual(['menuitem', 'separator', 'menuitem']);
  });
});
