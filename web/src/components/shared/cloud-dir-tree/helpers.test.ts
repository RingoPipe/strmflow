import { describe, expect, it, vi } from 'vitest';
import { formatDirectoryActionLabels, mapBreadcrumbsToNavItems } from './types';

describe('cloud-dir-tree helpers', () => {
  it('maps breadcrumbs to BreadcrumbNav items and delegates click handlers', () => {
    const onNavigate = vi.fn();
    const crumbs = [
      { id: 'root', name: 'Media Drive' },
      { id: 'sub', name: 'Movies' },
    ];

    const navItems = mapBreadcrumbsToNavItems(crumbs, onNavigate);
    expect(navItems).toHaveLength(2);
    expect(navItems[0]).toMatchObject({ key: 'root', label: 'Media Drive' });
    expect(navItems[1]).toMatchObject({ key: 'sub', label: 'Movies' });

    navItems[1].onClick();
    expect(onNavigate).toHaveBeenCalledWith(crumbs[1]);
  });

  it('returns an empty list when breadcrumbs is empty', () => {
    const onNavigate = vi.fn();
    expect(mapBreadcrumbsToNavItems([], onNavigate)).toEqual([]);
    expect(onNavigate).not.toHaveBeenCalled();
  });

  it('formats accessible action labels for directory rows', () => {
    expect(formatDirectoryActionLabels('Anime', '进入下级')).toEqual({
      selectAriaLabel: '选择 Anime',
      enterAriaLabel: '进入下级 Anime',
    });
    expect(formatDirectoryActionLabels('[4K] 动漫/剧集', '打开')).toEqual({
      selectAriaLabel: '选择 [4K] 动漫/剧集',
      enterAriaLabel: '打开 [4K] 动漫/剧集',
    });
  });
});
