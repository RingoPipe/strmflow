import type { AppConfig } from '../../types/config';
import { serializeNormalized } from '../../hooks/useConfigDraft';
import { normalizeBrandIcon } from '../shell/brandIcons';
import {
  DEFAULT_STRM_DEFS,
  DEFAULT_UPDATE_CONFIG,
  type SettingsSection,
} from './systemSettingsTypes';

export function normalizeSystemConfig(cfg: AppConfig): AppConfig {
  return {
    ...cfg,
    strm_defaults: { ...DEFAULT_STRM_DEFS, ...(cfg.strm_defaults || {}) },
    update: { ...DEFAULT_UPDATE_CONFIG, ...(cfg.update || {}) },
  };
}

export function formatOutboundAllowlist(allowlist?: string[]): string {
  return (allowlist || []).join('\n');
}

export function parseOutboundAllowlist(raw: string): string[] {
  return raw
    .split(/[\n,;]+/)
    .map((s) => s.trim())
    .filter(Boolean);
}

export function buildGdWebhookCallbackUrl(publicUrl?: string, webhookPath?: string): string {
  const base = (publicUrl || 'https://example.com').replace(/\/+$/, '');
  const path = (webhookPath || '/gd-webhook').replace(/^\/+/, '');
  return `${base}/${path}`;
}

export function buildStandardOAuthRedirectUri(publicUrl?: string, origin?: string): string {
  const base = (publicUrl?.trim() || origin || 'http://127.0.0.1:8686').replace(/\/+$/, '');
  return `${base}/api/oauth/callback`;
}

const SENSITIVE_HEADER_RE = /(authorization|cookie|token|secret|api[-_]?key|password|credential)/i;
const OVERLY_BROAD_ALLOWLIST_SET = new Set(['*', '0.0.0.0/0', '::/0']);
const SUPPORTED_PROXY_SCHEMES = new Set(['http:', 'https:', 'socks5:', 'socks5h:']);
const URL_CREDENTIALS_RE = /([a-z][a-z0-9+.-]*:\/\/)([^/@\s]+@)/gi;
const BEARER_SECRET_RE = /(Bearer\s+)([^\s,;]+)/gi;
const QUERY_SECRET_RE = /([?&](?:api[-_]?key|token|secret|password|access_token)=)([^&\s]+)/gi;
const CRON_FIELD_RE = /^[\d*/,-]+$/;

function hasControlChar(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) {
      return true;
    }
  }
  return false;
}

function hasControlOrSpace(value: string): boolean {
  return /\s/.test(value) || hasControlChar(value);
}

export function isSafeHttpUrl(raw?: string | null): boolean {
  const trimmed = raw?.trim();
  if (!trimmed || hasControlOrSpace(trimmed) || /^https?:\/\/\//i.test(trimmed)) {
    return false;
  }
  try {
    const parsed = new URL(trimmed);
    return (
      (parsed.protocol === 'http:' || parsed.protocol === 'https:') && parsed.hostname.length > 0
    );
  } catch {
    return false;
  }
}

export function isValidProxyUrl(raw?: string | null): boolean {
  const trimmed = raw?.trim();
  if (!trimmed) return true;
  if (hasControlOrSpace(trimmed) || /^(?:https?|socks5h?):\/\/\//i.test(trimmed)) {
    return false;
  }
  try {
    const parsed = new URL(trimmed);
    return SUPPORTED_PROXY_SCHEMES.has(parsed.protocol) && parsed.hostname.length > 0;
  } catch {
    return false;
  }
}

export function isValidStrmBaseUrl(raw?: string | null): boolean {
  if (!raw || !raw.trim()) return true;
  return !hasControlChar(raw);
}

export function isValidWebhookPath(raw?: string | null): boolean {
  const trimmed = raw?.trim();
  if (!trimmed || !trimmed.startsWith('/') || hasControlOrSpace(trimmed)) {
    return false;
  }
  const segments = trimmed.split('/').filter(Boolean);
  if (segments.length === 0) {
    return false;
  }
  return !segments.some((seg) => seg === '.' || seg === '..');
}

