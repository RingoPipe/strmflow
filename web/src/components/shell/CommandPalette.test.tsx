import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { CommandPalette } from './CommandPalette';

describe('CommandPalette', () => {
  it('filters commands, navigates via keyboard and mouse, switches themes, and opens approvals', async () => {
    const user = userEvent.setup();
    const onOpenChange = vi.fn();
    const onNavigate = vi.fn();
    const onSelectTheme = vi.fn();
    const onOpenApprovalsModal = vi.fn();

    render(
      <CommandPalette
        open
        onOpenChange={onOpenChange}
        activeTab="dashboard"
        theme="fog-light"
        approvalCount={3}
        onNavigate={onNavigate}
        onSelectTheme={onSelectTheme}
        onOpenApprovalsModal={onOpenApprovalsModal}
      />
    );

    const input = screen.getByRole('textbox', { name: '搜索命令' });
    expect(input).toHaveFocus();
    expect(screen.getByText('当前')).toBeInTheDocument();
    expect(screen.getByText('使用中')).toBeInTheDocument();

    await user.keyboard('{ArrowDown}{ArrowUp}');
    await user.type(input, '同步任务');
    await user.keyboard('{Enter}');
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(onNavigate).toHaveBeenCalledWith('tasks');

    await user.clear(input);
    await user.type(input, '深邃炭');
    const darkOption = screen.getByRole('option', { name: /切换主题：深邃炭/ });
    await user.hover(darkOption);
    await user.click(darkOption);
    expect(onSelectTheme).toHaveBeenCalledWith('carbon-dark');

    await user.clear(input);
    await user.type(input, '熔断');
    await user.click(screen.getByRole('option', { name: /查看防炸库熔断审批 \(3\)/ }));
    expect(onOpenApprovalsModal).toHaveBeenCalledTimes(1);

    await user.clear(input);
    await user.type(input, '不存在的命令xyz');
    expect(screen.getByText('未找到匹配的模块或命令')).toBeInTheDocument();
    await user.keyboard('{ArrowDown}{ArrowUp}{Enter}');
  });

  it('omits approvals quick action when approvalCount is 0', () => {
    render(
      <CommandPalette
        open
        onOpenChange={vi.fn()}
        activeTab="tasks"
        theme="carbon-dark"
        approvalCount={0}
        onNavigate={vi.fn()}
        onSelectTheme={vi.fn()}
        onOpenApprovalsModal={vi.fn()}
      />
    );

    expect(screen.queryByText(/查看防炸库熔断审批/)).not.toBeInTheDocument();
  });

  it('centers Dialog.Content inside a pointer-events-none flex wrapper without translate-x transforms', () => {
    render(
      <CommandPalette
        open
        onOpenChange={vi.fn()}
        activeTab="dashboard"
        theme="fog-light"
        approvalCount={0}
        onNavigate={vi.fn()}
        onSelectTheme={vi.fn()}
        onOpenApprovalsModal={vi.fn()}
      />
    );

    const dialog = screen.getByRole('dialog');
    expect(dialog.className).toContain('pointer-events-auto');
    expect(dialog.className).not.toContain('-translate-x-1/2');
    expect(dialog.className).not.toContain('left-1/2');
    expect(dialog.parentElement?.className).toContain('fixed');
    expect(dialog.parentElement?.className).toContain('flex');
    expect(dialog.parentElement?.className).toContain('justify-center');
    expect(dialog.parentElement?.className).toContain('pointer-events-none');
  });
});
