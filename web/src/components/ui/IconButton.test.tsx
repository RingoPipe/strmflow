import { createRef } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { IconButton } from './IconButton';

describe('IconButton', () => {
  it('forwards ref, sets default type/title/aria-label, hides element icons, and passes axe audit', async () => {
    const user = userEvent.setup();
    const ref = createRef<HTMLButtonElement>();
    const onClick = vi.fn();

    const { container } = render(
      <IconButton ref={ref} label="同步目录" onClick={onClick} className="p-2">
        <svg data-testid="sync-icon" viewBox="0 0 16 16" />
      </IconButton>
    );

    const btn = screen.getByRole('button', { name: '同步目录' });
    expect(ref.current).toBe(btn);
    expect(btn).toHaveAttribute('type', 'button');
    expect(btn).toHaveAttribute('title', '同步目录');
    expect(btn).toHaveClass('p-2');
    expect(screen.getByTestId('sync-icon')).toHaveAttribute('aria-hidden', 'true');

    await user.click(btn);
    expect(onClick).toHaveBeenCalledTimes(1);

    btn.focus();
    await user.keyboard('{Enter}');
    await user.keyboard(' ');
    expect(onClick).toHaveBeenCalledTimes(3);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('respects custom title, custom type, disabled state, and preserves non-element children', async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();

    render(
      <div>
        <IconButton label="提交变更" title="立即提交" type="submit" disabled onClick={onClick}>
          <span data-testid="glyph">✓</span> {null}
          {false}
        </IconButton>
      </div>
    );

    const btn = screen.getByRole('button', { name: '提交变更' });
    expect(btn).toHaveAttribute('type', 'submit');
    expect(btn).toHaveAttribute('title', '立即提交');
    expect(btn).toBeDisabled();
    expect(screen.getByTestId('glyph')).toHaveAttribute('aria-hidden', 'true');

    await user.click(btn);
    expect(onClick).not.toHaveBeenCalled();
  });

  it('hides icons inside React.Fragment children without warning', () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      render(
        <IconButton label="刷新列表" onClick={vi.fn()}>
          <>
            <svg data-testid="fragment-icon" viewBox="0 0 16 16" />
          </>
        </IconButton>
      );

      expect(screen.getByTestId('fragment-icon')).toHaveAttribute('aria-hidden', 'true');
      expect(errorSpy).not.toHaveBeenCalled();
    } finally {
      errorSpy.mockRestore();
    }
  });
});
