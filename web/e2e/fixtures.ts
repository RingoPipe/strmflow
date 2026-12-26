import type { Page, Route } from '@playwright/test';

export interface MockApiOptions {
  authEnabled?: boolean;
  config?: Record<string, unknown>;
  approvals?: Array<{
    id: string;
    task_id: string;
    task_name: string;
    created_at: string;
    reason: string;
    delete_strm_paths: string[];
    delete_folder_paths: string[];
  }>;
  customHandler?: (
    route: Route,
    method: string,
    pathname: string,
    url: URL
  ) => Promise<boolean> | boolean;
}

export function buildMockConfig(authEnabled = false) {
  return {
    auth: { enabled: authEnabled, username: 'admin', password: '', api_token: '' },
    server: {
      public_url: 'https://strmflow.example.com',
      gd_webhook_path: '/gd-webhook',
      gd_webhook_secret: '',
      restrict_to_domain: false,
      ssl_enabled: false,
      ssl_cert_path: '',
      ssl_key_path: '',
      debounce_seconds: 5,
      rclone_wait_seconds: 3,
      fallback_poll_minutes: 15,
      block_private_outbound: false,
      outbound_allowlist: [],
    },
    google: {
      proxy_url: '',
      qps_limit: 10,
      list_delay_ms: 50,
      personal_drive_alias: 'MyDrive',
    },
    oauth_draft: {
      account_remark: '',
      client_id: '',
      client_secret: '',
      redirect_uri: 'http://127.0.0.1:8686/api/oauth/callback',
      scope_mode: 'readonly',
      custom_scopes: [],
      login_hint: '',
    },
    logging: {
      log_level: 'info',
      log_save_enabled: true,
      log_dir: './logs',
      log_max_size_mb: 50,
      cleanup_enabled: true,
      retention_days: 14,
      cleanup_cron: '0 3 * * *',
    },
    mount_checks: [],
    telegram: {
      enabled: false,
      bot_token: '',
      chat_id: '',
      user_whitelist: '',
      use_google_proxy: false,
      notify_realtime_strm: true,
      notify_sync_task: true,
      notify_circuit_breaker: true,
      notify_emby_event: false,
      filter_words: '',
    },
    wechat: {
      enabled: false,
      mode: 'webhook_bot',
      corpid: '',
      appsecret: '',
      agentid: '',
      touser: '@all',
      proxy_url: '',
      bot_webhook_key: '',
      notify_realtime_strm: true,
      notify_sync_task: true,
      notify_circuit_breaker: true,
      notify_emby_event: false,
      filter_words: '',
    },
    custom_notify: {
      enabled: false,
      name: '',
      method: 'POST',
      url: '',
      headers: {},
      body_template: '',
    },
    rclone_shared_mappings: [],
    rclone_targets: [],
    alist_targets: [],
    emby_servers: [],
    emby_webhook: {
      callback_secret: '',
      push_library_new_to_notify: false,
      sync_delete_enabled: false,
      sync_delete_exclude_dirs: '',
    },
    outbound_webhooks: [],
    strm_defaults: {
      default_strm_output_root: '/strm',
      default_strm_mode: 'local',
      default_cloud_link_type: 'cd2',
      default_cloud_base_url: '',
      default_cloud_url_suffix: '',
      default_strm_exts: 'mkv,mp4,avi',
      default_meta_exts: 'nfo,jpg,png,srt,ass',
      default_upload_whitelist: '',
      default_exclude_keywords: '',
      default_min_video_size_mb: 0,
    },
    file_manager_roots: [],
  };
}

export const MOCK_OVERVIEW = {
  uptime_seconds: 120,
  uptime_display: '2分钟',
  total_accounts: 1,
  total_drives: 1,
  active_watches: 1,
  total_indexed_nodes: 256,
  total_tasks: 2,
  enabled_tasks: 2,
  pending_approvals: 0,
};

export const MOCK_DASHBOARD_MEDIA = {
  emby_connected: false,
  emby_summaries: [],
  latest_items: [],
  today_added_count: 0,
  today_deleted_count: 0,
  recent_added: [],
  recent_deleted: [],
  generated_at: '2026-01-01T00:00:00Z',
};

