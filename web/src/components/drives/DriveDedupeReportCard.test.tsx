import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import type { DriveDedupeReport } from '../../types/drives';
import { DriveDedupeReportCard } from './DriveDedupeReportCard';

function makeReport(overrides: Partial<DriveDedupeReport> = {}): DriveDedupeReport {
  return {
    drive_id: 'drv-1',
    drive_name: 'Movies Drive',
    dry_run: true,
    duration_ms: 420,
    dirs_merged: 3,
    children_moved: 12,
    duplicate_dirs_trashed: 3,
    identical_files_trashed: 5,
    mismatch_files_trashed: 2,
    mismatch_files_renamed: 1,
    mismatch_groups_skipped: 4,
    zero_byte_files_trashed: 6,
    empty_dirs_trashed: 7,
    remaining_duplicate_groups: 2,
    actions: [],
    errors: [],
    ...overrides,
  };
}

describe('DriveDedupeReportCard', () => {
  it('renders dry-run report metrics and empty-actions placeholder', async () => {
    const { container } = render(<DriveDedupeReportCard report={makeReport()} />);

    expect(screen.getByText('演练预览 (Dry-Run) 报告')).toBeInTheDocument();
    expect(screen.getByText('耗时 420ms · 剩余重名组 2')).toBeInTheDocument();
    expect(screen.getByText('3 / 12')).toBeInTheDocument();
    expect(screen.getByText('3 / 5')).toBeInTheDocument();
    expect(screen.getByText('2 / 1 / 4')).toBeInTheDocument();
    expect(screen.getByText('6 / 7')).toBeInTheDocument();
    expect(screen.getByText('当前范围和选项下无需执行任何整合操作')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders real execution report with errors, known action tags, and unknown action fallback', async () => {
    const report = makeReport({
      dry_run: false,
      duration_ms: 1580,
      remaining_duplicate_groups: 0,
      errors: ['403 Forbidden: readonly file', 'Rate limit exceeded'],
      actions: [
        {
          kind: 'merge_dir',
          path: '/Movies/Sci-Fi',
          node_id: 'n-1',
          detail: '合并 2 个同名目录',
        },
        {
          kind: 'trash_identical_file',
          path: '/Movies/Sci-Fi/Dune.mkv',
          node_id: 'n-2',
          detail: 'MD5 一致',
        },
        {
          kind: 'rename_conflict_file',
          path: '/Movies/Sci-Fi/Arrival.mkv',
          node_id: 'n-3',
          detail: '追加后缀共存',
        },
        {
          kind: 'custom_unknown_action',
          path: '/Movies/Sci-Fi/Extra.nfo',
          node_id: 'n-4',
          detail: '自定义处理',
        },
      ],
    });

    const { container } = render(<DriveDedupeReportCard report={report} />);

    expect(screen.getByText('真实执行结果报告')).toBeInTheDocument();
    expect(screen.getByText('耗时 1580ms · 剩余重名组 0')).toBeInTheDocument();

    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('403 Forbidden: readonly file');
    expect(alert).toHaveTextContent('Rate limit exceeded');

    expect(screen.getByText('合并目录')).toBeInTheDocument();
    expect(screen.getByText('/Movies/Sci-Fi')).toBeInTheDocument();
    expect(screen.getByText('合并 2 个同名目录')).toBeInTheDocument();

    expect(screen.getByText('去重文件')).toBeInTheDocument();
    expect(screen.getByText('改名共存')).toBeInTheDocument();
    expect(screen.getByText('custom_unknown_action')).toBeInTheDocument();
    expect(screen.getByText('自定义处理')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders safely when report arrays are missing or counters are non-finite', () => {
    const malformed = makeReport({
      duration_ms: Number.NaN,
      dirs_merged: -1,
      children_moved: Number.POSITIVE_INFINITY,
      remaining_duplicate_groups: Number.NaN,
      actions: null as unknown as DriveDedupeReport['actions'],
      errors: undefined as unknown as DriveDedupeReport['errors'],
    });

    render(<DriveDedupeReportCard report={malformed} />);

    expect(screen.getByText('耗时 0ms · 剩余重名组 0')).toBeInTheDocument();
    expect(screen.getByText('当前范围和选项下无需执行任何整合操作')).toBeInTheDocument();
  });
});
