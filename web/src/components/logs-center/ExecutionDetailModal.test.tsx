import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { SyncExecutionStats } from '../../types/tasks';
import { ExecutionDetailModal } from './ExecutionDetailModal';

function makeStats(overrides: Partial<SyncExecutionStats> = {}): SyncExecutionStats {
  return {
    task_id: 'task-1',
    task_name: 'Movies Sync',
    mode: 'full_local',
    dry_run: true,
    duration_ms: 4200,
    strm_created: 5,
    strm_updated: 2,
    strm_deleted: 1,
    folders_fast_deleted: 0,
    meta_downloaded: 3,
    meta_uploaded: 1,
    meta_deleted_or_gc: 2,
    duplicate_siblings_spared: 0,
    wash_upgrades_refreshed: 0,
    circuit_breaker_triggered: false,
    pending_approval_id: null,
    sample_actions: [
      '[+STRM] Movies/Dune.strm',
      '[~STRM] Movies/Dune2.strm',
      '[-STRM] Movies/Old.strm',
      '[同名保护] Movies/Dup.strm',
      '[META] Movies/Dune.nfo',
    ],
    errors: ['network timeout'],
    ...overrides,
  };
}

describe('ExecutionDetailModal', () => {
  it('renders execution counters, errors, color-coded sample actions, and passes axe audit', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <ExecutionDetailModal
        detail={{ ts: '2026-01-02T12:00:00Z', st: makeStats() }}
        onClose={onClose}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '执行明细 · Movies Sync' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(within(dialog).getByText('本地全量')).toBeInTheDocument();
    expect(within(dialog).getByText('演练')).toBeInTheDocument();
    expect(within(dialog).getByText('+5')).toBeInTheDocument();
    expect(within(dialog).getByText('~2')).toBeInTheDocument();
    expect(within(dialog).getByText('-1')).toBeInTheDocument();
    expect(within(dialog).getByText('3 / 1 / 2')).toBeInTheDocument();
    expect(within(dialog).getByText('network timeout')).toBeInTheDocument();

    expect(within(dialog).getByText('变更样本')).toBeInTheDocument();
    expect(within(dialog).getByText('5 / 14')).toBeInTheDocument();
    expect(within(dialog).getByText('[+STRM] Movies/Dune.strm')).toHaveClass(
      'text-emerald-700',
      'dark:text-emerald-400'
    );
    expect(within(dialog).getByText('[~STRM] Movies/Dune2.strm')).toHaveClass('text-ink-info');
    expect(within(dialog).getByText('[-STRM] Movies/Old.strm')).toHaveClass(
      'text-rose-700',
      'dark:text-rose-400'
    );
    expect(within(dialog).getByText('[同名保护] Movies/Dup.strm')).toHaveClass(
      'text-amber-700',
      'dark:text-amber-300'
    );
    expect(within(dialog).getByText('[META] Movies/Dune.nfo')).toHaveClass(
      'text-slate-700',
      'dark:text-slate-200'
    );

    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    await user.click(within(dialog).getByRole('button', { name: '关闭弹窗' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('renders empty sample actions fallback and closes on Escape key', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <ExecutionDetailModal
        detail={{
          ts: '2026-01-02T12:00:00Z',
          st: makeStats({ sample_actions: [], errors: [], dry_run: false }),
        }}
        onClose={onClose}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '执行明细 · Movies Sync' });
    expect(within(dialog).getByText('该批次无文件变更样本')).toBeInTheDocument();
    expect(within(dialog).queryByText('演练')).not.toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('renders oversized metadata summary with MB and GB sizes and warning sample lines', async () => {
    render(
      <ExecutionDetailModal
        detail={{
          ts: '2026-12-16T03:00:00Z',
          st: makeStats({
            meta_oversize_skipped: 2,
            oversized_meta_items: [
              {
                rel_path: 'Anime/ep1.mka',
                file_size: 256 * 1024 * 1024,
                limit_mb: 100,
              },
              {
                rel_path: 'Movie/track.mka',
                file_size: 2 * 1024 * 1024 * 1024,
                limit_mb: 100,
              },
            ],
            sample_actions: ['[跳过超大元数据] Anime/ep1.mka'],
            errors: [],
          }),
        }}
        onClose={vi.fn()}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '执行明细 · Movies Sync' });
    expect(within(dialog).getByText('已跳过 2 个超大元数据')).toBeInTheDocument();
    expect(within(dialog).getByText('2 项明细')).toBeInTheDocument();
    expect(within(dialog).getByText('Anime/ep1.mka')).toBeInTheDocument();
    expect(within(dialog).getByText('256.0 MB > 100 MB')).toBeInTheDocument();
    expect(within(dialog).getByText('Movie/track.mka')).toBeInTheDocument();
    expect(within(dialog).getByText('2.00 GB > 100 MB')).toBeInTheDocument();
    expect(within(dialog).getByText('[跳过超大元数据] Anime/ep1.mka')).toHaveClass(
      'text-amber-700',
      'dark:text-amber-300',
      'break-all'
    );
  });

  it('applies break-all to long unspaced CJK sample paths and tabular-nums to metrics', async () => {
    const longPath =
      '[+STRM] /动漫/2026年春季新番无空格超长番剧名称合集/第01集_1080p_HEVC_10bit_AAC_字幕组发布版本.strm';
    render(
      <ExecutionDetailModal
        detail={{
          ts: '2026-12-16T03:00:00Z',
          st: makeStats({
            sample_actions: [longPath],
            errors: [],
          }),
        }}
        onClose={vi.fn()}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '执行明细 · Movies Sync' });
    const sampleRow = within(dialog).getByText(longPath);
    expect(sampleRow).toHaveClass('break-all');
    expect(within(dialog).getByText(/耗时/)).toHaveClass('tabular-nums');
    expect(within(dialog).getByText('+5').closest('.grid')).toHaveClass('tabular-nums');
  });

  it('includes duplicate_conflicts_skipped and wash_upgrades_refreshed in totalTrackedOps header count', async () => {
    render(
      <ExecutionDetailModal
        detail={{
          ts: '2026-12-16T03:00:00Z',
          st: makeStats({
            strm_created: 1,
            strm_updated: 0,
            strm_deleted: 0,
            meta_downloaded: 0,
            meta_uploaded: 0,
            meta_deleted_or_gc: 0,
            duplicate_conflicts_skipped: 4,
            wash_upgrades_refreshed: 3,
            sample_actions: ['[+STRM] Movies/A.strm', '[洗版刷新] Movies/B.strm'],
            errors: [],
          }),
        }}
        onClose={vi.fn()}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '执行明细 · Movies Sync' });
    expect(within(dialog).getByText('2 / 8')).toBeInTheDocument();
    expect(within(dialog).getByText('[洗版刷新] Movies/B.strm')).toHaveClass('break-all');
  });

  it('falls back to oversized_meta_items length and handles undefined optional arrays/counters', async () => {
    const partialStats = makeStats({
      strm_created: 0,
      strm_updated: 0,
      strm_deleted: 0,
      meta_downloaded: 0,
      meta_uploaded: 0,
      meta_deleted_or_gc: 0,
      meta_oversize_skipped: undefined,
      oversized_meta_items: [
        {
          rel_path: 'Shows/large.ass',
          file_size: 120 * 1024 * 1024,
          limit_mb: 50,
        },
      ],
      sample_actions: undefined as unknown as string[],
      wash_upgrades_refreshed: undefined as unknown as number,
      duplicate_conflicts_skipped: undefined,
      errors: [],
    });

    render(
      <ExecutionDetailModal
        detail={{ ts: '2026-12-16T03:00:00Z', st: partialStats }}
        onClose={vi.fn()}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '执行明细 · Movies Sync' });
    expect(within(dialog).getByText('已跳过 1 个超大元数据')).toBeInTheDocument();
    expect(within(dialog).getByText('该批次无文件变更样本')).toBeInTheDocument();
    expect(within(dialog).getByText('0')).toBeInTheDocument();
  });

  it('preserves raw timestamp text instead of rendering Invalid Date when timestamp is malformed', async () => {
    render(
      <ExecutionDetailModal
        detail={{ ts: 'not-a-valid-date', st: makeStats({ errors: [] }) }}
        onClose={vi.fn()}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '执行明细 · Movies Sync' });
    expect(within(dialog).getByText('not-a-valid-date')).toBeInTheDocument();
    expect(within(dialog).queryByText('Invalid Date')).not.toBeInTheDocument();
  });

  it('guards non-finite oversized metadata file sizes and counters without rendering NaN', async () => {
    render(
      <ExecutionDetailModal
        detail={{
          ts: '2026-12-16T03:00:00Z',
          st: makeStats({
            strm_created: Number.NaN,
            strm_updated: 0,
            strm_deleted: 0,
            meta_downloaded: 0,
            meta_uploaded: 0,
            meta_deleted_or_gc: 0,
            oversized_meta_items: [
              { rel_path: 'Movies/broken-size.nfo', file_size: Number.NaN, limit_mb: 50 },
              {
                rel_path: 'Movies/inf-size.nfo',
                file_size: Number.POSITIVE_INFINITY,
                limit_mb: 50,
              },
            ],
            meta_oversize_skipped: 2,
            sample_actions: ['[跳过超大元数据] Movies/broken-size.nfo'],
            errors: [],
          }),
        }}
        onClose={vi.fn()}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '执行明细 · Movies Sync' });
    expect(within(dialog).getByText('1 / 2')).toBeInTheDocument();
    expect(within(dialog).getAllByText('0.0 MB > 50 MB')).toHaveLength(2);
    expect(within(dialog).queryByText(/NaN|Infinity/)).not.toBeInTheDocument();
  });
});
