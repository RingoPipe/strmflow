import { useState } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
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
});
