import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { TabPanel, UnderlineTabs } from './UnderlineTabs';

type DemoKey = 'general' | 'filters' | 'schedule';

function ControlledTabs({
  initial = 'general',
  onSelect,
}: {
  initial?: DemoKey;
  onSelect?: (key: DemoKey) => void;
}) {
  const [active, setActive] = useState<DemoKey>(initial);

  return (
    <div>
      <UnderlineTabs
        ariaLabel="任务配置分区"
        idPrefix="task-cfg"
        active={active}
        onChange={(next) => {
          setActive(next);
          onSelect?.(next);
        }}
        right={<button type="button">右侧操作</button>}
        tabs={[
          { key: 'general', label: '基础', count: 2, panelId: 'task-cfg-panel-general' },
          { key: 'filters', label: '过滤', count: 0, panelId: 'task-cfg-panel-filters' },
          { key: 'schedule', label: '调度', panelId: 'task-cfg-panel-schedule' },
        ]}
      />
      <TabPanel
        id="task-cfg-panel-general"
        labelledBy="task-cfg-tab-general"
        hidden={active !== 'general'}
      >
        <p>基础配置面板</p>
      </TabPanel>
      <TabPanel
        id="task-cfg-panel-filters"
        labelledBy="task-cfg-tab-filters"
        hidden={active !== 'filters'}
      >
        <p>过滤规则面板</p>
      </TabPanel>
      <TabPanel
        id="task-cfg-panel-schedule"
        labelledBy="task-cfg-tab-schedule"
        hidden={active !== 'schedule'}
      >
        <p>定时调度面板</p>
      </TabPanel>
    </div>
  );
}

