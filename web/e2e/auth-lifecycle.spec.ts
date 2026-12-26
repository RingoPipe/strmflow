import { expect, test } from '@playwright/test';
import { fulfillJson, getDesktopNav, installMockApi } from './fixtures';

test.describe('Authentication lifecycle and 403 CSRF recovery', () => {
  test('handles initial 401 login, mid-session 401 expiry/re-login, and 403 CSRF error recovery', async ({
    page,
  }) => {
    let authenticated = false;
    let rejectApprovalWithCsrf = true;
    let approvals = [
      {
        id: 'batch-e2e-1',
        task_id: 'task-1',
        task_name: 'Movies Sync',
        created_at: '2026-01-01T00:00:00Z',
        reason: '净删除数量超过熔断阈值',
        delete_strm_paths: ['/data/strm/Movies/Old.strm'],
        delete_folder_paths: [],
      },
    ];

    await installMockApi(page, {
      authEnabled: true,
      customHandler: async (route, method, pathname) => {
        if (method === 'POST' && pathname === '/api/auth/login') {
          const payload = route.request().postDataJSON() as { username: string; password: string };
          if (payload.password !== 'secret-pass') {
            await fulfillJson(route, { error: '用户名或密码错误' }, 400);
            return true;
          }
          authenticated = true;
          await fulfillJson(route, { ok: true, username: payload.username });
          return true;
        }

        if (pathname === '/api/approvals' && method === 'GET') {
          if (!authenticated) {
            await fulfillJson(route, { error: 'unauthorized' }, 401);
            return true;
          }
          await fulfillJson(route, approvals);
          return true;
        }

        if (pathname === '/api/approvals/batch-e2e-1/approve' && method === 'POST') {
          if (!authenticated) {
            await fulfillJson(route, { error: 'unauthorized' }, 401);
            return true;
          }
          if (rejectApprovalWithCsrf) {
            await fulfillJson(route, { error: 'CSRF validation failed' }, 403);
            return true;
          }
          approvals = [];
          await fulfillJson(route, { strm_deleted: 1 });
          return true;
        }

        if (!authenticated && pathname !== '/api/events') {
          await fulfillJson(route, { error: 'unauthorized' }, 401);
          return true;
        }

        return false;
      },
    });

    await page.goto('/');

    // Initial 401 triggers LoginGate.
    await expect(page.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toBeVisible();

    await page.getByLabel('密码').fill('secret-pass');
    await page.getByRole('button', { name: '登录' }).click();
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    // Trigger 403 CSRF validation failed on approval mutation and recover cleanly.
    await page.getByRole('button', { name: /待办审批/ }).click();
    await expect(page.getByText('净删除数量超过熔断阈值')).toBeVisible();

    await page.getByRole('button', { name: '放行执行' }).click();
    await expect(page.getByTestId('toast-alert-region')).toContainText('CSRF validation failed');
    await expect(page.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toHaveCount(0);

    rejectApprovalWithCsrf = false;
    await page.getByRole('button', { name: '放行执行' }).click();
    await expect(page.getByText('暂无待处理的审批批次')).toBeVisible();
    const approvalsDialog = page.getByRole('dialog');
    await approvalsDialog.getByRole('button', { name: '关闭', exact: true }).click();
    await expect(approvalsDialog).toHaveCount(0);

    // Expire session mid-session; switching tabs triggers 401 -> LoginGate -> re-login recovery.
    const tasksNavBtn = getDesktopNav(page).getByRole('button', { name: '同步任务' });
    await expect(tasksNavBtn).toBeVisible();
    authenticated = false;
    await tasksNavBtn.click();
    await expect(page.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toBeVisible();

    const reloginPasswordInput = page.getByLabel('密码');
    await reloginPasswordInput.fill('secret-pass');
    await reloginPasswordInput.press('Enter');
    await expect(page.getByRole('heading', { level: 1, name: '同步任务' })).toBeVisible();
  });

  test('displays inline alert banner on invalid credentials and recovers on valid login', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    let authenticated = false;
    let simulateServerError = false;

    await installMockApi(page, {
      authEnabled: true,
      customHandler: async (route, method, pathname) => {
        if (method === 'POST' && pathname === '/api/auth/login') {
          if (simulateServerError) {
            await fulfillJson(route, { error: '鉴权服务暂时不可用' }, 500);
            return true;
          }
          const payload = route.request().postDataJSON() as { username: string; password: string };
          if (payload.password !== 'secret-pass') {
            await fulfillJson(route, { error: '用户名或密码错误' }, 400);
            return true;
          }
          authenticated = true;
          await fulfillJson(route, { ok: true, username: payload.username });
          return true;
        }
        if (!authenticated && pathname !== '/api/events') {
          await fulfillJson(route, { error: 'unauthorized' }, 401);
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toBeVisible();

    const usernameInput = page.getByLabel('用户名');
    const passwordInput = page.getByLabel('密码');
    await passwordInput.fill('wrong-pass');
    await page.getByRole('button', { name: '登录' }).click();

    const alertBanner = page.getByRole('alert');
    await expect(alertBanner).toBeVisible();
    await expect(alertBanner).toContainText('用户名或密码错误');
    await expect(usernameInput).toHaveAttribute('aria-invalid', 'true');
    await expect(passwordInput).toHaveAttribute('aria-invalid', 'true');

    // Transient server 500 error also surfaces cleanly via alert banner without crashing.
    simulateServerError = true;
    await passwordInput.fill('secret-pass');
    await passwordInput.press('Enter');
    await expect(alertBanner).toContainText('鉴权服务暂时不可用');
    simulateServerError = false;

    await passwordInput.press('Enter');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();
    await expect(page.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toHaveCount(0);

    expect(pageErrors).toEqual([]);
  });
});
