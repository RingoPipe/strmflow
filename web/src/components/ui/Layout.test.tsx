import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { Panel, Toolbar } from './Layout';

describe('Layout (Toolbar & Panel)', () => {
  it('renders Toolbar with title, zero/positive count, left and right slots, and passes axe audit', async () => {
    const { container, rerender } = render(
      <Toolbar
        title="同步任务"
        count={0}
        left={<button type="button">筛选</button>}
        right={<button type="button">新建</button>}
      />
    );

    expect(screen.getByRole('heading', { level: 2, name: '同步任务' })).toBeInTheDocument();
    expect(screen.getByText('0 条')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '筛选' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '新建' })).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(<Toolbar count={12} />);
    expect(screen.queryByRole('heading')).not.toBeInTheDocument();
    expect(screen.getByText('12 条')).toBeInTheDocument();

    rerender(<Toolbar />);
    expect(screen.queryByText(/条$/)).not.toBeInTheDocument();
  });

  it('renders titled Panel as a labelled section with configurable heading levels and count formats', async () => {
    const { container, rerender } = render(
      <Panel
        title="存储节点"
        count={0}
        right={<button type="button">刷新</button>}
        className="mt-4"
      >
        <div>节点列表</div>
      </Panel>
    );

    const section = screen.getByRole('region', { name: '存储节点' });
    expect(section.tagName).toBe('SECTION');
    expect(section).toHaveClass('mt-4');
    expect(screen.getByRole('heading', { level: 2, name: '存储节点' })).toBeInTheDocument();
    expect(screen.getByText('0 项')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '刷新' })).toBeInTheDocument();
    expect(screen.getByText('节点列表')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(
      <Panel title="子分组" headingLevel="h3" count="3 / 8" noPad>
        <div>紧凑内容</div>
      </Panel>
    );
    expect(screen.getByRole('heading', { level: 3, name: '子分组' })).toBeInTheDocument();
    expect(screen.getByText('3 / 8')).toBeInTheDocument();
    expect(screen.getByText('紧凑内容').parentElement).toHaveClass(
      'overflow-hidden',
      'rounded-b-[11px]'
    );

    rerender(
      <Panel title="细项" headingLevel="h4">
        <div>细项内容</div>
      </Panel>
    );
    expect(screen.getByRole('heading', { level: 4, name: '细项' })).toBeInTheDocument();
  });

  it('renders decorative Panel as a div landmark-free container with optional header and noPad', async () => {
    const { container, rerender } = render(
      <Panel decorative noPad>
        <div>纯内容卡片</div>
      </Panel>
    );

    expect(screen.queryByRole('region')).not.toBeInTheDocument();
    expect(container.firstElementChild?.tagName).toBe('DIV');
    expect(screen.getByText('纯内容卡片').parentElement).toHaveClass(
      'overflow-hidden',
      'rounded-[11px]'
    );

    rerender(
      <Panel decorative count={5} right={<button type="button">导出</button>}>
        <div>带头部无标题卡片</div>
      </Panel>
    );
    expect(screen.queryByRole('region')).not.toBeInTheDocument();
    expect(screen.getByText('5 项')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '导出' })).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports collapsible Panel state transitions with inert body and header border toggling', async () => {
    const { container, rerender } = render(
      <Panel title="高级参数" collapsed>
        <input aria-label="高级参数输入" />
      </Panel>
    );

    const section = screen.getByRole('region', { name: '高级参数' });
    const header = section.firstElementChild as HTMLElement;
    const collapsible = section.querySelector('[data-state]') as HTMLDivElement;

    expect(header.className).not.toContain('border-b');
    expect(collapsible).toHaveAttribute('data-state', 'closed');
    expect(collapsible).toHaveAttribute('aria-hidden', 'true');
    expect(collapsible.inert).toBe(true);
    expect(screen.queryByRole('textbox', { name: '高级参数输入' })).not.toBeInTheDocument();

    rerender(
      <Panel title="高级参数" collapsed={false}>
        <input aria-label="高级参数输入" />
      </Panel>
    );

    expect(header.className).toContain('border-b');
    expect(collapsible).toHaveAttribute('data-state', 'open');
    expect(collapsible).not.toHaveAttribute('aria-hidden');
    expect(collapsible.inert).toBe(false);
    expect(screen.getByRole('textbox', { name: '高级参数输入' })).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
