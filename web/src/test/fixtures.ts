import type { AccountPool, GoogleAccount } from '../types/accounts';
import type { AppConfig } from '../types/config';
import type { OverviewResp } from '../types/dashboard';
import type { DriveRecord } from '../types/drives';
import type { FmEntry, FmStorageMedium } from '../types/filemanager';
import type { PendingApprovalBatch, SyncTask } from '../types/tasks';
import type { WorkflowDefinition } from '../types/workflows';
import { fetchMock } from './setup';

const NULL_BODY_STATUSES = new Set([204, 205, 304]);

export function jsonResponse(body: unknown, status = 200): Response {
  if (NULL_BODY_STATUSES.has(status)) {
    return new Response(null, { status });
  }
  const text = body === undefined ? '' : JSON.stringify(body);
  return new Response(text, {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

export interface RecordedRequest {
  url: string;
  method: string;
  headers: Record<string, string>;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any -- parsed JSON request payload for test assertions
  body: any;
}

export type MockRouteHandler = (
  req: RecordedRequest
) => Response | Promise<Response> | unknown | Promise<unknown>;

function extractHeaders(source: HeadersInit | undefined): Record<string, string> {
  const headers: Record<string, string> = {};
  if (!source) return headers;
  if (typeof (source as Headers).forEach === 'function' && !Array.isArray(source)) {
    (source as Headers).forEach((v, k) => {
      headers[k] = v;
    });
  } else if (Array.isArray(source)) {
    for (const [k, v] of source) headers[k] = v;
  } else {
    Object.assign(headers, source);
  }
  return headers;
}

function lookupRoute(
  routes: Record<string, MockRouteHandler>,
  key: string
): MockRouteHandler | undefined {
  return Object.prototype.hasOwnProperty.call(routes, key) ? routes[key] : undefined;
}

function parseBodyText(rawText: string): unknown {
  if (rawText.length === 0) return undefined;
  try {
    return JSON.parse(rawText);
  } catch {
    return rawText;
  }
}

export function installFetchRouter(
  routes: Record<string, MockRouteHandler>,
  fallback?: MockRouteHandler
): RecordedRequest[] {
  const calls: RecordedRequest[] = [];
  fetchMock.mockImplementation(async (input, init) => {
    const isRequest = typeof Request !== 'undefined' && input instanceof Request;
    const rawUrl =
      typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
    const method = (init?.method || (isRequest ? input.method : 'GET')).toUpperCase();
    const headers = extractHeaders(init?.headers ?? (isRequest ? input.headers : undefined));
    // eslint-disable-next-line @typescript-eslint/no-explicit-any -- parsed JSON request payload for test assertions
    let body: any = undefined;
    if (typeof init?.body === 'string') {
      body = parseBodyText(init.body);
    } else if (init?.body !== undefined && init.body !== null) {
      body = init.body;
    } else if (init?.body === undefined && isRequest && input.body !== null) {
      const rawText = await input.clone().text();
      body = parseBodyText(rawText);
    }
    const recorded: RecordedRequest = { url: rawUrl, method, headers, body };
    calls.push(recorded);

    const pathOnly = rawUrl.split(/[?#]/)[0];
    let pathnameOnly: string | null = null;
    if (/^https?:\/\//i.test(rawUrl)) {
      try {
        pathnameOnly = new URL(rawUrl).pathname;
      } catch {
        pathnameOnly = null;
      }
    }
    const keyWithMethod = `${method} ${pathOnly}`;
    const handler =
      lookupRoute(routes, `${method} ${rawUrl}`) ||
      lookupRoute(routes, keyWithMethod) ||
      (pathnameOnly ? lookupRoute(routes, `${method} ${pathnameOnly}`) : undefined) ||
      lookupRoute(routes, rawUrl) ||
      lookupRoute(routes, pathOnly) ||
      (pathnameOnly ? lookupRoute(routes, pathnameOnly) : undefined) ||
      fallback;
    if (!handler) {
      throw new Error(`No mock route for ${method} ${rawUrl}`);
    }
    const result = await handler(recorded);
    if (result instanceof Response) return result;
    return jsonResponse(result);
  });
  return calls;
}

export function makeConfig(overrides: Partial<AppConfig> = {}): AppConfig {
  return {
    auth: { enabled: false, username: 'admin', password: '', api_token: '' },
    server: {
      public_url: 'https://strm.example.com',
      gd_webhook_path: '/gd-webhook',
      gd_webhook_secret: '',
      restrict_to_domain: false,
      ssl_enabled: false,
      ssl_cert_path: '',
      ssl_key_path: '',
      debounce_seconds: 5,
      rclone_wait_seconds: 5,
      fallback_poll_minutes: 30,
    },
    google: {
      proxy_url: '',
      qps_limit: 5,
      list_delay_ms: 0,
      personal_drive_alias: 'My Drive',
    },
    oauth_draft: {
      account_remark: '',
      client_id: '',
      client_secret: '',
      redirect_uri: 'http://localhost:8686/api/oauth/callback',
      scope_mode: 'readonly',
    },
    logging: {
      log_level: 'info',
      log_save_enabled: false,
      log_dir: './logs',
      log_max_size_mb: 10,
      cleanup_enabled: false,
      retention_days: 7,
      cleanup_cron: '0 4 * * *',
    },
    mount_checks: [],
    telegram: {
      enabled: false,
      bot_token: '',
      chat_id: '',
      user_whitelist: '',
      use_google_proxy: false,
      notify_realtime_strm: false,
      notify_sync_task: false,
      notify_circuit_breaker: false,
      notify_emby_event: false,
      filter_words: '',
    },
    wechat: {
      enabled: false,
      mode: 'app',
      corpid: '',
      appsecret: '',
      agentid: '',
      touser: '',
      proxy_url: '',
      bot_webhook_key: '',
      notify_realtime_strm: false,
      notify_sync_task: false,
      notify_circuit_breaker: false,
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
      default_strm_output_root: '/data/strm',
      default_strm_mode: 'cloud',
      default_cloud_link_type: 'cd2',
      default_cloud_base_url: 'http://127.0.0.1:19798',
      default_cloud_url_suffix: '',
      default_strm_exts: '.mkv;.mp4;.avi',
      default_meta_exts: '.nfo;.jpg;.srt',
      default_upload_whitelist: '.nfo;.srt',
      default_min_video_size_mb: 10,
      default_exclude_keywords: 'sample;预告',
    },
    file_manager_roots: [],
    ...overrides,
  };
}

export function makeOverview(overrides: Partial<OverviewResp> = {}): OverviewResp {
  return {
    total_accounts: 1,
    total_drives: 1,
    total_indexed_nodes: 100,
    total_tasks: 1,
    enabled_tasks: 1,
    active_watches: 0,
    pending_approvals: 0,
    today_completed_tasks: 0,
    history_completed_tasks: 0,
    uptime_seconds: 120,
    uptime_display: '2m',
    recent_history: [],
    active_jobs: [],
    ...overrides,
  };
}

export function makeAccount(overrides: Partial<GoogleAccount> = {}): GoogleAccount {
  return {
    id: 'acc-1',
    name: 'Primary OAuth',
    email: 'admin@example.com',
    auth_type: 'oauth',
    client_id: 'client-1.apps.googleusercontent.com',
    client_secret: 'secret-1',
    refresh_token: 'refresh-1',
    oauth_scopes: 'https://www.googleapis.com/auth/drive',
    qps_limit: null,
    enabled: true,
    read_only_lock: false,
    created_at: '2026-01-01T00:00:00Z',
    ...overrides,
  };
}

export function makePool(overrides: Partial<AccountPool> = {}): AccountPool {
  return {
    id: 'pool-1',
    name: 'SA Pool 1',
    description: 'Test SA pool',
    account_ids: ['sa-1', 'sa-2'],
    strategy: 'least_inflight',
    max_concurrency: 0,
    cooldown_base_secs: 60,
    created_at: '2026-01-01T00:00:00Z',
    ...overrides,
  };
}

export function makeDrive(overrides: Partial<DriveRecord> = {}): DriveRecord {
  return {
    drive_id: 'drv-1',
    drive_name: 'Media Team Drive',
    remark: '',
    account_id: 'acc-1',
    pool_id: undefined,
    is_team_drive: true,
    start_page_token: 'tok-1',
    watch_channel_id: '',
    watch_resource_id: '',
    watch_expiration: null,
    total_nodes: 100,
    last_full_sync_at: '2026-01-01T00:00:00Z',
    last_inc_sync_at: null,
    ...overrides,
  };
}

export function makeTask(overrides: Partial<SyncTask> = {}): SyncTask {
  return {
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
    last_run_at: null,
    last_status: '未运行',
    ...overrides,
  };
}

export function makeApproval(overrides: Partial<PendingApprovalBatch> = {}): PendingApprovalBatch {
  return {
    id: 'batch-1',
    task_id: 'task-1',
    task_name: 'Movies Sync',
    created_at: '2026-01-01T00:00:00Z',
    reason: '净删除数量超过阈值 (250 > 200)',
    delete_strm_paths: ['/data/strm/Movies/OldFilm.strm'],
    delete_folder_paths: ['/data/strm/Movies/OldDir'],
    ...overrides,
  };
}

export function makeWorkflow(overrides: Partial<WorkflowDefinition> = {}): WorkflowDefinition {
  return {
    id: 'wf-1',
    name: 'Nightly Pipeline',
    description: 'Sync every night',
    enabled: true,
    webhook_token: 'secret-wf',
    nodes: [
      {
        id: 'n1',
        kind: 'trigger_cron',
        label: '每晚定时',
        x: 40,
        y: 80,
        config: { cron: '0 3 * * *' },
        on_error: 'stop',
      },
      {
        id: 'n2',
        kind: 'task_sync',
        label: '同步电影',
        x: 400,
        y: 80,
        config: { task_id: 'task-1', mode: 'full_tree', dry_run: false },
        on_error: 'stop',
      },
    ],
    edges: [{ id: 'e1', source: 'n1', source_port: 'out', target: 'n2' }],
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    last_run_at: null,
    last_status: '',
    ...overrides,
  };
}

export function makeMedium(overrides: Partial<FmStorageMedium> = {}): FmStorageMedium {
  return {
    id: 'local:/data/strm',
    medium: 'local',
    group: 'local',
    drive_id: '',
    label: 'STRM 输出',
    subtitle: '/data/strm',
    root_path: '/data/strm',
    read_only: false,
    removable: false,
    ...overrides,
  };
}

export function makeFmEntry(overrides: Partial<FmEntry> = {}): FmEntry {
  return {
    id: '/data/strm/Movie.mkv',
    name: 'Movie.mkv',
    path: '/data/strm/Movie.mkv',
    parent_id: '/data/strm',
    is_dir: false,
    size: 1024 * 1024,
    modified_time: 1700000000,
    ext: '.mkv',
    media_kind: 'video',
    ...overrides,
  };
}
