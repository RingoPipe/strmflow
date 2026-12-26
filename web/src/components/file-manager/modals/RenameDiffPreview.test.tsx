import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import type { FmBatchRenamePreviewRow } from '../../../types/filemanager';
import { RenameDiffPreview } from './RenameDiffPreview';
import { computeEdgeDiff } from './renameTemplateHelpers';

describe('computeEdgeDiff', () => {
  it('keeps shared file extensions intact when appending dotted tags before the extension', () => {
    expect(
      computeEdgeDiff(
        '世界尽头的圣骑士 S01E01 1080p.mkv',
        '世界尽头的圣骑士 S01E01 1080p.x265.7³ACG.mkv'
      )
    ).toEqual({
      prefix: '世界尽头的圣骑士 S01E01 1080p',
      oldMid: '',
      newMid: '.x265.7³ACG',
      suffix: '.mkv',
    });
  });

  it('aligns pure mid-stem insertions and deletions to leading delimiters', () => {
    expect(computeEdgeDiff('Show S01E01.1080p.mkv', 'Show S01E01.x265.1080p.mkv')).toEqual({
      prefix: 'Show S01E01',
      oldMid: '',
      newMid: '.x265',
      suffix: '.1080p.mkv',
    });

    expect(computeEdgeDiff('Show S01E01.x265.1080p.mkv', 'Show S01E01.1080p.mkv')).toEqual({
      prefix: 'Show S01E01',
      oldMid: '.x265',
      newMid: '',
      suffix: '.1080p.mkv',
    });

    expect(computeEdgeDiff('Show [1080p].mkv', 'Show [x265][1080p].mkv')).toEqual({
      prefix: 'Show ',
      oldMid: '',
      newMid: '[x265]',
      suffix: '[1080p].mkv',
    });

    expect(computeEdgeDiff('Show - 1080p.mkv', 'Show - S01E01 - 1080p.mkv')).toEqual({
      prefix: 'Show',
      oldMid: '',
      newMid: ' - S01E01',
      suffix: ' - 1080p.mkv',
    });
  });

  it('diffs extension changes and dotfiles without misclassifying them as shared extensions', () => {
    expect(computeEdgeDiff('Movie.mkv', 'Movie.mp4')).toEqual({
      prefix: 'Movie.m',
      oldMid: 'kv',
      newMid: 'p4',
      suffix: '',
    });

    expect(computeEdgeDiff('.env', '.env.local')).toEqual({
      prefix: '.env',
      oldMid: '',
      newMid: '.local',
      suffix: '',
    });
  });
});

