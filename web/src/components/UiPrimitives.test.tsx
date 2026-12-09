import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import {
  Panel,
  SearchField,
  SecretInput,
  Switch,
  TabPanel,
  Toolbar,
  UnderlineTabs,
} from './UiPrimitives';

function ControlledTabsHarness() {
  const [active, setActive] = useState<'one' | 'two' | 'three'>('one');
  return (
    <div>
      <UnderlineTabs
        ariaLabel="示例切换"
        idPrefix="demo"
        active={active}
        onChange={setActive}
        tabs={[
          { key: 'one', label: '第一项', count: 3, panelId: 'demo-panel-one' },
          { key: 'two', label: '第二项', count: 0, panelId: 'demo-panel-two' },
          { key: 'three', label: '第三项', panelId: 'demo-panel-three' },
        ]}
      />
      <TabPanel id="demo-panel-one" labelledBy="demo-tab-one" hidden={active !== 'one'}>
        <p>面板一内容</p>
      </TabPanel>
      <TabPanel id="demo-panel-two" labelledBy="demo-tab-two" hidden={active !== 'two'}>
        <p>面板二内容</p>
      </TabPanel>
      <TabPanel id="demo-panel-three" labelledBy="demo-tab-three" hidden={active !== 'three'}>
        <p>面板三内容</p>
      </TabPanel>
    </div>
  );
}

describe('UiPrimitives ARIA semantics', () => {
  it('renders Panel as a section labelled by an h2 by default and supports configurable headingLevel', async () => {
    const { container } = render(
      <main>
        <h1>页面主标题</h1>
        <Panel title="默认二级标题">
          <p>默认内容</p>
        </Panel>
        <Panel title="三级子标题" headingLevel="h3">
          <p>三级内容</p>
        </Panel>
        <Panel title="四级子标题" headingLevel="h4">
          <p>四级内容</p>
        </Panel>
        <Panel>
          <p>无标题容器</p>
        </Panel>
      </main>
    );

    const h2 = screen.getByRole('heading', { level: 2, name: '默认二级标题' });
    const defaultSection = screen.getByRole('region', { name: '默认二级标题' });
    expect(defaultSection.tagName).toBe('SECTION');
    expect(defaultSection).toHaveAttribute('aria-labelledby', h2.id);

    const h3 = screen.getByRole('heading', { level: 3, name: '三级子标题' });
    const h3Section = screen.getByRole('region', { name: '三级子标题' });
    expect(h3Section).toHaveAttribute('aria-labelledby', h3.id);

    const h4 = screen.getByRole('heading', { level: 4, name: '四级子标题' });
    const h4Section = screen.getByRole('region', { name: '四级子标题' });
    expect(h4Section).toHaveAttribute('aria-labelledby', h4.id);

    // Untitled Panel renders a plain div rather than a region landmark
    expect(screen.getAllByRole('region')).toHaveLength(3);
    expect(screen.getByText('无标题容器').closest('section')).toBeNull();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('upgrades UnderlineTabs with tablist/tab semantics, roving tabIndex, TabPanel wiring, and keyboard navigation', async () => {
    const user = userEvent.setup();
    const { container } = render(<ControlledTabsHarness />);

    const tablist = screen.getByRole('tablist', { name: '示例切换' });
    expect(tablist).toBeInTheDocument();

    const tab1 = screen.getByRole('tab', { name: /第一项/ });
    const tab2 = screen.getByRole('tab', { name: /第二项/ });
    const tab3 = screen.getByRole('tab', { name: /第三项/ });

    // Initial selection and roving tabIndex
    expect(tab1).toHaveAttribute('aria-selected', 'true');
    expect(tab1).toHaveAttribute('tabindex', '0');
    expect(tab1).toHaveAttribute('aria-controls', 'demo-panel-one');
    expect(tab2).toHaveAttribute('aria-selected', 'false');
    expect(tab2).toHaveAttribute('tabindex', '-1');
    expect(tab2).not.toHaveAttribute('aria-controls');
    expect(tab3).toHaveAttribute('aria-selected', 'false');
    expect(tab3).toHaveAttribute('tabindex', '-1');
    expect(tab3).not.toHaveAttribute('aria-controls');

    const panel1 = screen.getByRole('tabpanel', { name: /第一项/ });
    expect(panel1).toHaveTextContent('面板一内容');

    // ArrowRight moves focus and selection to tab 2
    tab1.focus();
    await user.keyboard('{ArrowRight}');
    expect(tab2).toHaveFocus();
    expect(tab2).toHaveAttribute('aria-selected', 'true');
    expect(tab2).toHaveAttribute('tabindex', '0');
    expect(tab2).toHaveAttribute('aria-controls', 'demo-panel-two');
    expect(tab1).toHaveAttribute('tabindex', '-1');
    expect(tab1).not.toHaveAttribute('aria-controls');
    expect(screen.getByRole('tabpanel', { name: /第二项/ })).toHaveTextContent('面板二内容');

    // End jumps to last tab
    await user.keyboard('{End}');
    expect(tab3).toHaveFocus();
    expect(tab3).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tabpanel', { name: /第三项/ })).toHaveTextContent('面板三内容');

    // ArrowRight wraps around to first tab
    await user.keyboard('{ArrowRight}');
    expect(tab1).toHaveFocus();
    expect(tab1).toHaveAttribute('aria-selected', 'true');

    // ArrowLeft wraps around to last tab
    await user.keyboard('{ArrowLeft}');
    expect(tab3).toHaveFocus();
    expect(tab3).toHaveAttribute('aria-selected', 'true');

    // Home jumps back to first tab
    await user.keyboard('{Home}');
    expect(tab1).toHaveFocus();
    expect(tab1).toHaveAttribute('aria-selected', 'true');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders Toolbar title and count props cleanly when supplied and omits them when absent', async () => {
    const { container, rerender } = render(
      <main>
        <h1>系统页面</h1>
        <Toolbar
          title="运行日志"
          count={128}
          left={<button type="button">筛选</button>}
          right={<button type="button">导出</button>}
        />
      </main>
    );

    expect(screen.getByRole('heading', { level: 2, name: '运行日志' })).toBeInTheDocument();
    expect(screen.getByText('128 条')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '筛选' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '导出' })).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(
      <main>
        <h1>系统页面</h1>
        <Toolbar left={<span>仅左侧内容</span>} />
      </main>
    );

    expect(screen.queryByRole('heading', { level: 2 })).not.toBeInTheDocument();
    expect(screen.queryByText(/条$/)).not.toBeInTheDocument();
    expect(screen.getByText('仅左侧内容')).toBeInTheDocument();
  });
});

