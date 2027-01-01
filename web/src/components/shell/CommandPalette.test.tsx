import { useRef, useState } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { CommandPalette } from './CommandPalette';

describe('CommandPalette', () => {
  it('filters commands, wires combobox ARIA and scrollIntoView, switches themes, and opens approvals', async () => {
    const user = userEvent.setup();
    const onOpenChange = vi.fn();
    const onNavigate = vi.fn();
    const onSelectTheme = vi.fn();
    const onOpenApprovalsModal = vi.fn();
    const scrollIntoViewMock = vi.fn();
    const originalScrollIntoView = HTMLElement.prototype.scrollIntoView;
    HTMLElement.prototype.scrollIntoView = scrollIntoViewMock;

    try {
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

      const input = screen.getByRole('combobox', { name: '搜索命令' });
      const listbox = screen.getByRole('listbox', { name: '命令结果列表' });
      const options = screen.getAllByRole('option');
      const statusRegion = screen.getByRole('status');

      expect(input).toHaveFocus();
      expect(input).toHaveAttribute('aria-autocomplete', 'list');
      expect(input).toHaveAttribute('aria-expanded', 'true');
      expect(input).toHaveAttribute('aria-controls', listbox.id);
      expect(input).toHaveAttribute('aria-activedescendant', options[0].id);
      expect(listbox.id).not.toBe('');
      expect(statusRegion).toHaveAttribute('aria-live', 'polite');
      expect(statusRegion).toHaveAttribute('aria-atomic', 'true');
      expect(statusRegion).toHaveTextContent('');
      for (const option of options) {
        expect(option).toHaveAttribute('tabindex', '-1');
        expect(option.id).not.toBe('');
      }

      expect(screen.getByText('当前')).toBeInTheDocument();
      expect(screen.getByText('使用中')).toBeInTheDocument();

      scrollIntoViewMock.mockClear();
      await user.keyboard('{ArrowDown}');
      expect(input).toHaveAttribute('aria-activedescendant', options[1].id);
      expect(options[1]).toHaveAttribute('aria-selected', 'true');
      expect(scrollIntoViewMock).toHaveBeenCalledWith({ block: 'nearest' });

      await user.keyboard('{ArrowUp}');
      expect(input).toHaveAttribute('aria-activedescendant', options[0].id);
      expect(options[0]).toHaveAttribute('aria-selected', 'true');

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
      expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
      expect(input).toHaveAttribute('aria-expanded', 'false');
      expect(input).not.toHaveAttribute('aria-controls');
      expect(input).not.toHaveAttribute('aria-activedescendant');
      expect(statusRegion).toHaveTextContent('未找到匹配的模块或命令');
      await user.keyboard('{ArrowDown}{ArrowUp}{Enter}');
    } finally {
      HTMLElement.prototype.scrollIntoView = originalScrollIntoView;
    }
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

  it('restores focus to trigger on Escape and skips return focus when opening approvals modal', async () => {
    const user = userEvent.setup();

    function PaletteHarness() {
      const [open, setOpen] = useState(false);
      const [approvalsOpen, setApprovalsOpen] = useState(false);
      const triggerRef = useRef<HTMLButtonElement>(null);
      const secondaryModalBtnRef = useRef<HTMLButtonElement>(null);

      return (
        <div>
          <button ref={triggerRef} type="button" onClick={() => setOpen(true)}>
            打开命令面板
          </button>
          <button type="button" onClick={() => setOpen(true)}>
            快捷键打开
          </button>
          <CommandPalette
            open={open}
            onOpenChange={setOpen}
            activeTab="dashboard"
            theme="fog-light"
            approvalCount={2}
            onNavigate={vi.fn()}
            onSelectTheme={vi.fn()}
            onOpenApprovalsModal={() => {
              setApprovalsOpen(true);
              queueMicrotask(() => secondaryModalBtnRef.current?.focus());
            }}
            returnFocusRef={triggerRef}
          />
          {approvalsOpen && (
            <div role="dialog" aria-label="熔断审批弹窗">
              <button ref={secondaryModalBtnRef} type="button">
                关闭审批弹窗
              </button>
            </div>
          )}
        </div>
      );
    }

    render(<PaletteHarness />);

    const trigger = screen.getByRole('button', { name: '打开命令面板' });
    await user.click(trigger);
    expect(screen.getByRole('combobox', { name: '搜索命令' })).toHaveFocus();

    await user.keyboard('{Escape}');
    expect(trigger).toHaveFocus();

    const secondaryBtn = screen.getByRole('button', { name: '快捷键打开' });
    secondaryBtn.focus();
    secondaryBtn.blur();
    expect(document.activeElement).toBe(document.body);
    fireEvent.click(secondaryBtn);
    expect(await screen.findByRole('combobox', { name: '搜索命令' })).toHaveFocus();

    await user.keyboard('{Escape}');
    expect(trigger).toHaveFocus();

    await user.click(trigger);
    const input = screen.getByRole('combobox', { name: '搜索命令' });
    await user.type(input, '熔断');
    await user.keyboard('{Enter}');

    const secondaryCloseBtn = screen.getByRole('button', { name: '关闭审批弹窗' });
    expect(secondaryCloseBtn).toHaveFocus();
    expect(trigger).not.toHaveFocus();
  });

  it('passes axe-core checks in both populated and empty result states', async () => {
    const user = userEvent.setup();
    render(
      <CommandPalette
        open
        onOpenChange={vi.fn()}
        activeTab="dashboard"
        theme="fog-light"
        approvalCount={1}
        onNavigate={vi.fn()}
        onSelectTheme={vi.fn()}
        onOpenApprovalsModal={vi.fn()}
      />
    );

    const dialog = screen.getByRole('dialog');
    const populatedResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(populatedResults.violations).toEqual([]);

    const input = screen.getByRole('combobox', { name: '搜索命令' });
    await user.type(input, '无匹配结果xyz');
    expect(screen.getByRole('status')).toHaveTextContent('未找到匹配的模块或命令');

    const emptyResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(emptyResults.violations).toEqual([]);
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

  it('includes a follow-system theme command and highlights it when themeMode is system', async () => {
    const user = userEvent.setup();
    const onSelectSystemTheme = vi.fn();
    render(
      <CommandPalette
        open
        onOpenChange={vi.fn()}
        activeTab="dashboard"
        theme="fog-light"
        themeMode="system"
        approvalCount={0}
        onNavigate={vi.fn()}
        onSelectTheme={vi.fn()}
        onSelectSystemTheme={onSelectSystemTheme}
        onOpenApprovalsModal={vi.fn()}
      />
    );

    const input = screen.getByRole('combobox', { name: '搜索命令' });
    await user.type(input, '跟随系统');
    const systemOption = screen.getByRole('option', {
      name: /切换主题：跟随系统（自动日间\/夜间）/,
    });
    expect(systemOption).toHaveTextContent('使用中');
    await user.click(systemOption);
    expect(onSelectSystemTheme).toHaveBeenCalledTimes(1);
  });

  it('ignores Enter during IME composition and announces filtered match count in live region', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();
    const onOpenChange = vi.fn();

    render(
      <CommandPalette
        open
        onOpenChange={onOpenChange}
        activeTab="dashboard"
        theme="fog-light"
        approvalCount={0}
        onNavigate={onNavigate}
        onSelectTheme={vi.fn()}
        onOpenApprovalsModal={vi.fn()}
      />
    );

    const dialog = screen.getByRole('dialog');
    expect(dialog.querySelector('kbd')).toHaveAttribute('aria-hidden', 'true');

    const input = screen.getByRole('combobox', { name: '搜索命令' });
    await user.type(input, '同步任务');
    expect(screen.getByRole('status')).toHaveTextContent('已找到 1 个匹配命令');

    fireEvent.keyDown(input, { key: 'Enter', isComposing: true });
    fireEvent.keyDown(input, { key: 'Process' });
    expect(onNavigate).not.toHaveBeenCalled();
    expect(onOpenChange).not.toHaveBeenCalled();
  });

  it('falls back to returnFocusRef when previously focused element becomes disabled before closing', async () => {
    const user = userEvent.setup();

    function DisabledFocusHarness() {
      const [open, setOpen] = useState(false);
      const [disablePrev, setDisablePrev] = useState(false);
      const fallbackRef = useRef<HTMLButtonElement>(null);

      return (
        <div>
          <button ref={fallbackRef} type="button">
            回退按钮
          </button>
          <button
            type="button"
            disabled={disablePrev}
            onClick={() => {
              setOpen(true);
              setDisablePrev(true);
            }}
          >
            将被禁用的按钮
          </button>
          <CommandPalette
            open={open}
            onOpenChange={setOpen}
            activeTab="dashboard"
            theme="fog-light"
            approvalCount={0}
            onNavigate={vi.fn()}
            onSelectTheme={vi.fn()}
            onOpenApprovalsModal={vi.fn()}
            returnFocusRef={fallbackRef}
          />
        </div>
      );
    }

    render(<DisabledFocusHarness />);

    await user.click(screen.getByRole('button', { name: '将被禁用的按钮' }));
    expect(await screen.findByRole('combobox', { name: '搜索命令' })).toHaveFocus();

    await user.keyboard('{Escape}');
    expect(screen.getByRole('button', { name: '回退按钮' })).toHaveFocus();
  });
});
