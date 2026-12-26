import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makePool } from '../../../test/fixtures';
import { PoolDeleteModal } from './PoolDeleteModal';

function renderModal(overrides: Partial<React.ComponentProps<typeof PoolDeleteModal>> = {}) {
  const pool = makePool({ id: 'pool-9', name: '动漫并发池' });
  const onIncludeLocalSasChange = vi.fn();
  const onConfirm = vi.fn().mockResolvedValue(undefined);
  const onOpenFullCleanup = vi.fn();
  const onClose = vi.fn();

  const view = render(
    <PoolDeleteModal
      pool={pool}
      includeLocalSas={false}
      busy={false}
      onIncludeLocalSasChange={onIncludeLocalSasChange}
      onConfirm={onConfirm}
      onOpenFullCleanup={onOpenFullCleanup}
      onClose={onClose}
      {...overrides}
    />
  );

  return { ...view, pool, onIncludeLocalSasChange, onConfirm, onOpenFullCleanup, onClose };
}

describe('PoolDeleteModal', () => {
  it('renders dialog semantics, switches deletion scope radios, and confirms deletion', async () => {
    const user = userEvent.setup();
    const { onIncludeLocalSasChange, onConfirm, rerender, pool, onOpenFullCleanup, onClose } =
      renderModal();

    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByRole('heading', { name: '删除号池 · 动漫并发池' })).toBeInTheDocument();

    const radios = screen.getAllByRole('radio');
    expect(radios).toHaveLength(2);
    expect(radios[0]).toBeChecked();
    expect(radios[1]).not.toBeChecked();

    await user.click(radios[1]);
    expect(onIncludeLocalSasChange).toHaveBeenCalledWith(true);

    rerender(
      <PoolDeleteModal
        pool={pool}
        includeLocalSas={true}
        busy={false}
        onIncludeLocalSasChange={onIncludeLocalSasChange}
        onConfirm={onConfirm}
        onOpenFullCleanup={onOpenFullCleanup}
        onClose={onClose}
      />
    );
    expect(screen.getAllByRole('radio')[1]).toBeChecked();

    await user.click(screen.getAllByRole('radio')[0]);
    expect(onIncludeLocalSasChange).toHaveBeenCalledWith(false);

    await user.click(screen.getByRole('button', { name: '确认删除号池' }));
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('closes and triggers full cleanup workflow when clicking 打开云端与本地清理', async () => {
    const user = userEvent.setup();
    const { pool, onClose, onOpenFullCleanup } = renderModal();

    await user.click(screen.getByRole('button', { name: /打开云端与本地清理/ }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onOpenFullCleanup).toHaveBeenCalledWith(pool);
  });

  it('closes on cancel button, close icon, and Escape when idle', async () => {
    const user = userEvent.setup();
    const { onClose } = renderModal();

    await user.click(screen.getByRole('button', { name: '取消' }));
    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(3);
  });

  it('disables actions and blocks closing while busy', async () => {
    const user = userEvent.setup();
    const { onClose, onConfirm } = renderModal({ busy: true });

    const cancelBtn = screen.getByRole('button', { name: '取消' });
    const confirmBtn = screen.getByRole('button', { name: '确认删除号池' });
    const fullCleanupBtn = screen.getByRole('button', { name: /打开云端与本地清理/ });
    expect(cancelBtn).toBeDisabled();
    expect(confirmBtn).toBeDisabled();
    expect(confirmBtn).toHaveAttribute('aria-busy', 'true');
    expect(fullCleanupBtn).toBeDisabled();

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it('wraps deletion scope radios in a semantic fieldset/legend and passes axe', async () => {
    renderModal();

    const scopeGroup = screen.getByRole('group', { name: /选择本地账号处理方式/ });
    expect(scopeGroup.tagName).toBe('FIELDSET');

    const results = await axe.run(screen.getByRole('dialog'), {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
