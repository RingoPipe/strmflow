import { expect, test } from '@playwright/test';
import { installMockApi } from './fixtures';

test.describe('Live SSE log stream ingestion', () => {
  test('ingests realtime SSE events into LogsCenterPanel while ignoring heartbeat comments', async ({
    page,
  }) => {
    let sseCalls = 0;

    await installMockApi(page, {
      customHandler: async (route, _method, pathname) => {
        if (pathname === '/api/events') {
          sseCalls += 1;
          const payload1 = JSON.stringify({
            id: 501,
            timestamp: '2026-01-01T10:15:00Z',
            level: 'INFO',
            scope: 'strm_sync',
            message: 'SSE realtime sync started for Movies',
          });
          const payload2 = JSON.stringify({
            id: 502,
            timestamp: '2026-01-01T10:15:02Z',
            level: 'WARN',
            scope: 'gdrive',
            message: 'SSE rate limit backoff triggered',
          });

          const body =
            sseCalls === 1
              ? `retry: 60000\n: heartbeat\ndata: {malformed-json\n\ndata: ${payload1}\n\ndata: ${payload2}\n\n`
              : 'retry: 60000\n: heartbeat\n\n';

          await route.fulfill({
            status: 200,
            contentType: 'text/event-stream',
            body,
          });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    await page
      .locator('aside nav[aria-label="主导航"] button', { hasText: '运行日志' })
      .first()
      .click();
    await expect(page.getByRole('heading', { level: 1, name: '运行日志' })).toBeVisible();

    await expect(page.getByText('SSE realtime sync started for Movies')).toBeVisible();
    await expect(page.getByText('SSE rate limit backoff triggered')).toBeVisible();
  });
});
