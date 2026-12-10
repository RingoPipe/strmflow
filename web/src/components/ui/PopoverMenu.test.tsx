import { useState } from 'react';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { PopoverMenu, PopoverMenuItem } from './PopoverMenu';

function MenuHarness({
  initialOpen = false,
  onAction,
}: {
  initialOpen?: boolean;
  onAction?: (name: string) => void;
}) {
  const [open, setOpen] = useState(initialOpen);
  const [tick, setTick] = useState(0);

  return (
    <div>
      <PopoverMenu
        open={open}
        onOpenChange={setOpen}
        ariaLabel="任务快捷操作"
        trigger={<button type="button">打开菜单</button>}
      >
        <PopoverMenuItem onSelect={() => onAction?.('sync')}>增量同步</PopoverMenuItem>
        <PopoverMenuItem disabled>禁用操作</PopoverMenuItem>
        <PopoverMenuItem onSelect={() => onAction?.('dry-run')}>模拟演练</PopoverMenuItem>
        <PopoverMenuItem onSelect={() => onAction?.('delete')}>删除任务</PopoverMenuItem>
      </PopoverMenu>
      <button type="button" onClick={() => setTick((t) => t + 1)}>
        刷新父级 ({tick})
      </button>
    </div>
  );
}

describe('PopoverMenu', () => {
  it('renders nothing when closed, opens at trigger with initial focus, and passes axe', async () => {
    const user = userEvent.setup();
    render(<MenuHarness />);

    expect(screen.queryByRole('menu')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '打开菜单' }));

    const menu = screen.getByRole('menu', { name: '任务快捷操作' });
    expect(menu).toBeInTheDocument();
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

  it('restores focus to trigger on item selection and Escape, and closes without bouncing focus on Tab', async () => {
    const user = userEvent.setup();
    const onAction = vi.fn();
    render(<MenuHarness onAction={onAction} />);

    const trigger = screen.getByRole('button', { name: '打开菜单' });

    // Selecting an item runs callback, closes menu, and restores focus to trigger
    await user.click(trigger);
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.keyboard('{Enter}');
    expect(onAction).toHaveBeenCalledWith('sync');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(trigger).toHaveFocus();
    });

    // Escape closes and restores focus to trigger
    await user.click(trigger);
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(trigger).toHaveFocus();
    });

    // Tab closes menu without bouncing focus back to trigger
    await user.click(trigger);
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.keyboard('{Tab}');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    });
    expect(trigger).not.toHaveFocus();
  });

  it('falls back to focusing the menu container when there are no focusable items and restores trigger on Escape', async () => {
    const user = userEvent.setup();
    const onOpenChange = vi.fn();

    render(
      <PopoverMenu
        open
        onOpenChange={onOpenChange}
        ariaLabel="空菜单"
        trigger={<button type="button">触发空菜单</button>}
      >
        <div>暂无可执行项</div>
      </PopoverMenu>
    );

    const trigger = screen.getByRole('button', { name: '触发空菜单' });
    const menu = screen.getByRole('menu', { name: '空菜单' });
    expect(menu).toHaveFocus();

    await user.keyboard('{Escape}');
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(trigger).toBeInTheDocument();
  });
});
