import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { MkdirModal } from './MkdirModal';

describe('MkdirModal', () => {
  it('gates submit on non-empty name and forwards input, submit, and cancel actions', async () => {
    const user = userEvent.setup();
    const onNameChange = vi.fn();
    const onSubmit = vi.fn((e: React.FormEvent) => e.preventDefault());
    const onClose = vi.fn();

    const { rerender } = render(
      <MkdirModal
        name="   "
        busy={false}
        onNameChange={onNameChange}
        onSubmit={onSubmit}
        onClose={onClose}
      />
    );

    expect(screen.getByText('新建文件夹')).toBeInTheDocument();
    const createBtnInitial = screen.getByRole('button', { name: '创建' });
    expect(createBtnInitial).toBeEnabled();

    // Submitting whitespace-only name surfaces inline validation without calling onSubmit
    await user.click(createBtnInitial);
    expect(onSubmit).not.toHaveBeenCalled();
    expect(screen.getByRole('alert')).toHaveTextContent('请输入文件夹名称');
    expect(screen.getByPlaceholderText('输入名称')).toHaveAttribute('aria-invalid', 'true');

    await user.type(screen.getByPlaceholderText('输入名称'), 'Season 1');
    expect(onNameChange).toHaveBeenCalled();

    rerender(
      <MkdirModal
        name="Season 1"
        busy={false}
        onNameChange={onNameChange}
        onSubmit={onSubmit}
        onClose={onClose}
      />
    );

    const createBtn = screen.getByRole('button', { name: '创建' });
    expect(createBtn).toBeEnabled();
    await user.click(createBtn);
    expect(onSubmit).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('disables actions while busy', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <ConfirmProvider>
        <MkdirModal
          name="Movies"
          busy={true}
          onNameChange={vi.fn()}
          onSubmit={vi.fn()}
          onClose={onClose}
        />
      </ConfirmProvider>
    );

    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '取消' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '创建' })).toBeDisabled();

    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();
  });

  it('closes immediately when blank and confirms dirty close while preserving input and error on continue', async () => {
    const user = userEvent.setup();
    const onCloseClean = vi.fn();

    const { unmount } = render(
      <ConfirmProvider>
        <MkdirModal
          name="   "
          busy={false}
          onNameChange={vi.fn()}
          onSubmit={vi.fn()}
          onClose={onCloseClean}
        />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.queryByRole('heading', { name: '放弃未保存的修改？' })).not.toBeInTheDocument();
    expect(onCloseClean).toHaveBeenCalledTimes(1);
    unmount();

    const onCloseDirty = vi.fn();
    render(
      <ConfirmProvider>
        <MkdirModal
          name="Season 1"
          busy={false}
          error="目录已存在"
          onNameChange={vi.fn()}
          onSubmit={vi.fn()}
          onClose={onCloseDirty}
        />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onCloseDirty).not.toHaveBeenCalled();
    expect(screen.getByPlaceholderText('输入名称')).toHaveValue('Season 1');
    expect(screen.getByText('目录已存在')).toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(onCloseDirty).toHaveBeenCalledTimes(1);
  });

  it('clears inline validation error on CJK input and passes axe-core', async () => {
    const user = userEvent.setup();
    const onNameChange = vi.fn();
    const onSubmit = vi.fn((e: React.FormEvent) => e.preventDefault());

    const { rerender } = render(
      <MkdirModal
        name=""
        busy={false}
        onNameChange={onNameChange}
        onSubmit={onSubmit}
        onClose={vi.fn()}
      />
    );

    const dialog = screen.getByRole('dialog');
    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    const input = screen.getByPlaceholderText('输入名称');
    await user.click(screen.getByRole('button', { name: '创建' }));
    expect(input).toHaveAttribute('aria-invalid', 'true');

    await user.type(input, '第01季（中文）');
    expect(input).not.toHaveAttribute('aria-invalid', 'true');

    rerender(
      <MkdirModal
        name="第01季（中文）"
        busy={false}
        onNameChange={onNameChange}
        onSubmit={onSubmit}
        onClose={vi.fn()}
      />
    );
    await user.click(screen.getByRole('button', { name: '创建' }));
    expect(onSubmit).toHaveBeenCalledTimes(1);
  });
});
