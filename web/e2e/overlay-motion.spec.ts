import { expect, test, type Locator } from '@playwright/test';
import { buildMockFmEntry, fulfillJson, installMockApi } from './fixtures';

async function waitForElementAnimations(locator: Locator): Promise<void> {
  await locator.evaluate(async (el) => {
    const animations = el.getAnimations();
    await Promise.allSettled(animations.map((animation) => animation.finished));
  });
}

test.describe('Overlay centering and motion normalization', () => {
  test.use({ viewport: { width: 1280, height: 800 } });

  test('centers CommandPalette within 1px of viewport center and keeps single animate-view-enter ancestor on navigation', async ({
    page,
  }) => {
    await installMockApi(page);
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await sidebar.locator('button', { hasText: '同步任务' }).first().click();
    await expect(page.getByRole('heading', { level: 1, name: '同步任务' })).toBeVisible();

    await expect(page.locator('#main-content .animate-view-enter')).toHaveCount(1);

    await page.getByRole('button', { name: '跳转或执行命令...' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toBeVisible();

    await waitForElementAnimations(dialog);
    const box = await dialog.boundingBox();
    expect(box).not.toBeNull();
    const expectedCenterLeft = (1280 - box!.width) / 2;
    expect(Math.abs(box!.x - expectedCenterLeft)).toBeLessThanOrEqual(1);

    await page.mouse.click(20, 20);
    await expect(dialog).toHaveCount(0);
  });

  test('keeps FloatingActionDock horizontally centered at initial render and after enter animation settles without horizontal snap', async ({
    page,
  }) => {
    const entries = Array.from({ length: 12 }, (_, i) =>
      buildMockFmEntry(`Item-${i + 1}.mkv`, {
        size: (i + 1) * 1024 * 1024,
        modified_time: 1700000000 + i * 60,
      })
    );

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
    await firstRow.click();

    const dock = page.getByRole('region', { name: '已选文件批量操作' });
    await expect(dock).toBeVisible();

    const initialBox = await dock.boundingBox();
    expect(initialBox).not.toBeNull();
    const initialCenterX = initialBox!.x + initialBox!.width / 2;
    expect(Math.abs(initialCenterX - 640)).toBeLessThanOrEqual(1);

    await waitForElementAnimations(dock);
    const settledBox = await dock.boundingBox();
    expect(settledBox).not.toBeNull();
    const settledCenterX = settledBox!.x + settledBox!.width / 2;
    expect(Math.abs(settledCenterX - 640)).toBeLessThanOrEqual(1);
    expect(Math.abs(settledCenterX - initialCenterX)).toBeLessThanOrEqual(1);
  });

  test('supports roving arrow-key navigation in the AppHeader theme preset PopoverMenu', async ({
    page,
  }) => {
    await installMockApi(page);
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    await page.getByRole('button', { name: /选择主题配色/ }).click();
    const menu = page.getByRole('menu', { name: '界面主题配色' });
    await expect(menu).toBeVisible();

    const items = menu.getByRole('menuitemradio');
    await expect(items).toHaveCount(5);
    await expect(items.first()).toBeFocused();

    await page.keyboard.press('ArrowDown');
    await expect(items.nth(1)).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(items.first()).toBeFocused();
  });
});
