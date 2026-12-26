import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeApproval } from '../../../test/fixtures';
import { DeleteCircuitBreakerBatchCard } from './DeleteCircuitBreakerBatchCard';

describe('DeleteCircuitBreakerBatchCard', () => {
  it('renders badges, running/busy button states, empty-paths omission, and action callbacks', async () => {
    const user = userEvent.setup();
    const onApprove = vi.fn().mockResolvedValue(undefined);
    const onReject = vi.fn().mockResolvedValue(undefined);

    const batch = makeApproval({
      id: 'cb-1',
      task_name: 'Emby Webhook 同步',
      reason: 'Emby Webhook 触发删除保护',
      delete_folder_paths: [],
      delete_strm_paths: [],
      delete_meta_paths: [],
    });

    const { rerender } = render(
      <DeleteCircuitBreakerBatchCard
        batch={batch}
        showKindBadge
        isBusy={false}
        batchRunning={false}
        batchLocked={false}
        onApprove={onApprove}
        onReject={onReject}
      />
    );

    expect(screen.getByText('熔断删除')).toBeInTheDocument();
    expect(screen.getByText('Emby Webhook')).toBeInTheDocument();
    expect(screen.getByText('Emby Webhook 触发删除保护')).toBeInTheDocument();
    expect(screen.queryByText(/本次待删路径/)).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '放行执行' }));
    expect(onApprove).toHaveBeenCalledWith(batch);

    await user.click(screen.getByRole('button', { name: '忽略' }));
    expect(onReject).toHaveBeenCalledWith(batch);

    rerender(
      <DeleteCircuitBreakerBatchCard
        batch={batch}
        showKindBadge={false}
        isBusy={false}
        batchRunning
        batchLocked
        onApprove={onApprove}
        onReject={onReject}
      />
    );

    expect(screen.queryByText('熔断删除')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '后台执行中...' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '忽略' })).toBeDisabled();

    rerender(
      <DeleteCircuitBreakerBatchCard
        batch={batch}
        showKindBadge={false}
        isBusy
        batchRunning={false}
        batchLocked
        onApprove={onApprove}
        onReject={onReject}
      />
    );
    expect(screen.getByRole('button', { name: '执行中...' })).toBeDisabled();
  });
});
