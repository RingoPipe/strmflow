import { expect, test } from '@playwright/test';
import {
  MOCK_DASHBOARD_MEDIA,
  buildMockEmbyServer,
  buildMockHistoryEntry,
  fulfillJson,
  installMockApi,
} from './fixtures';

test.describe('Execution records panel E2E flows', () => {
  test('renders execution batches, toggles empty runs, filters by task and mode, opens detail modal, filters media activities, and handles API errors', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    let failHistory = false;
    const history = [
      buildMockHistoryEntry('2026-01-02T08:00:00Z', {
        task_id: 'task-movies',
        task_name: 'Movies 4K Sync',
        mode: 'full_tree',
        strm_created: 5,
        strm_updated: 1,
        strm_deleted: 0,
        sample_actions: ['+ /data/strm/Movies/Dune.strm', '+ /data/strm/Movies/Dune.nfo'],
      }),
      buildMockHistoryEntry('2026-01-02T07:30:00Z', {
        task_id: 'task-anime',
        task_name: 'Anime Seasonal',
        mode: 'webhook',
        strm_created: 0,
        strm_updated: 0,
        strm_deleted: 2,
        sample_actions: ['- /data/strm/Anime/Episode01.strm'],
      }),
      buildMockHistoryEntry('2026-01-02T07:00:00Z', {
        task_id: 'task-movies',
        task_name: 'Movies 4K Sync',
        mode: 'incremental_api',
        strm_created: 0,
        strm_updated: 0,
        strm_deleted: 0,
        meta_downloaded: 0,
        sample_actions: [],
      }),
    ];

    const mediaPayload = {
      ...MOCK_DASHBOARD_MEDIA,
      today_added_count: 1,
      today_deleted_count: 1,
      recent_added: [
        {
          id: 101,
          task_id: 'task-movies',
          task_name: 'Movies 4K Sync',
          action: 'added',
          media_title: 'Dune Part Two',
          episode_label: '',
          file_name: 'Dune.Part.Two.2024.strm',
          rel_path: 'Movies/Dune.Part.Two.2024.strm',
          meta_gc_count: 0,
          created_at: '2026-01-02T08:00:00Z',
        },
      ],
      recent_deleted: [
        {
          id: 102,
          task_id: 'task-anime',
          task_name: 'Anime Seasonal',
          action: 'deleted',
          media_title: 'Frieren',
          episode_label: 'S01E01',
          file_name: 'Frieren.S01E01.strm',
          rel_path: 'Anime/Frieren.S01E01.strm',
          meta_gc_count: 1,
          created_at: '2026-01-02T07:30:00Z',
        },
      ],
    };

    await installMockApi(page, {
      customHandler: async (route, method, pathname) => {
        if (pathname === '/api/history' && method === 'GET') {
          if (failHistory) {
            await fulfillJson(route, { error: '读取执行历史数据库超时' }, 500);
            return true;
          }
          await fulfillJson(route, history);
          return true;
        }
        if (pathname === '/api/dashboard/media' && method === 'GET') {
          await fulfillJson(route, mediaPayload);
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await sidebar.getByRole('button', { name: /执行记录/ }).click();
    await expect(page.getByRole('heading', { level: 1, name: '执行记录' })).toBeVisible();

    const tbody = page.locator('tbody');
    // Default hides empty runs (+0 / -0), so 2 of 3 batches show
    await expect(tbody.locator('tr')).toHaveCount(2);
    await expect(tbody.getByText('Movies 4K Sync')).toBeVisible();
    await expect(tbody.getByText('Anime Seasonal')).toBeVisible();

    // Uncheck hide empty runs -> all 3 batches appear
    await page.getByLabel('隐藏无变更空跑（+0 / -0）').uncheck();
    await expect(tbody.locator('tr')).toHaveCount(3);

    // Filter by task name
    await page.getByLabel('按任务筛选').selectOption('Anime Seasonal');
    await expect(tbody.locator('tr')).toHaveCount(1);
    await expect(tbody.getByText('Anime Seasonal')).toBeVisible();
    await page.getByLabel('按任务筛选').selectOption('ALL');

    // Filter by trigger mode
    await page.getByLabel('按触发模式筛选').selectOption('full_tree');
    await expect(tbody.locator('tr')).toHaveCount(1);
    await expect(tbody.getByText('Movies 4K Sync')).toBeVisible();

    // Open execution detail modal
    await tbody
      .locator('tr')
      .first()
      .getByRole('button', { name: /执行明细/ })
      .click();
    const detailDialog = page.getByRole('dialog');
    await expect(detailDialog).toBeVisible();
    await expect(detailDialog).toContainText('Dune.strm');
    await page.keyboard.press('Escape');
    await expect(detailDialog).toHaveCount(0);

    // Switch to media activities tab and filter by kind + keyword
    await page.getByRole('tab', { name: /媒体增删明细/ }).click();
    await expect(page.getByText('Dune Part Two', { exact: true })).toBeVisible();
    await expect(page.getByText('Frieren', { exact: true })).toBeVisible();

    await page.getByRole('button', { name: '仅删除/回收' }).click();
    await expect(page.getByText('Frieren', { exact: true })).toBeVisible();
    await expect(page.getByText('Dune Part Two', { exact: true })).toHaveCount(0);

    await page.getByRole('button', { name: '全部动态' }).click();
    await page.getByLabel('按剧名、文件名或任务搜索').fill('Dune');
    await expect(page.getByText('Dune Part Two', { exact: true })).toBeVisible();
    await expect(page.getByText('Frieren', { exact: true })).toHaveCount(0);

    // Trigger refresh error and verify toast alert
    failHistory = true;
    await page.getByRole('button', { name: '刷新', exact: true }).click();
    await expect(page.getByTestId('toast-alert-region')).toContainText('读取执行历史数据库超时');

    expect(pageErrors).toEqual([]);
  });
});

test.describe('Emby media server panel E2E flows', () => {
  test('validates and creates server, tests connection, toggles switch, runs force refresh with error handling, updates webhook, and deletes server', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    let failForceRefresh = false;

    await installMockApi(page, {
      config: { emby_servers: [] },
      customHandler: async (route, method, pathname) => {
        if (pathname === '/api/emby/test' && method === 'POST') {
          await fulfillJson(route, {
            server_name: 'Home Emby',
            version: '4.8.10',
            operating_system: 'Linux',
            libraries: [{ item_id: 'lib-1', name: 'Movies', locations: ['/mnt/strm/Movies'] }],
          });
          return true;
        }
        if (pathname === '/api/emby/force-refresh' && method === 'POST') {
          if (failForceRefresh) {
            await fulfillJson(route, { error: 'Emby 服务器拒绝连接' }, 502);
            return true;
          }
          await fulfillJson(route, {
            results: ['[OK] Home Emby refreshed /mnt/strm/Movies'],
          });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await sidebar.getByRole('button', { name: '媒体服务器' }).click();
    await expect(page.getByRole('heading', { level: 1, name: '媒体服务器' })).toBeVisible();
    await expect(page.getByText('暂未添加 Emby / Jellyfin 服务器')).toBeVisible();

    // Open Add Server modal and trigger validation error on empty API key
    await page.getByRole('button', { name: /添加服务器/ }).click();
    const addDialog = page.getByRole('dialog', { name: '添加 Emby 服务器' });
    await expect(addDialog).toBeVisible();
    await addDialog.getByRole('button', { name: '保存' }).click();
    await expect(page.getByTestId('toast-alert-region')).toContainText(
      '请填写名称、内网地址与 API Key'
    );

    // Fill API key and save server
    await addDialog.getByPlaceholder('请输入 Emby API Key').fill('emby-secret-key');
    await addDialog.getByRole('button', { name: '保存' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText('Emby 服务器已保存');
    await expect(addDialog).toHaveCount(0);
    await expect(page.getByText('主 Emby')).toBeVisible();

    // Test connection inline
    await page.getByRole('button', { name: '测试连接' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText(
      'Home Emby v4.8.10 (1 个媒体库)'
    );

    // Toggle server enabled switch off and back on
    const enableSwitch = page.getByRole('switch', { name: '启用服务器 主 Emby' });
    await expect(enableSwitch).toHaveAttribute('aria-checked', 'true');
    await enableSwitch.click();
    await expect(enableSwitch).toHaveAttribute('aria-checked', 'false');
    await enableSwitch.click();
    await expect(enableSwitch).toHaveAttribute('aria-checked', 'true');

    // Switch to force refresh tab: verify success output and 502 API error handling
    await page.getByRole('tab', { name: '手动指定路径刷新' }).click();
    await page.getByRole('textbox', { name: /目录或文件路径/ }).fill('/mnt/strm/Movies');
    await page.getByRole('button', { name: /立即刷新/ }).click();
    await expect(page.getByText('[OK] Home Emby refreshed /mnt/strm/Movies')).toBeVisible();

    failForceRefresh = true;
    await page.getByRole('button', { name: /立即刷新/ }).click();
    await expect(page.getByTestId('toast-alert-region')).toContainText('Emby 服务器拒绝连接');
    failForceRefresh = false;

    // Switch to Webhook tab, toggle sync delete, and save config
    await page.getByRole('tab', { name: 'Webhook 回调与同步删除' }).click();
    const webhookSwitches = page.getByRole('switch');
    await webhookSwitches.first().click();
    await page
      .getByRole('button', { name: /保存配置/ })
      .first()
      .click();
    await expect(page.getByTestId('toast-status-region')).toContainText('已保存');

    // Return to server list and delete server with confirmation
    await page.getByRole('tab', { name: /服务器列表/ }).click();
    await page.getByRole('button', { name: '删除服务器 主 Emby' }).click();
    const deleteDialog = page.getByRole('dialog');
    await expect(deleteDialog).toContainText('删除服务器「主 Emby」？');
    await deleteDialog.getByRole('button', { name: '确认删除' }).click();
    await expect(page.getByText('暂未添加 Emby / Jellyfin 服务器')).toBeVisible();

    // Ensure fixture builder stays referenced cleanly for server seed scenarios
    expect(buildMockEmbyServer().name).toBe('主 Emby');
    expect(pageErrors).toEqual([]);
  });
});
