import { expect, test, type Page } from '@playwright/test';
import { fulfillJson, installMockApi } from './fixtures';

async function navigateMobileModule(page: Page, label: string): Promise<void> {
  const menuBtn = page.getByRole('button', { name: '打开导航菜单' });
  await menuBtn.click();
  const drawer = page.getByRole('dialog');
  await expect(drawer).toBeVisible();
  await drawer
    .getByRole('button', {
      name: new RegExp(`^${label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`),
    })
    .first()
    .click();
  await expect(drawer).toHaveCount(0);
  await expect(page.locator('header [aria-current="page"]')).toHaveText(label);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const MOBILE_VIEWPORTS = [
  { name: 'iPhone SE 320px', width: 320, height: 568, theme: 'fog-light' },
  { name: 'Android Via 360px', width: 360, height: 740, theme: 'mist-light' },
  { name: 'iPhone mini 375px', width: 375, height: 667, theme: 'carbon-dark' },
  { name: 'iPhone 15 390px', width: 390, height: 844, theme: 'carbon-dark' },
  { name: 'Pro Max 430px', width: 430, height: 932, theme: 'soft-graphite' },
];

const CORE_MODULES = [
  '仪表盘',
  '账号授权',
  '网盘与目录树',
  '文件管理',
  '同步任务',
  '工作流编排',
  '执行记录',
  '挂载与缓存',
  '媒体服务器',
  '消息与 Webhook',
  '系统设置',
  '运行日志',
];

for (const vp of MOBILE_VIEWPORTS) {
  test(`mobile layout integrity on ${vp.name}`, async ({ page }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    await page.setViewportSize({ width: vp.width, height: vp.height });
    await page.addInitScript((theme) => {
      localStorage.setItem('strmflow_theme', theme);
    }, vp.theme);

    await installMockApi(page, {
      authEnabled: true,
      approvals: [
        {
          id: 'ap-1',
          task_id: 'task-1',
          task_name: '国漫连载',
          created_at: '2026-12-15T11:00:00Z',
          reason: '删除超过阈值',
          delete_strm_paths: ['/strm/a.strm'],
          delete_folder_paths: [],
        },
      ],
    });

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

    for (const label of CORE_MODULES) {
      if (label !== '仪表盘') {
        await navigateMobileModule(page, label);
      }

      const metrics = await page.evaluate(() => {
        const vw = window.innerWidth;
        const docSW = document.documentElement.scrollWidth;
        const main = document.getElementById('main-content');
        const mainSW = main ? main.scrollWidth : 0;
        const mainCW = main ? main.clientWidth : 0;
        const headerTitle = document.querySelector('header [aria-current="page"]');
        const headerTitleRect = headerTitle ? headerTitle.getBoundingClientRect() : null;
        const header = document.querySelector('header');
        const headerRect = header ? header.getBoundingClientRect() : null;
        const headerButtons = Array.from(document.querySelectorAll('header button')).filter((b) => {
          const r = b.getBoundingClientRect();
          return r.width > 0 && r.height > 0;
        });
        const headerTitleOverlapsBtn = headerTitleRect
          ? headerButtons.some((b) => {
              const br = b.getBoundingClientRect();
              return br.left < headerTitleRect.right - 1 && br.right > headerTitleRect.left + 1;
            })
          : false;
        const tinyInputs = Array.from(
          document.querySelectorAll(
            'input:not([type=checkbox]):not([type=radio]), select, textarea'
          )
        )
          .filter((el) => {
            const r = el.getBoundingClientRect();
            return r.width > 0 && r.height > 0;
          })
          .map((el) => ({
            tag: el.tagName,
            fontSize: parseFloat(getComputedStyle(el).fontSize || '16'),
            label: el.getAttribute('aria-label') || el.getAttribute('placeholder') || '',
          }))
          .filter((item) => item.fontSize < 15.5);

        return {
          vw,
          docSW,
          mainSW,
          mainCW,
          headerTitleWidth: headerTitleRect ? Math.round(headerTitleRect.width) : 0,
          headerRight: headerRect ? Math.round(headerRect.right) : 0,
          headerTitleOverlapsBtn,
          tinyInputs,
        };
      });

      expect(metrics.docSW, `${vp.name} ${label} docSW`).toBeLessThanOrEqual(metrics.vw + 1);
      expect(metrics.mainSW, `${vp.name} ${label} mainSW`).toBeLessThanOrEqual(metrics.mainCW + 2);
      expect(
        metrics.headerTitleWidth,
        `${vp.name} ${label} header title width`
      ).toBeGreaterThanOrEqual(36);
      expect(metrics.headerTitleOverlapsBtn, `${vp.name} ${label} header overlap`).toBe(false);
      expect(metrics.tinyInputs, `${vp.name} ${label} iOS zoom inputs`).toEqual([]);
    }

    expect(pageErrors).toEqual([]);
  });
}

test('mobile operational parity for active jobs, batch badges, and virtualized files at 320px', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await page.addInitScript(() => {
    localStorage.setItem('strmflow_theme', 'fog-light');
  });

  const cancelledJobIds: string[] = [];
  const entries = Array.from({ length: 80 }, (_, idx) => ({
    id: `/data/strm/Episode-${String(idx).padStart(3, '0')}.mkv`,
    name: `Episode-${String(idx).padStart(3, '0')}.mkv`,
    path: `/data/strm/Episode-${String(idx).padStart(3, '0')}.mkv`,
    parent_id: '/data/strm',
    is_dir: false,
    size: (idx + 1) * 1024 * 1024,
    modified_time: 1700000000 + idx * 60,
    ext: '.mkv',
    media_kind: 'video',
  }));

  await installMockApi(page, {
    authEnabled: false,
    customHandler: async (route, method, pathname) => {
      if (pathname === '/api/accounts') {
        await fulfillJson(route, [
          {
            id: 'acc-1',
            name: 'Primary OAuth',
            email: 'admin@example.com',
            auth_type: 'oauth',
            client_id: 'cid',
            client_secret: 'csec',
            refresh_token: 'rtok',
            oauth_scopes: 'https://www.googleapis.com/auth/drive',
            qps_limit: null,
            enabled: true,
            read_only_lock: false,
            created_at: '2026-01-01T00:00:00Z',
          },
        ]);
        return true;
      }
      if (pathname === '/api/drives') {
        await fulfillJson(route, [
          {
            drive_id: 'drv-1',
            drive_name: 'Media Team Drive',
            remark: '主库',
            account_id: 'acc-1',
            is_team_drive: true,
            start_page_token: 'tok-1',
            watch_channel_id: 'ch-1',
            watch_resource_id: 'res-1',
            watch_expiration: null,
            total_nodes: 2400,
            last_full_sync_at: '2026-01-01T00:00:00Z',
            last_inc_sync_at: null,
          },
        ]);
        return true;
      }
      if (pathname === '/api/tasks') {
        await fulfillJson(route, [
          {
            id: 'task-1',
            name: 'Movies Sync',
            enabled: true,
            drive_id: 'drv-1',
            cloud_monitor_path: '/Movies',
            cloud_monitor_folder_id: 'folder-1',
            local_mount_root: '/mnt/gd/Movies',
            strm_output_dir: '/data/strm/Movies',
            folder_mappings: [
              {
                cloud_path: '/Movies',
                cloud_folder_id: 'folder-1',
                strm_sub_dir: '',
                local_mount_path: '/mnt/gd/Movies',
              },
            ],
            mount_check_group_id: '',
            realtime_webhook_enabled: true,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: 'cloud',
            cloud_link_type: 'cd2',
            cloud_base_url: 'http://127.0.0.1:19798',
            cloud_url_suffix: '',
            strm_strip_prefix: '',
            strm_exts: '.mkv;.mp4',
            min_video_size_mb: 10,
            exclude_keywords: 'sample',
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: 'drive_api',
            meta_exts: '.nfo;.jpg;.srt',
            conflict_policy: 'keep_local',
            local_only_policy: 'keep_local',
            upload_meta_whitelist: '.nfo;.srt',
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: '2026-01-02T08:30:00Z',
            last_status: '同步成功',
          },
        ]);
        return true;
      }
      if (pathname === '/api/jobs/active') {
        await fulfillJson(route, [
          {
            id: 'job-task-1',
            kind: 'task_sync',
            target_id: 'task-1',
            target_name: 'Movies Sync',
            action_label: '全量对齐',
            phase: '扫描目录 42/100',
            processed: 42,
            total: 100,
            started_at: '2026-12-15T11:00:00Z',
            elapsed_seconds: 25,
            state: 'running',
            can_cancel: true,
          },
          {
            id: 'job-drv-1',
            kind: 'tree_pull',
            target_id: 'drv-1',
            target_name: 'Media Team Drive',
            action_label: '全量拉取',
            phase: '拉取目录树分页 12',
            processed: 1200,
            total: 2400,
            started_at: '2026-12-15T11:00:00Z',
            elapsed_seconds: 35,
            state: 'running',
            can_pause: true,
            can_cancel: true,
          },
        ]);
        return true;
      }
      if (method === 'POST' && pathname === '/api/jobs/job-task-1/cancel') {
        cancelledJobIds.push('job-task-1');
        await fulfillJson(route, { ok: true });
        return true;
      }
      if (pathname === '/api/history') {
        await fulfillJson(route, [
          [
            '2026-12-15T10:30:00Z',
            {
              task_id: 'task-1',
              task_name: 'Meta Only Sync',
              mode: 'incremental_api',
              dry_run: false,
              duration_ms: 420,
              strm_created: 0,
              strm_updated: 0,
              strm_deleted: 0,
              folders_fast_deleted: 2,
              meta_downloaded: 5,
              meta_uploaded: 0,
              meta_deleted_or_gc: 3,
              duplicate_siblings_spared: 4,
              wash_upgrades_refreshed: 0,
              circuit_breaker_triggered: false,
              pending_approval_id: '',
              errors: [],
              sample_actions: [],
            },
          ],
        ]);
        return true;
      }
      if (pathname === '/api/fm/media') {
        await fulfillJson(route, [
          {
            id: 'local:/data/strm',
            medium: 'local',
            group: 'local',
            drive_id: '',
            label: 'STRM 输出',
            subtitle: '/data/strm',
            root_path: '/data/strm',
            read_only: false,
            removable: false,
          },
        ]);
        return true;
      }
      if (pathname === '/api/fm/list') {
        await fulfillJson(route, {
          medium: 'local',
          drive_id: '',
          current_path: '/data/strm',
          current_id: '/data/strm',
          read_only: false,
          live: false,
          breadcrumbs: [{ id: '/data/strm', name: 'strm', path: '/data/strm' }],
          entries,
        });
        return true;
      }
      return false;
    },
  });

  const assertNoHorizontalOverflow = async (screenName: string) => {
    const metrics = await page.evaluate(() => ({
      vw: window.innerWidth,
      docSW: document.documentElement.scrollWidth,
    }));
    expect(metrics.docSW, `${screenName} docSW`).toBeLessThanOrEqual(metrics.vw + 1);
  };

  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

  await navigateMobileModule(page, '同步任务');
  const taskCard = page.getByTestId('task-mobile-card-task-1');
  await expect(taskCard).toBeVisible();
  await expect(taskCard.getByText('全量对齐')).toBeVisible();
  await expect(taskCard.getByText(/扫描目录 42\/100/)).toBeVisible();
  const taskCancelBtn = taskCard.getByRole('button', { name: /停止/ });
  const taskCancelBox = await taskCancelBtn.boundingBox();
  expect(taskCancelBox?.height ?? 0).toBeGreaterThanOrEqual(44);
  expect(taskCancelBox?.width ?? 0).toBeGreaterThanOrEqual(44);
  await assertNoHorizontalOverflow('同步任务 active job');
  await taskCancelBtn.click();
  await page.getByRole('button', { name: '确认停止' }).click();
  await expect.poll(() => cancelledJobIds).toEqual(['job-task-1']);

  await navigateMobileModule(page, '网盘与目录树');
  const driveCard = page.getByTestId('drive-mobile-card-drv-1');
  await expect(driveCard).toBeVisible();
  await expect(driveCard.getByText('1,200')).toBeVisible();
  await expect(driveCard.getByText(/~2,400/)).toBeVisible();
  await expect(driveCard.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '50');
  await expect(driveCard.getByText('拉取目录树分页 12')).toBeVisible();
  await assertNoHorizontalOverflow('网盘与目录树 active job');

  await navigateMobileModule(page, '执行记录');
  await expect(page.getByText('整目录×2', { exact: true })).toBeVisible();
  await expect(page.getByText('元数据 +5', { exact: true })).toBeVisible();
  await expect(page.getByText('GC 3', { exact: true })).toBeVisible();
  await expect(page.getByText('同名保护×4', { exact: true })).toBeVisible();
  await assertNoHorizontalOverflow('执行记录 non-STRM badges');

  await navigateMobileModule(page, '文件管理');
  const modifiedSortBtn = page.getByRole('button', { name: '修改时间' });
  await expect(modifiedSortBtn).toBeVisible();
  const modifiedBox = await modifiedSortBtn.boundingBox();
  expect(modifiedBox?.height ?? 0).toBeGreaterThanOrEqual(44);
  expect(modifiedBox?.width ?? 0).toBeGreaterThanOrEqual(44);
  const renderedRowsCount = await page.locator('[data-index]').count();
  expect(renderedRowsCount).toBeGreaterThan(0);
  expect(renderedRowsCount).toBeLessThan(entries.length);
  await modifiedSortBtn.click();
  await assertNoHorizontalOverflow('文件管理 virtualized mobile');
});

