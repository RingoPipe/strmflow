import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { MediaMigrationBatchCard } from './MediaMigrationBatchCard';
import type { PendingApprovalBatch } from '../../../types/tasks';

const BATCH: PendingApprovalBatch = {
  id: 'batch-1',
  kind: 'media_migration',
  task_id: 't1',
  task_name: '归档规则: 追新完结',
  created_at: '2026-12-23T00:00:00Z',
  reason: '命中 2 项可迁移媒体',
  delete_strm_paths: [],
  delete_folder_paths: [],
  media_migration_items: [
    {
      item_key: 'season:f1:1',
      rule_id: 'r1',
      rule_name: '追新完结',
      src_task_id: 't1',
      dst_task_id: 't2',
      dst_subpath: '',
      folder_id: 'f1',
      title: '芙莉莲 · Season 1',
      granularity: 'season',
      season_number: 1,
      season_folder_id: 'sf1',
      season_folder_name: 'Season 1',
      summary: 'Season 1 完结',
      conflict_policy: 'skip_existing',
      refresh_emby: true,
      refresh_rclone: true,
    },
  ],
};

describe('MediaMigrationBatchCard', () => {
  it('toggles selection, approves selected items, and supports rejecting batch', () => {
    const onToggleItem = vi.fn();
    const onSetBatchAll = vi.fn();
    const onApproveSelected = vi.fn();
    const onReject = vi.fn();

    render(
      <MediaMigrationBatchCard
        batch={BATCH}
        selectedMap={{}}
        isBusy={false}
        batchRunning={false}
        batchLocked={false}
        onToggleItem={onToggleItem}
        onSetBatchAll={onSetBatchAll}
        onApproveSelected={onApproveSelected}
        onReject={onReject}
      />
    );

    expect(screen.getByText('芙莉莲 · Season 1')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('checkbox'));
    expect(onToggleItem).toHaveBeenCalledWith('batch-1', 'season:f1:1');

    fireEvent.click(screen.getByText(/放行迁移/));
    expect(onApproveSelected).toHaveBeenCalledWith(BATCH, ['season:f1:1']);

    fireEvent.click(screen.getByText('忽略本批'));
    expect(onReject).toHaveBeenCalledWith(BATCH);
  });

  it('handles partial selection, select-all toggle, busy/running spinner, and empty items', () => {
    const onToggleItem = vi.fn();
    const onSetBatchAll = vi.fn();
    const onApproveSelected = vi.fn();
    const onReject = vi.fn();

    const { rerender } = render(
      <MediaMigrationBatchCard
        batch={BATCH}
        selectedMap={{ 'season:f1:1': false }}
        isBusy={false}
        batchRunning={false}
        batchLocked={false}
        onToggleItem={onToggleItem}
        onSetBatchAll={onSetBatchAll}
        onApproveSelected={onApproveSelected}
        onReject={onReject}
      />
    );

    const selectAllBtn = screen.getByRole('button', { name: /全选 \(0\/1\)/ });
    expect(selectAllBtn).toBeEnabled();
    expect(screen.getByRole('button', { name: /放行迁移 \(0\)/ })).toBeDisabled();

    fireEvent.click(selectAllBtn);
    expect(onSetBatchAll).toHaveBeenCalledWith('batch-1', ['season:f1:1'], true);

    rerender(
      <MediaMigrationBatchCard
        batch={BATCH}
        selectedMap={{}}
        isBusy
        batchRunning
        batchLocked
        onToggleItem={onToggleItem}
        onSetBatchAll={onSetBatchAll}
        onApproveSelected={onApproveSelected}
        onReject={onReject}
      />
    );

    expect(screen.getByRole('button', { name: /迁移执行中/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: '忽略本批' })).toBeDisabled();
    expect(screen.getByRole('checkbox')).toBeDisabled();

    const emptyBatch: PendingApprovalBatch = {
      ...BATCH,
      media_migration_items: undefined,
    };
    rerender(
      <MediaMigrationBatchCard
        batch={emptyBatch}
        selectedMap={{}}
        isBusy={false}
        batchRunning={false}
        batchLocked={false}
        onToggleItem={onToggleItem}
        onSetBatchAll={onSetBatchAll}
        onApproveSelected={onApproveSelected}
        onReject={onReject}
      />
    );

    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /全选/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /放行迁移 \(0\)/ })).toBeDisabled();
  });
});
