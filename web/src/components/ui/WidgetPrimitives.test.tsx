import { createRef, useState } from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CollapsiblePanel, DisclosureChevron } from './CollapsiblePanel';
import { DisclosureButton } from './DisclosureButton';
import { ProgressBar } from './ProgressBar';
import { ToggleButton, ToggleButtonGroup } from './ToggleButtonGroup';

function DemoDisclosure() {
  const [open, setOpen] = useState(false);
  return (
    <div>
      <DisclosureButton expanded={open} controlsId="demo-panel" onClick={() => setOpen((v) => !v)}>
        高级选项
      </DisclosureButton>
      {open && <div id="demo-panel">高级配置内容</div>}
    </div>
  );
}

function DemoToggleGroup() {
  const [mode, setMode] = useState<'single' | 'dual'>('single');
  return (
    <ToggleButtonGroup ariaLabel="布局模式">
      <ToggleButton pressed={mode === 'single'} onClick={() => setMode('single')}>
        单栏
      </ToggleButton>
      <ToggleButton pressed={mode === 'dual'} onClick={() => setMode('dual')}>
        双栏
      </ToggleButton>
    </ToggleButtonGroup>
  );
}

describe('Widget primitives (DisclosureButton, ToggleButtonGroup, ProgressBar)', () => {
  it('toggles aria-expanded and aria-controls on DisclosureButton with zero axe violations', async () => {
    const user = userEvent.setup();
    const { container } = render(<DemoDisclosure />);

    const btn = screen.getByRole('button', { name: '高级选项' });
    expect(btn).toHaveAttribute('aria-expanded', 'false');
    expect(btn).not.toHaveAttribute('aria-controls');

    await user.click(btn);
    expect(btn).toHaveAttribute('aria-expanded', 'true');
    expect(btn).toHaveAttribute('aria-controls', 'demo-panel');
    expect(screen.getByText('高级配置内容')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders ToggleButtonGroup with role="group" and toggles aria-pressed with zero axe violations', async () => {
    const user = userEvent.setup();
    const { container } = render(<DemoToggleGroup />);

    expect(screen.getByRole('group', { name: '布局模式' })).toBeInTheDocument();
    const singleBtn = screen.getByRole('button', { name: '单栏' });
    const dualBtn = screen.getByRole('button', { name: '双栏' });

    expect(singleBtn).toHaveAttribute('aria-pressed', 'true');
    expect(dualBtn).toHaveAttribute('aria-pressed', 'false');

    await user.click(dualBtn);
    expect(singleBtn).toHaveAttribute('aria-pressed', 'false');
    expect(dualBtn).toHaveAttribute('aria-pressed', 'true');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders determinate and indeterminate ProgressBar with valid ARIA attributes and zero axe violations', async () => {
    const { container, rerender } = render(
      <ProgressBar label="网盘同步进度" value={42} valueText="42% · 扫描中" minFillPercent={4} />
    );

    const bar = screen.getByRole('progressbar', { name: '网盘同步进度' });
    expect(bar).toHaveAttribute('aria-valuemin', '0');
    expect(bar).toHaveAttribute('aria-valuemax', '100');
    expect(bar).toHaveAttribute('aria-valuenow', '42');
    expect(bar).toHaveAttribute('aria-valuetext', '42% · 扫描中');
    expect(bar.firstElementChild?.className).toContain('bg-indicator-good');

    let results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(<ProgressBar label="网盘同步进度" value={null} valueText="启动中" tone="warn" />);
    const indetBar = screen.getByRole('progressbar', { name: '网盘同步进度' });
    expect(indetBar).not.toHaveAttribute('aria-valuenow');
    expect(indetBar).toHaveAttribute('aria-valuetext', '启动中');
    expect(indetBar.firstElementChild?.className).toContain('bg-indicator-warn');
    expect(indetBar.firstElementChild?.className).not.toContain('/80');

    results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('animates CollapsiblePanel with inert, aria-hidden, focus blur, overflow-visible after transition, and rotating DisclosureChevron', async () => {
    const user = userEvent.setup();

    function CollapsibleHarness() {
      const [open, setOpen] = useState(false);
      return (
        <div>
          <DisclosureButton
            expanded={open}
            controlsId="collapsible-demo"
            onClick={() => setOpen((v) => !v)}
          >
            <span>展开配置</span>
            <DisclosureChevron expanded={open} />
          </DisclosureButton>
          <CollapsiblePanel open={open} id="collapsible-demo">
            <input aria-label="隐藏输入框" />
          </CollapsiblePanel>
        </div>
      );
    }

    const { container } = render(<CollapsibleHarness />);
    const btn = screen.getByRole('button', { name: '展开配置' });
    const chevron = btn.querySelector('svg');
    const panel = container.querySelector('#collapsible-demo') as HTMLDivElement;
    const inner = panel.firstElementChild as HTMLDivElement;

    expect(chevron).toHaveClass('rotate-0');
    expect(panel).toHaveAttribute('data-state', 'closed');
    expect(panel).toHaveAttribute('aria-hidden', 'true');
    expect(panel).toHaveAttribute('inert');
    expect(panel.inert).toBe(true);
    expect(panel).toHaveClass('grid-rows-[0fr]', 'opacity-0');
    expect(inner).toHaveClass('overflow-hidden');
    expect(screen.queryByRole('textbox', { name: '隐藏输入框' })).not.toBeInTheDocument();

    await user.click(btn);
    expect(chevron).toHaveClass('rotate-90');
    expect(panel).toHaveAttribute('data-state', 'open');
    expect(panel).not.toHaveAttribute('aria-hidden');
    expect(panel).not.toHaveAttribute('inert');
    expect(panel.inert).toBe(false);
    expect(panel).toHaveClass('grid-rows-[1fr]', 'opacity-100');

    fireEvent.transitionEnd(panel);
    expect(inner).toHaveClass('overflow-visible');

    const input = screen.getByRole('textbox', { name: '隐藏输入框' });
    input.focus();
    expect(document.activeElement).toBe(input);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    await user.click(btn);
    expect(panel).toHaveAttribute('data-state', 'closed');
    expect(panel).toHaveAttribute('aria-hidden', 'true');
    expect(panel).toHaveAttribute('inert');
    expect(inner).toHaveClass('overflow-hidden');
    expect(document.activeElement).not.toBe(input);
  });

  it('switches CollapsiblePanel to overflow-visible immediately under prefers-reduced-motion: reduce', () => {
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
      const { container, rerender } = render(
        <CollapsiblePanel open={false} id="rm-panel">
          <div>内容</div>
        </CollapsiblePanel>
      );
      const panel = container.querySelector('#rm-panel') as HTMLDivElement;
      expect(panel.firstElementChild).toHaveClass('overflow-hidden');

      rerender(
        <CollapsiblePanel open={true} id="rm-panel">
          <div>内容</div>
        </CollapsiblePanel>
      );
      expect(panel.firstElementChild).toHaveClass('overflow-visible');
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('unlocks CollapsiblePanel overflow via fallback timer, ignores child transitionEnd, and tolerates missing matchMedia', () => {
    vi.useFakeTimers();
    const originalMatchMedia = window.matchMedia;
    Object.defineProperty(window, 'matchMedia', { configurable: true, value: undefined });

    try {
      const { container, rerender } = render(
        <CollapsiblePanel open={false} id="fallback-panel" className="mt-1" innerClassName="px-2">
          <div data-testid="nested-child">子内容</div>
        </CollapsiblePanel>
      );

      const panel = container.querySelector('#fallback-panel') as HTMLDivElement;
      const inner = panel.firstElementChild as HTMLDivElement;
      const child = screen.getByTestId('nested-child');

      expect(panel).toHaveClass('mt-1');
      expect(inner).toHaveClass('px-2', 'overflow-hidden');

      fireEvent.transitionEnd(panel);
      expect(inner).toHaveClass('overflow-hidden');

      rerender(
        <CollapsiblePanel open id="fallback-panel" className="mt-1" innerClassName="px-2">
          <div data-testid="nested-child">子内容</div>
        </CollapsiblePanel>
      );

      fireEvent.transitionEnd(child);
      expect(inner).toHaveClass('overflow-hidden');

      act(() => {
        vi.advanceTimersByTime(220);
      });
      expect(inner).toHaveClass('overflow-visible');
    } finally {
      Object.defineProperty(window, 'matchMedia', {
        configurable: true,
        value: originalMatchMedia,
      });
    }
  });

  it('forwards ref, respects disabled/className/keyboard activation on DisclosureButton, and applies DisclosureChevron props', async () => {
    const user = userEvent.setup();
    const ref = createRef<HTMLButtonElement>();
    const onClick = vi.fn();

    const { rerender } = render(
      <DisclosureButton ref={ref} expanded={false} onClick={onClick} className="btn-link">
        <span>详情</span>
        <DisclosureChevron expanded={false} sizeCls="h-3.5 w-3.5" className="text-ink-muted" />
      </DisclosureButton>
    );

    const btn = screen.getByRole('button', { name: '详情' });
    expect(ref.current).toBe(btn);
    expect(btn).toHaveAttribute('type', 'button');
    expect(btn).toHaveClass('btn-link');
    expect(btn).not.toHaveAttribute('aria-controls');

    const chevron = btn.querySelector('svg');
    expect(chevron).toHaveAttribute('aria-hidden', 'true');
    expect(chevron).toHaveClass('h-3.5', 'w-3.5', 'text-ink-muted', 'rotate-0');

    btn.focus();
    await user.keyboard('{Enter}');
    expect(onClick).toHaveBeenCalledTimes(1);

    rerender(
      <DisclosureButton ref={ref} expanded disabled onClick={onClick}>
        <span>详情</span>
        <DisclosureChevron expanded />
      </DisclosureButton>
    );
    expect(btn).toBeDisabled();
    expect(btn).toHaveAttribute('aria-expanded', 'true');
    expect(btn).not.toHaveAttribute('aria-controls');
    expect(btn.querySelector('svg')).toHaveClass('rotate-90');

    await user.click(btn);
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it('clamps ProgressBar boundary values, handles custom min/max, non-finite inputs, tones, and custom classes', () => {
    const { rerender } = render(
      <ProgressBar label="上传进度" value={-25} minFillPercent={5} tone="bad" />
    );

    let bar = screen.getByRole('progressbar', { name: '上传进度' });
    expect(bar).toHaveAttribute('aria-valuenow', '0');
    expect((bar.firstElementChild as HTMLElement).style.width).toBe('5%');
    expect(bar.firstElementChild?.className).toContain('bg-indicator-bad');

    rerender(<ProgressBar label="上传进度" value={145.4} tone="neutral" />);
    bar = screen.getByRole('progressbar', { name: '上传进度' });
    expect(bar).toHaveAttribute('aria-valuenow', '100');
    expect((bar.firstElementChild as HTMLElement).style.width).toBe('100%');
    expect(bar.firstElementChild?.className).toContain('bg-indicator-neutral');

    rerender(
      <ProgressBar
        label="上传进度"
        value={35.6}
        min={20}
        max={60}
        trackClassName="custom-track"
        fillClassName="custom-fill"
      />
    );
    bar = screen.getByRole('progressbar', { name: '上传进度' });
    expect(bar).toHaveClass('custom-track');
    expect(bar).toHaveAttribute('aria-valuemin', '20');
    expect(bar).toHaveAttribute('aria-valuemax', '60');
    expect(bar).toHaveAttribute('aria-valuenow', '36');
    expect(bar.firstElementChild).toHaveClass('custom-fill');
    expect((bar.firstElementChild as HTMLElement).style.width).toBe('39%');

    rerender(
      <ProgressBar
        label="上传进度"
        value={Number.NaN}
        indeterminateClassName="custom-indeterminate"
      />
    );
    bar = screen.getByRole('progressbar', { name: '上传进度' });
    expect(bar).not.toHaveAttribute('aria-valuenow');
    expect(bar.firstElementChild).toHaveClass('custom-indeterminate');

    rerender(<ProgressBar label="上传进度" value={50} min={10} max={10} />);
    bar = screen.getByRole('progressbar', { name: '上传进度' });
    expect(bar).toHaveAttribute('aria-valuenow', '10');
    expect((bar.firstElementChild as HTMLElement).style.width).toBe('');
  });
});
