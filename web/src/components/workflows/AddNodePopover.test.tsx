import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { AddNodePopover } from './AddNodePopover';
import { WORKFLOW_NODE_CATALOG } from './canvas/nodeCatalog';

describe('AddNodePopover', () => {
  it('toggles menu with ARIA attributes, lists all 4 categories, and filters by label, kind, and category', async () => {
    const user = userEvent.setup();
    const onAddNode = vi.fn();

    render(<AddNodePopover onAddNode={onAddNode} />);

    const trigger = screen.getByRole('button', { name: /添加节点/ });
    expect(trigger).toHaveAttribute('aria-haspopup', 'menu');
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    expect(trigger).not.toHaveAttribute('aria-controls');

    await user.click(trigger);

    const menu = screen.getByRole('menu', { name: '添加节点菜单' });
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
    expect(trigger).toHaveAttribute('aria-controls', menu.id);

    // All 4 category groups rendered
    expect(within(menu).getByRole('group', { name: '触发器' })).toBeInTheDocument();
    expect(within(menu).getByRole('group', { name: '流程控制' })).toBeInTheDocument();
    expect(within(menu).getByRole('group', { name: '核心同步' })).toBeInTheDocument();
    expect(within(menu).getByRole('group', { name: '联动服务' })).toBeInTheDocument();
    expect(within(menu).getAllByRole('menuitem')).toHaveLength(WORKFLOW_NODE_CATALOG.length);

    // Filter by kind
    const searchInput = screen.getByLabelText('搜索节点');
    await user.type(searchInput, 'http_request');
    const itemsByKind = within(menu).getAllByRole('menuitem');
    expect(itemsByKind).toHaveLength(1);
    expect(itemsByKind[0]).toHaveTextContent('自定义 HTTP 请求');

    // Filter by categoryLabel
    await user.clear(searchInput);
    await user.type(searchInput, '触发器');
    expect(within(menu).getAllByRole('menuitem')).toHaveLength(4);

    // Filter with no matches shows empty state
    await user.clear(searchInput);
    await user.type(searchInput, 'nonexistent_node_xyz');
    expect(within(menu).queryAllByRole('menuitem')).toHaveLength(0);
    expect(within(menu).getByText('未找到匹配的节点')).toBeInTheDocument();
  });

  it('calls onAddNode, clears search query, closes menu, and restores focus to trigger when a node item is selected', async () => {
    const user = userEvent.setup();
    const onAddNode = vi.fn();

    render(<AddNodePopover onAddNode={onAddNode} />);

    const trigger = screen.getByRole('button', { name: /添加节点/ });
    await user.click(trigger);
    await user.type(screen.getByLabelText('搜索节点'), 'Cron');
    await user.click(screen.getByRole('menuitem', { name: /定时触发/ }));

    expect(onAddNode).toHaveBeenCalledWith('trigger_cron');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    await waitFor(() => {
      expect(trigger).toHaveFocus();
    });

    // Reopening starts with empty query
    await user.click(trigger);
    expect(screen.getByLabelText('搜索节点')).toHaveValue('');
  });

  it('supports keyboard navigation (ArrowDown/Up/Right/Left/Home/End) and Escape dismissal', async () => {
    const user = userEvent.setup();
    render(<AddNodePopover onAddNode={vi.fn()} />);

    const trigger = screen.getByRole('button', { name: /添加节点/ });
    await user.click(trigger);

    const menu = screen.getByRole('menu', { name: '添加节点菜单' });
    const searchInput = screen.getByLabelText('搜索节点');
    const items = within(menu).getAllByRole('menuitem');

    searchInput.focus();
    fireEvent.keyDown(menu, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(items[0]);

    // ArrowRight moves to next item (index 1)
    fireEvent.keyDown(menu, { key: 'ArrowRight' });
    expect(document.activeElement).toBe(items[1]);

    // ArrowLeft moves back to index 0
    fireEvent.keyDown(menu, { key: 'ArrowLeft' });
    expect(document.activeElement).toBe(items[0]);

    // ArrowDown moves down 2 columns (index 2)
    fireEvent.keyDown(menu, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(items[2]);

    // ArrowUp moves back up 2 columns (index 0)
    fireEvent.keyDown(menu, { key: 'ArrowUp' });
    expect(document.activeElement).toBe(items[0]);

    // ArrowUp from index 0 returns focus to search input
    fireEvent.keyDown(menu, { key: 'ArrowUp' });
    expect(document.activeElement).toBe(searchInput);

    // Move to item then test End and Home
    fireEvent.keyDown(menu, { key: 'ArrowDown' });
    fireEvent.keyDown(menu, { key: 'End' });
    expect(document.activeElement).toBe(items[items.length - 1]);

    fireEvent.keyDown(menu, { key: 'Home' });
    expect(document.activeElement).toBe(items[0]);

    // Escape closes the menu and restores focus to trigger
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    await waitFor(() => {
      expect(trigger).toHaveFocus();
    });
  });

  it('navigates across the 3-item control group with ArrowDown/ArrowUp without skipping items and passes axe', async () => {
    const user = userEvent.setup();
    const { container } = render(<AddNodePopover onAddNode={vi.fn()} />);

    await user.click(screen.getByRole('button', { name: /添加节点/ }));

    const menu = screen.getByRole('menu', { name: '添加节点菜单' });
    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    const delayItem = within(menu).getByRole('menuitem', { name: /延时等待/ });
    const mergeItem = within(menu).getByRole('menuitem', { name: /多路汇合/ });
    const pullTreeItem = within(menu).getByRole('menuitem', { name: /全量拉取目录树/ });
    const incrementalItem = within(menu).getByRole('menuitem', { name: /网盘增量同步/ });
    const conditionItem = within(menu).getByRole('menuitem', { name: /条件分支/ });

    // From right column of row 0 in control group (delay), ArrowDown clamps to row 1 col 0 (merge)
    delayItem.focus();
    fireEvent.keyDown(menu, { key: 'ArrowDown' });
    expect(mergeItem).toHaveFocus();

    // From merge (row 1 col 0 of control), ArrowDown lands on first item of core group (pullTree)
    fireEvent.keyDown(menu, { key: 'ArrowDown' });
    expect(pullTreeItem).toHaveFocus();

    // From right column of core row 0 (incremental), ArrowUp clamps back to merge
    incrementalItem.focus();
    fireEvent.keyDown(menu, { key: 'ArrowUp' });
    expect(mergeItem).toHaveFocus();

    // From merge, ArrowUp moves to condition (row 0 col 0 of control)
    fireEvent.keyDown(menu, { key: 'ArrowUp' });
    expect(conditionItem).toHaveFocus();
  });

  it('dismisses popover on outside pointerdown and aligns left when near left viewport edge', async () => {
    const user = userEvent.setup();
    render(
      <div>
        <AddNodePopover onAddNode={vi.fn()} />
        <button type="button">Outside Button</button>
      </div>
    );

    const trigger = screen.getByRole('button', { name: /添加节点/ });
    vi.spyOn(trigger, 'getBoundingClientRect').mockReturnValue({
      x: 10,
      y: 10,
      left: 10,
      top: 10,
      right: 120,
      bottom: 42,
      width: 110,
      height: 32,
      toJSON: () => ({}),
    });

    await user.click(trigger);
    const menu = screen.getByRole('menu', { name: '添加节点菜单' });
    expect(menu.parentElement?.className).toContain('left-0');

    // Outside pointerdown closes menu
    const outsideBtn = screen.getByRole('button', { name: 'Outside Button' });
    fireEvent.pointerDown(outsideBtn);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();

    // Outside focusin also closes menu
    await user.click(trigger);
    expect(screen.getByRole('menu', { name: '添加节点菜单' })).toBeInTheDocument();
    fireEvent.focusIn(outsideBtn);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('dismisses on wrapper blur to outside target and cancels pending focus rAF on unmount', async () => {
    const cancelSpy = vi.spyOn(window, 'cancelAnimationFrame');
    try {
      const user = userEvent.setup();
      const { unmount } = render(
        <div>
          <AddNodePopover onAddNode={vi.fn()} />
          <button type="button">External Target</button>
        </div>
      );

      const trigger = screen.getByRole('button', { name: /添加节点/ });
      const external = screen.getByRole('button', { name: 'External Target' });

      await user.click(trigger);
      const searchInput = screen.getByLabelText('搜索节点');
      fireEvent.blur(searchInput, { relatedTarget: external });
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();

      await user.click(trigger);
      expect(screen.getByRole('menu', { name: '添加节点菜单' })).toBeInTheDocument();
      unmount();
      expect(cancelSpy).toHaveBeenCalled();
    } finally {
      cancelSpy.mockRestore();
    }
  });
});
