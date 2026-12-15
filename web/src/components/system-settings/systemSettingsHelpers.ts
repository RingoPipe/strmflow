import type { AppConfig } from '../../types';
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
        ssl_enabled: draft.server.ssl_enabled ?? false,
        ssl_cert_path: draft.server.ssl_cert_path || '',
        ssl_key_path: draft.server.ssl_key_path || '',
      }) !==
      serializeNormalized({
        auth: config.auth,
        brand_icon: normalizeBrandIcon(config.server.brand_icon),
        restrict_to_domain: config.server.restrict_to_domain ?? false,
        ssl_enabled: config.server.ssl_enabled ?? false,
        ssl_cert_path: config.server.ssl_cert_path || '',
        ssl_key_path: config.server.ssl_key_path || '',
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
