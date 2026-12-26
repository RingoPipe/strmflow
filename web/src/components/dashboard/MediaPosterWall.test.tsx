import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { DashboardMediaResp } from '../../types/dashboard';
import { MediaPosterWall } from './MediaPosterWall';

function makeMediaResp(): DashboardMediaResp {
  return {
    emby_connected: true,
    emby_summaries: [],
    latest_items: Array.from({ length: 10 }, (_, idx) => ({
      server_id: 'emby-1',
      server_name: 'Main Emby',
      emby_server_uid: 'uid-1',
      item_id: `item-${idx + 1}`,
      name: `Show ${idx + 1}`,
      item_type: 'Series',
      year: 2026,
      rating: 8.5,
      child_count: 12,
      library_id: 'lib-1',
      library_name: 'Anime',
      date_created: '2026-12-15T10:00:00Z',
      has_primary_image: true,
      poster_url: `https://example.com/p${idx + 1}.jpg`,
      emby_web_url: `https://emby.example.com/item/${idx + 1}`,
    })),
    today_added_count: 0,
    today_deleted_count: 0,
    recent_added: [],
    recent_deleted: [],
  };
}

describe('MediaPosterWall horizontal wheel scroll', () => {
  it('hides native scrollbar and locks vertical wheel to horizontal scroll even at edges', () => {
    const { container } = render(
      <MediaPosterWall
        mediaData={makeMediaResp()}
        loadingMedia={false}
        allLibraries={['Anime']}
        onNavigate={vi.fn()}
      />
    );

    const strip = container.querySelector<HTMLDivElement>('.sf-no-scrollbar');
    expect(strip).not.toBeNull();
    if (!strip) return;

    Object.defineProperty(strip, 'clientWidth', { configurable: true, value: 400 });
    Object.defineProperty(strip, 'scrollWidth', { configurable: true, value: 1200 });
    strip.scrollLeft = 0;

    // Even at start edge, wheel stays locked to horizontal scroll
    const upAtStart = new WheelEvent('wheel', { deltaY: -100, deltaX: 0, cancelable: true });
    strip.dispatchEvent(upAtStart);
    expect(upAtStart.defaultPrevented).toBe(true);
    expect(strip.scrollLeft).toBeLessThanOrEqual(0);

    // Scrolling down translates to horizontal scrollRight
    strip.scrollLeft = 0;
    const downInside = new WheelEvent('wheel', { deltaY: 120, deltaX: 0, cancelable: true });
    strip.dispatchEvent(downInside);
    expect(downInside.defaultPrevented).toBe(true);
    expect(strip.scrollLeft).toBe(120);

    // Horizontal trackpad scroll is not intercepted
    const horizEvent = new WheelEvent('wheel', { deltaY: 5, deltaX: 50, cancelable: true });
    strip.dispatchEvent(horizEvent);
    expect(horizEvent.defaultPrevented).toBe(false);

    // At end edge, wheel stays locked rather than leaking into vertical page scroll
    strip.scrollLeft = 800;
    const downAtEnd = new WheelEvent('wheel', { deltaY: 100, deltaX: 0, cancelable: true });
    strip.dispatchEvent(downAtEnd);
    expect(downAtEnd.defaultPrevented).toBe(true);

    // No-overflow strip ignores wheel events
    Object.defineProperty(strip, 'scrollWidth', { configurable: true, value: 400 });
    fireEvent.wheel(strip, { deltaY: 100, deltaX: 0 });
  });

  it('keeps library filter bar left-anchored in a dedicated toolbar and preserves stable height on empty libraries', async () => {
    const user = userEvent.setup();
    render(
      <MediaPosterWall
        mediaData={makeMediaResp()}
        loadingMedia={false}
        allLibraries={['Anime', 'Music']}
        onNavigate={vi.fn()}
      />
    );

    const toolbar = screen.getByTestId('poster-wall-toolbar');
    expect(toolbar).toHaveClass('justify-between', 'min-h-[34px]');

    const allBtn = screen.getByRole('button', { name: '全部' });
    const animeBtn = screen.getByRole('button', { name: 'Anime' });
    const musicBtn = screen.getByRole('button', { name: 'Music' });
    expect(allBtn).toHaveAttribute('aria-pressed', 'true');
    expect(animeBtn).toHaveAttribute('aria-pressed', 'false');
    expect(musicBtn).toHaveAttribute('aria-pressed', 'false');

    const expandBtn = screen.getByRole('button', { name: '展开全部 (10)' });
    expect(expandBtn).toHaveAttribute('aria-expanded', 'false');

    await user.click(expandBtn);
    expect(screen.getByRole('button', { name: '收起为单行' })).toHaveAttribute(
      'aria-expanded',
      'true'
    );
    await user.click(screen.getByRole('button', { name: '收起为单行' }));
    expect(screen.getByRole('button', { name: '展开全部 (10)' })).toHaveAttribute(
      'aria-expanded',
      'false'
    );

    // Switching to an empty library hides the expand button without unmounting the toolbar or collapsing card height
    await user.click(musicBtn);
    expect(musicBtn).toHaveAttribute('aria-pressed', 'true');
    expect(allBtn).toHaveAttribute('aria-pressed', 'false');
    expect(screen.queryByRole('button', { name: /展开全部|收起为单行/ })).not.toBeInTheDocument();
    expect(screen.getByTestId('poster-wall-toolbar')).toBeInTheDocument();
    expect(screen.getByText('该媒体库暂无入库项目')).toHaveClass('min-h-[214px]');

    // Switching back restores the expand button on the right side
    await user.click(allBtn);
    expect(allBtn).toHaveAttribute('aria-pressed', 'true');
    expect(musicBtn).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByRole('button', { name: '展开全部 (10)' })).toHaveAttribute(
      'aria-expanded',
      'false'
    );
  });

  it('falls back to ALL and resets horizontal scroll when allLibraries removes the active library', async () => {
    const user = userEvent.setup();
    const mediaData = makeMediaResp();
    const { container, rerender } = render(
      <MediaPosterWall
        mediaData={mediaData}
        loadingMedia={false}
        allLibraries={['Anime', 'Music']}
        onNavigate={vi.fn()}
      />
    );

    const strip = container.querySelector<HTMLDivElement>('.sf-no-scrollbar');
    expect(strip).not.toBeNull();
    if (strip) {
      strip.scrollLeft = 240;
    }

    await user.click(screen.getByRole('button', { name: 'Anime' }));
    expect(screen.getByRole('button', { name: 'Anime' })).toHaveAttribute('aria-pressed', 'true');
    if (strip) {
      strip.scrollLeft = 180;
    }

    // Removing the active library while keeping multiple libraries falls back to ALL and resets scrollLeft
    rerender(
      <MediaPosterWall
        mediaData={mediaData}
        loadingMedia={false}
        allLibraries={['Movies', 'Music']}
        onNavigate={vi.fn()}
      />
    );
    expect(screen.getByRole('button', { name: '全部' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Movies' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByRole('button', { name: '展开全部 (10)' })).toBeInTheDocument();
    const updatedStrip = container.querySelector<HTMLDivElement>('.sf-no-scrollbar');
    expect(updatedStrip?.scrollLeft).toBe(0);

    // Selecting an empty library and shrinking allLibraries to 1 hides the toolbar without trapping an empty wall
    await user.click(screen.getByRole('button', { name: 'Music' }));
    expect(screen.getByText('该媒体库暂无入库项目')).toBeInTheDocument();

    rerender(
      <MediaPosterWall
        mediaData={mediaData}
        loadingMedia={false}
        allLibraries={['Anime']}
        onNavigate={vi.fn()}
      />
    );
    expect(screen.queryByTestId('poster-wall-toolbar')).not.toBeInTheDocument();
    expect(screen.queryByText('该媒体库暂无入库项目')).not.toBeInTheDocument();
    expect(screen.getByText('Show 1')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '展开全部 (10)' })).toHaveAttribute(
      'aria-expanded',
      'false'
    );
  });

  it('uses full-opacity text-ink-muted on fallback poster library labels', () => {
    const mediaData = makeMediaResp();
    mediaData.latest_items = [
      {
        ...mediaData.latest_items[0],
        poster_url: '',
        has_primary_image: false,
        library_name: 'Anime',
      },
    ];

    const { container } = render(
      <MediaPosterWall
        mediaData={mediaData}
        loadingMedia={false}
        allLibraries={['Anime']}
        onNavigate={vi.fn()}
      />
    );

    const fallbackLabel = screen.getByText('Anime');
    expect(fallbackLabel).toHaveClass('text-ink-muted');
    expect(fallbackLabel.className).not.toContain('text-ink-muted/80');
    expect(container.innerHTML).not.toContain('text-ink-muted/80');
  });

  it('renders loading skeleton and disconnected Emby state with navigation CTA', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();

    const { container, rerender } = render(
      <MediaPosterWall
        mediaData={null}
        loadingMedia={true}
        allLibraries={[]}
        onNavigate={onNavigate}
      />
    );
    const loadingStatus = screen.getByRole('status');
    expect(loadingStatus).toHaveAttribute('aria-busy', 'true');
    expect(container.querySelectorAll('.aspect-\\[2\\/3\\]').length).toBe(8);

    rerender(
      <MediaPosterWall
        mediaData={{ ...makeMediaResp(), emby_connected: false }}
        loadingMedia={false}
        allLibraries={[]}
        onNavigate={onNavigate}
      />
    );
    expect(screen.getByText('暂未连接到 Emby 媒体服务器')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '前往配置 Emby' }));
    expect(onNavigate).toHaveBeenCalledWith('emby');
  });

  it('handles broken poster image fallback, public host link, and Movie metadata formatting', async () => {
    const mediaData = makeMediaResp();
    mediaData.emby_summaries = [
      {
        server_id: 'emby-1',
        server_name: 'Main Emby',
        public_host: 'https://emby.example.com',
        emby_server_uid: 'uid-1',
        movie_count: 1,
        series_count: 0,
        episode_count: 0,
        libraries: [],
      },
    ];
    mediaData.latest_items = [
      {
        ...mediaData.latest_items[0],
        name: 'Broken Movie',
        item_type: 'Movie',
        year: null,
        rating: 0,
        child_count: 0,
        emby_web_url: '',
      },
      {
        ...mediaData.latest_items[1],
        name: 'Year Non-Link Movie',
        item_type: 'Movie',
        year: 2024,
        rating: 0,
        child_count: 0,
        library_name: 'Movies',
        emby_web_url: '',
      },
    ];

    const { container } = render(
      <MediaPosterWall
        mediaData={mediaData}
        loadingMedia={false}
        allLibraries={['Anime']}
        onNavigate={vi.fn()}
      />
    );

    const embyLink = screen.getByRole('link', { name: '打开 Emby' });
    expect(embyLink).toHaveAttribute('href', 'https://emby.example.com');
    expect(screen.queryByRole('link', { name: /Broken Movie/ })).not.toBeInTheDocument();
    expect(screen.getByText('-')).toHaveAttribute('aria-hidden', 'true');
    expect(screen.getByText('年份未知')).toHaveClass('sr-only');
    expect(screen.getByText('2024')).toBeInTheDocument();
    expect(screen.getByText('年')).toHaveClass('sr-only');
    expect(screen.getAllByText('电影')).toHaveLength(2);
    expect(container.querySelector('span[aria-label]')).toBeNull();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    const img = screen.getByRole('img', { name: 'Broken Movie' });
    fireEvent.error(img);
    expect(screen.queryByRole('img', { name: 'Broken Movie' })).not.toBeInTheDocument();
    expect(screen.getByText('Anime')).toBeInTheDocument();
  });

  it('passes axe accessibility checks with toolbar, poster links, and empty states', async () => {
    const { container } = render(
      <MediaPosterWall
        mediaData={makeMediaResp()}
        loadingMedia={false}
        allLibraries={['Anime', 'Movies']}
        onNavigate={vi.fn()}
      />
    );

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('isolates poster errors by server_id+item_id and recovers when poster_url updates', () => {
    const mediaData = makeMediaResp();
    mediaData.latest_items = [
      {
        ...mediaData.latest_items[0],
        server_id: 'emby-1',
        item_id: 'shared-id',
        name: 'Server 1 Show',
        poster_url: 'https://example.com/s1-broken.jpg',
      },
      {
        ...mediaData.latest_items[0],
        server_id: 'emby-2',
        item_id: 'shared-id',
        name: 'Server 2 Show',
        poster_url: 'https://example.com/s2-ok.jpg',
      },
    ];

    const { rerender } = render(
      <MediaPosterWall
        mediaData={mediaData}
        loadingMedia={false}
        allLibraries={['Anime']}
        onNavigate={vi.fn()}
      />
    );

    const img1 = screen.getByRole('img', { name: 'Server 1 Show' });
    fireEvent.error(img1);

    expect(screen.queryByRole('img', { name: 'Server 1 Show' })).not.toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Server 2 Show' })).toHaveAttribute(
      'src',
      'https://example.com/s2-ok.jpg'
    );

    const updatedData: DashboardMediaResp = {
      ...mediaData,
      latest_items: [
        {
          ...mediaData.latest_items[0],
          poster_url: 'https://example.com/s1-recovered.jpg',
        },
        mediaData.latest_items[1],
      ],
    };

    rerender(
      <MediaPosterWall
        mediaData={updatedData}
        loadingMedia={false}
        allLibraries={['Anime']}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getByRole('img', { name: 'Server 1 Show' })).toHaveAttribute(
      'src',
      'https://example.com/s1-recovered.jpg'
    );
  });

  it('treats whitespace-only poster_url as missing and attaches wheel listener after disconnected-to-connected transition', () => {
    const disconnectedData: DashboardMediaResp = {
      ...makeMediaResp(),
      emby_connected: false,
    };

    const { container, rerender } = render(
      <MediaPosterWall
        mediaData={disconnectedData}
        loadingMedia={false}
        allLibraries={['Anime']}
        onNavigate={vi.fn()}
      />
    );

    const connectedData = makeMediaResp();
    connectedData.latest_items[0] = {
      ...connectedData.latest_items[0],
      name: 'Whitespace Poster',
      poster_url: '   ',
    };

    rerender(
      <MediaPosterWall
        mediaData={connectedData}
        loadingMedia={false}
        allLibraries={['Anime']}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.queryByRole('img', { name: 'Whitespace Poster' })).not.toBeInTheDocument();

    const strip = container.querySelector<HTMLDivElement>('.sf-no-scrollbar');
    expect(strip).not.toBeNull();
    if (!strip) return;

    Object.defineProperty(strip, 'clientWidth', { configurable: true, value: 300 });
    Object.defineProperty(strip, 'scrollWidth', { configurable: true, value: 1200 });
    strip.scrollLeft = 0;

    const wheelEv = new WheelEvent('wheel', { deltaY: 90, deltaX: 0, cancelable: true });
    strip.dispatchEvent(wheelEv);
    expect(wheelEv.defaultPrevented).toBe(true);
    expect(strip.scrollLeft).toBe(90);
  });

  it('supports keyboard controls, exposes aria-controls and list semantics, and passes axe in expanded/disconnected/empty states', async () => {
    const user = userEvent.setup();
    const mediaData = makeMediaResp();
    const { container, rerender } = render(
      <MediaPosterWall
        mediaData={mediaData}
        loadingMedia={false}
        allLibraries={['Anime', 'Music']}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getByRole('region', { name: '媒体库海报墙' })).toBeInTheDocument();
    const list = screen.getByRole('list', { name: '媒体库海报列表' });
    expect(screen.getAllByRole('listitem')).toHaveLength(10);

    const expandBtn = screen.getByRole('button', { name: '展开全部 (10)' });
    expect(expandBtn).toHaveAttribute('aria-controls', list.id);

    expandBtn.focus();
    await user.keyboard('{Enter}');
    expect(screen.getByRole('button', { name: '收起为单行' })).toHaveAttribute(
      'aria-expanded',
      'true'
    );

    let results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    const musicBtn = screen.getByRole('button', { name: 'Music' });
    musicBtn.focus();
    await user.keyboard(' ');
    expect(screen.getByText('该媒体库暂无入库项目')).toBeInTheDocument();

    results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(
      <MediaPosterWall
        mediaData={{ ...mediaData, emby_connected: false }}
        loadingMedia={false}
        allLibraries={[]}
        onNavigate={vi.fn()}
      />
    );

    results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('sanitizes unsafe URLs, guards non-finite rating/year/child_count, and truncates long CJK library names', async () => {
    const longLib = '这是一个非常非常长的中文媒体库分类名称用于验证筛选按钮不会溢出';
    const mediaData = makeMediaResp();
    mediaData.emby_summaries = [
      {
        server_id: 'emby-1',
        server_name: 'Unsafe Host',
        public_host: 'javascript:alert(1)',
        emby_server_uid: 'uid-1',
        movie_count: 1,
        series_count: 0,
        episode_count: 0,
        libraries: [],
      },
    ];
    mediaData.latest_items = [
      {
        ...mediaData.latest_items[0],
        name: '   ',
        item_type: 'Series',
        year: Number.NaN,
        rating: Number.POSITIVE_INFINITY,
        child_count: Number.POSITIVE_INFINITY,
        library_name: longLib,
        poster_url: 'javascript:alert(1)',
        emby_web_url: 'javascript:alert(1)',
      },
    ];

    const { container } = render(
      <MediaPosterWall
        mediaData={mediaData}
        loadingMedia={false}
        allLibraries={[longLib, 'Movies']}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.queryByRole('link', { name: '打开 Emby' })).not.toBeInTheDocument();
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
    expect(screen.getByText('未命名项目')).toBeInTheDocument();
    expect(screen.queryByText(/Infinity/)).not.toBeInTheDocument();
    expect(screen.getByText('年份未知')).toHaveClass('sr-only');

    const longLibBtn = screen.getByRole('button', { name: longLib });
    expect(longLibBtn).toHaveAttribute('title', longLib);
    expect(longLibBtn).toHaveClass('max-w-[12rem]');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