export function isValidCronExpression(raw?: string | null): boolean {
  const trimmed = raw?.trim();
  if (!trimmed || hasControlChar(trimmed)) {
    return false;
  }
  const parts = trimmed.split(/\s+/);
  if (parts.length !== 5 && parts.length !== 6) {
    return false;
  }
  return parts.every((part) => CRON_FIELD_RE.test(part));
}

export function sanitizeErrorMessage(
  message: string,
  secrets?: ReadonlyArray<string | undefined | null>
): string {
  let sanitized = message
    .replace(URL_CREDENTIALS_RE, '$1***@')
    .replace(BEARER_SECRET_RE, '$1***')
    .replace(QUERY_SECRET_RE, '$1***');

  if (secrets) {
    for (const secret of secrets) {
      const trimmed = secret?.trim();
      if (trimmed && trimmed.length >= 4) {
        sanitized = sanitized.split(trimmed).join('***');
      }
    }
  }
  return sanitized;
}

export function collectDraftSecrets(draft: AppConfig): string[] {
  const candidates: Array<string | undefined> = [
    draft.auth.password,
    draft.auth.api_token,
    draft.server.gd_webhook_secret,
    draft.oauth_draft?.client_secret,
    draft.strm_defaults?.tmdb_api_key,
    draft.update?.watchtower_token,
  ];

  const proxyUrl = draft.google.proxy_url?.trim();
  if (proxyUrl) {
    try {
      const parsed = new URL(proxyUrl);
      if (parsed.password) candidates.push(parsed.password);
    } catch {
      // Ignore malformed proxy URLs when extracting password credentials.
    }
  }

  return candidates.filter((item): item is string => Boolean(item && item.trim().length >= 4));
}

export interface SystemSettingsFieldError {
  section: SettingsSection;
  field: string;
  message: string;
}

export interface SystemSettingsValidationResult {
  errors: Record<string, string>;
  firstError: SystemSettingsFieldError | null;
}

