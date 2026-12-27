import { expect, test } from '@playwright/test';
import {
  MOCK_DASHBOARD_MEDIA,
  MOCK_OVERVIEW,
  buildMockAccount,
  buildMockEmbyServer,
  fulfillJson,
  installMockApi,
  navigateDesktopModule,
} from './fixtures';

test.describe('System health monitoring & dashboard signals E2E flows', () => {
  test('renders critical health alerts, navigates to owning modules, dismisses approvals, retries media errors, and recovers to healthy state', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    let failedMounts = [
      {
        rule_id: 'mnt-1',
        rule_name: 'Rclone 4K Mount',
        healthy: false,
        error: 'sentinel file missing',
        checked_at: '2026-12-26T10:00:00Z',
      },
    ];
    let watchAlerts = [
      {
        drive_id: 'drv-media',
        drive_name: 'Media Shared Drive',
        status: 'expired',
        remaining_hours: 0,
      },
      {
        drive_id: 'drv-anime',
        drive_name: 'Anime Drive',
        status: 'expiring_soon',
        remaining_hours: 4,
      },
    ];
    let recentFailedWorkflows = 2;
    let accountHealth = [
      {
        account_id: 'acc-dead',
        status: 'dead',
        success_count: 10,
        error_count: 5,
        denied_drives: [],
      },
      {
        account_id: 'acc-cool',
        status: 'cooling',
        success_count: 40,
        error_count: 1,
        denied_drives: [],
      },
    ];
    let tasks = [
      {
        id: 'task-1',
        name: 'Movies Sync',
        drive_id: 'drv-media',
        enabled: true,
        last_status: '同步失败：上游 503',
      },
    ];
    let approvals = [
      {
        id: 'apr-1',
        task_id: 'task-1',
        task_name: 'Movies Sync',
        created_at: '2026-12-26T09:30:00Z',
        reason: '净删除数量超过熔断阈值 (120 > 50)',
        delete_strm_paths: ['/data/strm/Movies/Old1.strm', '/data/strm/Movies/Old2.strm'],
        delete_folder_paths: [],
      },
    ];
    let failMedia = true;
    let embyConnected = false;

    await installMockApi(page, {
      config: {
        emby_servers: [buildMockEmbyServer({ enabled: true })],
      },
      customHandler: async (route, method, pathname) => {
        if (pathname === '/api/overview' && method === 'GET') {
          await fulfillJson(route, {
            ...MOCK_OVERVIEW,
            pending_approvals: approvals.length,
            failed_mounts: failedMounts,
            watch_alerts: watchAlerts,
            recent_failed_workflows: recentFailedWorkflows,
          });
          return true;
        }
        if (pathname === '/api/accounts' && method === 'GET') {
          await fulfillJson(route, [
            buildMockAccount({ id: 'acc-dead', name: 'Dead OAuth' }),
            buildMockAccount({ id: 'acc-cool', name: 'Cooling OAuth' }),
          ]);
          return true;
        }
        if (pathname === '/api/pools' && method === 'GET') {
          await fulfillJson(route, { pools: [], health: accountHealth, drive_roles: [] });
          return true;
        }
        if (pathname === '/api/tasks' && method === 'GET') {
          await fulfillJson(route, tasks);
          return true;
        }
        if (pathname === '/api/approvals' && method === 'GET') {
          await fulfillJson(route, approvals);
          return true;
        }
        const deleteApprovalMatch = pathname.match(/^\/api\/approvals\/([^/]+)$/);
        if (deleteApprovalMatch && method === 'DELETE') {
          const id = decodeURIComponent(deleteApprovalMatch[1]);
          approvals = approvals.filter((a) => a.id !== id);
          await fulfillJson(route, { ok: true });
          return true;
        }
        if (pathname === '/api/dashboard/media' && method === 'GET') {
          if (failMedia) {
            await fulfillJson(route, { error: '媒体库快照服务暂不可用' }, 503);
            return true;
          }
          await fulfillJson(route, {
            ...MOCK_DASHBOARD_MEDIA,
            emby_connected: embyConnected,
            emby_summaries: embyConnected
              ? [
                  {
                    server_id: 'emby-1',
                    server_name: '主 Emby',
                    public_host: 'https://emby.example.com',
                    emby_server_uid: 'uid-1',
                    movie_count: 120,
                    series_count: 35,
                    episode_count: 840,
                    libraries: [],
                  },
                ]
              : [],
          });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    // Media fetch failure surfaces inline alert banner with retry action.
    const mediaAlert = page.getByRole('alert').filter({ hasText: '媒体数据加载失败' });
    await expect(mediaAlert).toBeVisible();
    await expect(mediaAlert).toContainText('媒体库快照服务暂不可用');

    // Retry media fetch -> banner clears and offline Emby attention item appears.
    failMedia = false;
    await mediaAlert.getByRole('button', { name: '重试' }).click();
    await expect(mediaAlert).toHaveCount(0);

    // Verify Hero critical status indicator and Attention card alerts.
    await expect(page.getByText('存在异常需处理')).toBeVisible();
    const attentionCard = page.getByRole('region', { name: '需要处理' });
    await expect(attentionCard).toContainText('8 项');
    await expect(attentionCard.getByRole('button', { name: /防炸库熔断审批/ })).toBeVisible();
    await expect(attentionCard.getByRole('button', { name: /云盘挂载点掉盘异常/ })).toContainText(
      'Rclone 4K Mount探测失败'
    );
    await expect(attentionCard.getByRole('button', { name: /Push Watch 通道告警/ })).toContainText(
      '1 个通道失效或续期失败 · 1 个通道即将到期'
    );
    await expect(attentionCard.getByRole('button', { name: /工作流执行失败/ })).toContainText(
      '最近 24 小时有 2 次工作流运行失败或部分失败'
    );
    await expect(attentionCard.getByRole('button', { name: /Google 账号授权异常/ })).toBeVisible();
    await expect(attentionCard.getByRole('button', { name: /账号触发限流冷却/ })).toBeVisible();
    await expect(attentionCard.getByRole('button', { name: /同步任务执行异常/ })).toBeVisible();
    await expect(attentionCard.getByRole('button', { name: /Emby 服务器未连通/ })).toBeVisible();

    // Clicking mount alert navigates to Storage module.
    await attentionCard.getByRole('button', { name: /云盘挂载点掉盘异常/ }).click();
    await expect(page.getByRole('heading', { level: 1, name: '挂载与缓存' })).toBeVisible();

    // Return to Dashboard and dismiss pending approval batch via DeleteApprovalsModal.
    await navigateDesktopModule(page, '仪表盘');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();
    await attentionCard.getByRole('button', { name: /防炸库熔断审批/ }).click();

    const approvalDialog = page.getByRole('dialog');
    await expect(approvalDialog).toBeVisible();
    await expect(approvalDialog).toContainText('Movies Sync');
    await approvalDialog.getByRole('button', { name: /忽略/ }).first().click();
    await expect(approvalDialog).toContainText('暂无待处理的审批批次');
    await approvalDialog.getByRole('button', { name: '关闭', exact: true }).click();
    await expect(approvalDialog).toHaveCount(0);
    await expect(attentionCard.getByRole('button', { name: /防炸库熔断审批/ })).toHaveCount(0);

    // Clear critical errors while leaving one warning (cooling account) to verify warning Hero status.
    failedMounts = [];
    watchAlerts = [];
    recentFailedWorkflows = 0;
    accountHealth = [
      {
        account_id: 'acc-cool',
        status: 'cooling',
        success_count: 40,
        error_count: 1,
        denied_drives: [],
      },
    ];
    tasks = [{ ...tasks[0], last_status: '同步成功' }];
    embyConnected = true;

    await page.reload();
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();
    await expect(page.getByText('1 项待关注', { exact: true })).toBeVisible();
    await expect(attentionCard).toContainText('1 项');
    await expect(attentionCard.getByRole('button', { name: /账号触发限流冷却/ })).toBeVisible();

    // Clear the remaining warning to verify full recovery to all-clear state.
    accountHealth = [];
    await page.reload();
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();
    await expect(page.getByText('运行正常')).toBeVisible();
    await expect(attentionCard.getByText('状态平稳')).toBeVisible();
    await expect(attentionCard.getByText('当前没有需要处理的事项')).toBeVisible();

    expect(pageErrors).toEqual([]);
  });
});
