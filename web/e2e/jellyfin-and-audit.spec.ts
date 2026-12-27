import { expect, test } from '@playwright/test';
import { fulfillJson, installMockApi, navigateDesktopModule } from './fixtures';

test.describe('Jellyfin adapter & library STRM audit workbench E2E flows', () => {
  test('configures a Jellyfin server and runs STRM audit workbench inspection, refresh, and pruning flows', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    const testPayloads: Array<Record<string, unknown>> = [];
    const auditPayloads: Array<Record<string, unknown>> = [];
    const forceRefreshPayloads: Array<Record<string, unknown>> = [];
    const fmDeletePayloads: Array<Record<string, unknown>> = [];
    let failAudit = true;

    const tasks = [
      {
        id: 'task-movies',
        name: 'Movies 4K Sync',
        drive_id: 'drv-media',
        enabled: true,
        strm_output_dir: '/data/strm/Movies',
      },
    ];

    await installMockApi(page, {
      config: { emby_servers: [] },
      customHandler: async (route, method, pathname) => {
        if (pathname === '/api/tasks' && method === 'GET') {
          await fulfillJson(route, tasks);
          return true;
        }
        if (pathname === '/api/emby/test' && method === 'POST') {
          const payload = route.request().postDataJSON() as Record<string, unknown>;
          testPayloads.push(payload);
          await fulfillJson(route, {
            server_name: 'Home Jellyfin',
            version: '10.10.3',
            operating_system: 'Linux',
            libraries: [
              { item_id: 'jf-lib-movies', name: 'Movies', locations: ['/jellyfin/strm/Movies'] },
            ],
          });
          return true;
        }
        const auditMatch = pathname.match(/^\/api\/emby\/([^/]+)\/audit$/);
        if (auditMatch && method === 'POST') {
          const payload = route.request().postDataJSON() as Record<string, unknown>;
          auditPayloads.push(payload);
          if (failAudit) {
            await fulfillJson(route, { error: 'Jellyfin 媒体库审计连接超时' }, 502);
            return true;
          }
          await fulfillJson(route, {
            server_id: decodeURIComponent(auditMatch[1]),
            server_name: '主 Jellyfin',
            server_type: 'jellyfin',
            scanned_roots: ['/data/strm/Movies'],
            server_item_count: 10,
            local_strm_count: 11,
            ghost_server_items: [
              {
                item_id: 'jf-ghost-1',
                name: 'Deleted Classic',
                server_path: '/jellyfin/strm/Movies/Deleted.Classic.strm',
                mapped_local_path: '/data/strm/Movies/Deleted.Classic.strm',
              },
            ],
            unindexed_local_strms: [
              {
                local_path: '/data/strm/Movies/Dune/Dune.Part.Two.strm',
                mapped_server_path: '/jellyfin/strm/Movies/Dune/Dune.Part.Two.strm',
                target_url: 'https://cdn.example.com/dune.mkv',
              },
              {
                local_path: '/data/strm/Movies/Arrival/Arrival.strm',
                mapped_server_path: '/jellyfin/strm/Movies/Arrival/Arrival.strm',
                target_url: 'https://cdn.example.com/arrival.mkv',
              },
            ],
            invalid_strm_files: [
              {
                local_path: '/data/strm/Movies/Broken/Empty.strm',
                reason: '文件内容为空',
              },
            ],
            probe_summary: {
              enabled: true,
              sample_limit: 25,
              timeout_ms: 3000,
              sampled_count: 3,
              ok_2xx_3xx: 1,
              broken_4xx_5xx: 1,
              timeout_or_network_error: 0,
              aborted_due_to_429: true,
            },
            dead_302_samples: [
              {
                local_path: '/data/strm/Movies/Expired/DeadLink.strm',
                target_url: 'https://cdn.example.com/expired.mkv',
                status: 404,
                category: 'broken4xx5xx',
                error: 'HTTP 404 Not Found',
              },
            ],
          });
          return true;
        }
        if (pathname === '/api/emby/force-refresh' && method === 'POST') {
          const payload = route.request().postDataJSON() as Record<string, unknown>;
          forceRefreshPayloads.push(payload);
          await fulfillJson(route, {
            results: [`[OK] refreshed ${String(payload.target_path || '')}`],
            failed_count: 0,
            partial_failure: false,
          });
          return true;
        }
        if (pathname === '/api/fm/delete' && method === 'POST') {
          const payload = route.request().postDataJSON() as { item_ids?: string[] };
          fmDeletePayloads.push(payload as Record<string, unknown>);
          const count = payload.item_ids?.length ?? 0;
          await fulfillJson(route, {
            succeeded: count,
            failed: 0,
            errors: [],
            messages: [`已清理 ${count} 个本地 .strm 文件`],
          });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    await navigateDesktopModule(page, '媒体服务器');
    await expect(page.getByRole('heading', { level: 1, name: '媒体服务器' })).toBeVisible();

    // Configure a Jellyfin server via the Add Server modal.
    await page.getByRole('button', { name: /添加服务器/ }).click();
    const modal = page.getByRole('dialog', { name: '添加 Emby 服务器' });
    await expect(modal).toBeVisible();

    await modal.getByRole('combobox', { name: '服务器类型' }).selectOption('jellyfin');
    await expect(page.getByRole('dialog', { name: '添加 Jellyfin 服务器' })).toBeVisible();

    const jfModal = page.getByRole('dialog', { name: '添加 Jellyfin 服务器' });
    await jfModal.getByRole('textbox', { name: /名称/ }).fill('主 Jellyfin');
    await jfModal.getByRole('textbox', { name: /内网地址/ }).fill('http://127.0.0.1:8096/jellyfin');
    await jfModal.getByPlaceholder('https://jellyfin.example.com').fill('https://jf.example.com');
    await jfModal.getByPlaceholder('请输入 Jellyfin API Key').fill('jf-secret-token');

    await jfModal.getByRole('button', { name: '测试连接并获取媒体库' }).click();
    await expect(jfModal.getByText(/Home Jellyfin/)).toBeVisible();
    await expect(jfModal.getByText('/jellyfin/strm/Movies')).toBeVisible();
    expect(testPayloads[0]?.server_type).toBe('jellyfin');

    await jfModal.getByRole('button', { name: '保存' }).click();
    await expect(jfModal).toHaveCount(0);
    await expect(page.getByTestId('toast-status-region')).toContainText('服务器已保存');

    // Verify Jellyfin server row badge and edit modal title.
    const serverRow = page.locator('tbody tr', { hasText: '主 Jellyfin' });
    await expect(serverRow).toBeVisible();
    await expect(serverRow).toContainText('Jellyfin');

    await serverRow.getByRole('button', { name: /编辑/ }).click();
    const editModal = page.getByRole('dialog', { name: '编辑 Jellyfin 服务器' });
    await expect(editModal).toBeVisible();
    await editModal.getByRole('button', { name: '取消' }).click();
    await expect(editModal).toHaveCount(0);

    // Switch to the Library STRM Audit Workbench tab.
    await page.getByRole('tab', { name: '媒体库体检' }).click();
    await expect(page.getByText('媒体库与本地 STRM 一致性体检')).toBeVisible();

    await page.getByRole('combobox', { name: /按同步任务筛选/ }).selectOption('task-movies');
    await expect(page.getByText('范围根目录：/data/strm/Movies')).toBeVisible();
    await page.getByRole('textbox', { name: /媒体库 ID/ }).fill('jf-lib-movies');
    await page.getByRole('spinbutton', { name: '抽检上限' }).fill('25');
    await page.getByRole('spinbutton', { name: '超时 (ms)' }).fill('3000');

    // Trigger audit error first and verify toast alert.
    await page.getByRole('button', { name: '开始媒体库体检' }).click();
    await expect(page.getByTestId('toast-alert-region')).toContainText(
      'Jellyfin 媒体库审计连接超时'
    );

    // Re-run audit cleanly and verify KPI strip + 4 result tabs.
    failAudit = false;
    await page.getByRole('button', { name: '开始媒体库体检' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText(
      '体检完成：幽灵 1 条，未入库 2 条，302 死链 1 条'
    );
    expect(auditPayloads[1]).toMatchObject({
      library_id: 'jf-lib-movies',
      task_id: 'task-movies',
      check_302: true,
      sample_limit: 25,
      timeout_ms: 3000,
    });

    await expect(page.locator('span').filter({ hasText: '主 Jellyfin (Jellyfin)' })).toBeVisible();
    await expect(page.getByText('429 熔断')).toBeVisible();

    // Unindexed tab is active by default when unindexed items exist.
    await expect(page.getByText('/data/strm/Movies/Dune/Dune.Part.Two.strm')).toBeVisible();
    await expect(page.getByText('/data/strm/Movies/Arrival/Arrival.strm')).toBeVisible();

    // Single-item targeted refresh.
    const duneRow = page.locator('tbody tr', { hasText: 'Dune.Part.Two.strm' });
    await duneRow.getByRole('button', { name: '刷新入库' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText(
      '已触发定向扫库：/data/strm/Movies/Dune/Dune.Part.Two.strm'
    );

    // Batch refresh unindexed parent directories.
    await page.getByRole('button', { name: '定向刷新未入库目录' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText(
      '已对 2 个未入库目录触发定向扫库'
    );
    expect(forceRefreshPayloads.length).toBe(3);

    // Inspect ghost server items tab.
    await page.getByRole('tab', { name: /服务端幽灵条目/ }).click();
    await expect(page.getByText('Deleted Classic')).toBeVisible();
    await expect(page.getByText('/jellyfin/strm/Movies/Deleted.Classic.strm')).toBeVisible();

    // Inspect 302 dead links tab and 429 protection alert.
    await page.getByRole('tab', { name: /302 死链抽检/ }).click();
    await expect(page.getByText(/检测到连续 2 次 HTTP 429 限流响应/)).toBeVisible();
    await expect(page.getByText('https://cdn.example.com/expired.mkv')).toBeVisible();

    // Inspect invalid STRM files tab and prune the invalid file.
    await page.getByRole('tab', { name: /无效 STRM 文件/ }).click();
    await expect(page.getByText('/data/strm/Movies/Broken/Empty.strm')).toBeVisible();
    await expect(page.getByText('文件内容为空')).toBeVisible();
    await page.getByRole('button', { name: '清理无效 STRM' }).click();
    const pruneInvalidDialog = page.getByRole('dialog', { name: '清理无效 STRM 文件' });
    await expect(pruneInvalidDialog).toBeVisible();
    await pruneInvalidDialog.getByRole('button', { name: '确认清理' }).click();
    await expect(page.getByText('未发现内容为空或格式无效的 .strm 文件')).toBeVisible();

    // Return to unindexed tab and prune all orphan STRM files.
    await page.getByRole('tab', { name: /未入库本地 STRM/ }).click();
    await page.getByRole('button', { name: '清理全部孤儿 STRM' }).click();
    const pruneOrphanDialog = page.getByRole('dialog', { name: '清理未入库孤儿 STRM' });
    await expect(pruneOrphanDialog).toBeVisible();
    await pruneOrphanDialog.getByRole('button', { name: '确认清理' }).click();
    await expect(page.getByText('未发现未入库的本地 .strm 文件')).toBeVisible();
    expect(fmDeletePayloads).toHaveLength(2);

    expect(pageErrors).toEqual([]);
  });
});