export function validateSystemSettingsDraft(draft: AppConfig): SystemSettingsValidationResult {
  const errors: Record<string, string> = {};
  let firstError: SystemSettingsFieldError | null = null;

  const record = (section: SettingsSection, field: string, message: string) => {
    if (!errors[field]) {
      errors[field] = message;
    }
    if (!firstError) {
      firstError = { section, field, message };
    }
  };

  if (!draft.auth.username.trim()) {
    record('auth', 'auth.username', '管理员账号不能为空');
  }

  if (!isValidProxyUrl(draft.google.proxy_url)) {
    record(
      'network',
      'google.proxy_url',
      '代理地址格式无效，请使用 http://、https://、socks5:// 或 socks5h:// 开头并包含主机名。'
    );
  }

  if (
    !Number.isFinite(draft.google.qps_limit) ||
    draft.google.qps_limit < 0.1 ||
    draft.google.qps_limit > 1000
  ) {
    record('network', 'google.qps_limit', 'Google API 速率 (QPS) 需在 0.1–1000 之间');
  }

  const listDelayMs = draft.google.list_delay_ms ?? 250;
  if (!Number.isFinite(listDelayMs) || listDelayMs < 0 || listDelayMs > 60000) {
    record('network', 'google.list_delay_ms', '分页请求延迟需在 0–60000 ms 之间');
  }

  const trimmedPublicUrl = draft.server.public_url?.trim() || '';
  if (trimmedPublicUrl && !isSafeHttpUrl(trimmedPublicUrl)) {
    record('webhook', 'server.public_url', '公网域名必须是有效的 http:// 或 https:// URL');
  }

  if (!isValidWebhookPath(draft.server.gd_webhook_path)) {
    record('webhook', 'server.gd_webhook_path', '接收路径必须以 / 开头且不能包含空白或路径穿越段');
  }

  const trimmedOAuthUri = draft.server.oauth_redirect_uri?.trim() || '';
  if (trimmedOAuthUri && !isSafeHttpUrl(trimmedOAuthUri)) {
    record(
      'webhook',
      'server.oauth_redirect_uri',
      'OAuth 回调地址必须是有效的 http:// 或 https:// URL。'
    );
  }

  if (
    !Number.isFinite(draft.server.debounce_seconds) ||
    draft.server.debounce_seconds < 0 ||
    draft.server.debounce_seconds > 86400
  ) {
    record('webhook', 'server.debounce_seconds', '聚批防抖窗口需在 0–86400 秒之间');
  }

  const rcloneWait = draft.server.rclone_wait_seconds ?? 5;
  if (!Number.isFinite(rcloneWait) || rcloneWait < 0 || rcloneWait > 3600) {
    record('webhook', 'server.rclone_wait_seconds', 'Rclone 刷新后等待需在 0–3600 秒之间');
  }

  if (
    !Number.isFinite(draft.server.fallback_poll_minutes) ||
    draft.server.fallback_poll_minutes < 0 ||
    draft.server.fallback_poll_minutes > 43200
  ) {
    record('webhook', 'server.fallback_poll_minutes', '定时轮询间隔需在 0–43200 分钟之间');
  }

  const defs = draft.strm_defaults || DEFAULT_STRM_DEFS;
  const outputRoot = defs.default_strm_output_root?.trim() || '';
  if (!outputRoot || hasControlChar(outputRoot)) {
    record(
      'defaults',
      'strm_defaults.default_strm_output_root',
      '默认输出根目录不能为空且不能包含控制字符'
    );
  }

  if (!isValidStrmBaseUrl(defs.default_cloud_base_url)) {
    record(
      'defaults',
      'strm_defaults.default_cloud_base_url',
      '默认直链 Base URL 不能包含非法控制字符'
    );
  }

  if (!Number.isFinite(defs.default_min_video_size_mb) || defs.default_min_video_size_mb < 0) {
    record('defaults', 'strm_defaults.default_min_video_size_mb', '默认最小体积不能为负数');
  }

  const maxMetaSize = defs.default_max_meta_size_mb ?? 100;
  if (!Number.isFinite(maxMetaSize) || maxMetaSize < 0) {
    record('defaults', 'strm_defaults.default_max_meta_size_mb', '默认元数据上限不能为负数');
  }

  const stashTtl = defs.cross_drive_stash_ttl_minutes ?? 15;
  if (!Number.isFinite(stashTtl) || stashTtl < 1 || stashTtl > 120) {
    record(
      'defaults',
      'strm_defaults.cross_drive_stash_ttl_minutes',
      '跨盘暂存保留时长需在 1–120 分钟之间'
    );
  }

  const logDir = draft.logging.log_dir?.trim() || '';
  if (draft.logging.log_save_enabled && (!logDir || hasControlChar(logDir))) {
    record('logging', 'logging.log_dir', '开启写入磁盘日志时，日志存储目录不能为空');
  }

  const minLogMaxSizeMb = draft.logging.log_save_enabled ? 1 : 0;
  if (
    !Number.isFinite(draft.logging.log_max_size_mb) ||
    draft.logging.log_max_size_mb < minLogMaxSizeMb ||
    draft.logging.log_max_size_mb > 10240
  ) {
    record(
      'logging',
      'logging.log_max_size_mb',
      draft.logging.log_save_enabled
        ? '启用日志保存时，单文件上限需在 1–10240 MB 之间'
        : '单文件上限需在 0–10240 MB 之间'
    );
  }

  const minRetentionDays = draft.logging.cleanup_enabled ? 1 : 0;
  if (
    !Number.isFinite(draft.logging.retention_days) ||
    draft.logging.retention_days < minRetentionDays ||
    draft.logging.retention_days > 3650
  ) {
    record(
      'logging',
      'logging.retention_days',
      draft.logging.cleanup_enabled
        ? '启用日志清理时，保留天数需在 1–3650 天之间'
        : '保留天数需在 0–3650 天之间'
    );
  }

  if (draft.logging.cleanup_enabled && !isValidCronExpression(draft.logging.cleanup_cron)) {
    record(
      'logging',
      'logging.cleanup_cron',
      '清理 Cron 表达式格式无效（需为 5 位或 6 位标准字段）'
    );
  }

  const updateCfg = draft.update || DEFAULT_UPDATE_CONFIG;
  if (
    updateCfg.auto_check_enabled &&
    (!Number.isFinite(updateCfg.check_interval_hours) ||
      updateCfg.check_interval_hours < 1 ||
      updateCfg.check_interval_hours > 168)
  ) {
    record('update', 'update.check_interval_hours', '检测周期需在 1–168 小时之间');
  }

  const watchtowerUrl = updateCfg.watchtower_url?.trim() || '';
  if (watchtowerUrl && !isSafeHttpUrl(watchtowerUrl)) {
    record(
      'update',
      'update.watchtower_url',
      'Watchtower URL 必须是有效的 http:// 或 https:// URL'
    );
  }

  return { errors, firstError };
}

