import { expect, test } from '@playwright/test';
import { installMockApi, navigateDesktopModule } from './fixtures';

test.describe('Live SSE log stream ingestion', () => {
  test('ingests realtime SSE events into LogsCenterPanel while ignoring heartbeat comments', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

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

    await navigateDesktopModule(page, '运行日志');
    await expect(page.getByRole('heading', { level: 1, name: '运行日志' })).toBeVisible();

    const logRegion = page.getByRole('log', { name: '实时运行日志' });
    await expect(logRegion).toContainText('SSE realtime sync started for Movies');
    await expect(logRegion).toContainText('SSE rate limit backoff triggered');
    expect(pageErrors).toEqual([]);
  });

  test('renders empty state, recovers from SSE disconnect banner, and filters logs by level and keyword', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    let sseMode: 'error' | 'stream' = 'error';
    let deliveredStream = false;

    await installMockApi(page, {
      customHandler: async (route, _method, pathname) => {
        if (pathname === '/api/events') {
          if (sseMode === 'error') {
            await route.fulfill({
              status: 502,
              contentType: 'application/json',
              body: JSON.stringify({ error: 'upstream unavailable' }),
            });
            return true;
          }
          if (!deliveredStream) {
            deliveredStream = true;
            const infoPayload = JSON.stringify({
              id: 601,
              timestamp: '2026-01-01T11:00:00Z',
              level: 'INFO',
              scope: 'strm_sync',
              message: 'Recovered sync batch completed',
            });
            const warnPayload = JSON.stringify({
              id: 602,
              timestamp: '2026-01-01T11:00:02Z',
              level: 'WARN',
              scope: 'gdrive',
              message: 'Drive quota warning threshold reached',
            });
            const errorPayload = JSON.stringify({
              id: 603,
              timestamp: '2026-01-01T11:00:04Z',
              level: 'ERROR',
              scope: 'emby',
              message: 'Emby refresh failed with HTTP 503',
            });
            await route.fulfill({
              status: 200,
              contentType: 'text/event-stream',
              body: `retry: 60000\ndata: ${infoPayload}\n\ndata: ${warnPayload}\n\ndata: ${errorPayload}\n\n`,
            });
            return true;
          }
          await route.fulfill({
            status: 200,
            contentType: 'text/event-stream',
            body: 'retry: 60000\n: keepalive\n\n',
          });
          return true;
        }
        return false;
      },
    });

    // Pause fake clock before navigation so background SSE reconnect timers stay frozen until manual reconnect.
    await page.clock.pauseAt(new Date('2026-01-01T11:00:00Z'));
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    await navigateDesktopModule(page, '运行日志');
    await expect(page.getByRole('heading', { level: 1, name: '运行日志' })).toBeVisible();

    // Disconnected empty stream renders both the empty state and the disconnect alert banner.
    const logRegion = page.getByRole('log', { name: '实时运行日志' });
    await expect(logRegion).toContainText('暂无日志');

    const disconnectAlert = page
      .getByRole('alert')
      .filter({ hasText: '实时日志流已断开，新日志暂不会自动推送。' });
    await expect(disconnectAlert).toBeVisible();

    sseMode = 'stream';
    const reconnectBtn = disconnectAlert.getByRole('button', { name: '立即重连' });
    await reconnectBtn.focus();
    await expect(reconnectBtn).toBeFocused();
    await page.keyboard.press('Enter');
    await page.clock.resume();
    await expect(disconnectAlert).toHaveCount(0);
    await expect(logRegion).toContainText('Recovered sync batch completed');
    await expect(logRegion).toContainText('Drive quota warning threshold reached');
    await expect(logRegion).toContainText('Emby refresh failed with HTTP 503');

    // Filter by level WARN and ERROR.
    const levelSelect = page.getByLabel('按日志级别筛选');
    await levelSelect.selectOption('WARN');
    await expect(logRegion).toContainText('Drive quota warning threshold reached');
    await expect(logRegion).not.toContainText('Recovered sync batch completed');

    await levelSelect.selectOption('ERROR');
    await expect(logRegion).toContainText('Emby refresh failed with HTTP 503');
    await expect(logRegion).not.toContainText('Drive quota warning threshold reached');

    // Non-matching keyword renders empty state; clearing filters restores all logs.
    const keywordInput = page.getByLabel('筛选模块或关键字');
    await keywordInput.fill('nonexistent-token-xyz');
    await expect(logRegion).toContainText('暂无日志');

    await keywordInput.fill('');
    await levelSelect.selectOption('ALL');
    await expect(logRegion).toContainText('Recovered sync batch completed');
    await expect(logRegion).toContainText('Drive quota warning threshold reached');
    await expect(logRegion).toContainText('Emby refresh failed with HTTP 503');

    expect(pageErrors).toEqual([]);
  });
});
