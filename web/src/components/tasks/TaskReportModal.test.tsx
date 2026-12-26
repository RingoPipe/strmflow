import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { SyncExecutionStats } from '../../types/tasks';
import { makeTask } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { TaskReportModal } from './TaskReportModal';

function makeReport(overrides: Partial<SyncExecutionStats> = {}): SyncExecutionStats {
  return {
    task_id: 'task-1',
    task_name: 'Movies Sync',
    mode: 'full_tree',
    dry_run: false,
    strm_created: 12,
    strm_updated: 3,
    strm_deleted: 4,
    folders_fast_deleted: 1,
    meta_downloaded: 8,
    meta_uploaded: 2,
    meta_deleted_or_gc: 5,
    duplicate_siblings_spared: 0,
    wash_upgrades_refreshed: 0,
    circuit_breaker_triggered: false,
    pending_approval_id: null,
    duration_ms: 320,
    sample_actions: ['CREATE /data/strm/Movies/A.strm', 'DELETE /data/strm/Movies/Old.strm'],
    errors: [],
    ...overrides,
  };
}

describe('TaskReportModal', () => {
  it('renders live metrics, sample actions, and closes on Escape', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <ConfirmProvider>
        <TaskReportModal
          report={makeReport()}
          taskForReport={makeTask()}
          onClose={onClose}
          onOpenDriveDuplicates={vi.fn()}
          onRunTask={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByText('运行结果 - Movies Sync (full_tree)')).toBeInTheDocument();
    expect(screen.getByText('新建')).toBeInTheDocument();
    expect(screen.getByText('12')).toBeInTheDocument();
    expect(screen.getByText('下载元数据')).toBeInTheDocument();
    expect(screen.getByText('8')).toBeInTheDocument();
    expect(screen.queryByText('跳过重名')).not.toBeInTheDocument();
    expect(screen.getByText('CREATE /data/strm/Movies/A.strm')).toBeInTheDocument();
    expect(screen.getByText('DELETE /data/strm/Movies/Old.strm')).toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('renders dry-run title and empty state when sample_actions is empty', () => {
    render(
      <ConfirmProvider>
        <TaskReportModal
          report={makeReport({ dry_run: true, sample_actions: [] })}
          taskForReport={makeTask()}
          onClose={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
          onRunTask={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    expect(screen.getByText('运行结果 - Movies Sync (演练)')).toBeInTheDocument();
    expect(screen.getByText('无变更')).toBeInTheDocument();
  });

  it('groups duplicate conflicts and supports navigating to drive duplicates or force-generating with confirmation', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onOpenDriveDuplicates = vi.fn();
    const onRunTask = vi.fn().mockResolvedValue(undefined);
    const task = makeTask({ id: 'task-1', drive_id: 'drv-9' });

    const report = makeReport({
      duplicate_conflicts_skipped: 3,
      duplicate_conflicts: [
        {
          rel_path: 'Show/S01E01.strm',
          conflict_kind: 'duplicate_dir',
          conflict_target: '/Movies/Show',
          duplicate_count: 2,
          skipped: true,
        },
        {
          rel_path: 'Show/S01E02.strm',
          conflict_kind: 'duplicate_dir',
          conflict_target: '/Movies/Show',
          duplicate_count: 2,
          skipped: true,
        },
        {
          rel_path: 'Single.strm',
          conflict_kind: 'duplicate_file',
          conflict_target: '/Movies/Single.mkv',
          duplicate_count: 2,
          skipped: true,
        },
      ],
    });

    render(
      <ConfirmProvider>
        <TaskReportModal
          report={report}
          taskForReport={task}
          onClose={onClose}
          onOpenDriveDuplicates={onOpenDriveDuplicates}
          onRunTask={onRunTask}
        />
      </ConfirmProvider>
    );

    expect(screen.getByText('跳过重名')).toBeInTheDocument();
    expect(
      screen.getByText('发现 3 个重名冲突 STRM，已跳过生成（建议先合并同名目录）')
    ).toBeInTheDocument();
    expect(screen.getByText('2 组')).toBeInTheDocument();
    expect(screen.getByText('同名文件夹 ×2')).toBeInTheDocument();
    expect(screen.getByText('同名文件 ×2')).toBeInTheDocument();
    expect(screen.getByText('影响 2 个 STRM')).toBeInTheDocument();
    expect(screen.getByText('影响 1 个 STRM')).toBeInTheDocument();

    // Navigate to merge duplicates
    await user.click(screen.getByRole('button', { name: /去合并同名文件夹/ }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onOpenDriveDuplicates).toHaveBeenCalledWith('drv-9');

    // Cancel confirmation does not trigger force_generate
    await user.click(screen.getByRole('button', { name: '忽视警告，强制生成 (3)' }));
    expect(await screen.findByText('强制生成 STRM')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(onRunTask).not.toHaveBeenCalled();

    // Confirm triggers onClose and onRunTask with force_generate
    await user.click(screen.getByRole('button', { name: '忽视警告，强制生成 (3)' }));
    await user.click(await screen.findByRole('button', { name: '强制生成' }));
    await waitFor(() => {
      expect(onRunTask).toHaveBeenCalledWith(task, 'full_tree', false, 'force_generate');
    });
    expect(onClose).toHaveBeenCalledTimes(2);

    // Secondary close button
    await user.click(screen.getByRole('button', { name: '保持忽略这部分 STRM' }));
    expect(onClose).toHaveBeenCalledTimes(3);
  });

  it('renders force-generated conflict summary and plain close button when duplicate_conflicts_skipped is 0', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    const report = makeReport({
      duplicate_conflicts_skipped: 0,
      duplicate_conflicts: [
        {
          rel_path: 'Show/S01E01.strm',
          conflict_kind: 'duplicate_dir',
          conflict_target: '/Movies/Show',
          duplicate_count: 2,
          skipped: false,
        },
      ],
    });

    render(
      <ConfirmProvider>
        <TaskReportModal
          report={report}
          taskForReport={makeTask()}
          onClose={onClose}
          onOpenDriveDuplicates={vi.fn()}
          onRunTask={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    expect(screen.getByText('已强制生成 1 个存在重名冲突的 STRM')).toBeInTheDocument();
    expect(screen.getByText('已强制生成')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /忽视警告，强制生成/ })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '关闭' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('renders skipped oversized metadata list and color-coded sample actions', () => {
    const report = makeReport({
      meta_oversize_skipped: 2,
      oversized_meta_items: [
        {
          rel_path: 'Anime/ep1.mka',
          file_size: 150 * 1024 * 1024,
          limit_mb: 100,
        },
        {
          rel_path: 'Movie/audio.mka',
          file_size: 1536 * 1024 * 1024,
          limit_mb: 100,
        },
      ],
      sample_actions: [
        '[+STRM] Movie/A.strm',
        '[-STRM] Movie/Old.strm',
        '[跳过超大元数据] Anime/ep1.mka',
        '[META] Movie/A.nfo',
      ],
    });

    render(
      <ConfirmProvider>
        <TaskReportModal
          report={report}
          taskForReport={makeTask()}
          onClose={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
          onRunTask={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    expect(screen.getByText(/已跳过 2 个超过单文件体积上限的元数据/)).toBeInTheDocument();
    expect(screen.getByText('2 项明细')).toBeInTheDocument();
    expect(screen.getByText('150.0 MB / 上限 100 MB')).toBeInTheDocument();
    expect(screen.getByText('1.50 GB / 上限 100 MB')).toBeInTheDocument();
    expect(screen.getByText('[+STRM] Movie/A.strm')).toHaveClass('text-emerald-700');
    expect(screen.getByText('[-STRM] Movie/Old.strm')).toHaveClass('text-rose-700');
    expect(screen.getByText('[跳过超大元数据] Anime/ep1.mka')).toHaveClass('text-amber-700');
  });

  it('uses PathDisplay disclosures for long CJK conflict targets, conflict items, and oversized metadata', async () => {
    const user = userEvent.setup();
    const conflictTarget =
      '/番剧/2025春季新番/[Sakurato] 葬送的芙莉莲 Sousou no Frieren [BDrip 1080p]';
    const conflictItem =
      '番剧/2025春季新番/[Sakurato] 葬送的芙莉莲/[Sakurato] 葬送的芙莉莲 - S01E27 [CHS_JPN].strm';
    const oversizedItem =
      '番剧/2025春季新番/[Sakurato] 葬送的芙莉莲/[Sakurato] 葬送的芙莉莲 - S01E27.zh-Hans.ass';

    render(
      <ConfirmProvider>
        <TaskReportModal
          report={makeReport({
            duplicate_conflicts_skipped: 1,
            duplicate_conflicts: [
              {
                rel_path: conflictItem,
                conflict_kind: 'duplicate_dir',
                conflict_target: conflictTarget,
                duplicate_count: 2,
                skipped: true,
              },
            ],
            meta_oversize_skipped: 1,
            oversized_meta_items: [
              {
                rel_path: oversizedItem,
                file_size: 150 * 1024 * 1024,
                limit_mb: 100,
              },
            ],
          })}
          taskForReport={makeTask()}
          onClose={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
          onRunTask={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    const targetBtn = screen.getByRole('button', { name: conflictTarget });
    expect(targetBtn).not.toHaveAttribute('title');
    await user.click(targetBtn);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(conflictTarget);

    const itemBtn = screen.getByRole('button', { name: conflictItem });
    expect(itemBtn.querySelector('[data-path-tail]')?.textContent).toContain('S01E27');

    const oversizedBtn = screen.getByRole('button', { name: oversizedItem });
    expect(oversizedBtn.querySelector('[data-path-tail]')?.textContent).toContain('.zh-Hans.ass');
    await user.click(oversizedBtn);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(oversizedItem);
  });

  it('passes axe with combined conflicts and oversized metadata and hides task-bound actions when taskForReport is null', async () => {
    render(
      <ConfirmProvider>
        <TaskReportModal
          report={makeReport({
            duplicate_conflicts_skipped: 1,
            duplicate_conflicts: [
              {
                rel_path: 'Show/S01E01.strm',
                conflict_kind: 'duplicate_dir',
                conflict_target: '/Movies/Show',
                duplicate_count: 2,
                skipped: true,
              },
            ],
            meta_oversize_skipped: 1,
            oversized_meta_items: [
              {
                rel_path: 'Show/extra.mka',
                file_size: 120 * 1024 * 1024,
                limit_mb: 100,
              },
            ],
          })}
          taskForReport={null}
          onClose={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
          onRunTask={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    expect(screen.queryByRole('button', { name: /去合并同名文件夹/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /忽视警告，强制生成/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '保持忽略这部分 STRM' })).toBeInTheDocument();

    const dialog = screen.getByRole('dialog');
    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('handles malformed or partial report payloads safely and exposes named conflict/oversized regions', () => {
    const malformedReport = {
      ...makeReport({
        task_name: '',
        mode: '',
        strm_created: Number.NaN,
        duplicate_conflicts_skipped: -5,
        meta_oversize_skipped: Number.POSITIVE_INFINITY,
        oversized_meta_items: [
          {
            rel_path: 'Anime/huge.mka',
            file_size: Number.NaN,
            limit_mb: 100,
          },
        ],
      }),
      sample_actions: undefined as unknown as string[],
      duplicate_conflicts: undefined as unknown as SyncExecutionStats['duplicate_conflicts'],
    };

    render(
      <ConfirmProvider>
        <TaskReportModal
          report={malformedReport}
          taskForReport={makeTask({ name: 'Fallback Task' })}
          onClose={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
          onRunTask={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    expect(screen.getByText('运行结果 - Fallback Task (sync)')).toBeInTheDocument();
    expect(screen.getByText('0.0 MB / 上限 100 MB')).toBeInTheDocument();
    expect(screen.getByText('无变更')).toBeInTheDocument();
    expect(
      screen.getByRole('region', { name: /已跳过 1 个超过单文件体积上限的元数据/ })
    ).toBeInTheDocument();
  });
});
