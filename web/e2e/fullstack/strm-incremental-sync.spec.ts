import fs from 'node:fs';
import path from 'node:path';
import { expect, test } from './fixtures';

test.describe('Full-stack STRM incremental sync', () => {
  test('creates and updates .strm files on disk and records sync history and metrics in SQLite', async ({
    authenticatedPage: page,
    liveEnv,
    api,
  }) => {
    liveEnv.stub.registerRefreshToken('rt-sync-1', {
      accessToken: 'tok-sync-1',
      scope: 'https://www.googleapis.com/auth/drive.readonly',
      email: 'sync-user@example.com',
      displayName: 'Sync User',
    });

    const driveId = 'drv-sync-1';
    const moviesFolderId = 'folder-movies-1';
    liveEnv.stub.setDriveFiles([
      {
        id: moviesFolderId,
        name: 'Movies',
        mimeType: 'application/vnd.google-apps.folder',
        parents: [driveId],
        driveId,
        modifiedTime: '2026-12-20T00:00:00Z',
      },
    ]);

    const accResp = await api.post('/api/accounts', {
      name: 'Sync Account',
      email: 'sync-user@example.com',
      client_id: 'cid-sync',
      client_secret: 'csec-sync',
      refresh_token: 'rt-sync-1',
      read_only_lock: true,
    });
    expect(accResp.status()).toBe(200);
    const acc = (await accResp.json()) as { id: string };

    const driveResp = await api.post('/api/drives', {
      drive_id: driveId,
      drive_name: 'Cinema Drive',
      account_id: acc.id,
      is_team_drive: true,
    });
    expect(driveResp.status()).toBe(200);

    // Pull the initial directory tree so start_page_token and Movies folder exist in SQLite.
    const pullResp = await api.post(`/api/drives/${driveId}/pull-tree`, {});
    expect(pullResp.status()).toBe(200);

    await expect
      .poll(
        async () => {
          const drivesRes = await api.get('/api/drives');
          const list = (await drivesRes.json()) as Array<{
            drive_id: string;
            start_page_token: string;
          }>;
          return list.find((d) => d.drive_id === driveId)?.start_page_token || '';
        },
        { timeout: 15_000 }
      )
      .not.toBe('');

    const mountMoviesDir = path.join(liveEnv.mountDir, 'Movies');
    const taskResp = await api.post('/api/tasks', {
      name: 'Movies Incremental Task',
      drive_id: driveId,
      enabled: true,
      strm_output_dir: liveEnv.strmDir,
      strm_mode: 'local',
      local_mount_root: liveEnv.mountDir,
      folder_mappings: [
        {
          cloud_folder_id: moviesFolderId,
          cloud_path: '/Movies',
          strm_sub_dir: 'Movies',
          local_mount_path: mountMoviesDir,
        },
      ],
      strm_exts: '.mkv;.mp4',
      min_video_size_mb: 0,
    });
    expect(taskResp.status()).toBe(200);

    // Stage a newly added video file in Google Drive Changes API.
    liveEnv.stub.stageDriveChanges([
      {
        fileId: 'vid-ep1',
        file: {
          id: 'vid-ep1',
          name: 'Frieren.S01E01.mkv',
          mimeType: 'video/x-matroska',
          parents: [moviesFolderId],
          driveId,
          size: '2048000',
          modifiedTime: '2026-12-20T01:00:00Z',
        },
      },
    ]);

    await page.reload();
    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await expect(sidebar).toBeVisible({ timeout: 15_000 });
    await sidebar.locator('button', { hasText: '同步任务' }).first().click();
    await expect(page.getByText('Movies Incremental Task')).toBeVisible();

    const triggerIncrementalFromUi = async () => {
      const closeModalBtn = page.getByRole('button', { name: '关闭弹窗' });
      if (await closeModalBtn.isVisible().catch(() => false)) {
        await closeModalBtn.click();
      }
      const row = page.locator('tr', { hasText: 'Movies Incremental Task' });
      const moreBtn = row.getByRole('button', { name: /更多操作|更多/ }).first();
      await moreBtn.click();
      const menuItem = page.getByRole('menuitem', { name: '增量同步（拉取最新变更）' });
      await expect(menuItem).toBeVisible();
      await menuItem.click();
    };

    await triggerIncrementalFromUi();

    const firstStrmPath = path.join(liveEnv.strmDir, 'Movies', 'Frieren.S01E01.strm');
    await expect.poll(() => fs.existsSync(firstStrmPath), { timeout: 15_000 }).toBe(true);
    expect(fs.readFileSync(firstStrmPath, 'utf8').trim()).toBe(
      `${mountMoviesDir.replace(/\\/g, '/')}/Frieren.S01E01.mkv`
    );

    const reportDialog = page.getByRole('dialog', { name: /运行结果/ });
    await expect(reportDialog).toBeVisible({ timeout: 15_000 });
    await expect(reportDialog).toContainText('Frieren.S01E01.mkv');
    await reportDialog.getByRole('button', { name: '关闭弹窗' }).click();
    await expect(reportDialog).toHaveCount(0);

    // Stage a rename/update change and trigger incremental sync again from UI.
    liveEnv.stub.stageDriveChanges([
      {
        fileId: 'vid-ep1',
        file: {
          id: 'vid-ep1',
          name: 'Frieren.S01E01.PROPER.mkv',
          mimeType: 'video/x-matroska',
          parents: [moviesFolderId],
          driveId,
          size: '2048000',
          modifiedTime: '2026-12-20T02:00:00Z',
        },
      },
    ]);

    await triggerIncrementalFromUi();

    const renamedStrmPath = path.join(liveEnv.strmDir, 'Movies', 'Frieren.S01E01.PROPER.strm');
    await expect.poll(() => fs.existsSync(renamedStrmPath), { timeout: 15_000 }).toBe(true);
    expect(fs.readFileSync(renamedStrmPath, 'utf8').trim()).toBe(
      `${mountMoviesDir.replace(/\\/g, '/')}/Frieren.S01E01.PROPER.mkv`
    );

    // Confirm sync history and overview metrics updated from SQLite.
    await expect
      .poll(
        async () => {
          const histResp = await page.request.get(`${liveEnv.baseUrl}/api/history`);
          const hist = (await histResp.json()) as Array<
            [string, { mode: string; added_strm: number }]
          >;
          return hist.filter(([, stats]) => stats.mode === 'TaskIncremental').length;
        },
        { timeout: 15_000 }
      )
      .toBeGreaterThanOrEqual(2);

    const overviewResp = await page.request.get(`${liveEnv.baseUrl}/api/overview`);
    expect(overviewResp.status()).toBe(200);
    const overview = (await overviewResp.json()) as {
      total_drives: number;
      total_tasks: number;
      total_indexed_nodes: number;
    };
    expect(overview.total_drives).toBe(1);
    expect(overview.total_tasks).toBe(1);
    expect(overview.total_indexed_nodes).toBeGreaterThanOrEqual(2);
  });
});