export function findOverlyBroadAllowlistEntries(entries?: string[]): string[] {
  return (entries || []).filter((entry) => OVERLY_BROAD_ALLOWLIST_SET.has(entry.trim()));
}

export function generateSecureToken(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
    const bytes = new Uint8Array(16);
    crypto.getRandomValues(bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
  }
  throw new Error('当前浏览器不支持安全随机数生成，无法生成新令牌');
}

function stripProxyCredentials(raw?: string): string {
  if (!raw?.trim()) return raw ?? '';
  try {
    const parsed = new URL(raw);
    if (!parsed.username && !parsed.password) return raw;
    parsed.username = '';
    parsed.password = '';
    return parsed.toString().replace(/\/$/, '');
  } catch {
    return '';
  }
}

function redactSensitiveHeaders(headers?: Record<string, string>): Record<string, string> {
  if (!headers) return {};
  const sanitized: Record<string, string> = {};
  for (const [key, value] of Object.entries(headers)) {
    if (!SENSITIVE_HEADER_RE.test(key)) {
      sanitized[key] = value;
    }
  }
  return sanitized;
}

export function sanitizeConfigForBackupExport(config: AppConfig): AppConfig {
  const cloned = structuredClone(config);
  cloned.auth.password = '';
  cloned.auth.api_token = '';
  cloned.server.gd_webhook_secret = '';
  cloned.google.proxy_url = stripProxyCredentials(cloned.google.proxy_url);
  if (cloned.oauth_draft) {
    cloned.oauth_draft.client_secret = '';
  }
  if (cloned.telegram) {
    cloned.telegram.bot_token = '';
    if (cloned.telegram.tmdb_api_key) {
      cloned.telegram.tmdb_api_key = '';
    }
  }
  if (cloned.wechat) {
    cloned.wechat.appsecret = '';
    cloned.wechat.bot_webhook_key = '';
    cloned.wechat.proxy_url = stripProxyCredentials(cloned.wechat.proxy_url);
  }
  if (cloned.custom_notify) {
    cloned.custom_notify.url = stripProxyCredentials(cloned.custom_notify.url);
    cloned.custom_notify.headers = redactSensitiveHeaders(cloned.custom_notify.headers);
  }
  if (Array.isArray(cloned.rclone_targets)) {
    cloned.rclone_targets = cloned.rclone_targets.map((target) => ({
      ...target,
      host: stripProxyCredentials(target.host),
      password: '',
      ...(target.clear_password ? { clear_password: false } : {}),
    }));
  }
  if (Array.isArray(cloned.alist_targets)) {
    cloned.alist_targets = cloned.alist_targets.map((target) => ({
      ...target,
      host: stripProxyCredentials(target.host),
      token: '',
    }));
  }
  if (Array.isArray(cloned.emby_servers)) {
    cloned.emby_servers = cloned.emby_servers.map((server) => ({
      ...server,
      host: stripProxyCredentials(server.host),
      api_key: '',
    }));
  }
  if (cloned.emby_webhook) {
    cloned.emby_webhook.callback_secret = '';
  }
  if (cloned.moviepilot) {
    cloned.moviepilot.host = stripProxyCredentials(cloned.moviepilot.host);
    cloned.moviepilot.api_key = '';
    if (cloned.moviepilot.clear_api_key) {
      cloned.moviepilot.clear_api_key = false;
    }
  }
  if (Array.isArray(cloned.outbound_webhooks)) {
    cloned.outbound_webhooks = cloned.outbound_webhooks.map((hook) => ({
      ...hook,
      url: stripProxyCredentials(hook.url),
      secret: '',
      ...(hook.clear_secret ? { clear_secret: false } : {}),
      headers: redactSensitiveHeaders(hook.headers),
    }));
  }
  if (cloned.strm_defaults) {
    if (cloned.strm_defaults.tmdb_api_key) {
      cloned.strm_defaults.tmdb_api_key = '';
    }
    if (cloned.strm_defaults.clear_tmdb_api_key) {
      cloned.strm_defaults.clear_tmdb_api_key = false;
    }
  }
  if (cloned.update) {
    cloned.update.watchtower_url = stripProxyCredentials(cloned.update.watchtower_url);
    cloned.update.watchtower_token = '';
    if (cloned.update.clear_watchtower_token) {
      cloned.update.clear_watchtower_token = false;
    }
  }
  return cloned;
}

