import { expect, test } from '@playwright/test';
import { buildMockDrive, fulfillJson, installMockApi, navigateDesktopModule } from './fixtures';

test.describe('OpenList cloud source provider E2E flows', () => {
  test('validates form, tests connection with error/success, creates, edits, pulls tree, browses, and deletes an OpenList drive', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    let drives: Array<Record<string, unknown>> = [];
    let failTestSource = true;
    const testSourcePayloads: Array<Record<string, unknown>> = [];
    const savedPayloads: Array<Record<string, unknown>> = [];
    const updatedPayloads: Array<Record<string, unknown>> = [];

    await installMockApi(page, {
      customHandler: async (route, method, pathname) => {
        if (pathname === '/api/accounts' && method === 'GET') {
          await fulfillJson(route, []);
          return true;
        }
        if (pathname === '/api/drives' && method === 'GET') {
          await fulfillJson(route, drives);
          return true;
        }
        if (pathname === '/api/drives/test-source' && method === 'POST') {
          const payload = route.request().postDataJSON() as Record<string, unknown>;
          testSourcePayloads.push(payload);
          if (failTestSource) {
            await fulfillJson(route, { error: 'OpenList 认证失败 (code 401): token invalid' }, 400);
            return true;
          }
          await fulfillJson(route, {
            ok: true,
            provider_type: 'open_list',
            version: 'v3.42.0',
            sample_entries: 12,
            message: 'OpenList 连接正常',
          });
          return true;
        }
        if (pathname === '/api/drives' && method === 'POST') {
          const payload = route.request().postDataJSON() as Record<string, unknown>;
          savedPayloads.push(payload);
          const created = buildMockDrive({
            drive_id: (payload.drive_id as string) || 'openlist-auto-1',
            account_id: '',
            drive_name: payload.drive_name,
            remark: payload.remark ?? '',
            is_team_drive: false,
            provider_type: 'open_list',
            provider_config_json: JSON.stringify({
              ...JSON.parse(String(payload.provider_config_json || '{}')),
              token: '***',
            }),
            total_nodes: 0,
          });
          drives = [...drives, created];
          await fulfillJson(route, created);
          return true;
        }
        const driveMatch = pathname.match(/^\/api\/drives\/([^/]+)$/);
        if (driveMatch && method === 'PUT') {
          const id = decodeURIComponent(driveMatch[1]);
          const payload = route.request().postDataJSON() as Record<string, unknown>;
          updatedPayloads.push(payload);
          drives = drives.map((d) =>
            d.drive_id === id
              ? {
                  ...d,
                  drive_name: payload.drive_name ?? d.drive_name,
                  remark: payload.remark ?? d.remark,
                  provider_config_json: payload.provider_config_json ?? d.provider_config_json,
                }
              : d
          );
          const updated = drives.find((d) => d.drive_id === id);
          await fulfillJson(route, { drive: updated, notice: null });
          return true;
        }
        if (driveMatch && method === 'DELETE') {
          const id = decodeURIComponent(driveMatch[1]);
          drives = drives.filter((d) => d.drive_id !== id);
          await fulfillJson(route, { ok: true });
          return true;
        }
        const pullMatch = pathname.match(/^\/api\/drives\/([^/]+)\/pull-tree$/);
        if (pullMatch && method === 'POST') {
          const id = decodeURIComponent(pullMatch[1]);
          drives = drives.map((d) => (d.drive_id === id ? { ...d, total_nodes: 42 } : d));
          await fulfillJson(route, { started: true, message: 'OpenList 目录树拉取任务已提交' });
          return true;
        }
        const browseMatch = pathname.match(/^\/api\/drives\/([^/]+)\/browse$/);
        if (browseMatch && method === 'GET') {
          const id = decodeURIComponent(browseMatch[1]);
          await fulfillJson(route, {
            parent_id: id,
            current_path: '/115-OpenList',
            items: [
              {
                id: 'ol-dir-movies',
                drive_id: id,
                parent_id: id,
                name: 'Movies',
                mime_type: 'application/vnd.google-apps.folder',
                is_dir: true,
                size: 0,
                md5_checksum: '',
                modified_time: 1700000100,
              },
              {
                id: 'ol-file-dune',
                drive_id: id,
                parent_id: id,
                name: 'Dune.2024.mkv',
                mime_type: 'video/x-matroska',
                is_dir: false,
                size: 1024 * 1024 * 512,
                md5_checksum: 'abc123',
                modified_time: 1700000200,
              },
            ],
          });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    await navigateDesktopModule(page, /网盘与目录树/);
    await expect(page.getByRole('heading', { level: 1, name: '网盘与目录树' })).toBeVisible();

    await page.getByRole('button', { name: /添加网盘/ }).click();
    const addDialog = page.getByRole('dialog', { name: '手动添加网盘' });
    await expect(addDialog).toBeVisible();

    await addDialog.getByRole('combobox', { name: /网盘来源/ }).selectOption('open_list');

    // Submit empty form to verify client-side validation messages.
    await addDialog.getByRole('button', { name: '确定' }).click();
    await expect(addDialog.getByText('请填写 OpenList 服务地址')).toBeVisible();
    await expect(addDialog.getByText('请填写显示名称')).toBeVisible();

    // Verify invalid host scheme validation on both test-connection and form submit.
    const hostInput = addDialog.getByRole('textbox', { name: /OpenList 服务地址/ });
    await hostInput.fill('ftp://invalid-openlist.local');
    await addDialog.getByRole('button', { name: '测试 OpenList 连接' }).click();
    await expect(
      addDialog.getByRole('alert').filter({ hasText: '服务地址需以 http:// 或 https:// 开头' })
    ).toBeVisible();

    // Fill valid host and test connection failure, then success.
    await hostInput.fill('http://127.0.0.1:5244');
    await addDialog.getByLabel('API Token', { exact: true }).fill('ol-secret-token');
    await addDialog.getByRole('textbox', { name: /浏览根目录/ }).fill('/media/115');
    await addDialog.getByRole('spinbutton', { name: /请求限速/ }).fill('2.5');

    await addDialog.getByRole('button', { name: '测试 OpenList 连接' }).click();
    await expect(
      addDialog.getByRole('alert').filter({ hasText: 'OpenList 认证失败 (code 401)' })
    ).toBeVisible();

    failTestSource = false;
    await addDialog.getByRole('button', { name: '测试 OpenList 连接' }).click();
    await expect(addDialog.getByRole('status')).toContainText(
      'OpenList 连接正常（版本 v3.42.0，抽样 12 项）'
    );
    expect(testSourcePayloads.length).toBe(2);
    expect(testSourcePayloads[1]?.provider_type).toBe('open_list');

    // Verify invalid custom Drive ID rejection before fixing it.
    await addDialog.getByRole('textbox', { name: /显示名称/ }).fill('115-OpenList');
    await addDialog.getByRole('textbox', { name: /自定义 Drive ID/ }).fill('bad / id');
    await addDialog.getByRole('button', { name: '确定' }).click();
    await expect(addDialog.getByText('Drive ID 不能包含空格或斜杠')).toBeVisible();

    await addDialog.getByRole('textbox', { name: /自定义 Drive ID/ }).fill('openlist-115');
    await addDialog.getByRole('textbox', { name: '备注' }).fill('115 Cloud via OpenList');
    await addDialog.getByRole('button', { name: '确定' }).click();
    await expect(addDialog).toHaveCount(0);
    await expect(page.getByTestId('toast-status-region')).toContainText('已添加网盘');

    expect(savedPayloads).toHaveLength(1);
    expect(savedPayloads[0]?.provider_type).toBe('open_list');

    // Verify row displays OpenList badge and polling/manual status.
    const tbody = page.locator('tbody');
    const row = tbody.locator('tr', { hasText: '115-OpenList' });
    await expect(row).toBeVisible();
    await expect(row).toContainText('OpenList');
    await expect(row).toContainText('OpenList 轮询/手动');

    // Open row menu and confirm Google Drive-only actions are absent for OpenList.
    await page.getByRole('button', { name: '更多网盘操作：115-OpenList' }).click();
    await expect(page.getByRole('menuitem', { name: '浏览目录树' })).toBeVisible();
    await expect(page.getByRole('menuitem', { name: '编辑网盘' })).toBeVisible();
    await expect(page.getByRole('menuitem', { name: '移除网盘' })).toBeVisible();
    await expect(page.getByRole('menuitem', { name: '注册 Push 监听' })).toHaveCount(0);
    await expect(page.getByRole('menuitem', { name: '增量同步' })).toHaveCount(0);
    await expect(page.getByRole('menuitem', { name: '重名检测与整合' })).toHaveCount(0);

    // Edit OpenList drive: verify edit-mode connection test passes drive_id and QPS clamps.
    await page.getByRole('menuitem', { name: '编辑网盘' }).click();
    const editDialog = page.getByRole('dialog', { name: '编辑网盘 - 115-OpenList' });
    await expect(editDialog).toBeVisible();

    const qpsInput = editDialog.getByRole('spinbutton', { name: /请求限速/ });
    await qpsInput.fill('99');
    await qpsInput.blur();
    await expect(qpsInput).toHaveValue('20');

    await editDialog.getByRole('button', { name: '测试 OpenList 连接' }).click();
    await expect(editDialog.getByRole('status')).toContainText('版本 v3.42.0');
    expect(testSourcePayloads[testSourcePayloads.length - 1]?.drive_id).toBe('openlist-115');

    await editDialog.getByRole('textbox', { name: '备注' }).fill('Updated OpenList Remark');
    await editDialog.getByRole('button', { name: '保存修改' }).click();
    await expect(editDialog).toHaveCount(0);
    await expect(page.getByTestId('toast-status-region')).toContainText('已保存网盘配置');
    expect(updatedPayloads).toHaveLength(1);
    await expect(row).toContainText('Updated OpenList Remark');

    // Trigger full tree pull and verify confirmation flow.
    await row.getByRole('button', { name: '全量' }).click();
    const pullDialog = page.getByRole('dialog', { name: '全量拉取目录树' });
    await expect(pullDialog).toBeVisible();
    await pullDialog.getByRole('button', { name: '确认拉取' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText(
      'OpenList 目录树拉取任务已提交'
    );

    // Browse OpenList indexed tree.
    await page.getByRole('button', { name: '更多网盘操作：115-OpenList' }).click();
    await page.getByRole('menuitem', { name: '浏览目录树' }).click();
    await expect(page.getByText('Movies', { exact: true })).toBeVisible();
    await expect(page.getByText('Dune.2024.mkv', { exact: true })).toBeVisible();

    // Return to drives list and delete the OpenList drive with confirmation.
    await page.getByRole('tab', { name: /网盘列表/ }).click();
    await page.getByRole('button', { name: '更多网盘操作：115-OpenList' }).click();
    await page.getByRole('menuitem', { name: '移除网盘' }).click();
    const confirmDelete = page.getByRole('dialog');
    await expect(confirmDelete).toContainText('115-OpenList');
    await confirmDelete.getByRole('button', { name: '确认移除' }).click();
    await expect(tbody.getByText('115-OpenList')).toHaveCount(0);

    expect(pageErrors).toEqual([]);
  });
});