describe('UnderlineTabs and TabPanel', () => {
  it('renders ARIA tablist, tabs, count badges, right slot, and active tabpanel with zero axe violations', async () => {
    const { container } = render(<ControlledTabs />);

    expect(screen.getByRole('tablist', { name: '任务配置分区' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '右侧操作' })).toBeInTheDocument();

    const generalTab = screen.getByRole('tab', { name: /基础/ });
    const filtersTab = screen.getByRole('tab', { name: /过滤/ });
    const scheduleTab = screen.getByRole('tab', { name: '调度' });

    expect(generalTab).toHaveAttribute('id', 'task-cfg-tab-general');
    expect(generalTab).toHaveAttribute('aria-selected', 'true');
    expect(generalTab).toHaveAttribute('tabindex', '0');
    expect(generalTab).toHaveAttribute('aria-controls', 'task-cfg-panel-general');
    expect(generalTab).toHaveTextContent('2');

    expect(filtersTab).toHaveAttribute('aria-selected', 'false');
    expect(filtersTab).toHaveAttribute('tabindex', '-1');
    expect(filtersTab).not.toHaveAttribute('aria-controls');
    expect(filtersTab).toHaveTextContent('0');

    expect(scheduleTab).toHaveAttribute('aria-selected', 'false');
    expect(scheduleTab).toHaveAttribute('tabindex', '-1');

    const panel = screen.getByRole('tabpanel', { name: /基础/ });
    expect(panel).toHaveAttribute('id', 'task-cfg-panel-general');
    expect(panel).toHaveAttribute('tabindex', '0');
    expect(panel).toHaveTextContent('基础配置面板');
    expect(screen.queryByText('过滤规则面板')).not.toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports keyboard navigation with ArrowRight, ArrowLeft, Home, End, and loop wrap-around', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(<ControlledTabs onSelect={onSelect} />);

    const generalTab = screen.getByRole('tab', { name: /基础/ });
    const filtersTab = screen.getByRole('tab', { name: /过滤/ });
    const scheduleTab = screen.getByRole('tab', { name: '调度' });

    // Tab into the active tab trigger
    await user.tab();
    expect(generalTab).toHaveFocus();

    // ArrowRight -> filters
    await user.keyboard('{ArrowRight}');
    expect(filtersTab).toHaveFocus();
    expect(filtersTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tabpanel', { name: /过滤/ })).toHaveTextContent('过滤规则面板');

    // End -> schedule
    await user.keyboard('{End}');
    expect(scheduleTab).toHaveFocus();
    expect(scheduleTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tabpanel', { name: '调度' })).toHaveTextContent('定时调度面板');

    // ArrowRight wraps around -> general
    await user.keyboard('{ArrowRight}');
    expect(generalTab).toHaveFocus();
    expect(generalTab).toHaveAttribute('aria-selected', 'true');

    // ArrowLeft wraps around -> schedule
    await user.keyboard('{ArrowLeft}');
    expect(scheduleTab).toHaveFocus();
    expect(scheduleTab).toHaveAttribute('aria-selected', 'true');

    // Home -> general
    await user.keyboard('{Home}');
    expect(generalTab).toHaveFocus();
    expect(generalTab).toHaveAttribute('aria-selected', 'true');

    expect(onSelect).toHaveBeenCalledWith('filters');
    expect(onSelect).toHaveBeenCalledWith('schedule');
    expect(onSelect).toHaveBeenCalledWith('general');
  });

  it('switches tabs on mouse click and renders null for hidden TabPanel', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(<ControlledTabs onSelect={onSelect} />);

    await user.click(screen.getByRole('tab', { name: '调度' }));
    expect(onSelect).toHaveBeenCalledWith('schedule');
    expect(screen.getByText('定时调度面板')).toBeInTheDocument();
    expect(screen.queryByText('基础配置面板')).not.toBeInTheDocument();
  });

  it('derives deterministic aria-controls panelId from idPrefix when panelId is omitted', () => {
    render(
      <div>
        <UnderlineTabs
          ariaLabel="默认面板测试"
          idPrefix="auto-tabs"
          active="first"
          onChange={vi.fn()}
          tabs={[
            { key: 'first', label: '第一项' },
            { key: 'second', label: '第二项' },
          ]}
        />
        <TabPanel id="auto-tabs-panel-first" labelledBy="auto-tabs-tab-first">
          内容一
        </TabPanel>
      </div>
    );

    const firstTab = screen.getByRole('tab', { name: '第一项' });
    expect(firstTab).toHaveAttribute('id', 'auto-tabs-tab-first');
    expect(firstTab).toHaveAttribute('aria-controls', 'auto-tabs-panel-first');
    expect(screen.getByRole('tabpanel', { name: '第一项' })).toHaveAttribute(
      'id',
      'auto-tabs-panel-first'
    );
  });

  it('applies animate-tab-enter and preserves custom className on visible TabPanel, and returns null when hidden', () => {
    const { container, rerender } = render(
      <TabPanel id="panel-a" labelledBy="tab-a" className="space-y-4">
        <span>面板内容</span>
      </TabPanel>
    );

    const panel = screen.getByRole('tabpanel');
    expect(panel).toHaveClass('animate-tab-enter', 'space-y-4');
    expect(panel).toHaveAttribute('tabindex', '0');
    expect(panel).toHaveAttribute('aria-labelledby', 'tab-a');

    rerender(
      <TabPanel id="panel-a" labelledBy="tab-a" hidden className="space-y-4">
        <span>面板内容</span>
      </TabPanel>
    );
    expect(container.firstChild).toBeNull();
  });

  it('remounts a fresh animated DOM node whenever id changes on a single TabPanel', () => {
    const { rerender } = render(
      <TabPanel id="single-panel-a" labelledBy="single-tab-a">
        <span>标签 A</span>
      </TabPanel>
    );

    const firstNode = screen.getByRole('tabpanel');
    expect(firstNode).toHaveAttribute('id', 'single-panel-a');
    expect(firstNode).toHaveClass('animate-tab-enter');

    rerender(
      <TabPanel id="single-panel-b" labelledBy="single-tab-b">
        <span>标签 B</span>
      </TabPanel>
    );

    const secondNode = screen.getByRole('tabpanel');
    expect(secondNode).toHaveAttribute('id', 'single-panel-b');
    expect(secondNode).toHaveClass('animate-tab-enter');
    expect(secondNode).not.toBe(firstNode);
  });

  it('renders AlertCircle icon with text-indicator-bad and exposes error text in accessible tab names when hasError is true', async () => {
    const { container } = render(
      <div>
        <UnderlineTabs
          ariaLabel="错误状态测试"
          idPrefix="err-tabs"
          active="dirs"
          onChange={vi.fn()}
          tabs={[
            { key: 'dirs', label: '目录映射', hasError: true },
            { key: 'strm', label: 'STRM 规则', hasError: true, errorLabel: '存在必填项错误' },
            { key: 'clean', label: '清理与保护', hasError: false },
          ]}
        />
        <TabPanel id="err-tabs-panel-dirs" labelledBy="err-tabs-tab-dirs">
          <p>目录映射内容</p>
        </TabPanel>
      </div>
    );

    const dirsTab = screen.getByRole('tab', { name: /目录映射.*存在错误/ });
    const strmTab = screen.getByRole('tab', { name: /STRM 规则.*存在必填项错误/ });
    const cleanTab = screen.getByRole('tab', { name: '清理与保护' });

    expect(dirsTab).toBeInTheDocument();
    expect(strmTab).toBeInTheDocument();
    expect(cleanTab).toBeInTheDocument();

    const dirsIcon = screen.getByTestId('underline-tab-error-icon-dirs');
    expect(dirsIcon.tagName.toLowerCase()).toBe('svg');
    expect(dirsIcon).toHaveAttribute('aria-hidden', 'true');
    expect(dirsIcon).toHaveClass('text-indicator-bad');

    const strmIcon = screen.getByTestId('underline-tab-error-icon-strm');
    expect(strmIcon).toHaveAttribute('aria-hidden', 'true');
    expect(strmIcon).toHaveClass('text-indicator-bad');

    expect(screen.queryByTestId('underline-tab-error-icon-clean')).not.toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('observes active tab and disconnects ResizeObserver cleanly when tabs populate dynamically', () => {
    const observe = vi.fn();
    const disconnect = vi.fn();
    const origResizeObserver = globalThis.ResizeObserver;

    class MockResizeObserver {
      observe = observe;
      unobserve = vi.fn();
      disconnect = disconnect;
    }

    vi.stubGlobal('ResizeObserver', MockResizeObserver);

    try {
      const { rerender, unmount } = render(
        <UnderlineTabs ariaLabel="动态标签" active="alpha" onChange={vi.fn()} tabs={[]} />
      );
      expect(observe).toHaveBeenCalledTimes(1);

      rerender(
        <UnderlineTabs
          ariaLabel="动态标签"
          active="alpha"
          onChange={vi.fn()}
          tabs={[
            { key: 'alpha', label: '第一项' },
            { key: 'beta', label: '第二项' },
          ]}
        />
      );
      const alphaTab = screen.getByRole('tab', { name: '第一项' });
      expect(observe).toHaveBeenCalledWith(alphaTab);

      unmount();
      expect(disconnect).toHaveBeenCalled();
    } finally {
      globalThis.ResizeObserver = origResizeObserver;
    }
  });

  it('keeps the first tab reachable via Tab when active does not match any tab key', () => {
    render(
      <UnderlineTabs
        ariaLabel="未知激活键测试"
        active={'missing' as DemoKey}
        onChange={vi.fn()}
        tabs={[
          { key: 'general', label: '基础' },
          { key: 'filters', label: '过滤' },
        ]}
      />
    );

    const generalTab = screen.getByRole('tab', { name: '基础' });
    const filtersTab = screen.getByRole('tab', { name: '过滤' });
    expect(generalTab).toHaveAttribute('tabindex', '0');
    expect(filtersTab).toHaveAttribute('tabindex', '-1');
  });
});