describe('RenameDiffPreview', () => {
  it('renders empty state when there are no preview rows', () => {
    render(<RenameDiffPreview rows={[]} loading={false} />);
    expect(screen.getByText('暂无预览项')).toBeInTheDocument();
  });

  it('renders changed, unchanged, and conflict rows with accessible badges and loading state', async () => {
    const rows: FmBatchRenamePreviewRow[] = [
      {
        id: '1',
        old_name: 'Show S01E01.mkv',
        new_name: 'Show S02E01.mkv',
        changed: true,
        conflict: null,
      },
      {
        id: '2',
        old_name: 'Keep.mkv',
        new_name: 'Keep.mkv',
        changed: false,
        conflict: null,
      },
      {
        id: '3',
        old_name: 'Bad.mkv',
        new_name: 'Dup.mkv',
        changed: true,
        conflict: '同目录已存在同名文件',
      },
    ];

    const { container } = render(<RenameDiffPreview rows={rows} loading />);

    expect(screen.getByRole('status')).toHaveTextContent('正在生成重命名预览');
    expect(screen.getByText('Show S01E01.mkv')).toBeInTheDocument();
    expect(screen.getByText('Show S02E01.mkv')).toBeInTheDocument();
    expect(screen.getByText('同目录已存在同名文件')).toBeInTheDocument();

    const newBadges = screen.getAllByText('新');
    const unchangedBadge = newBadges[1];
    expect(unchangedBadge.className).toContain('text-ink-muted');
    expect(unchangedBadge.className).not.toContain('dark:text-zinc-500');

    const conflictDiffSpan = screen.getByText('Dup');
    expect(conflictDiffSpan).toHaveClass('bg-surface-danger-hover', 'text-ink-danger');
    expect(conflictDiffSpan.className).not.toContain('bg-rose-500/20');
    expect(conflictDiffSpan.className).not.toContain('text-rose-700');
    expect(conflictDiffSpan.className).not.toContain('dark:text-rose-300');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('never traps the user in an empty filtered state when changedCount drops to zero', async () => {
    const user = userEvent.setup();
    const initialRows: FmBatchRenamePreviewRow[] = [
      {
        id: '1',
        old_name: 'a.mkv',
        new_name: 'a-new.mkv',
        changed: true,
        conflict: null,
      },
      {
        id: '2',
        old_name: 'b.mkv',
        new_name: 'b.mkv',
        changed: false,
        conflict: null,
      },
    ];

    const { container, rerender } = render(
      <RenameDiffPreview rows={initialRows} loading={false} />
    );

    const onlyChangedCheckbox = screen.getByRole('checkbox', { name: /仅看变更 \(1\)/ });
    await user.click(onlyChangedCheckbox);
    expect(onlyChangedCheckbox).toBeChecked();
    expect(screen.queryByText('b.mkv')).not.toBeInTheDocument();

    const zeroChangedRows: FmBatchRenamePreviewRow[] = [
      {
        id: '1',
        old_name: 'a.mkv',
        new_name: 'a.mkv',
        changed: false,
        conflict: null,
      },
      {
        id: '2',
        old_name: 'b.mkv',
        new_name: 'b.mkv',
        changed: false,
        conflict: null,
      },
    ];
    rerender(<RenameDiffPreview rows={zeroChangedRows} loading={false} />);

    expect(screen.getByText('当前过滤条件下没有发生名称变更的项目')).toBeInTheDocument();
    const keptCheckbox = screen.getByRole('checkbox', { name: /仅看变更 \(0\)/ });
    expect(keptCheckbox).toBeChecked();

    const resetFilterBtn = screen.getByRole('button', { name: /显示全部项目 \(2\)/ });
    expect(resetFilterBtn).toHaveClass('bg-surface-subtle');
    expect(resetFilterBtn.className).not.toContain('bg-surface-base');
    expect(container.innerHTML).not.toContain('bg-surface-base');

    await user.click(resetFilterBtn);
    expect(screen.getAllByText('a.mkv').length).toBeGreaterThan(0);
    expect(screen.getAllByText('b.mkv').length).toBeGreaterThan(0);
    expect(screen.queryByRole('checkbox', { name: /仅看变更/ })).not.toBeInTheDocument();
  });

  it('highlights the leading dot of an inserted suffix tag instead of the extension dot', () => {
    const rows: FmBatchRenamePreviewRow[] = [
      {
        id: '1',
        old_name: '世界尽头的圣骑士 S01E01 1080p.mkv',
        new_name: '世界尽头的圣骑士 S01E01 1080p.x265.7³ACG.mkv',
        changed: true,
        conflict: null,
      },
    ];

    render(<RenameDiffPreview rows={rows} loading={false} />);
    const insertedSpan = screen.getByText('.x265.7³ACG');
    expect(insertedSpan.className).toContain('bg-emerald-500/15');
    expect(screen.getAllByText('.mkv')).toHaveLength(2);
  });

  it('exposes full CJK/Unicode filenames to screen readers and keeps conflict-only rows when filtering', async () => {
    const user = userEvent.setup();
    const rows: FmBatchRenamePreviewRow[] = [
      {
        id: '1',
        old_name: '进击的巨人【字幕组】S01E01.mkv',
        new_name: '进击的巨人 S01E01.mkv',
        changed: true,
        conflict: null,
      },
      {
        id: '2',
        old_name: '冲突文件.mkv',
        new_name: '冲突文件.mkv',
        changed: false,
        conflict: '目标文件与已有条目冲突',
      },
      {
        id: '3',
        old_name: '未改动.mkv',
        new_name: '未改动.mkv',
        changed: false,
        conflict: null,
      },
    ];

    render(<RenameDiffPreview rows={rows} loading={false} />);

    expect(screen.getByText('进击的巨人【字幕组】S01E01.mkv')).toHaveClass('sr-only');
    expect(screen.getByText('进击的巨人 S01E01.mkv')).toHaveClass('sr-only');

    await user.click(screen.getByRole('checkbox', { name: /仅看变更 \(2\)/ }));
    expect(screen.getByText('目标文件与已有条目冲突')).toBeInTheDocument();
    expect(screen.queryByText('未改动.mkv')).not.toBeInTheDocument();
  });
});
