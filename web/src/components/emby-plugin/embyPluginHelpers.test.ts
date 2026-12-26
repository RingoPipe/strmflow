import { describe, expect, it } from 'vitest';
import type { EmbyServerConfig } from '../../types/config';
import { makeTask } from '../../test/fixtures';
import {
  HIDDEN_WEBHOOK_TOKEN_PLACEHOLDER,
  JELLYFIN_WEBHOOK_TEMPLATE,
  buildEmbyServerWebhookUrls,
  buildEmbyWebhookUrl,
  buildTaskPathMapping,
  createDefaultEmbyServer,
  formatRefreshTriggers,
  generateRandomSecretHex,
  isValidHttpUrl,
  sanitizeEmbyTimeDelay,
  validateEmbyServer,
  validateEmbyServerFields,
  validateForceRefreshPath,
} from './embyPluginHelpers';

function makeServer(overrides: Partial<EmbyServerConfig> = {}): EmbyServerConfig {
  return {
    id: 'emby-1',
    name: '主 Emby',
    enabled: true,
    host: 'http://127.0.0.1:8096',
    public_host: '',
    api_key: 'secret-key',
    time_delay: 1,
    refresh_on_strm: true,
    refresh_on_metadata: true,
    refresh_on_wash: true,
    path_mappings: [],
    ...overrides,
  };
}

