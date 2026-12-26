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

const SENSITIVE_HEADER_RE = /(authorization|cookie|token|secret|api[-_]?key|password)/i;
const OVERLY_BROAD_ALLOWLIST_SET = new Set(['*', '0.0.0.0/0', '::/0']);
const SUPPORTED_PROXY_SCHEMES = new Set(['http:', 'https:', 'socks5:', 'socks5h:']);

export function isSafeHttpUrl(raw?: string | null): boolean {
  const trimmed = raw?.trim();
  if (!trimmed || /^https?:\/\/\//i.test(trimmed)) return false;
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
  try {
    const parsed = new URL(trimmed);
    return SUPPORTED_PROXY_SCHEMES.has(parsed.protocol) && parsed.hostname.length > 0;
  } catch {
    return false;
  }
}

export function findOverlyBroadAllowlistEntries(entries?: string[]): string[] {
  return (entries || []).filter((entry) => OVERLY_BROAD_ALLOWLIST_SET.has(entry.trim()));
}

export function generateSecureToken(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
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
    cloned.custom_notify.headers = redactSensitiveHeaders(cloned.custom_notify.headers);
  }
  if (Array.isArray(cloned.rclone_targets)) {
    cloned.rclone_targets = cloned.rclone_targets.map((target) => ({ ...target, password: '' }));
  }
  if (Array.isArray(cloned.alist_targets)) {
    cloned.alist_targets = cloned.alist_targets.map((target) => ({ ...target, token: '' }));
  }
  if (Array.isArray(cloned.emby_servers)) {
    cloned.emby_servers = cloned.emby_servers.map((server) => ({ ...server, api_key: '' }));
  }
  if (cloned.emby_webhook) {
    cloned.emby_webhook.callback_secret = '';
  }
  if (cloned.moviepilot) {
    cloned.moviepilot.api_key = '';
  }
  if (Array.isArray(cloned.outbound_webhooks)) {
    cloned.outbound_webhooks = cloned.outbound_webhooks.map((hook) => ({
      ...hook,
      secret: '',
      headers: redactSensitiveHeaders(hook.headers),
    }));
  }
  if (cloned.strm_defaults?.tmdb_api_key) {
    cloned.strm_defaults.tmdb_api_key = '';
  }
  if (cloned.update) {
    cloned.update.watchtower_token = '';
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