export function buildMockAccount(overrides: Record<string, unknown> = {}) {
  return {
    id: 'acc-1',
    name: '主媒体库 OAuth-01',
    auth_type: 'oauth',
    email: 'media.primary@gmail.com',
    client_id: 'cid-primary.apps.googleusercontent.com',
    client_secret: '',
    refresh_token: '',
    sa_private_key: '',
    access_token: 'tok-1',
    token_expiry: 1893456000,
    qps_limit: null,
    enabled: true,
    read_only_lock: false,
    has_refresh_token: true,
    has_client_secret: true,
    has_sa_private_key: false,
    ...overrides,
  };
}

export function buildMockPool(overrides: Record<string, unknown> = {}) {
  return {
    id: 'pool-1',
    name: '主力并发池',
    description: '媒体库日常拉树调度',
    account_ids: ['acc-1'],
    strategy: 'least_loaded',
    max_concurrency: 4,
    cooldown_base_secs: 60,
    ...overrides,
  };
}

export function buildMockDrive(overrides: Record<string, unknown> = {}) {
  return {
    drive_id: 'drv-media',
    account_id: 'acc-1',
    watch_account_id: '',
    pool_id: '',
    pull_concurrency_mode: 'auto',
    pull_concurrency: 0,
    pull_stream_cap: 0,
    drive_name: 'Media Shared Drive',
    remark: 'Movies and TV',
    is_team_drive: true,
    start_page_token: '100',
    watch_channel_id: '',
    watch_resource_id: '',
    watch_expiration: 0,
    total_nodes: 1280,
    last_full_sync_at: '2026-01-01T01:00:00Z',
    last_inc_sync_at: '2026-01-01T02:00:00Z',
    ...overrides,
  };
}

export function buildMockEmbyServer(overrides: Record<string, unknown> = {}) {
  return {
    id: 'emby-1',
    name: '主 Emby',
    enabled: true,
    host: 'http://127.0.0.1:8096',
    public_host: 'https://emby.example.com',
    api_key: 'emby-key-1',
    time_delay: 2,
    refresh_on_strm: true,
    refresh_on_metadata: true,
    refresh_on_wash: false,
    path_mappings: [{ from_prefix: '/data/strm', to_prefix: '/mnt/strm' }],
    ...overrides,
  };
}

export function buildMockHistoryEntry(
  ts: string,
  overrides: Record<string, unknown> = {}
): [string, Record<string, unknown>] {
  return [
    ts,
    {
      task_id: 'task-movies',
      task_name: 'Movies 4K Sync',
      mode: 'full_tree',
      dry_run: false,
      duration_ms: 1450,
      strm_created: 5,
      strm_updated: 1,
      strm_deleted: 0,
      folders_fast_deleted: 0,
      meta_downloaded: 3,
      meta_uploaded: 0,
      meta_deleted_or_gc: 0,
      duplicate_siblings_spared: 0,
      wash_upgrades_refreshed: 0,
      circuit_breaker_triggered: false,
      pending_approval_id: null,
      sample_actions: ['+ /data/strm/Movies/Dune.strm', '+ /data/strm/Movies/Dune.nfo'],
      errors: [],
      ...overrides,
    },
  ];
}

export function buildMockFmEntry(
  name: string,
  overrides: Record<string, unknown> = {}
): {
  id: string;
  name: string;
  path: string;
  parent_id: string;
  is_dir: boolean;
  size: number;
  modified_time: number;
  ext: string;
  media_kind: string;
} {
  const isDir = Boolean(overrides.is_dir);
  const parentPath = (overrides.parent_id as string | undefined) ?? '/data/strm';
  const fullPath = `${parentPath}/${name}`;
  const dotIdx = name.lastIndexOf('.');
  const ext = isDir ? '' : dotIdx > 0 ? name.slice(dotIdx) : '';
  return {
    id: fullPath,
    name,
    path: fullPath,
    parent_id: parentPath,
    is_dir: isDir,
    size: isDir ? 0 : 1024 * 1024 * 12,
    modified_time: 1700000000,
    ext,
    media_kind: isDir ? 'dir' : ext === '.strm' ? 'strm' : 'video',
    ...overrides,
  };
}

export function getDesktopNav(page: Page) {
  return page.getByRole('complementary').getByRole('navigation', { name: '主导航' });
}

