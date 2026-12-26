import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { CommandItem } from './commandItems';
import { CommandPaletteOption } from './CommandPaletteOption';

function makeItem(overrides: Partial<CommandItem> = {}): CommandItem {
  return {
    id: 'nav:tasks',
    group: '媒体与同步',
    label: '同步任务',
    keywords: 'tasks',
    run: vi.fn(),
    ...overrides,
  };
}

describe('CommandPaletteOption', () => {
  it('renders ARIA option attributes, badge, ref, and hover/click callbacks', () => {
    const optionRef = vi.fn();
    const onMouseEnter = vi.fn();
    const onClick = vi.fn();

    const { rerender } = render(
      <div role="listbox" aria-label="test">
        <CommandPaletteOption
          item={makeItem({ badge: '当前' })}
          optionId="opt-0"
          isSelected
          optionRef={optionRef}
          onMouseEnter={onMouseEnter}
          onClick={onClick}
        />
      </div>
    );

    const option = screen.getByRole('option', { name: /同步任务/ });
    expect(option).toHaveAttribute('id', 'opt-0');
    expect(option).toHaveAttribute('tabindex', '-1');
    expect(option).toHaveAttribute('aria-selected', 'true');
    expect(option).toHaveTextContent('媒体与同步');
    expect(option).toHaveTextContent('当前');
    expect(option.querySelector('svg')).toBeNull();
    expect(optionRef).toHaveBeenCalledWith(option);

    fireEvent.mouseEnter(option);
    expect(onMouseEnter).toHaveBeenCalledTimes(1);

    fireEvent.click(option);
    expect(onClick).toHaveBeenCalledTimes(1);

    for (const id of ['theme:system', 'theme:fog-light', 'action:approvals']) {
      rerender(
        <div role="listbox" aria-label="test">
          <CommandPaletteOption
            item={makeItem({ id, badge: undefined })}
            optionId="opt-0"
            isSelected={false}
            optionRef={optionRef}
            onMouseEnter={onMouseEnter}
            onClick={onClick}
          />
        </div>
      );
      const rendered = screen.getByRole('option');
      expect(rendered).toHaveAttribute('aria-selected', 'false');
      expect(rendered.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    }
  });
});