test('mobile MetricStrip columns={3} dividers, card metadata parity, active-job headers, and modal bounds', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await page.addInitScript(() => {
    localStorage.setItem('strmflow_theme', 'fog-light');
  });

  await installMockApi(page, {
    authEnabled: false,
    customHandler: async (route, _method, pathname) => {
      if (pathname === '/api/accounts') {
        await fulfillJson(route, [
          {
            id: 'acc-1',
            name: 'Primary OAuth',
            email: 'admin@example.com',
            auth_type: 'oauth',
            client_id: 'cid',
            client_secret: 'csec',
            refresh_token: 'rtok',
            oauth_scopes: 'https://www.googleapis.com/auth/drive',
            qps_limit: null,
            enabled: true,
            read_only_lock: false,
            created_at: '2026-01-01T00:00:00Z',
          },
          {
            id: 'acc-watch',
            name: 'Push Listener',
            email: 'watch@example.com',
            auth_type: 'oauth',
            client_id: 'cid',
            client_secret: 'csec',
            refresh_token: 'rtok',
            oauth_scopes: 'https://www.googleapis.com/auth/drive',
            qps_limit: null,
            enabled: true,
            read_only_lock: false,
            created_at: '2026-01-01T00:00:00Z',
          },
          {
            id: 'sa-2',
            name: 'SA Worker 2',
            email: 'sa2@example.com',
            auth_type: 'service_account',
            client_id: '',
            client_secret: '',
            refresh_token: '',
            oauth_scopes: '',
            qps_limit: null,
            enabled: true,
            read_only_lock: false,
            created_at: '2026-01-01T00:00:00Z',
          },
        ]);
        return true;
      }
      if (pathname === '/api/pools') {
        await fulfillJson(route, {
          pools: [
            {
              id: 'pool-1',
              name: 'SA Fleet',
              account_ids: ['acc-1', 'sa-2'],
              strategy: 'round_robin',
              max_concurrency: 4,
              cooldown_base_secs: 60,
              created_at: '2026-01-01T00:00:00Z',
              description: '',
            },
          ],
          health: [],
          drive_roles: [],
        });
        return true;
      }
      if (pathname === '/api/drives') {
        await fulfillJson(route, [
          {
            drive_id: 'drv-1',
            drive_name: 'Primary Shared Media Drive',
            remark: '主库',
            account_id: 'acc-1',
            pool_id: 'pool-1',
            watch_account_id: 'acc-watch',
            is_team_drive: true,
            start_page_token: 'tok-1',
            watch_channel_id: 'ch-1',
            watch_resource_id: 'res-1',
            watch_expiration: null,
            total_nodes: 2400,
            last_full_sync_at: '2026-01-01T00:00:00Z',
            last_inc_sync_at: null,
          },
        ]);
        return true;
      }
      if (pathname === '/api/tasks') {
        await fulfillJson(route, [
          {
            id: 'task-1',
            name: 'Movies Subdir Sync',
            enabled: true,
            drive_id: 'drv-1',
            cloud_monitor_path: '/Movies',
            cloud_monitor_folder_id: 'folder-1',
            local_mount_root: '/mnt/gd/Movies',
            strm_output_dir: '/data/strm/base',
            folder_mappings: [
              {
                cloud_path: '/Movies/4K',
                cloud_folder_id: 'folder-1',
                strm_sub_dir: '4K-Remux',
                local_mount_path: '/mnt/gd/Movies/4K',
              },
            ],
            mount_check_group_id: '',
            realtime_webhook_enabled: true,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 0,
            num_threads: 6,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: 'cloud',
            cloud_link_type: 'cd2',
            cloud_base_url: 'http://127.0.0.1:19798',
            cloud_url_suffix: '',
            strm_strip_prefix: '',
            strm_exts: '.mkv;.mp4',
            min_video_size_mb: 10,
            exclude_keywords: 'sample',
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: 'drive_api',
            meta_exts: '.nfo;.jpg;.srt',
            conflict_policy: 'keep_local',
            local_only_policy: 'keep_local',
            upload_meta_whitelist: '.nfo;.srt',
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: '2026-01-02T08:30:00Z',
            last_status: '同步成功',
          },
        ]);
        return true;
      }
      if (pathname === '/api/jobs/active') {
        await fulfillJson(route, [
          {
            id: 'job-drv-1',
            kind: 'tree_pull',
            target_id: 'drv-1',
            target_name: 'Primary Shared Media Drive',
            action_label: '全量拉取',
            phase: '扫描中',
            processed: 500,
            total: 1000,
            started_at: '2026-12-15T11:00:00Z',
            elapsed_seconds: 15,
            state: 'running',
            can_pause: true,
            can_cancel: true,
          },
        ]);
        return true;
      }
      return false;
    },
  });

  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

  await navigateMobileModule(page, '消息与 Webhook');
  const strip3 = page.locator('[data-columns="3"]').first();
  await expect(strip3).toBeVisible();

  const dividersAt320 = await strip3.evaluate((el) =>
    Array.from(el.children).map((child) => ({
      borderTop: parseFloat(getComputedStyle(child).borderTopWidth || '0'),
      beforeContent: getComputedStyle(child, '::before').content,
    }))
  );
  expect(dividersAt320[0].borderTop).toBe(0);
  expect(dividersAt320[1].borderTop).toBeGreaterThan(0);
  expect(dividersAt320[2].borderTop).toBeGreaterThan(0);
  expect(dividersAt320[1].beforeContent).toBe('none');

  await page.setViewportSize({ width: 640, height: 740 });
  await expect
    .poll(async () => {
      const styles = await strip3.evaluate((el) =>
        Array.from(el.children).map((child) => ({
          borderTop: parseFloat(getComputedStyle(child).borderTopWidth || '0'),
          beforeContent: getComputedStyle(child, '::before').content,
        }))
      );
      return (
        styles[0].borderTop === 0 &&
        styles[1].borderTop === 0 &&
        styles[2].borderTop === 0 &&
        styles[0].beforeContent === 'none' &&
        styles[1].beforeContent !== 'none' &&
        styles[2].beforeContent !== 'none'
      );
    })
    .toBe(true);

  await page.setViewportSize({ width: 320, height: 568 });

  // Verify mobile drawer closes on Escape and restores keyboard focus to menu trigger.
  const menuToggle = page.getByRole('button', { name: '打开导航菜单' });
  await menuToggle.focus();
  await expect(menuToggle).toBeFocused();
  await page.keyboard.press('Enter');
  const navDrawer = page.getByRole('dialog');
  await expect(navDrawer).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(navDrawer).toHaveCount(0);
  await expect(menuToggle).toHaveAttribute('aria-expanded', 'false');
  await expect(menuToggle).toBeFocused();

  await navigateMobileModule(page, '同步任务');
  const taskCard = page.getByTestId('task-mobile-card-task-1');
  await expect(taskCard.getByText('SA Fleet (2)')).toBeVisible();
  await expect(taskCard.getByText('手动 6 流')).toBeVisible();
  await expect(taskCard.getByText('/Movies/4K')).toBeVisible();
  await expect(taskCard.getByText(/4K-Remux/)).toBeVisible();
  await expect(taskCard.getByText('→ /data/strm/base')).toBeVisible();

  await page.getByRole('button', { name: '新建任务' }).click();
  const taskDialog = page.getByRole('dialog');
  await expect(taskDialog).toBeVisible();
  const dialogBox = await taskDialog.boundingBox();
  expect(dialogBox?.height ?? 0).toBeLessThanOrEqual(568);
  expect(dialogBox?.width ?? 0).toBeLessThanOrEqual(320);
  await page.keyboard.press('Escape');
  await expect(taskDialog).not.toBeVisible();

  await navigateMobileModule(page, '网盘与目录树');
  for (const width of [320, 375]) {
    await page.setViewportSize({ width, height: 667 });
    const driveCard = page.getByTestId('drive-mobile-card-drv-1');
    await expect(driveCard.getByText('Push：Push Listener')).toBeVisible();
    await expect(driveCard.getByText(/SA Fleet/)).toBeVisible();
    const titleBox = await driveCard.getByText('Primary Shared Media Drive').boundingBox();
    expect(titleBox?.width ?? 0).toBeGreaterThanOrEqual(140);
    const overflow = await page.evaluate(() => ({
      vw: window.innerWidth,
      docSW: document.documentElement.scrollWidth,
    }));
    expect(overflow.docSW).toBeLessThanOrEqual(overflow.vw + 1);
  }
});
