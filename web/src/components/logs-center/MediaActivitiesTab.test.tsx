import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { MediaActivityRecord } from '../../types/dashboard';
import { MediaActivitiesTab } from './MediaActivitiesTab';

function makeRecord(overrides: Partial<MediaActivityRecord> = {}): MediaActivityRecord {
  return {
    id: 1,
    created_at: '2026-01-02T12:00:00Z',
    task_id: 'task-1',
    task_name: 'Shows Sync',
    action: 'added',
    media_title: 'Andor',
    episode_label: 'S01E01',
    file_name: 'Andor.S01E01.mkv',
    rel_path: 'Shows/Andor/S01E01.strm',
    file_size: 1024,
    meta_gc_count: 0,
    poster_url: '',
    emby_web_url: '',
    ...overrides,
  };
}

function renderTab(overrides: Partial<React.ComponentProps<typeof MediaActivitiesTab>> = {}) {
  const onMediaKindFilterChange = vi.fn();
  const onMediaSearchChange = vi.fn();

  const view = render(
    <div>
      <button id="tab-media" type="button">
        媒体增删明细
      </button>
      <MediaActivitiesTab
        panelId="panel-media"
        labelledBy="tab-media"
        activities={[]}
        mediaKindFilter="ALL"
        mediaSearch=""
        onMediaKindFilterChange={onMediaKindFilterChange}
        onMediaSearchChange={onMediaSearchChange}
        {...overrides}
      />
    </div>
  );

  return { ...view, onMediaKindFilterChange, onMediaSearchChange };
}

