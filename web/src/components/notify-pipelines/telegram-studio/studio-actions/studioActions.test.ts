import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../../../api/integrations';
import { notify } from '../../../../stores/toastStore';
import type { TelegramConfig } from '../../types';
import { saveNamedTemplate, saveOrApplyDraft, startBlankTemplate } from './studioDraftSaveActions';
import type { UseTelegramStudioActionsParams } from './types';
import { useTelegramStudioRemoteActions } from './useTelegramStudioRemoteActions';

vi.mock('../../../../api/integrations', () => ({
  integrationsApi: {
    transpileTelegramTemplate: vi.fn(),
    testTelegramTemplate: vi.fn(),
  },
}));

vi.mock('../../../../stores/toastStore', () => ({
  notify: vi.fn(),
}));

const mockedApi = vi.mocked(integrationsApi);
const mockedNotify = vi.mocked(notify);

const baseConfig: TelegramConfig = {
  enabled: true,
  bot_token: '123:abc',
  chat_id: '-100123456',
  user_whitelist: '',
  use_google_proxy: false,
  notify_realtime_strm: true,
  notify_sync_task: true,
  notify_emby_event: true,
  notify_circuit_breaker: true,
  filter_words: '',
  parse_mode: 'rich',
  template_preset: 'compact',
  enable_inline_buttons: true,
  custom_templates: {},
  custom_rich_templates: {},
};

function makeParams(
  overrides: Partial<UseTelegramStudioActionsParams> = {}
): UseTelegramStudioActionsParams {
  return {
    event: 'emby_event',
    eventLabel: 'Emby 入库通知',
    telegramConfig: baseConfig,
    editingTemplate: null,
    activeTab: 'standard',
    previewCodeTab: 'standard',
    stdDraft: 'default std',
    richDraft: '<p>default rich</p>',
    buttonsDraft: [[{ text: 'Play', url: '{{emby_url}}', style: 'primary' }]],
    posterStyleDraft: 'backdrop',
    templateName: '',
    detachedNew: false,
    defaultStd: 'default std',
    defaultRich: '<p>default rich</p>',
    defaultButtons: [[{ text: 'Play', url: '{{emby_url}}', style: 'primary' }]],
    validation: {
      valid: true,
      standard_errors: [],
      rich_errors: [],
      warnings: [],
      previews: [],
    },
    setActiveTab: vi.fn(),
    setLastCodeTab: vi.fn(),
    setStdDraft: vi.fn(),
    setRichDraft: vi.fn(),
    setButtonsDraft: vi.fn(),
    setTemplateName: vi.fn(),
    setShowSaveAsBar: vi.fn(),
    setDetachedNew: vi.fn(),
    handleSelectTab: vi.fn(),
    markClean: vi.fn(),
    onApply: vi.fn(),
    onSaveAsTemplate: vi.fn(),
    onClose: vi.fn(),
    ...overrides,
  };
}

