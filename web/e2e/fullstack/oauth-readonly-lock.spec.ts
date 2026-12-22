import { expect, test } from './fixtures';

test.describe('Full-stack OAuth authorization and read_only_lock enforcement', () => {
  test('persists read_only_lock from OAuth exchange and enforces HTTP 403 on write actions', async ({
    authenticatedPage: page,
    liveEnv,
    api,
  }) => {
    liveEnv.stub.registerOAuthCode('ro-auth-code', {
      accessToken: 'tok-ro-1',
      refreshToken: 'rt-ro-1',
      scope: 'https://www.googleapis.com/auth/drive.readonly',
      email: 'readonly-user@example.com',
      displayName: 'ReadOnly User',
    });
    liveEnv.stub.registerOAuthCode('rw-auth-code', {
      accessToken: 'tok-rw-1',
      refreshToken: 'rt-rw-1',
      scope: 'https://www.googleapis.com/auth/drive',
      email: 'readwrite-user@example.com',
      displayName: 'ReadWrite User',
    });

    // Prevent opening an external Google tab when clicking the authorize button.
    await page.evaluate(() => {
      window.open = () => null;
    });

    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await sidebar.locator('button', { hasText: '账号授权' }).first().click();
    await expect(page.getByRole('heading', { level: 1, name: '账号授权' })).toBeVisible();

    // Authorize a read-only OAuth account through the UI.
    await page.getByRole('button', { name: '添加 OAuth 账号' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toBeVisible();

    await dialog.getByLabel('账号备注').fill('RO E2E Account');
    await dialog.getByLabel('Client ID').fill('stub-client-id.apps.googleusercontent.com');
    await dialog.getByLabel('Client Secret').fill('GOCSPX-stub-secret');

    const oauthUrlPromise = page.waitForResponse(
      (res) => res.url().includes('/api/oauth/url') && res.request().method() === 'POST'
    );
    await dialog.getByRole('button', { name: /打开 Google 授权页/ }).click();
    const oauthUrlResp = await oauthUrlPromise;
    expect(oauthUrlResp.status()).toBe(200);
    const oauthUrlBody = (await oauthUrlResp.json()) as { url: string; state: string };
    expect(oauthUrlBody.url).toContain('drive.readonly');
    expect(oauthUrlBody.state).toBeTruthy();

    await dialog
      .getByPlaceholder('粘贴回调 URL (含 ?code=...) 或授权码')
      .fill(`${liveEnv.baseUrl}/api/oauth/callback?code=ro-auth-code&state=${oauthUrlBody.state}`);

    const exchangeRoPromise = page.waitForResponse(
      (res) => res.url().includes('/api/oauth/exchange') && res.request().method() === 'POST'
    );
    await dialog.getByRole('button', { name: '换取 Token', exact: true }).click();
    const exchangeRoResp = await exchangeRoPromise;
    expect(exchangeRoResp.status()).toBe(200);
    const roAccount = (await exchangeRoResp.json()) as {
      id: string;
      email: string;
      read_only_lock: boolean;
    };
    expect(roAccount.email).toContain('@example.com');
    expect(roAccount.read_only_lock).toBe(true);

    await expect(page.getByText('RO E2E Account', { exact: true })).toBeVisible();

    // Reload to verify SQLite persistence of read_only_lock.
    await page.reload();
    await expect(sidebar).toBeVisible({ timeout: 15_000 });
    await sidebar.locator('button', { hasText: '账号授权' }).first().click();
    await expect(page.getByText('RO E2E Account', { exact: true })).toBeVisible();

    const accountsAfterReload = await api.get('/api/accounts');
    expect(accountsAfterReload.status()).toBe(200);
    const storedAccounts = (await accountsAfterReload.json()) as Array<{
      id: string;
      read_only_lock: boolean;
    }>;
    expect(storedAccounts.find((a) => a.id === roAccount.id)?.read_only_lock).toBe(true);

    // Bind a drive to the read-only account and confirm cloud write actions fail with HTTP 403.
    const roDriveResp = await api.post('/api/drives', {
      drive_id: 'drv-ro-1',
      drive_name: 'ReadOnly Shared Drive',
      account_id: roAccount.id,
      is_team_drive: true,
    });
    expect(roDriveResp.status()).toBe(200);

    const blockedWriteResp = await api.post('/api/fm/mkdir', {
      medium: 'cloud',
      drive_id: 'drv-ro-1',
      parent_id: 'drv-ro-1',
      name: 'ShouldFailFolder',
    });
    expect(blockedWriteResp.status()).toBe(403);

    // Authorize a second read-write OAuth account through the UI and verify writes succeed.
    await page.evaluate(() => {
      window.open = () => null;
    });
    await page.getByRole('button', { name: '添加 OAuth 账号' }).click();
    const rwDialog = page.getByRole('dialog');
    await expect(rwDialog).toBeVisible();

    await rwDialog.getByLabel('账号备注').fill('RW E2E Account');
    await rwDialog.getByLabel('Client ID').fill('stub-client-id.apps.googleusercontent.com');
    await rwDialog.getByLabel('Client Secret').fill('GOCSPX-stub-secret');
    await rwDialog.getByRole('button', { name: '读写与共享盘管理' }).click();

    const oauthRwUrlPromise = page.waitForResponse(
      (res) => res.url().includes('/api/oauth/url') && res.request().method() === 'POST'
    );
    await rwDialog.getByRole('button', { name: /打开 Google 授权页/ }).click();
    const oauthRwUrlBody = (await (await oauthRwUrlPromise).json()) as {
      url: string;
      state: string;
    };
    expect(oauthRwUrlBody.url).toContain('auth%2Fdrive');

    await rwDialog
      .getByPlaceholder('粘贴回调 URL (含 ?code=...) 或授权码')
      .fill(
        `${liveEnv.baseUrl}/api/oauth/callback?code=rw-auth-code&state=${oauthRwUrlBody.state}`
      );

    const exchangeRwPromise = page.waitForResponse(
      (res) => res.url().includes('/api/oauth/exchange') && res.request().method() === 'POST'
    );
    await rwDialog.getByRole('button', { name: '换取 Token', exact: true }).click();
    const exchangeRwResp = await exchangeRwPromise;
    expect(exchangeRwResp.status()).toBe(200);
    const rwAccount = (await exchangeRwResp.json()) as {
      id: string;
      email: string;
      read_only_lock: boolean;
    };
    expect(rwAccount.email).toContain('@example.com');
    expect(rwAccount.read_only_lock).toBe(false);

    const rwDriveResp = await api.post('/api/drives', {
      drive_id: 'drv-rw-1',
      drive_name: 'ReadWrite Shared Drive',
      account_id: rwAccount.id,
      is_team_drive: true,
    });
    expect(rwDriveResp.status()).toBe(200);

    const allowedWriteResp = await api.post('/api/fm/mkdir', {
      medium: 'cloud',
      drive_id: 'drv-rw-1',
      parent_id: 'drv-rw-1',
      name: 'AllowedFolder',
    });
    expect(allowedWriteResp.status()).toBe(200);
    expect(
      liveEnv.stub.requests.some((r) => r.method === 'POST' && r.pathname === '/drive/v3/files')
    ).toBe(true);
  });
});
