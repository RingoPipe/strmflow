import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { DeleteApprovalsFooter } from './DeleteApprovalsFooter';

describe('DeleteApprovalsFooter', () => {
  it('renders copy variants, toggles 全部忽略 visibility, and enforces busy/running disabled states', async () => {
    const user = userEvent.setup();
    const onRejectAll = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();

    const { rerender } = render(
      <DeleteApprovalsFooter
        hasOversized={false}
        canRejectAll={false}
        isBusy={false}
        hasAnyRunningApproval={false}
        onRejectAll={onRejectAll}
        onClose={onClose}
      />
    );

    expect(screen.getByText(/仅在净删除量触发保护阈值时挂起/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '全部忽略' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '关闭' }));
    expect(onClose).toHaveBeenCalledTimes(1);

    rerender(
      <DeleteApprovalsFooter
        hasOversized
        canRejectAll
        isBusy={false}
        hasAnyRunningApproval={false}
        onRejectAll={onRejectAll}
        onClose={onClose}
      />
    );

    expect(screen.getByText(/超大元数据支持逐项勾选流式拉取/)).toBeInTheDocument();
    const rejectAllBtn = screen.getByRole('button', { name: '全部忽略' });
    expect(rejectAllBtn).toBeEnabled();
    await user.click(rejectAllBtn);
    expect(onRejectAll).toHaveBeenCalledTimes(1);

    rerender(
      <DeleteApprovalsFooter
        hasOversized
        canRejectAll
        isBusy={false}
        hasAnyRunningApproval
        onRejectAll={onRejectAll}
        onClose={onClose}
      />
    );
    expect(screen.getByRole('button', { name: '全部忽略' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '关闭' })).toBeEnabled();

    rerender(
      <DeleteApprovalsFooter
        hasOversized
        canRejectAll
        isBusy
        hasAnyRunningApproval={false}
        onRejectAll={onRejectAll}
        onClose={onClose}
      />
    );
    expect(screen.getByRole('button', { name: '全部忽略' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '关闭' })).toBeDisabled();
  });
});
