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

    // Navigate to StoragePanel whose chunk request aborts -> caught by PanelErrorBoundary
    await sidebar.locator('button', { hasText: '挂载与缓存' }).first().click();
    await expect(
      page.getByRole('heading', { level: 2, name: '挂载与缓存 加载失败' })
    ).toBeVisible();

    // Sidebar and top header remain mounted and interactive
    await expect(sidebar).toBeVisible();
    await expect(page.locator('header [aria-current="page"]')).toHaveText('挂载与缓存');

    // Switching to another tab clears the panel error boundary automatically
    await sidebar.locator('button', { hasText: '仪表盘' }).first().click();
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();
    await expect(page.getByRole('heading', { level: 2, name: '挂载与缓存 加载失败' })).toHaveCount(
      0
    );
  });

  test('recovers from lazy chunk load failure when clicking retry after network recovers', async ({
    page,
  }) => {
    await installMockApi(page);

    let failStorageChunk = true;
    await page.route('**/assets/StoragePanel*.js', async (route) => {
      if (failStorageChunk) {
        await route.abort('failed');
        return;
      }
      await route.continue();
    });

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await sidebar.locator('button', { hasText: '挂载与缓存' }).first().click();

    const errorAlert = page.getByRole('alert', { name: '挂载与缓存 加载失败' });
    await expect(errorAlert).toBeVisible();

    failStorageChunk = false;
    await errorAlert.getByRole('button', { name: '重试加载' }).click();
    await expect(page.getByRole('heading', { level: 1, name: '挂载与缓存' })).toBeVisible();
    await expect(page.getByRole('heading', { level: 2, name: '挂载与缓存 加载失败' })).toHaveCount(
      0
    );
  });

  test('supports CommandPalette keyboard navigation, empty search state, and focus restoration', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    await installMockApi(page);
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    const triggerBtn = page.getByRole('button', { name: '跳转或执行命令...' });
    await triggerBtn.focus();
    await expect(triggerBtn).toBeFocused();

    // Open CommandPalette via keyboard shortcut and verify combobox auto-focus.
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog');
    await expect(dialog).toBeVisible();
    const combobox = dialog.getByRole('combobox', { name: '搜索命令' });
    await expect(combobox).toBeFocused();
    await expect(combobox).toHaveAttribute('aria-expanded', 'true');

    // Non-matching query renders empty status state and collapses listbox.
    await combobox.fill('zzz-no-matching-command');
    await expect(combobox).toHaveAttribute('aria-expanded', 'false');
    await expect(dialog.getByRole('status')).toContainText('未找到匹配的模块或命令');

    // Pressing Escape closes the palette and restores focus to the trigger button.
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(triggerBtn).toBeFocused();

    // Reopen via keyboard, move selection with Arrow keys, and execute navigation with Enter.
    await page.keyboard.press('Control+k');
    await expect(dialog).toBeVisible();
    await expect(combobox).toBeFocused();
    await expect(combobox).toHaveAttribute('aria-activedescendant', /.+/);
    const initialActiveId = await combobox.getAttribute('aria-activedescendant');
    expect(initialActiveId).toBeTruthy();

    await page.keyboard.press('ArrowDown');
    await expect(combobox).not.toHaveAttribute('aria-activedescendant', initialActiveId!);
    await page.keyboard.press('ArrowUp');
    await expect(combobox).toHaveAttribute('aria-activedescendant', initialActiveId!);

    await combobox.fill('执行记录');
    await expect(dialog.getByRole('option', { name: /执行记录/ })).toBeVisible();
    await page.keyboard.press('Enter');
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole('heading', { level: 1, name: '执行记录' })).toBeVisible();

    expect(pageErrors).toEqual([]);
  });
});
