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

  it('formats accessible action labels for directory rows', () => {
    expect(formatDirectoryActionLabels('Anime', '进入下级')).toEqual({
      selectAriaLabel: '选择 Anime',
      enterAriaLabel: '进入下级 Anime',
    });
  });
});
