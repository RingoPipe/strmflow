import { describe, expect, it } from 'vitest';
import { installFetchRouter, makeConfig } from '../test/fixtures';
import { fetchMock } from '../test/setup';
import { integrationsApi } from './integrations';

describe('integrationsApi submodules', () => {
  it('routes Emby server testing, force-refresh inspection, and force-refresh execution', async () => {
    const calls = installFetchRouter({}, () => ({ ok: true }));
    const controller = new AbortController();

    const embyServer = {
      id: 'emby-1',
      name: 'Main Emby',
      enabled: true,
      host: 'http://127.0.0.1:8096',
      public_host: 'https://emby.example.com',
      api_key: 'secret-key',
      time_delay: 3,
      refresh_on_strm: true,
      refresh_on_metadata: true,
      refresh_on_wash: false,
      path_mappings: [],
    };

    await integrationsApi.testEmbyServer(embyServer, { signal: controller.signal });
    await integrationsApi.auditEmbyServer(
      'emby/1',
      { task_id: 'task-1', check_302: true, sample_limit: 20, timeout_ms: 3000 },
      { signal: controller.signal }
    );
    await integrationsApi.inspectEmbyForceRefresh('/Movies/Matrix', { signal: controller.signal });
    await integrationsApi.embyForceRefresh(
      {
        server_id: 'emby-1',
        target_path: '/Movies/Matrix',
        refresh_mode: 'refresh_metadata',
        cloud_meta_sync: 'missing_only',
        replace_all_metadata: true,
        replace_all_images: false,
      },
      { signal: controller.signal }
    );

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'POST /api/emby/test',
      'POST /api/emby/emby%2F1/audit',
      'POST /api/emby/force-refresh/inspect',
      'POST /api/emby/force-refresh',
    ]);
    expect(calls[0].body).toEqual(embyServer);
    expect(calls[1].body).toEqual({
      task_id: 'task-1',
      check_302: true,
      sample_limit: 20,
      timeout_ms: 3000,
    });
    expect(calls[2].body).toEqual({ target_path: '/Movies/Matrix' });
    expect(calls[3].body.refresh_mode).toBe('refresh_metadata');
    expect((fetchMock.mock.calls[0][1] as RequestInit | undefined)?.signal).toBe(controller.signal);
    expect((fetchMock.mock.calls[1][1] as RequestInit | undefined)?.signal).toBe(controller.signal);
    expect((fetchMock.mock.calls[2][1] as RequestInit | undefined)?.signal).toBe(controller.signal);
    expect((fetchMock.mock.calls[3][1] as RequestInit | undefined)?.signal).toBe(controller.signal);
  });

  it('routes MoviePilot connectivity, template sync, and parse endpoints with AbortSignal', async () => {
    const calls = installFetchRouter({}, () => ({ ok: true }));
    const controller = new AbortController();

    const mpConfig = {
      enabled: true,
      host: 'http://127.0.0.1:3000',
      api_key: 'mp-token',
      movie_rename_format: '{{title}} ({{year}})',
      tv_rename_format: '{{title}} S{{season}}E{{episode}}',
      enable_recognize_fallback: true,
      timeout_seconds: 15,
    };

    await integrationsApi.testMoviePilot(mpConfig, { signal: controller.signal });
    await integrationsApi.syncMoviePilotTemplates(mpConfig, { signal: controller.signal });
    await integrationsApi.testMoviePilotParse(
      {
        sample: 'The.Matrix.1999.2160p.mkv',
        media_kind: 'movie',
        movie_rename_format: mpConfig.movie_rename_format,
        tv_rename_format: mpConfig.tv_rename_format,
      },
      { signal: controller.signal }
    );

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'POST /api/moviepilot/test',
      'POST /api/moviepilot/sync-templates',
      'POST /api/moviepilot/test-parse',
    ]);
    expect(calls[2].body.sample).toBe('The.Matrix.1999.2160p.mkv');
    for (const [, init] of fetchMock.mock.calls) {
      expect((init as RequestInit | undefined)?.signal).toBe(controller.signal);
    }
  });

  it('routes storage testers and quick sync/refresh actions', async () => {
    const calls = installFetchRouter({}, () => ({ ok: true }));

    await integrationsApi.testRclone({
      id: 'rc-1',
      name: 'Primary RC',
      enabled: true,
      host: 'http://127.0.0.1:5572',
      endpoint: '/vfs/refresh',
      username: 'rc',
      password: 'pw',
      timeout_seconds: 10,
      wait_sync: true,
      mappings: [],
      regex_mappings: [],
    });
    await integrationsApi.actionRcloneFullRefresh();
    await integrationsApi.actionSyncAllIncremental();
    await integrationsApi.testAlist({
      id: 'al-1',
      name: 'Main Alist',
      enabled: true,
      host: 'http://127.0.0.1:5244',
      token: 'tok',
      timeout_seconds: 10,
      mappings: [],
      regex_mappings: [],
    });
    await integrationsApi.testMountCheck({
      id: 'mc-1',
      name: 'GD Mount',
      enabled: true,
      sign_file: '/mnt/gd/.mounted',
      sign_file_url: '',
    });

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'POST /api/test/rclone',
      'POST /api/actions/rclone-full-refresh',
      'POST /api/actions/sync-all-incremental',
      'POST /api/test/alist',
      'POST /api/test/mount-check',
    ]);
  });

  it('routes notification channels, outbound webhooks, regex previews, and Telegram template studio endpoints', async () => {
    const calls = installFetchRouter({}, () => ({ ok: true }));
    const cfg = makeConfig();
    const hook = {
      id: 'wh-1',
      name: 'Hook',
      enabled: true,
      url: 'https://hook.test',
      timeout_seconds: 10,
      secret: '',
      format: 'native_json' as const,
      notify_unmatched: false,
      expand_folder_delete: false,
      headers: {},
      custom_body_template: '{}',
      path_mappings: [],
      regex_mappings: [],
    };

    await integrationsApi.testMessageNotify('wechat', cfg);
    await integrationsApi.testOutboundWebhook(hook, '/Movies/Test.strm');
    await integrationsApi.testOutboundWebhook(hook, '/Movies/Test.strm', 'delete');
    await integrationsApi.previewRegexRules({
      sample_path: '/Movies/Test.mkv',
      rules: [],
      prefix_rules: [],
    });
    await integrationsApi.validateTelegramTemplate({
      event: 'realtime_strm',
      standard_template: 'hello',
      rich_html: '<b>hello</b>',
    });
    await integrationsApi.transpileTelegramTemplate({
      event: 'realtime_strm',
      standard_template: 'hello',
    });
    await integrationsApi.testTelegramTemplate({
      event: 'realtime_strm',
      scenario: 'single_movie',
      telegram: cfg.telegram,
    });

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'POST /api/test/notify',
      'POST /api/test/outbound-webhook',
      'POST /api/test/outbound-webhook',
      'POST /api/test/regex-preview',
      'POST /api/telegram/template/validate',
      'POST /api/telegram/template/transpile',
      'POST /api/telegram/template/test',
    ]);
    expect(calls[0].body.channel).toBe('wechat');
    expect(calls[1].body.action).toBe('create');
    expect(calls[2].body.action).toBe('delete');
    expect(calls[3].body.sample_path).toBe('/Movies/Test.mkv');
    expect(calls[4].body.event).toBe('realtime_strm');
    expect(calls[5].body.standard_template).toBe('hello');
    expect(calls[6].body.scenario).toBe('single_movie');
  });
});
