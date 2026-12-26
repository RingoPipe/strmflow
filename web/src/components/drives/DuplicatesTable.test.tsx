import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import type { DuplicateSiblingGroup } from '../../types/drives';
import { DuplicatesTable } from './DuplicatesTable';

function makeGroup(overrides: Partial<DuplicateSiblingGroup> = {}): DuplicateSiblingGroup {
  return {
    drive_id: 'drv-1',
    parent_id: 'parent-1',
    parent_path: '/Media/Movies',
    name: 'Interstellar.mkv',
    is_dir: false,
    count: 2,
    node_ids: ['file-id-12345678', 'file-id-87654321'],
    conflict_kind: 'file_identical',
    nodes: [
      {
        id: 'file-id-12345678',
        size: 1024 * 1024 * 20,
        md5_checksum: 'abc',
        modified_time: 1700000000,
        mime_type: 'video/x-matroska',
        child_count: 0,
      },
    ],
    ...overrides,
  };
}

describe('DuplicatesTable', () => {
  it('renders loading state and hides pagination footer', () => {
    const { container } = render(<DuplicatesTable groups={[]} totalLoaded={0} loading />);
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByText('检测中...')).toBeInTheDocument();
    expect(container.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);
    expect(screen.queryByRole('button', { name: '上一页' })).not.toBeInTheDocument();
  });

  it('distinguishes empty drive state from empty filtered state', () => {
    const { rerender } = render(<DuplicatesTable groups={[]} totalLoaded={0} loading={false} />);
    expect(screen.getByText(/未发现同目录重名项/)).toBeInTheDocument();

    rerender(<DuplicatesTable groups={[]} totalLoaded={5} loading={false} />);
    expect(screen.getByText('当前筛选条件下无匹配项')).toBeInTheDocument();
  });

  it('renders all conflict_kind badges, Google Drive links, and node_ids fallback', () => {
    const groups: DuplicateSiblingGroup[] = [
      makeGroup({
        name: 'DupDir',
        is_dir: true,
        conflict_kind: 'dir_duplicate',
        nodes: [
          {
            id: 'folder-abcdef123',
            size: 0,
            md5_checksum: '',
            modified_time: 1700000000,
            mime_type: 'application/vnd.google-apps.folder',
            child_count: 7,
          },
        ],
      }),
      makeGroup({
        name: 'Mismatch.mkv',
        conflict_kind: 'file_size_mismatch',
      }),
      makeGroup({
        name: 'Zero.nfo',
        conflict_kind: 'file_has_zero_byte',
        nodes: [],
        node_ids: ['fallback-id-9999'],
      }),
      makeGroup({
        name: 'Same.srt',
        conflict_kind: 'file_identical',
      }),
    ];

    render(<DuplicatesTable groups={groups} totalLoaded={4} loading={false} />);

    expect(screen.getByText('同名目录')).toBeInTheDocument();
    expect(screen.getByText('大小不同')).toBeInTheDocument();
    expect(screen.getByText('含0B空文件')).toBeInTheDocument();
    expect(screen.getByText('内容一致')).toBeInTheDocument();

    const folderLink = screen.getByTitle('在 Google Drive 打开 (folder-abcdef123)');
    expect(folderLink).toHaveAttribute(
      'href',
      'https://drive.google.com/drive/folders/folder-abcdef123'
    );
    expect(folderLink).toHaveAttribute('target', '_blank');
    expect(folderLink).toHaveAttribute('rel', 'noreferrer');
    expect(folderLink).toHaveTextContent('7 子项');

    const fallbackLink = screen.getByTitle('在 Google Drive 打开 (fallback-id-9999)');
    expect(fallbackLink).toHaveAttribute(
      'href',
      'https://drive.google.com/file/d/fallback-id-9999/view'
    );
  });

  it('paginates groups, supports page size changes, and resets to page 1 when groups change', async () => {
    const user = userEvent.setup();
    const groups = Array.from({ length: 120 }, (_, idx) =>
      makeGroup({
        parent_id: `p-${idx}`,
        name: `Item-${idx + 1}.mkv`,
      })
    );

    const { rerender } = render(
      <DuplicatesTable groups={groups} totalLoaded={120} loading={false} />
    );

    expect(screen.getByText('1–50')).toBeInTheDocument();
    expect(screen.getByText('1 / 3')).toBeInTheDocument();
    expect(screen.getByText('Item-1.mkv')).toBeInTheDocument();
    expect(screen.queryByText('Item-51.mkv')).not.toBeInTheDocument();

    const prevBtn = screen.getByRole('button', { name: '上一页' });
    const nextBtn = screen.getByRole('button', { name: '下一页' });
    expect(prevBtn).toBeDisabled();
    expect(nextBtn).toBeEnabled();

    // Navigate to page 2 and page 3
    await user.click(nextBtn);
    expect(screen.getByText('51–100')).toBeInTheDocument();
    expect(screen.getByText('2 / 3')).toBeInTheDocument();
    expect(screen.getByText('Item-51.mkv')).toBeInTheDocument();
    expect(prevBtn).toBeEnabled();

    await user.click(nextBtn);
    expect(screen.getByText('101–120')).toBeInTheDocument();
    expect(screen.getByText('3 / 3')).toBeInTheDocument();
    expect(nextBtn).toBeDisabled();

    // Navigate back with previous page button
    await user.click(prevBtn);
    expect(screen.getByText('51–100')).toBeInTheDocument();
    expect(screen.getByText('2 / 3')).toBeInTheDocument();

    // Changing page size resets to page 1
    await user.selectOptions(screen.getByRole('combobox'), '100');
    expect(screen.getByText('1–100')).toBeInTheDocument();
    expect(screen.getByText('1 / 2')).toBeInTheDocument();

    // Advance to page 2 then change groups prop -> resets to page 1
    await user.click(screen.getByRole('button', { name: '下一页' }));
    expect(screen.getByText('2 / 2')).toBeInTheDocument();

    rerender(<DuplicatesTable groups={groups.slice(0, 60)} totalLoaded={120} loading={false} />);
    expect(screen.getByText('1 / 1')).toBeInTheDocument();
    expect(screen.getByText('1–60')).toBeInTheDocument();
  });

  it('exposes accessible pagination navigation landmark, live region, and passes axe audit', async () => {
    const groups = Array.from({ length: 60 }, (_, idx) =>
      makeGroup({
        parent_id: `p-a11y-${idx}`,
        name: `Movie-${idx + 1}.mkv`,
      })
    );

    const { container } = render(
      <DuplicatesTable groups={groups} totalLoaded={60} loading={false} />
    );

    const nav = screen.getByRole('navigation', { name: '同目录重名项分页' });
    expect(nav).toBeInTheDocument();
    expect(nav.querySelector('[aria-live="polite"]')).not.toBeNull();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
