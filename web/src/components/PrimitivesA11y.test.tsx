import { useState } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { clearAllToasts, notify } from '../stores/toastStore';
import { ToastViewport } from './shell/ToastViewport';
import { Checkbox, FieldInput, FormRow, SearchField, Switch } from './ui/FormControls';
import { CopyButton } from './ui/CopyButton';
import { FloatingActionDock } from './ui/PrecisionPrimitives';
import { Panel, Toolbar } from './ui/Layout';
import { SecretInput } from './ui/SecretInput';
import { LiveStatus } from './ui/Status';
import { TabPanel, UnderlineTabs } from './ui/UnderlineTabs';
import { Tooltip, TooltipProvider } from './ui/Tooltip';
import { compactTargetCls } from './ui/styles';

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

describe('UI primitives ARIA semantics', () => {
  it('renders Panel as a section labelled by an h2 by default and supports configurable headingLevel', async () => {
    const { container } = render(
      <main>
        <h1>页面主标题</h1>
        <Panel title="默认二级标题" count={12}>
          <p>默认内容</p>
        </Panel>
        <Panel title="三级子标题" headingLevel="h3">
          <p>三级内容</p>
        </Panel>
        <Panel title="四级子标题" headingLevel="h4">
          <p>四级内容</p>
        </Panel>
        <Panel decorative>
          <p>无标题容器</p>
        </Panel>
      </main>
    );

    const h2 = screen.getByRole('heading', { level: 2, name: '默认二级标题' });
    expect(screen.getByText('12 项')).toBeInTheDocument();
    const defaultSection = screen.getByRole('region', { name: '默认二级标题' });
    expect(defaultSection.tagName).toBe('SECTION');
    expect(defaultSection).toHaveAttribute('aria-labelledby', h2.id);

    const h3 = screen.getByRole('heading', { level: 3, name: '三级子标题' });
    const h3Section = screen.getByRole('region', { name: '三级子标题' });
    expect(h3Section).toHaveAttribute('aria-labelledby', h3.id);

    const h4 = screen.getByRole('heading', { level: 4, name: '四级子标题' });
    const h4Section = screen.getByRole('region', { name: '四级子标题' });
    expect(h4Section).toHaveAttribute('aria-labelledby', h4.id);

    expect(screen.getAllByRole('region')).toHaveLength(3);
    expect(screen.getByText('无标题容器').closest('section')).toBeNull();

    const invalidPanelCheck = () => (
      // @ts-expect-error Panel requires either title or decorative={true}
      <Panel>
        <p>missing title</p>
      </Panel>
    );
    expect(typeof invalidPanelCheck).toBe('function');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false }, 'heading-order': { enabled: true } },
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
    act(() => {
      tab1.focus();
    });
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

describe('UI primitives desktop target-size and focus-visible classes', () => {
  it('enforces 24px desktop minimums, 44px mobile minimums, focus-visible rings, and lg:pr-24 on SecretInput', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();

    const { rerender } = render(<SecretInput value="" onChange={onChange} ariaLabel="API 密钥" />);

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
      expect(btn).toHaveClass('min-h-[44px]', 'min-w-[44px]', 'lg:min-h-6', 'lg:min-w-6');
      expect(btn).not.toHaveClass(
        'lg:min-h-0',
        'lg:min-w-0',
        'focus:outline-none',
        'focus-visible:outline-none',
        'focus-visible:ring-blue-500/50'
      );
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
    expect(switchBtn).toHaveClass('min-h-[44px]', 'min-w-[44px]', 'lg:min-h-6', 'lg:min-w-9');
    expect(switchBtn).not.toHaveClass(
      'lg:min-h-0',
      'lg:min-w-0',
      'focus:outline-none',
      'focus-visible:outline-none',
      'focus-visible:ring-blue-500/50'
    );

    const track = switchBtn.querySelector('span');
    expect(track).toHaveClass('h-5', 'w-9', 'bg-control-track-off');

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
    expect(clearBtn).toHaveClass('min-h-[44px]', 'min-w-[44px]', 'lg:min-h-6', 'lg:min-w-6');
    expect(clearBtn).not.toHaveClass(
      'lg:min-h-0',
      'lg:min-w-0',
      'focus:outline-none',
      'focus-visible:outline-none',
      'focus-visible:ring-blue-500/50'
    );

    await user.click(clearBtn);
    expect(onChange).toHaveBeenCalledWith('');
  });

  it('enforces 44px mobile and 24px desktop minimums with negative margin compensation on Tooltip trigger', () => {
    render(
      <TooltipProvider>
        <Tooltip text="目标尺寸说明" label="帮助" />
      </TooltipProvider>
    );

    const trigger = screen.getByRole('button', { name: '帮助说明' });
    expect(trigger).toHaveClass('min-h-[44px]', 'min-w-[44px]', 'lg:min-h-6', 'lg:min-w-6');
    expect(trigger).not.toHaveClass(
      'lg:min-h-0',
      'lg:min-w-0',
      'focus-visible:outline-none',
      'focus:outline-none',
      'focus-visible:ring-blue-500/50'
    );
  });

  it('enforces 44px mobile and 24px desktop minimums on ToastViewport dismiss button', async () => {
    const user = userEvent.setup();
    render(<ToastViewport />);

    act(() => {
      notify('info', '保存成功');
    });

    const closeBtn = await screen.findByRole('button', { name: '关闭通知' });
    expect(closeBtn).toHaveClass('min-h-[44px]', 'min-w-[44px]', 'lg:min-h-6', 'lg:min-w-6');
    expect(closeBtn).not.toHaveClass(
      'lg:min-h-0',
      'lg:min-w-0',
      'focus-visible:outline-none',
      'focus:outline-none',
      'focus-visible:ring-blue-500/50'
    );

    await user.click(closeBtn);
    act(() => {
      clearAllToasts();
    });
  });

  it('enforces 44px mobile and 24px desktop hit area on Checkbox while preserving native input semantics', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const { container } = render(
      <Checkbox aria-label="全选项目" checked={false} onChange={onChange} />
    );

    const input = screen.getByRole('checkbox', { name: '全选项目' });
    expect(input.tagName).toBe('INPUT');
    expect(input).toHaveAttribute('type', 'checkbox');
    expect(input).not.toBeChecked();

    const wrapper = input.closest('label');
    expect(wrapper).not.toBeNull();
    expect(wrapper).toHaveClass('min-h-[44px]', 'min-w-[44px]', 'lg:min-h-6', 'lg:min-w-6');
    expect(wrapper).not.toHaveClass('lg:min-h-0');
    expect(wrapper).not.toHaveClass('lg:min-w-0');

    await user.click(wrapper!);
    expect(onChange).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('exports compactTargetCls with 24px minimum target sizing classes (WCAG SC 2.5.8)', () => {
    expect(compactTargetCls).toContain('min-h-6');
    expect(compactTargetCls).toContain('min-w-6');
    expect(compactTargetCls).toContain('inline-flex');
    expect(compactTargetCls).toContain('items-center');
  });
});

describe('Radix Tooltip accessibility and tap/focus/Escape behavior', () => {
  it('opens on focus and tap inside FormRow with a button trigger and closes on Escape', async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <FormRow label="回调接收 URL" tip="在 Emby 后台 Webhooks 中添加此地址">
          <input type="text" readOnly value="http://192.168.1.10:8686/api/webhook/emby" />
        </FormRow>
      </TooltipProvider>
    );

    const helpBtn = screen.getByRole('button', { name: '回调接收 URL说明' });
    expect(helpBtn.tagName).toBe('BUTTON');
    expect(helpBtn).toHaveAttribute('type', 'button');

    // Focus opens the tooltip
    await user.tab();
    expect(helpBtn).toHaveFocus();
    expect(await screen.findByRole('tooltip')).toHaveTextContent(
      '在 Emby 后台 Webhooks 中添加此地址'
    );

    // Escape closes the tooltip
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });

    // Click/tap toggles the tooltip open and closed
    await user.click(helpBtn);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(
      '在 Emby 后台 Webhooks 中添加此地址'
    );
    await user.click(helpBtn);
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });
  });

  it('renders safely without an explicit ancestor TooltipProvider', async () => {
    const user = userEvent.setup();
    render(<Tooltip text="独立提示内容" />);
    const helpBtn = screen.getByRole('button', { name: '查看说明' });
    await user.click(helpBtn);
    expect(await screen.findByRole('tooltip')).toHaveTextContent('独立提示内容');
  });
});

