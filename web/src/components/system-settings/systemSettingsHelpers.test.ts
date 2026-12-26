import { describe, expect, it, vi } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import {
  buildConfigBackupFilename,
  buildGdWebhookCallbackUrl,
  buildStandardOAuthRedirectUri,
  collectDraftSecrets,
  computeSectionDirty,
  findOverlyBroadAllowlistEntries,
  formatOutboundAllowlist,
  generateSecureToken,
  isSafeHttpUrl,
  isValidCronExpression,
  isValidProxyUrl,
  isValidStrmBaseUrl,
  isValidWebhookPath,
  normalizeSystemConfig,
  parseOutboundAllowlist,
  sanitizeConfigForBackupExport,
  sanitizeErrorMessage,
  validateSystemSettingsDraft,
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

  it('validates safe HTTP(S) URLs, proxy URLs, and overly broad SSRF allowlist entries', () => {
    expect(isSafeHttpUrl('https://github.com/RingoPipe/strmflow')).toBe(true);
    expect(isSafeHttpUrl('http://127.0.0.1:8686')).toBe(true);
    expect(isSafeHttpUrl('javascript:alert(1)')).toBe(false);
    expect(isSafeHttpUrl('data:text/html,hi')).toBe(false);
    expect(isSafeHttpUrl('https://')).toBe(false);
    expect(isSafeHttpUrl('')).toBe(false);
    expect(isSafeHttpUrl(undefined)).toBe(false);

    expect(isValidProxyUrl('')).toBe(true);
    expect(isValidProxyUrl('   ')).toBe(true);
    expect(isValidProxyUrl('http://127.0.0.1:7890')).toBe(true);
    expect(isValidProxyUrl('socks5h://user:pass@127.0.0.1:1080')).toBe(true);
    expect(isValidProxyUrl('ftp://127.0.0.1:21')).toBe(false);
    expect(isValidProxyUrl('127.0.0.1:7890')).toBe(false);

    expect(
      findOverlyBroadAllowlistEntries(['127.0.0.1', '0.0.0.0/0', '::/0', '*', 'emby'])
    ).toEqual(['0.0.0.0/0', '::/0', '*']);
    expect(findOverlyBroadAllowlistEntries(undefined)).toEqual([]);
  });

  it('generates UUID v4 tokens via crypto.randomUUID or crypto.getRandomValues fallback', () => {
    const uuidPattern = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
    expect(generateSecureToken()).toMatch(uuidPattern);

    const originalRandomUUID = crypto.randomUUID;
    Object.defineProperty(crypto, 'randomUUID', {
      configurable: true,
      writable: true,
      value: undefined,
    });
    try {
      expect(generateSecureToken()).toMatch(uuidPattern);
    } finally {
      Object.defineProperty(crypto, 'randomUUID', {
        configurable: true,
        writable: true,
        value: originalRandomUUID,
      });
    }
  });

  it('sanitizes all sensitive credentials and headers before backup export without mutating input', () => {
    const base = makeConfig({
      auth: {
        enabled: true,
        username: 'admin',
        password: 'pw',
        api_token: 'tok',
      },
      server: {
        ...makeConfig().server,
        gd_webhook_secret: 'wh-sec',
      },
      google: {
        ...makeConfig().google,
        proxy_url: 'http://alice:secret@proxy.local:7890',
      },
      oauth_draft: {
        ...makeConfig().oauth_draft,
        client_secret: 'oauth-sec',
      },
      telegram: {
        ...makeConfig().telegram,
        bot_token: 'tg-bot',
        tmdb_api_key: 'tg-tmdb',
      },
      wechat: {
        ...makeConfig().wechat,
        appsecret: 'wx-sec',
        bot_webhook_key: 'wx-key',
        proxy_url: 'not a valid url',
      },
      custom_notify: {
        ...makeConfig().custom_notify,
        headers: {
          Authorization: 'Bearer secret',
          'X-API-Key': 'k1',
          'Content-Type': 'application/json',
        },
      },
      rclone_targets: [
        {
          id: 'rc1',
          name: 'RC',
          enabled: true,
          host: 'http://rclone:5572',
          endpoint: '/vfs/refresh',
          username: 'u',
          password: 'rc-password',
          timeout_seconds: 10,
          wait_sync: false,
          mappings: [],
          regex_mappings: [],
        },
      ],
      alist_targets: [
        {
          id: 'al1',
          name: 'AL',
          enabled: true,
          host: 'http://alist:5244',
          token: 'al-token',
          timeout_seconds: 10,
          mappings: [],
          regex_mappings: [],
        },
      ],
      emby_servers: [
        {
          id: 'em1',
          name: 'Emby',
          enabled: true,
          host: 'http://emby:8096',
          public_host: '',
          api_key: 'emby-key',
          time_delay: 0,
          refresh_on_strm: true,
          refresh_on_metadata: true,
          refresh_on_wash: false,
          path_mappings: [],
        },
      ],
      emby_webhook: {
        ...makeConfig().emby_webhook,
        callback_secret: 'emby-wh-sec',
      },
      moviepilot: {
        enabled: true,
        host: 'http://mp:3000',
        api_key: 'mp-key',
        movie_rename_format: '',
        tv_rename_format: '',
        enable_recognize_fallback: false,
        timeout_seconds: 10,
      },
      outbound_webhooks: [
        {
          id: 'ow1',
          name: 'Hook',
          enabled: true,
          url: 'https://hook.example.com',
          timeout_seconds: 5,
          secret: 'ow-sec',
          format: 'native_json',
          notify_unmatched: false,
          expand_folder_delete: false,
          headers: {
            'X-Webhook-Token': 'secret-header',
            'X-App': 'strmflow',
          },
          custom_body_template: '',
          path_mappings: [],
          regex_mappings: [],
        },
      ],
      strm_defaults: {
        ...DEFAULT_STRM_DEFS,
        tmdb_api_key: 'global-tmdb',
      },
      update: {
        ...DEFAULT_UPDATE_CONFIG,
        watchtower_token: 'wt-tok',
      },
    });

    const sanitized = sanitizeConfigForBackupExport(base);
    expect(base.auth.password).toBe('pw');
    expect(sanitized.auth.password).toBe('');
    expect(sanitized.auth.api_token).toBe('');
    expect(sanitized.server.gd_webhook_secret).toBe('');
    expect(sanitized.google.proxy_url).toBe('http://proxy.local:7890');
    expect(sanitized.oauth_draft.client_secret).toBe('');
    expect(sanitized.telegram.bot_token).toBe('');
    expect(sanitized.telegram.tmdb_api_key).toBe('');
    expect(sanitized.wechat.appsecret).toBe('');
    expect(sanitized.wechat.bot_webhook_key).toBe('');
    expect(sanitized.wechat.proxy_url).toBe('');
    expect(sanitized.custom_notify.headers).toEqual({ 'Content-Type': 'application/json' });
    expect(sanitized.rclone_targets[0].password).toBe('');
    expect(sanitized.alist_targets[0].token).toBe('');
    expect(sanitized.emby_servers[0].api_key).toBe('');
    expect(sanitized.emby_webhook.callback_secret).toBe('');
    expect(sanitized.moviepilot?.api_key).toBe('');
    expect(sanitized.outbound_webhooks[0].secret).toBe('');
    expect(sanitized.outbound_webhooks[0].headers).toEqual({ 'X-App': 'strmflow' });
    expect(sanitized.strm_defaults?.tmdb_api_key).toBe('');
    expect(sanitized.update?.watchtower_token).toBe('');
    vi.restoreAllMocks();
  });

  it('rejects control chars, whitespace, and triple-slash URLs and validates webhook paths and cron expressions', () => {
    expect(isSafeHttpUrl('https://example.com\r\nX-Injected: 1')).toBe(false);
    expect(isSafeHttpUrl('https://example.com/a b')).toBe(false);
    expect(isValidProxyUrl('socks5:///127.0.0.1:1080')).toBe(false);
    expect(isValidProxyUrl('http://127.0.0.1:7890\n')).toBe(true);
    expect(isValidProxyUrl('http://127.0.0.1:7890\r\nfoo')).toBe(false);

    expect(isValidWebhookPath('/gd-webhook')).toBe(true);
    expect(isValidWebhookPath('//hooks/drive')).toBe(true);
    expect(isValidWebhookPath('gd-webhook')).toBe(false);
    expect(isValidWebhookPath('/')).toBe(false);
    expect(isValidWebhookPath('/hooks/../secret')).toBe(false);
    expect(isValidWebhookPath('/hooks/with space')).toBe(false);

    expect(isValidCronExpression('0 3 * * *')).toBe(true);
    expect(isValidCronExpression('0 0 3 * * *')).toBe(true);
    expect(isValidCronExpression('*/15 1-5 * * 1,3,5')).toBe(true);
    expect(isValidCronExpression('')).toBe(false);
    expect(isValidCronExpression('invalid cron')).toBe(false);
    expect(isValidCronExpression('0 3 * *')).toBe(false);
  });

  it('scrubs credentials, bearer tokens, query secrets, and draft secrets from error messages', () => {
    const draft = makeConfig({
      auth: { enabled: true, username: 'admin', password: 'my-password', api_token: 'tok-98765' },
      google: { ...makeConfig().google, proxy_url: 'http://bob:proxy-pass@127.0.0.1:7890' },
      update: { ...DEFAULT_UPDATE_CONFIG, watchtower_token: 'wt-secret-key' },
    });
    const secrets = collectDraftSecrets(draft);
    expect(secrets).toContain('my-password');
    expect(secrets).toContain('tok-98765');
    expect(secrets).toContain('proxy-pass');
    expect(secrets).toContain('wt-secret-key');

    const raw =
      'failed http://bob:proxy-pass@127.0.0.1:7890?api_key=abc12345 Authorization: Bearer xyz98765 with wt-secret-key';
    const scrubbed = sanitizeErrorMessage(raw, secrets);
    expect(scrubbed).not.toContain('proxy-pass');
    expect(scrubbed).not.toContain('abc12345');
    expect(scrubbed).not.toContain('xyz98765');
    expect(scrubbed).not.toContain('wt-secret-key');
    expect(scrubbed).toContain('http://***@127.0.0.1:7890');
    expect(scrubbed).toContain('Bearer ***');
  });

  it('fails closed in generateSecureToken when Web Crypto is unavailable', () => {
    const originalRandomUUID = crypto.randomUUID;
    const originalGetRandomValues = crypto.getRandomValues;
    Object.defineProperty(crypto, 'randomUUID', {
      configurable: true,
      writable: true,
      value: undefined,
    });
    Object.defineProperty(crypto, 'getRandomValues', {
      configurable: true,
      writable: true,
      value: undefined,
    });
    try {
      expect(() => generateSecureToken()).toThrow('当前浏览器不支持安全随机数生成');
    } finally {
      Object.defineProperty(crypto, 'randomUUID', {
        configurable: true,
        writable: true,
        value: originalRandomUUID,
      });
      Object.defineProperty(crypto, 'getRandomValues', {
        configurable: true,
        writable: true,
        value: originalGetRandomValues,
      });
    }
  });

  it('validates system settings draft across sections and backend-aligned bounds', () => {
    const valid = normalizeSystemConfig(makeConfig());
    expect(validateSystemSettingsDraft(valid).firstError).toBeNull();

    expect(isValidStrmBaseUrl('')).toBe(true);
    expect(isValidStrmBaseUrl('smb://nas.local/media')).toBe(true);
    expect(isValidStrmBaseUrl('/mnt/media')).toBe(true);
    expect(isValidStrmBaseUrl('https://cdn.example.com/\r\n')).toBe(false);
    expect(isValidStrmBaseUrl('https://cdn.example.com/\0bad')).toBe(false);

    const validBackendEdgeConfig = normalizeSystemConfig(
      makeConfig({
        google: { ...makeConfig().google, qps_limit: 0.1, list_delay_ms: 60000 },
        server: {
          ...makeConfig().server,
          debounce_seconds: 0,
          rclone_wait_seconds: 3600,
          fallback_poll_minutes: 0,
        },
        strm_defaults: {
          ...DEFAULT_STRM_DEFS,
          default_strm_mode: 'cloud',
          default_cloud_base_url: 'smb://nas.local/media',
        },
        logging: {
          ...makeConfig().logging,
          log_save_enabled: false,
          log_max_size_mb: 0,
          cleanup_enabled: false,
          retention_days: 0,
        },
      })
    );
    expect(validateSystemSettingsDraft(validBackendEdgeConfig).firstError).toBeNull();

    const invalidNumericAndCron = normalizeSystemConfig(
      makeConfig({
        google: { ...makeConfig().google, qps_limit: 1001, list_delay_ms: 99999 },
        server: {
          ...makeConfig().server,
          gd_webhook_path: '../bad',
          debounce_seconds: 86401,
          rclone_wait_seconds: 3601,
          fallback_poll_minutes: 43201,
        },
        strm_defaults: {
          ...DEFAULT_STRM_DEFS,
          default_strm_output_root: '',
          default_cloud_base_url: 'https://cdn.example.com/\r\n',
          default_min_video_size_mb: -1,
          cross_drive_stash_ttl_minutes: 0,
        },
        logging: {
          ...makeConfig().logging,
          log_save_enabled: true,
          log_dir: '',
          log_max_size_mb: 0,
          retention_days: 0,
          cleanup_enabled: true,
          cleanup_cron: 'not-a-cron',
        },
        update: {
          ...DEFAULT_UPDATE_CONFIG,
          auto_check_enabled: true,
          check_interval_hours: 999,
          watchtower_url: 'ftp://watchtower',
        },
      })
    );
    const result = validateSystemSettingsDraft(invalidNumericAndCron);
    expect(result.firstError?.section).toBe('network');
    expect(result.errors['google.qps_limit']).toBeDefined();
    expect(result.errors['google.list_delay_ms']).toBeDefined();
    expect(result.errors['server.gd_webhook_path']).toBeDefined();
    expect(result.errors['server.debounce_seconds']).toBeDefined();
    expect(result.errors['server.rclone_wait_seconds']).toBeDefined();
    expect(result.errors['server.fallback_poll_minutes']).toBeDefined();
    expect(result.errors['strm_defaults.default_strm_output_root']).toBeDefined();
    expect(result.errors['strm_defaults.default_cloud_base_url']).toBeDefined();
    expect(result.errors['strm_defaults.default_min_video_size_mb']).toBeDefined();
    expect(result.errors['strm_defaults.cross_drive_stash_ttl_minutes']).toBeDefined();
    expect(result.errors['logging.log_dir']).toBeDefined();
    expect(result.errors['logging.log_max_size_mb']).toBeDefined();
    expect(result.errors['logging.retention_days']).toBeDefined();
    expect(result.errors['logging.cleanup_cron']).toBeDefined();
    expect(result.errors['update.check_interval_hours']).toBeDefined();
    expect(result.errors['update.watchtower_url']).toBeDefined();

    const overCapLogging = normalizeSystemConfig(
      makeConfig({
        logging: {
          ...makeConfig().logging,
          log_save_enabled: false,
          log_max_size_mb: 10241,
          cleanup_enabled: false,
          retention_days: 3651,
        },
      })
    );
    const overCapResult = validateSystemSettingsDraft(overCapLogging);
    expect(overCapResult.errors['logging.log_max_size_mb']).toBeDefined();
    expect(overCapResult.errors['logging.retention_days']).toBeDefined();
  });

  it('strips embedded URL credentials and resets clear_* flags during backup export', () => {
    const cfg = makeConfig({
      custom_notify: {
        ...makeConfig().custom_notify,
        url: 'https://user:pass@notify.example.com/hook',
        headers: { 'X-Credential': 'secret', 'X-Safe': 'ok' },
      },
      strm_defaults: {
        ...DEFAULT_STRM_DEFS,
        clear_tmdb_api_key: true,
      },
      update: {
        ...DEFAULT_UPDATE_CONFIG,
        watchtower_url: 'http://admin:secret@watchtower:8080/v1/update',
        clear_watchtower_token: true,
      },
    });
    const sanitized = sanitizeConfigForBackupExport(cfg);
    expect(sanitized.custom_notify.url).toBe('https://notify.example.com/hook');
    expect(sanitized.custom_notify.headers).toEqual({ 'X-Safe': 'ok' });
    expect(sanitized.strm_defaults?.clear_tmdb_api_key).toBe(false);
    expect(sanitized.update?.watchtower_url).toBe('http://watchtower:8080/v1/update');
    expect(sanitized.update?.clear_watchtower_token).toBe(false);
  });
});
