import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { TemplateDiagnosticsBar } from './TemplateDiagnosticsBar';

describe('TemplateDiagnosticsBar', () => {
  it('renders nothing when there are no diagnostics or validation errors', () => {
    const { container } = render(
      <TemplateDiagnosticsBar
        validationError=""
        activeErrors={[]}
        activeWarnings={[]}
        onJumpToLine={vi.fn()}
      />
    );
    expect(container.firstChild).toBeNull();
  });

  it('renders stacked error buttons with 24px minimum target height, max-h-28 container, and click-to-jump', async () => {
    const user = userEvent.setup();
    const onJumpToLine = vi.fn();

    const { container } = render(
      <TemplateDiagnosticsBar
        validationError=""
        activeErrors={[
          { line: 2, column: 5, severity: 'error', message: '标签未闭合', target: 'rich' },
          { line: 8, column: 1, severity: 'error', message: '未知属性', target: 'rich' },
        ]}
        activeWarnings={[]}
        onJumpToLine={onJumpToLine}
      />
    );

    const buttons = screen.getAllByRole('button');
    expect(buttons).toHaveLength(2);
    for (const btn of buttons) {
      expect(btn).toHaveClass('min-h-6', 'items-center', 'w-full');
    }
    expect(buttons[0].parentElement).toHaveClass('max-h-28', 'overflow-y-auto');

    await user.click(buttons[1]);
    expect(onJumpToLine).toHaveBeenCalledWith(8);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders stacked warning buttons with 24px minimum target height, max-h-20 container, and click-to-jump', async () => {
    const user = userEvent.setup();
    const onJumpToLine = vi.fn();

    const { container } = render(
      <TemplateDiagnosticsBar
        validationError=""
        activeErrors={[]}
        activeWarnings={[
          { line: 3, column: 1, severity: 'warning', message: '建议使用语义变量', target: 'rich' },
          { line: 6, column: 1, severity: 'warning', message: '内容可能被截断', target: 'rich' },
        ]}
        onJumpToLine={onJumpToLine}
      />
    );

    const buttons = screen.getAllByRole('button');
    expect(buttons).toHaveLength(2);
    for (const btn of buttons) {
      expect(btn).toHaveClass('min-h-6', 'items-center', 'w-full');
    }
    expect(buttons[0].parentElement).toHaveClass('max-h-20', 'overflow-y-auto');

    await user.click(buttons[0]);
    expect(onJumpToLine).toHaveBeenCalledWith(3);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
