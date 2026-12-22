import { expect, test } from './fixtures';

test.describe('Full-stack authentication lifecycle and session security', () => {
  test('enforces login gate, issues HttpOnly session cookie across reload, blocks cross-origin CSRF, and invalidates session on logout', async ({
    page,
    liveEnv,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    // Unauthenticated API requests must be rejected with HTTP 401.
    const unauthOverview = await page.request.get(`${liveEnv.baseUrl}/api/overview`);
    expect(unauthOverview.status()).toBe(401);

    const unauthStatusResp = await page.request.get(`${liveEnv.baseUrl}/api/auth/status`);
    expect(unauthStatusResp.status()).toBe(200);
    const unauthStatus = (await unauthStatusResp.json()) as {
      auth_enabled: boolean;
      username?: string;
    };
    expect(unauthStatus.auth_enabled).toBe(true);
    expect(unauthStatus.username).toBeUndefined();

    // Navigating to the app renders the login gate.
    await page.goto(liveEnv.baseUrl);
    await expect(page.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toBeVisible({
      timeout: 15_000,
    });

    // Wrong password shows backend error alert and does not set a session cookie.
    const wrongLoginPromise = page.waitForResponse(
      (res) => res.url().includes('/api/auth/login') && res.request().method() === 'POST'
    );
    await page.getByLabel('密码').fill('wrong-password-123');
    await page.getByRole('button', { name: '登录' }).click();
    const wrongLoginResp = await wrongLoginPromise;
    expect(wrongLoginResp.status()).toBe(401);
    const wrongLoginBody = (await wrongLoginResp.json()) as { error?: string };
    expect(wrongLoginBody.error).toContain('用户名或密码错误');
    await expect(page.getByRole('alert')).toBeVisible();
    await expect(page.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toBeVisible();

    const cookiesAfterFailure = await page.context().cookies(liveEnv.baseUrl);
    expect(cookiesAfterFailure.find((c) => c.name === 'strmflow_session')).toBeUndefined();

    // Valid login succeeds and sets an HttpOnly SameSite=Lax session cookie.
    const okLoginPromise = page.waitForResponse(
      (res) => res.url().includes('/api/auth/login') && res.request().method() === 'POST'
    );
    await page.getByLabel('密码').fill(liveEnv.adminPassword);
    await page.getByRole('button', { name: '登录' }).click();
    const okLoginResp = await okLoginPromise;
    expect(okLoginResp.status()).toBe(200);

    const sidebar = page.getByRole('navigation', { name: '主导航' });
    await expect(sidebar).toBeVisible({ timeout: 15_000 });
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    const cookiesAfterLogin = await page.context().cookies(liveEnv.baseUrl);
    const sessionCookie = cookiesAfterLogin.find((c) => c.name === 'strmflow_session');
    expect(sessionCookie).toBeDefined();
    expect(sessionCookie?.httpOnly).toBe(true);
    expect(sessionCookie?.sameSite).toBe('Lax');
    expect(sessionCookie?.value).toBeTruthy();

    // HttpOnly cookie is not accessible from client-side JavaScript.
    const docCookie = await page.evaluate(() => document.cookie);
    expect(docCookie).not.toContain('strmflow_session');

    // Reload preserves the authenticated session without returning to LoginGate.
    await page.reload();
    await expect(sidebar).toBeVisible({ timeout: 15_000 });
    await expect(page.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toHaveCount(0);

    const authedStatusResp = await page.request.get(`${liveEnv.baseUrl}/api/auth/status`);
    expect(authedStatusResp.status()).toBe(200);
    const authedStatus = (await authedStatusResp.json()) as {
      auth_enabled: boolean;
      username?: string;
    };
    expect(authedStatus.auth_enabled).toBe(true);
    expect(authedStatus.username).toBe('admin');

    // Cross-origin state-changing request is blocked by CSRF origin validation.
    const csrfLogoutResp = await page.request.post(`${liveEnv.baseUrl}/api/auth/logout`, {
      headers: { origin: 'http://evil.example' },
    });
    expect(csrfLogoutResp.status()).toBe(403);
    const csrfBody = (await csrfLogoutResp.json()) as { error?: string };
    expect(csrfBody.error).toContain('CSRF');

    // Session remains active after rejected cross-origin logout.
    const stillAuthedOverview = await page.request.get(`${liveEnv.baseUrl}/api/overview`);
    expect(stillAuthedOverview.status()).toBe(200);

    // Clicking UI logout revokes the server-side session and returns to LoginGate.
    const logoutRespPromise = page.waitForResponse(
      (res) => res.url().includes('/api/auth/logout') && res.request().method() === 'POST'
    );
    await page.getByRole('button', { name: '退出登录' }).click();
    const logoutResp = await logoutRespPromise;
    expect(logoutResp.status()).toBe(200);

    await expect(page.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toBeVisible({
      timeout: 15_000,
    });

    const postLogoutOverview = await page.request.get(`${liveEnv.baseUrl}/api/overview`);
    expect(postLogoutOverview.status()).toBe(401);

    const postLogoutStatusResp = await page.request.get(`${liveEnv.baseUrl}/api/auth/status`);
    const postLogoutStatus = (await postLogoutStatusResp.json()) as { username?: string };
    expect(postLogoutStatus.username).toBeUndefined();

    // Re-logging in restores workspace access cleanly.
    await page.getByLabel('密码').fill(liveEnv.adminPassword);
    await page.getByRole('button', { name: '登录' }).click();
    await expect(sidebar).toBeVisible({ timeout: 15_000 });

    expect(pageErrors).toEqual([]);
  });
});
