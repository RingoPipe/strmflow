import { useState } from 'react';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import {
  PopoverMenu,
  PopoverMenuItem,
  PopoverMenuRadioGroup,
  PopoverMenuRadioItem,
} from '../ui/PopoverMenu';

function MenuHarness({
  initialOpen = false,
  ariaLabel = '任务快捷操作',
  onAction,
}: {
  initialOpen?: boolean;
  ariaLabel?: string | undefined;
  onAction?: (name: string) => void;
}) {
  const [open, setOpen] = useState(initialOpen);
  const [tick, setTick] = useState(0);

  return (
    <div>
      <button type="button">前置按钮</button>
      <PopoverMenu
        open={open}
        onOpenChange={setOpen}
        ariaLabel={ariaLabel}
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

  it('preserves Radix default aria-labelledby accessible name when ariaLabel is omitted', async () => {
    const user = userEvent.setup();
    render(
      <PopoverMenu trigger={<button type="button">打开菜单</button>}>
        <PopoverMenuItem>增量同步</PopoverMenuItem>
      </PopoverMenu>
    );

    const trigger = screen.getByRole('button', { name: '打开菜单' });
    await user.click(trigger);

    const menu = screen.getByRole('menu', { name: '打开菜单' });
    expect(menu).toHaveAttribute('aria-labelledby', trigger.id);
    expect(menu).not.toHaveAttribute('aria-label');

    const results = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports ArrowDown, ArrowUp, Home, End navigation skipping disabled items and does not hijack focus on pointer leave or re-render', async () => {
    const user = userEvent.setup();
    render(<MenuHarness initialOpen />);

    const menu = screen.getByRole('menu', { name: '任务快捷操作' });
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

    // Pointer leave / menu container focus must not hijack focus back to item 1
    await user.hover(dryRunItem);
    await user.unhover(dryRunItem);
    expect(syncItem).not.toHaveFocus();
    fireEvent.focus(menu);
    expect(syncItem).not.toHaveFocus();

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

  it('restores focus to trigger on item selection and Escape, and moves focus to adjacent tabbables on Tab/Shift+Tab', async () => {
    const user = userEvent.setup();
    const onAction = vi.fn();
    render(<MenuHarness onAction={onAction} />);

    const prevButton = screen.getByRole('button', { name: '前置按钮' });
    const trigger = screen.getByRole('button', { name: '打开菜单' });
    const nextButton = screen.getByRole('button', { name: /刷新父级/ });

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

    // Tab closes menu and moves focus to the next tabbable element in DOM order
    await user.click(trigger);
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.keyboard('{Tab}');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(nextButton).toHaveFocus();
    });

    // Shift+Tab closes menu and moves focus to the previous tabbable element in DOM order
    await user.click(trigger);
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.keyboard('{Shift>}{Tab}{/Shift}');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(prevButton).toHaveFocus();
    });
  });

  it('restores focus to trigger on Tab when no adjacent tabbable element exists', async () => {
    const user = userEvent.setup();
    render(
      <PopoverMenu trigger={<button type="button">独立触发器</button>}>
        <PopoverMenuItem>唯一选项</PopoverMenuItem>
      </PopoverMenu>
    );

    const trigger = screen.getByRole('button', { name: '独立触发器' });
    await user.click(trigger);
    expect(screen.getByRole('menu')).toBeInTheDocument();

    await user.keyboard('{Tab}');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(trigger).toHaveFocus();
    });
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

  it('focuses the first enabled menuitem via onOpenAutoFocus with preventScroll: true', async () => {
    const user = userEvent.setup();
    const focusSpy = vi.spyOn(HTMLElement.prototype, 'focus');

    try {
      render(<MenuHarness />);
      await user.click(screen.getByRole('button', { name: '打开菜单' }));

      const firstItem = screen.getByRole('menuitem', { name: '增量同步' });
      expect(firstItem).toHaveFocus();

      const itemFocusCall = focusSpy.mock.calls.find(
        (_args, idx) => focusSpy.mock.contexts[idx] === firstItem
      );
      expect(itemFocusCall).toEqual([{ preventScroll: true }]);
    } finally {
      focusSpy.mockRestore();
    }
  });

  it('skips buttons inside display:none, hidden, inert, aria-hidden, and disabled ancestors on Tab/Shift+Tab', async () => {
    const user = userEvent.setup();
    render(
      <div>
        <button type="button">可见前置</button>
        <aside style={{ display: 'none' }}>
          <button type="button">隐藏侧栏前置</button>
        </aside>
        <div hidden>
          <button type="button">hidden前置</button>
        </div>
        <PopoverMenu trigger={<button type="button">触发器</button>}>
          <PopoverMenuItem>操作一</PopoverMenuItem>
        </PopoverMenu>
        <div style={{ display: 'none' }}>
          <button type="button">隐藏容器后置</button>
        </div>
        <div aria-hidden="true">
          <button type="button">aria隐藏后置</button>
        </div>
        <fieldset disabled>
          <button type="button" tabIndex={0}>
            禁用分组后置
          </button>
        </fieldset>
        <button type="button">可见后置</button>
      </div>
    );

    const trigger = screen.getByRole('button', { name: '触发器' });
    const visiblePrev = screen.getByRole('button', { name: '可见前置' });
    const visibleNext = screen.getByRole('button', { name: '可见后置' });

    await user.click(trigger);
    await user.keyboard('{Tab}');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(visibleNext).toHaveFocus();
    });

    await user.click(trigger);
    await user.keyboard('{Shift>}{Tab}{/Shift}');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(visiblePrev).toHaveFocus();
    });
  });

  it('restores focus to trigger on Tab when target.focus() is a no-op', async () => {
    const user = userEvent.setup();
    render(<MenuHarness />);

    const trigger = screen.getByRole('button', { name: '打开菜单' });
    const nextButton = screen.getByRole('button', { name: /刷新父级/ });
    const noopFocus = vi.spyOn(nextButton, 'focus').mockImplementation(() => {});

    try {
      await user.click(trigger);
      expect(screen.getByRole('menu')).toBeInTheDocument();

      await user.keyboard('{Tab}');
      await waitFor(() => {
        expect(screen.queryByRole('menu')).not.toBeInTheDocument();
        expect(trigger).toHaveFocus();
      });
    } finally {
      noopFocus.mockRestore();
    }
  });

  it('supports rendering inside a custom portal container and custom onCloseAutoFocus handling', async () => {
    const user = userEvent.setup();

    function CustomContainerHarness() {
      const [container, setContainer] = useState<HTMLDivElement | null>(null);
      const [textareaEl, setTextareaEl] = useState<HTMLTextAreaElement | null>(null);

      return (
        <div>
          <div data-testid="custom-portal-host" ref={setContainer} />
          <textarea aria-label="代码编辑器" ref={setTextareaEl} />
          <PopoverMenu
            container={container}
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              textareaEl?.focus();
            }}
            ariaLabel="变量菜单"
            trigger={<button type="button">插入变量</button>}
          >
            <PopoverMenuItem>标题变量</PopoverMenuItem>
          </PopoverMenu>
        </div>
      );
    }

    render(<CustomContainerHarness />);

    const host = screen.getByTestId('custom-portal-host');
    const editor = screen.getByLabelText('代码编辑器');
    const trigger = screen.getByRole('button', { name: '插入变量' });

    await user.click(trigger);
    const menu = screen.getByRole('menu', { name: '变量菜单' });
    expect(host.contains(menu)).toBe(true);

    await user.click(screen.getByRole('menuitem', { name: '标题变量' }));
    await waitFor(() => {
      expect(screen.queryByRole('menu', { name: '变量菜单' })).not.toBeInTheDocument();
      expect(editor).toHaveFocus();
    });
  });

  it('supports PopoverMenuRadioGroup and PopoverMenuRadioItem with initial focus and arrow-key navigation', async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();

    render(
      <PopoverMenu ariaLabel="配色方案" trigger={<button type="button">选择配色</button>}>
        <PopoverMenuRadioGroup value="fog-light" onValueChange={onValueChange}>
          <PopoverMenuRadioItem value="fog-light">浅灰白</PopoverMenuRadioItem>
          <PopoverMenuRadioItem value="carbon-dark">深邃炭</PopoverMenuRadioItem>
          <PopoverMenuRadioItem value="soft-graphite">石墨暗</PopoverMenuRadioItem>
        </PopoverMenuRadioGroup>
      </PopoverMenu>
    );

    await user.click(screen.getByRole('button', { name: '选择配色' }));

    const menu = screen.getByRole('menu', { name: '配色方案' });
    expect(menu.className).toContain('animate-popover-out');

    const fogItem = screen.getByRole('menuitemradio', { name: '浅灰白' });
    const carbonItem = screen.getByRole('menuitemradio', { name: '深邃炭' });
    const graphiteItem = screen.getByRole('menuitemradio', { name: '石墨暗' });

    expect(fogItem).toHaveAttribute('aria-checked', 'true');
    expect(carbonItem).toHaveAttribute('aria-checked', 'false');
    expect(fogItem).toHaveFocus();

    await user.keyboard('{ArrowDown}');
    expect(carbonItem).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    expect(graphiteItem).toHaveFocus();
    await user.keyboard('{ArrowUp}');
    expect(carbonItem).toHaveFocus();
    await user.keyboard('{Enter}');

    expect(onValueChange).toHaveBeenCalledWith('carbon-dark');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(screen.getByRole('button', { name: '选择配色' })).toHaveFocus();
    });
  });

  it('focuses the checked non-first menuitemradio on Enter, supports Escape and selection focus restoration, and passes axe', async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();

    render(
      <PopoverMenu ariaLabel="配色方案" trigger={<button type="button">选择配色</button>}>
        <PopoverMenuRadioGroup value="soft-graphite" onValueChange={onValueChange}>
          <PopoverMenuRadioItem value="fog-light">浅灰白</PopoverMenuRadioItem>
          <PopoverMenuRadioItem value="carbon-dark">深邃炭</PopoverMenuRadioItem>
          <PopoverMenuRadioItem value="soft-graphite">石墨暗</PopoverMenuRadioItem>
        </PopoverMenuRadioGroup>
      </PopoverMenu>
    );

    const trigger = screen.getByRole('button', { name: '选择配色' });
    trigger.focus();
    await user.keyboard('{Enter}');

    const menu = screen.getByRole('menu', { name: '配色方案' });
    const fogItem = screen.getByRole('menuitemradio', { name: '浅灰白' });
    const carbonItem = screen.getByRole('menuitemradio', { name: '深邃炭' });
    const graphiteItem = screen.getByRole('menuitemradio', { name: '石墨暗' });

    expect(graphiteItem).toHaveAttribute('aria-checked', 'true');
    expect(carbonItem).toHaveAttribute('aria-checked', 'false');
    expect(graphiteItem).toHaveFocus();

    const results = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    await user.keyboard('{ArrowDown}');
    expect(fogItem).toHaveFocus();
    await user.keyboard('{ArrowUp}');
    expect(graphiteItem).toHaveFocus();
    await user.keyboard('{Escape}');

    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(trigger).toHaveFocus();
    });

    await user.keyboard('{Enter}');
    expect(screen.getByRole('menuitemradio', { name: '石墨暗' })).toHaveFocus();
    await user.keyboard('{ArrowUp}');
    expect(screen.getByRole('menuitemradio', { name: '深邃炭' })).toHaveFocus();
    await user.keyboard('{Enter}');

    expect(onValueChange).toHaveBeenCalledWith('carbon-dark');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(trigger).toHaveFocus();
    });
  });

  it('falls back to the first enabled menuitemradio when no radio item is checked', async () => {
    const user = userEvent.setup();

    render(
      <PopoverMenu ariaLabel="配色方案" trigger={<button type="button">选择配色</button>}>
        <PopoverMenuRadioGroup value="" onValueChange={vi.fn()}>
          <PopoverMenuRadioItem value="disabled-opt" disabled>
            禁用主题
          </PopoverMenuRadioItem>
          <PopoverMenuRadioItem value="fog-light">浅灰白</PopoverMenuRadioItem>
          <PopoverMenuRadioItem value="soft-graphite">石墨暗</PopoverMenuRadioItem>
        </PopoverMenuRadioGroup>
      </PopoverMenu>
    );

    await user.click(screen.getByRole('button', { name: '选择配色' }));
    expect(screen.getByRole('menuitemradio', { name: '浅灰白' })).toHaveFocus();
  });

  it('applies inset focus-visible classes and danger outline variant on PopoverMenuItem without outline-none', async () => {
    const user = userEvent.setup();

    render(
      <PopoverMenu
        ariaLabel="焦点样式测试"
        className="z-[95] rounded-xl"
        trigger={<button type="button">打开样式菜单</button>}
      >
        <PopoverMenuItem>默认操作</PopoverMenuItem>
        <PopoverMenuItem variant="danger">危险操作</PopoverMenuItem>
      </PopoverMenu>
    );

    await user.click(screen.getByRole('button', { name: '打开样式菜单' }));

    const menu = screen.getByRole('menu', { name: '焦点样式测试' });
    expect(menu).toHaveClass('z-[95]');
    expect(menu).not.toHaveClass('z-[80]');

    const defaultItem = screen.getByRole('menuitem', { name: '默认操作' });
    const dangerItem = screen.getByRole('menuitem', { name: '危险操作' });

    for (const item of [defaultItem, dangerItem]) {
      expect(item).toHaveClass('focus-visible:outline-offset-[-2px]');
      expect(item).not.toHaveClass('outline-none');
      expect(item).not.toHaveClass('focus:outline-none');
    }

    expect(defaultItem).not.toHaveClass('focus-visible:outline-focus-ring-danger');
    expect(dangerItem).toHaveClass('focus-visible:outline-focus-ring-danger');
  });

  it('applies base focus-visible and disabled classes on PopoverMenuRadioItem', async () => {
    const user = userEvent.setup();

    render(
      <PopoverMenu ariaLabel="单选样式测试" trigger={<button type="button">打开单选菜单</button>}>
        <PopoverMenuRadioGroup value="a" onValueChange={vi.fn()}>
          <PopoverMenuRadioItem value="a" className="custom-radio">
            选项 A
          </PopoverMenuRadioItem>
          <PopoverMenuRadioItem value="b" disabled>
            选项 B
          </PopoverMenuRadioItem>
        </PopoverMenuRadioGroup>
      </PopoverMenu>
    );

    await user.click(screen.getByRole('button', { name: '打开单选菜单' }));
    const radioA = screen.getByRole('menuitemradio', { name: '选项 A' });
    const radioB = screen.getByRole('menuitemradio', { name: '选项 B' });

    expect(radioA).toHaveClass(
      'focus-visible:outline-offset-[-2px]',
      'data-[disabled]:opacity-40',
      'custom-radio'
    );
    expect(radioB).toHaveAttribute('data-disabled');
    expect(radioB).toHaveClass('data-[disabled]:pointer-events-none', 'data-[disabled]:opacity-40');
  });

  it('closes an open uncontrolled PopoverMenu when disabled becomes true', async () => {
    const user = userEvent.setup();
    const onOpenChange = vi.fn();

    const { rerender } = render(
      <PopoverMenu
        ariaLabel="禁用关闭测试"
        onOpenChange={onOpenChange}
        trigger={<button type="button">操作菜单</button>}
      >
        <PopoverMenuItem>执行操作</PopoverMenuItem>
      </PopoverMenu>
    );

    await user.click(screen.getByRole('button', { name: '操作菜单' }));
    expect(screen.getByRole('menu', { name: '禁用关闭测试' })).toBeInTheDocument();

    rerender(
      <PopoverMenu
        ariaLabel="禁用关闭测试"
        disabled
        onOpenChange={onOpenChange}
        trigger={<button type="button">操作菜单</button>}
      >
        <PopoverMenuItem>执行操作</PopoverMenuItem>
      </PopoverMenu>
    );

    await waitFor(() => {
      expect(screen.queryByRole('menu', { name: '禁用关闭测试' })).not.toBeInTheDocument();
    });
    expect(onOpenChange).toHaveBeenLastCalledWith(false);
  });
});
