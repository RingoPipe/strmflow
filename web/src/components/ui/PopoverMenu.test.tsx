import { useRef, useState } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { PopoverMenu } from './PopoverMenu';

function MenuHarness({
  initialOpen = false,
  onAction,
}: {
  initialOpen?: boolean;
  onAction?: (name: string) => void;
}) {
  const [open, setOpen] = useState(initialOpen);
  const [tick, setTick] = useState(0);
  const triggerRef = useRef<HTMLButtonElement | null>(null);

  return (
    <div>
      <button ref={triggerRef} type="button" onClick={() => setOpen((prev) => !prev)}>
        打开菜单
      </button>
      <button type="button" onClick={() => setTick((t) => t + 1)}>
        刷新父级 ({tick})
      </button>
      <PopoverMenu
        open={open}
        onClose={() => setOpen(false)}
        top={120}
        left={240}
        triggerRef={triggerRef}
        ariaLabel="任务快捷操作"
      >
        <button type="button" role="menuitem" onClick={() => onAction?.('sync')}>
          增量同步
        </button>
        <button type="button" role="menuitem" disabled>
          禁用操作
        </button>
        <button type="button" role="menuitem" onClick={() => onAction?.('dry-run')}>
          模拟演练
        </button>
        <button type="button" role="menuitem" onClick={() => onAction?.('delete')}>
          删除任务
        </button>
      </PopoverMenu>
    </div>
  );
}

describe('PopoverMenu', () => {
  it('renders nothing when closed and portals menu with position and initial focus when opened', async () => {
    const user = userEvent.setup();
    render(<MenuHarness />);

    expect(screen.queryByRole('menu')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '打开菜单' }));

    const menu = screen.getByRole('menu', { name: '任务快捷操作' });
    expect(menu).toBeInTheDocument();
    expect(menu).toHaveStyle({ top: '120px', left: '240px' });
    expect(screen.getByRole('menuitem', { name: '增量同步' })).toHaveFocus();

    const results = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports ArrowDown, ArrowUp, Home, End navigation skipping disabled items and preserves focus across parent re-renders', async () => {
    const user = userEvent.setup();
    render(<MenuHarness initialOpen />);

    const syncItem = screen.getByRole('menuitem', { name: '增量同步' });
    const dryRunItem = screen.getByRole('menuitem', { name: '模拟演练' });
    const deleteItem = screen.getByRole('menuitem', { name: '删除任务' });

    expect(syncItem).toHaveFocus();

    // ArrowDown skips disabled item
    await user.keyboard('{ArrowDown}');
    expect(dryRunItem).toHaveFocus();

    // Re-rendering parent while menu stays open should not yank focus back to first item
    fireEvent.click(screen.getByRole('button', { name: /刷新父级/ }));
    expect(dryRunItem).toHaveFocus();

    // End jumps to last enabled item
    await user.keyboard('{End}');
    expect(deleteItem).toHaveFocus();

    // ArrowDown wraps to first item
    await user.keyboard('{ArrowDown}');
    expect(syncItem).toHaveFocus();

    // ArrowUp wraps to last item
    await user.keyboard('{ArrowUp}');
    expect(deleteItem).toHaveFocus();

    // Home jumps back to first item
    await user.keyboard('{Home}');
    expect(syncItem).toHaveFocus();
  });

  it('closes and restores focus to triggerRef on Escape, Tab, backdrop click, and backdrop contextmenu', async () => {
    const user = userEvent.setup();
    render(<MenuHarness />);

    const trigger = screen.getByRole('button', { name: '打开菜单' });

    // Escape closes and restores focus
    await user.click(trigger);
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();

    // Tab closes and restores focus
    await user.click(trigger);
    await user.keyboard('{Tab}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();

    // Outside backdrop click closes and restores focus
    await user.click(trigger);
    const backdrop = document.body.querySelector('[aria-hidden="true"].fixed.inset-0');
    expect(backdrop).not.toBeNull();
    fireEvent.click(backdrop!);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();

    // Outside backdrop contextmenu closes and restores focus
    await user.click(trigger);
    const backdrop2 = document.body.querySelector('[aria-hidden="true"].fixed.inset-0');
    fireEvent.contextMenu(backdrop2!);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });

  it('falls back to focusing the menu container when there are no focusable items and restores triggerEl', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const triggerEl = document.createElement('button');
    document.body.appendChild(triggerEl);

    render(
      <PopoverMenu
        open
        onClose={onClose}
        top={10}
        left={20}
        triggerEl={triggerEl}
        ariaLabel="空菜单"
      >
        <div>暂无可执行项</div>
      </PopoverMenu>
    );

    const menu = screen.getByRole('menu', { name: '空菜单' });
    expect(menu).toHaveFocus();

    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(triggerEl).toHaveFocus();

    triggerEl.remove();
  });
});
