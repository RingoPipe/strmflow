import { expect, test } from '@playwright/test';
import {
  buildMockAccount,
  buildMockDrive,
  buildMockPool,
  fulfillJson,
  installMockApi,
} from './fixtures';

test.describe('Accounts panel E2E flows', () => {
  test('renders accounts, searches, discovers shared drives, creates pool, deletes account, and shows API errors', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    let accounts = [
      buildMockAccount({
        id: 'acc-oauth-1',
        name: '主媒体库 OAuth-01',
        auth_type: 'oauth',
        email: 'media.primary@gmail.com',
      }),
      buildMockAccount({
        id: 'acc-sa-1',
        name: '并发拉树 SA-01',
        auth_type: 'service_account',
        email: 'worker-01@strmflow-sa.iam.gserviceaccount.com',
        sa_project_id: 'strmflow-sa',
        has_refresh_token: false,
        has_client_secret: false,
        has_sa_private_key: true,
      }),
    ];
    let pools = [buildMockPool({ id: 'pool-1', name: '主力并发池', account_ids: ['acc-sa-1'] })];
    const health = [
      {
        account_id: 'acc-oauth-1',
        status: 'healthy',
        success_count: 120,
        error_count: 0,
        denied_drives: [],
      },
      {
        account_id: 'acc-sa-1',
        status: 'healthy',
        success_count: 85,
        error_count: 0,
        denied_drives: [],
      },
    ];
    let failDiscover = false;

    await installMockApi(page, {
      customHandler: async (route, method, pathname) => {
        if (pathname === '/api/accounts' && method === 'GET') {
          await fulfillJson(route, accounts);
          return true;
        }
        if (pathname === '/api/pools' && method === 'GET') {
          await fulfillJson(route, { pools, health, drive_roles: [] });
          return true;
        }
        if (pathname === '/api/pools' && method === 'POST') {
          const payload = route.request().postDataJSON() as Record<string, unknown>;
          const created = buildMockPool({
            id: `pool-${pools.length + 1}`,
            ...payload,
          });
          pools = [...pools, created];
          await fulfillJson(route, created);
          return true;
        }
        const discoverMatch = pathname.match(/^\/api\/accounts\/([^/]+)\/discover-drives$/);
        if (discoverMatch && method === 'POST') {
          if (failDiscover) {
            await fulfillJson(route, { error: 'Google Drive API 凭证已过期' }, 502);
            return true;
          }
          await fulfillJson(route, {
            email: 'media.primary@gmail.com',
            shared_drives: [
              { id: 'drv-found-1', name: '4K Remux Team Drive' },
              { id: 'drv-found-2', name: 'Anime Archive Drive' },
            ],
          });
          return true;
        }
        const deleteAccMatch = pathname.match(/^\/api\/accounts\/([^/]+)$/);
        if (deleteAccMatch && method === 'DELETE') {
          const id = deleteAccMatch[1];
          accounts = accounts.filter((a) => a.id !== id);
          pools = pools.map((p) => ({
            ...p,
            account_ids: p.account_ids.filter((aid) => aid !== id),
          }));
          await fulfillJson(route, { ok: true });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await sidebar.getByRole('button', { name: /账号授权/ }).click();
    await expect(page.getByRole('heading', { level: 1, name: '账号授权' })).toBeVisible();

    const tbody = page.locator('tbody');
    await expect(tbody.getByText('主媒体库 OAuth-01', { exact: true })).toBeVisible();
    await expect(tbody.getByText('并发拉树 SA-01', { exact: true })).toBeVisible();

    // Filter accounts by search keyword
    const searchInput = page.getByPlaceholder(/搜索/);
    await searchInput.fill('worker-01');
    await expect(tbody.getByText('并发拉树 SA-01', { exact: true })).toBeVisible();
    await expect(tbody.getByText('主媒体库 OAuth-01', { exact: true })).toHaveCount(0);
    await searchInput.fill('');
    await expect(tbody.getByText('主媒体库 OAuth-01', { exact: true })).toBeVisible();

    // Discover shared drives via row action menu
    await page.getByRole('button', { name: '更多操作：主媒体库 OAuth-01' }).click();
    await page.getByRole('menuitem', { name: '扫描共享盘' }).click();
    const discoveredDialog = page.getByRole('dialog');
    await expect(discoveredDialog).toBeVisible();
    await expect(discoveredDialog.getByText('4K Remux Team Drive')).toBeVisible();
    await expect(discoveredDialog.getByText('Anime Archive Drive')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(discoveredDialog).toHaveCount(0);

    // Handle API error when discovering shared drives fails
    failDiscover = true;
    await page.getByRole('button', { name: '更多操作：主媒体库 OAuth-01' }).click();
    await page.getByRole('menuitem', { name: '扫描共享盘' }).click();
    await expect(page.getByTestId('toast-alert-region')).toContainText(
      'Google Drive API 凭证已过期'
    );
    failDiscover = false;

    // Switch to pools sub-tab and create a new pool
    await page.getByRole('tab', { name: /号池与调度/ }).click();
    await expect(page.getByText('主力并发池')).toBeVisible();
    await page.getByRole('button', { name: /新建号池/ }).click();
    const poolDialog = page.getByRole('dialog');
    await expect(poolDialog).toBeVisible();
    await poolDialog.getByLabel(/号池名称/).fill('夜间归档池');
    await poolDialog.getByRole('button', { name: /保存/ }).click();
    await expect(page.getByText('夜间归档池', { exact: true })).toBeVisible();

    // Switch back to accounts list and delete an account with confirmation
    await page.getByRole('tab', { name: /账号列表/ }).click();
    await page.getByRole('button', { name: '更多操作：并发拉树 SA-01' }).click();
    await page.getByRole('menuitem', { name: '删除本地账号' }).click();
    const confirmDialog = page.getByRole('dialog');
    await expect(confirmDialog).toContainText('并发拉树 SA-01');
    await confirmDialog.getByRole('button', { name: '确认删除' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText('账号已删除并从号池移出');
    await expect(tbody.getByText('并发拉树 SA-01', { exact: true })).toHaveCount(0);

    expect(pageErrors).toEqual([]);
  });
});

test.describe('Drives panel E2E flows', () => {
  test('renders drives, adds and edits drive, triggers tree pull and watch toggle, browses tree and duplicates, and handles errors', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    const accounts = [buildMockAccount({ id: 'acc-1', name: '主媒体库 OAuth-01' })];
    let drives = [
      buildMockDrive({
        drive_id: 'drv-media',
        account_id: 'acc-1',
        drive_name: 'Media Shared Drive',
        remark: 'Movies and TV',
        watch_channel_id: '',
        total_nodes: 1280,
      }),
    ];
    let failWatch = false;

    await installMockApi(page, {
      customHandler: async (route, method, pathname) => {
        if (pathname === '/api/accounts' && method === 'GET') {
          await fulfillJson(route, accounts);
          return true;
        }
        if (pathname === '/api/drives' && method === 'GET') {
          await fulfillJson(route, drives);
          return true;
        }
        if (pathname === '/api/drives' && method === 'POST') {
          const payload = route.request().postDataJSON() as Record<string, unknown>;
          const created = buildMockDrive({
            total_nodes: 0,
            ...payload,
          });
          drives = [...drives, created];
          await fulfillJson(route, created);
          return true;
        }
        const driveMatch = pathname.match(/^\/api\/drives\/([^/]+)$/);
        if (driveMatch && method === 'PUT') {
          const id = driveMatch[1];
          const payload = route.request().postDataJSON() as Record<string, unknown>;
          drives = drives.map((d) => (d.drive_id === id ? { ...d, ...payload } : d));
          const updated = drives.find((d) => d.drive_id === id)!;
          await fulfillJson(route, { drive: updated, notice: null });
          return true;
        }
        const pullMatch = pathname.match(/^\/api\/drives\/([^/]+)\/pull-tree$/);
        if (pullMatch && method === 'POST') {
          await fulfillJson(route, { started: true, message: '目录树拉取任务已提交' });
          return true;
        }
        const watchMatch = pathname.match(/^\/api\/drives\/([^/]+)\/watch$/);
        if (watchMatch && method === 'POST') {
          if (failWatch) {
            await fulfillJson(route, { error: 'Webhook 公网域名未配置' }, 400);
            return true;
          }
          const id = watchMatch[1];
          drives = drives.map((d) =>
            d.drive_id === id
              ? { ...d, watch_channel_id: 'ch-live-1', watch_expiration: 1893456000000 }
              : d
          );
          await fulfillJson(
            route,
            drives.find((d) => d.drive_id === id)
          );
          return true;
        }
        if (watchMatch && method === 'DELETE') {
          const id = watchMatch[1];
          drives = drives.map((d) =>
            d.drive_id === id ? { ...d, watch_channel_id: '', watch_expiration: 0 } : d
          );
          await fulfillJson(
            route,
            drives.find((d) => d.drive_id === id)
          );
          return true;
        }
        const browseMatch = pathname.match(/^\/api\/drives\/([^/]+)\/browse$/);
        if (browseMatch && method === 'GET') {
          await fulfillJson(route, {
            parent_id: browseMatch[1],
            current_path: '/Media Shared Drive',
            items: [
              {
                id: 'fld-movies',
                drive_id: browseMatch[1],
                parent_id: browseMatch[1],
                name: 'Movies',
                mime_type: 'application/vnd.google-apps.folder',
                is_dir: true,
                size: 0,
                md5_checksum: '',
                modified_time: 1700000000,
              },
              {
                id: 'fld-tv',
                drive_id: browseMatch[1],
                parent_id: browseMatch[1],
                name: 'TV Shows',
                mime_type: 'application/vnd.google-apps.folder',
                is_dir: true,
                size: 0,
                md5_checksum: '',
                modified_time: 1700000050,
              },
            ],
          });
          return true;
        }
        const dupMatch = pathname.match(/^\/api\/drives\/([^/]+)\/duplicates$/);
        if (dupMatch && method === 'GET') {
          await fulfillJson(route, {
            groups: [
              {
                drive_id: dupMatch[1],
                parent_id: 'fld-movies',
                parent_path: '/Media Shared Drive/Movies',
                name: 'Interstellar.mkv',
                is_dir: false,
                count: 2,
                node_ids: ['f-1', 'f-2'],
                conflict_kind: 'file_size_mismatch',
                nodes: [
                  {
                    id: 'f-1',
                    size: 1024 * 1024 * 800,
                    md5_checksum: 'aaa',
                    modified_time: 1700000200,
                    mime_type: 'video/x-matroska',
                    child_count: 0,
                  },
                  {
                    id: 'f-2',
                    size: 1024 * 1024 * 400,
                    md5_checksum: 'bbb',
                    modified_time: 1700000100,
                    mime_type: 'video/x-matroska',
                    child_count: 0,
                  },
                ],
              },
            ],
            total_duplicate_groups: 1,
            duplicate_dir_groups: 0,
            duplicate_file_identical_groups: 0,
            duplicate_file_mismatch_groups: 1,
            duplicate_file_zero_groups: 0,
            standalone_zero_byte_files: 0,
            empty_dirs: 1,
            account_read_only: false,
          });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await sidebar.getByRole('button', { name: /网盘与目录树/ }).click();
    await expect(page.getByRole('heading', { level: 1, name: '网盘与目录树' })).toBeVisible();

    const tbody = page.locator('tbody');
    await expect(tbody.getByText('Media Shared Drive')).toBeVisible();

    // Add a new drive via modal
    await page.getByRole('button', { name: /添加网盘/ }).click();
    const addDialog = page.getByRole('dialog', { name: '手动添加网盘' });
    await expect(addDialog).toBeVisible();
    await addDialog.getByRole('textbox', { name: /Drive ID/ }).fill('0ABcDefGhIjK');
    await addDialog.getByRole('textbox', { name: /显示名称/ }).fill('4K Library');
    await addDialog.getByRole('textbox', { name: '备注' }).fill('Main 4K archive');
    await addDialog.getByRole('button', { name: '确定' }).click();
    await expect(tbody.getByText('4K Library')).toBeVisible();

    // Edit drive remark
    await page.getByRole('button', { name: '更多网盘操作：Media Shared Drive' }).click();
    await page.getByRole('menuitem', { name: '编辑网盘' }).click();
    const editDialog = page.getByRole('dialog');
    await expect(editDialog).toBeVisible();
    const remarkInput = editDialog.getByRole('textbox', { name: '备注' });
    await remarkInput.fill('Updated Movies Remark');
    await editDialog.getByRole('button', { name: /保存/ }).click();
    await expect(editDialog).toHaveCount(0);

    // Trigger full tree pull and confirm dialog
    const mediaRow = tbody.locator('tr', { hasText: 'Media Shared Drive' });
    await mediaRow.getByRole('button', { name: '全量' }).click();
    const pullDialog = page.getByRole('dialog', { name: '全量拉取目录树' });
    await expect(pullDialog).toBeVisible();
    await pullDialog.getByRole('button', { name: '确认拉取' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText('目录树拉取任务已提交');

    // Register Push watch and verify error state first, then success
    failWatch = true;
    await page.getByRole('button', { name: '更多网盘操作：Media Shared Drive' }).click();
    await page.getByRole('menuitem', { name: '注册 Push 监听' }).click();
    await expect(page.getByTestId('toast-alert-region')).toContainText('Webhook 公网域名未配置');
    await expect(page.getByRole('menu')).toHaveCount(0);

    failWatch = false;
    await page.getByRole('button', { name: '更多网盘操作：Media Shared Drive' }).click();
    await page.getByRole('menuitem', { name: '注册 Push 监听' }).click();
    await expect(mediaRow).toContainText('Push监听');

    // Browse directory tree sub-tab
    await page.getByRole('tab', { name: /目录树浏览与选目录/ }).click();
    await expect(page.getByText('Movies', { exact: true })).toBeVisible();
    await expect(page.getByText('TV Shows', { exact: true })).toBeVisible();

    // Inspect duplicates sub-tab
    await page.getByRole('tab', { name: /重名检测与整合/ }).click();
    await expect(page.getByText('Interstellar.mkv')).toBeVisible();

    expect(pageErrors).toEqual([]);
  });
});
