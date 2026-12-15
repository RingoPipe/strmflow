import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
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
    expect(screen.getByRole('button', { name: '创建' })).toBeDisabled();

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

  it('disables actions while busy', () => {
    render(
      <MkdirModal
        name="Movies"
        busy={true}
        onNameChange={vi.fn()}
        onSubmit={vi.fn()}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByRole('button', { name: '取消' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '创建' })).toBeDisabled();
  });
});
