import type { Page, Route } from '@playwright/test';

export interface MockApiOptions {
  authEnabled?: boolean;
  authenticated?: boolean;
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
      await fulfillJson(route, buildMockConfig(authEnabled));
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