describe('MediaActivitiesTab', () => {
  it('renders empty state and wires kind filter buttons and search input', async () => {
    const user = userEvent.setup();
    const { onMediaKindFilterChange, onMediaSearchChange } = renderTab();

    expect(screen.getByRole('tabpanel', { name: '媒体增删明细' })).toHaveAttribute(
      'id',
      'panel-media'
    );
    expect(screen.getByText('暂无匹配的媒体增删记录')).toBeInTheDocument();

    expect(screen.getByRole('button', { name: '全部动态' })).toHaveAttribute(
      'aria-pressed',
      'true'
    );
    await user.click(screen.getByRole('button', { name: '仅新增/洗版' }));
    expect(onMediaKindFilterChange).toHaveBeenCalledWith('added');

    await user.click(screen.getByRole('button', { name: '仅删除/回收' }));
    expect(onMediaKindFilterChange).toHaveBeenCalledWith('deleted');

    await user.type(screen.getByLabelText('按剧名、文件名或任务搜索'), 'Dune');
    expect(onMediaSearchChange).toHaveBeenCalled();
  });

  it('renders added, updated, deleted, folder_deleted, and spared activities with posters, links, and GC counts', async () => {
    const activities: MediaActivityRecord[] = [
      makeRecord({
        id: 1,
        action: 'added',
        media_title: 'Andor',
        episode_label: 'S01E01',
        poster_url: 'https://img.example.com/andor.jpg',
        emby_web_url: 'https://emby.example.com/item/1',
        task_name: 'Shows Sync',
      }),
      makeRecord({
        id: 2,
        action: 'updated',
        media_title: 'Dune',
        episode_label: '',
        rel_path: 'Movies/Dune.strm',
        task_name: 'Movies Sync',
      }),
      makeRecord({
        id: 3,
        action: 'deleted',
        media_title: '',
        file_name: 'OldShow.S01E02.mkv',
        rel_path: '',
        episode_label: 'S01E02',
        meta_gc_count: 3,
        poster_url: 'https://img.example.com/oldshow.jpg',
      }),
      makeRecord({
        id: 4,
        action: 'folder_deleted',
        media_title: 'Archived Series',
        episode_label: '',
        rel_path: 'Shows/Archived',
      }),
      makeRecord({
        id: 5,
        action: 'spared',
        media_title: 'Protected Movie',
        episode_label: '',
        rel_path: 'Movies/Protected.strm',
      }),
    ];

    const { container } = renderTab({ activities, mediaKindFilter: 'added' });

    const poster = screen.getByRole('img', { name: 'Andor' });
    expect(poster).toHaveAttribute('src', 'https://img.example.com/andor.jpg');
    expect(screen.getByRole('img', { name: 'OldShow.S01E02.mkv' })).toHaveAttribute(
      'src',
      'https://img.example.com/oldshow.jpg'
    );

    const link = screen.getByRole('link', { name: 'Andor' });
    expect(link).toHaveAttribute('href', 'https://emby.example.com/item/1');
    expect(link).toHaveAttribute('target', '_blank');
    expect(link).toHaveAttribute('rel', 'noreferrer');

    expect(screen.getByText('新增入库')).toBeInTheDocument();
    expect(screen.getByText('洗版更新')).toBeInTheDocument();
    expect(screen.getByText('单集移除')).toBeInTheDocument();
    expect(screen.getByText('整目录合并移除')).toBeInTheDocument();
    expect(screen.getByText('同名保护')).toBeInTheDocument();
    expect(screen.getByText('同步回收 3 个孤儿元数据')).toBeInTheDocument();
    expect(screen.getAllByText('OldShow.S01E02.mkv')).toHaveLength(2);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('reveals long CJK activity path via PathDisplay disclosure', async () => {
    const user = userEvent.setup();
    const longRelPath =
      '番剧/2025春季新番/[Sakurato] 葬送的芙莉莲 Sousou no Frieren/[Sakurato] 葬送的芙莉莲 - S01E27 [CHS_JPN].strm';

    renderTab({
      activities: [makeRecord({ id: 9, media_title: '葬送的芙莉莲', rel_path: longRelPath })],
    });

    const pathBtn = screen.getByRole('button', { name: longRelPath });
    expect(pathBtn.querySelector('[data-path-tail]')?.textContent).toContain('S01E27');
    await user.click(pathBtn);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(longRelPath);
  });

  it('pre-mounts a polite live region that suppresses initial/loading chatter and announces filtered counts without moving focus', async () => {
    vi.useFakeTimers();
    try {
      const rec1 = makeRecord({ id: 1, media_title: 'Andor' });
      const rec2 = makeRecord({ id: 2, media_title: 'Dune' });
      const onMediaKindFilterChange = vi.fn();
      const onMediaSearchChange = vi.fn();

      const { rerender } = render(
        <div>
          <button id="tab-media" type="button">
            媒体增删明细
          </button>
          <MediaActivitiesTab
            panelId="panel-media"
            labelledBy="tab-media"
            loading={true}
            activities={[]}
            mediaKindFilter="ALL"
            mediaSearch=""
            onMediaKindFilterChange={onMediaKindFilterChange}
            onMediaSearchChange={onMediaSearchChange}
          />
        </div>
      );

      const liveRegion = screen
        .getAllByRole('status')
        .find((el) => el.getAttribute('aria-busy') !== 'true');
      expect(liveRegion).toBeDefined();
      expect(liveRegion).toHaveAttribute('aria-live', 'polite');
      expect(liveRegion).toHaveAttribute('aria-atomic', 'true');
      expect(liveRegion).toHaveTextContent('');

      rerender(
        <div>
          <button id="tab-media" type="button">
            媒体增删明细
          </button>
          <MediaActivitiesTab
            panelId="panel-media"
            labelledBy="tab-media"
            loading={false}
            activities={[rec1, rec2]}
            mediaKindFilter="ALL"
            mediaSearch=""
            onMediaKindFilterChange={onMediaKindFilterChange}
            onMediaSearchChange={onMediaSearchChange}
          />
        </div>
      );

      act(() => {
        vi.advanceTimersByTime(300);
      });
      expect(liveRegion).toHaveTextContent('');

      const searchInput = screen.getByLabelText('按剧名、文件名或任务搜索');
      searchInput.focus();
      expect(document.activeElement).toBe(searchInput);

      rerender(
        <div>
          <button id="tab-media" type="button">
            媒体增删明细
          </button>
          <MediaActivitiesTab
            panelId="panel-media"
            labelledBy="tab-media"
            loading={false}
            activities={[rec1]}
            mediaKindFilter="ALL"
            mediaSearch="Andor"
            onMediaKindFilterChange={onMediaKindFilterChange}
            onMediaSearchChange={onMediaSearchChange}
          />
        </div>
      );

      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
      });
      expect(liveRegion).toHaveTextContent('当前显示 1 条媒体增删记录');
      expect(document.activeElement).toBe(searchInput);

      rerender(
        <div>
          <button id="tab-media" type="button">
            媒体增删明细
          </button>
          <MediaActivitiesTab
            panelId="panel-media"
            labelledBy="tab-media"
            loading={false}
            activities={[]}
            mediaKindFilter="ALL"
            mediaSearch="NoMatch"
            onMediaKindFilterChange={onMediaKindFilterChange}
            onMediaSearchChange={onMediaSearchChange}
          />
        </div>
      );

      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
      });
      expect(liveRegion).toHaveTextContent('暂无匹配的媒体增删记录');
      expect(document.activeElement).toBe(searchInput);
    } finally {
      vi.useRealTimers();
    }
  });

  it('rejects unsafe emby_web_url and poster_url schemes, allows relative posters, and falls back when a poster fails to load', () => {
    const activities: MediaActivityRecord[] = [
      makeRecord({
        id: 1,
        media_title: 'Unsafe Link Item',
        emby_web_url: 'javascript:alert(1)',
        poster_url: 'javascript:alert(2)',
      }),
      makeRecord({
        id: 2,
        media_title: 'Protocol Relative Poster',
        emby_web_url: 'data:text/html,<script>alert(1)</script>',
        poster_url: '//evil.example.com/poster.jpg',
      }),
      makeRecord({
        id: 3,
        media_title: 'Relative Poster Item',
        poster_url: '/api/posters/item-3.jpg',
        emby_web_url: 'not-a-valid-url',
      }),
    ];

    renderTab({ activities });

    expect(screen.queryByRole('link')).not.toBeInTheDocument();
    expect(screen.getByText('Unsafe Link Item')).toBeInTheDocument();
    expect(screen.getByText('Protocol Relative Poster')).toBeInTheDocument();

    const relPoster = screen.getByRole('img', { name: 'Relative Poster Item' });
    expect(relPoster).toHaveAttribute('src', '/api/posters/item-3.jpg');

    fireEvent.error(relPoster);
    expect(screen.queryByRole('img', { name: 'Relative Poster Item' })).not.toBeInTheDocument();
  });
});