export async function navigateDesktopModule(page: Page, label: string | RegExp): Promise<void> {
  const nav = getDesktopNav(page);
  await nav.getByRole('button', { name: label }).first().click();
}

export function fulfillJson(route: Route, body: unknown, status = 200) {
  return route.fulfill({
    status,
    contentType: 'application/json',
    body: JSON.stringify(body),
  });
}

export async function installMockApi(page: Page, options: MockApiOptions = {}) {
  const authEnabled = options.authEnabled ?? false;
  const approvals = options.approvals ?? [];
  let currentConfig: Record<string, unknown> = {
    ...buildMockConfig(authEnabled),
    ...(options.config ?? {}),
  };

  await page.route('**/api/**', async (route) => {
    const req = route.request();
    const method = req.method().toUpperCase();
    const url = new URL(req.url());
    const pathname = url.pathname;

    if (options.customHandler) {
      const handled = await options.customHandler(route, method, pathname, url);
      if (handled) return;
    }

    if (pathname === '/api/events') {
      await route.fulfill({
        status: 200,
        contentType: 'text/event-stream',
        body: 'retry: 60000\n: keepalive\n\n',
      });
      return;
    }

    if (pathname === '/api/overview') {
      await fulfillJson(route, {
        ...MOCK_OVERVIEW,
        pending_approvals: approvals.length,
      });
      return;
    }
    if (pathname === '/api/config') {
      if (method === 'PUT') {
        const nextConfig = req.postDataJSON() as Record<string, unknown>;
        currentConfig = { ...currentConfig, ...nextConfig };
        await fulfillJson(route, currentConfig);
        return;
      }
      await fulfillJson(route, currentConfig);
      return;
    }
    if (pathname === '/api/dashboard/media') {
      await fulfillJson(route, MOCK_DASHBOARD_MEDIA);
      return;
    }
    if (pathname === '/api/pools') {
      await fulfillJson(route, { pools: [], health: [], drive_roles: [] });
      return;
    }
    if (pathname === '/api/approvals') {
      await fulfillJson(route, approvals);
      return;
    }
    if (pathname === '/api/emby/force-refresh/inspect' && method === 'POST') {
      const body = (req.postDataJSON() as { target_path?: string } | null) ?? {};
      await fulfillJson(route, {
        resolved_path: body.target_path || '',
        rewritten_from: null,
        matched_task: null,
        cloud_meta_count: 0,
        missing_local_count: 0,
        diff_local_count: 0,
        synced_identical_count: 0,
        oversized_count: 0,
        sample_missing_names: [],
        sample_diff_names: [],
        can_pull_cloud_meta: false,
        reason: '未匹配到关联的网盘同步任务（仅可执行 Emby 刷新）',
      });
      return;
    }
    if (pathname === '/api/fm/move/inspect' && method === 'POST') {
      await fulfillJson(route, {
        same_drive: true,
        src_task: null,
        dst_task: null,
        src_local_path: '',
        dst_local_path: '',
        local_strm_count: 0,
        local_meta_count: 0,
        target_conflict_count: 0,
        default_enabled: false,
        suggested_strm_mode: 'meta_only',
        reason: '源与目标均未命中同步任务；可手动开启并指定本地源/目标目录进行元数据联动搬移',
      });
      return;
    }
    if (pathname === '/api/media-catalog/entries') {
      await fulfillJson(route, {
        task_id: url.searchParams.get('task_id') ?? '',
        task_name: 'Mock Task',
        drive_id: 'drv-1',
        has_tmdb_key: false,
        tmdb_source: 'none',
        bangumi_enabled: true,
        items: [],
      });
      return;
    }
    if (pathname === '/api/media-catalog/rules') {
      await fulfillJson(route, []);
      return;
    }
    if (pathname === '/api/media-catalog/merge-versions') {
      await fulfillJson(route, {
        renamed_cloud_files: 0,
        renamed_local_strms: 0,
        renamed_local_meta_files: 0,
        skipped: 0,
        errors: [],
      });
      return;
    }
    if (pathname === '/api/fm/media') {
      await fulfillJson(route, []);
      return;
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
        entries: [],
      });
      return;
    }

    await fulfillJson(route, []);
  });
}