describe('embyPluginHelpers', () => {
  it('generates lowercase hex secrets of expected byte length', () => {
    const defaultSecret = generateRandomSecretHex();
    expect(defaultSecret).toMatch(/^[0-9a-f]{32}$/);

    const shortSecret = generateRandomSecretHex(8);
    expect(shortSecret).toMatch(/^[0-9a-f]{16}$/);

    expect(generateRandomSecretHex()).not.toBe(defaultSecret);
  });

  it('creates default Emby server config with primary vs secondary naming', () => {
    const primary = createDefaultEmbyServer(0, 1700000000000);
    expect(primary).toEqual({
      id: 'emby-1700000000000',
      name: '主 Emby',
      server_type: 'emby',
      enabled: true,
      host: 'http://127.0.0.1:8096',
      public_host: '',
      api_key: '',
      time_delay: 1,
      refresh_on_strm: true,
      refresh_on_metadata: true,
      refresh_on_wash: true,
      sync_subtitles_via_strm_assistant: false,
      path_mappings: [],
    });

    const secondary = createDefaultEmbyServer(2, 1700000000001);
    expect(secondary.name).toBe('Emby 从节点');
    expect(secondary.id).toBe('emby-1700000000001');
  });

  it('validates required fields for creating and editing Emby servers', () => {
    expect(validateEmbyServer(makeServer({ name: '   ' }), false)).toBe(
      '请填写名称、内网地址与 API Key'
    );
    expect(validateEmbyServer(makeServer({ host: '' }), false)).toBe(
      '请填写名称、内网地址与 API Key'
    );
    expect(validateEmbyServer(makeServer({ api_key: ' ' }), false)).toBe(
      '请填写名称、内网地址与 API Key'
    );
    expect(validateEmbyServer(makeServer(), false)).toBeNull();

    // When editing, empty api_key is allowed (retains stored secret)
    expect(validateEmbyServer(makeServer({ api_key: '' }), true)).toBeNull();
    expect(validateEmbyServer(makeServer({ name: '', api_key: '' }), true)).toBe(
      '请填写名称与内网地址'
    );
    expect(validateEmbyServer(makeServer({ host: '  ', api_key: '' }), true)).toBe(
      '请填写名称与内网地址'
    );
  });

  it('formats active auto-refresh trigger labels', () => {
    expect(
      formatRefreshTriggers({
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
      })
    ).toBe('STRM / 元数据 / 洗版');

    expect(
      formatRefreshTriggers({
        refresh_on_strm: true,
        refresh_on_metadata: false,
        refresh_on_wash: true,
      })
    ).toBe('STRM / 洗版');

    expect(
      formatRefreshTriggers({
        refresh_on_strm: false,
        refresh_on_metadata: false,
        refresh_on_wash: false,
      })
    ).toBe('');
  });

  it('builds inbound webhook URLs using public URL or origin fallback and handles secret visibility', () => {
    const hidden = buildEmbyWebhookUrl('https://strm.example.com///', 'http://localhost:8080', '');
    expect(hidden).toEqual({
      baseUrl: 'https://strm.example.com/api/webhook/emby',
      inboundUrl: `https://strm.example.com/api/webhook/emby?token=${HIDDEN_WEBHOOK_TOKEN_PLACEHOLDER}`,
      jellyfinBaseUrl: 'https://strm.example.com/api/webhook/jellyfin',
      jellyfinInboundUrl: `https://strm.example.com/api/webhook/jellyfin?token=${HIDDEN_WEBHOOK_TOKEN_PLACEHOLDER}`,
      hasVisibleSecret: false,
    });

    const visible = buildEmbyWebhookUrl('   ', 'http://localhost:8080/', ' abc+123 ');
    expect(visible).toEqual({
      baseUrl: 'http://localhost:8080/api/webhook/emby',
      inboundUrl: 'http://localhost:8080/api/webhook/emby?token=abc%2B123',
      jellyfinBaseUrl: 'http://localhost:8080/api/webhook/jellyfin',
      jellyfinInboundUrl: 'http://localhost:8080/api/webhook/jellyfin?token=abc%2B123',
      hasVisibleSecret: true,
    });

    const withServerId = buildEmbyWebhookUrl(
      'https://strm.example.com',
      'http://localhost:8080',
      'secret-1',
      'emby/node 2'
    );
    expect(withServerId).toEqual({
      baseUrl: 'https://strm.example.com/api/webhook/emby',
      inboundUrl:
        'https://strm.example.com/api/webhook/emby?token=secret-1&server_id=emby%2Fnode%202',
      jellyfinBaseUrl: 'https://strm.example.com/api/webhook/jellyfin',
      jellyfinInboundUrl:
        'https://strm.example.com/api/webhook/jellyfin?token=secret-1&server_id=emby%2Fnode%202',
      hasVisibleSecret: true,
    });

    const hiddenWithServerId = buildEmbyWebhookUrl(
      'https://strm.example.com',
      'http://localhost:8080',
      '',
      'emby-2'
    );
    expect(hiddenWithServerId).toEqual({
      baseUrl: 'https://strm.example.com/api/webhook/emby',
      inboundUrl: `https://strm.example.com/api/webhook/emby?token=${HIDDEN_WEBHOOK_TOKEN_PLACEHOLDER}&server_id=emby-2`,
      jellyfinBaseUrl: 'https://strm.example.com/api/webhook/jellyfin',
      jellyfinInboundUrl: `https://strm.example.com/api/webhook/jellyfin?token=${HIDDEN_WEBHOOK_TOKEN_PLACEHOLDER}&server_id=emby-2`,
      hasVisibleSecret: false,
    });
  });

  it('builds per-server webhook URLs only when two or more Emby servers exist', () => {
    const primary = makeServer({ id: 'emby-1', name: '主 Emby', enabled: true });
    const secondary = makeServer({ id: 'emby-2', name: 'Emby 从节点', enabled: false });

    expect(
      buildEmbyServerWebhookUrls('https://strm.example.com', 'http://localhost:8080', 'tok', [])
    ).toEqual([]);
    expect(
      buildEmbyServerWebhookUrls('https://strm.example.com', 'http://localhost:8080', 'tok', [
        primary,
      ])
    ).toEqual([]);

    expect(
      buildEmbyServerWebhookUrls('https://strm.example.com', 'http://localhost:8080', 'tok', [
        primary,
        secondary,
      ])
    ).toEqual([
      {
        serverId: 'emby-1',
        serverName: '主 Emby',
        serverType: 'emby',
        enabled: true,
        inboundUrl: 'https://strm.example.com/api/webhook/emby?token=tok&server_id=emby-1',
      },
      {
        serverId: 'emby-2',
        serverName: 'Emby 从节点',
        serverType: 'emby',
        enabled: false,
        inboundUrl: 'https://strm.example.com/api/webhook/emby?token=tok&server_id=emby-2',
      },
    ]);
  });

  it('builds path mapping rules from selected task with fallback to first task', () => {
    const tasks = [
      makeTask({ id: 't1', strm_output_dir: '/data/strm/Movies' }),
      makeTask({ id: 't2', strm_output_dir: '/data/strm/Shows' }),
    ];

    expect(buildTaskPathMapping(tasks, 't2', ' /mnt/emby/Shows ')).toEqual({
      from_prefix: '/data/strm/Shows',
      to_prefix: '/mnt/emby/Shows',
    });

    expect(buildTaskPathMapping(tasks, '', '/mnt/strm')).toEqual({
      from_prefix: '/data/strm/Movies',
      to_prefix: '/mnt/strm',
    });

    expect(buildTaskPathMapping(tasks, 'missing', '/mnt/strm')).toBeNull();
    expect(buildTaskPathMapping([], 't1', '/mnt/strm')).toBeNull();
  });

  it('validates manual force refresh target path', () => {
    expect(validateForceRefreshPath('')).toBe('请填写刷新路径');
    expect(validateForceRefreshPath('   ')).toBe('请填写刷新路径');
    expect(validateForceRefreshPath('/mnt/strm/Anime')).toBeNull();
  });

  it('provides a valid Jellyfin webhook JSON template including SeriesId and episode fields', () => {
    const parsed = JSON.parse(JELLYFIN_WEBHOOK_TEMPLATE) as Record<string, string>;
    expect(parsed.NotificationType).toBe('{{NotificationType}}');
    expect(parsed.SeriesId).toBe('{{SeriesId}}');
    expect(parsed.SeasonNumber).toBe('{{SeasonNumber}}');
    expect(parsed.EpisodeNumber).toBe('{{EpisodeNumber}}');
    expect(parsed.Year).toBe('{{Year}}');
  });

  it('validates individual Emby server fields for create and edit modes', () => {
    expect(
      validateEmbyServerFields(makeServer({ name: '  ', host: '', api_key: '  ' }), false)
    ).toEqual({
      name: '请填写名称',
      host: '请填写内网地址',
      api_key: '请填写 API Key',
    });

    expect(
      validateEmbyServerFields(makeServer({ name: '', host: ' ', api_key: '' }), true)
    ).toEqual({
      name: '请填写名称',
      host: '请填写内网地址',
    });

    expect(validateEmbyServerFields(makeServer({ api_key: '' }), true)).toEqual({});
  });

  it('routes Jellyfin per-server webhook URLs to /api/webhook/jellyfin and falls back to serverId when name is blank', () => {
    const embySrv = makeServer({ id: 'emby-1', name: '主 Emby', server_type: 'emby' });
    const jellyfinSrv = makeServer({ id: 'jf-1', name: '   ', server_type: 'jellyfin' });

    expect(
      buildEmbyServerWebhookUrls('https://strm.example.com', 'http://localhost:8080', 'tok', [
        embySrv,
        jellyfinSrv,
      ])
    ).toEqual([
      {
        serverId: 'emby-1',
        serverName: '主 Emby',
        serverType: 'emby',
        enabled: true,
        inboundUrl: 'https://strm.example.com/api/webhook/emby?token=tok&server_id=emby-1',
      },
      {
        serverId: 'jf-1',
        serverName: 'jf-1',
        serverType: 'jellyfin',
        enabled: true,
        inboundUrl: 'https://strm.example.com/api/webhook/jellyfin?token=tok&server_id=jf-1',
      },
    ]);
  });

  it('validates HTTP/HTTPS URLs and rejects non-HTTP schemes or malformed hosts', () => {
    expect(isValidHttpUrl('http://127.0.0.1:8096')).toBe(true);
    expect(isValidHttpUrl('https://emby.example.com/emby')).toBe(true);
    expect(isValidHttpUrl('ftp://127.0.0.1:21')).toBe(false);
    expect(isValidHttpUrl('javascript:alert(1)')).toBe(false);
    expect(isValidHttpUrl('127.0.0.1:8096')).toBe(false);
    expect(isValidHttpUrl('   ')).toBe(false);
  });

  it('rejects invalid host and public_host URLs in validateEmbyServer and validateEmbyServerFields', () => {
    expect(validateEmbyServer(makeServer({ host: 'ftp://emby.lan' }), false)).toBe(
      '内网地址需为有效的 http:// 或 https:// URL'
    );
    expect(validateEmbyServer(makeServer({ public_host: 'javascript:alert(1)' }), false)).toBe(
      '公网地址需为有效的 http:// 或 https:// URL'
    );
    expect(
      validateEmbyServerFields(
        makeServer({ host: 'not-a-url', public_host: 'ftp://public.lan' }),
        true
      )
    ).toEqual({
      host: '请填写有效的 http:// 或 https:// 地址',
      public_host: '请填写有效的 http:// 或 https:// 地址',
    });
  });

  it('sanitizes Emby time_delay within [0, 3600] integer bounds', () => {
    expect(sanitizeEmbyTimeDelay(-5)).toBe(0);
    expect(sanitizeEmbyTimeDelay(Number.NaN)).toBe(0);
    expect(sanitizeEmbyTimeDelay(Number.POSITIVE_INFINITY)).toBe(0);
    expect(sanitizeEmbyTimeDelay(12.9)).toBe(12);
    expect(sanitizeEmbyTimeDelay(99999)).toBe(3600);
  });
});