describe('UiPrimitives desktop target-size and focus-visible classes', () => {
  it('enforces 24px desktop minimums, 44px mobile minimums, focus-visible rings, and lg:pr-24 on SecretInput', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();

    const { rerender } = render(
      <SecretInput value="" onChange={onChange} ariaLabel="API 密钥" />
    );

    const emptyInput = screen.getByLabelText('API 密钥');
    expect(emptyInput).toHaveClass('lg:pr-10');
    expect(emptyInput).not.toHaveClass('lg:pr-24');

    rerender(<SecretInput value="secret-token-123" onChange={onChange} ariaLabel="API 密钥" />);

    const filledInput = screen.getByLabelText('API 密钥');
    expect(filledInput).toHaveClass('pr-36', 'lg:pr-24');
    expect(filledInput).not.toHaveClass('lg:pr-20');

    const toggleBtn = screen.getByRole('button', { name: '显示' });
    const copyBtn = screen.getByRole('button', { name: '复制' });
    const clearBtn = screen.getByRole('button', { name: '清空' });

    for (const btn of [toggleBtn, copyBtn, clearBtn]) {
      expect(btn).toHaveClass(
        'min-h-[44px]',
        'min-w-[44px]',
        'lg:min-h-6',
        'lg:min-w-6',
        'focus-visible:outline-none',
        'focus-visible:ring-2',
        'focus-visible:ring-blue-500/50'
      );
      expect(btn).not.toHaveClass('lg:min-h-0');
      expect(btn).not.toHaveClass('lg:min-w-0');
    }

    expect(toggleBtn).toHaveAttribute('aria-pressed', 'false');
    await user.click(toggleBtn);
    expect(screen.getByRole('button', { name: '隐藏' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('enforces 36x24px desktop hit box and 44px mobile target on Switch while preserving compact visual track', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Switch checked={false} onChange={onChange} label="启用通知" />);

    const switchBtn = screen.getByRole('switch', { name: '启用通知' });
    expect(switchBtn).toHaveAttribute('aria-checked', 'false');
    expect(switchBtn).toHaveClass(
      'min-h-[44px]',
      'min-w-[44px]',
      'lg:min-h-6',
      'lg:min-w-9',
      'focus-visible:outline-none',
      'focus-visible:ring-2',
      'focus-visible:ring-blue-500/50'
    );
    expect(switchBtn).not.toHaveClass('lg:min-h-0');
    expect(switchBtn).not.toHaveClass('lg:min-w-0');

    const track = switchBtn.querySelector('span');
    expect(track).toHaveClass('h-5', 'w-9');

    await user.click(switchBtn);
    expect(onChange).toHaveBeenCalledWith(true);
  });

  it('enforces 24px desktop minimums, 44px mobile minimums, focus-visible ring, and lg:pr-8 on SearchField', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<SearchField value="Inception" onChange={onChange} label="搜索文件" />);

    const input = screen.getByRole('textbox', { name: '搜索文件' });
    expect(input).toHaveClass('pr-11', 'lg:pr-8');
    expect(input).not.toHaveClass('lg:pr-7');

    const clearBtn = screen.getByRole('button', { name: '清空搜索' });
    expect(clearBtn).toHaveClass(
      'min-h-[44px]',
      'min-w-[44px]',
      'lg:min-h-6',
      'lg:min-w-6',
      'focus-visible:outline-none',
      'focus-visible:ring-2',
      'focus-visible:ring-blue-500/50'
    );
    expect(clearBtn).not.toHaveClass('lg:min-h-0');
    expect(clearBtn).not.toHaveClass('lg:min-w-0');

    await user.click(clearBtn);
    expect(onChange).toHaveBeenCalledWith('');
  });
});
