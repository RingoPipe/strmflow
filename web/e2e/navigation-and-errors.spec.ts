import { expect, test } from '@playwright/test';
import { getDesktopNav, installMockApi, navigateDesktopModule } from './fixtures';

test.describe('Lazy tab navigation and panel ErrorBoundary isolation', () => {
  test('navigates across lazy tabs, isolates chunk load failure inside main, and recovers on tab switch', async ({
    page,
  }) => {
    await installMockApi(page);

    // Abort the lazy StoragePanel chunk to simulate a real network/deploy chunk failure
    await page.route('**/assets/StoragePanel*.js', (route) => route.abort('failed'));

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    const sidebar = getDesktopNav(page);

    // Navigate to a healthy lazy tab via keyboard Enter and verify aria-current updates.
    const tasksNavBtn = sidebar.getByRole('button', { name: '同步任务' });
    await tasksNavBtn.focus();
    await expect(tasksNavBtn).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('heading', { level: 1, name: '同步任务' })).toBeVisible();
    await expect(tasksNavBtn).toHaveAttribute('aria-current', 'page');

    // Navigate to StoragePanel whose chunk request aborts -> caught by PanelErrorBoundary
    await navigateDesktopModule(page, '挂载与缓存');
    await expect(
      page.getByRole('heading', { level: 2, name: '挂载与缓存 加载失败' })
    ).toBeVisible();

    // Sidebar and top header remain mounted and interactive
    await expect(sidebar).toBeVisible();
    await expect(page.locator('header [aria-current="page"]')).toHaveText('挂载与缓存');

    // Switching to another tab clears the panel error boundary automatically
    await navigateDesktopModule(page, '仪表盘');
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

    await navigateDesktopModule(page, '挂载与缓存');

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