describe('CopyButton and SecretInput HTTP-safe clipboard and timer cleanup', () => {
  const originalClipboard = navigator.clipboard;
  const originalExecCommand = document.execCommand;

  afterEach(() => {
    vi.useRealTimers();
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: originalClipboard,
    });
    document.execCommand = originalExecCommand;
  });

  it('CopyButton copies over HTTP fallback, shows confirmation, and clears timer on unmount', async () => {
    vi.useFakeTimers();
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: undefined,
    });
    document.execCommand = vi.fn().mockReturnValue(true);
    const clearTimeoutSpy = vi.spyOn(globalThis, 'clearTimeout');

    const { unmount } = render(<CopyButton text="http://192.168.1.10:8686/api/webhook/emby" />);

    const btn = screen.getByRole('button', { name: '复制' });
    await act(async () => {
      fireEvent.click(btn);
    });

    expect(document.execCommand).toHaveBeenCalledWith('copy');
    expect(screen.getByRole('button', { name: '已复制' })).toBeInTheDocument();

    // After feedback timeout elapses, button label resets back to 复制
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(screen.getByRole('button', { name: '复制' })).toBeInTheDocument();

    // Re-trigger copy and unmount before timer fires to verify pending timeout cleanup
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '复制' }));
    });
    expect(screen.getByRole('button', { name: '已复制' })).toBeInTheDocument();

    unmount();
    expect(clearTimeoutSpy).toHaveBeenCalled();
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    clearTimeoutSpy.mockRestore();
  });

  it('CopyButton shows failure feedback without throwing when both clipboard methods fail', async () => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: { writeText: vi.fn().mockRejectedValue(new Error('denied')) },
    });
    document.execCommand = vi.fn().mockReturnValue(false);

    render(<CopyButton text="secret-url" />);
    const btn = screen.getByRole('button', { name: '复制' });
    await act(async () => {
      fireEvent.click(btn);
    });

    expect(screen.getByRole('button', { name: '复制失败' })).toBeInTheDocument();
  });

  it('SecretInput copies via HTTP fallback, reports failure, and clears timer on unmount', async () => {
    vi.useFakeTimers();
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: undefined,
    });
    document.execCommand = vi.fn().mockReturnValue(true);
    const clearTimeoutSpy = vi.spyOn(globalThis, 'clearTimeout');

    const { unmount, rerender } = render(
      <SecretInput value="tok-http-123" onChange={vi.fn()} ariaLabel="Webhook 密钥" />
    );

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '复制' }));
    });
    expect(document.execCommand).toHaveBeenCalledWith('copy');
    expect(screen.getByRole('button', { name: '已复制' })).toBeInTheDocument();

    // Failure case
    document.execCommand = vi.fn().mockReturnValue(false);
    rerender(<SecretInput value="tok-http-456" onChange={vi.fn()} ariaLabel="Webhook 密钥" />);
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '已复制' }));
    });
    expect(screen.getByRole('button', { name: '复制失败' })).toBeInTheDocument();

    unmount();
    expect(clearTimeoutSpy).toHaveBeenCalled();
    act(() => {
      vi.advanceTimersByTime(3000);
    });
    clearTimeoutSpy.mockRestore();
  });

  it('positions the shared sliding indicator in UnderlineTabs when triggers have layout width', async () => {
    const user = userEvent.setup();
    const origWidth = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'offsetWidth');
    const origLeft = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'offsetLeft');
    const origResizeObserver = globalThis.ResizeObserver;
    let resizeCallbacks: Array<() => void> = [];
    let tabWidth = 84;

    class MockResizeObserver {
      private cb: () => void;
      constructor(cb: () => void) {
        this.cb = cb;
        resizeCallbacks.push(cb);
      }
      observe() {}
      disconnect() {
        resizeCallbacks = resizeCallbacks.filter((fn) => fn !== this.cb);
      }
    }
    globalThis.ResizeObserver = MockResizeObserver as unknown as typeof ResizeObserver;

    Object.defineProperty(HTMLElement.prototype, 'offsetWidth', {
      configurable: true,
      get() {
        return this.getAttribute?.('role') === 'tab' ? tabWidth : 300;
      },
    });
    Object.defineProperty(HTMLElement.prototype, 'offsetLeft', {
      configurable: true,
      get() {
        const text = this.textContent || '';
        if (text.includes('第二项')) return 104;
        if (text.includes('第三项')) return 208;
        return 0;
      },
    });

    try {
      render(<ControlledTabsHarness />);
      const indicator = screen.getByTestId('underline-tabs-indicator');
      expect(indicator).toHaveStyle({ width: '84px', transform: 'translate3d(0px, 0, 0)' });

      await user.click(screen.getByRole('tab', { name: /第二项/ }));
      expect(screen.getByTestId('underline-tabs-indicator')).toHaveStyle({
        width: '84px',
        transform: 'translate3d(104px, 0, 0)',
      });

      // Trigger ResizeObserver with updated width, then with zero width fallback
      tabWidth = 96;
      act(() => {
        resizeCallbacks.forEach((cb) => cb());
      });
      expect(screen.getByTestId('underline-tabs-indicator')).toHaveStyle({
        width: '96px',
        transform: 'translate3d(104px, 0, 0)',
      });

      tabWidth = 0;
      act(() => {
        resizeCallbacks.forEach((cb) => cb());
      });
      expect(screen.queryByTestId('underline-tabs-indicator')).not.toBeInTheDocument();
    } finally {
      globalThis.ResizeObserver = origResizeObserver;
      if (origWidth) Object.defineProperty(HTMLElement.prototype, 'offsetWidth', origWidth);
      if (origLeft) Object.defineProperty(HTMLElement.prototype, 'offsetLeft', origLeft);
    }
  });

  it('returns null without throwing when FloatingActionDock renders with document undefined', () => {
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    vi.stubGlobal('document', undefined);
    try {
      const html = renderToStaticMarkup(
        <FloatingActionDock visible label="已选文件批量操作">
          <span>已选 2 项</span>
        </FloatingActionDock>
      );
      expect(html).toBe('');
    } finally {
      vi.unstubAllGlobals();
      consoleErrorSpy.mockRestore();
    }
  });

  it('renders FloatingActionDock as a labelled region landmark and passes axe when visible', async () => {
    const { container } = render(
      <FloatingActionDock visible label="已选文件批量操作">
        <span>已选 2 项</span>
        <button type="button">批量删除</button>
      </FloatingActionDock>
    );

    const dock = screen.getByRole('region', { name: '已选文件批量操作' });
    expect(dock).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '批量删除' })).toBeInTheDocument();

    const results = await axe.run(dock, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
    expect(container).toBeEmptyDOMElement();
  });

  it('passes axe for FormRow with Tooltip and labelled FieldInput', async () => {
    const { container } = render(
      <TooltipProvider>
        <FormRow label="代理地址" tip="支持 HTTP/SOCKS5 代理协议">
          <FieldInput type="text" defaultValue="http://127.0.0.1:7890" />
        </FormRow>
      </TooltipProvider>
    );

    expect(screen.getByLabelText('代理地址')).toHaveValue('http://127.0.0.1:7890');
    expect(screen.getByRole('button', { name: '代理地址说明' })).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('blocks interactions on disabled Switch and Checkbox and supports keyboard Space toggle on enabled Checkbox', async () => {
    const user = userEvent.setup();
    const onSwitchChange = vi.fn();
    const onCheckboxChange = vi.fn();
    const onEnabledCheckboxChange = vi.fn();

    render(
      <div>
        <Switch checked={true} disabled onChange={onSwitchChange} label="只读开关" />
        <Checkbox aria-label="禁用勾选" checked={false} disabled onChange={onCheckboxChange} />
        <Checkbox
          aria-label="键盘勾选"
          checked={false}
          onChange={(e) => onEnabledCheckboxChange(e.target.checked)}
        />
      </div>
    );

    const disabledSwitch = screen.getByRole('switch', { name: '只读开关' });
    expect(disabledSwitch).toBeDisabled();
    await user.click(disabledSwitch);
    expect(onSwitchChange).not.toHaveBeenCalled();

    const disabledCheckbox = screen.getByRole('checkbox', { name: '禁用勾选' });
    expect(disabledCheckbox).toBeDisabled();
    await user.click(disabledCheckbox);
    expect(onCheckboxChange).not.toHaveBeenCalled();

    const enabledCheckbox = screen.getByRole('checkbox', { name: '键盘勾选' });
    act(() => {
      enabledCheckbox.focus();
    });
    await user.keyboard(' ');
    expect(onEnabledCheckboxChange).toHaveBeenCalledWith(true);
  });

  it('clears value from SecretInput clear button and omits FloatingActionDock when hidden', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <div>
        <SecretInput value="secret-val" onChange={onChange} ariaLabel="令牌" />
        <FloatingActionDock visible={false} label="隐藏批量栏">
          <button type="button">删除</button>
        </FloatingActionDock>
      </div>
    );

    await user.click(screen.getByRole('button', { name: '清空' }));
    expect(onChange).toHaveBeenCalledWith('');
    expect(screen.queryByRole('region', { name: '隐藏批量栏' })).not.toBeInTheDocument();
  });

  it('debounces LiveStatus updates, suppresses announcements when ready is false, and supports role=log', () => {
    vi.useFakeTimers();
    try {
      const { rerender } = render(<LiveStatus message="初始" debounceMs={150} ready={false} />);
      const status = screen.getByRole('status');
      expect(status).toHaveAttribute('aria-live', 'polite');
      expect(status).toHaveAttribute('aria-atomic', 'true');
      expect(status).toHaveTextContent('');

      rerender(<LiveStatus message="已就绪" debounceMs={150} ready={true} />);
      expect(status).toHaveTextContent('');

      rerender(<LiveStatus message="同步中..." debounceMs={150} ready={true} />);
      act(() => {
        vi.advanceTimersByTime(100);
      });
      expect(status).toHaveTextContent('');

      rerender(<LiveStatus message="同步完成" debounceMs={150} ready={true} />);
      act(() => {
        vi.advanceTimersByTime(100);
      });
      expect(status).toHaveTextContent('');

      act(() => {
        vi.advanceTimersByTime(50);
      });
      expect(status).toHaveTextContent('同步完成');

      rerender(<LiveStatus role="log" message="日志行 1" />);
      const logRegion = screen.getByRole('log');
      expect(logRegion).toHaveAttribute('aria-atomic', 'false');
      expect(logRegion).toHaveTextContent('日志行 1');
    } finally {
      vi.useRealTimers();
    }
  });
});