describe('telegram studio action submodules', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('transpiles standard template and sends test messages on success and Error failures', async () => {
    mockedApi.transpileTelegramTemplate.mockResolvedValueOnce({ rich_html: '<b>ok</b>' });
    mockedApi.testTelegramTemplate.mockResolvedValueOnce({ message: 'sent ok' });
    const params = makeParams({ previewCodeTab: 'standard', stdDraft: 'hello' });
    const { result } = renderHook(() => useTelegramStudioRemoteActions(params));

    await act(async () => {
      await result.current.handleTranspile();
    });
    expect(params.setRichDraft).toHaveBeenCalledWith('<b>ok</b>');
    expect(params.setActiveTab).toHaveBeenCalledWith('rich');
    expect(params.setLastCodeTab).toHaveBeenCalledWith('rich');
    expect(mockedNotify).toHaveBeenCalledWith(
      'success',
      '已按普通模板重新转译为 Rich Message HTML'
    );

    await act(async () => {
      await result.current.handleSendTest('movie');
    });
    expect(mockedNotify).toHaveBeenCalledWith('success', 'sent ok');

    mockedApi.transpileTelegramTemplate.mockRejectedValueOnce(new Error('transpile boom'));
    mockedApi.testTelegramTemplate.mockRejectedValueOnce(new Error('send boom'));

    await act(async () => {
      await result.current.handleTranspile();
    });
    expect(mockedNotify).toHaveBeenCalledWith('error', 'transpile boom');

    await act(async () => {
      await result.current.handleSendTest('tv');
    });
    expect(mockedNotify).toHaveBeenCalledWith('error', 'send boom');
  });

  it('initializes blank template skeleton and saves named templates', () => {
    const params = makeParams({
      editingTemplate: {
        id: 'tpl-2',
        name: 'Old',
        event: 'emby_event',
        standard_template: 's',
        rich_html: 'r',
      },
      detachedNew: true,
      templateName: '  My Custom  ',
    });

    startBlankTemplate(params);
    expect(params.setDetachedNew).toHaveBeenCalledWith(true);
    expect(params.setStdDraft).toHaveBeenCalled();
    expect(params.setRichDraft).toHaveBeenCalled();
    expect(params.setButtonsDraft).toHaveBeenCalledWith(params.defaultButtons);
    expect(params.setTemplateName).toHaveBeenCalledWith('Emby 入库通知 · 自定义模板');
    expect(params.setShowSaveAsBar).toHaveBeenCalledWith(true);

    saveNamedTemplate(params);
    expect(params.onSaveAsTemplate).toHaveBeenCalledWith({
      id: undefined,
      name: 'My Custom',
      event: 'emby_event',
      standardTemplate: 'default std',
      richHtml: '<p>default rich</p>',
      inlineButtons: null,
    });
    expect(params.markClean).toHaveBeenCalled();
    expect(params.onClose).toHaveBeenCalled();
  });

  it('guards malformed transpile/test responses and sanitizes redacted secrets on test send', async () => {
    mockedApi.transpileTelegramTemplate.mockResolvedValueOnce(
      null as unknown as { rich_html: string }
    );
    mockedApi.testTelegramTemplate.mockResolvedValueOnce({} as unknown as { message: string });

    const params = makeParams({
      telegramConfig: {
        ...baseConfig,
        bot_token: '[REDACTED]',
        tmdb_api_key: 'stale-temp',
        clear_tmdb_api_key: true,
      },
    });
    const { result } = renderHook(() => useTelegramStudioRemoteActions(params));

    await act(async () => {
      await result.current.handleTranspile();
    });
    expect(params.setRichDraft).not.toHaveBeenCalled();
    expect(mockedNotify).toHaveBeenCalledWith('error', '转译接口返回格式异常');

    await act(async () => {
      await result.current.handleSendTest('movie');
    });
    expect(mockedApi.testTelegramTemplate).toHaveBeenCalledWith(
      expect.objectContaining({
        telegram: expect.objectContaining({
          bot_token: '',
          tmdb_api_key: '',
        }),
      })
    );
    expect(mockedNotify).toHaveBeenCalledWith('success', '测试消息已发送');
  });

  it('blocks saving unsafe button URLs instead of silently dropping them and preserves conditional/spaced URLs', () => {
    const unsafeParams = makeParams({
      activeTab: 'standard',
      buttonsDraft: [[{ text: 'Bad', url: 'javascript:alert(1)', style: '' }]],
    });
    saveOrApplyDraft(unsafeParams);
    expect(unsafeParams.onApply).not.toHaveBeenCalled();
    expect(unsafeParams.onClose).not.toHaveBeenCalled();
    expect(unsafeParams.handleSelectTab).toHaveBeenCalledWith('buttons');
    expect(mockedNotify).toHaveBeenCalledWith(
      'error',
      '底部按钮存在不合法的链接协议，请修正后再保存'
    );

    const conditionalButtons = [
      [
        {
          text: 'Play',
          url: '{{#if emby_url}}{{emby_url}}{{else}}{{tmdb_url}}{{/if}}',
          style: 'primary',
        },
        { text: 'Alt', url: '{{ emby_url }}', style: '' },
      ],
    ];
    const validParams = makeParams({ buttonsDraft: conditionalButtons });
    saveOrApplyDraft(validParams);
    expect(validParams.onApply).toHaveBeenCalledWith(
      expect.objectContaining({ inlineButtons: conditionalButtons })
    );
    expect(validParams.onClose).toHaveBeenCalled();
  });
});
