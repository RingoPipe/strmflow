import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { DashboardMediaResp } from '../../types';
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

    const strip = container.querySelector('.sf-no-scrollbar') as HTMLDivElement | null;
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
    expect(screen.getByRole('button', { name: '展开全部 (10)' })).toBeInTheDocument();

    // Switching to an empty library hides the expand button without unmounting the toolbar or collapsing card height
    await user.click(screen.getByRole('button', { name: 'Music' }));
    expect(screen.queryByRole('button', { name: /展开全部|收起为单行/ })).not.toBeInTheDocument();
    expect(screen.getByTestId('poster-wall-toolbar')).toBeInTheDocument();
    expect(screen.getByText('该媒体库暂无入库项目')).toHaveClass('min-h-[214px]');

    // Switching back restores the expand button on the right side
    await user.click(screen.getByRole('button', { name: '全部' }));
    expect(screen.getByRole('button', { name: '展开全部 (10)' })).toBeInTheDocument();
  });
});
