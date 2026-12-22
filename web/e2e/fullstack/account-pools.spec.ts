import { expect, test } from './fixtures';

test.describe('Full-stack account pools management, health checks, and role probes', () => {
  test('creates, edits, probes roles, tests health, and persists pool state across reload', async ({
    authenticatedPage: page,
    liveEnv,
    api,
  }) => {
    liveEnv.stub.registerRefreshToken('rt-pool-1', {
      accessToken: 'tok-pool-1',
      scope: 'https://www.googleapis.com/auth/drive',
      email: 'pool-member-1@example.com',
      displayName: 'Pool Member 1',
    });
    liveEnv.stub.registerRefreshToken('rt-pool-2', {
      accessToken: 'tok-pool-2',
      scope: 'https://www.googleapis.com/auth/drive.readonly',
      email: 'pool-member-2@example.com',
      displayName: 'Pool Member 2',
    });
    liveEnv.stub.setDriveCapabilities('tok-pool-1', 'drv-pool-1', {
      canAddChildren: true,
      canTrashChildren: true,
      canDeleteChildren: true,
      canManageMembers: false,
    });
    liveEnv.stub.setDriveCapabilities('tok-pool-2', 'drv-pool-1', {
      canAddChildren: false,
      canTrashChildren: false,
      canDeleteChildren: false,
      canManageMembers: false,
    });

    const acc1Resp = await api.post('/api/accounts', {
      name: 'Pool Alpha',
      email: 'pool-member-1@example.com',
      client_id: 'cid-pool-1',
      client_secret: 'csec-pool-1',
      refresh_token: 'rt-pool-1',
      read_only_lock: false,
    });
    expect(acc1Resp.status()).toBe(200);
    const acc1 = (await acc1Resp.json()) as { id: string };

    const acc2Resp = await api.post('/api/accounts', {
      name: 'Pool Beta',
      email: 'pool-member-2@example.com',
      client_id: 'cid-pool-2',
      client_secret: 'csec-pool-2',
      refresh_token: 'rt-pool-2',
      read_only_lock: true,
    });
    expect(acc2Resp.status()).toBe(200);

    const driveResp = await api.post('/api/drives', {
      drive_id: 'drv-pool-1',
      drive_name: 'Pool Target Drive',
      account_id: acc1.id,
      is_team_drive: true,
    });
    expect(driveResp.status()).toBe(200);

    await page.reload();
    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await expect(sidebar).toBeVisible({ timeout: 15_000 });
    await sidebar.locator('button', { hasText: '账号授权' }).first().click();
    await page.getByRole('tab', { name: /号池与调度/ }).click();

    // Create pool with the first member.
    await page.getByRole('button', { name: '新建号池' }).click();
    const createDialog = page.getByRole('dialog');
    await expect(createDialog).toBeVisible();
    await createDialog.getByLabel('号池名称').fill('Primary Sync Pool');
    await createDialog.getByLabel('备注说明').fill('Initial pool description');
    await createDialog
      .locator('label', { hasText: 'Pool Alpha' })
      .locator('input[type="checkbox"]')
      .check();
    await createDialog.getByRole('button', { name: '保存号池' }).click();
    await expect(createDialog).toHaveCount(0);
    await expect(
      page.getByRole('button', { name: 'Primary Sync Pool', exact: true })
    ).toBeVisible();

    // Edit pool to add the second member and update description.
    await page.getByRole('button', { name: '更多号池操作：Primary Sync Pool' }).click();
    await page.getByRole('menuitem', { name: /编辑/ }).click();
    const editDialog = page.getByRole('dialog');
    await expect(editDialog).toBeVisible();
    await editDialog.getByLabel('备注说明').fill('Updated pool with 2 members');
    await editDialog
      .locator('label', { hasText: 'Pool Beta' })
      .locator('input[type="checkbox"]')
      .check();
    await editDialog.getByRole('button', { name: '保存号池' }).click();
    await expect(editDialog).toHaveCount(0);

    // Run health check against the local OAuth stub.
    const testRespPromise = page.waitForResponse(
      (res) => res.url().includes('/test') && res.request().method() === 'POST'
    );
    await page.getByRole('button', { name: /批量测活/ }).click();
    const testResp = await testRespPromise;
    expect(testResp.status()).toBe(200);
    const testBody = (await testResp.json()) as { total: number; ok_count: number };
    expect(testBody.total).toBe(2);
    expect(testBody.ok_count).toBe(2);

    // Run drive role probe against the local Drive stub.
    const probeRespPromise = page.waitForResponse(
      (res) => res.url().includes('/probe-roles') && res.request().method() === 'POST'
    );
    await page.getByRole('button', { name: /检测网盘权限/ }).click();
    const probeResp = await probeRespPromise;
    expect(probeResp.status()).toBe(200);

    // Reload and verify persisted pool members and probed drive roles from SQLite.
    await page.reload();
    await expect(sidebar).toBeVisible({ timeout: 15_000 });
    await sidebar.locator('button', { hasText: '账号授权' }).first().click();
    await page.getByRole('tab', { name: /号池与调度/ }).click();
    await expect(page.getByText('Primary Sync Pool')).toBeVisible();
    await expect(page.getByText('Pool Alpha')).toBeVisible();
    await expect(page.getByText('Pool Beta')).toBeVisible();

    const poolsResp = await page.request.get(`${liveEnv.baseUrl}/api/pools`);
    expect(poolsResp.status()).toBe(200);
    const poolsBody = (await poolsResp.json()) as {
      pools: Array<{ name: string; description: string; account_ids: string[] }>;
      drive_roles: Array<{ drive_id: string; role: string }>;
    };
    expect(poolsBody.pools).toHaveLength(1);
    expect(poolsBody.pools[0].name).toBe('Primary Sync Pool');
    expect(poolsBody.pools[0].description).toBe('Updated pool with 2 members');
    expect(poolsBody.pools[0].account_ids).toHaveLength(2);
    expect(poolsBody.drive_roles.filter((r) => r.drive_id === 'drv-pool-1')).toHaveLength(2);
  });
});
