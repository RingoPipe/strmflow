import { expect, test as base, type APIResponse, type Page } from '@playwright/test';
import { startLiveFullstackEnv, type LiveFullstackEnv } from './liveServer';

export interface FullstackApiClient {
  get(pathname: string): Promise<APIResponse>;
  post(pathname: string, data?: unknown): Promise<APIResponse>;
  put(pathname: string, data?: unknown): Promise<APIResponse>;
}

export interface FullstackFixtures {
  liveEnv: LiveFullstackEnv;
  authenticatedPage: Page;
  api: FullstackApiClient;
}

export function getDesktopNav(page: Page) {
  return page.getByRole('complementary').getByRole('navigation', { name: '主导航' });
}

export async function navigateDesktopModule(page: Page, label: string | RegExp): Promise<void> {
  const nav = getDesktopNav(page);
  await expect(nav).toBeVisible({ timeout: 15_000 });
  await nav.getByRole('button', { name: label }).first().click();
}

export async function loginViaUi(page: Page, baseUrl: string, password: string): Promise<void> {
  await page.goto(baseUrl);
  const passwordInput = page.getByLabel('密码');
  await expect(passwordInput).toBeVisible({ timeout: 15_000 });
  const usernameInput = page.getByLabel('用户名');
  if (await usernameInput.isVisible()) {
    await usernameInput.fill('admin');
  }
  await passwordInput.fill(password);
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.getByRole('navigation', { name: '主导航' })).toBeVisible({ timeout: 15_000 });
}

export const test = base.extend<FullstackFixtures>({
  // eslint-disable-next-line no-empty-pattern -- Playwright requires object destructuring for fixture parameters.
  liveEnv: async ({}, use) => {
    const env = await startLiveFullstackEnv();
    try {
      await use(env);
    } finally {
      await env.close();
    }
  },
  authenticatedPage: async ({ page, liveEnv }, use) => {
    await loginViaUi(page, liveEnv.baseUrl, liveEnv.adminPassword);
    await use(page);
  },
  api: async ({ authenticatedPage, liveEnv }, use) => {
    const originHeaders = { origin: liveEnv.baseUrl };
    await use({
      get: (pathname: string) => authenticatedPage.request.get(`${liveEnv.baseUrl}${pathname}`),
      post: (pathname: string, data?: unknown) =>
        authenticatedPage.request.post(`${liveEnv.baseUrl}${pathname}`, {
          data,
          headers: originHeaders,
        }),
      put: (pathname: string, data?: unknown) =>
        authenticatedPage.request.put(`${liveEnv.baseUrl}${pathname}`, {
          data,
          headers: originHeaders,
        }),
    });
  },
});

export { expect };
