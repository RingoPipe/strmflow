import path from 'node:path';
import { expect, test } from './fixtures';

test.describe('Full-stack multi-path Emby force refresh', () => {
  test('registers Emby server against stub and rewrites cloud URL, local mount, and mapped STRM paths', async ({
    authenticatedPage: page,
    liveEnv,
    api,
  }) => {
    liveEnv.stub.setEmbyVirtualFolders(['/emby/strm']);

    const accResp = await api.post('/api/accounts', {
      name: 'Emby Task Account',
      email: 'emby-task@example.com',
      client_id: 'cid-emby',
      client_secret: 'csec-emby',
      refresh_token: 'rt-emby',
      read_only_lock: true,
    });
    expect(accResp.status()).toBe(200);
    const acc = (await accResp.json()) as { id: string };

    const driveResp = await api.post('/api/drives', {
      drive_id: 'drv-emby-1',
      drive_name: 'MediaDrive',
      account_id: acc.id,
      is_team_drive: true,
    });
    expect(driveResp.status()).toBe(200);

    const mountMoviesDir = path.join(liveEnv.mountDir, 'Movies');
    const taskResp = await api.post('/api/tasks', {
      name: 'Cloud Movies Task',
      drive_id: 'drv-emby-1',
      enabled: true,
      strm_output_dir: liveEnv.strmDir,
      strm_mode: 'cloud',
      cloud_link_type: 'custom',
      cloud_base_url: 'http://127.0.0.1:19798',
      local_mount_root: liveEnv.mountDir,
      folder_mappings: [
        {
          cloud_folder_id: 'folder-movies',
          cloud_path: '/Movies',
          strm_sub_dir: 'Movies',
          local_mount_path: mountMoviesDir,
        },
      ],
      strm_exts: '.mkv;.mp4',
    });
    expect(taskResp.status()).toBe(200);

    await page.reload();
    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await expect(sidebar).toBeVisible({ timeout: 15_000 });
    await sidebar.locator('button', { hasText: '媒体服务器' }).first().click();
    await expect(page.getByRole('heading', { level: 1, name: '媒体服务器' })).toBeVisible();

    // Register an Emby server pointing to the local Emby stub via UI.
    await page.getByRole('button', { name: '添加服务器' }).click();
    const modal = page.getByRole('dialog', { name: '添加 Emby 服务器' });
    await expect(modal).toBeVisible();

    await modal.getByLabel('名称').fill('Local Stub Emby');
    await modal.getByLabel('内网地址 (Host)').fill(liveEnv.stub.baseUrl);
    await modal.getByPlaceholder('请输入 Emby API Key').fill('stub-emby-key');
    await modal.getByLabel('Emby 容器目标目录').fill('/emby/strm');
    await modal.getByRole('button', { name: '生成规则' }).click();

    const testConnPromise = page.waitForResponse(
      (res) => res.url().includes('/api/emby/test') && res.request().method() === 'POST'
    );
    await modal.getByRole('button', { name: '测试连接并获取媒体库' }).click();
    const testConnResp = await testConnPromise;
    expect(testConnResp.status()).toBe(200);

    await modal.getByRole('button', { name: '保存' }).click();
    await expect(modal).toHaveCount(0);
    await expect(page.getByText('Local Stub Emby')).toBeVisible();

    // Switch to manual force refresh tab and submit three distinct path formats.
    await page.getByRole('tab', { name: '手动指定路径刷新' }).click();
    const pathInput = page.getByRole('textbox', { name: '目录或文件路径' });
    const refreshBtn = page.getByRole('button', { name: '立即刷新' });

    const submitRefresh = async (targetPath: string) => {
      await pathInput.fill(targetPath);
      const refreshRespPromise = page.waitForResponse(
        (res) =>
          new URL(res.url()).pathname === '/api/emby/force-refresh' &&
          res.request().method() === 'POST'
      );
      await refreshBtn.click();
      const resp = await refreshRespPromise;
      expect(resp.status()).toBe(200);
      return (await resp.json()) as {
        resolved_path: string;
        rewritten_from: string | null;
        failed_count: number;
      };
    };

    // Format A: Cloud direct URL -> rewritten to STRM -> mapped to /emby/strm/Movies/MovieA.strm.
    const cloudResult = await submitRefresh('http://127.0.0.1:19798/Movies/MovieA.mkv');
    expect(cloudResult.failed_count).toBe(0);
    expect(cloudResult.rewritten_from).toBe('云端直链');

    // Format B: Local mount path -> rewritten to STRM -> mapped to /emby/strm/Movies/MovieB.strm.
    const mountResult = await submitRefresh(path.join(mountMoviesDir, 'MovieB.mkv'));
    expect(mountResult.failed_count).toBe(0);
    expect(mountResult.rewritten_from).toBe('挂载路径');

    // Format C: Direct local STRM path -> mapped to /emby/strm/Movies/MovieC.strm.
    const localStrmPath = path.join(liveEnv.strmDir, 'Movies', 'MovieC.strm');
    const mappedResult = await submitRefresh(localStrmPath);
    expect(mappedResult.failed_count).toBe(0);

    const receivedPaths = liveEnv.stub.embyUpdates.map((u) => u.path);
    expect(receivedPaths).toContain('/emby/strm/Movies/MovieA.strm');
    expect(receivedPaths).toContain('/emby/strm/Movies/MovieB.strm');
    expect(receivedPaths).toContain('/emby/strm/Movies/MovieC.strm');
  });
});
