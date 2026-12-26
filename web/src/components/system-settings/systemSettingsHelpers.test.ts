import { describe, expect, it } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import {
  buildConfigBackupFilename,
  buildGdWebhookCallbackUrl,
  buildStandardOAuthRedirectUri,
  computeSectionDirty,
  formatOutboundAllowlist,
  normalizeSystemConfig,
  parseOutboundAllowlist,
} from './systemSettingsHelpers';
import { DEFAULT_STRM_DEFS, DEFAULT_UPDATE_CONFIG } from './systemSettingsTypes';

describe('systemSettingsHelpers', () => {
  it('merges missing strm_defaults and update fields with defaults', () => {
    const cfg = makeConfig({ strm_defaults: undefined, update: undefined });
    const normalized = normalizeSystemConfig(cfg);
    expect(normalized.strm_defaults).toEqual(DEFAULT_STRM_DEFS);
    expect(normalized.update).toEqual(DEFAULT_UPDATE_CONFIG);

    const partial = makeConfig({
      strm_defaults: {
        ...DEFAULT_STRM_DEFS,
        default_strm_mode: 'local',
      },
    });
    expect(normalizeSystemConfig(partial).strm_defaults?.default_strm_mode).toBe('local');
  });

  it('formats and parses outbound allowlist entries across newline, comma, and semicolon separators', () => {
    expect(formatOutboundAllowlist(undefined)).toBe('');
    expect(formatOutboundAllowlist(['127.0.0.1', 'emby'])).toBe('127.0.0.1\nemby');
    expect(parseOutboundAllowlist(' 127.0.0.1 \n 10.0.0.0/8, emby; plex \n\n')).toEqual([
      '127.0.0.1',
      '10.0.0.0/8',
      'emby',
      'plex',
    ]);
    expect(parseOutboundAllowlist('   \n ; , ')).toEqual([]);
  });

  it('builds normalized Google Drive webhook callback URLs with fallback defaults', () => {
    expect(buildGdWebhookCallbackUrl()).toBe('https://example.com/gd-webhook');
    expect(buildGdWebhookCallbackUrl('https://media.example.org///', '///hooks/gd')).toBe(
      'https://media.example.org/hooks/gd'
    );
    expect(buildGdWebhookCallbackUrl('https://strm.example.com', '/gd-webhook')).toBe(
      'https://strm.example.com/gd-webhook'
    );
  });

  it('builds standard OAuth redirect URIs with publicUrl, origin, and default fallbacks', () => {
    expect(buildStandardOAuthRedirectUri('https://strm.example.com///', 'http://localhost')).toBe(
      'https://strm.example.com/api/oauth/callback'
    );
    expect(buildStandardOAuthRedirectUri('   ', 'https://panel.local///')).toBe(
      'https://panel.local/api/oauth/callback'
    );
    expect(buildStandardOAuthRedirectUri(undefined, undefined)).toBe(
      'http://127.0.0.1:8686/api/oauth/callback'
    );
  });

  it('builds ISO date backup filenames', () => {
    expect(buildConfigBackupFilename(new Date('2026-04-15T18:30:00Z'))).toBe(
      'strmflow-config-2026-04-15.json'
    );
    expect(buildConfigBackupFilename()).toMatch(/^strmflow-config-\d{4}-\d{2}-\d{2}\.json$/);
  });

  it('computes per-section dirty flags independently and keeps backup always clean', () => {
    const base = normalizeSystemConfig(makeConfig());
    expect(computeSectionDirty(base, structuredClone(base))).toEqual({
      auth: false,
      network: false,
      webhook: false,
      defaults: false,
      logging: false,
      update: false,
      backup: false,
    });

    const legacySslDraft = structuredClone(base);
    legacySslDraft.server.ssl_enabled = true;
    expect(computeSectionDirty(base, legacySslDraft).auth).toBe(false);

    const authDraft = structuredClone(base);
    authDraft.server.restrict_to_domain = true;
    expect(computeSectionDirty(base, authDraft)).toEqual({
      auth: true,
      network: false,
      webhook: false,
      defaults: false,
      logging: false,
      update: false,
      backup: false,
    });

    const networkDraft = structuredClone(base);
    networkDraft.server.outbound_allowlist = ['127.0.0.1'];
    expect(computeSectionDirty(base, networkDraft)).toEqual({
      auth: false,
      network: true,
      webhook: false,
      defaults: false,
      logging: false,
      update: false,
      backup: false,
    });

    const webhookDraft = structuredClone(base);
    webhookDraft.server.debounce_seconds = 30;
    expect(computeSectionDirty(base, webhookDraft)).toEqual({
      auth: false,
      network: false,
      webhook: true,
      defaults: false,
      logging: false,
      update: false,
      backup: false,
    });

    const defaultsDraft = structuredClone(base);
    defaultsDraft.strm_defaults = {
      ...DEFAULT_STRM_DEFS,
      default_min_video_size_mb: 50,
    };
    expect(computeSectionDirty(base, defaultsDraft)).toEqual({
      auth: false,
      network: false,
      webhook: false,
      defaults: true,
      logging: false,
      update: false,
      backup: false,
    });

    const loggingDraft = structuredClone(base);
    loggingDraft.logging.log_level = 'debug';
    expect(computeSectionDirty(base, loggingDraft)).toEqual({
      auth: false,
      network: false,
      webhook: false,
      defaults: false,
      logging: true,
      update: false,
      backup: false,
    });

    const updateDraft = structuredClone(base);
    updateDraft.update = {
      ...(updateDraft.update || {
        channel: 'auto',
        auto_check_enabled: true,
        check_interval_hours: 6,
        auto_update_enabled: false,
        notify_on_new_version: true,
        watchtower_url: '',
        watchtower_token: '',
      }),
      auto_update_enabled: true,
    };
    expect(computeSectionDirty(base, updateDraft)).toEqual({
      auth: false,
      network: false,
      webhook: false,
      defaults: false,
      logging: false,
      update: true,
      backup: false,
    });
  });

  it('treats missing optional server, strm_defaults, and update fields consistently when computing dirty flags', () => {
    const rawConfig = makeConfig({
      strm_defaults: undefined,
      update: undefined,
      server: {
        ...makeConfig().server,
        restrict_to_domain: undefined as unknown as boolean,
        outbound_allowlist: undefined,
        oauth_redirect_uri: undefined,
        rclone_wait_seconds: undefined as unknown as number,
      },
    });
    const rawDraft = structuredClone(rawConfig);

    expect(computeSectionDirty(rawConfig, rawDraft)).toEqual({
      auth: false,
      network: false,
      webhook: false,
      defaults: false,
      logging: false,
      update: false,
      backup: false,
    });
  });
});
