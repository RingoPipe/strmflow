import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { DashboardMediaResp, MediaActivityRecord } from '../../types/dashboard';
import { MediaActivityPosterThumb } from './MediaActivityPosterThumb';
import { MediaActivitySection } from './MediaActivitySection';

function makeRecord(overrides: Partial<MediaActivityRecord> = {}): MediaActivityRecord {
  return {
    id: 1,
    created_at: '2026-05-01T10:30:00Z',
    task_id: 'task-1',
    task_name: 'Anime Sync',
    action: 'added',
    media_title: 'Frieren',
    episode_label: 'S01E01',
    file_name: 'Frieren.S01E01.mkv',
    rel_path: '/Anime/Frieren/S01E01.mkv',
    file_size: 1024 * 1024 * 512,
    meta_gc_count: 0,
    poster_url: null,
    emby_web_url: null,
    ...overrides,
  };
}

describe('MediaActivitySection', () => {
  it('renders loading skeletons during initial fetch and empty states when loaded with no records', () => {
    const { container, rerender } = render(
      <MediaActivitySection mediaData={null} loadingMedia={true} onNavigate={vi.fn()} />
    );

    const statuses = screen.getAllByRole('status');
    expect(statuses).toHaveLength(2);
    statuses.forEach((el) => expect(el).toHaveAttribute('aria-busy', 'true'));
    expect(container.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);
    expect(screen.queryByText('暂无新增入库动态')).not.toBeInTheDocument();

    rerender(
      <MediaActivitySection
        mediaData={{
          emby_connected: false,
          emby_summaries: [],
          latest_items: [],
          recent_added: [],
          recent_deleted: [],
          today_added_count: 0,
          today_deleted_count: 0,
        }}
        loadingMedia={false}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getByText('暂无新增入库动态')).toBeInTheDocument();
    expect(screen.getByText('暂无删除与回收记录')).toBeInTheDocument();
  });

  it('renders added/updated/deleted/folder_deleted/spared badges, links, poster fallback, 10-item cap, and passes axe', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();

    const addedRecords: MediaActivityRecord[] = [
      makeRecord({
        id: 1,
        action: 'added',
        media_title: 'Frieren',
        episode_label: 'S01E01',
        emby_web_url: 'https://emby.example.com/item/1',
        poster_url: 'https://emby.example.com/poster/1.jpg',
      }),
      makeRecord({
        id: 2,
        action: 'updated',
        media_title: 'Dune',
        episode_label: '',
        file_name: 'Dune.2160p.mkv',
      }),
      ...Array.from({ length: 10 }, (_, idx) =>
        makeRecord({
          id: idx + 3,
          action: 'added',
          media_title: `Extra Show ${idx + 3}`,
          episode_label: '',
        })
      ),
    ];

    const deletedRecords: MediaActivityRecord[] = [
      makeRecord({
        id: 101,
        action: 'deleted',
        media_title: 'Old Episode',
        episode_label: 'S01E02',
        meta_gc_count: 3,
      }),
      makeRecord({
        id: 102,
        action: 'folder_deleted',
        media_title: 'Removed Series',
        episode_label: '',
      }),
      makeRecord({
        id: 103,
        action: 'spared',
        media_title: 'Protected Movie',
        episode_label: '',
      }),
    ];

    const mediaData: DashboardMediaResp = {
      emby_connected: true,
      emby_summaries: [],
      latest_items: [],
      recent_added: addedRecords,
      recent_deleted: deletedRecords,
      today_added_count: 12,
      today_deleted_count: 3,
    };

    const { container } = render(
      <MediaActivitySection mediaData={mediaData} loadingMedia={false} onNavigate={onNavigate} />
    );

    // Badge shows total count (12), while list caps displayed items at 10
    expect(screen.getByText('12')).toBeInTheDocument();
    expect(screen.getByText('Extra Show 10')).toBeInTheDocument();
    expect(screen.queryByText('Extra Show 11')).not.toBeInTheDocument();

    // Action labels and metadata
    expect(screen.getAllByText('新增入库').length).toBeGreaterThan(0);
    expect(screen.getByText('洗版更新')).toBeInTheDocument();
    expect(screen.getByText('单集移除')).toBeInTheDocument();
    expect(screen.getByText('整目录合并移除')).toBeInTheDocument();
    expect(screen.getByText('同名保护')).toBeInTheDocument();
    expect(screen.getByText('GC 3')).toBeInTheDocument();
    expect(screen.getAllByText('512 MB').length).toBeGreaterThan(0);

    // Emby external link
    const link = screen.getByRole('link', { name: 'Frieren' });
    expect(link).toHaveAttribute('href', 'https://emby.example.com/item/1');

    // Poster image falls back to placeholder when onError fires
    const img = screen.getByRole('img', { name: 'Frieren' });
    fireEvent.error(img);
    expect(screen.queryByRole('img', { name: 'Frieren' })).not.toBeInTheDocument();

    // Navigation buttons
    await user.click(screen.getByRole('button', { name: '同步记录' }));
    await user.click(screen.getByRole('button', { name: '全部记录' }));
    expect(onNavigate).toHaveBeenNthCalledWith(1, 'records');
    expect(onNavigate).toHaveBeenNthCalledWith(2, 'records');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('displays MP release_summary and expands full path on click', async () => {
    const user = userEvent.setup();
    const rec = makeRecord({
      id: 42,
      media_title: '学生会也有洞!',
      episode_label: 'S01E10 · 1080p',
      file_name: '学生会也有洞! S01E10 1080p.简繁内封.桜都字幕组.mkv',
      rel_path: '新番连载2/学生会也有洞! S01E10 1080p.简繁内封.桜都字幕组.mkv',
      release_summary: '简繁内封 · 桜都字幕组',
    });

    render(
      <MediaActivitySection
        mediaData={{
          emby_connected: true,
          emby_summaries: [],
          latest_items: [],
          recent_added: [rec],
          recent_deleted: [],
          today_added_count: 1,
          today_deleted_count: 0,
        }}
        loadingMedia={false}
        onNavigate={vi.fn()}
      />
    );

    const summaryBtn = screen.getByRole('button', { name: '简繁内封 · 桜都字幕组' });
    expect(summaryBtn).toHaveAttribute('aria-expanded', 'false');
    expect(summaryBtn).toHaveClass('rounded-sm');
    expect(summaryBtn).not.toHaveClass('focus-visible:outline-none');

    const metaRow = summaryBtn.parentElement;
    expect(metaRow).not.toBeNull();
    expect(metaRow).toHaveClass('min-w-0');
    expect(metaRow).not.toHaveClass('overflow-hidden');

    const taskNameEl = screen.getByText('Anime Sync');
    expect(taskNameEl).toHaveClass('min-w-0', 'truncate');
    expect(taskNameEl).not.toHaveClass('shrink-0');

    const fullPathPanel = screen
      .getByText('新番连载2/学生会也有洞! S01E10 1080p.简繁内封.桜都字幕组.mkv')
      .closest('[data-state]');
    expect(fullPathPanel).toHaveAttribute('data-state', 'closed');
    expect(fullPathPanel).toHaveAttribute('aria-hidden', 'true');
    expect(fullPathPanel).toHaveAttribute('inert');

    await user.click(summaryBtn);
    expect(summaryBtn).toHaveAttribute('aria-expanded', 'true');
    expect(fullPathPanel).toHaveAttribute('data-state', 'open');
    expect(fullPathPanel).not.toHaveAttribute('aria-hidden');
    expect(fullPathPanel).not.toHaveAttribute('inert');

    await user.click(summaryBtn);
    expect(summaryBtn).toHaveAttribute('aria-expanded', 'false');
    expect(fullPathPanel).toHaveAttribute('data-state', 'closed');
    expect(fullPathPanel).toHaveAttribute('aria-hidden', 'true');
    expect(fullPathPanel).toHaveAttribute('inert');
  });

  it('omits leading and trailing middle-dot separators when metadata segments are empty', () => {
    const records: MediaActivityRecord[] = [
      makeRecord({
        id: 50,
        media_title: 'No Secondary',
        episode_label: '',
        file_name: '',
        rel_path: '',
        task_name: 'Task Only',
        file_size: 1024 * 1024,
      }),
      makeRecord({
        id: 51,
        media_title: 'Size Only',
        episode_label: '',
        file_name: '',
        rel_path: '',
        task_name: '',
        file_size: 2048,
      }),
      makeRecord({
        id: 52,
        media_title: 'Summary Without Size',
        episode_label: '',
        file_name: 'Summary.mkv',
        rel_path: 'Summary.mkv',
        task_name: '',
        file_size: 0,
      }),
    ];

    render(
      <MediaActivitySection
        mediaData={{
          emby_connected: true,
          emby_summaries: [],
          latest_items: [],
          recent_added: records,
          recent_deleted: [],
          today_added_count: records.length,
          today_deleted_count: 0,
        }}
        loadingMedia={false}
        onNavigate={vi.fn()}
      />
    );

    const noSecondaryRow = screen.getByText('Task Only').parentElement;
    expect(noSecondaryRow?.textContent).toBe('Task Only·1.0 MB');

    const sizeOnlyRow = screen.getByText('2.0 KB').parentElement;
    expect(sizeOnlyRow?.textContent).toBe('2.0 KB');

    const summaryOnlyRow = screen.getByText('Summary').parentElement;
    expect(summaryOnlyRow?.textContent).toBe('Summary');
  });

  it('renders non-expandable secondary label as plain text, falls back to file_name when media_title is empty, and recovers poster when url changes', () => {
    const folderRec = makeRecord({
      id: 60,
      action: 'folder_deleted',
      media_title: '',
      episode_label: '',
      file_name: 'Season 7',
      rel_path: 'Season 7',
      task_name: '',
      file_size: 0,
      emby_web_url: null,
      poster_url: null,
    });
    const linkedRec = makeRecord({
      id: 61,
      action: 'added',
      media_title: '',
      episode_label: '',
      file_name: 'Untitled.Movie.2026.mkv',
      rel_path: 'Movies/Untitled.Movie.2026.mkv',
      emby_web_url: 'https://emby.example.com/item/61',
      poster_url: 'https://emby.example.com/poster/broken.jpg',
    });

    const { rerender } = render(
      <MediaActivitySection
        mediaData={{
          emby_connected: true,
          emby_summaries: [],
          latest_items: [],
          recent_added: [linkedRec],
          recent_deleted: [folderRec],
          today_added_count: 1,
          today_deleted_count: 1,
        }}
        loadingMedia={false}
        onNavigate={vi.fn()}
      />
    );

    // Non-expandable folder_deleted row renders a plain span rather than an expand button
    expect(screen.queryByRole('button', { name: 'Season 7' })).not.toBeInTheDocument();
    expect(screen.getAllByText('Season 7').length).toBeGreaterThanOrEqual(2);

    // Empty media_title falls back to file_name for link text and poster alt
    expect(screen.getByRole('link', { name: 'Untitled.Movie.2026.mkv' })).toHaveAttribute(
      'href',
      'https://emby.example.com/item/61'
    );
    const brokenImg = screen.getByRole('img', { name: 'Untitled.Movie.2026.mkv' });
    fireEvent.error(brokenImg);
    expect(screen.queryByRole('img', { name: 'Untitled.Movie.2026.mkv' })).not.toBeInTheDocument();

    // Updating poster_url clears the broken state and renders the new image
    rerender(
      <MediaActivitySection
        mediaData={{
          emby_connected: true,
          emby_summaries: [],
          latest_items: [],
          recent_added: [{ ...linkedRec, poster_url: 'https://emby.example.com/poster/fixed.jpg' }],
          recent_deleted: [folderRec],
          today_added_count: 1,
          today_deleted_count: 1,
        }}
        loadingMedia={false}
        onNavigate={vi.fn()}
      />
    );
    expect(screen.getByRole('img', { name: 'Untitled.Movie.2026.mkv' })).toHaveAttribute(
      'src',
      'https://emby.example.com/poster/fixed.jpg'
    );
  });

  it('supports keyboard path toggling, auto-closes when record becomes non-expandable, and passes axe on loading/empty states', async () => {
    const user = userEvent.setup();
    const expandableRec = makeRecord({
      id: 70,
      media_title: 'Bocchi',
      file_name: 'Bocchi.S01E01.mkv',
      rel_path: '/Anime/Bocchi/Bocchi.S01E01.mkv',
      release_summary: '简繁内封',
    });

    const { container, rerender } = render(
      <MediaActivitySection mediaData={null} loadingMedia={true} onNavigate={vi.fn()} />
    );

    let results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(
      <MediaActivitySection
        mediaData={{
          emby_connected: true,
          emby_summaries: [],
          latest_items: [],
          recent_added: [],
          recent_deleted: [],
          today_added_count: 0,
          today_deleted_count: 0,
        }}
        loadingMedia={false}
        onNavigate={vi.fn()}
      />
    );

    results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(
      <MediaActivitySection
        mediaData={{
          emby_connected: true,
          emby_summaries: [],
          latest_items: [],
          recent_added: [expandableRec],
          recent_deleted: [],
          today_added_count: 1,
          today_deleted_count: 0,
        }}
        loadingMedia={false}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getByRole('region', { name: '最近新增与洗版' })).toBeInTheDocument();
    expect(screen.getByRole('region', { name: '最近新增与洗版列表' })).toHaveAttribute(
      'tabindex',
      '0'
    );
    expect(screen.getAllByRole('listitem')).toHaveLength(1);

    const summaryBtn = screen.getByRole('button', { name: '简繁内封' });
    const panelId = summaryBtn.getAttribute('aria-controls');
    expect(panelId).toBeTruthy();
    const panel = panelId ? document.getElementById(panelId) : null;
    expect(panel).not.toBeNull();
    expect(panel).toHaveAttribute('data-state', 'closed');

    summaryBtn.focus();
    await user.keyboard('{Enter}');
    expect(summaryBtn).toHaveAttribute('aria-expanded', 'true');
    expect(panel).toHaveAttribute('data-state', 'open');

    // Updating the same record so fullPath equals secondaryLabel collapses the panel cleanly
    rerender(
      <MediaActivitySection
        mediaData={{
          emby_connected: true,
          emby_summaries: [],
          latest_items: [],
          recent_added: [
            {
              ...expandableRec,
              release_summary: '/Anime/Bocchi/Bocchi.S01E01.mkv',
            },
          ],
          recent_deleted: [],
          today_added_count: 1,
          today_deleted_count: 0,
        }}
        loadingMedia={false}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.queryByRole('button', { name: '/Anime/Bocchi/Bocchi.S01E01.mkv' })).toBeNull();
    expect(panel).toHaveAttribute('data-state', 'closed');
  });

  it('guards MediaActivityPosterThumb against whitespace URLs and renders decorative fallbacks for all tones', () => {
    const { container, rerender } = render(
      <MediaActivityPosterThumb url="   " title="Whitespace" tone="add" />
    );
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
    expect(container.firstElementChild).toHaveAttribute('aria-hidden', 'true');

    rerender(<MediaActivityPosterThumb url={null} title="Protected" tone="warn" />);
    expect(container.firstElementChild).toHaveAttribute('aria-hidden', 'true');

    rerender(<MediaActivityPosterThumb url={undefined} title="Deleted" tone="del" />);
    expect(container.firstElementChild).toHaveAttribute('aria-hidden', 'true');

    rerender(
      <MediaActivityPosterThumb
        url="  https://emby.example.com/p.jpg  "
        title="Trimmed"
        tone="add"
      />
    );
    const img = screen.getByRole('img', { name: 'Trimmed' });
    expect(img).toHaveAttribute('src', 'https://emby.example.com/p.jpg');
    expect(img).toHaveAttribute('decoding', 'async');

    rerender(<MediaActivityPosterThumb url="javascript:alert(1)" title="Unsafe" tone="add" />);
    expect(screen.queryByRole('img')).not.toBeInTheDocument();

    rerender(<MediaActivityPosterThumb url="/api/poster/local.jpg" title="   " tone="add" />);
    const decorativeImg = container.querySelector('img');
    expect(decorativeImg).toHaveAttribute('src', '/api/poster/local.jpg');
    expect(decorativeImg).toHaveAttribute('alt', '');
    expect(decorativeImg).toHaveAttribute('aria-hidden', 'true');
  });

  it('handles missing timestamps, non-finite sizes/GC counts, unsafe URLs, empty titles, and long CJK paths accessibly', async () => {
    const longCjkTitle =
      '超长中文剧集名称测试用来验证布局截断不会导致横向溢出或者挤压右侧状态栏显示效果2026特别篇';
    const malformedRec = makeRecord({
      id: 90,
      created_at: 'invalid-date',
      media_title: '   ',
      file_name: '   ',
      rel_path: '',
      task_name: 'Sync Task',
      file_size: Number.POSITIVE_INFINITY,
      meta_gc_count: Number.NaN,
      emby_web_url: 'javascript:alert(1)',
      poster_url: 'javascript:alert(1)',
    });
    const longCjkRec = makeRecord({
      id: 91,
      created_at: '',
      media_title: longCjkTitle,
      file_name: `${longCjkTitle}.S01E01.2160p.mkv`,
      rel_path: `/极长中文目录路径/${longCjkTitle}/${longCjkTitle}.S01E01.2160p.mkv`,
      file_size: -100,
      meta_gc_count: -5,
      emby_web_url: 'https://emby.example.com/item/91',
    });

    const { container } = render(
      <MediaActivitySection
        mediaData={{
          emby_connected: true,
          emby_summaries: [],
          latest_items: [],
          recent_added: [malformedRec, longCjkRec],
          recent_deleted: null as unknown as MediaActivityRecord[],
          today_added_count: 2,
          today_deleted_count: 0,
        }}
        loadingMedia={false}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getByText('未命名媒体')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: '未命名媒体' })).not.toBeInTheDocument();
    expect(screen.getAllByText('-')).toHaveLength(2);
    expect(screen.queryByText(/GC /)).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: longCjkTitle })).toHaveAttribute('title', longCjkTitle);
    expect(screen.getByText('暂无删除与回收记录')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
