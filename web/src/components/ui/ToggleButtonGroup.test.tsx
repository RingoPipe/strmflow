import { createRef } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { ToggleButton, ToggleButtonGroup } from './ToggleButtonGroup';

describe('ToggleButtonGroup', () => {
  it('renders a labelled group with pressed and unpressed toggle buttons and passes axe audit', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    const buttonRef = createRef<HTMLButtonElement>();

    const { container } = render(
      <ToggleButtonGroup ariaLabel="视图模式" className="inline-flex gap-1">
        <ToggleButton ref={buttonRef} pressed={true} onClick={() => onSelect('grid')}>
          网格视图
        </ToggleButton>
        <ToggleButton pressed={false} onClick={() => onSelect('list')}>
          列表视图
        </ToggleButton>
        <ToggleButton pressed={false} disabled onClick={() => onSelect('compact')}>
          紧凑视图
        </ToggleButton>
      </ToggleButtonGroup>
    );

    const group = screen.getByRole('group', { name: '视图模式' });
    expect(group).toHaveClass('inline-flex', 'gap-1');

    const gridBtn = screen.getByRole('button', { name: '网格视图' });
    const listBtn = screen.getByRole('button', { name: '列表视图' });
    const compactBtn = screen.getByRole('button', { name: '紧凑视图' });

    expect(buttonRef.current).toBe(gridBtn);
    expect(gridBtn).toHaveAttribute('type', 'button');
    expect(gridBtn).toHaveAttribute('aria-pressed', 'true');
    expect(listBtn).toHaveAttribute('type', 'button');
    expect(listBtn).toHaveAttribute('aria-pressed', 'false');
    expect(compactBtn).toBeDisabled();
    expect(compactBtn).toHaveAttribute('aria-pressed', 'false');

    await user.click(listBtn);
    expect(onSelect).toHaveBeenCalledWith('list');

    await user.click(compactBtn);
    expect(onSelect).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
