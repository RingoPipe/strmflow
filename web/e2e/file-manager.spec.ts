import { expect, test } from '@playwright/test';
import { fulfillJson, installMockApi } from './fixtures';

test.describe('Virtualized FilePaneTable in real Chromium', () => {
  test('measures real row heights, scrolls virtualized rows, sorts by size, and supports range selection', async ({
    page,
  }) => {
    const entries = [
      {
        id: '/data/strm/00-Archive',
        name: '00-Archive',
        path: '/data/strm/00-Archive',
        parent_id: '/data/strm',
        is_dir: true,
        size: 0,
        modified_time: 1700000000,
        ext: '',
        media_kind: 'dir',
      },
      ...Array.from({ length: 120 }, (_, i) => {
        const num = String(i + 1).padStart(3, '0');
        return {
          id: `/data/strm/Movie-${num}.mkv`,
          name: `Movie-${num}.mkv`,
          path: `/data/strm/Movie-${num}.mkv`,
          parent_id: '/data/strm',
          is_dir: false,
          size: (i + 1) * 1024 * 1024,
          modified_time: 1700000000 + i * 60,
          ext: '.mkv',
          media_kind: 'video',
        };
      }),
    ];

    await installMockApi(page, {
      customHandler: async (route, _method, pathname) => {
        if (pathname === '/api/fm/media') {
          await fulfillJson(route, [
            {
              id: 'local:/data/strm',
              medium: 'local',
              group: 'local',
              drive_id: '',
              label: 'STRM 输出',
              subtitle: '/data/strm',
              root_path: '/data/strm',
              read_only: false,
              removable: false,
              exists: true,
            },
          ]);
          return true;
        }
        if (pathname === '/api/fm/list') {
          await fulfillJson(route, {
            medium: 'local',
            drive_id: '',
            current_path: '/data/strm',
            current_id: '/data/strm',
            read_only: false,
            live: false,
            breadcrumbs: [{ id: '/data/strm', name: 'strm', path: '/data/strm' }],
            entries,
          });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    await page
      .locator('aside nav[aria-label="主导航"] button', { hasText: '文件管理' })
      .first()
      .click();
    await expect(page.getByRole('heading', { level: 1, name: '文件管理' })).toBeVisible();

    const firstRow = page.locator('tbody tr[data-index="0"]');
    await expect(firstRow).toBeVisible();
    await expect(firstRow).toContainText('00-Archive');

    // Verify real ResizeObserver geometry (non-zero row height) and virtual windowing (< 121 rows)
    const rowBox = await firstRow.boundingBox();
    expect(rowBox).not.toBeNull();
    expect(rowBox!.height).toBeGreaterThanOrEqual(24);

    const renderedCount = await page.locator('tbody tr[data-index]').count();
    expect(renderedCount).toBeGreaterThan(5);
    expect(renderedCount).toBeLessThan(entries.length);

    // Scroll container to reveal later virtualized rows
    const scrollBox = page.locator('table').locator('..');
    await scrollBox.evaluate((el) => {
      el.scrollTop = 2800;
    });
    await expect(page.getByText('Movie-070.mkv')).toBeVisible();

    // Sort by size (descending): largest file Movie-120.mkv appears right after the folder
    await page.getByRole('button', { name: '大小' }).click();
    const secondRowAfterSort = page.locator('tbody tr[data-index="1"]');
    await expect(secondRowAfterSort).toContainText('Movie-120.mkv');

    // Click row 1 then Shift+click row 3 -> 3 items selected
    await secondRowAfterSort.click();
    await page.locator('tbody tr[data-index="3"]').click({ modifiers: ['Shift'] });
    await expect(page.locator('tbody tr input[type="checkbox"]:checked')).toHaveCount(3);
  });
});