export function buildConfigBackupFilename(now: Date = new Date()): string {
  return `strmflow-config-${now.toISOString().slice(0, 10)}.json`;
}

export function computeSectionDirty(
  config: AppConfig,
  draft: AppConfig
): Record<SettingsSection, boolean> {
  const baseDefs = { ...DEFAULT_STRM_DEFS, ...(config.strm_defaults || {}) };
  const draftDefs = draft.strm_defaults || DEFAULT_STRM_DEFS;
  const baseUpdate = { ...DEFAULT_UPDATE_CONFIG, ...(config.update || {}) };
  const draftUpdate = draft.update || DEFAULT_UPDATE_CONFIG;

  return {
    auth:
      serializeNormalized({
        auth: draft.auth,
        brand_icon: normalizeBrandIcon(draft.server.brand_icon),
        restrict_to_domain: draft.server.restrict_to_domain ?? false,
      }) !==
      serializeNormalized({
        auth: config.auth,
        brand_icon: normalizeBrandIcon(config.server.brand_icon),
        restrict_to_domain: config.server.restrict_to_domain ?? false,
      }),
    network:
      serializeNormalized({
        google: draft.google,
        block_private_outbound: Boolean(draft.server.block_private_outbound),
        outbound_allowlist: draft.server.outbound_allowlist || [],
      }) !==
      serializeNormalized({
        google: config.google,
        block_private_outbound: Boolean(config.server.block_private_outbound),
        outbound_allowlist: config.server.outbound_allowlist || [],
      }),
    webhook:
      serializeNormalized({
        public_url: draft.server.public_url,
        oauth_redirect_uri: draft.server.oauth_redirect_uri || '',
        gd_webhook_path: draft.server.gd_webhook_path,
        gd_webhook_secret: draft.server.gd_webhook_secret,
        debounce_seconds: draft.server.debounce_seconds,
        rclone_wait_seconds: draft.server.rclone_wait_seconds ?? 5,
        fallback_poll_minutes: draft.server.fallback_poll_minutes,
      }) !==
      serializeNormalized({
        public_url: config.server.public_url,
        oauth_redirect_uri: config.server.oauth_redirect_uri || '',
        gd_webhook_path: config.server.gd_webhook_path,
        gd_webhook_secret: config.server.gd_webhook_secret,
        debounce_seconds: config.server.debounce_seconds,
        rclone_wait_seconds: config.server.rclone_wait_seconds ?? 5,
        fallback_poll_minutes: config.server.fallback_poll_minutes,
      }),
    defaults: serializeNormalized(draftDefs) !== serializeNormalized(baseDefs),
    logging: serializeNormalized(draft.logging) !== serializeNormalized(config.logging),
    update: serializeNormalized(draftUpdate) !== serializeNormalized(baseUpdate),
    backup: false,
  };
}
