import { expect, test } from '@playwright/test';
import { installMockApi } from './fixtures';

test.describe('Lazy tab navigation and panel ErrorBoundary isolation', () => {
  test('navigates across lazy tabs, isolates chunk load failure inside main, and recovers on tab switch', async ({
    page,
  }) => {
    await installMockApi(page);

    // Abort the lazy StoragePanel chunk to simulate a real network/deploy chunk failure
    await page.route('**/assets/StoragePanel*.js', (route) => route.abort('failed'));

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    const sidebar = page.locator('aside nav[aria-label="主导航"]');

    // Navigate to a healthy lazy tab first
    await sidebar.locator('button', { hasText: '同步任务' }).first().click();
    await expect(page.getByRole('heading', { level: 1, name: '同步任务' })).toBeVisible();

    // Navigate to StoragePanel whose chunk request aborts -> caught by panel-scoped ErrorBoundary
    await sidebar.locator('button', { hasText: '挂载与缓存' }).first().click();
    await expect(
      page.getByRole('heading', { level: 2, name: '当前面板加载或渲染失败' })
    ).toBeVisible();

    // Sidebar and top header remain mounted and interactive
    await expect(sidebar).toBeVisible();
    await expect(page.getByRole('heading', { level: 1, name: '挂载与缓存' })).toBeVisible();

    // Switching to another tab clears the panel error boundary automatically
    await sidebar.locator('button', { hasText: '仪表盘' }).first().click();
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();
    await expect(
      page.getByRole('heading', { level: 2, name: '当前面板加载或渲染失败' })
    ).toHaveCount(0);
  });
});
