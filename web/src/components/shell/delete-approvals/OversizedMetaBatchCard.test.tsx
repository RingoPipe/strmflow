import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeApproval } from '../../../test/fixtures';
import { OversizedMetaBatchCard } from './OversizedMetaBatchCard';

describe('OversizedMetaBatchCard', () => {
  it('handles undefined items, busy/running states, negative file sizes, and callbacks', async () => {
    const user = userEvent.setup();
    const onToggleItem = vi.fn();
    const onSetBatchAll = vi.fn();
    const onApproveSelected = vi.fn().mockResolvedValue(undefined);
    const onRejectAll = vi.fn().mockResolvedValue(undefined);
    const onMute = vi.fn().mockResolvedValue(undefined);

    const emptyBatch = makeApproval({
      id: 'meta-empty',
      kind: 'oversized_meta',
      task_name: 'EmptyMeta',
      reason: '无条目批次',
      oversized_meta_items: undefined,
    });

    const { rerender } = render(
      <OversizedMetaBatchCard
        batch={emptyBatch}
        selectedMap={{}}
        isBusy={false}
        batchRunning={false}
        batchLocked={false}
        onToggleItem={onToggleItem}
        onSetBatchAll={onSetBatchAll}
        onApproveSelected={onApproveSelected}
        onRejectAll={onRejectAll}
        onMute={onMute}
      />
    );

    expect(screen.getByText('EmptyMeta')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '拉取所选 (0)' })).toBeDisabled();
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '全部忽略' }));
    expect(onRejectAll).toHaveBeenCalledWith(emptyBatch);

    await user.click(screen.getByRole('button', { name: '不再提醒' }));
    expect(onMute).toHaveBeenCalledWith(emptyBatch);

    const populatedBatch = makeApproval({
      id: 'meta-1',
      kind: 'oversized_meta',
      task_name: 'AnimeMeta',
      reason: '发现 1 个超大元数据',
      oversized_meta_items: [
        {
          item_key: 'k-1',
          rel_path: 'Show/ep1.mka',
          dst_path: '/strm/Show/ep1.mka',
          file_size: -10,
          limit_mb: 100,
        },
      ],
    });

    rerender(
      <OversizedMetaBatchCard
        batch={populatedBatch}
        selectedMap={{ 'k-1': true }}
        isBusy
        batchRunning={false}
        batchLocked
        onToggleItem={onToggleItem}
        onSetBatchAll={onSetBatchAll}
        onApproveSelected={onApproveSelected}
        onRejectAll={onRejectAll}
        onMute={onMute}
      />
    );

    expect(screen.getByText(/已选 1 项 · 0 B/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '提交中...' })).toBeDisabled();

    rerender(
      <OversizedMetaBatchCard
        batch={populatedBatch}
        selectedMap={{ 'k-1': true }}
        isBusy={false}
        batchRunning
        batchLocked
        onToggleItem={onToggleItem}
        onSetBatchAll={onSetBatchAll}
        onApproveSelected={onApproveSelected}
        onRejectAll={onRejectAll}
        onMute={onMute}
      />
    );

    expect(screen.getByText('后台执行中')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '后台执行中...' })).toBeDisabled();

    const partialBatch = makeApproval({
      id: 'meta-partial',
      kind: 'oversized_meta',
      task_name: 'PartialMeta',
      reason: '发现 2 个超大元数据',
      oversized_meta_items: [
        {
          item_key: 'k-1',
          rel_path: 'Show/ep1.mka',
          dst_path: '/strm/Show/ep1.mka',
          file_size: 1024 * 1024,
          limit_mb: 100,
        },
        {
          item_key: 'k-2',
          rel_path: 'Show/ep2.mka',
          dst_path: '/strm/Show/ep2.mka',
          file_size: 2 * 1024 * 1024,
          limit_mb: 100,
        },
      ],
    });

    rerender(
      <OversizedMetaBatchCard
        batch={partialBatch}
        selectedMap={{ 'k-1': true }}
        isBusy={false}
        batchRunning={false}
        batchLocked={false}
        onToggleItem={onToggleItem}
        onSetBatchAll={onSetBatchAll}
        onApproveSelected={onApproveSelected}
        onRejectAll={onRejectAll}
        onMute={onMute}
      />
    );

    const selectAllCheckbox = screen.getByLabelText('全选 (2 项)') as HTMLInputElement;
    expect(selectAllCheckbox.checked).toBe(false);
    expect(selectAllCheckbox.indeterminate).toBe(true);
    expect(screen.getByText(/已选 1 项 · 1\.0 MB/)).toHaveAttribute('aria-live', 'polite');
  });
});
